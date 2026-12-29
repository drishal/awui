//! Runtime proof for CHAT-03 slices 1–2: the prompt bubble's quote blocks, linkified words,
//! source badge and emoji reaction chip, and the turn ending's Stopped pill, error line and
//! final-turn Retry. Each test draws the real client in a Rune `Runtime` and reads the elements
//! a person would see, by the keys the web's `data-testid`s mirror.

use rune::Runtime;
use serde_json::json;

use crate::model::Turn;
use crate::State;

fn turn(id: &str, prompt: &str, answer: &str) -> Turn {
    Turn {
        id: id.into(),
        prompt: prompt.into(),
        prompt_source: None,
        time: "9:40".into(),
        process: None,
        work_after: None, pages: Vec::new(), model_switch: None,
        answer: answer.into(),
        files: Vec::new(),
        plan: None,
        running: false,
        answer_streaming: false,
        answer_error: None,
        ending: None, errors: Vec::new(), after: Vec::new(),
    }
}

fn session() -> crate::session::Session {
    crate::session::Session::recorded("http://127.0.0.1:1", "chat-actions", json!({
        "sessionId": "fake:chat-actions", "chatId": "chat-actions", "harnessId": "fake", "status": "idle",
        "title": "chat actions", "items": [], "pending": [], "capabilities": {},
        "workspace": {"id": "ws", "path": "/workspace/demo", "name": "demo"}
    }))
}

fn runtime_with(turns: Vec<Turn>) -> Runtime<State> {
    let mut s = State::new();
    s.player.no_stream = true;
    s.ledger.merge(&mut s.turns_drawn, &turns);
    s.turns = turns;
    s.session = Some(session());
    crate::TRANSCRIPT_OFFSET_Y.with(|offset| offset.set(0.0));
    crate::FROM_END.with(|end| end.set(0.0));
    Runtime::new(s, crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0))
}

fn settle(rt: &mut Runtime<State>, frames: usize) {
    for _ in 0..frames {
        rt.frame(1.0 / 60.0);
    }
}

fn has(rt: &Runtime<State>, key: &str) -> bool {
    rt.elements().iter().any(|e| e.key.as_deref() == Some(key))
}

fn rect_right(rt: &Runtime<State>, key: &str) -> f32 {
    rt.elements().iter().find(|e| e.key.as_deref() == Some(key)).map_or(-1.0, |e| e.rect[0] + e.rect[2])
}

#[test]
fn the_opinion_cards_open_chat_keeps_its_inset_at_phone_and_desktop_widths() {
    for (width, height) in [(390.0, 800.0), (1280.0, 800.0)] {
        let mut rt = runtime_with_snapshot_size(json!({"supportsHandoff": true}), (width, height));
        settle(&mut rt, 10);
        rt.update(|s, _tx| {
            s.opinions = vec![awui_api::SecondOpinion { id: "op1".into(), turn: 1, from: "fake".into(), to: "claude".into(), chat_id: "op-chat".into(), ask: "Was that right?".into(), report: Some("Mostly yes.".into()), ..Default::default() }];
            s.opinions_version = s.opinions_version.wrapping_add(1);
        });
        settle(&mut rt, 20);
        let card_right = rect_right(&rt, "second-opinion-op1");
        let button_right = rect_right(&rt, "open-opinion-op1");
        assert!(card_right > 0.0 && button_right > 0.0, "at {width}px the card and its Open chat draw");
        assert!(card_right - button_right >= 9.5, "at {width}px Open chat keeps the card's right inset (gap {}px)", card_right - button_right);
    }
}

