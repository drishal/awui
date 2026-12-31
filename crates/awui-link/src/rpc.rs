//! One framed link carries requests and push streams both ways, with one reader and one writer per socket.
//! Request ids are scoped by direction. A pending request owns its semaphore permit until its reply, cancellation, or shutdown.
//! Redemption sends a channel-bound proof rather than granting the host a raw secret parameter.
//! Keepalive pings bypass application capacity: ordinary work cannot make a healthy link look dead, and incoming frames always count as traffic.

use std::{collections::HashMap, future::Future, sync::{Arc, Mutex, atomic::{AtomicU64, Ordering}}, time::Duration};
use serde::{Serialize, de::DeserializeOwned};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use hmac::{Hmac, KeyInit, Mac};
use serde_json::Value;
use sha2::Sha256;
use subtle::ConstantTimeEq;
use thiserror::Error;
use tokio::{io::{AsyncRead, AsyncWrite, AsyncWriteExt, split}, sync::{Semaphore, mpsc, oneshot, watch}, task::JoinSet, time::{Instant, MissedTickBehavior, interval}};
use crate::{audit::AuditEvent, frame::{FrameError, FrameReader, write_frame}, pairing::LinkSecret, protocol::{Envelope, ErrorCode, LinkError, LinkMethod, LocalHost, MAX_CONCURRENT_STREAMS, MAX_REQUESTS_IN_FLIGHT}};

/// Local persistence and fixed failure details never include the candidate proof or secret.
pub type RedeemAudit = Arc<dyn Fn(AuditEvent) + Send + Sync>;

/// A parsed candidate plus its channel keying material; only the verifier and peer identity are exposed.
pub struct RedeemChannel {
    rpc: Arc<RpcConnection>,
    request: crate::protocol::LinkRedeem,
    peer: [u8; 32],
}
impl RedeemChannel {
    pub fn matches(&self, secret: &LinkSecret) -> bool {
        self.rpc.redeem_key.is_some_and(|key| proof_matches(&proof_for(secret, &key), &self.request.proof))
    }
    pub fn peer(&self) -> [u8; 32] { self.peer }
}

fn hmac(key: &[u8], message: &[u8]) -> Hmac<Sha256> {
    let mut mac = Hmac::<Sha256>::new_from_slice(key).expect("HMAC accepts any key length");
    mac.update(message);
    mac
}

/// The 32-byte HMAC output is compared at once; the request type never carries raw linking-code bytes.
pub(crate) fn proof_for(secret: &LinkSecret, key: &[u8; 32]) -> [u8; 32] { hmac(secret.proof_bytes(), key).finalize().into_bytes().into() }
fn proof_matches(expected: &[u8; 32], candidate: &str) -> bool {
    candidate.len() == 44 && STANDARD.decode(candidate).is_ok_and(|candidate| bool::from(expected.ct_eq(candidate.as_slice())))
}



#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trust { Pinned, Pairing }

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NearbyState { Pending, Approved, Pinned, Retired }

/// Later target packages inject this small JSON service boundary; no HTTP or harness types cross it.
pub trait Host: Send + Sync + 'static {
    fn call(&self, method: LinkMethod, params: Value) -> std::pin::Pin<Box<dyn Future<Output=Result<Value, LinkError>> + Send + '_>>;
}

