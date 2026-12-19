//! Runtime proofs for the notice stack's web behaviours (`ToastStack.tsx`): an Undo card's
//! action button (and Ctrl+Z), a sideways swipe dismissing a card, and the "+N" overflow
//! button pinning the stack fanned open.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use rune::{Key, KeyEvent, Mods, Runtime};

use crate::toasts::Kind;
use crate::State;

fn runtime(width: f32, height: f32) -> Runtime<State> {
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    s.sidebar_pref = Some(true);
    s.player.no_stream = true;
    let record = serde_json::json!({
        "chatId": "toasts", "sessionId": "fake:toasts", "harnessId": "fake", "status": "idle",
        "title": "Toasts", "items": [], "pending": [], "capabilities": {},
        "workspace": {"id": "ws", "name": "demo", "path": "/ws"}
    });
    s.session = Some(crate::session::Session::recorded("http://127.0.0.1:1", "toasts", record));
    s.tabs = vec!["Toasts".into()];
    let mut rt = Runtime::new(s, crate::view, (width, height), rune::Env::new(true, 1.0));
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

fn centre(rt: &Runtime<State>, key: &str) -> (f32, f32) {
    let rect = rt.elements().iter().find(|e| e.key.as_deref() == Some(key) && !e.exiting).map(|e| e.rect).unwrap_or_else(|| panic!("missing element {key}"));
    (rect[0] + rect[2] / 2.0, rect[1] + rect[3] / 2.0)
}

fn rect_of(rt: &Runtime<State>, key: &str) -> [f32; 4] {
    rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key) && !e.exiting).map(|e| e.rect).unwrap_or_else(|| panic!("missing element {key}"))
}

fn leaving(rt: &Runtime<State>, id: &str) -> bool {
    rt.state.toasts.toasts.iter().any(|t| t.id == id && t.leaving.is_some())
}

#[test]
fn an_undo_card_draws_its_button_hides_the_count_and_runs_on_press() {
    let ran = Arc::new(AtomicBool::new(false));
    let flagged = ran.clone();
    let mut rt = runtime(1280.0, 800.0);
    rt.update(|s, _tx| {
        let flagged = flagged.clone();
        s.toasts.push_with_action("undo", "Pinned “Demo”", "Undo", 0.0, move |_s| flagged.store(true, Ordering::SeqCst));
        s.toasts.push_with_action("undo", "Pinned “Demo”", "Undo", 0.0, move |_s| {});
    });
    settle(&mut rt, 12);
    let id = rt.state.toasts.toasts[0].id.clone();
    assert_eq!(rt.state.toasts.toasts[0].count, 2.0, "the repeat merged into one card");
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some(format!("toast-action-{id}").as_str())), "the action button draws");
    assert!(rt.elements().iter().any(|e| e.label.as_deref() == Some("Undo Ctrl+Z")), "the button names its shortcut");
    assert!(rt.elements().iter().any(|e| e.text.as_deref() == Some("Ctrl+Z")), "the hint shows beside the label");
    assert!(!rt.elements().iter().any(|e| e.text.as_deref() == Some("×2")), "the count hides behind an action");
    rt.click_by_role("button", "Undo Ctrl+Z");
    settle(&mut rt, 4);
    assert!(leaving(&rt, &id), "running the action sinks the card");
}

#[test]
fn ctrl_z_runs_the_standing_undo_and_lets_other_keys_fall_through() {
    let ran = Arc::new(AtomicBool::new(false));
    let flagged = ran.clone();
    let mut rt = runtime(1280.0, 800.0);
    rt.update(|s, _tx| {
        let flagged = flagged.clone();
        s.toasts.push_with_action("undo", "Archived “Demo”", "Undo", 0.0, move |_s| flagged.store(true, Ordering::SeqCst));
    });
    settle(&mut rt, 8);
    let id = rt.state.toasts.toasts[0].id.clone();
    rt.key(KeyEvent { key: Key::Command('z'), mods: Mods { ctrl: true, ..Default::default() } });
    settle(&mut rt, 4);
    assert!(ran.load(Ordering::SeqCst), "Ctrl+Z ran the undo");
    assert!(leaving(&rt, &id), "and sank its card");
    // With nothing standing, Ctrl+Z is not swallowed by the toast path.
    let mut rt = runtime(1280.0, 800.0);
    settle(&mut rt, 4);
    rt.key(KeyEvent { key: Key::Command('z'), mods: Mods { ctrl: true, ..Default::default() } });
    assert!(rt.state.toasts.toasts.is_empty());
}

