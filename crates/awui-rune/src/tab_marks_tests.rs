//! Runtime proofs for the tab strip's live marks (`TabStrip.tsx`): the harness-coloured dot, the
//! working ring, the asking dot and the finished-while-away dot in their one fixed slot; the plain
//! title; and the unread mark's set (a background finish) and clear (activation).

use awui_view::session::Session;
use rune::Runtime;
use serde_json::json;

use crate::State;

fn fixture(native: &str, title: &str, status: &str, pending: serde_json::Value) -> Session {
    Session::recorded("http://127.0.0.1:1", native, json!({
        "chatId": native, "sessionId": native, "harnessId": "fake", "title": title, "status": status,
        "workspace": {"id": "ws", "name": "local", "path": "/tmp/demo"}, "config": {}, "capabilities": {}, "items": [], "pending": pending
    }))
}

fn runtime() -> Runtime<State> {
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    s.sidebar_pref = Some(true);
    s.player.no_stream = true;
    // a: shown, running. b: background, running. c: background, asking (a pending request).
    // d: background, idle, its title Markdown-named. e: background, idle.
    s.adopt_native_session(fixture("fake:a", "Alpha", "running", json!([])));
    s.adopt_native_session(fixture("fake:b", "Beta", "running", json!([])));
    s.adopt_native_session(fixture("fake:c", "Gamma", "running", json!([{"id": "r1", "kind": "confirm"}])));
    s.adopt_native_session(fixture("fake:d", "**Bold** fix `loop`", "idle", json!([])));
    s.adopt_native_session(fixture("fake:e", "Epsilon", "idle", json!([])));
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

fn has_key(rt: &Runtime<State>, key: &str) -> bool {
    rt.elements().iter().any(|e| e.key.as_deref() == Some(key) && !e.exiting)
}

fn rect(rt: &Runtime<State>, key: &str) -> [f32; 4] {
    rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key) && !e.exiting).map(|e| e.rect).unwrap_or_else(|| panic!("missing element {key}"))
}

#[test]
fn each_live_state_wears_its_mark_in_the_one_slot() {
    let mut rt = runtime();
    // d finished while away: its dot takes the close slot, and its ✕ is not drawn.
    rt.update(|s, _tx| {
        let at = s.tab_lifecycle.index_of("fake:d").unwrap();
        s.tab_lifecycle.state.tabs[at].unread = Some(true);
    });
    settle(&mut rt, 4);
    assert!(has_key(&rt, "tab-ring-0"), "the shown running tab wears the working ring");
    assert!(has_key(&rt, "tab-ring-1"), "a background running tab wears the working ring");
    assert!(has_key(&rt, "tab-asking-2"), "a tab waiting on you wears the amber dot");
    assert!(!has_key(&rt, "tab-ring-2"), "asking replaces the ring, never both");
    assert!(has_key(&rt, "tab-dot-4"), "an idle tab wears its harness dot");
    assert!(has_key(&rt, "tab-unread-3"), "the finished-while-away tab wears its accent dot");
    assert!(!has_key(&rt, "tab-close-3"), "the dot stands in the ✕'s place");
    assert!(has_key(&rt, "tab-close-4"), "other tabs keep their ✕");
    // One fixed slot: every mark has the same box, so no title ever moves.
    let slot = rect(&rt, "tab-mark-slot-0");
    for i in 1..5 {
        assert_eq!(rect(&rt, &format!("tab-mark-slot-{i}"))[2..], slot[2..], "slot {i} matches slot 0");
    }
    // The spoken names carry the state word, as the web's aria-label does.
    let label = |rt: &Runtime<State>, key: &str| rt.elements().iter().find(|e| e.key.as_deref() == Some(key)).and_then(|e| e.label.clone()).unwrap_or_default();
    assert_eq!(label(&rt, "tab-1"), "Beta · Working");
    assert_eq!(label(&rt, "tab-2"), "Gamma · Needs you");
    assert_eq!(label(&rt, "tab-3"), "Bold fix loop · Finished while away");
    // The drawn title is the plain one: Markdown markers gone, words kept.
    assert!(rt.elements().iter().any(|e| e.text.as_deref() == Some("Bold fix loop")), "the tab draws plainTitle");
    assert!(!rt.elements().iter().any(|e| e.text.as_deref() == Some("**Bold** fix `loop`")), "no raw Markdown on the tab");
}

#[test]
fn hovering_an_unread_tab_swaps_its_dot_for_the_close() {
    let mut rt = runtime();
    rt.update(|s, _tx| {
        let at = s.tab_lifecycle.index_of("fake:d").unwrap();
        s.tab_lifecycle.state.tabs[at].unread = Some(true);
    });
    settle(&mut rt, 4);
    assert!(has_key(&rt, "tab-unread-3"));
    let r = rect(&rt, "tab-3");
    let (x, y) = (r[0] + r[2] / 2.0, r[1] + r[3] / 2.0);
    rt.pointer_move(x, y);
    settle(&mut rt, 4);
    assert_eq!(rt.state.tab_controls.hover_tab, Some(3), "the pointer is on d");
    assert!(has_key(&rt, "tab-close-3"), "hover swaps the ✕ back in");
    assert!(!has_key(&rt, "tab-unread-3"), "and the dot away");
}

#[test]
fn showing_an_unread_tab_takes_its_mark_off() {
    let mut rt = runtime();
    rt.update(|s, _tx| {
        let at = s.tab_lifecycle.index_of("fake:d").unwrap();
        s.tab_lifecycle.state.tabs[at].unread = Some(true);
    });
    settle(&mut rt, 4);
    assert!(has_key(&rt, "tab-unread-3"));
    let at = rt.state.tab_lifecycle.index_of("fake:d").unwrap();
    rt.update(|s, _tx| s.activate_tab(at));
    settle(&mut rt, 4);
    assert_eq!(rt.state.tab_lifecycle.state.tabs[at].unread, None, "activation clears the mark");
    assert!(!has_key(&rt, "tab-unread-3"), "and its dot goes");
    assert!(has_key(&rt, "tab-close-3"), "the shown tab wears its ✕");
}

#[test]
fn a_background_finish_marks_only_its_tab() {
    let mut owner = crate::tab_state::TabLifecycle::default();
    for native in ["fake:a", "fake:b", "fake:c"] {
        owner.capture(fixture(native, native, "running", json!([])), "");
    }
    owner.select_index(0);
    owner.mark_finished(&["fake:b".to_string()]);
    let unread: Vec<bool> = owner.state.tabs.iter().map(|t| t.unread == Some(true)).collect();
    assert_eq!(unread, [false, true, false], "only b finished while away");
    owner.mark_finished(&["fake:a".to_string(), "fake:missing".to_string()]);
    let unread: Vec<bool> = owner.state.tabs.iter().map(|t| t.unread == Some(true)).collect();
    assert_eq!(unread, [false, true, false], "the shown tab and unknown ids never mark");
    owner.clear_unread(1);
    assert_eq!(owner.state.tabs[1].unread, None, "clearing takes the one mark off");
}
