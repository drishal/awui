//! The OpenCode adapter (`opencode.ts`), as far as a chat needs it.
//!
//! OpenCode is the one harness that is a server rather than a child: `opencode serve` answers
//! HTTP, and a turn arrives on its SSE event stream. This port starts one server per chat (the
//! reference shares one across chats; that is a resource decision, not a protocol one, and one
//! server per chat keeps a crash inside a chat), creates a session for the chat's folder, sends
//! the prompt, and folds the events.
//!
//! **Ported:** the server's start and its basic-auth password, `POST /api/session`,
//! `POST /api/session/<id>/prompt`, and the event vocabulary a transcript draws —
//! `session.text.started`/`_delta`/`_ended` for the answer and
//! `session.execution.succeeded`/`_interrupted`/`_failed` as the settle.
//! **Not ported, named rather than guessed:** permissions and forms (`permission.asked` and
//! `form.asked` are not answered, so a turn that needs one stalls until its own timeout), tool
//! events as items, models and agents, commands, MCP registration, session listing and history,
//! reconcile, fork and share. Every capability is declared false.

use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use serde_json::Value;
use tokio::sync::mpsc::UnboundedSender;
use tokio::sync::Notify;

use crate::http;
use crate::types::{
    Adapter, Capabilities, DeltaField, HarnessEvent, LiveChat, NoticeLevel, SessionRow,
};

/// A free port for one chat's server: the kernel picks it, so two chats never collide.
fn free_port() -> std::io::Result<u16> {
    let listener = std::net::TcpListener::bind("127.0.0.1:0")?;
    let port = listener.local_addr()?.port();
    drop(listener);
    Ok(port)
}

/// One OpenCode chat: its server, its session, and the events it raised.
pub struct OpenCodeChat {
    child: Mutex<Option<Child>>,
    base: http::Base,
    password: String,
    session: Arc<Mutex<String>>,
    ready: Arc<Notify>,
    events: UnboundedSender<HarnessEvent>,
    streamed: Arc<Mutex<String>>,
    next_id: AtomicU64,
}

impl OpenCodeChat {
    fn request(&self, body: Option<String>) -> http::Request {
        let request = match body {
            Some(body) => http::Request::json(body),
            None => http::Request::default(),
        };
        // The server's basic-auth user is its own name, as OpenCode's is: only the password is
        // ours to choose.
        request.basic("opencode", &self.password)
    }
    fn next(&self) -> String {
        format!("oc{}", self.next_id.fetch_add(1, Ordering::Relaxed))
    }
}

impl LiveChat for OpenCodeChat {
    fn native_id(&self) -> String {
        self.session.lock().map(|id| id.clone()).unwrap_or_default()
    }
    fn prompt(&self, text: String, _source: Option<&'static str>) {
        let base = self.base.clone();
        let request = self.request(Some(serde_json::json!({ "text": text }).to_string()));
        let ready = Arc::clone(&self.ready);
        let session = Arc::clone(&self.session);
        let events = self.events.clone();
        let _ = self.next();
        tokio::spawn(async move {
            if session.lock().map(|id| id.is_empty()).unwrap_or(true) {
                ready.notified().await;
            }
            let session_id = session.lock().map(|id| id.clone()).unwrap_or_default();
            if session_id.is_empty() {
                return;
            }
            let path = format!("/api/session/{session_id}/prompt");
            let answer = tokio::task::spawn_blocking(move || http::call(&base, "POST", &path, &request)).await;
            // A refusal is the only thing to say here; the turn's own events follow otherwise.
            match answer {
                Ok(Err(error)) => {
                    let _ = events.send(HarnessEvent::Notice { level: NoticeLevel::Error, text: error });
                    let _ = events.send(HarnessEvent::Settled);
                }
                Err(error) => {
                    let _ = events.send(HarnessEvent::Notice { level: NoticeLevel::Error, text: error.to_string() });
                    let _ = events.send(HarnessEvent::Settled);
                }
                Ok(Ok(_)) => {}
            }
        });
    }
    fn stop(&self) {
        let base = self.base.clone();
        let request = self.request(Some("{}".to_string()));
        let session_id = self.native_id();
        tokio::task::spawn_blocking(move || {
            let _ = http::call(&base, "POST", &format!("/api/session/{session_id}/interrupt"), &request);
        });
    }
}

