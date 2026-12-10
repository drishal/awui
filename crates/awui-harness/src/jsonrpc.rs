//! One JSON-RPC child over stdio (`src/server/harness/child-process.ts` + `acp-client.ts`):
//! the framing, request ids, the pending map, and one reader thread.
//!
//! ACP (Grok, DeepSeek Harness, `config.yml` entries) and Codex's app server both speak this
//! shape — line-delimited JSON-RPC with notifications and server-initiated requests — so the
//! transport lives here and each adapter interprets the methods it knows. A method it does not
//! know is answered as unsupported, so an agent carries on instead of waiting.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::Value;
use tokio::sync::mpsc::UnboundedSender;
use tokio::sync::Notify;

/// One frame's longest allowed line: nothing either protocol sends comes near it, and an agent
/// that writes more is failing rather than reporting.
pub const MAX_FRAME_CHARS: usize = 4 * 1024 * 1024;
const CALL_TIMEOUT: Duration = Duration::from_secs(120);

/// What the child says that the adapter must interpret.
#[derive(Debug, Clone)]
pub enum In {
    /// A notification: a method and its params, with no id to answer.
    Notify { method: String, params: Value },
    /// A request from the agent: it waits for an answer on this id.
    Request { id: Value, method: String, params: Value },
}

#[derive(Default)]
struct Pending {
    answered: Mutex<HashMap<String, Result<Value, String>>>,
    ready: Notify,
    closed: AtomicBool,
}

/// One child: requests out, notifications and requests in.
pub struct Client {
    stdin: Mutex<Option<ChildStdin>>,
    stderr: Mutex<Option<std::process::ChildStderr>>,
    child: Mutex<Option<Child>>,
    pending: Arc<Pending>,
    next_id: AtomicU64,
}

impl Client {
    pub fn spawn(
        program: &str,
        args: &[String],
        cwd: &std::path::Path,
    ) -> std::io::Result<(Arc<Client>, tokio::sync::mpsc::UnboundedReceiver<In>)> {
        Client::spawn_with_stderr(program, args, cwd, &[], false)
    }

    /// The same, with variables this chat's child needs.
    pub fn spawn_with_env(
        program: &str,
        args: &[String],
        cwd: &std::path::Path,
        env: &[(String, String)],
    ) -> std::io::Result<(Arc<Client>, tokio::sync::mpsc::UnboundedReceiver<In>)> {
        Self::spawn_with_stderr(program, args, cwd, env, false)
    }
    /// A specialized adapter may read its own child's stderr to catch a failed boot before RPC timeout.
    pub fn spawn_with_stderr(
        program: &str,
        args: &[String],
        cwd: &std::path::Path,
        env: &[(String, String)],
        stderr: bool,
    ) -> std::io::Result<(Arc<Client>, tokio::sync::mpsc::UnboundedReceiver<In>)> {
        let mut command = Command::new(program);
        for (key, value) in env {
            command.env(key, value);
        }
        let mut child = command
            .args(args)
            .current_dir(cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(if stderr { Stdio::piped() } else { Stdio::null() })
            .spawn()?;
        let stdout = child.stdout.take();
        let stdin = child.stdin.take();
        let stderr = child.stderr.take();
        let (frames, incoming) = tokio::sync::mpsc::unbounded_channel();
        let pending = Arc::new(Pending::default());
        let client = Arc::new(Client {
            stdin: Mutex::new(stdin),
            stderr: Mutex::new(stderr),
            child: Mutex::new(Some(child)),
            pending: Arc::clone(&pending),
            next_id: AtomicU64::new(1),
        });
        let writer = Arc::clone(&client);
        if let Some(stdout) = stdout {
            std::thread::spawn(move || read_frames(stdout, pending, frames, writer));
        }
        Ok((client, incoming))
    }

    /// One request, answered or refused.
    pub async fn call(&self, method: &str, params: Value) -> Result<Value, String> {
        self.call_with_timeout(method, params, CALL_TIMEOUT).await
    }

    /// A bounded handshake or discovery call, distinct from a model turn that may run for hours.
    pub async fn call_with_timeout(&self, method: &str, params: Value, timeout: Duration) -> Result<Value, String> {
        let id = format!("c{}", self.next_id.fetch_add(1, Ordering::Relaxed));
        let frame = serde_json::json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
        self.write(&frame)?;
        let deadline = tokio::time::Instant::now() + timeout;
        loop {
            if let Some(answer) = self.pending.answered.lock().ok().and_then(|mut map| map.remove(&id)) {
                return answer;
            }
            if self.pending.closed.load(Ordering::SeqCst) {
                return Err(format!("the child stopped before answering {method}"));
            }
            let left = deadline.saturating_duration_since(tokio::time::Instant::now());
            if left.is_zero() {
                return Err(format!("{method} was not answered in {}s", timeout.as_secs()));
            }
            let _ = tokio::time::timeout(left, self.pending.ready.notified()).await;
        }
    }

    /// A client with no child: a spawn that failed still hands the chat a handle it can hold.
    pub fn detached() -> Arc<Client> {
        Arc::new(Client {
            stdin: Mutex::new(None),
            child: Mutex::new(None),
            stderr: Mutex::new(None),
            pending: Arc::new(Pending::default()),
            next_id: AtomicU64::new(1),
        })
    }

    /// The caller drains a requested stderr pipe; the ordinary transport discards it.
    pub fn take_stderr(&self) -> Option<std::process::ChildStderr> {
        self.stderr.lock().ok().and_then(|mut stderr| stderr.take())
    }

    /// A response to one of the agent's own requests.
    pub fn respond(&self, id: &Value, result: Value) {
        let _ = self.write(&serde_json::json!({ "jsonrpc": "2.0", "id": id, "result": result }));
    }

    /// Refuse a request this build does not implement, in the protocol's own words, so the agent
    /// carries on rather than waiting.
    pub fn refuse(&self, id: &Value, method: &str) {
        let _ = self.write(&serde_json::json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": { "code": -32601, "message": format!("{method} is not supported by awui") },
        }));
    }

    pub fn write(&self, frame: &Value) -> Result<(), String> {
        let mut guard = self.stdin.lock().map_err(|_| "the child's stdin is poisoned".to_string())?;
        let Some(stdin) = guard.as_mut() else {
            return Err("the child has no stdin".to_string());
        };
        writeln!(stdin, "{frame}").map_err(|error| error.to_string())?;
        stdin.flush().map_err(|error| error.to_string())
    }

    pub fn kill(&self) {
        if let Ok(mut guard) = self.child.lock() {
            if let Some(child) = guard.as_mut() {
                let _ = child.kill();
            }
        }
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        if let Ok(mut guard) = self.child.lock() {
            if let Some(child) = guard.as_mut() {
                let _ = child.kill();
                let _ = child.wait();
            }
        }
    }
}