/// The target's request-level view of a TLS-authenticated caller. The default method keeps L1 hosts source-compatible.
pub trait PeerHost: Send + Sync + 'static {
    fn call(&self, peer: [u8; 32], method: LinkMethod, params: Value) -> std::pin::Pin<Box<dyn Future<Output=Result<Value, LinkError>> + Send + '_>>;
    fn call_id(&self, peer:[u8;32], method:LinkMethod, params:Value, _id:u64) -> std::pin::Pin<Box<dyn Future<Output=Result<Value,LinkError>>+Send+'_>> {
        self.call(peer, method, params)
    }
    /// Pairing redemption only: the host holds the code secret and decides how to expose its pairing state.
    /// Ordinary dispatch never receives channel keying material; the default keeps unsupported hosts explicit.
    fn redeem(&self, _channel: RedeemChannel) -> std::pin::Pin<Box<dyn Future<Output=Result<Value, LinkError>> + Send + '_>> {
        Box::pin(async { Err(LinkError::new(ErrorCode::Unsupported, "link redemption is not implemented by this host")) })
    }
    /// L4 opens this after `session.attach` so the target, not a second writer, owns the replay and live frames.
    fn attach_chat(&self, _peer: [u8; 32], _session_id: String, _after_seq: Option<u64>, _stream:Option<String>, _rpc: Arc<RpcConnection>) -> std::pin::Pin<Box<dyn Future<Output=Result<Value, LinkError>> + Send + '_>> {
        Box::pin(async { Err(LinkError::new(ErrorCode::Unsupported, "live chat attachment is not implemented by this host")) })
    }
    fn attach_task(&self,_peer:[u8;32],_task_id:String,_after_seq:Option<u64>,_stream:Option<String>,_rpc:Arc<RpcConnection>)->std::pin::Pin<Box<dyn Future<Output=Result<Value,LinkError>>+Send+'_>> {
        Box::pin(async { Err(LinkError::new(ErrorCode::Unsupported,"live task attachment is not implemented by this host")) })
    }
    /// The subscription receiver's owner forwards projected metadata only, bounded by the RPC queues.
    fn subscribe_overview(&self, _peer: [u8; 32], _rpc: Arc<RpcConnection>) -> std::pin::Pin<Box<dyn Future<Output=Result<Value, LinkError>> + Send + '_>> {
        Box::pin(async { Err(LinkError::new(ErrorCode::Unsupported, "live overview subscription is not implemented by this host")) })
    }
    fn nearby_request(&self, _peer:[u8;32], _params:Value, _rpc:Arc<RpcConnection>)->std::pin::Pin<Box<dyn Future<Output=Result<Value,LinkError>>+Send+'_>> {
        Box::pin(async{Err(LinkError::new(ErrorCode::Unsupported,"nearby requests are not implemented by this target"))})
    }
    fn supports_nearby(&self)->bool {false}
    fn nearby_decision(&self,_peer:[u8;32],_request:crate::protocol::LinkApprovalsRequest)->std::pin::Pin<Box<dyn Future<Output=Result<Value,LinkError>>+Send+'_>>{
        Box::pin(async{Err(LinkError::new(ErrorCode::Unsupported,"nearby decisions are not implemented by this requester"))})
    }
}

struct FixedPeerHost(Arc<dyn Host>);
impl PeerHost for FixedPeerHost {
    fn call(&self, _peer: [u8; 32], method: LinkMethod, params: Value) -> std::pin::Pin<Box<dyn Future<Output=Result<Value, LinkError>> + Send + '_>> { self.0.call(method, params) }
}

/// L1 implements the transport only. Unknown wire names fail before this handler is called.
pub struct UnsupportedHost;
impl Host for UnsupportedHost {
    fn call(&self, _method: LinkMethod, _params: Value) -> std::pin::Pin<Box<dyn Future<Output=Result<Value, LinkError>> + Send>> {
        Box::pin(async { Err(LinkError::new(ErrorCode::Unsupported, "link methods are not implemented yet")) })
    }
}

pub struct LocalHostAdapter(pub Arc<dyn LocalHost>);
impl Host for LocalHostAdapter {
    fn call(&self, method: LinkMethod, params: Value) -> std::pin::Pin<Box<dyn Future<Output=Result<Value, LinkError>> + Send>> {
        let host = self.0.clone();
        Box::pin(async move { dispatch(host.as_ref(), method, params).await })
    }
}

#[derive(Debug, Error)]
pub enum RpcError {
    #[error("link disconnected")]
    Closed,
    #[error("too many requests in flight")]
    Busy,
    #[error(transparent)]
    Link(#[from] LinkError),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CloseReason { PeerClosed, Io(String), Deadline, Closed, Superseded }

#[derive(Debug, Clone, Copy)]
pub struct RpcIntervals { pub read: Duration, pub write: Duration, pub ping: Duration, pub dead: Duration, pub unpinned_grace: Duration }
impl Default for RpcIntervals {
    fn default() -> Self { Self { read: Duration::from_secs(65), write: Duration::from_secs(10), ping: Duration::from_secs(20), dead: Duration::from_secs(60), unpinned_grace: Duration::from_secs(60) } }
}

#[derive(Debug, Clone, Copy)]
pub struct RpcBounds { pub in_flight: usize, pub streams: usize }
impl Default for RpcBounds { fn default() -> Self { Self { in_flight: MAX_REQUESTS_IN_FLIGHT, streams: MAX_CONCURRENT_STREAMS } } }


#[derive(Clone)]
pub struct RpcConfig {
    pub intervals: RpcIntervals,
    pub bounds: RpcBounds,
    pub trust: Trust,
    pub pairing_open: Arc<dyn Fn() -> bool + Send + Sync>,
    pub nearby_peer: Arc<dyn Fn([u8;32]) -> bool + Send + Sync>,
    /// Set only after the peer certificate's SPKI fingerprint has been verified.
    pub peer: Option<[u8; 32]>,
    /// Set at TLS establishment; the callback sees fingerprint/outcome only.
    pub redeem_key: Option<[u8; 32]>,
    pub redeem_audit: Option<RedeemAudit>,
}
impl std::fmt::Debug for RpcConfig {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.debug_struct("RpcConfig").field("intervals", &self.intervals).field("bounds", &self.bounds).field("trust", &self.trust).finish_non_exhaustive()
    }
}
impl Default for RpcConfig {
    fn default() -> Self { Self { intervals: RpcIntervals::default(), bounds: RpcBounds::default(), trust: Trust::Pinned, pairing_open: Arc::new(|| false), nearby_peer: Arc::new(|_| false), peer: None, redeem_key: None, redeem_audit: None } }
}
impl RpcConfig {
    pub fn with_peer(mut self, peer: [u8; 32]) -> Self { self.peer = Some(peer); self }
}

struct Outbound {
    reply: Option<oneshot::Sender<Result<Value, LinkError>>>,
    _permit: tokio::sync::OwnedSemaphorePermit,
}
struct Finished { id: u64, result: Result<Value, LinkError> }

