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
    s.harnesses = [
        ("claude", "Claude Code", "thinking"), ("pi", "Pi", "orange"), ("opencode", "OpenCode", "info"),
    ].into_iter().map(|(id, name, accent)| awui_client::HarnessStatus {
        id: id.into(), display_name: name.into(), available: true, capabilities: Default::default(), accent: accent.into(),
        base_id: None, version: None, version_detail: None, reason: None, warnings: vec![], overrides: Default::default(), enabled: None, setup_command: None, icon: None,
    }).collect();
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
    assert!(has_text(&rt, "PLAN LIMITS"));
    assert!(has_text(&rt, "Claude"), "the account name draws: {:?}", rt.elements().iter().filter_map(|e| e.text.clone()).collect::<Vec<_>>());
    assert!(rt.elements().iter().any(|e| e.text.as_deref() == Some("resets in 2h 0m")), "the reset words draw");
    assert!(has_text(&rt, "ACTIVITY"), "the heatmap title draws");
    assert!(rt.elements().iter().any(|e| e.role == "gridcell"), "heatmap cells are grid cells");
    assert!(has_text(&rt, "RUNWAY"));
    assert!(rt.elements().iter().any(|e| e.text.as_deref().is_some_and(|t| t.starts_with("At recent daily usage"))), "the runway projection draws");
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("usage-foot")), "the foot note draws");
    // The Refresh button stands beside the range, named for both reads it makes.
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("usage-refresh")), "the refresh button draws");
}

fn rect_of(rt: &Runtime<State>, key: &str) -> [f32; 4] {
    rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key) && !e.exiting).map(|e| e.rect).unwrap_or_else(|| panic!("missing element {key}"))
}

#[test]
fn at_phone_width_close_stays_on_the_title_row_and_refresh_shares_the_range_row() { let mut rt = runtime(390.0, 844.0); open_sample_usage(&mut rt); let close = rect_of(&rt,"usage-dialog-close"); let refresh = rect_of(&rt,"usage-refresh"); let range = rect_of(&rt,"usage-range"); let room = rect_of(&rt,"usage-dialog-room"); assert!((range[1]-refresh[1]).abs() <= 3.0, "refresh and range share a row: refresh {refresh:?} range {range:?}"); assert!(close[1] < range[1], "close stands above the range row: close {close:?} range {range:?}"); assert!((close[0]+close[2]-(room[0]+room[2]-18.0)).abs() < 1.0, "close is at the web dialog's 18 px right inset: close {close:?} room {room:?}"); assert!(refresh[0] < close[0], "refresh is beside range, not in the title: refresh {refresh:?} close {close:?}"); }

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
    let last_day = rt.state.usage.report.as_ref().and_then(|report| report["byDay"][29]["day"].as_str()).unwrap().to_string();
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
    rt.update(|_s, tx| tx.scroll_into_view_in("usage-dialog-scroll", "top-0".to_string()));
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
fn report_charts_use_the_servers_harness_hues_and_keep_small_values_visible() {
    let mut rt = runtime(1280.0, 800.0);
    open_sample_usage(&mut rt);
    for id in ["claude", "pi", "opencode"] {
        let legend = rt.elements().into_iter().find(|e| e.key.as_deref() == Some(format!("legend-{id}").as_str())).unwrap_or_else(|| panic!("legend {id}"));
        let index = rt.elements().iter().position(|e| e.path == legend.path).expect("legend in the element tree");
        let children: Vec<_> = rt.elements().into_iter().filter(|e| e.parent == Some(index) && e.text.is_none() && e.rect[2] > 0.0).collect();
        let expected = crate::harness_mark::accent(&rt.state.theme, &rt.state.harnesses.iter().find(|h| h.id == id).unwrap().accent);
        assert!(children.iter().any(|e| e.fill == expected), "{id}'s legend uses the server accent, not a hash: {children:?}");
        assert_eq!(crate::inbox::harness_name(id), match id { "claude" => "Claude Code", "pi" => "Pi", "opencode" => "OpenCode", _ => unreachable!() });
    }
    rt.update(|s, _tx| {
        let mut report = crate::usage_ui::sample();
        report["byDay"][0]["tokensByHarness"]["pi"] = serde_json::json!(0.1);
        report["byDay"][0]["totals"]["input"] = serde_json::json!(100.0);
        report["byDay"][0]["totals"]["cachedInput"] = serde_json::json!(0.0);
        report["byDay"][0]["totals"]["output"] = serde_json::json!(0.0);
        s.usage.report = Some(report);
    });
    settle(&mut rt, 8);
    assert!(rt.elements().iter().filter(|e| e.key.as_deref().is_some_and(|key| key.starts_with("model-") || key.starts_with("harness-"))).all(|e| e.text_cut == false), "comparison labels are not cut while they have a column");
}
#[test]
fn daily_chart_keeps_full_dates_and_distinct_report_harness_colors() {
    let mut rt = runtime(1280.0, 800.0);
    open_sample_usage(&mut rt);
    // Thirty days to 2026-12-14.
    rt.update(|s, _tx| s.usage.report = Some(crate::usage_ui::sample_to(20801.0)));
    settle(&mut rt, 12);
    for day in ["Nov 15", "Nov 20", "Nov 25", "Dec 1", "Dec 5", "Dec 10", "Dec 14"] {
        let labels: Vec<_> = rt.elements().into_iter().filter(|e| e.text.as_deref() == Some(day)).collect();
        assert!(!labels.is_empty(), "the chart keeps {day} whole, not 'No…'");
        assert!(labels.iter().all(|e| !e.text_cut), "{day} is clipped: {labels:?}");
    }
    let hues: Vec<_> = ["claude", "pi", "opencode"].into_iter().map(|id| {
        rt.elements().into_iter().find(|e| e.key.as_deref() == Some(format!("legend-dot-{id}").as_str())).unwrap_or_else(|| panic!("{id}'s named dot")).fill
    }).collect();
    assert_eq!(hues, vec![rt.state.theme.thinking, rt.state.theme.orange, rt.state.theme.info], "legend colors follow the server's accent tokens");
    assert_eq!(hues.iter().filter(|hue| **hue != hues[0]).count() + 1, 3, "three distinct harnesses have three distinct accents");
}

