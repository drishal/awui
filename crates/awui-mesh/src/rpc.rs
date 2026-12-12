//! Newline-delimited awui-mesh/1 JSON-RPC. The reader bounds bytes and shell noise;
//! one writer and one reader preserve exactly one response per incoming request.
//! Transport and service code share this contract through StreamPeer, not local stubs.

use std::future::Future;
use serde_json::{Value, json};

pub const PREAMBLE: &[u8] = b"AWUI-MESH/1 READY\n";
pub const MAX_LINE_BYTES: usize = 1024 * 1024;
pub const MAX_NOISE_BYTES: usize = 64 * 1024;
pub const MAX_QUEUED_BYTES: usize = 16 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MeshError { number: i32, code: String, message: String }
impl MeshError {
    pub fn new(code: &str, message: impl Into<String>) -> Self {
        let number = match code { "parse_error" => -32700, "invalid_request" => -32600, "method_not_found" => -32601, "invalid_params" => -32602, "internal_error" => -32603, "not_paired" => -33001, "denied" => -33002, "needs_approval" => -33003, "limit" => -33004, "not_found" => -33005, "mesh_off" => -33006, "hop_limit" => -33007, "pin_mismatch" => -33008, "link_closed" => -34999, "timeout" => -34998, _ => -32603 };
        Self { number, code: code.to_string(), message: message.into() }
    }
    pub fn from_wire(error: &Value) -> Self {
        let number = error.get("code").and_then(Value::as_i64).unwrap_or(-32603) as i32;
        let message = error.get("message").and_then(Value::as_str).unwrap_or("internal error");
        let code = error.get("data").and_then(|data| data.get("code")).and_then(Value::as_str).map(str::to_string).unwrap_or_else(|| match number { -32700 => "parse_error", -32600 => "invalid_request", -32601 => "method_not_found", -32602 => "invalid_params", -33001 => "not_paired", -33002 => "denied", -33003 => "needs_approval", -33004 => "limit", -33005 => "not_found", -33006 => "mesh_off", -33007 => "hop_limit", -33008 => "pin_mismatch", -34999 => "link_closed", -34998 => "timeout", _ => "internal_error" }.to_string());
        Self { number, code, message: message.to_string() }
    }
    pub fn number(&self) -> i32 { self.number }
    pub fn code(&self) -> &str { &self.code }
    pub fn message(&self) -> &str { &self.message }
    pub fn as_value(&self) -> Value { json!({ "code": self.number, "message": self.message, "data": { "code": self.code } }) }
}
impl std::fmt::Display for MeshError {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { write!(out, "{}: {}", self.code, self.message) }
}
impl std::error::Error for MeshError {}
impl From<crate::handshake::ProtocolError> for MeshError {
    fn from(error: crate::handshake::ProtocolError) -> Self { Self::new(error.code(), error.to_string().split_once(": ").map(|(_, message)| message).unwrap_or("protocol error")) }
}

