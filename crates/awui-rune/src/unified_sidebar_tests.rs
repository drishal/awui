//! Runtime proof for the unified inbox. Fixtures keep the classic-path assertions in the shared tests file.


use super::*;
fn prepare(s: &mut State) {
    s.prefs.set_flag("unifiedNavigation", true);
    s.start.busy = false;
    s.start.pending = None;
    s.working = false;
    s.turns.clear();
    s.session = None;
    s.tab_lifecycle = Default::default();
    s.tab_rows.clear();
    s.opening = None;
    s.apply_listing(&s.sessions.clone());
    unified_sidebar::refresh_places(s, 1.0);
}

fn session(id: &str, kind: &str) -> awui_view::session_groups::ProjectSession {
    let mut session = awui_view::session_groups::ProjectSession {
        id: id.into(), harness_id: "fake".into(), workspace_id: "alpha".into(), title: format!("{kind} session {id}"), inbox: Some(true),
        updated_at: Some("2026-12-13T12:00:00Z".into()), ..Default::default()
    };
    match kind {
        "working" => session.status = Some(awui_client::ChatStatus::Running),
        "needs" => session.asking = Some(true),
        "done" => session.settled = Some(true),
        "snoozed" => session.snoozed_until = Some(9_999_999_999_999),
        _ => {}
    }
    session
}

fn state() -> State {
    let mut s = State::new();
    s.prefs = prefs::Prefs::memory();
    s.sessions.sessions = vec![session("demo-0", "pinned"), session("demo-1", "needs"), session("demo-2", "working"), session("demo-3", "done"), session("demo-4", "idle"), session("demo-5", "snoozed")];
    s.sessions.sessions[0].pinned = Some(true);
    s.harnesses = vec![harness_fixture(true, "fake", "Fake"), harness_fixture(true, "awui", "Awui")];
    s.prefs.set_flag("unifiedNavigation", true);
    prepare(&mut s);
    s.session = None;
    s.tab_lifecycle = Default::default();
    s.working = false;
    s.turns.clear();
    s.apply_listing(&s.sessions.clone());
    unified_sidebar::refresh_places(&mut s, 1.0);
    assert!(s.prefs.flag("unifiedNavigation"), "fixture set the web preference");
    s
}

fn shown(s: &State) -> Vec<String> {
    sidebar_ui::unified_items(s).into_iter().filter_map(|item| match item {
        sidebar_ui::UnifiedItem::Session(row) => Some(s.rows[row].title.clone()),
        _ => None,
    }).collect()
}

fn completed(s: &State) -> Vec<String> {
    let ids = unified_sidebar::sections(s).done.into_iter().map(|session| session.id).collect::<std::collections::HashSet<_>>();
    sidebar_ui::unified_items(s).into_iter().filter_map(|item| match item {
        sidebar_ui::UnifiedItem::Session(row) if ids.contains(&s.rows[row].id) => Some(s.rows[row].title.clone()),
        _ => None,
    }).collect()
}

fn runtime(s: State) -> rune::Runtime<State> {
    let mut rt = rune::Runtime::new(s, crate::view, (1280.0, 900.0), rune::Env::new(true, 1.0));
    rt.state.prefs.set_flag("unifiedNavigation", true);
    rt
}

fn heads(s: &State) -> Vec<String> {
    sidebar_ui::unified_items(s).into_iter().filter_map(|item| match item {
        sidebar_ui::UnifiedItem::Head(name, count) => Some(format!("{name} ({count})")),
        _ => None,
    }).collect()
}

fn path(label: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!("awui-rune-unified-{label}-{}", std::process::id())).join("prefs.json")
}