#[test]
fn the_header_crumb_never_reaches_the_review_chip_at_phone_widths() {
    for width in [390.0f32, 500.0] {
        let mut rt = runtime_with_snapshot_size(json!({}), (width, 800.0));
        rt.update(|s, _tx| {
            s.tabs = vec!["A very long session title that keeps going and going".into()];
            // Review draws only once the chat changed a file (web App.tsx's `changedFiles > 0`).
            s.turns[0].files = crate::fixture::showcase().files;
        });
        settle(&mut rt, 20);
        // The phone header is two lines now: the title and Review share the first, the crumb
        // and its facts the second. The crumb must still never reach the Review chip's box.
        let grab = |key: &str| rt.elements().iter().find(|e| e.key.as_deref() == Some(key) && !e.exiting).map(|e| e.rect);
        let (Some(crumb), Some(review)) = (grab("breadcrumb"), grab("review-chip")) else {
            panic!("at {width}px the crumb and Review chip draw");
        };
        let disjoint = crumb[0] + crumb[2] <= review[0] + 0.5 || review[0] + review[2] <= crumb[0] + 0.5 || crumb[1] + crumb[3] <= review[1] + 0.5 || review[1] + review[3] <= crumb[1] + 0.5;
        assert!(disjoint, "at {width}px the crumb {crumb:?} never reaches Review {review:?}");
    }
}

#[test]
fn review_hides_until_the_chat_changes_a_file() {
    let mut rt = runtime_with_snapshot(json!({}));
    settle(&mut rt, 10);
    assert!(rt.elements().iter().all(|e| e.key.as_deref() != Some("review-chip")), "no Review chip at 0 changed files, like the web");
    rt.update(|s, _tx| s.turns[0].files = crate::fixture::showcase().files);
    settle(&mut rt, 10);
    assert!(rt.elements().iter().any(|e| e.label.as_deref() == Some("Review, 2 files")), "Review appears once a file changed");
}

/// A runtime whose web turns are folded from a recorded snapshot, as a live chat's are.
fn runtime_with_snapshot(capabilities: serde_json::Value) -> Runtime<State> {
    runtime_with_snapshot_size(capabilities, (1280.0, 800.0))
}

fn runtime_with_snapshot_size(capabilities: serde_json::Value, size: (f32, f32)) -> Runtime<State> {
    let snapshot = json!({
        "sessionId": "fake:chat-actions", "chatId": "chat-actions", "harnessId": "fake", "status": "idle",
        "title": "chat actions", "capabilities": capabilities,
        "workspace": {"id": "ws", "path": "/workspace/demo", "name": "demo"},
        "items": [
            {"kind": "user", "id": "u1", "text": "do it"},
            {"kind": "assistant", "id": "a1", "text": "The answer", "thinking": "", "streaming": false, "at": 1000, "endedAt": 2000}
        ],
        "pending": []
    });
    let folded = awui_view::fold::fold(&snapshot);
    let mut s = State::new();
    s.player.no_stream = true;
    s.ledger.merge(&mut s.turns_drawn, &folded.turns);
    s.turns = folded.turns;
    *s.source = folded.source;
    s.session = Some(crate::session::Session::recorded("http://127.0.0.1:1", "chat-actions", snapshot));
    crate::TRANSCRIPT_OFFSET_Y.with(|offset| offset.set(0.0));
    crate::FROM_END.with(|end| end.set(0.0));
    Runtime::new(s, crate::view, size, rune::Env::new(true, 1.0))
}

#[test]
fn the_reply_menu_quotes_the_answer_into_the_draft_and_offers_fork_only_where_it_forks() {
    let mut rt = runtime_with_snapshot(json!({"supportsFork": true}));
    settle(&mut rt, 10);
    rt.update(|s, _tx| s.turn_menu = Some((false, "u1".into())));
    settle(&mut rt, 10);
    for key in ["quote", "timing", "fork", "ask", "checkpoint"] {
        assert!(has(&rt, key), "the reply menu offers {key}");
    }
    assert!(rt.elements().iter().any(|e| e.label.as_deref() == Some("Undo file changes from here")), "the restore row wears the web's words");

    rt.click_by_role("button", "Quote in message");
    settle(&mut rt, 4);
    assert_eq!(rt.state.draft.text, "> The answer", "Quote in message puts the whole reply, quoted, in the draft");
    assert!(rt.state.turn_menu.is_none(), "and closes the menu");
}

