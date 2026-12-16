//! Runtime and loopback proof for the file viewer header: the language mark and its full-name
//! tooltip, the one-line facts and toolbar at 390 px, Go to file through the Search icon and
//! keyboard, Copy path / Copy code, the Code/Preview toggle, image media and the binary message.
use std::io::Write;
use std::net::TcpListener;
use std::time::Duration;

use rune::{Key, KeyEvent, Mods, Runtime};

use crate::{poll, FileOpen, State};

fn reply(socket: &mut std::net::TcpStream, status: &str, mime: &str, bytes: &[u8]) {
    write!(socket, "HTTP/1.1 {status}\r\nContent-Type: {mime}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", bytes.len()).unwrap();
    socket.write_all(bytes).unwrap();
}

fn json_reply(socket: &mut std::net::TcpStream, body: serde_json::Value) {
    reply(socket, "200 OK", "application/json", body.to_string().as_bytes());
}

fn view_json(path: &str, text: Option<&str>, binary: bool, size: u64, lines: u64) -> serde_json::Value {
    serde_json::json!({ "path": path, "size": size, "text": text, "binary": binary, "truncated": false, "lines": lines })
}

/// A headless window whose file worker talks to `base`.
fn state(base: &str) -> State {
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    s.settings_kicked = true;
    s.session = Some(awui_view::session::Session::recorded(base, "file-chat", serde_json::json!({
        "chatId": "file-chat", "harnessId": "fake", "status": "idle", "title": "Files", "items": [], "pending": [], "config": {}, "capabilities": {},
        "workspace": { "id": "ws", "path": "/workspace/demo", "name": "demo" }
    })));
    s
}

/// A fixture viewer with no server: the header, toolbar and source are enough for layout checks.
fn viewer(path: &str, source: &str) -> State {
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    s.open_file(path, source);
    s
}

fn runtime(s: State, size: (f32, f32)) -> Runtime<State> {
    let mut rt = Runtime::new(s, crate::view, size, rune::Env::new(true, 1.0));
    rt.poll = Some(poll);
    rt
}

fn wait(rt: &mut Runtime<State>, what: &str, ready: impl Fn(&State) -> bool) {
    for step in 0..3000 {
        if ready(&rt.state) {
            return;
        }
        rt.frame(step as f64 / 60.0);
        std::thread::sleep(Duration::from_millis(1));
    }
    panic!("timed out waiting for {what}");
}

fn key(k: Key) -> KeyEvent {
    KeyEvent { key: k, mods: Mods::default() }
}

fn command(c: char) -> KeyEvent {
    KeyEvent { key: Key::Command(c), mods: Mods::CMD }
}

fn text(words: &str) -> KeyEvent {
    KeyEvent { key: Key::Text(words.into()), mods: Mods::default() }
}

fn open_path(s: &State) -> Option<String> {
    match s.file_open.as_ref() {
        Some(FileOpen::File(file)) => Some(file.path().to_string()),
        _ => None,
    }
}

fn loaded(s: &State) -> bool {
    matches!(s.file_open.as_ref(), Some(FileOpen::File(file)) if file.view().is_some())
}

fn by_key<'a>(elements: &'a [rune::ElementInfo], key: &str) -> &'a rune::ElementInfo {
    elements.iter().find(|e| e.key.as_deref() == Some(key)).unwrap_or_else(|| panic!("{key} is drawn"))
}

fn same_row(elements: &[rune::ElementInfo], keys: &[&str]) {
    let row = keys.iter().map(|key| by_key(elements, key).rect).collect::<Vec<_>>();
    let centre = |r: [f32; 4]| r[1] + r[3] / 2.0;
    let first = centre(row[0]);
    for (key, rect) in keys.iter().zip(&row) {
        assert!((centre(*rect) - first).abs() <= 1.0, "{key} shares the toolbar row: {rect:?} vs {row:?}");
    }
}

