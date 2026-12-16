//! Runtime proof for CHAT-01a slice 4: request history rows. A waiting request names only its
//! subject over a still dot; a settled one keeps the outcome's full title and word, a denial its
//! reason, and both open onto the whole ask (`Conversation.tsx` `RequestRow`).

use rune::Runtime;
use serde_json::json;

use crate::State;

fn runtime_with_snapshot(snapshot: serde_json::Value) -> Runtime<State> {
    let folded = awui_view::fold::fold(&snapshot);
    let mut s = State::new();
    s.player.no_stream = true;
    s.ledger.merge(&mut s.turns_drawn, &folded.turns);
    s.turns = folded.turns;
    s.session = Some(crate::session::Session::recorded("http://127.0.0.1:1", "chat-request", json!({
        "sessionId": "fake:chat-request", "chatId": "chat-request", "harnessId": "fake", "status": "idle",
        "title": "requests", "items": [], "pending": [], "capabilities": {},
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

fn text_contains(rt: &Runtime<State>, want: &str) -> bool {
    rt.elements().iter().any(|e| e.text.as_deref().is_some_and(|t| t.contains(want)))
}

#[test]
fn waiting_and_settled_request_rows_carry_the_whole_ask_behind_their_summary() {
    let snapshot = json!({"items":[
        {"id":"u1","kind":"user","text":"read it and tidy it","at":1000u64},
        {"id":"t1","kind":"tool","name":"read","category":"read","status":"done","args":"{}","paths":["README.md"],"at":1200u64,"endedAt":1500u64},
        {"id":"rq1","kind":"request","at":1600u64,"request":{"id":"rq1","kind":"confirm","title":"Allow tool: read README.md","message":"The agent wants to read the readme."}},
        {"id":"rq2","kind":"request","at":1800u64,"outcome":"Denied","denialReason":"too broad","request":{"id":"rq2","kind":"confirm","title":"Allow tool: write src/main.rs","message":"The agent wants to edit the entry point."}},
        {"id":"a1","kind":"assistant","text":"Understood, leaving it alone.","thinking":"","streaming":false,"at":2000u64,"endedAt":2500u64}
    ],"status":"idle","title":"requests","workspace":{"path":"/workspace/demo"}});
    let mut rt = runtime_with_snapshot(snapshot);
    settle(&mut rt, 12);
    rt.click_by_role("button", "Worked for 2s, used 1 tool");
    settle(&mut rt, 20);
    assert!(
        rt.elements().iter().any(|e| e.label.as_deref() == Some("Approval · read README.md")),
        "waiting names only the subject, the card above says the whole of it"
    );
    assert!(
        rt.elements().iter().any(|e| e.label.as_deref() == Some("Approval · Allow tool: write src/main.rs → Denied")),
        "settled keeps the outcome's full title and word"
    );
    assert!(!text_contains(&rt, "Denial reason:"), "the reason waits inside the row");
    rt.click_by_role("button", "Approval · read README.md");
    settle(&mut rt, 15);
    assert!(text_contains(&rt, "The agent wants to read the readme."), "opening the waiting row shows the whole ask");
    rt.click_by_role("button", "Approval · Allow tool: write src/main.rs → Denied");
    settle(&mut rt, 15);
    assert!(text_contains(&rt, "Denial reason: too broad"), "opening the settled row shows the denial reason");
    assert!(text_contains(&rt, "Allow tool: write src/main.rs"), "and the title in full");
}
