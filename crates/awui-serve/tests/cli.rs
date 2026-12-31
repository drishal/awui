//! End-to-end CLI verification against this crate's real built awui-serve.
//! An isolated server on an OS-assigned loopback port is the only server used.
//! Drop always kills and reaps it, then removes its state, project, and unit tree.
use std::io::Read as _;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

struct Temporary {
    path: PathBuf,
}

impl Temporary {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("awui-cli-live-{}", rand::random::<u64>()));
        for child in ["config/awui", "state", "project", "units", "bin", "home"] {
            std::fs::create_dir_all(path.join(child)).unwrap();
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(path.join("state"), std::fs::Permissions::from_mode(0o700)).unwrap();
        }
        Self { path }
    }
}

impl Drop for Temporary {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

struct Server {
    child: Child,
    base: String,
    log: PathBuf,
}

impl Server {
    fn start(binary: &Path, temporary: &Temporary) -> Self {
        Self::with_harness(binary, temporary, "fake")
    }

    fn with_harness(binary: &Path, temporary: &Temporary, harness: &str) -> Self {
        let port = TcpListener::bind(("127.0.0.1", 0)).unwrap().local_addr().unwrap().port();
        let project = temporary.path.join("project");
        let log = temporary.path.join("server.log");
        let output = std::fs::File::create(&log).unwrap();
        let child = isolated(&mut Command::new(binary), temporary)
            .current_dir(&project)
            .env("PORT", port.to_string())
            .env("AWUI_HARNESSES", harness)
            .env("AWUI_FAKE_DELAY_MS", "0")
            .stdout(output.try_clone().unwrap())
            .stderr(output)
            .stdin(Stdio::null())
            .spawn()
            .unwrap();
        let mut server = Self { child, base: format!("http://127.0.0.1:{port}"), log };
        server.wait_health();
        server
    }

