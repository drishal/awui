//! Runtime and loopback proof for the file-link hover preview: a 450 ms rest shows the card with
//! meta and the first 12 lines, leaving hides it, a second rest reuses the 30 s cache (one request),
//! and pressing the link hides the card and opens the viewer.
use std::io::Write;
use std::net::TcpListener;
use std::time::Duration;

use rune::Runtime;

use crate::{State};

fn reply(socket: &mut std::net::TcpStream, status: &str, mime: &str, bytes: &[u8]) {
    write!(socket, "HTTP/1.1 {status}\r\nContent-Type: {mime}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", bytes.len()).unwrap();
    socket.write_all(bytes).unwrap();
}
fn json_reply(socket: &mut std::net::TcpStream, body: serde_json::Value) {
    reply(socket, "200 OK", "application/json", body.to_string().as_bytes());
}
fn source() -> String { (1..=16).map(|i| format!("// src/net.ts line {i}\n")).collect() }
fn by_key<'a>(elements: &'a [rune::ElementInfo], key: &str) -> &'a rune::ElementInfo {
    elements.iter().find(|e| e.key.as_deref() == Some(key)).unwrap_or_else(|| panic!("{key} is drawn"))
}
fn present(elements: &[rune::ElementInfo], key: &str) -> bool {
    elements.iter().any(|e| !e.exiting && e.key.as_deref() == Some(key))
}

#[test]
fn resting_on_a_read_link_shows_its_preview_once_and_leaving_hides_it() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let (lines_tx, lines_rx) = std::sync::mpsc::channel::<String>();
    let text = source();
    let server = std::thread::spawn(move || {
        let mut matched = 0usize;
        while matched < 2 {
            let (mut socket, _) = listener.accept().unwrap();
            let request = crate::tests::request(&mut socket);
            let line = request.lines().next().unwrap_or_default().to_string();
            if line.starts_with("GET /api/workspaces/ws/file?path=src%2Fnet.ts ") {
                let body = serde_json::json!({ "path": "src/net.ts", "size": text.len(), "text": text, "binary": false, "truncated": false, "lines": 16 });
                json_reply(&mut socket, body);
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
    s.session = Some(awui_view::session::Session::recorded(&base, "file-chat", serde_json::json!({
        "chatId": "file-chat", "harnessId": "fake", "status": "idle", "title": "Files", "items": [], "pending": [], "config": {}, "capabilities": {},
        "workspace": { "id": "ws", "path": "/workspace/demo", "name": "demo" }
    })));
    s.load_record(include_str!("../../../tests/fixtures/chats/showcase.json"));
    for turn in &s.turns {
        if let Some(process) = &turn.process {
            for step in &process.steps {
                if let crate::model::Step::Tool(call) = step {
                    if call.id == "show-5" {
                        s.open.insert(format!("proc-{}", process.id));
                        s.open.insert("call-show-5".to_string());
                    }
                }
            }
        }
    }
    let mut rt = Runtime::new(s, crate::view, (1280.0, 1800.0), rune::Env::new(true, 1.0));
    // The preview's own poll only: the full poll would reapply the fixture session's empty record
    // over the recorded showcase turns. The worker and rest clock are the behaviour under test.
    fn preview_poll(s: &mut State, t: f64, tx: &mut rune::Tx) -> bool {
        s.now = t;
        crate::file_preview_ui::poll(s, tx)
    }
    rt.poll = Some(preview_poll);
    rt.frame(0.0);
    rt.frame(0.0);
    let elements = rt.elements();
    assert!(present(&elements, "file-link-show-5"), "the read link carries its item-unique anchor key; file keys: {:?}", elements.iter().filter_map(|e| e.key.as_deref()).filter(|k| k.contains("file")).collect::<Vec<_>>());
    assert!(!elements.iter().any(|e| e.key.as_deref() == Some("file-link")), "no shared file-link key remains");
    let link = by_key(&elements, "file-link-show-5").rect;

    // Resting starts the 450 ms clock; before it runs out there is no card and no request.
    rt.pointer_move(link[0] + link[2] / 2.0, link[1] + link[3] / 2.0);
    rt.frame(0.0);
    rt.frame(0.44);
    assert!(rt.state.file_preview.shown.is_none(), "no card before the rest completes");
    assert!(!present(&rt.elements(), "file-preview-card"));

    // Past the rest the confined read runs and the card shows meta plus the first 12 lines, below the link.
    let mut shown_at = None;
    for step in 0..3000 {
        rt.frame(0.45 + step as f64 / 60.0);
        std::thread::sleep(Duration::from_millis(1));
        if present(&rt.elements(), "file-preview-card") { shown_at = Some(step); break; }
    }
    let _ = shown_at.expect("the card shows after the rest and the read");
    rt.frame(0.6);
    let elements = rt.elements();
    let card = by_key(&elements, "file-preview-card");
    assert_eq!(card.role, "tooltip");
    assert_eq!(card.label.as_deref(), Some("Preview of src/net.ts"));
    let size = source().len();
    assert_eq!(by_key(&elements, "file-preview-meta").text.as_deref(), Some(format!("16 lines · {} B", size).as_str()));
    assert_eq!(by_key(&elements, "file-preview-line-0").text.as_deref(), Some("// src/net.ts line 1"));
    assert_eq!(by_key(&elements, "file-preview-line-11").text.as_deref(), Some("// src/net.ts line 12"));
    assert!(!present(&elements, "file-preview-line-12"), "only the first 12 lines show");
    let anchor = by_key(&elements, "file-link-show-5").rect;
    assert!(card.rect[1] >= anchor[1] + anchor[3] - 1.0, "the card sits below its anchor: card {:?} anchor {:?}", card.rect, anchor);
    assert!(card.rect[0] >= 7.5 && card.rect[0] + card.rect[2] <= 1272.5, "the card is clamped inside the window: {:?}", card.rect);
    assert_eq!(lines_rx.recv_timeout(Duration::from_secs(2)).unwrap(), "GET /api/workspaces/ws/file?path=src%2Fnet.ts HTTP/1.1");

    // Leaving hides it.
    rt.pointer_move(20.0, 20.0);
    rt.frame(0.7);
    assert!(rt.state.file_preview.shown.is_none(), "leaving the link hides the card");
    assert!(!present(&rt.elements(), "file-preview-card"));

    // Resting again reuses the cache: no second preview request.
    rt.pointer_move(link[0] + link[2] / 2.0, link[1] + link[3] / 2.0);
    rt.frame(0.7);
    for step in 0..600 {
        rt.frame(0.71 + step as f64 / 60.0);
        if present(&rt.elements(), "file-preview-card") { break; }
    }
    assert!(present(&rt.elements(), "file-preview-card"), "the cached card shows on the second rest");
    assert!(lines_rx.try_recv().is_err(), "the second rest made no new request");

    // Pressing the link hides the card and opens the viewer (its own read is the loop's second match).
    rt.click_by_role("button", "Open src/net.ts, lines 1–20");
    rt.frame(1.3);
    assert!(rt.state.file_preview.shown.is_none() && rt.state.file_preview.rest.is_none(), "the press hid the card");
    server.join().expect("exact preview requests checked");
}
