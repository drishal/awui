//! The owner CLI against two real in-process awui servers. This mirrors the L4
//! TwoComputers fixture without duplicating servers globally: temporary config,
//! states and loopback ports only; no owner config, tailnet or real harness.
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use awui_cli::{CliContext, CliOptions, run_with_io};
use awui_client::{Client, ComputerLevel, ComputerState};
use awui_core::config::{Env, load_config};
use awui_serve::{Server, serve};
struct TwoComputers { root: PathBuf, a: String, b: String }
async fn stop(a: Server, b: Server, root: PathBuf) { a.shutdown(); b.shutdown(); let _ = std::fs::remove_dir_all(root); }

async fn start(root: &Path, side: &str) -> Server {
    let state = root.join(side).join("state");
    let config_dir = root.join(side).join("config");
    let home = root.join(side).join("home");
    for dir in [&state, &config_dir, &home] { std::fs::create_dir_all(dir).unwrap(); }
    std::fs::write(config_dir.join("config.yml"), format!("link:\n  enabled: true\n  name: {}\n  reachable_on: 127.0.0.1:0\n  port: 0\n", side.to_ascii_uppercase())).unwrap();
    let env = Env::from_pairs(&[("HOST", "127.0.0.1"), ("PORT", "0"), ("HOME", home.to_str().unwrap()), ("AWUI_CONFIG_DIR", config_dir.to_str().unwrap()), ("AWUI_STATE_DIR", state.to_str().unwrap()), ("WORKSPACE_ROOTS", root.to_str().unwrap()), ("AWUI_HERDR", "0"), ("AWUI_FAKE_DELAY_MS", "0"), ("AWUI_HARNESSES", "fake"), ("AWUI_TESTING", "1")]);
    let config = load_config(&env, None).unwrap();
    let settings = awui_core::user_config::read_user_config(Some(&config_dir)).unwrap();
    let server = serve(config, settings, env).await.unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let origin = format!("http://{}", server.local_addr());
        let healthy = tokio::task::spawn_blocking(move || Client::new(origin).unwrap().health().is_ok()).await.unwrap();
        if healthy { break; }
        assert!(Instant::now() < deadline, "in-process server did not become healthy");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    server
}

impl TwoComputers {
    async fn start(name: &str) -> (Self, Server, Server) {
        let root = std::env::temp_dir().join(format!("awui-cli-two-{name}-{}", rand::random::<u64>()));
        for dir in ["a/workspace", "b/allowed", "b/second", "b/home/b/allowed"] { std::fs::create_dir_all(root.join(dir)).unwrap(); }
        let a = start(&root, "a").await;
        let b = start(&root, "b").await;
        let this = Self { root, a: format!("http://{}", a.local_addr()), b: format!("http://{}", b.local_addr()) };
        (this, a, b)
    }

    fn env(&self, side: &str) -> Env {
        let home = self.root.join(side).join("home");
        let config = self.root.join(side).join("config");
        let state = self.root.join(side).join("state");
        let url = if side == "a" { self.a.clone() } else { self.b.clone() };
        // No endpoint fallback: even a mistyped fixture cannot reach the developer's server.
        Env::from_pairs(&[("AWUI_URL", &url), ("HOME", home.to_str().unwrap()), ("AWUI_CONFIG_DIR", config.to_str().unwrap()), ("AWUI_STATE_DIR", state.to_str().unwrap()), ("AWUI_HARNESSES", "fake"), ("AWUI_HERDR", "0")])
    }

    fn command(&self, side: &str, args: &[&str]) -> (u8, String, String) {
        let mut args = args.iter().map(|word| (*word).to_string()).collect::<Vec<_>>();
        args.insert(0, "computer".into());
        let env = self.env(side);
        let options = CliOptions::default();
        let working_dir = self.root.join(side);
        let current_exe = PathBuf::from("/tmp/awui-serve");
        let mut out = Vec::new();
        let mut err = Vec::new();
        let code = run_with_io(&args, &env, CliContext { options: &options, current_exe: &current_exe, working_dir: &working_dir }, &mut out, &mut err);
        (code, String::from_utf8(out).unwrap(), String::from_utf8(err).unwrap())
    }

