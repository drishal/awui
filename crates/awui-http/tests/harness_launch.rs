#![cfg(unix)]
//! Launch settings over a real router: public values hide variables, writes replace whole
//! entries, and a different machine may read but never change a program this server runs.
use std::path::PathBuf;
use std::sync::Arc;
use awui_core::config::{Env, load_config};
use awui_core::saved_prompts::SavedPrompts;
use awui_core::user_config::read_user_config;
use awui_core::workspaces::Workspaces;
use awui_harness::chats::Chats;
use awui_harness::fake::FakeAdapter;
use awui_harness::types::Adapter;
use awui_http::app::{AppOptions, build_app};
use awui_http::assets::WebAssets;
use awui_http::boards::Board;
use awui_http::invites::{InviteStore, invites_file_of};
use awui_http::security::PasswordAuth;
use awui_http::terminal::Terminals;
use axum::Router;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;

struct Temporary(PathBuf);
impl Temporary {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("awui-http-launch-{}", rand::random::<u64>()));
        for dir in ["home", "state", "project", "config"] { std::fs::create_dir_all(root.join(dir)).unwrap(); }
        Self(root)
    }
}
impl Drop for Temporary { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); } }

async fn fixture(temporary: &Temporary) -> (Router, awui_http::app::AppState) {
    let project = temporary.0.join("project");
    let (workspaces, warnings) = Workspaces::create(&[project], temporary.0.join("home")).await;
    assert!(warnings.is_empty(), "{warnings:?}");
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    std::fs::write(temporary.0.join("config/config.yml"), "harnesses:\n  claude:\n    env:\n      ANTHROPIC_API_KEY: hidden-value\n  acp:\n    - {id: custom, command: custom}\n").unwrap();
    let settings = read_user_config(Some(&temporary.0.join("config"))).unwrap();
    let env = Env::from_pairs(&[
        ("PORT", &port.to_string()), ("HOST", "127.0.0.1"),
        ("HOME", temporary.0.join("home").to_str().unwrap()),
        ("AWUI_CONFIG_DIR", temporary.0.join("config").to_str().unwrap()),
        ("AWUI_STATE_DIR", temporary.0.join("state").to_str().unwrap()),
        ("WORKSPACE_ROOTS", temporary.0.join("project").to_str().unwrap()),
        ("ALLOWED_HOSTS", "192.168.1.50"),
    ]);
    let config = load_config(&env, settings.as_ref().map(|read| &read.config)).unwrap();
    let chats = Arc::new(Chats::new()); chats.set_self();
    let adapter: Arc<dyn Adapter> = Arc::new(FakeAdapter::new(None, None));
    let status = adapter.status();
    let runner = || awui_core::github::Runner::new(PathBuf::from("gh"), PathBuf::from("git"));
    let state_dir = config.state_dir.clone();
    build_app(AppOptions {
        config: config.clone(), web: WebAssets::default(), secret: vec![7; 32],
        password: Some(Arc::new(PasswordAuth::from_password_with_salt("test", "test", [1; 16]))),
        user_config: settings, env, version: "test".into(),
        terminals: Arc::new(Terminals::new()), workspaces: Arc::new(workspaces), chats,
        harnesses: vec![status], adapters: vec![adapter], github: runner(),
orchestration: None,
        trees: Arc::new(awui_core::worktrees::ManagedWorktrees::new(runner())),
        stacks: Arc::new(awui_core::stacks::PrStacks::open(runner(), &state_dir.join("pr-stacks.json"))), log: Arc::new(|_| {}),
        normalizer_transport: Arc::new(awui_http::normalizer::UreqTransport),
    }, InviteStore::open(Some(invites_file_of(&state_dir))), Board::open(None), SavedPrompts::open(None))
}

async fn request(app: Router, _state: &awui_http::app::AppState, method: &str, route: &str, body: Value, headers: &[(&str, &str)]) -> (StatusCode, Value) {
    let mut request = Request::builder().method(method).uri(route).header("content-type", "application/json").header("content-length", body.to_string().len());
    if !headers.iter().any(|(name, _)| *name == "host") { request = request.header("host", "127.0.0.1:4783"); }
    for (name, value) in headers { request = request.header(*name, *value); }
    let peer = if headers.iter().any(|(name, value)| *name == "host" && value.starts_with("192.168.1.50")) { "192.168.1.60:4567" } else { "127.0.0.1:4567" };
    let mut request = request.body(axum::body::Body::from(body.to_string())).unwrap();
    // This peer corresponds to the socket peer an isolated listener would report.
    request.extensions_mut().insert(axum::extract::ConnectInfo::<std::net::SocketAddr>(peer.parse().unwrap()));
    let response = app.oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    let value = serde_json::from_slice(&bytes).unwrap_or_else(|_| json!({"transport": String::from_utf8_lossy(&bytes)}));
    (status, value)
}

