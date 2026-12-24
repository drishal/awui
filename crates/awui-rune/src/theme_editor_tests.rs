//! Runtime and loopback proof for the base16 theme editor: Duplicate/Edit/New open it prefilled,
//! typing a whole hex recolours, an invalid hex never enters the palette, and Save sends the exact
//! scheme POST/PUT. Memory prefs only; servers are loopback fixtures asserting the exact requests.

use crate::prefs::Prefs;
use crate::theme_editor;
use crate::theme_menu;
use crate::State;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::time::{Duration, Instant};

const NORD_BG: &str = "#2e3440";
const OCEAN_BG: &str = "#2b303b";

fn full_palette(bg: &str) -> serde_json::Map<String, serde_json::Value> {
    let values = [
        ("base00", bg), ("base01", "#343d46"), ("base02", "#4f5b66"), ("base03", "#65737e"), ("base04", "#a7adba"),
        ("base05", "#c0c5ce"), ("base06", "#d8dee9"), ("base07", "#eff1f5"), ("base08", "#bf616a"), ("base09", "#d08770"),
        ("base0A", "#ebcb8b"), ("base0B", "#a3be8c"), ("base0C", "#96b5b4"), ("base0D", "#8fa1b3"), ("base0E", "#b48ead"), ("base0F", "#ab7967"),
    ];
    values.iter().map(|(key, value)| (key.to_string(), serde_json::Value::String(value.to_string()))).collect()
}

fn entry_json(id: Option<&str>, name: &str, bg: &str, read_only: bool) -> serde_json::Value {
    serde_json::json!({
        "id": id, "name": name, "polarity": "dark", "palette": full_palette(bg),
        "vars": {"--bg": bg, "--surface": "#343d46", "--surface-2": "#4f5b66", "--text": "#eff1f5", "--text-2": "#c0c5ce", "--accent": "#8fa1b3"},
        "themeColor": bg, "fonts": {}, "readOnly": read_only
    })
}

fn library_json(selected: Option<&str>, extra: &[serde_json::Value]) -> String {
    let mut themes = vec![
        entry_json(None, "Stylix", "#11111b", true),
        entry_json(Some("nord"), "Nord", NORD_BG, false),
        entry_json(Some("ocean"), "Ocean", OCEAN_BG, false),
        entry_json(Some("locked"), "Locked", "#202020", true),
    ];
    themes.extend(extra.iter().cloned());
    serde_json::json!({"themes": themes, "selected": selected, "writable": true, "max": 64}).to_string()
}

fn state(base: Option<&str>) -> State {
    let mut s = State::new();
    s.prefs = Prefs::memory();
    s.base = base.map(str::to_string);
    s.settings_kicked = true;
    s.settings.light = false;
    s.appearance.theme = Some(awui_client::ThemeChoice::Base16);
    s.appearance.theme_scheme = Some("ocean".into());
    s.appearance.library = Some(serde_json::from_str(&library_json(Some("ocean"), &[])).unwrap());
    s.theme = crate::appearance_ui::resolve_theme(s.appearance.theme.as_ref(), Some(&s.appearance.server_theme), false);
    s.kit = crate::kit_for(&s.theme);
    s.chat_kit = s.kit.with_text_scale(1.0);
    let mut draft = crate::settings_ui::sample_draft();
    draft.values.theme = Some(awui_client::ThemeChoice::Base16);
    draft.values.theme_scheme = Some("ocean".into());
    s.settings.draft = Some(draft);
    s.settings.open = true;
    s.settings.section = crate::settings_ui::section_at("look");
    s
}

fn frames(rt: &mut rune::Runtime<State>, count: usize) {
    for _ in 0..count {
        rt.frame(1.0 / 60.0);
    }
}

fn pump_editor(rt: &mut rune::Runtime<State>, done: impl Fn(&State) -> bool) {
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
    frames(rt, 2);
}