impl Drop for OpenCodeChat {
    fn drop(&mut self) {
        if let Ok(mut guard) = self.child.lock() {
            if let Some(child) = guard.as_mut() {
                let _ = child.kill();
                let _ = child.wait();
            }
        }
    }
}

/// The OpenCode harness: `opencode serve`, one child per chat.
pub struct OpenCodeAdapter {
    pub id: String,
    pub display_name: String,
    pub program: String,
}

impl OpenCodeAdapter {
    pub fn new() -> OpenCodeAdapter {
        let program = std::env::var("OPENCODE_BIN").ok().filter(|bin| !bin.is_empty()).unwrap_or_else(|| "opencode".to_string());
        OpenCodeAdapter { id: "opencode".to_string(), display_name: "OpenCode".to_string(), program }
    }
}

impl Adapter for OpenCodeAdapter {
    fn id(&self) -> &str {
        &self.id
    }
    fn display_name(&self) -> &str {
        &self.display_name
    }
    fn capabilities(&self) -> Capabilities {
        Capabilities {
            supports_steer: false,
            supports_follow_up: false,
            supports_thinking_level: false,
            supports_compact: false,
            supports_extensions: false,
            supports_interactive_requests: false,
            supports_rename: false,
            supports_model_selection: false,
            supports_fork: false,
            supports_branches: false,
            supports_read_only_open: false,
            read_only_harness: false,
            supports_account_selection: false,
            supports_handoff: false,
            supports_rewind: false,
            supports_html_render: false,
            supports_queue_edit: false,
            supports_permission_mode: false,
            supports_thinking_default: false,
            supports_agent_selection: false,
            supports_resume_command: false,
            supports_project_folders: false,
            web_only: false,
            jobs_survive_restart: false,
        }
    }
    fn recent_sessions(&self, _roots: &[std::path::PathBuf], _limit: usize) -> Vec<SessionRow> {
        Vec::new()
    }
    fn open(&self, _resume: Option<&str>, cwd: &std::path::Path) -> (Box<dyn LiveChat>, tokio::sync::mpsc::UnboundedReceiver<HarnessEvent>) {
        let (events, rx) = tokio::sync::mpsc::unbounded_channel();
        let cwd_owned = cwd.to_string_lossy().to_string();
        // A server this process did not start (a person's own `opencode serve`, or a test's stand-in
        // that prints the port it bound) is attached to rather than spawned.
        if let Ok(url) = std::env::var("OPENCODE_URL") {
            if let Ok(base) = http::parse_base(&url) {
                let password = std::env::var("OPENCODE_SERVER_PASSWORD").unwrap_or_default();
                let chat = OpenCodeChat {
                    child: Mutex::new(None),
                    base: base.clone(),
                    password: password.clone(),
                    session: Arc::new(Mutex::new(String::new())),
                    ready: Arc::new(Notify::new()),
                    events: events.clone(),
                    streamed: Arc::new(Mutex::new(String::new())),
                    next_id: AtomicU64::new(1),
                };
                start_session(&chat, &base, &password, cwd_owned, events);
                return (Box::new(chat), rx);
            }
        }
        let port = match free_port() {
            Ok(port) => port,
            Err(error) => {
                let _ = events.send(HarnessEvent::Notice {
                    level: NoticeLevel::Error,
                    text: format!("opencode found no port: {error}"),
                });
                return (
                    Box::new(OpenCodeChat {
                        child: Mutex::new(None),
                        base: http::Base { host: "127.0.0.1".to_string(), port: 0, prefix: String::new() },
                        password: String::new(),
                        session: Arc::new(Mutex::new(String::new())),
                        ready: Arc::new(Notify::new()),
                        events,
                        streamed: Arc::new(Mutex::new(String::new())),
                        next_id: AtomicU64::new(1),
                    }),
                    rx,
                );
            }
        };
        // A password per server: the API refuses to serve without one when it is not loopback-only,
        // and a fixed one would be a shared secret between chats.
        let password = format!("awui-{}-{}", std::process::id(), port);
        let child = Command::new(&self.program)
            .args(["serve", "--hostname", "127.0.0.1", "--port", &port.to_string()])
            .current_dir(cwd)
            .env("OPENCODE_SERVER_PASSWORD", &password)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        let child = match child {
            Ok(child) => child,
            Err(error) => {
                let _ = events.send(HarnessEvent::Notice {
                    level: NoticeLevel::Error,
                    text: format!("opencode could not start: {error}"),
                });
                return (
                    Box::new(OpenCodeChat {
                        child: Mutex::new(None),
                        base: http::Base { host: "127.0.0.1".to_string(), port, prefix: String::new() },
                        password,
                        session: Arc::new(Mutex::new(String::new())),
                        ready: Arc::new(Notify::new()),
                        events,
                        streamed: Arc::new(Mutex::new(String::new())),
                        next_id: AtomicU64::new(1),
                    }),
                    rx,
                );
            }
        };
        let chat = OpenCodeChat {
            child: Mutex::new(Some(child)),
            base: http::Base { host: "127.0.0.1".to_string(), port, prefix: String::new() },
            password: password.clone(),
            session: Arc::new(Mutex::new(String::new())),
            ready: Arc::new(Notify::new()),
            events: events.clone(),
            streamed: Arc::new(Mutex::new(String::new())),
            next_id: AtomicU64::new(1),
        };
        let base = chat.base.clone();
        let session = Arc::clone(&chat.session);
        let ready = Arc::clone(&chat.ready);
        let streamed = Arc::clone(&chat.streamed);
        let events_for_task = events.clone();
        let _ = (&session, &ready, &streamed, &events_for_task);
        start_session(&chat, &chat.base.clone(), &password.clone(), cwd_owned, events.clone());
        (Box::new(chat), rx)
    }
}

