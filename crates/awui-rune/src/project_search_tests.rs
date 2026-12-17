//! Runtime and loopback proof for project search (`ProjectSearch.tsx`): grouped results in an
//! 80-row window with marked matches, Enter mentioning `@path:line` into the draft, Alt+Enter
//! and the file's name opening the viewer at the line, the two-character minimum, and the
//! stale list refusing to pick.
use std::io::Write;
use std::net::TcpListener;
use std::time::Duration;

use rune::{Key, KeyEvent, Mods, Runtime};

use crate::{poll, FileOpen, State};

fn reply(socket: &mut std::net::TcpStream, status: &str, mime: &str, bytes: &[u8]) {
    write!(socket, "HTTP/1.1 {status}\r\nContent-Type: {mime}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", bytes.len()).unwrap();
    socket.write_all(bytes).unwrap();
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

fn by_key<'a>(elements: &'a [rune::ElementInfo], key: &str) -> &'a rune::ElementInfo {
    elements.iter().find(|e| e.key.as_deref() == Some(key)).unwrap_or_else(|| panic!("{key} is drawn"))
}

fn present(elements: &[rune::ElementInfo], key: &str) -> bool {
    elements.iter().any(|e| !e.exiting && e.key.as_deref() == Some(key))
}

fn found(path: &str, line: u32, text: &str) -> awui_api::ProjectSearchMatch {
    awui_api::ProjectSearchMatch { path: path.into(), line, text: text.into() }
}

/// Open the dialog over preset matches answering "theme", with the search clock parked so no
/// second request replaces them.
fn preset(rt: &mut Runtime<State>, matches: Vec<awui_api::ProjectSearchMatch>) {
    rt.update(|s, _| {
        crate::project_search_ui::open(s);
        s.nav.text = rune::TextEdit::new("theme");
        s.nav.text.focused = true;
        s.nav.matches = matches;
        s.nav.answered_query = "theme".into();
        s.nav.sent_query = "theme".into();
        s.nav.selected = 0;
        s.nav.shown = crate::session_nav::SEARCH_WINDOW;
        s.nav.search_at = 1.0e9;
        s.nav.sent_seq = s.nav.seq;
    });
    rt.frame(0.0);
    rt.frame(0.0);
}

