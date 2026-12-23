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
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::Value;
use tokio::sync::mpsc::UnboundedSender;
use tokio::sync::Notify;

use crate::stderr_tail::StderrTail;

/// One frame's longest allowed line: nothing either protocol sends comes near it, and an agent
/// that writes more is failing rather than reporting.
pub const MAX_FRAME_CHARS: usize = 4 * 1024 * 1024;
const CALL_TIMEOUT: Duration = Duration::from_secs(120);

/// Run the narrow synchronous trait boundary off the caller's Tokio worker. A scoped thread
/// owns the reactor used for this wait; no channel, lock, or process handle moves between runtimes.
pub fn block_on<F: std::future::Future + Send>(future: F) -> F::Output where F::Output: Send {
    // The caller blocks an ordinary OS thread for a finite synchronous adapter call. Its runtime
    // does not process the child reader, which has its own thread; no existing worker is re-entered.
    std::thread::scope(|scope| scope.spawn(move || {
        tokio::runtime::Builder::new_current_thread().enable_all().build()
            .map_err(|error| error.to_string()).expect("the RPC wait runtime builds").block_on(future)
    }).join()).unwrap_or_else(|_| panic!("the RPC wait thread panicked"))
}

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
    closed: std::sync::atomic::AtomicBool,
    ready: Notify,
    /// An adapter that needs one synchronous ordered fold, not an executor's interleaving.
    fold: Mutex<Option<Box<dyn FnMut(In) + Send>>>,
    answer: Mutex<Option<Box<dyn FnMut(Result<Value, String>) + Send>>>,
}

/// One child: requests out, notifications and requests in.
pub struct Client {
    stdin: Mutex<Option<ChildStdin>>,
    /// What the child says beside its protocol, for why it died.
    stderr: StderrTail,
    child: Mutex<Option<Child>>,
    pending: Arc<Pending>,
    next_id: AtomicU64,
}

