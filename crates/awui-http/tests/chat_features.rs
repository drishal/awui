//! Checkpoint turns, account/commands/models responses, and second-opinion persistence
//! through the real HTTP router and deterministic fake harness. No model CLI or fixed port.
use std::{io::{Read, Write}, net::SocketAddr, path::{Path, PathBuf}, sync::Arc, time::{Duration, Instant}};
use awui_core::{config::{Env, load_config}, workspaces::{WorkspaceInfo, Workspaces}};
use awui_harness::{chats::{Chats, Status}, fake::FakeAdapter, types::Adapter};
use awui_http::{app::{AppOptions, AppState, build_app}, boards::Board, invites::InviteStore};
use serde_json::{Value, json};
use base64::Engine as _;

struct Fixture { root: PathBuf, base: String, state: AppState, workspace: WorkspaceInfo, handle: tokio::task::JoinHandle<()> }
impl Drop for Fixture { fn drop(&mut self) { self.handle.abort(); let _ = std::fs::remove_dir_all(&self.root); } }
fn runner() -> awui_core::github::Runner { awui_core::github::Runner::new("gh", "git") }
async fn fixture() -> Fixture {
    let root = std::env::temp_dir().join(format!("awui-chat-features-{}", rand::random::<u64>()));
    let project = root.join("repo");
    for dir in [&project, &root.join("home"), &root.join("state")] { std::fs::create_dir_all(dir).unwrap(); }
    let env = Env::from_pairs(&[("HOME", root.join("home").to_str().unwrap()), ("AWUI_CONFIG_DIR", root.join("config").to_str().unwrap()), ("AWUI_STATE_DIR", root.join("state").to_str().unwrap()), ("WORKSPACE_ROOTS", project.to_str().unwrap()), ("AWUI_HERDR", "0"), ("AWUI_FAKE_DELAY_MS", "0")]);
    let config = load_config(&env, None).unwrap();
    let (workspaces, warnings) = Workspaces::create(&[project.clone()], root.join("home")).await;
    assert!(warnings.is_empty());
    let workspace = workspaces.open(project.to_str().unwrap()).await.unwrap();
    let a: Arc<dyn Adapter> = Arc::new(FakeAdapter::new(Some("fake"), Some("Fake")));
    let b: Arc<dyn Adapter> = Arc::new(FakeAdapter::new(Some("fake-b"), Some("Other")));
    let mut registry = Chats::new(); registry.checkpoint_service = Some(Arc::new(awui_harness::checkpoints::CheckpointRoot::new(config.state_dir.join("checkpoints")))); let chats = Arc::new(registry); chats.set_self();
    let (router, state) = build_app(AppOptions { config: config.clone(), web: Default::default(), secret: vec![4; 32], password: None, user_config: None, env, version: "test".into(), terminals: Arc::new(awui_http::terminal::Terminals::new()), workspaces: Arc::new(workspaces), chats, harnesses: vec![a.status(), b.status()], adapters: vec![a, b], github: runner(), trees: Arc::new(awui_core::worktrees::ManagedWorktrees::new(runner())), stacks: Arc::new(awui_core::stacks::PrStacks::open(runner(), &config.state_dir.join("pr-stacks.json"))), orchestration: None, normalizer_transport: Arc::new(awui_http::normalizer::UreqTransport), log: Arc::new(|_| {}) }, InviteStore::open(None), Board::open(None), awui_core::saved_prompts::SavedPrompts::open(None));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let handle = tokio::spawn(async move { let _ = axum::serve(listener, router.into_make_service_with_connect_info::<SocketAddr>()).await; });
    Fixture { root, base, state, workspace, handle }
}
fn git(root: &Path, args: &[&str]) { assert!(std::process::Command::new("git").args(args).current_dir(root).status().unwrap().success()); }
async fn request(f: &Fixture, method: &str, path: &str, body: Option<Value>) -> (u16, Value) {
    let (address, method, path) = (f.base.clone(), method.to_string(), path.to_string());
    tokio::task::spawn_blocking(move || {
        let mut tcp = std::net::TcpStream::connect(address.strip_prefix("http://").unwrap()).unwrap();
        tcp.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        let body = body.map_or(String::new(), |body| body.to_string());
        write!(tcp, "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}", body.len()).unwrap();
        let mut text = String::new(); tcp.read_to_string(&mut text).unwrap();
        let status = text.lines().next().unwrap_or("").split(' ').nth(1).unwrap_or("0").parse().unwrap_or(0);
        (status, serde_json::from_str(text.split("\r\n\r\n").nth(1).unwrap_or("{}")).unwrap_or(json!({"transport":text})))
    }).await.unwrap()
}
async fn chat(f: &Fixture) -> Value {
    let answer = request(f, "POST", "/api/chats", Some(json!({"harnessId":"fake","workspaceId":f.workspace.id}))).await;
    assert_eq!(answer.0, 201, "{answer:?}"); answer.1
}
async fn send(f: &Fixture, id: &str, text: &str) {
    let answer = request(f, "POST", &format!("/api/chats/{id}/messages"), Some(json!({"text":text}))).await;
    assert_eq!(answer.0, 202, "{answer:?}");
    let until = Instant::now() + Duration::from_secs(6);
    while f.state.chats().get(id).is_none_or(|chat| chat.status() != Status::Idle) { assert!(Instant::now() < until, "fake harness did not settle"); tokio::time::sleep(Duration::from_millis(10)).await; }
}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn checkpoint_take_compare_restore_and_put_back_use_a_shadow_repository() {
    let f = fixture().await; let repo = f.root.join("repo");
    git(&repo, &["-c","user.name=Test","-c","user.email=test@invalid","init","-q"]);
    std::fs::write(repo.join("app.ts"), "const a = 1;\n").unwrap();
    let chat = chat(&f).await; let id = chat["chatId"].as_str().unwrap();
    send(&f, id, "first").await;
    std::fs::write(repo.join("app.ts"), "const a = 2;\n").unwrap();
    send(&f, id, "second").await;
    std::fs::write(repo.join("app.ts"), "const a = 3;\n").unwrap();
    std::fs::write(repo.join("extra.ts"), "new\n").unwrap();
    send(&f, id, "/fake-status").await;
    let (status, points) = request(&f, "GET", &format!("/api/chats/{id}/checkpoints"), None).await;
    assert_eq!(status, 200, "{points}");
    assert_eq!(points["points"].as_array().unwrap().iter().map(|point| point["turn"].as_u64()).collect::<Vec<_>>(), vec![Some(1),Some(2)]);
    let (_, compare) = request(&f, "GET", &format!("/api/chats/{id}/checkpoints/compare?from=1&to=2"), None).await;
    assert_eq!(compare["files"][0]["path"], "app.ts"); assert_eq!(compare["files"][0]["diff"]["added"], 1);
    let (_, preview) = request(&f, "GET", &format!("/api/chats/{id}/checkpoints/2"), None).await;
    assert!(preview["files"].as_array().unwrap().contains(&json!({"path":"app.ts","change":"restore"})));
    let (code, restored) = request(&f, "POST", &format!("/api/chats/{id}/checkpoints/2/restore"), Some(json!({"paths":["app.ts"]}))).await;
    assert_eq!(code, 200, "{restored}");
    assert_eq!(std::fs::read_to_string(repo.join("app.ts")).unwrap(), "const a = 2;\n");
    assert!(repo.join("extra.ts").exists());
    let (code, undone) = request(&f, "POST", &format!("/api/chats/{id}/checkpoints/put-back"), Some(json!({"tree":restored["undo"], "paths":["app.ts"]}))).await;
    assert_eq!(code, 200, "{undone}");
    assert_eq!(std::fs::read_to_string(repo.join("app.ts")).unwrap(), "const a = 3;\n");
    let (code, error) = request(&f, "POST", &format!("/api/chats/{id}/checkpoints/0/restore"), Some(json!({"paths":[]}))).await;
    assert_eq!((code, error["code"].as_str()), (400, Some("bad_turn")));
    let (code, error) = request(&f, "GET", &format!("/api/chats/{id}/checkpoints/9"), None).await;
    assert_eq!((code, error["code"].as_str()), (422, Some("checkpoint_failed")));
    let (code, error) = request(&f, "POST", &format!("/api/chats/{id}/checkpoints/2/restore"), Some(json!({"paths":[]}))).await;
    assert_eq!((code, error["code"].as_str()), (400, Some("invalid_request")));
    let (code, error) = request(&f, "GET", &format!("/api/chats/{id}/checkpoints/compare"), None).await;
    assert_eq!((code, error["code"].as_str()), (400, Some("invalid_request")));
    let (code, error) = request(&f, "GET", &format!("/api/chats/{id}/checkpoints/compare?from=9&to=1"), None).await;
    assert_eq!((code, error["code"].as_str()), (422, Some("checkpoint_failed")));
    // A side question is opened read-only (WP9), so it cannot leave unchecked file changes and does not block a restore; the guard in checkpoints_of only fires for a side chat that may write.
    let session = f.state.chats().get(id).unwrap().session_id().unwrap();
    request(&f, "POST", &format!("/api/chats/{id}/dispose"), None).await;
    let (code, resumed) = request(&f, "POST", "/api/chats/resume", Some(json!({"harnessId":"fake","workspaceId":f.workspace.id,"sessionId":session}))).await;
    assert_eq!(code, 201, "{resumed}");
    let resumed_id = resumed["chatId"].as_str().unwrap();
    let (_, points) = request(&f, "GET", &format!("/api/chats/{resumed_id}/checkpoints"), None).await;
    assert_eq!(points["points"].as_array().unwrap().len(), 2, "{points}");
    assert!(!std::fs::read_to_string(repo.join(".git/HEAD")).unwrap().contains("awui"));
}