#[test]
fn each_header_uses_enter_and_space_and_the_folds_survive_a_rebuilt_state() {
    let pref_file = path("/fold-input");
    let mut s = state();
    s.prefs = prefs::Prefs::at(pref_file.clone());
    let mut rt = rune::Runtime::new(s, crate::view, (1280.0, 1000.0), rune::Env::new(true, 1.0));
    rt.state.prefs.set_flag("unifiedNavigation", true);
    rt.frame(0.0);
    assert_eq!(heads(&rt.state), ["Pinned (1)", "Needs you (1)", "Working (1)", "Done (1)", "Idle (1)", "Snoozed (1)"], "running={:?} session={:?} full={:?} places={:?}", unified_sidebar::sections(&rt.state).working.iter().map(|s| &s.id).collect::<Vec<_>>(), rt.state.session.as_ref().map(|session| (&session.chat_id, session.value.get("status"))), rt.state.sessions.sessions.iter().map(|s| (&s.id, &s.status, &s.asking, &s.settled, &s.pinned, &s.snoozed_until)).collect::<Vec<_>>(), rt.state.nav.unified_places);
    for (pref, name) in sidebar_ui::UNIFIED_FOLD_KEYS {
        assert_eq!(unified_sidebar::sections(&rt.state).working.len(), 1, "selector keeps the running session: {:#?}", rt.state.sessions.sessions.iter().map(|s| (&s.id, &s.status, &s.asking, &s.settled)).collect::<Vec<_>>());
        let before = sidebar_ui::section_open(&rt.state, pref);
        let count = heads(&rt.state).iter().find(|head| head.starts_with(&format!("{name} ("))).and_then(|head| head.strip_prefix(&format!("{name} ("))).and_then(|head| head.strip_suffix(')')).unwrap_or("0").to_string();
        let label = format!("{name}, {count} sessions");
        rt.update(|_, tx| tx.scroll_into_view_in("sessions-list", format!("uhead-{name}")));
        rt.frame(0.1);
        assert!(unified_sidebar::enabled(&rt.state), "unified mode stays on: old={:?}, new={:?}", rt.state.prefs.value("unifiedSessions"), rt.state.prefs.value("unifiedNavigation"));
        let mounted = rt.elements();
        assert!(mounted.iter().any(|element| element.key.as_deref() == Some(format!("uhead-{name}").as_str()) && element.role == "button" && element.label.as_deref() == Some(label.as_str())), "mounted header: {:#?}", mounted.iter().filter(|element| element.key.as_deref().is_some_and(|key| key.contains("uhead") || key.starts_with("session"))).map(|element| (element.key.clone(), element.role, element.label.as_deref())).collect::<Vec<_>>());
        rt.focus_by_role("button", &label);
        rt.key(KeyEvent { key: Key::Enter, mods: rune::Mods::default() });
        rt.frame(1.0 / 60.0);
        assert_eq!(sidebar_ui::section_open(&rt.state, pref), !before, "{name}: Enter toggles its own fold");
        rt.update(|_, tx| tx.scroll_into_view_in("sessions-list", format!("uhead-{name}")));
        rt.frame(0.2);
        rt.focus_by_role("button", &label);
        rt.key(KeyEvent { key: Key::Text(" ".into()), mods: rune::Mods::default() });
        rt.frame(2.0 / 60.0);
        assert_eq!(sidebar_ui::section_open(&rt.state, pref), before, "{name}: Space toggles it back");
        rt.click_by_role("button", &label);
        rt.frame(0.3);
        assert_eq!(sidebar_ui::section_open(&rt.state, pref), !before, "{name}: pointer toggles it");
        let reopened = prefs::Prefs::at(pref_file.clone());
        assert_eq!(reopened.value(pref).as_bool(), Some(!before), "{name}: its key is written separately");
        let mut rebuilt = state();
        rebuilt.prefs = reopened;
        unified_sidebar::projects_from_prefs(&mut rebuilt);
        assert_eq!(sidebar_ui::section_open(&rebuilt, pref), !before, "{name}: default comes from the restored preference");
    }
    let _ = std::fs::remove_dir_all(pref_file.parent().unwrap_or(std::path::Path::new("/tmp")));
}

