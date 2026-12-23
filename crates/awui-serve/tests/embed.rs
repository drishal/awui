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

    fn env(&self) -> Env {
        Env::from_pairs(&[
            ("PORT", "0"),
            ("HOST", "127.0.0.1"),
            ("HOME", self.0.join("home").to_str().unwrap()),
            ("AWUI_CONFIG_DIR", ""),
            ("AWUI_STATE_DIR", self.0.join("state").to_str().unwrap()),
            ("WORKSPACE_ROOTS", self.0.join("project").to_str().unwrap()),
            ("AWUI_HARNESSES", "fake"),
            ("AWUI_HERDR", "0"),
        ])
    }
}

impl Drop for Temporary {
    fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_embedded_binds_zero_and_shuts_down_without_a_signal() {
    let temporary = Temporary::new();
    let env = temporary.env();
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

/// An open tab's event stream never ends by itself: it used to hold every stop until the drain's deadline.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_open_event_stream_ends_with_the_server() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let temporary = Temporary::new();
    let env = temporary.env();
    let server = awui_serve::serve(load_config(&env, None).unwrap(), None, env).await.unwrap();
    let address = server.local_addr();
    let mut tab = tokio::net::TcpStream::connect(address).await.unwrap();
    tab.write_all(format!("GET /api/overview/events HTTP/1.1\r\nHost: {address}\r\n\r\n").as_bytes()).await.unwrap();
    let mut head = [0u8; 4096];
    let read = tokio::time::timeout(Duration::from_secs(5), tab.read(&mut head)).await.unwrap().unwrap();
    let head = String::from_utf8_lossy(&head[..read]).to_lowercase();
    assert!(head.starts_with("http/1.1 200") && head.contains("text/event-stream"), "{head}");
    let asked = std::time::Instant::now();
    server.shutdown();
    server.await.unwrap();
    assert!(asked.elapsed() < Duration::from_millis(1500), "the stop waited {:?}", asked.elapsed());
    let mut rest = Vec::new();
    tokio::time::timeout(Duration::from_secs(1), tab.read_to_end(&mut rest)).await.expect("the stream ended").unwrap();
}
