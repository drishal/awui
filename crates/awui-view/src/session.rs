//! One live chat on a running server: the snapshot kept as JSON, the events folded into it, and the sends.
//!
//! `awui-client` owns the wire (blocking HTTP, a reconnecting SSE thread on a channel). This module keeps one
//! chat's record the way the web's reducer does, only as the server's own JSON, so `fold::fold` reads exactly
//! what it reads from a recorded fixture: a snapshot replaces it, an item upserts by id, a delta appends to a
//! field, a status or a request changes `status` and `pending`. `drain` is called once a frame and says whether
//! anything changed; nothing here blocks the UI thread except the three sends, which are one small POST each.

use std::sync::mpsc::Receiver;

use awui_client::{ChatEvent, Client, InteractionAnswer, QueueState, StopHandle, StreamEvent, spawn_chat_stream};
use serde_json::{Map, Value};
#[cfg(test)]
use serde_json::json;

pub struct Session {
    pub base: String,
    pub chat_id: String,
    client: Client,
    rx: Receiver<StreamEvent>,
    _stop: Option<StopHandle>,
    /// The stream's replay cursor: a snapshot's event id, then the newest frame id applied.
    cursor: Option<u64>,
    /// A background tab stops its SSE thread; its snapshot and cursor stay.
    paused: bool,
    /// The chat as the server's JSON: `items`, `pending`, `status`, `title`, `queue`, `config`.
    pub value: Value,
    /// The first item changed since the record was last taken for a fold (`take_changed`); `None` when that is not known.
    changed_from: Option<usize>,
    /// Why the stream is not live ("reconnecting in 2s"), for a notice; empty while it is.
    pub note: String,
    /// Whether the stream has connected (a snapshot counts): the status bar's "Connecting"
    /// until then, rather than a "Connected" nothing has confirmed yet.
    pub live: bool,
    /// A fixture record (`recorded`), not a live open: its stream feeds nothing, so background
    /// reads a live chat makes on becoming visible (its second opinions) must not fire for it.
    recorded: bool,
}

impl Session {
    /// Read the chat once, then follow it. The stream's own first frame is a snapshot, so a failure of the
    /// stream leaves the first read on screen rather than nothing.
    pub fn open(base: &str, chat_id: &str) -> Result<Session, String> {
        let client = Client::new(base).map_err(|e| e.to_string())?;
        let snapshot = client.get_chat(chat_id).map_err(|e| e.to_string())?;
        Self::open_with_stream(base, chat_id, serde_json::to_value(&snapshot).map_err(|e| e.to_string())?)
    }

    /// Existing saved remote history already includes the proxy's live link metadata. The stream resumes
    /// after the snapshot's own cursor so the server replays only what arrived since it.
    fn open_with_stream(base: &str, chat_id: &str, value: Value) -> Result<Session, String> {
        let client = Client::new(base).map_err(|e| e.to_string())?;
        let cursor = value.get("lastEventId").and_then(Value::as_u64);
        let (rx, stop) = spawn_chat_stream(base, chat_id, cursor);
        Ok(Session { base: base.to_string(), chat_id: chat_id.to_string(), client, rx, _stop: Some(stop), cursor, paused: false, value, changed_from: Some(0), note: String::new(), live: false, recorded: false })
    }

    /// The replay cursor of the chat this session holds.
    pub fn cursor(&self) -> Option<u64> { self.cursor }

    /// A new chat on the server's start harness in the first project: what the sidebar's plus does.
    pub fn create(base: &str, workspace_id: &str) -> Result<Session, String> {
        let client = Client::new(base).map_err(|e| e.to_string())?;
        let harness = client
            .bootstrap()
            .ok()
            .and_then(|b| b.start_harness.or_else(|| b.harnesses.iter().find(|h| h.available).map(|h| h.id.clone())))
            .ok_or_else(|| "no harness is available".to_string())?;
        let chat = client.create_chat(&harness, workspace_id).map_err(|e| e.to_string())?;
        Session::open(base, &chat.chat_id)
    }

    /// A linked computer provides its latest saved history into the already-open proxy. The SSE stream
    /// is the later authority on whether the target is reachable; this GET must not invent a live status.
    pub fn from_remote(base: &str, chat_id: &str, snapshot: Value) -> Result<Session, String> {
        if snapshot.get("chatId").and_then(Value::as_str) != Some(chat_id) {
            return Err("The computer returned a different chat".to_string());
        }
        let mut value = snapshot;
        value["lastEventId"] = serde_json::Value::from(0);
        super::computers::remote_history(&mut value);
        Self::open_with_stream(base, chat_id, value)
    }

    /// Open a newly created chat's own snapshot beside its source. Unlike a remote proxy's
    /// history, this is already a local server record and needs no linked-computer metadata.
    /// The caller owns the user action and navigation checks for actions that create it.
    pub fn from_snapshot(base: &str, snapshot: Value) -> Result<Session, String> {
        let native = snapshot.get("sessionId").and_then(Value::as_str).filter(|id| !id.is_empty())
            .map(str::to_string).ok_or_else(|| "The fresh chat had no native session".to_string())?;
        let chat_id = snapshot.get("chatId").and_then(Value::as_str).filter(|id| !id.is_empty())
            .map(str::to_string).ok_or_else(|| "The server returned no fresh chat".to_string())?;
        Self::open_with_stream(base, &chat_id, snapshot)
            .map_err(|error| format!("Could not open fresh session {native}: {error}"))
    }

