//! The Codex adapter (`codex.ts`), as far as a chat needs it.
//!
//! `codex app-server` is JSON-RPC over stdio, like ACP but with its own vocabulary: `initialize`,
//! `thread/start`, then a `turn/start` per prompt whose progress arrives as notifications
//! (`turn/started`, `item/started`, `item/agentMessage/delta`, `item/completed`,
//! `turn/completed`).
//!
//! **Ported:** the handshake and thread, one turn and its settle, streamed assistant text, and
//! command executions as tool items with their output and exit code.
//! **Not ported, named rather than guessed:** approvals (`item/commandExecution/requestApproval`
//! and `item/fileChange/requestApproval` are refused, so a turn that needs one fails visibly
//! rather than hanging), `request_user_input`, reasoning summaries, file changes and diffs, the
//! thread and rollout stores, resume, fork, and the queue. Every capability is declared false.

use std::sync::atomic::AtomicU64;
use std::sync::{Arc, Mutex};

use serde_json::Value;
use tokio::sync::mpsc::UnboundedSender;
use tokio::sync::Notify;

use crate::jsonrpc::{Client as RpcClient, In};
use crate::types::{
    Adapter, Capabilities, DeltaField, HarnessEvent, InteractionRequest, LiveChat, NoticeLevel, SessionRow,
};

/// The decisions a Codex approval card offers, as words a person reads.
fn decision_label(decision: &str) -> String {
    match decision {
        "accept" => "Accept".to_string(),
        "acceptForSession" => "Accept for session".to_string(),
        "decline" => "Decline".to_string(),
        "cancel" => "Cancel".to_string(),
        other => other.to_string(),
    }
}

/// The requests this chat raised and has not answered: what a chosen label maps back to.
#[derive(Default)]
struct OpenRequests {
    /// card id -> the agent's JSON-RPC id and each label's decision.
    by_request: std::collections::HashMap<String, (Value, std::collections::HashMap<String, String>)>,
}

/// One approval request as a card, and the mapping an answer needs.
fn approval_card(id: &Value, method: &str, params: &Value, open: &Arc<Mutex<OpenRequests>>) -> Option<InteractionRequest> {
    // The decisions the agent offers; an approval that names none takes the two the protocol
    // defines for it.
    let decisions: Vec<String> = params
        .get("availableDecisions")
        .and_then(Value::as_array)
        .map(|list| list.iter().filter_map(Value::as_str).map(str::to_string).collect())
        .unwrap_or_else(|| vec!["accept".to_string(), "cancel".to_string()]);
    if decisions.is_empty() {
        return None;
    }
    let mut labels = Vec::new();
    let mut by_label = std::collections::HashMap::new();
    for decision in &decisions {
        let label = decision_label(decision);
        labels.push(label.clone());
        by_label.insert(label, decision.clone());
    }
    let title = if method.contains("fileChange") { "Allow the file change?" } else { "Allow the command?" }.to_string();
    let detail = params
        .get("command")
        .and_then(Value::as_str)
        .map(str::to_string)
        .or_else(|| params.get("reason").and_then(Value::as_str).map(str::to_string))
        .unwrap_or_default();
    let request_id = format!("codex-{id}");
    if let Ok(mut held) = open.lock() {
        held.by_request.insert(request_id.clone(), (id.clone(), by_label));
    }
    Some(InteractionRequest {
        id: request_id,
        kind: "select".to_string(),
        title,
        message: (!detail.is_empty()).then(|| detail.chars().take(2000).collect()),
        options: Some(labels),
        option_details: None,
        secret: None,
        created_at: std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0),
    })
}

/// A Codex harness: its command line, and nothing else it needs.
pub struct CodexAdapter {
    pub id: String,
    pub display_name: String,
    pub program: String,
    pub args: Vec<String>,
    env: awui_core::user_config::EnvMap,
}

impl CodexAdapter {
    /// The real CLI: `codex app-server`.
    pub fn new() -> CodexAdapter {
        let program = std::env::var("CODEX_BIN").ok().filter(|bin| !bin.is_empty()).unwrap_or_else(|| "codex".to_string());
        CodexAdapter {
            id: "codex".to_string(),
            display_name: "Codex".to_string(),
            program,
            args: vec!["app-server".to_string()],
            env: Default::default(),
        }
    }

    /// `app-server` is fixed; the configured arguments follow it, as the reference's do.
    pub fn with_launch(launch: Option<&awui_core::user_config::LaunchSetting>) -> CodexAdapter {
        let mut adapter = CodexAdapter::new();
        if let Some(launch) = launch {
            if let Some(command) = &launch.command { adapter.program = command.clone(); }
            adapter.args.extend(launch.args.clone());
            adapter.env = launch.env.clone();
        }
        adapter
    }
}

