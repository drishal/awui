//! The real binary's sidecar lookup end to end: this crate's built `awui-serve`
//! resolves a mock native `awui-tui` beside itself, honours `AWUI_TUI_BIN`, and
//! falls back to the state folder's `bin` copy. No expensive real `awui-tui`
//! build here — a shell script stands in for the compiled client, and packaging
//! (which builds and embeds the real one) is scripts/package-serve.mjs's job.
#![cfg(unix)]
use std::io::Read as _;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

struct Temporary(PathBuf);

impl Temporary {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("awui-serve-tui-{}", rand::random::<u64>()));
        for child in ["config/awui", "state", "project", "home", "state/bin"] {
            std::fs::create_dir_all(path.join(child)).unwrap();
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(path.join("state"), std::fs::Permissions::from_mode(0o700)).unwrap();
        }
        Self(path)
    }
}

impl Drop for Temporary {
    fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); }
}

/// A mock native client: records argv0 and argv, exits zero.
fn mock_tui(dir: &Path) -> PathBuf {
    let program = dir.join("awui-tui");
    let log = dir.join("calls.log");
    std::fs::write(&program, format!(
        "#!/bin/sh\nprintf '%s|%s\\n' \"$0\" \"$*\" >> '{}'\nexit 0\n",
        log.display(),
    )).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    program
}

fn isolated<'a>(command: &'a mut Command, temporary: &Temporary) -> &'a mut Command {
    command
        .env("HOME", temporary.0.join("home"))
        .env("HOST", "127.0.0.1")
        .env("AWUI_CONFIG_DIR", temporary.0.join("config/awui"))
        .env("AWUI_STATE_DIR", temporary.0.join("state"))
        .env("XDG_STATE_HOME", temporary.0.join("state-parent"))
        .env("AWUI_HERDR", "0")
        .env("WORKSPACE_ROOTS", temporary.0.join("project"))
        .env_remove("AWUI_URL")
        .env_remove("AWUI_TUI_BIN")
        .env_remove("ATUI_KEYBINDS")
        .env_remove("ATUI_VIM")
}

fn run_tui(binary: &Path, temporary: &Temporary, extra: &[(&str, &PathBuf)], args: &[&str]) -> (Option<i32>, String, String) {
    let mut base = Command::new(binary);
    let mut command = isolated(&mut base, temporary)
        .current_dir(temporary.0.join("project"))
        .args(args);
    for (key, value) in extra {
        command = command.env(key, value);
    }
    let output = command.output().unwrap();
    (output.status.code(), String::from_utf8_lossy(&output.stdout).into_owned(), String::from_utf8_lossy(&output.stderr).into_owned())
}

/// A no-op server handle: not needed for the launcher itself, but kept so a test
/// that later wants the sidecar against a live server can start one the same way.
#[allow(dead_code)]
struct Server {
    child: Child,
    #[allow(dead_code)]
    base: String,
    log: PathBuf,
}

