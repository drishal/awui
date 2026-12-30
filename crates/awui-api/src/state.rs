//! The chat event-stream fold over the wire's own JSON, ported from `src/web/chat-state.ts`.
//! Reconcile by the first item id: snapshots replace their record, later items update in place,
//! and deltas append only to the matching assistant or tool field. Unknown fields and events stay
//! as wire JSON. Sans IO: a transport supplies the frames, a view draws the record; this module
//! is the one fold every native client shares, so the TUI, Rune and a future wasm build stay
//! behaviourally identical.

use serde_json::{Value, json};

/// A whole chat snapshot and an optional disposal reason, as the server's own JSON.
pub type ChatState = Value;

/// The first item with this id: reconcile-by-first-id, as the web fold does. A linear walk with no
/// allocation, so a streamed token costs a scan of ids rather than a rebuilt index of the whole chat.
fn position(state: &Value, id: &str) -> Option<usize> {
    state["items"].as_array()?.iter().position(|item| item["id"].as_str() == Some(id))
}

/// Set one field; true when it differs, so a repeat event redraws nothing.
fn set(state: &mut Value, key: &str, value: &Value) -> bool {
    if state.get(key) == Some(value) { return false; }
    state[key] = value.clone();
    true
}

fn push_context_point(history: &mut Vec<Value>, context: &Value) -> bool {
    if context.is_null() || (context.get("percent").filter(|value| !value.is_null()).is_none() && context.get("tokens").filter(|value| !value.is_null()).is_none()) { return false; }
    history.push(json!({"percent":context.get("percent").cloned().unwrap_or(Value::Null),"tokens":context.get("tokens").cloned().unwrap_or(Value::Null)}));
    if history.len() > 200 { history.drain(..history.len() - 200); }
    true
}

fn array_mut<'a>(state: &'a mut Value, key: &str) -> &'a mut Vec<Value> {
    if !state[key].is_array() { state[key] = Value::Array(Vec::new()); }
    state[key].as_array_mut().expect("just made an array")
}

