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
    y: f32,
    w: f32,
    h: f32,
    opacity: f32,
    inert: bool,
}

/// One frame of `key`: its presented rect and opacity, and whether the kit holds it inert.
fn sample_one(rt: &Runtime<State>, key: &str) -> Option<Sample> {
    let (rect, opacity) = rt.presented(key)?;
    let inert = rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key)).map_or(false, |e| e.inert);
    Some(Sample { x: rect[0], y: rect[1], w: rect[2], h: rect[3], opacity, inert })
}

fn pointer_click(rt: &mut Runtime<State>, x: f32, y: f32) {
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1.0 / 60.0);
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

// ---------------------------------------------------------------------------
// Row 61: menus and dialogs stay mounted through their exit, inert while they
// go, so a click on a departing popover or dialog hits nothing.

/// The shared close: retained through several frames, fading and inert throughout,
/// gone once the exit settles. Returns the exit samples.
fn assert_retained_exit(rt: &mut Runtime<State>, key: &str, what: &str) -> Vec<Option<Sample>> {
    let samples = sample(rt, key, 24);
    let present: Vec<Sample> = samples.iter().filter_map(|s| *s).collect();
    assert!(present.len() >= 4, "{what}: stays mounted through its exit: {samples:?}");
    assert!(present.iter().all(|s| s.inert), "{what}: inert while leaving, so no click can hit it: {present:?}");
    assert!(present[0].opacity < 0.99, "{what}: the exit fades from the first frame: {present:?}");
    assert!(present.windows(2).all(|p| p[1].opacity <= p[0].opacity + 0.01), "{what}: the exit only fades: {present:?}");
    assert!(samples.iter().any(|s| s.is_none()), "{what}: gone once the exit settles: {samples:?}");
    samples
}

#[test]
fn a_dialog_stays_mounted_through_its_exit_and_cannot_be_clicked_out_of_it() {
    let mut rt = runtime(false, 1280.0, 800.0);
    rt.update(|s, _| s.side_question.turn = Some(1));
    rt.frame(0.0);
    let opened = sample(&mut rt, "side-question-room", 30);
    settle(&mut rt, 10);
    let settled = sample_one(&rt, "side-question-room").expect("dialog settled open");
    let opens: Vec<Sample> = opened.iter().filter_map(|s| *s).collect();
    assert!(opens.len() >= 10, "the dialog is presented through its entrance: {opens:?}");
    assert!(opens[0].opacity < 0.5, "the dialog rises in faded, not cut in: {opens:?}");
    assert!(opens[0].w < settled.w - 3.0, "the dialog pops in from its anchor scale: {opens:?} settled w {}", settled.w);
    assert!((opens[opens.len() - 1].opacity - 1.0).abs() < 0.01, "the dialog settles whole: {opens:?}");

    rt.click("side-question-close");
    // A pointer click on the departing close button, mid-exit, must land nowhere.
    let exiting = sample(&mut rt, "side-question-room", 3);
    assert!(exiting.iter().all(|s| s.is_some_and(|s| s.inert)), "the dialog is inert while leaving: {exiting:?}");
    let (cx, cy) = (896.0, 322.0);
    pointer_click(&mut rt, cx, cy);
    assert!(rt.state.side_question.turn.is_none(), "the mid-exit click did not reopen or strand the dialog");
    let rest = sample(&mut rt, "side-question-room", 20);
    let present: Vec<Option<Sample>> = exiting.into_iter().chain(rest).collect();
    assert!(present.iter().filter(|s| s.is_some()).count() >= 6, "the dialog stays through its exit despite the click: {present:?}");
    assert!(present.iter().any(|s| s.is_none()), "the dialog is gone once its exit settles: {present:?}");
    assert!(rt.presented("side-question-scrim").is_none(), "the scrim leaves with the dialog");
}

