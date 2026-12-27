//! The managed Codex app-server daemon's one JSON-RPC WebSocket (`src/server/harness/codex.ts`
//! speaking the same protocol over a Unix socket): framing, request ids, the pending map, the
//! close edge, and one actor loop.
//!
//! Codex 0.177 ships `app-server daemon` listening on
//! `<home>/app-server-control/app-server-control.sock`: a WebSocket upgrade on a plain
//! `GET /` over a Unix stream, then line-shaped JSON-RPC frames as single text messages.
//! Attaching to that daemon is one client of the daemon's own writer locks — it never spawns
//! a second `codex app-server` process, so a probe and a chat share the metadata store the
//! way the CLI's own windows do. The stdio client (`jsonrpc::Client`) stays the path when no
//! control socket exists.
//!
//! The framing rules mirror `jsonrpc.rs`: a frame longer than `MAX_FRAME_CHARS` is a failure
//! rather than a report, daemon requests are handed to the adapter with the id the daemon
//! issued, and a response id keeps its type (string ids echo verbatim; numeric ids normalize
//! by decimal text). This transport closes only its own socket — never the daemon, and never
//! a `/daemon/shutdown` method.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use serde_json::Value;
use tokio::sync::{mpsc, Notify};
use tokio_tungstenite::tungstenite::Message;

use crate::jsonrpc::{In, MAX_FRAME_CHARS};

/// One frame's longest allowed text. The daemon advertises 16 MiB unfragmented; nothing awui
/// sends comes near this bound, and a peer that writes more is failing rather than reporting.
const MAX_WS_FRAME_CHARS: usize = MAX_FRAME_CHARS;
pub(crate) const CALL_TIMEOUT: Duration = Duration::from_secs(120);
/// One write that cannot make progress in this long is a dead socket, not a slow one.
const WRITE_TIMEOUT: Duration = Duration::from_secs(1);
/// The close frame is best effort: a daemon that does not answer it must not hold the actor.
const CLOSE_TIMEOUT: Duration = Duration::from_secs(1);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const OUTBOX_CAPACITY: usize = 256;

type Answer = Result<Value, String>;
type PendingMap = HashMap<String, Answer>;
type ExitCallback = Arc<dyn Fn() + Send + Sync>;

/// What the actor writes. `Close` is the close request — never a JSON `null`, which a request
/// or notification may legitimately carry.
enum Out {
    Frame(Value),
    Close,
}

#[derive(Default)]
struct Pending {
    answered: Mutex<PendingMap>,
    /// Set by the actor when the socket is actually gone; a later `on_exit` fires at once.
    closed: AtomicBool,
    ready: Notify,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// One managed daemon connection: requests out, notifications and requests in.
pub struct SocketClient {
    /// `None` after this client closes its own end. The bounded queue takes a stop or close
    /// request in order, and a full queue refuses work rather than growing without bound.
    outgoing: Mutex<Option<mpsc::Sender<Out>>>,
    pending: Arc<Pending>,
    next_id: AtomicU64,
    /// This chat asked for the connection to end. Pending calls return now; the actor still
    /// finishes its own close frame and only then marks `pending.closed` and fires callbacks.
    stopping: Arc<AtomicBool>,
    callbacks: Arc<Mutex<Vec<ExitCallback>>>,
}

impl SocketClient {
    /// Register the close watcher before any call it is meant to see. The callback runs once,
    /// on the actor's own close edge (or immediately when the socket is already gone).
    pub fn on_exit(&self, callback: ExitCallback) {
        let mut callbacks = lock(&self.callbacks);
        if self.pending.closed.load(Ordering::SeqCst) {
            drop(callbacks);
            callback();
            return;
        }
        callbacks.push(callback);
    }

    /// One request, answered or refused.
    pub async fn call(&self, method: &str, params: Value) -> Result<Value, String> {
        self.call_with_timeout(method, params, CALL_TIMEOUT).await
    }

