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
    env: awui_core::user_config::EnvMap,
    meta_cache: Mutex<crate::jsonl::FoldStore<crate::pi_sessions::PiMetaFold>>,
    // A resume's history lookup and its subsequent open name the same existing file once.
    resume_paths: Mutex<std::collections::HashMap<(std::path::PathBuf, String), std::path::PathBuf>>,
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
            env: Default::default(),
            meta_cache: Mutex::new(crate::jsonl::FoldStore::from_environment("pi-meta", crate::pi_sessions::META_FOLD_SHAPE)),
            resume_paths: Mutex::new(std::collections::HashMap::new()),
        }
    }

    /// Build an adapter from the resolved `harnesses.<id>` launch. Env overrides have already won.
    pub fn with_launch(id: &str, launch: Option<&awui_core::user_config::LaunchSetting>) -> PiAdapter {
        let mut adapter = PiAdapter::new();
        adapter.id = id.to_string();
        adapter.display_name = if id == "pi" { "Pi".to_string() } else { "omp".to_string() };
        adapter.meta_cache = Mutex::new(crate::jsonl::FoldStore::from_environment(if id == "pi" { "pi-meta" } else { "omp-meta" }, crate::pi_sessions::META_FOLD_SHAPE));
        adapter.program = launch.and_then(|launch| launch.command.clone()).unwrap_or_else(|| id.to_string());
        // Configured arguments follow the mode Pi requires; later resume arguments still belong to the session.
        adapter.env = launch.map(|launch| launch.env.clone()).unwrap_or_default();
        adapter.args.extend(launch.map(|launch| launch.args.clone()).unwrap_or_default());
        adapter
    }

    /// The session store an own variable selects; without one, the server's environment applies.
    fn session_root(&self) -> Option<std::path::PathBuf> {
        let own = |name: &str| self.own(name).or_else(|| std::env::var(name).ok()).filter(|value| !value.is_empty());
        if awui_core::user_config::instance_base_of(&self.id).unwrap_or(&self.id) == "omp" {
            if let Some(dir) = own("OMP_SESSION_DIR") {
                return Some(std::path::PathBuf::from(dir));
            }
            if let Some(dir) = own("OMP_AGENT_DIR") {
                return Some(std::path::PathBuf::from(dir).join("sessions"));
            }
            // The server's Pi directories never select an OMP account.
            return std::env::var("HOME").ok().map(|home| std::path::PathBuf::from(home).join(".omp/agent/sessions"));
        }
        if let Some(dir) = own("PI_CODING_AGENT_SESSION_DIR") {
            return Some(std::path::PathBuf::from(dir));
        }
        if let Some(dir) = own("PI_CODING_AGENT_DIR") {
            return Some(std::path::PathBuf::from(dir).join("sessions"));
        }
        std::env::var("HOME").ok().map(|home| std::path::PathBuf::from(home).join(".pi/agent/sessions"))
    }

    /// A launch's own arguments precede the server's session choice. Tools are always last, too.
    fn spawn_args(&self, cwd: &std::path::Path) -> Vec<String> {
        let (mut args, mut tools) = (self.args.clone(), Vec::new());
        if let Some(at) = args.iter().position(|arg| matches!(arg.as_str(), "--tools" | "--session-dir")) {
            tools.extend(args.drain(at..));
        }
        if let Some(dir) = self.session_override(cwd) {
            args.push("--session-dir".to_string());
            args.push(dir.to_string_lossy().to_string());
        }
        args.extend(tools);
        args
    }

    fn own(&self, name: &str) -> Option<String> {
        self.env.0.iter().find(|(key, _)| key == name).map(|(_, value)| value.clone()).filter(|value| !value.is_empty())
    }

    fn session_override(&self, cwd: &std::path::Path) -> Option<std::path::PathBuf> {
        if let Some(dir) = self.own("PI_CODING_AGENT_SESSION_DIR").or_else(|| self.own("OMP_SESSION_DIR")) { return Some(std::path::PathBuf::from(dir)); }
        let agent = self.own("PI_CODING_AGENT_DIR").or_else(|| self.own("OMP_AGENT_DIR")).unwrap_or_else(|| {
            if awui_core::user_config::instance_base_of(&self.id).unwrap_or(&self.id) == "omp" { "~/.omp/agent".to_string() } else { "~/.pi/agent".to_string() }
        });
        crate::launch::session_dir(cwd, Some(&agent))
    }

    /// Environment adjustments that omp makes beyond the saved map are for its children alone.
    fn spawn_env(&self, cwd: &std::path::Path) -> Vec<(String, String)> {
        let mut own: Vec<(String, String)> = self.env.0.clone().into_iter().filter(|(name, _)| if awui_core::user_config::instance_base_of(&self.id).unwrap_or(&self.id) == "omp" { !matches!(name.as_str(), "OMP_AGENT_DIR" | "OMP_SESSION_DIR") } else { name != "PI_CODING_AGENT_SESSION_DIR" }).collect();
        if awui_core::user_config::instance_base_of(&self.id).unwrap_or(&self.id) == "omp" {
            for (omp, pi) in [("OMP_AGENT_DIR", "PI_CODING_AGENT_DIR"), ("OMP_SESSION_DIR", "PI_CODING_AGENT_SESSION_DIR")] {
                if let Some(value) = self.own(omp) { own.push((pi.to_string(), value)); }
            }
        }
        if let Some(dir) = self.session_override(cwd) {
            own.push(("PI_CODING_AGENT_SESSION_DIR".to_string(), dir.to_string_lossy().to_string()));
        }
        crate::launch::child_env(&own)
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
    fn history(&self, cwd: &std::path::Path, native_id: &str) -> Vec<Value> {
        let Some(root) = self.session_root() else { return Vec::new() };
        let Some(file) = crate::pi_sessions::session_file(&root, native_id) else { return Vec::new() };
        if let Ok(mut paths) = self.resume_paths.lock() { paths.insert((cwd.to_path_buf(), native_id.to_string()), file.clone()); }
        crate::pi_sessions::session_items_file(&file).unwrap_or_default()
    }
    fn bind_state_dir(&self, dir: &std::path::Path) {
        if let Ok(mut cache) = self.meta_cache.lock() { cache.bind(dir); }
    }
    /// Pi keeps its sessions under `~/.pi/agent/sessions/--<dashed cwd>--/`.
    fn recent_sessions(&self, roots: &[std::path::PathBuf], limit: usize) -> Vec<SessionRow> {
        let Some(root) = self.session_root() else { return Vec::new() };
        let Ok(mut cache) = self.meta_cache.lock() else { return Vec::new() };
        crate::pi_sessions::list_recent_sessions(&mut cache, &root, roots, limit)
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
        let mut args = self.spawn_args(cwd);
        if let Some(id) = resume {
            let root = self.session_root().unwrap_or_default();
            let file = self.resume_paths.lock().ok().and_then(|mut paths| paths.remove(&(cwd.to_path_buf(), id.to_string()))).or_else(|| crate::pi_sessions::session_file(&root, id));
            args.push("--session".to_string());
            args.push(match file {
                Some(path) => path.to_string_lossy().to_string(),
                None => id.to_string(),
            });
        }
        let mut command = Command::new(&self.program);
        command.args(&args).current_dir(cwd).env_clear().envs(self.spawn_env(cwd));
        let mut child = match command.stdin(Stdio::piped())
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

    #[test]
    fn an_omp_launch_maps_only_its_directories_and_session_args_come_last() {
        let launch = awui_core::user_config::LaunchSetting {
            command: Some("node".to_string()),
            args: vec!["fake-pi.mjs".to_string(), "--extra".to_string(), "--tools".to_string(), "test-only".to_string()],
            env: awui_core::user_config::EnvMap(vec![
                ("OMP_AGENT_DIR".to_string(), "/test/agent".to_string()),
                ("OMP_SESSION_DIR".to_string(), "/test/omp-sessions".to_string()),
                ("FAKE_CAPTURE".to_string(), "ok".to_string()),
                ("AWUI_RENDER_TOKEN".to_string(), "server-only".to_string()),
            ]),
        };
        let adapter = PiAdapter::with_launch("omp", Some(&launch));
        let dir = adapter.session_override(std::path::Path::new("/test/project")).unwrap();
        assert_eq!(dir, std::path::PathBuf::from("/test/omp-sessions"));
        let args = adapter.spawn_args(std::path::Path::new("/test/project"));
        assert!(args.starts_with(&["--mode".to_string(), "rpc".to_string(), "fake-pi.mjs".to_string(), "--extra".to_string()]));
        assert!(args.ends_with(&["--tools".to_string(), "test-only".to_string()]));
        let at = args.iter().position(|arg| arg == "--session-dir").unwrap();
        assert_eq!(args[at - 1], "--extra");
        assert_eq!(args[at + 1], "/test/omp-sessions");
        let env = adapter.spawn_env(std::path::Path::new("/test/project"));
        assert!(env.iter().any(|(name, value)| name == "FAKE_CAPTURE" && value == "ok"));
        assert!(!env.iter().any(|(name, _)| name == "AWUI_RENDER_TOKEN"));
        assert!(env.iter().any(|(name, value)| name == "PI_CODING_AGENT_DIR" && value == "/test/agent"));
        assert!(!env.iter().any(|(name, _)| matches!(name.as_str(), "OMP_AGENT_DIR" | "OMP_SESSION_DIR")));
    }

    /// The real wire shape, against the stand-in: a whole run through the registry.
    #[tokio::test]
    async fn the_resolved_launch_reaches_a_real_pi_child() {
        let scratch = scratch();
        use std::os::unix::fs::PermissionsExt;
        let capture = scratch.path.join("capture.sh");
        let record = scratch.path.join("capture.json");
        std::fs::write(&capture, "#!/bin/sh\nprintf '%s\\n' \"$@\" > \"$CAPTURE_OUT\"\nprintf '%s' \"$AWUI_LAUNCH_TEST\" >> \"$CAPTURE_OUT\"\n").unwrap();
        std::fs::set_permissions(&capture, std::fs::Permissions::from_mode(0o700)).unwrap();
        let launch = awui_core::user_config::LaunchSetting {
            command: Some(capture.to_string_lossy().to_string()),
            args: vec!["--extra".to_string(), "two words".to_string()],
            env: awui_core::user_config::EnvMap(vec![("CAPTURE_OUT".to_string(), record.to_string_lossy().to_string()), ("AWUI_LAUNCH_TEST".to_string(), "configured".to_string())]),
        };
        let adapter = PiAdapter::with_launch("pi", Some(&launch));
        let (_chat, _events) = adapter.open(None, &scratch.path);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        while !record.exists() && std::time::Instant::now() < deadline {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        let captured = std::fs::read_to_string(&record).unwrap();
        assert!(captured.contains("--extra"));
        assert!(captured.contains("two words"));
        assert!(captured.contains("configured"));
    }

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
            args: vec![fixture.to_string_lossy().to_string(), "--mode".to_string(), "rpc".to_string()], resume_paths: Mutex::new(std::collections::HashMap::new()), env: Default::default(), meta_cache: Mutex::new(crate::jsonl::FoldStore::new("pi-meta", crate::pi_sessions::META_FOLD_SHAPE)),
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
            args: vec![fixture.to_string_lossy().to_string()], resume_paths: Mutex::new(std::collections::HashMap::new()), env: Default::default(), meta_cache: Mutex::new(crate::jsonl::FoldStore::new("pi-meta", crate::pi_sessions::META_FOLD_SHAPE)),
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
