//! Runtime proofs for the Usage dialog's limits, heatmap and runway, and for the
//! notification device flags gating what a listing may say (`notify` the note, `chime` the sound).

use rune::{Key, KeyEvent, Mods, Runtime};

use crate::State;

fn runtime(width: f32, height: f32) -> Runtime<State> {
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    s.sidebar_pref = Some(true);
    s.player.no_stream = true;
    let record = serde_json::json!({
        "chatId": "usage", "sessionId": "fake:usage", "harnessId": "fake", "status": "idle",
        "title": "Usage", "items": [], "pending": [], "capabilities": {},
        "workspace": {"id": "ws", "name": "demo", "path": "/ws"}
    });
    s.session = Some(crate::session::Session::recorded("http://127.0.0.1:1", "usage", record));
    s.tabs = vec!["Usage".into()];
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

fn open_sample_usage(rt: &mut Runtime<State>) {
    rt.update(|s, _tx| {
        s.usage.open = true;
        s.usage.report = Some(crate::usage_ui::sample());
        s.usage.limits = Some(crate::limits_ui::sample());
    });
    settle(rt, 12);
}

fn has_text(rt: &Runtime<State>, needle: &str) -> bool {
    rt.elements().iter().any(|e| e.text.as_deref() == Some(needle))
}

#[test]
fn the_usage_dialog_draws_limits_heatmap_and_runway() {
    let mut rt = runtime(1280.0, 800.0);
    open_sample_usage(&mut rt);
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("usage-limits")), "the plan limits section draws");
    assert!(has_text(&rt, "Plan limits"));
    assert!(has_text(&rt, "Claude"), "the account name draws: {:?}", rt.elements().iter().filter_map(|e| e.text.clone()).collect::<Vec<_>>());
    assert!(rt.elements().iter().any(|e| e.text.as_deref() == Some("resets in 2h 0m")), "the reset words draw");
    assert!(has_text(&rt, "Activity"), "the heatmap title draws");
    assert!(rt.elements().iter().any(|e| e.role == "gridcell"), "heatmap cells are grid cells");
    assert!(has_text(&rt, "Runway"));
    assert!(rt.elements().iter().any(|e| e.text.as_deref().is_some_and(|t| t.starts_with("At recent daily usage"))), "the runway projection draws");
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("usage-foot")), "the foot note draws");
    // The Refresh button stands beside the range, named for both reads it makes.
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("usage-refresh")), "the refresh button draws");
}

fn rect_of(rt: &Runtime<State>, key: &str) -> [f32; 4] {
    rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key) && !e.exiting).map(|e| e.rect).unwrap_or_else(|| panic!("missing element {key}"))
}

#[test]
fn at_phone_width_close_stays_on_the_title_row_and_the_range_drops_below() {
    let mut rt = runtime(390.0, 844.0);
    open_sample_usage(&mut rt);
    let close = rect_of(&rt, "usage-close");
    let refresh = rect_of(&rt, "usage-refresh");
    let range = rect_of(&rt, "usage-range");
    let room = rect_of(&rt, "usage-room");
    // Refresh and Close share the title row at its top-right: same row as each other, above the range.
    assert!((close[1] - refresh[1]).abs() < 2.0, "refresh and close share a row: refresh {refresh:?} close {close:?}");
    assert!(close[1] < range[1], "close sits on the title row, the range below it: close {close:?} range {range:?}");
    assert!((close[0] + close[2] - (room[0] + room[2] - 20.0)).abs() < 2.0, "close is right-aligned inside the room's 20px inset: close {close:?} room {room:?}");
    assert!((refresh[0] + refresh[2] - (close[0] - 12.0)).abs() < 2.0, "refresh stands 12px left of close: refresh {refresh:?} close {close:?}");
}

#[test]
fn the_activity_toggle_keeps_its_natural_width_right_aligned() {
    for width in [390.0, 1280.0] {
        let mut rt = runtime(width, 844.0);
        open_sample_usage(&mut rt);
        let toggle = rect_of(&rt, "usage-heat-metric");
        let head = rect_of(&rt, "usage-heat-head");
        assert!(toggle[2] < 220.0, "w={width}: the toggle keeps its natural width, not the row's: {toggle:?}");
        assert!((toggle[0] + toggle[2] - (head[0] + head[2])).abs() < 2.0, "w={width}: the toggle is right-aligned: toggle {toggle:?} head {head:?}");
        assert!(toggle[1] >= head[1] && toggle[1] < head[1] + head[3], "w={width}: the toggle sits on the Activity row: toggle {toggle:?} head {head:?}");
    }
}

