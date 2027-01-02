#![cfg(unix)]
//! Race cleanup through the real router and real temporary git worktrees. No real
//! harness session or developer git configuration is used by these checks.

use awui_core::config::{Env, load_config};
use awui_core::saved_prompts::SavedPrompts;
use awui_core::workspaces::{WorkspaceInfo, Workspaces};
use awui_harness::chats::Chats;
use awui_harness::fake::FakeAdapter;
use awui_harness::types::Adapter;
use awui_http::app::{AppOptions, build_app};
use awui_http::assets::WebAssets;
use awui_http::boards::Board;
use awui_http::invites::{InviteStore, invites_file_of};
use awui_http::races::{RaceMember, RaceRecord, RaceWinner};
use awui_http::terminal::Terminals;
use serde_json::{Value, json};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

struct Temporary(PathBuf);
impl Temporary {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("awui-races-http-{}-{}", std::process::id(), rand::random::<u64>()));
        for dir in ["repo", "home", "state"] { std::fs::create_dir_all(root.join(dir)).unwrap(); }
        std::fs::set_permissions(root.join("state"), std::fs::Permissions::from_mode(0o700)).unwrap();
        Self(root)
    }
    fn path(&self, name: &str) -> PathBuf { self.0.join(name) }
}
impl Drop for Temporary {
    fn drop(&mut self) {
        // A deliberately kept member must not leave its linked worktree behind this fixture.
        let root = self.path("repo");
        let _ = Command::new("git").current_dir(&root).args(["worktree", "prune"]).status();
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn git(path: &Path, args: &[&str]) -> String {
    let output = Command::new("git").current_dir(path).args(args).env("GIT_TERMINAL_PROMPT", "0").output().unwrap();
    assert!(output.status.success(), "git {}: {}", args.join(" "), String::from_utf8_lossy(&output.stderr));
    String::from_utf8_lossy(&output.stdout).trim().to_string()
}

fn member(chat_id: &str, branch: &str, path: &Path) -> RaceMember {
    RaceMember {
        chat_id: chat_id.into(),
        worktree_id: branch.into(),
        worktree: branch.into(),
        path: path.to_string_lossy().into_owned(),
        branch: format!("awui/{branch}"),
        harness_id: "fake".into(),
        model: None,
        thinking_level: None,
        started_at: 1,
        fork: String::new(),
    }
}

async fn fixture() -> (Temporary, axum::Router, awui_http::app::AppState, WorkspaceInfo, PathBuf, String) {
    let temporary = Temporary::new();
    let repo = temporary.path("repo");
    git(&repo, &["init", "-q", "-b", "main"]);
    std::fs::write(repo.join("a.txt"), "base\n").unwrap();
    git(&repo, &["add", "a.txt"]);
    git(&repo, &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-qm", "base"]);
    let (workspaces, warnings) = Workspaces::create(&[repo.clone()], temporary.path("home")).await;
    assert!(warnings.is_empty(), "{warnings:?}");
    let config = load_config(&Env::from_pairs(&[
        ("HOST", "127.0.0.1"),
        ("HOME", temporary.path("home").to_str().unwrap()),
        ("AWUI_CONFIG_DIR", ""),
        ("AWUI_STATE_DIR", temporary.path("state").to_str().unwrap()),
        ("WORKSPACE_ROOTS", repo.to_str().unwrap()),
    ]), None).unwrap();
    let runner = || awui_core::github::Runner::new(PathBuf::from("gh"), PathBuf::from("git"));
    let chats = Arc::new(Chats::new());
    chats.set_self();
    let adapter: Arc<dyn Adapter> = Arc::new(FakeAdapter::new(None, None));
    let status = adapter.status();
    let state_dir = config.state_dir.clone();
    let (app, state) = build_app(AppOptions {
        config: config.clone(), web: WebAssets::default(), secret: vec![7; 32], password: None, user_config: None, env: Env::default(), version: "test".into(),
        terminals: Arc::new(Terminals::new()), workspaces: Arc::new(workspaces), chats, harnesses: vec![status], adapters: vec![adapter], github: runner(),
orchestration: None,
        trees: Arc::new(awui_core::worktrees::ManagedWorktrees::new(runner())), stacks: Arc::new(awui_core::stacks::PrStacks::open(runner(), &state_dir.join("pr-stacks.json"))), log: Arc::new(|_| {}),
        normalizer_transport: Arc::new(awui_http::normalizer::UreqTransport),
    }, InviteStore::open(Some(invites_file_of(&state_dir))), Board::open(None), SavedPrompts::open(None));
    let workspace = state.workspaces().open(repo.to_str().unwrap()).await.unwrap();
    let winner = repo.join(".awui/worktrees/winner");
    let loser = repo.join(".awui/worktrees/loser");
    for (path, branch) in [(&winner, "awui/winner"), (&loser, "awui/loser")] {
        git(&repo, &["worktree", "add", "-q", "-b", branch, "--", path.to_str().unwrap(), "HEAD"]);
    }
    let fork = git(&repo, &["rev-parse", "HEAD"]);
    let mut members = Vec::new();
    for (id, name, path) in [("winner", "winner", &winner), ("loser", "loser", &loser)] {
        let chat_workspace = state.workspaces().open(path.to_str().unwrap()).await.unwrap();
        let chat = state.chats().create_with(state.adapters()[0].as_ref(), chat_workspace, None, Vec::new());
        // The cleanup addresses chat ids, not generated branch ids, so use a separate branch name.
        let mut row = member(name, name, path);
        row.chat_id = chat.chat_id.clone();
        row.worktree_id = id.into();
        row.fork = fork.clone();
        members.push(row);
    }
    let winner_id = members[0].chat_id.clone();
    let loser_id = members[1].chat_id.clone();
    state.races().create(RaceRecord {
        id: "race-1".into(), workspace_id: workspace.id.clone(), workspace_path: workspace.path.clone(), workspace_name: workspace.name.clone(), prompt: "compare".into(), base: "HEAD".into(), created_at: 1,
        members,
        winner: Some(RaceWinner { chat_id: winner_id, mode: "keep".into(), at: 1 }), cleaned_at: None,
    });
    (temporary, app, state, workspace, winner, loser_id)
}

struct Server { base: String, handle: tokio::task::JoinHandle<()> }
impl Drop for Server { fn drop(&mut self) { self.handle.abort(); } }
async fn serve(router: axum::Router) -> Server {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let handle = tokio::spawn(async move { let _ = axum::serve(listener, router.into_make_service_with_connect_info::<std::net::SocketAddr>()).await; });
    let started = Instant::now();
    loop {
        if request(&base, "POST", "/api/races/missing/cleanup", Some(json!({}))).0.starts_with("HTTP/1.1 404") { break }
        assert!(started.elapsed() < Duration::from_secs(10), "the isolated server did not start");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    Server { base, handle }
}

fn request(base: &str, method: &str, route: &str, body: Option<Value>) -> (String, Value) {
    let mut stream = TcpStream::connect(base.trim_start_matches("http://")).unwrap();
    stream.set_read_timeout(Some(Duration::from_secs(15))).unwrap();
    let payload = body.map_or(String::new(), |body| body.to_string());
    write!(stream, "{method} {route} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{payload}", payload.len()).unwrap();
    let mut text = String::new();
    stream.read_to_string(&mut text).unwrap();
    let status = text.lines().next().unwrap_or("").to_string();
    let document = serde_json::from_str(text.split("\r\n\r\n").last().unwrap_or("")).unwrap_or_else(|_| json!({ "transport": text }));
    (status, document)
}
async fn http(base: &str, route: &str, body: Value) -> (String, Value) {
    let base = base.to_string();
    let route = route.to_string();
    tokio::task::spawn_blocking(move || request(&base, "POST", &route, Some(body))).await.unwrap()
}

fn row(body: &Value, chat_id: &str) -> Value {
    body["results"].as_array().unwrap().iter().find(|row| row["chatId"] == chat_id).cloned().unwrap_or_else(|| panic!("member {chat_id} missing from {body}"))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cleanup_keeps_unmerged_work_and_removes_only_a_discarded_branch() {
    let (temporary, app, state, workspace, winner, loser_id) = fixture().await;
    let winner_id = state.races().get("race-1").unwrap().winner.unwrap().chat_id;
    let repo = temporary.path("repo");
    let loser = repo.join(".awui/worktrees/loser");
    let loser_branch = git(&loser, &["branch", "--show-current"]);
    std::fs::write(loser.join("a.txt"), "loser\n").unwrap();
    git(&loser, &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-qam", "loser"]);
    let server = serve(app).await;
    let (status, refused) = http(&server.base, "/api/races/race-1/cleanup", json!({ "discard": "all" })).await;
    assert!(status.starts_with("HTTP/1.1 400"), "{refused}");
    assert_eq!(refused["code"], "invalid_request");
    assert!(loser.exists());
    assert_eq!(git(&repo, &["branch", "--format", "%(refname:short)", "--list", &loser_branch]), loser_branch);
    let (status, body) = http(&server.base, "/api/races/race-1/cleanup", json!({})).await;
    assert!(status.starts_with("HTTP/1.1 200"), "{body}");
    assert_eq!(row(&body, &loser_id), json!({ "chatId": &loser_id, "removed": false, "branchRemoved": false, "reason": "unmerged" }));
    assert!(loser.exists());
    assert!(state.chats().get(&loser_id).is_some());
    assert_eq!(git(&repo, &["branch", "--format", "%(refname:short)", "--list", &loser_branch]), loser_branch);
    assert_eq!(body["race"]["winnerChatId"], winner_id);
    // A later cleanup without discard must never take the work preserved by the first check.
    let (status, again) = http(&server.base, "/api/races/race-1/cleanup", json!({})).await;
    assert!(status.starts_with("HTTP/1.1 200"), "{again}");
    assert_eq!(row(&again, &loser_id), json!({ "chatId": &loser_id, "removed": false, "branchRemoved": false, "reason": "unmerged" }));
    assert!(loser.exists());

    let (status, discarded) = http(&server.base, "/api/races/race-1/cleanup", json!({ "discard": [loser_id] })).await;
    assert!(status.starts_with("HTTP/1.1 200"), "{discarded}");
    assert_eq!(row(&discarded, &loser_id), json!({ "chatId": &loser_id, "removed": true, "branchRemoved": true, "reason": null }));
    assert!(!loser.exists());
    assert!(state.chats().get(&loser_id).is_none());
    assert_eq!(git(&repo, &["branch", "--list", &loser_branch]), "");
    assert!(winner.exists());
    assert!(state.chats().get(&winner_id).is_some());
    assert!(state.trees().list(&workspace).await.is_empty());
    assert_eq!(discarded["race"]["members"].as_array().unwrap().len(), 1);
}

/// Two members, no winner picked: the fixture's race before its choice.
fn unpicked(state: &awui_http::app::AppState) -> String {
    let mut record = state.races().get("race-1").unwrap();
    record.id = "race-2".into();
    record.winner = None;
    let chat = record.members[0].chat_id.clone();
    state.races().create(record);
    chat
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn applying_a_winner_writes_its_whole_tree_into_the_checkout_uncommitted() {
    let (temporary, app, state, _, winner, _) = fixture().await;
    let repo = temporary.path("repo");
    let chat = unpicked(&state);
    // One change committed, one not, one file git has never seen: a member need not commit.
    std::fs::write(winner.join("a.txt"), "winner\n").unwrap();
    git(&winner, &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-qam", "winner"]);
    std::fs::write(winner.join("a.txt"), "winner, later\n").unwrap();
    std::fs::write(winner.join("new.bin"), [0u8, 159, 146, 150, 10]).unwrap();
    let before = git(&winner, &["status", "--porcelain"]);
    let head = git(&repo, &["rev-parse", "HEAD"]);
    let server = serve(app).await;
    let (status, picked) = http(&server.base, "/api/races/race-2/winner", json!({ "chatId": chat, "mode": "apply" })).await;
    assert!(status.starts_with("HTTP/1.1 200"), "{status} {picked}");
    assert_eq!(std::fs::read_to_string(repo.join("a.txt")).unwrap(), "winner, later\n");
    assert_eq!(std::fs::read(repo.join("new.bin")).unwrap(), [0u8, 159, 146, 150, 10]);
    assert_eq!(git(&repo, &["rev-parse", "HEAD"]), head, "nothing is committed");
    assert_eq!(git(&repo, &["diff", "--cached", "--name-only"]), "", "nothing is staged");
    assert_eq!(git(&winner, &["status", "--porcelain"]), before, "the member's own tree is only read");
    let choice = state.races().get("race-2").unwrap().winner.unwrap();
    assert_eq!((choice.chat_id, choice.mode), (chat, "apply".to_string()));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_winner_that_cannot_be_applied_is_refused_and_not_recorded() {
    let (temporary, app, state, _, winner, _) = fixture().await;
    let repo = temporary.path("repo");
    let chat = unpicked(&state);
    let server = serve(app).await;
    let pick = |mode: &'static str| http(&server.base, "/api/races/race-2/winner", json!({ "chatId": chat, "mode": mode }));

    let (status, body) = pick("merge").await;
    assert!(status.starts_with("HTTP/1.1 400"), "{status} {body}");
    let (status, body) = pick("apply").await;
    assert!(status.starts_with("HTTP/1.1 409"), "{status} {body}");
    assert_eq!(body["code"], "nothing_to_apply");

    std::fs::write(winner.join("a.txt"), "winner\n").unwrap();
    std::fs::write(repo.join("a.txt"), "mine\n").unwrap();
    let (_, body) = pick("apply").await;
    assert_eq!(body["code"], "dirty_checkout");
    assert_eq!(std::fs::read_to_string(repo.join("a.txt")).unwrap(), "mine\n");

    git(&repo, &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-qam", "moved on"]);
    let (_, body) = pick("apply").await;
    assert_eq!(body["code"], "head_moved");
    assert_eq!(std::fs::read_to_string(repo.join("a.txt")).unwrap(), "mine\n");
    assert!(state.races().get("race-2").unwrap().winner.is_none(), "a refusal records no winner");

    // Keeping it writes nothing, so a moved checkout does not matter.
    let (status, body) = pick("keep").await;
    assert!(status.starts_with("HTTP/1.1 200"), "{status} {body}");
    assert_eq!(std::fs::read_to_string(repo.join("a.txt")).unwrap(), "mine\n");
    assert_eq!(state.races().get("race-2").unwrap().winner.unwrap().mode, "keep");
}

/// A run is an agent, a model and a level, and the same agent may run more than once. The chosen model has to reach
/// the agent itself, not only the picture of the chat, and a refused one is that run's failure.
#[tokio::test(flavor = "multi_thread")]
async fn a_comparison_puts_each_run_on_its_own_model_and_may_repeat_an_agent() {
    let (_temporary, app, state, workspace, _, _) = fixture().await;
    let body = json!({
        "workspaceId": workspace.id, "name": "twice", "base": "HEAD", "prompt": "what model is this",
        "choices": [
            { "harnessId": "fake", "model": "fake/slow", "thinkingLevel": "high" },
            { "harnessId": "fake" },
            { "harnessId": "fake", "model": "fake/gone" },
        ],
    });
    let server = serve(app).await;
    let (status, answer) = http(&server.base, "/api/compare", body).await;
    assert!(status.contains("201"), "{status}: {answer}");
    let results = answer["results"].as_array().unwrap();
    assert_eq!(results.len(), 3);
    assert_eq!((&results[0]["snapshot"]["config"]["model"], &results[0]["snapshot"]["config"]["thinkingLevel"]), (&json!("fake/slow"), &json!("high")));
    assert!(results[1]["tree"]["branch"].as_str().unwrap().starts_with("awui/twice-fake-2-"), "{}", results[1]["tree"]);
    assert!(results[2]["snapshot"].is_null() && results[2]["error"].as_str().is_some_and(|why| why.contains("refused")), "{}", results[2]);
    let race = state.races().get(answer["raceId"].as_str().unwrap()).unwrap();
    assert_eq!(race.members.len(), 2, "the refused run is not a member");
    assert_eq!(race.members[0].model.as_deref(), Some("fake/slow"));
    assert_eq!(race.members[0].thinking_level.as_deref(), Some("high"));
    assert_eq!(race.members[1].model, None);
}
