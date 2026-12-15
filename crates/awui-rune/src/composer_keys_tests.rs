//! Real-key proof for the composer's Enter chords (`Composer.tsx` onKeyDown): Ctrl+Alt+Enter
//! sends the draft and opens a new chat, and stays put while a run is going.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::mpsc;

use crate::*;

fn read_request(socket: &mut std::net::TcpStream) -> String {
    socket.set_read_timeout(Some(std::time::Duration::from_secs(5))).unwrap();
    let mut input = Vec::new();
    let mut chunk = [0u8; 8192];
    let end = loop {
        let count = socket.read(&mut chunk).expect("request bytes");
        assert!(count > 0);
        input.extend_from_slice(&chunk[..count]);
        let Some(split) = input.windows(4).position(|window| window == b"\r\n\r\n").map(|at| at + 4) else { continue };
        let len = String::from_utf8_lossy(&input[..split])
            .lines()
            .find_map(|line| line.split_once(':').filter(|(name, _)| name.eq_ignore_ascii_case("content-length")).map(|(_, v)| v.trim().parse::<usize>().unwrap()))
            .unwrap_or(0);
        break split + len;
    };
    while input.len() < end {
        let count = socket.read(&mut chunk).unwrap();
        input.extend_from_slice(&chunk[..count]);
    }
    String::from_utf8(input[..end].to_vec()).unwrap()
}

fn respond(socket: &mut std::net::TcpStream, body: &str) {
    socket
        .write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes())
        .unwrap();
}

fn state_on(base: &str) -> State {
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    s.session = Some(session::Session::recorded(base, "chat-1", serde_json::json!({
        "chatId": "chat-1", "harnessId": "fake", "status": "idle", "title": "live",
        "items": [], "pending": [], "capabilities": {},
        "config": {}, "workspace": {"id": "ws", "path": "/workspace/demo", "name": "demo"}
    })));
    s.apply_session();
    s
}

fn chord(key: rune::Key, ctrl: bool, alt: bool, shift: bool) -> rune::KeyEvent {
    rune::KeyEvent { key, mods: rune::Mods { ctrl, alt, shift, ..Default::default() } }
}

#[test]
fn ctrl_alt_enter_sends_the_draft_and_opens_a_new_chat() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let (sent_tx, sent_rx) = mpsc::channel::<String>();
    let server = std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        let body = read_request(&mut socket);
        sent_tx.send(body.clone()).unwrap();
        respond(&mut socket, r#"{"accepted":true}"#);
        let _ = body;
    });
    let mut s = state_on(&base);
    s.draft = rune::TextEdit::new("first message");
    s.draft.focused = true;
    s.draft.set_caret(s.draft.text.len());
    let mut rt = rune::Runtime::new(s, crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
    rt.frame(0.0);
    rt.key(chord(rune::Key::Enter, true, true, false));
    rt.frame(0.0);
    let body = sent_rx.recv_timeout(std::time::Duration::from_secs(5)).expect("the draft was posted");
    assert!(body.starts_with("POST /api/chats/chat-1/messages"), "posted to the chat's messages route: {body}");
    assert!(body.contains("first message"), "the exact draft text went out: {body}");
    assert!(rt.state.draft.text.is_empty(), "the sent draft left the composer");
    assert!(rt.state.session.is_none(), "a new chat opened after the send");
    let _ = server.join();
}

#[test]
fn ctrl_alt_enter_while_working_sends_nothing_and_opens_nothing() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let (sent_tx, sent_rx) = mpsc::channel::<String>();
    let _server = std::thread::spawn(move || {
        while let Ok((mut socket, _)) = listener.accept() {
            let body = read_request(&mut socket);
            if body.starts_with("POST /api/chats/chat-1/messages") {
                let _ = sent_tx.send(body);
            }
            respond(&mut socket, r#"{"accepted":true}"#);
        }
    });
    let mut s = state_on(&base);
    s.working = true;
    s.draft = rune::TextEdit::new("keep me here");
    s.draft.focused = true;
    s.draft.set_caret(s.draft.text.len());
    let mut rt = rune::Runtime::new(s, crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
    rt.frame(0.0);
    rt.key(chord(rune::Key::Enter, true, true, false));
    rt.frame(0.0);
    assert!(sent_rx.try_recv().is_err(), "nothing posts while a run is going");
    assert_eq!(rt.state.draft.text, "keep me here");
    assert!(rt.state.session.is_some(), "still in the same chat");
}
