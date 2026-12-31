//! Classic sidebar and harness-identity Runtime checks. Loopback fixtures are
//! deliberately isolated; no real server or harness session is touched.
use std::collections::BTreeMap;
use super::*;
use crate::session_nav;

#[test]
fn bootstrap_identity_reaches_every_surface_before_settings_opens() {
    let mut s = State::new();
    let fake_b = harness_fixture(true, "fake-b", "Fake B");
    assert!(s.receive_start(start_ui::StartReply::Bootstrap(Ok((vec![fake_b], None, BTreeMap::new())))));
    assert_eq!(s.harnesses.first().map(|h| h.display_name.as_str()), Some("Fake B"));
    assert_eq!(s.start.harnesses.iter().map(|h| h.display_name.as_str()).collect::<Vec<_>>(), ["Fake B"]);
    let mut rt = rune::Runtime::new(s, crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
    rt.update(|s, _| s.nav.harness_menu = true);
    rt.frame(0.0);
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("sidebar-harness-menu") && e.role == "listbox"));
}

#[test]
fn the_real_harness_menu_names_checks_and_refuses_unavailable_agents() {
    let mut s = State::new();
    let mut unavailable = harness_fixture(false, "fake-b", "Fake B");
    unavailable.version = Some("recorded 1.0".into());
    unavailable.reason = Some("not running".into());
    let mut available = harness_fixture(true, "fake", "Fake");
    available.version = Some("1.2.3".into());
    s.harnesses = vec![available, unavailable];
    s.nav.harness = "fake".into();
    let mut rt = rune::Runtime::new(s, crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
    rt.frame(0.0);
    rt.click_by_role("button", "Harness: Fake");
    assert!(!rt.state.settings.open);
    let elements = rt.elements();
    // Each agent wears its own logo, in the switcher and in the menu (a custom one the web's fallback glyph).
    for key in ["agent-mark", "harness-option-mark-fake", "harness-option-mark-fake-b"] {
        assert!(elements.iter().any(|e| e.key.as_deref().is_some_and(|k| k == key || k == format!("{key}-fallback"))), "{key} is drawn");
    }
    let blocked = elements.iter().find(|e| e.key.as_deref() == Some("harness-option-fake-b")).expect("Fake B option");
    assert!(blocked.disabled, "unavailable harnesses cannot be picked");
    assert_eq!(blocked.description.as_deref(), Some("not running"));
    assert!(elements.iter().any(|e| e.key.as_deref() == Some("harness-option-fake") && e.item_selected));
    assert!(elements.iter().any(|e| e.text.as_deref() == Some("1.2.3")));
    rt.key(rune::KeyEvent { key: rune::Key::Escape, mods: rune::Mods::default() });
    rt.frame(0.0);
    assert!(!rt.state.nav.harness_menu);
}


#[test]
fn actual_classic_scene_keeps_project_descriptions() {
    let mut s = State::new();
    crate::scene_session_nav(&mut s,"recent");
    let mut rt = rune::Runtime::new(s,crate::view,(1280.0,800.0),rune::Env::new(true,1.0));
    for _ in 0..3 { rt.frame(1.0/60.0); }
    let visible: Vec<_> = rt.elements().into_iter().filter_map(|element|element.text).collect();
    for name in ["routines timer", "effort slider", "SSE replay", "guest links", "sidebar filter", "board rooms"] {
        assert!(visible.iter().any(|text|text==name),"the classic scene draws every project caption: {visible:?}");
    }
    assert_eq!(rt.state.rows[0].subtitle,"SSE replay");
}

#[test]
fn every_classic_session_keeps_its_project_and_status_subline() {
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    s.sidebar_pref = Some(true);
    s.player.no_stream = true;
    s.nav.harness = "fake".into();
    s.sessions.workspaces = vec![awui_client::Workspace { id:"ws".into(), path:"/workspace/webui".into(), name:"webui".into(), direnv:None }];
    s.sessions.sessions = vec![
        awui_view::session_groups::ProjectSession { id:"review".into(), harness_id:"fake".into(), workspace_id:"ws".into(), title:"Review this change".into(), agent_status:Some(awui_view::session_groups::AgentStatusLine { state:awui_view::session_groups::AgentStatusState::Review, comment:"ready to merge".into(), at:1 }), ..Default::default() },
        // Never worked in here: the unified inbox omits it, but classic Recent still lists it.
        awui_view::session_groups::ProjectSession { id:"older".into(), harness_id:"fake".into(), workspace_id:"ws".into(), title:"Review the parser".into(), updated_at:Some("2026-12-13T09:00:00Z".into()), ..Default::default() },
    ];
    s.apply_listing(&s.sessions.clone());
    for view in [awui_view::sidebar_view::SidebarView::Recent, awui_view::sidebar_view::SidebarView::Projects] {
        s.nav.view = view;
        s.nav.quick = None;
        s.nav.query = rune::TextEdit::new("");
        let rows = session_nav::items(&s).into_iter().filter_map(|item| match item { session_nav::ListItem::Session(index) => Some(&s.rows[index]), _ => None }).collect::<Vec<_>>();
        assert!(rows.iter().any(|row| row.subtitle == "ready to merge · webui"), "{view:?}: agent status and project are the row's description");
        assert!(rows.iter().filter(|row| row.id == "older").all(|row| row.subtitle == "webui"), "{view:?}: a non-inbox session keeps its project");
    }
    s.nav.view = awui_view::sidebar_view::SidebarView::Recent;
    let mut rt = rune::Runtime::new(s, crate::view, (1280.0,800.0), rune::Env::new(true,1.0));
    rt.frame(0.0);
    let texts: Vec<String> = rt.elements().into_iter().filter_map(|el| el.text).collect();
    assert!(texts.iter().any(|text| text == "ready to merge · webui"), "the real classic list draws the complete subline: {texts:?}");
    assert!(texts.iter().any(|text| text == "webui"), "the non-inbox row draws its project too: {texts:?}");
}

#[test]
fn inline_query_narrows_classic_rows_and_escape_restores_them() {
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    s.sidebar_pref = Some(true);
    s.player.no_stream = true;
    s.sessions.workspaces = vec![awui_client::Workspace { id:"ws".into(), path:"/ws".into(), name:"ws".into(), direnv:None }];
    s.nav.harness = "fake".into();
    s.sessions.sessions = vec![
        awui_view::session_groups::ProjectSession { id:"one".into(), harness_id:"fake".into(), workspace_id:"ws".into(), title:"Keep the query".into(), updated_at:Some("2026-12-13T10:00:00Z".into()), ..Default::default() },
        awui_view::session_groups::ProjectSession { id:"other".into(), harness_id:"fake".into(), workspace_id:"ws".into(), title:"Another row".into(), updated_at:Some("2026-12-13T09:00:00Z".into()), ..Default::default() },
    ];
    s.apply_listing(&s.sessions.clone());
    let mut rt = rune::Runtime::new(s, crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
    rt.frame(1.0 / 60.0);
    rt.click("sidebar-query");
    rt.key(rune::KeyEvent { key:rune::Key::Text("Keep".into()), mods:rune::Mods::default() });
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.nav.query.text, "Keep");
    assert_eq!(session_nav::items(&rt.state).into_iter().filter(|item| matches!(item, session_nav::ListItem::Session(_))).count(), 1);
    assert!(!rt.state.nav.browse);
    assert!(rt.elements().iter().any(|e| e.text.as_deref() == Some("Keep the query")));
    rt.frame(1.0 / 60.0);
    rt.update(|_, tx| tx.focus("sidebar-query", true));
    rt.frame(1.0 / 60.0);
    rt.key(rune::KeyEvent { key:rune::Key::Escape, mods:rune::Mods::default() });
    rt.frame(1.0 / 60.0);
    assert!(rt.state.nav.query.text.is_empty());
    assert!(session_nav::items(&rt.state).into_iter().filter(|item| matches!(item, session_nav::ListItem::Session(_))).count() >= 2);
}

#[test]
fn view_choice_working_fold_and_filter_use_the_web_keys() {
    let dir = std::env::temp_dir().join(format!("awui-classic-{}-{}", std::process::id(), line!()));
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::at(dir.join("prefs.json"));
    s.sessions.sessions = vec![awui_view::session_groups::ProjectSession { id:"working".into(), harness_id:"fake".into(), workspace_id:"ws".into(), title:"Working".into(), status:Some(awui_client::ChatStatus::Running), updated_at:Some("2026-12-13T10:00:00Z".into()), ..Default::default() }];
    s.apply_listing(&s.sessions.clone());
    s.nav.view = awui_view::sidebar_view::SidebarView::Projects;
    s.toggle_fold(2);
    assert!(s.folded[2]);
    let restored = crate::prefs::Prefs::at(dir.join("prefs.json"));
    assert_eq!(restored.value("workingOpen").as_bool(), Some(false));
    s.toggle_fold(2);
    let restored = crate::prefs::Prefs::at(dir.join("prefs.json"));
    assert_eq!(restored.value("workingOpen").as_bool(), Some(true));
    session_nav::choose_view(&mut s, awui_view::sidebar_view::SidebarView::Projects);
    assert_eq!(s.prefs.value("sidebarView").as_str(), Some("projects"));
    session_nav::toggle_quick(&mut s, awui_view::sidebar_filter::QuickFilter::Running);
    assert_eq!(s.prefs.value("sidebarFilter").as_str(), Some("running"));
    assert!(!s.nav.quick.is_none());
    let mut rt = rune::Runtime::new(s, crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
    rt.frame(0.0);
    rt.click_by_role("button", "Clear Running filter");
    assert!(rt.state.nav.quick.is_none());
    assert_eq!(rt.state.prefs.value("sidebarFilter"), &serde_json::Value::Null);
}

#[test]
fn inline_query_enter_opens_search_only_when_the_list_has_no_local_matches() {
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    s.sidebar_pref = Some(true);
    s.player.no_stream = true;
    s.nav.harness = "fake".into();
    s.sessions.workspaces = vec![awui_client::Workspace { id:"ws".into(), path:"/ws".into(), name:"ws".into(), direnv:None }];
    s.sessions.sessions = vec![awui_view::session_groups::ProjectSession { id:"one".into(), harness_id:"fake".into(), workspace_id:"ws".into(), title:"Keep".into(), ..Default::default() }];
    s.apply_listing(&s.sessions.clone());
    session_nav::set_query(&mut s, "Keep".into());
    let mut rt = rune::Runtime::new(s, crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
    rt.frame(1.0 / 60.0);
    rt.update(|_, tx| tx.focus("sidebar-query", true));
    rt.frame(1.0 / 60.0);
    rt.key(rune::KeyEvent { key:rune::Key::Enter, mods:rune::Mods::default() });
    rt.frame(1.0 / 60.0);
    assert!(!rt.state.nav.browse, "a local match stays in the inline list");
    rt.update(|s, _| session_nav::set_query(s, "other".into()));
    rt.update(|_, tx| tx.focus("sidebar-query", true));
    rt.frame(1.0 / 60.0);
    rt.key(rune::KeyEvent { key:rune::Key::Enter, mods:rune::Mods::default() });
    rt.frame(1.0 / 60.0);
    assert!(rt.state.nav.browse, "no local match opens the full session search");
}

#[test]
fn filter_menu_uses_its_funnel_and_the_web_controls() {
    let mut s = State::new();
    s.sidebar_pref = Some(true);
    s.reduced = true;
    let mut rt = rune::Runtime::new(s, crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
    rt.frame(0.0);
    rt.click_by_role("button", "Filters");
    for _ in 0..4 { rt.frame(0.0); }
    let trigger = rt.elements().into_iter().find(|el| el.key.as_deref() == Some("filter")).expect("the funnel trigger");
    let menu = rt.elements().into_iter().find(|el| el.key.as_deref() == Some("filter-menu")).expect("filter menu");
    assert!((menu.rect[0] - trigger.rect[0]).abs() < 0.5, "the popover starts at the funnel, not the view switch");
    assert!((menu.rect[1] - trigger.rect[1] - trigger.rect[3] - 4.0).abs() < 0.5, "the popover starts 4 px under its trigger");
    assert!((menu.rect[2] - 272.0).abs() < 0.5, "desktop width: min(272, sidebar-w - 20, viewport - 24)");
    assert!(rt.elements().iter().all(|el| el.label.as_deref() != Some("Recent")), "desktop hides the duplicate view choices");
    for (view, role) in [("Today", "radio")] {
        let row = rt.elements().into_iter().find(|el| el.label.as_deref().is_some_and(|label| label.starts_with(view)) && el.role == role).unwrap_or_else(|| panic!("{role} {view}"));
        assert!((row.rect[3] - 32.0).abs() < 0.5, "{view} measures 32 px");
    }
    let today = rt.elements().into_iter().find(|el| el.label.as_deref().is_some_and(|label| label.starts_with("Today"))).expect("Today");
    assert_eq!(today.role, "radio", "quick filters are a single-choice radio group");
    assert!(today.focusable, "today stays present when nothing is running");
    let sleeping = rt.elements().into_iter().find(|el| el.label.as_deref().is_some_and(|label| label.starts_with("Sleeping"))).expect("Sleeping");
    assert_eq!(sleeping.role, "checkbox");
}

#[test]
fn title_metrics_and_status_words_follow_the_web_model() {
    assert_eq!(theme::row_title().size, 14.0);
    assert_eq!(theme::row_title().line_px(), 18.0);
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    s.sessions.workspaces = vec![awui_client::Workspace { id:"ws".into(), path:"/ws".into(), name:"ws".into(), direnv:None }];
    s.sessions.sessions = vec![
        awui_view::session_groups::ProjectSession { id:"review".into(), harness_id:"fake".into(), workspace_id:"ws".into(), title:"Review me".into(), agent_status:Some(awui_view::session_groups::AgentStatusLine { state:awui_view::session_groups::AgentStatusState::Review, comment:"ready to merge".into(), at:1 }), ..Default::default() },
        awui_view::session_groups::ProjectSession { id:"blocked".into(), harness_id:"fake".into(), workspace_id:"ws".into(), title:"Blocked".into(), agent_status:Some(awui_view::session_groups::AgentStatusLine { state:awui_view::session_groups::AgentStatusState::Blocked, comment:"waiting on CI".into(), at:1 }), ..Default::default() },
    ];
    let review = inbox::inbox(&s.sessions, crate::wall_ms()).rows.into_iter().find(|r| r.id == "review").expect("review row");
    assert_eq!(review.subtitle, "ready to merge · ws");
    let blocked = inbox::inbox(&s.sessions, crate::wall_ms()).rows.into_iter().find(|r| r.id == "blocked").expect("blocked row");
    assert_eq!(blocked.subtitle, "blocked · waiting on CI · ws");
    assert_eq!(awui_view::session_state::row_state(&review.detail.clone().unwrap(), &awui_view::session_state::RowStateOptions { working:false, show_harness:true, now:Some(crate::wall_ms() as i64), ..Default::default() }).word.unwrap().text, "Review");
    // The drawn row keeps the whole line, the fact before the project, as the web's TagLine does (not the project alone).
    s.rows = vec![review, blocked];
    fn rows(s: &State, _: &mut rune::Cx<State>) -> rune::El { rune::col().w(280.0).child(crate::sidebar_ui::session_row(s, 0, 0)).child(crate::sidebar_ui::session_row(s, 1, 1)) }
    let mut rt = rune::Runtime::new(s, rows, (1280.0, 800.0), rune::Env::new(true, 1.0));
    rt.frame(0.0);
    let texts: Vec<String> = rt.elements().into_iter().filter_map(|e| e.text).collect();
    assert!(texts.iter().any(|t| t == "ready to merge · ws"), "review row's subline: {texts:?}");
    assert!(texts.iter().any(|t| t == "blocked · waiting on CI · ws"), "blocked row's subline");
}

#[test]
fn header_status_covers_snapshot_phases_pending_requests_and_the_stream() {
    let mut s = State::new();
    s.session = Some(crate::session::Session::recorded("http://127.0.0.1:1", "one", serde_json::json!({"chatId":"one","harnessId":"fake-b","status":"compacting","items":[],"pending":[],"capabilities":{},"workspace":{"id":"ws","path":"/ws","name":"ws"}})));
    assert_eq!(s.snapshot_status(), "Compacting");
    for (raw, expected) in [("starting", "Starting"), ("stopping", "Stopping"), ("compacting", "Compacting"), ("error", "Error"), ("disposed", "Closed")] {
        s.session.as_mut().unwrap().value["status"] = serde_json::Value::String(raw.into());
        assert_eq!(s.snapshot_status(), expected);
    }
    s.session.as_mut().unwrap().note = "reconnecting in 2s".into();
    let mut rt = rune::Runtime::new(s, crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
    rt.frame(0.0);
    assert!(rt.elements().iter().any(|e| e.text.as_deref() == Some("Reconnecting")));
}
