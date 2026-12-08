//! The client-side fold of a Board room's event stream, ported from `src/web/room-state.ts`.
//! A room's transcript is id-keyed and ordered by `seq`. Live items that arrive before their bot
//! record wait by invocation id, reconciling reconnects, settled runs, and older history without
//! duplication. Records and ChatItems remain wire JSON so newer protocol fields survive the fold.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

/// One room transcript and its live state.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomState {
    pub room_id: String,
    pub room: Value,
    /// Oldest first, at most one snapshot page plus any older history loaded.
    pub records: Vec<Value>,
    pub has_older: bool,
    /// Still drawn while it runs or waits; a settled turn lives in the transcript.
    pub active_turn: Option<Value>,
    /// Live items before their run has a record, in invocation insertion order.
    pub live: Map<String, Value>,
    pub queued: Vec<Value>,
    pub pending: Vec<Value>,
    pub usage: Value,
    pub last_event_id: i64,
    /// Why this room stopped streaming for good, or null while it is still open.
    pub gone: Option<String>,
}

/// The caps a room starts with when its server does not report them.
pub fn default_budgets() -> Value {
    json!({
        "maxDirectResponders": 4,
        "maxConsultRequests": 4,
        "maxInvocations": 8,
        "maxInvocationsPerMember": 3,
        "turnWallClockMs": 180_000,
        "queueMax": 20,
        "maxCost": null,
    })
}

/// Fill omitted fields in an older server's room budgets with the plan's defaults.
pub fn budgets_of(room: &Value) -> Value {
    let mut out = default_budgets().as_object().cloned().unwrap_or_default();
    if let Some(values) = room.get("budgets").and_then(Value::as_object) {
        for (key, value) in values { out.insert(key.clone(), value.clone()); }
    }
    Value::Object(out)
}

/// Whether a turn is still going, including a question and a stop in progress.
pub fn is_live_turn(turn: Option<&Value>) -> bool {
    matches!(turn.and_then(|turn| turn.get("state")).and_then(Value::as_str), Some("queued" | "running" | "waiting_for_user" | "stopping"))
}

/// Snapshot replaces the whole room. Its id comes from its own room, never a stale caller id.
pub fn room_state_from_snapshot(snapshot: &Value, room_id: &str) -> RoomState {
    RoomState {
        room_id: room_id.into(),
        room: snapshot["room"].clone(),
        records: snapshot["records"].as_array().cloned().unwrap_or_default(),
        has_older: snapshot["records"].as_array().is_some_and(|records| records.len() >= 100),
        active_turn: snapshot.get("activeTurn").filter(|turn| !turn.is_null()).cloned(),
        live: Map::new(),
        queued: snapshot["queued"].as_array().cloned().unwrap_or_default(),
        pending: snapshot["pending"].as_array().cloned().unwrap_or_default(),
        usage: snapshot["usage"].clone(),
        last_event_id: snapshot["lastEventId"].as_i64().unwrap_or_default(),
        gone: None,
    }
}

fn with_record(records: &[Value], record: &Value) -> Vec<Value> {
    let id = record["id"].as_str().unwrap_or_default();
    if let Some(at) = records.iter().position(|known| known["id"].as_str() == Some(id)) {
        let mut next = records.to_vec();
        next[at] = record.clone();
        return next;
    }
    let mut next = records.to_vec();
    let at = next.iter().rposition(|known| known["seq"].as_f64().unwrap_or_default() <= record["seq"].as_f64().unwrap_or_default()).map_or(0, |i| i + 1);
    next.insert(at, record.clone());
    next
}

fn live_run<'a>(records: &'a [Value], invocation_id: &str) -> Option<&'a Value> {
    for record in records.iter().rev() {
        if record["kind"].as_str() == Some("bot_run") && record["invocationId"].as_str() == Some(invocation_id) {
            return if record["status"].as_str() == Some("running") { Some(record) } else { None };
        }
    }
    None
}

fn settled_run(records: &[Value], invocation_id: &str) -> bool {
    records.iter().any(|record| record["kind"].as_str() == Some("bot_run") && record["invocationId"].as_str() == Some(invocation_id) && record["status"].as_str() != Some("running"))
}

