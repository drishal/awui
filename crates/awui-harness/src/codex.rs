//! Codex's app-server adapter (`src/server/harness/codex.ts`), JSON-RPC over stdio.
//! Codex owns authentication, models, sandbox policy, its thread store and all session writes.
//! Its native files are read through `codex_transcript`, never edited by awui.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use std::io::Read;

use serde_json::{Value, json};
use tokio::sync::mpsc::UnboundedSender;

use crate::codex_socket::SocketClient;
use crate::context_reading::ContextReading;
use crate::jsonrpc::{Client as RpcClient, In};
use crate::types::{Adapter, Capabilities, DeltaField, HarnessEvent, InteractionRequest, LiveChat, NoticeLevel, OpenChat, SessionRow};

/// One chat's connection to Codex: the stdio app-server child this process spawned, or the
/// managed daemon's WebSocket when the home advertises a control socket. Both speak the same
/// JSON-RPC shape, so the adapter's event fold and every call site are one seam; the daemon
/// path never spawns a second `codex app-server` for a home that already has one.
#[derive(Clone)]
enum Transport {
    Stdio(Arc<RpcClient>),
    Managed(Arc<SocketClient>),
}
impl Transport {
    fn stdio_detached() -> Arc<Transport> { Arc::new(Transport::Stdio(RpcClient::detached())) }
    async fn call(&self, method: &str, params: Value) -> Result<Value, String> {
        match self {
            Transport::Stdio(client) => client.call(method, params).await,
            Transport::Managed(client) => client.call(method, params).await,
        }
    }
    /// A bounded handshake or discovery call, distinct from a model turn that may run for hours.
    async fn call_with_timeout(&self, method: &str, params: Value, timeout: Duration) -> Result<Value, String> {
        match self {
            Transport::Stdio(client) => client.call_with_timeout(method, params, timeout).await,
            Transport::Managed(client) => client.call_with_timeout(method, params, timeout).await,
        }
    }
    fn respond(&self, id: &Value, result: Value) {
        match self {
            Transport::Stdio(client) => client.respond(id, result),
            Transport::Managed(client) => client.respond(id, result),
        }
    }
    fn notify(&self, method: &str) {
        match self {
            Transport::Stdio(client) => client.notify(method),
            Transport::Managed(client) => client.notify(method),
        }
    }
    fn refuse(&self, id: &Value, method: &str) {
        match self {
            Transport::Stdio(client) => client.refuse(id, method),
            Transport::Managed(client) => client.refuse(id, method),
        }
    }
    fn on_exit(&self, callback: Arc<dyn Fn() + Send + Sync>) {
        match self {
            Transport::Stdio(client) => client.on_exit(callback),
            Transport::Managed(client) => client.on_exit(callback),
        }
    }
    /// `message` with a dead child's last words; the daemon's are its own log's.
    fn explained(&self, message: &str) -> String {
        match self {
            Transport::Stdio(client) => client.explained(message),
            Transport::Managed(_) => message.to_string(),
        }
    }
    /// End this chat's connection. The stdio child dies with the process; the managed path
    /// closes only this client's socket — the daemon is a foreign process and never a kill.
    fn kill(&self) {
        match self {
            Transport::Stdio(client) => client.kill(),
            Transport::Managed(client) => client.kill(),
        }
    }
}

const READY_TIMEOUT: Duration = Duration::from_secs(60);
const SUGGEST_TIMEOUT: Duration = Duration::from_secs(60);
const MODEL_CACHE: Duration = Duration::from_secs(300);
const USAGE_CACHE_MS: i64 = 180_000;
const ALLOW_ONCE: &str = "Allow once";
const ALLOW_SESSION: &str = "Allow for this session";
const DENY: &str = "Deny";

fn now_ms() -> i64 { SystemTime::now().duration_since(UNIX_EPOCH).map(|time| time.as_millis() as i64).unwrap_or(0) }
fn now_seconds() -> i64 { SystemTime::now().duration_since(UNIX_EPOCH).map(|time| time.as_secs() as i64).unwrap_or(0) }
fn string_field(value: Option<&Value>) -> String { value.and_then(Value::as_str).unwrap_or("").to_string() }
fn bounded(text: &str, limit: usize) -> Option<String> { (!text.is_empty()).then(|| text.chars().take(limit).collect()) }
/// The prompt's text and pictures as Codex's user input; an image travels as a data URL.
fn user_input(text: String, images: &[Value]) -> Result<Vec<Value>, String> {
    let mut input = crate::types::inline_images(images)?.into_iter()
        .map(|image| json!({ "type": "image", "url": format!("data:{};base64,{}", image.mime_type, image.data) })).collect::<Vec<_>>();
    input.push(json!({ "type": "text", "text": text, "text_elements": [] }));
    Ok(input)
}
fn policy(mode: &str) -> Option<(Value, Value, Value)> {
    Some(match mode {
        "read-only" => (json!("on-request"), json!("read-only"), json!({ "type": "readOnly", "networkAccess": false })),
        "auto" => (json!("on-request"), json!("workspace-write"), json!({ "type": "workspaceWrite", "writableRoots": [], "networkAccess": false, "excludeTmpdirEnvVar": false, "excludeSlashTmp": false })),
        "full-access" => (json!("never"), json!("danger-full-access"), json!({ "type": "dangerFullAccess" })),
        _ => return None,
    })
}
fn permission_modes() -> Value {
    json!([
        { "id": "read-only", "label": "Read only", "description": "Reads and searches; asks before any command, and edits are refused" },
        { "id": "auto", "label": "Auto", "description": "Edits files in the workspace and asks before commands or network access", "isDefault": true },
        { "id": "full-access", "label": "Full access", "description": "Runs anything without asking, anywhere on this machine", "caution": true },
    ])
}
fn mode_of(_approval: &Value, sandbox: &Value) -> String {
    let ty = sandbox.get("type").and_then(Value::as_str).unwrap_or("");
    if ty == "dangerFullAccess" { return "full-access".to_string(); }
    if ty == "readOnly" { return "read-only".to_string(); }
    "auto".to_string()
}

#[derive(Debug, Clone)]
struct Catalog { models: Vec<Value>, configured: String, default_model: String, default_effort: Option<String>, deprecated_multi_agent: bool, at: i64 }
fn model_info(value: &Value) -> Option<Value> {
    let id = value.get("model").and_then(Value::as_str).filter(|id| !id.is_empty()).or_else(|| value.get("id").and_then(Value::as_str))?;
    let levels = value.get("supportedReasoningEfforts").and_then(Value::as_array).into_iter().flatten().filter_map(|entry| entry.get("reasoningEffort").and_then(Value::as_str)).filter(|level| !level.is_empty()).collect::<Vec<_>>();
    let vision = value.get("inputModalities").and_then(Value::as_array).is_some_and(|modalities| modalities.iter().any(|kind| kind.as_str() == Some("image")));
    Some(json!({ "key": id, "provider": "openai", "id": id, "name": value.get("displayName").and_then(Value::as_str).unwrap_or(id),
        "reasoning": (!levels.is_empty()).then_some(true), "levels": (!levels.is_empty()).then_some(levels), "vision": vision.then_some(true) }))
}

#[derive(Default)]
struct State {
    thread: String,
    title: Option<String>,
    model: Option<String>,
    effort: Option<String>,
    models: Vec<Value>,
    configured_default: Option<String>,
    /// What a person chose while the thread was still starting (the start screen's own picks). Codex answers
    /// `thread/start` with its defaults, so these are laid over that answer instead of being lost under it.
    picked_model: Option<String>,
    picked_effort: Option<String>,
    picked_mode: Option<String>,
    mode: String,
    turn: Option<String>,
    /// The turn that settled last: what a suggestion is sampled after.
    last_turn: Option<String>,
    running: bool,
    /// Native ids already settled; interruption and late ordinary completion may both arrive.
    settled_turns: std::collections::BTreeSet<String>,
    config_notices: std::collections::BTreeSet<String>,
    compact_done: Option<Arc<(std::sync::Mutex<bool>, std::sync::Condvar)>>,
    queue: Vec<String>,
    steering: Vec<PendingSteer>,
    usage: Option<Value>,
    reading: ContextReading,
    /// Accumulated drafts by Codex item id. Only visible text opens a row.
    drafts: HashMap<String, (String, String, bool)>,
    /// The commands still running, by item id; one the turn left behind goes on as a background job.
    commands: std::collections::BTreeMap<String, OpenCommand>,
    /// The agents Codex spawned, by their own thread.
    agents: std::collections::BTreeMap<String, AgentThread>,
}

/// `turn` while the agent works, `call` once its spawn is on the page.
#[derive(Default)]
struct AgentThread { call: String, name: String, turn: String, status: &'static str, activity: Vec<String>, output: String }
impl AgentThread {
    /// The agent as the row its spawn's card folds; its thread's rollout is the transcript.
    fn details(&self, id: &str) -> Value {
        let mut row = json!({ "id": id, "agent": self.name, "status": self.status });
        if !self.output.is_empty() { row["output"] = json!(self.output); }
        if !self.activity.is_empty() { row["recentTools"] = json!(self.activity); }
        json!({ "background": true, (if self.status == "running" { "progress" } else { "results" }): [row] })
    }
}

struct OpenCommand { command: String, output: String, left: bool }
/// Bytes of a running command's output kept for the row it leaves behind.
const MAX_OPEN_OUTPUT: usize = 64 * 1024;

struct PendingSteer {
    id: String,
    turn: String,
    text: String,
}

/// A model's window as Codex counts it, from the catalog its CLI keeps on disk; none where it does not say.
fn catalog_window(home: &Path, model: &str) -> Option<f64> {
    let catalog: Value = serde_json::from_slice(&std::fs::read(home.join("models_cache.json")).ok()?).ok()?;
    let entry = catalog.get("models")?.as_array()?.iter().find(|entry| entry.get("slug").and_then(Value::as_str) == Some(model))?;
    let window = entry.get("context_window").and_then(Value::as_f64).filter(|window| *window > 0.0)?;
    let share = entry.get("effective_context_window_percent").and_then(Value::as_f64).filter(|share| *share > 0.0).unwrap_or(100.0);
    Some((window * share / 100.0).floor())
}

impl State {
    fn agent(&mut self, thread: &str) -> &mut AgentThread {
        self.agents.entry(thread.to_string()).or_insert_with(|| AgentThread { name: "agent".into(), status: "running", ..Default::default() })
    }
    fn queue_event(&self) -> HarnessEvent {
        HarnessEvent::Queue {
            steering: self.steering.iter().map(|entry| entry.text.clone()).collect(),
            follow_up: self.queue.clone(),
        }
    }
    fn config(&self) -> Value {
        let levels = self.models.iter().find(|model| model.get("key").and_then(Value::as_str) == self.model.as_deref())
            .or_else(|| self.models.iter().find(|model| model.get("id").and_then(Value::as_str) == self.model.as_deref()))
            .and_then(|model| model.get("levels").cloned()).unwrap_or_else(|| {
                let mut all: Vec<String> = Vec::new();
                for model in &self.models {
                    for level in model.get("levels").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str) {
                        if !all.iter().any(|seen| seen == level) { all.push(level.to_string()); }
                    }
                }
                json!(all)
            });
        json!({ "model": self.model, "thinkingLevel": self.effort, "models": self.models, "thinkingLevels": levels,
            "permissionMode": if self.mode.is_empty() { "auto" } else { &self.mode }, "permissionModes": permission_modes() })
    }
    fn usage() -> Value { json!({ "turns": 0, "steps": 0, "input": 0, "cachedInput": 0, "cacheWrite": 0, "output": 0, "cost": null }) }
}

#[derive(Clone)]
enum RequestKind {
    Command { available: Vec<String>, legacy: bool },
    Files { legacy: bool },
    /// One question per card; the aggregate waits until each native question has its answer.
    Question { remaining: Vec<(String, Value)>, answered: HashMap<String, String> },
}
pub struct CodexChat {
    client: Arc<Transport>,
    state: Arc<Mutex<State>>,
    requests: Arc<Mutex<HashMap<String, (Value, RequestKind)>>>,
    events: UnboundedSender<HarnessEvent>,
    cwd: PathBuf,
    home: PathBuf,
    file: Arc<Mutex<Option<PathBuf>>>,
    detached: bool,
    disposed: Arc<std::sync::atomic::AtomicBool>,
    /// Set once the start/resume call has answered: the only proof this chat ever owned its thread.
    ready: Arc<std::sync::atomic::AtomicBool>,
    /// How the start/resume ended: `None` while it runs, then whether this chat owns its thread.
    /// A call made before then waits on it instead of finding no thread and dropping the call.
    start: tokio::sync::watch::Receiver<Option<bool>>,
}
impl CodexChat {
    fn detached(events: UnboundedSender<HarnessEvent>) -> Self {
        Self { client: Transport::stdio_detached(), state: Arc::new(Mutex::new(State::default())), requests: Default::default(), events, cwd: PathBuf::new(), home: PathBuf::new(), file: Default::default(), detached: true, disposed: Arc::new(std::sync::atomic::AtomicBool::new(true)), ready: Arc::new(std::sync::atomic::AtomicBool::new(false)), start: tokio::sync::watch::channel(Some(false)).1 }
    }
    fn thread(&self) -> String { self.state.lock().map(|state| state.thread.clone()).unwrap_or_default() }
    /// Nothing is connected to answer, and a send marks the chat running: settle it here or it never ends.
    fn refuse_detached(&self) {
        let _ = self.events.send(HarnessEvent::Notice { level: NoticeLevel::Error, text: "Codex is not connected. Fix the error above, then reopen this chat.".to_string() });
        let _ = self.events.send(HarnessEvent::Settled);
    }
    /// The turn a suggestion may be about: the last one settled, while no other runs.
    fn resting_turn(state: &Mutex<State>) -> Option<(String, String)> {
        let state = state.lock().ok()?;
        (!state.running).then(|| state.last_turn.clone().map(|turn| (state.thread.clone(), turn))).flatten()
    }
    fn call(&self, method: &'static str, fields: Value, on_error: bool) {
        let client = Arc::clone(&self.client); let state = Arc::clone(&self.state); let events = self.events.clone(); let mut start = self.start.clone();
        tokio::spawn(async move {
            // A prompt can come before `thread/start` answers (`awui run` sends one as soon as the chat
            // exists): wait for the start rather than find no thread and drop it, which left the
            // chat running with nothing to settle it.
            let started = tokio::time::timeout(READY_TIMEOUT, start.wait_for(Option::is_some)).await.ok().and_then(|value| value.ok().map(|value| *value == Some(true))).unwrap_or(false);
            let id = state.lock().map(|state| state.thread.clone()).unwrap_or_default();
            if !started || id.is_empty() {
                if on_error { let _ = events.send(HarnessEvent::Notice { level: NoticeLevel::Error, text: "Codex did not start this chat's thread, so the message was not sent.".to_string() }); let _ = events.send(HarnessEvent::Settled); }
                return;
            }
            let mut params = fields.as_object().cloned().unwrap_or_default();
            params.insert("threadId".to_string(), json!(id));
            if let Err(error) = client.call(method, Value::Object(params)).await {
                if on_error { let _ = events.send(HarnessEvent::Notice { level: NoticeLevel::Error, text: error }); let _ = events.send(HarnessEvent::Settled); }
            }
        });
    }
    fn send_config(&self) {
        if let Ok(state) = self.state.lock() { let _ = self.events.send(HarnessEvent::Config { config: state.config() }); }
    }
    fn native_file(&self, native_id: &str) -> Option<PathBuf> {
        if let Ok(cached) = self.file.lock() { if let Some(file) = cached.as_ref() { return Some(file.clone()); } }
        let found = crate::codex_transcript::find_rollout_file(&self.home.join("sessions"), native_id)?;
        if let Ok(mut cached) = self.file.lock() { *cached = Some(found.clone()); }
        Some(found)
    }
}

