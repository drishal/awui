//! Runtime proof for CHAT-01b slice 1: notices and compaction. An extension's detail opens from
//! its label, a plain notice dismisses in this view only, errors stand under the answer, ambient
//! notices after it, a compaction is the divider (and the chip on its shut fold), and a chat
//! compacting now wears the live line at the thread's end. Driven through the real fold from a
//! recorded snapshot, drawn in a `Runtime`.

use rune::Runtime;
use serde_json::json;

use crate::State;

fn runtime_with_snapshot(snapshot: serde_json::Value) -> Runtime<State> {
    runtime_with_snapshot_at(snapshot, 1280.0)
}

fn runtime_with_snapshot_at(snapshot: serde_json::Value, width: f32) -> Runtime<State> {
    let folded = awui_view::fold::fold(&snapshot);
    let mut s = State::new();
    s.player.no_stream = true;
    s.ledger.merge(&mut s.turns_drawn, &folded.turns);
    s.compacting = folded.compacting;
    s.working = folded.working;
    s.turns = folded.turns;
    s.session = Some(crate::session::Session::recorded("http://127.0.0.1:1", "chat-notices", json!({
        "sessionId": "fake:chat-notices", "chatId": "chat-notices", "harnessId": "fake", "status": "idle",
        "title": "notices", "items": [], "pending": [], "capabilities": {},
        "workspace": {"id": "ws", "path": "/workspace/demo", "name": "demo"}
    })));
    crate::TRANSCRIPT_OFFSET_Y.with(|offset| offset.set(0.0));
    crate::FROM_END.with(|end| end.set(0.0));
    crate::fold_give::stepped(Runtime::new(s, crate::view, (width, 800.0), rune::Env::new(true, 1.0)))
}

fn settle(rt: &mut Runtime<State>, frames: usize) {
    for _ in 0..frames {
        rt.frame(1.0 / 60.0);
    }
}

fn rect(rt: &Runtime<State>, key: &str) -> Option<[f32; 4]> {
    rt.elements().iter().find(|e| e.key.as_deref() == Some(key)).map(|e| e.rect)
}

fn has_text(rt: &Runtime<State>, text: &str) -> bool {
    rt.elements().iter().any(|e| e.text.as_deref() == Some(text))
}

fn snapshot() -> serde_json::Value {
    json!({"items":[
        {"id":"n-pre","kind":"notice","level":"info","text":"Earlier conversation was compacted","at":100u64},
        {"id":"u1","kind":"user","text":"read it and recall","at":1000u64},
        {"id":"n-mem","kind":"notice","level":"info","text":"Memory recalled","title":"Memory","detail":"the cache key was deploy-42","at":1100u64},
        {"id":"t1","kind":"tool","name":"read","category":"read","status":"done","args":"{}","paths":["a.ts"],"at":1200u64,"endedAt":1500u64},
        {"id":"n-err","kind":"notice","level":"error","text":"the stream dropped once","at":1600u64},
        {"id":"a1","kind":"assistant","text":"Read it.\n\nThe key was deploy-42.","thinking":"","streaming":false,"at":1700u64,"endedAt":2000u64},
        {"id":"n-amb","kind":"notice","level":"warning","text":"trust check skipped","ambient":true,"at":3000u64}
    ],"status":"idle","title":"notices","workspace":{"path":"/workspace/demo"}})
}

#[test]
fn the_preamble_compaction_is_the_divider_and_never_a_dismissible_row() {
    let mut rt = runtime_with_snapshot(snapshot());
    settle(&mut rt, 12);
    let divider = rect(&rt, "compaction-n-pre").expect("the preamble compaction draws as the divider, no fold to open");
    assert!(divider[3] > 20.0, "the marker has its bound and hairlines: {}", divider[3]);
    assert!(has_text(&rt, "Earlier conversation compacted"), "its title is the boundary's, not the kept marker's text");
    assert!(has_text(&rt, "The agent continued from a summary"));
    let answer = rect(&rt, "ans-u1").expect("the answer draws below");
    assert!(divider[1] + divider[3] <= answer[1] + 1.0, "the divider stands over the turn it bounds");
    assert!(
        rt.elements().iter().filter(|e| e.label.as_deref() == Some("Dismiss notice")).count() == 2,
        "dismiss belongs to the plain foot notices only (error + ambient), never the divider or a disclosure"
    );
}