/// The permission mode a chat shows once it is ready.
async fn settled_mode(f: &Fixture, id: &str) -> Value {
    let until = Instant::now() + Duration::from_secs(6);
    while f.state.chats().get(id).is_none_or(|chat| chat.status() != Status::Idle) { assert!(Instant::now() < until, "never ready"); tokio::time::sleep(Duration::from_millis(10)).await; }
    f.state.chats().get(id).unwrap().config_json()["permissionMode"].clone()
}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn a_picked_permission_mode_outlives_the_chat_and_goes_along_with_a_fork() {
    let f = fixture().await; let chat = chat(&f).await; let id = chat["chatId"].as_str().unwrap();
    send(&f, id, "hello").await;
    let session = f.state.chats().get(id).unwrap().session_id().unwrap();
    let reopen = async |id: &str| {
        request(&f, "POST", &format!("/api/chats/{id}/dispose"), None).await;
        let (code, resumed) = request(&f, "POST", "/api/chats/resume", Some(json!({"harnessId":"fake","workspaceId":f.workspace.id,"sessionId":session}))).await;
        assert_eq!(code, 201, "{resumed}");
        resumed["chatId"].as_str().unwrap().to_string()
    };
    // The server's own change is not a pick.
    f.state.chats().get(id).unwrap().set_config(&json!({"permissionMode":"acceptEdits"})).unwrap();
    let id = reopen(id).await;
    assert_eq!(settled_mode(&f, &id).await, "default");
    let (code, picked) = request(&f, "PATCH", &format!("/api/chats/{id}/config"), Some(json!({"permissionMode":"bypass"}))).await;
    assert_eq!((code, &picked["permissionMode"]), (200, &json!("bypass")));
    let id = reopen(&id).await;
    assert_eq!(settled_mode(&f, &id).await, "bypass");
    // The next server reads the same file.
    let state_dir = f.state.config().state_dir.clone();
    assert_eq!(awui_http::session_modes::SessionModes::open(&state_dir).get(&session).as_deref(), Some("bypass"));
    let (code, forked) = request(&f, "POST", &format!("/api/chats/{id}/fork"), Some(json!({"through":1}))).await;
    assert_eq!(code, 201, "{forked}");
    assert_eq!(settled_mode(&f, forked["chatId"].as_str().unwrap()).await, "bypass");
}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn account_commands_and_model_refresh_are_the_adapter_not_empty_stubs() {
    let f = fixture().await; let chat = chat(&f).await; let id = chat["chatId"].as_str().unwrap();
    let (code, accounts) = request(&f, "GET", &format!("/api/chats/{id}/accounts"), None).await;
    assert_eq!(code, 200); assert_eq!(accounts["accounts"], json!([{"provider":"fake","index":1,"id":"fake:1","supported":true,"current":true}]));
    let (_, commands) = request(&f, "GET", &format!("/api/chats/{id}/commands"), None).await;
    assert_eq!(commands["commands"][0]["name"], "fake-status"); assert_eq!(commands["commands"][1]["source"], "skill");
    let (_, models) = request(&f, "POST", &format!("/api/chats/{id}/models/refresh"), None).await;
    assert!(models["models"].is_array());
    let (_, pin) = request(&f, "POST", &format!("/api/chats/{id}/account"), Some(json!({"id":"fake:1"}))).await;
    assert_eq!(pin["ok"], true);
    let (_, other) = request(&f, "POST", "/api/chats", Some(json!({"harnessId":"fake-b","workspaceId":f.workspace.id}))).await;
    let (_, refused) = request(&f, "POST", &format!("/api/chats/{}/account", other["chatId"].as_str().unwrap()), Some(json!({"id":"fake-b:1"}))).await;
    assert_eq!(refused["code"], "unsupported");
}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn second_opinion_requests_one_review_and_reads_its_bounded_opening() {
    let f = fixture().await; let chat = chat(&f).await; let id = chat["chatId"].as_str().unwrap();
    send(&f, id, "hello opinion").await;
    let (code, asked) = request(&f, "POST", &format!("/api/chats/{id}/second-opinion"), Some(json!({"turn":1,"harness":"fake-b","ask":"Was that right?"}))).await;
    assert_eq!(code, 201, "{asked}");
    assert_eq!(asked["opinion"]["ask"], "Was that right?");
    let child = asked["snapshot"]["chatId"].as_str().unwrap().to_string();
    let until = Instant::now() + Duration::from_secs(4);
    while f.state.chats().get(&child).is_none_or(|chat| chat.status() != Status::Idle) { assert!(Instant::now() < until); tokio::time::sleep(Duration::from_millis(10)).await; }
    let prompt = f.state.chats().get(&child).unwrap().items().into_iter().find(|item| item["kind"] == "user").unwrap();
    assert!(prompt["text"].as_str().unwrap().starts_with("A second opinion on one turn"));
    assert!(prompt["text"].as_str().unwrap().contains("hello opinion"));
    assert!(prompt["text"].as_str().unwrap().ends_with("Was that right?"));
    let (_, list) = request(&f, "GET", &format!("/api/chats/{id}/second-opinion"), None).await;
    assert_eq!(list["opinions"][0]["id"], asked["opinion"]["id"]);
    assert!(list["opinions"][0]["report"].is_string(), "{list}");
    let stored = std::fs::read(f.root.join("state/second-opinions.json")).unwrap();
    let persisted: Value = serde_json::from_slice(&stored).unwrap();
    assert_eq!(persisted[id][0]["chatId"], child);
    #[cfg(unix)] { use std::os::unix::fs::PermissionsExt; assert_eq!(std::fs::metadata(f.root.join("state/second-opinions.json")).unwrap().permissions().mode() & 0o777, 0o600); }
    let (code, bad) = request(&f, "POST", &format!("/api/chats/{id}/second-opinion"), Some(json!({"turn":9,"harness":"fake-b"}))).await;
    assert_eq!((code, bad["code"].as_str()), (400, Some("no_turn")));
    let (code, bad) = request(&f, "POST", &format!("/api/chats/{id}/second-opinion"), Some(json!({"turn":1,"harness":"fake"}))).await;
    assert_eq!((code, bad["code"].as_str()), (400, Some("same_harness")));
    let (code, bad) = request(&f, "POST", &format!("/api/chats/{id}/second-opinion"), Some(json!({"turn":1,"harness":"fake-b","ask":"x".repeat(2_001)}))).await;
    assert_eq!((code, bad["code"].as_str()), (400, Some("invalid_request")));
    let (_, unanswered) = request(&f, "GET", &format!("/api/chats/not-live/second-opinion"), None).await;
    assert_eq!(unanswered["code"], "chat_not_found");
}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn a_message_carries_a_pasted_screenshot_past_the_text_bound() {
    // A 3 MiB screenshot is far over the text-only bound; the send must still be accepted as app.ts's messageJson allows.
    let f = fixture().await;
    let chat = chat(&f).await; let id = chat["chatId"].as_str().unwrap();
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec(); png.resize(3 * 1024 * 1024, 0);
    let data = base64::engine::general_purpose::STANDARD.encode(&png);
    let answer = request(&f, "POST", &format!("/api/chats/{id}/messages"), Some(json!({"text":"look [Image #1]","images":[{"mimeType":"image/png","data":data}]}))).await;
    assert_eq!(answer.0, 202, "{:?}", answer.1.get("error"));
}


