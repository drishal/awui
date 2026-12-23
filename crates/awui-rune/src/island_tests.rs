//! The status island at work: it opens over the transcript without moving the dock, one button opens and shuts it, Escape
//! and a press outside shut it, a change peeks and goes again, and a waiting request takes the person to its card.

use crate::State;
use awui_view::island::Section;
use rune::Runtime;

const FRAME: f64 = 1.0 / 60.0;

fn runtime(open: Option<Section>, size: (f32, f32)) -> Runtime<State> {
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    crate::island_ui::scene(&mut s, open);
    let mut rt = Runtime::new(s, crate::view, size, rune::Env::new(true, 1.0));
    rt.frame(0.0);
    rt.frame(0.0);
    rt.settle_all();
    rt.frame(FRAME);
    rt
}

fn rect(rt: &Runtime<State>, key: &str) -> [f32; 4] {
    rt.presented(key).unwrap_or_else(|| panic!("{key} is drawn")).0
}

fn settle(rt: &mut Runtime<State>) {
    for _ in 0..90 { rt.frame(FRAME); }
}

/// Takes the pointer off the pill, which stands a little taller while it is under it.
fn away(rt: &mut Runtime<State>) {
    rt.pointer_move(20.0, 300.0);
    settle(rt);
}

fn drawn(rt: &Runtime<State>, key: &str) -> bool {
    rt.elements().iter().any(|e| e.key.as_deref() == Some(key))
}

fn label(rt: &Runtime<State>, key: &str) -> String {
    rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key)).and_then(|e| e.label).unwrap_or_default()
}

#[test]
fn the_pill_opens_upward_and_the_dock_stands_still() {
    let mut rt = runtime(None, (1280.0, 800.0));
    let (shut, dock, bubble) = (rect(&rt, "island"), rect(&rt, "dock"), rect(&rt, "island-bubble"));
    assert_eq!(shut[3], 32.0);
    assert!(bubble[0] >= shut[0] + shut[2] + 5.0, "the bubble stands beside the pill: {shut:?} {bubble:?}");
    rt.click("island-pill");
    let mut widest = 0.0f32;
    let mut between = false;
    for _ in 0..90 {
        rt.frame(FRAME);
        let now = rect(&rt, "island");
        widest = widest.max(now[2]);
        between |= now[3] > shut[3] + 10.0 && now[2] < 540.0;
        assert!((now[1] + now[3] - shut[1] - shut[3]).abs() < 1.0, "it grows from its foot: {now:?}");
        assert_eq!(rect(&rt, "dock"), dock, "the dock never moves for it");
    }
    let open = rect(&rt, "island");
    assert!(between, "it springs open rather than cutting");
    assert!((open[2] - 560.0).abs() < 0.5 && open[3] > 150.0, "{open:?}");
    assert!(widest > 560.5, "a little past its width before it lands: {widest}");
    assert!(drawn(&rt, "island-body") && !drawn(&rt, "island-bubble"));
    rt.click("island-pill");
    settle(&mut rt);
    away(&mut rt);
    assert_eq!(rect(&rt, "island")[3], 32.0, "the same button shuts it");
    assert!(drawn(&rt, "island-bubble"));
}

#[test]
fn escape_and_a_press_outside_shut_it_and_a_press_inside_does_not() {
    let mut rt = runtime(Some(Section::Plan), (1280.0, 800.0));
    rt.click("island-sections-0");
    rt.frame(FRAME);
    assert!(rt.state.island.open && rt.state.island.picked == Some(Section::Activity));
    // A pane docked beside the chat hears Escape too, but only once the island over it is shut.
    rt.update(|s, _| s.ctx_open = true);
    settle(&mut rt);
    rt.key(rune::KeyEvent { key: rune::Key::Escape, mods: Default::default() });
    rt.frame(FRAME);
    assert!(!rt.state.island.open && rt.state.ctx_open, "Escape shuts it, and it alone");
    rt.update(|s, _| s.island.open = true);
    settle(&mut rt);
    let open = rect(&rt, "island");
    rt.pointer_move(open[0] - 60.0, open[1]);
    rt.pointer_down(open[0] - 60.0, open[1]);
    rt.pointer_up(open[0] - 60.0, open[1]);
    rt.frame(FRAME);
    assert!(!rt.state.island.open, "a press beside it shuts it");
}

