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
