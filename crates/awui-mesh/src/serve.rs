//! The serving half of awui-mesh/1 over a byte stream. No HTTP or real transport here.
//! Every post-auth request re-reads pins, peers and policies. Hosted tasks are actual
//! peer-owned Rust chats; attach replays their bounded record before following live events.

use std::{collections::{BTreeMap, HashMap}, path::PathBuf, sync::Arc};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::Mutex as AsyncMutex;
use crate::{
    audit::{AuditEntry, AuditLog}, config::MeshSettings, handshake::ServerHandshake,
    host::{Discovery, FsReadParams, NoHarnesses, fs_read, peer_info}, identity::{Identity, node_id_of},
    policy::{Decision, Policy}, rpc::{MeshError, StreamControl, StreamPeer},
    store::{PeerStore, PinBook}, task_lifecycle::{MeshTaskHost, TaskOpenRequest, task_event_json},
};

pub type Hook = Arc<dyn Fn() -> Result<Settings, String> + Send + Sync>;
#[derive(Clone)]
pub struct Settings { pub settings: MeshSettings, pub pins: PinBook, pub peers_file: PathBuf }

pub struct MeshService {
    pub identity: Arc<Identity>,
    pub name: String,
    pub home: PathBuf,
    pub settings: Hook,
    pub discovery: Arc<dyn Discovery>,
    pub audit: AuditLog,
    pub clock: Arc<dyn Fn() -> i64 + Send + Sync>,
    pub binding: Vec<u8>,
    task_host: Option<Arc<MeshTaskHost>>,
}
/// The local UID's forced-command ceiling, carried by the attach prologue rather than the signed wire.
/// Equality with TS's authorized_keys fields makes stale serialized helpers fail to compile.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ForcedPeer { pub policy: String, pub peer: String }

impl MeshService {
    pub fn new(identity: Arc<Identity>, name: String, home: PathBuf, settings: Hook) -> Self {
        Self { identity, name, home, settings, discovery: Arc::new(NoHarnesses), audit: AuditLog::new(None), clock: Arc::new(now_ms), binding: vec![], task_host: None }
    }
    pub fn with_discovery(mut self, discovery: Arc<dyn Discovery>) -> Self { self.discovery = discovery; self }
    /// Task execution is opt-in: identity, discovery and ordinary filesystem service
    /// retain their existing behavior when this process has no real chat owner.
    pub fn with_task_host(mut self, host: Arc<MeshTaskHost>) -> Self { self.task_host = Some(host); self }
    pub fn with_audit(mut self, audit: AuditLog) -> Self { self.audit = audit; self }
    pub fn with_clock(mut self, clock: Arc<dyn Fn() -> i64 + Send + Sync>) -> Self { self.clock = clock; self }
    pub fn with_binding(mut self, binding: Vec<u8>) -> Self { self.binding = binding; self }

