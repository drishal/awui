//! Runtime proof for CHAT-01b slice 2: process-fold parity. One call is its own card with no
//! head; a live fold's head words the working phase, keeps its icon stack while open, wears the
//! amber dot while waiting, and can be shut onto its live-thought pill; the counts chip repeats
//! the turn's changes while it runs. Driven through the real fold from recorded snapshots.

use rune::Runtime;
use serde_json::{Value, json};

use crate::State;

fn runtime_with_snapshot(snapshot: Value) -> Runtime<State> {
    let folded = awui_view::fold::fold(&snapshot);
    let mut s = State::new();
    s.player.no_stream = true;
    s.ledger.merge(&mut s.turns_drawn, &folded.turns);
    s.compacting = folded.compacting;
    s.working = folded.working;
    *s.source = folded.source.clone();
    s.turns = folded.turns;
    s.session = Some(crate::session::Session::recorded("http://127.0.0.1:1", "chat-process", json!({
        "sessionId": "fake:chat-process", "chatId": "chat-process", "harnessId": "fake", "status": "running",
        "title": "process", "items": [], "pending": [], "capabilities": {},
        "workspace": {"id": "ws", "path": "/workspace/demo", "name": "demo"}
    })));
    crate::TRANSCRIPT_OFFSET_Y.with(|offset| offset.set(0.0));
    crate::FROM_END.with(|end| end.set(0.0));
    crate::fold_give::stepped(Runtime::new(s, crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0)))
}

fn settle(rt: &mut Runtime<State>, frames: usize) {
    for _ in 0..frames {
        rt.frame(1.0 / 60.0);
    }
}

fn rect(rt: &Runtime<State>, key: &str) -> Option<[f32; 4]> {
    rt.elements().iter().find(|e| e.key.as_deref() == Some(key)).map(|e| e.rect)
}

fn has_label(rt: &Runtime<State>, label: &str) -> bool {
    rt.elements().iter().any(|e| e.label.as_deref() == Some(label))
}

fn tool(id: &str, name: &str, category: &str, status: &str, at: u64, ended: Option<u64>, paths: &[&str]) -> Value {
    let mut item = json!({
        "id": id, "kind": "tool", "name": name, "category": category, "status": status,
        "args": "{}", "paths": paths, "summary": paths.first().copied().unwrap_or(""),
        "toolKind": category, "truncated": false, "output": "out", "at": at
    });
    if let Some(ended) = ended {
        item["endedAt"] = json!(ended);
    }
    item
}

#[test]
fn one_call_is_its_own_card_and_two_calls_get_the_head() {
    let one = json!({"items":[
        json!({"id":"u1","kind":"user","text":"go","at":1000u64}),
        tool("t1", "read", "read", "done", 1100, Some(1400), &["a.ts"]),
        json!({"id":"a1","kind":"assistant","text":"done","thinking":"","streaming":false,"at":1500u64,"endedAt":1800u64})
    ],"status":"idle","title":"one","workspace":{"path":"/workspace/demo"}});
    let mut rt = runtime_with_snapshot(one);
    settle(&mut rt, 12);
    assert!(rect(&rt, "call-t1").is_some(), "the one call stands open, no head to open it");
    assert!(!has_label(&rt, "Worked for 1s, used 1 tool"), "and no head says so over it");

    let two = json!({"items":[
        json!({"id":"u1","kind":"user","text":"go","at":1000u64}),
        tool("t1", "read", "read", "done", 1100, Some(1400), &["a.ts"]),
        tool("t2", "read", "read", "done", 1500, Some(1800), &["b.ts"]),
        json!({"id":"a1","kind":"assistant","text":"done","thinking":"","streaming":false,"at":1900u64,"endedAt":2200u64})
    ],"status":"idle","title":"two","workspace":{"path":"/workspace/demo"}});
    let mut rt = runtime_with_snapshot(two);
    settle(&mut rt, 12);
    assert!(has_label(&rt, "Worked for 1s, used 2 tools"), "two calls get the head with its counts");
    assert!(rect(&rt, "call-t1").is_none(), "shut until opened");
    rt.click_by_role("button", "Worked for 1s, used 2 tools");
    settle(&mut rt, 20);
    assert!(rect(&rt, "call-t1").is_some() && rect(&rt, "call-t2").is_some(), "opening mounts both rows");
}

