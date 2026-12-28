//! Page zoom through the real key path: every stop, the shell's own keys, what is remembered, and the room layout gets.
use rune::{Key, KeyEvent, Mods, Runtime};

use crate::State;
use crate::zoom::factor;

fn runtime(s: State) -> Runtime<State> {
    let mut rt = Runtime::new(s, crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
    rt.poll = Some(crate::poll);
    rt.on_key = Some(crate::on_key);
    settle(&mut rt);
    rt
}

fn state() -> State {
    let mut s = State::new();
    s.sidebar_pref = Some(true);
    s.player.no_stream = true;
    s
}

fn settle(rt: &mut Runtime<State>) {
    for _ in 0..90 { rt.frame(1.0 / 60.0); }
}

fn press(rt: &mut Runtime<State>, c: char, extra: Mods) {
    rt.key(KeyEvent { key: Key::Command(c), mods: Mods { ctrl: true, cmd: true, ..extra } });
    rt.frame(1.0 / 60.0);
}

fn percent(rt: &Runtime<State>) -> i64 { (factor(&rt.state) * 100.0).round() as i64 }

fn root_width(rt: &Runtime<State>) -> f32 {
    rt.elements().iter().find(|e| e.key.as_deref() == Some("root")).expect("the window's root").rect[2]
}

#[test]
fn the_keys_walk_a_browsers_stops_and_stop_at_both_ends() {
    let mut rt = runtime(state());
    let mut seen = Vec::new();
    for _ in 0..9 { press(&mut rt, '=', Mods::default()); seen.push(percent(&rt)); }
    assert_eq!(seen, [110, 125, 150, 175, 200, 250, 300, 300, 300]);
    press(&mut rt, '0', Mods::default());
    assert_eq!(percent(&rt), 100);
    // The shifted plus of most layouts, whichever way the platform names it.
    press(&mut rt, '+', Mods { shift: true, ..Default::default() });
    press(&mut rt, '=', Mods { shift: true, ..Default::default() });
    assert_eq!(percent(&rt), 125);
    press(&mut rt, '0', Mods::default());
    let seen: Vec<i64> = (0..7).map(|_| { press(&mut rt, '-', Mods::default()); percent(&rt) }).collect();
    assert_eq!(seen, [90, 80, 75, 67, 50, 50, 50]);
}

#[test]
fn a_zoomed_window_lays_out_in_the_room_that_is_left() {
    let mut rt = runtime(state());
    assert_eq!(root_width(&rt), 1280.0);
    for _ in 0..5 { press(&mut rt, '=', Mods::default()); }
    settle(&mut rt);
    assert_eq!((rt.zoom(), root_width(&rt)), (2.0, 640.0));
    press(&mut rt, '0', Mods::default());
    settle(&mut rt);
    assert_eq!((rt.zoom(), root_width(&rt)), (1.0, 1280.0));
}

#[test]
fn the_choice_outlives_the_window_and_a_reset_forgets_it() {
    let path = std::env::temp_dir().join(format!("awui-rune-zoom-{}", std::process::id())).join("prefs.json");
    let mut s = state();
    s.prefs = crate::prefs::Prefs::at(path.clone());
    let mut rt = runtime(s);
    press(&mut rt, '=', Mods::default());
    let mut s = state();
    s.prefs = crate::prefs::Prefs::at(path.clone());
    let mut again = runtime(s);
    assert_eq!(percent(&again), 110);
    press(&mut again, '0', Mods::default());
    assert_eq!(crate::prefs::Prefs::at(path.clone()).number("zoom"), None);
    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_dir(path.parent().expect("the test's own folder"));

    // A hand-edited factor is held inside the stops, so the window can always be read and put back.
    let mut s = state();
    s.prefs.set_number("zoom", Some(40.0));
    assert_eq!(factor(&s), 3.0);
}

#[test]
fn zoom_answers_over_a_dialog_and_says_where_it_stands_once() {
    let mut s = state();
    s.palette_open = true;
    let mut rt = runtime(s);
    press(&mut rt, '=', Mods::default());
    press(&mut rt, '=', Mods::default());
    assert!(rt.state.palette_open, "the palette stays up");
    let said: Vec<(&str, f64)> = rt.state.toasts.toasts.iter().map(|t| (t.text.as_str(), t.count)).collect();
    assert_eq!(said, [("Zoom 125%", 1.0)], "one card, reworded, never ×2");
}

#[test]
fn the_terminal_gives_up_the_zoom_keys_and_refits_its_grid() {
    let mut s = state();
    s.file_open = Some(crate::FileOpen::Terminal);
    s.ctx_selected = false;
    let (screen, grid) = crate::terminal_ui::sample(80, 24);
    s.term.screen = Some(screen);
    s.term.grid = Some(grid);
    let mut rt = runtime(s);
    let before = rt.state.term.size;
    let pane = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("term-focus")).expect("the terminal's keyboard box").rect;
    let (x, y) = (pane[0] + pane[2] / 2.0, pane[1] + pane[3] / 2.0);
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    for _ in 0..3 { press(&mut rt, '=', Mods::default()); }
    settle(&mut rt);
    assert_eq!(percent(&rt), 150);
    let after = rt.state.term.size;
    assert!(after.1 < before.1, "fewer rows fit at 150%: {before:?} -> {after:?}");
    let rect = |key: &str| rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key)).unwrap_or_else(|| panic!("no {key}")).rect;
    let (pane, grid) = (rect("terminal-pane"), rect("term-grid"));
    assert!(grid[0] + grid[2] <= pane[0] + pane[2] + 0.5 && grid[1] + grid[3] <= pane[1] + pane[3] + 0.5, "the grid {grid:?} spills out of the pane {pane:?}");
    // Ctrl+Shift+− is ^_, the shell's undo: not a zoom.
    press(&mut rt, '-', Mods { shift: true, ..Default::default() });
    assert_eq!(percent(&rt), 150);
}
