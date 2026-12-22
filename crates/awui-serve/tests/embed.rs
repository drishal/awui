//! Embedding verification: an OS-assigned port and explicit shutdown, with no process signals.
use std::path::PathBuf;
use std::time::Duration;

use awui_core::config::{Env, load_config};

struct Temporary(PathBuf);

impl Temporary {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("awui-embed-test-{}", rand::random::<u64>()));
        std::fs::create_dir_all(path.join("project")).unwrap();
        std::fs::create_dir_all(path.join("home")).unwrap();
        Self(path)
    }
}

impl Drop for Temporary {
    fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_embedded_binds_zero_and_shuts_down_without_a_signal() {
    let temporary = Temporary::new();
    let env = Env::from_pairs(&[
        ("PORT", "0"),
        ("HOST", "127.0.0.1"),
        ("HOME", temporary.0.join("home").to_str().unwrap()),
        ("AWUI_CONFIG_DIR", ""),
        ("AWUI_STATE_DIR", temporary.0.join("state").to_str().unwrap()),
        ("WORKSPACE_ROOTS", temporary.0.join("project").to_str().unwrap()),
        ("AWUI_HARNESSES", "fake"),
        ("AWUI_HERDR", "0"),
    ]);
    let server = awui_serve::serve(load_config(&env, None).unwrap(), None, env).await.unwrap();
    let address = server.local_addr();
    assert_eq!(address.ip().to_string(), "127.0.0.1");
    assert_ne!(address.port(), 0);
    let base = format!("http://{address}");
    let health = awui_client::Client::new(&base).unwrap().health().unwrap();
    assert!(health.ok);
    let endpoint: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(temporary.0.join("state/server.json")).unwrap()).unwrap();
    assert_eq!(endpoint["port"], address.port());
    assert_eq!(endpoint["pid"], std::process::id());
    server.shutdown();
    tokio::time::timeout(Duration::from_secs(5), server).await.unwrap().unwrap();
    assert!(!temporary.0.join("state/server.json").exists());
}
