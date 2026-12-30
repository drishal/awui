//! Explicit-open resume intents through the router and deterministic fake adapters.
//! No native CLI, external process, port fixture, or model call is involved.
use std::{io::{Read, Write}, net::SocketAddr, path::PathBuf, sync::Arc, time::{Duration, Instant}};
use awui_core::{config::{Env, load_config}, workspaces::{WorkspaceInfo, Workspaces}};
use awui_harness::{chats::{Chats, SideMeta, Status}, fake::FakeAdapter, types::Adapter};
use awui_http::{app::{AppOptions, AppState, build_app, sessions_to_resume}, boards::Board, invites::InviteStore};
use serde_json::{Value, json};

struct Fixture { root: PathBuf, base: String, state: AppState, workspace: WorkspaceInfo, handle: tokio::task::JoinHandle<()> }
impl Drop for Fixture { fn drop(&mut self) { self.handle.abort(); let _ = std::fs::remove_dir_all(&self.root); } }
fn runner() -> awui_core::github::Runner { awui_core::github::Runner::new("gh", "git") }
async fn fixture() -> Fixture {
    let root = std::env::temp_dir().join(format!("awui-resume-open-{}", rand::random::<u64>()));
    let project = root.join("repo");
    for dir in [&project, &root.join("home"), &root.join("state")] { std::fs::create_dir_all(dir).unwrap(); }
    let env = Env::from_pairs(&[("HOME", root.join("home").to_str().unwrap()), ("AWUI_CONFIG_DIR", root.join("config").to_str().unwrap()), ("AWUI_STATE_DIR", root.join("state").to_str().unwrap()), ("WORKSPACE_ROOTS", project.to_str().unwrap()), ("AWUI_HERDR", "0"), ("AWUI_FAKE_DELAY_MS", "0")]);
    let config = load_config(&env, None).unwrap();
    let (workspaces, warnings) = Workspaces::create(&[project.clone()], root.join("home")).await;
    assert!(warnings.is_empty());
    let workspace = workspaces.open(project.to_str().unwrap()).await.unwrap();
    let a: Arc<dyn Adapter> = Arc::new(FakeAdapter::new(Some("fake"), Some("Fake")));
    let b: Arc<dyn Adapter> = Arc::new(FakeAdapter::new(Some("fake-b"), Some("Other")));
    let chats = Arc::new(Chats::new()); chats.set_self();
    let (router, state) = build_app(AppOptions { config: config.clone(), web: Default::default(), secret: vec![4; 32], password: None, user_config: None, env, version: "test".into(), terminals: Arc::new(awui_http::terminal::Terminals::new()), workspaces: Arc::new(workspaces), chats, harnesses: vec![a.status(), b.status()], adapters: vec![a, b], github: runner(), trees: Arc::new(awui_core::worktrees::ManagedWorktrees::new(runner())), stacks: Arc::new(awui_core::stacks::PrStacks::open(runner(), &config.state_dir.join("pr-stacks.json"))), orchestration: None, normalizer_transport: Arc::new(awui_http::normalizer::UreqTransport), log: Arc::new(|_| {}) }, InviteStore::open(None), Board::open(None), awui_core::saved_prompts::SavedPrompts::open(None));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let handle = tokio::spawn(async move { let _ = axum::serve(listener, router.into_make_service_with_connect_info::<SocketAddr>()).await; });
    Fixture { root, base, state, workspace, handle }
}
async fn request(f: &Fixture, method: &str, path: &str, body: Option<Value>) -> (u16, Value) {
    let (address, method, path) = (f.base.clone(), method.to_string(), path.to_string());
    tokio::task::spawn_blocking(move || {
        let mut tcp = std::net::TcpStream::connect(address.strip_prefix("http://").unwrap()).unwrap();
        tcp.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        let body = body.map_or(String::new(), |body| body.to_string());
        write!(tcp, "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}", body.len()).unwrap();
        let mut text = String::new(); tcp.read_to_string(&mut text).unwrap();
        let status = text.lines().next().unwrap_or("").split(' ').nth(1).unwrap_or("0").parse().unwrap_or(0);
        (status, serde_json::from_str(text.split("\r\n\r\n").nth(1).unwrap_or("{}")).unwrap_or(json!({"transport":text})))
    }).await.unwrap()
}
async fn chat(f: &Fixture, harness: &str) -> Value {
    let answer = request(f, "POST", "/api/chats", Some(json!({"harnessId":harness,"workspaceId":f.workspace.id}))).await;
    assert_eq!(answer.0, 201, "{answer:?}"); answer.1
}
async fn send(f: &Fixture, id: &str, text: &str) {
    let answer = request(f, "POST", &format!("/api/chats/{id}/messages"), Some(json!({"text":text}))).await;
    assert_eq!(answer.0, 202, "{answer:?}");
    settle(f, id).await;
}
async fn settle(f: &Fixture, id: &str) {
    let until = Instant::now() + Duration::from_secs(6);
    while f.state.chats().get(id).is_none_or(|chat| chat.status() != Status::Idle) { assert!(Instant::now() < until, "fake harness did not settle"); tokio::time::sleep(Duration::from_millis(10)).await; }
}
async fn reopen(f: &Fixture, harness: &str, session: &str) -> (u16, Value) {
    request(f, "POST", "/api/chats/resume", Some(json!({"harnessId":harness,"workspaceId":f.workspace.id,"sessionId":session}))).await
}
fn resume_prompts(f: &Fixture, id: &str) -> usize {
    f.state.chats().get(id).unwrap().items().iter().filter(|item| item["kind"] == "user" && item["text"] == "Resume working.").count()
}

