//! Runtime proof for the pinned-page dialog (`pinned_page_ui.rs`): the version
//! bar's words and disabled rules, Share showing its one-time URL for copying,
//! Revoke and Unpin — each through the server's real `/api/pages` routes on
//! loopback, asserting the exact requests — and the Team list's pinned rows.
//! Memory prefs and loopback fixtures only; no real server or config is touched.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::mpsc;

use crate::*;

const REN: &str = "0123456789abcdef0123456789abcdef";

fn read_request(socket: &mut std::net::TcpStream) -> String {
    socket.set_read_timeout(Some(std::time::Duration::from_secs(5))).unwrap();
    let mut input = Vec::new();
    let mut chunk = [0u8; 8192];
    let end = loop {
        let count = socket.read(&mut chunk).expect("request bytes");
        assert!(count > 0);
        input.extend_from_slice(&chunk[..count]);
        let Some(split) = input.windows(4).position(|window| window == b"\r\n\r\n").map(|at| at + 4) else { continue };
        let len = String::from_utf8_lossy(&input[..split]).lines().find_map(|line| line.split_once(':').filter(|(name, _)| name.eq_ignore_ascii_case("content-length")).map(|(_, v)| v.trim().parse::<usize>().unwrap())).unwrap_or(0);
        break split + len;
    };
    while input.len() < end { let count = socket.read(&mut chunk).unwrap(); input.extend_from_slice(&chunk[..count]); }
    String::from_utf8(input[..end].to_vec()).unwrap()
}

fn respond(socket: &mut std::net::TcpStream, body: &str) {
    socket.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).unwrap();
}

