//! One live chat as the server keeps it (`src/server/chats/chat.ts`): the items a
//! client draws, the event log every stream replays from, and the status of the
//! run. It draws what the adapter states and nothing else.
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};
use tokio::sync::broadcast;

use awui_core::workspaces::WorkspaceInfo;

use crate::fake::{FAKE_MODEL, FakeAdapter, FakeChat};
use crate::types::{Capabilities, HarnessEvent, StepUsage};

/// The event log's capacity: how far behind a reconnecting client may fall.
const LOG_CAPACITY: usize = 4096;
/// Subscribers are dropped when they fall this far behind; they then take a snapshot.
const BROADCAST_CAPACITY: usize = 1024;

/// One log entry a stream sends as `id: <n>\nevent: chat\ndata: <json>`.
#[derive(Debug, Clone)]
pub struct Frame {
    pub id: u64,
    pub event: Value,
}

impl Frame {
    /// The event as the stream's `data:` line sends it.
    pub fn data(&self) -> String {
        serde_json::to_string(&self.event).unwrap_or_else(|_| "{}".to_string())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Idle,
    Running,
    Error,
    Disposed,
}

impl Status {
    pub fn as_str(self) -> &'static str {
        match self {
            Status::Idle => "idle",
            Status::Running => "running",
            Status::Error => "error",
            Status::Disposed => "disposed",
        }
    }
}

#[derive(Debug)]
struct State {
    status: Status,
    items: Vec<Value>,
    session_id: Option<String>,
    title: String,
    run_started_at: Option<i64>,
    next_item: u64,
    stream_item: Option<usize>,
    pending: Vec<Value>,
    usage: Option<Value>,
    disposed_reason: Option<String>,
}

#[derive(Debug)]
struct Log {
    frames: std::collections::VecDeque<Frame>,
    next: u64,
}

/// One conversation with an adapter's session.
#[derive(Debug)]
pub struct Chat {
    pub chat_id: String,
    pub harness_id: String,
    pub workspace: WorkspaceInfo,
    capabilities: Capabilities,
    live: FakeChat,
    state: Mutex<State>,
    log: Mutex<Log>,
    tx: broadcast::Sender<Frame>,
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// A new item id: the chat's name plus a counter, unique inside the log.
fn item_id(chat_id: &str, counter: u64) -> String {
    format!("{chat_id}-i{counter}")
}

impl Chat {
    pub fn status(&self) -> Status {
        self.state
            .lock()
            .map(|state| state.status)
            .unwrap_or(Status::Idle)
    }

    pub fn session_id(&self) -> Option<String> {
        self.state
            .lock()
            .ok()
            .and_then(|state| state.session_id.clone())
    }

    pub fn title(&self) -> String {
        self.state
            .lock()
            .map(|state| state.title.clone())
            .unwrap_or_default()
    }

    pub fn has_session(&self, native_id: &str) -> bool {
        self.session_id()
            .is_some_and(|id| id == format!("{}:{native_id}", self.harness_id))
    }

    /// Accept a prompt: it returns once accepted, the run streams as events.
    pub fn send(&self, text: &str) {
        self.send_as(text, None);
    }

    /// A prompt the person did not type here (an owner released a guest's message).
    pub fn send_as(&self, text: &str, source: Option<&'static str>) {
        if let Ok(mut state) = self.state.lock() {
            if state.status == Status::Disposed {
                return;
            }
            if state.title.is_empty() {
                state.title = text
                    .lines()
                    .next()
                    .unwrap_or("")
                    .chars()
                    .take(80)
                    .collect::<String>();
            }
            state.status = Status::Running;
            state.run_started_at = Some(now_ms());
        }
        let title = self.title();
        let session_id = self.session_id();
        self.publish(json!({ "type": "status", "status": "running", "runStartedAt": now_ms() }));
        self.publish(json!({ "type": "title", "title": title, "sessionId": session_id }));
        self.live.prompt(text.to_string(), source);
    }

    /// Abort the run: the scripted answer stops and the chat settles.
    pub fn abort(&self) {
        if let Ok(mut state) = self.state.lock()
            && state.status == Status::Running
        {
            state.status = Status::Idle;
            state.run_started_at = None;
            state.stream_item = None;
        }
        self.publish(json!({ "type": "status", "status": "idle", "runStartedAt": null }));
    }

