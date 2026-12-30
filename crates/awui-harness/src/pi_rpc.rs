//! One Pi-family JSON-lines RPC child. Pi and omp deliberately share this transport, but not
//! their command vocabulary: the adapter chooses the settle frame, request names and model shape.
//! Calls are serialized because the chat trait is synchronous, as are its config and usage reads;
//! the reader thread owns event normalization, while response records go to the waiting caller.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::process::{ChildStdin, ChildStdout, Stdio};
use awui_core::process::OwnedChild;
use std::sync::{Arc, Condvar, Mutex};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use base64::Engine as _;
use serde_json::Value;

use crate::stderr_tail::StderrTail;

/// A method call may not hold the chat forever when its child never answers.
const CALL_TIMEOUT: Duration = Duration::from_secs(120);
const READY_TIMEOUT: Duration = Duration::from_secs(30);
/// omp's protocol v2 bound for one complete JSON record.
const MAX_OMP_FRAME_BYTES: usize = 64 * 1024 * 1024;
const MAX_PI_FRAME_BYTES: usize = 64 * 1024 * 1024;
/// The standard library's base64 alphabet and padding match omp's rpc_chunk data.
const BASE64: base64::engine::general_purpose::GeneralPurpose = base64::engine::general_purpose::STANDARD;

#[derive(Default)]
pub(crate) struct Answers {
    done: HashMap<String, Result<Value, String>>,
    /// awui ended the child on purpose.
    pub(crate) closed: bool,
    /// The child's output ended, whoever ended it: no answer can come any more.
    ended: bool,
}

/// A child plus the answer table filled by its reader thread.
pub struct PiRpc {
    stdin: Mutex<Option<ChildStdin>>,
    pub(crate) child: Mutex<Option<Arc<OwnedChild>>>,
    pub(crate) answers: Arc<(Mutex<Answers>, Condvar)>,
    next_id: AtomicU64,
    /// What the child says beside its protocol: why it died, and never the server's own log.
    stderr: Mutex<StderrTail>,
}

impl PiRpc {
    pub fn spawn(program: &str, args: &[String], cwd: &std::path::Path, env: &[(String, String)]) -> std::io::Result<(Arc<Self>, ChildStdout)> {
        let mut command = awui_core::process::command(program, env);
        command.args(args).current_dir(cwd).env_clear().envs(env.iter().cloned());
        command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let child = Arc::new(OwnedChild::spawn(command)?);
        let stdout = child.take_stdout().ok_or_else(|| std::io::Error::other("pi child has no stdout"))?;
        let stdin = child.take_stdin();
        let stderr = child.take_stderr().map(StderrTail::follow).unwrap_or_default();
        Ok((Arc::new(Self {
            stdin: Mutex::new(stdin),
            child: Mutex::new(Some(child)),
            answers: Arc::new((Mutex::new(Answers::default()), Condvar::new())),
            next_id: AtomicU64::new(1),
            stderr: Mutex::new(stderr),
        }), stdout))
    }

    /// Put a new child behind the same handle, for a harness that refused its first start: the chat
    /// already holds this handle. A chat closed meanwhile keeps no child.
    pub(crate) fn respawn(&self, program: &str, args: &[String], cwd: &std::path::Path, env: &[(String, String)]) -> Result<ChildStdout, String> {
        let mut command = awui_core::process::command(program, env);
        command.args(args).current_dir(cwd).env_clear().envs(env.iter().cloned());
        command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let child = Arc::new(OwnedChild::spawn(command).map_err(|error| error.to_string())?);
        let stdout = child.take_stdout().ok_or_else(|| "the child has no stdout".to_string())?;
        let stdin = child.take_stdin();
        let stderr = child.take_stderr().map(StderrTail::follow).unwrap_or_default();
        let mut current = self.child.lock().map_err(|_| "the child is poisoned".to_string())?;
        // `kill` marks the chat closed before it takes this lock, so one of the two always ends the new child.
        if self.is_closed() { child.terminate(); return Err("pi is not running".to_string()) }
        if let Some(old) = current.replace(child) { old.terminate(); }
        if let Ok(mut held) = self.stdin.lock() { *held = stdin; }
        if let Ok(mut held) = self.stderr.lock() { *held = stderr; }
        if let Ok(mut answers) = self.answers.0.lock() { answers.done.clear(); answers.ended = false; }
        Ok(stdout)
    }

    /// Whether the child's output has ended, waiting a moment for a child that is on its way out.
    pub(crate) fn has_ended(&self, patience: Duration) -> bool {
        let (lock, wake) = &*self.answers;
        let Ok(answers) = lock.lock() else { return true };
        wake.wait_timeout_while(answers, patience, |answers| !answers.ended).map(|(answers, _)| answers.ended).unwrap_or(true)
    }

    pub fn detached() -> Arc<Self> {
        Arc::new(Self {
            stdin: Mutex::new(None), child: Mutex::new(None),
            answers: Arc::new((Mutex::new(Answers::default()), Condvar::new())), next_id: AtomicU64::new(1), stderr: Default::default(),
        })
    }