    /// Cancellation must be armed before serialization can fail or the writer can stop accepting work.
struct RequestGuard { id: u64, connection: Arc<RpcConnection>, armed: bool }
impl Drop for RequestGuard {
    fn drop(&mut self) { if self.armed { self.connection.cancel(self.id); } }
}

type PushReceivers = HashMap<String, Vec<mpsc::Sender<(u64, Value)>>>;

pub struct RpcConnection {
    next_id: AtomicU64,
    pending: Mutex<HashMap<u64, Outbound>>,
    incoming: Mutex<HashMap<u64, tokio::task::AbortHandle>>,
    write_tx: mpsc::Sender<Envelope>,
    done_tx: mpsc::UnboundedSender<Finished>,
    close_tx: mpsc::UnboundedSender<CloseReason>,
    /// Written with `send_replace`: `send` drops the value while nobody is subscribed, and a link that died before
    /// its first subscriber would then read as open for good.
    closed: watch::Sender<Option<CloseReason>>,
    activity: Mutex<Instant>,
    bounds: RpcBounds,
    trust: Trust,
    nearby: Mutex<NearbyState>,
    pairing_open: Arc<dyn Fn() -> bool + Send + Sync>,
    nearby_peer: Arc<dyn Fn([u8;32]) -> bool + Send + Sync>,
    outgoing_permits: Arc<Semaphore>,
    pending_ping: AtomicU64,
    streams: Mutex<HashMap<String, usize>>,
    subscriptions: Mutex<PushReceivers>,
    writer: Mutex<Option<tokio::task::AbortHandle>>,
    peer_fingerprint: Option<[u8; 32]>,
    redeem_key: Option<[u8; 32]>,
    redeem_audit: Option<RedeemAudit>,
}

impl NearbyState {
    fn pairing(self) -> bool { self != Self::Pinned && self != Self::Retired }
}

impl RpcConnection {
    pub fn start<T: AsyncRead + AsyncWrite + Unpin + Send + 'static>(stream: T, host: Arc<dyn Host>, config: RpcConfig) -> Arc<Self> { Self::start_peer(stream, Arc::new(FixedPeerHost(host)), config) }

    pub fn start_peer<T: AsyncRead + AsyncWrite + Unpin + Send + 'static>(stream: T, host: Arc<dyn PeerHost>, config: RpcConfig) -> Arc<Self> {
        let (write_tx, write_rx) = mpsc::channel((config.bounds.in_flight + 1) * 2);
        let (done_tx, done_rx) = mpsc::unbounded_channel();
        let (close_tx, close_rx) = mpsc::unbounded_channel();
        let (closed, _) = watch::channel(None);
        let connection = Arc::new(Self {
            next_id: AtomicU64::new(1), pending: Mutex::new(HashMap::new()), incoming: Mutex::new(HashMap::new()),
            write_tx, done_tx, close_tx, closed, activity: Mutex::new(Instant::now()), bounds: config.bounds, trust: config.trust, nearby: Mutex::new(NearbyState::Pending),
            pairing_open: config.pairing_open.clone(), nearby_peer: config.nearby_peer.clone(), outgoing_permits: Arc::new(Semaphore::new(config.bounds.in_flight)), pending_ping: AtomicU64::new(0),
            peer_fingerprint: config.peer, redeem_key: config.redeem_key, redeem_audit: config.redeem_audit.clone(),
            streams: Mutex::new(HashMap::new()), subscriptions: Mutex::new(HashMap::new()), writer: Mutex::new(None),
        });
        let (reader, writer) = split(stream);
        let task = tokio::spawn(connection.clone().writer(writer, write_rx, config.intervals.write));
        *connection.writer.lock().expect("rpc writer lock poisoned") = Some(task.abort_handle());
        tokio::spawn(connection.clone().reader(reader, host, config, done_rx, close_rx));
        connection
    }

    pub async fn request<P: Serialize>(self: &Arc<Self>, method: LinkMethod, params: &P) -> Result<Value, RpcError> {
        self.request_value(method, serde_json::to_value(params)?).await
    }

    pub async fn request_typed<P: Serialize, R: DeserializeOwned>(self: &Arc<Self>, method: LinkMethod, params: &P) -> Result<R, RpcError> {
        Ok(serde_json::from_value(self.request(method, params).await?)?)
    }