    pub fn dispose(&self, reason: &str) {
        if let Ok(mut state) = self.state.lock() {
            state.status = Status::Disposed;
            state.disposed_reason = Some(reason.to_string());
            state.run_started_at = None;
        }
        self.publish(json!({ "type": "disposed", "reason": reason }));
    }

    /// Every log entry after `last` (all of them when it is unknown), then the live stream.
    pub fn subscribe(&self, last: Option<u64>) -> (Vec<Frame>, broadcast::Receiver<Frame>) {
        let replay = {
            let log = self.log.lock().ok();
            match (log, last) {
                (Some(log), Some(last)) => log
                    .frames
                    .iter()
                    .filter(|frame| frame.id > last)
                    .cloned()
                    .collect(),
                (Some(log), None) => log.frames.iter().cloned().collect(),
                (None, _) => Vec::new(),
            }
        };
        (replay, self.tx.subscribe())
    }

    /// A chat's items as they are now (a fork seeds a new session with them).
    pub fn items(&self) -> Vec<Value> {
        self.state
            .lock()
            .map(|state| state.items.clone())
            .unwrap_or_default()
    }

    /// Fill a new chat with a previous transcript: the fork's session starts where
    /// the old one was at that turn, never with its abandoned branch.
    pub fn seed(&self, items: Vec<Value>) {
        if let Ok(mut state) = self.state.lock() {
            state.next_item = items.len() as u64;
            state.title = items
                .iter()
                .rev()
                .find(|item| item.get("kind").and_then(|k| k.as_str()) == Some("user"))
                .and_then(|item| item.get("text").and_then(|t| t.as_str()))
                .map(|text| {
                    text.lines()
                        .next()
                        .unwrap_or("")
                        .chars()
                        .take(80)
                        .collect::<String>()
                })
                .unwrap_or_default();
            state.items = items;
        }
    }

    fn publish(&self, event: Value) {
        let frame = {
            let Ok(mut log) = self.log.lock() else { return };
            log.next += 1;
            let frame = Frame {
                id: log.next,
                event,
            };
            log.frames.push_back(frame.clone());
            while log.frames.len() > LOG_CAPACITY {
                log.frames.pop_front();
            }
            frame
        };
        let _ = self.tx.send(frame);
    }

    fn push_item(&self, item: Value) -> usize {
        if let Ok(mut state) = self.state.lock() {
            state.items.push(item);
            return state.items.len() - 1;
        }
        0
    }

    fn edit_item(&self, at: usize, edit: impl FnOnce(&mut Value)) -> Option<Value> {
        let Ok(mut state) = self.state.lock() else {
            return None;
        };
        let item = state.items.get_mut(at)?;
        edit(item);
        Some(item.clone())
    }

