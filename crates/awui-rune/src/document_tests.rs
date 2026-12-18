//! Runtime and loopback proof for the document reader beside the chat: the search picker, the
//! Markdown render with its outline, source fallback and table, copy, Mention, and the file
//! viewer's "Read beside chat" entry.
use std::io::Write;
use std::net::TcpListener;
use std::time::Duration;

use rune::{Key, KeyEvent, Mods, Runtime};

use crate::{FileOpen, State};

fn reply(socket: &mut std::net::TcpStream, status: &str, mime: &str, bytes: &[u8]) {
    write!(socket, "HTTP/1.1 {status}\r\nContent-Type: {mime}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", bytes.len()).unwrap();
    socket.write_all(bytes).unwrap();
}
fn json_reply(socket: &mut std::net::TcpStream, body: serde_json::Value) {
    reply(socket, "200 OK", "application/json", body.to_string().as_bytes());
}
const GUIDE: &str = "# Viewing guide\n\nThe reader opens beside the chat.\n\n## Install\n\nInstall the project, then run the tests.\n\n## Usage\n\nMention a document to bring its path into a message.\n\n### Keyboard\n\nEscape closes the reader.\n\nMore notes follow here for scrolling.\n\nAnother paragraph explains the reader at length.\n\nA final paragraph wraps up the guide completely.\n\nFiller paragraph 2 keeps the guide long enough to scroll.\n\nFiller paragraph 3 keeps the guide long enough to scroll.\n\nFiller paragraph 4 keeps the guide long enough to scroll.\n\nFiller paragraph 5 keeps the guide long enough to scroll.\n\nFiller paragraph 6 keeps the guide long enough to scroll.\n\nFiller paragraph 7 keeps the guide long enough to scroll.\n\nFiller paragraph 8 keeps the guide long enough to scroll.\n\nFiller paragraph 9 keeps the guide long enough to scroll.\n\nFiller paragraph 10 keeps the guide long enough to scroll.\n\nFiller paragraph 11 keeps the guide long enough to scroll.\n\nFiller paragraph 12 keeps the guide long enough to scroll.\n\nFiller paragraph 13 keeps the guide long enough to scroll.\n";

fn by_key<'a>(elements: &'a [rune::ElementInfo], key: &str) -> &'a rune::ElementInfo {
    elements.iter().find(|e| e.key.as_deref() == Some(key)).unwrap_or_else(|| panic!("{key} is drawn"))
}
fn present(elements: &[rune::ElementInfo], key: &str) -> bool {
    elements.iter().any(|e| !e.exiting && e.key.as_deref() == Some(key))
}
fn key(k: Key) -> KeyEvent { KeyEvent { key: k, mods: Mods::default() } }
fn text(words: &str) -> KeyEvent { KeyEvent { key: Key::Text(words.into()), mods: Mods::default() } }

fn state(base: &str) -> State {
    let mut s = State::new();
    s.player.no_stream = true;
    s.prefs = crate::prefs::Prefs::memory();
    s.settings_kicked = true;
    s.session = Some(awui_view::session::Session::recorded(base, "file-chat", serde_json::json!({
        "chatId": "file-chat", "harnessId": "fake", "status": "idle", "title": "Files", "items": [], "pending": [], "config": {}, "capabilities": {},
        "workspace": { "id": "ws", "path": "/workspace/demo", "name": "demo" }
    })));
    s
}

fn runtime(s: State, size: (f32, f32)) -> Runtime<State> {
    let mut rt = Runtime::new(s, crate::view, size, rune::Env::new(true, 1.0));
    rt.poll = Some(crate::poll);
    rt
}

fn wait(rt: &mut Runtime<State>, what: &str, ready: impl Fn(&State) -> bool) {
    for step in 0..900 {
        if ready(&rt.state) { return; }
        rt.frame(10.0 + step as f64 / 60.0);
        std::thread::sleep(Duration::from_millis(1));
    }
    panic!("timed out waiting for {what}");
}

