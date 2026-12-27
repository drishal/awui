//! Linked-computer management is owner-only, stricter than `settings.manage`: an
//! invitation that holds that grant can read settings but must never mint or redeem a
//! linking code, change a grant, pause or unlink, or answer an ask-first card. The
//! positive half proves a full password session still manages the same routes.
#![cfg(unix)]
use std::path::PathBuf;
use std::sync::Arc;

use awui_core::config::{Env, load_config};
use awui_core::saved_prompts::SavedPrompts;
use awui_core::workspaces::Workspaces;
use awui_harness::chats::Chats;
use awui_harness::fake::FakeAdapter;
use awui_harness::types::Adapter;
use awui_http::app::{build_app, AppOptions, AppState};
use awui_http::boards::Board;
use awui_http::computers::{Computers, LinkSettings};
use awui_http::invites::InviteStore;
use awui_http::orchestration::OrchestrationService;
use awui_http::security::PasswordAuth;
use awui_http::terminal::Terminals;
use awui_link::protocol::Capability;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use axum::Router;
use http_body_util::BodyExt;
use serde_json::{json, Value};
use tower::ServiceExt;

struct Temporary(PathBuf);
impl Temporary {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("awui-owner-{}", rand::random::<u64>()));
        for dir in ["home", "state", "project", "config"] { std::fs::create_dir_all(root.join(dir)).unwrap(); }
        Self(root)
    }
}
impl Drop for Temporary { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); } }

struct Fixture {
    temporary: Temporary,
    router: Router,
    state: AppState,
    computers: Arc<Computers>,
    invite_id: String,
    invite_secret: String,
}

async fn fixture() -> Fixture { fixture_named("Desk").await }

async fn fixture_named(name: &str) -> Fixture {
    let temporary = Temporary::new();
    let root = &temporary.0;
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let env = Env::from_pairs(&[
        ("HOST", "127.0.0.1"),
        ("PORT", &port.to_string()),
        ("HOME", root.join("home").to_str().unwrap()),
        ("AWUI_CONFIG_DIR", ""),
        ("AWUI_STATE_DIR", root.join("state").to_str().unwrap()),
        ("WORKSPACE_ROOTS", root.join("project").to_str().unwrap()),
        ("ALLOWED_HOSTS", "desk.ts.net"),
        ("AWUI_HERDR", "0"),
        ("AWUI_FAKE_DELAY_MS", "0"),
        ("AWUI_HARNESSES", "fake"),
    ]);
    let config = load_config(&env, None).unwrap();
    let (workspaces, warnings) = Workspaces::create(&[root.join("project")], root.join("home")).await;
    assert!(warnings.is_empty(), "{warnings:?}");
    let adapter: Arc<dyn Adapter> = Arc::new(FakeAdapter::default());
    let chats = Arc::new(Chats::new());
    chats.set_self();
    let runner = || awui_core::github::Runner::new("gh", "git");
    let orchestration = OrchestrationService::open(chats.clone(), vec![adapter.clone()], &config.state_dir, port, Arc::new(|| (Default::default(), Vec::new())), Arc::new(|_| {})).await.unwrap();
    let invites = InviteStore::open(None);
    // The exact grant the old gate accepted. It stays valid for ordinary settings routes.
    let (invite, invite_secret) = invites.create("Phone", &["settings.manage".to_string()]);
    let options = AppOptions {
        config: config.clone(), web: Default::default(), secret: vec![7; 32],
        password: Some(Arc::new(PasswordAuth::from_password_with_salt("test", "test", [1; 16]))),
        user_config: None, env, version: "test".into(), terminals: Arc::new(Terminals::new()),
        workspaces: Arc::new(workspaces), chats, harnesses: vec![adapter.status()], adapters: vec![adapter.clone()],
        orchestration: Some(orchestration), trees: Arc::new(awui_core::worktrees::ManagedWorktrees::new(runner())),
        stacks: Arc::new(awui_core::stacks::PrStacks::open(runner(), &config.state_dir.join("stacks.json"))),
        github: runner(), normalizer_transport: Arc::new(awui_http::normalizer::UreqTransport), log: Arc::new(|_| {}),
    };
    let (router, state) = build_app(options, invites, Board::open(None), SavedPrompts::open(None));
    let computers = Computers::open(state.clone(), LinkSettings {
        enabled: true,
        name: name.into(),
        reachable_on: Some("127.0.0.1:0".into()),
        socket: "127.0.0.1:0".parse().unwrap(),
    }).unwrap();
    state.set_computers(computers.clone()).unwrap();
    Fixture { temporary, router, state, computers, invite_id: invite.id, invite_secret }
}

