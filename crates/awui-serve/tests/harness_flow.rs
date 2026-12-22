#![cfg(unix)]
//! Every harness family the registry builds, driven end to end through the real server and
//! `awui-client`: start, stream, a tool call, an approval, steer/follow-up where the adapter
//! declares them, stop, and a resume with the full native session id. Each child is the scripted
//! stand-in for that CLI, so no real harness, model, or credential is touched.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use awui_api::{ChatEvent, ChatItem, ChatSnapshot, ChatStatus, InteractionAnswer, StreamEvent, Workspace};
use awui_client::{Client, ClientError};
use awui_core::config::{Env, load_config};
use awui_core::user_config::read_user_config;
use serde_json::Value;

const WAIT: Duration = Duration::from_secs(25);

/// One test's own home, state, config, project and launcher folder, deleted on drop.
struct Fixture {
    root: PathBuf,
}

impl Fixture {
    fn new(label: &str) -> Self {
        let root = std::env::temp_dir().join(format!(
            "awui-harness-flow-{label}-{}-{}",
            std::process::id(),
            rand::random::<u64>()
        ));
        for dir in ["home", "state", "project", "config", "bin"] {
            std::fs::create_dir_all(root.join(dir)).unwrap();
        }
        Self { root }
    }

    fn path(&self, part: &str) -> PathBuf {
        self.root.join(part)
    }

    fn fixture(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures").join(name)
    }

    fn config(&self, yaml: &str) {
        std::fs::write(self.path("config/config.yml"), yaml).unwrap();
    }

    /// A launcher that records its argv and runs the fixture, as an installed CLI wrapper would.
    fn launcher(&self, name: &str, fixture: &str) -> PathBuf {
        let script = self.path(&format!("bin/{name}"));
        let node = std::env::var("NODE_BIN").unwrap_or_else(|_| "node".into());
        let argv = self.path("bin/argv.log");
        let fixture = Self::fixture(fixture);
        std::fs::write(
            &script,
            format!(
                "#!/bin/sh\nprintf '%s\\n' \"$@\" >> '{}'\nexec {} '{}' \"$@\"\n",
                argv.display(),
                shell(&node),
                shell(&fixture.display().to_string())
            ),
        )
        .unwrap();
        chmod_executable(&script);
        script
    }

    /// Start the real server over this fixture's folders and open its project.
    async fn serve(&self, harnesses: &str, extra: &[(&str, &str)]) -> (awui_serve::Server, Client, String, Workspace) {
        let mut pairs: Vec<(String, String)> = vec![
            ("PORT".into(), "0".into()),
            ("HOST".into(), "127.0.0.1".into()),
            ("HOME".into(), self.path("home").display().to_string()),
            ("AWUI_CONFIG_DIR".into(), self.path("config").display().to_string()),
            ("AWUI_STATE_DIR".into(), self.path("state").display().to_string()),
            ("WORKSPACE_ROOTS".into(), self.path("project").display().to_string()),
            ("AWUI_HARNESSES".into(), harnesses.into()),
            ("AWUI_HERDR".into(), "0".into()),
            ("PATH".into(), std::env::var("PATH").unwrap_or_default()),
        ];
        for (key, value) in extra {
            pairs.push(((*key).into(), (*value).into()));
        }
        let refs: Vec<(&str, &str)> = pairs.iter().map(|(key, value)| (key.as_str(), value.as_str())).collect();
        let env = Env::from_pairs(&refs);
        let settings = read_user_config(Some(&self.path("config"))).unwrap();
        let config = load_config(&env, settings.as_ref().map(|read| &read.config)).unwrap();
        let server = awui_serve::serve(config, settings, env).await.expect("the real server starts");
        let base = format!("http://{}", server.local_addr());
        let client = Client::new(&base).expect("the native client builds");
        let workspace = client.open_workspace(&self.path("project").display().to_string()).expect("the project opens");
        (server, client, base, workspace)
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn chmod_executable(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700)).unwrap();
}

