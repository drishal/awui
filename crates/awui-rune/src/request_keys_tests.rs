//! Runtime proofs for the request card's queue and keys (`ApprovalStack.tsx`): the front card alone
//! with its queued sheets behind it and the strip's count, Approve taking focus on arrival, and the
//! arrow-key walk between Deny and Approve.

use super::*;
use rune::{Key, KeyEvent, Mods, Runtime};

fn runtime(s: State) -> Runtime<State> {
    let mut rt = Runtime::new(s, crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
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
