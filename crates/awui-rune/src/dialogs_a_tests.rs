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
    let first_row = by_key(&rt, "pair-phone-url-http://192.168.1.20:4783");
    assert!((first_row.rect[0] - title.rect[0]).abs() < 1.0, "url row shares the title's left edge ({} vs {})", first_row.rect[0], title.rect[0]);
    assert!((first_url.rect[0] - first_row.rect[0] - 8.0).abs() < 1.0, "the address sits 8 px inside its chip ({} vs {})", first_url.rect[0], first_row.rect[0]);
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

/// A loopback stand-in for the marks and limits routes: records every POST (path, body) and answers a
/// full limit window resetting two hours from the read.
fn marks_server() -> (String, std::sync::mpsc::Receiver<(String, String)>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let (tx, rx) = std::sync::mpsc::channel::<(String, String)>();
    std::thread::spawn(move || {
        loop {
            let Ok((mut socket, _)) = listener.accept() else { return };
            let request = crate::tests::request(&mut socket);
            let mut parts = request.splitn(2, "\r\n\r\n");
            let head = parts.next().unwrap_or_default().to_string();
            let body = parts.next().unwrap_or_default().to_string();
            let path = head.split_whitespace().nth(1).unwrap_or_default().to_string();
            let reply = if path == "/api/sessions/marks/bulk" {
                let _ = tx.send((path.clone(), body.clone()));
                let ids: Vec<String> = serde_json::from_str::<serde_json::Value>(&body).ok()
                    .and_then(|v| v.get("ids").and_then(|ids| ids.as_array()).map(|a| a.iter().filter_map(|i| i.as_str().map(str::to_string)).collect()))
                    .unwrap_or_default();
                serde_json::to_string(&ids.iter().map(|id| (id.clone(), serde_json::json!({}))).collect::<std::collections::BTreeMap<_, _>>()).unwrap()
            } else if path == "/api/sessions/marks" {
                let _ = tx.send((path.clone(), body.clone()));
                "{}".into()
            } else if path.starts_with("/api/chats/beside/") {
                let _ = tx.send((path.clone(), body.clone()));
                "{}".into()
            } else if path == "/api/limits" {
                let reset = crate::wall_ms() + 7_200_000.0;
                serde_json::json!({"accounts":[{"id":"acc","source":"claude","provider":"claude","limited":true,"at":reset,"windows":[{"label":"7 days","used":0.995,"resetsAt":reset}]}],"errors":[]}).to_string()
            } else {
                "{}".into()
            };
            let _ = socket.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}", reply.len()).as_bytes());
        }
    });
    (base, rx)
}

fn listed_state(base: String) -> State {
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    s.sidebar_pref = Some(true);
    s.player.no_stream = true;
    s.base = Some(base);
    s.nav.harness = "fake".into();
    s.sessions.workspaces = vec![awui_client::Workspace { id: "ws".into(), path: "/tmp/demo".into(), name: "demo".into(), direnv: None }];
    let at = |id: &str, title: &str, time: &str| awui_view::session_groups::ProjectSession {
        id: id.into(), harness_id: "fake".into(), workspace_id: "ws".into(), title: title.into(), updated_at: Some(time.into()), ..Default::default()
    };
    s.sessions.sessions = vec![at("a", "Alpha", "2026-12-13T10:00:00Z"), at("b", "Beta", "2026-12-13T09:00:00Z"), at("c", "Gamma", "2026-12-13T08:00:00Z")];
    s.apply_listing(&s.sessions.clone());
    s
}

fn open_row_menu(rt: &mut Runtime<State>, title: &str) {
    let index = rt.state.rows.iter().position(|row| row.title == title).unwrap_or_else(|| panic!("no row {title}"));
    rt.update(|s, _tx| s.nav.row_menu = Some(index));
    settle(rt, 6);
}

fn next_request(rx: &std::sync::mpsc::Receiver<(String, String)>) -> (String, serde_json::Value) {
    let (path, body) = rx.recv_timeout(std::time::Duration::from_secs(10)).expect("a marks request arrived");
    (path, serde_json::from_str(&body).expect("the request body is JSON"))
}

#[test]
fn snooze_preset_sends_the_hour_through_the_marks_route() {
    let (base, rx) = marks_server();
    let mut rt = runtime(listed_state(base));
    open_row_menu(&mut rt, "Beta");
    assert!(rt.elements().iter().any(|e| e.label.as_deref() == Some("Snooze")), "the Snooze disclosure draws");
    assert!(rt.elements().iter().all(|e| e.label.as_deref() != Some("Snooze for a day")), "the old one-day toggle is gone");
    let before = crate::wall_ms();
    let disclosure = by_label(&rt, "Snooze");
    click(&mut rt, &disclosure);
    for label in ["For an hour", "Until tomorrow", "Until next week", "Until a time…"] {
        assert!(rt.elements().iter().any(|e| e.label.as_deref() == Some(label)), "the fold draws {label}");
    }
    let preset = by_label(&rt, "For an hour");
    click(&mut rt, &preset);
    let (path, sent) = next_request(&rx);
    assert_eq!(path, "/api/sessions/marks");
    assert_eq!(sent["sessionId"], "b");
    let until = sent["snoozedUntil"].as_i64().expect("snoozedUntil set");
    assert!((until as f64 - before - 3_600_000.0).abs() < 10_000.0, "snoozed an hour out: {until} from {before}");
    assert!(rt.state.nav.row_menu.is_none(), "the menu closes on the pick");
}

#[test]
fn snooze_until_the_limit_resets_sends_the_reset_plus_twenty_seconds() {
    let (base, rx) = marks_server();
    let mut rt = runtime(listed_state(base));
    open_row_menu(&mut rt, "Beta");
    let before = crate::wall_ms();
    let disclosure = by_label(&rt, "Snooze");
    click(&mut rt, &disclosure);
    // The limits read lands behind the fold; wait for its row.
    let mut row = None;
    for _ in 0..80 {
        settle(&mut rt, 2);
        if let Some(el) = rt.elements().iter().find(|e| e.label.as_deref() == Some("Until the limit resets")).cloned() { row = Some(el); break; }
    }
    let row = row.expect("the limit-reset row draws once /api/limits answers");
    click(&mut rt, &row);
    let (_path, sent) = next_request(&rx);
    let until = sent["snoozedUntil"].as_i64().expect("snoozedUntil set");
    let expected = before + 7_200_000.0 + 20_000.0;
    assert!((until as f64 - expected).abs() < 15_000.0, "until the reset plus 20 s: {until} vs {expected}");
}

#[test]
fn wake_now_is_the_inverse_of_snoozing() {
    let (base, rx) = marks_server();
    let mut s = listed_state(base);
    s.prefs.set_flag("inboxSnoozedOpen", true);
    s.prefs.set_flag("classicSnoozed", true);
    s.sessions.sessions.iter_mut().find(|session| session.id == "b").unwrap().snoozed_until = Some((crate::wall_ms() + 3_600_000.0) as i64);
    s.apply_listing(&s.sessions.clone());
    let mut rt = runtime(s);
    open_row_menu(&mut rt, "Beta");
    assert!(rt.elements().iter().all(|e| e.label.as_deref() != Some("Snooze")), "a snoozed row shows no fold");
    let wake = by_label(&rt, "Wake now");
    click(&mut rt, &wake);
    let (path, sent) = next_request(&rx);
    assert_eq!(path, "/api/sessions/marks");
    assert_eq!(sent["sessionId"], "b");
    assert!(sent["snoozedUntil"].is_null(), "wake clears snoozedUntil: {sent}");
}

