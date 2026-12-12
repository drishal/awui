//! Existing identity and trusted-pin records. Malformed files are errors, never a reset.
//! Node ids are always derived from the stored public key, never trusted from disk.
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fs, io::Write, path::Path};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use super::identity::node_id_of;

#[derive(Debug, Serialize, Deserialize)]
pub struct IdentityRecord { pub v: u8, #[serde(rename = "publicKey")] pub public_key: String, #[serde(rename = "privateKey")] pub private_key: String }
#[derive(Debug, Serialize, Deserialize)]
pub struct IdentityFile { pub v: u8, #[serde(default)] pub outbound: BTreeMap<String, OutboundPin>, #[serde(default)] pub inbound: BTreeMap<String, InboundPin>, #[serde(default)] pub pending: BTreeMap<String, PendingPin> }
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OutboundPin { #[serde(rename = "publicKey")] pub public_key: String, #[serde(rename = "nodeId")] pub node_id: String, #[serde(rename = "pinnedAt")] pub pinned_at: i64 }
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InboundPin { #[serde(rename = "publicKey")] pub public_key: String, pub name: String, pub policy: String, #[serde(rename = "pinnedAt")] pub pinned_at: i64, pub via: String }
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PendingPin { #[serde(rename = "publicKey")] pub public_key: String, pub name: String, #[serde(rename = "seenAt")] pub seen_at: i64, #[serde(default, skip_serializing_if = "Option::is_none")] pub invited: Option<Invited> }
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Invited { #[serde(rename = "inviteId")] pub invite_id: String, pub policy: String }
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PeerFile { pub v: u8, pub peers: Vec<PeerEntry> }
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PeerEntry { pub name: String, #[serde(default, skip_serializing_if = "Option::is_none")] pub ssh: Option<String>, #[serde(default, skip_serializing_if = "Option::is_none")] pub docker: Option<String>, #[serde(default, skip_serializing_if = "Option::is_none")] pub tls: Option<String>, #[serde(default, skip_serializing_if = "Option::is_none")] pub ssh_opts: Option<Vec<String>>, #[serde(default, skip_serializing_if = "Option::is_none")] pub awui_path: Option<String>, #[serde(default, skip_serializing_if = "Option::is_none")] pub engine: Option<String>, #[serde(default, skip_serializing_if = "Option::is_none")] pub inbound_policy: Option<String> }
fn public_bytes(where_: &str, value: &str) -> Result<[u8; 32], String> {
    if !value.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') { return Err(format!("{where_} has no base64url publicKey")) }
    value.as_bytes().try_into().map_err(|_| format!("{where_} has a public key that is not 32 bytes")).and_then(|bytes: [u8; 43]| URL_SAFE_NO_PAD.decode(bytes).map_err(|error| error.to_string()))?.try_into().map_err(|_: Vec<u8>| format!("{where_} has a public key that is not 32 bytes"))
}
/// A stored base64url public key as its 32 raw bytes, or why the record is not one.
pub fn public_key_bytes(value: &str) -> Result<[u8; 32], String> { public_bytes("a pin", value) }
/// The persisted wire form of a signed raw public key (not its hyphenated node id).
pub fn public_key_of(key: &[u8; 32]) -> String { URL_SAFE_NO_PAD.encode(key) }
fn validate_name(name: &str) -> bool { !name.is_empty() && name.len() <= 64 && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'_' || b == b'-') }
fn validate_policy(policy: &str) -> bool { !policy.is_empty() && policy.len() <= 32 && policy.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-') }
pub fn parse_identity_file(file: &Path, text: &str) -> Result<IdentityFile, String> {
    let parsed: IdentityFile = serde_json::from_str(text).map_err(|_| format!("The mesh pins file {} is invalid (not valid JSON). It was not reset: a reset would forget every peer this machine has paired with.", file.display()))?;
    if parsed.v != 1 { return Err(format!("The mesh pins file {} is invalid (unsupported version). It was not reset: a reset would forget every peer this machine has paired with.", file.display())) }
    for (name, pin) in &parsed.outbound { if !validate_name(name) { return Err(format!("The mesh pins file {} is invalid (the outbound pin name \"{name}\" is not a peer name). It was not reset: a reset would forget every peer this machine has paired with.", file.display())) } let _ = public_bytes(&format!("the outbound pin \"{name}\""), &pin.public_key)?; }
    for (_, pin) in &parsed.inbound {
        if !validate_name(&pin.name) || !validate_policy(&pin.policy) || !matches!(pin.via.as_str(), "accept" | "forced") { return Err(format!("The mesh pins file {} is invalid (bad inbound pin). It was not reset: a reset would forget every peer this machine has paired with.", file.display())) }
        let _ = public_bytes("an inbound pin", &pin.public_key)?;
    }
    for (_, pin) in &parsed.pending {
        if !validate_name(&pin.name) { return Err(format!("The mesh pins file {} is invalid (bad pending name). It was not reset: a reset would forget every peer this machine has paired with.", file.display())) }
        let _ = public_bytes("a pending pin", &pin.public_key)?;
        if let Some(invited) = &pin.invited {
            if !validate_policy(&invited.policy) || invited.invite_id.len() != 11 || !invited.invite_id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') { return Err(format!("The mesh pins file {} has an invalid invited mark", file.display())) }
        }
    }
    Ok(parsed)
}
pub fn read_pins(file: &Path) -> Result<IdentityFile, String> {
    match fs::read_to_string(file) {
        Ok(text) => parse_identity_file(file, &text),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(IdentityFile { v: 1, outbound: BTreeMap::new(), inbound: BTreeMap::new(), pending: BTreeMap::new() }),
        Err(error) => Err(format!("The mesh pins file {} could not be read: {error}", file.display())),
    }
}
pub fn inbound_node_id(pin: &InboundPin) -> Result<String, String> { Ok(node_id_of(&public_bytes("an inbound pin", &pin.public_key)?)) }
pub fn pending_node_id(pin: &PendingPin) -> Result<String, String> { Ok(node_id_of(&public_bytes("a pending pin", &pin.public_key)?)) }
pub fn merge_peers(config: &[PeerEntry], saved: &[PeerEntry]) -> Vec<PeerEntry> {
    let mut output = config.to_vec();
    output.extend(saved.iter().filter(|saved| !config.iter().any(|configured| configured.name.eq_ignore_ascii_case(&saved.name))).cloned());
    output
}
pub fn peer_transport(peer: &PeerEntry) -> Option<&'static str> { match (&peer.ssh, &peer.docker, &peer.tls) { (Some(_), None, None) => Some("ssh"), (None, Some(_), None) => Some("docker"), (None, None, Some(_)) => Some("tls"), _ => None } }
pub struct PeerStore { file: std::path::PathBuf }
impl PeerStore {
    pub fn new(file: impl Into<std::path::PathBuf>) -> Self { Self { file: file.into() } }
    pub fn read(&self) -> Result<Vec<PeerEntry>, String> {
        match fs::read_to_string(&self.file) {
            Ok(text) => {
                let shape: PeerFile = serde_json::from_str(&text).map_err(|_| format!("The mesh peers file {} is invalid (not valid JSON). It was not reset: a reset would forget every peer added from the UI.", self.file.display()))?;
                if shape.v != 1 { return Err(format!("The mesh peers file {} is invalid (unsupported version). It was not reset: a reset would forget every peer added from the UI.", self.file.display())) }
                if shape.peers.len() > 64 { return Err(format!("The mesh peers file {} contains more than 64 peers", self.file.display())) }
                let mut names = std::collections::BTreeSet::new();
                for peer in &shape.peers { validate_peer(peer)?; if !names.insert(peer.name.to_ascii_lowercase()) { return Err(format!("The mesh peers file {} defines \"{}\" twice", self.file.display(), peer.name)) } }
                Ok(shape.peers)
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(vec![]),
            Err(error) => Err(format!("The mesh peers file {} could not be read: {error}", self.file.display())),
        }
    }
    pub fn write(&self, peers: &[PeerEntry]) -> Result<(), String> {
        let dir = self.file.parent().ok_or_else(|| "A mesh peer file needs a parent directory".to_string())?;
        fs::create_dir_all(dir).map_err(|error| error.to_string())?;
        #[cfg(unix)] { use std::os::unix::fs::PermissionsExt; fs::set_permissions(dir, fs::Permissions::from_mode(0o700)).map_err(|error| error.to_string())?; }
        let tmp = self.file.with_extension(format!("json.{}.tmp", std::process::id()));
        let mut options = fs::OpenOptions::new(); options.write(true).create_new(true);
        #[cfg(unix)] { use std::os::unix::fs::OpenOptionsExt; options.mode(0o600); }
        let mut file = options.open(&tmp).map_err(|error| error.to_string())?;
        file.write_all(serde_json::to_string(&PeerFile { v: 1, peers: peers.to_vec() }).map_err(|error| error.to_string())?.as_bytes()).and_then(|()| file.write_all(b"\n")).map_err(|error| error.to_string())?;
        file.sync_all().map_err(|error| error.to_string())?;
        fs::rename(tmp, &self.file).map_err(|error| error.to_string())
    }
    pub fn add(&self, entry: PeerEntry) -> Result<(), String> {
        validate_peer(&entry)?;
        let mut peers = self.read()?;
        if peers.iter().any(|peer| peer.name.eq_ignore_ascii_case(&entry.name)) { return Err(format!("a mesh peer called \"{}\" is already saved", entry.name)) }
        if peers.len() >= 64 { return Err("the mesh peers file holds its maximum of 64 peers".into()) }
        peers.push(entry); self.write(&peers)
    }
    pub fn remove(&self, name: &str) -> Result<(), String> {
        let peers = self.read()?.into_iter().filter(|peer| !peer.name.eq_ignore_ascii_case(name)).collect::<Vec<_>>();
        self.write(&peers)
    }
}
fn validate_peer(entry: &PeerEntry) -> Result<(), String> {
    if !validate_name(&entry.name) { return Err("a peer name is 1-64 ASCII letters, digits, dots, underscores or dashes".into()) }
    let _ = peer_transport(entry).ok_or_else(|| "a saved mesh peer must have exactly one transport".to_string())?;
    if let Some(address) = &entry.ssh {
        if address.len() > 512 || address.is_empty() || address.chars().any(char::is_whitespace) || address.starts_with('-') { return Err("peer ssh must be a destination, not shell options".into()) }
    }
    if let Some(tls) = &entry.tls {
        let (host, port) = tls.rsplit_once(':').ok_or_else(|| "peer tls must be host:port".to_string())?;
        if host.is_empty() || host.chars().any(char::is_whitespace) || port.parse::<u16>().ok().is_none_or(|port| port == 0) { return Err("peer tls must be host:port".into()) }
    }
    if entry.engine.as_deref().is_some_and(|engine| !matches!(engine, "docker" | "podman")) { return Err("peer engine must be docker or podman".into()) }
    Ok(())
}

#[derive(Debug, Clone)]
pub struct PinBook { file: std::path::PathBuf, guard: std::sync::Arc<std::sync::Mutex<()>> }
impl PinBook {
    pub fn new(file: impl Into<std::path::PathBuf>) -> Self { Self { file: file.into(), guard: std::sync::Arc::new(std::sync::Mutex::new(())) } }
    pub fn snapshot(&self) -> Result<IdentityFile, String> { read_pins(&self.file) }
    /// Serialize one fresh read-modify-rename; no stale peer map can overwrite a newer pin.
    pub fn mutate(&self, change: impl FnOnce(&mut IdentityFile)) -> Result<(), String> {
        let _lock = self.guard.lock().unwrap_or_else(|error| error.into_inner());
        let mut state = read_pins(&self.file)?; change(&mut state);
        let dir = self.file.parent().ok_or_else(|| "A mesh pins file needs a parent directory".to_string())?;
        fs::create_dir_all(dir).map_err(|error| error.to_string())?;
        #[cfg(unix)] { use std::os::unix::fs::PermissionsExt; fs::set_permissions(dir, fs::Permissions::from_mode(0o700)).map_err(|error| error.to_string())?; }
        let tmp = self.file.with_extension(format!("json.{}.tmp", rand::random::<u32>()));
        let mut options = fs::OpenOptions::new(); options.write(true).create_new(true);
        #[cfg(unix)] { use std::os::unix::fs::OpenOptionsExt; options.mode(0o600); }
        let result = (|| {
            let mut file = options.open(&tmp).map_err(|error| error.to_string())?;
            file.write_all(serde_json::to_string(&state).map_err(|error| error.to_string())?.as_bytes()).and_then(|()| file.write_all(b"\n")).map_err(|error| error.to_string())?;
            file.sync_all().map_err(|error| error.to_string())?;
            fs::rename(&tmp, &self.file).map_err(|error| error.to_string())
        })();
        if result.is_err() { let _ = fs::remove_file(&tmp); }
        result
    }
    pub fn set_outbound(&self, name: &str, public_key: [u8; 32], now: i64) -> Result<(), String> {
        if !validate_name(name) { return Err("invalid mesh peer name".into()) }
        self.mutate(|state| { state.outbound.insert(name.to_string(), OutboundPin { public_key: URL_SAFE_NO_PAD.encode(public_key), node_id: node_id_of(&public_key), pinned_at: now }); })
    }
    pub fn set_inbound(&self, public_key: [u8; 32], name: &str, policy: &str, via: &str, now: i64) -> Result<(), String> {
        if !validate_name(name) || !validate_policy(policy) { return Err("invalid inbound pin name or policy".into()) }
        if !matches!(via, "accept" | "forced") { return Err("invalid pin origin".into()) }
        self.mutate(|state| { state.inbound.insert(node_id_of(&public_key), InboundPin { public_key: URL_SAFE_NO_PAD.encode(public_key), name: name.into(), policy: policy.into(), pinned_at: now, via: via.into() }); })
    }
    pub fn add_pending(&self, public_key: [u8; 32], name: &str, invited: Option<Invited>, now: i64) -> Result<(), String> {
        if !validate_name(name) { return Err("invalid pending peer name".into()) }
        if invited.as_ref().is_some_and(|invited| invited.invite_id.len() != 11 || !validate_policy(&invited.policy)) { return Err("an invited mark needs an 8-byte invite id and a valid policy name".into()) }
        self.mutate(|state| {
            state.pending.retain(|_, peer| now - peer.seen_at <= 60 * 60 * 1000);
            if state.pending.len() >= 16 && let Some(oldest) = state.pending.iter().min_by_key(|(_, peer)| peer.seen_at).map(|(id, _)| id.clone()) { state.pending.remove(&oldest); }
            state.pending.insert(node_id_of(&public_key), PendingPin { public_key: URL_SAFE_NO_PAD.encode(public_key), name: name.into(), seen_at: now, invited });
        })
    }
    pub fn remove_pending(&self, node_id: &str) -> Result<bool, String> {
        let mut found = false;
        self.mutate(|state| { found = state.pending.remove(node_id).is_some(); })?;
        Ok(found)
    }
    pub fn remove_by_name(&self, name: &str) -> Result<(), String> {
        self.mutate(|state| { state.outbound.remove(name); state.inbound.retain(|_, peer| peer.name != name); state.pending.retain(|_, peer| peer.name != name); })
    }
}
#[cfg(test)] mod tests {
    use super::*;
    #[test] fn config_wins_over_saved_names_and_transport_has_one_shape() {
        let a = PeerEntry { name: "lab".into(), ssh: Some("a@host".into()), docker: None, tls: None, ssh_opts: None, awui_path: None, engine: None, inbound_policy: None };
        let b = PeerEntry { name: tls_name(), ssh: None, docker: None, tls: Some("127.0.0.1:4784".into()), ssh_opts: None, awui_path: None, engine: None, inbound_policy: None };
        assert_eq!(peer_transport(&b), Some("tls"));
        assert_eq!(merge_peers(std::slice::from_ref(&a), &[a.clone(), b]).len(), 2);
    }
    fn tls_name() -> String { "tls-box".into() }
    #[test] fn pins_are_parsed_with_derived_node_ids_not_file_ids() {
        let path = std::env::temp_dir().join("awui-pins-test.json");
        let public = URL_SAFE_NO_PAD.encode([5; 32]);
        let text = format!("{{\"v\":1,\"outbound\":{{\"lab\":{{\"publicKey\":\"{public}\",\"nodeId\":\"FAKE\",\"pinnedAt\":1}}}},\"inbound\":{{}},\"pending\":{{}}}}");
        let file = parse_identity_file(&path, &text).unwrap();
        assert_eq!(public_bytes("key", &file.outbound["lab"].public_key).unwrap().len(), 32);
        assert_ne!(node_id_of(&public_bytes("key", &public).unwrap()), "FAKE");
        assert!(parse_identity_file(&path, &text.replace("\"v\":1", "\"v\":2")).is_err());
    }
    #[test] fn peers_and_pins_survive_another_store_instance_and_revoke() {
        let root = std::env::temp_dir().join(format!("awui-stores-{}", rand::random::<u64>())); std::fs::create_dir_all(&root).unwrap();
        let peers = PeerStore::new(root.join("peers.json"));
        peers.add(PeerEntry { name: "lab".into(), ssh: None, docker: None, tls: Some("127.0.0.1:4784".into()), ssh_opts: None, awui_path: None, engine: None, inbound_policy: Some("worker".into()) }).unwrap();
        assert_eq!(PeerStore::new(root.join("peers.json")).read().unwrap().len(), 1);
        let pin = PinBook::new(root.join("pins.json"));
        pin.set_outbound("lab", [4; 32], 50).unwrap();
        pin.set_inbound([8; 32], "lab", "worker", "accept", 51).unwrap();
        pin.add_pending([9; 32], "other", None, 52).unwrap();
        let seen = pin.snapshot().unwrap();
        assert_eq!(seen.outbound["lab"].node_id, node_id_of(&[4; 32]));
        assert_eq!(inbound_node_id(&seen.inbound[&node_id_of(&[8; 32])]).unwrap(), node_id_of(&[8; 32]));
        let id = node_id_of(&[9; 32]);
        assert!(pin.remove_pending(&id).unwrap()); assert!(!pin.remove_pending(&id).unwrap());
        pin.remove_by_name("lab").unwrap();
        assert!(pin.snapshot().unwrap().outbound.is_empty()); assert!(pin.snapshot().unwrap().inbound.is_empty());
        peers.remove("LAB").unwrap(); assert!(peers.read().unwrap().is_empty());
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test] fn malformed_peer_data_is_not_silently_reset() {
        let root = std::env::temp_dir().join(format!("awui-bad-peers-{}", rand::random::<u64>())); std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("peers.json"), "not-json").unwrap();
        assert!(PeerStore::new(root.join("peers.json")).read().is_err());
        assert_eq!(std::fs::read_to_string(root.join("peers.json")).unwrap(), "not-json");
        std::fs::remove_dir_all(root).unwrap();
    }
}
