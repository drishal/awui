//! The Claude Code adapter's dialect (`src/server/harness/claude.ts`).
//!
//! Claude Code in print mode speaks JSON lines on stdout: a `system`/`init` frame names the
//! session, `stream_event` frames carry Anthropic's own streaming events, and a `result` frame
//! ends the turn. This module is the part of the adapter that never touches the filesystem: the
//! argv, the frame-to-`HarnessEvent` mapping, and a child reader on stdio.
//!
//! **What is ported:** the argv, `system`/`init` and its session id, the streaming events
//! (`message_start`, `content_block_delta`, `message_delta`, `message_stop`), the `assistant`
//! frame's final text and cache usage, `result` as settled, `compact_boundary`, `api_retry`, and
//! the thinking deltas. **What is not:** tool calls (`tool_use` blocks and their `user` results),
//! the CLI's `control_request` approvals, session files, forking and handoff, and registration
//! with `Chats` — which is still typed against the fake adapter, so nothing here can be reached
//! from a route yet. Each is named so a later slice has a checklist rather than a guess.

use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::sync::Mutex;

use serde_json::Value;

use crate::types::{
    Adapter, Capabilities, DeltaField, HarnessEvent, InteractionRequest, LiveChat, NoticeLevel, StepUsage,
};

/// Where this machine's Claude Code keeps its sessions: `$CLAUDE_CONFIG_DIR/projects`, else
/// `~/.claude/projects`.
pub fn projects_root() -> Option<std::path::PathBuf> {
    std::env::var("CLAUDE_CONFIG_DIR")
        .ok()
        .filter(|dir| !dir.is_empty())
        .map(|dir| std::path::PathBuf::from(dir).join("projects"))
        .or_else(|| std::env::var("HOME").ok().map(|home| std::path::PathBuf::from(home).join(".claude/projects")))
}
/// The configured account wins for this adapter's reads, not only for its spawned children.
fn projects_root_with(own: &awui_core::user_config::EnvMap) -> Option<std::path::PathBuf> {
    own.0.iter().find(|(name, _)| name == "CLAUDE_CONFIG_DIR").map(|(_, dir)| std::path::PathBuf::from(dir).join("projects")).or_else(projects_root)
}

/// The Claude Code adapter, as far as a chat can use it: it spawns the CLI (or a stand-in that
/// speaks its protocol) and hands its frames to the registry.
///
/// `program` and `argv` are what a real install puts on disk; a test passes `node` and the
/// fixture, which is why they are fields rather than constants.
pub struct ClaudeAdapter {
    pub id: String,
    pub display_name: String,
    /// The executable: `claude` on a real install, `node` in a test that runs the scripted CLI.
    pub program: String,
    /// What goes before the per-chat arguments (a script path, for that test).
    pub prefix: Vec<String>,
    env: awui_core::user_config::EnvMap,
    meta_cache: Mutex<crate::jsonl::FoldStore<crate::claude_sessions::ClaudeMetaFold>>,
}

impl ClaudeAdapter {
    /// An adapter that runs the real CLI.
    pub fn new() -> ClaudeAdapter {
        ClaudeAdapter {
            id: "claude".to_string(),
            display_name: "Claude Code".to_string(),
            program: "claude".to_string(),
            prefix: Vec::new(),
            env: Default::default(),
            meta_cache: Mutex::new(crate::jsonl::FoldStore::from_environment("claude-meta", crate::claude_sessions::META_FOLD_SHAPE)),
        }
    }
    /// Keep the fixture's prefix at the front; configured arguments precede the per-chat protocol arguments.
    pub fn with_launch(launch: Option<&awui_core::user_config::LaunchSetting>) -> ClaudeAdapter {
        let mut adapter = ClaudeAdapter::new();
        if let Some(launch) = launch {
            if let Some(command) = &launch.command { adapter.program = command.clone(); }
            adapter.prefix.extend(launch.args.clone());
            adapter.env = launch.env.clone();
        }
        adapter
    }
}

