#![cfg(unix)]
//! A saved harness-status file lets a restart answer status routes at once while the
//! CLI probe refreshes it; a missing or invalid file still waits for the probe.
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use awui_core::config::{Env, load_config};
use awui_core::user_config::read_user_config;

struct Temporary(PathBuf);
impl Temporary {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("awui-status-cache-{}", rand::random::<u64>()));
        for dir in ["home", "state", "project", "config", "bin"] { std::fs::create_dir_all(root.join(dir)).unwrap(); }
        Self(root)
    }
    fn env(&self) -> Env {
        Env::from_pairs(&[
            ("PORT", "0"), ("HOST", "127.0.0.1"),
            ("HOME", self.0.join("home").to_str().unwrap()),
            ("AWUI_CONFIG_DIR", self.0.join("config").to_str().unwrap()),
            ("AWUI_STATE_DIR", self.0.join("state").to_str().unwrap()),
            ("WORKSPACE_ROOTS", self.0.join("project").to_str().unwrap()),
            ("AWUI_HARNESSES", "codex"), ("AWUI_HERDR", "0"), ("AWUI_FAKE_DELAY_MS", "0"),
        ])
    }
    fn config(&self, script: &Path) {
        std::fs::write(self.0.join("config/config.yml"), format!("harnesses:\n  codex:\n    command: {}\n", serde_json::to_string(&script.to_string_lossy()).unwrap())).unwrap();
    }
    fn cache_file(&self) -> PathBuf { self.0.join("state/harness-status.json") }
}
impl Drop for Temporary { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); } }

struct ReleaseGuard(PathBuf);
impl ReleaseGuard {
    fn create(&self) { let _ = std::fs::write(&self.0, "go"); }
}
impl Drop for ReleaseGuard { fn drop(&mut self) { self.create(); } }

fn executable(path: &Path, body: &str) {
    std::fs::write(path, body).unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700)).unwrap();
}

fn fast_codex(temporary: &Temporary, version: &str) -> PathBuf {
    let script = temporary.0.join("bin/fast-codex");
    executable(&script, &format!("#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then echo 'codex-cli {version}'; exit 0; fi\nexit 1\n"));
    script
}

fn gated_codex(temporary: &Temporary, started: &Path, release: &Path, version: &str) -> PathBuf {
    let script = temporary.0.join("bin/gated-codex");
    executable(&script, &format!("#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then\n  printf started > '{}'\n  while [ ! -f '{}' ]; do sleep 0.02; done\n  echo 'codex-cli {version}'\n  exit 0\nfi\nexit 1\n", started.display(), release.display()));
    script
}

async fn start(temporary: &Temporary) -> awui_serve::Server {
    let env = temporary.env();
    let settings = read_user_config(env.get("AWUI_CONFIG_DIR").map(Path::new)).unwrap();
    let config = load_config(&env, settings.as_ref().map(|read| &read.config)).unwrap();
    awui_serve::serve(config, settings, env).await.unwrap()
}

