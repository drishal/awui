//! Runtime proofs for the session-tab keyboard map (`TabStrip.tsx`'s onKey and the web's global
//! tab chords): arrows/Home/End move focus only (wrapping), Enter/Space open, Alt+Shift+arrows
//! reorder with focus staying put, Delete closes (a pinned tab stays), and Ctrl+[/], Ctrl+W and
//! Alt+Shift+T act anywhere.

use awui_view::session::Session;
use rune::{Key, KeyEvent, Mods, Runtime};
use serde_json::json;

use crate::State;

fn fixture(native: &str) -> Session {
    Session::recorded("http://127.0.0.1:1", native, json!({
        "chatId": native, "sessionId": native, "harnessId": "fake", "title": native, "status": "idle",
        "workspace": {"id": "ws", "name": "local", "path": "/tmp/demo"}, "config": {}, "capabilities": {}, "items": [], "pending": []
    }))
}

fn runtime() -> Runtime<State> {
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    s.sidebar_pref = Some(true);
    s.player.no_stream = true;
    for native in ["fake:a", "fake:b", "fake:c"] {
        s.adopt_native_session(fixture(native));
    }
    s.activate_tab(0);
    let mut rt = Runtime::new(s, crate::view, (1680.0, 900.0), rune::Env::new(true, 1.0));
    rt.poll = Some(crate::poll);
    for _ in 0..4 {
        rt.frame(0.0);
    }
    rt
}

fn settle(rt: &mut Runtime<State>, frames: usize) {
    for _ in 0..frames {
        rt.frame(1.0 / 60.0);
    }
}

fn key(rt: &mut Runtime<State>, k: Key) {
    rt.key(KeyEvent { key: k, mods: Mods::default() });
    settle(rt, 3);
}

fn chord(rt: &mut Runtime<State>, k: Key, mods: Mods) {
    rt.key(KeyEvent { key: k, mods });
    settle(rt, 3);
}

fn focused_key(rt: &Runtime<State>) -> Option<String> {
    rt.elements().iter().find(|e| e.focused && !e.exiting).and_then(|e| e.key.clone())
}

fn order(rt: &Runtime<State>) -> Vec<String> {
    rt.state.tab_lifecycle.state.tabs.iter().map(|tab| tab.session_id.clone().unwrap_or_default()).collect()
}

fn shown(rt: &Runtime<State>) -> String {
    crate::tab_state::canonical(rt.state.session.as_ref().expect("a shown session"))
}

#[test]
fn arrows_home_and_end_move_focus_only_and_wrap() {
    let mut rt = runtime();
    rt.focus_by_role("tab", "fake:a");
    settle(&mut rt, 3);
    assert_eq!(focused_key(&rt).as_deref(), Some("tab-0"));
    key(&mut rt, Key::Right);
    assert_eq!(focused_key(&rt).as_deref(), Some("tab-1"), "Right focuses the next tab");
    assert_eq!(shown(&rt), "fake:a", "moving focus opens nothing");
    key(&mut rt, Key::Right);
    assert_eq!(focused_key(&rt).as_deref(), Some("tab-2"));
    key(&mut rt, Key::Right);
    assert_eq!(focused_key(&rt).as_deref(), Some("tab-0"), "Right wraps past the end");
    key(&mut rt, Key::Left);
    assert_eq!(focused_key(&rt).as_deref(), Some("tab-2"), "Left wraps past the start");
    key(&mut rt, Key::Home);
    assert_eq!(focused_key(&rt).as_deref(), Some("tab-0"), "Home focuses the first tab");
    key(&mut rt, Key::End);
    assert_eq!(focused_key(&rt).as_deref(), Some("tab-2"), "End focuses the last tab");
    assert_eq!(shown(&rt), "fake:a", "focus never left a alone");
}

#[test]
fn enter_and_space_open_the_focused_tab() {
    let mut rt = runtime();
    rt.focus_by_role("tab", "fake:c");
    key(&mut rt, Key::Enter);
    assert_eq!(shown(&rt), "fake:c", "Enter opens the focused tab");
    rt.focus_by_role("tab", "fake:b");
    key(&mut rt, Key::Text(" ".to_string()));
    assert_eq!(shown(&rt), "fake:b", "Space opens the focused tab");
}