fn shell(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

async fn stop(server: awui_serve::Server) {
    server.shutdown();
    tokio::time::timeout(Duration::from_secs(10), server).await.expect("the server drains").expect("the server shuts down");
}

fn said(snapshot: &ChatSnapshot, text: &str) -> bool {
    snapshot.items.iter().any(|item| matches!(item, ChatItem::Assistant(answer) if answer.text == text))
}

fn said_contains(snapshot: &ChatSnapshot, text: &str) -> bool {
    snapshot.items.iter().any(|item| matches!(item, ChatItem::Assistant(answer) if answer.text.contains(text)))
}

fn tool_named(snapshot: &ChatSnapshot, name: &str) -> bool {
    snapshot.items.iter().any(|item| matches!(item, ChatItem::Tool(tool) if tool.name == name))
}

fn session_native(snapshot: &ChatSnapshot, harness: &str) -> String {
    let session = snapshot.session_id.as_deref().unwrap_or_else(|| panic!("{harness} named no session: {snapshot:?}"));
    let (prefix, native) = session.split_once(':').unwrap_or_else(|| panic!("{harness}'s session is not harness-scoped: {session}"));
    assert_eq!(prefix, harness, "session {session} belongs to another harness");
    assert!(!native.is_empty(), "{harness} named an empty native id");
    native.to_string()
}

async fn until(client: &Client, chat_id: &str, label: &str, check: impl Fn(&ChatSnapshot) -> bool) -> ChatSnapshot {
    let deadline = Instant::now() + WAIT;
    loop {
        if let Ok(snapshot) = client.get_chat(chat_id)
            && check(&snapshot)
        {
            return snapshot;
        }
        if Instant::now() >= deadline {
            let last = client
                .get_chat(chat_id)
                .map(|snapshot| format!("status={:?} pending={:?} queue={:?} items={:?}", snapshot.status, snapshot.pending, snapshot.queue, snapshot.items))
                .unwrap_or_else(|error| format!("the chat could not be read: {error}"));
            panic!("{label} did not happen: {last}");
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// The first turn over SSE: connect, send, and require live deltas plus a settled status.
async fn streamed_turn(base: &str, client: &Client, chat_id: &str, text: &str, expected: &str) {
    let (events, stop) = awui_client::spawn_chat_stream_with_client(Client::builder(base), chat_id.to_string(), None);
    let deadline = Instant::now() + WAIT;
    loop {
        match events.recv_timeout(Duration::from_secs(5)).expect("the stream connected") {
            StreamEvent::Snapshot { .. } => break,
            StreamEvent::Connected { .. } | StreamEvent::Heartbeat | StreamEvent::Reconnecting { .. } => {}
            StreamEvent::Error(error) => panic!("the stream failed: {error}"),
            StreamEvent::Finished => panic!("the stream finished before its first snapshot"),
            StreamEvent::Event { .. } => {}
        }
        assert!(Instant::now() < deadline, "the stream sent no first snapshot");
    }
    client.send_message(chat_id, text).expect("the prompt is accepted");
    let mut deltas = String::new();
    let mut settled = false;
    while Instant::now() < deadline && !settled {
        match events.recv_timeout(Duration::from_secs(5)).expect("a stream frame arrived") {
            StreamEvent::Event { event, .. } => match *event {
                ChatEvent::Delta { field, append, .. } if field == "text" => deltas.push_str(&append),
                ChatEvent::Status { status, .. } if status.is_settled() => settled = true,
                _ => {}
            },
            StreamEvent::Snapshot { snapshot, .. } if snapshot.status.is_settled() && said(&snapshot, expected) => settled = true,
            StreamEvent::Snapshot { .. } | StreamEvent::Connected { .. } | StreamEvent::Heartbeat | StreamEvent::Reconnecting { .. } => {}
            StreamEvent::Error(error) => panic!("the stream failed: {error}"),
            StreamEvent::Finished => panic!("the stream ended before the run settled"),
        }
    }
    stop.stop();
    assert!(settled, "the status settled on the stream");
    assert!(!deltas.is_empty(), "the answer streamed as deltas, not one item: {deltas:?}");
    let snapshot = until(client, chat_id, "the streamed answer", |snapshot| snapshot.status == ChatStatus::Idle && said(snapshot, expected)).await;
    assert_eq!(deltas, expected, "the deltas join into the answer; items={:?}", snapshot.items);
}

/// Answer the first pending card with its first option, or confirm it when it lists none.
async fn answer_first(client: &Client, chat_id: &str, confirm: bool) -> String {
    let snapshot = until(client, chat_id, "an approval card", |snapshot| !snapshot.pending.is_empty()).await;
    let request = snapshot.pending[0].clone();
    let answer = if confirm {
        InteractionAnswer::Confirm { confirmed: true }
    } else {
        let value = request.options.first().cloned().unwrap_or_else(|| panic!("the card lists no option: {request:?}"));
        InteractionAnswer::Select { value }
    };
    client.answer_request(chat_id, &request.id, &answer).expect("the card takes its answer");
    request.title
}


fn recorded_lines(path: &Path) -> Vec<Value> {
    std::fs::read_to_string(path).unwrap_or_default().lines().filter_map(|line| serde_json::from_str(line).ok()).collect()
}

/// Resume the closed chat by its full native id and prove the resumed chat answers.
async fn resume_and_answer(client: &Client, harness: &str, workspace: &str, native: &str, prompt: &str, expected: &str) {
    // Codex's writer lock is released by its killed helper child asynchronously; a held
    // lease is retried until the dead holder is reaped, as a person reopening would.
    let deadline = Instant::now() + Duration::from_secs(10);
    let resumed = loop {
        match client.resume_chat(harness, workspace, native) {
            Ok(chat) => break chat,
            Err(ClientError::Http { status: 409, code, .. }) if code == "session_held" && Instant::now() < deadline => tokio::time::sleep(Duration::from_millis(50)).await,
            Err(error) => panic!("{harness} did not resume {native}: {error}"),
        }
    };
    let expected_session = format!("{harness}:{native}");
    // A resumed child may name its session after the handshake, as it did when it was created.
    // A deferred resume shows its transcript while the handshake runs. Its first prompt must
    // wait for the harness to accept, or the handshake's own settle would end that run.
    let resumed = until(client, &resumed.chat_id, "the resumed session", |snapshot| snapshot.session_id.is_some() && (snapshot.status == ChatStatus::Idle || snapshot.config.model.is_some())).await;
    assert_eq!(resumed.session_id.as_deref(), Some(expected_session.as_str()), "{harness} resumed under another id");
    client.send_message(&resumed.chat_id, prompt).expect("the resumed chat takes a prompt");
    until(client, &resumed.chat_id, "the resumed answer", |snapshot| snapshot.status == ChatStatus::Idle && said(snapshot, expected)).await;
    client.close(&resumed.chat_id).expect("the resumed chat closes");
}

// ---- the stand-ins --------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn fake_and_fake_b_flow_through_the_registry() {
    let fixture = Fixture::new("fake");
    fixture.config("# the in-process stand-ins need no launch\n");
    let (server, client, base, workspace) = fixture.serve("fake,fake-b", &[]).await;
    let bootstrap = client.bootstrap().unwrap();
    let fake = bootstrap.harnesses.iter().find(|row| row.id == "fake").expect("the fake row");
    assert!(fake.available);
    assert!(fake.capabilities.supports_steer && fake.capabilities.supports_follow_up && fake.capabilities.supports_fork);
    assert!(fake.capabilities.supports_rename && fake.capabilities.supports_compact && fake.capabilities.supports_permission_mode);
    assert!(fake.capabilities.supports_account_selection && fake.capabilities.supports_resume_command);
    let fake_b = bootstrap.harnesses.iter().find(|row| row.id == "fake-b").expect("the fake-b row");
    assert!(!fake_b.capabilities.supports_steer, "fake-b declares no steer");
    assert!(fake_b.capabilities.supports_follow_up);

    let chat = client.create_chat("fake", &workspace.id).unwrap();
    let native = session_native(&chat, "fake");
    streamed_turn(&base, &client, &chat.chat_id, "hello there", "Echo: hello there\n\n- line 1 with **markdown**").await;

    client.send_message(&chat.chat_id, "tool please").unwrap();
    until(&client, &chat.chat_id, "the fake tool", |snapshot| snapshot.status == ChatStatus::Idle && snapshot.items.iter().any(|item| matches!(item, ChatItem::Tool(_)))).await;

    client.send_message(&chat.chat_id, "ask please").unwrap();
    let title = answer_first(&client, &chat.chat_id, true).await;
    assert!(title.starts_with("Allow tool:"), "{title}");
    until(&client, &chat.chat_id, "the approved answer", |snapshot| snapshot.status == ChatStatus::Idle && said_contains(snapshot, "ask please")).await;

    client.send_message(&chat.chat_id, "slow please").unwrap();
    until(&client, &chat.chat_id, "the fake run", |snapshot| snapshot.status == ChatStatus::Running).await;
    client.send_message_mode(&chat.chat_id, "steer here", "steer").expect("the fake steers");
    client.send_message_mode(&chat.chat_id, "queue here", "followUp").expect("the fake queues a follow-up");
    until(&client, &chat.chat_id, "the fake queue", |snapshot| snapshot.queue.steering.iter().any(|text| text == "steer here") && snapshot.queue.follow_up.iter().any(|text| text == "queue here")).await;
    client.stop(&chat.chat_id).expect("the fake stops");
    until(&client, &chat.chat_id, "the stopped fake run", |snapshot| snapshot.status == ChatStatus::Idle).await;

    client.close(&chat.chat_id).unwrap();
    resume_and_answer(&client, "fake", &workspace.id, &native, "after resume", "Echo: after resume\n\n- line 1 with **markdown**").await;

    // Fake B refuses exactly what it does not declare, at the server route as well as the pill.
    let b = client.create_chat("fake-b", &workspace.id).unwrap();
    let b_native = session_native(&b, "fake-b");
    client.send_message(&b.chat_id, "slow please").unwrap();
    until(&client, &b.chat_id, "the fake-b run", |snapshot| snapshot.status == ChatStatus::Running).await;
    let error = client.send_message_mode(&b.chat_id, "not taken", "steer").unwrap_err();
    assert!(matches!(error, ClientError::Http { status: 400, .. }), "{error:?}");
    client.send_message_mode(&b.chat_id, "queued", "followUp").expect("fake-b queues a follow-up");
    until(&client, &b.chat_id, "fake-b's follow-up row", |snapshot| snapshot.queue.follow_up.iter().any(|text| text == "queued")).await;
    client.stop(&b.chat_id).unwrap();
    until(&client, &b.chat_id, "the stopped fake-b run", |snapshot| snapshot.status == ChatStatus::Idle).await;
    client.close(&b.chat_id).unwrap();
    resume_and_answer(&client, "fake-b", &workspace.id, &b_native, "after resume", "Echo: after resume\n\n- line 1 with **markdown**").await;
    stop(server).await;
}

/// Pi's launcher argv, for the resume proof: the adapter must pass the session's full native id.
fn pi_argv(fixture: &Fixture) -> Vec<String> {
    std::fs::read_to_string(fixture.path("bin/argv.log")).unwrap_or_default().lines().map(str::to_string).collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn pi_flow_through_the_registry() {
    let fixture = Fixture::new("pi");
    let launcher = fixture.launcher("pi", "fake-pi.mjs");
    let state = fixture.path("state/pi.jsonl");
    fixture.config(&format!(
        "harnesses:\n  pi:\n    command: {}\n    env:\n      FAKE_PI_STATE: {}\n      PI_CODING_AGENT_DIR: {}\n",
        serde_json::to_string(&launcher.display().to_string()).unwrap(),
        serde_json::to_string(&state.display().to_string()).unwrap(),
        serde_json::to_string(&fixture.path("home/.pi/agent").display().to_string()).unwrap(),
    ));
    let (server, client, base, workspace) = fixture.serve("pi", &[]).await;
    let row = client.bootstrap().unwrap().harnesses.into_iter().find(|row| row.id == "pi").expect("the pi row");
    assert!(row.available);
    assert!(row.capabilities.supports_steer && row.capabilities.supports_follow_up, "pi steers and queues");
    assert!(row.capabilities.supports_fork && row.capabilities.supports_branches, "pi sessions branch");
    assert!(!row.capabilities.supports_permission_mode && !row.capabilities.supports_account_selection);

    let chat = client.create_chat("pi", &workspace.id).unwrap();
    let native = session_native(&chat, "pi");
    streamed_turn(&base, &client, &chat.chat_id, "hello there", "Echo: hello there").await;

    client.send_message(&chat.chat_id, "tool please").unwrap();
    until(&client, &chat.chat_id, "pi's bash call", |snapshot| snapshot.status == ChatStatus::Idle && tool_named(snapshot, "bash")).await;

    client.send_message(&chat.chat_id, "ask please").unwrap();
    let title = answer_first(&client, &chat.chat_id, false).await;
    assert!(title.contains("bash"), "{title}");
    until(&client, &chat.chat_id, "pi after the approval", |snapshot| snapshot.status == ChatStatus::Idle && said(snapshot, "Echo: ask please")).await;
    let answers: Vec<Value> = recorded_lines(&state).into_iter().filter_map(|row| row.get("answers").cloned()).collect();
    assert_eq!(answers.first().and_then(|answer| answer.get("value").and_then(Value::as_str)), Some("Approve"), "{answers:?}");

    client.send_message(&chat.chat_id, "slow please").unwrap();
    until(&client, &chat.chat_id, "pi's slow run", |snapshot| snapshot.status == ChatStatus::Running).await;
    client.send_message_mode(&chat.chat_id, "go on", "steer").expect("pi steers");
    until(&client, &chat.chat_id, "pi's steering row", |snapshot| snapshot.queue.steering.iter().any(|text| text == "go on")).await;
    client.send_message_mode(&chat.chat_id, "next please", "followUp").expect("pi queues a follow-up");
    until(&client, &chat.chat_id, "pi's follow-up row", |snapshot| snapshot.queue.follow_up.iter().any(|text| text == "next please")).await;
    client.stop(&chat.chat_id).expect("pi stops");
    until(&client, &chat.chat_id, "the stopped pi run", |snapshot| snapshot.status == ChatStatus::Idle).await;
    let sent: Vec<Value> = recorded_lines(&state).into_iter().filter_map(|row| row.get("commands").cloned()).collect();
    let commands: Vec<&str> = sent.iter().filter_map(|command| command["type"].as_str()).collect();
    // Pi decides whether a correction joins the running turn, so it goes as a prompt that says "steer".
    assert!(sent.iter().any(|command| command["type"] == "prompt" && command["streamingBehavior"] == "steer" && command["message"] == "go on"), "{sent:?}");
    assert!(commands.contains(&"follow_up"), "{commands:?}");
    assert!(commands.contains(&"abort"), "pi received its stop: {commands:?}");

    client.close(&chat.chat_id).unwrap();
    resume_and_answer(&client, "pi", &workspace.id, &native, "after resume", "Echo: after resume").await;
    let argv = pi_argv(&fixture);
    assert!(argv.iter().any(|arg| arg == "--session"), "a resumed pi child names its session: {argv:?}");
    assert!(
        argv.iter().any(|arg| arg == &native || arg.ends_with(&format!("_{native}.jsonl"))),
        "the full native id reaches pi's launcher, directly or as its own session file: {argv:?}"
    );
    stop(server).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn omp_flow_through_the_registry() {
    let fixture = Fixture::new("omp");
    let launcher = fixture.launcher("omp", "fake-omp.mjs");
    let state = fixture.path("state/omp.json");
    fixture.config(&format!(
        "harnesses:\n  omp:\n    command: {}\n    env:\n      FAKE_OMP_STATE: {}\n      OMP_AGENT_DIR: {}\n",
        serde_json::to_string(&launcher.display().to_string()).unwrap(),
        serde_json::to_string(&state.display().to_string()).unwrap(),
        serde_json::to_string(&fixture.path("home/.omp/agent").display().to_string()).unwrap(),
    ));
    let (server, client, base, workspace) = fixture.serve("omp", &[]).await;
    let row = client.bootstrap().unwrap().harnesses.into_iter().find(|row| row.id == "omp").expect("the omp row");
    assert!(row.available);
    assert!(row.capabilities.supports_steer && row.capabilities.supports_follow_up);
    assert!(row.capabilities.supports_account_selection, "omp pins an account per session");
    assert!(row.capabilities.supports_fork && row.capabilities.supports_branches);

    let chat = client.create_chat("omp", &workspace.id).unwrap();
    let native = session_native(&chat, "omp");
    streamed_turn(&base, &client, &chat.chat_id, "hello there", "omp says hello there").await;

    client.send_message(&chat.chat_id, "tool please").unwrap();
    until(&client, &chat.chat_id, "omp's bash call", |snapshot| snapshot.status == ChatStatus::Idle && tool_named(snapshot, "bash")).await;

    client.send_message(&chat.chat_id, "ask please").unwrap();
    let title = answer_first(&client, &chat.chat_id, false).await;
    assert!(title.contains("bash"), "{title}");
    until(&client, &chat.chat_id, "omp after the approval", |snapshot| snapshot.status == ChatStatus::Idle && said(snapshot, "omp says ask please")).await;

    client.send_message(&chat.chat_id, "slow please").unwrap();
    until(&client, &chat.chat_id, "omp's slow run", |snapshot| snapshot.status == ChatStatus::Running).await;
    client.send_message_mode(&chat.chat_id, "go on", "steer").expect("omp steers");
    until(&client, &chat.chat_id, "omp's steering row", |snapshot| snapshot.queue.steering.iter().any(|text| text == "go on")).await;
    client.send_message_mode(&chat.chat_id, "next please", "followUp").expect("omp queues a follow-up");
    until(&client, &chat.chat_id, "omp's follow-up row", |snapshot| snapshot.queue.follow_up.iter().any(|text| text == "next please")).await;
    client.stop(&chat.chat_id).expect("omp stops");
    until(&client, &chat.chat_id, "the stopped omp run", |snapshot| snapshot.status == ChatStatus::Idle).await;

    client.close(&chat.chat_id).unwrap();
    resume_and_answer(&client, "omp", &workspace.id, &native, "after resume", "omp says after resume").await;
    let argv = std::fs::read_to_string(fixture.path("bin/argv.log")).unwrap_or_default();
    assert!(argv.lines().any(|arg| arg == &native), "the full native id reaches omp's launcher: {argv}");
    stop(server).await;
}

// ---- Hermes: the profile gateway is the agent ----------------------------------------------

/// A child process a test owns and reaps, so no gateway outlives its fixture.
struct Process(std::process::Child);
impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn recorded(path: &Path) -> Value {
    std::fs::read_to_string(path).ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or(Value::Null)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn hermes_flow_through_the_registry() {
    let fixture = Fixture::new("hermes");
    let home = fixture.path("home/.hermes");
    std::fs::create_dir_all(&home).unwrap();
    let state = fixture.path("state/hermes.json");
    let mut child = std::process::Command::new("node")
        .arg(Fixture::fixture("fake-hermes-gateway.mjs"))
        .arg(&home)
        .env("FAKE_HERMES_STATE", &state)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::inherit())
        .spawn()
        .expect("the scripted gateway starts");
    let mut ready = [0u8; 6];
    use std::io::Read as _;
    child.stdout.take().expect("the gateway announces readiness").read_exact(&mut ready).expect("the gateway is ready");
    let gateway = Process(child);
    fixture.config("harnesses:\n  hermes:\n    command: /nonexistent/hermes\n");
    let home_text = home.display().to_string();
    let (server, client, base, workspace) = fixture.serve("hermes", &[("HERMES_HOME", &home_text)]).await;
    let row = client.bootstrap().unwrap().harnesses.into_iter().find(|row| row.id == "hermes").expect("the hermes row");
    assert!(row.available, "the gateway owns its home: {row:?}");
    assert!(row.capabilities.supports_steer && row.capabilities.supports_follow_up);
    assert!(!row.capabilities.supports_fork && !row.capabilities.supports_branches);
    assert!(!row.capabilities.supports_queue_edit && !row.capabilities.supports_permission_mode);
    assert!(!row.capabilities.supports_resume_command && row.capabilities.supports_rewind);

    let chat = client.create_chat("hermes", &workspace.id).unwrap();
    let chat = until(&client, &chat.chat_id, "hermes' stored session", |snapshot| snapshot.session_id.is_some()).await;
    let native = session_native(&chat, "hermes");
    streamed_turn(&base, &client, &chat.chat_id, "hello there", "hermes says hello there").await;

    client.send_message(&chat.chat_id, "tool please").unwrap();
    until(&client, &chat.chat_id, "hermes' read call", |snapshot| snapshot.status == ChatStatus::Idle && tool_named(snapshot, "read")).await;

    client.send_message(&chat.chat_id, "ask please").unwrap();
    let title = answer_first(&client, &chat.chat_id, false).await;
    assert_eq!(title, "Approve terminal?");
    until(&client, &chat.chat_id, "hermes after the approval", |snapshot| snapshot.status == ChatStatus::Idle && said(snapshot, "hermes says ask please")).await;

    client.send_message(&chat.chat_id, "hold please").unwrap();
    until(&client, &chat.chat_id, "hermes' held turn", |snapshot| snapshot.status == ChatStatus::Running && said_contains(snapshot, "holding")).await;
    client.send_message_mode(&chat.chat_id, "use the other file", "steer").expect("hermes steers a live turn");
    until(&client, &chat.chat_id, "hermes' steered answer", |snapshot| snapshot.status == ChatStatus::Idle && said(snapshot, "hermes says hold please")).await;
    let steers = recorded(&state)["steers"].as_array().cloned().unwrap_or_default();
    assert_eq!(steers.last().and_then(|steer| steer["status"].as_str()), Some("queued"), "{steers:?}");

    client.send_message(&chat.chat_id, "hold please").unwrap();
    until(&client, &chat.chat_id, "hermes' second held turn", |snapshot| snapshot.status == ChatStatus::Running && said_contains(snapshot, "holding")).await;
    client.send_message_mode(&chat.chat_id, "and then this", "followUp").expect("hermes queues a follow-up");
    until(&client, &chat.chat_id, "hermes' queued turn", |snapshot| snapshot.status == ChatStatus::Idle && said(snapshot, "hermes says and then this")).await;

    client.send_message(&chat.chat_id, "hold please").unwrap();
    until(&client, &chat.chat_id, "hermes' third held turn", |snapshot| snapshot.status == ChatStatus::Running && said_contains(snapshot, "holding")).await;
    client.stop(&chat.chat_id).expect("hermes stops");
    until(&client, &chat.chat_id, "the stopped hermes run", |snapshot| snapshot.status == ChatStatus::Idle).await;
    let canonical = recorded(&state.with_file_name("hermes.json.canonical.json"));
    let calls: Vec<String> = canonical.as_array().into_iter().flatten().filter_map(|call| call["name"].as_str().map(str::to_string)).collect();
    assert!(calls.iter().any(|name| name == "session.interrupt"), "the stop reached the owner: {calls:?}");

    client.close(&chat.chat_id).unwrap();
    resume_and_answer(&client, "hermes", &workspace.id, &native, "after resume", "hermes says after resume").await;
    stop(server).await;
    drop(gateway);
}

// ---- Claude Code: stream-json over stdio --------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn claude_flow_through_the_registry() {
    let fixture = Fixture::new("claude");
    let state = fixture.path("state/claude.json");
    let claude_home = fixture.path("home/.claude");
    fixture.config(&format!(
        "harnesses:\n  claude:\n    command: {}\n    env:\n      CLAUDE_CONFIG_DIR: {}\n      FAKE_CLAUDE_STATE: {}\n",
        serde_json::to_string(&Fixture::fixture("fake-claude.mjs").display().to_string()).unwrap(),
        serde_json::to_string(&claude_home.display().to_string()).unwrap(),
        serde_json::to_string(&state.display().to_string()).unwrap(),
    ));
    let (server, client, base, workspace) = fixture.serve("claude", &[]).await;
    let row = client.bootstrap().unwrap().harnesses.into_iter().find(|row| row.id == "claude").expect("the claude row");
    assert!(row.available);
    assert!(row.capabilities.supports_steer && row.capabilities.supports_follow_up);
    assert!(row.capabilities.supports_fork && row.capabilities.supports_branches && row.capabilities.supports_read_only_open);
    assert!(row.capabilities.supports_permission_mode && row.capabilities.supports_resume_command);
    assert!(!row.capabilities.supports_handoff && !row.capabilities.supports_rewind);

    let chat = client.create_chat("claude", &workspace.id).unwrap();
    let chat = until(&client, &chat.chat_id, "claude's own session", |snapshot| snapshot.session_id.is_some()).await;
    let native = session_native(&chat, "claude");
    assert_eq!(native.len(), 36, "the CLI names a UUID: {native}");
    streamed_turn(&base, &client, &chat.chat_id, "hello there", "claude says hello there").await;

    client.send_message(&chat.chat_id, "tool please").unwrap();
    until(&client, &chat.chat_id, "claude's read call", |snapshot| snapshot.status == ChatStatus::Idle && tool_named(snapshot, "Read")).await;

    client.send_message(&chat.chat_id, "ask please").unwrap();
    let title = answer_first(&client, &chat.chat_id, false).await;
    assert!(title.contains("Bash"), "{title}");
    until(&client, &chat.chat_id, "claude after the approval", |snapshot| snapshot.status == ChatStatus::Idle && said(snapshot, "claude says ask please")).await;

    client.send_message(&chat.chat_id, "ask first").unwrap();
    until(&client, &chat.chat_id, "claude's approval before steering", |snapshot| !snapshot.pending.is_empty()).await;
    client.send_message_mode(&chat.chat_id, "also this", "steer").expect("claude steers");
    client.send_message_mode(&chat.chat_id, "and then that", "followUp").expect("claude queues a follow-up");
    until(&client, &chat.chat_id, "claude's queue", |snapshot| snapshot.queue.steering.iter().any(|text| text == "also this") && snapshot.queue.follow_up.iter().any(|text| text == "and then that")).await;
    let pending = until(&client, &chat.chat_id, "claude's open card", |snapshot| !snapshot.pending.is_empty()).await;
    let request = pending.pending[0].clone();
    client.answer_request(&chat.chat_id, &request.id, &InteractionAnswer::Select { value: request.options.first().cloned().unwrap_or_default() }).expect("the approval is answered");
    until(&client, &chat.chat_id, "claude's queued turn", |snapshot| snapshot.status == ChatStatus::Idle && said(snapshot, "claude says and then that")).await;

    client.send_message(&chat.chat_id, "slow please").unwrap();
    until(&client, &chat.chat_id, "claude's slow run", |snapshot| snapshot.status == ChatStatus::Running && said_contains(snapshot, "claude says")).await;
    client.send_message_mode(&chat.chat_id, "never run", "followUp").expect("a follow-up waits behind the slow run");
    client.stop(&chat.chat_id).expect("claude stops");
    until(&client, &chat.chat_id, "the stopped claude run", |snapshot| snapshot.status == ChatStatus::Idle).await;
    until(&client, &chat.chat_id, "claude's cancelled follow-up", |_| recorded(&state)["cancelled"].as_array().is_some_and(|cancelled| cancelled.len() == 1)).await;
    assert!(!said_contains(&client.get_chat(&chat.chat_id).unwrap(), "never run"), "a stop drops what it queued");

    client.close(&chat.chat_id).unwrap();
    resume_and_answer(&client, "claude", &workspace.id, &native, "after resume", "claude says after resume").await;
    stop(server).await;
}

// ---- Codex: app-server JSON-RPC ------------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn codex_flow_through_the_registry() {
    let fixture = Fixture::new("codex");
    let launcher = fixture.launcher("codex", "fake-codex.mjs");
    let state = fixture.path("state/codex.json");
    let codex_home = fixture.path("home/.codex");
    fixture.config(&format!(
        "harnesses:\n  codex:\n    command: {}\n    env:\n      CODEX_HOME: {}\n      FAKE_CODEX_HOME: {}\n      FAKE_CODEX_STATE: {}\n",
        serde_json::to_string(&launcher.display().to_string()).unwrap(),
        serde_json::to_string(&codex_home.display().to_string()).unwrap(),
        serde_json::to_string(&codex_home.display().to_string()).unwrap(),
        serde_json::to_string(&state.display().to_string()).unwrap(),
    ));
    let (server, client, base, workspace) = fixture.serve("codex", &[]).await;
    let row = client.bootstrap().unwrap().harnesses.into_iter().find(|row| row.id == "codex").expect("the codex row");
    assert!(row.available);
    assert!(row.capabilities.supports_steer && row.capabilities.supports_follow_up);
    assert!(row.capabilities.supports_fork && !row.capabilities.supports_branches);
    assert!(row.capabilities.supports_permission_mode && row.capabilities.supports_resume_command);
    assert!(!row.capabilities.supports_handoff && !row.capabilities.supports_rewind);

    let chat = client.create_chat("codex", &workspace.id).unwrap();
    let chat = until(&client, &chat.chat_id, "codex's own thread", |snapshot| snapshot.session_id.is_some()).await;
    let native = session_native(&chat, "codex");
    streamed_turn(&base, &client, &chat.chat_id, "hello there", "Fake reply: hello there").await;

    client.send_message(&chat.chat_id, "tool please").unwrap();
    until(&client, &chat.chat_id, "codex's shell call", |snapshot| snapshot.status == ChatStatus::Idle && tool_named(snapshot, "shell")).await;

    client.send_message(&chat.chat_id, "ask please").unwrap();
    let title = answer_first(&client, &chat.chat_id, false).await;
    assert!(title.to_ascii_lowercase().contains("command") || title.to_ascii_lowercase().contains("shell"), "{title}");
    until(&client, &chat.chat_id, "codex after the approval", |snapshot| snapshot.status == ChatStatus::Idle && said(snapshot, "Ran the command.")).await;

    client.send_message(&chat.chat_id, "slow please").unwrap();
    until(&client, &chat.chat_id, "codex's slow run", |snapshot| snapshot.status == ChatStatus::Running).await;
    client.send_message_mode(&chat.chat_id, "make it shorter", "steer").expect("codex steers");
    until(&client, &chat.chat_id, "codex's recorded steer", |_| recorded(&state)["steers"].as_array().is_some_and(|steers| steers.iter().any(|steer| steer["text"] == "make it shorter"))).await;
    client.send_message_mode(&chat.chat_id, "queued please", "followUp").expect("codex queues a follow-up");
    until(&client, &chat.chat_id, "codex's queued turn", |snapshot| snapshot.status == ChatStatus::Idle && said(snapshot, "Fake reply: queued please")).await;

    client.send_message(&chat.chat_id, "slow please").unwrap();
    until(&client, &chat.chat_id, "codex's second slow run", |snapshot| snapshot.status == ChatStatus::Running).await;
    client.stop(&chat.chat_id).expect("codex stops");
    until(&client, &chat.chat_id, "the stopped codex run", |snapshot| snapshot.status == ChatStatus::Idle).await;

    client.close(&chat.chat_id).unwrap();
    resume_and_answer(&client, "codex", &workspace.id, &native, "after resume", "Fake reply: after resume").await;
    stop(server).await;
}

// ---- OpenCode: one shared HTTP server -------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn opencode_flow_through_the_registry() {
    let fixture = Fixture::new("opencode");
    let state = fixture.path("state/opencode.json");
    let xdg = fixture.path("home/.config");
    fixture.config(&format!(
        "harnesses:\n  opencode:\n    command: {}\n    env:\n      FAKE_OPENCODE_STATE: {}\n      FAKE_OPENCODE_DELAY_MS: \"30\"\n      XDG_CONFIG_HOME: {}\n",
        serde_json::to_string(&Fixture::fixture("fake-opencode.mjs").display().to_string()).unwrap(),
        serde_json::to_string(&state.display().to_string()).unwrap(),
        serde_json::to_string(&xdg.display().to_string()).unwrap(),
    ));
    let (server, client, base, workspace) = fixture.serve("opencode", &[]).await;
    let row = client.bootstrap().unwrap().harnesses.into_iter().find(|row| row.id == "opencode").expect("the opencode row");
    assert!(row.available);
    assert!(row.capabilities.supports_steer && row.capabilities.supports_follow_up);
    assert!(row.capabilities.supports_thinking_default && row.capabilities.supports_agent_selection);
    assert!(!row.capabilities.supports_branches && !row.capabilities.supports_read_only_open);
    assert!(!row.capabilities.supports_permission_mode && !row.capabilities.supports_resume_command);

    let chat = client.create_chat("opencode", &workspace.id).unwrap();
    streamed_turn(&base, &client, &chat.chat_id, "hello there", "Echo: hello there").await;
    let chat = until(&client, &chat.chat_id, "opencode's own session", |snapshot| snapshot.session_id.is_some()).await;
    let native = session_native(&chat, "opencode");

    client.send_message(&chat.chat_id, "tool please").unwrap();
    until(&client, &chat.chat_id, "opencode's read call", |snapshot| snapshot.status == ChatStatus::Idle && tool_named(snapshot, "read")).await;

    client.send_message(&chat.chat_id, "ask please").unwrap();
    let title = answer_first(&client, &chat.chat_id, false).await;
    assert!(!title.is_empty(), "the shell call names itself");
    until(&client, &chat.chat_id, "opencode after the approval", |snapshot| snapshot.status == ChatStatus::Idle && said(snapshot, "Echo: ask please")).await;


    client.send_message(&chat.chat_id, "slow please").unwrap();
    until(&client, &chat.chat_id, "opencode's slow run", |snapshot| snapshot.status == ChatStatus::Running && said_contains(snapshot, "1 2 3")).await;
    client.send_message_mode(&chat.chat_id, "steer here", "steer").expect("opencode steers");
    client.send_message_mode(&chat.chat_id, "queue here", "followUp").expect("opencode queues a follow-up");
    until(&client, &chat.chat_id, "opencode's steered step", |snapshot| said_contains(snapshot, "Steered: steer here")).await;
    until(&client, &chat.chat_id, "opencode's queued turn", |snapshot| snapshot.status == ChatStatus::Idle && said(snapshot, "Echo: queue here")).await;

    client.close(&chat.chat_id).unwrap();
    let resumed = client.resume_chat("opencode", &workspace.id, &native).expect("opencode resumes its own session");
    let expected = format!("opencode:{native}");
    let resumed = until(&client, &resumed.chat_id, "opencode's resumed session", |snapshot| snapshot.session_id.is_some() && (snapshot.status == ChatStatus::Idle || snapshot.config.model.is_some())).await;
    assert_eq!(resumed.session_id.as_deref(), Some(expected.as_str()), "opencode resumed under another id");
    client.send_message(&resumed.chat_id, "after resume").unwrap();
    until(&client, &resumed.chat_id, "the resumed answer", |snapshot| snapshot.status == ChatStatus::Idle && said(snapshot, "Echo: after resume")).await;
    // A stop is the last action on this shared server: the interrupted run must not be
    // followed by another prompt, which the stand-in would deliver into a stale queue.
    client.send_message(&resumed.chat_id, "slow please").unwrap();
    until(&client, &resumed.chat_id, "opencode's stoppable run", |snapshot| snapshot.status == ChatStatus::Running && said_contains(snapshot, "1 2 3")).await;
    client.stop(&resumed.chat_id).expect("opencode stops");
    until(&client, &resumed.chat_id, "the stopped opencode run", |snapshot| snapshot.status == ChatStatus::Idle).await;
    client.close(&resumed.chat_id).unwrap();
    stop(server).await;
}

// ---- Grok Build: ACP over stdio, sessions in its own store ----------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn grok_flow_through_the_registry() {
    let fixture = Fixture::new("grok");
    let launcher = fixture.launcher("grok", "fake-grok.mjs");
    let state = fixture.path("state/grok.json");
    let grok_home = fixture.path("home/.grok");
    fixture.config(&format!(
        "harnesses:\n  grok:\n    command: {}\n    env:\n      GROK_HOME: {}\n      FAKE_GROK_HOME: {}\n      FAKE_GROK_STATE: {}\n",
        serde_json::to_string(&launcher.display().to_string()).unwrap(),
        serde_json::to_string(&grok_home.display().to_string()).unwrap(),
        serde_json::to_string(&grok_home.display().to_string()).unwrap(),
        serde_json::to_string(&state.display().to_string()).unwrap(),
    ));
    let (server, client, base, workspace) = fixture.serve("grok", &[]).await;
    let row = client.bootstrap().unwrap().harnesses.into_iter().find(|row| row.id == "grok").expect("the grok row");
    assert!(row.available);
    assert!(!row.capabilities.supports_steer && !row.capabilities.supports_follow_up);
    assert!(!row.capabilities.supports_rename && !row.capabilities.supports_fork && !row.capabilities.supports_compact);
    assert!(row.capabilities.supports_resume_command && row.capabilities.supports_html_render);
    assert!(row.capabilities.supports_model_selection && row.capabilities.supports_thinking_level);
    assert!(!row.capabilities.supports_queue_edit && !row.capabilities.supports_permission_mode);

    let chat = client.create_chat("grok", &workspace.id).unwrap();
    let chat = until(&client, &chat.chat_id, "grok's own session", |snapshot| snapshot.session_id.is_some()).await;
    let native = session_native(&chat, "grok");
    streamed_turn(&base, &client, &chat.chat_id, "hello there", "grok says hello there").await;
    let error = client.rename(&chat.chat_id, "Renamed?").unwrap_err();
    assert!(matches!(error, ClientError::Http { status: 400, .. }), "grok refuses a rename it does not declare: {error:?}");

    client.send_message(&chat.chat_id, "tool please").unwrap();
    until(&client, &chat.chat_id, "grok's read call", |snapshot| snapshot.status == ChatStatus::Idle && tool_named(snapshot, "read_file")).await;

    client.send_message(&chat.chat_id, "ask please").unwrap();
    let title = answer_first(&client, &chat.chat_id, false).await;
    assert_eq!(title, "Bash");
    until(&client, &chat.chat_id, "grok after the approval", |snapshot| snapshot.status == ChatStatus::Idle && said(snapshot, "grok says ask please")).await;

    let slow = format!("slow {}", "x".repeat(120));
    client.send_message(&chat.chat_id, &slow).unwrap();
    until(&client, &chat.chat_id, "grok's slow run", |snapshot| snapshot.status == ChatStatus::Running).await;
    let error = client.send_message_mode(&chat.chat_id, "not taken", "steer").unwrap_err();
    assert!(matches!(error, ClientError::Http { status: 400, .. }), "{error:?}");
    let error = client.send_message_mode(&chat.chat_id, "not queued", "followUp").unwrap_err();
    assert!(matches!(error, ClientError::Http { status: 400, .. }), "{error:?}");
    client.stop(&chat.chat_id).expect("grok stops");
    until(&client, &chat.chat_id, "the stopped grok run", |snapshot| snapshot.status == ChatStatus::Idle).await;

    client.close(&chat.chat_id).unwrap();
    resume_and_answer(&client, "grok", &workspace.id, &native, "after resume", "grok says after resume").await;
    stop(server).await;
}

// ---- DeepSeek Harness: ACP app with its own session log ------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn dsh_flow_through_the_registry() {
    let fixture = Fixture::new("dsh");
    let launcher = fixture.launcher("dsh", "fake-dsh.mjs");
    let state = fixture.path("state/dsh.json");
    let dsh_home = fixture.path("home/.dsh");
    let package = dsh_home.join("profiles/acp/node_modules/@deepseek-ai/dsh-acp-app/package.json");
    std::fs::create_dir_all(package.parent().unwrap()).unwrap();
    std::fs::write(&package, serde_json::json!({"name":"@deepseek-ai/dsh-acp-app","version":"0.2.2-alpha.3"}).to_string()).unwrap();
    fixture.config(&format!(
        "harnesses:\n  dsh:\n    command: {}\n    env:\n      DSH_HOME: {}\n      FAKE_DSH_HOME: {}\n      FAKE_DSH_STATE: {}\n      FAKE_DSH_MARKER: {}\n      AWUI_DSH_FLOW: \"0\"\n",
        serde_json::to_string(&launcher.display().to_string()).unwrap(),
        serde_json::to_string(&dsh_home.display().to_string()).unwrap(),
        serde_json::to_string(&dsh_home.display().to_string()).unwrap(),
        serde_json::to_string(&state.display().to_string()).unwrap(),
        serde_json::to_string(&fixture.path("state/dsh-args.txt").display().to_string()).unwrap(),
    ));
    let (server, client, base, workspace) = fixture.serve("dsh", &[]).await;
    let row = client.bootstrap().unwrap().harnesses.into_iter().find(|row| row.id == "dsh").expect("the dsh row");
    assert!(row.available, "{row:?}");
    assert!(!row.capabilities.supports_steer && !row.capabilities.supports_follow_up);
    assert!(!row.capabilities.supports_rename && !row.capabilities.supports_fork && !row.capabilities.supports_compact);
    assert!(row.capabilities.supports_html_render && !row.capabilities.supports_resume_command);
    assert!(row.capabilities.supports_model_selection && row.capabilities.supports_thinking_level);
    assert!(!row.capabilities.supports_queue_edit && !row.capabilities.supports_permission_mode);

    let chat = client.create_chat("dsh", &workspace.id).unwrap();
    let chat = until(&client, &chat.chat_id, "dsh's own session", |snapshot| snapshot.session_id.is_some()).await;
    let native = session_native(&chat, "dsh");
    streamed_turn(&base, &client, &chat.chat_id, "hello there", "dsh says hello there").await;
    let error = client.rename(&chat.chat_id, "Renamed?").unwrap_err();
    assert!(matches!(error, ClientError::Http { status: 400, .. }), "dsh refuses a rename it does not declare: {error:?}");

    client.send_message(&chat.chat_id, "tool please").unwrap();
    until(&client, &chat.chat_id, "dsh's read call", |snapshot| snapshot.status == ChatStatus::Idle && tool_named(snapshot, "read")).await;

    client.send_message(&chat.chat_id, "ask please").unwrap();
    let title = answer_first(&client, &chat.chat_id, false).await;
    assert!(!title.is_empty(), "the command card names itself");
    until(&client, &chat.chat_id, "dsh after the approval", |snapshot| snapshot.status == ChatStatus::Idle && said(snapshot, "dsh says ask please")).await;

    let slow = format!("slow {}", "x".repeat(120));
    client.send_message(&chat.chat_id, &slow).unwrap();
    until(&client, &chat.chat_id, "dsh's slow run", |snapshot| snapshot.status == ChatStatus::Running).await;
    let error = client.send_message_mode(&chat.chat_id, "not taken", "steer").unwrap_err();
    assert!(matches!(error, ClientError::Http { status: 400, .. }), "{error:?}");
    let error = client.send_message_mode(&chat.chat_id, "not queued", "followUp").unwrap_err();
    assert!(matches!(error, ClientError::Http { status: 400, .. }), "{error:?}");
    client.stop(&chat.chat_id).expect("dsh stops");
    until(&client, &chat.chat_id, "the stopped dsh run", |snapshot| snapshot.status == ChatStatus::Idle).await;

    client.close(&chat.chat_id).unwrap();
    resume_and_answer(&client, "dsh", &workspace.id, &native, "after resume", "dsh says after resume").await;
    stop(server).await;
}