#[test]
fn grouped_rows_include_done_and_paginated_done_uses_the_web_page_size() {
    let mut s = State::new();
    s.prefs = prefs::Prefs::memory();
    s.sessions.sessions = (0..33).map(|i| awui_view::session_groups::ProjectSession {
        id: format!("done-{i}"), harness_id: "fake".into(), workspace_id: if i % 2 == 0 { "alpha".into() } else { "beta".into() },
        title: format!("Done {i}"), inbox: Some(true), settled: Some(true), updated_at: Some("2026-12-13T12:00:00Z".into()), ..Default::default()
    }).collect();
    s.sessions.sessions.insert(0, session("alpha-idle", "idle"));
    prepare(&mut s);
    assert_eq!(s.done_limit, 12);
    s.prefs.set_flag("inboxGrouped", true);
    assert!(sidebar_ui::unified_items(&s).iter().any(|item| matches!(item, sidebar_ui::UnifiedItem::Project(_, _))));
    assert_eq!(completed(&s).len(), 33, "Done lives in its project in grouped mode");
    assert_eq!(shown(&s).len(), 34, "both Done and the independent Idle row remain visible");
    s.prefs.set_flag("inboxGrouped", false);
    s.prefs.set_flag("inboxDoneOpen", true);
    let mut rt = rune::Runtime::new(s, crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
    rt.frame(0.0);
    assert_eq!(completed(&rt.state).len(), 12);
    assert!(rt.elements().iter().filter(|e| e.text.as_deref() == Some("Done 0") || e.text.as_deref() == Some("Done 1")).count() >= 2, "first Done row titles visible: {:#?}", rt.elements().iter().filter_map(|e| e.text.clone()).filter(|text| text.starts_with("Done ")).collect::<Vec<_>>());
    assert!(rt.elements().iter().filter(|e| e.text.as_deref().is_some_and(|text| text.starts_with("Done "))).count() >= 12, "all twelve Done rows are drawn, not only a count");
    assert!(sidebar_ui::unified_items(&rt.state).iter().any(|item| matches!(item, sidebar_ui::UnifiedItem::DoneMore(20))));
    rt.update(|_, tx| tx.scroll_into_view_in("sessions-list", "unified-done-more".to_string()));
    rt.frame(0.1);
    rt.click("unified-done-more");
    rt.frame(0.2);
    assert_eq!(rt.state.done_limit, 32);
    assert_eq!(completed(&rt.state).len(), 32);
    rt.update(|s, _| { s.done_limit = 12; unified_sidebar::fold(s, "inboxDoneOpen"); });
    rt.frame(0.3);
    assert!(completed(&rt.state).is_empty(), "Done shuts independently");
    assert_eq!(shown(&rt.state), ["idle session alpha-idle"], "Idle stays mounted");
    rt.click_by_role("button", "Done, 12 sessions");
    rt.frame(0.4);
    rt.frame(0.45);
    assert_eq!(completed(&rt.state).len(), 12, "opening Done restores its first page");
}
#[test]
fn a_single_folded_project_persists_as_a_web_compatible_array() {
    let pref_file = path("one-project");
    let mut s = state();
    s.prefs = prefs::Prefs::at(pref_file.clone());
    s.prefs.set_flag("unifiedNavigation", true);
    s.prefs.set_flag("inboxGrouped", true);
    let mut rt = runtime(s);
    rt.frame(0.0);
    rt.update(|_, tx| tx.scroll_into_view_in("sessions-list", "uproject-alpha".to_string()));
    rt.frame(0.1);
    rt.click("uproject-alpha");
    assert_eq!(rt.state.prefs.value("inboxFolded"), &serde_json::json!(["alpha"]));
    let mut rebuilt = state();
    rebuilt.prefs = prefs::Prefs::at(pref_file.clone());
    unified_sidebar::projects_from_prefs(&mut rebuilt);
    prepare(&mut rebuilt);
    assert_eq!(rebuilt.nav.project_folds, std::collections::HashSet::from(["alpha".into()]));
    assert!(!shown(&rebuilt).contains(&"idle session demo-4".into()), "restored fold hides its row");
    let _ = std::fs::remove_file(pref_file);
}

#[test]
fn external_marks_move_immediately_even_during_row_hover() {
    let mut s = state();
    s.nav.unified_hover_since = Some(1.0);
    s.sessions.sessions[4].settled = Some(true);
    s.apply_listing(&s.sessions.clone());
    unified_sidebar::refresh_places(&mut s, 1.1);
    assert!(heads(&s).contains(&"Done (2)".into()));
    assert!(!heads(&s).iter().any(|head| head.starts_with("Idle (")), "moving the sole Idle row removes its head: {:?}", heads(&s));
    assert!(s.nav.unified_places.iter().any(|(id, place)| id == "demo-4" && place == "done"));
}


#[test]
fn a_snooze_that_ends_places_its_row_without_a_new_listing() {
    let mut s = state();
    s.sessions.sessions[5].snoozed_until = Some((wall_ms() + 80.0) as _);
    unified_sidebar::refresh_places(&mut s, 1.0);
    assert!(!s.nav.unified_places.iter().any(|(id, _)| id == "demo-5"));
    std::thread::sleep(std::time::Duration::from_millis(120));
    unified_sidebar::refresh_places(&mut s, 1.1);
    assert!(s.nav.unified_places.iter().any(|(id, place)| id == "demo-5" && place == "idle"));
}

#[test]
fn an_unchanged_listing_is_read_once_however_often_it_is_polled() {
    let walks = || crate::unified_sidebar::SIGNATURE_WALKS.with(|walks| walks.get());
    let mut s = state();
    unified_sidebar::refresh_places(&mut s, 1.0);
    let before = walks();
    for i in 0..200 { unified_sidebar::refresh_places(&mut s, 1.0 + f64::from(i) / 160.0); }
    assert_eq!(walks(), before, "typing and a running spinner poll without reading every chat again");
    let id = s.sessions.sessions[4].id.clone();
    s.sessions.sessions[4].status = Some(awui_client::ChatStatus::Running);
    unified_sidebar::refresh_places(&mut s, 3.0);
    assert_eq!(walks(), before + 1, "a change to one chat is read");
    assert!(s.nav.unified_places.iter().any(|(row, place)| *row == id && place == "working"), "and its row moves: {:?}", s.nav.unified_places);
}

#[test]
fn unified_listing_rebuild_keeps_done_rows_outside_the_classic_quick_filter() {
    let mut s = state();
    s.prefs.set_flag("inboxGrouped", false);
    s.prefs.set_flag("inboxDoneOpen", true);
    s.nav.quick = Some(awui_view::sidebar_filter::QuickFilter::Running);
    s.sessions.sessions.push(session("hop-on-a-bike", "done"));
    s.apply_listing(&s.sessions.clone());
    prepare(&mut s);
    assert!(s.rows.iter().any(|row| row.id == "hop-on-a-bike" && row.state == crate::feed::RowState::Done));
    assert!(completed(&s).contains(&"done session hop-on-a-bike".into()));
    let mut rt = runtime(s);
    rt.frame(0.0);
    assert!(rt.elements().iter().any(|element| element.text.as_deref() == Some("done session hop-on-a-bike")), "a Done row outside the classic quick filter actually draws");
}
#[test]
fn options_select_and_return_to_classic_and_team_has_a_back_button() {
    let mut s = state();
    s.sessions.sessions.first_mut().unwrap().bot = Some("atlas".into());
    prepare(&mut s);
    let mut rt = runtime(s);
    rt.frame(0.0);
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("unified-inbox-head")), "Sessions header is mounted");
    rt.click_by_role("button", "Session list options");
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("inbox-group") && e.role == "menuitem"));
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("inbox-refresh") && e.role == "menuitem"));
    rt.click("inbox-group");
    assert!(rt.state.prefs.flag("inboxGrouped"));
    rt.update(|s, _| { crate::session_nav::items(s); });
    rt.frame(0.1);
    rt.click_by_role("button", "Session list options");
    rt.click("inbox-select");
    assert!(rt.state.nav.selecting);
    rt.click_by_role("button", "Team");
    assert!(rt.state.team.sidebar);
    rt.frame(0.1);
    rt.click_by_role("button", "Back to sessions");
    assert!(!rt.state.team.sidebar);
    rt.update(|s, _| { s.nav.selecting = false; s.nav.unified_options = true; });
    rt.frame(0.1);
    rt.click("inbox-classic");
    assert!(!unified_sidebar::enabled(&rt.state));
}

