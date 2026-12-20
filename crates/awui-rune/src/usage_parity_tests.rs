//! Runtime proof for Usage's web anatomy: its range/refresh controls under the title,
//! five tinted summary cards, a 170px bordered daily chart with its legend inside,
//! and open two-column harness/model comparisons. Uses the same sample day series.

use rune::Runtime;
use crate::State;

fn runtime(width: f32, height: f32) -> Runtime<State> {
    let mut s = State::new();
    s.usage.open = true;
    s.usage.range = 1;
    s.usage.report = Some(crate::usage_ui::sample());
    s.usage.loading = false;
    s.prefs = crate::prefs::Prefs::memory();
    Runtime::new(s, crate::view, (width, height), rune::Env::new(true, 1.0))
}

fn elements(rt: &Runtime<State>) -> Vec<rune::ElementInfo> { rt.elements() }
fn rect(rt: &Runtime<State>, key: &str) -> [f32; 4] {
    elements(rt).into_iter().find(|e| e.key.as_deref() == Some(key)).unwrap_or_else(|| panic!("{key} draws")).rect
}
fn has(rt: &Runtime<State>, key: &str) -> bool { elements(rt).iter().any(|e| e.key.as_deref() == Some(key)) }

#[test]
fn phone_usage_width_clamps_to_32_margin_and_uses_shared_close() {
    let mut rt = runtime(390.0, 844.0);
    rt.frame(0.0);
    let room = rect(&rt, "usage-dialog-room");
    let close = rect(&rt, "usage-dialog-close");
    let range = rect(&rt, "usage-range");
    let refresh = rect(&rt, "usage-refresh");
    let head = rect(&rt, "usage-dialog-head");
    assert!((room[0] - 16.0).abs() < 0.1 && (room[2] - 358.0).abs() < 0.1, "390 - 32 spread into 16px margins: {room:?}");
    assert!((close[2] - 38.0).abs() < 0.1 && (close[3] - 38.0).abs() < 0.1, "shared phone close: {close:?}");
    assert!(range[1] > head[1], "controls follow the shared title rather than sit beside it");
    assert!((range[1] - refresh[1]).abs() <= 3.0, "range/refresh share the web's 32px control row");
}

#[test]
fn usage_matches_the_web_chart_and_its_shared_dialog_shell() {
    let mut rt = runtime(1280.0, 800.0);
    rt.frame(0.0);
    assert!(!has(&rt, "usage-range-row"), "controls do not branch in a narrow-only layout");
    let head = rect(&rt, "usage-dialog-head");
    let range = rect(&rt, "usage-range");
    let body = rect(&rt, "usage-body");
    assert!((range[2] - 229.0).abs() < 1.0, "range keeps web natural width rather than stretching");
    assert!(range[1] >= body[1], "range follows title {head:?}");
    assert!(rect(&rt, "usage-refresh")[1] >= body[1], "refresh follows title");
    assert!((range[1] - rect(&rt, "usage-refresh")[1]).abs() <= 3.0);
    assert!(!has(&rt, "usage-title-row"), "refresh is not beside the title");
    let chart = rect(&rt, "usage-chart");
    let bars = rect(&rt, "usage-days");
    assert!((bars[3] - 170.0).abs() < 0.1, "170px track, label lane included: {bars:?}");
    let legend = rect(&rt, "usage-legend");
    assert!(legend[1] >= bars[1] + bars[3] && legend[1] + legend[3] <= chart[1] + chart[3], "legend remains in chart");
    for name in ["tokens", "output", "cache", "cost", "chats"] {
        assert!(has(&rt, &format!("usage-card-{name}")), "the {name} card draws");
    }
    assert!(has(&rt, "harness-0"), "open harness comparison row");
    assert!(has(&rt, "usage-split"), "responsive comparison split");
    assert_eq!(rect(&rt, "usage-dialog-room")[2], 940.0, "shared cap matches web");
    let previous = rect(&rt, "day-13")[1];
    rt.click("day-13");
    rt.frame(0.0);
    assert!(has(&rt, "usage-day-detail"), "day press draws textual detail");
    assert_eq!(rect(&rt, "day-13")[1], previous, "the day does not jump when selected");
    let stack = rect(&rt, "day-0-stack");
    let stack = rect(&rt, "day-0-stack");
    let first = rect(&rt, "day-1-claude");
    let pivot = rect(&rt, "day-1-pi");
    let bottom = rect(&rt, "day-1-opencode");
    assert!((bottom[1] + bottom[3] - (stack[1] + stack[3])).abs() < 0.5, "all harnesses' lowest segment shares the chart floor, whichever fills its day: {bottom:?} in {stack:?}");
    assert!((first[1] + first[3] - pivot[1]).abs() < 0.5 && (pivot[1] + pivot[3] - bottom[1]).abs() < 0.5, "all three segments form one contiguous bottom-up stack");
    let floor = rect(&rt, "day-0-pi");
    assert!((floor[1] + floor[3] - (stack[1] + stack[3])).abs() < 0.5, "Pi's bottom segment stands on the chart floor: {floor:?} in {stack:?}");
    let claude = rect(&rt, "day-0-claude");
    assert!((claude[1] + claude[3] - floor[1]).abs() < 0.5, "Claude stacks immediately above Pi: {claude:?} above {floor:?}");
}

