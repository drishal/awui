#![cfg(unix)]
//! The guided tour and PR draft through the real router. Only gh is a stand-in;
//! git repositories, the hidden fake writer and HTTP requests are real.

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
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::Duration;

struct Temporary(PathBuf);
impl Temporary {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("awui-pr-tour-http-{}-{}", std::process::id(), rand::random::<u64>()));
        for dir in ["repo", "remote.git", "bin", "home", "config/awui", "state"] {
            std::fs::create_dir_all(root.join(dir)).unwrap();
        }
        std::fs::set_permissions(root.join("state"), std::fs::Permissions::from_mode(0o700)).unwrap();
        Self(root)
    }
    fn path(&self, name: &str) -> PathBuf { self.0.join(name) }
}
impl Drop for Temporary {
    fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); }
}

fn git(cwd: &Path, args: &[&str]) -> String {
    let out = Command::new("git").current_dir(cwd).args(args).env("GIT_TERMINAL_PROMPT", "0").output().unwrap();
    assert!(out.status.success(), "git {}: {}", args.join(" "), String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn repository(t: &Temporary) {
    let repo = t.path("repo");
    git(&t.path("remote.git"), &["init", "--bare", "-q"]);
    git(&repo, &["init", "-q", "-b", "main"]);
    git(&repo, &["config", "user.name", "Test"]);
    git(&repo, &["config", "user.email", "test@example.invalid"]);
    std::fs::write(repo.join("a.txt"), "base\n").unwrap();
    git(&repo, &["add", "a.txt"]);
    git(&repo, &["commit", "-qm", "base"]);
    git(&repo, &["checkout", "-qb", "greeting"]);
    std::fs::write(repo.join("b.txt"), "hello\n").unwrap();
    std::fs::write(repo.join("c.txt"), "world\n").unwrap();
    git(&repo, &["add", "b.txt", "c.txt"]);
    git(&repo, &["commit", "-qm", "Add the greeting"]);
    git(&repo, &["remote", "add", "origin", t.path("remote.git").to_str().unwrap()]);
}

fn gh(t: &Temporary) {
    let script = r#"#!/usr/bin/env node
const fs = require("node:fs");
const a = process.argv.slice(2), root = process.cwd();
const record = JSON.parse(fs.readFileSync(root + "/gh-pr.json", "utf8"));
const log = (args) => { const old = JSON.parse(fs.readFileSync(root + "/gh-calls.json", "utf8")); old.push(args); fs.writeFileSync(root + "/gh-calls.json", JSON.stringify(old)); };
log(a);
if (a[0] === "pr" && a[1] === "view") {
  const fields = a[a.indexOf("--json")+1].split(",");
  const all = {title:record.title,url:record.url,headRefOid:record.head};
  console.log(JSON.stringify(Object.fromEntries(fields.map((field) => [field, all[field]])))); process.exit(0);
}
if (a[0] === "pr" && a[1] === "diff") { process.stdout.write(record.diff); process.exit(0); }
process.exit(2);
"#;
    let gh = t.path("bin/gh");
    std::fs::write(&gh, script).unwrap();
    std::fs::set_permissions(&gh, std::fs::Permissions::from_mode(0o755)).unwrap();
    let repo = t.path("repo");
    let diff = ["tsconfig.json", "dist/core.js", "tests/core.spec.ts", "package-lock.json", "src/core.ts"].iter().map(|path| format!("diff --git a/{path} b/{path}\n--- a/{path}\n+++ b/{path}\n@@ -0,0 +1 @@\n+{path}\n")).collect::<Vec<_>>().join("\n");
    std::fs::write(repo.join("gh-pr.json"), json!({
        "title":"Ordered auth work", "url":"https://github.com/acme/repo/pull/42", "head":"a01cdef",
        "diff": diff,
    }).to_string()).unwrap();
    std::fs::write(repo.join("gh-calls.json"), "[]").unwrap();
}

fn update(t: &Temporary, change: impl FnOnce(&mut Value)) {
    let file = t.path("repo/gh-pr.json");
    let mut value: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    change(&mut value);
    std::fs::write(file, value.to_string()).unwrap();
}

fn app_options(config: ServerConfig, workspaces: Workspaces, gh: PathBuf) -> AppOptions {
    let chats = Arc::new(Chats::new());
    chats.set_self();
    let adapter: Arc<dyn Adapter> = Arc::new(FakeAdapter::new(None, None));
    let codex: Arc<dyn Adapter> = Arc::new(awui_harness::codex::CodexAdapter::new());
    let hermes: Arc<dyn Adapter> = Arc::new(awui_harness::hermes::HermesAdapter::with_command("node", vec![concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/fake-hermes.mjs").into()]));
    let fake_status = adapter.status();
    let codex_status = codex.status();
    let runner = || awui_core::github::Runner::new(gh.clone(), PathBuf::from("git"));
    AppOptions {
        config: config.clone(), web: WebAssets::default(), secret: vec![7; 32], password: None, user_config: None, env: Env::default(), version: "test".into(),
        terminals: Arc::new(Terminals::new()), workspaces: Arc::new(workspaces), chats, harnesses: vec![fake_status, codex_status, hermes.status()], adapters: vec![adapter, codex, hermes], github: runner(),
        orchestration: None,
        trees: Arc::new(awui_core::worktrees::ManagedWorktrees::new(runner())), stacks: Arc::new(awui_core::stacks::PrStacks::open(runner(), &config.state_dir.join("pr-stacks.json"))), log: Arc::new(|_| {}),
        normalizer_transport: Arc::new(awui_http::normalizer::UreqTransport),
    }
}

async fn app(t: &Temporary) -> (Router, awui_http::app::AppState) {
    let (workspaces, warnings) = Workspaces::create(&[t.path("repo")], t.path("home")).await;
    assert!(warnings.is_empty(), "{warnings:?}");
    let config = load_config(&Env::from_pairs(&[
        ("HOST", "127.0.0.1"), ("HOME", t.path("home").to_str().unwrap()), ("AWUI_CONFIG_DIR", ""),
        ("AWUI_STATE_DIR", t.path("state").to_str().unwrap()), ("WORKSPACE_ROOTS", t.path("repo").to_str().unwrap()),
        ("AWUI_FAKE_DELAY_MS", "0"),
    ]), None).unwrap();
    let state_dir = config.state_dir.clone();
    build_app(app_options(config, workspaces, t.path("bin/gh")), InviteStore::open(Some(invites_file_of(&state_dir))), Board::open(None), SavedPrompts::open(None))
}

struct Server { base: String, handle: tokio::task::JoinHandle<()> }
impl Drop for Server { fn drop(&mut self) { self.handle.abort(); } }
async fn serve(router: Router) -> Server {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let handle = tokio::spawn(async move { let _ = axum::serve(listener, router.into_make_service_with_connect_info::<std::net::SocketAddr>()).await; });
    for _ in 0..100 {
        if request(&base, "GET", "/api/health", None).0.starts_with("HTTP/1.1 200") {
            return Server { base, handle };
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("server did not start");
}

fn request(base: &str, method: &str, route: &str, body: Option<Value>) -> (String, Value) {
    let mut tcp = TcpStream::connect(base.trim_start_matches("http://")).unwrap();
    tcp.set_read_timeout(Some(Duration::from_secs(15))).unwrap();
    let payload = body.map_or(String::new(), |body| body.to_string());
    write!(tcp, "{method} {route} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{payload}", payload.len()).unwrap();
    let mut text = String::new();
    tcp.read_to_string(&mut text).unwrap();
    let status = text.lines().next().unwrap_or("").to_string();
    let body = text.split("\r\n\r\n").last().unwrap_or("");
    (status, serde_json::from_str(body).unwrap_or(json!({"transport":text})))
}
async fn http(base: &str, method: &str, route: String, body: Option<Value>) -> (String, Value) {
    let base = base.to_string(); let method = method.to_string(); tokio::task::spawn_blocking(move || request(&base, &method, &route, body)).await.unwrap()
}
async fn workspace(server: &Server, t: &Temporary) -> WorkspaceInfo {
    let (status, body) = http(&server.base, "POST", "/api/workspaces/open".to_string(), Some(json!({"path":t.path("repo")}))).await;
    assert!(status.starts_with("HTTP/1.1 200"), "{body}");
    serde_json::from_value(body).unwrap()
}
async fn chat(server: &Server, ws: &WorkspaceInfo) -> Value {
    let (status, body) = http(&server.base, "POST", "/api/chats".to_string(), Some(json!({"harnessId":"fake","workspaceId":ws.id}))).await;
    assert!(status.starts_with("HTTP/1.1 201"), "{body}");
    body
}
async fn message(server: &Server, chat: &Value, text: &str) {
    let id = chat["chatId"].as_str().unwrap();
    let response = http(&server.base, "POST", format!("/api/chats/{id}/messages"), Some(json!({"text":text}))).await;
    assert!(response.0.starts_with("HTTP/1.1 202"), "{response:?}");
}
fn calls(t: &Temporary) -> Vec<Value> { serde_json::from_str(&std::fs::read_to_string(t.path("repo/gh-calls.json")).unwrap()).unwrap() }

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn tour_orders_real_diffs_and_rebuilds_only_after_a_head_change_is_shown() {
    let t = Temporary::new(); repository(&t); gh(&t);
    let (router, _) = app(&t).await; let server = serve(router).await; let ws = workspace(&server, &t).await;
    let route = format!("/api/workspaces/{}/pr-tour", ws.id);
    let (status, first) = http(&server.base, "GET", format!("{route}?pr=42&regenerate=false"), None).await;
    assert!(status.starts_with("HTTP/1.1 200"), "{first}");
    assert_eq!(first["stale"], false);
    let paths: Vec<&str> = first["tour"]["files"].as_array().unwrap().iter().map(|file| file["path"].as_str().unwrap()).collect();
    assert_eq!(paths, ["src/core.ts", "tests/core.spec.ts", "dist/core.js", "package-lock.json", "tsconfig.json"]);
    assert_eq!(first["tour"]["files"][0]["bucket"], "source");
    assert_eq!(first["tour"]["files"][0]["diff"]["added"], 1);
    assert_eq!(first["tour"]["head"].as_str().unwrap().len(), 16);
    update(&t, |pr| { pr["head"] = json!("b36ffda"); pr["diff"] = json!(pr["diff"].as_str().unwrap().replace("src/core.ts", "src/current.ts")); });
    let second = http(&server.base, "GET", format!("{route}?pr=42"), None).await.1;
    assert_eq!(second["stale"], true);
    assert_eq!(second["tour"]["files"][0]["path"], "src/core.ts");
    let rebuilt = http(&server.base, "GET", format!("{route}?pr=42&regenerate=true"), None).await.1;
    assert_eq!(rebuilt["stale"], false);
    assert_eq!(rebuilt["tour"]["files"][0]["path"], "src/current.ts");
    assert!(http(&server.base, "GET", format!("{route}?pr=other"), None).await.0.starts_with("HTTP/1.1 400"));
    assert!(http(&server.base, "GET", route, None).await.0.starts_with("HTTP/1.1 400"));
    assert_eq!(calls(&t).iter().filter(|args| args[1] == "diff").count(), 2);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_harness_without_read_only_opening_gets_the_reference_refusal() {
    let t = Temporary::new(); repository(&t); gh(&t);
    let (router, _) = app(&t).await; let server = serve(router).await; let ws = workspace(&server, &t).await;
    let (status, chat) = http(&server.base, "POST", "/api/chats".to_string(), Some(json!({"harnessId":"hermes","workspaceId":ws.id}))).await;
    assert!(status.starts_with("HTTP/1.1 201"), "{chat}");
    let id = chat["chatId"].as_str().unwrap();
    let (status, refusal) = http(&server.base, "POST", format!("/api/chats/{id}/pr-draft"), Some(json!({"base":"main"}))).await;
    assert!(status.starts_with("HTTP/1.1 409"), "{refusal}");
    assert_eq!(refusal, json!({"error":"Hermes cannot write a pull request read-only","code":"writer_unavailable"}));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_draft_uses_branch_changes_and_a_hidden_writer_not_the_source_session() {
    let t = Temporary::new(); repository(&t); gh(&t);
    let (router, state) = app(&t).await; let server = serve(router).await; let ws = workspace(&server, &t).await; let chat = chat(&server, &ws).await;
    message(&server, &chat, "add the greeting").await;
    let id = chat["chatId"].as_str().unwrap();
    for _ in 0..100 {
        if state.chats().get(id).unwrap().status() == Status::Idle { break; }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let before = state.chats().get(id).unwrap().items().len();
    let (status, draft) = http(&server.base, "POST", format!("/api/chats/{id}/pr-draft"), Some(json!({"base":"main"}))).await;
    assert!(status.starts_with("HTTP/1.1 200"), "{draft}");
    assert_eq!(draft["title"], "Describe the work on greeting");
    assert_eq!(draft["base"], "main");
    assert_eq!(draft["diffCut"], false);
    assert_eq!(draft["writer"], json!({"harness":"fake","harnessName":"Fake","model":"fake/echo"}));
    assert_eq!(draft["body"].as_str().unwrap().contains("read 2 changed files"), true, "{draft}");
    assert_eq!(state.chats().get(id).unwrap().items().len(), before);
    assert!(state.chats().list().iter().all(|chat| !chat.title().starts_with("Pull request draft")));
    let listed = http(&server.base, "GET", "/api/sessions".to_string(), None).await.1;
    let sessions = listed["sessions"].as_array().unwrap();
    let leaked = sessions.iter().any(|session| session["title"].as_str().is_some_and(|title| title.starts_with("Pull request description") || title.starts_with("You are writing a pull request description")));
    assert!(!leaked, "{sessions:?}");
    assert!(sessions.iter().any(|session| session["id"].as_str() == chat["sessionId"].as_str()));
    let invalid = http(&server.base, "POST", format!("/api/chats/{id}/pr-draft"), Some(json!({"base":"main; rm"}))).await;
    assert_eq!(invalid.1["code"], "invalid_request");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_client_that_stops_waiting_takes_the_hidden_writer_with_it() {
    let t = Temporary::new(); repository(&t); gh(&t);
    let (router, state) = app(&t).await; let server = serve(router).await; let ws = workspace(&server, &t).await; let chat = chat(&server, &ws).await;
    message(&server, &chat, "prslow please").await;
    let id = chat["chatId"].as_str().unwrap().to_string();
    for _ in 0..100 {
        if state.chats().get(&id).unwrap().status() == Status::Idle { break; }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let count = state.chats().list().len();
    // A draft whose answer is never read: the connection closes while the writer still runs.
    let mut tcp = TcpStream::connect(server.base.trim_start_matches("http://")).unwrap();
    let payload = json!({"base":"main"}).to_string();
    write!(tcp, "POST /api/chats/{id}/pr-draft HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{payload}", payload.len()).unwrap();
    let mut started = false;
    for _ in 0..300 {
        if state.chats().list().len() > count { started = true; break; }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(started, "the writer never started");
    drop(tcp);
    let mut gone = false;
    for _ in 0..300 {
        if state.chats().list().len() == count { gone = true; break; }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(gone, "the hidden writer outlived its request");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn writer_failures_and_off_shape_answers_keep_the_reference_errors() {
    for (prompt, error) in [("prfail please", "failed to write it"), ("prshape please", "did not answer with a title")] {
        let t = Temporary::new(); repository(&t); gh(&t);
        let (router, state) = app(&t).await; let server = serve(router).await; let ws = workspace(&server, &t).await; let chat = chat(&server, &ws).await;
        message(&server, &chat, prompt).await;
        let id = chat["chatId"].as_str().unwrap();
        for _ in 0..100 {
            if state.chats().get(id).unwrap().status() == Status::Idle { break; }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let (status, body) = http(&server.base, "POST", format!("/api/chats/{id}/pr-draft"), Some(json!({"base":"main"}))).await;
        assert!(status.starts_with("HTTP/1.1 502"), "{body}");
        assert!(body["error"].as_str().unwrap().contains(error), "{body}");
        let unknown = http(&server.base, "POST", format!("/api/chats/{id}/pr-draft"), Some(json!({"base":"nope"}))).await;
        assert_eq!(unknown.1["error"].as_str().unwrap().contains(error), true, "{unknown:?}");
    }
}
