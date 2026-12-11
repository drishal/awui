//! One-time linking codes, the ten-minute target window, symmetric comparison words, and bounded nearby requests.
//! The wire carries the full code for copy/QR; the same 128-bit secret also has a twelve-word human-entry form.
//! No secret type derives `Debug`, and no error contains rejected input.
use std::{collections::VecDeque, fmt, sync::LazyLock};

use base64::{Engine as _, engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD}};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use thiserror::Error;

use crate::grants::Grant;

pub const PAIRING_WINDOW_MS: i64 = 10 * 60 * 1000;
pub const MAX_CODE_ATTEMPTS: u8 = 5;
pub const MAX_NEARBY_REQUESTS: usize = 16;
pub const MAX_CODE_BYTES: usize = 4096;
pub const NEARBY_REQUEST_TTL_MS: i64 = PAIRING_WINDOW_MS;
const ADDRESS_LIMIT: usize = 4;
/// The BIP-39 English list gives each word eleven bits, so twelve words encode exactly 128 secret bits plus four checksum bits.
pub static WORDS: LazyLock<[&'static str; 2048]> = LazyLock::new(|| {
    let text = std::str::from_utf8(include_bytes!("words.txt")).expect("the checked-in BIP-39 list is ASCII");
    // Loading this trusted static once avoids parsing or per-word allocation on every pairing call.
    let words: Vec<&'static str> = text.lines().collect();
    words.try_into().unwrap_or_else(|_| panic!("words.txt must contain exactly 2048 words"))
});

#[derive(Clone, PartialEq, Eq)]
pub struct LinkSecret([u8; 16]);

impl LinkSecret {
    pub fn random() -> Self {
        Self(rand::random())
    }

    pub const fn from_bytes(bytes: [u8; 16]) -> Self {
        Self(bytes)
    }

    /// Accept the code's byte representation, or a normalized twelve-word secret.
    pub fn parse(input: &str) -> Result<Self, CodeError> {
        let normalized = input.trim();
        if normalized.split_whitespace().count() == 12 {
            return Self::from_words(normalized);
        }
        let decoded = STANDARD.decode(normalized).map_err(|_| CodeError::Malformed)?;
        let bytes: [u8; 16] = decoded.as_slice().try_into().map_err(|_| CodeError::Malformed)?;
        Ok(Self(bytes))
    }

    pub fn from_words(input: &str) -> Result<Self, CodeError> {
        let mut bits = 0_u32;
        let mut bytes = [0_u8; 16];
        let mut output_bit = 0_usize;
        let mut count = 0;
        for word in input.split_ascii_whitespace() {
            let index = WORDS.iter().position(|candidate| candidate == &word).ok_or(CodeError::Malformed)? as u16;
            // Eleven source bits per word; twelve redundant final bits enforce BIP-39's 128-bit checksum.
            for source_bit in (0..11).rev() {
                let bit = (index >> source_bit) & 1;
                bits = (bits << 1) | u32::from(bit);
                if (0..128).contains(&output_bit) {
                    let byte = output_bit / 8;
                    let offset = 7 - output_bit % 8;
                    bytes[byte] |= (bit as u8) << offset;
                }
                output_bit += 1;
            }
            count += 1;
        }
        if count != 12 {
            return Err(CodeError::Malformed);
        }
        // Recompute from the payload rather than relying on the final four source bits.
        let checksum = Sha256::digest(bytes)[0];
        let expected = u32::from(checksum >> 4);
        // The 132 payload+checksum bits are shifted into the accumulator as they arrive.
        // After twelve words the four checksum bits are its final, least-significant nibble.
        let actual = bits & 0x0f;
        if expected != actual {
            return Err(CodeError::Malformed);
        }
        Ok(Self(bytes))
    }

    pub fn words(&self) -> String {
        let digest = Sha256::digest(self.0);
        let mut output = Vec::with_capacity(12);
        for word in 0..12 {
            let mut index = 0_usize;
            for bit in 0..11 {
                let absolute = word * 11 + bit;
                let value = if absolute < 128 { (self.0[absolute / 8] >> (7 - absolute % 8)) & 1 } else { (digest[0] >> (7 - (absolute - 128))) & 1 };
                index = (index << 1) | usize::from(value);
            }
            // 11 bits from a fixed 2048-entry list cannot exceed its final index.
            if let Some(word) = WORDS.get(index) { output.push(*word); }
        }
        output.join(" ")
    }