    /// A bounded handshake or discovery call, distinct from a model turn that may run for hours.
    pub async fn call_with_timeout(&self, method: &str, params: Value, timeout: Duration) -> Result<Value, String> {
        if self.stopping.load(Ordering::SeqCst) || self.pending.closed.load(Ordering::SeqCst) {
            return Err(format!("{method} cannot be sent: the daemon connection is closed"));
        }
        // Client ids keep their own namespace, seeded high so a numeric daemon request id
        // never collides with one of ours (the same split the stdio client draws).
        let key = self.next_id.fetch_add(1, Ordering::Relaxed).to_string();
        let id = Value::String(key.clone());
        self.send(serde_json::json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }))?;
        let deadline = tokio::time::Instant::now() + timeout;
        loop {
            // Register the wake before reading the map. An answer (or the close edge) that
            // lands between the read and the wait then still wakes this loop, instead of being
            // discovered only at the timeout; `notify_waiters` can wake every waiter, so each
            // call checks its own id and no other call's answer is consumed by mistake.
            let wait = self.pending.ready.notified();
            tokio::pin!(wait);
            let _ = wait.as_mut().enable();
            let answer = lock(&self.pending.answered).remove(&key);
            if let Some(answer) = answer {
                return answer;
            }
            if self.pending.closed.load(Ordering::SeqCst) {
                return Err(format!("{method} closed before the daemon answered"));
            }
            if self.stopping.load(Ordering::SeqCst) {
                return Err(format!("{method} was closed by this chat"));
            }
            let left = deadline.saturating_duration_since(tokio::time::Instant::now());
            if left.is_zero() {
                // A late answer must not stay in the map for the life of the socket.
                lock(&self.pending.answered).remove(&key);
                return Err(format!("{method} was not answered in {}s", timeout.as_secs()));
            }
            let _ = tokio::time::timeout(left, wait.as_mut()).await;
        }
    }

    /// A response to one of the daemon's requests, keeping the id it issued.
    pub fn respond(&self, id: &Value, result: Value) {
        if let Err(error) = self.send(serde_json::json!({ "jsonrpc": "2.0", "id": id, "result": result })) {
            eprintln!("awui: codex socket could not answer a daemon request: {error}");
        }
    }

    /// Tell the daemon something it does not answer.
    pub fn notify(&self, method: &str) { let _ = self.send(serde_json::json!({ "jsonrpc": "2.0", "method": method })); }

    /// Refuse a request this build does not implement, in the protocol's own words.
    pub fn refuse(&self, id: &Value, method: &str) {
        if let Err(error) = self.send(serde_json::json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": { "code": -32601, "message": format!("{method} is not supported by awui") },
        })) {
            eprintln!("awui: codex socket could not refuse {method}: {error}");
        }
    }

    fn send(&self, frame: Value) -> Result<(), String> {
        if self.stopping.load(Ordering::SeqCst) {
            return Err("the daemon connection is closing".to_string());
        }
        let outgoing = lock(&self.outgoing);
        let Some(sender) = outgoing.as_ref() else {
            return Err("the daemon connection is closed".to_string());
        };
        sender.try_send(Out::Frame(frame)).map_err(|error| match error {
            mpsc::error::TrySendError::Full(_) => "codex socket writer queue full".to_string(),
            mpsc::error::TrySendError::Closed(_) => "the daemon connection is closed".to_string(),
        })
    }

    /// True once the actor has seen the socket go away (not merely requested it).
    pub(crate) fn closed(&self) -> bool {
        self.pending.closed.load(Ordering::SeqCst)
    }

    /// Close this chat's own connection. The daemon is a foreign process: this never kills it
    /// and never sends a shutdown method. Pending calls return at once; the actor sends one
    /// bounded WebSocket close frame, marks the close edge, and fires the exit callbacks once.
    pub fn kill(&self) {
        self.stopping.store(true, Ordering::SeqCst);
        self.pending.ready.notify_waiters();
        let sender = lock(&self.outgoing).take();
        if let Some(sender) = sender {
            // The stop is queued so the actor can break before the frames behind it; dropping
            // the sender after this wakes `recv` with `None` if the queue was full.
            let _ = sender.try_send(Out::Close);
        }
    }
}

impl Drop for SocketClient {
    fn drop(&mut self) {
        self.kill();
    }
}

