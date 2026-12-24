//! Runtime and loopback proof for the theme menu and the scheme-library writes.
//! Memory prefs only; servers are loopback fixtures asserting the exact requests.

use crate::prefs::Prefs;
use crate::theme_menu;
use crate::State;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::time::{Duration, Instant};

const OCEAN_BG: &str = "#2b303b";
const NORD_BG: &str = "#2e3440";

fn entry_json(id: Option<&str>, name: &str, polarity: &str, bg: &str, read_only: bool) -> serde_json::Value {
    serde_json::json!({
        "id": id, "name": name, "polarity": polarity,
        "palette": {"base00": bg, "base01": "#343d46", "base08": "#bf616a", "base0A": "#ebcb8b", "base0B": "#a3be8c", "base0C": "#96b5b4", "base0D": "#8fa1b3", "base0E": "#b48ead"},
        "vars": {"--bg": bg, "--surface": "#343d46", "--surface-2": "#4f5b66", "--text": "#eff1f5", "--text-2": "#c0c5ce", "--muted-text": "#a7adba", "--accent": "#8fa1b3", "--accent-fg": "#0f1115", "--danger": "#bf616a", "--warn": "#ebcb8b", "--ok": "#a3be8c", "--info": "#96b5b4", "--thinking": "#b48ead"},
        "themeColor": bg, "fonts": {}, "readOnly": read_only
    })
}

fn library_json(selected: Option<&str>, extra: &[serde_json::Value]) -> String {
    let mut themes = vec![
        entry_json(None, "Stylix", "dark", "#11111b", true),
        entry_json(Some("nord"), "Nord", "dark", NORD_BG, false),
        entry_json(Some("ocean"), "Ocean", "dark", OCEAN_BG, false),
    ];
    themes.extend(extra.iter().cloned());
    serde_json::json!({"themes": themes, "selected": selected, "writable": true, "max": 64}).to_string()
}

fn library(selected: Option<&str>) -> awui_client::ThemeList {
    serde_json::from_str(&library_json(selected, &[])).unwrap()
}

fn ocean_server_theme() -> awui_client::ServerTheme {
    let entry = library(Some("ocean")).themes.into_iter().find(|entry| entry.id.as_deref() == Some("ocean")).unwrap();
    let mut theme = awui_client::ServerTheme { source: "library".into(), name: Some("Ocean".into()), polarity: Some("dark".into()), vars: entry.vars.clone(), ..Default::default() };
    theme.vars = entry.vars;
    theme
}

fn state(base: Option<&str>) -> State {
    let mut s = State::new();
    s.prefs = Prefs::memory();
    s.base = base.map(str::to_string);
    s.settings_kicked = true;
    s.settings.light = false;
    s.appearance.theme = Some(awui_client::ThemeChoice::Base16);
    s.appearance.theme_scheme = Some("ocean".into());
    s.appearance.server_theme = ocean_server_theme();
    s.appearance.library = Some(library(Some("ocean")));
    s.theme = crate::appearance_ui::resolve_theme(s.appearance.theme.as_ref(), Some(&s.appearance.server_theme), false);
    s.kit = crate::kit_for(&s.theme);
    s.chat_kit = s.kit.with_text_scale(1.0);
    let mut draft = crate::settings_ui::sample_draft();
    draft.values.theme = Some(awui_client::ThemeChoice::Base16);
    draft.values.theme_scheme = Some("ocean".into());
    s.settings.draft = Some(draft);
    s
}