/// Real PNG bytes encoded by the crate the viewer decodes with.
fn png(width: u32, height: u32) -> Vec<u8> {
    let mut bytes = Vec::new();
    {
        let mut encoder = png::Encoder::new(std::io::Cursor::new(&mut bytes), width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().expect("png header");
        writer.write_image_data(&vec![180u8; (width * height * 4) as usize]).expect("png data");
    }
    bytes
}

#[test]
fn the_language_mark_names_the_highlighter_language_and_unknown_files_show_their_extension() {
    let mut rt = runtime(viewer("README.md", "# Release notes\n\nThe viewer renders prose.\n"), (1280.0, 800.0));
    rt.frame(0.0);
    let elements = rt.elements();
    let mark = by_key(&elements, "file-language");
    assert_eq!(mark.label.as_deref(), Some("Markdown"), "the mark carries the full language name");
    assert_eq!(mark.help.as_deref(), Some("Markdown"), "and its tooltip");
    assert!(mark.rect[2] >= 18.0 && mark.rect[2] <= 20.0 && (mark.rect[2] - mark.rect[3]).abs() < 0.5, "a small square mark: {:?}", mark.rect);

    let mut rt = runtime(viewer("Cargo.toml", "[package]\nname = \"awui\"\n"), (1280.0, 800.0));
    rt.frame(0.0);
    let elements = rt.elements();
    let mark = by_key(&elements, "file-language");
    assert_eq!(mark.label.as_deref(), Some("Plain text file, .toml"));
    assert_eq!(mark.help.as_deref(), Some("Plain text file, .toml"));
    assert!(by_key(&elements, "file-extension").text.as_deref() == Some(".toml"), "the generic mark shows the extension");
    let mark_children: Vec<&rune::ElementInfo> = elements.iter().filter(|e| e.path.starts_with(&format!("{}/", mark.path))).collect();
    assert!(mark_children.iter().any(|e| e.key.as_deref() == Some("glyph")), "the generic file glyph is drawn inside the mark");
}

#[test]
fn the_facts_line_and_spoken_name_share_one_formatting() {
    let source = "fn main() {\n    println!(\"facts\");\n}\n";
    let mut rt = runtime(viewer("src/main.rs", source), (1280.0, 800.0));
    rt.frame(0.0);
    let facts = awui_view::file_facts::file_facts(3, source.len() as u64);
    let elements = rt.elements();
    let element = by_key(&elements, "file-facts");
    assert_eq!(element.text.as_deref(), Some(facts.compact.as_str()), "the compact form is one muted line");
    assert_eq!(element.label.as_deref(), Some(facts.spoken.as_str()), "the accessible name spells it out");
    assert_eq!(element.help.as_deref(), Some(facts.spoken.as_str()));
    assert!(!facts.compact.contains("L3"), "never put the number after L: {}", facts.compact);
}

#[test]
fn the_toolbar_stays_one_row_at_390_and_preview_hides_the_view_actions() {
    let source = "fn main() {\n    println!(\"phone\");\n}\n";
    let mut rt = runtime(viewer("src/main.rs", source), (390.0, 844.0));
    rt.frame(0.0);
    rt.frame(0.0);
    let elements = rt.elements();
    for key in ["file-slot-document", "file-head", "file-toolbar", "file-facts", "file-wrap", "file-copy-code"] {
        let e = by_key(&elements, key);
        assert!(e.rect[0] >= -0.5 && e.rect[0] + e.rect[2] <= 390.5, "{key} fits 390: {:?}", e.rect);
    }
    same_row(&elements, &["file-facts", "file-wrap", "file-copy-code"]);
    let facts = by_key(&elements, "file-facts").rect;
    let wrap = by_key(&elements, "file-wrap").rect;
    let copy = by_key(&elements, "file-copy-code").rect;
    assert!(facts[0] < wrap[0] && wrap[0] < copy[0], "facts, then Wrap, then Copy code: {facts:?} {wrap:?} {copy:?}");
    assert_eq!(by_key(&elements, "file-toolbar").rect[3], 40.0);
    assert!(!elements.iter().any(|e| !e.exiting && e.key.as_deref() == Some("file-view-toggle")), "a Rust file has no Code/Preview segment");

    let mut rt = runtime(viewer("README.md", "# Release notes\n\nThe viewer renders prose.\n"), (390.0, 844.0));
    rt.frame(0.0);
    rt.frame(0.0);
    let elements = rt.elements();
    for key in ["file-view-toggle", "file-facts", "file-wrap", "file-copy-code", "file-read-beside", "file-mention"] {
        assert!(by_key(&elements, key).rect[0] + by_key(&elements, key).rect[2] <= 390.5, "Markdown Code view {key} fits 390");
    }
    // A document file's toolbar wraps at phone width (the web's meta row wraps): the toggle and
    // facts on the first row, the actions with Read beside chat and Mention on the second.
    same_row(&elements, &["file-view-toggle", "file-facts"]);
    same_row(&elements, &["file-wrap", "file-copy-code", "file-read-beside", "file-mention"]);
    assert!(by_key(&elements, "file-wrap").rect[1] > by_key(&elements, "file-view-toggle").rect[1] + 20.0, "the actions row sits below the toggle row");
    rt.click("file-preview-toggle");
    rt.frame(0.0);
    let elements = rt.elements();
    for key in ["file-slot-document", "file-head", "file-toolbar", "file-view-toggle", "file-facts"] {
        let e = by_key(&elements, key);
        assert!(e.rect[0] >= -0.5 && e.rect[0] + e.rect[2] <= 390.5, "{key} fits 390: {:?}", e.rect);
    }
    same_row(&elements, &["file-view-toggle", "file-facts"]);
    assert!(!elements.iter().any(|e| !e.exiting && matches!(e.key.as_deref(), Some("file-wrap") | Some("file-copy-code"))), "Preview keeps only the facts");
}

#[test]
fn go_to_file_typed_enter_opens_the_exact_file_and_copy_path_writes_it() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let (lines_tx, lines_rx) = std::sync::mpsc::channel();
    let server = std::thread::spawn(move || {
        let mut matched = 0usize;
        while matched < 3 {
            let (mut socket, _) = listener.accept().unwrap();
            let request = crate::tests::request(&mut socket);
            let line = request.lines().next().unwrap_or_default().to_string();
            if line.starts_with("GET /api/workspaces/ws/file?path=src%2Ftheme.rs ") {
                let body = view_json("src/theme.rs", Some("//! Theme tokens.\nfn token() {}\n"), false, 34, 2);
                json_reply(&mut socket, body);
                lines_tx.send(line).unwrap();
                matched += 1;
            } else if line.starts_with("GET /api/workspaces/ws/files?q=appearance ") {
                let body = serde_json::json!({ "files": ["src/appearance.rs", "docs/appearance.md"] });
                json_reply(&mut socket, body);
                lines_tx.send(line).unwrap();
                matched += 1;
            } else if line.starts_with("GET /api/workspaces/ws/file?path=src%2Fappearance.rs ") {
                let body = view_json("src/appearance.rs", Some("//! Appearance tokens for the viewer.\n"), false, 38, 1);
                json_reply(&mut socket, body);
                lines_tx.send(line).unwrap();
                matched += 1;
            } else {
                reply(&mut socket, "404 Not Found", "application/json", br#"{"code":"fixture","error":"not this fixture's route"}"#);
            }
        }
    });
    let mut s = state(&base);
    s.read_file("src/theme.rs");
    let clipboard = rune::clipboard::memory();
    let mut rt = runtime(s, (1280.0, 800.0));
    rt.use_clipboard(&clipboard);
    rt.frame(0.0);
    wait(&mut rt, "the first file read", |s| loaded(s) && open_path(s).as_deref() == Some("src/theme.rs"));
    let elements = rt.elements();
    assert!(!elements.iter().any(|e| e.key.as_deref() == Some("file-goto-input")), "Go to file has no permanent row");
    assert_eq!(by_key(&elements, "file-language").label.as_deref(), Some("Rust"));
    assert_eq!(by_key(&elements, "file-facts").text.as_deref(), Some("2L · 34B"));

    // The app's keyboard handler opens the same inline field; typing goes straight into it.
    rt.update(|s, tx| { assert!(crate::on_key(s, &command('p'), tx)); });
    rt.frame(0.0);
    assert!(rt.state.file_viewer.search_open);
    assert!(rt.state.file_viewer.goto.focused);
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("file-goto-input")));
    assert!(!rt.elements().iter().any(|e| !e.exiting && e.key.as_deref() == Some("file-title-text")), "the inline field takes the path's place on a desk");
    rt.key(text("appearance"));
    rt.frame(0.0);
    wait(&mut rt, "the Go to file results", |s| s.file_viewer.open && s.file_viewer.found.len() == 2);
    rt.frame(0.0);
    let elements = rt.elements();
    let list = by_key(&elements, "file-goto-list");
    assert_eq!(list.role, "listbox");
    let first = by_key(&elements, "file-goto-option-0");
    assert_eq!(first.role, "option");
    assert_eq!(first.label.as_deref(), Some("Open src/appearance.rs"));
    rt.key(key(Key::Enter));
    rt.frame(0.0);
    wait(&mut rt, "the picked file read", |s| loaded(s) && open_path(s).as_deref() == Some("src/appearance.rs"));
    assert!(!rt.state.file_viewer.search_open && !rt.state.file_viewer.goto.focused);
    let elements = rt.elements();
    assert_eq!(by_key(&elements, "file-title-text").text.as_deref(), Some("src/appearance.rs"));
    assert_eq!(by_key(&elements, "file-language").label.as_deref(), Some("Rust"));

    // Copy path writes the server-shown path verbatim and shows the shared 1.2 s check.
    let copy = by_key(&elements, "file-copy-path");
    assert_eq!(copy.label.as_deref(), Some("Copy path"));
    assert_eq!(copy.help.as_deref(), Some("Copy path"));
    rt.click_by_role("button", "Copy path");
    rt.frame(0.02);
    assert_eq!(clipboard.text().as_deref().map(String::as_str), Some("src/appearance.rs"));
    assert!(rt.elements().iter().any(|e| e.role == "button" && e.label.as_deref() == Some("Copied")));
    rt.frame(1.3);
    rt.frame(0.0);
    assert!(rt.elements().iter().any(|e| e.role == "button" && e.key.as_deref() == Some("file-copy-path") && e.label.as_deref() == Some("Copy path")), "the check returns after 1.2 s");

    let received: Vec<String> = lines_rx.try_iter().collect();
    assert_eq!(received, [
        "GET /api/workspaces/ws/file?path=src%2Ftheme.rs HTTP/1.1".to_string(),
        "GET /api/workspaces/ws/files?q=appearance HTTP/1.1".to_string(),
        "GET /api/workspaces/ws/file?path=src%2Fappearance.rs HTTP/1.1".to_string(),
    ]);
    server.join().expect("exact file requests checked");
}

