#![cfg(unix)]
//! Instances are their own harnesses, from registry construction through their child launch.
use std::path::PathBuf;
use std::time::Duration;
use awui_core::config::{Env, load_config};
use awui_core::user_config::read_user_config;

struct Temporary(PathBuf);
impl Temporary {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("awui-serve-instance-{}", rand::random::<u64>()));
        for dir in ["home", "state", "project", "config"] { std::fs::create_dir_all(root.join(dir)).unwrap(); }
        Self(root)
    }
}
impl Drop for Temporary { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); } }

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_instance_follows_its_base_but_uses_its_own_identity_and_launch() {
    let temporary = Temporary::new();
    let script = temporary.0.join("capture.sh");
    let record = temporary.0.join("instance.txt");
    std::fs::write(&script, "#!/bin/sh\nprintf '%s\\n' \"$@\" > \"$CAPTURE_OUT\"\nprintf '%s' \"$PI_CODING_AGENT_DIR\" >> \"$CAPTURE_OUT\"\n").unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o700)).unwrap();
    std::fs::write(temporary.0.join("config/config.yml"), format!("harnesses:\n  pi:\n    command: {}\n    args: [--base]\n    env:\n      BASE_ONLY: wrong-to-inherit\n  instances:\n    - id: pi-work\n      of: pi\n      name: Work account\n      args: [--own]\n      env:\n        PI_CODING_AGENT_DIR: {}/.pi-work\n        CAPTURE_OUT: {}\n", script.display(), temporary.0.join("home").display(), record.display())).unwrap();
    let env = Env::from_pairs(&[
        ("PORT", "0"), ("HOST", "127.0.0.1"),
        ("HOME", temporary.0.join("home").to_str().unwrap()),
        ("AWUI_CONFIG_DIR", temporary.0.join("config").to_str().unwrap()),
        ("AWUI_STATE_DIR", temporary.0.join("state").to_str().unwrap()),
        ("WORKSPACE_ROOTS", temporary.0.join("project").to_str().unwrap()),
        ("AWUI_HARNESSES", "pi"), ("AWUI_HERDR", "0"),
    ]);
    let settings = read_user_config(env.get("AWUI_CONFIG_DIR").map(std::path::Path::new)).unwrap();
    let config = load_config(&env, settings.as_ref().map(|read| &read.config)).unwrap();
    assert_eq!(config.harnesses, vec!["pi".to_string(), "pi-work".to_string()]);
    let own = config.launch.iter().find(|(id, _)| id == "pi-work").unwrap();
    assert_eq!(own.1.command.as_deref(), script.to_str());
    assert_eq!(own.1.args, vec!["--own"]);
    assert!(own.1.env.0.iter().all(|(id, _)| id != "BASE_ONLY"));
    let server = awui_serve::serve(config, settings, env).await.unwrap();
    let client = awui_client::Client::new(format!("http://{}", server.local_addr())).unwrap();
    let bootstrap = client.bootstrap().unwrap();
    let rows = &bootstrap.harnesses;
    assert_eq!(rows.iter().find(|row| row.id == "pi-work").unwrap().base_id.as_deref(), Some("pi"));
    assert_ne!(rows.iter().find(|row| row.id == "pi-work").unwrap().accent, rows.iter().find(|row| row.id == "pi").unwrap().accent);
    let workspace = client.open_workspace(temporary.0.join("project").to_str().unwrap()).unwrap();
    client.create_chat("pi-work", &workspace.id).unwrap();
    tokio::time::timeout(Duration::from_secs(5), async {
        while !record.exists() { tokio::time::sleep(Duration::from_millis(20)).await; }
    }).await.expect("the instance child did not start");
    let captured = std::fs::read_to_string(&record).unwrap();
    assert!(captured.contains("--own"));
    assert!(!captured.contains("--base"));
    assert!(captured.contains(&temporary.0.join("home/.pi-work").to_string_lossy().into_owned()), "child saw its own folder: {captured}");
    server.shutdown();
    tokio::time::timeout(Duration::from_secs(5), server).await.unwrap().unwrap();
}

