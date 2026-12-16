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
fn usage_matches_the_web_chart_and_its_shared_dialog_shell() { let mut rt = runtime(1280.0,800.0); rt.frame(0.0); assert!(!has(&rt,"usage-range-row"),"controls do not differ in a narrow branch"); let head = rect(&rt,"usage-dialog-head"); let range = rect(&rt,"usage-range"); let body = rect(&rt,"usage-body"); assert!(range[1] >= body[1],"range follows title {head:?}"); assert!(rect(&rt,"usage-refresh")[1] >= body[1],"refresh follows title"); assert!((range[1]-rect(&rt,"usage-refresh")[1]).abs() <= 3.0); assert!(!has(&rt,"usage-title-row"),"refresh is not beside the title"); let chart = rect(&rt,"usage-chart"); let bars = rect(&rt,"usage-days"); assert!((bars[3]-170.0).abs() < 0.1,"170px track: {bars:?}"); let legend = rect(&rt,"usage-legend"); assert!(legend[1] >= bars[1]+bars[3] && legend[1]+legend[3] <= chart[1]+chart[3],"legend remains in chart"); for name in ["tokens","output","cache","cost","chats"] { assert!(has(&rt,&format!("usage-card-{name}")),"{name} card draws"); } assert!(has(&rt,"harness-0"),"open harness row"); assert!(has(&rt,"usage-split"),"responsive split"); assert_eq!(rect(&rt,"usage-dialog-room")[2],940.0,"the shared width/cap now matches web"); let previous = rect(&rt,"day-13")[1]; rt.click("day-13"); rt.frame(0.0); assert!(has(&rt,"usage-day-detail"),"day press draws its detail"); assert_eq!(rect(&rt,"day-13")[1],previous,"the day does not jump when it is selected"); }
