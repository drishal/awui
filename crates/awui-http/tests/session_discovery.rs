//! Native session discovery against a real app and a deterministic adapter: rows come from
//! the harness's own store, live chats win over their saved copy, hidden sessions stay out,
//! browse filters on metadata only, and a preview reads a closed session without starting a
//! harness. No server socket or real harness is used.

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use awui_core::config::{load_config, Env};
use awui_core::saved_prompts::SavedPrompts;
use awui_core::workspaces::{WorkspaceInfo, Workspaces};
use awui_harness::chats::Chats;
use awui_harness::types::{Adapter, Capabilities, HarnessEvent, LiveChat, OpenChat, SessionRow, UsageEntry};
use awui_http::boards::{MemberRecord, NativeSessionRef};
use awui_http::app::{build_app, AppOptions, AppState, Trusted};
use awui_http::assets::WebAssets;
use awui_http::boards::Board;
use awui_http::invites::InviteStore;
use awui_http::security::{HostKind, Trust};
use awui_http::session_discovery;
use awui_http::side_chats::SideChatRecord;
use awui_http::terminal::Terminals;
use axum::body::Body;
use axum::extract::State;
use axum::http::{Request, StatusCode};
use axum::response::Response;
use http_body_util::BodyExt;
use serde_json::{json, Value};

struct Temporary(PathBuf);
impl Temporary {
    fn new(prefix: &str) -> Self {
        let root = std::env::temp_dir().join(format!("{prefix}-{}", rand::random::<u64>()));
        std::fs::create_dir_all(&root).unwrap();
        Self(awui_core::platform::real_path(&root).unwrap())
    }
}
impl Drop for Temporary {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A stand-in adapter whose saved sessions and transcripts are fixed by the test. It never
/// spawns anything; `history` is the only non-live reader, as a native harness's is.
struct ProbeAdapter {
    id: &'static str,
    display_name: &'static str,
    rows: Vec<SessionRow>,
    transcripts: HashMap<String, Vec<Value>>,
    hidden: BTreeSet<String>,
    acp: bool,
    /// The native id a fresh open gets; a resumed open keeps the requested id.
    live_native: &'static str,
    /// How many times `recent_sessions` was called, so a test can count store walks.
    walks: Arc<std::sync::atomic::AtomicUsize>,
}

impl Adapter for ProbeAdapter {
    fn id(&self) -> &str {
        self.id
    }
    fn display_name(&self) -> &str {
        self.display_name
    }
    fn capabilities(&self) -> Capabilities {
        Capabilities::default()
    }
    fn is_acp(&self) -> bool {
        self.acp
    }
    fn recent_sessions(&self, _roots: &[PathBuf], limit: usize) -> Vec<SessionRow> {
        self.walks.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        self.rows.iter().take(limit).cloned().collect()
    }
    fn hidden_session_ids(&self) -> BTreeSet<String> {
        self.hidden.clone()
    }
    fn history(&self, cwd: &Path, native_id: &str) -> Vec<Value> {
        let cwd = cwd.to_string_lossy();
        let belongs = self.rows.iter().any(|row| {
            row.native_id == native_id && row.cwd.as_deref() == Some(cwd.as_ref())
        });
        if !belongs {
            return Vec::new();
        }
        self.transcripts.get(native_id).cloned().unwrap_or_default()
    }
    /// One call of 100 tokens per session with a transcript, made when the session was last worked in.
    fn native_usage(&self, cwd: &Path, native_id: &str) -> Vec<UsageEntry> {
        let row = self.rows.iter().find(|row| row.native_id == native_id && row.cwd.as_deref() == Some(cwd.to_string_lossy().as_ref()));
        row.filter(|_| self.transcripts.contains_key(native_id)).map(|row| UsageEntry { at: row.updated_at.unwrap(), model: Some("probe/one".into()), input: 100, ..Default::default() }).into_iter().collect()
    }
    fn open(&self, resume: Option<&str>, _cwd: &Path, _options: OpenChat) -> (Box<dyn LiveChat>, tokio::sync::mpsc::UnboundedReceiver<HarnessEvent>) {
        let native = resume.unwrap_or(self.live_native).to_string();
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        (Box::new(ProbeChat { native, _tx: tx }), rx)
    }
}

struct ProbeChat {
    native: String,
    _tx: tokio::sync::mpsc::UnboundedSender<HarnessEvent>,
}

impl LiveChat for ProbeChat {
    fn native_id(&self) -> String {
        self.native.clone()
    }
    fn prompt(&self, _text: String, _source: Option<&'static str>) {}
    fn stop(&self) {}
}

struct Fixture {
    _root: Temporary,
    _outside: Temporary,
    state: AppState,
    router: axum::Router,
    probe: Arc<ProbeAdapter>,
    ws1: WorkspaceInfo,
}

fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|duration| duration.as_millis() as i64).unwrap_or(0)
}

fn row(native: &str, title: &str, cwd: &str, at: i64) -> SessionRow {
    SessionRow {
        native_id: native.to_string(),
        title: title.to_string(),
        cwd: Some(cwd.to_string()),
        updated_at: Some(at),
    }
}

fn user(id: &str, text: &str) -> Value {
    json!({ "kind": "user", "id": id, "text": text })
}

fn answer(id: &str, text: &str, model: &str) -> Value {
    json!({ "kind": "assistant", "id": id, "text": text, "thinking": "", "streaming": false, "model": model })
}

