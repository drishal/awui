//! The Claude Code adapter (`src/server/harness/claude.ts`).
//!
//! One `claude -p --input-format stream-json --output-format stream-json` child per live chat,
//! the stdio protocol Anthropic's Agent SDK drives. The installed CLI stays the source of truth
//! for models, login, settings, hooks, MCP servers, skills, permissions, and session files; this
//! module translates its stream and control requests, and reads its session files (never writing
//! one, except a fork's new copy).
//!
//! The CLI speaks JSON lines each way: `system` frames (init, status, compaction, retries),
//! `stream_event` frames carrying Anthropic's own streaming events, `assistant`/`user` frames,
//! `control_request`/`control_response` for host answered questions, and `result` to end a turn.
//! A subagent's frames carry `parent_tool_use_id` and are left to its own tool call.

use std::collections::{BTreeMap, HashMap};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{ChildStdin, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use serde_json::{Value, json};

use crate::stderr_tail::StderrTail;
use crate::streamed_input::StreamedInput;
use crate::types::{
    Adapter, Capabilities, DeltaField, HarnessEvent, InteractionRequest, LiveChat, NoticeLevel, OpenChat, StepUsage,
};

/// How long the initialize handshake may take (hooks and MCP servers start first).
const READY_TIMEOUT: Duration = Duration::from_secs(60);
const MODEL_CACHE: Duration = Duration::from_secs(5 * 60);
/// How long a fetched plan usage stands: each ask starts a claude child, and the plan's windows move slowly.
const USAGE_CACHE_MS: i64 = 3 * 60_000;
/// The usage probe writes no session, starts no MCP servers, and reads only project settings.
const USAGE_PROBE_ARGS: [&str; 4] = ["--no-session-persistence", "--strict-mcp-config", "--setting-sources", "project"];
/// Where this machine's Claude Code keeps its sessions: `$CLAUDE_CONFIG_DIR/projects`, else
/// `~/.claude/projects`.
pub fn projects_root() -> Option<PathBuf> {
    std::env::var("CLAUDE_CONFIG_DIR")
        .ok()
        .filter(|dir| !dir.is_empty())
        .map(|dir| PathBuf::from(dir).join("projects"))
        .or_else(|| std::env::var("HOME").ok().map(|home| PathBuf::from(home).join(".claude/projects")))
}
/// The configured account wins for this adapter's reads, not only for its spawned children.
fn config_root(own: &awui_core::user_config::EnvMap) -> Option<PathBuf> {
    own.0
        .iter()
        .find(|(name, _)| name == "CLAUDE_CONFIG_DIR")
        .map(|(_, dir)| PathBuf::from(dir).join("projects"))
        .or_else(projects_root)
}

/// The stream's protocol arguments. `--verbose` is required by print mode with stream-json, and
/// `--permission-prompt-tool stdio` is what makes the CLI ask this host instead of failing.
const STREAM_ARGS: [&str; 10] = [
    "-p",
    "--input-format",
    "stream-json",
    "--output-format",
    "stream-json",
    "--verbose",
    "--include-partial-messages",
    "--replay-user-messages",
    "--permission-prompt-tool",
    "stdio",
];
const BYPASS_FLAGS: [&str; 2] = ["--allow-dangerously-skip-permissions", "--dangerously-skip-permissions"];
const TOOL_SEARCH_TOOL: &str = "ToolSearch";
const ALLOW_ONCE: &str = "Allow once";
const ALLOW_SESSION: &str = "Allow for this session";
const DENY: &str = "Deny";

/// Claude Code's permission modes, in its own Shift+Tab order.
fn permission_mode_list() -> Vec<Value> {
    vec![
        json!({"id": "default", "label": "Ask first", "description": "Asks before edits and commands your rules do not allow", "isDefault": true}),
        json!({"id": "acceptEdits", "label": "Accept edits", "description": "Makes file edits without asking; still asks before most commands"}),
        json!({"id": "plan", "label": "Plan", "description": "Researches and plans; changes nothing"}),
        json!({"id": "auto", "label": "Auto", "description": "A safety check approves routine actions and stops risky ones"}),
        json!({"id": "dontAsk", "label": "Don't ask", "description": "Never asks: anything your rules do not allow is denied"}),
    ]
}
fn bypass_mode() -> Value {
    json!({"id": "bypassPermissions", "label": "Skip all permissions", "description": "Runs everything without asking or checking", "caution": true})
}

/// The permission arguments of one chat's child.
///
/// A read-only open is plan mode, with no bypass flag (it would let plan mode be left), and never
/// the first-listed "Ask first" mode, which still runs whatever the user's settings allow. Every
/// other child is launched able to switch to bypassPermissions, because the CLI refuses that
/// mid-run switch otherwise; a flag already in config.yml is not duplicated.
pub fn permission_args(extra: &[String], read_only: bool) -> Vec<String> {
    if read_only {
        let mut args: Vec<String> = extra.iter().filter(|arg| !BYPASS_FLAGS.contains(&arg.as_str())).cloned().collect();
        args.extend(["--permission-mode".to_string(), "plan".to_string()]);
        return args;
    }
    if extra.iter().any(|arg| BYPASS_FLAGS.contains(&arg.as_str())) {
        return extra.to_vec();
    }
    let mut args = extra.to_vec();
    args.push("--allow-dangerously-skip-permissions".to_string());
    args
}

/// The `--mcp-config`/`--allowedTools` pair for a chat with tool credentials, or nothing.
///
/// render_html is a stdio child directory of this install; the orchestration tools come over HTTP
/// and their header names the token by reference, so no credential appears in `ps`.
fn tools_mcp_args(tool_env: Option<&Vec<(String, String)>>) -> Vec<String> {
    let value = |key: &str| tool_env.into_iter().flatten().find(|(name, _)| name == key).map(|(_, value)| value.clone()).filter(|value| !value.is_empty());
    let node = std::env::var("NODE").unwrap_or_else(|_| "node".to_string());
    let mut servers = serde_json::Map::new();
    let mut allowed: Vec<String> = Vec::new();
    if let Some(script) = render_html_mcp_server() {
        if let (Some(url), Some(token)) = (value("AWUI_RENDER_URL"), value("AWUI_RENDER_TOKEN")) {
            servers.insert(
                "awui".to_string(),
                json!({"type": "stdio", "command": node, "args": [script], "env": {"AWUI_RENDER_URL": url, "AWUI_RENDER_TOKEN": token}}),
            );
            allowed.push("mcp__awui__render_html".to_string());
            allowed.push("mcp__awui__browser_action".to_string());
        }
    }
    // The orchestration tools reach the chat through the `awui mcp` stdio bridge, the one transport every harness shares.
    if let (Some(url), Some(token)) = (value("AWUI_ORCH_URL"), value("AWUI_ORCH_TOKEN")) {
        servers.insert(
            "awui-orchestrate".to_string(),
            json!({"type": "stdio", "command": crate::tool_launch::awui_program(), "args": ["mcp"], "env": {"AWUI_ORCH_TOKEN": token, "AWUI_ORCH_URL": url}}),
        );
        allowed.extend(awui_orchestrate::tools::orchestration_mcp_tool_names().into_iter().map(|name| name.to_string()));
    }
    if servers.is_empty() {
        return Vec::new();
    }
    allowed.push(TOOL_SEARCH_TOOL.to_string());
    vec!["--mcp-config".to_string(), json!({"mcpServers": servers}).to_string(), "--allowedTools".to_string(), allowed.join(",")]
}

/// The render server's script in the repository, or the binary's extracted copy.
fn render_html_mcp_server() -> Option<String> {
    if let Ok(dir) = std::env::var("AWUI_EXTENSIONS_DIR") {
        let file = PathBuf::from(dir).join("render-html-mcp.mjs");
        if file.is_file() {
            return Some(file.to_string_lossy().to_string());
        }
    }
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).parent().and_then(Path::parent)?.join("extensions/render-html-mcp.mjs");
    workspace.is_file().then(|| workspace.to_string_lossy().to_string())
}

fn str_of(value: Option<&Value>) -> String {
    value.and_then(Value::as_str).unwrap_or("").to_string()
}
fn num_of(value: Option<&Value>) -> f64 {
    value.and_then(Value::as_f64).filter(|number| number.is_finite()).unwrap_or(0.0)
}
fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}
fn is_object(value: &Value) -> bool {
    value.is_object()
}

/// A model entry as the picker reads it: key, id, display name, and this model's effort levels.
fn model_info(raw: &Value) -> Option<Value> {
    let value = raw.get("value").and_then(Value::as_str).filter(|value| !value.is_empty())?;
    let levels: Vec<String> = raw
        .get("supportedEffortLevels")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|level| level.to_string().trim_matches('"').to_string())
        .collect();
    let resolved = str_of(raw.get("resolvedModel"));
    let name = str_of(raw.get("displayName"));
    let mut info = json!({
        "key": value,
        "provider": "anthropic",
        "id": if resolved.is_empty() { value.to_string() } else { resolved },
        "name": if name.is_empty() { value.to_string() } else { name },
    });
    if raw.get("supportsEffort").and_then(Value::as_bool) == Some(true) || !levels.is_empty() {
        info["reasoning"] = json!(true);
    }
    if !levels.is_empty() {
        info["levels"] = json!(levels);
    }
    Some(info)
}

fn command_info(raw: &Value) -> Option<Value> {
    let name = raw.get("name").and_then(Value::as_str).filter(|name| !name.is_empty())?;
    let mut command = json!({ "name": name, "source": "command" });
    let description = str_of(raw.get("description"));
    if !description.is_empty() {
        command["description"] = json!(description);
    }
    let hint = str_of(raw.get("argumentHint"));
    if !hint.is_empty() {
        command["hint"] = json!(hint);
    }
    Some(command)
}

/// A short line for an approval card: the command, the file, or the input itself.
fn request_summary(input: &Value) -> String {
    for key in ["command", "file_path", "path", "url", "pattern", "notebook_path"] {
        if let Some(value) = input.get(key).and_then(Value::as_str) {
            return value.to_string();
        }
    }
    input.to_string().chars().take(400).collect()
}

fn prompt_cache_ttl(usage: &Value) -> Option<i64> {
    let creation = usage.get("cache_creation").filter(|value| is_object(value))?;
    let positive = |key: &str| creation.get(key).and_then(Value::as_f64).is_some_and(|value| value > 0.0);
    if positive("ephemeral_1h_input_tokens") {
        return Some(60 * 60_000);
    }
    if positive("ephemeral_5m_input_tokens") {
        return Some(5 * 60_000);
    }
    None
}

fn todo_items(raw: &Value) -> Vec<crate::types::TodoItem> {
    crate::todos::normalize(raw)
}

#[derive(Default)]
struct Usage {
    turns: u64,
    steps: u64,
    input: u64,
    cached_input: u64,
    cache_write: u64,
    output: u64,
    cost: f64,
}
impl Usage {
    fn value(&self, cache: Option<&(i64, i64)>) -> Value {
        let mut out = json!({
            "turns": self.turns,
            "steps": self.steps,
            "input": self.input,
            "cachedInput": self.cached_input,
            "cacheWrite": self.cache_write,
            "output": self.output,
            "cost": if self.cost > 0.0 { json!(self.cost) } else { Value::Null },
        });
        if let Some((ttl, expires)) = cache {
            out["promptCacheTtlMs"] = json!(ttl);
            out["promptCacheExpiresAt"] = json!(expires);
        }
        out
    }
}

/// The name a tool call block states.
fn tool_name(block: &Value) -> String {
    let name = str_of(block.get("name"));
    if name.is_empty() { "tool".to_string() } else { name }
}

struct Step {
    text: String,
    thinking: String,
    start: Value,
    end: Value,
    started_at: i64,
    /// Tool calls still being written, by content block: each already has its row, and what it says so far.
    writing: HashMap<u64, (String, String, StreamedInput)>,
    /// Calls whose row stands and whose whole arguments have not arrived.
    unfinished: Vec<String>,
}

/// What a call says when Claude Code dropped the reply it was being written in and asked again.
const CALL_DROPPED: &str = "Claude Code started this reply over before the call was finished, so it never ran.";

#[derive(Default)]
struct State {
    session: String,
    title: Option<String>,
    model: Option<String>,
    effort: Option<String>,
    permission_mode: String,
    models: Vec<Value>,
    auto_models: std::collections::HashSet<String>,
    commands: Vec<Value>,
    queued: Vec<(String, String, bool)>,
    step: Option<Step>,
    running: bool,
    todos: Vec<crate::types::TodoItem>,
    usage: Usage,
    cache: Option<(i64, i64, i64)>,
    withdrawn: std::collections::HashSet<String>,
    /// Background tasks still running, and those that ended (id, summary) before the agent was told.
    background: std::collections::HashSet<String>,
    ended: Vec<(String, String)>,
    calls: BTreeMap<String, (String, Value)>,
    context: Option<Value>,
    /// A question set part answered: its input, the answers so far, and the question index.
    questions: BTreeMap<String, (Value, serde_json::Map<String, Value>, usize)>,
}
impl State {
    fn config(&self) -> Value {
        json!({
            "model": self.model,
            "thinkingLevel": self.effort,
            "models": self.models,
            "thinkingLevels": self.levels(),
            "permissionMode": if self.permission_mode.is_empty() { "default" } else { &self.permission_mode },
            "permissionModes": self.permission_modes(),
        })
    }
    fn base_model(&self) -> String {
        self.model.as_deref().map(|model| model.split_once('[').map(|(head, _)| head).unwrap_or(model)).unwrap_or("").to_string()
    }
    fn levels(&self) -> Vec<String> {
        let base = self.base_model();
        self.models
            .iter()
            .find(|model| model.get("key").and_then(Value::as_str) == Some(&self.base_model()))
            .or_else(|| self.models.iter().find(|model| model.get("id").and_then(Value::as_str) == Some(&base)))
            .and_then(|model| model.get("levels").and_then(Value::as_array))
            .map(|levels| levels.iter().map(|level| str_of(Some(level))).collect())
            .unwrap_or_default()
    }
    fn permission_modes(&self) -> Vec<Value> {
        let auto = self.auto_models.contains(&self.base_model()) || self.permission_mode == "auto";
        let mut modes: Vec<Value> = permission_mode_list().into_iter().filter(|mode| mode.get("id").and_then(Value::as_str) != Some("auto") || auto).collect();
        modes.push(bypass_mode());
        if !self.permission_mode.is_empty() && !modes.iter().any(|mode| mode.get("id").and_then(Value::as_str) == Some(&self.permission_mode)) {
            modes.push(json!({"id": self.permission_mode, "label": self.permission_mode, "description": "Set by Claude Code"}));
        }
        modes
    }
    fn queue_event(&self) -> HarnessEvent {
        HarnessEvent::Queue {
            steering: self.queued.iter().filter(|(_, _, steer)| *steer).map(|(_, text, _)| text.clone()).collect(),
            follow_up: self.queued.iter().filter(|(_, _, steer)| !*steer).map(|(_, text, _)| text.clone()).collect(),
        }
    }
}

/// One child's stdio, guarded: prompts and answers write, a reader thread owns stdout.
struct Io {
    child: Option<std::sync::Arc<awui_core::process::OwnedChild>>,
    stdin: Option<ChildStdin>,
}
impl Io {
    fn write(&mut self, frame: &Value) -> std::io::Result<()> {
        let Some(stdin) = self.stdin.as_mut() else { return Err(std::io::Error::other("claude has no stdin")) };
        writeln!(stdin, "{frame}")?;
        stdin.flush()
    }
}
impl Drop for Io {
    fn drop(&mut self) {
        if let Some(child) = self.child.take() { child.terminate(); }
    }
}

/// One claude child: control requests out, everything else handed to the fold.
struct Rpc {
    io: Mutex<Option<Io>>,
    pending: Mutex<HashMap<String, Sender<Result<Value, String>>>>,
    next: AtomicU64,
    exited: AtomicBool,
    stderr: Mutex<StderrTail>,
    exit_listeners: Mutex<Vec<Arc<dyn Fn(String) + Send + Sync>>>,
    /// Retained until all callers read the exit. A receiver disconnect must not hide this failure.
    exit_message: Mutex<Option<String>>,
    /// The child's death has reached the chat: startup and the exit listener both notice it, one tells.
    death_told: Arc<AtomicBool>,
}

impl Rpc {
    fn write(&self, frame: &Value) -> Result<(), String> {
        if self.exited.load(Ordering::SeqCst) {
            return Err("claude is not running".to_string());
        }
        let mut io = self.io.lock().map_err(|_| "the child state is poisoned".to_string())?;
        io.as_mut().ok_or_else(|| "claude is not running".to_string())?.write(frame).map_err(|error| crate::types::write_problem("claude", &error))
    }

    fn request(&self, request: Value, timeout: Duration) -> Result<Value, String> {
        let id = format!("awui-{}", self.next.fetch_add(1, Ordering::SeqCst));
        let (tx, rx) = mpsc::channel();
        self.pending.lock().map_err(|_| "the pending map is poisoned".to_string())?.insert(id.clone(), tx);
        let frame = json!({ "type": "control_request", "request_id": id, "request": request });
        if let Err(error) = self.write(&frame) {
            self.pending.lock().ok().map(|mut pending| pending.remove(&id));
            return Err(error);
        }
        match rx.recv_timeout(timeout) {
            Ok(result) => result,
            Err(RecvTimeoutError::Timeout) => {
                self.pending.lock().ok().map(|mut pending| pending.remove(&id));
                Err(format!("claude did not answer {}", request.get("subtype").and_then(Value::as_str).unwrap_or("the request")))
            }
            Err(RecvTimeoutError::Disconnected) => Err(self.exit_message.lock().ok().and_then(|message| message.clone()).unwrap_or_else(|| "claude stopped before answering".to_string())),
        }
    }

    /// Answer a control request the CLI raised; a dead child has lost its request.
    fn respond(&self, request_id: &str, response: Option<Value>, error: Option<String>) {
        let frame = match error {
            Some(error) => json!({"type": "control_response", "response": {"subtype": "error", "request_id": request_id, "error": error}}),
            None => json!({"type": "control_response", "response": {"subtype": "success", "request_id": request_id, "response": response}}),
        };
        let _ = self.write(&frame);
    }

    /// What the child said last. The wait is short, so a fast refusal still names its reason while a
    /// descendant that keeps the pipe open holds nothing back.
    fn reason(&self) -> Option<String> {
        let tail = self.stderr.lock().ok()?.clone();
        tail.reason(crate::stderr_tail::GRACE)
    }

    /// A startup failure in the child's own words. The handshake can lose the race to the exit watcher
    /// ("claude is not running") and then claims the one death notice, so it carries the stderr itself.
    fn startup_failure(&self, error: String) -> String {
        match self.reason() {
            Some(reason) if !error.contains(&reason) => format!("{error}: {reason}"),
            _ => error,
        }
    }

    fn died(&self, detail: String) {
        // Read before the exit is announced: whoever sees `exited` finds the whole message soon after.
        let reason = self.reason();
        if self.exited.swap(true, Ordering::SeqCst) {
            return;
        }
        let message = match reason { Some(reason) => format!("{detail}: {reason}"), None => detail };
        if let Ok(mut exit_message) = self.exit_message.lock() { *exit_message = Some(message.clone()); }
        if let Ok(mut pending) = self.pending.lock() {
            for (_, tx) in pending.drain() {
                let _ = tx.send(Err(message.clone()));
            }
        }
        let listeners = self.exit_listeners.lock().map(|listeners| listeners.clone()).unwrap_or_default();
        for listener in listeners {
            listener(message.clone());
        }
    }

    fn kill(&self) {
        if let Ok(mut io) = self.io.lock() {
            if let Some(child) = io.as_mut().and_then(|io| io.child.take()) { child.terminate(); }
        }
    }
}

