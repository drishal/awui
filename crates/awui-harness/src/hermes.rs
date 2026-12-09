//! The Hermes adapter (`hermes.ts`), as far as a chat needs it.
//!
//! Hermes's gateway is JSON-RPC over stdio like Codex's, but it reports a whole turn through one
//! notification method: `event`, whose params carry `type` and `payload`. The methods this port
//! uses are `gateway.capabilities`, `client.capabilities`, `session.create` and `prompt.submit`.
//!
//! **Ported:** the handshake, one chat session, a prompt turn, and the events a transcript draws
//! — `message.start`, `message.delta`, `thinking.delta`, `message.complete` (with its status and
//! error), `tool.start`, `tool.complete`, and `session.info` with `running: false` as the settle.
//! **Not ported, named rather than guessed:** approvals and clarify requests (`approval`,
//! `clarify` server requests are refused, so a turn that needs one fails visibly), steering,
//! interrupt-with-wait, compression, MoA phases, session listing and resume, titles, usage,
//! slash commands, attachments and the projects tree. Every capability is declared false.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use serde_json::Value;
use tokio::sync::mpsc::UnboundedSender;
use tokio::sync::Notify;

use crate::jsonrpc::{Client as RpcClient, In};
use crate::types::{
    Adapter, Capabilities, DeltaField, HarnessEvent, LiveChat, NoticeLevel, SessionRow,
};

/// A Hermes chat: the gateway child and the session it created.
pub struct HermesChat {
    client: Arc<RpcClient>,
    session: Arc<Mutex<String>>,
    ready: Arc<Notify>,
    events: UnboundedSender<HarnessEvent>,
    streamed: Arc<Mutex<String>>,
    next_id: AtomicU64,
}

impl HermesChat {
    fn next(&self) -> String {
        format!("h{}", self.next_id.fetch_add(1, Ordering::Relaxed))
    }
}

impl LiveChat for HermesChat {
    fn native_id(&self) -> String {
        self.session.lock().map(|id| id.clone()).unwrap_or_default()
    }
    fn prompt(&self, text: String, _source: Option<&'static str>) {
        let client = Arc::clone(&self.client);
        let ready = Arc::clone(&self.ready);
        let session = Arc::clone(&self.session);
        let events = self.events.clone();
        let id = self.next();
        tokio::spawn(async move {
            if session.lock().map(|id| id.is_empty()).unwrap_or(true) {
                ready.notified().await;
            }
            let session_id = session.lock().map(|id| id.clone()).unwrap_or_default();
            if session_id.is_empty() {
                return;
            }
            // The gateway accepts the prompt and the turn arrives as events; a refusal is the
            // only thing that needs saying here.
            if let Err(error) = client
                .call("prompt.submit", serde_json::json!({ "session_id": session_id, "text": text }))
                .await
            {
                let _ = events.send(HarnessEvent::Notice { level: NoticeLevel::Error, text: error });
                let _ = events.send(HarnessEvent::Settled);
            }
            let _ = id;
        });
    }
    fn stop(&self) {
        let client = Arc::clone(&self.client);
        let session = self.native_id();
        let id = self.next();
        tokio::spawn(async move {
            let _ = client.call("session.interrupt", serde_json::json!({ "session_id": session })).await;
            let _ = id;
        });
    }
}

/// A Hermes harness: the interpreter that can import the gateway.
pub struct HermesAdapter {
    pub id: String,
    pub display_name: String,
    pub program: String,
    pub args: Vec<String>,
    env: awui_core::user_config::EnvMap,
    /// Test parity with TS's `options.command`: a full child argv, not a launcher lookup.
    direct: bool,
}

impl HermesAdapter {
    /// `python -m tui_gateway.entry`, the stdio gateway the reference starts.
    pub fn new() -> HermesAdapter {
        let program = std::env::var("HERMES_PYTHON").ok().filter(|bin| !bin.is_empty()).unwrap_or_else(|| "python3".to_string());
        HermesAdapter {
            id: "hermes".to_string(),
            display_name: "Hermes".to_string(),
            program,
            args: vec!["-m".to_string(), "tui_gateway.entry".to_string()],
            env: Default::default(),
            direct: false,
        }
    }
    /// HERMES_PYTHON remains an explicit interpreter override; otherwise config.yml's or
    /// HERMES_BIN's launcher is used, while Python's flag belongs only to that fallback.
    pub fn with_launch(launch: Option<&awui_core::user_config::LaunchSetting>) -> HermesAdapter {
        let mut adapter = HermesAdapter::new();
        if std::env::var("HERMES_PYTHON").ok().filter(|value| !value.trim().is_empty()).is_none()
            && let Some(command) = launch.and_then(|launch| launch.command.clone())
        {
            // `HermesAdapter`'s saved launcher is the actual command file, not a Python flag consumer.
            if !adapter.direct { adapter.args.clear(); }
            adapter.program = command;
        }
        adapter
    }
}

