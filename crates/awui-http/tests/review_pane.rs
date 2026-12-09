#![cfg(unix)]
//! Real route coverage for Review against the server's scripted fake harness.
//! Comments live in the server's state folder, never in its harness transcript.
use awui_core::config::{Env, load_config};
use awui_core::workspaces::{WorkspaceInfo, Workspaces};
use awui_harness::chats::Chats;
use awui_harness::fake::FakeAdapter;
use awui_harness::types::Adapter;
use awui_http::app::{AppOptions, build_app};
use awui_http::assets::WebAssets;
use awui_http::boards::Board;
use awui_http::invites::{InviteStore, invites_file_of};
use awui_http::terminal::Terminals;
use serde_json::{Value, json};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

struct Temporary { path: PathBuf }
impl Temporary {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("awui-t4-review-{}", std::process::id()));
        for dir in ["repo", "bin", "home", "config/awui", "state"] { std::fs::create_dir_all(path.join(dir)).unwrap(); }
        std::fs::set_permissions(path.join("state"), std::fs::Permissions::from_mode(0o700)).unwrap();
        Self { path }
    }
    fn at(&self, name: &str) -> PathBuf { self.path.join(name) }
}
impl Drop for Temporary { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.path); } }
struct Server { base: String, handle: tokio::task::JoinHandle<()> }
impl Drop for Server { fn drop(&mut self) { self.handle.abort(); } }

async fn server(t: &Temporary) -> (Server, awui_http::app::AppState, WorkspaceInfo) {
    let (workspaces, warnings) = Workspaces::create(&[t.at("repo")], t.at("home")).await;
    assert!(warnings.is_empty(), "{warnings:?}");
    let config = load_config(&Env::from_pairs(&[("HOME", t.at("home").to_str().unwrap()), ("AWUI_CONFIG_DIR", ""), ("AWUI_STATE_DIR", t.at("state").to_str().unwrap()), ("WORKSPACE_ROOTS", t.at("repo").to_str().unwrap()), ("AWUI_FAKE_DELAY_MS", "0"), ("AWUI_GH_BIN", t.at("bin/gh").to_str().unwrap())]), None).unwrap();
    let state_dir = config.state_dir.clone();
    let chats = Arc::new(Chats::new()); chats.set_self();
    let adapter: Arc<dyn Adapter> = Arc::new(FakeAdapter::new(None, None));
    let runner = || awui_core::github::Runner::new(t.at("bin/gh"), PathBuf::from("git"));
    let app = build_app(AppOptions {
        config: config.clone(), web: WebAssets::default(), secret: vec![7; 32], password: None, user_config: None, env: Env::default(), version: "test".into(), terminals: Arc::new(Terminals::new()), workspaces: Arc::new(workspaces), chats,
        harnesses: vec![adapter.status()], adapters: vec![adapter], github: runner(),
orchestration: None,
        trees: Arc::new(awui_core::worktrees::ManagedWorktrees::new(runner())), stacks: Arc::new(awui_core::stacks::PrStacks::open(runner(), &config.state_dir.join("pr-stacks.json"))), log: Arc::new(|_| {}), normalizer_transport: Arc::new(awui_http::normalizer::UreqTransport),
    }, InviteStore::open(Some(invites_file_of(&state_dir))), Board::open(None), awui_core::saved_prompts::SavedPrompts::open(None));
    let workspace = app.1.workspaces().open(t.at("repo").to_str().unwrap()).await.unwrap();
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let handle = tokio::spawn(async move { let _ = axum::serve(listener, app.0.into_make_service_with_connect_info::<std::net::SocketAddr>()).await; });
    let started = Instant::now();
    while !request(&base, "GET", "/api/health", None).0.contains("200") { assert!(started.elapsed() < Duration::from_secs(10)); tokio::time::sleep(Duration::from_millis(10)).await; }
    (Server { base, handle }, app.1, workspace)
}

fn request(base: &str, method: &str, route: &str, body: Option<Value>) -> (String, Value) {
    let mut socket = TcpStream::connect(base.trim_start_matches("http://")).unwrap();
    socket.set_read_timeout(Some(Duration::from_secs(15))).unwrap();
    let bytes = body.map_or(String::new(), |body| body.to_string());
    write!(socket, "{method} {route} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{bytes}", bytes.len()).unwrap();
    let mut text = String::new(); socket.read_to_string(&mut text).unwrap();
    (text.lines().next().unwrap_or("").to_string(), text.split("\r\n\r\n").last().map_or(Value::Null, |text| serde_json::from_str(text).unwrap_or(json!({"transport":text}))))
}
fn threads(base: &str, chat: &str) -> Vec<Value> { request(base, "GET", &format!("/api/chats/{chat}/review-threads"), None).1["threads"].as_array().unwrap().clone() }

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn pins_replies_status_send_detach_and_delete_are_real_routes() {
    let t = Temporary::new();
    let (server, state, workspace) = server(&t).await;
    let (_, created) = request(&server.base, "POST", "/api/chats", Some(json!({"harnessId":"fake","workspaceId":workspace.id})));
    let chat = created["chatId"].as_str().unwrap();
    request(&server.base, "POST", &format!("/api/chats/{chat}/messages"), Some(json!({"text":"showcase"})));
    let began = Instant::now();
    while !matches!(state.chats().get(chat).map(|chat| chat.status()), Some(awui_harness::chats::Status::Idle)) { assert!(began.elapsed() < Duration::from_secs(5), "fake harness did not settle: {:?}", state.chats().get(chat).map(|chat| chat.items())); tokio::time::sleep(Duration::from_millis(20)).await; }
    let items: Vec<awui_view::turns::ChatItem> = serde_json::from_value(state.chats().get(chat).unwrap().items().into()).unwrap();
    let files = awui_view::review::collect_changes(&items, &t.at("repo").to_string_lossy());
    assert!(!files.is_empty(), "real fake-harness transcript produced changed files");
    let line = serde_json::from_value(files[0].edits[0].tool.diff.as_ref().unwrap().extra["lines"][0].clone()).unwrap();
    let anchor = awui_view::review::anchor_of(&files[0].path, &line);
    let (status, first) = request(&server.base, "POST", &format!("/api/chats/{chat}/review-threads"), Some(json!({"anchor":anchor,"text":"Make the new name clearer"})));
    assert!(status.contains("201"), "{status} {first}");
    let id = first["id"].as_str().unwrap();
    request(&server.base, "POST", &format!("/api/chats/{chat}/review-threads/{id}/notes"), Some(json!({"text":"Use the original context too"})));
    request(&server.base, "POST", &format!("/api/chats/{chat}/review-threads/{id}/status"), Some(json!({"status":"resolved"})));
    assert_eq!(threads(&server.base, chat)[0]["status"], "resolved");
    request(&server.base, "POST", &format!("/api/chats/{chat}/review-threads/{id}/status"), Some(json!({"status":"open"})));
    let (_, sent) = request(&server.base, "POST", &format!("/api/chats/{chat}/review-threads/send"), Some(json!({"target":{"kind":"chat","chatId":chat},"stale":[]})));
    assert_eq!(sent["sent"], 1);
    assert_eq!(sent["accepted"], true);
    assert_eq!(threads(&server.base, chat)[0]["notes"].as_array().unwrap().len(), 2);
    let (status, _) = request(&server.base, "DELETE", &format!("/api/chats/{chat}/review-threads/{id}"), None);
    assert!(status.contains("200"), "{status}");
    assert!(threads(&server.base, chat).is_empty());
}