fn replace_items(records: &[Value], invocation_id: &str, update: impl Fn(Vec<Value>) -> Vec<Value>) -> Option<Vec<Value>> {
    for at in (0..records.len()).rev() {
        let record = &records[at];
        if record["kind"].as_str() != Some("bot_run") || record["invocationId"].as_str() != Some(invocation_id) { continue; }
        if record["status"].as_str() != Some("running") { return None; }
        let mut next = records.to_vec();
        next[at]["items"] = Value::Array(update(record["items"].as_array().cloned().unwrap_or_default()));
        return Some(next);
    }
    None
}

fn with_item(items: &[Value], item: &Value) -> Vec<Value> {
    let id = item["id"].as_str().unwrap_or_default();
    if let Some(at) = items.iter().position(|known| known["id"].as_str() == Some(id)) {
        let mut next = items.to_vec();
        next[at] = item.clone();
        return next;
    }
    [items, core::slice::from_ref(item)].concat()
}

fn append_to_item(items: &[Value], target_id: &str, field: &str, append: &str) -> Vec<Value> {
    let mut next = items.to_vec();
    let mut touched = false;
    for item in &mut next {
        if item["id"].as_str() != Some(target_id) { continue; }
        let valid = match field {
            "output" => item["kind"].as_str() == Some("tool"),
            "text" | "thinking" => item["kind"].as_str() == Some("assistant"),
            _ => false,
        };
        if !valid { continue; }
        let current = item.get(field).and_then(Value::as_str).unwrap_or_default().to_string();
        item[field] = Value::String(current + append);
        touched = true;
    }
    // A delta cannot invent an item: its whole item event (or a snapshot) carries the content.
    if touched { next } else { items.to_vec() }
}

fn settle_running(records: &[Value], turn_id: &str, status: &str) -> Vec<Value> {
    records.iter().map(|record| {
        if record["kind"].as_str() == Some("bot_run") && record["turnId"].as_str() == Some(turn_id) && record["status"].as_str() == Some("running") {
            let mut settled = record.clone();
            settled["status"] = Value::String(status.into());
            settled
        } else { record.clone() }
    }).collect()
}

fn apply_one(mut state: RoomState, event: &Value) -> RoomState {
    let event_type = event["type"].as_str().unwrap_or_default();
    match event_type {
        "record" => {
            let mut record = event["record"].clone();
            if record["kind"].as_str() == Some("bot_run") && record["status"].as_str() == Some("running") {
                if let Some(pending) = state.live.get(record["invocationId"].as_str().unwrap_or_default()).and_then(Value::as_array) {
                    if !pending.is_empty() {
                        let mut items = pending.clone();
                        for item in record["items"].as_array().unwrap_or(&vec![]) { items = with_item(&items, item); }
                        record["items"] = Value::Array(items);
                    }
                }
                state.live.remove(record["invocationId"].as_str().unwrap_or_default());
            }
            state.records = with_record(&state.records, &record);
        }
        "item" => {
            let invocation_id = event["invocationId"].as_str().unwrap_or_default();
            if live_run(&state.records, invocation_id).is_some() {
                state.records = replace_items(&state.records, invocation_id, |items| with_item(&items, &event["item"])).unwrap_or(state.records);
            } else if !settled_run(&state.records, invocation_id) {
                let items = with_item(state.live.get(invocation_id).and_then(Value::as_array).unwrap_or(&vec![]), &event["item"]);
                state.live.insert(invocation_id.into(), Value::Array(items));
            }
        }
        "delta" => {
            let invocation_id = event["invocationId"].as_str().unwrap_or_default();
            let target_id = event["itemId"].as_str().unwrap_or_default();
            let field = event["field"].as_str().unwrap_or_default();
            let append = event["append"].as_str().unwrap_or_default();
            if live_run(&state.records, invocation_id).is_some() {
                state.records = replace_items(&state.records, invocation_id, |items| append_to_item(&items, target_id, field, append)).unwrap_or(state.records);
            } else if let Some(items) = state.live.get(invocation_id).cloned().filter(|_| !settled_run(&state.records, invocation_id)) {
                let items = append_to_item(items.as_array().unwrap_or(&vec![]), target_id, field, append);
                state.live.insert(invocation_id.into(), Value::Array(items));
            }
        }
        "turn" => {
            let turn = &event["turn"];
            let id = turn["id"].as_str().unwrap_or_default();
            state.queued.retain(|queued| queued["id"].as_str() != Some(id));
            let live = is_live_turn(Some(turn));
            state.active_turn = if live { Some(turn.clone()) } else { None };
            if !live {
                state.records = settle_running(&state.records, id, if turn["state"].as_str() == Some("failed") { "failed" } else { "stopped" });
            }
        }
        "queue" => state.queued = event["queued"].as_array().cloned().unwrap_or_default(),
        "request" => {
            if !state.pending.iter().any(|pending| pending["id"].as_str() == event["request"]["id"].as_str()) {
                state.pending.push(event["request"].clone());
            }
        }
        "request_resolved" => state.pending.retain(|pending| pending["id"].as_str() != event["requestId"].as_str()),
        "usage" => state.usage = event["usage"].clone(),
        "room" => state.room = event["room"].clone(),
        "disposed" => state.gone = event["reason"].as_str().map(Into::into),
        _ => {}
    }
    state
}

