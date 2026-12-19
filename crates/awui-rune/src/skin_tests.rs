//! Runtime proof for CHAT-06c's tool skins (`tool-card.css`): zen draws its
//! 24 px lines hung from the rail with a segment per line, no status column
//! and a chevron that only the pointer, the keyboard, opening or a phone
//! shows; lines draws the flat head with its by-kind counts and facts behind
//! the words; cards keeps its held head and "Used N tools". Hover is driven
//! through the real pointer; reduced motion stills the running segment.

use rune::Runtime;

use crate::State;

fn by_key<'a>(elements: &'a [rune::ElementInfo], key: &str) -> &'a rune::ElementInfo {
    elements.iter().find(|e| e.key.as_deref() == Some(key) && !e.exiting).unwrap_or_else(|| panic!("{key} is drawn"))
}

fn keys<'a>(elements: &'a [rune::ElementInfo], key: &str) -> Vec<&'a rune::ElementInfo> {
    elements.iter().filter(|e| e.key.as_deref() == Some(key) && !e.exiting).collect()
}

fn has_key(elements: &[rune::ElementInfo], key: &str) -> bool {
    elements.iter().any(|e| e.key.as_deref() == Some(key) && !e.exiting)
}

fn settle(rt: &mut Runtime<State>, step: f64, frames: usize) {
    for _ in 0..frames {
        rt.frame(step);
    }
}

/// One fixture turn open on its process fold, drawn in one skin.
fn runtime(turn: crate::model::Turn, style: awui_client::ToolStyle) -> Runtime<State> {
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    s.appearance.tool_style = Some(style);
    s.player.no_stream = true;
    s.open.insert("proc-p1".to_string());
    s.turns = vec![turn];
    s.ledger.merge(&mut s.turns_drawn, &s.turns.clone());
    Runtime::new(s, crate::view, (1280.0, 1800.0), rune::Env::new(true, 1.0))
}

#[test]
fn zen_draws_24px_lines_on_the_rail_with_segments_and_no_status_column() {
    let mut rt = runtime(crate::fixture::showcase(), awui_client::ToolStyle::Zen);
    settle(&mut rt, 0.0, 2);
    let elements = rt.elements();
    let card = by_key(&elements, "proc-p1");
    // The head is zen's 26 px, and the one line's head is 24 px.
    assert_eq!(by_key(&elements, "proc-p1-head").rect[3], 26.0, "the zen head is 26 px");
    assert_eq!(by_key(&elements, "call-t1-head").rect[3], 24.0, "a zen line is 24 px");
    // The sentence starts 38 px from the column edge: rail at 2, glyph 14..30, gap 8.
    let sentence = elements.iter().find(|e| e.text.as_deref() == Some("Edited src/server.ts")).expect("the first sentence is drawn");
    let at = sentence.rect[0] - card.rect[0];
    assert!((at - 38.0).abs() <= 1.5, "the sentence hangs at 38 px: {at}");
    // The body's rail border sits at 2 px, and nine segments hang on it (eight calls + one thought row).
    assert!((by_key(&elements, "proc-p1-steps").rect[0] - card.rect[0] - 2.0).abs() <= 1.5, "the rail is at 2 px");
    let segments = keys(&elements, "zen-segment");
    assert_eq!(segments.len(), 9, "one segment per row (8 calls + 1 thought): {}", segments.len());
    for seg in &segments {
        let rel = seg.rect[0] - card.rect[0];
        assert!((rel - 1.0).abs() <= 1.5, "the segment sits on the rail: {rel}");
        assert_eq!(seg.rect[3], 14.0, "the segment is the line less its 5 px ends");
    }
    // At rest a settled segment waits invisible; the chevron too, and no status column draws.
    assert!(segments.iter().all(|seg| seg.opacity < 0.05), "resting segments are hidden: {:?}", segments.iter().map(|s| s.opacity).collect::<Vec<_>>());
    assert_eq!(by_key(&elements, "call-t1-chev").opacity, 0.0, "the resting chevron is hidden");
    assert!(!has_key(&elements, "status"), "zen has no status column");
    let rules = elements.iter().filter(|e| e.rect[3] == 1.0 && e.fill == rt.state.theme.hairline() && e.rect[0] >= card.rect[0] && e.rect[1] >= card.rect[1] && e.rect[1] <= card.rect[1] + card.rect[3]).count();
    assert_eq!(rules, 0, "zen drops every row hairline (its rail is a border, not a rule)");
    assert!(!has_key(&elements, "proc-p1-head-rule"), "zen has no head rule");
    assert!(!has_key(&elements, "kinds"), "zen shows no kind stack");
}