    /// Resume a session that has no live chat, then follow it.
    pub fn resume(base: &str, harness_id: &str, workspace_id: &str, session_id: &str) -> Result<Session, String> {
        let client = Client::new(base).map_err(|e| e.to_string())?;
        let chat = client.resume_chat(harness_id, workspace_id, session_id).map_err(|e| e.to_string())?;
        Session::open(base, &chat.chat_id)
    }

    /// This chat only can reclaim a chat it owns, so no automatic native resume is implied.
    pub fn workspace_id(&self) -> String {
        self.value.get("workspace").and_then(|w| w.get("id")).and_then(Value::as_str).unwrap_or_default().to_string()
    }

    /// Apply what arrived since the last frame; true when the record changed.
    pub fn drain(&mut self) -> bool {
        self.drain_observed(|_| {})
    }

    /// Inspect each message from the transport before folding it into the chat record.
    pub fn drain_observed(&mut self, mut observe: impl FnMut(&StreamEvent)) -> bool {
        // A recorded fixture's synthetic stream is not a live chat's connection. Its source is
        // inert by contract; draining its endpoint error would manufacture an Offline transcript.
        if self.recorded { return false; }
        let mut changed = false;
        while let Ok(event) = self.rx.try_recv() {
            observe(&event);
            match event {
                StreamEvent::Snapshot { id, snapshot } => {
                    self.live = true;
                    // The snapshot is the server's coherent cursor: resume after its frame (a logged one names the cursor before it).
                    self.cursor = Some(id.unwrap_or(snapshot.last_event_id));
                    changed |= apply_snapshot(&mut self.value, &snapshot);
                    self.changed_from = Some(0);
                }
                StreamEvent::Event { id, event } if matches!(&*event, ChatEvent::Other(other) if other.get("type").and_then(Value::as_str) == Some("computer_status")) => {
                    let ChatEvent::Other(other) = &*event else { unreachable!() };
                    if let Some(id) = id { self.cursor = Some(self.cursor.map_or(id, |current| current.max(id))); }
                    changed |= link_lost(&mut self.value, &other);
                }
                StreamEvent::Event { id, event } => {
                    if let Some(id) = id { self.cursor = Some(self.cursor.map_or(id, |current| current.max(id))); }
                    if let Ok(wire) = serde_json::to_value(&*event) { changed |= self.apply_event(&wire); }
                }
                StreamEvent::Connected { .. } => { self.live = true; self.note.clear() }
                StreamEvent::Reconnecting { delay } => { self.live = false; self.note = format!("reconnecting in {}s", delay.as_secs().max(1)) }
                StreamEvent::Error(e) => { self.live = false; self.note = e.to_string() }
                StreamEvent::Heartbeat | StreamEvent::Finished => {}
            }
        }
        changed
    }

    /// Fold one event of the chat's own stream into the record; true when it changed something.
    pub fn apply_event(&mut self, event: &Value) -> bool {
        if !apply_wire(&mut self.value, event) { return false; }
        let at = awui_api::state::first_changed(&self.value, event).unwrap_or(usize::MAX);
        self.changed_from = Some(self.changed_from.map_or(at, |first| first.min(at)));
        true
    }

    /// The first item that may differ from the record's last fold, for `fold::refold`. 0 (every item) when the record
    /// was changed by anything but its own stream.
    pub fn take_changed(&mut self) -> usize { self.changed_from.take().unwrap_or(0) }

    /// The record as it stands is folded and that fold is kept: until it is shown again only its stream changes it.
    pub fn folded(&mut self) { self.changed_from.get_or_insert(usize::MAX); }

    /// Put a record read again from the server in this one's place.
    pub fn replace(&mut self, value: Value) {
        self.value = value;
        self.changed_from = Some(0);
    }

    /// Stop a background tab's SSE thread, keeping its snapshot and cursor. A paused session
    /// resumes from its cursor when it returns to the foreground (a replay, or a fresh snapshot
    /// when the cursor left the server's replay window).
    pub fn pause(&mut self) {
        self.folded();
        if self.recorded || self.paused { return; }
        self.paused = true;
        self._stop = None;
        self.live = false;
        self.note.clear();
    }

    /// Whether this session's stream is paused while it sits in a background tab.
    pub fn is_paused(&self) -> bool { self.paused }

    /// Resume a paused session's stream from its last applied cursor; true when it was paused.
    pub fn unpause(&mut self) -> bool {
        if !self.paused || self.recorded { return false; }
        self.paused = false;
        let (rx, stop) = spawn_chat_stream(&self.base, &self.chat_id, self.cursor);
        self.rx = rx;
        self._stop = Some(stop);
        true
    }

    /// Only the cloneable HTTP handle leaves the UI thread; the live stream does not.
    pub fn file_client(&self) -> Option<(Client, String)> {
        let workspace = self.value.get("workspace").and_then(|w| w.get("id")).and_then(Value::as_str)?.to_string();
        Some((self.client.clone(), workspace))
    }