#[test]
fn a_menu_stays_mounted_through_its_exit_and_cannot_be_clicked_out_of_it() {
    let mut rt = runtime(false, 1280.0, 800.0);
    rt.click("head-tool-menu");
    let opened = sample(&mut rt, "more-menu", 30);
    settle(&mut rt, 10);
    let opens: Vec<Sample> = opened.iter().filter_map(|s| *s).collect();
    assert!(opens.len() >= 8, "the menu is presented through its pop-in: {opens:?}");
    assert!(opens[0].opacity < 0.8, "the menu pops in faded, not cut in: {opens:?}");
    assert!(opens[0].w < opens[opens.len() - 1].w - 2.0, "the menu pops from its anchor scale: {opens:?}");

    rt.click("head-tool-menu");
    let exiting = sample(&mut rt, "more-menu", 3);
    assert!(exiting.iter().all(|s| s.is_some_and(|s| s.inert)), "the menu is inert while leaving: {exiting:?}");
    if let Some((rect, _)) = rt.presented("more-settings") {
        pointer_click(&mut rt, rect[0] + rect[2] / 2.0, rect[1] + rect[3] / 2.0);
    }
    assert!(!rt.state.settings.open, "the mid-exit click on a departing row opened nothing");
    let rest = sample(&mut rt, "more-menu", 20);
    let present: Vec<Option<Sample>> = exiting.into_iter().chain(rest).collect();
    assert!(present.iter().any(|s| s.is_none()), "the menu is gone once its exit settles: {present:?}");
}

#[test]
fn the_settings_dialog_stays_mounted_through_its_exit() {
    let mut rt = runtime(false, 1280.0, 800.0);
    rt.update(|s, _| s.open_settings());
    rt.frame(0.0);
    let opened = sample(&mut rt, "settings-room", 30);
    settle(&mut rt, 10);
    let opens: Vec<Sample> = opened.iter().filter_map(|s| *s).collect();
    assert!(opens.len() >= 10, "settings is presented through its entrance: {opens:?}");
    assert!(opens[0].opacity < 0.5, "settings rises in faded, not cut in: {opens:?}");
    rt.click("settings-close");
    assert_retained_exit(&mut rt, "settings-room", "settings close");
    assert!(!rt.state.settings.open, "the close button shut settings");
}

#[test]
fn the_agent_transcript_sheet_slides_in_and_stays_through_its_exit() {
    let mut rt = runtime(false, 1280.0, 800.0);
    rt.update(|s, _| {
        s.agent_panel = Some(crate::agent_transcript_ui::Panel {
            chat_id: "fake:a".into(), tool_id: "call-1".into(), run_id: "r1".into(),
            title: "scout".into(), agent: "scout".into(), model: None,
            status: awui_view::subagent_words::RunStatus::Done,
            facts: Vec::new(), turns: Vec::new(), error: None, loading: false, fetched_at: 0.0,
        });
    });
    rt.frame(0.0);
    let opened = sample(&mut rt, "run-panel-sheet", 34);
    settle(&mut rt, 10);
    let settled = settled_x(&rt, "run-panel-sheet");
    assert_slide_in(&opened, settled, "agent sheet open");
    rt.click("run-panel-close");
    // Under a removed scrim parent the kit retains the sheet's fade and inertness
    // (its presented rect does not travel, as with a shell dialog's scale exit);
    // the slide-in above is the sheet's travelled leg.
    assert_retained_exit(&mut rt, "run-panel-sheet", "agent sheet close");
    assert!(rt.state.agent_panel.is_none(), "the close button shut the sheet");
}

fn presented_h(rt: &Runtime<State>, key: &str) -> Option<f32> {
    rt.presented(key).map(|(rect, _)| rect[3])
}

fn sample_h(rt: &mut Runtime<State>, key: &str, frames: usize) -> Vec<f32> {
    (0..frames).map(|_| {
        rt.frame(1.0 / 60.0);
        presented_h(rt, key).unwrap_or(0.0)
    }).collect()
}

/// Between `lo` and `hi` strictly, not at either settled end.
fn intermediates_between(samples: &[f32], lo: f32, hi: f32) -> usize {
    samples.iter().filter(|h| **h > lo + 3.0 && **h < hi - 3.0).count()
}

#[test]
fn a_context_card_folds_with_height_growth_both_ways() {
    let mut rt = runtime(false, 1280.0, 800.0);
    rt.click("expand-context");
    settle(&mut rt, 40);
    let open_h = presented_h(&rt, "ctx-usage").expect("usage card drawn");
    assert!(presented_h(&rt, "ctx-usage-body").is_some_and(|h| h > 10.0), "usage starts open");
    // Close: the card glides shut through intermediate heights, body retained meanwhile.
    rt.click("ctx-usage-head");
    let closing = sample_h(&mut rt, "ctx-usage", 40);
    settle(&mut rt, 20);
    let shut_h = presented_h(&rt, "ctx-usage").expect("folded card still drawn");
    assert!(intermediates_between(&closing, shut_h, open_h) >= 4, "the card glides shut, no snap: {closing:?} open {open_h} shut {shut_h}");
    assert!((presented_h(&rt, "ctx-usage-body").unwrap_or(-1.0)).abs() < 1.0, "the shut body settles at zero height");
    // Open again on the spring.
    rt.click("ctx-usage-head");
    let opening = sample_h(&mut rt, "ctx-usage", 40);
    settle(&mut rt, 20);
    let reopened_h = presented_h(&rt, "ctx-usage").expect("reopened card drawn");
    assert!((reopened_h - open_h).abs() < 1.5, "the card reopens to its settled height: {reopened_h} vs {open_h}");
    assert!(intermediates_between(&opening, shut_h, open_h) >= 4, "the card grows open through intermediates: {opening:?}");
}

