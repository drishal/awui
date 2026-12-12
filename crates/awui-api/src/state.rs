//! The chat event-stream fold over the wire's own JSON, ported from `src/web/chat-state.ts`.
//! Reconcile by the first item id: snapshots replace their record, later items update in place,
//! and deltas append only to the matching assistant or tool field. Unknown fields and events stay
//! as wire JSON. Sans IO: a transport supplies the frames, a view draws the record; this module
//! is the one fold every native client shares, so the TUI, Rune and a future wasm build stay
//! behaviourally identical.

use serde_json::{Value, json};
use std::collections::HashMap;

/// A whole chat snapshot and an optional disposal reason, as the server's own JSON.
pub type ChatState = Value;

fn index_items(index: &mut HashMap<String, usize>, items: &[Value]) {
    index.clear();
    for (i, item) in items.iter().enumerate() {
        if let Some(id) = item["id"].as_str().filter(|id| !index.contains_key(*id)) { index.insert(id.into(), i); }
    }
}

fn replace_item(items: &[Value], item: &Value, index: &mut HashMap<String, usize>) -> Vec<Value> {
    let id = item["id"].as_str().unwrap_or_default();
    let at = index.get(id).copied();
    match at {
        Some(at) => {
            let mut next = items.to_vec();
            if let Some(slot) = next.get_mut(at) { *slot = item.clone(); }
            next
        }
        None => {
            index.insert(id.into(), items.len());
            [items, core::slice::from_ref(item)].concat()
        }
    }
}

fn push_context_point(history: &[Value], context: &Value) -> Vec<Value> {
    if context.is_null() || (context.get("percent").filter(|value| !value.is_null()).is_none() && context.get("tokens").filter(|value| !value.is_null()).is_none()) { return history.to_vec(); }
    let point = json!({"percent":context.get("percent").cloned().unwrap_or(Value::Null),"tokens":context.get("tokens").cloned().unwrap_or(Value::Null)});
    let mut next = [history, core::slice::from_ref(&point)].concat();
    if next.len() > 200 { next = next.split_off(next.len() - 200); }
    next
}

fn fold(state: ChatState, event: &Value, index: &mut HashMap<String, usize>) -> ChatState {
    let kind = event["type"].as_str().unwrap_or_default();
    if kind == "snapshot" {
        index_items(index, event["snapshot"]["items"].as_array().map(Vec::as_slice).unwrap_or_default());
        return event["snapshot"].clone();
    }
    if state.is_null() { return state; }
    let mut next = state.clone();
    match kind {
        "item" => {
            let items = replace_item(next["items"].as_array().unwrap_or(&vec![]), &event["item"], index);
            next["items"] = Value::Array(items);
        }
        "delta" => {
            let id = event["itemId"].as_str().unwrap_or_default();
            let Some(&at) = index.get(id) else { return state; };
            let item = &state["items"][at];
            let field = event["field"].as_str().unwrap_or_default();
            let valid = (item["kind"].as_str() == Some("assistant") && matches!(field, "text" | "thinking")) || (item["kind"].as_str() == Some("tool") && field == "output");
            if !valid { return state; }
            let text = item.get(field).and_then(Value::as_str).unwrap_or_default();
            next["items"][at][field] = Value::String(format!("{text}{}", event["append"].as_str().unwrap_or_default()));
        }
        "status" => {
            next["status"] = event["status"].clone();
            next["runStartedAt"] = event["runStartedAt"].clone();
        }
        "queue" => next["queue"] = event["queue"].clone(),
        "config" => next["config"] = event["config"].clone(),
        "title" => {
            next["title"] = event["title"].clone();
            next["sessionId"] = event["sessionId"].clone();
        }
        "request" => {
            let id = event["request"]["id"].as_str().unwrap_or_default();
            if next["pending"].as_array().is_some_and(|pending| pending.iter().any(|request| request["id"].as_str() == Some(id))) { return state; }
            let mut pending = next["pending"].as_array().cloned().unwrap_or_default();
            pending.push(event["request"].clone());
            next["pending"] = Value::Array(pending);
        }
        "request_resolved" => {
            let id = event["requestId"].as_str().unwrap_or_default();
            next["pending"] = Value::Array(next["pending"].as_array().unwrap_or(&vec![]).iter().filter(|request| request["id"].as_str() != Some(id)).cloned().collect());
        }
        "extension_status" => {
            let key = event["key"].as_str().unwrap_or_default();
            let mut status = next["extensionStatus"].as_object().cloned().unwrap_or_default();
            if event["text"].is_null() { status.remove(key); } else { status.insert(key.into(), event["text"].clone()); }
            next["extensionStatus"] = Value::Object(status);
        }
        "context" => {
            next["context"] = event["context"].clone();
            let history = push_context_point(next["contextHistory"].as_array().unwrap_or(&vec![]), &event["context"]);
            next["contextHistory"] = Value::Array(history);
        }
        "viewers" => next["viewers"] = event["viewers"].clone(),
        "usage" => next["usage"] = event["usage"].clone(),
        "todos" => next["todos"] = event["todos"].clone(),
        "side_chats" => next["sideChats"] = event["sideChats"].clone(),
        "checkpoints" => next["checkpoints"] = event["turns"].clone(),
        "chain" => {
            next["chain"] = event["chain"].clone();
            next["chainPaused"] = event["paused"].clone();
        }
        "plan" => {
            if event["plan"].is_null() { if let Some(object) = next.as_object_mut() { object.remove("plan"); } } else { next["plan"] = event["plan"].clone(); }
        }
        "task" => {
            let mut tasks = next["delegated"].as_array().cloned().unwrap_or_default();
            let id = event["task"]["id"].as_str().unwrap_or_default();
            if let Some(at) = tasks.iter().position(|task| task["id"].as_str() == Some(id)) { tasks[at] = event["task"].clone(); } else { tasks.insert(0, event["task"].clone()); }
            tasks.truncate(20);
            next["delegated"] = Value::Array(tasks);
        }
        "disposed" => {
            next["status"] = Value::String("disposed".into());
            next["gone"] = event["reason"].clone();
        }
        _ => return state,
    }
    next
}