#[test]
fn the_search_icon_expands_and_escape_closes_it_before_the_arrow_keys_step() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let server = std::thread::spawn(move || {
        let mut matched = 0usize;
        while matched < 4 {
            let (mut socket, _) = listener.accept().unwrap();
            let request = crate::tests::request(&mut socket);
            let line = request.lines().next().unwrap_or_default().to_string();
            if line.starts_with("GET /api/workspaces/ws/file?path=start.rs ") {
                json_reply(&mut socket, view_json("start.rs", Some("fn start() {}\n"), false, 15, 1));
                matched += 1;
            } else if line.starts_with("GET /api/workspaces/ws/files?q=theme ") {
                json_reply(&mut socket, serde_json::json!({ "files": ["src/theme.rs", "crates/awui-rune/src/theme.rs"] }));
                matched += 1;
            } else if line.starts_with("GET /api/workspaces/ws/file?path=crates%2Fawui-rune%2Fsrc%2Ftheme.rs ") {
                json_reply(&mut socket, view_json("crates/awui-rune/src/theme.rs", Some("//! Chosen by arrow key.\n"), false, 23, 1));
                matched += 1;
            } else {
                reply(&mut socket, "404 Not Found", "application/json", br#"{"code":"fixture","error":"not this fixture's route"}"#);
            }
        }
    });
    let mut s = state(&base);
    s.read_file("start.rs");
    let mut rt = runtime(s, (1280.0, 800.0));
    rt.frame(0.0);
    wait(&mut rt, "the starting file", |s| loaded(s));
    rt.click("file-goto-toggle");
    rt.frame(0.0);
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("file-goto-input")), "the Search icon expands the field");
    rt.key(text("theme"));
    rt.frame(0.0);
    wait(&mut rt, "the matches", |s| s.file_viewer.found.len() == 2);
    // Escape takes the typed word first (the web field's rule); a second Escape closes it.
    rt.key(key(Key::Escape));
    rt.frame(0.0);
    assert!(rt.state.file_viewer.search_open, "the first Escape only clears the typed word");
    assert_eq!(rt.state.file_viewer.goto.text, "");
    assert!(rt.state.file_viewer.found.is_empty());
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("file-goto-input")), "the field stays for the next word");
    rt.key(key(Key::Escape));
    rt.frame(0.0);
    assert!(!rt.state.file_viewer.search_open, "Escape on an empty field closes it");
    assert!(!rt.elements().iter().any(|e| !e.exiting && e.key.as_deref() == Some("file-goto-input")));
    assert!(rt.elements().iter().any(|e| !e.exiting && e.key.as_deref() == Some("file-title-text")), "the path returns");
    rt.click("file-goto-toggle");
    rt.frame(0.0);
    rt.key(text("theme"));
    rt.frame(0.0);
    wait(&mut rt, "the matches again", |s| s.file_viewer.found.len() == 2);
    rt.key(key(Key::Down));
    rt.frame(0.0);
    assert_eq!(rt.state.file_viewer.active, 1);
    rt.key(key(Key::Up));
    rt.key(key(Key::Up));
    rt.frame(0.0);
    assert_eq!(rt.state.file_viewer.active, 0, "Up clamps at the first row");
    // Resting the pointer on a row makes it the active one, as the web list does.
    let rect = by_key(&rt.elements(), "file-goto-option-1").rect;
    rt.pointer_move(rect[0] + rect[2] / 2.0, rect[1] + rect[3] / 2.0);
    rt.frame(0.0);
    assert_eq!(rt.state.file_viewer.active, 1, "hover activates the rested row");
    rt.key(key(Key::Down));
    rt.key(key(Key::Down));
    rt.frame(0.0);
    assert_eq!(rt.state.file_viewer.active, 1, "Down clamps at the last row");
    rt.key(key(Key::Enter));
    rt.frame(0.0);
    wait(&mut rt, "the second result to load", |s| open_path(s).as_deref() == Some("crates/awui-rune/src/theme.rs") && loaded(s));
    server.join().expect("search and arrow-key requests checked");
}