async fn stop(server: awui_serve::Server) {
    server.shutdown();
    tokio::time::timeout(Duration::from_secs(5), server).await.unwrap().unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_saved_status_answers_bootstrap_before_a_slow_probe_and_is_then_replaced() {
    let temporary = Temporary::new();
    let fast = fast_codex(&temporary, "0.50.0");
    temporary.config(&fast);
    let server = start(&temporary).await;
    let client = awui_client::Client::new(format!("http://{}", server.local_addr())).unwrap();
    let first = client.bootstrap().unwrap().harnesses.into_iter().find(|row| row.id == "codex").unwrap();
    assert_eq!(first.version.as_deref(), Some("0.50.0"));
    let cache_file = temporary.cache_file();
    let saved: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&cache_file).expect("the probe saved its rows")).unwrap();
    assert_eq!(saved["version"], 2);
    stop(server).await;

    let started = temporary.0.join("slow-started");
    let release = temporary.0.join("slow-release");
    // The CLI was upgraded in place: the same launch, so the saved rows still describe it until the probe answers.
    std::fs::rename(gated_codex(&temporary, &started, &release, "0.60.0"), &fast).unwrap();
    let server = start(&temporary).await;
    let base = format!("http://{}", server.local_addr());
    let _release_guard = ReleaseGuard(release.clone());
    let deadline = Instant::now() + Duration::from_secs(3);
    while !started.exists() {
        assert!(Instant::now() < deadline, "the slow probe did not start");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let bootstrap = tokio::time::timeout(Duration::from_secs(2), tokio::task::spawn_blocking(move || {
        awui_client::Client::new(base).unwrap().bootstrap()
    })).await.expect("bootstrap waited for the slow probe").unwrap().unwrap();
    let saved_row = bootstrap.harnesses.into_iter().find(|row| row.id == "codex").unwrap();
    assert_eq!(saved_row.version.as_deref(), Some("0.50.0"), "the saved row answers before the probe: {saved_row:?}");
    let (tx, events) = std::sync::mpsc::channel();
    let stream = format!("http://{}/api/overview/events", server.local_addr());
    std::thread::spawn(move || {
        use std::io::BufRead as _;
        let body = ureq::get(&stream).call().unwrap().into_body().into_reader();
        for line in std::io::BufReader::new(body).lines().map_while(Result::ok) { if tx.send(line).is_err() { break; } }
    });
    assert!(events.recv_timeout(Duration::from_secs(5)).is_ok(), "the overview stream is open before the probe ends");
    _release_guard.create();
    let deadline = Instant::now() + Duration::from_secs(5);
    while !events.recv_timeout(deadline.saturating_duration_since(Instant::now())).expect("an open page is told the rows were replaced").contains(r#""type":"harnesses""#) {}

    let client = awui_client::Client::new(format!("http://{}", server.local_addr())).unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let row = client.bootstrap().unwrap().harnesses.into_iter().find(|row| row.id == "codex").unwrap();
        if row.version.as_deref() == Some("0.60.0") { break; }
        assert!(Instant::now() < deadline, "the probe did not replace the saved status: {row:?}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let saved: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&cache_file).unwrap()).unwrap();
    assert_eq!(saved["rows"][0]["version"], "0.60.0");
    stop(server).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_missing_or_invalid_cache_still_waits_for_the_probe() {
    for scenario in ["missing", "malformed", "wrong-version", "wrong-ids", "oversized", "other-launch"] {
        let temporary = Temporary::new();
        let started = temporary.0.join("slow-started");
        let release = temporary.0.join("slow-release");
        let slow = gated_codex(&temporary, &started, &release, "0.70.0");
        temporary.config(&slow);
        let cache_file = temporary.cache_file();
        match scenario {
            // "other-launch" saves its own file below, by running a server on another command.
            "missing" | "other-launch" => {}
            "malformed" => std::fs::write(&cache_file, "{not json").unwrap(),
            "wrong-version" => std::fs::write(&cache_file, r#"{"version":999,"rows":[]}"#).unwrap(),
            "wrong-ids" => {
                let row = awui_harness::types::HarnessStatus {
                    id: "other".into(), display_name: "Other".into(), base_id: None, available: true,
                    version: None, version_detail: None, reason: None, warnings: Vec::new(),
                    capabilities: awui_harness::types::Capabilities::default(), overrides: Default::default(), accent: "link".into(),
                };
                std::fs::write(&cache_file, serde_json::json!({"version": 2, "identity": "", "rows": [row]}).to_string()).unwrap();
            }
            "oversized" => std::fs::write(&cache_file, vec![b' '; 300 * 1024]).unwrap(),
            _ => unreachable!(),
        }
        if scenario == "other-launch" {
            // Rows saved for one command say nothing about the one config.yml names now.
            temporary.config(&fast_codex(&temporary, "0.50.0"));
            let server = start(&temporary).await;
            let base = format!("http://{}", server.local_addr());
            tokio::task::spawn_blocking(move || awui_client::Client::new(base).unwrap().bootstrap()).await.unwrap().unwrap();
            stop(server).await;
            assert!(cache_file.is_file());
            temporary.config(&slow);
        }
        let _release_guard = ReleaseGuard(release.clone());
        let server = start(&temporary).await;
        let deadline = Instant::now() + Duration::from_secs(3);
        while !started.exists() {
            assert!(Instant::now() < deadline, "the slow probe did not start for {scenario}");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        let base = format!("http://{}", server.local_addr());
        let probe = tokio::task::spawn_blocking(move || {
            awui_client::Client::new(base).unwrap().bootstrap()
        });
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert!(!probe.is_finished(), "bootstrap answered before the probe with a {scenario} cache");
        _release_guard.create();
        let bootstrap = tokio::time::timeout(Duration::from_secs(5), probe).await.expect("bootstrap did not finish after release").unwrap().unwrap();
        let row = bootstrap.harnesses.into_iter().find(|row| row.id == "codex").unwrap();
        assert_eq!(row.version.as_deref(), Some("0.70.0"), "{scenario}: {row:?}");
        stop(server).await;
    }
}
