#![cfg(unix)]
//! The resolved built-in launch reaches a real child. No provider or model is contacted.
use std::path::PathBuf;
use std::time::Duration;
use awui_core::config::{Env, load_config};
use awui_core::user_config::read_user_config;

struct Temporary(PathBuf);
impl Temporary {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("awui-serve-launch-{}", rand::random::<u64>()));
        for dir in ["home", "state", "project", "config"] { std::fs::create_dir_all(root.join(dir)).unwrap(); }
        Self(root)
    }
}
impl Drop for Temporary { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); } }

/// Fake B is a stand-in with a person-facing name, not a harness named by its id.
#[test]
fn fake_b_keeps_its_display_name() {
    let root = std::env::temp_dir().join(format!("awui-fake-display-{}", rand::random::<u64>()));
    std::fs::create_dir_all(&root).unwrap();
    let config_path = root.join("config.yml");
    std::fs::write(&config_path, "harnesses:\n  fake-b: {}\n").unwrap();
    let env = Env::from_pairs(&[("AWUI_CONFIG_DIR", root.to_str().unwrap()), ("AWUI_HARNESSES", "fake,fake-b")]);
    let settings = read_user_config(Some(&root)).unwrap();
    let config = load_config(&env, settings.as_ref().map(|read| &read.config)).unwrap();
    let (adapters, _) = awui_serve::registry_adapters_for_test(&config, &env);
    assert_eq!(adapters.len(), 2);
    let _ = std::fs::remove_dir_all(root);
    assert_eq!(adapters[0].display_name(), "Fake");
    assert_eq!(adapters[1].display_name(), "Fake B");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_configured_command_args_and_environment_reach_the_child() {
    let temporary = Temporary::new();
    let script = temporary.0.join("capture.sh");
    let record = temporary.0.join("launch.json");
    std::fs::write(&script, "#!/bin/sh\nprintf '%s\\n' \"$@\" > \"$CAPTURE_OUT\"\nprintf '%s' \"$AWUI_LAUNCH_TEST\" >> \"$CAPTURE_OUT\"\n").unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o700)).unwrap();
    let config_text = format!("harnesses:\n  pi:\n    command: {}\n    args: [\"--extra\", \"two words\"]\n    env:\n      AWUI_LAUNCH_TEST: \"configured value\"\n      CAPTURE_OUT: \"{}\"\n", script.display(), record.display());
    std::fs::write(temporary.0.join("config/config.yml"), &config_text).unwrap();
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
    assert_eq!(config.launch[0].1.command.as_deref(), script.to_str());
    let server = awui_serve::serve(config, settings, env).await.unwrap();
    let client = awui_client::Client::new(format!("http://{}", server.local_addr())).unwrap();
    let workspace = client.open_workspace(temporary.0.join("project").to_str().unwrap()).unwrap();
    client.create_chat("pi", &workspace.id).unwrap();
    tokio::time::timeout(Duration::from_secs(5), async {
        while !record.exists() { tokio::time::sleep(Duration::from_millis(20)).await; }
    }).await.expect("the configured child did not start");
    let captured = std::fs::read_to_string(&record).unwrap();
    let argv: Vec<&str> = captured.lines().collect();
    assert!(argv.contains(&"--extra"), "full argv: {argv:?}");
    assert!(argv.contains(&"two words"), "an argument keeps its spaces: {argv:?}");
    assert!(captured.contains("configured value"));
    server.shutdown();
    tokio::time::timeout(Duration::from_secs(5), server).await.unwrap().unwrap();
}
