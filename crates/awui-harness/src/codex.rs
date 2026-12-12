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

use crate::jsonrpc::{Client as RpcClient, In};
use crate::types::{Adapter, Capabilities, DeltaField, HarnessEvent, InteractionRequest, LiveChat, NoticeLevel, OpenChat, SessionRow};

const READY_TIMEOUT: Duration = Duration::from_secs(60);
const MODEL_CACHE: Duration = Duration::from_secs(300);
const USAGE_CACHE_MS: i64 = 180_000;
const ALLOW_ONCE: &str = "Allow once";
const ALLOW_SESSION: &str = "Allow for this session";
const DENY: &str = "Deny";

fn now_ms() -> i64 { SystemTime::now().duration_since(UNIX_EPOCH).map(|time| time.as_millis() as i64).unwrap_or(0) }
fn now_seconds() -> i64 { SystemTime::now().duration_since(UNIX_EPOCH).map(|time| time.as_secs() as i64).unwrap_or(0) }
fn string_field(value: Option<&Value>) -> String { value.and_then(Value::as_str).unwrap_or("").to_string() }
fn bounded(text: &str, limit: usize) -> Option<String> { (!text.is_empty()).then(|| text.chars().take(limit).collect()) }
fn user_input(text: String, images: &[Value]) -> Vec<Value> {
    let mut input = Vec::new();
    for image in images {
        let mime = image.get("mimeType").and_then(Value::as_str).unwrap_or("");
        let data = image.get("data").and_then(Value::as_str).unwrap_or("");
        if matches!(mime, "image/png" | "image/jpeg" | "image/gif" | "image/webp") && data.len() <= 5 * 1024 * 1024 {
            input.push(json!({ "type": "image", "url": format!("data:{mime};base64,{data}") }));
        }
    }
    input.push(json!({ "type": "text", "text": text, "text_elements": [] }));
    input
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
struct Catalog { models: Vec<Value>, configured: String, default_model: String, default_effort: Option<String>, at: i64 }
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
    mode: String,
    turn: Option<String>,
    running: bool,
    /// Native ids already settled; interruption and late ordinary completion may both arrive.
    settled_turns: std::collections::BTreeSet<String>,
    compact_done: Option<Arc<(std::sync::Mutex<bool>, std::sync::Condvar)>>,
    queue: Vec<String>,
    usage: Option<Value>,
    context: Option<(u64, u64)>,
    /// Accumulated drafts by Codex item id. Only visible text opens a row.
    drafts: HashMap<String, (String, String, bool)>,
}
impl State {
    fn config(&self) -> Value {
        let levels = self.models.iter().find(|model| model.get("key").and_then(Value::as_str) == self.model.as_deref())
            .or_else(|| self.models.iter().find(|model| model.get("id").and_then(Value::as_str) == self.model.as_deref()))
            .and_then(|model| model.get("levels").cloned()).unwrap_or_else(|| {
                let mut all = self.models.iter().filter_map(|model| model.get("levels").and_then(Value::as_array)).flatten().filter_map(Value::as_str).map(str::to_string).collect::<Vec<_>>();
                all.sort(); all.dedup(); json!(all)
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
    client: Arc<RpcClient>,
    state: Arc<Mutex<State>>,
    requests: Arc<Mutex<HashMap<String, (Value, RequestKind)>>>,
    events: UnboundedSender<HarnessEvent>,
    cwd: PathBuf,
    home: PathBuf,
    file: Arc<Mutex<Option<PathBuf>>>,
    detached: bool,
    disposed: Arc<std::sync::atomic::AtomicBool>,
}
impl CodexChat {
    fn detached(events: UnboundedSender<HarnessEvent>) -> Self {
        Self { client: RpcClient::detached(), state: Arc::new(Mutex::new(State::default())), requests: Default::default(), events, cwd: PathBuf::new(), home: PathBuf::new(), file: Default::default(), detached: true, disposed: Arc::new(std::sync::atomic::AtomicBool::new(true)) }
    }
    fn thread(&self) -> String { self.state.lock().map(|state| state.thread.clone()).unwrap_or_default() }
    fn call(&self, method: &'static str, fields: Value, on_error: bool) {
        let client = Arc::clone(&self.client); let id = self.thread(); let events = self.events.clone();
        tokio::spawn(async move {
            if id.is_empty() { return; }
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
    fn native_id(&self) -> String { self.thread() }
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
        if self.detached { return; }
        let (_id, model, effort) = self.state.lock().map(|state| (state.thread.clone(), state.model.clone(), state.effort.clone())).unwrap_or_default();
        let mut fields = json!({ "input": [{ "type": "text", "text": text, "text_elements": [] }] });
        if let Some(model) = model { fields["model"] = json!(model); }
        if let Some(effort) = effort { fields["effort"] = json!(effort); }
        self.call("turn/start", fields, true);
    }
    fn stop(&self) {
        let (id, turn, running) = self.state.lock().map(|state| (state.thread.clone(), state.turn.clone(), state.running)).unwrap_or_default();
        if let Ok(mut state) = self.state.lock() { state.queue.clear(); }
        let _ = self.events.send(HarnessEvent::Queue { steering: Vec::new(), follow_up: Vec::new() });
        let client = Arc::clone(&self.client); let events = self.events.clone();
        tokio::spawn(async move {
            if id.is_empty() { return; }
            if let Ok(list) = client.call("thread/queue/list", json!({ "threadId": id })).await {
                for old in list.get("data").and_then(Value::as_array).into_iter().flatten().filter_map(|entry| entry.get("id").and_then(Value::as_str)) {
                    let _ = client.call("thread/queue/delete", json!({ "threadId": id, "queuedSubmissionId": old })).await;
                }
            }
            if let Some(turn) = turn { let _ = client.call("turn/interrupt", json!({ "threadId": id, "turnId": turn })).await; }
            if !running { let _ = events.send(HarnessEvent::Settled); }
        });
    }
    fn steer(&self, text: String) -> bool {
        let turn = self.state.lock().ok().and_then(|state| state.turn.clone());
        let Some(expected) = turn else { return false; };
        self.call("turn/steer", json!({ "expectedTurnId": expected, "input": [{ "type": "text", "text": text, "text_elements": [] }] }), true);
        true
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
        if let Some(level) = patch.get("thinkingLevel").and_then(Value::as_str) {
            let valid = self.state.lock().map(|state| state.config().get("thinkingLevels").and_then(Value::as_array).is_some_and(|levels| levels.iter().any(|candidate| candidate == level))).unwrap_or(false);
            if !valid { return false; }
            if let Ok(mut state) = self.state.lock() { state.effort = Some(level.to_string()); }
        }
        if let Some(model) = patch.get("model").and_then(Value::as_str) {
            if !self.state.lock().map(|state| state.models.is_empty() || state.models.iter().any(|entry| entry.get("key").and_then(Value::as_str) == Some(model))).unwrap_or(false) { return false; }
            if let Ok(mut state) = self.state.lock() { state.model = Some(model.to_string()); }
            self.call("thread/settings/update", json!({ "model": model }), true);
        }
        if let Some(mode) = patch.get("permissionMode").and_then(Value::as_str) {
            let Some((approval, _, sandbox)) = policy(mode) else { return false; };
            if let Ok(mut state) = self.state.lock() { state.mode = mode.to_string(); }
            self.call("thread/settings/update", json!({ "approvalPolicy": approval, "sandboxPolicy": sandbox }), true);
        }
        self.send_config(); true
    }
    fn prompt_with_images(&self, text: String, _source: Option<&'static str>, images: Vec<Value>) {
        if self.detached { return }
        let (_id, model, effort) = self.state.lock().map(|state| (state.thread.clone(), state.model.clone(), state.effort.clone())).unwrap_or_default();
        let input = user_input(text, &images);
        let mut fields = json!({ "input": input });
        if let Some(model) = model { fields["model"] = json!(model) }
        if let Some(effort) = effort { fields["effort"] = json!(effort) }
        self.call("turn/start", fields, true);
    }
    fn steer_with_images(&self, text: String, images: Vec<Value>) -> bool {
        let expected = self.state.lock().ok().and_then(|state| state.turn.clone());
        let Some(expected) = expected else { return false };

        let input = user_input(text, &images);
        self.call("turn/steer", json!({ "expectedTurnId": expected, "input": input }), true);
        true
    }
    fn follow_up_with_images(&self, text: String, images: Vec<Value>) -> bool {

        let input = user_input(text, &images);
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
        let (tokens, window) = self.state.lock().ok()?.context?;
        Some(json!({ "tokens": tokens, "window": window, "percent": tokens as f64 / window as f64 * 100.0 }))
    }
    fn raw_tool_names(&self) -> bool { true }
    fn dispose(&self) {
        self.disposed.store(true, std::sync::atomic::Ordering::SeqCst);
        self.client.kill();
    }
}

fn qid_from_request(id: &str) -> String {
    id.split_once(':').map(|(_, qid)| qid).unwrap_or(id).to_string()
}

async fn refresh_queue(client: &Arc<RpcClient>, state: &Arc<Mutex<State>>, events: &UnboundedSender<HarnessEvent>, id: &str) {
    let Ok(list) = client.call("thread/queue/list", json!({ "threadId": id })).await else { return; };
    let queue = list.get("data").and_then(Value::as_array).into_iter().flatten().map(|entry| entry.get("input").and_then(Value::as_array).into_iter().flatten().filter_map(|input| input.get("text").and_then(Value::as_str)).filter(|text| !text.is_empty()).collect::<Vec<_>>().join("\n")).collect::<Vec<_>>();
    if let Ok(mut state) = state.lock() { state.queue = queue.clone(); }
    let _ = events.send(HarnessEvent::Queue { steering: Vec::new(), follow_up: queue });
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

/// Event fold: accumulated draft state is protected only around synchronous extraction. No lock
/// is held across an RPC `.await`; queue refresh is scheduled after that state guard is released.
fn fold_notification(method: &str, params: &Value, state: &Arc<Mutex<State>>, events: &UnboundedSender<HarnessEvent>) -> bool {
    let mut folded = Vec::new();
    if let Ok(mut state) = state.lock() {
        let state = &mut *state;
        match method {
            "turn/started" => {
                let incoming = params.get("turn").and_then(|turn| turn.get("id")).and_then(Value::as_str).map(str::to_string).or_else(|| state.turn.clone());
                if incoming.is_some() && !state.settled_turns.contains(incoming.as_deref().unwrap_or("")) {
                    if !state.running { folded.push(HarnessEvent::Busy); }
                    state.running = true;
                }
                state.turn = incoming;
            }
            "turn/completed" => {
                let turn = params.get("turn").unwrap_or(&Value::Null);
                let id = string_field(turn.get("id"));
                if state.settled_turns.contains(&id) { return false; }
                if id.is_empty() || state.turn.as_ref().is_none_or(|current| current == &id) {
                    state.running = false;
                    state.turn = None;
                    state.drafts.clear();
                }
                let status = turn.get("status").and_then(Value::as_str);
                match status {
                    Some("failed") => folded.push(HarnessEvent::Notice { level: NoticeLevel::Error, text: { let message = string_field(turn.get("error").and_then(|error| error.get("message"))); if message.is_empty() { "Codex failed the run".to_string() } else { message } } }),
                    Some("interrupted") => folded.push(HarnessEvent::Notice { level: NoticeLevel::Info, text: "Run stopped".to_string() }),
                    _ => {}
                }
                if !id.is_empty() { state.settled_turns.insert(id); }
                let usage = state.usage.get_or_insert_with(State::usage);
                usage["turns"] = json!(usage.get("turns").and_then(Value::as_u64).unwrap_or(0) + 1);
                folded.push(HarnessEvent::Settled);
            }
            "item/started" => {
                let item = params.get("item").unwrap_or(&Value::Null);
                let id = string_field(item.get("id"));
                match item.get("type").and_then(Value::as_str) {
                    Some("userMessage") => {
                        let content = item.get("content").and_then(Value::as_array).cloned().unwrap_or_default();
                        let text = content.iter().filter_map(|row| row.get("text").and_then(Value::as_str)).filter(|row| !row.is_empty()).collect::<Vec<_>>().join("\n");
                        let images = content.iter().filter(|row| matches!(row.get("type").and_then(Value::as_str), Some("image" | "localImage"))).count();
                        if !state.running { state.running = true; folded.push(HarnessEvent::Busy); }
                        folded.push(HarnessEvent::UserMessage { text, image_count: (images > 0).then_some(images as u32), images: Vec::new(), source: None, interjected: false });
                    }
                    Some("reasoning" | "agentMessage") if !id.is_empty() => { state.drafts.insert(id, Default::default()); }
                    Some("commandExecution") if !id.is_empty() => folded.push(HarnessEvent::ToolStart { tool_call_id: id, name: "shell".to_string(), args: json!({ "command": crate::codex_transcript::shell_command(&string_field(item.get("command"))), "cwd": string_field(item.get("cwd")) }) }),
                    Some("fileChange") if !id.is_empty() => folded.push(HarnessEvent::ToolStart { tool_call_id: id, name: "apply_patch".to_string(), args: json!({ "files": item.get("changes").and_then(Value::as_array).into_iter().flatten().filter_map(|change| change.get("path").and_then(Value::as_str)).collect::<Vec<_>>() }) }),
                    Some("mcpToolCall") if !id.is_empty() => folded.push(HarnessEvent::ToolStart { tool_call_id: id, name: mcp_name(item), args: item.get("arguments").cloned().unwrap_or_else(|| json!({})) }),
                    Some("dynamicToolCall") if !id.is_empty() => folded.push(HarnessEvent::ToolStart { tool_call_id: id, name: { let name = string_field(item.get("tool")); if name.is_empty() { "tool".to_string() } else { name } }, args: item.get("arguments").cloned().unwrap_or_else(|| json!({})) }),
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
                        folded.push(HarnessEvent::ToolEnd { tool_call_id: id, output: string_field(item.get("aggregatedOutput")), is_error: matches!(status.as_str(), "failed" | "declined") || code.is_some_and(|code| code != 0), details: Some(json!({ "exit": code })) });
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
            "item/commandExecution/outputDelta" => folded.push(HarnessEvent::ToolUpdate { tool_call_id: string_field(params.get("itemId")), output: string_field(params.get("delta")), details: None }),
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
                if window > 0 && tokens > 0 { state.context = Some((tokens, window)); }
            }
            "thread/name/updated" => { let title = string_field(params.get("threadName")); if !title.is_empty() { state.title = Some(title.clone()); folded.push(HarnessEvent::Title { title }); } }
            "error" => folded.push(HarnessEvent::Notice { level: if params.get("willRetry").and_then(Value::as_bool) == Some(true) { NoticeLevel::Warning } else { NoticeLevel::Error }, text: { let message = string_field(params.get("error").and_then(|error| error.get("message"))); if message.is_empty() { "Codex reported an error".to_string() } else { message } } }),
            "configWarning" => { let text = string_field(params.get("summary")); if !text.is_empty() { folded.push(HarnessEvent::Notice { level: NoticeLevel::Warning, text }); } }
            "serverRequest/resolved" => folded.push(HarnessEvent::RequestCancelled { request_id: params.get("requestId").map(|id| if id.is_string() { string_field(Some(id)) } else { id.to_string() }).unwrap_or_default() }),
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

/// Metadata calls use one child rather than spawning a fresh app-server per listing refresh.
/// The guarded adapter lock is released before every blocking RPC.
struct Probe { client: Arc<RpcClient>, used: i64 }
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

fn native_rollout_rows(sessions_dir: &Path, limit: usize) -> Vec<SessionRow> {
    let mut rows = crate::codex_transcript::numeric_paths(sessions_dir).into_iter().filter_map(|file| {
        let stamp = file.metadata().and_then(|metadata| metadata.modified()).ok().and_then(|time| time.duration_since(UNIX_EPOCH).ok()).map(|time| time.as_millis() as i64);
        let meta = crate::codex_transcript::read_rollout_metadata(&file)?;
        Some((stamp, meta, file))
    }).collect::<Vec<_>>();
    rows.sort_by(|(stamp, _, _), (other, _, _)| other.cmp(stamp));
    rows.truncate(limit);
    rows.into_iter().map(|(stamp, meta, file)| {
        let title = first_prompt_title(&file).unwrap_or_else(|| "Codex session".to_string());
        SessionRow { native_id: meta.id, title, cwd: meta.cwd.map(|path| path.to_string_lossy().to_string()), updated_at: stamp.or(meta.at) }
    }).collect()
}

fn first_prompt_title(path: &Path) -> Option<String> {
    let text = crate::codex_transcript::read_rollout_text(path)?;
    let items = crate::codex_transcript::items_to_chat_items(&crate::codex_transcript::rollout_items(&crate::codex_transcript::parse_rollout(&text)));
    items.iter().find_map(|item| {
        if item.get("kind").and_then(Value::as_str) != Some("user") { return None }
        let title = one_line(item.get("text").and_then(Value::as_str).unwrap_or(""));
        (!title.is_empty()).then_some(title)
    })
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
}
impl Default for CodexAdapter { fn default() -> Self { Self::new() } }
impl CodexAdapter {
    pub fn new() -> Self {
        let home = std::env::var("HOME").map(PathBuf::from).unwrap_or_else(|_| PathBuf::from("."));
        let program = std::env::var("CODEX_BIN").ok().filter(|bin| !bin.is_empty()).unwrap_or_else(|| "codex".to_string());
        Self { id: "codex".to_string(), display_name: "Codex".to_string(), program, args: vec!["app-server".to_string()], env: Default::default(), home, probe: Default::default(), catalog: Default::default(), files: Default::default(), probe_idle: Duration::from_secs(120), limits_cache: Default::default() }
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
    fn probe_connection(&self) -> Arc<RpcClient> {
        // Never drop the adapter's cached process while its guard is held.
        let cached = self.probe.lock().ok().and_then(|probe| probe.as_ref().map(|probe| Arc::clone(&probe.client)));
        if let Some(client) = cached { return client; }
        let Ok((client, mut incoming)) = RpcClient::spawn_with_env(&self.program, &self.args, &self.home, &crate::launch::child_env(&self.env.0)) else {
            return RpcClient::detached();
        };
        let respond = Arc::clone(&client);
        tokio::spawn(async move {
            while let Some(frame) = incoming.recv().await {
                if let In::Request { id, method, .. } = frame {
                    if method == "currentTime/read" { respond.respond(&id, json!({ "currentTimeAt": now_seconds() })); }
                    else { respond.refuse(&id, &method); }
                }
            }
        });
        {
            let initialized = client.call("initialize", json!({ "clientInfo": { "name": "awui", "title": "awui", "version": env!("CARGO_PKG_VERSION") }, "capabilities": { "experimentalApi": true } }));
            crate::jsonrpc::block_on(initialized).ok();
        }
        let mut holder = self.probe.lock().map_err(|_| "the probe state is poisoned");
        if let Ok(ref mut holder) = holder && holder.is_none() {
            **holder = Some(Probe { client: Arc::clone(&client), used: now_ms() });
            let shared = Arc::clone(&self.probe);
            let watched = Arc::clone(&client);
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
        client
    }
    fn probe_call(&self, method: &str, params: Value) -> Result<Value, String> {
        let client = self.probe_connection();
        // Synchronous listings and chat opens also come in on ordinary Tokio workers. The scoped
        // wait keeps that worker available to the child reader and holds no adapter lock during I/O.
        let result = crate::jsonrpc::block_on(tokio::time::timeout(Duration::from_secs(20), client.call(method, params)))
            .map_err(|_| format!("codex did not answer {method}"))?.map_err(|error| error.to_string());
        if let Ok(mut probe) = self.probe.lock() { if let Some(probe) = probe.as_mut() { probe.used = now_ms(); } }

        result
    }
    fn catalog(&self) -> Option<Catalog> {
        if let Some(catalog) = self.catalog.lock().ok()?.clone().filter(|catalog| now_ms() - catalog.at < MODEL_CACHE.as_millis() as i64) { return Some(catalog); }
        let raw = self.probe_call("model/list", json!({ "includeHidden": false })).ok()?;
        let models = raw.get("data").and_then(Value::as_array).into_iter().flatten().filter_map(model_info).collect::<Vec<_>>();
        let config = self.probe_call("config/read", json!({})).ok();
        let effective = config.as_ref().and_then(|config| config.get("config")).unwrap_or(&Value::Null);
        let configured = string_field(effective.get("model"));
        let default_model = raw.get("data").and_then(Value::as_array).into_iter().flatten().find(|model| model.get("isDefault").and_then(Value::as_bool) == Some(true)).and_then(|model| model.get("model").or_else(|| model.get("id")).and_then(Value::as_str)).map(str::to_string).or_else(|| models.first().and_then(|model| model.get("key").and_then(Value::as_str).map(str::to_string))).unwrap_or_default();
        let chosen = if !configured.is_empty() && models.iter().any(|model| model.get("key").and_then(Value::as_str) == Some(&configured)) { configured.clone() } else { default_model };
        let catalog = Catalog { models, configured, default_model: chosen, default_effort: effective.get("model_reasoning_effort").and_then(Value::as_str).map(str::to_string), at: now_ms() };
        if let Ok(mut held) = self.catalog.lock() { *held = Some(catalog.clone()); }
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
        if let (Some(url), Some(token)) = (value("AWUI_RENDER_URL"), value("AWUI_RENDER_TOKEN")) {
            let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../extensions/render-html-mcp.mjs").to_string_lossy().to_string();
            let node = std::env::var("NODE").unwrap_or_else(|_| "node".to_string());
            for (key, value) in [("command".to_string(), json!(node)), ("args".to_string(), json!([script])), ("env.AWUI_RENDER_URL".to_string(), json!(url)), ("env.AWUI_RENDER_TOKEN".to_string(), json!(token))] {
                args.extend(["-c".to_string(), format!("mcp_servers.awui.{key}={value}")]);
            }
        }
        // The orchestration tools reach the chat through the `awui mcp` stdio bridge, the one transport every harness shares.
        if let Some(tools) = crate::tool_launch::Tools::from_env(options.tool_env.as_deref().unwrap_or_default()) {
            args.extend(crate::tool_launch::codex_args(Some(&tools), &crate::tool_launch::awui_program()));
        }
        args
    }
    fn open_spawn(&self, resume: Option<&str>, cwd: &Path, options: &OpenChat, client: Arc<RpcClient>, events: UnboundedSender<HarnessEvent>, mut incoming: tokio::sync::mpsc::UnboundedReceiver<In>, catalog: Option<Catalog>) -> CodexChat {
        let state = Arc::new(Mutex::new(State { thread: resume.unwrap_or("").to_string(), models: catalog.as_ref().map(|catalog| catalog.models.clone()).unwrap_or_default(), configured_default: catalog.as_ref().map(|catalog| catalog.default_model.clone()), mode: if options.read_only { "read-only".to_string() } else { "auto".to_string() }, usage: Some(State::usage()), ..State::default() }));
        let requests: Arc<Mutex<HashMap<String, (Value, RequestKind)>>> = Default::default();
        let event_state = Arc::clone(&state); let event_requests = Arc::clone(&requests); let event_client = Arc::clone(&client); let event_sink = events.clone();
        tokio::spawn(async move {
            while let Some(frame) = incoming.recv().await {
                match frame {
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
        let on_close = events.clone();
        let intentional_close = Arc::clone(&disposed);
        client.on_exit(Arc::new(move || {
            if !intentional_close.load(std::sync::atomic::Ordering::SeqCst) { let _ = on_close.send(HarnessEvent::Fatal { message: "codex stopped unexpectedly".to_string() }); }
        }));
        let chatter = CodexChat { client: Arc::clone(&client), state: Arc::clone(&state), requests, events: events.clone(), cwd: cwd.to_path_buf(), home: self.agent_home(), file, detached: false, disposed };
        let resume_owned = resume.map(str::to_string);
        let cwd_owned = cwd.to_path_buf();
        let options_owned = options.clone();
        let agent_home = self.agent_home();
        tokio::spawn(async move {
            let result = async {
                client.call("initialize", json!({ "clientInfo": { "name": "awui", "title": "awui", "version": env!("CARGO_PKG_VERSION") }, "capabilities": { "experimentalApi": true } })).await?;
                let developer = options_owned.tool_env.as_ref().is_some_and(|env| env.iter().any(|(name, _)| name == "AWUI_ORCH_TOKEN")).then(crate::pi::orchestration_instructions);
                let (method, params) = if let Some(resume) = resume_owned.as_deref() { ("thread/resume", json!({ "threadId": resume, "cwd": cwd_owned, "developerInstructions": developer })) }
                else {
                    let (approval, sandbox, _) = policy(if options_owned.read_only { "read-only" } else { "auto" }).expect("built-in policy");
                    let model = catalog.as_ref().filter(|catalog| !catalog.configured.is_empty() && !catalog.models.iter().any(|model| model.get("key").and_then(Value::as_str) == Some(&catalog.configured))).map(|catalog| catalog.default_model.clone());
                    ("thread/start", json!({ "cwd": cwd_owned, "approvalPolicy": approval, "sandbox": sandbox, "model": model, "developerInstructions": developer }))
                };
                let result = tokio::time::timeout(READY_TIMEOUT, client.call(method, params)).await.map_err(|_| format!("codex did not answer {method}"))??;
                let thread = result.get("thread").unwrap_or(&Value::Null);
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
                    (state.model.clone(), state.title.clone(), state.config())
                };
                if let (Some(current), Some(original)) = (&model, result.get("model").and_then(Value::as_str)) {
                    if current != original { let _ = client.call("thread/settings/update", json!({ "threadId": id, "model": current })).await; }
                }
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
                Ok::<(), String>(())
            }.await;
            if let Err(error) = result { let _ = events.send(HarnessEvent::Notice { level: NoticeLevel::Error, text: format!("Codex did not start: {error}") }); }
        });
        chatter
    }
}
impl Drop for CodexAdapter { fn drop(&mut self) { if let Ok(probe) = self.probe.lock() { probe.as_ref().map(|probe| probe.client.kill()); } } }

impl Adapter for CodexAdapter {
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
            let mut child = std::process::Command::new(&self.program).arg("--version").current_dir(&self.home)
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
        status
    }
    fn capabilities(&self) -> Capabilities {
        let supports_html_render = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../extensions/render-html-mcp.mjs").is_file();
        Capabilities { supports_steer: true, supports_follow_up: true, supports_thinking_level: true, supports_compact: true, supports_extensions: false, supports_interactive_requests: true, supports_rename: true, supports_model_selection: true, supports_fork: true, supports_branches: false, supports_read_only_open: true, read_only_harness: false, supports_account_selection: false, supports_handoff: false, supports_rewind: false, supports_html_render, supports_queue_edit: true, supports_permission_mode: true, supports_thinking_default: false, supports_agent_selection: false, supports_resume_command: true, supports_project_folders: true, web_only: false, jobs_survive_restart: false }
    }
    fn recent_sessions(&self, roots: &[PathBuf], limit: usize) -> Vec<SessionRow> {
        let Ok(listed) = self.probe_call("thread/list", json!({ "limit": limit, "sortKey": "updated_at" })) else { return Vec::new(); };
        listed.get("data").and_then(Value::as_array).into_iter().flatten().filter_map(|thread| {
            let native_id = string_field(thread.get("id")); if native_id.is_empty() { return None; }
            let cwd = thread.get("cwd").and_then(Value::as_str).map(str::to_string).or_else(|| thread.get("environments").and_then(Value::as_array).into_iter().flatten().find_map(|environment| environment.get("cwd").and_then(Value::as_str).map(str::to_string)))?;
            if !roots.is_empty() && !roots.iter().any(|root| Path::new(&cwd).starts_with(root)) { return None; }
            let title = one_line(thread.get("name").and_then(Value::as_str).filter(|name| !name.is_empty()).or_else(|| thread.get("preview").and_then(Value::as_str)).unwrap_or("Untitled"));
            let at = thread.get("updatedAt").or_else(|| thread.get("recencyAt")).or_else(|| thread.get("createdAt")).and_then(Value::as_i64).map(|at| at * 1000);
            Some(SessionRow { native_id, title, cwd: Some(cwd), updated_at: at })
        }).collect()
    }
    fn history(&self, cwd: &Path, native_id: &str) -> Vec<Value> {
        self.session_file(native_id).and_then(|file| crate::codex_transcript::read_rollout(&file, cwd)).map(|(_, history, _)| history).unwrap_or_default()
    }
    fn native_usage_sessions(&self, roots: &[PathBuf], limit: usize) -> Vec<SessionRow> {
        let mut rows = native_rollout_rows(&self.agent_home().join("sessions"), limit);
        if !roots.is_empty() { rows.retain(|row| row.cwd.as_ref().is_some_and(|cwd| roots.iter().any(|root| Path::new(cwd).starts_with(root)))) }
        // Ordinary rollouts contain prompts and need no metadata child for a usage report.
        if rows.iter().any(|row| row.title != "Codex session") { rows.truncate(limit); return rows }
        if rows.is_empty() { self.recent_sessions(roots, limit) } else { rows.truncate(limit); rows }
    }
    fn native_usage(&self, cwd: &Path, native_id: &str) -> Vec<crate::types::UsageEntry> {
        self.session_file(native_id).and_then(|file| crate::codex_transcript::read_rollout(&file, cwd)).map(|(_, _, usage)| usage).unwrap_or_default()
    }
    fn resume_command(&self, cwd: &Path, native_id: &str) -> Option<Vec<String>> {
        let file = self.session_file(native_id)?;
        crate::codex_transcript::read_rollout(&file, cwd)?;
        Some(vec!["codex".to_string(), "resume".to_string(), native_id.to_string()])
    }
    fn usage_limits(&self) -> Option<Value> {
        if let Some((_, account)) = self.limits_cache.lock().ok()?.clone().filter(|(at, _)| now_ms() - *at < USAGE_CACHE_MS) { return Some(account) }
        let snapshot = self.probe_call("account/rateLimits/read", json!({})).ok().and_then(|answer| answer.get("rateLimits").cloned())?;
        let account = rate_limits_account(&snapshot);
        if let Ok(mut held) = self.limits_cache.lock() { *held = Some((now_ms(), account.clone())); }
        Some(account)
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
        let Ok((client, incoming)) = RpcClient::spawn_with_env(&self.program, &self.launch_args(&options), cwd, &child_env(&self.env, &options)) else {
            let _ = events.send(HarnessEvent::Notice { level: NoticeLevel::Error, text: "codex could not start the app-server child".to_string() });
            return (Box::new(CodexChat::detached(events)), rx);
        };
        let chat = self.open_spawn(resume, cwd, &options, client, events, incoming, catalog);
        (Box::new(chat), rx)
    }
}

#[cfg(test)]
impl CodexAdapter {
    fn fixture(home: &Path, state: &Path) -> Self {
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/fake-codex.mjs");
        let codex_home = home.join(".codex");
        Self { id: "codex".to_string(), display_name: "Codex".to_string(), program: "node".to_string(), args: vec![fixture.to_string_lossy().to_string(), "app-server".to_string()], env: awui_core::user_config::EnvMap(vec![("CODEX_HOME".to_string(), codex_home.to_string_lossy().to_string()), ("FAKE_CODEX_HOME".to_string(), codex_home.to_string_lossy().to_string()), ("FAKE_CODEX_STATE".to_string(), state.to_string_lossy().to_string())]), home: home.to_path_buf(), probe: Default::default(), catalog: Default::default(), files: Default::default(), probe_idle: Duration::from_secs(120), limits_cache: Default::default() }
    }
}

fn one_line(text: &str) -> String { text.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(100).collect() }
fn child_env(own: &awui_core::user_config::EnvMap, options: &OpenChat) -> Vec<(String, String)> {
    // This is a fresh client, not a continuation of the enclosing agent's thread or sandbox.
    let mut env = crate::launch::child_env(&own.0);
    env.retain(|(name, _)| !matches!(name.as_str(), "CODEX_THREAD_ID" | "CODEX_SANDBOX" | "CODEX_SANDBOX_NETWORK_DISABLED"));
    if let Some((_, originator)) = env.iter_mut().find(|(name, _)| name == "CODEX_INTERNAL_ORIGINATOR_OVERRIDE") { *originator = "awui".to_string() } else { env.push(("CODEX_INTERNAL_ORIGINATOR_OVERRIDE".to_string(), "awui".to_string())) }
    for (name, value) in options.tool_env.clone().unwrap_or_default() {
        if !matches!(name.as_str(), "AWUI_RENDER_URL" | "AWUI_RENDER_TOKEN" | "AWUI_ORCH_URL" | "AWUI_ORCH_TOKEN" | "AWUI_ORCH_TOOLS_FILE") { continue; }
        if let Some(existing) = env.iter_mut().find(|(key, _)| key == &name) { existing.1 = value; } else { env.push((name, value)); }
    }
    env
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert_eq!(adapter.recent_sessions(&[fixture.project()], 10).len(), 2);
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
        chat.rename("a native title");
        chat.send_with_images("look at this", vec![json!({"mimeType":"image/png","data":"aGk="})]);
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
}
