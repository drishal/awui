//! Local-only real-TLS integration: no external address, real process or filesystem
//! outside a temporary root. Every RPC still travels through TCP, rustls and NDJSON.
#![cfg(not(miri))]
#![cfg(unix)]

use std::{
    collections::BTreeMap,
    future::Future,
    net::{IpAddr, Ipv6Addr, SocketAddr},
    pin::Pin,
    sync::{Arc, Mutex},
    time::Duration,
};

use awui_harness::{chats::Chats, fake::FakeAdapter, types::Adapter};
use awui_mesh::{
    config::MeshFileConfig,
    host::Discovery,
    identity::{Identity, node_id_of},
    policy::{RawPolicy, resolve_policies},
    serve::{Hook, MeshService, Settings},
    store::PinBook,
    task_lifecycle::MeshTaskHost,
    tls::{BINDING_BYTES, ConnectedTlsPeer, TlsError, TlsLimits, TlsListener, TlsMaterial, dial_tls, start_tls_listener_observed},
};
use serde_json::json;
use tokio::{io::{AsyncReadExt, AsyncWriteExt}, net::TcpStream, time::timeout};

fn loopback() -> SocketAddr { SocketAddr::new(IpAddr::V6(Ipv6Addr::LOCALHOST), 0) }

#[derive(Debug)]
struct FakeDiscovery;
impl Discovery for FakeDiscovery {
    fn available<'a>(&'a self, id: &'a str) -> Pin<Box<dyn Future<Output = bool> + Send + 'a>> { Box::pin(async move { id == "fake" }) }
}

struct Fixture {
    root: std::path::PathBuf,
    server: Arc<Identity>,
    client: Identity,
    settings: awui_mesh::config::MeshSettings,
    pins: PinBook,
    chats: Arc<Chats>,
    host: Option<Arc<MeshTaskHost>>,
}

impl Fixture {
    fn new(with_tasks: bool) -> Self {
        let root = std::env::temp_dir().join(format!("awui-mesh-tls-test-{}", rand::random::<u64>()));
        std::fs::create_dir_all(&root).unwrap();
        let server = Arc::new(Identity::generate());
        let client = Identity::generate();
        let mut settings = MeshFileConfig { enabled: Some(true), ..Default::default() }.effective();
        settings.policies = resolve_policies(&BTreeMap::from([("worker".into(), RawPolicy {
            roots: Some(vec![root.to_string_lossy().into_owned()]), harnesses: Some(vec!["fake".into()]), ..Default::default()
        })])).unwrap();
        let pins = PinBook::new(root.join("state/pins.json"));
        let chats = Arc::new(Chats::new());
        chats.set_self();
        let host = with_tasks.then(|| {
            let host = Arc::new(MeshTaskHost::new(chats.clone(), vec![Arc::new(FakeAdapter::default()) as Arc<dyn Adapter>], Arc::new(FakeDiscovery), root.clone()));
            host
        });
        Self { root, server, client, settings, pins, chats, host }
    }

    fn pair_client(&self) { self.pins.set_inbound(*self.client.public_key(), "leader-box", "worker", "accept", 1).unwrap(); }

    fn service(&self) -> Arc<MeshService> {
        let hook: Hook = Arc::new({
            let settings = self.settings.clone();
            let pins = self.pins.clone();
            let peers_file = self.root.join("state/peers.json");
            move || Ok(Settings { settings: settings.clone(), pins: pins.clone(), peers_file: peers_file.clone() })
        });
        let mut service = MeshService::new(self.server.clone(), "target-box".into(), self.root.clone(), hook).with_discovery(Arc::new(FakeDiscovery));
        if let Some(host) = &self.host { service = service.with_task_host(host.clone()); }
        Arc::new(service)
    }