#[test]
fn zen_hover_lights_the_segment_and_slides_the_chevron_in() {
    let mut rt = runtime(crate::fixture::showcase(), awui_client::ToolStyle::Zen);
    settle(&mut rt, 0.0, 2);
    let head = by_key(&rt.elements(), "call-t2-head").rect;
    rt.pointer_move(head[0] + head[2] / 2.0, head[1] + head[3] / 2.0);
    settle(&mut rt, 0.05, 20);
    assert!(rt.state.is_open("zen-hover-t2"), "the pointer rests on t2");
    let elements = rt.elements();
    // t2's segment (the second drawn) is lit accent at full strength.
    let segments = keys(&elements, "zen-segment");
    assert_eq!(segments[1].fill, rt.state.theme.accent, "the hovered segment lights");
    assert!(segments[1].opacity > 0.9, "the hovered segment is full: {}", segments[1].opacity);
    // Its chevron has slid in; a neighbour's has not.
    assert!(by_key(&elements, "call-t2-chev").opacity > 0.6, "the hovered chevron shows: {}", by_key(&elements, "call-t2-chev").opacity);
    assert_eq!(by_key(&elements, "call-t1-chev").opacity, 0.0, "the neighbour's chevron stays hidden");
    // Moving away lets both settle back.
    rt.pointer_move(5.0, 5.0);
    settle(&mut rt, 0.05, 20);
    let elements = rt.elements();
    assert!(by_key(&elements, "call-t2-chev").opacity < 0.05, "the chevron settles back: {}", by_key(&elements, "call-t2-chev").opacity);
}

#[test]
fn zen_running_and_failed_segments_carry_their_state() {
    // Running: the segment holds the accent (breathing on the working clock).
    let mut rt = runtime(crate::fixture::running(), awui_client::ToolStyle::Zen);
    settle(&mut rt, 0.0, 2);
    let elements = rt.elements();
    let segments = keys(&elements, "zen-segment");
    assert_eq!(segments.len(), 3, "one segment per call in the running turn");
    assert_eq!(segments[2].fill, rt.state.theme.accent, "the running segment is the accent");
    assert!(segments[2].opacity >= 0.5, "the running segment shows: {}", segments[2].opacity);
    assert_eq!(segments[0].opacity, 0.0, "a settled neighbour's segment waits");

    // Reduced motion: the running segment is still at full strength, frame to frame.
    let mut rt = runtime(crate::fixture::running(), awui_client::ToolStyle::Zen);
    rt.state.reduced = true;
    settle(&mut rt, 0.0, 2);
    let elements = rt.elements();
    let first = keys(&elements, "zen-segment")[2].opacity;
    settle(&mut rt, 0.3, 4);
    let elements = rt.elements();
    let second = keys(&elements, "zen-segment")[2].opacity;
    assert_eq!(first, 1.0, "reduced motion holds the segment still");
    assert_eq!(first, second, "and keeps it still");

    // Failed: the segment and the lead both wear the failure ink.
    let mut rt = runtime(crate::fixture::failed(), awui_client::ToolStyle::Zen);
    settle(&mut rt, 0.0, 2);
    let elements = rt.elements();
    let fail_ink = crate::chat_ui::fail_ink(&rt.state.theme);
    let segments = keys(&elements, "zen-segment");
    assert_eq!(segments[1].fill, fail_ink, "the failed segment is the failure ink");
    assert_eq!(segments[1].opacity, 1.0);
}

