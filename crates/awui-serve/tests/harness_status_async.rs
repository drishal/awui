#![cfg(unix)]
//! Startup binds before a slow harness probe finishes; status-sensitive routes wait
//! for the probe's accurate rows instead of exposing provisional ones, up to the few
//! seconds a person would wait for a first page.
use std::path::PathBuf;
use std::time::{Duration, Instant};
use awui_core::config::{Env, load_config};
use awui_core::user_config::read_user_config;

struct Temporary(PathBuf);
impl Temporary {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("awui-serve-status-{}", rand::random::<u64>()));
        for dir in ["home", "state", "project", "config", "bin"] { std::fs::create_dir_all(root.join(dir)).unwrap(); }
        Self(root)
    }
}
impl Drop for Temporary { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); } }

/// A server whose Codex takes `seconds` to say its version.
async fn serve_slow_codex(temporary: &Temporary, seconds: u32) -> awui_serve::Server {
    let script = temporary.0.join("bin/codex");
    std::fs::write(&script, format!("#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then sleep {seconds}; echo 'codex-cli 0.50.0'; exit 0; fi\nexit 1\n")).unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o700)).unwrap();
    std::fs::write(temporary.0.join("config/config.yml"), format!("harnesses:\n  codex:\n    command: {}\n", script.display())).unwrap();
    let env = Env::from_pairs(&[
        ("PORT", "0"), ("HOST", "127.0.0.1"),
        ("HOME", temporary.0.join("home").to_str().unwrap()),
        ("AWUI_CONFIG_DIR", temporary.0.join("config").to_str().unwrap()),
        ("AWUI_STATE_DIR", temporary.0.join("state").to_str().unwrap()),
        ("WORKSPACE_ROOTS", temporary.0.join("project").to_str().unwrap()),
        ("AWUI_HARNESSES", "codex"), ("AWUI_HERDR", "0"), ("AWUI_FAKE_DELAY_MS", "0"),
    ]);
    let settings = read_user_config(env.get("AWUI_CONFIG_DIR").map(std::path::Path::new)).unwrap();
    let config = load_config(&env, settings.as_ref().map(|read| &read.config)).unwrap();
    awui_serve::serve(config, settings, env).await.unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn startup_listens_before_a_slow_harness_probe_and_status_routes_wait_for_it() {
    let temporary = Temporary::new();
    let started = Instant::now();
    let server = serve_slow_codex(&temporary, 2).await;
    assert!(started.elapsed() < Duration::from_secs(1), "serve waited for the harness probe: {:?}", started.elapsed());
    let early = server.app_state().harnesses().into_iter().find(|row| row.id == "codex").expect("codex row");
    assert!(early.available, "provisional row: {early:?}");
    assert_eq!(early.version, None, "the probe has not answered yet: {early:?}");
    let client = awui_client::Client::new(format!("http://{}", server.local_addr())).unwrap();
    let status = client.bootstrap().unwrap().harnesses.into_iter().find(|row| row.id == "codex").expect("codex row");
    assert_eq!(status.version.as_deref(), Some("0.50.0"), "bootstrap waited for the probe: {status:?}");
    let settled = tokio::time::timeout(Duration::from_secs(4), async {
        loop {
            if server.app_state().harnesses().iter().any(|row| row.id == "codex" && row.version.as_deref() == Some("0.50.0")) { break; }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    }).await;
    assert!(settled.is_ok(), "background probe did not update AppState");
    server.shutdown();
    tokio::time::timeout(Duration::from_secs(5), server).await.unwrap().unwrap();
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_harness_that_takes_long_to_answer_does_not_hold_the_first_page() {
    let temporary = Temporary::new();
    let started = Instant::now();
    let server = serve_slow_codex(&temporary, 8).await;
    let client = awui_client::Client::new(format!("http://{}", server.local_addr())).unwrap();
    let status = client.bootstrap().unwrap().harnesses.into_iter().find(|row| row.id == "codex").expect("codex row");
    assert!(started.elapsed() < Duration::from_secs(7), "the first page waited for the probe: {:?}", started.elapsed());
    assert!(status.available && status.version.is_none(), "listed without a version until it answers: {status:?}");
    let settled = tokio::time::timeout(Duration::from_secs(12), async {
        while !server.app_state().harnesses().iter().any(|row| row.version.as_deref() == Some("0.50.0")) { tokio::time::sleep(Duration::from_millis(25)).await; }
    }).await;
    assert!(settled.is_ok(), "its own answer replaces the row when it comes");
    server.shutdown();
    tokio::time::timeout(Duration::from_secs(5), server).await.unwrap().unwrap();
}
