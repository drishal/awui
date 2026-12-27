//! Runtime proof for the reading tools: find in chat's exact marks, the sticky prompt's whole-turn bounds, the tick
//! rail's current and live states, and the chapters card's active row and marks. Each test draws the real client in a
//! real Rune `Runtime`, scrolls it, and reads what the person would see (element fills, widths) rather than a helper's
//! opinion. The pure selectors themselves are tested where they live (`awui_view::find`, `sticky_prompt`, `turn_spy`).


use rune::{Runtime, TextEdit};
use serde_json::json;

use crate::find_exact::Target;
use crate::find_ui;
use crate::model::Turn;
use crate::State;

fn turn(id: &str, prompt: &str, answer: &str) -> Turn {
    Turn {
        id: id.into(),
        prompt: prompt.into(),
        time: "9:40".into(),
        process: None,
        work_after: None, pages: Vec::new(), model_switch: None,
        answer: answer.into(),
        files: Vec::new(),
        plan: None,
        running: false,
        answer_streaming: false, prompt_source: None, answer_error: None, ending: None, errors: Vec::new(), after: Vec::new(),
    }
}

fn session() -> crate::session::Session {
    crate::session::Session::recorded("http://127.0.0.1:1", "reading-tools", json!({
        "sessionId": "fake:reading-tools", "chatId": "reading-tools", "harnessId": "fake", "status": "idle",
        "title": "reading tools", "items": [], "pending": [], "capabilities": {},
        "workspace": {"id": "ws", "path": "/workspace/demo", "name": "demo"}
    }))
}

/// A live client in a window of `size`, drawing `turns` through the virtual transcript.
fn runtime_with(turns: Vec<Turn>, size: (f32, f32)) -> Runtime<State> {
    let mut s = State::new();
    s.player.no_stream = true;
    s.ledger.merge(&mut s.turns_drawn, &turns);
    s.turns = turns;
    s.session = Some(session());
    // The transcript's scroll statics belong to the process: a still left by another test must not move this one.
    crate::TRANSCRIPT_OFFSET_Y.with(|offset| offset.set(0.0));
    crate::FROM_END.with(|end| end.set(0.0));
    Runtime::new(s, crate::view, size, rune::Env::new(true, 1.0))
}

fn settle(rt: &mut Runtime<State>, frames: usize) {
    for _ in 0..frames {
        rt.frame(1.0 / 60.0);
    }
}

fn width(rt: &Runtime<State>, key: &str) -> f32 {
    rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key)).map_or(-1.0, |e| e.rect[2])
}

#[test]
fn desktop_transcript_and_composer_share_edges_with_or_without_the_rail() {
    for (viewport, cap) in [(1280.0, crate::ui::CHAT_COL), (1568.0, crate::ui::CHAT_COL), (1280.0, f32::INFINITY)] {
        for count in [2, 4] {
            let turns = (0..count).map(|i| turn(&format!("u{i}"), "A prompt", "A reply")).collect();
            let mut rt = runtime_with(turns, (viewport, 800.0));
            rt.update(|s, _| s.chat_width_px = cap);
            settle(&mut rt, 40);
            let elements = rt.elements();
            let rect = |key| elements.iter().find(|e| e.key.as_deref() == Some(key)).unwrap_or_else(|| panic!("{key} is missing")).rect;
            let turns = rect("turns");
            let dock = rect("composer-card");
            assert!((turns[0] - dock[0]).abs() < 1.0 && (turns[2] - dock[2]).abs() < 1.0, "at {viewport}px, cap {cap}, {count} prompts: turns {turns:?}, dock {dock:?}");
        }
    }
}

fn labels(rt: &Runtime<State>) -> Vec<String> {
    rt.elements().into_iter().filter_map(|e| e.label).collect()
}

/// Whether two window-point boxes overlap at all.
fn overlaps(a: [f32; 4], b: [f32; 4]) -> bool {
    a[0] < b[0] + b[2] && b[0] < a[0] + a[2] && a[1] < b[1] + b[3] && b[1] < a[1] + a[3]
}