#[test]
fn lines_draws_the_flat_head_by_kind_counts_and_facts_behind_the_words() {
    let mut rt = runtime(crate::fixture::showcase(), awui_client::ToolStyle::Lines);
    settle(&mut rt, 0.0, 2);
    let elements = rt.elements();
    let card = by_key(&elements, "proc-p1");
    // The flat head: 30 px, a hairline rule under it, no kind stack, no card face.
    assert_eq!(by_key(&elements, "proc-p1-head").rect[3], 30.0, "the lines head is 30 px");
    assert_eq!(by_key(&elements, "proc-p1-head-rule").rect[3], 1.0, "one hairline under the head");
    // Lines keeps a hairline between rows (only zen drops them all).
    let rules = elements.iter().filter(|e| e.rect[3] == 1.0 && e.fill == rt.state.theme.hairline() && e.rect[0] >= card.rect[0] && e.rect[1] >= card.rect[1] && e.rect[1] <= card.rect[1] + card.rect[3]).count();
    assert!(rules >= 8, "row hairlines plus the head rule: {rules}");
    assert!(!has_key(&elements, "kinds"), "lines shows no kind stack");
    // The counts name what the run ran, by kind, first three with an ellipsis.
    assert_eq!(by_key(&elements, "count").text.as_deref(), Some("·  1 read, 1 search, 1 edit, …"));
    assert_eq!(by_key(&elements, "label").text.as_deref(), Some("Worked for 1s"));
    // A flat row is the 32 px pitch (26 + 6), its fact right behind the words.
    assert_eq!(by_key(&elements, "call-t5-head").rect[3], 32.0, "a lines row is 32 px");
    let head = by_key(&elements, "call-t5-head");
    let fact = elements.iter().find(|e| e.key.as_deref() == Some("fact") && e.text.as_deref() == Some("5 lines")).expect("the read's fact is drawn");
    assert!(fact.rect[0] > card.rect[0] + 40.0, "the fact follows the lead and sentence");
    assert!(fact.rect[0] + fact.rect[2] < head.rect[0] + head.rect[2] - 80.0, "the fact is not pinned right: {} of {}", fact.rect[0] + fact.rect[2], head.rect[0] + head.rect[2]);
    // The status column stays, on the right.
    assert!(has_key(&elements, "status"), "lines keeps its status column");
    assert!(!has_key(&elements, "zen-segment"), "lines has no rail segments");
}

#[test]
fn cards_keep_the_held_head_used_counts_and_status_column() {
    let mut rt = runtime(crate::fixture::showcase(), awui_client::ToolStyle::Cards);
    settle(&mut rt, 0.0, 2);
    let elements = rt.elements();
    assert_eq!(by_key(&elements, "proc-p1-head").rect[3], 40.0, "the card head is 40 px");
    assert_eq!(by_key(&elements, "count").text.as_deref(), Some("·  Used 8 tools"));
    assert!(has_key(&elements, "status"), "cards keep the status column");
    assert!(!has_key(&elements, "zen-segment"), "cards have no rail segments");
    assert!(!has_key(&elements, "proc-p1-head-rule"), "cards have no flat head rule");
}