    async fn listener(&self, limits: TlsLimits, observer: Option<awui_mesh::tls::LinkObserver>) -> TlsListener {
        let factory = {
            let server = self.server.clone();
            let root = self.root.clone();
            let settings = self.settings.clone();
            let pins = self.pins.clone();
            let host = self.host.clone();
            Arc::new(move || {
                let peers_file = root.join("state/peers.json");
                let hook: Hook = Arc::new({
                    let settings = settings.clone();
                    let pins = pins.clone();
                    let peers_file = peers_file.clone();
                    move || Ok(Settings { settings: settings.clone(), pins: pins.clone(), peers_file: peers_file.clone() })
                });
                let mut service = MeshService::new(server.clone(), "target-box".into(), root.clone(), hook).with_discovery(Arc::new(FakeDiscovery));
                if let Some(host) = &host { service = service.with_task_host(host.clone()); }
                Ok(Arc::new(service))
            })
        };
        start_tls_listener_observed(loopback(), &TlsMaterial::generate().unwrap(), limits, factory, observer).await.unwrap()
    }

    async fn connect(&self, listener: &TlsListener, expected: &[u8; 32]) -> Result<ConnectedTlsPeer, TlsError> {
        let address = SocketAddr::new(listener.local_addr().ip(), listener.local_addr().port());
        dial_tls(address, Duration::from_secs(5)).await?.into_peer(&self.client, "leader-box", expected, Duration::from_secs(5)).await
    }

