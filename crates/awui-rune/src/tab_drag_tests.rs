//! Runtime proofs for the session-tab pointer drag (`TabStrip.tsx`, `tab-order.ts`): a press past
//! 5 px lifts, the passed tabs step aside on the spring (at once under reduced motion), the drop
//! reorders inside its group and saves, Escape cancels without saving, and a short press stays a click.

use awui_view::session::Session;
use rune::{Key, KeyEvent, Mods, Runtime};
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
    for native in ["fake:a", "fake:b", "fake:c", "fake:d"] {
        s.adopt_native_session(fixture(native));
    }
    s.activate_tab(0);
    let mut rt = Runtime::new(s, crate::view, (1680.0, 900.0), rune::Env::new(true, 1.0));
    rt.poll = Some(crate::poll);
    if reduced {
        rt.set_system_reduced_motion(true);
    }
    for _ in 0..4 {
        rt.frame(0.0);
    }
    rt
}

fn rect(rt: &Runtime<State>, key: &str) -> [f32; 4] {
    rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key) && !e.exiting).map(|e| e.rect).unwrap_or_else(|| panic!("missing element {key}"))
}

fn presented(rt: &Runtime<State>, key: &str) -> [f32; 4] {
    rt.presented(key).map(|(rect, _)| rect).unwrap_or_else(|| panic!("missing presented element {key}"))
}

fn centre(r: [f32; 4]) -> (f32, f32) {
    (r[0] + r[2] / 2.0, r[1] + r[3] / 2.0)
}

fn settle(rt: &mut Runtime<State>, frames: usize) {
    for _ in 0..frames {
        rt.frame(1.0 / 60.0);
    }
}

fn order(rt: &Runtime<State>) -> Vec<String> {
    rt.state.tab_lifecycle.state.tabs.iter().map(|tab| tab.session_id.clone().unwrap_or_default()).collect()
}

fn saved_order(rt: &Runtime<State>) -> Vec<String> {
    rt.state.prefs.value("tabs")["tabs"].as_array().expect("saved tabs").iter().map(|t| t["sessionId"].as_str().unwrap_or_default().to_string()).collect()
}

#[test]
fn a_drag_reorders_steps_aside_and_saves_without_activating() {
    let mut rt = runtime(false);
    let b = rect(&rt, "tab-1");
    let c = rect(&rt, "tab-2");
    let (x, y) = centre(b);
    rt.pointer_down(x, y);
    rt.pointer_move(x + 250.0, y);
    rt.frame(1.0 / 60.0);
    let drag = rt.state.tab_controls.drag.clone().expect("drag state after Down/Move");
    assert!(drag.active, "250 px lifts the tab");
    assert_eq!((drag.from, drag.to), (1, 2), "b is over c's slot: {drag:?}");
    settle(&mut rt, 24);
    let lifted = centre(presented(&rt, "tab-1")).0;
    assert!((lifted - (centre(b).0 + 250.0)).abs() < 1.0, "the lifted tab follows the pointer at once: {lifted} vs {}", centre(b).0 + 250.0);
    let stepped = centre(presented(&rt, "tab-2")).0;
    assert!((stepped - (centre(c).0 - 220.0)).abs() < 1.0, "c stepped aside one dragged width on the spring: {stepped} vs {}", centre(c).0 - 220.0);
    let pose = rt.presented_pose("tab-1").expect("lifted pose");
    let line = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("tab-active-line") && !e.exiting).expect("the shared underline").rect;
    assert!((line[0] + line[2] / 2.0 - lifted).abs() < 0.5, "the underline follows the lifted tab not the stale slot: {line:?}");
    let line_drawn = rt.presented("tab-active-line").expect("the line is visible above the lifted face").0;
    assert_eq!(line_drawn[3], 2.0, "the pressed tab never hides its 2px active underline");
    assert!(pose.scale() > 1.01, "the lifted tab is 1.02x (got {})", pose.scale());
    assert!(!pose.shadows().is_empty(), "the lifted tab carries the float shadow");

    rt.pointer_up(x + 250.0, y);
    settle(&mut rt, 6);
    assert!(rt.state.tab_controls.drag.is_none(), "the drop ends the drag");
    assert_eq!(order(&rt), ["fake:a", "fake:c", "fake:b", "fake:d"], "b lands after c");
    assert_eq!(saved_order(&rt), order(&rt), "the new order is saved per device");
    assert_eq!(crate::tab_state::canonical(rt.state.session.as_ref().unwrap()), "fake:a", "the drag's release is not a click on b");
    assert_eq!(rt.state.tab_lifecycle.state.tabs[rt.state.active_tab].session_id.as_deref(), Some("fake:a"), "the shown tab stays shown");
}

