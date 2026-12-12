//! Direct TLS 1.3 carries the ordinary awui-mesh/1 byte stream, never HTTP or
//! WebSocket framing. A dedicated X.509 key encrypts the stream but establishes
//! no node trust: the existing signed mesh handshake checks the Ed25519 node
//! pin, with this session's exporter authenticating that exact channel.
//!
//! Admission starts at TCP accept, before the server spends TLS work. The owner
//! also owns every timer, socket and task. `shutdown` stops the listener, closes
//! every link and awaits all tasks. TLS never reaches the same-UID forced path.
use std::{
    collections::{HashMap, VecDeque},
    io,
    net::{IpAddr, SocketAddr},
    sync::{Arc, Mutex},
    time::Duration,
};

use rcgen::{CertificateParams, DistinguishedName, DnType, ExtendedKeyUsagePurpose, IsCa, KeyPair, KeyUsagePurpose};
use rustls::{
    ClientConfig, DigitallySignedStruct, Error as RustlsError, ProtocolVersion, ServerConfig,
    client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
    crypto::{WebPkiSupportedAlgorithms, verify_tls13_signature},
    pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, ServerName, UnixTime},
    version::TLS13,
};
use thiserror::Error;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::watch,
    task::JoinSet,
    time::{Instant, sleep_until, timeout},
};
use tokio_rustls::{TlsAcceptor, TlsConnector, TlsStream};

use crate::{
    identity::Identity,
    rpc::{MeshError, StreamPeer},
    serve::{HandshakeOutcome, MeshService, client_handshake, serve_link},
};

/// One exporter label, with the exact empty context used by the TypeScript transport.
pub const TLS_EXPORTER_LABEL: &[u8] = b"EXPORTER-awui-mesh/1";
/// The four handshake keys/nonces plus exactly these bytes form a transport transcript.
pub const BINDING_BYTES: usize = 32;
const AUTH_SCAN_BYTES: usize = 64 * 1024;
const AUTH_LINE_BYTES: usize = 16 * 1024;
const SERVICE_BUFFER_BYTES: usize = 16 * 1024;
const IO_CHUNK_BYTES: usize = 8192;
const RATE_IP_CAP: usize = 1024;

/// Defaults match src/server/mesh/tls.ts. Tests can shorten every wall-clock bound.
#[derive(Debug, Clone)]
pub struct TlsLimits {
    pub handshake_deadline: Duration,
    pub unauth_total: usize,
    pub unauth_per_ip: usize,
    pub connects_per_ip_minute: usize,
    pub idle: Duration,
    pub unpaired_total: usize,
    pub unpaired_per_ip: usize,
    pub unpaired_grace: Duration,
}

impl Default for TlsLimits {
    fn default() -> Self {
        Self {
            handshake_deadline: Duration::from_secs(10), unauth_total: 16, unauth_per_ip: 4,
            connects_per_ip_minute: 30, idle: Duration::from_secs(600),
            unpaired_total: 16, unpaired_per_ip: 4, unpaired_grace: Duration::from_secs(60),
        }
    }
}