#[test]
fn a_live_heads_label_is_the_phase_and_it_keeps_its_stack_while_open() {
    let snapshot = json!({"items":[
        json!({"id":"u1","kind":"user","text":"go","at":1000u64}),
        tool("t1", "read", "read", "done", 1100, Some(1400), &["b.ts"]),
        tool("t2", "read", "read", "running", 1500, None, &["src/cache.ts"]),
        json!({"id":"a1","kind":"assistant","text":"","thinking":"considering the cache","streaming":true,"at":1600u64})
    ],"status":"running","title":"live","workspace":{"path":"/workspace/demo"}});
    let mut rt = runtime_with_snapshot(snapshot);
    settle(&mut rt, 12);
    assert!(has_label(&rt, "Reading src/cache.ts, used 2 tools"), "the head words what the run is doing, as the web does");
    assert!(rect(&rt, "kinds").is_some(), "the icon stack stays while the live fold stands open");
    assert!(rect(&rt, "call-t2").is_some(), "and the running call's row stands in the open body");
}

#[test]
fn a_waiting_live_head_wears_the_amber_dot_not_the_rays() {
    let snapshot = json!({"items":[
        json!({"id":"u1","kind":"user","text":"go","at":1000u64}),
        tool("t1", "read", "read", "done", 1100, Some(1400), &["a.ts"]),
        tool("t2", "read", "read", "done", 1500, Some(1800), &["b.ts"]),
        json!({"id":"r1","kind":"request","at":1900u64,"request":{"id":"r1","kind":"confirm","title":"Allow reading the cache","message":"The agent wants to read."}})
    ],"status":"running","title":"wait","workspace":{"path":"/workspace/demo"}});
    let mut rt = runtime_with_snapshot(snapshot);
    settle(&mut rt, 12);
    assert!(has_label(&rt, "Waiting for you, used 2 tools"), "a held run's head says who it waits for");
    assert!(rect(&rt, "process-wait-dot").is_some(), "with the still amber dot in its status column");
}

#[test]
fn a_live_fold_can_shut_onto_its_thought_pill_and_open_again() {
    let snapshot = json!({"items":[
        json!({"id":"u1","kind":"user","text":"go","at":1000u64}),
        tool("t1", "read", "read", "done", 1100, Some(1400), &["a.ts"]),
        tool("t2", "read", "read", "done", 1500, Some(1800), &["b.ts"]),
        json!({"id":"a1","kind":"assistant","text":"","thinking":"Considering the cache key. It changed in deploy-42.","streaming":true,"at":1900u64})
    ],"status":"running","title":"pill","workspace":{"path":"/workspace/demo"}});
    let mut rt = runtime_with_snapshot(snapshot);
    settle(&mut rt, 12);
    assert!(has_label(&rt, "Thinking, used 2 tools"), "the streaming thought is the phase");
    assert!(rect(&rt, "call-t1").is_some(), "the live fold starts open");
    rt.click_by_role("button", "Thinking, used 2 tools");
    settle(&mut rt, 20);
    assert!(rect(&rt, "call-t1").is_none(), "a click shuts the live fold, as the web's does");
    assert!(rect(&rt, "proc-process-u1-0-thought").is_some(), "the shut live fold wears its thought pill");
    assert!(
        rt.elements().iter().any(|e| e.text.as_deref() == Some("Considering the cache key. It changed in deploy-42.")) || rt.elements().iter().any(|e| e.text.as_deref().is_some_and(|t| t.contains("Considering the cache key"))),
        "the pill carries the newest thought's first sentence"
    );
    rt.click_by_role("button", "Thinking, used 2 tools");
    settle(&mut rt, 20);
    assert!(rect(&rt, "call-t1").is_some(), "and a second click opens it again");
    assert!(rect(&rt, "proc-process-u1-0-thought").is_none(), "the pill gives way to the body");
}

#[test]
fn a_running_leading_fold_repeats_the_change_counts_in_its_head() {
    let mut edit = tool("t1", "edit", "edit", "done", 1100, Some(1400), &["src/cache.ts"]);
    edit["diff"] = json!({"added": 3, "removed": 2});
    let snapshot = json!({"items":[
        json!({"id":"u1","kind":"user","text":"go","at":1000u64}),
        edit,
        tool("t2", "read", "read", "running", 1500, None, &["src/other.ts"])
    ],"status":"running","title":"counts","workspace":{"path":"/workspace/demo"}});
    let mut rt = runtime_with_snapshot(snapshot);
    settle(&mut rt, 12);
    assert!(rect(&rt, "change-counts").is_some(), "the live head repeats +3 -2 while the run goes");
    assert!(rt.elements().iter().any(|e| e.text.as_deref() == Some("+3")), "in the diff inks");
}