    async fn cleanup(&self) {
        if let Some(host) = &self.host { host.refuse_opens("test complete").await; }
        for chat in self.chats.list() { chat.dispose("test complete"); }
        let _ = tokio::fs::remove_dir_all(&self.root).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn tls_real_wire_opens_a_fake_task_for_the_exact_pinned_node_and_matching_exporter() {
    let fixture = Fixture::new(true);
    fixture.pair_client();
    let observed = Arc::new(Mutex::new(Vec::new()));
    let seen = observed.clone();
    let listener = fixture.listener(TlsLimits::default(), Some(Arc::new(move |link| seen.lock().unwrap().push(link)))).await;
    assert_ne!(listener.local_addr().port(), 0);
    let address = listener.local_addr();
    let transport = dial_tls(address, Duration::from_secs(5)).await.unwrap();
    assert_eq!(transport.protocol_version(), Some(rustls::ProtocolVersion::TLSv1_3));
    assert!(transport.negotiated_cipher_suite().is_some());
    assert!(transport.tcp_stream().peer_addr().is_ok());
    assert!(transport.tcp_stream().local_addr().is_ok());
    let connected = transport.into_peer(&fixture.client, "leader-box", fixture.server.public_key(), Duration::from_secs(5)).await.unwrap();
    assert_eq!(connected.outcome.server_key, *fixture.server.public_key());
    assert_eq!(connected.outcome.server_name, "target-box");
    assert!(connected.outcome.paired);
    assert_eq!(connected.binding.len(), BINDING_BYTES);
    assert_eq!(connected.outcome.transcript.len(), 4 * 32 + BINDING_BYTES);
    assert_eq!(&connected.outcome.transcript[4 * 32..], &connected.binding);
    let record = timeout(Duration::from_secs(2), async {
        loop {
            if let Some(link) = observed.lock().unwrap().first().copied() { break link; }
            tokio::task::yield_now().await;
        }
    }).await.unwrap();
    assert_eq!(record.binding, connected.binding, "both roles export identical 32-byte channel secrets");
    assert!(record.paired);
    let info = connected.peer.request("peer.info", json!({})).await.unwrap();
    // An ordinary later call proves post-handshake encrypted application bytes both ways.
    assert_eq!(connected.peer.request("peer.ping", json!({})).await.unwrap(), json!({}));
    assert_eq!(info["nodeId"], json!(fixture.server.node_id()));
    assert_eq!(info["harnesses"], json!(["fake"]));
    let opened = connected.peer.request("task.open", json!({
        "clientRequestId": "tls-real-task", "harness": "fake", "cwd": fixture.root.to_string_lossy(),
        "hops": 0,
    })).await.unwrap();
    let task_id = opened["remoteTaskId"].as_str().unwrap();
    let caller = fixture.host.as_ref().unwrap().owner(&node_id_of(fixture.client.public_key()), task_id).unwrap();
    assert_eq!(caller.peer_name, "leader-box");
    assert_eq!(caller.node_id, node_id_of(fixture.client.public_key()));
    assert_ne!(caller.node_id, fixture.server.node_id());
    connected.peer.request("task.prompt", json!({"remoteTaskId": task_id, "text": "respond", "mode": "prompt"})).await.unwrap();
    let listed = connected.peer.request("task.list", json!({})).await.unwrap();
    assert_eq!(listed[0]["remoteTaskId"], json!(task_id));
    assert_eq!(listener.link_count(), 1);
    timeout(Duration::from_secs(5), listener.shutdown()).await.unwrap();
    assert_eq!(connected.peer.request("peer.ping", json!({})).await.unwrap_err().code(), "link_closed");
    assert!(TcpStream::connect(address).await.is_err(), "owner shutdown really closes the listening socket");
    fixture.cleanup().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn tls_a_wrong_node_pin_fails_after_tls_and_closes_the_mesh_link() {
    let fixture = Fixture::new(false);
    fixture.pair_client();
    let listener = fixture.listener(TlsLimits::default(), None).await;
    let wrong = Identity::generate();
    let Err(error) = fixture.connect(&listener, wrong.public_key()).await else { panic!("a wrong pinned node key must fail") };
    assert!(matches!(error, TlsError::Handshake(_)));
    if let TlsError::Handshake(error) = error { assert_eq!(error.code(), "pin_mismatch"); }
    // The TLS envelope itself had a valid Ed25519 cert/key: failure is the signed node pin.
    assert!(fixture.pins.snapshot().unwrap().outbound.is_empty());
    listener.shutdown().await;
    fixture.cleanup().await;
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn tls_dropping_the_owner_closes_raw_clients_and_the_listener() {
    let fixture = Fixture::new(false);
    let listener = fixture.listener(TlsLimits { handshake_deadline: Duration::from_secs(60), ..TlsLimits::default() }, None).await;
    let address = listener.local_addr();
    let mut raw = TcpStream::connect(address).await.unwrap();
    tokio::task::yield_now().await;
    drop(listener);
    assert!(matches!(raw.read_u8().await, Ok(0) | Err(_)));
    timeout(Duration::from_secs(1), async { loop { if TcpStream::connect(address).await.is_err() { break; } tokio::time::sleep(Duration::from_millis(5)).await; } }).await.unwrap();
    fixture.cleanup().await;
}


#[tokio::test(start_paused = true)]
async fn tls_controlled_advance_expires_tcp_and_post_auth_unpaired_peers() {

    let fixture = Fixture::new(false);
    let listener = fixture.listener(TlsLimits {
        handshake_deadline: Duration::from_secs(10),
        unpaired_grace: Duration::from_secs(60),
        ..TlsLimits::default()
    }, None).await;
    let mut raw = TcpStream::connect(listener.local_addr()).await.unwrap();
    tokio::task::yield_now().await;
    tokio::time::advance(Duration::from_secs(10)).await;
    let result = raw.read_u8().await;
    assert!(matches!(result, Ok(0) | Err(_)), "a pre-TLS socket was not left unbounded: {result:?}");
    assert_eq!(listener.link_count(), 0);

    let unpaired = fixture.connect(&listener, fixture.server.public_key()).await.unwrap();
    assert!(!unpaired.outcome.paired);
    tokio::task::yield_now().await;
    assert_eq!(listener.link_count(), 1);
    tokio::time::advance(Duration::from_secs(59)).await;
    unpaired.peer.request("peer.ping", json!({})).await.unwrap();
    tokio::time::advance(Duration::from_secs(2)).await;
    assert_eq!(unpaired.peer.request("peer.ping", json!({})).await.unwrap_err().code(), "link_closed");
    listener.shutdown().await;
    fixture.cleanup().await;
}
#[tokio::test(start_paused = true)]
async fn tls_real_tls_client_that_stops_mid_handshake_is_closed() {
    let fixture = Fixture::new(false);
    let listener = fixture.listener(TlsLimits {
        handshake_deadline: Duration::from_secs(10),
        unauth_total: 4, unauth_per_ip: 4, connects_per_ip_minute: 30,
        ..TlsLimits::default()
    }, None).await;
    let mut socket = TcpStream::connect(listener.local_addr()).await.unwrap();
    socket.write_all(&[0x16, 0x03, 0x01, 0x00, 0x08, 0x01, 0x00, 0x00]).await.unwrap();
    tokio::task::yield_now().await;
    tokio::time::advance(Duration::from_secs(11)).await;
    assert!(matches!(socket.read_u8().await, Ok(0) | Err(_)));
    assert_eq!(listener.link_count(), 0);
    listener.shutdown().await;
    fixture.cleanup().await;
}


#[tokio::test(start_paused = true)]
async fn tls_unauthenticated_per_ip_caps_refuse_excess_real_sockets() {
    let fixture = Fixture::new(false);
    let listener = fixture.listener(TlsLimits {
        unauth_total: 2, unauth_per_ip: 2, connects_per_ip_minute: 30,
        handshake_deadline: Duration::from_secs(60), ..TlsLimits::default()
    }, None).await;
    let _one = TcpStream::connect(listener.local_addr()).await.unwrap();
    let _two = TcpStream::connect(listener.local_addr()).await.unwrap();
    tokio::task::yield_now().await;
    let mut excess = TcpStream::connect(listener.local_addr()).await.unwrap();
    assert!(matches!(excess.read_u8().await, Ok(0) | Err(_)));
    assert_eq!(listener.link_count(), 2);
    listener.shutdown().await;
    fixture.cleanup().await;
}

#[tokio::test(start_paused = true)]
async fn tls_connection_rate_window_is_bounded_for_attempted_creates() {
    let fixture = Fixture::new(false);
    let listener = fixture.listener(TlsLimits {
        connects_per_ip_minute: 2, ..TlsLimits::default()
    }, None).await;
    let mut sockets = Vec::new();
    for _ in 0..2 {
        sockets.push(TcpStream::connect(listener.local_addr()).await.unwrap());
    }
    let mut excess = TcpStream::connect(listener.local_addr()).await.unwrap();
    assert!(matches!(excess.read_u8().await, Ok(0) | Err(_)));
    assert_eq!(listener.link_count(), 2);
    listener.shutdown().await;
    fixture.cleanup().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn tls_paired_links_expire_from_bidirectional_idle_traffic() {
    let fixture = Fixture::new(false);
    fixture.pair_client();
    let listener = fixture.listener(TlsLimits { idle: Duration::from_millis(80), ..TlsLimits::default() }, None).await;
    let peer = fixture.connect(&listener, fixture.server.public_key()).await.unwrap();
    tokio::time::sleep(Duration::from_millis(50)).await;
    peer.peer.request("peer.ping", json!({})).await.unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(peer.peer.request("peer.ping", json!({})).await.unwrap_err().code(), "link_closed");
    listener.shutdown().await;
    fixture.cleanup().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn tls_mismatched_certificate_key_is_not_hidden_by_mesh_verifier() {
    let fixture = Fixture::new(false);
    let one = TlsMaterial::generate().unwrap();
    let other = TlsMaterial::generate().unwrap();
    let factory = { let service = fixture.service(); Arc::new(move || Ok(service.clone())) };
    // The factory must be unique per link; a wrong cert/key fails earlier, before that contract.
    let wrong = TlsMaterial::from_der(one.certificate_der().to_vec(), other.private_key_der().to_vec());
    let Err(error) = start_tls_listener_observed(loopback(), &wrong, TlsLimits::default(), factory, None).await else { panic!("a mismatched cert/key must fail") };
    assert!(matches!(error, TlsError::Configuration(_)));
    fixture.cleanup().await;
}
