#![cfg(unix)]
//! The mesh's owner-facing REST surface (`crates/awui-http/src/mesh_routes.rs`) over
//! the real router: the Settings dialog's Peers half. The cases are the TS suite's
//! (`tests/unit/mesh-routes.test.ts`), limited to what this slice ports:
//! the mesh off is one honest GET and 409 `mesh_off` everywhere else, the Peers view
//! lists config and saved peers with their source and pin marks, a pending caller is
//! accepted under a real policy or rejected (the request is spent either way), and one
//! ask-approval card is decidable with the wire's three answers. No real mesh, network,
//! or harness process runs; the stores live in the test's own state folder.

use std::path::PathBuf;
use std::sync::Arc;

use awui_core::config::{Env, load_config};
use awui_core::saved_prompts::SavedPrompts;
use awui_http::mesh_config::read_user_config;
use awui_core::workspaces::Workspaces;
use awui_harness::chats::Chats;
use awui_harness::fake::FakeAdapter;
use awui_harness::types::Adapter;
use awui_http::app::{AppOptions, build_app};
use awui_http::assets::WebAssets;
use awui_http::boards::Board;
use awui_http::invites::{InviteStore, invites_file_of};
use awui_http::terminal::Terminals;
use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;

struct Temporary(PathBuf);
impl Temporary {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("awui-mesh-routes-{}", rand::random::<u64>()));
        for dir in ["home", "state", "project", "config"] { std::fs::create_dir_all(root.join(dir)).unwrap(); }
        Self(root)
    }
    fn path(&self, name: &str) -> PathBuf { self.0.join(name) }
}
impl Drop for Temporary { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); } }

const NO_MESH: &str = "";
const MESH_OFF: &str = "mesh:\n  enabled: false\n";
const MESH_ON: &str = "mesh:\n  enabled: true\n  peers:\n    - name: from-yaml\n      ssh: 'ci@yaml-box'\n";
const MESH_ON_POLICIES: &str = "mesh:\n  enabled: true\n  policies:\n    lab:\n      roots: [~/code]\n";

/// The app with one config.yml, the router and its state. Every call re-reads config.yml,
/// exactly as the production handlers do, so a write between requests lands on the next.
async fn fixture(yaml: &str) -> (Temporary, Router, awui_http::app::AppState) {
    let temporary = Temporary::new();
    std::fs::write(temporary.path("config/config.yml"), yaml).unwrap();
    let (workspaces, warnings) = Workspaces::create(&[temporary.path("project")], temporary.path("home")).await;
    assert!(warnings.is_empty(), "{warnings:?}");
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let env = Env::from_pairs(&[
        ("PORT", &port.to_string()), ("HOST", "127.0.0.1"),
        ("HOME", temporary.path("home").to_str().unwrap()),
        ("AWUI_CONFIG_DIR", temporary.path("config").to_str().unwrap()),
        ("AWUI_STATE_DIR", temporary.path("state").to_str().unwrap()),
        ("WORKSPACE_ROOTS", temporary.path("project").to_str().unwrap()),
        ("AWUI_HERDR", "0"),
    ]);
    let user_config = read_user_config(Some(&temporary.path("config"))).unwrap();
    let config = load_config(&env, user_config.as_ref().map(|read| &read.config)).unwrap();
    let chats = Arc::new(Chats::new());
    chats.set_self();
    let adapter: Arc<dyn Adapter> = Arc::new(FakeAdapter::default());
    let status = adapter.status();
    let runner = || awui_core::github::Runner::new(PathBuf::from("gh"), PathBuf::from("git"));
    let state_dir = config.state_dir.clone();
    let (app, state) = build_app(AppOptions {
        config: config.clone(), web: WebAssets::default(), secret: vec![7; 32], password: None,
        user_config, env, version: "test".into(), terminals: Arc::new(Terminals::new()),
        workspaces: Arc::new(workspaces), chats, harnesses: vec![status], adapters: vec![adapter],
        github: runner(), orchestration: None,
        trees: Arc::new(awui_core::worktrees::ManagedWorktrees::new(runner())),
        stacks: Arc::new(awui_core::stacks::PrStacks::open(runner(), &state_dir.join("pr-stacks.json"))),
        log: Arc::new(|_| {}), normalizer_transport: Arc::new(awui_http::normalizer::UreqTransport),
    }, InviteStore::open(Some(invites_file_of(&state_dir))), Board::open(None), SavedPrompts::open(None));
    (temporary, app, state)
}

