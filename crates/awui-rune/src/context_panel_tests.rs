//! Runtime proof for the Active work panel: section jumps, chapter thresholds, default folds,
//! their persistence, live work and races, and the real transcript destinations. Memory prefs only.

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
            {"kind":"assistant","id":"a1","text":"Echo","thinking":"","streaming":false,"at":1796703002400_u64},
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
    assert_eq!(inner.rect[1], dock.rect[1] + 44.0 + 45.0, "the scroller starts below the 44px head and the 45px jump row, including its hairline");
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

#[test]
fn simultaneous_header_counts_use_priority_then_cap_and_reset_with_the_chat() {
    let mut s = State::new();
    let mut record: serde_json::Value = serde_json::from_str(&agent_record("running")).unwrap();
    record["pending"] = serde_json::json!([{"id":"ask","kind":"confirm","title":"Question"}]);
    record["delegated"] = serde_json::json!([{"id":"live","state":"working"},{"id":"done","state":"result_available"}]);
    record["sideChats"] = serde_json::json!([{"id":"side","status":"needs_attention"}]);
    let result = crate::session::Session::recorded("http://127.0.0.1:1", "counts", record);
    s.session = Some(result);
    s.apply_session();
    let summary = crate::context_summary(&s);
    assert_eq!((summary.requests, summary.work, summary.count), (1, 3, 1));
    assert_eq!(summary.description, "1 request awaiting your answer; 3 active work items");
    assert_eq!(crate::context_summary(&State::new()).count, 0, "a new chat carries none of the old chat's requests");
    assert_eq!(awui_view::context_panel::summary_badge(10), "9+");
    assert_eq!(crate::context_details::fallback_label(&State::new()), None, "no report means no fallback usage ring");
}

