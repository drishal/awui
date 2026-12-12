#![cfg(unix)]
//! Real Unix mesh daemon verification: an OS-bound HTTP owner and signed same-UID attach links.
//! Identity files, settings and deterministic fake chats never leave one disposable state root.
use std::{path::PathBuf, sync::{Arc, Mutex}, time::Duration};

use awui_core::config::{Env, load_config};
use awui_harness::chats::Status;
use awui_mesh::{identity::Identity, serve::ForcedPeer, store::PinBook};
use awui_serve::{Server, serve};
use serde_json::{Value, json};

struct Fixture {
    root: PathBuf,
    socket: PathBuf,
    server: Option<Server>,
    client: Identity,
    peer_name: &'static str,
    events: Arc<Mutex<Vec<Value>>>,
}
impl Drop for Fixture {
    fn drop(&mut self) {
        if let Some(server) = &self.server { server.shutdown(); }
        let _ = std::fs::remove_dir_all(&self.root);
    }
}
impl Fixture {
    async fn start(peer_name: &'static str) -> Self {
        let root = std::env::temp_dir().join(format!("awui-mesh-daemon-{}-{}", std::process::id(), rand::random::<u64>()));
        for dir in ["home", "state", "project", "config"] { std::fs::create_dir_all(root.join(dir)).unwrap(); }
        let socket = root.join("state/attach.socket");
        write_config(&root, true);
        let client = Identity::generate();
        PinBook::new(root.join("state/mesh/pins.json")).set_inbound(*client.public_key(), peer_name, "worker", "accept", 1).unwrap();
        let env = Env::from_pairs(&[
            ("HOST", "127.0.0.1"), ("PORT", "0"),
            ("HOME", root.join("home").to_str().unwrap()),
            ("AWUI_CONFIG_DIR", root.join("config").to_str().unwrap()),
            ("AWUI_STATE_DIR", root.join("state").to_str().unwrap()),
            ("WORKSPACE_ROOTS", root.join("project").to_str().unwrap()),
            ("AWUI_HARNESSES", "fake"), ("AWUI_FAKE_DELAY_MS", "0"), ("AWUI_HERDR", "0"),
            ("AWUI_MESH_SOCKET", socket.to_str().unwrap()),
        ]);
        let settings = awui_http::mesh_config::read_user_config(Some(&root.join("config"))).unwrap();
        let server = serve(load_config(&env, settings.as_ref().map(|read| &read.config)).unwrap(), settings, env).await.unwrap();
        let server_identity = Identity::load_or_create(&root.join("state")).unwrap();
        PinBook::new(root.join("state/mesh/pins.json")).set_outbound(peer_name, *server_identity.public_key(), 1).unwrap();
        assert!(server.mesh_runtime().is_some());
        Self { root, socket, server: Some(server), client, peer_name, events: Arc::new(Mutex::new(Vec::new())) }
    }

    fn server(&self) -> &Server { self.server.as_ref().unwrap() }
    fn host(&self) -> Arc<awui_mesh::task_lifecycle::MeshTaskHost> { self.server().app_state().mesh_task_host() }
    fn open(&self, id: &str, cwd: impl Into<String>) -> Value { json!({ "clientRequestId": id, "harness": "fake", "cwd": cwd.into(), "hops": 0 }) }
    fn prompt(&self, id: &str, text: &str) -> Value { json!({"remoteTaskId":id,"text":text,"mode":"prompt"}) }