#[test]
fn usage_cards_reflow_under_the_web_minimum_before_the_dialog_clips() {
    for width in [640.0, 641.0, 700.0, 750.0, 800.0, 849.0, 850.0, 1280.0] {
        let mut rt = runtime(width, 900.0);
        rt.frame(0.0);
        let scroll = rect(&rt, "usage-scroll");
        let chat = rect(&rt, "usage-card-chats");
        let cost = rect(&rt, "usage-card-cost");
        assert!(chat[0] + chat[2] <= scroll[0] + scroll[2] + 0.5 && cost[0] + cost[2] <= scroll[0] + scroll[2] + 0.5, "cards must stay within their content box at {width}: chats {chat:?} cost {cost:?} scroll {scroll:?}");
        let cards = rect(&rt, "usage-cards");
        let tokens = rect(&rt, "usage-card-tokens");
        let chats = rect(&rt, "usage-card-chats");
        assert!(chats[1] + chats[3] <= cards[1] + cards[3] + 0.1 && tokens[2] >= 149.0 && chats[2] >= 149.0, "card size must obey the web's 150px minimum at {width}");
    }
}

#[test]
fn report_orders_limits_before_range_cards_and_keeps_other_rows_outside_mask() {
    let mut rt = runtime(1280.0, 800.0);
    rt.update(|s, _tx| s.usage.limits = Some(crate::limits_ui::sample()));
    rt.frame(0.0);
    assert!(rect(&rt, "usage-limits")[1] < rect(&rt, "usage-top")[1], "web puts Plan limits before the range row");
    assert!(rect(&rt, "usage-top")[1] < rect(&rt, "usage-cards")[1], "range controls precede cost/cache summary cards");
    let shell = rect(&rt, "usage-body");
    let scroller = rect(&rt, "usage-scroll");
    assert!((scroller[0] - shell[0] - 18.0).abs() < 0.1, "content aligns with the dialog title's left inset: {scroller:?} {shell:?}");
    assert!((shell[0] + shell[2] - (scroller[0] + scroller[2]) - 10.0).abs() < 0.1, "content ends inside the dialog's right inset");
    for key in ["usage-runway", "usage-chart", "usage-split", "top-0"] {
        rt.update(|_, tx| tx.scroll_into_view_in("usage-scroll", key.to_string()));
        rt.frame(0.0);
        let row = rect(&rt, key);
        let last = rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key)).expect("row visible");
        let scroller = rect(&rt, "usage-scroll");
        assert!(row[3] >= 1.0, "{key} has a whole scoped row, not height clamped away: {row:?} {last:?}");
        assert!(row[1] >= scroller[1] && row[1] + row[3] <= scroller[1] + scroller[3], "{key} is reachable inside the independent report scroller, not pushed into a new page: {row:?} inside {scroller:?}");
    }
}