/// The snapshot's newest page is the truth; other events do nothing before a first snapshot.
pub fn apply_events(state: Option<&RoomState>, events: &[Value]) -> Option<RoomState> {
    let mut next = state.cloned();
    for event in events {
        if event["type"].as_str() == Some("snapshot") {
            let snapshot = &event["snapshot"];
            next = Some(room_state_from_snapshot(snapshot, snapshot["room"]["id"].as_str().unwrap_or_default()));
            continue;
        }
        if let Some(current) = next { next = Some(apply_one(current, event)); }
    }
    next
}

/// Prepend older records by id and sequence; a full page says more history may remain.
pub fn prepend_records(state: &RoomState, older: &[Value]) -> RoomState {
    let mut records = state.records.clone();
    for record in older { records = with_record(&records, record); }
    RoomState { records, has_older: older.len() >= 100, ..state.clone() }
}

/// The oldest record's sequence, for the history route's `before` cursor.
pub fn oldest_seq(state: &RoomState) -> Option<f64> { state.records.first().and_then(|record| record["seq"].as_f64()) }

/// Invocations streaming without a record yet, in insertion order.
pub fn live_invocations(state: &RoomState) -> Vec<Value> {
    state.live.iter().map(|(id, items)| json!({ "invocationId": id, "items": items })).collect()
}

/// A member by id, for transcript attribution.
pub fn find_member(room: Option<&Value>, member_id: &str) -> Option<Value> {
    room?.get("members")?.as_array()?.iter().find(|member| member["id"].as_str() == Some(member_id)).cloned()
}

#[cfg(test)]
#[cfg(test)]
mod tests {
    use super::*;

    fn snapshot(records: Vec<Value>) -> Value {
        json!({"room":{"id":"r1","name":"Stocks","members":[{"id":"a","name":"Atlas"}],"budgets":{"queueMax":5}},"records":records,"activeTurn":null,"queued":[],"pending":[],"usage":{"turns":0},"lastEventId":10})
    }
    fn run() -> Value {
        json!({"kind":"bot_run","id":"run1","seq":2,"at":2,"turnId":"t1","memberId":"a","invocationId":"inv1","status":"running","model":null,"items":[],"usage":null,"latencyMs":null})
    }
    fn assistant(text: &str) -> Value {
        json!({"kind":"assistant","id":"i1","text":text,"thinking":"","streaming":true})
    }
    fn seed(records: Vec<Value>) -> RoomState {
        apply_events(None, &[json!({"type":"snapshot","snapshot":snapshot(records)})]).unwrap()
    }
    fn fold(state: &RoomState, event: Value) -> RoomState { apply_events(Some(state), &[event]).unwrap() }

    #[test]
    fn defaults_and_snapshot_reconnect_preserve_the_wire_shape() {
        let state = seed(vec![]);
        assert_eq!(state.room_id, "r1");
        assert_eq!(budgets_of(&state.room)["queueMax"], 5);
        assert_eq!(budgets_of(&state.room)["maxInvocations"], 8);
        let next = fold(&state, json!({"type":"snapshot","snapshot":snapshot(vec![run()])}));
        assert_eq!(next.records.len(), 1);
        assert_eq!(next.last_event_id, 10);
        assert_eq!(find_member(Some(&next.room), "a").unwrap()["name"], "Atlas");
        assert_eq!(find_member(Some(&next.room), "missing"), None);
    }