impl Client {
    /// Register a response observer before any calls it is meant to order.
    pub fn fold_answers(&self, fold: impl FnMut(Result<Value, String>) + Send + 'static) { *self.pending.answer.lock().unwrap() = Some(Box::new(fold)); }
    /// Register one frame sink before writing the first request of the session it owns.
    pub fn fold_frames(&self, fold: impl FnMut(In) + Send + 'static) { *self.pending.fold.lock().unwrap() = Some(Box::new(fold)); }
    pub fn spawn(
        program: &str,
        args: &[String],
        cwd: &std::path::Path,
    ) -> std::io::Result<(Arc<Client>, tokio::sync::mpsc::UnboundedReceiver<In>)> {
        Client::spawn_watched(program, args, cwd, &[], |_| {})
    }

    /// The same, with variables this chat's child needs.
    pub fn spawn_with_env(
        program: &str,
        args: &[String],
        cwd: &std::path::Path,
        env: &[(String, String)],
    ) -> std::io::Result<(Arc<Client>, tokio::sync::mpsc::UnboundedReceiver<In>)> {
        Self::spawn_watched(program, args, cwd, env, |_| {})
    }
    /// A specialized adapter may watch its own child's stderr to catch a failed boot before RPC timeout.
    pub fn spawn_watched(
        program: &str,
        args: &[String],
        cwd: &std::path::Path,
        env: &[(String, String)],
        on_stderr: impl FnMut(&str) + Send + 'static,
    ) -> std::io::Result<(Arc<Client>, tokio::sync::mpsc::UnboundedReceiver<In>)> {
        let mut command = Command::new(program);
        for (key, value) in env {
            command.env(key, value);
        }
        command
            .args(args)
            .current_dir(cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = awui_core::process::spawn_kept(command)?;
        let stdout = child.stdout.take();
        let stdin = child.stdin.take();
        let id_seed = rand::random::<u32>();
        let stderr = child.stderr.take().map(|stderr| StderrTail::watch(stderr, on_stderr)).unwrap_or_default();
        let (frames, incoming) = tokio::sync::mpsc::unbounded_channel();
        let pending = Arc::new(Pending::default());
        let client = Arc::new(Client {
            stdin: Mutex::new(stdin),
            stderr,
            child: Mutex::new(Some(child)),
            pending: Arc::clone(&pending),
            // Client strings remain separate from server-issued numeric approval ids. Numeric
            // responses normalize by decimal text; string responses never add JSON quotes.
            next_id: AtomicU64::new(u64::from(id_seed) << 20),
        });
        let writer = Arc::clone(&client);
        if let Some(stdout) = stdout {
            std::thread::spawn(move || {
                read_frames(stdout, pending, frames, Arc::clone(&writer));
                writer.reap_after_exit();
            });
        }
        Ok((client, incoming))
    }

    /// One request, answered or refused.
    pub async fn call(&self, method: &str, params: Value) -> Result<Value, String> {
        self.call_with_timeout(method, params, CALL_TIMEOUT).await
    }

    /// A bounded handshake or discovery call, distinct from a model turn that may run for hours.
    pub async fn call_with_timeout(&self, method: &str, params: Value, timeout: Duration) -> Result<Value, String> {
        let key = self.next_id.fetch_add(1, Ordering::Relaxed).to_string();
        let id = serde_json::Value::String(key.clone());
        let frame = serde_json::json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
        self.write(&frame)?;
        let deadline = tokio::time::Instant::now() + timeout;
        loop {
            // Registered before the check: an answer that lands between the check and the wait
            // wakes only a waiter already registered (notify_waiters keeps no permit), and a missed
            // one held the call for its whole timeout with the answer already stored.
            let notified = self.pending.ready.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            let answer = self.pending.answered.lock().ok().and_then(|mut map| map.remove(&key));
            if let Some(answer) = answer {
                return answer;
            }
            if self.pending.closed.load(Ordering::SeqCst) { return Err(format!("the agent stopped before it answered {method}")) }
            let left = deadline.saturating_duration_since(tokio::time::Instant::now());
            if left.is_zero() {
                return Err(format!("{method} was not answered in {}s", timeout.as_secs()));
            }
            let _ = tokio::time::timeout(left, notified).await;
        }
    }

    /// A client with no child: a spawn that failed still hands the chat a handle it can hold.
    pub fn detached() -> Arc<Client> {
        Arc::new(Client {
            stdin: Mutex::new(None),
            child: Mutex::new(None),
            stderr: StderrTail::default(),
            pending: Arc::new(Pending::default()),
            next_id: AtomicU64::new(1),
        })
    }


    /// Signal the owner that the child's transport is closed. One notify, not a normal settle.
    pub fn on_exit(&self, callback: Arc<dyn Fn() + Send + Sync>) {
        let pending = Arc::clone(&self.pending);
        std::thread::spawn(move || loop {
            if pending.closed.load(Ordering::SeqCst) { callback(); return }
            // EOF wakes this callback through the pending state's same notification edge.
            std::thread::sleep(Duration::from_millis(50));
        });
    }

    /// Whether the child's output has ended, so no answer can come any more.
    pub fn is_closed(&self) -> bool { self.pending.closed.load(Ordering::SeqCst) }

    /// `message`, with the child's last words when it is gone: "stopped before it answered" alone says
    /// nothing about why.
    pub fn explained(&self, message: &str) -> String {
        match self.is_closed().then(|| self.stderr.reason(crate::stderr_tail::GRACE)).flatten() {
            Some(reason) => format!("{message} ({reason})"),
            None => message.to_string(),
        }
    }

    /// A response to one of the agent's own requests.
    pub fn respond(&self, id: &Value, result: Value) {
        // Keep a server-issued id's type: Codex/Hermes numeric request ids are numbers too.
        // Converting one to a string leaves a numeric-keyed pending map unanswered forever.
        let _ = self.write(&serde_json::json!({ "jsonrpc": "2.0", "id": id, "result": result }));
    }

    /// Tell the agent something it does not answer.
    pub fn notify(&self, method: &str) { let _ = self.write(&serde_json::json!({ "jsonrpc": "2.0", "method": method })); }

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
        writeln!(stdin, "{frame}").and_then(|()| stdin.flush()).map_err(|error| crate::types::write_problem("the agent", &error))
    }

    /// Kill the child and reap it. A disposed chat can keep this client alive (its readers hold the `Arc`),
    /// so waiting only in `Drop` left every killed child a zombie under the server for as long as that lasted.
    /// The wait runs on its own thread: after SIGKILL it returns at once, but a caller here is often an async worker.
    pub fn kill(&self) {
        let taken = self.child.lock().ok().and_then(|mut guard| guard.take());
        if let Some(mut child) = taken {
            let _ = child.kill();
            std::thread::spawn(move || {
                let _ = child.wait();
            });
        }
    }
}

impl Client {
    /// A child that ended by itself is reaped here, or it stays a zombie for as long as its chat is open.
    /// It keeps its handle until it is gone, so a child that only closed its output can still be killed.
    fn reap_after_exit(&self) {
        for _ in 0..100 {
            match self.child.lock() {
                Ok(mut held) => match held.as_mut().map(Child::try_wait) {
                    Some(Ok(None)) => {}
                    _ => { *held = None; return }
                },
                Err(_) => return,
            }
            std::thread::sleep(Duration::from_millis(50));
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

struct TransportClosed(Arc<Pending>);
impl Drop for TransportClosed {
    fn drop(&mut self) {
        self.0.closed.store(true, Ordering::SeqCst);
        self.0.ready.notify_waiters();
    }
}

fn read_frames(stdout: impl std::io::Read, pending: Arc<Pending>, frames: UnboundedSender<In>, _client: Arc<Client>) {
    let _closed = TransportClosed(pending.clone());
    let mut reader = BufReader::new(stdout);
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
        if let Some(method) = frame.get("method").and_then(Value::as_str)
            && pending.fold.lock().ok().is_some_and(|slot|slot.is_some()) {
            let incoming = match frame.get("id") {
                Some(id) => In::Request { id:id.clone(), method:method.to_string(), params:frame.get("params").cloned().unwrap_or(Value::Null) },
                None => In::Notify { method:method.to_string(), params:frame.get("params").cloned().unwrap_or(Value::Null) },
            };
            if let Ok(mut slot) = pending.fold.lock() { if let Some(fold) = slot.as_mut() { fold(incoming); } }
            continue;
        }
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
        let Some(key) = frame.get("id").map(|id| match id {
            Value::String(text) => text.clone(),
            other => other.to_string(),
        }) else { continue; };
        let answer = match frame.get("error") {
            Some(error) => Err(error.get("message").and_then(Value::as_str).unwrap_or("the agent refused").to_string()),
            None => Ok(frame.get("result").cloned().unwrap_or(Value::Null)),
        };
        let observer = pending.fold.lock().ok().is_some_and(|slot|slot.is_some()) && pending.answer.lock().ok().is_some_and(|slot|slot.is_some());
        if observer {
            if let Ok(mut fold) = pending.answer.lock() {
                if let Some(fold) = fold.as_mut() { fold(answer.clone()); }
            }
        }
        if let Ok(mut map) = pending.answered.lock() {
            map.insert(key, answer.clone());
        }
        pending.ready.notify_waiters();
    }
}

/// One line, refusing to grow past the frame bound.
/// One line, decoded as UTF-8 once it is whole. Pushing each byte as a `char` read the child's
/// UTF-8 as Latin-1, so every non-ASCII character an agent wrote ("é", "—", an emoji) arrived
/// garbled. A line past the cap comes back longer than `MAX_FRAME_CHARS`, which the caller
/// refuses, rather than cut at the cap with its remainder read as further frames.
pub(crate) fn read_bounded_line(reader: &mut impl BufRead, out: &mut String) -> std::io::Result<usize> {
    use std::io::Read;
    let mut bytes = Vec::new();
    let read = reader.by_ref().take(MAX_FRAME_CHARS as u64 + 1).read_until(b'\n', &mut bytes)?;
    if bytes.last() == Some(&b'\n') { bytes.pop(); }
    out.push_str(&String::from_utf8_lossy(&bytes));
    Ok(read)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_is_read_as_utf8_and_an_overlong_one_is_refused_whole() {
        let mut reader = std::io::BufReader::new("{\"text\":\"café — ✓ 🦀\"}\nnext\n".as_bytes());
        let mut line = String::new();
        read_bounded_line(&mut reader, &mut line).unwrap();
        assert_eq!(line, "{\"text\":\"café — ✓ 🦀\"}");
        line.clear();
        read_bounded_line(&mut reader, &mut line).unwrap();
        assert_eq!(line, "next");
        let long = format!("{}\n", "x".repeat(MAX_FRAME_CHARS + 10));
        let mut reader = std::io::BufReader::new(long.as_bytes());
        line.clear();
        read_bounded_line(&mut reader, &mut line).unwrap();
        assert!(line.len() > MAX_FRAME_CHARS, "an overlong frame is seen as one, so the reader refuses it");
    }

    /// A disposed chat keeps its client alive, so `kill` itself must reap: the child may not linger as a zombie.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn kill_reaps_the_child_while_the_client_is_still_held() {
        let scratch = crate::testing::Scratch::new("jsonrpc-reap");
        let pid_file = scratch.path.join("pid");
        let script = format!("echo $$ > '{}'; exec cat", pid_file.display());
        let (client, _incoming) = Client::spawn("sh", &["-c".to_string(), script], &scratch.path).unwrap();
        let mut pid = String::new();
        for _ in 0..200 {
            pid = std::fs::read_to_string(&pid_file).unwrap_or_default().trim().to_string();
            if !pid.is_empty() { break; }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        assert!(!pid.is_empty(), "the child wrote its pid");
        let proc_entry = std::path::PathBuf::from(format!("/proc/{pid}"));
        client.kill();
        // The client is still held here, as a disposed chat holds it; a killed but unreaped child keeps /proc/<pid> (state Z).
        let mut gone = false;
        for _ in 0..200 {
            if !proc_entry.exists() { gone = true; break; }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        assert!(gone, "the killed child was reaped, not left a zombie (pid {pid})");
        drop(client);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn an_unexpected_child_exit_closes_pending_calls_and_reports_the_owner() {
        let scratch = crate::testing::Scratch::new("jsonrpc-exit");
        let script = scratch.path.join("exit.mjs");
        std::fs::write(&script, "process.stdout.write(JSON.stringify({id:'srq-1',params:{},method:'approval'})+'\\n');process.exit(0);").unwrap();
        let (client, mut incoming) = Client::spawn_with_env("node", &[script.to_string_lossy().to_string()], &scratch.path, &[]).unwrap();
        let (sent, received) = std::sync::mpsc::channel();
        client.on_exit(Arc::new(move || { sent.send(()).unwrap() }));
        while let Some(frame) = incoming.recv().await {
            if let In::Request { method, .. } = frame {
                assert_eq!(method, "approval");
                break;
            }
        }
        assert!(tokio::time::timeout(std::time::Duration::from_secs(3), client.call("never/answer",serde_json::json!({}))).await.unwrap().is_err());
        tokio::time::timeout(Duration::from_secs(3), async { std::thread::spawn(move||received.recv()).join().unwrap() }).await.expect("the close is reported").expect("the closure waiter joined");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn interactive_answers_and_client_answers_use_distinct_ids() {
        let scratch = crate::testing::Scratch::new("jsonrpc-ids");
        let state = scratch.path.join("state.json");
        let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/fake-codex.mjs");
        let (client, mut incoming) = Client::spawn_with_env("node", &[fixture.to_string_lossy().to_string(), "app-server".to_string()], &scratch.path, &[
            ("CODEX_HOME".to_string(), scratch.path.join("codex").to_string_lossy().to_string()),
            ("FAKE_CODEX_HOME".to_string(), scratch.path.join("codex").to_string_lossy().to_string()),
            ("FAKE_CODEX_STATE".to_string(), state.to_string_lossy().to_string()),
        ]).unwrap();
        client.call("initialize", serde_json::json!({ "clientInfo": { "name": "test" } })).await.expect("the handshake");
        let started = client.call("thread/start", serde_json::json!({ "cwd": scratch.path })).await.expect("a thread");
        let id = started.get("thread").and_then(|thread| thread.get("id")).cloned().unwrap();
        let answering = Arc::clone(&client);
        let handle = tokio::spawn(async move {
            answering.call("turn/start", serde_json::json!({ "threadId": id, "input": [{ "type": "text", "text": "question please" }] })).await.expect("an answered turn/start");
        });
        let approval = tokio::time::timeout(std::time::Duration::from_secs(2), async {
            while let Some(frame) = incoming.recv().await {
                match frame {
                    In::Request { id, method, .. } => {
                        // Server-issued request ids are independent of the string client id namespace.
                        assert_ne!(id, serde_json::json!("c1"));
                        assert_eq!(method, "item/tool/requestUserInput");
                        client.respond(&id, serde_json::json!({ "answers": { "q1": { "answers": ["Blue"] } } }));
                    }
                    In::Notify { method, .. } if method == "turn/completed" => break,
                    _ => {}
                }
            }
        }).await;
        tokio::time::timeout(std::time::Duration::from_secs(2), handle).await.expect("the call was answered") .expect("the call task finished");
        approval.expect("the interactive approval completes too");
        client.kill();
    }
}