impl Server {
    #[allow(dead_code)]
    fn start(binary: &Path, temporary: &Temporary) -> Self {
        let port = TcpListener::bind(("127.0.0.1", 0)).unwrap().local_addr().unwrap().port();
        let log = temporary.0.join("server.log");
        let output = std::fs::File::create(&log).unwrap();
        let mut command = Command::new(binary);
        let child = isolated(&mut command, temporary)
            .env("PORT", port.to_string())
            .env("AWUI_HARNESSES", "fake")
            .stdout(output.try_clone().unwrap())
            .stderr(output)
            .stdin(Stdio::null())
            .spawn()
            .unwrap();
        let mut server = Self { child, base: format!("http://127.0.0.1:{port}"), log };
        let deadline = Instant::now() + Duration::from_secs(20);
        while Instant::now() < deadline {
            if let Ok(mut stream) = std::net::TcpStream::connect(server.base.trim_start_matches("http://")) {
                std::io::Write::write_all(&mut stream, b"GET /api/health HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n").unwrap();
                let mut response = String::new();
                stream.read_to_string(&mut response).unwrap();
                if response.starts_with("HTTP/1.1 200") {
                    return server;
                }
            }
            if let Some(status) = server.child.try_wait().unwrap() {
                panic!("awui-serve exited {status}: {}", std::fs::read_to_string(&server.log).unwrap_or_default());
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        panic!("awui-serve did not become healthy: {}", std::fs::read_to_string(&server.log).unwrap_or_default());
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = Command::new("kill").arg("-TERM").arg(self.child.id().to_string()).status();
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
            if self.child.try_wait().ok().flatten().is_some() {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
fn the_real_binary_spawns_a_sidecar_beside_itself_and_reports_the_build_hint_without_one() {
    let binary = env!("CARGO_BIN_EXE_awui-serve");
    let temporary = Temporary::new();
    std::fs::write(temporary.0.join("config/awui/config.yml"), format!("workspace_roots: ['{}']\n", temporary.0.join("project").display())).unwrap();

    // The real awui-serve copied into a folder beside a mock awui-tui: the sibling
    // wins, every argument reaches the child, and its exit status is reported.
    let dir = temporary.0.join("installed");
    std::fs::create_dir_all(&dir).unwrap();
    let installed = dir.join("awui-serve");
    std::fs::copy(binary, &installed).unwrap();
    let sidecar = mock_tui(&dir);
    let (code, out, err) = run_tui(&installed, &temporary, &[], &["tui", "--url", "http://127.0.0.1:1"]);
    assert_eq!(code, Some(0), "stdout {out}\nstderr {err}");
    let calls = std::fs::read_to_string(dir.join("calls.log")).unwrap();
    let (argv0, argv) = calls.trim_end().split_once('|').unwrap();
    assert!(argv0.ends_with("awui-tui"), "argv0: {argv0}");
    assert_eq!(argv, "--url http://127.0.0.1:1");
    assert!(out.is_empty());

    // A copy in an empty folder (no sibling, no AWUI_TUI_BIN, an empty embed):
    // the build hint, and nothing spawned. The raw target binary is never run
    // here: an awui-tui built into the same target dir would be its sibling.
    let bare = temporary.0.join("bare");
    std::fs::create_dir_all(&bare).unwrap();
    let bare_serve = bare.join("awui-serve");
    std::fs::copy(binary, &bare_serve).unwrap();
    let (code, _out, err) = run_tui(&bare_serve, &temporary, &[], &["tui"]);
    assert_eq!(code, Some(1));
    assert!(err.contains("cannot find awui-tui"), "{err}");
    // An empty dev embed materializes nothing: no state/bin copy appeared.
    assert!(!temporary.0.join("state/bin/awui-tui").exists(), "an empty embed must not write a client");
    // A PATH entry is the last native candidate: the mock there answers.
    let path_bin = temporary.0.join("pathbin");
    std::fs::create_dir_all(&path_bin).unwrap();
    let path_sidecar = mock_tui(&path_bin);
    let mut base = Command::new(&bare_serve);
    let output = isolated(&mut base, &temporary)
        .current_dir(temporary.0.join("project"))
        .env("PATH", path_bin.to_str().unwrap())
        .args(["tui", "--url", "http://127.0.0.1:2"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0), "{}", String::from_utf8_lossy(&output.stderr));
    let calls = std::fs::read_to_string(path_bin.join("calls.log")).unwrap();
    assert!(calls.contains("http://127.0.0.1:2"), "{calls}");
    let _ = path_sidecar;
    let _ = sidecar;
}

#[test]
fn an_explicit_awui_tui_bin_reaches_the_real_binary() {
    let binary = env!("CARGO_BIN_EXE_awui-serve");
    let temporary = Temporary::new();
    std::fs::write(temporary.0.join("config/awui/config.yml"), format!("workspace_roots: ['{}']\n", temporary.0.join("project").display())).unwrap();
    let sidecar = mock_tui(&temporary.0.join("state/bin"));
    let (code, _out, err) = run_tui(Path::new(binary), &temporary, &[("AWUI_TUI_BIN", &sidecar)], &["tui", "--url", "http://127.0.0.1:3"]);
    assert_eq!(code, Some(0), "{err}");
    let calls = std::fs::read_to_string(temporary.0.join("state/bin/calls.log")).unwrap();
    assert!(calls.contains("http://127.0.0.1:3"), "{calls}");
    // `tern` without a JavaScript runtime on PATH says so and spawns nothing.
    let (code, _out, err) = run_tui(Path::new(binary), &temporary, &[("AWUI_TUI_BIN", &sidecar), ("PATH", &PathBuf::from("/nonexistent"))], &["tern"]);
    assert_eq!(code, Some(1));
    assert!(err.contains("awui tern: "), "{err}");
}

/// `awui install` links `atui` to `awui`: under that name every argument, `--help` too, is the client's.
#[test]
fn the_installed_atui_link_starts_the_terminal_client() {
    let temporary = Temporary::new();
    let bin = temporary.0.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    std::os::unix::fs::symlink(env!("CARGO_BIN_EXE_awui-serve"), bin.join("awui")).unwrap();
    std::os::unix::fs::symlink("awui", bin.join("atui")).unwrap();
    let program = mock_tui(&bin);
    for args in [&["--url", "http://127.0.0.1:1"][..], &["--help"], &[]] {
        let (code, out, err) = run_tui(&bin.join("atui"), &temporary, &[("AWUI_TUI_BIN", &program)], args);
        assert_eq!((code, out.as_str()), (Some(0), ""), "{args:?}: {err}");
    }
    let calls = std::fs::read_to_string(bin.join("calls.log")).unwrap();
    let passed = calls.lines().map(|line| line.split_once('|').unwrap().1).collect::<Vec<_>>();
    assert_eq!(passed, ["--url http://127.0.0.1:1", "--help", ""]);
}
