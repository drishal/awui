//! The shared render catalogue and call route on the Rust server: byte-identical
//! catalogue, strict envelope and argument validation, height clamping, the
//! stored page and marker line, browser_action schema checks, and the legacy
//! /api/render route still serving the same chat token.
use std::sync::Arc;

use awui_harness::{chats::Chats, fake::FakeAdapter, types::Adapter};
use awui_http::app::{AppOptions, AppState, build_app};
use awui_http::invites::InviteStore;
use awui_http::boards::Board;
use awui_core::config::{Env, load_config};
use awui_core::saved_prompts::SavedPrompts;
use awui_core::workspaces::Workspaces;
use axum::Router;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt as _;
use serde_json::{Value, json};
use tower::ServiceExt;

struct App { root: std::path::PathBuf, router: Router, state: AppState, project: std::path::PathBuf }
impl Drop for App { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.root); } }

async fn fixture() -> App {
    let root = std::env::temp_dir().join(format!("awui-render-tool-routes-{}", rand::random::<u64>()));
    let project = root.join("project");
    let state_dir = root.join("state");
    for dir in [&project, &state_dir] { std::fs::create_dir_all(dir).unwrap(); }
    let env = Env::from_pairs(&[("HOME", root.to_str().unwrap()), ("AWUI_CONFIG_DIR", ""), ("AWUI_STATE_DIR", state_dir.to_str().unwrap()), ("WORKSPACE_ROOTS", root.to_str().unwrap()), ("AWUI_HERDR", "0"), ("AWUI_FAKE_DELAY_MS", "0")]);
    let config = load_config(&env, None).unwrap();
    let (workspaces, _) = Workspaces::create(&[root.clone()], root.clone()).await;
    let chats = Arc::new(Chats::new());
    chats.set_self();
    let adapter: Arc<dyn Adapter> = Arc::new(FakeAdapter::default().with_render_root(&state_dir));
    let runner = || awui_core::github::Runner::new("gh", "git");
    let (router, state) = build_app(AppOptions {
        config: config.clone(), web: Default::default(), secret: vec![1; 32], password: None, user_config: None, env, version: "test".into(),
        terminals: Arc::new(awui_http::terminal::Terminals::new()), workspaces: Arc::new(workspaces), chats, harnesses: vec![adapter.status()], adapters: vec![adapter],
        github: runner(), orchestration: None, trees: Arc::new(awui_core::worktrees::ManagedWorktrees::new(runner())), stacks: Arc::new(awui_core::stacks::PrStacks::open(runner(), &config.state_dir.join("pr-stacks.json"))), normalizer_transport: Arc::new(awui_http::normalizer::UreqTransport), log: Arc::new(|_| {}),
    }, InviteStore::open(None), Board::open(None), SavedPrompts::open(None));
    App { root, router, state, project }
}

async fn raw(app: &App, method: &str, path: &str, body: Value, token: Option<&str>) -> (StatusCode, Vec<u8>) {
    let mut builder = Request::builder().method(method).uri(path).header("host", "127.0.0.1").header("content-type", "application/json").header("content-length", body.to_string().len());
    if let Some(token) = token { builder = builder.header("x-awui-render-token", token); }
    let mut request = builder.body(axum::body::Body::from(body.to_string())).unwrap();
    request.extensions_mut().insert(axum::extract::ConnectInfo::<std::net::SocketAddr>("127.0.0.1:4567".parse().unwrap()));
    let response = app.router.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes().to_vec();
    (status, bytes)
}

async fn call(app: &App, method: &str, path: &str, body: Value, token: Option<&str>) -> (StatusCode, Value) {
    let (status, bytes) = raw(app, method, path, body, token).await;
    (status, serde_json::from_slice(&bytes).unwrap_or_else(|_| json!({"raw": String::from_utf8_lossy(&bytes)})))
}

async fn chat_token(app: &App) -> (Arc<awui_harness::chats::Chat>, String) {
    let workspace = app.state.workspaces().open(app.project.to_str().unwrap()).await.unwrap();
    let adapter = app.state.adapter_for("fake").unwrap();
    let chat = app.state.chats().create(adapter.as_ref(), workspace);
    let token = app.state.render_token_for(&chat.chat_id);
    (chat, token)
}