fn read_frames(stdout: impl std::io::Read, pending: Arc<Pending>, frames: UnboundedSender<In>, _client: Arc<Client>) {
    let mut reader = BufReader::new(stdout);
    let _closed = ClosedOnDrop(pending.clone());
    let mut line = String::new();
    loop {
        line.clear();
        match read_bounded_line(&mut reader, &mut line) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        if line.len() > MAX_FRAME_CHARS {
            return;
        }
        let Ok(frame) = serde_json::from_str::<Value>(line.trim()) else { continue };
        // A frame with `method` is a request or a notification, never an answer: an agent's own
        // request carries its own id and must not settle the call in flight.
        if let Some(method) = frame.get("method").and_then(Value::as_str) {
            let params = frame.get("params").cloned().unwrap_or(Value::Null);
            match frame.get("id") {
                Some(id) => {
                    if frames.send(In::Request { id: id.clone(), method: method.to_string(), params }).is_err() {
                        break;
                    }
                }
                None => {
                    if frames.send(In::Notify { method: method.to_string(), params }).is_err() {
                        return;
                    }
                }
            }
            continue;
        }
        let Some(id) = frame.get("id").and_then(Value::as_str) else { continue };
        let answer = match frame.get("error") {
            Some(error) => Err(error.get("message").and_then(Value::as_str).unwrap_or("the agent refused").to_string()),
            None => Ok(frame.get("result").cloned().unwrap_or(Value::Null)),
        };
        if let Ok(mut map) = pending.answered.lock() {
            map.insert(id.to_string(), answer);
        }
        pending.ready.notify_waiters();
    }
}

/// Closing stdout must wake a pending RPC; otherwise an agent that fails to boot waits out the
/// request timeout even though it can never answer.
struct ClosedOnDrop(Arc<Pending>);
impl Drop for ClosedOnDrop {
    fn drop(&mut self) {
        self.0.closed.store(true, Ordering::SeqCst);
        self.0.ready.notify_waiters();
    }
}

/// One line, refusing to grow past the frame bound.
pub(crate) fn read_bounded_line(reader: &mut impl BufRead, out: &mut String) -> std::io::Result<usize> {
    let mut total = 0;
    let mut byte = [0u8; 1];
    loop {
        let read = reader.read(&mut byte)?;
        if read == 0 {
            return Ok(total);
        }
        total += read;
        if byte[0] == b'\n' {
            return Ok(total);
        }
        if total > MAX_FRAME_CHARS {
            return Ok(total);
        }
        out.push(byte[0] as char);
    }
}