#[test]
fn outline_jump_frames_stay_cheap() {
    // Regression: the 30 frames after an outline press must stay near ordinary frame cost.
    // Bound generously (measured ~40ms here) so load does not flake it; the storm this guards
    // against (a perpetual poll wake pumping full builds per frame call) measured seconds.
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    s.player.no_stream = true;
    s.open_document(Some("docs/guide.md"));
    if let Some(FileOpen::Document(doc)) = &mut s.file_open {
        let filler: String = (2..14).map(|i| format!("Filler paragraph {i} keeps the guide long enough to scroll.\n\n")).collect();
        let text = format!("# Viewing guide\n\nThe reader opens beside the chat.\n\n## Install\n\nInstall the project, then run the tests.\n\n## Usage\n\nMention a document to bring its path into a message.\n\n### Keyboard\n\nEscape closes the reader.\n\n{filler}");
        doc.view = Some(awui_client::FileView { path: "docs/guide.md".into(), size: text.len() as u64, text: Some(text), binary: false, truncated: false, lines: 30 });
        doc.query.focused = false;
    }
    let mut rt = Runtime::new(s, crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
    rt.poll = Some(crate::poll);
    rt.frame(0.0);
    let before = by_key(&rt.elements(), "document-seg-3").rect[1];
    let jump_at = std::time::Instant::now();
    rt.click("document-outline-3");
    rt.frame(1.55);
    for step in 32..=61 { rt.frame(step as f64 / 20.0); }
    let elapsed = jump_at.elapsed();
    assert!(elapsed < Duration::from_millis(1500), "30 frames after the outline jump took {elapsed:?}");
    assert!(by_key(&rt.elements(), "document-seg-3").rect[1] < before - 20.0, "the jump still lands on its segment");
}

fn doc_path(s: &State) -> Option<String> {
    match &s.file_open {
        Some(FileOpen::Document(doc)) => doc.path.clone(),
        _ => None,
    }
}
fn doc_view(s: &State) -> bool {
    matches!(&s.file_open, Some(FileOpen::Document(doc)) if doc.view.is_some())
}
fn doc_matches(s: &State) -> Vec<String> {
    match &s.file_open {
        Some(FileOpen::Document(doc)) => doc.matches.clone(),
        _ => Vec::new(),
    }
}

#[test]
fn searching_picks_a_document_and_the_reader_renders_it_with_its_outline() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let (lines_tx, lines_rx) = std::sync::mpsc::channel::<String>();
    let server = std::thread::spawn(move || {
        let mut matched = 0usize;
        while matched < 3 {
            let (mut socket, _) = listener.accept().unwrap();
            let request = crate::tests::request(&mut socket);
            let line = request.lines().next().unwrap_or_default().to_string();
            if line.starts_with("GET /api/workspaces/ws/files?q= ") || line.starts_with("GET /api/workspaces/ws/files?q=guide ") {
                json_reply(&mut socket, serde_json::json!({ "files": ["docs/guide.md", "src/main.rs", "notes.txt"] }));
                lines_tx.send(line).unwrap();
                matched += 1;
            } else if line.starts_with("GET /api/workspaces/ws/file?path=docs%2Fguide.md ") {
                json_reply(&mut socket, serde_json::json!({ "path": "docs/guide.md", "size": GUIDE.len(), "text": GUIDE, "binary": false, "truncated": false, "lines": 18 }));
                lines_tx.send(line).unwrap();
                matched += 1;
            } else {
                reply(&mut socket, "404 Not Found", "application/json", br#"{"code":"fixture","error":"not this fixture's route"}"#);
            }
        }
    });

    let mut s = state(&base);
    s.open_document(None);
    let clipboard = rune::clipboard::memory();
    let mut rt = runtime(s, (1280.0, 800.0));
    rt.use_clipboard(&clipboard);
    rt.frame(0.0);
    wait(&mut rt, "the initial document listing", |s| doc_matches(s).len() == 2);
    let elements = rt.elements();
    assert_eq!(by_key(&elements, "document-title").text.as_deref(), Some("Read a document"));
    assert_eq!(by_key(&elements, "document-filters").text.as_deref(), Some("Markdown · Text · JSON · CSV · TSV"));
    assert_eq!(by_key(&elements, "document-match-0").label.as_deref(), Some("Open docs/guide.md"), "Markdown sorts first");
    assert!(present(&elements, "document-hint"));

    rt.click("document-search-input");
    rt.frame(0.0);
    rt.key(text("guide"));
    rt.frame(0.0);
    wait(&mut rt, "the guide matches", |s| doc_matches(s) == vec!["docs/guide.md".to_string()]);
    rt.key(key(Key::Enter));
    rt.frame(0.0);
    wait(&mut rt, "the guide read", |s| doc_view(s) && doc_path(s).as_deref() == Some("docs/guide.md"));
    rt.frame(0.0);
    let elements = rt.elements();
    assert_eq!(by_key(&elements,"document-title").text.as_deref(), Some("docs/guide.md"));
    let copy = by_key(&elements, "text-document-copy-path");
    let mention = by_key(&elements, "document-mention");
    assert!(copy.rect[1] < mention.rect[1], "Copy path stays with the metadata");
    assert_eq!((copy.radius, mention.radius), (8.0, 8.0), "web text actions are not round pills");
    assert_eq!(by_key(&elements, "document-toggle-icon").key.as_deref(), Some("document-toggle-icon"), "the file icon belongs beside Preview/Source");
    assert!(by_key(&elements, "document-meta-kind").text.as_deref().is_some_and(|t| t.starts_with("Markdown ")), "the meta kind: {:?}", by_key(&elements, "document-meta-kind").text);
    for (i, heading) in ["Viewing guide", "Install", "Usage", "Keyboard"].iter().enumerate() {
        assert_eq!(by_key(&elements, &format!("document-outline-{i}")).label.as_deref(), Some(*heading));
    }
    assert!(elements.iter().any(|e| e.role == "text" && e.text.as_deref().is_some_and(|t| t.contains("Mention a document"))), "the Markdown prose is rendered");
    assert!(present(&elements, "document-seg-1") && present(&elements, "document-seg-3"), "the body is segmented at its headings");

    // An outline press scrolls toward its segment.
    let before = by_key(&rt.elements(), "document-seg-3").rect[1];
    rt.click("document-outline-3");
    rt.frame(0.0);
    for step in 1..=30 {
        rt.frame(step as f64 / 20.0);
    }
    let elements = rt.elements();
    let content = by_key(&elements, "document-content-scroll").rect;
    let seg = by_key(&elements, "document-seg-3").rect;
    assert_eq!(by_key(&elements, "document-outline-3").fill, rt.state.theme.accent.alpha(0.14), "the outline press landed");
    assert!(seg[1] < before - 20.0, "the Keyboard segment scrolled up: before {before} seg {seg:?} content {content:?}");
    assert_eq!(by_key(&elements, "document-outline-0").fill, rune::Color::TRANSPARENT, "scrubbing down clears the old row");
    rt.update(|_, tx| tx.scroll_to_y("document-content-scroll", 0.0));
    rt.frame(100.0);
    for step in 101..=116 { rt.frame(step as f64 / 20.0); }
    assert_eq!(by_key(&rt.elements(), "document-outline-0").fill, rt.state.theme.accent.alpha(0.14), "scrolling back to the top lights the first heading");
    assert_eq!(by_key(&rt.elements(), "document-outline-3").fill, rune::Color::TRANSPARENT, "only the reading position stays lit");

    // Source fallback shows the exact source and drops the outline; Preview returns.
    rt.click("document-source-toggle");
    rt.frame(0.0);
    let elements = rt.elements();
    assert_eq!(by_key(&elements, "document-source-line-0").text.as_deref(), Some("# Viewing guide"));
    assert!(!present(&elements, "document-outline-0"), "source has no outline");
    rt.click("document-preview-toggle");
    rt.frame(0.0);
    assert!(present(&rt.elements(), "document-outline-0"), "Preview restores the outline");

    // Copy path writes the path; Mention adds it to the draft without closing the reader.
    rt.click_by_role("button", "Copy path");
    rt.frame(0.02);
    assert_eq!(clipboard.text().as_deref().map(String::as_str), Some("docs/guide.md"));
    rt.click("document-mention");
    rt.frame(0.0);
    assert!(rt.state.draft.text.contains("@docs/guide.md"), "the draft gained the mention: {:?}", rt.state.draft.text);
    assert_eq!(doc_path(&rt.state).as_deref(), Some("docs/guide.md"), "Mention leaves the reader open");

    let received: Vec<String> = lines_rx.try_iter().collect();
    assert_eq!(received, [
        "GET /api/workspaces/ws/files?q= HTTP/1.1".to_string(),
        "GET /api/workspaces/ws/files?q=guide HTTP/1.1".to_string(),
        "GET /api/workspaces/ws/file?path=docs%2Fguide.md HTTP/1.1".to_string(),
    ]);
    server.join().expect("exact document requests checked");
}

#[test]
fn tables_sources_and_binary_documents_render_honestly() {
    let seeded = |path: &str, view: awui_client::FileView| {
        let mut s = State::new();
        s.player.no_stream = true;
        s.prefs = crate::prefs::Prefs::memory();
        s.open_document(Some(path));
        if let Some(FileOpen::Document(doc)) = &mut s.file_open {
            doc.view = Some(view);
            doc.query.focused = false;
        }
        runtime(s, (1280.0, 800.0))
    };

    let csv = "name,score\nalpha,3\nbeta,4\n";
    let mut rt = seeded("data/results.csv", awui_client::FileView { path: "data/results.csv".into(), size: csv.len() as u64, text: Some(csv.into()), binary: false, truncated: false, lines: 3 });
    rt.frame(0.0);
    let elements = rt.elements();
    assert!(by_key(&elements, "document-meta-kind").text.as_deref().is_some_and(|t| t.starts_with("CSV ")));
    assert!(present(&elements, "document-table"));
    assert!(elements.iter().any(|e| e.text.as_deref() == Some("alpha")), "a table cell is drawn");
    assert!(!present(&elements, "document-preview-toggle"), "a table has no Preview/Source toggle");

    let mut rt = seeded("src/main.rs", awui_client::FileView { path: "src/main.rs".into(), size: 14, text: Some("fn main() {}\n".into()), binary: false, truncated: false, lines: 1 });
    rt.frame(0.0);
    let elements = rt.elements();
    assert!(by_key(&elements, "document-meta-kind").text.as_deref().is_some_and(|t| t.starts_with("Unsupported ")));
    assert!(present(&elements, "document-unsupported"), "an unsupported format says so instead of faking prose");

    let mut rt = seeded("docs/guide.md", awui_client::FileView { path: "docs/guide.md".into(), size: 99, text: None, binary: true, truncated: false, lines: 0 });
    rt.frame(0.0);
    let elements = rt.elements();
    assert_eq!(by_key(&elements, "document-binary").text.as_deref(), Some("Binary files are not shown as text. Open the file in your project editor instead."));

    let mut rt = seeded("notes.txt", awui_client::FileView { path: "notes.txt".into(), size: 12, text: Some("plain words\n".into()), binary: false, truncated: false, lines: 1 });
    rt.frame(0.0);
    let elements = rt.elements();
    assert!(by_key(&elements, "document-meta-kind").text.as_deref().is_some_and(|t| t.starts_with("Plain text ")));
    assert_eq!(by_key(&elements, "document-source-line-0").text.as_deref(), Some("plain words"), "text falls back to exact source");
}

#[test]
fn read_beside_chat_in_the_file_viewer_opens_the_reader() {
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    s.open_file("README.md", "# Release notes\n\nThe viewer renders prose.\n");
    let mut rt = runtime(s, (1280.0, 800.0));
    rt.frame(0.0);
    rt.frame(0.0);
    let elements = rt.elements();
    let beside = by_key(&elements, "file-read-beside");
    assert_eq!(beside.label.as_deref(), Some("Read beside chat"));
    rt.click("file-read-beside");
    rt.frame(0.0);
    assert_eq!(doc_path(&rt.state).as_deref(), Some("README.md"), "the reader opens on the viewer's file");
    assert!(present(&rt.elements(), "document-reader"));
}

#[test]
fn the_picker_fits_a_390_px_window() {
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    s.load_fixture("showcase");
    crate::document_ui::scene_picker(&mut s);
    let mut rt = Runtime::new(s, crate::view, (390.0, 844.0), rune::Env::new(true, 1.0));
    rt.frame(0.0);
    rt.frame(0.0);
    let elements = rt.elements();
    for key in ["document-reader", "document-head", "document-search", "document-search-input", "document-filters", "document-empty"] {
        let e = by_key(&elements, key);
        assert!(e.rect[0] >= -0.5 && e.rect[0] + e.rect[2] <= 390.5, "{key} fits 390: {:?}", e.rect);
        assert!(e.rect[1] >= -0.5 && e.rect[1] + e.rect[3] <= 844.5, "{key} sits in the window: {:?}", e.rect);
    }
    assert_eq!(by_key(&elements, "document-title").text.as_deref(), Some("Read a document"));
}
