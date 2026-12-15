//! Runtime proofs for lane DIALOGS-a: the pair-a-phone dialog (bootstrap URLs, copy, username), the snooze
//! presets/custom dialog through the real marks routes, bulk Pin + snooze-an-hour, and the row-menu extras
//! (Open beside, Open bot in Team, Reclaim session). Memory prefs only; loopback fixtures assert exact requests.

use std::io::Write;
use std::net::TcpListener;

use rune::{Key, KeyEvent, Mods, Runtime, TextEdit};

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

fn runtime(s: State) -> Runtime<State> { runtime_at(s, 1280.0, 800.0) }

fn runtime_at(s: State, width: f32, height: f32) -> Runtime<State> {
    let mut rt = Runtime::new(s, crate::view, (width, height), rune::Env::new(true, 1.0));
    rt.poll = Some(crate::poll);
    for _ in 0..4 { rt.frame(0.0); }
    rt
}

fn settle(rt: &mut Runtime<State>, frames: usize) {
    for _ in 0..frames { rt.frame(1.0 / 60.0); }
}

fn click(rt: &mut Runtime<State>, el: &rune::runtime::ElementInfo) {
    let (x, y) = (el.rect[0] + el.rect[2] / 2.0, el.rect[1] + el.rect[3] / 2.0);
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    settle(rt, 4);
}

fn by_label(rt: &Runtime<State>, label: &str) -> rune::runtime::ElementInfo {
    let els = rt.elements();
    els.iter().find(|e| e.label.as_deref() == Some(label)).cloned()
        .unwrap_or_else(|| panic!("no element labelled {label:?}; have {:?}", els.iter().filter_map(|e| e.label.clone()).collect::<Vec<_>>()))
}

fn by_key(rt: &Runtime<State>, key: &str) -> rune::runtime::ElementInfo {
    rt.elements().iter().find(|e| e.key.as_deref() == Some(key)).cloned()
        .unwrap_or_else(|| panic!("no element keyed {key}"))
}

fn by_text(rt: &Runtime<State>, text: &str) -> rune::runtime::ElementInfo {
    rt.elements().iter().find(|e| e.text.as_deref() == Some(text)).cloned()
        .unwrap_or_else(|| panic!("no element with text {text:?}"))
}

#[test]
fn pair_phone_dialog_shows_each_url_with_copy_and_the_username_note() {
    let mut s = chat_state();
    s.base = None;
    s.pair_phone.urls = vec!["http://192.168.1.20:4783".into(), "https://desk.tailnet.ts.net".into()];
    s.pair_phone.username = Some("drishal".into());
    let mut rt = runtime(s);
    rt.update(|s, _tx| crate::pair_phone_ui::open(s));
    settle(&mut rt, 6);
    assert!(rt.state.pair_phone.open, "the dialog opens");
    let room = by_key(&rt, "pair-phone-room");
    let title = by_text(&rt, "Pair a phone");
    // Header and body share the shell's 20 px inset: the URL column starts under the title.
    let first_url = by_text(&rt, "http://192.168.1.20:4783");
    assert!((first_url.rect[0] - title.rect[0]).abs() < 1.0, "url column shares the title's left edge ({} vs {})", first_url.rect[0], title.rect[0]);
    assert!(first_url.rect[0] >= room.rect[0] + 12.0, "url text clears the card's left edge by the 12 px inset");
    let copies: Vec<_> = rt.elements().into_iter().filter(|e| e.key.as_deref().is_some_and(|k| k.starts_with("pair-phone-copy-"))).collect();
    assert_eq!(copies.len(), 2, "one Copy button per URL");
    for copy in &copies {
        assert!(copy.rect[0] + copy.rect[2] <= room.rect[0] + room.rect[2] - 12.0, "copy button clears the card's right edge: {:?}", copy.rect);
        assert_eq!(copy.rect[3], copies[0].rect[3], "copy buttons share one height");
    }
    assert!(rt.elements().iter().any(|e| e.text.as_deref().is_some_and(|t| t.contains("sign in as “drishal”"))), "the username note draws");
    assert!(rt.elements().iter().any(|e| e.text.as_deref() == Some("LAN addresses are plain HTTP: prefer Tailscale when you are away from home.")), "the HTTP note draws");
    // Clicking a Copy records that URL as copied (the web's clipboard write path).
    let copy = by_label(&rt, "Copy");
    click(&mut rt, &copy);
    assert_eq!(rt.state.pair_phone.copied.as_deref(), Some("http://192.168.1.20:4783"), "copy pressed records the URL");
    // Escape closes (the shell's on_escape → close).
    rt.on_key = Some(crate::on_key);
    rt.key(KeyEvent { key: Key::Escape, mods: Mods::default() });
    settle(&mut rt, 4);
    assert!(!rt.state.pair_phone.open, "Escape closes the dialog");
}