/// The drawn rectangle of the highlight keyed `key` inside the transcript, in window points: the union of its line
/// boxes, read after layout through Rune's own highlight query. `None` when no mounted text paints it.
fn highlight_rect(rt: &mut Runtime<State>, key: &str) -> Option<[f32; 4]> {
    let slot: std::rc::Rc<std::cell::RefCell<Option<[f32; 4]>>> = std::rc::Rc::new(std::cell::RefCell::new(None));
    let sink = slot.clone();
    rt.update(move |_s, tx| {
        tx.read_highlights_after_layout("transcript", [key.to_string()], move |_s: &mut State, batch, tx| {
            let lines = batch.highlights.first().and_then(|hl| hl.as_ref()).map(|hl| batch.window_lines(hl)).unwrap_or_default();
            *sink.borrow_mut() = lines.into_iter().reduce(|a, b| {
                let (x, y) = (a[0].min(b[0]), a[1].min(b[1]));
                let (right, bottom) = ((a[0] + a[2]).max(b[0] + b[2]), (a[1] + a[3]).max(b[1] + b[3]));
                [x, y, right - x, bottom - y]
            });
            tx.live_only();
        });
    });
    rt.frame(1.0 / 60.0);
    *slot.borrow()
}

#[test]
fn find_paints_the_prompts_words_and_reveals_the_answers_own_row() {
    let turns = vec![
        turn("u1", "Find the needle here", "No match in this reply"),
        turn("u2", "Second ask", "The needle is in this answer, near its end"),
        turn("u3", "Third ask", "Nothing at all"),
    ];
    let mut rt = runtime_with(turns, (1280.0, 800.0));
    settle(&mut rt, 20);
    rt.update(|s, _tx| {
        find_ui::open(s);
        s.find.text = TextEdit::new("needle");
    });
    settle(&mut rt, 4);
    assert_eq!(find_ui::hits(&rt.state), ["u1", "u2"], "both the prompt and the answer hold the word");

    rt.update(|s, tx| find_ui::step(s, 1, tx));
    assert_eq!(rt.state.find_hit, Some(Target::Prompt { turn_id: "u1".into() }));
    settle(&mut rt, 8);
    // The prompt draws its own text, so the mark lands on real glyphs and is addressable by name.
    assert!(rt.find("find-hit-turn-u1-0").is_some(), "the prompt's own words take the mark");

    rt.update(|s, tx| find_ui::step(s, 1, tx));
    assert_eq!(rt.state.find_hit, Some(Target::Answer { turn_id: "u2".into() }));
    settle(&mut rt, 12);
    // An answer is its own virtual row: revealing `turn-u2` (the prompt) would have left the words off screen.
    assert!(rt.find("ans-u2").is_some(), "the answer's row is mounted for the reveal");
    assert!(matches!(rt.state.find_hit, Some(Target::Answer { .. })), "stepping names the answer, not its prompt");

    rt.update(|s, tx| find_ui::step(s, 1, tx));
    assert_eq!(rt.state.find_hit, Some(Target::Prompt { turn_id: "u1".into() }), "navigation wraps");
}

#[test]
fn find_reaches_a_match_two_thousand_turns_up_and_paints_it() {
    let turns = crate::transcript_rows::long_history();
    let mut rt = runtime_with(turns, (1280.0, 800.0));
    settle(&mut rt, 240);
    rt.update(|s, _tx| {
        find_ui::open(s);
        s.find.text = TextEdit::new("Question 1990");
    });
    settle(&mut rt, 4);
    assert_eq!(find_ui::hits(&rt.state), ["u1990"]);
    // The window sits at the end of the chat: the match's row is not built yet.
    assert!(rt.find("turn-u1990").is_none(), "the window has not mounted the match's row");

    rt.update(|s, tx| find_ui::step(s, 1, tx));
    settle(&mut rt, 12);
    assert!(rt.find("turn-u1990").is_some(), "stepping mounts the offscreen turn");
    assert!(rt.find("find-hit-turn-u1990-0").is_some(), "and paints the very words that matched");
    // The rows reachable at once are still a window, never the whole transcript.
    let mounted = rt.elements().iter().filter(|e| e.key.as_deref().is_some_and(|k| k.starts_with("turn-u"))).count();
    assert!(mounted < 60, "mounted {mounted} prompt rows");
}