    /// The one-time code and nearby human-entry views. `link.redeem` sends only a channel-bound proof.
    pub fn as_standard_base64(&self) -> String {
        STANDARD.encode(self.0)
    }

    /// The secret material stays on the pairing/code boundary; it is never a request parameter.
    pub(crate) fn proof_bytes(&self) -> &[u8; 16] { &self.0 }

    pub fn matches(&self, candidate: &Self) -> bool {
        bool::from(self.0.ct_eq(&candidate.0))
    }
}

impl fmt::Debug for LinkSecret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { f.write_str("LinkSecret([REDACTED])") }
}

impl fmt::Display for LinkSecret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { f.write_str("[REDACTED]") }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum CodeError {
    #[error("a linking code must use awui-link version 1")]
    UnsupportedVersion,
    #[error("a linking code is malformed or expired")]
    Malformed,
    #[error("a linking code carries at most four addresses")]
    TooManyAddresses,
    #[error("a linking code contains invalid name, fingerprint, address, or expiry values")]
    InvalidFields,
}

#[derive(Clone)]
pub struct LinkCode {
    pub name: String,
    pub fingerprint: String,
    pub addresses: Vec<String>,
    secret: LinkSecret,
    pub expires_at: i64,
}

impl LinkCode {
    /// Mint the target's full code. Expiry is explicit so the UI and tests do not need to read the system clock.
    pub fn mint(name: impl Into<String>, fingerprint: impl Into<String>, addresses: Vec<String>, expires_at: i64) -> Result<Self, CodeError> {
        let code = Self { name: name.into(), fingerprint: fingerprint.into(), addresses, secret: LinkSecret::random(), expires_at };
        code.validate()?;
        if code.encoded().len() > MAX_CODE_BYTES { return Err(CodeError::TooManyAddresses); }
        Ok(code)
    }

    pub fn secret(&self) -> &LinkSecret { &self.secret }
    pub fn secret_words(&self) -> String { self.secret.words() }
    pub fn desktop_url(&self) -> String { format!("awui://link?c={}", self.encoded()) }

    pub fn encoded(&self) -> String {
        // All accepted fields serialize infallibly, including callers that construct a parsed code.
        let payload = CodePayload { name: self.name.clone(), fp: self.fingerprint.clone(), addrs: self.addresses.clone(), secret: URL_SAFE_NO_PAD.encode(self.secret.0), exp: self.expires_at };
        // Strings, arrays, and an integer always serialize; failing cannot discard a one-time secret silently.
        format!("awui-link:1:{}", URL_SAFE_NO_PAD.encode(serde_json::to_vec(&payload).expect("a validated link code is serializable")))
    }

    pub fn parse(input: &str) -> Result<Self, CodeError> {
        let trimmed = input.trim();
        // Reject extra URL parameters instead of silently broadening what a link handler accepts.
        let location = trimmed.strip_prefix("awui://link?c=").filter(|value| !value.contains(['&', '#'])).unwrap_or(trimmed);
        // The URL accepts the complete code, rather than adding a second payload encoding.
        if let Some(encoded) = location.strip_prefix("awui-link:") {
            let (version, payload) = encoded.split_once(':').ok_or(CodeError::Malformed)?;
            if version != "1" { return Err(CodeError::UnsupportedVersion); }
            let decoded = URL_SAFE_NO_PAD.decode(payload).map_err(|_| CodeError::Malformed)?;
            if decoded.len() > MAX_CODE_BYTES { return Err(CodeError::Malformed); }
            let payload: CodePayload = serde_json::from_slice(&decoded).map_err(|_| CodeError::Malformed)?;
            let secret = URL_SAFE_NO_PAD.decode(&payload.secret).map_err(|_| CodeError::Malformed)?;
            let secret: [u8; 16] = secret.as_slice().try_into().map_err(|_| CodeError::Malformed)?;
            let code = Self { name: payload.name, fingerprint: payload.fp, addresses: payload.addrs, secret: LinkSecret(secret), expires_at: payload.exp };
            code.validate()?;
            Ok(code)
        } else {
            // Optional paste normalization: the JSON prefix is itself the unnamed-code shorthand.
            let payload: CodePayload = serde_json::from_str(location).map_err(|_| CodeError::Malformed)?;
            let secret = URL_SAFE_NO_PAD.decode(payload.secret).map_err(|_| CodeError::Malformed)?;
            let secret = secret.as_slice().try_into().map_err(|_| CodeError::Malformed)?;
            let code = Self { name: payload.name, fingerprint: payload.fp, addresses: payload.addrs, secret: LinkSecret(secret), expires_at: payload.exp };
            code.validate()?;
            Ok(code)
        }
    }

