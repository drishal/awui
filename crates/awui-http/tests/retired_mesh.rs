//! The retired mesh REST surface answers 410 on `/api/mesh*` before the general
//! fallback, and never touches the unported `/api` path elsewhere.

use awui_core::config::{load_config, Env};
use awui_core::saved_prompts::SavedPrompts;
use awui_core::workspaces::Workspaces;
use awui_harness::fake::FakeAdapter;
use awui_harness::chats::Chats;
use awui_http::app::{build_app, AppOptions, AppState, Trusted};
use awui_http::assets::WebAssets;
use awui_http::boards::Board;
use awui_http::invites::InviteStore;
use awui_http::security::{HostKind, Trust};
use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::Value;
use tower::util::ServiceExt;
use std::path::PathBuf;
use std::sync::Arc;

struct Temporary(PathBuf);

impl Temporary {
    fn new(prefix: &str) -> Self {
        let root = std::env::temp_dir().join(format!("{prefix}-{}", rand::random::<u64>()));
        std::fs::create_dir_all(&root).unwrap();
        Self(std::fs::canonicalize(&root).unwrap())
    }
}

impl Drop for Temporary {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

async fn build() -> (Temporary, axum::Router) {
    let root = Temporary::new("awui-retired-mesh");
    for dir in ["state", "home"] {
        std::fs::create_dir_all(root.0.join(dir)).unwrap();
    }
    let env = Env::from_pairs(&[
        ("HOME", root.0.join("home").to_str().unwrap()),
        ("AWUI_CONFIG_DIR", ""),
        ("AWUI_STATE_DIR", root.0.join("state").to_str().unwrap()),
        ("AWUI_HERDR", "0"),
        ("AWUI_FAKE_DELAY_MS", "0"),
    ]);
    let config = load_config(&env, None).unwrap();
    let (workspaces, warnings) = Workspaces::create(std::slice::from_ref(&root.0), root.0.join("home")).await;
    assert!(warnings.is_empty(), "{warnings:?}");
    let probe = Arc::new(FakeAdapter::default());
    let options = AppOptions {
        config: config.clone(),
        web: WebAssets::default(),
        secret: vec![7; 32],
        password: None,
        user_config: None,
        env,
        version: "test".into(),
        terminals: Arc::new(awui_http::terminal::Terminals::new()),
        workspaces: Arc::new(workspaces),
        chats: Arc::new(Chats::new()),
        harnesses: vec![probe.status()],
        adapters: vec![probe.clone()],
        orchestration: None,
        trees: Arc::new(awui_core::worktrees::ManagedWorktrees::new(awui_core::github::Runner::new("gh", "git"))),
        stacks: Arc::new(awui_core::stacks::PrStacks::open(awui_core::github::Runner::new("gh", "git"), &config.state_dir.join("pr-stacks.json"))),
        github: awui_core::github::Runner::new("gh", "git"),
        normalizer_transport: Arc::new(awui_http::normalizer::UreqTransport),
        log: Arc::new(|_| {}),
    };
    let (router, _state) = build_app(options, InviteStore::open(None), Board::open(None), SavedPrompts::open(None));
    (root, router)
}

fn trusted_request(uri: &str) -> Request<Body> {
    let mut request = Request::builder().header(axum::http::header::HOST, "127.0.0.1:4783").uri(uri).body(Body::empty()).unwrap();
    request.extensions_mut().insert(Trusted {
        trust: Trust { kind: HostKind::Loopback, authority: "127.0.0.1:4783".into(), local: true },
        headers: axum::http::HeaderMap::new(),
    });
    request.extensions_mut().insert(axum::extract::ConnectInfo("127.0.0.1:4783".parse::<std::net::SocketAddr>().unwrap()));
    request
}

async fn send(router: &axum::Router, request: Request<Body>) -> (StatusCode, Value) {
    let response = router.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    let body = serde_json::from_slice::<Value>(&bytes).unwrap_or(Value::Null);
    (status, body)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn retired_mesh_answers_410_and_fallback_stays_unported() {
    let (root, router) = build().await;
    let (status, body) = send(&router, trusted_request("/api/mesh")).await;
    assert_eq!(status, StatusCode::GONE, "{body}");
    assert_eq!(body["code"], "mesh_retired", "{body}");
    assert_eq!(body["error"], "Retired mesh API; use /api/computers", "{body}");

    let (status, body) = send(&router, trusted_request("/api/mesh/tasks")).await;
    assert_eq!(status, StatusCode::GONE, "{body}");
    assert_eq!(body["code"], "mesh_retired", "{body}");

    // A neighbouring `/api` path that no route owns still goes through the general
    // fallback's unported answer, not the mesh 410.
    let (status, body) = send(&router, trusted_request("/api/mesh-other")).await;
    assert_ne!(status, StatusCode::GONE, "{body}");
    assert_ne!(body["code"], "mesh_retired", "{body}");

    let (_status, _body) = send(&router, trusted_request("/api/health")).await;
    drop(root);
}
