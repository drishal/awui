use std::io::{Read, Write};
use super::*;


/// A unified fixture starts with no demo session owning a live reader or a visible run.
pub(crate) fn prepare_standard_fixture(s: &mut State) {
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
fn fixture(chat_id: &str, queue: awui_api::QueueState) -> State {
    fixture_at("http://127.0.0.1:1", chat_id, queue)
}

fn fixture_at(base: &str, chat_id: &str, queue: awui_api::QueueState) -> State {
    let mut s = State::new();
    s.session = Some(session::Session::recorded(base, chat_id, serde_json::json!({
        "chatId":chat_id,"harnessId":"fake","status":"running","title":"live","items":[],"pending":[],
        "queue":queue,"config":{},"capabilities":{"supportsQueueEdit":true,"supportsCompact":true},
        "workspace":{"id":"ws","path":"/workspace/demo","name":"demo"},
        "context":{"window":10000,"tokens":2400,"percent":24},
    })));
    s.apply_session();
    s
}

pub(crate) fn request(socket: &mut std::net::TcpStream) -> String {
    socket.set_read_timeout(Some(std::time::Duration::from_secs(5))).unwrap();
    let mut input = Vec::new();
    let mut chunk = [0u8;8192];
    let end = loop {
        let count = socket.read(&mut chunk).expect("request bytes");
        assert!(count > 0);
        input.extend_from_slice(&chunk[..count]);
        let Some(split) = input.windows(4).position(|window| window == b"\r\n\r\n").map(|at| at+4) else { continue };
        let len = String::from_utf8_lossy(&input[..split]).lines().find_map(|line| line.split_once(':').filter(|(name,_)| name.eq_ignore_ascii_case("content-length")).map(|(_,v)| v.trim().parse::<usize>().unwrap())).unwrap_or(0);
        break split+len;
    };
    while input.len() < end { let count = socket.read(&mut chunk).unwrap(); input.extend_from_slice(&chunk[..count]); }
    String::from_utf8(input[..end].to_vec()).unwrap()
}

fn reply(socket: &mut std::net::TcpStream) {
    socket.write_all(b"HTTP/1.1 202 Accepted\r\nContent-Type: application/json\r\nContent-Length: 17\r\nConnection: close\r\n\r\n{\"accepted\":true}").unwrap();
}

fn _old(socket: &mut std::net::TcpStream, remaining: &[&str]) {
    let body = format!(r#"{{"chatId":"chat","harnessId":"fake","status":"idle","title":"live","items":[],"pending":[],"queue":{{"steering":[],"followUp":{}}},"config":{{}},"capabilities":{{"supportsQueueEdit":true}},"workspace":{{"id":"ws","path":"/tmp/project","name":"demo"}}}}"#,serde_json::to_string(remaining).unwrap());
    socket.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).as_bytes()).unwrap();
}

#[test]
fn a_startup_error_replaces_the_whole_window_with_its_dialog() {
    let mut s = State::new();
    s.startup_error = Some("No awui server found.\n\nStart awui (awui) and reopen this window.".into());
    let mut rt = rune::Runtime::new(s, crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
    rt.frame(0.0);
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("startup-error")), "the error dialog is the window");
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("startup-error-quit")));
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("startup-error-demo")));
}

#[test]
fn unified_categories_match_web_order_and_each_fold_is_persistent() {
    let mut s = State::new();
    let folder = std::env::temp_dir().join(format!("awui-rune-fold-test-{}", std::process::id()));
    s.prefs = crate::prefs::Prefs::at(folder.join("prefs.json"));
    s.sessions.sessions = (0..6).map(|i| awui_view::session_groups::ProjectSession {
        id: format!("fake:{i}"), harness_id: "fake".into(), workspace_id: "w".into(), title: format!("Chat {i}"), inbox: Some(true), updated_at: Some("2026-07-13T12:00:00Z".into()), ..Default::default()
    }).collect();
    for (i, id) in [(1, "asking"), (2, "running"), (3, "settled"), (5, "snoozed")] {
        match id {
            "asking" => s.sessions.sessions[i].asking = Some(true),
            "running" => s.sessions.sessions[i].status = Some(awui_client::ChatStatus::Running),
            "settled" => s.sessions.sessions[i].settled = Some(true),
            _ => s.sessions.sessions[i].snoozed_until = Some(9_999_999_999_999),
        }
    }
    s.sessions.sessions[0].pinned = Some(true);
    prepare_standard_fixture(&mut s);
    let heads = || sidebar_ui::unified_items(&s).into_iter().filter_map(|i| match i { sidebar_ui::UnifiedItem::Head(name, _) => Some(name), _ => None }).collect::<Vec<_>>();
    assert_eq!(heads(), ["Pinned", "Needs you", "Working", "Done", "Idle", "Snoozed"]);
    assert!(!sidebar_ui::section_open(&s, "inboxDoneOpen"));
    assert!(!sidebar_ui::section_open(&s, "inboxSnoozedOpen"));
    for (key, _) in sidebar_ui::UNIFIED_FOLD_KEYS {
        let first = sidebar_ui::section_open(&s, key);
        s.prefs.set_flag(key, !first);
        assert_eq!(sidebar_ui::section_open(&s, key), !first, "{key} toggles from its own saved value");
        let restored = crate::prefs::Prefs::at(folder.join("prefs.json"));
        assert_eq!(restored.value(key).as_bool(), Some(!first), "{key} survives a client restart in its own file");
        s.prefs.set_flag(key, first);
    }
    for (_, name) in sidebar_ui::UNIFIED_FOLD_KEYS {
        let key = sidebar_ui::UNIFIED_FOLD_KEYS.iter().find(|(_, label)| *label == name).map(|(key, _)| *key).expect("every category has a preference key");
        let before = sidebar_ui::section_open(&s, key);
        s.prefs.set_flag(key, !before);
        let shown = sidebar_ui::unified_items(&s);
        let heads = shown.iter().filter_map(|item| match item { sidebar_ui::UnifiedItem::Head(_, count) => Some(count), _ => None }).sum::<usize>();
        assert_eq!(heads, s.rows.len(), "{name} counts every session once whether open or folded");
        if before { assert!(shown.iter().filter_map(|item| match item { sidebar_ui::UnifiedItem::Session(row) => Some(row), _ => None }).count() < s.rows.len(), "{name} folds its own rows without hiding others"); }
        s.prefs.set_flag(key, before);
    }
    let _ = std::fs::remove_dir_all(folder);
}

