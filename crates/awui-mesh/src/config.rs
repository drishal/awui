//! Validated `mesh:` configuration, with the same absence/empty semantics as TypeScript.
//! Reading this module never starts a listener. Merely enabling config does not make a route exist.
use std::collections::BTreeMap;
use serde::{Deserialize, Serialize};
use crate::{policy::{RawPolicy, resolve_policies}, store::{PeerEntry, peer_transport}};
use serde_norway::Value;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub struct MeshFileConfig {
    #[serde(default)] pub enabled: Option<bool>,
    #[serde(default)] pub name: Option<String>,
    #[serde(default)] pub max_hops: Option<u8>,
    #[serde(default)] pub max_remote_tasks: Option<usize>,
    #[serde(default)] pub chats: Option<String>,
    #[serde(default)] pub handoff: Option<HandoffFileConfig>,
    #[serde(default)] pub detached_ttl_hours: Option<u32>,
    #[serde(default)] pub listen: Option<MeshListen>,
    #[serde(default)] pub policies: BTreeMap<String, RawPolicy>,
    #[serde(default)] pub peers: Vec<PeerEntry>,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub struct HandoffFileConfig {
    #[serde(default)] pub keep_days: Option<usize>,
    #[serde(default)] pub max_per_peer: Option<usize>,
    #[serde(default)] pub sweep_minutes: Option<usize>,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub struct MeshListen { pub host: String, #[serde(default = "default_port")] pub port: u16 }
fn default_port() -> u16 { 4784 }
#[derive(Debug, Clone, PartialEq)]
pub struct MeshSettings { pub enabled: bool, pub name: String, pub max_hops: u8, pub max_remote_tasks: usize, pub chats: String, pub detached_ttl_hours: u32, pub listen: Option<MeshListen>, pub policies: BTreeMap<String, crate::policy::Policy>, pub peers: Vec<PeerEntry>, pub keep_days: usize, pub max_per_peer: usize, pub sweep_minutes: usize }
pub fn parse_mesh(value: &Value) -> Result<Option<MeshFileConfig>, String> {
    if value.is_null() { return Ok(None) }
    let parsed: MeshFileConfig = serde_norway::from_value(value.clone()).map_err(|error| error.to_string())?;
    parsed.validate()?;
    Ok(Some(parsed))
}
impl MeshFileConfig {
    pub fn validate(&self) -> Result<(), String> {
        if self.name.as_deref().is_some_and(|name| !valid_name(name)) { return Err("mesh.name is not a peer name".into()) }
        if self.max_hops.is_some_and(|hops| hops != 1) { return Err("mesh.max_hops is the literal 1".into()) }
        if self.max_remote_tasks.is_some_and(|max| !(1..=64).contains(&max)) { return Err("mesh.max_remote_tasks must be 1-64".into()) }
        if self.chats.as_deref().is_some_and(|chats| !matches!(chats, "lead-only" | "all")) { return Err("mesh.chats must be lead-only or all".into()) }
        if self.detached_ttl_hours.is_some_and(|hours| !(1..=720).contains(&hours)) { return Err("mesh.detached_ttl_hours must be 1-720".into()) }
        if let Some(block) = &self.handoff {
            if block.keep_days.is_some_and(|days| days > 3650) || block.max_per_peer.is_some_and(|max| !(1..=256).contains(&max)) || block.sweep_minutes.is_some_and(|minutes| minutes > 1440) { return Err("mesh.handoff values are outside their documented bounds".into()) }
        }
        if let Some(listen) = &self.listen {
            if listen.host.is_empty() || listen.host.len() > 255 || listen.host.starts_with('-') || !listen.host.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'_' || b == b':' || b == b'[' || b == b']' || b == b'-') { return Err("mesh.listen.host is not a hostname or IP address".into()) }
            if listen.port == 0 { return Err("mesh.listen.port must be between 1 and 65535".into()) }
        }
        if self.peers.len() > 64 { return Err("mesh.peers accepts at most 64 peers".into()) }
        let policies = resolve_policies(&self.policies)?;
        let mut seen = std::collections::BTreeSet::new();
        for peer in &self.peers {
            if !valid_name(&peer.name) { return Err(format!("mesh.peers has an invalid name: \"{}\"", peer.name)) }
            if peer_transport(peer).is_none() { return Err(format!("mesh peer \"{}\" takes exactly one of ssh, docker, or tls", peer.name)) }
            if peer.ssh.as_deref().is_some_and(|host| !valid_ssh(host)) { return Err(format!("mesh peer \"{}\" is not a plain ssh destination", peer.name)) }
            if peer.docker.as_deref().is_some_and(|container| !valid_docker(container)) { return Err(format!("mesh peer \"{}\" is not a container name or id", peer.name)) }
            if peer.tls.as_deref().is_some_and(|address| !crate::pairing::valid_address(address)) { return Err(format!("mesh peer \"{}\" is not a host:port", peer.name)) }
            if peer.awui_path.as_deref().is_some_and(|path| path.is_empty() || path.len() > 4096 || path.chars().any(|c| c == '\0' || c == '\n' || c == '\r' || (peer.docker.is_some() && path.starts_with('-')))) { return Err(format!("mesh peer \"{}\" has an invalid awui_path", peer.name)) }
            if peer.ssh_opts.as_ref().is_some_and(|opts| opts.len() > 16 || opts.iter().any(|opt| opt.is_empty() || opt.len() > 256 || opt.chars().any(|c| c == '\0' || c == '\n' || c == '\r'))) { return Err(format!("mesh peer \"{}\" has invalid ssh_opts", peer.name)) }
            if peer.inbound_policy.as_deref().is_some_and(|name| !matches!(name, "none" | "worker" | "peer") && !policies.contains_key(name)) { return Err(format!("mesh peer \"{}\" names an unconfigured policy", peer.name)) }
            if !seen.insert(peer.name.to_ascii_lowercase()) { return Err(format!("mesh peer \"{}\" is already defined", peer.name)) }
        }
        Ok(())
    }
    pub fn effective(&self) -> MeshSettings {
        MeshSettings { enabled: self.enabled == Some(true), name: self.name.clone().unwrap_or_else(|| "awui".into()), max_hops: self.max_hops.unwrap_or(1), max_remote_tasks: self.max_remote_tasks.unwrap_or(4), chats: self.chats.clone().unwrap_or_else(|| "lead-only".into()), detached_ttl_hours: self.detached_ttl_hours.unwrap_or(24), listen: self.listen.clone(), policies: resolve_policies(&self.policies).expect("validated policy set"), peers: self.peers.clone(), keep_days: self.handoff.as_ref().and_then(|handoff| handoff.keep_days).unwrap_or(7), max_per_peer: self.handoff.as_ref().and_then(|handoff| handoff.max_per_peer).unwrap_or(10), sweep_minutes: self.handoff.as_ref().and_then(|handoff| handoff.sweep_minutes).unwrap_or(60) }
    }
}
/// This node's mesh name the way TypeScript spells it: config.yml's `mesh.name`, else the
/// hostname sanitized to what a peer name may hold, else "awui". It is what a link presents in
/// its hello and what the target's accept line names, so both CLIs must agree on it.
pub fn local_mesh_name(configured: Option<&str>) -> String {
    if let Some(name) = configured { return name.to_string(); }
    let fallback: String = hostname().chars().map(|c| if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') { c } else { '-' }).take(64).collect();
    if fallback.is_empty() { "awui".into() } else { fallback }
}
#[cfg(unix)]
fn hostname() -> String {
    let mut buffer = [0_u8; 256];
    // SAFETY: the buffer is valid for its whole length; gethostname writes at most that many bytes.
    if unsafe { libc::gethostname(buffer.as_mut_ptr().cast(), buffer.len()) } != 0 { return String::new(); }
    let end = buffer.iter().position(|byte| *byte == 0).unwrap_or(buffer.len());
    String::from_utf8_lossy(&buffer[..end]).into_owned()
}
#[cfg(not(unix))]
fn hostname() -> String { std::env::var("COMPUTERNAME").unwrap_or_default() }
fn valid_name(name: &str) -> bool { !name.is_empty() && name.len() <= 64 && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'_' || b == b'-') }
fn valid_ssh(value: &str) -> bool {
    if value.is_empty() || value.len() > 512 || value.starts_with('-') { return false }
    value.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'.' || b == b'@' || b == b':' || b == b'%' || b == b'[' || b == b']' || b == b'-')
}
fn valid_docker(value: &str) -> bool { !value.is_empty() && value.len() <= 256 && value.bytes().next().is_some_and(|b| b.is_ascii_alphanumeric()) && value.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'.' || b == b'-') }
#[cfg(test)] mod tests {
    use super::*;
    
    #[test] fn validates_and_applies_defaults_without_starting_any_transport() {
        let parsed = parse_mesh(&serde_norway::from_str("enabled: true\npeers:\n  - name: lab\n    tls: '127.0.0.1:4784'\n").unwrap()).unwrap().unwrap();
        let effective = parsed.effective(); assert!(effective.enabled); assert_eq!(effective.detached_ttl_hours,24); assert_eq!(effective.listen, None);
        assert_eq!(effective.peers[0].tls.as_deref(),Some("127.0.0.1:4784"));
        assert!(parse_mesh(&serde_norway::from_str("peers:\n  - name: 'not valid'\n    tls: 'a:1'\n").unwrap()).is_err());
        let config = parse_mesh(&serde_norway::from_str("enabled: true\nlisten:\n  host: '127.0.0.1'\n  port: 1\n").unwrap()).unwrap();
        assert_eq!(config.unwrap().listen.unwrap().port, 1);
        assert!(parse_mesh(&serde_norway::from_str("policies:\n  none:\n    caps: [fs.read]\n").unwrap()).is_err());
    }
    #[test] fn a_null_mesh_is_not_an_enabled_service_and_invalid_peers_are_refused() {
        assert!(parse_mesh(&Value::Null).unwrap().is_none());
        assert!(parse_mesh(&serde_norway::from_str("peers:\n  - name: lab\n    ssh: a@b\n    tls: 127.0.0.1:4784\n").unwrap()).is_err());
        assert!(parse_mesh(&serde_norway::from_str("peers:\n  - name: lab\n    docker: --privileged\n").unwrap()).is_err());
        assert!(parse_mesh(&serde_norway::from_str("max_hops: 2\n").unwrap()).is_err());
    }
    #[test] fn the_local_name_is_configured_else_the_sanitized_hostname() {
        assert_eq!(local_mesh_name(Some("leader-box")), "leader-box");
        let fallback = local_mesh_name(None);
        assert!(!fallback.is_empty() && fallback.len() <= 64 && valid_name(&fallback), "{fallback:?}");
    }
}
