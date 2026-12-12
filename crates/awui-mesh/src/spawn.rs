//! Exact SSH/container argv from the TypeScript transport, with direct local process
//! pipes. Only the stdio transport is spawned here: TLS dialing, task hosting and routes
//! are deliberately absent. The one remote-shell command is quoted word by word; nothing
//! runs through a local shell. Tests launch a synthetic local child, never SSH or a network.

use std::{collections::VecDeque, sync::Arc, time::Duration};
use tokio::{process::{Child, ChildStderr, ChildStdin, ChildStdout, Command}, sync::Mutex};
use crate::{rpc::StreamPeer, store::PeerEntry};

pub const STDERR_TAIL_BYTES: usize = 8 * 1024;
const SSH_HOST_PATTERN: &str = "^[A-Za-z0-9_.@:%\\[\\]][A-Za-z0-9_.@:%\\[\\]-]*$";
const CONTAINER_PATTERN: &str = "^[A-Za-z0-9][A-Za-z0-9_.-]*$";
const LOCAL_NAME_PATTERN: &str = "^[A-Za-z0-9._-]{1,64}$";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContainerEngine { Docker, Podman }
impl ContainerEngine {
    fn program(self) -> &'static str { match self { Self::Docker => "docker", Self::Podman => "podman" } }
}

/// A worker endpoint in the same three transport forms as transport.ts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PeerLink {
    Ssh { host: String, ssh_opts: Option<Vec<String>>, awui_path: Option<String> },
    Docker { container: String, engine: Option<ContainerEngine>, awui_path: Option<String> },
    Tls { address: String },
}

/// Read a peer entry without silently choosing between non-empty transport fields.
pub fn link_of(peer: &PeerEntry) -> Result<PeerLink, String> {
    let ssh = peer.ssh.as_deref().map(str::trim).filter(|value| !value.is_empty());
    let docker = peer.docker.as_deref().map(str::trim).filter(|value| !value.is_empty());
    let tls = peer.tls.as_deref().map(str::trim).filter(|value| !value.is_empty());
    if ssh.is_some() && docker.is_some() { return Err("a mesh peer names both ssh and docker; pick one".into()); }
    if ssh.is_some() && tls.is_some() { return Err("a mesh peer names both ssh and tls; pick one".into()); }
    if docker.is_some() && tls.is_some() { return Err("a mesh peer names both docker and tls; pick one".into()); }
    if let Some(host) = ssh { return Ok(PeerLink::Ssh { host: host.into(), ssh_opts: peer.ssh_opts.clone(), awui_path: peer.awui_path.clone() }); }
    if let Some(container) = docker {
        let engine = match peer.engine.as_deref() {
            None | Some("docker") => Some(ContainerEngine::Docker),
            Some("podman") => Some(ContainerEngine::Podman),
            Some(_) => return Err("peer engine must be docker or podman".into()),
        };
        return Ok(PeerLink::Docker { container: container.into(), engine, awui_path: peer.awui_path.clone() });
    }
    if let Some(address) = tls { return Ok(PeerLink::Tls { address: address.into() }); }
    Err("a mesh peer names neither ssh, docker, nor tls".into())
}

fn clean_one_line(value: &str) -> bool { !value.bytes().any(|byte| matches!(byte, 0 | b'\n' | b'\r')) }

/// Quote one token for the remote POSIX shell; SSH alone sees that shell, never this host.
pub fn shell_quote(value: &str) -> Result<String, String> {
    if !clean_one_line(value) { return Err("a shell-quoted value must not hold a newline or a NUL".into()); }
    Ok(format!("'{}'", value.replace('\'', "'\\''")))
}