    /// Take one event from the adapter into the items and the log.
    fn apply(&self, event: HarnessEvent) {
        let chat_id = self.chat_id.clone();
        match event {
            HarnessEvent::UserMessage {
                text,
                image_count,
                source,
            } => {
                let id = {
                    let Ok(mut state) = self.state.lock() else {
                        return;
                    };
                    state.next_item += 1;
                    item_id(&chat_id, state.next_item)
                };
                let mut item = json!({ "kind": "user", "id": id, "text": text, "at": now_ms() });
                if let Some(count) = image_count {
                    item["imageCount"] = json!(count);
                }
                if let Some(source) = source {
                    item["source"] = json!(source);
                }
                self.push_item(item.clone());
                self.publish(json!({ "type": "item", "item": item }));
            }
            HarnessEvent::AssistantStart { model } => {
                let id = {
                    let Ok(mut state) = self.state.lock() else {
                        return;
                    };
                    state.next_item += 1;
                    item_id(&chat_id, state.next_item)
                };
                let mut item = json!({ "kind": "assistant", "id": id, "text": "", "thinking": "", "streaming": true, "at": now_ms() });
                if let Some(model) = model {
                    item["model"] = json!(model);
                }
                let at = self.push_item(item.clone());
                if let Ok(mut state) = self.state.lock() {
                    state.stream_item = Some(at);
                }
                self.publish(json!({ "type": "item", "item": item }));
            }
            HarnessEvent::AssistantDelta { field, delta } => {
                let Some(at) = self.state.lock().ok().and_then(|state| state.stream_item) else {
                    return;
                };
                let Some(item) = self.edit_item(at, |item| {
                    let key = field.as_str();
                    let current = item
                        .get(key)
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    item[key] = json!(format!("{current}{delta}"));
                }) else {
                    return;
                };
                let id = item
                    .get("id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                self.publish(json!({ "type": "delta", "itemId": id, "field": field.as_str(), "append": delta }));
            }
            HarnessEvent::AssistantEnd {
                text,
                thinking,
                error,
                usage,
            } => {
                let Some(at) = self.state.lock().ok().and_then(|state| state.stream_item) else {
                    return;
                };
                let Some(item) = self.edit_item(at, |item| {
                    item["text"] = json!(text);
                    item["thinking"] = json!(thinking);
                    item["streaming"] = json!(false);
                    item["endedAt"] = json!(now_ms());
                    if let Some(error) = &error {
                        item["error"] = json!(error);
                    }
                }) else {
                    return;
                };
                if let Ok(mut state) = self.state.lock() {
                    state.stream_item = None;
                    if let Some(usage) = usage {
                        state.usage = Some(usage_json(usage));
                    }
                }
                self.publish(json!({ "type": "item", "item": item }));
                if let Some(usage) = usage {
                    self.publish(json!({ "type": "usage", "usage": usage_json(usage) }));
                }
            }
            HarnessEvent::ToolStart {
                tool_call_id,
                name,
                args,
            } => {
                let category = tool_category(&name);
                let summary = tool_summary(&args);
                let item = json!({
                    "kind": "tool",
                    "id": tool_call_id,
                    "name": name,
                    "args": serde_json::to_string(&args).unwrap_or_default(),
                    "status": "running",
                    "output": "",
                    "truncated": false,
                    "category": category,
                    "summary": summary,
                    "paths": tool_paths(&args),
                    "at": now_ms(),
                });
                self.push_item(item.clone());
                self.publish(json!({ "type": "item", "item": item }));
            }
            HarnessEvent::ToolUpdate {
                tool_call_id,
                output,
            } => {
                self.update_tool(&tool_call_id, |item| {
                    let current = item
                        .get("output")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    item["output"] = json!(format!("{current}{output}"));
                });
                self.publish(json!({ "type": "delta", "itemId": tool_call_id, "field": "output", "append": output }));
            }
            HarnessEvent::ToolEnd {
                tool_call_id,
                output,
                is_error,
            } => {
                let item = self.update_tool(&tool_call_id, |item| {
                    item["output"] = json!(truncate(&output));
                    item["status"] = json!(if is_error { "error" } else { "done" });
                    item["endedAt"] = json!(now_ms());
                });
                if let Some(item) = item {
                    self.publish(json!({ "type": "item", "item": item }));
                }
            }
            HarnessEvent::Notice { level, text } => {
                let id = {
                    let Ok(mut state) = self.state.lock() else {
                        return;
                    };
                    state.next_item += 1;
                    item_id(&chat_id, state.next_item)
                };
                let item = json!({ "kind": "notice", "id": id, "level": level.as_str(), "text": text, "at": now_ms() });
                self.push_item(item.clone());
                self.publish(json!({ "type": "item", "item": item }));
            }
            HarnessEvent::Title { title } => {
                if let Ok(mut state) = self.state.lock() {
                    state.title = title.clone();
                }
                let session_id = self.session_id();
                self.publish(json!({ "type": "title", "title": title, "sessionId": session_id }));
            }
            HarnessEvent::Session { native_id } => {
                let session_id = format!("{}:{native_id}", self.harness_id);
                if let Ok(mut state) = self.state.lock() {
                    state.session_id = Some(session_id.clone());
                }
                self.publish(
                    json!({ "type": "title", "title": self.title(), "sessionId": session_id }),
                );
            }
            HarnessEvent::Busy => {}
            HarnessEvent::Settled => {
                if let Ok(mut state) = self.state.lock()
                    && state.status != Status::Disposed
                {
                    state.status = Status::Idle;
                    state.run_started_at = None;
                    state.stream_item = None;
                }
                self.publish(json!({ "type": "status", "status": self.status().as_str(), "runStartedAt": null }));
            }
        }
    }

    fn update_tool(&self, tool_call_id: &str, edit: impl FnOnce(&mut Value)) -> Option<Value> {
        let Ok(mut state) = self.state.lock() else {
            return None;
        };
        let at = state.items.iter().position(|item| {
            item.get("kind").and_then(|k| k.as_str()) == Some("tool")
                && item.get("id").and_then(|id| id.as_str()) == Some(tool_call_id)
        })?;
        let item = state.items.get_mut(at)?;
        edit(item);
        Some(item.clone())
    }

    /// The whole chat as `GET /api/chats/:id` answers it.
    pub fn snapshot(&self) -> Value {
        let (status, items, session_id, title, run_started_at, pending, usage) = {
            let Ok(state) = self.state.lock() else {
                return json!({});
            };
            (
                state.status,
                state.items.clone(),
                state.session_id.clone(),
                state.title.clone(),
                state.run_started_at,
                state.pending.clone(),
                state.usage.clone(),
            )
        };
        let last_event_id = self.log.lock().map(|log| log.next).unwrap_or(0);
        let mut snapshot = json!({
            "chatId": self.chat_id,
            "harnessId": self.harness_id,
            "sessionId": session_id,
            "workspace": self.workspace,
            "title": title,
            "status": status.as_str(),
            "runStartedAt": run_started_at,
            "items": items,
            "queue": { "steering": [], "followUp": [] },
            "pending": pending,
            "config": {
                "model": FAKE_MODEL,
                "thinkingLevel": null,
                "models": [],
                "thinkingLevels": [],
            },
            "capabilities": self.capabilities,
            "extensionStatus": {},
            "context": null,
            "usage": usage,
            "todos": [],
            "checkpoints": [],
            "chain": [],
            "chainPaused": null,
            "continueAt": null,
            "viewers": 0,
            "contextHistory": [],
            "generation": 1,
            "lastEventId": last_event_id,
            "limitedAccounts": [],
        });
        if let Some(reason) = self.disposed_reason() {
            snapshot["disposedReason"] = json!(reason);
        }
        snapshot
    }

    fn disposed_reason(&self) -> Option<String> {
        self.state
            .lock()
            .ok()
            .and_then(|state| state.disposed_reason.clone())
    }
}

/// An ISO-8601 timestamp for an overview row.
fn now_iso() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0) as i64;
    let days = secs.div_euclid(86_400);
    let time = secs.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.000Z",
        time / 3600,
        (time % 3600) / 60,
        time % 60
    )
}

fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

fn usage_json(usage: StepUsage) -> Value {
    json!({
        "turns": 1,
        "steps": 1,
        "input": usage.input,
        "cachedInput": usage.cache_read,
        "cacheWrite": usage.cache_write,
        "output": usage.output,
        "cost": null,
        "llmMs": null,
        "ttftMs": null,
        "tokensPerSecond": null,
    })
}

/// Read the fact a harness states and leave the rest alone: a harness output is
/// bounded at head and tail (16 KB).
fn truncate(output: &str) -> String {
    const CAP: usize = 16 * 1024;
    if output.len() <= CAP {
        return output.to_string();
    }
    let head: String = output.chars().take(CAP / 2).collect();
    let tail: String = output
        .chars()
        .rev()
        .take(CAP / 2)
        .collect::<String>()
        .chars()
        .rev()
        .collect();
    format!(
        "{head}\n\n… {len} bytes cut …\n\n{tail}",
        len = output.len() - CAP
    )
}

fn tool_category(name: &str) -> &'static str {
    match name.to_ascii_lowercase().as_str() {
        "read" | "read_file" => "read",
        "edit" | "apply_patch" => "edit",
        "write" | "write_file" => "write",
        "bash" | "shell" | "command" => "command",
        "grep" | "search" | "glob" => "search",
        "webfetch" | "web_search" => "web",
        "task" | "agent" => "agent",
        _ => "other",
    }
}