#[test]
fn typing_searches_the_server_and_enter_mentions_the_picked_line() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let (lines_tx, lines_rx) = std::sync::mpsc::channel();
    let server = std::thread::spawn(move || {
        let mut matched = 0usize;
        while matched < 1 {
            let (mut socket, _) = listener.accept().unwrap();
            let request = crate::tests::request(&mut socket);
            let line = request.lines().next().unwrap_or_default().to_string();
            if line.starts_with("GET /api/workspaces/ws/search?q=theme&case=0 ") {
                let body = serde_json::json!({ "matches": [
                    { "path": "src/theme.rs", "line": 12, "text": "fn theme() {}" },
                    { "path": "src/theme.rs", "line": 40, "text": "paint_the_theme();" },
                    { "path": "docs/theme-guide.md", "line": 3, "text": "The theme guide." }
                ], "truncated": false });
                reply(&mut socket, "200 OK", "application/json", body.to_string().as_bytes());
                lines_tx.send(line).unwrap();
                matched += 1;
            } else {
                reply(&mut socket, "404 Not Found", "application/json", br#"{"code":"fixture","error":"not this fixture's route"}"#);
            }
        }
    });
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    s.settings_kicked = true;
    s.base = Some(base.clone());
    s.session = Some(awui_view::session::Session::recorded(&base, "file-chat", serde_json::json!({
        "chatId": "file-chat", "harnessId": "fake", "status": "idle", "title": "Files", "items": [], "pending": [], "config": {}, "capabilities": {},
        "workspace": { "id": "ws", "path": "/workspace/demo", "name": "demo" }
    })));
    let mut rt = runtime(s, (1280.0, 800.0));
    rt.update(|s, _| crate::project_search_ui::open(s));
    rt.frame(0.0);
    rt.key(KeyEvent { key: Key::Text("theme".into()), mods: Mods::default() });
    rt.frame(0.0);
    assert_eq!(rt.state.nav.text.text, "theme");
    // The 220 ms debounce is the poll clock's; the test makes it due instead of waiting wall time.
    rt.update(|s, _| s.nav.search_at = 0.0);
    wait(&mut rt, "the search answer", |s| s.nav.matches.len() == 3 && s.nav.answered_query == "theme");
    rt.frame(0.0);
    let elements = rt.elements();
    assert_eq!(by_key(&elements, "project-search-status").text.as_deref(), Some("3 matches in 2 files"));
    // Grouped by file: one header button per path, each naming the file it opens.
    for key in ["project-group-0", "project-group-1"] {
        assert!(present(&elements, key), "{key} is drawn");
    }
    assert!(!present(&elements, "project-group-2"), "consective same-file rows share one header");
    assert!(elements.iter().any(|e| e.role == "button" && e.label.as_deref() == Some("src/theme.rs")), "the file header is a button naming its path");
    assert!(elements.iter().any(|e| e.role == "button" && e.label.as_deref() == Some("docs/theme-guide.md")));
    assert!(present(&elements, "project-match-2"), "all three rows are drawn");
    // Down then Enter: the line goes into the draft as @path:line and the dialog closes.
    rt.key(KeyEvent { key: Key::Down, mods: Mods::default() });
    rt.frame(0.0);
    assert_eq!(rt.state.nav.selected, 1);
    rt.key(KeyEvent { key: Key::Enter, mods: Mods::default() });
    rt.frame(0.0);
    assert!(!rt.state.nav.browse, "picking closes the dialog");
    assert_eq!(rt.state.draft.text, "@src/theme.rs:40");
    assert!(rt.state.draft.focused, "the composer takes the focus");
    let received: Vec<String> = lines_rx.try_iter().collect();
    assert_eq!(received, ["GET /api/workspaces/ws/search?q=theme&case=0 HTTP/1.1".to_string()]);
    server.join().expect("exact search request checked");
}

#[test]
fn results_group_by_file_in_an_80_row_window_with_a_show_more_button() {
    let mut matches = vec![
        found("src/theme.rs", 12, "theme one"),
        found("src/theme.rs", 40, "theme two"),
        found("docs/theme-guide.md", 3, "theme three"),
    ];
    for n in 0..90 {
        matches.push(found("src/many.rs", 100 + n, &format!("theme filler {n}")));
    }
    let mut rt = runtime(State::new(), (1280.0, 800.0));
    preset(&mut rt, matches);
    let elements = rt.elements();
    assert_eq!(by_key(&elements, "project-search-status").text.as_deref(), Some("93 matches in 3 files"));
    for key in ["project-group-0", "project-group-1", "project-group-2"] {
        assert!(present(&elements, key), "{key} is drawn");
    }
    assert!(present(&elements, "project-match-79"), "the 80th row is drawn");
    assert!(!present(&elements, "project-match-80"), "the 81st row waits for the next window");
    let more = by_key(&elements, "project-search-more");
    assert_eq!(more.label.as_deref(), Some("Show 13 more"));
    // The button (scrolled into view, below the fold at rest) draws what remains.
    rt.update(|_s, tx| tx.scroll_into_view_in("project-search-scroll", "project-search-more".to_string()));
    rt.frame(0.0);
    rt.click("project-search-more");
    rt.frame(0.0);
    let elements = rt.elements();
    assert!(present(&elements, "project-match-92"), "showing more draws the rest");
    assert!(!present(&elements, "project-search-more"), "the button is spent");
    // Stepping onto the last drawn row also draws the next window, as the web's list does.
    let mut many = vec![found("src/theme.rs", 12, "theme one")];
    for n in 0..90 {
        many.push(found("src/many.rs", 100 + n, &format!("theme filler {n}")));
    }
    let mut rt = runtime(State::new(), (1280.0, 800.0));
    preset(&mut rt, many);
    rt.update(|s, _| s.nav.selected = 79);
    rt.key(rune::KeyEvent { key: Key::Down, mods: Mods::default() });
    rt.frame(0.0);
    assert!(present(&rt.elements(), "project-match-80"), "the next window is drawn");
    // At 390 px the grouped dialog fits the window.
    let mut rt = runtime(State::new(), (390.0, 844.0));
    preset(&mut rt, vec![found("src/theme.rs", 12, "theme one")]);
    for element in rt.elements() {
        if element.key.as_deref().is_some_and(|k| k.starts_with("project-")) {
            assert!(element.rect[0] + element.rect[2] <= 390.5, "{} fits 390: {:?}", element.key.as_deref().unwrap(), element.rect);
        }
    }
}