#[test]
fn sidebar_resize_matches_web_bounds_and_reset() {
    let mut s = State::new();
    s.sidebar_pref = Some(true);
    assert_eq!(ui::sidebar_target(&s, true, 1280.0), 292.0);
    assert_eq!(sidebar_ui::clamp_sidebar_width(1.0, 1280.0), 236.0);
    assert_eq!(sidebar_ui::clamp_sidebar_width(900.0, 1280.0), 560.0);
    s.set_sidebar_width(Some(340.0), true);
    assert_eq!(s.prefs.number("sidebarWidth"), Some(340.0));
    assert_eq!(ui::sidebar_target(&s, true, 1280.0), 340.0);
    s.set_sidebar_width(Some(1_000.0), true);
    assert_eq!(ui::sidebar_target(&s, true, 1280.0), 560.0);
    s.set_sidebar_width(Some(240.0), true);
    assert_eq!(ui::sidebar_target(&s, true, 1280.0), 240.0);
    s.set_sidebar_width(None, true);
    assert_eq!(ui::sidebar_target(&s, true, 1280.0), 292.0);
    assert_eq!(s.prefs.number("sidebarWidth"), None);
    let mut rt = rune::Runtime::new(State::new(), crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
    rt.frame(0.0);
    rt.update(|s, _| s.set_sidebar_width(Some(344.0), true));
    rt.frame(0.0);
    assert_eq!(rt.elements().iter().find(|e| e.key.as_deref() == Some("sidebar-resizer")).map(|e| e.rect[0]), Some(340.0));
}

fn connector_read_case(status: u16, body: serde_json::Value) -> State {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let server = std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        let text = request(&mut socket);
        assert!(text.starts_with("GET /api/mcp/inventory HTTP/1.1\r\n"), "{text}");
        let body = body.to_string();
        write!(socket, "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
    });
    let mut s = fixture_at(&base, "connectors-test", Default::default());
    s.start_mcp_read(awui_client::Client::new(base).unwrap());
    // The fixture serves only this route: the normal settings bootstrap/work/GitHub refresh paths
    // have already run elsewhere, or must not consume its deliberately one-shot connection.
    s.settings_kicked = true;
    let (status, _) = github_ui::sample();
    s.github.status = Some(status);
    s.work_chat = Some("connectors-test".into());
    s.ctx_open = false;
    s.work_at = millis_now();
    let draft = settings_ui::sample_draft();
    s.settings.draft = Some(draft);
    s.settings.reseed();
    let mut tx = rune::Tx::default();
    for step in 0..1000 {
        poll(&mut s, step as f64 / 60.0, &mut tx);
        if s.settings_rx.is_none() && s.mcp_rx.is_none() { break; }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    server.join().unwrap();
    assert!(s.settings_rx.is_none() && s.mcp_rx.is_none(), "the connector reply is applied before its channel completes");
    assert!(s.settings.draft.is_some(), "connector failures cannot discard the ordinary Settings draft");
    assert!(s.settings.load_error.is_none());
    s
}

#[test]
fn connector_read_uses_only_the_filtered_server_inventory() {
    let s = connector_read_case(200, serde_json::json!({
        "scope":"Filtered local HTTP fixture",
        "groups":[{"harnessId":"fake","displayName":"Fixture agent","installed":true,"source":"server fixture","note":null,
                    "servers":[{"name":"docs","transport":"http","target":"127.0.0.1:4783","disabled":false,"awuiOwn":false,
                                "args":["fixture-configuration-excluded"],"env":{"TOKEN":"fixture-configuration-excluded"},"headers":{}}]}],
        "awui":{"harnessId":"awui","displayName":"Awui","installed":false,"source":null,"note":"Not installed on this server.","servers":[]}
    }));
    let inventory = s.settings.mcp.expect("decoded inventory");
    assert_eq!(inventory.groups[0].display_name, "Fixture agent");
    assert_eq!(inventory.groups[0].servers[0].transport, "http");
    assert_eq!(inventory.groups[0].servers[0].target, "127.0.0.1:4783");
    assert_eq!(inventory.awui.note.as_deref(), Some("Not installed on this server."));
    assert!(!serde_json::to_string(&inventory).unwrap().contains("fixture-configuration-excluded"));
    assert!(s.settings.mcp_error.is_none());
}

#[test]
fn an_older_server_shows_the_explicit_offline_connector_sample() {
    let s = connector_read_case(404, serde_json::json!({"code":"not_found","error":"Route unavailable"}));
    assert!(s.settings.mcp.as_ref().is_some_and(|inventory| inventory.scope.starts_with("read-only sample")));
    assert!(s.settings.mcp_error.is_none());
    let mut rt = rune::Runtime::new(s, crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
    rt.state.settings.open = true;
    rt.state.settings.section = crate::settings_ui::section_at("connectors");
    rt.frame(0.0);
    assert!(rt.elements().iter().any(|element| element.text.as_deref().is_some_and(|text| text.starts_with("Offline sample only"))));
    for (width, height) in [(1280.0, 800.0), (390.0, 844.0)] {
        let mut small = State::new();
        connectors_ui::offline_sample(&mut small);
        let mut narrow = rune::Runtime::new(small, crate::view, (width, height), rune::Env::new(true, 1.0));
        // The real open path: a desktop shows the section beside the rail; a phone lists the sections.
        narrow.update(|s, _| s.open_settings());
        narrow.frame(0.0);
        let elements = narrow.elements();
        let room = elements.iter().find(|element| element.key.as_deref() == Some("settings-room")).expect("Settings is visible");
        assert!(room.rect[0] >= 0.0 && room.rect[0] + room.rect[2] <= width, "dialog fits the viewport at {width}");
        assert!(room.rect[1] >= 0.0 && room.rect[1] + room.rect[3] <= height, "dialog height fits at {width}");
        let tab = elements.iter().find(|element| element.key.as_deref() == Some("section-connectors")).expect("Connectors exists with its accessible name");
        assert_eq!(tab.label.as_deref(), Some("Connectors"));
        assert!(tab.rect[0] >= 0.0 && tab.rect[0] + tab.rect[2] <= width);
    }
}

#[test]
fn no_server_uses_the_explicit_offline_sample_without_a_request() {
    let mut s = State::new();
    s.open_settings();
    assert!(s.settings_rx.is_none() && s.mcp_rx.is_none(), "offline mode starts no network read");
    assert!(s.settings.mcp.is_some_and(|inventory| inventory.scope.starts_with("read-only sample")));
    assert!(s.settings.mcp_error.is_none());
}

#[test]
fn saving_settings_does_not_cancel_a_connector_read() {
    let mut s = State::new();
    let (settings_sender, settings_receiver) = std::sync::mpsc::channel();
    s.settings_rx = Some(settings_receiver);
    let (connector_sender, connector_receiver) = std::sync::mpsc::channel();
    s.mcp_rx = Some(connector_receiver);
    let (save_sender, save_receiver) = std::sync::mpsc::channel();
    s.settings_rx = Some(save_receiver);
    let mut tx = rune::Tx::default();
    poll(&mut s, 0.0, &mut tx);
    // A later Settings read or Save does not borrow or invalidate the connector's own channel.
    drop(settings_sender);
    drop(save_sender);
    let sample = serde_json::from_value(serde_json::json!({"scope":"Server fixture","groups":[],"awui":{"harnessId":"awui","displayName":"Awui","installed":false,"source":"Awui agent folder","note":"None","servers":[]}})).unwrap();
    connector_sender.send(settings_ui::McpRead::Live(sample)).unwrap();
    drop(connector_sender);
    poll(&mut s, 1.0 / 60.0, &mut tx);
    assert!(s.settings.mcp.is_some(), "the connector result survives the independently replaced save channel");
    assert!(s.settings_rx.is_none());
    assert!(s.mcp_rx.is_none());
}

#[test]
fn a_failed_connector_read_is_bounded_and_never_becomes_fake_inventory() {
    let s = connector_read_case(503, serde_json::json!({"code":"busy","error":"unavailable ".repeat(500)}));
    assert!(s.settings.mcp.is_none());
    let error = s.settings.mcp_error.expect("ordinary error stays separate from the sample");
    assert!(error.starts_with("Could not read the server's connector inventory:"));
    assert!(error.chars().count() < 600, "the page gets bounded error text, not an unbounded response");
}
#[test]
fn the_collapsed_rail_theme_button_opens_the_theme_menu() {
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    s.sidebar_pref = Some(false);
    let mut rt = rune::Runtime::new(s, crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
    rt.frame(0.0);
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("rail-theme") && e.label.as_deref() == Some("Theme: System")));
    rt.click("rail-theme");
    rt.frame(0.0);
    assert!(rt.state.appearance.theme_menu);
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("theme-menu")));
    // Choosing paints at once (the save has no server here and says so instead of writing prefs).
    rt.click_by_role("menuitemradio", "Light");
    rt.frame(0.0);
    assert_eq!(rt.state.appearance.theme, Some(awui_client::ThemeChoice::Light));
    assert_eq!(rt.state.theme.bg, crate::theme::Theme::light().bg);
    assert!(!rt.state.prefs.flag("lightTheme"));
}

#[test]
fn settings_search_filters_the_rail_and_opens_the_matching_section() {
    let mut s = State::new();
    s.settings.open = true;
    let mut rt = rune::Runtime::new(s, crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
    rt.frame(0.0);
    rt.click("settings-search");
    rt.key(rune::KeyEvent { key: rune::Key::Text("computers".into()), mods: rune::Mods::default() });
    rt.frame(0.0);
    assert_eq!(rt.state.settings.search.text, "computers");
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("section-computers")));
    assert!(rt.elements().iter().all(|e| e.key.as_deref() != Some("section-look")));
    rt.click_by_role("tab", "Computers");
    let selected = rt.state.settings.section;
    rt.update(|s, _| s.settings.search.text = "appearance".into());
    rt.frame(0.0);
    rt.frame(0.5);
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("section-look")));
    assert!(rt.elements().iter().all(|e| e.key.as_deref() != Some("section-computers")));
    rt.click_by_role("tab", "Appearance");
    assert_ne!(rt.state.settings.section, selected);
    rt.update(|s, _| s.settings.search.text.clear());
    rt.frame(0.0);
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("section-computers")));
    rt.update(|s, _| s.settings.search.text = "no-such-section".into());
    rt.frame(0.0);
    assert!(rt.elements().iter().any(|e| e.text.as_deref().is_some_and(|text| text.contains("Nothing matches"))));
    assert!(rt.state.settings.open);
    rt.key(rune::KeyEvent { key: rune::Key::Escape, mods: rune::Mods::default() });
    rt.frame(0.0);
    assert!(rt.state.settings.search.text.is_empty());
    assert!(rt.state.settings.open);
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("section-look")));
    rt.key(rune::KeyEvent { key: rune::Key::Tab, mods: rune::Mods::default() });
    rt.frame(0.0);
    assert!(rt.elements().iter().any(|e| e.focused && e.role == "tab"), "Tab reaches the section's roving group");
    rt.key(rune::KeyEvent { key: rune::Key::Down, mods: rune::Mods::default() });
    rt.frame(0.0);
    rt.key(rune::KeyEvent { key: rune::Key::Enter, mods: rune::Mods::default() });
    rt.frame(0.0);
    assert_eq!(rt.state.settings.section, 2, "arrow then Enter opens the next Settings section");
}



