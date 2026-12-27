//! `POST /api/harnesses/:id/check` asks the adapter again instead of echoing the startup row: Settings'
//! Check again must show a verdict the server just reached. A fake adapter answers the fresh probe; the
//! cached rows passed at startup are deliberately stale here so the difference is observable.
use std::path::PathBuf;
use std::sync::Arc;

use awui_core::config::{Env, load_config};
use awui_core::saved_prompts::SavedPrompts;
use awui_core::workspaces::Workspaces;
use awui_harness::chats::Chats;
use awui_harness::fake::FakeAdapter;
use awui_harness::types::Adapter;
use awui_http::app::{AppOptions, AppState, build_app};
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
        let root = std::env::temp_dir().join(format!("awui-harness-check-{}", rand::random::<u64>()));
        for dir in ["config", "state", "project", "home"] { std::fs::create_dir_all(root.join(dir)).unwrap(); }
        Self(root)
    }
}
impl Drop for Temporary { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); } }

async fn fixture(temporary: &Temporary) -> (Router, AppState) {
    std::fs::write(temporary.0.join("config/config.yml"), "").unwrap();
    let env = Env::from_pairs(&[
        ("HOME", temporary.0.join("home").to_str().unwrap()),
        ("AWUI_CONFIG_DIR", temporary.0.join("config").to_str().unwrap()),
        ("AWUI_STATE_DIR", temporary.0.join("state").to_str().unwrap()),
        ("WORKSPACE_ROOTS", temporary.0.join("project").to_str().unwrap()),
        ("AWUI_HERDR", "0"),
    ]);
    let config = load_config(&env, None).unwrap();
    let (workspaces, _) = Workspaces::create(&[temporary.0.join("project")], temporary.0.join("home")).await;
    let chats = Arc::new(Chats::new());
    chats.set_self();
    let adapters: Vec<Arc<dyn Adapter>> = vec![Arc::new(FakeAdapter::new(None, None))];
    // The startup list is stale on purpose: the check route must not return these values.
    let mut stale = adapters[0].status();
    stale.display_name = "Fake Renamed".into();
    stale.accent = "orange".into();
    stale.version = Some("0.0.1-cached".into());
    let runner = || awui_core::github::Runner::new("gh", "git");
    build_app(
        AppOptions {
            config: config.clone(), web: Default::default(), secret: vec![1; 32], password: None, user_config: None, env,
            version: "test".into(), terminals: Arc::new(Terminals::new()), workspaces: Arc::new(workspaces), chats,
            harnesses: vec![stale], adapters,
            github: runner(), orchestration: None, trees: Arc::new(awui_core::worktrees::ManagedWorktrees::new(runner())),
            stacks: Arc::new(awui_core::stacks::PrStacks::open(runner(), &config.state_dir.join("pr-stacks.json"))),
            normalizer_transport: Arc::new(awui_http::normalizer::UreqTransport), log: Arc::new(|_| {}),
        },
        InviteStore::open(None), Board::open(None), SavedPrompts::open(None),
    )
}

fn local(request: Request<axum::body::Body>) -> Request<axum::body::Body> {
    let mut request = request;
    request.extensions_mut().insert(axum::extract::ConnectInfo::<std::net::SocketAddr>("127.0.0.1:4567".parse().unwrap()));
    request
}

async fn call(app: &Router, method: &str, path: &str, body: Value) -> (StatusCode, Value) {
    let request = Request::builder()
        .method(method)
        .uri(path)
        .header("host", "127.0.0.1")
        .header("content-length", body.to_string().len())
        .header("content-type", "application/json")
        .body(axum::body::Body::from(body.to_string()))
        .unwrap();
    let response = app.clone().oneshot(local(request)).await.unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (status, serde_json::from_slice(&bytes).unwrap_or_else(|_| json!({"raw": String::from_utf8_lossy(&bytes)})))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn check_again_returns_the_adapters_fresh_probe_not_the_cached_row() {
    let temporary = Temporary::new();
    let (app, _state) = fixture(&temporary).await;
    let (status, checked) = call(&app, "POST", "/api/harnesses/fake/check", json!({})).await;
    assert_eq!(status, StatusCode::OK, "{checked}");
    assert_eq!(checked["id"], "fake");
    assert_eq!(checked["version"], "fake-1", "the adapter's own probe, not the startup row's 0.0.1-cached: {checked}");
    assert_eq!(checked["displayName"], "Fake Renamed", "the ordered row's display name and accent ride along");
    assert_eq!(checked["accent"], "orange");
    assert_eq!(checked["available"], true);
    let (_, kept) = call(&app, "GET", "/api/harnesses/fake/status", json!({})).await;
    assert_eq!(kept["version"], "fake-1", "the fresh answer replaces the kept row: {kept}");
    let (missing, error) = call(&app, "POST", "/api/harnesses/nope/check", json!({})).await;
    assert_eq!(missing, StatusCode::NOT_FOUND, "{error}");
    assert_eq!(error["code"], "unknown_harness");
}

/// A harness that was down when awui started, and is back: starting a chat asks it again instead of repeating the
/// startup refusal until awui itself restarts.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_harness_that_came_back_starts_a_chat_without_a_restart() {
    let temporary = Temporary::new();
    let (app, state) = fixture(&temporary).await;
    let mut down = state.harnesses();
    down[0].available = false;
    down[0].reason = Some("its gateway was not answering".into());
    state.set_harnesses(down);
    let (_, workspace) = call(&app, "POST", "/api/workspaces/open", json!({ "path": temporary.0.join("project") })).await;
    let (status, made) = call(&app, "POST", "/api/chats", json!({ "harnessId": "fake", "workspaceId": workspace["id"] })).await;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    let (_, kept) = call(&app, "GET", "/api/harnesses/fake/status", json!({})).await;
    assert_eq!(kept["available"], true, "every later page sees it back: {kept}");
    assert_eq!(kept["reason"], Value::Null, "{kept}");
}
