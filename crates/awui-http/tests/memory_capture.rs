//! Memory capture and journal expiry through the real router (the Rust twin of
//! tests/unit/book-capture.test.ts's app half): a local 127.0.0.1:0 OpenAI-compatible model
//! server drives notes and the journal digest saved and undoable, skips, the hourly cap,
//! retry, timeout, off-by-default, mid-answer turn-off, the second-run slice, status without
//! the key, settings flags and local-only writes, and journal expiry only while capture has a model.
#![cfg(unix)]
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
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

struct Model {
    url: String,
    requests: Arc<Mutex<Vec<Value>>>,
    headers: Arc<Mutex<Vec<String>>>,
    stop: Arc<std::sync::atomic::AtomicBool>,
}

impl Model {
    fn start(reply: Cluster) -> Model {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address: SocketAddr = listener.local_addr().unwrap();
        listener.set_nonblocking(true).unwrap();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let headers = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (req, head, flag) = (requests.clone(), headers.clone(), stop.clone());
        std::thread::spawn(move || {
            let count = AtomicUsize::new(0);
            while !flag.load(Ordering::SeqCst) {
                let (mut stream, _) = match listener.accept() {
                    Ok(pair) => pair,
                    Err(_) => { std::thread::sleep(Duration::from_millis(5)); continue; }
                };
                stream.set_nonblocking(false).unwrap();
                stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
                let mut text = String::new();
                let mut buffer = [0u8; 4096];
                loop {
                    let read = stream.read(&mut buffer).unwrap_or(0);
                    if read == 0 { break; }
                    text.push_str(&String::from_utf8_lossy(&buffer[..read]));
                    if let Some(at) = text.find("\r\n\r\n") {
                        let length = text[..at].lines().find_map(|line| line.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap_or(0))).unwrap_or(0);
                        if text.len() >= at + 4 + length { break; }
                    }
                }
                let (head_text, body) = text.split_once("\r\n\r\n").unwrap_or((&text, ""));
                let auth = head_text.lines().find_map(|line| line.to_ascii_lowercase().strip_prefix("authorization:").map(|v| v.trim().to_string()));
                if let Some(auth) = auth { head.lock().unwrap().push(auth); }
                let parsed: Value = serde_json::from_str(body).unwrap_or(Value::Null);
                req.lock().unwrap().push(parsed);
                let n = count.fetch_add(1, Ordering::SeqCst);
                let (status, delay_ms, content) = reply.choose(n, body);
                if delay_ms > 0 { std::thread::sleep(Duration::from_millis(delay_ms)); }
                let payload = content;
                let response = format!("HTTP/1.1 {status} OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}", payload.len());
                let _ = stream.write_all(response.as_bytes());
                let _ = stream.flush();
            }
        });
        Model { url: format!("http://127.0.0.1:{}/v1", address.port()), requests, headers, stop }
    }
    fn requests(&self) -> Vec<Value> { self.requests.lock().unwrap().clone() }
    fn count(&self) -> usize { self.requests.lock().unwrap().len() }
}
impl Drop for Model { fn drop(&mut self) { self.stop.store(true, Ordering::SeqCst); } }

#[derive(Clone)]
struct Cluster {
    answer: Arc<Mutex<Reply>>,
    before_reply: Arc<Mutex<Option<Arc<dyn Fn() + Send + Sync>>>>,
    counter: Arc<AtomicUsize>,
}
#[derive(Clone)]
enum Reply {
    /// A model answer: wrapped in the OpenAI choices envelope.
    Content(String),
    /// A queue of raw HTTP replies: status, body, delay before answering.
    Queue(Vec<(u16, String, u64)>),
}
impl Cluster {
    fn content(text: &str) -> Cluster { Cluster { answer: Arc::new(Mutex::new(Reply::Content(text.into()))), before_reply: Arc::new(Mutex::new(None)), counter: Arc::new(AtomicUsize::new(0)) } }
    fn queue(replies: Vec<(u16, String, u64)>) -> Cluster { Cluster { answer: Arc::new(Mutex::new(Reply::Queue(replies))), before_reply: Arc::new(Mutex::new(None)), counter: Arc::new(AtomicUsize::new(0)) } }
    fn choose(&self, n: usize, _body: &str) -> (u16, u64, String) {
        if let Some(hook) = self.before_reply.lock().unwrap().clone() { hook(); }
        let _ = self.counter.fetch_add(1, Ordering::SeqCst);
        let reply = self.answer.lock().unwrap().clone();
        match reply {
            Reply::Content(text) => (200, 0, model_reply(&text)),
            Reply::Queue(list) => list.get(n).cloned().map(|(status, content, delay_ms)| (status, delay_ms, content)).unwrap_or((200, 0, model_reply("{\"ops\":[],\"journal\":null}"))),
        }
    }
}