#[test]
fn a_new_prompt_peeks_and_the_pill_goes_back_to_what_matters() {
    let mut rt = runtime(None, (1280.0, 800.0));
    rt.poll = None;
    let look = |rt: &mut Runtime<State>, t: f64| { rt.update(move |s, tx| { crate::island_ui::poll(s, t, tx); }); rt.frame(FRAME); };
    rt.update(|s, _| s.island.dirty = true);
    look(&mut rt, 100.0);
    let before = label(&rt, "island-pill");
    rt.update(|s, _| {
        s.queued.push(crate::Queued { id: "q2".into(), text: "And tell the team".into(), steering: false });
        s.island.dirty = true;
    });
    look(&mut rt, 101.0);
    assert!(rt.state.island.peek.is_none(), "it waits a moment for what else changes");
    look(&mut rt, 101.3);
    assert!(label(&rt, "island-pill").contains("And tell the team"), "{}", label(&rt, "island-pill"));
    look(&mut rt, 105.0);
    assert_eq!(label(&rt, "island-pill"), before);
}

#[test]
fn a_waiting_request_leads_and_its_press_does_not_open_the_island() {
    let mut rt = runtime(None, (1280.0, 800.0));
    rt.poll = None;
    rt.update(|s, _| { s.load_fixture("ask"); });
    rt.update(|s, _| s.status_place = awui_api::StatusPlace::Composer);
    settle(&mut rt);
    assert!(!rt.state.requests.is_empty(), "the fixture waits on the person");
    assert!(drawn(&rt, "island-words-ask"));
    rt.click("island-pill");
    assert!(!rt.state.island.open);
}

#[test]
fn on_a_phone_it_stays_inside_the_dock_and_is_a_fingers_height() {
    for open in [None, Some(Section::Git)] {
        let rt = runtime(open, (390.0, 844.0));
        let island = rect(&rt, "island");
        assert!(island[0] >= 8.0 && island[0] + island[2] <= 382.5, "{island:?}");
        assert_eq!(rect(&rt, "island-pill")[3], 44.0);
        if open.is_none() {
            let bubble = rect(&rt, "island-bubble");
            assert!(bubble[0] + bubble[2] <= 382.5, "{bubble:?}");
        }
    }
}

#[test]
fn reduced_motion_opens_and_shuts_it_at_once() {
    let mut rt = runtime(None, (1280.0, 800.0));
    rt.set_system_reduced_motion(true);
    rt.frame(FRAME);
    rt.click("island-pill");
    for _ in 0..3 { rt.frame(FRAME); }
    assert!((rect(&rt, "island")[2] - 560.0).abs() < 0.5, "{:?}", rect(&rt, "island"));
    rt.click("island-pill");
    rt.pointer_move(20.0, 300.0);
    for _ in 0..3 { rt.frame(FRAME); }
    assert_eq!(rect(&rt, "island")[3], 32.0);
}

#[test]
fn the_pointer_swells_the_pill_and_neither_its_foot_nor_the_dock_moves() {
    let mut rt = runtime(None, (1280.0, 800.0));
    let (rest, dock) = (rect(&rt, "island"), rect(&rt, "dock"));
    rt.pointer_move(rest[0] + rest[2] / 2.0, rest[1] + rest[3] / 2.0);
    let mut between = false;
    for _ in 0..90 {
        rt.frame(FRAME);
        let now = rect(&rt, "island");
        between |= now[2] > rest[2] + 1.0 && now[2] < rest[2] + 12.0;
        assert!((now[1] + now[3] - rest[1] - rest[3]).abs() < 0.6, "it swells from its foot: {now:?}");
        assert_eq!(rect(&rt, "dock"), dock);
    }
    let held = rect(&rt, "island");
    assert!(between, "it swells rather than cutting");
    assert!(held[2] > rest[2] + 10.0 && held[3] > rest[3] + 3.0, "{rest:?} {held:?}");
    away(&mut rt);
    let back = rect(&rt, "island");
    assert!((back[2] - rest[2]).abs() < 0.6 && (back[3] - rest[3]).abs() < 0.6, "it lets go again: {back:?}");
}

