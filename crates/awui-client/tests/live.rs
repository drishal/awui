//! Opt-in integration against the built real server: AWUI_SERVE_BIN selects its binary.
//! It owns only a temporary project/config/state tree, a free loopback port, and its
//! fake harness. An unset binary skips with a reason; it never uses a developer server.
use awui_client::{
    ChatEvent, ChatItem, ChatStatus, Client, ClientError, InteractionAnswer, StreamEvent,
    spawn_chat_stream_with_client,
};
use serde_json::Value;
use std::io::Read as _;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

struct Server {
    child: Child,
    base: String,
    temporary: PathBuf,
    log: PathBuf,
}

impl Server {
    fn start(binary: &Path) -> Result<Self, String> {
        let nonce = format!(
            "awui-client-live-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_err(|error| error.to_string())?
                .as_nanos()
        );
        let temporary = std::env::temp_dir().join(nonce);
        let project = temporary.join("project");
        for directory in [
            &project,
            &temporary.join("config/awui"),
            &temporary.join("state"),
        ] {
            std::fs::create_dir_all(directory)
                .map_err(|error| format!("create {}: {error}", directory.display()))?;
        }
        std::fs::write(
            temporary.join("config/awui/config.yml"),
            "# isolated client integration\n",
        )
        .map_err(|error| error.to_string())?;
        let port = free_port()?;
        let log = temporary.join("server.log");
        let output = std::fs::File::create(&log).map_err(|error| error.to_string())?;
        let child = Command::new(binary)
            .current_dir(&project)
            .env("PORT", port.to_string())
            .env("HOST", "127.0.0.1")
            .env("AWUI_HARNESSES", "fake")
            .env("AWUI_HERDR", "0")
            .env("AWUI_FAKE_DELAY_MS", "0")
            .env("AWUI_HEARTBEAT_MS", "150")
            .env("WORKSPACE_ROOTS", &project)
            .env("XDG_STATE_HOME", temporary.join("state"))
            .env("XDG_CONFIG_HOME", temporary.join("config"))
            .env_remove("AWUI_STATE_DIR")
            .env_remove("AWUI_CONFIG_DIR")
            .env_remove("AUTH_PASSWORD")
            .stdout(output.try_clone().map_err(|error| error.to_string())?)
            .stderr(output)
            .stdin(Stdio::null())
            .spawn()
            .map_err(|error| format!("start {}: {error}", binary.display()))?;
        let mut server = Self {
            child,
            base: format!("http://127.0.0.1:{port}"),
            temporary,
            log,
        };
        server.wait_health()?;
        Ok(server)
    }