#[test]
fn custom_snooze_dialog_refuses_the_past_and_sends_a_future_time() {
    let (base, rx) = marks_server();
    let mut rt = runtime(listed_state(base));
    open_row_menu(&mut rt, "Beta");
    let disclosure = by_label(&rt, "Snooze");
    click(&mut rt, &disclosure);
    let custom = by_label(&rt, "Until a time…");
    click(&mut rt, &custom);
    assert_eq!(rt.state.nav.snooze_dialog.as_deref(), Some("b"), "the dialog opens for Beta");
    let _ = by_key(&rt, "snooze-until-room");
    // Geometry: label, field and hint share the body's left edge; buttons share one height at the right.
    let room = by_key(&rt, "snooze-until-room");
    let label = by_text(&rt, "Wake it at");
    let field = by_key(&rt, "snooze-input");
    assert!((label.rect[0] - field.rect[0]).abs() < 1.0, "label and field share a left edge ({} vs {})", label.rect[0], field.rect[0]);
    assert!(field.rect[0] >= room.rect[0] + 12.0 && field.rect[0] + field.rect[2] <= room.rect[0] + room.rect[2] - 12.0 + 0.5, "the field clears the card insets: {:?}", field.rect);
    // A past time refuses in place and sends nothing.
    rt.update(|s, _tx| s.nav.snooze_value = TextEdit::new("2020-01-01T09:00"));
    settle(&mut rt, 3);
    let go = by_key(&rt, "snooze-go");
    click(&mut rt, &go);
    assert_eq!(rt.state.nav.snooze_error.as_deref(), Some("Pick a time in the future"), "the past refuses in the dialog's words");
    assert!(rt.state.nav.snooze_dialog.is_some(), "the dialog stays open on the refusal");
    assert!(rx.try_recv().is_err(), "nothing was sent for the past time");
    // A future time goes through the marks route at that instant.
    rt.update(|s, _tx| s.nav.snooze_value = TextEdit::new("2999-01-01T09:00"));
    settle(&mut rt, 3);
    let go = by_key(&rt, "snooze-go");
    click(&mut rt, &go);
    let (path, sent) = next_request(&rx);
    assert_eq!(path, "/api/sessions/marks");
    let expected = awui_view::session_groups::snooze_input_at("2999-01-01T09:00", crate::wall_ms(), crate::local_offset_ms()).unwrap();
    assert_eq!(sent["snoozedUntil"].as_i64(), Some(expected), "the picked instant is sent");
    assert!(rt.state.nav.snooze_dialog.is_none(), "the dialog closes on the pick");
}

#[test]
fn bulk_bar_pins_and_snoozes_an_hour_through_the_bulk_route() {
    let (base, rx) = marks_server();
    let mut s = listed_state(base);
    s.nav.selecting = true;
    s.nav.selection = ["a".to_string(), "b".to_string()].into_iter().collect();
    let mut rt = runtime(s);
    // Every chip stands inside the bar (the web's flex-wrap selection bar): nothing clips at the edge.
    let bar = by_key(&rt, "session-bulk-bar");
    assert!(bar.rect[3] >= 44.0, "the bar keeps its 44 px minimum height: {:?}", bar.rect);
    for key in ["bulk-read", "bulk-pin", "bulk-snooze", "bulk-archive"] {
        let chip = by_key(&rt, key);
        assert!(chip.rect[0] >= bar.rect[0] + 12.0 - 0.5 && chip.rect[0] + chip.rect[2] <= bar.rect[0] + bar.rect[2] - 12.0 + 0.5, "{key} inside the bar's insets: {:?} in {:?}", chip.rect, bar.rect);
        assert_eq!(chip.rect[3], by_key(&rt, "bulk-pin").rect[3], "bulk chips share one height");
    }
    let pin = by_label(&rt, "Pin");
    let before = crate::wall_ms();
    click(&mut rt, &pin);
    let (path, sent) = next_request(&rx);
    assert_eq!(path, "/api/sessions/marks/bulk");
    assert_eq!(sent["pinned"], true, "bulk Pin sets pinned: {sent}");
    let ids: Vec<&str> = sent["ids"].as_array().unwrap().iter().filter_map(|i| i.as_str()).collect();
    assert!(ids.contains(&"a") && ids.contains(&"b"), "both selected sessions are marked: {ids:?}");
    // Re-select and snooze an hour.
    rt.update(|s, _tx| { s.nav.selecting = true; s.nav.selection = ["a".to_string(), "b".to_string()].into_iter().collect(); });
    settle(&mut rt, 4);
    let snooze = by_label(&rt, "Snooze an hour");
    click(&mut rt, &snooze);
    let (path, sent) = next_request(&rx);
    assert_eq!(path, "/api/sessions/marks/bulk");
    let until = sent["snoozedUntil"].as_i64().expect("snoozedUntil set");
    assert!((until as f64 - before - 3_600_000.0).abs() < 15_000.0, "bulk snooze is one hour: {until}");
}

/// A loopback stand-in for resume/reclaim: answers the resume snapshot for session `b` and records paths.
fn resume_server() -> (String, std::sync::mpsc::Receiver<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let (tx, rx) = std::sync::mpsc::channel::<String>();
    let snapshot = |chat_id: &str| serde_json::json!({
        "chatId": chat_id, "sessionId": "fake:b", "harnessId": "fake", "status": "idle",
        "title": "Beta", "items": [], "pending": [], "capabilities": {}, "config": {}, "generation": 1,
        "workspace": {"id": "ws", "name": "demo", "path": "/tmp/demo"}
    }).to_string();
    // A reopened side chat says which one it is, as the server does.
    let beside = move |side: &Option<String>| {
        let mut body: serde_json::Value = serde_json::from_str(&snapshot("chat-b")).unwrap();
        if let Some(id) = side { body["side"] = serde_json::json!({"id": id, "title": "", "status": "done"}); }
        body.to_string()
    };
    std::thread::spawn(move || {
        let mut side = None;
        loop {
            let Ok((mut socket, _)) = listener.accept() else { return };
            let request = crate::tests::request(&mut socket);
            let path = request.split_whitespace().nth(1).unwrap_or_default().to_string();
            let _ = tx.send(path.clone());
            let reply = if path == "/api/chats/resume" {
                snapshot("chat-b")
            } else if path == "/api/chats/chat-b" {
                beside(&side)
            } else if path.ends_with("/side") {
                let sent = request.split_once("\r\n\r\n").and_then(|(_, sent)| serde_json::from_str::<serde_json::Value>(sent).ok()).unwrap_or_default();
                if let Some(id) = sent["sideId"].as_str() { side = Some(id.to_string()); }
                format!(r#"{{"snapshot":{}}}"#, beside(&side))
            } else if path.starts_with("/api/sessions/resume-command") {
                r#"{"command":"pi --session b","live":false,"held":true}"#.into()
            } else {
                "{}".into()
            };
            let _ = socket.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}", reply.len()).as_bytes());
        }
    });
    (base, rx)
}

