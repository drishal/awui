#![cfg(unix)]
//! The GitHub panel against the real router and an isolated HTTP server. The
//! fixture never reads a developer gh configuration or touches a real remote.

use awui_core::config::{Env, ServerConfig, load_config};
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
use axum::Router;
use serde_json::{Value, json};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::net::TcpListener as AsyncListener;
use tokio::task::JoinHandle;

struct Temporary {
    root: PathBuf,
}

impl Temporary {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("awui-github-http-{}-{}", std::process::id(), rand::random::<u64>()));
        for folder in ["repo", "remote.git", "bin", "home", "config/awui", "state"] {
            std::fs::create_dir_all(root.join(folder)).unwrap();
        }
        std::fs::set_permissions(root.join("state"), std::fs::Permissions::from_mode(0o700)).unwrap();
        Self { root }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.root.join(name)
    }
}

impl Drop for Temporary {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

struct Server {
    handle: JoinHandle<std::io::Result<()>>,
    base: String,
}

impl Drop for Server {
    fn drop(&mut self) {
        self.handle.abort();
    }
}

impl Server {
    async fn start(router: Router) -> Self {
        let listener = AsyncListener::bind(("127.0.0.1", 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let handle = tokio::spawn(async move {
            // The real peer extension makes the gate consider this loopback HTTP request local.
            axum::serve(listener, router.into_make_service_with_connect_info::<std::net::SocketAddr>()).await
        });
        let base = format!("http://127.0.0.1:{port}");
        let started = Instant::now();
        while starting_ping(&base).is_none() {
            assert!(started.elapsed() < Duration::from_secs(10), "the isolated server did not start");
            assert!(!handle.is_finished(), "the isolated server exited early");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        Self { handle, base }
    }
}

fn starting_ping(base: &str) -> Option<String> {
    if request(base, "GET", "/api/health", None).0.starts_with("HTTP/1.1 200") {
        Some(String::new())
    } else {
        None
    }
}

fn git(cwd: &Path, args: &[&str]) -> String {
    let output = Command::new("git").current_dir(cwd).args(args).env("GIT_TERMINAL_PROMPT", "0").output().unwrap();
    assert!(output.status.success(), "git {}: {}", args.join(" "), String::from_utf8_lossy(&output.stderr));
    String::from_utf8_lossy(&output.stdout).trim().to_string()
}

fn script_path(path: &Path, text: &str) {
    std::fs::write(path, text).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

fn options(config: ServerConfig, workspaces: Workspaces, gh: PathBuf, git: PathBuf) -> AppOptions {
    let chats = Arc::new(Chats::new());
    chats.set_self();
    let adapter: Arc<dyn Adapter> = Arc::new(FakeAdapter::new(None, None));
    let status = adapter.status();
    AppOptions {
        config: config.clone(),
        web: WebAssets::default(),
        secret: vec![7; 32],
        password: None,
        user_config: None,
        env: Env::default(),
        version: "test".into(),
        terminals: Arc::new(Terminals::new()),
        workspaces: Arc::new(workspaces),
        chats,
        harnesses: vec![status],
        adapters: vec![adapter],
        orchestration: None, github: awui_core::github::Runner::new(gh.clone(), git.clone()),
        trees: Arc::new(awui_core::worktrees::ManagedWorktrees::new(awui_core::github::Runner::new(gh.clone(), git.clone()))),
        stacks: Arc::new(awui_core::stacks::PrStacks::open(awui_core::github::Runner::new(gh, git), &config.state_dir.join("pr-stacks.json"))),
        log: Arc::new(|_| {}),
        normalizer_transport: Arc::new(awui_http::normalizer::UreqTransport),
    }
}

async fn with_program(temporary: &Temporary, program: &str) -> (Router, awui_http::app::AppState) {
    let (workspaces, warnings) = Workspaces::create(&[temporary.path("repo")], temporary.path("home")).await;
    assert!(warnings.is_empty(), "{warnings:?}");
    let config = load_config(
        &Env::from_pairs(&[
            ("HOST", "127.0.0.1"),
            ("PORT", "4999"),
            ("HOME", temporary.path("home").to_str().unwrap()),
            ("AWUI_CONFIG_DIR", ""),
            ("AWUI_STATE_DIR", temporary.path("state").to_str().unwrap()),
            ("WORKSPACE_ROOTS", temporary.path("repo").to_str().unwrap()),
        ]),
        None,
    )
    .unwrap();
    let state_dir = config.state_dir.clone();
    build_app(
        options(config, workspaces, temporary.path(&format!("bin/{program}")), PathBuf::from("git")),
        InviteStore::open(Some(invites_file_of(&state_dir))),
        Board::open(None),
        SavedPrompts::open(None),
    )
}

fn request(base: &str, method: &str, path: &str, body: Option<Value>) -> (String, Value) {
    let body = body.map(|body| body.to_string());
    let address = base.trim_start_matches("http://");
    let mut stream = TcpStream::connect(address).unwrap();
    stream.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    let payload = body.as_deref().unwrap_or("");
    write!(
        stream,
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{payload}",
        payload.len()
    )
    .unwrap();
    let mut text = String::new();
    stream.read_to_string(&mut text).unwrap();
    let status = text.split("\r\n").next().unwrap_or("").to_string();
    let response = split_body(&text);
    let response = if response.contains("\r\n\r\n") { split_body(&response).to_string() } else { response.to_string() };
    let document = serde_json::from_str(&response)
        .unwrap_or_else(|error| json!({ "transport": text, "parseError": error.to_string() }));
    (status, document)
}

fn split_body(text: &str) -> &str {
    text.split_once("\r\n\r\n").map(|(_, body)| body).unwrap_or("")
}

fn repository(temporary: &Temporary) {
    let repo = temporary.path("repo");
    let remote = temporary.path("remote.git");
    git(&remote, &["init", "--bare", "-q"]);
    git(&repo, &["init", "-q", "-b", "main"]);
    git(&repo, &["config", "user.name", "Test"]);
    git(&repo, &["config", "user.email", "test@example.invalid"]);
    std::fs::write(repo.join("a.txt"), "hello\n").unwrap();
    git(&repo, &["add", "a.txt"]);
    git(&repo, &["commit", "-qm", "base"]);
    git(&repo, &["checkout", "-qb", "feature-audit"]);
    std::fs::write(repo.join("b.txt"), "changed\n").unwrap();
    git(&repo, &["add", "b.txt"]);
    git(&repo, &["commit", "-qm", "change"]);
    git(&repo, &["remote", "add", "origin", remote.to_str().unwrap()]);
}

fn fixture_gh(temporary: &Temporary) {
    let args = temporary.path("gh-args");
    let environment = temporary.path("gh-environment");
    let script = r#"#!/bin/sh
set -eu
printf '%s\n' "$@" > "GH_ARGUMENTS"
printf 'GH_PROMPT_DISABLED=%s GIT_DIR=%s GIT_TERMINAL_PROMPT=%s\n' "$GH_PROMPT_DISABLED" "${GIT_DIR-}" "$GIT_TERMINAL_PROMPT" > "GH_ENVIRONMENT"
case "$1 $2" in
  'auth status') exit 0 ;;
  'pr create') printf 'notice\nhttps://github.com/example/repo/pull/42\n' ;;
  'pr view') printf '%s\n' '{"url":"https://github.com/example/repo/pull/42","title":"Audit","state":"OPEN","isDraft":true}' ;;
  'pr checks') printf '%s\n' '[{"name":"tests","bucket":"pass","link":"https://github.com/example/repo/actions/42"},{"name":"lint","state":"FAILURE","link":"http://invalid"}]' ;;
  *) printf 'unknown gh fixture call\n' >&2; exit 2 ;;
esac
"#;
    // This is a script, not a format string: JSON braces and shell expressions stay literal.
    let script = script.replace("GH_ARGUMENTS", args.to_str().unwrap()).replace("GH_ENVIRONMENT", environment.to_str().unwrap());
    script_path(&temporary.path("bin/gh"), &script);
    script_path(&temporary.path("bin/gh-foreign"), "#!/bin/sh\nprintf 'none of the git remotes configured for this repository point to a known GitHub host.\\n' >&2\nexit 1\n");
}

