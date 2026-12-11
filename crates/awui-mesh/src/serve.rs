//! The serving half of awui-mesh/1 over a byte stream. No HTTP or real transport here.
//! Every post-auth request re-reads pins, peers and policies. Task execution is deliberately
//! not enabled until its delegated, peer-owned host is implemented.

use std::{collections::BTreeMap, path::PathBuf, sync::Arc};
use serde_json::{Value, json};
use crate::{audit::{AuditEntry, AuditLog}, config::MeshSettings, handshake::ServerHandshake, host::{Discovery, FsReadParams, NoHarnesses, fs_read, peer_info}, identity::{Identity, node_id_of}, policy::{Decision, Policy}, rpc::{MeshError, StreamPeer}, store::{PeerStore, PinBook}};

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
}
impl MeshService {
    pub fn new(identity: Arc<Identity>, name: String, home: PathBuf, settings: Hook) -> Self {
        Self { identity, name, home, settings, discovery: Arc::new(NoHarnesses), audit: AuditLog::new(None), clock: Arc::new(now_ms), binding: vec![] }
    }
    pub fn with_discovery(mut self, discovery: Arc<dyn Discovery>) -> Self { self.discovery = discovery; self }
    pub fn with_audit(mut self, audit: AuditLog) -> Self { self.audit = audit; self }
    pub fn with_clock(mut self, clock: Arc<dyn Fn() -> i64 + Send + Sync>) -> Self { self.clock = clock; self }
    pub fn with_binding(mut self, binding: Vec<u8>) -> Self { self.binding = binding; self }


    fn load(&self) -> Result<Settings, MeshError> { (self.settings)().map_err(|_| MeshError::new("internal_error", "internal error")) }
    fn policy(&self, loaded: &Settings, key: &[u8; 32]) -> Result<(bool, String, Policy), MeshError> {
        let identity = loaded.pins.snapshot().map_err(|_| MeshError::new("internal_error", "internal error"))?;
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

/// Per-link serving state; the handshake and the authenticated client never leak to another link.
struct LinkService { service: Arc<MeshService>, handshake: ServerHandshake, pending_recorded: bool }
impl LinkService {
    fn new(service: Arc<MeshService>) -> Self {
        let handshake = ServerHandshake::new(service.identity.clone(), service.name.clone(), service.binding.clone());
        Self { service, handshake, pending_recorded: false }
    }
    async fn call(&mut self, method: String, params: Value) -> Result<Value, MeshError> {
        let caller = self.handshake.client().map(|client| client.name.clone());
        let target = params.get("path").and_then(Value::as_str).map(str::to_string);
        let result = self.route(method.clone(), params).await;
        if !matches!(method.as_str(), "peer.hello" | "peer.auth" | "peer.ping") {
            let decision = match &result { Err(error) if error.code() == "needs_approval" => "ask", Err(error) if error.code() == "internal_error" => "error", Err(_) => "deny", Ok(_) => "allow" };
            let outcome = match &result {
                Ok(value) => value.get("data").and_then(Value::as_str).map(|data| format!("{} bytes", STANDARD.decode(data).map_or(0, |bytes| bytes.len()))),
                Err(error) => Some(error.message().to_string()),
            };
            self.service.audit(caller, &method, target, decision, outcome);
        }
        result
    }

    async fn route(&mut self, method: String, params: Value) -> Result<Value, MeshError> {
        let loaded = self.service.load()?;
        if !loaded.settings.enabled { return Err(MeshError::new("mesh_off", "The mesh is off on this node")); }
        match method.as_str() {
            "peer.hello" => return self.handshake.hello(&params).map_err(MeshError::from),
            "peer.auth" => {
                let loaded_before = loaded.clone();
                let service = self.service.clone();
                let seen = std::sync::Arc::new(std::sync::Mutex::new(None));
                let seen_auth = seen.clone();
                let result = self.handshake.auth(&params, move |key, name: String| {
                    let loaded = loaded_before.clone();
                    let service = service.clone();
                    let seen = seen_auth.clone();
                    async move {
                        *seen.lock().unwrap_or_else(|error| error.into_inner()) = Some((key, name));
                        match service.policy(&loaded, &key) { Ok((paired, policy, _)) => (paired, policy), Err(_) => (false, "none".into()) }
                    }
                }).await;
                if let Some((key, name)) = seen.lock().unwrap_or_else(|error| error.into_inner()).take() {
                    let (paired, _, _) = self.service.policy(&loaded, &key)?;
                    if !paired && !self.pending_recorded { self.pending_recorded = true; self.service.add_pending(&loaded, key, &name); }
                }
                return result.map_err(MeshError::from);
            },
            _ => {}
        }
        let Some(client) = self.handshake.client().cloned() else { return Err(MeshError::new("not_paired", "The handshake must complete before any other method")); };
        let (paired, _, policy) = self.service.policy(&loaded, &client.public_key)?;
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
                let hops = params.get("hops").and_then(Value::as_u64).unwrap_or(0);
                if hops > 0 { Err(MeshError::new("hop_limit", "hops reached max_hops; a remote task can never start another remote task")) } else { Err(MeshError::new("method_not_found", "no method \"task.open\" is served: the peer-owned task host is not ported")) }
            },
            _ => Err(MeshError::new("method_not_found", format!("no method \"{method}\" is served"))),
        }
    }
}

/// Public per-link entry: the closure moves one LinkService across awaited wire calls.
pub async fn serve_link<T: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static>(service: Arc<MeshService>, stream: T) -> String {
    let link = Arc::new(tokio::sync::Mutex::new(LinkService::new(service.clone())));
    let peer_slot = Arc::new(std::sync::OnceLock::<crate::rpc::StreamControl>::new());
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
    let _ = peer_slot.set(peer.control());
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

    fn mesh(root: &std::path::Path) -> MeshSettings {
        let text = format!("enabled: true\npolicies:\n  worker:\n    roots: ['{}']\n    harnesses: ['fake']\n", root.to_string_lossy());
        parse_mesh(&serde_norway::from_str(&text).unwrap()).unwrap().unwrap().effective()
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn real_signed_lines_discover_and_read_then_refuse_unsupported_work() {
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
        assert_eq!(task.as_value()["code"], -32601);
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
}
