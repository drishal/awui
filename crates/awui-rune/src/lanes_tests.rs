//! Commands leave one at a time and in order, off the window's thread, show their effect at once, and are asked again
//! under the same key when their answer is lost. A refusal puts back what was shown and what was written.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rune::{Env, Runtime};
use serde_json::{Value, json};

use crate::State;

/// How the scripted server treats the next request: hang up without a word, or answer after a wait.
enum Act { Drop, Answer(u16, &'static str, u64) }

#[derive(Clone, Debug, PartialEq)]
struct Heard { line: String, key: String, body: Value }

fn read(socket: &mut TcpStream) -> Heard {
    socket.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let (mut input, mut chunk) = (Vec::new(), [0u8; 8192]);
    loop {
        let count = socket.read(&mut chunk).expect("request bytes");
        assert!(count > 0, "a whole request");
        input.extend_from_slice(&chunk[..count]);
        let Some(split) = input.windows(4).position(|window| window == b"\r\n\r\n").map(|at| at + 4) else { continue };
        let head = String::from_utf8_lossy(&input[..split]).into_owned();
        let header = |name: &str| head.lines().find_map(|line| line.split_once(':').filter(|(key, _)| key.eq_ignore_ascii_case(name)).map(|(_, value)| value.trim().to_string()));
        let length: usize = header("content-length").and_then(|value| value.parse().ok()).unwrap_or(0);
        if input.len() < split + length { continue; }
        let line = head.lines().next().unwrap().trim_end_matches(" HTTP/1.1").to_string();
        return Heard { line, key: header("idempotency-key").unwrap_or_default(), body: serde_json::from_slice(&input[split..]).unwrap_or(Value::Null) };
    }
}

fn server(script: Vec<Act>) -> (String, Arc<Mutex<Vec<Heard>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let heard = Arc::new(Mutex::new(Vec::new()));
    let log = heard.clone();
    std::thread::spawn(move || for act in script {
        let (mut socket, _) = listener.accept().unwrap();
        log.lock().unwrap().push(read(&mut socket));
        if let Act::Answer(status, body, wait) = act {
            std::thread::sleep(Duration::from_millis(wait));
            let _ = write!(socket, "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
        }
    });
    (base, heard)
}

fn chat(base: &str, status: &str) -> Runtime<State> {
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    s.player.no_stream = true;
    let record = json!({
        "chatId": "c1", "harnessId": "fake", "status": status, "workspace": { "id": "w", "name": "w", "path": "/w" },
        "config": { "model": "a/one", "thinkingLevel": "low", "thinkingLevels": ["low", "high"] },
        "pending": [{ "id": "q1", "kind": "confirm", "title": "Run it?" }],
        "items": [{ "id": "u1", "kind": "user", "text": "First" }, { "id": "a1", "kind": "assistant", "text": "Short." }],
    });
    s.session = Some(crate::session::Session::recorded(base, "c1", record));
    s.apply_session();
    let mut rt = Runtime::new(s, crate::view, (1100.0, 800.0), Env::new(true, 1.0));
    rt.frame(0.0);
    rt
}

/// Run the window's clock until `done` says so.
fn until(rt: &mut Runtime<State>, what: &str, done: impl Fn(&State) -> bool) {
    let start = Instant::now();
    loop {
        let mut met = false;
        rt.update(|s, tx| { if crate::lanes::poll(s, tx) { s.apply_session(); } met = done(s); });
        rt.frame(1.0 / 60.0);
        if met { return; }
        assert!(start.elapsed() < Duration::from_secs(10), "never: {what}");
        std::thread::sleep(Duration::from_millis(4));
    }
}

fn config(s: &State, key: &str) -> String { s.session.as_ref().unwrap().value["config"][key].as_str().unwrap_or("").to_string() }
fn quiet(s: &State) -> bool { !s.sending() && crate::lanes::idle(s) }
fn write_and_send(rt: &mut Runtime<State>, words: &str) {
    rt.update(|s, tx| { s.draft = rune::TextEdit::new(words); s.send_mode(crate::composer_send::SendMode::Normal, tx); });
}

#[test]
fn a_change_and_a_prompt_go_in_order_and_a_lost_answer_is_asked_again_once() {
    let ok = || Act::Answer(200, "{}", 0);
    let (base, heard) = server(vec![Act::Answer(200, "{\"model\":null}", 300), Act::Drop, ok()]);
    let mut rt = chat(&base, "idle");
    let pressed = Instant::now();
    rt.update(|s, _| s.patch_config(json!({ "thinkingLevel": "high" })));
    write_and_send(&mut rt, "Go on");
    assert!(pressed.elapsed() < Duration::from_millis(250), "the window did not wait for the slow answer");
    rt.update(|s, _| {
        assert_eq!(config(s, "thinkingLevel"), "high", "the change shows before the server answers");
        assert!(s.draft.text.is_empty() && s.sending());
    });
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(heard.lock().unwrap().len(), 1, "the prompt waits for the change before it");
    // The stream still tells the old level; the change on its way stays shown.
    rt.update(|s, _| { s.session.as_mut().unwrap().value["config"]["thinkingLevel"] = json!("low"); s.apply_session(); assert_eq!(config(s, "thinkingLevel"), "high"); });
    until(&mut rt, "the prompt says it is on its way", |s| crate::lanes::row_of(s).is_some());
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("sending-card")));
    until(&mut rt, "both are answered", quiet);
    let heard = heard.lock().unwrap();
    assert_eq!(heard.iter().map(|h| h.line.as_str()).collect::<Vec<_>>(), ["PATCH /api/chats/c1/config", "POST /api/chats/c1/messages", "POST /api/chats/c1/messages"]);
    assert_eq!(heard[1], heard[2], "the same prompt under the same key, which the server runs once");
    assert!(!heard[1].key.is_empty() && heard[0].key != heard[1].key);
    rt.update(|s, _| { assert!(s.toasts.toasts.is_empty(), "nothing to complain about"); assert!(s.composer.attempt.is_none()); });
}

#[test]
fn a_refusal_puts_back_the_level_the_card_the_run_and_the_words() {
    let no = || Act::Answer(400, "{\"error\":{\"code\":\"no\",\"message\":\"Not now\"}}", 0);
    let (base, _) = server((0..4).map(|_| no()).collect());
    let mut rt = chat(&base, "running");
    rt.update(|s, _| {
        s.patch_config(json!({ "thinkingLevel": "high" }));
        s.answer_request("q1", crate::session::Answer::Approve);
        assert!(s.requests.is_empty(), "the card leaves as it is answered");
        s.stop_run();
        assert_eq!(s.session.as_ref().unwrap().value["status"], "stopping");
    });
    until(&mut rt, "all are refused", quiet);
    rt.update(|s, _| {
        assert_eq!(config(s, "thinkingLevel"), "low");
        assert_eq!(s.requests.len(), 1, "the unanswered request waits again");
        assert_eq!(s.session.as_ref().unwrap().value["status"], "running");
        s.session.as_mut().unwrap().value["status"] = json!("idle");
        s.answer_request("q1", crate::session::Answer::Approve);
    });
    until(&mut rt, "refused again", quiet);
}

#[test]
fn a_refused_prompt_comes_back_or_is_stashed_beside_new_words() {
    let no = || Act::Answer(409, "{\"error\":{\"code\":\"busy\",\"message\":\"Busy\"}}", 60);
    let (base, heard) = server(vec![no(), no(), no()]);
    let mut rt = chat(&base, "idle");
    // A waiting question stands where the composer goes.
    rt.update(|s, _| { s.session.as_mut().unwrap().value["pending"] = json!([]); s.apply_session(); });
    write_and_send(&mut rt, "First words");
    until(&mut rt, "refused", quiet);
    rt.update(|s, _| assert_eq!(s.draft.text, "First words"));
    rt.update(|s, tx| s.send_mode(crate::composer_send::SendMode::Normal, tx));
    rt.update(|s, _| s.draft = rune::TextEdit::new("Already writing the next"));
    rt.frame(1.0 / 60.0);
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("composer-send") && e.disabled), "the next prompt waits for this one");
    until(&mut rt, "refused again", quiet);
    rt.update(|s, _| {
        assert_eq!(s.draft.text, "Already writing the next");
        assert_eq!(s.prefs.stashed()[0].text, "First words");
    });
    let heard = heard.lock().unwrap();
    assert_eq!(heard[0].key, heard[1].key, "the same words sent again keep their key");
}