/// Fold one event into the record in place; true when it changed something. In place matters: the
/// native clients fold every streamed token on their UI thread, and a copy of the whole chat per
/// token made a long transcript cost its own size on each one.
fn fold(state: &mut ChatState, event: &Value) -> bool {
    let kind = event["type"].as_str().unwrap_or_default();
    if kind == "snapshot" {
        if *state == event["snapshot"] { return false; }
        *state = event["snapshot"].clone();
        return true;
    }
    if state.is_null() { return false; }
    match kind {
        "item" => {
            let item = &event["item"];
            match position(state, item["id"].as_str().unwrap_or_default()) {
                Some(at) => {
                    if state["items"][at] == *item { return false; }
                    state["items"][at] = item.clone();
                }
                None => array_mut(state, "items").push(item.clone()),
            }
            true
        }
        "delta" => {
            let Some(at) = position(state, event["itemId"].as_str().unwrap_or_default()) else { return false; };
            let field = event["field"].as_str().unwrap_or_default();
            let item = &mut state["items"][at];
            let valid = (item["kind"].as_str() == Some("assistant") && matches!(field, "text" | "thinking")) || (item["kind"].as_str() == Some("tool") && field == "output");
            let append = event["append"].as_str().unwrap_or_default();
            if !valid { return false; }
            match &mut item[field] {
                Value::String(text) => { if append.is_empty() { return false; } text.push_str(append) }
                slot => *slot = Value::String(append.into()),
            }
            true
        }
        "status" => set(state, "status", &event["status"]) | set(state, "runStartedAt", &event["runStartedAt"]),
        "queue" => set(state, "queue", &event["queue"]),
        "config" => set(state, "config", &event["config"]),
        "title" => set(state, "title", &event["title"]) | set(state, "sessionId", &event["sessionId"]),
        "request" => {
            let id = event["request"]["id"].as_str().unwrap_or_default();
            if state["pending"].as_array().is_some_and(|pending| pending.iter().any(|request| request["id"].as_str() == Some(id))) { return false; }
            array_mut(state, "pending").push(event["request"].clone());
            true
        }
        "request_resolved" => {
            let id = event["requestId"].as_str().unwrap_or_default();
            let pending = array_mut(state, "pending");
            let before = pending.len();
            pending.retain(|request| request["id"].as_str() != Some(id));
            pending.len() != before
        }
        "extension_status" => {
            let key = event["key"].as_str().unwrap_or_default();
            if !state["extensionStatus"].is_object() { state["extensionStatus"] = json!({}); }
            let status = state["extensionStatus"].as_object_mut().expect("just made an object");
            if event["text"].is_null() { status.remove(key).is_some() } else if status.get(key) == Some(&event["text"]) { false } else { status.insert(key.into(), event["text"].clone()); true }
        }
        "context" => {
            // The middle of a run, or another window over the same tokens: the figure moves, the per-turn history does not.
            set(state, "context", &event["context"]) | (event["interim"] != true && push_context_point(array_mut(state, "contextHistory"), &event["context"]))
        }
        "suggestion" => set(state, "suggestion", &event["text"]),
        "viewers" => set(state, "viewers", &event["viewers"]),
        "usage" => set(state, "usage", &event["usage"]),
        "todos" => set(state, "todos", &event["todos"]),
        "side_chats" => set(state, "sideChats", &event["sideChats"]),
        "checkpoints" => set(state, "checkpoints", &event["turns"]),
        "chain" => set(state, "chain", &event["chain"]) | set(state, "chainPaused", &event["paused"]),
        "plan" => {
            if event["plan"].is_null() { state.as_object_mut().is_some_and(|object| object.remove("plan").is_some()) } else { set(state, "plan", &event["plan"]) }
        }
        "task" => {
            let tasks = array_mut(state, "delegated");
            let id = event["task"]["id"].as_str().unwrap_or_default();
            match tasks.iter().position(|task| task["id"].as_str() == Some(id)) {
                Some(at) if tasks[at] == event["task"] => return false,
                Some(at) => tasks[at] = event["task"].clone(),
                None => tasks.insert(0, event["task"].clone()),
            }
            tasks.truncate(20);
            true
        }
        "disposed" => set(state, "status", &Value::String("disposed".into())) | set(state, "gone", &event["reason"]),
        _ => false,
    }
}

/// Fold one wire event into the record in place; true when it changed something. Unknown events are not
/// an error: a newer server may send kinds this fold has not learned, and they leave the record as it was.
pub fn apply(state: &mut Value, event: &Value) -> bool {
    fold(state, event)
}

/// The first item an applied event may have changed, for a reader that keeps what it made of the ones before;
/// `None` when it touched no item.
pub fn first_changed(state: &Value, event: &Value) -> Option<usize> {
    match event["type"].as_str()? {
        "snapshot" => Some(0),
        "item" => position(state, event["item"]["id"].as_str().unwrap_or_default()),
        "delta" => position(state, event["itemId"].as_str().unwrap_or_default()),
        _ => None,
    }
}

/// Apply a batch in order. Non-snapshot events before the first snapshot leave state null.
pub fn apply_events(mut state: ChatState, events: &[Value]) -> ChatState {
    for event in events { fold(&mut state, event); }
    state
}

/// Replace the whole record with an incoming snapshot, including the extension fields a remote
/// proxy carries (`computer`, `link`); true when it differs. A refreshed snapshot is the
/// authority that clears a prior offline banner.
pub fn apply_snapshot(state: &mut Value, incoming: &Value) -> bool {
    if *state == *incoming { return false; }
    *state = incoming.clone();
    true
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
        state = apply_events(state, &[event("context", json!({"context":{"tokens":9,"window":5},"interim":true}))]);
        assert_eq!((state["context"]["window"].as_u64(), state["contextHistory"].as_array().unwrap().len()), (Some(5), 2));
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
