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
fn desktop_timing_columns_use_web_proportions_and_do_not_truncate_long_labels_early() {
    let mut rt = Runtime::new(state(), crate::view, (1280.0, 900.0), rune::Env::new(true, 1.0));
    rt.frame(0.0);
    let elements = rt.elements();
    let body = by_key(&elements, "timing-body").rect;
    let track = by_key(&elements, "timing-track-0").rect;
    let expected_label = 816.0 * 0.36;
    assert!((track[0] - body[0] - 22.0 - expected_label - 12.0).abs() < 0.5, "web puts the 36% label then 12px gap before its track: {track:?} in {body:?}");
    let long_call = elements.iter().find(|e| e.text.as_deref() == Some("Ran npm test -- --run tool-diff")).expect("the whole command label, as the web shows it at desktop width");
    assert!(!long_call.text_cut, "the desktop's 36% label column fits the whole command");
    assert!(elements.iter().find(|e| e.text.as_deref() == Some("63 ms")).is_none_or(|e| !e.text_cut), "durations remain uncut");
    let first_tick = by_key(&elements, "timing-tick-0");
    let first_grid = by_key(&elements, "timing-grid-0-0");
    assert!((first_tick.rect[0] - first_grid.rect[0]).abs() < 24.5, "the first tick starts on zero: {:?} vs {:?}", first_tick.rect, first_grid.rect);
    let mut s = state();
    s.timeline.timing_hover = None;
    let rt = Runtime::new(s, crate::view, (1280.0, 900.0), rune::Env::new(true, 1.0));
    assert!(!rt.elements().iter().any(|e| e.key.as_deref() == Some("timing-hover")), "an unfocused, unhovered timing view adds no extra detail row above its axis");
}

#[test]
fn phone_timing_uses_web_label_and_duration_widths() {
    let mut rt = Runtime::new(state(), crate::view, (390.0, 900.0), rune::Env::new(true, 1.0));
    rt.frame(0.0);
    let elements = rt.elements();
    let row = by_key(&elements, "timing-0").rect;
    let track = by_key(&elements, "timing-track-0").rect;
    let duration = elements.iter().find(|e| e.key.as_deref() == Some("timing-duration-0")).expect("duration has its own 56px column");
    assert!((duration.rect[2] - 56.0).abs() < 0.1, "phone duration column: {:?}", duration.rect);
    assert!((track[2] - (row[2] - 8.0)).abs() < 0.1 && (track[0] - row[0] - 4.0).abs() < 0.1, "the track spans the row's padded content: {track:?} in {row:?}");
    assert!(track[0] + track[2] <= row[0] + row[2] - 4.0 + 0.1, "the phone track stays inside the row's right inset");
    rt.set_viewport((560.0, 900.0), 1.0);
    rt.frame(0.0);
    let mid = by_key(&rt.elements(), "timing-track-0").rect;
    assert!(mid[2] > 200.0, "560px retains the web's stacked phone layout at 640 or less");
    let long_call = elements.iter().find(|e| e.text.as_deref() == Some("Ran npm test -- --run tool-diff")).expect("the command still fits before the slowest chip at phone width");
    assert!(!long_call.text_cut, "do not cut the phone label into 'tool...' while web reads the whole command");
}

