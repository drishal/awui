//! One live chat on a running server: the snapshot kept as JSON, the events folded into it, and the sends.
//!
//! `awui-client` owns the wire (blocking HTTP, a reconnecting SSE thread on a channel). This module keeps one
//! chat's record the way the web's reducer does, only as the server's own JSON, so `fold::fold` reads exactly
//! what it reads from a recorded fixture: a snapshot replaces it, an item upserts by id, a delta appends to a
//! field, a status or a request changes `status` and `pending`. `drain` is called once a frame and says whether
//! anything changed; nothing here blocks the UI thread except the three sends, which are one small POST each.

use std::sync::mpsc::Receiver;

use awui_client::{ChatEvent, Client, InteractionAnswer, QueueState, StopHandle, StreamEvent, spawn_chat_stream};
use serde_json::Value;
#[cfg(test)]
use serde_json::json;

pub struct Session {
    pub base: String,
    pub chat_id: String,
    client: Client,
    rx: Receiver<StreamEvent>,
    _stop: StopHandle,
    /// The chat as the server's JSON: `items`, `pending`, `status`, `title`, `queue`, `config`.
    pub value: Value,
    /// Why the stream is not live ("reconnecting in 2s"), for a notice; empty while it is.
    pub note: String,
}

impl Session {
    /// Read the chat once, then follow it. The stream's own first frame is a snapshot, so a failure of the
    /// stream leaves the first read on screen rather than nothing.
    pub fn open(base: &str, chat_id: &str) -> Result<Session, String> {
        let client = Client::new(base).map_err(|e| e.to_string())?;
        let snapshot = client.get_chat(chat_id).map_err(|e| e.to_string())?;
        let value = serde_json::to_value(&snapshot).map_err(|e| e.to_string())?;
        let (rx, stop) = spawn_chat_stream(base, chat_id, None);
        Ok(Session { base: base.to_string(), chat_id: chat_id.to_string(), client, rx, _stop: stop, value, note: String::new() })
    }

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
        let mut changed = false;
        while let Ok(event) = self.rx.try_recv() {
            match event {
                StreamEvent::Snapshot { snapshot, .. } => {
                    if let Ok(v) = serde_json::to_value(&*snapshot) {
                        self.value = v;
                        changed = true;
                    }
                }
                StreamEvent::Event { event, .. } => changed |= apply(&mut self.value, &event),
                StreamEvent::Connected { .. } => self.note.clear(),
                StreamEvent::Reconnecting { delay } => self.note = format!("reconnecting in {}s", delay.as_secs().max(1)),
                StreamEvent::Error(e) => self.note = e.to_string(),
                StreamEvent::Heartbeat | StreamEvent::Finished => {}
            }
        }
        changed
    }
    /// Only the cloneable HTTP handle leaves the UI thread; the live stream does not.
    pub fn file_client(&self) -> Option<(Client, String)> {
        let workspace = self.value.get("workspace").and_then(|w| w.get("id")).and_then(Value::as_str)?.to_string();
        Some((self.client.clone(), workspace))
    }

    pub fn running(&self) -> bool {
        self.value.get("status").and_then(Value::as_str).is_some_and(|s| s == "running")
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

    /// Answer a request: a plain approval as the confirm it was asked as, a select by its chosen option.
    pub fn answer(&self, request_id: &str, choice: Answer) -> Result<(), String> {
        let kind = self
            .value
            .get("pending")
            .and_then(Value::as_array)
            .and_then(|list| list.iter().find(|r| r.get("id").and_then(Value::as_str) == Some(request_id)))
            .and_then(|r| r.get("kind").and_then(Value::as_str))
            .unwrap_or("confirm")
            .to_string();
        let answer = match (kind.as_str(), choice) {
            ("confirm", Answer::Approve) => InteractionAnswer::Confirm { confirmed: true },
            ("confirm", Answer::Deny) => InteractionAnswer::Confirm { confirmed: false },
            (_, Answer::Approve) => InteractionAnswer::Select { value: "Approve".into() },
            (_, Answer::Deny) => InteractionAnswer::Select { value: "Deny".into() },
            (_, Answer::Choice(value)) => InteractionAnswer::Select { value },
        };
        self.client.answer_request(&self.chat_id, request_id, &answer).map_err(|e| e.to_string())
    }


    /// A fixture record whose action client targets `base`. Its unused event listener cannot consume a scripted action response.
    #[doc(hidden)]
    pub fn recorded(base: &str, chat_id: &str, value: Value) -> Session {
        let client = Client::new(base).expect("test client");
        // No live chat is meant to feed this fixture; the action server follows no SSE transport.
        let (rx, _stop) = spawn_chat_stream("http://127.0.0.1:9", chat_id, None);
        Session { base: base.into(), chat_id: chat_id.into(), client, rx, _stop, value, note: String::new() }
    }

    /// A bounded action client without copying the stream or its receiver onto another thread.
    #[doc(hidden)]
    pub fn action_client(&self) -> (Client, String) {
        (self.client.clone(), self.chat_id.clone())
    }
}


/// What the person pressed on a request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    Approve,
    Deny,
    Choice(String),
}

/// Fold one event into the record; true when it changed something. Unknown events are not an error: a newer server
/// may send kinds this client has not learned, and they leave the record as it was.
pub fn apply(value: &mut Value, event: &ChatEvent) -> bool {
    let Ok(wire) = serde_json::to_value(event) else { return false };
    // The golden-tested port owns every event rule: item ids, task bounds, context history and disposal.
    // Keeping a second partial switch here would make a live session older than its own stream.
    let next = crate::chat_state::apply_events(value.clone(), std::slice::from_ref(&wire));
    if next == *value { return false; }
    *value = next;
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(v: Value) -> ChatEvent {
        serde_json::from_value(v).expect("a chat event")
    }

    fn event(kind: &str, data: Value) -> ChatEvent {
        let mut value = json!({"type":kind});
        value.as_object_mut().unwrap().extend(data.as_object().unwrap().clone());
        ev(value)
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
        session.replace_queue(&QueueState { steering: vec!["steer".into()], follow_up: vec!["after".into()] }).expect("replace");
        session.send_now("and now").expect("send now");
        requests.join().expect("requests");
        let requests = actual.lock().unwrap();
        assert!(requests[0].starts_with("PUT /api/chats/chat%2Fone/queue "), "{}", requests[0]);
        assert!(requests[0].ends_with(r#"{"steering":["steer"],"followUp":["after"]}"#), "{}", requests[0]);
        assert!(requests[1].starts_with("POST /api/chats/chat%2Fone/messages "), "{}", requests[1]);
        assert!(requests[1].ends_with(r#"{"text":"and now","mode":"stopAndSend"}"#), "{}", requests[1]);
    }
}