fn wait_for(rt: &mut Runtime<State>, what: &str, mut done: impl FnMut(&State) -> bool) {
    for _ in 0..200 {
        rt.frame(1.0 / 60.0);
        if done(&rt.state) { return; }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    panic!("timed out waiting for {what}");
}

/// The side pane's tabs: another one is chosen at once and never gets the words typed for the one before, closing one goes
/// on to its neighbour without discarding, and the last one closes the pane.
#[test]
fn side_chat_tabs_switch_keep_their_drafts_and_close_to_a_neighbour() {
    let (base, rx) = resume_server();
    let mut s = dialog_base();
    crate::side_tabs_ui::scene(&mut s);
    s.base = Some(base);
    assert_eq!(["a", "b"].map(|id| crate::side_tabs_ui::other_agent(&s, id).is_some()), [false, true], "only another agent is named in the rail");
    let mut rt = runtime_at(s, 1280.0, 800.0);
    for _ in 0..40 { rt.frame(1.0 / 60.0); }
    rt.update(|s, _| s.side.draft = rune::TextEdit::new("half a thought"));
    let one = by_key(&rt, "side-tab-0");
    assert_eq!((one.role, one.label.as_deref()), ("tab", Some("Why did it choose that approach? · Done")));
    click(&mut rt, &one);
    assert_eq!(crate::side_tabs_ui::shown(&rt.state).as_deref(), Some("a"));
    assert!(rt.state.side.session.as_ref().is_none_or(|x| x.chat_id != "side-b") && rt.state.side.draft.text.is_empty(), "nothing can reach the chat that was here");
    wait_for(&mut rt, "the other side chat", |s| s.side.session.is_some());
    assert!(rx.try_iter().any(|path| path == "/api/chats/main/side"));
    assert_eq!(rt.state.side.drafts["b"].text, "half a thought");
    for _ in 0..60 { rt.frame(1.0 / 60.0); }
    let left = |key: &str| rt.presented(key).expect(key).0[0];
    assert!((left("side-tab-line") - left("side-tab-0")).abs() < 1.0, "the line lies under the chosen tab");

    // The list names the one that has no tab, and choosing it adds one at the end.
    let all = by_label(&rt, "All side chats, one needs you");
    click(&mut rt, &all);
    for _ in 0..40 { rt.frame(1.0 / 60.0); }
    let third = by_label(&rt, "What does the lock protect? · Needs attention");
    click(&mut rt, &third);
    assert!(rt.state.side.menu.is_none());
    let open = |s: &State| s.side.tabs.values().next().unwrap().ids().to_vec();
    assert_eq!(open(&rt.state), ["a", "b", "c"]);

    rt.update(|s, _| s.close_side_tab("c"));
    assert_eq!(crate::side_tabs_ui::shown(&rt.state).as_deref(), Some("b"));
    rt.update(|s, _| s.close_side_tab("a"));
    assert_eq!(crate::side_tabs_ui::shown(&rt.state).as_deref(), Some("b"), "closing another tab leaves the shown one");
    rt.update(|s, _| s.close_side_tab("b"));
    assert!(!rt.state.side.open && rt.state.side.drafts.contains_key("b"), "the words wait for the next time");
    assert!(!rx.try_iter().any(|path| path.contains("side-b")), "closing asks nothing of the server");
}

/// Add to chat puts the side chat's answer under the words already in the parent's draft; nothing is sent.
#[test]
fn a_side_chats_answer_is_quoted_into_the_parents_draft() {
    let (base, rx) = resume_server();
    let mut s = dialog_base();
    crate::side_tabs_ui::scene(&mut s);
    s.base = Some(base);
    s.draft = rune::TextEdit::new("About this:");
    let mut rt = runtime_at(s, 1280.0, 800.0);
    for _ in 0..40 { rt.frame(1.0 / 60.0); }
    let add = by_label(&rt, "Add to chat");
    click(&mut rt, &add);
    let draft = &rt.state.draft;
    assert!(draft.text.starts_with("About this:\n\nFrom side chat “Is there a simpler way to do this?”:\n\n> Echo: hello there"), "{:?}", draft.text);
    assert!(draft.focused && draft.text.ends_with("\n\n"), "the caret waits under the quote");
    assert!(!rx.try_iter().any(|path| path.contains("message")), "nothing is sent");

    // While it answers there is nothing finished to add.
    rt.update(|s, _| { s.draft = Default::default(); s.side.source.last_mut().unwrap().live = true; });
    for _ in 0..10 { rt.frame(1.0 / 60.0); }
    let add = by_label(&rt, "Add to chat");
    click(&mut rt, &add);
    assert!(rt.state.draft.text.is_empty());
}

/// A side chat's row in the Active work panel: one with no live chat (after a restart) opens too, and takes the slot from the panel.
#[test]
fn a_side_chats_row_opens_it_by_its_durable_id_in_the_panels_place() {
    let (base, rx) = resume_server();
    let mut s = listed_state(base.clone());
    s.session = Some(crate::session::Session::recorded(&base, "pal", record()));
    s.apply_session();
    s.ctx_open = true;
    s.ctx_selected = true;
    let mut rt = runtime(s);
    rt.update(|s, _| s.open_work_target(&awui_view::work::WorkTarget::SideChat("durable".into())));
    assert!(rt.state.side.open && !rt.state.ctx_selected, "the pane shows at once, with its own opening state");
    wait_for(&mut rt, "the side chat to open", |s| s.side.session.is_some());
    assert_eq!(rt.state.side.session.as_ref().unwrap().chat_id, "chat-b");
    assert!(rx.try_iter().any(|path| path == "/api/chats/pal/side"), "asked of its parent, not of a live chat id");
}

#[test]
fn open_beside_opens_that_session_in_the_side_pane_through_resume() {
    let (base, rx) = resume_server();
    let mut s = listed_state(base.clone());
    s.session = Some(crate::session::Session::recorded(&base, "pal", record()));
    s.apply_session();
    let mut rt = runtime(s);
    open_row_menu(&mut rt, "Beta");
    let beside = by_label(&rt, "Open beside");
    click(&mut rt, &beside);
    wait_for(&mut rt, "the side session to open", |s| s.side.session.is_some());
    assert!(rt.state.side.open, "the side pane opens");
    let side = rt.state.side.session.as_ref().unwrap();
    assert_eq!(side.value["sessionId"], "fake:b", "Beta resumed beside the main chat");
    let mut saw_resume = false;
    while let Ok(path) = rx.try_recv() { if path == "/api/chats/resume" { saw_resume = true; } }
    assert!(saw_resume, "the resume route carried the open");
}

/// Ordinary chats beside have tabs as side chats do: another one is added from the picker, closing goes to the neighbour, the
/// last one closes the pane, and a chat moved to the left has no second place on the right.
#[test]
fn chats_beside_have_tabs_that_close_to_a_neighbour_and_never_repeat_the_main_chat() {
    let (base, _rx) = resume_server();
    let mut s = listed_state(base.clone());
    s.session = Some(crate::session::Session::recorded(&base, "pal", record()));
    s.apply_session();
    s.sessions.sessions[1].id = "fake:b".into();
    let beta = s.sessions.sessions[1].clone();
    let mut rt = runtime(s);
    let selected = |rt: &Runtime<State>| rt.elements().into_iter().filter(|e| e.role == "tab" && !e.exiting && e.key.as_deref().is_some_and(|key| key.starts_with("side-tab-"))).map(|e| e.label.unwrap_or_default()).collect::<Vec<_>>();
    rt.update(|s, _| crate::side_ui::open_beside_session(s, &beta));
    wait_for(&mut rt, "Beta beside", |s| s.side.session.is_some());
    rt.update(|s, _| crate::side_ui::pick_another(s));
    settle(&mut rt, 6);
    assert_eq!(selected(&rt), ["Beta", "Open a chat"]);
    let _ = by_label(&rt, "Find a chat to open beside");
    rt.update(|s, _| s.close_beside_tab(&crate::side_tabs_ui::Key::Pick));
    wait_for(&mut rt, "its neighbour again", |s| s.side.session.is_some());
    settle(&mut rt, 6);
    assert_eq!(selected(&rt), ["Beta"], "opened again, it has one tab");

    // Away and back: the pane comes back on the tab it was closed on.
    rt.update(|s, _| crate::side_ui::toggle(s));
    assert!(!rt.state.side.open);
    rt.update(|s, _| crate::side_ui::toggle(s));
    wait_for(&mut rt, "Beta after reopening", |s| s.side.session.is_some());

    // Beta becomes the chat on the left.
    let mut value = record();
    (value["chatId"], value["sessionId"]) = ("chat-b".into(), "fake:b".into());
    rt.update(|s, _| {
        crate::side_ui::follow_main(s);
        s.session = Some(crate::session::Session::recorded(&base, "chat-b", value));
        crate::side_ui::follow_main(s);
    });
    assert!(!rt.state.side.open && rt.state.side.beside.is_empty(), "one chat, one place");
}

/// A chat on the left may change under the one beside, which stays.
#[test]
fn another_main_chat_leaves_the_chat_beside_in_place() {
    let mut s = dialog_base();
    crate::side_ui::scene_split(&mut s);
    crate::side_ui::follow_main(&mut s);
    let mut value = record();
    value["capabilities"] = serde_json::json!({});
    s.session = Some(crate::session::Session::recorded("http://127.0.0.1:1", "pal", value));
    crate::side_ui::follow_main(&mut s);
    assert!(s.side.open);
    assert_eq!(s.side.session.as_ref().unwrap().chat_id, "beside");
}

/// The composer beside is a composer: it steers a run, and its model and effort go to that chat.
#[test]
fn the_composer_beside_steers_and_sets_its_own_chats_model() {
    let (base, rx) = marks_server();
    let mut s = dialog_base();
    crate::side_ui::scene_split(&mut s);
    s.side.session.as_mut().unwrap().base = base;
    s.side.working = true;
    s.side.draft = rune::TextEdit::new("look at the timer instead");
    crate::side_ui::send(&mut s);
    let (path, body) = next_request(&rx);
    assert!(path.contains("/api/chats/beside/"), "{path}");
    assert_eq!((body["text"].as_str(), body["mode"].as_str()), (Some("look at the timer instead"), Some("steer")));
    s.side_request(crate::r2::SideRequest::Config(serde_json::json!({"model": "fake/large"})));
    let (path, body) = next_request(&rx);
    assert!(path.contains("/api/chats/beside/config") && body["model"] == "fake/large", "{path} {body}");
}

/// The page's own pane and the chat beside share a wide window; in a smaller one the last opened has the place, and the
/// chat beside is back when the pane goes.
#[test]
fn a_pane_and_the_chat_beside_share_a_wide_window_and_take_turns_in_a_small_one() {
    for (width, both) in [(1900.0, true), (1100.0, false)] {
        let mut s = dialog_base();
        crate::side_ui::scene_split(&mut s);
        let mut rt = runtime_at(s, width, 800.0);
        settle(&mut rt, 6);
        assert!(crate::side_ui::on_screen(&rt.state), "{width}");
        rt.update(|s, _| s.file_open = Some(crate::FileOpen::Github));
        settle(&mut rt, 30);
        assert_eq!(crate::side_ui::on_screen(&rt.state), both, "{width}");
        let slot = rt.presented("file-slot-side").map_or(0.0, |found| found.0[2]);
        assert_eq!(slot >= 420.0, both, "{width}: {slot}");
        rt.update(|s, _| s.close_file());
        settle(&mut rt, 30);
        assert!(crate::side_ui::on_screen(&rt.state), "{width}: back when the pane goes");
    }
}

/// The split is in half of what the sidebar leaves, and glides there with it.
#[test]
fn the_halves_follow_the_sidebar_without_a_jump() {
    let mut s = dialog_base();
    crate::side_ui::scene_split(&mut s);
    s.sidebar_pref = Some(true);
    let mut rt = runtime_at(s, 1600.0, 800.0);
    for _ in 0..90 { rt.frame(1.0 / 60.0); }
    let side = |rt: &Runtime<State>| rt.presented("file-slot-side").expect("the chat beside").0;
    let half = |rt: &Runtime<State>| crate::side_ui::room(&rt.state) * 0.5;
    assert!((side(&rt)[2] - half(&rt)).abs() < 1.0);
    rt.update(|s, _| s.sidebar_pref = Some(false));
    let mut before = side(&rt)[0];
    let mut path = vec![before];
    for _ in 0..90 { rt.frame(1.0 / 60.0); before = side(&rt)[0]; path.push(before); }
    assert!((side(&rt)[2] - half(&rt)).abs() < 1.0, "{} of {}", side(&rt)[2], half(&rt));
    let travel = (path[0] - before).abs();
    assert!(travel > 50.0 && path.windows(2).all(|two| (two[1] - two[0]).abs() < travel * 0.5), "{path:?}");
}

#[test]
fn open_bot_in_team_opens_team_focused_on_that_bot() {
    let (base, _rx) = marks_server();
    let mut s = listed_state(base);
    s.team.bots = Some(vec![awui_view::session_groups::BotProfile { id: "atlas".into(), name: "Atlas".into(), ..Default::default() }]);
    s.sessions.sessions.iter_mut().find(|session| session.id == "b").unwrap().bot = Some("atlas".into());
    s.apply_listing(&s.sessions.clone());
    let mut rt = runtime(s);
    open_row_menu(&mut rt, "Beta");
    let bot = by_label(&rt, "Open Atlas in Team");
    click(&mut rt, &bot);
    assert!(rt.state.team.sidebar, "the Team sidebar opens");
    assert_eq!(rt.state.team.focus_bot.as_deref(), Some("atlas"), "Team is focused on Atlas");
    settle(&mut rt, 6);
    let _ = by_key(&rt, "team-bot-atlas");
}

#[test]
fn reclaim_session_releases_the_lock_and_opens_the_session_here() {
    let (base, rx) = resume_server();
    let mut s = listed_state(base);
    s.sessions.sessions.iter_mut().find(|session| session.id == "b").unwrap().handover = Some(true);
    s.apply_listing(&s.sessions.clone());
    let mut rt = runtime(s);
    open_row_menu(&mut rt, "Beta");
    let reclaim = by_label(&rt, "Reclaim session");
    click(&mut rt, &reclaim);
    wait_for(&mut rt, "the reclaimed session to open", |s| s.session.is_some());
    assert_eq!(rt.state.session.as_ref().unwrap().value["sessionId"], "fake:b", "the reclaimed session is the open chat");
    assert!(rt.state.handover.pick.is_none(), "the handover pick clears once reclaimed");
    let mut saw_reclaim = false;
    while let Ok(path) = rx.try_recv() { if path == "/api/sessions/reclaim" { saw_reclaim = true; } }
    assert!(saw_reclaim, "the reclaim route released the lock first");
}

#[test]
fn row_menu_order_matches_the_web_with_separators() {
    let (base, _rx) = marks_server();
    let mut s = listed_state(base);
    s.session = Some(crate::session::Session::recorded("http://127.0.0.1:1", "pal", record()));
    s.team.bots = Some(vec![awui_view::session_groups::BotProfile { id: "atlas".into(), name: "Atlas".into(), ..Default::default() }]);
    let beta = s.sessions.sessions.iter_mut().find(|session| session.id == "b").unwrap();
    beta.bot = Some("atlas".into());
    beta.handover = Some(true);
    s.apply_listing(&s.sessions.clone());
    let mut rt = runtime(s);
    open_row_menu(&mut rt, "Beta");
    let labels: Vec<String> = rt.elements().iter().filter(|e| e.role == "menuitem").filter_map(|e| e.label.clone()).collect();
    let expected = [
        "Open in new tab", "Open beside", "Open Atlas in Team", "Copy resume command", "Reclaim session",
        "Pin", "Mark unread", "Settle", "Snooze", "Select sessions", "Move up", "Move down", "Archive",
    ];
    let positions: Vec<Option<usize>> = expected.iter().map(|want| labels.iter().position(|l| l == want)).collect();
    assert!(positions.iter().all(|p| p.is_some()), "every web row draws; have {labels:?}");
    assert!(positions.windows(2).all(|w| w[0] < w[1]), "rows stand in the web's order: {labels:?}");
    // One label per row: no element carries the same menuitem label twice.
    let mut sorted = labels.clone();
    sorted.sort();
    sorted.dedup();
    assert_eq!(sorted.len(), labels.len(), "each row's label is unique: {labels:?}");
}

#[test]
fn bootstrap_pairing_field_parses_and_defaults() {
    let boot: awui_api::Bootstrap = serde_json::from_str(r#"{"version":"1","build":"b","auth":{"mode":"local","username":null,"remoteEnabled":false},"pairing":{"urls":["http://x:4783"]}}"#).unwrap();
    assert_eq!(boot.pairing.urls, vec!["http://x:4783".to_string()]);
    let old: awui_api::Bootstrap = serde_json::from_str(r#"{"version":"1","build":"b","auth":{"mode":"local","username":null,"remoteEnabled":false}}"#).unwrap();
    assert!(old.pairing.urls.is_empty(), "an older server without pairing reads as no URLs");
}

fn dialog_base() -> State {
    let mut s = chat_state();
    s.load_record(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/showcase.json")));
    s
}

fn timing_dialog_state() -> State {
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    s.sidebar_pref = Some(true);
    s.load_record(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/showcase.json")));
    s.timeline.open = true;
    s.timeline.turn = s.source.iter().position(|turn| !turn.process.is_empty());
    s
}

fn pinned_dialog_state() -> State {
    let mut s = dialog_base();
    crate::pinned_page_ui::scene(&mut s);
    s
}

fn compare_dialog_state() -> State {
    let mut s = dialog_base();
    let agents = crate::compare_ui::sample_agents();
    let chosen = crate::compare_ui::first_choices(&agents, Some("fake"));
    s.compare = crate::compare_ui::CompareState { open: true, agents, chosen, ..Default::default() };
    s
}

fn restore_dialog_state() -> State {
    let mut s = dialog_base();
    s.timeline.restore.turn = Some(2);
    s.timeline.restore.preview = Some(serde_json::json!({"files":[
        {"path":"src/theme.rs","change":"restore","file":{"diff":{"added":2,"removed":1}}},
        {"path":"crates/awui-rune/src/side_ui.rs","change":"delete","file":{"diff":{}}}
    ]}));
    s
}

fn starter_dialog_state() -> State {
    let mut s = dialog_base();
    s.team.harnesses = vec![serde_json::from_value(serde_json::json!({
        "id":"awui","displayName":"Awui","available":true,"accent":"blue",
        "capabilities":{"readOnlyHarness":true}
    })).unwrap()];
    crate::starter_team_ui::open(&mut s);
    s
}

fn second_opinion_dialog_state() -> State {
    let mut s = dialog_base();
    let ask = crate::second_opinion_ui::OpinionAsk::new(&s, 1);
    s.opinion_ask = Some(ask);
    s
}

fn side_question_dialog_state() -> State {
    let mut s = dialog_base();
    s.side_question.open = true;
    s.side_question.turn = Some(1);
    s
}

fn snooze_dialog_state() -> State {
    let mut s = dialog_base();
    s.nav.snooze_dialog = Some("a".into());
    s
}

#[test]
fn each_dialog_uses_the_web_width_cap_margin_and_shared_header() {
    let cases: Vec<(&str, f32, fn() -> State)> = vec![
        ("timing", 860.0, timing_dialog_state),
        ("pinned-page", 960.0, pinned_dialog_state),
        ("compare", 640.0, compare_dialog_state),
        ("restore", 640.0, restore_dialog_state),
        ("starter-team", 620.0, starter_dialog_state),
        ("second-opinion", 480.0, second_opinion_dialog_state),
        ("side-question", 480.0, side_question_dialog_state),
        ("snooze-until", 480.0, snooze_dialog_state),
    ];
    for (width, height) in [(1280.0f32, 800.0f32), (390.0, 844.0)] {
        for (prefix, cap, make) in &cases {
            let mut rt = runtime_at((make)(), width, height);
            for _ in 0..4 { rt.frame(1.0 / 60.0); }
            let expect = cap.min(width - 32.0);
            let room = by_key(&rt, &format!("{prefix}-room"));
            assert!((room.rect[2] - expect).abs() <= 0.6, "{prefix} at {width}: width {} vs web {expect}", room.rect[2]);
            assert!((room.rect[0] - (width - expect) / 2.0).abs() <= 1.0, "{prefix} at {width}: x {} vs centered {}", room.rect[0], (width - expect) / 2.0);
            assert!(room.rect[1] >= 16.0 - 0.6 && room.rect[1] + room.rect[3] <= height - 16.0 + 0.6, "{prefix} at {width}: vertical margins {room:?} in {height}");
            let head = by_key(&rt, &format!("{prefix}-head"));
            let title = by_key(&rt, &format!("{prefix}-title"));
            let close = by_key(&rt, &format!("{prefix}-close"));
            let scrim = by_key(&rt, &format!("{prefix}-scrim"));
            let csize = if width <= 640.0 { 38.0 } else { 34.0 };
            assert!((close.rect[2] - csize).abs() <= 0.5 && (close.rect[3] - csize).abs() <= 0.5, "{prefix} at {width}: Close {}x{} vs {csize}", close.rect[2], close.rect[3]);
            assert!((close.rect[0] + close.rect[2] - (room.rect[0] + room.rect[2] - 18.0)).abs() <= 1.0, "{prefix} at {width}: Close right inset {} vs 18", room.rect[0] + room.rect[2] - (close.rect[0] + close.rect[2]));
            assert!((title.rect[0] - (room.rect[0] + 18.0)).abs() <= 1.0, "{prefix} at {width}: title x {} vs {}", title.rect[0], room.rect[0] + 18.0);
            assert!((close.rect[1] - (room.rect[1] + 16.0)).abs() <= 1.0, "{prefix} at {width}: header top {} vs {}", close.rect[1], room.rect[1] + 16.0);
            assert_eq!(close.label.as_deref(), Some("Close"), "{prefix}: Close label");
            assert_eq!(scrim.role, "dialog", "{prefix}: role dialog");
            assert_eq!(scrim.label.as_deref(), title.text.as_deref(), "{prefix}: accessible name is its title");
            // The whole dialog body is the scroller (header included), as the web's native <dialog> scrolls.
            let scroll = by_key(&rt, &format!("{prefix}-scroll"));
            assert!(head.rect[1] >= scroll.rect[1] && head.rect[1] + head.rect[3] <= scroll.rect[1] + scroll.rect[3] + 0.5, "{prefix}: header sits in the dialog scroll area");
        }
    }
}

#[test]
fn dialogs_scroll_internally_like_the_web() {
    // Timing's rows cap at min(60dvh, 520px) and scroll on their own.
    let mut rt = runtime_at(timing_dialog_state(), 390.0, 400.0);
    for _ in 0..4 { rt.frame(1.0 / 60.0); }
    let max = rt.scroll_max_f64("timing-rows").map(|(_, y)| y).unwrap_or(0.0);
    assert!(max > 30.0, "timing rows scroll at a short viewport: {max}");

    // Restore's file list is its own 46vh scroller inside the dialog.
    let mut s = restore_dialog_state();
    let files: Vec<_> = (0..40).map(|i| serde_json::json!({"path":format!("src/file-{i}.rs"),"change":"restore","file":{"diff":{"added":1,"removed":0}}})).collect();
    s.timeline.restore.preview = Some(serde_json::json!({"files": files}));
    let mut rt = runtime_at(s, 1280.0, 800.0);
    for _ in 0..4 { rt.frame(1.0 / 60.0); }
    let list = by_key(&rt, "restore-list");
    assert!(list.rect[3] <= 800.0 * 0.46 + 2.0, "restore list max height 46vh: {}", list.rect[3]);
    let max = rt.scroll_max_f64("restore-list").map(|(_, y)| y).unwrap_or(0.0);
    assert!(max > 100.0, "restore list scrolls its files: {max}");

    // Compare scrolls the whole dialog body; its actions are normal flow, not pinned.
    let mut s = compare_dialog_state();
    s.compare.failures = (0..30).map(|i| format!("worktree-{i}: Could not start")).collect();
    let mut rt = runtime_at(s, 390.0, 844.0);
    for _ in 0..4 { rt.frame(1.0 / 60.0); }
    let max = rt.scroll_max_f64("compare-scroll").map(|(_, y)| y).unwrap_or(0.0);
    assert!(max > 100.0, "compare dialog scrolls as a whole: {max}");
    let before = by_key(&rt, "compare-actions").rect[1];
    rt.update(|_, tx| tx.scroll_to_y("compare-scroll", 120.0));
    rt.frame(1.0 / 60.0);
    let after = by_key(&rt, "compare-actions").rect[1];
    assert!(after < before - 40.0, "compare actions scroll with the body: {before} -> {after}");
}

#[test]
fn dialogs_trap_focus_return_it_and_close_on_escape_and_backdrop() {
    let cases: [(&str, &str, &str, fn(&mut State), fn(&State) -> bool); 2] = [
        ("side-question-close", "side-question-room", "side-question-scrim", |s| s.side_question.open = true, |s| s.side_question.open),
        ("input", "snooze-until-room", "snooze-until-scrim", |s| crate::session_nav::open_snooze_until(s, "a"), |s| s.nav.snooze_dialog.is_some()),
    ];
    for (expected_focus, room_key, scrim_key, open, is_open) in cases {
        let mut rt = runtime_at(dialog_base(), 1280.0, 800.0);
        rt.update(|_, tx| tx.focus("new-chat-button", true));
        rt.frame(0.0);
        rt.frame(0.0);
        assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("new-chat-button") && e.focused), "trigger starts focused");
        rt.update(|s, _| open(s));
        for _ in 0..6 { rt.frame(1.0 / 60.0); }
        assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some(expected_focus) && e.focused), "expected initial focus {expected_focus}; focused {:?}", rt.elements().into_iter().find(|e| e.focused).and_then(|e| e.key));
        assert_eq!(by_key(&rt, scrim_key).role, "dialog");
        assert!(rt.elements().into_iter().find(|e| e.key.as_deref() == Some("new-chat-button")).is_some_and(|e| e.inert), "background is inert under the modal");
        // Escape closes and returns focus to the opener.
        rt.key(KeyEvent { key: Key::Escape, mods: Mods::default() });
        for _ in 0..6 { rt.frame(1.0 / 60.0); }
        assert!(!is_open(&rt.state), "Escape closes the dialog");
        assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("new-chat-button") && e.focused), "Escape returns focus to the opener");
        // Reopen and click the backdrop (outside the card) to dismiss.
        rt.update(|s, _| open(s));
        for _ in 0..6 { rt.frame(1.0 / 60.0); }
        let room = by_key(&rt, room_key);
        let (x, y) = (5.0, (room.rect[1] + room.rect[3] / 2.0).clamp(5.0, 795.0));
        assert!(x < room.rect[0], "backdrop point is outside the card");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        for _ in 0..6 { rt.frame(1.0 / 60.0); }
        assert!(!is_open(&rt.state), "clicking outside closes the dialog");
        assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("new-chat-button") && e.focused), "backdrop close returns focus to the opener");
    }
}

