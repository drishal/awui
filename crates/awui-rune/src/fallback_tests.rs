//! Runtime proof for the usage-limit card: mouse and keyboard actions, busy locking,
//! a refusal in its own line, reset expiry, and the returned handoff chat.

use std::io::Write;
use std::sync::mpsc;

use rune::{Key, KeyEvent, Mods, Runtime};
use serde_json::json;

use crate::State;

fn notice() -> awui_view::model::Notice {
    awui_view::model::Notice {
        id: "fallback:1".into(), level: "info".into(), text: "Usage limit reached".into(), title: None, detail: None, detail_markdown: false, chat_id: None,
        budget_bot: None, budget_room: None, bring_back: false, earlier: false,
        fallback: Some(awui_client::FallbackOffer { target: "Claude · acme/sonnet".into(), resets_at: Some(4102444800000) }),
    }
}

fn runtime(base: String) -> Runtime<State> {
    let mut s = State::new();
    s.player.no_stream = true;
    s.settings_kicked = true;
    s.base = Some(base.clone());
    s.session = Some(crate::session::Session::recorded(&base, "chat-fallback", json!({
        "chatId":"chat-fallback", "sessionId":"fake:fallback", "harnessId":"fake", "status":"idle", "workspace":{"id":"ws","path":"/workspace/demo","name":"demo"},
        "items":[{"kind":"user","id":"u1","text":"go"},{"kind":"notice","id":"fallback:1","level":"info","text":"Usage limit reached","ambient":true,"fallback":{"target":"Claude · acme/sonnet","resetsAt":4102444800000u64}}]
    })));
    s.apply_session();
    assert!(s.turns[0].after[0].fallback.is_some(), "the fold kept the offer");
    assert!(s.turns[0].after[0].fallback.as_ref().and_then(|offer| offer.resets_at).unwrap() as f64 > s.wall_now(), "the reset is future");
    let mut rt = Runtime::new(s, crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
    rt.poll = Some(crate::poll);
    for _ in 0..6 { rt.frame(1.0 / 60.0); }
    rt.find_by_role("group", "Usage limit reached").expect("the offer is a card");
    rt.find_by_role("button", "Wait until reset").expect("the reset choice is present");
    rt.find_by_role("button", "Continue with Claude · acme/sonnet").expect("the offered target is named");
    rt
}

/// Frames until a reply from the local server has landed, or two seconds.
fn settle(rt: &mut Runtime<State>, done: impl Fn(&State) -> bool) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    while !done(&rt.state) && std::time::Instant::now() < deadline {
        rt.frame(1.0 / 60.0);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

fn click(rt: &mut Runtime<State>, label: &str) {
    rt.click_by_role("button", label);
    rt.frame(1.0 / 60.0);
}

/// Two local answers, in call order. Read-only metadata asked by the surrounding app is harmless.
fn local_answers(answers: &'static [&'static str]) -> (String, mpsc::Receiver<String>, mpsc::Sender<()>, std::thread::JoinHandle<()>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("listener");
    let base = format!("http://{}", listener.local_addr().expect("address"));
    let (seen_tx, seen_rx) = mpsc::channel::<String>();
    let (release_tx, release_rx) = mpsc::channel::<()>();
    let worker = std::thread::spawn(move || {
        let mut posts = 0;
        loop {
            let (mut socket, _) = listener.accept().expect("connection");
            let request = crate::tests::request(&mut socket);
            if request.starts_with("POST /api/chats/chat-fallback/fallback ") {
                seen_tx.send(request).expect("test reads request");
                release_rx.recv().expect("release response");
                let body = answers[posts];
                socket.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).expect("answer");
                posts += 1;
                // A handoff's answer names a chat the client then reads: that read is the last request.
                if posts == answers.len() && !body.contains("chatId") { break; }
                continue;
            }
            if request.starts_with("GET /api/chats/chat-next ") {
                let answer = json!({"chatId":"chat-next", "sessionId":"fake:handoff", "harnessId":"fake", "title":"Handed off", "status":"idle", "workspace":{"id":"ws","path":"/workspace/demo","name":"demo"}, "config":{"models":[],"thinkingLevels":[]}, "capabilities":{}, "items":[]}).to_string();
                socket.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}", answer.len()).as_bytes()).expect("opened chat");
                break;
            }
            let answer = if request.starts_with("GET /api/chats/chat-fallback/tasks ") { "[]" } else { "{}" };
            socket.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}", answer.len()).as_bytes()).expect("read-only fixture");
        }
    });
    (base, seen_rx, release_tx, worker)
}

