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
    let resumed = client.resume_chat(harness, workspace, native).unwrap_or_else(|error| panic!("{harness} did not resume {native}: {error}"));
    let expected_session = format!("{harness}:{native}");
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
    session_native(&b, "fake-b");
    client.send_message(&b.chat_id, "slow please").unwrap();
    until(&client, &b.chat_id, "the fake-b run", |snapshot| snapshot.status == ChatStatus::Running).await;
    let error = client.send_message_mode(&b.chat_id, "not taken", "steer").unwrap_err();
    assert!(matches!(error, ClientError::Http { status: 400, .. }), "{error:?}");
    client.send_message_mode(&b.chat_id, "queued", "followUp").expect("fake-b queues a follow-up");
    client.stop(&b.chat_id).unwrap();
    until(&client, &b.chat_id, "the stopped fake-b run", |snapshot| snapshot.status == ChatStatus::Idle).await;
    client.close(&b.chat_id).unwrap();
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
    let commands: Vec<String> = recorded_lines(&state).into_iter().filter_map(|row| row.get("commands").and_then(|command| command.get("type")).and_then(Value::as_str).map(str::to_string)).collect();
    assert!(commands.iter().any(|kind| kind == "steer") && commands.iter().any(|kind| kind == "follow_up"), "{commands:?}");
    assert!(commands.iter().any(|kind| kind == "abort"), "pi received its stop: {commands:?}");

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

