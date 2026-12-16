//! Pane open/close motion (ledger row 60; the web's `usePane`/`pane-in`/`pane-out`): a pane
//! beside the chat lands 16 px out from its edge on the open spring and leaves the same way
//! quick and never sprung, retained through its exit and inert while it goes. Positions and
//! opacities are sampled frame by frame through real clicks; reduced motion lands at once.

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

fn runtime(reduced: bool, width: f32, height: f32) -> Runtime<State> {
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
    settle(&mut rt, 40);
    rt
}

fn settle(rt: &mut Runtime<State>, frames: usize) {
    for _ in 0..frames {
        rt.frame(1.0 / 60.0);
    }
}

#[derive(Clone, Copy, Debug)]
struct Sample {
    x: f32,
    opacity: f32,
    inert: bool,
}

/// One frame of `key`: its presented left edge and opacity, and whether the kit holds it inert.
fn sample_one(rt: &Runtime<State>, key: &str) -> Option<Sample> {
    let (rect, opacity) = rt.presented(key)?;
    let inert = rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key)).map_or(false, |e| e.inert);
    Some(Sample { x: rect[0], opacity, inert })
}

fn sample(rt: &mut Runtime<State>, key: &str, frames: usize) -> Vec<Option<Sample>> {
    (0..frames).map(|_| {
        rt.frame(1.0 / 60.0);
        sample_one(rt, key)
    }).collect()
}

fn settled_x(rt: &Runtime<State>, key: &str) -> f32 {
    rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key) && !e.exiting).map(|e| e.rect[0])
        .unwrap_or_else(|| panic!("missing element {key}"))
}

/// The open leg: the first frame is still out at the edge, the pane passes through
/// intermediate edges, overshoots a little past its slot on the spring, and settles there.
fn assert_slide_in(samples: &[Option<Sample>], settled: f32, what: &str) {
    let xs: Vec<f32> = samples.iter().filter_map(|s| s.map(|s| s.x)).collect();
    assert!(xs.len() >= 10, "{what}: the pane is presented through its entrance: {xs:?}");
    assert!(xs[0] > settled + 6.0, "{what}: the first frame still travels in from the edge: {xs:?} settled {settled}");
    let between = xs.iter().filter(|x| **x > settled + 2.0 && **x < settled + 14.0).count();
    assert!(between >= 4, "{what}: the pane passes through intermediate edges, not a cut: {xs:?}");
    let min = xs.iter().copied().fold(f32::INFINITY, f32::min);
    assert!(min < settled - 0.3, "{what}: the spring overshoots a little past the slot: min {min} settled {settled}: {xs:?}");
    assert!((xs[xs.len() - 1] - settled).abs() < 1.0, "{what}: the pane settles in its slot: {xs:?} settled {settled}");
    assert!(samples.iter().take(4).all(|s| s.is_some_and(|s| s.opacity < 0.98)), "{what}: the entrance starts faded: {samples:?}");
}

/// The close leg: retained for several frames, travelling back out and fading, inert the
/// whole way, then gone. A pointer click on the departing pane lands nowhere.
fn assert_slide_out(rt: &mut Runtime<State>, key: &str, settled: f32, what: &str) {
    let samples = sample(rt, key, 24);
    let present: Vec<Sample> = samples.iter().filter_map(|s| *s).collect();
    assert!(present.len() >= 4, "{what}: the pane stays mounted through its exit: {samples:?}");
    assert!(present[0].opacity < 0.99, "{what}: the exit fades from the first frame: {present:?}");
    assert!(present.iter().all(|s| s.inert), "{what}: the departing pane is inert, so no click can hit it: {present:?}");
    assert!(present[0].x > settled + 1.0, "{what}: the exit travels back out from the first frame: {present:?} settled {settled}");
    assert!(present[present.len() - 1].x > present[0].x + 3.0, "{what}: the exit keeps travelling out: {present:?}");
    assert!(present.iter().all(|s| s.opacity < 1.0), "{what}: the exit only fades: {present:?}");
    assert!(samples.iter().any(|s| s.is_none()), "{what}: the pane is gone once its exit settles: {samples:?}");
}

#[test]
fn the_context_pane_slides_in_from_its_edge_and_out_again() {
    let mut rt = runtime(false, 1280.0, 800.0);
    rt.click("expand-context");
    let opened = sample(&mut rt, "context-panel", 34);
    settle(&mut rt, 10);
    assert!(rt.state.ctx_open, "the rail button opened the context panel");
    let settled = settled_x(&rt, "context-panel");
    assert_slide_in(&opened, settled, "context open");
    rt.click("collapse-context");
    assert_slide_out(&mut rt, "context-panel", settled, "context close");
    assert!(!rt.state.ctx_open, "the collapse button shut the context panel");
}

#[test]
fn the_work_slot_pane_slides_in_from_its_edge_and_out_again() {
    let mut rt = runtime(false, 1280.0, 800.0);
    rt.click("head-tool-terminal");
    let opened = sample(&mut rt, "file-slot", 34);
    settle(&mut rt, 10);
    assert!(matches!(rt.state.file_open, Some(crate::FileOpen::Terminal)), "the header button opened the terminal pane");
    let settled = settled_x(&rt, "file-slot");
    assert_slide_in(&opened, settled, "terminal open");
    rt.click("close-terminal");
    assert_slide_out(&mut rt, "file-slot", settled, "terminal close");
    assert!(rt.state.file_open.is_none(), "the close button shut the work slot");
}

#[test]
fn reduced_motion_lands_the_panes_at_once() {
    let mut rt = runtime(true, 1280.0, 800.0);
    rt.click("expand-context");
    let opened = sample(&mut rt, "context-panel", 6);
    settle(&mut rt, 10);
    let settled = settled_x(&rt, "context-panel");
    assert!(opened.iter().all(|s| s.is_some_and(|s| (s.x - settled).abs() < 1.0)), "no travelling frame under reduced motion (context in): {opened:?}");
    rt.click("head-tool-terminal");
    let term = sample(&mut rt, "file-slot", 6);
    settle(&mut rt, 10);
    let term_x = settled_x(&rt, "file-slot");
    assert!(term.iter().all(|s| s.is_some_and(|s| (s.x - term_x).abs() < 1.0)), "no travelling frame under reduced motion (terminal in): {term:?}");
    rt.click("close-terminal");
    // Reduced motion turns the travel off (the kit's gate shortens the fade itself, as it
    // does for every exit): the slot never leaves its settled edge and is gone within a
    // few frames, never sliding out.
    let gone = sample(&mut rt, "file-slot", 16);
    assert!(gone.iter().filter_map(|s| *s).all(|s| (s.x - term_x).abs() < 0.5), "no travelling frame under reduced motion (terminal out): {gone:?}");
    assert!(gone.iter().take(4).any(|s| s.is_none()) || gone[15].is_none(), "the pane is gone within frames under reduced motion: {gone:?}");
}