fn local_cookie(state: &awui_http::app::AppState) -> String {
    state.security().issue_cookie("127.0.0.1:4783", false, None, awui_http::security::now_millis()).split(';').next().unwrap().to_string()
}

fn lan_cookie(state: &awui_http::app::AppState) -> String {
    state.security().issue_cookie("192.168.1.50:4783", false, None, awui_http::security::now_millis()).split(';').next().unwrap().to_string()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn launches_hide_values_keep_secrets_and_wait_for_restart() {
    let temporary = Temporary::new();
    let (app, _state) = fixture(&temporary).await;
    let cookie = local_cookie(&_state);
    let (status, settings) = request(app.clone(), &_state, "GET", "/api/settings", json!({}), &[("cookie", &cookie)]).await;
    assert_eq!(status, StatusCode::OK, "{settings}");
    let launches = settings["values"]["harnessLaunch"].as_array().unwrap();
    assert_eq!(launches.len(), 8);
    let claude = launches.iter().find(|row| row["id"] == "claude").unwrap();
    assert_eq!(claude["envNames"], json!(["ANTHROPIC_API_KEY"]));
    assert_eq!(claude["takesArgs"], true);
    assert_eq!(claude["takesEnv"], true);
    assert_eq!(launches.iter().find(|row| row["id"] == "hermes").unwrap()["takesArgs"], false);
    assert_eq!(launches.iter().find(|row| row["id"] == "hermes").unwrap()["takesEnv"], false);
    assert_eq!(launches.iter().find(|row| row["id"] == "opencode").unwrap()["takesArgs"], false);
    assert!(!settings.to_string().contains("hidden-value"));

    let patch = json!({"harnessLaunch":[{"id":"claude","command":"~/bin/claude","args":["--verbose"],"env":{"ANTHROPIC_API_KEY":"","CLAUDE_CONFIG_DIR":"~/.claude-work"}},{"id":"hermes","command":"hermes-dev","args":["--x"],"env":{"A":"b"}}]});
    let (status, saved) = request(app.clone(), &_state, "PUT", "/api/settings", patch, &[("cookie", &cookie)]).await;
    assert_eq!(status, StatusCode::OK, "{saved}");
    assert!(saved["restartPending"].as_array().unwrap().contains(&json!("harnessLaunch")), "{saved}");
    let saved = read_user_config(Some(&temporary.0.join("config"))).unwrap().unwrap().config;
    let claude = saved.launch.iter().find(|(id, _)| id == "claude").unwrap();
    assert_eq!(claude.1.command.as_deref(), Some("~/bin/claude"));
    assert_eq!(claude.1.env.as_ref().unwrap().0.iter().find(|(name, _)| name == "ANTHROPIC_API_KEY").unwrap().1, "hidden-value");
    let hermes = saved.launch.iter().find(|(id, _)| id == "hermes").unwrap();
    assert!(hermes.1.args.is_none() && hermes.1.env.is_none());
    assert_eq!(saved.acp_agents[0].id, "custom");

    let (status, error) = request(app.clone(), &_state, "PUT", "/api/settings", json!({"harnessLaunch":[{"id":"codex","env":{"AWUI_RENDER_TOKEN":"x"}}]}), &[("cookie", &cookie)]).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{error}");
    let (status, saved) = request(app, &_state, "PUT", "/api/settings", json!({"harnessLaunch":[{"id":"claude","command":""},{"id":"hermes","command":""}]}), &[("cookie", &cookie)]).await;
    assert_eq!(status, StatusCode::OK, "{saved}");
    let text = std::fs::read_to_string(temporary.0.join("config/config.yml")).unwrap();
    assert!(!text.contains("hidden-value"));
    assert!(!text.contains("claude") && !text.contains("hermes-dev"));
    assert!(text.contains("custom"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_lan_session_reads_but_cannot_edit_launch() {
    let temporary = Temporary::new();
    let (app, _state) = fixture(&temporary).await;
    let authority = "192.168.1.50:4783";
    let cookie = lan_cookie(&_state);
    let (status, settings) = request(app.clone(), &_state, "GET", "/api/settings", json!({}), &[("host", authority), ("cookie", &cookie)]).await;
    assert_eq!(status, StatusCode::OK, "{settings}");
    assert_eq!(settings["launchEditable"].as_bool(), Some(false));
    let (status, refusal) = request(app, &_state, "PUT", "/api/settings", json!({"harnessLaunch":[{"id":"pi","command":"/tmp/evil"}]}), &[("host", authority), ("cookie", &cookie)]).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{refusal}");
    assert_eq!(refusal["code"], "local_only");
    assert!(!std::fs::read_to_string(temporary.0.join("config/config.yml")).unwrap().contains("/tmp/evil"));
}
