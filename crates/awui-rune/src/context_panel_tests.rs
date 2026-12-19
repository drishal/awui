//! Runtime proof for the Active work panel's parity slice (gap row 27): web default folds and
//! their persistence through prefs, the one-time attention auto-open, the lineage row, Open
//! agent run, Jump to the request, the delegated tokens row, and the folded rail's foot pie
//! and unfolding buttons. Memory prefs only; never the real prefs file.

use rune::Runtime;

use crate::State;

fn by_key<'a>(elements: &'a [rune::ElementInfo], key: &str) -> &'a rune::ElementInfo {
    elements.iter().find(|e| e.key.as_deref() == Some(key)).unwrap_or_else(|| panic!("{key} is drawn"))
}

fn drawn(elements: &[rune::ElementInfo], key: &str) -> bool {
    elements.iter().any(|e| e.key.as_deref() == Some(key))
}

/// A folding card's body wrapper stays mounted while shut at zero height (so the fold
/// glides both ways), so "open" means a non-zero body height, not mere presence.
fn body_open(elements: &[rune::ElementInfo], key: &str) -> bool {
    elements.iter().any(|e| e.key.as_deref() == Some(key) && e.rect[3] > 1.0)
}

fn texts(elements: &[rune::ElementInfo]) -> Vec<&str> {
    elements.iter().filter_map(|e| e.text.as_deref()).collect()
}

/// A chat with one delegated agent run (scout) in one call.
fn agent_record(status: &str) -> String {
    serde_json::json!({
        "items": [
            {"kind":"user","id":"u1","text":"delegate","at":1796703001000_u64},
            {"kind":"tool","id":"call-1","name":"task","category":"agent","args":"{\"task\":\"find entry\"}","status":"done","output":"done","truncated":false,"summary":"Ran 1 agent","paths":[],"at":1796703001100_u64,"endedAt":1796703002300_u64,
             "subagents":{"runs":[{"id":"r1","agent":"scout","task":"find the entry point","status":status,"durationMs":1200}]}},
            {"kind":"assistant","id":"a1","text":"Echo","streaming":false,"at":1796703002400_u64},
        ],
        "pending": [], "status": "idle", "title": "delegated",
    }).to_string()
}

fn panel(mut s: State) -> Runtime<State> {
    s.ctx_open = true;
    let mut rt = Runtime::new(s, crate::view, (1280.0, 1000.0), rune::Env::new(true, 1.0));
    for _ in 0..3 { rt.frame(0.0); }
    crate::fold_give::stepped(rt)
}

fn state_with(record: &str) -> State {
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    s.load_record(record);
    s
}

fn sync(rt: &mut Runtime<State>) {
    rt.update(|s, _| crate::context_ui::sync_autopen(s));
    rt.frame(0.0);
    rt.frame(0.0);
    // A fold glides on its spring from the height it had: let it land before reading height.
    for _ in 0..40 {
        rt.frame(1.0 / 60.0);
    }
}