#[test]
fn browse_filters_and_results_change_through_the_real_control() {
    let mut s = state();
    s.nav.browse = true;
    s.nav.mode = crate::session_nav::SearchMode::Titles;
    s.nav.results = crate::session_nav::titles(&s);
    s.nav.hits = vec![];
    let mut rt = runtime(s);
    for _ in 0..4 { rt.frame(1.0 / 60.0); }
    assert!(!rt.elements().iter().any(|e| e.text.as_deref() == Some("0 sessions, newest first")), "Browse status does not report an empty listing as matches");
    assert!(rt.elements().iter().any(|e| e.label.as_deref() == Some("Any harness")));
    let initial = rt.state.nav.results.len();
    rt.click_by_role("button", "Any harness");
    for _ in 0..3 { rt.frame(0.0); }
    let fake = harness_fixture(true, "fake", "Fake");
    assert_eq!(fake.display_name, "Fake");
    rt.click_by_role("menuitem", "Fake");
    for _ in 0..4 { rt.frame(0.0); }
    assert_eq!(rt.state.nav.filters.harness_id.as_deref(), Some("fake"));
    assert!(rt.state.nav.results.len() <= initial);
    assert!(rt.elements().iter().any(|e| e.label.as_deref() == Some("Fake")));
    rt.click_by_role("button", "Fake");
    for _ in 0..3 { rt.frame(0.0); }
    assert!(rt.state.nav.browse_filter.is_some(), "second activation opens the harness menu");
    rt.update(|_, tx| tx.focus("browse-fake", true));
    rt.key(KeyEvent { key: Key::Escape, mods: rune::Mods::default() });
    for _ in 0..4 { rt.frame(0.0); }
    assert!(rt.state.nav.browse_filter.is_none());
    let heading = rt.elements().into_iter().find(|el| el.key.as_deref() == Some("browse-room")).expect("dialog bounds");
    assert!((heading.rect[2] - 820.0).abs() < 0.5, "the dialog uses the browser's 820 px cap");
    assert!(rt.elements().iter().any(|e| e.text.as_deref().is_some_and(|text| text.contains('·'))), "session meta is real, not invented");
}

