//! The same-UID attach socket's protocol pieces (P1.5), shared by the running service and
//! `awui peer serve-stdio`. Only this uid can open the socket (0600 in a 0700 directory), and
//! this uid could already edit pins.json or run the CLI, so the one prologue line is trusted
//! exactly as much as the command line is; everything after it is the ordinary signed handshake.
//! The listener itself stays with the service that owns it (awui-http's mesh runtime).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::UnixStream;

use crate::identity::Identity;
use crate::rpc::{MeshError, StreamPeer};
use crate::serve::{ForcedPeer, HandshakeOutcome, client_handshake};

/// The first line an attaching client writes: `AWUI-MESH-ATTACH/1 <json>\n`.
pub const ATTACH_PREFIX: &[u8] = b"AWUI-MESH-ATTACH/1 ";
/// The whole prologue line's bound: a policy name and a peer name never come near it.
pub const MAX_PROLOGUE_BYTES: usize = 4096;
/// How long serve-stdio waits for a running service's socket before serving in-process.
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(1);
/// The one fallback line the spec spells exactly; serve-stdio writes it to stderr and then serves in-process.
pub const ATTACH_FALLBACK_NOTE: &str = "awui: mesh: no running awui service, serving this link in-process (tasks end with the link)";
const READ_BYTES: usize = 13 * 1024;

/// The TypeScript attach socket's path, including its strict XDG runtime-directory test:
/// `AWUI_MESH_SOCKET` wins, then a runtime dir that is a directory this uid owns at 0700,
/// else the state folder's `mesh/attach.sock`. Pure: whoever listens tightens the directory.
pub fn socket_path(override_path: Option<&std::ffi::OsStr>, runtime_dir: Option<&std::ffi::OsStr>, state_dir: &Path) -> PathBuf {
    if let Some(path) = override_path.filter(|path| !path.is_empty()) { return PathBuf::from(path); }
    if let Some(runtime) = runtime_dir.map(PathBuf::from).filter(|path| !path.as_os_str().is_empty()) {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        // SAFETY: getuid has no preconditions and cannot fail.
        let uid = unsafe { libc::getuid() };
        if std::fs::metadata(&runtime).is_ok_and(|meta| meta.is_dir() && meta.uid() == uid && meta.permissions().mode() & 0o777 == 0o700) {
            return runtime.join("awui-mesh.sock");
        }
    }
    state_dir.join("mesh").join("attach.sock")
}

/// The prologue's one JSON document: the authorized_keys forced pair, or null. Strict, so nothing extra rides along.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Prologue { pub forced: Option<ForcedPeer> }

/// Peer names exactly as serve.ts and the handshake spell them.
pub fn valid_peer(name: &str) -> bool { !name.is_empty() && name.len() <= 64 && name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-')) }
/// Policy names exactly as the pins file and the handshake spell them.
pub fn valid_policy(name: &str) -> bool { !name.is_empty() && name.len() <= 32 && name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'-')) }

/// Strict, bounded command prologue; the signed remote identity is still checked afterward.
/// Returns the forced pair and whatever protocol bytes the client pipelined behind the line.
pub async fn read_prologue<R: AsyncRead + Unpin>(socket: &mut R) -> std::io::Result<(Option<ForcedPeer>, Vec<u8>)> {
    let mut buffer = Vec::new();
    loop {
        let mut bytes = [0; READ_BYTES];
        let read = socket.read(&mut bytes).await?;
        if read == 0 { return Err(std::io::Error::new(std::io::ErrorKind::UnexpectedEof, "incomplete attach prologue")); }
        buffer.extend_from_slice(&bytes[..read]);
        let Some(newline) = buffer.iter().position(|byte| *byte == b'\n') else {
            if buffer.len() > MAX_PROLOGUE_BYTES || (buffer.len() <= ATTACH_PREFIX.len() && !ATTACH_PREFIX.starts_with(&buffer)) {
                return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "invalid or overlong attach prologue"));
            }
            continue;
        };
        if newline > MAX_PROLOGUE_BYTES { return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "overlong attach prologue")); }
        let remainder = buffer.split_off(newline + 1);
        let document = buffer[..newline].strip_prefix(ATTACH_PREFIX).ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidData, "wrong attach prefix"))?;
        let prologue: Prologue = serde_json::from_slice(document).map_err(|_| std::io::Error::new(std::io::ErrorKind::InvalidData, "invalid attach prologue JSON"))?;
        if prologue.forced.as_ref().is_some_and(|forced| !valid_peer(&forced.peer) || !valid_policy(&forced.policy)) {
            return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "invalid forced peer or policy"));
        }
        return Ok((prologue.forced, remainder));
    }
}