/// The instance row's availability comes from its base adapter's own discovery, not a blanket
/// true: an unavailable claude/codex stays unavailable as an instance, with the base's reason.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_instance_over_an_unavailable_base_is_unavailable_with_the_base_reason() {
    let temporary = Temporary::new();
    let env = Env::from_pairs(&[
        ("PORT", "0"), ("HOST", "127.0.0.1"),
        ("HOME", temporary.0.join("home").to_str().unwrap()),
        ("AWUI_CONFIG_DIR", temporary.0.join("config").to_str().unwrap()),
        ("AWUI_STATE_DIR", temporary.0.join("state").to_str().unwrap()),
        ("WORKSPACE_ROOTS", temporary.0.join("project").to_str().unwrap()),
        ("AWUI_HARNESSES", "codex"), ("AWUI_HERDR", "0"),
    ]);
    std::fs::write(temporary.0.join("config/config.yml"), "harnesses:\n  codex:\n    command: /definitely/not/codex\n  instances:\n    - id: codex-work\n      of: codex\n      name: Codex at work\n      env:\n        CODEX_HOME: ~/.codex-work\n").unwrap();
    let settings = read_user_config(env.get("AWUI_CONFIG_DIR").map(std::path::Path::new)).unwrap();
    let config = load_config(&env, settings.as_ref().map(|read| &read.config)).unwrap();
    let server = awui_serve::serve(config, settings, env).await.unwrap();
    let client = awui_client::Client::new(format!("http://{}", server.local_addr())).unwrap();
    let bootstrap = client.bootstrap().unwrap();
    let base = &bootstrap.harnesses.iter().find(|row| row.id == "codex").unwrap();
    let twin = &bootstrap.harnesses.iter().find(|row| row.id == "codex-work").unwrap();
    assert_eq!(base.available, false, "{base:?}");
    assert_eq!(twin.available, false, "an instance must not claim available when its base cannot start: {twin:?}");
    assert_eq!(twin.reason, base.reason, "{twin:?}");
    server.shutdown();
    tokio::time::timeout(Duration::from_secs(5), server).await.unwrap().unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_instance_sharing_its_base_folder_is_listed_but_never_started() {
    let temporary = Temporary::new();
    let env = Env::from_pairs(&[
        ("PORT", "0"), ("HOST", "127.0.0.1"),
        ("HOME", temporary.0.join("home").to_str().unwrap()),
        ("AWUI_CONFIG_DIR", temporary.0.join("config").to_str().unwrap()),
        ("AWUI_STATE_DIR", temporary.0.join("state").to_str().unwrap()),
        ("WORKSPACE_ROOTS", temporary.0.join("project").to_str().unwrap()),
        ("AWUI_HARNESSES", "pi"), ("AWUI_HERDR", "0"), ("PI_BIN", "/definitely/not/pi"),
    ]);
    std::fs::write(temporary.0.join("config/config.yml"), "harnesses:\n  instances:\n    - id: pi-twin\n      of: pi\n      name: Twin\n").unwrap();
    let settings = read_user_config(env.get("AWUI_CONFIG_DIR").map(std::path::Path::new)).unwrap();
    let config = load_config(&env, settings.as_ref().map(|read| &read.config)).unwrap();
    let server = awui_serve::serve(config, settings, env).await.unwrap();
    let client = awui_client::Client::new(format!("http://{}", server.local_addr())).unwrap();
    let bootstrap = client.bootstrap().unwrap();
    let twin = &bootstrap.harnesses.iter().find(|row| row.id == "pi-twin").unwrap();
    assert_eq!(twin.available, false);
    let workspace = client.open_workspace(temporary.0.join("project").to_str().unwrap()).unwrap();
    let refusal = client.create_chat("pi-twin", &workspace.id).unwrap_err();
    assert!(matches!(refusal, awui_client::ClientError::Http { status: 422, .. }), "{refusal:?}");
    assert!(twin.reason.as_deref().unwrap().contains("Shares its folder with Pi: set PI_CODING_AGENT_DIR"), "{twin:?}");
    server.shutdown();
    tokio::time::timeout(Duration::from_secs(5), server).await.unwrap().unwrap();
}