fn tool(id: &str, category: &str, status: &str, path: &str) -> Value {
    json!({ "kind": "tool", "id": id, "name": category, "category": category, "summary": format!("{category} {path}"), "paths": [path], "args": "", "status": status, "output": "", "truncated": false })
}

async fn fixture() -> Fixture {
    fixture_with(false).await
}

/// `unopened` adds a session in a folder inside the roots that nothing opens first: the shape of a
/// server just started, whose listing finds sessions in projects not opened since.
async fn fixture_with(unopened: bool) -> Fixture {
    let root = Temporary::new("awui-session-discovery");
    let outside = Temporary::new("awui-session-outside");
    for dir in ["one", "two", "three", "home", "state"] {
        std::fs::create_dir_all(root.0.join(dir)).unwrap();
    }
    let env = Env::from_pairs(&[
        ("HOME", root.0.join("home").to_str().unwrap()),
        ("AWUI_CONFIG_DIR", ""),
        ("AWUI_STATE_DIR", root.0.join("state").to_str().unwrap()),
        ("WORKSPACE_ROOTS", root.0.to_str().unwrap()),
        ("AWUI_HERDR", "0"),
        ("AWUI_FAKE_DELAY_MS", "0"),
    ]);
    let config = load_config(&env, None).unwrap();
    let (workspaces, warnings) = Workspaces::create(std::slice::from_ref(&root.0), root.0.join("home")).await;
    assert!(warnings.is_empty(), "{warnings:?}");
    let ws1 = workspaces.open(root.0.join("one").to_str().unwrap()).await.unwrap();
    let ws2 = workspaces.open(root.0.join("two").to_str().unwrap()).await.unwrap();
    let now = now_ms();

    let s1_transcript = vec![
        user("u1", "native-only-word prompt"),
        answer("a1", "done", "probe/one"),
        tool("t1", "edit", "done", &format!("{}/src/app.ts", ws1.path)),
        tool("t2", "edit", "done", &format!("{}/src/app.ts", ws1.path)),
        user("u2", "preview prompt two"),
        answer("a2", "final **answer**", "probe/two"),
        tool("t3", "write", "done", &format!("{}/elsewhere.ts", outside.0.display())),
        tool("t4", "edit", "error", &format!("{}/error.ts", ws1.path)),
    ];
    let mut transcripts = HashMap::new();
    transcripts.insert("probe-s1".to_string(), s1_transcript);
    transcripts.insert("probe-s2".to_string(), vec![user("u1", "other project word"), answer("a1", "ok", "probe/other")]);
    transcripts.insert("probe-hidden".to_string(), vec![user("u1", "hidden word")]);
    let mut rows = vec![
        row("probe-s1", "Native report", &ws1.path, now - 1_000),
        row("probe-s2", "Other project", &ws2.path, now - 2_000),
        row("probe-hidden", "Hidden native", &ws1.path, now - 500),
        row("probe-outside", "Removed project", outside.0.to_str().unwrap(), now - 100),
    ];
    if unopened {
        transcripts.insert("probe-s3".to_string(), vec![user("u1", "unopened project"), answer("a1", "ok", "probe/three")]);
        rows.push(row("probe-s3", "Unopened project", root.0.join("three").to_str().unwrap(), now - 3_000));
    }
    let probe = Arc::new(ProbeAdapter {
        id: "probe",
        display_name: "Probe",
        rows,
        transcripts,
        hidden: ["probe-hidden".to_string()].into_iter().collect(),
        acp: false,
        live_native: "probe-live",
        walks: Arc::new(std::sync::atomic::AtomicUsize::new(0)),
    });
    let mut acp_transcripts = HashMap::new();
    acp_transcripts.insert("acp-s1".to_string(), vec![user("u1", "secret acp word"), answer("a1", "acp answer", "acp/model")]);
    let acp = Arc::new(ProbeAdapter {
        id: "acp-probe",
        display_name: "ACP probe",
        rows: vec![row("acp-s1", "ACP native", &ws1.path, now - 1_500)],
        transcripts: acp_transcripts,
        hidden: BTreeSet::new(),
        acp: true,
        live_native: "acp-live",
        walks: Arc::new(std::sync::atomic::AtomicUsize::new(0)),
    });

    let chats = Arc::new(Chats::new());
    chats.set_self();
    let runner = || awui_core::github::Runner::new("gh", "git");
    let options = AppOptions {
        config: config.clone(),
        web: WebAssets::default(),
        secret: vec![7; 32],
        password: None,
        user_config: None,
        env,
        version: "test".into(),
        terminals: Arc::new(Terminals::new()),
        workspaces: Arc::new(workspaces),
        chats,
        harnesses: vec![probe.status(), acp.status()],
        adapters: vec![probe.clone(), acp.clone()],
        orchestration: None,
        trees: Arc::new(awui_core::worktrees::ManagedWorktrees::new(runner())),
        stacks: Arc::new(awui_core::stacks::PrStacks::open(runner(), &config.state_dir.join("pr-stacks.json"))),
        github: runner(),
        normalizer_transport: Arc::new(awui_http::normalizer::UreqTransport),
        log: Arc::new(|_| {}),
    };
    let (router, state) = build_app(options, InviteStore::open(None), Board::open(None), SavedPrompts::open(None));
    Fixture { _root: root, _outside: outside, state, router, probe, ws1 }
}

