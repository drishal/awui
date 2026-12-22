//! Runtime proof for CHAT-01a slice 2: interim replies. A reply between calls stands between its
//! work stretches in the web's order, each stretch folds alone, and work after the answer
//! folds below it. Driven through the real fold from a recorded snapshot, drawn in a `Runtime`.

use rune::Runtime;
use serde_json::json;

use crate::State;

fn runtime_with_snapshot(snapshot: serde_json::Value) -> Runtime<State> {
    let folded = awui_view::fold::fold(&snapshot);
    let mut s = State::new();
    s.player.no_stream = true;
    s.ledger.merge(&mut s.turns_drawn, &folded.turns);
    s.turns = folded.turns;
    s.session = Some(crate::session::Session::recorded("http://127.0.0.1:1", "chat-interim", json!({
        "sessionId": "fake:chat-interim", "chatId": "chat-interim", "harnessId": "fake", "status": "idle",
        "title": "interim", "items": [], "pending": [], "capabilities": {},
        "workspace": {"id": "ws", "path": "/workspace/demo", "name": "demo"}
    })));
    crate::TRANSCRIPT_OFFSET_Y.with(|offset| offset.set(0.0));
    crate::FROM_END.with(|end| end.set(0.0));
    Runtime::new(s, crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0))
}

fn settle(rt: &mut Runtime<State>, frames: usize) {
    for _ in 0..frames {
        rt.frame(1.0 / 60.0);
    }
}

fn rect(rt: &Runtime<State>, key: &str) -> Option<[f32; 4]> {
    rt.elements().iter().find(|e| e.key.as_deref() == Some(key)).map(|e| e.rect)
}

fn snapshot() -> serde_json::Value {
    json!({"items":[
        {"id":"u1","kind":"user","text":"do it in two parts","at":1000u64},
        {"id":"t1","kind":"tool","name":"read","category":"read","status":"done","args":"{}","paths":["a.ts"],"at":1200u64,"endedAt":1500u64},
        {"id":"a1","kind":"assistant","text":"First part done, now the second.","thinking":"plan the second part","streaming":false,"at":1500u64,"endedAt":2000u64},
        {"id":"t2","kind":"tool","name":"bash","category":"command","status":"done","args":"{}","summary":"make it so","at":2100u64,"endedAt":2600u64},
        {"id":"a2","kind":"assistant","text":"All done.\n\nBoth parts are complete now.","thinking":"","streaming":false,"at":2600u64,"endedAt":3000u64},
        {"id":"t3","kind":"tool","name":"read","category":"read","status":"done","args":"{}","paths":["b.ts"],"at":3100u64,"endedAt":3400u64}
    ],"status":"idle","title":"interim","workspace":{"path":"/workspace/demo"}})
}

#[test]
fn a_model_switch_separates_the_turn_with_the_configured_name() {
    let snapshot = json!({"items":[
        {"id":"u1","kind":"user","text":"first prompt","at":1000u64},
        {"id":"a1","kind":"assistant","text":"one","thinking":"","streaming":false,"model":"sonnet","at":1500u64},
        {"id":"u2","kind":"user","text":"second prompt","at":2000u64},
        {"id":"a2","kind":"assistant","text":"two","thinking":"","streaming":false,"model":"opus","at":2500u64}
    ],"status":"idle","title":"switch","workspace":{"path":"/workspace/demo"}});
    let mut rt = runtime_with_snapshot(snapshot);
    rt.update(|s, _tx| { s.model_options = vec![("opus".into(), "Opus 5.5".into(), String::new())]; });
    settle(&mut rt, 12);
    let hits = rt.elements().iter().filter(|e| e.text.as_deref() == Some("Switched to Opus 5.5")).count();
    assert_eq!(hits, 1, "one separator, over the turn that switched, in the configured name");
    let sep = rect(&rt, "model-switch").expect("the separator draws");
    let bubble = rect(&rt, "prompt-bubble-row-u2").expect("the second prompt's bubble draws");
    assert!(sep[1] < bubble[1], "the separator stands over its prompt (sep top {} vs bubble top {})", sep[1], bubble[1]);
    assert!(bubble[1] - (sep[1] + sep[3]) <= 20.0, "and just over it: 18px over, 2px under, as the web margins it (gap {})", bubble[1] - (sep[1] + sep[3]));
}

