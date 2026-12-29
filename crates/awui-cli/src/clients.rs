//! The terminal clients behind the awui command, ported from src/server/clients.ts.
//! `awui tui` (or the binary run through an `atui` link) starts the native
//! `awui-tui` executable, never a leftover Bun wrapper or JS entry. Lookup order:
//! `AWUI_TUI_BIN`, an `awui-tui` beside this one, then the first on PATH. A
//! packaged binary carries the compiled client inside itself (build.rs embeds it
//! when AWUI_TUI_BINARY names one), materializing it into the state folder once so
//! an install without an external client still runs. `awui tern` is the one client
//! that is still JavaScript (Tern's SDK is): the binary carries it as one file
//! (scripts/build-tern.mjs), writes that into the state folder, and runs it with Bun,
//! else Node, from PATH. The spawner is injected so tests never need awui-tui built.
//! The child inherits this terminal, and this process reports its exit status.
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

use awui_core::config::Env;

/// A terminal client the command line can ask for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Client {
    Atui,
    Tern,
}

/// One client request: which client, and the arguments it keeps.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientRequest {
    pub client: Client,
    pub args: Vec<String>,
}

/// Which client a command line asks for: the binary linked as `atui` (every
/// argument), `awui tui …`, `awui tern …`, or `--tern` anywhere. None runs
/// something else (the server, a subcommand).
pub fn client_command(args: &[String], argv0: &str) -> Option<ClientRequest> {
    // Separators of both platforms, so a Windows-style argv0 is read the same everywhere.
    let name = argv0.rsplit(['/', '\\']).next().unwrap_or("");
    if name.trim_end_matches(".exe").eq_ignore_ascii_case("atui") {
        return Some(ClientRequest { client: Client::Atui, args: args.to_vec() });
    }
    if args.first().map(String::as_str) == Some("tui") {
        return Some(ClientRequest { client: Client::Atui, args: args[1..].to_vec() });
    }
    if args.first().map(String::as_str) == Some("tern") {
        return Some(ClientRequest { client: Client::Tern, args: args[1..].to_vec() });
    }
    if args.iter().any(|arg| arg == "--tern") {
        return Some(ClientRequest { client: Client::Tern, args: args.iter().filter(|arg| *arg != "--tern").cloned().collect() });
    }
    None
}

/// The native terminal client: `AWUI_TUI_BIN`, else `awui-tui` beside this
/// executable, else the first one on PATH. Its own install is the same file the
/// service install puts down.
pub fn tui_program(current_exe: &Path, env: &Env) -> Option<PathBuf> {
    let name = format!("awui-tui{}", std::env::consts::EXE_SUFFIX);
    if let Some(explicit) = env.non_empty("AWUI_TUI_BIN").map(PathBuf::from) {
        if explicit.is_file() {
            return Some(explicit);
        }
    }
    if let Some(dir) = current_exe.parent() {
        let beside = dir.join(&name);
        if beside.is_file() {
            return Some(beside);
        }
    }
    env.get("PATH")
        .unwrap_or("")
        .split(if cfg!(windows) { ';' } else { ':' })
        .filter(|entry| !entry.is_empty())
        .map(|entry| Path::new(entry).join(&name))
        .find(|candidate| candidate.is_file())
}

/// How a resolved client program is started; a test records calls instead of spawning.
pub trait Spawner {
    fn spawn(&mut self, program: &Path, args: &[String], vars: &[(&str, String)]) -> Result<i32, String>;
}

/// A real child sharing this terminal's streams.
pub struct ProcessSpawner;

impl Spawner for ProcessSpawner {
    fn spawn(&mut self, program: &Path, args: &[String], vars: &[(&str, String)]) -> Result<i32, String> {
        let status = Command::new(program)
            .args(args)
            .envs(vars.iter().map(|(name, value)| (name, value)))
            .stdin(std::process::Stdio::inherit())
            .stdout(std::process::Stdio::inherit())
            .stderr(std::process::Stdio::inherit())
            .status()
            .map_err(|error| format!("cannot run {}: {error}", program.display()))?;
        Ok(status.code().unwrap_or(1))
    }
}

/// An atui link chooses a native sibling without re-entering the server under another alias.
fn linked_native_program() -> Option<PathBuf> {
    let first = std::env::args_os().next()?;
    let original = PathBuf::from(first);
    if original.file_stem().and_then(|stem| stem.to_str()).is_some_and(|name| name.eq_ignore_ascii_case("atui")) {
        if original.parent().and_then(|dir| awui_core::platform::real_path(dir).ok()) == std::env::current_exe().ok().and_then(|exe| exe.parent().map(Path::to_path_buf)) {
            let bundle = if cfg!(windows) { "awui-tui.exe" } else { "awui-tui" };
            return original.parent().map(|dir| dir.join(bundle)).filter(|program| program.is_file());
        }
    }
    None
}

