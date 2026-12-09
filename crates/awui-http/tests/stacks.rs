#![cfg(unix)]
//! PR stacks and managed checkout-pr flows over the real HTTP router. The fake gh is
//! explicit and private; git runs real temporary repositories and bare pull-ref remotes.

use awui_core::config::{Env, load_config};
use awui_core::saved_prompts::SavedPrompts;
use awui_core::workspaces::Workspaces;
use awui_harness::chats::Chats;
use awui_harness::fake::FakeAdapter;
use awui_harness::types::Adapter;
use awui_http::app::{AppOptions, build_app};
use awui_http::assets::WebAssets;
use awui_http::boards::Board;
use awui_http::invites::{InviteStore, invites_file_of};
use awui_http::terminal::Terminals;
use serde_json::{Value, json};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::Duration;

struct Temporary(PathBuf);
impl Temporary {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("awui-stacks-http-{}", std::process::id().to_string() + &rand::random::<u64>().to_string()));
        for dir in ["repo", "remote", "home", "config/awui", "state"] { std::fs::create_dir_all(root.join(dir)).unwrap(); }
        std::fs::set_permissions(root.join("state"), std::fs::Permissions::from_mode(0o700)).unwrap();
        Self(root)
    }
    fn path(&self, name: &str) -> PathBuf { self.0.join(name) }
}
impl Drop for Temporary { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); } }