#[test]
fn a_divider_whose_session_holds_more_opens_it_in_the_sheet() {
    let mut rt = runtime_with_snapshot(snapshot());
    settle(&mut rt, 12);
    assert!(rect(&rt, "compaction-earlier").is_none(), "a compaction with nothing kept behind it offers nothing");
    let mut kept = snapshot();
    kept["items"][0]["earlier"] = json!(true);
    for width in [1280.0, 500.0] {
        let mut rt = runtime_with_snapshot_at(kept.clone(), width);
        settle(&mut rt, 12);
        let (button, divider) = (rect(&rt, "compaction-earlier").expect("the button"), rect(&rt, "compaction-n-pre").expect("the divider"));
        assert!(button[0] >= divider[0] && button[0] + button[2] <= divider[0] + divider[2] + 0.5, "inside the divider at {width}: {button:?} {divider:?}");
        rt.click("compaction-earlier");
        assert!(rt.state.agent_panel.as_ref().is_some_and(|panel| panel.earlier), "pressing it opens the sheet");
        // The answer has an id the page behind also uses: the sheet's rows are named apart from it.
        let turns = crate::agent_transcript_ui::turns_of(&json!({"items":[{"id":"u1","kind":"user","text":"before the cut"},{"id":"a1","kind":"assistant","text":"noted"}]}), false, true);
        assert_ne!(turns[0].id, "u1");
        rt.update(|s, _| {
            let panel = s.agent_panel.as_mut().expect("open");
            (panel.loading, panel.error, panel.turns) = (false, None, turns);
        });
        settle(&mut rt, 30);
        assert!(has_text(&rt, "YOU") && has_text(&rt, "Earlier conversation"), "the prompt is the person's, not a brief");
        assert!(rt.elements().iter().any(|e| e.text.as_deref().is_some_and(|text| text.contains("before the cut"))));
        assert!(crate::agent_transcript_ui::key(&mut rt.state, &rune::Key::Escape), "Escape closes it");
    }
}

#[test]
fn calls_a_compaction_kept_without_their_prompt_fold_under_the_divider() {
    let mut rt = runtime_with_snapshot(json!({"items":[
        {"id":"n-pre","kind":"notice","level":"info","text":"Earlier conversation was compacted","at":100u64},
        {"id":"t1","kind":"tool","name":"read","category":"read","status":"done","args":"{}","paths":["a.ts"],"at":1000u64,"endedAt":1500u64},
        {"id":"t2","kind":"tool","name":"read","category":"read","status":"done","args":"{}","paths":["b.ts"],"at":1500u64,"endedAt":2000u64},
        {"id":"a1","kind":"assistant","text":"Read both.","thinking":"","streaming":false,"at":2000u64,"endedAt":3000u64}
    ],"status":"idle","title":"kept","workspace":{"path":"/workspace/demo"}}));
    settle(&mut rt, 12);
    let divider = rect(&rt, "compaction-n-pre").expect("the divider stands on its own, outside the fold");
    let fold = rect(&rt, "proc-process-pre-1-1").expect("the kept calls draw as one fold");
    assert!(divider[1] + divider[3] <= fold[1] + 1.0, "the divider bounds the work it kept");
    assert!(fold[3] < 60.0, "the fold starts shut: {}", fold[3]);
    rt.click_by_role("button", "Worked for 2s, used 2 tools");
    settle(&mut rt, 40);
    assert!(rect(&rt, "ans-pre-1").expect("the reply stands under the fold")[1] > fold[1] + 80.0, "opening it unfolds the rows");
}

#[test]
fn an_extension_notice_opens_its_detail_from_its_label() {
    let mut rt = runtime_with_snapshot(snapshot());
    settle(&mut rt, 12);
    rt.click_by_role("button", "Worked for 2s, used 1 tool");
    settle(&mut rt, 20);
    assert!(has_text(&rt, "Memory"), "the disclosure shows only its label while shut");
    assert!(!has_text(&rt, "the cache key was deploy-42"), "and not its detail");
    rt.click_by_role("button", "Memory");
    settle(&mut rt, 20);
    assert!(has_text(&rt, "the cache key was deploy-42"), "opening it unfolds the full text");
    rt.click_by_role("button", "Memory");
    settle(&mut rt, 20);
    assert!(!has_text(&rt, "the cache key was deploy-42"), "and folds it away again");
}