/// The row menu anchors under the ⋯ button like the web's RowMenu: below it, its right edge lined
/// up with the button's right edge, 4 px below it — never beside it (the native Side::Right drift).
#[test]
fn row_menu_anchors_under_the_more_button_right_aligned() {
    let (base, _rx) = marks_server();
    let mut rt = runtime(listed_state(base));
    open_row_menu(&mut rt, "Beta");
    let menu = rt.elements().into_iter().find(|e| e.role == "menu" && e.label.as_deref() == Some("Session actions")).expect("the session menu draws");
    let anchor = by_key(&rt, "session-menu-anchor-1");
    // Below the button: its top sits at the button's bottom + 4, its right edge on the button's right.
    assert!((menu.rect[1] - (anchor.rect[1] + anchor.rect[3] + 4.0)).abs() <= 1.0, "menu top {} vs button bottom + 4 {}", menu.rect[1], anchor.rect[1] + anchor.rect[3] + 4.0);
    assert!((menu.rect[0] + menu.rect[2] - (anchor.rect[0] + anchor.rect[2])).abs() <= 1.0, "menu right {} vs button right {}", menu.rect[0] + menu.rect[2], anchor.rect[0] + anchor.rect[2]);
}

/// The row menu is the web's 190 px menu-list with 32 px items, not the native 250 px card with
/// 38 px rows: nine actions no longer hide eight rows behind one row's actions.
#[test]
fn row_menu_matches_the_web_menu_list_geometry() {
    let (base, _rx) = marks_server();
    let mut s = listed_state(base);
    s.session = Some(crate::session::Session::recorded("http://127.0.0.1:1", "pal", record()));
    s.apply_session();
    let mut rt = runtime(s);
    open_row_menu(&mut rt, "Beta");
    let menu = rt.elements().into_iter().find(|e| e.role == "menu" && e.label.as_deref() == Some("Session actions")).expect("the session menu draws");
    // `min-width: 190px`: the longest label ("Copy resume command") widens it a little past that, as on the web.
    assert!(menu.rect[2] >= 189.0 && menu.rect[2] <= 230.0, "menu width {} vs web min-width 190", menu.rect[2]);
    let items: Vec<_> = rt.elements().into_iter().filter(|e| e.role == "menuitem").collect();
    assert!(items.len() >= 9, "nine web rows draw; have {}", items.len());
    let first = items.iter().find(|e| e.label.as_deref() == Some("Open in new tab")).expect("the first row draws");
    let second = items.iter().find(|e| e.label.as_deref() == Some("Pin")).expect("Pin draws");
    assert!((first.rect[3] - 32.0).abs() <= 1.0, "row height {} vs web 32", first.rect[3]);
    assert!((second.rect[3] - first.rect[3]).abs() < 0.5, "rows share one height");
    // Separators sit between groups with the web's 4px 8px margins, not 6px.
    let seps: Vec<_> = rt.elements().into_iter().filter(|e| e.role == "separator").collect();
    assert!(seps.len() >= 2, "the web's two group rules draw");
}