#[test]
fn phone_context_is_a_bottom_sheet_and_pinned_context_keeps_the_full_frame() {
    let record = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/ask.json"));
    let mut s = state_with(record);
    s.session = Some(crate::session::Session::recorded("http://127.0.0.1:1", "float", serde_json::from_str(record).unwrap()));
    s.ctx_open = true;
    s.ctx_pinned = true;
    let mut rt = panel(s);
    let floating_elements = rt.elements();
    assert!(rt.state.ctx_open, "the requested floating Context owns its overlay");
    let dock = by_key(&floating_elements, if rt.state.ctx_pinned { "context-dock" } else { "context-float-panel" });
    assert_eq!(dock.rect[1], crate::ui::HEADER_H + 12.0, "the header ends before the dock's 12px inset");
    assert_eq!(dock.rect[3], 1000.0 - (crate::ui::HEADER_H + crate::ui::TAB_H) - 24.0, "a real tab reserves its 37px before the dock's measured work area");
    let head_box = by_key(&floating_elements, "context-head");
    assert_eq!(head_box.rect[3], 44.0, "the web's 44px border-box panel header");
    let active = floating_elements.iter().find(|e| e.text.as_deref() == Some("Active work")).expect("one-line panel title");
    let style = active.text_style.as_ref().expect("panel font");
    assert_eq!((style.size, style.weight, style.line_height), (13.0, 600.0, 19.5), "the measured web panel-heading type");
    assert_eq!(active.rect[0], head_box.rect[0] + 12.0, "the web frame's outer border centres the header's own 12px inset");
    let head = by_key(&floating_elements, "ctx-questions-head");
    assert_eq!(head.rect[3], 30.0, "web has one 13px heading line with 6px padding and a 1px rule: {:?}", head.rect);
    let title = floating_elements.iter().find(|e| e.text.as_deref() == Some("Approval: Allow tool: read")).expect("the compact request summary");
    assert!(title.rect[2] > 164.0, "no fixed title width cap forces a second line: {:?}", title.rect);
    assert!((title.rect[3] - 19.5).abs() < 0.01, "one Rune title uses web's measured line box: {:?}", title.rect);
    assert!(title.rect[0] >= head.rect[0] + 8.0, "the heading keeps the card inset");
    let inner = by_key(&floating_elements, "context-scroller");
    assert_eq!(inner.rect[1], dock.rect[1] + 44.0, "the scroller starts below the 44px header");
    let cards = by_key(&floating_elements, "ctx-questions");
    assert_eq!(cards.rect[0], dock.rect[0] + 12.0, "scroller carries its 12px card inset from the web border-box");
    rt.set_viewport((390.0, 844.0), 1.0);
    rt.frame(0.0);
    rt.frame(0.0);
    let phone_layout_elements = rt.elements();
    let sheet = by_key(&phone_layout_elements, "context-sheet-panel");
    let bottom = sheet.rect[1] + sheet.rect[3];
    assert_eq!(bottom, 844.0, "phone keeps the web's bottom-anchored sheet rather than a full-height cover: {:?}", sheet.rect);
    assert!(sheet.rect[3] < 844.0 * 0.92, "its own content determines height within the 92dvh cap");
    assert!(drawn(&phone_layout_elements, "context-sheet-handle"), "phone has web's drag handle");
    assert!(drawn(&phone_layout_elements, "collapse-context"), "phone has web's Close control");
    let grip = by_key(&phone_layout_elements, "context-sheet-grip").rect;
    let x = grip[0] + grip[2] / 2.0;
    let y = grip[1] + grip[3] / 2.0;
    rt.touch(9, rune::TouchPhase::Started, x, y, 0.0);
    rt.touch(9, rune::TouchPhase::Moved, x, y + 20.0, 0.033);
    rt.touch(9, rune::TouchPhase::Ended, x, y + 20.0, 0.066);
    rt.frame(0.067);
    assert!(rt.state.ctx_open, "a short swipe leaves the sheet open");
    rt.touch(10, rune::TouchPhase::Started, x, y, 0.1);
    rt.touch(10, rune::TouchPhase::Moved, x, y + 130.0, 0.133);
    rt.touch(10, rune::TouchPhase::Ended, x, y + 130.0, 0.166);
    rt.frame(0.167);
    assert!(!rt.state.ctx_open, "the grip closes only past web's 90px threshold");
}

#[test]
fn agents_start_folded_and_a_saved_fold_opens_them() {
    let rt = panel(state_with(&agent_record("done")));
    assert!(drawn(&rt.elements(), "ctx-agents-head"), "the agents card stands");
    assert!(!body_open(&rt.elements(), "ctx-agents-body"), "agents start folded (web DEFAULT_OPEN)");

    let mut saved = state_with(&agent_record("done"));
    saved.prefs.set_value("context.folds", serde_json::json!({"agents": true}));
    let rt = panel(saved);
    assert!(body_open(&rt.elements(), "ctx-agents-body"), "a saved open fold wins over the default");
}