#[test]
fn a_reply_stands_between_its_work_stretches_and_work_after_the_answer_folds_below_it() {
    let mut rt = runtime_with_snapshot(snapshot());
    settle(&mut rt, 12);
    settle(&mut rt, 20);
    let seg0 = rect(&rt, "proc-process-u1-0-seg0").expect("first stretch draws");
    let interim = rect(&rt, "interim-a1-reply").expect("the reply draws as its own block");
    let seg1 = rect(&rt, "proc-process-u1-0-seg1").expect("the second stretch draws");
    assert!(seg0[1] + seg0[3] <= interim[1] + 1.0, "the reply follows its stretch (seg0 bottom {} vs reply top {})", seg0[1] + seg0[3], interim[1]);
    assert!(interim[1] + interim[3] <= seg1[1] + 1.0, "the next stretch follows the reply (reply bottom {} vs seg1 top {})", interim[1] + interim[3], seg1[1]);
    assert!(
        rt.elements().iter().all(|e| e.label.as_deref() != Some("Used 1 tool")),
        "each one-call stretch is its own single card: no head, counts or duration, over either"
    );
    let answer = rect(&rt, "ans-u1").expect("the answer draws");
    let after = rect(&rt, "proc-process-u1-0-after").expect("the work after the answer draws");
    assert!(answer[1] + answer[3] <= after[1] + 1.0, "work after the answer folds below it (answer bottom {} vs after top {})", answer[1] + answer[3], after[1]);
    // The reply's own thought closed its stretch, as a thought; the reply itself is no thought row.
    assert!(rect(&rt, "thought-a1-thought").is_some(), "the reply's thought stands in the first stretch");
    assert!(rect(&rt, "thought-a1-reply").is_none(), "the reply is not drawn as a thought");
}

#[test]
fn pressing_one_stretch_or_one_call_leaves_the_others_as_they_were() {
    let call = |id: &str, at: u64| json!({"id":id,"kind":"tool","name":"bash","category":"command","status":"done","args":"{}","paths":[],"summary":format!("run {id}"),"output":"ok","at":at,"endedAt":at + 50});
    let mut rt = runtime_with_snapshot(json!({"items":[
        {"id":"u1","kind":"user","text":"do it in two parts","at":1000u64},
        call("t1", 1100), call("t2", 1200),
        {"id":"a1","kind":"assistant","text":"First part done.","thinking":"","streaming":false,"at":1500u64,"endedAt":1600u64},
        call("t3", 1700), call("t4", 1800),
        {"id":"a2","kind":"assistant","text":"All done.","thinking":"","streaming":false,"at":2600u64,"endedAt":3000u64}
    ],"status":"idle","title":"interim","workspace":{"path":"/workspace/demo"}}));
    rt.poll = crate::fold_give::stepped(Runtime::new(State::new(), crate::view, (10.0, 10.0), rune::Env::new(true, 1.0))).poll;
    settle(&mut rt, 20);
    let (first, second) = ("proc-process-u1-0-seg0", "proc-process-u1-0-seg1");
    let shown = |rt: &Runtime<State>| ["t1", "t2", "t3", "t4"].map(|id| rect(rt, &format!("call-{id}-head")).is_some());
    assert_eq!(shown(&rt), [false; 4], "both stretches start shut");
    rt.click(&format!("{second}-head"));
    settle(&mut rt, 90);
    assert_eq!(shown(&rt), [false, false, true, true], "only the pressed stretch opens");
    rt.click(&format!("{first}-head"));
    settle(&mut rt, 90);
    assert_eq!(shown(&rt), [true; 4]);
    rt.click("call-t1-head");
    settle(&mut rt, 90);
    let open = |rt: &Runtime<State>| ["t1", "t2", "t3", "t4"].map(|id| rect(rt, &format!("call-{id}-unfurl")).is_some());
    assert_eq!(open(&rt), [true, false, false, false], "a pressed call opens alone");
    rt.click(&format!("{second}-head"));
    settle(&mut rt, 90);
    assert_eq!(shown(&rt), [true, true, false, false], "and only the pressed stretch shuts");
}
