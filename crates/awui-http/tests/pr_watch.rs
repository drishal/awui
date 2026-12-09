#![cfg(unix)]
//! PR activity watches and CI repair over real HTTP. The scripted gh is local;
//! the chat owner, persistence, disposal/resume and actual log bounds are real.

use awui_core::config::{Env, ServerConfig, load_config};
use awui_core::saved_prompts::SavedPrompts;
use awui_core::workspaces::{WorkspaceInfo, Workspaces};
use awui_harness::chats::{Chats, Status};
use awui_harness::fake::FakeAdapter;
use awui_harness::types::Adapter;
use awui_http::app::{AppOptions, build_app};
use awui_http::assets::WebAssets;
use awui_http::boards::Board;
use awui_http::invites::{InviteStore, invites_file_of};
use awui_http::terminal::Terminals;
use axum::Router;
use serde_json::{Value, json};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

const URL: &str = "https://github.com/example/repo/pull/42";
struct Temporary(PathBuf);
impl Temporary {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("awui-pr-watch-http-{}-{}", std::process::id(), rand::random::<u64>()));
        for dir in ["repo", "home", "config/awui", "state", "bin"] { std::fs::create_dir_all(root.join(dir)).unwrap(); }
        std::fs::set_permissions(root.join("state"), std::fs::Permissions::from_mode(0o700)).unwrap();
        Self(root)
    }
    fn path(&self, name: &str) -> PathBuf { self.0.join(name) }
}
impl Drop for Temporary { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); } }

fn gh(t: &Temporary) {
    let script = r#"#!/usr/bin/env node
const fs = require("node:fs");
const a = process.argv.slice(2), root = process.cwd();
const data = JSON.parse(fs.readFileSync(root + "/activity.json", "utf8"));
const old = JSON.parse(fs.readFileSync(root + "/gh-calls.json", "utf8")); old.push(a); fs.writeFileSync(root + "/gh-calls.json", JSON.stringify(old));
if (a[0] === "pr" && a[1] === "checks") console.log(JSON.stringify(data.checks));
else if (a[0] === "pr" && a[1] === "view") console.log(JSON.stringify(data.pr));
else if (a[0] === "run" && a[1] === "view") console.log(data.log);
else { console.error("unexpected " + a.join(" ")); process.exit(2); }
"#;
    let file = t.path("bin/gh"); std::fs::write(&file, script).unwrap(); std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
    save(t, json!({
        "pr":{"url":URL,"title":"Fix the integration race","state":"OPEN","isDraft":false,"reviews":[{"author":{"login":"reviewer"},"body":"First one"}]},
        "checks":[{"name":"integration tests","bucket":"pass","state":"pass","link":"https://github.com/example/repo/actions/runs/931"}],
        "log":"failing test assertion only\n".repeat(4000),
    }));
    std::fs::write(t.path("repo/gh-calls.json"), "[]").unwrap();
}
fn save(t: &Temporary, value: Value) { std::fs::write(t.path("repo/activity.json"), value.to_string()).unwrap(); }
fn update(t: &Temporary, change: impl FnOnce(&mut Value)) {
    let mut value: Value = serde_json::from_str(&std::fs::read_to_string(t.path("repo/activity.json")).unwrap()).unwrap();
    change(&mut value); save(t, value);
}
fn calls(t: &Temporary) -> Vec<Value> { serde_json::from_str(&std::fs::read_to_string(t.path("repo/gh-calls.json")).unwrap()).unwrap() }

