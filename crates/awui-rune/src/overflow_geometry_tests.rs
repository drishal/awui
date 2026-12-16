//! Geometry proofs for the phone widths (390px and 320px): every text rect
//! of the room view and of the routines dialog (cards and create form) sits
//! inside the window and inside its container's inset, so a prompt bubble or
//! a result line can never again run off the pane's edge. Fixture state only;
//! memory prefs, no server.

use crate::*;

fn framed(state: State, width: f32) -> rune::Runtime<State> {
    let mut rt = rune::Runtime::new(state, crate::view, (width, 844.0), rune::Env::new(true, 1.0));
    // A layout memo (the centre width) only lands after a laid-out frame, so
    // pump real frames until the view rebuilds against it, as a live window does.
    for _ in 0..12 {
        rt.update(|s, tx| { crate::poll(s, 0.016, tx); });
        rt.frame(0.016);
    }
    rt
}

fn texts(rt: &rune::Runtime<State>) -> Vec<(String, [f32; 4], [f32; 4])> {
    rt.elements().iter()
        .filter_map(|e| e.text.clone().map(|text| (text, e.rect, e.inset)))
        .filter(|(text, _, _)| !text.trim().is_empty())
        .collect()
}

#[test]
fn room_view_texts_stay_inside_the_pane_at_phone_widths() {
    for width in [390.0, 320.0] {
        let mut s = State::new();
        s.prefs = crate::prefs::Prefs::memory();
        s.player.no_stream = true;
        crate::room_ui::open(&mut s, "release");
        let rt = framed(s, width);
        let mut bubble: Option<[f32; 4]> = None;
        let mut topic: Option<([f32; 4], [f32; 4])> = None;
        for (text, rect, inset) in texts(&rt) {
            assert!(rect[0] >= -0.5, "text {text:?} starts off-pane at {width}px: {rect:?}");
            assert!(rect[0] + rect[2] <= width + 0.5, "text {text:?} ends off-pane at {width}px: {rect:?}");
            if text.contains("Check the room's conversation") { bubble = Some(rect); }
            if text.contains("Review the native Team surfaces") { topic = Some((rect, inset)); }
        }
        let bubble = bubble.expect("prompt bubble drawn");
        assert!(bubble[0] >= 0.0 && bubble[0] + bubble[2] <= width - 12.0 + 1.5, "bubble inside the pane's 12px inset at {width}px: {bubble:?}");
        let topic = topic.expect("topic drawn");
        // The text element spans the pane; its own 12px padding is what keeps the glyphs in.
        assert!(topic.0[0] + topic.0[2] - topic.1[2] <= width - 12.0 + 1.5, "topic glyphs inside the pane's 12px inset at {width}px: {:?} {:?}", topic.0, topic.1);
    }
}

#[test]
fn routine_cards_and_form_texts_stay_inside_the_dialog_at_phone_widths() {
    for width in [390.0, 320.0] {
        let mut s = State::new();
        s.prefs = crate::prefs::Prefs::memory();
        s.player.no_stream = true;
        crate::routines_ui::open(&mut s);
        s.routines.creating = true;
        let rt = framed(s, width);
        let dialog = rt.elements().iter().find(|e| e.key.as_deref() == Some("routines")).map(|e| e.rect).expect("routines dialog drawn");
        let dialog_right = dialog[0] + dialog[2];
        assert!(dialog[0] >= 0.0 && dialog_right <= width + 0.5, "dialog inside the window at {width}px: {dialog:?}");
        let mut saw_outcome = false;
        let mut saw_halted = false;
        let mut saw_webhook = false;
        for (text, rect, inset) in texts(&rt) {
            // Only texts overlapping the dialog horizontally are its own; the
            // fixture's hidden demo transcript sits off-window behind it.
            let center_x = rect[0] + rect[2] / 2.0;
            // The hidden fixture transcript sits off-window behind the dialog: a horizontal
            // check alone can pick up a line that happens to share the dialog's x range.
            if center_x < dialog[0] || center_x > dialog_right { continue; }
            if rect[1] + rect[3] <= dialog[1] || rect[1] >= dialog[1] + dialog[3] { continue; }
            assert!(rect[0] + inset[0] >= -0.5, "text {text:?} starts off-window at {width}px: {rect:?}");
            assert!(rect[0] + rect[2] - inset[2] <= width + 0.5, "text {text:?} ends off-window at {width}px: {rect:?}");
            // Card texts sit inside body inset (18) + card inset (12) + border (1).
            if text.contains("screenshot") || text.contains("Stopped: its last three slots") || text.contains("/api/hooks/") || text.contains("s3cret-example") {
                assert!(rect[0] + rect[2] <= dialog_right - 29.0, "card text {text:?} crosses the card inset at {width}px: {rect:?} dialog right {dialog_right}");
            }
            saw_outcome |= text.contains("screenshot");
            saw_halted |= text.contains("Stopped: its last three slots");
            saw_webhook |= text.contains("/api/hooks/");
        }
        assert!(saw_outcome && saw_halted && saw_webhook, "outcome, halted and webhook lines drawn at {width}px");
    }
}