/// The one prologue line, exactly as serve-stdio and the owner's CLI write it.
pub fn prologue_line(forced: Option<ForcedPeer>) -> Result<Vec<u8>, String> {
    let document = serde_json::to_vec(&Prologue { forced }).map_err(|error| error.to_string())?;
    Ok([ATTACH_PREFIX, &document, b"\n"].concat())
}

/// A connected stdio client that ran the handshake itself (the owner's CLI talking to its own service).
pub struct StdioAttachment { pub peer: StreamPeer, pub outcome: HandshakeOutcome }

/// The caller must also act inside the attach deadline: this production entry never times out its own handshake.
pub async fn serve_stdio_timeout(path: &Path, forced: Option<ForcedPeer>, identity: &Identity, name: &str, expected_server_key: &[u8; 32], on_notification: impl Fn(String, serde_json::Value) + Send + Sync + 'static) -> Result<StdioAttachment, MeshError> {
    tokio::time::timeout(Duration::from_secs(15), serve_stdio(path, forced, identity, name, expected_server_key, on_notification)).await.map_err(|_| MeshError::new("link_closed", "the attach handshake exceeded 15 seconds"))?
}
pub async fn serve_stdio(path: &Path, forced: Option<ForcedPeer>, identity: &Identity, name: &str, expected_server_key: &[u8; 32], on_notification: impl Fn(String, serde_json::Value) + Send + Sync + 'static) -> Result<StdioAttachment, MeshError> {
    let mut socket = UnixStream::connect(path).await.map_err(|error| MeshError::new("link_closed", error.to_string()))?;
    let line = prologue_line(forced).map_err(|error| MeshError::new("invalid_params", error))?;
    socket.write_all(&line).await.map_err(|error| MeshError::new("link_closed", error.to_string()))?;
    let peer = StreamPeer::new(socket, false, None, Some(Arc::new(on_notification)));
    let outcome = client_handshake(&peer, identity, name, 0, Some(expected_server_key), false, &[]).await?;
    Ok(StdioAttachment { peer, outcome })
}

/// What the link's end was: "closed" when the peer's own input ended first (a finished
/// session), "closed by the service" when the daemon hung up first (a refused prologue or
/// handshake), else the socket error. Only "closed" is a clean exit for serve-stdio.
pub type PipeEnd = std::pin::Pin<Box<dyn std::future::Future<Output = String> + Send>>;