#[test]
fn the_reply_menu_hides_fork_without_the_capability() {
    let mut rt = runtime_with_snapshot(json!({}));
    settle(&mut rt, 10);
    rt.update(|s, _tx| s.turn_menu = Some((false, "u1".into())));
    settle(&mut rt, 10);
    assert!(!has(&rt, "fork"), "no Fork from here where the harness cannot fork");
    assert!(has(&rt, "quote"), "Quote stays: it needs no capability");
}

#[test]
fn second_opinion_cards_draw_under_their_answer_with_the_route_ask_and_report() {
    let mut rt = runtime_with_snapshot(json!({"supportsHandoff": true}));
    settle(&mut rt, 10);
    rt.update(|s, _tx| {
        s.opinions = vec![
            awui_api::SecondOpinion { id: "op1".into(), turn: 1, from: "fake".into(), to: "claude".into(), chat_id: "op-chat".into(), ask: "Was that right?".into(), report: Some("Mostly yes.".into()), ..Default::default() },
            awui_api::SecondOpinion { id: "op2".into(), turn: 1, from: "fake".into(), to: "claude".into(), chat_id: "op-chat-2".into(), ask: String::new(), report: None, ..Default::default() },
            awui_api::SecondOpinion { id: "op3".into(), turn: 9, from: "fake".into(), to: "claude".into(), chat_id: "op-chat-3".into(), ask: "Not this turn".into(), report: None, ..Default::default() },
        ];
        s.opinions_version = s.opinions_version.wrapping_add(1);
    });
    settle(&mut rt, 20);
    assert!(has(&rt, "second-opinion-op1") && has(&rt, "second-opinion-op2"), "each opinion on this turn draws its card");
    assert!(!has(&rt, "second-opinion-op3"), "another turn's opinion stays under its own answer");
    let text = |want: &str| rt.elements().iter().any(|e| e.text.as_deref() == Some(want));
    assert!(text("fake → claude"), "the card shows the from → to route");
    assert!(text("Was that right?"), "and the question it asked");
    assert!(text("Mostly yes."), "and the reply's opening words");
    assert!(text("Waiting for its reply…"), "an unanswered opinion waits in words");
    assert!(has(&rt, "open-opinion-op1"), "and Open chat goes to the opinion's chat");
}

#[test]
fn the_reply_menu_opens_the_second_opinion_sheet() {
    let mut rt = runtime_with_snapshot(json!({"supportsHandoff": true}));
    settle(&mut rt, 10);
    rt.update(|s, _tx| s.turn_menu = Some((false, "u1".into())));
    settle(&mut rt, 10);
    assert!(has(&rt, "opinion"), "the menu offers Second opinion where the chat can hand off");
    rt.click_by_role("button", "Second opinion");
    settle(&mut rt, 10);
    assert_eq!(rt.state.opinion_ask.as_ref().map(|ask| ask.turn), Some(1), "the sheet collects for this turn");
    assert!(has(&rt, "second-opinion-form"), "and draws the ask sheet");
    assert!(has(&rt, "opinion-harness-none"), "with no other harness available, the choice says so");
}

#[test]
fn a_quoted_prompt_draws_a_quote_block_links_and_the_source_badge() {
    let mut t = turn("u1", "> quoted words\nsee https://example.com/docs now", "Answer");
    t.prompt_source = Some("agent".into());
    let mut rt = runtime_with(vec![t]);
    settle(&mut rt, 20);
    assert!(has(&rt, "bubble-quote-u1-0"), "the leading > lines draw as a quote block");
    assert!(has(&rt, "bubble-text-u1-1"), "the plain remainder draws as bubble text");
    assert!(has(&rt, "prompt-source-u1"), "an agent-sent prompt wears its source badge");
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("prompt-source-u1") && e.label.as_deref() == Some("agent")), "the badge names its source");
}

