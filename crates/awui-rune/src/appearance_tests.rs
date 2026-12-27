//! Loopback and Runtime proof for Rune's server-backed Appearance controls.
use crate::appearance_ui;
use crate::appearance_scene;
use crate::prefs::Prefs;
use crate::{State, appearance_state, poll};
use std::io::{Read, Write};
use std::net::TcpListener;

fn state(base: &str) -> State {
    let mut s = State::new();
    s.base = Some(base.into());
    s.session = Some(crate::session::Session::recorded(base, "appearance-fixture", serde_json::json!({
        "chatId":"appearance-fixture","harnessId":"fake","status":"idle","title":"Appearance","items":[],"pending":[],"config":{},"capabilities":{},"workspace":{"id":"appearance-project","path":"/tmp/appearance-project","name":"appearance"}
    })));
    s.settings_kicked = true;
    s
}


fn request(socket: &mut std::net::TcpStream) -> String {
    socket.set_read_timeout(Some(std::time::Duration::from_secs(5))).unwrap();
    let mut bytes = Vec::new();
    let mut buffer = [0; 1024];
    let expected = loop {
        let count = socket.read(&mut buffer).unwrap();
        assert!(count > 0, "request ended before its declared body");
        bytes.extend_from_slice(&buffer[..count]);
        let Some(split) = bytes.windows(4).position(|window| window == b"\r\n\r\n").map(|at| at + 4) else { continue };
        let headers = String::from_utf8_lossy(&bytes[..split]);
        let length = headers.lines().find_map(|line| {
            let (name, value) = line.split_once(':')?;
            name.eq_ignore_ascii_case("content-length").then(|| value.trim().parse::<usize>().unwrap())
        }).unwrap_or(0);
        break split + length;
    };
    while bytes.len() < expected {
        let count = socket.read(&mut buffer).unwrap();
        assert!(count > 0, "body ended before Content-Length");
        bytes.extend_from_slice(&buffer[..count]);
    }
    String::from_utf8(bytes).unwrap()
}