/// The first of `names` on PATH.
fn on_path(env: &Env, names: &[&str]) -> Option<PathBuf> {
    let path = env.get("PATH").unwrap_or("");
    names.iter().find_map(|name| std::env::split_paths(path).filter(|dir| !dir.as_os_str().is_empty()).map(|dir| dir.join(format!("{name}{}", std::env::consts::EXE_SUFFIX))).find(|file| file.is_file()))
}

/// The client's file in the state folder, brought up to this binary's copy: an update must not run last month's client.
fn materialize_tern(env: &Env, bytes: &[u8]) -> std::io::Result<PathBuf> {
    let dir = state_dir(env).join("bin");
    let file = dir.join("awui-tern.mjs");
    if std::fs::read(&file).is_ok_and(|there| there == bytes) {
        return Ok(file);
    }
    std::fs::create_dir_all(&dir)?;
    // Renamed into place, so a client starting at the same moment reads one whole file or the other.
    let partial = dir.join(format!("awui-tern.{}.tmp", std::process::id()));
    std::fs::write(&partial, bytes)?;
    std::fs::rename(&partial, &file)?;
    Ok(file)
}

/// Run the Tern client this binary carries.
fn run_tern(args: &[String], bytes: &[u8], env: &Env, spawner: &mut dyn Spawner, err: &mut dyn Write) -> u8 {
    if bytes.is_empty() {
        let _ = writeln!(err, "awui tern: this build carries no Tern client; run `npm run tern` in a checkout, or build with `npm run build` first");
        return 1;
    }
    let Some(runtime) = on_path(env, &["bun", "node"]) else {
        let _ = writeln!(err, "awui tern: the Tern client needs Bun, or Node 22.19 or later, on the PATH; `awui tui` needs neither");
        return 1;
    };
    let file = match materialize_tern(env, bytes) {
        Ok(file) => file,
        Err(error) => {
            let _ = writeln!(err, "awui tern: cannot write the client into the state folder: {error}");
            return 1;
        }
    };
    let mut vars = Vec::new();
    if env.non_empty("AWUI_VERSION").is_none() {
        vars.push(("AWUI_VERSION", env!("CARGO_PKG_VERSION").to_string()));
    }
    // The running server's own port, as every other client finds it. The client only knows $AWUI_URL and the default one.
    if env.non_empty("AWUI_URL").is_none() && !args.iter().any(|arg| arg == "--url" || arg.starts_with("--url=")) && let Some(url) = crate::headless::candidates(env).into_iter().next() {
        vars.push(("AWUI_URL", url));
    }
    let args: Vec<String> = std::iter::once(file.to_string_lossy().into_owned()).chain(args.iter().cloned()).collect();
    match spawner.spawn(&runtime, &args, &vars) {
        Ok(code) => u8::try_from(code).unwrap_or(1),
        Err(error) => {
            let _ = writeln!(err, "awui tern: {error}");
            1
        }
    }
}

/// Run `awui tui`/`atui` natively, or `awui tern` from the copy this binary carries.
pub fn run(request: &ClientRequest, current_exe: &Path, env: &Env, spawner: &mut dyn Spawner, err: &mut dyn Write) -> u8 {
    if request.client == Client::Tern {
        return run_tern(&request.args, embedded_tern::CLIENT, env, spawner, err);
    }
    let program = if request.client == Client::Atui { linked_native_program() } else { None };
    let program = program.or_else(|| tui_program(current_exe, env)).or_else(|| standalone_program(env));
    let Some(program) = program else {
        let _ = writeln!(err, "atui: cannot find awui-tui; build it with `cargo build -p awui-tui` or install it with `awui install tui`");
        return 1;
    };
    match spawner.spawn(&program, &request.args, &[]) {
        Ok(code) => u8::try_from(code).unwrap_or(1),
        Err(error) => {
            let _ = writeln!(err, "atui: {error}");
            1
        }
    }
}

/// awui's state folder, `AWUI_STATE_DIR` before the platform's own.
pub(crate) fn state_dir(env: &Env) -> PathBuf {
    let home = env.get("HOME").filter(|home| !home.is_empty()).map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    env.non_empty("AWUI_STATE_DIR").map(PathBuf::from).unwrap_or_else(|| awui_core::platform::default_state_dir(&|k| env.get(k).map(str::to_string), &home))
}

