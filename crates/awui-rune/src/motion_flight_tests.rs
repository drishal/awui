//! The start card's spring flights (`morph.ts` on the web): a new tab lifts the composer card
//! from the dock to the start screen's centred slot, returning to an open tab sets it back down,
//! and the first send drops it into the dock while the sent words launch from the start card's
//! input into their bubble. Positions are sampled through the real interactions (the new-tab
//! button, a tab click, the start card's Send) at 60 fps frames; reduced motion lands at once.

use awui_view::session::Session;
use rune::Runtime;
use serde_json::json;

use crate::State;

fn fixture(native: &str) -> Session {
    Session::recorded("http://127.0.0.1:1", native, json!({
        "chatId": native, "sessionId": native, "harnessId": "fake", "title": native, "status": "idle",
        "workspace": {"id": "ws", "name": "local", "path": "/tmp/demo"}, "config": {}, "capabilities": {}, "items": [], "pending": []
    }))
}

fn runtime(reduced: bool) -> Runtime<State> {
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    s.sidebar_pref = Some(true);
    s.reduced = reduced;
    s.start.harnesses = vec![serde_json::from_value(json!({
        "id": "fake", "displayName": "Fake", "available": true, "accent": "blue",
        "capabilities": {"supportsProjectFolders": true, "supportsModelSelection": true, "supportsPermissionMode": true}
    })).unwrap()];
    s.start.harness = "fake".into();
    s.start.workspace = Some(awui_client::Workspace { id: "ws".into(), name: "local".into(), path: "/tmp/demo".into(), direnv: None });
    s.sessions.workspaces = vec![s.start.workspace.clone().unwrap()];
    for native in ["fake:a", "fake:b"] {
        s.adopt_native_session(fixture(native));
    }
    s.activate_tab(0);
    let mut rt = Runtime::new(s, crate::view, (1680.0, 900.0), rune::Env::new(true, 1.0));
    rt.poll = Some(crate::poll);
    if reduced {
        rt.set_system_reduced_motion(true);
    }
    for _ in 0..6 {
        rt.frame(0.0);
    }
    settle(&mut rt, 30);
    rt
}

fn settle(rt: &mut Runtime<State>, frames: usize) {
    for _ in 0..frames {
        rt.frame(1.0 / 60.0);
    }
}

fn presented_y(rt: &Runtime<State>, key: &str) -> f32 {
    rt.presented(key).map(|(rect, _)| rect[1]).unwrap_or_else(|| panic!("missing presented element {key}"))
}

fn layout_y(rt: &Runtime<State>, key: &str) -> f32 {
    rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key) && !e.exiting).map(|e| e.rect[1]).unwrap_or_else(|| panic!("missing element {key}"))
}

/// The presented y of `key` after each of the next `frames` 60 fps frames.
fn sample_y(rt: &mut Runtime<State>, key: &str, frames: usize) -> Vec<f32> {
    (0..frames).map(|_| {
        rt.frame(1.0 / 60.0);
        presented_y(rt, key)
    }).collect()
}

fn intermediates(samples: &[f32], from: f32, to: f32) -> usize {
    let (lo, hi) = if from < to { (from, to) } else { (to, from) };
    samples.iter().filter(|y| **y > lo + 4.0 && **y < hi - 4.0).count()
}

#[test]
fn a_new_tab_flies_the_card_up_to_the_start_slot() {
    let mut rt = runtime(false);
    let dock_y = presented_y(&rt, "composer-card");
    rt.click("tab-new-button");
    let samples = sample_y(&mut rt, "composer-card", 40);
    settle(&mut rt, 10);
    let start_y = layout_y(&rt, "composer-card");
    assert!(dock_y - start_y > 100.0, "the dock sits well below the start slot: dock {dock_y} start {start_y}");
    assert!(samples[0] > start_y + 20.0, "the first frame is still travelling, not landed: {samples:?}");
    assert!(intermediates(&samples, dock_y, start_y) >= 5, "the card passes through intermediate heights: {samples:?}");
    assert!(samples.iter().any(|y| *y < start_y - 2.0), "the spring overshoots past the start slot upward: {samples:?}");
    assert!((samples[samples.len() - 1] - start_y).abs() < 1.0, "the card settles in the start slot: {samples:?} vs {start_y}");
}

