//! The limits route shares native reads without making stale readers wait or exposing credentials.
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use awui_core::config::{Env, load_config};
use awui_core::workspaces::Workspaces;
use awui_harness::chats::Chats;
use awui_harness::fake::FakeAdapter;
use awui_harness::types::{Adapter, HarnessStatus};
use awui_http::app::{AppOptions, build_app};
use awui_http::boards::Board;
use awui_http::invites::InviteStore;
use awui_http::security::PasswordAuth;
use awui_http::terminal::Terminals;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;

struct Temporary(PathBuf);
impl Drop for Temporary { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); } }

#[derive(Default, Clone)]
struct ProbeGate(Arc<(Mutex<ProbeRecord>, Condvar)>);
#[derive(Default)]
struct ProbeRecord { calls: usize, block: Option<usize>, release: bool }
impl ProbeGate {
    fn hold(&self, call: usize) { let mut held = self.0.0.lock().unwrap(); held.block = Some(call); held.release = false; }
    fn release(&self) { let mut held = self.0.0.lock().unwrap(); held.release = true; held.block = None; self.0.1.notify_all(); }
    fn calls(&self) -> usize { self.0.0.lock().unwrap().calls }
    async fn reached(&self, call: usize) {
        let shared = self.0.clone();
        tokio::task::spawn_blocking(move || {
            let (held, wake) = &*shared;
            let mut held = held.lock().unwrap();
            let deadline = Instant::now() + Duration::from_secs(2);
            while held.calls < call {
                let remaining = deadline.saturating_duration_since(Instant::now());
                assert!(!remaining.is_zero(), "probe call {call} did not start");
                let (next, timeout) = wake.wait_timeout(held, remaining).unwrap(); held = next;
                assert!(!timeout.timed_out() || held.calls >= call, "probe call {call} did not start");
            }
        }).await.unwrap();
    }
}
struct BlockingProbe { base: FakeAdapter, gate: ProbeGate }
impl Adapter for BlockingProbe {
    fn id(&self) -> &str { self.base.id() }
    fn display_name(&self) -> &str { self.base.display_name() }
    fn capabilities(&self) -> awui_harness::types::Capabilities { self.base.capabilities() }
    fn status(&self) -> HarnessStatus { self.base.status() }
    fn usage_limits(&self) -> Option<Value> {
        let (held, wake) = &*self.gate.0;
        let mut held = held.lock().unwrap(); held.calls += 1; let call = held.calls; wake.notify_all();
        while held.block == Some(call) && !held.release { held = wake.wait_timeout(held, Duration::from_secs(1)).unwrap().0; }
        Some(json!({"id":"probe", "source":"Probe", "provider":"fixture", "at":call, "windows":[], "limited":false}))
    }
    fn open(&self, resume: Option<&str>, cwd: &Path, options: awui_harness::types::OpenChat) -> (Box<dyn awui_harness::types::LiveChat>, tokio::sync::mpsc::UnboundedReceiver<awui_harness::types::HarnessEvent>) { Adapter::open(&self.base, resume, cwd, options) }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn ordinary_reads_share_the_initial_poll_and_forced_reads_wait_again() {
    let root = std::env::temp_dir().join(format!("awui-subscription-limits-{}", rand::random::<u64>()));
    let _temporary = Temporary(root.clone());
    let project = root.join("project");
    std::fs::create_dir_all(project.clone()).unwrap();
    let env = Env::from_pairs(&[("HOST", "127.0.0.1"), ("HOME", root.to_str().unwrap()), ("AWUI_CONFIG_DIR", ""), ("AWUI_STATE_DIR", root.join("state").to_str().unwrap()), ("WORKSPACE_ROOTS", project.to_str().unwrap()), ("AWUI_HERDR", "0"), ("AWUI_FAKE_DELAY_MS", "0")]);
    let config = load_config(&env, None).unwrap();
    let (workspaces, _) = Workspaces::create(&[project], root.join("home")).await;
    let chats = Arc::new(Chats::new()); chats.set_self();
    let gate = ProbeGate::default();
    let adapter: Arc<dyn Adapter> = Arc::new(BlockingProbe { base: FakeAdapter::new(Some("probe"), Some("Probe")), gate: gate.clone() });
    let runner = || awui_core::github::Runner::new("gh", "git");
    let (app, state) = build_app(AppOptions {
        config: config.clone(), web: Default::default(), secret: vec![7; 32], password: Some(Arc::new(PasswordAuth::from_password_with_salt("test", "test", [1; 16]))), user_config: None, env, version: "test".into(), terminals: Arc::new(Terminals::new()), workspaces: Arc::new(workspaces), chats,
        harnesses: vec![adapter.status()], adapters: vec![adapter], github: runner(), trees: Arc::new(awui_core::worktrees::ManagedWorktrees::new(runner())), stacks: Arc::new(awui_core::stacks::PrStacks::open(runner(), &config.state_dir.join("pr-stacks.json"))), orchestration: None, log: Arc::new(|_| {}), normalizer_transport: Arc::new(awui_http::normalizer::UreqTransport),
    }, InviteStore::open(None), Board::open(None), awui_core::saved_prompts::SavedPrompts::open(None));
    let cookie = state.security().issue_cookie("127.0.0.1:4783", false, None, awui_http::security::now_millis()).split(';').next().unwrap().to_string();
    let get = |query: &str| {
        let request = Request::builder().method("GET").uri(format!("/api/limits{query}")).header("host", "127.0.0.1:4783").header("cookie", &cookie)
            .extension(axum::extract::ConnectInfo::<std::net::SocketAddr>("127.0.0.1:4567".parse().unwrap())).body(Body::empty()).unwrap();
        let app = app.clone();
        async move {
            let response = app.oneshot(request).await.unwrap(); assert_eq!(response.status(), StatusCode::OK);
            serde_json::from_slice::<Value>(&response.into_body().collect().await.unwrap().to_bytes()).unwrap()
        }
    };
    gate.hold(1);
    gate.reached(1).await;
    let pending_initial = tokio::spawn(get(""));
    gate.release();
    let initial = tokio::time::timeout(Duration::from_secs(2), pending_initial).await.expect("the first read did not finish").unwrap();
    assert!(!initial["accounts"][0].is_null(), "initial GET cannot answer before the blocked probe: {initial}");
    assert_eq!(initial["accounts"][0]["at"], 1);
    gate.hold(2);
    let forced = tokio::spawn(get("?refresh=1"));
    gate.reached(2).await;
    let fresh = tokio::time::timeout(Duration::from_secs(1), get("?refresh=0")).await.expect("a fresh ordinary read did not wait behind a forced poll");
    assert_eq!(fresh["accounts"][0]["at"], 1);
    assert_eq!(gate.calls(), 2, "fresh and stale-limited reads share the forced poll");
    assert!(!forced.is_finished(), "refresh=1 returned before the native reading settled");
    gate.release();
    assert_eq!(forced.await.unwrap()["accounts"][0]["at"], 2);
    assert_eq!(gate.calls(), 2);
}