#[test]
fn wait_uses_the_mouse_and_disables_the_other_choice_while_its_request_is_out() {
    let (base, seen_rx, release_tx, worker) = local_answers(&["{}"]);
    let mut rt = runtime(base);
    click(&mut rt, "Wait until reset");
    assert!(rt.state.fallback.busy.is_some());
    click(&mut rt, "Continue with Claude · acme/sonnet");
    let request = seen_rx.recv_timeout(std::time::Duration::from_secs(2)).expect("wait POST");
    assert!(request.starts_with("POST /api/chats/chat-fallback/fallback "), "{request}");
    assert!(request.contains(r#""id":"fallback:1""#) && request.contains(r#""action":"wait""#), "{request}");
    assert!(seen_rx.try_recv().is_err(), "the busy second press sends nothing");
    release_tx.send(()).expect("release wait answer");
    settle(&mut rt, |s| s.fallback.busy.is_none());
    assert!(rt.state.fallback.busy.is_none());
    worker.join().expect("one local answer");
}

#[test]
fn handoff_works_by_keyboard_and_opens_the_returned_chat() {
    let (base, seen_rx, release_tx, worker) = local_answers(&[r#"{"chatId":"chat-next"}"#]);
    let mut rt = runtime(base);
    rt.update(|_, tx| tx.focus("btn-fallback-handoff", true));
    rt.frame(1.0 / 60.0);
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("btn-fallback-handoff") && e.focused), "the button has keyboard focus");
    rt.key(KeyEvent { key: Key::Text(" ".into()), mods: Mods::default() });
    rt.frame(1.0 / 60.0);
    let request = seen_rx.recv_timeout(std::time::Duration::from_secs(2)).expect("handoff POST");
    assert!(request.contains(r#""id":"fallback:1""#) && request.contains(r#""action":"handoff""#), "{request}");
    release_tx.send(()).expect("release handoff answer");
    settle(&mut rt, |s| s.session.as_ref().is_some_and(|session| session.chat_id == "chat-next"));
    assert!(rt.state.fallback.busy.is_none());
    assert_eq!(rt.state.session.as_ref().unwrap().chat_id, "chat-next", "a returned handoff opens the continued chat");
    worker.join().expect("one handoff answer and the returned chat read");
}

#[test]
fn an_answer_for_a_chat_left_behind_frees_the_card_and_opens_nothing() {
    let mut rt = runtime("http://127.0.0.1:1".into());
    let (tx, rx) = mpsc::channel();
    tx.send(Ok(awui_client::FallbackAnswer { chat_id: Some("chat-next".into()) })).expect("queued answer");
    rt.update(move |s, _| {
        s.fallback.chat_id = Some("another-chat".into());
        s.fallback.busy = Some("fallback:1".into());
        s.fallback.rx = Some(rx);
    });
    rt.frame(1.0 / 60.0);
    assert!(rt.state.fallback.busy.is_none(), "the next offer can be answered");
    assert_eq!(rt.state.session.as_ref().unwrap().chat_id, "chat-fallback");
}

#[test]
fn refusal_stays_in_the_card_and_an_expired_reset_cannot_be_pressed() {
    let mut rt = runtime("http://127.0.0.1:1".into());
    rt.update(|s, _| {
        s.fallback.error = Some("This fallback is no longer available".into());
    });
    rt.frame(0.0);
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("fallback-error") && e.text.as_deref() == Some("This fallback is no longer available")), "the card owns the failure");
    assert_eq!(awui_view::fallback::card(&notice(), 4102444800000.0).unwrap().can_wait, false);
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("fallback-reset") && e.text.as_deref().is_some_and(|text| text.starts_with("The limit resets in "))), "the card says when");
    rt.update(|s, _| {
        s.session.as_mut().expect("chat").value["items"][1]["fallback"]["resetsAt"] = json!(0);
        s.apply_session();
    });
    for _ in 0..4 { rt.frame(0.0); }
    assert!(rt.elements().iter().any(|e| e.text.as_deref() == Some("No upcoming reset time is known.")), "expiry is explained in the card");
    let wait = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("btn-fallback-wait") && !e.exiting).expect("wait button");
    assert!(!wait.focusable && wait.disabled, "an expired/unknown reset leaves the wait disabled");
}