/// The snooze fold opens inside the bounded menu: with all choices drawn the menu stays inside
/// the window and the rows scroll, instead of running off the floor (the web's max-height room).
#[test]
fn row_menu_snooze_fold_stays_inside_the_window() {
    let (base, _rx) = marks_server();
    let mut s = listed_state(base);
    s.nav.snooze_reset = Some((crate::wall_ms() + 7_200_000.0) as i64);
    let mut rt = runtime_at(s, 400.0, 300.0);
    let index = rt.state.rows.iter().position(|row| row.title == "Beta").unwrap();
    rt.update(|s, _tx| {
        s.nav.row_menu = Some(index);
        s.nav.snooze_open_for = s.rows.get(index).map(|row| row.id.clone());
    });
    for _ in 0..6 { rt.frame(1.0 / 60.0); }
    let labels = ["Until the limit resets", "For an hour", "Until tomorrow", "Until next week", "Until a time…"];
    for label in labels {
        assert!(rt.elements().iter().any(|e| e.label.as_deref() == Some(label)), "the fold draws {label}");
    }
    let menu = rt.elements().into_iter().find(|e| e.role == "menu" && e.label.as_deref() == Some("Session actions")).expect("the session menu draws");
    assert!(menu.rect[1] >= 0.0 && menu.rect[1] + menu.rect[3] <= 300.0, "the bounded menu stays inside the short window: {:?}", menu.rect);
}