#[test]
fn a_prompt_refused_after_the_tab_changed_goes_back_to_its_own_chat() {
    let (base, _) = server(vec![Act::Answer(409, "{\"error\":{\"code\":\"busy\",\"message\":\"Busy\"}}", 60)]);
    let mut rt = chat(&base, "idle");
    write_and_send(&mut rt, "For the first chat");
    rt.update(|s, _| {
        s.capture_tab_session();
        s.session = Some(crate::session::Session::recorded("http://127.0.0.1:9", "c2", json!({ "chatId": "c2", "harnessId": "fake", "status": "idle", "items": [] })));
        s.draft = rune::TextEdit::new("");
        s.apply_session();
    });
    until(&mut rt, "refused", quiet);
    rt.update(|s, _| {
        assert_eq!(s.draft.text, "", "not in the chat on screen");
        let key = crate::tab_state::canonical(s.tab_lifecycle.reader_of("c1").unwrap());
        assert_eq!(s.tab_lifecycle.take_draft(&key).as_deref(), Some("For the first chat"));
    });
}

#[test]
fn a_window_that_closes_waits_for_what_is_on_its_way() {
    let (base, heard) = server(vec![Act::Answer(202, "{}", 200), Act::Answer(202, "{}", 0)]);
    let mut rt = chat(&base, "idle");
    write_and_send(&mut rt, "Before I go");
    rt.update(|s, _| {
        s.patch_config(json!({ "thinkingLevel": "high" }));
        crate::lanes::finish(s);
        assert!(s.draft.text.is_empty());
    });
    assert_eq!(heard.lock().unwrap().len(), 2);
}

