//! Runtime proofs for lane KEYS' remaining chords: `?` opens the shortcut sheet outside a text box (and types
//! inside one), Alt+Up/Down moves a focused sidebar session in its hand order through the real order route, and
//! Mod+click a session row takes the retained new-tab path a plain click does not.

use std::io::Write;
use std::net::TcpListener;

use rune::{Key, KeyEvent, Mods, Runtime};

use crate::State;

fn record() -> serde_json::Value {
    serde_json::json!({
        "chatId": "pal", "sessionId": "fake:pal", "harnessId": "fake", "status": "idle",
        "title": "Palette", "items": [], "pending": [], "capabilities": {},
        "workspace": {"id": "ws", "name": "demo", "path": "/tmp/demo"}
    })
}

fn chat_state() -> State {
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    s.sidebar_pref = Some(true);
    s.player.no_stream = true;
    s.session = Some(crate::session::Session::recorded("http://127.0.0.1:1", "pal", record()));
    s.apply_session();
    s
}

fn runtime(s: State) -> Runtime<State> {
    let mut rt = Runtime::new(s, crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
    rt.poll = Some(crate::poll);
    for _ in 0..4 {
        rt.frame(0.0);
    }
    rt
}

fn settle(rt: &mut Runtime<State>, frames: usize) {
    for _ in 0..frames {
        rt.frame(1.0 / 60.0);
    }
}

fn key(rt: &mut Runtime<State>, event: KeyEvent) {
    rt.key(event);
    settle(rt, 3);
}

#[test]
fn question_mark_types_in_the_composer_and_opens_the_sheet_outside_it() {
    // Inside the focused composer the character is text, as the web's excluded targets keep it.
    let mut s = chat_state();
    s.draft.focused = true;
    let mut rt = runtime(s);
    // AppSpec's on_key is only wired by the real App, so install it as the window host would.
    rt.on_key = Some(crate::on_key);
    key(&mut rt, KeyEvent { key: Key::Text("?".into()), mods: Mods::default() });
    assert!(rt.state.draft.text.contains('?'), "the ? landed in the draft: {:?}", rt.state.draft.text);
    assert!(!rt.state.shortcuts_open, "the sheet stays closed over a text box");

    // With focus on a non-text control (a sidebar row), ? opens the sheet; Ctrl+/ toggles it shut again.
    let s = listed_state(None);
    let mut rt = runtime(s);
    rt.on_key = Some(crate::on_key);
    focus_row(&mut rt, "Beta");
    key(&mut rt, KeyEvent { key: Key::Text("?".into()), mods: Mods::default() });
    assert!(rt.state.shortcuts_open, "? outside a text box opens the sheet");
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("keys-filter")), "the sheet's filter draws");
    // Escape in the filter box closes the sheet at once (the web input's onKeyDown).
    key(&mut rt, KeyEvent { key: Key::Escape, mods: Mods::default() });
    assert!(!rt.state.shortcuts_open, "Escape closes it again");
    // Ctrl+/ opens it from the row too (the sheet's other opener).
    focus_row(&mut rt, "Beta");
    key(&mut rt, KeyEvent { key: Key::Command('/'), mods: Mods { ctrl: true, cmd: true, ..Default::default() } });
    assert!(rt.state.shortcuts_open, "Ctrl+/ opens it again");
}

fn listed_state(base: Option<String>) -> State {
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    s.sidebar_pref = Some(true);
    s.player.no_stream = true;
    s.base = base;
    s.sessions.workspaces = vec![awui_client::Workspace { id: "ws".into(), path: "/tmp/demo".into(), name: "demo".into(), direnv: None }];
    s.nav.harness = "fake".into();
    let at = |id: &str, title: &str, time: &str, live: Option<&str>| awui_view::session_groups::ProjectSession {
        id: id.into(),
        harness_id: "fake".into(),
        workspace_id: "ws".into(),
        title: title.into(),
        updated_at: Some(time.into()),
        live_chat_id: live.map(str::to_string),
        ..Default::default()
    };
    s.sessions.sessions = vec![
        at("a", "Alpha", "2026-12-13T10:00:00Z", Some("chat-a")),
        at("b", "Beta", "2026-12-13T09:00:00Z", Some("chat-b")),
        at("c", "Gamma", "2026-12-13T08:00:00Z", Some("chat-c")),
    ];
    s.apply_listing(&s.sessions.clone());
    s
}