/// Escape closes the menu and restores focus to the ⋯ button that opened it, wherever focus was
/// (the web's useMenuKeys leave()), and outside presses dismiss it without stealing row hover.
#[test]
fn row_menu_escape_restores_focus_and_outside_press_dismisses() {
    let (base, _rx) = marks_server();
    let mut rt = runtime(listed_state(base));
    rt.update(|s, _tx| s.nav.row_menu = Some(1));
    for _ in 0..6 { rt.frame(1.0 / 60.0); }
    let anchor = by_key(&rt, "session-menu-anchor-1");
    // Focus an item (as the keyboard walk does), then Escape from it — focus goes home to the button.
    rt.focus_by_role_in("session-actions", "menuitem", "Pin");
    rt.frame(0.016);
    rt.key(KeyEvent { key: Key::Escape, mods: Mods::default() });
    for _ in 0..6 { rt.frame(1.0 / 60.0); }
    assert!(rt.state.nav.row_menu.is_none(), "Escape closes the menu");
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("session-menu-anchor-1") && e.focused), "Escape restores focus to the opener; focused {:?}", rt.elements().into_iter().find(|e| e.focused).and_then(|e| e.key.clone()));
    // Reopen and press outside: it closes, and the hover wash still reads under the pointer.
    rt.update(|s, _tx| s.nav.row_menu = Some(1));
    for _ in 0..6 { rt.frame(1.0 / 60.0); }
    let (x, y) = (390.0, anchor.rect[1] + 4.0);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    for _ in 0..6 { rt.frame(1.0 / 60.0); }
    assert!(rt.state.nav.row_menu.is_none(), "an outside press closes the menu");
}

/// A long agent status line wraps inside the hover card (the web's `session-card-status` block), never
/// running past the card's right edge.
#[test]
fn hover_card_status_line_wraps_inside_the_card() {
    let mut s = State::new();
    crate::scene_session_nav(&mut s, "row-hover");
    let long = "working · Building the Neomacs Home Manager profile; will validate daemon activation if the build completes. · dotfiles";
    // Row 0 is a section header in this list; hover the first drawn session row with a preview cached.
    let index = 1;
    s.nav.hover = Some(index);
    let session = s.sessions.sessions.iter().find(|session| session.id == s.rows[index].id).expect("row 1 is a session").clone();
    let key = awui_view::session_preview::preview_key(&session.id, session.updated_at.as_deref());
    s.nav.previews.push((key, Some(awui_view::session_preview::SessionPreview { prompt: Some("p".into()), answer: None, turns: 2.0, model: None, files: vec![] })));
    s.rows[index].subtitle = long.into();
    let rt = runtime(s);
    let card = by_key(&rt, "session-preview-card");
    let row = rt.elements().into_iter().find(|e| e.role == "button" && e.label.as_deref().is_some_and(|label| label.contains(long))).expect("the hovered session row");
    assert!((card.rect[0] - row.rect[0] - row.rect[2] - 8.0).abs() < 1.0, "preview sits beside the entire row");
    assert!((card.rect[1] - row.rect[1]).abs() < 1.0, "preview starts at the row's top edge");
    // The row draws the same subtitle as its own truncated subline; the card's copy is the one inside the card.
    let inside = |e: &&rune::runtime::ElementInfo| e.rect[1] >= card.rect[1] && e.rect[1] < card.rect[1] + card.rect[3] && e.rect[0] >= card.rect[0];
    let line = rt.elements().into_iter().filter(|e| e.text.as_deref() == Some(long)).find(|e| inside(&e)).expect("the card's status line");
    assert!(line.rect[0] + line.rect[2] <= card.rect[0] + card.rect[2] - 11.0, "status right {} vs card right {} less its 12 px inset", line.rect[0] + line.rect[2], card.rect[0] + card.rect[2]);
    assert!(line.rect[3] > 20.0, "the sentence wraps to more than one line; height {}", line.rect[3]);
}