fn side_record() -> serde_json::Value {
    json!({
        "items": [
            {"kind":"user","id":"u1","text":"delegate","at":1796703001000_u64},
            {"kind":"tool","id":"call-1","name":"read","category":"read","args":"{\"path\":\"README.md\"}","status":"done","output":"done output","truncated":false,"summary":"Read README.md","paths":[],"at":1796703001100_u64,"endedAt":1796703002300_u64},
            {"kind":"assistant","id":"a1","text":"Echo","streaming":false,"at":1796703002400_u64},
        ],
        "pending": [], "status": "idle", "title": "beside",
    })
}

#[test]
fn the_side_tool_and_process_folds_glide_with_retained_bodies() {
    let mut rt = runtime(false, 1280.0, 800.0);
    rt.update(|s, _| {
        s.side.record(&side_record());
        s.side.open = true;
        let process_id = s.side.turns[0].process.as_ref().map(|p| p.id.clone());
        let tool_id = s.side.turns[0].process.as_ref().and_then(|p| p.tools().next().map(|c| c.id.clone()));
        if let Some(id) = process_id { s.side.process_open.insert(id); }
        if let Some(id) = tool_id { s.side.tool_open.insert(id); }
    });
    settle(&mut rt, 40);
    assert!(matches!(rt.state.side.open, true), "the side pane is open");
    let tool_open_h = presented_h(&rt, "side-tool-0").expect("the side tool card is drawn");
    assert!(presented_h(&rt, "side-tool-details").is_some_and(|h| h > 5.0), "the tool details start open: {:?}", presented_h(&rt, "side-tool-details"));

    // Close the tool details through its header chevron: height glides, body retained.
    rt.click("side-tool-chevron");
    settle(&mut rt, 2);
    let closing = sample_h(&mut rt, "side-tool-0", 40);
    settle(&mut rt, 20);
    let tool_shut_h = presented_h(&rt, "side-tool-0").expect("folded tool card still drawn");
    assert!(tool_shut_h < tool_open_h - 10.0, "the tool card folded shut: {tool_shut_h} vs open {tool_open_h}");
    assert!(intermediates_between(&closing, tool_shut_h, tool_open_h) >= 3, "the tool details glide shut, no snap: {closing:?}");

    // Close the whole process fold the same way.
    let steps_open_h = presented_h(&rt, "side-process-steps").unwrap_or(0.0);
    assert!(steps_open_h > 5.0, "the process steps start open: {steps_open_h}");
    rt.click("side-process-chevron");
    settle(&mut rt, 2);
    let closing_steps = sample_h(&mut rt, "side-process-steps", 40);
    settle(&mut rt, 20);
    let steps_shut_h = presented_h(&rt, "side-process-steps").unwrap_or(-1.0);
    assert!(steps_shut_h.abs() < 1.0, "the shut steps settle at zero height: {steps_shut_h}");
    assert!(intermediates_between(&closing_steps, 0.0, steps_open_h) >= 3, "the process steps glide shut: {closing_steps:?}");
}

#[test]
fn reduced_motion_lands_a_dialog_at_once() {
    let mut rt = runtime(true, 1280.0, 800.0);
    rt.update(|s, _| s.side_question.turn = Some(1));
    rt.frame(0.0);
    let opened = sample(&mut rt, "side-question-room", 4);
    settle(&mut rt, 10);
    let settled = sample_one(&rt, "side-question-room").expect("dialog settled open");
    assert!(opened.iter().all(|s| s.is_some_and(|s| (s.w - settled.w).abs() < 1.0 && (s.x - settled.x).abs() < 1.0)),
        "no travelling frame under reduced motion (dialog in): {opened:?}");
    rt.click("side-question-close");
    let gone = sample(&mut rt, "side-question-room", 16);
    assert!(gone.iter().filter_map(|s| *s).all(|s| (s.w - settled.w).abs() < 1.0), "the dialog does not shrink away under reduced motion: {gone:?}");
    assert!(gone[15].is_none(), "the dialog is gone within frames under reduced motion: {gone:?}");
}