/// The daemon's response id keeps the type it issued: string ids echo verbatim, numeric ids
/// normalize by decimal text so `1` answers a pending `1` and never a pending `"1"`.
fn id_key(id: &Value) -> String {
    match id {
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

/// Fold one parsed frame: a method is a daemon notification or request; a bare id is the answer
/// to a pending call. Anything else is ignored, never mistaken for an answer.
fn fold_frame(frame: &Value, pending: &Pending) -> Option<In> {
    if let Some(method) = frame.get("method").and_then(Value::as_str) {
        let params = frame.get("params").cloned().unwrap_or(Value::Null);
        return Some(match frame.get("id") {
            Some(id) if !id.is_null() => In::Request { id: id.clone(), method: method.to_string(), params },
            _ => In::Notify { method: method.to_string(), params },
        });
    }
    let Some(id) = frame.get("id") else { return None };
    if id.is_null() {
        return None;
    }
    let key = id_key(id);
    let answer = match frame.get("error") {
        Some(error) => Err(error.get("message").and_then(Value::as_str).unwrap_or("the daemon refused").to_string()),
        None => match frame.get("result") {
            // A frame with an id but neither result nor error is not an answer. Treating it as
            // a null result would let a malformed daemon frame settle a call before the real
            // answer arrives (and would let a test believe a start succeeded).
            Some(result) => Ok(result.clone()),
            None => return None,
        },
    };
    lock(&pending.answered).insert(key, answer);
    pending.ready.notify_waiters();
    None
}

fn fold_text(text: &str, pending: &Pending) -> Option<In> {
    if text.len() > MAX_WS_FRAME_CHARS {
        return None;
    }
    let Ok(frame) = serde_json::from_str::<Value>(text.trim()) else { return None };
    fold_frame(&frame, pending)
}

fn fold_bytes(bytes: &[u8], pending: &Pending) -> Option<In> {
    if bytes.len() > MAX_WS_FRAME_CHARS {
        return None;
    }
    let Ok(frame) = serde_json::from_slice::<Value>(bytes) else { return None };
    fold_frame(&frame, pending)
}

/// Hand a daemon frame to the adapter. When the owner stopped reading, a request is refused on
/// the id the daemon issued so it does not sit unanswered; the actor then closes its own socket.
fn forward_frame(sender: &mpsc::UnboundedSender<In>, incoming: In, client: &Weak<SocketClient>) -> bool {
    let refusal = match &incoming {
        In::Request { id, method, .. } => Some((id.clone(), method.clone())),
        In::Notify { .. } => None,
    };
    if sender.send(incoming).is_ok() {
        return true;
    }
    if let Some((id, method)) = refusal
        && let Some(client) = client.upgrade()
    {
        client.refuse(&id, &method);
    }
    false
}

fn take_callbacks(callbacks: &Mutex<Vec<ExitCallback>>) -> Vec<ExitCallback> {
    std::mem::take(&mut *lock(callbacks))
}

/// Connect, shake hands, and run the actor on one OS thread with its own current-thread
/// runtime. The handshake verdict travels back synchronously, so a failed connect fails fast
/// instead of at the first call's timeout. A home with a socket must never fall back to a
/// second `codex app-server` child: the daemon already owns the store and its writer locks.
fn connect(socket: &Path) -> Result<(Arc<SocketClient>, mpsc::UnboundedReceiver<In>), String> {
    let path = socket.to_path_buf();
    let (built, built_rx) = std::sync::mpsc::channel::<Result<(Arc<SocketClient>, mpsc::UnboundedReceiver<In>), String>>();
    std::thread::Builder::new()
        .name("codex-ws".to_string())
        .spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build();
            let Ok(runtime) = runtime else {
                let _ = built.send(Err("the daemon actor runtime did not build".to_string()));
                return;
            };
            let _ = runtime.block_on(run_actor(path, built));
        })
        .map_err(|error| format!("the daemon actor thread failed to start: {error}"))?;
    built_rx.recv_timeout(CONNECT_TIMEOUT).map_err(|_| "the daemon connection did not open in time".to_string())?
}

