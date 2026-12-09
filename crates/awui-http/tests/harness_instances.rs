#![cfg(unix)]
//! Instance settings expose identity and variable names, never account paths or secrets.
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
        let root = std::env::temp_dir().join(format!("awui-http-instance-{}", rand::random::<u64>()));
        for dir in ["home", "state", "project", "config"] { std::fs::create_dir_all(root.join(dir)).unwrap(); }
        Self(root)
    }
}
impl Drop for Temporary { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); } }

async fn fixture(temporary: &Temporary) -> (Router, awui_http::app::AppState) {
    let (workspaces, warnings) = Workspaces::create(&[temporary.0.join("project")], temporary.0.join("home")).await;
    assert!(warnings.is_empty(), "{warnings:?}");
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    std::fs::write(temporary.0.join("config/config.yml"), "harnesses:\n  instances:\n    - id: claude-work\n      of: claude\n      name: Work\n      args: [--own]\n      env:\n        CLAUDE_CONFIG_DIR: ~/.claude-work\n        PRIVATE_KEY: cannot-appear\n").unwrap();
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
    request.extensions_mut().insert(axum::extract::ConnectInfo::<std::net::SocketAddr>(peer.parse().unwrap()));
    let response = app.oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    let value = serde_json::from_slice(&bytes).unwrap_or_else(|_| json!({"transport": String::from_utf8_lossy(&bytes)}));
    (status, value)
}

fn cookie(state: &awui_http::app::AppState, remote: bool) -> String {
    state.security().issue_cookie(if remote { "192.168.1.50:4783" } else { "127.0.0.1:4783" }, false, None, awui_http::security::now_millis()).split(';').next().unwrap().to_string()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn instance_settings_are_safe_editable_and_wait_for_restart() {
    let temporary = Temporary::new();
    let (app, state) = fixture(&temporary).await;
    let cookie = cookie(&state, false);
    let (status, settings) = request(app.clone(), &state, "GET", "/api/settings", json!({}), &[("cookie", &cookie)]).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(settings["values"]["harnessInstances"], json!([{ "id": "claude-work", "of": "claude", "name": "Work" }]));
    assert!(settings["restartPending"].as_array().unwrap().is_empty());
    let launches = settings["values"]["harnessLaunch"].as_array().unwrap();
    assert_eq!(launches.len(), 9);
    let own = launches.iter().find(|row| row["id"] == "claude-work").unwrap();
    assert_eq!(own["args"], json!(["--own"]));
    assert_eq!(own["takesArgs"], true);
    assert_eq!(own["takesEnv"], true);
    assert_eq!(own["commandFromEnv"], Value::Null);
    assert!(own["envNames"].as_array().unwrap().contains(&json!("CLAUDE_CONFIG_DIR")));
    assert!(!settings.to_string().contains("cannot-appear"));
    assert!(!settings.to_string().contains("~/.claude-work"));

    let patch = json!({
        "harnessInstances": [
            { "id": "claude-work", "of": "claude", "name": "Spare" },
            { "id": "codex-work", "of": "codex", "name": "Codex at work" }
        ],
        "harnessLaunch": [
            { "id": "claude-work", "env": { "PRIVATE_KEY": "" } },
            { "id": "codex-work", "args": ["--profile"], "env": { "CODEX_HOME": "~/.codex-work" } }
        ]
    });
    let (status, saved) = request(app.clone(), &state, "PUT", "/api/settings", patch, &[("cookie", &cookie)]).await;
    assert_eq!(status, StatusCode::OK, "{saved}");
    assert!(saved["restartPending"].as_array().unwrap().contains(&json!("harnessInstances")), "{saved}");
    assert!(saved["restartPending"].as_array().unwrap().contains(&json!("harnessLaunch")), "{saved}");
    assert!(saved.get("launchEditable").is_some());
    assert!(saved.get("harnessDefaultOrder").is_some());
    assert!(!saved.to_string().contains("cannot-appear"));
    let stored = read_user_config(Some(&temporary.0.join("config"))).unwrap().unwrap().config;
    assert_eq!(stored.instances.len(), 2);
    assert_eq!(stored.instances[0].name, "Spare");
    assert_eq!(stored.instances[1].launch.env.as_ref().unwrap().0.iter().find(|(name, _)| name == "CODEX_HOME").unwrap().1, "~/.codex-work");
    let (status, saved) = request(app.clone(), &state, "PUT", "/api/settings", json!({"harnessInstances": []}), &[("cookie", &cookie)]).await;
    assert_eq!(status, StatusCode::OK, "{saved}");
    assert!(!std::fs::read_to_string(temporary.0.join("config/config.yml")).unwrap().contains("cannot-appear"));
    let stored = read_user_config(Some(&temporary.0.join("config"))).unwrap().unwrap().config;
    assert!(stored.instances.is_empty());
    let before = std::fs::read_to_string(temporary.0.join("config/config.yml")).unwrap();
    let bad = json!({"harnessInstances": [{"id":"pi-work", "of":"claude", "name":"Wrong base"}]});
    let (status, _) = request(app.clone(), &state, "PUT", "/api/settings", bad, &[("cookie", &cookie)]).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let unknown = json!({"harnessLaunch": [{"id":"claude-ghost", "command":"ghost"}]});
    let (status, _) = request(app.clone(), &state, "PUT", "/api/settings", unknown, &[("cookie", &cookie)]).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(std::fs::read_to_string(temporary.0.join("config/config.yml")).unwrap(), before);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn instance_commands_and_variables_cannot_be_changed_from_another_machine() {
    let temporary = Temporary::new();
    let (app, state) = fixture(&temporary).await;
    let cookie = cookie(&state, true);
    let patch = json!({"harnessInstances": [{"id": "claude-other", "of": "claude", "name": "Other"}]});
    let (status, answer) = request(app, &state, "PUT", "/api/settings", patch, &[("host", "192.168.1.50:4783"), ("cookie", &cookie)]).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{answer}");
    assert_eq!(answer["code"], "local_only");
    let stored = read_user_config(Some(&temporary.0.join("config"))).unwrap().unwrap().config;
    assert_eq!(stored.instances.len(), 1);
    assert_eq!(stored.instances[0].id, "claude-work");
}
