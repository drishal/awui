#![cfg(unix)]
//! The Usage route reads a native Codex rollout as well as its open chats, without altering it.
use std::path::PathBuf;
use std::sync::Arc;

use awui_core::config::{Env, load_config};
use awui_core::saved_prompts::SavedPrompts;
use awui_core::user_config::read_user_config;
use awui_core::workspaces::Workspaces;
use awui_harness::chats::Chats;
use awui_harness::fake::FakeAdapter;
use awui_harness::types::Adapter;
use awui_http::app::{AppOptions, build_app};
use awui_http::assets::WebAssets;
use awui_http::boards::Board;
use awui_http::invites::{InviteStore, invites_file_of};
use awui_http::security::PasswordAuth;
use awui_http::terminal::Terminals;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use tower::ServiceExt;

struct Temporary(PathBuf);
impl Drop for Temporary { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); } }

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn closed_native_codex_sessions_feed_usage_without_being_rewritten() {
    let root = std::env::temp_dir().join(format!("awui-http-codex-usage-{}", rand::random::<u64>()));
    let project = root.join("project");
    let sessions = root.join("home/.codex/sessions/2026/12/07");
    for folder in [&root.join("home"), &root.join("state"), &project, &sessions] { std::fs::create_dir_all(folder).unwrap(); }
    let _temporary = Temporary(root.clone());
    let id = "83291cdf-3a25-4698-9294-36af70f8cd2f";
    let rollout = sessions.join(format!("rollout-2026-12-07T10-00-00-{id}.jsonl"));
    // The synthetic December-7 recording is in the route's 90-day interval for this run.
    let source = format!(concat!(
        "{{\"timestamp\":\"{}\",\"type\":\"session_meta\",\"payload\":{{\"id\":\"{}\",\"cwd\":{},\"cli_version\":\"0.167.0\"}}}}\n",
        "{{\"timestamp\":\"{}\",\"type\":\"turn_context\",\"payload\":{{\"model\":\"fake-1\"}}}}\n",
        "{{\"timestamp\":\"{}\",\"type\":\"event_msg\",\"payload\":{{\"type\":\"user_message\",\"message\":\"read me\"}}}}\n",
        "{{\"timestamp\":\"{}\",\"type\":\"response_item\",\"payload\":{{\"type\":\"message\",\"role\":\"assistant\",\"content\":[{{\"type\":\"output_text\",\"text\":\"native answer\"}}]}}}}\n",
        "{{\"timestamp\":\"{}\",\"type\":\"event_msg\",\"payload\":{{\"type\":\"token_count\",\"info\":{{\"last_token_usage\":{{\"input_tokens\":1000,\"cached_input_tokens\":600,\"cache_write_input_tokens\":0,\"output_tokens\":200}}}}}}}}\n",
        "{{\"type\":\"torn\""),
        "2026-12-07T10:00:00.000Z", id, serde_json::to_string(&project.to_string_lossy()).unwrap(),
        "2026-12-07T10:00:01.000Z", "2026-12-07T10:00:02.000Z", "2026-12-07T10:00:03.000Z", "2026-12-07T10:00:04.000Z",
    );
    std::fs::write(&rollout, &source).unwrap();
    let before = source.clone();
    let (workspaces, warnings) = Workspaces::create(&[project.clone()], root.join("home")).await;
    assert!(warnings.is_empty());
    let env = Env::from_pairs(&[
        ("PORT", "4783"), ("HOST", "127.0.0.1"), ("HOME", root.join("home").to_str().unwrap()),
        ("AWUI_CONFIG_DIR", root.join("config").to_str().unwrap()), ("AWUI_STATE_DIR", root.join("state").to_str().unwrap()),
        ("WORKSPACE_ROOTS", project.to_str().unwrap()),
    ]);
    // Construct only the stand-in's metadata; token history remains in Codex's untouched rollout.
    let thread_dir = root.join("home/.codex/threads");
    std::fs::create_dir_all(&thread_dir).unwrap();
    std::fs::write(thread_dir.join(format!("{id}.json")), serde_json::json!({
        "id": id, "name": "Native history", "cwd": project, "path": rollout,
        "createdAt": awui_http::security::now_millis() / 1000 - 3600, "updatedAt": awui_http::security::now_millis() / 1000 - 60, "turns": [],
    }).to_string()).unwrap();
    // Run the real adapter against the stand-in's isolated account, never the developer's CLI.
    let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/fake-codex.mjs");
    // Discovery runs this synthetic CLI's `--version`. RPC invocations must instead
    // run `node fake-codex.mjs app-server`: a direct `fake-codex.mjs app-server`
    // also works, but `node` alone is not a Codex CLI so limits skip discovery.
    let fake_cli = root.join("fake-codex");
    std::fs::write(&fake_cli, format!("#!/bin/sh\nexec node '{}' \"$@\"\n", fixture.display())).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(&fake_cli, std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    let launch = awui_core::user_config::LaunchSetting { command: Some(fake_cli.to_string_lossy().into_owned()), args: Vec::new(), env: awui_core::user_config::EnvMap(vec![("CODEX_HOME".to_string(), root.join("home/.codex").to_string_lossy().to_string()), ("FAKE_CODEX_HOME".to_string(), root.join("home/.codex").to_string_lossy().to_string()), ("FAKE_CODEX_STATE".to_string(), root.join("codex-recorder.json").to_string_lossy().to_string())]) };
    let adapter = awui_harness::codex::CodexAdapter::with_launch(Some(&launch));
    let status = adapter.status();

    let settings = read_user_config(Some(&root.join("config"))).unwrap();
    let config = load_config(&env, settings.as_ref().map(|read| &read.config)).unwrap();
    let chats = Arc::new(Chats::new()); chats.set_self();
    let runner = || awui_core::github::Runner::new(PathBuf::from("gh"), PathBuf::from("git"));
    let state_dir = config.state_dir.clone();
    let harness_status = status;
    let adapters: Vec<Arc<dyn Adapter>> = vec![Arc::new(adapter), Arc::new(FakeAdapter::new(None, None))];
    let (app, state) = build_app(AppOptions {
        config: config.clone(), web: WebAssets::default(), secret: vec![7; 32],
        password: Some(Arc::new(PasswordAuth::from_password_with_salt("test", "test", [1; 16]))),
        user_config: settings, env, version: "test".into(), terminals: Arc::new(Terminals::new()), workspaces: Arc::new(workspaces), chats,
        harnesses: vec![harness_status], adapters, github: runner(), trees: Arc::new(awui_core::worktrees::ManagedWorktrees::new(runner())),
        stacks: Arc::new(awui_core::stacks::PrStacks::open(runner(), &state_dir.join("pr-stacks.json"))), log: Arc::new(|_| {}), orchestration: None,
        normalizer_transport: Arc::new(awui_http::normalizer::UreqTransport),
    }, InviteStore::open(Some(invites_file_of(&state_dir))), Board::open(None), SavedPrompts::open(None));
    let cookie = state.security().issue_cookie("127.0.0.1:4783", false, None, awui_http::security::now_millis()).split(';').next().unwrap().to_string();
    let request = Request::builder().method("GET").uri("/api/usage?days=90").header("host", "127.0.0.1:4783").header("cookie", cookie)
        .extension(axum::extract::ConnectInfo::<std::net::SocketAddr>("127.0.0.1:4567".parse().unwrap())).body(Body::empty()).unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let report: serde_json::Value = serde_json::from_slice(&response.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(report["totals"]["calls"], 1, "report={report}");
    let session = report["top"].as_array().unwrap().iter().map(|row| &row["session"]).find(|session| session["id"] == format!("codex:{id}")).expect("the native rollout's session");
    assert_eq!(session["harnessId"], "codex");
    assert_eq!(std::fs::read_to_string(&rollout).unwrap(), before, "a usage read leaves a native session byte-identical");

    let request = Request::builder().method("GET").uri("/api/limits").header("host", "127.0.0.1:4783").header("cookie", state.security().issue_cookie("127.0.0.1:4783", false, None, awui_http::security::now_millis()).split(';').next().unwrap().to_string())
        .extension(axum::extract::ConnectInfo::<std::net::SocketAddr>("127.0.0.1:4567".parse().unwrap())).body(Body::empty()).unwrap();
    let response = app.oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let limits: serde_json::Value = serde_json::from_slice(&response.into_body().collect().await.unwrap().to_bytes()).unwrap();
    let account = limits["accounts"].as_array().unwrap().iter().find(|account| account["id"] == "codex").expect("the native account window");
    assert_eq!(account["provider"], "OpenAI");
    assert_eq!(account["plan"], "plus");
    assert_eq!(account["windows"][0]["label"], "5 hours");
    assert_eq!(account["windows"][0]["used"], 0.12);
    assert!(account["windows"][0]["resetsAt"].as_i64().unwrap() > awui_http::security::now_millis());
    assert_eq!(std::fs::read_to_string(&rollout).unwrap(), before, "a limits read leaves a native session byte-identical");

    // A list that comes back different behind the sidebar's rows is announced, so an open sidebar reads it again.
    let (_, mut overview, _) = state.chats().subscribe_overview(None);
    let added = "0b5b8c4e-5b1d-4c59-9d5a-6f4f5b0f7c11";
    std::fs::write(thread_dir.join(format!("{added}.json")), serde_json::json!({
        "id": added, "name": "Made in the CLI", "cwd": project, "createdAt": 1_800_000_000, "updatedAt": 1_800_000_000, "turns": [],
    }).to_string()).unwrap();
    let codex = state.adapter_for("codex").unwrap();
    let rows = tokio::task::spawn_blocking(move || codex.recent_sessions(&[project], 10)).await.unwrap();
    assert!(rows.iter().any(|row| row.native_id == added), "rows={rows:?}");
    let frame = tokio::time::timeout(std::time::Duration::from_secs(5), overview.recv()).await.expect("the change was announced").unwrap();
    assert_eq!(frame.kind(), "snapshot");
}