#[test]
fn a_gradual_drag_release_is_not_a_click_either() {
    // A pointer that travels in steps (a real hand, the scripted-drag runner) must end the same
    // way a jumped one does: the drop reorders, and no activation follows the release.
    let mut rt = runtime(false);
    let b = rect(&rt, "tab-1");
    let (x, y) = centre(b);
    rt.pointer_down(x, y);
    for step in 1..=10 {
        rt.pointer_move(x + step as f32 * 25.0, y);
        rt.frame(1.0 / 60.0);
    }
    rt.pointer_up(x + 250.0, y);
    settle(&mut rt, 6);
    assert_eq!(order(&rt), ["fake:a", "fake:c", "fake:b", "fake:d"], "the gradual drag still drops at c");
    assert_eq!(crate::tab_state::canonical(rt.state.session.as_ref().unwrap()), "fake:a", "its release activates nothing");
    // Past the trailing-click window (100 ms), the next real click activates as usual.
    settle(&mut rt, 18);
    rt.click("tab-3");
    settle(&mut rt, 4);
    assert_eq!(crate::tab_state::canonical(rt.state.session.as_ref().unwrap()), "fake:d", "a genuine click after the drag still lands");
}

#[test]
fn a_slow_travel_drag_release_is_not_a_click_either() {
    let mut rt = runtime(false);
    let b = rect(&rt, "tab-1");
    let (x, y) = centre(b);
    rt.pointer_down(x, y);
    for step in 1..=25 {
        rt.pointer_move(x + step as f32 * 10.0, y);
        rt.frame(1.0 / 60.0);
    }
    rt.pointer_up(x + 250.0, y);
    settle(&mut rt, 6);
    assert_eq!(order(&rt), ["fake:a", "fake:c", "fake:b", "fake:d"]);
    assert_eq!(crate::tab_state::canonical(rt.state.session.as_ref().unwrap()), "fake:a", "a slow release activates nothing");
}

#[test]
fn a_short_press_is_a_click_not_a_drag() {
    let mut rt = runtime(false);
    let c = rect(&rt, "tab-2");
    let (x, y) = centre(c);
    rt.pointer_down(x, y);
    rt.pointer_move(x + 3.0, y);
    rt.frame(1.0 / 60.0);
    assert!(rt.state.tab_controls.drag.as_ref().is_none_or(|d| !d.active), "3 px never lifts");
    rt.pointer_up(x + 3.0, y);
    settle(&mut rt, 4);
    assert_eq!(order(&rt), ["fake:a", "fake:b", "fake:c", "fake:d"], "a click reorders nothing");
    assert_eq!(crate::tab_state::canonical(rt.state.session.as_ref().unwrap()), "fake:c", "the click activates c");
}

#[test]
fn escape_cancels_a_drag_without_saving() {
    let mut rt = runtime(false);
    let before = saved_order(&rt);
    let b = rect(&rt, "tab-1");
    let (x, y) = centre(b);
    rt.pointer_down(x, y);
    rt.pointer_move(x + 250.0, y);
    rt.frame(1.0 / 60.0);
    assert!(rt.state.tab_controls.drag.as_ref().is_some_and(|d| d.active), "dragging before Escape");
    rt.key(KeyEvent { key: Key::Escape, mods: Mods::default() });
    settle(&mut rt, 2);
    assert!(rt.state.tab_controls.drag.is_none(), "Escape releases the lift");
    rt.pointer_up(x + 250.0, y);
    settle(&mut rt, 4);
    assert_eq!(order(&rt), ["fake:a", "fake:b", "fake:c", "fake:d"], "a cancelled drag keeps the order");
    assert_eq!(saved_order(&rt), before, "a cancelled drag saves nothing");
    assert!((presented(&rt, "tab-1")[0] - b[0]).abs() < 1.0, "the tab returns to its slot");
}