#[test]
fn errors_stand_under_the_answer_and_ambient_notices_after_the_turn() {
    let mut rt = runtime_with_snapshot(snapshot());
    settle(&mut rt, 12);
    let answer = rect(&rt, "ans-u1").expect("the answer draws");
    let errors = rect(&rt, "errors-u1").expect("the error notices draw as their own row");
    assert!(errors[1] >= answer[1] + answer[3] - 1.0, "errors follow the answer (answer bottom {} vs errors top {})", answer[1] + answer[3], errors[1]);
    assert!(has_text(&rt, "the stream dropped once"));
    let after = rect(&rt, "after-u1").expect("the ambient notices draw after the turn");
    assert!(after[1] >= errors[1] + errors[3] - 1.0, "ambient notices come last (errors bottom {} vs after top {})", errors[1] + errors[3], after[1]);
    assert!(has_text(&rt, "trust check skipped"));
    // The error is not inside the fold: opening it shows the call and the memory notice, no error text in the card.
    rt.click_by_role("button", "Worked for 2s, used 1 tool");
    settle(&mut rt, 20);
    let card = rect(&rt, "proc-process-u1-1").expect("the fold draws");
    let err_top = rt.elements().iter().find(|e| e.text.as_deref() == Some("the stream dropped once")).expect("the error text draws").rect[1];
    assert!(err_top >= card[1] + card[3] - 1.0, "the error stands below the fold, not inside it (card bottom {} vs error top {})", card[1] + card[3], err_top);
}

#[test]
fn a_compaction_marks_its_shut_fold_and_stands_in_the_open_one() {
    let snapshot = json!({"items":[
        {"id":"u1","kind":"user","text":"go","at":1000u64},
        {"id":"n-auto","kind":"notice","level":"info","text":"Compacted conversation automatically","at":1100u64},
        {"id":"n-cap","kind":"notice","level":"info","text":"the context was capped at 200k","at":1200u64},
        {"id":"t1","kind":"tool","name":"read","category":"read","status":"done","args":"{}","paths":["a.ts"],"at":1300u64,"endedAt":1600u64},
        {"id":"a1","kind":"assistant","text":"done","thinking":"","streaming":false,"at":1700u64,"endedAt":2000u64}
    ],"status":"idle","title":"compact","workspace":{"path":"/workspace/demo"}});
    let mut rt = runtime_with_snapshot(snapshot);
    settle(&mut rt, 12);
    assert!(rect(&rt, "compact-chip").is_some(), "a shut fold holding a compaction says so in its head");
    assert!(rect(&rt, "compaction-n-auto").is_none(), "the divider itself waits for the open fold");
    rt.click_by_role("button", "Worked for 1s, used 1 tool");
    settle(&mut rt, 20);
    assert!(rect(&rt, "compaction-n-auto").is_some(), "opening the fold shows the divider in place");
    assert!(has_text(&rt, "the context was capped at 200k"), "the plain notice stands beside it");
}

/// Under the answer a notice is no record of the work: it can be put away, in this view only.
#[test]
fn a_notice_under_the_answer_dismisses_in_this_view() {
    let mut rt = runtime_with_snapshot(snapshot());
    settle(&mut rt, 12);
    assert!(has_text(&rt, "the stream dropped once"));
    rt.click("notice-dismiss");
    settle(&mut rt, 30);
    assert!(!has_text(&rt, "the stream dropped once"), "dismissed in this view");
    assert!(has_text(&rt, "trust check skipped"), "and only that one");
}