#[derive(Debug, Clone, PartialEq)]
pub enum ParseState { NeedMore, InvalidRequest(&'static str), InvalidParams(&'static str) }
#[derive(Clone)]
pub struct LineReader { buffered: Vec<u8>, searched: usize, discarded: usize, await_preamble: bool }
impl Default for LineReader { fn default() -> Self { Self::new(false) } }
impl LineReader {
    pub fn new(await_preamble: bool) -> Self { Self { buffered: vec![], searched: 0, discarded: 0, await_preamble } }
    pub fn saw_preamble(&self) -> bool { !self.await_preamble }
    /// Feed arbitrary chunks. Invalid protocol is fatal for the caller's whole link.
    pub fn push(&mut self, chunk: &[u8], mut lines: impl FnMut(String) -> Result<Option<Value>, ParseState>) -> Result<Option<Value>, ParseState> {
        self.buffered.extend_from_slice(chunk);
        loop {
            let Some(nl) = self.buffered[self.searched..].iter().position(|byte| *byte == b'\n').map(|index| index + self.searched) else {
                self.searched = self.buffered.len().saturating_sub(1); self.check_bounds()?; return Ok(None)
            };
            let mut line = self.buffered[..nl].to_vec();
            self.buffered.drain(..nl + 1);
            self.searched = 0;
            if line.last() == Some(&b'\r') { line.truncate(line.len() - 1); }
            if self.await_preamble {
                if line.as_slice() == &PREAMBLE[..PREAMBLE.len() - 1] { self.await_preamble = false; continue }
                self.discarded += line.len() + 1; self.check_bounds()?; continue
            }
            let text = String::from_utf8_lossy(&line).into_owned();
            let value: Value = serde_json::from_str(&text).map_err(|_| ParseState::InvalidRequest("malformed JSON"))?;
            validate_jsonrpc(&value)?;
            let response = lines(text)?.or(Some(value));
            return Ok(response)
        }
    }
    fn check_bounds(&self) -> Result<(), ParseState> {
        let pending_preamble = self.await_preamble && self.buffered.len() <= PREAMBLE.len() && PREAMBLE.starts_with(&self.buffered);
        if self.await_preamble && self.discarded + if pending_preamble {0}else{self.buffered.len()} > MAX_NOISE_BYTES { return Err(ParseState::InvalidRequest("more than 64 KiB of shell noise before the preamble")) }
        if !self.await_preamble && self.buffered.len() > MAX_LINE_BYTES { return Err(ParseState::InvalidRequest("a mesh line longer than 1 MiB")) }
        Ok(())
    }
    pub fn take_buffered(&mut self) -> Vec<u8> { std::mem::take(&mut self.buffered) }
}
fn validate_jsonrpc(value: &Value) -> Result<(), ParseState> {
    let Some(map) = value.as_object() else { return Err(ParseState::InvalidRequest("a line is not a JSON object")) };
    if map.get("jsonrpc").and_then(Value::as_str) != Some("2.0") { return Err(ParseState::InvalidRequest("no jsonrpc '2.0' marker")) }
    if map.get("method").and_then(Value::as_str).is_some() {
        if map.get("params").is_some_and(|value| !value.is_object() && !value.is_array()) { return Err(ParseState::InvalidParams("params is not an object or array")) }
        if map.get("id").is_some_and(|value| !value.is_number() && !value.is_string()) { return Err(ParseState::InvalidRequest("request id is not a number or string")) }
        return Ok(())
    }
    if let Some(id) = map.get("id") {
        if !id.is_number() && !id.is_string() { return Err(ParseState::InvalidRequest("response id is not a number or string")) }
        if map.contains_key("result") == map.contains_key("error") { return Err(ParseState::InvalidRequest("a response has neither or both result and error")) }
        if let Some(error) = map.get("error") {
            if !error.is_object() || error.get("code").is_none_or(|code| !code.is_number()) || error.get("message").is_none_or(|message| !message.is_string()) { return Err(ParseState::InvalidParams("error lacks numeric code and a string message")) }
        }
        return Ok(())
    }
    Err(ParseState::InvalidRequest("not a request, notification or response"))
}

/// One JSON-RPC stream end. Serving owns policy; this owns framing, bounded output,
/// request ids, timeouts and malformed-link shutdown. There is no local dispatch shortcut.
pub struct StreamPeer {
    writes: tokio::sync::mpsc::Sender<Wire>,
    pending: Pending,
    closed: tokio::sync::watch::Receiver<Option<String>>,
    stopped: tokio::sync::watch::Sender<Option<String>>,
    close: std::sync::Arc<std::sync::OnceLock<String>>,
    next_id: std::sync::atomic::AtomicU64,
    queued: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    tasks: std::sync::Mutex<Vec<tokio::task::AbortHandle>>,
}

pub type RequestHandler = std::sync::Arc<dyn Fn(String, Value) -> std::pin::Pin<Box<dyn Future<Output = Result<Value, MeshError>> + Send>> + Send + Sync>;
pub type NotificationHandler = std::sync::Arc<dyn Fn(String, Value) + Send + Sync>;
type Pending = std::sync::Arc<std::sync::Mutex<std::collections::HashMap<Value, tokio::sync::oneshot::Sender<Result<Value, MeshError>>>>>;
const MAX_PENDING_REQUESTS: usize = 64;