#[tokio::test(flavor="multi_thread",worker_threads=2)]
async fn an_explicit_open_sends_the_intent_once() {
    let f = fixture().await;
    let created = chat(&f, "fake").await;
    let id = created["chatId"].as_str().unwrap();
    send(&f, id, "persist me").await;
    let session = created["sessionId"].as_str().unwrap();
    f.state.resume_intents().mark_many(&[session], awui_http::security::now_millis() as f64);
    assert_eq!(resume_prompts(&f, id), 0, "recording an intent never starts work");

    let (status, opened) = reopen(&f, "fake", session).await;
    assert_eq!(status, 200, "{opened}");
    settle(&f, id).await;
    assert_eq!(resume_prompts(&f, id), 1);
    assert!(f.state.resume_intents().all(awui_http::security::now_millis() as f64).is_empty());

    let (status, second) = reopen(&f, "fake", session).await;
    assert_eq!(status, 200, "{second}");
    assert_eq!(second["chatId"], id, "the second open attaches to the same writer");
    settle(&f, id).await;
    assert_eq!(resume_prompts(&f, id), 1);

    let (status, _) = request(&f, "POST", &format!("/api/chats/{id}/dispose"), None).await;
    assert_eq!(status, 200);
    let (status, cold) = reopen(&f, "fake", session).await;
    assert_eq!(status, 201, "{cold}");
    let cold_id = cold["chatId"].as_str().unwrap();
    settle(&f, cold_id).await;
    assert_eq!(resume_prompts(&f, cold_id), 1, "the reopened history keeps the single resume turn");
    assert_eq!(cold["items"].as_array().unwrap().iter().filter(|item|item["kind"]=="user").map(|item|item["text"].clone()).collect::<Vec<_>>(), [json!("persist me"), json!("Resume working.")]);
}

#[tokio::test(flavor="multi_thread",worker_threads=2)]
async fn turning_auto_resume_off_discards_pending_work_and_does_not_send_on_open() {
    let f = fixture().await;
    let created = chat(&f, "fake").await;
    let id = created["chatId"].as_str().unwrap();
    send(&f, id, "persist me").await;
    let session = created["sessionId"].as_str().unwrap();
    let now = awui_http::security::now_millis() as f64;
    f.state.resume_intents().mark_many(&[session], now);

    let (status, disabled) = request(&f, "PUT", "/api/settings", Some(json!({"autoResume":false}))).await;
    assert_eq!(status, 200, "{disabled}");
    assert_eq!(disabled["values"]["autoResume"], false);
    let disk = awui_http::resume_intents::ResumeIntents::open(&f.state.config().state_dir);
    assert!(disk.all(now).is_empty(), "a restart cannot resurrect the discarded intent");

    f.state.resume_intents().mark_many(&[session], now);
    let (status, opened) = reopen(&f, "fake", session).await;
    assert_eq!(status, 200, "{opened}");
    assert_eq!(resume_prompts(&f, id), 0);
    assert!(f.state.resume_intents().all(now).is_empty());
    let (status, enabled) = request(&f, "PUT", "/api/settings", Some(json!({"autoResume":true}))).await;
    assert_eq!(status, 200, "{enabled}");
    assert_eq!(enabled["values"]["autoResume"], true);
    let (status, _) = reopen(&f, "fake", session).await;
    assert_eq!(status, 200);
    assert_eq!(resume_prompts(&f, id), 0);
}

#[tokio::test(flavor="multi_thread",worker_threads=2)]
async fn a_nonmatching_harness_leaves_the_intent_pending() {
    let f = fixture().await;
    let created = chat(&f, "fake-b").await;
    let id = created["chatId"].as_str().unwrap();
    send(&f, id, "persist in the other harness").await;
    let native = created["sessionId"].as_str().unwrap().trim_start_matches("fake-b:");
    f.state.resume_intents().mark_many(&[format!("fake:{native}")], awui_http::security::now_millis() as f64);
    let (status, opened) = reopen(&f, "fake-b", created["sessionId"].as_str().unwrap()).await;
    assert_eq!(status, 200, "{opened}");
    settle(&f, id).await;
    assert_eq!(resume_prompts(&f, id), 0);
    assert_eq!(f.state.resume_intents().all(awui_http::security::now_millis() as f64), [format!("fake:{native}")]);
}