/// Create the chat's session and start reading the event stream. Shared by the spawn and attach
/// paths, because the handshake is the same whichever started the server.
fn start_session(
    chat: &OpenCodeChat,
    base: &http::Base,
    password: &str,
    cwd: String,
    events: UnboundedSender<HarnessEvent>,
) {
    let (base, session, ready) = (base.clone(), Arc::clone(&chat.session), Arc::clone(&chat.ready));
    let base_for_stream = base.clone();
    let streamed = Arc::clone(&chat.streamed);
    let events_for_task = events.clone();
    let base_for_stream = base.clone();
    let password = password.to_string();
    let password_for_session = password.clone();
    tokio::spawn(async move {
        // The server may still be starting: a refused connection is a retry for twenty seconds,
        // and anything longer than that is a failure worth reporting.
        let start = std::time::Instant::now();
        let body = serde_json::json!({ "location": { "directory": cwd } }).to_string();
        loop {
            let (base_ref, body_ref, secret) = (base.clone(), body.clone(), password_for_session.clone());
            let request = http::Request::json(body_ref).basic("opencode", &secret);
            let answer = tokio::task::spawn_blocking(move || {
                http::call(&base_ref, "POST", "/api/session", &request)
            })
            .await;
            match answer {
                Ok(Ok(bytes)) => {
                    let created: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
                    let id = created
                        .get("data")
                        .and_then(|data| data.get("id"))
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string();
                    if id.is_empty() {
                        let _ = events_for_task.send(HarnessEvent::Notice {
                            level: NoticeLevel::Error,
                            text: "opencode started no session".to_string(),
                        });
                        return;
                    }
                    if let Ok(mut held) = session.lock() {
                        *held = id.clone();
                    }
                    let _ = events_for_task.send(HarnessEvent::Session { native_id: id });
                    ready.notify_one();
                    return;
                }
                Ok(Err(error)) => {
                    if start.elapsed() > std::time::Duration::from_secs(20) {
                        let _ = events_for_task.send(HarnessEvent::Notice { level: NoticeLevel::Error, text: error });
                        return;
                    }
                }
                Err(error) => {
                    let _ = events_for_task.send(HarnessEvent::Notice { level: NoticeLevel::Error, text: error.to_string() });
                    return;
                }
            }
            tokio::time::sleep(std::time::Duration::from_millis(120)).await;
        }
    });

    // The stream is read and folded on one plain thread: a blocking `recv` inside an async task
    // would pin a runtime worker, and a chat that closes would then keep the runtime from
    // shutting down (measured: a test run took 122 s instead of 2).
    let events = events.clone();
    std::thread::spawn(move || {
        let request = http::Request::default().basic("opencode", &password);
        let Ok(lines) = http::stream(&base_for_stream, "/api/event", &request) else { return };
        for line in lines {
            let Ok(event) = serde_json::from_str::<Value>(&line) else { continue };
            if std::env::var("AWUI_DEBUG_OC").is_ok() {
                eprintln!("debug: event {}", event.get("type").and_then(Value::as_str).unwrap_or("?"));
            }
            for event in fold_event(&event, &streamed) {
                if events.send(event).is_err() {
                    return;
                }
            }
        }
    });
}