#[test]
fn a_press_that_slides_off_does_not_open_it_and_does_not_leave_it_squeezed() {
    let mut rt = runtime(None, (1280.0, 800.0));
    let rest = rect(&rt, "island");
    rt.pointer_move(rest[0] + 40.0, rest[1] + 16.0);
    rt.pointer_down(rest[0] + 40.0, rest[1] + 16.0);
    for _ in 0..6 { rt.frame(FRAME); }
    assert!(rt.state.island.pressed, "the press is felt before it is let go");
    rt.pointer_move(20.0, 300.0);
    rt.pointer_up(20.0, 300.0);
    settle(&mut rt);
    assert!(!rt.state.island.open && !rt.state.island.pressed);
}

#[test]
fn a_section_change_keeps_the_island_where_it_stands() {
    let mut rt = runtime(Some(Section::Plan), (1280.0, 800.0));
    let foot = |r: [f32; 4]| r[1] + r[3];
    let before = rect(&rt, "island");
    rt.click("island-sections-0");
    for _ in 0..90 {
        rt.frame(FRAME);
        let now = rect(&rt, "island");
        assert!((foot(now) - foot(before)).abs() < 1.0 && (now[2] - before[2]).abs() < 0.6, "{before:?} {now:?}");
    }
    assert_eq!(rt.state.island.picked, Some(Section::Activity));
}

/// Runs the window's clock for the island and for what it opened.
fn tick(rt: &mut Runtime<State>, t: &mut f64) {
    *t += FRAME;
    let now = *t;
    rt.update(move |s, tx| {
        s.now = now;
        crate::island_ui::poll(s, now, tx);
        crate::git_panel_ui::pour(s, now, tx);
    });
    rt.frame(FRAME);
}

#[test]
fn the_git_panel_pours_out_of_the_row_that_was_pressed_and_back_into_the_pill() {
    let mut rt = runtime(Some(Section::Git), (1280.0, 800.0));
    rt.poll = None;
    let mut t = 100.0;
    let pressed = rect(&rt, "git-row");
    rt.click("git-row");
    let mut widths = Vec::new();
    for _ in 0..50 {
        tick(&mut rt, &mut t);
        if let Some((r, ..)) = rt.presented("sheet-shell") {
            if widths.is_empty() { assert!((r[1] + r[3] - pressed[1] - pressed[3]).abs() < 40.0 && r[3] < 140.0, "it starts where it was pressed: {pressed:?} {r:?}"); }
            widths.push(r[2]);
        }
    }
    assert!(widths.len() > 10, "it grows over many frames: {widths:?}");
    let card = rect(&rt, "git-room");
    assert!(!drawn(&rt, "sheet-shell") && card[3] > 300.0, "and lands as an ordinary card: {card:?}");
    let pill = rect(&rt, "island");
    rt.key(rune::KeyEvent { key: rune::Key::Escape, mods: Default::default() });
    let mut last = card;
    let mut frames = 0;
    for _ in 0..40 {
        tick(&mut rt, &mut t);
        if let Some((r, ..)) = rt.presented("sheet-shell") { last = r; frames += 1; }
    }
    assert!(frames > 8, "it goes back over many frames");
    assert!((last[0] + last[2] / 2.0 - pill[0] - pill[2] / 2.0).abs() < 12.0 && last[3] < 80.0, "into the pill: {pill:?} {last:?}");
    assert!(!rt.state.git_ui.open && !drawn(&rt, "git-room"));
}

