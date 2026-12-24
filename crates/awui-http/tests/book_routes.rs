//! The memory book through the real router: disabled by default with nothing
//! created on disk, then every route with a config.yml that turns it on, the
//! chat.read / chat.write grants, note ops with undo and its conflict refusal,
//! confinement, bounds, and the settings block.
#![cfg(unix)]
use std::path::{Path, PathBuf};
use std::sync::Arc;

use awui_core::config::{Env, load_config};
use awui_core::saved_prompts::SavedPrompts;
use awui_core::user_config::read_user_config;
use awui_core::workspaces::Workspaces;
use awui_harness::chats::Chats;
use awui_harness::fake::FakeAdapter;
use awui_harness::types::Adapter;
use awui_http::app::{AppOptions, AppState, build_app};
use awui_http::boards::Board;
use awui_http::invites::InviteStore;
use awui_http::security::PasswordAuth;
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
        let root = std::env::temp_dir().join(format!("awui-book-routes-{}", rand::random::<u64>()));
        for dir in ["home", "state", "project", "config"] {
            std::fs::create_dir_all(root.join(dir)).unwrap();
        }
        Self(root)
    }
    fn copy_fixture(&self) -> PathBuf {
        let book = self.0.join("book");
        let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/book");
        copy_dir(&fixture, &book);
        book
    }
}
impl Drop for Temporary {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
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

struct Fixture {
    temporary: Temporary,
    router: Router,
    state: AppState,
    invite_id: String,
    invite_secret: String,
}

async fn fixture(config_yaml: Option<&str>) -> Fixture {
    let temporary = Temporary::new();
    let root = &temporary.0;
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let config_dir = root.join("config");
    if let Some(yaml) = config_yaml {
        std::fs::write(config_dir.join("config.yml"), yaml).unwrap();
    }
    let mut pairs = vec![
        ("HOST", "127.0.0.1".to_string()),
        ("PORT", port.to_string()),
        ("HOME", root.join("home").to_string_lossy().to_string()),
        ("AWUI_CONFIG_DIR", config_dir.to_string_lossy().to_string()),
        ("AWUI_STATE_DIR", root.join("state").to_string_lossy().to_string()),
        ("WORKSPACE_ROOTS", root.join("project").to_string_lossy().to_string()),
        ("ALLOWED_HOSTS", "desk.ts.net".to_string()),
        ("AWUI_HERDR", "0".to_string()),
        ("AWUI_FAKE_DELAY_MS", "0".to_string()),
        ("AWUI_HARNESSES", "fake".to_string()),
    ];
    if config_yaml.is_none() {
        // No settings folder, as a test's app: memory is off and its path is the home's book.
        pairs.retain(|(k, _)| *k != "AWUI_CONFIG_DIR");
        pairs.push(("AWUI_CONFIG_DIR", "".to_string()));
    }
    let pair_refs: Vec<(&str, &str)> = pairs.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let env = Env::from_pairs(&pair_refs);
    let user_config = read_user_config(env.get("AWUI_CONFIG_DIR").filter(|d| !d.is_empty()).map(Path::new)).unwrap();
    let config = load_config(&env, user_config.as_ref().map(|read| &read.config)).unwrap();
    let (workspaces, warnings) = Workspaces::create(&[root.join("project")], root.join("home")).await;
    assert!(warnings.is_empty(), "{warnings:?}");
    let adapter: Arc<dyn Adapter> = Arc::new(FakeAdapter::default());
    let chats = Arc::new(Chats::new());
    chats.set_self();
    let runner = || awui_core::github::Runner::new("gh", "git");
    let invites = InviteStore::open(None);
    let (invite, invite_secret) = invites.create("Reader", &["chat.read".to_string()]);
    let options = AppOptions {
        config: config.clone(),
        web: Default::default(),
        secret: vec![7; 32],
        password: Some(Arc::new(PasswordAuth::from_password_with_salt("test", "test", [1; 16]))),
        user_config,
        env,
        version: "test".into(),
        terminals: Arc::new(Terminals::new()),
        workspaces: Arc::new(workspaces),
        chats,
        harnesses: vec![adapter.status()],
        adapters: vec![adapter.clone()],
        orchestration: None,
        trees: Arc::new(awui_core::worktrees::ManagedWorktrees::new(runner())),
        stacks: Arc::new(awui_core::stacks::PrStacks::open(runner(), &config.state_dir.join("stacks.json"))),
        github: runner(),
        normalizer_transport: Arc::new(awui_http::normalizer::UreqTransport),
        log: Arc::new(|_| {}),
    };
    let (router, state) = build_app(options, invites, Board::open(None), SavedPrompts::open(None));
    Fixture { temporary, router, state, invite_id: invite.id, invite_secret }
}

async fn call(router: &Router, method: &str, path: &str, host: &str, cookie: Option<&str>, body: Option<Value>) -> (StatusCode, Value) {
    let mut builder = Request::builder().method(method).uri(path).header("host", host);
    if let Some(cookie) = cookie {
        builder = builder.header("cookie", cookie);
    }
    let body = body.map_or_else(String::new, |body| body.to_string());
    let request = builder.header("content-type", "application/json").header("content-length", body.len()).body(Body::from(body)).unwrap();
    let response = router.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (status, serde_json::from_slice(&bytes).unwrap_or_else(|_| json!({"raw": String::from_utf8_lossy(&bytes)})))
}

async fn cookie_for(router: &Router, body: Value) -> String {
    let body = body.to_string();
    let request = Request::builder()
        .method("POST")
        .uri("/api/login")
        .header("host", "desk.ts.net")
        .header("content-type", "application/json")
        .header("content-length", body.len())
        .body(Body::from(body))
        .unwrap();
    let response = router.clone().oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK, "sign-in failed: {:?}", response.status());
    response
        .headers()
        .get("set-cookie")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(';').next())
        .map(str::to_string)
        .expect("a session cookie")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn memory_is_off_by_default_and_creates_nothing() {
    let f = fixture(None).await;
    let owner = cookie_for(&f.router, json!({"username": "test", "password": "test"})).await;
    let (status, body) = call(&f.router, "GET", "/api/memory/status", "desk.ts.net", Some(&owner), None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["enabled"], false);
    assert_eq!(body["path"], "");
    assert_eq!(body["chapters"], 0);
    assert_eq!(body["embeddings"]["enabled"], false);
    assert!(body["embeddings"]["reason"].as_str().unwrap().contains("BM25"));
    for (method, path, payload) in [
        ("GET", "/api/memory", None),
        ("GET", "/api/memory/chapter?rel=user/preferences.md", None),
        ("POST", "/api/memory/notes", Some(json!({"op": "add", "scope": "user", "chapter": "x", "section": "S", "text": "Fact."}))),
        ("POST", "/api/memory/appendix", Some(json!({"scope": "user", "summary": "S", "text": "Body"}))),
        ("GET", "/api/memory/changes", None),
    ] {
        let (status, body) = call(&f.router, method, path, "desk.ts.net", Some(&owner), payload).await;
        assert_eq!(status, StatusCode::CONFLICT, "{method} {path}: {body}");
        assert_eq!(body["code"], "memory_off", "{method} {path}");
    }
    // No book was created under the home: no ~/.pi at all.
    assert!(!f.temporary.0.join("home/.pi").exists());
    // Settings defaults: off and blank dir.
    let (_, settings) = call(&f.router, "GET", "/api/settings", "desk.ts.net", Some(&owner), None).await;
    assert_eq!(settings["values"]["memoryEnabled"], false);
    assert_eq!(settings["values"]["memoryDir"], "");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn enabled_book_lists_searches_reads_and_writes_with_undo() {
    let temporary = Temporary::new();
    let book = temporary.copy_fixture();
    let yaml = format!("memory:\n  enabled: true\n  dir: {}\n", serde_json::to_string(&book.to_string_lossy()).unwrap());
    let f = fixture(Some(&yaml)).await;
    let owner = cookie_for(&f.router, json!({"username": "test", "password": "test"})).await;
    let host = "desk.ts.net";
    let (status, body) = call(&f.router, "GET", "/api/memory/status", host, Some(&owner), None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["enabled"], true);
    assert_eq!(body["path"], book.to_string_lossy().as_ref());
    assert_eq!(body["chapters"], 4);
    assert_eq!(body["appendices"], 1);
    assert_eq!(body["journalDigests"], 2);

    let (_, listed) = call(&f.router, "GET", "/api/memory?scope=all", host, Some(&owner), None).await;
    let rels: Vec<&str> = listed["chapters"].as_array().unwrap().iter().map(|c| c["rel"].as_str().unwrap()).collect();
    assert!(rels.contains(&"user/preferences.md"));
    assert!(listed["appendices"].as_array().unwrap().iter().any(|a| a["rel"] == "user/appendix/debug-session.md"));
    let (_, searched) = call(&f.router, "GET", "/api/memory?scope=all&query=Neovim", host, Some(&owner), None).await;
    assert!(searched["hits"].as_array().unwrap().iter().any(|h| h["rel"] == "user/preferences.md" && h["section"] == "Editor"));
    let (status, chapter) = call(&f.router, "GET", "/api/memory/chapter?rel=user/preferences.md", host, Some(&owner), None).await;
    assert_eq!(status, StatusCode::OK, "{chapter}");
    let disk = std::fs::read_to_string(book.join("user/preferences.md")).unwrap();
    assert_eq!(chapter["text"], disk);
    assert_eq!(chapter["hash"].as_str().unwrap().len(), 64);

    let before = disk;
    let (_, added) = call(&f.router, "POST", "/api/memory/notes", host, Some(&owner), Some(json!({"op": "add", "scope": "user", "chapter": "preferences", "section": "Workflow", "text": "Runs tests before committing."}))).await;
    assert_eq!(added["ok"], true, "{added}");
    assert_eq!(added["rel"], "user/preferences.md");
    let change_id = added["changeId"].as_str().unwrap().to_string();
    assert_eq!(added["undo"]["undone"], false);
    let after_add = std::fs::read_to_string(book.join("user/preferences.md")).unwrap();
    assert!(after_add.contains("Runs tests before committing."));

    let (_, edited) = call(&f.router, "POST", "/api/memory/notes", host, Some(&owner), Some(json!({"op": "update", "old": "Runs tests before committing.", "text": "Runs typecheck and tests before committing."}))).await;
    assert_eq!(edited["ok"], true, "{edited}");
    let edit_id = edited["changeId"].as_str().unwrap().to_string();
    let (status, undone) = call(&f.router, "POST", &format!("/api/memory/changes/{edit_id}/undo"), host, Some(&owner), None).await;
    assert_eq!(status, StatusCode::OK, "{undone}");
    assert_eq!(std::fs::read_to_string(book.join("user/preferences.md")).unwrap(), after_add);

    // A later change makes the older undo refuse rather than overwrite it.
    let (_, later) = call(&f.router, "POST", "/api/memory/notes", host, Some(&owner), Some(json!({"op": "add", "scope": "user", "chapter": "preferences", "section": "Workflow", "text": "Another fact."}))).await;
    let later_id = later["changeId"].as_str().unwrap().to_string();
    let (status, conflict) = call(&f.router, "POST", &format!("/api/memory/changes/{change_id}/undo"), host, Some(&owner), None).await;
    assert_eq!(status, StatusCode::CONFLICT, "{conflict}");
    assert_eq!(conflict["code"], "changed_since");
    assert!(conflict["error"].as_str().unwrap().contains("changed since"));
    assert!(std::fs::read_to_string(book.join("user/preferences.md")).unwrap().contains("Another fact."));
    call(&f.router, "POST", &format!("/api/memory/changes/{later_id}/undo"), host, Some(&owner), None).await;
    let (status, _) = call(&f.router, "POST", &format!("/api/memory/changes/{change_id}/undo"), host, Some(&owner), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(std::fs::read_to_string(book.join("user/preferences.md")).unwrap(), before);
    let (status, again) = call(&f.router, "POST", &format!("/api/memory/changes/{change_id}/undo"), host, Some(&owner), None).await;
    assert_eq!(status, StatusCode::CONFLICT, "{again}");
    assert_eq!(again["code"], "already_undone");

    let (_, changes) = call(&f.router, "GET", "/api/memory/changes", host, Some(&owner), None).await;
    assert!(changes["changes"].as_array().unwrap().len() >= 3);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn appendices_and_refusals_and_bounds() {
    let temporary = Temporary::new();
    let book = temporary.copy_fixture();
    let yaml = format!("memory:\n  enabled: true\n  dir: {}\n", serde_json::to_string(&book.to_string_lossy()).unwrap());
    let f = fixture(Some(&yaml)).await;
    let owner = cookie_for(&f.router, json!({"username": "test", "password": "test"})).await;
    let host = "desk.ts.net";
    let (_, saved) = call(&f.router, "POST", "/api/memory/appendix", host, Some(&owner), Some(json!({"scope": "user", "title": "Debug log", "summary": "A stale cache", "text": "token: abcdefghijkl was bad"}))).await;
    assert_eq!(saved["ok"], true, "{saved}");
    assert_eq!(saved["rel"], "user/appendix/debug-log.md");
    let (_, read) = call(&f.router, "GET", "/api/memory/chapter?rel=user/appendix/debug-log.md", host, Some(&owner), None).await;
    assert!(read["text"].as_str().unwrap().contains("[redacted]"));
    let (_, deleted) = call(&f.router, "DELETE", "/api/memory/appendix", host, Some(&owner), Some(json!({"rel": "user/appendix/debug-log.md"}))).await;
    assert_eq!(deleted["ok"], true, "{deleted}");
    let (status, _) = call(&f.router, "GET", "/api/memory/chapter?rel=user/appendix/debug-log.md", host, Some(&owner), None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = call(&f.router, "POST", &format!("/api/memory/changes/{}/undo", deleted["changeId"].as_str().unwrap()), host, Some(&owner), None).await;
    assert_eq!(status, StatusCode::OK);

    // Ambiguous delete and reword come back as ok:false sentences.
    call(&f.router, "POST", "/api/memory/notes", host, Some(&owner), Some(json!({"op": "add", "scope": "user", "chapter": "preferences", "section": "Workflow", "text": "Use the cobalt runner for tests."}))).await;
    call(&f.router, "POST", "/api/memory/notes", host, Some(&owner), Some(json!({"op": "add", "scope": "user", "chapter": "preferences", "section": "Workflow", "text": "The cobalt runner is on the fast box."}))).await;
    let (_, ambiguous) = call(&f.router, "POST", "/api/memory/notes", host, Some(&owner), Some(json!({"op": "delete", "old": "cobalt runner"}))).await;
    assert_eq!(ambiguous["ok"], false);
    assert!(ambiguous["note"].as_str().unwrap().starts_with("refused: 2 notes contain that"));
    assert_eq!(ambiguous["changeId"], Value::Null);
    let (_, reword) = call(&f.router, "POST", "/api/memory/notes", host, Some(&owner), Some(json!({"op": "update", "old": "The cobalt runner is on the fast box.", "text": "On the fast box is the cobalt runner."}))).await;
    assert_eq!(reword["ok"], false);
    assert_eq!(reword["note"], "refused: only rewords the note");

    // Validation: unknown field, bad op, over-long fields, bad paths.
    let (status, _) = call(&f.router, "POST", "/api/memory/notes", host, Some(&owner), Some(json!({"op": "bogus"}))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = call(&f.router, "POST", "/api/memory/notes", host, Some(&owner), Some(json!({"op": "add", "scope": "user", "chapter": "x", "section": "S", "text": "Fact.", "extra": 1}))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = call(&f.router, "POST", "/api/memory/notes", host, Some(&owner), Some(json!({"op": "add", "scope": "user", "chapter": "x", "section": "S", "text": "x".repeat(601)}))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = call(&f.router, "GET", &format!("/api/memory?query={}", "q".repeat(501)), host, Some(&owner), None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    for rel in ["../../etc/passwd", "/etc/passwd", "user/../user/a.md", &format!("user/{}.md", "a".repeat(201))] {
        let (status, body) = call(&f.router, "GET", &format!("/api/memory/chapter?rel={rel}"), host, Some(&owner), None).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{rel}: {body}");
    }
    let (status, _) = call(&f.router, "POST", "/api/memory/changes/not-a-change-id/undo", host, Some(&owner), None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = call(&f.router, "POST", "/api/memory/changes/deadbeef-0000/undo", host, Some(&owner), None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    // A symlink chapter out of the root refuses.
    let outside = temporary.0.join("outside.md");
    std::fs::write(&outside, "outside").unwrap();
    std::fs::remove_file(book.join("user/hand-edited.md")).unwrap();
    std::os::unix::fs::symlink(&outside, book.join("user/hand-edited.md")).unwrap();
    let (status, body) = call(&f.router, "GET", "/api/memory/chapter?rel=user/hand-edited.md", host, Some(&owner), None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["code"], "bad_rel");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn grants_require_chat_read_and_chat_write_and_settings_save_the_block() {
    let f = fixture(Some("allowed_hosts: [desk.ts.net]\n")).await;
    let host = "desk.ts.net";
    // The reader invitation holds chat.read only.
    let reader = cookie_for(&f.router, json!({"invite": f.invite_id, "inviteSecret": f.invite_secret})).await;
    let (status, _) = call(&f.router, "GET", "/api/memory/status", host, Some(&reader), None).await;
    assert_eq!(status, StatusCode::OK);
    let (status, body) = call(&f.router, "POST", "/api/memory/notes", host, Some(&reader), Some(json!({"op": "add", "scope": "user", "chapter": "x", "section": "S", "text": "Fact."}))).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    assert_eq!(body["grant"], "chat.write");
    // No session: 401.
    let (status, _) = call(&f.router, "GET", "/api/memory/status", host, None, None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    // Settings save the memory block to config.yml (off by default).
    let owner = cookie_for(&f.router, json!({"username": "test", "password": "test"})).await;
    let book = f.temporary.0.join("book");
    let (status, saved) = call(&f.router, "PUT", "/api/settings", host, Some(&owner), Some(json!({"memoryEnabled": true, "memoryDir": book.to_string_lossy()}))).await;
    assert_eq!(status, StatusCode::OK, "{saved}");
    assert_eq!(saved["values"]["memoryEnabled"], true);
    assert_eq!(saved["values"]["memoryDir"], book.to_string_lossy().as_ref());
    let file = std::fs::read_to_string(f.temporary.0.join("config/config.yml")).unwrap();
    assert!(file.contains("memory:"));
    assert!(file.contains("enabled: true"));
    let (_, off) = call(&f.router, "PUT", "/api/settings", host, Some(&owner), Some(json!({"memoryEnabled": false, "memoryDir": ""}))).await;
    assert_eq!(off["values"]["memoryEnabled"], false);
    assert_eq!(off["values"]["memoryDir"], "");
    let _ = &f.state;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn two_concurrent_requests_keep_both_change_records() {
    let temporary = Temporary::new();
    let book = temporary.copy_fixture();
    let yaml = format!("memory:\n  enabled: true\n  dir: {}\n", serde_json::to_string(&book.to_string_lossy()).unwrap());
    let f = fixture(Some(&yaml)).await;
    let owner = cookie_for(&f.router, json!({"username": "test", "password": "test"})).await;
    let host = "desk.ts.net";
    let router_a = f.router.clone();
    let owner_a = owner.clone();
    let one = tokio::spawn(async move {
        call(&router_a, "POST", "/api/memory/notes", host, Some(&owner_a), Some(json!({"op": "add", "scope": "user", "chapter": "preferences", "section": "Workflow", "text": "Concurrent one."}))).await
    });
    let router_b = f.router.clone();
    let owner_b = owner.clone();
    let two = tokio::spawn(async move {
        call(&router_b, "POST", "/api/memory/notes", host, Some(&owner_b), Some(json!({"op": "add", "scope": "user", "chapter": "preferences", "section": "Workflow", "text": "Concurrent two."}))).await
    });
    let (status_a, body_a) = one.await.unwrap();
    let (status_b, body_b) = two.await.unwrap();
    assert_eq!(status_a, StatusCode::OK, "{body_a}");
    assert_eq!(status_b, StatusCode::OK, "{body_b}");
    let chapter = std::fs::read_to_string(book.join("user/preferences.md")).unwrap();
    assert!(chapter.contains("Concurrent one."), "{chapter}");
    assert!(chapter.contains("Concurrent two."), "{chapter}");
    let (_, changes) = call(&f.router, "GET", "/api/memory/changes", host, Some(&owner), None).await;
    let list = changes["changes"].as_array().unwrap();
    let notes: Vec<&str> = list.iter().filter_map(|c| c["note"].as_str()).collect();
    assert!(list.len() >= 2, "{changes}");
    let ids: Vec<&str> = list.iter().filter_map(|c| c["id"].as_str()).collect();
    assert!(ids.contains(&body_a["changeId"].as_str().unwrap()));
    assert!(ids.contains(&body_b["changeId"].as_str().unwrap()));
    let _ = notes;
}