#[test]
fn code_and_preview_toggle_the_actions_and_render_markdown() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let server = std::thread::spawn(move || {
        let mut matched = 0usize;
        while matched < 2 {
            let (mut socket, _) = listener.accept().unwrap();
            let request = crate::tests::request(&mut socket);
            let line = request.lines().next().unwrap_or_default().to_string();
            if line.starts_with("GET /api/workspaces/ws/file?path=README.md ") {
                json_reply(&mut socket, view_json("README.md", Some("# Release notes\n\nThe **viewer** renders this prose.\n"), false, 42, 3));
                matched += 1;
            } else if line.starts_with("GET /api/workspaces/ws/file?path=src%2Fmain.rs ") {
                json_reply(&mut socket, view_json("src/main.rs", Some("fn main() {}\n"), false, 14, 1));
                matched += 1;
            } else {
                reply(&mut socket, "404 Not Found", "application/json", br#"{"code":"fixture","error":"not this fixture's route"}"#);
            }
        }
    });
    let source = "# Release notes\n\nThe **viewer** renders this prose.\n";
    let mut s = state(&base);
    s.read_file("README.md");
    let clipboard = rune::clipboard::memory();
    let mut rt = runtime(s, (1280.0, 800.0));
    rt.use_clipboard(&clipboard);
    rt.frame(0.0);
    wait(&mut rt, "README", |s| loaded(s));
    let elements = rt.elements();
    assert!(by_key(&elements, "file-view-toggle").role == "group");
    assert_eq!(by_key(&elements, "file-view-toggle").label.as_deref(), Some("View"));
    assert!(elements.iter().any(|e| e.key.as_deref() == Some("file-code-toggle") && e.role == "button" && e.label.as_deref() == Some("Code")));
    assert!(elements.iter().any(|e| e.key.as_deref() == Some("file-preview-toggle") && e.role == "button" && e.label.as_deref() == Some("Preview")));
    assert!(!rt.state.file_viewer.preview, "Code is selected at rest");
    assert!(elements.iter().any(|e| e.key.as_deref() == Some("file-wrap")));
    assert!(elements.iter().any(|e| e.key.as_deref() == Some("file-copy-code")));

    // Copy code writes the source text, and Wrap flips the one device choice.
    rt.click("file-copy-code");
    rt.frame(0.02);
    assert_eq!(clipboard.text().as_deref().map(String::as_str), Some(source));
    rt.click("file-wrap");
    rt.frame(0.0);
    assert!(matches!(rt.state.file_open.as_ref(), Some(FileOpen::File(file)) if file.wrap()));
    assert!(rt.state.prefs.flag("codeWrap"));
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("file-wrap") && e.label.as_deref() == Some("Scroll long lines sideways")));

    rt.click("file-preview-toggle");
    rt.frame(0.0);
    let elements = rt.elements();
    assert!(rt.state.file_viewer.preview);
    assert!(elements.iter().any(|e| e.key.as_deref() == Some("file-preview-markdown")), "the rendered prose pane replaces source");
    assert!(elements.iter().any(|e| e.role == "text" && e.text.as_deref().is_some_and(|t| t.contains("renders this prose"))), "the preview draws the Markdown text");
    assert!(!elements.iter().any(|e| !e.exiting && matches!(e.key.as_deref(), Some("file-wrap") | Some("file-copy-code"))), "Preview keeps only the facts");
    assert!(!elements.iter().any(|e| !e.exiting && e.key.as_deref() == Some("file-code")), "the source viewer is not drawn in preview");
    rt.click("file-code-toggle");
    rt.frame(0.0);
    assert!(rt.elements().iter().any(|e| !e.exiting && e.key.as_deref() == Some("file-code")), "Code returns the source viewer");
    // Another file opens as source (the toggle is keyed by path, as the web's `rendered` state is).
    rt.click("file-preview-toggle");
    rt.frame(0.0);
    rt.update(|s, _| s.read_file("src/main.rs"));
    wait(&mut rt, "main.rs", |s| open_path(s).as_deref() == Some("src/main.rs") && loaded(s));
    let elements = rt.elements();
    assert!(!elements.iter().any(|e| !e.exiting && e.key.as_deref() == Some("file-view-toggle")), "a Rust file offers no Code/Preview toggle");
    assert!(!rt.state.file_viewer.preview);
    server.join().expect("preview routes checked");
}