#[derive(Debug, Error)]
pub enum TlsError {
    #[error("invalid TLS address: {0}")]
    Address(String),
    #[error("TLS or mesh handshake deadline elapsed")]
    HandshakeDeadline,
    #[error("the TLS channel refused its connection: {0}")]
    Connection(#[source] io::Error),
    #[error("TLS configuration failed: {0}")]
    Configuration(#[from] RustlsError),
    #[error("the TLS session is not TLS 1.3")]
    WrongVersion,
    #[error("the TLS session could not derive its 32-byte channel binding: {0}")]
    Exporter(RustlsError),
    #[error("the mesh handshake failed: {0}")]
    Handshake(#[from] MeshError),
}

/// DER material for a dedicated Ed25519 TLS key. It is not the node identity.
pub struct TlsMaterial {
    certificate: CertificateDer<'static>,
    key: PrivateKeyDer<'static>,
}

impl TlsMaterial {
    pub fn generate() -> Result<Self, TlsError> {
        let key = KeyPair::generate_for(&rcgen::PKCS_ED25519).map_err(|error| TlsError::Address(format!("TLS key generation failed: {error}")))?;
        let mut subject = DistinguishedName::new();
        subject.push(DnType::CommonName, "awui-mesh");
        let mut params = CertificateParams::default();
        params.distinguished_name = subject;
        params.is_ca = IsCa::NoCa;
        params.subject_alt_names = vec![rcgen::SanType::DnsName("awui-mesh".try_into().map_err(|error| TlsError::Address(format!("fixed mesh certificate name is invalid: {error}")))?)];
        params.key_usages = vec![KeyUsagePurpose::DigitalSignature];
        params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
        let certificate = params.self_signed(&key).map_err(|error| TlsError::Address(format!("certificate generation failed: {error}")))?;
        Ok(Self { certificate: certificate.der().clone(), key: PrivatePkcs8KeyDer::from(key.serialize_der()).into() })
    }

    /// Load a dedicated TLS envelope. `ServerConfig` checks that its key and certificate agree.
    pub fn from_der(certificate: Vec<u8>, key: Vec<u8>) -> Self {
        Self { certificate: CertificateDer::from(certificate), key: PrivatePkcs8KeyDer::from(key).into() }
    }

    pub fn certificate_der(&self) -> &[u8] { self.certificate.as_ref() }
    pub fn private_key_der(&self) -> &[u8] {
        match &self.key {
            PrivateKeyDer::Pkcs8(key) => key.secret_pkcs8_der(),
            _ => unreachable!("awui-mesh creates PKCS#8 keys"),
        }
    }
}

/// Keep the provider's modern TLS 1.3 suites, and nothing usable with TLS 1.2.
fn provider() -> Arc<rustls::crypto::CryptoProvider> {
    #[allow(deprecated)]
    let mut provider = rustls::crypto::ring::default_provider();
    provider.cipher_suites.retain(|suite| suite.version().version == ProtocolVersion::TLSv1_3);
    Arc::new(provider)
}

fn server_config(material: &TlsMaterial) -> Result<Arc<ServerConfig>, TlsError> {
    let mut config = ServerConfig::builder_with_provider(provider())
        .with_protocol_versions(&[&TLS13])?
        .with_no_client_auth()
        .with_single_cert(vec![material.certificate.clone()], material.key.clone_key())?;
    config.alpn_protocols = vec![b"awui-mesh/1".to_vec()];
    config.max_fragment_size = Some(16 * 1024);
    // A transport session is not a node identity. Resumption never replaces pinning.
    config.session_storage = Arc::new(rustls::server::NoServerSessionStorage {});
    config.send_tls13_tickets = 0;
    Ok(Arc::new(config))
}

fn client_config(algorithms: WebPkiSupportedAlgorithms) -> Result<Arc<ClientConfig>, TlsError> {
    let verifier = Arc::new(TransportCertificateVerifier { algorithms });
    let mut config = ClientConfig::builder_with_provider(provider())
        .with_protocol_versions(&[&TLS13])?
        .dangerous()
        .with_custom_certificate_verifier(verifier)
        .with_no_client_auth();
    config.alpn_protocols = vec![b"awui-mesh/1".to_vec()];
    config.max_fragment_size = Some(16 * 1024);
    config.resumption = rustls::client::Resumption::disabled();
    Ok(Arc::new(config))
}

/// Certificate trust is deliberately outside node trust. TLS still proves that
/// the certificate's private key signed the TLS handshake. An unconditional TLS
/// signature assertion would hide a bad cert/key pair from the mesh pin check.
#[derive(Debug)]
struct TransportCertificateVerifier { algorithms: WebPkiSupportedAlgorithms }

impl ServerCertVerifier for TransportCertificateVerifier {
    fn verify_server_cert(&self, _end: &CertificateDer<'_>, _chain: &[CertificateDer<'_>], _name: &ServerName<'_>, _ocsp: &[u8], _now: UnixTime) -> Result<ServerCertVerified, RustlsError> {
        Ok(ServerCertVerified::assertion())
    }
    fn verify_tls12_signature(&self, _message: &[u8], _certificate: &CertificateDer<'_>, _signed: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, RustlsError> {
        Err(RustlsError::General("awui-mesh permits TLS 1.3 only".into()))
    }
    fn verify_tls13_signature(&self, message: &[u8], certificate: &CertificateDer<'_>, signed: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, RustlsError> {
        verify_tls13_signature(message, certificate, signed, &self.algorithms)
    }
    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> { self.algorithms.supported_schemes() }
}

fn binding_of<S: rustls::SideData>(connection: &rustls::ConnectionCommon<S>) -> Result<[u8; BINDING_BYTES], TlsError> {
    if connection.protocol_version() != Some(ProtocolVersion::TLSv1_3) { return Err(TlsError::WrongVersion); }
    connection.export_keying_material([0; BINDING_BYTES], TLS_EXPORTER_LABEL, Some(&[])).map_err(TlsError::Exporter)
}

/// The TCP/TLS endpoint only. Call `into_peer` to perform the signed mesh handshake.
pub struct TlsConnection {
    stream: TlsStream<TcpStream>,
    binding: [u8; BINDING_BYTES],
    remote: SocketAddr,
}

impl TlsConnection {
    pub fn binding(&self) -> &[u8; BINDING_BYTES] { &self.binding }
    pub fn remote_addr(&self) -> SocketAddr { self.remote }
    pub fn protocol_version(&self) -> Option<ProtocolVersion> { self.stream.get_ref().1.protocol_version() }
    pub fn negotiated_cipher_suite(&self) -> Option<rustls::CipherSuite> { self.stream.get_ref().1.negotiated_cipher_suite().map(|suite| suite.suite()) }
    /// Needed by the integration test to prove this is a connected real TCP socket.
    pub fn tcp_stream(&self) -> &TcpStream { self.stream.get_ref().0 }

    /// The bare link and its binding, for a caller that runs the handshake itself (the CLI's
    /// first contact needs TOFU, which `into_peer` deliberately never offers).
    pub fn into_stream_peer(self) -> (StreamPeer, [u8; BINDING_BYTES]) { (StreamPeer::new(self.stream, false, None, None), self.binding) }

    /// The pin names the server's 32-byte Ed25519 mesh key, never a CA or certificate.
    pub async fn into_peer(self, identity: &Identity, name: &str, expected_server_key: &[u8; 32], deadline: Duration) -> Result<ConnectedTlsPeer, TlsError> {
        let (stream, binding) = (self.stream, self.binding);
        let peer = StreamPeer::new(stream, false, None, None);
        let outcome = match timeout(deadline, client_handshake(&peer, identity, name, 0, Some(expected_server_key), false, &binding)).await {
            Err(_) => { peer.close("mesh handshake deadline"); return Err(TlsError::HandshakeDeadline); }
            Ok(Err(error)) => { peer.close("mesh handshake failed"); return Err(TlsError::Handshake(error)); }
            Ok(Ok(outcome)) => outcome,
        };
        Ok(ConnectedTlsPeer { peer, outcome, binding })
    }
}

pub struct ConnectedTlsPeer {
    pub peer: StreamPeer,
    pub outcome: HandshakeOutcome,
    pub binding: [u8; BINDING_BYTES],
}

/// Dial a real socket and derive the binding from tokio-rustls's completed session.
pub async fn dial_tls(address: SocketAddr, deadline: Duration) -> Result<TlsConnection, TlsError> {
    let algorithms = provider().signature_verification_algorithms;
    let config = client_config(algorithms)?;
    let name = ServerName::try_from("awui-mesh").map_err(|error| TlsError::Address(error.to_string()))?;
    let socket = timeout(deadline, async {
        let socket = TcpStream::connect(address).await.map_err(TlsError::Connection)?;
        socket.set_nodelay(true).map_err(TlsError::Connection)?;
        TlsConnector::from(config).connect(name, socket).await.map_err(TlsError::Connection)
    }).await.map_err(|_| TlsError::HandshakeDeadline)??;
    let binding = binding_of(socket.get_ref().1)?;
    Ok(TlsConnection { stream: TlsStream::Client(socket), binding, remote: address })
}

/// One fresh service per link, before its binding is attached by the transport.
pub type ServiceFactory = Arc<dyn Fn() -> Result<Arc<MeshService>, String> + Send + Sync>;
/// Post-auth evidence only. This observer never owns a socket or controls admission.
pub type LinkObserver = Arc<dyn Fn(ObservedTlsLink) + Send + Sync>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ObservedTlsLink {
    pub remote: SocketAddr,
    pub binding: [u8; BINDING_BYTES],
    pub paired: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkState { Connecting, Unauthenticated, Unpaired, Paired }

#[derive(Debug)]
struct LinkPhase { state: watch::Sender<LinkState> }

impl LinkPhase {
    fn new() -> Self { Self { state: watch::Sender::new(LinkState::Connecting) } }
    fn state(&self) -> LinkState { *self.state.borrow() }
    fn set(&self, state: LinkState) { self.state.send_replace(state); }
}

struct LinkControl { remote: SocketAddr, phase: Arc<LinkPhase>, abort: Option<tokio::task::AbortHandle> }

#[derive(Debug)]
pub struct LinkSnapshot { pub remote: SocketAddr, pub state: LinkState }

struct Shared {
    limits: TlsLimits,
    stopping: watch::Sender<bool>,
    next_id: u64,
    connections: HashMap<u64, LinkControl>,
    rates: HashMap<IpAddr, VecDeque<Instant>>,
}

fn shared_lock(shared: &Arc<Mutex<Shared>>) -> std::sync::MutexGuard<'_, Shared> { shared.lock().unwrap_or_else(|error| error.into_inner()) }

/// Owner of one listening socket and all its live link futures.
pub struct TlsListener {
    local: SocketAddr,
    shared: Arc<Mutex<Shared>>,
    accept: Option<tokio::task::JoinHandle<()>>,
}

impl TlsListener {
    pub fn local_addr(&self) -> SocketAddr { self.local }
    pub fn link_count(&self) -> usize { shared_lock(&self.shared).connections.len() }
    pub fn links(&self) -> Vec<LinkSnapshot> {
        shared_lock(&self.shared).connections.values().map(|link| LinkSnapshot { remote: link.remote, state: link.phase.state() }).collect()
    }

    /// Stop the listener and every link, then await the owned task tree.
    pub async fn shutdown(mut self) {
        shared_lock(&self.shared).stopping.send_replace(true);
        if let Some(accept) = self.accept.take() { let _ = accept.await; }
    }
}

impl Drop for TlsListener {
    fn drop(&mut self) {
        {
            let shared = shared_lock(&self.shared);
            shared.stopping.send_replace(true);
            for link in shared.connections.values() { if let Some(abort) = &link.abort { abort.abort(); } }
        }
        if let Some(accept) = self.accept.take() { accept.abort(); }
    }
}

/// Bind a real TCP listener, using port zero for an OS-selected ephemeral port.
pub async fn start_tls_listener(address: SocketAddr, material: &TlsMaterial, limits: TlsLimits, services: ServiceFactory) -> Result<TlsListener, TlsError> {
    start_tls_listener_observed(address, material, limits, services, None).await
}

/// The observer runs only after a genuine `peer.auth` RPC reply. It exists so
/// integration tests and diagnostics can compare the server's exact exporter
/// with the client transcript; it cannot manufacture a pairing decision.
pub async fn start_tls_listener_observed(address: SocketAddr, material: &TlsMaterial, limits: TlsLimits, services: ServiceFactory, observer: Option<LinkObserver>) -> Result<TlsListener, TlsError> {
    let config = server_config(material)?;
    let listener = TcpListener::bind(address).await.map_err(TlsError::Connection)?;
    let local = listener.local_addr().map_err(TlsError::Connection)?;
    let (stopping, _) = watch::channel(false);
    let shared = Arc::new(Mutex::new(Shared { limits, stopping, next_id: 0, connections: HashMap::new(), rates: HashMap::new() }));
    let accept = tokio::spawn(run_listener(listener, TlsAcceptor::from(config), shared.clone(), services, observer));
    Ok(TlsListener { local, shared, accept: Some(accept) })
}

async fn run_listener(listener: TcpListener, acceptor: TlsAcceptor, shared: Arc<Mutex<Shared>>, services: ServiceFactory, observer: Option<LinkObserver>) {
    let mut tasks = JoinSet::new();
    let mut stopped = shared_lock(&shared).stopping.subscribe();
    let mut rate_sweep = tokio::time::interval(Duration::from_secs(60));
    rate_sweep.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        tokio::select! {
            biased;
            _ = stopped.wait_for(|stopped| *stopped) => break,
            _ = rate_sweep.tick() => sweep_rates(&shared),
            _ = tasks.join_next(), if !tasks.is_empty() => {}
            result = listener.accept() => {
                let now = Instant::now();
                let Ok((socket, remote)) = result else { break; };
                let _ = socket.set_nodelay(true);
                let (id, phase) = {
                    let mut state = shared_lock(&shared);
                    if !admit(&mut state, remote.ip(), now) { drop(socket); continue; }
                    state.next_id += 1;
                    let id = state.next_id;
                    let phase = Arc::new(LinkPhase::new());
                    // Reserve the admission slot before any child can run. The abort handle follows.
                    state.connections.insert(id, LinkControl { remote, phase: phase.clone(), abort: None });
                    (id, phase)
                };
                let abort = tasks.spawn(serve_accepted(socket, remote, now, acceptor.clone(), shared.clone(), id, phase, services.clone(), observer.clone()));
                let mut state = shared_lock(&shared);
                if let Some(link) = state.connections.get_mut(&id) { link.abort = Some(abort); }
                else { abort.abort(); }
            }
        }
    }
    // Abort and await every actual socket future: no task or connection outlives its owner.
    tasks.shutdown().await;
}

fn sweep_rates(shared: &Arc<Mutex<Shared>>) {
    let now = Instant::now();
    shared_lock(shared).rates.retain(|_, times| {
        while times.front().is_some_and(|at| now.duration_since(*at) >= Duration::from_secs(60)) { times.pop_front(); }
        !times.is_empty()
    });
}

fn admit(shared: &mut Shared, ip: IpAddr, now: Instant) -> bool {
    if *shared.stopping.borrow() { return false; }
    if shared.rates.len() >= RATE_IP_CAP && !shared.rates.contains_key(&ip) {
        let oldest = shared.rates.iter().filter_map(|(ip, times)| times.back().map(|at| (*ip, *at))).min_by_key(|(_, at)| *at).map(|(ip, _)| ip);
        if let Some(oldest) = oldest { shared.rates.remove(&oldest); }
    }
    let window = shared.rates.entry(ip).or_default();
    while window.front().is_some_and(|at| now.duration_since(*at) >= Duration::from_secs(60)) { window.pop_front(); }
    // Refused sockets spend a rate slot too, before any capacity check.
    if window.len() >= shared.limits.connects_per_ip_minute { return false; }
    window.push_back(now);
    let unauthed = |link: &&LinkControl| matches!(link.phase.state(), LinkState::Connecting | LinkState::Unauthenticated);
    shared.connections.values().filter(unauthed).count() < shared.limits.unauth_total
        && shared.connections.values().filter(|link| link.remote.ip() == ip && unauthed(&link)).count() < shared.limits.unauth_per_ip
}

struct ConnectionGuard { shared: Arc<Mutex<Shared>>, id: u64 }
impl Drop for ConnectionGuard {
    fn drop(&mut self) { shared_lock(&self.shared).connections.remove(&self.id); }
}

async fn serve_accepted(socket: TcpStream, remote: SocketAddr, started: Instant, acceptor: TlsAcceptor, shared: Arc<Mutex<Shared>>, id: u64, phase: Arc<LinkPhase>, services: ServiceFactory, observer: Option<LinkObserver>) {
    let _registration = ConnectionGuard { shared: shared.clone(), id };
    let deadline = started + shared_lock(&shared).limits.handshake_deadline;
    let mut stopped = shared_lock(&shared).stopping.subscribe();
    let tls = tokio::select! {
        biased;
        _ = stopped.wait_for(|stopped| *stopped) => return,
        _ = sleep_until(deadline) => return,
        result = acceptor.accept(socket) => match result { Ok(stream) => stream, Err(_) => return },
    };
    let Ok(binding) = binding_of(&tls.get_ref().1) else { return; };
    let tls = TlsStream::Server(tls);
    phase.set(LinkState::Unauthenticated);
    let service = match services() { Ok(service) => service, Err(_) => return };
    // A shared Arc would bind a second link's exporter into the first link's service.
    let Ok(service) = Arc::try_unwrap(service) else { return; };
    relay_tls(tls, Arc::new(service.with_binding(binding.to_vec())), remote, binding, deadline, phase, shared, observer, stopped).await;
}

/// The monitor owns both socket directions. The ordinary service sees only an
/// in-memory byte stream whose contents came from (and return through) real TLS.
async fn relay_tls(mut tls: TlsStream<TcpStream>, service: Arc<MeshService>, remote: SocketAddr, binding: [u8; BINDING_BYTES], deadline: Instant, phase: Arc<LinkPhase>, shared: Arc<Mutex<Shared>>, observer: Option<LinkObserver>, mut stopped: watch::Receiver<bool>) {
    let (service_side, mut transport_side) = tokio::io::duplex(SERVICE_BUFFER_BYTES);
    let serving = tokio::spawn(serve_link(service, service_side));
    let transport = tokio::spawn(async move {
        let mut network_input = [0_u8; IO_CHUNK_BYTES];
        let mut service_input = [0_u8; IO_CHUNK_BYTES];
        let mut scanner = AuthScanner::default();
        let mut last_activity = Instant::now();
        let mut pairing_at = None;
        loop {
            let state = phase.state();
            let time_limit = match state {
                LinkState::Connecting | LinkState::Unauthenticated => deadline,
                LinkState::Unpaired => pairing_at.unwrap_or(deadline),
                LinkState::Paired => last_activity + shared_lock(&shared).limits.idle,
            };
            tokio::select! {
                biased;
                _ = stopped.changed() => break,
                _ = sleep_until(time_limit) => break,
                read = tls.read(&mut network_input) => {
                    let Ok(read) = read else { break; };
                    if read == 0 { break; }
                    last_activity = Instant::now();
                    if phase.state() == LinkState::Unauthenticated { scanner.client_bytes(&network_input[..read]); }
                    let write = transport_side.write_all(&network_input[..read]);
                    tokio::pin!(write);
                    tokio::select! {
                        biased;
                        _ = stopped.changed() => break,
                        _ = sleep_until(time_limit) => break,
                        result = &mut write => if result.is_err() { break; },
                    }
                }
                read = transport_side.read(&mut service_input) => {
                    let Ok(read) = read else { break; };
                    if read == 0 { break; }
                    last_activity = Instant::now();
                    if phase.state() == LinkState::Unauthenticated && let Some(paired) = scanner.server_bytes(&service_input[..read]) {
                        let total = shared_lock(&shared).limits.unpaired_total;
                        let per_ip = shared_lock(&shared).limits.unpaired_per_ip;
                        let can_admit = {
                            let state = shared_lock(&shared);
                            state.connections.values().filter(|link| link.phase.state() == LinkState::Unpaired).count() < total
                                && state.connections.values().filter(|link| link.remote.ip() == remote.ip() && link.phase.state() == LinkState::Unpaired).count() < per_ip
                        };
                        if !paired && !can_admit { break; }
                        let now = Instant::now();
                        if !paired { pairing_at = Some(now + shared_lock(&shared).limits.unpaired_grace); }
                        phase.set(if paired { LinkState::Paired } else { LinkState::Unpaired });
                        if let Some(observer) = &observer { observer(ObservedTlsLink { remote, binding, paired }); }
                    }
                    let write = tls.write_all(&service_input[..read]);
                    tokio::pin!(write);
                    tokio::select! {
                        biased;
                        _ = stopped.changed() => break,
                        _ = sleep_until(time_limit) => break,
                        result = &mut write => if result.is_err() { break; },
                    }
                }
            }
        }
        let _ = tls.shutdown().await;
    });
    let mut owned = RelayTasks { serving: Some(serving), transport: Some(transport) };
    let service_first = tokio::select! {
        _ = owned.serving.as_mut().unwrap() => true,
        _ = owned.transport.as_mut().unwrap() => false,
    };
    // A selected output is consumed exactly once. A cancelled parent drops the
    // remaining join handle, which aborts it rather than detaching the task.
    if service_first {
        owned.serving = None;
        let _ = owned.transport.take().unwrap().await;
    } else {
        owned.transport = None;
        let _ = owned.serving.take().unwrap().await;
    }
}
struct RelayTasks {
    serving: Option<tokio::task::JoinHandle<String>>,
    transport: Option<tokio::task::JoinHandle<()>>,
}

impl Drop for RelayTasks {
    fn drop(&mut self) {
        if let Some(task) = &self.serving { task.abort(); }
        if let Some(task) = &self.transport { task.abort(); }
    }
}


/// Only encrypted bytes become these two bounded plaintext scans. The client
/// scan remembers the auth request; the server scan accepts only that RPC's own
/// reply. A peer cannot lift its own deadline merely by claiming `peer.auth`.
#[derive(Default)]
struct AuthScanner {
    client: LineScan,
    server: LineScan,
    auth_id: Option<serde_json::Value>,
}

impl AuthScanner {
    fn client_bytes(&mut self, bytes: &[u8]) {
        let auth_id = &mut self.auth_id;
        self.client.push(bytes, |line| {
            let Ok(value) = serde_json::from_slice::<serde_json::Value>(line) else { return; };
            if value.get("method").and_then(serde_json::Value::as_str) == Some("peer.auth") {
                *auth_id = value.get("id").cloned().filter(|id| id.is_number() || id.is_string());
            }
        });
    }

    fn server_bytes(&mut self, bytes: &[u8]) -> Option<bool> {
        let mut paired = None;
        let auth_id = self.auth_id.as_ref();
        self.server.push(bytes, |line| {
            let Ok(value) = serde_json::from_slice::<serde_json::Value>(line) else { return; };
            if auth_id.is_some_and(|id| value.get("id") == Some(id)) {
                paired = value.get("result").and_then(serde_json::Value::as_object).and_then(|result| result.get("paired")).and_then(serde_json::Value::as_bool);
            }
        });
        if paired.is_some() {
            self.client.stop();
            self.server.stop();
            self.auth_id = None;
        }
        paired
    }
}

#[derive(Default)]
struct LineScan { bytes: Vec<u8>, searched: usize, total: usize, active: bool }

impl LineScan {
    fn push(&mut self, chunk: &[u8], mut line: impl FnMut(&[u8])) {
        if !self.active && self.total != 0 { return; }
        if self.total == 0 { self.active = true; }
        self.total += chunk.len();
        if self.total > AUTH_SCAN_BYTES { self.stop(); return; }
        self.bytes.extend_from_slice(chunk);
        loop {
            let Some(end) = self.bytes[self.searched..].iter().position(|byte| *byte == b'\n').map(|at| at + self.searched) else {
                self.searched = self.bytes.len().saturating_sub(1);
                if self.bytes.len() > AUTH_LINE_BYTES { self.stop(); }
                return;
            };
            if end > AUTH_LINE_BYTES { self.stop(); return; }
            let text = std::mem::take(&mut self.bytes);
            line(text[..end].strip_suffix(b"\r").unwrap_or(&text[..end]));
            self.bytes = text[end + 1..].to_vec();
            self.searched = 0;
        }
    }
    fn stop(&mut self) { self.bytes.clear(); self.bytes.shrink_to_fit(); self.total = 0; self.active = false; }
}
