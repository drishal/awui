//! Runtime proof for the reading tools: find in chat's exact marks, the sticky prompt's whole-turn bounds, the tick
//! rail's current and live states, and the chapters card's active row and marks. Each test draws the real client in a
//! real Rune `Runtime`, scrolls it, and reads what the person would see (element fills, widths) rather than a helper's
//! opinion. The pure selectors themselves are tested where they live (`awui_view::find`, `sticky_prompt`, `turn_spy`).

use std::sync::atomic::Ordering;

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
        answer: answer.into(),
        files: Vec::new(),
        plan: None,
        running: false,
        answer_streaming: false,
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
    crate::TRANSCRIPT_OFFSET_Y.store(0, Ordering::Relaxed);
    crate::FROM_END.store(0, Ordering::Relaxed);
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

fn labels(rt: &Runtime<State>) -> Vec<String> {
    rt.elements().into_iter().filter_map(|e| e.label).collect()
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
    rt.update(|s, _tx| s.ctx_open = true);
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
    // The chapters card names the same chapter: the rail and the outline never disagree.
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
    rt.update(|s, _tx| s.ctx_open = true);
    settle(&mut rt, 30);
    assert_eq!(rt.elements().iter().filter(|e| e.key.as_deref() == Some("chapter-2")).count(), 1, "the card lists every chapter");
    rt.click("chapter-2");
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
    s.source = build_turns(items, ChatStatus::Idle, None);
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
    rt.update(|s, _tx| s.ctx_open = true);
    settle(&mut rt, 30);
    assert!(rt.elements().iter().all(|e| e.key.as_deref() != Some("turn-rail")), "no tick rail on a phone");
    assert!(rt.elements().iter().all(|e| e.key.as_deref() != Some("rail-tick-0")), "and no tick either");
    rt.click("chapter-2");
    settle(&mut rt, 60);
    assert!(!rt.state.ctx_open, "picking a chapter closes the sheet so the jump is visible");
    assert!(rt.scroll_offset_f64("transcript").map(|offset| offset.1).unwrap_or(0.0) > 200.0, "the pick scrolls the transcript");
}