impl Adapter for HermesAdapter {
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
    fn open(&self, _resume: Option<&str>, cwd: &std::path::Path, _options: crate::types::OpenChat) -> (Box<dyn LiveChat>, tokio::sync::mpsc::UnboundedReceiver<HarnessEvent>) {
        let (events, rx) = tokio::sync::mpsc::unbounded_channel();
        let cwd_owned = cwd.to_string_lossy().to_string();
        match RpcClient::spawn_with_env(&self.program, &self.args, cwd, &crate::launch::child_env(&self.env.0)) {
            Ok((client, mut incoming)) => {
                let chat = HermesChat {
                    client: Arc::clone(&client),
                    session: Arc::new(Mutex::new(String::new())),
                    ready: Arc::new(Notify::new()),
                    events: events.clone(),
                    streamed: Arc::new(Mutex::new(String::new())),
                    next_id: AtomicU64::new(1),
                };
                let session = Arc::clone(&chat.session);
                let ready = Arc::clone(&chat.ready);
                let cwd_for_task = cwd_owned.clone();
                let events_for_task = events.clone();
                let client_for_task = Arc::clone(&client);
                tokio::spawn(async move {
                    // The handshake the gateway expects before a session: its capabilities, and
                    // the ones this client offers (none of its server requests).
                    let gateway = client_for_task.call("gateway.capabilities", serde_json::json!({})).await;
                    if let Err(error) = gateway {
                        let _ = events_for_task.send(HarnessEvent::Notice {
                            level: NoticeLevel::Error,
                            text: format!("Hermes gateway did not answer: {error}"),
                        });
                        return;
                    }
                    let _ = client_for_task
                        .call("client.capabilities", serde_json::json!({ "server_requests": [], "declines_not_shown": true }))
                        .await;
                    match client_for_task.call("session.create", serde_json::json!({ "cwd": cwd_for_task })).await {
                        Ok(result) => {
                            let id = result.get("session_id").and_then(Value::as_str).unwrap_or_default().to_string();
                            if let Ok(mut held) = session.lock() {
                                *held = id.clone();
                            }
                            if !id.is_empty() {
                                let _ = events_for_task.send(HarnessEvent::Session { native_id: id });
                            }
                            ready.notify_one();
                        }
                        Err(error) => {
                            let _ = events_for_task.send(HarnessEvent::Notice {
                                level: NoticeLevel::Error,
                                text: format!("Hermes started no session: {error}"),
                            });
                        }
                    }
                });
                let streamed = Arc::clone(&chat.streamed);
                let client_for_updates = Arc::clone(&client);
                tokio::spawn(async move {
                    while let Some(frame) = incoming.recv().await {
                        match frame {
                            In::Notify { method, params } if method == "event" => {
                                for event in fold_event(&params, &streamed) {
                                    if events.send(event).is_err() {
                                        return;
                                    }
                                }
                            }
                            // An approval or clarify: refused in the protocol's own words, so the
                            // turn fails visibly rather than waiting for an answer nobody sees.
                            In::Request { id, method, .. } => client_for_updates.refuse(&id, &method),
                            In::Notify { .. } => {}
                        }
                    }
                });
                (Box::new(chat), rx)
            }
            Err(error) => {
                let _ = events.send(HarnessEvent::Notice {
                    level: NoticeLevel::Error,
                    text: format!("hermes could not start: {error}"),
                });
                let chat = HermesChat {
                    client: crate::jsonrpc::Client::detached(),
                    session: Arc::new(Mutex::new(String::new())),
                    ready: Arc::new(Notify::new()),
                    events,
                    streamed: Arc::new(Mutex::new(String::new())),
                    next_id: AtomicU64::new(1),
                };
                (Box::new(chat), rx)
            }
        }
    }
}