async fn run_actor(
    path: PathBuf,
    built: std::sync::mpsc::Sender<Result<(Arc<SocketClient>, mpsc::UnboundedReceiver<In>), String>>,
) -> Result<(), String> {
    use tokio_tungstenite::tungstenite::client::IntoClientRequest;

    let handshake = tokio::time::timeout(CONNECT_TIMEOUT, async {
        let socket = open_socket(&path).await.map_err(|error| match error.kind() {
            std::io::ErrorKind::ConnectionRefused | std::io::ErrorKind::NotFound => NO_LISTENER.to_string(),
            _ => format!("the daemon socket did not connect: {error}"),
        })?;
        // The daemon upgrades a plain GET on its Unix socket: no host, no TLS, no origin.
        let request = "ws://localhost/".to_string().into_client_request()
            .map_err(|error| format!("the daemon handshake request is malformed: {error}"))?;
        let (ws, _response) = tokio_tungstenite::client_async(request, socket)
            .await
            .map_err(|error| format!("the daemon did not complete the WebSocket handshake: {error}"))?;
        Ok::<_, String>(ws)
    }).await;
    let ws = match handshake {
        Ok(Ok(ws)) => ws,
        Ok(Err(error)) => {
            let _ = built.send(Err(error));
            return Ok(());
        }
        Err(_) => {
            let _ = built.send(Err(format!("the daemon did not complete the WebSocket handshake in {}s", CONNECT_TIMEOUT.as_secs())));
            return Ok(());
        }
    };
    let (mut sink, mut stream) = ws.split();

    let (outgoing, mut outgoing_rx) = mpsc::channel::<Out>(OUTBOX_CAPACITY);
    let (incoming_tx, incoming_rx) = mpsc::unbounded_channel::<In>();
    let pending = Arc::new(Pending::default());
    let stopping = Arc::new(AtomicBool::new(false));
    let callbacks: Arc<Mutex<Vec<ExitCallback>>> = Arc::new(Mutex::new(Vec::new()));
    let client = Arc::new(SocketClient {
        outgoing: Mutex::new(Some(outgoing)),
        pending: Arc::clone(&pending),
        next_id: AtomicU64::new(1),
        stopping: Arc::clone(&stopping),
        callbacks: Arc::clone(&callbacks),
    });
    if built.send(Ok((Arc::clone(&client), incoming_rx))).is_err() {
        return Ok(());
    }
    // The actor watches for the owner leaving, but the owner (not the actor) keeps the client
    // alive; a weak reference is enough to refuse a late request on that id.
    let client_weak = Arc::downgrade(&client);
    drop(client);

    loop {
        if stopping.load(Ordering::SeqCst) {
            break;
        }
        tokio::select! {
            command = outgoing_rx.recv() => {
                match command {
                    Some(Out::Frame(frame)) => {
                        // A stop requested while this frame was queued ends the transport: the
                        // socket closes after the one frame already in flight, so a dead or
                        // unresponsive daemon cannot hold this chat open for a long backlog.
                        if stopping.load(Ordering::SeqCst) {
                            break;
                        }
                        let text = frame.to_string();
                        if text.len() > MAX_WS_FRAME_CHARS {
                            break;
                        }
                        match tokio::time::timeout(WRITE_TIMEOUT, sink.send(Message::text(text))).await {
                            Ok(Ok(())) => {}
                            _ => break,
                        }
                    }
                    Some(Out::Close) | None => break,
                }
            }
            message = stream.next() => {
                match message {
                    Some(Ok(Message::Text(text))) => {
                        if let Some(incoming) = fold_text(&text, &pending)
                            && !forward_frame(&incoming_tx, incoming, &client_weak)
                        {
                            break;
                        }
                    }
                    Some(Ok(Message::Binary(bytes))) => {
                        if let Some(incoming) = fold_bytes(&bytes, &pending)
                            && !forward_frame(&incoming_tx, incoming, &client_weak)
                        {
                            break;
                        }
                    }
                    Some(Ok(Message::Ping(payload))) => {
                        if tokio::time::timeout(WRITE_TIMEOUT, sink.send(Message::Pong(payload))).await.is_err() {
                            break;
                        }
                    }
                    Some(Ok(Message::Close(_))) | None => break,
                    Some(Ok(_)) => {}
                    Some(Err(_)) => break,
                }
            }
        }
    }

    // One bounded close handshake for our own half; then dropping the split stream closes the
    // Unix socket. The daemon keeps serving its other clients.
    let _ = tokio::time::timeout(CLOSE_TIMEOUT, sink.send(Message::Close(None))).await;
    pending.closed.store(true, Ordering::SeqCst);
    pending.ready.notify_waiters();
    for callback in take_callbacks(&callbacks) {
        callback();
    }
    Ok(())
}

#[cfg(unix)]
async fn open_socket(path: &Path) -> std::io::Result<tokio::net::UnixStream> { tokio::net::UnixStream::connect(path).await }

/// Codex's daemon listens only on a Unix socket, so elsewhere there is none to reach and every chat speaks stdio.
#[cfg(not(unix))]
async fn open_socket(_path: &Path) -> std::io::Result<tokio::io::DuplexStream> { Err(std::io::ErrorKind::Unsupported.into()) }

/// The control socket a Codex home advertises, if it exists and is a socket:
/// `<home>/app-server-control/app-server-control.sock`. The daemon commonly writes that name
/// as a symlink into its private temp root, so the metadata is read through the link; a
/// regular file there (or a dangling link) is not a daemon, and the stdio path stays.
#[cfg(not(unix))]
pub(crate) fn control_socket(_home: &Path) -> Option<PathBuf> { None }

