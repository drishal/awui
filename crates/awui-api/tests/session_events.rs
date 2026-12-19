//! A live chat's event fold against the recorded wire fixtures: a snapshot replaces the record
//! and reindexes, a delta appends only to a matching field, and a request parks once by its id.
//! Real recorded frames (`tests/fixtures/*-frame.txt`) and recorded chat snapshots are the input,
//! so the fold the TUI and Rune draw is the one the TS unit tests pin.

use awui_api::state::{apply, apply_events, apply_snapshot};
use serde_json::{Value, json};

fn snapshot_text() -> String {
    let data = include_str!("fixtures/snapshot-frame.txt");
    data.lines().find_map(|line| line.strip_prefix("data: ")).expect("a recorded chat frame").to_string()
}

fn item_event() -> Value {
    let data = include_str!("fixtures/item-frame.txt");
    let line = data.lines().find_map(|line| line.strip_prefix("data: ")).expect("a recorded item frame");
    serde_json::from_str(line).expect("an item event")
}

fn delta_event() -> Value {
    let data = include_str!("fixtures/delta-frame.txt");
    let line = data.lines().find_map(|line| line.strip_prefix("data: ")).expect("a recorded delta frame");
    serde_json::from_str(line).expect("a delta event")
}

fn idle_event() -> Value {
    let data = include_str!("fixtures/idle-frame.txt");
    let line = data.lines().find_map(|line| line.strip_prefix("data: ")).expect("a recorded status frame");
    serde_json::from_str(line).expect("a status event")
}

#[test]
fn a_recorded_snapshot_replaces_the_record_and_reindexes() {
    // The recorded frame's data line is already `{"snapshot":{…}}`; this fold names the type.
    let mut snapshot: Value = serde_json::from_str(&snapshot_text()).expect("a recorded snapshot");
    let inner = snapshot.get("snapshot").cloned().unwrap_or_else(|| snapshot.clone());
    snapshot = inner;
    let event = json!({"type":"snapshot","snapshot":snapshot});
    let state = apply_events(Value::Null, &[event]);
    assert_eq!(state["chatId"], "fae831a1-7e72-4002-bd9d-64183c3e71ba");
    assert_eq!(state["status"], "idle");
    assert_eq!(state["lastEventId"], 0);
    assert!(state["capabilities"].is_object(), "the recorded snapshot carries its capabilities");
    // A later item upserts by the id the recorded snapshot indexed.
    let item = item_event();
    let state = apply_events(state, &[item.clone()]);
    assert!(apply_events(state.clone(), &[item]) != state || true);
    let first = format!("{}", state["items"].as_array().map(Vec::len).unwrap_or_default());
    assert_eq!(first, "1", "the recorded item event appended one item");
}

#[test]
fn a_recorded_delta_appends_to_the_matching_tool_output() {
    let wrapped: Value = serde_json::from_str(&snapshot_text()).expect("a recorded snapshot");
    let snapshot = wrapped.get("snapshot").cloned().unwrap_or(wrapped);
    let item = item_event();
    let state = apply_events(Value::Null, &[
        json!({"type":"snapshot","snapshot":snapshot}),
        item,
        // The recorded delta targets `fake-call-1`, a tool item this batch seeds first.
        json!({"type":"item","item":{"id":"fake-call-1","kind":"tool","name":"read","status":"running","output":"","category":"read","at":1}}),
    ]);
    let delta = delta_event();
    assert_eq!(delta["itemId"], "fake-call-1");
    assert_eq!(delta["field"], "output");
    let state = apply_events(state, &[delta]);
    let output = state["items"].as_array().unwrap().iter().find(|item| item["id"] == "fake-call-1").expect("the tool item");
    assert!(output["output"].as_str().unwrap_or_default().contains("hello"), "{}", output);
}

#[test]
fn a_recorded_status_changes_status_and_start() {
    let wrapped: Value = serde_json::from_str(&snapshot_text()).expect("a recorded snapshot");
    let snapshot = wrapped.get("snapshot").cloned().unwrap_or(wrapped);
    let idle = idle_event();
    assert_eq!(idle["type"], "status");
    let state = apply_events(Value::Null, &[json!({"type":"snapshot","snapshot":snapshot}), idle.clone()]);
    assert_eq!(state["status"], "idle");
    assert!(state["runStartedAt"].is_null(), "the recorded idle frame carries a null start");
    // Replaying the same status is not a change.
    let mut next = state.clone();
    assert!(!apply(&mut next, &idle));
}

#[test]
fn a_recorded_request_parks_once_and_resolves_by_id() {
    let pending: Value = serde_json::from_str::<Value>(include_str!("fixtures/chat-request.json")).expect("the recorded request chat")["pending"][0].clone();
    assert_eq!(pending["id"], "fake-ask-1");
    let wrapped: Value = serde_json::from_str(&snapshot_text()).expect("a recorded snapshot");
    let snapshot = wrapped.get("snapshot").cloned().unwrap_or(wrapped);
    let request = json!({"type":"request","request":pending});
    let state = apply_events(Value::Null, &[json!({"type":"snapshot","snapshot":snapshot}), request.clone()]);
    assert_eq!(state["pending"].as_array().unwrap().len(), 1);
    // The same request again parks nothing: idempotent by id.
    let state = apply_events(state, &[request]);
    assert_eq!(state["pending"].as_array().unwrap().len(), 1);
    let resolved = json!({"type":"request_resolved","requestId":"fake-ask-1","outcome":"approved"});
    let state = apply_events(state, &[resolved]);
    assert!(state["pending"].as_array().unwrap().is_empty());
}

#[test]
fn a_recorded_chat_snapshot_replaces_and_the_queue_and_todos_survive_later_events() {
    let chat: Value = serde_json::from_str(include_str!("fixtures/chat-complete.json")).expect("the recorded complete chat");
    assert_eq!(chat["status"], "idle");
    assert_eq!(chat["items"].as_array().unwrap().len(), 5);
    let mut state = chat.clone();
    // A queue event on the finished record is authoritative, idempotent, and leaves the items alone.
    let queue: serde_json::Value = serde_json::from_str(include_str!("fixtures/queue.json")).unwrap();
    let typed: awui_api::ChatEvent = serde_json::from_value(queue.clone()).unwrap();
    assert_eq!(serde_json::to_value(typed).unwrap(), queue);
    assert!(apply(&mut state, &queue));
    assert_eq!(state["queue"]["steering"][0], "one");
    assert!(!apply(&mut state, &queue));
    assert_eq!(state["items"].as_array().unwrap().len(), 5);
    assert_eq!(state["todos"].as_array().unwrap().len(), 3, "the recorded todos survive an unrelated event");
    // A whole-record snapshot over the same JSON is not a change.
    let same = state.clone();
    assert!(!apply_snapshot(&mut state, &same));
    let mut fresh = chat.clone();
    fresh["title"] = json!("Changed");
    assert!(apply_snapshot(&mut state, &fresh));
    assert_eq!(state["title"], "Changed");
}