    fn wait_health(&mut self) {
        let deadline = Instant::now() + Duration::from_secs(20);
        while Instant::now() < deadline {
            if let Ok(mut stream) = std::net::TcpStream::connect(self.base.trim_start_matches("http://")) {
                std::io::Write::write_all(&mut stream, b"GET /api/health HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n").unwrap();
                let mut response = String::new();
                stream.read_to_string(&mut response).unwrap();
                if response.starts_with("HTTP/1.1 200") {
                    return;
                }
            }
            if let Some(status) = self.child.try_wait().unwrap() {
                panic!("isolated awui-serve exited {status}: {}", std::fs::read_to_string(&self.log).unwrap_or_default());
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        panic!("isolated awui-serve did not become healthy: {}", std::fs::read_to_string(&self.log).unwrap_or_default());
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        #[cfg(unix)]
        {
            // SIGTERM reaches the real graceful-shutdown path before the fallback kill.
            let _ = Command::new("kill").arg("-TERM").arg(self.child.id().to_string()).status();
            let deadline = Instant::now() + Duration::from_secs(3);
            while Instant::now() < deadline {
                if self.child.try_wait().ok().flatten().is_some() {
                    return;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn isolated<'a>(command: &'a mut Command, temporary: &Temporary) -> &'a mut Command {
    command
        .env("HOME", temporary.path.join("home"))
        .env("HOST", "127.0.0.1")
        .env("AWUI_CONFIG_DIR", temporary.path.join("config/awui"))
        .env("AWUI_STATE_DIR", temporary.path.join("state"))
        .env("XDG_CONFIG_HOME", temporary.path.join("config"))
        .env("XDG_STATE_HOME", temporary.path.join("state-parent"))
        .env("AWUI_HERDR", "0")
        .env("WORKSPACE_ROOTS", temporary.path.join("project"))
        .env_remove("AWUI_URL")
        .env_remove("AUTH_PASSWORD")
}

struct Output {
    code: Option<i32>,
    out: String,
    err: String,
}

fn cli(binary: &Path, temporary: &Temporary, args: &[&str]) -> Output {
    let output = isolated(&mut Command::new(binary), temporary)
        .current_dir(temporary.path.join("project"))
        .args(args)
        .output()
        .unwrap();
    Output { code: output.status.code(), out: String::from_utf8_lossy(&output.stdout).into_owned(), err: String::from_utf8_lossy(&output.stderr).into_owned() }
}

#[test]
fn chats_run_send_inspect_logs_and_attach_work_against_the_real_binary() {
    let binary = env!("CARGO_BIN_EXE_awui-serve");
    let temporary = Temporary::new();
    std::fs::write(temporary.path.join("config/awui/config.yml"), "# isolated CLI integration\n").unwrap();
    let server = Server::start(Path::new(binary), &temporary);
    let empty = cli(Path::new(binary), &temporary, &["chats", "--json"]);
    assert_eq!(empty.code, Some(0), "{}", empty.err);
    assert_eq!(empty.out.trim(), "[]");

    // No AWUI_URL: endpoint discovery must use this isolated state folder's server.json.
    let run = cli(Path::new(binary), &temporary, &["run", "--harness", "fake", "--model", "fake/slow", "--wait", "hello from the native cli"]);
    assert_eq!(run.code, Some(0), "stdout {}\nstderr {}", run.out, run.err);
    assert!(run.out.starts_with("Echo: hello from the native cli\n"), "{}", run.out);
    let id = run.err.strip_prefix("awui: chat ").and_then(|text| text.lines().next()).map(str::trim).unwrap().to_string();
    assert!(!id.is_empty());

    let list_text = cli(Path::new(binary), &temporary, &["chats", "--json"]);
    let list: serde_json::Value = serde_json::from_str(&list_text.out).unwrap();
    let rows = list.as_array().unwrap();
    assert_eq!(rows.len(), 1, "history without a liveChatId must not be sent to: {}", list_text.out);
    assert_eq!(rows[0]["chatId"], id);
    assert_eq!(rows[0]["project"], temporary.path.join("project").to_string_lossy().to_string());
    let send = cli(Path::new(binary), &temporary, &["send", &id, "a second prompt"]);
    assert_eq!(send.code, Some(0), "{}", send.err);
    let wait = cli(Path::new(binary), &temporary, &["wait", &id, "--timeout", "10"]);
    assert_eq!(wait.code, Some(0), "{}", wait.err);
    assert!(wait.out.starts_with("Echo: a second prompt\n"), "{}", wait.out);

    let inspect = cli(Path::new(binary), &temporary, &["inspect", &id, "--json"]);
    assert_eq!(inspect.code, Some(0), "{}", inspect.err);
    let inspected: serde_json::Value = serde_json::from_str(&inspect.out).unwrap();
    assert_eq!(inspected["chatId"], id);
    assert_eq!(inspected["status"], "idle");
    let logs = cli(Path::new(binary), &temporary, &["logs", &id, "--tail", "1"]);
    assert!(logs.out.starts_with("assistant\tEcho: a second prompt"), "{}", logs.out);

    // Attaching an already live session exercises the resume route without a second harness writer.
    let snapshot = awui_client::Client::new(&server.base).unwrap().get_chat(&id).unwrap();
    let session = snapshot.session_id.expect("fake chat has a native session");
    let attach = cli(Path::new(binary), &temporary, &["attach", &session, "--harness", "fake", "--json"]);
    assert_eq!(attach.code, Some(0), "{}", attach.err);
    assert_eq!(serde_json::from_str::<serde_json::Value>(&attach.out).unwrap()["chatId"], id);

    let failed = cli(Path::new(binary), &temporary, &["run", "--harness", "fake", "--wait", "--json", "fail please"]);
    assert_eq!(failed.code, Some(1), "{}", failed.err);
    let failure: serde_json::Value = serde_json::from_str(&failed.out).unwrap();
    assert_eq!(failure["error"], "Fake failure");
    let bad = cli(Path::new(binary), &temporary, &["run", "--unknown"]);
    assert_eq!(bad.code, Some(2));
}

/// The page tool from end to end: the agent starts the program its launch names (this very binary), that posts to this
/// server, and the answer comes back as the page on the chat's row. Each part passed its own test while the whole failed.
#[test]
fn a_claude_chat_shows_the_page_its_own_awui_render_published() {
    let binary = env!("CARGO_BIN_EXE_awui-serve");
    let temporary = Temporary::new();
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/fake-claude.mjs");
    let config = serde_json::json!({"harnesses": {"claude": {"command": fixture, "env": {
        "CLAUDE_CONFIG_DIR": temporary.path.join("home/.claude"), "FAKE_CLAUDE_STATE": temporary.path.join("claude.json"),
    }}}});
    std::fs::write(temporary.path.join("config/awui/config.yml"), config.to_string()).unwrap();
    let server = Server::with_harness(Path::new(binary), &temporary, "claude");
    let client = awui_client::Client::new(&server.base).unwrap();
    let workspace = client.open_workspace(&temporary.path.join("project").display().to_string()).unwrap();
    let chat = client.create_chat("claude", &workspace.id).unwrap().chat_id;
    client.send_message(&chat, "render please").unwrap();
    let deadline = Instant::now() + Duration::from_secs(20);
    let tool = loop {
        let items = client.get_chat(&chat).unwrap().items;
        let settled = items.into_iter().find_map(|item| match item { awui_api::ChatItem::Tool(tool) if tool.ended_at.is_some() => Some(tool), _ => None });
        if let Some(tool) = settled { break tool; }
        assert!(Instant::now() < deadline, "the render call never settled");
        std::thread::sleep(Duration::from_millis(20));
    };
    let page = tool.html_render.unwrap_or_else(|| panic!("no page on the row: {}", tool.output));
    assert_eq!(page["title"], "Fake chart");
    assert!(temporary.path.join("state/html-render").join(format!("{}.html", page["id"].as_str().unwrap())).is_file());
}

/// From a checkout's links to a release, to the next one, and back, against a release folder on disk (curl reads `file://`).
#[cfg(target_os = "linux")]
#[test]
fn update_installs_a_whole_release_and_never_stops_a_live_chat_unasked() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let binary = Path::new(env!("CARGO_BIN_EXE_awui-serve"));
    let temporary = Temporary::new();
    let root = &temporary.path;
    std::fs::write(root.join("config/awui/config.yml"), "# isolated update test\n").unwrap();
    let shell = |script: String| assert!(Command::new("sh").args(["-euc", &script]).status().unwrap().success(), "{script}");
    // A released program is large, which is how it is told from a launcher someone wrote.
    let program = |script: &str| format!("#!/bin/sh\n{script}\nexit\n{}", "#".repeat(1 << 20));
    let arch = std::env::consts::ARCH;
    let publish = |version: &str, server: &str| {
        let dir = root.join("releases").join(if version.contains("-edge.") { "edge".into() } else { format!("v{version}") });
        std::fs::create_dir_all(dir.join("pack")).unwrap();
        for (name, script) in [("awui-serve", server), ("awui-tui", "echo tui"), ("awui-rune", &format!("echo {version}"))] {
            let file = dir.join("pack").join(name);
            std::fs::write(&file, program(script)).unwrap();
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        std::fs::write(dir.join(format!("awui-rune-{version}-{arch}-unknown-linux-gnu.zst")), zstd::encode_all(program(&format!("echo {version}")).as_bytes(), 3).unwrap()).unwrap();
        shell(format!("cd '{}'; tar -czf awui-serve-{version}-{arch}-unknown-linux-gnu.tar.gz -C pack .; for file in awui-*; do sha256sum \"$file\" > \"$file.sha256\"; done", dir.display()));
        let tags: Vec<_> = std::fs::read_dir(root.join("releases")).unwrap().filter_map(|entry| entry.unwrap().file_name().into_string().ok()).filter(|name| name != "releases.json").chain(["v99.0.0-rc.1".into()])
            .map(|tag| serde_json::json!({"tag_name": tag, "name": version, "draft": false, "prerelease": true})).collect();
        std::fs::write(root.join("releases/releases.json"), serde_json::to_string(&tags).unwrap()).unwrap();
    };
    let (systemctl, log) = (root.join("bin/systemctl"), root.join("systemctl.log"));
    std::fs::write(&systemctl, format!("#!/bin/sh\necho \"$*\" >> '{}'\n", log.display())).unwrap();
    std::fs::set_permissions(&systemctl, std::fs::Permissions::from_mode(0o755)).unwrap();
    let bin = root.join("home/.local/bin");
    let update = |args: &[&str]| {
        let output = isolated(&mut Command::new(binary), &temporary).env("AWUI_RELEASES_URL", format!("file://{}", root.join("releases").display())).env("AWUI_SYSTEMCTL_BIN", &systemctl)
            .arg("update").args(args).stdin(Stdio::null()).output().unwrap();
        (output.status.code(), format!("{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr)))
    };
    let version = |name: &str| String::from_utf8(Command::new(bin.join(name)).arg("--version").output().unwrap().stdout).unwrap().trim().to_string();
    let restarts = || std::fs::read_to_string(&log).unwrap_or_default().lines().filter(|line| *line == "--user restart awui.service").count();
    let names = || { let mut names: Vec<_> = std::fs::read_dir(&bin).unwrap().map(|entry| entry.unwrap().file_name().into_string().unwrap()).collect(); names.sort(); names };

    publish("1.9.0", "echo 1.9.0");
    let (code, said) = update(&[]);
    assert_eq!(code, Some(1));
    assert!(said.contains("install service"), "nothing is installed here yet: {said}");

    // What `setup.sh --rune` leaves: links into a checkout, one of which is running with no chat open.
    std::fs::create_dir_all(&bin).unwrap();
    for name in ["awui", "awui-rune"] {
        std::fs::write(root.join("bin").join(name), "the checkout's build").unwrap();
        symlink(root.join("bin").join(name), bin.join(name)).unwrap();
    }
    symlink("awui", bin.join("atui")).unwrap();
    let server = Server::start(binary, &temporary);
    let (code, said) = update(&[]);
    assert_eq!(code, Some(0), "{said}");
    assert!(said.contains("setup.sh --update"), "the way back to the checkout is named: {said}");
    assert_eq!((version("awui"), version("awui-rune"), restarts()), ("1.9.0".into(), "1.9.0".into(), 1));
    assert_eq!(names(), ["atui", "awui", "awui-rune", "awui-tui"]);
    assert_eq!(std::fs::read_to_string(root.join("bin/awui")).unwrap(), "the checkout's build", "the checkout is not written to");
    let (code, said) = update(&[]);
    assert!(code == Some(0) && said.contains("1.9.0 is the latest release"), "{said}");

    // The number decides what is newest, and a chat that is open is not stopped with nobody there to ask.
    publish("1.10.0", "echo 1.10.0");
    let client = awui_client::Client::new(&server.base).unwrap();
    let workspace = client.open_workspace(&root.join("project").display().to_string()).unwrap();
    client.create_chat("fake", &workspace.id).unwrap();
    let (code, said) = update(&[]);
    assert_eq!(code, Some(0), "{said}");
    assert!(said.contains("systemctl --user restart awui") && said.contains("awui update 1.9.0"), "{said}");
    assert_eq!((version("awui"), version("awui-rune"), restarts()), ("1.10.0".into(), "1.10.0".into(), 1));

    // One that cannot start here changes nothing, whichever file it is.
    publish("2.0.0", "echo 'no such library' >&2; exit 127");
    let (code, said) = update(&[]);
    assert!(code == Some(1) && said.contains("no such library"), "{said}");
    publish("2.0.0", "echo 2.0.0");
    std::fs::remove_file(root.join(format!("releases/v2.0.0/awui-rune-2.0.0-{arch}-unknown-linux-gnu.zst.sha256"))).unwrap();
    let (code, said) = update(&[]);
    assert!(code == Some(1) && said.contains("no desktop client"), "{said}");
    assert_eq!((version("awui"), version("awui-rune"), names().len()), ("1.10.0".into(), "1.10.0".into(), 4));

    // The latest commit's build, by its word alone; a second one takes the first one's place, and a release is the way out.
    let (first, second) = ("2.0.0-edge.g0a1b2c3d4", "2.0.0-edge.g123456789");
    assert!(update(&["edge"]).1.contains("no build of the latest commit"));
    publish(first, &format!("echo {first}"));
    let (code, said) = update(&["edge"]);
    assert!(code == Some(0) && said.contains("awui update 1.10.0"), "{said}");
    assert_eq!((version("awui"), version("awui-rune")), (first.into(), first.into()));
    assert!(update(&["edge"]).1.contains("is the latest build"));
    std::fs::remove_dir_all(root.join("releases/edge")).unwrap();
    publish(second, &format!("echo {second}"));
    assert!(update(&[first]).1.contains("a newer build may have taken its place"));
    assert_eq!(update(&["edge"]).0, Some(0));
    assert_eq!((version("awui"), version("awui-rune")), (second.into(), second.into()));
    let (code, said) = update(&["1.10.0"]);
    assert!(code == Some(0) && said.contains("awui update edge"), "{said}");

    // Back to a named version; someone's own launcher stays, and neither a path nor an old release is a version.
    std::fs::remove_file(bin.join("awui-rune")).unwrap();
    std::fs::write(bin.join("awui-rune"), "#!/bin/sh\necho mine\n").unwrap();
    std::fs::set_permissions(bin.join("awui-rune"), std::fs::Permissions::from_mode(0o755)).unwrap();
    let (code, said) = update(&["v1.9.0"]);
    assert!(code == Some(0) && said.contains("left alone"), "{said}");
    assert_eq!((version("awui"), version("awui-rune")), ("1.9.0".into(), "mine".into()));
    assert_eq!(update(&["../1.9.0"]).0, Some(64));
    assert!(update(&["0.0.3"]).1.contains("0.1.0 is the first"));
}

#[test]
fn doctor_and_service_use_only_their_temporary_machine() {
    let binary = env!("CARGO_BIN_EXE_awui-serve");
    let temporary = Temporary::new();
    let fake = temporary.path.join("bin/fake-harness");
    std::fs::write(&fake, "#!/bin/sh\necho fake-harness-1\n").unwrap();
    let systemctl = temporary.path.join("bin/systemctl");
    let log = temporary.path.join("systemctl.log");
    std::fs::write(&systemctl, format!("#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{}'\n", log.display())).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        for path in [&fake, &systemctl] {
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
    }
    std::fs::write(temporary.path.join("config/awui/config.yml"), format!("workspace_roots: ['{}']\n", temporary.path.join("project").display())).unwrap();

    let doctor = isolated(&mut Command::new(binary), &temporary)
        .env("PORT", "49999")
        .env("AWUI_HARNESSES", "fake,pi")
        .env("PI_BIN", &fake)
        .args(["doctor", "--json"])
        .output()
        .unwrap();
    assert_eq!(doctor.status.code(), Some(0), "{}", String::from_utf8_lossy(&doctor.stderr));
    let checks: serde_json::Value = serde_json::from_slice(&doctor.stdout).unwrap();
    assert!(checks.as_array().unwrap().iter().any(|check| check["name"] == "Harness pi" && check["detail"] == "fake-harness-1"));
    assert!(checks.as_array().unwrap().iter().any(|check| check["name"] == "Port" && check["ok"] == true));
    assert!(!temporary.path.join("home/.config").exists());
    assert!(!log.exists());

    let unit_dir = temporary.path.join("units");
    let install = isolated(&mut Command::new(binary), &temporary)
        .env("AWUI_SERVICE_UNIT_DIR", &unit_dir)
        .env("AWUI_SYSTEMCTL_BIN", &systemctl)
        .args(["install", "service"])
        .output()
        .unwrap();
    assert_eq!(install.status.code(), Some(0), "{}", String::from_utf8_lossy(&install.stderr));
    let unit = std::fs::read_to_string(unit_dir.join("awui.service")).unwrap();
    assert!(unit.contains(&format!("ExecStart={}", temporary.path.join("home/.local/bin/awui").display())));
    assert_eq!(std::fs::read_link(temporary.path.join("home/.local/bin/atui")).unwrap(), Path::new("awui"));
    let calls = std::fs::read_to_string(&log).unwrap();
    assert_eq!(calls, "--user daemon-reload\n--user enable --now awui.service\n");
    std::fs::write(unit_dir.join("awui.service"), "[Service]\nExecStart=/someone-else\n").unwrap();
    let refused = isolated(&mut Command::new(binary), &temporary)
        .env("AWUI_SERVICE_UNIT_DIR", &unit_dir)
        .env("AWUI_SYSTEMCTL_BIN", &systemctl)
        .args(["install", "service"])
        .output()
        .unwrap();
    assert_eq!(refused.status.code(), Some(1));
    assert_eq!(std::fs::read_to_string(unit_dir.join("awui.service")).unwrap(), "[Service]\nExecStart=/someone-else\n");
}