    fn wait_health(&mut self) -> Result<(), String> {
        let deadline = Instant::now() + Duration::from_secs(15);
        while Instant::now() < deadline {
            if let Ok(mut stream) =
                std::net::TcpStream::connect(self.base.trim_start_matches("http://"))
            {
                let request =
                    b"GET /api/health HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n";
                std::io::Write::write_all(&mut stream, request)
                    .map_err(|error| error.to_string())?;
                let mut response = String::new();
                stream
                    .read_to_string(&mut response)
                    .map_err(|error| error.to_string())?;
                if response.starts_with("HTTP/1.1 200") {
                    return Ok(());
                }
            }
            if let Some(status) = self.child.try_wait().map_err(|error| error.to_string())? {
                return Err(format!("awui-serve exited {status}: {}", self.log_text()));
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        Err(format!(
            "awui-serve did not become healthy: {}",
            self.log_text()
        ))
    }

    fn log_text(&self) -> String {
        std::fs::read_to_string(&self.log).unwrap_or_else(|_| "server log unavailable".into())
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.temporary);
    }
}

fn free_port() -> Result<u16, String> {
    let listener = TcpListener::bind(("127.0.0.1", 0)).map_err(|error| error.to_string())?;
    listener
        .local_addr()
        .map(|address| address.port())
        .map_err(|error| error.to_string())
}

#[test]
fn real_chat_streams_in_order_and_stale_cursor_replaces_snapshot() {
    let Some(binary) = std::env::var_os("AWUI_SERVE_BIN").filter(|path| !path.is_empty()) else {
        println!("SKIP live client: AWUI_SERVE_BIN is unset; point it at the built awui-serve");
        return;
    };
    if let Err(error) = run_real_server(Path::new(&binary)) {
        panic!("{error}");
    }
}

fn run_real_server(binary: &Path) -> Result<(), String> {
    let server = Server::start(binary)?;
    let client = Client::new(&server.base).map_err(|error| error.to_string())?;
    let bootstrap = client.bootstrap().map_err(|error| error.to_string())?;
    assert!(
        bootstrap
            .harnesses
            .iter()
            .any(|harness| harness.id == "fake" && harness.available)
    );
    // Open the test server's own temporary project, not the checkout running this test.
    let project = server.temporary.join("project");
    let workspace = {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .proxy(None)
            .timeout_global(Some(Duration::from_secs(5)))
            .build()
            .into();
        let response = agent
            .post(format!("{}/api/workspaces/open", server.base))
            .header("Content-Type", "application/json")
            .send(serde_json::json!({"path": project}).to_string())
            .map_err(|error| error.to_string())?;
        let body: Value = serde_json::from_slice(
            &response
                .into_body()
                .read_to_vec()
                .map_err(|error| error.to_string())?,
        )
        .map_err(|error| error.to_string())?;
        body.get("id")
            .and_then(Value::as_str)
            .ok_or("workspace id missing")?
            .to_string()
    };
    let created = client
        .create_chat("fake", &workspace)
        .map_err(|error| error.to_string())?;
    let (events, stop) =
        spawn_chat_stream_with_client(Client::builder(&server.base), created.chat_id.clone(), None);
    client
        .send_message_with_key(
            &created.chat_id,
            "please use a tool now",
            Some("awui-client-live-one-turn"),
        )
        .map_err(|error| error.to_string())?;
    let deadline = Instant::now() + Duration::from_secs(15);
    let mut initial = None;
    let mut completed = false;
    let mut first_new_items = Vec::new();
    while Instant::now() < deadline && !completed {
        let event = events
            .recv_timeout(Duration::from_secs(2))
            .map_err(|_| format!("stream timed out: {}", server.log_text()))?;
        match event {
            StreamEvent::Snapshot { snapshot, .. } => {
                initial = Some(snapshot);
            }
            StreamEvent::Event { event, .. } => match *event {
                ChatEvent::Item { item } => first_new_items.push(item),
                ChatEvent::Status { status, .. } if status.is_settled() => completed = true,
                _ => {}
            },
            StreamEvent::Error(error) => return Err(error.to_string()),
            StreamEvent::Finished => return Err("stream ended before the fake run settled".into()),
            StreamEvent::Connected { .. }
            | StreamEvent::Heartbeat
            | StreamEvent::Reconnecting { .. } => {}
        }
    }
    stop.stop();
    if !completed {
        return Err(format!("fake run did not settle: {}", server.log_text()));
    }
    let initial = initial.ok_or("initial connection carried no snapshot")?;
    if !initial.items.is_empty() {
        return Err("initial snapshot included later frame contents".into());
    }
    let order: Vec<&str> = first_new_items
        .iter()
        .filter_map(|item| match item {
            ChatItem::User(_) => Some("user"),
            ChatItem::Tool(_) => Some("tool"),
            ChatItem::Assistant(_) => Some("assistant"),
            _ => None,
        })
        .collect();
    let first_index = |wanted: &str| {
        order
            .iter()
            .position(|kind| *kind == wanted)
            .ok_or_else(|| format!("no {wanted} item arrived; saw {order:?}"))
    };
    let user = first_index("user")?;
    let tool = first_index("tool")?;
    let assistant = first_index("assistant")?;
    assert!(
        user < tool && tool < assistant,
        "item order must follow the run: {order:?}"
    );
    assert!(first_new_items.iter().any(|item| matches!(item, ChatItem::Tool(tool) if tool.status == awui_client::ToolStatus::Done)), "the tool result must settle too");

    let current = client
        .get_chat(&created.chat_id)
        .map_err(|error| error.to_string())?;
    assert!(current.last_event_id > 0);
    let (stale_events, stale_stop) = spawn_chat_stream_with_client(
        Client::builder(&server.base),
        created.chat_id.clone(),
        Some(u64::MAX),
    );
    let deadline = Instant::now() + Duration::from_secs(8);
    let fresh = loop {
        if Instant::now() > deadline {
            return Err("stale cursor did not deliver a snapshot".into());
        }
        match stale_events
            .recv_timeout(Duration::from_secs(2))
            .map_err(|error| error.to_string())?
        {
            StreamEvent::Snapshot { snapshot, .. } => break snapshot,
            StreamEvent::Error(error) => return Err(error.to_string()),
            StreamEvent::Finished => return Err("stale stream finished before a snapshot".into()),
            _ => {}
        }
    };
    stale_stop.stop();
    assert_eq!(fresh.items.len(), current.items.len());
    assert_eq!(fresh.status, ChatStatus::Idle);
    assert!(fresh.last_event_id > 0);

    let config = client
        .set_model(&created.chat_id, "fake/slow", Some("high"))
        .map_err(|error| error.to_string())?;
    assert_eq!(config.model.as_deref(), Some("fake/slow"));
    assert_eq!(config.thinking_level.as_deref(), Some("high"));
    assert_eq!(
        client
            .set_thinking_level(&created.chat_id, "low")
            .map_err(|error| error.to_string())?
            .thinking_level
            .as_deref(),
        Some("low")
    );
    assert_eq!(
        client
            .rename(&created.chat_id, "client integration renamed")
            .map_err(|error| error.to_string())?,
        "client integration renamed"
    );
    client
        .stop(&created.chat_id)
        .map_err(|error| error.to_string())?;
    assert!(
        client
            .list_sessions()
            .map_err(|error| error.to_string())?
            .sessions
            .iter()
            .any(|session| session.live_chat_id.as_deref() == Some(&created.chat_id))
    );
    client
        .delete(&created.chat_id)
        .map_err(|error| error.to_string())?;
    assert!(
        !client
            .list_sessions()
            .map_err(|error| error.to_string())?
            .sessions
            .iter()
            .any(|session| session.live_chat_id.as_deref() == Some(&created.chat_id))
    );

    // A second chat proves the typed answer actually reaches the fake's confirm request.
    let approval = client
        .create_chat("fake", &workspace)
        .map_err(|error| error.to_string())?;
    client
        .send_message(&approval.chat_id, "ask for permission first")
        .map_err(|error| error.to_string())?;
    let pending = wait_for(
        &client,
        &approval.chat_id,
        |snapshot| !snapshot.pending.is_empty(),
        Duration::from_secs(5),
    )?;
    let request = pending.pending[0].id.clone();
    client
        .answer_request(
            &approval.chat_id,
            &request,
            &InteractionAnswer::Confirm { confirmed: true },
        )
        .map_err(|error| error.to_string())?;
    let settled = wait_for(
        &client,
        &approval.chat_id,
        |snapshot| snapshot.status == ChatStatus::Idle && !snapshot.items.is_empty(),
        Duration::from_secs(5),
    )?;
    assert!(settled.items.iter().any(|item| matches!(item, ChatItem::Request(request) if request.outcome.as_deref() == Some("Approved"))));
    match client.answer_request(
        &approval.chat_id,
        &request,
        &InteractionAnswer::Confirm { confirmed: true },
    ) {
        Err(ClientError::Http { status: 409, .. }) => {}
        other => return Err(format!("second answer should be refused: {other:?}")),
    }
    client
        .close(&approval.chat_id)
        .map_err(|error| error.to_string())?;

    // Queue editing is a server mutation first, then the stream supplies the current record.
    // Send now removes exactly the chosen text before stopAndSend; no other queue row is promoted.
    let queued = client.create_chat("fake", &workspace).map_err(|error| error.to_string())?;
    client.send_message(&queued.chat_id, "slow stream please").map_err(|error| error.to_string())?;
    client.send_message_mode(&queued.chat_id, "edit this", "followUp").map_err(|error| error.to_string())?;
    client.send_message_mode(&queued.chat_id, "remove this", "followUp").map_err(|error| error.to_string())?;
    wait_for(&client, &queued.chat_id, |snapshot| snapshot.queue.follow_up == ["edit this", "remove this"], Duration::from_secs(5))?;
    client.replace_queue(&queued.chat_id, &awui_client::QueueState { ids: vec![], steering: vec![], follow_up: vec!["edited".into(), "remove this".into()] }).map_err(|error| error.to_string())?;
    wait_for(&client, &queued.chat_id, |snapshot| snapshot.queue.follow_up.first().map(String::as_str) == Some("edited"), Duration::from_secs(5))?;
    client.replace_queue(&queued.chat_id, &awui_client::QueueState { ids: vec![], steering: vec![], follow_up: vec!["remove this".into(), "keep behind".into()] }).map_err(|error| error.to_string())?;
    wait_for(&client, &queued.chat_id, |snapshot| snapshot.queue.follow_up == ["remove this", "keep behind"], Duration::from_secs(5))?;
    client.replace_queue(&queued.chat_id, &awui_client::QueueState { ids: vec![], steering: vec![], follow_up: vec!["keep behind".into()] }).map_err(|error| error.to_string())?;
    client.send_message_mode(&queued.chat_id, "remove this", "stopAndSend").map_err(|error| error.to_string())?;
    wait_for(&client, &queued.chat_id, |snapshot| snapshot.queue.follow_up == ["keep behind"], Duration::from_secs(30))?;
    // The harness survives its queue after a promotion; a subsequent normal send must add one more row, never replace it.
    if client.get_chat(&queued.chat_id).map_err(|error| error.to_string())?.queue.follow_up.is_empty() { client.replace_queue(&queued.chat_id, &awui_client::QueueState { ids: vec![], steering: vec![], follow_up: vec!["keep behind".into()] }).map_err(|error| error.to_string())?; }
    wait_for(&client, &queued.chat_id, |snapshot| snapshot.queue.follow_up == ["keep behind"], Duration::from_secs(30))?;
    client.replace_queue(&queued.chat_id, &awui_client::QueueState { ids: vec![], steering: vec![], follow_up: vec![] }).map_err(|error| error.to_string())?;
    client.send_message_mode(&queued.chat_id, "keep behind", "stopAndSend").map_err(|error| error.to_string())?;
    let promoted = wait_for(&client, &queued.chat_id, |snapshot| snapshot.status == ChatStatus::Idle && snapshot.items.len() >= 4, Duration::from_secs(30))?;
    let prompts:Vec<&str> = promoted.items.iter().filter_map(|item| match item { ChatItem::User(user) => Some(user.text.as_str()), _ => None }).collect();
    assert_eq!(prompts.iter().filter(|text| **text == "remove this").count(), 1);
    assert_eq!(prompts.iter().filter(|text| **text == "keep behind").count(), 1);
    assert_eq!(prompts.iter().filter(|text| **text == "edited").count(), 0);
    assert!(promoted.context.as_ref().is_some_and(|context| context.percent.is_some()), "a server snapshot reports the context percentage");
    assert!(promoted.context.is_some(), "the fake reports a real context percentage");
    let refusal = client.replace_queue(&queued.chat_id, &awui_client::QueueState::default());
    assert!(matches!(refusal, Err(ClientError::Http { status: 409, .. })), "an idle queue is not running: {refusal:?}");
    client.close(&queued.chat_id).map_err(|error| error.to_string())?;
    Ok(())
}

fn wait_for(
    client: &Client,
    chat: &str,
    predicate: impl Fn(&awui_client::ChatSnapshot) -> bool,
    timeout: Duration,
) -> Result<awui_client::ChatSnapshot, String> {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        let snapshot = client.get_chat(chat).map_err(|error| error.to_string())?;
        if predicate(&snapshot) {
            return Ok(snapshot);
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    Err("condition did not arrive within its test bound".into())
}