impl Adapter for CodexAdapter {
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
    fn open(&self, _resume: Option<&str>, cwd: &std::path::Path, options: crate::types::OpenChat) -> (Box<dyn LiveChat>, tokio::sync::mpsc::UnboundedReceiver<HarnessEvent>) {
        let tool_env=options.tool_env.unwrap_or_default();
        let configured=crate::tool_launch::Tools::from_env(&tool_env);
        let mut args=self.args.clone();
        args.extend(crate::tool_launch::codex_args(configured.as_ref(), &crate::tool_launch::awui_program()));
        let mut env=crate::launch::child_env(&self.env.0);
        env.extend(tool_env);
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        let cwd_owned = cwd.to_string_lossy().to_string();
        match RpcClient::spawn_with_env(&self.program, &args, cwd, &env) {
            Ok((client, mut incoming)) => {
                let chat = CodexChat {
                    client: Arc::clone(&client),
                    thread: Arc::new(Mutex::new(String::new())),
                    ready: Arc::new(Notify::new()),
                    events: tx.clone(),
                    streamed: Arc::new(Mutex::new(String::new())),
                    options: Arc::new(Mutex::new(OpenRequests::default())),
                };
                let thread = Arc::clone(&chat.thread);
                let ready = Arc::clone(&chat.ready);
                let events = tx.clone();
                let client_for_task = Arc::clone(&client);
                let streamed = Arc::clone(&chat.streamed);
                // The handshake and the thread, off the caller: a route must not block on a
                // child that takes a second to boot.
                tokio::spawn(async move {
                    let hello = client_for_task
                        .call("initialize", serde_json::json!({ "clientInfo": { "name": "awui", "version": env!("CARGO_PKG_VERSION") } }))
                        .await;
                    if let Err(error) = hello {
                        let _ = events.send(HarnessEvent::Notice {
                            level: NoticeLevel::Error,
                            text: format!("Codex did not initialize: {error}"),
                        });
                        return;
                    }
                    match client_for_task.call("thread/start", serde_json::json!({ "cwd": cwd_owned })).await {
                        Ok(result) => {
                            let id = result
                                .get("thread")
                                .and_then(|thread| thread.get("id"))
                                .and_then(Value::as_str)
                                .unwrap_or_default()
                                .to_string();
                            if let Ok(mut held) = thread.lock() {
                                *held = id.clone();
                            }
                            if !id.is_empty() {
                                let _ = events.send(HarnessEvent::Session { native_id: id });
                            }
                            ready.notify_one();
                        }
                        Err(error) => {
                            let _ = events.send(HarnessEvent::Notice {
                                level: NoticeLevel::Error,
                                text: format!("Codex started no thread: {error}"),
                            });
                        }
                    }
                });
                // Notifications become events on their own task.
                let events_for_updates = tx.clone();
                let streamed_for_updates = Arc::clone(&streamed);
                let client_for_updates = Arc::clone(&client);
                let options_for_updates = Arc::clone(&chat.options);
                tokio::spawn(async move {
                    while let Some(frame) = incoming.recv().await {
                        match frame {
                            In::Notify { method, params } => {
                                if method == "turn/completed" {
                                    // The turn's own end closes the message: Codex sends deltas
                                    // and a `turn/completed`, and the chat's closing frame needs
                                    // the whole of what they streamed.
                                    let text = streamed_for_updates.lock().map(|mut held| std::mem::take(&mut *held)).unwrap_or_default();
                                    if !text.is_empty() {
                                        let _ = events_for_updates.send(HarnessEvent::AssistantEnd {
                                            text,
                                            thinking: String::new(),
                                            error: None,
                                            usage: None,
                                        });
                                    }
                                    let _ = events_for_updates.send(HarnessEvent::Settled);
                                    continue;
                                }
                                for event in fold_notification(&method, &params, &streamed_for_updates) {
                                    if events_for_updates.send(event).is_err() {
                                        return;
                                    }
                                }
                            }
                            // An approval becomes a card; anything else is refused in the
                            // protocol's own words, so the turn fails visibly rather than waiting.
                            In::Request { id, method, params } if method.ends_with("/requestApproval") => {
                                match approval_card(&id, &method, &params, &options_for_updates) {
                                    Some(request) => {
                                        if events_for_updates.send(HarnessEvent::Request(request)).is_err() {
                                            return;
                                        }
                                    }
                                    None => client_for_updates.refuse(&id, &method),
                                }
                            }
                            In::Request { id, method, .. } => client_for_updates.refuse(&id, &method),
                        }
                    }
                });
                (Box::new(chat), rx)
            }
            Err(error) => {
                let _ = tx.send(HarnessEvent::Notice {
                    level: NoticeLevel::Error,
                    text: format!("codex could not start: {error}"),
                });
                let chat = CodexChat {
                    client: crate::jsonrpc::Client::detached(),
                    thread: Arc::new(Mutex::new(String::new())),
                    ready: Arc::new(Notify::new()),
                    events: tx.clone(),
                    streamed: Arc::new(Mutex::new(String::new())),
                    options: Arc::new(Mutex::new(OpenRequests::default())),
                };
                (Box::new(chat), rx)
            }
        }
    }
}

