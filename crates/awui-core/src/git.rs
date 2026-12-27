//! The hardened process boundary for git (`src/server/git.ts`). Callers choose
//! the program, arguments, working directory and accepted exits; no inherited
//! `GIT_*` may redirect the operation, and no hooks, fsmonitor or automatic gc
//! runs. Output is collected with an upper bound and every child has a deadline.

use std::path::Path;
use std::process::Stdio;
use std::time::Duration;
use tokio::process::Command;

const DEFAULT_TIMEOUT: Duration = Duration::from_secs(120);
const DEFAULT_OUTPUT_BYTES: usize = 64 * 1024 * 1024;

/// What one successful or deliberately accepted git invocation returned.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Output {
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    pub code: Option<i32>,
}

/// A refusal from the process boundary. It is shown to the caller, not logged
/// here: stderr can mention a remote's URL, and this layer never records it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    pub message: String,
    pub code: Option<i32>,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Error {}

/// One process's limits and exits that are answers instead of failures.
#[derive(Debug, Clone)]
pub struct Options<'a> {
    pub timeout: Duration,
    pub ok_exit: &'a [i32],
    pub max_output: usize,
    pub input: Option<Vec<u8>>,
    /// The one explicitly permitted inherited-looking GIT_* override: a private temporary index.
    /// Nothing else from the caller's environment can redirect the repository.
    pub index_file: Option<std::path::PathBuf>,
}

impl Default for Options<'_> {
    fn default() -> Self {
        Self { timeout: DEFAULT_TIMEOUT, ok_exit: &[], max_output: DEFAULT_OUTPUT_BYTES, input: None, index_file: None }
    }
}

/// Run git with exactly the program in `program`, resolving "git" through PATH
/// when that is what the server uses. Tests provide a stand-in by explicit path.
pub async fn run(program: &Path, cwd: &Path, args: &[String], options: Options<'_>) -> Result<Output, Error> {
    run_command(program, cwd, args, options).await
}

/// The same hardening for gh: its own credentials stay in its own files, while
/// inherited GIT_* variables and interactive prompts stay out of this call.
pub async fn run_gh(program: &Path, cwd: &Path, args: &[String], options: Options<'_>) -> Result<Output, Error> {
    run_command(program, cwd, args, options).await
}