/// The frame fold's shared context: what a frame becomes and where it goes.
struct Fold {
    state: Mutex<State>,
    events: tokio::sync::mpsc::UnboundedSender<HarnessEvent>,
    compact: Mutex<Option<Arc<(Mutex<bool>, Condvar)>>>,
}
impl Fold {
    fn emit(&self, event: HarnessEvent) {
        let _ = self.events.send(event);
    }
    fn with<R>(&self, read: impl FnOnce(&State) -> R) -> R {
        read(&self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner()))
    }
    fn with_mut<R>(&self, change: impl FnOnce(&mut State) -> R) -> R {
        change(&mut self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner()))
    }
    fn note_cache(&self, usage: &Value, requested_at: i64) {
        let Some(ttl) = prompt_cache_ttl(usage) else { return };
        if let Ok(mut state) = self.state.lock()
            && state.cache.is_none_or(|(_, _, at)| requested_at >= at)
        {
            state.cache = Some((ttl, requested_at + ttl, requested_at));
        }
    }
    /// The turn's end: close the call, count usage, then settle unless a queued prompt follows.
    fn on_result(&self, frame: &Value) {
        self.end_step();
        let usage = frame.get("usage").filter(|usage| is_object(usage)).cloned().unwrap_or(Value::Null);
        let aborted = str_of(frame.get("terminal_reason")).starts_with("aborted");
        if let Ok(mut state) = self.state.lock() {
            state.usage.turns += 1;
            state.usage.input += num_of(usage.get("input_tokens")) as u64;
            state.usage.cached_input += num_of(usage.get("cache_read_input_tokens")) as u64;
            state.usage.cache_write += num_of(usage.get("cache_creation_input_tokens")) as u64;
            state.usage.output += num_of(usage.get("output_tokens")) as u64;
            state.usage.cost += num_of(frame.get("total_cost_usd"));
        }
        if frame.get("is_error").and_then(Value::as_bool) == Some(true) && !aborted {
            let errors = frame
                .get("errors")
                .and_then(Value::as_array)
                .map(|errors| errors.iter().map(|error| error.to_string().trim_matches('"').to_string()).collect::<Vec<_>>().join("; "))
                .unwrap_or_default();
            let text = if !errors.is_empty() {
                errors
            } else {
                let said = str_of(frame.get("result"));
                if said.is_empty() { format!("Claude Code stopped ({})", str_of(frame.get("subtype"))) } else { said }
            };
            self.emit(HarnessEvent::Notice { level: NoticeLevel::Error, text });
        }
        if let Some(signal) = self.compact.lock().ok().and_then(|mut signal| signal.take()) {
            let (lock, wake) = &*signal;
            if let Ok(mut done) = lock.lock() {
                *done = true;
                wake.notify_all();
            }
        }
        let queued = self.with(|state| state.queued.len());
        if queued == 0 || aborted {
            if let Ok(mut state) = self.state.lock() {
                state.running = false;
                state.step = None;
            }
            self.emit(HarnessEvent::Settled);
        }
    }

    fn on_stream_event(&self, event: &Value) {
        match str_of(event.get("type")).as_str() {
            "message_start" => {
                let message = event.get("message").cloned().unwrap_or(Value::Null);
                let model = str_of(message.get("model"));
                // A reply that never closed was dropped for this one: a call it was still writing will not come.
                let dropped = self.state.lock().ok().and_then(|mut state| state.step.take()).map(|step| step.unfinished).unwrap_or_default();
                for tool_call_id in dropped {
                    self.emit(HarnessEvent::ToolEnd { tool_call_id, output: CALL_DROPPED.to_string(), is_error: true, details: None });
                }
                if let Ok(mut state) = self.state.lock() {
                    state.step = Some(Step {
                        text: String::new(),
                        thinking: String::new(),
                        start: message.get("usage").filter(|usage| is_object(usage)).cloned().unwrap_or(Value::Null),
                        end: Value::Null,
                        started_at: now_ms(),
                        writing: HashMap::new(),
                        unfinished: Vec::new(),
                    });
                }
                self.emit(HarnessEvent::AssistantStart { model: (!model.is_empty()).then_some(model) });
            }
            "content_block_start" => {
                // A call is shown when Claude starts writing it. Its arguments can take a minute (a whole file, a long
                // script), and the frame that carries them comes only once they are complete.
                let block = event.get("content_block").unwrap_or(&Value::Null);
                let id = str_of(block.get("id"));
                if block.get("type").and_then(Value::as_str) != Some("tool_use") || id.is_empty() { return; }
                let name = tool_name(block);
                let index = event.get("index").and_then(Value::as_u64).unwrap_or(0);
                let shown = self.state.lock().is_ok_and(|mut state| state.step.as_mut().map(|step| {
                    step.writing.insert(index, (id.clone(), name.clone(), StreamedInput::default()));
                    step.unfinished.push(id.clone());
                }).is_some());
                if shown { self.start_call(id, name, json!({})); }
            }
            "content_block_delta" => {
                let delta = event.get("delta").cloned().unwrap_or(Value::Null);
                if delta.get("type").and_then(Value::as_str) == Some("input_json_delta") {
                    let index = event.get("index").and_then(Value::as_u64).unwrap_or(0);
                    let named = self.state.lock().ok().and_then(|mut state| {
                        let step = state.step.as_mut()?;
                        let (id, name, input) = step.writing.get_mut(&index)?;
                        let fields = input.push(delta.get("partial_json").and_then(Value::as_str).unwrap_or(""))?;
                        step.unfinished.contains(id).then(|| (id.clone(), name.clone(), fields))
                    });
                    if let Some((id, name, fields)) = named { self.start_call(id, name, fields); }
                    return;
                }
                let mut state = match self.state.lock() {
                    Ok(state) => state,
                    Err(_) => return,
                };
                let Some(step) = state.step.as_mut() else { return };
                match str_of(delta.get("type")).as_str() {
                    "text_delta" => {
                        let text = str_of(delta.get("text"));
                        if !text.is_empty() {
                            step.text.push_str(&text);
                            drop(state);
                            self.emit(HarnessEvent::AssistantDelta { field: DeltaField::Text, delta: text });
                        }
                    }
                    "thinking_delta" => {
                        let thinking = str_of(delta.get("thinking"));
                        if !thinking.is_empty() {
                            step.thinking.push_str(&thinking);
                            drop(state);
                            self.emit(HarnessEvent::AssistantDelta { field: DeltaField::Thinking, delta: thinking });
                        }
                    }
                    _ => {}
                }
            }
            "message_delta" => {
                if let (Ok(mut state), Some(usage)) = (self.state.lock(), event.get("usage").filter(|usage| is_object(usage)))
                    && let Some(step) = state.step.as_mut()
                {
                    step.end = usage.clone();
                }
            }
            "message_stop" => self.end_step(),
            _ => {}
        }
    }

    /// Show a call, or say more about one already shown: a start for a call that is running replaces what its row
    /// said. The row closes the words before it, so what this reply says after it is a stretch of its own.
    fn start_call(&self, tool_call_id: String, name: String, args: Value) {
        if let Ok(mut state) = self.state.lock() && let Some(step) = state.step.as_mut() {
            step.text.clear();
            step.thinking.clear();
        }
        self.emit(HarnessEvent::ToolStart { tool_call_id, name, args });
    }

    /// Close the model call: the words after its last tool call, if any, and what it used.
    fn end_step(&self) {
        let step = match self.state.lock() {
            Ok(mut state) => state.step.take(),
            Err(_) => None,
        };
        let Some(step) = step else { return };
        let count = |value: &Value, key: &str| value.get(key).and_then(Value::as_u64).unwrap_or(0);
        let usage = StepUsage {
            input: count(&step.start, "input_tokens"),
            cache_read: count(&step.start, "cache_read_input_tokens"),
            cache_write: count(&step.start, "cache_creation_input_tokens"),
            output: {
                let end = count(&step.end, "output_tokens");
                if end > 0 { end } else { count(&step.start, "output_tokens") }
            },
            cost: step.end.get("total_cost_usd").and_then(Value::as_f64),
        };
        if let Ok(mut state) = self.state.lock() {
            state.usage.steps += 1;
        }
        // The end frame repeats the breakdown when a call wrote the cache late; start has the counts.
        self.note_cache(&step.start, step.started_at);
        self.note_cache(&step.end, step.started_at);
        self.emit(HarnessEvent::AssistantEnd { text: step.text, thinking: step.thinking, error: None, usage: Some(usage) });
    }

    fn on_assistant(&self, frame: &Value) {
        let Some(blocks) = frame.get("message").and_then(|message| message.get("content")).and_then(Value::as_array) else { return };
        for block in blocks {
            if block.get("type").and_then(Value::as_str) != Some("tool_use") {
                continue;
            }
            let id = str_of(block.get("id"));
            let name = tool_name(block);
            let input = block.get("input").cloned().unwrap_or_else(|| json!({}));
            if name == "TodoWrite" && is_object(&input) {
                let list = todo_items(&input);
                if let Ok(mut state) = self.state.lock() {
                    state.todos = list;
                }
            }
            if let Ok(mut state) = self.state.lock() {
                if let Some(step) = state.step.as_mut() { step.unfinished.retain(|open| *open != id); }
                state.calls.insert(id.clone(), (name.clone(), input.clone()));
            }
            self.start_call(id, name, input);
        }
    }

    fn on_user(&self, frame: &Value) {
        let message = frame.get("message").cloned().unwrap_or(Value::Null);
        if frame.get("isReplay").and_then(Value::as_bool) == Some(true) {
            // The CLI took this prompt: now it starts (queued ones included).
            let text = text_of(message.get("content"));
            let images = message.get("content").and_then(Value::as_array).map(|blocks| blocks.iter().filter(|block| block.get("type").and_then(Value::as_str) == Some("image")).count()).unwrap_or(0);
            let uuid = str_of(frame.get("uuid"));
            let mut queue = None;
            let mut interjected = false;
            if let Ok(mut state) = self.state.lock() {
                let at = state.queued.iter().position(|(id, _, _)| !uuid.is_empty() && *id == uuid)
                    .or_else(|| state.queued.iter().position(|(_, said, _)| *said == text));
                if let Some(at) = at {
                    interjected = state.queued.remove(at).2;
                    queue = Some(state.queue_event());
                }
            }
            if let Some(queue) = queue {
                self.emit(queue);
            }
            // A background task that ended while the agent worked: the CLI's word to its own agent, not a prompt.
            if let Some((id, summary)) = crate::claude_sessions::task_notice_line(&text) {
                self.with_mut(|state| state.ended.retain(|(ended, _)| *ended != id));
                self.task_notices(vec![summary]);
                return;
            }
            // The CLI replays its own bookkeeping the same way (a command as tags, what it printed): read as the session file is.
            if let Some(printed) = crate::claude_sessions::user_command_output(frame) {
                self.emit(HarnessEvent::AssistantStart { model: None });
                self.emit(HarnessEvent::AssistantEnd { text: format!("```text\n{printed}\n```"), thinking: String::new(), error: None, usage: None });
            }
            let Some(text) = crate::claude_sessions::echoed_prompt(frame, &text) else { return };
            // A compaction is over when its command is replayed: that starts no run.
            let runs = !text.starts_with("/compact");
            if runs && let Ok(mut state) = self.state.lock() { state.running = true; }
            self.emit(HarnessEvent::UserMessage {
                text,
                image_count: (images > 0).then_some(images as u32),
                images: Vec::new(),
                source: None,
                interjected,
            });
            if runs { self.emit(HarnessEvent::Busy); }
            return;
        }
        let Some(blocks) = message.get("content").and_then(Value::as_array) else { return };
        let results: Vec<&Value> = blocks.iter().filter(|block| block.get("type").and_then(Value::as_str) == Some("tool_result")).collect();
        for block in results {
            let content = block.get("content").cloned().unwrap_or(Value::Null);
            let (output, marked) = crate::render_token::split_render_marker(&if let Value::String(text) = &content { text.clone() } else { text_of(Some(&content)) });
            let structured = marked
                .or_else(|| if blocks.iter().filter(|block| block.get("type").and_then(Value::as_str) == Some("tool_result")).count() == 1 { frame.get("tool_use_result").cloned() } else { None });
            let id = str_of(block.get("tool_use_id"));
            let call = self.state.lock().ok().and_then(|mut state| state.calls.remove(&id));
            let facts = call_facts(call.as_ref(), structured.as_ref(), &output);
            let mut details = structured.clone();
            if let (Some(facts), Some(details)) = (&facts, details.as_mut()) {
                if let Some(object) = details.as_object_mut() {
                    for (key, value) in facts.as_object().into_iter().flatten() {
                        object.insert(key.clone(), value.clone());
                    }
                }
            }
            self.emit(HarnessEvent::ToolEnd { tool_call_id: id, output, is_error: block.get("is_error").and_then(Value::as_bool) == Some(true), details });
        }
    }

    fn on_system(&self, frame: &Value) {
        match str_of(frame.get("subtype")).as_str() {
            "init" => {
                let id = str_of(frame.get("session_id"));
                let changed = self.state.lock().map(|mut state| {
                    if id.is_empty() || id == state.session {
                        return false;
                    }
                    state.session = id.clone();
                    true
                }).unwrap_or(false);
                if changed {
                    self.emit(HarnessEvent::Session { native_id: id });
                }
                self.note_permission_mode(&str_of(frame.get("permissionMode")));
                // A task that ended while nothing ran starts a run the CLI announces with this frame alone.
                let ended = self.with_mut(|state| if state.running { Vec::new() } else { std::mem::take(&mut state.ended) });
                self.task_notices(ended.into_iter().map(|(_, summary)| summary).collect());
            }
            "task_started" => {
                // Only a background task's end is told to the agent; a call it waits on just returns.
                if frame.get("is_backgrounded").and_then(Value::as_bool) == Some(true) {
                    self.with_mut(|state| state.background.insert(str_of(frame.get("task_id"))));
                }
            }
            "status" => {
                if frame.get("status").and_then(Value::as_str) == Some("compacting") {
                    self.emit(HarnessEvent::Compacting { active: true });
                }
                // A compaction that did not happen draws no boundary, so it says why.
                if frame.get("compact_result").and_then(Value::as_str) == Some("failed") {
                    self.emit(HarnessEvent::Compacting { active: false });
                    let error = str_of(frame.get("compact_error"));
                    self.emit(HarnessEvent::Notice { level: NoticeLevel::Warning, text: if error.is_empty() { "Claude Code could not compact this conversation".to_string() } else { error } });
                }
                // Every mode change is announced here, the CLI's own too (an approved plan leaves plan mode).
                self.note_permission_mode(&str_of(frame.get("permissionMode")));
            }
            "compact_boundary" => {
                self.emit(HarnessEvent::Compacting { active: false });
                self.emit(HarnessEvent::Notice { level: NoticeLevel::Info, text: "Compacted conversation".to_string() });
            }
            "session_title_changed" => {
                let title = str_of(frame.get("title"));
                if !title.is_empty() {
                    if let Ok(mut state) = self.state.lock() {
                        state.title = Some(title.clone());
                    }
                    self.emit(HarnessEvent::Title { title });
                }
            }
            "api_retry" => {
                let attempt = num_of(frame.get("attempt")) as u64;
                let max = num_of(frame.get("max_retries")) as u64;
                let text = if attempt > 0 {
                    if max > 0 { format!("Retrying the API call (attempt {attempt}/{max})") } else { format!("Retrying the API call (attempt {attempt})") }
                } else {
                    "Retrying the API call".to_string()
                };
                self.emit(HarnessEvent::Notice { level: NoticeLevel::Warning, text });
            }
            "notification" => {
                let text = {
                    let message = str_of(frame.get("message"));
                    if message.is_empty() { str_of(frame.get("text")) } else { message }
                };
                if !text.is_empty() {
                    self.emit(HarnessEvent::Notice { level: NoticeLevel::Info, text });
                }
            }
            "task_notification" | "task_updated" => {
                let id = str_of(frame.get("task_id"));
                let state = if frame.get("subtype").and_then(Value::as_str) == Some("task_notification") {
                    str_of(frame.get("status"))
                } else {
                    frame.get("patch").and_then(|patch| patch.get("status")).map(|status| str_of(Some(status))).unwrap_or_default()
                };
                if id.is_empty() || state.is_empty() {
                    return;
                }
                let summary = str_of(frame.get("summary"));
                if frame.get("subtype").and_then(Value::as_str) == Some("task_notification") {
                    self.with_mut(|state| if state.background.remove(&id) { state.ended.push((id.clone(), crate::claude_sessions::task_summary(summary.clone()))); });
                }
                self.emit(HarnessEvent::JobReports { jobs: vec![crate::jobs::claude_task_report(&id, &state, &summary).to_json()] });
            }
            _ => {}
        }
    }

    /// Background tasks the agent was just told about. With no run going, they started one.
    fn task_notices(&self, notices: Vec<String>) {
        if notices.is_empty() { return; }
        let wakes = self.with_mut(|state| !std::mem::replace(&mut state.running, true));
        if wakes { self.emit(HarnessEvent::Busy); }
        for text in notices { self.emit(HarnessEvent::TaskNotice { text, wakes }); }
    }

    fn note_permission_mode(&self, mode: &str) {
        if mode.is_empty() {
            return;
        }
        let changed = self.state.lock().map(|mut state| {
            if state.permission_mode == mode {
                return false;
            }
            state.permission_mode = mode.to_string();
            true
        }).unwrap_or(false);
        if changed {
            let config = self.with(|state| json!({"permissionMode": state.permission_mode, "permissionModes": state.permission_modes()}));
            self.emit(HarnessEvent::Config { config });
        }
    }

    fn on_control_request(&self, rpc: &Arc<Rpc>, frame: &Value) {
        let id = str_of(frame.get("request_id"));
        let request = frame.get("request").cloned().unwrap_or(Value::Null);
        if id.is_empty() {
            return;
        }
        if request.get("subtype").and_then(Value::as_str) != Some("can_use_tool") {
            let subtype = str_of(request.get("subtype"));
            rpc.respond(&id, None, Some(format!("{} is not supported by awui", if subtype.is_empty() { "this request" } else { &subtype })));
            return;
        }
        if request.get("tool_name").and_then(Value::as_str) == Some("AskUserQuestion")
            && request.get("input").and_then(|input| input.get("questions")).and_then(Value::as_array).is_some()
        {
            self.ask_questions(&id, request.get("input").cloned().unwrap_or(Value::Null));
            return;
        }
        let suggestions: Vec<Value> = request
            .get("permission_suggestions")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter(|suggestion| suggestion.get("type").and_then(Value::as_str) == Some("addRules") && suggestion.get("behavior").and_then(Value::as_str) == Some("allow"))
            .cloned()
            .collect();
        let name = {
            let display = str_of(request.get("display_name"));
            if display.is_empty() {
                let tool = str_of(request.get("tool_name"));
                if tool.is_empty() { "Tool".to_string() } else { tool }
            } else {
                display
            }
        };
        let input = request.get("input").cloned().unwrap_or(Value::Null);
        let summary = request_summary(&input);
        let description = str_of(request.get("description"));
        let mut message = [description.clone(), if summary != description { summary } else { String::new() }, str_of(request.get("decision_reason"))]
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join("\n");
        message = message.chars().take(2000).collect();
        let mut options = vec![ALLOW_ONCE.to_string()];
        if !suggestions.is_empty() {
            options.push(ALLOW_SESSION.to_string());
        }
        options.push(DENY.to_string());
        self.emit(HarnessEvent::Request(InteractionRequest {
            id: id.clone(),
            kind: "select".to_string(),
            title: format!("Allow {name}?"),
            message: (!message.is_empty()).then_some(message),
            options: Some(options),
            option_details: None,
            secret: None,
            created_at: now_ms(),
        }));
        // The pending answer is carried back through `respond`, which needs the suggestions.
        if let Ok(mut state) = self.state.lock() {
            state.calls.insert(format!("__ask:{id}"), (String::new(), json!({"input": input, "suggestions": suggestions})));
        }
    }

    /// A question set: one card per question, the answers handed back as the tool's input.
    fn ask_questions(&self, id: &str, input: Value) {
        let Some(questions) = input.get("questions").and_then(Value::as_array).cloned() else { return };
        let questions: Vec<Value> = questions.into_iter().filter(|question| question.is_object()).collect();
        if questions.is_empty() {
            return;
        }
        if let Ok(mut state) = self.state.lock() {
            state.questions.insert(id.to_string(), (input, serde_json::Map::new(), 0));
        }
        self.open_question(id, &questions, 0);
    }

    fn open_question(&self, id: &str, questions: &[Value], index: usize) {
        let Some(question) = questions.get(index) else { return };
        let raw = question.get("options").and_then(Value::as_array).cloned().unwrap_or_default();
        let options: Vec<String> = raw.iter().map(|option| if option.is_object() { str_of(option.get("label")) } else { option.to_string().trim_matches('"').to_string() }).collect();
        let details: Vec<String> = raw.iter().map(|option| if option.is_object() { str_of(option.get("description")) } else { String::new() }).collect();
        let title = {
            let header = str_of(question.get("header"));
            if header.is_empty() { "Claude Code asks".to_string() } else { header }
        };
        let has_options = !options.is_empty();
        self.emit(HarnessEvent::Request(InteractionRequest {
            id: format!("{id}:{index}"),
            kind: if has_options { "select".to_string() } else { "input".to_string() },
            title,
            message: (!str_of(question.get("question")).is_empty()).then(|| str_of(question.get("question"))),
            options: has_options.then_some(options),
            option_details: details.iter().any(|detail| !detail.is_empty()).then_some(details),
            secret: None,
            created_at: now_ms(),
        }));
    }
}