#[cfg(unix)]
pub(crate) fn control_socket(home: &Path) -> Option<PathBuf> {
    use std::os::unix::fs::FileTypeExt;
    let path = home.join("app-server-control").join("app-server-control.sock");
    std::fs::metadata(&path).ok().filter(|meta| meta.file_type().is_socket()).map(|_| path)
}

/// Connect to one explicit control socket and hand back its client and the daemon's frames.
/// The caller sends `initialize`; nothing is assumed about the daemon's thread state here.
pub fn attach_socket(socket: &Path) -> Result<(Arc<SocketClient>, mpsc::UnboundedReceiver<In>), String> {
    connect(socket)
}

/// A control socket nothing listens on: the daemon that made it has exited (its symlinked
/// temp socket survives it), so there is no writer to race and the home has no daemon.
const NO_LISTENER: &str = "the daemon socket has no listener";

/// Connect to the home's managed daemon, or `None` when the home has no daemon: no control
/// socket, or one left by a daemon that is gone. A failed handshake with a daemon that is
/// there is an error the caller reports, never a second writer process.
pub fn attach(home: &Path) -> Result<Option<(Arc<SocketClient>, mpsc::UnboundedReceiver<In>)>, String> {
    let Some(socket) = control_socket(home) else { return Ok(None) };
    match attach_socket(&socket) {
        Err(error) if error == NO_LISTENER => Ok(None),
        other => other.map(Some),
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;
    use tokio::net::{UnixListener, UnixStream};
    use tokio_tungstenite::{accept_async, WebSocketStream};

    fn bind(scratch: &crate::testing::Scratch, home: bool) -> (PathBuf, UnixListener) {
        let socket = if home {
            let dir = scratch.path.join("codex").join("app-server-control");
            std::fs::create_dir_all(&dir).unwrap();
            dir.join("app-server-control.sock")
        } else {
            scratch.path.join("daemon.sock")
        };
        let listener = UnixListener::bind(&socket).unwrap();
        (socket, listener)
    }

    async fn next_json(ws: &mut WebSocketStream<UnixStream>) -> Value {
        loop {
            let message = tokio::time::timeout(Duration::from_secs(5), ws.next())
                .await
                .expect("a frame arrives")
                .expect("the socket stays open")
                .expect("the frame is valid");
            match message {
                Message::Text(text) => return serde_json::from_str(text.as_str()).expect("a JSON frame"),
                Message::Close(_) => panic!("closed before the expected JSON frame"),
                _ => {}
            }
        }
    }

    async fn send_json(ws: &mut WebSocketStream<UnixStream>, frame: Value) {
        ws.send(Message::text(frame.to_string())).await.unwrap();
    }

    /// Wait for the actor's real close edge, not merely the request that asked for it.
    async fn wait_for_close(client: &SocketClient) {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        while !client.closed() {
            assert!(tokio::time::Instant::now() < deadline, "the socket never reported its close");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    /// The daemon answers one call and then holds the socket until the client closes it.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn attach_shakes_hands_and_bounded_calls_follow_the_daemon_shape() {
        let scratch = crate::testing::Scratch::new("codex-ws");
        let (_socket, listener) = bind(&scratch, true);
        let server = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let mut ws = accept_async(stream).await.unwrap();
            let init = next_json(&mut ws).await;
            assert_eq!(init["method"], "initialize");
            send_json(&mut ws, serde_json::json!({
                "jsonrpc": "2.0", "id": init["id"], "result": { "userAgent": "codex-tui/0.177.1 fixture" }
            })).await;
            let models = next_json(&mut ws).await;
            assert_eq!(models["method"], "model/list");
            send_json(&mut ws, serde_json::json!({
                "jsonrpc": "2.0", "id": models["id"], "result": { "data": [
                    { "model": "gpt-6.2-sol", "displayName": "GPT-6.2-Sol", "isDefault": true,
                      "supportedReasoningEfforts": [{ "reasoningEffort": "low" }, { "reasoningEffort": "high" }] },
                    { "model": "gpt-6.2-mini", "displayName": "GPT-6.2-Mini", "isDefault": false,
                      "supportedReasoningEfforts": [{ "reasoningEffort": "medium" }] }
                ] }
            })).await;
            while let Some(message) = ws.next().await {
                match message {
                    Ok(Message::Close(_)) | Err(_) => break,
                    _ => {}
                }
            }
        });

        let home = scratch.path.join("codex");
        let (client, mut incoming) = attach(&home).expect("the home's socket attaches").expect("a managed daemon");
        let answer = client.call("initialize", serde_json::json!({ "clientInfo": { "name": "awui" } })).await.expect("initialize answers");
        assert!(answer["userAgent"].as_str().unwrap_or_default().contains("0.177.1"));
        let models = client.call("model/list", serde_json::json!({ "includeHidden": false })).await.expect("model/list answers");
        assert_eq!(models["data"].as_array().map(Vec::len), Some(2));
        assert_eq!(models["data"][0]["model"], "gpt-6.2-sol");
        assert!(incoming.try_recv().is_err(), "a response is not a notification");
        client.kill();
        wait_for_close(&client).await;
        tokio::time::timeout(Duration::from_secs(5), server).await.expect("the server ends").unwrap();
    }

    /// A daemon request reaches the adapter with the id the daemon issued, and both an answer
    /// and this build's refusal travel back on that id.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn server_requests_are_forwarded_and_answered_on_the_id_they_issued() {
        let scratch = crate::testing::Scratch::new("codex-ws-srq");
        let (socket, listener) = bind(&scratch, false);
        let server = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let mut ws = accept_async(stream).await.unwrap();
            let init = next_json(&mut ws).await;
            send_json(&mut ws, serde_json::json!({ "jsonrpc": "2.0", "id": init["id"], "result": {} })).await;
            send_json(&mut ws, serde_json::json!({
                "jsonrpc": "2.0", "id": 500, "method": "item/tool/requestUserInput", "params": { "questions": [] }
            })).await;
            let answer = next_json(&mut ws).await;
            assert_eq!(answer["id"], serde_json::json!(500));
            assert_eq!(answer["result"], serde_json::json!({ "answers": {} }));
            send_json(&mut ws, serde_json::json!({
                "jsonrpc": "2.0", "id": "srv-2", "method": "unknown/method", "params": {}
            })).await;
            let refused = next_json(&mut ws).await;
            assert_eq!(refused["id"], serde_json::json!("srv-2"));
            assert_eq!(refused["error"]["code"], serde_json::json!(-32601));
            assert!(refused["error"]["message"].as_str().unwrap_or_default().contains("not supported"));
        });

        let (client, mut incoming) = attach_socket(&socket).expect("the fixture daemon shakes hands");
        client.call("initialize", serde_json::json!({})).await.expect("initialize answers");
        let first = tokio::time::timeout(Duration::from_secs(5), incoming.recv()).await.expect("a daemon request").expect("the channel is open");
        match first {
            In::Request { id, method, .. } => {
                assert_eq!(id, serde_json::json!(500));
                assert_eq!(method, "item/tool/requestUserInput");
                client.respond(&id, serde_json::json!({ "answers": {} }));
            }
            other => panic!("expected a request, got {other:?}"),
        }
        let second = tokio::time::timeout(Duration::from_secs(5), incoming.recv()).await.expect("a second daemon request").expect("the channel is open");
        match second {
            In::Request { id, method, .. } => {
                assert_eq!(id, serde_json::json!("srv-2"));
                assert_eq!(method, "unknown/method");
                client.refuse(&id, &method);
            }
            other => panic!("expected a request, got {other:?}"),
        }
        tokio::time::timeout(Duration::from_secs(5), server).await.expect("the server ends").unwrap();
    }

    /// The daemon going away wakes a pending call and reports the close exactly once.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_remote_close_ends_pending_calls_and_reports_the_owner_once() {
        let scratch = crate::testing::Scratch::new("codex-ws-close");
        let (socket, listener) = bind(&scratch, false);
        let server = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let mut ws = accept_async(stream).await.unwrap();
            let _ = next_json(&mut ws).await;
            drop(ws);
        });
        let (client, _incoming) = attach_socket(&socket).expect("the fixture daemon shakes hands");
        let reports = Arc::new(AtomicUsize::new(0));
        let counted = Arc::clone(&reports);
        let closed = Arc::new(Notify::new());
        let wake = Arc::clone(&closed);
        client.on_exit(Arc::new(move || {
            counted.fetch_add(1, Ordering::SeqCst);
            wake.notify_one();
        }));
        let pending = {
            let client = Arc::clone(&client);
            tokio::spawn(async move { client.call_with_timeout("never/answer", serde_json::json!({}), Duration::from_secs(30)).await })
        };
        let answer = tokio::time::timeout(Duration::from_secs(5), pending).await.expect("the close ends the call").expect("the task joins");
        assert!(answer.is_err(), "a closed transport does not answer");
        tokio::time::timeout(Duration::from_secs(5), closed.notified()).await.expect("the close is reported");
        wait_for_close(&client).await;
        assert_eq!(reports.load(Ordering::SeqCst), 1);
        // A second close request is not a second report.
        client.kill();
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(reports.load(Ordering::SeqCst), 1);
        let _ = server.await;
    }

    /// This chat's own kill closes its socket, wakes pending calls, and never asks the daemon
    /// to shut down.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn kill_closes_only_this_connection_and_wakes_a_pending_call() {
        let scratch = crate::testing::Scratch::new("codex-ws-kill");
        let (socket, listener) = bind(&scratch, false);
        let (seen_tx, seen_rx) = tokio::sync::oneshot::channel();
        let server = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let mut ws = accept_async(stream).await.unwrap();
            let frame = next_json(&mut ws).await;
            assert_eq!(frame["method"], "never/answer");
            let _ = seen_tx.send(());
            loop {
                match ws.next().await {
                    Some(Ok(Message::Close(_))) | Some(Err(_)) | None => break,
                    Some(Ok(Message::Text(text))) => {
                        let frame: Value = serde_json::from_str(&text).unwrap();
                        assert_ne!(frame["method"], "daemon/shutdown", "awui never shuts a foreign daemon down");
                    }
                    _ => {}
                }
            }
        });
        let (client, _incoming) = attach_socket(&socket).expect("the fixture daemon shakes hands");
        let pending = {
            let client = Arc::clone(&client);
            tokio::spawn(async move { client.call_with_timeout("never/answer", serde_json::json!({}), Duration::from_secs(30)).await })
        };
        tokio::time::timeout(Duration::from_secs(5), seen_rx).await.expect("the request reaches the daemon").expect("the server signals");
        client.kill();
        let answer = tokio::time::timeout(Duration::from_secs(5), pending).await.expect("the kill ends the call").expect("the task joins");
        assert!(answer.is_err(), "a closed transport does not answer");
        assert!(client.call("initialize", serde_json::json!({})).await.is_err(), "a closed client refuses new calls");
        wait_for_close(&client).await;
        tokio::time::timeout(Duration::from_secs(5), server).await.expect("the server sees the close").unwrap();
    }

    /// Two calls in flight, answered newest first: every waiter must be woken by its own id,
    /// and neither call may consume the other's answer.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn overlapping_calls_are_answered_by_id_in_reverse_order() {
        let scratch = crate::testing::Scratch::new("codex-ws-overlap");
        let (socket, listener) = bind(&scratch, false);
        let server = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let mut ws = accept_async(stream).await.unwrap();
            let one = next_json(&mut ws).await;
            let two = next_json(&mut ws).await;
            assert_eq!(one["method"], "one");
            assert_eq!(two["method"], "two");
            send_json(&mut ws, serde_json::json!({ "jsonrpc": "2.0", "id": two["id"], "result": { "reply": "answertwo" } })).await;
            tokio::time::sleep(Duration::from_millis(50)).await;
            send_json(&mut ws, serde_json::json!({ "jsonrpc": "2.0", "id": one["id"], "result": { "reply": "answerone" } })).await;
            while let Some(message) = ws.next().await {
                match message {
                    Ok(Message::Close(_)) | Err(_) => break,
                    _ => {}
                }
            }
        });
        let (client, _incoming) = attach_socket(&socket).expect("the fixture daemon shakes hands");
        let first = client.call("one", serde_json::json!({}));
        let second = client.call("two", serde_json::json!({}));
        let (first, second) = tokio::join!(
            tokio::time::timeout(Duration::from_secs(3), first),
            tokio::time::timeout(Duration::from_secs(3), second),
        );
        assert_eq!(first.expect("the first call answers").expect("no call error")["reply"], "answerone");
        assert_eq!(second.expect("the second call answers").expect("no call error")["reply"], "answertwo");
        client.kill();
        wait_for_close(&client).await;
        tokio::time::timeout(Duration::from_secs(5), server).await.expect("the server ends").unwrap();
    }

    /// A frame with an id but no result and no error is not an answer; the real answer that
    /// follows must still settle the call, with its value.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_frame_without_result_or_error_never_settles_a_call() {
        let scratch = crate::testing::Scratch::new("codex-ws-malformed");
        let (socket, listener) = bind(&scratch, false);
        let server = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let mut ws = accept_async(stream).await.unwrap();
            let init = next_json(&mut ws).await;
            send_json(&mut ws, serde_json::json!({ "jsonrpc": "2.0", "id": init["id"], "someField": [true] })).await;
            tokio::time::sleep(Duration::from_millis(100)).await;
            send_json(&mut ws, serde_json::json!({ "jsonrpc": "2.0", "id": init["id"], "result": { "ok": "real" } })).await;
            while let Some(message) = ws.next().await {
                match message {
                    Ok(Message::Close(_)) | Err(_) => break,
                    _ => {}
                }
            }
        });
        let (client, _incoming) = attach_socket(&socket).expect("the fixture daemon shakes hands");
        let answer = tokio::time::timeout(Duration::from_secs(3), client.call("initialize", serde_json::json!({})))
            .await.expect("the real answer arrives").expect("no call error");
        assert_eq!(answer["ok"], "real");
        assert!(!client.closed(), "a malformed frame is not a close edge");
        client.kill();
        wait_for_close(&client).await;
        tokio::time::timeout(Duration::from_secs(5), server).await.expect("the server ends").unwrap();
    }

    /// A daemon that stops reading must not hold the chat forever: the write times out, the
    /// kill closes promptly, and a pending call returns an error.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn kill_ends_a_transport_whose_daemon_stops_reading() {
        let scratch = crate::testing::Scratch::new("codex-ws-stalled");
        let (socket, listener) = bind(&scratch, false);
        let (accepted, accepted_rx) = tokio::sync::oneshot::channel();
        let server = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let ws = accept_async(stream).await.unwrap();
            let _ = accepted.send(());
            // Never read again; the receive buffer fills under the large frame.
            tokio::time::sleep(Duration::from_secs(30)).await;
            drop(ws);
        });
        let (client, _incoming) = attach_socket(&socket).expect("the fixture daemon shakes hands");
        tokio::time::timeout(Duration::from_secs(5), accepted_rx).await.expect("the server accepts").unwrap();
        let payload = "x".repeat(3 * 1024 * 1024);
        let pending = {
            let client = Arc::clone(&client);
            tokio::spawn(async move { client.call_with_timeout("large", serde_json::json!({ "data": payload }), Duration::from_secs(30)).await })
        };
        tokio::time::sleep(Duration::from_millis(100)).await;
        client.kill();
        let answer = tokio::time::timeout(Duration::from_secs(5), pending).await.expect("the kill ends the call").expect("the task joins");
        assert!(answer.is_err(), "a stalled transport does not answer");
        wait_for_close(&client).await;
        server.abort();
        let _ = server.await;
    }

    #[test]
    fn a_socket_its_daemon_left_behind_is_no_daemon() {
        let scratch = crate::testing::Scratch::new("codex-ws-stale");
        let home = scratch.path.join("codex");
        let dir = home.join("app-server-control");
        std::fs::create_dir_all(&dir).unwrap();
        // The daemon exited: its socket file survives, and nothing listens on it.
        let socket = dir.join("app-server-control.sock");
        drop(std::os::unix::net::UnixListener::bind(&socket).unwrap());
        // A child another test is starting holds a copy of the listener until its exec.
        while std::os::unix::net::UnixStream::connect(&socket).is_ok() { std::thread::sleep(Duration::from_millis(1)); }
        assert!(control_socket(&home).is_some(), "the file is still a socket");
        let attached = attach(&home);
        assert!(matches!(attached, Ok(None)), "a stale socket falls back to the chat's own child: {:?}", attached.as_ref().err());
    }

    #[test]
    fn control_socket_reads_the_home_and_refuses_a_regular_file() {
        let scratch = crate::testing::Scratch::new("codex-ws-path");
        let home = scratch.path.join("codex");
        let dir = home.join("app-server-control");
        std::fs::create_dir_all(&dir).unwrap();
        let socket = dir.join("app-server-control.sock");
        std::fs::write(&socket, "").unwrap();
        assert_eq!(control_socket(&home), None, "a regular file is not a daemon");
        std::fs::remove_file(&socket).unwrap();
        let listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
        assert_eq!(control_socket(&home), Some(socket.clone()));
        drop(listener);
        std::fs::remove_file(&socket).unwrap();
        // The daemon writes the name as a symlink into its private temp root.
        let real = scratch.path.join("real.sock");
        let listener = std::os::unix::net::UnixListener::bind(&real).unwrap();
        std::os::unix::fs::symlink(&real, &socket).unwrap();
        assert_eq!(control_socket(&home), Some(socket), "the link is read through to its socket");
        drop(listener);
    }

    #[test]
    fn a_frame_past_the_bound_is_not_parsed() {
        let pending = Pending::default();
        let big = format!("{{\"id\":1,\"result\":{}}}", " ".repeat(MAX_WS_FRAME_CHARS + 1));
        assert!(fold_text(&big, &pending).is_none());
    }
}