#[test]
fn unified_options_group_paginate_focus_and_return_to_classic() {
    let mut s = State::new();
    let temp = std::env::temp_dir().join(format!("awui-rune-unified-options-{}", std::process::id()));
    s.prefs = crate::prefs::Prefs::at(temp.join("prefs.json"));
    s.sessions.sessions = (0..33).map(|i| awui_view::session_groups::ProjectSession {
        id: format!("done-{i}"), harness_id: "fake".into(), workspace_id: if i % 2 == 0 { "alpha".into() } else { "beta".into() },
        title: format!("Done {i}"), inbox: Some(true), settled: Some(true), updated_at: Some("2026-12-13T12:00:00Z".into()), ..Default::default()
    }).collect();
    s.sessions.sessions.insert(0, awui_view::session_groups::ProjectSession { id: "alpha-open".into(), harness_id: "fake".into(), workspace_id: "alpha".into(), title: "Open project row".into(), inbox: Some(true), updated_at: Some("2026-12-13T12:00:00Z".into()), ..Default::default() });
    prepare_standard_fixture(&mut s);
    s.prefs.set_value("inboxGrouped", serde_json::Value::Bool(true));
    assert!(sidebar_ui::unified_items(&s).iter().any(|item| matches!(item, sidebar_ui::UnifiedItem::Project(_, _))));
    s.nav.project_folds.insert("alpha".into());
    assert!(!sidebar_ui::unified_items(&s).iter().any(|item| matches!(item, sidebar_ui::UnifiedItem::Session(row) if s.rows[*row].id == "alpha-open")), "the project fold hides its open row");
    s.nav.project_folds.remove("alpha");
    assert!(sidebar_ui::unified_items(&s).iter().any(|item| matches!(item, sidebar_ui::UnifiedItem::Session(row) if s.rows[*row].id == "alpha-open")), "reopening restores that row without losing it from the grouped list");
    s.nav.unified_options = true;
    let mut rt = rune::Runtime::new(s, crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
    rt.frame(0.0);
    rt.click("inbox-select");
    assert!(rt.state.nav.selecting);
    assert!(!rt.state.nav.unified_options);
    rt.state.prefs.set_flag("inboxDoneOpen", true);
    rt.update(|s, _| s.prefs.set_value("inboxGrouped", serde_json::Value::Bool(false)));
    assert!(sidebar_ui::unified_items(&rt.state).iter().any(|item| matches!(item, sidebar_ui::UnifiedItem::DoneMore(20))));
    rt.update(|_, tx| tx.scroll_into_view_in("sessions-list", "unified-done-more".to_string()));
    rt.frame(0.1);
    rt.state.prefs.set_flag("inboxDoneOpen", true);
    rt.click("unified-done-more");
    assert_eq!(rt.state.done_limit, 32);
    rt.update(|s, _| { s.nav.selecting = false; s.nav.unified_options = true; });
    rt.frame(0.1);
    rt.click("inbox-classic");
    assert!(!rt.state.prefs.flag("unifiedNavigation"));
}

#[test]
fn classic_recent_tails_and_pages_match_the_visible_sessions() {
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    s.prefs.set_flag("unifiedNavigation", false);
    s.harnesses = vec![harness_fixture(true, "fake", "Fake")];
    s.nav.harness = "fake".into();
    s.sessions.workspaces = vec![awui_client::Workspace { id: "ws".into(), path: "/tmp/ws".into(), name: "WS".into(), direnv: None }];
    s.sessions.sessions = (0..14).map(|i| awui_view::session_groups::ProjectSession {
        id: format!("fake:recent-{i}"), harness_id: "fake".into(), workspace_id: "ws".into(), title: format!("Recent {i}"), inbox: Some(true), updated_at: Some(format!("2026-12-13T12:{i:02}:00Z")), ..Default::default()
    }).collect();
    for (id, settled, archived) in [("settled", true, false), ("archived", false, true), ("snoozed", false, false)] {
        s.sessions.sessions.push(awui_view::session_groups::ProjectSession {
            id: format!("fake:{id}"), harness_id: "fake".into(), workspace_id: "ws".into(), title: id.into(), inbox: Some(true), settled: Some(settled), archived: Some(archived), snoozed_until: (id == "snoozed").then_some(9_999_999_999_999), ..Default::default()
        });
    }
    s.apply_listing(&s.sessions.clone());
    s.opening = None;
    let shown = |s: &State| session_nav::items(s).into_iter().filter_map(|row| match row { session_nav::ListItem::Session(index) => Some(s.rows[index].title.clone()), _ => None }).collect::<Vec<_>>();
    assert_eq!(shown(&s).len(), 12);
    assert_eq!(shown(&s).iter().filter(|title| matches!(title.as_str(), "settled" | "archived" | "snoozed")).count(), 0);
    let items = session_nav::items(&s);
    assert!(items.contains(&session_nav::ListItem::ShowMore(2)));
    // The divider's total/shown figures describe the whole calendar bucket and its page.
    // The local clock decides the calendar phrase; the page is still one 14-row bucket.
    let updated_ms = s.sessions.sessions.first().map(awui_view::session_groups::recency).unwrap_or_default();
    let date_label = awui_view::session_groups::date_group(updated_ms, crate::wall_ms(), 1, crate::local_offset_ms()).label;
    assert!(items.contains(&session_nav::ListItem::RecentDivider { key: awui_view::session_groups::date_group(updated_ms, crate::wall_ms(), 1, crate::local_offset_ms()).key, label: date_label, count: 14, shown: 12, folded: false }), "recent dividers were {items:?}");
    s.prefs.set_flag("classicSettled", true);
    s.prefs.set_flag("classicArchived", true);
    s.prefs.set_flag("classicSnoozed", true);
    assert!(session_nav::items(&s).contains(&session_nav::ListItem::ShowMore(5)));
    s.nav.recent_page += awui_view::recent_view::SHOW_MORE;
    assert_eq!(session_nav::recent_hidden(&s), 0);
    session_nav::choose_view(&mut s, awui_view::sidebar_view::SidebarView::Projects);
    assert_eq!(s.nav.recent_page, awui_view::recent_view::RECENT_PAGE);
    session_nav::choose_view(&mut s, awui_view::sidebar_view::SidebarView::Recent);
    s.nav.recent_page += awui_view::recent_view::SHOW_MORE;
    assert_eq!(shown(&s).len(), 17);
    s.prefs.set_flag("classicSettled", false);
    assert!(!shown(&s).contains(&"settled".into()));

    s.nav.recent_page = awui_view::recent_view::RECENT_PAGE;
    s.prefs.set_flag("classicSnoozed", false);
    s.prefs.set_flag("classicArchived", false);
    let mut rt = rune::Runtime::new(s, crate::view, (1440.0, 800.0), rune::Env::new(true, 1.0));
    rt.frame(0.0);
    rt.update(|_, tx| tx.scroll_into_view_in("sessions-list", "recent-tail"));
    rt.frame(0.1);
    assert!(rt.elements().iter().any(|e| e.role == "button" && e.label.as_deref() == Some("1 snoozed")));
    assert!(rt.elements().iter().any(|e| e.role == "button" && e.label.as_deref() == Some("1 settled")));
    assert!(rt.elements().iter().any(|e| e.role == "button" && e.label.as_deref() == Some("1 archived")));
    rt.click("recent-tail-snoozed");
    assert!(rt.state.prefs.flag("classicSnoozed"));
    rt.click("recent-tail-snoozed");
    assert!(!rt.state.prefs.flag("classicSnoozed"));
}

#[test]
fn classic_navigation_scopes_its_list_and_new_chat_to_the_chosen_harness() {
    let mut s = State::new();
    let temp = std::env::temp_dir().join(format!("awui-rune-harness-test-{}", std::process::id()));
    s.prefs = crate::prefs::Prefs::at(temp.join("prefs.json"));
    s.harnesses = vec![harness_fixture(true, "fake", "Fake"), harness_fixture(true, "fake-b", "Fake B")];
    s.sessions.sessions = vec![
        awui_view::session_groups::ProjectSession { id: "fake:a".into(), harness_id: "fake".into(), workspace_id: "ws".into(), title: "First family".into(), inbox: Some(true), updated_at: Some("2026-12-13T10:00:00Z".into()), ..Default::default() },
        awui_view::session_groups::ProjectSession { id: "fake-b:b".into(), harness_id: "fake-b".into(), workspace_id: "ws".into(), title: "Second family".into(), inbox: Some(true), updated_at: Some("2026-12-13T10:01:00Z".into()), ..Default::default() },
    ];
    s.rows = s.sessions.sessions.iter().map(|session| session_nav::SessionNav::test_row(&s, session)).collect();
    s.nav.harness = "fake".into();
    s.opening = None;
    // The authoritative two-harness overview drives both the classic and unified projections.
    s.apply_listing(&s.sessions.clone());
    s.session = None;
    let shown = |s: &State| session_nav::items(s).into_iter().filter_map(|item| match item { session_nav::ListItem::Session(row) => s.rows.get(row).map(|row| row.id.clone()), _ => None }).collect::<Vec<_>>();
    assert_eq!(shown(&s), ["fake:a", "fake-b:b"][..1], "classic Recent only draws the selected harness");
    assert_eq!(awui_view::unified_navigation::inbox_sections(&s.sessions.sessions, wall_ms()).idle.len(), 2, "unified membership is not narrowed by the classic harness choice");
    s.session = Some(session::Session::recorded("http://127.0.0.1:1", "a", serde_json::json!({"chatId":"a","harnessId":"fake","items":[],"pending":[],"capabilities":{},"workspace":{"id":"ws","path":"/workspace/demo","name":"demo"}})));
    let previous_start = s.start.harness.clone();
    session_nav::choose_harness(&mut s, "fake-b");
    assert_eq!(s.start.harness, previous_start, "browsing the harness list must not change an open chat");
    assert_eq!(shown(&s), ["fake-b:b"], "the selected row is the second harness");
    assert_eq!(s.prefs.value(session_nav::HARNESS_KEY).as_str(), Some("fake-b"), "the web-compatible harness preference survives a restart");
    assert!(!s.nav.harness_menu);
    s.session = None;
    s.opening = None;
    session_nav::choose_harness(&mut s, "fake");
    assert_eq!(s.start.harness, "fake");
    let mut rt = rune::Runtime::new(s, crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
    rt.frame(0.0);
    assert!(rt.elements().iter().any(|e| e.text.as_deref() == Some("Fake")), "the header names the real harness, not a static awui label");
    rt.click_by_role("button", "Harness: Fake");
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("harness-option-fake-b")), "named instances appear in the harness menu");
    rt.click("harness-option-fake-b");
    assert!(!rt.state.nav.harness_menu);
    assert_eq!(rt.state.nav.harness, "fake-b");
    assert!(rt.elements().iter().any(|e| e.text.as_deref() == Some("Second family")), "the selected harness's session is drawn, not merely selected in the model");
}