fn options(config: ServerConfig, workspaces: Workspaces, gh: PathBuf) -> AppOptions {
    let chats = Arc::new(Chats::new()); chats.set_self();
    let adapter: Arc<dyn Adapter> = Arc::new(FakeAdapter::new(None, None)); let status = adapter.status();
    let runner = || awui_core::github::Runner::new(gh.clone(), PathBuf::from("git"));
    AppOptions {
        config: config.clone(), web: WebAssets::default(), secret: vec![7; 32], password: None, user_config: None, env: Env::default(), version: "test".into(),
        terminals: Arc::new(Terminals::new()), workspaces: Arc::new(workspaces), chats, harnesses: vec![status], adapters: vec![adapter], github: runner(),
orchestration: None,
        trees: Arc::new(awui_core::worktrees::ManagedWorktrees::new(runner())), stacks: Arc::new(awui_core::stacks::PrStacks::open(runner(), &config.state_dir.join("pr-stacks.json"))), log: Arc::new(|_| {}),
        normalizer_transport: Arc::new(awui_http::normalizer::UreqTransport),
    }
}
async fn app(t: &Temporary) -> (Router, awui_http::app::AppState) {
    let (workspaces, warnings) = Workspaces::create(&[t.path("repo")], t.path("home")).await; assert!(warnings.is_empty());
    let config = load_config(&Env::from_pairs(&[
        ("HOST", "127.0.0.1"), ("HOME", t.path("home").to_str().unwrap()), ("AWUI_CONFIG_DIR", ""),
        ("AWUI_STATE_DIR", t.path("state").to_str().unwrap()), ("WORKSPACE_ROOTS", t.path("repo").to_str().unwrap()), ("AWUI_FAKE_DELAY_MS", "0"),
    ]), None).unwrap();
    let state_dir = config.state_dir.clone();
    build_app(options(config, workspaces, t.path("bin/gh")), InviteStore::open(Some(invites_file_of(&state_dir))), Board::open(None), SavedPrompts::open(None))
}