/// A turn its replies split into stretches draws a fold each: only the stretch the compaction stands in wears the chip.
#[test]
fn only_the_stretch_a_compaction_stands_in_wears_the_chip() {
    let read = |id: &str, at: u64| json!({"id":id,"kind":"tool","name":"read","category":"read","status":"done","args":"{}","paths":["a.ts"],"at":at,"endedAt":at + 50});
    let reply = |id: &str, at: u64| json!({"id":id,"kind":"assistant","text":format!("reply {id}"),"thinking":"","streaming":false,"at":at,"endedAt":at + 50});
    let mut rt = runtime_with_snapshot(json!({"items":[
        {"id":"u1","kind":"user","text":"go","at":1000u64},
        read("t1", 1100), read("t2", 1200), reply("r1", 1300),
        {"id":"n-auto","kind":"notice","level":"info","text":"Compacted conversation automatically","at":1400u64},
        read("t3", 1500), read("t4", 1600), reply("r2", 1700),
        read("t5", 1800), read("t6", 1900), reply("a1", 2000)
    ],"status":"idle","title":"compact","workspace":{"path":"/workspace/demo"}}));
    settle(&mut rt, 12);
    let elements = rt.elements();
    let chips: Vec<_> = elements.iter().filter(|e| e.key.as_deref() == Some("compact-chip")).map(|e| e.rect[1]).collect();
    assert_eq!(chips.len(), 1, "one compaction, one chip");
    let top = |words: &str| elements.iter().find(|e| e.text.as_deref() == Some(words)).unwrap_or_else(|| panic!("{words}")).rect[1];
    assert!(chips[0] > top("reply r1") && chips[0] < top("reply r2"), "on the fold it happened in");
}

/// `/compact` typed after an answer stands under it as the boundary alone: no turn rule of its own above the divider's.
#[test]
fn a_compaction_after_an_answer_brings_only_its_own_rule() {
    let after = |notices: Vec<serde_json::Value>| {
        let mut items = vec![
            json!({"id":"u1","kind":"user","text":"go","at":1000u64}),
            json!({"id":"a1","kind":"assistant","text":"done","thinking":"","streaming":false,"at":1100u64,"endedAt":1400u64}),
        ];
        items.extend(notices);
        let mut rt = runtime_with_snapshot(json!({"items":items,"status":"idle","title":"compact","workspace":{"path":"/workspace/demo"}}));
        settle(&mut rt, 12);
        rt
    };
    let compacted = |id: &str| json!({"id":id,"kind":"notice","level":"info","text":"Compacted conversation","ambient":true,"at":3000u64});
    let warned = json!({"id":"n-amb","kind":"notice","level":"warning","text":"trust check skipped","ambient":true,"at":2900u64});
    let one = after(vec![compacted("c1")]);
    let (row, divider) = (rect(&one, "after-u1").expect("the row"), rect(&one, "compaction-c1").expect("the divider"));
    assert!((divider[1] - row[1]).abs() < 0.5, "the divider's own rule is the row's first line ({} vs {})", divider[1], row[1]);
    let two = after(vec![warned, compacted("c1"), compacted("c2")]);
    let (row, first, second) = (rect(&two, "after-u1").unwrap(), rect(&two, "compaction-c1").unwrap(), rect(&two, "compaction-c2").unwrap());
    assert!(first[1] > row[1] + 9.0, "a notice before it keeps the turn's rule");
    assert!((second[1] - first[1] - first[3] - 10.0).abs() < 0.5, "two boundaries keep 10 px between their rules");
}

#[test]
fn a_chat_compacting_now_wears_the_live_line_at_the_threads_end() {
    let snapshot = json!({"items":[
        {"id":"u1","kind":"user","text":"go","at":1000u64},
        {"id":"a1","kind":"assistant","text":"done","thinking":"","streaming":false,"at":1100u64,"endedAt":1400u64}
    ],"status":"compacting","title":"live","workspace":{"path":"/workspace/demo"}});
    let mut rt = runtime_with_snapshot(snapshot);
    settle(&mut rt, 12);
    assert!(rect(&rt, "compaction-live").is_some(), "the live line draws at the end");
    assert!(has_text(&rt, "Compacting context…"));
    let answer = rect(&rt, "ans-u1").expect("the answer draws");
    let live = rect(&rt, "compaction-live").unwrap();
    assert!(live[1] >= answer[1] + answer[3] - 1.0, "it stands after the last turn (answer bottom {} vs live top {})", answer[1] + answer[3], live[1]);
}

