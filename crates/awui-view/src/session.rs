//! One live chat on a running server: the snapshot kept as JSON, the events folded into it, and the sends.
//!
//! `awui-client` owns the wire (blocking HTTP, a reconnecting SSE thread on a channel). This module keeps one
//! chat's record the way the web's reducer does, only as the server's own JSON, so `fold::fold` reads exactly
//! what it reads from a recorded fixture: a snapshot replaces it, an item upserts by id, a delta appends to a
//! field, a status or a request changes `status` and `pending`. `drain` is called once a frame and says whether
//! anything changed; nothing here blocks the UI thread except the three sends, which are one small POST each.

use std::sync::mpsc::Receiver;

use awui_client::{ChatEvent, Client, InteractionAnswer, StopHandle, StreamEvent, spawn_chat_stream};
use serde_json::{Value, json};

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
    let Ok(Value::Object(ev)) = serde_json::to_value(event) else { return false };
    let Some(root) = value.as_object_mut() else { return false };
    match ev.get("type").and_then(Value::as_str).unwrap_or("") {
        "snapshot" => {
            if let Some(snap) = ev.get("snapshot") {
                *value = snap.clone();
                return true;
            }
            false
        }
        "item" => {
            let Some(item) = ev.get("item") else { return false };
            let id = item.get("id").and_then(Value::as_str).unwrap_or("");
            let items = root.entry("items").or_insert_with(|| json!([]));
            let Some(list) = items.as_array_mut() else { return false };
            match list.iter_mut().find(|i| i.get("id").and_then(Value::as_str) == Some(id)) {
                Some(slot) => *slot = item.clone(),
                None => list.push(item.clone()),
            }
            true
        }
        "delta" => {
            let (Some(id), Some(field), Some(add)) = (ev.get("itemId").or_else(|| ev.get("item_id")).and_then(Value::as_str), ev.get("field").and_then(Value::as_str), ev.get("append").and_then(Value::as_str)) else {
                return false;
            };
            let Some(item) = root.get_mut("items").and_then(Value::as_array_mut).and_then(|l| l.iter_mut().find(|i| i.get("id").and_then(Value::as_str) == Some(id))) else {
                return false;
            };
            let current = item.get(field).and_then(Value::as_str).unwrap_or("").to_string();
            item[field] = Value::String(current + add);
            true
        }
        "status" => {
            if let Some(s) = ev.get("status") {
                root.insert("status".into(), s.clone());
            }
            if let Some(started) = ev.get("runStartedAt").or_else(|| ev.get("run_started_at")) {
                root.insert("runStartedAt".into(), started.clone());
            }
            if let Some(p) = ev.get("pending").filter(|p| p.is_array()) {
                root.insert("pending".into(), p.clone());
            }
            true
        }
        "queue" | "config" | "title" => {
            for key in ["queue", "config", "title"] {
                if let Some(v) = ev.get(key) {
                    root.insert(key.into(), v.clone());
                }
            }
            true
        }
        "request" => {
            let Some(request) = ev.get("request") else { return false };
            let pending = root.entry("pending").or_insert_with(|| json!([]));
            if let Some(list) = pending.as_array_mut() {
                let id = request.get("id").and_then(Value::as_str).unwrap_or("");
                list.retain(|r| r.get("id").and_then(Value::as_str) != Some(id));
                list.push(request.clone());
            }
            true
        }
        "request_resolved" => {
            let id = ev.get("requestId").or_else(|| ev.get("request_id")).and_then(Value::as_str).unwrap_or("");
            if let Some(list) = root.get_mut("pending").and_then(Value::as_array_mut) {
                list.retain(|r| r.get("id").and_then(Value::as_str) != Some(id));
            }
            true
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(v: Value) -> ChatEvent {
        serde_json::from_value(v).expect("a chat event")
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
}