/// Fold one wire event into the record in place; true when it changed something. Unknown events are not
/// an error: a newer server may send kinds this fold has not learned, and they leave the record as it was.
pub fn apply(state: &mut Value, event: &Value) -> bool {
    let next = fold(state.clone(), event, &mut index_of(state));
    if next == *state { return false; }
    *state = next;
    true
}

/// Apply a batch in order. Non-snapshot events before the first snapshot leave state null.
pub fn apply_events(state: ChatState, events: &[Value]) -> ChatState {
    let mut index = index_of(&state);
    let mut next = state;
    for event in events { next = fold(next, event, &mut index); }
    next
}

/// Replace the whole record with an incoming snapshot, including the extension fields a remote
/// proxy carries (`computer`, `link`); true when it differs. A refreshed snapshot is the
/// authority that clears a prior offline banner.
pub fn apply_snapshot(state: &mut Value, incoming: &Value) -> bool {
    if *state == *incoming { return false; }
    *state = incoming.clone();
    true
}

fn index_of(state: &Value) -> HashMap<String, usize> {
    let mut index = HashMap::new();
    if let Some(items) = state["items"].as_array() { index_items(&mut index, items); }
    index
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snapshot() -> Value {
        json!({"chatId":"parent","items":[],"pending":[],"contextHistory":[],"status":"idle","lastEventId":0})
    }
    fn seed(delegated: Option<Vec<Value>>) -> Value {
        let mut state = snapshot();
        if let Some(tasks) = delegated { state["delegated"] = Value::Array(tasks); }
        apply_events(Value::Null, &[json!({"type":"snapshot","snapshot":state})])
    }
    fn event(kind: &str, extra: Value) -> Value {
        let mut object = json!({"type":kind});
        object.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        object
    }

    #[test]
    fn item_upsert_and_field_delta_follow_first_id() {
        let mut state = snapshot();
        state["items"] = json!([{"id":"same","kind":"assistant","text":"old"},{"id":"same","kind":"assistant","text":"shadow"}]);
        state = apply_events(state, &[
            event("item", json!({"item":{"id":"same","kind":"assistant","text":"new"}})),
            event("delta", json!({"itemId":"same","field":"text","append":"!"})),
            event("delta", json!({"itemId":"missing","field":"text","append":"ghost"})),
        ]);
        assert_eq!(state["items"][0]["text"], "new!");
        assert_eq!(state["items"][1]["text"], "shadow");
        state = apply_events(state, &[
            event("item", json!({"item":{"id":"tool","kind":"tool","output":"","streaming":true}})),
            event("delta", json!({"itemId":"tool","field":"output","append":"result"})),
            event("delta", json!({"itemId":"tool","field":"text","append":"ignored"})),
        ]);
        assert_eq!(state["items"][2]["output"], "result");
    }

    #[test]
    fn snapshots_reindex_and_before_snapshot_stays_null() {
        let mut state = snapshot();
        state["items"] = json!([{"id":"old","kind":"assistant","text":"a"}]);
        state = apply_events(state, &[event("snapshot", json!({"snapshot":{"chatId":"fresh","items":[{"id":"new","kind":"assistant","text":"b"}]}}))]);
        state = apply_events(state, &[event("delta", json!({"itemId":"new","field":"text","append":"!"}))]);
        assert_eq!(state["items"][0]["text"], "b!");
        assert!(apply_events(Value::Null, &[event("status", json!({"status":"running","runStartedAt":1}))]).is_null());
    }

    #[test]
    fn delegated_tasks_replace_in_place_new_first_and_bound() {
        let task = |id: &str| json!({"id":id,"parentChatId":"parent","childChatId":format!("child-{id}"),"state":"working"});
        let mut state = seed(Some(vec![task("b"), task("a")]));
        state = apply_events(state, &[event("task", json!({"task":{"id":"a","state":"done"}}))]);
        assert_eq!(state["delegated"].as_array().unwrap().iter().map(|task| task["id"].as_str().unwrap()).collect::<Vec<_>>(), ["b", "a"]);
        assert_eq!(state["delegated"][1]["state"], "done");
        state = apply_events(state, &[event("task", json!({"task":task("c")}))]);
        assert_eq!(state["delegated"].as_array().unwrap().iter().map(|task| task["id"].as_str().unwrap()).collect::<Vec<_>>(), ["c", "b", "a"]);
        let mut bare = seed(None);
        for i in 0..25 { bare = apply_events(bare, &[event("task", json!({"task":task(&format!("t{i}"))}))]); }
        assert_eq!(bare["delegated"].as_array().unwrap().len(), 20);
        assert_eq!(bare["delegated"][0]["id"], "t24");
    }

    #[test]
    fn context_history_only_grows_for_a_numeric_reading() {
        let mut state = snapshot();
        state = apply_events(state, &[
            event("context", json!({"context":{"tokens":12,"percent":null}})),
            event("context", json!({"context":{"tokens":null,"percent":null}})),
            event("context", json!({"context":null})),
            event("context", json!({"context":{"tokens":null,"percent":12.5}})),
        ]);
        assert_eq!(state["contextHistory"].as_array().unwrap().len(), 2);
        assert_eq!(state["contextHistory"][1]["percent"], 12.5);
        for i in 0..205 { state = apply_events(state, &[event("context", json!({"context":{"tokens":i}}))]); }
        assert_eq!(state["contextHistory"].as_array().unwrap().len(), 200);
        assert_eq!(state["contextHistory"][0]["tokens"], 5);
    }

    #[test]
    fn requests_config_and_live_metadata_fold_independently() {
        let mut state = snapshot();
        let event = |kind: &str, data: Value| self::event(kind, data);
        state = apply_events(state, &[
            event("status", json!({"status":"running","runStartedAt":1000})),
            event("queue", json!({"queue":{"steering":["wait"]}})),
            event("config", json!({"config":{"model":"m"}})),
            event("title", json!({"title":"Renamed","sessionId":"pi:new"})),
            event("extension_status", json!({"key":"x","text":"on"})),
            event("viewers", json!({"viewers":3})),
            event("usage", json!({"usage":{"turns":2}})),
            event("todos", json!({"todos":[{"text":"work"}]})),
            event("side_chats", json!({"sideChats":[{"id":"side"}]})),
            event("checkpoints", json!({"turns":[1,3]})),
            event("chain", json!({"chain":[],"paused":"stopped"})),
            event("plan", json!({"plan":{"title":"Plan"}})),
        ]);
        assert_eq!(state["runStartedAt"], 1000);
        assert_eq!(state["queue"]["steering"][0], "wait");
        assert_eq!(state["config"]["model"], "m");
        assert_eq!(state["sessionId"], "pi:new");
        assert_eq!(state["extensionStatus"]["x"], "on");
        assert_eq!(state["viewers"], 3);
        assert_eq!(state["sideChats"][0]["id"], "side");
        assert_eq!(state["checkpoints"][0], 1);
        assert_eq!(state["plan"]["title"], "Plan");
        state = apply_events(state, &[
            event("request", json!({"request":{"id":"q1"}})),
            event("request", json!({"request":{"id":"q1"}})),
        ]);
        assert_eq!(state["pending"].as_array().unwrap().len(), 1);
        state = apply_events(state, &[event("request_resolved", json!({"requestId":"q1"}))]);
        assert!(state["pending"].as_array().unwrap().is_empty());
        state = apply_events(state, &[event("extension_status", json!({"key":"x","text":null}))]);
        assert!(state["extensionStatus"].get("x").is_none());
        state = apply_events(state, &[event("plan", json!({"plan":null}))]);
        assert!(state.get("plan").is_none());
        state = apply_events(state, &[event("disposed", json!({"reason":"closed"}))]);
        assert_eq!(state["status"], "disposed");
        assert_eq!(state["gone"], "closed");
    }

    #[test]
    fn unknown_events_do_not_change_the_record() {
        let state = seed(None);
        assert_eq!(apply_events(state.clone(), &[event("future", json!({"value":1}))]), state);
    }

    #[test]
    fn one_event_apply_reports_only_real_changes() {
        let mut state = seed(None);
        assert!(apply(&mut state, &event("status", json!({"status":"running","runStartedAt":5}))));
        assert_eq!(state["runStartedAt"], 5);
        // The same status again is not a change.
        assert!(!apply(&mut state, &event("status", json!({"status":"running","runStartedAt":5}))));
        // A queue event is authoritative and idempotent for the same rows.
        assert!(apply(&mut state, &event("queue", json!({"queue":{"steering":["s"],"followUp":[]}}))));
        assert!(!apply(&mut state, &event("queue", json!({"queue":{"steering":["s"],"followUp":[]}}))));
        assert!(!apply(&mut state, &event("future", json!({"kept":true}))));
    }
}