#[test]
fn image_files_fetch_confined_media_and_binary_files_show_the_web_message() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let png_bytes = png(4, 3);
    let media_len = png_bytes.len();
    let (media_tx, media_rx) = std::sync::mpsc::channel();
    let server = std::thread::spawn(move || {
        let mut matched = 0usize;
        while matched < 3 {
            let (mut socket, _) = listener.accept().unwrap();
            let request = crate::tests::request(&mut socket);
            let line = request.lines().next().unwrap_or_default().to_string();
            if line.starts_with("GET /api/workspaces/ws/file?path=shot.png ") {
                json_reply(&mut socket, view_json("shot.png", None, true, media_len as u64, 0));
                matched += 1;
            } else if line.starts_with("GET /api/workspaces/ws/media?path=shot.png ") {
                media_tx.send(line).unwrap();
                reply(&mut socket, "200 OK", "image/png", &png_bytes);
                matched += 1;
            } else if line.starts_with("GET /api/workspaces/ws/file?path=data.bin ") {
                json_reply(&mut socket, view_json("data.bin", None, true, 2048, 0));
                matched += 1;
            } else {
                reply(&mut socket, "404 Not Found", "application/json", br#"{"code":"fixture","error":"not this fixture's route"}"#);
            }
        }
    });
    let mut s = state(&base);
    s.read_file("shot.png");
    let mut rt = runtime(s, (1280.0, 800.0));
    rt.frame(0.0);
    wait(&mut rt, "the image file and its picture", |s| loaded(s) && s.file_viewer.media.is_some());
    rt.frame(0.0);
    let elements = rt.elements();
    assert!(elements.iter().any(|e| e.key.as_deref() == Some("file-image-picture")), "the decoded raster is drawn");
    assert_eq!(by_key(&elements, "file-facts").text.as_deref(), Some(awui_view::file_facts::file_facts(0, media_len as u64).compact.as_str()));
    assert!(!elements.iter().any(|e| matches!(e.key.as_deref(), Some("file-wrap") | Some("file-copy-code"))), "an image has no code actions");
    assert_eq!(media_rx.recv_timeout(Duration::from_secs(1)).unwrap(), "GET /api/workspaces/ws/media?path=shot.png HTTP/1.1");

    rt.update(|s, _| s.read_file("data.bin"));
    wait(&mut rt, "the binary file", |s| open_path(s).as_deref() == Some("data.bin") && loaded(s));
    rt.frame(0.0);
    let elements = rt.elements();
    assert!(elements.iter().any(|e| e.key.as_deref() == Some("file-binary-message") && e.text.as_deref() == Some("A binary file (2.0KB): nothing to show as text.")));
    assert!(!elements.iter().any(|e| !e.exiting && e.key.as_deref() == Some("file-code")), "binary files never render as source");
    assert!(!elements.iter().any(|e| matches!(e.key.as_deref(), Some("file-wrap") | Some("file-copy-code"))), "a binary file has no code actions");
    server.join().expect("image/binary routes checked");
}