fn tool_summary(args: &Value) -> String {
    for key in ["path", "file_path", "command", "query", "pattern", "url"] {
        if let Some(value) = args.get(key).and_then(|v| v.as_str()) {
            return value
                .lines()
                .next()
                .unwrap_or("")
                .chars()
                .take(120)
                .collect();
        }
    }
    String::new()
}

fn tool_paths(args: &Value) -> Vec<String> {
    let mut out = Vec::new();
    for key in ["path", "file_path"] {
        if let Some(value) = args.get(key).and_then(|v| v.as_str()) {
            out.push(value.to_string());
        }
    }
    out
}

/// The chats this process keeps, one live chat per native session, and the
/// metadata-only overview stream every tab shares (no transcripts in it).
#[derive(Debug)]
pub struct Chats {
    by_id: Mutex<Vec<Arc<Chat>>>,
    overview: broadcast::Sender<Frame>,
    overview_log: Mutex<Vec<Frame>>,
    overview_next: Mutex<u64>,
}

impl Default for Chats {
    fn default() -> Self {
        Self::new()
    }
}

/// How many overview entries a reconnecting client may replay.
const OVERVIEW_LOG: usize = 500;

impl Chats {
    pub fn new() -> Self {
        let (overview, _) = broadcast::channel(BROADCAST_CAPACITY);
        Self {
            by_id: Mutex::new(Vec::new()),
            overview,
            overview_log: Mutex::new(Vec::new()),
            overview_next: Mutex::new(0),
        }
    }

    /// One metadata row on the overview stream: a chat's status, title or last activity.
    fn emit_overview(&self, chat: &Chat) {
        let native_id = chat
            .session_id()
            .unwrap_or_else(|| format!("{}:live-{}", chat.harness_id, chat.chat_id));
        let event = json!({
            "type": "session",
            "nativeId": native_id.split_once(':').map(|(_, native)| native).unwrap_or(""),
            "harnessId": chat.harness_id,
            "workspaceId": chat.workspace.id,
            "title": if chat.title().is_empty() { "New chat".to_string() } else { chat.title() },
            "liveChatId": chat.chat_id,
            "status": chat.status().as_str(),
            "updatedAt": now_iso(),
        });
        let frame = {
            let Ok(mut next) = self.overview_next.lock() else {
                return;
            };
            *next += 1;
            let frame = Frame { id: *next, event };
            if let Ok(mut log) = self.overview_log.lock() {
                log.push(frame.clone());
                while log.len() > OVERVIEW_LOG {
                    log.remove(0);
                }
            }
            frame
        };
        let _ = self.overview.send(frame);
    }

    /// The overview stream: a snapshot marker when there is no replay point, the
    /// entries after `last`, then live rows.
    pub fn subscribe_overview(
        &self,
        last: Option<u64>,
    ) -> (Vec<Frame>, broadcast::Receiver<Frame>, u64) {
        let (replay, marker) = {
            let log = self.overview_log.lock().ok();
            let next = self.overview_next.lock().map(|next| *next).unwrap_or(0);
            match log {
                Some(log) => {
                    let oldest = log.first().map(|frame| frame.id).unwrap_or(next + 1);
                    let replayable = last.is_some_and(|last| last + 1 >= oldest - 1);
                    if replayable {
                        (
                            log.iter()
                                .filter(|frame| last.is_some_and(|last| frame.id > last))
                                .cloned()
                                .collect(),
                            None,
                        )
                    } else {
                        (Vec::new(), Some(next))
                    }
                }
                None => (Vec::new(), Some(next)),
            }
        };
        (replay, self.overview.subscribe(), marker.unwrap_or(0))
    }

