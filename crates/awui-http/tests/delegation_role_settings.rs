#![cfg(unix)]
//! Delegation role settings over the real router: `orchestration.roles` is a strict editor
//! document, applies to the next delegation, and never rewrites its orchestration siblings.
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
        let root = std::env::temp_dir().join(format!("awui-http-role-settings-{}", rand::random::<u64>()));
        for dir in ["home", "state", "project", "config"] { std::fs::create_dir_all(root.join(dir)).unwrap(); }
        Self(root)
    }
}
impl Drop for Temporary { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); } }

const INITIAL: &str = "# My awui settings\nport: 4783 # the usual port\norchestration:\n  enabled: false\n  maxDepth: 2\n  allowedModels: [fake/acme/**, fake-b/**]\n";

fn full_role() -> Value {
    json!({ "id": "explorer", "route": "Find concrete evidence and cite file:line.", "prompt": "Read only.", "access": "read-only", "isolation": "none", "harness": "fake", "model": "acme/gpt", "thinkingLevel": "low", "fallbackHarness": "fake-b", "maxPerTask": 3, "maxConcurrent": 1, "maxPerSession": 8, "maxDepth": 0 })
}

async fn fixture(temporary: &Temporary) -> (Router, awui_http::app::AppState) {
    let (workspaces, warnings) = Workspaces::create(&[temporary.0.join("project")], temporary.0.join("home")).await;
    assert!(warnings.is_empty(), "{warnings:?}");
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    std::fs::write(temporary.0.join("config/config.yml"), INITIAL).unwrap();
    let settings = read_user_config(Some(&temporary.0.join("config"))).unwrap();
    let env = Env::from_pairs(&[
        ("PORT", &port.to_string()), ("HOST", "127.0.0.1"),
        ("HOME", temporary.0.join("home").to_str().unwrap()),
        ("AWUI_CONFIG_DIR", temporary.0.join("config").to_str().unwrap()),
        ("AWUI_STATE_DIR", temporary.0.join("state").to_str().unwrap()),
        ("WORKSPACE_ROOTS", temporary.0.join("project").to_str().unwrap()),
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

async fn request(app: Router, _state: &awui_http::app::AppState, method: &str, route: &str, body: Value) -> (StatusCode, Value) {
    let cookie = _state.security().issue_cookie("127.0.0.1:4783", false, None, awui_http::security::now_millis()).split(';').next().unwrap().to_string();
    let mut request = Request::builder().method(method).uri(route).header("content-type", "application/json").header("content-length", body.to_string().len()).header("host", "127.0.0.1:4783").header("cookie", cookie).body(axum::body::Body::from(body.to_string())).unwrap();
    request.extensions_mut().insert(axum::extract::ConnectInfo::<std::net::SocketAddr>("127.0.0.1:4567".parse().unwrap()));
    let response = app.oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (status, serde_json::from_slice(&bytes).unwrap_or_else(|_| json!({"transport": String::from_utf8_lossy(&bytes)})))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn delegation_roles_round_trip_without_disturbing_orchestration_or_restarting() {
    let temporary = Temporary::new();
    let (app, state) = fixture(&temporary).await;
    let (status, settings) = request(app.clone(), &state, "GET", "/api/settings", json!({})).await;
    assert_eq!(status, StatusCode::OK, "{settings}");
    assert_eq!(settings["values"]["orchestrationRoles"], json!([]));
    assert_eq!(settings["restartPending"], json!([]));

    let role = full_role();
    let (status, saved) = request(app.clone(), &state, "PUT", "/api/settings", json!({"orchestrationRoles":[role.clone()]})).await;
    assert_eq!(status, StatusCode::OK, "{saved}");
    assert_eq!(saved["values"]["orchestrationRoles"], json!([role.clone()]));
    assert_eq!(saved["values"]["orchestrationEnabled"], false);
    assert_eq!(saved["restartPending"], json!([]), "roles are re-read for the next delegation, as in TS");
    let text = std::fs::read_to_string(temporary.0.join("config/config.yml")).unwrap();
    assert!(text.contains("enabled: false"), "{text}");
    assert!(text.contains("roles:\n  - id: explorer\n    route: Find concrete evidence and cite file:line."), "{text}");
    assert!(text.contains("maxDepth: 2"), "{text}");
    assert!(text.contains("allowedModels: [ fake/acme/**, fake-b/** ]"), "{text}");
    assert!(text.contains("# My awui settings"), "{text}");
    assert!(text.contains("port: 4783 # the usual port"), "{text}");

    // An unchanged role needs no executor defaults invented by the settings wire boundary.
    let minimal = json!({"id":"reviewer","route":"Review changes."});
    let (status, saved) = request(app.clone(), &state, "PUT", "/api/settings", json!({"orchestrationRoles":[minimal.clone()]})).await;
    assert_eq!(status, StatusCode::OK, "{saved}");
    assert_eq!(saved["values"]["orchestrationRoles"], json!([minimal]));

    // A page that loaded before the reviewer was saved may not save its own list over it.
    let before = std::fs::read_to_string(temporary.0.join("config/config.yml")).unwrap();
    let (status, stale) = request(app.clone(), &state, "PUT", "/api/settings", json!({"orchestrationRoles":[role.clone()],"orchestrationRolesBase":[role.clone()]})).await;
    assert_eq!((status, stale["code"].as_str()), (StatusCode::CONFLICT, Some("settings_conflict")), "{stale}");
    assert_eq!(std::fs::read_to_string(temporary.0.join("config/config.yml")).unwrap(), before);
    // The list as the server sent it, nulls and all, is current.
    let base = json!([{"id":"reviewer","route":"Review changes.","harness":null,"model":null}]);
    let (status, saved) = request(app.clone(), &state, "PUT", "/api/settings", json!({"orchestrationRoles":[minimal.clone(), role.clone()],"orchestrationRolesBase":base})).await;
    assert_eq!(status, StatusCode::OK, "{saved}");
    let (status, saved) = request(app.clone(), &state, "PUT", "/api/settings", json!({"orchestrationRoles":[]})).await;
    assert_eq!(status, StatusCode::OK, "{saved}");
    assert_eq!(saved["values"]["orchestrationRoles"], json!([]));
    assert!(!std::fs::read_to_string(temporary.0.join("config/config.yml")).unwrap().contains("roles:"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn delegation_roles_apply_to_the_next_invocation() {
    let temporary = Temporary::new();
    let (app, state) = fixture(&temporary).await;
    let role = full_role();
    let (status, saved) = request(app.clone(), &state, "PUT", "/api/settings", json!({"orchestrationRoles":[role]})).await;
    assert_eq!(status, StatusCode::OK, "{saved}");
    let orchestration = awui_http::orchestration::OrchestrationService::open(state.chats().clone(), Vec::new(), &temporary.0.join("state"), 4783, Arc::new({
        let dir = temporary.0.join("config");
        move || {
            let read = read_user_config(Some(&dir)).ok().flatten();
            let config = read.as_ref().map(|read| &read.config);
            (awui_core::user_config::orchestration_limits(config), config.and_then(|config| config.orchestration.as_ref()).map(|orchestration| orchestration.delegation_roles()).unwrap_or_default())
        }
    }), Arc::new(|_| {})).await.unwrap();
    let (limits, roles) = orchestration.settings();
    assert!(!limits.enabled);
    assert_eq!(roles.len(), 1);
    assert_eq!(roles[0].id.as_str(), "explorer");
    assert_eq!(roles[0].prompt, "Read only.");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_editor_schema_refuses_invalid_roles_with_the_typescripts_words_and_writes_nothing() {
    let temporary = Temporary::new();
    let (app, state) = fixture(&temporary).await;
    let before = std::fs::read_to_string(temporary.0.join("config/config.yml")).unwrap();
    let cases = [
        (json!({"id":"not valid","route":"No."}), "Invalid string: must match pattern /^[a-z][a-z0-9-]{0,63}$/"),
        (json!({"id":"reviewer","route":"Review changes.","mystery":true}), "Unrecognized key: \"mystery\""),
        (json!({"id":"reviewer","route":"Review changes.","model":"not model"}), "must be a model key without spaces"),
        (json!({"id":"reviewer","route":"Review changes.","maxPerTask":0}), "Too small: expected number to be >=1"),
        (json!({"id":"reviewer","route":"Review changes.","maxPerSession":501}), "Too big: expected number to be <=500"),
    ];
    for (role, message) in cases {
        let (status, refusal) = request(app.clone(), &state, "PUT", "/api/settings", json!({"orchestrationRoles":[role]})).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{refusal}");
        assert_eq!(refusal["code"], "invalid_request");
        assert!(refusal["error"].as_str().expect("error text").ends_with(message), "{refusal}");
        assert_eq!(std::fs::read_to_string(temporary.0.join("config/config.yml")).unwrap(), before);
    }
}