fn pump(rt: &mut rune::Runtime<State>, done: impl Fn(&State) -> bool) {
    for _ in 0..2000 {
        rt.update(|s, tx| {
            theme_menu::poll(s, tx);
        });
        rt.frame(0.02);
        if done(&rt.state) {
            return;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    panic!("condition not reached");
}

fn key(rt: &mut rune::Runtime<State>, key: rune::Key) {
    rt.key(rune::KeyEvent { key, mods: rune::Mods::default() });
    for _ in 0..4 {
        rt.frame(1.0 / 60.0);
    }
}

fn read_request(stream: &mut TcpStream) -> String {
    stream.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    let mut bytes = Vec::new();
    let mut buffer = [0; 1024];
    let expected = loop {
        let count = stream.read(&mut buffer).unwrap();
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
        let count = stream.read(&mut buffer).unwrap();
        assert!(count > 0, "body ended before Content-Length");
        bytes.extend_from_slice(&buffer[..count]);
    }
    String::from_utf8(bytes).unwrap()
}

fn reply(stream: &mut TcpStream, status: &str, content_type: &str, body: &str) {
    write!(stream, "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
}

/// A scripted loopback server: each step is (expected request prefix, status, content type, body).
/// Every request is recorded on the returned channel for exact assertions.
fn scripted_server(steps: Vec<(&'static str, &'static str, &'static str, String)>) -> (String, std::thread::JoinHandle<()>, std::sync::mpsc::Receiver<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let (tx, rx) = std::sync::mpsc::channel();
    let handle = std::thread::spawn(move || {
        for (prefix, status, content_type, body) in steps {
            let deadline = Instant::now() + Duration::from_secs(20);
            let mut stream = loop {
                match listener.accept() {
                    Ok((stream, _)) => break stream,
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        assert!(Instant::now() < deadline, "timed out waiting for {prefix}");
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    Err(error) => panic!("accept: {error}"),
                }
            };
            let text = read_request(&mut stream);
            assert!(text.starts_with(prefix), "expected {prefix:?}, got {text:?}");
            tx.send(text).unwrap();
            reply(&mut stream, status, content_type, &body);
        }
    });
    (base, handle, rx)
}

fn body_of(request: &str) -> serde_json::Value {
    let split = request.find("\r\n\r\n").unwrap() + 4;
    serde_json::from_str(&request[split..]).unwrap()
}

fn settings_reply(theme: &str, scheme: Option<&str>) -> String {
    let mut server = crate::settings_ui::sample_draft().view().server;
    server.values.theme = Some(match theme {
        "dark" => awui_client::ThemeChoice::Dark,
        "light" => awui_client::ThemeChoice::Light,
        "base16" => awui_client::ThemeChoice::Base16,
        _ => awui_client::ThemeChoice::System,
    });
    server.values.theme_scheme = scheme.map(str::to_string);
    serde_json::to_string(&server).unwrap()
}

#[test]
fn the_menu_lists_every_choice_with_its_check_and_previews_by_keyboard_and_hover() {
    let s = state(None);
    // No server: the menu still draws from the read already done, and never touches real prefs.
    let mut rt = rune::Runtime::new(s, crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
    rt.frame(0.02);
    let trigger = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("themes")).expect("footer theme trigger");
    assert_eq!(trigger.label.as_deref(), Some("Theme: Ocean"));
    rt.click("themes");
    for _ in 0..6 {
        rt.frame(1.0 / 60.0);
    }
    assert!(rt.state.appearance.theme_menu);
    let labels: Vec<String> = rt.elements().iter().filter(|e| e.role == "menuitemradio").filter_map(|e| e.label.clone()).collect();
    assert_eq!(labels, ["System", "Light", "Dark", "Stylix", "Nord", "Ocean"]);
    let elements_now = rt.elements();
    let texts: Vec<&str> = elements_now.iter().filter_map(|e| e.text.as_deref()).collect();
    assert!(texts.contains(&"Theme") && texts.contains(&"Schemes") && texts.contains(&"follows the device") && texts.contains(&"theme.yml"));
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("theme-manage") && e.label.as_deref() == Some("Manage themes…")));
    // The check stands on the current row (Ocean).
    let elements = rt.elements();
    let ocean_row = elements.iter().position(|e| e.key.as_deref() == Some("theme-opt-scheme-ocean")).expect("ocean row");
    assert!(elements.iter().any(|e| e.key.as_deref() == Some("theme-check") && e.parent == Some(ocean_row)), "check on Ocean");
    assert_eq!(elements.iter().filter(|e| e.key.as_deref() == Some("theme-check")).count(), 1);
    // Opening did not preview: Ocean is committed and painted.
    assert!(!rt.state.appearance.theme_previewing);
    assert_eq!(rt.state.theme.bg, rune::color::hex(OCEAN_BG).unwrap());
    // ArrowDown previews the next choice (current is last, so first go Home, then walk).
    key(&mut rt, rune::Key::Home);
    assert!(rt.state.appearance.theme_previewing);
    assert_eq!(rt.state.theme.bg, crate::theme::Theme::dark().bg, "system preview paints the device look");
    key(&mut rt, rune::Key::Down);
    assert_eq!(rt.state.theme.bg, crate::theme::Theme::light().bg, "Light preview");
    key(&mut rt, rune::Key::Down);
    assert_eq!(rt.state.theme.bg, crate::theme::Theme::dark().bg, "Dark preview");
    key(&mut rt, rune::Key::End);
    assert_eq!(rt.state.theme.bg, rune::color::hex(OCEAN_BG).unwrap(), "Ocean preview");
    key(&mut rt, rune::Key::Down);
    assert_eq!(rt.state.theme.bg, rune::color::hex(OCEAN_BG).unwrap(), "rows clamp at the last");
    // Hover previews too: point at Nord.
    let nord = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("theme-opt-scheme-nord")).expect("nord row");
    rt.pointer_move(nord.rect[0] + nord.rect[2] / 2.0, nord.rect[1] + nord.rect[3] / 2.0);
    for _ in 0..4 {
        rt.frame(1.0 / 60.0);
    }
    assert_eq!(rt.state.theme.bg, rune::color::hex(NORD_BG).unwrap(), "hover preview");
    // Leaving the list restores the committed theme, menu still open.
    rt.pointer_move(640.0, 60.0);
    for _ in 0..4 {
        rt.frame(1.0 / 60.0);
    }
    assert!(rt.state.appearance.theme_menu);
    assert!(!rt.state.appearance.theme_previewing);
    assert_eq!(rt.state.theme.bg, rune::color::hex(OCEAN_BG).unwrap(), "committed theme restored on leave");
    // Escape closes and restores.
    key(&mut rt, rune::Key::Down);
    assert!(rt.state.appearance.theme_previewing);
    key(&mut rt, rune::Key::Escape);
    assert!(!rt.state.appearance.theme_menu);
    assert!(!rt.state.appearance.theme_previewing);
    assert_eq!(rt.state.theme.bg, rune::color::hex(OCEAN_BG).unwrap());
    assert!(rt.elements().iter().filter(|e| e.role == "menuitemradio" && !e.exiting).next().is_none());
}

#[test]
fn choosing_in_the_menu_saves_the_exact_settings_patch() {
    let list_ocean = library_json(Some("ocean"), &[]);
    let list_none = library_json(None, &[]);
    let (base, server, recorded) = scripted_server(vec![
        ("GET /api/themes ", "200 OK", "application/json", list_ocean.clone()),
        ("PUT /api/settings ", "200 OK", "application/json", settings_reply("dark", None)),
        ("GET /api/themes ", "200 OK", "application/json", list_none.clone()),
        ("PUT /api/settings ", "200 OK", "application/json", settings_reply("base16", Some("nord"))),
        ("GET /api/theme ", "200 OK", "application/json", r##"{"source":"file","scheme":"nord","name":"Nord","polarity":"dark","vars":{"--bg":"#2e3440"},"themeColor":"#2e3440","fonts":{}}"##.to_string()),
    ]);
    let mut rt = rune::Runtime::new(state(Some(&base)), crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
    rt.frame(0.02);
    rt.click("themes");
    pump(&mut rt, |s| s.appearance.library_rx.is_none() && s.appearance.theme_menu);
    rt.click_by_role("menuitemradio", "Dark");
    pump(&mut rt, |s| s.appearance.theme == Some(awui_client::ThemeChoice::Dark) && s.appearance.theme_save_rx.is_none());
    assert!(!rt.state.appearance.theme_menu);
    assert_eq!(rt.state.theme.bg, crate::theme::Theme::dark().bg);
    rt.click("themes");
    pump(&mut rt, |s| s.appearance.library_rx.is_none() && s.appearance.theme_menu);
    rt.click_by_role("menuitemradio", "Nord");
    pump(&mut rt, |s| s.appearance.theme_scheme.as_deref() == Some("nord") && s.appearance.theme_save_rx.is_none());
    server.join().unwrap();
    let requests: Vec<String> = recorded.try_iter().collect();
    assert_eq!(requests.len(), 5, "{requests:?}");
    assert_eq!(body_of(&requests[1]), serde_json::json!({"theme":"dark"}));
    assert_eq!(body_of(&requests[3]), serde_json::json!({"theme":"base16","themeScheme":"nord"}));
}

#[test]
fn manage_themes_opens_settings_at_appearance() {
    let mut rt = rune::Runtime::new(state(None), crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
    rt.frame(0.02);
    rt.click("themes");
    for _ in 0..4 {
        rt.frame(1.0 / 60.0);
    }
    rt.click("theme-manage");
    for _ in 0..6 {
        rt.frame(1.0 / 60.0);
    }
    assert!(rt.state.settings.open);
    assert_eq!(rt.state.settings.section, crate::settings_ui::section_at("look"));
    assert!(!rt.state.appearance.theme_menu);
    assert!(rt.elements().iter().any(|e| e.text.as_deref() == Some("Schemes")));
}

fn settings_state(base: &str, selected: &str) -> State {
    let mut s = state(Some(base));
    let list = library(Some(selected));
    // The committed pick, the draft, and the library's selected id agree, as the server holds them.
    s.appearance.theme_scheme = Some(selected.to_string());
    if let Some(entry) = list.themes.iter().find(|entry| entry.id.as_deref() == Some(selected)) {
        s.appearance.server_theme = awui_client::ServerTheme { source: "library".into(), name: Some(entry.name.clone()), polarity: Some("dark".into()), vars: entry.vars.clone(), ..Default::default() };
    }
    s.appearance.library = Some(list);
    if let Some(draft) = &mut s.settings.draft {
        draft.values.theme_scheme = Some(selected.to_string());
    }
    s.theme = crate::appearance_ui::resolve_theme(s.appearance.theme.as_ref(), Some(&s.appearance.server_theme), false);
    s.kit = crate::kit_for(&s.theme);
    s.chat_kit = s.kit.with_text_scale(1.0);
    s.settings.open = true;
    s.settings.section = crate::settings_ui::section_at("look");
    s
}

fn appearance_view(s: &State, _: &mut rune::Cx<State>) -> rune::El { theme_menu::library(s) }

#[test]
fn chosen_face_reveals_from_its_inset_without_scaling_the_radio_and_reduced_motion_skips_the_reveal() {
    let (base, server, _) = scripted_server(vec![]);
    let reduced = settings_state(&base, "ocean");
    let mut rt = rune::Runtime::new(reduced, appearance_view, (880.0, 280.0), rune::Env::new(true, 1.0));
    rt.set_system_reduced_motion(true);
    rt.frame(0.0);
    for _ in 0..60 { rt.frame(1.0 / 60.0); }
    let elements = rt.elements();
    assert!(elements.iter().any(|e| e.key.as_deref().is_some_and(|key| key.starts_with("scheme-"))), "library draws the persisted schemes");
    let face = elements.iter().find(|e| e.key.as_deref() == Some("scheme-card-scheme:ocean")).unwrap();
    let highlight = elements.iter().find(|e| e.key.as_deref() == Some("scheme-chosen-scheme:ocean"));
    let expected = crate::theme::srgb_mix(rt.state.theme.accent, rt.state.theme.raised(), 0.10);
    let Some(info) = highlight else { panic!("selection highlight missing; face before reduction: {face:?}") };
    assert_eq!(info.fill, expected, "chosen face is raised then ten percent accent");
    assert_eq!(info.rect, face.rect, "Reduced Motion shows the complete bounded face at once");
    let radio = rt.elements().into_iter().find(|e| e.role == "radio" && e.label.as_deref() == Some("Ocean")).unwrap();
    assert_eq!(radio.role, "radio");
    assert_eq!(rt.state.settings.draft.as_ref().unwrap().values.theme_scheme.as_deref(), Some("ocean"), "the chosen wash always names its actual selected scheme");
    rt.set_system_reduced_motion(false);
    for _ in 0..90 { rt.frame(1.0 / 60.0); }
    rt.click_by_role("radio", "Nord");
    rt.frame(1.0 / 60.0);
    rt.frame(1.0 / 60.0);
    let face = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("scheme-card-scheme:nord")).unwrap().rect;
    let foreground = rt.elements().into_iter().find(|e| e.role == "radio" && e.label.as_deref() == Some("Nord")).unwrap();
    let reveal = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("scheme-chosen-scheme:nord")).expect("new highlighted theme face");
    assert!(reveal.rect[2] < face[2], "choosing a theme reveals width from the centre: {reveal:?} in {face:?}");
    assert!(reveal.rect[3] < face[3], "the wash grows vertically, not as a scale of its text: {reveal:?}");
    let nord = rt.elements().into_iter().find(|e| e.role == "radio" && e.label.as_deref() == Some("Nord")).unwrap();
    assert_eq!(foreground.rect, nord.rect, "the radio never moves during highlight motion");
    for _ in 0..90 { rt.frame(1.0 / 60.0); }
    let settled = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("scheme-chosen-scheme:nord")).unwrap();
    assert_eq!(settled.rect, face, "the completed highlight covers the card without overflowing it");
    for width in [132.0, 142.0, 390.0, 878.0, 1600.0, 2048.0] {
        let (columns, card) = crate::theme_menu::scheme_grid(width);
        assert!(columns as f32 * card + 10.0 * (columns - 1) as f32 <= width + 0.0001, "{columns} cards at {width} overflowed by a partial track");
    }
    drop(rt);
    server.join().unwrap();
}

#[test]
fn delete_guards_the_theme_in_use_and_undo_restores_the_same_id() {
    let yaml = "system: \"base16\"\nname: \"Ocean\"\n";
    let without_ocean = {
        let mut list = library(Some("nord"));
        list.themes.retain(|entry| entry.id.as_deref() != Some("ocean"));
        serde_json::to_string(&list).unwrap()
    };
    let with_ocean = library_json(Some("nord"), &[]);
    let (base, server, recorded) = scripted_server(vec![
        ("DELETE /api/themes/ocean ", "200 OK", "application/json", serde_json::json!({"id":"ocean","yaml":yaml}).to_string()),
        ("GET /api/themes ", "200 OK", "application/json", without_ocean),
        ("POST /api/themes ", "201 Created", "application/json", entry_json(Some("ocean"), "Ocean", "dark", OCEAN_BG, false).to_string()),
        ("GET /api/themes ", "200 OK", "application/json", with_ocean),
    ]);
    let mut rt = rune::Runtime::new(settings_state(&base, "nord"), crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
    for _ in 0..6 {
        rt.frame(1.0 / 60.0);
    }
    let nord_delete = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("scheme-delete-nord")).expect("nord delete");
    assert!(nord_delete.disabled, "the theme in use cannot be deleted");
    let ocean_delete = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("scheme-delete-ocean")).expect("ocean delete");
    assert!(!ocean_delete.disabled);
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("scheme-duplicate-nord")));
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("scheme-upload")));
    rt.click("scheme-delete-ocean");
    pump(&mut rt, |s| s.appearance.theme_lib_removed.as_ref().is_some_and(|removed| removed.0 == "ocean") && !s.appearance.theme_lib_busy);
    assert_eq!(rt.state.toasts.undo_front_id().is_some(), true);
    let action = rt.elements().into_iter().find(|e| e.key.as_deref().is_some_and(|key| key.starts_with("toast-action-"))).expect("undo toast action");
    assert_eq!(action.label.as_deref(), Some("Undo Ctrl+Z"));
    let action_key = action.key.clone().expect("toast action key");
    rt.click(&action_key);
    pump(&mut rt, |s| s.appearance.theme_lib_removed.is_none() && !s.appearance.theme_lib_busy && s.appearance.library.as_ref().is_some_and(|list| list.themes.iter().any(|entry| entry.id.as_deref() == Some("ocean"))));
    server.join().unwrap();
    let requests: Vec<String> = recorded.try_iter().collect();
    assert_eq!(requests.len(), 4, "{requests:?}");
    assert!(requests[0].starts_with("DELETE /api/themes/ocean "));
    assert_eq!(body_of(&requests[2]), serde_json::json!({"yaml": yaml, "id": "ocean"}));
}