    pub fn normalize(input: &str) -> Result<String, CodeError> { Ok(Self::parse(input)?.encoded()) }

    fn validate(&self) -> Result<(), CodeError> {
        if self.name.trim().is_empty() || self.name.chars().count() > 128 || self.name.chars().any(char::is_control) { return Err(CodeError::InvalidFields); }
        if self.fingerprint.len() != 64 || !self.fingerprint.bytes().all(|byte| byte.is_ascii_hexdigit()) { return Err(CodeError::InvalidFields); }
        if self.addresses.len() > ADDRESS_LIMIT { return Err(CodeError::TooManyAddresses); }
        if self.addresses.iter().any(|address| address.trim().is_empty() || address.len() > 255 || address.chars().any(char::is_whitespace) || address.chars().any(char::is_control)) { return Err(CodeError::InvalidFields); }
        if self.expires_at < 0 { return Err(CodeError::InvalidFields); }
        Ok(())
    }
}

impl fmt::Debug for LinkCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { f.write_str("LinkCode([REDACTED])") }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct CodePayload {
    name: String,
    fp: String,
    addrs: Vec<String>,
    secret: String,
    exp: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BurnReason { Expired, Attempts, Used, Closed }

#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum RedeemError {
    #[error("this linking code is closed")]
    Closed,
    #[error("wrong linking secret; {remaining} attempts remain")]
    WrongSecret { remaining: u8 },
    #[error("this linking code was burned because {0:?}")]
    Burned(BurnReason),
}

/// Exactly one valid code can redeem a target's open sheet. Closing or expiry also burns nearby discovery on that sheet.
pub struct PairingWindow {
    code: Option<LinkCode>,
    grant: Grant,
    attempts: u8,
    nearby: NearbyRequests,
}

impl PairingWindow {
    pub fn mint(name: impl Into<String>, fingerprint: impl Into<String>, addresses: Vec<String>, grant: Grant, now_ms: i64) -> Result<Self, CodeError> {
        let expires_at = now_ms.checked_add(PAIRING_WINDOW_MS).ok_or(CodeError::InvalidFields)?;
        Ok(Self::open(LinkCode::mint(name, fingerprint, addresses, expires_at)?, grant))
    }

    pub fn open(code: LinkCode, grant: Grant) -> Self {
        Self { code: Some(code), grant, attempts: 0, nearby: NearbyRequests::default() }
    }

    /// The UI is the only caller permitted to serialize this value for its copy button or QR.
    pub fn code(&self) -> Option<&LinkCode> { self.code.as_ref() }
    pub fn expires_at(&self) -> Option<i64> { self.code.as_ref().map(|code| code.expires_at) }
    pub fn attempts_remaining(&self) -> u8 { self.code.as_ref().map_or(0, |_| MAX_CODE_ATTEMPTS.saturating_sub(self.attempts)) }
    pub fn is_open(&self, now_ms: i64) -> bool { self.code.as_ref().is_some_and(|code| now_ms >= 0 && now_ms < code.expires_at) }
    pub fn nearby_requests(&self) -> &NearbyRequests { &self.nearby }
    pub fn grant(&self) -> Grant { self.grant.clone() }

    pub fn prune_nearby_requests(&mut self, now_ms: i64) {
        if !self.is_open(now_ms) { self.close(); } else { self.nearby.expire(now_ms); }
    }
    pub fn take_nearby_request(&mut self,id:u64)->Option<NearbyRequest>{self.nearby.remove(id)}

    pub fn nearby_request(&mut self, requester_id: impl Into<String>, name: impl Into<String>, fingerprint: impl Into<String>, now_ms: i64) -> Result<&NearbyRequest, NearbyError> {
        if !self.is_open(now_ms) {
            self.close();
            return Err(NearbyError::OutsideWindow);
        }
        self.nearby.insert(requester_id, name, fingerprint, now_ms)
    }

    pub fn close(&mut self) {
        self.code = None;
        self.nearby.clear();
    }

    /// A proof mismatch is an invalid candidate, but raw secret comparison remains constant-time.
    pub fn redeem_proof(&mut self, proof: &crate::rpc::RedeemChannel, now_ms: i64) -> Result<Grant, RedeemError> {
        let Some(code) = self.code.as_ref() else { return Err(RedeemError::Closed); };
        self.redeem_decision(proof.matches(code.secret()), now_ms)
    }