    pub fn write(&self, frame: &Value) -> Result<(), String> {
        let mut guard = self.stdin.lock().map_err(|_| "the child's stdin is poisoned".to_string())?;
        let Some(stdin) = guard.as_mut() else { return Err("the child has no stdin".to_string()) };
        writeln!(stdin, "{frame}").and_then(|()| stdin.flush()).map_err(|error| crate::types::write_problem("pi", &error))
    }

    /// Send a command without waiting, for a dialog's answer.
    pub fn send(&self, kind: &str, fields: Value) {
        let mut record = fields.as_object().cloned().unwrap_or_default();
        record.insert("type".to_string(), Value::String(kind.to_string()));
        let _ = self.write(&Value::Object(record));
    }

    pub fn call(&self, kind: &str, fields: Value) -> Result<Value, String> {
        self.call_timeout(kind, fields, CALL_TIMEOUT)
    }

    pub fn call_timeout(&self, kind: &str, fields: Value, timeout: Duration) -> Result<Value, String> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed).to_string();
        let mut record = fields.as_object().cloned().unwrap_or_default();
        record.insert("id".to_string(), Value::String(id.clone()));
        record.insert("type".to_string(), Value::String(kind.to_string()));
        self.write(&Value::Object(record)).map_err(|error| format!("pi command {kind} could not be sent: {error}"))?;
        if self.is_closed() { return Err("pi is not running".to_string()) }
        let deadline = Instant::now() + timeout;
        let (lock, wake) = &*self.answers;
        let mut answers = lock.lock().map_err(|_| "pi answer state is poisoned".to_string())?;
        loop {
            if answers.closed { return Err("pi is not running".to_string()) }
            if let Some(answer) = answers.done.remove(&id) { return answer; }
            if answers.ended { return Err("pi is not running".to_string()) }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() { return Err(format!("pi did not answer {kind} in {}s", timeout.as_secs())) }
            let (next, _) = wake.wait_timeout(answers, left).map_err(|_| "pi answer state is poisoned".to_string())?;
            answers = next;
        }
    }

    pub fn is_closed(&self) -> bool { self.answers.0.lock().map(|answers| answers.closed).unwrap_or(true) }
    /// How the child ended and what it said last, for a chat's fatal line.
    pub fn exit_description(&self) -> String {
        let reason = self.stderr.lock().ok().map(|tail| tail.clone()).and_then(|tail| tail.reason(crate::stderr_tail::GRACE));
        let ended = self.exit_status();
        match reason { Some(reason) => format!("{ended}: {reason}"), None => ended }
    }
    /// The shell-like status once the child is reaped, or "its output closed" when the pipe ended while the
    /// process still runs. An ending process closes its pipes before it can be reaped, so it gets a moment.
    fn exit_status(&self) -> String {
        let reaped = || self.child.lock().ok().and_then(|child| child.as_ref().and_then(|child| child.try_wait().ok().flatten()));
        let deadline = std::time::Instant::now() + crate::stderr_tail::GRACE;
        let mut status = reaped();
        while status.is_none() && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(5));
            status = reaped();
        }
        if let Some(status) = status {
            if let Some(code) = status.code() { return format!("exit status {code}") }
            #[cfg(unix)] {
                use std::os::unix::process::ExitStatusExt;
                if let Some(signal) = status.signal() { return format!("signal {signal}") }
            }
            return "exited".to_string();
        }
        "its output closed".to_string()
    }
    pub fn kill(&self) {
        // Mark the chat closed before the child's pipe can close: the reader thread checks
        // this flag when its read ends, and a kill that closed the pipe first made a
        // deliberate stop race the exit, reported as "stopped unexpectedly".
        let (lock,wake) = &*self.answers;
        if let Ok(mut answers) = lock.lock() { answers.closed = true; }
        wake.notify_all();
        let child = self.child.lock().ok().and_then(|mut child| child.take());
        if let Some(child) = child { child.terminate(); }
    }
}

impl Drop for PiRpc {
    fn drop(&mut self) { self.kill(); }
}