/// What a result says as facts the fold reads directly: a diff, a job, a plan, a todo list.
fn call_facts(call: Option<&(String, Value)>, structured: Option<&Value>, output: &str) -> Option<Value> {
    let mut facts = serde_json::Map::new();
    if let Some(structured) = structured
        && let Some(diff) = crate::tool_diff::result_diff(structured, output)
    {
        facts.insert("diff".to_string(), diff.to_json());
    }
    if let Some((name, args)) = call {
        if let Some(jobs) = crate::jobs::jobs_from_call(name, args, structured, output) {
            facts.insert("jobs".to_string(), Value::Array(jobs.iter().map(crate::jobs::BackgroundJob::to_json).collect()));
        }
        if name == "ExitPlanMode" || name == "exit_plan_mode" {
            if let Some(plan) = crate::tool_kind::plan_from_args(name, Some(args)) {
                facts.insert("plan".to_string(), json!(plan));
            }
        }
        if name == "TodoWrite" && is_object(args) {
            let todos = todo_items(args);
            if !todos.is_empty() {
                facts.insert("todos".to_string(), json!(todos));
            }
        }
    }
    (!facts.is_empty()).then_some(Value::Object(facts))
}

/// A tool result's text: a string as it stands, or its text blocks joined.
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

/// One session's .jsonl in the project's folder, when the id looks like one and the file exists.
pub fn session_file(cwd: &Path, native_id: &str, own: &awui_core::user_config::EnvMap) -> Option<PathBuf> {
    let valid = native_id.len() == 36
        && native_id.chars().all(|ch| ch.is_ascii_hexdigit() || ch == '-');
    if !valid {
        return None;
    }
    let resolved = std::path::absolute(cwd).unwrap_or_else(|_| cwd.to_path_buf());
    let file = config_root(own)?.join(crate::claude_sessions::project_dir_name(&resolved.to_string_lossy())).join(format!("{native_id}.jsonl"));
    file.is_file().then_some(file)
}

/// One decoded model probe for a project: the list and its default.
#[derive(Clone)]
struct Probe {
    at: std::time::Instant,
    models: Vec<Value>,
    default_model: Value,
}

/// The Claude Code adapter: it spawns the CLI (or a stand-in that speaks its protocol) and hands
/// its frames to the registry.
pub struct ClaudeAdapter {
    pub id: String,
    pub display_name: String,
    /// The executable: `claude` on a real install, `node` in a test that runs the scripted CLI.
    pub program: String,
    pub prefix: Vec<String>,
    env: awui_core::user_config::EnvMap,
    meta_cache: Mutex<crate::jsonl::FoldStore<crate::claude_sessions::ClaudeMetaFold>>,
    models: Mutex<Option<Probe>>,
    limits: Mutex<Option<(i64, Value)>>,
}

impl Default for ClaudeAdapter {
    fn default() -> Self {
        Self::new()
    }
}

impl ClaudeAdapter {
    pub fn new() -> ClaudeAdapter {
        ClaudeAdapter {
            id: "claude".to_string(),
            display_name: "Claude Code".to_string(),
            program: std::env::var("CLAUDE_BIN").ok().filter(|bin| !bin.trim().is_empty()).unwrap_or_else(|| "claude".to_string()),
            prefix: Vec::new(),
            env: Default::default(),
            meta_cache: Mutex::new(crate::jsonl::FoldStore::from_environment("claude-meta", crate::claude_sessions::META_FOLD_SHAPE)),
            models: Mutex::new(None),
            limits: Mutex::new(None),
        }
    }
    /// Keep the fixture's prefix at the front; configured arguments precede the protocol's.
    pub fn with_launch(launch: Option<&awui_core::user_config::LaunchSetting>) -> ClaudeAdapter {
        let mut adapter = ClaudeAdapter::new();
        if let Some(launch) = launch {
            if let Some(command) = &launch.command {
                adapter.program = command.clone();
            }
            adapter.prefix.extend(launch.args.clone());
            adapter.env = launch.env.clone();
        }
        adapter
    }

    /// The CLI's environment: awui's own, minus the markers a parent session sets, with tool search
    /// forced on and this chat's tool variables last so nothing inherited displaces them.
    fn child_env(&self, tool_env: Option<&Vec<(String, String)>>) -> Vec<(String, String)> {
        let mut env = crate::launch::child_env(&self.env.0);
        env.retain(|(name, _)| !matches!(name.as_str(), "CLAUDECODE" | "CLAUDE_CODE_ENTRYPOINT"));
        env.push(("CLAUDE_CODE_ENTRYPOINT".to_string(), "awui".to_string()));
        if !env.iter().any(|(name, value)| name == "ENABLE_TOOL_SEARCH" && !value.trim().is_empty()) {
            env.push(("ENABLE_TOOL_SEARCH".to_string(), "true".to_string()));
        }
        for (name, value) in tool_env.into_iter().flatten() {
            if !matches!(name.as_str(), "AWUI_RENDER_URL" | "AWUI_RENDER_TOKEN" | "AWUI_RENDER_TOOLS_FILE" | "AWUI_ORCH_URL" | "AWUI_ORCH_TOKEN" | "AWUI_ORCH_TOOLS_FILE" | "PI_BOOK") {
                continue;
            }
            if let Some(existing) = env.iter_mut().find(|(own, _)| own == name) {
                existing.1 = value.clone();
            } else {
                env.push((name.clone(), value.clone()));
            }
        }
        env
    }

    fn launch_args(&self, options: &OpenChat, resume: Option<&str>, session: &str) -> Vec<String> {
        let mut args = self.prefix.clone();
        args.extend(STREAM_ARGS.map(str::to_string));
        args.extend(tools_mcp_args(options.tool_env.as_ref()));
        // `prefix` already contains configured args. Supply only a missing bypass capability, and
        // remove it entirely for a read-only open: permission_args never echoes this argv back.
        if !options.read_only && !self.prefix.iter().any(|arg| BYPASS_FLAGS.contains(&arg.as_str())) {
            args.push("--allow-dangerously-skip-permissions".to_string());
        }
        if options.read_only {
            args.retain(|arg| !BYPASS_FLAGS.contains(&arg.as_str()));
            args.extend(["--permission-mode".to_string(), "plan".to_string()]);
        }
        match resume {
            Some(id) => args.extend(["--resume".to_string(), id.to_string()]),
            None => args.extend(["--session-id".to_string(), session.to_string()]),
        }
        args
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
        Capabilities {
            supports_steer: true,
            supports_follow_up: true,
            supports_thinking_level: true,
            supports_compact: true,
            supports_extensions: false,
            supports_interactive_requests: true,
            supports_rename: true,
            supports_model_selection: true,
            supports_fork: true,
            supports_branches: true,
            supports_read_only_open: true,
            read_only_harness: false,
            supports_account_selection: false,
            supports_handoff: false,
            supports_rewind: false,
            supports_html_render: render_html_mcp_server().is_some(),
            supports_queue_edit: true,
            read_only_steering: false,
            supports_permission_mode: true,
            supports_thinking_default: false,
            supports_agent_selection: false,
            supports_resume_command: true,
            supports_project_folders: true,
            web_only: false,
            // The CLI kills its background commands when it exits, and writes no end for them.
            jobs_survive_restart: false,
        }
    }
    fn bind_state_dir(&self, dir: &Path) {
        if let Ok(mut cache) = self.meta_cache.lock() {
            cache.bind(dir);
        }
    }
    fn recent_sessions(&self, roots: &[PathBuf], limit: usize) -> Vec<crate::types::SessionRow> {
        let Some(root) = config_root(&self.env) else { return Vec::new() };
        let Ok(mut cache) = self.meta_cache.lock() else { return Vec::new() };
        crate::claude_sessions::list_recent_sessions(&mut cache, &root, roots, limit)
            .into_iter()
            .map(|session| crate::types::SessionRow { native_id: session.id, title: session.title, cwd: session.cwd, updated_at: session.updated_at })
            .collect()
    }
    /// The session's own file, folded into items; a file that says it ran elsewhere is not this folder's.
    fn history(&self, cwd: &Path, native_id: &str) -> Vec<Value> {
        self.transcript_shared(cwd, native_id).map(|items| (*items).clone()).unwrap_or_default()
    }
    fn earlier(&self, cwd: &Path, native_id: &str, at: Option<i64>) -> Vec<Value> {
        // The transcript's own read checks that the file ran in this folder.
        if self.transcript_shared(cwd, native_id).is_none() { return Vec::new(); }
        session_file(cwd, native_id, &self.env).and_then(|file| crate::claude_sessions::earlier_items_file(&file, at).ok()).unwrap_or_default()
    }
    fn transcript_shared(&self, cwd: &Path, native_id: &str) -> Option<std::sync::Arc<Vec<Value>>> {
        let file = session_file(cwd, native_id, &self.env)?;
        // A preview just before this open already parsed the file: reuse it while the
        // file stamp holds, and keep the ran-elsewhere check on the cached metadata.
        if let Some(cached) = crate::transcript_cache::get(&file) {
            if let Some(ran) = &cached.meta_cwd
                && std::path::absolute(ran).ok() != std::path::absolute(cwd).ok()
            {
                return None;
            }
            return Some(cached.items);
        }
        let stamp = crate::transcript_cache::stamp(&file);
        let (meta, items) = crate::claude_sessions::transcript_and_meta_file(&file, native_id);
        let meta = meta?;
        if let Some(ran) = &meta.cwd
            && std::path::absolute(ran).ok() != std::path::absolute(cwd).ok()
        {
            return None;
        }
        let meta_cwd = meta.cwd.clone();
        let items = std::sync::Arc::new(items);
        if let Some(stamp) = stamp { crate::transcript_cache::put(&file, stamp, items.clone(), meta_cwd); }
        Some(items)
    }
    fn search_stamp(&self, cwd: &Path, native_id: &str) -> Option<String> {
        let file = session_file(cwd, native_id, &self.env)?;
        crate::transcript_cache::stamp(&file).map(|(size, mtime)| format!("{size}:{mtime}"))
    }
    fn stored_title(&self, cwd: &Path, native_id: &str) -> Option<String> {
        // Claude Code's own title lines only; what a listing cuts from the first prompt is not one.
        crate::claude_sessions::named_title(&session_file(cwd, native_id, &self.env)?)
    }
    fn resume_command(&self, cwd: &Path, native_id: &str) -> Option<Vec<String>> {
        session_file(cwd, native_id, &self.env)?;
        Some(vec!["claude".to_string(), "--resume".to_string(), native_id.to_string()])
    }
    fn native_usage(&self, cwd: &Path, native_id: &str) -> Vec<crate::types::UsageEntry> {
        let Some(file) = session_file(cwd, native_id, &self.env) else { return Vec::new() };
        let tag = cwd.to_string_lossy().to_string();
        if let Some(hit) = crate::file_cache::usage_get(&file, &tag) { return (*hit).clone(); }
        let before = crate::transcript_cache::stamp(&file);
        let Some((meta, usage)) = crate::claude_sessions::usage_of_file(&file, native_id) else { return Vec::new() };
        if let Some(ran) = meta.cwd
            && std::path::absolute(&ran).ok() != std::path::absolute(cwd).ok()
        {
            return Vec::new();
        }
        if let Some(before) = before {
            let bytes = usage.len() * 128;
            crate::file_cache::usage_put(&file, &tag, before, bytes, std::sync::Arc::new(usage.clone()));
        }
        usage
    }
    fn branches(&self, cwd: &Path, native_id: &str) -> Option<Vec<Value>> {
        let file = session_file(cwd, native_id, &self.env)?;
        let entries = crate::claude_sessions::read_entries(&file);
        Some(crate::claude_sessions::session_branches(&entries))
    }
    fn fork_session(&self, cwd: &Path, native_id: &str, through_turns: u32) -> Result<String, String> {
        let file = session_file(cwd, native_id, &self.env).ok_or_else(|| "Session not found in Claude Code's project folder".to_string())?;
        let entries = crate::claude_sessions::read_entries(&file);
        let id = crate::chats::uuid_v4();
        let body = crate::claude_sessions::fork_session_text(&entries, through_turns, &id)?;
        write_session(&file.with_file_name(format!("{id}.jsonl")), &body)?;
        Ok(id)
    }
    fn fork_branch(&self, cwd: &Path, native_id: &str, leaf_id: &str) -> Result<String, String> {
        let file = session_file(cwd, native_id, &self.env).ok_or_else(|| "Session not found in Claude Code's project folder".to_string())?;
        let entries = crate::claude_sessions::read_entries(&file);
        // A branch's own length is its prompt count, so the cut is expressed as turns of that path.
        let turns = crate::claude_sessions::branch_turns(&entries, leaf_id);
        if turns == 0 {
            return Err("That branch is not in the session".to_string());
        }
        let forked = crate::claude_sessions::fork_branch_text(&entries, leaf_id, &crate::chats::uuid_v4())?;
        let id = forked.id;
        write_session(&file.with_file_name(format!("{id}.jsonl")), &forked.body)?;
        Ok(id)
    }
    fn project_catalog(&self, cwd: &Path) -> Option<Value> {
        let probe = self.probe(cwd)?;
        Some(json!({ "models": probe.models, "permissionModes": permission_mode_list().into_iter().chain([bypass_mode()]).collect::<Vec<_>>(), "default": probe.default_model }))
    }
    fn forget_models(&self) { if let Ok(mut held) = self.models.lock() { *held = None; } }
    fn default_model(&self, cwd: &Path) -> Option<Value> {
        Some(self.probe(cwd)?.default_model)
    }
    /// One sessionless child reports the plan's limits, at most once per cache interval.
    fn usage_limits(&self) -> Option<Value> {
        self.probe_usage_limits(Duration::from_secs(30))
    }

    fn open(&self, resume: Option<&str>, cwd: &Path, options: OpenChat) -> (Box<dyn LiveChat>, tokio::sync::mpsc::UnboundedReceiver<HarnessEvent>) {
        let (events, rx) = tokio::sync::mpsc::unbounded_channel();
        let session = resume.map(str::to_string).unwrap_or_else(crate::chats::uuid_v4);
        let args = self.launch_args(&options, resume, &session);
        let mut env = self.child_env(options.tool_env.as_ref());
        // Outside its own terminal UI the CLI needs this as well as the initialize field; one the user set stays.
        if options.suggest && !env.iter().any(|(name, _)| name == "CLAUDE_CODE_ENABLE_PROMPT_SUGGESTION") {
            env.push(("CLAUDE_CODE_ENABLE_PROMPT_SUGGESTION".to_string(), "true".to_string()));
        }
        let spawn = spawn_child(&self.program, &args, cwd, &env);
        let (child, stdin, stdout) = match spawn {
            Ok(spawn) => spawn,
            Err(error) => {
                let _ = events.send(HarnessEvent::Notice { level: NoticeLevel::Error, text: format!("claude could not start: {error}") });
                let _ = events.send(HarnessEvent::Settled);
                return (Box::new(ClaudeChat::detached(session, events)), rx);
            }
        };
        let rpc = Arc::new(Rpc {
            io: Mutex::new(Some(Io { child: Some(child), stdin: Some(stdin) })),
            pending: Mutex::new(HashMap::new()),
            next: AtomicU64::new(0),
            exited: AtomicBool::new(false),
            stderr: Default::default(),
            exit_listeners: Mutex::new(Vec::new()),
            exit_message: Mutex::new(None),
            death_told: Default::default(),
        });
        let fold = Arc::new(Fold {
            state: Mutex::new(State { session: session.clone(), model: Some("default".to_string()), permission_mode: options.permission_mode.clone().unwrap_or_else(|| "default".to_string()), ..State::default() }),
            events: events.clone(),
            compact: Mutex::new(None),
        });
        spawn_reader(Arc::clone(&rpc), stdout, Arc::clone(&fold));
        spawn_exit_watcher(Arc::clone(&rpc));
        // The exit listener cancels open cards and says the child is gone.
        {
            let fold = Arc::clone(&fold);
            // Only the flag: a listener holding the Rpc that holds it would never be freed.
            let told = Arc::clone(&rpc.death_told);
            if let Ok(mut listeners) = rpc.exit_listeners.lock() {
                listeners.push(Arc::new(move |message: String| {
                    let outstanding: Vec<String> = fold.with(|state| state.withdrawn.iter().chain(state.questions.keys()).cloned().collect());
                    for id in outstanding {
                        fold.emit(HarnessEvent::RequestCancelled { request_id: id, outcome: "Cancelled".into() });
                    }
                    if !told.swap(true, Ordering::SeqCst) {
                        fold.emit(HarnessEvent::Fatal { message: format!("claude stopped unexpectedly ({message})") });
                    }
                }));
            }
        }
        let chat = ClaudeChat { native_id: Arc::new(Mutex::new(session.clone())), rpc: Arc::clone(&rpc), fold: Arc::clone(&fold), cwd: cwd.to_path_buf(), env: self.env.clone(), cache_file: Mutex::new(None), ready: Arc::new((Mutex::new(!options.deferred), Condvar::new())) };
        // A resumed session's own file: its title, usage so far, its cache and its last todos.
        let resumed = resume.and_then(|id| self.resumed_state(cwd, id));
        if let Some(resumed) = resumed { resume_state(&fold, resumed); }
        if options.deferred {
            // The transcript came from the file, so the chat goes out now. The CLI takes seconds to answer its
            // handshake, and opening used to wait for all of it.
            if let Some(probe) = self.models.lock().ok().and_then(|held| held.clone())
                && let Ok(mut state) = fold.state.lock()
            {
                state.models = probe.models;
            }
            let ready = Arc::clone(&chat.ready);
            std::thread::spawn(move || {
                match start(rpc.as_ref(), fold.as_ref(), &session, &options) {
                    Ok(()) => fold.emit(HarnessEvent::Config { config: fold.with(State::config) }),
                    Err(error) => {
                        let error = rpc.startup_failure(error);
                        if !rpc.death_told.swap(true, Ordering::SeqCst) { fold.emit(HarnessEvent::Fatal { message: error }); }
                        rpc.kill();
                    }
                }
                fold.emit(HarnessEvent::Ready);
                crate::deferred::mark_ready(&ready);
            });
            return (Box::new(chat), rx);
        }
        if let Err(error) = start(rpc.as_ref(), fold.as_ref(), &session, &options) {
            // Startup refused (or the child died): report before disposal, or the fatal notice is lost.
            let error = rpc.startup_failure(error);
            if !rpc.death_told.swap(true, Ordering::SeqCst) { let _ = events.send(HarnessEvent::Fatal { message: error.clone() }); }
            let _ = events.send(HarnessEvent::Notice { level: NoticeLevel::Error, text: error });
            chat.dispose();
            return (Box::new(chat), rx);
        }
        // Fast-failing CLIs may exit after `start` succeeded but before its events reach the chat.
        // Preserve that failure for the consumer that attaches a moment later.
        if rpc.exited.load(Ordering::SeqCst)
            && let Some(message) = rpc.exit_message.lock().ok().and_then(|message| message.clone())
            && !rpc.death_told.swap(true, Ordering::SeqCst)
        {
            let _ = events.send(HarnessEvent::Fatal { message });
        }
        (Box::new(chat), rx)
    }
}