/// A server that answers by path, whatever order the window's workers ask in: its own features, and a refusal of every side question.
fn side_server(features: Value) -> (String, Arc<Mutex<Vec<Heard>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let heard = Arc::new(Mutex::new(Vec::new()));
    let log = heard.clone();
    let mut boot: Value = serde_json::from_str(include_str!("../../awui-api/tests/fixtures/bootstrap.json")).unwrap();
    boot["features"] = features;
    std::thread::spawn(move || for socket in listener.incoming() {
        let mut socket = socket.unwrap();
        let asked = read(&mut socket);
        let (status, body) = if asked.line == "GET /api/bootstrap" { (200, boot.to_string()) } else { (409, "{\"error\":{\"code\":\"side_limit\",\"message\":\"Too many side chats\"}}".to_string()) };
        log.lock().unwrap().push(asked);
        let _ = write!(socket, "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
    });
    (base, heard)
}

/// `/btw` with a picture and a parked paste staged, sent the way Enter sends while the chat works.
fn ask_with_attachments(base: &str, words: &str) -> Runtime<State> {
    let mut rt = chat(base, "running");
    rt.poll = Some(crate::poll);
    rt.update(|s, tx| {
        s.base = Some(base.to_string());
        s.fixture_steer = true;
        s.composer.images = vec![awui_view::images::PendingImage { id: 1.0, mime_type: awui_view::images::ImageMimeType::Png, data: "iVBORw0KGgo=".into(), width: None, height: None }];
        s.composer.pastes = vec![crate::composer_send::ParkedPaste { id: "paste-0001".into(), path: "/tmp/p.txt".into(), bytes: 9, lines: 1 }];
        s.draft = rune::TextEdit::new(words);
        s.send_mode(crate::composer_send::SendMode::Steer, tx);
    });
    rt
}

fn staged(s: &State) -> (usize, usize) { (s.composer.images.len(), s.composer.pastes.len()) }

#[test]
fn a_side_question_takes_its_attachments_past_a_running_chat_and_a_refusal_puts_them_back() {
    let (base, heard) = side_server(json!({ "sideChats": true, "sideChatAttachments": true }));
    let mut rt = ask_with_attachments(&base, "/btw what is this?");
    rt.update(|s, _| assert!(s.draft.text.is_empty() && staged(s) == (0, 0) && s.side_question.busy, "it left the composer"));
    until(&mut rt, "it is refused", |s| !s.side_question.busy);
    rt.update(|s, _| {
        assert_eq!((s.draft.text.as_str(), staged(s)), ("/btw what is this?", (1, 1)));
        assert!(!s.side_question.open, "the form cannot show an attachment");
        assert!(s.toasts.toasts.iter().any(|toast| toast.text.contains("Too many side chats")));
    });
    let heard = heard.lock().unwrap();
    let asked: Vec<_> = heard.iter().filter(|h| h.line.starts_with("POST")).collect();
    assert_eq!(asked.iter().map(|h| h.line.as_str()).collect::<Vec<_>>(), ["POST /api/chats/c1/side"], "never a steer into the running chat");
    assert_eq!(asked[0].body, json!({ "question": "what is this?", "images": [{ "mimeType": "image/png", "data": "iVBORw0KGgo=" }], "attachments": [{ "id": "paste-0001" }] }));
}

#[test]
fn an_older_server_is_not_asked_a_side_question_it_would_answer_without_its_attachments() {
    let (base, heard) = side_server(json!({ "sideChats": true, "sideChatPick": true }));
    let mut rt = ask_with_attachments(&base, "/btw what is this?");
    until(&mut rt, "it is refused here", |s| !s.side_question.busy);
    rt.update(|s, _| assert_eq!((s.draft.text.as_str(), staged(s)), ("/btw what is this?", (1, 1))));
    assert!(heard.lock().unwrap().iter().all(|h| !h.line.starts_with("POST")));
    // With no question there is nothing to send them with: they stay where they are.
    let mut rt = ask_with_attachments(&base, "/btw");
    rt.update(|s, _| assert_eq!((s.draft.text.as_str(), staged(s), s.side_question.busy), ("/btw", (1, 1), false)));
}

#[test]
fn a_side_question_left_for_another_side_chat_does_not_block_the_next_one() {
    let (base, _) = side_server(json!({ "sideChats": true }));
    let mut rt = chat(&base, "idle");
    rt.poll = Some(crate::poll);
    rt.update(|s, tx| {
        s.base = Some(base.clone());
        s.draft = rune::TextEdit::new("/btw first");
        s.send_mode(crate::composer_send::SendMode::Normal, tx);
        // Another side chat is opened before this one is answered.
        s.ops.bump(crate::r2::Destination::Side);
    });
    until(&mut rt, "its answer ends the wait", |s| !s.side_question.busy);
    rt.update(|s, _| assert_eq!((s.draft.text.as_str(), s.side_question.open), ("/btw first", false), "the words come back, with no form over another chat"));
}