impl Adapter for ClaudeAdapter {
    fn id(&self) -> &str {
        &self.id
    }
    fn display_name(&self) -> &str {
        &self.display_name
    }
    fn capabilities(&self) -> Capabilities {
        // Everything false, deliberately: this build reads a prompt, an answer and a settle.
        // Thinking levels, compaction, approvals, fork, branches, rename, model choice and
        // handoff are all unported, and a client that drew those controls would offer actions
        // that do nothing. The set grows as each one is ported, not before.
        Capabilities {
            supports_steer: false,
            supports_follow_up: false,
            supports_thinking_level: false,
            supports_compact: false,
            supports_extensions: false,
            // Approvals are ported (a `can_use_tool` request and its answer); forms, questions
            // and editor cards are not, so this adapter never raises them.
            supports_interactive_requests: true,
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
    fn bind_state_dir(&self, dir: &std::path::Path) {
        if let Ok(mut cache) = self.meta_cache.lock() { cache.bind(dir); }
    }
    /// Claude Code keeps its sessions under `$CLAUDE_CONFIG_DIR/projects`, else `~/.claude/projects`.
    fn recent_sessions(&self, roots: &[std::path::PathBuf], limit: usize) -> Vec<crate::types::SessionRow> {
        let Some(root) = projects_root_with(&self.env) else { return Vec::new() };
        let Ok(mut cache) = self.meta_cache.lock() else { return Vec::new() };
        crate::claude_sessions::list_recent_sessions(&mut cache, &root, roots, limit)
            .into_iter()
            .map(|session| crate::types::SessionRow {
                native_id: session.id,
                title: session.title,
                cwd: session.cwd,
                updated_at: session.updated_at,
            })
            .collect()
    }
    /// The session's own file, folded into items.
    fn history(&self, cwd: &std::path::Path, native_id: &str) -> Vec<Value> {
        let Some(root) = projects_root_with(&self.env) else { return Vec::new() };
        // The store's folder for a cwd; a session that ran elsewhere is not this folder's.
        let file = root
            .join(crate::claude_sessions::project_dir_name(&cwd.to_string_lossy()))
            .join(format!("{native_id}.jsonl"));
        crate::claude_sessions::session_items_file(&file).unwrap_or_default()
    }
    fn open(
        &self,
        resume: Option<&str>,
        cwd: &std::path::Path,
        options: crate::types::OpenChat,
    ) -> (Box<dyn LiveChat>, tokio::sync::mpsc::UnboundedReceiver<HarnessEvent>) {
        let credentials=options.tool_env.clone().unwrap_or_default();
        let configured = crate::tool_launch::Tools::from_env(&credentials);
        let mut env=crate::launch::child_env(&self.env.0);
        for (key,value) in credentials.iter().cloned() {
            if matches!(key.as_str(),"AWUI_RENDER_TOKEN"|"AWUI_RENDER_URL"|"AWUI_ORCH_TOKEN"|"AWUI_ORCH_URL"|"AWUI_ORCH_TOOLS_FILE") {env.push((key,value));}
        }
        // A resumed session keeps the CLI's own id; a new one is named here so the chat has an
        // id before the first frame, exactly as the reference does with `--session-id`.
        let session = resume.map(str::to_string).unwrap_or_else(crate::chats::uuid_v4);
        let mut argv = self.prefix.clone();
        if resume.is_some() {
            argv.extend(["--resume".to_string(), session.clone()]);
        } else {
            argv.extend(args(&session, "default"));
        }
        argv.extend(crate::tool_launch::claude_args(configured.as_ref(), &crate::tool_launch::awui_program()));
        // A parent Claude session's markers are not this child's identity. Own variables still win.
        env.retain(|(name, _)| !matches!(name.as_str(), "CLAUDECODE" | "CLAUDE_CODE_ENTRYPOINT"));
        env.push(("CLAUDE_CODE_ENTRYPOINT".to_string(), "awui".to_string()));
        if !env.iter().any(|(name, value)| name == "ENABLE_TOOL_SEARCH" && !value.trim().is_empty()) {
            env.push(("ENABLE_TOOL_SEARCH".to_string(), "true".to_string()));
        }
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        match ClaudeChild::spawn_with_env(&self.program, &argv, cwd, &env) {
            Ok(child) => {
                let (io, lines) = child.split();
                let events = tx.clone();
                // The list a `TodoWrite` call states, shared with the chat so its snapshot can
                // carry it: read off the same frames the events come from.
                let todos: std::sync::Arc<Mutex<Vec<crate::types::TodoItem>>> =
                    std::sync::Arc::new(Mutex::new(Vec::new()));
                let todos_in_reader = std::sync::Arc::clone(&todos);
                // The CLI's frames on one thread: it blocks on the child's stdout while the
                // chat stays free to write a prompt and answer routes.
                std::thread::spawn(move || {
                    let mut reader = Reader::new();
                    for line in lines {
                        if let Some(list) = todo_list_of(&line) {
                            if let Ok(mut held) = todos_in_reader.lock() {
                                *held = list;
                            }
                        }
                        for event in reader.on_line(&line) {
                            if events.send(event).is_err() {
                                return;
                            }
                        }
                    }
                });
                let chat = ClaudeChat { native_id: session, io: std::sync::Arc::new(Mutex::new(Some(io))), todos };
                (Box::new(chat), rx)
            }
            Err(error) => {
                // A harness that cannot start is a reason, not a silent chat: the registry still
                // gets a chat, and it says why on its first event.
                let _ = tx.send(HarnessEvent::Notice {
                    level: NoticeLevel::Error,
                    text: format!("claude could not start: {error}"),
                });
                let chat = ClaudeChat { native_id: session, io: std::sync::Arc::new(Mutex::new(None)), todos: std::sync::Arc::new(Mutex::new(Vec::new())) };
                (Box::new(chat), rx)
            }
        }
    }
}

/// One open CLI child.
pub struct ClaudeChat {
    native_id: String,
    io: std::sync::Arc<Mutex<Option<ClaudeIo>>>,
    /// The list the last `TodoWrite` call stated (`TodoWrite`'s own `todos`).
    todos: std::sync::Arc<Mutex<Vec<crate::types::TodoItem>>>,
}

impl LiveChat for ClaudeChat {
    fn todos(&self) -> Vec<crate::types::TodoItem> {
        self.todos.lock().map(|held| held.clone()).unwrap_or_default()
    }
    fn native_id(&self) -> String {
        self.native_id.clone()
    }
    fn prompt(&self, text: String, _source: Option<&'static str>) {
        if let Ok(mut guard) = self.io.lock() {
            if let Some(io) = guard.as_mut() {
                let _ = io.send(&text);
            }
        }
    }
    fn stop(&self) {
        if let Ok(mut guard) = self.io.lock() {
            if let Some(io) = guard.as_mut() {
                io.kill();
            }
        }
    }
    fn respond(&self, request_id: &str, answer: Value) {
        if let Ok(mut guard) = self.io.lock() {
            if let Some(io) = guard.as_mut() {
                let _ = io.respond(request_id, &answer);
            }
        }
    }
}

/// The argv for one print-mode child.
///
/// `--verbose` is not decoration: the CLI refuses `--output-format stream-json` without it in
/// print mode, and `--input-format stream-json` is what makes a second prompt possible on the
/// same process instead of one child per turn.
pub fn args(session_id: &str, permission_mode: &str) -> Vec<String> {
    vec![
        "-p".to_string(),
        "--input-format".to_string(),
        "stream-json".to_string(),
        "--output-format".to_string(),
        "stream-json".to_string(),
        "--verbose".to_string(),
        "--session-id".to_string(),
        session_id.to_string(),
        "--permission-mode".to_string(),
        permission_mode.to_string(),
    ]
}

/// One line of the CLI's stdout as awui's events.
///
/// Stateful because the CLI reports a model call across frames: the text arrives as deltas, the
/// counts arrive at the start and the end, and only the end frame knows both. Nothing is emitted
/// for a frame this build does not read yet — a silent gap is honest, an invented event is not.
#[derive(Default)]
pub struct Reader {
    step: Option<Step>,
}

struct Step {
    text: String,
    thinking: String,
    start: Value,
    end: Value,
    /// The calls this step made, reported after its answer — the order the UI folds them in.
    tools: Vec<(String, String, Value)>,
}

impl Reader {
    pub fn new() -> Reader {
        Reader::default()
    }

    pub fn on_line(&mut self, line: &str) -> Vec<HarnessEvent> {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            return Vec::new();
        }
        match serde_json::from_str::<Value>(trimmed) {
            Ok(frame) => self.on_frame(&frame),
            Err(_) => Vec::new(),
        }
    }

    pub fn on_frame(&mut self, frame: &Value) -> Vec<HarnessEvent> {
        // A subagent's work streams with a parent tool id; only its own tool call shows, which
        // is the rule the reference states before it looks at the frame's type.
        if frame.get("parent_tool_use_id").and_then(Value::as_str).is_some() {
            return Vec::new();
        }
        match frame.get("type").and_then(Value::as_str).unwrap_or("") {
            "system" => self.on_system(frame),
            "stream_event" => match frame.get("event") {
                Some(event) => self.on_stream_event(event),
                None => Vec::new(),
            },
            "assistant" => self.on_assistant(frame),
            "user" => on_user(frame),
            "control_request" => on_control_request(frame),
            "result" => self.on_result(frame),
            _ => Vec::new(),
        }
    }

    /// The turn's end: whatever call was still open closes first, then the chat settles. The
    /// reference does the same (`onResult` calls `endStep`), and skipping it is why a turn whose
    /// only call followed its answer showed no tool at all — the call sat on an open step.
    fn on_result(&mut self, frame: &Value) -> Vec<HarnessEvent> {
        let mut events = self.end_step();
        if frame.get("is_error").and_then(Value::as_bool) == Some(true) {
            let errors = frame
                .get("errors")
                .and_then(Value::as_array)
                .map(|errors| errors.iter().filter_map(Value::as_str).collect::<Vec<_>>().join("; "))
                .unwrap_or_default();
            let text = if errors.is_empty() {
                frame
                    .get("result")
                    .and_then(Value::as_str)
                    .map(str::to_string)
                    .unwrap_or_else(|| "Claude Code stopped".to_string())
            } else {
                errors
            };
            events.push(HarnessEvent::Notice { level: NoticeLevel::Error, text });
        }
        events.push(HarnessEvent::Settled);
        events
    }

    fn on_system(&mut self, frame: &Value) -> Vec<HarnessEvent> {
        match frame.get("subtype").and_then(Value::as_str).unwrap_or("") {
            "init" => match frame.get("session_id").and_then(Value::as_str) {
                Some(id) => vec![HarnessEvent::Session { native_id: id.to_string() }],
                None => Vec::new(),
            },
            // The reference also emits `compacting: false` here; this port's event union has no
            // such event yet (the reducer only knows a tool call that compacted), so the notice
            // is what a chat can say today.
            "compact_boundary" => {
                vec![HarnessEvent::Notice { level: NoticeLevel::Info, text: "Compacted conversation".to_string() }]
            }
            "api_retry" => {
                let attempt = frame.get("attempt").and_then(Value::as_u64);
                let text = match attempt {
                    Some(attempt) => format!("Retrying the API call (attempt {attempt})"),
                    None => "Retrying the API call".to_string(),
                };
                vec![HarnessEvent::Notice { level: NoticeLevel::Warning, text }]
            }
            _ => Vec::new(),
        }
    }

    fn on_stream_event(&mut self, event: &Value) -> Vec<HarnessEvent> {
        match event.get("type").and_then(Value::as_str).unwrap_or("") {
            "message_start" => {
                let message = event.get("message").cloned().unwrap_or(Value::Null);
                let model = message.get("model").and_then(Value::as_str).map(str::to_string);
                self.step = Some(Step {
                    text: String::new(),
                    thinking: String::new(),
                    start: message.get("usage").cloned().unwrap_or(Value::Null),
                    end: Value::Null,
                    tools: Vec::new(),
                });
                vec![HarnessEvent::AssistantStart { model }]
            }
            "content_block_delta" => {
                let Some(step) = self.step.as_mut() else { return Vec::new() };
                let Some(delta) = event.get("delta") else { return Vec::new() };
                match delta.get("type").and_then(Value::as_str).unwrap_or("") {
                    "text_delta" => match delta.get("text").and_then(Value::as_str) {
                        Some(text) if !text.is_empty() => {
                            step.text.push_str(text);
                            vec![HarnessEvent::AssistantDelta { field: DeltaField::Text, delta: text.to_string() }]
                        }
                        _ => Vec::new(),
                    },
                    "thinking_delta" => match delta.get("thinking").and_then(Value::as_str) {
                        Some(thinking) if !thinking.is_empty() => {
                            step.thinking.push_str(thinking);
                            vec![HarnessEvent::AssistantDelta { field: DeltaField::Thinking, delta: thinking.to_string() }]
                        }
                        _ => Vec::new(),
                    },
                    _ => Vec::new(),
                }
            }
            "message_delta" => {
                if let (Some(step), Some(usage)) = (self.step.as_mut(), event.get("usage")) {
                    step.end = usage.clone();
                }
                Vec::new()
            }
            "message_stop" => self.end_step(),
            _ => Vec::new(),
        }
    }

    /// The `assistant` frame carries the same text the deltas did, plus usage the CLI only puts
    /// on the second one (`chained` writes it). The text is already drawn; only the counts are
    /// taken, and only when the step has not ended.
    fn on_assistant(&mut self, frame: &Value) -> Vec<HarnessEvent> {
        if let (Some(step), Some(usage)) = (self.step.as_mut(), frame.get("usage")) {
            step.end = usage.clone();
        }
        let calls = tool_uses(frame);
        let mut events = Vec::new();
        match self.step.as_mut() {
            // A call made during a model call is reported after that call's answer.
            Some(step) => step.tools.extend(calls),
            None => events.extend(calls.into_iter().map(tool_start)),
        }
        events
    }

    /// Close the model call: its answer first, then whatever the caller folds after it.
    fn end_step(&mut self) -> Vec<HarnessEvent> {
        let Some(step) = self.step.take() else { return Vec::new() };
        let count = |value: &Value, key: &str| value.get(key).and_then(Value::as_u64).unwrap_or(0);
        let usage = StepUsage {
            // Claude reports the call's price on the step it closed; absent means unpriced.
            cost: step.end.get("total_cost_usd").and_then(Value::as_f64),
            input: count(&step.start, "input_tokens"),
            cache_read: count(&step.start, "cache_read_input_tokens"),
            cache_write: count(&step.start, "cache_creation_input_tokens"),
            output: if count(&step.end, "output_tokens") > 0 {
                count(&step.end, "output_tokens")
            } else {
                count(&step.start, "output_tokens")
            },
        };
        let mut events =
            vec![HarnessEvent::AssistantEnd { text: step.text, thinking: step.thinking, error: None, usage: Some(usage) }];
        events.extend(step.tools.into_iter().map(tool_start));
        events
    }
}

/// A `user` frame: the prompt the CLI echoes back, or the result of a tool call.
///
/// Only the prompt is a user message. A `tool_result` block says what a call returned and
/// belongs on that call, which this build does not read yet — so it is dropped here rather than
/// drawn as something the person said.
fn on_user(frame: &Value) -> Vec<HarnessEvent> {
    let Some(content) = frame.get("message").and_then(|message| message.get("content")) else {
        return Vec::new();
    };
    // The CLI's tool results: one `tool_end` per block, with the frame's structured result when
    // it carries exactly one (an edit's own patch, a backgrounded command's job).
    let results: Vec<&Value> = match content {
        Value::Array(blocks) => blocks
            .iter()
            .filter(|block| block.get("type").and_then(Value::as_str) == Some("tool_result"))
            .collect(),
        _ => Vec::new(),
    };
    if !results.is_empty() {
        let structured = if results.len() == 1 { frame.get("tool_use_result").cloned() } else { None };
        return results
            .into_iter()
            .map(|block| HarnessEvent::ToolEnd {
                tool_call_id: block.get("tool_use_id").and_then(Value::as_str).unwrap_or_default().to_string(),
                output: text_of(block.get("content")),
                is_error: block.get("is_error").and_then(Value::as_bool).unwrap_or(false),
                details: structured.clone(),
            })
            .collect();
    }
    if let Some(text) = content.as_str() {
        return user_message(text, 0);
    }
    let Some(blocks) = content.as_array() else { return Vec::new() };
    let text: String = blocks
        .iter()
        .filter(|block| block.get("type").and_then(Value::as_str) == Some("text"))
        .filter_map(|block| block.get("text").and_then(Value::as_str))
        .collect::<Vec<_>>()
        .join("");
    let images = blocks.iter().filter(|block| block.get("type").and_then(Value::as_str) == Some("image")).count();
    user_message(&text, images)
}

/// The options this adapter offers for a permission request. Only the two it can honour: a
/// session-scoped rule would be written to the person's own Claude Code settings, which this
/// port does not do.
const ALLOW_ONCE: &str = "Allow once";
const DENY: &str = "Deny";

/// A `control_request` the CLI raises before a call it is not allowed to make by itself.
///
/// Only `can_use_tool` becomes a card. A hook callback, an MCP message or an elicitation is not
/// something awui registers for, and answering one wrongly would be worse than ignoring it, so
/// they produce no event and the CLI's own timeout handles them.
fn on_control_request(frame: &Value) -> Vec<HarnessEvent> {
    let Some(request_id) = frame.get("request_id").and_then(Value::as_str) else { return Vec::new() };
    let Some(request) = frame.get("request") else { return Vec::new() };
    if request.get("subtype").and_then(Value::as_str) != Some("can_use_tool") {
        return Vec::new();
    }
    let name = request
        .get("display_name")
        .and_then(Value::as_str)
        .or_else(|| request.get("tool_name").and_then(Value::as_str))
        .unwrap_or("Tool");
    let summary = request
        .get("input")
        .map(|input| serde_json::to_string(input).unwrap_or_default())
        .unwrap_or_default();
    let description = request.get("description").and_then(Value::as_str).unwrap_or("");
    let message = [description, summary.trim()]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("\n");
    vec![HarnessEvent::Request(InteractionRequest {
        id: request_id.to_string(),
        kind: "select".to_string(),
        title: format!("Allow {name}?"),
        message: if message.is_empty() { None } else { Some(message.chars().take(2000).collect()) },
        options: Some(vec![ALLOW_ONCE.to_string(), DENY.to_string()]),
        option_details: None,
        secret: None,
        created_at: std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0),
    })]
}