#[test]
fn an_emoji_only_prompt_draws_the_reaction_chip_not_a_bubble() {
    let mut rt = runtime_with(vec![turn("u1", "👍", "Answer")]);
    settle(&mut rt, 20);
    assert!(has(&rt, "reaction-u1"), "an emoji-only prompt is a reaction chip");
    assert!(!has(&rt, "bubble-u1"), "and not a bubble");
}

#[test]
fn a_stopped_answer_wears_the_pill_and_no_retry() {
    let mut t = turn("u1", "do it", "Half an answer");
    t.answer_error = Some("Stopped".into());
    t.ending = Some(awui_view::turns::TurnEnding::Stopped { reason: "Stopped".into() });
    let mut rt = runtime_with(vec![t]);
    settle(&mut rt, 20);
    assert!(has(&rt, "stopped-u1"), "a user stop draws the Stopped pill");
    assert!(!has(&rt, "answer-error-u1"), "Stopped is not also an error line");
    assert!(!has(&rt, "turn-retry-u1"), "a stop leaves the end Retry out");
}

#[test]
fn an_error_answer_shows_its_line_and_the_last_turn_gets_one_retry() {
    let mut first = turn("u1", "first ask", "First answer");
    first.answer_error = Some("provider exploded".into());
    first.ending = Some(awui_view::turns::TurnEnding::Error { reason: "provider exploded".into() });
    let mut last = turn("u2", "second ask", "Second answer");
    last.answer_error = Some("provider exploded".into());
    last.ending = Some(awui_view::turns::TurnEnding::Error { reason: "provider exploded".into() });
    let mut rt = runtime_with(vec![first, last]);
    settle(&mut rt, 20);
    assert!(has(&rt, "answer-error-u1") && has(&rt, "answer-error-u2"), "each errored answer shows its error line");
    assert!(!has(&rt, "turn-retry-u1"), "an earlier errored turn gets no Retry: its next prompt answered it");
    assert!(has(&rt, "turn-retry-u2"), "the final errored turn gets the one Retry");
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("turn-retry-u2") && e.label.as_deref() == Some("Retry: continue after the error")), "the Retry carries the web's accessible name");

    rt.click("turn-retry-u2");
    settle(&mut rt, 60);
    assert_eq!(rt.state.turn_retry_sent.as_deref(), Some("u2"), "pressing Retry records the send");
    assert!(!has(&rt, "turn-retry-u2"), "and the button stands down until the ending settles");
}

/// The row under a reply comes with the pointer and keeps its room; Reply puts the opening words in the message.
#[test]
fn a_replys_row_comes_with_the_pointer_and_reply_quotes_it() {
    let mut rt = runtime_with_snapshot(json!({}));
    settle(&mut rt, 20);
    let shown = |rt: &Runtime<State>, key: &str| rt.elements().iter().find(|e| e.key.as_deref() == Some(key)).map(|e| (e.opacity, e.rect)).expect("the row draws");
    let (rest, at_rest) = shown(&rt, "answer-actions");
    assert!(rest < 0.01, "hidden at rest: {rest}");
    assert!(has(&rt, "answer-time"), "when it was written stands in the row");
    rt.pointer_move(at_rest[0] + 20.0, at_rest[1] - 12.0);
    settle(&mut rt, 40);
    let (hovered, at_hover) = shown(&rt, "answer-actions");
    assert!(hovered > 0.99, "shown with the pointer over the reply: {hovered}");
    assert_eq!(at_rest, at_hover, "nothing moves to make room for it");
    rt.click_by_role("button", "Reply");
    settle(&mut rt, 4);
    assert!(rt.state.draft.text.starts_with("> "), "the reply is quoted: {:?}", rt.state.draft.text);
}