/// One written session file: exclusive create through a private temp file and a rename.
fn write_session(target: &Path, body: &str) -> Result<(), String> {
    #[cfg(unix)]
    use std::os::unix::fs::OpenOptionsExt;
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    let tmp = target.with_extension(format!("{}.tmp", std::process::id()));
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    options.mode(0o600);
    let mut file = options.open(&tmp).map_err(|error| error.to_string())?;
    file.write_all(body.as_bytes()).map_err(|error| error.to_string())?;
    file.sync_all().map_err(|error| error.to_string())?;
    if target.exists() {
        let _ = std::fs::remove_file(&tmp);
        return Err("refusing to replace an existing session file".to_string());
    }
    std::fs::rename(&tmp, target).map_err(|error| error.to_string())
}

type Spawned = (std::sync::Arc<awui_core::process::OwnedChild>, ChildStdin, std::process::ChildStdout);

fn spawn_child(program: &str, args: &[String], cwd: &Path, env: &[(String, String)]) -> std::io::Result<Spawned> {
    let mut command = awui_core::process::command(program, env);
    command
        .args(args)
        .current_dir(cwd)
        .env_clear()
        .envs(env.iter().cloned())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let child = std::sync::Arc::new(awui_core::process::OwnedChild::spawn(command)?);
    let stdout = child.take_stdout().expect("stdout is piped");
    let stdin = child.take_stdin().expect("stdin is piped");
    Ok((child, stdin, stdout))
}

/// The reader: control answers to their waiter, everything else to the fold. A line that is not
/// JSON is dropped, because the CLI prints startup noise on some platforms.
fn spawn_reader(rpc: Arc<Rpc>, stdout: std::process::ChildStdout, fold: Arc<Fold>) {
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines() {
            let Ok(line) = line else { break };
            if line.trim().is_empty() {
                continue;
            }
            let Ok(frame) = serde_json::from_str::<Value>(&line) else { continue };
            if !frame.is_object() {
                continue;
            }
            if frame.get("type").and_then(Value::as_str) == Some("control_response") {
                let Some(response) = frame.get("response").filter(|response| response.is_object()).cloned() else { continue };
                let id = str_of(response.get("request_id"));
                let waiter = rpc.pending.lock().ok().and_then(|mut pending| pending.remove(&id));
                if let Some(tx) = waiter {
                    let result = if response.get("subtype").and_then(Value::as_str) == Some("success") {
                        Ok(response.get("response").cloned().unwrap_or(Value::Null))
                    } else {
                        let error = str_of(response.get("error"));
                        Err(if error.is_empty() { "claude refused the request".to_string() } else { error })
                    };
                    let _ = tx.send(result);
                }
                continue;
            }
            if frame.get("parent_tool_use_id").and_then(Value::as_str).is_some() {
                continue;
            }
            match str_of(frame.get("type")).as_str() {
                "stream_event" => {
                    if let Some(event) = frame.get("event") {
                        fold.on_stream_event(event);
                    }
                }
                "assistant" => fold.on_assistant(&frame),
                "user" => fold.on_user(&frame),
                "result" => {
                    fold.on_result(&frame);
                    refresh_context(&rpc, &fold);
                }
                "system" => {
                    fold.on_system(&frame);
                    if frame.get("subtype").and_then(Value::as_str) == Some("compact_boundary") { refresh_context(&rpc, &fold); }
                }
                "control_request" => fold.on_control_request(&rpc, &frame),
                "control_cancel_request" => cancel_request(&fold, &str_of(frame.get("request_id"))),
                // It follows the result by a second or two; a message sent meanwhile makes it stale.
                "prompt_suggestion" => if !fold.with(|state| state.running) {
                    fold.emit(HarnessEvent::PromptSuggestion { text: str_of(frame.get("suggestion")) });
                },
                "rate_limit_event" => {
                    let info = frame.get("rate_limit_info").cloned().unwrap_or(Value::Null);
                    if info.get("status").and_then(Value::as_str) == Some("rejected") {
                        let resets = num_of(info.get("resetsAt"));
                        let suffix = if resets > 0.0 { format!(" until {}", crate::chats::iso_of((resets as i64) * 1000)) } else { String::new() };
                        fold.emit(HarnessEvent::Notice { level: NoticeLevel::Error, text: format!("Claude usage limit reached{suffix}") });
                    }
                    fold.emit(HarnessEvent::Limits(claude_limits(&info)));
                }
                _ => {}
            }
        }
    });
}

