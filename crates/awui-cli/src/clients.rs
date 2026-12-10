//! The terminal clients behind the awui command, ported from src/server/clients.ts.
//! `awui tui` (or the binary run through an `atui` link) starts the native
//! `awui-tui` executable, never a leftover Bun wrapper or JS entry; the binary is
//! looked for beside this one first, then on PATH. The Tern client has no native
//! transport yet, so `tern`/`--tern` answer with an explicit refusal instead of
//! launching Bun. The spawner is injected so tests never need awui-tui built.
//! The child inherits this terminal, and this process reports its exit status.
#![allow(dead_code)]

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

/// The native terminal client: `awui-tui` beside this executable, else the first
/// one on PATH. Its own install is the same file the service install puts down.
pub fn tui_program(current_exe: &Path, env: &Env) -> Option<PathBuf> {
    let name = format!("awui-tui{}", std::env::consts::EXE_SUFFIX);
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
    fn spawn(&mut self, program: &Path, args: &[String]) -> Result<i32, String>;
}

/// A real child sharing this terminal's streams.
pub struct ProcessSpawner;

impl Spawner for ProcessSpawner {
    fn spawn(&mut self, program: &Path, args: &[String]) -> Result<i32, String> {
        let status = Command::new(program)
            .args(args)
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
        if original.parent().and_then(|dir| std::fs::canonicalize(dir).ok()) == std::env::current_exe().ok().and_then(|exe| exe.parent().map(Path::to_path_buf)) {
            let bundle = if cfg!(windows) { "awui-tui.exe" } else { "awui-tui" };
            return original.parent().map(|dir| dir.join(bundle)).filter(|program| program.is_file());
        }
    }
    None
}

/// Run `awui tui`/`atui` natively, or refuse `tern` before starting anything.
pub fn run(request: &ClientRequest, current_exe: &Path, env: &Env, spawner: &mut dyn Spawner, err: &mut dyn Write) -> u8 {
    if request.client == Client::Tern {
        // The TS build loads the bundled Bun client; native has no Tern transport yet.
        let _ = writeln!(err, "awui tern: the native Tern client is not ported yet, so no JS client is started");
        return 1;
    }
    let program = if request.client == Client::Atui { linked_native_program() } else { None };
    let program = program.or_else(|| tui_program(current_exe, env));
    let Some(program) = program else {
        let _ = writeln!(err, "atui: cannot find awui-tui; build it with `cargo build -p awui-tui` or install it with `awui install tui`");
        return 1;
    };
    match spawner.spawn(&program, &request.args) {
        Ok(code) => u8::try_from(code).unwrap_or(1),
        Err(error) => {
            let _ = writeln!(err, "atui: {error}");
            1
        }
    }
}

/// The editor-free entry: a real child in this terminal. Returns None when the
/// command line is not a client at all, so the caller can carry on dispatching.
pub fn run_if_client(args: &[String], argv0: &str, current_exe: &Path, env: &Env, err: &mut dyn Write) -> Option<u8> {
    let request = client_command(args, argv0)?;
    Some(run(&request, current_exe, env, &mut ProcessSpawner, err))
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

    struct Recorder {
        calls: std::cell::RefCell<Vec<(PathBuf, Vec<String>)>>,
        status: i32,
    }

    impl Spawner for Recorder {
        fn spawn(&mut self, program: &Path, args: &[String]) -> Result<i32, String> {
            self.calls.borrow_mut().push((program.to_path_buf(), args.to_vec()));
            Ok(self.status)
        }
    }

    #[test]
    fn tui_spawns_the_native_binary_and_tern_refuses_without_spawning() {
        let dir = std::env::temp_dir().join(format!("awui-clients-run-{}", rand::random::<u64>()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("awui-tui"), "").unwrap();
        let exe = dir.join("awui");
        let env = Env::from_pairs(&[]);
        let mut recorder = Recorder { calls: Vec::new().into(), status: 7 };
        let mut err = Vec::new();
        let request = ClientRequest { client: Client::Atui, args: strings(&["--chat", "a"]) };
        assert_eq!(run(&request, &exe, &env, &mut recorder, &mut err), 7);
        {
            let calls = recorder.calls.borrow();
            assert_eq!(calls.as_slice(), [(dir.join("awui-tui"), strings(&["--chat", "a"]))]);
        }

        let mut missing = Recorder { calls: Vec::new().into(), status: 0 };
        let tern = ClientRequest { client: Client::Tern, args: strings(&["--url", "u"]) };
        assert_eq!(run(&tern, &exe, &env, &mut missing, &mut err), 1);
        assert!(missing.calls.borrow().is_empty());
        assert!(String::from_utf8_lossy(&err).contains("not ported"));

        std::fs::remove_file(dir.join("awui-tui")).unwrap();
        assert_eq!(run(&request, &exe, &env, &mut recorder, &mut err), 1);
        assert!(String::from_utf8_lossy(&err).contains("awui install tui"));
        let _ = std::fs::remove_dir_all(dir);
    }
}