fn model_reply(content: &str) -> String {
    json!({"choices":[{"message":{"content": content}}]}).to_string()
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() { copy_dir(&entry.path(), &target); } else { std::fs::copy(entry.path(), target).unwrap(); }
    }
}

struct Fixture {
    root: PathBuf,
    base: String,
    state: AppState,
    serve: tokio::task::JoinHandle<()>,
    book: PathBuf,
    config_dir: PathBuf,
}
impl Drop for Fixture {
    fn drop(&mut self) {
        self.serve.abort();
        self.state.capture_queue().dispose();
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

struct Open { fixture: Fixture }

/// Test knobs reach the queue through the process env (TS passes them through makeTestApp deps),
/// so construction is serialized: tests in this file run as threads of one process.
static ENV_LOCK: Mutex<()> = Mutex::new(());

async fn open(yaml: &str, timeout_ms: Option<u64>, retry_ms: Option<u64>, password: bool) -> Open {
    let env_guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    unsafe {
        match timeout_ms { Some(ms) => std::env::set_var("AWUI_CAPTURE_TIMEOUT_MS", ms.to_string()), None => std::env::remove_var("AWUI_CAPTURE_TIMEOUT_MS") }
        match retry_ms { Some(ms) => std::env::set_var("AWUI_CAPTURE_RETRY_MS", ms.to_string()), None => std::env::remove_var("AWUI_CAPTURE_RETRY_MS") }
    }
    // Outside /tmp and outside any git repo: the project bucket is "machine", as the TS tests' fixture cwd is.
    let base = if Path::new("/dev/shm").is_dir() { PathBuf::from("/dev/shm") } else { std::env::temp_dir() };
    let root = base.join(format!("awui-capture-{}-{}", std::process::id(), rand::random::<u64>()));
    for dir in ["home", "state", "project", "config"] { std::fs::create_dir_all(root.join(dir)).unwrap(); }
    let book = root.join("book");
    copy_dir(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/book"), &book);
    std::fs::write(root.join("config/config.yml"), yaml.replace("__BOOK__", &serde_json::to_string(&book.to_string_lossy()).unwrap())).unwrap();
    let home = root.join("home").to_string_lossy().to_string();
    let state_dir = root.join("state").to_string_lossy().to_string();
    let project = root.join("project").to_string_lossy().to_string();
    let config_dir = root.join("config").to_string_lossy().to_string();
    let env = Env::from_pairs(&[("HOME", &home), ("AWUI_CONFIG_DIR", &config_dir), ("AWUI_STATE_DIR", &state_dir), ("WORKSPACE_ROOTS", &project), ("AWUI_HERDR", "0"), ("AWUI_FAKE_DELAY_MS", "0"), ("AWUI_HARNESSES", "fake"), ("PI_MEMORY_DIR", "")]);
    let user_config = read_user_config(Some(&root.join("config"))).unwrap();
    let config = load_config(&env, user_config.as_ref().map(|read| &read.config)).unwrap();
    let fake_adapter: Arc<dyn Adapter> = Arc::new(FakeAdapter::new(Some("fake"), Some("Fake")));
    let chats = Arc::new(Chats::new());
    chats.set_self();
    let adapters = vec![fake_adapter.clone()];
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let orchestration = tokio::task::block_in_place(|| {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        runtime.block_on(OrchestrationService::open(chats.clone(), adapters.clone(), &config.state_dir, port, Arc::new(|| (Default::default(), Vec::new())), Arc::new(|_| {})))
    }).unwrap();
    let workspaces = tokio::task::block_in_place(|| {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        runtime.block_on(async { Workspaces::create(&[root.join("project")], root.join("home")).await.0 })
    });
    let runner = || awui_core::github::Runner::new("gh", "git");
    let options = AppOptions {
        config: config.clone(), web: Default::default(), secret: vec![7; 32],
        password: password.then(|| Arc::new(PasswordAuth::from_password_with_salt("alice", "correct horse battery", [3; 16]))),
        user_config, env, version: "test".into(), terminals: Arc::new(Terminals::new()),
        workspaces: Arc::new(workspaces), chats, harnesses: vec![fake_adapter.status()], adapters,
        orchestration: Some(orchestration),
        trees: Arc::new(awui_core::worktrees::ManagedWorktrees::new(runner())),
        stacks: Arc::new(awui_core::stacks::PrStacks::open(runner(), &config.state_dir.join("stacks.json"))),
        github: runner(), normalizer_transport: Arc::new(awui_http::normalizer::UreqTransport), log: Arc::new(|_| {}),
    };
    let (router, state) = build_app(options, InviteStore::open(None), Board::open(None), SavedPrompts::open(None));
    drop(env_guard);
    let listener = tokio::task::block_in_place(|| tokio::runtime::Handle::current().block_on(async { tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap() }));
    let address: SocketAddr = listener.local_addr().unwrap();
    let serve = tokio::spawn(async move { let _ = axum::serve(listener, router.into_make_service_with_connect_info::<SocketAddr>()).await; });
    Open { fixture: Fixture { root: root.clone(), base: format!("http://{address}"), state, serve, book, config_dir: root.join("config") } }
}

async fn request(base: &str, method: &str, path: &str, body: Option<Value>, cookie: Option<&str>, forwarded: Option<&str>) -> (u16, Value) {
    let (address, method, path) = (base.trim_start_matches("http://").to_string(), method.to_string(), path.to_string());
    let (cookie, forwarded) = (cookie.map(str::to_string), forwarded.map(str::to_string));
    tokio::task::spawn_blocking(move || {
        use std::io::{Read, Write};
        let mut tcp = std::net::TcpStream::connect(address).unwrap();
        tcp.set_read_timeout(Some(Duration::from_secs(15))).unwrap();
        let data = body.map_or(String::new(), |body| body.to_string());
        let mut head = format!("{method} {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n", data.len());
        if let Some(cookie) = cookie { head.push_str(&format!("cookie: {cookie}\r\n")); }
        if let Some(forwarded) = forwarded { head.push_str(&format!("x-forwarded-for: {forwarded}\r\n")); }
        tcp.write_all(format!("{head}\r\n{data}").as_bytes()).unwrap();
        let mut text = String::new();
        tcp.read_to_string(&mut text).unwrap();
        let status = text.lines().next().and_then(|line| line.split(' ').nth(1)).and_then(|code| code.parse().ok()).unwrap_or(0);
        let body = text.split("\r\n\r\n").nth(1).unwrap_or("{}");
        (status, serde_json::from_str(body).unwrap_or(json!({"transport": body})))
    }).await.unwrap()
}

async fn sign_in(base: &str) -> String {
    let (address, body) = (base.trim_start_matches("http://").to_string(), json!({"username":"alice","password":"correct horse battery"}).to_string());
    tokio::task::spawn_blocking(move || {
        use std::io::{Read, Write};
        let mut tcp = std::net::TcpStream::connect(address).unwrap();
        write!(tcp, "POST /api/login HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}", body.len()).unwrap();
        let mut text = String::new();
        tcp.read_to_string(&mut text).unwrap();
        let cookie = text.lines().find(|line| line.to_ascii_lowercase().starts_with("set-cookie:")).and_then(|line| line.split(':').nth(1)).and_then(|value| value.split(';').next()).map(|value| value.trim().to_string());
        cookie.unwrap_or_default()
    }).await.unwrap()
}

async fn open_chat(f: &Fixture, cookie: &str) -> String {
    let (status, workspace) = request(&f.base, "POST", "/api/workspaces/open", Some(json!({"path": f.root.join("project").to_string_lossy()})), Some(cookie), None).await;
    assert_eq!(status, 200, "{workspace}");
    let (status, created) = request(&f.base, "POST", "/api/chats", Some(json!({"harnessId":"fake","workspaceId":workspace["id"]})), Some(cookie), None).await;
    assert_eq!(status, 201, "{created}");
    let id = created["chatId"].as_str().unwrap().to_string();
    let until = Instant::now() + Duration::from_secs(8);
    while f.state.chats().get(&id).is_none_or(|chat| chat.status() != Status::Idle) {
        assert!(Instant::now() < until, "chat never went idle");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    id
}

async fn say(f: &Fixture, id: &str, cookie: &str, text: &str) {
    let (status, answer) = request(&f.base, "POST", &format!("/api/chats/{id}/messages"), Some(json!({"text": text})), Some(cookie), None).await;
    assert_eq!(status, 202, "{answer}");
    let until = Instant::now() + Duration::from_secs(8);
    while f.state.chats().get(id).is_none_or(|chat| chat.status() != Status::Idle) {
        assert!(Instant::now() < until, "chat never settled");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

async fn wait_status(f: &Fixture, cookie: &str, predicate: impl Fn(&Value) -> bool) -> Value {
    let mut last = Value::Null;
    for _ in 0..400 {
        let (status, body) = request(&f.base, "GET", "/api/memory/status", None, Some(cookie), None).await;
        assert_eq!(status, 200, "{body}");
        last = body["capture"].clone();
        if predicate(&last) { return last; }
        tokio::time::sleep(Duration::from_millis(15)).await;
    }
    panic!("capture status never matched: {last}");
}

fn capture_yaml(url: &str, extra: &str) -> String {
    format!("memory:\n  enabled: true\n  dir: __BOOK__\n  capture:\n    enabled: true\n    model: fake-model\n    base_url: {}\n    api_key: super-secret-capture-key\n{extra}", serde_json::to_string(url).unwrap())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn saves_a_note_and_its_journal_digest_from_a_settled_run_undoable() {
    let model = Model::start(Cluster::content(&json!({
        "ops": [{"op":"add","scope":"user","chapter":"preferences","section":"Storage","text":"The user wants the flock kept on .write.lock.","quote":"flock on .write.lock"}],
        "journal": ["Done: added the flock helper", "Next: port the store"]
    }).to_string()));
    let app = open(&capture_yaml(&model.url, ""), None, None, false).await;
    let f = &app.fixture;
    let cookie = sign_in(&f.base).await;
    let id = open_chat(f, &cookie).await;
    say(f, &id, &cookie, "Please keep the flock on .write.lock for the whole store write, that is what I prefer.").await;
    let cap = wait_status(f, &cookie, |c| c["last"].is_object()).await;
    assert_eq!(cap["usedThisHour"], 1);
    assert_eq!(cap["last"]["notes"], 1);
    assert_eq!(model.count(), 1);
    assert!(model.headers.lock().unwrap()[0].eq_ignore_ascii_case("bearer super-secret-capture-key"));
    let chapter = std::fs::read_to_string(app.fixture.book.join("user/preferences.md")).unwrap();
    assert!(chapter.contains("The user wants the flock kept on .write.lock."));
    let (_, changes) = request(&f.base, "GET", "/api/memory/changes", None, Some(&cookie), None).await;
    let rows = changes["changes"].as_array().unwrap();
    let note = rows.iter().find(|c| c["rel"] == "user/preferences.md" && c["undone"] == false).expect("note change");
    let (status, _) = request(&f.base, "POST", &format!("/api/memory/changes/{}/undo", note["id"].as_str().unwrap()), Some(json!({})), Some(&cookie), None).await;
    assert_eq!(status, 200);
    assert!(!std::fs::read_to_string(app.fixture.book.join("user/preferences.md")).unwrap().contains("The user wants the flock kept"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn writes_the_session_journal_digest_for_a_working_folder_and_records_both_undo_entries() {
    let model = Model::start(Cluster::content(&json!({
        "ops": [{"op":"add","scope":"project","chapter":"gotchas","section":"Storage","text":"The store keeps the flock on .write.lock."}],
        "journal": ["Done: added the flock helper", "Next: port the store"]
    }).to_string()));
    let app = open(&capture_yaml(&model.url, ""), None, None, false).await;
    let f = &app.fixture;
    let cookie = sign_in(&f.base).await;
    let id = open_chat(f, &cookie).await;
    // The test project folder is outside /tmp, so it maps to the "machine" bucket and a digest is written.
    say(f, &id, &cookie, "Please record how the memory book store lock is held.").await;
    let cap = wait_status(f, &cookie, |c| c["last"]["outcome"] == "saved").await;
    assert_eq!(cap["last"]["notes"], 1);
    assert_eq!(cap["last"]["bullets"], 2);
    let project = "machine";
    assert!(std::fs::read_to_string(app.fixture.book.join(format!("projects/{project}/gotchas.md"))).unwrap().contains("The store keeps the flock on .write.lock."));
    let journal_path = app.fixture.book.join(format!("projects/{project}/journal.md"));
    let journal = std::fs::read_to_string(&journal_path).unwrap();
    assert!(journal.contains("Done: added the flock helper"));
    assert!(journal.contains("Next: port the store"));
    assert!(journal.contains("[s:"), "{journal}");
    let (_, changes) = request(&f.base, "GET", "/api/memory/changes", None, Some(&cookie), None).await;
    let rows = changes["changes"].as_array().unwrap();
    let entry = rows.iter().find(|c| c["rel"] == format!("projects/{project}/journal.md") && c["undone"] == false).expect("journal change");
    let (status, _) = request(&f.base, "POST", &format!("/api/memory/changes/{}/undo", entry["id"].as_str().unwrap()), Some(json!({})), Some(&cookie), None).await;
    assert_eq!(status, 200);
    let after = std::fs::read_to_string(&journal_path).unwrap_or_default();
    assert!(!after.contains("Done: added the flock helper"), "{after}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_pasted_key_is_skipped_without_a_request_and_an_ack_is_skipped() {
    let model = Model::start(Cluster::content("{\"ops\":[],\"journal\":null}"));
    let app = open(&capture_yaml(&model.url, ""), None, None, false).await;
    let f = &app.fixture;
    let cookie = sign_in(&f.base).await;
    let id = open_chat(f, &cookie).await;
    say(f, &id, &cookie, "Here is my token sk-abcdefghijklmnop1234 for the API.").await;
    let cap = wait_status(f, &cookie, |c| c["last"]["outcome"] == "skipped").await;
    assert!(cap["last"]["detail"].as_str().unwrap().contains("credential"), "{cap}");
    assert_eq!(model.count(), 0);
    say(f, &id, &cookie, "go ahead").await;
    let cap = wait_status(f, &cookie, |c| c["last"]["detail"].as_str().is_some_and(|d| d.contains("acknowledgement"))).await;
    assert_eq!(cap["last"]["outcome"], "skipped");
    assert_eq!(model.count(), 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn off_by_default_makes_no_request_and_says_capture_is_off() {
    let model = Model::start(Cluster::content("{\"ops\":[],\"journal\":null}"));
    let app = open("memory:\n  enabled: true\n  dir: __BOOK__\n", None, None, false).await;
    let f = &app.fixture;
    let cookie = sign_in(&f.base).await;
    let (_, status) = request(&f.base, "GET", "/api/memory/status", None, Some(&cookie), None).await;
    assert_eq!(status["capture"]["available"], false);
    assert!(status["capture"]["reason"].as_str().unwrap().contains("capture"), "{status}");
    let id = open_chat(f, &cookie).await;
    say(f, &id, &cookie, "Remember that the user always prefers tabs over spaces in this project.").await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(model.count(), 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_second_run_sends_only_the_new_items() {
    let model = Model::start(Cluster::content("{\"ops\":[],\"journal\":null}"));
    let app = open(&capture_yaml(&model.url, ""), None, None, false).await;
    let f = &app.fixture;
    let cookie = sign_in(&f.base).await;
    let id = open_chat(f, &cookie).await;
    say(f, &id, &cookie, "First run: the user prefers the cobalt runner for deployment on this project.").await;
    wait_status(f, &cookie, |c| c["last"]["outcome"] == "nothing").await;
    say(f, &id, &cookie, "Second run: the user likes the marmoset palette for all of this project's UI.").await;
    // The spend is counted before the POST; wait for the answer itself, then the status.
    let until = Instant::now() + Duration::from_secs(5);
    while model.count() < 2 { assert!(Instant::now() < until, "no second request"); tokio::time::sleep(Duration::from_millis(10)).await; }
    let cap = wait_status(f, &cookie, |c| c["usedThisHour"] == 2 && c["last"]["outcome"] == "nothing" && c["last"]["at"].as_i64().is_some_and(|at| at > 0)).await;
    assert_eq!(cap["usedThisHour"], 2);
    assert_eq!(model.count(), 2);
    let requests = model.requests();
    let prompt = requests[1]["messages"][1]["content"].as_str().unwrap();
    let conversation = prompt.split("<conversation>").nth(1).unwrap().split("</conversation>").next().unwrap();
    assert!(conversation.contains("Second run"));
    assert!(!conversation.contains("First run"));
    // A chat whose marked item is gone (an edited prompt) sends its newest turn only again.
    let items = |n: usize| vec![
        json!({"kind":"user","id":format!("old-{n}"),"text":"An old prompt from before, long enough to capture."}),
        json!({"kind":"assistant","id":format!("olda-{n}"),"text":"old answer","thinking":"","streaming":false}),
        json!({"kind":"user","id":format!("u-{n}"),"text":format!("Newest prompt number {n}, long enough to capture.")}),
        json!({"kind":"assistant","id":format!("a-{n}"),"text":"new answer","thinking":"","streaming":false}),
    ];
    for n in 1..=2 {
        f.state.capture_queue().note_settled(awui_http::capture::SettledWork { chat_id: "edited".into(), cwd: "/nonexistent-awui-capture-project".into(), items: items(n), title: "t".into(), sid: Some("abcd-1234".into()), secret_values: Vec::new() });
        let until = Instant::now() + Duration::from_secs(8);
        while model.count() < 2 + n { assert!(Instant::now() < until, "no request for turn {n}"); tokio::time::sleep(Duration::from_millis(10)).await; }
        let body = model.requests()[2 + n - 1].to_string();
        assert!(body.contains(&format!("Newest prompt number {n}")), "{body}");
        assert!(!body.contains("An old prompt from before"), "{body}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_refused_key_is_a_failure_the_cap_skips_429_retries_and_timeout_fails() {
    // 401 is a reported failure, not an empty answer.
    let model = Model::start(Cluster::queue(vec![(401, "{}".into(), 0)]));
    let app = open(&capture_yaml(&model.url, ""), None, None, false).await;
    let f = &app.fixture;
    let cookie = sign_in(&f.base).await;
    let id = open_chat(f, &cookie).await;
    say(f, &id, &cookie, "This is a long enough user message to be captured with a bad key.").await;
    // Wait for the request to actually land before reading the status.
    let until = Instant::now() + Duration::from_secs(5);
    while model.count() < 1 { assert!(Instant::now() < until, "no capture request"); tokio::time::sleep(Duration::from_millis(10)).await; }
    let cap = wait_status(f, &cookie, |c| c["last"]["outcome"] == "failed").await;
    assert_eq!(cap["last"]["detail"], "The capture model answered HTTP 401.");
    drop(app);

    // The hourly cap skips past the limit.
    let model = Model::start(Cluster::content("{\"ops\":[],\"journal\":null}"));
    let app = open(&capture_yaml(&model.url, "    max_per_hour: 1\n"), None, None, false).await;
    let f = &app.fixture;
    let cookie = sign_in(&f.base).await;
    let id = open_chat(f, &cookie).await;
    say(f, &id, &cookie, "First run with enough user words to be worth capturing.").await;
    wait_status(f, &cookie, |c| c["last"]["outcome"] == "nothing").await;
    say(f, &id, &cookie, "Second run with enough user words to be worth capturing again.").await;
    let cap = wait_status(f, &cookie, |c| c["last"]["outcome"] == "skipped").await;
    assert!(cap["last"]["detail"].as_str().unwrap().contains("hourly capture limit"), "{cap}");
    assert_eq!(model.count(), 1);
    drop(app);

    // 429 then success still saves the capture.
    let model = Model::start(Cluster::queue(vec![(429, "slow down".into(), 0), (200, model_reply(&json!({"ops":[{"op":"add","scope":"user","chapter":"preferences","section":"Style","text":"The user prefers the marmoset palette.","quote":"marmoset palette"}],"journal":null}).to_string()), 0)]));
    let app = open(&capture_yaml(&model.url, ""), None, Some(5), false).await;
    let f = &app.fixture;
    let cookie = sign_in(&f.base).await;
    let id = open_chat(f, &cookie).await;
    say(f, &id, &cookie, "I really prefer the marmoset palette for everything in this project.").await;
    let cap = wait_status(f, &cookie, |c| c["last"]["outcome"] == "saved").await;
    assert_eq!(cap["last"]["notes"], 1);
    assert_eq!(model.count(), 2);
    drop(app);

    // A slow model fails on the timeout without writing anything.
    let model = Model::start(Cluster::queue(vec![(200, model_reply(&json!({"ops":[{"op":"add","scope":"user","chapter":"preferences","section":"Style","text":"The user prefers tabs."}],"journal":[]}).to_string()), 300)]));
    let app = open(&capture_yaml(&model.url, ""), Some(40), None, false).await;
    let f = &app.fixture;
    let cookie = sign_in(&f.base).await;
    let id = open_chat(f, &cookie).await;
    say(f, &id, &cookie, "I prefer tabs over spaces in this project's code, please remember that.").await;
    let cap = wait_status(f, &cookie, |c| c["last"]["outcome"] == "failed").await;
    assert!(cap["last"]["detail"].as_str().unwrap().to_lowercase().contains("time"), "{cap}");
    let prefs = std::fs::read_to_string(app.fixture.book.join("user/preferences.md")).unwrap();
    assert!(!prefs.contains("The user prefers tabs."));
    tokio::time::sleep(Duration::from_millis(350)).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn turned_off_mid_answer_writes_nothing_and_side_writer_board_chats_skip() {
    let cluster = Cluster::content(&json!({"ops":[{"op":"add","scope":"user","chapter":"preferences","section":"Style","text":"The user prefers the marmoset palette."}],"journal":null}).to_string());
    let model = Model::start(cluster.clone());
    let app = open(&capture_yaml(&model.url, ""), None, None, false).await;
    let f = &app.fixture;
    let cookie = sign_in(&f.base).await;
    let id = open_chat(f, &cookie).await;
    {
        let config_path = app.fixture.config_dir.join("config.yml");
        let book = app.fixture.book.to_string_lossy().to_string();
        // Turn capture off after the server read its config but before the model answers.
        *cluster.before_reply.lock().unwrap() = Some(Arc::new(move || {
            let _ = std::fs::write(&config_path, format!("memory:\n  enabled: false\n  dir: {}\n", serde_json::to_string(&book).unwrap()));
        }));
    }
    say(f, &id, &cookie, "I quite like the marmoset palette for this project's user interface.").await;
    let cap = wait_status(f, &cookie, |c| c["last"]["outcome"] == "skipped").await;
    assert!(cap["last"]["detail"].as_str().unwrap().contains("turned off"), "{cap}");
    assert!(!std::fs::read_to_string(app.fixture.book.join("user/preferences.md")).unwrap().contains("marmoset palette"));
    drop(app);

    // Writer and Board chats skip capture (a side chat and a purpose chat are not captured either).
    let model = Model::start(Cluster::content("{\"ops\":[],\"journal\":null}"));
    let app = open(&capture_yaml(&model.url, ""), None, None, false).await;
    let f = &app.fixture;
    let cookie = sign_in(&f.base).await;
    let workspace = request(&f.base, "POST", "/api/workspaces/open", Some(json!({"path": f.root.join("project").to_string_lossy()})), Some(&cookie), None).await.1;
    let ws = f.state.workspaces().get(workspace["id"].as_str().unwrap()).await.unwrap();
    let adapter = f.state.adapter_for("fake").unwrap();
    let writer = f.state.chats().create_with(adapter.as_ref(), ws.clone(), None, Vec::new());
    writer.hide();
    writer.mark_purpose();
    writer.send("writer chat has plenty of words for a capture");
    let until = Instant::now() + Duration::from_secs(5);
    while writer.status() != Status::Idle { assert!(Instant::now() < until); tokio::time::sleep(Duration::from_millis(10)).await; }
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(model.count(), 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn status_never_holds_the_key_and_settings_read_it_back_as_a_flag_and_only_this_machine_changes_them() {
    let model = Model::start(Cluster::content("{\"ops\":[],\"journal\":null}"));
    let app = open(&capture_yaml(&model.url, ""), None, None, true).await;
    let f = &app.fixture;
    let cookie = sign_in(&f.base).await;
    let (_, status) = request(&f.base, "GET", "/api/memory/status", None, Some(&cookie), None).await;
    assert!(!status.to_string().contains("super-secret-capture-key"));
    let (_, settings) = request(&f.base, "GET", "/api/settings", None, Some(&cookie), None).await;
    assert_eq!(settings["values"]["memoryCaptureHasKey"], true);
    assert!(!settings["values"].to_string().contains("super-secret-capture-key"));
    let (status, saved) = request(&f.base, "PUT", "/api/settings", Some(json!({"memoryCaptureModel":"second-model","memoryCaptureMaxPerHour":5,"memoryCaptureTtlDays":0})), Some(&cookie), None).await;
    assert_eq!(status, 200, "{saved}");
    assert_eq!(saved["values"]["memoryCaptureModel"], "second-model");
    assert_eq!(saved["values"]["memoryCaptureMaxPerHour"], 5);
    assert_eq!(saved["values"]["memoryCaptureTtlDays"], 0);
    assert_eq!(saved["values"]["memoryCaptureHasKey"], true);
    // A blank key save keeps the stored key; "-" clears it.
    let (_, blank) = request(&f.base, "PUT", "/api/settings", Some(json!({"memoryCaptureApiKey":""})), Some(&cookie), None).await;
    assert_eq!(blank["values"]["memoryCaptureHasKey"], true);
    let (_, cleared) = request(&f.base, "PUT", "/api/settings", Some(json!({"memoryCaptureApiKey":"-"})), Some(&cookie), None).await;
    assert_eq!(cleared["values"]["memoryCaptureHasKey"], false);
    // A proxied request is not on this machine: even signed in, the capture fields are refused.
    let login = (|| {
        let address = f.base.trim_start_matches("http://").to_string();
        let body = json!({"username":"alice","password":"correct horse battery"}).to_string();
        std::net::TcpStream::connect(address).ok().map(|mut tcp| {
            use std::io::{Read, Write};
            let _ = write!(tcp, "POST /api/login HTTP/1.1\r\nHost: 127.0.0.1\r\nX-Forwarded-For: 10.0.0.9\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}", body.len());
            let mut text = String::new();
            let _ = tcp.read_to_string(&mut text);
            text.lines().find(|line| line.to_ascii_lowercase().starts_with("set-cookie:")).and_then(|line| line.split(':').nth(1)).and_then(|value| value.split(';').next()).map(|value| value.trim().to_string())
        }).flatten()
    })();
    let proxied_cookie = login.unwrap_or_default();
    let (status, proxied) = request(&f.base, "PUT", "/api/settings", Some(json!({"memoryCaptureModel":"other"})), Some(&proxied_cookie), Some("10.0.0.9")).await;
    assert_eq!(status, 403, "{proxied}");
    assert_eq!(proxied["code"], "local_only");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn journal_expiry_without_a_model_keeps_old_digests_and_with_a_model_promotes_then_drops() {
    // Without a model, memory alone never deletes what Pi wrote.
    let app = open("memory:\n  enabled: true\n  dir: __BOOK__\n", None, None, false).await;
    let f = &app.fixture;
    let journal_path = f.book.join("projects/machine/journal.md");
    std::fs::create_dir_all(f.book.join("projects/machine")).unwrap();
    std::fs::write(&journal_path, "---\nsummary: Recent sessions — what was done, tried and left open (expires)\n---\n# Journal\n\n## 2020-01-01 · Old session [s:old00001]\n- 2020-01-01 · Done: old work.\n").unwrap();
    let cookie = sign_in(&f.base).await;
    let id = open_chat(f, &cookie).await;
    say(f, &id, &cookie, "which palette do I like").await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(std::fs::read_to_string(&journal_path).unwrap().contains("Old session"));
    drop(app);

    // With a model, promotion runs first and a failed promotion keeps the digests.
    let first = Model::start(Cluster::content("offline"));
    let app = open(&capture_yaml(&first.url, ""), None, None, false).await;
    let f = &app.fixture;
    let journal_path = f.book.join("projects/machine/journal.md");
    std::fs::create_dir_all(f.book.join("projects/machine")).unwrap();
    std::fs::write(&journal_path, "---\nsummary: Recent sessions — what was done, tried and left open (expires)\n---\n# Journal\n\n## 2020-01-01 · Old session [s:old00001]\n- 2020-01-01 · Next: verify.\n").unwrap();
    let cookie = sign_in(&f.base).await;
    let id = open_chat(f, &cookie).await;
    say(f, &id, &cookie, "which palette do I like").await;
    let until = Instant::now() + Duration::from_secs(5);
    while first.count() < 1 { assert!(Instant::now() < until, "no promotion request"); tokio::time::sleep(Duration::from_millis(10)).await; }
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert!(std::fs::read_to_string(&journal_path).unwrap().contains("Old session"));
    drop(app);

    // A new server start with a valid reply promotes and drops it.
    let second = Model::start(Cluster::content(&json!({"ops":[{"op":"add","scope":"project","chapter":"decisions","section":"Storage","text":"Keep the verify step."}]}).to_string()));
    let app = open(&capture_yaml(&second.url, ""), None, None, false).await;
    let f = &app.fixture;
    let journal_path = f.book.join("projects/machine/journal.md");
    std::fs::create_dir_all(f.book.join("projects/machine")).unwrap();
    std::fs::write(&journal_path, "---\nsummary: Recent sessions — what was done, tried and left open (expires)\n---\n# Journal\n\n## 2020-01-01 · Old session [s:old00001]\n- 2020-01-01 · Next: verify.\n").unwrap();
    let cookie = sign_in(&f.base).await;
    let id = open_chat(f, &cookie).await;
    say(f, &id, &cookie, "which palette do I like").await;
    let until = Instant::now() + Duration::from_secs(5);
    while std::fs::read_to_string(&journal_path).unwrap_or_default().contains("Old session") {
        assert!(Instant::now() < until, "digest never expired");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let decisions = std::fs::read_to_string(f.book.join("projects/machine/decisions.md")).unwrap();
    assert!(decisions.contains("Keep the verify step."));
    let (_, changes) = request(&f.base, "GET", "/api/memory/changes", None, Some(&cookie), None).await;
    let rows = changes["changes"].as_array().unwrap();
    assert!(rows.iter().any(|c| c["rel"] == "projects/machine/journal.md" && c["note"].as_str().unwrap_or("").contains("expired 1")), "{changes}");
}
