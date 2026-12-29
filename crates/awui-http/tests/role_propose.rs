#![cfg(unix)]
//! `role_propose` over the real router: the card changes nothing until the person answers, the answer saves through
//! the Settings writer into config.yml, list_profiles names the saved role at once, and a bot's chat may not ask.
use std::{io::{Read, Write}, sync::Arc, time::{Duration, Instant}};
use serde_json::{json, Value};

struct App { root: std::path::PathBuf, base: String, parent: Arc<awui_harness::chats::Chat>, chats: Arc<awui_harness::chats::Chats>, adapter: Arc<dyn awui_harness::types::Adapter>, tokens: Arc<std::sync::Mutex<Vec<Vec<(String, String)>>>>, handle: tokio::task::JoinHandle<()> }
impl Drop for App { fn drop(&mut self) { self.handle.abort(); let _ = std::fs::remove_dir_all(&self.root); } }

async fn start() -> App {
    let root = std::env::temp_dir().join(format!("awui-role-propose-{}", rand::random::<u64>()));
    for dir in ["home", "config"] { std::fs::create_dir_all(root.join(dir)).unwrap(); }
    std::fs::write(root.join("config/config.yml"), "# My awui settings\norchestration:\n  maxDepth: 2\n").unwrap();
    let config_dir = root.join("config");
    let env = awui_core::config::Env::from_pairs(&[("HOST", "127.0.0.1"), ("PORT", "0"), ("HOME", root.join("home").to_str().unwrap()), ("AWUI_CONFIG_DIR", config_dir.to_str().unwrap()), ("AWUI_STATE_DIR", root.join("state").to_str().unwrap()), ("AWUI_HARNESSES", "fake"), ("AWUI_HERDR", "0")]);
    let config = awui_core::config::load_config(&env, None).unwrap();
    let tokens = Arc::new(std::sync::Mutex::new(Vec::new()));
    let mut fake = awui_harness::fake::FakeAdapter::default();
    fake.credential_recorder = Some(tokens.clone());
    let adapter: Arc<dyn awui_harness::types::Adapter> = Arc::new(fake);
    let other: Arc<dyn awui_harness::types::Adapter> = Arc::new(awui_harness::fake::FakeAdapter::new(Some("fake-b"), None));
    let chats = Arc::new(awui_harness::chats::Chats::new());
    chats.set_self();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    // The settings the server re-reads on every call, as awui-serve wires them.
    let settings = Arc::new(move || {
        let read = awui_core::user_config::read_user_config(Some(&config_dir)).ok().flatten();
        let config = read.as_ref().map(|read| &read.config);
        (awui_core::user_config::orchestration_limits(config), config.and_then(|config| config.orchestration.as_ref()).map(|orchestration| orchestration.delegation_roles()).unwrap_or_default())
    });
    let orch = awui_http::orchestration::OrchestrationService::open(chats.clone(), vec![adapter.clone(), other.clone()], &config.state_dir, port, settings, Arc::new(|_| {})).await.unwrap();
    let runner = awui_core::github::Runner::default();
    let (workspaces, _) = awui_core::workspaces::Workspaces::create(&[root.clone()], root.join("home")).await;
    let options = awui_http::app::AppOptions { config: config.clone(), web: Default::default(), secret: vec![1; 32], password: None, user_config: None, env, version: "test".into(), terminals: Arc::new(awui_http::terminal::Terminals::new()), workspaces: Arc::new(workspaces), chats: chats.clone(), harnesses: vec![adapter.status(), other.status()], adapters: vec![adapter.clone(), other.clone()], github: runner.clone(), trees: Arc::new(awui_core::worktrees::ManagedWorktrees::new(runner.clone())), stacks: Arc::new(awui_core::stacks::PrStacks::open(runner, &config.state_dir.join("pr-stacks.json"))), orchestration: Some(orch), normalizer_transport: Arc::new(awui_http::normalizer::UreqTransport), log: Arc::new(|_| {}) };
    let board = awui_http::boards::Board::open(Some(root.join("boards.json")));
    let (router, _state) = awui_http::app::build_app(options, awui_http::invites::InviteStore::open(None), board, awui_core::saved_prompts::SavedPrompts::open(None));
    let handle = tokio::spawn(async move { let _ = axum::serve(listener, router.into_make_service_with_connect_info::<std::net::SocketAddr>()).await; });
    let parent = chats.create(adapter.as_ref(), awui_core::workspaces::WorkspaceInfo { id: "project".into(), path: root.to_string_lossy().into(), name: "project".into(), direnv: None });
    App { root, base: format!("http://127.0.0.1:{port}"), parent, chats, adapter, tokens, handle }
}

fn token_of(app: &App, nth: usize) -> String { app.tokens.lock().unwrap().iter().filter_map(|pairs| pairs.iter().find_map(|(key, value)| (key == "AWUI_ORCH_TOKEN").then(|| value.clone()))).nth(nth).unwrap() }