enum Wire { Line(Vec<u8>), Close }
struct RequestGuard { id: Value, pending: Pending, armed: bool }
impl Drop for RequestGuard {
    fn drop(&mut self) { if self.armed { self.pending.lock().unwrap_or_else(|error| error.into_inner()).remove(&self.id); } }
}

impl StreamPeer {
    pub fn new<T: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static>(stream: T, server: bool, on_request: Option<RequestHandler>, on_notification: Option<NotificationHandler>) -> Self {
        let (writes, write_rx) = tokio::sync::mpsc::channel::<Wire>(32);
        let pending = std::sync::Arc::new(std::sync::Mutex::new(std::collections::HashMap::new()));
        let (stopped, closed) = tokio::sync::watch::channel(None);
        let close = std::sync::Arc::new(std::sync::OnceLock::new());
        let queued = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let (reader, writer) = tokio::io::split(stream);
        if server { queued.fetch_add(PREAMBLE.len(), std::sync::atomic::Ordering::AcqRel); let _ = writes.try_send(Wire::Line(PREAMBLE.to_vec())); }
        let tasks = vec![
            tokio::spawn(write_lines(writer, write_rx, close.clone(), stopped.clone(), queued.clone())).abort_handle(),
            tokio::spawn(read_lines(reader, server, pending.clone(), on_request, on_notification, writes.clone(), close.clone(), stopped.clone(), queued.clone())).abort_handle(),
        ];
        Self { writes, pending, closed, stopped, close, next_id: std::sync::atomic::AtomicU64::new(0), queued, tasks: std::sync::Mutex::new(tasks) }
    }
    async fn write(&self, value: &Value) -> Result<(), MeshError> {
        let line = encode(value).map_err(|_| MeshError::new("limit", "outgoing line is over 1 MiB"))?;
        let bytes = line.len();
        reserve(&self.queued, bytes)?;
        if self.writes.send(Wire::Line(line)).await.is_err() {
            self.queued.fetch_sub(bytes, std::sync::atomic::Ordering::AcqRel);
            return Err(MeshError::new("link_closed", "the mesh link is closed"));
        }
        Ok(())
    }
    pub async fn request(&self, method: &str, params: Value) -> Result<Value, MeshError> {
        if self.close.get().is_some() { return Err(MeshError::new("link_closed", "the mesh link closed before an answer arrived")); }
        let id = json!(self.next_id.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1);
        let (answer, receiver) = tokio::sync::oneshot::channel();
        let mut guard = RequestGuard { id: id.clone(), pending: self.pending.clone(), armed: true };
        {
            let mut pending = self.pending.lock().unwrap_or_else(|error| error.into_inner());
            if pending.len() >= MAX_PENDING_REQUESTS { return Err(MeshError::new("limit", "64 mesh requests are already awaiting answers")); }
            pending.insert(id.clone(), answer);
        }
        self.write(&json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params })).await?;
        let outcome = tokio::time::timeout(std::time::Duration::from_secs(30), receiver).await;
        guard.armed = false;
        self.pending.lock().unwrap_or_else(|error| error.into_inner()).remove(&guard.id);
        match outcome {
            Ok(receiver) => receiver.unwrap_or_else(|_| Err(MeshError::new("link_closed", "the mesh link closed before an answer arrived"))),
            Err(_) => Err(MeshError::new("timeout", format!("no answer to \"{method}\" within 30000 ms"))),
        }
    }
    pub async fn notify(&self, method: &str, params: Value) -> Result<(), MeshError> { self.write(&json!({ "jsonrpc": "2.0", "method": method, "params": params })).await }
    pub fn is_closed(&self) -> bool { self.close.get().is_some() }
    pub async fn closed(&mut self) -> String {
        if let Some(reason) = self.close.get() { return reason.clone(); }
        while self.closed.changed().await.is_ok() { if let Some(reason) = self.close.get() { return reason.clone(); } }
        "closed".into()
    }
    pub fn close(&self, reason: &str) { close_link(&self.close, &self.stopped, &self.writes, reason); }
    /// A second owner may close the link; dropping it aborts only the duplicate tasks handle.
    pub fn control(&self) -> StreamControl {
        StreamControl { close: self.close.clone(), stopped: self.stopped.clone(), writes: self.writes.clone(), queued: self.queued.clone() }
    }
}
#[derive(Clone)]
pub struct StreamControl { close: std::sync::Arc<std::sync::OnceLock<String>>, stopped: tokio::sync::watch::Sender<Option<String>>, writes: tokio::sync::mpsc::Sender<Wire>, queued: std::sync::Arc<std::sync::atomic::AtomicUsize> }
impl StreamControl {
    pub fn close(&self, reason: &str) { close_link(&self.close, &self.stopped, &self.writes, reason); }
    /// A server push uses the same bounded writer as replies, without waiting on a service lock.
    /// A full queue refuses this event; it never grows another unbounded notification stage.
    pub fn notify(&self, method: &str, params: Value) -> Result<(), MeshError> {
        let line = encode(&json!({ "jsonrpc": "2.0", "method": method, "params": params })).map_err(|_| MeshError::new("limit", "outgoing line is over 1 MiB"))?;
        let bytes = line.len();
        reserve(&self.queued, bytes)?;
        match self.writes.try_send(Wire::Line(line)) {
            Ok(()) => Ok(()),
            Err(error) => {
                self.queued.fetch_sub(bytes, std::sync::atomic::Ordering::AcqRel);
                Err(MeshError::new(if matches!(error, tokio::sync::mpsc::error::TrySendError::Closed(_)) { "link_closed" } else { "limit" }, "the notification queue is full or the link is closed"))
            }
        }
    }
}
impl Drop for StreamPeer {
    fn drop(&mut self) { for task in self.tasks.lock().unwrap_or_else(|error| error.into_inner()).drain(..) { task.abort(); } }
}