fn valid_local_name(name: &str) -> bool { !name.is_empty() && name.len() <= 64 && name.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-')) }

/// Refuse destinations that SSH could interpret as an option, and options that break one line.
pub fn check_ssh_dest(host: &str, ssh_opts: Option<&[String]>) -> Result<(), String> {
    let mut bytes = host.bytes();
    let initial = matches!(bytes.next(), Some(byte) if byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'.' | b'@' | b':' | b'%' | b'[' | b']'));
    if !initial || !bytes.all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'.' | b'@' | b':' | b'%' | b'[' | b']' | b'-')) { return Err(format!("ssh host {host:?} must match {SSH_HOST_PATTERN}")); }
    for option in ssh_opts.unwrap_or_default() {
        if !clean_one_line(option) { return Err(format!("ssh option {option:?} must not hold a newline or a NUL")); }
    }
    Ok(())
}

/// Add the fixed SSH options in their reference order. remote_command is already quoted.
pub fn ssh_remote_argv(host: &str, ssh_opts: Option<&[String]>, remote_command: &str) -> Result<Vec<String>, String> {
    check_ssh_dest(host, ssh_opts)?;
    let mut argv = vec!["ssh".into(), "-T".into(), "-o".into(), "BatchMode=yes".into(), "-o".into(), "ServerAliveInterval=15".into(), "-o".into(), "ServerAliveCountMax=4".into()];
    argv.extend(ssh_opts.unwrap_or_default().iter().cloned());
    argv.extend(["--".into(), host.into(), remote_command.into()]);
    Ok(argv)
}

/// Build words for one stdio worker. TLS must remain a separate, future network dialer.
pub fn argv_for(link: &PeerLink, local_name: &str) -> Result<Vec<String>, String> {
    if !valid_local_name(local_name) { return Err(format!("peer name {local_name:?} must match {LOCAL_NAME_PATTERN}")); }
    let (awui_path, docker) = match link {
        PeerLink::Tls { .. } => return Err("a TLS mesh peer is dialed, not spawned".into()),
        PeerLink::Ssh { awui_path, .. } => (awui_path, false),
        PeerLink::Docker { awui_path, .. } => (awui_path, true),
    };
    if awui_path.as_deref().is_some_and(|path| !clean_one_line(path)) { return Err("awui_path must not hold a newline or a NUL".into()); }
    if docker && awui_path.as_deref().is_some_and(|path| path.starts_with('-')) { return Err("awui_path must not start with '-'".into()); }
    let awui_path = awui_path.as_deref().unwrap_or("awui");
    match link {
        PeerLink::Docker { container, engine, .. } => {
            if !matches!(container.bytes().next(), Some(byte) if byte.is_ascii_alphanumeric()) || !container.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'.' | b'-')) { return Err(format!("container {container:?} must match {CONTAINER_PATTERN}")); }
            Ok([engine.unwrap_or(ContainerEngine::Docker).program(), "exec", "-i", container, awui_path, "peer", "serve-stdio", "--peer", local_name].into_iter().map(str::to_string).collect())
        }
        PeerLink::Ssh { host, ssh_opts, .. } => ssh_remote_argv(host, ssh_opts.as_deref(), &format!("{} peer serve-stdio --peer {}", shell_quote(awui_path)?, shell_quote(local_name)?)),
        PeerLink::Tls { .. } => unreachable!("the TLS form was refused before command construction"),
    }
}

#[derive(Default)]
struct DiagnosticTail { bytes: VecDeque<u8> }
impl DiagnosticTail {
    fn append(&mut self, chunk: &[u8]) {
        if chunk.len() >= STDERR_TAIL_BYTES { self.bytes.clear(); self.bytes.extend(&chunk[chunk.len() - STDERR_TAIL_BYTES..]); return; }
        while self.bytes.len() + chunk.len() > STDERR_TAIL_BYTES { self.bytes.pop_front(); }
        self.bytes.extend(chunk);
    }
    fn text(&self) -> String {
        let bytes = self.bytes.iter().copied().collect::<Vec<_>>();
        let decoded = String::from_utf8_lossy(&bytes);
        // Retain damaged bytes as replacement characters without exceeding the text cap.
        let mut start = decoded.len().saturating_sub(STDERR_TAIL_BYTES);
        while !decoded.is_char_boundary(start) { start += 1; }
        decoded[start..].to_string()
    }
}