async fn request(app: &App, method: &str, path: &str, body: Option<Value>, token: Option<&str>) -> (u16, Value) {
    let (base, method, path, token) = (app.base.clone(), method.to_string(), path.to_string(), token.map(str::to_string));
    tokio::task::spawn_blocking(move || {
        let mut tcp = std::net::TcpStream::connect(base.strip_prefix("http://").unwrap()).unwrap();
        tcp.set_read_timeout(Some(Duration::from_secs(35))).unwrap();
        let data = body.map_or(String::new(), |body| body.to_string());
        let header = token.map_or(String::new(), |token| format!("x-awui-orch-token: {token}\r\n"));
        write!(tcp, "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1\r\n{header}Connection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{data}", data.len()).unwrap();
        let mut text = String::new();
        tcp.read_to_string(&mut text).unwrap();
        let status = text.lines().next().unwrap_or("").split(' ').nth(1).unwrap_or("0").parse().unwrap_or(0);
        (status, serde_json::from_str(text.split("\r\n\r\n").nth(1).unwrap_or("")).unwrap_or(Value::Null))
    }).await.unwrap()
}

async fn wait_card(app: &App) -> Value {
    let until = Instant::now() + Duration::from_secs(8);
    loop {
        if let Some(card) = app.parent.pending_requests().into_iter().find(|request| request["id"].as_str().is_some_and(|id| id.starts_with("role-"))) { return card }
        assert!(Instant::now() < until, "no role card");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

fn propose(app: &Arc<App>, token: &str, args: Value) -> tokio::task::JoinHandle<(u16, Value)> {
    let (app, token) = (app.clone(), token.to_string());
    tokio::spawn(async move { request(&app, "POST", "/api/orchestration/call", Some(json!({"tool":"role_propose","args":args})), Some(&token)).await })
}

async fn answer(app: &App, card: &Value, value: &str) -> Value {
    let path = format!("/api/chats/{}/requests/{}", app.parent.chat_id, card["id"].as_str().unwrap());
    request(app, "POST", &path, Some(json!({"answer":{"kind":"select","value":value}})), None).await.1
}

fn config(app: &App) -> String { std::fs::read_to_string(app.root.join("config/config.yml")).unwrap() }

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_saved_role_reaches_config_and_list_profiles_only_after_the_person_says_yes() {
    let app = Arc::new(start().await);
    let token = token_of(&app, 0);
    let pending = propose(&app, &token, json!({"id":"oracle","route":"Hard design calls.","prompt":"Rank the risks.","harness":"fake-b"}));
    let card = wait_card(&app).await;
    assert_eq!(card["title"], "Save the oracle role?");
    assert!(card["message"].as_str().unwrap().contains("oracle: fake-b · its default model, read-only"), "{card}");
    assert!(!config(&app).contains("oracle"), "nothing is written before the answer");
    let outcome = answer(&app, &card, "Save").await;
    assert_eq!(outcome["outcome"], "Saved the oracle role", "{outcome}");
    let (_, reply) = pending.await.unwrap();
    assert_eq!(reply["data"]["state"], "saved", "{reply}");
    let saved = config(&app);
    assert!(saved.contains("id: oracle") && saved.contains("# My awui settings") && saved.contains("maxDepth: 2"), "{saved}");
    let (_, listed) = request(&app, "POST", "/api/orchestration/call", Some(json!({"tool":"list_profiles","args":{}})), Some(&token)).await;
    assert!(listed["text"].as_str().unwrap_or_default().contains("role:oracle · fake-b default model · read-only"), "{listed}");

    // Declined changes nothing; starters add only the free ids, the fixer in its own worktree.
    let pending = propose(&app, &token, json!({"action":"remove","id":"oracle"}));
    let card = wait_card(&app).await;
    assert_eq!(answer(&app, &card, "Decline").await["outcome"], "Declined");
    assert_eq!(pending.await.unwrap().1["data"]["state"], "declined");
    assert!(config(&app).contains("id: oracle"));
    let pending = propose(&app, &token, json!({"action":"starters"}));
    let card = wait_card(&app).await;
    assert_eq!(answer(&app, &card, "Add").await["outcome"], "Added the starter roles");
    pending.await.unwrap();
    let saved = config(&app);
    assert!(saved.contains("id: fixer") && saved.contains("isolation: worktree") && saved.matches("id: oracle").count() == 1, "{saved}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn refusals_come_back_at_once_and_a_bots_chat_may_not_ask() {
    let app = Arc::new(start().await);
    let token = token_of(&app, 0);
    for (args, code) in [(json!({"id":"new"}), "invalid_role"), (json!({"id":"x","route":"r","harness":"nope"}), "unknown_harness"), (json!({"id":"x","route":"r","harness":"fake","model":"no-such-model"}), "unknown_model")] {
        let (status, refusal) = request(&app, "POST", "/api/orchestration/call", Some(json!({"tool":"role_propose","args":args})), Some(&token)).await;
        assert_eq!((status >= 400, refusal["code"].as_str()), (true, Some(code)), "{refusal}");
    }
    let bot = app.chats.create(app.adapter.as_ref(), awui_core::workspaces::WorkspaceInfo { id: "project".into(), path: app.root.to_string_lossy().into(), name: "project".into(), direnv: None });
    bot.attach_bot("bot-1", "Atlas", "fake");
    let (status, refusal) = request(&app, "POST", "/api/orchestration/call", Some(json!({"tool":"role_propose","args":{"action":"starters"}})), Some(&token_of(&app, 1))).await;
    assert_eq!(refusal["code"], "not_top_level", "{refusal}");
    assert_eq!(status, 403);
    assert!(!config(&app).contains("roles:"));
}