/// A frame's `TodoWrite` call, as the chat's list: only that tool states one, and only its own
/// `todos` array does.
fn todo_list_of(line: &str) -> Option<Vec<crate::types::TodoItem>> {
    let frame: Value = serde_json::from_str(line.trim()).ok()?;
    let blocks = frame.get("message")?.get("content")?.as_array()?;
    for block in blocks {
        if block.get("type").and_then(Value::as_str) != Some("tool_use") {
            continue;
        }
        if block.get("name").and_then(Value::as_str) != Some("TodoWrite") {
            continue;
        }
        let input = block.get("input")?;
        let list = crate::todos::normalize(input.get("todos")?);
        if !list.is_empty() {
            return Some(list);
        }
    }
    None
}

/// The `tool_use` blocks of an `assistant` frame: id, name, and the arguments the model wrote.
fn tool_uses(frame: &Value) -> Vec<(String, String, Value)> {
    let Some(blocks) = frame.get("message").and_then(|message| message.get("content")).and_then(Value::as_array) else {
        return Vec::new();
    };
    blocks
        .iter()
        .filter(|block| block.get("type").and_then(Value::as_str) == Some("tool_use"))
        .map(|block| {
            (
                block.get("id").and_then(Value::as_str).unwrap_or_default().to_string(),
                block.get("name").and_then(Value::as_str).filter(|name| !name.is_empty()).unwrap_or("tool").to_string(),
                block.get("input").cloned().unwrap_or_else(|| serde_json::json!({})),
            )
        })
        .collect()
}