    fn load(&self) -> Result<Settings, MeshError> { (self.settings)().map_err(|_| MeshError::new("internal_error", "internal error")) }
    /// Forced mode is the SSH command's ceiling, never a widening or a way to replace
    /// another key's pin. A same-UID caller must also hold the already-trusted signing key.
    fn policy(&self, loaded: &Settings, key: &[u8; 32], forced: Option<&ForcedPeer>) -> Result<(bool, String, Policy), MeshError> {
        let identity = loaded.pins.snapshot().map_err(|_| MeshError::new("internal_error", "internal error"))?;
        if let Some(forced) = forced {
            let peers = PeerStore::new(&loaded.peers_file).read().map_err(|_| MeshError::new("internal_error", "internal error"))?;
            let configured = crate::store::merge_peers(&loaded.settings.peers, &peers).into_iter().any(|peer| peer.name == forced.peer);
            let trusted = identity.inbound.get(&node_id_of(key)).is_some_and(|pin| pin.name == forced.peer);
            // An unsigned local prologue is not a pin request: no new identity gets authorized here.
            if !configured || !trusted {
                return Ok((false, "none".into(), loaded.settings.policies.get("none").expect("built-in none policy").clone()));
            }
            let Some(policy) = loaded.settings.policies.get(&forced.policy) else { return Err(MeshError::new("denied", format!("no mesh policy named \"{}\" is configured here", forced.policy))); };
            return Ok((true, forced.policy.clone(), policy.clone()));
        }
        let Some(pin) = identity.inbound.get(&node_id_of(key)) else { return Ok((false, "none".into(), loaded.settings.policies.get("none").expect("built-in none policy").clone())); };
        let config = PeerStore::new(&loaded.peers_file).read().map_err(|_| MeshError::new("internal_error", "internal error"))?;
        let entry = crate::store::merge_peers(&loaded.settings.peers, &config).into_iter().find(|entry| entry.name == pin.name);
        let policy_name = entry.and_then(|entry| entry.inbound_policy).unwrap_or_else(|| pin.policy.clone());
        let policy = loaded.settings.policies.get(&policy_name).cloned().unwrap_or_else(|| loaded.settings.policies.get("none").expect("built-in none policy").clone());
        Ok((true, policy_name, policy))
    }
    fn add_pending(&self, loaded: &Settings, key: [u8; 32], name: &str) {
        // Failure to record a request never widens the unpaired caller's rights.
        let _ = loaded.pins.add_pending(key, name, None, (self.clock)());
    }
    fn require(&self, policy: &Policy, cap: &str, method: &str) -> Result<(), MeshError> {
        match crate::policy::decide(policy, cap) {
            Decision::Allow => Ok(()),
            Decision::Ask(_) => Err(MeshError::new("needs_approval", format!("\"{method}\" needs an approval on the target; this link has no one to ask (ephemeral mode keeps -33003)"))),
            Decision::Deny(reason) => Err(MeshError::new("denied", format!("the policy refuses \"{method}\": {reason}"))),
        }
    }
    fn parse<T: serde::de::DeserializeOwned>(params: Value, method: &str) -> Result<T, MeshError> { serde_json::from_value(params).map_err(|_| MeshError::new("invalid_params", format!("{method} params were not the promised shape"))) }
    fn audit(&self, peer: Option<String>, method: &str, target: Option<String>, decision: &str, outcome: Option<String>) {
        if method == "peer.ping" { return; }
        let _ = self.audit.append(AuditEntry { ts: (self.clock)(), peer, method: method.into(), target, decision: decision.into(), outcome, detail: None }, (self.clock)());
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct TaskOpenParams { client_request_id: String, harness: String, cwd: String, ceiling: Option<String>, model: Option<String>, thinking_level: Option<String>, hops: u8 }
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct TaskPromptParams { remote_task_id: String, text: String, mode: String }
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct TaskAttachParams { remote_task_id: String, after_seq: u64 }
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TaskListParams {}

fn task_id(id: &str) -> Result<String, MeshError> {
    if id.is_empty() || id.len() > 64 { Err(MeshError::new("invalid_params", "remoteTaskId holds 1..64 bytes")) } else { Ok(id.to_string()) }
}

type TaskKey = (String, String);
struct TaskAttachment { gate: Arc<AsyncMutex<()>>, pump: std::sync::Mutex<Option<tokio::task::JoinHandle<()>>> }
impl TaskAttachment {
    fn new() -> Self { Self { gate: Arc::new(AsyncMutex::new(())), pump: std::sync::Mutex::new(None) } }
    fn stop(&self) { if let Some(pump) = self.pump.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take() { pump.abort(); } }
}
/// The peer and task id form the subscription key. Other peers watching the same
/// task are independent, and a closing link cancels only its own notification pumps.
#[derive(Default)]
struct TaskAttachments { entries: std::sync::Mutex<HashMap<TaskKey, Arc<TaskAttachment>>> }
impl Drop for TaskAttachments {
    fn drop(&mut self) { for (_, attachment) in self.entries.lock().unwrap_or_else(std::sync::PoisonError::into_inner).drain() { attachment.stop(); } }
}

/// Per-link serving state; the handshake and the authenticated client never leak to another link.
struct LinkService {
    service: Arc<MeshService>, handshake: ServerHandshake, pending_recorded: bool, forced: Option<ForcedPeer>,
    notifier: Arc<std::sync::OnceLock<StreamControl>>, attachments: Arc<TaskAttachments>,
}
impl LinkService {
    fn new(service: Arc<MeshService>, notifier: Arc<std::sync::OnceLock<StreamControl>>, forced: Option<ForcedPeer>) -> Self {
        let handshake = ServerHandshake::new(service.identity.clone(), service.name.clone(), service.binding.clone());
        Self { service, handshake, pending_recorded: false, forced, notifier, attachments: Arc::new(TaskAttachments::default()) }
    }
    async fn call(&mut self, method: String, params: Value) -> Result<Value, MeshError> {
        let caller = self.handshake.client().map(|client| client.name.clone());
        let target = params.get("path").or_else(|| params.get("cwd")).or_else(|| params.get("remoteTaskId")).and_then(Value::as_str).map(str::to_string);
        let result = self.route(method.clone(), params).await;
        if !matches!(method.as_str(), "peer.hello" | "peer.auth" | "peer.ping") {
            let decision = match &result { Err(error) if error.code() == "needs_approval" => "ask", Err(error) if error.code() == "internal_error" => "error", Err(_) => "deny", Ok(_) => "allow" };
            let outcome = match &result {
                Ok(value) => value.get("data").and_then(Value::as_str).map(|data| format!("{} bytes", STANDARD.decode(data).map_or(0, |bytes| bytes.len()))).or_else(|| value.get("remoteTaskId").and_then(Value::as_str).map(str::to_string)),
                Err(error) => Some(error.message().to_string()),
            };
            self.service.audit(caller, &method, target, decision, outcome);
        }
        result
    }

    fn host(&self, method: &str) -> Result<Arc<MeshTaskHost>, MeshError> {
        self.service.task_host.clone().ok_or_else(|| MeshError::new("method_not_found", format!("no method \"{method}\" is served: this node has no peer task host")))
    }
    fn peer(&self) -> Result<StreamControl, MeshError> { self.notifier.get().cloned().ok_or_else(|| MeshError::new("internal_error", "internal error")) }

    /// Wait for an old same-link pump to leave its write gate, then stop it. A new
    /// attach can never interleave its replay with that pump's remaining live events.
    async fn replace_attachment(&self, key: TaskKey) -> Arc<TaskAttachment> {
        let next = Arc::new(TaskAttachment::new());
        let previous = self.attachments.entries.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(key, next.clone());
        if let Some(previous) = previous {
            let _writes = previous.gate.clone().lock_owned().await;
            previous.stop();
        }
        next
    }

    async fn attach(&self, node_id: String, params: TaskAttachParams) -> Result<Value, MeshError> {
        let host = self.host("task.attach")?;
        let remote_task_id = task_id(&params.remote_task_id)?;
        let attachment = self.replace_attachment((node_id.clone(), remote_task_id.clone())).await;
        let mut subscription = host.subscribe(&node_id, &remote_task_id, params.after_seq)?;
        let state = host.list(&node_id).into_iter().find(|entry| entry.remote_task_id == remote_task_id).map(|entry| entry.state.as_str()).ok_or_else(|| MeshError::new("not_found", "no task is open for this peer"))?;
        let peer = self.peer()?;
        // Serialize every replay item before writing any of them. An oversized or
        // unserializable item must not leave a caller believing a partial replay is whole.
        let replay = subscription.replay.payload_json(&remote_task_id).map_err(|_| MeshError::new("internal_error", "the task replay could not be serialized"))?;
        if replay.iter().any(|event| serde_json::to_vec(&json!({ "jsonrpc": "2.0", "method": "task.event", "params": event })).map_or(true, |bytes| bytes.len() + 1 > crate::rpc::MAX_LINE_BYTES)) {
            return Err(MeshError::new("limit", "the task replay has an event larger than the wire limit"));
        }
        for event in &replay {
            if let Err(error) = peer.notify("task.event", event.clone()) { peer.close("task event queue full"); return Err(error); }
        }
        let answer = json!({ "replayed": replay.len(), "gap": subscription.gap, "state": state });
        let gate = attachment.gate.clone();
        *attachment.pump.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(tokio::spawn(async move {
            while let Ok(event) = subscription.recv().await {
                let _writes = gate.clone().lock_owned().await;
                let Ok(payload) = task_event_json(&remote_task_id, &event) else { continue };
                if peer.notify("task.event", payload).is_err() { peer.close("task event queue full"); break; }
            }
        }));
        Ok(answer)
    }

    async fn route(&mut self, method: String, params: Value) -> Result<Value, MeshError> {
        let loaded = self.service.load()?;
        if !loaded.settings.enabled { return Err(MeshError::new("mesh_off", "The mesh is off on this node")); }
        match method.as_str() {
            "peer.hello" => return self.handshake.hello(&params).map_err(MeshError::from),
            "peer.auth" => {
                let loaded_before = loaded.clone();
                let service = self.service.clone();
                let forced = self.forced.clone();
                let seen = std::sync::Arc::new(std::sync::Mutex::new(None));
                let seen_auth = seen.clone();
                let result = self.handshake.auth(&params, move |key, name: String| {
                    let loaded = loaded_before.clone();
                    let service = service.clone();
                    let forced = forced.clone();
                    let seen = seen_auth.clone();
                    async move {
                        *seen.lock().unwrap_or_else(|error| error.into_inner()) = Some((key, name));
                        match service.policy(&loaded, &key, forced.as_ref()) { Ok((paired, policy, _)) => (paired, policy), Err(_) => (false, "none".into()) }
                    }
                }).await;
                if let Some((key, name)) = seen.lock().unwrap_or_else(|error| error.into_inner()).take() {
                    let (paired, _, _) = self.service.policy(&loaded, &key, self.forced.as_ref())?;
                    if !paired && !self.pending_recorded { self.pending_recorded = true; self.service.add_pending(&loaded, key, &name); }
                }
                return result.map_err(MeshError::from);
            },
            _ => {}
        }
        let Some(client) = self.handshake.client().cloned() else { return Err(MeshError::new("not_paired", "The handshake must complete before any other method")); };
        let (paired, _, policy) = self.service.policy(&loaded, &client.public_key, self.forced.as_ref())?;
        if method == "peer.ping" { let _: BTreeMap<String, Value> = MeshService::parse(params, &method)?; return Ok(json!({})); }
        if !paired { return Err(MeshError::new("not_paired", format!("This node has not accepted \"{}\" yet; compare the node id and SAS, then run \"awui peer accept\"", client.name))); }
        match method.as_str() {
            "peer.info" => { self.service.require(&policy, "discover", &method)?; peer_info(&policy, &self.service.name, &self.service.identity.node_id(), self.service.discovery.as_ref()).await },
            "fs.read" => {
                let params: FsReadParams = MeshService::parse(params, &method)?;
                self.service.require(&policy, "fs.read", &method)?;
                fs_read(&policy, params, &self.service.home).await
            },
            "task.open" => {
                let params: TaskOpenParams = MeshService::parse(params, &method)?;
                self.service.require(&policy, "task.run", &method)?;
                if params.ceiling.as_deref().is_some_and(|ceiling| !crate::policy::CEILINGS.contains(&ceiling)) {
                    return Err(MeshError::new("invalid_params", "ceiling must be read-only, default, or auto-edit"));
                }
                if u32::from(params.hops) >= u32::from(loaded.settings.max_hops) { return Err(MeshError::new("hop_limit", "hops reached max_hops; a remote task can never start another remote task")); }
                let request = TaskOpenRequest {
                    client_request_id: params.client_request_id, harness: params.harness, cwd: params.cwd,
                    ceiling: crate::policy::clamp_ceiling(&policy, params.ceiling.as_deref()).to_string(), max_tasks: policy.max_tasks,
                    model: params.model, thinking_level: params.thinking_level,
                };
                let host = self.host(&method)?;
                let opened = host.open(&node_id_of(&client.public_key), &client.name, &policy, &request).await?;
                Ok(json!({ "remoteTaskId": opened.remote_task_id, "config": opened.config, "nativeId": opened.native_id }))
            },
            "task.prompt" => {
                let params: TaskPromptParams = MeshService::parse(params, &method)?;
                self.service.require(&policy, "task.run", &method)?;
                self.host(&method)?.prompt(&node_id_of(&client.public_key), &task_id(&params.remote_task_id)?, &params.text, &params.mode).await?;
                Ok(json!({}))
            },
            "task.list" => {
                let _: TaskListParams = MeshService::parse(params, &method)?;
                self.service.require(&policy, "task.run", &method)?;
                Ok(self.host(&method)?.list(&node_id_of(&client.public_key)).into_iter().map(|entry| json!({
                    "remoteTaskId": entry.remote_task_id, "harness": entry.harness, "cwd": entry.cwd,
                    "state": entry.state.as_str(), "lastSeq": entry.last_seq, "createdAt": entry.created_at,
                })).collect())
            },
            "task.attach" => {
                let params: TaskAttachParams = MeshService::parse(params, &method)?;
                self.service.require(&policy, "task.run", &method)?;
                self.attach(node_id_of(&client.public_key), params).await
            },
            _ => Err(MeshError::new("method_not_found", format!("no method \"{method}\" is served"))),
        }
    }
}

/// Public per-link entry: the closure moves one LinkService across awaited wire calls.
pub async fn serve_link<T: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static>(service: Arc<MeshService>, stream: T) -> String { serve_link_forced(service, stream, None).await }
/// Serve one same-UID attach link. Other transports do not accept a forced command pair.
pub async fn serve_link_forced<T: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static>(service: Arc<MeshService>, stream: T, forced: Option<ForcedPeer>) -> String {
    let notifier = Arc::new(std::sync::OnceLock::<StreamControl>::new());
    let link = Arc::new(AsyncMutex::new(LinkService::new(service.clone(), notifier.clone(), forced)));
    let peer_slot = Arc::new(std::sync::OnceLock::<StreamControl>::new());
    let slot = peer_slot.clone();
    let handler: crate::rpc::RequestHandler = Arc::new(move |method, params| {
        let link = link.clone();
        let slot = slot.clone();
        Box::pin(async move {
            let result = link.lock().await.call(method.clone(), params).await;
            if let (Err(error), Some(peer)) = (&result, slot.get().cloned()) {
                let phase = link.lock().await.handshake.phase();
                let terminal = (method == "peer.auth" && phase != crate::handshake::Phase::Done)
                    || (method == "peer.hello" && phase != crate::handshake::Phase::Init)
                    || (!matches!(method.as_str(), "peer.hello" | "peer.auth") && error.code() == "not_paired" && phase != crate::handshake::Phase::Done)
                    || error.code() == "mesh_off";
                let terminal = terminal && !matches!(error.code(), "invalid_request" | "invalid_params");
                if terminal {
                    let peer = peer.clone();
                    let reason = if error.code() == "mesh_off" { "mesh off" } else { "handshake failed" };
                    // The RPC response carries the useful refusal. Close only after it reaches the wire.
                    tokio::spawn(async move { tokio::time::sleep(std::time::Duration::from_millis(50)).await; peer.close(reason); });
                }
            }
            result
        })
    });
    let mut peer = StreamPeer::new(stream, true, Some(handler), None);
    let control = peer.control();
    let _ = peer_slot.set(control.clone());
    let _ = notifier.set(control);
    let reason = peer.closed().await;
    let _ = service.audit.append(AuditEntry { ts: (service.clock)(), peer: None, method: "link closed".into(), target: None, decision: if reason == "eof" || reason == "closed" { "allow".into() } else { "error".into() }, outcome: Some(reason.clone()), detail: None }, (service.clock)());
    reason
}

/// Verified client-side handshake over the same actual JSON-RPC lines as any other peer.
pub struct HandshakeOutcome { pub server_key: [u8; 32], pub server_name: String, pub paired: bool, pub policy: String, pub sas: String, pub transcript: Vec<u8> }
pub async fn client_handshake(peer: &StreamPeer, identity: &Identity, name: &str, hops: u32, expected_server_key: Option<&[u8; 32]>, tofu: bool, binding: &[u8]) -> Result<HandshakeOutcome, MeshError> {
    use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
    use crate::handshake::{HelloReply, check_server, signed_auth, transcript};
    if expected_server_key.is_none() && !tofu { return Err(MeshError::new("pin_mismatch", "This peer has no pinned key, and TOFU is not enabled for this contact")); }
    let nonce: [u8; 32] = rand::random();
    let hello = peer.request("peer.hello", json!({"v":1,"name":name,"publicKey":URL_SAFE_NO_PAD.encode(identity.public_key()),"nonce":URL_SAFE_NO_PAD.encode(nonce),"hops":hops})).await?;
    let answer: HelloReply = serde_json::from_value(hello).map_err(|_| MeshError::new("invalid_request", "The server's hello reply was not the shape the protocol promises"))?;
    let server_key = URL_SAFE_NO_PAD.decode(&answer.public_key).map_err(|_| MeshError::new("invalid_request", "The server's hello reply was not the shape the protocol promises"))?;
    let server_key: [u8; 32] = server_key.try_into().map_err(|_| MeshError::new("invalid_request", "The server's hello reply was not the shape the protocol promises"))?;
    let server_nonce = URL_SAFE_NO_PAD.decode(&answer.nonce).map_err(|_| MeshError::new("invalid_request", "The server's hello reply was not the shape the protocol promises"))?;
    let body = transcript(identity.public_key(), &nonce, &server_key, &server_nonce.try_into().map_err(|_| MeshError::new("invalid_request", "The server's hello reply was not the shape the protocol promises"))?, binding);
    check_server(&answer, &body, expected_server_key, tofu).map_err(MeshError::from)?;
    let auth = peer.request("peer.auth", serde_json::to_value(signed_auth(identity, &body)).unwrap_or(Value::Null)).await?;
    let paired = auth.get("paired").and_then(Value::as_bool).ok_or_else(|| MeshError::new("invalid_request", "The server's auth reply was not the shape the protocol promises"))?;
    let policy = auth.get("policy").and_then(Value::as_str).filter(|policy| !policy.is_empty() && policy.len() <= 32 && policy.bytes().all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_' || byte == b'-')).ok_or_else(|| MeshError::new("invalid_request", "The server's auth reply was not the shape the protocol promises"))?.to_string();
    let sas = crate::identity::sas_of(identity.public_key(), &server_key, crate::handshake::SAS_CONTEXT);
    if auth.get("sas").and_then(Value::as_str) != Some(&sas) { return Err(MeshError::new("invalid_request", "The server reported a SAS this side does not derive from the two keys")); }
    Ok(HandshakeOutcome { server_key, server_name: answer.name, paired, policy, sas, transcript: body })
}

fn now_ms() -> i64 { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |duration| duration.as_millis() as i64) }
use base64::{Engine as _, engine::general_purpose::STANDARD};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{config::parse_mesh, host::Discovery};
    use std::{future::Future, pin::Pin};

    struct FakeDiscovery;
    impl Discovery for FakeDiscovery {
        fn available<'a>(&'a self, id: &'a str) -> Pin<Box<dyn Future<Output = bool> + Send + 'a>> { Box::pin(async move { id == "fake" }) }
    }

    struct NoFakeDiscovery;
    impl Discovery for NoFakeDiscovery {
        fn available<'a>(&'a self, _id: &'a str) -> Pin<Box<dyn Future<Output = bool> + Send + 'a>> { Box::pin(async { false }) }
    }
    fn mesh(root: &std::path::Path) -> MeshSettings {
        let text = format!("enabled: true\npolicies:\n  worker:\n    roots: ['{}']\n    harnesses: ['fake']\n", root.to_string_lossy());
        parse_mesh(&serde_norway::from_str(&text).unwrap()).unwrap().unwrap().effective()
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn real_signed_lines_discover_read_and_open_without_a_host() {
        let root = std::env::temp_dir().join(format!("awui-mesh-served-{}", rand::random::<u64>()));
        tokio::fs::create_dir_all(&root).await.unwrap();
        tokio::fs::write(root.join("hello.txt"), b"hello over signed JSON lines").await.unwrap();
        let identity = Arc::new(Identity::generate());
        let client_identity = Identity::generate();
        let settings = mesh(&root);
        let pins = PinBook::new(root.join("state/pins.json"));
        pins.set_inbound(*client_identity.public_key(), "leader-box", "worker", "accept", 1).unwrap();
        let service = Arc::new(MeshService::new(identity.clone(), "target-box".into(), root.clone(), Arc::new({ let pins = pins.clone(); let peers_file = root.join("state/peers.json"); move || Ok(Settings { settings: settings.clone(), pins: pins.clone(), peers_file: peers_file.clone() }) })).with_discovery(Arc::new(FakeDiscovery)));
        let (client_stream, server_stream) = tokio::io::duplex(4096);
        let served = tokio::spawn(serve_link(service, server_stream));
        let client = StreamPeer::new(client_stream, false, None, None);
        let outcome = client_handshake(&client, &client_identity, "leader-box", 0, Some(identity.public_key()), false, &[]).await.unwrap();
        assert!(outcome.paired);
        let info = client.request("peer.info", json!({})).await.unwrap();
        assert_eq!(info["harnesses"], json!(["fake"]));
        assert_eq!(info["caps"], json!({"allow":["discover","task.run","task.approve","fs.read"],"ask":["fs.write","term.open"]}));
        let read = client.request("fs.read", json!({"path":root.join("hello.txt").to_string_lossy(),"offset":0,"length":5})).await.unwrap();
        assert_eq!(STANDARD.decode(read["data"].as_str().unwrap()).unwrap(), b"hello");
        assert_eq!(read["eof"], false);
        let task = client.request("task.open", json!({"clientRequestId":"crq-1","harness":"fake","cwd":root.to_string_lossy(),"hops":0})).await.unwrap_err();
        assert_eq!(task.code(), "method_not_found");
        pins.remove_by_name("leader-box").unwrap();
        assert_eq!(client.request("fs.read", json!({"path":root.join("hello.txt").to_string_lossy()})).await.unwrap_err().code(), "not_paired");
        let hello = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(client_identity.public_key());
        let nonce = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode([4; 32]);
        let second = client.request("peer.hello", json!({"v":1,"name":"leader-box","publicKey":hello,"nonce":nonce,"hops":0})).await.unwrap_err();
        assert_eq!(second.code(), "invalid_request");
        client.close("closed");
        assert!(tokio::time::timeout(std::time::Duration::from_secs(2), served).await.is_ok());
        tokio::fs::remove_dir_all(root).await.unwrap();
    }

    mod hosted {
        use super::*;
        use awui_harness::{chats::{Chats, Status}, fake::FakeAdapter, types::Adapter};
        use std::{path::{Path, PathBuf}, time::Duration};
    struct LimitedAdapter { id: String, capabilities: awui_harness::types::Capabilities }
    impl Adapter for LimitedAdapter {
        fn id(&self) -> &str { &self.id }
        fn display_name(&self) -> &str { "Limited fake" }
        fn capabilities(&self) -> awui_harness::types::Capabilities { self.capabilities.clone() }
        fn open_options(&self, cwd: &Path) -> awui_harness::types::OpenChat { FakeAdapter::default().open_options(cwd) }
        fn open(&self, resume: Option<&str>, cwd: &Path, options: awui_harness::types::OpenChat) -> (Box<dyn awui_harness::types::LiveChat>, tokio::sync::mpsc::UnboundedReceiver<awui_harness::types::HarnessEvent>) {
            Adapter::open(&FakeAdapter::new(Some(&self.id), None), resume, cwd, options)
        }
    }

    struct Fixture { root: PathBuf, identities: Vec<Identity>, pins: PinBook, settings: std::sync::Arc<std::sync::Mutex<MeshSettings>>, host: Arc<MeshTaskHost>, chats: Arc<Chats>, serving: Vec<tokio::task::JoinHandle<String>>, names: std::collections::HashMap<usize, String>, discovery: Arc<dyn Discovery> }
    impl Fixture {
        fn new(max_tasks: usize) -> Self {
            let root = std::env::temp_dir().join(format!("awui-mesh-host-{}", rand::random::<u64>()));
            std::fs::create_dir_all(&root).unwrap();
            let settings = std::sync::Arc::new(std::sync::Mutex::new(mesh(&root)));
            settings.lock().unwrap().policies.get_mut("worker").unwrap().max_tasks = max_tasks;
            let pins = PinBook::new(root.join("state/pins.json"));
            let chats = Arc::new(Chats::new());
            chats.set_self();
            let discovery: Arc<dyn Discovery> = Arc::new(FakeDiscovery);
            let host = Arc::new(MeshTaskHost::new(chats.clone(), vec![Arc::new(FakeAdapter::default()) as Arc<dyn Adapter>], discovery.clone(), root.clone()));
            Self { root, identities: vec![Identity::generate()], pins, settings, host, chats, serving: vec![], names: std::collections::HashMap::new(), discovery }
        }
        fn peer(&mut self, name: &str, policy: &str) -> usize {
            self.identities.push(Identity::generate());
            let index = self.identities.len() - 1;
            self.names.insert(index, name.to_string());
            self.pins.set_inbound(*self.identities[index].public_key(), name, policy, "accept", 1).unwrap();
            index
        }
        fn allow(&self, index: usize, policy: &str) {
            self.pins.set_inbound(*self.identities[index].public_key(), &self.names[&index], policy, "accept", 2).unwrap();
        }
        async fn connect(&mut self, index: usize, notifications: Option<crate::rpc::NotificationHandler>) -> StreamPeer {
            let (client, server) = tokio::io::duplex(16 * 1024);
            let identity = Arc::new(self.identities[0].clone());
            let pins = self.pins.clone();
            let peers_file = self.root.join("state/peers.json");
            let initial = self.settings.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
            let hook: Hook = Arc::new(move || Ok(Settings { settings: initial.clone(), pins: pins.clone(), peers_file: peers_file.clone() }));
            let service = Arc::new(MeshService::new(identity.clone(), "target-box".into(), self.root.clone(), hook).with_discovery(self.discovery.clone()).with_task_host(self.host.clone()));
            self.serving.push(tokio::spawn(serve_link(service, server)));
            let client = StreamPeer::new(client, false, None, notifications);
            client_handshake(&client, &self.identities[index], self.names.get(&index).map(String::as_str).unwrap_or("leader-box"), 0, Some(self.identities[0].public_key()), false, &[]).await.unwrap();
            client
        }
        fn open(&self, id: &str) -> Value { json!({"clientRequestId":id,"harness":"fake","cwd":self.root.to_string_lossy(),"hops":0}) }
        async fn state(&self, node: usize, id: &str, state: Status) {
            let node_id = node_id_of(self.identities[node].public_key());
            tokio::time::timeout(Duration::from_secs(5), async {
                while self.host.list(&node_id).iter().any(|task| task.remote_task_id == id && task.state != state) { tokio::task::yield_now().await; }
            }).await.expect("the real fake harness must reach the expected state");
        }
        async fn idle(&self, node: usize, id: &str) { self.state(node, id, Status::Idle).await }
        async fn running(&self, node: usize, id: &str) { self.state(node, id, Status::Running).await }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            for serving in self.serving.drain(..) { serving.abort(); }
            for chat in self.chats.list() { chat.dispose("test finished"); }
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }
    fn open_with(root: &Path, id: &str, extra: Value) -> Value {
        let mut open = json!({"clientRequestId":id,"harness":"fake","cwd":root.to_string_lossy(),"hops":0});
        open.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        open
    }
    fn notifications(events: Arc<std::sync::Mutex<Vec<Value>>>) -> crate::rpc::NotificationHandler {
        Arc::new(move |method, params| if method == "task.event" { events.lock().unwrap().push(params); })
    }
    async fn event(events: &Arc<std::sync::Mutex<Vec<Value>>>, len: usize) -> Vec<Value> {
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                let seen = events.lock().unwrap().clone();
                if seen.len() >= len { return seen; }
                tokio::task::yield_now().await;
            }
        }).await.expect("notifications must arrive on the real wire")
    }
    async fn matching_event(events: &Arc<std::sync::Mutex<Vec<Value>>>, wanted: &Value) {
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                if events.lock().unwrap().iter().any(|event| event == wanted) { return; }
                tokio::task::yield_now().await;
            }
        }).await.unwrap_or_else(|error| panic!("notification did not arrive: {error}; wanted {wanted}, seen {events:?}"));
    }
    async fn kind(events: &Arc<std::sync::Mutex<Vec<Value>>>, id: &str, wanted: &str) {
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                if events.lock().unwrap().iter().any(|event| event["remoteTaskId"] == id && event["event"]["type"] == wanted) { return; }
                tokio::task::yield_now().await;
            }
        }).await.expect("the real harness must emit the expected event kind");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_forced_prologue_is_only_a_ceiling_over_the_same_pinned_configured_peer() {
        let mut f = Fixture::new(1);
        let index = f.peer("forced-worker", "worker");
        let peer_entry = crate::store::PeerEntry { name: "forced-worker".into(), ssh: Some("worker.invalid".into()), docker: None, tls: None, ssh_opts: None, awui_path: None, engine: None, inbound_policy: None };
        crate::store::PeerStore::new(f.root.join("state/peers.json")).write(std::slice::from_ref(&peer_entry)).unwrap();
        let forced = Some(ForcedPeer { policy: "worker".into(), peer: "forced-worker".into() });
        let configured = f.settings.lock().unwrap().clone();
        let ok = MeshService::new(Arc::new(f.identities[0].clone()), "target-box".into(), f.root.clone(), Arc::new({ let pins = f.pins.clone(); let settings = configured.clone(); let path = f.root.join("state/peers.json"); move || Ok(Settings { settings:settings.clone(),pins:pins.clone(),peers_file:path.clone() }) })).with_discovery(f.host.clone());
        assert!(ok.policy(&Settings { settings: configured.clone(), pins: f.pins.clone(), peers_file: f.root.join("state/peers.json") }, f.identities[index].public_key(), forced.as_ref()).unwrap().0);
        assert!(!ok.policy(&Settings { settings: configured.clone(), pins: f.pins.clone(), peers_file: f.root.join("state/peers.json") }, &rand::random::<[u8;32]>(), forced.as_ref()).unwrap().0);
        assert!(!ok.policy(&Settings { settings: configured.clone(), pins: f.pins.clone(), peers_file: f.root.join("state/peers.json") }, f.identities[index].public_key(), Some(&ForcedPeer { policy: "worker".into(), peer: "any".into() })).unwrap().0);
        let initial = f.pins.snapshot().unwrap();
        assert_eq!(f.pins.snapshot().unwrap().inbound.len(), initial.inbound.len(), "the exclusion path never TOFU-pins");
        assert!(ok.discovery.available("fake").await);
        assert!(!ok.discovery.available("ssh").await);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_real_host_streams_replay_then_live_over_one_signed_wire() {
        let mut f = Fixture::new(2);
        f.peer("leader-box", "worker");
        let events = Arc::new(std::sync::Mutex::new(Vec::new()));
        let client = f.connect(1, Some(notifications(events.clone()))).await;
        let opened = client.request("task.open", f.open("real")).await.unwrap();
        let id = opened["remoteTaskId"].as_str().unwrap().to_string();
        assert_eq!(opened["config"]["permissionMode"], "acceptEdits");
        assert!(opened["nativeId"].as_str().is_some());
        client.request("task.prompt", json!({"remoteTaskId":id,"text":"use the tool now","mode":"prompt"})).await.unwrap();
        // Wait on real Chat settlement before replaying; this never assumes a tool script settles.
        let mut next = f.host.subscribe(&node_id_of(f.identities[1].public_key()), &id, 0).unwrap();
        let last = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                let cursor = f.host.recording(&node_id_of(f.identities[1].public_key()), &id).unwrap().next_seq;
                if cursor > 0 && matches!(next.recv().await.map(|event| event.event), Ok(awui_harness::types::HarnessEvent::Settled)) { break cursor; }
            }
        }).await.expect("the real fake harness must settle");
        let attached = client.request("task.attach", json!({"remoteTaskId":id,"afterSeq":0})).await.unwrap();
        assert!(attached["replayed"].as_u64().unwrap() >= last);
        assert_eq!(attached["gap"], false);
        assert_eq!(attached["state"], "idle");
        let replayed = attached["replayed"].as_u64().unwrap() as usize;
        let first_seen = event(&events, replayed).await;
        assert!(first_seen.iter().map(|event| event["seq"].as_u64().unwrap()).eq(1..=replayed as u64));
        assert!(first_seen.iter().any(|event| event["event"]["type"] == "tool_end" && event["event"]["output"] == "# Fake README\nhello"));
        let replaced = client.request("task.attach", json!({"remoteTaskId":id,"afterSeq":replayed as u64})).await.unwrap();
        assert_eq!(replaced["replayed"], 0, "a current replacement attachment replays nothing and keeps only its new live tail");
        client.request("task.prompt", json!({"remoteTaskId":id,"text":"help again","mode":"prompt"})).await.unwrap();
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                if events.lock().unwrap()[replayed..].iter().any(|event| event["event"]["type"] == "settled") { break; }
                tokio::task::yield_now().await;
            }
        }).await.expect("the next run must arrive after the replayed events");
        {
            let events = events.lock().unwrap();
            let live = &events[replayed..];
            assert!(live.iter().all(|event| event["seq"].as_u64().unwrap() > replayed as u64));
            assert_eq!(live.iter().filter(|event| event["event"]["type"] == "settled").count(), 1, "the attached live tail delivers the next settled run once");
        }
        let list = client.request("task.list", json!({})).await.unwrap();
        assert_eq!(list.as_array().unwrap().len(), 1);
        assert_eq!(list[0]["remoteTaskId"], id);
        assert_eq!(list[0]["harness"], "fake");
        client.close("closed");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn task_open_validates_selections_and_never_permissions() {
        let mut f = Fixture::new(3);
        f.peer("leader-box", "worker");
        let client = f.connect(1, None).await;
        let chosen = client.request("task.open", open_with(&f.root, "selected", json!({"model":"fake/slow","thinkingLevel":"high"}))).await.unwrap();
        assert_eq!(chosen["config"]["model"], "fake/slow");
        assert_eq!(chosen["config"]["thinkingLevel"], "high");
        assert!(chosen["config"]["models"].is_array());
        assert_eq!(chosen["config"]["permissionMode"], "acceptEdits");
        let by_id = client.request("task.open", open_with(&f.root, "selected-id", json!({"model":"slow"}))).await.unwrap();
        assert_eq!(by_id["config"]["model"], "fake/slow");
        for (id, extra) in [("unknown-model",json!({"model":"not/offered"})),("unknown-level",json!({"thinkingLevel":"impossible"})),("permissions",json!({"permissionMode":"bypassPermissions"}))] {
            let error = client.request("task.open", open_with(&f.root, id, extra)).await.unwrap_err();
            assert_eq!(error.code(), "invalid_params");
        }
        let unknown_harness = client.request("task.open", open_with(&f.root, "bad-harness", json!({"harness":"pi"}))).await.unwrap_err();
        assert_eq!(unknown_harness.code(), "denied");
        let mut unavailable = Fixture::new(1);
        unavailable.peer("leader-box", "worker");
        unavailable.settings.lock().unwrap().policies.get_mut("worker").unwrap().harnesses = vec!["unavailable".into()];
        unavailable.discovery = Arc::new(NoFakeDiscovery);
        unavailable.host = Arc::new(MeshTaskHost::new(unavailable.chats.clone(), vec![Arc::new(FakeAdapter::new(Some("unavailable"), None)) as Arc<dyn Adapter>], unavailable.discovery.clone(), unavailable.root.clone()));
        let no_client = unavailable.connect(1, None).await;
        assert_eq!(no_client.request("task.open", open_with(&unavailable.root, "unavailable", json!({"harness":"unavailable"}))).await.unwrap_err().code(), "denied");
        assert!(no_client.request("task.list", json!({})).await.unwrap().as_array().unwrap().is_empty());
        assert!(unavailable.chats.list().is_empty());
        no_client.close("closed");
        let hopped = client.request("task.open", open_with(&f.root, "hopped", json!({"hops":1}))).await.unwrap_err();
        assert_eq!(hopped.code(), "hop_limit");
        assert_eq!(f.chats.list().len(), 2);
        client.close("closed");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn task_prompt_maps_modes_into_the_real_chat_queue() {
        let mut f = Fixture::new(2);
        f.peer("leader-box", "worker");
        let events = Arc::new(std::sync::Mutex::new(Vec::new()));
        let client = f.connect(1, Some(notifications(events.clone()))).await;
        let opened = client.request("task.open", f.open("modes")).await.unwrap();
        let id = opened["remoteTaskId"].as_str().unwrap().to_string();
        client.request("task.attach", json!({"remoteTaskId":id,"afterSeq":0})).await.unwrap();
        client.request("task.prompt", json!({"remoteTaskId":id,"text":"slow regular work","mode":"prompt"})).await.unwrap();
        f.running(1, &id).await;
        kind(&events, &id, "busy").await;
        client.request("task.prompt", json!({"remoteTaskId":id,"text":"steer this now","mode":"steer"})).await.unwrap();
        client.request("task.prompt", json!({"remoteTaskId":id,"text":"do this next","mode":"followUp"})).await.unwrap();
        matching_event(&events, &json!({"remoteTaskId":id,"seq":5,"event":{"type":"queue","queue":{"steering":["steer this now"],"followUp":["do this next"]}}})).await;
        kind(&events, &id, "assistant_delta").await;
        let bad = client.request("task.prompt", json!({"remoteTaskId":id,"text":"secret mode","mode":"bypass"})).await.unwrap_err();
        assert_eq!(bad.code(), "invalid_params");
        f.idle(1, &id).await;
        client.close("closed");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn task_cap_is_per_peer_and_policy_refusals_create_no_chat() {
        let mut f = Fixture::new(1);
        f.peer("leader-box", "worker");
        f.peer("other-box", "peer");
        f.settings.lock().unwrap().policies.get_mut("peer").unwrap().harnesses = vec!["fake".into()];
        let client = f.connect(1, None).await;
        assert_eq!(client.request("task.open", open_with(&f.root, "bad-ceiling", json!({"ceiling":"full-access"}))).await.unwrap_err().code(), "invalid_params");
        let first = client.request("task.open", f.open("first")).await.unwrap();
        let reopened = client.request("task.open", f.open("first")).await.unwrap();
        assert_eq!(first["remoteTaskId"], reopened["remoteTaskId"]);
        assert_eq!(client.request("task.open", f.open("second")).await.unwrap_err().code(), "limit");
        let other = f.connect(2, None).await;
        let denied = other.request("task.open", f.open("other")).await.unwrap_err();
        assert_eq!(denied.code(), "needs_approval");
        f.allow(2, "worker");
        assert_eq!(other.request("task.prompt", json!({"remoteTaskId":first["remoteTaskId"],"text":"not yours","mode":"prompt"})).await.unwrap_err().code(), "not_found");
        assert_eq!(other.request("task.prompt", json!({"remoteTaskId":first["remoteTaskId"],"text":"not yours","mode":"steer"})).await.unwrap_err().code(), "not_found");
        assert_eq!(other.request("task.attach", json!({"remoteTaskId":first["remoteTaskId"],"afterSeq":0})).await.unwrap_err().code(), "not_found");
        assert_eq!(other.request("task.list", json!({})).await.unwrap().as_array().unwrap().len(), 0);
        f.allow(2, "peer");
        assert_eq!(other.request("task.list", json!({})).await.unwrap_err().code(), "needs_approval");
        assert_eq!(f.chats.list().len(), 1);
        client.close("closed");
        other.close("closed");
        let node = node_id_of(f.identities[2].public_key());
        assert!(f.host.prompt(&node, first["remoteTaskId"].as_str().unwrap(), "not yours", "prompt").await.is_err());
        assert!(f.host.subscribe(&node, first["remoteTaskId"].as_str().unwrap(), 0).is_err());
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_later_link_reattaches_without_losing_or_duplicating_events() {
        let mut f = Fixture::new(1);
        f.peer("leader-box", "worker");
        let first = f.connect(1, None).await;
        let opened = first.request("task.open", f.open("recover")).await.unwrap();
        let id = opened["remoteTaskId"].as_str().unwrap().to_string();
        first.request("task.prompt", json!({"remoteTaskId":id,"text":"hello first link","mode":"prompt"})).await.unwrap();
        let mut sub = f.host.subscribe(&node_id_of(f.identities[1].public_key()), &id, 0).unwrap();
        tokio::time::timeout(Duration::from_secs(5), async {
            while !matches!(sub.recv().await.map(|event| event.event), Ok(awui_harness::types::HarnessEvent::Settled)) {}
        }).await.unwrap();
        let events = Arc::new(std::sync::Mutex::new(Vec::new()));
        let second = f.connect(1, Some(notifications(events.clone()))).await;
        let attached = second.request("task.attach", json!({"remoteTaskId":id,"afterSeq":0})).await.unwrap();
        let replayed = attached["replayed"].as_u64().unwrap() as usize;
        assert!(replayed > 0);
        let replay = event(&events, replayed).await;
        assert!(replay.iter().map(|event| event["seq"].as_u64().unwrap()).eq(1..=replayed as u64));
        second.request("task.prompt", json!({"remoteTaskId":id,"text":"hello second link","mode":"prompt"})).await.unwrap();
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                if events.lock().unwrap()[replayed..].iter().any(|event| event["event"]["type"] == "settled") { break; }
                tokio::task::yield_now().await;
            }
        }).await.unwrap();
        let live = events.lock().unwrap()[replayed..].to_vec();
        assert!(live.iter().all(|event| event["seq"].as_u64().unwrap() > replayed as u64));
        assert_eq!(live.iter().filter(|event| event["event"]["type"] == "settled").count(), 1);
        first.close("closed");
        second.close("closed");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn malformed_tasks_stay_bounded_and_a_replaced_tail_never_duplicates_live() {
        let mut f = Fixture::new(1);
        f.peer("leader-box", "worker");
        let events = Arc::new(std::sync::Mutex::new(Vec::new()));
        let client = f.connect(1, Some(notifications(events.clone()))).await;
        let mut oversized = f.open("too-long");
        oversized["clientRequestId"] = json!("x".repeat(257));
        assert_eq!(client.request("task.open", oversized).await.unwrap_err().code(), "invalid_params");
        let mut short_id = f.open("too-long-id");
        short_id["clientRequestId"] = json!("x".repeat(257));
        assert_eq!(client.request("task.open", short_id).await.unwrap_err().code(), "invalid_params");
        let mut ceiling = f.open("bad-ceiling");
        ceiling["ceiling"] = json!("full-access");
        assert_eq!(client.request("task.open", ceiling).await.unwrap_err().code(), "invalid_params");
        assert_eq!(client.request("task.list", json!({"extra":true})).await.unwrap_err().code(), "invalid_params");
        assert_eq!(client.request("task.attach", json!({"remoteTaskId":"missing","afterSeq":0})).await.unwrap_err().code(), "not_found");
        let opened = client.request("task.open", f.open("replacements")).await.unwrap();
        let id = opened["remoteTaskId"].as_str().unwrap().to_string();
        client.request("task.prompt", json!({"remoteTaskId":id,"text":"first normal turn","mode":"prompt"})).await.unwrap();
        let mut sub = f.host.subscribe(&node_id_of(f.identities[1].public_key()), &id, 0).unwrap();
        tokio::time::timeout(Duration::from_secs(5), async {
            while !matches!(sub.recv().await.map(|event| event.event), Ok(awui_harness::types::HarnessEvent::Settled)) {}
        }).await.unwrap();
        let attached = client.request("task.attach", json!({"remoteTaskId":id,"afterSeq":u64::MAX})).await.unwrap();
        assert_eq!(attached["gap"], true);
        let last = f.host.list(&node_id_of(f.identities[1].public_key()))[0].last_seq;
        client.request("task.attach", json!({"remoteTaskId":id,"afterSeq":last})).await.unwrap();
        client.request("task.prompt", json!({"remoteTaskId":id,"text":"another turn","mode":"prompt"})).await.unwrap();
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                if events.lock().unwrap().iter().any(|event| event["event"]["type"] == "settled" && event["seq"].as_u64() > Some(last)) { break; }
                tokio::task::yield_now().await;
            }
        }).await.unwrap_or_else(|error| panic!("the live event after reattach is missing: {error}; events: {:?}", events.lock().unwrap()));
        assert_eq!(events.lock().unwrap().iter().filter(|event| event["event"]["type"] == "settled").count(), 1);
        client.close("closed");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn incapable_harness_steering_is_refused_by_the_real_chat() {
        let root = std::env::temp_dir().join(format!("awui-mesh-no-steer-{}", rand::random::<u64>()));
        tokio::fs::create_dir_all(&root).await.unwrap();
        let server = Arc::new(Identity::generate());
        let client_identity = Identity::generate();
        let pins = PinBook::new(root.join("pins.json"));
        pins.set_inbound(*client_identity.public_key(), "leader-box", "worker", "accept", 1).unwrap();
        let settings = mesh(&root);
        struct Both;
        impl Discovery for Both {
            fn available<'a>(&'a self, id: &'a str) -> Pin<Box<dyn Future<Output = bool> + Send + 'a>> { Box::pin(async move { id == "fake" }) }
        }
        let chats = Arc::new(Chats::new());
        let mut capabilities = FakeAdapter::default().capabilities();
        capabilities.supports_steer = false;
        capabilities.supports_model_selection = false;
        let host = Arc::new(MeshTaskHost::new(chats.clone(), vec![Arc::new(LimitedAdapter { id:"fake".into(), capabilities }) as Arc<dyn Adapter>], Arc::new(Both), root.clone()));
        let hook: Hook = Arc::new({ let pins = pins.clone(); let path = root.join("peers.json"); move || Ok(Settings { settings:settings.clone(), pins:pins.clone(), peers_file:path.clone() }) });
        let service = Arc::new(MeshService::new(server.clone(), "target-box".into(), root.clone(), hook).with_discovery(Arc::new(Both)).with_task_host(host.clone()));
        let (client_stream, server_stream) = tokio::io::duplex(4096);
        let serving = tokio::spawn(serve_link(service, server_stream));
        let client = StreamPeer::new(client_stream, false, None, None);
        client_handshake(&client, &client_identity, "leader-box", 0, Some(server.public_key()), false, &[]).await.unwrap();
        let opened = client.request("task.open", json!({"clientRequestId":"unsupported","harness":"fake","cwd":root.to_string_lossy(),"hops":0})).await.unwrap();
        let id = opened["remoteTaskId"].as_str().unwrap().to_string();
        client.request("task.prompt", json!({"remoteTaskId":id,"text":"slow work","mode":"prompt"})).await.unwrap();
        let node = node_id_of(client_identity.public_key());
        tokio::time::timeout(Duration::from_secs(5), async {
            while host.list(&node).iter().any(|task| task.remote_task_id == id && task.state != Status::Running) { tokio::task::yield_now().await; }
        }).await.unwrap();
        let refused = client.request("task.prompt", json!({"remoteTaskId":id,"text":"steer it","mode":"steer"})).await.unwrap_err();
        assert_eq!(refused.code(), "invalid_params");
        for chat in chats.list() { chat.dispose("test finished"); }
        client.close("closed");
        serving.abort();
        tokio::fs::remove_dir_all(root).await.unwrap();
    }
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn unsupported_open_options_are_refused_before_launch() {
        let root = std::env::temp_dir().join(format!("awui-mesh-refused-open-{}", rand::random::<u64>()));
        tokio::fs::create_dir_all(&root).await.unwrap();
        let server = Arc::new(Identity::generate());
        let client_identity = Identity::generate();
        let pins = PinBook::new(root.join("pins.json"));
        pins.set_inbound(*client_identity.public_key(), "leader-box", "worker", "accept", 1).unwrap();
        let mut settings = mesh(&root);
        let policy = settings.policies.get_mut("worker").unwrap();
        policy.harnesses = vec!["fake-no-model".into(), "fake-no-ro".into()];
        policy.roots.push(root.to_string_lossy().into_owned());
        struct Both;
        impl Discovery for Both {
            fn available<'a>(&'a self, id: &'a str) -> Pin<Box<dyn Future<Output = bool> + Send + 'a>> { Box::pin(async move { matches!(id, "fake-no-model" | "fake-no-ro") }) }
        }
        let chats = Arc::new(Chats::new());
        let mut no_model = FakeAdapter::default().capabilities();
        no_model.supports_model_selection = false;
        let mut no_ro = no_model.clone();
        no_ro.supports_read_only_open = false;
        let host = Arc::new(MeshTaskHost::new(chats.clone(), vec![
            Arc::new(LimitedAdapter { id:"fake-no-model".into(), capabilities:no_model }) as Arc<dyn Adapter>,
            Arc::new(LimitedAdapter { id:"fake-no-ro".into(), capabilities:no_ro }) as Arc<dyn Adapter>,
        ], Arc::new(Both), root.clone()));
        let hook: Hook = Arc::new({ let pins = pins.clone(); let path = root.join("peers.json"); move || Ok(Settings { settings:settings.clone(), pins:pins.clone(), peers_file:path.clone() }) });
        let service = Arc::new(MeshService::new(server.clone(), "target-box".into(), root.clone(), hook).with_discovery(Arc::new(Both)).with_task_host(host.clone()));
        let (client_stream, server_stream) = tokio::io::duplex(4096);
        let serving = tokio::spawn(serve_link(service, server_stream));
        let client = StreamPeer::new(client_stream, false, None, None);
        client_handshake(&client, &client_identity, "leader-box", 0, Some(server.public_key()), false, &[]).await.unwrap();
        for extra in [json!({"harness":"fake-no-model","model":"fake/slow"}), json!({"harness":"fake-no-ro","ceiling":"read-only"})] {
            let mut params = json!({"clientRequestId":"refused","hops":0,"cwd":root.to_string_lossy()});
            params.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
            let error = client.request("task.open", params).await.unwrap_err();
            assert!(matches!(error.code(), "denied" | "invalid_params"));
        }
        assert!(chats.list().is_empty());
        assert!(host.list(&node_id_of(client_identity.public_key())).is_empty());
        client.close("closed");
        serving.abort();
        tokio::fs::remove_dir_all(root).await.unwrap();
    }
    }
}
