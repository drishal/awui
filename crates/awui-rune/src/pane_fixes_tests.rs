//! Runtime proof for the PANE-FIXES-a slices (gap ledger rows 18, 33, 17): the GitHub check
//! "View" link, the race breakdown chip and Refresh, and the terminal tab strip. Each test drives
//! the real Rune `Runtime` by role/name or key, with memory prefs only; nothing here opens a
//! browser (the headless runtime records URL requests) or touches a live server.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::time::Duration;

use rune::Runtime;

use crate::State;

fn texts(elements: &[rune::ElementInfo]) -> Vec<String> {
    elements.iter().filter_map(|e| e.text.clone()).collect()
}

fn by_key<'a>(elements: &'a [rune::ElementInfo], key: &str) -> &'a rune::ElementInfo {
    elements.iter().find(|e| e.key.as_deref() == Some(key)).unwrap_or_else(|| panic!("{key} is drawn"))
}

#[test]
fn a_linked_check_draws_the_web_view_link_and_opens_its_page() {
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    s.open_github();
    let mut rt = Runtime::new(s, crate::view, (1280.0, 900.0), rune::Env::new(true, 1.0));
    rt.frame(0.0);
    rt.frame(0.0);
    let elements = rt.elements();
    let texts = texts(&elements);
    // The sample's one linked check (the failing e2e run, sorted first) carries the web's word.
    let view = by_key(&elements, "check-view-0");
    assert_eq!(view.text.as_deref(), Some("View"), "{texts:?}");
    assert_eq!(view.role, "button");
    assert_eq!(view.label.as_deref(), Some("View the e2e (shard 3) check"));
    // The unlinked checks draw no View control at all.
    let views: Vec<_> = elements.iter().filter(|e| e.label.as_deref().is_some_and(|l| l.starts_with("View the"))).collect();
    assert_eq!(views.len(), 1, "{texts:?}");
    rt.click_by_role("button", "View the e2e (shard 3) check");
    // Headless, nothing opens: the exact page `gh` reported is the recorded request.
    assert_eq!(rt.take_url_requests(), ["https://github.com/drishal/awui/actions/runs/7"]);
}

/// One loopback read: records the request head, answers the recorded race fixture.
fn race_fixture_server() -> (u16, std::sync::mpsc::Receiver<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        // Serve until the race read arrives; anything a background poll asks first gets an empty object.
        loop {
            let (mut socket, _) = match listener.accept() { Ok(pair) => pair, Err(_) => return };
            socket.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            let mut input = Vec::new();
            let mut chunk = [0u8; 4096];
            let read = loop {
                match socket.read(&mut chunk) {
                    Ok(0) | Err(_) => break false,
                    Ok(n) => {
                        input.extend_from_slice(&chunk[..n]);
                        if input.windows(4).any(|w| w == b"\r\n\r\n") { break true; }
                    }
                }
            };
            if !read { return; }
            let head = String::from_utf8_lossy(&input).into_owned();
            if head.starts_with("GET /api/races/") {
                let _ = tx.send(head);
                let body = include_str!("../../awui-api/tests/fixtures/race.json");
                write!(socket, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
                return;
            }
            write!(socket, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{{}}").unwrap();
        }
    });
    (port, rx)
}

#[test]
fn a_race_member_shows_its_pile_chip_and_refresh_reads_the_race_again() {
    let (port, requests) = race_fixture_server();
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    s.session = Some(crate::session::Session::recorded(&format!("http://127.0.0.1:{port}/"), "chat-a", serde_json::json!({
        "chatId": "chat-a", "sessionId": "fake:chat-a", "harnessId": "fake", "title": "Ship it", "status": "idle", "items": [], "pending": [],
    })));
    s.apply_session();
    // A live window carries its server address on the state (the constructor sets it under --live);
    // the boot settings read and the Active-work reads stay parked, as in settings_rest_tests.
    s.base = Some(format!("http://127.0.0.1:{port}/"));
    s.settings_kicked = true;
    s.work_chat = Some("chat-a".into());
    s.work_at = crate::millis_now();
    s.ctx_open = false;
    s.races.open = true;
    s.races.race = Some(crate::race_ui::sample());
    let mut rt = Runtime::new(s, crate::view, (1280.0, 1000.0), rune::Env::new(true, 1.0));
    rt.frame(0.0);
    rt.frame(0.0);
    let elements = rt.elements();
    let texts = texts(&elements);
    // The sample's first member changed 22 source lines and 22 test lines: the web chip's words.
    let chip = by_key(&elements, "race-breakdown-77777777-7777-4777-8777-777777777777");
    assert_eq!(chip.text.as_deref(), Some("Source 22 · Tests 22"), "{texts:?}");
    // The second member changed only source (the binary-free one file): no chip, as the web draws none.
    assert!(!elements.iter().any(|e| e.key.as_deref() == Some("race-breakdown-88888888-8888-4888-8888-888888888888")), "{texts:?}");
    rt.click_by_role("button", "Refresh");
    // The worker reads the race on the loopback fixture; pump the poll until its reply lands.
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    let mut t = 0.0;
    while rt.state.races.busy && std::time::Instant::now() < deadline {
        t += 1.0 / 60.0;
        rt.update(|s, tx| { crate::poll(s, t, tx); });
        rt.frame(1.0 / 60.0);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(!rt.state.races.busy, "the refresh answered, error={:?}", rt.state.races.error);
    let head = requests.recv_timeout(Duration::from_secs(5)).expect("the refresh reached the fixture");
    assert!(head.starts_with("GET /api/races/66666666-6666-4666-8666-666666666666 HTTP/1.1"), "{head}");
    // The fixture's prompt replaces the sample's: the read, not the sample, is on screen now.
    assert_eq!(rt.state.races.race.as_ref().map(|race| race.prompt.as_str()), Some("edit"));
}
