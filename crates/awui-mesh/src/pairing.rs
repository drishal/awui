//! Single-use mesh invites and their link-bound MAC. Invites stay in memory,
//! never persist, and never make a caller paired until its owner accepts its pending pin.
use std::{collections::BTreeMap, sync::{Arc, Mutex}};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use hkdf::Hkdf;
use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use crate::store::PinBook;

pub const PREFIX: &str = "awui-invite:1:";
pub const MAX_LIVE: usize = 16;
pub const MAX_ATTEMPTS: u8 = 5;
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct InviteCodeDocument { v: u8, n: String, a: Vec<String>, k: String, i: String, s: String }
#[derive(Clone, Debug)]
pub struct InviteCode { pub name: String, pub addresses: Vec<String>, pub public_key: [u8; 32], pub id: [u8; 8], pub secret: [u8; 16] }
#[derive(Clone, Debug)]
pub struct InviteRecord { pub id: [u8; 8], pub secret: [u8; 16], pub policy: String, pub addresses: Vec<String>, pub created_at: i64, pub expires_at: i64, pub attempts: u8 }
fn valid_name(name: &str) -> bool { !name.is_empty() && name.len() <= 64 && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'_' || b == b'-') }
fn valid_policy(policy: &str) -> bool { !policy.is_empty() && policy.len() <= 32 && policy.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-') }
pub fn valid_address(address: &str) -> bool {
    if !(3..=256).contains(&address.len()) { return false }
    let Some(colon) = address.rfind(':') else { return false };
    let host = &address[..colon]; let port = &address[colon + 1..];
    if port.is_empty() || port.len() > 5 || port.parse::<u16>().ok().is_none_or(|port| port == 0) { return false }
    (host.starts_with('[') && host.ends_with(']') && host[1..host.len() - 1].bytes().all(|b| b.is_ascii_hexdigit() || b == b':' || b == b'.')) || (!host.is_empty() && host.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-'))
}
fn decode<const N: usize>(input: &str) -> Option<[u8; N]> {
    if !input.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') { return None }
    URL_SAFE_NO_PAD.decode(input).ok()?.try_into().ok()
}
pub fn encode_invite_code(code: &InviteCode) -> String {
    let doc = InviteCodeDocument { v: 1, n: code.name.clone(), a: code.addresses.clone(), k: URL_SAFE_NO_PAD.encode(code.public_key), i: URL_SAFE_NO_PAD.encode(code.id), s: URL_SAFE_NO_PAD.encode(code.secret) };
    format!("{PREFIX}{}", URL_SAFE_NO_PAD.encode(serde_json::to_vec(&doc).expect("serializable invite document")))
}
pub fn decode_invite_code(text: &str) -> Option<InviteCode> {
    let body = text.strip_prefix(PREFIX)?;
    if body.is_empty() || !body.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') { return None }
    let bytes = URL_SAFE_NO_PAD.decode(body).ok()?;
    let document: InviteCodeDocument = serde_json::from_slice(&bytes).ok()?;
    if document.v != 1 || !valid_name(&document.n) || document.a.len() > 8 || document.a.iter().any(|address| !valid_address(address)) { return None }
    Some(InviteCode { name: document.n, addresses: document.a, public_key: decode(&document.k)?, id: decode(&document.i)?, secret: decode(&document.s)? })
}
pub fn invite_mac(secret: &[u8; 16], transcript: &[u8]) -> [u8; 32] {
    let hk = Hkdf::<Sha256>::new(Some(b"awui-mesh/1"), secret);
    let mut key = [0; 32]; hk.expand(b"invite", &mut key).expect("32-byte derived key");
    let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(&key).expect("HMAC accepts a 32-byte key");
    mac.update(b"awui-mesh/1 invite\n"); mac.update(transcript);
    mac.finalize().into_bytes().into()
}
#[derive(Clone, Debug)]
pub struct InviteStore { live: Arc<Mutex<BTreeMap<[u8; 8], InviteRecord>>> }
impl Default for InviteStore { fn default() -> Self { Self::new() } }
impl InviteStore {
    pub fn new() -> Self { Self { live: Arc::new(Mutex::new(BTreeMap::new())) } }
    pub fn create(&self, policy: &str, ttl_minutes: u32, addresses: Vec<String>, now: i64) -> Result<InviteRecord, String> {
        if !valid_policy(policy) { return Err("a policy name must be lower-case, digits, dashes or underscores".into()) }
        if !(1..=60).contains(&ttl_minutes) { return Err("an invite's TTL is 1..60 minutes".into()) }
        if addresses.len() > 8 || addresses.iter().any(|address| !valid_address(address)) { return Err("invite addresses must be host:port, 1-8 entries".into()) }
        let mut live = self.live.lock().unwrap_or_else(|error| error.into_inner());
        live.retain(|_, record| record.expires_at > now);
        if live.len() >= MAX_LIVE { return Err(format!("{} invites are already live on this node", live.len())) }
        let record = InviteRecord { id: rand::random(), secret: rand::random(), policy: policy.into(), addresses, created_at: now, expires_at: now + i64::from(ttl_minutes) * 60_000, attempts: 0 };
        live.insert(record.id, record.clone()); Ok(record)
    }
    pub fn list(&self, now: i64) -> Vec<InviteRecord> {
        let mut live = self.live.lock().unwrap_or_else(|error| error.into_inner());
        live.retain(|_, record| record.expires_at > now); live.values().cloned().collect()
    }
    pub fn check(&self, id: &[u8; 8], mac: &[u8], transcript: &[u8], now: i64) -> Result<String, &'static str> {
        let mut live = self.live.lock().unwrap_or_else(|error| error.into_inner());
        let Some(record) = live.get_mut(id) else { return Err("unknown") };
        if now >= record.expires_at { live.remove(id); return Err("expired") }
        let expected = invite_mac(&record.secret, transcript);
        if mac.len() != 32 || expected.as_slice() != mac {
            record.attempts += 1; if record.attempts >= MAX_ATTEMPTS { live.remove(id); }
            return Err("bad-mac")
        }
        let policy = record.policy.clone(); live.remove(id); Ok(policy)
    }
    /// A good redeem becomes a pending pin only. It bypasses no owner decision.
    pub fn redeem(&self, pin_book: &PinBook, id: &[u8; 8], mac: &[u8], transcript: &[u8], client_public: [u8; 32], client_name: &str, now: i64) -> Result<String, &'static str> {
        let policy = self.check(id, mac, transcript, now)?;
        pin_book.add_pending(client_public, client_name, Some(crate::store::Invited { invite_id: URL_SAFE_NO_PAD.encode(id), policy: policy.clone() }), now).map_err(|_| "persistence")?;
        Ok(policy)
    }
}
#[cfg(test)] mod tests {
    use super::*;
    #[test] fn codes_and_the_link_mac_round_trip_with_exact_shapes() {
        let code = InviteCode { name: "target-box".into(), addresses: vec!["127.0.0.1:4784".into(),"[fd7a::1]:65535".into()], public_key: [4; 32], id: [5; 8], secret: [6; 16] };
        assert_eq!(decode_invite_code(&encode_invite_code(&code)).unwrap().addresses, code.addresses);
        assert!(decode_invite_code(&format!("awui-invite:2:{}", &encode_invite_code(&code)[PREFIX.len()..])).is_none());
        assert!(decode_invite_code("awui-invite:1:!!!").is_none());
        let mac = invite_mac(&code.secret, b"one-session");
        assert_eq!(mac.to_vec(), hex_literal("c4dd780130fe89d2c1aa3de920133538c40021867cae33a9432b3904faa16c14"));
        fn hex_literal(text:&str)->Vec<u8>{text.as_bytes().chunks(2).map(|byte|u8::from_str_radix(std::str::from_utf8(byte).unwrap(),16).unwrap()).collect()}
        assert_ne!(invite_mac(&code.secret, b"another-session"), mac);
        assert_eq!(mac.len(), 32);
    }
    #[test] fn a_single_use_invite_burns_on_success_and_bad_macs_expire() {
        let store = InviteStore::new(); let record = store.create("worker", 10, vec![], 10).unwrap();
        assert_eq!(store.list(5).len(), 1);
        for _ in 0..MAX_ATTEMPTS { assert_eq!(store.check(&record.id, &[0; 32], b"transcript", 20).err(), Some("bad-mac")); }
        assert_eq!(store.check(&record.id, &[0; 32], b"transcript", 20).err(), Some("unknown"));
        let next = store.create("worker", 1, vec![], 10).unwrap();
        let mac = invite_mac(&next.secret, b"transcript");
        assert_eq!(store.check(&next.id, &mac, b"transcript", 20).unwrap(), "worker");
        assert_eq!(store.check(&next.id, &mac, b"transcript", 20).err(), Some("unknown"));
        let expired = store.create("worker", 1, vec![], 10).unwrap(); assert_eq!(store.check(&expired.id, &mac, b"transcript", 60_011).err(), Some("expired"));
    }
    #[test] fn a_redeem_adds_a_pending_invited_mark_not_a_paired_worker() {
        let dir = std::env::temp_dir().join(format!("awui-invite-{}",rand::random::<u64>())); std::fs::create_dir_all(&dir).unwrap();
        let store = InviteStore::new(); let record = store.create("worker", 10, vec![], 10).unwrap();
        let pin = PinBook::new(dir.join("pins.json")); let mac = invite_mac(&record.secret, b"transcript");
        store.redeem(&pin, &record.id, &mac, b"transcript", [7; 32], "leader-box", 20).unwrap();
        let seen = pin.snapshot().unwrap();
        assert!(seen.inbound.is_empty()); assert!(seen.outbound.is_empty());
        let pending = &seen.pending[&crate::identity::node_id_of(&[7; 32])];
        assert_eq!(pending.invited.as_ref().unwrap().policy, "worker");
        assert!(store.redeem(&pin, &record.id, &mac, b"transcript", [7; 32], "leader-box", 20).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