#[test]
fn top_chats_keep_project_metadata_and_all_reported_chats_stay_reachable() {
    let mut rt = runtime(1280.0, 800.0);
    rt.update(|s, _tx| {
        let mut report = crate::usage_ui::sample();
        report["workspaces"] = serde_json::json!([{ "id": "ws-sample", "name": "Sample project", "path": "/tmp/awui-v17-sandbox/projects/awui" }]);
        assert_eq!(report["top"][0]["session"]["workspaceId"].as_str(), Some("ws-sample"));
        s.usage.report = Some(report);
    });
    open_sample_usage(&mut rt);
    rt.update(|s, _tx| {
        let mut report = s.usage.report.take().unwrap();
        report["workspaces"] = serde_json::json!([{ "id": "ws-sample", "name": "Sample project", "path": "/tmp/awui-v17-sandbox/projects/awui" }]);
        s.usage.report = Some(report);
    });
    settle(&mut rt, 8);
    assert!(rt.elements().iter().any(|e| e.text.as_deref() == Some("Claude Code") && e.key.as_deref().is_some_and(|key| key.starts_with("usage-chat-harness-"))), "the top row names its harness");
    assert!(rt.elements().iter().any(|e| e.text.as_deref() == Some("Sample project")), "the top row names its project");
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("usage-chat-meta-0")), "metadata is a quiet column beside the title, not discarded");
    let row = rect_of(&rt, "top-0");
    assert!((row[3] - 35.5).abs() < 0.1, "the web's 8px vertical padding on a 19.5px line: {row:?}");
    for i in 0..7 {
        rt.update(|s, _tx| {
            let mut report = s.usage.report.take().unwrap();
            let extra = report["top"][0].clone();
            report["top"].as_array_mut().unwrap().push(extra);
            report["top"][i]["session"]["id"] = serde_json::json!(format!("extra-{i}"));
            report["top"][i]["session"]["title"] = serde_json::json!(format!("Extra chat {i}"));
            s.usage.report = Some(report);
        });
    }
    settle(&mut rt, 8);
    assert!(has_text(&rt, "Extra chat 6"), "the seventh reported chat is not silently dropped");
}

