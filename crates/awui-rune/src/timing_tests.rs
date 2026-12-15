//! Runtime proof for the timing waterfall (gap row 35): the nice axis sits over the tracks,
//! the slowest call is badged in words, and the arrows step row to row (`TimingView.tsx`).

use rune::{Key, KeyEvent, Mods, Runtime};

use crate::State;

fn state() -> State {
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    s.load_record(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/showcase.json")));
    s.timeline.open = true;
    if let Some(index) = s.source.iter().position(|turn| !turn.process.is_empty()) {
        s.timeline.turn = Some(index);
    }
    s
}

fn by_key<'a>(elements: &'a [rune::ElementInfo], key: &str) -> &'a rune::ElementInfo {
    elements.iter().find(|e| e.key.as_deref() == Some(key)).unwrap_or_else(|| panic!("{key} is drawn"))
}

fn focused_key(rt: &Runtime<State>) -> Option<String> {
    rt.elements().into_iter().find(|e| e.focused).and_then(|e| e.key)
}

fn key(k: Key) -> KeyEvent {
    KeyEvent { key: k, mods: Mods::default() }
}

#[test]
fn the_axis_ticks_align_over_the_gridlines_and_the_slowest_call_is_badged_in_words() {
    let mut rt = Runtime::new(state(), crate::view, (1280.0, 900.0), rune::Env::new(true, 1.0));
    rt.frame(0.0);
    rt.frame(0.0);
    let elements = rt.elements();
    // Nine rows: eight calls and the answer. The third call (773 ms against ~16 ms) is the slowest.
    let row2 = by_key(&elements, "timing-2");
    assert!(row2.label.as_deref().unwrap_or("").contains("slowest call"), "row label names the slowest call: {:?}", row2.label);
    let badge = by_key(&elements, "timing-slowest-2");
    assert!(badge.rect[0] >= row2.rect[0] && badge.rect[0] + badge.rect[2] <= row2.rect[0] + row2.rect[2], "slowest badge inside its row: {:?} in {:?}", badge.rect, row2.rect);
    assert!(elements.iter().any(|e| e.text.as_deref() == Some("slowest")), "the word slowest is drawn, not colour alone");
    assert!(!elements.iter().any(|e| e.key.as_deref().is_some_and(|k| k.starts_with("timing-slowest-") && k != "timing-slowest-2")), "only the slowest row is badged");
    // Every track shares its left edge, and the axis track sits on the same column.
    let track0 = by_key(&elements, "timing-track-0").rect;
    let axis = by_key(&elements, "timing-axis-track").rect;
    assert!((track0[0] - axis[0]).abs() <= 0.5 && (track0[2] - axis[2]).abs() <= 0.5, "axis track over the row tracks: {axis:?} vs {track0:?}");
    for i in 1..9 {
        let track = by_key(&elements, &format!("timing-track-{i}")).rect;
        assert!((track[0] - track0[0]).abs() <= 0.5 && (track[2] - track0[2]).abs() <= 0.5, "track {i} shares the column: {track:?} vs {track0:?}");
        let bar = by_key(&elements, &format!("timing-bar-{i}")).rect;
        assert!(bar[0] >= track[0] - 0.5 && bar[0] + bar[2] <= track[0] + track[2] + 0.5, "bar {i} inside its track: {bar:?} in {track:?}");
    }
    // A middle tick label is centred on its gridline in every row's track.
    let tick = by_key(&elements, "timing-tick-1").rect;
    let grid = by_key(&elements, "timing-grid-0-1").rect;
    let tick_centre = tick[0] + tick[2] / 2.0;
    let grid_centre = grid[0] + grid[2] / 2.0;
    assert!((tick_centre - grid_centre).abs() <= 1.0, "tick 1 centred on its gridline: {tick_centre} vs {grid_centre}");
    // The slowest bar is the widest bar.
    let slowest = by_key(&elements, "timing-bar-2").rect;
    let widest_other = (0..9).filter(|i| *i != 2).map(|i| by_key(&elements, &format!("timing-bar-{i}")).rect[2]).fold(0.0f32, f32::max);
    assert!(slowest[2] > widest_other, "slowest bar widest: {} vs {widest_other}", slowest[2]);
    // Nothing runs past the dialog body.
    let body = by_key(&elements, "timing-body").rect;
    let axis_row = by_key(&elements, "timing-axis").rect;
    assert!(axis_row[0] + axis_row[2] <= body[0] + body[2] + 0.5, "axis row inside the body: {axis_row:?} in {body:?}");
}

#[test]
fn at_phone_width_the_label_stacks_over_a_full_width_track() {
    let mut rt = Runtime::new(state(), crate::view, (390.0, 900.0), rune::Env::new(true, 1.0));
    rt.frame(0.0);
    rt.frame(0.0);
    let elements = rt.elements();
    let track = by_key(&elements, "timing-track-0").rect;
    let axis = by_key(&elements, "timing-axis-track").rect;
    assert!(track[2] > 200.0, "the stacked track keeps the web's phone width: {track:?}");
    assert!((track[0] - axis[0]).abs() <= 0.5 && (track[2] - axis[2]).abs() <= 0.5, "axis over the stacked tracks: {axis:?} vs {track:?}");
    // The label line sits above its track, and the slowest badge sits in that line.
    let row2 = by_key(&elements, "timing-2").rect;
    let badge = by_key(&elements, "timing-slowest-2").rect;
    assert!(badge[1] >= row2[1] && badge[1] + badge[3] <= row2[1] + row2[3], "badge inside the stacked row: {badge:?} in {row2:?}");
    let tick = by_key(&elements, "timing-tick-1").rect;
    let grid = by_key(&elements, "timing-grid-2-1").rect;
    assert!(((tick[0] + tick[2] / 2.0) - (grid[0] + grid[2] / 2.0)).abs() <= 1.0, "tick centred on the stacked gridline");
}

#[test]
fn the_arrows_step_between_rows_and_home_and_end_jump() {
    let mut s = state();
    s.timeline.timing_hover = None;
    let mut rt = Runtime::new(s, crate::view, (1280.0, 900.0), rune::Env::new(true, 1.0));
    rt.frame(0.0);
    rt.frame(0.0);
    rt.update(|_, tx| tx.focus("timing-0", true));
    rt.frame(0.0);
    assert_eq!(focused_key(&rt).as_deref(), Some("timing-0"));
    rt.key(key(Key::Down));
    rt.frame(0.0);
    assert_eq!(focused_key(&rt).as_deref(), Some("timing-1"), "ArrowDown steps to the next row");
    assert_eq!(rt.state.timeline.timing_hover, Some(1), "the stepped row takes the detail line");
    rt.key(key(Key::End));
    rt.frame(0.0);
    assert_eq!(focused_key(&rt).as_deref(), Some("timing-8"), "End jumps to the last row");
    rt.key(key(Key::Down));
    rt.frame(0.0);
    assert_eq!(focused_key(&rt).as_deref(), Some("timing-8"), "ArrowDown clamps at the last row");
    rt.key(key(Key::Up));
    rt.frame(0.0);
    assert_eq!(focused_key(&rt).as_deref(), Some("timing-7"));
    rt.key(key(Key::Home));
    rt.frame(0.0);
    assert_eq!(focused_key(&rt).as_deref(), Some("timing-0"), "Home jumps to the first row");
    assert_eq!(rt.state.timeline.timing_hover, Some(0));
}
