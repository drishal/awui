//! Runtime and loopback proofs for context rotation: no real harness or user chat is involved.

use super::*;
use rune::{Runtime, Env};
use serde_json::Value;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::mpsc;

fn state(base: &str) -> State {
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    s.player.no_stream = true;
    s.session = Some(rotation_ui::recorded(base, "origin", 89.5));
    s.capture_tab_session();
    s.session = s.tab_lifecycle.take_current();
    s.apply_session();
    s.draft.text = "Keep the original draft".into();
    s.memento_session = None;
    s
}

fn fresh() -> Value {
    serde_json::json!({"snapshot":{
        "chatId":"fresh","sessionId":"fake:fresh","harnessId":"fake","status":"idle","title":"Fresh continuation",
        "items":[],"pending":[],"capabilities":{},"workspace":{"id":"ws","path":"/workspace/demo","name":"demo"}
    }})
}

fn read_request(socket: &mut std::net::TcpStream) -> String {
    let mut input = Vec::new();
    let mut chunk = [0u8;8192];
    socket.set_read_timeout(Some(std::time::Duration::from_secs(5))).unwrap();
    loop {
        let count = socket.read(&mut chunk).expect("request bytes");
        assert!(count > 0, "the request must include its empty JSON body");
        input.extend_from_slice(&chunk[..count]);
        if let Some(split) = input.windows(4).position(|window| window == b"\r\n\r\n").map(|at| at + 4) {
            let length = String::from_utf8_lossy(&input[..split]).lines().find_map(|line| {
                line.split_once(':').filter(|(key,_)| key.eq_ignore_ascii_case("content-length")).and_then(|(_,value)| value.trim().parse::<usize>().ok())
            }).unwrap_or(0);
            if input.len() >= split + length { break; }
        }
    }
    String::from_utf8(input).unwrap()
}

#[test]
fn offer_occupies_the_dock_once_and_dismisses_without_losing_the_draft() {
    for (width,height) in [(1280.0,800.0),(390.0,844.0)] {
        let mut rt = Runtime::new(state("http://127.0.0.1:1"), crate::view, (width,height), Env::new(true,1.0));
        rt.frame(0.0);
        let card = rt.elements().into_iter().find(|el| el.key.as_deref() == Some("rotation-hint")).expect("rotation card draws");
        let composer = rt.elements().into_iter().find(|el| el.key.as_deref() == Some("composer-card")).expect("composer card draws");
        assert_eq!(card.rect[0],composer.rect[0]);
        assert_eq!(card.rect[2],composer.rect[2]);
        for button in ["Start fresh session", "Don't ask again"] {
            let control = rt.elements().into_iter().find(|el| el.role == "button" && el.label.as_deref() == Some(button)).expect(button);
            assert!(control.rect[1] >= card.rect[1] && control.rect[1] + control.rect[3] <= card.rect[1] + card.rect[3], "{button} stays inside its card at {width}: {control:?} in {:?}", card.rect);
        }
        assert!(rt.elements().iter().any(|el| el.text.as_deref().is_some_and(|text| text.starts_with("This session's context is 90% full."))));
        assert!(rt.find_by_role("button","Start fresh session").is_ok());
        rt.click_by_role("button","Don't ask again");
        rt.frame(0.0);
        assert!(rt.state.prefs.flag(awui_view::rotation::ROTATION_OFF_KEY));
        assert!(rt.state.rotation_hint().is_none());
        assert!(rt.elements().iter().all(|el| el.key.as_deref() != Some("rotation-hint")));
        assert_eq!(rt.state.draft.text,"Keep the original draft");
        // The device preference is revocable; clearing it restores an offer that still applies.
        rt.update(|s,_| s.prefs.set_flag(awui_view::rotation::ROTATION_OFF_KEY,false));
        rt.frame(0.0);
        assert!(rt.state.rotation_hint().is_some());
    }
}