// ---- A custom ACP agent from config.yml ----------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn custom_acp_flow_through_the_registry() {
    let fixture = Fixture::new("acp");
    let state = fixture.path("state/acp.json");
    fixture.config(&format!(
        "harnesses:\n  acp:\n    - id: custom-agent\n      name: Custom Agent\n      command: {}\n      env:\n        FAKE_ACP_STATE: {}\n",
        serde_json::to_string(&Fixture::fixture("fake-acp.mjs").display().to_string()).unwrap(),
        serde_json::to_string(&state.display().to_string()).unwrap(),
    ));
    let (server, client, base, workspace) = fixture.serve("custom-agent", &[]).await;
    let row = client.bootstrap().unwrap().harnesses.into_iter().find(|row| row.id == "custom-agent").expect("the configured agent row");
    assert_eq!(row.display_name, "Custom Agent");
    assert!(row.available, "{row:?}");
    assert!(!row.capabilities.supports_steer && !row.capabilities.supports_follow_up);
    assert!(!row.capabilities.supports_rename && !row.capabilities.supports_compact && !row.capabilities.supports_fork);
    assert!(row.capabilities.supports_permission_mode && row.capabilities.supports_html_render);
    assert!(!row.capabilities.supports_read_only_open && !row.capabilities.supports_queue_edit && !row.capabilities.supports_resume_command);

    let chat = client.create_chat("custom-agent", &workspace.id).unwrap();
    let chat = until(&client, &chat.chat_id, "the ACP agent's own session", |snapshot| snapshot.session_id.is_some()).await;
    let native = session_native(&chat, "custom-agent");
    streamed_turn(&base, &client, &chat.chat_id, "hello there", "acp says ok").await;
    let error = client.rename(&chat.chat_id, "Renamed?").unwrap_err();
    assert!(matches!(error, ClientError::Http { status: 400, .. }), "the ACP agent refuses a rename it does not declare: {error:?}");

    client.send_message(&chat.chat_id, "tool please").unwrap();
    until(&client, &chat.chat_id, "the ACP read call", |snapshot| snapshot.status == ChatStatus::Idle && tool_named(snapshot, "read_file")).await;

    client.send_message(&chat.chat_id, "ask please").unwrap();
    let title = answer_first(&client, &chat.chat_id, false).await;
    assert!(!title.is_empty(), "the permission card names its tool");
    until(&client, &chat.chat_id, "the answered ACP permission", |snapshot| snapshot.status == ChatStatus::Idle && snapshot.pending.is_empty()).await;

    let slow = format!("slow {}", "x".repeat(120));
    client.send_message(&chat.chat_id, &slow).unwrap();
    until(&client, &chat.chat_id, "the ACP slow run", |snapshot| snapshot.status == ChatStatus::Running).await;
    let error = client.send_message_mode(&chat.chat_id, "not taken", "steer").unwrap_err();
    assert!(matches!(error, ClientError::Http { status: 400, .. }), "{error:?}");
    let error = client.send_message_mode(&chat.chat_id, "not queued", "followUp").unwrap_err();
    assert!(matches!(error, ClientError::Http { status: 400, .. }), "{error:?}");
    client.stop(&chat.chat_id).expect("the ACP agent stops");
    until(&client, &chat.chat_id, "the stopped ACP run", |snapshot| snapshot.status == ChatStatus::Idle).await;

    client.close(&chat.chat_id).unwrap();
    resume_and_answer(&client, "custom-agent", &workspace.id, &native, "after resume", "acp says ok").await;
    stop(server).await;
}

