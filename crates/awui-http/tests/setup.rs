//! The first-run routes: the pending mark a page boots with, and an agent's sign-in run through its own CLI, here a
//! script that says what Codex says and waits for the person the way it does.
#![cfg(unix)]
use std::os::unix::fs::PermissionsExt as _;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use awui_core::config::{Env, load_config};
use awui_core::saved_prompts::SavedPrompts;
use awui_core::setup::{self, SetupStatus};
use awui_core::workspaces::Workspaces;
use awui_harness::chats::Chats;
use awui_harness::fake::FakeAdapter;
use awui_harness::types::Adapter;
use awui_http::app::{AppOptions, build_app};
use awui_http::boards::Board;
use awui_http::invites::InviteStore;
use awui_http::terminal::Terminals;
use axum::Router;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt as _;
use serde_json::{Value, json};
use tower::ServiceExt;

struct Temporary(PathBuf);
impl Temporary {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("awui-setup-routes-{}", rand::random::<u64>()));
        for dir in ["config", "state", "project", "home"] { std::fs::create_dir_all(root.join(dir)).unwrap(); }
        Self(root)
    }
}
impl Drop for Temporary { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); } }

/// `login` ends once `finish` exists; `login status` answers by whether `account` does.
const CODEX: &str = r#"#!/bin/sh
cd "$(dirname "$0")" || exit 9
if [ "$2" = status ]; then
  if [ -e account ]; then echo "Logged in using ChatGPT"; exit 0; fi
  echo "Not logged in" >&2; exit 1
fi
echo "Starting local login server on http://localhost:1455."
echo "https://auth.example.com/authorize?state=abc" >&2
while [ ! -e finish ]; do sleep 0.05; done
[ -e refuse ] || touch account
"#;

async fn fixture(temporary: &Temporary) -> Router {
    let program = temporary.0.join("codex");
    std::fs::write(&program, CODEX).unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    let env = Env::from_pairs(&[
        ("HOME", temporary.0.join("home").to_str().unwrap()),
        ("AWUI_CONFIG_DIR", temporary.0.join("config").to_str().unwrap()),
        ("AWUI_STATE_DIR", temporary.0.join("state").to_str().unwrap()),
        ("WORKSPACE_ROOTS", temporary.0.join("project").to_str().unwrap()),
        ("CODEX_BIN", program.to_str().unwrap()),
        ("AWUI_HERDR", "0"),
    ]);
    let config = load_config(&env, None).unwrap();
    let (workspaces, _) = Workspaces::create(&[temporary.0.join("project")], temporary.0.join("home")).await;
    let chats = Arc::new(Chats::new());
    chats.set_self();
    let adapters: Vec<Arc<dyn Adapter>> = vec![Arc::new(FakeAdapter::new(Some("codex"), None)), Arc::new(FakeAdapter::new(Some("claude"), None))];
    let codex = adapters[0].status();
    let mut missing = adapters[1].status();
    missing.available = false;
    let runner = || awui_core::github::Runner::new("gh", "git");
    build_app(
        AppOptions {
            config: config.clone(), web: Default::default(), secret: vec![1; 32], password: None, user_config: None, env,
            version: "test".into(), terminals: Arc::new(Terminals::new()), workspaces: Arc::new(workspaces), chats,
            harnesses: vec![codex, missing], adapters,
            github: runner(), orchestration: None, trees: Arc::new(awui_core::worktrees::ManagedWorktrees::new(runner())),
            stacks: Arc::new(awui_core::stacks::PrStacks::open(runner(), &config.state_dir.join("pr-stacks.json"))),
            normalizer_transport: Arc::new(awui_http::normalizer::UreqTransport), log: Arc::new(|_| {}),
        },
        InviteStore::open(None), Board::open(None), SavedPrompts::open(None),
    ).0
}

