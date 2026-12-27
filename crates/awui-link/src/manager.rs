//! One live RPC transport per linked fingerprint, with listener bounds, dial backoff and presence.
//! Retired connection close events are compared by generation, so they cannot mark a newer link offline.
//! Loopback is an ordinary network address here and receives no trust or security exemption.

use std::{collections::{HashMap, HashSet, VecDeque}, io, time::{Duration, Instant}, net::{IpAddr, SocketAddr}, sync::{Arc, Mutex}};
use serde::{Deserialize, Serialize};
use thiserror::Error;
use tokio::{net::{TcpListener, TcpStream}, sync::{Mutex as AsyncMutex, Semaphore, broadcast}, task::JoinSet, time::timeout};
use crate::{cert::IdentityCertificate, identity::{Identity, fingerprint_of_public_key_der}, rpc::{CloseReason, Host, PeerHost, RpcConfig, RpcConnection, RpcIntervals, Trust, UnsupportedHost}, tls::{self, ALPN, Fingerprint, PairingWindow, PeerTrust, TlsError, TrustStore}};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Direction { Dial, Accept }

/// Both endpoints choose the transport dialled by the lower of the two full fingerprints.
pub fn keep_direction(local: [u8; 32], remote: [u8; 32]) -> Direction { if local < remote { Direction::Dial } else { Direction::Accept } }

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Computer { pub id: String, pub name: String, pub addresses: Vec<SocketAddr> }
impl Computer {
    pub fn new(fingerprint: [u8; 32], address: SocketAddr) -> Self { Self { id: Fingerprint(fingerprint).to_hex(), name: String::new(), addresses: vec![address] } }
    fn pin(&self) -> Option<[u8; 32]> { parse_fingerprint(&self.id) }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PresenceState { Offline, Online }

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Presence { pub computer_id: String, pub state: PresenceState, pub direction: Direction }

#[derive(Debug, Clone, Copy)]
pub struct ReconnectIntervals { pub initial: Duration, pub maximum: Duration, pub ping: Duration, pub dead: Duration, pub unpinned_grace: Duration }
impl Default for ReconnectIntervals {
    fn default() -> Self { Self { initial: Duration::from_secs(1), maximum: Duration::from_secs(30), ping: Duration::from_secs(20), dead: Duration::from_secs(60), unpinned_grace: Duration::from_secs(60) } }
}

#[derive(Clone)]
pub struct ManagerConfig { pub reconnect: ReconnectIntervals, pub handshake_deadline: Duration, pub frame_deadline: Duration, pub max_connections: usize, pub max_connections_per_ip: usize, pub max_handshakes_per_ip: usize, pub rate_window: Duration, pub redeem_audit: Option<crate::rpc::RedeemAudit> }
impl Default for ManagerConfig {
    fn default() -> Self { Self { reconnect: ReconnectIntervals::default(), handshake_deadline: Duration::from_secs(10), frame_deadline: Duration::from_secs(10), max_connections: 16, max_connections_per_ip: 4, max_handshakes_per_ip: 30, rate_window: Duration::from_secs(60), redeem_audit: None } }
}
impl std::fmt::Debug for ManagerConfig {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { out.debug_struct("ManagerConfig").field("reconnect", &self.reconnect).field("handshake_deadline", &self.handshake_deadline).field("frame_deadline", &self.frame_deadline).field("max_connections", &self.max_connections).field("max_connections_per_ip", &self.max_connections_per_ip).field("max_handshakes_per_ip", &self.max_handshakes_per_ip).field("rate_window", &self.rate_window).finish_non_exhaustive() }
}

struct Installed { rpc: Arc<RpcConnection>, generation: u64, direction: Direction }
struct Admission { attempts: VecDeque<Instant>, preparing: usize }

pub struct LinkManager {
    identity: Identity,
    certificate: Arc<IdentityCertificate>,
    fingerprint: [u8; 32],
    trust: TrustStore,
    discovered:std::sync::Arc<std::sync::RwLock<HashSet<[u8;32]>>>,
    pairing_connections:std::sync::Arc<Mutex<Vec<Arc<RpcConnection>>>>,
    approved_nearby: Arc<Mutex<HashMap<([u8; 32], usize), Arc<RpcConnection>>>>,
    host: Arc<dyn PeerHost>,
    config: ManagerConfig,
    computers: Arc<Mutex<HashMap<String, Computer>>>,
    live: Arc<Mutex<HashMap<String, Installed>>>,
    reconnect_tasks: Arc<Mutex<HashMap<String, tokio::task::JoinHandle<()>>>>,
    explicit_dials: Arc<Mutex<std::collections::HashSet<String>>>,
    tasks: AsyncMutex<JoinSet<()>>,
    next_generation: std::sync::atomic::AtomicU64,
    listeners: broadcast::Sender<Presence>,
    stopping: tokio::sync::watch::Sender<bool>,
    listener: AsyncMutex<Option<TcpListener>>,
    listener_stopping: tokio::sync::watch::Sender<bool>,
    address: Mutex<Option<SocketAddr>>,
    preparation: Arc<Semaphore>,
    admissions: Arc<Mutex<HashMap<IpAddr, Admission>>>,
}

impl LinkManager {
    pub fn new(identity: Identity, certificate: IdentityCertificate, host: Arc<dyn Host>) -> Self {
        struct Adapter(Arc<dyn Host>);
        impl PeerHost for Adapter { fn call(&self, _peer:[u8;32], method:crate::protocol::LinkMethod, params:serde_json::Value) -> std::pin::Pin<Box<dyn Future<Output=Result<serde_json::Value,crate::protocol::LinkError>>+Send+'_>> { self.0.call(method,params) } }
        Self::with_peer_host(identity,certificate,Arc::new(Adapter(host)))
    }

    /// One peer-aware constructor for the target's mutable grants and live stream hooks.
    pub fn with_peer_host(identity: Identity, certificate: IdentityCertificate, host: Arc<dyn crate::rpc::PeerHost>) -> Self {
        let fingerprint = fingerprint_of_public_key_der(identity.public_key_spki());
        let (listeners, _) = broadcast::channel(128);
        Self {
            identity, certificate: Arc::new(certificate), fingerprint, trust: TrustStore::new([], PairingWindow::closed()), discovered:std::sync::Arc::new(std::sync::RwLock::new(HashSet::new())),pairing_connections:std::sync::Arc::new(std::sync::Mutex::new(Vec::new())), approved_nearby: Arc::new(Mutex::new(HashMap::new())), host, config: ManagerConfig::default(),
            computers: Arc::new(Mutex::new(HashMap::new())), live: Arc::new(Mutex::new(HashMap::new())), reconnect_tasks: Arc::new(Mutex::new(HashMap::new())), explicit_dials: Arc::new(Mutex::new(std::collections::HashSet::new())),
            tasks: AsyncMutex::new(JoinSet::new()), next_generation: std::sync::atomic::AtomicU64::new(1), listeners,
            stopping: tokio::sync::watch::channel(false).0, listener: AsyncMutex::new(None), listener_stopping: tokio::sync::watch::channel(false).0, address: Mutex::new(None),
            preparation: Arc::new(Semaphore::new(16)), admissions: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub fn from_directory(dir: &std::path::Path) -> Result<Self, ManagerError> {
        let identity = Identity::load_or_create(dir)?;
        let certificate = IdentityCertificate::for_identity(&identity)?;
        Ok(Self::new(identity, certificate, Arc::new(UnsupportedHost)))
    }

    pub fn with_config(mut self, config: ManagerConfig) -> Self {
        self.preparation = Arc::new(Semaphore::new(config.max_connections));
        self.config = config;
        self
    }

    pub fn identity(&self) -> &Identity { &self.identity }
    pub fn certificate(&self) -> &IdentityCertificate { &self.certificate }
    pub fn fingerprint(&self) -> [u8; 32] { self.fingerprint }
    pub fn address(&self) -> Option<SocketAddr> { *self.address.lock().expect("link address lock poisoned") }
    pub fn pairing_window(&self) -> PairingWindow { self.trust.pairing().clone() }
    pub fn subscribe_presence(&self) -> broadcast::Receiver<Presence> { self.listeners.subscribe() }
    pub fn connection_count(&self) -> usize { self.live.lock().expect("link live lock poisoned").values().filter(|entry| !entry.rpc.is_closed()).count() }
    pub fn is_online(&self, id: &str) -> bool { self.live.lock().expect("link live lock poisoned").get(id).is_some_and(|entry| !entry.rpc.is_closed()) }
    pub fn connection(&self, id: &str) -> Option<Arc<RpcConnection>> { self.live.lock().expect("link live lock poisoned").get(id).filter(|entry| !entry.rpc.is_closed()).map(|entry| entry.rpc.clone()) }
    #[doc(hidden)]
    #[cfg(debug_assertions)]
    pub fn debug_inbound_count(&self, id: &str) -> usize { self.connection(id).map_or(0, |rpc| rpc.inbound_count()) }
    #[doc(hidden)]
    #[cfg(debug_assertions)]
    pub fn debug_outbound_count(&self, id: &str) -> usize { self.connection(id).map_or(0, |rpc| rpc.outbound_count()) }

    pub fn generation(&self, id: &str) -> Option<u64> { self.live.lock().expect("link live lock poisoned").get(id).filter(|entry| !entry.rpc.is_closed()).map(|entry| entry.generation) }
    pub fn direction(&self, id: &str) -> Option<Direction> { self.live.lock().expect("link live lock poisoned").get(id).filter(|entry| !entry.rpc.is_closed()).map(|entry| entry.direction) }

    pub fn add_computer(&self, computer: Computer) {
        if let Some(pin) = computer.pin() { self.trust.add(pin); }
        self.computers.lock().expect("link computers lock poisoned").insert(computer.id.clone(), computer);
    }

    pub fn remove_computer(&self, id: &str) {
        if let Some(fingerprint)=parse_fingerprint(id) {self.close_pairings_for(fingerprint);}
        self.computers.lock().expect("link computers lock poisoned").remove(id);
        let connection = self.live.lock().expect("link live lock poisoned").remove(id);
        if let Some(connection) = connection { connection.rpc.close(CloseReason::Closed); }
        if let Some(task) = self.reconnect_tasks.lock().expect("link reconnect lock poisoned").remove(id) { task.abort(); }
        if let Some(pin) = parse_fingerprint(id) { self.trust.remove(&pin); }
    }

    pub fn is_pinned(&self, fingerprint: [u8; 32]) -> bool { self.trust.is_pinned(fingerprint) }
    pub fn nearby_permissions(&self, fingerprint: [u8;32]) -> bool { self.discovered.read().expect("discovered lock poisoned").contains(&fingerprint) }
    pub fn clear_nearby_permissions(&self) { self.discovered.write().expect("discovered lock poisoned").clear(); }
    pub fn pin(&self, fingerprint: [u8; 32]) { self.trust.add(fingerprint); }
    pub fn pairing_for(&self, fingerprint: [u8; 32]) -> Option<std::sync::Arc<RpcConnection>> { self.pairing_connections.lock().expect("pairing connections lock poisoned").iter().find(|rpc|rpc.peer_fingerprint()==Some(fingerprint)).cloned() }

    /// Bind an owner decision to the original socket. A redial with the same fingerprint cannot inherit it.
    pub fn approve_nearby(&self, rpc: &Arc<RpcConnection>) -> Result<(), crate::protocol::LinkError> {
        let peer = rpc.peer_fingerprint().ok_or_else(|| crate::protocol::LinkError::new(crate::protocol::ErrorCode::NotLinked, "The nearby request has no verified peer"))?;
        let mut approvals = self.approved_nearby.lock().expect("nearby approval lock poisoned");
        if approvals.contains_key(&(peer,Arc::as_ptr(rpc) as usize)) { return Err(crate::protocol::LinkError::new(crate::protocol::ErrorCode::Conflict, "The peer already has a nearby decision")); }
        rpc.approve_nearby(peer)?;
        approvals.insert((peer,Arc::as_ptr(rpc) as usize), rpc.clone());
        Ok(())
    }

    /// Install only the actual original socket holding one owner-approved request.
    pub fn promote_nearby(self: &Arc<Self>, rpc: &Arc<RpcConnection>) -> Result<(), crate::protocol::LinkError> {
        let peer = rpc.peer_fingerprint().ok_or_else(|| crate::protocol::LinkError::new(crate::protocol::ErrorCode::NotLinked, "The nearby request has no verified peer"))?;
        let approved = {
            let mut approvals=self.approved_nearby.lock().expect("nearby approval lock poisoned");
            let matches=approvals.get(&(peer,Arc::as_ptr(rpc) as usize)).is_some_and(|approved|Arc::ptr_eq(approved,rpc));
            if matches { approvals.remove(&(peer,Arc::as_ptr(rpc) as usize)) } else { None }
        };
        let Some(_) = approved else {return Err(crate::protocol::LinkError::new(crate::protocol::ErrorCode::NotLinked, "This socket is not the approved original socket"))};
        rpc.promote_nearby(peer)?;
        self.pairing_connections.lock().expect("pairing connections lock poisoned").retain(|existing|!Arc::ptr_eq(existing,rpc));
        self.trust.add(peer);
        let id=Fingerprint(peer).to_hex();
        let generation={
            let mut live=self.live.lock().expect("link live lock poisoned");
            let generation=self.next_generation.fetch_add(1,std::sync::atomic::Ordering::Relaxed);
            if live.get(&id).is_some_and(|installed|!installed.rpc.is_closed() && !Arc::ptr_eq(&installed.rpc,rpc)) {return Err(crate::protocol::LinkError::new(crate::protocol::ErrorCode::Conflict,"A different live socket already carries this peer"))}
            live.insert(id.clone(),Installed{rpc:rpc.clone(),generation,direction:keep_direction(self.fingerprint,peer)});
            generation
        };
        let direction=keep_direction(self.fingerprint,peer);
        let _=self.listeners.send(Presence{computer_id:id.clone(),state:PresenceState::Online,direction});
        let this=self.clone();let watched=rpc.clone();
        tokio::spawn(async move{this.watch_closed(watched,id,generation,direction).await;});
        Ok(())
    }
    pub fn retire_nearby(&self, rpc:&Arc<RpcConnection>) {
        if let Some(peer)=rpc.peer_fingerprint() { if self.approved_nearby.lock().expect("nearby approval lock poisoned").get(&(peer,Arc::as_ptr(rpc) as usize)).is_some() {self.approved_nearby.lock().expect("nearby approval lock poisoned").remove(&(peer,Arc::as_ptr(rpc) as usize));} }
    }
    /// Cancel forgotten owner decisions when their window closes; live promoted sockets remain in `live`.
    pub fn retire_nearby_requests(&self) {
        self.approved_nearby.lock().expect("nearby approval lock poisoned").clear();
        for rpc in self.pairing_connections.lock().expect("pairing connections lock poisoned").iter() { rpc.close(CloseReason::Closed); }
        self.clear_nearby_permissions();
    }

    /// An explicit pairing connection stays pair-only even when the other side is already pinned.
    /// The ordinary pinned dialer never uses it, so an unpinned stranger cannot claim an existing computer's identity.
    pub async fn dial_discovery(self: &Arc<Self>, address: SocketAddr) -> Result<(Arc<RpcConnection>, [u8; 32]), ManagerError> {
        let (rpc, fingerprint)=self.dial_discovery_probe(address).await?;
        self.discovered.write().expect("discovered lock poisoned").insert(fingerprint);
        Ok((rpc,fingerprint))
    }

    async fn dial_discovery_probe(self: &Arc<Self>, address: SocketAddr) -> Result<(Arc<RpcConnection>, [u8; 32]), ManagerError> {
        let stream=timeout(self.config.handshake_deadline,TcpStream::connect(address)).await.map_err(|_|ManagerError::Io(io::ErrorKind::TimedOut.into()))??;
        stream.set_nodelay(true)?;
        let config=tls::nearby_client_config_for_manager(self.certificate.clone(),self.trust.clone());
        let name=tokio_rustls::rustls::pki_types::ServerName::try_from("awui-link").map_err(|_|ManagerError::Config("invalid fixed link SNI".into()))?;
        let stream=timeout(self.config.handshake_deadline,tokio_rustls::TlsConnector::from(config).connect(name,stream)).await.map_err(|_|ManagerError::Io(io::ErrorKind::TimedOut.into()))??;
        let (_,connection)=stream.get_ref();
        if connection.alpn_protocol()!=Some(ALPN) {return Err(ManagerError::WrongProtocol)}
        let certificate=connection.peer_certificates().and_then(|chain|chain.first()).ok_or(TlsError::MissingIdentity)?;
        let fingerprint=tls::certificate_fingerprint(certificate).ok_or(TlsError::MissingIdentity)?;
        let key=tls::redeem_key_before_rpc(connection,self.fingerprint,fingerprint.0)?;
        let rpc=self.install_with_key(tokio_rustls::TlsStream::Client(stream),fingerprint.0,Trust::Pairing,Direction::Dial,key).ok_or(ManagerError::Superseded)?;
        Ok((rpc,fingerprint.0))
    }

    pub async fn dial_pairing(self: &Arc<Self>, address: SocketAddr) -> Result<(Arc<RpcConnection>, [u8; 32]), ManagerError> {
        if !self.pairing_window().is_open() { return Err(ManagerError::Config("an owner-initiated linking redemption must open pairing before dialing".into())); }
        self.discovered.write().expect("discovered lock poisoned").clear();
        let rpc = self.dial(address, Trust::Pairing).await?;
        let fingerprint = rpc.peer_fingerprint();
        let fingerprint = fingerprint.ok_or_else(|| ManagerError::Config("paired connection has no authenticated peer identity".into()))?;
        Ok((rpc, fingerprint))
    }

    pub async fn dial_once(self: &Arc<Self>, address: SocketAddr) -> Result<Arc<RpcConnection>, ManagerError> {
        if let Some(computer) = self.computers.lock().expect("link computers lock poisoned").values().find(|computer|computer.addresses.contains(&address)).cloned()
            && keep_direction(self.fingerprint, computer.pin().unwrap_or(self.fingerprint)) == Direction::Accept
        {
            self.explicit_dials.lock().expect("link explicit dials lock poisoned").insert(computer.id.clone());
        }
        self.dial(address, Trust::Pinned).await
    }

    pub async fn dial(self: &Arc<Self>, address: SocketAddr, trust: Trust) -> Result<Arc<RpcConnection>, ManagerError> {
        if *self.stopping.borrow() { return Err(ManagerError::Stopped); }
        if trust == Trust::Pairing && !self.pairing_window().is_open() { return Err(ManagerError::Config("pairing requires an owner-initiated redemption".into())); }
        if trust == Trust::Pinned
            && let Some(computer) = self.computers.lock().expect("link computers lock poisoned").values().find(|computer| computer.addresses.contains(&address)).cloned()
                && let Some(rpc) = self.connection(&computer.id) { return Ok(rpc); }
        let stream = timeout(self.config.handshake_deadline, TcpStream::connect(address)).await.map_err(|_| ManagerError::Io(io::ErrorKind::TimedOut.into()))??;
        stream.set_nodelay(true)?;
        let config = tls::client_config_for_manager(self.certificate.clone(), self.trust.clone())?;
        let name = tokio_rustls::rustls::pki_types::ServerName::try_from("awui-link").map_err(|_| ManagerError::Config("invalid fixed link SNI".into()))?;
        let stream = timeout(self.config.handshake_deadline, tokio_rustls::TlsConnector::from(config).connect(name, stream)).await.map_err(|_| ManagerError::Io(io::ErrorKind::TimedOut.into()))??;
        let (_, connection) = stream.get_ref();
        if connection.alpn_protocol() != Some(ALPN) { return Err(ManagerError::WrongProtocol); }
        let (fingerprint, actual) = {
            let certificate = connection.peer_certificates().and_then(|chain| chain.first()).ok_or(TlsError::MissingIdentity)?;
            self.trust.authenticate_now(certificate).map_err(|_| TlsError::IdentityRejected)?
        };
        let key = tls::redeem_key_before_rpc(connection, self.fingerprint, fingerprint.0)?;
        // The verifier uses a shared pairing flag, but ordinary reconnects must still require an actual pin.
        if trust == Trust::Pinned && actual != PeerTrust::Pinned { return Err(TlsError::IdentityRejected.into()); }
        let socket = self.install_with_key(tokio_rustls::TlsStream::Client(stream), fingerprint.0, trust, Direction::Dial, key).ok_or(ManagerError::Superseded)?;
        // A preferred peer's accepted socket may supersede this dial before its response.
        // Return that winner, not the now-closed socket this call happened to create.
        if trust == Trust::Pinned {
            return self.connection(&fingerprint.to_hex()).ok_or(ManagerError::Superseded);
        }
        Ok(socket)
    }

    pub async fn listen(self: &Arc<Self>, address: SocketAddr) -> Result<SocketAddr, ManagerError> {
        self.listener_stopping.send_replace(false);
        let mut existing = self.listener.lock().await;
        if existing.is_some() { return Err(ManagerError::AlreadyListening); }
        let listener = TcpListener::bind(address).await?;
        let address = listener.local_addr()?;
        *self.address.lock().expect("link address lock poisoned") = Some(address);
        *existing = Some(listener);
        drop(existing);
        let this = self.clone();
        self.tasks.lock().await.spawn(async move { this.accept_loop().await; });
        Ok(address)
    }

    async fn listener_stopping_wait(&self) { let mut state = self.listener_stopping.subscribe(); while !*state.borrow() { if state.changed().await.is_err() { return; } } }

    async fn accept_loop(self: Arc<Self>) {
        loop {
            let accepted = {
                let mut listener = self.listener.lock().await;
                let Some(listener) = listener.as_mut() else { return; };
                tokio::select! {
                    incoming = listener.accept() => incoming,
                    _ = self.listener_stopping_wait() => return,
                }
            };
            let Ok((stream, address)) = accepted else { return; };
            if *self.stopping.borrow() { return; }
            let Ok(permit) = self.preparation.clone().try_acquire_owned() else { continue; };
            if !self.admit(address.ip()) { continue; }
            let this = self.clone();
            self.tasks.lock().await.spawn(async move { this.accept_one(stream, address, permit).await; });
        }
    }

    fn admit(&self, ip: IpAddr) -> bool {
        let now = Instant::now();
        let mut admissions = self.admissions.lock().expect("link admissions lock poisoned");
        let expired = admissions.get(&ip).is_some_and(|record| record.preparing == 0 && record.attempts.front().is_some_and(|then| then.elapsed() > self.config.rate_window));
        if expired { admissions.remove(&ip); }
        let record = admissions.entry(ip).or_insert_with(|| Admission { attempts: VecDeque::new(), preparing: 0 });
        while record.attempts.front().is_some_and(|then| then.elapsed() > self.config.rate_window) { record.attempts.pop_front(); }
        if record.preparing >= self.config.max_connections_per_ip || record.attempts.len() >= self.config.max_handshakes_per_ip { return false; }
        record.attempts.push_back(now);
        record.preparing += 1;
        true
    }

    async fn accept_one(self: Arc<Self>, socket: TcpStream, address: SocketAddr, _permit: tokio::sync::OwnedSemaphorePermit) {
        socket.set_nodelay(true).ok();
        let config = tls::server_config_for_manager(self.certificate.clone(), self.trust.clone());
        let Ok(config) = config else { self.release_preparation(address.ip()); return; };
        let stream = timeout(self.config.handshake_deadline, tokio_rustls::TlsAcceptor::from(config).accept(socket)).await;
        self.release_preparation(address.ip());
        let stream = match stream {
            Err(error) => { eprintln!("awui-link: accept handshake failed after deadline: {error}"); return; }
            Ok(Err(error)) => { eprintln!("awui-link: accept handshake failed: {error}"); return; }
            Ok(Ok(stream)) => stream,
        };
        let (_, connection) = stream.get_ref();
        if connection.alpn_protocol() != Some(ALPN) { eprintln!("awui-link: accepted peer negotiated the wrong ALPN"); return; }
        let Some(certificate) = connection.peer_certificates().and_then(|chain| chain.first()) else { return; };
        let (fingerprint, trust) = match self.trust.authenticate_now(certificate) { Ok(authenticated) => authenticated, Err(error) => { eprintln!("awui-link: accepted peer identity refused: {error}"); return; } };
        let key = match tls::redeem_key_before_rpc(connection, self.fingerprint, fingerprint.0) { Ok(key) => key, Err(error) => { eprintln!("awui-link: accepted channel could not derive a redemption key: {error}"); return; } };
        if *self.stopping.borrow() { return; }
        let mode = match trust { PeerTrust::Pinned => Trust::Pinned, PeerTrust::Pairing => Trust::Pairing };
        self.install_with_key(tokio_rustls::TlsStream::Server(stream), fingerprint.0, mode, Direction::Accept, key);
    }

    fn release_preparation(&self, ip: IpAddr) {
        let mut admissions = self.admissions.lock().expect("link admissions lock poisoned");
        if let Some(record) = admissions.get_mut(&ip) { record.preparing = record.preparing.saturating_sub(1); }
    }

    pub async fn start(self: &Arc<Self>) {
        for computer in self.computers.lock().expect("link computers lock poisoned").values().filter(|computer|!computer.addresses.is_empty()).cloned().collect::<Vec<_>>() { self.schedule(computer); }
    }

    /// Dial one computer now, because its owner here asked for it back; the usual schedule takes over from there.
    pub fn reconnect(self: &Arc<Self>, id: &str) {
        let Some(computer) = self.computers.lock().expect("link computers lock poisoned").get(id).filter(|computer| !computer.addresses.is_empty()).cloned() else { return; };
        self.explicit_dials.lock().expect("link explicit dials lock poisoned").insert(computer.id.clone());
        self.schedule(computer);
    }

    fn schedule(self: &Arc<Self>, computer: Computer) {
        if self.is_online(&computer.id) || self.reconnect_tasks.lock().expect("link reconnect lock poisoned").contains_key(&computer.id) { return; }
        let Some(remote) = computer.pin() else { return; };
        // The peer whose dial would be kept goes first. This side still dials after it: only the computer that
        // redeemed a code knows an address, and when that is this one, waiting for the other is waiting for good.
        let first = keep_direction(self.fingerprint, remote) == Direction::Dial
            || self.explicit_dials.lock().expect("link explicit dials lock poisoned").contains(&computer.id);
        let head_start = if first { Duration::ZERO } else { self.config.reconnect.maximum };
        let this = self.clone();
        let id = computer.id.clone();
        let task = tokio::spawn(async move { tokio::time::sleep(head_start).await; this.reconnect_loop(computer).await; });
        self.reconnect_tasks.lock().expect("link reconnect lock poisoned").insert(id, task);
    }

    async fn reconnect_loop(self: Arc<Self>, computer: Computer) {
        let mut failures = 0_u32;
        loop {
            if *self.stopping.borrow() || self.is_online(&computer.id) { break; }
            let mut linked = false;
            for address in &computer.addresses {
                if *self.stopping.borrow() { break; }
                match self.dial_once(*address).await {
                    Ok(_) => { linked = true; break; }
                    // If the peer kept the same lower-fingerprint dial, this side is already online over that transport.
                    Err(ManagerError::Superseded) if self.is_online(&computer.id) => { linked = true; break; }
                    Err(_) => {}
                }
            }
            if linked { break; }
            let multiplier = 1_u32 << failures.min(4);
            failures = failures.saturating_add(1);
            let duration = self.config.reconnect.initial.saturating_mul(multiplier).min(self.config.reconnect.maximum);
            tokio::time::sleep(duration).await;
        }
        self.reconnect_tasks.lock().expect("link reconnect lock poisoned").remove(&computer.id);
    }

    fn install_with_key(self: &Arc<Self>, stream: tokio_rustls::TlsStream<TcpStream>, fingerprint: [u8; 32], trust: Trust, direction: Direction, redeem_key: [u8; 32]) -> Option<Arc<RpcConnection>> {
        let fingerprint = Fingerprint(fingerprint);
        if fingerprint.0 == self.fingerprint { return None; }
        if trust == Trust::Pinned && !self.trust.is_pinned(fingerprint.0) { return None; }
        // An owner-initiated pairing redemption establishes state before the first pinned dial.
        // Preferred-direction resolution applies only to an already established connection.
        if *self.stopping.borrow() { return None; }
        // Pairing sessions are deliberately not installed as pinned computers, even when a pin exists.
        if trust == Trust::Pairing {
            let rpc=RpcConnection::start_peer(stream, self.host.clone(), self.rpc_config(trust, redeem_key).with_peer(fingerprint.0));
            return self.watch_pairing(rpc.clone()).then_some(rpc);
        }
        // A preferred incoming dial supersedes a losing dial that this peer already published.
        // The dialer stops its own losing connection when the preferred one appears.
        let (generation, previous, rpc) = {
            let mut live = self.live.lock().expect("link live lock poisoned");
            // stop() sets its flag before it drains this map. Re-checking under the lock means an
            // install either refuses here or is already in the map for that drain to close; a
            // handshake finishing during shutdown cannot leave an unowned transport live.
            if *self.stopping.borrow() { return None; }
            if live.get(&fingerprint.to_hex()).is_some_and(|entry| !entry.rpc.is_closed())
                && keep_direction(self.fingerprint, fingerprint.0) != direction { return None; }
            let generation = self.next_generation.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let rpc = RpcConnection::start_peer(stream, self.host.clone(), self.rpc_config(trust, redeem_key).with_peer(fingerprint.0));
            let previous = live.insert(fingerprint.to_hex(), Installed { rpc: rpc.clone(), generation, direction });
            (generation, previous, rpc)
        };
        // A replacement must not leave its manager falsely online until the losing socket's
        // asynchronous watcher runs. That would suppress reconnect with no usable transport.
        if let Some(previous) = previous {
            let _ = self.listeners.send(Presence { computer_id: fingerprint.to_hex(), state: PresenceState::Offline, direction });
            previous.rpc.close(CloseReason::Superseded);
        }
        let _ = self.listeners.send(Presence { computer_id: fingerprint.to_hex(), state: PresenceState::Online, direction });
        let this = self.clone();
        let id = fingerprint.to_hex();
        let watched = rpc.clone();
        tokio::spawn(async move { this.watch_closed(watched, id.clone(), generation, direction).await; });
        Some(rpc)
    }

    /// Returns false when shutdown won the race, so the caller never reports an unowned socket.
    fn watch_pairing(self:&Arc<Self>,rpc:Arc<RpcConnection>) -> bool {
        {
            let mut connections=self.pairing_connections.lock().expect("pairing connections lock poisoned");
            // stop() sets its flag before it closes pairing sockets; checking here (under the
            // same lock stop's cancellation uses) keeps a late pairing handshake from escaping it.
            if *self.stopping.borrow() { drop(connections); rpc.close(CloseReason::Closed); return false; }
            let dead=connections.drain(..).filter(|socket|socket.is_closed()).collect::<Vec<_>>();
            for socket in dead {self.retire_nearby(&socket);}
            connections.push(rpc.clone());
        }
        let connections=self.pairing_connections.clone();let approved=self.approved_nearby.clone();
        let mut closed=rpc.subscribe_closed();
        tokio::spawn(async move {
            let _=closed.changed().await;
            if let Some(peer)=rpc.peer_fingerprint() {approved.lock().expect("nearby approval lock poisoned").remove(&(peer,Arc::as_ptr(&rpc) as usize));}
            connections.lock().expect("pairing connections lock poisoned").retain(|existing|!existing.is_closed());
        });
        true
    }

    pub(crate) fn close_pairings_for(&self, fingerprint:[u8;32]) {
        let remaining={let mut connections=self.pairing_connections.lock().expect("pairing connections lock poisoned");let (remove,keep): (Vec<_>,Vec<_>)=connections.drain(..).partition(|rpc|rpc.peer_fingerprint()==Some(fingerprint));*connections=keep;remove};
        for rpc in remaining {rpc.close(CloseReason::Closed);}
    }

    fn rpc_config(&self, trust: Trust, redeem_key: [u8; 32]) -> RpcConfig {
        let discovered=self.discovered.clone();
        RpcConfig {
            trust,
            redeem_key: Some(redeem_key),
            redeem_audit: self.config.redeem_audit.clone(),
            intervals: RpcIntervals { ping: self.config.reconnect.ping, dead: self.config.reconnect.dead, read: self.config.reconnect.dead + Duration::from_secs(5), write: self.config.frame_deadline, unpinned_grace: self.config.reconnect.unpinned_grace },
            pairing_open: Arc::new({ let window = self.trust.pairing().clone(); move || window.is_open() }),
            nearby_peer: Arc::new(move |fp| discovered.read().expect("discovered lock poisoned").contains(&fp)),
            ..Default::default()
        }
    }

    async fn watch_closed(self: Arc<Self>, connection: Arc<RpcConnection>, id: String, generation: u64, direction: Direction) {
        // Capture the exact installed connection; a replacement cannot redirect this watcher onto itself.
        connection.closed().await;
        let current = {
            let mut live = self.live.lock().expect("link live lock poisoned");
            live.get(&id).is_some_and(|entry| entry.generation == generation).then(|| live.remove(&id))
        };
        if current.is_none() { return; }
        let _ = self.listeners.send(Presence { computer_id: id.clone(), state: PresenceState::Offline, direction });
        let was_superseded = connection.close_reason() == Some(CloseReason::Superseded);
        if !*self.stopping.borrow() && !was_superseded {
            let computer = self.computers.lock().expect("link computers lock poisoned").get(&id).cloned();
            if let Some(computer) = computer { self.schedule(computer); }
        }
    }

    /// Remove only a live transport; the pin and its automatic reconnect schedule remain intact.
    pub fn disconnect(&self, id: &str) {
        let rpc = self.connection(id);
        if let Some(rpc) = rpc { rpc.shutdown(); }
    }

    pub async fn stop_listener(&self) -> Option<SocketAddr> {
        let address = self.address();
        self.listener_stopping.send_replace(true);
        let listener = self.listener.lock().await.take();
        *self.address.lock().expect("link address lock poisoned") = None;
        listener.map(|listener|address.unwrap_or_else(||listener.local_addr().expect("listener address")))
    }

    pub async fn stop(self: &Arc<Self>) {
        if *self.stopping.borrow() { return; }
        // `send` fails without a receiver and leaves the value unchanged; every late handler
        // checks this flag, so publish it unconditionally.
        self.stopping.send_replace(true);
        self.listener_stopping.send_replace(true);
        let listener = self.listener.lock().await.take();
        drop(listener);
        *self.address.lock().expect("link address lock poisoned") = None;
        // Pairing transports are not in `live`; cancel them explicitly so no unauthenticated
        // socket and no half-approved nearby decision outlives the manager.
        self.retire_nearby_requests();
        // The accept loop holds its listener mutex during select. It must observe this flag before
        // draining the JoinSet, or shutdown would wait on a mutex it needs to leave the loop.
        for (_, task) in std::mem::take(&mut *self.reconnect_tasks.lock().expect("link reconnect lock poisoned")) { task.abort(); }
        let rpcs = { let mut entries = self.live.lock().expect("link live lock poisoned"); std::mem::take(&mut *entries).into_values().map(|entry| entry.rpc).collect::<Vec<_>>() };
        for rpc in &rpcs { rpc.shutdown(); }
        for rpc in rpcs { let _ = timeout(Duration::from_secs(2), rpc.closed()).await; }
        let mut tasks = self.tasks.lock().await;
        tasks.abort_all();
        while tasks.join_next().await.is_some() {}
    }
}

#[derive(Debug, Error)]
pub enum ManagerError {
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error(transparent)]
    Identity(#[from] crate::identity::IdentityError),
    #[error(transparent)]
    Certificate(#[from] crate::cert::CertError),
    #[error(transparent)]
    Tls(#[from] TlsError),
    #[error("link listener is already listening")]
    AlreadyListening,
    #[error("link manager is stopped")]
    Stopped,
    #[error("peer did not select awui-link/1")]
    WrongProtocol,
    #[error("lower-fingerprint transport won")]
    Superseded,
    #[error("{0}")]
    Config(String),
}

pub fn parse_fingerprint(text: &str) -> Option<[u8; 32]> {
    let mut fp = [0_u8; 32];
    if text.len() != 64 { return None; }
    for (index, byte) in fp.iter_mut().enumerate() { *byte = u8::from_str_radix(text.get(index * 2..index * 2 + 2)?, 16).ok()?; }
    Some(fp)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn duplicate_resolution_agrees_at_both_ends() {
        let a = [1; 32];
        let b = [2; 32];
        assert_eq!(keep_direction(a, b), Direction::Dial);
        assert_eq!(keep_direction(b, a), Direction::Accept);
        assert_eq!(keep_direction(a, a), Direction::Accept);
    }
}