fn reserve(queued: &std::sync::atomic::AtomicUsize, bytes: usize) -> Result<(), MeshError> {
    let mut old = queued.load(std::sync::atomic::Ordering::Acquire);
    loop {
        let next = old.checked_add(bytes).ok_or_else(|| MeshError::new("limit", "mesh output size overflow"))?;
        if next > MAX_QUEUED_BYTES { return Err(MeshError::new("limit", "more than 16 MiB waiting to be written")); }
        match queued.compare_exchange_weak(old, next, std::sync::atomic::Ordering::AcqRel, std::sync::atomic::Ordering::Acquire) { Ok(_) => return Ok(()), Err(actual) => old = actual }
    }
}
fn close_link(close: &std::sync::OnceLock<String>, stopped: &tokio::sync::watch::Sender<Option<String>>, writes: &tokio::sync::mpsc::Sender<Wire>, reason: &str) {
    if close.set(reason.to_string()).is_ok() {
        stopped.send_replace(Some(reason.to_string()));
        let _ = writes.try_send(Wire::Close);
    }
}
fn encode(value: &Value) -> Result<Vec<u8>, String> {
    let mut line = serde_json::to_vec(value).map_err(|error| error.to_string())?;
    line.push(b'\n');
    if line.len() > MAX_LINE_BYTES {
        if value.get("id").is_some() && (value.get("result").is_some() || value.get("error").is_some()) {
            line = serde_json::to_vec(&json!({"jsonrpc":"2.0","id":value.get("id"),"error":{"code":-33004,"message":"the answer is larger than 1048576 bytes","data":{"code":"limit"}}})).expect("fixed error shape");
            line.push(b'\n');
        } else { return Err("outgoing line is over 1 MiB".into()); }
    }
    Ok(line)
}

async fn write_lines<W: tokio::io::AsyncWrite + Unpin>(mut writer: W, mut incoming: tokio::sync::mpsc::Receiver<Wire>, close: std::sync::Arc<std::sync::OnceLock<String>>, stopped: tokio::sync::watch::Sender<Option<String>>, queued: std::sync::Arc<std::sync::atomic::AtomicUsize>) {
    use tokio::io::AsyncWriteExt as _;
    let mut state = stopped.subscribe();
    let mut closing = false;
    loop {
        if closing && incoming.is_empty() { break; }
        tokio::select! {
            result = incoming.recv() => match result {
                Some(Wire::Line(line)) => {
                    queued.fetch_sub(line.len(), std::sync::atomic::Ordering::AcqRel);
                    if let Err(error) = writer.write_all(&line).await { let _ = close.set(format!("output error: {error}")); break; }
                },
                Some(Wire::Close) | None => break,
            },
            _ = state.changed(), if !closing => { closing = true; }
        }
    }
    let _ = writer.shutdown().await;
    if close.get().is_none() { let _ = close.set("eof".into()); }
    stopped.send_replace(close.get().cloned());
}