#[test]
fn a_lone_idle_list_doesnt_claim_a_pointless_section_head() {
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    s.sessions.sessions = vec![awui_view::session_groups::ProjectSession { id: "idle@1".into(), harness_id: "fake".into(), workspace_id: "w".into(), title: "idle".into(), updated_at: Some("2026-12-09T10:00:00Z".into()), inbox: Some(true), ..Default::default() }];
    s.rows = vec![session_nav::SessionNav::test_row(&s, &s.sessions.sessions[0])];
    assert!({ prepare_standard_fixture(&mut s); sidebar_ui::unified_items(&s) }.iter().all(|item| matches!(item, sidebar_ui::UnifiedItem::Session(_))));
}
#[test]
fn an_open_named_harness_and_edit_rows_use_server_identity_and_relative_paths() {
    let mut s = State::new();
    s.base = Some("http://127.0.0.1:1".into());
    s.harnesses = vec![harness_fixture(false, "fake-b", "Fake B")];
    s.rows = vec![session_nav::SessionNav::test_row(&s, &awui_view::session_groups::ProjectSession { id: "fake-b:sid".into(), harness_id: "fake-b".into(), workspace_id: "ws".into(), title: "A second view".into(), ..Default::default() })];
    s.open_row = Some(0);
    s.workspace_path = "/workspace/demo".into();
    s.turns = vec![crate::model::Turn {
        id: "absolute".into(), prompt: "edit".into(), time: "".into(), answer: String::new(), plan: None, process: None, work_after: None, pages: Vec::new(), model_switch: None, running: false, answer_streaming: false, prompt_source: None, answer_error: None, ending: None, errors: Vec::new(), after: Vec::new(),
        files: vec![crate::model::FileChange { dir: "/workspace/demo/src/".into(), name: "server.ts".into(), added: 1, removed: 0 }],
    }];
    s.ledger.merge(&mut s.turns_drawn, &s.turns.clone());
    s.session = Some(crate::session::Session::recorded("http://127.0.0.1:1", "native", serde_json::json!({"chatId":"native","harnessId":"fake-b","status":"idle","items":[],"pending":[],"capabilities":{},"workspace":{"id":"ws","path":"/workspace/demo","name":"demo"}})));
    let mut rt = rune::Runtime::new(s, crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
    rt.frame(0.0);
    let rows = rt.elements();
    assert!(rows.iter().any(|e| e.text.as_deref() == Some("Fake B")));
    assert!(rows.iter().any(|e| e.text.as_deref() == Some("src/")), "directory must be relative to the workspace, not the raw absolute path");
    assert!(rows.iter().any(|e| e.text.as_deref() == Some("server.ts")));
    assert!(rows.iter().all(|e| e.text.as_deref() != Some("/workspace/demo/src/")));
}
#[test]
fn enter_steers_the_running_turn_instead_of_defaulting_to_follow_up() {
    let mut s = State::new();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    s.session = Some(crate::session::Session::recorded(&base, "working", serde_json::json!({
        "chatId":"working", "harnessId":"fake", "status":"running", "title":"alive",
        "items": [], "pending": [], "capabilities": {"supportsSteer":true,"supportsFollowUp":true,"supportsQueueEdit":true,"readOnlySteering":true},
        "config": {}, "workspace": {"id":"ws","path":"/workspace/demo","name":"demo"}
    })));
    s.apply_session();
    s.draft = rune::TextEdit::new("Correct its course");
    s.draft.focused = true;
    let server = std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        let body = request(&mut socket);
        assert!(body.starts_with("POST /api/chats/working/messages "), "{body}");
        assert!(body.contains(r#""mode":"steer""#), "the default Enter steers instead of queueing a normal turn: {body}");
        assert!(!body.contains(r#""mode":"followUp""#), "no follow-up is sent implicitly: {body}");
        reply(&mut socket);
    });
    let mut rt = rune::Runtime::new(s, crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
    rt.frame(0.0);
    rt.click("composer-input");
    rt.key(rune::KeyEvent { key: rune::Key::Enter, mods: rune::Mods::default() });
    rt.frame(0.0);
    assert!(rt.state.draft.text.is_empty());
    assert!(rt.state.working, "Steer keeps the run active; no follow-up queue substitutes for it");
    server.join().unwrap();

    let queue = serde_json::json!({"type":"queue","queue":{"steering":["Correct its course"],"followUp":[],"ids":["steer-id"]}});
    rt.update(|s, _| {
        session::apply(&mut s.session.as_mut().unwrap().value, &serde_json::from_value(queue).unwrap());
        s.apply_session();
    });
    rt.frame(0.1);
    let elements = rt.elements();
    let waiting = elements.iter().find(|e| e.text.as_deref() == Some("Correct its course")).unwrap();
    let composer = elements.iter().find(|e| e.key.as_deref() == Some("composer-input")).unwrap();
    assert!(waiting.target[1] < composer.target[1], "waiting steer is above the composer");
    assert!(!elements.iter().any(|e| e.label.as_deref() == Some("Edit the queued steering")));
    assert!(rt.state.turns.is_empty());

    let motion = crate::queue_ui::motion_key(&rt.state.queued, 0);
    rt.update(|s, _| {
        for event in [
            serde_json::json!({"type":"queue","queue":{"steering":[],"followUp":[]}}),
            serde_json::json!({"type":"item","item":{"kind":"user","id":"delivered","queueId":"steer-id","text":"Correct its course","interjected":true}}),
        ] {
            session::apply(&mut s.session.as_mut().unwrap().value, &serde_json::from_value(event).unwrap());
        }
        s.apply_session();
    });
    rt.frame(1.0);
    assert!(rt.state.queued.is_empty());
    assert_eq!(rt.state.turns[0].prompt, "Correct its course");
    assert_eq!(rt.state.queue_arrivals.get("delivered"), Some(&motion));
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("bubble-delivered")));
}

#[test]
fn the_follow_up_segment_still_explicitly_queues_a_prompt() {
    let mut s = State::new();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    s.session = Some(crate::session::Session::recorded(&base, "working", serde_json::json!({
        "chatId":"working", "harnessId":"fake", "status":"running", "title":"alive",
        "items": [], "pending": [], "capabilities": {"supportsSteer":true,"supportsFollowUp":true},
        "config": {}, "workspace": {"id":"ws","path":"/workspace/demo","name":"demo"}
    })));
    s.apply_session();
    s.draft = rune::TextEdit::new("Handle this after the current run");
    let server = std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        let body = request(&mut socket);
        assert!(body.contains(r#""mode":"followUp""#), "the explicit Follow-up button still queues the prompt: {body}");
        reply(&mut socket);
    });
    s.send_mode(crate::composer_send::SendMode::FollowUp, &mut rune::Tx::default());
    server.join().unwrap();
    assert!(s.draft.text.is_empty());
}

#[test]
fn first_send_matches_the_start_card_into_the_dock_then_lets_the_prompt_land() {
    let mut s = State::new();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    start_ui::scene(&mut s);
    s.session = None;
    s.start.pending = Some("Inspect the native start handoff".into());
    s.start.busy = true;
    let mut rt = rune::Runtime::new(s, crate::view, (1360.0, 860.0), rune::Env::new(true, 1.0));
    rt.frame(0.0);
    let start_card_y = rt.elements().iter().find(|e| e.key.as_deref() == Some("composer-card")).map(|e| e.rect[1]).unwrap_or(0.0);
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("composer-card")), "the first acceptance wait keeps the matched start card");
    assert!(rt.elements().iter().all(|e| e.key.as_deref() != Some("opening-prompt")), "there is not a chat yet: no premature opening bubble");
    let snapshot = serde_json::json!({
        "chatId":"start-1", "harnessId":"fake-b", "status":"running", "title":"Inspect the native start handoff", "config":{},
        "items":[{"kind":"user","at":1,"id":"u1","text":"Inspect the native start handoff"}],
        "pending":[], "capabilities":{},
        "workspace":{"id":"ws","path":"/workspace/demo","name":"demo"},
    });
    let response = snapshot.to_string();
    let server = std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        let text = request(&mut socket);
        assert!(text.starts_with("GET /api/chats/start-1 "), "{text}");
        snapshot_request(&mut socket, &response);
    });
    assert!(rt.update_if(|s, _| s.receive_start({ let result = Ok(start_ui::Started::open(&base, "start-1", Some(&snapshot), None)); start_ui::StartReply::Created { base, result } })));
    rt.frame(0.1);
    let after = rt.elements().iter().map(|e| (e.key.clone(), e.rect)).collect::<Vec<_>>();
    assert_eq!(rt.state.turns.iter().map(|turn| turn.prompt.as_str()).collect::<Vec<_>>(), ["Inspect the native start handoff"], "exactly one real user record");
    assert!(after.iter().any(|(key, rect)| key.as_deref() == Some("turn-u1") && rect[1] > 0.0), "the accepted user item is mounted in its transcript turn");
    assert!(after.iter().all(|(key, _)| key.as_deref() != Some("opening-prompt")), "the real prompt replaces the outgoing start-preview mount");
    let card_y = after.iter().find(|(key, _)| key.as_deref() == Some("composer-card")).map(|(_, rect)| rect[1]).unwrap_or(0.0);
    assert!(card_y > start_card_y, "the matched card moves down from the start page into the dock");
    rt.state.session.as_mut().unwrap().value["items"] = serde_json::json!([{"kind":"user","at":1,"id":"u1","text":"Inspect the native start handoff"}]);
    rt.state.apply_session();
    rt.state.opening = None;
    rt.frame(1.0 / 30.0);
    assert_eq!(rt.state.turns.iter().map(|turn| turn.prompt.as_str()).collect::<Vec<_>>(), ["Inspect the native start handoff"], "one prompt only: the real snapshot, not another optimistic one");
    assert!(rt.state.opening.is_none());
    server.join().unwrap();
    rt.set_system_reduced_motion(true);
    rt.update(|s, _| { s.show_start(); s.start.pending = Some("A reduced-motion first send".into()); s.start.busy = true; });
    rt.frame(0.2);
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let snapshot = serde_json::json!({"chatId":"reduced-1","harnessId":"fake-b","status":"idle","title":"A reduced-motion first send","items":[{"kind":"user","at":2,"id":"r1","text":"A reduced-motion first send"}],"pending":[],"capabilities":{},"workspace":{"id":"ws","path":"/workspace/demo","name":"demo"},"config":{}});
    let response = snapshot.to_string();
    let server = std::thread::spawn(move || { let (mut socket, _) = listener.accept().unwrap(); let _ = request(&mut socket); snapshot_request(&mut socket, &response); });
    rt.update(|s, _| { assert!(s.receive_start({ let result = Ok(start_ui::Started::open(&base, "reduced-1", Some(&snapshot), None)); start_ui::StartReply::Created { base, result } })); });
    rt.frame(0.3);
    assert_eq!(rt.state.session.as_ref().map(|session| session.chat_id.as_str()), Some("reduced-1"));
    let dock = rt.elements().iter().find(|e| e.key.as_deref() == Some("dock")).map(|e| e.rect).expect("settled dock");
    let card = rt.elements().iter().find(|e| e.key.as_deref() == Some("composer-card")).map(|e| e.rect).expect("settled composer");
    assert!(card[1] >= dock[1], "reduced motion lands the composer in the real dock on the same update");
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("turn-r1")));
    server.join().unwrap();
}

