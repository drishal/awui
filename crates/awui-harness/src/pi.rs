//! The Pi adapter (`pi.ts`), as far as a chat needs it.
//!
//! `pi --mode rpc` is not JSON-RPC: it reads one JSON command per line and writes one JSON record
//! per line, where a command carries `type` and an optional `id`, and the answer repeats the id
//! with `type: "response"`. Run activity arrives as events with no id at all. The canonical
//! definitions are the installed package's own `docs/rpc.md`, `docs/json.md` and
//! `docs/rpc-commands.md`, which is what this module is written against.
//!
//! **Ported:** the `prompt` command and its response, `get_state` for the session id, the
//! `agent_start`/`message_start`/`message_update`/`message_end` stream with text and thinking
//! deltas, `tool_execution_start`/`_update`/`_end` as tool items, and `agent_settled` as the
//! settle — the rule that a run is finished only when the harness says it settled.
//! **Not ported, named rather than guessed:** steering and the follow-up queue, aborts that wait
//! for the turn's own result, compaction, retries, model and thinking-level changes, extension UI
//! records, session files and resume. Every capability is declared false.

use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex};

use serde_json::Value;
use tokio::sync::mpsc::UnboundedSender;
use tokio::sync::Notify;

use crate::types::{
    Adapter, Capabilities, DeltaField, HarnessEvent, InteractionRequest, LiveChat, NoticeLevel, SessionRow,
};

/// The long-lived `pi --mode rpc` child a chat drives.
pub struct PiChat {
    stdin: Mutex<Option<ChildStdin>>,
    child: Mutex<Option<Child>>,
    /// The session id `get_state` reports, once it has answered.
    session: Arc<Mutex<String>>,
    ready: Arc<Notify>,
    events: UnboundedSender<HarnessEvent>,
    /// The text this turn has streamed, so the closing frame can carry the whole.
    streamed: Arc<Mutex<String>>,
    next_id: AtomicU64,
    /// A request the harness raised and has not answered, when it asks for one.
    pending_request: Arc<Mutex<Option<InteractionRequest>>>,
}

impl PiChat {
    fn write(&self, record: &Value) -> Result<(), String> {
        let mut guard = self.stdin.lock().map_err(|_| "the child's stdin is poisoned".to_string())?;
        let Some(stdin) = guard.as_mut() else {
            return Err("the child has no stdin".to_string());
        };
        writeln!(stdin, "{record}").map_err(|error| error.to_string())?;
        stdin.flush().map_err(|error| error.to_string())
    }
}

impl LiveChat for PiChat {
    fn native_id(&self) -> String {
        self.session.lock().map(|id| id.clone()).unwrap_or_default()
    }
    fn prompt(&self, text: String, _source: Option<&'static str>) {
        let id = format!("req-{}", self.next_id.fetch_add(1, Ordering::Relaxed));
        // A successful response means the prompt was accepted — not that the model finished. The
        // run's own events, and `agent_settled` at the end, are what a chat waits for.
        if let Err(error) = self.write(&serde_json::json!({ "id": id, "type": "prompt", "message": text })) {
            let _ = self.events.send(HarnessEvent::Notice { level: NoticeLevel::Error, text: error });
            let _ = self.events.send(HarnessEvent::Settled);
        }
    }
    fn stop(&self) {
        // `abort` is the protocol's own stop; a killed child would take the session with it.
        let id = format!("req-{}", self.next_id.fetch_add(1, Ordering::Relaxed));
        let _ = self.write(&serde_json::json!({ "id": id, "type": "abort" }));
    }
    fn respond(&self, request_id: &str, answer: Value) {
        // Pi's own dialogs are extension UI records; a card this build raised maps back to one.
        let pending = self.pending_request.lock().ok().and_then(|mut held| held.take());
        let Some(request) = pending.filter(|request| request.id == request_id) else { return };
        let value = answer.get("value").and_then(Value::as_str).unwrap_or("").to_string();
        let record = serde_json::json!({
            "type": "extension_ui_response",
            "id": request.id,
            "value": value,
        });
        let _ = self.write(&record);
    }
}

/// A harness that runs `pi --mode rpc`.
pub struct PiAdapter {
    pub id: String,
    pub display_name: String,
    pub program: String,
    pub args: Vec<String>,
}

impl PiAdapter {
    /// The installed CLI, run headless with its own session handling.
    pub fn new() -> PiAdapter {
        let program = std::env::var("PI_BIN").ok().filter(|bin| !bin.is_empty()).unwrap_or_else(|| "pi".to_string());
        PiAdapter {
            id: "pi".to_string(),
            display_name: "Pi".to_string(),
            program,
            args: vec!["--mode".to_string(), "rpc".to_string()],
        }
    }
}