    fn ok(&self, side: &str, args: &[&str]) -> String {
        let (code, out, err) = self.command(side, args);
        assert_eq!(code, 0, "computer {args:?}: {err}; HOME={}", self.root.join(side).join("home").display());
        assert!(err.is_empty(), "computer {args:?}: {err}");
        out
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn owner_cli_mints_redeems_changes_and_reports_a_link() {
    let (computers, a, b) = TwoComputers::start("cli").await;
    let root = computers.root.clone();
    tokio::task::block_in_place(move || {
    let status = computers.ok("b", &["status", "--json"]);
    let status: serde_json::Value = serde_json::from_str(&status).unwrap();
    assert_eq!(status["self"]["name"], "B");

    let before = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis() as i64;
    let code = computers.ok("b", &["code", "--level", "run", "--folder", "~/b/allowed", "--ttl", "10m", "--json"]);
    let code: serde_json::Value = serde_json::from_str(&code).unwrap();
    let expires = code["expiresAt"].as_i64().unwrap();
    assert!((before + 590_000..=before + 610_000).contains(&expires), "the requested TTL was not sent: {code}");
    let code_text = code["code"].as_str().unwrap();
    let linked = computers.ok("a", &["link", code_text]);
    assert!(linked.starts_with("Linked with B"), "{linked}");
    let list = computers.ok("a", &["list"]);
    assert!(list.contains("B\ton") && list.contains("see sessions"), "{list}");
    let list_json: serde_json::Value = serde_json::from_str(&computers.ok("a", &["list", "--json"])).unwrap();
    assert_eq!(list_json[0]["name"], "B");

    let paused = computers.ok("a", &["pause", "B"]);
    assert!(paused.contains("Paused B") && paused.contains("paused"), "{paused}");
    let resumed = computers.ok("a", &["resume", "b"]);
    assert!(resumed.contains("Resumed B"), "{resumed}");
    let target_name: serde_json::Value = serde_json::from_str(&computers.ok("b", &["list", "--json"])).unwrap();
    let target_name = target_name[0]["name"].as_str().unwrap().to_string();
    let events: serde_json::Value = serde_json::from_str(&computers.ok("b", &["log", &target_name, "--tail", "1", "--json"])).unwrap();
    assert_eq!(events.as_array().unwrap().len(), 1);
    assert!(computers.ok("b", &["log", &target_name]).contains("link.redeem"));

    assert!(computers.ok("a", &["log", "--tail", "1"]).contains("link.pin"));
    let unlinked = computers.ok("a", &["unlink", "B"]);
    assert!(unlinked.contains("Unlinked B"), "{unlinked}");
    let gone = computers.ok("a", &["list"]);
    assert_eq!(gone, "No linked computers.\n");
    let (code, _, error) = computers.command("a", &["log", "--tail", "1"]);
    assert_eq!(code, 1);
    assert!(error.contains("log needs a computer name"));

    // Every usage refusal has exit 2; a bare `peer` is usage too, and never reaches a server.
    let (code, _, error) = computers.command("a", &["code", "--ttl", "10minutes"]);
    assert_eq!(code, 2);
    assert!(error.contains("--ttl"));
    // `peer` is retired: it prints the one hand-off line and exits 2 without a server.
    let args = ["peer".into()];
    let options = CliOptions::default();
    let current_exe = PathBuf::from("/tmp/awui-serve");
    let mut out = Vec::new();
    let mut err = Vec::new();
    let code = run_with_io(&args, &Env::default(), CliContext { options: &options, current_exe: &current_exe, working_dir: &computers.root }, &mut out, &mut err);
    assert_eq!(code, 2);
    assert!(String::from_utf8(out).unwrap() == "awui peer is retired: use awui computer\n");
    assert!(err.is_empty());
    // The pure helper agrees with the dispatch: same line, same exit code.
    let mut helper_out = Vec::new();
    let helper_code = awui_cli::retired_peer(&mut helper_out).unwrap();
    assert_eq!(helper_code, 2);
    assert_eq!(String::from_utf8(helper_out).unwrap(), "awui peer is retired: use awui computer\n");
    });
    stop(a, b, root).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn pairing_ttl_is_optional_and_bounds_are_server_enforced() {
    let (computers, a, b) = TwoComputers::start("ttl").await;
    let root = computers.root.clone();
    tokio::task::block_in_place(move || {
    let client = Client::new(computers.b.clone()).unwrap();
    let before = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis() as i64;
    let short = client.open_pairing(&awui_client::PairingRequest { level: awui_client::ComputerLevel::SeeSessions, folders: Vec::new(), ttl: Some(30) }).unwrap();
    assert!((before..=before + 3_000).contains(&(short.expires_at - 30_000)), "short TTL was not honored: {short:?}");
    client.close_pairing().unwrap();
    let too_long = client.open_pairing(&awui_client::PairingRequest { level: awui_client::ComputerLevel::SeeSessions, folders: Vec::new(), ttl: Some(86_401) });
    assert!(matches!(too_long, Err(awui_client::ClientError::Http { status: 400, .. })), "{too_long:?}");
    });
    stop(a, b, root).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn plain_code_output_is_directly_pasteable() {
    let (computers, a, b) = TwoComputers::start("defaults").await;
    let root = computers.root.clone();
    tokio::task::block_in_place(move || {
    let client = Client::new(computers.b.clone()).unwrap();
    let code = computers.ok("b", &["code", "--folder", "~/b/allowed"]);
    assert!(code.trim().starts_with("awui-link:1:"));
    let encoded = awui_client::endpoints::open_pairing(&awui_client::PairingRequest { level: ComputerLevel::RunAgents, folders: Vec::new(), ttl: None }).unwrap();
    assert_eq!(encoded.body.as_deref(), Some(r#"{"level":"run_agents","folders":[]}"#), "an omitted TTL must preserve the old wire request");
    let after = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis() as i64;
    let state = client.computers().unwrap();
    let expires = state.pairing.unwrap().expires_at;
    assert!(expires > after, "default code expired immediately: {after} .. {expires}");
    let id = computers.ok("a", &["link", code.trim()]);
    assert!(id.contains("Linked with B"));
    // The ordinary client remains compatible with the new optional field.
    let state = Client::new(computers.a.clone()).unwrap().computers().unwrap();
    assert_eq!(state.computers[0].state, ComputerState::Online);
    assert_eq!(state.computers[0].grant.level, ComputerLevel::SeeSessions);
    let local = Client::new(computers.b.clone()).unwrap().computers().unwrap();
    assert_eq!(local.computers[0].grant.folders, vec![computers.root.join("b/home/b/allowed").to_string_lossy()], "~ expansion must name the server's own HOME");
    assert_eq!(local.computers[0].grant.level, ComputerLevel::RunAgents);
    // Plain code output is exactly the code, so shell substitution can paste it without an expiry row.
    });
    stop(a, b, root).await;
}