#[test]
fn duplicate_export_and_upload_act_on_the_server_files() {
    let nord_copy = entry_json(Some("nord-copy"), "Nord copy", "dark", NORD_BG, false);
    let with_copy = library_json(Some("nord"), &[nord_copy]);
    let uploaded = entry_json(Some("uploaded"), "Uploaded", "dark", "#112233", false);
    let with_uploaded = library_json(Some("nord"), &[uploaded]);
    let export_yaml = "system: \"base16\"\nname: \"Nord\"\n";
    let upload_yaml = "system: \"base16\"\nname: \"Uploaded\"\n";
    let (base, server, recorded) = scripted_server(vec![
        ("POST /api/themes ", "201 Created", "application/json", entry_json(Some("nord-copy"), "Nord copy", "dark", NORD_BG, false).to_string()),
        ("GET /api/themes ", "200 OK", "application/json", with_copy),
        ("GET /api/themes/nord/file ", "200 OK", "text/yaml; charset=utf-8", export_yaml.to_string()),
        ("POST /api/themes ", "201 Created", "application/json", entry_json(Some("uploaded"), "Uploaded", "dark", "#112233", false).to_string()),
        ("GET /api/themes ", "200 OK", "application/json", with_uploaded),
    ]);
    let mut rt = rune::Runtime::new(settings_state(&base, "nord"), crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
    for _ in 0..6 {
        rt.frame(1.0 / 60.0);
    }
    // Duplicate Nord: the editor opens prefilled, and its Save makes the copy (THEMES-b).
    rt.click("scheme-duplicate-nord");
    for _ in 0..6 {
        rt.frame(1.0 / 60.0);
    }
    assert!(rt.state.appearance.theme_editor.is_some(), "Duplicate opens the editor");
    rt.click("theme-editor-save");
    pump(&mut rt, |s| !s.appearance.theme_lib_busy && s.appearance.theme_editor.is_none() && s.appearance.library.as_ref().is_some_and(|list| list.themes.iter().any(|entry| entry.id.as_deref() == Some("nord-copy"))));
    assert!(rt.elements().iter().any(|e| e.text.as_deref() == Some("Made “Nord copy”.")));
    // Export Nord through the save dialog into a temp file.
    rt.click("scheme-export-nord");
    pump(&mut rt, |s| !s.appearance.theme_lib_busy && s.appearance.theme_lib_rx.is_none());
    for _ in 0..4 {
        rt.frame(1.0 / 60.0);
    }
    let target = std::env::temp_dir().join(format!("awui-theme-export-test-{}.yml", std::process::id()));
    rt.resolve_save_file_dialog(Some(rune::SaveFileChoice { path: target.clone(), filter_index: None })).expect("save dialog open");
    for _ in 0..6 {
        rt.frame(1.0 / 60.0);
    }
    assert_eq!(std::fs::read_to_string(&target).unwrap(), export_yaml);
    let _ = std::fs::remove_file(&target);
    // Upload a picked .yml.
    rt.click("scheme-upload");
    pump(&mut rt, |s| !s.appearance.theme_upload_wanted);
    for _ in 0..4 {
        rt.frame(1.0 / 60.0);
    }
    rt.resolve_file_dialog_handle(Some(rune::FileHandle::from_bytes("uploaded.yml", upload_yaml.as_bytes().to_vec()))).expect("pick dialog open");
    pump(&mut rt, |s| !s.appearance.theme_lib_busy && s.appearance.library.as_ref().is_some_and(|list| list.themes.iter().any(|entry| entry.id.as_deref() == Some("uploaded"))));
    assert!(rt.elements().iter().any(|e| e.text.as_deref() == Some("Added “Uploaded”.")));
    // An oversized pick is refused before any request.
    rt.click("scheme-upload");
    pump(&mut rt, |s| !s.appearance.theme_upload_wanted);
    for _ in 0..4 {
        rt.frame(1.0 / 60.0);
    }
    rt.resolve_file_dialog_handle(Some(rune::FileHandle::from_bytes("big.yml", vec![b'x'; 70 * 1024]))).expect("pick dialog open");
    for _ in 0..6 {
        rt.frame(1.0 / 60.0);
    }
    assert_eq!(rt.state.appearance.theme_lib_error.as_deref(), Some("A theme file is at most 64 KB"));
    server.join().unwrap();
    let requests: Vec<String> = recorded.try_iter().collect();
    assert_eq!(requests.len(), 5, "{requests:?}");
    let dup = body_of(&requests[0]);
    assert_eq!(dup["name"], "Nord copy");
    assert_eq!(dup["variant"], "dark");
    assert_eq!(dup["palette"]["base00"], NORD_BG);
    assert!(dup.get("fonts").is_none(), "no fonts key when none are set: {dup}");
    assert!(requests[2].starts_with("GET /api/themes/nord/file "));
    assert_eq!(body_of(&requests[3]), serde_json::json!({"yaml": upload_yaml}));
}