#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn images_have_paths_and_follow_the_models_declared_vision() {
    let f = fixture().await;
    let chat = chat(&f).await;
    let id = chat["chatId"].as_str().unwrap();
    const PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";
    let image = json!({"mimeType":"image/png","data":PNG});
    let answer = request(&f, "POST", &format!("/api/chats/{id}/messages"), Some(json!({"text":"inspect","images":[image.clone()]}))).await;
    assert_eq!(answer.0, 202, "{answer:?}");
    let actual = f.state.chats().get(id).unwrap().items();
    let user = actual.iter().find(|item| item["kind"] == "user").expect("the first prompt");
    assert_eq!(user["imageCount"], 1);
    let text = user["text"].as_str().unwrap();
    let path = text.split("Image is saved as ").nth(1).unwrap().split(". Read").next().unwrap();
    assert!(path.ends_with(".png"));
    assert_eq!(std::fs::read(path).unwrap(), base64::engine::general_purpose::STANDARD.decode(PNG).unwrap());

    let until = Instant::now() + Duration::from_secs(4);
    while f.state.chats().get(id).is_none_or(|chat| chat.status() != Status::Idle) { assert!(Instant::now() < until, "first prompt settles before changing models"); tokio::time::sleep(Duration::from_millis(10)).await; }
    let (status, _) = request(&f, "PATCH", &format!("/api/chats/{id}/config"), Some(json!({"model":"zeta/glm-5.3-flash"}))).await;
    assert_eq!(status, 200);
    let answer = request(&f, "POST", &format!("/api/chats/{id}/messages"), Some(json!({"text":"read this file","images":[image]}))).await;
    assert_eq!(answer.0, 202, "{answer:?}");
    let actual = f.state.chats().get(id).unwrap().items();
    assert!(!actual.iter().any(|item| item["text"].as_str().is_some_and(|text| text.contains("read this file") && item.get("imageCount").is_some())), "a text-only model has no inline count or image reference");
    let path = actual.iter().filter_map(|item| item["text"].as_str()).find(|text| text.contains("read this file")).unwrap()
        .split("Image is saved as ").nth(1).unwrap().split(". Read").next().unwrap().to_string();
    assert!(std::fs::metadata(path).is_ok(), "the no-vision agent gets a real private file");
}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn a_large_paste_is_named_to_the_agent_and_a_bad_one_sends_nothing() {
    let f = fixture().await;
    let chat = chat(&f).await;
    let id = chat["chatId"].as_str().unwrap();
    let (code, paste) = request(&f, "POST", &format!("/api/chats/{id}/pastes"), Some(json!({"text":"line\n".repeat(1_233)}))).await;
    assert_eq!(code, 201, "{paste}");
    // An id the chat does not hold refuses the send rather than dropping the words quietly.
    let (code, bad) = request(&f, "POST", &format!("/api/chats/{id}/messages"), Some(json!({"text":"read it","attachments":[{"id":"nothing-here"}]}))).await;
    assert_eq!((code, bad["code"].as_str()), (404, Some("paste_gone")));
    let (code, bad) = request(&f, "POST", &format!("/api/chats/{id}/messages"), Some(json!({"text":"read it","attachments":["a"]}))).await;
    assert_eq!((code, bad["code"].as_str()), (400, Some("bad_paste")));
    assert!(f.state.chats().get(id).unwrap().items().is_empty());
    let answer = request(&f, "POST", &format!("/api/chats/{id}/messages"), Some(json!({"text":"read it","attachments":[{"id":paste["id"]}]}))).await;
    assert_eq!(answer.0, 202, "{answer:?}");
    let items = f.state.chats().get(id).unwrap().items();
    let user = items.iter().find(|item| item["kind"] == "user").expect("the prompt");
    let path = paste["path"].as_str().unwrap();
    assert_eq!(user["text"], format!("[Pasted content is saved as {path} (1,234 lines). Read that file with your tools rather than asking me to resend it.]\n\nread it"));
}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn an_images_bytes_must_match_its_declared_raster_type() {
    let f = fixture().await;
    let chat = chat(&f).await;
    let id = chat["chatId"].as_str().unwrap();
    let answer = request(&f, "POST", &format!("/api/chats/{id}/messages"), Some(json!({"text":"not a picture","images":[{"mimeType":"image/png","data":base64::engine::general_purpose::STANDARD.encode(b"<svg/>")}]}))).await;
    assert_eq!(answer.0, 400, "{answer:?}");
    assert_eq!(answer.1["code"], "bad_image");
}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn a_session_with_no_messages_opens_as_an_empty_chat() {
    let f = fixture().await;
    let created = chat(&f).await;
    let id = created["chatId"].as_str().unwrap();
    let session = f.state.chats().get(id).unwrap().session_id().unwrap();
    request(&f, "POST", &format!("/api/chats/{id}/dispose"), None).await;
    let (code, opened) = request(&f, "POST", "/api/chats/resume", Some(json!({"harnessId":"fake","workspaceId":f.workspace.id,"sessionId":session}))).await;
    assert_eq!(code, 201, "{opened}");
    let reopened = f.state.chats().get(opened["chatId"].as_str().unwrap()).unwrap();
    assert!(reopened.items().is_empty());
    // One the harness does not know is still missing.
    let (code, error) = request(&f, "POST", "/api/chats/resume", Some(json!({"harnessId":"fake","workspaceId":f.workspace.id,"sessionId":"fake:no-such-session"}))).await;
    assert_eq!((code, error["code"].as_str()), (404, Some("session_not_found")));
}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn concurrent_resumes_of_one_session_attach_to_one_writer() {
    let f = fixture().await;
    let created = chat(&f).await;
    let id = created["chatId"].as_str().unwrap();
    send(&f, id, "first").await;
    let session = f.state.chats().get(id).unwrap().session_id().unwrap();
    request(&f, "POST", &format!("/api/chats/{id}/dispose"), None).await;
    let body = json!({"harnessId":"fake","workspaceId":f.workspace.id,"sessionId":session});
    let (a, b) = tokio::join!(
        request(&f, "POST", "/api/chats/resume", Some(body.clone())),
        request(&f, "POST", "/api/chats/resume", Some(body)),
    );
    let mut codes = [a.0, b.0];
    codes.sort_unstable();
    assert_eq!(codes, [200, 201], "one resume creates the writer and the other attaches: {a:?} {b:?}");
    assert_eq!(a.1["chatId"], b.1["chatId"], "both resumes name the one chat");
    let live = f.state.chats().list().into_iter().filter(|chat| chat.session_id().as_deref() == Some(session.as_str())).count();
    assert_eq!(live, 1, "one live writer for the native session");
}