    pub fn redeem(&mut self, candidate: &LinkSecret, now_ms: i64) -> Result<Grant, RedeemError> {
        let Some(code) = self.code.as_ref() else { return Err(RedeemError::Closed); };
        self.redeem_decision(code.secret.matches(candidate), now_ms)
    }

    fn redeem_decision(&mut self, accepted: bool, now_ms: i64) -> Result<Grant, RedeemError> {
        let Some(code) = self.code.as_ref() else { return Err(RedeemError::Closed); };
        if now_ms < 0 || now_ms >= code.expires_at {
            self.close();
            return Err(RedeemError::Burned(BurnReason::Expired));
        }
        if !accepted {
            self.attempts = self.attempts.saturating_add(1);
            if self.attempts >= MAX_CODE_ATTEMPTS {
                self.close();
                return Err(RedeemError::Burned(BurnReason::Attempts));
            }
            // The whole code is compared at once; only a refusal's attempt count is observable.
            return Err(RedeemError::WrongSecret { remaining: MAX_CODE_ATTEMPTS - self.attempts });
        }
        let grant = self.grant.clone();
        self.close();
        Ok(grant)
    }
}

/// Order fingerprints by their raw 32-byte value; the same bytes give both users the same four words.
pub fn sas_words(fingerprint_a: &[u8; 32], fingerprint_b: &[u8; 32]) -> [String; 4] {
    let (first, second) = if fingerprint_a <= fingerprint_b { (fingerprint_a, fingerprint_b) } else { (fingerprint_b, fingerprint_a) };
    let mut hash = Sha256::new();
    hash.update(b"awui-link sas");
    hash.update(first);
    hash.update(second);
    let digest = hash.finalize();
    let mut bits = 0_u64;
    for byte in digest.iter().take(6) { bits = (bits << 8) | u64::from(*byte); }
    // Four independent 11-bit slices retain the canonical 44-bit comparison, excluding any extra digest bits.
    std::array::from_fn(|index| {
        let shift = 48 - (index + 1) * 11;
        let word = (bits >> shift) & 0x7ff;
        WORDS.get(word as usize).copied().unwrap_or("").to_string()
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NearbyRequest {
    pub id: u64,
    pub requester_id: String,
    pub name: String,
    pub fingerprint: String,
    pub requested_at: i64,
    pub expires_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum NearbyError {
    #[error("nearby linking is only available inside an open linking window")]
    OutsideWindow,
    #[error("the nearby request queue is full")]
    Full,
    #[error("a request from this computer is already pending")]
    Duplicate,
}

/// Local presentation can approve the previously generated request id; approval/revocation remains the L12 transport's job.
#[derive(Debug, Default)]
pub struct NearbyRequests {
    requests: VecDeque<NearbyRequest>,
    next_id: u64,
}

impl NearbyRequests {
    pub fn insert(&mut self, requester_id: impl Into<String>, name: impl Into<String>, fingerprint: impl Into<String>, now_ms: i64) -> Result<&NearbyRequest, NearbyError> {
        self.expire(now_ms);
        let requester_id = requester_id.into();
        let name = name.into();
        let fingerprint = fingerprint.into();
        if self.requests.iter().any(|request| request.requester_id == requester_id) { return Err(NearbyError::Duplicate); }
        if self.requests.len() >= MAX_NEARBY_REQUESTS { return Err(NearbyError::Full); }
        if now_ms < 0 || name.trim().is_empty() || name.chars().count() > 128 || fingerprint.len() != 64 { return Err(NearbyError::OutsideWindow); }
        let request = NearbyRequest {
            id: self.next_id,
            requester_id,
            name,
            fingerprint,
            requested_at: now_ms,
            expires_at: now_ms.saturating_add(NEARBY_REQUEST_TTL_MS),
        };
        self.next_id = self.next_id.saturating_add(1);
        self.requests.push_back(request);
        Ok(self.requests.back().expect("a just-pushed request exists"))
    }

    pub fn expire(&mut self, now_ms: i64) { self.requests.retain(|request| now_ms < request.expires_at); }
    pub fn remove(&mut self, id: u64) -> Option<NearbyRequest> { let index = self.requests.iter().position(|request| request.id == id)?; self.requests.remove(index) }
    pub fn clear(&mut self) { self.requests.clear(); }
    pub fn len(&self) -> usize { self.requests.len() }
    pub fn is_empty(&self) -> bool { self.requests.is_empty() }
    pub fn iter(&self) -> impl Iterator<Item = &NearbyRequest> { self.requests.iter() }
}