/// Exercise the panel's read and PR calls through an actual TCP request and the real router.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn http_push_create_read_and_the_typed_remote_refusal() {
    let temporary = Temporary::new();
    repository(&temporary);
    fixture_gh(&temporary);
    let (app, state) = with_program(&temporary, "gh").await;
    let workspace = state.workspaces().open(temporary.path("repo").to_str().unwrap()).await.unwrap();
    let route = format!("/api/workspaces/{}/github", workspace.id);
    let server = Server::start(app).await;
    let base = server.base.clone();

    let status = tokio::task::spawn_blocking(move || request(&base, "GET", &route, None)).await.unwrap();
    assert!(status.0.starts_with("HTTP/1.1 200"), "{status:?}");
    assert_eq!(status.1["available"], true);
    assert_eq!(status.1["branch"], "feature-audit");
    assert_eq!(status.1["upstream"], Value::Null);
    assert_eq!(status.1["ahead"], 0);
    assert_eq!(status.1["remoteUrl"], temporary.path("remote.git").to_string_lossy().to_string());

    let base = server.base.clone();
    let create_route = format!("/api/workspaces/{}/github/pr", workspace.id);
    let created = tokio::task::spawn_blocking(move || {
        request(&base, "POST", &create_route, Some(json!({ "base": " main ", "title": " Audit flow ", "body": "Verified locally" })))
    })
    .await
    .unwrap();
    assert!(created.0.starts_with("HTTP/1.1 201"), "{created:?}");
    assert_eq!(created.1, json!({ "url": "https://github.com/example/repo/pull/42", "title": "Audit flow", "base": "main" }));
    let arguments = std::fs::read_to_string(temporary.path("gh-args")).unwrap();
    assert_eq!(arguments, "pr\ncreate\n--base\nmain\n--title\nAudit flow\n--body\nVerified locally\n--head\nfeature-audit\n");
    let environment = std::fs::read_to_string(temporary.path("gh-environment")).unwrap();
    assert_eq!(environment, "GH_PROMPT_DISABLED=1 GIT_DIR= GIT_TERMINAL_PROMPT=0\n");

    for (suffix, expected) in [
        ("checks", json!({ "checks": [
            { "name": "tests", "state": "pass", "link": "https://github.com/example/repo/actions/42" },
            { "name": "lint", "state": "FAILURE", "link": null },
        ] })),
        ("pr", json!({ "pr": { "url": "https://github.com/example/repo/pull/42", "title": "Audit", "state": "OPEN", "isDraft": true } })),
    ] {
        let base = server.base.clone();
        let route = format!("/api/workspaces/{}/github/{suffix}", workspace.id);
        let answer = tokio::task::spawn_blocking(move || request(&base, "GET", &route, None)).await.unwrap();
        assert!(answer.0.starts_with("HTTP/1.1 200"), "{answer:?}");
        assert_eq!(answer.1, expected);
    }

    let base = server.base.clone();
    let route = format!("/api/workspaces/{}/github/push", workspace.id);
    let pushed = tokio::task::spawn_blocking(move || request(&base, "POST", &route, Some(json!({})))).await.unwrap();
    assert!(pushed.0.starts_with("HTTP/1.1 200"), "{pushed:?}");
    assert_eq!(pushed.1["ahead"], 0);
    assert_eq!(pushed.1["upstream"], "origin/feature-audit");
    assert_eq!(pushed.1["remote"], "origin/feature-audit");
    assert_eq!(git(&temporary.path("remote.git"), &["rev-parse", "feature-audit"]), git(&temporary.path("repo"), &["rev-parse", "feature-audit"]));

    // The second explicit program path avoids changing any process-wide environment.
    let (app, _) = with_program(&temporary, "gh-foreign").await;
    let server = Server::start(app).await;
    let path = temporary.path("repo");
    let base = server.base.clone();
    let open = tokio::task::spawn_blocking(move || request(&base, "POST", "/api/workspaces/open", Some(json!({ "path": path.to_string_lossy() })))).await.unwrap();
    assert!(open.0.starts_with("HTTP/1.1 200"), "{open:?}");
    let workspace_id = open.1["id"].as_str().unwrap().to_string();
    let base = server.base.clone();
    let route = format!("/api/workspaces/{}/github/checks", workspace_id);
    let foreign = tokio::task::spawn_blocking(move || request(&base, "GET", &route, None)).await.unwrap();
    assert!(foreign.0.starts_with("HTTP/1.1 409"), "{foreign:?}");
    assert_eq!(foreign.1["code"], "no_github_remote");
    assert_eq!(foreign.1["error"], "This project has no GitHub remote, so there is no pull request or check to show");

    // A missing gh is a status reason, not a fabricated unavailable shape or a 501.
    let (app, _) = with_program(&temporary, "gh-missing").await;
    let server = Server::start(app).await;
    let path = temporary.path("repo");
    let base = server.base.clone();
    let open = tokio::task::spawn_blocking(move || request(&base, "POST", "/api/workspaces/open", Some(json!({ "path": path.to_string_lossy() })))).await.unwrap();
    let workspace_id = open.1["id"].as_str().unwrap().to_string();
    let base = server.base.clone();
    let status_id = workspace_id.clone();
    let missing = tokio::task::spawn_blocking(move || request(&base.clone(), "GET", &format!("/api/workspaces/{}/github", status_id), None)).await.unwrap();
    assert!(missing.0.starts_with("HTTP/1.1 200"), "{missing:?}");
    assert_eq!(missing.1["available"], false);
    assert!(missing.1["reason"].as_str().unwrap().contains("ENOENT"), "{missing:?}");
    let base = server.base.clone();
    let unavailable = tokio::task::spawn_blocking(move || request(&base, "POST", &format!("/api/workspaces/{}/github/push", workspace_id), Some(json!({})))).await.unwrap();
    assert!(unavailable.0.starts_with("HTTP/1.1 409"), "{unavailable:?}");
    assert_eq!(unavailable.1["code"], "github_unavailable");
    assert!(unavailable.1["error"].as_str().unwrap().contains("ENOENT"), "{unavailable:?}");

    // Refuse a malformed PR body before invoking gh, even when gh is available.
    let (app, _) = with_program(&temporary, "gh").await;
    let server = Server::start(app).await;
    let path = temporary.path("repo");
    let base = server.base.clone();
    let open = tokio::task::spawn_blocking(move || request(&base, "POST", "/api/workspaces/open", Some(json!({ "path": path.to_string_lossy() })))).await.unwrap();
    let workspace_id = open.1["id"].as_str().unwrap().to_string();
    let base = server.base.clone();
    let invalid = tokio::task::spawn_blocking(move || request(&base, "POST", &format!("/api/workspaces/{workspace_id}/github/pr"), Some(json!({ "title": "no base" })))).await.unwrap();
    assert!(invalid.0.starts_with("HTTP/1.1 400"), "{invalid:?}");
    assert_eq!(invalid.1["code"], "invalid_request");
}