async fn call_as(app: &Router, host: &str, method: &str, path: &str, body: Value) -> (StatusCode, Value) {
    let mut request = Request::builder().method(method).uri(path).header("host", host).header("content-length", body.to_string().len())
        .header("content-type", "application/json").body(axum::body::Body::from(body.to_string())).unwrap();
    request.extensions_mut().insert(axum::extract::ConnectInfo::<std::net::SocketAddr>("127.0.0.1:4567".parse().unwrap()));
    let response = app.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

async fn call(app: &Router, method: &str, path: &str, body: Value) -> (StatusCode, Value) { call_as(app, "127.0.0.1", method, path, body).await }

/// Poll as the page does until the agent's row says what is expected.
async fn until(app: &Router, expected: impl Fn(&Value) -> bool) -> Value {
    let started = Instant::now();
    loop {
        let codex = call(app, "GET", "/api/setup", Value::Null).await.1["agents"]["codex"].clone();
        if expected(&codex) { return codex; }
        assert!(started.elapsed() < Duration::from_secs(20), "still {codex}");
        tokio::time::sleep(Duration::from_millis(30)).await;
    }
}

#[tokio::test]
async fn a_page_hears_of_setup_only_while_it_is_still_to_be_done() {
    let temporary = Temporary::new();
    let app = fixture(&temporary).await;
    assert!(call(&app, "GET", "/api/bootstrap", Value::Null).await.1.get("setup").is_none());
    setup::save(&temporary.0.join("state"), SetupStatus::Pending).unwrap();
    assert_eq!(call(&app, "GET", "/api/bootstrap", Value::Null).await.1["setup"], "pending");
    assert_eq!(call(&app, "POST", "/api/setup", json!({ "status": "later" })).await.0, StatusCode::BAD_REQUEST);
    let (status, said) = call(&app, "POST", "/api/setup", json!({ "status": "skipped" })).await;
    assert_eq!((status, &said["pending"]), (StatusCode::OK, &json!(false)));
    assert!(call(&app, "GET", "/api/bootstrap", Value::Null).await.1.get("setup").is_none());
    assert_ne!(call_as(&app, "awui.example.com", "GET", "/api/setup", Value::Null).await.0, StatusCode::OK, "another machine cannot open a browser here");
}

#[tokio::test]
async fn an_agent_signs_in_through_its_own_login() {
    let temporary = Temporary::new();
    let app = fixture(&temporary).await;
    let first = call(&app, "GET", "/api/setup", Value::Null).await.1;
    assert!(first["agents"]["codex"].get("signIn").is_none(), "nothing is claimed before the agent was asked");
    assert_eq!(first["agents"]["codex"]["installed"], true);
    assert!(first["agents"]["claude"]["installPage"].as_str().unwrap().starts_with("https://"));
    let asked = call(&app, "GET", "/api/setup?fresh=1", Value::Null).await.1;
    assert_eq!(asked["agents"]["codex"]["signIn"], "out");
    assert!(asked["agents"]["claude"].get("signIn").is_none(), "an agent that is not installed cannot be signed in to");
    assert_eq!(call(&app, "POST", "/api/setup/agents/claude/sign-in", Value::Null).await.0, StatusCode::NOT_FOUND);

    assert_eq!(call(&app, "POST", "/api/setup/agents/codex/sign-in", Value::Null).await.0, StatusCode::ACCEPTED);
    let waiting = until(&app, |codex| codex.get("signInPage").is_some()).await;
    assert_eq!((&waiting["signIn"], &waiting["signInPage"]), (&json!("waiting"), &json!("https://auth.example.com/authorize?state=abc")));
    std::fs::write(temporary.0.join("finish"), "").unwrap();
    until(&app, |codex| codex["signIn"] == "in").await;
}

#[tokio::test]
async fn a_login_that_fails_or_is_stopped_can_be_tried_again() {
    let temporary = Temporary::new();
    let app = fixture(&temporary).await;
    call(&app, "POST", "/api/setup/agents/codex/sign-in", Value::Null).await;
    let stopped = call(&app, "DELETE", "/api/setup/agents/codex/sign-in", Value::Null).await.1;
    assert_ne!(stopped["agents"]["codex"]["signIn"], "waiting");
    std::fs::write(temporary.0.join("refuse"), "").unwrap();
    std::fs::write(temporary.0.join("finish"), "").unwrap();
    call(&app, "POST", "/api/setup/agents/codex/sign-in", Value::Null).await;
    let failed = until(&app, |codex| codex["signIn"] == "out").await;
    assert_eq!(failed["signInFailed"], true);
}
