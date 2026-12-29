//! The normalizer's real app wiring, with a transport that never opens a socket.
//! It checks the route's complete response shape and a settled call's late item patch.

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::{Arc, Mutex};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use awui_core::config::{Env, load_config};
use awui_core::workspaces::Workspaces;
use awui_harness::fake::FakeAdapter;
use awui_harness::normalizer::service::{NormalizerTransport, TransportError, TransportRequest, TransportResponse};
use awui_http::app::{AppOptions, build_app};
use awui_http::boards::Board;
use awui_http::invites::{InviteStore, invites_file_of};
use serde_json::{Value, json};

#[derive(Default)]
struct Stub {
    calls: AtomicUsize,
    requests: Mutex<Vec<(BTreeMap<String, String>, String)>>,
}

impl NormalizerTransport for Stub {
    fn post<'a>(&'a self, request: TransportRequest) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<TransportResponse, TransportError>> + Send + 'a>> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.requests.lock().unwrap().push((request.headers, request.body));
        Box::pin(async move {
            Ok(TransportResponse {
                status: 200,
                body: json!({
                    "model":"typesafe/jev-1.14.0",
                    "answers": {
                        "show_test_card":{"type":"noul","noul":0.9},
                        "kind":{"type":"choice","choice":"test","confidence":0.91,"probabilities":{"test":0.94,"command":0.04,"other":0.02}}
                    },
                    "usage":{"input_tokens":900,"output_tokens":10}
                }).to_string(),
            })
        })
    }
}

struct TestServer {
    root: std::path::PathBuf,
    base: String,
    handle: tokio::task::JoinHandle<()>,
}

impl TestServer {
    async fn start(name: &str, stub: Arc<Stub>) -> Self {
        Self::start_with_settings(name, true, stub).await
    }

