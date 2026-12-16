//! Runtime proofs for the request card's queue and keys (`ApprovalStack.tsx`): the front card alone
//! with its queued sheets behind it and the strip's count, Approve taking focus on arrival, and the
//! arrow-key walk between Deny and Approve.

use super::*;
use rune::{Key, KeyEvent, Mods, Runtime};

fn runtime(s: State) -> Runtime<State> {
    runtime_at(s, 1280.0, 800.0)
}

fn runtime_at(s: State, width: f32, height: f32) -> Runtime<State> {
    let mut rt = Runtime::new(s, crate::view, (width, height), rune::Env::new(true, 1.0));
    rt.poll = Some(crate::poll);
    for _ in 0..4 {
        rt.frame(0.0);
    }
    rt
}

/// The `ask` fixture (one approval) with two more queued behind it.
fn queued_state() -> State {
    let mut s = State::new();
    s.player.no_stream = true;
    assert!(s.load_fixture("ask"));
    let front = s.requests[0].clone();
    for (id, title) in [("q2", "Allow tool: write"), ("q3", "Allow tool: bash")] {
        let mut next = front.clone();
        next.id = id.into();
        next.title = title.into();
        s.requests.push(next);
    }
    s
}

fn text_of(rt: &Runtime<State>, key: &str) -> Option<String> {
    rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key) && !e.exiting).and_then(|e| e.text)
}

fn focused_key(rt: &Runtime<State>) -> Option<String> {
    rt.elements().into_iter().find(|e| e.focused).and_then(|e| e.key)
}

fn key(k: Key) -> KeyEvent {
    KeyEvent { key: k, mods: Mods::default() }
}

#[test]
fn at_phone_width_the_decisions_and_subject_stay_inside_the_card() {
    let rt = runtime_at(queued_state(), 390.0, 844.0);
    let rect_of = |key: &str| rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key) && !e.exiting).map(|e| e.rect).unwrap_or_else(|| panic!("missing {key}"));
    let card = rect_of("req-q1");
    let approve = rect_of("btn-approve");
    assert!(approve[0] + approve[2] <= card[0] + card[2] - 12.0, "Approve ends inside the card's inset: approve={approve:?} card={card:?}");
    // The subject line wraps inside its box instead of running out of the card's right edge.
    let subject = rt.elements().into_iter().find(|e| e.text.as_deref() == Some("The fake agent wants to read README.md")).unwrap_or_else(|| panic!("subject drawn"));
    assert!(subject.rect[0] + subject.rect[2] <= card[0] + card[2] - 12.0, "subject stays inside the card: {:?}", subject.rect);
    // A phone without the standing rail gives the request card the full column: the subject
    // still wraps inside the card's insets instead of using a fixed 285px desktop share.
    assert!(subject.rect[2] < card[2] - 40.0, "subject wrapped inside the card: {:?} card {:?}", subject.rect, card);
}

#[test]
fn queued_approvals_draw_one_card_with_two_sheets_and_the_count() {
    let rt = runtime(queued_state());
    // The front card, and only it: the queued requests' own titles never draw.
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("req-q1")), "front card drawn");
    for title in ["Allow tool: write", "Allow tool: bash"] {
        assert!(rt.elements().iter().all(|e| e.text.as_deref() != Some(title)), "{title} stays queued, undrawn");
    }
    // Two sheets behind it, each lifted above the card's top edge, the second higher and fainter.
    let card = rt.presented("req-q1").expect("card presented").0;
    let sheet1 = rt.presented("req-sheet-1-q1").expect("first sheet presented").0;
    let sheet2 = rt.presented("req-sheet-2-q1").expect("second sheet presented").0;
    assert!(sheet1[1] < card[1] && sheet2[1] < sheet1[1], "sheets step up behind the card: {sheet1:?} {sheet2:?} under {card:?}");
    assert_eq!(text_of(&rt, "req-more").as_deref(), Some("2 more"));
}

fn settle(rt: &mut Runtime<State>) {
    for _ in 0..4 {
        rt.frame(0.0);
    }
}

