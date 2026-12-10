//! The Agent Client Protocol transport and a generic adapter (`acp-client.ts`, `acp.ts`).
//!
//! Grok, DeepSeek Harness and every agent `config.yml` defines speak the same wire: JSON-RPC over
//! stdio, a `session/new` handshake, then a `session/prompt` per turn whose progress arrives as
//! `session/update` notifications. This module is that transport once, plus the fold from the
//! protocol's update vocabulary to awui's events, so each app only supplies its command line.
//!
//! **Ported:** the handshake (`initialize`, `session/new`), one prompt turn and its settle, the
//! update vocabulary a chat draws (`user_message_chunk`, `agent_message_chunk`,
//! `agent_thought_chunk`, `tool_call`, `tool_call_update`), the 4 MiB frame bound, and the rule
//! that a frame with `method` is never a response.
//!
//! **Ported:** the handshake and a turn (above), and the agent's own permission request
//! (`session/request_permission`) as a card the person answers: its `options` are the card's
//! buttons, and the chosen `optionId` goes back on the same JSON-RPC id.
//!
//! **Not ported, named rather than guessed:** `session/load` and the resume/replay path; modes,
//! config options, available commands, plans, subagent updates, usage updates, and
//! authentication. A request for those is answered with a protocol error, so the agent can carry
//! on instead of waiting, and the adapter declares as much in its capabilities.

use std::sync::atomic::AtomicU64;
use std::sync::{Arc, Mutex};

use serde_json::Value;
use tokio::sync::mpsc::UnboundedSender;
use tokio::sync::Notify;

use crate::jsonrpc::{Client as RpcClient, In};
use crate::types::{
    Adapter, Capabilities, DeltaField, HarnessEvent, InteractionRequest, LiveChat, NoticeLevel, SessionRow,
};

/// What one request asks and what each of its options means: the card shows the names, and the
/// answer needs the agent's own `optionId` back.
#[derive(Default)]
struct OpenRequests {
    /// request id (as the card's own id) -> the JSON-RPC id and each option's id, by its name.
    by_request: std::collections::HashMap<String, (Value, std::collections::HashMap<String, String>)>,
}

/// The options this adapter offers when an agent asks for a file-edit rule it cannot honour:
/// only what the protocol can answer.
const ALLOW_ONCE: &str = "Allow once";
const DENY: &str = "Deny";

/// The protocol's text content, wherever a message carries it.
fn content_text(content: Option<&Value>) -> String {
    match content {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Array(blocks)) => blocks
            .iter()
            .map(|block| content_text(Some(block)))
            .collect::<Vec<_>>()
            .join(""),
        Some(block @ Value::Object(_)) => {
            // A content block wraps its payload: `{type:"content", content:{type:"text", text}}`.
            // A tool's result arrives that way, and reading only the outer object saw nothing.
            let kind = block.get("type").and_then(Value::as_str).unwrap_or("");
            if kind == "content" {
                return content_text(block.get("content"));
            }
            if kind == "text" {
                return block.get("text").and_then(Value::as_str).unwrap_or("").to_string();
            }
            String::new()
        }
        _ => String::new(),
    }
}