#[test]
fn purpose_built_empty_state_leads_back_to_session_browse() {
    let mut s = state();
    s.sessions.sessions.clear();
    s.rows.clear();
    unified_sidebar::refresh_places(&mut s, 1.0);
    let mut rt = runtime(s);
    rt.frame(0.0);
    assert!(rt.elements().iter().any(|e| e.text.as_deref() == Some("No active sessions")));
    rt.click_by_role("button", "Search sessions");
    assert!(rt.state.nav.browse);
}

#[test]
fn a_row_glides_from_idle_to_working_and_reduced_motion_swaps_in_place() {
    for reduced in [false, true] {
        let mut s = state();
        s.reduced = reduced;
        let mut rt = runtime(s);
        if reduced { rt.set_system_reduced_motion(true); }
        rt.frame(0.0);
        let before = rt.elements().iter().find(|element| element.label.as_deref().is_some_and(|label| label.starts_with("idle session demo-4"))).map(|element| element.rect).expect("idle row is mounted by accessible name");
        rt.update(move |s, tx| {
            s.sessions.sessions[4].status = Some(awui_client::ChatStatus::Running);
            unified_sidebar::refresh_places(s, 1.0);
            tx.animated();
        });
        rt.frame(1.0 / 60.0);
        let after = rt.presented("session-demo-4").map(|(rect, _)| rect).expect("moving row by session id");
        let actual = rt.elements().iter().find(|element| element.label.as_deref().is_some_and(|label| label.starts_with("idle session demo-4"))).map(|element| element.rect[1]).expect("row keeps its identity under Working");
        if reduced {
            assert_eq!(after[1], actual, "reduced motion draws at the destination immediately");
        } else {
            assert!((after[1] - before[1]).abs() < 9.0, "the spring starts at the old row: {before:?} -> {after:?}");
            assert!(actual < before[1], "the new category is above Idle");
        }
        assert!(after[1] < before[1], "the row moves to Working");
        rt.settle_all();
        let landed = rt.presented("session-demo-4").map(|(rect, _)| rect).unwrap();
        assert_eq!(landed[1], actual, "the spring lands at its Working layout position");
    }
}