/// One open Codex thread.
pub struct CodexChat {
    client: Arc<RpcClient>,
    thread: Arc<Mutex<String>>,
    ready: Arc<Notify>,
    events: UnboundedSender<HarnessEvent>,
    streamed: Arc<Mutex<String>>,
    /// The approvals this chat raised and has not answered.
    options: Arc<Mutex<OpenRequests>>,
}

impl LiveChat for CodexChat {
    fn native_id(&self) -> String {
        self.thread.lock().map(|id| id.clone()).unwrap_or_default()
    }
    fn prompt(&self, text: String, _source: Option<&'static str>) {
        let client = Arc::clone(&self.client);
        let ready = Arc::clone(&self.ready);
        let thread = Arc::clone(&self.thread);
        let events = self.events.clone();
        tokio::spawn(async move {
            if thread.lock().map(|id| id.is_empty()).unwrap_or(true) {
                ready.notified().await;
            }
            let id = thread.lock().map(|id| id.clone()).unwrap_or_default();
            if id.is_empty() {
                return;
            }
            let turn = client
                .call(
                    "turn/start",
                    serde_json::json!({
                        "threadId": id,
                        "input": [{ "type": "text", "text": text }],
                    }),
                )
                .await;
            // The turn's notifications carry the answer and the settle; only a refusal is said
            // here, because nothing else will arrive to say it.
            if let Err(error) = turn {
                let _ = events.send(HarnessEvent::Notice { level: NoticeLevel::Error, text: error });
                let _ = events.send(HarnessEvent::Settled);
            }
        });
    }
    fn stop(&self) {
        self.client.kill();
    }
    fn respond(&self, request_id: &str, answer: Value) {
        let opened = self.options.lock().ok().and_then(|mut held| held.by_request.remove(request_id));
        let Some((id, decisions)) = opened else { return };
        let chosen = answer.get("value").and_then(Value::as_str).and_then(|label| decisions.get(label).cloned());
        // Cancelling the card is the protocol's own "cancel": the turn stops instead of hanging.
        let decision = chosen.unwrap_or_else(|| "cancel".to_string());
        self.client.respond(&id, serde_json::json!({ "decision": decision }));
    }
}