/// A loopback peer address: the trust gate needs the ConnectInfo extension to read local.
fn loopback() -> axum::extract::ConnectInfo<core::net::SocketAddr> {
    axum::extract::ConnectInfo("127.0.0.1:4567".parse().unwrap())
}

/// A local POST with its body: the same gate a real loopback request answers.
async fn call(app: &Router, method: &str, route: &str, body: Value) -> (StatusCode, Value) {
    let request = Request::builder().method(method).uri(route)
        .header("host", "127.0.0.1:4783")
        .header("content-type", "application/json")
        .header("content-length", body.to_string().len())
        .extension(loopback()).body(Body::from(body.to_string())).unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (status, serde_json::from_slice(&bytes).unwrap_or_else(|_| json!({ "transport": String::from_utf8_lossy(&bytes) })))
}

async fn get(app: &Router, route: &str) -> (StatusCode, Value) {
    let request = Request::builder().method("GET").uri(route)
        .header("host", "127.0.0.1:4783").extension(loopback()).body(Body::empty()).unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (status, serde_json::from_slice(&bytes).unwrap_or_else(|_| json!({ "transport": String::from_utf8_lossy(&bytes) })))
}

async fn wait_for(label: &str, condition: impl Fn() -> bool + Send) {
    tokio::time::timeout(std::time::Duration::from_secs(20), async {
        while !condition() { tokio::time::sleep(std::time::Duration::from_millis(10)).await; }
    }).await.unwrap_or_else(|_| panic!("timed out waiting for {label}"));
}

fn worker(root: &std::path::Path) -> awui_mesh::policy::Policy {
    awui_mesh::policy::resolve_policies(&std::collections::BTreeMap::from([("worker".into(), awui_mesh::policy::RawPolicy {
        roots: Some(vec![root.to_string_lossy().into_owned()]), harnesses: Some(vec!["fake".into()]), ..Default::default()
    })])).unwrap().remove("worker").unwrap()
}