#[test]
fn a_running_agent_opens_the_agents_card_once_and_a_saved_close_blocks_it() {
    let mut rt = panel(state_with(&agent_record("running")));
    assert!(!body_open(&rt.elements(), "ctx-agents-body"), "folded before the attention sync");
    sync(&mut rt);
    assert!(body_open(&rt.elements(), "ctx-agents-body"), "live work auto-opens the card once");
    // The person's fold then holds, and is saved whole.
    rt.click("ctx-agents-head");
    for _ in 0..40 {
        rt.frame(1.0 / 60.0);
    }
    assert!(!body_open(&rt.elements(), "ctx-agents-body"), "the person's fold closes it");
    assert_eq!(rt.state.prefs.value("context.folds")["agents"], serde_json::Value::Bool(false), "the fold is persisted");
    sync(&mut rt);
    assert!(!body_open(&rt.elements(), "ctx-agents-body"), "auto-open does not undo the person's fold");

    let mut blocked = state_with(&agent_record("running"));
    blocked.prefs.set_value("context.folds", serde_json::json!({"agents": false}));
    let mut rt = panel(blocked);
    sync(&mut rt);
    assert!(!body_open(&rt.elements(), "ctx-agents-body"), "a saved explicit close blocks the auto-open");
}

#[test]
fn the_lineage_row_and_run_rows_share_the_cards_left_edge() {
    let mut record: serde_json::Value = serde_json::from_str(&agent_record("done")).unwrap();
    record["lineage"] = serde_json::json!({"kind": "delegate", "taskId": "t1", "parentChatId": "parent-1", "parentTitle": "Fix the queue", "depth": 2});
    let mut s = state_with(&record.to_string());
    // load_record folds items but does not carry lineage; the live session value holds it.
    s.session = Some(crate::session::Session::recorded("http://127.0.0.1:1", "kid-1", record));
    s.prefs.set_value("context.folds", serde_json::json!({"agents": true}));
    let mut rt = panel(s);
    rt.frame(0.0);
    let elements = rt.elements();
    assert!(texts(&elements).contains(&"Delegated from Fix the queue"), "the lineage row names the parent");
    assert!(texts(&elements).contains(&"Depth 2"), "the lineage row carries the depth");
    let lineage = by_key(&elements, "agent-lineage");
    assert_eq!(lineage.role, "button");
    assert_eq!(lineage.label.as_deref(), Some("Open parent"));
    let run = by_key(&elements, "agent-0");
    assert_eq!(run.label.as_deref(), Some("Open scout run"), "the run row carries its Open press");
    assert!((lineage.rect[0] - run.rect[0]).abs() <= 0.5, "lineage and run rows share their left edge: {:?} vs {:?}", lineage.rect, run.rect);
    let card = by_key(&elements, "ctx-agents").rect;
    assert!(lineage.rect[0] >= card[0] + 3.0 && lineage.rect[0] + lineage.rect[2] <= card[0] + card[2] - 3.0, "rows inset inside the card: {:?} in {:?}", lineage.rect, card);
    // The row-end chevron centres on the whole row, not on its first line.
    let chevron = elements.iter().find(|e| e.key.as_deref() == Some("go")).expect("the lineage chevron stands");
    let (row_centre, chevron_centre) = (lineage.rect[1] + lineage.rect[3] / 2.0, chevron.rect[1] + chevron.rect[3] / 2.0);
    assert!((row_centre - chevron_centre).abs() <= 2.5, "chevron centred on its row: row {row_centre} chevron {chevron_centre}");

    // Open agent run opens the transcript call behind the run.
    rt.click("agent-0");
    rt.frame(0.0);
    assert!(rt.state.is_open("call-call-1"), "the run's call opens in the transcript");
    // Open parent on a record with no server is a safe no-op, never a fabricated chat.
    rt.click("agent-lineage");
    rt.frame(0.0);
}