#[test]
fn alt_shift_arrows_reorder_and_keep_focus_and_the_shown_tab() {
    let mut rt = runtime();
    rt.focus_by_role("tab", "fake:a");
    settle(&mut rt, 3);
    chord(&mut rt, Key::Right, Mods { alt: true, shift: true, ..Default::default() });
    rt.frame(1.0 / 60.0);
    assert_eq!(order(&rt), ["fake:b", "fake:a", "fake:c"], "a moved right inside its group");
    assert_eq!(shown(&rt), "fake:a", "the shown tab stays shown (it is a, now second)");
    assert_eq!(rt.state.active_tab, 1);
    assert_eq!(focused_key(&rt).as_deref(), Some("tab-1"), "focus stays on the moved tab");
    let presented = rt.presented("tab-1").expect("the moved tab is painted").0;
    let final_rect = rt.elements().iter().find(|e| e.key.as_deref() == Some("tab-1")).expect("moved tab layout").rect;
    assert!((presented[0] - final_rect[0]).abs() < 0.01, "a keyboard reorder is already at its new slot: {presented:?} vs {final_rect:?}");
    let saved: Vec<String> = rt.state.prefs.value("tabs")["tabs"].as_array().unwrap().iter().map(|t| t["sessionId"].as_str().unwrap_or_default().to_string()).collect();
    assert_eq!(saved, ["fake:b", "fake:a", "fake:c"], "the keyboard move saves per device");
    chord(&mut rt, Key::Left, Mods { alt: true, shift: true, ..Default::default() });
    assert_eq!(order(&rt), ["fake:a", "fake:b", "fake:c"], "and back left");
    assert_eq!(focused_key(&rt).as_deref(), Some("tab-0"));
}

#[test]
fn delete_closes_the_focused_tab_but_a_pinned_one_stays() {
    let mut rt = runtime();
    rt.focus_by_role("tab", "fake:c");
    key(&mut rt, Key::Delete);
    assert_eq!(order(&rt), ["fake:a", "fake:b"], "Delete closes the focused tab");
    assert_eq!(shown(&rt), "fake:a", "the shown tab is untouched");
    assert_eq!(focused_key(&rt).as_deref(), Some("tab-1"), "focus lands where the closed tab stood");
    // Pinned: Delete does nothing.
    rt.update(|s, _tx| {
        s.tab_lifecycle.pin(0);
        s.sync_tab_projection();
    });
    settle(&mut rt, 3);
    rt.focus_by_role("tab", "fake:a, pinned");
    key(&mut rt, Key::Delete);
    assert_eq!(order(&rt), ["fake:a", "fake:b"], "a pinned tab survives Delete");
    // Backspace is the same key on the web.
    rt.focus_by_role("tab", "fake:b");
    key(&mut rt, Key::Backspace);
    assert_eq!(order(&rt), ["fake:a"], "Backspace closes too");
}

#[test]
fn ctrl_brackets_step_between_tabs_and_stop_at_the_ends() {
    let mut rt = runtime();
    chord(&mut rt, Key::Command(']'), Mods { ctrl: true, ..Default::default() });
    assert_eq!(shown(&rt), "fake:b", "Ctrl+] shows the next tab");
    chord(&mut rt, Key::Command(']'), Mods { ctrl: true, ..Default::default() });
    assert_eq!(shown(&rt), "fake:c");
    chord(&mut rt, Key::Command(']'), Mods { ctrl: true, ..Default::default() });
    assert_eq!(shown(&rt), "fake:c", "at the last tab the step stops");
    chord(&mut rt, Key::Command('['), Mods { ctrl: true, ..Default::default() });
    assert_eq!(shown(&rt), "fake:b", "Ctrl+[ shows the previous tab");
    // The palette rows say the same, and appear only with a step to take.
    assert!(crate::palette_ui::matches(&rt.state, "previous tab").iter().any(|&i| crate::palette_ui::ITEMS[i].label == "Previous tab"));
    assert!(crate::palette_ui::matches(&rt.state, "next tab").iter().any(|&i| crate::palette_ui::ITEMS[i].label == "Next tab"));
}

#[test]
fn ctrl_w_closes_the_shown_tab_and_alt_shift_t_reopens_it() {
    let mut rt = runtime();
    // Nothing closed yet: the chord is silent, not an error toast.
    chord(&mut rt, Key::Text("T".to_string()), Mods { alt: true, shift: true, ..Default::default() });
    assert!(rt.state.toasts.toasts.is_empty(), "with nothing closed, Alt+Shift+T says nothing");
    assert_eq!(order(&rt), ["fake:a", "fake:b", "fake:c"]);
    rt.update(|s, _tx| s.activate_tab(1));
    settle(&mut rt, 3);
    assert_eq!(shown(&rt), "fake:b");
    chord(&mut rt, Key::Command('w'), Mods { ctrl: true, ..Default::default() });
    assert_eq!(order(&rt), ["fake:a", "fake:c"], "Ctrl+W closes the shown tab");
    assert!(rt.state.tab_lifecycle.has_closed_tab(), "and it is reopenable");
    // With no server behind the fixture the reopen itself refuses, but the chord must reach it:
    // the refused reopen toasts its failure (the loopback reopen proof lives in tab_browser).
    rt.update(|s, _tx| {
        s.base = Some("http://127.0.0.1:1".to_string());
        s.sessions.sessions.push(awui_view::session_groups::ProjectSession { id: "fake:b".into(), harness_id: "fake".into(), workspace_id: "ws".into(), ..Default::default() });
    });
    chord(&mut rt, Key::Command('t'), Mods { alt: true, shift: true, ..Default::default() });
    settle(&mut rt, 12);
    assert!(rt.state.toasts.toasts.iter().any(|t| t.text.contains("Could not open")), "Alt+Shift+T reached the reopen: {:?}", rt.state.toasts.toasts.iter().map(|t| &t.text).collect::<Vec<_>>());
}