fn tool_start((tool_call_id, name, args): (String, String, Value)) -> HarnessEvent {
    HarnessEvent::ToolStart { tool_call_id, name, args }
}

/// A tool result's text: a string as it stands, or the text blocks of a list joined.
fn text_of(content: Option<&Value>) -> String {
    match content {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Array(blocks)) => blocks
            .iter()
            .filter(|block| block.get("type").and_then(Value::as_str) == Some("text"))
            .filter_map(|block| block.get("text").and_then(Value::as_str))
            .collect::<Vec<_>>()
            .join(""),
        _ => String::new(),
    }
}

fn user_message(text: &str, images: usize) -> Vec<HarnessEvent> {
    if text.is_empty() && images == 0 {
        return Vec::new();
    }
    vec![HarnessEvent::UserMessage {
        text: text.to_string(),
        image_count: if images > 0 { Some(images as u32) } else { None },
        images: Vec::new(),
        source: None,
    }]
}

/// A print-mode child and the lines it writes.
///
/// The reader thread is the only thing that touches stdout; a line that is not JSON is dropped
/// rather than fatal, because the CLI prints startup noise on some platforms.
pub struct ClaudeChild {
    child: Option<Child>,
    stdin: Option<ChildStdin>,
    lines: Option<Receiver<String>>,
}