fn protocol_reason(error: &ParseState) -> String { match error { ParseState::InvalidRequest(reason) | ParseState::InvalidParams(reason) => format!("protocol: {reason}"), ParseState::NeedMore => "protocol: incomplete line".into() } }

async fn incoming_message(
    value: Value,
    pending: &Pending,
    on_request: &Option<RequestHandler>, on_notification: &Option<NotificationHandler>,
    writes: &tokio::sync::mpsc::Sender<Wire>, queued: &std::sync::atomic::AtomicUsize,
) -> Result<(), String> {
    if let Some(method) = value.get("method").and_then(Value::as_str) {
        if let Some(id) = value.get("id").cloned() {
            let result = match on_request {
                Some(handler) => handler(method.to_string(), value.get("params").cloned().unwrap_or(Value::Null)).await,
                None => Err(MeshError::new("method_not_found", format!("no handler answers \"{method}\""))),
            };
            let response = match result { Ok(result) => json!({"jsonrpc":"2.0","id":id,"result":result}), Err(error) => json!({"jsonrpc":"2.0","id":id,"error":error.as_value()}) };
            let line = encode(&response)?;
            reserve(queued, line.len()).map_err(|error| error.to_string())?;
            return writes.send(Wire::Line(line)).await.map_err(|_| "output closed".into());
        }
        if let Some(handler) = on_notification { handler(method.to_string(), value.get("params").cloned().unwrap_or(Value::Null)); }
    } else if let Some(id) = value.get("id").cloned() {
        let answer = pending.lock().unwrap_or_else(|error| error.into_inner()).remove(&id);
        // Unknown ids are dropped, never turned into local requests.
        if let Some(answer) = answer { let _ = answer.send(if let Some(error) = value.get("error") { Err(MeshError::from_wire(error)) } else { Ok(value.get("result").cloned().unwrap_or(Value::Null)) }); }
    }
    Ok(())
}

async fn read_lines<R: tokio::io::AsyncRead + Unpin>(
    mut reader: R, server: bool, pending: Pending,
    on_request: Option<RequestHandler>, on_notification: Option<NotificationHandler>,
    writes: tokio::sync::mpsc::Sender<Wire>, close: std::sync::Arc<std::sync::OnceLock<String>>, stopped: tokio::sync::watch::Sender<Option<String>>, queued: std::sync::Arc<std::sync::atomic::AtomicUsize>,
) {
    use tokio::io::AsyncReadExt as _;
    let mut lines = LineReader::new(!server);

    let mut state = stopped.subscribe();
    let mut buffer = [0; 8192];
    let reason = loop {
        if let Some(reason) = close.get() { break reason.clone(); }
        let next = tokio::select! {
            result = reader.read(&mut buffer) => match result { Ok(0) => Err("eof".to_string()), Err(error) => Err(format!("input error: {error}")), Ok(read) => Ok(buffer[..read].to_vec()) },
            _ = state.changed() => Err(close.get().cloned().unwrap_or_else(|| "closed".into())),
        };
        let input = match next { Ok(input) => input, Err(reason) => break reason };
        let mut parsed = lines.push(&input, |text| Ok(Some(serde_json::from_str::<Value>(&text).map_err(|_| ParseState::InvalidRequest("malformed JSON"))?)));
        let mut failure = None;
        loop {
            match parsed {
                Ok(Some(message)) => if let Err(reason) = incoming_message(message, &pending, &on_request, &on_notification, &writes, &queued).await { failure = Some(reason); break; },
                Ok(None) => break,
                Err(error) => { failure = Some(protocol_reason(&error)); break; },
            }
            // One read may contain several complete wire messages; do not leave the rest parked.
            parsed = lines.push(&[], |text| Ok(Some(serde_json::from_str::<Value>(&text).map_err(|_| ParseState::InvalidRequest("malformed JSON"))?)));
        }
        if let Some(reason) = failure { break reason; }
    };
    close_link(&close, &stopped, &writes, &reason);
    for (_, answer) in pending.lock().unwrap_or_else(|error| error.into_inner()).drain() { let _ = answer.send(Err(MeshError::new("link_closed", "the mesh link closed before an answer arrived"))); }
}