#[test]
fn the_sticky_bar_keeps_a_turn_open_through_its_answer() {
    let mut s = State::new();
    s.turns = (0..3).map(|i| turn(&format!("u{i}"), &format!("Question {i}"), "Reply")).collect();
    // Window points: turn 0's prompt has scrolled out above the frame and its own answer still reaches past the 32 px
    // bar, while turn 1's prompt is still below it. Reading the prompt row alone ends turn 0 at -140 and hides the bar.
    let layout = |key: &str| match key {
        "transcript" => Some([0.0, 0.0, 900.0, 700.0]),
        key if key.starts_with("turn-u") => Some([0.0, -200.0 + key.strip_prefix("turn-u")?.parse::<f32>().ok()? * 200.0, 700.0, 60.0]),
        key if key.starts_with("prompt-bubble-row-u") => Some([0.0, -200.0 + key.strip_prefix("prompt-bubble-row-u")?.parse::<f32>().ok()? * 200.0, 700.0, 48.0]),
        key if key.starts_with("ans-u") => Some([0.0, -140.0 + key.strip_prefix("ans-u")?.parse::<f32>().ok()? * 200.0, 700.0, 200.0]),
        _ => None,
    };
    assert_eq!(crate::transcript_nav::sticky_for_test(&s, &layout), Some((0, "u0".into(), "Question 0".into())), "the answer keeps turn 0 open");

    // With the answers short enough to end above the bar, the turn is over and no prompt belongs at the top.
    let short = |key: &str| if key.starts_with("ans-u") { Some([0.0, -120.0, 700.0, 10.0]) } else { layout(key) };
    assert_eq!(crate::transcript_nav::sticky_for_test(&s, &short), None, "a turn that ended above the view names nothing");
}

#[test]
fn three_chapters_mark_the_one_in_view_current() {
    // Tall answers so the chat really scrolls; three prompts is the web's own threshold for the rail.
    let turns = (0..3)
        .map(|i| turn(&format!("u{i}"), &format!("Chapter {i}"), &"The answer's own long line. ".repeat(60)))
        .collect();
    let mut rt = runtime_with(turns, (1280.0, 800.0));
    rt.update(|s, _tx| { s.ctx_open = true; s.ctx_selected = true; });
    settle(&mut rt, 30);
    // One reading position, so exactly one chapter is the current one, whichever end the chat opened at.
    let lit = |rt: &Runtime<State>| (0..3).filter(|at| width(rt, &format!("rail-tick-{at}")) == 18.0).collect::<Vec<_>>();
    assert_eq!(lit(&rt).len(), 1, "one chapter is current: {:?}", lit(&rt));

    // Jump to the middle chapter by its own tick, as a reader does: the turn lands at the reading edge and the tick,
    // the rail beside it, and the outline card all name it.
    rt.click("rail-1");
    settle(&mut rt, 60);
    assert_eq!(width(&rt, "rail-tick-1"), 18.0, "the middle chapter is current after the jump");
    assert_eq!(width(&rt, "rail-tick-0"), 12.0);
    assert_eq!(width(&rt, "rail-tick-2"), 12.0);
    // The dock remains present while the reader navigates. Compare its live row to the settled tick.
    let fill = |key: &str| rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key)).and_then(|e| e.effective_fill.map(|c| (c.r, c.g, c.b)));
    assert!(fill("chapter-1").is_some(), "the chapter in view takes the wash");
    assert_ne!(fill("chapter-1"), fill("chapter-0"), "the rows beside it stay unfilled");
}