    pub async fn request_value(self: &Arc<Self>, method: LinkMethod, params: Value) -> Result<Value, RpcError> {
        if self.is_closed() { return Err(RpcError::Closed); }
        let permit = self.outgoing_permits.clone().try_acquire_owned().map_err(|_| RpcError::Busy)?;
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (reply, receiver) = oneshot::channel();
        self.pending.lock().expect("rpc pending lock poisoned").insert(id, Outbound { reply: Some(reply), _permit: permit });
        let mut guard = RequestGuard { id, connection: self.clone(), armed: true };
        let m = serde_json::to_value(method).and_then(serde_json::from_value::<String>)?;
        if !self.send(Envelope::Request { id, m, p: params }).await {
            self.pending.lock().expect("rpc pending lock poisoned").remove(&id);
            guard.armed = false;
            return Err(RpcError::Closed);
        }
        let result = receiver.await.map_err(|_| RpcError::Closed)?;
        guard.armed = false;
        result.map_err(RpcError::Link)
    }

    pub fn cancel(&self, id: u64) {
        if self.pending.lock().expect("rpc pending lock poisoned").remove(&id).is_some()
            && self.write_tx.try_send(Envelope::Cancel { id }).is_err() { self.close(CloseReason::Closed); }
    }

    pub fn open_stream(self: &Arc<Self>, stream: String) -> Result<PushStream, RpcError> {
        let mut streams = self.streams.lock().expect("rpc streams lock poisoned");
        if !streams.contains_key(&stream) && streams.len() >= self.bounds.streams { return Err(RpcError::Busy); }
        *streams.entry(stream.clone()).or_default() += 1;
        drop(streams);
        Ok(PushStream { connection: self.clone(), stream })
    }

    /// Reject locally oversized pushes before they reach the writer and kill the whole link.
    pub fn validate_push(stream:&str,seq:u64,payload:&Value)->Result<(),LinkError>{
        let envelope=Envelope::Push{s:stream.to_string(),seq,p:payload.clone()};
        let bytes=serde_json::to_vec(&envelope).map_err(|error|LinkError::new(ErrorCode::ParseError,error.to_string()))?;
        if bytes.len()>crate::protocol::MAX_FRAME_BYTES{return Err(LinkError::new(ErrorCode::Limit,"Push frame exceeds its bound"));}
        Ok(())
    }

    pub async fn push(&self, stream: String, seq: u64, payload: Value) -> Result<(), RpcError> {
        if !self.streams.lock().expect("rpc streams lock poisoned").contains_key(&stream) {
            return Err(LinkError::new(ErrorCode::NotFound, "stream is not open").into());
        }
        Self::validate_push(&stream,seq,&payload)?;
        if self.send(Envelope::Push { s: stream, seq, p: payload }).await { Ok(()) } else { Err(RpcError::Closed) }
    }

    /// Backpressure closes only the lagging subscription so its owner can replay projected history.
    /// Keeping the receiver alive after a dropped delta would silently corrupt the ordered stream.
    pub fn subscribe(&self, stream: &str) -> mpsc::Receiver<(u64, Value)> {
        let (sender, receiver) = mpsc::channel(256);
        self.subscriptions.lock().expect("rpc subscriptions lock poisoned").entry(stream.to_owned()).or_default().push(sender);
        receiver
    }

