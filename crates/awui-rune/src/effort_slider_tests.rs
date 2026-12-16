//! The composer's effort popover against the web's `EffortSlider`: one stop per level of the chat (not five
//! stops mapped onto fewer levels), the 280 px popover with the level spelled as a person reads it, and the
//! bead resting inside the track's rounded ends.
use super::*;

fn runtime(levels: &[&str], stop: usize) -> rune::Runtime<State> {
    let mut s = State::new();
    s.prefs = prefs::Prefs::memory();
    s.load_fixture("showcase");
    s.player.no_stream = true;
    s.settings_kicked = true;
    s.levels = levels.iter().map(|l| l.to_string()).collect();
    s.effort_last_stop = stop;
    s.pop(1);
    let mut rt = rune::Runtime::new(s, crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
    rt.poll = Some(crate::poll);
    rt.frame(0.0);
    for _ in 0..240 {
        rt.frame(1.0 / 120.0);
    }
    rt
}

fn rect(rt: &rune::Runtime<State>, key: &str) -> [f32; 4] {
    rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key)).map(|e| e.rect).unwrap_or_else(|| panic!("{key} has no layout"))
}

fn has(rt: &rune::Runtime<State>, key: &str) -> bool {
    rt.elements().iter().any(|e| e.key.as_deref() == Some(key))
}

#[test]
fn a_chat_with_three_levels_draws_three_stops() {
    let rt = runtime(&["low", "high", "max"], 2);
    assert!(has(&rt, "effort-stop-2") && !has(&rt, "effort-stop-3"), "one stop per level, as the web draws them");
    let track = rect(&rt, "effort-hit");
    let first = rect(&rt, "effort-stop-0");
    let last = rect(&rt, "effort-stop-2");
    // The stops' centres sit the track's half height in from either end (`--inset`).
    assert!((first[0] + 2.5 - track[0] - 15.0).abs() < 0.5, "first stop {first:?} on track {track:?}");
    assert!((track[0] + track[2] - (last[0] + 2.5) - 15.0).abs() < 0.5, "last stop {last:?} on track {track:?}");
    // The bead rests on the chosen (last) stop, wholly inside the pill.
    let bead = rect(&rt, "effort-bead");
    assert!((bead[0] + bead[2] / 2.0 - (last[0] + 2.5)).abs() < 0.5, "bead {bead:?} rests on the last stop");
    assert!(bead[0] + bead[2] <= track[0] + track[2] - 4.0, "the bead keeps clear of the rounded end");
    assert!((rect(&rt, "effort-menu")[2] - 280.0).abs() < 0.5, "the popover is the web's 280 px");
    assert!(rt.elements().iter().any(|e| e.text.as_deref() == Some("Max")), "the level reads as a title, not the raw id");
}

#[test]
fn arrows_move_one_level_at_a_time_and_stop_at_the_ends() {
    let mut rt = runtime(&["low", "high", "max"], 2);
    rt.focus_by_role_in("effort-menu", "slider", "Effort");
    // A key is queued and handled on the next frame.
    rt.key(rune::KeyEvent { key: rune::Key::Right, mods: rune::Mods::default() });
    rt.frame(1.0 / 120.0);
    assert_eq!(rt.state.effort_label(), "max", "past the last level stays on it");
    rt.key(rune::KeyEvent { key: rune::Key::Left, mods: rune::Mods::default() });
    rt.frame(1.0 / 120.0);
    assert_eq!(rt.state.effort_label(), "high", "one press is one level, not a fraction of five stops");
}

#[test]
fn a_harness_without_levels_keeps_the_five_stand_in_words() {
    let rt = runtime(&[], 2);
    assert!(has(&rt, "effort-stop-4") && !has(&rt, "effort-stop-5"));
}