fn request(uri: &str) -> Request<Body> {
    let mut request = Request::builder().header(axum::http::header::HOST, "127.0.0.1:4783").uri(uri).body(Body::empty()).unwrap();
    request.extensions_mut().insert(Trusted {
        trust: Trust { kind: HostKind::Loopback, authority: "127.0.0.1:4783".into(), local: true },
        headers: axum::http::HeaderMap::new(),
    });
    request.extensions_mut().insert(axum::extract::ConnectInfo("127.0.0.1:4783".parse::<std::net::SocketAddr>().unwrap()));
    request
}

use tower::ServiceExt;
async fn body(response: Response) -> (StatusCode, Value) {
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

async fn search(app: &Fixture, query: &str) -> (StatusCode, Value) {
    body(session_discovery::sessions_search(State(app.state.clone()), request(&format!("/api/sessions/search?q={query}"))).await).await
}

async fn browse(app: &Fixture, query: &str) -> (StatusCode, Value) {
    body(session_discovery::sessions_browse(State(app.state.clone()), request(&format!("/api/sessions/browse{query}"))).await).await
}

async fn preview(app: &Fixture, harness: &str, workspace: &str, session: &str) -> (StatusCode, Value) {
    body(session_discovery::sessions_preview(
        State(app.state.clone()),
        request(&format!("/api/sessions/preview?harnessId={harness}&workspaceId={workspace}&sessionId={session}")),
    ).await)
    .await
}

async fn harness_sessions(app: &Fixture, harness: &str, workspace: &str) -> (StatusCode, Value) {
    body(session_discovery::harness_sessions(
        State(app.state.clone()),
        axum::extract::Path(harness.to_string()),
        request(&format!("/api/harnesses/{harness}/sessions?workspaceId={workspace}")),
    ).await)
    .await
}

fn ids(value: &Value) -> Vec<String> {
    value["sessions"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|row| row["id"].as_str().map(str::to_string))
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn native_rows_are_workspace_scoped_and_hidden_sessions_never_appear() {
    let app = fixture().await;
    let (status, listed) = harness_sessions(&app, "probe", &app.ws1.id).await;
    assert_eq!(status, StatusCode::OK, "{listed}");
    assert_eq!(ids(&listed), vec!["probe:probe-s1".to_string()]);
    assert_eq!(listed["sessions"][0]["title"], "Native report");
    assert!(listed["sessions"][0].get("workspaceId").is_none(), "a per-harness list is already project-scoped");

    let (status, found) = search(&app, "native-only-word").await;
    assert_eq!(status, StatusCode::OK, "{found}");
    let results = found["results"].as_array().unwrap();
    assert_eq!(results.len(), 1, "{found}");
    assert_eq!(results[0]["session"]["id"], "probe:probe-s1");
    assert_eq!(results[0]["hits"][0]["kind"], "prompt");
    assert_eq!(results[0]["contentAvailable"], true);
    assert_eq!(results[0]["session"]["model"], "probe/two", "the model comes from the transcript that was read");
    assert_eq!(found["total"], 3, "s1, s2 and the unreadable ACP row; hidden and outside are out");
    assert_eq!(found["titularOnly"], 1);
    assert_eq!(found["content"], 2);
    assert_eq!(found["workspaces"].as_array().unwrap().len(), 1);

    let (status, all) = browse(&app, "").await;
    assert_eq!(status, StatusCode::OK, "{all}");
    let mut listed_ids: Vec<String> = all["results"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|result| result["session"]["id"].as_str().map(str::to_string))
        .collect();
    listed_ids.sort();
    assert_eq!(listed_ids, vec!["acp-probe:acp-s1", "probe:probe-s1", "probe:probe-s2"]);
    assert!(!all.to_string().contains("probe-hidden"));
    assert!(!all.to_string().contains("probe-outside"));

    let (status, hidden) = search(&app, "hidden").await;
    assert_eq!(status, StatusCode::OK);
    assert!(hidden["results"].as_array().unwrap().is_empty(), "{hidden}");
    let (_, outside) = search(&app, "removed").await;
    assert!(
        outside["results"].as_array().unwrap().iter().all(|result| result["session"]["id"] != "probe:probe-outside"),
        "a session outside the configured roots is not searched: {outside}"
    );

    let (status, wrong_harness) = body(session_discovery::sessions_search(
        State(app.state.clone()),
        request("/api/sessions/search?q=native-only-word&harnessId=acp-probe"),
    ).await).await;
    assert_eq!(status, StatusCode::OK);
    assert!(wrong_harness["results"].as_array().unwrap().is_empty(), "{wrong_harness}");
    assert_eq!(wrong_harness["total"], 1);
    let (status, right_harness) = body(session_discovery::sessions_search(
        State(app.state.clone()),
        request("/api/sessions/search?q=native-only-word&harnessId=probe"),
    ).await).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(right_harness["results"].as_array().unwrap().len(), 1, "{right_harness}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn browse_filters_metadata_and_reports_an_unreadable_harness_honestly() {
    let app = fixture().await;
    let (status, found) = browse(&app, "?q=Other%20project").await;
    assert_eq!(status, StatusCode::OK, "{found}");
    let results = found["results"].as_array().unwrap();
    assert_eq!(results.len(), 1, "{found}");
    assert_eq!(results[0]["session"]["id"], "probe:probe-s2");
    assert!(results[0]["session"].get("model").is_none(), "Browse never guesses a model");

    let (status, acp) = browse(&app, "?harnessId=acp-probe").await;
    assert_eq!(status, StatusCode::OK, "{acp}");
    let results = acp["results"].as_array().unwrap();
    assert_eq!(results.len(), 1, "{acp}");
    assert_eq!(results[0]["contentAvailable"], false);
    assert_eq!(results[0]["hits"].as_array().unwrap()[0]["kind"], "title");
    assert_eq!(acp["titularOnly"], 1);
    assert_eq!(acp["content"], 0);

    let (status, secret) = search(&app, "secret").await;
    assert_eq!(status, StatusCode::OK, "{secret}");
    assert!(secret["results"].as_array().unwrap().is_empty(), "no reader, so no transcript claim: {secret}");
    assert_eq!(secret["titularOnly"], 1);

    assert_eq!(browse(&app, "?status=needs").await.0, StatusCode::OK);
    assert_eq!(browse(&app, "?age=today").await.0, StatusCode::OK);
    let (status, unknown_workspace) = browse(&app, "?workspaceId=not-a-workspace").await;
    assert_eq!(status, StatusCode::OK);
    assert!(unknown_workspace["results"].as_array().unwrap().is_empty());
    assert_eq!(browse(&app, "?status=bad").await.0, StatusCode::BAD_REQUEST);
    assert_eq!(browse(&app, "?age=decade").await.0, StatusCode::BAD_REQUEST);
    assert_eq!(search(&app, "p").await.0, StatusCode::BAD_REQUEST);

    app.state.session_marks().set(
        "probe:probe-s2",
        &awui_http::session_marks::MarkChange { archived: Some(true), ..Default::default() },
    );
    let (status, archived) = browse(&app, "?status=archived").await;
    assert_eq!(status, StatusCode::OK, "{archived}");
    let ids: Vec<&str> = archived["results"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|result| result["session"]["id"].as_str())
        .collect();
    assert_eq!(ids, vec!["probe:probe-s2"]);
}

/// Opening an old session is looking at it: its row keeps the saved date, on every list and in
/// the live event, until someone sends a message.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_old_session_keeps_its_date_until_someone_talks_in_it() {
    let app = fixture().await;
    let saved = app.probe.rows.iter().find(|row| row.native_id == "probe-s2").and_then(|row| row.updated_at).unwrap();
    let saved = awui_harness::chats::iso_of(saved);
    let workspace = app.state.workspaces().open(app.probe.rows[1].cwd.as_deref().unwrap()).await.unwrap();
    let date = async || {
        let response = app.router.clone().oneshot(request("/api/sessions")).await.unwrap();
        let (_, body) = body(response).await;
        let row = body["sessions"].as_array().unwrap().iter().find(|row| row["id"] == "probe:probe-s2").cloned().unwrap();
        row["updatedAt"].as_str().unwrap().to_string()
    };
    assert_eq!(date().await, saved);
    let chat = app.state.chats().create_with(app.probe.as_ref(), workspace.clone(), Some("probe-s2"), app.probe.transcripts["probe-s2"].clone());
    assert_eq!(date().await, saved, "opened, not talked in");
    let (_, listed) = harness_sessions(&app, "probe", &workspace.id).await;
    assert_eq!(listed["sessions"][0]["updatedAt"], saved.as_str());
    assert_eq!(chat.overview_meta()["updatedAt"], Value::Null, "the live event claims no date");

    chat.send("back again");
    assert!(date().await > saved, "a message is activity");
    assert!(chat.overview_meta()["updatedAt"].as_str().unwrap() > saved.as_str());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_live_chat_is_read_in_memory_and_its_saved_transcript_is_not_used() {
    let app = fixture().await;
    let chat = app.state.chats().create_with(app.probe.as_ref(), app.ws1.clone(), Some("probe-s1"), Vec::new());
    chat.send("live-only-word");
    assert_eq!(chat.session_id().as_deref(), Some("probe:probe-s1"));

    let (status, found) = search(&app, "live-only-word").await;
    assert_eq!(status, StatusCode::OK, "{found}");
    let results = found["results"].as_array().unwrap();
    assert_eq!(results.len(), 1, "{found}");
    assert_eq!(results[0]["session"]["id"], "probe:probe-s1");
    assert_eq!(results[0]["session"]["liveChatId"], chat.chat_id);
    assert_eq!(results[0]["hits"][0]["kind"], "prompt", "the saved title is what a session row carries");
    assert!(results[0]["hits"].as_array().unwrap().iter().all(|hit| hit["kind"] != "title"));

    let (_, native_only) = search(&app, "native-only-word").await;
    assert!(native_only["results"].as_array().unwrap().is_empty(), "the live transcript wins: {native_only}");

    let (status, listed) = harness_sessions(&app, "probe", &app.ws1.id).await;
    assert_eq!(status, StatusCode::OK, "{listed}");
    assert_eq!(ids(&listed), vec!["probe:probe-s1".to_string()]);
    assert_eq!(listed["sessions"][0]["liveChatId"], chat.chat_id);

    // A chat the harness has not saved yet is still a row, ahead of the saved ones.
    let unsaved = app.state.chats().create(app.probe.as_ref(), app.ws1.clone());
    let (status, listed) = harness_sessions(&app, "probe", &app.ws1.id).await;
    assert_eq!(status, StatusCode::OK, "{listed}");
    let listed_ids = ids(&listed);
    assert!(listed_ids.contains(&"probe:probe-s1".to_string()), "{listed}");
    let pending = listed["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["liveChatId"] == unsaved.chat_id)
        .expect("an unsaved live chat is a row");
    assert_eq!(pending["id"], json!(format!("probe:{}", unsaved.session_id().unwrap().trim_start_matches("probe:"))));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_native_preview_reads_the_harness_file_with_the_reference_bounds() {
    let app = fixture().await;
    let (status, native_preview) = preview(&app, "probe", &app.ws1.id, "probe:probe-s1").await;
    assert_eq!(status, StatusCode::OK, "{native_preview}");
    assert_eq!(native_preview["prompt"], "preview prompt two");
    assert_eq!(native_preview["answer"], "final **answer**");
    assert_eq!(native_preview["turns"], 2);
    assert_eq!(native_preview["model"], "probe/two");
    assert_eq!(native_preview["files"], json!(["src/app.ts"]), "deduped, relative, error and outside edits out");

    let (status, hidden) = preview(&app, "probe", &app.ws1.id, "probe:probe-hidden").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(hidden["code"], "no_preview");
    let (status, acp) = preview(&app, "acp-probe", &app.ws1.id, "acp-probe:acp-s1").await;
    assert_eq!(status, StatusCode::NOT_FOUND, "a harness with no reader has no preview");
    assert_eq!(acp["code"], "no_preview");
    assert_eq!(preview(&app, "probe", &app.ws1.id, "other:x").await.0, StatusCode::BAD_REQUEST);
    assert_eq!(preview(&app, "nope", &app.ws1.id, "probe:probe-s1").await.0, StatusCode::NOT_FOUND);
    assert_eq!(preview(&app, "probe", "nope", "probe:probe-s1").await.0, StatusCode::NOT_FOUND);
    assert_eq!(
        body(session_discovery::sessions_preview(State(app.state.clone()), request("/api/sessions/preview?harnessId=probe")).await).await.0,
        StatusCode::BAD_REQUEST
    );

    // A live chat's own items are the preview; the file is not re-read behind it.
    let chat = app.state.chats().create_with(app.probe.as_ref(), app.ws1.clone(), Some("probe-s1"), Vec::new());
    chat.send("live preview");
    let (status, live) = preview(&app, "probe", &app.ws1.id, "probe:probe-s1").await;
    assert_eq!(status, StatusCode::OK, "{live}");
    assert_eq!(live["prompt"], "live preview");
    assert_eq!(live["turns"], 1);
    assert_eq!(live["answer"], Value::Null);
    assert_eq!(live["model"], Value::Null);

    // A routine's session and a side chat's session are never the person's own preview.
    std::fs::write(
        app.state.config().state_dir.join("routine-runs.json"),
        json!({ "hidden": ["probe:probe-s1"] }).to_string(),
    )
    .unwrap();
    let (status, routine) = preview(&app, "probe", &app.ws1.id, "probe:probe-s1").await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{routine}");
    assert_eq!(routine["code"], "no_preview");
    assert!(routine["error"].as_str().unwrap().contains("routine"), "{routine}");

    app.state.side_chats().add(SideChatRecord {
        id: "side-1".into(),
        parent_session_id: "probe:probe-s1".into(),
        parent_workspace_id: app.ws1.id.clone(),
        session_id: "probe:probe-s2".into(),
        harness_id: "probe".into(),
        workspace_id: app.ws1.id.clone(),
        title: "A side question".into(),
        anchor_turn: Some(1),
        through_turn: 1,
        inherited_turns: Some(1),
        context_mode: "fork".into(),
        read_only: false,
        tool_activity: false,
        last_status: "idle".into(),
        interrupted: false,
        created_at: 1,
        updated_at: 1,
        last_opened_at: 1,
    });
    let (status, side) = preview(&app, "probe", &app.ws1.id, "probe:probe-s2").await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{side}");
    assert_eq!(side["code"], "no_preview");
    assert!(side["error"].as_str().unwrap().contains("side chat"), "{side}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn owned_and_discarded_sessions_never_open_a_second_writer() {
    let app = fixture().await;
    app.state.boards().create_room("Review", None, &app.ws1.id, &app.ws1.name, &app.ws1.path, &[MemberRecord {
        id: "member".into(), bot_id: "bot".into(), handle: "atlas".into(), rank: 0, can_lead: true,
        consultable: true, consultants: vec![], enabled: true,
        native_session: Some(NativeSessionRef { harness_id: "probe".into(), native_id: "probe-s1".into() }),
        delivered_seq: 0, session_revision: 0,
    }]).unwrap();
    let resume = |workspace: String, session: &str| {
        let mut request = request("/api/chats/resume");
        *request.method_mut() = axum::http::Method::POST;
        request.headers_mut().insert(axum::http::header::CONTENT_TYPE, "application/json".parse().unwrap());
        let body = serde_json::to_vec(&json!({"harnessId":"probe","workspaceId":workspace,"sessionId":session})).unwrap();
        request.headers_mut().insert(axum::http::header::CONTENT_LENGTH, body.len().into());
        let (head, _) = request.into_parts();
        Request::from_parts(head, Body::from(body))
    };
    let outcome = body(app.router.clone().oneshot(resume(app.ws1.id.clone(), "probe:probe-s1")).await.unwrap()).await;
    assert_eq!(outcome.1["error"].as_str().unwrap(), "That session belongs to a Board room", "{outcome:?}");
    assert_eq!(outcome.0, StatusCode::NOT_FOUND);

    app.state.side_chats().add(SideChatRecord {
        id: "discarded".into(), parent_session_id: "probe:probe-s2".into(), parent_workspace_id: app.ws1.id.clone(),
        session_id: "probe:probe-s2".into(), harness_id: "probe".into(), workspace_id: app.ws1.id.clone(),
        title: "Discarded".into(), anchor_turn: Some(1), through_turn: 1, inherited_turns: None, context_mode: "brief".into(),
        read_only: true, tool_activity: false, last_status: "done".into(), interrupted: false,
        created_at: 1, updated_at: 1, last_opened_at: 1,
    });
    assert!(app.state.side_chats().discard("discarded"));
    let outcome = body(app.router.clone().oneshot(resume(app.ws1.id.clone(), "probe:probe-s2")).await.unwrap()).await;
    assert_eq!(outcome.0, StatusCode::CONFLICT);
    assert_eq!(outcome.1["code"], "side_discarded");
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_routes_keep_their_refusals_and_ignore_an_unknown_browse_workspace() {
    let app = fixture().await;
    let (status, listed) = harness_sessions(&app, "nope", &app.ws1.id).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(listed["code"], "unknown_harness");
    let (status, listed) = harness_sessions(&app, "probe", "not-open").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(listed["code"], "unknown_workspace");
    assert_eq!(search(&app, "").await.0, StatusCode::BAD_REQUEST);
    assert_eq!(
        body(session_discovery::sessions_search(State(app.state.clone()), request("/api/sessions/search")).await).await.0,
        StatusCode::BAD_REQUEST
    );
}

/// A server just started has opened no project yet. The listing names each session's folder as its
/// `workspaceId`; resuming by that id once answered 404 "unknown_workspace" (the listing named the
/// folder but never opened it), so the native clients could open only sessions in folders opened
/// since the start. The listing now opens what it names, as the reference's `workspaceFor` does.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_listed_session_in_a_folder_not_yet_opened_resumes_by_its_listed_workspace() {
    let app = fixture_with(true).await;
    let (status, listed) = body(app.router.clone().oneshot(request("/api/sessions")).await.unwrap()).await;
    assert_eq!(status, StatusCode::OK);
    let row = listed["sessions"].as_array().unwrap().iter().find(|row| row["id"] == "probe:probe-s3").cloned().expect("the unopened folder's session is listed");
    let workspace = row["workspaceId"].as_str().unwrap().to_string();
    assert!(listed["workspaces"].as_array().unwrap().iter().any(|w| w["id"] == workspace.as_str()), "its project is listed");

    let mut resume = request("/api/chats/resume");
    *resume.method_mut() = axum::http::Method::POST;
    resume.headers_mut().insert(axum::http::header::CONTENT_TYPE, "application/json".parse().unwrap());
    let payload = serde_json::to_vec(&json!({"harnessId":"probe","workspaceId":workspace,"sessionId":"probe:probe-s3"})).unwrap();
    resume.headers_mut().insert(axum::http::header::CONTENT_LENGTH, payload.len().into());
    let (head, _) = resume.into_parts();
    let (status, opened) = body(app.router.clone().oneshot(Request::from_parts(head, Body::from(payload))).await.unwrap()).await;
    assert_eq!(status, StatusCode::CREATED, "{opened}");
    assert_eq!(opened["sessionId"], "probe:probe-s3");
    assert_eq!(opened["workspace"]["id"], workspace.as_str());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn concurrent_list_reads_share_one_store_walk_and_a_change_is_seen_next() {
    let app = fixture().await;
    // Eight concurrent reads of the same listing share one walk of the adapter's store.
    let mut readers = Vec::new();
    for _ in 0..8 {
        let router = app.router.clone();
        readers.push(tokio::spawn(async move { body(router.oneshot(request("/api/sessions")).await.unwrap()).await }));
    }
    for reader in readers {
        let (status, listed) = reader.await.unwrap();
        assert_eq!(status, StatusCode::OK, "{listed}");
    }
    assert_eq!(app.probe.walks.load(std::sync::atomic::Ordering::SeqCst), 1, "one walk serves every concurrent listing");
    // A repeated read within the cache window is served from the cache too.
    let (status, _) = body(app.router.clone().oneshot(request("/api/sessions")).await.unwrap()).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(app.probe.walks.load(std::sync::atomic::Ordering::SeqCst), 1);

    // Creating a chat, renaming it, and marking it each invalidate the cache: the very next GET sees them.
    let mut open = request("/api/chats");
    *open.method_mut() = axum::http::Method::POST;
    open.headers_mut().insert(axum::http::header::CONTENT_TYPE, "application/json".parse().unwrap());
    let payload = serde_json::to_vec(&json!({"harnessId":"probe","workspaceId":app.ws1.id})).unwrap();
    open.headers_mut().insert(axum::http::header::CONTENT_LENGTH, payload.len().into());
    let (head, _) = open.into_parts();
    let (status, created) = body(app.router.clone().oneshot(Request::from_parts(head, Body::from(payload))).await.unwrap()).await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    let chat_id = created["chatId"].as_str().unwrap().to_string();
    let (status, listed) = body(app.router.clone().oneshot(request("/api/sessions")).await.unwrap()).await;
    assert_eq!(status, StatusCode::OK);
    assert!(listed["sessions"].as_array().unwrap().iter().any(|row| row["liveChatId"] == chat_id.as_str()), "a new chat is listed on the next GET: {listed}");

    let mut rename = request(&format!("/api/chats/{chat_id}/rename"));
    *rename.method_mut() = axum::http::Method::POST;
    rename.headers_mut().insert(axum::http::header::CONTENT_TYPE, "application/json".parse().unwrap());
    let payload = serde_json::to_vec(&json!({"name":"Renamed right away"})).unwrap();
    rename.headers_mut().insert(axum::http::header::CONTENT_LENGTH, payload.len().into());
    let (head, _) = rename.into_parts();
    let (status, renamed) = body(app.router.clone().oneshot(Request::from_parts(head, Body::from(payload))).await.unwrap()).await;
    assert_eq!(status, StatusCode::OK, "{renamed}");
    let (_, listed) = body(app.router.clone().oneshot(request("/api/sessions")).await.unwrap()).await;
    let row = listed["sessions"].as_array().unwrap().iter().find(|row| row["liveChatId"] == chat_id.as_str()).unwrap_or_else(|| panic!("chat row missing: {listed}"));
    assert_eq!(row["title"], "Renamed right away", "a rename shows on the very next GET");

    let (_, pin) = {
        let mut mark = request("/api/sessions/marks");
        *mark.method_mut() = axum::http::Method::POST;
        mark.headers_mut().insert(axum::http::header::CONTENT_TYPE, "application/json".parse().unwrap());
        let payload = serde_json::to_vec(&json!({"sessionId": row["id"], "pinned": true})).unwrap();
        mark.headers_mut().insert(axum::http::header::CONTENT_LENGTH, payload.len().into());
        let (head, _) = mark.into_parts();
        body(app.router.clone().oneshot(Request::from_parts(head, Body::from(payload))).await.unwrap()).await
    };
    assert_eq!(pin["pinned"], true, "{pin}");
    let (_, listed) = body(app.router.clone().oneshot(request("/api/sessions")).await.unwrap()).await;
    let row = listed["sessions"].as_array().unwrap().iter().find(|row| row["liveChatId"] == chat_id.as_str()).unwrap();
    assert_eq!(row["pinned"], true, "a mark change shows on the very next GET");
    assert!(app.probe.walks.load(std::sync::atomic::Ordering::SeqCst) >= 2, "a change forces a fresh walk");
}

/// A real harness file: the search and preview cache a transcript keyed on its size and mtime,
/// so an edited session is read again and shows its new words on the next request.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_edited_harness_session_file_is_read_again() {
    let root = Temporary::new("awui-edit-re-read");
    for dir in ["project", "home", "state"] {
        std::fs::create_dir_all(root.0.join(dir)).unwrap();
    }
    let env = Env::from_pairs(&[
        ("HOME", root.0.join("home").to_str().unwrap()),
        ("AWUI_CONFIG_DIR", ""),
        ("AWUI_STATE_DIR", root.0.join("state").to_str().unwrap()),
        ("WORKSPACE_ROOTS", root.0.to_str().unwrap()),
        ("AWUI_HERDR", "0"),
    ]);
    let config = load_config(&env, None).unwrap();
    let (workspaces, _) = Workspaces::create(std::slice::from_ref(&root.0), root.0.join("home")).await;
    let project = root.0.join("project");
    let adapter = Arc::new(awui_harness::pi::PiAdapter::with_launch("pi", Some(&awui_core::user_config::LaunchSetting {
        command: None,
        args: Vec::new(),
        env: awui_core::user_config::EnvMap(vec![("PI_CODING_AGENT_DIR".into(), root.0.join("home/agent").to_string_lossy().to_string())]),
    })));
    let bucket = root.0.join("home/agent/sessions").join(awui_harness::pi_sessions::sessions_dir_name(&project.to_string_lossy()));
    std::fs::create_dir_all(&bucket).unwrap();
    let file = bucket.join("2026-12-06T10-00-00-000Z_native-edit.jsonl");
    let write = |prompt: &str, minute: u8| std::fs::write(&file, [
        json!({"type":"session","id":"native-edit","cwd":project.to_string_lossy(),"timestamp":"2026-12-06T10:00:00.000Z"}).to_string(),
        json!({"type":"message","id":"u","parentId":null,"timestamp":format!("2026-12-06T10:0{minute}:01.000Z"),"message":{"role":"user","content":prompt}}).to_string(),
        json!({"type":"message","id":"a","parentId":"u","timestamp":format!("2026-12-06T10:0{minute}:02.000Z"),"message":{"role":"assistant","content":[{"type":"text","text":"done"}]}}).to_string(),
    ].join("\n")).unwrap();
    write("firstword prompt", 0);
    let chats = Arc::new(Chats::new()); chats.set_self();
    let runner = || awui_core::github::Runner::new("gh", "git");
    let options = AppOptions {
        config: config.clone(), web: WebAssets::default(), secret: vec![7; 32], password: None, user_config: None, env, version: "test".into(),
        terminals: Arc::new(Terminals::new()), workspaces: Arc::new(workspaces), chats,
        harnesses: vec![adapter.status()], adapters: vec![adapter.clone()],
        orchestration: None, trees: Arc::new(awui_core::worktrees::ManagedWorktrees::new(runner())),
        stacks: Arc::new(awui_core::stacks::PrStacks::open(runner(), &config.state_dir.join("pr-stacks.json"))),
        github: runner(), normalizer_transport: Arc::new(awui_http::normalizer::UreqTransport), log: Arc::new(|_| {}),
    };
    let (router, _state) = build_app(options, InviteStore::open(None), Board::open(None), SavedPrompts::open(None));
    let request = |uri: &str| {
        let mut req = Request::builder().header(axum::http::header::HOST, "127.0.0.1:4783").uri(uri).body(Body::empty()).unwrap();
        req.extensions_mut().insert(Trusted { trust: Trust { kind: HostKind::Loopback, authority: "127.0.0.1:4783".into(), local: true }, headers: axum::http::HeaderMap::new() });
        req.extensions_mut().insert(axum::extract::ConnectInfo("127.0.0.1:4783".parse::<std::net::SocketAddr>().unwrap()));
        req
    };
    use tower::ServiceExt;
    let (status, found) = body(router.clone().oneshot(request("/api/sessions/search?q=firstword")).await.unwrap()).await;
    assert_eq!(status, StatusCode::OK, "{found}");
    assert_eq!(found["results"].as_array().unwrap().len(), 1, "{found}");
    // The session is talked in again: its old words are gone and new words appear.
    write("secondword prompt with a longer line so the size also differs", 1);
    let (status, old) = body(router.clone().oneshot(request("/api/sessions/search?q=firstword")).await.unwrap()).await;
    assert_eq!(status, StatusCode::OK, "{old}");
    assert!(old["results"].as_array().unwrap().is_empty(), "an edited file is read again: {old}");
    let (status, fresh) = body(router.clone().oneshot(request("/api/sessions/search?q=secondword")).await.unwrap()).await;
    assert_eq!(status, StatusCode::OK, "{fresh}");
    assert_eq!(fresh["results"].as_array().unwrap().len(), 1, "{fresh}");
    let workspace = found["workspaces"][0]["id"].as_str().unwrap();
    let (status, preview) = body(router.clone().oneshot(request(&format!("/api/sessions/preview?harnessId=pi&workspaceId={workspace}&sessionId=pi:native-edit"))).await.unwrap()).await;
    assert_eq!(status, StatusCode::OK, "{preview}");
    assert_eq!(preview["prompt"], "secondword prompt with a longer line so the size also differs");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn usage_counts_every_listed_sessions_calls_and_no_hidden_one() {
    let app = fixture_with(true).await;
    let (status, report) = body(app.router.clone().oneshot(request("/api/usage?days=7&tz=0")).await.unwrap()).await;
    assert_eq!(status, StatusCode::OK, "{report}");
    assert_eq!(report["totals"]["input"], 400, "three probe sessions and the ACP one: {report}");
    assert_eq!((&report["scanned"], &report["total"], &report["truncated"]), (&json!(4), &json!(4), &json!(false)));
    assert_eq!(report["byHarness"][0], json!({ "harnessId": "probe", "sessions": 3, "totals": report["byHarness"][0]["totals"] }));
    let top = report["top"].as_array().unwrap();
    assert!(top.iter().all(|row| row["session"]["updatedAt"].as_str().is_some_and(|at| at.ends_with('Z'))), "{report}");
    assert!(top.iter().any(|row| row["session"]["id"] == "probe:probe-s1" && row["session"]["title"] == "Native report"), "{report}");
    assert!(!report.to_string().contains("probe-hidden") && !report.to_string().contains("probe-outside"), "{report}");
    for bad in ["days=0", "days=366", "days=x", "tz=900"] {
        let (status, _) = body(app.router.clone().oneshot(request(&format!("/api/usage?{bad}"))).await.unwrap()).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{bad}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn search_browse_and_usage_reuse_listings_but_keep_marks_and_hidden_rules_fresh() {
    let app = fixture_with(true).await;
    let walks = || app.probe.walks.load(std::sync::atomic::Ordering::SeqCst);
    assert_eq!(walks(), 0);
    assert_eq!(search(&app, "native").await.0, StatusCode::OK);
    assert_eq!(walks(), 1, "the first search walks each harness listing once");
    assert_eq!(search(&app, "other").await.0, StatusCode::OK);
    assert_eq!(walks(), 1, "a second search reuses the short-lived listing");
    let (_, first_browse) = browse(&app, "").await;
    assert_eq!(walks(), 1, "browse shares the search listing");
    assert!(first_browse["results"].as_array().unwrap().iter().any(|result| result["session"]["id"] == "probe:probe-s2"));

    // Hidden ownership changes with no sidebar hook take effect on the very next request.
    let routine_file = app.state.config().state_dir.join("routine-runs.json");
    std::fs::write(&routine_file, json!({ "hidden": ["probe:probe-s2"] }).to_string()).unwrap();
    let (_, hidden) = browse(&app, "").await;
    assert!(hidden["results"].as_array().unwrap().iter().all(|result| result["session"]["id"] != "probe:probe-s2"), "{hidden}");
    std::fs::remove_file(&routine_file).unwrap();
    let (_, shown) = browse(&app, "").await;
    assert!(shown["results"].as_array().unwrap().iter().any(|result| result["session"]["id"] == "probe:probe-s2"), "{shown}");

    // A mark write is visible on the very next request; its hook clears cached listings.
    app.state.session_marks().set(
        "probe:probe-s2",
        &awui_http::session_marks::MarkChange { archived: Some(true), ..Default::default() },
    );
    let (_, archived) = browse(&app, "?status=archived").await;
    let archived_ids: Vec<&str> = archived["results"].as_array().unwrap().iter().filter_map(|result| result["session"]["id"].as_str()).collect();
    assert_eq!(archived_ids, vec!["probe:probe-s2"], "{archived}");

    // Usage lists up to 1000 sessions per harness, so its keys are separate and also reused.
    let (status, _) = body(app.router.clone().oneshot(request("/api/usage?days=7&tz=0")).await.unwrap()).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(walks(), 3, "usage walks its larger listing once");
    let (status, _) = body(app.router.clone().oneshot(request("/api/usage?days=7&tz=0")).await.unwrap()).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(walks(), 3, "a second usage reuses its listing");
    app.state.invalidate_sessions();
    assert_eq!(search(&app, "native").await.0, StatusCode::OK);
    assert_eq!(walks(), 4, "an explicit invalidation forces a fresh listing");
}