fn settle(rt: &mut rune::Runtime<State>, what: &str, mut done: impl FnMut(&State) -> bool) {
    for _ in 0..300 {
        rt.update(|s, tx| { crate::poll(s, 0.016, tx); });
        rt.frame(0.016);
        if done(&rt.state) { return; }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    panic!("state never settled ({what}): page={:?} busy={:?} link={:?} error={:?}",
        rt.state.pinned_page.page.as_ref().map(|page| page.title.clone()), rt.state.pinned_page.busy, rt.state.pinned_page.link_url, rt.state.pinned_page.error);
}

fn page_json(guests: &str, expires: i64) -> String {
    format!(r#"{{"owner":{{"kind":"bot","id":"atlas"}},"renderId":"{REN}","title":"Quarterly chart","versions":[{{"id":"{REN}","title":"Quarterly chart","height":480,"at":1,"source":"chat"}},{{"id":"fedcba9876543210fedcba9876543210","title":"Quarterly chart","height":520,"at":2,"source":"routine"}}],"createdAt":1,"updatedAt":2,"guests":{guests}}}"#)
        .replace("EXPIRES", &expires.to_string())
}

fn guest_json(id: &str, claimed: bool) -> String {
    format!(r#"{{"id":"{id}","expiresAt":EXPIRES,"claimed":{claimed}}}"#)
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

fn open_page(rt: &mut rune::Runtime<State>, guests: &str, expires: i64) {
    let value: serde_json::Value = serde_json::from_str(&page_json(guests, expires)).unwrap();
    let page = crate::pinned_page_ui::parse_page(&value).expect("the fixture page parses");
    rt.update(|s, _| crate::pinned_page_ui::open(s, page));
    rt.frame(0.0);
}

fn texts(rt: &rune::Runtime<State>) -> Vec<String> {
    rt.elements().iter().filter_map(|e| e.text.clone()).collect()
}

#[test]
fn the_dialog_words_the_version_bar_and_its_disabled_rules() {
    let expires = crate::wall_ms() as i64 + 82_800_000;
    let mut rt = rune::Runtime::new(chat_state("http://127.0.0.1:4783/"), crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
    open_page(&mut rt, &format!("[{}]", guest_json("pg1", true)), expires);
    let shown = texts(&rt);
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("pinned-page-room")), "the dialog is drawn: {shown:?}");
    assert!(shown.iter().any(|text| text == "Bot page"), "the owner line words the bot: {shown:?}");
    assert!(shown.iter().any(|text| text == "Version 2 of 2 (Routine)"), "the newest version stands first, sourced: {shown:?}");
    assert!(shown.iter().any(|text| text == "Unpin page") && shown.iter().any(|text| text == "Share as guest link"), "the owner actions stand: {shown:?}");
    assert!(shown.iter().any(|text| text.starts_with("Claimed; ")), "the claimed link reads as claimed: {shown:?}");
    // Next is at the newest version: pressing it changes nothing. Previous walks back.
    rt.click("pinned-page-next");
    rt.frame(0.0);
    assert_eq!(rt.state.pinned_page.version, 1, "Next at the newest version is a no-op");
    rt.click("pinned-page-prev");
    rt.frame(0.0);
    assert_eq!(rt.state.pinned_page.version, 0);
    assert!(texts(&rt).iter().any(|text| text == "Version 1 of 2 (Chat)"), "the first version is chat-sourced");
    rt.click("pinned-page-prev");
    rt.frame(0.0);
    assert_eq!(rt.state.pinned_page.version, 0, "Previous at the first version is a no-op");
}

#[test]
fn share_copy_revoke_and_unpin_hit_the_exact_routes() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let expires = crate::wall_ms() as i64 + 82_800_000;
    let pg1 = guest_json("pg1", true);
    let pg2 = guest_json("pg2", false);
    let (seen_tx, seen_rx) = mpsc::channel::<String>();
    let server = std::thread::spawn(move || {
        // (route prefix, answer): share, read back, revoke, read back, unpin.
        let script: Vec<(String, String)> = vec![
            (format!("POST /api/pages/bot/atlas/{REN}/guests"), r#"{"guest":{"id":"pg2"},"url":"/page-guest/tok.en-2"}"#.into()),
            ("GET /api/team-pages/bot/atlas".into(), format!(r#"{{"pages":[{}]}}"#, page_json(&format!("[{pg1},{pg2}]"), expires))),
            (format!("DELETE /api/pages/bot/atlas/{REN}/guests/pg1"), r#"{"ok":true}"#.into()),
            ("GET /api/team-pages/bot/atlas".into(), format!(r#"{{"pages":[{}]}}"#, page_json(&format!("[{pg2}]"), expires))),
            (format!("DELETE /api/pages/bot/atlas/{REN}"), r#"{"ok":true}"#.into()),
        ];
        // The window's poll also reads bootstrap now and then; only the scripted
        // page routes advance the script, the rest get the bootstrap shape.
        let mut step = 0;
        while step < script.len() {
            let (mut socket, _) = listener.accept().unwrap();
            let got = read_request(&mut socket);
            let (route, answer) = &script[step];
            if got.starts_with(&format!("{route} ")) {
                seen_tx.send(got).unwrap();
                respond(&mut socket, answer);
                step += 1;
            } else {
                respond(&mut socket, r#"{"version":"0","build":"test","auth":{"mode":"local","username":null,"remoteEnabled":false},"harnesses":[],"roots":[],"home":"/tmp"}"#);
            }
        }
    });
    let mut rt = rune::Runtime::new(chat_state(&base), crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
    let clipboard = rune::clipboard::memory();
    rt.use_clipboard(&clipboard);
    open_page(&mut rt, &format!("[{}]", guest_json("pg1", true)), expires);

    // Share: the URL comes back absolute and Copy puts it on the clipboard; the
    // page read back gains the new unused link.
    rt.click("pinned-page-share");
    settle(&mut rt, "share", |s| s.pinned_page.link_url.is_some() && s.pinned_page.busy.is_none());
    let url = rt.state.pinned_page.link_url.clone().unwrap();
    assert_eq!(url, format!("{base}/page-guest/tok.en-2"), "the shown URL is absolute, as the web copies it");
    assert_eq!(rt.state.pinned_page.page.as_ref().unwrap().guests.len(), 2, "the read-back gains the new link");
    rt.frame(0.0);
    assert!(texts(&rt).iter().any(|text| text == "Guest link for 24 hours"), "the link's fixed expiry is worded");
    rt.click("pinned-page-copy");
    assert_eq!(clipboard.text().map(|t| t.as_str().to_string()), Some(url), "Copy link lands the URL on the clipboard");

    // Revoke the claimed link; the unused one stays.
    rt.click("pinned-guest-revoke-pg1");
    settle(&mut rt, "revoke", |s| s.pinned_page.busy.is_none() && s.pinned_page.page.as_ref().is_some_and(|page| page.guests.len() == 1 && page.guests[0].id == "pg2"));

    // Unpin closes the dialog (and asks Team to re-read, no-op without a base).
    rt.click("pinned-page-unpin");
    settle(&mut rt, "unpin", |s| s.pinned_page.page.is_none() && s.pinned_page.busy.is_none());
    server.join().unwrap();

    let seen: Vec<String> = seen_rx.try_iter().collect();
    assert_eq!(seen.len(), 5, "share, read back, revoke, read back, unpin: {seen:?}");
    let shared: serde_json::Value = serde_json::from_str(seen[0].split("\r\n\r\n").nth(1).unwrap_or("{}")).unwrap();
    assert_eq!(shared, serde_json::json!({}), "the share body is empty, the expiry is the server's");
}

#[test]
fn team_rows_open_the_page_and_word_versions_and_sharing() {
    let mut state = State::new();
    state.prefs = crate::prefs::Prefs::memory();
    state.team = crate::team_ui::TeamState::sample();
    let mut rt = rune::Runtime::new(state, |s: &State, _cx: &mut rune::Cx<State>| crate::team_ui::sidebar(s), (420.0, 800.0), rune::Env::new(true, 1.0));
    rt.frame(0.0);
    let shown = texts(&rt);
    assert!(shown.iter().any(|text| text == "Quarterly chart"), "the bot's pinned page is listed: {shown:?}");
    assert!(shown.iter().any(|text| text == "1 version shared"), "one version, shared: {shown:?}");
    assert!(shown.iter().any(|text| text == "Launch notes"), "the room's pinned page is listed");
    assert!(shown.iter().any(|text| text == "2 versions"), "two versions, unshared");
    assert!(rt.elements().iter().any(|e| e.label.as_deref() == Some("Open pinned page Quarterly chart")), "the row's name opens the page");
    rt.click(&format!("team-page-{REN}"));
    rt.frame(0.0);
    assert_eq!(rt.state.pinned_page.page.as_ref().map(|page| page.title.as_str()), Some("Quarterly chart"), "the row opens the dialog");
}

#[test]
fn a_pages_read_error_stands_as_an_alert_row() {
    let mut state = State::new();
    state.prefs = crate::prefs::Prefs::memory();
    state.team = crate::team_ui::TeamState::sample();
    state.team.pages = vec![crate::pinned_page_ui::PinnedOwnerPages {
        kind: "bot".into(), id: "atlas".into(),
        result: Err("That page is not pinned here".into()),
    }];
    let mut rt = rune::Runtime::new(state, |s: &State, _cx: &mut rune::Cx<State>| crate::team_ui::sidebar(s), (420.0, 800.0), rune::Env::new(true, 1.0));
    rt.frame(0.0);
    assert!(texts(&rt).iter().any(|text| text == "That page is not pinned here"), "the refusal words itself: {:?}", texts(&rt));
    assert!(!texts(&rt).iter().any(|text| text == "Quarterly chart"), "no page row stands beside the error");
}