#[test]
fn a_chapter_row_jumps_to_its_turn() {
    let turns = (0..3)
        .map(|i| turn(&format!("u{i}"), &format!("Chapter {i}"), &"The answer's own long line. ".repeat(60)))
        .collect();
    let mut rt = runtime_with(turns, (1280.0, 800.0));
    rt.update(|s, _tx| { s.ctx_open = true; s.ctx_selected = true; });
    settle(&mut rt, 30);
    assert_eq!(rt.elements().iter().filter(|e| e.key.as_deref() == Some("chapter-2")).count(), 1, "the card lists every chapter");
    rt.click("chapter-2");
    // A wait driven by the runtime’s own scroll settling avoids asserting part-way through the jump.
    rt.rest();
    settle(&mut rt, 60);
    assert!(rt.scroll_offset_f64("transcript").map(|offset| offset.1).unwrap_or(0.0) > 200.0, "the outline scrolls the transcript to the turn");
    assert_eq!(width(&rt, "rail-tick-2"), 18.0, "and the turned-to chapter is the current one");
}

#[test]
fn waiting_and_failed_endings_keep_their_marks() {
    use awui_view::turns::{build_turns, ChatItem, ChatStatus};
    fn item(value: serde_json::Value) -> ChatItem { serde_json::from_value(value).unwrap() }
    let items = vec![
        item(json!({"kind": "user", "id": "u1", "text": "First ask"})),
        item(json!({"kind": "request", "id": "r1", "request": {"id": "perm-1", "kind": "confirm", "title": "Allow edit?", "createdAt": 1}})),
        item(json!({"kind": "user", "id": "u2", "text": "Second ask"})),
        item(json!({"kind": "assistant", "id": "a2", "text": "done", "thinking": "", "streaming": false})),
        item(json!({"kind": "user", "id": "u3", "text": "Third ask"})),
        item(json!({"kind": "notice", "id": "n3", "level": "error", "text": "stream dropped"})),
    ];
    let mut s = State::new();
    s.player.no_stream = true;
    *s.source = build_turns(items, ChatStatus::Idle, None);
    s.ctx_open = true;
    let mut rt = Runtime::new(s, crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
    settle(&mut rt, 20);
    let labels = labels(&rt);
    assert!(labels.iter().any(|l| l == "Waiting for you"), "the turn held by a request says so: {labels:?}");
    assert!(labels.iter().any(|l| l == "Stopped: stream dropped"), "the last turn's failure keeps its wording: {labels:?}");
    assert!(!labels.iter().any(|l| l.contains("Stopped: done")), "an ordinary answer wears no mark");
}

#[test]
fn a_narrow_window_drops_the_rail_and_the_chapters_sheet_jumps() {
    let turns = (0..3)
        .map(|i| turn(&format!("u{i}"), &format!("Chapter {i}"), &"The answer's own long line. ".repeat(60)))
        .collect();
    let mut rt = runtime_with(turns, (390.0, 800.0));
    rt.update(|s, _tx| s.ctx_sheet = true);
    settle(&mut rt, 30);
    assert!(rt.elements().iter().all(|e| e.key.as_deref() != Some("turn-rail")), "no tick rail on a phone");
    assert!(rt.elements().iter().all(|e| e.key.as_deref() != Some("rail-tick-0")), "and no tick either");
    rt.click("chapter-2");
    settle(&mut rt, 60);
    assert!(!rt.state.ctx_sheet, "picking a chapter closes the sheet so the jump is visible");
    assert!(rt.scroll_offset_f64("transcript").map(|offset| offset.1).unwrap_or(0.0) > 200.0, "the pick scrolls the transcript");
}

#[test]
fn a_stepped_hit_never_sits_under_the_find_card() {
    let turns = vec![
        turn("u0", "Find the needle in this first ask", "No match in the reply."),
        turn("u1", "Second ask", "Only the needle hides here."),
        turn("u2", "Third ask", "Plain reply."),
        turn("u3", "Fourth ask", "Another plain reply."),
        turn("u4", "Fifth ask", "Still plain."),
        turn("u5", "Last ask", "The needle ends the thread."),
    ];
    let mut rt = runtime_with(turns, (1280.0, 800.0));
    settle(&mut rt, 30);
    rt.update(|s, _tx| {
        find_ui::open(s);
        s.find.text = TextEdit::new("needle");
    });
    settle(&mut rt, 6);
    assert_eq!(find_ui::hits(&rt.state), ["u0", "u1", "u5"], "a prompt, a middle answer and the last answer");

    fn check(rt: &mut Runtime<State>, what: &str) {
        let key = match rt.state.find_hit.as_ref().expect("a current hit") {
            Target::Prompt { turn_id } => format!("find-hit-turn-{turn_id}-0"),
            Target::Answer { turn_id } => format!("find-ans-{turn_id}-now"),
            other => other.key(),
        };
        let card = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("find-card")).expect("the find card draws").rect;
        let view = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("transcript")).expect("the transcript draws").rect;
        let rect = highlight_rect(rt, &key).unwrap_or_else(|| panic!("{what}: the highlight {key} paints a rectangle"));
        assert!(!overlaps(rect, card), "{what}: the current hit {rect:?} sits under the find card {card:?}");
        assert!(rect[1] >= view[1] && rect[1] + rect[3] <= view[1] + view[3], "{what}: the current hit {rect:?} is outside the transcript {view:?}");
    }

    // Enter lands on the first hit, in the opening prompt at the very top of the chat: the transcript's top inset
    // holds the card, so even this one clears it without scrolling past zero.
    rt.update(|s, tx| find_ui::step(s, 1, tx));
    settle(&mut rt, 10);
    assert_eq!(rt.state.find_hit, Some(Target::Prompt { turn_id: "u0".into() }));
    check(&mut rt, "the first hit (Enter)");

    // Next: the middle answer, below the fold before the step.
    rt.update(|s, tx| find_ui::step(s, 1, tx));
    settle(&mut rt, 10);
    assert_eq!(rt.state.find_hit, Some(Target::Answer { turn_id: "u1".into() }));
    check(&mut rt, "the middle answer");

    // Next: the last hit, in the last turn's answer.
    rt.update(|s, tx| find_ui::step(s, 1, tx));
    settle(&mut rt, 10);
    assert_eq!(rt.state.find_hit, Some(Target::Answer { turn_id: "u5".into() }));
    check(&mut rt, "the last hit");

    // Previous: back to the middle answer, now stepping upward.
    rt.update(|s, tx| find_ui::step(s, -1, tx));
    settle(&mut rt, 10);
    assert_eq!(rt.state.find_hit, Some(Target::Answer { turn_id: "u1".into() }));
    check(&mut rt, "the previous hit");

    // Next wraps past the last answer to the first hit, and Previous from the first wraps back to the last.
    rt.update(|s, tx| find_ui::step(s, 1, tx));
    settle(&mut rt, 10);
    assert_eq!(rt.state.find_hit, Some(Target::Answer { turn_id: "u5".into() }));
    rt.update(|s, tx| find_ui::step(s, 1, tx));
    settle(&mut rt, 10);
    assert_eq!(rt.state.find_hit, Some(Target::Prompt { turn_id: "u0".into() }));
    check(&mut rt, "the first hit by wrapping forwards");
    rt.update(|s, tx| find_ui::step(s, -1, tx));
    settle(&mut rt, 10);
    assert_eq!(rt.state.find_hit, Some(Target::Answer { turn_id: "u5".into() }));
    check(&mut rt, "the last hit by wrapping backwards");
}