#[test]
fn one_press_creates_one_fresh_tab_and_retains_the_original_reader() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let (requests_tx,requests_rx) = mpsc::channel::<String>();
    let server = std::thread::spawn(move || {
        let mut tasks = Vec::new();
        for _ in 0..3 {
            let Ok((mut socket,_)) = listener.accept() else { break };
            let paths = requests_tx.clone();
            tasks.push(std::thread::spawn(move || {
                let request = read_request(&mut socket);
                paths.send(request.clone()).unwrap();
                let (status,kind,response) = if request.starts_with("GET /api/chats/fresh/events ") {
                    ("200 OK","text/event-stream",String::new())
                } else if request.starts_with("POST /api/chats/origin/rotate ") {
                    assert!(request.to_ascii_lowercase().contains("idempotency-key:"), "one explicit retry uses one receipt: {request}");
                    assert!(request.ends_with("{}"), "the empty request body: {request}");
                    ("201 Created","application/json",fresh().to_string())
                } else {
                    ("200 OK","application/json","{}".into())
                };
                write!(socket,"HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{response}",response.len()).unwrap();
            }));
        }
        for task in tasks { task.join().unwrap(); }
    });
    let mut rt = Runtime::new(state(&base), crate::view, (1280.0,800.0), Env::new(true,1.0));
    rt.frame(0.0);
    assert_eq!(rt.state.tab_lifecycle.current_id().as_deref(),Some("fake:origin"));
    rt.click_by_role("button","Start fresh session");
    rt.click_by_role("button","Start fresh session");
    assert!(crate::composer_ui::fresh_motion(&rt.state));
    let mut requests = Vec::new();
    for _ in 0..300 {
        rt.update(|s,tx| { crate::poll(s,0.016,tx); });
        rt.frame(0.016);
        requests.extend(requests_rx.try_iter());
        // The stream is asked for on its own thread, so its request can land after the chat has switched.
        if rt.state.session.as_ref().is_some_and(|session| session.chat_id == "fresh") && requests.iter().any(|request| request.starts_with("GET /api/chats/fresh/events ")) { break; }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    requests.extend(requests_rx.try_iter());
    assert_eq!(requests.iter().filter(|request|request.starts_with("POST /api/chats/origin/rotate ")).count(),1,"two presses are only one create POST: {requests:?}");
    assert_eq!(requests.iter().filter(|request|request.starts_with("GET /api/chats/fresh/events ")).count(),1,"exactly one fresh-session SSE: {requests:?}");
    assert_eq!(rt.state.tab_lifecycle.current_id().as_deref(),Some("fake:fresh"));
    assert_eq!(rt.state.tab_lifecycle.state.tabs.len(),2);
    assert!(rt.state.tab_lifecycle.reader("fake:origin").is_some(),"the original reader is retained, never resumed");
    assert_eq!(rt.state.tab_lifecycle.take_draft("fake:origin").as_deref(),Some("Keep the original draft"));
    assert_eq!(rt.state.draft.text,"","a newly opened fresh session starts with its own empty draft");
    assert!(rt.state.session.as_ref().is_some_and(|session| session.value.get("computer").is_none()),"local rotation gets no remote-proxy history");
    server.join().unwrap();
}

#[test]
fn an_answer_after_navigation_cannot_replace_the_session_the_person_chose() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let (release_tx,release_rx) = mpsc::channel();
    let worker = std::thread::spawn(move || {
        let (mut socket,_) = listener.accept().unwrap();
        let _ = read_request(&mut socket);
        release_rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
        let response = fresh().to_string();
        write!(socket,"HTTP/1.1 201 Created\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{response}",response.len()).unwrap();
    });
    let mut rt = Runtime::new(state(&base), crate::view, (1280.0,800.0), Env::new(true,1.0));
    rt.frame(0.0);
    rt.click_by_role("button","Start fresh session");
    rt.update(|s,_| s.adopt_native_session(rotation_ui::recorded("http://127.0.0.1:1","elsewhere",92.0)));
    release_tx.send(()).unwrap();
    for _ in 0..25 {
        rt.update(|s,tx| { crate::poll(s,0.016,tx); });
        rt.frame(0.016);
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    worker.join().unwrap();
    assert_eq!(rt.state.session.as_ref().map(|session|session.chat_id.as_str()),Some("elsewhere"));
    assert!(rt.state.tab_lifecycle.state.tabs.iter().all(|tab| tab.chat_id.as_deref() != Some("fresh")),"no unsolicited tab opens on the late reply");
}

#[test]
fn dismissal_busy_state_and_invalid_fresh_snapshots_never_discard_the_source() {
    for change in ["dismiss","busy","same","missing"] {
        let mut rt = Runtime::new(state("http://127.0.0.1:1"), crate::view, (1280.0,800.0), Env::new(true,1.0));
        rt.frame(0.0);
        let (reply,rx) = mpsc::channel();
        rt.update(|s,_| {
            s.rotation = Some(rotation_ui::Rotation { serial:1,chat_id:"origin".into(),native_id:"fake:origin".into(),rx });
            s.rotation_serial = 1;
            match change {
                "dismiss" => {
                    s.prefs.set_flag(awui_view::rotation::ROTATION_OFF_KEY,true);
                    reply.send(Ok(fresh())).unwrap();
                },
                "busy" => {
                    if let Some(session) = s.session.as_mut() { session.value["status"] = Value::String("running".into()); }
                    s.working = true;
                },
                "same" => reply.send(Ok(serde_json::json!({"snapshot":s.session.as_ref().unwrap().value}))).unwrap(),
                _ => reply.send(Ok(serde_json::json!({"snapshot":{"sessionId":"fake:fresh"}}))).unwrap(),
            }
        });
        rt.update(|s,tx| { crate::poll(s,0.016,tx); });
        assert!(rt.state.rotation.is_none(),"{change}: request completes or is discarded");
        assert_eq!(rt.state.session.as_ref().map(|session|session.chat_id.as_str()),Some("origin"));
        assert_eq!(rt.state.draft.text,"Keep the original draft","{change}: unsent source text survives");
        if matches!(change,"same" | "missing") { assert!(rt.state.rotation_hint().is_some(),"{change}: an invalid reply permits an explicit retry"); }
        else { assert!(rt.state.rotation_hint().is_none()); }
    }
}

#[test]
fn a_natural_idle_chat_offers_nothing_and_a_compacting_chat_waits() {
    for (percent,busy,supported) in [(79.9,false,true),(81.0,true,true),(81.0,false,false)] {
        let mut s = state("http://127.0.0.1:1");
        if let Some(session) = s.session.as_mut() {
            session.value["context"]["percent"] = Value::from(percent);
            if !supported { session.value["capabilities"]["supportsHandoff"] = Value::Bool(false); }
            if busy { session.value["status"] = Value::String("compacting".into()); }
        }
        s.working = busy;
        assert!(s.rotation_hint().is_none(),"{percent}% busy={busy} supported={supported} cannot offer");
    }
}