#[test]
fn the_approval_summary_opens_on_the_web_spring_and_closes_in_120ms() {
    let record = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/ask.json"));
    let mut state = state_with(record);
    state.session = Some(crate::session::Session::recorded("http://127.0.0.1:1", "ask-motion", serde_json::from_str(record).unwrap()));
    state.prefs.set_value("context.folds", serde_json::json!({"questions": false}));
    let mut rt = panel(state);
    rt.update(|s, _| crate::context_ui::sync_autopen(s));
    rt.frame(0.0);
    assert!(
        by_key(&rt.elements(), "ctx-questions-head").label.as_deref().unwrap_or("").starts_with("Approval: Allow tool: read"),
        "the actual pending request names the compact card"
    );
    assert_eq!(by_key(&rt.elements(), "ctx-questions-head").rect[3], 30.0);
    super::motion_fold_tests::press(&mut rt, "ctx-questions");
    let mut open = Vec::new();
    for _ in 0..50 {
        rt.frame(super::motion_fold_tests::FRAME);
        open.push(rt.presented("ctx-questions-body").map_or(0.0, |(r, _)| r[3]));
    }
    let height = crate::fold_give::unfurl_key("questions");
    let height = rt.presented(&height).unwrap().0[3];
    assert!(height > 30.0, "the request details open: {open:?}");
    for (i, frame) in open.iter().enumerate() {
        let expected = super::motion_fold_tests::web_open(i as f64 * super::motion_fold_tests::FRAME, height);
        assert!((frame - expected).abs() < 0.65, "open frame {i}: Rune {frame}, web {expected}");
    }
    let main = rt.presented("req-fake-ask-1").expect("the stable chat approval card").0;
    let from = rt.presented("ctx-questions-body").expect("the expanded request summary").0[3];
    super::motion_fold_tests::press(&mut rt, "ctx-questions");
    let mut close = Vec::new();
    for _ in 0..18 {
        rt.frame(super::motion_fold_tests::FRAME);
        close.push(rt.presented("ctx-questions-body").map_or(0.0, |(r, _)| r[3]));
    }
    for (i, got) in close.iter().enumerate() {
        let expected = crate::fold_give::quick_shut_height(i as f64 * super::motion_fold_tests::FRAME, from);
        assert!((got - expected).abs() < 0.65, "close frame {i}: Rune {got}, web {expected}");
    }
    assert!(close.last().unwrap().abs() < 0.5, "the close is quick: {close:?}");
    assert_eq!(rt.presented("req-fake-ask-1").unwrap().0, main, "the main approval card never moves");
    assert!(rt.elements().iter().filter(|e| e.text.as_deref() == Some("Approval: Allow tool: read")).all(|e| !e.text_cut));
}

#[test]
fn reduced_motion_lands_the_approval_details_at_once() {
    let record = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/ask.json"));
    let mut s = state_with(record);
    s.session = Some(crate::session::Session::recorded("http://127.0.0.1:1", "ask-motion", serde_json::from_str(record).unwrap()));
    s.reduced = true;
    s.prefs.set_value("context.folds", serde_json::json!({"questions": false}));
    let mut rt = panel(s);
    rt.update(|s, _| crate::context_ui::sync_autopen(s));
    rt.frame(0.0);
    rt.set_system_reduced_motion(true);
    rt.click("ctx-questions-head");
    rt.frame(super::motion_fold_tests::FRAME);
    assert!(rt.presented("ctx-questions-body").unwrap().0[3] > 30.0);
    assert!(!rt.state.gives.active());
    rt.click("ctx-questions-head");
    rt.frame(super::motion_fold_tests::FRAME);
    assert!(rt.presented("ctx-questions-body").map_or(0.0, |(r, _)| r[3]).abs() < 0.5);
}

#[test]
fn jump_to_the_request_is_a_working_button() {
    let record = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/ask.json"));
    let mut rt = panel(state_with(record));
    let elements = rt.elements();
    assert!(drawn(&elements, "ctx-questions-body"), "questions start open (web DEFAULT_OPEN)");
    let jump = by_key(&elements, "jump");
    assert_eq!(jump.role, "button");
    assert_eq!(jump.label.as_deref(), Some("Jump to the request"));
    let request_key = elements.iter().find_map(|e| e.key.as_deref().filter(|key| key.starts_with("request-") && !key.contains("-head") && !key.contains("-body") && !key.contains("-subject") && !key.contains("-chev"))).expect("the request card stands in the transcript").to_string();
    rt.click("jump");
    rt.frame(0.0);
    rt.frame(0.0);
    assert!(drawn(&rt.elements(), &request_key), "the request is still there after the jump");
}

