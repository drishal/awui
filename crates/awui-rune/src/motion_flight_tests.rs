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
    runtime_sized(reduced, 1680.0, 900.0)
}

fn runtime_sized(reduced: bool, width: f32, height: f32) -> Runtime<State> {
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
    let mut rt = Runtime::new(s, crate::view, (width, height), rune::Env::new(true, 1.0));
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

fn rect_of(rt: &Runtime<State>, key: &str) -> [f32; 4] {
    rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key) && !e.exiting).map(|e| e.rect).unwrap_or_else(|| panic!("missing element {key}"))
}

#[test]
fn the_start_controls_share_one_row_when_the_card_fits_them() {
    // At 1280 the whole set (attach, harness, model, permission, folder) fits one row beside Send:
    // the web's bar never wraps while it fits. The set measures ~503 px, so it wraps only once the
    // card falls under ~591 px (its 88 px send reserve included) — well under any desktop width.
    let mut rt = runtime_sized(false, 1280.0, 800.0);
    rt.click("tab-new-button");
    settle(&mut rt, 40);
    let attach = rect_of(&rt, "start-attach");
    let model = rect_of(&rt, "start-model");
    let folder = rect_of(&rt, "start-folder");
    let send = rect_of(&rt, "composer-send");
    let controls = rect_of(&rt, "start-controls");
    assert!((folder[1] - attach[1]).abs() < 1.0, "the folder chip shares the first row at 1280: folder {folder:?} attach {attach:?}");
    assert!((model[1] - attach[1]).abs() < 1.0, "the model chip shares the first row at 1280: model {model:?}");
    assert!(controls[3] <= 40.0, "the controls are one row tall, not two: {controls:?}");
    let send_cy = send[1] + send[3] / 2.0;
    let folder_cy = folder[1] + folder[3] / 2.0;
    assert!((send_cy - folder_cy).abs() < 20.0, "Send sits on the same row band as the chips: send {send:?} folder {folder:?}");
}

#[test]
fn the_phone_start_chips_keep_the_web_row_order_and_left_edges() {
    // At 390 the web's phone bar keeps the harness/model pill on the attach row and wraps the
    // permission and folder chips into a full-width second row. The attach button alone is pulled
    // 4px into the card gutter for its 44px touch target; the other chips start at the card inset.
    let mut rt = runtime_sized(false, 390.0, 800.0);
    rt.update(|s, _| s.show_start());
    // As in the truncation test below: at phone width the swap into the start screen needs far more than 40 frames to settle.
    settle(&mut rt, 160);
    let attach = rect_of(&rt, "start-attach");
    let pill = rect_of(&rt, "start-pill");
    let harness = rect_of(&rt, "start-agent");
    let model = rect_of(&rt, "start-model");
    let permission = rect_of(&rt, "start-permission");
    let folder = rect_of(&rt, "start-folder");
    assert!((pill[1] + pill[3] / 2.0 - (attach[1] + attach[3] / 2.0)).abs() < 1.0, "the joined pill centres on the attach row at 390: pill {pill:?} attach {attach:?}");
    assert!((pill[0] - (attach[0] + attach[2] + 6.0)).abs() < 1.0, "the pill follows the 44px attach with a 6px pitch: pill {pill:?} attach {attach:?}");
    assert!((model[1] - pill[1]).abs() < 1.0, "the model stays on the joined pill row: model {model:?} pill {pill:?}");
    assert!((model[0] - (harness[0] + harness[2])).abs() < 1.0, "the model meets the harness with no seam: model {model:?} harness {harness:?}");
    assert!(permission[1] > attach[1] + 20.0, "permission wraps to the second row: permission {permission:?} attach {attach:?}");
    assert!((folder[1] - permission[1]).abs() < 1.0, "the folder chip rides the last row beside permission: folder {folder:?} permission {permission:?}");
}

#[test]
fn the_start_choice_chips_truncate_inside_their_pills_at_narrow_widths() {
    // A capped pill must ellipsise its label inside its own background, chevron included: at phone
    // widths the model/permission labels are long, and a pill that paints past its fill leaves the
    // chevron floating on the card. No chip may pass the controls' right edge (the card's inner
    // width); on a phone Send leads above the choices and no longer reserves a share of that row.
    for width in [320.0, 390.0, 500.0] {
        let mut rt = runtime_sized(false, width, 800.0);
        rt.update(|s, _| s.show_start());
        // At the narrowest width the surface takes longer to settle into the start screen; 160 frames
        // (2.6 s) is ample at every width and keeps the samples off the swap itself.
        settle(&mut rt, 160);
        let controls = rect_of(&rt, "start-controls");
        let send = rect_of(&rt, "composer-send");
        assert!(send[1] + send[3] <= controls[1] + 1.0, "Send leads above the full-width choices at {width}: send {send:?} controls {controls:?}");
        for chip_key in ["start-model", "start-permission"] {
            let chip = rect_of(&rt, chip_key);
            let chevron = rt.elements().into_iter()
                .find(|e| e.key.as_deref() == Some("chevron") && e.path.contains(chip_key) && !e.exiting)
                .map(|e| e.rect)
                .unwrap_or_else(|| panic!("missing chevron in {chip_key} at {width}"));
            assert!(chevron[0] >= chip[0] - 0.5 && chevron[0] + chevron[2] <= chip[0] + chip[2] + 0.5,
                "the {chip_key} chevron sits inside its pill at {width}: chevron {chevron:?} chip {chip:?}");
            assert!(chip[0] + chip[2] <= controls[0] + controls[2] + 0.5,
                "the {chip_key} pill ends inside the controls at {width}: chip {chip:?} controls {controls:?}");
            // A phone's Send leads above the choices, so a chip may use the row's whole width;
            // the card inset assertion above is the one that keeps it off the edge.
        }
    }
}