#[test]
fn viewer_header_and_go_to_file_fit_a_390_px_window() {
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    s.load_fixture("showcase");
    crate::code_ui::scene_goto(&mut s);
    let mut rt = Runtime::new(s, crate::view, (390.0, 844.0), rune::Env::new(true, 1.0));
    // The first frame measures the root; the second lays the pane out against that width.
    rt.frame(0.0);
    rt.frame(0.0);
    let elements = rt.elements();
    for key in ["file-slot-document", "file-pane", "file-head", "file-search-row", "file-goto-box", "close-file", "file-goto-list", "file-toolbar", "file-view-toggle", "file-facts"] {
        let e = by_key(&elements, key);
        assert!(e.rect[0] >= -0.5, "{key} starts at {} inside the window", e.rect[0]);
        assert!(e.rect[0] + e.rect[2] <= 390.5, "{key} ends at {} inside 390", e.rect[0] + e.rect[2]);
        assert!(e.rect[1] >= -0.5 && e.rect[1] + e.rect[3] <= 844.5, "{key} sits inside the window vertically: {:?}", e.rect);
    }
    let search_row = by_key(&elements, "file-search-row");
    let head = by_key(&elements, "file-head").rect;
    assert!(search_row.rect[0] >= head[0] && search_row.rect[0] + search_row.rect[2] <= head[0] + head[2], "the phone field is a full-width row inside the header");
    assert!(search_row.rect[2] > 300.0, "the phone field uses the width: {:?}", search_row.rect);
    same_row(&elements, &["file-view-toggle", "file-facts"]);
    assert!(by_key(&elements, "file-title-text").role == "text", "the phone keeps the path while searching");
}

