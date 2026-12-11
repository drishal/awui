//! Transport-neutral client construction. Production SSH/docker/TLS dialers stay outside
//! this crate; tests use real stream pairs, never a mocked JSON-RPC response.

use std::sync::Arc;
use tokio::io::DuplexStream;
use crate::{rpc::StreamPeer, serve::{HandshakeOutcome, MeshService, client_handshake, serve_link}};
use crate::identity::Identity;

/// A client connected to one serving task. The preamble and both signed handshakes travel
/// through the returned stream pair exactly once; no test callback can bypass them.
pub struct Connected {
    pub peer: StreamPeer,
    pub outcome: HandshakeOutcome,
    pub serving: tokio::task::JoinHandle<String>,
}

pub async fn connect_memory(service: Arc<MeshService>, identity: &Identity, name: &str, expected_key: Option<&[u8; 32]>, tofu: bool, binding: &[u8]) -> Result<Connected, crate::rpc::MeshError> {
    let (client_stream, server_stream): (DuplexStream, DuplexStream) = tokio::io::duplex(64 * 1024);
    let serving = tokio::spawn(serve_link(service, server_stream));
    let peer = StreamPeer::new(client_stream, false, None, None);
    match client_handshake(&peer, identity, name, 0, expected_key, tofu, binding).await {
        Ok(outcome) => Ok(Connected { peer, outcome, serving }),
        Err(error) => { serving.abort(); Err(error) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{config::{MeshSettings, MeshFileConfig}, serve::{Hook, Settings}, store::PinBook};

    fn settings() -> MeshSettings { MeshFileConfig { enabled: Some(true), ..Default::default() }.effective() }
    fn hook(root: &std::path::Path, pins: PinBook) -> Hook {
        let settings = settings();
        { let peers_file = root.join("peers.json"); Arc::new(move || Ok(Settings { settings: settings.clone(), pins: pins.clone(), peers_file: peers_file.clone() })) }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_memory_link_performs_only_one_signed_handshake_and_serves_ping() {
        let root = std::env::temp_dir().join(format!("awui-mesh-connect-{}", rand::random::<u64>()));
        let identity = std::sync::Arc::new(Identity::generate());
        let client = Identity::generate();
        let pins = PinBook::new(root.join("pins.json"));

        let service = Arc::new(MeshService::new(identity.clone(), "target-box".into(), root.clone(), hook(&root, pins)));
        let connected = connect_memory(service, &client, "leader-box", Some(identity.public_key()), false, &[]).await.unwrap();
        assert_eq!(connected.outcome.server_name, "target-box");
        assert!(!connected.outcome.paired);
        assert_eq!(connected.peer.request("peer.ping", serde_json::json!({})).await.unwrap(), serde_json::json!({}));
        assert_eq!(connected.peer.request("peer.info", serde_json::json!({})).await.unwrap_err().code(), "not_paired");
        connected.peer.close("closed");
        assert!(tokio::time::timeout(std::time::Duration::from_secs(2), connected.serving).await.is_ok());
        let _ = tokio::fs::remove_dir_all(root).await;
    }
}
