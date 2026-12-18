//! Runtime proofs for the composer's focus pulse (polish item 3): the ring's grown spread runs out
//! on the web's spring and settles back while the card's box holds still, and reduced motion draws
//! no pulse at all.

use rune::Runtime;

use crate::State;

fn start_runtime(mut s: State) -> Runtime<State> {
    s.player.no_stream = true;
    crate::start_ui::scene(&mut s);
    let mut rt = Runtime::new(s, crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
    // The frame clock the pulse reads is the poll hook's (`s.now = t`), as the window's own loop runs it.
    rt.poll = Some(crate::poll);
    for _ in 0..3 { rt.frame(0.0); }
    rt
}

fn settle(rt: &mut Runtime<State>) { for _ in 0..40 { rt.frame(1.0 / 60.0); } }

/// The card's drawn box and the ring's largest outer spread (2 px at rest, grown mid-pulse).
fn shot(rt: &Runtime<State>) -> ([f32; 4], Option<f32>) {
    let (card, _) = rt.presented("composer-card").expect("composer card");
    let spread = rt
        .presented_pose("composer-card")
        .expect("composer card")
        .shadows()
        .iter()
        .filter(|s| !s.inset)
        .map(|s| s.spread)
        .fold(None, |acc: Option<f32>, s| Some(acc.map_or(s, |acc: f32| acc.max(s))));
    (card, spread)
}

/// The start scene's field comes up focused (the web's autofocus). Blur it, settle the boot pulse
/// out, and leave the card resting unfocused for the test's own focus gain.
fn blurred(rt: &mut Runtime<State>) {
    rt.update(|s, _| s.draft.focused = false);
    settle(rt);
}

#[test]
fn the_pulse_grows_the_ring_and_holds_the_card_box_still() {
    let mut rt = start_runtime(State::new());
    blurred(&mut rt);
    rt.click("composer-input");
    let (card_rest, _) = shot(&rt);
    // Across the pulse the ring runs past its resting 2 px spread toward the mark; the card's box
    // never moves, mid-pulse included.
    let mut peak = 0.0f32;
    let mut mid_card = card_rest;
    for frame in 0..30 {
        rt.frame(1.0 / 60.0);
        let (card, spread) = shot(&rt);
        if let Some(s) = spread { peak = peak.max(s); }
        if frame == 5 { mid_card = card; }
    }
    assert_eq!(mid_card, card_rest, "the card's box holds through the pulse");
    // The spring's peak lands between frames, so the sampled peak sits just under the full 6 px grow
    // (2 px rest + 6 px = 8 px at the exact mark): frame-sampled, it must run well past the rest.
    assert!(peak > 2.0 + crate::theme::FOCUS_PULSE_GROW * 0.85, "the ring runs past its resting spread: {peak}");
    // Settled, the pulse ends on the ordinary focused ring and nothing is still running.
    settle(&mut rt);
    let (_, settled) = shot(&rt);
    let rest = settled.expect("the resting ring");
    assert!((rest - 2.0).abs() < 0.001, "the pulse ends on the resting 2 px ring: {settled:?}");
    assert!(!crate::composer_pulse::active(), "no pulse is still running");
}

#[test]
fn reduced_motion_draws_the_resting_ring_without_a_pulse() {
    let mut rt = start_runtime(State::new());
    rt.set_system_reduced_motion(true);
    blurred(&mut rt);
    rt.click("composer-input");
    settle(&mut rt);
    let (_, spread) = shot(&rt);
    assert_eq!(spread, Some(2.0), "reduced motion lands the focused ring at rest: {spread:?}");
    assert!(!crate::composer_pulse::active());
}

#[test]
fn simple_bars_draws_no_pulse_and_the_resting_ring() {
    // Simple bars (the device's liquidEffects off) is a look, not a state: the pulse is decoration,
    // so it leaves with the setting and the focused ring draws at rest.
    let mut s = State::new();
    s.prefs.set_flag("liquidEffects", false);
    let mut rt = start_runtime(s);
    rt.set_system_reduced_motion(false);
    blurred(&mut rt);
    rt.click("composer-input");
    rt.frame(1.0 / 60.0);
    let (_, early) = shot(&rt);
    for _ in 0..12 { rt.frame(1.0 / 60.0); }
    let (_, spread) = shot(&rt);
    assert_eq!(early, Some(2.0), "Simple bars arms no pulse on focus: {early:?}");
    assert_eq!(spread, Some(2.0), "Simple bars holds the resting focused ring: {spread:?}");
    assert!(!crate::composer_pulse::active());
}

#[test]
fn reduce_motion_row_draws_no_pulse_like_the_os_setting() {
    let mut s = State::new();
    s.reduced = true;
    let mut rt = start_runtime(s);
    blurred(&mut rt);
    rt.click("composer-input");
    settle(&mut rt);
    let (_, spread) = shot(&rt);
    assert_eq!(spread, Some(2.0), "the window's own Reduce motion row lands the focused ring at rest: {spread:?}");
    assert!(!crate::composer_pulse::active());
}

#[test]
fn a_click_inside_the_card_without_a_focus_gain_never_pulses() {
    let mut rt = start_runtime(State::new());
    blurred(&mut rt);
    rt.click("composer-input");
    settle(&mut rt);
    // A second click inside the focused card changes nothing: the focus-within callback does not
    // fire again, so no second pulse arms.
    rt.click("composer-input");
    rt.frame(1.0 / 60.0);
    let (_, spread) = shot(&rt);
    assert_eq!(spread, Some(2.0), "a click inside the focused card never re-pulses: {spread:?}");
}

#[test]
fn an_outside_blur_clears_the_pulse_and_a_quick_refocus_starts_a_second() {
    let mut rt = start_runtime(State::new());
    blurred(&mut rt);
    rt.click("composer-input");
    rt.frame(1.0 / 60.0);
    // Mid-pulse, focus leaves the card (the web clears is-pulsing on outside blur the same way).
    rt.update(|s, _| s.draft.focused = false);
    rt.frame(1.0 / 60.0);
    let (_, cleared) = shot(&rt);
    assert!(!rt.state.draft.focused, "the card is blurred");
    // A quick refocus from outside starts a second pulse: the ring runs past its rest again.
    rt.click("composer-input");
    let mut peak = 0.0f32;
    for _ in 0..20 {
        rt.frame(1.0 / 60.0);
        if let Some(s) = shot(&rt).1 { peak = peak.max(s); }
    }
    let rest = cleared.map_or(2.0, |s| s);
    assert!(peak > rest + crate::theme::FOCUS_PULSE_GROW * 0.5, "the quick refocus pulses again: peak {peak} rest {rest}");
}

#[test]
fn only_entering_the_card_through_the_editor_pulses() {
    let mut rt = start_runtime(State::new());
    blurred(&mut rt);
    rt.update(|_, tx| tx.focus("start-agent", true));
    rt.frame(1.0 / 60.0);
    assert!(rt.state.composer_focus && !rt.state.draft.focused);
    assert!(!crate::composer_pulse::active());
    rt.click("composer-input");
    rt.frame(1.0 / 60.0);
    assert!(rt.state.draft.focused);
    assert!(!crate::composer_pulse::active());
    blurred(&mut rt);
    rt.click("composer-input");
    rt.frame(1.0 / 60.0);
    assert!(crate::composer_pulse::active());
}