fn context_state() -> State {
    let mut s = state_with(&agent_record("done"));
    let usage = |input: f64, cached: f64, output: f64| serde_json::json!({"turns":1,"steps":2,"input":input,"cachedInput":cached,"cacheWrite":0,"output":output,"cost":null,"llmMs":null,"ttftMs":null,"tokensPerSecond":null});
    let value = serde_json::json!({
        "status":"idle",
        "context":{"window":200000,"tokens":100000,"percent":50},
        "delegated":[
            {"id":"t1","parentChatId":"p","childChatId":"child-1","title":"child","harnessId":"omp","state":"result_available","outcome":"done","result":{"finalText":"ok","error":null,"usage":usage(12000.0,3000.0,5000.0)}},
            {"id":"t2","parentChatId":"p","childChatId":"child-2","title":"running","harnessId":"omp","state":"working","outcome":null,"result":null},
        ],
    });
    s.context_data = Some(crate::context_details::ContextData::from_value(&value, "", 0.0));
    s
}

#[test]
fn the_usage_card_carries_delegated_tokens_without_a_duplicate_rail_pie() {
    let mut rt = panel(context_state());
    let elements = rt.elements();
    assert!(drawn(&elements, "ctx-usage-body"), "usage starts open (web DEFAULT_OPEN memory)");
    assert!(texts(&elements).contains(&"Delegated work tokens"), "the delegated tokens row stands");
    let words = texts(&elements);
    assert!(words.iter().any(|text| text.contains("20k tokens across 1 child with reported usage · 3.0k cached input")), "its meta counts only the completed reported child: {words:?}");
    assert!(words.iter().any(|text| text.contains("Actual completed child-session totals")), "its caveat note stands");
    let row = by_key(&elements, "delegated-tokens");
    assert_eq!(row.label.as_deref(), Some("Open delegated child usage"));
    let card = by_key(&elements, "ctx-usage").rect;
    assert!(row.rect[0] >= card[0] + 3.0 && row.rect[0] + row.rect[2] <= card[0] + card[2] - 3.0, "the row insets inside its card: {:?} in {:?}", row.rect, card);
    // Both chevron rows centre their chevron on the row, not on the first line.
    for row_key in ["delegated-tokens", "usage"] {
        // The composer's ring shares the "usage" key; the panel row is the one inside this card.
        let r = elements.iter().find(|e| e.key.as_deref() == Some(row_key) && e.rect[0] >= card[0]).unwrap_or_else(|| panic!("{row_key} stands in the card")).rect;
        let chevron = elements.iter().find(|e| e.key.as_deref() == Some("go") && e.rect[1] + e.rect[3] / 2.0 >= r[1] && e.rect[1] + e.rect[3] / 2.0 <= r[1] + r[3]).unwrap_or_else(|| panic!("a chevron stands in {row_key}"));
        let (row_centre, chevron_centre) = (r[1] + r[3] / 2.0, chevron.rect[1] + chevron.rect[3] / 2.0);
        assert!((row_centre - chevron_centre).abs() <= 2.5, "{row_key} chevron centred: row {row_centre} chevron {chevron_centre}");
    }
    rt.click("delegated-tokens");
    rt.frame(0.0);

    // The folded rail leaves usage to the composer and keeps the races shortcut.
    let mut s = context_state();
    s.work = crate::context_ui::sample_work();
    let mut rt = Runtime::new(s, crate::view, (1280.0, 1000.0), rune::Env::new(true, 1.0));
    rt.frame(0.0);
    rt.frame(0.0);
    let elements = rt.elements();
    assert!(!elements.iter().any(|e| e.key.as_deref() == Some("rail-usage")));
    let header = by_key(&elements, "chat-header").rect;
    assert_eq!(by_key(&elements, "context-rail").rect[1], header[1] + header[3]);
    rt.click("rail-races");
    rt.frame(0.0);
    rt.frame(0.0);
    assert!(rt.state.ctx_open, "the races rail button opens the panel");
    assert!(drawn(&rt.elements(), "ctx-races-body"), "and unfolds the races card");
    assert_eq!(rt.state.prefs.value("context.folds")["races"], serde_json::Value::Bool(true), "the unfold is saved");
}