#[test]
fn arrows_walk_between_deny_and_approve_from_the_autofocused_approve() {
    let mut rt = runtime(queued_state());
    assert_eq!(focused_key(&rt).as_deref(), Some("btn-approve"), "Approve takes focus when the card arrives");
    // Every arrow hands the focus to the other decision; modified arrows never move it.
    rt.key(key(Key::Down));
    settle(&mut rt);
    assert_eq!(focused_key(&rt).as_deref(), Some("btn-deny"));
    rt.key(KeyEvent { key: Key::Right, mods: Mods { ctrl: true, ..Default::default() } });
    settle(&mut rt);
    assert_eq!(focused_key(&rt).as_deref(), Some("btn-deny"), "Ctrl+Right keeps the focus");
    rt.key(key(Key::Left));
    settle(&mut rt);
    assert_eq!(focused_key(&rt).as_deref(), Some("btn-approve"));
    rt.key(key(Key::Up));
    settle(&mut rt);
    assert_eq!(focused_key(&rt).as_deref(), Some("btn-deny"));
}

fn question_state() -> State {
    let mut s = State::new();
    s.player.no_stream = true;
    assert!(s.load_fixture("quiz"), "quiz fixture loads");
    s
}

fn pressed(rt: &mut Runtime<State>, k: Key) {
    rt.key(key(k));
    settle(rt);
}

#[test]
fn arrows_walk_the_choices_with_wrap_from_the_recommended_row() {
    let mut rt = runtime(question_state());
    // The recommended choice (the first row here) holds the focus when the card arrives.
    assert_eq!(focused_key(&rt).as_deref(), Some("choice-0"), "the recommended choice takes focus");
    pressed(&mut rt, Key::Down);
    assert_eq!(focused_key(&rt).as_deref(), Some("choice-1"));
    pressed(&mut rt, Key::Down);
    assert_eq!(focused_key(&rt).as_deref(), Some("choice-2"));
    pressed(&mut rt, Key::Down);
    assert_eq!(focused_key(&rt).as_deref(), Some("choice-0"), "Down wraps to the first row");
    pressed(&mut rt, Key::Up);
    assert_eq!(focused_key(&rt).as_deref(), Some("choice-2"), "Up wraps to the last row");
    // A modified arrow never moves the focus.
    rt.key(KeyEvent { key: Key::Down, mods: Mods { ctrl: true, ..Default::default() } });
    settle(&mut rt);
    assert_eq!(focused_key(&rt).as_deref(), Some("choice-2"), "Ctrl+Down keeps the focus");
}

#[test]
fn a_digit_answers_and_folds_the_card() {
    let mut rt = runtime(question_state());
    assert_eq!(focused_key(&rt).as_deref(), Some("choice-0"));
    // Ctrl+2 names nothing: the card stays.
    rt.key(KeyEvent { key: Key::Text("2".into()), mods: Mods { ctrl: true, ..Default::default() } });
    settle(&mut rt);
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("req-q2")), "Ctrl+2 does not answer");
    // Plain 2 picks GPUI, and the answered card folds to its one quiet line.
    pressed(&mut rt, Key::Text("2".into()));
    assert!(rt.elements().iter().all(|e| e.exiting || e.key.as_deref() != Some("req-q2")), "the card is answered");
    assert!(rt.elements().iter().any(|e| e.text.as_deref() == Some("Chose \u{201c}GPUI\u{201d}: Which toolkit should the native client use? (1/2)")), "the fold names the pick: {:?}", rt.elements().iter().filter_map(|e| e.text.clone()).collect::<Vec<_>>());
}

#[test]
fn clicking_a_choice_answers_and_folds_the_card() {
    let mut rt = runtime(question_state());
    rt.click("choice-1");
    settle(&mut rt);
    assert!(rt.elements().iter().all(|e| e.exiting || e.key.as_deref() != Some("req-q2")), "the card is answered by the click");
    assert!(rt.elements().iter().any(|e| e.text.as_deref() == Some("Chose \u{201c}GPUI\u{201d}: Which toolkit should the native client use? (1/2)")), "the click folds the card too");
}

#[test]
fn answering_the_front_card_brings_the_next_one_forward() {
    let mut rt = runtime(queued_state());
    rt.click("btn-approve");
    for _ in 0..4 {
        rt.frame(0.0);
    }
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("req-q2")), "the second request's card comes forward");
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("req-sheet-1-q2")), "one sheet now stands behind it");
    assert!(rt.elements().iter().all(|e| e.key.as_deref() != Some("req-sheet-2-q2")), "no second sheet remains");
    assert_eq!(text_of(&rt, "req-more").as_deref(), Some("1 more"));
}