fn theme_list_json() -> String {
    serde_json::json!({
        "themes":[
            {"id":"ocean","name":"Ocean","polarity":"dark","palette":{"base00":"#2b303b","base08":"#bf616a","base0D":"#8fa1b3"},"vars":{"--bg":"#2b303b"},"themeColor":"#2b303b","fonts":{},"readOnly":true},
            {"id":"broken","name":"Broken","polarity":"light","palette":{},"vars":{},"themeColor":null,"fonts":{},"readOnly":false,"problem":"parse error"}
        ],"selected":null,"writable":false,"max":64
    }).to_string()
}
fn theme_json() -> String {
    serde_json::json!({"source":"file","scheme":"ocean","name":"Ocean","polarity":"dark","vars":{"--bg":"#2b303b","--text":"#eff1f5"},"themeColor":"#2b303b","fonts":{}}).to_string()
}
fn reply(socket: &mut std::net::TcpStream, body: &str) {
    write!(socket, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
}


#[test]
fn appearance_controls_edit_and_save_the_exact_web_patch_and_apply_live() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let settings = crate::settings_ui::sample_draft().view().server;
    let settings_json = serde_json::to_value(&settings).unwrap();
    let harness = serde_json::json!({
        "version":"0.0.3","build":"fixture","auth":{"mode":"local","remoteEnabled":false,"username":null},
        "harnesses":[{"accent":"link","available":true,"capabilities":{},"displayName":"Fake","id":"fake","overrides":{},"version":"fake-1","warnings":[]}],
        "roots":[],"home":"/tmp/awui-appear-fixture","limits":{},"modelPrefs":{},"pairing":{"urls":[]},"startHarness":"fake","theme":{"active":"built-in"},
        "ui":{"autocollapseSidebar":true,"showStatusBar":false,"herdr":false}
    }).to_string();
    let (accepted_tx, accepted_rx) = std::sync::mpsc::channel();
    let server = std::thread::spawn(move || {
        // The independent initial reads arrive in any order. Route all reads by path until the PUT.
        loop {
            let (mut socket, _) = listener.accept().unwrap();
            let text = request(&mut socket);
            if text.starts_with("PUT /api/settings ") {
                let split = text.find("\r\n\r\n").unwrap() + 4;
                let body: serde_json::Value = serde_json::from_str(&text[split..]).unwrap();
                assert_eq!(body.as_object().unwrap().len(), 8);
                for key in ["theme", "themeScheme", "textScale", "sidebarStyle", "toolStyle", "density", "showStatusBar", "followupMode"] { assert!(body.get(key).is_some(), "missing {key}"); }
                assert_eq!(body["theme"], "base16");
                assert_eq!(body["themeScheme"], "ocean");
                assert!((body["textScale"].as_f64().unwrap() - 1.22).abs() < 0.001);
                assert_eq!(body["sidebarStyle"], "compact");
                assert_eq!(body["toolStyle"], "zen");
                assert_eq!(body["followupMode"], "queue");
                assert_eq!(body["density"], "compact");
                assert_eq!(body["showStatusBar"], true);
                let mut accepted = settings_json.clone();
                for (key, value) in body.as_object().unwrap() { accepted["values"][key] = value.clone(); }
                let accepted_doc: awui_client::ServerSettings = serde_json::from_value(accepted.clone()).expect("accepted settings document");
                accepted_tx.send(accepted_doc).unwrap();
                reply(&mut socket, &accepted.to_string());
                break;
            }
            if text.starts_with("GET /api/bootstrap ") { reply(&mut socket, &harness); }
            else if text.starts_with("GET /api/themes ") { reply(&mut socket, &theme_list_json()); }
            else if text.starts_with("GET /api/settings ") { reply(&mut socket, &settings_json.to_string()); }
            else if text.starts_with("GET /api/theme ") { reply(&mut socket, &theme_json()); }
            else if text.starts_with("GET /api/workspaces/appearance-project/github ") { reply(&mut socket, &serde_json::json!({"available":false,"reason":"Not a GitHub project"}).to_string()); }
            else if text.starts_with("GET /api/chats/appearance-fixture/tasks ") { reply(&mut socket, &serde_json::json!({"tasks":[]}).to_string()); }
            else if text.starts_with("GET /api/chats/appearance-fixture/second-opinions ") { reply(&mut socket, &serde_json::json!([]).to_string()); }
            else if text.starts_with("GET /api/chats/appearance-fixture ") { reply(&mut socket, &serde_json::json!({"chatId":"appearance-fixture","harnessId":"fake","status":"idle","title":"Appearance","items":[],"pending":[],"config":{},"capabilities":{},"workspace":{"id":"appearance-project","path":"/tmp/appearance-project","name":"appearance"}}).to_string()); }
            else if text.starts_with("GET /api/mcp/inventory ") { reply(&mut socket, &serde_json::json!({"scope":"appearance fixture","groups":[],"awui":{"harnessId":"awui","displayName":"Awui","installed":false,"source":null,"note":null,"servers":[]}}).to_string()); }
            else if text.starts_with("GET /api/sessions ") { reply(&mut socket, &serde_json::json!({"sessions":[],"workspaces":[]}).to_string()); }
            else if text.starts_with("GET /api/chats/appearance-fixture/review-threads ") { reply(&mut socket, &serde_json::json!([]).to_string()); }
            else if text.starts_with("GET /api/chats/appearance-fixture/second-opinion ") { reply(&mut socket, &serde_json::json!([]).to_string()); }
            else if text.starts_with("GET /api/chats/appearance-fixture/side ") { reply(&mut socket, &serde_json::json!([]).to_string()); }
            else if text.starts_with("GET /api/races ") { reply(&mut socket, &serde_json::json!([]).to_string()); }
            else if text.starts_with("GET /api/memory/status ") { reply(&mut socket, &serde_json::json!({"enabled":false,"path":"","chapters":0,"notes":0,"appendices":0}).to_string()); }
            else { panic!("unsupported read route: {text}"); }
        }
        // The save re-reads the theme and the memory book, in either order.
        loop {
            let (mut socket, _) = listener.accept().unwrap();
            if request(&mut socket).starts_with("GET /api/theme ") { reply(&mut socket, &theme_json()); break; }
        }
    });
    let mut s = state(&base);
    s.open_settings();
    s.settings.section = crate::settings_ui::section_at("look");
    let mut rt = rune::Runtime::new(s, crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
    for step in 0..1000 {
        rt.update(|s, tx| { poll(s, step as f64 / 60.0, tx); });
        rt.frame(0.02);
        if rt.state.appearance.library.is_some() && rt.state.settings.draft.is_some() { break; }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    assert!(rt.state.appearance.library.is_some(), "library read");
    assert!(rt.state.settings.draft.is_some(), "settings read");
    assert!(rt.elements().iter().any(|e| e.text.as_deref() == Some("Cannot be used")), "broken scheme remains visible but disabled");
    rt.click("theme-picker-trigger");
    rt.frame(0.1);
    rt.click_by_role("option", "Dark");
    rt.frame(0.1);
    assert_eq!(rt.state.settings.draft.as_ref().unwrap().values.theme, Some(awui_client::ThemeChoice::Dark));
    rt.click_by_role("radio", "Ocean");
    rt.frame(0.1);
    assert_eq!(rt.state.settings.draft.as_ref().unwrap().values.theme_scheme.as_deref(), Some("ocean"));
    rt.update(|_, tx| tx.scroll_into_view_in("settings-pane", "chat-text-scale".to_string()));
    rt.frame(0.1);
    rt.click("chat-text-scale");
    rt.key(rune::KeyEvent { key: rune::Key::End, mods: rune::Mods::default() });
    for _ in 0..13 { rt.key(rune::KeyEvent { key: rune::Key::Left, mods: rune::Mods::default() }); }
    rt.frame(0.1);
    assert!((rt.state.settings.draft.as_ref().unwrap().values.text_scale.unwrap() - 1.22).abs() < 0.001);
    rt.update(|_, tx| tx.scroll_into_view_in("settings-pane", "sidebar-1".to_string()));
    rt.frame(0.1);
    rt.click("sidebar-1");
    rt.frame(0.1);
    rt.update(|_, tx| tx.scroll_into_view_in("settings-pane", "tools-2".to_string()));
    rt.frame(0.1);
    rt.click("tools-2");
    rt.frame(0.1);
    rt.update(|_, tx| tx.scroll_into_view_in("settings-pane", "density-1".to_string()));
    rt.frame(0.1);
    rt.click("density-1");
    rt.frame(0.1);
    assert_eq!(rt.state.settings.draft.as_ref().unwrap().values.density, Some(awui_client::Density::Compact));
    rt.update(|_, tx| tx.scroll_into_view_in("settings-pane", "followup-1".to_string()));
    rt.frame(0.1);
    rt.click("followup-1");
    rt.frame(0.1);
    assert_eq!(rt.state.settings.draft.as_ref().unwrap().values.followup_mode, Some(awui_client::FollowupMode::Queue));
    rt.click_by_role("tab", "Layout");
    rt.frame(0.1);
    rt.click("switch-Status bar");
    rt.frame(0.1);
    assert_eq!(rt.state.appearance.text_scale, 1.0, "draft edits do not apply before acceptance");
    rt.click("save-button");
    for step in 0..1000 {
        rt.update(|s, tx| { poll(s, (40 + step) as f64 / 60.0, tx); });
        rt.frame(0.05);
        if rt.state.settings.saved { break; }
        std::thread::yield_now();
    }
    assert!((rt.state.appearance.text_scale - 1.22).abs() < 0.001);
    assert_eq!(rt.state.appearance.theme, Some(awui_client::ThemeChoice::Base16));
    assert_eq!(rt.state.appearance.tool_style, Some(awui_client::ToolStyle::Zen));
    assert_eq!(rt.state.appearance.sidebar_style, Some(awui_client::SidebarStyle::Compact));
    assert!(rt.state.appearance.show_status_bar);
    assert_eq!(rt.state.followup_mode, Some(awui_client::FollowupMode::Queue));
    for step in 0..1000 {
        rt.update(|s, tx| { poll(s, (100 + step) as f64 / 60.0, tx); });
        rt.frame(0.02);
        if rt.state.theme.bg == rune::color::hex("#2b303b").unwrap() { break; }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    assert_eq!(rt.state.theme.bg, rune::color::hex("#2b303b").unwrap());
    assert!((rt.state.chat_kit.ty.body.size - 17.69).abs() < 0.01);
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("status-bar")));
    server.join().unwrap();
    let baseline = accepted_rx.recv().unwrap();
    assert!((baseline.values.text_scale.unwrap() - 1.22).abs() < 0.001);
    let mut reset = awui_view::settings::SettingsDraft::from_responses(baseline, &[]);
    reset.values.text_scale = Some(1.0);
    assert_eq!(reset.patch(), serde_json::json!({"textScale":1.0}));
}

#[test]
fn text_scale_defaults_do_not_write_null_but_a_real_default_is_written() {
    let mut draft = crate::settings_ui::sample_draft();
    assert_eq!(draft.patch(), serde_json::json!({}));
    draft.values.text_scale = Some(1.0);
    assert_eq!(draft.patch(), serde_json::json!({}), "Default over server null is no invented write");
    draft.values.text_scale = Some(1.22);
    assert_eq!(draft.patch(), serde_json::json!({"textScale":1.22}));
}

#[test]
fn sidecompact_and_tool_style_change_actual_geometry_and_transcript_structure() {
    let mut s = State::new();
    s.appearance = appearance_state::Appearance { theme: Some(awui_client::ThemeChoice::Light), text_scale: 0.92, sidebar_style: Some(awui_client::SidebarStyle::Compact), tool_style: Some(awui_client::ToolStyle::Zen), density: Some(awui_client::Density::Compact), show_status_bar: true, ..Default::default() };
    s.sidebar_pref = Some(true);
    *s.sessions = crate::inbox::demo_overview(&crate::feed::inbox(12), crate::wall_ms());
    s.inbox = crate::inbox::inbox(&s.sessions, crate::wall_ms());
    s.rows = s.inbox.rows.clone();
    s.load_record(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/showcase.json")));
    s.messages.clear();
    let mut rt = rune::Runtime::new(s, crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
    rt.frame(0.0);
    for turn in &mut rt.state.turns { if let Some(p) = &turn.process { rt.state.open.insert(format!("proc-{}", p.id)); } }
    let process = rt.elements().into_iter().find(|e| e.key.as_deref().is_some_and(|key| key.starts_with("proc-"))).expect("process");
    rt.click(process.key.as_deref().unwrap());
    rt.update(|_, tx| tx.scroll_into_view_in("transcript", process.key.clone().unwrap()));
    for _ in 0..12 { rt.frame(1.0 / 60.0); }
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("status-bar")));
    let process = rt.elements().into_iter().find(|e| e.key.as_deref().is_some_and(|key| key.starts_with("proc-"))).expect("process");
    assert_eq!(process.fill, rune::Color::TRANSPARENT);
    let row = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("call-show-2-head")).expect("tool row");
    // Zen's line is its fixed 24 px recipe (`tool-card.css`), compact density or not.
    assert_eq!(row.rect[3], 24.0);
    rt.update(|_, tx| tx.scroll_into_view_in("sessions-list", "slot-0".to_string()));
    for _ in 0..3 { rt.frame(1.0 / 60.0); }
    let sidebar = rt.elements().into_iter().find(|e| e.key.as_deref().is_some_and(|key| key.starts_with("session-") && !key.contains("menu") && !key.contains("rows") && !key.contains("list"))).expect("session row");
    assert_eq!(sidebar.rect[3], 28.0);
    rt.update(|_, tx| tx.scroll_into_view_in("transcript", "md-1-0-0".to_string()));
    for _ in 0..3 { rt.frame(1.0 / 60.0); }
    let prose = |rt: &rune::Runtime<_>| rt.elements().into_iter().find(|e| e.role == "text" && e.text.as_deref() == Some("Echo: showcase")).and_then(|e| e.text_style).map(|style| style.size).expect("Markdown text style");
    assert!((prose(&rt) - 14.5 * 0.92).abs() < 0.01);
    let menu_size = rt.elements().into_iter().find(|e| e.role == "text" && e.text.as_deref() == Some("Recent")).and_then(|e| e.text_style).map(|style| style.size);
    rt.update(|s, _| { s.appearance.text_scale = 1.22; s.chat_kit = s.kit.with_text_scale(1.22); });
    rt.update(|s, _| s.refresh_transcript_memo());
    for _ in 0..8 { rt.frame(1.0 / 60.0); }
    assert!((prose(&rt) - 14.5 * 1.22).abs() < 0.01);
    assert_eq!(rt.elements().into_iter().find(|e| e.role == "text" && e.text.as_deref() == Some("Recent")).and_then(|e| e.text_style).map(|style| style.size), menu_size, "menus keep their own text size");
    let markdown = rt.elements().into_iter().find(|e| e.key.as_deref().is_some_and(|key| key.starts_with("md-"))).expect("Markdown");
    assert!(markdown.rect[3] > 0.0);
}

