//! Pointer and keyboard feedback for the controls the browser ripples (`ripple.ts`).
//! Geometry assertions catch a missing press track; ink assertions cover pointer origin,
//! keyboard origin and reduced motion. The row/tab cases deliberately expect no scale,
//! matching the browser's full-width row rules.

use rune::{Cx, El, Runtime};
use serde_json::json;

use crate::State;

fn fixture(native: &str, title: &str) -> awui_view::session::Session {
    awui_view::session::Session::recorded("http://127.0.0.1:1", native, json!({
        "chatId": native, "sessionId": native, "harnessId": "fake", "title": title, "status": "running",
        "workspace": {"id": "ws", "name": "local", "path": "/tmp/demo"}, "config": {}, "capabilities": {}, "items": [], "pending": []
    }))
}

fn listed_state() -> State {
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    s.player.no_stream = true;
    s.sessions.workspaces = vec![awui_client::Workspace { id: "ws".into(), path: "/tmp/demo".into(), name: "demo".into(), direnv: None }];
    s.sessions.sessions = vec![awui_view::session_groups::ProjectSession {
        id: "a".into(), harness_id: "fake".into(), workspace_id: "ws".into(), title: "Alpha".into(), updated_at: Some("2026-12-13T10:00:00Z".into()), ..Default::default()
    }];
    s.apply_listing(&s.sessions.clone());
    s
}

fn settle(rt: &mut Runtime<State>, frames: usize) {
    rt.poll = Some(crate::poll);
    for _ in 0..frames { rt.frame(1.0 / 120.0); }
}

fn info(rt: &Runtime<State>, key: &str) -> rune::ElementInfo {
    rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key) && !e.exiting).unwrap_or_else(|| panic!("{key} draws"))
}

fn hold_on(rt: &mut Runtime<State>, key: &str) {
    let rect = info(rt, key).target;
    let x = rect[0] + rect[2] / 2.0;
    let y = rect[1] + rect[3] / 2.0;
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    settle(rt, 30);
}

#[test]
fn the_session_row_inks_without_scaling_while_its_pill_scales() {
    fn view(s: &State, _: &mut Cx<State>) -> El {
        rune::row().w(560.0)
            .child(rune::col().w(280.0).child(crate::sidebar_ui::session_row(s, 0, 0)))
            .child(rune::col().pt(8.0).child(crate::ui::pill("sample-pill", "Sample", "Choice", false, false, &s.theme).on_press(|_s: &mut State| {})))
    }
    let mut rt = Runtime::new(listed_state(), view, (600.0, 90.0), rune::Env::new(true, 1.0));
    let key = if crate::unified_sidebar::enabled(&rt.state) { format!("session-{}", rt.state.rows.first().expect("a listed row").id) } else { "session-0".to_string() };
    settle(&mut rt, 4);
    hold_on(&mut rt, &key);
    assert_eq!(info(&rt, &key).scale, 1.0, "the browser has no scale on a full-width session row");
    assert!(rt.presented(&format!("{key}/ripple")).is_some(), "the pressed session row draws ink");
    hold_on(&mut rt, "sample-pill");
    assert!((info(&rt, "sample-pill").scale - crate::theme::PILL_PRESS).abs() < 0.002, "the shared pill shrinks: {:?}", info(&rt, "sample-pill"));
    assert!(rt.presented("sample-pill/ripple").is_some(), "the small pill inks its own pointer press");
    rt.cancel_pointer();
    settle(&mut rt, 2);
    let rect = info(&rt, &key).target;
    rt.pointer_up(rect[0] + rect[2] / 2.0, rect[1] + rect[3] / 2.0);
    rt.set_system_reduced_motion(true);
    rt.state.reduced = true;
    rt.state.effective_reduced.store(true, std::sync::atomic::Ordering::Relaxed);
    settle(&mut rt, 2);
    hold_on(&mut rt, "sample-pill");
    settle(&mut rt, 60);
    assert_eq!(info(&rt, "sample-pill").scale, 1.0, "the release spring finishes at rest under reduced motion");
    assert!(rt.presented("sample-pill/ripple").is_none(), "reduced motion starts no ink");
}

#[test]
fn a_tab_inks_from_its_press_without_scaling_or_breaking_its_drag_handler() {
    let mut s = listed_state();
    s.adopt_native_session(fixture("fake:a", "Alpha"));
    s.adopt_native_session(fixture("fake:b", "Beta"));
    s.activate_tab(0);
    let mut rt = Runtime::new(s, crate::view, (1280.0, 700.0), rune::Env::new(true, 1.0));
    settle(&mut rt, 4);
    hold_on(&mut rt, "tab-1");
    assert_eq!(info(&rt, "tab-1").scale, 1.0, "the web's session-tab has no :active scale");
    assert!(rt.presented("tab-1/ripple").is_some(), "the tab has a wave of its own");
    rt.pointer_up(0.0, 0.0);
    settle(&mut rt, 3);
    rt.set_system_reduced_motion(true);
    settle(&mut rt, 2);
    hold_on(&mut rt, "tab-1");
    assert_eq!(info(&rt, "tab-1").scale, 1.0);
    assert!(rt.presented("tab-1/ripple").is_none(), "no wave under reduced motion");
    rt.cancel_pointer();
    settle(&mut rt, 2);
    assert!(rt.state.tab_controls.drag.is_none(), "the passive wrapper leaves tab drag state alone");
}