    pub fn close(&self, reason: CloseReason) {
        if self.close_reason().is_none() { self.retire_if_pairing(); self.closed.send_replace(Some(reason.clone())); }
        let _ = self.close_tx.send(reason);
    }
    pub fn peer_fingerprint(&self) -> Option<[u8; 32]> { self.peer_fingerprint }
    pub fn redeem_proof(&self, secret: &LinkSecret) -> Result<crate::protocol::LinkRedeem, LinkError> {
        let key = self.redeem_key.ok_or_else(|| LinkError::new(ErrorCode::Unsupported, "this channel cannot bind a linking redemption"))?;
        Ok(crate::protocol::LinkRedeem { proof: STANDARD.encode(proof_for(secret, &key)) })
    }
    fn nearby_mode(&self) -> NearbyState { if self.trust == Trust::Pinned { NearbyState::Pinned } else { *self.nearby.lock().expect("nearby state lock poisoned") } }
    /// Owner approval is not discovery. It authorizes this exact socket, once, while its window is open.
    pub fn approve_nearby(&self, peer: [u8; 32]) -> Result<(), LinkError> {
        let mut state = self.nearby.lock().expect("nearby state lock poisoned");
        if self.trust != Trust::Pairing || self.peer_fingerprint != Some(peer) || self.is_closed() || !(self.pairing_open)() || *state != NearbyState::Pending { return Err(LinkError::new(ErrorCode::NotLinked, "This pairing request cannot be approved")); }
        *state = NearbyState::Approved;
        Ok(())
    }
    /// No window permission is needed after the one-shot owner decision has completed promotion.
    pub fn promote_nearby(&self, peer: [u8; 32]) -> Result<(), LinkError> {
        let mut state = self.nearby.lock().expect("nearby state lock poisoned");
        if self.trust != Trust::Pairing || self.peer_fingerprint != Some(peer) || self.is_closed() || !(self.pairing_open)() || *state != NearbyState::Approved { return Err(LinkError::new(ErrorCode::NotLinked, "The approved pairing socket cannot be promoted")); }
        *state = NearbyState::Pinned;
        Ok(())
    }
    /// Closing an approved socket must never revoke its installed pinned transport record.
    fn retire_if_pairing(&self) {
        if self.trust == Trust::Pairing && self.nearby_mode() == NearbyState::Pending { *self.nearby.lock().expect("nearby state lock poisoned") = NearbyState::Retired; }
    }
    /// `link.request.reply/decision` work only on a discovered requester's original socket.
    pub fn permits_decision(&self)->bool {self.nearby_mode()==NearbyState::Pending&&self.peer_fingerprint.is_some_and(|fp|(self.nearby_peer)(fp))}
    pub fn discovery_connection(&self)->bool {self.nearby_mode()==NearbyState::Pending&&self.peer_fingerprint.is_some_and(|fp|(self.nearby_peer)(fp))}
    pub fn close_reason(&self) -> Option<CloseReason> { self.closed.borrow().clone() }
    pub fn is_closed(&self) -> bool { self.closed.borrow().is_some() }
    pub fn subscribe_closed(&self) -> watch::Receiver<Option<CloseReason>> { self.closed.subscribe() }
    pub async fn closed(&self) -> CloseReason {
        let mut receiver = self.subscribe_closed();
        loop {
            if let Some(reason) = receiver.borrow().clone() { return reason; }
            if receiver.changed().await.is_err() { return CloseReason::Closed; }
        }
    }
    pub fn outbound_count(&self) -> usize { self.pending.lock().expect("rpc pending lock poisoned").len() }
    pub fn inbound_count(&self) -> usize { self.incoming.lock().expect("rpc calls lock poisoned").len() }
    #[doc(hidden)]
    pub fn outstanding_capacity(&self) -> usize { self.outgoing_permits.available_permits() }
    pub fn shutdown(self: &Arc<Self>) {
        self.close(CloseReason::Closed);
        if let Some(writer) = self.writer.lock().expect("rpc writer lock poisoned").as_ref() { writer.abort(); }
    }

    async fn send(&self, envelope: Envelope) -> bool { self.write_tx.send(envelope).await.is_ok() }
    fn touch(&self) { *self.activity.lock().expect("rpc activity lock poisoned") = Instant::now(); }
    fn age(&self) -> Duration { self.activity.lock().expect("rpc activity lock poisoned").elapsed() }

    async fn writer(self: Arc<Self>, mut stream: impl AsyncWrite + Unpin, mut frames: mpsc::Receiver<Envelope>, deadline: Duration) {
        let mut reason = CloseReason::Closed;
        while let Some(frame) = frames.recv().await {
            if let Err(error) = write_frame(&mut stream, &frame, deadline).await { reason = CloseReason::Io(error.to_string()); break; }
            self.touch();
        }
        let _ = stream.shutdown().await;
        self.close(reason);
    }

    async fn reader<T: AsyncRead + Unpin>(self: Arc<Self>, input: T, host: Arc<dyn PeerHost>, config: RpcConfig,
        mut completions: mpsc::UnboundedReceiver<Finished>, mut stop: mpsc::UnboundedReceiver<CloseReason>,
    ) {
        let mut frames = FrameReader::new(input);
        let mut calls: JoinSet<u64> = JoinSet::new();
        let mut pings = interval(config.intervals.ping);
        pings.set_missed_tick_behavior(MissedTickBehavior::Skip);
        pings.reset_after(config.intervals.ping);
        let pairing_deadline = Instant::now() + config.intervals.unpinned_grace;
        let reason = loop {
            tokio::select! {
                biased;
                Some(reason) = stop.recv() => break reason,
                read = frames.read::<Envelope>(config.intervals.read) => {
                    self.touch();
                    match read {
                        Ok(envelope) => self.dispatch(envelope, &host, &mut calls).await,
                        Err(FrameError::Io(error)) if error.kind() == std::io::ErrorKind::UnexpectedEof => break CloseReason::PeerClosed,
                        Err(FrameError::ReadTimeout { .. }) => break CloseReason::Deadline,
                        Err(error) => break CloseReason::Io(error.to_string()),
                    }
                }
                Some(finished) = completions.recv() => {
                    if self.incoming.lock().expect("rpc calls lock poisoned").remove(&finished.id).is_some() {
                        self.answer(finished.id, finished.result).await;
                    }
                }
                Some(joined) = calls.join_next() => {
                    if let Err(error) = joined && !error.is_cancelled() { eprintln!("awui-link: local handler failed: {error}"); }
                }
                _ = pings.tick(), if self.nearby_mode() == NearbyState::Pinned => {
                    if self.age() >= config.intervals.dead { break CloseReason::Deadline; }
                    if self.pending_ping.load(Ordering::Relaxed) == 0 {
                        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
                        self.pending_ping.store(id, Ordering::Relaxed);
                        let _ = self.write_tx.send(Envelope::Request { id, m: "ping".into(), p: Value::Object(Default::default()) }).await;
                    }
                }
                _ = tokio::time::sleep_until(pairing_deadline), if self.nearby_mode().pairing() => {
                    break CloseReason::Io("unpinned pairing grace expired".into());
                }
            }
        };
        self.finish(reason, &mut calls).await;
    }