impl LiveChat for CodexChat {
    fn can_park(&self, cwd: &Path) -> bool {
        if self.detached || self.disposed.load(std::sync::atomic::Ordering::SeqCst) || !matches!(*self.client, Transport::Stdio(_)) { return false; }
        let (thread, running, turn, queue_empty, steering_empty) = self.state.lock().ok().map(|state| (state.thread.clone(), state.running, state.turn.clone(), state.queue.is_empty(), state.steering.is_empty())).unwrap_or_default();
        if thread.is_empty() || running || turn.is_some() || !queue_empty || !steering_empty { return false; }
        let Some(file) = self.file.lock().ok().and_then(|file| file.clone()).or_else(|| crate::codex_transcript::find_rollout_file(&self.home.join("sessions"), &thread)) else { return false };
        crate::codex_transcript::cached_rollout_items(&file, cwd).is_some()
    }
    /// One throwaway turn over this thread's cached context (experimental `thread/sample`); older versions of
    /// Codex do not have it, and their refusal is simply no suggestion.
    fn suggest_prompt(&self) {
        let Some((thread, turn)) = Self::resting_turn(&self.state) else { return };
        let (client, state, events) = (Arc::clone(&self.client), Arc::clone(&self.state), self.events.clone());
        tokio::spawn(async move {
            let params = json!({ "threadId": thread, "expectedTurnId": turn, "turnTrigger": "automation", "prompt": crate::suggestion::SUGGEST_INSTRUCTION, "effort": "low" });
            let Ok(answer) = client.call_with_timeout("thread/sample", params, SUGGEST_TIMEOUT).await else { return };
            let text = string_field(answer.get("text"));
            if !text.is_empty() && Self::resting_turn(&state).is_some_and(|(_, last)| last == turn) { let _ = events.send(HarnessEvent::PromptSuggestion { text }); }
        });
    }
    fn native_id(&self) -> String {
        // The resume preset names the thread before the handshake answers, and a failed start
        // never owned it: only a completed start/resume publishes the id, so a repeated reopen
        // cannot map a chat to a thread whose writer it never became.
        if !self.ready.load(std::sync::atomic::Ordering::SeqCst) { return String::new(); }
        self.thread()
    }
    fn history(&self) -> Vec<Value> {
        let client = Arc::clone(&self.client); let fallback = self.thread(); let id = fallback.clone();
        if id.is_empty() { return Vec::new(); }
        // A rollout also records items an app-server's paginated thread view may omit (notably a
        // completed compaction). Use its own conversation first; fall back to its parent process
        // only when that file is unavailable.
        if let Some(history) = self.native_file(&id).and_then(|file| crate::codex_transcript::read_rollout(&file, &self.cwd)).map(|(_, items, _)| items) {
            return history;
        }
        // A synchronous trait read owns its own bounded wait, independent of the caller's runtime.
        let response = crate::jsonrpc::block_on(async {
            let result = tokio::time::timeout(READY_TIMEOUT, client.call("thread/read", json!({ "threadId": id, "includeTurns": true }))).await.ok()?.ok()?;
            let turns = result.get("thread").and_then(|thread| thread.get("turns")).and_then(Value::as_array).cloned().unwrap_or_default();
            let mut items = Vec::new();
            for turn in turns.into_iter().rev().take(40).rev() {
                let own = turn.get("items").and_then(Value::as_array).cloned().unwrap_or_default();
                let full = if turn.get("itemsView").and_then(Value::as_str) == Some("full") || turn.get("id").and_then(Value::as_str).is_none() { Vec::new() }
                else if let Some(turn_id) = turn.get("id").and_then(Value::as_str) {
                    client.call("thread/items/list", json!({ "threadId": id, "turnId": turn_id, "limit": 100 })).await.ok().and_then(|listed| listed.get("data").and_then(Value::as_array).cloned()).unwrap_or_default().into_iter().map(|entry| entry.get("item").cloned().unwrap_or(entry)).collect()
                } else { Vec::new() };
                items.extend(if full.is_empty() { own } else { full });
            }
            Some(crate::codex_transcript::items_to_chat_items(&items))
        });
        response.unwrap_or_else(|| self.native_file(&fallback).and_then(|file| crate::codex_transcript::read_rollout(&file, &self.cwd)).map(|(_, items, _)| items).unwrap_or_default())
    }
    fn prompt(&self, text: String, _source: Option<&'static str>) {
        if self.detached { return self.refuse_detached(); }
        let (_id, model, effort) = self.state.lock().map(|state| (state.thread.clone(), state.model.clone(), state.effort.clone())).unwrap_or_default();
        let mut fields = json!({ "input": [{ "type": "text", "text": text, "text_elements": [] }] });
        if let Some(model) = model { fields["model"] = json!(model); }
        if let Some(effort) = effort { fields["effort"] = json!(effort); }
        self.call("turn/start", fields, true);
    }
    /// A spawned agent's conversation: its thread keeps a rollout of its own.
    fn subagent_transcript(&self, _parent: &str, child: &str) -> Option<Vec<Value>> {
        let file = crate::codex_transcript::find_rollout_file(&self.home.join("sessions"), child)?;
        crate::codex_transcript::cached_rollout_items(&file, &self.cwd).map(|items| (*items).clone())
    }
    fn stop(&self) {
        let (id, turn, running, kept) = self.state.lock().map(|state| {
            let kept: std::collections::BTreeSet<String> = state.commands.iter().filter(|(_, open)| open.left).map(|(id, _)| id.clone()).collect();
            (state.thread.clone(), state.turn.clone(), state.running, kept)
        }).unwrap_or_default();
        if let Ok(mut state) = self.state.lock() {
            state.queue.clear();
            state.steering.clear();
            let _ = self.events.send(state.queue_event());
        }
        let client = Arc::clone(&self.client); let events = self.events.clone(); let state = Arc::clone(&self.state);
        tokio::spawn(async move {
            if id.is_empty() { return; }
            if let Ok(list) = client.call("thread/queue/list", json!({ "threadId": id })).await {
                for old in list.get("data").and_then(Value::as_array).into_iter().flatten().filter_map(|entry| entry.get("id").and_then(Value::as_str)) {
                    let _ = client.call("thread/queue/delete", json!({ "threadId": id, "queuedSubmissionId": old })).await;
                }
            }
            // The turn first, so it does not start another agent; Codex leaves the ones it has working.
            if let Some(turn) = turn { interrupt(&client, &id, &turn, &kept).await; }
            let working: Vec<(String, String)> = state.lock().map(|state| state.agents.iter().filter(|(_, agent)| !agent.turn.is_empty()).map(|(id, agent)| (id.clone(), agent.turn.clone())).collect()).unwrap_or_default();
            for (thread, turn) in working { interrupt(&client, &thread, &turn, &kept).await; }
            if !running { let _ = events.send(HarnessEvent::Settled); }
        });
    }
    fn steer(&self, text: String) -> bool {
        self.steer_with_images(text, Vec::new())
    }
    fn follow_up(&self, text: String) -> bool { self.call("thread/queue/add", json!({ "input": [{ "type": "text", "text": text, "text_elements": [] }], "clientUserMessageId": crate::chats::uuid_v4() }), true); true }
    fn replace_queue(&self, steering: &[String], follow_up: &[String]) -> bool {
        let client = Arc::clone(&self.client); let id = self.thread(); let state = Arc::clone(&self.state); let events = self.events.clone();
        // Codex has no edit and no steering queue: delete what it holds and add only follow-ups.
        let _ = steering;
        let messages = follow_up.to_vec();
        tokio::spawn(async move {
            let listed = client.call("thread/queue/list", json!({ "threadId": id })).await.ok();
            for old in listed.as_ref().and_then(|list| list.get("data")).and_then(Value::as_array).into_iter().flatten().filter_map(|entry| entry.get("id").and_then(Value::as_str)) {
                let _ = client.call("thread/queue/delete", json!({ "threadId": id, "queuedSubmissionId": old })).await;
            }
            for text in messages { let _ = client.call("thread/queue/add", json!({ "threadId": id, "input": [{ "type": "text", "text": text, "text_elements": [] }], "clientUserMessageId": crate::chats::uuid_v4() })).await; }
            refresh_queue(&client, &state, &events, &id).await;
        });
        true
    }
    fn compact(&self, _instructions: Option<&str>) -> bool {
        let completed = Arc::new((std::sync::Mutex::new(false), std::sync::Condvar::new()));
        if let Ok(mut state) = self.state.lock() { state.compact_done = Some(Arc::clone(&completed)); }
        let id = self.thread();
        let request = self.client.call("thread/compact/start", json!({ "threadId": id }));
        if let Err(error) = crate::jsonrpc::block_on(request) {
            if let Ok(mut state) = self.state.lock() { state.compact_done.take(); }
            let _ = self.events.send(HarnessEvent::Notice { level: NoticeLevel::Error, text: error });
            return false;
        }
        // This method is used on the HTTP blocking pool; it returns once Codex has really
        // completed, without silently sending a later user edit into an unfinished compaction.
        let (lock, wake) = &*completed;
        let Ok(mut done) = lock.lock() else { return false; };
        let deadline = std::time::Instant::now() + Duration::from_secs(180);
        loop {
            if *done { return true; }
            let left = deadline.saturating_duration_since(std::time::Instant::now());
            if left.is_zero() { return false; }
            let Ok((guard, _)) = wake.wait_timeout(done, left) else { return false; };
            done = guard;
        }
    }
    fn rename(&self, name: &str) -> bool {
        if name.trim().is_empty() { return false; }
        if let Ok(mut state) = self.state.lock() { state.title = Some(name.to_string()); }
        self.call("thread/name/set", json!({ "name": name }), true); true
    }
    fn config(&self) -> Option<Value> { self.state.lock().ok().map(|state| state.config()) }
    fn models(&self) -> Option<Value> { self.state.lock().ok().and_then(|state| (!state.models.is_empty()).then(|| json!(state.models))) }
    fn refresh_models(&self) -> bool {
        let client = Arc::clone(&self.client); let state = Arc::clone(&self.state); let events = self.events.clone();
        tokio::spawn(async move {
            let Ok(result) = client.call("model/list", json!({ "includeHidden": false })).await else { return; };
            let models = result.get("data").and_then(Value::as_array).into_iter().flatten().filter_map(model_info).collect::<Vec<_>>();
            if models.is_empty() { return; }
            if let Ok(mut state) = state.lock() { state.models = models; let _ = events.send(HarnessEvent::Config { config: state.config() }); }
        });
        true
    }
    fn set_config(&self, patch: &Value) -> bool {
        let starting = !self.ready.load(std::sync::atomic::Ordering::SeqCst);
        // The model first: a level is checked against the levels of the model it will run on.
        if let Some(model) = patch.get("model").and_then(Value::as_str) {
            if !self.state.lock().map(|state| state.models.is_empty() || state.models.iter().any(|entry| entry.get("key").and_then(Value::as_str) == Some(model))).unwrap_or(false) { return false; }
            // Codex says a window only with a turn's usage: until the next one, the new model's comes from Codex's own catalog.
            let window = catalog_window(&self.home, model);
            if let Ok(mut state) = self.state.lock() {
                if starting { state.picked_model = Some(model.to_string()); }
                state.reading.on(Some(model), window);
                state.model = Some(model.to_string());
            }
            self.call("thread/settings/update", json!({ "model": model }), true);
        }
        if let Some(level) = patch.get("thinkingLevel").and_then(Value::as_str) {
            let valid = self.state.lock().map(|state| state.config().get("thinkingLevels").and_then(Value::as_array).is_some_and(|levels| levels.iter().any(|candidate| candidate == level))).unwrap_or(false);
            if !valid { return false; }
            if let Ok(mut state) = self.state.lock() { if starting { state.picked_effort = Some(level.to_string()); } state.effort = Some(level.to_string()); }
        }
        if let Some(mode) = patch.get("permissionMode").and_then(Value::as_str) {
            let Some((approval, _, sandbox)) = policy(mode) else { return false; };
            if let Ok(mut state) = self.state.lock() { if starting { state.picked_mode = Some(mode.to_string()); } state.mode = mode.to_string(); }
            self.call("thread/settings/update", json!({ "approvalPolicy": approval, "sandboxPolicy": sandbox }), true);
        }
        self.send_config(); true
    }
    fn prompt_with_images(&self, text: String, _source: Option<&'static str>, images: Vec<Value>) {
        if self.detached { return self.refuse_detached(); }
        let (_id, model, effort) = self.state.lock().map(|state| (state.thread.clone(), state.model.clone(), state.effort.clone())).unwrap_or_default();
        let input = match user_input(text, &images) {
            Ok(input) => input,
            Err(message) => {
                let _ = self.events.send(HarnessEvent::Rejected { message: message.clone() });
                let _ = self.events.send(HarnessEvent::Notice { level: NoticeLevel::Error, text: message });
                let _ = self.events.send(HarnessEvent::Settled);
                return;
            }
        };
        let mut fields = json!({ "input": input });
        if let Some(model) = model { fields["model"] = json!(model) }
        if let Some(effort) = effort { fields["effort"] = json!(effort) }
        self.call("turn/start", fields, true);
    }
    fn steer_with_images(&self, text: String, images: Vec<Value>) -> bool {
        let input = match user_input(text.clone(), &images) {
            Ok(input) => input,
            Err(text) => { let _ = self.events.send(HarnessEvent::Notice { level: NoticeLevel::Error, text }); return false }
        };
        let id = crate::chats::uuid_v4();
        // A chat reads as running once its prompt is sent, a moment before Codex names the turn a steer must
        // quote. This runs on the blocking pool, so wait for the name instead of refusing the message.
        let named = std::time::Instant::now() + std::time::Duration::from_secs(3);
        while self.state.lock().is_ok_and(|state| state.turn.is_none()) && std::time::Instant::now() < named {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let (thread, turn) = {
            let Ok(mut state) = self.state.lock() else { return false };
            let Some(turn) = state.turn.clone() else { return false };
            state.steering.push(PendingSteer { id: id.clone(), turn: turn.clone(), text: text.clone() });
            let _ = self.events.send(state.queue_event());
            (state.thread.clone(), turn)
        };
        match crate::jsonrpc::block_on(self.client.call(
            "turn/steer", json!({ "threadId": thread, "expectedTurnId": turn, "input": input }),
        )) {
            Ok(_) => true,
            Err(text) => {
                if let Ok(mut state) = self.state.lock() {
                    state.steering.retain(|entry| entry.id != id);
                    let _ = self.events.send(state.queue_event());
                }
                let _ = self.events.send(HarnessEvent::Notice { level: NoticeLevel::Error, text });
                false
            }
        }
    }
    fn follow_up_with_images(&self, text: String, images: Vec<Value>) -> bool {
        let input = match user_input(text, &images) {
            Ok(input) => input,
            Err(text) => { let _ = self.events.send(HarnessEvent::Notice { level: NoticeLevel::Error, text }); return false }
        };
        self.call("thread/queue/add", json!({ "input": input, "clientUserMessageId": crate::chats::uuid_v4() }), true);
        true
    }
    fn set_permission_mode(&self, mode: &str) -> bool { self.set_config(&json!({ "permissionMode": mode })) }
    fn respond(&self, request_id: &str, answer: Value) {
        let Some((id, kind)) = self.requests.lock().ok().and_then(|mut requests| requests.remove(request_id)) else { return; };
        let value = answer.get("value").and_then(Value::as_str).unwrap_or("");
        match kind {
            RequestKind::Command { available, legacy } => {
                let decision = if legacy {
                    match value { ALLOW_SESSION => "approved_for_session", ALLOW_ONCE => "approved", DENY => "denied", _ => "abort" }
                } else {
                    match value { ALLOW_SESSION => "acceptForSession", ALLOW_ONCE => "accept", _ if value == DENY && available.contains(&"decline".to_string()) => "decline", _ => "cancel" }
                };
                self.client.respond(&id, json!({ "decision": decision }));
            }
            RequestKind::Files { legacy } => {
                let decision = match (legacy, value) { (true, ALLOW_ONCE) => "approved", (true, ALLOW_SESSION) => "approved_for_session", (true, DENY) => "denied", (true, _) => "abort", (false, ALLOW_ONCE) => "accept", (false, ALLOW_SESSION) => "acceptForSession", _ => "decline" };
                self.client.respond(&id, json!({ "decision": decision }));
            }
            RequestKind::Question { mut remaining, mut answered } => {
                if !matches!(answer.get("kind").and_then(Value::as_str), Some("select" | "input")) {
                    self.client.respond(&id, json!({ "answers": {} })); return;
                }
                // Preserve native question ids in every accumulated answer. Only the last pending
                // card closes the server request; the previous card's reply cannot strand another.
                answered.insert(qid_from_request(request_id), value.to_string());
                if !remaining.is_empty() {
                    let (question_id, question) = remaining.remove(0);
                    let Some(request) = question_card(&id, &question_id, &question) else { return };
                    let next_id = request.id.clone();
                    if let Ok(mut held) = self.requests.lock() { held.insert(next_id, (id, RequestKind::Question { remaining, answered })); }
                    let _ = self.events.send(HarnessEvent::Request(request));
                    return;
                }
                self.client.respond(&id, json!({ "answers": answered.into_iter().map(|(qid, text)| (qid, json!({ "answers": [text] }))).collect::<serde_json::Map<_,_>>() }));
            }
        }
    }
    fn usage(&self) -> Option<Value> { self.state.lock().ok().and_then(|state| state.usage.clone()) }
    fn context(&self) -> Option<Value> {
        let mut state = self.state.lock().ok()?;
        let model = state.model.clone();
        state.reading.on(model.as_deref(), None);
        state.reading.usage()
    }
    fn raw_tool_names(&self) -> bool { true }
    fn dispose(&self) {
        self.disposed.store(true, std::sync::atomic::Ordering::SeqCst);
        let ready = self.ready.load(std::sync::atomic::Ordering::SeqCst);
        // Codex 0.177 serializes per-thread writers through its own locks: a child killed while
        // it still holds the writer makes the next open's `thread/resume` fail with "already has
        // an active writer". Unsubscribing first hands the writer back, and the kill's own wait
        // keeps a quick reopen from racing the old child's teardown.
        if ready && !self.thread().is_empty() {
            let client = Arc::clone(&self.client);
            let id = self.thread();
            let _ = crate::jsonrpc::block_on(async move {
                let _ = tokio::time::timeout(Duration::from_secs(5), client.call("thread/unsubscribe", json!({ "threadId": id }))).await;
            });
        }
        self.client.kill();
    }
}

/// A request's id as one text, whether Codex writes it as a number or a string.
fn js_id(id: &Value) -> String { id.as_str().map_or_else(|| id.to_string(), str::to_string) }
fn qid_from_request(id: &str) -> String {
    id.split_once(':').map(|(_, qid)| qid).unwrap_or(id).to_string()
}

async fn refresh_queue(client: &Arc<Transport>, state: &Arc<Mutex<State>>, events: &UnboundedSender<HarnessEvent>, id: &str) {
    let Ok(list) = client.call("thread/queue/list", json!({ "threadId": id })).await else { return; };
    let queue = list.get("data").and_then(Value::as_array).into_iter().flatten().map(|entry| entry.get("input").and_then(Value::as_array).into_iter().flatten().filter_map(|input| input.get("text").and_then(Value::as_str)).filter(|text| !text.is_empty()).collect::<Vec<_>>().join("\n")).collect::<Vec<_>>();
    if let Ok(mut state) = state.lock() {
        state.queue = queue;
        let _ = events.send(state.queue_event());
    }
}
fn interaction(id: String, kind: &str, title: String, message: String, options: Option<Vec<String>>, details: Option<Vec<String>>) -> InteractionRequest {
    InteractionRequest { id, kind: kind.to_string(), title, message: bounded(&message, 2000), options, option_details: details, secret: None, created_at: now_ms() }
}

fn question_card(request_id: &Value, question_id: &str, question: &Value) -> Option<InteractionRequest> {
    let options = question.get("options").and_then(Value::as_array).into_iter().flatten().filter_map(|option| option.get("label").and_then(Value::as_str)).filter(|label| !label.is_empty()).map(str::to_string).collect::<Vec<_>>();
    let details = question.get("options").and_then(Value::as_array).into_iter().flatten().filter_map(|option| option.get("description").and_then(Value::as_str)).map(str::to_string).collect::<Vec<_>>();
    let title = string_field(question.get("header"));
    Some(interaction(format!("{request_id}:{question_id}"), if options.is_empty() { "input" } else { "select" }, if title.is_empty() { "Codex asks".to_string() } else { title }, string_field(question.get("question")), (!options.is_empty()).then_some(options), details.iter().any(|detail| !detail.is_empty()).then_some(details)))
}

fn open_server_request(id: &Value, method: &str, params: &Value) -> Option<(InteractionRequest, RequestKind)> {
    match method {
        "item/commandExecution/requestApproval" | "execCommandApproval" => {
            let available = params.get("availableDecisions").and_then(Value::as_array).into_iter().flatten().filter_map(|decision| decision.as_str().map(str::to_string).or_else(|| decision.as_object().and_then(|object| object.keys().next().cloned()))).collect::<Vec<_>>();
            let accept = available.is_empty() || available.iter().any(|decision| matches!(decision.as_str(), "accept" | "acceptWithExecpolicyAmendment"));
            let session = available.is_empty() || available.iter().any(|decision| decision == "acceptForSession");
            let options = [accept.then(|| ALLOW_ONCE.to_string()), session.then(|| ALLOW_SESSION.to_string()), Some(DENY.to_string())].into_iter().flatten().collect::<Vec<_>>();

            let command = params.get("command").map(|value| if let Some(parts) = value.as_array() { parts.iter().map(|part| part.as_str().map(str::to_string).unwrap_or_else(|| part.to_string())).collect::<Vec<_>>().join(" ") } else { string_field(Some(value)) }).unwrap_or_default();
            let message = [command, string_field(params.get("cwd")), string_field(params.get("reason"))].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join("\n");
            Some((interaction(id.to_string(), "select", "Run this command?".to_string(), message, Some(options), None), RequestKind::Command { available, legacy: method == "execCommandApproval" }))
        }
        "item/fileChange/requestApproval" | "applyPatchApproval" => {
            let reason = string_field(params.get("reason")); let root = string_field(params.get("grantRoot"));
            let message = [if reason.is_empty() { "Codex wants to change files in this workspace".to_string() } else { reason }, if root.is_empty() { String::new() } else { format!("Under {root}") }].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join("\n");
            Some((interaction(id.to_string(), "select", "Apply these file changes?".to_string(), message, Some(vec![ALLOW_ONCE.to_string(), ALLOW_SESSION.to_string(), DENY.to_string()]), None), RequestKind::Files { legacy: method == "applyPatchApproval" }))
        }
        "item/tool/requestUserInput" => {
            let questions = params.get("questions").and_then(Value::as_array).into_iter().flatten().filter_map(|question| Some((string_field(question.get("id")), question.clone()))).filter(|(id, _)| !id.is_empty()).collect::<Vec<_>>();
            let (qid, question) = questions.first().cloned()?;
            let card = question_card(id, &qid, &question)?;
            Some((card, RequestKind::Question { remaining: questions.into_iter().skip(1).collect(), answered: HashMap::new() }))
        }
        _ => None,
    }
}

fn assistant_start(state: &mut State, draft: &mut (String, String, bool), events: &mut Vec<HarnessEvent>) {
    if draft.2 { return; }
    draft.2 = true; events.push(HarnessEvent::AssistantStart { model: state.model.clone() });
}
fn mcp_name(item: &Value) -> String {
    format!("{}.{}", { let server = string_field(item.get("server")); if server.is_empty() { "mcp".to_string() } else { server } }, { let tool = string_field(item.get("tool")); if tool.is_empty() { "tool".to_string() } else { tool } })
}

fn fold_agent(method: &str, params: &Value, thread: &str, state: &mut State) -> Option<HarnessEvent> {
    let agent = state.agent(thread);
    let item = &params["item"];
    match (method, item["type"].as_str()) {
        ("turn/started", _) => (agent.turn, agent.status) = (string_field(params["turn"].get("id")), "running"),
        ("turn/completed", _) => {
            agent.turn.clear();
            agent.activity.clear();
            agent.status = match params["turn"]["status"].as_str() { Some("completed") => "done", Some("interrupted") => "stopped", _ => "failed" };
        }
        ("item/started", Some("commandExecution")) => {
            agent.activity.push(crate::codex_transcript::shell_command(&string_field(item.get("command"))));
            if agent.activity.len() > 4 { agent.activity.remove(0); }
        }
        ("item/completed", Some("agentMessage")) => agent.output = string_field(item.get("text")),
        _ => return None,
    }
    (!agent.call.is_empty()).then(|| HarnessEvent::ToolUpdate { tool_call_id: agent.call.clone(), output: String::new(), details: Some(agent.details(thread)) })
}

/// Codex's interrupt leaves the turn's commands going, while their rows say they were cut off: end those too, not what
/// an earlier turn left (`kept`).
async fn interrupt(client: &Transport, thread: &str, turn: &str, kept: &std::collections::BTreeSet<String>) {
    let _ = client.call("turn/interrupt", json!({ "threadId": thread, "turnId": turn })).await;
    let terminals = client.call("thread/backgroundTerminals/list", json!({ "threadId": thread })).await.unwrap_or_default();
    for terminal in terminals["data"].as_array().into_iter().flatten().filter(|terminal| !kept.contains(terminal["itemId"].as_str().unwrap_or_default())) {
        let _ = client.call("thread/backgroundTerminals/terminate", json!({ "threadId": thread, "processId": terminal["processId"] })).await;
    }
}

/// Event fold: accumulated draft state is protected only around synchronous extraction. No lock
/// is held across an RPC `.await`; queue refresh is scheduled after that state guard is released.
fn fold_notification(method: &str, params: &Value, state: &Arc<Mutex<State>>, events: &UnboundedSender<HarnessEvent>) -> bool {
    let mut folded = Vec::new();
    if let Ok(mut state) = state.lock() {
        let state = &mut *state;
        // An agent Codex spawned speaks on this connection too, under its own thread: never this chat's turn, text or usage.
        if let Some(from) = params.get("threadId").and_then(Value::as_str).filter(|from| !from.is_empty() && !state.thread.is_empty() && *from != state.thread) {
            if let Some(event) = fold_agent(method, params, from, state) { let _ = events.send(event); }
            return false;
        }
        match method {
            "turn/started" => {
                let incoming = params.get("turn").and_then(|turn| turn.get("id")).and_then(Value::as_str).map(str::to_string).or_else(|| state.turn.clone());
                let already_completed = params.get("turn").and_then(|turn| turn.get("status")).and_then(Value::as_str).is_some_and(|status| status != "inProgress");
                if incoming.is_none() || already_completed || state.settled_turns.contains(incoming.as_deref().unwrap_or("")) { return false; }
                if !state.running { folded.push(HarnessEvent::Busy); }
                state.running = true;
                state.turn = incoming;
            }
            "turn/completed" => {
                let turn = params.get("turn").unwrap_or(&Value::Null);
                let id = string_field(turn.get("id"));
                if state.settled_turns.contains(&id) { return false; }
                let pending = state.steering.len();
                state.steering.retain(|entry| !id.is_empty() && entry.turn != id);
                if pending != state.steering.len() { folded.push(state.queue_event()); }
                if id.is_empty() || state.turn.as_ref().is_none_or(|current| current == &id) {
                    state.running = false;
                    state.turn = None;
                    state.drafts.clear();
                    // A stop ends its own commands too (`stop`); only a finished turn leaves them running, and those
                    // outlast a later stop: each call returns what it printed so far and holds the job.
                    if turn.get("status").and_then(Value::as_str) == Some("interrupted") { state.commands.retain(|_, open| open.left); }
                    for (id, open) in state.commands.iter_mut().filter(|(_, open)| !open.left) {
                        open.left = true;
                        let job = crate::jobs::ended_job(id, "running", &open.command, "", None, "").to_json();
                        folded.push(HarnessEvent::ToolEnd { tool_call_id: id.clone(), output: std::mem::take(&mut open.output), is_error: false, details: Some(json!({ "backgroundJob": job })) });
                    }
                }
                let status = turn.get("status").and_then(Value::as_str);
                match status {
                    Some("failed") => folded.push(HarnessEvent::Notice { level: NoticeLevel::Error, text: { let message = string_field(turn.get("error").and_then(|error| error.get("message"))); if message.is_empty() { "Codex failed the run".to_string() } else { message } } }),
                    Some("interrupted") => folded.push(HarnessEvent::Notice { level: NoticeLevel::Info, text: "Run stopped".to_string() }),
                    _ => {}
                }
                if !id.is_empty() { state.last_turn = Some(id.clone()); state.settled_turns.insert(id); }
                let usage = state.usage.get_or_insert_with(State::usage);
                usage["turns"] = json!(usage.get("turns").and_then(Value::as_u64).unwrap_or(0) + 1);
                folded.push(HarnessEvent::Settled);
            }
            "item/started" => {
                let item = params.get("item").unwrap_or(&Value::Null);
                let id = string_field(item.get("id"));
                match item.get("type").and_then(Value::as_str) {
                    // The spawn returns at once and the agent works on beside the turn. Its later activities are about
                    // one already shown.
                    Some("subAgentActivity") if !id.is_empty() && item["kind"] == "started" => {
                        let thread = string_field(item.get("agentThreadId"));
                        if thread.is_empty() || !state.agent(&thread).call.is_empty() { return false; }
                        let path = string_field(item.get("agentPath"));
                        let agent = state.agent(&thread);
                        agent.call = id.clone();
                        if let Some(name) = path.rsplit('/').next().filter(|name| !name.is_empty()) { agent.name = name.to_string(); }
                        folded.push(HarnessEvent::ToolStart { tool_call_id: id.clone(), name: "spawn_agent".to_string(), args: json!({ "agent": agent.name }) });
                        folded.push(HarnessEvent::ToolEnd { tool_call_id: id, output: String::new(), is_error: false, details: Some(agent.details(&thread)) });
                    }
                    Some("userMessage") => {
                        let content = item.get("content").and_then(Value::as_array).cloned().unwrap_or_default();
                        let text = content.iter().filter_map(|row| row.get("text").and_then(Value::as_str)).filter(|row| !row.is_empty()).collect::<Vec<_>>().join("\n");
                        let images = content.iter().filter(|row| matches!(row.get("type").and_then(Value::as_str), Some("image" | "localImage"))).count();
                        if !state.running { state.running = true; folded.push(HarnessEvent::Busy); }
                        let turn = string_field(params.get("turnId"));
                        let at = state.steering.iter().position(|entry| entry.turn == turn && entry.text == text);
                        if let Some(at) = at {
                            state.steering.remove(at);
                            folded.push(state.queue_event());
                        }
                        folded.push(HarnessEvent::UserMessage { text, image_count: (images > 0).then_some(images as u32), images: Vec::new(), source: None, interjected: at.is_some() });
                    }
                    Some("reasoning" | "agentMessage") if !id.is_empty() => { state.drafts.insert(id, Default::default()); }
                    Some("commandExecution") if !id.is_empty() => {
                        let command = crate::codex_transcript::shell_command(&string_field(item.get("command")));
                        state.commands.insert(id.clone(), OpenCommand { command: command.clone(), output: String::new(), left: false });
                        folded.push(HarnessEvent::ToolStart { tool_call_id: id, name: "shell".to_string(), args: json!({ "command": command, "cwd": string_field(item.get("cwd")) }) });
                    }
                    Some("fileChange") if !id.is_empty() => folded.push(HarnessEvent::ToolStart { tool_call_id: id, name: "apply_patch".to_string(), args: json!({ "files": item.get("changes").and_then(Value::as_array).into_iter().flatten().filter_map(|change| change.get("path").and_then(Value::as_str)).collect::<Vec<_>>() }) }),
                    Some("mcpToolCall") if !id.is_empty() => folded.push(HarnessEvent::ToolStart { tool_call_id: id, name: mcp_name(item), args: item.get("arguments").cloned().unwrap_or_else(|| json!({})) }),
                    Some("dynamicToolCall") if !id.is_empty() => {
                        let args = crate::codex_exec::source(item).map(Value::String).unwrap_or_else(|| item.get("arguments").cloned().unwrap_or_else(|| json!({})));
                        folded.push(HarnessEvent::ToolStart { tool_call_id: id, name: { let name = string_field(item.get("tool")); if name.is_empty() { "tool".to_string() } else { name } }, args });
                    }
                    Some("webSearch") if !id.is_empty() => folded.push(HarnessEvent::ToolStart { tool_call_id: id, name: "web_search".to_string(), args: json!({ "query": string_field(item.get("action").and_then(|action| action.get("query").or_else(|| action.get("url")))) }) }),
                    Some("imageView") if !id.is_empty() => folded.push(HarnessEvent::ToolStart { tool_call_id: id, name: "view_image".to_string(), args: json!({ "path": string_field(item.get("path")) }) }),
                    Some("plan") if !id.is_empty() => folded.push(HarnessEvent::ToolStart { tool_call_id: id, name: "update_plan".to_string(), args: json!({}) }),
                    Some("contextCompaction") => folded.push(HarnessEvent::Compacting { active: true }),
                    _ => {}
                }
            }
            "item/agentMessage/delta" | "item/reasoning/summaryTextDelta" | "item/reasoning/textDelta" => {
                let text = string_field(params.get("delta"));
                if let Some(draft) = state.drafts.get_mut(&string_field(params.get("itemId"))) && !text.is_empty() {
                    if method == "item/agentMessage/delta" { draft.0.push_str(&text); } else { draft.1.push_str(&text); }
                    if !draft.2 {
                        draft.2 = true;
                        folded.push(HarnessEvent::AssistantStart { model: state.model.clone() });
                    }
                    folded.push(HarnessEvent::AssistantDelta { field: if method == "item/agentMessage/delta" { DeltaField::Text } else { DeltaField::Thinking }, delta: text });
                }
            }
            "item/completed" => {
                let item = params.get("item").unwrap_or(&Value::Null);
                let id = string_field(item.get("id"));
                match item.get("type").and_then(Value::as_str) {
                    Some("agentMessage" | "reasoning") => {
                        let mut draft = state.drafts.remove(&id).unwrap_or_default();
                        let (text, thinking) = if item.get("type").and_then(Value::as_str) == Some("agentMessage") {
                            if draft.0.is_empty() { draft.0 = string_field(item.get("text")); }
                            (draft.0.clone(), draft.1.clone())
                        } else {
                            let thinking = if !draft.1.is_empty() { draft.1.clone() } else { item.get("summary").and_then(Value::as_array).into_iter().flatten().chain(item.get("content").and_then(Value::as_array).into_iter().flatten()).filter_map(|part| part.get("text").and_then(Value::as_str).or_else(|| part.as_str())).filter(|part| !part.is_empty()).collect::<Vec<_>>().join("\n\n") };
                            (draft.0.clone(), thinking)
                        };
                        if (draft.2 || !text.is_empty() || !thinking.is_empty()) && (!text.is_empty() || !thinking.is_empty()) {
                            assistant_start(state, &mut draft, &mut folded);
                            folded.push(HarnessEvent::AssistantEnd { text, thinking, error: None, usage: None });
                            if item.get("type").and_then(Value::as_str) == Some("agentMessage") { bump_usage(state, "steps"); }
                        }
                    }
                    Some("commandExecution") => {
                        let status = string_field(item.get("status")); let code = item.get("exitCode").and_then(Value::as_i64);
                        let output = string_field(item.get("aggregatedOutput"));
                        let left = state.commands.remove(&id).filter(|open| open.left).map(|open| crate::jobs::ended_job(&id, &status, &open.command, "", code, &output));
                        folded.push(HarnessEvent::ToolEnd { tool_call_id: id, output, is_error: matches!(status.as_str(), "failed" | "declined") || code.is_some_and(|code| code != 0), details: Some(json!({ "exit": code })) });
                        // Codex tells the agent nothing, so this starts no run: the line is for the person who asked for it.
                        folded.extend(left.iter().flat_map(|job| crate::jobs::job_end_events(job, false)));
                    }
                    Some("fileChange") => {
                        let status = string_field(item.get("status"));
                        folded.push(HarnessEvent::ToolEnd { tool_call_id: id, output: match status.as_str() { "completed" => "Applied".to_string(), "declined" => "Declined".to_string(), "failed" => "The patch did not apply".to_string(), _ => String::new() }, is_error: matches!(status.as_str(), "failed" | "declined"), details: Some(json!({ "changes": item.get("changes").cloned().unwrap_or_else(|| json!([])) })) });
                    }
                    Some("mcpToolCall") => {
                        let result = item.get("result").unwrap_or(&Value::Null);
                        let output = result.get("content").and_then(Value::as_array).into_iter().flatten().filter_map(|part| part.get("text").and_then(Value::as_str)).filter(|part| !part.is_empty()).collect::<Vec<_>>().join("\n");
                        let is_error = item.get("error").is_some_and(Value::is_object) || item.get("status").and_then(Value::as_str) == Some("failed") || result.get("isError").and_then(Value::as_bool) == Some(true);
                        let render = crate::history::render_from_output(&mcp_name(item), item.get("arguments").unwrap_or(&Value::Null), &output);
                        let output = if render.is_some() { crate::history::strip_render_marker(&output) } else { output };
                        folded.push(HarnessEvent::ToolEnd { tool_call_id: id, output, is_error, details: render.map(|render| json!({ "htmlRender": render })) });
                    }
                    Some("dynamicToolCall") if crate::codex_exec::source(item).is_some() => {
                        let source = crate::codex_exec::source(item).unwrap_or_default();
                        let parsed = crate::codex_exec::shape(&source, item);
                        folded.push(HarnessEvent::ToolEnd { tool_call_id: id, output: parsed.output, is_error: item.get("success").and_then(Value::as_bool) == Some(false) || parsed.exit_code.is_some_and(|code| code != 0), details: Some(item.clone()) });
                    }
                    Some("dynamicToolCall") => folded.push(HarnessEvent::ToolEnd { tool_call_id: id, output: item.get("contentItems").and_then(Value::as_array).into_iter().flatten().filter_map(|part| part.get("text").and_then(Value::as_str)).filter(|part| !part.is_empty()).collect::<Vec<_>>().join("\n"), is_error: item.get("success").and_then(Value::as_bool) == Some(false), details: None }),
                    Some("webSearch") => folded.push(HarnessEvent::ToolEnd { tool_call_id: id, output: string_field(item.get("status")), is_error: false, details: None }),
                    Some("imageView") => folded.push(HarnessEvent::ToolEnd { tool_call_id: id, output: String::new(), is_error: false, details: None }),
                    Some("plan") => { let plan = string_field(item.get("text")); folded.push(HarnessEvent::ToolEnd { tool_call_id: id, output: plan.clone(), is_error: false, details: Some(json!({ "plan": plan })) }); }
                    Some("contextCompaction") => {
                        folded.push(HarnessEvent::Compacting { active: false });
                        folded.push(HarnessEvent::Notice { level: NoticeLevel::Info, text: "Compacted conversation".to_string() });
                        if let Some(signal) = state.compact_done.take() {
                            let (mutex, wake) = &*signal;
                            if let Ok(mut done) = mutex.lock() { *done = true; wake.notify_all(); }
                        }
                    }
                    _ => {}
                }
            }
            "item/commandExecution/outputDelta" => {
                let (id, delta) = (string_field(params.get("itemId")), string_field(params.get("delta")));
                if let Some(open) = state.commands.get_mut(&id).filter(|open| !open.left) {
                    open.output.push_str(&delta);
                    if open.output.len() > MAX_OPEN_OUTPUT { open.output = crate::history::bound_text(open.output.as_str(), MAX_OPEN_OUTPUT / 4).0; }
                }
                folded.push(HarnessEvent::ToolUpdate { tool_call_id: id, output: delta, details: None });
            }
            "account/rateLimits/updated" => {
                if let Some(snapshot) = params.get("rateLimits") { folded.push(HarnessEvent::Limits(rate_limits_account(snapshot))); }
            }
            "thread/tokenUsage/updated" => {
                let total = params.get("tokenUsage").and_then(|usage| usage.get("total")).unwrap_or(&Value::Null);
                let last = params.get("tokenUsage").and_then(|usage| usage.get("last")).unwrap_or(&Value::Null);
                let input = total.get("inputTokens").and_then(Value::as_u64).unwrap_or(0);
                let cached = total.get("cachedInputTokens").and_then(Value::as_u64).unwrap_or(0);
                let written = total.get("cacheWriteInputTokens").and_then(Value::as_u64).unwrap_or(0);
                let usage = state.usage.get_or_insert_with(State::usage);
                usage["input"] = json!(input.saturating_sub(cached).saturating_sub(written));
                usage["cachedInput"] = json!(cached); usage["cacheWrite"] = json!(written); usage["output"] = json!(total.get("outputTokens").and_then(Value::as_u64).unwrap_or(0));
                let window = params.get("tokenUsage").and_then(|usage| usage.get("modelContextWindow")).and_then(Value::as_u64).unwrap_or(0);
                let tokens = last.get("totalTokens").or_else(|| last.get("inputTokens")).and_then(Value::as_u64).unwrap_or(0);
                if window > 0 && tokens > 0 {
                    let model = state.model.clone();
                    state.reading.report(tokens as f64, window as f64, model.as_deref());
                    folded.push(HarnessEvent::ContextChanged);
                }
            }
            "thread/name/updated" => { let title = string_field(params.get("threadName")); if !title.is_empty() { state.title = Some(title.clone()); folded.push(HarnessEvent::Title { title }); } }
            "error" => folded.push(HarnessEvent::Notice { level: if params.get("willRetry").and_then(Value::as_bool) == Some(true) { NoticeLevel::Warning } else { NoticeLevel::Error }, text: { let message = string_field(params.get("error").and_then(|error| error.get("message"))); if message.is_empty() { "Codex reported an error".to_string() } else { message } } }),
            "configWarning" | "deprecationNotice" | "warning" => {
                let text = string_field(params.get(if method == "warning" { "message" } else { "summary" }));
                // Codex 0.174 sends this both as a config warning and as a thread warning.
                let deprecated = method == "deprecationNotice" || text.starts_with("`[features].multi_agent` is deprecated.");
                // Codex 0.179 tells whoever drives its app-server how to page a resume. It is no news to the person reading the chat.
                if !text.is_empty() && !text.starts_with("Full-history hydration is deprecated") {
                    if deprecated {
                        if state.config_notices.insert(text.clone()) {
                            folded.push(HarnessEvent::AmbientNotice { level: NoticeLevel::Info, text });
                        }
                    } else if method == "configWarning" {
                        folded.push(HarnessEvent::Notice { level: NoticeLevel::Warning, text });
                    }
                }
            }
            _ => {}
        }
    }
    for event in folded { let _ = events.send(event); }
    method == "thread/queue/changed"
}
fn bump_usage(state: &mut State, key: &str) {
    let usage = state.usage.get_or_insert_with(State::usage);
    usage[key] = json!(usage.get(key).and_then(Value::as_u64).unwrap_or(0) + 1);
}

/// Metadata calls use one connection rather than spawning a fresh app-server per listing
/// refresh: the home's managed daemon WebSocket when it has one, else a stdio child this
/// process owns. The guarded adapter lock is released before every blocking RPC.
struct Probe { client: Arc<Transport>, used: i64 }
/// The probe/listing pieces of one Codex adapter, cloneable so a background listing can ask
/// thread/list without owning the adapter (whose drop kills its probe child).
#[derive(Clone)]
struct ProbeContext {
    program: String,
    args: Vec<String>,
    env: awui_core::user_config::EnvMap,
    home: PathBuf,
    probe: Arc<Mutex<Option<Probe>>>,
    probe_idle: Duration,
    probe_error: Arc<Mutex<Option<String>>>,
}
impl ProbeContext {
    fn own(&self, key: &str) -> Option<String> { self.env.0.iter().find(|(name, _)| name == key).map(|(_, value)| value.clone()).filter(|value| !value.is_empty()) }
    fn agent_home(&self) -> PathBuf { self.own("CODEX_HOME").or_else(|| std::env::var("CODEX_HOME").ok()).map(PathBuf::from).unwrap_or_else(|| self.home.join(".codex")) }
    fn probe_connection(&self) -> Arc<Transport> {
        // Never drop the adapter's cached process while its guard is held.
        let cached = self.probe.lock().ok().and_then(|probe| probe.as_ref().map(|probe| Arc::clone(&probe.client)));
        if let Some(client) = cached {
            // A managed daemon's socket can close under it (the daemon restarts); a cached
            // closed connection must not answer a later call with an instant error, so the
            // cache drops it and the next probe reconnects. The stdio child has no such edge.
            if let Transport::Managed(socket) = client.as_ref() {
                if !socket.closed() {
                    return client;
                }
                if let Ok(mut probe) = self.probe.lock() { *probe = None; }
            } else {
                return client;
            }
        }
        // The home's managed daemon is the first choice: one client of the daemon's own writer
        // locks, no second app-server process for a home that already has one. A failed
        // handshake is reported, never a fallback child racing the daemon's metadata store.
        let transport = if let Some(managed) = self.managed_probe() {
            managed
        } else {
            let Ok((client, incoming)) = RpcClient::spawn_with_env(&self.program, &self.args, &self.home, &crate::launch::child_env(&self.env.0)) else {
                return Transport::stdio_detached();
            };
            let transport = Arc::new(Transport::Stdio(client));
            spawn_probe_responder(Arc::clone(&transport), incoming);
            initialize_transport(&transport);
            if let Ok(mut held) = self.probe_error.lock() { *held = None; }
            transport
        };
        let mut holder = self.probe.lock().map_err(|_| "the probe state is poisoned");
        if let Ok(ref mut holder) = holder && holder.is_none() {
            **holder = Some(Probe { client: Arc::clone(&transport), used: now_ms() });
            let shared = Arc::clone(&self.probe);
            let watched = Arc::clone(&transport);
            let idle = self.probe_idle;
            tokio::spawn(async move {
                tokio::time::sleep(idle).await;
                let expired = shared.lock().ok().and_then(|mut probe| {
                    if probe.as_ref().is_some_and(|probe| now_ms() - probe.used >= idle.as_millis() as i64) { probe.take() } else { None }
                });
                if expired.is_some() { watched.kill(); }
            });
        }
        drop(holder);
        transport
    }
    /// The home's managed daemon connection. None when the home has no control socket; a
    /// failed handshake is returned as a detached transport, so no second writer child is
    /// started and the status can say what did not answer.
    fn managed_probe(&self) -> Option<Arc<Transport>> {
        match crate::codex_socket::attach(&self.agent_home()) {
            Ok(Some((client, incoming))) => {
                let transport = Arc::new(Transport::Managed(client));
                spawn_probe_responder(Arc::clone(&transport), incoming);
                initialize_transport(&transport);
                if let Ok(mut held) = self.probe_error.lock() { *held = None; }
                Some(transport)
            }
            Ok(None) => None,
            Err(error) => {
                if let Ok(mut held) = self.probe_error.lock() { *held = Some(error); }
                Some(Arc::new(Transport::Stdio(RpcClient::detached())))
            }
        }
    }
    fn probe_call(&self, method: &str, params: Value) -> Result<Value, String> {
        let client = self.probe_connection();
        // Synchronous listings and chat opens also come in on ordinary Tokio workers. The scoped
        // wait keeps that worker available to the child reader and holds no adapter lock during I/O.
        let result = crate::jsonrpc::block_on(client.call_with_timeout(method, params, Duration::from_secs(20)))
            .map_err(|error| error.to_string());
        if let Ok(mut probe) = self.probe.lock() { if let Some(probe) = probe.as_mut() { probe.used = now_ms(); } }
        result
    }
}

/// Every row Codex lists, unfiltered by workspace so one ask serves any root.
fn fetch_rows(probe: &ProbeContext) -> Option<crate::listing_cache::Listed> {
    let listed = probe.probe_call("thread/list", json!({ "limit": crate::listing_cache::LISTING_ROWS, "sortKey": "updated_at" })).ok()?;
    Some(crate::listing_cache::Listed::whole(listed.get("data").and_then(Value::as_array).into_iter().flatten().filter_map(|thread| {
        let native_id = string_field(thread.get("id")); if native_id.is_empty() { return None; }
        let cwd = thread.get("cwd").and_then(Value::as_str).map(str::to_string).or_else(|| thread.get("environments").and_then(Value::as_array).into_iter().flatten().find_map(|environment| environment.get("cwd").and_then(Value::as_str).map(str::to_string)))?;
        let title = one_line(thread.get("name").and_then(Value::as_str).filter(|name| !name.is_empty()).or_else(|| thread.get("preview").and_then(Value::as_str)).unwrap_or("Untitled"));
        Some(SessionRow { native_id, title, cwd: Some(cwd), updated_at: thread_date(thread) })
    }).collect()))
}
fn codex_window_label(minutes: i64) -> String {
    if minutes <= 0 { return "limit".to_string() }
    if minutes < 60 { return format!("{minutes} minutes") }
    let (number, singular, plural) = if minutes < 1440 { ((minutes + 30) / 60, "hour", "hours") } else { ((minutes + 720) / 1440, "day", "days") };
    format!("{number} {}", if number == 1 { singular } else { plural })
}

fn rate_limits_account(snapshot: &Value) -> Value {
    let timestamp = |value: Option<&Value>| value.and_then(Value::as_i64).filter(|at| *at > 0).map(|at| if at < 1_000_000_000_000 { at * 1000 } else { at });
    let mut windows = Vec::new();
    for key in ["primary", "secondary"] {
        let Some(window) = snapshot.get(key).filter(|value| value.is_object()) else { continue };
        if window.get("usedPercent").and_then(Value::as_f64).is_none() && window.get("windowDurationMins").and_then(Value::as_f64).is_none() { continue }
        let minutes = window.get("windowDurationMins").and_then(Value::as_i64).unwrap_or(0);
        windows.push(json!({
            "label": codex_window_label(minutes),
            "used": (window.get("usedPercent").and_then(Value::as_f64).unwrap_or(0.0) / 100.0).clamp(0.0, 1.0),
            "resetsAt": timestamp(window.get("resetsAt")),
        }));
    }
    json!({
        "id": "codex", "source": "Codex", "provider": "OpenAI", "plan": snapshot.get("planType").filter(|plan| !plan.as_str().unwrap_or_default().is_empty()),
        "windows": windows, "limited": !string_field(snapshot.get("rateLimitReachedType")).is_empty() || snapshot.get("spendControlReached").and_then(Value::as_bool) == Some(true), "at": now_ms(),
    })
}

/// When a thread was last talked in. Codex moves `updatedAt` whenever a thread is resumed (it records the
/// settings it applied), so a chat only opened would jump to Today; `recencyAt` moves with its turns.
fn thread_date(thread: &Value) -> Option<i64> {
    ["recencyAt", "updatedAt", "createdAt"].iter().find_map(|key| thread.get(*key).and_then(Value::as_i64).filter(|at| *at > 0)).map(|at| at * 1000)
}

pub struct CodexAdapter {
    pub id: String,
    pub display_name: String,
    pub program: String,
    pub args: Vec<String>,
    env: awui_core::user_config::EnvMap,
    home: PathBuf,
    probe: Arc<Mutex<Option<Probe>>>,
    catalog: Arc<Mutex<Option<Catalog>>>,
    files: Mutex<HashMap<String, PathBuf>>,
    probe_idle: Duration,
    limits_cache: Mutex<Option<(i64, Value)>>,
    /// When the last catalog probe failed, so a failed listing is remembered without repeating it.
    catalog_miss: Mutex<Option<i64>>,
    /// Why the managed daemon's last handshake failed, so a status says what did not answer.
    probe_error: Arc<Mutex<Option<String>>>,
    listing: crate::listing_cache::Listing,
}
impl Default for CodexAdapter { fn default() -> Self { Self::new() } }
impl CodexAdapter {
    pub fn new() -> Self {
        let home = std::env::var("HOME").map(PathBuf::from).unwrap_or_else(|_| PathBuf::from("."));
        let program = std::env::var("CODEX_BIN").ok().filter(|bin| !bin.is_empty()).unwrap_or_else(|| "codex".to_string());
        Self { id: "codex".to_string(), display_name: "Codex".to_string(), program, args: vec!["app-server".to_string()], env: Default::default(), home, probe: Default::default(), catalog: Default::default(), files: Default::default(), probe_idle: Duration::from_secs(120), limits_cache: Default::default(), catalog_miss: Default::default(), probe_error: Default::default(), listing: Default::default() }
    }
    pub fn with_launch(launch: Option<&awui_core::user_config::LaunchSetting>) -> Self {
        let mut adapter = Self::new();
        if let Some(launch) = launch {
            if let Some(command) = &launch.command { adapter.program = command.clone(); }
            adapter.args.extend(launch.args.clone()); adapter.env = launch.env.clone();
        }
        adapter
    }
    fn own(&self, key: &str) -> Option<String> { self.env.0.iter().find(|(name, _)| name == key).map(|(_, value)| value.clone()).filter(|value| !value.is_empty()) }
    fn agent_home(&self) -> PathBuf { self.own("CODEX_HOME").or_else(|| std::env::var("CODEX_HOME").ok()).map(PathBuf::from).unwrap_or_else(|| self.home.join(".codex")) }
    fn probe_context(&self) -> ProbeContext {
        ProbeContext { program: self.program.clone(), args: self.args.clone(), env: self.env.clone(), home: self.home.clone(), probe: Arc::clone(&self.probe), probe_idle: self.probe_idle, probe_error: Arc::clone(&self.probe_error) }
    }
    fn probe_call(&self, method: &str, params: Value) -> Result<Value, String> { self.probe_context().probe_call(method, params) }
    fn recent_rows(rows: Vec<SessionRow>, roots: &[PathBuf], limit: usize) -> Vec<SessionRow> {
        rows.into_iter().filter(|row| roots.is_empty() || row.cwd.as_deref().is_some_and(|cwd| roots.iter().any(|root| Path::new(cwd).starts_with(root)))).take(limit).collect()
    }
    fn catalog(&self) -> Option<Catalog> {
        if let Some(catalog) = self.catalog.lock().ok()?.clone().filter(|catalog| now_ms() - catalog.at < MODEL_CACHE.as_millis() as i64) { return Some(catalog); }
        // A failed probe is cached briefly too: a status call per sidebar refresh would otherwise
        // spawn one child per render, and a chat opened while the CLI answers would still seed
        // an empty list. The negative cache keeps the honest warning without the repeated child.
        if let Some(at) = self.catalog_miss.lock().ok()?.as_ref().copied().filter(|at| now_ms() - at < MODEL_CACHE.as_millis() as i64) { let _ = at; return None; }
        let raw = match self.probe_call("model/list", json!({ "includeHidden": false })) {
            Ok(raw) => raw,
            Err(_) => { if let Ok(mut held) = self.catalog_miss.lock() { *held = Some(now_ms()); } return None; }
        };
        let models = raw.get("data").and_then(Value::as_array).into_iter().flatten().filter_map(model_info).collect::<Vec<_>>();
        let config = self.probe_call("config/read", json!({ "includeLayers": true })).ok();
        let effective = config.as_ref().and_then(|config| config.get("config")).unwrap_or(&Value::Null);
        let deprecated_multi_agent = config.as_ref().and_then(|config| config["layers"].as_array())
            .is_some_and(|layers| layers.iter().any(|layer| {
                matches!(layer["name"]["type"].as_str(), Some("user" | "project"))
                    && layer["disabledReason"].is_null()
                    && layer["config"]["features"]["multi_agent"].is_boolean()
            }));
        let configured = string_field(effective.get("model"));
        let default_model = raw.get("data").and_then(Value::as_array).into_iter().flatten().find(|model| model.get("isDefault").and_then(Value::as_bool) == Some(true)).and_then(|model| model.get("model").or_else(|| model.get("id")).and_then(Value::as_str)).map(str::to_string).or_else(|| models.first().and_then(|model| model.get("key").and_then(Value::as_str).map(str::to_string))).unwrap_or_default();
        let chosen = if !configured.is_empty() && models.iter().any(|model| model.get("key").and_then(Value::as_str) == Some(&configured)) { configured.clone() } else { default_model };
        let catalog = Catalog { models, configured, default_model: chosen, default_effort: effective.get("model_reasoning_effort").and_then(Value::as_str).map(str::to_string), deprecated_multi_agent, at: now_ms() };
        if let Ok(mut held) = self.catalog.lock() { *held = Some(catalog.clone()); }
        if let Ok(mut miss) = self.catalog_miss.lock() { *miss = None; }
        Some(catalog)
    }
    fn session_file(&self, native_id: &str) -> Option<PathBuf> {
        if let Some(file) = self.files.lock().ok()?.get(native_id).cloned() { return Some(file); }
        let file = crate::codex_transcript::find_rollout_file(&self.agent_home().join("sessions"), native_id)?;
        let mut files = self.files.lock().ok()?;
        if files.len() >= 500 { files.clear(); }
        files.insert(native_id.to_string(), file.clone()); Some(file)
    }
    fn launch_args(&self, options: &OpenChat) -> Vec<String> {
        let mut args = self.args.clone();
        let value = |key: &str| options.tool_env.as_ref().into_iter().flatten().find(|(name, _)| name == key).map(|(_, value)| value.clone()).filter(|value| !value.is_empty());
        // The render extension reaches the chat through this chat's own `-c mcp_servers…` args
        // when the native thread config is not used, and through `thread/start`'s `config`
        // otherwise: one per-chat token pair, never the parent process's variables.
        if let (Some(url), Some(token)) = (value("AWUI_RENDER_URL"), value("AWUI_RENDER_TOKEN")) {
            for (key, value) in [("command".to_string(), json!(crate::tool_launch::awui_program())), ("args".to_string(), json!(["render"])), ("env.AWUI_RENDER_URL".to_string(), json!(url)), ("env.AWUI_RENDER_TOKEN".to_string(), json!(token))] {
                args.extend(["-c".to_string(), format!("mcp_servers.awui.{key}={value}")]);
            }
        }
        // The orchestration tools reach the chat through the `awui mcp` stdio bridge, the one transport every harness shares.
        if let Some(tools) = crate::tool_launch::Tools::from_env(options.tool_env.as_deref().unwrap_or_default()) {
            args.extend(crate::tool_launch::codex_args(Some(&tools), &crate::tool_launch::awui_program()));
        }
        args
    }
    /// The per-thread `config` a start/resume call carries: this chat's own MCP servers as
    /// overrides, merged over the stored config by Codex. An absent pair stays inert, and the
    /// unspecified servers the user's own config holds are never cleared — a resume without
    /// tools passes no `config` at all, so the daemon keeps every stored server.
    fn thread_config(&self, options: &OpenChat) -> Option<Value> {
        let mut servers = serde_json::Map::new();
        let value = |key: &str| options.tool_env.as_ref().into_iter().flatten().find(|(name, _)| name == key).map(|(_, value)| value.clone()).filter(|value| !value.is_empty());
        if let (Some(url), Some(token)) = (value("AWUI_RENDER_URL"), value("AWUI_RENDER_TOKEN")) {
            servers.insert("awui".to_string(), json!({ "command": crate::tool_launch::awui_program(), "args": ["render"], "env": { "AWUI_RENDER_URL": url, "AWUI_RENDER_TOKEN": token } }));
        }
        if let Some(tools) = crate::tool_launch::Tools::from_env(options.tool_env.as_deref().unwrap_or_default()) {
            servers.insert("awui-orchestrate".to_string(), json!({
                "command": crate::tool_launch::awui_program(),
                "args": ["mcp"],
                "env": { "AWUI_ORCH_TOKEN": tools.token, "AWUI_ORCH_URL": tools.url },
            }));
        }
        if servers.is_empty() { return None; }
        Some(json!({ "mcp_servers": servers }))
    }
    fn open_spawn(&self, resume: Option<&str>, cwd: &Path, options: &OpenChat, client: Arc<Transport>, events: UnboundedSender<HarnessEvent>, mut incoming: tokio::sync::mpsc::UnboundedReceiver<In>, catalog: Option<Catalog>, managed: bool) -> CodexChat {
        // The mode the person last picked in this session, when Codex still has it.
        let kept_mode = options.permission_mode.clone().filter(|mode| !options.read_only && policy(mode).is_some());
        let state = Arc::new(Mutex::new(State { thread: resume.unwrap_or("").to_string(), models: catalog.as_ref().map(|catalog| catalog.models.clone()).unwrap_or_default(), configured_default: catalog.as_ref().map(|catalog| catalog.default_model.clone()), model: catalog.as_ref().map(|catalog| catalog.default_model.clone()).filter(|model| !model.is_empty()), effort: catalog.as_ref().and_then(|catalog| catalog.default_effort.clone()), mode: if options.read_only { "read-only".to_string() } else { kept_mode.clone().unwrap_or_else(|| "auto".to_string()) }, picked_mode: kept_mode.clone(), usage: Some(State::usage()), ..State::default() }));
        let requests: Arc<Mutex<HashMap<String, (Value, RequestKind)>>> = Default::default();
        let event_state = Arc::clone(&state); let event_requests = Arc::clone(&requests); let event_client = Arc::clone(&client); let event_sink = events.clone();
        // Both transports have a frame stream: the stdio child's reader and the managed
        // socket's actor both forward daemon requests and notifications here.
        tokio::spawn(async move {
            while let Some(frame) = incoming.recv().await {
                match frame {
                    // Codex answered a request itself (an approved plan, a stopped turn). A question set's open card is
                    // keyed by its question, so what is held for that request says which card is stale.
                    In::Notify { method, params } if method == "serverRequest/resolved" => {
                        let wire = params.get("requestId").unwrap_or(&Value::Null);
                        let stale: Vec<String> = event_requests.lock().map(|mut held| held.extract_if(|_, (id, _)| js_id(id) == js_id(wire)).map(|(card, _)| card).collect()).unwrap_or_default();
                        for request_id in stale { let _ = event_sink.send(HarnessEvent::RequestCancelled { request_id, outcome: "Cancelled".into() }); }
                    }
                    In::Notify { method, params } => {
                        let id_query = if method == "thread/queue/changed" { params.get("threadId").and_then(Value::as_str).map(str::to_string) } else { None };
                        if fold_notification(&method, &params, &event_state, &event_sink) {
                            let id = id_query.unwrap_or_else(|| event_state.lock().map(|state| state.thread.clone()).unwrap_or_default());
                            let queue_client = Arc::clone(&event_client); let queue_state = Arc::clone(&event_state); let queue_events = event_sink.clone();
                            tokio::spawn(async move { refresh_queue(&queue_client, &queue_state, &queue_events, &id).await; });
                        }
                    }
                    In::Request { id, method, params } => {
                        if method == "currentTime/read" { event_client.respond(&id, json!({ "currentTimeAt": now_seconds() })); continue; }
                        let Some((request, kind)) = open_server_request(&id, &method, &params) else { event_client.refuse(&id, &method); continue; };
                        // A numeric server id is kept numeric: its pending answer is keyed that way.
                        // The UI key remains a string and never becomes the wire id.
                        if let Ok(mut held) = event_requests.lock() { held.insert(request.id.clone(), (id, kind)); }
                        let _ = event_sink.send(HarnessEvent::Request(request));
                    }
                }
            }
        });
        let cached_file = resume.and_then(|id| crate::codex_transcript::find_rollout_file(&self.agent_home().join("sessions"), id));
        let file = Arc::new(Mutex::new(cached_file));
        let file_task = Arc::clone(&file);
        let disposed = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let ready = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (started, start) = tokio::sync::watch::channel(None);
        let on_close = events.clone();
        let intentional_close = Arc::clone(&disposed);
        // Weak: the callback lives until the child is gone, and must not be what keeps its client.
        let ended = Arc::downgrade(&client);
        client.on_exit(Arc::new(move || {
            if !intentional_close.load(std::sync::atomic::Ordering::SeqCst) { let _ = on_close.send(HarnessEvent::Fatal { message: ended.upgrade().map(|client| client.explained("codex stopped unexpectedly")).unwrap_or_else(|| "codex stopped unexpectedly".to_string()) }); }
        }));
        let chatter = CodexChat { client: Arc::clone(&client), state: Arc::clone(&state), requests, events: events.clone(), cwd: cwd.to_path_buf(), home: self.agent_home(), file, detached: false, disposed, ready: Arc::clone(&ready), start };
        let resume_owned = resume.map(str::to_string);
        let cwd_owned = cwd.to_path_buf();
        let options_owned = options.clone();
        let thread_config_owned = managed.then(|| self.thread_config(options)).flatten();
        let agent_home = self.agent_home();
        tokio::spawn(async move {
            let result = async {
                client.call("initialize", json!({ "clientInfo": { "name": "awui", "title": "awui", "version": env!("CARGO_PKG_VERSION") }, "capabilities": { "experimentalApi": true } })).await?;
                let developer = options_owned.tool_env.as_ref().is_some_and(|env| env.iter().any(|(name, _)| name == "AWUI_ORCH_TOKEN")).then(crate::pi::orchestration_instructions);
                // The per-thread `config` carries this chat's own MCP servers as overrides
                // merged over the stored config; a resume without tools passes none, so the
                // daemon keeps every server the user's own config holds.
                let (method, params) = if let Some(resume) = resume_owned.as_deref() {
                    let mut fields = json!({ "threadId": resume, "cwd": cwd_owned, "developerInstructions": developer });
                    if let Some(config) = thread_config_owned.as_ref() { fields["config"] = config.clone(); }
                    ("thread/resume", fields)
                }
                else {
                    let (approval, sandbox, _) = policy(if options_owned.read_only { "read-only" } else { "auto" }).expect("built-in policy");
                    let model = catalog.as_ref().filter(|catalog| !catalog.configured.is_empty() && !catalog.models.iter().any(|model| model.get("key").and_then(Value::as_str) == Some(&catalog.configured))).map(|catalog| catalog.default_model.clone());
                    let mut fields = json!({ "cwd": cwd_owned, "approvalPolicy": approval, "sandbox": sandbox, "model": model, "developerInstructions": developer });
                    if let Some(config) = thread_config_owned.as_ref() { fields["config"] = config.clone(); }
                    ("thread/start", fields)
                };
                let result = tokio::time::timeout(READY_TIMEOUT, client.call(method, params)).await.map_err(|_| format!("codex did not answer {method}"))??;
                let thread = result.get("thread").unwrap_or(&Value::Null);
                if let Ok(mut state) = state.lock() {
                    for turn in thread.get("turns").and_then(Value::as_array).into_iter().flatten().filter(|turn| turn.get("status").and_then(Value::as_str) != Some("inProgress")) {
                        let id = string_field(turn.get("id"));
                        if !id.is_empty() { state.settled_turns.insert(id); }
                    }
                }
                if let Some(path) = thread.get("path").and_then(Value::as_str).filter(|path| path.ends_with(".jsonl")) {
                    if let Ok(mut cached) = file_task.lock() { *cached = Some(PathBuf::from(path)); }
                }
                let id = thread.get("id").and_then(Value::as_str).map(str::to_string).or_else(|| resume_owned.clone()).filter(|id| !id.is_empty()).ok_or_else(|| "codex did not name the thread it started".to_string())?;
                let (model, title, config) = {
                    let mut state = state.lock().map_err(|_| "the chat state is poisoned".to_string())?;
                    state.thread = id.clone(); state.title = thread.get("name").and_then(Value::as_str).map(str::to_string);
                    state.model = result.get("model").and_then(Value::as_str).map(str::to_string);
                    if state.model.as_ref().is_some_and(|current| !state.models.is_empty() && !state.models.iter().any(|model| model.get("key").and_then(Value::as_str) == Some(current))) { state.model = state.configured_default.clone(); }
                    state.effort = result.get("reasoningEffort").and_then(Value::as_str).map(str::to_string);
                    state.mode = mode_of(result.get("approvalPolicy").unwrap_or(&Value::Null), result.get("sandbox").unwrap_or(&Value::Null));
                    if let Some(model) = state.picked_model.take() { state.model = Some(model); }
                    if let Some(effort) = state.picked_effort.take() { state.effort = Some(effort); }
                    if let Some(mode) = state.picked_mode.take() { state.mode = mode; }
                    (state.model.clone(), state.title.clone(), state.config())
                };
                if let (Some(current), Some(original)) = (&model, result.get("model").and_then(Value::as_str)) {
                    if current != original { let _ = client.call("thread/settings/update", json!({ "threadId": id, "model": current })).await; }
                }
                // Before a prompt can start a turn under the mode the thread came back with.
                if let Some((approval, _, sandbox)) = kept_mode.as_deref().and_then(policy) {
                    client.call("thread/settings/update", json!({ "threadId": id, "approvalPolicy": approval, "sandboxPolicy": sandbox })).await?;
                }
                // The start/resume has answered: from here this chat owns the thread, and its
                // native id is real. Before this, the resume preset names a thread this chat
                // may never have become the writer of.
                ready.store(true, std::sync::atomic::Ordering::SeqCst);
                let _ = started.send(Some(true));
                if resume_owned.is_some() {
                    let native_file = crate::codex_transcript::find_rollout_file(&agent_home.join("sessions"), &id);
                    if let Some((_, _, usage)) = native_file.and_then(|file| crate::codex_transcript::read_rollout(&file, &cwd_owned)) {
                        if let Ok(mut state) = state.lock() {
                            let total = state.usage.get_or_insert_with(State::usage);
                            let steps = usage.len() as u64;
                            for (key, field) in [("input", "input"), ("cachedInput", "cached_input"), ("cacheWrite", "cache_write"), ("output", "output")] {
                                total[key] = json!(total.get(key).and_then(Value::as_i64).unwrap_or(0) + usage.iter().map(|entry| match field { "input" => entry.input, "cached_input" => entry.cached_input, "cache_write" => entry.cache_write, _ => entry.output }).sum::<i64>());
                            }
                            total["steps"] = json!(total.get("steps").and_then(Value::as_u64).unwrap_or(0) + steps);
                        }
                    }
                }
                let _ = events.send(HarnessEvent::Session { native_id: id });
                if let Some(title) = title { let _ = events.send(HarnessEvent::Title { title }); }
                let _ = events.send(HarnessEvent::Config { config });
                // A deferred resume seeds the file's transcript and starts in `starting`; the
                // thread/resume answered, so this chat is ready. An in-progress turn the resume
                // replayed already sent its own Busy and settles on its own.
                if options_owned.deferred { let _ = events.send(HarnessEvent::Ready); }
                Ok::<(), String>(())
            }.await;
            if let Err(error) = result {
                let _ = started.send(Some(false));
                // 0.177 refuses `thread/resume` while another process still holds the thread's
                // writer. A second writer must never be started instead, so the message says
                // what to close rather than offering a new thread over the same session.
                let text = if error.contains("already has an active writer") {
                    "This session is open in another Codex window: close that one first, or wait a moment and reopen it here".to_string()
                } else {
                    format!("Codex did not start: {error}")
                };
                let _ = events.send(HarnessEvent::Notice { level: NoticeLevel::Error, text });
                // Nothing is starting any more, and the session is free to be opened again.
                if options_owned.deferred { let _ = events.send(HarnessEvent::Settled); }
            }
        });
        chatter
    }
}
impl Drop for CodexAdapter { fn drop(&mut self) { if let Ok(probe) = self.probe.lock() { probe.as_ref().inspect(|probe| probe.client.kill()); } } }

impl Adapter for CodexAdapter {
    fn supports_idle_resume(&self) -> bool { true }
    fn bind_state_dir(&self, dir: &Path) {
        self.listing.bind_file(dir.join("codex").join(crate::listing_cache::listing_name(&self.program, &self.args, &self.env)));
    }
    fn bind_listing_changed(&self, hook: crate::listing_cache::ListingChanged) { self.listing.bind_changed(hook); }
    fn id(&self) -> &str { &self.id }
    fn display_name(&self) -> &str { &self.display_name }
    fn status(&self) -> crate::types::HarnessStatus {
        let mut status = crate::types::HarnessStatus {
            id: self.id.clone(), display_name: self.display_name.clone(),
            base_id: awui_core::user_config::instance_base_of(&self.id).map(str::to_string),
            available: true, version: None, version_detail: None, reason: None, warnings: Vec::new(),
            capabilities: self.capabilities(), overrides: serde_json::Map::new(), accent: "link".to_string(),
        };
        let child = child_env(&self.env, &OpenChat::default());
        let home_is_set = child.iter().any(|(name, value)| name == "CODEX_HOME" && !value.is_empty());
        status.overrides.insert("CODEX_HOME".to_string(), json!(if home_is_set { "set" } else { "unset" }));
        let probe = (|| -> std::io::Result<(bool, String)> {
            let mut child = awui_core::process::command(&self.program, &child).arg("--version").current_dir(&self.home)
                .envs(child).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).stdin(std::process::Stdio::null()).spawn()?;
            let start = std::time::Instant::now();
            loop {
                match child.try_wait()? {
                    Some(status) => {
                        let mut stdout = String::new(); let mut stderr = String::new();
                        if let Some(mut pipe) = child.stdout.take() { let _ = pipe.read_to_string(&mut stdout); }
                        if let Some(mut pipe) = child.stderr.take() { let _ = pipe.read_to_string(&mut stderr); }
                        return Ok((status.success(), if stdout.trim().is_empty() { stderr } else { stdout }));
                    }
                    None if start.elapsed() >= Duration::from_secs(15) => { let _ = child.kill(); let _ = child.wait(); return Ok((false, "codex did not answer --version in time".to_string())) }
                    None => std::thread::sleep(Duration::from_millis(10)),
                }
            }
        })();
        let Ok((success, text)) = probe else {
            status.available = false;
            status.reason = Some("The codex CLI is not installed. Install Codex, run `codex login`, and try again.".to_string());
            return status;
        };
        if !success {
            status.available = false;
            status.reason = Some("The codex CLI is not installed. Install Codex, run `codex login`, and try again.".to_string());
            return status;
        }
        let line = text.trim().lines().next().unwrap_or("");
        let version = line.strip_prefix("codex-cli ").unwrap_or(line).trim().to_string();
        let mut components = version.split(['.', '-']).filter_map(|part| part.parse::<u32>().ok());
        let (major, minor) = (components.next().unwrap_or(0), components.next().unwrap_or(0));
        if major == 0 && minor < 40 {
            status.available = false;
            status.reason = Some("Codex 0.40 or newer is needed (its app-server mode); run `codex update`".to_string());
        }
        status.version_detail = Some(line.to_string());
        status.version = Some(version);
        // A model catalog this CLI answers but the adapter could not read is not "no models":
        // a silent empty list makes the start screen tell the person to log in while they are
        // already logged in. The probe's own error is the message the menu can name. The probe
        // spawns on the ambient runtime, so a caller with none (the doctor line) skips it.
        if let Some(error) = self.probe_error.lock().ok().and_then(|error| error.clone()) {
            status.warnings.push(format!("The managed Codex daemon did not answer: {error}"));
        }
        if tokio::runtime::Handle::try_current().is_ok() {
            if let Some(catalog) = self.catalog() {
                if catalog.models.is_empty() { status.warnings.push("Codex listed no models; reopen the chat to read its catalog again".to_string()); }
                if (major > 0 || minor >= 174) && catalog.deprecated_multi_agent {
                    status.warnings.push("Codex config uses deprecated [features].multi_agent. Remove the key to use Codex defaults, or replace it with [features].multi_agent_v2 = true to explicitly enable the V2 runtime.".to_string());
                }
            } else {
                status.warnings.push("The model catalog is unavailable right now; the chat's models load when it answers".to_string());
            }
        }
        status
    }
    fn capabilities(&self) -> Capabilities {
        Capabilities { supports_steer: true, supports_follow_up: true, supports_thinking_level: true, supports_compact: true, supports_extensions: false, supports_interactive_requests: true, supports_rename: true, supports_model_selection: true, supports_fork: true, supports_branches: false, supports_read_only_open: true, read_only_harness: false, supports_account_selection: false, supports_handoff: false, supports_rewind: false, supports_html_render: true, supports_queue_edit: true, read_only_steering: true, supports_permission_mode: true, supports_thinking_default: false, supports_agent_selection: false, supports_resume_command: true, supports_project_folders: true, web_only: false, jobs_survive_restart: false }
    }
    fn recent_sessions(&self, roots: &[PathBuf], limit: usize) -> Vec<SessionRow> {
        let at = std::time::Instant::now();
        let probe = self.probe_context();
        let listed = match tokio::runtime::Handle::try_current() {
            Ok(_) => fetch_rows(&probe),
            // The app-server's connection needs a runtime even for a caller that has none.
            Err(_) => tokio::runtime::Builder::new_current_thread().enable_all().build().ok()
                .and_then(|runtime| runtime.block_on(async { tokio::task::spawn_blocking(move || fetch_rows(&probe)).await.ok().flatten() })),
        };
        Self::recent_rows(self.listing.settle(at, listed), roots, limit)
    }
    fn sidebar_sessions(&self, roots: &[PathBuf], limit: usize) -> Vec<SessionRow> {
        // No runtime to put an ask behind the answer: the plain one.
        let Ok(handle) = tokio::runtime::Handle::try_current() else { return self.recent_sessions(roots, limit) };
        let (rows, due) = self.listing.provisional();
        if due {
            let probe = self.probe_context();
            self.listing.refresh_behind(&handle, async move { tokio::task::spawn_blocking(move || fetch_rows(&probe)).await.ok().flatten() });
        }
        Self::recent_rows(rows, roots, limit)
    }
    fn history(&self, cwd: &Path, native_id: &str) -> Vec<Value> {
        self.transcript_shared(cwd, native_id).map(|items| (*items).clone()).unwrap_or_default()
    }
    fn transcript_shared(&self, cwd: &Path, native_id: &str) -> Option<std::sync::Arc<Vec<Value>>> {
        let file = self.session_file(native_id)?;
        crate::codex_transcript::cached_rollout_items(&file, cwd)
    }
    fn search_stamp(&self, _cwd: &Path, native_id: &str) -> Option<String> {
        let file = self.session_file(native_id)?;
        crate::transcript_cache::stamp(&file).map(|(size, mtime)| format!("{size}:{mtime}"))
    }
    fn native_usage(&self, cwd: &Path, native_id: &str) -> Vec<crate::types::UsageEntry> {
        self.session_file(native_id).and_then(|file| crate::codex_transcript::cached_rollout_usage(&file, cwd)).map(|usage| (*usage).clone()).unwrap_or_default()
    }
    fn resume_command(&self, cwd: &Path, native_id: &str) -> Option<Vec<String>> {
        let file = self.session_file(native_id)?;
        crate::codex_transcript::cached_rollout_meta(&file, cwd)?;
        Some(vec!["codex".to_string(), "resume".to_string(), native_id.to_string()])
    }
    fn held_elsewhere(&self, native_id: &str) -> Result<bool, String> {
        if native_id.is_empty() || native_id.chars().count() > 128 || !native_id.chars().all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-' | '.')) { return Ok(false); }
        // 0.177's writer lock is an flock held on `<home>/thread-writer-locks/<thread>.lock`
        // for the whole conversation (rollout/src/writer_lock.rs), not a pid record: the only
        // regular file there is `.coordination.lock`, and a stale holder's lock file is reaped
        // by the next writer's coordination sweep, so its absence proves nothing. Reading the
        // lock answers the question through Codex's own primitive. A held lock reads
        // WouldBlock; anything else (NotFound, an unreadable path, a lock a foreign filesystem
        // answers oddly) is no ownership proof. Read-only: never a takeover, never a removal.
        let path = self.agent_home().join("thread-writer-locks").join(format!("{native_id}.lock"));
        let Ok(file) = std::fs::OpenOptions::new().read(true).write(true).create(true).truncate(false).open(&path) else { return Ok(false); };
        if !matches!(file.try_lock_shared(), Err(std::fs::TryLockError::WouldBlock)) { return Ok(false); }
        // The managed daemon keeps a thread loaded, and its writer locked, long after its last client left: awui's own
        // chats after a restart. A chat resumed there attaches to that same writer, so only a lock another process holds counts.
        if crate::codex_socket::control_socket(&self.agent_home()).is_none() { return Ok(true); }
        let loaded = self.probe_call("thread/loaded/list", json!({})).unwrap_or(Value::Null);
        Ok(!loaded.get("data").and_then(Value::as_array).into_iter().flatten().any(|id| id.as_str() == Some(native_id)))
    }
    fn usage_limits(&self) -> Option<Value> {
        if let Some((_, account)) = self.limits_cache.lock().ok()?.clone().filter(|(at, _)| now_ms() - *at < USAGE_CACHE_MS) { return Some(account) }
        let snapshot = self.probe_call("account/rateLimits/read", json!({})).ok().and_then(|answer| answer.get("rateLimits").cloned())?;
        let account = rate_limits_account(&snapshot);
        if let Ok(mut held) = self.limits_cache.lock() { *held = Some((now_ms(), account.clone())); }
        Some(account)
    }
    fn forget_models(&self) {
        if let Ok(mut held) = self.catalog.lock() { *held = None; }
        if let Ok(mut missed) = self.catalog_miss.lock() { *missed = None; }
    }
    fn default_model(&self, _cwd: &Path) -> Option<Value> { let catalog = self.catalog()?; Some(json!({ "model": catalog.default_model, "thinkingLevel": catalog.default_effort })) }
    fn project_catalog(&self, cwd: &Path) -> Option<Value> { let catalog = self.catalog()?; Some(json!({ "models": catalog.models, "permissionModes": permission_modes(), "default": self.default_model(cwd) })) }
    fn fork_session(&self, _cwd: &Path, native_id: &str, through_turns: u32) -> Result<String, String> {
        let read = self.probe_call("thread/read", json!({ "threadId": native_id, "includeTurns": true }))?;
        let turns = read.get("thread").and_then(|thread| thread.get("turns")).and_then(Value::as_array).cloned().unwrap_or_default();
        let last = if (through_turns as usize) < turns.len() { turns.get(through_turns.min(turns.len() as u32).saturating_sub(1) as usize).and_then(|turn| turn.get("id")).cloned() } else { None };
        let forked = self.probe_call("thread/fork", json!({ "threadId": native_id, "lastTurnId": last }))?;
        let id = string_field(forked.get("thread").and_then(|thread| thread.get("id")));
        if id.is_empty() { Err("codex did not name the forked thread".to_string()) } else { Ok(id) }
    }
    fn open(&self, resume: Option<&str>, cwd: &Path, options: OpenChat) -> (Box<dyn LiveChat>, tokio::sync::mpsc::UnboundedReceiver<HarnessEvent>) {
        let (events, rx) = tokio::sync::mpsc::unbounded_channel();
        // The reference reads the catalog before it starts the conversation's app-server child.
        // The catalog has a probe child of its own; two children writing the same metadata store
        // at once is a shape the real CLI never has, and a fixture's recorder must not either.
        let catalog = self.catalog();
        // The home's managed daemon is the first choice for the conversation too: one client of
        // its own writer locks, its own per-thread config, no second `codex app-server` process
        // for a home that already runs one. A failed handshake is an error, never a fallback
        // child racing the daemon's metadata store; a home with no control socket spawns the
        // ordinary stdio child this process owns. Each chat attaches its own daemon connection,
        // never the probe's cached one: the daemon gives a client its own thread streams.
        match crate::codex_socket::attach(&self.agent_home()) {
            Ok(Some((client, incoming))) => {
                let transport = Arc::new(Transport::Managed(client));
                let chat = self.open_spawn(resume, cwd, &options, transport, events, incoming, catalog, true);
                return (Box::new(chat), rx);
            }
            Ok(None) => {}
            Err(error) => {
                let _ = events.send(HarnessEvent::Notice { level: NoticeLevel::Error, text: format!("Codex's managed daemon did not answer: {error}") });
                return (Box::new(CodexChat::detached(events)), rx);
            }
        }
        let Ok((client, incoming)) = RpcClient::spawn_with_env(&self.program, &self.launch_args(&options), cwd, &child_env(&self.env, &options)) else {
            let _ = events.send(HarnessEvent::Notice { level: NoticeLevel::Error, text: "codex could not start the app-server child".to_string() });
            return (Box::new(CodexChat::detached(events)), rx);
        };
        let transport = Arc::new(Transport::Stdio(client));
        let chat = self.open_spawn(resume, cwd, &options, transport, events, incoming, catalog, false);
        (Box::new(chat), rx)
    }
}