async fn set_fallbacks(f: &Fixture, mode: &str, max_hops: u8) {
    let (status, result) = request(f, "PUT", "/api/settings", Some(json!({
        "fallbacks": { "on_limit": mode, "how": "copy", "max_hops": max_hops, "chain": [
            { "harness": "missing" },
            { "harness": "fake-b", "model": "fake/slow", "thinking": "high" },
            { "harness": "fake", "model": "fake/slow" }
        ] }
    }))).await;
    assert_eq!(status, 200, "{result}");
    assert_eq!(result["values"]["fallbacks"]["on_limit"], mode);
}

async fn eventually<T>(mut read: impl FnMut() -> Option<T>) -> T {
    tokio::time::timeout(Duration::from_secs(6), async {
        loop {
            if let Some(value) = read() { return value; }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }).await.expect("fallback did not settle")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn fallback_skips_unavailable_entries_and_waits_at_the_hop_cap() {
    let f = fixture().await;
    set_fallbacks(&f, "handoff", 1).await;
    let source = chat(&f).await;
    let id = source["chatId"].as_str().unwrap();
    send(&f, id, "ratelimit").await;
    let moved = eventually(|| f.state.chats().list().into_iter().find(|chat| {
        chat.harness_id == "fake-b" && chat.status() == Status::Idle
            && chat.items().iter().any(|item| item["kind"] == "user" && item["text"] == "Continue the task.")
    })).await;
    assert_eq!(moved.config_json()["model"], "fake/slow");
    assert_eq!(moved.config_json()["thinkingLevel"], "high");
    assert!(moved.items().iter().any(|item| item["text"].as_str().is_some_and(|text| text.starts_with("Continued from Fake"))));
    send(&f, &moved.chat_id, "ratelimit").await;
    eventually(|| moved.snapshot()["continueAt"].as_i64()).await;
    assert_eq!(f.state.chats().list().len(), 2);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn fallback_wait_uses_the_server_timer() {
    let f = fixture().await;
    set_fallbacks(&f, "wait", 2).await;
    let source = chat(&f).await;
    let id = source["chatId"].as_str().unwrap();
    send(&f, id, "ratelimit").await;
    let live = f.state.chats().get(id).unwrap();
    let at = eventually(|| live.snapshot()["continueAt"].as_i64()).await;
    assert!(at > awui_http::security::now_millis());
    assert_eq!(f.state.chats().list().len(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn fallback_ask_accepts_each_choice_once() {
    let f = fixture().await;
    set_fallbacks(&f, "ask", 2).await;
    for action in ["wait", "handoff"] {
        let source = chat(&f).await;
        let id = source["chatId"].as_str().unwrap();
        send(&f, id, "ratelimit").await;
        let live = f.state.chats().get(id).unwrap();
        let card = eventually(|| live.items().into_iter().find(|item| item["fallback"].is_object())).await;
        assert_eq!(card["fallback"]["target"], "Other · fake/slow");
        let body = json!({ "id": card["id"], "action": action });
        let route = format!("/api/chats/{id}/fallback");
        let (status, result) = request(&f, "POST", &route, Some(body.clone())).await;
        assert_eq!(status, 200, "{result}");
        if action == "wait" {
            assert_eq!(result["continueAt"], live.snapshot()["continueAt"]);
        } else {
            assert!(f.state.chats().get(result["chatId"].as_str().unwrap()).is_some());
        }
        assert_eq!(request(&f, "POST", &route, Some(body)).await.0, 409);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn fallback_ask_with_no_usable_entry_leaves_the_chat_alone() {
    let f = fixture().await;
    set_fallbacks(&f, "ask", 0).await;
    let source = chat(&f).await;
    let id = source["chatId"].as_str().unwrap();
    send(&f, id, "ratelimit").await;
    let live = f.state.chats().get(id).unwrap();
    eventually(|| matches!(live.status(), Status::Idle | Status::Error).then_some(())).await;
    // The check runs after the settle, so give a wrong timer or card time to appear.
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(live.snapshot()["continueAt"].is_null());
    assert!(live.items().iter().all(|item| !item["fallback"].is_object()));
    assert_eq!(f.state.chats().list().len(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_finished_run_suggests_the_next_prompt_only_when_settings_say_so() {
    let f = fixture().await;
    let run = async |on: bool| {
        let (status, saved) = request(&f, "PUT", "/api/settings", Some(json!({"promptSuggestions": on}))).await;
        assert_eq!(status, 200, "{saved}");
        assert_eq!(saved["values"]["promptSuggestions"], on);
        let source = chat(&f).await;
        let id = source["chatId"].as_str().unwrap();
        let live = f.state.chats().get(id).unwrap();
        // Only a chat someone is looking at asks for one.
        let viewer = live.subscribe(None).1;
        send(&f, id, "nextup").await;
        eventually(|| (live.items().len() > 1 && live.status() == Status::Idle).then_some(())).await;
        (live, viewer)
    };
    let (asked, _viewer) = run(true).await;
    let text = eventually(|| asked.snapshot()["suggestion"].as_str().map(str::to_string)).await;
    assert!(!text.is_empty());
    let (quiet, _viewer) = run(false).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(quiet.snapshot().get("suggestion").is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn old_token_stops_after_park_and_a_send_wakes_original_id() {
    let f = fixture().await;
    let source = chat(&f).await;
    let id = source["chatId"].as_str().unwrap().to_string();
    send(&f, &id, "first").await;
    let chat = f.state.chats().get(&id).unwrap();
    let session = chat.session_id().unwrap();
    assert!(chat.try_park());
    assert!(chat.is_parked() && !chat.has_live());
    // Reads and commands are served without a child.
    let (status, snap) = request(&f, "GET", &format!("/api/chats/{id}"), None).await;
    assert_eq!(status, 200);
    assert_eq!(snap["status"], "idle");
    assert_eq!(snap["sessionId"], session);
    let (status, commands) = request(&f, "GET", &format!("/api/chats/{id}/commands"), None).await;
    assert_eq!(status, 200);
    assert!(commands["commands"].is_array());
    assert!(!chat.has_live(), "GETs never wake");
    // A normal send on the original ID wakes a child and adds exactly one user turn.
    let (status, _) = request(&f, "POST", &format!("/api/chats/{id}/messages"), Some(json!({"text":"second"}))).await;
    assert_eq!(status, 202);
    let until = Instant::now() + Duration::from_secs(6);
    while chat.status() != Status::Idle { assert!(Instant::now() < until, "woken chat did not settle"); tokio::time::sleep(Duration::from_millis(10)).await; }
    let users: Vec<String> = chat.items().into_iter().filter(|i| i["kind"] == "user").filter_map(|i| i["text"].as_str().map(str::to_string)).collect();
    assert_eq!(users, ["first", "second"]);
    assert_eq!(chat.session_id().as_deref(), Some(session.as_str()));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn parked_mark_survives_restart_until_open_and_zero_minutes_keeps_ordinary_reap() {
    let f = fixture().await;
    let source = chat(&f).await;
    let id = source["chatId"].as_str().unwrap().to_string();
    send(&f, &id, "hello").await;
    let chat = f.state.chats().get(&id).unwrap();
    let session = chat.session_id().unwrap();
    assert!(chat.try_park());
    // The ordinary cleanup still runs with the idle release off, and marks the session as set aside.
    chat.age_by(31 * 60_000);
    assert_eq!(f.state.chats().sweep_idle(0, 0, 30 * 60_000, None).1, 1);
    let until = Instant::now() + Duration::from_secs(2);
    let reloaded = loop {
        let reloaded = awui_http::session_marks::SessionMarks::open(&f.state.config().state_dir);
        if reloaded.get(&session).map(|mark| mark.parked) == Some(true) { break reloaded; }
        assert!(Instant::now() < until, "the parked mark survives a restart");
        tokio::time::sleep(Duration::from_millis(10)).await;
    };
    // Reopening (a run starting) clears it.
    reloaded.start_run(&session);
    let again = awui_http::session_marks::SessionMarks::open(&f.state.config().state_dir);
    assert_eq!(again.get(&session).map(|mark| mark.parked), Some(false));
}