#[test]
fn limits_stack_the_label_meter_reset_and_pace_like_the_web() {
    let mut rt = runtime(1280.0, 800.0);
    open_sample_usage(&mut rt);
    let card = rect_of(&rt, "limits-account-claude");

    let window = rect_of(&rt, "limits-window-claude-0");
    let bar = rect_of(&rt, "limits-window-claude-0-bar");
    let second = rect_of(&rt, "limits-window-claude-1");
    assert!(second[1] >= window[1] + 65.5, "the web's four slots total 65.5px, then its 8px top margin: {window:?} then {second:?}");
    let reset = rect_of(&rt, "limits-reset-claude-0");
    let pace = rect_of(&rt, "limits-pace-claude-0");
    assert!(reset[1] > bar[1] + bar[3] && pace[1] >= reset[1] + 16.5, "meter, reset and pace occupy separate vertical rows: {bar:?} {reset:?} {pace:?}");
    assert!((bar[3] - 5.0).abs() < 0.1, "the web's five-pixel meter: {bar:?}");
    let label = rt.elements().into_iter().find(|e| e.text.as_deref() == Some("5 hours")).expect("the label text");
    let reset = rect_of(&rt, "limits-reset-claude-0");
    assert!(bar[1] >= label.rect[1] + label.rect[3] + 4.0 && bar[1] < reset[1], "meter sits below the first-line label, not on its right: {bar:?} under {label:?}");
    assert!((card[3] - 206.5).abs() <= 8.5, "card padding 10/11, head 19.5, 2px gaps, two 72px windows within engine rounding: {card:?}");
    assert!((second[1] - window[1] - window[3] - 10.0).abs() < 0.1, "the web's 8px margin before the next window: {window:?} then {second:?}");
    for heading in ["PLAN LIMITS", "RUNWAY", "ACTIVITY", "BY HARNESS", "BY MODEL", "CHATS THAT USED THE MOST"] {
        assert!(has_text(&rt, heading), "uppercase report heading {heading}");
    }
}

#[test]
fn zero_usage_still_draws_a_hairline_not_a_two_pixel_empty_block() {
    let mut rt = runtime(1280.0, 800.0);
    rt.update(|s, _tx| {
        s.usage.open = true;
        let mut report = crate::usage_ui::sample();
        report["byDay"][0]["totals"]["input"] = serde_json::Value::from(0);
        report["byDay"][0]["totals"]["output"] = serde_json::Value::from(0);
        report["byDay"][0]["totals"]["cost"] = serde_json::Value::from(0);
        report["byDay"][0]["tokensByHarness"] = serde_json::json!({"claude": 0, "pi": 0, "opencode": 0});
        s.usage.report = Some(report);
    });
    settle(&mut rt, 4);
    let elements = rt.elements();
    let hairline = rect_of(&rt, "day-0-empty");
    assert!((hairline[3] - 1.0).abs() < 0.1, "web chart baseline is a hairline: {hairline:?}");
    let stack = rect_of(&rt, "day-0-stack");
    assert!((hairline[1] + hairline[3] - (stack[1] + stack[3])).abs() < 1.1, "the empty indicator sits on the stack's own baseline: {hairline:?} in {stack:?}");
    assert!(!elements.iter().any(|e| e.key.as_deref().is_some_and(|key| key.ends_with("-baseline"))), "a full day's segments cover its space; no extra baseline is painted");
}
#[test]
fn range_controls_are_pressable_when_limits_fill_a_fitted_usage_dialog() {
    let mut rt = runtime(1280.0, 800.0);
    open_sample_usage(&mut rt);
    rt.click_by_role("button", "7 days");
    settle(&mut rt, 8);
    assert_eq!(rt.state.usage.range, 0, "a real press selects the offered range as web's picker does");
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