/// What one `session/update` says, in awui's words.
fn fold_update(update: &Value) -> Vec<HarnessEvent> {
    let kind = update.get("sessionUpdate").and_then(Value::as_str).unwrap_or("");
    match kind {
        "user_message_chunk" => {
            let text = content_text(update.get("content"));
            if text.is_empty() {
                return Vec::new();
            }
            vec![HarnessEvent::UserMessage { text, image_count: None, images: Vec::new(), source: None, interjected: false }]
        }
        "agent_message_chunk" => {
            let delta = content_text(update.get("content"));
            if delta.is_empty() {
                return Vec::new();
            }
            vec![HarnessEvent::AssistantDelta { field: DeltaField::Text, delta }]
        }
        "agent_thought_chunk" => {
            let delta = content_text(update.get("content"));
            if delta.is_empty() {
                return Vec::new();
            }
            vec![HarnessEvent::AssistantDelta { field: DeltaField::Thinking, delta }]
        }
        "tool_call" => {
            let tool_call_id = update.get("toolCallId").and_then(Value::as_str).unwrap_or("tool").to_string();
            let name = update
                .get("title")
                .and_then(Value::as_str)
                .or_else(|| update.get("kind").and_then(Value::as_str))
                .unwrap_or("tool")
                .to_string();
            let args = update.get("rawInput").cloned().unwrap_or_else(|| serde_json::json!({}));
            vec![HarnessEvent::ToolStart { tool_call_id, name, args }]
        }
        "tool_call_update" => {
            let tool_call_id = update.get("toolCallId").and_then(Value::as_str).unwrap_or("tool").to_string();
            let status = update.get("status").and_then(Value::as_str).unwrap_or("");
            if status != "completed" && status != "failed" {
                // A progress frame: what it adds is its own text, often nothing.
                let output = content_text(update.get("content"));
                return if output.is_empty() {
                    Vec::new()
                } else {
                    vec![HarnessEvent::ToolUpdate { tool_call_id, output, details: None }]
                };
            }
            let output = {
                let text = content_text(update.get("content"));
                if text.is_empty() {
                    update.get("rawOutput").and_then(Value::as_str).unwrap_or("").to_string()
                } else {
                    text
                }
            };
            vec![HarnessEvent::ToolEnd {
                tool_call_id,
                output,
                is_error: status == "failed",
                details: None,
            }]
        }
        _ => Vec::new(),
    }
}

