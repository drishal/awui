//! Isolated temporary state for each link test: no user's identity or configuration is read.
use std::{path::{Path, PathBuf}, sync::atomic::AtomicU64, time::{SystemTime, UNIX_EPOCH}};

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

pub struct TestDirectory(pub PathBuf);
impl TestDirectory {
    pub fn new(name: &str) -> Self {
        let unique = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let path = std::env::temp_dir().join(format!("awui-link-{name}-{}-{unique}-{}", std::process::id(), TEMP_COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
        Self(path)
    }
    pub fn path(&self) -> &Path { &self.0 }
}
impl Drop for TestDirectory { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); } }