#[test]
fn the_go_to_file_listbox_stays_inside_the_pane_with_rows_on_the_fields_left() {
    for size in [(1280.0, 800.0), (390.0, 844.0)] {
        let mut s = State::new();
        s.prefs = crate::prefs::Prefs::memory();
        s.load_fixture("showcase");
        crate::code_ui::scene_goto(&mut s);
        let mut rt = Runtime::new(s, crate::view, size, rune::Env::new(true, 1.0));
        rt.frame(0.0);
        rt.frame(0.0);
        rt.frame(0.0);
        let elements = rt.elements();
        let pane = by_key(&elements, "file-pane").rect;
        let field = by_key(&elements, "file-goto-box").rect;
        let list = by_key(&elements, "file-goto-list").rect;
        assert!(list[0] >= pane[0] + 11.5, "listbox left inside the pane inset at {size:?}: list {list:?} pane {pane:?}");
        assert!(list[0] + list[2] <= pane[0] + pane[2] - 11.5, "listbox right inside the pane inset at {size:?}: list {list:?} pane {pane:?}");
        assert!((list[0] - field[0]).abs() <= 0.5, "listbox anchored to the field's left at {size:?}: list {list:?} field {field:?}");
        for i in 0..3 {
            let row = by_key(&elements, &format!("file-goto-option-{i}")).rect;
            assert!((row[0] - field[0]).abs() <= 0.5, "row {i} shares the field's left edge at {size:?}: row {row:?} field {field:?}");
        }
    }
}

#[test]
fn a_long_path_keeps_its_file_name_when_the_header_truncates() {
    let source = "//! Appearance tokens for the file viewer.\n";
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    s.open_file("crates/awui-rune/src/appearance_ui.rs", source);
    let mut rt = Runtime::new(s, crate::view, (390.0, 844.0), rune::Env::new(true, 1.0));
    rt.frame(0.0);
    rt.frame(0.0);
    let elements = rt.elements();
    let title = by_key(&elements, "file-title-text");
    assert_eq!(title.label.as_deref(), Some("crates/awui-rune/src/appearance_ui.rs"), "the tooltip and name keep the whole path");
    let shown = title.text.as_deref().expect("the drawn path");
    assert!(shown.starts_with('…'), "a long path truncates from the left: {shown}");
    assert!(shown.ends_with("appearance_ui.rs"), "the file name stays visible: {shown}");
    let mark = by_key(&elements, "file-language");
    assert_eq!(mark.label.as_deref(), Some("Rust"));
    assert!(title.rect[2] > 60.0, "the title keeps a readable width: {:?}", title.rect);
    assert!(title.rect[0] >= mark.rect[0] + mark.rect[2], "the path sits after its mark: {:?} {mark:?}", title.rect);
}
