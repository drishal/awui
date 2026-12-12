//! Two actual link managers share sockets, never a process-global test transport.
//! Every computer owns its identity directory and no test reads a user's awui configuration.

use std::{path::{Path, PathBuf}, sync::{Arc, Mutex}, time::{Duration, SystemTime, UNIX_EPOCH}};
use awui_link::{cert::IdentityCertificate, identity::Identity, manager::{Computer, LinkManager, ManagerConfig, ReconnectIntervals}, protocol::{EmptyRequest, LinkError, LinkMethod}, rpc::Host};
use serde_json::{Value, json};

static TEMP_COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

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

/// The fixture's real Host is an intentionally small test target, not an invented LocalHost implementation.
pub struct TestHost { pub name: &'static str, pub hanging: bool, pub invocations: Arc<Mutex<Vec<LinkMethod>>> }
impl Host for TestHost {
    fn call(&self, method: LinkMethod, _params: Value) -> std::pin::Pin<Box<dyn std::future::Future<Output=Result<Value, LinkError>> + Send + '_>> {
        Box::pin(async move {
            self.invocations.lock().unwrap().push(method);
            if self.hanging { std::future::pending::<()>().await; }
            match method { LinkMethod::Ping => Ok(json!({})), _ => Ok(json!({"echo": self.name})) }
        })
    }
}

pub struct PeerTestHost(pub TestHost);
impl awui_link::rpc::PeerHost for PeerTestHost {
    fn call(&self, _peer: [u8; 32], method: LinkMethod, params: Value) -> std::pin::Pin<Box<dyn Future<Output=Result<Value, LinkError>> + Send + '_>> { self.0.call(method, params) }
    fn redeem(&self, _channel: awui_link::rpc::RedeemChannel) -> std::pin::Pin<Box<dyn Future<Output=Result<Value, LinkError>> + Send + '_>> {
        Box::pin(async move { self.0.invocations.lock().unwrap().push(LinkMethod::LinkRedeem); Ok(json!({"echo": self.0.name})) })
    }
}

pub struct TwoComputers {
    pub a: Arc<LinkManager>,
    pub b: Arc<LinkManager>,
    _a_directory: TestDirectory,
    _b_directory: TestDirectory,
}

impl TwoComputers {
    pub async fn start() -> Self { Self::with_config(ManagerConfig::default()).await }

    pub async fn fast() -> Self {
        let config = ManagerConfig {
            reconnect: ReconnectIntervals { initial: Duration::from_millis(20), maximum: Duration::from_millis(100), ping: Duration::from_millis(30), dead: Duration::from_millis(80), unpinned_grace: Duration::from_secs(1) },
            handshake_deadline: Duration::from_millis(200), ..Default::default()
        };
        Self::with_config(config).await
    }

    pub async fn with_config(config: ManagerConfig) -> Self {
        let a_directory = TestDirectory::new("a");
        let b_directory = TestDirectory::new("b");
        let a_identity = Identity::load_or_create(a_directory.path()).unwrap();
        let b_identity = Identity::load_or_create(b_directory.path()).unwrap();
        let a = Arc::new(LinkManager::with_peer_host(a_identity.clone(), IdentityCertificate::for_identity(&a_identity).unwrap(), Arc::new(PeerTestHost(TestHost { name: "A", hanging: false, invocations: Arc::new(Mutex::new(vec![])) }))).with_config(config.clone()));
        let b = Arc::new(LinkManager::with_peer_host(b_identity.clone(), IdentityCertificate::for_identity(&b_identity).unwrap(), Arc::new(PeerTestHost(TestHost { name: "B", hanging: false, invocations: Arc::new(Mutex::new(vec![])) }))).with_config(config));
        tokio::time::timeout(Duration::from_millis(1500), a.listen("127.0.0.1:0".parse().unwrap())).await.unwrap().unwrap();
        tokio::time::timeout(Duration::from_millis(1500), b.listen("127.0.0.1:0".parse().unwrap())).await.unwrap().unwrap();
        Self { a, b, _a_directory: a_directory, _b_directory: b_directory }
    }

    pub async fn pair(&self) {
        self.a.add_computer(Computer::new(self.b.fingerprint(), self.b.address().unwrap()));
        self.b.add_computer(Computer::new(self.a.fingerprint(), self.a.address().unwrap()));
        tokio::time::timeout(Duration::from_millis(1500), self.a.dial_once(self.b.address().unwrap())).await.unwrap().unwrap();
        until(async || (self.a.connection_count() == 1 && self.b.connection_count() == 1).then_some(())).await;
    }

    pub fn a_id(&self) -> String { self.a.identity().fingerprint() }
    pub fn b_id(&self) -> String { self.b.identity().fingerprint() }
    pub fn a_rpc(&self) -> Arc<awui_link::rpc::RpcConnection> { self.a.connection(&self.b_id()).unwrap() }
    pub fn b_rpc(&self) -> Arc<awui_link::rpc::RpcConnection> { self.b.connection(&self.a_id()).unwrap() }

    pub async fn stop(self) {
        let first = self.a.connection(&self.b_id());
        let second = self.b.connection(&self.a_id());
        tokio::time::timeout(Duration::from_millis(2000), async { tokio::join!(self.a.stop(), self.b.stop()); }).await.expect("link managers close cleanly");
        if let Some(rpc) = first { tokio::time::timeout(Duration::from_millis(200), rpc.closed()).await.unwrap(); }
        if let Some(rpc) = second { tokio::time::timeout(Duration::from_millis(200), rpc.closed()).await.unwrap(); }
    }
}

pub fn empty() -> EmptyRequest { EmptyRequest {} }

pub async fn until<T>(mut check: impl AsyncFnMut() -> Option<T>) -> T {
    tokio::time::timeout(Duration::from_millis(1500), async {
        loop {
            if let Some(value) = check().await { return value; }
            tokio::task::yield_now().await;
        }
    }).await.expect("condition within the bounded test deadline")
}

/// A round-trip whose socket is still the installed one when its reply arrives.
/// A reconnect may replace the installed socket between any two reads, so a sampled Arc is
/// not readiness; a request that survives its generation check is.
pub async fn settled_request(manager: &Arc<LinkManager>, id: &str, method: LinkMethod, params: &Value) -> (u64, Value) {
    until(async || {
        let rpc = manager.connection(id)?;
        let generation = manager.generation(id)?;
        if rpc.is_closed() { return None; }
        let answer = rpc.request(method, params).await.ok()?;
        (manager.generation(id) == Some(generation) && !rpc.is_closed()).then_some((generation, answer))
    }).await
}