/// The stderr tail, then a watcher that reports the exit once.
fn spawn_exit_watcher(rpc: Arc<Rpc>) {
    // Stderr drains on its own thread: a descendant that inherited the pipe must not hide the
    // child's exit (the watcher reaps `try_wait` without waiting for this pipe to close).
    let stderr = rpc.io.lock().ok().and_then(|mut io| io.as_mut().and_then(|io| io.child.as_mut().and_then(|child| child.take_stderr())));
    if let (Some(stderr), Ok(mut held)) = (stderr, rpc.stderr.lock()) { *held = StderrTail::follow(stderr); }
    std::thread::spawn(move || {
        loop {
            let status = rpc.io.lock().ok().and_then(|mut io| io.as_mut().and_then(|io| io.child.as_mut().and_then(|child| child.try_wait().ok()))).flatten();
            if let Some(status) = status {
                rpc.died(exit_detail(status));
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    });
}

#[cfg(unix)]
fn exit_detail(status: std::process::ExitStatus) -> String {
    use std::os::unix::process::ExitStatusExt;
    match status.signal() {
        Some(signal) => format!("claude exited (signal {signal})"),
        None => format!("claude exited (code {})", status.code().unwrap_or(-1)),
    }
}
#[cfg(not(unix))]
fn exit_detail(status: std::process::ExitStatus) -> String {
    format!("claude exited (code {})", status.code().unwrap_or(-1))
}

fn cancel_request(fold: &Fold, id: &str) {
    if id.is_empty() {
        return;
    }
    let mut cancelled = Vec::new();
    if let Ok(mut state) = fold.state.lock() {
        state.withdrawn.insert(id.to_string());
        state.questions.remove(id);
        state.calls.remove(&format!("__ask:{id}"));
    }
    cancelled.push(id.to_string());
    for index in 0..8 {
        cancelled.push(format!("{id}:{index}"));
    }
    for request_id in cancelled {
        fold.emit(HarnessEvent::RequestCancelled { request_id, outcome: "Cancelled".into() });
    }
}

/// The rate limit event as the limits panel reads it: every window it lists, else the one it is about.
fn claude_limits(info: &Value) -> Value {
    let label = |key: &str| match key {
        "five_hour" => "5 hours".to_string(),
        "seven_day" => "7 days".to_string(),
        "seven_day_opus" => "7 days · Opus".to_string(),
        "seven_day_sonnet" => "7 days · Sonnet".to_string(),
        other => other.replace('_', " "),
    };
    let epoch = |value: Option<&Value>| {
        let number = num_of(value) as i64;
        if number <= 0 { Value::Null } else if number < 1_000_000_000_000 { json!(number * 1000) } else { json!(number) }
    };
    let share = |value: Option<&Value>| {
        value.and_then(Value::as_f64).map(|used| used.clamp(0.0, 1.0)).map(|used| json!(used)).unwrap_or(Value::Null)
    };
    let mut windows = Vec::new();
    if let Some(unified) = info.get("unifiedWindows").filter(|value| is_object(value)) {
        for (key, window) in unified.as_object().into_iter().flatten() {
            if !window.is_object() {
                continue;
            }
            windows.push(json!({"label": label(key), "used": share(window.get("utilization")), "resetsAt": epoch(window.get("resetsAt"))}));
        }
    }
    let kind = str_of(info.get("rateLimitType"));
    if windows.is_empty() && !kind.is_empty() {
        windows.push(json!({"label": label(&kind), "used": share(info.get("utilization")), "resetsAt": epoch(info.get("resetsAt"))}));
    }
    json!({
        "id": "claude",
        "source": "Claude Code",
        "provider": "Anthropic",
        "windows": windows,
        "limited": info.get("status").and_then(Value::as_str) == Some("rejected"),
        "at": now_ms(),
    })
}

/// The get_usage reply as the limits panel reads it: named windows, then at most 100 model windows.
fn claude_usage_limits(usage: &Value, at: i64) -> Option<Value> {
    if !usage.is_object() || usage.get("rate_limits_available").and_then(Value::as_bool) != Some(true) {
        return None;
    }
    let limits = usage.get("rate_limits")?.as_object()?;
    let mut windows = Vec::new();
    let mut limited = false;
    let mut add = |label: String, window: &Value| {
        let Some(window) = window.as_object() else { return };
        let used = window.get("utilization").and_then(Value::as_f64).filter(|value| value.is_finite());
        if used.is_some_and(|value| value >= 100.0) {
            limited = true;
        }
        let used = used.map(|value| json!(value.clamp(0.0, 100.0) / 100.0)).unwrap_or(Value::Null);
        let resets_at = window.get("resets_at").and_then(Value::as_str).and_then(iso_timestamp_ms).map(|value| json!(value)).unwrap_or(Value::Null);
        windows.push(json!({"label": label, "used": used, "resetsAt": resets_at}));
    };
    for (key, label) in [
        ("five_hour", "5 hours"),
        ("seven_day", "7 days"),
        ("seven_day_opus", "7 days · Opus"),
        ("seven_day_sonnet", "7 days · Sonnet"),
        ("seven_day_oauth_apps", "7 days · apps"),
    ] {
        if let Some(window) = limits.get(key) {
            add(label.to_string(), window);
        }
    }
    for model in limits.get("model_scoped").and_then(Value::as_array).into_iter().flatten().take(100) {
        if let Some(name) = model.get("display_name").and_then(Value::as_str).filter(|name| !name.is_empty()) {
            add(format!("7 days · {name}"), model);
        }
    }
    if windows.is_empty() {
        return None;
    }
    let mut account = json!({
        "id": "claude",
        "source": "Claude Code",
        "provider": "Anthropic",
        "windows": windows,
        "limited": limited,
        "at": at,
    });
    if let Some(plan) = usage.get("subscription_type").and_then(Value::as_str).filter(|plan| !plan.is_empty()) {
        account["plan"] = json!(plan);
    }
    Some(account)
}

/// An ISO-8601 timestamp with an explicit UTC offset, without adding a date dependency.
fn iso_timestamp_ms(text: &str) -> Option<i64> {
    let bytes = text.as_bytes();
    if bytes.len() < 20 || bytes[4] != b'-' || bytes[7] != b'-' || bytes[10] != b'T' || bytes[13] != b':' || bytes[16] != b':' {
        return None;
    }
    let number = |start: usize, end: usize| text.get(start..end)?.parse::<i64>().ok();
    let (year, month, day) = (number(0, 4)?, number(5, 7)?, number(8, 10)?);
    let (hour, minute, second) = (number(11, 13)?, number(14, 16)?, number(17, 19)?);
    if !(1..=12).contains(&month) || hour > 23 || minute > 59 || second > 59 {
        return None;
    }
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let month_days = [31, if leap { 29 } else { 28 }, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    if day < 1 || day > i64::from(month_days[(month - 1) as usize]) {
        return None;
    }
    let mut rest = 19;
    let mut millis = 0;
    if bytes.get(rest) == Some(&b'.') {
        rest += 1;
        let mut digits = 0;
        while bytes.get(rest).is_some_and(u8::is_ascii_digit) {
            if digits < 3 {
                millis = millis * 10 + i64::from(bytes[rest] - b'0');
            }
            digits += 1;
            rest += 1;
        }
        if digits == 0 {
            return None;
        }
        for _ in digits..3 {
            millis *= 10;
        }
    }
    let offset_minutes = match &text[rest..] {
        "Z" | "z" => 0,
        zone if zone.len() == 6 && matches!(zone.as_bytes()[0], b'+' | b'-') && zone.as_bytes()[3] == b':' => {
            let hours = zone[1..3].parse::<i64>().ok()?;
            let minutes = zone[4..6].parse::<i64>().ok()?;
            if hours > 23 || minutes > 59 {
                return None;
            }
            let total = hours.checked_mul(60)?.checked_add(minutes)?;
            if zone.starts_with('-') { -total } else { total }
        }
        _ => return None,
    };
    let (y, m) = if month <= 2 { (year - 1, month + 9) } else { (year, month - 3) };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let doy = (153 * m + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;
    days.checked_mul(86_400_000)?
        .checked_add(hour * 3_600_000 + minute * 60_000 + second * 1_000 + millis)?
        .checked_sub(offset_minutes * 60_000)
}
/// The state a resumed file supplies before the handshake: title, usage, cache and last todos.
struct Resumed {
    title: Option<String>,
    usage: crate::claude_sessions::UsageBaseline,
    todos: Option<Vec<crate::types::TodoItem>>,
    cache: Option<(i64, i64, i64)>,
}

impl ClaudeAdapter {
    fn resumed_state(&self, cwd: &Path, id: &str) -> Option<Resumed> {
        let file = session_file(cwd, id, &self.env)?;
        let entries = crate::claude_sessions::read_entries(&file);
        let meta = crate::claude_sessions::entries_meta(&entries, id)?;
        let usage = crate::claude_sessions::usage_baseline(&entries);
        let first = meta.first_prompt.chars().take(80).collect::<String>();
        let title = (meta.title != first).then_some(meta.title);
        let mut cache = None;
        for entry in &entries {
            if entry.get("type").and_then(Value::as_str) != Some("assistant") {
                continue;
            }
            let requested = entry.get("timestamp").and_then(crate::claude_sessions::timestamp_ms).unwrap_or(0);
            if requested > 0
                && let Some(ttl) = entry.get("message").and_then(|message| message.get("usage")).and_then(prompt_cache_ttl)
                && cache.is_none_or(|(_, _, at)| requested >= at)
            {
                cache = Some((ttl, requested + ttl, requested));
            }
        }
        Some(Resumed { title, usage, todos: crate::claude_sessions::latest_todos(&entries), cache })
    }

    /// One sessionless child answers both the list and the default; cached for minutes.
    fn probe(&self, cwd: &Path) -> Option<Probe> {
        if let Some(probe) = self.models.lock().ok()?.clone().filter(|probe| probe.at.elapsed() < MODEL_CACHE) {
            return Some(probe);
        }
        let mut args = STREAM_ARGS.map(str::to_string).to_vec();
        args.push("--no-session-persistence".to_string());
        let env = self.child_env(None);
        let (child, mut stdin, stdout) = spawn_child(&self.program, &args, cwd, &env).ok()?;
        let probe = self.probe_read(&mut stdin, stdout);
        child.terminate();
        let probe = probe?;
        if let Ok(mut held) = self.models.lock() {
            *held = Some(probe.clone());
        }
        Some(probe)
    }

    /// The initialize answer and the settings resolve a list and the model a new chat would start on.
    fn probe_read(&self, stdin: &mut std::process::ChildStdin, stdout: std::process::ChildStdout) -> Option<Probe> {
        let (tx, rx) = mpsc::channel::<Value>();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { break };
                if let Ok(frame) = serde_json::from_str::<Value>(&line)
                    && tx.send(frame).is_err()
                {
                    break;
                }
            }
        });
        let ask = |stdin: &mut std::process::ChildStdin, id: &str, request: Value| -> bool {
            let frame = json!({"type": "control_request", "request_id": id, "request": request});
            writeln!(stdin, "{frame}").is_ok() && stdin.flush().is_ok()
        };
        if !ask(stdin, "awui-0", json!({"subtype": "initialize"})) { return None }
        let init = wait_answer(&rx, "awui-0")?;
        if !ask(stdin, "awui-1", json!({"subtype": "get_settings"})) { return None }
        let settings = wait_answer(&rx, "awui-1").unwrap_or(Value::Null);
        let models: Vec<Value> = init.get("models").and_then(Value::as_array).into_iter().flatten().filter_map(model_info).collect();
        let effective = settings.get("effective").filter(|value| is_object(value)).cloned().unwrap_or(Value::Null);
        let applied = settings.get("applied").filter(|value| is_object(value));
        let named = {
            let named = str_of(effective.get("model"));
            if named.is_empty() { "default".to_string() } else { named }
        };
        // Settings may name a model by its full id; the picker knows it by its key.
        let model = models
            .iter()
            .find(|model| model.get("key").and_then(Value::as_str) == Some(&named))
            .or_else(|| models.iter().find(|model| model.get("id").and_then(Value::as_str) == Some(&named)))
            .and_then(|model| model.get("key").and_then(Value::as_str).map(str::to_string))
            .unwrap_or(named);
        let effort = {
            let effort = applied
                .and_then(|applied| applied.get("effort"))
                .map(|effort| str_of(Some(effort)))
                .or_else(|| effective.get("effortLevel").map(|level| str_of(Some(level))))
                .unwrap_or_default();
            if effort.is_empty() { Value::Null } else { json!(effort) }
        };
        Some(Probe { at: std::time::Instant::now(), models, default_model: json!({"model": model, "thinkingLevel": effort}) })
    }

    fn probe_usage_limits(&self, timeout: Duration) -> Option<Value> {
        if let Some((_, account)) = self.limits.lock().ok()?.clone().filter(|(at, _)| now_ms() - *at < USAGE_CACHE_MS) {
            return (!account.is_null()).then_some(account);
        }
        let env = self.child_env(None);
        let home = env.iter().find(|(name, _)| name == "HOME").map(|(_, home)| PathBuf::from(home)).unwrap_or_else(|| PathBuf::from("."));
        let mut args = self.prefix.clone();
        args.extend(STREAM_ARGS.map(str::to_string));
        args.extend(USAGE_PROBE_ARGS.map(str::to_string));
        let (child, stdin, stdout) = spawn_child(&self.program, &args, &home, &env).ok()?;
        let rpc = Arc::new(Rpc {
            io: Mutex::new(Some(Io { child: Some(child), stdin: Some(stdin) })),
            pending: Mutex::new(HashMap::new()),
            next: AtomicU64::new(0),
            exited: AtomicBool::new(false),
            stderr: Default::default(),
            exit_listeners: Mutex::new(Vec::new()),
            exit_message: Mutex::new(None),
            death_told: Default::default(),
        });
        // This probe emits no events. Its frames still pass through the ordinary reader and response unwrapping.
        let fold = Arc::new(Fold { state: Mutex::new(State::default()), events: { let (events, _rx) = tokio::sync::mpsc::unbounded_channel(); events }, compact: Mutex::new(None) });
        spawn_reader(Arc::clone(&rpc), stdout, fold);
        spawn_exit_watcher(Arc::clone(&rpc));
        let answer = (|| {
            rpc.request(json!({"subtype": "initialize"}), READY_TIMEOUT)?;
            rpc.request(json!({"subtype": "get_usage", "skip_behaviors": true}), timeout)
        })();
        rpc.kill();
        drop(rpc);
        let account = answer.ok().and_then(|usage| claude_usage_limits(&usage, now_ms())).unwrap_or(Value::Null);
        if let Ok(mut held) = self.limits.lock() {
            *held = Some((now_ms(), account.clone()));
        }
        (!account.is_null()).then_some(account)
    }

}

/// One control answer's payload from a probe channel, until the deadline.
fn wait_answer(rx: &mpsc::Receiver<Value>, id: &str) -> Option<Value> {
    let deadline = std::time::Instant::now() + READY_TIMEOUT;
    loop {
        let left = deadline.saturating_duration_since(std::time::Instant::now());
        if left.is_zero() { return None }
        let Ok(frame) = rx.recv_timeout(left) else { return None };
        let Some(answer) = frame.get("response") else { continue };
        if answer.get("request_id").and_then(Value::as_str) != Some(id) { continue }
        if answer.get("subtype").and_then(Value::as_str) != Some("success") { return Some(Value::Null) }
        return Some(answer.get("response").cloned().unwrap_or(Value::Null));
    }
}

/// One open chat behind the trait.
pub struct ClaudeChat {
    native_id: Arc<Mutex<String>>,
    rpc: Arc<Rpc>,
    fold: Arc<Fold>,
    cwd: PathBuf,
    env: awui_core::user_config::EnvMap,
    cache_file: Mutex<Option<PathBuf>>,
    /// False while a reopened chat's child is still starting: whatever needs the child waits here.
    ready: crate::deferred::Ready,
}
impl ClaudeChat {
    fn detached(session: String, events: tokio::sync::mpsc::UnboundedSender<HarnessEvent>) -> ClaudeChat {
        let rpc = Arc::new(Rpc {
            io: Mutex::new(None),
            pending: Mutex::new(HashMap::new()),
            next: AtomicU64::new(0),
            exited: AtomicBool::new(true),
            stderr: Default::default(),
            exit_listeners: Mutex::new(Vec::new()),
            exit_message: Mutex::new(None),
            death_told: Default::default(),
        });
        let fold = Arc::new(Fold { state: Mutex::new(State { session: session.clone(), permission_mode: "default".to_string(), ..State::default() }), events: events.clone(), compact: Mutex::new(None) });
        ClaudeChat { native_id: Arc::new(Mutex::new(session)), rpc, fold, cwd: PathBuf::new(), env: Default::default(), cache_file: Mutex::new(None), ready: Arc::new((Mutex::new(true), Condvar::new())) }
    }

    fn session(&self) -> String {
        self.native_id.lock().map(|id| id.clone()).unwrap_or_default()
    }

    /// Queue before the write: the CLI may acknowledge a short fake turn before this method returns.
    fn queue_prompt(&self, text: String, images: &[Value], steer: bool) -> bool {
        crate::deferred::wait_ready(&self.ready);
        let content = match user_content(&text, images) {
            Ok(content) => content,
            Err(text) => { self.fold.emit(HarnessEvent::Notice { level: NoticeLevel::Error, text }); return false }
        };
        let uuid = crate::chats::uuid_v4();
        if let Ok(mut state) = self.fold.state.lock() {
            state.queued.push((uuid.clone(), text.clone(), steer));
            let event = state.queue_event();
            drop(state);
            self.fold.emit(event);
        }
        if let Err(error) = self.send_with_id(content, steer.then_some("next"), &uuid) {
            if let Ok(mut state) = self.fold.state.lock() {
                state.queued.retain(|(id, _, _)| id != &uuid);
                let event = state.queue_event();
                drop(state);
                self.fold.emit(event);
            }
            self.fail_write(error);
            return false;
        }
        true
    }

    /// Write one user frame; `priority` marks a steer to land inside the run.
    fn send(&self, text: &str, priority: Option<&str>) -> Result<(), String> {
        self.send_with_id(json!(text), priority, &crate::chats::uuid_v4())
    }

    fn send_with_id(&self, content: Value, priority: Option<&str>, uuid: &str) -> Result<(), String> {
        let mut frame = json!({
            "type": "user",
            "message": { "role": "user", "content": content },
            "parent_tool_use_id": Value::Null,
            "session_id": self.session(),
            "uuid": uuid,
        });
        if let Some(priority) = priority {
            frame["priority"] = json!(priority);
        }
        self.rpc.write(&frame)
    }

    /// A frame the dead child never took: say why and end the run `send_as` started.
    fn fail_write(&self, error: String) {
        self.fold.emit(HarnessEvent::Notice { level: NoticeLevel::Error, text: error });
        self.fold.emit(HarnessEvent::Settled);
    }

    fn history_file(&self, id: &str) -> Option<PathBuf> {
        if let Some(file) = self.cache_file.lock().ok()?.clone() {
            return Some(file);
        }
        let file = session_file(&self.cwd, id, &self.env)?;
        if let Ok(mut cached) = self.cache_file.lock() {
            *cached = Some(file.clone());
        }
        Some(file)
    }
}

/// User message content for the API: image blocks first, then the text.
fn user_content(text: &str, images: &[Value]) -> Result<Value, String> {
    if images.is_empty() { return Ok(json!(text)) }
    let mut blocks = crate::types::inline_images(images)?.into_iter()
        .map(|image| json!({ "type": "image", "source": { "type": "base64", "media_type": image.mime_type, "data": image.data } })).collect::<Vec<_>>();
    blocks.push(json!({ "type": "text", "text": text }));
    Ok(Value::Array(blocks))
}

impl LiveChat for ClaudeChat {
    fn todos(&self) -> Vec<crate::types::TodoItem> {
        self.fold.with(|state| state.todos.clone())
    }
    fn native_id(&self) -> String {
        self.session()
    }
    fn prompt(&self, text: String, source: Option<&'static str>) { self.prompt_with_images(text, source, Vec::new()) }
    fn prompt_with_images(&self, text: String, _source: Option<&'static str>, images: Vec<Value>) {
        crate::deferred::wait_ready(&self.ready);
        // /compact is the CLI's own command, not a prompt to enqueue behind the running turn.
        if text.starts_with("/compact") {
            if let Err(error) = self.send(&text, None) { self.fail_write(error); }
            return;
        }
        if self.fold.with(|state| state.running) {
            // A prompt while one runs is the chat's own follow-up; the reference's prompt never rejects.
            self.follow_up_with_images(text, images);
            return;
        }
        let content = match user_content(&text, &images) {
            Ok(content) => content,
            Err(message) => {
                self.fold.emit(HarnessEvent::Rejected { message: message.clone() });
                return self.fail_write(message);
            }
        };
        if let Err(error) = self.send_with_id(content, None, &crate::chats::uuid_v4()) { self.fail_write(error); }
    }
    fn steer(&self, text: String) -> bool { self.queue_prompt(text, &[], true) }
    fn follow_up(&self, text: String) -> bool { self.queue_prompt(text, &[], false) }
    fn steer_with_images(&self, text: String, images: Vec<Value>) -> bool { self.queue_prompt(text, &images, true) }
    fn follow_up_with_images(&self, text: String, images: Vec<Value>) -> bool { self.queue_prompt(text, &images, false) }
    fn replace_queue(&self, steering: &[String], follow_up: &[String]) -> bool {
        crate::deferred::wait_ready(&self.ready);
        let old: Vec<String> = self.fold.state.lock().map(|mut state| std::mem::take(&mut state.queued).into_iter().map(|(uuid, _, _)| uuid).collect()).unwrap_or_default();
        for uuid in old {
            let _ = self.rpc.request(json!({"subtype": "cancel_async_message", "message_uuid": uuid}), Duration::from_secs(10));
        }
        // Publish the replacement before any prompt can replay. An early replay must see this row.
        let mut pending = Vec::new();
        for text in steering { pending.push((crate::chats::uuid_v4(), text.clone(), true)); }
        for text in follow_up { pending.push((crate::chats::uuid_v4(), text.clone(), false)); }
        if let Ok(mut state) = self.fold.state.lock() {
            state.queued = pending.clone();
            let event = state.queue_event();
            drop(state);
            self.fold.emit(event);
        }
        for (uuid, text, steer) in pending {
            if let Err(error) = self.send_with_id(json!(text), steer.then_some("next"), &uuid) {
                self.fail_write(error);
                return false;
            }
        }
        true
    }
    fn stop(&self) {
        let old: Vec<String> = self.fold.state.lock().map(|mut state| std::mem::take(&mut state.queued).into_iter().map(|(uuid, _, _)| uuid).collect()).unwrap_or_default();
        if !old.is_empty() {
            let event = self.fold.with(State::queue_event);
            self.fold.emit(event);
        }
        for uuid in old {
            let _ = self.rpc.request(json!({"subtype": "cancel_async_message", "message_uuid": uuid}), Duration::from_secs(5));
        }
        let running = self.fold.with(|state| state.running);
        let _ = self.rpc.request(json!({"subtype": "interrupt"}), Duration::from_secs(10));
        if !running {
            self.fold.emit(HarnessEvent::Settled);
        }
    }
    fn compact(&self, instructions: Option<&str>) -> bool {
        crate::deferred::wait_ready(&self.ready);
        if self.rpc.exited.load(Ordering::SeqCst) {
            return false;
        }
        let done = Arc::new((Mutex::new(false), Condvar::new()));
        if let Ok(mut held) = self.fold.compact.lock() {
            *held = Some(Arc::clone(&done));
        }
        if let Err(error) = self.send(&format!("/compact{}", instructions.map(|text| format!(" {text}")).unwrap_or_default()), None) {
            if let Ok(mut held) = self.fold.compact.lock() { *held = None; }
            self.fold.emit(HarnessEvent::Notice { level: NoticeLevel::Error, text: error });
            return false;
        }
        let (lock, wake) = &*done;
        let Ok(mut flag) = lock.lock() else { return false };
        let deadline = std::time::Instant::now() + Duration::from_secs(180);
        loop {
            if *flag {
                return true;
            }
            // A dead child never sends the compact boundary: stop waiting instead of sitting out the 180 s bound.
            if self.rpc.exited.load(Ordering::SeqCst) {
                return false;
            }
            let left = deadline.saturating_duration_since(std::time::Instant::now());
            if left.is_zero() {
                return false;
            }
            let Ok((guard, _)) = wake.wait_timeout(flag, left.min(Duration::from_millis(100))) else { return false };
            flag = guard;
        }
    }
    fn rename(&self, name: &str) -> bool {
        crate::deferred::wait_ready(&self.ready);
        if name.trim().is_empty() {
            return false;
        }
        if self.rpc.request(json!({"subtype": "rename_session", "title": name}), Duration::from_secs(10)).is_err() {
            return false;
        }
        if let Ok(mut state) = self.fold.state.lock() {
            state.title = Some(name.to_string());
        }
        true
    }
    fn history(&self) -> Vec<Value> {
        let id = self.session();
        let Some(file) = self.history_file(&id) else { return Vec::new() };
        crate::claude_sessions::session_items_file(&file).unwrap_or_default()
    }
    fn commands(&self) -> Vec<Value> {
        crate::deferred::wait_ready(&self.ready);
        self.fold.with(|state| state.commands.clone())
    }
    fn models(&self) -> Option<Value> {
        let models = self.fold.with(|state| state.models.clone());
        (!models.is_empty()).then_some(Value::Array(models))
    }
    fn refresh_models(&self) -> bool {
        crate::deferred::wait_ready(&self.ready);
        let Ok(answer) = self.rpc.request(json!({"subtype": "list_models"}), Duration::from_secs(10)) else { return false };
        let raw = if let Some(models) = answer.get("models") { models.clone() } else { answer };
        let Some(raw) = raw.as_array() else { return false };
        let models: Vec<Value> = raw.iter().filter_map(model_info).collect();
        if models.is_empty() {
            return false;
        }
        let auto = auto_models(raw);
        if let Ok(mut state) = self.fold.state.lock() {
            state.models = models;
            state.auto_models = auto;
        }
        read_context(&self.rpc, &self.fold);
        true
    }
    fn config(&self) -> Option<Value> {
        Some(self.fold.with(State::config))
    }
    /// Claude Code is asked, and what it answered last stands when it does not.
    fn context_quick(&self) -> Option<Value> {
        read_context(&self.rpc, &self.fold);
        self.context()
    }
    fn context(&self) -> Option<Value> {
        self.fold.with(|state| state.context.clone())
    }
    fn usage(&self) -> Option<Value> {
        self.fold.with(|state| {
            let cache = state.cache.map(|(ttl, at, _)| (ttl, at));
            Some(state.usage.value(cache.as_ref()))
        })
    }
    fn set_permission_mode(&self, mode: &str) -> bool {
        crate::deferred::wait_ready(&self.ready);
        let offered = self.fold.with(|state| state.permission_modes().iter().any(|entry| entry.get("id").and_then(Value::as_str) == Some(mode)));
        if !offered {
            return false;
        }
        match self.rpc.request(json!({"subtype": "set_permission_mode", "mode": mode}), Duration::from_secs(10)) {
            Ok(answer) => {
                let applied = {
                    let mode = str_of(answer.get("mode"));
                    if mode.is_empty() { mode_hint().to_string() } else { mode }
                };
                self.fold.note_permission_mode(&applied);
                true
            }
            Err(_) => false,
        }
    }
    fn set_config(&self, patch: &Value) -> bool {
        crate::deferred::wait_ready(&self.ready);
        if patch.get("permissionMode").and_then(Value::as_str).is_some_and(|mode| !self.set_permission_mode(mode)) { return false }
        if let Some(model_value) = patch.get("model").and_then(Value::as_str) {
            if self.rpc.request(json!({"subtype": "set_model", "model": model_value}), Duration::from_secs(10)).is_err() {
                return false;
            }
            if let Ok(mut state) = self.fold.state.lock() {
                state.model = Some(model_value.to_string());
            }
        }
        if let Some(level) = patch.get("thinkingLevel").and_then(Value::as_str) {
            let listed = self.fold.with(|state| state.levels().iter().any(|entry| entry == level));
            if !listed {
                return false;
            }
            if self.rpc.request(json!({"subtype": "apply_flag_settings", "settings": {"effortLevel": level}}), Duration::from_secs(10)).is_err() {
                return false;
            }
        }
        if patch.get("model").is_some() || patch.get("thinkingLevel").is_some() {
            let _ = read_settings(&self.rpc, &self.fold);
            read_context(&self.rpc, &self.fold);
        }
        true
    }
    fn respond(&self, request_id: &str, answer: Value) {
        // A question set's answer: record it and open the next, or hand the whole set back.
        let question = request_id.rsplit_once(':').and_then(|(id, index)| {
            let index: usize = index.parse().ok()?;
            Some((id.to_string(), index))
        });
        if let Some((id, index)) = question
            && self.fold.with(|state| state.questions.contains_key(&id))
        {
            let value = answer.get("value").and_then(Value::as_str).unwrap_or("").to_string();
            let next = {
                let Ok(mut state) = self.fold.state.lock() else { return };
                let Some((input, answers, at)) = state.questions.get_mut(&id) else { return };
                let question = input.get("questions").and_then(Value::as_array).and_then(|questions| questions.get(index)).cloned().unwrap_or(Value::Null);
                answers.insert(str_of(question.get("question")), json!(value));
                *at = index + 1;
                let total = input.get("questions").and_then(Value::as_array).map(|questions| questions.len()).unwrap_or(0);
                if index + 1 < total {
                    Some((input.get("questions").and_then(Value::as_array).cloned().unwrap_or_default(), index + 1))
                } else {
                    let answers = Value::Object(answers.clone());
                    let mut updated = input.clone();
                    updated["answers"] = answers;
                    state.questions.remove(&id);
                    self.rpc.respond(&id, Some(json!({"behavior": "allow", "updatedInput": updated})), None);
                    None
                }
            };
            if let Some((questions, at)) = next {
                self.fold.open_question(&id, &questions, at);
            }
            return;
        }
        if self.fold.with(|state| state.withdrawn.contains(request_id)) {
            return;
        }
        let value = answer.get("value").and_then(Value::as_str).unwrap_or("");
        if value == ALLOW_ONCE || value == ALLOW_SESSION {
            let held = self.fold.state.lock().ok().and_then(|mut state| state.calls.remove(&format!("__ask:{request_id}")));
            let (input, suggestions) = held
                .and_then(|(_, held)| Some((held.get("input")?.clone(), held.get("suggestions")?.as_array().cloned().unwrap_or_default())))
                .unwrap_or((json!({}), Vec::new()));
            let mut response = json!({"behavior": "allow", "updatedInput": input});
            if value == ALLOW_SESSION {
                let updated: Vec<Value> = suggestions.into_iter().map(|mut suggestion| {
                    if let Some(object) = suggestion.as_object_mut() {
                        object.insert("destination".to_string(), json!("session"));
                    }
                    suggestion
                }).collect();
                response["updatedPermissions"] = json!(updated);
            }
            self.rpc.respond(request_id, Some(response), None);
        } else {
            let cancelled = answer.get("kind").and_then(Value::as_str) == Some("cancel");
            let mut response = json!({"behavior": "deny", "message": if cancelled { "Cancelled in awui" } else { "Denied in awui" }});
            if cancelled {
                response["interrupt"] = json!(true);
            }
            self.rpc.respond(request_id, Some(response), None);
        }
    }
    fn dispose(&self) {
        self.rpc.kill();
        if let Some(signal) = self.fold.compact.lock().ok().and_then(|mut signal| signal.take()) {
            let (lock, wake) = &*signal;
            if let Ok(mut done) = lock.lock() {
                *done = true;
                wake.notify_all();
            }
        }
    }
}

fn mode_hint() -> &'static str {
    ""
}

fn auto_models(raw: &[Value]) -> std::collections::HashSet<String> {
    let mut keys = std::collections::HashSet::new();
    for model in raw {
        if model.get("supportsAutoMode").and_then(Value::as_bool) != Some(true) {
            continue;
        }
        for key in ["value", "resolvedModel"] {
            if let Some(value) = model.get(key).and_then(Value::as_str).filter(|value| !value.is_empty()) {
                keys.insert(value.to_string());
            }
        }
    }
    keys
}

/// What a resumed file already says about the session: usage, todos and the cache's clock.
fn resume_state(fold: &Fold, resumed: Resumed) {
    let Ok(mut state) = fold.state.lock() else { return };
    state.title = resumed.title;
    state.usage.turns = resumed.usage.turns;
    state.usage.steps = resumed.usage.steps;
    state.usage.input = resumed.usage.input;
    state.usage.cached_input = resumed.usage.cached_input;
    state.usage.cache_write = resumed.usage.cache_write;
    state.usage.output = resumed.usage.output;
    state.usage.cost = resumed.usage.cost;
    state.todos = resumed.todos.unwrap_or_default();
    state.cache = resumed.cache;
}

/// The handshake: the initialize answer, then settings and context, then the session's name.
fn start(rpc: &Rpc, fold: &Fold, session: &str, options: &OpenChat) -> Result<(), String> {
    let mut hello = json!({"subtype": "initialize"});
    if options.suggest { hello["promptSuggestions"] = json!(true); }
    let init = rpc.request(hello, READY_TIMEOUT)?;
    let init = if init.is_object() { init } else { json!({}) };
    let raw_models = init.get("models").and_then(Value::as_array).cloned().unwrap_or_default();
    let models: Vec<Value> = raw_models.iter().filter_map(model_info).collect();
    let auto = auto_models(&raw_models);
    let mode = str_of(init.get("current_permission_mode"));
    let mode = if mode.is_empty() { "default".to_string() } else { mode };
    // The mode the person picked in this session, before anything can run under the CLI's own. One it refuses (an
    // organisation's policy, a model without auto mode) leaves it in its own, which the picker then shows.
    let mode = match options.permission_mode.as_ref().filter(|kept| **kept != mode) {
        Some(kept) if rpc.request(json!({"subtype": "set_permission_mode", "mode": kept}), Duration::from_secs(10)).is_ok() => kept.clone(),
        _ => mode,
    };
    let commands: Vec<Value> = init.get("commands").and_then(Value::as_array).into_iter().flatten().filter_map(command_info).collect();
    if let Ok(mut state) = fold.state.lock() {
        state.models = models;
        state.auto_models = auto;
        state.commands = commands;
        state.permission_mode = mode;
    }
    if rpc.exited.load(Ordering::SeqCst) {
        return Err(match rpc.reason() { Some(reason) => format!("claude stopped during startup: {reason}"), None => "claude stopped during startup".to_string() });
    }
    // Thinking is omitted from the stream unless asked for; summaries are what the TUI shows.
    let _ = rpc.request(json!({"subtype": "set_max_thinking_tokens", "max_thinking_tokens": Value::Null, "thinking_display": "summarized"}), Duration::from_secs(10));
    let initial_settings = read_settings(rpc, fold);
    if let Ok(mut state) = fold.state.lock()
        && let Some(model) = initial_settings.as_ref().and_then(|settings| settings.get("model")).and_then(Value::as_str)
    {
        let resolved = state.models.iter().find(|choice| choice.get("id").and_then(Value::as_str) == Some(model))
            .and_then(|choice| choice.get("key").and_then(Value::as_str)).unwrap_or(model);
        state.model = Some(resolved.to_string());
    }
    if let Ok(mut state) = fold.state.lock()
        && state.model.as_deref().is_none_or(|model| model.is_empty())
    {
        state.model = Some("default".to_string());
    }
    read_context(rpc, fold);
    // A child may exit after initialize, settings, or the context request. Never hand out a live
    // session on a closed control wire merely because startup's earlier RPC replies looked valid.
    if rpc.exited.load(Ordering::SeqCst) {
        let error = rpc.exit_message.lock().ok().and_then(|message| message.clone()).unwrap_or_else(|| "claude stopped during startup".to_string());
        return Err(error);
    }
    fold.emit(HarnessEvent::Session { native_id: session.to_string() });
    Ok(())
}

/// Ask for the context again once it has changed (a run ended, a compaction), without holding the reader: the answer
/// comes in through it. The chat is told when it is here, since the frame that ended the run was handled before it.
fn refresh_context(rpc: &Arc<Rpc>, fold: &Arc<Fold>) {
    let (rpc, fold) = (Arc::clone(rpc), Arc::clone(fold));
    std::thread::spawn(move || {
        read_context(&rpc, &fold);
        fold.emit(HarnessEvent::ContextChanged);
    });
}

/// The CLI's own context reading: deferred tools and free space claim no used room.
fn read_context(rpc: &Rpc, fold: &Fold) {
    let Ok(usage) = rpc.request(json!({"subtype": "get_context_usage", "detail": "summary"}), Duration::from_secs(10)) else { return };
    let window = num_of(usage.get("maxTokens"));
    let tokens = num_of(usage.get("totalTokens"));
    let categories: Vec<Value> = usage.get("categories").and_then(Value::as_array).into_iter().flatten().filter(|category|
        category.get("kind").and_then(Value::as_str) == Some("used") && num_of(category.get("tokens")) > 0.0).map(|category| {
        let label = str_of(category.get("name"));
        let id = label.to_ascii_lowercase().chars().map(|ch| if ch.is_ascii_alphanumeric() { ch } else { '-' }).collect::<String>();
        json!({"id": id.split('-').filter(|part| !part.is_empty()).collect::<Vec<_>>().join("-"), "label": label, "tokens": category.get("tokens").and_then(Value::as_u64)})
    }).collect();
    let context = json!({"tokens": (tokens > 0.0).then_some(tokens as u64), "window": (window > 0.0).then_some(window as u64), "percent": (window > 0.0).then_some(tokens / window * 100.0), "categories": categories});
    if let Ok(mut state) = fold.state.lock() { state.context = Some(context); }
}

/// The settings in force: `applied.effort` is the effort the model really runs at.
fn read_settings(rpc: &Rpc, fold: &Fold) -> Option<Value> {
    let settings = rpc.request(json!({"subtype": "get_settings"}), Duration::from_secs(10)).ok()?;
    let effective = settings.get("effective").filter(|value| is_object(value)).cloned().unwrap_or(Value::Null);
    let applied = settings.get("applied").filter(|value| is_object(value));
    let effort = applied.and_then(|applied| applied.get("effort")).map(|effort| str_of(Some(effort))).or_else(|| effective.get("effortLevel").map(|level| str_of(Some(level)))).unwrap_or_default();
    if let Ok(mut state) = fold.state.lock() {
        state.effort = (!effort.is_empty()).then_some(effort);
    }
    Some(effective)
}

/// The adapter on the scripted CLI, for this file's tests and the ones that drive a whole chat.
#[cfg(test)]
impl ClaudeAdapter {
    pub(crate) fn fixture(env: awui_core::user_config::EnvMap) -> Self {
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/fake-claude.mjs");
        Self {
            id: "claude".to_string(),
            display_name: "Claude Code".to_string(),
            program: "node".to_string(),
            prefix: vec![fixture.to_string_lossy().to_string()],
            env: env,
            meta_cache: Mutex::new(crate::jsonl::FoldStore::new("claude-meta", crate::claude_sessions::META_FOLD_SHAPE)),
            models: Mutex::new(None),
            limits: Mutex::new(None),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chats::{Chat, Chats, Status};

    struct Fixture {
        scratch: crate::testing::Scratch,
    }
    impl Fixture {
        fn new(label: &str) -> Fixture {
            let scratch = crate::testing::Scratch::new(label);
            std::fs::create_dir_all(scratch.path.join("proj")).unwrap();
            Fixture { scratch }
        }
        fn project(&self) -> PathBuf {
            self.scratch.path.join("proj")
        }
        fn state(&self) -> PathBuf {
            self.scratch.path.join("state.json")
        }
        fn env(&self, extra: &[(&str, &str)]) -> awui_core::user_config::EnvMap {
            let claude = self.scratch.path.join(".claude");
            let mut pairs = vec![
                ("CLAUDE_CONFIG_DIR".to_string(), claude.to_string_lossy().to_string()),
                ("FAKE_CLAUDE_STATE".to_string(), self.state().to_string_lossy().to_string()),
                ("CLAUDECODE".to_string(), "1".to_string()),
            ];
            for (name, value) in extra {
                pairs.push((name.to_string(), value.to_string()));
            }
            awui_core::user_config::EnvMap(pairs)
        }
        fn adapter(&self) -> ClaudeAdapter {
            self.adapter_with(&[])
        }
        fn adapter_with(&self, extra: &[(&str, &str)]) -> ClaudeAdapter {
            ClaudeAdapter::fixture(self.env(extra))
        }
        fn record(&self, key: &str) -> Vec<Value> {
            std::fs::read_to_string(self.state())
                .ok()
                .and_then(|text| serde_json::from_str::<Value>(&text).ok())
                .and_then(|state| state.get(key).and_then(Value::as_array).cloned())
                .unwrap_or_default()
        }
    }
    fn workspace(path: &Path) -> awui_core::workspaces::WorkspaceInfo {
        awui_core::workspaces::WorkspaceInfo { id: "w".to_string(), path: path.to_string_lossy().to_string(), name: "proj".to_string(), direnv: None }
    }
    async fn until(check: impl Fn() -> bool) {
        let deadline = std::time::Instant::now() + Duration::from_secs(20);
        while !check() {
            assert!(std::time::Instant::now() < deadline, "condition was not reached");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }
    /// The chat's own native session, without the harness prefix the session id carries.
    fn native_of(chat: &Chat) -> String {
        chat.session_id().map(|id| id.strip_prefix("claude:").map(str::to_string).unwrap_or(id)).unwrap_or_default()
    }
    fn answered(chat: &Chat, text: &str) -> bool {
        chat.items().iter().any(|item| item.get("kind").and_then(Value::as_str) == Some("assistant")
            && item.get("text").and_then(Value::as_str).is_some_and(|said| said.contains(text)))
    }

    /// Recorded from Claude Code: a Read answers 13 ms after its call, before the call's own `message_stop`.
    #[tokio::test]
    async fn a_result_that_beats_the_end_of_its_call_is_told_after_the_start() {
        let (events, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let chat = ClaudeChat::detached("s".to_string(), events);
        chat.fold.on_stream_event(&json!({"type": "message_start", "message": {"model": "haiku"}}));
        chat.fold.on_assistant(&json!({"message": {"content": [{"type": "tool_use", "id": "t1", "name": "Read", "input": {"file_path": "a"}}]}}));
        chat.fold.on_user(&json!({"message": {"content": [{"type": "tool_result", "tool_use_id": "t1", "content": "text"}]}}));
        chat.fold.on_stream_event(&json!({"type": "message_stop"}));
        let mut order = Vec::new();
        while let Ok(event) = rx.try_recv() {
            match event {
                HarnessEvent::ToolStart { tool_call_id, .. } => order.push(format!("start {tool_call_id}")),
                HarnessEvent::ToolEnd { tool_call_id, output, .. } => order.push(format!("end {tool_call_id} {output}")),
                _ => {}
            }
        }
        assert_eq!(order, ["start t1", "end t1 text"]);
    }

    #[test]
    fn usage_limits_accepts_only_a_plan_with_windows_and_parses_its_offsets() {
        assert_eq!(claude_usage_limits(&json!({"subscription_type": "pro", "rate_limits_available": false, "rate_limits": null}), 1), None);
        assert_eq!(claude_usage_limits(&json!({"rate_limits_available": true, "rate_limits": {"iguana_necktie": {"utilization": 0}}}), 1), None);
        let account = claude_usage_limits(&json!({
            "subscription_type": "pro",
            "rate_limits_available": true,
            "rate_limits": {
                "seven_day": {"utilization": 150, "resets_at": "2026-10-12T18:29:59.775244-04:30"},
                "seven_day_sonnet": {"utilization": -1, "resets_at": null},
            },
        }), 1).unwrap();
        assert_eq!(account["limited"], true);
        assert_eq!(account["plan"], "pro");
        assert_eq!(account["windows"][0], json!({"label": "7 days", "used": 1.0, "resetsAt": 1791845999775_i64}));
        assert_eq!(account["windows"][1], json!({"label": "7 days · Sonnet", "used": 0.0, "resetsAt": Value::Null}));
        assert_eq!(iso_timestamp_ms("2026-02-29T00:00:00Z"), None);
        assert_eq!(iso_timestamp_ms("2026-10-19T17:59:59+00:00"), Some(1792432799000));
    }

    #[test]
    fn usage_limits_reads_the_real_fake_claude_child_once_and_reaps_it() {
        let fixture = Fixture::new("claude-usage");
        let adapter = fixture.adapter_with(&[("HOME", fixture.scratch.path.to_str().unwrap())]);
        let account = adapter.usage_limits().expect("the fixture's get_usage reply");
        assert_eq!(account["id"], "claude");
        assert_eq!(account["source"], "Claude Code");
        assert_eq!(account["provider"], "Anthropic");
        assert_eq!(account["plan"], "pro");
        assert_eq!(account["limited"], false);
        assert_eq!(account["at"].as_i64().is_some_and(|at| at > 0), true);
        assert_eq!(account["windows"], json!([
            {"label": "5 hours", "used": 0.7, "resetsAt": 1791845999775_i64},
            {"label": "7 days", "used": 0.1, "resetsAt": 1792432799000_i64},
            {"label": "7 days · Fable", "used": 0.05, "resetsAt": Value::Null},
        ]));
        assert_eq!(account.to_string().contains("someone@example.com"), false);
        assert!(adapter.usage_limits().is_some());
        assert_eq!(fixture.record("args").len(), 1, "a warm cache starts no second child");
        assert_eq!(fixture.record("inits"), vec![json!(fixture.scratch.path.to_string_lossy())]);
        let usage = &fixture.record("usage")[0];
        assert_eq!(usage["skip_behaviors"], true);
        let argv = usage["args"].as_array().unwrap();
        let expected: Vec<Value> = STREAM_ARGS.iter().chain(USAGE_PROBE_ARGS.iter()).map(|arg| arg.to_string()).map(|arg| json!(arg)).collect();
        assert_eq!(argv, &expected);
        assert_eq!(fixture.record("models"), Vec::<Value>::new());
    }

    #[tokio::test]
    async fn usage_limits_works_from_a_current_thread_runtime() {
        let fixture = Fixture::new("claude-usage-runtime");
        let adapter = fixture.adapter();
        let account = tokio::task::spawn_blocking(move || adapter.usage_limits()).await.unwrap().expect("the child answered");
        assert_eq!(account["plan"], "pro");
        assert_eq!(fixture.record("usage").len(), 1);
    }

    #[test]
    fn usage_limits_a_silent_request_is_killed_after_its_bound() {
        let fixture = Fixture::new("claude-usage-timeout");
        let script = fixture.scratch.path.join("silent-usage.mjs");
        std::fs::write(&script, r#"
import readline from "node:readline";
readline.createInterface({ input: process.stdin }).on("line", (line) => {
  const frame = JSON.parse(line);
  if (frame.type !== "control_request" || frame.request.subtype !== "initialize") return;
  process.stdout.write(JSON.stringify({ type: "control_response", response: { subtype: "success", request_id: frame.request_id, response: {} } }) + "\n");
});
setTimeout(() => {}, 10_000);
"#).unwrap();
        let adapter = ClaudeAdapter { program: "node".to_string(), prefix: vec![script.to_string_lossy().to_string()], ..fixture.adapter() };
        let start = std::time::Instant::now();
        assert_eq!(adapter.probe_usage_limits(Duration::from_secs(1)), None);
        assert!(start.elapsed() < Duration::from_secs(5), "the request was not killed at its deadline");
    }

    #[test]
    fn usage_limits_a_refused_answer_returns_none() {
        let fixture = Fixture::new("claude-usage-fail");
        let script = fixture.scratch.path.join("no-usage.mjs");
        std::fs::write(&script, r#"
import readline from "node:readline";
readline.createInterface({ input: process.stdin }).on("line", (line) => {
  const frame = JSON.parse(line);
  if (frame.type !== "control_request") return;
  const response = frame.request.subtype === "initialize"
    ? {}
    : { subscription_type: "pro", rate_limits_available: false, rate_limits: null };
  process.stdout.write(JSON.stringify({ type: "control_response", response: { subtype: "success", request_id: frame.request_id, response } }) + "\n");
});
"#).unwrap();
        let adapter = ClaudeAdapter { program: "node".to_string(), prefix: vec![script.to_string_lossy().to_string()], ..fixture.adapter() };
        assert_eq!(adapter.usage_limits(), None);
        assert_eq!(adapter.usage_limits(), None, "an empty answer is cached too");
    }

    #[test]
    fn usage_limits_a_non_json_invalid_answer_returns_none() {
        let fixture = Fixture::new("claude-usage-invalid");
        let script = fixture.scratch.path.join("invalid-usage.mjs");
        std::fs::write(&script, r#"
console.log("not-json");
import readline from "node:readline";
readline.createInterface({ input: process.stdin }).on("line", (line) => {
  const frame = JSON.parse(line);
  if (frame.type !== "control_request") return;
  const response = frame.request.subtype === "initialize" ? {} : { rate_limits_available: false, rate_limits: null };
  process.stdout.write(JSON.stringify({ type: "control_response", response: { subtype: "success", request_id: frame.request_id, response } }) + "\n");
});
"#).unwrap();
        let adapter = ClaudeAdapter { program: "node".to_string(), prefix: vec![script.to_string_lossy().to_string()], ..fixture.adapter() };
        assert_eq!(adapter.usage_limits(), None);
    }
    /// Open through the registry: a real child whose events the chat folds into awui's own items.
    async fn open(adapter: &ClaudeAdapter, cwd: &Path, options: crate::types::OpenChat) -> Arc<Chat> {
        let chats = Chats::new();
        chats.create_with_options(adapter, workspace(cwd), None, Vec::new(), Some(options))
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn opens_with_its_own_session_and_streams_a_turn_with_thinking_and_usage() {
        let fixture = Fixture::new("claude-open");
        let adapter = fixture.adapter();
        let chat = open(&adapter, &fixture.project(), crate::types::OpenChat::default()).await;
        let deadline = std::time::Instant::now() + Duration::from_secs(20);
        while chat.session_id().is_none() {
            assert!(std::time::Instant::now() < deadline, "session id never arrived; status={:?} items={:?}", chat.status(), chat.items());
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        let session = chat.session_id().unwrap();
        assert!(session.strip_prefix("claude:").unwrap().len() == 36, "session was {session}");
        chat.send("hello there");
        while chat.status() != Status::Idle {
            assert!(std::time::Instant::now() < deadline, "turn never settled; status={:?} session={:?} usage={:?} items={:?}", chat.status(), chat.session_id(), chat.snapshot().get("usage"), chat.items());
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        let kinds: Vec<String> = chat.items().iter().filter_map(|item| item.get("kind").and_then(Value::as_str).map(str::to_string)).collect();
        assert_eq!(kinds, vec!["user", "assistant"], "status={:?} items={:?}", chat.status(), chat.items());
        let answer = &chat.items()[1];
        assert_eq!(answer.get("text").and_then(Value::as_str), Some("claude says hello there"));
        assert_eq!(answer.get("thinking").and_then(Value::as_str), Some("hmm"));
        while chat.snapshot().get("usage").and_then(|usage| usage.get("turns")).and_then(Value::as_u64) != Some(1) {
            assert!(std::time::Instant::now() < deadline, "usage never arrived; status={:?} items={:?} usage={:?}", chat.status(), chat.items(), chat.snapshot().get("usage"));
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        let usage = chat.snapshot().get("usage").cloned().unwrap_or(Value::Null);
        assert_eq!(usage.get("turns").and_then(Value::as_u64), Some(1));
        assert_eq!(usage.get("input").and_then(Value::as_u64), Some(10));
        assert_eq!(usage.get("output").and_then(Value::as_u64), Some(12));
        // The account (email, plan) never reaches a snapshot.
        assert!(!chat.snapshot().to_string().contains("someone@example.com"));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn config_carries_the_models_and_their_own_levels() {
        let fixture = Fixture::new("claude-config");
        let adapter = fixture.adapter();
        let chat = open(&adapter, &fixture.project(), crate::types::OpenChat::default()).await;
        until(|| chat.config_json().get("model").and_then(Value::as_str).is_some()).await;
        let config = chat.snapshot().get("config").cloned().unwrap_or(Value::Null);
        assert_eq!(config.get("model").and_then(Value::as_str), Some("default"));
        assert_eq!(config.get("thinkingLevel").and_then(Value::as_str), Some("medium"));
        let models: Vec<(String, Value)> = config.get("models").and_then(Value::as_array).into_iter().flatten()
            .map(|model| (str_of(model.get("key")), model.get("levels").cloned().unwrap_or(Value::Null))).collect();
        assert_eq!(models, vec![
            ("default".to_string(), json!(["low", "medium", "high"])),
            ("haiku".to_string(), json!(["low", "high"])),
            ("tiny".to_string(), Value::Null),
        ]);
        let commands = chat.commands();
        assert_eq!(commands[0], json!({"name": "review", "description": "Review the change", "hint": "[focus]", "source": "command"}));
        let context = chat.snapshot().get("context").cloned().unwrap_or(Value::Null);
        assert_eq!(context.get("tokens").and_then(Value::as_u64), Some(3000), "config={} context={context}", chat.config_json());
        assert_eq!(context.get("window").and_then(Value::as_u64), Some(200000));
        let categories = context.get("categories").and_then(Value::as_array).cloned().unwrap_or_default();
        assert_eq!(categories.len(), 2, "deferred and free space are dropped: {categories:?}");
        assert_eq!(categories[0].get("id").and_then(Value::as_str), Some("system-prompt"));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_tool_call_shows_after_the_model_call_that_made_it() {
        let fixture = Fixture::new("claude-tool");
        let adapter = fixture.adapter();
        let chat = open(&adapter, &fixture.project(), crate::types::OpenChat::default()).await;
        until(|| chat.session_id().is_some()).await;
        chat.send("run tool please");
        until(|| chat.status() == Status::Idle && answered(&chat, "claude says")).await;
        let kinds: Vec<String> = chat.items().iter().filter_map(|item| item.get("kind").and_then(Value::as_str).map(str::to_string)).collect();
        assert_eq!(kinds, vec!["user", "assistant", "tool", "assistant"]);
        let tool = &chat.items()[2];
        assert_eq!(tool.get("name").and_then(Value::as_str), Some("Read"));
        assert_eq!(tool.get("output").and_then(Value::as_str), Some("file.txt"));
        assert_eq!(tool.get("category").and_then(Value::as_str), Some("read"));
        assert_eq!(tool.get("status").and_then(Value::as_str), Some("done"));
        assert_eq!(tool.get("summary").and_then(Value::as_str), Some("README.md"));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn an_approval_card_is_answered_and_session_rules_stay_in_the_session() {
        let fixture = Fixture::new("claude-ask");
        let adapter = fixture.adapter();
        let chat = open(&adapter, &fixture.project(), crate::types::OpenChat::default()).await;
        until(|| chat.session_id().is_some()).await;
        chat.send("ask to make a file");
        until(|| chat.pending_requests().len() == 1).await;
        let card = chat.pending_requests()[0].clone();
        assert_eq!(card.get("kind").and_then(Value::as_str), Some("select"));
        assert_eq!(card.get("title").and_then(Value::as_str), Some("Allow Bash?"));
        let options: Vec<&str> = card.get("options").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).collect();
        assert_eq!(options, vec!["Allow once", "Allow for this session", "Deny"]);
        assert!(card.get("message").and_then(Value::as_str).unwrap_or("").contains("touch made.txt"));
        let id = card.get("id").and_then(Value::as_str).unwrap().to_string();
        chat.answer(&id, json!({"kind": "select", "value": "Allow for this session"}), None).expect("an open request takes an answer");
        until(|| chat.status() == Status::Idle && answered(&chat, "claude says")).await;
        let verdict = fixture.record("permissions")[0].clone();
        assert_eq!(verdict.get("behavior").and_then(Value::as_str), Some("allow"));
        assert_eq!(verdict.get("updatedInput").and_then(|input| input.get("command")).and_then(Value::as_str), Some("touch made.txt"));
        let destinations: Vec<&str> = verdict.get("updatedPermissions").and_then(Value::as_array).into_iter().flatten().filter_map(|entry| entry.get("destination").and_then(Value::as_str)).collect();
        assert_eq!(destinations, vec!["session"]);
        assert!(chat.items().iter().any(|item| item.get("kind").and_then(Value::as_str) == Some("tool")
            && item.get("output").and_then(Value::as_str) == Some("made")));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_denial_reaches_the_cli_and_the_call_shows_failed() {
        let fixture = Fixture::new("claude-deny");
        let adapter = fixture.adapter();
        let chat = open(&adapter, &fixture.project(), crate::types::OpenChat::default()).await;
        until(|| chat.session_id().is_some()).await;
        chat.send("ask to make a file");
        until(|| chat.pending_requests().len() == 1).await;
        let id = chat.pending_requests()[0].get("id").and_then(Value::as_str).unwrap().to_string();
        chat.answer(&id, json!({"kind": "select", "value": "Deny"}), None).expect("a denial is sent");
        until(|| chat.status() == Status::Idle && answered(&chat, "claude says")).await;
        assert_eq!(fixture.record("permissions")[0].get("behavior").and_then(Value::as_str), Some("deny"));
        assert!(chat.items().iter().any(|item| item.get("kind").and_then(Value::as_str) == Some("tool")
            && item.get("status").and_then(Value::as_str) == Some("error")));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_question_set_becomes_cards_and_its_answers_go_back_as_the_input() {
        let fixture = Fixture::new("claude-question");
        let adapter = fixture.adapter();
        let chat = open(&adapter, &fixture.project(), crate::types::OpenChat::default()).await;
        until(|| chat.session_id().is_some()).await;
        chat.send("question time");
        until(|| chat.pending_requests().len() == 1).await;
        let card = chat.pending_requests()[0].clone();
        assert_eq!(card.get("title").and_then(Value::as_str), Some("Colour"));
        assert_eq!(card.get("message").and_then(Value::as_str), Some("Which colour?"));
        let options: Vec<&str> = card.get("options").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).collect();
        assert_eq!(options, vec!["Red", "Blue"]);
        let id = card.get("id").and_then(Value::as_str).unwrap().to_string();
        chat.answer(&id, json!({"kind": "select", "value": "Blue"}), None).expect("the question takes an answer");
        until(|| chat.status() == Status::Idle && answered(&chat, "claude says")).await;
        let verdict = fixture.record("permissions")[0].clone();
        assert_eq!(verdict.get("behavior").and_then(Value::as_str), Some("allow"));
        assert_eq!(verdict.get("updatedInput").and_then(|input| input.get("answers")).and_then(|answers| answers.get("Which colour?")).and_then(Value::as_str), Some("Blue"));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_steer_lands_in_the_running_turn_and_a_follow_up_waits_for_it() {
        let fixture = Fixture::new("claude-steer");
        let adapter = fixture.adapter();
        let chat = open(&adapter, &fixture.project(), crate::types::OpenChat::default()).await;
        until(|| chat.session_id().is_some()).await;
        chat.send("ask first");
        until(|| chat.pending_requests().len() == 1).await;
        chat.send_mode("also this", "steer").await.expect("a steer is taken");
        chat.send_mode("and then that", "followUp").await.expect("a follow-up is queued");
        until(|| {
            let queue = &chat.snapshot()["queue"];
            queue["steering"] == json!(["also this"]) && queue["followUp"] == json!(["and then that"])
        }).await;
        let ids = chat.snapshot()["queue"]["ids"].clone();
        assert_eq!(ids.as_array().unwrap().len(), 2);
        let id = chat.pending_requests()[0].get("id").and_then(Value::as_str).unwrap().to_string();
        chat.answer(&id, json!({"kind": "select", "value": "Allow once"}), None).expect("an answer");
        until(|| chat.status() == Status::Idle && answered(&chat, "claude says and then that")).await;
        let prompts: Vec<String> = chat.items().iter().filter(|item| item.get("kind").and_then(Value::as_str) == Some("user"))
            .filter_map(|item| item.get("text").and_then(Value::as_str).map(str::to_string)).collect();
        let delivered: Vec<_> = chat.items().iter().filter_map(|item| item.get("queueId").cloned()).collect();
        assert_eq!(json!(delivered), ids);
        assert_eq!(prompts, vec!["ask first".to_string(), "also this".to_string(), "and then that".to_string()]);
        assert_eq!(chat.snapshot().get("queue"), Some(&json!({"steering": [], "followUp": []})));
    }

    /// The routes hand over stored references, never bytes: each path must still send the picture itself.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_stored_image_reaches_claude_on_every_path() {
        let fixture = Fixture::new("claude-images");
        let adapter = fixture.adapter();
        let chat = open(&adapter, &fixture.project(), crate::types::OpenChat::default()).await;
        until(|| chat.session_id().is_some()).await;
        let stored = awui_core::image_store::remember_image("image/png", "Y2xhdWRl").unwrap();
        chat.send_with_images("ask first", vec![stored.clone()]);
        until(|| chat.pending_requests().len() == 1).await;
        chat.send_mode_with_images("also this", "steer", vec![stored.clone()]).await.expect("a steer is taken");
        chat.send_mode_with_images("and then that", "followUp", vec![stored.clone()]).await.expect("a follow-up is queued");
        let id = chat.pending_requests()[0]["id"].as_str().unwrap().to_string();
        chat.answer(&id, json!({"kind": "select", "value": "Allow once"}), None).expect("an answer");
        until(|| chat.status() == Status::Idle && answered(&chat, "claude says and then that")).await;
        let users: Vec<Value> = chat.items().into_iter().filter(|item| item["kind"] == "user").collect();
        assert_eq!(users.len(), 3);
        for user in &users { assert_eq!((&user["imageCount"], &user["images"]), (&json!(1), &json!([stored])), "{user}"); }
        let sent = fixture.record("prompts");
        assert_eq!(sent.len(), 3);
        for content in &sent {
            assert_eq!(content[0], json!({"type":"image","source":{"type":"base64","media_type":"image/png","data":"Y2xhdWRl"}}));
            assert_eq!(content[1]["type"], "text");
        }
        chat.send_with_images("gone", vec![json!({"type":"image","id":"0123456789abcdef0123456789abcdef","mimeType":"image/png"})]);
        until(|| chat.status() == Status::Idle).await;
        assert_eq!(fixture.record("prompts").len(), 3, "a missing picture never becomes a text-only prompt");
        assert!(chat.items().iter().any(|item| item["kind"] == "notice" && item["text"].as_str().is_some_and(|text| text.contains("missing"))));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_stop_drops_what_was_queued_behind_it() {
        let fixture = Fixture::new("claude-stop");
        let adapter = fixture.adapter();
        let chat = open(&adapter, &fixture.project(), crate::types::OpenChat::default()).await;
        until(|| chat.session_id().is_some()).await;
        chat.send("slow please");
        until(|| chat.items().iter().any(|item| item.get("kind").and_then(Value::as_str) == Some("assistant")
            && item.get("text").and_then(Value::as_str).is_some_and(|text| !text.is_empty()))).await;
        chat.send_mode("never run", "followUp").await.expect("queued");
        chat.abort();
        until(|| chat.status() == Status::Idle).await;
        assert_eq!(chat.items().last().unwrap()["error"], "Stopped", "{:?}", chat.items());
        assert_eq!(fixture.record("cancelled").len(), 1);
        let queue = chat.snapshot().get("queue").cloned().unwrap_or(Value::Null);
        assert_eq!(queue.get("followUp").and_then(Value::as_array).map(Vec::len), Some(0), "queue={queue:?}");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_failed_turn_is_a_notice_and_still_settles() {
        let fixture = Fixture::new("claude-fail");
        let adapter = fixture.adapter();
        let chat = open(&adapter, &fixture.project(), crate::types::OpenChat::default()).await;
        until(|| chat.session_id().is_some()).await;
        chat.send("fail now");
        until(|| chat.status() == Status::Idle && chat.items().iter().any(|item| item.get("kind").and_then(Value::as_str) == Some("notice"))).await;
        let notice = chat.items().into_iter().find(|item| item.get("kind").and_then(Value::as_str) == Some("notice")).unwrap();
        assert_eq!(notice.get("level").and_then(Value::as_str), Some("error"));
        assert_eq!(notice.get("text").and_then(Value::as_str), Some("fake failure"));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_todo_write_call_states_the_chats_list() {
        let fixture = Fixture::new("claude-todo");
        let adapter = fixture.adapter();
        let chat = open(&adapter, &fixture.project(), crate::types::OpenChat::default()).await;
        until(|| chat.session_id().is_some()).await;
        chat.send("todo list");
        until(|| chat.status() == Status::Idle && answered(&chat, "claude says")).await;
        let todos = chat.snapshot().get("todos").cloned().unwrap_or(Value::Null);
        let rows: Vec<(String, String)> = todos.as_array().into_iter().flatten()
            .map(|row| (str_of(row.get("text")), str_of(row.get("status")))).collect();
        assert_eq!(rows, vec![("Write tests".to_string(), "in_progress".to_string()), ("Ship".to_string(), "pending".to_string())]);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn model_and_effort_change_for_this_session_only() {
        let fixture = Fixture::new("claude-setconfig");
        let adapter = fixture.adapter();
        let chat = open(&adapter, &fixture.project(), crate::types::OpenChat::default()).await;
        until(|| chat.session_id().is_some()).await;
        let config = chat.set_config(&json!({"model": "haiku", "thinkingLevel": "high"})).expect("the change is taken");
        assert_eq!(config.get("model").and_then(Value::as_str), Some("haiku"));
        assert_eq!(config.get("thinkingLevel").and_then(Value::as_str), Some("high"));
        assert_eq!(fixture.record("models"), vec![json!("haiku")]);
        assert_eq!(fixture.record("flags"), vec![json!({"effortLevel": "high"})]);
        let refreshed = chat.refresh_models();
        let keys: Vec<&str> = refreshed.get("models").and_then(Value::as_array).into_iter().flatten().filter_map(|model| model.get("key").and_then(Value::as_str)).collect();
        assert!(keys.contains(&"sonnet"), "keys were {keys:?}");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn effort_levels_are_the_models_and_only_a_listed_one_goes_through() {
        let fixture = Fixture::new("claude-levels");
        let adapter = fixture.adapter();
        let chat = open(&adapter, &fixture.project(), crate::types::OpenChat::default()).await;
        until(|| chat.config_json().get("model").and_then(Value::as_str).is_some()).await;
        let config = chat.config_json();
        assert_eq!(config.get("thinkingLevel").and_then(Value::as_str), Some("medium"));
        let levels: Vec<&str> = config.get("thinkingLevels").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).collect();
        assert_eq!(levels, vec!["low", "medium", "high"]);
        let config = chat.set_config(&json!({"model": "haiku"})).expect("a model change");
        assert_eq!(config.get("thinkingLevel").and_then(Value::as_str), Some("high"));
        let levels: Vec<&str> = config.get("thinkingLevels").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).collect();
        assert_eq!(levels, vec!["low", "high"]);
        assert!(chat.set_config(&json!({"thinkingLevel": "medium"})).is_err(), "a level the model does not list");
        assert_eq!(fixture.record("flags"), Vec::<Value>::new());
        chat.set_config(&json!({"thinkingLevel": "low"})).expect("a listed level");
        let config = chat.set_config(&json!({"model": "tiny"})).expect("a model without levels");
        assert_eq!(config.get("thinkingLevel"), Some(&Value::Null));
        assert_eq!(config.get("thinkingLevels").and_then(Value::as_array).map(Vec::len), Some(0));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_mode_switch_reaches_the_cli_even_mid_run_and_its_own_change_is_followed() {
        let fixture = Fixture::new("claude-mode");
        let adapter = fixture.adapter();
        let chat = open(&adapter, &fixture.project(), crate::types::OpenChat::default()).await;
        until(|| chat.config_json().get("model").and_then(Value::as_str).is_some()).await;
        let config = chat.config_json();
        assert_eq!(config.get("permissionMode").and_then(Value::as_str), Some("default"));
        let ids: Vec<&str> = config.get("permissionModes").and_then(Value::as_array).into_iter().flatten().filter_map(|mode| mode.get("id").and_then(Value::as_str)).collect();
        assert_eq!(ids, vec!["default", "acceptEdits", "plan", "auto", "dontAsk", "bypassPermissions"]);
        chat.send("ask first");
        until(|| chat.pending_requests().len() == 1).await;
        assert_eq!(chat.status(), Status::Running);
        assert_eq!(chat.set_config(&json!({"model": "haiku"})).unwrap_err(), (409, "busy"));
        chat.set_config(&json!({"permissionMode": "acceptEdits"})).expect("a mode is taken mid-run");
        assert_eq!(chat.config_json().get("permissionMode").and_then(Value::as_str), Some("acceptEdits"));
        assert_eq!(fixture.record("modes"), vec![json!("acceptEdits")]);
        let id = chat.pending_requests()[0].get("id").and_then(Value::as_str).unwrap().to_string();
        chat.answer(&id, json!({"kind": "select", "value": "Allow once"}), None).expect("an answer");
        until(|| chat.status() == Status::Idle).await;
        chat.set_config(&json!({"permissionMode": "bypassPermissions"})).expect("skip all is reachable");
        assert_eq!(chat.config_json().get("permissionMode").and_then(Value::as_str), Some("bypassPermissions"));
        assert_eq!(fixture.record("modes"), vec![json!("acceptEdits"), json!("bypassPermissions")]);
        chat.set_config(&json!({"model": "haiku"})).expect("a model change");
        let ids: Vec<String> = chat.config_json().get("permissionModes").and_then(Value::as_array).into_iter().flatten()
            .filter_map(|mode| mode.get("id").and_then(Value::as_str).map(str::to_string)).collect();
        assert!(!ids.contains(&"auto".to_string()), "auto runs only on a model that can");
        // An approved plan leaves plan mode by itself; the CLI's status frame moves the picker.
        chat.set_config(&json!({"permissionMode": "plan"})).expect("plan mode");
        chat.send("exitplan now");
        until(|| chat.status() == Status::Idle && chat.config_json().get("permissionMode").and_then(Value::as_str) == Some("acceptEdits")).await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_plain_open_is_launched_able_to_switch_to_skip_all() {
        let fixture = Fixture::new("claude-bypass");
        let adapter = fixture.adapter();
        let chat = open(&adapter, &fixture.project(), crate::types::OpenChat::default()).await;
        until(|| chat.session_id().is_some()).await;
        let args = fixture.record("args").pop().and_then(|args| args.as_array().cloned()).unwrap_or_default();
        let args: Vec<&str> = args.iter().filter_map(Value::as_str).collect();
        assert!(args.contains(&"--allow-dangerously-skip-permissions"));
        chat.set_config(&json!({"permissionMode": "bypassPermissions"})).expect("skip all is taken");
        assert_eq!(chat.config_json().get("permissionMode").and_then(Value::as_str), Some("bypassPermissions"));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_configured_bypass_flag_is_never_doubled() {
        let fixture = Fixture::new("claude-onebypass");
        let adapter = fixture.adapter_with(&[("CLAUDE_BIN", "node")]);
        let mut adapter = ClaudeAdapter { prefix: { let mut prefix = adapter.prefix.clone(); prefix.push("--dangerously-skip-permissions".to_string()); prefix }, ..adapter };
        adapter.env = fixture.env(&[]);
        let chat = open(&adapter, &fixture.project(), crate::types::OpenChat::default()).await;
        until(|| chat.session_id().is_some()).await;
        let args = fixture.record("args").pop().and_then(|args| args.as_array().cloned()).unwrap_or_default();
        let flags: Vec<&str> = args.iter().filter_map(Value::as_str).filter(|arg| arg.contains("dangerously-skip-permissions")).collect();
        assert_eq!(flags, vec!["--dangerously-skip-permissions"]);
        let _ = &mut adapter;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_read_only_open_runs_in_plan_mode_without_a_bypass_flag() {
        let fixture = Fixture::new("claude-readonly");
        let adapter = fixture.adapter();
        assert!(adapter.capabilities().supports_read_only_open);
        let chat = open(&adapter, &fixture.project(), crate::types::OpenChat { read_only: true, ..Default::default() }).await;
        until(|| chat.session_id().is_some()).await;
        let args = fixture.record("args").pop().and_then(|args| args.as_array().cloned()).unwrap_or_default();
        let args: Vec<&str> = args.iter().filter_map(Value::as_str).collect();
        let at = args.iter().position(|arg| *arg == "--permission-mode").expect("a mode");
        assert_eq!(args[at + 1], "plan");
        assert!(!args.iter().any(|arg| arg.contains("dangerously-skip-permissions")));
        assert!(args.contains(&"--verbose"));
    }

    #[test]
    fn child_env_keeps_the_chats_catalogue_paths_and_drops_saved_tool_variables() {
        let fixture = Fixture::new("claude-tool-env");
        let adapter = fixture.adapter_with(&[
            ("AWUI_RENDER_TOOLS_FILE", "/tmp/ambient/render.json"),
            ("AWUI_ORCH_TOOLS_FILE", "/tmp/ambient/orch.json"),
            ("AWUI_RENDER_TOKEN", "ambient"),
        ]);
        let tool_env = vec![
            ("AWUI_RENDER_URL".to_string(), "http://127.0.0.1:4783/api/render".to_string()),
            ("AWUI_RENDER_TOKEN".to_string(), "r0ken".to_string()),
            ("AWUI_RENDER_TOOLS_FILE".to_string(), "/tmp/chat/render/tools.json".to_string()),
            ("AWUI_ORCH_URL".to_string(), "http://127.0.0.1:4783/api/orchestration".to_string()),
            ("AWUI_ORCH_TOKEN".to_string(), "t0ken".to_string()),
            ("AWUI_ORCH_TOOLS_FILE".to_string(), "/tmp/chat/orch/tools.json".to_string()),
            ("NOT_A_TOOL".to_string(), "x".to_string()),
        ];
        let env = adapter.child_env(Some(&tool_env));
        let get = |name: &str| env.iter().find(|(key, _)| key == name).map(|(_, value)| value.clone());
        assert_eq!(get("AWUI_RENDER_TOOLS_FILE").as_deref(), Some("/tmp/chat/render/tools.json"));
        assert_eq!(get("AWUI_ORCH_TOOLS_FILE").as_deref(), Some("/tmp/chat/orch/tools.json"));
        assert_eq!(get("AWUI_RENDER_TOKEN").as_deref(), Some("r0ken"));
        assert_eq!(get("NOT_A_TOOL"), None);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn mcp_servers_are_given_only_when_the_chat_has_their_tokens() {
        let fixture = Fixture::new("claude-mcp");
        let adapter = fixture.adapter();
        let chat = open(&adapter, &fixture.project(), crate::types::OpenChat::default()).await;
        until(|| chat.session_id().is_some()).await;
        let args = fixture.record("args").pop().and_then(|args| args.as_array().cloned()).unwrap_or_default();
        let args: Vec<&str> = args.iter().filter_map(Value::as_str).collect();
        assert!(!args.contains(&"--mcp-config"));
        let tokens = vec![
            ("AWUI_RENDER_URL".to_string(), "http://127.0.0.1:4783/api/render".to_string()),
            ("AWUI_RENDER_TOKEN".to_string(), "r0ken".to_string()),
            ("AWUI_ORCH_URL".to_string(), "http://127.0.0.1:4783/api/orchestration".to_string()),
            ("AWUI_ORCH_TOKEN".to_string(), "t0ken".to_string()),
        ];
        let tooled = open(&adapter, &fixture.project(), crate::types::OpenChat { tool_env: Some(tokens), ..Default::default() }).await;
        until(|| fixture.record("args").len() == 2).await;
        until(|| tooled.session_id().is_some()).await;
        let args = fixture.record("args").pop().and_then(|args| args.as_array().cloned()).unwrap_or_default();
        let args: Vec<&str> = args.iter().filter_map(Value::as_str).collect();
        let config = serde_json::from_str::<Value>(args[args.iter().position(|arg| *arg == "--mcp-config").unwrap() + 1]).unwrap();
        let servers: Vec<&str> = config.get("mcpServers").and_then(Value::as_object).into_iter().flatten().map(|(name, _)| name.as_str()).collect();
        assert_eq!(servers, vec!["awui", "awui-orchestrate"]);
        assert_eq!(config["mcpServers"]["awui"]["type"], "stdio");
        assert_eq!(config["mcpServers"]["awui-orchestrate"]["type"], "stdio");
        assert_eq!(config["mcpServers"]["awui-orchestrate"]["args"][0], "mcp");
        assert_eq!(config["mcpServers"]["awui-orchestrate"]["env"]["AWUI_ORCH_TOKEN"], "t0ken");
        let allowed: Vec<&str> = args[args.iter().position(|arg| *arg == "--allowedTools").unwrap() + 1].split(',').collect();
        assert!(allowed.contains(&"mcp__awui__render_html"));
        assert!(allowed.contains(&"mcp__awui-orchestrate__delegate_task"));
        assert!(allowed.contains(&"ToolSearch"));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_rename_lists_the_session_and_a_fork_reads_it_through_its_turn() {
        let fixture = Fixture::new("claude-fork");
        let adapter = fixture.adapter();
        let chat = open(&adapter, &fixture.project(), crate::types::OpenChat::default()).await;
        until(|| chat.session_id().is_some()).await;
        chat.send("first prompt");
        until(|| chat.status() == Status::Idle && answered(&chat, "claude says first prompt")).await;
        chat.send("second tool prompt");
        until(|| chat.status() == Status::Idle && answered(&chat, "claude says second tool prompt")).await;
        chat.rename("Named session").expect("the native session accepts its title");
        let native = native_of(&chat);
        let rows: Vec<(String, String, u32)> = adapter
            .recent_sessions(&[fixture.project()], 10)
            .into_iter()
            .map(|session| {
                let count = crate::claude_sessions::read_entries(&session_file(&fixture.project(), &session.native_id, &adapter.env).expect("the file"))
                    .iter().filter(|entry| crate::claude_sessions::prompt_text(entry).is_some()).count() as u32;
                (session.native_id, session.title, count)
            })
            .collect();
        assert_eq!(rows.len(), 1, "rows were {rows:?}");
        assert_eq!(rows[0].1, "Named session");
        assert_eq!(rows[0].2, 2);
        chat.dispose("done");
        let history = adapter.history(&fixture.project(), &native);
        let resumed = open_resume(&adapter, &fixture.project(), &native, history).await;
        until(|| resumed.session_id().is_some()).await;
        let kinds: Vec<String> = resumed.items().iter().filter_map(|item| item.get("kind").and_then(Value::as_str).map(str::to_string)).collect();
        assert_eq!(kinds, vec!["user", "assistant", "user", "assistant", "tool", "assistant"]);
        until(|| resumed.snapshot().get("usage").and_then(|usage| usage.get("turns")).and_then(Value::as_u64) == Some(2)).await;
        let usage = resumed.snapshot().get("usage").cloned().unwrap_or(Value::Null);
        assert_eq!(usage.get("cost").and_then(Value::as_f64), Some(0.01));
        let fork = adapter.fork_session(&fixture.project(), &native, 1).expect("a native fork");
        let copied = open_resume(&adapter, &fixture.project(), &fork, adapter.history(&fixture.project(), &fork)).await;
        until(|| copied.session_id().is_some()).await;
        let said: Vec<String> = copied.items().iter().map(|item| match item.get("kind").and_then(Value::as_str) {
            Some("user") | Some("assistant") => item.get("text").and_then(Value::as_str).unwrap_or("").to_string(),
            other => other.unwrap_or("").to_string(),
        }).collect();
        assert_eq!(said, vec!["first prompt", "claude says first prompt"]);
        // The source file is untouched: both keep their own sessions.
        assert_ne!(fork, native);
    }

    async fn open_resume(adapter: &ClaudeAdapter, cwd: &Path, native: &str, history: Vec<Value>) -> Arc<Chat> {
        let chats = Chats::new();
        chats.create_with_options(adapter, workspace(cwd), Some(native), history, Some(crate::types::OpenChat::default()))
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_resume_of_a_session_with_no_file_fails() {
        let fixture = Fixture::new("claude-nofil");
        let adapter = fixture.adapter();
        let chats = Chats::new();
        let chat = chats.create_with_options(&adapter, workspace(&fixture.project()), Some("no-such-session"), Vec::new(), Some(crate::types::OpenChat::default()));
        let deadline = std::time::Instant::now() + Duration::from_secs(20);
        while !(chat.status() == Status::Error && chat.items().iter().any(|item| item.get("kind").and_then(Value::as_str) == Some("notice")
            && item.get("text").and_then(Value::as_str).is_some_and(|text| text.contains("No conversation found"))))
        {
            assert!(std::time::Instant::now() < deadline, "resume never failed; status={:?} items={:?}", chat.status(), chat.items());
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_reopened_chat_shows_before_its_cli_is_up_and_keeps_an_early_prompt() {
        let fixture = Fixture::new("claude-early");
        let first = fixture.adapter();
        let chat = open(&first, &fixture.project(), crate::types::OpenChat::default()).await;
        until(|| chat.session_id().is_some()).await;
        chat.send("hello there");
        until(|| chat.status() == Status::Idle && answered(&chat, "claude says hello there")).await;
        let native = native_of(&chat);
        chat.dispose("done");
        // The same CLI, a second slower to start.
        let mut slow = fixture.adapter();
        slow.prefix = std::iter::once("-e".to_string()).chain(std::iter::once(format!(
            "const file={};process.argv.splice(1,0,file);setTimeout(()=>import(file),1000)", json!(slow.prefix[0])))).chain(std::iter::once("--".to_string())).collect();
        let asked = std::time::Instant::now();
        let history = slow.history(&fixture.project(), &native);
        let chat = open_resume(&slow, &fixture.project(), &native, history).await;
        assert!(asked.elapsed() < Duration::from_millis(800), "the open waited for the CLI: {:?}", asked.elapsed());
        assert!(answered(&chat, "claude says hello there"));
        assert_eq!(chat.status(), Status::Starting);
        chat.send("asked early");
        until(|| chat.status() == Status::Idle && answered(&chat, "claude says asked early")).await;
        chat.dispose("done");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_resume_command_names_the_saved_session_only() {
        let fixture = Fixture::new("claude-resumecmd");
        let adapter = fixture.adapter();
        let chat = open(&adapter, &fixture.project(), crate::types::OpenChat::default()).await;
        until(|| chat.session_id().is_some()).await;
        assert_eq!(adapter.resume_command(&fixture.project(), &native_of(&chat)), None, "not saved yet");
        chat.send("hello there");
        until(|| chat.status() == Status::Idle && answered(&chat, "claude says hello there")).await;
        assert_eq!(adapter.resume_command(&fixture.project(), &native_of(&chat)), Some(vec!["claude".to_string(), "--resume".to_string(), native_of(&chat)]));
        assert_eq!(adapter.resume_command(&fixture.project(), "../../etc/passwd"), None);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_compaction_waits_for_the_cli_and_history_starts_at_it() {
        let fixture = Fixture::new("claude-compact");
        let adapter = fixture.adapter();
        let chat = open(&adapter, &fixture.project(), crate::types::OpenChat::default()).await;
        until(|| chat.session_id().is_some()).await;
        chat.send("first prompt");
        until(|| chat.status() == Status::Idle && answered(&chat, "claude says")).await;
        chat.compact(Some("keep it short")).expect("a compaction starts");
        until(|| chat.items().iter().any(|item| item.get("kind").and_then(Value::as_str) == Some("notice") && item.get("text").and_then(Value::as_str) == Some("Compacted conversation"))).await;
        assert_eq!(chat.status(), Status::Idle, "a completed compact leaves the chat idle");
        // Reopened, the history starts at the compaction, not with what it summarized.
        let history = adapter.history(&fixture.project(), &native_of(&chat));
        let said: Vec<String> = history.iter().map(|item| match item.get("kind").and_then(Value::as_str) {
            Some("user") => item.get("text").and_then(Value::as_str).unwrap_or("").to_string(),
            other => other.unwrap_or("").to_string(),
        }).collect();
        assert_eq!(said, vec!["notice", "/compact keep it short"]);
        // The ring and the cold-resume hint read the context as it is now, not as it was when the chat opened.
        until(|| chat.snapshot()["context"]["tokens"] == 2100).await;
    }

    fn rows(chat: &Chat) -> Vec<String> {
        chat.items().iter().map(|item| match item["kind"].as_str() {
            Some(kind @ ("user" | "assistant" | "notice")) => format!("{kind}: {}", item["text"].as_str().unwrap_or("")),
            other => other.unwrap_or("").to_string(),
        }).collect()
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_compaction_shows_as_its_divider_alone_and_a_failed_one_says_why() {
        let fixture = Fixture::new("claude-compact-bare");
        let adapter = fixture.adapter();
        let chat = open(&adapter, &fixture.project(), crate::types::OpenChat::default()).await;
        until(|| chat.session_id().is_some()).await;
        chat.send("first prompt");
        until(|| chat.status() == Status::Idle && answered(&chat, "claude says")).await;
        chat.compact(None).expect("a compaction starts");
        until(|| chat.snapshot()["context"]["tokens"] == 2100).await;
        assert_eq!(rows(&chat), vec!["user: first prompt", "assistant: claude says first prompt", "notice: Compacted conversation"]);
        chat.compact(Some("nothing")).expect("the CLI is asked");
        until(|| rows(&chat).contains(&"notice: Not enough messages to compact.".to_string())).await;
        until(|| chat.status() == Status::Idle).await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_background_task_ending_is_a_notice_and_one_that_wakes_the_agent_starts_a_run() {
        let fixture = Fixture::new("claude-bgtask");
        let adapter = fixture.adapter();
        let chat = open(&adapter, &fixture.project(), crate::types::OpenChat::default()).await;
        until(|| chat.session_id().is_some()).await;
        chat.send("bgtask please");
        until(|| answered(&chat, "woken") && chat.status() == Status::Idle).await;
        let expected = vec![
            "user: bgtask please",
            "notice: Background command \"Build\" completed (exit code 0)",
            "assistant: claude says bgtask please",
            "notice: Background command \"Test\" completed (exit code 0)",
            "assistant: claude was woken",
        ];
        let wakes = |items: Vec<Value>| items.iter().filter(|item| item["kind"] == "notice").map(|item| item["wakes"] == true).collect::<Vec<_>>();
        assert_eq!(rows(&chat), expected);
        assert_eq!(wakes(chat.items()), vec![false, true], "only the one that found the agent idle starts a turn");
        // Read back from the file, the chat says the same.
        let again = open_resume(&adapter, &fixture.project(), &native_of(&chat), adapter.history(&fixture.project(), &native_of(&chat))).await;
        until(|| rows(&again).len() == expected.len()).await;
        assert_eq!(rows(&again), expected);
        assert_eq!(wakes(again.items()), vec![false, true]);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_call_shows_while_it_is_being_written_and_stays_one_row() {
        let fixture = Fixture::new("claude-writing");
        let adapter = fixture.adapter();
        let chat = open(&adapter, &fixture.project(), crate::types::OpenChat::default()).await;
        until(|| chat.session_id().is_some()).await;
        chat.send("writing please");
        let call = || chat.items().into_iter().find(|item| item["kind"] == "tool");
        until(|| call().is_some()).await;
        let first = call().unwrap();
        assert_eq!((first["name"].as_str(), first["status"].as_str()), (Some("Write"), Some("running")));
        assert!(!first["args"].as_str().unwrap_or("").contains("word"), "its row is there before its arguments are: {first}");
        until(|| chat.status() == Status::Idle && answered(&chat, "claude says writing please")).await;
        assert_eq!(rows(&chat), vec!["user: writing please", "assistant: Writing it now.", "tool", "assistant: claude says writing please"]);
        let done = call().unwrap();
        assert_eq!(done["status"], "done");
        assert!(done["args"].as_str().unwrap_or("").contains("word word"));
        let said = &chat.items()[1];
        assert_eq!((said["thinking"].as_str(), said["streaming"].as_bool()), (Some("hmm"), Some(false)));
        // The step a call closed is still timed.
        assert!(chat.snapshot()["usage"]["llmMs"].is_i64(), "{}", chat.snapshot()["usage"]);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_call_dropped_with_its_reply_ends() {
        let fixture = Fixture::new("claude-dropped");
        let adapter = fixture.adapter();
        let chat = open(&adapter, &fixture.project(), crate::types::OpenChat::default()).await;
        until(|| chat.session_id().is_some()).await;
        chat.send("dropped call");
        until(|| chat.status() == Status::Idle && answered(&chat, "claude says dropped call")).await;
        let calls: Vec<Value> = chat.items().into_iter().filter(|item| item["kind"] == "tool").collect();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0]["status"], "error");
        assert_eq!(calls[0]["output"], CALL_DROPPED);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_reopened_chat_starts_in_the_mode_the_person_picked() {
        let fixture = Fixture::new("claude-kept-mode");
        let adapter = fixture.adapter();
        let chat = open(&adapter, &fixture.project(), crate::types::OpenChat::default()).await;
        until(|| chat.session_id().is_some()).await;
        chat.send("first prompt");
        until(|| chat.status() == Status::Idle && answered(&chat, "claude says")).await;
        let native = native_of(&chat);
        chat.dispose("done");
        let history = adapter.history(&fixture.project(), &native);
        let options = crate::types::OpenChat { permission_mode: Some("bypassPermissions".into()), ..Default::default() };
        let again = Chats::new().create_with_options(&adapter, workspace(&fixture.project()), Some(&native), history, Some(options));
        assert_eq!(again.config_json()["permissionMode"], "bypassPermissions", "shown while the CLI is still starting");
        until(|| again.status() == Status::Idle).await;
        assert_eq!(again.config_json()["permissionMode"], "bypassPermissions");
        again.send("still there");
        until(|| again.status() == Status::Idle && answered(&again, "claude says still there")).await;
        assert_eq!(again.config_json()["permissionMode"], "bypassPermissions", "the CLI's own init says the same");
        // Nobody picked here again, yet the chat follows what its mode becomes (an approved plan leaves plan mode).
        assert_eq!(again.kept_mode().as_deref(), Some("bypassPermissions"));
        again.send("exitplan now");
        until(|| again.status() == Status::Idle && answered(&again, "claude says exitplan now")).await;
        assert_eq!(again.kept_mode().as_deref(), Some("acceptEdits"));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_child_that_dies_at_startup_reports_its_stderr() {
        let fixture = Fixture::new("claude-die");
        let script = fixture.scratch.path.join("refuses.sh");
        std::fs::write(&script, "#!/bin/sh\necho \"Invalid API key · Please run /login\" >&2\nexit 1\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let adapter = ClaudeAdapter { program: script.to_string_lossy().to_string(), ..fixture.adapter() };
        let chats = Chats::new();
        let chat = chats.create_with_options(&adapter, workspace(&fixture.project()), None, Vec::new(), Some(crate::types::OpenChat::default()));
        let deadline = std::time::Instant::now() + Duration::from_secs(20);
        while !(chat.status() == Status::Error && chat.items().iter().any(|item| item.get("text").and_then(Value::as_str).is_some_and(|text| text.contains("Invalid API key · Please run /login")))) {
            assert!(std::time::Instant::now() < deadline, "child exit was not reported; status={:?} items={:?}", chat.status(), chat.items());
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }


    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_prompt_after_the_child_died_settles_with_its_reason() {
        let fixture = Fixture::new("claude-dead-prompt");
        let script = fixture.scratch.path.join("refuses.sh");
        std::fs::write(&script, "#!/bin/sh\necho \"Invalid API key · Please run /login\" >&2\nexit 1\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let adapter = ClaudeAdapter { program: script.to_string_lossy().to_string(), ..fixture.adapter() };
        let chats = Chats::new();
        let chat = chats.create_with_options(&adapter, workspace(&fixture.project()), None, Vec::new(), Some(crate::types::OpenChat::default()));
        until(|| chat.status() == Status::Error).await;
        let before = chat.items().len();
        chat.send("hello again");
        until(|| chat.status() == Status::Idle).await;
        assert!(chat.items()[before..].iter().any(|item| item.get("kind").and_then(Value::as_str) == Some("notice")
            && item.get("level").and_then(Value::as_str) == Some("error")), "a prompt the dead child never took shows why: {:?}", chat.items());
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_child_exit_is_reported_even_while_a_descendant_holds_stderr() {
        let fixture = Fixture::new("claude-stderr-holder");
        let script = fixture.scratch.path.join("holds.sh");
        std::fs::write(&script, "#!/bin/sh\n(sleep 8) &\necho \"Invalid API key · Please run /login\" >&2\nexit 1\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let adapter = ClaudeAdapter { program: script.to_string_lossy().to_string(), ..fixture.adapter() };
        let chats = Chats::new();
        let started = std::time::Instant::now();
        let chat = chats.create_with_options(&adapter, workspace(&fixture.project()), None, Vec::new(), Some(crate::types::OpenChat::default()));
        let deadline = started + Duration::from_secs(4);
        while chat.status() != Status::Error {
            assert!(std::time::Instant::now() < deadline, "an exited child was not reported while a descendant held stderr; status={:?} items={:?}", chat.status(), chat.items());
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert!(started.elapsed() < Duration::from_secs(4), "an exited child was not reported while a descendant held stderr: took {:?}", started.elapsed());
    }


    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn replacing_the_queue_sends_the_new_follow_up() {
        let fixture = Fixture::new("claude-queue-edit");
        let adapter = fixture.adapter();
        let chat = open(&adapter, &fixture.project(), crate::types::OpenChat::default()).await;
        until(|| chat.session_id().is_some()).await;
        chat.send("slow");
        until(|| chat.status() == Status::Running).await;
        chat.replace_queue(Vec::new(), vec!["edited prompt".into()]).expect("claude supports queue edit");
        until(|| chat.status() == Status::Idle && answered(&chat, "claude says edited prompt")).await;
        assert!(chat.items().iter().any(|item| item.get("kind").and_then(Value::as_str) == Some("user") && item.get("text").and_then(Value::as_str) == Some("edited prompt")));
    }

    #[test]
    fn capability_set_is_truthful() {
        let adapter = ClaudeAdapter::new();
        let caps = adapter.capabilities();
        assert!(caps.supports_steer && caps.supports_follow_up && caps.supports_compact);
        assert!(caps.supports_read_only_open && caps.supports_permission_mode);
        assert!(caps.supports_fork && caps.supports_branches && caps.supports_resume_command);
        assert!(!caps.supports_handoff && !caps.supports_rewind);
    }
}