/// Click a hex field, select all, and type its replacement (the way a person retypes a colour).
fn retype_hex(rt: &mut rune::Runtime<State>, slot: &str, text: &str) {
    rt.click(&format!("theme-hex-{slot}"));
    frames(rt, 2);
    rt.key(rune::KeyEvent { key: rune::Key::Text("a".into()), mods: rune::Mods { ctrl: true, ..Default::default() } });
    frames(rt, 2);
    key(rt, rune::Key::Text(text.into()));
    frames(rt, 2);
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

fn texts(rt: &rune::Runtime<State>) -> Vec<String> {
    rt.elements().iter().filter_map(|e| e.text.clone()).collect()
}

#[test]
fn new_theme_opens_the_blank_editor_and_cancel_closes_it() {
    let mut rt = rune::Runtime::new(state(None), crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
    frames(&mut rt, 4);
    rt.click("scheme-new-theme");
    frames(&mut rt, 4);
    let editor = rt.state.appearance.theme_editor.as_ref().expect("editor open");
    assert_eq!(editor.title, "New theme");
    assert_eq!(editor.save_as, theme_editor::Save::Create);
    assert_eq!(editor.name.text, "My theme");
    assert!(editor.dark);
    assert_eq!(editor.keys.len(), 16, "a base16 scheme shows sixteen fields");
    assert_eq!(editor.palette["base00"], "#181818", "the starter scheme, as on the web");
    assert!(texts(&rt).iter().any(|text| text == "base00"), "colour slots drawn");
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("theme-hex-base0F")), "the last slot drawn");
    assert!(rt.elements().iter().any(|e| e.label.as_deref() == Some("Save theme")), "save named as on the web");
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("theme-preview")), "preview drawn");
    rt.click("theme-editor-cancel");
    frames(&mut rt, 4);
    assert!(rt.state.appearance.theme_editor.is_none(), "cancel closes without saving");
}

#[test]
fn read_only_and_theme_yml_rows_have_no_edit_but_editable_ones_do() {
    let mut rt = rune::Runtime::new(state(None), crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
    frames(&mut rt, 4);
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("scheme-edit-nord")), "editable Nord can be edited");
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("scheme-edit-ocean")));
    assert!(!rt.elements().iter().any(|e| e.key.as_deref().is_some_and(|key| key == "scheme-edit-locked")), "a read-only scheme has no Edit");
    assert!(!rt.elements().iter().any(|e| e.key.as_deref().is_some_and(|key| key.starts_with("scheme-edit-theme"))), "theme.yml has no Edit");
    assert!(rt.elements().iter().any(|e| e.label.as_deref() == Some("Edit Nord")));
}