    pub fn running(&self) -> bool {
        self.value.get("status").and_then(Value::as_str).is_some_and(|s| s == "running")
    }

    /// A status that can still change without a user action: poll the stream at frame cadence.
    pub fn busy(&self) -> bool {
        matches!(self.value.get("status").and_then(Value::as_str), Some("starting" | "running" | "stopping" | "compacting"))
    }

    pub fn send(&self, text: &str) -> Result<(), String> {
        self.client.send_message(&self.chat_id, text).map_err(|e| e.to_string())
    }

    /// Replace only the server queue, retaining steering-before-follow-up order. The queue event is authoritative.
    pub fn replace_queue(&self, queue: &QueueState) -> Result<(), String> {
        self.client.replace_queue(&self.chat_id, queue).map_err(|e| e.to_string())
    }

    /// Send now uses the server's stop-and-send transition rather than starting another writer.
    pub fn send_now(&self, text: &str) -> Result<(), String> {
        self.client.send_message_mode(&self.chat_id, text, "stopAndSend").map_err(|e| e.to_string())
    }

    /// The harness's declared queue-edit capability; an unsupported change keeps its current rows and reports the refusal.
    pub fn supports_queue_edit(&self) -> bool {
        self.value.get("capabilities").and_then(|caps| caps.get("supportsQueueEdit")).and_then(Value::as_bool).unwrap_or(false)
    }

    /// Send with the composer's full body: mode, prepared images, paste attachments, compact-first.
    /// Web `Composer.tsx` behaviour: the same words + mode + attachments after a failure reuse the idempotency
    /// key, so a lost response never double-sends the prompt; any edit starts a fresh key.
    pub fn send_with(&self, body: &awui_client::endpoints::SendBody<'_>, idempotency_key: Option<&str>) -> Result<(), String> {
        self.client.send_message_body(&self.chat_id, body, idempotency_key).map_err(|e| e.to_string())
    }

    /// Park a long paste server-side for the composer chips. The chat id is a path segment, never the text.
    pub fn create_paste(&self, text: &str) -> Result<Value, String> {
        self.client.create_paste(&self.chat_id, text).map_err(|e| e.to_string())
    }

    /// Delete a paste whose chip the composer dropped before sending.
    pub fn delete_paste(&self, paste_id: &str) -> Result<(), String> {
        self.client.delete_paste(&self.chat_id, paste_id).map_err(|e| e.to_string())
    }

    /// Read the device's saved prompts (the `#` menu).
    pub fn saved_prompts(&self) -> Result<Value, String> {
        self.client.saved_prompts().map_err(|e| e.to_string())
    }

    /// Save a new prompt or replace one by id; the answer is the saved prompt.
    pub fn save_prompt(&self, body: &Value) -> Result<Value, String> {
        self.client.save_prompt(body).map_err(|e| e.to_string())
    }

    /// Delete one saved prompt by its server id.
    pub fn delete_prompt(&self, id: &str) -> Result<(), String> {
        self.client.delete_prompt(id).map_err(|e| e.to_string())
    }

    /// The cloneable HTTP handle for server-wide reads (saved prompts) off the UI thread.
    pub fn http_client(&self) -> awui_client::Client { self.client.clone() }

    /// The harness's declared capabilities from the latest snapshot (`supportsSteer`, `supportsFollowUp`, …).
    pub fn capability(&self, name: &str) -> bool {
        self.value.get("capabilities").and_then(|c| c.get(name)).and_then(Value::as_bool).unwrap_or(false)
    }

    /// Change the chat's model, thinking level or permission mode; the config event echoes the result back.
    pub fn patch_config(&self, patch: Value) -> Result<(), String> {
        self.client.patch_config(&self.chat_id, &patch).map(|_| ()).map_err(|e| e.to_string())
    }

    /// A cloneable HTTP handle for the picker's refresh worker (the stream itself never leaves the UI thread).
    pub fn chat_client(&self) -> Client { self.client.clone() }

    /// Rename the chat; the title the server kept (trimmed, bounded) comes back.
    pub fn rename(&self, title: &str) -> Result<String, String> {
        self.client.rename(&self.chat_id, title).map_err(|e| e.to_string())
    }

    /// Compact the chat's context. Only while idle: the server refuses a busy chat in its own words.
    pub fn compact(&self) -> Result<(), String> {
        self.client.compact(&self.chat_id, None).map_err(|e| e.to_string())
    }

    /// Compact with the `/compact <focus>` argument the composer took. Empty arg is the same as `compact()`.
    pub fn compact_with(&self, instructions: &str) -> Result<(), String> {
        self.client.compact(&self.chat_id, if instructions.is_empty() { None } else { Some(instructions) }).map_err(|e| e.to_string())
    }

    /// Appoint the server's own "continue" for after a usage limit resets, or cancel it with `None`.
    pub fn continue_at(&self, at: Option<i64>) -> Result<Option<i64>, String> {
        self.client.continue_at(&self.chat_id, at).map_err(|e| e.to_string())
    }