#[test]
fn unified_options_and_header_follow_hover_keeping_a_live_hit_target() {
    let mut rt = runtime(state());
    for _ in 0..4 { rt.frame(1.0 / 60.0); }
    let trigger = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("unified-options")).expect("live options trigger");
    assert_eq!((trigger.rect[2], trigger.rect[3]), (24.0, 24.0));
    rt.pointer_move(0.0, 0.0);
    for _ in 0..4 { rt.frame(1.0 / 60.0); }
    let hidden = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("options-glyph")).expect("hint glyph");
    assert_eq!(hidden.opacity, 0.0, "at rest only the options glyph is transparent, not its target");
    let point = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("unified-options")).map(|e| (e.rect[0] + e.rect[2] / 2.0, e.rect[1] + e.rect[3] / 2.0)).unwrap();
    rt.pointer_move(point.0, point.1);
    for _ in 0..10 { rt.frame(1.0 / 60.0); }
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("options-glyph") && e.opacity > 0.0));
    rt.click_by_role("button", "Session list options");
    let menu = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("unified-options-menu")).expect("list options menu");
    assert!((menu.rect[2] - 196.0).abs() < 0.5);
    rt.key(KeyEvent { key: Key::Escape, mods: rune::Mods::default() });
    rt.update(|_, tx| tx.focus("unified-options", true));
    for _ in 0..5 { rt.frame(1.0 / 60.0); }
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("options-glyph") && e.opacity > 0.0), "keyboard focus also shows the options glyph");
}

#[test]
fn browse_search_stays_inside_a_390_window() {
    let mut s = state();
    s.nav.browse = true;
    s.nav.mode = crate::session_nav::SearchMode::Messages;
    s.nav.text = rune::TextEdit::new("sidebar");
    s.nav.results = s.sessions.sessions.clone();
    let mut rt = rune::Runtime::new(s, crate::view, (390.0, 844.0), rune::Env::new(true, 1.0));
    for _ in 0..8 { rt.frame(1.0 / 60.0); }
    let room = rt.elements().into_iter().find(|el| el.key.as_deref() == Some("browse-room")).expect("dialog bounds");
    for kind in ["titles", "messages", "harness", "project", "state", "age"] {
        let key = if matches!(kind, "titles" | "messages") { format!("browse-{kind}") } else { format!("browse-filter-{kind}") };
        let control = rt.elements().into_iter().find(|el| el.key.as_deref() == Some(key.as_str())).unwrap_or_else(|| panic!("{kind}"));
        assert!(control.rect[0] >= room.rect[0] && control.rect[0] + control.rect[2] <= room.rect[0] + room.rect[2] + 0.5, "{kind} clips: {control:?} room {room:?}");
    }
}


/// One unified sidebar rebuild walks the session list once: the header's count and the list's
/// rows share the same `sections` pass. Before, `head_tools` and `projected_items` each called
/// `sections()`, double the walk and clone of every session on every rebuild.
#[test]
fn one_sidebar_rebuild_computes_the_sections_once() {
    let s = state();
    let mut rt = rune::Runtime::new(s, crate::view, (1280.0, 900.0), rune::Env::new(true, 1.0));
    for _ in 0..3 { rt.frame(0.0); }
    // A settled rebuild: mark the view dirty and frame it, counting the sections passes the build makes.
    rt.update(|_, _| {});
    unified_sidebar::SECTIONS_CALLS.with(|calls| calls.set(0));
    rt.frame(0.0);
    assert_eq!(unified_sidebar::SECTIONS_CALLS.with(|calls| calls.get()), 1, "one rebuild computes sections once");
    // And every listed session is still drawn: the single pass feeds both the count and the rows.
    let els = rt.elements();
    let rows = els.iter().filter(|e| e.key.as_deref().is_some_and(|k| k.starts_with("session-"))).count();
    assert!(rows >= 2, "{rows} sessions drawn: {:?}", els.iter().filter_map(|e| e.key.clone()).filter(|k| k.contains("session")).collect::<Vec<_>>());
    assert!(els.iter().any(|e| e.key.as_deref() == Some("unified-inbox-head")));
}