    async fn start_with_settings(name: &str, with_settings: bool, stub: Arc<Stub>) -> Self {
        let root = std::env::temp_dir().join(format!("awui-normalizer-http-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("settings")).unwrap();
        std::fs::create_dir_all(root.join("state")).unwrap();
        std::fs::create_dir_all(root.join("home")).unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let settings_dir = if with_settings { root.join("settings").to_str().unwrap().to_string() } else { String::new() };
        let env = Env::from_pairs(&[
            ("HOST", "127.0.0.1"),
            ("PORT", &address.port().to_string()),
            ("HOME", root.join("home").to_str().unwrap()),
            ("AWUI_CONFIG_DIR", &settings_dir),
            ("AWUI_STATE_DIR", root.join("state").to_str().unwrap()),
            ("WORKSPACE_ROOTS", root.join("home").to_str().unwrap()),
            ("AWUI_HARNESSES", "fake"),
            ("AWUI_HERDR", "0"),
            ("AWUI_UI_TEST", "1"),
        ]);
        let config = load_config(&env, None).unwrap();
        let chats = Arc::new(awui_harness::chats::Chats::new());
        chats.set_self();
        let adapter: Arc<dyn awui_harness::types::Adapter> = Arc::new(FakeAdapter::new(None, None));
        let (workspaces, warnings) = Workspaces::create(&[root.join("home")], root.join("home")).await;
        assert!(warnings.is_empty(), "{warnings:?}");
        let runner = || awui_core::github::Runner::new("gh", "git");
        let options = AppOptions {
            config: config.clone(), web: Default::default(), secret: vec![7; 32], password: None, user_config: None, env, version: "test".into(),
            terminals: Arc::new(awui_http::terminal::Terminals::new()), workspaces: Arc::new(workspaces), chats: chats.clone(),
            harnesses: vec![adapter.status()], adapters: vec![adapter], github: runner(),
orchestration: None,
            trees: Arc::new(awui_core::worktrees::ManagedWorktrees::new(runner())),
            stacks: Arc::new(awui_core::stacks::PrStacks::open(runner(), &config.state_dir.join("pr-stacks.json"))),
            normalizer_transport: stub,
            log: Arc::new(|_| {}),
        };
        let (app, _) = build_app(options, InviteStore::open(Some(invites_file_of(&config.state_dir))), Board::open(None), awui_core::saved_prompts::SavedPrompts::open(None));
        assert!(chats.normalizer.get().is_some(), "the app must install the shared normalizer before chats are created");
        let handle = tokio::spawn(async move { let _ = axum::serve(listener, app.into_make_service_with_connect_info::<std::net::SocketAddr>()).await; });
        Self { root, base: format!("http://{address}"), handle }
    }
}

impl Drop for TestServer {
    fn drop(&mut self) {
        self.handle.abort();
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

async fn request(base: &str, method: &str, route: &str, body: Option<Value>) -> (String, Value) {
    let base = base.to_string();
    let method = method.to_string();
    let route = route.to_string();
    tokio::task::spawn_blocking(move || {
        let mut tcp = TcpStream::connect(base.strip_prefix("http://").unwrap()).unwrap();
        let payload = body.map_or_else(String::new, |value| value.to_string());
        write!(tcp, "{method} {route} HTTP/1.1\r\nHost: {base}\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{payload}", payload.len(), base = base.strip_prefix("http://").unwrap()).unwrap();
        tcp.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let mut text = String::new();
        tcp.read_to_string(&mut text).unwrap();
        let status = text.lines().next().unwrap_or("").to_string();
        let document = serde_json::from_str(text.split("\r\n\r\n").last().unwrap_or("")).unwrap_or_else(|_| json!({"transport":text}));
        (status, document)
    })
    .await
    .unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_route_answers_disabled_unusable_and_success_without_a_real_network() {
    let stub = Arc::new(Stub::default());
    let server = TestServer::start("route", stub.clone()).await;
    let (status, disabled) = request(&server.base, "POST", "/api/settings/normalizer/test", None).await;
    assert!(status.starts_with("HTTP/1.1 200"), "{disabled}");
    assert_eq!(disabled["ok"], false);
    assert_eq!(disabled["backend"], "disabled");
    assert_eq!(disabled["status"]["backend"], "disabled");
    assert_eq!(disabled["status"]["lastError"], Value::Null);
    assert_eq!(disabled["model"], "");
    assert_eq!(disabled["latencyMs"], 0);
    assert_eq!(disabled["inputTokens"], 0);
    assert_eq!(disabled["answersSeen"], json!([]));

    std::fs::write(server.root.join("settings/config.yml"), "normalizer:\n  enabled: true\n  backend: local-clef-flash\n").unwrap();
    let (_, unusable) = request(&server.base, "POST", "/api/settings/normalizer/test", None).await;
    assert_eq!(unusable["ok"], false);
    assert!(unusable["error"].as_str().unwrap().contains("has no address yet"));
    assert_eq!(unusable["status"]["backend"], "unusable");

    std::fs::write(server.root.join("settings/config.yml"), "normalizer:\n  enabled: true\n  backend: local-clef-flash\n  endpoint: http://127.0.0.1:8000/v1/systemone\n").unwrap();
    let (_, probe) = request(&server.base, "POST", "/api/settings/normalizer/test", None).await;
    assert_eq!(probe["ok"], true);
    assert_eq!(probe["backend"], "local-clef-flash");
    assert_eq!(probe["model"], "typesafe/jev-1.14.0");
    assert_eq!(probe["inputTokens"], 900);
    assert_eq!(probe["answersSeen"], json!(["show_test_card", "kind"]));
    assert_eq!(probe["status"]["spentInputTokens"], 900);
    assert_eq!(stub.calls.load(Ordering::SeqCst), 1);
    let requests = stub.requests.lock().unwrap();
    assert!(requests[0].0.get("authorization").is_none());
    assert_eq!(requests[0].0.get("user-agent").map(String::as_str), Some("awui-normalizer/1"));
    assert!(requests[0].1.contains("npm run test"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_probe_without_a_settings_folder_is_404_and_never_contacts_the_backend() {
    let stub = Arc::new(Stub::default());
    let server = TestServer::start_with_settings("none", false, stub.clone()).await;
    let (status, answer) = request(&server.base, "POST", "/api/settings/normalizer/test", None).await;
    assert!(status.starts_with("HTTP/1.1 404"), "{answer}");
    assert_eq!(answer["code"], "no_settings");
    assert_eq!(stub.calls.load(Ordering::SeqCst), 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_settled_fallback_row_gets_its_decision_without_losing_its_output() {
    let stub = Arc::new(Stub::default());
    let server = TestServer::start("chat", stub.clone()).await;
    std::fs::write(server.root.join("settings/config.yml"), "normalizer:\n  enabled: true\n  backend: local-clef-flash\n  endpoint: http://127.0.0.1:8000/v1/systemone\n").unwrap();
    let (_, workspace) = request(&server.base, "POST", "/api/workspaces/open", Some(json!({"path":server.root.join("home").to_string_lossy()}))).await;
    let workspace_id = workspace["id"].as_str().unwrap();
    let (_, chat) = request(&server.base, "POST", "/api/chats", Some(json!({"harnessId":"fake","workspaceId":workspace_id}))).await;
    let chat_id = chat["chatId"].as_str().unwrap();
    let response = request(&server.base, "POST", &format!("/api/chats/{chat_id}/messages"), Some(json!({"text":"toolfail"}))).await;
    assert!(response.0.starts_with("HTTP/1.1 202"), "message failed: {response:?}");
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    let decided = loop {
        let (_, snapshot) = request(&server.base, "GET", &format!("/api/chats/{chat_id}"), None).await;
        let tool = snapshot["items"].as_array().into_iter().flatten().find(|item| item.get("kind").and_then(Value::as_str) == Some("tool") && item.get("decided").is_some());
        if let Some(tool) = tool {
            break tool.clone();
        }
        assert!(std::time::Instant::now() < deadline, "the normalizer did not decide a row: {snapshot}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    };
    assert_eq!(decided["toolKind"], "test");
    assert_eq!(decided["decided"]["by"], "local-clef-flash");
    assert_eq!(decided["decided"]["probability"], 0.94);
    assert!(decided["output"].as_str().unwrap().contains("port 4791"));
    assert_eq!(decided["status"], "error");
    assert_eq!(stub.calls.load(Ordering::SeqCst), 1);
    let request_body = &stub.requests.lock().unwrap()[0].1;
    assert!(request_body.contains("\"tool\":\"bash\""));
    assert!(!request_body.contains(&server.root.join("home").to_string_lossy().to_string()));
}

/// The chat's own model as the source: a hidden read-only chat reads the output, its words land on the row, and neither
/// the chat nor its session shows up among the person's.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_chats_own_model_reads_an_unknown_result_out_of_sight() {
    let stub = Arc::new(Stub::default());
    let server = TestServer::start("own-model", stub.clone()).await;
    std::fs::write(server.root.join("settings/config.yml"), "normalizer:\n  enabled: true\n").unwrap();
    let (_, early) = request(&server.base, "POST", "/api/settings/normalizer/test", None).await;
    assert_eq!(early["error"], "Open a chat first: this source uses its model", "{early}");
    let (_, workspace) = request(&server.base, "POST", "/api/workspaces/open", Some(json!({"path":server.root.join("home").to_string_lossy()}))).await;
    let (_, chat) = request(&server.base, "POST", "/api/chats", Some(json!({"harnessId":"fake","workspaceId":workspace["id"]}))).await;
    let chat_id = chat["chatId"].as_str().unwrap();
    let response = request(&server.base, "POST", &format!("/api/chats/{chat_id}/messages"), Some(json!({"text":"oddresult"}))).await;
    assert!(response.0.starts_with("HTTP/1.1 202"), "{response:?}");
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    let decided = loop {
        let (_, snapshot) = request(&server.base, "GET", &format!("/api/chats/{chat_id}"), None).await;
        if let Some(tool) = snapshot["items"].as_array().into_iter().flatten().find(|item| item.get("decided").is_some()) { break tool["decided"].clone(); }
        assert!(std::time::Instant::now() < deadline, "the chat's model did not read the row: {snapshot}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    };
    assert_eq!(decided["facts"], json!(["3 scenarios ok", "1 broken"]));
    assert_eq!(decided["failed"], true);
    let (_, probe) = request(&server.base, "POST", "/api/settings/normalizer/test", None).await;
    assert_eq!(probe["ok"], true, "{probe}");
    assert_eq!(probe["model"], "fake/echo");
    assert_eq!(stub.calls.load(Ordering::SeqCst), 0, "no decision service is asked");
    let (_, listed) = request(&server.base, "GET", "/api/sessions", None).await;
    assert_eq!(listed["sessions"].as_array().unwrap().len(), 1, "{listed}");
}