    #[test]
    fn early_items_and_deltas_wait_for_their_record() {
        let mut state = seed(vec![]);
        state = fold(&state, json!({"type":"item","invocationId":"inv1","item":assistant("a")}));
        state = fold(&state, json!({"type":"delta","invocationId":"inv1","itemId":"i1","field":"text","append":"b"}));
        assert_eq!(live_invocations(&state)[0]["items"][0]["text"], "ab");
        state = fold(&state, json!({"type":"record","record":run()}));
        assert!(live_invocations(&state).is_empty());
        assert_eq!(state.records[0]["items"][0]["text"], "ab");
        state = fold(&state, json!({"type":"delta","invocationId":"inv1","itemId":"i1","field":"thinking","append":"plan"}));
        assert_eq!(state.records[0]["items"][0]["thinking"], "plan");
    }

    #[test]
    fn records_order_and_upsert_by_id() {
        let first = json!({"kind":"user","id":"u1","seq":5,"text":"hello"});
        let state = seed(vec![first]);
        let state = fold(&state, json!({"type":"record","record":{"kind":"user","id":"u2","seq":3,"text":"before"}}));
        assert_eq!(state.records.iter().map(|record| record["id"].as_str()).collect::<Vec<_>>(), [Some("u2"), Some("u1")]);
        assert_eq!(oldest_seq(&state), Some(3.0));
        let state = fold(&state, json!({"type":"record","record":run()}));
        let mut settled = run();
        settled["status"] = Value::String("stopped".into());
        let state = fold(&state, json!({"type":"record","record":settled}));
        assert_eq!(state.records.len(), 3);
        assert_eq!(state.records.iter().find(|record| record["id"] == "run1").unwrap()["status"], "stopped");
    }

    #[test]
    fn late_deltas_cannot_invent_items_or_change_settled_records() {
        let mut state = seed(vec![run()]);
        state = fold(&state, json!({"type":"delta","invocationId":"inv1","itemId":"missing","field":"text","append":"ghost"}));
        assert!(state.records[0]["items"].as_array().unwrap().is_empty());
        state = fold(&state, json!({"type":"item","invocationId":"inv1","item":assistant("done")}));
        state = fold(&state, json!({"type":"item","invocationId":"inv-other","item":assistant("not this run")}));
        assert!(live_invocations(&state).len() == 1);
        let mut done = run();
        done["status"] = Value::String("stopped".into());
        done["items"] = Value::Array(vec![assistant("safe")]);
        state = fold(&state, json!({"type":"record","record":done}));
        state = fold(&state, json!({"type":"delta","invocationId":"inv1","itemId":"i1","field":"text","append":"late"}));
        assert_eq!(state.records[0]["items"][0]["text"], "safe");
    }

    #[test]
    fn turn_settlement_stops_open_runs_and_clears_queue() {
        let mut state = seed(vec![run()]);
        state = fold(&state, json!({"type":"queue","queued":[{"id":"t1","state":"queued"}]}));
        state = fold(&state, json!({"type":"turn","turn":{"id":"t1","state":"running"}}));
        assert!(is_live_turn(state.active_turn.as_ref()));
        assert!(state.queued.is_empty());
        state = fold(&state, json!({"type":"turn","turn":{"id":"t1","state":"failed"}}));
        assert!(state.active_turn.is_none());
        assert_eq!(state.records[0]["status"], "failed");
    }

    #[test]
    fn requests_usage_and_disposal_follow_the_stream() {
        let mut state = seed(vec![]);
        for _ in 0..2 { state = fold(&state, json!({"type":"request","request":{"id":"inv1:q1"}})); }
        assert_eq!(state.pending.len(), 1);
        state = fold(&state, json!({"type":"request_resolved","requestId":"inv1:q1"}));
        assert!(state.pending.is_empty());
        state = fold(&state, json!({"type":"usage","usage":{"turns":2,"cost":0.02}}));
        assert_eq!(state.usage["turns"], 2);
        state = fold(&state, json!({"type":"disposed","reason":"archived"}));
        assert_eq!(state.gone.as_deref(), Some("archived"));
    }

    #[test]
    fn older_records_prepend_without_duplication() {
        let record = json!({"kind":"user","id":"u3","seq":3,"text":"current"});
        let state = seed(vec![record.clone()]);
        let older = vec![json!({"kind":"user","id":"u1","seq":1}), json!({"kind":"user","id":"u2","seq":2}), record];
        let next = prepend_records(&state, &older);
        assert_eq!(next.records.len(), 3);
        assert!(!next.has_older);
        let full: Vec<Value> = (0..100).map(|i| json!({"kind":"user","id":format!("u{i}"),"seq":i})).collect();
        assert!(prepend_records(&seed(vec![]), &full).has_older);
        assert!(room_state_from_snapshot(&snapshot(full), "r1").has_older);
    }
}