#[test]
fn the_compacted_chip_never_pushes_the_chevron_out_of_the_heads_inset() {
    // The head holds label, counts, the Compacted chip and the chevron in one row: at a phone
    // width the label gives way (it ellipsises) so the chevron keeps the right inset.
    let snapshot = json!({"items":[
        {"id":"u1","kind":"user","text":"go","at":1000u64},
        {"id":"n-auto","kind":"notice","level":"info","text":"Compacted conversation automatically","at":1100u64},
        {"id":"n-cap","kind":"notice","level":"warning","text":"the context was capped at 200k","at":1200u64},
        {"id":"t1","kind":"tool","name":"read","category":"read","status":"done","args":"{}","paths":["a.ts"],"at":1300u64,"endedAt":1600u64},
        {"id":"a1","kind":"assistant","text":"done","thinking":"","streaming":false,"at":1700u64,"endedAt":2000u64}
    ],"status":"idle","title":"compact","workspace":{"path":"/workspace/demo"}});
    for width in [390.0, 1280.0] {
        let mut rt = runtime_with_snapshot_at(snapshot.clone(), width);
        settle(&mut rt, 12);
        let head = rect(&rt, "proc-process-u1-0-head").expect("the fold head draws");
        let chev = rect(&rt, "proc-process-u1-0-chev").expect("the chevron draws inside the head");
        assert!(
            chev[0] + chev[2] <= head[0] + head[2] - 12.0 + 1.0,
            "at {width}px the chevron's right edge ({}) keeps the 12px inset (head right minus 12 is {})",
            chev[0] + chev[2], head[0] + head[2] - 12.0
        );
        // The plain notice keeps the same inset from the card's right edge at 390.
        rt.click("proc-process-u1-0-head");
        settle(&mut rt, 20);
        let card = rect(&rt, "proc-process-u1-0").expect("the card draws");
        let words = rt.elements().into_iter().find(|e| e.text.as_deref() == Some("the context was capped at 200k")).expect("the plain notice draws").rect;
        assert!(
            words[0] + words[2] <= card[0] + card[2] - 12.0 + 1.0,
            "at {width}px the notice's right edge ({}) keeps the card's 12px inset (card right {})",
            words[0] + words[2], card[0] + card[2] - 12.0
        );
    }
}

#[test]
fn an_open_detail_body_clears_the_rule_below_it() {
    let mut rt = runtime_with_snapshot(snapshot());
    settle(&mut rt, 12);
    rt.update(|s, _tx| {
        s.open.insert("proc-process-u1-1".to_string());
        s.open.insert("notice-n-mem".to_string());
    });
    settle(&mut rt, 20);
    let body = rect(&rt, "notice-n-mem-body-scroll").expect("the opened detail draws");
    let text = rt.elements().iter().find(|e| e.text.as_deref() == Some("the cache key was deploy-42")).expect("the detail text draws").rect;
    let air = (body[1] + body[3]) - (text[1] + text[3]);
    assert!(air >= 6.0, "the detail's words clear the body's bottom by the drow-body's 8px (air {air})");
}

#[test]
fn a_notice_carries_its_chat_and_budget_links() {
    let snapshot = json!({"items":[
        {"id":"u1","kind":"user","text":"go","at":1000u64},
        {"id":"n-hand","kind":"notice","level":"info","text":"Handed off to a fresh chat","chatId":"chat-next","at":1100u64},
        {"id":"n-bud","kind":"notice","level":"error","text":"the bot hit its spend cap","action":{"kind":"raise-budget","botId":"bot-7"},"at":1200u64},
        {"id":"a1","kind":"assistant","text":"done","thinking":"","streaming":false,"at":1300u64,"endedAt":1600u64}
    ],"status":"idle","title":"links","workspace":{"path":"/workspace/demo"}});
    let mut rt = runtime_with_snapshot(snapshot);
    settle(&mut rt, 12);
    rt.click("proc-process-u1-0-head");
    settle(&mut rt, 20);
    assert!(rt.elements().iter().any(|e| e.label.as_deref() == Some("Open the chat this one continued in")), "the chat link is offered by its web name");
    assert!(rt.elements().iter().any(|e| e.label.as_deref() == Some("Raise budget: open the editor at its spend caps")), "the budget link is offered by its web name (the error notice stands under the answer)");
    assert!(has_text(&rt, "Open") && has_text(&rt, "Raise budget"));
}