/// One `event` notification's params, in awui's words.
fn fold_event(params: &Value, streamed: &Arc<Mutex<String>>) -> Vec<HarnessEvent> {
    let kind = params.get("type").and_then(Value::as_str).unwrap_or("");
    let payload = params.get("payload").cloned().unwrap_or(Value::Null);
    match kind {
        "message.start" => vec![HarnessEvent::AssistantStart { model: None }],
        "message.delta" | "thinking.delta" => {
            let delta = payload.get("text").and_then(Value::as_str).unwrap_or("");
            if delta.is_empty() {
                return Vec::new();
            }
            let field = if kind == "thinking.delta" { DeltaField::Thinking } else { DeltaField::Text };
            if field == DeltaField::Text {
                if let Ok(mut held) = streamed.lock() {
                    held.push_str(delta);
                }
            }
            vec![HarnessEvent::AssistantDelta { field, delta: delta.to_string() }]
        }
        // The turn's own message: its text is authoritative, its status says how it ended.
        "message.complete" => {
            let text = payload.get("text").and_then(Value::as_str).map(str::to_string).unwrap_or_else(|| {
                streamed.lock().map(|held| held.clone()).unwrap_or_default()
            });
            let status = payload.get("status").and_then(Value::as_str).unwrap_or("complete");
            let error = payload.get("error").and_then(Value::as_str).map(str::to_string);
            if let Ok(mut held) = streamed.lock() {
                held.clear();
            }
            let mut events = Vec::new();
            if !text.is_empty() || error.is_some() {
                events.push(HarnessEvent::AssistantEnd {
                    text,
                    thinking: String::new(),
                    error: error.clone(),
                    usage: None,
                });
            }
            if status == "error" {
                if let Some(error) = error {
                    events.push(HarnessEvent::Notice { level: NoticeLevel::Error, text: error });
                }
            }
            events
        }
        "tool.start" => {
            let id = payload.get("tool_id").and_then(Value::as_str).unwrap_or("tool").to_string();
            let name = payload.get("name").and_then(Value::as_str).unwrap_or("tool").to_string();
            let args = payload.get("args").cloned().unwrap_or_else(|| serde_json::json!({}));
            vec![HarnessEvent::ToolStart { tool_call_id: id, name, args }]
        }
        "tool.complete" => {
            let id = payload.get("tool_id").and_then(Value::as_str).unwrap_or("tool").to_string();
            let output = payload
                .get("result")
                .and_then(Value::as_str)
                .or_else(|| payload.get("summary").and_then(Value::as_str))
                .unwrap_or("")
                .to_string();
            let is_error = payload.get("error").map(|error| !error.is_null()).unwrap_or(false);
            vec![HarnessEvent::ToolEnd { tool_call_id: id, output, is_error, details: None }]
        }
        // The status line: `running: false` is the only settle this gateway says.
        "session.info" => {
            if payload.get("running").and_then(Value::as_bool) == Some(false) {
                return vec![HarnessEvent::Settled];
            }
            Vec::new()
        }
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch() -> crate::testing::Scratch {
        crate::testing::Scratch::new("hermes")
    }

    #[test]
    fn the_event_vocabulary_folds_to_awui_s_events() {
        let streamed = Arc::new(Mutex::new(String::new()));
        let start = fold_event(&serde_json::json!({ "type": "message.start" }), &streamed);
        assert_eq!(start, vec![HarnessEvent::AssistantStart { model: None }]);

        let delta = fold_event(
            &serde_json::json!({ "type": "message.delta", "payload": { "text": "Hi" } }),
            &streamed,
        );
        assert_eq!(delta, vec![HarnessEvent::AssistantDelta { field: DeltaField::Text, delta: "Hi".to_string() }]);

        let thought = fold_event(
            &serde_json::json!({ "type": "thinking.delta", "payload": { "text": "hm" } }),
            &streamed,
        );
        assert_eq!(thought, vec![HarnessEvent::AssistantDelta { field: DeltaField::Thinking, delta: "hm".to_string() }]);

        let done = fold_event(
            &serde_json::json!({ "type": "message.complete", "payload": { "text": "Hi there", "status": "complete" } }),
            &streamed,
        );
        assert_eq!(
            done,
            vec![HarnessEvent::AssistantEnd { text: "Hi there".to_string(), thinking: String::new(), error: None, usage: None }]
        );

        let tool = fold_event(
            &serde_json::json!({ "type": "tool.start", "payload": { "tool_id": "t1", "name": "read", "args": { "path": "a.ts" } } }),
            &streamed,
        );
        assert_eq!(
            tool,
            vec![HarnessEvent::ToolStart {
                tool_call_id: "t1".to_string(),
                name: "read".to_string(),
                args: serde_json::json!({ "path": "a.ts" }),
            }]
        );
        let ended = fold_event(
            &serde_json::json!({ "type": "tool.complete", "payload": { "tool_id": "t1", "result": "file txt" } }),
            &streamed,
        );
        assert_eq!(
            ended,
            vec![HarnessEvent::ToolEnd {
                tool_call_id: "t1".to_string(),
                output: "file txt".to_string(),
                is_error: false,
                details: None,
            }]
        );

        // The settle is the status line, not the message.
        assert!(fold_event(&serde_json::json!({ "type": "session.info", "payload": { "running": true } }), &streamed).is_empty());
        assert_eq!(
            fold_event(&serde_json::json!({ "type": "session.info", "payload": { "running": false } }), &streamed),
            vec![HarnessEvent::Settled]
        );
    }
    #[tokio::test]
    async fn the_saved_launcher_does_not_receive_the_python_module_flag() {
        use std::os::unix::fs::PermissionsExt;
        let scratch = scratch();
        let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/fake-hermes.mjs");
        if !fixture.exists() { return; }
        let capture = scratch.path.join("hermes-launcher.mjs");
        std::fs::copy(&fixture, &capture).unwrap();
        std::fs::set_permissions(&capture, std::fs::Permissions::from_mode(0o700)).unwrap();
        let state = scratch.path.join("state.json");
        let launch = awui_core::user_config::LaunchSetting {
            command: Some(capture.to_string_lossy().to_string()),
            args: vec!["forbidden".to_string()],
            env: awui_core::user_config::EnvMap(vec![("FAKE_HERMES_STATE".to_string(), state.to_string_lossy().to_string())]),
        };
        let mut adapter = HermesAdapter::with_launch(Some(&launch));
        // Hermes takes no launch env; this fixture's recorder is configured as it is elsewhere.
        adapter.env = launch.env.clone();
        let (chat, mut events) = adapter.open(None,&scratch.path,Default::default());
        let deadline = std::time::Duration::from_secs(5);
        tokio::time::timeout(deadline, async {
            while let Some(event) = events.recv().await {
                if matches!(event, HarnessEvent::Session { .. }) { break; }
            }
        }).await.expect("launcher did not create a session");
        let parsed: Value = serde_json::from_str(&std::fs::read_to_string(&state).unwrap()).unwrap();
        let args = &parsed["spawns"][0]["args"];
        assert!(args.as_array().unwrap().is_empty(), "a saved launcher never gets Python's or config's arguments: {args}");
        chat.stop();
    }


    /// The stand-in the reference's own tests use, driven through the registry.
    #[tokio::test]
    async fn the_scripted_gateway_answers_a_turn_through_the_chat() {
        use crate::chats::Chats;
        let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/fake-hermes.mjs");
        if !fixture.exists() {
            eprintln!("skipping: the Hermes stand-in is not in this checkout");
            return;
        }
        let scratch = crate::testing::Scratch::new("hermes");
        let adapter = HermesAdapter {
            id: "hermes".to_string(),
            display_name: "Hermes".to_string(),
            program: "node".to_string(),
            args: vec![fixture.to_string_lossy().to_string()], env: Default::default(), direct: true,
        };
        let chats = Chats::new();
        let chat = chats.create(&adapter, awui_core::workspaces::WorkspaceInfo {
            id: "w".to_string(),
            path: scratch.path.to_string_lossy().to_string(),
            name: "scratch".to_string(), direnv: None,
        });
        chat.send("hello hermes");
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
        assert!(!answer.is_empty(), "the turn delivered a message");
        assert_eq!(chat.status(), crate::chats::Status::Idle, "the status line settled it");
        assert!(
            chat.session_id().unwrap_or_default().starts_with("hermes:"),
            "the session is the gateway's: {:?}",
            chat.session_id()
        );
    }
}