#[test]
fn a_menu_row_inks_without_scaling_and_enter_uses_the_row_centre() {
    fn view(s: &State, _: &mut Cx<State>) -> El {
        rune::col().w(260.0).child(crate::menus_ui::item(&s.theme, "demo-action".into(), "Action", "", false, |_s| {}))
    }
    let mut rt = Runtime::new(State::new(), view, (280.0, 70.0), rune::Env::new(true, 1.0));
    settle(&mut rt, 4);
    hold_on(&mut rt, "demo-action");
    assert_eq!(info(&rt, "demo-action").scale, 1.0, "the web has no menu-row :active transform");
    assert!(rt.presented("demo-action/ripple").is_some(), "the shared menu row draws ink");
    rt.pointer_up(0.0, 0.0);
    settle(&mut rt, 70);
    rt.update(|_, tx| tx.focus("demo-action", true));
    settle(&mut rt, 2);
    rt.key(rune::KeyEvent { key: rune::Key::Enter, mods: rune::Mods::default() });
    settle(&mut rt, 2);
    let (rect, opacity) = rt.presented("demo-action/ripple").expect("keyboard activation paints centred ink");
    assert!(opacity > 0.0);
    let [x, y, w, h] = info(&rt, "demo-action").target;
    assert!(rect[0] + rect[2] / 2.0 > x + w * 0.2 && rect[0] + rect[2] / 2.0 < x + w * 0.8, "keyboard ink stays centred over the row, not a remembered pointer: {rect:?} vs {x},{y},{w},{h}");
    assert!(rect[1] + rect[3] / 2.0 > y && rect[1] + rect[3] / 2.0 < y + h);
    settle(&mut rt, 80);
    assert!(rt.presented("demo-action/ripple").is_none(), "release fades the ink instead of cutting it");
    rt.set_system_reduced_motion(true);
    rt.state.effective_reduced.store(true, std::sync::atomic::Ordering::Relaxed);
    settle(&mut rt, 2);
    rt.key(rune::KeyEvent { key: rune::Key::Text(" ".into()), mods: rune::Mods::default() });
    settle(&mut rt, 2);
    assert!(rt.presented("demo-action/ripple").is_none(), "keyboard ink respects reduced motion");
}

#[test]
fn a_first_frame_keypress_does_not_spawn_ink_at_the_window_origin() {
    fn view(s: &State, _: &mut Cx<State>) -> El {
        rune::col().w(220.0).child(crate::menus_ui::item(&s.theme, "demo-action".into(), "Action", "", false, |_s| {}))
    }
    let mut rt = Runtime::new(State::new(), view, (240.0, 70.0), rune::Env::new(true, 1.0));
    settle(&mut rt, 3);
    rt.update(|_, tx| tx.focus("demo-action", true));
    settle(&mut rt, 2);
    rt.key(rune::KeyEvent { key: rune::Key::Enter, mods: rune::Mods::default() });
    settle(&mut rt, 1);
    let (rect, _) = rt.presented("demo-action/ripple").expect("the first keyboard frame still has its measured parent");
    assert!(rect[0] + rect[2] / 2.0 > 80.0, "the measured centre survives the first frame: {rect:?}");
}

#[test]
fn the_surface_preserves_an_existing_press_observer() {
    thread_local! { static SEEN: std::cell::RefCell<Vec<bool>> = const { std::cell::RefCell::new(Vec::new()) }; }
    fn view(s: &State, _: &mut Cx<State>) -> El {
        let control = rune::el().key("observe")
            .role("button")
            .label("Observe")
            .focusable(true)
            .size(90.0, 32.0)
            .on_press(|_s: &mut State| SEEN.with_borrow_mut(|seen| seen.push(true)))
            .on_pressing_change(|_s: &mut State, held, _tx| SEEN.with_borrow_mut(|seen| seen.push(held)));
        crate::ripple::surface(control, "observe", 8.0, s.theme.text, 0.16, crate::theme::PILL_PRESS)
    }
    let mut rt = Runtime::new(State::new(), view, (120.0, 70.0), rune::Env::new(true, 1.0));
    settle(&mut rt, 4);
    hold_on(&mut rt, "observe");
    assert!(SEEN.with_borrow(|seen| seen.contains(&true)), "the caller's held-press observer still runs");
    rt.cancel_pointer();
    settle(&mut rt, 2);
    assert!(SEEN.with_borrow(|seen| seen.contains(&false)), "the caller's release observer is not replaced");
    assert_eq!(SEEN.with_borrow(|seen| seen.iter().filter(|held| **held).count()), 1, "the caller's press observer saw a held pointer");
    SEEN.with_borrow_mut(Vec::clear);
}