#[test]
fn a_continued_on_notice_offers_bring_back_on_its_row() {
    // The source chat's notice after a continue-on: the server's action.kind is "bring-back" and its
    // chatId is the remote proxy; the row offers the same quiet link the web draws, plus Open for the chat.
    let snapshot = json!({"items":[
        {"id":"u1","kind":"user","text":"go","at":1000u64},
        {"id":"a1","kind":"assistant","text":"done","thinking":"","streaming":false,"at":1300u64,"endedAt":1600u64},
        {"id":"n-cont","kind":"notice","level":"info","text":"Continued on Laptop · work in /home/desk/demo/.awui/worktrees/continue-abc","chatId":"r-desk1234-remote","action":{"kind":"bring-back"},"ambient":true,"at":2000u64}
    ],"status":"idle","title":"continued","workspace":{"path":"/workspace/demo"}});
    let mut rt = runtime_with_snapshot(snapshot);
    settle(&mut rt, 12);
    let labels: Vec<String> = rt.elements().iter().filter_map(|e| e.label.clone()).collect();
    assert!(labels.iter().any(|l| l == "Bring back the work this chat did there as a ref"), "the row offers Bring back under its accessible name: {labels:?}");
    assert!(labels.iter().any(|l| l == "Open the chat this one continued in"), "and still offers Open to the remote chat");
    assert!(has_text(&rt, "Bring back") && has_text(&rt, "Open"));
    let bring = rect(&rt, "notice-bring-back").expect("the Bring back link draws");
    let dismiss = rect(&rt, "notice-dismiss").expect("the dismiss draws");
    assert!(bring[0] + bring[2] <= dismiss[0] + 1.0, "Bring back sits left of the dismiss, inside the row");
}

/// What the work says between its calls is a row like theirs: one height, one word column, and nothing to dismiss.
#[test]
fn a_notice_between_calls_is_a_row_of_the_card() {
    let mut rt = runtime_with_snapshot(json!({"items":[
        {"id":"u1","kind":"user","text":"build it","at":1000u64},
        {"id":"t1","kind":"tool","name":"bash","category":"command","status":"done","args":"{\"command\":\"sleep 40\"}","paths":[],"summary":"sleep 40","output":"a\nb","at":1100u64,"endedAt":1200u64},
        {"id":"n-job","kind":"notice","level":"info","title":"Background task","text":"Background command \"Nix build\" completed (exit code 0)","at":1300u64},
        {"id":"n-warn","kind":"notice","level":"warning","text":"Retrying the API call","at":1400u64},
        {"id":"t2","kind":"tool","name":"read","category":"read","status":"done","args":"{}","paths":["a.ts"],"output":"x","at":1500u64,"endedAt":1600u64},
        {"id":"a1","kind":"assistant","text":"Built.","thinking":"","streaming":false,"at":1700u64,"endedAt":2000u64}
    ],"status":"idle","title":"job","workspace":{"path":"/workspace/demo"}}));
    rt.update(|s, _| { s.open.insert("proc-process-u1-0".into()); });
    settle(&mut rt, 60);
    let call = rect(&rt, "call-t1-head").expect("the call's row");
    let within = |outer: [f32; 4], key: &str| rt.elements().iter().filter(|e| e.key.as_deref() == Some(key)).map(|e| e.rect).find(|r| r[1] >= outer[1] - 0.5 && r[1] + r[3] <= outer[1] + outer[3] + 0.5).unwrap_or_else(|| panic!("{key} in {outer:?}"));
    for (key, words) in [("job-end-n-job", "sentence"), ("notice-n-warn", "text")] {
        let row = rect(&rt, key).unwrap_or_else(|| panic!("{key} draws"));
        assert!((row[3] - call[3]).abs() < 0.5, "{key} is as tall as a call: {} vs {}", row[3], call[3]);
        assert!((within(row, words)[0] - within(call, "sentence")[0]).abs() < 0.5, "{key}'s words start in the calls' column");
    }
    let job = rect(&rt, "job-end-n-job").unwrap();
    let (job_fact, call_fact) = (within(job, "fact"), within(call, "fact"));
    assert!((job_fact[0] + job_fact[2] - call_fact[0] - call_fact[2]).abs() < 0.5, "its fact ends in the calls' column");
    assert!(!rt.elements().iter().any(|e| e.label.as_deref() == Some("Dismiss notice")), "a record of the work has no dismiss");
}