#[test]
fn sidebar_width_tweens_on_the_web_clock() {
    let mut s = State::new();
    s.sidebar_pref = Some(true);
    let mut rt = rune::Runtime::new(s, crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
    for _ in 0..3 { rt.frame(0.0); }
    let width = |rt: &rune::Runtime<State>| rt.elements().iter().find(|e| e.key.as_deref() == Some("sidebar-frame")).map_or(0.0, |e| e.rect[2]);
    assert_eq!(width(&rt), 292.0);
    rt.update(|s, tx| { tx.animated(); s.toggle_sidebar(tx); });
    rt.frame(0.09);
    let mid = width(&rt);
    // CSS's `ease` at half of the web's 180 ms grid transition (the app's own `.app.is-toggling`).
    let web = 292.0 - 248.0 * rune::Easing::cubic(0.25, 0.1, 0.25, 1.0).eval(0.5);
    assert!((mid - web).abs() < 0.5, "tween mid {mid}, web {web}");
    rt.frame(0.2);
    rt.frame(0.0);
    assert_eq!(width(&rt), 44.0);
}

#[test]
fn a_natural_terminal_exit_closes_the_pane() {
    let mut s = State::new();
    s.file_open = Some(FileOpen::Terminal);
    s.term.exited = Some(0);
    poll(&mut s, 0.0, &mut Tx::default());
    assert!(s.file_open.is_none(), "a natural shell exit closes the pane, as on the web");
    assert!(s.term.exited.is_none(), "closing the pane resets the terminal state");
}

#[test]
fn a_preview_reply_caches_even_when_the_pointer_moved_on() {
    let mut s = State::new();
    let key = "some-session@123";
    s.nav.hover = Some(3);
    s.nav.preview_pending.push(key.to_string());
    session_nav::apply(&mut s, session_nav::Reply::Preview {
        key: key.to_string(),
        result: Ok(Some(awui_view::session_preview::SessionPreview { prompt: Some("p".into()), answer: None, turns: 2.0, model: None, files: vec![] })),
    });
    assert!(s.nav.previews.iter().any(|(known, value)| known == key && value.is_some()), "the reply is cached for the next hover");
    assert!(s.nav.preview_pending.is_empty(), "the in-flight marker clears");
}

#[test]
fn resting_on_a_row_queues_one_preview_fetch() {
    let mut s = State::new();
    scene_session_nav(&mut s, "row-hover");
    s.base = Some("http://127.0.0.1:1".into());
    session_nav::queue_preview(&mut s, 1);
    session_nav::queue_preview(&mut s, 1);
    assert_eq!(s.nav.preview_pending.len(), 1, "the second enter finds the fetch already in flight");
}

#[test]
fn the_bundled_symbols_font_registers_under_the_name_the_stacks_use() {
    let mut tx = Tx::default();
    let families = tx.add_static_font(FONTS[2]);
    assert!(families.iter().any(|family| family == "Symbols Nerd Font Mono"), "registered as {families:?}");
}

#[test]
fn native_pi_codemode_jobs_and_persisted_clear_survive_rune_projection() {
    let mut s = fixture("chat", Default::default());
    s.session.as_mut().unwrap().value = serde_json::from_str(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/pi-native-codemode.json"))).unwrap();
    s.session.as_mut().unwrap().value["status"] = "idle".into();
    s.apply_session();
    assert!(!s.working);
    assert_eq!(s.background_jobs.len(),1,"plan-dropped script rows retain actual background jobs");
    assert_eq!(s.background_jobs[0].kind,model::JobKind::Shell);
    assert_eq!(s.background_jobs[0].status,model::JobStatus::Running);
    assert_eq!(s.jobs.as_ref().unwrap().running,1);
    assert_eq!(s.todos[0].text,"native work");
    // Replaying the persisted clear leaves no stale task behind, even when idle.
    session::apply(&mut s.session.as_mut().unwrap().value,&serde_json::from_value(serde_json::json!({"type":"todos","todos":[]})).unwrap());
    s.apply_session();
    assert!(s.todos.is_empty());
    assert_eq!(s.background_jobs[0].status,model::JobStatus::Running);
    s.session.as_mut().unwrap().value["items"][1]["jobs"][0]["status"] = "done".into();
    s.apply_session();
    assert!(s.jobs.is_none(),"settling the real job, not chat busy state, clears the counter");
}

#[test]
fn queue_events_redraw_without_waiting_for_another_snapshot() {
    let queue = awui_api::QueueState { ids: vec![], steering: vec!["first".into()], follow_up: vec!["later".into()] };
    let mut s = fixture("chat", queue);
    assert_eq!(s.queued.iter().map(|q| q.text.as_str()).collect::<Vec<_>>(), ["first","later"]);
    assert!(s.turns.is_empty());
    let next = awui_api::QueueState { ids: vec![], steering: vec![], follow_up: vec!["changed".into(),"last".into()] };
    session::apply(&mut s.session.as_mut().unwrap().value, &serde_json::from_value(serde_json::json!({"type":"queue","queue":next})).unwrap());
    s.apply_session();
    assert_eq!(s.queued.iter().map(|q| q.text.as_str()).collect::<Vec<_>>(), ["changed","last"]);
    assert!(s.turns.is_empty());
}

#[test]
fn remove_goes_through_a_worker_and_preserves_rows_until_the_queue_event() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}",listener.local_addr().unwrap());
    let queue = awui_api::QueueState { ids: vec![], steering: vec!["steer".into()], follow_up: vec!["remove".into()] };
    let mut s = fixture_at(&base,"chat/id",queue);
    let server = std::thread::spawn(move || {
        let (mut socket,_) = listener.accept().unwrap();
        let text = request(&mut socket);
        assert!(text.starts_with("PUT /api/chats/chat%2Fid/queue "),"{text}");
        assert!(text.ends_with(r#"{"steering":["steer"],"followUp":[]}"#),"{text}");
        reply(&mut socket);
    });
    queue_ui::remove(&mut s,false,0);
    assert!(s.queue_busy);
    assert_eq!(s.queued.len(),2,"removal is not optimistic");
    server.join().unwrap();
    for _ in 0..1000 {
        lanes::pump(&mut s);
        if s.receive_queue() { break }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert!(!s.queue_busy);
    assert_eq!(s.queue.follow_up.len(),0);
    // The replacement alone does not fabricate a transcript turn.
    assert!(s.turns.is_empty());
}

#[test]
fn lost_edit_preserves_the_changed_draft_and_never_writes_another_row() {
    let mut s = fixture("chat",awui_api::QueueState { ids: vec![], steering: vec![], follow_up: vec!["first".into(),"second".into()] });
    s.queue_edit = queue_ui::edit(0,&s.queue);
    s.queue_edit.as_mut().unwrap().draft.text = "edited elsewhere".into();
    s.session.as_mut().unwrap().value["queue"]["followUp"][0] = serde_json::json!("second");
    s.apply_session();
    assert_eq!(&s.draft.text,"edited elsewhere");
    assert!(s.queue_edit.is_none());
    assert!(s.working, "the unchanged harness status remains running until its status event");
    assert!(s.turns.is_empty(), "an editor loss never fabricates a transcript turn");
    assert!(s.lost_queue_notice, "the lost edit remains in state until dismissed, not just a toast");
}

#[test]
fn switching_chats_drops_the_outgoing_queue_editor_and_pending_reply() {
    let mut s = fixture("chat", awui_api::QueueState { ids: vec![], steering: vec![], follow_up: vec!["first".into()] });
    s.queue_edit = queue_ui::edit(0, &s.queue);
    s.queue_edit.as_mut().unwrap().draft.text = "outgoing edit".into();
    s.queue_busy = true;
    let (tx, rx) = std::sync::mpsc::channel();
    s.queue_rx = Some(rx);
    s.session = fixture("next", awui_api::QueueState::default()).session;
    s.apply_session();
    assert!(s.queue_edit.is_none() && !s.queue_busy);
    assert!(tx.send((s.queue_serial, Ok(s.queue.clone()))).is_err());
    assert!(!s.lost_queue_notice && s.draft.text.is_empty());
}

#[test]
fn a_lost_queue_edit_counts_until_its_status_notice_is_dismissed() {
    let mut s = fixture("chat",awui_api::QueueState { ids: vec![], steering: vec![], follow_up: vec!["first".into(),"second".into()] });
    s.status_place = awui_api::StatusPlace::Panel;
    s.queue_edit = queue_ui::edit(0,&s.queue);
    s.queue_edit.as_mut().unwrap().draft.text = "edited elsewhere".into();
    s.session.as_mut().unwrap().value["queue"]["followUp"][0] = serde_json::json!("second");
    s.session.as_mut().unwrap().value["items"] = serde_json::json!([]);
    s.session.as_mut().unwrap().value["todos"] = serde_json::json!([]);
    s.session.as_mut().unwrap().value["chain"] = serde_json::json!([]);
    s.session.as_mut().unwrap().value["workspace"] = serde_json::json!({"id":"ws","path":"/workspace/demo","name":"demo"});
    s.apply_session();
    let mut rt = rune::Runtime::new(s, crate::view, (1280.0, 900.0), rune::Env::new(true, 1.0));
    for _ in 0..4 { rt.frame(0.0); }
    assert!(rt.state.lost_queue_notice);
    assert_eq!(rt.state.queue.follow_up, ["second", "second"], "the original was replaced in the refreshed queue; the local draft is preserved");
    assert_eq!(rt.state.draft.text, "edited elsewhere", "the edit is recoverable in the composer");
    assert_eq!(rt.elements().iter().find(|el| el.key.as_deref() == Some("head-tool-context")).and_then(|el| el.label.clone()), Some("Show chat context, 3 in status".into()));
    assert_eq!(crate::composer_ui::hidden_status_news(&rt.state), 3, "two queued prompts plus the recoverable lost edit");
    let badge = rt.elements().into_iter().find(|el| el.key.as_deref() == Some("head-badge")).expect("the recoverable edit is counted");
    assert!(badge.label.is_none(), "the inert badge has no independent accessible name; its Context button carries it");
    assert!(rt.elements().iter().any(|el| el.text.as_deref() == Some("3")));
    rt.click_by_role("button", "Show chat context, 3 in status");
    for _ in 0..4 { rt.frame(0.0); }
    assert!(rt.elements().iter().any(|el| el.key.as_deref() == Some("queue-lost-notice")), "the lost edit has a genuine stack row, not only a toast");
    assert!(rt.elements().iter().any(|el| el.text.as_deref() == Some("That message ran before the edit was saved; the edit is in the composer.")));
    rt.click_by_role("button", "Dismiss");
    for _ in 0..28 { rt.frame(1.0 / 60.0); }
    assert!(!rt.state.lost_queue_notice, "dismissal clears the notice");
    assert_eq!(crate::composer_ui::hidden_status_news(&rt.state), 0, "the visible stack has no duplicate header badge");
    assert!(rt.elements().iter().all(|el| el.key.as_deref() != Some("queue-lost-notice")), "the notice is removed from the stack");
    assert_eq!(rt.state.draft.text, "edited elsewhere", "dismissal never discards the recovered draft");
    assert_eq!(rt.find_all_by_role("button", "Dismiss").len(), 0, "a dismissed lost-queue notice cannot be dismissed twice");
    rt.click_by_role("button", "Hide chat context");
    for _ in 0..4 { rt.frame(1.0 / 60.0); }
    assert_eq!(crate::composer_ui::hidden_status_news(&rt.state), 2, "two genuine queued prompts remain counted, without the dismissed edit");
    rt.update(|s, _| {
        s.lost_queue_notice = true;
        let opened = s.session.take().unwrap();
        s.session = Some(session::Session::recorded(&opened.base, "next-chat", opened.value));
        s.apply_session();
    });
    for _ in 0..2 { rt.frame(0.0); }
    assert!(!rt.state.lost_queue_notice, "a different chat remounts StatusStack, so no old notice crosses mounts");
}

#[test]
fn context_ring_reads_the_same_server_figure_after_poll_ticks() {
    let mut s = fixture("context",Default::default());
    let before = context_details::data(&s).unwrap().share();
    assert_eq!(before,Some(0.24));
    s.apply_session();
    assert_eq!(context_details::data(&s).unwrap().share(),before);
    // No time input is read in the ring's data path: a static server figure stays fixed.
    assert!(context_details::data(&s).is_some());
    assert!(!s.context_details_open);
}

#[test]
fn copies_hold_then_clear_and_revision_focus_stays_in_the_composer() {
    let mut s = fixture("copy", Default::default());
    s.acknowledge_copy("copy-u1".into(), true);
    assert_eq!(s.copy_state("copy-u1"), Some(true));
    s.now = 2.0;
    assert!(s.tick_transcript_actions());
    assert_eq!(s.copy_state("copy-u1"), None);
    s.add_to_draft("About the plan: ");
    assert_eq!(s.draft.text, "About the plan: ");
    assert!(s.draft.focused);
}

fn snapshot_request(socket: &mut std::net::TcpStream, body: &str) {
    std::io::Write::write_all(socket, format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).unwrap();
}

#[test]
fn rewind_reruns_the_recorded_prompt_without_a_second_prompt() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let mut s = fixture_at(&base, "chat/one", Default::default());
    s.session.as_mut().unwrap().value["status"] = serde_json::json!("idle");
    s.session.as_mut().unwrap().value["items"] = serde_json::json!([
        {"kind":"user","id":"u1","at":1,"text":"try again"},
        {"kind":"assistant","id":"a1","at":2,"endedAt":3,"text":"first answer","thinking":"","streaming":false}
    ]);
    s.session.as_mut().unwrap().value["capabilities"]["supportsRewind"] = serde_json::json!(true);
    s.apply_session();
    let server = std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        let text = request(&mut socket);
        assert!(text.starts_with("POST /api/chats/chat%2Fone/rewind "), "{text}");
        assert!(text.trim_end().ends_with(r#"{"turn":1,"text":"try again"}"#), "{text}");
        reply(&mut socket);
    });
    s.retry_prompt("u1");
    assert_eq!(s.turns.iter().map(|t| t.prompt.clone()).collect::<Vec<_>>(), ["try again"]);
    for _ in 0..1000 {
        if s.receive_rerun() { break }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    server.join().unwrap();
    assert!(s.transcript.prompt_rx.is_none());
    assert_eq!(s.turns.iter().map(|t| t.prompt.clone()).collect::<Vec<_>>(), ["try again"]);
    assert!(s.transcript.busy.is_none());
}

#[test]
fn a_branch_opens_only_the_server_created_fork() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let mut s = fixture_at(&base, "chat/one", Default::default());
    s.session.as_mut().unwrap().value["status"] = serde_json::json!("idle");
    s.session.as_mut().unwrap().value["items"] = serde_json::json!([
        {"kind":"user","id":"u1","at":1,"text":"try again"},
        {"kind":"assistant","id":"a1","at":2,"endedAt":3,"text":"first answer","thinking":"","streaming":false}
    ]);
    // No rewind, no fork: the first prompt's retry makes a fresh chat, as `App.rerun` does.
    s.session.as_mut().unwrap().value["capabilities"] = serde_json::json!({});
    s.apply_session();
    let task = std::thread::spawn(move || {
        let (mut fork, _) = listener.accept().unwrap();
        let body = request(&mut fork);
        assert!(body.starts_with("POST /api/chats "), "{body}");
        assert!(body.trim_end().ends_with(r#"{"harnessId":"fake","workspaceId":"ws"}"#), "{body}");
        snapshot_request(&mut fork, r#"{"chatId":"chat/fork","harnessId":"fake","sessionId":"fake:one","title":"branch","status":"idle","workspace":{"id":"ws","path":"/workspace/demo","name":"demo"},"config":{},"capabilities":{},"items":[],"pending":[]}"#);
        let (mut send, _) = listener.accept().unwrap();
        let body = request(&mut send);
        assert!(body.starts_with("POST /api/chats/chat%2Ffork/messages "), "{body}");
        assert!(body.trim_end().ends_with(r#"{"text":"try again"}"#), "{body}");
        reply(&mut send);
        let (mut opened, _) = listener.accept().unwrap();
        let body = request(&mut opened);
        assert!(body.starts_with("GET /api/chats/chat%2Ffork "), "{body}");
        snapshot_request(&mut opened, r#"{"chatId":"chat/fork","harnessId":"fake","sessionId":"fake:one","title":"branch","status":"idle","workspace":{"id":"ws","path":"/workspace/demo","name":"demo"},"config":{},"capabilities":{},"items":[],"pending":[]}"#);
        let (mut event_stream, _) = listener.accept().unwrap();
        let body = request(&mut event_stream);
        assert!(body.starts_with("GET /api/chats/chat%2Ffork/events "), "{body}");
        event_stream.set_read_timeout(Some(std::time::Duration::from_millis(100))).unwrap();
    });
    s.retry_prompt("u1");
    for _ in 0..1000 {
        if s.receive_rerun() { break }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    task.join().unwrap();
    assert_eq!(s.session.as_ref().map(|session| session.chat_id.as_str()), Some("chat/fork"));
    assert_eq!(s.transcript.busy, None);
}

#[test]
fn code_run_returns_only_the_server_result_and_wrap_is_reversible() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let mut s = fixture_at(&base, "code", Default::default());
    let task = std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        let body = request(&mut socket);
        assert!(body.starts_with("POST /api/chats/code/run "), "{body}");
        let parsed: serde_json::Value = serde_json::from_str(body.split("\r\n\r\n").nth(1).unwrap()).unwrap();
        assert_eq!(parsed, serde_json::json!({"command":"printf hello","shell":"sh"}));
        snapshot_request(&mut socket, r#"{"exitCode":0,"output":"hello\n","timedOut":false,"truncated":false,"durationMs":2}"#);
    });
    s.run_code_block("code-0-0-0".into(), "sh".into(), "printf hello".into());
    for _ in 0..1000 {
        if s.receive_code_runs() { break }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    task.join().unwrap();
    let run = s.code_runs.get("code-0-0-0").unwrap();
    assert!(!run.running);
    assert_eq!(run.result.as_ref().unwrap()["exitCode"], 0);
    assert_eq!(run.result.as_ref().unwrap()["output"], "hello\n");
    s.prefs.set_flag("codeWrap", true);
    assert!(crate::code_ui_actions::wrap(&s));
    s.prefs.set_flag("codeWrap", false);
    assert!(!crate::code_ui_actions::wrap(&s));
    s.code_runs.remove("code-0-0-0");
    assert!(crate::code_ui_actions::run_result(&s, "code-0-0-0").is_none());
}

#[test]
fn transcript_data_allows_a_tool_family_dispatch() {
    let item = awui_view::turns::ToolItem::new("t1", "todo_write", "other");
    assert_eq!(crate::tool_body::arg_json(&item), Some(serde_json::json!({})));
    let item = awui_view::turns::ToolItem::new("t1", "mcp__tracker__triage_ticket", "other");
    assert!(crate::tool_body::arg_json(&item).is_some());
}

#[test]
fn native_scroll_restores_a_saved_offset_once_on_the_real_transcript() {
    let mut s = State::new();
    s.player.no_stream = true;
    s.turns = (0..45).map(|index| crate::model::Turn {
        id: format!("turn-{index}"), prompt: format!("Inspect tab state {index}"), time: "now".into(),
        answer: "A native reader's own transcript reminder. ".repeat(40),
        process: None, files: Vec::new(), plan: None, running: false, answer_streaming: false, prompt_source: None, answer_error: None, ending: None, errors: Vec::new(), after: Vec::new(),
        work_after: None, pages: Vec::new(), model_switch: None,
    }).collect();
    s.ledger.merge(&mut s.turns_drawn, &s.turns.clone());
    s.session = Some(session::Session::recorded("http://127.0.0.1:1", "native-scroll", serde_json::json!({"sessionId":"fake:native-scroll","harnessId":"fake","status":"idle","items":[],"pending":[],"capabilities":{},"workspace":{"id":"ws","path":"/tmp/work","name":"ws"}})));
    let mut rt = rune::Runtime::new(s, crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
    rt.frame(0.0);
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("transcript")), "the native transcript is actually mounted");
    rt.update(|s, tx| {
        s.pending_scroll = Some(("fake:native-scroll".into(), Some(180.0)));
        poll(s, 1.0 / 60.0, tx);
    });
    // Allow a real Rune viewport to apply the request and compute all its virtual rows.
    for _ in 0..32 { rt.frame(1.0 / 60.0); }
    assert_eq!(rt.scroll_offset_f64("transcript").map(|offset| offset.1), Some(180.0),
        "saved native scroll reaches the actual on_scroll_offset listener and stays there");
    assert!(rt.state.pending_scroll.is_none(), "scroll intent is consumed once");
    assert_eq!(rt.scroll_offset_f64("transcript").map(|offset| offset.1), Some(180.0));
    let later_scroll_max = rt.scroll_max_f64("transcript").expect("transcript has a real vertical range").1;
    // With no tabs the strip is hidden like the web's (`tabs.length >= 1`), so the transcript is taller;
    // the range only has to reach well past both positions this test uses (180, then 260).
    assert!(later_scroll_max >= 400.0, "the real long transcript is longer than the restored position: {later_scroll_max}");
    rt.update(|_, tx| tx.scroll_to_y("transcript", 260.0));
    rt.frame(1.0 / 60.0);
    rt.update(|s, tx| { poll(s, 2.0 / 60.0, tx); });
    rt.frame(1.0 / 60.0);
    for _ in 0..32 {
        if rt.state.pending_scroll.is_some() || rt.frame(1.0 / 60.0) { } else { break; }
    }
    assert_eq!(rt.scroll_offset_f64("transcript").map(|offset| offset.1), Some(260.0), "the actual viewport reaches its own later reading range rather than the previous 180px");
    TRANSCRIPT_OFFSET_Y.with(|offset| offset.set(0.0));
    crate::FROM_END.with(|end| end.set(0.0));
}

#[test]
fn viewport_spy_and_sticky_follow_the_real_turn_geometry() {
    let mut s = State::new();
    s.turns = (0..4).map(|i| crate::model::Turn {
        id: format!("u{i}"), prompt: format!("Question {i}"), time: "9:40".into(), answer: "Reply".into(), process: None, work_after: None, pages: Vec::new(), model_switch: None, files: Vec::new(), plan: None, running: false, answer_streaming: false, prompt_source: None, answer_error: None, ending: None, errors: Vec::new(), after: Vec::new(),
    }).collect();
    // Window points, as the live read gives them: the scroller sits at y 90, its 24 px top padding and 350 px
    // of scroll put turn 0 above the frame, and each turn is 240 px apart.
    let top = |index: usize| 90.0 + 24.0 + index as f32 * 240.0 - 350.0;
    let layout = |key: &str| match key {
        "transcript" => Some([0.0, 90.0, 900.0, 720.0]),
        key if key.starts_with("turn-u") => Some([0.0, top(key.strip_prefix("turn-u")?.parse().ok()?), 700.0, 90.0]),
        _ => None,
    };
    // Turn 1's top has crossed the reading offset (90 + 80), turn 2's has not, so turn 1 is current.
    assert_eq!(crate::transcript_nav::active_id_for_test(&s, &layout).as_deref(), Some("u1"));
    let sticky = |key: &str| match key {
        "transcript" => Some([0.0, 90.0, 900.0, 720.0]),
        key if key.starts_with("turn-u") => Some([0.0, top(key.strip_prefix("turn-u")?.parse().ok()?), 700.0, 90.0]),
        key if key.starts_with("prompt-bubble-row-u") => Some([0.0, top(key.strip_prefix("prompt-bubble-row-u")?.parse().ok()?), 700.0, 84.0]),
        // The answer is what keeps a turn's box open: the prompt row alone ends above the frame.
        key if key.starts_with("ans-u") => Some([0.0, top(key.strip_prefix("ans-u")?.parse().ok()?) + 90.0, 700.0, 200.0]),
        _ => None,
    };
    // Turn 0 ended at 54, above the chat's own top at 90. Turn 1's bubble ends at 88, just above it, and its answer
    // still reaches past the bar, so turn 1 is named: the window's top is not the line.
    assert_eq!(crate::transcript_nav::sticky_for_test(&s, &sticky), Some((1, "u1".into(), "Question 1".into())));
}

#[test]
fn an_exact_tool_hit_has_its_own_fold_and_scroll_target() {
    use crate::model::{Process, Step, ToolCall, Kind};
    let turn = crate::model::Turn {
        id: "u1".into(), prompt: "look up the ticket".into(), time: "9:40".into(), answer: "Found it".into(),
        process: Some(Process { id: "p1".into(), label: "Worked".into(), steps: vec![Step::Tool(ToolCall::new("show-8", Kind::Mcp, "Asked tracker:", "triage ticket"))], live: false }),
        work_after: None, pages: Vec::new(), model_switch: None,
        files: Vec::new(), plan: None, running: false, answer_streaming: false, prompt_source: None, answer_error: None, ending: None, errors: Vec::new(), after: Vec::new(),
    };
    let hits = crate::find_exact::from_turn(&turn, "TRIAGE TICKET");
    assert_eq!(hits.len(), 1);
    assert_eq!(crate::find_exact::scroll_key(&hits[0]), "call-show-8");
    assert_eq!(crate::find_exact::open_keys(&hits[0]), ["proc-p1", "call-show-8"]);
    assert!(crate::find_exact::from_turn(&turn, "nonsense").is_empty());
    let mut s = fixture("find-sequential", awui_api::QueueState { ids: vec![], steering: Vec::new(), follow_up: Vec::new() });
    s.session.as_mut().unwrap().value["items"] = serde_json::json!([
        {"kind":"user","id":"prompt-1","text":"ticket"},
        {"kind":"tool","id":"read-1","name":"read","args":"","status":"done","output":"","truncated":false,"category":"read","toolKind":"read","summary":"/workspace/demo/ticket","paths":["/workspace/demo/ticket"]},
        {"kind":"assistant","id":"answer-1","text":"ticket solved","thinking":"","streaming":false},
    ]);
    s.session.as_mut().unwrap().value["status"] = serde_json::Value::String("idle".into());
    s.apply_session();
    crate::find_ui::open(&mut s);
    s.find.text = rune::TextEdit::new("ticket");
    // The first Enter lands on the first occurrence: `at` starts unset, as the web's -1 does.
    crate::find_ui::step(&mut s, 1, &mut rune::Tx::default());
    let turn_id = s.turns[0].id.clone();
    assert_eq!(s.find_hit, Some(crate::find_exact::Target::Prompt { turn_id: turn_id.clone() }), "the first occurrence is the prompt");
    crate::find_ui::step(&mut s, 1, &mut rune::Tx::default());
    assert_eq!(s.find_hit, Some(crate::find_exact::Target::Answer { turn_id: turn_id.clone() }), "the next occurrence is the answer");
    crate::find_ui::step(&mut s, 1, &mut rune::Tx::default());
    assert!(matches!(s.find_hit, Some(crate::find_exact::Target::Call { ref call_id, .. }) if call_id == "read-1"), "the third occurrence is the tool's own row");
    assert!(s.open.contains("call-read-1"));
    crate::find_ui::step(&mut s, 1, &mut rune::Tx::default());
    assert_eq!(s.find_hit, Some(crate::find_exact::Target::Prompt { turn_id }), "navigation wraps in occurrence order");
}
#[test]
fn tool_relative_thinking_stays_with_its_own_tool_block() {
    let item = |kind, id, text, thinking| serde_json::json!({"kind":kind,"id":id,"text":text,"thinking":thinking,"streaming":false,"name":"read","args":"{}","status":"done","output":"","truncated":false,"category":"read","summary":"source","paths":[]});
    let items = vec![
        item("user", "r0", "continue", ""),
        item("assistant", "r1", "Inspect", "plan the inventory"),
        item("tool", "r2", "", ""),
        item("assistant", "r3", "Inspect more", "decide where to look"),
        item("tool", "r4", "", ""),
        item("assistant", "r5", "Done", ""),
    ].into_iter().map(|value| serde_json::from_value(value).unwrap()).collect();
    let turn = awui_view::turns::build_turns(items, awui_view::turns::ChatStatus::Idle, None).remove(0);
    let ids: Vec<String> = turn.process.iter().map(|row| row.id().to_owned()).collect();
    assert_eq!(ids, ["r1", "r2", "r3", "r4"], "each thought immediately precedes its own tool, not a fused thought above the previous call");
    assert_eq!(turn.answer.as_ref().map(|answer| answer.id.as_str()), Some("r5"));
    assert_eq!(turn.answer_at, 4.0);
}


#[test]
fn answer_hover_uses_only_the_turns_own_clock() {
    let user: awui_view::turns::ChatItem = serde_json::from_value(serde_json::json!({"kind":"user","id":"u1","at":1000,"text":"go"})).unwrap();
    let answer: awui_view::turns::ChatItem = serde_json::from_value(serde_json::json!({"kind":"assistant","id":"a1","at":2200,"endedAt":25000,"text":"done","thinking":"","streaming":false})).unwrap();
    let turn = awui_view::turns::build_turns(vec![user, answer], awui_view::turns::ChatStatus::Idle, None).remove(0);
    assert_eq!(crate::timeline_ui::turn_hover(&turn).as_deref(), Some("24s · first token 1.2s"));
}

#[test]
fn cached_two_provider_tabs_each_keep_their_mementos_and_readers() {
    let cases = [("fake:one", "chat/one", "fake", "/tmp/one"), ("fake-b:two", "chat/two", "fake-b", "/tmp/two")];
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let server = std::thread::spawn(move || {
        let mut event_streams = Vec::new();
        for (native_id, chat_id, harness, workspace) in cases {
            loop {
                let (mut connection, _) = listener.accept().unwrap();
                let text = request(&mut connection);
                if text.contains("/events") {
                    connection.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\n").unwrap();
                    event_streams.push(connection);
                    continue;
                }
                assert!(text.starts_with(&format!("GET /api/chats/{} ", chat_id.replace('/', "%2F"))), "{text}");
                snapshot_request(&mut connection, &serde_json::json!({
                    "sessionId":native_id,"chatId":chat_id,"harnessId":harness,"status":"running",
                    "title":native_id,"workspace":{"id":native_id,"path":workspace,"name":harness},
                    "items":[],"pending":[],"config":{},"capabilities":{}
                }).to_string());
                break;
            }
        }
    });
    let mut s = State::new();
    s.prefs = prefs::Prefs::memory();
    s.tab_lifecycle.new_draft("fake", "/tmp/draft");
    s.base = Some(base);
    s.rows = feed::inbox(2).into_iter().zip(&cases).map(|(mut row, (native_id, _, harness, _))| {
        row.id = (*native_id).into(); row.title = (*native_id).into(); row.harness = (*harness).into(); row.harness_id = (*harness).into(); row
    }).collect();
    // A cold row's open runs on a worker; a cached reader is selected synchronously.
    let mut open_row = |s: &mut State, index: usize| {
        let cached = s.tab_lifecycle.reader(&s.rows[index].id).is_some();
        s.open_row(index);
        if cached { return; }
        let reply = s.ops.rx.recv_timeout(std::time::Duration::from_secs(5)).expect("the row's open worker answers");
        s.ops.tx.send(reply).unwrap();
        s.take_operations(&mut rune::Tx::default());
    };
    for (index, (native_id, live_chat, harness, workspace)) in cases.into_iter().enumerate() {
        s.rows[index].live_chat = Some(live_chat.into());
        open_row(&mut s, index);
        assert_eq!(tab_state::canonical(s.session.as_ref().unwrap()), native_id);
        assert_eq!(s.session.as_ref().unwrap().value["harnessId"], harness);
        assert_eq!(s.session.as_ref().unwrap().value["workspace"]["path"], workspace);
        s.draft.text = format!("draft-{index}");
        s.open = [format!("fold-{index}")].into_iter().collect();
        // Its first frame placed the reader; then it was scrolled.
        s.pending_scroll = None;
        s.scrolled_up = true;
        crate::note_viewport_native(Some(native_id));
        TRANSCRIPT_OFFSET_Y.with(|offset| offset.set(320.0 + index as f32 * 80.0));
    }
    for (index, (native_id, _, harness, workspace)) in cases.into_iter().enumerate() {
        open_row(&mut s, index);
        assert_eq!(tab_state::canonical(s.session.as_ref().unwrap()), native_id);
        assert_eq!(s.session.as_ref().unwrap().value["harnessId"], harness);
        assert_eq!(s.session.as_ref().unwrap().value["workspace"]["path"], workspace);
        assert_eq!(s.draft.text, format!("draft-{index}"));
        assert_eq!(s.open.iter().cloned().collect::<Vec<_>>(), [format!("fold-{index}")]);
        let expected = 320.0 + index as f64 * 80.0;
        assert_eq!(s.pending_scroll, Some((native_id.into(), Some(expected))));
        let mut tx = rune::Tx::default();
        poll(&mut s, 0.0, &mut tx);
        assert!(s.pending_scroll.is_none(), "pending restoration is consumed for this native session only");
        assert!(s.scrolled_up);
    }
    server.join().unwrap();
    open_row(&mut s, 0);
    s.close_tab(1);
    assert_eq!(tab_state::canonical(s.session.as_ref().unwrap()), "fake:one");
    assert_eq!(s.draft.text, "draft-0");
    assert_eq!(s.pending_scroll, Some(("fake:one".into(), Some(320.0))));
    assert_eq!(s.prefs.tab_draft("fake-b:two").as_deref(), Some("draft-1"), "closing a tab only puts it away: its unsent words wait for the chat");
    let reopened = s.tab_lifecycle.reopen().expect("replay metadata retained");
    assert_eq!(s.tab_lifecycle.state.tabs[reopened].session_id.as_deref(), Some("fake-b:two"));
    assert_eq!(s.tab_lifecycle.state.tabs[reopened].harness_id, "fake-b");
    assert_eq!(s.tab_lifecycle.state.tabs[reopened].workspace_path, "/tmp/two");
    TRANSCRIPT_OFFSET_Y.with(|offset| offset.set(0.0));
}

#[test]
fn base16_scenes_use_a_server_palette_without_changing_session_facts() {
    let context = context_details::ContextData::from_value(&serde_json::json!({"context":{"window":10000,"tokens":2400,"percent":24}}),"",0.0);
    assert_eq!(context.context.window,10000.0);
    assert_eq!(context.context.tokens,Some(2400.0));
}

#[test]
fn system_is_the_computers_own_light_or_dark_until_this_window_is_switched() {
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    s.appearance.theme = Some(awui_client::ThemeChoice::System);
    s.follows_device = true;
    let mut rt = rune::Runtime::new(s, crate::view, (1280.0, 800.0), rune::Env::new(false, 1.0));
    let bg = |light: bool| if light { crate::theme::Theme::light().bg } else { crate::theme::Theme::dark().bg };
    let settle = |rt: &mut rune::Runtime<State>| { rt.frame(0.0); rt.update(|s, tx| { crate::poll(s, 0.016, tx); }); rt.frame(0.1); };
    settle(&mut rt);
    assert_eq!(rt.state.theme.bg, bg(true), "a light computer opens it light");
    rt.set_system_dark(true);
    settle(&mut rt);
    assert_eq!(rt.state.theme.bg, bg(false), "and it turns dark with the computer");
    // The palette's switch is this window's own, and back again it follows the computer.
    rt.state.switch_scheme();
    settle(&mut rt);
    assert_eq!((rt.state.theme.bg, rt.state.prefs.has("lightTheme")), (bg(true), true));
    rt.state.switch_scheme();
    settle(&mut rt);
    assert_eq!((rt.state.theme.bg, rt.state.prefs.has("lightTheme"), rt.state.follows_device), (bg(false), false, true));
}