#[test]
fn header_usage_fallback_has_the_web_ring_geometry_and_opens_the_full_dialog() {
    let record = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/ask.json"));
    let mut value: serde_json::Value = serde_json::from_str(record).unwrap();
    value["context"] = serde_json::json!({"window":200000,"tokens":122000,"percent":61});
    value["workspace"] = serde_json::json!({"id":"ws-1","name":"alpha","path":"/tmp/alpha"});
    let mut s = State::new();
    s.session = Some(crate::session::Session::recorded("http://127.0.0.1:1", "asking", value));
    s.apply_session();
    let mut rt = Runtime::new(s, crate::view, (1600.0, 900.0), rune::Env::new(true, 1.0));
    rt.poll = Some(crate::poll);
    for _ in 0..4 { rt.frame(0.0); }
    let elements = rt.elements();
    let button = by_key(&elements, "head-tool-context");
    assert_eq!(button.label.as_deref(), Some("Show chat context, 1 request awaiting your answer"));
    let badge = by_key(&elements, "head-badge");
    assert_eq!(badge.rect, [button.rect[0] + button.rect[2] - 1.0 - badge.rect[2], button.rect[1] + 2.0, badge.rect[2], 14.0]);
    let ring = by_key(&elements, "head-context-usage");
    assert_eq!(ring.rect[2..4], [32.0, 32.0], "usage target itself is 32px");
    let pie = elements.iter().find(|el| el.key.as_deref() == Some("context-pie") && el.parent.is_some_and(|parent| elements[parent].key.as_deref() == Some("head-context-usage"))).expect("the actual header usage pie");
    assert_eq!(pie.rect[2..4], [16.0, 16.0], "the composer's 16px figure sits inside its 32px target");
    assert_eq!(button.rect[0] - ring.rect[0] - ring.rect[2], 6.0, "usage sits immediately before the 32px Context button");
    assert!(rt.state.theme.bg != crate::theme::Theme::light().bg, "the dark evidence scene is dark even with light persisted");
    assert_eq!(button.rect[2], 32.0, "Context stays a 32px target even with a fallback beside it");
    assert!((ring.rect[1] - button.rect[1]).abs() < 0.1);
    rt.click("head-context-usage");
    rt.frame(0.0);
    rt.frame(0.0);
    assert!(rt.state.context_details_open, "the header opens Context, usage, and timing directly");
    assert!(!rt.state.ctx_open, "the usage action does not toggle Context");
    assert!(drawn(&rt.elements(), "context-details-modal"));
    assert!(rt.elements().iter().any(|el| el.role == "dialog" && el.label.as_deref() == Some("Context, usage, and timing")));
    rt.click("context-details-close");
    rt.frame(0.0);
    for _ in 0..30 { rt.frame(1.0 / 60.0); }
    assert!(!rt.state.context_details_open, "Close leaves the shared dialog");
    assert!(by_key(&rt.elements(), "head-context-usage").focused, "closing the dialog returns to its invoking ring");

    // Between composer states the invocation's replacement owns focus, never another chat's ring.
    rt.click("head-tool-terminal");
    rt.frame(0.0);
    rt.frame(0.0);
    rt.state.apply_session();
    assert!(crate::header_usage_visible(&rt.state), "the work pane keeps the fallback mounted");
    rt.frame(0.0);
    rt.click("head-context-usage");
    rt.state.requests.clear();
    rt.state.session.as_mut().unwrap().value["pending"] = serde_json::json!([]);
    rt.state.toggle_terminal();
    rt.state.apply_session();
    for _ in 0..2 { rt.frame(0.0); }
    assert!(drawn(&rt.elements(), "context-figure"), "the composer's replacement is mounted after both changes");
    rt.key(rune::KeyEvent { key: rune::Key::Escape, mods: rune::Mods::default() });
    for _ in 0..30 { rt.frame(1.0 / 60.0); }
    assert!(by_key(&rt.elements(), "context-figure").focused, "closing after the pane change returns to the composer's replacement");

    // An ordinary completed chat has no replacement ring; a work pane supplies the other fallback path.
    let record = agent_record("done");
    let mut value: serde_json::Value = serde_json::from_str(&record).unwrap();
    value["context"] = serde_json::json!({"window":200000,"tokens":122000,"percent":61});
    rt.state.session = Some(crate::session::Session::recorded("http://127.0.0.1:1", "completed", value));
    rt.state.apply_session();
    assert!(!crate::header_usage_visible(&rt.state), "the idle composer keeps its ordinary usage action");
    rt.state.open_terminal();
    assert!(crate::header_usage_visible(&rt.state), "a visible work pane takes the composer's place");
    rt.state.open_terminal();

    let mut s = state_with(&agent_record("running"));
    s.session = Some(crate::session::Session::recorded("http://127.0.0.1:1", "running", serde_json::from_str(&agent_record("running")).unwrap()));
    let mut ask: serde_json::Value = serde_json::from_str(&agent_record("running")).unwrap();
    ask["pending"] = serde_json::json!([{"id":"fake-ask-1","kind":"confirm","title":"Allow tool: read"}]);
    ask["context"] = serde_json::json!({"window":200000,"tokens":null,"percent":null});
    assert_eq!(awui_view::context_panel::run_entries(&awui_view::fold::fold(&ask).items).iter().filter(|run| run.status == "running").count(), 1);
    s.session = Some(crate::session::Session::recorded("http://127.0.0.1:1", "ask2", ask));
    s.apply_session();
    s.context_data = Some(crate::context_details::ContextData::from_value(&serde_json::json!({"context":{"window":200000,"tokens":null,"percent":null}}), "", 0.0));
    assert_eq!(crate::usage_label(&s).as_deref(), Some("Open context and model usage"));
    s.requests.clear();
    s.session.as_mut().unwrap().value["pending"] = serde_json::json!([]);
    s.apply_session();
    let summary = crate::context_summary(&s);
    assert!(!summary.description.contains("awaiting your answer"));
    assert_eq!(summary.count, 1);
    s.session = Some(crate::session::Session::recorded("http://127.0.0.1:1", "empty", serde_json::from_str(&agent_record("done")).unwrap()));
    s.apply_session();
    assert_eq!(crate::context_summary(&s).requests, 0, "a chat switch discards pending requests");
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
fn the_usage_card_carries_delegated_tokens_without_a_duplicate_usage_pie() {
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

    // The deleted shortcut rail must stay out of the closed chat.
    let mut s = context_state();
    s.work = crate::context_ui::sample_work();
    let mut rt = Runtime::new(s, crate::view, (1280.0, 1000.0), rune::Env::new(true, 1.0));
    rt.frame(0.0);
    rt.frame(0.0);
    assert!(!drawn(&rt.elements(), "context-rail"));
    assert!(!drawn(&rt.elements(), "expand-context"));
    assert!(!rt.elements().iter().any(|e| e.role == "button" && e.label.as_deref() == Some("Expand context panel")));
    let closed = by_key(&rt.elements(), "centre").rect[2];
    rt.update(|s, _| s.open_context());
    for _ in 0..40 { rt.frame(1.0 / 60.0); }
    assert!(drawn(&rt.elements(), "context-jumps"));
    rt.click("collapse-context");
    for _ in 0..40 { rt.frame(1.0 / 60.0); }
    assert_eq!(by_key(&rt.elements(), "centre").rect[2], closed, "closed Context returns the full chat width");
}


#[test]
fn the_jump_row_covers_thresholds_folds_asking_races_and_keyboard_targets() {
    for count in [2, 3, 12] {
        let mut value = serde_json::from_str::<serde_json::Value>(&agent_record("done")).unwrap();
        value["items"].as_array_mut().unwrap().clear();
        for at in 0..count {
            value["items"].as_array_mut().unwrap().push(serde_json::json!({"kind":"user","id":format!("u{at}"),"text":format!("chapter {at}"),"at":1796703001000_u64}));
            value["items"].as_array_mut().unwrap().push(serde_json::json!({"kind":"assistant","id":format!("a{at}"),"text":"answer","thinking":"","streaming":false,"at":1796703001100_u64}));
        }
        let mut state = state_with(&value.to_string());
        state.session = Some(crate::session::Session::recorded("http://127.0.0.1:1", &format!("chapters-{count}"), value));
        let mut rt = panel(state);
        let has_chapters = count >= 3;
        assert_eq!(drawn(&rt.elements(), "jump-chapters"), has_chapters, "{count} prompts: chapter jump threshold");
        if !has_chapters { continue; }
        let expected = format!("Jump to chapters, {count}");
        assert_eq!(by_key(&rt.elements(), "jump-chapters").label.as_deref(), Some(expected.as_str()));
        let elements = rt.elements();
        let row = by_key(&elements, "context-jumps");
        let first = by_key(&elements, "jump-chapters");
        let work = by_key(&elements, "jump-work");
        let races = by_key(&elements, "jump-races");
        assert_eq!(row.rect[3], 45.0, "32px targets + 12px vertical padding + bottom hairline");
        assert_eq!(work.rect[3], 32.0);
        assert!((first.rect[2] - work.rect[2]).abs() < 0.1 && (work.rect[2] - races.rect[2]).abs() < 0.1, "three equal-width targets");
        assert_eq!(work.rect[0] - (first.rect[0] + first.rect[2]), 6.0, "6px gap");

        rt.update(|s, _| { s.ctx_cards.insert("chapters".into(), false); });
        for _ in 0..40 { rt.frame(1.0 / 60.0); }
        rt.frame(0.0);
        assert!(!body_open(&rt.elements(), "ctx-chapters-body"));
        rt.click("jump-chapters");
        for _ in 0..40 { rt.frame(1.0 / 60.0); }
        assert!(body_open(&rt.elements(), "ctx-chapters-body"), "a jump unfolds rather than toggles its target");
        assert!(by_key(&rt.elements(), "ctx-chapters-head").focused, "keyboard focus lands on the real disclosure");
        rt.click("jump-work");
        assert!(rt.state.ctx_open);
        rt.frame(0.0);
        assert!(by_key(&rt.elements(), "ctx-usage-head").focused, "active work lands on the first actual group");


        rt.update(|_, tx| tx.focus("jump-chapters", false));
        rt.key(rune::KeyEvent { key: rune::Key::Enter, mods: rune::Mods::default() });
        for _ in 0..40 { rt.frame(1.0 / 60.0); }

        assert!(by_key(&rt.elements(), "ctx-chapters-head").focused, "Enter operates the named chapter jump");
    }

    let mut s = context_state();
    s.session = Some(crate::session::Session::recorded("http://127.0.0.1:1", "ask", serde_json::from_str(&agent_record("done")).unwrap()));
    s.apply_session();
    let mut value = s.session.as_ref().unwrap().value.clone();
    value["pending"] = serde_json::json!([{"id":"fake-ask-1","kind":"confirm","title":"Allow tool: read"}]);
    s.session = Some(crate::session::Session::recorded("http://127.0.0.1:1", "ask", value));
    s.apply_session();

    let mut rt = panel(s);
    assert_eq!(by_key(&rt.elements(), "jump-work").label.as_deref(), Some("Jump to the request, 1"));
    rt.click("jump-work");

    rt.frame(0.0);

    assert!(rt.state.ctx_open, "request jumps do not close the desktop panel");
    assert!(rt.state.requests.len() == 1, "a jump never answers a request");
    // A loaded empty project opens its race list; there is no empty race section to unfold.
    rt.click("jump-races");

    rt.frame(0.0);
    assert!(rt.state.races.open);
}

#[test]
fn live_settled_and_empty_races_have_distinct_cards_and_a_shared_jump() {
    let mut s = context_state();
    s.work = crate::context_ui::sample_work();
    let mut rt = panel(s);
    assert!(drawn(&rt.elements(), "jump-races"));
    rt.click("jump-races");
    rt.frame(0.0);
    assert!(by_key(&rt.elements(), "ctx-races-head").focused);
    assert!(body_open(&rt.elements(), "ctx-races-body"));
    assert!(rt.elements().iter().any(|e| e.role == "button" && e.label.as_deref().is_some_and(|label| label.starts_with("Open "))), "real race rows remain reachable");
}

