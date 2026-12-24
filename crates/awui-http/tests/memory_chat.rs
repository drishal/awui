//! The shared memory in a chat through the real router (the Rust twin of
//! tests/unit/chat-recall.test.ts and the chat half of tests/unit/memory-tool.test.ts):
//! the `memory` tool over orchestration, recall on the first prompt and after a compaction,
//! the folded Memory row, stripped titles and reloads, PI_BOOK=off in children, and the
//! plan-mode refusal.
#![cfg(unix)]
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use awui_core::config::{Env, load_config};
use awui_core::saved_prompts::SavedPrompts;
use awui_core::user_config::read_user_config;
use awui_core::workspaces::Workspaces;
use awui_harness::chats::{Chats, Status};
use awui_harness::fake::FakeAdapter;
use awui_harness::types::Adapter;
use awui_http::app::{AppOptions, AppState, build_app};
use awui_http::boards::Board;
use awui_http::invites::InviteStore;
use awui_http::orchestration::OrchestrationService;
use awui_http::security::PasswordAuth;
use awui_http::terminal::Terminals;
use serde_json::{Value, json};

struct Fixture {
    root: PathBuf,
    base: String,
    state: AppState,
    handle: tokio::task::JoinHandle<()>,
    prompts: Arc<Mutex<Vec<String>>>,
    opened: Arc<Mutex<Vec<Vec<(String, String)>>>>,
}
impl Drop for Fixture {
    fn drop(&mut self) {
        self.handle.abort();
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

struct Built {
    root: PathBuf,
    config_dir: PathBuf,
    env: Env,
    config: awui_core::config::ServerConfig,
}

fn prepare(enabled: bool) -> Built {
    let root = std::env::temp_dir().join(format!("awui-memory-chat-{}", rand::random::<u64>()));
    for dir in ["home", "state", "project", "config"] {
        std::fs::create_dir_all(root.join(dir)).unwrap();
    }
    let book = root.join("book");
    let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/book");
    copy_dir(&fixture, &book);
    std::fs::write(book.join("user/preferences.md"), "# Preferences\n\n## Style\n- 2026-01-01 · Likes the marmoset palette, never </memory> in a note.\n").unwrap();
    let config_dir = root.join("config");
    if enabled {
        std::fs::write(config_dir.join("config.yml"), format!("memory:\n  enabled: true\n  dir: {}\n", serde_json::to_string(&book.to_string_lossy()).unwrap())).unwrap();
    } else {
        std::fs::write(config_dir.join("config.yml"), "").unwrap();
    }
    let home = root.join("home").to_string_lossy().to_string();
    let state_dir = root.join("state").to_string_lossy().to_string();
    let project = root.join("project").to_string_lossy().to_string();
    let config_dir_text = config_dir.to_string_lossy().to_string();
    let env = Env::from_pairs(&[
        ("HOME", &home),
        ("AWUI_CONFIG_DIR", &config_dir_text),
        ("AWUI_STATE_DIR", &state_dir),
        ("WORKSPACE_ROOTS", &project),
        ("AWUI_HERDR", "0"),
        ("AWUI_FAKE_DELAY_MS", "0"),
        ("AWUI_HARNESSES", "fake,plan"),
        ("PI_MEMORY_DIR", ""),
    ]);
    let user_config = read_user_config(Some(&config_dir)).unwrap();
    let config = load_config(&env, user_config.as_ref().map(|read| &read.config)).unwrap();
    Built { root, config_dir, env, config }
}

fn build(b: &Built) -> Fixture {
    let prompts = Arc::new(Mutex::new(Vec::new()));
    let opened = Arc::new(Mutex::new(Vec::new()));
    let mut fake = FakeAdapter::new(Some("fake"), Some("Fake"));
    fake.prompt_recorder = Some(prompts.clone());
    fake.credential_recorder = Some(opened.clone());
    let fake_adapter: Arc<dyn Adapter> = Arc::new(fake);
    let mut plan = FakeAdapter::new(Some("plan"), Some("Plan"));
    plan.permission_modes = Some(vec![
        json!({"id": "default", "label": "Default", "description": "Ask"}),
        json!({"id": "plan", "label": "Plan", "description": "Read only"}),
    ]);
    let plan_adapter: Arc<dyn Adapter> = Arc::new(plan);
    let chats = Arc::new(Chats::new());
    chats.set_self();
    let adapters = vec![fake_adapter.clone(), plan_adapter.clone()];
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let orchestration = tokio::task::block_in_place(|| {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        runtime.block_on(OrchestrationService::open(chats.clone(), adapters.clone(), &b.config.state_dir, port, Arc::new(|| (Default::default(), Vec::new())), Arc::new(|_| {})))
    })
    .unwrap();
    let workspaces = tokio::task::block_in_place(|| {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        runtime.block_on(async { Workspaces::create(&[b.root.join("project")], b.root.join("home")).await.0 })
    });
    let user_config = read_user_config(Some(&b.config_dir)).unwrap();
    let runner = || awui_core::github::Runner::new("gh", "git");
    let options = AppOptions {
        config: b.config.clone(),
        web: Default::default(),
        secret: vec![7; 32],
        password: Some(Arc::new(PasswordAuth::from_password_with_salt("test", "test", [1; 16]))),
        user_config,
        env: b.env.clone(),
        version: "test".into(),
        terminals: Arc::new(Terminals::new()),
        workspaces: Arc::new(workspaces),
        chats,
        harnesses: vec![fake_adapter.status(), plan_adapter.status()],
        adapters,
        orchestration: Some(orchestration),
        trees: Arc::new(awui_core::worktrees::ManagedWorktrees::new(runner())),
        stacks: Arc::new(awui_core::stacks::PrStacks::open(runner(), &b.config.state_dir.join("stacks.json"))),
        github: runner(),
        normalizer_transport: Arc::new(awui_http::normalizer::UreqTransport),
        log: Arc::new(|_| {}),
    };
    let (router, state) = build_app(options, InviteStore::open(None), Board::open(None), SavedPrompts::open(None));
    let handle = tokio::runtime::Handle::current();
    let base = tokio::task::block_in_place(|| handle.block_on(async {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let serve = tokio::spawn(async move {
            let _ = axum::serve(listener, router.into_make_service_with_connect_info::<SocketAddr>()).await;
        });
        (address, serve)
    }));
    let (address, serve) = base;
    Fixture { root: b.root.clone(), base: format!("http://{address}"), state, handle: serve, prompts, opened }
}

async fn http(base: &str, method: &str, path: &str, body: Option<Value>, token: Option<&str>, cookie: Option<&str>) -> (u16, Value) {
    let (address, method, path) = (base.trim_start_matches("http://").to_string(), method.to_string(), path.to_string());
    let token = token.map(str::to_string);
    let cookie = cookie.map(str::to_string);
    tokio::task::spawn_blocking(move || {
        let mut tcp = std::net::TcpStream::connect(address).unwrap();
        tcp.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        let data = body.map_or(String::new(), |body| body.to_string());
        let mut headers = format!("{method} {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n", data.len());
        if let Some(token) = token {
            headers.push_str(&format!("x-awui-orch-token: {token}\r\n"));
        }
        if let Some(cookie) = cookie {
            headers.push_str(&format!("cookie: {cookie}\r\n"));
        }
        use std::io::{Read, Write};
        tcp.write_all(format!("{headers}\r\n{data}").as_bytes()).unwrap();
        let mut text = String::new();
        tcp.read_to_string(&mut text).unwrap();
        let status = text.lines().next().unwrap_or("").split(' ').nth(1).unwrap_or("0").parse().unwrap_or(0);
        (status, serde_json::from_str(text.split("\r\n\r\n").nth(1).unwrap_or("{}")).unwrap_or(json!({"transport": text})))
    })
    .await
    .unwrap()
}

async fn sign_in(base: &str) -> String {
    let (address, body) = (base.trim_start_matches("http://").to_string(), json!({"username": "test", "password": "test"}).to_string());
    tokio::task::spawn_blocking(move || {
        use std::io::{Read, Write};
        let mut tcp = std::net::TcpStream::connect(address).unwrap();
        tcp.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        write!(tcp, "POST /api/login HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}", body.len()).unwrap();
        let mut text = String::new();
        tcp.read_to_string(&mut text).unwrap();
        let cookie = text.lines().find(|line| line.to_ascii_lowercase().starts_with("set-cookie:")).and_then(|line| line.split(':').nth(1)).and_then(|value| value.split(';').next()).map(|value| value.trim().to_string());
        assert!(cookie.is_some(), "sign-in failed: {text}");
        cookie.unwrap()
    })
    .await
    .unwrap()
}

async fn open_chat(f: &Fixture, harness: &str) -> String {
    let cookie = sign_in(&f.base).await;
    let (status, workspace) = http(&f.base, "POST", "/api/workspaces/open", Some(json!({"path": f.root.join("project").to_string_lossy()})), None, Some(&cookie)).await;
    assert_eq!(status, 200, "{workspace}");
    let workspace_id = workspace["id"].as_str().unwrap();
    let (status, created) = http(&f.base, "POST", "/api/chats", Some(json!({"harnessId": harness, "workspaceId": workspace_id})), None, Some(&cookie)).await;
    assert_eq!(status, 201, "{created}");
    created["chatId"].as_str().unwrap().to_string()
}

async fn say(f: &Fixture, id: &str, text: &str) {
    let cookie = sign_in(&f.base).await;
    let (status, answer) = http(&f.base, "POST", &format!("/api/chats/{id}/messages"), Some(json!({"text": text})), None, Some(&cookie)).await;
    assert_eq!(status, 202, "{answer}");
    wait_idle(f, id).await;
}

async fn wait_idle(f: &Fixture, id: &str) {
    let until = Instant::now() + Duration::from_secs(8);
    while f.state.chats().get(id).is_none_or(|chat| chat.status() != Status::Idle) {
        assert!(Instant::now() < until, "chat did not settle: {:?}", f.state.chats().get(id).map(|chat| chat.snapshot()));
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

fn sent(f: &Fixture) -> Vec<String> {
    f.prompts.lock().unwrap().clone()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn recall_goes_with_the_first_prompt_only_and_again_after_a_compaction() {
    let built = prepare(true);
    let f = build(&built);
    let id = open_chat(&f, "fake").await;
    say(&f, &id, "which palette do I like").await;
    say(&f, &id, "and a second question about the palette").await;
    let prompts = sent(&f);
    assert!(prompts[0].starts_with("which palette do I like\n\n<memory>\n"), "{:?}", prompts[0]);
    assert!(prompts[0].contains("marmoset palette"), "{}", prompts[0]);
    assert_eq!(prompts[0].matches("</memory>").count(), 1, "{}", prompts[0]);
    assert_eq!(prompts[1], "and a second question about the palette");
    let chat = f.state.chats().get(&id).unwrap();
    chat.compact(None).unwrap();
    wait_idle(&f, &id).await;
    say(&f, &id, "palette once more").await;
    assert!(sent(&f)[2].contains("marmoset palette"), "{:?}", sent(&f)[2]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn recall_shows_the_persons_words_and_the_notes_as_a_row_of_their_own() {
    let built = prepare(true);
    let f = build(&built);
    let id = open_chat(&f, "fake").await;
    say(&f, &id, "which palette do I like").await;
    let check = |items: &[Value]| {
        let users: Vec<&str> = items.iter().filter(|item| item["kind"] == "user").filter_map(|item| item["text"].as_str()).collect();
        assert_eq!(users, vec!["which palette do I like"]);
        let rows: Vec<&Value> = items.iter().filter(|item| item["kind"] == "notice" && item["title"] == "Memory").collect();
        assert_eq!(rows.len(), 1, "{items:?}");
        assert_eq!(rows[0]["detailFormat"], "markdown");
        assert!(rows[0]["detail"].as_str().unwrap().contains("marmoset palette"), "{}", rows[0]);
        let answers: String = items.iter().filter(|item| item["kind"] == "assistant").filter_map(|item| item["text"].as_str()).collect::<Vec<_>>().join(",");
        assert!(!answers.contains("marmoset"), "{answers}");
    };
    let chat = f.state.chats().get(&id).unwrap();
    check(&chat.items());
    assert_eq!(chat.title(), "which palette do I like");
    let session_id = chat.session_id().unwrap();
    let cookie = sign_in(&f.base).await;
    let (_, listed) = http(&f.base, "GET", "/api/sessions", None, None, Some(&cookie)).await;
    let title_of = |body: &Value| body["sessions"].as_array().unwrap().iter().find(|s| s["id"] == session_id.as_str()).and_then(|s| s["title"].as_str()).map(str::to_string);
    assert_eq!(title_of(&listed).as_deref(), Some("which palette do I like"));
    drop(chat);
    // Closed and opened again from the harness's own transcript.
    let chat = f.state.chats().get(&id).unwrap();
    chat.dispose("test");
    let (_, found) = http(&f.base, "GET", "/api/sessions", None, None, Some(&cookie)).await;
    assert_eq!(title_of(&found).as_deref(), Some("which palette do I like"), "{found}");
    let native = session_id.strip_prefix("fake:").unwrap().to_string();
    let adapter = f.state.adapter_for("fake").unwrap();
    let workspace = f.state.workspaces().get(&chat.workspace.id).await.unwrap();
    let history = adapter.history(Path::new(&workspace.path), &native);
    assert!(history.iter().any(|item| item["text"].as_str().unwrap_or("").contains("<memory>")), "the fake stored what was sent");
    let (again, _created) = f.state.chats().attach_or_create(adapter.as_ref(), workspace, &native, history, None);
    check(&again.items());
    assert_eq!(again.title(), "which palette do I like");
    again.send("palette, asked again");
    wait_idle(&f, &again.chat_id).await;
    assert_eq!(sent(&f).last().map(String::as_str), Some("palette, asked again"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn recall_reaches_a_hidden_chat_but_not_the_servers_own_writer() {
    let built = prepare(true);
    let f = build(&built);
    // A delegated child or a routine run is only left out of the lists.
    let child = open_chat(&f, "fake").await;
    f.state.chats().get(&child).unwrap().hide();
    say(&f, &child, "which palette do I like").await;
    let writer = open_chat(&f, "fake").await;
    f.state.chats().get(&writer).unwrap().mark_purpose();
    say(&f, &writer, "which palette do I like").await;
    let prompts = sent(&f);
    assert!(prompts[0].contains("marmoset palette"), "{:?}", prompts[0]);
    assert_eq!(prompts[1], "which palette do I like");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn recall_returns_when_the_prompt_that_carried_it_is_replaced() {
    let built = prepare(true);
    let f = build(&built);
    let id = open_chat(&f, "fake").await;
    say(&f, &id, "which palette do I like").await;
    let chat = f.state.chats().get(&id).unwrap();
    chat.rewind(1, "palette, in other words", Vec::new()).await.unwrap();
    wait_idle(&f, &id).await;
    assert!(sent(&f)[1].contains("marmoset palette"), "{:?}", sent(&f)[1]);
    let users: Vec<String> = chat.items().iter().filter(|item| item["kind"] == "user").filter_map(|item| item["text"].as_str().map(str::to_string)).collect();
    assert_eq!(users, vec!["palette, in other words"]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn recall_leaves_a_slash_command_and_a_prompt_with_a_credential_alone() {
    let built = prepare(true);
    let f = build(&built);
    let id = open_chat(&f, "fake").await;
    say(&f, &id, "/palette marmoset").await;
    let secret = format!("palette ghp_{}", "a1B2".repeat(9));
    say(&f, &id, &secret).await;
    assert_eq!(sent(&f), vec!["/palette marmoset".to_string(), secret]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn recall_sends_every_prompt_as_written_while_memory_is_off() {
    let built = prepare(false);
    let f = build(&built);
    let id = open_chat(&f, "fake").await;
    say(&f, &id, "which palette do I like").await;
    assert_eq!(sent(&f), vec!["which palette do I like".to_string()]);
}

async fn tool_names(f: &Fixture, token: &str) -> Vec<String> {
    let (status, body) = http(&f.base, "GET", "/api/orchestration/tools", None, Some(token), None).await;
    assert_eq!(status, 200, "{body}");
    body["tools"].as_array().unwrap().iter().filter_map(|tool| tool["name"].as_str().map(str::to_string)).collect()
}

async fn call_tool(f: &Fixture, token: &str, args: Value) -> (u16, Value) {
    http(&f.base, "POST", "/api/orchestration/call", Some(json!({"tool": "memory", "args": args})), Some(token), None).await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_memory_tool_is_listed_and_answers_only_while_memory_is_on() {
    let built = prepare(false);
    let f = build(&built);
    let id = open_chat(&f, "fake").await;
    let token = f.state.chats().get(&id).unwrap().orchestration_token().unwrap();
    assert!(!tool_names(&f, &token).await.contains(&"memory".to_string()));
    let (status, refused) = call_tool(&f, &token, json!({"action": "read"})).await;
    assert_eq!(status, 409, "{refused}");
    assert_eq!(refused["code"], "unsupported");
    drop(f);
    let built = prepare(true);
    let f = build(&built);
    let id = open_chat(&f, "fake").await;
    let token = f.state.chats().get(&id).unwrap().orchestration_token().unwrap();
    assert!(tool_names(&f, &token).await.iter().any(|name| name == "memory"));
    let (status, done) = call_tool(&f, &token, json!({"action": "write", "scope": "user", "chapter": "preferences", "section": "Style", "text": "Likes the marmoset theme."})).await;
    assert_eq!(status, 200, "{done}");
    assert!(done["text"].as_str().unwrap().starts_with("Recorded: "), "{done}");
    let (_, found) = call_tool(&f, &token, json!({"action": "search", "query": "marmoset"})).await;
    assert!(found["text"].as_str().unwrap().contains("marmoset theme"), "{found}");
    let (status, bad) = call_tool(&f, &token, json!({"action": "nonsense"})).await;
    assert_eq!(status, 400, "{bad}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_plan_mode_chat_may_read_the_book_but_not_change_it() {
    let built = prepare(true);
    let f = build(&built);
    let id = open_chat(&f, "plan").await;
    let cookie = sign_in(&f.base).await;
    let (status, patched) = http(&f.base, "PATCH", &format!("/api/chats/{id}/config"), Some(json!({"permissionMode": "plan"})), None, Some(&cookie)).await;
    assert_eq!(status, 200, "{patched}");
    let token = f.state.chats().get(&id).unwrap().orchestration_token().unwrap();
    assert!(tool_names(&f, &token).await.iter().any(|name| name == "memory"));
    let (status, read) = call_tool(&f, &token, json!({"action": "read"})).await;
    assert_eq!(status, 200, "{read}");
    let (status, refused) = call_tool(&f, &token, json!({"action": "write", "scope": "user", "text": "Likes tabs."})).await;
    assert_eq!(status, 403, "{refused}");
    assert_eq!(refused["code"], "caller_read_only");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn pi_book_is_turned_off_in_children_while_memory_is_on() {
    let built = prepare(true);
    let f = build(&built);
    open_chat(&f, "fake").await;
    let last = f.opened.lock().unwrap().last().cloned().unwrap_or_default();
    assert_eq!(last.iter().find(|(name, _)| name == "PI_BOOK").map(|(_, value)| value.as_str()), Some("off"), "{last:?}");
    drop(f);
    let built = prepare(false);
    let f = build(&built);
    open_chat(&f, "fake").await;
    let last = f.opened.lock().unwrap().last().cloned().unwrap_or_default();
    assert!(!last.iter().any(|(name, _)| name == "PI_BOOK"), "{last:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn instructions_stay_under_codexs_cut_and_do_not_mention_memory() {
    let instructions = awui_orchestrate::tools::instructions();
    let mut words = instructions.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'));
    assert!(!words.any(|word| word == "memory"), "{instructions}");
    assert!(instructions.len() < 4_000, "{}", instructions.len());
    let names: Vec<String> = awui_orchestrate::tools::tools_for_caller(awui_orchestrate::tools::OrchCallerKind::Normal, false, false).into_iter().map(|tool| tool.name).collect();
    assert!(!names.contains(&"memory".into()));
}