#[test]
fn a_press_on_the_close_button_never_starts_a_drag() {
    let mut rt = runtime(false);
    let close = rect(&rt, "tab-close-1");
    let (x, y) = centre(close);
    rt.pointer_down(x, y);
    rt.pointer_move(x + 250.0, y);
    rt.frame(1.0 / 60.0);
    assert!(rt.state.tab_controls.drag.is_none(), "a press on the ✕ is the button's, never a drag's");
    rt.pointer_up(x + 250.0, y);
    settle(&mut rt, 4);
    assert_eq!(order(&rt), ["fake:a", "fake:b", "fake:c", "fake:d"], "nothing reordered");
    // And a plain click on it still closes its tab.
    rt.click("tab-close-1");
    settle(&mut rt, 4);
    assert_eq!(order(&rt), ["fake:a", "fake:c", "fake:d"], "the click closes b");
}

#[test]
fn a_drag_never_crosses_the_pinned_line() {
    let mut rt = runtime(false);
    rt.update(|s, _tx| {
        s.tab_lifecycle.pin(0);
        s.sync_tab_projection();
    });
    settle(&mut rt, 4);
    assert_eq!(rt.state.tab_lifecycle.state.tabs[0].pinned, Some(true));
    // The pinned tab itself: its group is itself alone, so the clamped travel is 0.
    let a = rect(&rt, "tab-0");
    let (x, y) = centre(a);
    rt.pointer_down(x, y);
    rt.pointer_move(x + 250.0, y);
    rt.frame(1.0 / 60.0);
    let drag = rt.state.tab_controls.drag.clone().expect("drag state");
    assert_eq!(drag.dx, 0.0, "a lone pinned tab cannot travel: {drag:?}");
    rt.pointer_up(x + 250.0, y);
    settle(&mut rt, 4);
    assert_eq!(order(&rt), ["fake:a", "fake:b", "fake:c", "fake:d"], "the pinned tab stays first");
    // The first unpinned tab dragged left stops at the line too.
    let b = rect(&rt, "tab-1");
    let (x, y) = centre(b);
    rt.pointer_down(x, y);
    rt.pointer_move(x - 250.0, y);
    rt.frame(1.0 / 60.0);
    let drag = rt.state.tab_controls.drag.clone().expect("drag state");
    assert_eq!(drag.dx, 0.0, "the first unpinned tab cannot cross into the pins: {drag:?}");
    assert_eq!(drag.finish(), None);
    rt.pointer_up(x - 250.0, y);
    settle(&mut rt, 4);
    assert_eq!(order(&rt), ["fake:a", "fake:b", "fake:c", "fake:d"]);
}

#[test]
fn reduced_motion_lands_the_step_aside_and_drop_at_once() {
    let mut rt = runtime(true);
    let b = rect(&rt, "tab-1");
    let c = rect(&rt, "tab-2");
    let (x, y) = centre(b);
    rt.pointer_down(x, y);
    rt.pointer_move(x + 250.0, y);
    rt.frame(1.0 / 60.0);
    let stepped = centre(presented(&rt, "tab-2")).0;
    assert!((stepped - (centre(c).0 - 220.0)).abs() < 0.5, "reduced motion steps aside at once: {stepped} vs {}", centre(c).0 - 220.0);
    let lifted = centre(presented(&rt, "tab-1")).0;
    assert!((lifted - (centre(b).0 + 250.0)).abs() < 0.5, "reduced motion follows the pointer without springing: {lifted}");
    rt.pointer_up(x + 250.0, y);
    rt.frame(1.0 / 60.0);
    assert_eq!(order(&rt), ["fake:a", "fake:c", "fake:b", "fake:d"], "the drop still lands");
    let landed = centre(presented(&rt, "tab-2")).0;
    assert!((landed - centre(c).0).abs() < 0.5, "reduced motion drops without a glide: {landed} vs {}", centre(c).0);
}
