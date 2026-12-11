//! Signed `awui-mesh/1` hello/auth messages. Nothing else uses a handshake transcript.
//! Peer names and pins are checked by the transport boundary; the user-facing SAS has
//! the original awui-mesh context, not awui-link's pairing code or words.
use std::future::Future;
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use crate::identity::{Identity, sas_of, verify};

pub const SAS_CONTEXT: &str = "awui-mesh/1";
const HELLO_PREFIX: &[u8] = b"awui-mesh/1 hello\n";
const AUTH_PREFIX: &[u8] = b"awui-mesh/1 auth\n";
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProtocolError { InvalidRequest(&'static str), InvalidParams(&'static str), PinMismatch(&'static str) }
impl ProtocolError { pub fn code(self) -> &'static str { match self { Self::InvalidRequest(_) => "invalid_request", Self::InvalidParams(_) => "invalid_params", Self::PinMismatch(_) => "pin_mismatch" } }
    pub fn number(self) -> i32 { match self { Self::InvalidRequest(_) => -32600, Self::InvalidParams(_) => -32602, Self::PinMismatch(_) => -33008 } }
}
impl std::fmt::Display for ProtocolError { fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { let message = match self { Self::InvalidRequest(reason) | Self::InvalidParams(reason) | Self::PinMismatch(reason) => reason }; write!(out, "{}: {message}", self.code()) } }
impl std::error::Error for ProtocolError {}

pub fn transcript(client_public: &[u8; 32], client_nonce: &[u8; 32], server_public: &[u8; 32], server_nonce: &[u8; 32], binding: &[u8]) -> Vec<u8> {
    [client_public.as_slice(), client_nonce, server_public, server_nonce, binding].concat()
}
pub fn hello_sig_input(transcript: &[u8]) -> Vec<u8> { [HELLO_PREFIX, transcript].concat() }
pub fn auth_sig_input(transcript: &[u8]) -> Vec<u8> { [AUTH_PREFIX, transcript].concat() }
fn decode<const N: usize>(text: &str) -> Result<[u8; N], ProtocolError> {
    if text.len() != (4 * N + 2) / 3 { return Err(ProtocolError::InvalidParams("a base64url field has the wrong length")) }
    let decoded = URL_SAFE_NO_PAD.decode(text).map_err(|_| ProtocolError::InvalidParams("a base64url field is malformed"))?;
    decoded.try_into().map_err(|_| ProtocolError::InvalidParams("a base64url field has the wrong byte length"))
}
fn valid_name(name: &str) -> bool { !name.is_empty() && name.len() <= 64 && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'_' || b == b'-') }
fn valid_policy(name: &str) -> bool { !name.is_empty() && name.len() <= 32 && name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-') }
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HelloParams { pub v: u8, pub name: String, #[serde(rename = "publicKey")] pub public_key: String, pub nonce: String, pub hops: u32 }
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AuthParams { pub sig: String }
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HelloReply { pub v: u8, pub name: String, #[serde(rename = "publicKey")] pub public_key: String, pub nonce: String, pub sig: String }
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthReply { pub paired: bool, pub policy: String, pub sas: String }
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeerClient { pub public_key: [u8; 32], pub name: String, pub hops: u32 }
#[derive(Debug, Clone, Copy, PartialEq, Eq)] pub enum Phase { Init, Hello, Done }
pub struct ServerHandshake {
    identity: std::sync::Arc<Identity>, name: String, binding: Vec<u8>, phase: Phase,
    client: Option<PeerClient>, client_nonce: Option<[u8; 32]>, server_nonce: Option<[u8; 32]>, transcript: Option<Vec<u8>>,
}
impl ServerHandshake {
    pub fn new(identity: std::sync::Arc<Identity>, name: String, binding: Vec<u8>) -> Self {
        Self { identity, name, binding, phase: Phase::Init, client: None, client_nonce: None, server_nonce: None, transcript: None }
    }
    pub fn phase(&self) -> Phase { self.phase }
    pub fn client(&self) -> Option<&PeerClient> { if self.phase == Phase::Done { self.client.as_ref() } else { None } }
    pub fn transcript(&self) -> Option<&[u8]> { if self.phase == Phase::Done { self.transcript.as_deref() } else { None } }
    pub fn hello(&mut self, input: &Value) -> Result<Value, ProtocolError> {
        if self.phase != Phase::Init { return Err(ProtocolError::InvalidRequest("peer.hello has already been answered for this link")) }
        let parsed: HelloParams = serde_json::from_value(input.clone()).map_err(|_| ProtocolError::InvalidParams("peer.hello params were not the promised shape"))?;
        if parsed.v != 1 || !valid_name(&parsed.name) { return Err(ProtocolError::InvalidParams("peer.hello params were not the promised shape")) }
        let public_key = decode::<32>(&parsed.public_key)?; let client_nonce = decode::<32>(&parsed.nonce)?;
        let server_nonce: [u8; 32] = rand::random();
        let body = transcript(&public_key, &client_nonce, self.identity.public_key(), &server_nonce, &self.binding);
        let reply = HelloReply { v: 1, name: self.name.clone(), public_key: URL_SAFE_NO_PAD.encode(self.identity.public_key()), nonce: URL_SAFE_NO_PAD.encode(server_nonce), sig: URL_SAFE_NO_PAD.encode(self.identity.sign(&hello_sig_input(&body))) };
        self.client = Some(PeerClient { public_key, name: parsed.name, hops: parsed.hops });
        self.client_nonce = Some(client_nonce); self.server_nonce = Some(server_nonce); self.transcript = Some(body.clone()); self.phase = Phase::Hello;
        serde_json::to_value(reply).map_err(|_| ProtocolError::InvalidRequest("the signed hello could not be projected"))
    }
    pub async fn auth<F, Fut>(&mut self, input: &Value, resolve: F) -> Result<Value, ProtocolError>
    where F: FnOnce([u8; 32], String) -> Fut, Fut: Future<Output = (bool, String)> {
        if self.phase == Phase::Init { return Err(ProtocolError::InvalidRequest("peer.auth arrived before peer.hello")) }
        if self.phase == Phase::Done { return Err(ProtocolError::InvalidRequest("the handshake has already completed")) }
        let parsed: AuthParams = serde_json::from_value(input.clone()).map_err(|_| ProtocolError::InvalidParams("peer.auth params were not the promised shape"))?;
        let signature = decode::<64>(&parsed.sig)?;
        let Some(client) = self.client.as_ref() else { return Err(ProtocolError::InvalidRequest("peer.auth arrived before peer.hello")) };
        let Some(body) = self.transcript.as_ref() else { return Err(ProtocolError::InvalidRequest("peer.auth arrived before peer.hello")) };
        if !verify(&client.public_key, &auth_sig_input(body), &signature) { return Err(ProtocolError::InvalidRequest("The client's auth signature did not verify under the key it presented")) }
        let (paired, policy) = resolve(client.public_key, client.name.clone()).await;
        if !valid_policy(&policy) { return Err(ProtocolError::InvalidRequest("the pairing resolver returned an unknown policy shape")) }
        let sas = sas_of(&client.public_key, self.identity.public_key(), SAS_CONTEXT);
        self.phase = Phase::Done;
        serde_json::to_value(AuthReply { paired, policy, sas }).map_err(|_| ProtocolError::InvalidRequest("the auth reply could not be projected"))
    }
}
/// Verification a transport does before sending peer.auth. TOFU is only a missing-pin option.
pub fn check_server(hello: &HelloReply, transcript: &[u8], expected_key: Option<&[u8; 32]>, tofu: bool) -> Result<(), ProtocolError> {
    if expected_key.is_none() && !tofu { return Err(ProtocolError::PinMismatch("This peer has no pinned key, and TOFU is not enabled for this contact")) }
    if hello.v != 1 || !valid_name(&hello.name) { return Err(ProtocolError::InvalidRequest("The server's hello reply was not the shape the protocol promises")) }
    let public_key = decode::<32>(&hello.public_key).map_err(|_| ProtocolError::InvalidRequest("The server's hello reply was not the shape the protocol promises"))?;
    let _nonce = decode::<32>(&hello.nonce).map_err(|_| ProtocolError::InvalidRequest("The server's hello reply was not the shape the protocol promises"))?;
    let signature = decode::<64>(&hello.sig).map_err(|_| ProtocolError::InvalidRequest("The server's hello reply was not the shape the protocol promises"))?;
    if !verify(&public_key, &hello_sig_input(transcript), &signature) { return Err(ProtocolError::InvalidRequest("The server's hello signature did not verify under the key it presented")) }
    if expected_key.is_some_and(|expected| expected != &public_key) { return Err(ProtocolError::PinMismatch("The server's key does not match the pinned key for this peer; the link was closed")) }
    Ok(())
}
pub fn signed_auth(identity: &Identity, transcript: &[u8]) -> AuthParams { AuthParams { sig: URL_SAFE_NO_PAD.encode(identity.sign(&auth_sig_input(transcript))) } }
#[cfg(test)] mod tests {
    use super::*;
    use serde_json::json;
    fn params(identity: &Identity, nonce: [u8; 32]) -> Value { json!({"v":1,"name":"leader-box","publicKey":URL_SAFE_NO_PAD.encode(identity.public_key()),"nonce":URL_SAFE_NO_PAD.encode(nonce),"hops":0}) }
    #[tokio::test] async fn both_signatures_and_sas_verify_after_hello_and_auth() {
        let server = std::sync::Arc::new(Identity::generate()); let client = Identity::generate();
        let mut handshake = ServerHandshake::new(server.clone(), "target-box".into(), vec![]);
        assert!(handshake.auth(&json!({"sig":"AA"}), |_,_| async {(false,"none".into())}).await.is_err());
        let first = handshake.hello(&params(&client, [7; 32])).unwrap(); let reply: HelloReply = serde_json::from_value(first).unwrap();
        let body = transcript(client.public_key(), &[7; 32], server.public_key(), &decode::<32>(&reply.nonce).unwrap(), &[]);
        check_server(&reply, &body, Some(server.public_key()), false).unwrap();
        assert_eq!(signed_auth(&client, &body).sig.len(), 86);
        let client_key = *client.public_key();
        let out = handshake.auth(&serde_json::to_value(signed_auth(&client, &body)).unwrap(), |key,name| async move {assert_eq!(key, client_key);assert_eq!(name,"leader-box");(true,"worker".into())}).await.unwrap();
        assert_eq!(out["paired"],true); assert_eq!(out["policy"],"worker"); assert_eq!(out["sas"],sas_of(&client_key,server.public_key(),SAS_CONTEXT));
        assert_eq!(handshake.phase(),Phase::Done); assert_eq!(handshake.client().unwrap().hops,0); assert!(handshake.hello(&params(&client.clone(), [8; 32])).is_err());
        assert!(verify(server.public_key(), &hello_sig_input(&body), &decode::<64>(&reply.sig).unwrap()));
    }
    #[tokio::test] async fn a_tampered_signature_and_wrong_pin_never_pair() {
        let server = std::sync::Arc::new(Identity::generate()); let client = Identity::generate();
        let mut handshake = ServerHandshake::new(server.clone(), "target-box".into(), vec![9; 32]);
        let first = handshake.hello(&params(&client, [7; 32])).unwrap(); let reply: HelloReply = serde_json::from_value(first).unwrap();
        let body = transcript(client.public_key(), &[7; 32], server.public_key(), &decode::<32>(&reply.nonce).unwrap(), &[9; 32]);
        assert!(matches!(check_server(&reply, &body, Some(&[3; 32]), true),Err(ProtocolError::PinMismatch(_))));
        let foreign = signed_auth(&Identity::generate(), &body);
        assert!(matches!(handshake.auth(&serde_json::to_value(foreign).unwrap(), |_,_| async {(true,"worker".into())}).await,Err(ProtocolError::InvalidRequest(_))));
        assert_eq!(handshake.phase(),Phase::Hello);assert!(handshake.client().is_none());assert!(handshake.transcript().is_none());
    }
    #[test] fn fields_reject_shapes_that_the_wire_does_not_allow() {
        let server = std::sync::Arc::new(Identity::generate()); let client = Identity::generate();
        let mut handshake = ServerHandshake::new(server, "target-box".into(), vec![]);
        assert!(handshake.hello(&params(&client,[7;32]).as_object().cloned().map(|mut value|{value.insert("extra".into(),true.into());value}).map(Value::Object).unwrap()).is_err());
        assert!(handshake.hello(&params(&client,[7;32]).as_object().cloned().map(|mut value|{value["name"]="not valid".into();value}).map(Value::Object).unwrap()).is_err());
        assert!(handshake.hello(&params(&client,[7;32]).as_object().cloned().map(|mut value|{value["nonce"]="SHORT".into();value}).map(Value::Object).unwrap()).is_err());
    }
}