/// The card one `session/request_permission` becomes: a select whose options are the agent's.
///
/// An agent that offers no options gets no card — there would be nothing to press — and is
/// answered as cancelled, which the protocol defines for exactly that.
fn permission_request(id: &Value, params: &Value, open: &Arc<Mutex<OpenRequests>>) -> Option<InteractionRequest> {
    let options = params.get("options").and_then(Value::as_array)?;
    let mut labels = Vec::new();
    let mut ids = std::collections::HashMap::new();
    for option in options {
        let name = option.get("name").and_then(Value::as_str)?;
        let option_id = option.get("optionId").and_then(Value::as_str)?;
        labels.push(name.to_string());
        ids.insert(name.to_string(), option_id.to_string());
    }
    if labels.is_empty() {
        return None;
    }
    let tool = params.get("toolCall").cloned().unwrap_or(Value::Null);
    let name = tool.get("title").and_then(Value::as_str).unwrap_or("a tool");
    let detail = tool
        .get("rawInput")
        .map(|input| serde_json::to_string(input).unwrap_or_default())
        .unwrap_or_default();
    let request_id = format!("acp-{id}");
    if let Ok(mut held) = open.lock() {
        held.by_request.insert(request_id.clone(), (id.clone(), ids));
    }
    Some(InteractionRequest {
        id: request_id,
        kind: "select".to_string(),
        title: format!("Allow {name}?"),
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

/// A harness that speaks ACP, named by its command line.
pub struct AcpAdapter {
    pub id: String,
    pub display_name: String,
    pub program: String,
    pub args: Vec<String>,
    /// Variables the app needs set for a chat child (`GROK_DISABLE_AUTOUPDATER=1`), never the
    /// server's own `AWUI_*`: those belong to this process, not to the agent it starts.
    pub env: Vec<(String, String)>,
}

impl Adapter for AcpAdapter {
    fn id(&self) -> &str {
        &self.id
    }
    fn display_name(&self) -> &str {
        &self.display_name
    }
    fn capabilities(&self) -> Capabilities {
        // A prompt, a streamed answer, tool calls and a settle — and nothing else. Every flag
        // false, deliberately: a client that drew a fork button or a model picker here would
        // offer an action this build cannot perform.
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
    /// ACP replays a loaded session before it answers, so the record arrives as events.
    fn replays_on_open(&self) -> bool {
        true
    }
    fn open(&self, resume: Option<&str>, cwd: &std::path::Path, options: crate::types::OpenChat) -> (Box<dyn LiveChat>, tokio::sync::mpsc::UnboundedReceiver<HarnessEvent>) {
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        let env=options.tool_env.unwrap_or_default();
        let mut env_native=crate::launch::child_env(&self.env);
        env_native.extend(env);
        let configured=crate::tool_launch::Tools::from_env(&env_native);
        let cwd_owned = cwd.to_string_lossy().to_string();
        let resume_owned = resume.map(str::to_string);
        match RpcClient::spawn_with_env(&self.program, &self.args, cwd, &env_native) {
            Ok((client, mut updates)) => {
                let chat = AcpChat {
                    client: Arc::clone(&client),
                    native_id: Arc::new(Mutex::new(String::new())),
                    ready: Arc::new(Notify::new()),
                    events: tx.clone(),
                    options: Arc::new(Mutex::new(OpenRequests::default())),
                    streamed: Arc::new(Mutex::new((String::new(), String::new()))),
                };
                let handshake = Arc::clone(&chat.native_id);
                let ready = Arc::clone(&chat.ready);
                let streamed_for_handshake = Arc::clone(&chat.streamed);
                let events = tx.clone();
                let client_for_task = Arc::clone(&client);
                // The handshake runs once, off the caller: `open` must return before any route
                // blocks, and a prompt that arrives first waits on `ready` rather than failing.
                tokio::spawn(async move {
                    let initialized = client_for_task
                        .call("initialize", serde_json::json!({ "protocolVersion": 1, "clientCapabilities": {} }))
                        .await;
                    if let Err(error) = initialized {
                        let _ = events.send(HarnessEvent::Notice {
                            level: NoticeLevel::Error,
                            text: format!("ACP agent did not initialize: {error}"),
                        });
                        return;
                    }
                    // A named session is loaded, and the agent replays its own conversation
                    // before it answers; a new chat starts one.
                    let mcp_servers=crate::tool_launch::acp_servers(configured.as_ref(),&crate::tool_launch::awui_program());
                    let (method, params) = match resume_owned.as_deref() {
                        Some(id) => ("session/load", serde_json::json!({ "sessionId": id, "cwd": cwd_owned, "mcpServers": mcp_servers })),
                        None => ("session/new", serde_json::json!({ "cwd": cwd_owned, "mcpServers": mcp_servers })),
                    };
                    match client_for_task.call(method, params).await {
                        Ok(result) => {
                            let id = result.get("sessionId").and_then(Value::as_str).unwrap_or_default().to_string();
                            if let Ok(mut held) = handshake.lock() {
                                *held = id.clone();
                            }
                            // The agent names the session, so the chat learns its id here rather
                            // than at open: a row keyed by an empty id would never be found again.
                            if !id.is_empty() {
                                let _ = events.send(HarnessEvent::Session { native_id: id });
                            }
                        }
                        Err(error) => {
                            let _ = events.send(HarnessEvent::Notice {
                                level: NoticeLevel::Error,
                                text: format!("ACP agent started no session: {error}"),
                            });
                            return;
                        }
                    }
                    // A loaded session's replay is the same shape: chunks with no closing frame.
                    if resume_owned.is_some()
                        && let Ok(mut held) = streamed_for_handshake.lock()
                    {
                        let (text, thinking) = std::mem::take(&mut *held);
                        if !text.is_empty() || !thinking.is_empty() {
                            let _ = events.send(HarnessEvent::AssistantEnd { text, thinking, error: None, usage: None });
                        }
                    }
                    // `notify_one` keeps one permit, so a prompt that starts after the handshake
                    // is not left waiting: `notify_waiters` wakes only whoever is already queued.
                    ready.notify_one();
                });
                // Updates become events on their own task, so a slow chat never stalls the reader.
                let events_for_updates = tx.clone();
                let options = Arc::clone(&chat.options);
                let streamed = Arc::clone(&chat.streamed);
                let client_for_updates = Arc::clone(&client);
                tokio::spawn(async move {
                    while let Some(message) = updates.recv().await {
                        match message {
                            In::Notify { method, params } if method == "session/update" => {
                                let Some(update) = params.get("update").cloned() else { continue };
                                for event in fold_update(&update) {
                                    // Keep the whole message here: the chat draws the deltas, and
                                    // the closing frame this adapter writes carries their sum.
                                    if let Ok(mut held) = streamed.lock() {
                                        match &event {
                                            HarnessEvent::AssistantDelta { field: DeltaField::Text, delta } => held.0.push_str(delta),
                                            HarnessEvent::AssistantDelta { field: DeltaField::Thinking, delta } => held.1.push_str(delta),
                                            _ => {}
                                        }
                                    }
                                    if events_for_updates.send(event).is_err() {
                                        return;
                                    }
                                }
                            }
                            In::Request { id, method, params } if method == "session/request_permission" => {
                                if let Some(request) = permission_request(&id, &params, &options) {
                                    if events_for_updates.send(HarnessEvent::Request(request)).is_err() {
                                        return;
                                    }
                                }
                            }
                            In::Request { id, method, .. } => client_for_updates.refuse(&id, &method),
                            In::Notify { .. } => {}
                        }
                    }
                });
                (Box::new(chat), rx)
            }
            Err(error) => {
                let _ = tx.send(HarnessEvent::Notice {
                    level: NoticeLevel::Error,
                    text: format!("{} could not start: {error}", self.display_name),
                });
                let chat = AcpChat {
                    client: crate::jsonrpc::Client::detached(),
                    native_id: Arc::new(Mutex::new(String::new())),
                    ready: Arc::new(Notify::new()),
                    events: tx.clone(),
                    options: Arc::new(Mutex::new(OpenRequests::default())),
                    streamed: Arc::new(Mutex::new((String::new(), String::new()))),
                };
                (Box::new(chat), rx)
            }
        }
    }
}

/// One open ACP session.
pub struct AcpChat {
    client: Arc<RpcClient>,
    native_id: Arc<Mutex<String>>,
    ready: Arc<Notify>,
    events: UnboundedSender<HarnessEvent>,
    /// The requests this chat raised and has not answered: what an answer maps back to.
    options: Arc<Mutex<OpenRequests>>,
    /// The text and thinking streamed since the last message closed. ACP sends chunks and no
    /// closing frame of its own, so the adapter keeps the whole and closes it when the turn's
    /// `stopReason` arrives — the shape Claude's CLI sends in one piece.
    streamed: Arc<Mutex<(String, String)>>,
}

impl LiveChat for AcpChat {
    fn native_id(&self) -> String {
        self.native_id.lock().map(|id| id.clone()).unwrap_or_default()
    }
    fn prompt(&self, text: String, source: Option<&'static str>) {
        // The chat records the prompt itself (`Chat::send_as`), so the adapter does not: an agent
        // that echoes the prompt would otherwise show it twice, and one that does not (the
        // scripted ACP agent) would show the chat's own row plus nothing.
        let _ = source;
        let client = Arc::clone(&self.client);
        let ready = Arc::clone(&self.ready);
        let session = Arc::clone(&self.native_id);
        let events = self.events.clone();
        let streamed = Arc::clone(&self.streamed);
        // The turn is its own task: a route answers as soon as the prompt is accepted, and the
        // updates arrive on the channel the client already drains.
        tokio::spawn(async move {
            // A prompt sent before the handshake waits for it; one sent after goes straight on.
            if session.lock().map(|id| id.is_empty()).unwrap_or(true) {
                ready.notified().await;
            }
            let id = session.lock().map(|id| id.clone()).unwrap_or_default();
            if id.is_empty() {
                return;
            }
            let turn = client
                .call(
                    "session/prompt",
                    serde_json::json!({
                        "sessionId": id,
                        "prompt": [{ "type": "text", "text": text }],
                    }),
                )
                .await;
            // Close the message before settling: the chat's closing frame replaces the item's
            // text with what it carries, so it must carry the whole of what was streamed.
            let (text, thinking) = streamed.lock().map(|mut held| std::mem::take(&mut *held)).unwrap_or_default();
            if !text.is_empty() || !thinking.is_empty() {
                let _ = events.send(HarnessEvent::AssistantEnd { text, thinking, error: None, usage: None });
            }
            // The turn's own response is what ends it — `stopReason` — not the last chunk: a run
            // stays "working" until the agent says it stopped.
            match turn {
                Ok(result) => {
                    let stop = result.get("stopReason").and_then(Value::as_str).unwrap_or("end_turn");
                    if stop != "end_turn" && stop != "cancelled" {
                        let _ = events.send(HarnessEvent::Notice {
                            level: NoticeLevel::Warning,
                            text: format!("the agent stopped: {stop}"),
                        });
                    }
                }
                Err(error) => {
                    let _ = events.send(HarnessEvent::Notice { level: NoticeLevel::Error, text: error });
                }
            }
            let _ = events.send(HarnessEvent::Settled);
        });
    }
    fn stop(&self) {
        self.client.kill();
    }
    fn respond(&self, request_id: &str, answer: Value) {
        // The card's id names an entry; the agent needs its own id and its own option id.
        let opened = self
            .options
            .lock()
            .ok()
            .and_then(|mut held| held.by_request.remove(request_id));
        let Some((id, options)) = opened else { return };
        let chosen = answer.get("value").and_then(Value::as_str).and_then(|name| options.get(name).cloned());
        let outcome = match chosen.as_deref() {
            Some(option) => serde_json::json!({ "outcome": "selected", "optionId": option }),
            None => serde_json::json!({ "outcome": "cancelled" }),
        };
        self.client.respond(&id, serde_json::json!({ "outcome": outcome }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> Option<std::path::PathBuf> {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/fake-acp.mjs");
        path.exists().then_some(path)
    }

    #[test]
    fn the_update_vocabulary_folds_to_awui_s_events() {
        let user = fold_update(&serde_json::json!({
            "sessionUpdate": "user_message_chunk",
            "content": { "type": "text", "text": "hello" }
        }));
        assert_eq!(user, vec![HarnessEvent::UserMessage { text: "hello".to_string(), image_count: None, images: Vec::new(), source: None, interjected: false }]);

        let text = fold_update(&serde_json::json!({
            "sessionUpdate": "agent_message_chunk",
            "content": { "type": "text", "text": "hi" }
        }));
        assert_eq!(text, vec![HarnessEvent::AssistantDelta { field: DeltaField::Text, delta: "hi".to_string() }]);

        let thought = fold_update(&serde_json::json!({
            "sessionUpdate": "agent_thought_chunk",
            "content": { "type": "text", "text": "hm" }
        }));
        assert_eq!(thought, vec![HarnessEvent::AssistantDelta { field: DeltaField::Thinking, delta: "hm".to_string() }]);

        let start = fold_update(&serde_json::json!({
            "sessionUpdate": "tool_call",
            "toolCallId": "t1",
            "title": "Read a file",
            "kind": "read",
            "rawInput": { "path": "a.ts" }
        }));
        assert_eq!(
            start,
            vec![HarnessEvent::ToolStart {
                tool_call_id: "t1".to_string(),
                name: "Read a file".to_string(),
                args: serde_json::json!({ "path": "a.ts" }),
            }]
        );

        let done = fold_update(&serde_json::json!({
            "sessionUpdate": "tool_call_update",
            "toolCallId": "t1",
            "status": "completed",
            "content": [{ "type": "text", "text": "file body" }]
        }));
        assert_eq!(
            done,
            vec![HarnessEvent::ToolEnd {
                tool_call_id: "t1".to_string(),
                output: "file body".to_string(),
                is_error: false,
                details: None,
            }]
        );

        // A kind this build does not read says nothing rather than something invented.
        assert!(fold_update(&serde_json::json!({ "sessionUpdate": "plan", "entries": [] })).is_empty());
    }

    #[test]
    fn a_permission_request_becomes_a_card_with_the_agents_own_options() {
        let open = Arc::new(Mutex::new(OpenRequests::default()));
        let params = serde_json::json!({
            "sessionId": "s1",
            "toolCall": { "toolCallId": "c1", "title": "Bash", "rawInput": { "command": "touch made.txt" } },
            "options": [
                { "optionId": "allow-once", "name": "Allow once", "kind": "allow_once" },
                { "optionId": "reject-once", "name": "Reject", "kind": "reject_once" }
            ]
        });
        let request = permission_request(&serde_json::json!(5), &params, &open).expect("a card");
        assert_eq!(request.kind, "select");
        assert_eq!(request.title, "Allow Bash?");
        assert_eq!(request.options, Some(vec!["Allow once".to_string(), "Reject".to_string()]));
        assert!(request.message.unwrap_or_default().contains("touch made.txt"));
        // The answer maps the card's id back to the agent's own request id and option id.
        let held = open.lock().unwrap();
        let (id, options) = held.by_request.get(&request.id).expect("the card is remembered");
        assert_eq!(id, &serde_json::json!(5));
        assert_eq!(options.get("Allow once").map(String::as_str), Some("allow-once"));
        // No options means nothing to press, so no card.
        assert!(permission_request(&serde_json::json!(6), &serde_json::json!({ "options": [] }), &open).is_none());
    }

    /// The real wire: the scripted ACP agent, driven through the transport and the fold.
    #[tokio::test]
    async fn the_scripted_agent_answers_a_prompt_through_the_transport() {
        let Some(fixture) = fixture() else {
            eprintln!("skipping: the ACP fixture is not in this checkout");
            return;
        };
        let scratch = crate::testing::Scratch::new("acp");
        let dir = scratch.path.clone();
        let (client, mut updates) = RpcClient::spawn("node", &[fixture.to_string_lossy().to_string()], &dir)
            .expect("the scripted agent must start");
        let init = client
            .call("initialize", serde_json::json!({ "protocolVersion": 1, "clientCapabilities": {} }))
            .await
            .expect("initialize answers");
        assert!(init.get("agentCapabilities").is_some(), "init was {init}");
        let session = client
            .call("session/new", serde_json::json!({ "cwd": dir.to_string_lossy(), "mcpServers": [] }))
            .await
            .expect("a session starts");
        let id = session.get("sessionId").and_then(Value::as_str).unwrap_or("").to_string();
        assert!(!id.is_empty(), "session was {session}");

        // The prompt's answer is a response; its progress is a stream of updates.
        let turn = client
            .call(
                "session/prompt",
                serde_json::json!({ "sessionId": id, "prompt": [{ "type": "text", "text": "think then tool" }] }),
            )
            .await
            .expect("the turn answers");
        assert!(turn.get("stopReason").is_some(), "turn was {turn}");

        let mut text = String::new();
        let mut tools = 0;
        while let Ok(Some(message)) = tokio::time::timeout(std::time::Duration::from_millis(200), updates.recv()).await {
            let In::Notify { method, params } = message else { continue };
            if method != "session/update" {
                continue;
            }
            let Some(update) = params.get("update").cloned() else { continue };
            for event in fold_update(&update) {
                match event {
                    HarnessEvent::AssistantDelta { field: DeltaField::Text, delta } => text.push_str(&delta),
                    HarnessEvent::ToolStart { .. } => tools += 1,
                    _ => {}
                }
            }
        }
        // The stand-in's own words, and the call it made on the way: one prompt produced both.
        assert_eq!(text, "acp says ok", "streamed text was {text:?}");
        assert!(tools > 0, "a call was reported");
    }
}