async fn run_command(program: &Path, cwd: &Path, args: &[String], options: Options<'_>) -> Result<Output, Error> {
    let mut command = Command::from(crate::process::command(&program.to_string_lossy(), &[]));
    command
        .current_dir(cwd)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .env_remove("GIT_OBJECT_DIRECTORY")
        .env_remove("GIT_ALTERNATE_OBJECT_DIRECTORIES")
        .env_remove("GIT_COMMON_DIR")
        .env_remove("GIT_NAMESPACE")
        .env_remove("GIT_PREFIX")
        .env_remove("GIT_CEILING_DIRECTORIES")
        .env_remove("GIT_DISCOVERY_ACROSS_FILESYSTEM")
        .env_remove("GIT_CONFIG")
        .env_remove("GIT_CONFIG_GLOBAL")
        .env_remove("GIT_CONFIG_SYSTEM")
        .env_remove("GIT_CONFIG_NOSYSTEM")
        .env_remove("GIT_CONFIG_COUNT")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GH_PROMPT_DISABLED", "1")
        .stdin(if options.input.is_some(){Stdio::piped()}else{Stdio::null()})
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    // Remove every GIT_* variable, including the numbered GIT_CONFIG_KEY_*/VALUE_*
    // family and future additions; the explicit no-prompt setting is the exception.
    for (key, _) in std::env::vars_os() {
        if key.to_string_lossy().starts_with("GIT_") && key != "GIT_TERMINAL_PROMPT" && (key != "GIT_INDEX_FILE" || options.index_file.is_none()) {
            command.env_remove(key);
        }
    }
    if let Some(index)=options.index_file.as_ref() { command.env("GIT_INDEX_FILE",index); }
    command.args(hardened_args(program, args));
    let mut child = command.spawn().map_err(|error| Error { message: spawn_message(program, &error), code: None })?;
    let deadline = tokio::time::Instant::now() + options.timeout;
    if let Some(input)=options.input {
        use tokio::io::AsyncWriteExt;
        // Under the same deadline: input larger than the pipe blocks for good if the child stops
        // reading. Dropping `child` on the way out kills it (kill_on_drop).
        if let Some(mut stdin)=child.stdin.take(){
            match tokio::time::timeout_at(deadline, stdin.write_all(&input)).await {
                Ok(written) => written.map_err(|error|Error {code:None,message:error.to_string()})?,
                Err(_) => return Err(Error { message: format!("{} did not take its input in {:.0} s", program.display(), options.timeout.as_secs_f64()), code: None }),
            }
        }
    }
    // Output collection is itself a future, but it must not become additional stack inside a
    // caller's future. A JoinTask keeps its child and both readers bounded on the Tokio heap.
    let collecting = tokio::spawn(collect(child, options.max_output));
    let abort = collecting.abort_handle();
    let collected = tokio::time::timeout_at(deadline, collecting).await;
    // Dropping a JoinHandle detaches its task rather than ending it: abort it, so the task (and
    // the child it owns, through kill_on_drop) goes when the deadline passes.
    if collected.is_err() { abort.abort(); }
    match collected {
        Ok(Ok(Ok((status, stdout, stderr)))) if status.success() || status.code().is_some_and(|code| options.ok_exit.contains(&code)) => {
            Ok(Output { stdout, stderr, code: status.code() })
        }
        Ok(Ok(Ok((status, _, stderr)))) => Err(Error { message: failure_text(&String::from_utf8_lossy(&stderr), status.code()), code: status.code() }),
        Ok(Ok(Err(message))) => Err(Error { message, code: None }),
        Ok(Err(error)) => Err(Error { message: error.to_string(), code: None }),
        // The aborted collection drops the child, and kill_on_drop ends it.
        Err(_) => Err(Error { message: format!("{} did not finish in {:.0} s", program.display(), options.timeout.as_secs_f64()), code: None }),
    }
}

/// Arguments before git's own command disable hooks, fsmonitor and auto-gc;
/// gh receives no such options. `--literal-pathspecs` is part of this boundary:
/// an input that later becomes a path can never be parsed as pathspec magic.
fn hardened_args<'a>(program: &Path, args: &'a [String]) -> Vec<&'a str> {
    let mut out = Vec::with_capacity(args.len() + 7);
    if program.file_name().is_some_and(|name| name.to_string_lossy().starts_with("git")) {
        out.extend([
            "-c",
            "core.fsmonitor=false",
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "gc.auto=0",
            "--literal-pathspecs",
        ]);
    }
    out.extend(args.iter().map(String::as_str));
    out
}

fn spawn_message(program: &Path, error: &std::io::Error) -> String {
    if error.kind() == std::io::ErrorKind::NotFound {
        format!("spawn {} ENOENT", program.display())
    } else {
        error.to_string()
    }
}

/// Read both pipes concurrently. Past the cap the child is stopped, so a broken
/// tool cannot fill memory or leave the caller holding an unbounded document.
async fn collect(child: tokio::process::Child, cap: usize) -> Result<(std::process::ExitStatus, Vec<u8>, Vec<u8>), String> {
    let mut child = child;
    let stdout = child.stdout.take().ok_or_else(|| "The tool's stdout was not captured".to_string())?;
    let stderr = child.stderr.take().ok_or_else(|| "The tool's stderr was not captured".to_string())?;
    let (out, err, status) = tokio::join!(read_bounded(stdout, cap), read_bounded(stderr, 64 * 1024), child.wait());
    let out = out?;
    let err = err?;
    let status = status.map_err(|error| error.to_string())?;
    Ok((status, out, err))
}

