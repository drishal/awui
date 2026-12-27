//! Runtime proof for reading a reply aloud in Rune: the answer row's speaker button, the WAV
//! request to the server's voice route, stopping on a second press or a send, and the hidden
//! button where the server cannot speak. The fixture server is a loopback TCP stand-in like the
//! one `appearance_tests` uses; the player is the silent fake, so no audio device is opened.
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rune::Runtime;
use serde_json::json;

use crate::State;

fn wav(rate: u32, frames: usize) -> Vec<u8> {
    let pcm = vec![0u8; frames * 2];
    let mut out = Vec::with_capacity(44 + pcm.len());
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + pcm.len() as u32).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(rate * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(pcm.len() as u32).to_le_bytes());
    out.extend_from_slice(&pcm);
    out
}

struct Fixture {
    base: String,
    bodies: Arc<Mutex<Vec<serde_json::Value>>>,
    stop: Arc<AtomicBool>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl Fixture {
    fn start(audio: Vec<u8>) -> Fixture {
        let listener = TcpListener::bind("127.0.0.1:0").expect("fixture listener");
        let base = format!("http://{}", listener.local_addr().expect("fixture address"));
        listener.set_nonblocking(true).expect("nonblocking listener");
        let bodies = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let (recorded, end) = (bodies.clone(), stop.clone());
        let handle = std::thread::spawn(move || {
            while !end.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((mut socket, _)) => {
                        let _ = socket.set_nonblocking(false);
                        let text = read_request(&mut socket);
                        let body = text.find("\r\n\r\n").map(|at| &text[at + 4..]).unwrap_or("");
                        if let Ok(value) = serde_json::from_str::<serde_json::Value>(body) { recorded.lock().expect("bodies").push(value); }
                        let head = format!("HTTP/1.1 200 OK\r\nContent-Type: audio/wav\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", audio.len());
                        let _ = socket.write_all(head.as_bytes());
                        let _ = socket.write_all(&audio);
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => std::thread::sleep(Duration::from_millis(2)),
                    Err(_) => break,
                }
            }
        });
        Fixture { base, bodies, stop, handle: Some(handle) }
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(handle) = self.handle.take() { let _ = handle.join(); }
    }
}

fn read_request(socket: &mut std::net::TcpStream) -> String {
    socket.set_read_timeout(Some(Duration::from_secs(5))).ok();
    let mut bytes = Vec::new();
    let mut buffer = [0u8; 1024];
    let expected = loop {
        let count = socket.read(&mut buffer).expect("request bytes");
        assert!(count > 0, "request ended early");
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
        let count = socket.read(&mut buffer).expect("request body");
        assert!(count > 0, "body ended early");
        bytes.extend_from_slice(&buffer[..count]);
    }
    String::from_utf8(bytes).expect("request text")
}

fn state(base: &str, speak: bool) -> State { state_with(base, speak, false) }

fn state_with(base: &str, speak: bool, streaming: bool) -> State {
    let snapshot = json!({
        "chatId": "chat-read", "sessionId": "fake:chat-read", "harnessId": "fake", "status": if streaming { "running" } else { "idle" }, "title": "Read aloud",
        "workspace": {"id": "ws", "path": "/workspace/demo", "name": "demo"}, "capabilities": {},
        "items": [
            {"kind": "user", "id": "u1", "text": "Say hello", "at": 1000},
            {"kind": "assistant", "id": "a1", "text": "Hello there.", "thinking": "", "streaming": streaming, "at": 1500}
        ],
        "pending": []
    });
    let folded = crate::fold::fold(&snapshot);
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    s.player.no_stream = true;
    s.ledger.merge(&mut s.turns_drawn, &folded.turns);
    s.turns = folded.turns;
    *s.source = folded.source;
    s.working = folded.working;
    // The fake player runs on the WAV's own duration; no output device is opened.
    s.voice.fake = true;
    s.voice.speak = speak;
    s.base = Some(base.into());
    s.session = Some(crate::session::Session::recorded(base, "chat-read", snapshot));
    crate::TRANSCRIPT_OFFSET_Y.with(|offset| offset.set(0.0));
    crate::FROM_END.with(|end| end.set(0.0));
    s
}


fn mounted(s: State) -> Runtime<State> {
    let mut rt = Runtime::new(s, crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
    rt.poll = Some(crate::poll);
    for _ in 0..20 { rt.frame(1.0 / 60.0); }
    rt
}

fn pump_until(rt: &mut Runtime<State>, mut done: impl FnMut(&State) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !done(&rt.state) {
        assert!(Instant::now() < deadline, "the reading did not settle: notice={:?}", rt.state.voice.reading.as_ref().map(|reading| &reading.turn));
        rt.frame(1.0 / 60.0);
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn pressing_read_aloud_fetches_the_reply_as_wav_and_pressing_again_stops_it() {
    let fixture = Fixture::start(wav(16_000, 16_000));
    let mut rt = mounted(state(&fixture.base, true));
    assert!(rt.elements().iter().any(|e| e.label.as_deref() == Some("Read aloud")), "the finished reply offers Read aloud");
    rt.click_by_role("button", "Read aloud");
    pump_until(&mut rt, |s| s.voice.reading.is_some());
    let deadline = Instant::now() + Duration::from_secs(5);
    while fixture.bodies.lock().expect("bodies").is_empty() {
        assert!(Instant::now() < deadline, "the worker never asked the server to speak");
        rt.frame(1.0 / 60.0);
        std::thread::sleep(Duration::from_millis(2));
    }
    let body = fixture.bodies.lock().expect("bodies")[0].clone();
    assert_eq!(body, json!({"text": "Hello there.", "format": "wav"}), "the first piece is requested as WAV");
    assert_eq!(rt.state.voice.reading.as_ref().map(|reading| reading.turn.as_str()), Some("u1"), "this reply is the reading");
    rt.frame(1.0 / 60.0);
    assert!(rt.elements().iter().any(|e| e.label.as_deref() == Some("Stop reading")), "the button reads Stop reading while it plays");
    rt.click_by_role("button", "Stop reading");
    rt.frame(1.0 / 60.0);
    assert!(rt.state.voice.reading.is_none(), "a second press stops the reading");
    assert!(rt.elements().iter().any(|e| e.label.as_deref() == Some("Read aloud")), "and the button offers Read aloud again");
}

#[test]
fn sending_a_prompt_stops_the_reading() {
    let mut s = state("http://127.0.0.1:1", true);
    let (reading, _pieces) = crate::voice_ui::Reading::staged("u1", Some("chat-read".into()));
    s.voice.reading = Some(reading);
    s.draft = rune::TextEdit::new("next question");
    let mut tx = rune::Tx::default();
    s.send_mode(crate::composer_send::SendMode::Normal, &mut tx);
    assert!(s.voice.reading.is_none(), "a send stops whatever reply was being read");
}

#[test]
fn the_button_is_hidden_when_the_server_cannot_speak_or_the_reply_is_unfinished() {
    let mut rt = mounted(state("http://127.0.0.1:1", false));
    assert!(!rt.elements().iter().any(|e| e.label.as_deref() == Some("Read aloud") || e.label.as_deref() == Some("Stop reading")), "no speak model: no button");
    // A streaming answer folds into a running turn; its actions wait for the last token.
    let rt = mounted(state_with("http://127.0.0.1:1", true, true));
    assert!(!rt.elements().iter().any(|e| e.label.as_deref() == Some("Read aloud")), "a streaming reply has no Read aloud button yet");
}
