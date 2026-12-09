#![cfg(unix)]
//! GitHub status, checks and explicit push/PR creation through the real router.
//! `gh` is an isolated script: no developer credentials, remote or process is contacted.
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
        let root = std::env::temp_dir().join(format!("awui-t4-github-{}", std::process::id()));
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
    let config = load_config(&Env::from_pairs(&[("HOME", t.at("home").to_str().unwrap()), ("AWUI_CONFIG_DIR", ""), ("AWUI_GH_BIN", t.at("bin/gh").to_str().unwrap()), ("AWUI_STATE_DIR", t.at("state").to_str().unwrap()), ("WORKSPACE_ROOTS", t.at("repo").to_str().unwrap()), ("AWUI_FAKE_DELAY_MS", "0")]), None).unwrap();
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
async fn github_reads_push_create_pr_and_checks_through_confirmed_routes() {
    let t = Temporary::new();
    t.git(&["init", "-q", "-b", "main"]); t.git(&["config", "user.name", "Test"]); t.git(&["config", "user.email", "test@example.invalid"]);
    std::fs::write(t.at("repo/example.txt"), "const total = qty;\n").unwrap();
    t.git(&["add", "example.txt"]); t.git(&["commit", "-qm", "initial"]);
    t.git(&["init", "--bare", "-q", "../remote.git"]); t.git(&["remote", "add", "origin", "../remote.git"]);
    std::fs::write(t.at("bin/gh"), r#"#!/bin/sh
printf '%s\n' "$*" >> /dev/null
printf '%s\n' "$*" >> "$0.calls"
case "$1 $2" in
  'auth status') exit 0 ;;
  'pr create') printf 'https://github.com/example/repo/pull/42\n' ;;
  'pr view') printf '%s\n' '{"url":"https://github.com/example/repo/pull/42","title":"Please test the work panes","state":"OPEN","isDraft":false}' ;;
  'pr checks') printf '%s\n' '[{"name":"unit","bucket":"pass","link":null},{"name":"lint","state":"FAILURE","link":null}]' ;;
  push\ *) printf 'branch pushed\n' ;;
  *) printf 'unexpected gh: %s\n' "$*" >&2; exit 2 ;;
esac
"#).unwrap();
    std::fs::set_permissions(t.at("bin/gh"), std::fs::Permissions::from_mode(0o755)).unwrap();
    let (server, workspace) = server(&t).await;
    let root = format!("/api/workspaces/{}", workspace.id);
    let (_, status) = request(&server.base, "GET", &format!("{root}/github"), None);
    assert_eq!(status["available"], true, "{status}");
    assert_eq!(status["branch"], "main");
    let before = std::fs::read_to_string(t.at("bin/gh.calls")).unwrap();
    assert!(!before.contains("push"), "reading GitHub never pushes: {before}");
    let (_, pr) = request(&server.base, "GET", &format!("{root}/github/pr"), None);
    assert_eq!(pr["pr"]["title"], "Please test the work panes", "{pr}");
    let (_, checks) = request(&server.base, "GET", &format!("{root}/github/checks"), None);
    let checks: Vec<awui_api::GithubCheck> = serde_json::from_value(checks["checks"].clone()).unwrap();
    assert_eq!(awui_view::github_words::check_words(&checks), "1/2 checks passing · failing: lint");
    let (push_status, _) = request(&server.base, "POST", &format!("{root}/github/push"), Some(json!({})));
    assert!(push_status.contains("200"), "{push_status}");
    let (_, created) = request(&server.base, "POST", &format!("{root}/github/pr"), Some(json!({"title":"A terminal PR","base":"main","body":"Body"})));
    assert_eq!(created["url"], "https://github.com/example/repo/pull/42", "{created}");
    let after = std::fs::read_to_string(t.at("bin/gh.calls")).unwrap();
    assert!(std::process::Command::new("git").args(["--git-dir", t.at("remote.git").to_str().unwrap(), "show-ref", "refs/heads/main"]).output().unwrap().status.success(), "the explicit push populated this test's bare upstream");
    assert!(after.contains("pr create"), "create executed only after its explicit form: {after}");
}