/// A pressed section's rows unfurl on the spring and roll up on the web's shut, inside what the list shows, and the head
/// below rides the edge.
#[test]
fn a_pressed_section_unfurls_and_rolls_up_under_its_head() {
    let mut s = state();
    for i in 0..40 { s.sessions.sessions.push(session(&format!("bulk-{i}"), "idle")); }
    for i in 0..3 { s.sessions.sessions.push(session(&format!("fin-{i}"), "done")); }
    prepare(&mut s);
    let mut rt = crate::fold_give::stepped(rune::Runtime::new(s, crate::view, (1280.0, 900.0), rune::Env::new(true, 1.0)));
    const FRAME: f64 = 1.0 / 60.0;
    for _ in 0..60 { rt.frame(FRAME); }
    let rect = |rt: &rune::Runtime<State>, key: &str| rt.presented(key).map(|(r, _)| r);
    let list = rect(&rt, "sessions-list").unwrap();
    let floor = list[1] + list[3];
    let run = |rt: &mut rune::Runtime<State>, head: &str, below: &str, frames: usize| -> Vec<f32> {
        rt.click(head);
        (0..frames).map(|_| {
            rt.frame(FRAME);
            let top = rect(rt, head).map(|r| r[1] + r[3]).unwrap();
            rect(rt, below).map_or(floor - top, |r| r[1] - top)
        }).collect()
    };
    // Done (four rows, so its whole height is in view): the Idle head below it follows the edge, past the rows and back.
    let whole = 4.0 * sidebar_ui::row_height(&rt.state);
    let open = run(&mut rt, "uhead-Done", "uhead-Idle", 40);
    assert!(open.iter().filter(|h| **h > 1.0 && **h < whole - 1.0).count() >= 3, "it grows over frames: {open:?}");
    assert!(open.iter().any(|h| *h > whole + 2.0), "it bounces past its rows: {open:?}");
    assert!((open.last().unwrap() - whole).abs() < 0.5, "it lands on them: {open:?}");
    let shut = run(&mut rt, "uhead-Done", "uhead-Idle", 40);
    assert!(shut.iter().all(|h| *h < whole), "no space of the leaving rows is held under it: {shut:?}");
    assert!(shut.iter().filter(|h| **h > 1.0 && **h < whole - 1.0).count() >= 5, "it rolls up over frames: {shut:?}");
    assert!(shut.last().unwrap().abs() < 0.5, "it lands under its head: {shut:?}");
    assert!(shown(&rt.state).iter().all(|title| !title.contains("fin-")), "its rows are gone");
    // Idle is far taller than the list: its edge starts and ends at the list's floor, not out of sight below it.
    let edge = |rt: &rune::Runtime<State>| rect(rt, "inbox-fold-inboxIdleOpen").map(|r| r[1] + r[3]);
    rt.click("uhead-Idle");
    rt.frame(FRAME);
    let first = edge(&rt).expect("the shutting body");
    assert!(first <= floor + 1.0, "it shuts from the edge in view: {first} past {floor}");
    for _ in 0..40 { rt.frame(FRAME); }
    assert!(edge(&rt).is_none());
    rt.click("uhead-Idle");
    let grown = (0..12).filter_map(|_| { rt.frame(FRAME); edge(&rt) }).filter(|y| *y < floor - 1.0).count();
    assert!(grown >= 4, "it opens over frames inside the view: {grown}");
    for _ in 0..40 { rt.frame(FRAME); }
    assert!(edge(&rt).is_none(), "the ordinary list stands again");
    assert!(rect(&rt, "session-bulk-0").is_some());
}

#[test]
fn a_pressed_section_lands_at_once_under_reduced_motion() {
    let mut s = state();
    s.reduced = true;
    let mut rt = crate::fold_give::stepped(runtime(s));
    rt.frame(0.0);
    rt.click("uhead-Done");
    rt.frame(1.0 / 60.0);
    assert!(!rt.state.gives.active(), "nothing drives it");
    assert!(shown(&rt.state).iter().any(|title| title.contains("demo-3")));
}