#[cfg(test)] mod tests {
    use super::*;
    #[test] fn noise_and_split_preambles_are_bounded() {
        let mut r = LineReader::new(true);
        assert!(r.push(b"shell\r\nnot json\r\n", |_| Ok(None)).unwrap() == None);
        let seen = r.push(b"AWUI-MESH/1 READY\r\n{\"jsonrpc\":\"2.0\",\"method\":\"ping\",\"id\":4}\n", |_line| Ok(Option::<Value>::None)).unwrap();
        assert!(seen.is_some());
        let mut split = LineReader::new(true);
        let mut done = None; let mut received = 0;
        for byte in PREAMBLE { done = split.push(&[*byte], |_| { received += 1; Ok(None) }).unwrap(); }
        assert!(done.is_none()); assert!(split.saw_preamble());
        let frame = serde_json::to_string(&json!({"jsonrpc":"2.0","method":"ping","id":4})).unwrap() + "\n";
        let answer = split.push(frame.as_bytes(), |line| { received += 1; Ok(Some(serde_json::from_str(&line).expect("JSON"))) }).unwrap();
        assert_eq!(received, 1); assert!(answer.is_some());
    }
    #[test] fn malformed_frames_and_huge_noise_are_fatal() {
        let mut r = LineReader::new(false); assert!(r.push(b"not json\n", |_| Ok(None)).is_err());
        let mut r = LineReader::new(true);
        assert!(r.push(&vec![b'x'; MAX_NOISE_BYTES + 1], |_| Ok(None)).is_err());
    }
    #[test] fn error_shapes_and_limits_keep_the_original_codes() {
        assert_eq!(MeshError::new("not_paired", "pair first").as_value(), json!({"code":-33001,"message":"pair first","data":{"code":"not_paired"}}));
        assert_eq!(MeshError::from_wire(&json!({"code":-33007,"message":"no hops"})).code(), "hop_limit");
        assert_eq!(encode(&json!({"jsonrpc":"2.0","id":1,"result":"x".repeat(MAX_LINE_BYTES)})).unwrap().len() < MAX_LINE_BYTES, true);
        assert!(encode(&json!({"jsonrpc":"2.0","method":"peer.ping","params":"x".repeat(MAX_LINE_BYTES)})).is_err());
    }
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn coalesced_messages_settle_both_calls_and_close_rejects_pending() {
        use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
        let (client_stream, mut server_stream) = tokio::io::duplex(4096);
        let client = StreamPeer::new(client_stream, false, None, None);
        let server = tokio::spawn(async move {
            server_stream.write_all(PREAMBLE).await.unwrap();
            let mut input = vec![0; 4096];
            let first = br#"{"jsonrpc":"2.0","id":1,"result":{"answer":1}}"#;
            let second = br#"{"jsonrpc":"2.0","id":2,"result":{"answer":2}}"#;
            let read = server_stream.read(&mut input).await.unwrap();
            assert!(input[..read].windows(b"peer.info".len()).any(|window| window == b"peer.info"));
            server_stream.write_all(first).await.unwrap();
            server_stream.write_all(b"\n").await.unwrap();
            server_stream.write_all(second).await.unwrap();
            server_stream.write_all(b"\n").await.unwrap();
            let _ = server_stream.read(&mut input).await;
        });
        let (first, second) = tokio::join!(client.request("peer.info", json!({})), client.request("fs.read", json!({})));
        assert_eq!(first.unwrap()["answer"], 1);
        assert_eq!(second.unwrap()["answer"], 2);
        server.abort();
        let (stream, _other) = tokio::io::duplex(16);
        let waiting = StreamPeer::new(stream, false, None, None);
        let control = waiting.control();
        let call = tokio::spawn(async move { waiting.request("no.answer", json!({})).await.unwrap_err() });
        control.close("closed");
        assert_eq!(call.await.unwrap().code(), "link_closed");
    }
}