#[test]
fn duplicate_opens_prefilled_and_save_posts_the_exact_scheme_with_the_retyped_hex() {
    let copy = entry_json(Some("nord-copy"), "Nord copy", NORD_BG, false);
    let with_copy = library_json(Some("ocean"), &[copy]);
    let (base, server, recorded) = scripted_server(vec![
        ("POST /api/themes ", "201 Created", "application/json", entry_json(Some("nord-copy"), "Nord copy", NORD_BG, false).to_string()),
        ("GET /api/themes ", "200 OK", "application/json", with_copy),
    ]);
    let mut rt = rune::Runtime::new(state(Some(&base)), crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
    frames(&mut rt, 4);
    rt.click_by_role("button", "Duplicate Nord");
    frames(&mut rt, 4);
    let editor = rt.state.appearance.theme_editor.as_ref().expect("editor open");
    assert_eq!(editor.title, "Copy of Nord");
    assert_eq!(editor.save_as, theme_editor::Save::Create);
    assert_eq!(editor.name.text, "Nord copy");
    assert_eq!(editor.palette["base00"], NORD_BG);
    // Retype the background as a whole hex: it becomes the colour, lower-cased.
    retype_hex(&mut rt, "base00", "#A1B2C3");
    let editor = rt.state.appearance.theme_editor.as_ref().expect("editor still open");
    assert_eq!(editor.palette["base00"], "#a1b2c3");
    assert!(!editor.invalid(0));
    rt.click("theme-editor-save");
    pump_editor(&mut rt, |s| s.appearance.theme_editor.is_none() && s.appearance.library.as_ref().is_some_and(|list| list.themes.iter().any(|entry| entry.id.as_deref() == Some("nord-copy"))));
    assert!(texts(&rt).iter().any(|text| text == "Made “Nord copy”."), "the made toast, as the library writes it");
    server.join().unwrap();
    let requests: Vec<String> = recorded.try_iter().collect();
    assert_eq!(requests.len(), 2, "{requests:?}");
    let mut expected_palette = full_palette(NORD_BG);
    expected_palette.insert("base00".into(), serde_json::json!("#a1b2c3"));
    assert_eq!(body_of(&requests[0]), serde_json::json!({"name": "Nord copy", "variant": "dark", "palette": expected_palette}));
}

#[test]
fn edit_saves_with_put_under_the_same_id_and_the_chosen_variant() {
    let edited = entry_json(Some("nord"), "Nord", "#102030", false);
    let list = library_json(Some("ocean"), &[edited]);
    let (base, server, recorded) = scripted_server(vec![
        ("PUT /api/themes/nord ", "200 OK", "application/json", entry_json(Some("nord"), "Nord", "#102030", false).to_string()),
        ("GET /api/themes ", "200 OK", "application/json", list),
    ]);
    let mut rt = rune::Runtime::new(state(Some(&base)), crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
    frames(&mut rt, 4);
    rt.click_by_role("button", "Edit Nord");
    frames(&mut rt, 4);
    let editor = rt.state.appearance.theme_editor.as_ref().expect("editor open");
    assert_eq!(editor.title, "Edit Nord");
    assert_eq!(editor.save_as, theme_editor::Save::Edit("nord".into()));
    assert_eq!(editor.name.text, "Nord");
    // Switch the variant to Light (the segmented control's second option).
    rt.click_by_role("button", "Light");
    frames(&mut rt, 2);
    assert!(!rt.state.appearance.theme_editor.as_ref().unwrap().dark);
    retype_hex(&mut rt, "base00", "102030");
    assert_eq!(rt.state.appearance.theme_editor.as_ref().unwrap().palette["base00"], "#102030");
    rt.click("theme-editor-save");
    pump_editor(&mut rt, |s| s.appearance.theme_editor.is_none());
    server.join().unwrap();
    let requests: Vec<String> = recorded.try_iter().collect();
    assert_eq!(requests.len(), 2, "{requests:?}");
    let mut expected_palette = full_palette(NORD_BG);
    expected_palette.insert("base00".into(), serde_json::json!("#102030"));
    assert_eq!(body_of(&requests[0]), serde_json::json!({"name": "Nord", "variant": "light", "palette": expected_palette}));
}

#[test]
fn an_invalid_hex_never_becomes_a_colour_and_a_low_contrast_one_is_named() {
    let mut rt = rune::Runtime::new(state(None), crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
    frames(&mut rt, 4);
    rt.click_by_role("button", "Edit Nord");
    frames(&mut rt, 4);
    // A half-typed hex stands invalid and the colour keeps its last whole value.
    retype_hex(&mut rt, "base00", "#2e34");
    let editor = rt.state.appearance.theme_editor.as_ref().expect("editor open");
    assert!(editor.invalid(0), "a partial hex is invalid, as the web marks it");
    assert_eq!(editor.palette["base00"], NORD_BG, "the colour is not replaced by a partial hex");
    // A whole but unreadable hex recolours, and the contrast note names the raised roles.
    retype_hex(&mut rt, "base05", "#2e3440");
    frames(&mut rt, 4);
    let editor = rt.state.appearance.theme_editor.as_ref().expect("editor open");
    assert_eq!(editor.palette["base05"], "#2e3440");
    assert!(!editor.invalid(5));
    assert!(texts(&rt).iter().any(|text| text.starts_with("Contrast is raised for") && text.contains("text")), "the nudged roles are named: {:?}", texts(&rt));
    // And the polarity mismatch note follows the web's words when the background flips sides.
    retype_hex(&mut rt, "base00", "#f5f6f7");
    frames(&mut rt, 4);
    assert!(texts(&rt).iter().any(|text| text == "The background reads as light, but the variant says dark: buttons and the page's light/dark details follow the variant."), "mismatch note: {:?}", texts(&rt));
}

#[test]
fn a_base24_scheme_shows_its_eight_extra_brights() {
    let mut s = state(None);
    let mut bright = entry_json(Some("bright"), "Bright", "#151515", false);
    for i in 0..8 {
        bright["palette"][format!("base1{i}")] = serde_json::json!("#202020");
    }
    let list: awui_client::ThemeList = serde_json::from_str(&library_json(Some("ocean"), &[bright])).unwrap();
    let entry = list.themes.iter().find(|entry| entry.id.as_deref() == Some("bright")).unwrap().clone();
    theme_editor::open_edit(&mut s, &entry);
    let editor = s.appearance.theme_editor.as_ref().unwrap();
    assert_eq!(editor.keys.len(), 24, "base24 shows twenty-four fields");
    assert_eq!(editor.palette["base17"], "#202020");
    assert_eq!(editor.hexes.len(), 24);
}