    async fn dispatch(self: &Arc<Self>, envelope: Envelope, host: &Arc<dyn PeerHost>, calls: &mut JoinSet<u64>) {
        match envelope {
            Envelope::Response { id, ok, r, e } => {
                if self.pending_ping.swap(0, Ordering::Relaxed) != id
                    && let Some(outbound) = self.pending.lock().expect("rpc pending lock poisoned").remove(&id) {
                        let result = if ok { Ok(r.unwrap_or(Value::Null)) } else { Err(e.unwrap_or_else(|| LinkError::new(ErrorCode::InternalError, "missing response error"))) };
                        if let Some(reply) = outbound.reply { let _ = reply.send(result); }
                }
            }
            Envelope::Cancel { id } => {
                if let Some(abort) = self.incoming.lock().expect("rpc calls lock poisoned").remove(&id) { abort.abort(); }
            }
            Envelope::Push { s, seq, p } => {
                let mut subscriptions = self.subscriptions.lock().expect("rpc subscriptions lock poisoned");
                if let Some(receivers) = subscriptions.get_mut(&s) {
                    receivers.retain(|receiver| match receiver.try_send((seq, p.clone())) {
                        Ok(()) => !receiver.is_closed(),
                        Err(mpsc::error::TrySendError::Full(_) | mpsc::error::TrySendError::Closed(_)) => false,
                    });
                }
            }
            Envelope::Request { id, m, p } => self.answer_request(id, m, p, host, calls).await,
        }
    }

    async fn answer_request(self: &Arc<Self>, id: u64, method: String, params: Value, host: &Arc<dyn PeerHost>, calls: &mut JoinSet<u64>) {
        let Ok(method) = serde_json::from_value::<LinkMethod>(Value::String(method)) else {
            return self.answer(id, Err(LinkError::new(ErrorCode::MethodNotFound, "unknown link method"))).await;
        };
        if self.nearby_mode().pairing() && (!matches!(method, LinkMethod::LinkHello | LinkMethod::LinkRedeem | LinkMethod::LinkRequest | LinkMethod::LinkRequestReply | LinkMethod::LinkRequestDecision) || !(self.pairing_open)()) {
            return self.answer(id, Err(LinkError::new(ErrorCode::NotLinked, "the pairing window admits only hello, redeem, and request"))).await;
        }
        if method == LinkMethod::Ping { return self.answer(id, Ok(Value::Object(Default::default()))).await; }
        if matches!(method,LinkMethod::LinkRequestReply|LinkMethod::LinkRequestDecision) && !self.discovery_connection() {
            return self.answer(id,Err(LinkError::new(ErrorCode::MethodNotFound,"nearby decisions belong to a discovered requester"))).await;
        }
        if self.incoming.lock().expect("rpc calls lock poisoned").contains_key(&id) || self.incoming.lock().expect("rpc calls lock poisoned").len()>=self.bounds.in_flight {
            return self.answer(id,Err(LinkError::new(ErrorCode::Busy,"request capacity is exhausted"))).await;
        }
        let done=self.done_tx.clone();let host=host.clone();let peer=self.peer_fingerprint;
        if method == LinkMethod::LinkRedeem {
            let task = calls.spawn({ let this = self.clone(); async move { let result = this.redeem(params, &host).await; let _=done.send(Finished{id,result}); id } });
            self.incoming.lock().expect("rpc calls lock poisoned").insert(id, task);
            return;
        }
        if self.nearby_mode().pairing() && method==LinkMethod::LinkRequest && host.supports_nearby() && let Some(peer)=peer {
            let rpc=self.clone();
            let task=calls.spawn(async move {let result=host.nearby_request(peer,params,rpc).await;let _=done.send(Finished{id,result});id});
            self.incoming.lock().expect("rpc calls lock poisoned").insert(id,task);
            return;
        }
        let task=if self.nearby_mode()==NearbyState::Pinned && let Some(peer)=peer {
            let rpc = self.clone();
            match method {
                LinkMethod::SessionAttach => calls.spawn(async move {
                    let request=serde_json::from_value::<crate::protocol::SessionAttachRequest>(params).map_err(|_|LinkError::new(ErrorCode::InvalidParams,"the request payload does not match its method"));
                    let result=match request{Ok(request)=>host.attach_chat(peer,request.session_id.clone(),request.after_seq,request.stream.clone(),rpc).await,Err(error)=>Err(error)};
                    let _=done.send(Finished{id,result});id
                }),
                LinkMethod::TaskAttach => calls.spawn(async move {
                    let request=serde_json::from_value::<crate::protocol::TaskAttachRequest>(params).map_err(|_|LinkError::new(ErrorCode::InvalidParams,"the request payload does not match its method"));
                    let result=match request{Ok(request)=>host.attach_task(peer,request.remote_task_id.clone(),request.after_seq,request.stream.clone(),rpc).await,Err(error)=>Err(error)};
                    let _=done.send(Finished{id,result});id
                }),
                LinkMethod::OverviewSubscribe => calls.spawn(async move {let result=host.subscribe_overview(peer,rpc).await;let _=done.send(Finished{id,result});id}),
                _ => calls.spawn(async move {let result=host.call_id(peer,method,params,id).await;let _=done.send(Finished{id,result});id}),
            }
        } else if method==LinkMethod::LinkRequest && let Some(peer)=peer && self.discovery_connection() {
            let rpc=self.clone();
            calls.spawn(async move {let result=host.nearby_request(peer,params,rpc).await;let _=done.send(Finished{id,result});id})
        } else if self.nearby_mode().pairing() && matches!(method,LinkMethod::LinkRequestReply|LinkMethod::LinkRequestDecision) && let Some(peer)=peer && self.discovery_connection() {
            calls.spawn(async move {
                let result=match serde_json::from_value::<crate::protocol::LinkApprovalsRequest>(params) {Ok(request)=>host.nearby_decision(peer,request).await,Err(_)=>Err(LinkError::new(ErrorCode::InvalidParams,"the nearby decision payload does not match its method"))};
                let _=done.send(Finished{id,result});id
            })
        } else {
            calls.spawn(async move {let result=host.call_id(peer.unwrap_or([0;32]),method,params,id).await;let _=done.send(Finished{id,result});id})
        };
        self.incoming.lock().expect("rpc calls lock poisoned").insert(id,task);
    }