struct Lifecycle {
    child: Child,
    exit: Option<ChildExit>,
    stderr: Option<tokio::task::JoinHandle<()>>,
    diagnostic_flush: tokio::sync::watch::Receiver<bool>,
}

/// The process's terminal state, or this particular wait running out of time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChildExit {
    Exited { code: i32 },
    Signalled { signal: Option<i32> },
    WaitFailed { message: String },
    TimedOut,
}

/// Direct fd ownership: stdout is this peer's input, stdin its output. stderr never mixes in.
pub struct SpawnedLink {
    pub input: ChildStdout,
    pub output: ChildStdin,
    lifecycle: Arc<Mutex<Lifecycle>>,
    diagnostics: Arc<std::sync::Mutex<DiagnosticTail>>,
}
impl SpawnedLink {
    async fn diagnostics_tail(&self) -> String { self.diagnostics.lock().unwrap_or_else(|error| error.into_inner()).text() }

    /// The full retained diagnostic tail, capped at 8 KiB. It is not a protocol stream.
    pub async fn stderr_tail(&self) -> String { self.diagnostics_tail().await }

    /// Stop this child. Dropping its owner also kills it, including during cancellation.
    pub async fn kill(&self) -> Result<(), std::io::Error> {
        let mut lifecycle = self.lifecycle.lock().await;
        if lifecycle.exit.is_none() { lifecycle.child.start_kill()?; }
        Ok(())
    }

    /// Wait without risking an unbounded status or diagnostic-pipe read. A timeout does not kill.
    pub async fn wait(&mut self, timeout: Duration) -> ChildExit { wait_for_exit(&self.lifecycle, Some(timeout)).await }

    /// Couple the two protocol fds unchanged into StreamPeer; stderr and lifetime stay separate.
    /// Keep PeerProcess alive alongside the StreamPeer: dropping it kills and reaps the child.
    pub fn into_peer(self) -> (StreamPeer, PeerProcess) {
        let Self { input, output, lifecycle, diagnostics } = self;
        let stream = tokio::io::join(input, output);
        let peer = StreamPeer::new(stream, false, None, None);
        let monitor_lifecycle = lifecycle.clone();
        let monitor = tokio::spawn(async move { wait_for_exit(&monitor_lifecycle, None).await });
        (peer, PeerProcess { lifecycle, diagnostics, monitor, exit: None })
    }
}

/// The child's retained owner while StreamPeer owns its protocol descriptors.
pub struct PeerProcess {
    lifecycle: Arc<Mutex<Lifecycle>>,
    diagnostics: Arc<std::sync::Mutex<DiagnosticTail>>,
    monitor: tokio::task::JoinHandle<ChildExit>,
    exit: Option<ChildExit>,
}
impl PeerProcess {
    pub async fn stderr_tail(&self) -> String { self.diagnostics.lock().unwrap_or_else(|error| error.into_inner()).text() }
    pub async fn kill(&self) -> Result<(), std::io::Error> {
        let mut lifecycle = self.lifecycle.lock().await;
        if lifecycle.exit.is_none() { lifecycle.child.start_kill()?; }
        Ok(())
    }
    pub async fn wait(&mut self, timeout: Duration) -> ChildExit {
        if let Some(exit) = &self.exit { return exit.clone(); }
        let result = match tokio::time::timeout(timeout, &mut self.monitor).await {
            Ok(Ok(exit)) => exit,
            Ok(Err(error)) => ChildExit::WaitFailed { message: error.to_string() },
            Err(_) => ChildExit::TimedOut,
        };
        if result != ChildExit::TimedOut { self.exit = Some(result.clone()); }
        result
    }
}
impl Drop for PeerProcess {
    fn drop(&mut self) {
        // Aborting the one lifecycle future drops its async mutex and its Child. kill_on_drop
        // terminates the process without taking a synchronous lock on the async runtime thread.
        self.monitor.abort();
    }
}

fn direct_launch(argv: &[String]) -> Result<Child, String> {
    let Some(program) = argv.first() else { return Err("a spawned peer needs a program".into()); };
    Command::new(program).args(&argv[1..]).stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).kill_on_drop(true).spawn().map_err(|error| format!("cannot spawn peer transport with {program}: {error}"))
}