    async fn attach(&self, forced: Option<ForcedPeer>) -> awui_mesh::rpc::StreamPeer {
        let server = Identity::load(&self.root.join("state")).unwrap();
        let events = self.events.clone();
        self.server().mesh_runtime().unwrap().refresh().await;
        let attached = awui_http::mesh_runtime::serve_stdio_timeout(&self.socket, forced, &self.client, self.peer_name, server.public_key(), move |method, params| {
            if method == "task.event" { events.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(params); }
        }).await.unwrap();
        assert!(attached.outcome.paired);
        assert_eq!(attached.outcome.policy, "worker");
        attached.peer
    }
    async fn shutdown(mut self) {
        let server = self.server.take().unwrap();
        server.shutdown();
        tokio::time::timeout(Duration::from_secs(10), server).await.unwrap().unwrap();
    }
}
fn write_config(root: &std::path::Path, enabled: bool) {
    std::fs::write(root.join("config/config.yml"), format!("mesh:\n  enabled: {enabled}\n  policies:\n    worker:\n      roots: ['{}']\n      harnesses: ['fake']\n", root.join("project").display())).unwrap();
}
async fn until(label: &str, condition: impl FnMut() -> bool) {
    let mut condition = condition;
    tokio::time::timeout(Duration::from_secs(10), async move {
        while !condition() { tokio::time::sleep(Duration::from_millis(10)).await; }
    }).await.unwrap_or_else(|_| panic!("timed out waiting for {label}"));
}
fn task_settled(host: &awui_mesh::task_lifecycle::MeshTaskHost, node: &str, id: &str) -> bool {
    host.recording(node, id).is_ok_and(|recording| recording.events.iter().any(|event| matches!(event.event, awui_harness::types::HarnessEvent::Settled)))
}
async fn http(server: &Server, method: &str, path: &str, body: Option<Value>) -> (u16, Value) {
    let url = format!("http://{}{}", server.local_addr(), path);
    let method = method.to_string();
    let body = body.map(|body| body.to_string());
    tokio::time::timeout(Duration::from_secs(10), tokio::task::spawn_blocking(move || {
        let agent: ureq::Agent = ureq::Agent::config_builder().http_status_as_error(false).timeout_global(Some(Duration::from_secs(5))).build().into();
        let answer = match method.as_str() {
            "POST" => agent.post(&url).header("Content-Type", "application/json").send(body.unwrap_or_else(|| "{}".into())),
            "GET" => agent.get(&url).call(),
            _ => unreachable!(),
        }.unwrap();
        let status = answer.status().as_u16();
        let text = answer.into_body().read_to_string().unwrap();
        (status, serde_json::from_str(&text).unwrap_or_else(|_| json!({"raw":text})))
    })).await.unwrap().unwrap()
}
fn requested_path(fixture: &Fixture, kind: &str) -> String {
    match kind {
        "relative" => "relative-project".to_string(),
        "parent" => format!("{}/../project", fixture.root.join("project").display()),
        "percent" => "~/folder-with-percent-%2e%2e-and-spaces/project".into(),
        "symlink" => {
            let outside = fixture.root.join("project/outside-link");
            std::fs::create_dir_all(fixture.root.join("outside")).unwrap();
            std::os::unix::fs::symlink(fixture.root.join("outside"), &outside).unwrap();
            outside.to_string_lossy().into_owned()
        },
        _ => fixture.root.join("project").to_string_lossy().into_owned(),
    }
}
async fn open_task(peer: &awui_mesh::rpc::StreamPeer, fixture: &Fixture, request_id: &str) -> String {
    let opened = tokio::time::timeout(Duration::from_secs(10), peer.request("task.open", fixture.open(request_id, fixture.root.join("project").to_string_lossy()))).await.unwrap().unwrap();
    assert!(opened["remoteTaskId"].as_str().is_some_and(|id| id.starts_with("rt_")));
    opened["remoteTaskId"].as_str().unwrap().into()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn signed_tasks_replay_owner_answers_and_shutdown_cleans_everything() {
    let fixture = Fixture::start("public-client").await;
    let server_key = *Identity::load(&fixture.root.join("state")).unwrap().public_key();
    let attachment = awui_http::mesh_runtime::serve_stdio_timeout(&fixture.socket, None, &fixture.client, "ordinary-null", &server_key, |_, _|{}).await.unwrap();
    assert!(attachment.outcome.paired, "the trusted public key pairs in ordinary, non-forced mode");
    assert_eq!(attachment.peer.request("peer.ping", json!({})).await.unwrap(), json!({}));
    let unexpected = attachment.peer.request("task.open", fixture.open("ordinary-no-child", fixture.root.join("project").to_string_lossy())).await.unwrap();
    let task = fixture.host().peek(unexpected["remoteTaskId"].as_str().unwrap()).unwrap();
    assert_eq!(task.peer_name, "ordinary-null");
    attachment.peer.close("closing ordinary null attachment");
    let peer = fixture.attach(None).await;
    assert_eq!(peer.request("peer.ping", json!({})).await.unwrap(), json!({}));
    assert_eq!(peer.request("peer.info", json!({})).await.unwrap()["harnesses"], json!(["fake"]));
    let node = fixture.client.node_id();
    let baseline = fixture.server().app_state().chats().list().len();
    assert_eq!(baseline, 1, "one genuine ordinary task exists before forbidden attempts");
    for request_id in ["relative", "parent", "percent", "symlink", "harness"] {
        let mut request = fixture.open(request_id, requested_path(&fixture, request_id));
        if request_id == "harness" { request["harness"] = json!("pi"); }
        let error = peer.request("task.open", request).await.unwrap_err();
        assert!(matches!(error.code(), "denied" | "not_found"), "{request_id}: {error:?}");
        assert_eq!(fixture.server().app_state().chats().list().len(), baseline, "{request_id} launched a child");
    }

    let id = open_task(&peer, &fixture, "idempotent_retry").await;
    let retried = peer.request("task.open", fixture.open("idempotent_retry", fixture.root.join("project").to_string_lossy())).await.unwrap();
    assert_eq!(retried["remoteTaskId"], id);
    assert!(retried["nativeId"].is_string(), "the fake reports a real native id");
    assert_eq!(retried["config"]["permissionMode"], "acceptEdits");
    peer.request("task.prompt", fixture.prompt(&id, "use the tool now")).await.unwrap();
    until("real Settled and idle", || task_settled(&fixture.host(), &node, &id) && fixture.host().peek(&id).is_some_and(|task| task.chat.status() == Status::Idle)).await;
    let last = fixture.host().list(&node).iter().find(|task| task.remote_task_id == id).unwrap().last_seq;
    assert!(last > 0);
    let attached = peer.request("task.attach", json!({"remoteTaskId":id,"afterSeq":0})).await.unwrap();
    assert_eq!(attached["state"], "idle");
    let recorded = fixture.host().recording(&node, &id).unwrap();
    let expected = recorded.payload_json(&id).unwrap();
    until("full recorded replay", || fixture.events.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len() >= expected.len()).await;
    {
        let events = fixture.events.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        assert_eq!(&events[..expected.len()], expected, "the task's authoritative replay reaches the wire verbatim once");
    }
    assert!(expected.iter().any(|event| event["event"]["type"] == "tool_end" && event["event"]["output"] == "# Fake README\nhello"));
    peer.request("task.attach", json!({"remoteTaskId":id,"afterSeq":last})).await.unwrap();
    let tasks = peer.request("task.list", json!({})).await.unwrap();
    assert_eq!(tasks.as_array().unwrap().len(), 2);
    assert_eq!(tasks.as_array().unwrap().iter().find(|task| task["remoteTaskId"] == id).map(|task| &task["harness"]), Some(&json!("fake")));
    assert_eq!(tasks.as_array().unwrap().iter().find(|task| task["remoteTaskId"] == id).unwrap()["lastSeq"], last);
    assert_eq!(fixture.server().app_state().chats().list().len(), 2, "all refusals created no child; the two actual opens remain");

    // A local owner sees the same peer task queue and its actual fake approval.
    let approval_id = open_task(&peer, &fixture, "owner_approval").await;
    peer.request("task.prompt", fixture.prompt(&approval_id, "prompt ask for approval")).await.unwrap();
    until("pending approval", || fixture.host().peek(&approval_id).is_some_and(|task| !task.chat.pending_requests().is_empty())).await;
    let (status, listed) = http(fixture.server(), "GET", "/api/mesh/tasks", None).await;
    assert_eq!(status, 200, "{listed}");
    assert_eq!(listed["tasks"].as_array().unwrap().iter().map(|task| task["peerName"].as_str().unwrap()).collect::<std::collections::BTreeSet<_>>().len(), 2);
    let owner_task = listed["tasks"].as_array().unwrap().iter().find(|task| task["remoteTaskId"] == approval_id).unwrap();
    assert_eq!(owner_task["peerName"], fixture.peer_name);
    assert!(listed["tasks"].as_array().unwrap().iter().any(|task| task["peerName"] == "ordinary-null"));
    assert_eq!(owner_task["pendingRequests"][0]["id"], "fake-ask-1");
    let response = http(fixture.server(), "POST", &format!("/api/mesh/tasks/{approval_id}/answer"), Some(json!({"requestId":"fake-ask-1","answer":{"kind":"confirm","confirmed":true}}))).await;
    assert_eq!(response.0, 200, "{response:?}");
    assert_eq!(response.1["outcome"], "Approved");
    let duplicate = http(fixture.server(), "POST", &format!("/api/mesh/tasks/{approval_id}/answer"), Some(json!({"requestId":"fake-ask-1","answer":{"kind":"confirm","confirmed":true}}))).await;
    assert_eq!(duplicate.0, 409);
    until("approved fake settles", || fixture.host().peek(&approval_id).is_some_and(|task| task.chat.status() == Status::Idle)).await;

    // A half-finished fake command is really running before the owner's Abort reaches it.
    let abort_id = open_task(&peer, &fixture, "abort_halfdone").await;
    peer.request("task.prompt", fixture.prompt(&abort_id, "halfdone approval abort")).await.unwrap();
    until("halfdone running tool", || fixture.host().peek(&abort_id).is_some_and(|task| task.chat.status() == Status::Running && task.chat.items().iter().any(|item| item["id"] == "fake-half-1"))).await;
    let aborted = http(fixture.server(), "POST", &format!("/api/mesh/tasks/{abort_id}/abort"), Some(json!({}))).await;
    assert_eq!(aborted.1["aborted"], true);
    until("aborted fake settles", || fixture.host().peek(&abort_id).is_some_and(|task| task.chat.status() == Status::Idle)).await;
    let tasks = peer.request("task.list", json!({})).await.unwrap();
    let ids = tasks.as_array().unwrap().iter().filter_map(|task| task["remoteTaskId"].as_str()).collect::<std::collections::BTreeSet<_>>();
    for expected in [&id, &approval_id, &abort_id] { assert!(ids.contains(expected.as_str())); }
    for task in tasks.as_array().unwrap().iter().filter(|task| task["remoteTaskId"] == abort_id) { assert_eq!(task["state"], "idle"); }

    let mut close_observer = peer;
    let closed = tokio::spawn(async move { close_observer.closed().await });
    write_config(&fixture.root, false);
    fixture.server().mesh_runtime().unwrap().refresh().await;
    tokio::time::timeout(Duration::from_secs(10), closed).await.unwrap().unwrap();
    assert!(fixture.host().list_all().is_empty(), "refresh disposed every peer-owned chat");
    assert!(!fixture.socket.exists(), "config-off closes the real Unix listener");
    write_config(&fixture.root, true);
    until("two-second config refresh", || fixture.socket.exists()).await;

    let listener = fixture.socket.clone();
    let endpoint = fixture.root.join("state/server.json");
    let host = fixture.host();
    fixture.shutdown().await;
    assert!(!listener.exists());
    assert!(!endpoint.exists());
    assert!(host.list_all().is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_signed_forced_local_handshake_owns_its_first_tofu_pin() {
    let fixture = Fixture::start("unknown-client").await;
    let server_key = *Identity::load(&fixture.root.join("state")).unwrap().public_key();
    let attachment = awui_http::mesh_runtime::serve_stdio_timeout(&fixture.socket, Some(ForcedPeer { policy: "worker".into(), peer: fixture.peer_name.to_string() }), &fixture.client, "not-the-pinned-name", &server_key, |_, _|{}).await.unwrap();
    assert!(attachment.outcome.paired, "the signed forced-local command supplies its named policy");
    assert_eq!(attachment.outcome.policy, "worker");
    assert_eq!(attachment.peer.request("task.list", serde_json::json!({})).await.unwrap(), serde_json::json!([]));
    let wrong = Identity::generate();
    let result = awui_http::mesh_runtime::serve_stdio_timeout(&fixture.socket, Some(ForcedPeer { policy: "worker".into(), peer: fixture.peer_name.to_string() }), &wrong, "not-the-pinned-name", &server_key, |_, _|{}).await.unwrap();
    assert!(!result.outcome.paired, "forced TOFU never lets another key take the stored peer name");
    assert!(fixture.server().app_state().chats().list().is_empty(), "listing an empty task owner starts no child");
    let kept = awui_mesh::store::PinBook::new(fixture.root.join("state/mesh/pins.json")).snapshot().unwrap();
    assert_eq!(kept.inbound.len(), 1, "a rejected second key may create pending evidence, not another accepted pin");
    assert_eq!(kept.inbound.values().next().unwrap().public_key, awui_mesh::store::public_key_of(fixture.client.public_key()));
    let endpoint = fixture.root.join("state/server.json");
    let socket = fixture.socket.clone();
    let host = fixture.host();
    fixture.shutdown().await;
    assert!(!socket.exists(), "server shutdown removed the mesh socket");
    assert!(!endpoint.exists(), "server shutdown removed server.json");
    assert!(host.list_all().is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_default_enabled_mesh_keeps_builtin_worker_defaults_and_refuses_unrooted_work() {
    let fixture = Fixture::start("default-worker").await;
    std::fs::write(fixture.root.join("config/config.yml"), "mesh:\n  enabled: true\n").unwrap();
    let peer = fixture.attach(None).await;
    let info = peer.request("peer.info", json!({})).await.unwrap();
    assert_eq!(info["harnesses"], json!([]), "fake is not a default production harness; pi, claude and codex are unavailable in this isolated process");
    assert_eq!(info["roots"], json!([]));
    assert_eq!(info["ceiling"], json!("auto-edit"));
    assert_eq!(info["caps"]["allow"], json!(["discover", "task.run", "task.approve", "fs.read"]));
    assert_eq!(info["caps"]["ask"], json!(["fs.write", "term.open"]));
    for request in [
        fixture.open("default-fake-not-allowed", fixture.root.join("project").to_string_lossy()),
        { let mut request = fixture.open("default-workspace-not-granted", fixture.root.join("project").to_string_lossy()); request["harness"] = json!("pi"); request },
    ] {
        assert_eq!(peer.request("task.open", request).await.unwrap_err().code(), "denied");
    }
    assert!(fixture.server().app_state().chats().list().is_empty(), "a built-in policy cannot create a child beyond its own roots and harness allowlist");
    fixture.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn shutdown_disposes_an_unprompted_task_and_closes_its_link() {
    let fixture = Fixture::start("without-prompt").await;
    let mut peer = fixture.attach(None).await;
    let id = open_task(&peer, &fixture, "unprompted-open").await;
    assert!(fixture.host().peek(&id).is_some());
    assert_eq!(fixture.server().app_state().chats().list().len(), 1);
    let closing = tokio::spawn(async move { peer.closed().await });
    let socket = fixture.socket.clone();
    let runtime = fixture.server().mesh_runtime().unwrap().clone();
    let host = fixture.host();
    let chats = fixture.server().app_state().chats().clone();
    let node = fixture.client.node_id();
    let policy = awui_mesh::policy::resolve_policies(&Default::default()).unwrap()["worker"].clone();
    let closed_request = awui_mesh::task_lifecycle::TaskOpenRequest { client_request_id: "closed-open".into(), harness: "fake".into(), cwd: fixture.root.join("project").to_string_lossy().into_owned(), ceiling: "default".into(), max_tasks: 4, model: None, thinking_level: None };
    fixture.shutdown().await;
    tokio::time::timeout(Duration::from_secs(10), closing).await.unwrap().unwrap();
    assert!(!socket.exists());
    assert!(host.list_all().is_empty());
    assert!(chats.list().is_empty());
    runtime.refresh().await;
    assert!(!socket.exists(), "a stopped runtime cannot re-enable itself");
    assert_eq!(host.open(&node, "closed", &policy, &closed_request).await.unwrap_err().code(), "mesh_off");
}