#[cfg(test)]
impl CodexAdapter {
    pub(crate) fn fixture(home: &Path, state: &Path) -> Self {
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/fake-codex.mjs");
        let codex_home = home.join(".codex");
        Self { id: "codex".to_string(), display_name: "Codex".to_string(), program: "node".to_string(), args: vec![fixture.to_string_lossy().to_string(), "app-server".to_string()], env: awui_core::user_config::EnvMap(vec![("CODEX_HOME".to_string(), codex_home.to_string_lossy().to_string()), ("FAKE_CODEX_HOME".to_string(), codex_home.to_string_lossy().to_string()), ("FAKE_CODEX_STATE".to_string(), state.to_string_lossy().to_string())]), home: home.to_path_buf(), probe: Default::default(), catalog: Default::default(), files: Default::default(), probe_idle: Duration::from_secs(120), limits_cache: Default::default(), catalog_miss: Default::default(), probe_error: Default::default(), listing: Default::default() }
    }
}

fn spawn_probe_responder(transport: Arc<Transport>, mut incoming: tokio::sync::mpsc::UnboundedReceiver<In>) {
    tokio::spawn(async move {
        while let Some(frame) = incoming.recv().await {
            if let In::Request { id, method, .. } = frame {
                if method == "currentTime/read" {
                    transport.respond(&id, json!({ "currentTimeAt": now_seconds() }));
                } else {
                    transport.refuse(&id, &method);
                }
            }
        }
    });
}