#[test]
fn the_390_pixel_sheet_stacks_choice_controls_and_keeps_their_labels() {
    let mut s = State::new();
    appearance_scene::scene(&mut s, false, true);
    let mut rt = rune::Runtime::new(s, crate::view, (390.0, 844.0), rune::Env::new(true, 1.0));
    for _ in 0..4 { rt.frame(1.0 / 60.0); }
    let group = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("width")).expect("width choice");
    assert!(group.rect[2] > 190.0, "the choices use their row instead of covering its words: {group:?}");
    let trigger = rt.elements().into_iter().position(|e| e.key.as_deref() == Some("theme-picker-trigger")).expect("theme trigger");
    // The web's Select reads "base16" for a library pick; the scheme's name is the row's hint.
    assert!(rt.elements().into_iter().any(|e| e.parent == Some(trigger) && e.key.as_deref() == Some("value") && e.text.as_deref() == Some("base16")));
    for element in rt.elements().into_iter().filter(|e| e.key.as_deref().is_some_and(|key| matches!(key, "width" | "density" | "sidebar") || key.ends_with("-head"))) {
        assert!(element.rect[0] >= 0.0 && element.rect[0] + element.rect[2] <= 390.0, "inside the sheet: {:?}", element.key);
    }
}

/// P17: the Motion row is a progress-style preference (device-local `liquidEffects`, on by
/// default), kept apart from accessibility reduction. Flipping it writes the device pref, not
/// the server's draft, and the simple track keeps its lit stops and bead without the wash.
#[test]
fn the_motion_row_is_a_progress_style_not_a_server_setting() {
    let mut s = State::new();
    s.prefs = Prefs::memory();
    appearance_scene::scene(&mut s, false, false);
    let mut rt = rune::Runtime::new(s, crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
    rt.frame(0.0);
    assert!(appearance_ui::liquid(&rt.state), "Liquid is the default");
    assert!(!rt.state.settings.draft.as_ref().unwrap().dirty(), "the scene's draft starts clean");
    rt.update(|_, tx| tx.scroll_into_view_in("settings-pane", "motion-1".to_string()));
    rt.frame(0.1);
    rt.click_by_role("button", "Simple bars");
    rt.frame(0.0);
    assert!(!appearance_ui::liquid(&rt.state), "Simple bars turns the decoration off");
    assert!(!rt.state.settings.draft.as_ref().unwrap().dirty(), "no config.yml key is written by the progress choice");
    // The draft has other changes pending only when a real server field changed.
    assert!(rt.state.prefs.flag_or("liquidEffects", true) == false, "the choice is remembered on this device");
    rt.click_by_role("button", "Liquid");
    rt.frame(0.0);
    assert!(appearance_ui::liquid(&rt.state));
    // Reduced motion is an independent accessibility switch: Liquid can be on while it is set.
    rt.update(|_, tx| tx.scroll_into_view_in("settings-pane", "switch-reduce-motion".to_string()));
    rt.frame(0.1);
    rt.click("switch-reduce-motion");
    rt.frame(0.0);
    assert!(rt.state.reduced);
    assert!(appearance_ui::liquid(&rt.state), "Reduce motion does not change the progress style");
}

/// P17: Simple bars drops the wash, the meniscus and the neck from the effort track but keeps
/// its lit stops and its bead; reduced-motion does not change that rendering decision.
#[test]
fn simple_bars_keeps_the_effort_stops_and_bead_without_the_wash() {
    let mut s = State::new();
    s.prefs = Prefs::memory();
    s.prefs.set_flag("liquidEffects", false);
    appearance_scene::scene(&mut s, false, false);
    s.effort_open = true;
    let mut rt = rune::Runtime::new(s, crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
    rt.frame(0.0);
    let keys: Vec<String> = rt.elements().into_iter().filter_map(|e| e.key).collect();
    assert!(keys.iter().any(|k| k == "effort-fill"), "a plain fill stands in for the wash");
    assert!(keys.iter().all(|k| k != "effort-wash"), "no liquid wash under Simple bars");
    assert!(keys.iter().all(|k| k != "effort-neck"), "no meniscus neck under Simple bars");
    assert!(keys.iter().any(|k| k == "effort-bead"), "the bead stays");
    assert!(keys.iter().any(|k| k == "effort-stop-0"), "the stops stay");
    let mut s2 = State::new();
    s2.prefs = Prefs::memory();
    appearance_scene::scene(&mut s2, false, false);
    s2.effort_open = true;
    let mut rt = rune::Runtime::new(s2, crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
    rt.frame(0.0);
    let keys: Vec<String> = rt.elements().into_iter().filter_map(|e| e.key).collect();
    assert!(keys.iter().any(|k| k == "effort-wash"), "Liquid keeps the wash");
}