/// A packaged binary carries the compiled client bytes (the embedding build.rs
/// embeds the file `AWUI_TUI_BINARY` names at build time); this materializes it
/// into the state folder once, so an install with no external client still runs.
/// No Bun, no JS entry: without embedded bytes this returns None and the refusal
/// above stands.
pub fn standalone_program(env: &Env) -> Option<PathBuf> {
    if !embedded_tui::EMBEDDED {
        return None;
    }
    let dir = state_dir(env).join("bin");
    let program = dir.join(format!("awui-tui{}", std::env::consts::EXE_SUFFIX));
    if program.is_file() {
        return Some(program);
    }
    let _ = std::fs::create_dir_all(&dir);
    let bytes = embedded_tui::TUI;
    // create_new keeps an existing copy intact; a second writer's failure to win the
    // race is fine when its file is the one that exists.
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        if let Ok(mut file) = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o755).open(&program) {
            file.write_all(bytes).ok()?;
        }
    }
    #[cfg(not(unix))]
    {
        if let Ok(mut file) = std::fs::OpenOptions::new().write(true).create_new(true).open(&program) {
            file.write_all(bytes).ok()?;
        }
    }
    program.is_file().then_some(program)
}

/// The compiled `awui-tui` binary's bytes, written by this crate's build.rs when
/// the embedding build (awui-serve's packaging run) passes `AWUI_TUI_EMBED`.
/// Without it the generated file holds an empty array: the launcher falls back to
/// lookup, never to a JS wrapper, and a plain build embeds nothing.
mod embedded_tui {
    include!(concat!(env!("OUT_DIR"), "/awui_tui_embed.rs"));

    /// Whether an embedding build actually named a client, so a plain build's
    /// empty array is never mistaken for a real (zero-byte) binary.
    pub const EMBEDDED: bool = !TUI.is_empty();
}

