//! The leader's one-shot connect for the peer CLI (`add`, `test`, `cat`, `tasks`): find the
//! peer in config.yml's `mesh.peers` merged with peers.json, start its transport (a spawned
//! ssh/container worker, or a TLS dial), and run the signed handshake against the outbound pin,
//! or TOFU when the caller asked for first contact. A failed connect always stops and reaps the
//! child it started, and a worker that never came up says why through its stderr tail.
//! Unlike TypeScript's PeerManager this keeps no live-link cache: a CLI run is one shot.

use std::path::PathBuf;
use std::time::Duration;

use serde_json::Value;

use crate::identity::Identity;
use crate::rpc::{MeshError, StreamPeer};
use crate::serve::{HandshakeOutcome, client_handshake};
use crate::spawn::{PeerLink, PeerProcess, link_of, spawn_link_on_path};
use crate::store::{PeerEntry, PinBook, merge_peers, public_key_bytes};

/// How long a TLS dial may take before the link is given up (TypeScript's connectTls bound).
const TLS_DIAL: Duration = Duration::from_secs(10);
/// How long a killed worker gets to be reaped and to flush its last stderr.
const REAP: Duration = Duration::from_secs(5);

/// Why a connect failed: the wire code when the far side or the link named one, and the words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectError { pub code: Option<String>, pub message: String }
impl ConnectError {
    fn plain(message: impl Into<String>) -> Self { Self { code: None, message: message.into() } }
}
impl std::fmt::Display for ConnectError {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { out.write_str(&self.message) }
}

/// What one connect reads: who this node is, its pins, and every peer it knows how to reach.
pub struct Connector {
    pub state_dir: PathBuf,
    /// This node's own mesh name: what the handshake presents and the accept line names.
    pub local_name: String,
    pub pins: PinBook,
    /// config.yml's peers; the saved ones are merged under them (config wins on a name clash).
    pub configured: Vec<PeerEntry>,
    pub saved: Vec<PeerEntry>,
    /// The PATH a spawned worker's program is found on (`spawn::LINK_ENV`).
    pub path: Option<std::ffi::OsString>,
}

/// One live link to a peer. `close` (or dropping it) stops the worker it spawned.
pub struct PeerConnection {
    /// The peer's name as config.yml or peers.json spells it.
    pub name: String,
    pub outcome: HandshakeOutcome,
    pub peer: StreamPeer,
    process: Option<PeerProcess>,
}
impl PeerConnection {
    /// One request on the link, answered or refused in the far side's own words.
    pub async fn request(&self, method: &str, params: Value) -> Result<Value, MeshError> { self.peer.request(method, params).await }

    /// The link's own close, then the worker stopped and reaped, as TypeScript's close does.
    pub async fn close(mut self) {
        self.peer.close("closed by the leader");
        if let Some(mut process) = self.process.take() {
            let _ = process.kill().await;
            let _ = process.wait(REAP).await;
        }
    }
}

/// The link error codes whose message a worker's stderr tail can explain (a command that never ran).
fn tail_explains(error: &MeshError) -> bool { matches!(error.code(), "timeout" | "link_closed") }

impl Connector {
    /// The entry for a peer name, case-insensitively (the schema keeps names unique that way).
    pub fn find(&self, name: &str) -> Option<PeerEntry> {
        merge_peers(&self.configured, &self.saved).into_iter().find(|peer| peer.name.eq_ignore_ascii_case(name))
    }

    /// Bring a link up and through the handshake. With `tofu` an unpinned key is accepted for
    /// the caller to confirm; without it, a link the target has not accepted is an error.
    pub async fn connect(&self, name: &str, tofu: bool) -> Result<PeerConnection, ConnectError> {
        let entry = self.find(name).ok_or_else(|| ConnectError::plain(format!("No mesh peer called \"{name}\" is configured")))?;
        let link = link_of(&entry).map_err(ConnectError::plain)?;
        let dir = self.state_dir.clone();
        let identity = tokio::task::spawn_blocking(move || Identity::load_or_create(&dir)).await.map_err(|error| ConnectError::plain(error.to_string()))?.map_err(ConnectError::plain)?;
        let pinned = self.pins.snapshot().map_err(ConnectError::plain)?.outbound.get(&entry.name).map(|pin| public_key_bytes(&pin.public_key)).transpose().map_err(ConnectError::plain)?;
        let (peer, mut process, binding) = match &link {
            PeerLink::Tls { address } => {
                // Direct TLS: the certificate is never the trust — the pin and the binding are.
                let socket = tokio::net::lookup_host(address.as_str()).await.map_err(|error| ConnectError::plain(error.to_string()))?
                    .next().ok_or_else(|| ConnectError::plain(format!("{address} resolved to no address")))?;
                let dialed = crate::tls::dial_tls(socket, TLS_DIAL).await.map_err(|error| ConnectError::plain(error.to_string()))?;
                let (peer, binding) = dialed.into_stream_peer();
                (peer, None, binding.to_vec())
            }
            _ => {
                let spawned = spawn_link_on_path(&link, &self.local_name, self.path.as_deref()).map_err(ConnectError::plain)?;
                let (peer, process) = spawned.into_peer();
                (peer, Some(process), Vec::new())
            }
        };
        let failed = async |peer: StreamPeer, process: &mut Option<PeerProcess>, error: ConnectError, explain: bool| -> ConnectError {
            peer.close("connect failed");
            drop(peer);
            let Some(mut process) = process.take() else { return error };
            let _ = process.kill().await;
            let _ = process.wait(REAP).await;
            // A worker that never came up (no awui on the far side, a bad path) says why on
            // stderr; that tail is the only diagnostic the caller of a dead link ever gets.
            let tail = process.stderr_tail().await;
            if explain && !tail.is_empty() { ConnectError { code: error.code, message: format!("{}\n{}'s stderr: {}", error.message, entry.name, tail) } } else { error }
        };
        let outcome = match client_handshake(&peer, &identity, &self.local_name, 0, pinned.as_ref(), tofu, &binding).await {
            Ok(outcome) => outcome,
            Err(error) => {
                let explain = tail_explains(&error);
                let plain = ConnectError { code: Some(error.code().to_string()), message: error.message().to_string() };
                return Err(failed(peer, &mut process, plain, explain).await);
            }
        };
        if !outcome.paired && !tofu {
            // Not paired is the normal first-contact state. The fix is a command on the target, and
            // a link that will refuse every task is worth nothing to the caller, so it never leaves here.
            let refusal = ConnectError::plain(format!("Peer \"{}\" has not accepted this machine yet. On the target, run: awui peer accept {} --policy worker", entry.name, self.local_name));
            return Err(failed(peer, &mut process, refusal, false).await);
        }
        Ok(PeerConnection { name: entry.name.clone(), outcome, peer, process })
    }
}
