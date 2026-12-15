//! Runtime proof for the guest link dialog (`guest_ui.rs`): opening reads the
//! chat's live links, Create makes one and shows its URL for copying, Send and
//! Dismiss release or drop queued guest messages, Revoke drops a link — each
//! through the server's real `/api/guests` routes on loopback, asserting the
//! exact requests. Memory prefs only; no real server or config is touched.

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

fn settle(rt: &mut rune::Runtime<State>, what: &str, mut done: impl FnMut(&State) -> bool) {
    for _ in 0..300 {
        rt.update(|s, tx| { crate::poll(s, 0.016, tx); });
        rt.frame(0.016);
        if done(&rt.state) { return; }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    panic!("state never settled ({what}): links={:?} busy={:?} created={:?} error={:?}",
        rt.state.guest_share.links.as_ref().map(Vec::len), rt.state.guest_share.busy, rt.state.guest_share.created_url, rt.state.guest_share.error);
}

fn chat_state(base: &str) -> State {
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    s.player.no_stream = true;
    s.session = Some(session::Session::recorded(base, "chat-1", serde_json::json!({
        "chatId": "chat-1", "sessionId": "fake:native-1", "harnessId": "fake", "status": "idle", "title": "live",
        "items": [], "pending": [], "capabilities": {}, "config": {},
        "workspace": {"id": "ws", "path": "/workspace/demo", "name": "demo"}
    })));
    s.apply_session();
    s
}

fn link_json(id: &str, claimed: bool, pending: &str, expires: i64) -> String {
    format!(r#"{{"id":"{id}","title":"live","harnessId":"fake","workspaceName":"demo","expiresAt":{expires},"browserSession":"{}","pending":{pending}}}"#,
        if claimed { "bound" } else { "unused" })
}

#[test]
fn guest_dialog_creates_copies_releases_dismisses_and_revokes_through_the_real_routes() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let expires = crate::wall_ms() as i64 + 82_800_000;
    let m1 = format!(r#"{{"id":"m1","text":"First queued question","at":{}}}"#, expires - 1000);
    let m2 = format!(r#"{{"id":"m2","text":"Second queued question","at":{}}}"#, expires - 500);

    let (seen_tx, seen_rx) = mpsc::channel::<String>();
    let server = std::thread::spawn(move || {
        let g1 = |pending: &str| link_json("g1", true, pending, expires);
        let g2 = link_json("g2", false, "[]", expires);
        let mut reads = 0;
        let mut routes = 0;
        loop {
            let (mut socket, _) = listener.accept().unwrap();
            let got = read_request(&mut socket);
            let head = got.lines().next().unwrap_or_default().to_string();
            if head.starts_with("GET /api/guests/fake/native-1") {
                reads += 1;
                routes += 1;
                seen_tx.send(got).unwrap();
                let pending = match reads {
                    1 | 2 => format!("[{m1},{m2}]"),
                    3 => format!("[{m2}]"),
                    _ => "[]".to_string(),
                };
                let body = if reads == 1 || reads >= 5 {
                    format!(r#"{{"guests":[{}]}}"#, g1(&pending))
                } else {
                    format!(r#"{{"guests":[{},{}]}}"#, g1(&pending), g2)
                };
                respond(&mut socket, &body);
            } else if head.starts_with("POST /api/guests/fake/native-1") {
                routes += 1;
                seen_tx.send(got).unwrap();
                respond(&mut socket, r#"{"guest":{"id":"g2"},"url":"/guest/tok.en-1"}"#);
            } else if head.starts_with("POST /api/guests/g1/messages/m1/send") {
                routes += 1;
                seen_tx.send(got).unwrap();
                respond(&mut socket, r#"{"ok":true}"#);
            } else if head.starts_with("POST /api/guests/g1/messages/m2/dismiss") {
                routes += 1;
                seen_tx.send(got).unwrap();
                respond(&mut socket, r#"{"ok":true}"#);
            } else if head.starts_with("DELETE /api/guests/g2") {
                routes += 1;
                seen_tx.send(got).unwrap();
                respond(&mut socket, r#"{"ok":true}"#);
            } else {
                respond(&mut socket, r#"{"version":"0","build":"test","auth":{"mode":"local","username":null,"remoteEnabled":false},"harnesses":[],"roots":[],"home":"/tmp"}"#);
                continue;
            }
            if routes >= 9 { return; }
        }
    });

    let mut rt = rune::Runtime::new(chat_state(&base), crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
    let clipboard = rune::clipboard::memory();
    rt.use_clipboard(&clipboard);
    rt.update(|s, _| crate::guest_ui::open(s));
    settle(&mut rt, "initial links", |s| s.guest_share.links.is_some());
    rt.frame(0.0);
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("guest-link-room")), "the dialog is drawn");
    assert_eq!(rt.state.guest_share.links.as_ref().map(Vec::len), Some(1));
    assert_eq!(rt.state.guest_share.links.as_ref().unwrap()[0].pending.len(), 2, "both queued messages read back");

    // Create: the URL comes back absolute and Copy puts it on the clipboard.
    rt.click("guest-create");
    settle(&mut rt, "create", |s| s.guest_share.created_url.is_some() && s.guest_share.busy.is_none());
    let url = rt.state.guest_share.created_url.clone().unwrap();
    assert_eq!(url, format!("{base}/guest/tok.en-1"), "the shown URL is absolute, as the web copies it");
    rt.frame(0.0);
    rt.click("guest-copy");
    assert_eq!(clipboard.text().map(|t| t.as_str().to_string()), Some(url.clone()), "Copy link lands the URL on the clipboard");

    // Release the first queued message, dismiss the second.
    rt.click("guest-send-g1-m1");
    settle(&mut rt, "send", |s| s.guest_share.busy.is_none() && s.guest_share.links.as_ref().is_some_and(|l| l.iter().all(|g| g.pending.iter().all(|m| m.id != "m1"))));
    rt.click("guest-dismiss-g1-m2");
    settle(&mut rt, "dismiss", |s| s.guest_share.busy.is_none() && s.guest_share.links.as_ref().is_some_and(|l| l.iter().all(|g| g.pending.is_empty())));

    // Revoke the unused link; the claimed one stays.
    rt.click("guest-revoke-g2");
    settle(&mut rt, "revoke", |s| s.guest_share.busy.is_none() && s.guest_share.links.as_ref().is_some_and(|l| l.len() == 1 && l[0].id == "g1"));
    server.join().unwrap();

    let seen: Vec<String> = seen_rx.try_iter().collect();
    assert_eq!(seen.len(), 9, "list, create, list, send, list, dismiss, list, revoke, list: {seen:?}");
    let created: serde_json::Value = serde_json::from_str(seen[1].split("\r\n\r\n").nth(1).unwrap_or("{}")).unwrap();
    assert_eq!(created, serde_json::json!({"workspaceId":"ws"}), "the create body is exactly the workspace id");
    assert!(seen[3].starts_with("POST /api/guests/g1/messages/m1/send "), "release hits the send route: {}", seen[3].lines().next().unwrap_or_default());
    assert!(seen[5].starts_with("POST /api/guests/g1/messages/m2/dismiss "), "dismiss hits its route: {}", seen[5].lines().next().unwrap_or_default());
    assert!(seen[7].starts_with("DELETE /api/guests/g2 "), "revoke hits the link route: {}", seen[7].lines().next().unwrap_or_default());
}

#[test]
fn guest_dialog_at_390px_keeps_every_control_inside_the_card_insets() {
    let mut s = chat_state("http://127.0.0.1:1");
    let expires = crate::wall_ms() + 82_800_000.0;
    s.guest_share.open = true;
    s.guest_share.created_url = Some("http://127.0.0.1:4783/guest/tok.en-1_x".into());
    s.guest_share.links = Some(vec![
        crate::guest_ui::GuestLink { id: "g1".into(), expires_at: expires, claimed: true, pending: vec![crate::guest_ui::GuestMessage { id: "m1".into(), text: "A queued question long enough to wrap onto a second line at phone width".into(), at: expires }] },
    ]);
    let mut rt = rune::Runtime::new(s, crate::view, (390.0, 844.0), rune::Env::new(true, 1.0));
    rt.frame(0.0);
    rt.frame(0.0);
    let els = rt.elements();
    let room = els.iter().find(|e| e.key.as_deref() == Some("guest-link-room")).expect("dialog room");
    assert!(room.rect[0] + room.rect[2] <= 390.0, "the card fits the phone width: {:?}", room.rect);
    let intro = els.iter().find(|e| e.text.as_deref().is_some_and(|t| t.starts_with("Anyone with this link"))).expect("intro text");
    assert!(intro.rect[0] >= room.rect[0] + 12.0, "the body's first line clears the card's left edge: {:?} vs {:?}", intro.rect, room.rect);
    // Header is 56 px plus its hairline: the body starts a full 12 px below it, never flush.
    assert!(intro.rect[1] >= room.rect[1] + 56.0 + 1.0 + 12.0 - 1.0, "the body clears the header divider by its top inset: intro {:?} room {:?}", intro.rect, room.rect);
    for key in ["guest-copy", "guest-create", "guest-done", "guest-revoke-g1", "guest-send-g1-m1", "guest-dismiss-g1-m1"] {
        let el = els.iter().find(|e| e.key.as_deref() == Some(key)).unwrap_or_else(|| panic!("{key} drawn"));
        assert!(el.rect[0] >= room.rect[0] + 12.0 && el.rect[0] + el.rect[2] <= room.rect[0] + room.rect[2] - 12.0 + 0.5, "{key} inside the card insets: {:?}", el.rect);
    }
    let copy_h = els.iter().find(|e| e.key.as_deref() == Some("guest-copy")).unwrap().rect[3];
    let create_h = els.iter().find(|e| e.key.as_deref() == Some("guest-create")).unwrap().rect[3];
    assert_eq!(copy_h, create_h, "neighbouring small controls share one height");
}