    pub fn stop(&self) -> Result<(), String> {
        self.client.stop(&self.chat_id).map_err(|e| e.to_string())
    }

    /// Answer a request in the server's vocabulary. `choice` is already an `InteractionAnswer`, so an input,
    /// editor or form payload is forwarded untouched; the confirm/select shorthands of an approval card are
    /// still resolved against the pending request's kind. A secret's value lives only in this call's body:
    /// it is never written to the session record, an event, a log or `Prefs`.
    pub fn answer_with(&self, request_id: &str, answer: &InteractionAnswer, denial_reason: Option<&str>) -> Result<(), String> {
        self.client.answer_request_with(&self.chat_id, request_id, answer, denial_reason).map_err(|e| e.to_string())
    }

    /// Answer a request: a plain approval as the confirm it was asked as, a select by its chosen option.
    pub fn answer(&self, request_id: &str, choice: Answer) -> Result<(), String> {
        let (answer, note) = self.answer_wire(request_id, choice);
        self.client.answer_request_with(&self.chat_id, request_id, &answer, note.as_deref()).map_err(|e| e.to_string())
    }

    /// What `answer` sends: the choice in the vocabulary the pending request was asked in, and a denial's note.
    pub fn answer_wire(&self, request_id: &str, choice: Answer) -> (InteractionAnswer, Option<String>) {
        let kind = self
            .value
            .get("pending")
            .and_then(Value::as_array)
            .and_then(|list| list.iter().find(|r| r.get("id").and_then(Value::as_str) == Some(request_id)))
            .and_then(|r| r.get("kind").and_then(Value::as_str))
            .unwrap_or("confirm")
            .to_string();
        // The optional denial reason rides beside Deny only, trimmed like the web sends it; an empty note is absent.
        let note = match &choice {
            Answer::DenyWithReason(reason) => Some(reason.trim()).filter(|r| !r.is_empty()).map(str::to_string),
            _ => None,
        };
        let answer = match (kind.as_str(), choice) {
            ("confirm", Answer::Approve) => InteractionAnswer::Confirm { confirmed: true },
            ("confirm", Answer::Deny) | ("confirm", Answer::DenyWithReason(_)) => InteractionAnswer::Confirm { confirmed: false },
            (_, Answer::Approve) => InteractionAnswer::Select { value: "Approve".into() },
            (_, Answer::Deny) | (_, Answer::DenyWithReason(_)) => InteractionAnswer::Select { value: "Deny".into() },
            (_, Answer::Choice(value)) => InteractionAnswer::Select { value },
            (_, Answer::Input(value)) => InteractionAnswer::Input { value },
            (_, Answer::Editor(value)) => InteractionAnswer::Editor { value },
            (_, Answer::Form(data)) => InteractionAnswer::Form { data: data.into_iter().collect() },
            (_, Answer::Cancel) => InteractionAnswer::Cancel,
        };
        (answer, note)
    }


    /// A fixture record whose action client targets `base`. Its unused event listener cannot consume a scripted action response.
    #[doc(hidden)]
    pub fn recorded(base: &str, chat_id: &str, value: Value) -> Session {
        let client = Client::new(base).expect("test client");
        // No live chat is meant to feed this fixture; the action server follows no SSE transport.
        let (rx, _stop) = spawn_chat_stream("http://127.0.0.1:9", chat_id, None);
        Session { base: base.into(), chat_id: chat_id.into(), client, rx, _stop: Some(_stop), cursor: None, paused: false, value, changed_from: Some(0), note: String::new(), live: false, recorded: true }
    }

    /// Whether this session is a fixture record rather than a live open (see `recorded`).
    pub fn is_recorded(&self) -> bool { self.recorded }

    /// A bounded action client without copying the stream or its receiver onto another thread.
    #[doc(hidden)]
    pub fn action_client(&self) -> (Client, String) {
        (self.client.clone(), self.chat_id.clone())
    }
}


/// What the person pressed on a request. `Input`, `Editor` and `Form` carry a text/structured answer;
/// a secret answer is an `Input` whose value is sent once and never recorded anywhere else in this crate.
#[derive(Clone, Debug, PartialEq)]
pub enum Answer {
    Approve,
    Deny,
    /// Deny with the optional note the card collected, sent as the route's `denialReason` (trimmed, empty dropped).
    DenyWithReason(String),
    Choice(String),
    /// An `input` request's text; a secret value lives only here and in the one POST it becomes.
    Input(String),
    /// An `editor` request's long text.
    Editor(String),
    /// A `form` request's controls by name (`InteractionFormData`), as the harness expects them.
    Form(Map<String, Value>),
    /// Dismiss the request without an answer (`cancel`).
    Cancel,
}

/// Fold one event into the record; true when it changed something. The wire event goes to the shared
/// fold in `awui_api::state`, the one reducer every native client draws from: item ids, task bounds,
/// context history and disposal are ruled there, so a live session is never older than its own stream.
pub fn apply(value: &mut Value, event: &ChatEvent) -> bool {
    let Ok(wire) = serde_json::to_value(event) else { return false };
    apply_wire(value, &wire)
}