/// The Tern client's one file (dist/tern/awui-tern.mjs), as build.rs found it: empty when the checkout never built it.
mod embedded_tern {
    include!(concat!(env!("OUT_DIR"), "/awui_tern_embed.rs"));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| (*value).to_string()).collect()
    }

    #[test]
    fn the_atui_name_and_tui_word_ask_for_the_terminal_client() {
        let linked = client_command(&strings(&["--url", "http://x"]), "/home/me/.local/bin/atui").unwrap();
        assert_eq!(linked.client, Client::Atui);
        assert_eq!(linked.args, strings(&["--url", "http://x"]));
        assert_eq!(client_command(&strings(&[],), "C:\\bin\\atui.exe").unwrap().client, Client::Atui);
        let word = client_command(&strings(&["tui", "--chat", "a"]), "awui").unwrap();
        assert_eq!(word, ClientRequest { client: Client::Atui, args: strings(&["--chat", "a"]) });
    }

    #[test]
    fn tern_keeps_its_arguments_but_the_server_does_not_match() {
        let word = client_command(&strings(&["tern", "--url", "u"]), "awui").unwrap();
        assert_eq!(word, ClientRequest { client: Client::Tern, args: strings(&["--url", "u"]) });
        let flag = client_command(&strings(&["--url", "u", "--tern", "--resume", "r"]), "awui").unwrap();
        assert_eq!(flag, ClientRequest { client: Client::Tern, args: strings(&["--url", "u", "--resume", "r"]) });
        assert!(client_command(&strings(&["doctor"]), "awui").is_none());
        assert!(client_command(&strings(&[]), "awui").is_none());
    }

    #[test]
    fn the_client_is_found_beside_this_binary_before_path() {
        let dir = std::env::temp_dir().join(format!("awui-clients-{}", rand::random::<u64>()));
        std::fs::create_dir_all(dir.join("bin")).unwrap();
        std::fs::write(dir.join("bin/awui-tui"), "").unwrap();
        let exe = dir.join("bin/awui");
        let env = Env::from_pairs(&[("PATH", dir.join("elsewhere").to_str().unwrap())]);
        assert_eq!(tui_program(&exe, &env), Some(dir.join("bin/awui-tui")));
        std::fs::remove_file(dir.join("bin/awui-tui")).unwrap();
        assert_eq!(tui_program(&exe, &env), None);
        std::fs::create_dir_all(dir.join("elsewhere")).unwrap();
        std::fs::write(dir.join("elsewhere/awui-tui"), "").unwrap();
        assert_eq!(tui_program(&exe, &env), Some(dir.join("elsewhere/awui-tui")));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn an_explicit_awui_tui_bin_wins_over_the_sibling() {
        let dir = std::env::temp_dir().join(format!("awui-clients-bin-{}", rand::random::<u64>()));
        std::fs::create_dir_all(dir.join("a")).unwrap();
        std::fs::create_dir_all(dir.join("b")).unwrap();
        std::fs::write(dir.join("a/awui-tui"), "a").unwrap();
        std::fs::write(dir.join("b/awui-tui"), "b").unwrap();
        let exe = dir.join("a/awui");
        let env = Env::from_pairs(&[("AWUI_TUI_BIN", dir.join("b/awui-tui").to_str().unwrap())]);
        assert_eq!(tui_program(&exe, &env), Some(dir.join("b/awui-tui")));
        // A missing explicit path falls through to the sibling lookup.
        let missing = Env::from_pairs(&[("AWUI_TUI_BIN", dir.join("none/awui-tui").to_str().unwrap())]);
        assert_eq!(tui_program(&exe, &missing), Some(dir.join("a/awui-tui")));
        let _ = std::fs::remove_dir_all(dir);
    }

    struct Recorder {
        calls: std::cell::RefCell<Vec<(PathBuf, Vec<String>)>>,
        vars: Vec<(String, String)>,
        status: i32,
    }

    impl Spawner for Recorder {
        fn spawn(&mut self, program: &Path, args: &[String], vars: &[(&str, String)]) -> Result<i32, String> {
            self.vars = vars.iter().map(|(name, value)| (name.to_string(), value.clone())).collect();
            self.calls.borrow_mut().push((program.to_path_buf(), args.to_vec()));
            Ok(self.status)
        }
    }

    #[test]
    fn tui_spawns_the_native_binary() {
        let dir = std::env::temp_dir().join(format!("awui-clients-run-{}", rand::random::<u64>()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("awui-tui"), "").unwrap();
        let exe = dir.join("awui");
        // A test state dir without a materialized copy keeps the sibling the answer,
        // and keeps the test away from the person's real state folder.
        let env = Env::from_pairs(&[("AWUI_STATE_DIR", dir.join("state").to_str().unwrap())]);
        std::fs::create_dir_all(dir.join("state")).unwrap();
        let mut recorder = Recorder { calls: Vec::new().into(), vars: Vec::new(), status: 7 };
        let mut err = Vec::new();
        let request = ClientRequest { client: Client::Atui, args: strings(&["--chat", "a"]) };
        assert_eq!(run(&request, &exe, &env, &mut recorder, &mut err), 7);
        {
            let calls = recorder.calls.borrow();
            assert_eq!(calls.as_slice(), [(dir.join("awui-tui"), strings(&["--chat", "a"]))]);
        }

        std::fs::remove_file(dir.join("awui-tui")).unwrap();
        assert_eq!(run(&request, &exe, &env, &mut recorder, &mut err), 1);
        assert!(String::from_utf8_lossy(&err).contains("awui install tui"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn tern_runs_the_carried_client_with_the_runtime_on_path() {
        let dir = std::env::temp_dir().join(format!("awui-clients-tern-{}", rand::random::<u64>()));
        std::fs::create_dir_all(dir.join("bin")).unwrap();
        let path = dir.join("bin").to_str().unwrap().to_string();
        let state = dir.join("state").to_str().unwrap().to_string();
        let env = Env::from_pairs(&[("PATH", path.as_str()), ("AWUI_STATE_DIR", state.as_str())]);
        let args = strings(&["--resume", "r"]);
        let mut recorder = Recorder { calls: Vec::new().into(), vars: Vec::new(), status: 3 };
        let mut err = Vec::new();

        // Nothing to run it with, or nothing to run: it says which, and starts nothing.
        assert_eq!(run_tern(&args, b"one", &env, &mut recorder, &mut err), 1);
        assert!(String::from_utf8_lossy(&err).contains("needs Bun, or Node"));
        assert_eq!(run_tern(&args, b"", &env, &mut recorder, &mut err), 1);
        assert!(String::from_utf8_lossy(&err).contains("carries no Tern client"));
        assert!(recorder.calls.borrow().is_empty());

        let node = dir.join("bin").join(format!("node{}", std::env::consts::EXE_SUFFIX));
        std::fs::write(&node, "").unwrap();
        std::fs::create_dir_all(&state).unwrap();
        std::fs::write(dir.join("state/server.json"), r#"{"port":4911,"pid":1}"#).unwrap();
        let file = dir.join("state/bin/awui-tern.mjs");
        assert_eq!(run_tern(&args, b"one", &env, &mut recorder, &mut err), 3);
        assert_eq!(recorder.calls.borrow().as_slice(), [(node, strings(&[file.to_str().unwrap(), "--resume", "r"]))]);
        assert!(recorder.vars.contains(&("AWUI_URL".into(), "http://127.0.0.1:4911".into())));
        // An updated binary replaces the copy an older one left.
        assert_eq!(run_tern(&strings(&["--url", "http://x"]), b"two", &env, &mut recorder, &mut err), 3);
        assert_eq!(std::fs::read(&file).unwrap(), b"two");
        assert!(!recorder.vars.iter().any(|(name, _)| name == "AWUI_URL"), "--url is the person's own choice");
        let _ = std::fs::remove_dir_all(dir);
    }
}