    /// Open a chat on the fake adapter and start its event pump.
    pub fn create(&self, adapter: &FakeAdapter, workspace: WorkspaceInfo) -> Arc<Chat> {
        let chat_id: [u8; 12] = rand::random();
        let chat_id = chat_id
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>();
        let (live, mut rx) = adapter.open(None);
        let (tx, _) = broadcast::channel(BROADCAST_CAPACITY);
        let chat = Arc::new(Chat {
            chat_id: chat_id.clone(),
            harness_id: adapter.id.clone(),
            workspace,
            capabilities: Capabilities::default(),
            live,
            state: Mutex::new(State {
                status: Status::Idle,
                items: Vec::new(),
                session_id: Some(format!("{}:{}", adapter.id, "")),
                title: String::new(),
                run_started_at: None,
                next_item: 0,
                stream_item: None,
                pending: Vec::new(),
                usage: None,
                disposed_reason: None,
            }),
            log: Mutex::new(Log {
                frames: std::collections::VecDeque::new(),
                next: 0,
            }),
            tx,
        });
        // The session id the adapter assigned at open, announced before the first prompt.
        let native = chat.live.native_id.clone();
        if let Ok(mut state) = chat.state.lock() {
            state.session_id = Some(format!("{}:{native}", adapter.id));
        }
        let pump = Arc::clone(&chat);
        tokio::spawn(async move {
            while let Some(event) = rx.recv().await {
                if event == HarnessEvent::Settled {
                    // A disposed chat takes no more work.
                    if pump.status() == Status::Disposed {
                        continue;
                    }
                }
                pump.apply(event);
            }
        });
        if let Ok(mut chats) = self.by_id.lock() {
            chats.push(Arc::clone(&chat));
        }
        self.emit_overview(&chat);
        chat
    }

    /// Branch a chat at user turn `through` into a new session of the same project.
    pub fn fork(&self, source: &Arc<Chat>, through: u32) -> Arc<Chat> {
        let mut kept = Vec::new();
        let mut turn = 0;
        for item in source.items() {
            if item.get("kind").and_then(|k| k.as_str()) == Some("user") {
                turn += 1;
                if turn > through {
                    break;
                }
            }
            kept.push(item);
        }
        let adapter = FakeAdapter::new(Some(&source.harness_id), Some(&source.harness_id));
        let chat = self.create(&adapter, source.workspace.clone());
        chat.seed(kept);
        chat
    }

    pub fn get(&self, chat_id: &str) -> Option<Arc<Chat>> {
        self.by_id
            .lock()
            .ok()?
            .iter()
            .find(|chat| chat.chat_id == chat_id)
            .cloned()
    }

    /// The chat that already holds a native session, so a second one is never opened.
    pub fn live_for(&self, harness_id: &str, native_id: &str) -> Option<Arc<Chat>> {
        self.by_id
            .lock()
            .ok()?
            .iter()
            .find(|chat| chat.harness_id == harness_id && chat.has_session(native_id))
            .cloned()
    }

    pub fn list(&self) -> Vec<Arc<Chat>> {
        self.by_id
            .lock()
            .map(|chats| chats.clone())
            .unwrap_or_default()
    }

    /// Drop a chat a client closed.
    pub fn remove(&self, chat_id: &str) {
        if let Ok(mut chats) = self.by_id.lock() {
            chats.retain(|chat| chat.chat_id != chat_id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use awui_core::workspaces::WorkspaceInfo;

    fn workspace() -> WorkspaceInfo {
        WorkspaceInfo {
            id: "w".to_string(),
            path: "/tmp".to_string(),
            name: "tmp".to_string(),
        }
    }

    #[tokio::test]
    async fn a_prompt_becomes_a_user_item_and_an_answer() {
        let chats = Chats::new();
        let chat = chats.create(&FakeAdapter::default(), workspace());
        chat.send("hello there");
        for _ in 0..200 {
            if chat.status() == Status::Idle {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        let snapshot = chat.snapshot();
        let items = snapshot["items"].as_array().cloned().unwrap_or_default();
        assert!(
            items
                .iter()
                .any(|item| item["kind"] == "user" && item["text"] == "hello there")
        );
        assert!(items.iter().any(|item| {
            item["kind"] == "assistant"
                && item["text"]
                    .as_str()
                    .unwrap_or("")
                    .starts_with("Echo: hello there")
        }));
        assert_eq!(snapshot["status"], "idle");
        assert!(snapshot["lastEventId"].as_u64().unwrap_or(0) > 0);
    }
}