/// One event from `/api/event`, in awui's words.
fn fold_event(event: &Value, streamed: &Arc<Mutex<String>>) -> Vec<HarnessEvent> {
    let kind = event.get("type").and_then(Value::as_str).unwrap_or("");
    let data = event.get("data").cloned().unwrap_or(Value::Null);
    match kind {
        "session.text.started" => vec![HarnessEvent::AssistantStart { model: None }],
        "session.text.delta" => {
            let delta = data.get("delta").and_then(Value::as_str).unwrap_or("");
            if delta.is_empty() {
                return Vec::new();
            }
            if let Ok(mut held) = streamed.lock() {
                held.push_str(delta);
            }
            vec![HarnessEvent::AssistantDelta { field: DeltaField::Text, delta: delta.to_string() }]
        }
        // A short reply arrives whole in `ended`, with no deltas: its text is authoritative.
        "session.text.ended" => {
            let text = data.get("text").and_then(Value::as_str).map(str::to_string).unwrap_or_default();
            if let Ok(mut held) = streamed.lock() {
                held.clear();
            }
            if text.is_empty() {
                return Vec::new();
            }
            vec![HarnessEvent::AssistantEnd { text, thinking: String::new(), error: None, usage: None }]
        }
        // The run's own end: OpenCode says succeeded, interrupted or failed.
        "session.execution.succeeded" => vec![HarnessEvent::Settled],
        "session.execution.interrupted" => vec![
            HarnessEvent::Notice { level: NoticeLevel::Warning, text: "Stopped".to_string() },
            HarnessEvent::Settled,
        ],
        "session.execution.failed" => {
            let reason = data.get("message").and_then(Value::as_str).unwrap_or("opencode failed").to_string();
            vec![HarnessEvent::Notice { level: NoticeLevel::Error, text: reason }, HarnessEvent::Settled]
        }
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_event_vocabulary_folds_to_awui_s_events() {
        let streamed = Arc::new(Mutex::new(String::new()));
        assert_eq!(
            fold_event(&serde_json::json!({ "type": "session.text.started", "data": {} }), &streamed),
            vec![HarnessEvent::AssistantStart { model: None }]
        );
        let delta = fold_event(
            &serde_json::json!({ "type": "session.text.delta", "data": { "delta": "Hi" } }),
            &streamed,
        );
        assert_eq!(delta, vec![HarnessEvent::AssistantDelta { field: DeltaField::Text, delta: "Hi".to_string() }]);
        let ended = fold_event(
            &serde_json::json!({ "type": "session.text.ended", "data": { "text": "Hi there" } }),
            &streamed,
        );
        assert_eq!(
            ended,
            vec![HarnessEvent::AssistantEnd { text: "Hi there".to_string(), thinking: String::new(), error: None, usage: None }]
        );
        assert_eq!(
            fold_event(&serde_json::json!({ "type": "session.execution.succeeded", "data": {} }), &streamed),
            vec![HarnessEvent::Settled]
        );
        let interrupted = fold_event(&serde_json::json!({ "type": "session.execution.interrupted", "data": {} }), &streamed);
        assert_eq!(interrupted.len(), 2, "a stop says so and then settles");
        // A kind this build does not read says nothing.
        assert!(fold_event(&serde_json::json!({ "type": "session.tool.called", "data": {} }), &streamed).is_empty());
    }

    /// The stand-in the reference's own tests use: its own server on an ephemeral port, attached
    /// to by `OPENCODE_URL` — the same path a person's own `opencode serve` takes.
    #[tokio::test]
    async fn the_scripted_server_answers_a_turn_through_the_chat() {
        use crate::chats::Chats;
        use std::io::BufRead;
        let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/fake-opencode.mjs");
        if !fixture.exists() {
            eprintln!("skipping: the OpenCode stand-in is not in this checkout");
            return;
        }
        let scratch = crate::testing::Scratch::new("opencode");
        let password = "awui-test";
        let mut child = std::process::Command::new("node")
            .arg(fixture.to_string_lossy().to_string())
            .arg("serve")
            .env("OPENCODE_SERVER_PASSWORD", password)
            .env("FAKE_OPENCODE_STATE", scratch.path.join("state.json"))
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .spawn()
            .expect("the stand-in starts");
        let url = {
            let stdout = child.stdout.take().expect("a stdout pipe");
            let mut line = String::new();
            std::io::BufReader::new(stdout).read_line(&mut line).expect("its url");
            let at = line.find("http://").expect("a url on the first line");
            line[at..].trim().to_string()
        };
        // One environment for one test: cleared below so a later test starts its own server.
        unsafe { std::env::set_var("OPENCODE_URL", &url) };
        unsafe { std::env::set_var("OPENCODE_SERVER_PASSWORD", password) };

        let adapter = OpenCodeAdapter { id: "opencode".to_string(), display_name: "OpenCode".to_string(), program: "opencode".to_string() };
        let chats = Chats::new();
        let chat = chats.create(&adapter, awui_core::workspaces::WorkspaceInfo {
            id: "w".to_string(),
            path: scratch.path.to_string_lossy().to_string(),
            name: "scratch".to_string(),
        });
        chat.send("hello opencode");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        let mut answer = String::new();
        while std::time::Instant::now() < deadline {
            answer = chat
                .items()
                .into_iter()
                .find(|item| item.get("kind").and_then(|k| k.as_str()) == Some("assistant"))
                .and_then(|item| item.get("text").and_then(|t| t.as_str()).map(str::to_string))
                .unwrap_or_default();
            if !answer.is_empty() && chat.status() == crate::chats::Status::Idle {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(30)).await;
        }
        let session = chat.session_id().unwrap_or_default();
        let status = chat.status();
        unsafe { std::env::remove_var("OPENCODE_URL") };
        unsafe { std::env::remove_var("OPENCODE_SERVER_PASSWORD") };
        let _ = child.kill();
        assert!(session.starts_with("opencode:ses_"), "the server named the session: {session:?}");
        assert!(!answer.is_empty(), "the answer reached the chat");
        assert_eq!(status, crate::chats::Status::Idle, "the run settled");
    }
}