#[test]
fn the_find_card_takes_the_web_r_md_radius() {
    // `find.css` .find-bar: `border-radius: var(--r-md)` — 10 px, not the dock's 12.
    let turns = vec![
        turn("u0", "Find the needle here", "No match in this reply"),
        turn("u1", "Second ask", "The needle is here."),
    ];
    let mut rt = runtime_with(turns, (1280.0, 800.0));
    settle(&mut rt, 12);
    rt.update(|s, _tx| {
        find_ui::open(s);
        s.find.text = TextEdit::new("needle");
    });
    settle(&mut rt, 6);
    let card = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("find-card")).expect("the find card draws");
    assert_eq!(card.radius, 10.0, "the find card falls back to the web's r-md 10 px");
}

/// Scrolling moves every row on every frame. Only a prompt crossing the bar's or the rail's line may rebuild the
/// window: a rebuild a frame is what made a long answer scroll unevenly at 160 Hz. What is drawn must still follow
/// the exact places at every step.
#[test]
fn scrolling_through_an_answer_rebuilds_only_when_the_read_turn_changes() {
    let answer = (0..60).map(|i| format!("Paragraph {i} of a long answer.\n\n")).collect::<String>();
    let turns = (0..4).map(|i| turn(&format!("u{i}"), &format!("Question {i}"), &answer)).collect();
    let (painted, frames, named) = scroll_and_follow(turns, 20.0, 440);
    assert_eq!(named.len(), 4, "every prompt had its turn in the bar: {named:?}");
    assert!(painted * 100 >= frames * 97, "only {painted} of {frames} scroll frames left the window as built");
}

