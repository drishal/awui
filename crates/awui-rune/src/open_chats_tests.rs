//! Where the open chats are listed: the strip only beside another chat, the sidebar's section, the header's button while
//! the sidebar is folded, and the palette (the web's `open-chats.spec.ts`).
use awui_view::open_chats::OpenChatsPlace;
use awui_view::session::Session;
use rune::{Key, KeyEvent, Mods, Runtime};
use serde_json::json;

use crate::State;

fn fixture(native: &str, title: &str, pending: serde_json::Value) -> Session {
    Session::recorded("http://127.0.0.1:1", native, json!({
        "chatId": native, "sessionId": native, "harnessId": "fake", "title": title, "status": "idle",
        "workspace": {"id": "ws", "name": "demo", "path": "/tmp/demo"}, "config": {}, "capabilities": {}, "items": [], "pending": pending
    }))
}

/// Alpha (shown), Beta (asking) and an unsent chat, listed in the sidebar.
fn listed(width: f32) -> Runtime<State> {
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    s.sidebar_pref = Some(true);
    s.player.no_stream = true;
    crate::open_chats_ui::choose(&mut s, OpenChatsPlace::Sidebar);
    s.adopt_native_session(fixture("fake:a", "Alpha", json!([])));
    s.adopt_native_session(fixture("fake:b", "Beta", json!([{"id": "r1", "kind": "confirm"}])));
    s.show_start();
    s.draft.text = "words that wait".into();
    s.activate_tab(0);
    let mut rt = Runtime::new(s, crate::view, (width, 900.0), rune::Env::new(true, 1.0));
    rt.poll = Some(crate::poll);
    settle(&mut rt, 4);
    rt
}

fn settle(rt: &mut Runtime<State>, frames: usize) { for _ in 0..frames { rt.frame(1.0 / 60.0); } }

fn key(rt: &mut Runtime<State>, key: Key) {
    rt.key(KeyEvent { key, mods: Mods::default() });
    settle(rt, 3);
}

fn has(rt: &Runtime<State>, key: &str) -> bool { rt.elements().iter().any(|e| e.key.as_deref() == Some(key) && !e.exiting) }

fn rect(rt: &Runtime<State>, key: &str) -> [f32; 4] {
    rt.elements().iter().find(|e| e.key.as_deref() == Some(key) && !e.exiting).map(|e| e.rect).unwrap_or_else(|| panic!("{key} is not drawn"))
}

fn row_key(rt: &Runtime<State>, index: usize) -> String { format!("open-chat-{}", rt.state.tab_lifecycle.state.tabs[index].key) }

/// The native session of the chat on screen.
fn shown(rt: &Runtime<State>) -> Option<String> { rt.state.tab_lifecycle.state.tabs[rt.state.tab_lifecycle.active_index()].session_id.clone() }

fn labels(rt: &Runtime<State>) -> Vec<String> { crate::open_chats_ui::rows(&rt.state).into_iter().map(|r| r.label).collect() }

