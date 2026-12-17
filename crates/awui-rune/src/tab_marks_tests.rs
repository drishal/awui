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
fn context_and_aux_clicks_pin_and_close_their_tab_without_starting_a_drag() {
    let mut rt = runtime();
    let row = rect(&rt, "tab-1");
    let (x, y) = (row[0] + row[2] / 2.0, row[1] + row[3] / 2.0);
    rt.pointer_move(x, y);
    rt.button_down(x, y, rune::PointerButton::Secondary);
    rt.button_up(x, y, rune::PointerButton::Secondary);
    settle(&mut rt, 2);
    assert!(has_key(&rt, "tab-actions-menu"), "right-click opens the native tab menu");
    assert!(rt.state.tab_controls.action.is_some());
    rt.click_by_role("menuitem", "Close tab");
    settle(&mut rt, 3);
    assert_eq!(crate::tab_state::canonical(rt.state.session.as_ref().unwrap()), "fake:a", "closing a background tab keeps the foreground session");
    // Shift+F10 uses the same secondary action from the keyboard, without a pointer target.
    rt.update(|_, tx| tx.focus("tab-1", true));
    rt.key(rune::KeyEvent { key: rune::Key::Function(10), mods: rune::Mods { shift: true, ..Default::default() } });
    settle(&mut rt, 2);
    assert!(has_key(&rt, "tab-actions-menu"), "Shift+F10 opens the same menu");
    rt.update(|s, _tx| s.tab_controls.action = None);
    rt.pointer_move(0.0, 500.0);
    // Close the still-open context menu, since it intercepts the next native gesture.
    rt.key(rune::KeyEvent { key: rune::Key::Escape, mods: Default::default() });
    settle(&mut rt, 4);
    rt.update(|s, _tx| s.tab_controls.overflow = false);
    let row = rect(&rt, "tab-1");
    let (x, y) = (row[0] + row[2] / 2.0, row[1] + row[3] / 2.0);
    rt.pointer_move(x, y);
    rt.button_down(x, y, rune::PointerButton::Middle);
    rt.button_up(x, y, rune::PointerButton::Middle);
    settle(&mut rt, 12);
    assert_eq!(rt.elements().iter().filter(|e| e.role == "tab" && !e.exiting).count(), 3, "middle click closes only the background tab");
    assert!(rt.state.tab_controls.drag.is_none(), "neither aux path started a pointer drag");}

#[test]
fn inactive_close_is_small_and_visible_only_on_hover_or_tab_focus() {
    let mut rt = runtime();
    let close = |rt: &Runtime<State>, index: usize| rt.elements().into_iter().find(|e| e.key.as_deref() == Some(format!("tab-close-{index}").as_str()) && !e.exiting).expect("a retained close box");
settle(&mut rt, 26);
    let active = close(&rt, 0);
    let hidden = close(&rt, 1);
    let hidden_glyph = rt.elements().into_iter().find(|e| e.path.contains(&format!("tab-close-1/glyph")) && e.key.as_deref() == Some("glyph")).expect("the close glyph wrapper");
    assert_eq!(([active.rect[2], active.rect[3]], [hidden.rect[2], hidden.rect[3]]), ([20.0, 20.0], [20.0, 20.0]), "the web reserves a 20 px close target");
    assert_eq!(hidden.opacity, 1.0, "the wrapper keeps the parent's hit event");
    assert_eq!(hidden_glyph.opacity, 0.0, "the glyph alone stays hidden");
    assert_eq!(hidden.rect[2..], [20.0, 20.0], "the inactive close box is web-size");

    let glyph = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("tab-actions-glyph"));
    assert!(glyph.is_none(), "a tab's right-click menu needs no always-visible chevron");
    rt.pointer_move(0.0, 250.0);
    let row = rect(&rt, "tab-1");
    rt.pointer_move(row[0] + row[2] / 2.0, row[1] + row[3] / 2.0);
    settle(&mut rt, 32);
    assert_eq!(rt.presented("tab-close-1/glyph").expect("a settled glyph").1, 1.0, "hover reveals the X without moving its slot");
    rt.focus_by_role("tab", "Beta · Working");
    settle(&mut rt, 2);
    assert_eq!(rt.presented("tab-close-1/glyph").expect("a focused glyph").1, 1.0, "focus-within keeps the close visible");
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