#[tokio::test(flavor="multi_thread",worker_threads=2)]
async fn a_new_open_without_an_intent_sends_nothing() {
    let f = fixture().await;
    let created = chat(&f, "fake").await;
    let id = created["chatId"].as_str().unwrap();
    send(&f, id, "persist me").await;
    let (status, opened) = reopen(&f, "fake", created["sessionId"].as_str().unwrap()).await;
    assert_eq!(status, 200, "{opened}");
    settle(&f, id).await;
    assert_eq!(resume_prompts(&f, id), 0);
}

#[tokio::test(flavor="multi_thread",worker_threads=2)]
async fn a_side_open_does_not_consume_or_send() {
    let f = fixture().await;
    let parent = chat(&f, "fake").await;
    let parent_id = parent["chatId"].as_str().unwrap();
    send(&f, parent_id, "base for a side question").await;
    let (status, side) = request(&f, "POST", &format!("/api/chats/{parent_id}/side"), Some(json!({"question":"read only"}))).await;
    assert_eq!(status, 201, "{side}");
    let child = side["snapshot"]["chatId"].as_str().unwrap();
    settle(&f, child).await;
    let session = side["snapshot"]["sessionId"].as_str().unwrap();
    f.state.resume_intents().mark_many(&[session], awui_http::security::now_millis() as f64);
    let (status, opened) = reopen(&f, "fake", session).await;
    assert_eq!(status, 200, "{opened}");
    settle(&f, child).await;
    let live = f.state.chats().get(child).unwrap();
    assert_eq!(live.side_meta().map(|meta|meta.read_only), Some(true));
    assert_eq!(resume_prompts(&f, child), 0);
    assert_eq!(f.state.resume_intents().all(awui_http::security::now_millis() as f64), [session]);

    let (status, _) = request(&f, "POST", &format!("/api/chats/{child}/dispose"), None).await;
    assert_eq!(status, 200);
    let (status, opened) = reopen(&f, "fake", session).await;
    assert_eq!(status, 201, "{opened}");
    let reopened_id = opened["chatId"].as_str().unwrap();
    settle(&f, reopened_id).await;
    assert_eq!(resume_prompts(&f, reopened_id), 0, "a cold read-only side reopen sends nothing");
    let (_, sessions) = request(&f, "GET", "/api/sessions", None).await;
    assert!(!sessions["sessions"].as_array().unwrap().iter().any(|row|row["id"]==session), "a side session never leaks into the ordinary list");
    assert_eq!(f.state.resume_intents().all(awui_http::security::now_millis() as f64), [session]);
}

#[tokio::test(flavor="multi_thread",worker_threads=2)]
async fn a_bot_open_does_not_consume_or_send() {
    let f = fixture().await;
    let created = chat(&f, "fake").await;
    let id = created["chatId"].as_str().unwrap();
    send(&f, id, "persist bot work").await;
    let session = created["sessionId"].as_str().unwrap();
    f.state.chats().get(id).unwrap().attach_bot("bot", "Atlas", "fake");
    f.state.resume_intents().mark_many(&[session], awui_http::security::now_millis() as f64);
    let (status, opened) = reopen(&f, "fake", session).await;
    assert_eq!(status, 200, "{opened}");
    settle(&f, id).await;
    assert_eq!(resume_prompts(&f, id), 0);
    assert_eq!(f.state.resume_intents().all(awui_http::security::now_millis() as f64), [session]);
}

#[tokio::test(flavor="multi_thread",worker_threads=2)]
async fn shutdown_selection_takes_only_running_user_chats() {
    let f = fixture().await;
    let created = chat(&f, "fake").await;
    let id = created["chatId"].as_str().unwrap();
    let chat = f.state.chats().get(id).unwrap();
    assert!(sessions_to_resume([&chat]).is_empty(), "an idle chat is not running");
    chat.mark_running();
    assert_eq!(sessions_to_resume([&chat]), [created["sessionId"].as_str().unwrap()]);

    let bot = f.state.chats().create(f.state.adapter_for("fake").unwrap().as_ref(), f.workspace.clone());
    bot.mark_running(); bot.attach_bot("bot", "Atlas", "fake");
    assert!(sessions_to_resume([&bot]).is_empty());
    let side = f.state.chats().create(f.state.adapter_for("fake").unwrap().as_ref(), f.workspace.clone());
    side.attach_side(SideMeta { id: "side".into(), parent_session_id: created["sessionId"].as_str().unwrap().into(), read_only: true, context_mode: "brief".into(), anchor_turn: None, through_turn: 0, inherited_turns: None, created_at: 0 });
    side.mark_running();
    assert!(sessions_to_resume([&side]).is_empty());
    let ordinary = f.state.chats().create(f.state.adapter_for("fake").unwrap().as_ref(), f.workspace.clone());
    ordinary.hide(); ordinary.mark_running();
    assert!(sessions_to_resume([&ordinary]).is_empty());
    chat.dispose("test end");
    assert!(sessions_to_resume([&chat]).is_empty());
}