#[test]
fn the_context_dialog_draws_the_latest_turns_full_waterfall() {
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    crate::context_details::scene(&mut s, Some(93.0), false, false, true);
    let mut rt = Runtime::new(s, crate::view, (1280.0, 1400.0), rune::Env::new(true, 1.0));
    rt.frame(0.0);
    rt.frame(0.0);
    let elements = rt.elements();
    // The full waterfall, not the old one-line summary.
    assert!(elements.iter().any(|e| e.key.as_deref() == Some("ctx-timing-axis-track")), "the context dialog draws the timing axis");
    assert!(elements.iter().any(|e| e.key.as_deref() == Some("ctx-timing-slowest-2")), "the slowest call is badged in the context dialog too");
    assert!(!elements.iter().filter_map(|e| e.text.as_deref()).any(|text| text.starts_with("Latest turn:")), "no one-line Latest turn summary remains");
    // Its columns align like the timing dialog's, inside the section card's 12 px inset.
    let section = by_key(&elements, "context-section-timing").rect;
    let body = by_key(&elements, "ctx-timing-body").rect;
    assert!(body[0] >= section[0] + 11.0 && body[0] + body[2] <= section[0] + section[2] - 11.0, "waterfall inset inside its card: {body:?} in {section:?}");
    let axis = by_key(&elements, "ctx-timing-axis-track").rect;
    let track = by_key(&elements, "ctx-timing-track-2").rect;
    assert!((axis[0] - track[0]).abs() <= 0.5 && (axis[2] - track[2]).abs() <= 0.5, "axis over the tracks: {axis:?} vs {track:?}");
    let bar = by_key(&elements, "ctx-timing-bar-2").rect;
    assert!(bar[0] >= track[0] - 0.5 && bar[0] + bar[2] <= track[0] + track[2] + 0.5, "slowest bar inside its track: {bar:?} in {track:?}");
    // Desktop width keeps the same right inset on the waterfall's rightmost marks.
    let inner_right = section[0] + section[2] - 11.0;
    for key in ["ctx-timing-tick-3", "ctx-timing-grid-0-3", "ctx-timing-grid-2-3"] {
        let r = by_key(&elements, key).rect;
        assert!(r[0] + r[2] <= inner_right, "{key} inside the card's right inset at desktop width: right {} vs {inner_right}", r[0] + r[2]);
    }
    for word in ["1.5 s", "773 ms"] {
        let value = elements.iter().find(|e| e.text.as_deref() == Some(word)).unwrap_or_else(|| panic!("{word} is drawn"));
        assert!(value.rect[0] + value.rect[2] <= inner_right, "{word} inside the card's right inset at desktop width: {:?} vs {inner_right}", value.rect);
    }
    // The arrows step here too.
    rt.update(|_, tx| tx.focus("ctx-timing-2", true));
    rt.frame(0.0);
    rt.key(key(Key::Down));
    rt.frame(0.0);
    assert_eq!(focused_key(&rt).as_deref(), Some("ctx-timing-3"), "ArrowDown steps in the context dialog");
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

#[test]
fn the_context_waterfall_fits_its_card_at_phone_width() {
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    crate::context_details::scene(&mut s, Some(93.0), false, false, true);
    let mut rt = Runtime::new(s, crate::view, (390.0, 1200.0), rune::Env::new(true, 1.0));
    rt.frame(0.0);
    rt.frame(0.0);
    let elements = rt.elements();
    let section = by_key(&elements, "context-section-timing").rect;
    // The card's 12 px inset on both sides: nothing of the waterfall crosses it (a fixed-width
    // track sized from the dialog width alone ran 14 px past the content box at 390 px).
    for key in ["ctx-timing-body", "ctx-timing-axis-track", "ctx-timing-track-0", "ctx-timing-track-2", "ctx-timing-bar-2"] {
        let r = by_key(&elements, key).rect;
        assert!(r[0] >= section[0] + 11.0 && r[0] + r[2] <= section[0] + section[2] - 11.0, "{key} inside the card inset: {r:?} in {section:?}");
    }
    let axis = by_key(&elements, "ctx-timing-axis-track").rect;
    let track = by_key(&elements, "ctx-timing-track-0").rect;
    assert!((axis[0] - track[0]).abs() <= 0.5 && (axis[2] - track[2]).abs() <= 0.5, "axis over the phone tracks: {axis:?} vs {track:?}");
    // The waterfall's rightmost marks keep the card's 12 px inset too: the last tick label,
    // the last gridline and the duration values ("1.5 s", "773 ms") end inside it, on the
    // same right edge the Session rows' values end on.
    let inner_right = section[0] + section[2] - 11.0;
    for key in ["ctx-timing-tick-3", "ctx-timing-grid-0-3", "ctx-timing-grid-2-3", "ctx-timing-bar-2"] {
        let r = by_key(&elements, key).rect;
        assert!(r[0] + r[2] <= inner_right, "{key} inside the card's right inset: right {} vs {inner_right} in {section:?}", r[0] + r[2]);
    }
    for word in ["1.5 s", "773 ms", "15 ms"] {
        let value = elements.iter().find(|e| e.text.as_deref() == Some(word)).unwrap_or_else(|| panic!("{word} is drawn"));
        assert!(value.rect[0] + value.rect[2] <= inner_right, "{word} inside the card's right inset: {:?} vs {inner_right}", value.rect);
    }
}