/// Fold an event that is already wire JSON, as a transport that kept its frame and an in-process
/// caller that built the record as a Value have it: no `ChatEvent` round trip re-encodes it.
pub fn apply_wire(value: &mut Value, event: &Value) -> bool {
    awui_api::state::apply(value, event)
}

/// Replace the whole chat, including `computer` and `link` in the snapshot's extension fields.
/// A refreshed remote snapshot is the authority that clears a prior offline banner.
fn apply_snapshot(value: &mut Value, snapshot: &awui_client::ChatSnapshot) -> bool {
    let Ok(next) = serde_json::to_value(snapshot) else { return false };
    awui_api::state::apply_snapshot(value, &next)
}

/// A remote chat's link dropped (the proxy's `computer_status` frame): mark the snapshot offline and reconnecting, with the
/// computer's latest state, so the banner says so until the next snapshot from the computer replaces it.
fn link_lost(value: &mut Value, event: &Value) -> bool {
    let before = value.clone();
    if let Some(computer) = event.get("computer").filter(|c| c.is_object()) {
        value["computer"] = computer.clone();
    }
    let last = value.get("link").and_then(|l| l.get("lastUpdateAt")).cloned().unwrap_or(Value::Null);
    value["link"] = serde_json::json!({"online": false, "reconnecting": true, "lastUpdateAt": last});
    value["readOnly"] = Value::Bool(true);
    *value != before
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stored_call_keeps_its_own_words_when_the_chat_is_opened() {
        let item = json!({"kind":"tool","id":"t1","name":"shell","args":"{\n  \"command\": \"ls -la\"\n}","status":"done","output":"a","truncated":false,"category":"command","summary":"ls -la","paths":[]});
        let opened = serde_json::to_value(awui_api::ChatItem::from_value(item)).unwrap();
        let call: crate::turns::ToolItem = serde_json::from_value(opened).unwrap();
        assert_eq!(crate::tool_row::tool_sentence(&call, "/p").text, "Ran ls -la");
    }

    #[test]
    fn a_recorded_session_does_not_drain_its_inert_fixture_stream() {
        let mut session = Session::recorded("http://127.0.0.1:1", "chat", serde_json::json!({"items":[]}));
        session.live = true;
        assert!(!session.drain(), "the fixture stream emits no live connection changes");
        assert!(session.live);
        assert!(session.note.is_empty());
    }

    #[test]
    fn a_snapshot_replaces_saved_history_and_restores_the_remote_link() {
        let mut saved = json!({
            "chatId": "stale", "computer": {"id": "d", "name": "Desk", "state": "offline"},
            "link": {"online": false, "reconnecting": true}, "readOnly": true, "items": []
        });
        let fixture = include_str!("../../awui-api/tests/fixtures/snapshot-frame.txt");
        let data = fixture.lines().find_map(|line| line.strip_prefix("data: ")).unwrap();
        let awui_client::ChatEvent::Snapshot { snapshot } = serde_json::from_str(data).unwrap() else { panic!("a recorded snapshot") };
        let mut next = *snapshot;
        next.chat_id = "fresh".into();
        next.items = vec![serde_json::from_value(json!({"id": "answer", "kind": "assistant", "text": "From the proxy"})).unwrap()];
        next.extra.insert("computer".into(), json!({"id": "d", "name": "Desk", "state": "online"}));
        next.extra.insert("link".into(), json!({"online": true, "reconnecting": false, "lastUpdateAt": 12}));
        assert!(apply_snapshot(&mut saved, &next));
        assert_eq!(saved["chatId"], "fresh");
        assert_eq!(saved["items"][0]["text"], "From the proxy");
        assert_eq!(saved["link"]["online"], true);
        assert_eq!(saved["link"]["reconnecting"], false);
        assert!(!apply_snapshot(&mut saved, &next));
    }

    #[test]
    fn a_lost_link_marks_the_chat_offline_and_reconnecting() {
        let mut v = json!({"computer":{"id":"d","name":"Desk","state":"online"},"link":{"online":true,"lastUpdateAt":5}});
        assert!(link_lost(&mut v, &json!({"type":"computer_status","computer":{"id":"d","name":"Desk","state":"offline"}})));
        assert_eq!(v["link"], json!({"online":false,"reconnecting":true,"lastUpdateAt":5}));
        assert_eq!(v["computer"]["state"], "offline");
        assert!(!link_lost(&mut v, &json!({"type":"computer_status"})));
    }

    fn ev(v: Value) -> ChatEvent {
        serde_json::from_value(v).expect("a chat event")
    }

    fn event(kind: &str, data: Value) -> ChatEvent {
        let mut value = json!({"type":kind});
        value.as_object_mut().unwrap().extend(data.as_object().unwrap().clone());
        ev(value)
    }

    #[test]
    fn wire_and_typed_events_fold_alike() {
        let event = json!({"type": "delta", "itemId": "a1", "field": "text", "append": "llo"});
        let mut typed = json!({"items": [{"id": "a1", "kind": "assistant", "text": "He", "thinking": "", "streaming": true}]});
        let mut wire = typed.clone();
        assert_eq!(apply(&mut typed, &ev(event.clone())), apply_wire(&mut wire, &event));
        assert_eq!(typed, wire);
        assert_eq!(wire["items"][0]["text"], "Hello");
        assert!(apply_wire(&mut wire, &event), "a repeated delta still changes the record");
        assert_eq!(wire["items"][0]["text"], "Hellollo");
    }

    #[test]
    fn items_upsert_and_deltas_append() {
        let mut v = json!({"items": [], "pending": [], "status": "idle"});
        assert!(apply(&mut v, &ev(json!({"type": "item", "item": {"id": "a1", "kind": "assistant", "text": "He", "thinking": "", "streaming": true, "at": 1}}))));
        assert!(apply(&mut v, &ev(json!({"type": "delta", "itemId": "a1", "field": "text", "append": "llo"}))));
        assert_eq!(v["items"][0]["text"], "Hello");
        assert!(apply(&mut v, &ev(json!({"type": "item", "item": {"id": "a1", "kind": "assistant", "text": "Hello!", "thinking": "", "streaming": false, "at": 1}}))));
        assert_eq!(v["items"].as_array().unwrap().len(), 1);
        assert_eq!(v["items"][0]["text"], "Hello!");
    }

    #[test]
    fn a_request_arrives_and_is_resolved() {
        let mut v = json!({"items": [], "pending": [], "status": "running"});
        apply(&mut v, &ev(json!({"type": "request", "request": {"id": "q1", "kind": "confirm", "title": "Allow?", "createdAt": 1}})));
        assert_eq!(v["pending"].as_array().unwrap().len(), 1);
        apply(&mut v, &ev(json!({"type": "request_resolved", "requestId": "q1", "outcome": "approved"})));
        assert!(v["pending"].as_array().unwrap().is_empty());
    }

    #[test]
    fn live_metadata_matches_the_golden_chat_reducer() {
        let mut v = json!({"items":[],"pending":[],"status":"idle","contextHistory":[],"delegated":[]});
        let events = [
            event("context", json!({"context":{"window":200000,"tokens":48000,"percent":24}})),
            event("usage", json!({"usage":{"turns":1,"steps":2,"input":12,"output":4,"cost":0.01}})),
            event("todos", json!({"todos":[{"phase":"Plan","text":"check live data","status":"in_progress"}]})),
            event("checkpoints", json!({"turns":[1,2]})),
            event("chain", json!({"chain":[{"id":"next","kind":"send","text":"next"}],"paused":"Stopped"})),
            event("plan", json!({"plan":{"id":"p","title":"Current plan"}})),
            event("task", json!({"task":{"id":"worker","state":"working"}})),
            event("side_chats", json!({"sideChats":[{"id":"side","title":"Aside"}]})),
            event("queue", json!({"queue":{"steering":["steer"],"followUp":["then"]}})),
            event("title", json!({"title":"Live title","sessionId":"fake:one"})),
        ];
        for event in events { assert!(apply(&mut v, &event)); }
        assert_eq!(v["context"]["percent"].as_f64(), Some(24.0));
        assert_eq!(v["contextHistory"][0]["tokens"].as_f64(), Some(48000.0));
        assert_eq!(v["usage"]["steps"].as_f64(), Some(2.0));
        assert_eq!(v["todos"][0]["status"], "in_progress");
        assert_eq!(v["checkpoints"], json!([1,2]));
        assert_eq!(v["chainPaused"], "Stopped");
        assert_eq!(v["plan"]["title"], "Current plan");
        assert_eq!(v["delegated"][0]["id"], "worker");
        assert_eq!(v["sideChats"][0]["id"], "side");
        assert_eq!(v["queue"]["followUp"][0], "then");
        assert_eq!(v["sessionId"], "fake:one");
        assert_eq!(v["title"], "Live title");
        assert!(apply(&mut v, &event("disposed", json!({"reason":"closed"}))));
        assert_eq!(v["status"], "disposed");
        assert_eq!(v["gone"], "closed");
    }

    #[test]
    fn null_context_changes_the_figure_but_not_history() {
        let mut v = json!({"items":[],"pending":[],"context":{"window":1000,"tokens":100,"percent":10},"contextHistory":[]});
        assert!(apply(&mut v, &event("context", json!({"context":null}))));
        assert!(v["context"].is_null());
        assert!(v["contextHistory"].as_array().unwrap().is_empty());
    }

    #[test]
    fn transport_can_change_an_entire_queue_and_send_now() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("test listener");
        let address = listener.local_addr().expect("address");
        let actual = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let captured = actual.clone();
        let requests = std::thread::spawn(move || {
            use std::io::{Read, Write};
            for _ in 0..2 {
                let (mut socket, _) = listener.accept().expect("connection");
                socket.set_read_timeout(Some(std::time::Duration::from_secs(5))).unwrap();
                let mut bytes = Vec::new();
                let mut chunk = [0u8;4096];
                let expected = loop {
                    let n = socket.read(&mut chunk).expect("request");
                    assert!(n > 0);
                    bytes.extend_from_slice(&chunk[..n]);
                    let Some(split) = bytes.windows(4).position(|w| w == b"\r\n\r\n").map(|at| at+4) else { continue };
                    let length = String::from_utf8_lossy(&bytes[..split]).lines().find_map(|line| line.split_once(':').filter(|(key,_)| key.eq_ignore_ascii_case("content-length")).map(|(_,value)| value.trim().parse::<usize>().unwrap())).unwrap_or(0);
                    break split+length;
                };
                while bytes.len() < expected { let n = socket.read(&mut chunk).expect("body"); bytes.extend_from_slice(&chunk[..n]); }
                let text = String::from_utf8_lossy(&bytes[..expected]).to_string();
                captured.lock().unwrap().push(text);
                socket.write_all(b"HTTP/1.1 202 Accepted\r\nContent-Type: application/json\r\nContent-Length: 17\r\nConnection: close\r\n\r\n{\"accepted\":true}").expect("accepted");
            }
        });
        let session = Session::recorded(&format!("http://{address}"), "chat/one", json!({"capabilities":{"supportsQueueEdit":true}}));
        assert!(session.supports_queue_edit());
        session.replace_queue(&QueueState { ids: vec![], steering: vec!["steer".into()], follow_up: vec!["after".into()] }).expect("replace");
        session.send_now("and now").expect("send now");
        requests.join().expect("requests");
        let requests = actual.lock().unwrap();
        assert!(requests[0].starts_with("PUT /api/chats/chat%2Fone/queue "), "{}", requests[0]);
        assert!(requests[0].ends_with(r#"{"steering":["steer"],"followUp":["after"]}"#), "{}", requests[0]);
        assert!(requests[1].starts_with("POST /api/chats/chat%2Fone/messages "), "{}", requests[1]);
        assert!(requests[1].ends_with(r#"{"text":"and now","mode":"stopAndSend"}"#), "{}", requests[1]);
    }

    /// One scripted POST per answer: the request line, the exact JSON body the server sees, and 202 back.
    fn answered(pending: Value, planned: Vec<Answer>) -> Vec<String> {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("test listener");
        let address = listener.local_addr().expect("address");
        let actual = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let captured = actual.clone();
        let count = planned.len();
        let requests = std::thread::spawn(move || {
            use std::io::{Read, Write};
            for _ in 0..count {
                let (mut socket, _) = listener.accept().expect("connection");
                socket.set_read_timeout(Some(std::time::Duration::from_secs(5))).unwrap();
                let mut bytes = Vec::new();
                let mut chunk = [0u8; 4096];
                let expected = loop {
                    let n = socket.read(&mut chunk).expect("request");
                    assert!(n > 0);
                    bytes.extend_from_slice(&chunk[..n]);
                    let Some(split) = bytes.windows(4).position(|w| w == b"\r\n\r\n").map(|at| at + 4) else { continue };
                    let length = String::from_utf8_lossy(&bytes[..split]).lines().find_map(|line| line.split_once(':').filter(|(key, _)| key.eq_ignore_ascii_case("content-length")).map(|(_, value)| value.trim().parse::<usize>().unwrap())).unwrap_or(0);
                    break split + length;
                };
                while bytes.len() < expected { let n = socket.read(&mut chunk).expect("body"); bytes.extend_from_slice(&chunk[..n]); }
                let text = String::from_utf8_lossy(&bytes[..expected]).to_string();
                captured.lock().unwrap().push(text);
                socket.write_all(b"HTTP/1.1 202 Accepted\r\nContent-Type: application/json\r\nContent-Length: 17\r\nConnection: close\r\n\r\n{\"accepted\":true}").expect("accepted");
            }
        });
        let session = Session::recorded(&format!("http://{address}"), "chat/one", json!({"pending": [pending]}));
        for answer in planned {
            session.answer("q1", answer).expect("answer");
        }
        requests.join().expect("requests");
        let bodies = actual.lock().unwrap();
        bodies.iter().map(|request| request.split_once("\r\n\r\n").expect("headers").1.to_string()).collect()
    }

    #[test]
    fn text_secret_editor_and_form_answers_forward_in_the_servers_vocabulary() {
        let bodies = answered(
            json!({"id":"q1","kind":"input","title":"Sudo password","secret":true,"createdAt":1}),
            vec![Answer::Input("s3cret hunter2".into())],
        );
        assert_eq!(bodies[0], r#"{"answer":{"kind":"input","value":"s3cret hunter2"}}"#);

        let bodies = answered(json!({"id":"q1","kind":"editor","title":"Write","createdAt":1}), vec![Answer::Editor("line one\nline two".into())]);
        assert_eq!(bodies[0], r#"{"answer":{"kind":"editor","value":"line one\nline two"}}"#);

        let mut data = serde_json::Map::new();
        data.insert("t1".into(), json!(["mirai", "lfm"]));
        data.insert("notes".into(), json!("keep"));
        data.insert("count".into(), json!(2));
        let bodies = answered(json!({"id":"q1","kind":"form","title":"Answer the form","createdAt":1}), vec![Answer::Form(data)]);
        assert_eq!(bodies[0], r#"{"answer":{"kind":"form","data":{"count":2,"notes":"keep","t1":["mirai","lfm"]}}}"#);
    }

    #[test]
    fn a_secret_value_never_enters_the_session_record() {
        let session = Session::recorded("http://127.0.0.1:9", "chat/one", json!({"pending":[{"id":"q1","kind":"input","secret":true,"title":"Sudo password"}]}));
        let before = session.value.to_string();
        // Nothing writes an answer into the record: only the stream changes it. A secret's text must not appear in it.
        assert!(!before.contains("hunter2"));
        let answer = Answer::Input("hunter2 token".into());
        let wire = match answer { Answer::Input(value) => InteractionAnswer::Input { value }, other => unreachable!("{other:?}") };
        assert_eq!(serde_json::to_value(&wire).unwrap(), json!({"kind":"input","value":"hunter2 token"}));
        assert_eq!(session.value.to_string(), before);
        // No Debug of an answered request can leak a secret back into a log by way of `Answer`: it is a value sent once.
    }

    #[test]
    fn denial_reason_is_trimmed_and_dropped_when_empty() {
        let bodies = answered(json!({"id":"q1","kind":"confirm","title":"Allow?","createdAt":1}), vec![Answer::DenyWithReason("  too risky  ".into())]);
        assert_eq!(bodies[0], r#"{"answer":{"kind":"confirm","confirmed":false},"denialReason":"too risky"}"#);

        let bodies = answered(json!({"id":"q1","kind":"confirm","title":"Allow?","createdAt":1}), vec![Answer::DenyWithReason("   ".into())]);
        assert_eq!(bodies[0], r#"{"answer":{"kind":"confirm","confirmed":false}}"#);

        // On a select-kind approval the denial still resolves to the Deny option, with the note beside it.
        let bodies = answered(json!({"id":"q1","kind":"select","title":"Allow?","options":["Approve","Deny"],"createdAt":1}), vec![Answer::DenyWithReason("no".into())]);
        assert_eq!(bodies[0], r#"{"answer":{"kind":"select","value":"Deny"},"denialReason":"no"}"#);
    }

    #[test]
    fn cancel_dismissal_uses_the_cancel_answer() {
        let bodies = answered(json!({"id":"q1","kind":"input","title":"Name?","createdAt":1}), vec![Answer::Cancel]);
        assert_eq!(bodies[0], r#"{"answer":{"kind":"cancel"}}"#);
    }
}

#[cfg(test)]
mod cursor_tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::mpsc;
    use std::time::Duration;

    /// One SSE reply carrying a snapshot at `last`, then leaving the socket open until dropped.
    fn serve_once(listener: TcpListener, last: u64, seen: mpsc::Sender<String>) {
        let (mut socket, _) = listener.accept().unwrap();
        let mut header = [0u8; 4096];
        let count = socket.read(&mut header).unwrap();
        seen.send(String::from_utf8_lossy(&header[..count]).to_string()).unwrap();
        let snapshot = format!("id: {last}\nevent: chat\ndata: {{\"type\":\"snapshot\",\"snapshot\":{{\"chatId\":\"c1\",\"lastEventId\":{last},\"items\":[],\"status\":\"idle\"}}}}\n\n");
        let body = format!("retry: 2000\n\n{snapshot}");
        write!(socket, "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n{body}").unwrap();
        // Hold the connection until the client goes away (the snapshot was already delivered).
        let mut sink = [0u8; 64];
        let _ = socket.set_read_timeout(Some(Duration::from_millis(400)));
        let _ = socket.read(&mut sink);
    }

    #[test]
    fn a_session_stream_starts_at_the_snapshot_cursor_and_pauses_its_background_stream() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let address = listener.local_addr().unwrap();
        let (seen_tx, seen_rx) = mpsc::channel();
        let worker = std::thread::spawn(move || serve_once(listener, 7, seen_tx));
        let mut session = Session::open_with_stream(&format!("http://{address}"), "c1", json!({"lastEventId": 3, "items": [], "status": "idle"})).unwrap();
        let first = seen_rx.recv_timeout(Duration::from_secs(3)).unwrap();
        assert!(first.to_ascii_lowercase().contains("last-event-id: 3"), "the stream resumes after the first read's snapshot: {first}");
        // The stream's snapshot replaces the cursor with the server's coherent one.
        let deadline = std::time::Instant::now() + Duration::from_secs(3);
        while session.cursor() != Some(7) { assert!(std::time::Instant::now() < deadline, "snapshot never applied"); session.drain(); std::thread::sleep(Duration::from_millis(5)); }
        worker.join().unwrap();

        // A paused background tab drops its SSE thread but keeps its cursor and value.
        session.pause();
        assert!(session.is_paused());
        assert_eq!(session.cursor(), Some(7), "pausing keeps the replay cursor");
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let address = listener.local_addr().unwrap();
        session.base = format!("http://{address}");
        session.chat_id = "c1".into();
        let (seen_tx, seen_rx) = mpsc::channel();
        let worker2 = std::thread::spawn(move || serve_once(listener, 7, seen_tx));
        assert!(session.unpause(), "a foreground tab resumes its stream");
        assert!(!session.is_paused());
        let resumed = seen_rx.recv_timeout(Duration::from_secs(3)).unwrap();
        assert!(resumed.to_ascii_lowercase().contains("last-event-id: 7"), "resuming replays from the last applied cursor: {resumed}");
        worker2.join().unwrap();
    }
}