async fn read_bounded(mut reader: impl tokio::io::AsyncRead + Unpin, cap: usize) -> Result<Vec<u8>, String> {
    use tokio::io::AsyncReadExt;
    let mut bytes = Vec::new();
    let mut chunk = [0u8; 16 * 1024];
    loop {
        let count = reader.read(&mut chunk).await.map_err(|error| error.to_string())?;
        if count == 0 {
            break;
        }
        if bytes.len().saturating_add(count) > cap {
            return Err(format!("The tool produced more than {cap} bytes of output"));
        }
        bytes.extend_from_slice(&chunk[..count]);
    }
    Ok(bytes)
}

/// Only the first three stderr lines reach a refusal. No credentials or whole
/// tool transcript are logged; this matches gh's user-facing failure wording.
pub fn failure_text(stderr: &str, code: Option<i32>) -> String {
    let text = stderr.trim().lines().take(3).map(str::trim).filter(|line| !line.is_empty()).collect::<Vec<_>>().join(" ");
    if !text.is_empty() {
        text
    } else {
        code.map_or_else(|| "The external tool failed".to_string(), |code| format!("The external tool exited with status {code}"))
    }
}

/// Text read from a captured git result; UTF-8 replacement is intentional for
/// branch names and diagnostics (patch operations use the `Vec<u8>` instead).
pub fn text(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).to_string()
}