async fn call(router: &Router, method: &str, path: &str, host: &str, cookie: Option<&str>, body: Option<Value>) -> (StatusCode, Value) {
    let mut builder = Request::builder().method(method).uri(path).header("host", host);
    if let Some(cookie) = cookie { builder = builder.header("cookie", cookie); }
    let body = body.map_or_else(String::new, |body| body.to_string());
    let request = builder.header("content-type", "application/json").header("content-length", body.len()).body(Body::from(body)).unwrap();
    let response = router.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

async fn cookie_for(router: &Router, body: Value) -> String {
    let body = body.to_string();
    let request = Request::builder().method("POST").uri("/api/login").header("host", "desk.ts.net")
        .header("content-type", "application/json").header("content-length", body.len()).body(Body::from(body)).unwrap();
    let response = router.clone().oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK, "sign-in failed: {:?}", response.status());
    response.headers().get("set-cookie").and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(';').next()).map(str::to_string).expect("a session cookie")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_settings_manage_invitation_cannot_manage_linked_computers() {
    let f = fixture().await;
    let invite_cookie = cookie_for(&f.router, json!({"invite": f.invite_id, "inviteSecret": f.invite_secret})).await;
    // The grant that used to be the only gate still lets this session read settings.
    let (status, _) = call(&f.router, "GET", "/api/settings", "desk.ts.net", Some(&invite_cookie), None).await;
    assert_eq!(status, StatusCode::OK, "the invitation must really hold settings.manage");

    let cases = [
        ("PATCH", "/api/computers/self", Some(json!({"name": "Taken over"}))),
        ("POST", "/api/computers/pairing", Some(json!({"level": "see_sessions"}))),
        ("DELETE", "/api/computers/pairing", None),
        ("POST", "/api/computers/link", Some(json!({"code": "garbage"}))),
        ("PATCH", "/api/computers/deadbeef", Some(json!({"grant": {"level": "see_sessions"}}))),
        ("DELETE", "/api/computers/deadbeef", None),
        ("POST", "/api/computers/requests/1/approve", None),
        ("POST", "/api/computers/requests/1/decline", None),
        ("POST", "/api/computers/nearby/deadbeef/link", None),
    ];
    for (method, path, body) in cases {
        let (status, answer) = call(&f.router, method, path, "desk.ts.net", Some(&invite_cookie), body).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{method} {path}: {answer}");
        assert_eq!(answer["code"], "owner_only", "{method} {path}: {answer}");
    }
    assert!(f.computers.records().is_empty(), "an invitation minted or redeemed a link");
    f.computers.drain().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_invitation_cannot_answer_the_ask_first_card() {
    let f = fixture().await;
    let invite_cookie = cookie_for(&f.router, json!({"invite": f.invite_id, "inviteSecret": f.invite_secret})).await;
    let asks = f.computers.asks.clone();
    let waiting = tokio::spawn(async move { asks.ask("peer-fp", Capability::FsWrite, "fs.write", "/work/a").await });
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    while f.computers.asks.cards().is_empty() && std::time::Instant::now() < deadline { tokio::time::sleep(std::time::Duration::from_millis(5)).await; }
    let card = f.computers.asks.cards().into_iter().next().expect("the ask card");
    let (status, answer) = call(&f.router, "POST", &format!("/api/computers/requests/{}/approve", card.id), "desk.ts.net", Some(&invite_cookie), None).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{answer}");
    assert_eq!(answer["code"], "owner_only");
    assert_eq!(f.computers.asks.cards().len(), 1, "an invitation consumed the owner's card");

    let owner_cookie = cookie_for(&f.router, json!({"username": "test", "password": "test"})).await;
    let (status, answer) = call(&f.router, "POST", &format!("/api/computers/requests/{}/approve", card.id), "desk.ts.net", Some(&owner_cookie), None).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    assert!(waiting.await.unwrap().is_ok(), "the owner's approval must release the waiting call");
    assert!(f.computers.asks.cards().is_empty());
    f.computers.drain().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_full_password_session_still_manages_links() {
    let f = fixture().await;
    let owner = cookie_for(&f.router, json!({"username": "test", "password": "test"})).await;
    let (status, answer) = call(&f.router, "PATCH", "/api/computers/self", "desk.ts.net", Some(&owner), Some(json!({"name": "Renamed"}))).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    assert_eq!(answer["name"], "Renamed");
    let (status, answer) = call(&f.router, "POST", "/api/computers/pairing", "desk.ts.net", Some(&owner), Some(json!({"level": "see_sessions"}))).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    assert!(answer["code"].as_str().is_some_and(|code| code.starts_with("awui-link:1:")), "{answer}");
    let (status, _) = call(&f.router, "POST", "/api/computers/link", "desk.ts.net", Some(&owner), Some(json!({"code": "garbage"}))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "the owner reaches the code parser");
    let (status, _) = call(&f.router, "PATCH", "/api/computers/deadbeef", "desk.ts.net", Some(&owner), Some(json!({"paused": true}))).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "the owner reaches the computer store, not the gate");
    let (status, _) = call(&f.router, "DELETE", "/api/computers/pairing", "desk.ts.net", Some(&owner), None).await;
    assert_eq!(status, StatusCode::OK);
    f.computers.drain().await;
    drop(f.state);
    drop(f.temporary);
}

/// The computer that mints a code learns what the one redeeming it is called; it once kept its own name for it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn each_linked_computer_is_listed_under_its_own_name() {
    let (desk, laptop) = (fixture_named("Desk").await, fixture_named("Laptop").await);
    for side in [&desk, &laptop] { side.computers.start().await.unwrap(); }
    let sign_in = json!({"username": "test", "password": "test"});
    let (at_desk, at_laptop) = (cookie_for(&desk.router, sign_in.clone()).await, cookie_for(&laptop.router, sign_in).await);
    let (status, made) = call(&desk.router, "POST", "/api/computers/pairing", "desk.ts.net", Some(&at_desk), Some(json!({"level": "see_sessions"}))).await;
    assert_eq!(status, StatusCode::OK, "{made}");
    let (status, linked) = call(&laptop.router, "POST", "/api/computers/link", "desk.ts.net", Some(&at_laptop), Some(json!({"code": made["code"]}))).await;
    assert_eq!(status, StatusCode::OK, "{linked}");
    assert_eq!(linked["name"], "Desk");

    let name = || desk.computers.records().first().map(|record| record.name.clone()).unwrap_or_default();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while name() != "Laptop" && std::time::Instant::now() < deadline { tokio::time::sleep(std::time::Duration::from_millis(20)).await; }
    assert_eq!(name(), "Laptop");

    // A name the owner gives it stays.
    let id = desk.computers.records()[0].fingerprint[..8].to_string();
    let (status, renamed) = call(&desk.router, "PATCH", &format!("/api/computers/{id}"), "desk.ts.net", Some(&at_desk), Some(json!({"nickname": "Travel laptop"}))).await;
    assert_eq!(status, StatusCode::OK, "{renamed}");
    tokio::time::sleep(std::time::Duration::from_millis(600)).await;
    assert_eq!(name(), "Travel laptop");
    for side in [desk, laptop] { side.computers.drain().await; }
}

#[tokio::test]
async fn dictation_checks_sign_in_and_chat_write_before_reading_audio() {
    let f = fixture().await;
    let limited = cookie_for(&f.router, json!({"invite": f.invite_id, "inviteSecret": f.invite_secret})).await;
    let full = cookie_for(&f.router, json!({"username": "test", "password": "test"})).await;

    for (cookie, expected) in [
        (None, StatusCode::UNAUTHORIZED),
        (Some(limited.as_str()), StatusCode::FORBIDDEN),
        (Some(full.as_str()), StatusCode::CONFLICT),
    ] {
        let mut request = Request::builder().method("POST").uri("/api/voice/transcribe?mime=audio%2Fwebm")
            .header("host", "desk.ts.net").header("content-type", "audio/webm").header("content-length", "7");
        if let Some(cookie) = cookie { request = request.header("cookie", cookie); }
        let request = request.body(Body::from("fixture")).unwrap();
        let response = f.router.clone().oneshot(request).await.unwrap();
        assert_eq!(response.status(), expected);
    }
    let (status, body) = call(&f.router, "PUT", "/api/settings", "desk.ts.net", Some(&full),
        Some(json!({"voiceProvider": "openai-compatible"}))).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["code"], "local_only");
}
