//! Runtime proofs for the shared surface fallbacks in P02: Rune has no corner-shape,
//! so dialog/composer/pill silhouettes take the web's un-squircle base radii and clip to
//! the same radius while their focus ring follows the same box.

use rune::{Key, KeyEvent, Mods, Runtime};

use crate::State;

fn rendered(s: State) -> Runtime<State> {
    let mut rt = Runtime::new(s, crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
    for _ in 0..2 { rt.frame(0.0); }
    rt
}

fn radius(rt: &Runtime<State>, key: &str) -> f32 {
    rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key)).unwrap_or_else(|| panic!("{key} is drawn")).radius
}

fn chat_state() -> State {
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    s.player.no_stream = true;
    s.session = Some(crate::session::Session::recorded("http://127.0.0.1:1", "parity", serde_json::json!({
        "chatId": "parity", "sessionId": "fake:parity", "harnessId": "fake", "status": "idle", "title": "hello there",
        "items": [], "pending": [],
        "config": { "permissionModes": [{ "id": "ask", "label": "Ask first", "description": "Asks first", "isDefault": true }] },
        "capabilities": { "supportsPermissionMode": true, "supportsModelSelection": true, "supportsAgentSelection": false, "supportsHandoff": true },
        "workspace": { "id": "ws", "path": "/workspace/demo", "name": "demo" }
    })));
    s.apply_session();
    s.load_record(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/plain.json")));
    s
}

#[test]
fn start_and_chat_composers_take_the_20px_un_squircle_fallback() {
    let mut start = State::new();
    start.prefs = crate::prefs::Prefs::memory();
    crate::start_ui::scene(&mut start);
    let rt = rendered(start);
    assert_eq!(radius(&rt, "composer-card"), 20.0, "start composer falls back to 20 px without corner-shape");
    let start_card = rt.presented_pose("composer-card").expect("start composer pose");
    assert!(start_card.shadows().iter().any(|sh| sh.inset && sh.y == 1.0 && (sh.color.a - 0.07).abs() < 1e-6), "start composer carries the top glass lip");
    assert!(start_card.shadows().iter().any(|sh| sh.inset && sh.x == 1.0 && (sh.color.a - 0.035).abs() < 1e-6), "start composer carries the leading glass lip");

    let rt = rendered(chat_state());
    assert_eq!(radius(&rt, "composer-card"), 20.0, "chat composer falls back to 20 px without corner-shape");
    let chat_card = rt.presented_pose("composer-card").expect("chat composer pose");
    assert!(chat_card.shadows().iter().any(|sh| sh.inset && sh.y == 1.0 && (sh.color.a - 0.07).abs() < 1e-6), "chat composer carries the top glass lip");
    assert_eq!(radius(&rt, "chip-group"), 8.0, "joined composer pill fallback radius is 8 px");
    assert_eq!(radius(&rt, "permission-chip"), 8.0, "permission pill fallback radius is 8 px");
}

#[test]
fn shared_and_custom_dialogs_take_the_14px_un_squircle_fallback_and_keep_focus() {
    // Shared shell through the full-output dialog.
    let mut s = chat_state();
    s.load_record(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/longlog.json")));
    if let Some(process) = &s.turns[0].process { let id = process.id.clone(); s.open.insert(format!("proc-{id}")); }
    s.open.insert("call-fake-long-1".into());
    s.output_full = Some("fake-long-1".into());
    let mut rt = rendered(s);
    assert_eq!(radius(&rt, "output-full-room"), 14.0, "shared shell dialog falls back to 14 px");
    rt.on_key = Some(crate::on_key);
    rt.click("output-full-close");
    for _ in 0..4 { rt.frame(1.0 / 60.0); }
    assert!(rt.state.output_full.is_none(), "the 14 px dialog closes by its Close control");

    // Custom settings dialog and shortcuts dialog too.
    let mut s = chat_state();
    s.settings.open = true;
    s.settings.draft = Some(crate::settings_ui::sample_draft());
    let rt = rendered(s);
    assert_eq!(radius(&rt, "settings-room"), 14.0, "settings dialog falls back to 14 px");
    let mut s = chat_state();
    crate::shortcuts_ui::open(&mut s);
    let rt = rendered(s);
    assert_eq!(radius(&rt, "shortcuts-room"), 14.0, "shortcuts dialog falls back to 14 px");
}

#[test]
fn menus_take_the_12px_un_squircle_fallback() {
    let mut s = chat_state();
    s.more_open = true;
    let rt = rendered(s);
    assert_eq!(radius(&rt, "more-menu"), 12.0, "header menu falls back to 12 px");
}
