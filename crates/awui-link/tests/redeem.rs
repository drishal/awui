//! Channel-bound redemption is exercised over real TLS sessions, including relay and audit failures.
mod support;

use std::sync::{Arc, Mutex};
use awui_link::{
    audit::AuditEvent,
    cert::IdentityCertificate,
    grants::Grant,
    identity::Identity,
    manager::{LinkManager, ManagerConfig},
    pairing::{LinkCode, LinkSecret, PairingWindow},
    protocol::{ErrorCode, Level, LinkError, LinkMethod},
    rpc::{PeerHost, RedeemChannel, RpcError},
    tls::Fingerprint,
};
use serde_json::{Value, json};
use support::TestDirectory;

struct PairingHost { pairing: Mutex<PairingWindow> }
impl PeerHost for PairingHost {
    fn call(&self, _peer: [u8; 32], _method: LinkMethod, _params: Value) -> std::pin::Pin<Box<dyn Future<Output=Result<Value, LinkError>> + Send + '_>> {
        Box::pin(async { Err(LinkError::new(ErrorCode::Unsupported, "only redemption is supported")) })
    }
    fn redeem(&self, channel: RedeemChannel) -> std::pin::Pin<Box<dyn Future<Output=Result<Value, LinkError>> + Send + '_>> {
        Box::pin(async move {
            let mut pairing = self.pairing.lock().unwrap();
            let remaining = pairing.attempts_remaining();
            let result = pairing.redeem_proof(&channel, 1_000).map_err(|error| LinkError::new(ErrorCode::Forbidden, error.to_string()));
            let grant = result?;
            assert_eq!(grant, Grant::new(Level::RunAgents));
            Ok(json!({"redeemed":true,"remaining":remaining}))
        })
    }
}

struct Fixture { target: Arc<LinkManager>, client: Arc<LinkManager>, relay: Arc<LinkManager>, audit: Arc<Mutex<Vec<AuditEvent>>>, secret: LinkSecret }
async fn fixture() -> Fixture {
    let audit = Arc::new(Mutex::new(Vec::new()));
    let config = ManagerConfig { redeem_audit: Some({ let audit = audit.clone(); Arc::new(move |event| audit.lock().unwrap().push(event)) }), ..Default::default() };
    let target_directory = TestDirectory::new("redeem-target");
    let identity = Identity::load_or_create(target_directory.path()).unwrap();
    let fp = identity.fingerprint();
    let code = LinkCode::mint("Target", &fp, Vec::new(), 10_000).unwrap();
    let secret = code.secret().clone();
    let host = Arc::new(PairingHost { pairing: Mutex::new(PairingWindow::open(code, Grant::new(Level::RunAgents))) });
    let target = Arc::new(LinkManager::with_peer_host(identity.clone(), IdentityCertificate::for_identity(&identity).unwrap(), host).with_config(config));
    target.listen("127.0.0.1:0".parse().unwrap()).await.unwrap();
    target.pairing_window().open();
    let client = joiner("client").await;
    let relay = joiner("relay").await;
    Fixture { target, client, relay, audit, secret }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let target = self.target.clone(); let client = self.client.clone(); let relay = self.relay.clone();
        std::thread::spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
            runtime.block_on(async { tokio::join!(target.stop(), client.stop(), relay.stop()); });
        }).join().unwrap();
    }
}
async fn joiner(name: &str) -> Arc<LinkManager> {
    let dir = TestDirectory::new(name);
    let identity = Identity::load_or_create(dir.path()).unwrap();
    let client = Arc::new(LinkManager::new(identity.clone(), IdentityCertificate::for_identity(&identity).unwrap(), Arc::new(awui_link::rpc::UnsupportedHost)));
    client.listen("127.0.0.1:0".parse().unwrap()).await.unwrap();
    client.pairing_window().open();
    client
}
async fn sessions(fixture: &Fixture) -> (Arc<awui_link::rpc::RpcConnection>, Arc<awui_link::rpc::RpcConnection>) {
    let target = fixture.target.address().unwrap();
    let (first, second) = tokio::join!(fixture.client.dial_pairing(target), fixture.relay.dial_pairing(target));
    (first.unwrap().0, second.unwrap().0)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_channel_proof_redeems_but_a_proof_from_another_tls_session_burns_an_attempt() {
    let fixture = fixture().await;
    let (client, relay) = sessions(&fixture).await;
    let proof = client.redeem_proof(&fixture.secret).unwrap();
    assert!(proof.proof != fixture.secret.as_standard_base64());
    assert_eq!(proof.proof.len(), 44);
    let refused = relay.request(LinkMethod::LinkRedeem, &proof).await.unwrap_err();
    assert!(matches!(refused, RpcError::Link(ref error) if error.code == ErrorCode::Forbidden));
    let accepted: Value = client.request(LinkMethod::LinkRedeem, &client.redeem_proof(&fixture.secret).unwrap()).await.unwrap();
    assert_eq!(accepted, json!({"redeemed":true,"remaining":4}));
    let again = client.request(LinkMethod::LinkRedeem, &client.redeem_proof(&fixture.secret).unwrap()).await;
    assert!(matches!(again, Err(RpcError::Link(ref error)) if error.code == ErrorCode::Forbidden && error.message == "this linking code is closed"));
    let audit = fixture.audit.lock().unwrap();
    assert_eq!(audit.len(), 3);
    assert!(audit.iter().all(|event| event.kind == "link.redeem" && event.computer.is_some()));
    assert!(audit.iter().any(|event| event.computer.as_deref() == Some(Fixture::computer(&fixture.relay).as_str())));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_raw_secret_is_refused_without_burning_an_attempt() {
    let fixture = fixture().await;
    let client = fixture.client.dial_pairing(fixture.target.address().unwrap()).await.unwrap().0;
    for payload in [json!({"secret":fixture.secret.as_standard_base64()}), json!({"secret":fixture.secret.as_standard_base64(),"proof":client.redeem_proof(&fixture.secret).unwrap().proof})] {
        assert!(matches!(client.request(LinkMethod::LinkRedeem, &payload).await, Err(RpcError::Link(ref error)) if error.code == ErrorCode::InvalidParams));
    }
    let accepted: Value = client.request(LinkMethod::LinkRedeem, &client.redeem_proof(&fixture.secret).unwrap()).await.unwrap();
    assert_eq!(accepted["remaining"], 5);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn five_relayed_proofs_burn_and_audit_without_secret_bytes() {
    let fixture = fixture().await;
    let (client, relay) = sessions(&fixture).await;
    let proof = client.redeem_proof(&fixture.secret).unwrap();
    for remaining in (0..5).rev() {
        let result = relay.request(LinkMethod::LinkRedeem, &proof).await.unwrap_err();
        assert!(matches!(result, RpcError::Link(ref error) if error.code == ErrorCode::Forbidden));
        if remaining == 0 { assert!(result.to_string().contains("burned")); }
    }
    let records = fixture.audit.lock().unwrap().clone();
    let encoded = serde_json::to_string(&records).unwrap();
    assert!(!encoded.contains(&fixture.secret.as_standard_base64()));
    assert!(!encoded.contains(&proof.proof));
    assert_eq!(records.last().unwrap().outcome, Some("burn"));
    assert!(records.iter().all(|event| event.computer.as_deref() == Some(Fixture::computer(&fixture.relay).as_str())));
}

impl Fixture {
    fn computer(manager: &Arc<LinkManager>) -> String { Fingerprint(manager.fingerprint()).to_hex() }
}