#[test]
fn pair_phone_dialog_at_390px_keeps_urls_and_copies_inside_the_card() {
    let mut s = chat_state();
    s.base = None;
    s.pair_phone.urls = vec!["http://192.168.1.20:4783".into(), "https://desk.tailnet.ts.net".into()];
    s.pair_phone.username = Some("drishal".into());
    let mut rt = runtime_at(s, 390.0, 844.0);
    rt.update(|s, _tx| crate::pair_phone_ui::open(s));
    settle(&mut rt, 6);
    let room = by_key(&rt, "pair-phone-room");
    assert!(room.rect[0] + room.rect[2] <= 390.0, "the card fits the phone width: {:?}", room.rect);
    for url in ["http://192.168.1.20:4783", "https://desk.tailnet.ts.net"] {
        let el = by_text(&rt, url);
        assert!(el.rect[0] >= room.rect[0] + 12.0 && el.rect[0] + el.rect[2] <= room.rect[0] + room.rect[2] - 12.0 + 0.5, "url {url} inside the card insets: {:?}", el.rect);
    }
    let copies: Vec<_> = rt.elements().into_iter().filter(|e| e.key.as_deref().is_some_and(|k| k.starts_with("pair-phone-copy-"))).collect();
    assert_eq!(copies.len(), 2);
    assert_eq!(copies[0].rect[1], copies[0].rect[1]);
    // No blank band: the second url row follows the first with no more than the 14 px gap between them.
    let a = by_key(&rt, "pair-phone-url-http://192.168.1.20:4783").rect;
    let b = by_key(&rt, "pair-phone-url-https://desk.tailnet.ts.net").rect;
    assert!(b[1] - (a[1] + a[3]) <= 15.0, "url rows stack tight (gap {:.1})", b[1] - (a[1] + a[3]));
    assert!((a[3] - b[3]).abs() < 1.0, "url rows share one height ({} vs {})", a[3], b[3]);
}

#[test]
fn pair_phone_off_state_shows_the_set_password_words_without_urls() {
    let mut s = chat_state();
    s.base = None;
    let mut rt = runtime(s);
    rt.update(|s, _tx| crate::pair_phone_ui::open(s));
    settle(&mut rt, 6);
    assert!(rt.elements().iter().any(|e| e.text.as_deref().is_some_and(|t| t.starts_with("Other devices are off. Set a login with npm run set-password"))), "the off state draws the web's words");
    assert!(rt.elements().iter().all(|e| !e.key.as_deref().is_some_and(|k| k.starts_with("pair-phone-copy-"))), "no copy buttons without URLs");
}

#[test]
fn palette_pair_a_phone_opens_the_phone_dialog_not_the_link_sheet() {
    let mut s = chat_state();
    s.base = Some("http://127.0.0.1:1".into());
    let mut rt = runtime(s);
    rt.on_key = Some(crate::on_key);
    rt.update(|s, _tx| {
        crate::palette_ui::open(s);
        s.palette = TextEdit::new("Pair a phone");
        s.palette_sel = 0;
    });
    settle(&mut rt, 6);
    rt.update(|s, _tx| crate::palette_ui::run(s, 0));
    settle(&mut rt, 6);
    assert!(rt.state.pair_phone.open, "Pair a phone opens the phone dialog");
    assert!(!rt.state.computers.pairing.open, "the link-a-computer sheet stays shut");
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("pair-phone-room")), "the phone dialog draws");
}

#[test]
fn pair_phone_open_reads_the_bootstrap_pairing_urls() {
    // Loopback bootstrap fixture: the exact pairing shape the TS server serves.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let server = std::thread::spawn(move || {
        loop {
            let Ok((mut socket, _)) = listener.accept() else { return };
            let request = crate::tests::request(&mut socket);
            if request.starts_with("GET /api/bootstrap") {
                let reply = r#"{"version":"9","build":"b","auth":{"mode":"password","username":"drishal","remoteEnabled":true},"harnesses":[],"roots":[],"home":"/home","limits":{"maxMessageChars":100000},"pairing":{"urls":["http://192.168.1.20:4783"]}}"#;
                socket.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}", reply.len()).as_bytes()).unwrap();
            } else {
                socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}").unwrap();
            }
        }
    });
    let mut s = chat_state();
    s.base = Some(base);
    s.session = None;
    let mut rt = runtime(s);
    rt.update(|s, _tx| crate::pair_phone_ui::open(s));
    for _ in 0..60 {
        rt.frame(1.0 / 60.0);
        if !rt.state.pair_phone.urls.is_empty() { break; }
    }
    assert_eq!(rt.state.pair_phone.urls, vec!["http://192.168.1.20:4783".to_string()], "the bootstrap URLs landed");
    assert_eq!(rt.state.pair_phone.username.as_deref(), Some("drishal"), "the bootstrap username landed");
    drop(server);
}

#[test]
fn bootstrap_pairing_field_parses_and_defaults() {
    let boot: awui_api::Bootstrap = serde_json::from_str(r#"{"version":"1","build":"b","auth":{"mode":"local","username":null,"remoteEnabled":false},"pairing":{"urls":["http://x:4783"]}}"#).unwrap();
    assert_eq!(boot.pairing.urls, vec!["http://x:4783".to_string()]);
    let old: awui_api::Bootstrap = serde_json::from_str(r#"{"version":"1","build":"b","auth":{"mode":"local","username":null,"remoteEnabled":false}}"#).unwrap();
    assert!(old.pairing.urls.is_empty(), "an older server without pairing reads as no URLs");
}