/// The only part of the caller's environment record a spawned link is handed explicitly: the
/// program search path, so `docker`/`ssh` resolve the way the person's own shell would. The
/// rest of the child's environment is this process's, exactly as TypeScript's spawn leaves it.
pub const LINK_ENV: [&str; 1] = ["PATH"];

fn launch_on_path(argv: &[String], path: Option<&std::ffi::OsStr>) -> Result<Child, String> {
    let Some(program) = argv.first() else { return Err("a spawned peer needs a program".into()); };
    let mut command = Command::new(program);
    // With PATH set on the command, std resolves the program through that PATH, not ours.
    if let Some(path) = path { command.env(LINK_ENV[0], path); }
    command.args(&argv[1..]).stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).kill_on_drop(true).spawn().map_err(|error| format!("cannot spawn peer transport with {program}: {error}"))
}

fn spawn_link_with(link: &PeerLink, local_name: &str, launch: impl FnOnce(&[String]) -> Result<Child, String>) -> Result<SpawnedLink, String> {
    let argv = argv_for(link, local_name)?;
    let mut child = launch(&argv)?;
    let input = child.stdout.take().ok_or_else(|| "the peer child has no piped stdout".to_string())?;
    let output = child.stdin.take().ok_or_else(|| "the peer child has no piped stdin".to_string())?;
    let stderr = child.stderr.take().ok_or_else(|| "the peer child has no piped stderr".to_string())?;
    let diagnostics = Arc::new(std::sync::Mutex::new(DiagnosticTail::default()));
    let (flushed, diagnostic_flush) = tokio::sync::watch::channel(false);
    let stderr = tokio::spawn(drain_stderr(stderr, diagnostics.clone(), flushed));
    Ok(SpawnedLink { input, output, lifecycle: Arc::new(Mutex::new(Lifecycle { child, exit: None, stderr: Some(stderr), diagnostic_flush })), diagnostics })
}

/// Start a stdio worker directly. Validation always finishes before a process is launched.
pub fn spawn_link(link: &PeerLink, local_name: &str) -> Result<SpawnedLink, String> { spawn_link_with(link, local_name, direct_launch) }
/// The same start, with the program search path taken from the caller's environment record
/// (the CLI's `Env`) rather than this process's; `None` leaves the process's PATH in force.
pub fn spawn_link_on_path(link: &PeerLink, local_name: &str, path: Option<&std::ffi::OsStr>) -> Result<SpawnedLink, String> { spawn_link_with(link, local_name, |argv| launch_on_path(argv, path)) }

async fn drain_stderr(mut stderr: ChildStderr, diagnostics: Arc<std::sync::Mutex<DiagnosticTail>>, flushed: tokio::sync::watch::Sender<bool>) {
    use tokio::io::AsyncReadExt as _;
    let mut buffer = [0_u8; 4096];
    loop {
        match stderr.read(&mut buffer).await {
            Ok(0) | Err(_) => break,
            Ok(count) => diagnostics.lock().unwrap_or_else(|error| error.into_inner()).append(&buffer[..count]),
        }
    }
    flushed.send_replace(true);
}