/// The two ends a chat holds: writing a prompt, and ending the child.
///
/// They are separate from the line reader on purpose. A reader that held one lock across its
/// blocking read would deadlock the first prompt — which is what the first version of this did,
/// and why the split exists.
pub struct ClaudeIo {
    child: Option<Child>,
    stdin: Option<ChildStdin>,
}

impl ClaudeIo {
    pub fn send(&mut self, text: &str) -> std::io::Result<()> {
        let Some(stdin) = self.stdin.as_mut() else {
            return Err(std::io::Error::other("the child has no stdin"));
        };
        let frame = serde_json::json!({
            "type": "user",
            "message": { "role": "user", "content": [{ "type": "text", "text": text }] },
        });
        writeln!(stdin, "{frame}")?;
        stdin.flush()
    }

    /// The CLI's answer to one of its own `control_request` frames.
    pub fn respond(&mut self, request_id: &str, answer: &Value) -> std::io::Result<()> {
        let Some(stdin) = self.stdin.as_mut() else {
            return Err(std::io::Error::other("the child has no stdin"));
        };
        let allow = answer
            .get("value")
            .and_then(Value::as_str)
            .map(|value| value == ALLOW_ONCE)
            .unwrap_or(false);
        // Denying interrupts the turn, as the reference does when a person says no: a denial
        // without an interrupt leaves the CLI waiting for a call that will never run.
        let response = if allow {
            serde_json::json!({ "behavior": "allow" })
        } else {
            serde_json::json!({ "behavior": "deny", "message": "Denied in awui", "interrupt": true })
        };
        let frame = serde_json::json!({
            "type": "control_response",
            "response": { "subtype": "success", "request_id": request_id, "response": response },
        });
        writeln!(stdin, "{frame}")?;
        stdin.flush()
    }

    pub fn kill(&mut self) {
        if let Some(child) = self.child.as_mut() {
            let _ = child.kill();
        }
    }
}

