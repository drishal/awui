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
fn the_pill_that_names_the_branch_grows_into_the_git_panel_and_shrinks_back() {
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    crate::island_ui::scene_clean(&mut s, false);
    let mut rt = Runtime::new(s, crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
    rt.poll = None;
    let mut t = 100.0;
    for _ in 0..90 { tick(&mut rt, &mut t); }
    let foot = |r: [f32; 4]| r[1] + r[3];
    let (pill, dock) = (rect(&rt, "island"), rect(&rt, "dock"));
    rt.click("island-pill");
    let mut heights = Vec::new();
    for _ in 0..90 {
        tick(&mut rt, &mut t);
        let now = rect(&rt, "island");
        assert!((foot(now) - foot(pill)).abs() < 1.0, "it grows from its foot: {pill:?} {now:?}");
        assert_eq!(rect(&rt, "dock"), dock, "the dock never moves for it");
        heights.push(now[3]);
    }
    let tall = *heights.last().unwrap();
    assert!(tall > 260.0 && heights.iter().filter(|h| **h > pill[3] + 4.0 && **h < tall - 4.0).count() > 5, "over many frames: {heights:?}");
    assert!(drawn(&rt, "git-panel-body") && !drawn(&rt, "git-room") && !drawn(&rt, "sheet-shell") && !rt.state.git_ui.open, "in the island, with no window over it");
    rt.key(rune::KeyEvent { key: rune::Key::Escape, mods: Default::default() });
    for _ in 0..90 {
        tick(&mut rt, &mut t);
        let now = rect(&rt, "island");
        assert!((foot(now) - foot(pill)).abs() < 1.0 && now[3] > pill[3] - 4.0, "it goes back down to its foot and no smaller: {now:?}");
    }
    assert!(!rt.state.island.open && !drawn(&rt, "git-panel-body"));
    assert!(rect(&rt, "island")[3] < pill[3] + 6.0);
}

#[test]
fn the_git_section_stays_below_the_header_in_a_short_window() {
    for height in [560.0, 800.0] {
        let rt = runtime(Some(Section::Git), (1280.0, height));
        let island = rect(&rt, "island");
        assert!(island[1] >= 43.0, "{height}: {island:?}");
    }
}

#[test]
fn reduced_motion_opens_and_shuts_the_git_section_at_once() {
    let mut rt = runtime(None, (1280.0, 800.0));
    rt.poll = None;
    rt.set_system_reduced_motion(true);
    rt.update(|s, _| s.reduced = true);
    rt.frame(FRAME);
    let mut t = 100.0;
    let shut = rect(&rt, "island")[3];
    rt.update(|s, _| s.island.open_at(Section::Git));
    for _ in 0..3 { tick(&mut rt, &mut t); }
    assert!(rect(&rt, "island")[3] > 300.0);
    rt.key(rune::KeyEvent { key: rune::Key::Escape, mods: Default::default() });
    for _ in 0..3 { tick(&mut rt, &mut t); }
    assert!((rect(&rt, "island")[3] - shut).abs() < 6.0, "{:?}", rect(&rt, "island"));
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
    // Under Live Island there is always the context to say, so this is the Automatic island's.
    rt.update(|s, _| { s.status_place = awui_api::StatusPlace::Auto; s.island.dirty = true; });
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
    rt.update(|s, _| { crate::island_ui::scene(s, None); s.status_place = awui_api::StatusPlace::Auto; s.island.dirty = true; });
    heights.clear();
    for _ in 0..40 { tick(&mut rt, &mut t); heights.push(rect(&rt, "dock")[3]); }
    assert!(drawn(&rt, "island") && (heights.last().unwrap() - full).abs() < 0.5);
    assert!(heights.iter().filter(|h| **h < full - 1.0 && **h > shut + 1.0).count() > 5, "{heights:?}");
}

#[test]
fn live_island_stands_in_for_the_active_work_panel() {
    let mut rt = runtime(None, (1280.0, 800.0));
    rt.update(|s, _| { crate::island_ui::scene_panel(s, Section::Activity); s.island.dirty = true; });
    settle(&mut rt);
    assert!(!drawn(&rt, "head-tool-context") && !drawn(&rt, "context-dock-slot"), "neither the panel nor its button");
    for id in ["agents", "sideChats", "races", "opinions", "review"] {
        assert!(drawn(&rt, &format!("ctx-{id}-head")), "{id} is in Activity");
    }
    assert!(!drawn(&rt, "ctx-tasks-head"), "the island's own Delegated lists those");
    let (island, head) = (rect(&rt, "island"), rect(&rt, "ctx-sideChats-head"));
    // The hover face stands 4 px in and its words 12, as the island's own rows do.
    assert_eq!((head[0] - island[0], island[0] + island[2] - head[0] - head[2]), (4.0, 4.0), "{island:?} {head:?}");

    rt.update(|s, _| s.open_context());
    settle(&mut rt);
    assert!(!rt.state.island.open, "the panel's shortcut shuts an open island");
    rt.update(|s, _| s.open_context());
    settle(&mut rt);
    assert!(rt.state.island.open && drawn(&rt, "island-section-Context") && !rt.state.ctx_open && !rt.state.ctx_sheet, "and opens it at Context");
}

#[test]
fn the_usage_report_unfolds_inside_the_island() {
    let mut rt = runtime(None, (1280.0, 800.0));
    rt.update(|s, _| { crate::island_ui::scene_panel(s, Section::Context); s.island.dirty = true; });
    settle(&mut rt);
    assert!(drawn(&rt, "island-usage-head") && !drawn(&rt, "island-usage-report"), "one row until it is pressed");
    let (folded, head) = (rect(&rt, "island"), rect(&rt, "island-usage-head"));
    assert_eq!((head[0] - folded[0], folded[0] + folded[2] - head[0] - head[2]), (4.0, 4.0));

    rt.click("island-usage-head");
    let (mut t, mut heights) = (100.0, vec![]);
    for _ in 0..60 { tick(&mut rt, &mut t); heights.push(rect(&rt, "island")[3]); }
    let open = *heights.last().unwrap();
    assert!(open > folded[3] + 150.0 && drawn(&rt, "island-usage-report"), "{} {open}", folded[3]);
    assert!(heights.iter().filter(|h| **h > folded[3] + 2.0 && **h < open - 2.0).count() > 5, "it grows rather than cuts: {heights:?}");
    assert!((rect(&rt, "island")[1] + open - folded[1] - folded[3]).abs() < 1.0, "from its foot");

    rt.click("island-usage-head");
    settle(&mut rt);
    assert!((rect(&rt, "island")[3] - folded[3]).abs() < 0.5 && !drawn(&rt, "island-usage-report"));

    rt.click("island-usage-head");
    settle(&mut rt);
    rt.update(|s, _| { s.open_context(); s.open_context(); });
    settle(&mut rt);
    assert!(!rt.state.island.report, "and it is a row again the next time it opens");
}

#[test]
fn the_active_work_panel_comes_back_as_it_was_when_live_island_is_put_away() {
    use awui_api::StatusPlace::{Auto, Composer};
    let mut rt = runtime(None, (1280.0, 800.0));
    rt.update(|s, _| { s.place_status(Auto); if !s.ctx_open { s.open_context(); } });
    settle(&mut rt);
    assert!(rt.state.ctx_open && drawn(&rt, "head-tool-context"));
    rt.update(|s, _| s.place_status(Composer));
    settle(&mut rt);
    assert!(!rt.state.ctx_open && !drawn(&rt, "head-tool-context"));
    rt.update(|s, _| s.place_status(Auto));
    settle(&mut rt);
    assert!(rt.state.ctx_open && drawn(&rt, "head-tool-context"), "its open wish was kept");
}

#[test]
fn a_finished_job_leaves_the_pill_once_looked_at_and_by_itself_after_its_moment() {
    let mut rt = runtime(None, (1280.0, 800.0));
    rt.poll = None;
    let look = |rt: &mut Runtime<State>, t: f64| { rt.update(move |s, tx| { crate::island_ui::poll(s, t, tx); }); rt.frame(FRAME); };
    // A chat at rest whose one job ended this long ago.
    let ended = |rt: &mut Runtime<State>, ago: f64| rt.update(move |s, _| {
        let now = s.wall_now();
        let mut record = crate::composer_ui::todos_record(false);
        let items = record["items"].as_array_mut().unwrap();
        items.retain(|item| item["id"] != "call-todos");
        for item in items.iter_mut().filter(|item| item["id"] == "call-bash") {
            item["jobs"] = serde_json::json!([{"id": "bg_1", "kind": "shell", "status": "done", "label": "nix build", "startedAt": now - 60_000.0, "endedAt": now - ago}]);
        }
        s.load_record(&record.to_string());
        s.queued.clear();
        if let Some(session) = &mut s.session { session.value["delegated"] = serde_json::json!([]); }
        s.status_place = awui_api::StatusPlace::Composer;
        s.island = Default::default();
        s.island.dirty = true;
    });
    let named = |rt: &Runtime<State>| label(rt, "island-pill").contains("nix build");
    ended(&mut rt, 1000.0);
    look(&mut rt, 100.0);
    assert!(named(&rt), "{}", label(&rt, "island-pill"));
    rt.click("island-pill");
    look(&mut rt, 101.0);
    assert!(rt.state.island.open && named(&rt), "it stays named while it is looked at");
    rt.click("island-pill");
    look(&mut rt, 102.0);
    look(&mut rt, 102.1);
    assert!(!named(&rt), "{}", label(&rt, "island-pill"));
    // Never looked at, it goes with its moment, though nothing else in the chat changes.
    ended(&mut rt, awui_view::jobs::FINISHED_SHOWN_MS - 2000.0);
    look(&mut rt, 200.0);
    assert!(named(&rt));
    std::thread::sleep(std::time::Duration::from_millis(2050));
    let said = rt.state.island.said().to_string();
    look(&mut rt, 200.4);
    assert_ne!(rt.state.island.said(), said, "the poll saw it go, unasked");
    assert!(!named(&rt));
}