#[test]
fn a_row_click_mentions_and_the_file_name_opens_at_its_first_line() {
    let matches = || vec![
        found("src/theme.rs", 12, "theme one"),
        found("src/theme.rs", 5, "theme two"),
        found("docs/theme-guide.md", 3, "theme three"),
    ];
    // Clicking a result row mentions it.
    let mut rt = runtime(State::new(), (1280.0, 800.0));
    preset(&mut rt, matches());
    rt.click("project-match-1");
    rt.frame(0.0);
    assert!(!rt.state.nav.browse);
    assert_eq!(rt.state.draft.text, "@src/theme.rs:5");

    // Clicking the file's name opens it at that file's first listed line, marked.
    let mut rt = runtime(State::new(), (1280.0, 800.0));
    preset(&mut rt, matches());
    rt.click_by_role("button", "src/theme.rs");
    rt.frame(0.0);
    rt.frame(0.0);
    assert!(!rt.state.nav.browse);
    let selected = match rt.state.file_open.as_ref() {
        Some(FileOpen::File(file)) => {
            assert_eq!(file.path(), "src/theme.rs");
            file.selection_range()
        }
        _ => None,
    };
    assert_eq!(selected, Some((12, 12)), "the viewer's first listed line is marked");

    // Alt+Enter on a result opens it at its own line instead of mentioning.
    let mut rt = runtime(State::new(), (1280.0, 800.0));
    preset(&mut rt, matches());
    rt.update(|s, _| s.nav.selected = 1);
    rt.key(KeyEvent { key: Key::Enter, mods: Mods { alt: true, ..Mods::default() } });
    rt.frame(0.0);
    rt.frame(0.0);
    assert!(!rt.state.nav.browse);
    assert_eq!(rt.state.draft.text, "", "Alt+Enter opens; it does not mention");
    let selected = match rt.state.file_open.as_ref() {
        Some(FileOpen::File(file)) if file.path() == "src/theme.rs" => file.selection_range(),
        _ => None,
    };
    assert_eq!(selected, Some((5, 5)));
}

#[test]
fn one_character_searches_nothing_and_a_stale_list_refuses_to_pick() {
    let mut rt = runtime(State::new(), (1280.0, 800.0));
    rt.update(|s, _| crate::project_search_ui::open(s));
    rt.frame(0.0);
    let elements = rt.elements();
    let status = by_key(&elements, "project-search-status").text.as_deref().unwrap_or_default().to_string();
    assert!(status.starts_with("Type two characters or more."), "the minimum is stated: {status}");
    rt.key(KeyEvent { key: Key::Text("t".into()), mods: Mods::default() });
    rt.frame(0.0);
    rt.frame(0.0);
    assert!(!rt.state.nav.busy, "one character sends no search");
    assert!(rt.state.nav.matches.is_empty());

    // Answers for "theme" under a newer query are stale: status searches, Enter picks nothing.
    preset(&mut rt, vec![found("src/theme.rs", 12, "theme one")]);
    rt.update(|s, _| {
        s.nav.text = rune::TextEdit::new("themes");
        crate::session_nav::edit(s);
    });
    rt.frame(0.0);
    assert!(crate::session_nav::project_stale(&rt.state));
    let elements = rt.elements();
    assert_eq!(by_key(&elements, "project-search-status").text.as_deref(), Some("Searching…"));
    rt.key(KeyEvent { key: Key::Enter, mods: Mods::default() });
    rt.frame(0.0);
    assert!(rt.state.nav.browse, "a stale Enter does not close the dialog");
    assert_eq!(rt.state.draft.text, "", "a stale Enter mentions nothing");
}