#[test]
fn reduced_motion_opens_and_shuts_the_git_panel_at_once() {
    let mut rt = runtime(Some(Section::Git), (1280.0, 800.0));
    rt.poll = None;
    rt.set_system_reduced_motion(true);
    rt.update(|s, _| s.reduced = true);
    rt.frame(FRAME);
    let mut t = 100.0;
    rt.click("git-row");
    for _ in 0..2 { tick(&mut rt, &mut t); }
    assert!(!drawn(&rt, "sheet-shell") && rect(&rt, "git-room")[3] > 300.0);
    rt.key(rune::KeyEvent { key: rune::Key::Escape, mods: Default::default() });
    tick(&mut rt, &mut t);
    assert!(!rt.state.git_ui.open && !drawn(&rt, "sheet-shell"), "no way back is drawn");
    for _ in 0..12 { tick(&mut rt, &mut t); }
    assert!(!drawn(&rt, "git-room"));
}

#[test]
fn a_section_that_empties_gives_way_to_the_next_and_the_island_stays_open() {
    let mut rt = runtime(Some(Section::Queue), (1280.0, 800.0));
    rt.poll = None;
    let mut t = 100.0;
    rt.update(|s, _| s.island.dirty = true);
    tick(&mut rt, &mut t);
    rt.update(|s, _| { s.queued.clear(); s.island.dirty = true; });
    let foot = |r: [f32; 4]| r[1] + r[3];
    let before = rect(&rt, "island");
    for _ in 0..90 {
        tick(&mut rt, &mut t);
        let now = rect(&rt, "island");
        assert!((foot(now) - foot(before)).abs() < 1.0, "{before:?} {now:?}");
    }
    assert!(rt.state.island.open && rt.state.island.trip == crate::island_ui::Trip::Turn);
    assert!(drawn(&rt, "island-section-Plan") && !drawn(&rt, "island-section-Queue"));
}

#[test]
fn an_island_with_nothing_to_say_closes_its_row_and_opens_it_again() {
    let mut rt = runtime(None, (1280.0, 800.0));
    rt.poll = None;
    let mut t = 100.0;
    rt.update(|s, _| s.island.dirty = true);
    tick(&mut rt, &mut t);
    let full = rect(&rt, "dock")[3];
    rt.update(|s, _| {
        if let Some(session) = &mut s.session {
            session.value["delegated"] = serde_json::json!([]);
            session.value["queue"] = serde_json::json!({"steering": [], "followUp": []});
        }
        s.chat_items.clear();
        s.queued.clear();
        s.todos.clear();
        s.jobs = None;
        s.git_ui.reading = None;
        s.island.dirty = true;
    });
    let mut heights = Vec::new();
    for _ in 0..40 { tick(&mut rt, &mut t); heights.push(rect(&rt, "dock")[3]); }
    assert!(!drawn(&rt, "island") && !drawn(&rt, "island-row"), "{}", label(&rt, "island-pill"));
    let shut = *heights.last().unwrap();
    assert!((full - shut - 38.0).abs() < 0.5, "{full} {shut}");
    assert!(heights.iter().filter(|h| **h < full - 1.0 && **h > shut + 1.0).count() > 5, "the row closes rather than going: {heights:?}");
    assert!(heights.windows(2).all(|pair| pair[1] <= pair[0] + 0.1), "and only ever closes: {heights:?}");
    rt.update(|s, _| { crate::island_ui::scene(s, None); s.island.dirty = true; });
    heights.clear();
    for _ in 0..40 { tick(&mut rt, &mut t); heights.push(rect(&rt, "dock")[3]); }
    assert!(drawn(&rt, "island") && (heights.last().unwrap() - full).abs() < 0.5);
    assert!(heights.iter().filter(|h| **h < full - 1.0 && **h > shut + 1.0).count() > 5, "{heights:?}");
}