/// One notification, in awui's words.
fn fold_notification(method: &str, params: &Value, streamed: &Arc<Mutex<String>>) -> Vec<HarnessEvent> {
    match method {
        "item/agentMessage/delta" => {
            let delta = params.get("delta").and_then(Value::as_str).unwrap_or("");
            if delta.is_empty() {
                return Vec::new();
            }
            if let Ok(mut held) = streamed.lock() {
                held.push_str(delta);
            }
            vec![HarnessEvent::AssistantDelta { field: DeltaField::Text, delta: delta.to_string() }]
        }
        "item/started" => {
            let item = params.get("item").cloned().unwrap_or(Value::Null);
            if item.get("type").and_then(Value::as_str) != Some("commandExecution") {
                return Vec::new();
            }
            let id = item.get("id").and_then(Value::as_str).unwrap_or("exec").to_string();
            let command = item.get("command").and_then(Value::as_str).unwrap_or("").to_string();
            vec![HarnessEvent::ToolStart {
                tool_call_id: id,
                name: "Bash".to_string(),
                args: serde_json::json!({ "command": command }),
            }]
        }
        "item/completed" => {
            let item = params.get("item").cloned().unwrap_or(Value::Null);
            if item.get("type").and_then(Value::as_str) != Some("commandExecution") {
                return Vec::new();
            }
            let id = item.get("id").and_then(Value::as_str).unwrap_or("exec").to_string();
            let output = item.get("aggregatedOutput").and_then(Value::as_str).unwrap_or("").to_string();
            let exit = item.get("exitCode").and_then(Value::as_i64).unwrap_or(0);
            vec![HarnessEvent::ToolEnd { tool_call_id: id, output, is_error: exit != 0, details: None }]
        }
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_notification_vocabulary_folds_to_awui_s_events() {
        let streamed = Arc::new(Mutex::new(String::new()));
        let delta = fold_notification(
            "item/agentMessage/delta",
            &serde_json::json!({ "delta": "Hello" }),
            &streamed,
        );
        assert_eq!(delta, vec![HarnessEvent::AssistantDelta { field: DeltaField::Text, delta: "Hello".to_string() }]);
        assert_eq!(streamed.lock().unwrap().as_str(), "Hello", "the whole is kept for the closing frame");

        let start = fold_notification(
            "item/started",
            &serde_json::json!({ "item": { "type": "commandExecution", "id": "exec-1", "command": "ls" } }),
            &streamed,
        );
        assert_eq!(
            start,
            vec![HarnessEvent::ToolStart {
                tool_call_id: "exec-1".to_string(),
                name: "Bash".to_string(),
                args: serde_json::json!({ "command": "ls" }),
            }]
        );

        let done = fold_notification(
            "item/completed",
            &serde_json::json!({ "item": { "type": "commandExecution", "id": "exec-1", "aggregatedOutput": "a.txt", "exitCode": 0 } }),
            &streamed,
        );
        assert_eq!(
            done,
            vec![HarnessEvent::ToolEnd {
                tool_call_id: "exec-1".to_string(),
                output: "a.txt".to_string(),
                is_error: false,
                details: None,
            }]
        );

        // An item kind this build does not read says nothing rather than something invented.
        assert!(
            fold_notification("item/started", &serde_json::json!({ "item": { "type": "reasoning" } }), &streamed).is_empty()
        );
    }

    #[test]
    fn an_approval_becomes_a_card_and_the_answer_maps_back_to_a_decision() {
        let open = Arc::new(Mutex::new(OpenRequests::default()));
        let params = serde_json::json!({
            "command": "/bin/bash -lc 'touch made.txt'",
            "availableDecisions": ["accept", "acceptForSession", "cancel"],
        });
        let card = approval_card(&serde_json::json!(1000), "item/commandExecution/requestApproval", &params, &open)
            .expect("a card");
        assert_eq!(card.title, "Allow the command?");
        assert_eq!(
            card.options,
            Some(vec!["Accept".to_string(), "Accept for session".to_string(), "Cancel".to_string()])
        );
        assert!(card.message.unwrap_or_default().contains("touch made.txt"));
        {
            // Scoped: `approval_card` takes the same lock, and one thread cannot take it twice.
            let held = open.lock().unwrap();
            let (id, decisions) = held.by_request.get(&card.id).expect("the card is remembered");
            assert_eq!(id, &serde_json::json!(1000));
            assert_eq!(decisions.get("Accept for session").map(String::as_str), Some("acceptForSession"));
        }
        // An approval that names no decisions takes the protocol's two.
        let default_card = approval_card(&serde_json::json!(7), "item/fileChange/requestApproval", &serde_json::json!({}), &open)
            .expect("a card");
        assert_eq!(default_card.title, "Allow the file change?");
        assert_eq!(default_card.options, Some(vec!["Accept".to_string(), "Cancel".to_string()]));
    }

    /// The real wire: the scripted app server, driven through the transport and the registry.
    #[tokio::test]
    async fn the_scripted_app_server_answers_a_turn_through_the_chat() {
        use crate::chats::Chats;
        let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/fake-codex.mjs");
        if !fixture.exists() {
            eprintln!("skipping: the Codex fixture is not in this checkout");
            return;
        }
        let scratch = crate::testing::Scratch::new("codex");
        let dir = scratch.path.clone();
        let adapter = CodexAdapter {
            id: "codex".to_string(),
            display_name: "Codex".to_string(),
            program: "node".to_string(),
            args: vec![fixture.to_string_lossy().to_string(), "app-server".to_string()], env: Default::default(),
        };
        let chats = Chats::new();
        let chat = chats.create(&adapter, awui_core::workspaces::WorkspaceInfo {
            id: "w".to_string(),
            path: dir.to_string_lossy().to_string(),
            name: "scratch".to_string(), direnv: None,
        });
        chat.send("hello there");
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
        assert!(answer.starts_with("Fake reply:"), "answer was {answer:?}");
        assert!(
            chat.session_id().unwrap_or_default().starts_with("codex:"),
            "the thread names the session: {:?}",
            chat.session_id()
        );
    }
}