/// Turns shorter than the window, and notches that skip whole ones: what is drawn still follows the exact places.
#[test]
fn big_steps_over_short_turns_keep_the_bar_and_the_rail_right() {
    for step in [47.0, 137.0, 420.0, 1900.0] {
        let turns = (0..40).map(|i| turn(&format!("u{i}"), &format!("Question {i}"), &"One more line.\n\n".repeat(1 + i * 7 % 11))).collect();
        scroll_and_follow(turns, step, (20_000.0 / step) as usize);
    }
}

/// Wheel to the top of the chat and back down, holding the drawn bar and rail to the exact rects at every step. Answers
/// the frames that left the window as built, all the frames, and the prompts the bar named.
fn scroll_and_follow(turns: Vec<Turn>, step: f32, steps: usize) -> (u64, u64, std::collections::HashSet<String>) {
    let mut rt = runtime_with(turns, (1280.0, 800.0));
    settle(&mut rt, 60);
    assert!(!rt.elements().iter().any(|e| e.key.as_deref().is_some_and(|key| key.starts_with("sticky-prompt-"))), "no bar at the very end of the chat");
    let (mut painted, mut frames, mut named, mut lit_turns) = (0, 0, std::collections::HashSet::new(), std::collections::HashSet::new());
    for at in 0..steps * 2 {
        if at == steps { assert_eq!(rt.scroll_offset_f64("transcript").map(|at| at.1), Some(0.0), "the wheel reached the top of the chat"); }
        rt.wheel(800.0, 400.0, if at < steps { step } else { -step });
        let before = rt.stats.commits;
        settle(&mut rt, 2);
        frames += 2;
        painted += 2 - (rt.stats.commits - before).min(2);
        let elements = rt.elements();
        let rect = |key: &str| elements.iter().find(|e| e.key.as_deref() == Some(key)).map(|e| e.rect);
        let exact = crate::transcript_nav::sticky_in_view_for_test(&rt.state, &rect).map(|(_, id, _)| id);
        let drawn = elements.iter().filter_map(|e| e.key.as_deref()?.strip_prefix("sticky-prompt-").map(str::to_string)).next();
        assert_eq!(drawn, exact, "the bar at step {at} of {step} px, {:?}", rt.scroll_offset_f64("transcript"));
        named.extend(drawn);
        let active = crate::transcript_nav::active_in_view_for_test(&rt.state, &rect);
        let lit = elements.iter().find(|e| e.rect[2] > 17.0 && e.key.as_deref().is_some_and(|key| key.starts_with("rail-tick-")))
            .map(|e| rt.state.turns[e.key.as_deref().unwrap()["rail-tick-".len()..].parse::<usize>().unwrap()].id.clone());
        assert_eq!(lit, active, "the rail at step {at} of {step} px");
        lit_turns.extend(lit);
    }
    assert!(lit_turns.len() > 1, "the rail followed: {lit_turns:?}");
    (painted, frames, named)
}