/// Focus the sidebar row whose label carries `title`, by role and accessible name.
fn focus_row(rt: &mut Runtime<State>, title: &str) {
    let key = rt.elements().iter()
        .find(|e| e.role == "button" && e.label.as_deref().is_some_and(|label| label.starts_with(title)))
        .and_then(|e| e.key.clone())
        .unwrap_or_else(|| panic!("no session row for {title}"));
    rt.update(|_, tx| tx.focus(key, true));
    settle(rt, 3);
}

#[test]
fn alt_up_moves_a_focused_session_in_its_hand_order_through_the_real_route() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let (body_tx, body_rx) = std::sync::mpsc::channel::<String>();
    // The poll's bootstrap read comes first; answer it blankly and keep accepting until the order lands.
    let server = std::thread::spawn(move || {
        loop {
            let Ok((mut socket, _)) = listener.accept() else { return };
            let request = crate::tests::request(&mut socket);
            let body = request.split("\r\n\r\n").nth(1).unwrap_or_default().to_string();
            if request.starts_with("POST /api/sessions/order") {
                let ids: Vec<String> = serde_json::from_str::<serde_json::Value>(&body).ok()
                    .and_then(|v| v.get("ids").and_then(|ids| ids.as_array()).map(|a| a.iter().filter_map(|i| i.as_str().map(str::to_string)).collect()))
                    .unwrap_or_default();
                let reply = format!("{{\"ids\":{}}}", serde_json::to_string(&ids).unwrap());
                socket.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}", reply.len()).as_bytes()).unwrap();
                let _ = body_tx.send(body);
                return;
            }
            socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}").unwrap();
        }
    });
    let mut s = listed_state(Some(base));
    let mut rt = runtime(s);
    // At the top of its order an Alt+Up goes nowhere: no request leaves.
    focus_row(&mut rt, "Alpha");
    key(&mut rt, KeyEvent { key: Key::Up, mods: Mods { alt: true, ..Default::default() } });
    settle(&mut rt, 10);
    assert!(rt.state.sessions.orders.is_empty(), "the first row cannot move up: {:?}", rt.state.sessions.orders);
    // The second row moves up one place inside its project, through POST /api/sessions/order.
    focus_row(&mut rt, "Beta");
    key(&mut rt, KeyEvent { key: Key::Up, mods: Mods { alt: true, ..Default::default() } });
    let body = body_rx.recv_timeout(std::time::Duration::from_secs(10)).expect("an order request arrived");
    let sent: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(sent["harnessId"], "fake");
    assert_eq!(sent["workspaceId"], "ws");
    assert_eq!(sent["ids"], serde_json::json!(["b", "a", "c"]), "Beta moved above Alpha");
    // The reply lands on a worker thread, so wait in real time (up to 5 s), not in frames that finish in microseconds.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while std::time::Instant::now() < deadline {
        rt.frame(1.0 / 60.0);
        if rt.state.sessions.orders.contains_key("fake:ws") { break; }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(rt.state.sessions.orders.get("fake:ws").map(|ids| ids.as_slice()), Some(["b".to_string(), "a".to_string(), "c".to_string()].as_slice()), "the server's order stands");
    server.join().unwrap();
}

#[test]
fn mod_click_a_session_row_takes_the_retained_new_tab_path() {
    // No server base: open_row itself returns at once, so only the chord's retain step can mark tab_ids.
    let s = listed_state(None);
    let mut rt = runtime(s);
    let row = rt.elements().iter()
        .find(|e| e.role == "button" && e.label.as_deref().is_some_and(|label| label.starts_with("Beta")))
        .expect("Beta's row draws")
        .clone();
    let (x, y) = (row.rect[0] + row.rect[2] / 2.0, row.rect[1] + row.rect[3] / 2.0);
    let click = |rt: &mut Runtime<State>, mods: Mods| {
        rt.physical_input(rune::PhysicalInput::Modifiers(mods));
        rt.pointer_move(x, y);
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.physical_input(rune::PhysicalInput::Modifiers(Mods::NONE));
        settle(rt, 3);
    };
    click(&mut rt, Mods::NONE);
    assert!(!rt.state.tab_ids.iter().any(|id| id == "b"), "a plain click retains nothing: {:?}", rt.state.tab_ids);
    click(&mut rt, Mods::CMD);
    assert!(rt.state.tab_ids.iter().any(|id| id == "b"), "Mod+click retained Beta as a new tab: {:?}", rt.state.tab_ids);
}
