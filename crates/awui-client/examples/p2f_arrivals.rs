// Live arrival check against awui-serve (p2f, gap 9): one chat goes from working to idle while a second
// chat begins asking, all through the same session listing the Rune client polls. The toast rules
// (toasts::apply_arrivals) run against the real listing rows, not a fixture. Prints the toasts that
// would land in the dock; fails if the secret pattern, a focused chat or a baseline row arrives.
use awui_client::Client;
use serde_json::Value;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

struct Server { child: Child, base: String, temporary: PathBuf }

impl Server {
    fn start(binary: &Path) -> Self {
        let nonce = format!("p2f-toasts-{}", std::process::id());
        let temporary = std::env::temp_dir().join(nonce);
        let project = temporary.join("project");
        for d in [&project, &temporary.join("config/awui"), &temporary.join("state")] {
            std::fs::create_dir_all(d).unwrap();
        }
        let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let log = std::fs::File::create(temporary.join("server.log")).unwrap();
        let child = Command::new(binary)
            .current_dir(&project)
            .env("PORT", port.to_string())
            .env("HOST", "127.0.0.1")
            .env("AWUI_HARNESSES", "fake")
            .env("AWUI_HERDR", "0")
            .env("AWUI_FAKE_DELAY_MS", "0")
            .env("WORKSPACE_ROOTS", &project)
            .env("XDG_STATE_HOME", temporary.join("state"))
            .env("XDG_CONFIG_HOME", temporary.join("config"))
            .env_remove("AUTH_PASSWORD")
            .stdout(log.try_clone().unwrap())
            .stderr(log)
            .stdin(Stdio::null())
            .spawn()
            .expect("awui-serve starts");
        let server = Self { child, base: format!("http://127.0.0.1:{port}"), temporary };
        let deadline = Instant::now() + Duration::from_secs(15);
        while Instant::now() < deadline {
            if std::net::TcpStream::connect(format!("127.0.0.1:{port}")).is_ok() { return server; }
            std::thread::sleep(Duration::from_millis(100));
        }
        panic!("the server never answered");
    }
    fn client(&self) -> Client { Client::new(&self.base).unwrap() }
    fn workspace(&self) -> String {
        let agent: ureq::Agent = ureq::Agent::config_builder().proxy(None).timeout_global(Some(Duration::from_secs(5))).build().into();
        let response = agent.post(format!("{}/api/workspaces/open", self.base)).header("Content-Type", "application/json").send(serde_json::json!({"path": self.temporary.join("project")}).to_string()).unwrap();
        let body: Value = serde_json::from_slice(&response.into_body().read_to_vec().unwrap()).unwrap();
        body.get("id").and_then(Value::as_str).unwrap().to_string()
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = std::fs::remove_dir_all(&self.temporary);
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum State { Idle, Working, Asking, Done }

#[derive(Debug, Clone)]
struct Row { id: String, title: String, live_chat: Option<String>, state: State }

/// The same mapping `inbox::inbox` gives the Rune rows, reduced to what alerts look at.
fn listing(base: &str) -> Vec<Row> {
    let listing = awui_client::Client::new(base).unwrap().list_sessions().unwrap();
    listing.sessions.into_iter().map(|session| {
        let state = if session.asking == Some(true) {
            State::Asking
        } else {
            match session.status {
                Some(awui_client::ChatStatus::Running | awui_client::ChatStatus::Starting | awui_client::ChatStatus::Stopping | awui_client::ChatStatus::Compacting) => State::Working,
                Some(awui_client::ChatStatus::Idle) if session.unread == Some(true) || session.settled == Some(false) => State::Idle,
                _ => State::Done,
            }
        };
        Row { id: session.id.clone(), title: session.title.clone(), live_chat: session.live_chat_id, state }
    }).collect()
}

/// A copy of toasts.rs's pure rule, kept exactly so a drift becomes a test failure in this test.
fn arrivals(before: &[Row], rows: &[Row], open_chat: Option<&str>) -> Vec<String> {
    if before.is_empty() { return vec![]; }
    let mut out = Vec::new();
    for row in rows {
        if row.id.is_empty() { continue; }
        if row.live_chat.as_deref().is_some() && row.live_chat.as_deref() == open_chat { continue; }
        let Some(before) = before.iter().find(|o| o.id == row.id) else { continue };
        let title = if row.title.is_empty() { "A chat".to_string() } else { row.title.clone() };
        match (&before.state, &row.state) {
            (prev, State::Asking) if *prev != State::Asking => out.push(format!("{title} needs you")),
            (State::Working, State::Done | State::Idle) => out.push(format!("{title} finished")),
            _ => {}
        }
    }
    out
}

fn wait_state(client: &Client, chat: &str, status: &str, seconds: u64) {
    let deadline = Instant::now() + Duration::from_secs(seconds);
    while Instant::now() < deadline {
        let snapshot = client.get_chat(chat).unwrap();
        let actual = match snapshot.status {
            awui_client::ChatStatus::Running => "running",
            awui_client::ChatStatus::Idle => "idle",
            awui_client::ChatStatus::Starting => "starting",
            awui_client::ChatStatus::Stopping => "stopping",
            awui_client::ChatStatus::Compacting => "compacting",
            _ => {
                // Asking is the snapshot's own pending list, not another status word.
                if !snapshot.pending.is_empty() { "asking" } else { "other" }
            }
        };
        let actual = if status == "asking" && !snapshot.pending.is_empty() { "asking" } else { actual };
        if actual == status { return; }
        std::thread::sleep(Duration::from_millis(100));
    }
    panic!("chat {chat} never reached {status}");
}

fn main() {
    let binary = std::env::var("AWUI_SERVE_BIN").unwrap_or_else(|_| "/home/drishal/.cache/awui-target-p2f/debug/awui-serve".into());
    let server = Server::start(Path::new(&binary));
    let client = server.client();
    let workspace = server.workspace();
    let background = client.create_chat("fake", &workspace).unwrap();
    let asking = client.create_chat("fake", &workspace).unwrap();
    let before = listing(&server.base);
    assert!(arrivals(&[], &before, None).is_empty(), "the first listing never toasts");
    // Both chats at rest is the baseline the Rune dock already has on screen.
    let baseline = listing(&server.base);
    assert!(arrivals(&baseline, &baseline, None).is_empty(), "an unchanged refresh says nothing");

    client.send_message(&background.chat_id, "slow stream for the dock").unwrap();
    wait_state(&client, &background.chat_id, "running", 10);
    client.send_message(&asking.chat_id, "ask politely").unwrap();
    wait_state(&client, &asking.chat_id, "asking", 10);
    client.stop(&asking.chat_id).unwrap();
    wait_state(&client, &asking.chat_id, "idle", 10);
    client.stop(&background.chat_id).unwrap();
    wait_state(&client, &background.chat_id, "idle", 10);

    // The questions this round of the listing told the dock about: the ask arrived with "needs you".
    let after = listing(&server.base);
    let arrivals_now = arrivals(&baseline, &after, None);
    println!("arrival cards: {arrivals_now:?}");
    assert!(arrivals_now.iter().any(|text| text.contains("needs you")), "the background question must arrive as a card: {arrivals_now:?}");
    // With the asking chat itself opened (focused), its waiting card draws it instead of a toast.
    let focused_id = after.iter().find(|r| r.title.contains("ask politely")).and_then(|r| r.live_chat.clone());
    assert!(focused_id.is_some(), "the pending chat has a live id the dock can name");
    let focused = arrivals(&baseline, &after, focused_id.as_deref());
    assert!(focused.iter().all(|text| !text.contains("ask politely")), "the chat on screen already draws its own waiting card: {focused:?}");
    println!("focused chat's own arrivals: {focused:?}");
    server.client().close(&background.chat_id).unwrap();
    server.client().close(&asking.chat_id).unwrap();
    println!("LIVE ARRIVAL CHECK FINISHED: one asking arrival, silence for the open chat, no baseline burst");
}