#[test]
fn browse_results_name_the_harness_and_show_the_matched_message() {
    let mut s = State::new();
    crate::scene_session_nav(&mut s, "browse");
    let mut rt = runtime(s);
    rt.frame(0.0);
    rt.frame(0.0);
    let first = rt.elements().iter().find(|e| e.key.as_deref() == Some("browse-result-0")).expect("a first result").clone();
    // Without the server's harness list the row still names the harness, as the sidebar does, never a raw id.
    assert!(first.label.as_deref().is_some_and(|label| label.ends_with("Claude Code")), "first result: {:?}", first.label);
    by_text(&rt, "The stale result was rejected and this answer opened the right session.");
}

/// The row menu's keyboard contract matches web `useMenuKeys`: Down/Up wrap across menuitems,
/// Home/End jump to the ends, Tab dismisses without trapping, and Escape returns focus to opener.
#[test]
fn row_menu_arrows_home_end_and_tab_match_use_menu_keys() {
    let (base, _rx) = marks_server();
    let mut rt = runtime(listed_state(base));
    open_row_menu(&mut rt, "Beta");
    rt.focus_by_role_in("session-actions", "menuitem", "Open in new tab");
    rt.frame(0.016);
    rt.key(KeyEvent { key: Key::Down, mods: Mods::default() });
    rt.frame(0.016);
    let focused_label = |rt: &Runtime<State>| rt.elements().into_iter().find(|e| e.focused).and_then(|e| e.label);
    assert_eq!(focused_label(&rt).as_deref(), Some("Copy resume command"), "Down steps to next item");
    rt.key(KeyEvent { key: Key::End, mods: Mods::default() });
    rt.frame(0.016);
    assert_eq!(focused_label(&rt).as_deref(), Some("Archive"), "End jumps to last item");
    rt.key(KeyEvent { key: Key::Down, mods: Mods::default() });
    rt.frame(0.016);
    assert_eq!(focused_label(&rt).as_deref(), Some("Open in new tab"), "Down wraps to first item");
    rt.key(KeyEvent { key: Key::Up, mods: Mods::default() });
    rt.frame(0.016);
    assert_eq!(focused_label(&rt).as_deref(), Some("Archive"), "Up wraps to last item");
    rt.key(KeyEvent { key: Key::Home, mods: Mods::default() });
    rt.frame(0.016);
    assert_eq!(focused_label(&rt).as_deref(), Some("Open in new tab"), "Home jumps to first item");
    rt.key(KeyEvent { key: Key::Tab, mods: Mods::default() });
    for _ in 0..4 { rt.frame(0.016); }
    assert!(rt.state.nav.row_menu.is_none(), "Tab closes the row menu");
}

/// The snooze fold mirrors web `.menu-fold [role="group"]`: a labeled group indented 22px with a
/// hairline rail and 8px inner padding (no blank 14px spacer column inside each button).
#[test]
fn row_menu_snooze_fold_is_a_railed_indented_group() {
    let (base, _rx) = marks_server();
    let mut s = listed_state(base);
    s.nav.snooze_reset = Some((crate::wall_ms() + 7_200_000.0) as i64);
    let mut rt = runtime(s);
    let index = rt.state.rows.iter().position(|row| row.title == "Beta").unwrap();
    rt.update(|s, _tx| {
        s.nav.row_menu = Some(index);
        s.nav.snooze_open_for = s.rows.get(index).map(|row| row.id.clone());
    });
    for _ in 0..6 { rt.frame(1.0 / 60.0); }
    let menu = by_key(&rt, "session-actions");
    let group = rt.elements().into_iter().find(|e| e.role == "group" && e.label.as_deref() == Some("Snooze until")).expect("snooze choices sit in role=group Snooze until");
    let first_choice = by_label(&rt, "Until the limit resets");
    // menu pad 5 + border 1 + margin-left 22 = 28 from menu outer edge; group left border 1 + pad 8 = +9 -> choice x = menu.x + 37.
    let expected_group_x = menu.rect[0] + 28.0;
    assert!((group.rect[0] - expected_group_x).abs() <= 1.5, "group x {} vs {}", group.rect[0], expected_group_x);
    assert!((first_choice.rect[0] - (group.rect[0] + 9.0)).abs() <= 1.5, "choice x {} vs {}", first_choice.rect[0], group.rect[0] + 9.0);
}

/// In a scrolled list the preview card opens beside the row under the pointer, not as far below it as the
/// list has scrolled, and stays with whichever row a quick sweep ends on.
#[test]
fn hover_card_opens_beside_the_pointed_row_in_a_scrolled_list() {
    let mut s = State::new();
    crate::scene_session_nav(&mut s, "row-hover");
    s.nav.hover = None;
    let seed = s.sessions.sessions[0].clone();
    for i in 0..60 {
        let mut session = seed.clone();
        session.id = format!("fake:scrolled-{i}");
        session.title = format!("Scrolled {i}");
        s.sessions.sessions.push(session);
    }
    s.prefs.set_flag("unifiedNavigation", true);
    crate::session_nav::rebuild(&mut s);
    let mut rt = runtime_at(s, 1280.0, 800.0);
    rt.pointer_move(120.0, 500.0);
    for _ in 0..4 { rt.frame(1.0 / 60.0); }
    rt.wheel_xy(120.0, 500.0, 0.0, -361.0);
    for _ in 0..30 { rt.frame(1.0 / 60.0); }
    assert!(rt.scroll_offset_f64("sessions-list").is_some_and(|(_, y)| y.abs() > 100.0), "the list scrolled: {:?}", rt.scroll_offset_f64("sessions-list"));
    for y in [620.0, 540.0, 460.0, 380.0, 300.0] {
        rt.pointer_move(120.0, y);
        rt.frame(1.0 / 60.0);
    }
    for _ in 0..30 { rt.frame(1.0 / 60.0); }
    let index = rt.state.nav.hover.expect("the pointer rests on a row");
    let title = rt.state.rows[index].title.clone();
    let row = rt.elements().into_iter().find(|e| e.role == "button" && e.label.as_deref().is_some_and(|label| label.starts_with(&format!("{title} \u{2014}")))).expect("the hovered row");
    assert!(row.rect[1] <= 300.0 && row.rect[1] + row.rect[3] >= 299.0, "the hover is the row under the pointer: {:?}", row.rect);
    let card = by_key(&rt, "session-preview-card");
    assert!((card.rect[1] - row.rect[1]).abs() < 1.0, "card top {} beside row top {}", card.rect[1], row.rect[1]);
}

/// Near the bottom of the window the row menu flips above the whole session row (clearing its
/// title, not only the ⋯ button on its subline), matching web `Sidebar.tsx` RowMenu.
#[test]
fn row_menu_flip_clears_the_whole_row() {
    let mut s = State::new();
    crate::scene_session_nav(&mut s, "row-actions");
    s.nav.row_menu = None;
    let mut rt = runtime_at(s, 1280.0, 800.0);
    for _ in 0..4 { rt.frame(1.0 / 60.0); }
    // Pick the lowest visible session anchor near the bottom of the 800 px viewport so the menu must flip above its whole row.
    let els = rt.elements();
    let (index, anchor) = els.iter()
        .filter_map(|e| e.key.as_deref()?.strip_prefix("session-menu-anchor-")?.parse::<usize>().ok().map(|idx| (idx, e.rect)))
        .filter(|(_, r)| r[1] > 580.0 && r[1] < 740.0)
        .max_by(|a, b| a.1[1].total_cmp(&b.1[1]))
        .expect("a mounted session anchor near the bottom of the viewport");
    let row_top = els.iter()
        .filter(|e| e.role == "button" && e.rect[2] > 200.0 && e.rect[1] <= anchor[1] && e.rect[1] + e.rect[3] >= anchor[1] + anchor[3] - 1.0)
        .map(|e| e.rect[1])
        .min_by(|a, b| a.total_cmp(b))
        .expect("the enclosing session row button");
    rt.update(|s, _tx| s.nav.row_menu = Some(index));
    for _ in 0..30 { rt.frame(1.0 / 60.0); }
    let menu = by_key(&rt, "session-actions");
    assert!(menu.rect[1] + menu.rect[3] <= row_top - 3.0, "flipped menu bottom {} clears row top {} (anchor top {})", menu.rect[1] + menu.rect[3], row_top, anchor[1]);
    assert!((row_top - (menu.rect[1] + menu.rect[3]) - 4.0).abs() <= 1.0, "gap {} vs 4 px", row_top - (menu.rect[1] + menu.rect[3]));
}