    async fn redeem(self: &Arc<Self>, params: Value, host: &Arc<dyn PeerHost>) -> Result<Value, LinkError> {
        let peer = self.peer_fingerprint.unwrap_or([0; 32]);
        let request = match serde_json::from_value::<crate::protocol::LinkRedeem>(params) {
            Ok(request) => request,
            Err(_) => {
                let error = LinkError::new(ErrorCode::InvalidParams, "redemption requires a channel-bound proof");
                self.audit_redeem(peer, "deny", error.message.clone());
                return Err(error);
            }
        };
        let channel = RedeemChannel { rpc: self.clone(), request, peer };
        match host.redeem(channel).await {
            Ok(result) => { self.audit_redeem(peer, "allow", "linking code redeemed".into()); Ok(result) }
            Err(error) => {
                let outcome = if error.message.contains("burned") { "burn" } else { "deny" };
                self.audit_redeem(peer, outcome, error.message.clone());
                Err(error)
            }
        }
    }

    fn audit_redeem(&self, peer: [u8; 32], outcome: &'static str, detail: String) {
        if let Some(record) = &self.redeem_audit { record(AuditEvent::new("link.redeem").computer(crate::tls::Fingerprint(peer).to_hex()).outcome(outcome).detail(detail)); }
    }

    async fn answer(&self, id: u64, result: Result<Value, LinkError>) {
        self.send(Envelope::Response { id, ok: result.is_ok(), r: result.as_ref().ok().cloned(), e: result.err() }).await;
    }

    async fn finish(&self, reason: CloseReason, calls: &mut JoinSet<u64>) {
        let code = if reason == CloseReason::Deadline { ErrorCode::Timeout } else { ErrorCode::Cancelled };
        for (_, mut pending) in self.pending.lock().expect("rpc pending lock poisoned").drain() {
            if let Some(reply) = pending.reply.take() { let _ = reply.send(Err(LinkError::new(code, "connection closed before its response"))); }
        }
        for (_, call) in self.incoming.lock().expect("rpc calls lock poisoned").drain() { call.abort(); }
        calls.abort_all();
        while calls.join_next().await.is_some() {}
        if self.close_reason().is_none() { self.closed.send_replace(Some(reason)); }
        if let Some(writer) = self.writer.lock().expect("rpc writer lock poisoned").as_ref() { writer.abort(); }
    }
}