#[test]
fn the_strip_slides_in_beside_a_second_chat_and_away_with_the_last_other_one() {
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    s.player.no_stream = true;
    s.adopt_native_session(fixture("fake:a", "Alpha", json!([])));
    let mut rt = Runtime::new(s, crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
    settle(&mut rt, 4);
    assert!(!has(&rt, "tab-strip-wrap"));
    assert_eq!(rect(&rt, "chat-header")[1], 0.0, "and no room is left for it");
    let samples = |rt: &mut Runtime<State>| (0..40).map(|_| { rt.frame(1.0 / 60.0); rt.presented("chat-header").expect("the header stands").0[1] }).collect::<Vec<_>>();
    rt.update(|s, _| s.adopt_native_session(fixture("fake:b", "Beta", json!([]))));
    let down = samples(&mut rt);
    assert!(has(&rt, "tab-strip-wrap"));
    assert!((down.last().unwrap() - 38.0).abs() < 0.5, "the header makes room: {down:?}");
    assert!(down.iter().filter(|y| **y > 3.0 && **y < 34.0).count() >= 2, "it glides there: {down:?}");
    rt.update(|s, _| s.close_tab(1));
    let up = samples(&mut rt);
    assert!(!has(&rt, "tab-strip-wrap"));
    assert!(up.last().unwrap().abs() < 0.5, "{up:?}");
    assert!(up.iter().filter(|y| **y > 3.0 && **y < 34.0).count() >= 2, "and back: {up:?}");
    rt.update(|s, _| crate::open_chats_ui::choose(s, OpenChatsPlace::Always));
    settle(&mut rt, 4);
    assert!(has(&rt, "tab-strip-wrap"), "Always tabs keeps it from the first chat");
    rt.set_viewport((700.0, 800.0), 1.0);
    settle(&mut rt, 4);
    assert!(!has(&rt, "tab-strip-wrap"), "but not in a narrow window, which has no room for a strip of one");
}

#[test]
fn the_sidebar_lists_every_open_chat_and_the_unsent_one() {
    let mut rt = listed(1400.0);
    assert!(!has(&rt, "tab-strip-wrap"), "the list stands in for the strip");
    assert!(!has(&rt, "open-chats-button"), "and the header does not repeat it");
    assert_eq!(labels(&rt), ["Alpha", "Beta · Needs you", "words that wait · Draft"]);
    let draft = row_key(&rt, 2);
    rt.click(&draft);
    settle(&mut rt, 3);
    assert_eq!(rt.state.draft.text, "words that wait", "picking the unsent chat brings its words");
    let alpha = row_key(&rt, 0);
    rt.click(&alpha);
    settle(&mut rt, 40);
    assert_eq!(shown(&rt).as_deref(), Some("fake:a"));
    let (face, row) = (rt.presented("open-chats-face").expect("the shown row's face").0, rect(&rt, &alpha));
    assert!((face[1] - row[1]).abs() < 0.5 && (face[3] - row[3]).abs() < 0.5, "the face stands under the shown row: {face:?} {row:?}");
}

#[test]
fn delete_puts_a_chat_away_and_the_keyboard_stays_in_the_list() {
    let mut rt = listed(1400.0);
    let (first, beta, draft) = (row_key(&rt, 0), row_key(&rt, 1), row_key(&rt, 2));
    rt.update(move |_, tx| tx.focus(first.clone(), true));
    settle(&mut rt, 3);
    key(&mut rt, Key::Down);
    let focused = |rt: &Runtime<State>| rt.elements().iter().find(|e| e.focused && !e.exiting).and_then(|e| e.key.clone());
    assert_eq!(focused(&rt).as_deref(), Some(beta.as_str()));
    key(&mut rt, Key::Delete);
    assert_eq!(labels(&rt), ["Alpha", "words that wait · Draft"]);
    assert_eq!(focused(&rt).as_deref(), Some(draft.as_str()), "on the row that took its place");
    rt.update(|s, _| s.pin_tab(1));
    settle(&mut rt, 3);
    let pinned = row_key(&rt, 0);
    assert_eq!(shown(&rt).as_deref(), Some("fake:a"), "a pin moves the row, never the chat on screen");
    rt.update(move |_, tx| tx.focus(pinned.clone(), true));
    settle(&mut rt, 3);
    key(&mut rt, Key::Backspace);
    assert_eq!(rt.state.tabs.len(), 2, "a pinned chat stays");
}

#[test]
fn the_section_folds_and_goes_with_the_last_other_chat() {
    let mut rt = listed(1400.0);
    rt.click("open-chats-head");
    settle(&mut rt, 40);
    assert!(!has(&rt, "open-chats-list"));
    assert!((rect(&rt, "open-chats")[3] - crate::sidebar_ui::HEAD_H).abs() < 0.5, "a folded section is its head alone");
    assert!(!rt.state.prefs.flag_or("openChatsOpen", true), "and stays folded");
    let search = rect(&rt, "classic-search")[1];
    rt.update(|s, _| { s.close_tab(2); s.close_tab(1); });
    settle(&mut rt, 40);
    assert!(!has(&rt, "open-chats"));
    assert!((search - rect(&rt, "classic-search")[1] - crate::sidebar_ui::HEAD_H - 8.0).abs() < 0.5, "no gap is left for it");
}

#[test]
fn a_folded_sidebar_leaves_the_list_on_a_header_button() {
    for width in [1400.0, 1000.0, 700.0] {
        let mut rt = listed(width);
        rt.update(|s, tx| { s.sidebar_pref = None; s.drawer_open = false; if width > 820.0 { crate::ui::choose_sidebar(s, true, false, tx); } });
        settle(&mut rt, 40);
        let button = rt.elements().iter().find(|e| e.key.as_deref() == Some("open-chats-button") && !e.exiting).and_then(|e| e.label.clone());
        assert_eq!(button.as_deref(), Some("Open chats, 3, one needs you"), "at {width}");
        rt.click("open-chats-button");
        settle(&mut rt, 40);
        let (menu, at) = (rect(&rt, "tab-overflow-menu"), rect(&rt, "open-chats-button"));
        assert!((menu[1] - at[1] - at[3] - 4.0).abs() < 1.0, "it hangs under its button: {menu:?} {at:?}");
        rt.click_by_role("menuitem", "Beta · Needs you");
        settle(&mut rt, 3);
        assert_eq!(shown(&rt).as_deref(), Some("fake:b"));
        assert!(!has(&rt, "tab-overflow-menu"));
        rt.click("open-chats-button");
        settle(&mut rt, 3);
        key(&mut rt, Key::Escape);
        assert!(!has(&rt, "tab-overflow-menu"), "Escape closes it at {width}");
    }
}

#[test]
fn the_palette_finds_an_unsent_chat_by_its_words() {
    let mut rt = listed(1400.0);
    rt.update(|s, _| { crate::palette_ui::open(s); s.palette = rune::TextEdit::new("that wait"); });
    settle(&mut rt, 3);
    let found = crate::palette_ui::open_matches(&rt.state);
    assert_eq!(found.iter().map(|r| r.title.as_str()).collect::<Vec<_>>(), ["words that wait"]);
    let key = format!("palette-open-{}", found[0].key);
    rt.click(&key);
    settle(&mut rt, 3);
    assert_eq!(rt.state.draft.text, "words that wait");
    rt.update(|s, _| { crate::palette_ui::open(s); s.palette = rune::TextEdit::new(""); });
    assert!(crate::palette_ui::open_matches(&rt.state).is_empty(), "nothing typed lists commands alone");
}

#[test]
fn the_choice_is_kept_for_this_window_and_automatic_stores_nothing() {
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    assert_eq!(crate::open_chats_ui::place(&s), OpenChatsPlace::Auto);
    for place in [OpenChatsPlace::Always, OpenChatsPlace::Sidebar] {
        crate::open_chats_ui::choose(&mut s, place);
        assert_eq!(crate::open_chats_ui::place(&s), place);
    }
    crate::open_chats_ui::choose(&mut s, OpenChatsPlace::Auto);
    assert!(s.prefs.value("openChats").is_null());
}
