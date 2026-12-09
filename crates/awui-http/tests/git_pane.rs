#![cfg(unix)]
//! Git status and mutations through the real router and an isolated repository.
//! The scripted harness is registered without starting a model or touching developer git state.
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
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

struct Temporary { root: PathBuf }
impl Temporary {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("awui-t4-git-{}", std::process::id()));
        for dir in ["repo", "bin", "home", "config/awui", "state"] { std::fs::create_dir_all(root.join(dir)).unwrap(); }
        std::fs::set_permissions(root.join("state"), std::fs::Permissions::from_mode(0o700)).unwrap();
        Self { root }
    }
    fn at(&self, name: &str) -> PathBuf { self.root.join(name) }
    fn git(&self, args: &[&str]) -> String {
        let output = Command::new("git").current_dir(self.at("repo")).args(args).env("GIT_TERMINAL_PROMPT", "0").output().unwrap();
        assert!(output.status.success(), "git {}: {}", args.join(" "), String::from_utf8_lossy(&output.stderr));
        String::from_utf8_lossy(&output.stdout).trim().to_string()
    }
}
impl Drop for Temporary { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.root); } }
struct Server { base: String, handle: tokio::task::JoinHandle<()> }
impl Drop for Server { fn drop(&mut self) { self.handle.abort(); } }
async fn server(t: &Temporary) -> (Server, WorkspaceInfo) {
    let (workspaces, warnings) = Workspaces::create(&[t.at("repo")], t.at("home")).await;
    assert!(warnings.is_empty(), "{warnings:?}");
    let config = load_config(&Env::from_pairs(&[("HOME", t.at("home").to_str().unwrap()), ("AWUI_CONFIG_DIR", ""), ("AWUI_STATE_DIR", t.at("state").to_str().unwrap()), ("WORKSPACE_ROOTS", t.at("repo").to_str().unwrap()), ("AWUI_FAKE_DELAY_MS", "0")]), None).unwrap();
    let state_dir = config.state_dir.clone();
    let chats = Arc::new(Chats::new()); chats.set_self();
    let adapter: Arc<dyn Adapter> = Arc::new(FakeAdapter::new(None, None));
    let runner = || awui_core::github::Runner::new(t.at("bin/gh"), PathBuf::from("git"));
    let (router, state) = build_app(AppOptions {
        config: config.clone(), web: WebAssets::default(), secret: vec![7; 32], password: None, user_config: None, env: Env::default(), version: "test".into(), terminals: Arc::new(Terminals::new()), workspaces: Arc::new(workspaces), chats,
        harnesses: vec![adapter.status()], adapters: vec![adapter], orchestration: None, github: runner(), trees: Arc::new(awui_core::worktrees::ManagedWorktrees::new(runner())), stacks: Arc::new(awui_core::stacks::PrStacks::open(runner(), &config.state_dir.join("pr-stacks.json"))), log: Arc::new(|_| {}), normalizer_transport: Arc::new(awui_http::normalizer::UreqTransport),
    }, InviteStore::open(Some(invites_file_of(&state_dir))), Board::open(None), awui_core::saved_prompts::SavedPrompts::open(None));
    let workspace = state.workspaces().open(t.at("repo").to_str().unwrap()).await.unwrap();
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let handle = tokio::spawn(async move { let _ = axum::serve(listener, router.into_make_service_with_connect_info::<std::net::SocketAddr>()).await; });
    let start = Instant::now();
    while !request(&base, "GET", "/api/health", None).0.contains("200") { assert!(start.elapsed() < Duration::from_secs(10)); tokio::time::sleep(Duration::from_millis(10)).await; }
    (Server { base, handle }, workspace)
}
fn request(base: &str, method: &str, route: &str, body: Option<Value>) -> (String, Value) {
    let mut socket = TcpStream::connect(base.trim_start_matches("http://")).unwrap();
    socket.set_read_timeout(Some(Duration::from_secs(15))).unwrap();
    let bytes = body.map_or(String::new(), |body| body.to_string());
    write!(socket, "{method} {route} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{bytes}", bytes.len()).unwrap();
    let mut text = String::new(); socket.read_to_string(&mut text).unwrap();
    (text.lines().next().unwrap_or("").to_string(), text.split("\r\n\r\n").last().map_or(Value::Null, |text| serde_json::from_str(text).unwrap_or(json!({"transport":text}))))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn status_diff_stage_unstage_commit_and_changed_file_confinement() {
    let t = Temporary::new();
    t.git(&["init", "-q", "-b", "main"]); t.git(&["config", "user.name", "Test"]); t.git(&["config", "user.email", "test@example.invalid"]);
    std::fs::write(t.at("repo/example.txt"), "const total = qty;\n").unwrap();
    t.git(&["add", "example.txt"]); t.git(&["commit", "-qm", "initial"]);
    let (server, workspace) = server(&t).await;
    let (_, created) = request(&server.base, "POST", "/api/chats", Some(json!({"harnessId":"fake","workspaceId":workspace.id})));
    let chat = created["chatId"].as_str().unwrap();
    std::fs::write(t.at("repo/example.txt"), "const total = quantity;\n").unwrap();
    std::fs::write(t.at("repo/new.txt"), "new\n").unwrap();
    let (_, status) = request(&server.base, "GET", &format!("/api/chats/{chat}/git"), None);
    assert_eq!(status["status"]["branch"], "main");
    assert_eq!(status["status"]["counts"]["untracked"], 1);
    request(&server.base, "POST", &format!("/api/chats/{chat}/git/stage"), Some(json!({"paths":["example.txt","new.txt"]})));
    let (_, diff) = request(&server.base, "GET", &format!("/api/chats/{chat}/git/diff?path=example.txt&side=staged"), None);
    assert!(diff["diff"]["lines"].as_array().is_some_and(|lines| lines.iter().any(|line| line["text"] == "const total = quantity;")), "{diff}");
    let (untracked_status, untracked) = request(&server.base, "GET", &format!("/api/chats/{chat}/git/diff?path=example.txt&side=untracked"), None);
    assert!(untracked_status.contains("404"), "{untracked_status} {untracked}");
    request(&server.base, "POST", &format!("/api/chats/{chat}/git/unstage"), Some(json!({"paths":["new.txt"]})));
    let (_, committed) = request(&server.base, "POST", &format!("/api/chats/{chat}/git/commit"), Some(json!({"message":"Review the port"})));
    assert!(committed["status"]["lastCommit"]["subject"].as_str().unwrap().contains("Review"), "{committed}");
    assert_eq!(t.git(&["show", "--format=%s", "-s", "HEAD"]), "Review the port");
    assert!(t.at("repo/new.txt").exists());
    let (status, _) = request(&server.base, "GET", &format!("/api/chats/{chat}/git/diff?path=..%2Forigin%2Fsecret"), None);
    assert!(status.contains("400"), "{status}");
}