fn git(path: &Path, args: &[&str]) -> String {
    let out = Command::new("git").current_dir(path).args(args).env("GIT_TERMINAL_PROMPT", "0").output().unwrap();
    assert!(out.status.success(), "git {}: {}", args.join(" "), String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn edit(root: &Path, text: &str) {
    std::fs::write(root.join("a.txt"), text).unwrap();
    git(root, &["add", "."]);
    git(root, &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-qm", text]);
}

struct Fixture { gh: PathBuf, repo: PathBuf, workspace: WorkspaceInfo }
struct WorkspaceInfo { id: String }

fn fixture(auto_delete: bool) -> (Temporary, Fixture) {
    let t = Temporary::new();
    let repo = t.path("repo");
    let remote = t.path("remote");
    git(&remote, &["init", "--bare", "-q"]);
    git(&repo, &["init", "-q", "-b", "main"]);
    edit(&repo, "base");
    git(&repo, &["remote", "add", "origin", remote.to_str().unwrap()]);
    for (branch, text) in [("layer-1", "one"), ("layer-2", "two"), ("layer-3", "three")] {
        git(&repo, &["checkout", "-qb", branch]);
        edit(&repo, text);
    }
    git(&repo, &["push", "-q", "origin", "main", "layer-1", "layer-2", "layer-3"]);
    let mut prs = json!({});
    for (n, branch) in [(42, "layer-1"), (43, "layer-2"), (44, "layer-3")] {
        let oid = git(&remote, &["rev-parse", branch]);
        prs[n.to_string()] = json!({"state":"OPEN","base": if n == 42 { "main" } else if n == 43 { "layer-1" } else { "layer-2" }, "head":branch,"oid":oid});
        git(&remote, &["update-ref", &format!("refs/pull/{n}/head"), &oid]);
    }
    std::fs::write(repo.join("gh-prs.json"), prs.to_string()).unwrap();
    std::fs::write(repo.join("gh-settings.json"), json!({"autoDeleteBranches":auto_delete,"mergeLog":true}).to_string()).unwrap();
    std::fs::write(repo.join("gh-log.json"), "[]").unwrap();
    let gh = t.path("gh");
    let script = r#"#!/usr/bin/env node
const fs = require("node:fs");
const { execFileSync } = require("node:child_process");
const root = process.cwd();
const file = root + "/gh-prs.json";
const prs = JSON.parse(fs.readFileSync(file, "utf8"));
const settings = JSON.parse(fs.readFileSync(root + "/gh-settings.json", "utf8"));
const a = process.argv.slice(2), n = Number(/^\d+$/.test(a[2] || "") ? a[2] : 0), pr = prs[n];
const save = () => fs.writeFileSync(file, JSON.stringify(prs));
const log = (value) => { const v = JSON.parse(fs.readFileSync(root + "/gh-log.json", "utf8")); v.push(value); fs.writeFileSync(root + "/gh-log.json", JSON.stringify(v)); };
const head = () => execFileSync("git", ["rev-parse", "HEAD"], { encoding: "utf8" }).trim();
if (a[0] === "auth") process.exit(0);
if (a[0] === "pr" && a[1] === "view") {
  if (!pr) process.exit(1);
  console.log(JSON.stringify({url:"https://github.com/example/repo/pull/"+n,title:"PR "+n,state:pr.state,isDraft:false,baseRefName:pr.base,headRefName:pr.head,headRefOid:pr.oid})); process.exit(0);
}
if (a[0] === "pr" && a[1] === "create") {
  const base = a[a.indexOf("--base")+1], next = 100 + Object.keys(prs).length;
  prs[next] = {state:"OPEN",base,head:a[a.indexOf("--head")+1],oid:head()}; save(); log(a); console.log("https://github.com/example/repo/pull/"+next); process.exit(0);
}
if (a[0] === "pr" && a[1] === "checks") {
  if (!pr) process.exit(8); console.log(JSON.stringify([{name:"tests",state:pr.state === "BLOCKED" ? "failure" : "pass",link:"https://github.com/example/repo/actions/"+n}])); process.exit(0);
}
if (a[0] === "pr" && a[1] === "merge") {
  log(a); if (!pr) process.exit(1);
  const at = a.indexOf("--match-head-commit"); if (at < 0 || !a.includes("--merge") || a[at+1] !== (pr.headMovedTo || pr.oid)) { console.error("Head branch was modified"); process.exit(1); }
  if (pr.state === "BLOCKED") { console.error("Pull request "+n+" is not mergeable: required checks are failing"); process.exit(1); }
  if (pr.state !== "OPEN") { console.error("not mergeable"); process.exit(1); }
  pr.state = "MERGED"; if (settings.autoDeleteBranches) for (const other of Object.values(prs)) if (other.base === pr.head) other.base = pr.base; save(); log(n); process.exit(0);
}
process.exit(2);
"#;
    std::fs::write(&gh, script).unwrap();
    std::fs::set_permissions(&gh, std::fs::Permissions::from_mode(0o755)).unwrap();
    (t, Fixture { gh, repo, workspace: WorkspaceInfo { id: String::new() } })
}

async fn app(t: &Temporary, f: &Fixture) -> (axum::Router, awui_http::app::AppState) {
    let (workspaces, warnings) = Workspaces::create(&[f.repo.clone()], t.path("home")).await;
    assert!(warnings.is_empty());
    let config = load_config(&Env::from_pairs(&[("HOST", "127.0.0.1"), ("HOME", t.path("home").to_str().unwrap()), ("AWUI_CONFIG_DIR", ""), ("AWUI_STATE_DIR", t.path("state").to_str().unwrap()), ("WORKSPACE_ROOTS", f.repo.to_str().unwrap())]), None).unwrap();
    let runner = || awui_core::github::Runner::new(f.gh.clone(), PathBuf::from("git"));
    let chats = Arc::new(Chats::new());
    chats.set_self();
    let adapter: Arc<dyn Adapter> = Arc::new(FakeAdapter::new(None, None));
    let status = adapter.status();
    let state_dir = config.state_dir.clone();
    build_app(AppOptions {
        config: config.clone(), web: WebAssets::default(), secret: vec![7; 32], password: None, user_config: None, env: Env::default(), version: "test".into(),
        terminals: Arc::new(Terminals::new()), workspaces: Arc::new(workspaces), chats, harnesses: vec![status], adapters: vec![adapter], github: runner(),
orchestration: None,
        trees: Arc::new(awui_core::worktrees::ManagedWorktrees::new(runner())), stacks: Arc::new(awui_core::stacks::PrStacks::open(runner(), &state_dir.join("pr-stacks.json"))), log: Arc::new(|_| {}),
        normalizer_transport: Arc::new(awui_http::normalizer::UreqTransport),
    }, InviteStore::open(Some(invites_file_of(&state_dir))), Board::open(None), SavedPrompts::open(None))
}

struct Server { base: String, handle: tokio::task::JoinHandle<()> }
impl Drop for Server { fn drop(&mut self) { self.handle.abort(); } }
async fn serve(router: axum::Router) -> Server {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let handle = tokio::spawn(async move { let _ = axum::serve(listener, router.into_make_service_with_connect_info::<std::net::SocketAddr>()).await; });
    for _ in 0..100 { if request(&base, "GET", "/api/health", None).0.starts_with("HTTP/1.1 200") { return Server { base, handle }; } tokio::time::sleep(Duration::from_millis(10)).await; }
    panic!("server did not start");
}

fn request(base: &str, method: &str, route: &str, body: Option<Value>) -> (String, Value) {
    let mut tcp = TcpStream::connect(base.trim_start_matches("http://")).unwrap();
    tcp.set_read_timeout(Some(Duration::from_secs(15))).unwrap();
    let payload = body.map_or(String::new(), |b| b.to_string());
    write!(tcp, "{method} {route} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{payload}", payload.len()).unwrap();
    let mut text = String::new(); tcp.read_to_string(&mut text).unwrap();
    let status = text.lines().next().unwrap_or("").to_string();
    let body = text.split("\r\n\r\n").last().unwrap_or("");
    (status, serde_json::from_str(body).unwrap_or(json!({"transport":text})))
}
async fn http(base: &str, method: &str, route: String, body: Option<Value>) -> (String, Value) {
    let base = base.to_string(); let method = method.to_string(); tokio::task::spawn_blocking(move || request(&base, &method, &route, body)).await.unwrap()
}
async fn stacks(base: &str, ws: &WorkspaceInfo) -> Vec<Value> {
    http(base, "GET", format!("/api/workspaces/{}/pr-stack", ws.id), None).await.1["stacks"].as_array().unwrap().clone()
}
fn update_prs(repo: &Path, f: impl FnOnce(&mut serde_json::Map<String, Value>)) {
    let path = repo.join("gh-prs.json");
    let mut document: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    f(document.as_object_mut().unwrap());
    std::fs::write(path, document.to_string()).unwrap();
}
fn log(repo: &Path) -> Vec<Value> { serde_json::from_str(&std::fs::read_to_string(repo.join("gh-log.json")).unwrap()).unwrap() }

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn persisted_layers_merge_bottom_up_and_respect_bases_heads_and_refusals() {
    let (t, mut f) = fixture(true);
    let (app, state) = app(&t, &f).await;
    f.workspace.id = state.workspaces().open(f.repo.to_str().unwrap()).await.unwrap().id;
    let server = serve(app).await;
    for (branch, first) in [("layer-1", true), ("layer-2", false), ("layer-3", false)] {
        git(&f.repo, &["checkout", "-q", branch]);
        let (status, body) = http(&server.base, "POST", format!("/api/workspaces/{}/pr-stack", f.workspace.id), Some(if first { json!({"base":"main","title":"Layer"}) } else {
            let above = stacks(&server.base, &f.workspace).await[0]["layers"][0]["pr"].as_u64().unwrap(); json!({"above":above,"title":"Layer"})
        })).await;
        assert!(status.starts_with("HTTP/1.1 201"), "{body}");
    }
    let before = stacks(&server.base, &f.workspace).await;
    assert_eq!(before[0]["layers"].as_array().unwrap().len(), 3);
    assert!(t.path("state/pr-stacks.json").exists());
    let first = before[0]["layers"][2]["pr"].as_u64().unwrap();
    let middle = before[0]["layers"][1]["pr"].as_u64().unwrap();
    let top = before[0]["layers"][0]["pr"].as_u64().unwrap();
    update_prs(&f.repo, |prs| prs[&top.to_string()]["state"] = json!("BLOCKED"));
    let result = http(&server.base, "POST", format!("/api/workspaces/{}/pr-stack/{}/merge", f.workspace.id, before[0]["id"].as_str().unwrap()), Some(json!({}))).await.1;
    assert_eq!(result["mergedThrough"], middle);
    assert_eq!(result["refusal"]["pr"], top);
    assert_eq!(result["stack"]["layers"][0]["state"], "BLOCKED");
    assert_eq!(log(&f.repo).iter().filter(|v| v.is_number()).cloned().collect::<Vec<_>>(), [json!(first),json!(middle)]);
    assert!(log(&f.repo).iter().filter_map(Value::as_array).filter(|args| args[1] == "merge").all(|args| args.contains(&json!("--match-head-commit"))));
    assert!(std::fs::read_to_string(t.path("state/pr-stacks.json")).unwrap().contains("MERGED"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_linked_checkout_keeps_dirty_work_then_archives_after_a_stack_merge() {
    let (t, mut f) = fixture(true);
    let (router, state) = app(&t, &f).await;
    f.workspace.id = state.workspaces().open(f.repo.to_str().unwrap()).await.unwrap().id;
    let server = serve(router).await;
    let tree = http(&server.base, "POST", format!("/api/workspaces/{}/worktrees/checkout-pr", f.workspace.id), Some(json!({"pr":42,"name":"linked"}))).await.1;
    drop(server);
    // The persisted layer references the PR its checkout actually tracks.
    let number = 42;
    let branch = "layer-1";
    // Write the optional association exactly where the TypeScript-backed UI persists it.
    let path = t.path("state/pr-stacks.json");
    std::fs::write(&path, serde_json::to_vec(&json!([{"id":"tracked","workspaceId":f.workspace.id,"workspaceName":"repo","createdAt":1,"base":"main","layers":[{"pr":number,"url":format!("https://github.com/example/repo/pull/{number}"),"state":"OPEN","baseBranch":"main","headBranch":branch,"worktreeId":tree["id"],"checks":[]}]}])).unwrap()).unwrap();
    let (router, state) = app(&t, &f).await;
    f.workspace.id = state.workspaces().open(f.repo.to_str().unwrap()).await.unwrap().id;
    let server = serve(router).await;
    std::fs::write(Path::new(tree["path"].as_str().unwrap()).join("a.txt"), "keep me\n").unwrap();
    let first = http(&server.base, "POST", format!("/api/workspaces/{}/pr-stack/tracked/merge", f.workspace.id), Some(json!({"archive":true}))).await.1;
    assert_eq!(first["mergedThrough"],number);
    assert_eq!(first["archiveRefusals"][0]["message"], "Commit or resolve this worktree's changes before pruning");
    assert!(Path::new(tree["path"].as_str().unwrap()).exists());
    git(Path::new(tree["path"].as_str().unwrap()), &["restore", "a.txt"]);
    let second = http(&server.base, "POST", format!("/api/workspaces/{}/pr-stack/tracked/merge", f.workspace.id), Some(json!({"archive":true}))).await.1;
    assert_eq!(second["mergedThrough"],number);
    assert!(second["archiveRefusals"].as_array().unwrap().is_empty());
    assert!(!Path::new(tree["path"].as_str().unwrap()).exists());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_unretargeted_or_closed_layer_never_merges_its_work_into_the_next_branch() {
    let (t, mut f) = fixture(false);
    let (app, state) = app(&t, &f).await;
    f.workspace.id = state.workspaces().open(f.repo.to_str().unwrap()).await.unwrap().id;
    let server = serve(app).await;
    git(&f.repo, &["checkout", "-q", "layer-1"]);
    let made = http(&server.base, "POST", format!("/api/workspaces/{}/pr-stack", f.workspace.id), Some(json!({"base":"main","title":"One"}))).await.1;
    git(&f.repo, &["checkout", "-q", "layer-2"]);
    http(&server.base, "POST", format!("/api/workspaces/{}/pr-stack", f.workspace.id), Some(json!({"above":made["layer"]["pr"],"title":"Two"}))).await;
    let before = stacks(&server.base, &f.workspace).await;
    let result = http(&server.base, "POST", format!("/api/workspaces/{}/pr-stack/{}/merge", f.workspace.id, before[0]["id"].as_str().unwrap()), Some(json!({}))).await.1;
    assert!(result["refusal"]["message"].as_str().unwrap().contains("targets `layer-1`"));
    assert!(result["refusal"]["message"].as_str().unwrap().contains("--base main"));
    assert_eq!(result["stack"]["layers"][0]["state"], "OPEN");
    update_prs(&f.repo, |prs| { prs.get_mut(&before[0]["layers"][0]["pr"].as_u64().unwrap().to_string()).unwrap()["state"] = json!("CLOSED"); });
    let result = http(&server.base, "POST", format!("/api/workspaces/{}/pr-stack/{}/merge", f.workspace.id, before[0]["id"].as_str().unwrap()), Some(json!({}))).await.1;
    assert!(result["refusal"]["message"].as_str().unwrap().contains("CLOSED"));
    assert_eq!(log(&f.repo).iter().filter(|v| v.is_number()).count(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_head_move_between_read_and_merge_is_not_recorded_as_merged() {
    let (t, mut f) = fixture(true);
    let (app, state) = app(&t, &f).await;
    f.workspace.id = state.workspaces().open(f.repo.to_str().unwrap()).await.unwrap().id;
    let server = serve(app).await;
    let moving = http(&server.base, "POST", format!("/api/workspaces/{}/pr-stack", f.workspace.id), Some(json!({"base":"main","title":"Three"}))).await.1;
    let number = moving["layer"]["pr"].as_u64().unwrap();
    update_prs(&f.repo, |prs| { prs.get_mut(&number.to_string()).unwrap()["headMovedTo"] = json!("f".repeat(40)); });
    let before = stacks(&server.base, &f.workspace).await;
    let moved = http(&server.base, "POST", format!("/api/workspaces/{}/pr-stack/{}/merge", f.workspace.id, before[0]["id"].as_str().unwrap()), Some(json!({}))).await.1;
    assert_eq!(moved["mergedThrough"], Value::Null);
    assert!(moved["refusal"]["message"].as_str().unwrap().contains("Head branch was modified"));
    assert_ne!(stacks(&server.base, &f.workspace).await[0]["layers"][0]["state"], "MERGED");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn checkout_pr_fetches_the_pr_ref_and_archive_gates_merged_clean_identity() {
    let (t, mut f) = fixture(true);
    let (app, state) = app(&t, &f).await;
    f.workspace.id = state.workspaces().open(f.repo.to_str().unwrap()).await.unwrap().id;
    let server = serve(app).await;
    let (status, tree) = http(&server.base, "POST", format!("/api/workspaces/{}/worktrees/checkout-pr", f.workspace.id), Some(json!({"pr":42,"name":"audit-42"}))).await;
    assert!(status.starts_with("HTTP/1.1 201"), "{tree}");
    assert_eq!(tree["pr"],42);
    // A fork's `main` is not this repo's `main`: the PR ref is the exact named commit.
    git(&t.path("remote"), &["update-ref", "refs/pull/55/head", &git(&t.path("remote"), &["rev-parse", "layer-3"])]);
    update_prs(&f.repo, |prs| { prs.insert("55".into(), json!({"state":"OPEN","base":"main","head":"main","oid":git(&t.path("remote"),&["rev-parse","refs/pull/55/head"])})); });
    let fork = http(&server.base, "POST", format!("/api/workspaces/{}/worktrees/checkout-pr", f.workspace.id), Some(json!({"pr":55,"name":"fork-main"}))).await.1;
    assert_eq!(fork["base"], json!(git(&t.path("remote"), &["rev-parse", "layer-3"])));
    assert_eq!(std::fs::read_to_string(Path::new(fork["path"].as_str().unwrap()).join("a.txt")).unwrap(), "three");
    assert_eq!(tree["base"], json!(git(&t.path("remote"), &["rev-parse","refs/pull/42/head"])));
    assert_eq!(tree["workspace"]["name"], json!(Path::new(tree["path"].as_str().unwrap()).file_name().unwrap().to_string_lossy()));
    assert_eq!(http(&server.base, "GET", format!("/api/workspaces/{}/worktrees", f.workspace.id), None).await.1["worktrees"][0]["pr"],42);
    let duplicate = http(&server.base, "POST", format!("/api/workspaces/{}/worktrees/checkout-pr", f.workspace.id), Some(json!({"pr":42,"name":"other"}))).await.1;
    assert_eq!(duplicate["code"],"pr_taken");
    let missing = http(&server.base, "POST", format!("/api/workspaces/{}/worktrees/checkout-pr", f.workspace.id), Some(json!({"pr":999,"name":"none"}))).await.1;
    assert_eq!(missing["code"],"bad_pr");
    let archive = format!("/api/workspaces/{}/worktrees/{}/archive?pr=42",f.workspace.id,tree["id"].as_str().unwrap());
    assert_eq!(http(&server.base,"POST",archive.clone(),Some(json!({}))).await.1["code"],"not_merged");
    std::fs::write(Path::new(tree["path"].as_str().unwrap()).join("a.txt"),"dirty\n").unwrap();
    update_prs(&f.repo, |prs| prs["42"]["state"] = json!("MERGED"));
    assert_eq!(http(&server.base,"POST",archive.clone(),Some(json!({}))).await.1["code"],"dirty_tree");
    assert!(Path::new(tree["path"].as_str().unwrap()).exists());
    edit(Path::new(tree["path"].as_str().unwrap()),"done");
    assert_eq!(http(&server.base,"POST",archive,Some(json!({}))).await.1["ok"],true);
    assert!(!Path::new(tree["path"].as_str().unwrap()).exists());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_ref_move_between_detail_and_fetch_creates_nothing() {
    let (t, mut f) = fixture(true);
    let remote = t.path("remote");
    git(&remote,&["update-ref","refs/pull/56/head",&git(&remote,&["rev-parse","layer-2"])]);
    update_prs(&f.repo, |prs| { prs.insert("56".to_string(), json!({"state":"OPEN","base":"main","head":"layer-2","oid":"ffffffffffffffffffffffffffffffffffffffff"})); });
    let (app, state) = app(&t, &f).await;
    f.workspace.id = state.workspaces().open(f.repo.to_str().unwrap()).await.unwrap().id;
    let server = serve(app).await;
    let result = http(&server.base,"POST",format!("/api/workspaces/{}/worktrees/checkout-pr",f.workspace.id),Some(json!({"pr":56,"name":"moved"}))).await.1;
    assert_eq!(result["code"],"pr_head_moved");
    assert!(http(&server.base,"GET",format!("/api/workspaces/{}/worktrees",f.workspace.id),None).await.1["worktrees"].as_array().unwrap().is_empty());
}