struct Server { base: String, handle: tokio::task::JoinHandle<()> }
impl Drop for Server { fn drop(&mut self) { self.handle.abort(); } }
async fn serve(router: Router) -> Server {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let handle = tokio::spawn(async move { let _ = axum::serve(listener, router.into_make_service_with_connect_info::<std::net::SocketAddr>()).await; });
    for _ in 0..100 {
        if request(&base, "GET", "/api/health", None).0.starts_with("HTTP/1.1 200") { return Server { base, handle }; }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("server did not start");
}
fn request(base: &str, method: &str, route: &str, body: Option<Value>) -> (String, Value) {
    let mut tcp = TcpStream::connect(base.trim_start_matches("http://")).unwrap(); tcp.set_read_timeout(Some(Duration::from_secs(15))).unwrap();
    let payload = body.map_or(String::new(), |body| body.to_string());
    write!(tcp, "{method} {route} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{payload}", payload.len()).unwrap();
    let mut text = String::new(); tcp.read_to_string(&mut text).unwrap();
    let status = text.lines().next().unwrap_or("").to_string(); let body = text.split("\r\n\r\n").last().unwrap_or("");
    (status, serde_json::from_str(body).unwrap_or(json!({"transport":text})))
}
async fn http(base: &str, method: &str, route: String, body: Option<Value>) -> (String, Value) {
    let base = base.to_string(); let method = method.to_string(); tokio::task::spawn_blocking(move || request(&base, &method, &route, body)).await.unwrap()
}
async fn workspace(server: &Server, t: &Temporary) -> WorkspaceInfo {
    let body = http(&server.base, "POST", "/api/workspaces/open".to_string(), Some(json!({"path":t.path("repo")}))).await.1;
    serde_json::from_value(body).unwrap()
}
async fn chat(server: &Server, ws: &WorkspaceInfo) -> Value {
    let body = http(&server.base, "POST", "/api/chats".to_string(), Some(json!({"harnessId":"fake","workspaceId":ws.id}))).await.1;
    assert!(body["chatId"].is_string(), "{body}"); body
}
async fn wait_idle(state: &awui_http::app::AppState, id: &str) {
    for _ in 0..200 {
        if state.chats().get(id).is_none_or(|chat| chat.status() == Status::Idle) { return; }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("chat did not settle");
}
fn activity(state: &awui_http::app::AppState, id: &str) -> Vec<Value> {
    state.chats().get(id).map(|chat| chat.items().into_iter().filter(|item| item["text"].as_str().is_some_and(|text| text.contains("awui PR activity"))).collect()).unwrap_or_default()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn baseline_changes_once_resume_and_remove_keep_the_same_owner() {
    let t = Temporary::new(); gh(&t);
    let (router, state) = app(&t).await; let server = serve(router).await; let ws = workspace(&server, &t).await; let chat = chat(&server, &ws).await;
    let id = chat["chatId"].as_str().unwrap();
    let (status, body) = http(&server.base, "POST", format!("/api/chats/{id}/pr-watch"), Some(json!({"url":URL}))).await;
    assert!(status.starts_with("HTTP/1.1 201"), "{body}");
    assert_eq!(body["watch"]["nativeId"], chat["sessionId"]);
    assert_eq!(body["watch"]["deliveredCount"], 0);
    assert_eq!(body["watch"]["url"], URL);
    let session = chat["sessionId"].as_str().unwrap().to_string();
    let native = session.strip_prefix("fake:").unwrap();
    state.tick_pr_watches_once().await;
    wait_idle(&state, id).await;
    assert!(activity(&state, id).is_empty());
    update(&t, |data| data["checks"] = json!([{"name":"integration tests","bucket":"fail","state":"failure","link":"https://github.com/example/repo/actions/runs/932"}]));
    state.tick_pr_watches_once().await;
    wait_idle(&state, id).await;
    assert_eq!(activity(&state, id).len(), 1);
    assert!(activity(&state, id)[0]["text"].as_str().unwrap().contains("integration tests: fail"));
    assert_eq!(activity(&state, id)[0]["source"], "agent");
    state.tick_pr_watches_once().await;
    wait_idle(&state, id).await;
    assert_eq!(activity(&state, id).len(), 1);
    assert!(calls(&t).iter().filter(|args| args[0] == "pr" && args[1] == "checks").all(|args| args.get(2).is_none_or(|value| value != "42")), "the current checkout checks call must stay unchanged");
    assert!(std::fs::read_to_string(t.path("state/pr-watches.json")).unwrap().contains("\"deliveredCount\":1"));
    http(&server.base, "POST", format!("/api/chats/{id}/dispose"), Some(json!({}))).await;
    let reopened = http(&server.base, "POST", "/api/chats/resume".to_string(), Some(json!({"harnessId":"fake","workspaceId":ws.id,"sessionId":session}))).await.1;
    assert_eq!(reopened["sessionId"], format!("fake:{native}"));
    let id = reopened["chatId"].as_str().unwrap();
    let listed = http(&server.base, "GET", format!("/api/chats/{id}/pr-watches"), None).await.1;
    assert_eq!(listed["watches"].as_array().unwrap().len(), 1);
    assert_eq!(listed["watches"][0]["deliveredCount"], 1);
    let removed = http(&server.base, "DELETE", format!("/api/chats/{id}/pr-watch"), Some(json!({"url":URL}))).await.1;
    assert_eq!(removed["removed"], true);
    let removed = http(&server.base, "DELETE", format!("/api/chats/{id}/pr-watch"), Some(json!({"url":URL}))).await.1;
    assert_eq!(removed["removed"], false);
    let stored: Value = serde_json::from_str(&std::fs::read_to_string(t.path("state/pr-watches.json")).unwrap()).unwrap();
    assert!(stored["watches"].as_array().unwrap().is_empty());
    let duplicate = http(&server.base, "GET", "/api/chats/not-a-chat/pr-watches".to_string(), None).await;
    assert_eq!(duplicate.1["code"], "chat_not_found");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_new_app_reads_persisted_watches_and_rejects_a_second_registration() {
    let t = Temporary::new(); gh(&t);
    let (router, state) = app(&t).await; let server = serve(router).await; let ws = workspace(&server, &t).await; let original = chat(&server, &ws).await;
    let id = original["chatId"].as_str().unwrap();
    let sent = http(&server.base, "POST", format!("/api/chats/{id}/messages"), Some(json!({"text":"summarize the parser"}))).await;
    assert!(sent.0.starts_with("HTTP/1.1 202"), "{sent:?}");
    wait_idle(&state, id).await;
    let created = http(&server.base, "POST", format!("/api/chats/{id}/pr-watch"), Some(json!({"url":URL}))).await;
    assert!(created.0.starts_with("HTTP/1.1 201"), "{created:?}");
    let duplicate = http(&server.base, "POST", format!("/api/chats/{id}/pr-watch"), Some(json!({"url":URL}))).await;
    assert_eq!(duplicate.1["code"], "watch_exists");
    let bad_url = http(&server.base, "POST", format!("/api/chats/{id}/pr-watch"), Some(json!({"url":"http://example.test/pull/42"}))).await;
    assert_eq!(bad_url.1["code"], "bad_pr");
    let session = original["sessionId"].as_str().unwrap();
    drop(server);
    let (router, state) = app(&t).await;
    // The new application's store lists the real saved owner, with no delivery
    // or fabricated session created merely by opening it.
    assert_eq!(state.pr_watches().list(Some(session)).len(), 1);
    assert_eq!(state.pr_watches().list(Some(session))[0].url, URL);
    assert!(state.chats().list().is_empty());
    let server = serve(router).await;
    let ws = workspace(&server, &t).await;
    let fresh_chat = chat(&server, &ws).await;
    let id = fresh_chat["chatId"].as_str().unwrap();
    let listed = http(&server.base, "GET", format!("/api/chats/{id}/pr-watches"), None).await.1;
    assert!(listed["watches"].as_array().unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn repair_opens_a_real_chat_with_the_actual_bounded_log_and_a_repair_record() {
    let t = Temporary::new(); gh(&t);
    update(&t, |data| {
        data["pr"]["title"] = json!("Fix an actual CI failure");
        data["checks"] = json!([{"name":"required verification","bucket":"fail","state":"failure","link":"https://github.com/example/repo/actions/runs/931"}]);
    });
    let (router, state) = app(&t).await; let server = serve(router).await; let ws = workspace(&server, &t).await;
    let (status, response) = http(&server.base, "POST", format!("/api/workspaces/{}/pr-repair", ws.id), Some(json!({"url":URL,"harnessId":"fake"}))).await;
    assert!(status.starts_with("HTTP/1.1 201"), "{response}");
    let id = response["chat"]["chatId"].as_str().unwrap();
    let chat = state.chats().get(id).unwrap(); let items = chat.items();
    let prompt = items.iter().find(|item| item["kind"] == "user").and_then(|item| item["text"].as_str()).unwrap();
    assert!(prompt.contains("actual CI failure"));
    assert!(prompt.contains("[awui: earlier log lines omitted]"));
    assert!(prompt.contains("failing test assertion only"));
    assert!(prompt.len() <= 34_000, "{}", prompt.len());
    assert_eq!(items[0]["source"], "agent");
    assert!(state.pr_watches().repaired(id));
    let stored: Value = serde_json::from_str(&std::fs::read_to_string(t.path("state/pr-watches.json")).unwrap()).unwrap();
    assert_eq!(stored["repairs"][0]["chatId"], id);
    assert!(calls(&t).iter().any(|args| args.as_array().unwrap() == &vec![json!("run"),json!("view"),json!("931"),json!("--log-failed")]));
    update(&t, |data| data["checks"] = json!([]));
    let (status, no_repair) = http(&server.base, "POST", format!("/api/workspaces/{}/pr-repair", ws.id), Some(json!({"url":URL,"harnessId":"fake"}))).await;
    assert!(status.starts_with("HTTP/1.1 409"), "{no_repair}");
    assert_eq!(no_repair["code"], "no_repair");
    let unsupported = http(&server.base, "POST", format!("/api/workspaces/{}/pr-repair", ws.id), Some(json!({"url":URL}))).await;
    assert_eq!(unsupported.1["code"], "no_repair");
    update(&t, |data| data["checks"] = json!([{"name":"required verification","bucket":"fail","state":"failure","link":"https://github.com/example/repo/actions/runs/931"}]));
    let unsupported = http(&server.base, "POST", format!("/api/workspaces/{}/pr-repair", ws.id), Some(json!({"url":URL}))).await;
    assert_eq!(unsupported.1["code"], "unsupported");
}