/// Producers share a stream name while at least one guard remains; closing all guards frees its slot.
pub struct PushStream { connection: Arc<RpcConnection>, stream: String }
impl Clone for PushStream { fn clone(&self) -> Self { Self { connection: self.connection.clone(), stream: self.stream.clone() } } }
impl Drop for PushStream {
    fn drop(&mut self) {
        let mut streams = self.connection.streams.lock().expect("rpc streams lock poisoned");
        let Some(count) = streams.get_mut(&self.stream) else { return; };
        *count -= 1;
        if *count == 0 { streams.remove(&self.stream); }
    }
}

async fn dispatch(host: &dyn LocalHost, method: LinkMethod, params: Value) -> Result<Value, LinkError> { dispatch_local(host, method, params, u64::MAX).await }

/// A peer-aware application may dispatch ordinary target reads after resolving its own caller's grant.
pub async fn dispatch_local(host: &dyn LocalHost, method: LinkMethod, params: Value, request_id: u64) -> Result<Value, LinkError> {
    use crate::protocol::*;
    fn input<T: DeserializeOwned>(params: Value) -> Result<T, LinkError> { serde_json::from_value(params).map_err(|_| LinkError::new(ErrorCode::InvalidParams, "the request payload does not match its method")) }
    fn output(value: impl Serialize) -> Result<Value, LinkError> { serde_json::to_value(value).map_err(|_| LinkError::new(ErrorCode::InternalError, "could not encode the local response")) }
    macro_rules! call { ($kind:ty, $method:ident) => { output(host.$method(input::<$kind>(params)?).await?) }; ($method:ident) => { output(host.$method().await?) }; }
    match method {
        LinkMethod::LinkHello => call!(LinkHello, link_hello), LinkMethod::LinkRedeem => call!(LinkRedeem, link_redeem), LinkMethod::LinkRequest => call!(LinkRequest, link_request),
        LinkMethod::LinkRequestReply|LinkMethod::LinkRequestDecision=>Err(LinkError::new(ErrorCode::MethodNotFound,"nearby decisions belong to a discovered requester")),
        LinkMethod::LinkInfo => call!(link_info), LinkMethod::LinkRevoke => call!(LinkRevoke, link_revoke), LinkMethod::Ping => call!(ping),
        LinkMethod::OverviewSubscribe => call!(OverviewSubscribe, overview_subscribe), LinkMethod::SessionList => call!(SessionListRequest, session_list),
        LinkMethod::SessionHistory => call!(SessionHistoryRequest, session_history), LinkMethod::SessionAttach => call!(SessionAttachRequest, session_attach),
        LinkMethod::SessionDetach => call!(SessionDetachRequest, session_detach), LinkMethod::CatalogGet => call!(catalog_get), LinkMethod::ProjectsMatch => call!(ProjectsMatchRequest, projects_match),
        LinkMethod::TaskOpen => call!(TaskOpenRequest, task_open), LinkMethod::TaskAttach => call!(TaskAttachRequest, task_attach), LinkMethod::TaskCancel => call!(TaskCancelRequest, task_cancel),
        LinkMethod::TaskDecision => call!(TaskDecisionRequest, task_decision), LinkMethod::TaskDecisionAnswer => call!(TaskDecisionAnswerRequest, task_decision_answer),
        LinkMethod::SessionOpen => call!(SessionOpenRequest, session_open), LinkMethod::SessionCommand => call!(SessionCommandRequest, session_command),
        LinkMethod::SessionUpload => call!(SessionUploadRequest, session_upload), LinkMethod::FsStat => call!(FsStatRequest, fs_stat), LinkMethod::FsList => call!(FsListRequest, fs_list),
        LinkMethod::FsRead => call!(FsReadRequest, fs_read), LinkMethod::FsWrite => call!(FsWriteRequest, fs_write),
        LinkMethod::HandoffContinued => call!(ContinuationRequest, continuation),
        LinkMethod::HandoffExport => call!(HandoffExportRequest, handoff_export), LinkMethod::HandoffRead => call!(HandoffReadRequest, handoff_read),
        LinkMethod::HandoffSource => call!(HandoffSourceRequest, handoff_source),
        LinkMethod::HandoffBegin => call!(HandoffBeginRequest, handoff_begin), LinkMethod::HandoffChunk => call!(HandoffChunkRequest, handoff_chunk),
        LinkMethod::HandoffFinish => call!(HandoffFinishRequest, handoff_finish), LinkMethod::HandoffAbort => call!(HandoffAbortRequest, handoff_abort),
        LinkMethod::TermOpen => call!(TermOpenRequest, term_open), LinkMethod::TermInput => call!(TermInputRequest, term_input), LinkMethod::TermResize => call!(TermResizeRequest, term_resize),
        LinkMethod::TermDetach => call!(TermDetachRequest, term_detach),
        LinkMethod::TermClose => call!(TermCloseRequest, term_close), LinkMethod::TermAttach => output(host.term_attach_with_id(input::<TermAttachRequest>(params)?,request_id).await?), LinkMethod::TermList => call!(term_list),
    }
}