#[test]
fn heatmap_arrows_step_between_days_and_the_metric_toggle_reshades() {
    let mut rt = runtime(1280.0, 800.0);
    open_sample_usage(&mut rt);
    // The active cell stands on the last day by default: focus it by clicking, then step a week back.
    let last_day = "2026-12-14";
    let key = format!("heat-{last_day}-tokens");
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some(key.as_str())), "the last day's cell draws");
    rt.click_by_role("gridcell", &rt.elements().iter().find(|e| e.key.as_deref() == Some(key.as_str())).and_then(|e| e.label.clone()).unwrap_or_default());
    settle(&mut rt, 4);
    assert_eq!(rt.state.usage.heat_active, Some(29), "pressing a cell stands on it");
    rt.key(KeyEvent { key: Key::Left, mods: Mods::default() });
    settle(&mut rt, 4);
    assert_eq!(rt.state.usage.heat_active, Some(22), "Left steps a week back");
    rt.key(KeyEvent { key: Key::Home, mods: Mods::default() });
    settle(&mut rt, 4);
    assert_eq!(rt.state.usage.heat_active, Some(0), "Home stands on the first day");
    // The metric toggle reshades: the keys change with the metric, the step still lands.
    rt.click_by_role("button", "Cost");
    settle(&mut rt, 8);
    assert!(rt.state.usage.heat_cost, "Cost is the chosen shade");
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some(format!("heat-{last_day}-cost").as_str())), "cells rekey to the cost metric");
}

#[test]
fn a_top_chat_row_opens_its_chat_and_closes_the_dialog() {
    let mut rt = runtime(1280.0, 800.0);
    open_sample_usage(&mut rt);
    rt.update(|_s, tx| tx.scroll_into_view_in("usage-scroll", "top-0".to_string()));
    settle(&mut rt, 8);
    rt.click_by_role("button", "Open Port the Settings dialog to Rune");
    settle(&mut rt, 12);
    assert!(!rt.state.usage.open, "opening a top chat closes the dialog, as the web's does");
}

#[test]
fn settings_shows_the_test_button_only_while_notifications_are_on() {
    let mut rt = runtime(1280.0, 800.0);
    rt.update(|s, _tx| {
        s.settings.open = true;
        s.settings.section = crate::settings_ui::section_at("device");
    });
    settle(&mut rt, 12);
    assert!(!rt.elements().iter().any(|e| e.key.as_deref() == Some("notify-test")), "no test button while notifications are off");
    assert!(rt.elements().iter().any(|e| e.text.as_deref() == Some("When a run finishes, fails, or asks for an answer.")), "the off status words draw");
    rt.update(|s, _tx| {
        s.prefs.set_flag("notify", true);
    });
    settle(&mut rt, 12);
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("notify-test")), "the test button stands beside the switch while on");
    assert!(rt.elements().iter().any(|e| e.text.as_deref() == Some("On, even with this window closed.")), "the on status words draw");
}

#[test]
fn the_notify_and_chime_flags_gate_what_a_listing_may_say() {
    // Both off (the defaults): no OS note, no chime, whatever arrived.
    let mut rt = runtime(1280.0, 800.0);
    let said = |rt: &Runtime<State>| rt.state.notify_decisions();
    assert_eq!(said(&rt), (false, false), "with both flags off a listing says nothing");
    rt.update(|s, _tx| {
        s.prefs.set_flag("notify", true);
    });
    assert_eq!(said(&rt), (true, false), "notify on: the OS note may go, the chime stays off");
    rt.update(|s, _tx| {
        s.prefs.set_flag("chime", true);
    });
    assert_eq!(said(&rt), (true, true), "chime on: the sound may play");
    rt.update(|s, _tx| {
        s.prefs.set_flag("notify", false);
    });
    assert_eq!(said(&rt), (false, true), "the flags gate independently");
}