#[tokio::test]
async fn catalogue_is_the_golden_bytes_and_requires_a_live_chat_token() {
    let app = fixture().await;
    let (_chat, token) = chat_token(&app).await;
    let (status, body) = raw(&app, "GET", "/api/render/tools", Value::Null, Some(&token)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, include_bytes!("fixtures/render-tools.json"));
    let (status, answer) = call(&app, "GET", "/api/render/tools", Value::Null, None).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(answer["code"], "bad_render_token");
    let (status, answer) = call(&app, "POST", "/api/render/call", json!({"tool": "render_html", "args": {"html": "<p>x</p>"}}), Some(&"0".repeat(32))).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(answer["code"], "bad_render_token");
}

#[tokio::test]
async fn render_html_clamps_and_stores_the_page_and_builds_the_marker_text() {
    let app = fixture().await;
    let (chat, token) = chat_token(&app).await;
    let (status, answer) = call(&app, "POST", "/api/render/call", json!({"tool": "render_html", "args": {"html": "<!doctype html><h1>Hi</h1>", "title": "  My Page  ", "height": 5000}}), Some(&token)).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    assert_eq!(answer["ok"], true);
    let data = &answer["data"];
    assert_eq!(data["htmlRender"]["title"], "My Page");
    assert_eq!(data["htmlRender"]["height"], 2000);
    let id = data["htmlRender"]["id"].as_str().expect("a page id");
    assert_eq!(id.len(), 32);
    assert_eq!(data["url"], format!("/api/chats/{}/html-render/{id}", chat.chat_id));
    let marker = format!("\nawui-html-render: {}", serde_json::to_string(&data["htmlRender"]).unwrap());
    assert!(answer["text"].as_str().unwrap().contains(&marker), "{answer}");
    let stored = awui_core::html_render::read(&app.state.config().state_dir, id).expect("the stored page");
    assert!(stored.contains("<h1>Hi</h1>"));

    let (status, defaults) = call(&app, "POST", "/api/render/call", json!({"tool": "render_html", "args": {"html": "<p>default</p>"}}), Some(&token)).await;
    assert_eq!(status, StatusCode::OK, "{defaults}");
    assert_eq!(defaults["data"]["htmlRender"]["title"], "HTML");
    assert_eq!(defaults["data"]["htmlRender"]["height"], 320);

    let (status, empty) = call(&app, "POST", "/api/render/call", json!({"tool": "render_html", "args": {"html": "   "}}), Some(&token)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(empty, json!({"ok": false, "code": "bad_render", "text": "html is empty: pass a complete HTML document"}));
    let oversized = "x".repeat(512 * 1024 + 1);
    let (status, big) = call(&app, "POST", "/api/render/call", json!({"tool": "render_html", "args": {"html": oversized}}), Some(&token)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(big["ok"], false);
    assert_eq!(big["code"], "bad_render");
    assert!(big["text"].as_str().unwrap().contains("the limit is 512 KB"), "{big}");

    // The legacy page route still serves the same chat token.
    let (status, legacy) = call(&app, "POST", "/api/render", json!({"html": "<p>legacy</p>", "title": "Legacy", "height": 100}), Some(&token)).await;
    assert_eq!(status, StatusCode::OK, "{legacy}");
    assert_eq!(legacy["id"].as_str().unwrap().len(), 32);
}

/// `awui render` as a chat's agent starts it, against the real routes: the address the server hands out is the route
/// itself, and a bridge that added its own `/render` was refused in every chat.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_native_render_server_reaches_both_routes_at_the_address_a_chat_is_given() {
    let app = fixture().await;
    let (_chat, token) = chat_token(&app).await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/api/render", listener.local_addr().unwrap());
    let service = app.router.clone().into_make_service_with_connect_info::<std::net::SocketAddr>();
    let server = tokio::spawn(async move { axum::serve(listener, service).await.unwrap() });
    let ask = |name: &str, arguments: Value| {
        let (url, token) = (url.clone(), token.clone());
        let message = json!({"id": 1, "method": "tools/call", "params": {"name": name, "arguments": arguments}});
        tokio::task::spawn_blocking(move || {
            awui_harness::render_transport::Bridge::new(Some(awui_harness::render_transport::Endpoint { url, token })).respond(&message).unwrap()
        })
    };
    let page = ask("render_html", json!({"html": "<!doctype html><h1>Native</h1>", "title": "Native", "height": 200})).await.unwrap();
    let text = page["result"]["content"][0]["text"].as_str().unwrap();
    let marker: Value = serde_json::from_str(text.split("awui-html-render: ").nth(1).unwrap_or_else(|| panic!("{page}"))).unwrap();
    let stored = awui_core::html_render::read(&app.state.config().state_dir, marker["id"].as_str().unwrap()).expect("the stored page");
    assert!(stored.contains("<h1>Native</h1>"));
    // No run published that page, so the action route itself refuses it: proof the call arrived there.
    let action = ask("browser_action", json!({"action": "snapshot", "renderId": marker["id"]})).await.unwrap();
    assert!(action["result"]["content"][0]["text"].as_str().unwrap().contains("did not publish this page"), "{action}");
    server.abort();
}

#[tokio::test]
async fn invalid_envelopes_and_arguments_are_typed_400s() {
    let app = fixture().await;
    let (_chat, token) = chat_token(&app).await;
    for body in [
        json!({"tool": "not_a_render_tool", "args": {}}),
        json!({"tool": "render_html", "args": {"html": 4}}),
        json!({"tool": "render_html", "args": {"html": "<p>x</p>", "height": "tall"}}),
        json!({"tool": "render_html", "args": {"html": "<p>x</p>", "title": 7}}),
        json!({"tool": "render_html", "args": "not-an-object"}),
        json!({"tool": "render_html", "args": {}, "extra": true}),
    ] {
        let (status, answer) = call(&app, "POST", "/api/render/call", body.clone(), Some(&token)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{body} -> {answer}");
        assert_eq!(answer["code"], "invalid_request", "{body} -> {answer}");
    }
}

#[tokio::test]
async fn browser_action_follows_the_strict_schema_and_the_page_ownership_rule() {
    let app = fixture().await;
    let (chat, token) = chat_token(&app).await;
    let (status, sent) = call(&app, "POST", "/api/render/call", json!({"tool": "render_html", "args": {"html": "<!doctype html><p>Before</p>", "title": "Call page", "height": 240}}), Some(&token)).await;
    assert_eq!(status, StatusCode::OK, "{sent}");
    let reference = sent["data"]["htmlRender"].clone();
    let id = reference["id"].as_str().unwrap().to_string();
    let mut items = chat.items();
    items.push(json!({"kind": "tool", "name": "render_html", "htmlRender": reference}));
    chat.seed(items);

    let (status, closed) = call(&app, "POST", "/api/render/call", json!({"tool": "browser_action", "args": {"renderId": id, "action": "close"}}), Some(&token)).await;
    assert_eq!(status, StatusCode::OK, "{closed}");
    assert_eq!(closed["ok"], true);
    assert_eq!(closed["data"], json!({"renderId": id, "action": "close", "elements": [], "console": []}));
    assert_eq!(serde_json::from_str::<Value>(closed["text"].as_str().unwrap()).unwrap(), closed["data"]);

    let (status, answer) = call(&app, "POST", "/api/render/call", json!({"tool": "browser_action", "args": {"renderId": id, "action": "click", "selector": "#x", "theme": {"appearance": "dark", "variables": {}}}}), Some(&token)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{answer}");
    assert_eq!(answer["code"], "invalid_request");
    let (status, answer) = call(&app, "POST", "/api/render/call", json!({"tool": "browser_action", "args": {"renderId": id, "action": "fill", "selector": "#x", "value": "y", "amount": 4}}), Some(&token)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{answer}");
    let (status, answer) = call(&app, "POST", "/api/render/call", json!({"tool": "browser_action", "args": {"renderId": "0123456789abcdef0123456789abcdef", "action": "close"}}), Some(&token)).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{answer}");
    assert_eq!(answer["code"], "render_missing");
}