async fn wait_for_exit(lifecycle: &Arc<Mutex<Lifecycle>>, timeout: Option<Duration>) -> ChildExit {
    let deadline = timeout.map(|limit| tokio::time::Instant::now() + limit);
    let waiting = async {
        loop {
            let mut state = lifecycle.lock().await;
            if let Some(exit) = &state.exit { return exit.clone(); }
            // Never retain the lock across Child::wait: cancelling a timed wait must
            // still let kill() signal the child. The monitor then owns the actual reap.
            match state.child.try_wait() {
                Ok(Some(status)) => {
                    let exit = match status.code() {
                        Some(code) => ChildExit::Exited { code },
                        None => {
                            #[cfg(unix)]
                            let signal = std::os::unix::process::ExitStatusExt::signal(&status);
                            #[cfg(not(unix))]
                            let signal = None;
                            ChildExit::Signalled { signal }
                        }
                    };
                    state.exit = Some(exit.clone());
                    if let Some(stderr) = state.stderr.take() {
                        // Descendants may hold the diagnostic writer open. Process exit still wins at the deadline.
                        tokio::select! {
                            result = stderr => { let _ = result; }
                            () = diagnostics_flushed(&state.diagnostic_flush) => {},
                        }
                    }
                    return exit;
                }
                Err(error) => {
                    let exit = ChildExit::WaitFailed { message: error.to_string() };
                    state.exit = Some(exit.clone());
                    return exit;
                }
                Ok(None) => drop(state),
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };
    match deadline {
        Some(deadline) => tokio::time::timeout_at(deadline, waiting).await.unwrap_or(ChildExit::TimedOut),
        None => waiting.await,
    }
}

async fn diagnostics_flushed(flushed: &tokio::sync::watch::Receiver<bool>) {
    let mut flushed = flushed.clone();
    while !*flushed.borrow_and_update() { if flushed.changed().await.is_err() { break; } }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ssh(host: &str) -> PeerLink { PeerLink::Ssh { host: host.into(), ssh_opts: None, awui_path: None } }
    fn docker(container: &str) -> PeerLink { PeerLink::Docker { container: container.into(), engine: None, awui_path: None } }
    fn entry(ssh: Option<&str>, docker: Option<&str>, tls: Option<&str>) -> PeerEntry {
        PeerEntry { name: "studio".into(), ssh: ssh.map(str::to_string), docker: docker.map(str::to_string), tls: tls.map(str::to_string), ssh_opts: None, awui_path: None, engine: None, inbound_policy: None }
    }

    #[test]
    fn shell_quoting_keeps_an_entire_remote_token_literal() {
        let cases = [
            ("awui", "'awui'"), ("/usr/local/bin/awui", "'/usr/local/bin/awui'"), ("", "''"),
            ("a b", "'a b'"), ("$(touch /tmp/pwned)", "'$(touch /tmp/pwned)'"),
            ("`id`", "'`id`'"), ("\"x\"; rm -rf /", "'\"x\"; rm -rf /'"),
            ("$HOME", "'$HOME'"), ("it's", "'it'\\''s'"), ("'", "''\\'''"),
        ];
        for (input, expected) in cases { assert_eq!(shell_quote(input).unwrap(), expected, "input: {input:?}"); }
        for invalid in ["a\nb", "a\rb", "a\0b"] { assert!(shell_quote(invalid).unwrap_err().contains("shell-quoted"), "input: {invalid:?}"); }
    }

    #[test]
    fn link_of_trims_fields_and_refuses_ambiguous_transports() {
        let mut peer = entry(Some(" alice@lab-vm-3 "), None, None);
        peer.ssh_opts = Some(vec!["-p".into(), "2222".into()]);
        peer.awui_path = Some("/opt/awui".into());
        assert_eq!(link_of(&peer).unwrap(), PeerLink::Ssh { host: "alice@lab-vm-3".into(), ssh_opts: Some(vec!["-p".into(), "2222".into()]), awui_path: Some("/opt/awui".into()) });
        let mut container = entry(None, Some(" awui-worker "), None);
        container.engine = Some("podman".into());
        assert_eq!(link_of(&container).unwrap(), PeerLink::Docker { container: "awui-worker".into(), engine: Some(ContainerEngine::Podman), awui_path: None });
        assert_eq!(link_of(&entry(None, None, Some(" 10.0.0.9:4784 "))).unwrap(), PeerLink::Tls { address: "10.0.0.9:4784".into() });
        assert!(link_of(&entry(None, None, None)).unwrap_err().contains("neither ssh, docker, nor tls"));
        assert!(link_of(&entry(Some("a"), Some("b"), None)).unwrap_err().contains("both ssh and docker"));
        assert!(link_of(&entry(Some("a"), None, Some("b:1"))).unwrap_err().contains("both ssh and tls"));
        assert!(link_of(&entry(None, Some("b"), Some("c:1"))).unwrap_err().contains("both docker and tls"));
        assert!(link_of(&entry(Some(" "), None, None)).unwrap_err().contains("neither"));
    }

    #[test]
    fn ssh_and_docker_argv_match_the_typescript_words_exactly() {
        assert_eq!(argv_for(&ssh("lab-vm-3"), "studio").unwrap(), [
            "ssh", "-T", "-o", "BatchMode=yes", "-o", "ServerAliveInterval=15", "-o", "ServerAliveCountMax=4", "--", "lab-vm-3", "'awui' peer serve-stdio --peer 'studio'",
        ]);
        let mut custom = ssh("alice@lab-vm-3");
        let PeerLink::Ssh { ssh_opts, awui_path, .. } = &mut custom else { unreachable!() };
        *ssh_opts = Some(vec!["-p".into(), "2222".into(), "-i".into(), "/keys/lab".into()]);
        *awui_path = Some("/opt/aw ui's bin/awui".into());
        assert_eq!(argv_for(&custom, "studio-2").unwrap(), [
            "ssh", "-T", "-o", "BatchMode=yes", "-o", "ServerAliveInterval=15", "-o", "ServerAliveCountMax=4",
            "-p", "2222", "-i", "/keys/lab", "--", "alice@lab-vm-3", "'/opt/aw ui'\\''s bin/awui' peer serve-stdio --peer 'studio-2'",
        ]);
        assert_eq!(argv_for(&docker("awui-worker"), "studio").unwrap(), ["docker", "exec", "-i", "awui-worker", "awui", "peer", "serve-stdio", "--peer", "studio"]);
        let podman = PeerLink::Docker { container: "awui_worker.1".into(), engine: Some(ContainerEngine::Podman), awui_path: Some("/opt/awui".into()) };
        assert_eq!(argv_for(&podman, "studio").unwrap(), ["podman", "exec", "-i", "awui_worker.1", "/opt/awui", "peer", "serve-stdio", "--peer", "studio"]);
        let tls = PeerLink::Tls { address: "10.0.0.9:4784".into() };
        assert_eq!(argv_for(&tls, "studio").unwrap_err(), "a TLS mesh peer is dialed, not spawned");
        assert!(spawn_link_with(&tls, "studio", |_| panic!("TLS must not launch a process")).is_err());
        assert!(ssh_remote_argv("h", Some(&[]), "'awui' peer bootstrap --run").unwrap().ends_with(&["--".into(), "h".into(), "'awui' peer bootstrap --run".into()]));
    }

    #[test]
    fn hostile_or_malformed_values_are_refused_without_running_a_process() {
        for host in ["-oProxyCommand=touch /tmp/x", "lab vm", "lab\nvm", "", "-host", "host/else"] {
            assert!(argv_for(&ssh(host), "n").unwrap_err().contains("ssh host"), "host: {host:?}");
        }
        for container in ["-v/etc:/etc", "awui worker", "", "_container", "container/path"] {
            assert!(argv_for(&docker(container), "n").unwrap_err().contains("container"), "container: {container:?}");
        }
        for name in ["a/b", "a b", "", "é"] { assert!(argv_for(&ssh("h"), name).unwrap_err().contains("peer name"), "name: {name:?}"); }
        assert!(argv_for(&ssh("h"), &"x".repeat(65)).unwrap_err().contains("peer name"));
        assert!(argv_for(&ssh("h"), &"x".repeat(64)).is_ok());
        let mut option = ssh("h");
        if let PeerLink::Ssh { ssh_opts, .. } = &mut option { *ssh_opts = Some(vec!["-p 22\nrm -rf /".into()]); }
        assert!(argv_for(&option, "n").unwrap_err().contains("ssh option"));
        let mut path = ssh("h");
        if let PeerLink::Ssh { awui_path, .. } = &mut path { *awui_path = Some("awui\nrm -rf /".into()); }
        assert!(argv_for(&path, "n").unwrap_err().contains("awui_path"));
        let mut path = docker("c");
        if let PeerLink::Docker { awui_path, .. } = &mut path { *awui_path = Some("-entrypoint".into()); }
        assert!(argv_for(&path, "n").unwrap_err().contains("awui_path"));
        for invalid in ["h\n", "h\0"] { assert!(check_ssh_dest(invalid, None).is_err()); }
        assert!(check_ssh_dest("h", Some(&["-p\0bad".into()])).is_err());
        assert!(spawn_link_with(&ssh("-bad"), "name", |_| panic!("invalid input must not launch a process")).is_err());
    }

    #[test]
    fn synthetic_local_test_child() {
        if std::env::var_os("AWUI_MESH_TEST_CHILD").is_none() { return; }
        use std::io::{BufRead as _, Read as _, Write as _};
        let root = std::env::var_os("AWUI_MESH_TEST_ROOT").expect("fixture root");
        let root = std::path::Path::new(&root);
        let args = std::env::var("AWUI_MESH_TEST_ARGV").expect("validated parent argv");
        std::fs::write(root.join("argv"), &args).unwrap();
        match std::env::var("AWUI_MESH_TEST_MODE").as_deref() {
            Ok("stdio") => {
                let mut stderr = std::io::stderr().lock();
                for byte in [b'a'; 4096].into_iter().chain(std::iter::repeat_n(b'b', 12 * 1024)) { stderr.write_all(&[byte]).unwrap(); }
                stderr.write_all(b"tail-marker").unwrap();
                std::io::stdout().write_all(crate::rpc::PREAMBLE).unwrap();
                std::io::stdout().flush().unwrap();
                let mut input = String::new();
                std::io::stdin().lock().read_line(&mut input).unwrap();
                assert!(input.contains("peer.ping"), "unexpected request: {input}");
                std::io::stdout().write_all(b"{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":{\"actual\":\"stdio\"}}\n").unwrap();
                std::io::stdout().flush().unwrap();
                std::process::exit(23);
            }
            Ok("exit") => {
                let mut input = Vec::new();
                std::io::stdin().read_to_end(&mut input).unwrap();
                std::process::exit(7);
            }
            Ok("wait") if cfg!(unix) => {
                let ignored = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
                signal_hook::flag::register(signal_hook::consts::SIGTERM, ignored.clone()).unwrap();
                eprintln!("synthetic wait pid={}", std::process::id());
                std::fs::write(root.join("started"), std::process::id().to_string()).unwrap();
                while !ignored.load(std::sync::atomic::Ordering::SeqCst) { std::thread::park_timeout(Duration::from_millis(10)); }
                std::fs::write(root.join("sigterm"), "ignored").unwrap();
                loop { std::thread::park_timeout(Duration::from_secs(1)); }
            }
            _ => std::process::exit(86),
        }
    }

    fn synthetic_child(link: &PeerLink, root: &std::path::Path, mode: &str) -> SpawnedLink {
        spawn_link_with(link, "plainLocal", |argv| {
            let mut command = Command::new(std::env::current_exe().unwrap());
            command.args(["--exact", "spawn::tests::synthetic_local_test_child", "--nocapture"]);
            // A current libtest process is the local worker fixture. It records the argv that
            // argv_for produced before this test-only executable replacement.
            command.env("AWUI_MESH_TEST_CHILD", "1").env("AWUI_MESH_TEST_ROOT", root).env("AWUI_MESH_TEST_ARGV", serde_json::to_string(argv).unwrap()).env("AWUI_MESH_TEST_MODE", mode);
            command.stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).kill_on_drop(true).spawn().map_err(|error| error.to_string())
        }).unwrap()
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn synthetic_local_child_proves_argument_pipes_stderr_cap_and_exit() {
        let root = std::env::temp_dir().join(format!("awui-mesh-spawn-{}", rand::random::<u64>()));
        tokio::fs::create_dir_all(&root).await.unwrap();
        let link = synthetic_child(&docker("synthetic-local"), &root, "stdio");
        let (peer, mut process) = link.into_peer();
        assert_eq!(peer.request("peer.ping", serde_json::json!({})).await.unwrap(), serde_json::json!({"actual":"stdio"}));
        assert_eq!(process.wait(Duration::from_secs(2)).await, ChildExit::Exited { code: 23 });
        let argv: Vec<String> = serde_json::from_str(&tokio::fs::read_to_string(root.join("argv")).await.unwrap()).unwrap();
        assert_eq!(argv, ["docker", "exec", "-i", "synthetic-local", "awui", "peer", "serve-stdio", "--peer", "plainLocal"]);
        assert_eq!(process.stderr_tail().await.len(), STDERR_TAIL_BYTES);
        assert!(process.stderr_tail().await.starts_with('b'));
        assert!(process.stderr_tail().await.ends_with("tail-marker"));
        assert_eq!(process.wait(Duration::ZERO).await, ChildExit::Exited { code: 23 });
        peer.close("closed");
        let _ = tokio::fs::remove_dir_all(root).await;
    }

    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn ignored_sigterm_does_not_block_an_independent_sigkill_and_reap() {
        let root = std::env::temp_dir().join(format!("awui-mesh-spawn-wait-{}", rand::random::<u64>()));
        tokio::fs::create_dir_all(&root).await.unwrap();
        let link = synthetic_child(&docker("synthetic-local"), &root, "wait");
        let (peer, mut process) = link.into_peer();
        let pid: u32 = tokio::time::timeout(Duration::from_secs(2), async {
            loop {
                if let Ok(pid) = tokio::fs::read_to_string(root.join("started")).await { break pid.parse().unwrap(); }
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        }).await.expect("child did not install its SIGTERM handler");
        assert_eq!(process.wait(Duration::from_millis(20)).await, ChildExit::TimedOut);
        // SAFETY: this positive PID belongs only to the fixture child spawned above.
        assert_eq!(unsafe { libc::kill(pid as i32, libc::SIGTERM) }, 0);
        // wait_for_exit polls process state; it must not report a termination that
        // has not happened or remain locked when its own timed wait is cancelled.
        tokio::time::timeout(Duration::from_secs(1), async {
            while tokio::fs::read_to_string(root.join("sigterm")).await.is_err() {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        }).await.expect("child did not report its ignored SIGTERM");
        // SAFETY: signal zero only tests the fixture PID's existence; it sends no signal.
        assert_eq!(unsafe { libc::kill(pid as i32, 0) }, 0, "the fixture exited after SIGTERM");
        assert_eq!(process.wait(Duration::ZERO).await, ChildExit::TimedOut);
        tokio::time::timeout(Duration::from_secs(1), process.kill()).await.expect("kill blocked behind the timed-out monitor").unwrap();
        assert_eq!(process.wait(Duration::from_secs(2)).await, ChildExit::Signalled { signal: Some(libc::SIGKILL) });
        peer.close("closed");
        drop(peer);
        // A subsequent PID could be reused, but at this instant this PID is still the
        // reaped child's former ID. ESRCH, rather than a zombie's successful probe,
        // proves that process death was accompanied by a wait in the retained monitor.
        // SAFETY: signal zero neither affects the fixture nor any successor process.
        assert_eq!(unsafe { libc::kill(pid as i32, 0) }, -1, "child {pid} still exists after reaping");
        let _ = tokio::fs::remove_dir_all(root).await;
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_link_resolves_its_program_through_the_given_path_only() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("awui-spawn-path-{}", rand::random::<u64>()));
        std::fs::create_dir_all(&dir).unwrap();
        let script = dir.join("docker");
        std::fs::write(&script, "#!/bin/sh\necho \"fake docker: $*\" >&2\nexit 3\n").unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        let mut spawned = spawn_link_on_path(&docker("box"), "studio", Some(dir.as_os_str())).unwrap();
        assert_eq!(spawned.wait(Duration::from_secs(10)).await, ChildExit::Exited { code: 3 });
        assert_eq!(spawned.stderr_tail().await, "fake docker: exec -i box awui peer serve-stdio --peer studio\n");
        assert_eq!(LINK_ENV, ["PATH"]);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