/// The client half of attach: connect within `connect_timeout`, write the one prologue line,
/// then pipe `input` into the socket and the socket into `output`, byte for byte, until the
/// socket ends. An `Err` is why there was nothing to attach to; the caller then falls back.
pub async fn connect_and_pipe<R, W>(path: &Path, forced: Option<ForcedPeer>, mut input: R, mut output: W, connect_timeout: Duration) -> Result<PipeEnd, String>
where R: AsyncRead + Unpin + Send + 'static, W: AsyncWrite + Unpin + Send + 'static {
    let socket = match tokio::time::timeout(connect_timeout, UnixStream::connect(path)).await {
        Err(_) => return Err(format!("connecting to {} timed out", path.display())),
        Ok(Err(error)) => return Err(format!("socket error: {error}")),
        Ok(Ok(socket)) => socket,
    };
    let line = prologue_line(forced)?;
    Ok(Box::pin(async move {
        let (mut from_service, mut to_service) = socket.into_split();
        if let Err(error) = to_service.write_all(&line).await { return format!("error: {error}"); }
        let input_ended = Arc::new(AtomicBool::new(false));
        let ended = input_ended.clone();
        let upstream = async move {
            let copied = tokio::io::copy(&mut input, &mut to_service).await;
            // Our own input ended: half-close so the service sees eof and ends the link cleanly.
            ended.store(true, Ordering::Release);
            let _ = to_service.shutdown().await;
            copied.map(|_| ())
        };
        let downstream = async move {
            let copied = tokio::io::copy(&mut from_service, &mut output).await;
            let _ = output.flush().await;
            copied.map(|_| ())
        };
        tokio::pin!(upstream, downstream);
        let mut upstream_done = false;
        loop {
            tokio::select! {
                result = &mut upstream, if !upstream_done => {
                    upstream_done = true;
                    if let Err(error) = result { return format!("error: {error}"); }
                }
                result = &mut downstream => {
                    return match result {
                        Err(error) => format!("error: {error}"),
                        Ok(()) if input_ended.load(Ordering::Acquire) => "closed".into(),
                        Ok(()) => "closed by the service".into(),
                    };
                }
            }
        }
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn the_prologue_reader_is_strict_and_keeps_pipelined_bytes() {
        let (mut client, mut server) = tokio::io::duplex(8192);
        let forced = Some(ForcedPeer { policy: "worker".into(), peer: "leader-box".into() });
        client.write_all(&[prologue_line(forced.clone()).unwrap(), b"{\"jsonrpc\"".to_vec()].concat()).await.unwrap();
        let (read, rest) = read_prologue(&mut server).await.unwrap();
        assert_eq!(read, forced);
        assert_eq!(rest, b"{\"jsonrpc\"");
        for bad in [&b"NOPE\n"[..], b"AWUI-MESH-ATTACH/1 {\"forced\":null,\"x\":1}\n", b"AWUI-MESH-ATTACH/1 {\"forced\":{\"policy\":\"Bad\",\"peer\":\"a\"}}\n"] {
            let (mut client, mut server) = tokio::io::duplex(8192);
            client.write_all(bad).await.unwrap();
            assert!(read_prologue(&mut server).await.is_err(), "{}", String::from_utf8_lossy(bad));
        }
        let (mut client, mut server) = tokio::io::duplex(16384);
        client.write_all(&vec![b'A'; MAX_PROLOGUE_BYTES + 1]).await.unwrap();
        assert!(read_prologue(&mut server).await.is_err());
    }

    #[test]
    fn the_socket_path_prefers_the_override_then_a_private_runtime_dir_then_state() {
        use std::os::unix::fs::PermissionsExt;
        let root = std::env::temp_dir().join(format!("awui-attach-path-{}", rand::random::<u64>()));
        let runtime = root.join("run");
        std::fs::create_dir_all(&runtime).unwrap();
        let state = root.join("state");
        assert_eq!(socket_path(Some("/x/y.sock".as_ref()), Some(runtime.as_os_str()), &state), PathBuf::from("/x/y.sock"));
        std::fs::set_permissions(&runtime, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(socket_path(Some("".as_ref()), Some(runtime.as_os_str()), &state), state.join("mesh/attach.sock"));
        std::fs::set_permissions(&runtime, std::fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(socket_path(None, Some(runtime.as_os_str()), &state), runtime.join("awui-mesh.sock"));
        assert_eq!(socket_path(None, None, &state), state.join("mesh/attach.sock"));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[tokio::test]
    async fn a_missing_socket_is_a_reason_to_fall_back_and_a_service_hangup_is_not_a_clean_close() {
        let root = std::env::temp_dir().join(format!("awui-attach-pipe-{}", rand::random::<u64>()));
        std::fs::create_dir_all(&root).unwrap();
        let path = root.join("a.sock");
        let (_input, input) = tokio::io::duplex(64);
        let Err(reason) = connect_and_pipe(&path, None, input, tokio::io::sink(), CONNECT_TIMEOUT).await else { panic!("nothing listens there") };
        assert!(reason.starts_with("socket error"), "{reason}");

        // The service reads the prologue and hangs up while our input is still open.
        let listener = tokio::net::UnixListener::bind(&path).unwrap();
        let service = tokio::spawn(async move { let (mut socket, _) = listener.accept().await.unwrap(); let forced = read_prologue(&mut socket).await.unwrap().0; drop(socket); (forced, listener) });
        let (_keep_open, input) = tokio::io::duplex(64);
        let end = connect_and_pipe(&path, None, input, tokio::io::sink(), CONNECT_TIMEOUT).await.unwrap();
        assert_eq!(end.await, "closed by the service");
        let (forced, listener) = service.await.unwrap();
        assert_eq!(forced, None);

        // Our input ends first: the service sees eof, answers, and closes — a clean close.
        let service = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let (_, mut rest) = read_prologue(&mut socket).await.unwrap();
            socket.read_to_end(&mut rest).await.unwrap();
            socket.write_all(&rest).await.unwrap();
        });
        let (mut feed, input) = tokio::io::duplex(64);
        let (output, mut echoed) = tokio::io::duplex(64);
        let end = connect_and_pipe(&path, None, input, output, CONNECT_TIMEOUT).await.unwrap();
        feed.write_all(b"ping\n").await.unwrap();
        drop(feed);
        assert_eq!(end.await, "closed");
        service.await.unwrap();
        let mut seen = Vec::new();
        echoed.read_to_end(&mut seen).await.unwrap();
        assert_eq!(seen, b"ping\n");
        std::fs::remove_dir_all(root).unwrap();
    }
}