fn initialize_transport(transport: &Arc<Transport>) {
    let initialized = transport.call("initialize", json!({ "clientInfo": { "name": "awui", "title": "awui", "version": env!("CARGO_PKG_VERSION") }, "capabilities": { "experimentalApi": true } }));
    // The protocol's handshake has two halves: the client says it took the answer.
    if crate::jsonrpc::block_on(initialized).is_ok() { transport.notify("initialized"); }
}

fn one_line(text: &str) -> String { text.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(100).collect() }
fn child_env(own: &awui_core::user_config::EnvMap, options: &OpenChat) -> Vec<(String, String)> {
    // This is a fresh client, not a continuation of the enclosing agent's thread or sandbox.
    let mut env = crate::launch::child_env(&own.0);
    env.retain(|(name, _)| !matches!(name.as_str(), "CODEX_THREAD_ID" | "CODEX_SANDBOX" | "CODEX_SANDBOX_NETWORK_DISABLED"));
    if let Some((_, originator)) = env.iter_mut().find(|(name, _)| name == "CODEX_INTERNAL_ORIGINATOR_OVERRIDE") { *originator = "awui".to_string() } else { env.push(("CODEX_INTERNAL_ORIGINATOR_OVERRIDE".to_string(), "awui".to_string())) }
    for (name, value) in options.tool_env.clone().unwrap_or_default() {
        if !matches!(name.as_str(), "AWUI_RENDER_URL" | "AWUI_RENDER_TOKEN" | "AWUI_RENDER_TOOLS_FILE" | "AWUI_ORCH_URL" | "AWUI_ORCH_TOKEN" | "AWUI_ORCH_TOOLS_FILE" | "PI_BOOK") { continue; }
        if let Some(existing) = env.iter_mut().find(|(key, _)| key == &name) { existing.1 = value; } else { env.push((name, value)); }
    }
    env
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_thread_is_dated_by_its_turns_not_by_being_opened() {
        assert_eq!(thread_date(&json!({"createdAt": 10, "updatedAt": 900, "recencyAt": 20})), Some(20_000));
        assert_eq!(thread_date(&json!({"createdAt": 10, "updatedAt": 900, "recencyAt": null})), Some(900_000));
        assert_eq!(thread_date(&json!({"createdAt": 10})), Some(10_000));
        assert_eq!(thread_date(&json!({})), None);
    }

    #[tokio::test]
    async fn a_detached_chat_settles_a_prompt_instead_of_running_for_good() {
        let (events, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let chat = CodexChat::detached(events);
        chat.prompt("hello".into(), None);
        assert!(matches!(rx.recv().await, Some(HarnessEvent::Notice { level: NoticeLevel::Error, .. })));
        assert_eq!(rx.recv().await, Some(HarnessEvent::Settled));
        chat.prompt_with_images("hello".into(), None, Vec::new());
        assert!(matches!(rx.recv().await, Some(HarnessEvent::Notice { .. })));
        assert_eq!(rx.recv().await, Some(HarnessEvent::Settled));
    }

    struct Fixture { scratch: crate::testing::Scratch, state: PathBuf }
    impl Fixture {
        fn new() -> Self {
            let scratch = crate::testing::Scratch::new("codex-adapter");
            let state = scratch.path.join("state.json");
            std::fs::create_dir_all(scratch.path.join("proj")).unwrap();
            Self { scratch, state }
        }
        fn adapter(&self) -> CodexAdapter { CodexAdapter::fixture(&self.scratch.path, &self.state) }
        fn project(&self) -> PathBuf { self.scratch.path.join("proj") }
        fn record(&self, key: &str) -> Vec<Value> {
            serde_json::from_str::<Value>(&std::fs::read_to_string(&self.state).unwrap_or_else(|_| "{}".to_string())).ok().and_then(|state| state.get(key).and_then(Value::as_array).cloned()).unwrap_or_default()
        }
        async fn until(&self, predicate: impl Fn() -> bool) {
            let deadline = std::time::Instant::now() + Duration::from_secs(12);
            while !predicate() { assert!(std::time::Instant::now() < deadline, "condition was not reached; state={}", std::fs::read_to_string(&self.state).unwrap_or_default()); tokio::time::sleep(Duration::from_millis(20)).await; }
        }
        async fn ready(&self, chat: &Box<dyn LiveChat>) { self.until(|| !chat.native_id().is_empty()).await; }
    }

    #[test]
    fn a_models_window_is_the_share_codexs_own_catalog_lets_it_use() {
        let home = crate::testing::Scratch::new("codex-catalog");
        assert_eq!(catalog_window(&home.path, "gpt"), None);
        std::fs::write(home.path.join("models_cache.json"), json!({ "models": [{ "slug": "gpt", "context_window": 272000, "effective_context_window_percent": 95 }, { "slug": "bare", "context_window": 1000 }, { "slug": "none" }] }).to_string()).unwrap();
        assert_eq!(catalog_window(&home.path, "gpt"), Some(258400.0));
        assert_eq!(catalog_window(&home.path, "bare"), Some(1000.0));
        assert_eq!(catalog_window(&home.path, "none"), None);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_background_command_is_a_job_and_its_end_one_line() {
        let fixture = Fixture::new(); let adapter = fixture.adapter();
        let workspace = awui_core::workspaces::WorkspaceInfo { id: "w".into(), path: fixture.project().to_string_lossy().into_owned(), name: "proj".into(), direnv: None };
        let chat = crate::chats::Chats::new().create(&adapter, workspace);
        // Codex tells its agent nothing: the command ends and no turn follows.
        crate::testing::run_background_job(&chat, false).await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_stop_ends_the_turns_own_commands_and_leaves_an_earlier_turns_job() {
        let fixture = Fixture::new(); let adapter = fixture.adapter();
        let workspace = awui_core::workspaces::WorkspaceInfo { id: "w".into(), path: fixture.project().to_string_lossy().into_owned(), name: "proj".into(), direnv: None };
        let chat = crate::chats::Chats::new().create(&adapter, workspace);
        let tools = || chat.items().into_iter().filter(|item| item["kind"] == "tool").collect::<Vec<_>>();
        chat.send("lingering server");
        crate::testing::until("the first turn", || chat.status() == crate::chats::Status::Idle && tools().first().is_some_and(|tool| tool["jobs"][0]["status"] == "running")).await;
        chat.send("lingering, hold");
        crate::testing::until("the second command", || tools().len() == 2).await;
        chat.abort_and_wait().await;
        crate::testing::until("the terminal's end", || fixture.record("terminated") == [json!("4201")]).await;
        let rows = tools();
        assert_eq!((&rows[0]["jobs"][0]["status"], &rows[1]["status"], &rows[1]["jobs"]), (&json!("running"), &json!("done"), &Value::Null), "{rows:#?}");
        chat.dispose("test");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn an_agent_it_spawned_keeps_to_its_own_row_and_a_stop_ends_it() {
        let fixture = Fixture::new(); let adapter = fixture.adapter();
        let workspace = awui_core::workspaces::WorkspaceInfo { id: "w".into(), path: fixture.project().to_string_lossy().into_owned(), name: "proj".into(), direnv: None };
        let chat = crate::chats::Chats::new().create(&adapter, workspace);
        let of = |kind: &str| chat.items().into_iter().filter(|item| item["kind"] == kind).collect::<Vec<_>>();
        let run = |n: usize| of("tool").get(n).map(|tool| tool["subagents"]["runs"][0].clone()).unwrap_or_default();
        chat.send("spawn an agent");
        crate::testing::until("the parent's answer", || chat.status() == crate::chats::Status::Idle && !of("assistant").is_empty()).await;
        assert_eq!((&run(0)["agent"], &run(0)["status"], &run(0)["output"]), (&json!("probe"), &json!("done"), &json!("AGENT ANSWER")));
        // The agent's own end did not end the chat's turn, nor its words become the chat's.
        assert_eq!(of("assistant").iter().map(|item| item["text"].clone()).collect::<Vec<_>>(), [json!("PARENT ANSWER")]);
        chat.send("spawn an agent, hold");
        crate::testing::until("the agent's command", || run(1)["activity"][0] == "npm run agent").await;
        chat.abort_and_wait().await;
        crate::testing::until("the agent's end", || run(1)["status"] == "stopped").await;
        assert_eq!(of("tool").len(), 2);
        chat.dispose("test");
    }

    #[test]
    fn child_env_keeps_the_chats_render_catalogue_and_drops_saved_tool_names() {
        let own = awui_core::user_config::EnvMap(vec![
            ("AWUI_RENDER_TOOLS_FILE".to_string(), "/tmp/ambient/render.json".to_string()),
            ("AWUI_ORCH_TOOLS_FILE".to_string(), "/tmp/ambient/orch.json".to_string()),
            ("AWUI_RENDER_TOKEN".to_string(), "ambient".to_string()),
        ]);
        let options = OpenChat {
            tool_env: Some(vec![
                ("AWUI_RENDER_URL".to_string(), "http://127.0.0.1:4783/api/render".to_string()),
                ("AWUI_RENDER_TOKEN".to_string(), "r0ken".to_string()),
                ("AWUI_RENDER_TOOLS_FILE".to_string(), "/tmp/chat/render/tools.json".to_string()),
                ("AWUI_ORCH_TOOLS_FILE".to_string(), "/tmp/chat/orch/tools.json".to_string()),
                ("NOT_A_TOOL".to_string(), "x".to_string()),
            ]),
            ..Default::default()
        };
        let env = child_env(&own, &options);
        let get = |name: &str| env.iter().find(|(key, _)| key == name).map(|(_, value)| value.clone());
        assert_eq!(get("AWUI_RENDER_TOOLS_FILE").as_deref(), Some("/tmp/chat/render/tools.json"));
        assert_eq!(get("AWUI_ORCH_TOOLS_FILE").as_deref(), Some("/tmp/chat/orch/tools.json"));
        assert_eq!(get("AWUI_RENDER_TOKEN").as_deref(), Some("r0ken"));
        assert_eq!(get("NOT_A_TOOL"), None);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_prompt_sent_before_the_thread_starts_still_runs() {
        let fixture = Fixture::new(); let adapter = fixture.adapter();
        let (chat, _events) = adapter.open(None, &fixture.project(), OpenChat::default());
        // No wait for the start: `awui run` creates a chat and sends at once.
        chat.prompt("hello there".to_string(), None);
        fixture.until(|| chat.usage().is_some_and(|usage| usage["turns"] == 1)).await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_new_chat_reports_the_configured_default_model_and_its_levels_in_order() {
        let fixture = Fixture::new(); let adapter = fixture.adapter();
        let (chat, _events) = adapter.open(None, &fixture.project(), OpenChat::default());
        // The first snapshot names the catalog's default model and effort, as the reference does:
        // waiting for `thread/start` left the composer with a null model and no stop.
        let config = chat.config().unwrap();
        assert_eq!(config["model"], "fake-1");
        assert_eq!(config["thinkingLevel"], "medium");
        assert_eq!(config["thinkingLevels"], json!(["low", "medium", "high"]));
        fixture.ready(&chat).await;
        chat.dispose();
    }
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn choices_made_before_the_thread_starts_outlive_its_answer() {
        let fixture = Fixture::new(); let adapter = fixture.adapter();
        let (chat, mut events) = adapter.open(None, &fixture.project(), OpenChat::default());
        // The start screen's picks land as soon as the chat exists, before Codex has answered `thread/start`.
        assert!(chat.native_id().is_empty());
        assert!(chat.set_config(&json!({ "model": "fake-max", "thinkingLevel": "low", "permissionMode": "full-access" })));
        // The first config is the choice echoed back; the one after the session is named is what Codex's answer left.
        let mut named = false;
        let config = loop {
            match tokio::time::timeout(Duration::from_secs(5), events.recv()).await.expect("the thread starts") {
                Some(HarnessEvent::Session { .. }) => named = true,
                Some(HarnessEvent::Config { config }) if named => break config,
                Some(_) => {}
                None => panic!("the chat ended"),
            }
        };
        assert_eq!(config["model"], "fake-max");
        assert_eq!(config["thinkingLevel"], "low");
        assert_eq!(config["permissionMode"], "full-access");
        chat.prompt("hello there".to_string(), None);
        fixture.until(|| fixture.record("calls").into_iter().any(|call| call["method"] == "turn/start" && call["params"]["model"] == "fake-max" && call["params"]["effort"] == "low")).await;
        chat.dispose();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_live_exec_is_a_script_in_the_stream_and_history() {
        let fixture = Fixture::new(); let adapter = fixture.adapter();
        let (chat, mut events) = adapter.open(None, &fixture.project(), OpenChat::default());
        fixture.ready(&chat).await;
        chat.prompt("exec the branch check".to_string(), None);
        fixture.until(|| chat.usage().is_some_and(|usage| usage["turns"] == 1)).await;
        let events: Vec<_> = std::iter::from_fn(|| events.try_recv().ok()).collect();
        let start = events.iter().find_map(|event| match event {
            HarnessEvent::ToolStart { name, args, .. } if name == "exec" => Some(args.clone()),
            _ => None,
        }).expect("the exec start names its source");
        let item = events.iter().find_map(|event| match event {
            HarnessEvent::ToolEnd { details: Some(item), .. } => Some(item),
            _ => None,
        }).expect("the exec frame stayed on the normalized boundary");
        assert_eq!(crate::codex_exec::source(item).as_deref(), Some("text(await tools.exec_command({cmd:`git status -sb`}))\n"));
        assert!(start.to_string().contains("tools.exec_command"));
        let history = chat.history();
        let script = history.iter().find(|item| item["name"] == "exec").expect("the script's row");
        assert_eq!(script["toolKind"], "script");
        assert_eq!(script["output"], "* rust...origin/rust\n");
        assert_eq!(script["exitCode"], 0);
        assert_eq!(script["summary"], "git status -sb");
        assert_eq!(script["script"]["calls"][0]["summary"], "git status -sb");
        chat.dispose();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn recorded_turns_approvals_history_and_fork_follow_the_reference() {
        let fixture = Fixture::new(); let adapter = fixture.adapter();
        assert!(adapter.capabilities().supports_interactive_requests);
        assert!(adapter.capabilities().supports_read_only_open);
        let (chat, mut events) = adapter.open(None, &fixture.project(), OpenChat::default());
        fixture.ready(&chat).await;
        chat.prompt("hello there".to_string(), None);
        fixture.until(|| chat.usage().is_some_and(|usage| usage["turns"] == 1)).await;
        assert_eq!(chat.context(), Some(json!({ "tokens": 1200, "window": 200000, "percent": 0.6 })));
        // Codex states a window only with a turn: a switched model's comes from its own catalog, and is unknown without one.
        assert!(chat.set_config(&json!({ "model": "fake-max" })));
        assert_eq!(chat.context(), Some(Value::Null));
        assert!(chat.set_config(&json!({ "model": "fake-1" })));
        assert_eq!(chat.context().unwrap()["window"], 200000);
        assert_eq!(chat.usage().unwrap()["steps"], 1);
        chat.prompt("ask to run it".to_string(), None);
        let id = loop {
            if let Ok(Some(HarnessEvent::Request(request))) = tokio::time::timeout(Duration::from_secs(5), events.recv()).await { break request.id; }
        };
        chat.respond(&id, json!({ "kind": "select", "value": ALLOW_ONCE }));
        fixture.until(|| fixture.record("decisions").len() == 1).await;
        assert_eq!(fixture.record("decisions")[0]["decision"], "accept");
        fixture.until(|| chat.usage().is_some_and(|usage| usage["turns"] == 2)).await;
        chat.prompt("second".to_string(), None);
        fixture.until(|| chat.usage().is_some_and(|usage| usage["turns"] == 3)).await;
        let native = chat.native_id();
        let history = chat.history();
        assert_eq!(history.iter().filter(|item| item["kind"] == "user").count(), 3, "history was {history:?}");
        let usage = adapter.native_usage(&fixture.project(), &native);
        assert_eq!(usage.len(), 3); assert_eq!(usage[0].input, 400);
        chat.prompt("second".to_string(), None);
        fixture.until(|| chat.usage().is_some_and(|usage| usage["turns"] == 4)).await;
        assert_eq!(adapter.native_usage(&fixture.project(), &native).len(), 4);
        let fork = adapter.fork_session(&fixture.project(), &native, 2).expect("native RPC fork, never a file copy");
        assert_ne!(fork, native);
        assert!(fixture.record("calls").into_iter().any(|call| call["method"] == "thread/fork" && call["params"]["lastTurnId"].is_string()));
        assert_eq!(adapter.recent_sessions(&[fixture.project()], 10).len(), 2, "a reader that decides by the list gets Codex's own");
        assert_eq!(adapter.resume_command(&fixture.project(), &native), Some(vec!["codex".to_string(), "resume".to_string(), native.clone()]));
        assert_eq!(adapter.resume_command(&fixture.project(), "../../etc/passwd"), None);
        chat.dispose();
        let (resumed, _) = adapter.open(Some(&native), &fixture.project(), OpenChat::default());
        fixture.ready(&resumed).await;
        assert_eq!(resumed.native_id(), native);
        assert_eq!(resumed.history().iter().filter(|item| item["kind"] == "user").count(), 4);
        fixture.until(|| fixture.record("calls").into_iter().any(|call| call["method"] == "thread/resume" && call["params"]["threadId"] == json!(native))).await;
        resumed.dispose();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_resumed_thread_goes_back_to_the_picked_permission_mode() {
        let fixture = Fixture::new(); let adapter = fixture.adapter();
        let (chat, _) = adapter.open(None, &fixture.project(), OpenChat::default());
        fixture.ready(&chat).await;
        let native = chat.native_id();
        chat.dispose();
        let kept = OpenChat { permission_mode: Some("full-access".into()), ..Default::default() };
        let (chat, _) = adapter.open(Some(&native), &fixture.project(), kept.clone());
        assert_eq!(chat.config().unwrap()["permissionMode"], "full-access", "shown while Codex starts");
        fixture.ready(&chat).await;
        assert_eq!(chat.config().unwrap()["permissionMode"], "full-access");
        let settings = || fixture.record("calls").into_iter().filter(|call| call["method"] == "thread/settings/update").collect::<Vec<_>>();
        assert!(settings().iter().any(|call| call["params"]["approvalPolicy"] == "never" && call["params"]["sandboxPolicy"]["type"] == "dangerFullAccess"));
        chat.dispose();
        // A read-only open is a mode of its own.
        let before = settings().len();
        let (chat, _) = adapter.open(Some(&native), &fixture.project(), OpenChat { read_only: true, ..kept });
        fixture.ready(&chat).await;
        assert_eq!(settings().len(), before);
        chat.dispose();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn fixture_controls_cover_questions_queue_config_and_compaction() {
        let fixture = Fixture::new(); let adapter = fixture.adapter();
        let (chat, mut events) = adapter.open(None, &fixture.project(), OpenChat { read_only: true, ..Default::default() });
        fixture.ready(&chat).await;
        assert_eq!(chat.config().unwrap()["permissionMode"], "read-only");
        assert!(fixture.record("calls").into_iter().any(|call| call["method"] == "thread/start" && call["params"]["sandbox"] == "read-only"));
        chat.prompt("question please".to_string(), None);
        let question = loop {
            if let Ok(Some(HarnessEvent::Request(request))) = tokio::time::timeout(Duration::from_secs(5), events.recv()).await { break request; }
        };
        assert_eq!(question.title, "Color");
        assert_eq!(question.options.unwrap(), vec!["Blue", "Green"]);
        assert_eq!(question.option_details.unwrap(), vec!["Calm", "Fresh"]);
        chat.respond(&question.id, json!({ "kind": "select", "value": "Blue" }));
        fixture.until(|| fixture.record("answers").len() == 1).await;
        assert_eq!(fixture.record("answers")[0]["q1"]["answers"][0], "Blue");
        fixture.until(|| chat.usage().is_some_and(|usage| usage["turns"] == 1)).await;
        chat.prompt("slow reply please".to_string(), None);
        fixture.until(|| chat.steer("make it shorter".to_string())).await;
        fixture.until(|| fixture.record("steers").len() == 1).await;
        chat.follow_up("queued please".to_string());
        fixture.until(|| fixture.record("calls").into_iter().filter(|call| call["method"] == "thread/queue/add").count() == 1).await;
        chat.replace_queue(&["already taken by a steer".to_string()], &["replacement".to_string()]);
        fixture.until(|| fixture.record("calls").into_iter().filter(|call| call["method"] == "thread/queue/delete").count() >= 1 && fixture.record("calls").into_iter().filter(|call| call["method"] == "thread/queue/add").count() == 2).await;
        assert!(fixture.record("calls").into_iter().filter(|call| call["method"] == "thread/queue/add").all(|call| call["params"]["input"][0]["text"] != "already taken by a steer"), "Codex's queue takes follow-ups, not already-steered text");
        fixture.until(|| chat.usage().is_some_and(|usage| usage["turns"] == 1)).await;
        chat.stop();
        fixture.until(|| fixture.record("calls").into_iter().any(|call| call["method"] == "turn/interrupt")).await;
        fixture.until(|| chat.usage().is_some_and(|usage| usage["turns"] == 2)).await;
        assert!(chat.set_config(&json!({ "model": "fake-max", "thinkingLevel": "low", "permissionMode": "full-access" })));
        assert!(!chat.set_config(&json!({ "thinkingLevel": "high" })), "an unlisted effort never reaches Codex");
        assert!(chat.rename("a better name"));
        fixture.until(|| fixture.record("calls").into_iter().any(|call| call["method"] == "thread/name/set" && call["params"]["name"] == "a better name")).await;
        assert!(chat.set_permission_mode("read-only"));
        // Both settings updates are sent by their own task; the wire is their record, not the
        // call's return.
        fixture.until(|| {
            let calls = fixture.record("calls");
            calls.iter().any(|call| call["method"] == "thread/settings/update" && call["params"]["model"] == "fake-max")
                && calls.iter().any(|call| call["method"] == "thread/settings/update" && call["params"]["approvalPolicy"] == "never" && call["params"]["sandboxPolicy"]["type"] == "dangerFullAccess")
        }).await;
        let settings = fixture.record("calls").into_iter().filter(|call| call["method"] == "thread/settings/update").collect::<Vec<_>>();
        assert!(settings.iter().any(|call| call["params"]["model"] == "fake-max"));
        assert!(settings.iter().any(|call| call["params"]["approvalPolicy"] == "never" && call["params"]["sandboxPolicy"]["type"] == "dangerFullAccess"));
        assert!(chat.compact(None));
        fixture.until(|| chat.history().iter().any(|item| item["text"] == "Earlier conversation was compacted")).await;
        let history = chat.history();
        assert!(history.iter().any(|item| item["text"] == "Earlier conversation was compacted"), "compaction settles in the native transcript: {history:?}");
        chat.dispose();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_chat_reducer_draws_recorded_tools_thoughts_diffs_and_denials() {
        let fixture = Fixture::new(); let adapter = fixture.adapter();
        let chats = crate::chats::Chats::new();
        let workspace = awui_core::workspaces::WorkspaceInfo { id: "w".to_string(), path: fixture.project().to_string_lossy().to_string(), name: "scratch".to_string(), direnv: None };
        let chat = chats.create(&adapter, workspace);
        fixture.until(|| chat.session_id().is_some()).await;
        for (prompt, expected) in [("use the tool", "shell"), ("think about it", "assistant"), ("diff the file", "apply_patch")] {
            fixture.until(|| chat.status() == crate::chats::Status::Idle).await;
            chat.send(prompt);
            fixture.until(|| chat.status() == crate::chats::Status::Idle).await;
            assert!(chat.items().iter().any(|item| item.get("kind").and_then(Value::as_str) == Some(expected) || item.get("name").and_then(Value::as_str) == Some(expected)), "items={:?}", chat.items());
        }
        let patch = chat.items().into_iter().find(|item| item["name"] == "apply_patch").expect("a live native diff");
        assert_eq!(patch["diffStat"]["added"], 2);
        assert_eq!(patch["diffStat"]["removed"], 1);
        assert!(patch["diff"]["lines"].as_array().unwrap().iter().any(|line| line["kind"] == "hunk" && line["text"].as_str().is_some_and(|path| path.ends_with("b.txt"))));
        assert!(chat.items().iter().any(|item| item["kind"] == "assistant" && item["thinking"].as_str().is_some_and(|thinking| thinking.contains("Checking"))));
        chat.send("question please");
        let pending = loop {
            let pending = chat.pending_requests();
            if !pending.is_empty() { break pending; }
            tokio::time::sleep(Duration::from_millis(10)).await;
        };
        let id = pending[0]["id"].as_str().unwrap().to_string();
        chat.answer(&id, json!({ "kind": "select", "value": "Blue" }), None).expect("the request is answered");
        fixture.until(|| chat.status() == crate::chats::Status::Idle).await;
        let asked = |id: &str| chat.items().into_iter().find(|item| item["request"]["id"] == id).expect("the card");
        assert_eq!(asked(&id)["outcome"], "Chose “Blue”", "Codex saying the request is over keeps the answer given here");
        chat.send("question answered elsewhere");
        fixture.until(|| !chat.pending_requests().is_empty()).await;
        let id = chat.pending_requests()[0]["id"].as_str().unwrap().to_string();
        fixture.until(|| chat.status() == crate::chats::Status::Idle).await;
        assert_eq!(asked(&id)["outcome"], "Cancelled");
        assert!(chat.pending_requests().is_empty(), "and one Codex settled itself does not stay open");
        chat.send("ask to run it");
        let pending = loop {
            let pending = chat.pending_requests();
            if !pending.is_empty() { break pending; }
            tokio::time::sleep(Duration::from_millis(10)).await;
        };
        let id = pending[0]["id"].as_str().unwrap().to_string();
        chat.answer(&id, json!({ "kind": "select", "value": "Deny" }), None).expect("a denial is sent");
        fixture.until(|| chat.status() == crate::chats::Status::Idle).await;
        assert_eq!(fixture.record("decisions").last().unwrap()["decision"], "cancel");
        assert!(chat.items().iter().any(|item| item["kind"] == "tool" && item["status"] == "error"), "a denied call finishes visibly failed");
        chat.dispose("fixture complete");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn several_questions_are_separate_cards_and_one_final_aggregate() {
        let fixture = Fixture::new();
        // Extend a temporary copy of the recorded server, never the checked-in harness fixture.
        let source = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/fake-codex.mjs")).unwrap();
        let old = r#"questions: [{ id: "q1", header: "Color", question: "Which color?", isOther: true, isSecret: false, options: [{ label: "Blue", description: "Calm" }, { label: "Green", description: "Fresh" }] }]"#;
        let new = r#"questions: [{ id: "q1", header: "Color", question: "Which color?", isOther: true, isSecret: false, options: [{ label: "Blue", description: "Calm" }] }, { id: "q2", header: "Name", question: "Your name?", isOther: true, isSecret: false, options: [] }]"#;
        let source = source.replacen(old, new, 1);
        assert_ne!(source, std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/fake-codex.mjs")).unwrap());
        let script = fixture.scratch.path.join("two-questions.mjs");
        std::fs::write(&script, source).unwrap();
        let mut adapter = fixture.adapter();
        adapter.args[0] = script.to_string_lossy().to_string();
        let (chat, mut requests) = adapter.open(None, &fixture.project(), OpenChat::default());
        fixture.ready(&chat).await;
        chat.prompt("question please".to_string(), None);
        let first = loop { if let Ok(Some(HarnessEvent::Request(request))) = tokio::time::timeout(Duration::from_secs(5), requests.recv()).await { break request; } };
        assert!(first.id.ends_with(":q1"), "id={}",first.id);
        chat.respond(&first.id, json!({"kind":"select","value":"Blue"}));
        let second = loop { if let Ok(Some(HarnessEvent::Request(request))) = tokio::time::timeout(Duration::from_secs(5), requests.recv()).await { break request; } };
        assert!(second.id.ends_with(":q2"), "id={}",second.id);
        assert!(fixture.record("answers").is_empty(), "the first answer leaves the native request pending");
        chat.respond(&second.id, json!({"kind":"input","value":"awui"}));
        fixture.until(|| fixture.record("answers").len() == 1).await;
        assert_eq!(fixture.record("answers")[0], json!({"q1":{"answers":["Blue"]},"q2":{"answers":["awui"]}}));
        chat.dispose();
    }

    #[test]
    fn approval_decisions_keep_session_permissions_and_one_deny() {
        let (request, _) = open_server_request(&json!(83), "item/commandExecution/requestApproval", &json!({"command":["ls"],"availableDecisions":[{"accept":{}},{"acceptForSession":{}}]})).unwrap();
        assert_eq!(request.options.unwrap(), [ALLOW_ONCE, ALLOW_SESSION, DENY]);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_chat_layer_passes_modes_rename_images_and_read_only_to_codex() {
        let fixture = Fixture::new();
        let adapter = fixture.adapter();
        assert!(!adapter.open_options(&fixture.project()).read_only, "ordinary chats keep their native mode");
        let workspace = awui_core::workspaces::WorkspaceInfo { id: "w".into(), path: fixture.project().to_string_lossy().to_string(), name: "proj".into(), direnv: None };
        let chats = crate::chats::Chats::new();
        let chat = chats.create(&adapter, workspace);
        fixture.until(|| chat.session_id().is_some()).await;
        let start = fixture.record("calls").into_iter().find(|call| call["method"] == "thread/start").unwrap();
        assert_eq!(start["params"]["sandbox"], "workspace-write");
        chat.set_config(&json!({"permissionMode":"full-access"})).expect("native modes are accepted through this seam");
        assert_eq!(chat.config_json()["permissionMode"], "full-access");
        chat.rename("a native title").expect("the native session accepts its title");
        // As the send route hands it over: a stored reference, never the bytes.
        chat.send_with_images("look at this", vec![awui_core::image_store::remember_image("image/png", "aGk=").unwrap()]);
        fixture.until(|| fixture.record("prompts").contains(&json!("look at this"))).await;
        let input = fixture.record("calls").into_iter().find(|call| call["method"] == "turn/start" && call["params"]["input"][1]["text"] == "look at this").unwrap();
        assert_eq!(input["params"]["input"][0], json!({"type":"image","url":"data:image/png;base64,aGk="}), "input was {input}");
        assert_eq!(input["params"]["input"][1]["text"], "look at this");
        assert_eq!(fixture.record("calls").into_iter().filter(|call| call["method"] == "thread/settings/update" && call["params"]["approvalPolicy"] == "never").count(), 1);
        // A rename's own task writes the call; the send returning is not yet the wire record.
        fixture.until(|| fixture.record("calls").into_iter().any(|call| call["method"] == "thread/name/set" && call["params"]["name"] == "a native title")).await;
        assert!(fixture.record("calls").into_iter().any(|call| call["method"] == "thread/name/set" && call["params"]["name"] == "a native title"));
        chat.dispose("fixture complete");
    }

    #[test]
    fn discovery_names_the_cli_and_says_what_a_missing_one_needs() {
        let scratch = crate::testing::Scratch::new("codex-discovery");
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/fake-codex.mjs");
        // Codex's version command and its private app-server command are separate invocations.
        // A launcher is the executable for both; its argument list belongs only to app-server.
        let launch = awui_core::user_config::LaunchSetting { command: Some(fixture.to_string_lossy().to_string()), args: vec![], env: awui_core::user_config::EnvMap(vec![("CODEX_HOME".to_string(), scratch.path.join("codex").to_string_lossy().to_string())]) };
        let mut adapter = CodexAdapter::with_launch(Some(&launch));
        use std::os::unix::fs::PermissionsExt;
        assert!(std::fs::metadata(&fixture).unwrap().permissions().mode() & 0o111 != 0);
        assert_eq!(adapter.status().version.as_deref(), Some("0.167.0"));
        assert_eq!(adapter.status().overrides.get("CODEX_HOME").and_then(Value::as_str), Some("set"));
        assert!(adapter.status().available);
        adapter.program = scratch.path.join("no-codex").to_string_lossy().to_string();
        let missing = adapter.status();
        assert!(!missing.available);
        assert!(missing.reason.as_deref().unwrap_or_default().contains("run `codex login`"));
    }

    #[test]
    fn codex_limits_follow_the_plan_windows_and_reset_units() {
        let account = rate_limits_account(&json!({
            "planType": "plus",
            "primary": { "usedPercent": 12, "windowDurationMins": 300, "resetsAt": 1_900_000_000_i64 },
            "secondary": null,
        }));
        assert_eq!(account["id"], "codex");
        assert_eq!(account["provider"], "OpenAI");
        assert_eq!(account["plan"], "plus");
        assert!(!account["limited"].as_bool().unwrap_or(true));
        assert_eq!(account["windows"][0]["label"], "5 hours");
        assert_eq!(account["windows"][0]["used"].as_f64(),Some(0.12));
        assert!(account["windows"][0]["resetsAt"].as_i64().unwrap() > now_ms());
        assert_eq!(codex_window_label(10_080), "7 days");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn codex_config_deprecation_is_ambient_once_on_open_and_resume() {
        let fixture = Fixture::new();
        let mut adapter = fixture.adapter();
        adapter.program = adapter.args.remove(0);
        adapter.env.0.push(("FAKE_CODEX_MULTI_AGENT_WARNING".into(), "startup".into()));
        let status = adapter.status();
        assert_eq!(status.version.as_deref(), Some("0.174.0"));
        assert!(status.warnings.iter().any(|warning| warning.contains("[features].multi_agent_v2 = true")));

        let mut native = None;
        for prompt in ["hello there", "hello again"] {
            let (chat, mut events) = adapter.open(native.as_deref(), &fixture.project(), OpenChat::default());
            fixture.ready(&chat).await;
            chat.prompt(prompt.into(), None);
            let notices = tokio::time::timeout(Duration::from_secs(12), async {
                let mut notices = Vec::new();
                while let Some(event) = events.recv().await {
                    match event {
                        HarnessEvent::AmbientNotice { ref text, .. } if text.contains("hydration") => panic!("a note to the app-server's client reached the chat"),
                        HarnessEvent::AmbientNotice { level, ref text } | HarnessEvent::Notice { level, ref text }
                            if text.contains("multi_agent` is deprecated") => {
                                assert_eq!(level, NoticeLevel::Info);
                                assert!(matches!(event, HarnessEvent::AmbientNotice { .. }));
                                notices.push(text.clone());
                            }
                        HarnessEvent::Settled => return notices,
                        _ => {}
                    }
                }
                panic!("Codex disconnected before settling");
            }).await.expect("Codex settled");
            assert_eq!(notices.len(), 1);
            let native_id = chat.native_id();
            chat.dispose();
            fixture.until(|| !adapter.held_elsewhere(&native_id).unwrap()).await;
            native = Some(native_id);
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn dispose_unsubscribes_and_a_reopen_rejoins_without_a_second_writer() {
        let fixture = Fixture::new(); let adapter = fixture.adapter();
        let (chat, _) = adapter.open(None, &fixture.project(), OpenChat::default());
        fixture.ready(&chat).await;
        chat.prompt("hello there".to_string(), None);
        fixture.until(|| chat.usage().is_some_and(|usage| usage["turns"] == 1)).await;
        let native = chat.native_id();
        assert!(!native.is_empty(), "a settled start owns its thread");
        assert!(fixture.record("calls").into_iter().any(|call| call["method"] == "thread/start" && call["params"]["cwd"] == json!(fixture.project())));
        chat.dispose();
        // The one inverse of the writer lock: the wire carries the unsubscribe before the child dies.
        fixture.until(|| fixture.record("calls").into_iter().any(|call| call["method"] == "thread/unsubscribe" && call["params"]["threadId"] == json!(native))).await;
        // The lock is released, so a reopen's resume cannot race the old child.
        fixture.until(|| !adapter.held_elsewhere(&native).unwrap()).await;
        let (resumed, _) = adapter.open(Some(&native), &fixture.project(), OpenChat::default());
        fixture.ready(&resumed).await;
        assert_eq!(resumed.native_id(), native);
        fixture.until(|| fixture.record("calls").into_iter().any(|call| call["method"] == "thread/resume" && call["params"]["threadId"] == json!(native))).await;
        resumed.dispose();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_live_foreign_holder_refuses_resume_with_the_0177_message() {
        let fixture = Fixture::new(); let adapter = fixture.adapter();
        let (chat, _) = adapter.open(None, &fixture.project(), OpenChat::default());
        fixture.ready(&chat).await;
        chat.prompt("hello there".to_string(), None);
        fixture.until(|| chat.usage().is_some_and(|usage| usage["turns"] == 1)).await;
        let native = chat.native_id();
        assert!(adapter.held_elsewhere(&native).unwrap(), "a running child holds its thread's writer");
        // The negative case is honest too: a thread no process wrote is not ownership.
        assert_eq!(adapter.held_elsewhere("8f2f2f2f-2f2f-4f2f-8f2f-2f2f2f2f2f2f").unwrap(), false);
        chat.dispose();
        fixture.until(|| !adapter.held_elsewhere(&native).unwrap()).await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_failed_probe_leaves_a_catalog_warning_not_a_silent_empty_list() {
        let fixture = Fixture::new();
        let mut adapter = fixture.adapter();
        // A program that exits before the handshake: the probe fails fast, and the status says
        // so instead of the start screen telling a signed-in person to log in again.
        let silent = fixture.scratch.path.join("silent-codex");
        std::fs::write(&silent, "#!/bin/sh\nexit 0\n").unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&silent, std::fs::Permissions::from_mode(0o700)).unwrap();
        adapter.program = silent.to_string_lossy().to_string();
        let status = adapter.status();
        assert!(status.warnings.iter().any(|warning| warning.contains("model catalog")), "warnings={:?}", status.warnings);
    }

    #[test]
    fn a_late_start_cannot_reopen_a_settled_turn() {
        let state = Arc::new(Mutex::new(State::default()));
        let (events, mut rx) = tokio::sync::mpsc::unbounded_channel();
        fold_notification("turn/started", &json!({"turn":{"id":"t1","status":"inProgress"}}), &state, &events);
        fold_notification("turn/completed", &json!({"turn":{"id":"t1","status":"completed"}}), &state, &events);
        fold_notification("turn/started", &json!({"turn":{"id":"t1","status":"completed"}}), &state, &events);
        assert_eq!(state.lock().unwrap().turn.as_deref(), None);
        let events: Vec<_> = std::iter::from_fn(|| rx.try_recv().ok()).collect();
        assert!(matches!(events.as_slice(), [HarnessEvent::Busy, HarnessEvent::Settled]));
    }

    #[test]
    fn native_item_fold_keeps_tool_and_draft_identity() {
        let state = Arc::new(Mutex::new(State { model: Some("fake-1".to_string()), ..State::default() }));
        let (events, mut rx) = tokio::sync::mpsc::unbounded_channel();
        fold_notification("turn/started", &json!({ "turn": { "id": "turn-1" } }), &state, &events);
        fold_notification("item/started", &json!({ "item": { "type": "reasoning", "id": "r1" } }), &state, &events);
        fold_notification("item/reasoning/summaryTextDelta", &json!({ "itemId": "r1", "delta": "Checking " }), &state, &events);
        fold_notification("item/completed", &json!({ "item": { "type": "reasoning", "id": "r1", "summary": [{ "text": "Checking " }] } }), &state, &events);
        fold_notification("item/started", &json!({ "item": { "type": "fileChange", "id": "f1", "changes": [{ "path": "/w/a.txt", "kind": { "type": "update" }, "diff": "@@ -1 +1 @@\n-old\n+new\n" }] } }), &state, &events);
        fold_notification("item/completed", &json!({ "item": { "type": "fileChange", "id": "f1", "status": "completed", "changes": [{ "path": "/w/a.txt", "kind": { "type": "update" }, "diff": "@@ -1 +1 @@\n-old\n+new\n" }] } }), &state, &events);
        let mut kinds = Vec::new();
        while let Ok(event) = rx.try_recv() { kinds.push(event); }
        assert!(kinds.iter().any(|event| matches!(event, HarnessEvent::AssistantDelta { field: DeltaField::Thinking, .. })));
        assert!(kinds.iter().any(|event| matches!(event, HarnessEvent::ToolStart { name, .. } if name == "apply_patch")));
        assert!(kinds.iter().any(|event| matches!(event, HarnessEvent::ToolEnd { details: Some(details), .. } if details["changes"][0]["path"] == "/w/a.txt")));
        assert_eq!(state.lock().unwrap().turn.as_deref(), Some("turn-1"));
    }

    /// One JSON-RPC WebSocket daemon over a UDS at `<home>/app-server-control/app-server-control.sock`:
    /// the managed control socket the adapter prefers, speaking the same shapes the real 0.177.1
    /// daemon answers (verified live: initialize echoes the client info, model/list two models,
    /// a per-thread `config.mcp_servers` accepted on start/resume).
    const MANAGED_DAEMON: &str = r#"
import crypto from 'node:crypto';
import fs from 'node:fs';
import http from 'node:http';
const path = __SOCKET__;
const server = http.createServer();
server.on('upgrade', (req, socket) => {
  const key = req.headers['sec-websocket-key'];
  const accept = crypto.createHash('sha1').update(key + '258EAFA5-E914-47DA-95CA-C5AB0DC85B11').digest('base64');
  socket.write('HTTP/1.1 101 Switching Protocols\r\nconnection: Upgrade\r\nupgrade: websocket\r\nsec-websocket-accept: ' + accept + '\r\n\r\n');
  let buffer = Buffer.alloc(0);
  socket.on('data', (chunk) => {
    buffer = Buffer.concat([buffer, chunk]);
    while (buffer.length >= 2) {
      const opcode = buffer[0] & 0x0f;
      const len = buffer[1] & 0x7f;
      const masked = (buffer[1] & 0x80) !== 0;
      const extra = len === 126 ? 2 : len === 127 ? 8 : 0;
      const head = 2 + extra + (masked ? 4 : 0);
      if (buffer.length < head) return;
      const payloadLength = len === 126 ? buffer.readUInt16BE(2) : len === 127 ? Number(buffer.readBigUInt64BE(2)) : len;
      const total = head + payloadLength;
      if (buffer.length < total) return;
      let payload = buffer.subarray(head, total);
      if (masked) { const mask = buffer.subarray(head - 4, head); payload = Buffer.from(payload.map((b, i) => b ^ mask[i % 4])); }
      buffer = buffer.subarray(total);
      if (opcode === 8) { socket.end(); return; }
      if (opcode !== 1) continue;
      let frame;
      try { frame = JSON.parse(payload.toString()); } catch { return; }
      // A reply belongs to the connection that asked: two clients can both use id 1.
      const reply = (id, result) => sendFrame(socket, JSON.stringify({ jsonrpc: '2.0', id, result }));
      const calls = process.env.MANAGED_CALLS;
      if (calls) fs.appendFileSync(calls, JSON.stringify(frame) + '\n');
      if (frame.method === 'initialize') reply(frame.id, { userAgent: 'codex-tui/0.177.1 managed fixture' });
      else if (frame.method === 'model/list') reply(frame.id, { data: [
        { model: 'gpt-6.2-sol', displayName: 'GPT-6.2-Sol', isDefault: true, supportedReasoningEfforts: [{ reasoningEffort: 'low' }, { reasoningEffort: 'high' }] },
        { model: 'gpt-6.2-mini', displayName: 'GPT-6.2-Mini', isDefault: false, supportedReasoningEfforts: [{ reasoningEffort: 'medium' }] },
      ] });
      else if (frame.method === 'config/read') reply(frame.id, { config: { model: 'gpt-6.2-sol', model_reasoning_effort: 'low' } });
      else if (frame.method === 'thread/start') reply(frame.id, { thread: { id: 'managed-thread-1', path: null, name: 'managed' } });
      else if (frame.method === 'thread/resume') reply(frame.id, { thread: { id: frame.params.threadId, path: null, name: 'managed resume' } });
      else if (frame.method === 'thread/unsubscribe') reply(frame.id, null);
      else if (frame.method === 'thread/loaded/list') reply(frame.id, { data: ['managed-thread-1'], nextCursor: null });
      else if (frame.method === 'currentTime/read') reply(frame.id, { currentTimeAt: Math.floor(Date.now() / 1000) });
      else if (frame.id !== undefined) reply(frame.id, null);
    }
  });
  socket.on('error', () => {});
});
server.listen(path, () => console.log('listening'));
// One frame to the socket that asked. Bigger replies use the 126/127 payload-length forms,
// the same RFC 6455 header the real daemon writes.
function sendFrame(socket, text) {
  const raw = Buffer.from(text);
  let head;
  if (raw.length < 126) head = Buffer.from([0x81, raw.length]);
  else if (raw.length < 65536) { head = Buffer.alloc(4); head[0] = 0x81; head[1] = 126; head.writeUInt16BE(raw.length, 2); }
  else { head = Buffer.alloc(10); head[0] = 0x81; head[1] = 127; head.writeBigUInt64BE(BigInt(raw.length), 2); }
  socket.write(Buffer.concat([head, raw]));
}
setTimeout(() => process.exit(0), 30000);
"#;

    /// A UDS WebSocket fixture for the managed daemon, with the adapter's CODEX_HOME pointed at
    /// the scratch so `control_socket` finds `<scratch>/.codex/app-server-control/…sock`.
    fn managed_fixture(scratch: &Path) -> std::process::Child {
        let control = scratch.join(".codex").join("app-server-control");
        std::fs::create_dir_all(&control).unwrap();
        let socket = control.join("app-server-control.sock");
        let _ = std::fs::remove_file(&socket);
        let script = MANAGED_DAEMON.replacen("__SOCKET__", &serde_json::to_string(&socket.to_string_lossy().to_string()).unwrap(), 1);
        let path = scratch.join("managed-daemon.mjs");
        std::fs::write(&path, script).unwrap();
        std::process::Command::new("node").arg(&path)
            .env("MANAGED_CALLS", scratch.join("managed-calls.jsonl"))
            .stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped())
            .spawn().expect("node runs the managed fixture")
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_managed_daemon_serves_models_and_opens_without_a_second_process() {
        let scratch = crate::testing::Scratch::new("codex-managed");
        let mut daemon = managed_fixture(&scratch.path);
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        let socket = scratch.path.join(".codex").join("app-server-control").join("app-server-control.sock");
        while !socket.exists() { assert!(std::time::Instant::now() < deadline, "the fixture daemon did not listen"); tokio::time::sleep(Duration::from_millis(20)).await; }
        std::thread::sleep(Duration::from_millis(100));
        let adapter = CodexAdapter::fixture(&scratch.path, &scratch.path.join("state.json"));
        // The control socket is preferred: the adapter's catalog probe speaks to the daemon
        // over WebSocket and never spawns a second app-server child for this home.
        let catalog = adapter.project_catalog(&scratch.path).expect("the daemon answers the catalog");
        let models = catalog.get("models").and_then(Value::as_array).cloned().unwrap_or_default();
        assert_eq!(models.len(), 2, "models={models:?}");
        assert_eq!(models[0]["key"], "gpt-6.2-sol");
        let default = catalog.get("default").cloned().unwrap_or(Value::Null);
        assert_eq!(default["model"], "gpt-6.2-sol");
        // A chat opens over the same daemon connection: no second child for this home.
        let (chat, mut events) = adapter.open(None, &scratch.path, OpenChat::default());
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        loop {
            if let Ok(Some(HarnessEvent::Session { native_id })) = tokio::time::timeout(Duration::from_millis(200), events.recv()).await {
                assert_eq!(native_id, "managed-thread-1");
                break;
            }
            assert!(std::time::Instant::now() < deadline, "the chat never started");
        }
        assert_eq!(chat.native_id(), "managed-thread-1");
        // The daemon holds the writer of every thread it has loaded, and goes on holding it once awui has left. That is
        // the writer a resume attaches to; a lock on a thread it has not loaded is another process's.
        let locks = scratch.path.join(".codex").join("thread-writer-locks");
        std::fs::create_dir_all(&locks).unwrap();
        let held: Vec<_> = ["managed-thread-1", "another-codex"].iter().map(|id| {
            let file = std::fs::File::create(locks.join(format!("{id}.lock"))).unwrap();
            file.lock().unwrap();
            file
        }).collect();
        assert_eq!(adapter.held_elsewhere("managed-thread-1"), Ok(false), "awui reopens a chat its own daemon still has");
        assert_eq!(adapter.held_elsewhere("another-codex"), Ok(true));
        drop(held);
        // A plain chat carries no config: the daemon keeps every server the user's own config
        // holds. The record is the daemon's own log, not shared state.
        let calls = std::fs::read_to_string(scratch.path.join("managed-calls.jsonl")).unwrap_or_default();
        let started = calls.lines().find_map(|line| serde_json::from_str::<Value>(line).ok().filter(|frame| frame["method"] == "thread/start")).expect("thread/start was sent");
        assert!(started["params"]["config"].is_null(), "a plain start preserves the stored config: {started}");
        chat.dispose();
        // A chat with this build's own tools carries them as per-thread `mcp_servers`
        // overrides merged over the stored config; the tokens are the chat's own, never the
        // parent process's variables.
        let (tooled, mut tooled_events) = adapter.open(None, &scratch.path, OpenChat {
            tool_env: Some(vec![
                ("AWUI_RENDER_URL".to_string(), "http://127.0.0.1:4783/api/render/abc".to_string()),
                ("AWUI_RENDER_TOKEN".to_string(), "r0ken".to_string()),
            ]),
            ..Default::default()
        });
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        loop {
            if let Ok(Some(HarnessEvent::Session { .. })) = tokio::time::timeout(Duration::from_millis(200), tooled_events.recv()).await { break; }
            assert!(std::time::Instant::now() < deadline, "the tooled chat never started");
        }
        let _ = tooled.native_id();
        tooled.dispose();
        let calls = std::fs::read_to_string(scratch.path.join("managed-calls.jsonl")).unwrap_or_default();
        let tooled_start = calls.lines().filter_map(|line| serde_json::from_str::<Value>(line).ok()).filter(|frame| frame["method"] == "thread/start").last().expect("the tooled chat started");
        let servers = &tooled_start["params"]["config"]["mcp_servers"];
        assert!(servers.is_object(), "start carries this chat's mcp_servers config: {tooled_start}");
        assert_eq!(servers["awui"]["env"]["AWUI_RENDER_TOKEN"], "r0ken");
        assert_eq!(servers["awui"]["command"], json!(crate::tool_launch::awui_program()), "a downloaded awui has no script and no Node to run it with");
        assert_eq!(servers["awui"]["args"], json!(["render"]));
        // The one inverse: the wire carries the unsubscribe before the client's socket closes.
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        loop {
            let calls = std::fs::read_to_string(scratch.path.join("managed-calls.jsonl")).unwrap_or_default();
            if calls.lines().any(|line| serde_json::from_str::<Value>(line).ok().is_some_and(|frame| frame["method"] == "thread/unsubscribe")) { break; }
            assert!(std::time::Instant::now() < deadline, "dispose never unsubscribed");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        daemon.kill().unwrap();
    }
    fn seed_thread(home: &Path, project: &Path, id: &str, title: &str) {
        let threads = home.join(".codex").join("threads");
        std::fs::create_dir_all(&threads).unwrap();
        let thread = json!({
            "id": id, "sessionId": id, "name": title, "preview": title, "cwd": project,
            "model": "fake-1", "reasoningEffort": "medium", "approvalPolicy": "on-request",
            "sandbox": { "type": "workspaceWrite" }, "createdAt": 1000, "updatedAt": 2000,
            "recencyAt": 1000, "turns": [], "path": null,
        });
        std::fs::write(threads.join(format!("{id}.json")), thread.to_string()).unwrap();
    }

    fn slow_codex(scratch: &Path) -> PathBuf {
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/fake-codex.mjs");
        let wrapper = scratch.join("slow-codex");
        std::fs::write(&wrapper, format!("#!/bin/sh\nsleep 1\nexec node '{}' \"$@\"\n", fixture.display())).unwrap();
        #[cfg(unix)] {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        wrapper
    }

    /// The cold listing answers without waiting for the app-server; the rows land behind it.
    #[tokio::test]
    async fn a_cold_listing_answers_at_once_and_lands_behind() {
        let scratch = crate::testing::Scratch::new("codex-cold-list");
        let project = scratch.path.join("proj");
        std::fs::create_dir_all(&project).unwrap();
        let state = scratch.path.join("state.json");
        seed_thread(&scratch.path, &project, "thread-saved", "Saved");
        let mut adapter = CodexAdapter::fixture(&scratch.path, &state);
        adapter.program = slow_codex(&scratch.path).to_string_lossy().into_owned();
        adapter.args = vec!["app-server".to_string()];
        let began = std::time::Instant::now();
        let rows = adapter.sidebar_sessions(std::slice::from_ref(&project), 10);
        assert!(rows.is_empty(), "a cold listing must not wait for the app-server: {rows:?}");
        assert!(began.elapsed() < Duration::from_millis(500), "cold listing took {:?}", began.elapsed());
        let end = std::time::Instant::now() + Duration::from_secs(20);
        loop {
            let rows = adapter.sidebar_sessions(std::slice::from_ref(&project), 10);
            if rows.iter().any(|row| row.native_id == "thread-saved") { break; }
            assert!(std::time::Instant::now() < end, "the background listing never landed");
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        adapter.listing.refreshed().await;
    }

    /// A cold listing without a Tokio runtime keeps the old synchronous answer instead of panicking.
    #[test]
    fn a_cold_listing_without_a_runtime_answers_synchronously() {
        let scratch = crate::testing::Scratch::new("codex-no-runtime");
        let project = scratch.path.join("proj");
        std::fs::create_dir_all(&project).unwrap();
        let state = scratch.path.join("state.json");
        seed_thread(&scratch.path, &project, "thread-saved", "Saved");
        let adapter = CodexAdapter::fixture(&scratch.path, &state);
        let rows = adapter.sidebar_sessions(std::slice::from_ref(&project), 10);
        assert!(rows.iter().any(|row| row.native_id == "thread-saved"), "rows were {rows:?}");
    }

    /// A restart serves the last listing at once and asks the app-server again behind it.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_saved_listing_is_served_at_once_on_the_next_start() {
        let scratch = crate::testing::Scratch::new("codex-saved-list");
        let project = scratch.path.join("proj");
        std::fs::create_dir_all(&project).unwrap();
        let state = scratch.path.join("state.json");
        let state_dir = scratch.path.join("state-dir");
        seed_thread(&scratch.path, &project, "thread-saved", "Saved");
        let program = slow_codex(&scratch.path);
        let launched = || { let mut adapter = CodexAdapter::fixture(&scratch.path, &state); adapter.program = program.to_string_lossy().into_owned(); adapter.args = vec!["app-server".to_string()]; adapter.bind_state_dir(&state_dir); adapter };
        let first = launched();
        let listed = first.recent_sessions(std::slice::from_ref(&project), 10);
        assert!(listed.iter().any(|row| row.native_id == "thread-saved"), "listed {listed:?}");
        assert!(first.listing.saved_file().is_file(), "the listing was not saved");
        drop(first);
        // The same launch, now failing: only the saved rows can answer.
        std::fs::write(&program, "#!/bin/sh\nexit 1\n").unwrap();
        let restarted = launched();
        let served = restarted.sidebar_sessions(std::slice::from_ref(&project), 10);
        let ids: Vec<&str> = served.iter().map(|row| row.native_id.as_str()).collect();
        assert_eq!(ids, ["thread-saved"], "a restart serves the saved rows: {served:?}");
        restarted.listing.refreshed().await;
        assert_eq!(restarted.sidebar_sessions(std::slice::from_ref(&project), 10), served);
    }

    /// A failed refresh keeps the rows a person can still open instead of wiping them.
    #[tokio::test]
    async fn a_failed_refresh_keeps_the_kept_rows() {
        let scratch = crate::testing::Scratch::new("codex-failed-relist");
        let mut adapter = CodexAdapter::fixture(&scratch.path, &scratch.path.join("state.json"));
        adapter.program = scratch.path.join("awui-no-such-codex").to_string_lossy().into_owned();
        adapter.args.clear();
        let old = SessionRow { native_id: "old".into(), title: "Old".into(), cwd: None, updated_at: None };
        let long_ago = std::time::Instant::now().checked_sub(Duration::from_secs(300)).unwrap();
        adapter.listing.keep(vec![old.clone()], Some(long_ago));
        assert_eq!(adapter.recent_sessions(&[], 10), vec![old]);
        assert!(adapter.listing.asked().unwrap().elapsed() < Duration::from_secs(1), "a failed ask must back the next one off");
    }

    /// A saved listing past the byte bound is ignored whole, never read into memory.
    #[tokio::test]
    async fn an_oversized_saved_listing_is_ignored_whole() {
        let scratch = crate::testing::Scratch::new("codex-big-cache");
        let state_dir = scratch.path.join("state-dir");
        let mut adapter = CodexAdapter::fixture(&scratch.path, &scratch.path.join("state.json"));
        adapter.program = scratch.path.join("awui-no-such-codex").to_string_lossy().into_owned();
        adapter.args.clear();
        adapter.bind_state_dir(&state_dir);
        let file = adapter.listing.saved_file();
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::File::create(&file).unwrap().set_len(crate::listing_cache::LISTING_BYTES + 1).unwrap();
        assert!(crate::listing_cache::restore_listing(Some(&file)).is_none());
        assert!(adapter.sidebar_sessions(std::slice::from_ref(&scratch.path), 10).is_empty());
        adapter.listing.refreshed().await;
        assert!(adapter.sidebar_sessions(std::slice::from_ref(&scratch.path), 10).is_empty());
    }

    /// Two accounts are two stores: one's saved rows are never drawn for the other, whichever saved last.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn two_codex_homes_never_share_a_saved_listing() {
        let scratch = crate::testing::Scratch::new("codex-two-homes");
        let project = scratch.path.join("proj");
        let state_dir = scratch.path.join("state-dir");
        std::fs::create_dir_all(&project).unwrap();
        let account = |name: &str| {
            let home = scratch.path.join(name);
            std::fs::create_dir_all(&home).unwrap();
            let adapter = CodexAdapter::fixture(&home, &home.join("state.json"));
            adapter.bind_state_dir(&state_dir);
            (home, adapter)
        };
        let (home, mine) = account("mine");
        seed_thread(&home, &project, "thread-mine", "Mine");
        assert_eq!(mine.recent_sessions(std::slice::from_ref(&project), 10).len(), 1);
        let (_, work) = account("work");
        assert_ne!(mine.listing.saved_file(), work.listing.saved_file());
        assert!(work.sidebar_sessions(std::slice::from_ref(&project), 10).is_empty(), "the other account's rows were served");
        work.listing.refreshed().await;
    }

    /// Saved rows draw the sidebar; whoever decides by the list is answered by Codex itself.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn saved_rows_never_answer_a_reader_that_decides_by_them() {
        let scratch = crate::testing::Scratch::new("codex-decides");
        let project = scratch.path.join("proj");
        std::fs::create_dir_all(&project).unwrap();
        seed_thread(&scratch.path, &project, "thread-now", "Now");
        let adapter = CodexAdapter::fixture(&scratch.path, &scratch.path.join("state.json"));
        adapter.listing.keep(vec![SessionRow { native_id: "gone".into(), title: "Gone".into(), cwd: Some(project.to_string_lossy().into()), updated_at: None }], None);
        let heard = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let count = heard.clone();
        adapter.bind_listing_changed(Arc::new(move || { count.fetch_add(1, std::sync::atomic::Ordering::SeqCst); }));
        let ids = |rows: Vec<SessionRow>| rows.into_iter().map(|row| row.native_id).collect::<Vec<_>>();
        assert_eq!(ids(adapter.sidebar_sessions(std::slice::from_ref(&project), 10)), ["gone"]);
        assert_eq!(ids(adapter.recent_sessions(std::slice::from_ref(&project), 10)), ["thread-now"]);
        adapter.listing.refreshed().await;
        assert_eq!(heard.load(std::sync::atomic::Ordering::SeqCst), 1, "the sidebar is told once that its rows changed");
    }
}