impl Adapter for PiAdapter {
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
    /// One session's own file, folded into items, so opening it shows its conversation.
    fn history(&self, _cwd: &std::path::Path, native_id: &str) -> Vec<Value> {
        let Some(home) = std::env::var("HOME").ok() else { return Vec::new() };
        let root = std::path::PathBuf::from(home).join(".pi/agent/sessions");
        let Some(file) = crate::pi_sessions::session_file(&root, native_id) else { return Vec::new() };
        match std::fs::read_to_string(&file) {
            Ok(text) => crate::pi_sessions::session_items(&text),
            Err(_) => Vec::new(),
        }
    }
    /// Pi keeps its sessions under `~/.pi/agent/sessions/--<dashed cwd>--/`.
    fn recent_sessions(&self, roots: &[std::path::PathBuf], limit: usize) -> Vec<SessionRow> {
        let Some(home) = std::env::var("HOME").ok() else { return Vec::new() };
        let root = std::path::PathBuf::from(home).join(".pi/agent/sessions");
        crate::pi_sessions::list_recent_sessions(&root, roots, limit)
            .into_iter()
            .map(|session| SessionRow {
                native_id: session.id,
                title: session.title,
                cwd: session.cwd,
                updated_at: session.updated_at,
            })
            .collect()
    }
    fn open(&self, resume: Option<&str>, cwd: &std::path::Path) -> (Box<dyn LiveChat>, tokio::sync::mpsc::UnboundedReceiver<HarnessEvent>) {
        let (events, rx) = tokio::sync::mpsc::unbounded_channel();
        // A resumed session is named to the CLI, so the chat continues that conversation rather
        // than starting a new one beside it.
        let mut args = self.args.clone();
        if let Some(id) = resume {
            let home = std::env::var("HOME").unwrap_or_default();
            let root = std::path::PathBuf::from(&home).join(".pi/agent/sessions");
            let file = crate::pi_sessions::session_file(&root, id);
            args.push("--session".to_string());
            args.push(match file {
                Some(path) => path.to_string_lossy().to_string(),
                None => id.to_string(),
            });
        }
        let mut child = match Command::new(&self.program)
            .args(&args)
            .current_dir(cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
        {
            Ok(child) => child,
            Err(error) => {
                let _ = events.send(HarnessEvent::Notice {
                    level: NoticeLevel::Error,
                    text: format!("pi could not start: {error}"),
                });
                return (
                    Box::new(PiChat {
                        stdin: Mutex::new(None),
                        child: Mutex::new(None),
                        session: Arc::new(Mutex::new(String::new())),
                        ready: Arc::new(Notify::new()),
                        events,
                        streamed: Arc::new(Mutex::new(String::new())),
                        next_id: AtomicU64::new(1),
                        pending_request: Arc::new(Mutex::new(None)),
                    }),
                    rx,
                );
            }
        };
        let stdin = child.stdin.take();
        let stdout = child.stdout.take();
        let chat = PiChat {
            stdin: Mutex::new(stdin),
            child: Mutex::new(Some(child)),
            session: Arc::new(Mutex::new(String::new())),
            ready: Arc::new(Notify::new()),
            events: events.clone(),
            streamed: Arc::new(Mutex::new(String::new())),
            next_id: AtomicU64::new(1),
            pending_request: Arc::new(Mutex::new(None)),
        };
        // The session id comes from `get_state`, not from a startup record: RPC mode does not
        // send one.
        let _ = chat.write(&serde_json::json!({ "id": "awui-state", "type": "get_state" }));
        if let Some(stdout) = stdout {
            let session = Arc::clone(&chat.session);
            let ready = Arc::clone(&chat.ready);
            let streamed = Arc::clone(&chat.streamed);
            let sender = events.clone();
            std::thread::spawn(move || read_records(stdout, session, ready, streamed, sender));
        }
        (Box::new(chat), rx)
    }
}

/// One record from the child, folded into awui's events.
fn read_records(
    stdout: impl std::io::Read,
    session: Arc<Mutex<String>>,
    ready: Arc<Notify>,
    streamed: Arc<Mutex<String>>,
    events: UnboundedSender<HarnessEvent>,
) {
    let reader = BufReader::new(stdout);
    for line in reader.lines() {
        let Ok(line) = line else { return };
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(record) = serde_json::from_str::<Value>(trimmed) else { continue };
        for event in fold_record(&record, &session, &streamed) {
            if matches!(event, HarnessEvent::Session { .. }) {
                // The first answer names the session; a prompt sent before it waits for this.
                ready.notify_one();
            }
            if events.send(event).is_err() {
                return;
            }
        }
    }
}

/// What one record says, in awui's words.
fn fold_record(record: &Value, session: &Arc<Mutex<String>>, streamed: &Arc<Mutex<String>>) -> Vec<HarnessEvent> {
    match record.get("type").and_then(Value::as_str).unwrap_or("") {
        // `get_state`'s answer carries the session id (a response to one of our own commands).
        "response" => {
            if record.get("command").and_then(Value::as_str) != Some("get_state") {
                return Vec::new();
            }
            let Some(id) = record.get("data").and_then(|data| data.get("sessionId")).and_then(Value::as_str) else {
                return Vec::new();
            };
            if let Ok(mut held) = session.lock() {
                if held.as_str() == id {
                    return Vec::new();
                }
                *held = id.to_string();
            }
            vec![HarnessEvent::Session { native_id: id.to_string() }]
        }
        "message_start" => vec![HarnessEvent::AssistantStart { model: None }],
        "message_update" => {
            let Some(inner) = record.get("assistantMessageEvent") else { return Vec::new() };
            let kind = inner.get("type").and_then(Value::as_str).unwrap_or("");
            let delta = inner.get("delta").and_then(Value::as_str).unwrap_or("");
            if delta.is_empty() {
                return Vec::new();
            }
            let field = match kind {
                "text_delta" => DeltaField::Text,
                "thinking_delta" => DeltaField::Thinking,
                _ => return Vec::new(),
            };
            if field == DeltaField::Text {
                if let Ok(mut held) = streamed.lock() {
                    held.push_str(delta);
                }
            }
            vec![HarnessEvent::AssistantDelta { field, delta: delta.to_string() }]
        }
        // The message is authoritative: its text replaces what the deltas streamed.
        "message_end" => {
            let text = record
                .get("message")
                .map(|message| message_text(message))
                .unwrap_or_default();
            if text.is_empty() {
                return Vec::new();
            }
            if let Ok(mut held) = streamed.lock() {
                held.clear();
            }
            vec![HarnessEvent::AssistantEnd { text, thinking: String::new(), error: None, usage: None }]
        }
        "tool_execution_start" => {
            let id = record.get("toolCallId").and_then(Value::as_str).unwrap_or("tool").to_string();
            let name = record.get("toolName").and_then(Value::as_str).unwrap_or("tool").to_string();
            let args = record.get("args").cloned().unwrap_or_else(|| serde_json::json!({}));
            vec![HarnessEvent::ToolStart { tool_call_id: id, name, args }]
        }
        "tool_execution_update" => {
            let id = record.get("toolCallId").and_then(Value::as_str).unwrap_or("tool").to_string();
            let output = record.get("partialResult").map(|result| result_text(result)).unwrap_or_default();
            if output.is_empty() {
                return Vec::new();
            }
            vec![HarnessEvent::ToolUpdate { tool_call_id: id, output, details: None }]
        }
        "tool_execution_end" => {
            let id = record.get("toolCallId").and_then(Value::as_str).unwrap_or("tool").to_string();
            let output = record.get("result").map(|result| result_text(result)).unwrap_or_default();
            let is_error = record.get("isError").and_then(Value::as_bool).unwrap_or(false);
            vec![HarnessEvent::ToolEnd { tool_call_id: id, output, is_error, details: None }]
        }
        // One low-level run ended; retries and follow-ups may still follow, so this is not the
        // settle (rpc.md says so in as many words).
        "agent_end" => Vec::new(),
        "agent_settled" => {
            let aborted = record.get("aborted").and_then(Value::as_bool).unwrap_or(false);
            if aborted {
                return vec![
                    HarnessEvent::Notice { level: NoticeLevel::Warning, text: "Stopped".to_string() },
                    HarnessEvent::Settled,
                ];
            }
            vec![HarnessEvent::Settled]
        }
        _ => Vec::new(),
    }
}

/// A message's text blocks joined.
fn message_text(message: &Value) -> String {
    let Some(content) = message.get("content") else { return String::new() };
    match content {
        Value::String(text) => text.clone(),
        Value::Array(blocks) => blocks
            .iter()
            .filter(|block| block.get("type").and_then(Value::as_str) == Some("text"))
            .filter_map(|block| block.get("text").and_then(Value::as_str))
            .collect::<Vec<_>>()
            .join(""),
        _ => String::new(),
    }
}

/// A tool result's text: `{content: [{type:"text", text}]}`.
fn result_text(result: &Value) -> String {
    message_text(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch() -> crate::testing::Scratch {
        crate::testing::Scratch::new("pi")
    }

    #[test]
    fn the_record_vocabulary_folds_to_awui_s_events() {
        let session = Arc::new(Mutex::new(String::new()));
        let streamed = Arc::new(Mutex::new(String::new()));

        let state = fold_record(
            &serde_json::json!({ "type": "response", "command": "get_state", "success": true, "data": { "sessionId": "abc" } }),
            &session,
            &streamed,
        );
        assert_eq!(state, vec![HarnessEvent::Session { native_id: "abc".to_string() }]);

        let delta = fold_record(
            &serde_json::json!({ "type": "message_update", "assistantMessageEvent": { "type": "text_delta", "delta": "Hel" } }),
            &session,
            &streamed,
        );
        assert_eq!(delta, vec![HarnessEvent::AssistantDelta { field: DeltaField::Text, delta: "Hel".to_string() }]);
        assert_eq!(streamed.lock().unwrap().as_str(), "Hel");

        // The completed message is authoritative.
        let end = fold_record(
            &serde_json::json!({ "type": "message_end", "message": { "role": "assistant", "content": [{ "type": "text", "text": "Hello" }] } }),
            &session,
            &streamed,
        );
        assert_eq!(
            end,
            vec![HarnessEvent::AssistantEnd { text: "Hello".to_string(), thinking: String::new(), error: None, usage: None }]
        );

        let start = fold_record(
            &serde_json::json!({ "type": "tool_execution_start", "toolCallId": "c1", "toolName": "bash", "args": { "command": "ls" } }),
            &session,
            &streamed,
        );
        assert_eq!(
            start,
            vec![HarnessEvent::ToolStart {
                tool_call_id: "c1".to_string(),
                name: "bash".to_string(),
                args: serde_json::json!({ "command": "ls" }),
            }]
        );

        let done = fold_record(
            &serde_json::json!({ "type": "tool_execution_end", "toolCallId": "c1", "toolName": "bash", "result": { "content": [{ "type": "text", "text": "a.txt" }] }, "isError": false }),
            &session,
            &streamed,
        );
        assert_eq!(
            done,
            vec![HarnessEvent::ToolEnd {
                tool_call_id: "c1".to_string(),
                output: "a.txt".to_string(),
                is_error: false,
                details: None,
            }]
        );

        // `agent_end` is not the settle; `agent_settled` is.
        assert!(fold_record(&serde_json::json!({ "type": "agent_end", "messages": [], "willRetry": false }), &session, &streamed).is_empty());
        assert_eq!(fold_record(&serde_json::json!({ "type": "agent_settled", "aborted": false }), &session, &streamed), vec![HarnessEvent::Settled]);
    }

    /// The real wire shape, against the stand-in: a whole run through the registry.
    #[tokio::test]
    async fn the_scripted_cli_answers_a_run_through_the_chat() {
        use crate::chats::Chats;
        let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/fake-pi.mjs");
        if !fixture.exists() {
            eprintln!("skipping: the pi stand-in is not in this checkout");
            return;
        }
        let scratch = scratch();
        let adapter = PiAdapter {
            id: "pi".to_string(),
            display_name: "Pi".to_string(),
            program: "node".to_string(),
            args: vec![fixture.to_string_lossy().to_string(), "--mode".to_string(), "rpc".to_string()],
        };
        let chats = Chats::new();
        let chat = chats.create(&adapter, awui_core::workspaces::WorkspaceInfo {
            id: "w".to_string(),
            path: scratch.path.to_string_lossy().to_string(),
            name: "scratch".to_string(), direnv: None,
        });
        chat.send("hello pi");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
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
            tokio::time::sleep(std::time::Duration::from_millis(25)).await;
        }
        assert_eq!(answer, "Echo: hello pi", "the run's message carried the text");
        assert_eq!(chat.session_id().as_deref(), Some("pi:pi-session-1"), "get_state named the session");
    }

    /// A tool call, through the same stand-in: the call and its result reach the transcript.
    #[tokio::test]
    async fn a_tool_call_crosses_the_scripted_wire() {
        use crate::chats::Chats;
        let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/fake-pi.mjs");
        if !fixture.exists() {
            return;
        }
        let scratch = scratch();
        let adapter = PiAdapter {
            id: "pi".to_string(),
            display_name: "Pi".to_string(),
            program: "node".to_string(),
            args: vec![fixture.to_string_lossy().to_string()],
        };
        let chats = Chats::new();
        let chat = chats.create(&adapter, awui_core::workspaces::WorkspaceInfo {
            id: "w".to_string(),
            path: scratch.path.to_string_lossy().to_string(),
            name: "scratch".to_string(), direnv: None,
        });
        chat.send("use a tool");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
        let mut tool = None;
        while std::time::Instant::now() < deadline {
            tool = chat.items().into_iter().find(|item| item.get("kind").and_then(|k| k.as_str()) == Some("tool"));
            if tool.as_ref().and_then(|item| item.get("status").and_then(|s| s.as_str())) == Some("done") {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(25)).await;
        }
        let tool = tool.expect("the call is a tool item");
        assert_eq!(tool.get("name").and_then(|n| n.as_str()), Some("bash"));
        assert_eq!(tool.get("output").and_then(|o| o.as_str()), Some("file.txt"));
    }
}