/// Read records to command answers or the shared record normalizer. `take` returns events only,
/// including the state snapshot observed for a get_state response. Command responses themselves are
/// never folded as stream events, avoiding a duplicate session/config/message per command.
pub(crate) fn read_records(
    stdout: impl Read,
    answers: Arc<(Mutex<Answers>, Condvar)>,
    omp: bool,
    mut take: impl FnMut(&Value) -> Vec<crate::types::HarnessEvent>,
    events: tokio::sync::mpsc::UnboundedSender<crate::types::HarnessEvent>,
) {
    // Every way out of the read wakes the callers: without it a child that died left them waiting out
    // their whole timeout (two minutes for an open).
    struct Ended(Arc<(Mutex<Answers>, Condvar)>);
    impl Drop for Ended {
        fn drop(&mut self) {
            if let Ok(mut answers) = self.0.0.lock() { answers.ended = true; }
            self.0.1.notify_all();
        }
    }
    let _ended = Ended(Arc::clone(&answers));
    let mut chunks = ChunkJoiner::default();
    let reader = BufReader::new(stdout);
    for line in reader.split(b'\n') {
        let Ok(line) = line else { return };
        if line.iter().all(|byte| byte.is_ascii_whitespace()) { continue }
        if line.len() > if omp { MAX_OMP_FRAME_BYTES } else { MAX_PI_FRAME_BYTES } { return }
        let Ok(frame) = serde_json::from_slice::<Value>(&line) else { continue };
                let Some(frame) = (if omp { chunks.push(&frame) } else { Some(frame) }) else { continue };
        let is_response = frame.get("type").and_then(Value::as_str) == Some("response");
        if is_response {
            if let Some(id) = frame.get("id").and_then(Value::as_str) {
                let answer = if frame.get("success").and_then(Value::as_bool) == Some(true) {
                    Ok(frame.get("data").cloned().unwrap_or(Value::Null))
                } else {
                    Err(frame.get("error").and_then(Value::as_str).unwrap_or("pi command failed").to_string())
                };
                let (lock, wake) = &*answers;
                if let Ok(mut answers) = lock.lock() { answers.done.insert(id.to_string(), answer); }
                wake.notify_all();
            }
        }
        let outgoing = if frame.get("type").and_then(Value::as_str) == Some("ready") {
            vec![]
        } else {
            take(&frame)
        };
        for event in outgoing {
            if events.send(event).is_err() { return }
        }
    }
}

/// Protocol v2 joins large omp records without ever parsing the unbounded fragments as events.
#[derive(Default)]
struct ChunkJoiner { pending: Option<Chunks> }
struct Chunks { id: String, count: usize, length: usize, next: usize, bytes: Vec<u8> }
impl ChunkJoiner {
    fn push(&mut self, frame: &Value) -> Option<Value> {
        if frame.get("type").and_then(Value::as_str) != Some("rpc_chunk") {
            self.pending = None;
            return Some(frame.clone());
        }
        let index = frame.get("index").and_then(Value::as_u64).map(|n| n as usize);
        let count = frame.get("count").and_then(Value::as_u64).map(|n| n as usize);
        let length = frame.get("byteLength").and_then(Value::as_u64).map(|n| n as usize);
        let id = frame.get("chunkId").and_then(Value::as_str);
        let data = frame.get("data").and_then(Value::as_str);
        let (Some(index), Some(count), Some(length), Some(id), Some(data)) = (index, count, length, id, data) else { self.pending = None; return None };
        if length > MAX_OMP_FRAME_BYTES || count == 0 { self.pending = None; return None }
        if index == 0 { self.pending = Some(Chunks { id: id.to_string(), count, length, next: 0, bytes: Vec::new() }); }
        let Some(pending) = self.pending.as_mut() else { return None };
        if pending.id != id || pending.next != index { self.pending = None; return None }
        let Ok(bytes) = BASE64.decode(data) else { self.pending = None; return None };
        pending.bytes.extend(bytes);
        pending.next += 1;
        if pending.next < pending.count && pending.bytes.len() <= pending.length { return None }
        let complete = pending.next == pending.count && pending.bytes.len() == pending.length;
        let bytes = std::mem::take(&mut pending.bytes);
        self.pending = None;
        if !complete { return None }
        serde_json::from_slice::<Value>(&bytes).ok()
    }
}

/// Ask the child to negotiate its large-record protocol without blocking a resumed chat's first view.
pub fn negotiate_omp(rpc: &Arc<PiRpc>, frame: &Value) {
    if frame.get("type").and_then(Value::as_str) != Some("ready") { return }
    let supports = frame.get("supportedProtocolVersions").and_then(Value::as_array).is_some_and(|versions| versions.contains(&Value::from(2)));
    if supports { let _ = rpc.call_timeout("negotiate_protocol", serde_json::json!({"protocolVersion": 2}), READY_TIMEOUT); }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_chunked_omp_record_is_joined_and_a_broken_sequence_is_dropped() {
        let text = serde_json::to_vec(&json!({"type":"response","id":"1","success":true,"data":{"text":"above one MiB"}})).unwrap();
        let encoded = BASE64.encode(&text);
        let half = (encoded.len() / 4 / 2) * 4;
        let mut joiner = ChunkJoiner::default();
        let first = json!({"type":"rpc_chunk","chunkId":"c","index":0,"count":2,"byteLength":text.len(),"data":&encoded[..half]});
        let second = json!({"type":"rpc_chunk","chunkId":"c","index":1,"count":2,"byteLength":text.len(),"data":&encoded[half..]});
        assert!(joiner.push(&first).is_none());
        assert_eq!(joiner.push(&second).unwrap()["data"]["text"], "above one MiB");
        let mut broken = ChunkJoiner::default();
        assert!(broken.push(&first).is_none());
        assert!(broken.push(&json!({"type":"rpc_chunk","chunkId":"other","index":1,"count":2,"byteLength":text.len(),"data":""})).is_none());
    }
}