/// Text plus both captured streams: a caller deliberately tolerating an exit can
/// inspect warnings, while this boundary still bounds and hardens the command.
pub fn detailed_text(output: &Output) -> (String, String) {
    (String::from_utf8_lossy(&output.stdout).to_string(), String::from_utf8_lossy(&output.stderr).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn binary_input_is_piped_without_a_shell() {
        let runtime=tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        runtime.block_on(async{let out=run(Path::new("cat"),Path::new("/"),&[],Options {input:Some(vec![0,1,2,255]),..Default::default()}).await.unwrap();assert_eq!(out.stdout,vec![0,1,2,255]);});
    }

    #[test]
    fn git_is_hardened_before_the_command_and_paths_stay_literal() {
        let args = vec!["status".to_string(), ":(top)**".to_string()];
        let first: Vec<&str> = hardened_args(Path::new("git"), &args);
        assert_eq!(first, vec!["-c", "core.fsmonitor=false", "-c", "core.hooksPath=/dev/null", "-c", "gc.auto=0", "--literal-pathspecs", "status", ":(top)**"]);
        let gh: Vec<&str> = hardened_args(Path::new("gh"), &args);
        assert_eq!(gh, args);
    }

    #[test]
    fn the_explicit_temporary_index_survives_ambient_git_stripping() {
        let root=std::env::temp_dir().join(format!("awui-git-index-{}",rand::random::<u64>()));std::fs::create_dir_all(&root).unwrap();
        let output=std::process::Command::new("git").current_dir(&root).args(["init","-q"]).output().unwrap();assert!(output.status.success());
        let result=tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(async {
            run(Path::new("git"),&root,&["write-tree".into()],Options{index_file:Some(root.join("private-index")),..Default::default()}).await
        });
        assert!(result.is_ok(),"{result:?}");
        assert!(root.join("private-index").is_file());assert!(!root.join(".git/index").exists());
        let _=std::fs::remove_dir_all(root);
    }

    #[cfg(unix)]
    #[test]
    fn a_malicious_commit_hook_never_runs() {
        use std::os::unix::fs::PermissionsExt;
        let root=std::env::temp_dir().join(format!("awui-git-hook-{}",rand::random::<u64>()));std::fs::create_dir_all(&root).unwrap();
        let run=|args: &[&str]| {
            let args=args.iter().map(|arg|(*arg).to_string()).collect::<Vec<_>>();
            tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(super::run(Path::new("git"),&root,&args,Options::default())).unwrap()
        };
        run(&["init","-q"]);run(&["-c","core.hooksPath=.git/hooks","config","user.email","hook-test@awui.local"]);run(&["-c","core.hooksPath=.git/hooks","config","user.name","Hook test"]);
        let marker=root.join("hook-ran");
        let hook=root.join(".git/hooks/pre-commit");
        std::fs::write(&hook,format!("#!/bin/sh\ntouch '{}'\n",marker.display())).unwrap();
        std::fs::set_permissions(&hook,std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::write(root.join("tracked.txt"),"committed without its hook\n").unwrap();
        run(&["add","--","tracked.txt"]);run(&["commit","-qm","hardened commit"]);
        assert!(!marker.exists(),"git executed the repository's pre-commit hook");
        assert_eq!(String::from_utf8(run(&["show","HEAD:tracked.txt"]).stdout).unwrap(),"committed without its hook\n");
        let _=std::fs::remove_dir_all(root);
    }

    #[test]
    fn diagnostics_are_bounded_without_losing_the_first_words() {
        assert_eq!(failure_text("first\nsecond\nthird\nfourth\n", Some(1)), "first second third");
        assert_eq!(failure_text("\n", Some(128)), "The external tool exited with status 128");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn an_overproducing_or_stuck_tool_is_stopped_at_its_bound() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("awui-git-bound-{}", rand::random::<u64>()));
        std::fs::create_dir(&dir).unwrap();
        let program = dir.join("gh-bound");
        std::fs::write(&program, "#!/bin/sh\nwhile :; do printf '12345678901234567890\\n'; done\n").unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        let started = std::time::Instant::now();
        let result = run_gh(&program, &dir, &[], Options { max_output: 64, ..Default::default() }).await;
        assert!(result.is_err());
        assert!(started.elapsed() < Duration::from_secs(3), "the capped tool stayed live");
        std::fs::write(&program, "#!/bin/sh\nsleep 30\n").unwrap();
        let result = run_gh(&program, &dir, &[], Options { timeout: Duration::from_millis(50), ..Default::default() }).await;
        assert!(result.is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A timed-out tool is gone, not left running detached; and one that never reads its input
    /// still answers by the deadline.
    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn a_timed_out_tool_is_killed_and_unread_input_is_bounded() {
        let dir = std::env::temp_dir().join(format!("awui-git-kill-{}", rand::random::<u64>()));
        std::fs::create_dir(&dir).unwrap();
        // Through sh, not as a program of its own: a file just written cannot be run while another test's
        // fork still holds it open ("Text file busy"), and the call would then fail before the tool started.
        let program = std::path::PathBuf::from("/bin/sh");
        let script = dir.join("gh-stuck");
        let args = [script.to_string_lossy().into_owned()];
        let pid_file = dir.join("pid");
        std::fs::write(&script, format!("#!/bin/sh\necho $$ > '{}'\nexec sleep 30\n", pid_file.display())).unwrap();
        let result = run_gh(&program, &dir, &args, Options { timeout: Duration::from_secs(1), ..Default::default() }).await;
        let message = result.unwrap_err().message;
        assert!(message.contains("did not finish"), "{message}");
        let pid = std::fs::read_to_string(&pid_file).unwrap().trim().to_string();
        let proc_entry = std::path::PathBuf::from(format!("/proc/{pid}"));
        let deadline = std::time::Instant::now() + Duration::from_secs(3);
        while proc_entry.exists() && std::time::Instant::now() < deadline { tokio::time::sleep(Duration::from_millis(20)).await; }
        assert!(!proc_entry.exists(), "the timed-out tool {pid} is still running");
        // Input past the pipe's buffer to a tool that never reads it.
        let started = std::time::Instant::now();
        let result = run_gh(&program, &dir, &args, Options { timeout: Duration::from_millis(300), input: Some(vec![b'x'; 4 << 20]), ..Default::default() }).await;
        assert!(result.is_err());
        assert!(started.elapsed() < Duration::from_secs(3), "unread input held the call past its deadline");
        let _ = std::fs::remove_dir_all(dir);
    }
}