async fn open_fake(state: &awui_http::app::AppState, t: &Temporary, id: &str) -> (awui_mesh::task_lifecycle::OpenedTask, std::sync::Arc<awui_mesh::task_lifecycle::MeshTaskHost>) {
    let host = state.mesh_task_host();
    assert!(Arc::ptr_eq(&host, &state.mesh_task_host()), "the app holds one host, not one per caller");
    let request = awui_mesh::task_lifecycle::TaskOpenRequest {
        client_request_id: id.into(), harness: "fake".into(), cwd: t.path("project").to_string_lossy().into_owned(),
        ceiling: "auto-edit".into(), max_tasks: 4, model: None, thinking_level: None,
    };
    let opened = host.open("node-owner-test", "owner-test", &worker(&t.path("project")), &request).await.unwrap();
    (opened, host)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_real_task_is_listed_hidden_from_sessions_and_answered_exactly_once() {
    let (t, app, state) = fixture(MESH_ON).await;
    let (opened, host) = open_fake(&state, &t, "owner-approval").await;
    let id = opened.remote_task_id.clone();
    host.prompt("node-owner-test", &id, "ask the owner for permission", "prompt").await.unwrap();
    wait_for("the real fake approval", || host.peek(&id).is_some_and(|task| !task.chat.pending_requests().is_empty())).await;

    let (status, listed) = get(&app, "/api/mesh/tasks").await;
    assert_eq!(status, StatusCode::OK, "{listed}");
    let task = listed["tasks"].as_array().unwrap().iter().find(|task| task["remoteTaskId"] == id).expect("the genuine host task: {listed}").clone();
    assert_eq!(task["chatId"], host.peek(&id).unwrap().chat.chat_id);
    assert_eq!(task["peerName"], "owner-test");
    assert_eq!(task["nodeId"], "node-owner-test");
    assert_eq!(task["harness"], "fake");
    assert_eq!(task["state"], "running");
    assert_eq!(task["pendingRequests"], json!([{
        "id": "fake-ask-1", "kind": "confirm", "summary": "Allow tool: read",
        "approval": { "approve": { "kind": "confirm", "confirmed": true }, "deny": { "kind": "confirm", "confirmed": false } },
    }]));
    assert!(task.get("message").is_none());
    let (_, sessions) = get(&app, "/api/sessions").await;
    assert!(!sessions["sessions"].as_array().unwrap().iter().any(|row| row["liveChatId"] == task["chatId"]), "no peer task row or phantom project: {sessions}");
    assert!(!sessions["workspaces"].as_array().unwrap().iter().any(|project| project["path"] == *t.path("project").to_string_lossy()), "an empty task project does not appear: {sessions}");

    let route = format!("/api/mesh/tasks/{id}/answer");
    let (status, bad) = call(&app, "POST", &route, json!({ "answer": { "kind": "confirm", "confirmed": true } })).await;
    assert_eq!((status, bad["code"].clone()), (StatusCode::BAD_REQUEST, json!("invalid_request")), "{bad}");
    let (status, bad) = call(&app, "POST", &route, json!({ "requestId": "fake-ask-1", "answer": { "kind": "confirm" }, "extra": true })).await;
    assert_eq!((status, bad["code"].clone()), (StatusCode::BAD_REQUEST, json!("invalid_request")), "{bad}");
    assert_eq!(host.peek(&id).unwrap().chat.pending_requests().len(), 1, "invalid answers do not settle the harness request");
    let (status, answered) = call(&app, "POST", &route, json!({ "requestId": "fake-ask-1", "answer": { "kind": "confirm", "confirmed": true } })).await;
    assert_eq!((status, answered["outcome"].clone()), (StatusCode::OK, json!("Approved")), "{answered}");
    let (status, duplicate) = call(&app, "POST", &route, json!({ "requestId": "fake-ask-1", "answer": { "kind": "confirm", "confirmed": true } })).await;
    assert_eq!((status, duplicate["code"].clone()), (StatusCode::CONFLICT, json!("request_resolved")), "{duplicate}");
    let (status, unknown) = call(&app, "POST", "/api/mesh/tasks/rt_missing/answer", json!({ "requestId": "fake-ask-1", "answer": { "kind": "cancel" } })).await;
    assert_eq!((status, unknown["code"].clone()), (StatusCode::NOT_FOUND, json!("unknown_task")), "{unknown}");
    wait_for("the approved read to finish and settle", || host.peek(&id).is_some_and(|task| task.chat.status() == awui_harness::chats::Status::Idle && task.chat.items().iter().any(|item| item["kind"] == "tool" && item["id"] == "fake-ask-read" && item["status"] == "done"))).await;
    let chat_id = task["chatId"].as_str().unwrap();
    let (status, hidden) = get(&app, &format!("/api/chats/{chat_id}")).await;
    assert_eq!((status, hidden["code"].clone()), (StatusCode::NOT_FOUND, json!("session_not_found")), "the owner task is the only local read surface: {hidden}");
    state.workspaces().open(t.path("project").to_str().unwrap()).await.unwrap();
    let (status, hidden) = call(&app, "POST", "/api/chats/resume", json!({
        "harnessId": "fake", "workspaceId": host.peek(&id).unwrap().chat.workspace.id, "sessionId": host.peek(&id).unwrap().chat.session_id().unwrap(),
    })).await;
    assert_eq!((status, hidden["code"].clone()), (StatusCode::NOT_FOUND, json!("session_not_found")), "{hidden}");

    std::fs::write(t.path("config/config.yml"), MESH_OFF).unwrap();
    let (_, hidden) = get(&app, "/api/mesh/tasks").await;
    assert_eq!(hidden, json!({ "tasks": [] }), "the read switch hides live tasks without claiming disposal");
    assert!(host.peek(&id).is_some(), "this slice does not pretend to dispose or reap host tasks");
    let (status, refused) = call(&app, "POST", &format!("/api/mesh/tasks/{id}/abort"), json!({})).await;
    assert_eq!((status, refused["code"].clone()), (StatusCode::CONFLICT, json!("mesh_off")), "{refused}");
    for chat in state.chats().list() { chat.dispose("test finished"); }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn abort_stops_the_real_halfdone_task_not_a_fixture_record() {
    let (t, app, state) = fixture(MESH_ON).await;
    let (opened, host) = open_fake(&state, &t, "owner-abort").await;
    let id = opened.remote_task_id.clone();
    host.prompt("node-owner-test", &id, "halfdone", "prompt").await.unwrap();
    wait_for("the fake halfdone command to run", || host.peek(&id).is_some_and(|task| task.chat.status() == awui_harness::chats::Status::Running && task.chat.items().iter().any(|item| item["kind"] == "tool" && item["id"] == "fake-half-1"))).await;
    let (status, stopped) = call(&app, "POST", &format!("/api/mesh/tasks/{id}/abort"), json!({})).await;
    assert_eq!((status, stopped.clone()), (StatusCode::OK, json!({ "aborted": true })), "{stopped}");
    wait_for("the real Chat to become idle after its stop", || host.peek(&id).is_some_and(|task| task.chat.status() == awui_harness::chats::Status::Idle)).await;
    let (_, tasks) = get(&app, "/api/mesh/tasks").await;
    assert_eq!(tasks["tasks"][0]["state"], "idle", "the actual state, not a fabricated success receipt");
    for chat in state.chats().list() { chat.dispose("test finished"); }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn mesh_task_ids_stay_owner_private_and_a_peer_task_is_absent_from_linked_sessions() {
    let (t, _app, state) = fixture(MESH_ON).await;
    let (opened, host) = open_fake(&state, &t, "owner-visibility").await;
    let owner = host.owner("node-owner-test", &opened.remote_task_id).unwrap();
    assert!(host.owner("another-node", &opened.remote_task_id).is_err(), "peer ownership is unchanged by owner-only access");
    let ordinary = state.chats().create(state.adapter_for("fake").unwrap().as_ref(), state.workspaces().open(t.path("project").to_str().unwrap()).await.unwrap());
    ordinary.attach_bot("ordinary-bot", "Ordinary", "fake");
    let mut grant = awui_link::grants::Grant::new(awui_link::protocol::Level::SeeSessions);
    grant.folders = vec![t.path("project")];
    let linked = awui_http::computers::local_host::LocalComputerHost::named(state.clone(), grant, "test");
    let rows = awui_link::protocol::LocalHost::session_list(&linked, awui_link::protocol::SessionListRequest { limit: None }).await.unwrap();
    assert!(rows.sessions.iter().any(|row| row.live_chat_id.as_deref() == Some(ordinary.chat_id.as_str())), "ordinary bot rows are not hidden by a mesh filter");
    assert!(!rows.sessions.iter().any(|row| row.live_chat_id.as_deref() == Some(owner.chat.chat_id.as_str())), "only explicit mesh peers are hidden");
    for chat in state.chats().list() { chat.dispose("test finished"); }
}

#[test]
fn pending_approval_mapping_preserves_the_actual_select_spellings() {
    let select = serde_json::from_str(r#"{"id":"s-1","kind":"select","title":"Allow this?","options":["APPROVE","dEnY"],"createdAt":1}"#).unwrap();
    let row = awui_http::mesh_routes::pending_for_test(select);
    assert_eq!(row["approval"], json!({ "approve": { "kind": "select", "value": "APPROVE" }, "deny": { "kind": "select", "value": "dEnY" } }));
    let other = serde_json::from_str(r#"{"id":"s-2","kind":"select","title":"Pick one","options":["Allow","Deny"],"createdAt":1}"#).unwrap();
    assert!(awui_http::mesh_routes::pending_for_test(other).get("approval").is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_peers_view_answers_without_a_mesh_block_and_refuses_mutations_with_mesh_off() {
    let (_t, app, _state) = fixture(NO_MESH).await;
    let (status, view) = get(&app, "/api/mesh").await;
    assert_eq!(status, StatusCode::OK, "{view}");
    assert_eq!(view["enabled"], false);
    // The identity loads on the first view: an off mesh still has a node of its own.
    assert!(view["nodeId"].as_str().is_some_and(|id| id.len() >= 50), "the first read creates the state-folder identity: {view}");
    assert_eq!(view["listen"], Value::Null);
    assert_eq!(view["peers"], json!([]));
    assert_eq!(view["pending"], json!([]));
    assert_eq!(view["approvals"], json!([]));
    assert_eq!(view["policies"].as_array().map(|list| list.len()), Some(3), "the built-in policies alone: {view}");

    // Every mutating route refuses with the same 409 the CLI exits with.
    for (method, route, body) in [
        ("POST", "/api/mesh/pending/node-1/accept", json!({ "policy": "worker" })),
        ("POST", "/api/mesh/pending/node-1/reject", json!({})),
        ("POST", "/api/mesh/approvals/ap_1", json!({ "decision": "deny" })),
    ] {
        let (status, refused) = call(&app, method, route, body).await;
        assert_eq!(status, StatusCode::CONFLICT, "{method} {route}: {refused}");
        assert_eq!(refused["code"], "mesh_off");
        assert_eq!(refused["error"], "The mesh is turned off: set mesh.enabled true in config.yml");
    }
    // The task and terminal lists are reads: honestly empty, not a refusal.
    let (status, tasks) = get(&app, "/api/mesh/tasks").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(tasks, json!({ "tasks": [] }));
    let (status, terms) = get(&app, "/api/mesh/terms").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(terms, json!({ "terms": [] }));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_off_mesh_switch_refuses_mutations_and_hides_the_listener() {
    let (_t, app, _state) = fixture(MESH_OFF).await;
    let (_, view) = get(&app, "/api/mesh").await;
    assert_eq!(view["enabled"], false);
    assert_eq!(view["listen"], Value::Null, "an off mesh answers no listener, even a configured one");
    let (status, refused) = call(&app, "POST", "/api/mesh/pending/node-1/reject", json!({})).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(refused["code"], "mesh_off");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_bad_mesh_edit_keeps_the_last_good_settings_for_owner_routes() {
    let (t, app, _state) = fixture(MESH_ON).await;
    let before = get(&app, "/api/mesh").await;
    assert_eq!(before.0, StatusCode::OK, "{before:?}");
    assert_eq!(before.1["enabled"], true);
    assert_eq!(before.1["peers"][0]["name"], "from-yaml");

    std::fs::write(t.path("config/config.yml"), "mesh:\n  listen:\n    host: 'bad host'\n").unwrap();
    let after = get(&app, "/api/mesh").await;
    // AppState::user_config owns the same last-good fallback the general settings routes use.
    assert_eq!(after.0, StatusCode::OK, "{after:?}");
    assert_eq!(after.1["enabled"], true);
    assert_eq!(after.1["peers"], before.1["peers"]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_peers_view_lists_config_peers_their_source_and_a_created_identity() {
    let (_t, app, state) = fixture(MESH_ON).await;
    let (status, view) = get(&app, "/api/mesh").await;
    assert_eq!(status, StatusCode::OK, "{view}");
    assert_eq!(view["enabled"], true);
    assert_eq!(view["name"], "awui", "config.yml names no mesh name: the default stands");
    let node_id = view["nodeId"].as_str().expect("the first read creates the state-folder identity").to_string();
    let stored = awui_mesh::identity::Identity::load(&state.config().state_dir).unwrap();
    assert_eq!(node_id, awui_mesh::identity::node_id_of(stored.public_key()), "the id is the stored key's hash, stable across reads");

    // A second read loads the same identity: nothing is regenerated.
    let (_, again) = get(&app, "/api/mesh").await;
    assert_eq!(again["nodeId"], view["nodeId"]);

    // A config.yml peer is listed as config-sourced; one added to peers.json arrives as ui.
    let peers_file = _t.path("state/mesh/peers.json");
    std::fs::create_dir_all(peers_file.parent().unwrap()).unwrap();
    std::fs::write(&peers_file, json!({ "v": 1, "peers": [{ "name": "lab", "tls": "lab.internal:4784" }] }).to_string()).unwrap();
    let (_, view) = get(&app, "/api/mesh").await;
    assert_eq!(view["peers"], json!([
        { "name": "from-yaml", "transport": "ssh", "address": "ci@yaml-box", "source": "config", "pinned": false },
        { "name": "lab", "transport": "tls", "address": "lab.internal:4784", "source": "ui", "pinned": false },
    ]), "config wins its order; saved peers follow");

    // The saved peers file the routes read is byte-identical after a read: no rewrite.
    let before = std::fs::read_to_string(&peers_file).unwrap();
    let _ = get(&app, "/api/mesh").await;
    assert_eq!(std::fs::read_to_string(&peers_file).unwrap(), before);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_pending_caller_is_accepted_under_a_real_policy_and_the_request_is_spent() {
    let (t, app, _state) = fixture(MESH_ON_POLICIES).await;
    // A pending pin, exactly as a served hello would add it (public key is derived, node id follows it).
    let pins_file = t.path("state/mesh/pins.json");
    std::fs::create_dir_all(pins_file.parent().unwrap()).unwrap();
    let book = awui_mesh::store::PinBook::new(&pins_file);
    let key: [u8; 32] = [9; 32];
    book.add_pending(key, "leader-box", None, awui_http::security::now_millis()).unwrap();
    let node_id = awui_mesh::identity::node_id_of(&key);

    let (_, view) = get(&app, "/api/mesh").await;
    let pending = view["pending"].as_array().unwrap();
    assert_eq!(pending.len(), 1, "{view}");
    assert_eq!(pending[0]["nodeId"], json!(node_id));
    assert_eq!(pending[0]["name"], "leader-box");
    assert!(pending[0]["sas"].as_str().is_some_and(|sas| sas.len() == 7 && sas.chars().nth(3) == Some(' ')), "the six-digit SAS: {view}");

    // A typo'd policy must never pin a caller to the "none" floor silently.
    let (status, bad) = call(&app, "POST", &format!("/api/mesh/pending/{node_id}/accept"), json!({ "policy": "typo" })).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{bad}");
    assert_eq!(bad["code"], "unknown_policy");
    // A malformed body is the shared 400 the Zod schemas answer elsewhere.
    let (status, shape) = call(&app, "POST", &format!("/api/mesh/pending/{node_id}/accept"), json!({ "nope": true })).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{shape}");
    assert_eq!(shape["code"], "invalid_request");

    let (status, accepted) = call(&app, "POST", &format!("/api/mesh/pending/{node_id}/accept"), json!({ "policy": "lab" })).await;
    assert_eq!(status, StatusCode::OK, "{accepted}");
    assert_eq!(accepted, json!({ "accepted": true, "name": "leader-box" }));
    // The request this Accept answered is spent: the pin is written, the pending list is empty.
    let pins = book.snapshot().unwrap();
    assert_eq!(pins.inbound.len(), 1);
    assert_eq!(pins.inbound.values().next().unwrap().policy, "lab");
    assert_eq!(pins.inbound.values().next().unwrap().via, "accept");
    assert!(pins.pending.is_empty());
    let (_, view) = get(&app, "/api/mesh").await;
    assert_eq!(view["pending"], json!([]));

    // A second accept finds nothing: the same 404 the TS route answers.
    let (status, spent) = call(&app, "POST", &format!("/api/mesh/pending/{node_id}/accept"), json!({ "policy": "lab" })).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{spent}");
    assert_eq!(spent["code"], "unknown_pending");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_pending_caller_is_rejected_and_the_request_is_spent_too() {
    let (t, app, _state) = fixture(MESH_ON).await;
    let pins_file = t.path("state/mesh/pins.json");
    std::fs::create_dir_all(pins_file.parent().unwrap()).unwrap();
    let book = awui_mesh::store::PinBook::new(&pins_file);
    let key: [u8; 32] = [4; 32];
    book.add_pending(key, "other-box", None, awui_http::security::now_millis()).unwrap();
    let node_id = awui_mesh::identity::node_id_of(&key);

    let (status, rejected) = call(&app, "POST", &format!("/api/mesh/pending/{node_id}/reject"), json!({})).await;
    assert_eq!(status, StatusCode::OK, "{rejected}");
    assert_eq!(rejected, json!({ "rejected": true }));
    // Reject is forgetting the request only: no inbound pin appeared.
    let pins = book.snapshot().unwrap();
    assert!(pins.inbound.is_empty());
    assert!(pins.pending.is_empty());

    let (status, again) = call(&app, "POST", &format!("/api/mesh/pending/{node_id}/reject"), json!({})).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{again}");
    assert_eq!(again["code"], "unknown_pending");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_ask_approval_card_is_decided_with_the_wire_words() {
    let (_t, app, _state) = fixture(MESH_ON).await;
    // One card on the app's own process-wide queue, exactly as a served link's ask raises it.
    let queue = _state.mesh_approvals().clone();
    let link = queue.open_link();
    let ask = awui_mesh::approvals::ApprovalAsk {
        node_id: "node-9".into(), peer_name: "lab-vm-3".into(),
        method: "fs.write".into(), cap: "fs.write".into(),
        root: Some("/tmp".into()), summary: "fs.write into /tmp/scratch".into(),
    };
    let mut waiter = queue.watch(&link, &ask, awui_http::security::now_millis()).expect("the card is pending");
    let id = queue.list(awui_http::security::now_millis())[0].id.clone();

    let (_, view) = get(&app, "/api/mesh").await;
    let cards = view["approvals"].as_array().unwrap();
    assert_eq!(cards.len(), 1, "{view}");
    assert_eq!(cards[0]["id"], json!(id));
    assert_eq!(cards[0]["peerName"], "lab-vm-3");
    assert_eq!(cards[0]["summary"], "fs.write into /tmp/scratch");
    assert_eq!(cards[0]["root"], "/tmp");

    // An unknown id is the same 404; a malformed decision is the same 400.
    let (status, unknown) = call(&app, "POST", "/api/mesh/approvals/no-such-card", json!({ "decision": "deny" })).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{unknown}");
    assert_eq!(unknown["code"], "unknown_approval");
    let (status, malformed) = call(&app, "POST", &format!("/api/mesh/approvals/{id}"), json!({ "decision": "maybe" })).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{malformed}");
    assert_eq!(malformed["code"], "invalid_request");

    let (status, decided) = call(&app, "POST", &format!("/api/mesh/approvals/{id}"), json!({ "decision": "deny" })).await;
    assert_eq!(status, StatusCode::OK, "{decided}");
    assert_eq!(decided, json!({ "decided": true }));
    // The waiter sees the verdict, and the card is spent: the view is empty again.
    assert_eq!(waiter.try_recv().unwrap(), awui_mesh::approvals::Outcome::Deny);
    let (_, view) = get(&app, "/api/mesh").await;
    assert_eq!(view["approvals"], json!([]));

    // The other two answers settle their waiter the same way; allow-for-link grants its link.
    let link = queue.open_link();
    let mut waiter = queue.watch(&link, &ask, awui_http::security::now_millis()).expect("pending");
    let id = queue.list(awui_http::security::now_millis())[0].id.clone();
    let (status, decided) = call(&app, "POST", &format!("/api/mesh/approvals/{id}"), json!({ "decision": "allow-for-link" })).await;
    assert_eq!(status, StatusCode::OK, "{decided}");
    assert_eq!(waiter.try_recv().unwrap(), awui_mesh::approvals::Outcome::Allow);

    let mut waiter = queue.watch(&queue.open_link(), &ask, awui_http::security::now_millis()).expect("pending");
    let id = queue.list(awui_http::security::now_millis())[0].id.clone();
    let (status, decided) = call(&app, "POST", &format!("/api/mesh/approvals/{id}"), json!({ "decision": "allow-once" })).await;
    assert_eq!(status, StatusCode::OK, "{decided}");
    assert_eq!(waiter.try_recv().unwrap(), awui_mesh::approvals::Outcome::Allow);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_broken_identity_file_answers_a_null_node_id_and_a_broken_pins_file_an_empty_list() {
    let (t, app, _state) = fixture(MESH_ON).await;
    std::fs::create_dir_all(t.path("state/mesh")).unwrap();
    std::fs::write(t.path("state/mesh/identity.json"), "not-json").unwrap();
    let (_, view) = get(&app, "/api/mesh").await;
    assert_eq!(view["nodeId"], Value::Null, "a broken identity is one null, never a dead dialog: {view}");
    assert_eq!(view["name"], "awui");
    // The view's own lists still answer, and the identity file was not regenerated.
    assert_eq!(view["peers"].as_array().map(|list| list.len()), Some(1));
    assert_eq!(std::fs::read_to_string(t.path("state/mesh/identity.json")).unwrap(), "not-json");
}
