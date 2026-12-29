#![cfg(unix)]
//! `role_propose` over the real router: the card changes nothing until the person answers, the answer saves the agent
//! (config.yml is left alone), list_profiles names the saved role at once, and a bot's chat may not ask. A role still in
//! config.yml becomes an agent once at startup.
use std::{io::{Read, Write}, sync::Arc, time::{Duration, Instant}};
use serde_json::{json, Value};

struct App { root: std::path::PathBuf, base: String, parent: Arc<awui_harness::chats::Chat>, chats: Arc<awui_harness::chats::Chats>, adapter: Arc<dyn awui_harness::types::Adapter>, tokens: Arc<std::sync::Mutex<Vec<Vec<(String, String)>>>>, handle: tokio::task::JoinHandle<()> }
impl Drop for App { fn drop(&mut self) { self.handle.abort(); let _ = std::fs::remove_dir_all(&self.root); } }

async fn start() -> App {
    let root = std::env::temp_dir().join(format!("awui-role-propose-{}", rand::random::<u64>()));
    for dir in ["home", "config"] { std::fs::create_dir_all(root.join(dir)).unwrap(); }
    std::fs::write(root.join("config/config.yml"), "# My awui settings\norchestration:\n  maxDepth: 2\n  roles:\n    - id: scout\n      route: Look around first.\n      access: read-only\n").unwrap();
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
async fn agents(app: &App) -> Vec<Value> { request(app, "GET", "/api/bots", None, None).await.1.as_array().cloned().unwrap_or_default() }
async fn agent(app: &App, name: &str) -> Option<Value> { agents(app).await.into_iter().find(|agent| agent["name"] == name) }

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_saved_role_becomes_an_agent_and_reaches_list_profiles_only_after_the_person_says_yes() {
    let app = Arc::new(start().await);
    let token = token_of(&app, 0);
    let scout = agent(&app, "Scout").await.expect("config.yml's role is an agent");
    assert_eq!((scout["route"].as_str(), scout["access"].as_str(), scout["followCaller"].as_bool()), (Some("Look around first."), Some("read-only"), Some(true)), "{scout}");
    let pending = propose(&app, &token, json!({"id":"oracle","route":"Hard design calls.","prompt":"Rank the risks.","harness":"fake-b"}));
    let card = wait_card(&app).await;
    assert_eq!(card["title"], "Save the oracle role?");
    assert!(card["message"].as_str().unwrap().contains("oracle: fake-b · its default model, read-only"), "{card}");
    assert!(agent(&app, "Oracle").await.is_none(), "nothing is written before the answer");
    let outcome = answer(&app, &card, "Save").await;
    assert_eq!(outcome["outcome"], "Saved the oracle role", "{outcome}");
    let (_, reply) = pending.await.unwrap();
    assert_eq!(reply["data"]["state"], "saved", "{reply}");
    let oracle = agent(&app, "Oracle").await.expect("saved as an agent");
    assert_eq!((oracle["harnessId"].as_str(), oracle["instructions"].as_str(), oracle["followCaller"].as_bool()), (Some("fake-b"), Some("Rank the risks."), Some(false)), "{oracle}");
    assert!(!config(&app).contains("oracle"), "config.yml is not where agents live");
    let (_, listed) = request(&app, "POST", "/api/orchestration/call", Some(json!({"tool":"list_profiles","args":{}})), Some(&token)).await;
    let text = listed["text"].as_str().unwrap_or_default();
    assert!(text.contains("role:oracle · fake-b default model · read-only") && text.contains("role:scout · your own harness · read-only"), "{listed}");
    assert!(!text.contains("· Oracle ·"), "an agent is listed once, as its role: {text}");

    // Declined changes nothing; starters add only the free ids, the fixer in its own worktree.
    let pending = propose(&app, &token, json!({"action":"remove","id":"oracle"}));
    let card = wait_card(&app).await;
    assert_eq!(answer(&app, &card, "Decline").await["outcome"], "Declined");
    assert_eq!(pending.await.unwrap().1["data"]["state"], "declined");
    assert!(agent(&app, "Oracle").await.is_some());
    let pending = propose(&app, &token, json!({"action":"starters"}));
    let card = wait_card(&app).await;
    assert_eq!(answer(&app, &card, "Add").await["outcome"], "Added the starter roles");
    pending.await.unwrap();
    let all = agents(&app).await;
    let fixer = all.iter().find(|agent| agent["name"] == "Fixer").expect("the fixer");
    assert_eq!((fixer["isolation"].as_str(), fixer["harnessId"].as_str()), (Some("worktree"), Some("fake")), "seated on the asking chat's harness: {fixer}");
    assert_eq!(all.iter().filter(|agent| agent["name"] == "Oracle").count(), 1, "an existing agent is never doubled");

    // Removing an agent's role removes the agent.
    let pending = propose(&app, &token, json!({"action":"remove","id":"oracle"}));
    let card = wait_card(&app).await;
    assert_eq!(answer(&app, &card, "Remove").await["outcome"], "Removed the oracle role");
    pending.await.unwrap();
    assert!(agent(&app, "Oracle").await.is_none());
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
    assert!(agent(&app, "Explorer").await.is_none());
}

async fn tool(app: &App, token: &str, name: &str, args: Value) -> (u16, Value) { request(app, "POST", "/api/orchestration/call", Some(json!({"tool":name,"args":args})), Some(token)).await }

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_role_for_one_chat_needs_no_card_and_is_saved_only_when_asked() {
    let app = Arc::new(start().await);
    let token = token_of(&app, 0);
    let (status, made) = tool(&app, &token, "role_propose", json!({"scope":"chat","id":"tracer","route":"Follow a call.","prompt":"Name every file.","harness":"fake-b"})).await;
    assert_eq!((status, made["data"]["state"].as_str()), (200, Some("chat")), "{made}");
    assert!(made["text"].as_str().unwrap().contains("tracer: fake-b · its default model, read-only"), "it says the exact target: {made}");
    assert!(app.parent.pending_requests().is_empty() && agent(&app, "Tracer").await.is_none());
    let listed = tool(&app, &token, "list_profiles", json!({})).await.1;
    assert!(listed["text"].as_str().unwrap().contains("role:tracer · fake-b default model · read-only"), "{listed}");
    // Another chat is not offered it, and a saved agent's id is not taken.
    app.chats.create(app.adapter.as_ref(), awui_core::workspaces::WorkspaceInfo { id: "project".into(), path: app.root.to_string_lossy().into(), name: "project".into(), direnv: None });
    assert!(!tool(&app, &token_of(&app, 1), "list_profiles", json!({})).await.1["text"].as_str().unwrap().contains("tracer"));
    assert_eq!(tool(&app, &token, "role_propose", json!({"scope":"chat","id":"scout","route":"x"})).await.1["code"], "invalid_role");
    // Kept: the card shows what the chat's own role says plus this call's change, and the agent replaces it.
    let pending = propose(&app, &token, json!({"id":"tracer","route":"Follow one call."}));
    let card = wait_card(&app).await;
    assert!(card["message"].as_str().unwrap().contains("tracer: fake-b") && card["message"].as_str().unwrap().contains("When: Follow one call.\nInstructions: Name every file."), "{card}");
    answer(&app, &card, "Save").await;
    pending.await.unwrap();
    assert_eq!(agent(&app, "Tracer").await.expect("saved")["instructions"], "Name every file.");
    assert_eq!(std::fs::read_to_string(app.root.join("state/orchestration/chat-roles.json")).unwrap().trim(), "[]");
    // One made for the chat goes the way it came, with no card.
    tool(&app, &token, "role_propose", json!({"scope":"chat","id":"brief","route":"x"})).await;
    assert_eq!(tool(&app, &token, "role_propose", json!({"action":"remove","id":"brief"})).await.1["data"]["state"], "removed");
    assert!(!tool(&app, &token, "list_profiles", json!({})).await.1["text"].as_str().unwrap().contains("role:brief"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_recipe_is_kept_by_the_person_and_lineups_are_a_plain_list() {
    let app = Arc::new(start().await);
    let token = token_of(&app, 0);
    let steps = json!([{"id":"trace","prompt":"Trace {{bug}}","role":"scout"},{"id":"fix","prompt":"Fix {{bug}}","dependsOn":["trace"]}]);
    let pending = { let (app, token, steps) = (app.clone(), token.clone(), steps.clone()); tokio::spawn(async move { tool(&app, &token, "plan_workers", json!({"action":"recipe","title":"Trace and fix","tasks":steps})).await }) };
    let card = wait_card(&app).await;
    assert_eq!(card["title"], "Save the Trace and fix recipe?");
    assert!(card["message"].as_str().unwrap().contains("1. trace · scout\nTrace {{bug}}\n\n2. fix · after trace\nFix {{bug}}"), "{card}");
    assert_eq!(request(&app, "GET", "/api/recipes", None, None).await.1, json!([]));
    assert_eq!(answer(&app, &card, "Save").await["outcome"], "Saved the Trace and fix recipe");
    assert_eq!(pending.await.unwrap().1["data"]["state"], "saved");
    let kept = request(&app, "GET", "/api/recipes", None, None).await.1[0].clone();
    assert_eq!((kept["id"].as_str(), kept["maxParallel"].as_u64()), (Some("trace-and-fix"), Some(1)), "{kept}");
    let draft = tool(&app, &token, "plan_workers", json!({"action":"save","recipe":"trace-and-fix","inputs":{"bug":"it"}})).await.1;
    assert_eq!(draft["data"]["plan"]["tasks"][0]["prompt"], "Trace it", "{draft}");
    // Deleting is undone by putting the same recipe back.
    assert_eq!(request(&app, "DELETE", "/api/recipes/trace-and-fix", None, None).await.0, 200);
    assert_eq!(request(&app, "DELETE", "/api/recipes/trace-and-fix", None, None).await.0, 404);
    assert_eq!(request(&app, "PUT", "/api/recipes/trace-and-fix", Some(kept.clone()), None).await.1, kept);
    assert_eq!(request(&app, "PUT", "/api/recipes/other", Some(kept), None).await.0, 400);

    let lineup = json!({"name":"Deep review","agents":[{"botId":"b1","model":"m","thinkingLevel":"high"},{"botId":"b2","model":null,"thinkingLevel":null}]});
    let saved = request(&app, "PUT", "/api/lineups/deep-review", Some(lineup.clone()), None).await.1;
    assert_eq!((saved["id"].as_str(), &saved["agents"]), (Some("deep-review"), &lineup["agents"]), "{saved}");
    assert_eq!(request(&app, "PUT", "/api/lineups/deep-review", Some(json!({"name":"Deep review","agents":[]})), None).await.0, 400);
    assert_eq!(request(&app, "GET", "/api/lineups", None, None).await.1.as_array().unwrap().len(), 1);
    assert_eq!(request(&app, "DELETE", "/api/lineups/deep-review", None, None).await.0, 200);
}