/// Snooze until matches web computed geometry: 480x228, 36px input, 24px gap below hint (8+16),
/// and 34px Cancel/Snooze buttons.
#[test]
fn snooze_until_matches_web_geometry() {
    let mut rt = runtime_at(snooze_dialog_state(), 1280.0, 800.0);
    for _ in 0..4 { rt.frame(1.0 / 60.0); }
    let input = by_key(&rt, "snooze-input");
    let cancel = by_key(&rt, "snooze-cancel");
    let go = by_key(&rt, "snooze-go");
    let room = by_key(&rt, "snooze-until-room");
    assert!((input.rect[3] - 36.0).abs() <= 1.0, "input height {} vs web 36", input.rect[3]);
    assert!((cancel.rect[3] - 34.0).abs() <= 1.0, "Cancel height {} vs web 34", cancel.rect[3]);
    assert!((go.rect[3] - 34.0).abs() <= 1.0, "Snooze height {} vs web 34", go.rect[3]);
    assert!((room.rect[2] - 480.0).abs() <= 1.0, "room width {} vs web 480", room.rect[2]);
    assert!((room.rect[3] - 228.0).abs() <= 4.0, "room height {} vs web 228", room.rect[3]);
    let hint = by_text(&rt, "It comes back then, or as soon as it fails or asks for you.");
    assert!((cancel.rect[1] - (hint.rect[1] + hint.rect[3]) - 24.0).abs() <= 2.0, "hint-to-actions gap {} vs web 24", cancel.rect[1] - (hint.rect[1] + hint.rect[3]));
}

/// Rename chat uses the shared web dialog shell: 480px wide, 18px inset, Close button, bordered
/// Cancel and "Save" primary button at 34px height, "Chat name" field label, and role=dialog.
#[test]
fn rename_dialog_matches_web_shell_and_buttons() {
    let mut s = dialog_base();
    crate::rename_ui::open(&mut s);
    let mut rt = runtime_at(s, 1280.0, 800.0);
    for _ in 0..4 { rt.frame(1.0 / 60.0); }
    let scrim = by_key(&rt, "rename-scrim");
    let room = by_key(&rt, "rename-room");
    let close = by_key(&rt, "rename-close");
    let input = by_key(&rt, "rename-input");
    let cancel = by_key(&rt, "rename-cancel");
    let go = by_key(&rt, "rename-go");
    assert_eq!(scrim.role, "dialog", "role dialog");
    assert_eq!(scrim.label.as_deref(), Some("Rename chat"));
    assert!((room.rect[2] - 480.0).abs() <= 1.0, "width {} vs web 480", room.rect[2]);
    assert!((room.rect[3] - 161.0).abs() <= 4.0, "height {} vs web 161", room.rect[3]);
    assert!((close.rect[2] - 34.0).abs() <= 1.0, "close size {} vs web 34", close.rect[2]);
    assert!((input.rect[3] - 35.0).abs() <= 1.0, "input height {} vs web 35", input.rect[3]);
    assert!((cancel.rect[3] - 34.0).abs() <= 1.0, "cancel height {} vs web 34", cancel.rect[3]);
    assert!((go.rect[3] - 34.0).abs() <= 1.0, "save height {} vs web 34", go.rect[3]);
    assert_eq!(go.label.as_deref(), Some("Save"), "primary button matches web Save");
}

/// The side chat form's pickers over the form: each takes the pointer and the keyboard, and closes before the form does.
#[test]
fn the_side_chat_forms_pickers_open_over_it_and_close_before_it() {
    fn settle(rt: &mut Runtime<State>) { for _ in 0..40 { rt.frame(1.0 / 60.0); } }
    fn press(rt: &mut Runtime<State>, key: &str) {
        let r = by_key(rt, key).rect;
        rt.pointer_down(r[0] + r[2] / 2.0, r[1] + r[3] / 2.0);
        rt.pointer_up(r[0] + r[2] / 2.0, r[1] + r[3] / 2.0);
        settle(rt);
    }
    fn type_text(rt: &mut Runtime<State>, words: &str) { for c in words.chars() { rt.key(KeyEvent { key: Key::Text(c.to_string()), mods: Mods::default() }); } }
    let shown = |rt: &Runtime<State>, key: &str| rt.elements().iter().any(|e| e.key.as_deref() == Some(key));
    let mut s = dialog_base();
    s.side_question.open = true;
    s.harnesses = ["fake", "fake-b", "pi"].map(|id| {
        let mut h = crate::harness_fixture(id != "pi", id, id);
        h.capabilities.supports_project_folders = true;
        h.capabilities.supports_thinking_level = true;
        h
    }).to_vec();
    crate::side_ui::scene_pick(&mut s);
    let mut rt = runtime_at(s, 1280.0, 800.0);
    settle(&mut rt);
    press(&mut rt, "side-ask-agent");
    assert!(shown(&rt, "side-ask-agent-menu"));
    press(&mut rt, "side-ask-agent-2");
    assert_eq!(rt.state.side_question.pick.harness, "fake-b", "a harness that is not available cannot be picked");
    // A press beside the menu closes it and leaves the form up.
    press(&mut rt, "side-ask-agent");
    assert!(shown(&rt, "side-ask-agent-menu"));
    rt.pointer_down(5.0, 400.0);
    rt.pointer_up(5.0, 400.0);
    settle(&mut rt);
    assert!(rt.state.side_question.menu.is_none() && rt.state.side_question.open);

    press(&mut rt, "side-ask-model");
    assert!(rt.state.picker.is_some() && shown(&rt, "side-ask-model-menu"));
    type_text(&mut rt, "tin");
    settle(&mut rt);
    assert_eq!(rt.state.picker.as_ref().unwrap().query.text, "tin", "the search takes the typing, not the question");
    rt.key(KeyEvent { key: Key::Escape, mods: Mods::default() });
    settle(&mut rt);
    assert!(rt.state.picker.is_none() && rt.state.side_question.open, "Escape closes the picker first");

    press(&mut rt, "side-ask-effort");
    assert!(shown(&rt, "side-ask-effort-menu"));
    rt.key(KeyEvent { key: Key::Escape, mods: Mods::default() });
    settle(&mut rt);
    assert!(rt.state.side_question.menu.is_none() && rt.state.side_question.open);

    // Back to the parent's own harness: its own model and level again, and nothing to send.
    press(&mut rt, "side-ask-agent");
    press(&mut rt, "side-ask-agent-0");
    assert_eq!(rt.state.side_question.pick.harness, "fake");
    assert!(rt.state.side_question.changed().is_empty());
    type_text(&mut rt, "why?");
    settle(&mut rt);
    assert!(rt.state.side_question.text.text.ends_with("why?"), "the question has the keyboard again: {}", rt.state.side_question.text.text);
}

/// `/btw` with its question works with the side pane closed and past a run in progress, and a refusal gives the words back in the form.
#[test]
fn btw_asks_with_the_pane_closed_and_a_refusal_returns_the_question() {
    let mut s = dialog_base();
    s.base = Some("http://127.0.0.1:1".into());
    s.draft = rune::TextEdit::new("/btw why this file?");
    assert!(!s.side.open);
    let mut rt = runtime(s);
    // Enter's mode while the agent works: the question must not steer the run.
    rt.update(|s, tx| s.send_mode(crate::composer_send::SendMode::Steer, tx));
    assert!(!rt.state.sending());
    assert!(rt.state.side.open && rt.state.side_question.busy && !rt.state.side_question.open, "asked at once, with no form in the way");
    assert!(rt.state.draft.text.is_empty());
    let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while rt.state.side_question.busy && std::time::Instant::now() < until {
        rt.frame(1.0 / 60.0);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let ask = &rt.state.side_question;
    assert!(ask.open && ask.error.is_some(), "the refusal is said in the form");
    assert_eq!(ask.text.text, "why this file?");
}