impl Drop for ClaudeIo {
    fn drop(&mut self) {
        if let Some(child) = self.child.as_mut() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl ClaudeChild {
    /// Spawn the CLI (or a stand-in that speaks its protocol) in `cwd`.
    pub fn spawn(program: &str, program_args: &[String], cwd: &std::path::Path) -> std::io::Result<ClaudeChild> {
        Self::spawn_with_env(program, program_args, cwd, &[])
    }

    /// The same child with the harness's configured variables laid over the server's inherited environment.
    pub fn spawn_with_env(program: &str, program_args: &[String], cwd: &std::path::Path, env: &[(String, String)]) -> std::io::Result<ClaudeChild> {
        let mut child = Command::new(program)
            .args(program_args)
            .current_dir(cwd)
            .env_clear()
            .envs(crate::launch::child_env(env))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let stdout = child.stdout.take();
        let stdin = child.stdin.take();
        let (tx, lines) = mpsc::channel();
        if let Some(stdout) = stdout {
            std::thread::spawn(move || {
                for line in BufReader::new(stdout).lines() {
                    let Ok(line) = line else { return };
                    if tx.send(line).is_err() {
                        return;
                    }
                }
            });
        }
        Ok(ClaudeChild { child: Some(child), stdin, lines: Some(lines) })
    }

    /// One user turn as the CLI's input frame.
    pub fn send(&mut self, text: &str) -> std::io::Result<()> {
        let Some(stdin) = self.stdin.as_mut() else {
            return Err(std::io::Error::other("the child has no stdin"));
        };
        // The frame the CLI reads for `--input-format stream-json`: a user message on a session
        // it already knows.
        let frame = serde_json::json!({
            "type": "user",
            "message": { "role": "user", "content": [{ "type": "text", "text": text }] },
        });
        writeln!(stdin, "{frame}")?;
        stdin.flush()
    }

    /// The next line the child wrote, or `None` once it closed its stdout.
    pub fn next_line(&self) -> Option<String> {
        self.lines.as_ref()?.recv().ok()
    }

    /// The chat's ends and the line reader's, apart.
    pub fn split(mut self) -> (ClaudeIo, Receiver<String>) {
        let io = ClaudeIo { child: self.child.take(), stdin: self.stdin.take() };
        let lines = self.lines.take().unwrap_or_else(|| mpsc::channel().1);
        (io, lines)
    }

    pub fn kill(&mut self) {
        if let Some(child) = self.child.as_mut() {
            let _ = child.kill();
        }
    }
}

impl Drop for ClaudeChild {
    fn drop(&mut self) {
        if let Some(child) = self.child.as_mut() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_argv_is_print_mode_with_streaming_on_both_sides() {
        let argv = args("abc", "default");
        assert_eq!(argv.first().map(String::as_str), Some("-p"));
        assert!(argv.windows(2).any(|w| w == ["--input-format", "stream-json"]));
        assert!(argv.windows(2).any(|w| w == ["--output-format", "stream-json"]));
        assert!(argv.iter().any(|a| a == "--verbose"), "print mode refuses stream-json without it");
        assert!(argv.windows(2).any(|w| w == ["--session-id", "abc"]));
    }

    #[test]
    fn an_init_frame_names_the_session_and_a_result_settles() {
        let mut reader = Reader::new();
        let events = reader.on_line(r#"{"type":"system","subtype":"init","session_id":"s-1"}"#);
        assert_eq!(events, vec![HarnessEvent::Session { native_id: "s-1".to_string() }]);
        assert_eq!(reader.on_line(r#"{"type":"result","subtype":"success"}"#), vec![HarnessEvent::Settled]);
    }

    #[test]
    fn a_model_call_streams_its_text_and_closes_with_usage() {
        let mut reader = Reader::new();
        let start = reader.on_line(
            r#"{"type":"stream_event","event":{"type":"message_start","message":{"model":"fake-opus","usage":{"input_tokens":5,"cache_read_input_tokens":2}}}}"#,
        );
        assert_eq!(start, vec![HarnessEvent::AssistantStart { model: Some("fake-opus".to_string()) }]);

        let thinking = reader.on_line(
            r#"{"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"thinking_delta","thinking":"hm"}}}"#,
        );
        assert_eq!(thinking, vec![HarnessEvent::AssistantDelta { field: DeltaField::Thinking, delta: "hm".to_string() }]);

        reader.on_line(r#"{"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"text_delta","text":"Echo"}}}"#);
        reader.on_line(r#"{"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"text_delta","text":": hi"}}}"#);
        reader.on_line(r#"{"type":"assistant","message":{"content":[{"type":"text","text":"Echo: hi"}]},"usage":{"output_tokens":4000}}"#);
        let end = reader.on_line(r#"{"type":"stream_event","event":{"type":"message_stop"}}"#);
        assert_eq!(
            end,
            vec![HarnessEvent::AssistantEnd {
                text: "Echo: hi".to_string(),
                thinking: "hm".to_string(),
                error: None,
                usage: Some(StepUsage { input: 5, cache_read: 2, cache_write: 0, output: 4000, cost: None }),
            }]
        );
    }

    #[test]
    fn a_subagents_frames_are_left_to_its_own_tool_call() {
        let mut reader = Reader::new();
        assert!(reader
            .on_line(r#"{"type":"stream_event","parent_tool_use_id":"tool-1","event":{"type":"message_start","message":{}}}"#)
            .is_empty());
        assert!(reader.step.is_none(), "a parented frame must not open a step");
    }

    #[test]
    fn junk_and_blank_lines_are_dropped_not_fatal() {
        let mut reader = Reader::new();
        assert!(reader.on_line("").is_empty());
        assert!(reader.on_line("not json at all").is_empty());
        assert!(reader.on_line(r#"{"type":"something-new"}"#).is_empty());
    }

    fn workspace(dir: &std::path::Path) -> awui_core::workspaces::WorkspaceInfo {
        awui_core::workspaces::WorkspaceInfo {
            id: "w".to_string(),
            path: dir.to_string_lossy().to_string(),
            name: "scratch".to_string(), direnv: None,
        }
    }

    /// An approval raised by the CLI, answered through the chat: the call runs only after the
    /// person says yes, and the turn settles.
    #[tokio::test]
    async fn an_approval_the_cli_raises_is_answered_through_the_chat() {
        use crate::chats::Chats;
        let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/fake-claude.mjs");
        if !fixture.exists() {
            eprintln!("skipping: {} is not in this checkout", fixture.display());
            return;
        }
        let scratch = crate::testing::Scratch::new("claude-ask");
        let dir = scratch.path.clone();
        let adapter = ClaudeAdapter {
            id: "claude".to_string(),
            display_name: "Claude Code".to_string(),
            program: "node".to_string(),
            prefix: vec![fixture.to_string_lossy().to_string()], env: Default::default(), meta_cache: Mutex::new(crate::jsonl::FoldStore::new("claude-meta", crate::claude_sessions::META_FOLD_SHAPE)),
        };
        let chats = Chats::new();
        let chat = chats.create(&adapter, workspace(&dir));
        // The stand-in's own trigger for a Bash call that needs permission.
        chat.send("ask for permission first");

        // The card: the CLI's own question, in the protocol's shape.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        let mut pending = Vec::new();
        while std::time::Instant::now() < deadline {
            pending = chat.pending_requests();
            if !pending.is_empty() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        let request = pending.first().expect("the CLI asks before it runs the command");
        let request_id = request.get("id").and_then(|id| id.as_str()).unwrap().to_string();
        assert_eq!(request.get("kind").and_then(|k| k.as_str()), Some("select"));
        assert_eq!(request.get("title").and_then(|t| t.as_str()), Some("Allow Bash?"));
        let options: Vec<&str> = request
            .get("options")
            .and_then(|o| o.as_array())
            .map(|o| o.iter().filter_map(|v| v.as_str()).collect())
            .unwrap_or_default();
        assert_eq!(options, vec!["Allow once", "Deny"]);

        let outcome = chat
            .answer(&request_id, serde_json::json!({ "kind": "select", "value": "Allow once" }), None)
            .expect("an open request takes an answer");
        // The reference words a chosen option with its quotes, and the client draws it as it stands.
        assert_eq!(outcome, "Chose \u{201c}Allow once\u{201d}");
        assert!(chat.pending_requests().is_empty(), "an answered request is no longer pending");
        // Answering twice is refused: the child has moved on.
        assert!(chat.answer(&request_id, serde_json::json!({ "kind": "select", "value": "Deny" }), None).is_err());

        // The tool ran, so the turn carried on and settled.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        let mut output = String::new();
        while std::time::Instant::now() < deadline {
            output = chat
                .items()
                .into_iter()
                .find(|item| item.get("kind").and_then(|k| k.as_str()) == Some("tool"))
                .and_then(|item| item.get("output").and_then(|o| o.as_str()).map(str::to_string))
                .unwrap_or_default();
            if !output.is_empty() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        assert_eq!(output, "made", "an allowed call runs and reports its own result");
        let item = chat
            .items()
            .into_iter()
            .find(|item| item.get("kind").and_then(|k| k.as_str()) == Some("request"))
            .expect("the card stays in the transcript");
        assert_eq!(item.get("outcome").and_then(|o| o.as_str()), Some("Chose \u{201c}Allow once\u{201d}"));
    }

    /// A `TodoWrite` call reaches the chat's list: the frames the CLI sends carry the whole list,
    /// and the snapshot reads it back through `LiveChat::todos`.
    #[tokio::test]
    async fn a_todo_write_call_states_the_chats_list() {
        use crate::chats::Chats;
        let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/fake-claude.mjs");
        if !fixture.exists() {
            eprintln!("skipping: {} is not in this checkout", fixture.display());
            return;
        }
        let scratch = crate::testing::Scratch::new("claude-todo");
        let adapter = ClaudeAdapter {
            id: "claude".to_string(),
            display_name: "Claude Code".to_string(),
            program: "node".to_string(),
            prefix: vec![fixture.to_string_lossy().to_string()], env: Default::default(), meta_cache: Mutex::new(crate::jsonl::FoldStore::new("claude-meta", crate::claude_sessions::META_FOLD_SHAPE)),
        };
        let chats = Chats::new();
        let chat = chats.create(&adapter, workspace(&scratch.path));
        chat.send("todo");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
        let mut todos: Vec<String> = Vec::new();
        while std::time::Instant::now() < deadline {
            todos = chat
                .snapshot()
                .get("todos")
                .and_then(|todos| todos.as_array())
                .map(|rows| rows.iter().filter_map(|row| row.get("text").and_then(|t| t.as_str()).map(str::to_string)).collect())
                .unwrap_or_default();
            if !todos.is_empty() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        assert!(!todos.is_empty(), "the TodoWrite call states a list the snapshot carries");
    }

    /// A turn with a tool call: the call is reported after its answer, and its result closes it.
    #[tokio::test]
    async fn a_tool_call_and_its_result_cross_the_reader() {
        use crate::chats::Chats;
        let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/fake-claude.mjs");
        if !fixture.exists() {
            eprintln!("skipping: {} is not in this checkout", fixture.display());
            return;
        }
        let scratch = crate::testing::Scratch::new("claude-tool");
        let dir = scratch.path.clone();
        let adapter = ClaudeAdapter {
            id: "claude".to_string(),
            display_name: "Claude Code".to_string(),
            program: "node".to_string(),
            prefix: vec![fixture.to_string_lossy().to_string()], env: Default::default(), meta_cache: Mutex::new(crate::jsonl::FoldStore::new("claude-meta", crate::claude_sessions::META_FOLD_SHAPE)),
        };
        let chats = Chats::new();
        let chat = chats.create(&adapter, workspace(&dir));
        chat.send("please use a tool");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        let mut tool = None;
        while std::time::Instant::now() < deadline {
            tool = chat.items().into_iter().find(|item| item.get("kind").and_then(|k| k.as_str()) == Some("tool"));
            if tool.as_ref().and_then(|item| item.get("output").and_then(|o| o.as_str())).is_some() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        let tool = tool.expect("the call is a tool item");
        assert_eq!(tool.get("name").and_then(|n| n.as_str()), Some("Read"), "item was {tool}");
        // Args are stored as the bounded JSON text a tool card shows, not as an object.
        let args = tool.get("args").and_then(|a| a.as_str()).unwrap_or("");
        assert!(args.contains("README.md"), "args were {args:?}");
        let output = tool.get("output").and_then(|o| o.as_str()).unwrap_or("");
        assert!(!output.is_empty(), "the result closed the call: {tool}");
    }

    /// The seam, proven by a second implementation: the registry opens a chat through the
    /// `Adapter` trait, the chat's events come from a real child process, and the transcript the
    /// registry builds is awui's own items — not the fake's.
    #[tokio::test]
    async fn the_registry_opens_a_real_child_through_the_trait() {
        use crate::chats::Chats;
        let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/fake-claude.mjs");
        if !fixture.exists() {
            eprintln!("skipping: {} is not in this checkout", fixture.display());
            return;
        }
        let scratch = crate::testing::Scratch::new("claude-chat");
        let dir = scratch.path.clone();
        let adapter = ClaudeAdapter {
            id: "claude".to_string(),
            display_name: "Claude Code".to_string(),
            program: "node".to_string(),
            prefix: vec![fixture.to_string_lossy().to_string()], env: Default::default(), meta_cache: Mutex::new(crate::jsonl::FoldStore::new("claude-meta", crate::claude_sessions::META_FOLD_SHAPE)),
        };
        let chats = Chats::new();
        let chat = chats.create(&adapter, workspace(&dir));
        chat.send("hello");
        // Bounded: the scripted CLI answers in well under a second.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            let settled = chat.items().iter().any(|item| item.get("text").and_then(|t| t.as_str()).map(|t| t.contains("claude says hello")).unwrap_or(false));
            if settled || std::time::Instant::now() > deadline {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        let items = chat.items();
        let user = items.iter().find(|item| item.get("kind").and_then(|k| k.as_str()) == Some("user")).expect("the prompt is a user item");
        assert_eq!(user.get("text").and_then(|t| t.as_str()), Some("hello"));
        let answer = items
            .iter()
            .find(|item| item.get("kind").and_then(|k| k.as_str()) == Some("assistant"))
            .expect("the child's answer is an assistant item");
        let text = answer.get("text").and_then(|t| t.as_str()).unwrap_or("");
        assert!(text.contains("claude says hello"), "assistant text was {text:?}");
        assert_eq!(chat.harness_id, "claude");
        // The adapter names a new session itself, as the reference does with `--session-id`, so
        // the chat has an id before its first frame.
        let session = chat.session_id().expect("a new chat names its session");
        assert!(session.starts_with("claude:"), "session was {session:?}");
        assert_eq!(session.len(), "claude:".len() + 36, "session was {session:?}");
    }

    /// The real wire: the scripted CLI the adapter tests use, driven over stdio.
    #[test]
    fn the_scripted_cli_streams_a_turn_through_this_reader() {
        let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/fake-claude.mjs");
        if !fixture.exists() {
            eprintln!("skipping: {} is not in this checkout", fixture.display());
            return;
        }
        let scratch = crate::testing::Scratch::new("claude");
        let dir = scratch.path.clone();
        let mut child = ClaudeChild::spawn(
            "node",
            &[fixture.to_string_lossy().to_string(), "-p".into(), "--input-format".into(), "stream-json".into(), "--output-format".into(), "stream-json".into(), "--verbose".into(), "--session-id".into(), "s-9".into()],
            &dir,
        )
        .expect("the scripted CLI must start");
        child.send("hello").expect("the prompt must reach it");

        let mut reader = Reader::new();
        let mut session = None;
        let mut text = String::new();
        let mut settled = false;
        let mut answer = String::new();
        // Bounded: the scripted CLI answers in well under a second, and a hang must fail the
        // test rather than block the suite.
        for _ in 0..400 {
            let Some(line) = child.next_line() else { break };
            for event in reader.on_line(&line) {
                match event {
                    HarnessEvent::Session { native_id } => session = Some(native_id),
                    HarnessEvent::AssistantDelta { field: DeltaField::Text, delta } => text.push_str(&delta),
                    HarnessEvent::AssistantEnd { text: whole, .. } => answer = whole,
                    HarnessEvent::Settled => settled = true,
                    _ => {}
                }
            }
            if settled {
                break;
            }
        }
        child.kill();
        assert_eq!(session.as_deref(), Some("s-9"), "the init frame names the session");
        assert!(text.contains("claude says hello"), "streamed text was {text:?}");
        assert_eq!(answer, text, "the end frame's text is the deltas joined");
        assert!(settled, "a result frame settles the turn");
    }
}