#[test]
fn returning_to_an_open_tab_flies_the_card_back_down() {
    let mut rt = runtime(false);
    let dock_y = presented_y(&rt, "composer-card");
    rt.click("tab-new-button");
    settle(&mut rt, 40);
    let start_y = presented_y(&rt, "composer-card");
    rt.click("tab-0");
    let samples = sample_y(&mut rt, "composer-card", 40);
    settle(&mut rt, 10);
    assert_eq!(crate::tab_state::canonical(rt.state.session.as_ref().unwrap()), "fake:a", "the tab click opened the chat");
    let landed_y = layout_y(&rt, "composer-card");
    assert!((landed_y - dock_y).abs() < 1.0, "back in the same dock slot: {landed_y} vs {dock_y}");
    assert!(samples[0] < landed_y - 20.0, "the first frame is still travelling down: {samples:?}");
    assert!(intermediates(&samples, start_y, landed_y) >= 5, "the card passes through intermediate heights: {samples:?}");
    assert!(samples.iter().any(|y| *y > landed_y + 2.0), "the spring overshoots past the dock slot downward: {samples:?}");
    assert!((samples[samples.len() - 1] - landed_y).abs() < 1.0, "the card settles in the dock: {samples:?} vs {landed_y}");
}

#[test]
fn the_first_send_drops_the_card_and_launches_the_prompt_into_its_bubble() {
    let mut rt = runtime(false);
    rt.click("tab-new-button");
    settle(&mut rt, 40);
    rt.state.draft = rune::TextEdit::new("Explain this motion probe");
    rt.state.draft.focused = true;
    settle(&mut rt, 4);
    let start_y = presented_y(&rt, "composer-card");
    rt.click("composer-send");
    let turn_id = rt.state.turns.first().map(|turn| turn.id.clone()).expect("the send opened its first turn");
    let bubble_key = format!("bubble-{turn_id}");
    let mut card_samples = Vec::new();
    let mut bubble_samples = Vec::new();
    for _ in 0..60 {
        rt.frame(1.0 / 60.0);
        card_samples.push(presented_y(&rt, "composer-card"));
        bubble_samples.push(presented_y(&rt, &bubble_key));
    }
    settle(&mut rt, 10);
    let dock_y = layout_y(&rt, "composer-card");
    let bubble_y = layout_y(&rt, &bubble_key);
    assert!(dock_y - start_y > 100.0, "the dock sits well below the start slot: dock {dock_y} start {start_y}");
    assert!(card_samples[0] > start_y + 30.0, "the card is travelling down on the first frame: {card_samples:?}");
    assert!(intermediates(&card_samples, start_y, dock_y) >= 5, "the card passes through intermediate heights: {card_samples:?}");
    assert!(card_samples.iter().any(|y| *y > dock_y + 2.0), "the card overshoots past the dock on the spring: {card_samples:?}");
    assert!((card_samples[card_samples.len() - 1] - dock_y).abs() < 1.0, "the card settles in the dock: {card_samples:?} vs {dock_y}");
    assert!(bubble_samples[0] > bubble_y + 150.0, "the prompt starts down by the composer it left, not in its bubble: {bubble_samples:?}");
    assert!(intermediates(&bubble_samples, bubble_samples[0], bubble_y) >= 5, "the prompt travels up through intermediate heights: {bubble_samples:?}");
    assert!(bubble_samples.windows(2).take(12).all(|pair| pair[1] < pair[0]), "the prompt rises steadily into the transcript: {bubble_samples:?}");
    assert!((bubble_samples[bubble_samples.len() - 1] - bubble_y).abs() < 2.0, "the prompt settles in its bubble: {bubble_samples:?} vs {bubble_y}");
}

#[test]
fn reduced_motion_lands_both_flights_at_once() {
    let mut rt = runtime(true);
    let dock_y = presented_y(&rt, "composer-card");
    rt.click("tab-new-button");
    let up = sample_y(&mut rt, "composer-card", 6);
    settle(&mut rt, 10);
    let start_y = layout_y(&rt, "composer-card");
    assert!(dock_y - start_y > 100.0, "the slots differ, so a flight would show: dock {dock_y} start {start_y}");
    assert!(up.iter().all(|y| (y - start_y).abs() < 1.0), "no travelling frame under reduced motion (up): {up:?}");
    rt.state.draft = rune::TextEdit::new("Explain this motion probe");
    rt.state.draft.focused = true;
    settle(&mut rt, 4);
    rt.click("composer-send");
    let turn_id = rt.state.turns.first().map(|turn| turn.id.clone()).expect("the send opened its first turn");
    let bubble_key = format!("bubble-{turn_id}");
    let down = sample_y(&mut rt, "composer-card", 6);
    settle(&mut rt, 10);
    let landed_dock_y = layout_y(&rt, "composer-card");
    let bubble_y = layout_y(&rt, &bubble_key);
    assert!(down.iter().all(|y| (y - landed_dock_y).abs() < 1.0), "no travelling frame under reduced motion (card down): {down:?}");
    assert!((presented_y(&rt, &bubble_key) - bubble_y).abs() < 2.0, "the prompt is in its bubble at once under reduced motion");
}
