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
    for _ in 0..3 { rt.frame(FRAME); }
    assert_eq!(rect(&rt, "island")[3], 32.0);
}