fn front_card(rt: &Runtime<State>) -> [f32; 4] {
    rt.elements().into_iter().find(|e| e.role == "group" && e.key.as_deref().is_some_and(|k| k.starts_with("req-")) && !e.exiting).map(|e| e.rect).unwrap_or_else(|| panic!("front request card drawn"))
}

#[test]
fn a_pending_request_replaces_the_input_and_hands_focus_back_after_the_last_answer() {
    let mut s = queued_state();
    s.draft = rune::TextEdit::new("keep these unsent words");
    let mut rt = runtime_at(s, 1280.0, 800.0);
    assert!(rt.elements().iter().all(|e| e.key.as_deref() != Some("composer-input")), "the request card replaces the input");
    assert!(rt.elements().iter().all(|e| e.key.as_deref() != Some("composer-card")), "no second composer card sits below the request");
    let stack = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("status-stack")).map(|e| e.rect).unwrap_or_else(|| panic!("status stack drawn"));
    let card = front_card(&rt);
    assert!(stack[1] + stack[3] <= card[1] + 1.0, "status comes before the request, as the web's StatusStack does: {stack:?} {card:?}");
    rt.update(|s, tx| {
        let ids: Vec<String> = s.requests.iter().map(|r| r.id.clone()).collect();
        for id in ids { s.answer_request(&id, crate::session::Answer::Approve); }
        // The poll's focus hand-back, applied when the last card leaves.
        crate::request_ui::focus_front(s, tx);
    });
    assert!(rt.state.draft.focused, "focus_front hands focus back to the unsent draft");
    for _ in 0..20 { rt.frame(0.0); }
    assert!(rt.state.requests.is_empty(), "every request is answered");
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("composer-input")), "the input returns once the last answer lands");
    assert!(rt.state.draft.focused, "the composer takes focus back after the last answer");
    assert_eq!(rt.state.draft.text, "keep these unsent words", "the unsent words survive the request");
}

#[test]
fn at_phone_width_the_request_rests_on_the_floor_without_a_second_stop() {
    let rt = runtime_at(queued_state(), 390.0, 844.0);
    let card = front_card(&rt);
    assert!((card[0] - 8.0).abs() <= 1.0 && (card[2] - 374.0).abs() <= 1.0, "the card fills the phone gutter: {card:?}");
    assert!((card[1] + card[3] - 836.0).abs() <= 1.5, "the card rests on the floor: {card:?}");
    assert!(rt.elements().iter().all(|e| e.key.as_deref() != Some("composer-input")), "no input below a waiting request on a phone");
    let stop = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("req-stop")).map(|e| e.rect).unwrap_or_else(|| panic!("the request's one Stop"));
    assert!(stop[1] >= card[1] && stop[1] + stop[3] <= card[1] + card[3] + 1.0, "the only Stop belongs to the card: {stop:?} {card:?}");
}

#[test]
fn denying_a_request_folds_it_and_brings_the_input_back() {
    let mut rt = runtime(queued_state());
    rt.click("btn-deny");
    settle(&mut rt);
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("req-q2")), "the next queued card comes forward");
    assert!(rt.state.request_drafts.folded.is_some(), "the denied card is kept as a quiet fold while the next one leads");
    rt.update(|s, _| { let ids: Vec<String> = s.requests.iter().map(|r| r.id.clone()).collect(); for id in ids { s.answer_request(&id, crate::session::Answer::Approve); } });
    settle(&mut rt);
    assert!(rt.elements().iter().any(|e| e.key.as_deref().is_some_and(|k| k.starts_with("folded-"))), "the fold returns as a quiet line once no request waits");
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("composer-input")), "the field returns with no requests left");
}

#[test]
fn stopping_from_the_request_keeps_the_card_and_does_not_add_a_second_stop() {
    let mut rt = runtime(queued_state());
    rt.click("req-stop");
    settle(&mut rt);
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("btn-approve")), "a stop waits for the harness to settle the request, so the card stays");
    assert!(rt.elements().iter().all(|e| e.key.as_deref() != Some("composer-input")), "no composer Stop appears under it");
}