#[test]
fn a_sideways_swipe_dismisses_and_a_short_or_vertical_one_springs_back() {
    // Long and mostly sideways: dismissed.
    let mut rt = runtime(390.0, 800.0);
    rt.update(|s, _tx| s.toasts.push("bg", "Background chat finished", Kind::Ok, 0.0));
    settle(&mut rt, 12);
    let id = rt.state.toasts.toasts[0].id.clone();
    let (x, y) = centre(&rt, &format!("toast-{id}"));
    rt.pointer_down(x, y);
    rt.pointer_move(x + 100.0, y);
    rt.frame(1.0 / 60.0);
    assert!(rt.state.toasts.swipe_dx(&id) > 80.0, "the card follows the swipe sideways: {:?}", rt.state.toasts.swipe);
    rt.pointer_up(x + 100.0, y);
    settle(&mut rt, 4);
    assert!(leaving(&rt, &id), "a long sideways swipe dismisses");

    // Short: springs back, card stays.
    let mut rt = runtime(390.0, 800.0);
    rt.update(|s, _tx| s.toasts.push("bg", "Background chat finished", Kind::Ok, 0.0));
    settle(&mut rt, 12);
    let id = rt.state.toasts.toasts[0].id.clone();
    let (x, y) = centre(&rt, &format!("toast-{id}"));
    rt.pointer_down(x, y);
    rt.pointer_move(x + 30.0, y);
    settle(&mut rt, 6); // Pause beyond the 80 ms flick window.
    rt.pointer_up(x + 30.0, y);
    settle(&mut rt, 4);
    assert!(!leaving(&rt, &id) && rt.state.toasts.swipe.is_none(), "a short swipe springs back");

    // Vertical: the card never follows sideways, and letting go keeps it.
    let mut rt = runtime(390.0, 800.0);
    rt.update(|s, _tx| s.toasts.push("bg", "Background chat finished", Kind::Ok, 0.0));
    settle(&mut rt, 12);
    let id = rt.state.toasts.toasts[0].id.clone();
    let (x, y) = centre(&rt, &format!("toast-{id}"));
    rt.pointer_down(x, y);
    rt.pointer_move(x + 10.0, y + 90.0);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.toasts.swipe_dx(&id), 0.0, "a vertical drag is not a sideways swipe");
    rt.pointer_up(x + 10.0, y + 90.0);
    settle(&mut rt, 4);
    assert!(!leaving(&rt, &id), "a vertical drag keeps the card");
}