/// The recorded showcase in the zen skin, its edit call opened.
fn record_zen(open_call: &str) -> Runtime<State> {
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    s.appearance.tool_style = Some(awui_client::ToolStyle::Zen);
    s.load_record(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/showcase.json")));
    for turn in &s.turns {
        if let Some(process) = &turn.process {
            if process.steps.iter().any(|step| matches!(step, crate::model::Step::Tool(call) if call.id == open_call)) {
                s.open.insert(format!("proc-{}", process.id));
                s.open.insert(format!("call-{open_call}"));
            }
        }
    }
    Runtime::new(s, crate::view, (1280.0, 1800.0), rune::Env::new(true, 1.0))
}

#[test]
fn zen_open_body_hangs_under_the_sentence_and_the_segment_runs_beside_it() {
    let mut rt = record_zen("show-1");
    settle(&mut rt, 0.0, 3);
    let elements = rt.elements();
    let card_left = elements.iter().find(|e| e.key.as_deref().is_some_and(|k| k.starts_with("proc-process"))).expect("the card is drawn").rect[0];
    // The head stands above its body: nothing in the stack is displaced by the rail segment.
    let head = by_key(&elements, "call-show-1-head");
    let diff_top = by_key(&elements, "diff").rect[1];
    let head_bottom = head.rect[1] + head.rect[3];
    assert!(diff_top >= head_bottom - 0.5 && diff_top < head_bottom + 40.0, "the body follows the head undisplaced: head bottom {head_bottom} diff top {diff_top}");
    // The opened body hangs from the sentence's column: its content (the diff
    // block inside the body's padding) starts 38 px from the edge.
    let body = by_key(&elements, "diff");
    let at = body.rect[0] - card_left;
    assert!((at - 38.0).abs() <= 2.0, "the zen body hangs at 38 px: {at}");
    // Open row's segment stays lit in the quiet ink at its head.
    let segments = keys(&elements, "zen-segment");
    let open_seg = segments.iter().find(|seg| seg.opacity == 0.55).expect("the open row's segment is quiet");
    assert_eq!(open_seg.fill, rt.state.theme.muted);
    assert_eq!(open_seg.rect[3], 14.0, "the segment is the line less its 5 px ends");
    // And its chevron stays shown while open.
    assert_eq!(by_key(&elements, "call-show-1-chev").opacity, 0.7);
}

#[test]
fn cards_open_tool_tile_spans_full_card_width_and_single_call_drops_top_rule() {
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    s.appearance.tool_style = Some(awui_client::ToolStyle::Cards);
    s.load_record(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/showcase.json")));
    for turn in &s.turns {
        if let Some(process) = &turn.process {
            if process.steps.iter().any(|step| matches!(step, crate::model::Step::Tool(call) if call.id == "show-1")) {
                s.open.insert(format!("proc-{}", process.id));
                s.open.insert("call-show-1".to_string());
            }
        }
    }
    let mut rt = Runtime::new(s, crate::view, (1280.0, 1800.0), rune::Env::new(true, 1.0));
    settle(&mut rt, 0.0, 3);
    let elements = rt.elements();
    let card = elements.iter().find(|e| e.key.as_deref().is_some_and(|k| k.starts_with("proc-process"))).expect("process card");
    let open_row = by_key(&elements, "call-show-1");
    let diff = by_key(&elements, "diff");
    assert!((open_row.rect[2] - card.rect[2]).abs() <= 2.0, "open row spans card: {} vs {}", open_row.rect[2], card.rect[2]);
    assert!((diff.rect[2] - card.rect[2]).abs() <= 2.0, "diff runs edge to edge: {} vs {}", diff.rect[2], card.rect[2]);
    assert_eq!(open_row.fill, rt.state.theme.code_bg(), "open cards row fills code_bg seamlessly");
    assert!(elements.iter().any(|e| e.key.as_deref() == Some("tool-card-note")), "short non-echo output draws compact note");
    assert!(!elements.iter().any(|e| e.key.as_deref() == Some("output-block")), "no nested output-block card for diff note");

    // Single-call card: no hairline above the sole tool row.
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    s.load_record(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/testrun.json")));
    let mut rt = Runtime::new(s, crate::view, (1280.0, 900.0), rune::Env::new(true, 1.0));
    settle(&mut rt, 0.0, 3);
    let elements = rt.elements();
    let single = elements.iter().find(|e| e.key.as_deref().is_some_and(|k| k.starts_with("proc-process"))).expect("single card");
    let top_rules = elements.iter().filter(|e| {
        e.rect[3] == 1.0 && e.fill == rt.state.theme.hairline() && e.rect[0] >= single.rect[0] && e.rect[0] + e.rect[2] <= single.rect[0] + single.rect[2] + 1.0 && (e.rect[1] - single.rect[1]).abs() <= 4.0
    }).count();
    assert_eq!(top_rules, 0, "a single-call card has no top rule");
}

#[test]
fn thought_rows_align_with_tool_rows_in_lines_and_zen_and_zen_phone_keeps_facts_whole() {
    // Lines: thought head shares the tool head's x and height.
    let mut rt = runtime(crate::fixture::showcase(), awui_client::ToolStyle::Lines);
    settle(&mut rt, 0.0, 2);
    let elements = rt.elements();
    let tool_head = by_key(&elements, "call-t8-head");
    let thought_head = by_key(&elements, "thought-th1-head");
    assert!((thought_head.rect[0] - tool_head.rect[0]).abs() <= 0.5, "lines thought aligns with tool");
    assert_eq!(thought_head.rect[3], 32.0, "lines thought matches 32 px pitch");

    // Zen: thought head shares the tool head's x and 24 px height.
    let mut rt = runtime(crate::fixture::showcase(), awui_client::ToolStyle::Zen);
    settle(&mut rt, 0.0, 2);
    let elements = rt.elements();
    let tool_head = by_key(&elements, "call-t8-head");
    let thought_head = by_key(&elements, "thought-th1-head");
    assert!((thought_head.rect[0] - tool_head.rect[0]).abs() <= 0.5, "zen thought aligns with tool");
    assert_eq!(thought_head.rect[3], 24.0, "zen thought matches 24 px pitch");

    // Zen phone: facts stay untruncated beside the sentence.
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    s.appearance.tool_style = Some(awui_client::ToolStyle::Zen);
    s.player.no_stream = true;
    s.open.insert("proc-p1".to_string());
    s.turns = vec![crate::fixture::showcase()];
    s.ledger.merge(&mut s.turns_drawn, &s.turns.clone());
    let mut rt = Runtime::new(s, crate::view, (390.0, 844.0), rune::Env::new(true, 1.0));
    settle(&mut rt, 0.0, 3);
    let elements = rt.elements();
    let passed = elements.iter().find(|e| e.text.as_deref() == Some("5 passed")).expect("5 passed is shown");
    assert!(passed.rect[2] >= 48.0, "zen phone keeps 5 passed uncrushed: {}", passed.rect[2]);
}