#[test]
fn the_stack_hangs_inside_the_chat_pane_at_phone_and_desk_widths() {
    // Desk width: off the pane's right edge, 12 px inside it, below the header.
    let mut rt = runtime(1280.0, 800.0);
    rt.update(|s, _tx| s.toasts.push("bg", "Background chat finished", Kind::Ok, 0.0));
    settle(&mut rt, 12);
    let stack = rect_of(&rt, "toast-stack");
    let centre = rect_of(&rt, "centre");
    let expected_w = 360.0f32.min((centre[2] - 24.0).max(0.0));
    assert!((stack[2] - expected_w).abs() < 1.0, "stack width {} vs pane-capped {expected_w} (pane {})", stack[2], centre[2]);
    assert!((stack[0] + stack[2] - (centre[0] + centre[2] - 12.0)).abs() < 1.5, "right edge inside the pane by the 12px inset: stack {stack:?} centre {centre:?}");
    assert!(stack[0] >= centre[0] + 11.0, "left edge inside the pane too: stack {stack:?} centre {centre:?}");
    // Phone width: docked above the composer on the composer card's own edges (`toasts.css` at 819 px and under).
    let mut rt = runtime(390.0, 800.0);
    rt.update(|s, _tx| s.toasts.push("bg", "Background chat finished", Kind::Ok, 0.0));
    settle(&mut rt, 12);
    let stack = rect_of(&rt, "toast-stack");
    let dock = rect_of(&rt, "dock");
    let composer = rect_of(&rt, "composer-card");
    assert!((stack[2] - composer[2]).abs() < 1.5, "phone stack width {} vs composer card {} (stack {stack:?} composer {composer:?})", stack[2], composer[2]);
    assert!((stack[0] - composer[0]).abs() < 1.5, "phone stack left edge on the composer card's: stack {stack:?} composer {composer:?}");
    assert!((stack[0] + stack[2] - (composer[0] + composer[2])).abs() < 1.5, "phone stack right edge on the composer card's: stack {stack:?} composer {composer:?}");
    assert!(stack[1] + stack[3] <= dock[1] - 7.0, "phone stack docks above the composer: stack {stack:?} dock {dock:?}");
}

#[test]
fn the_more_button_pins_the_stack_fanned_and_back() {
    let mut rt = runtime(390.0, 800.0);
    rt.update(|s, _tx| {
        for i in 0..5 {
            s.toasts.push(&format!("bg-{i}"), "Background chat finished", Kind::Ok, 0.0);
        }
    });
    settle(&mut rt, 12);
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("toast-more") && e.label.as_deref() == Some("2 more notices")), "the overflow counts what the cap hides");
    assert!(rt.elements().iter().any(|e| e.text.as_deref() == Some("+2")), "the button reads +2");
    assert!(!rt.state.toasts.is_open());
    rt.click_by_role("button", "2 more notices");
    settle(&mut rt, 12);
    assert!(rt.state.toasts.pinned && rt.state.toasts.is_open(), "pressing +N pins the fan open");
    rt.click_by_role("button", "2 more notices");
    settle(&mut rt, 4);
    assert!(!rt.state.toasts.pinned, "pressing again folds it back");
}

#[test]
fn the_front_card_takes_the_web_r_lg_and_a_full_height_left_rule() {
    // `toasts.css` .toast: `border-radius: var(--r-lg)` (12 px), and the `::before` rule runs the
    // card's whole height at its left edge (inset 0 auto 0 0), rounded to the card's own corners.
    let mut rt = runtime(1280.0, 800.0);
    rt.update(|s, _tx| s.toasts.push("bg", "Background chat finished", Kind::Ok, 0.0));
    settle(&mut rt, 12);
    let id = rt.state.toasts.toasts[0].id.clone();
    let card = rt.elements().into_iter().find(|e| e.key.as_deref() == Some(format!("toast-{id}").as_str())).expect("the card draws");
    assert_eq!(card.radius, 12.0, "the card falls back to the web's r-lg 12 px");
    let rule = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("rule")).expect("the rule draws");
    let [x, y, w, h] = rule.rect;
    assert_eq!((w, h), (3.0, 44.0), "the rule is 3 px wide and runs the card's full 44 px height, drew {w}x{h}");
    assert!((x - card.rect[0]).abs() < 0.5 && (y - card.rect[1]).abs() < 0.5, "the rule hugs the card's left edge: rule {rule:?} card {card:?}");
    assert_eq!(rule.fill.a, 1.0, "the front card's rule is painted (the web's ::before at full ink)");

    // A card behind is depth: its rule drops out, as the web's `[data-slot]:not([data-slot="0"])` does.
    rt.update(|s, _tx| s.toasts.push("bg-2", "Other chat finished", Kind::Warn, 1.0));
    settle(&mut rt, 12);
    let rules: Vec<rune::ElementInfo> = rt.elements().into_iter().filter(|e| e.key.as_deref() == Some("rule")).collect();
    let painted = rules.iter().filter(|r| r.fill.a > 0.5).count();
    assert_eq!(painted, 1, "only the front card carries its rule; drew {}", rules.len());
}
