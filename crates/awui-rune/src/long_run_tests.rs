//! A run of hundreds of calls: only its stretches near the view are laid out, a press rebuilds its own stretch alone,
//! and what is off screen is still reached by name (find, the panels' jumps).

use rune::Runtime;

use crate::State;
use crate::chat_ui::stretches;

const DT: f64 = 1.0 / 60.0;
const RUN: &str = "proc-process-u0-0";

/// One prompt and `calls` calls, a reply after every other one, settled.
fn chat(calls: usize) -> Runtime<State> {
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    s.player.no_stream = true;
    let record = crate::perf_bench_tests::agent_record(calls);
    s.load_record(&record.to_string());
    s.session = Some(crate::session::Session::recorded("http://127.0.0.1:9", "long-run", record));
    crate::TRANSCRIPT_OFFSET_Y.with(|offset| offset.set(0.0));
    crate::FROM_END.with(|end| end.set(0.0));
    let mut rt = Runtime::new(s, crate::view, (1100.0, 900.0), rune::Env::new(true, 1.0));
    settle(&mut rt, 90);
    rt
}

fn settle(rt: &mut Runtime<State>, frames: usize) { for _ in 0..frames { rt.frame(DT); } }

/// The rows of the run that are laid out, by key.
fn mounted(rt: &Runtime<State>) -> Vec<String> {
    let all: std::collections::HashSet<String> = stretches(rt.state.turns[0].process.as_ref().unwrap()).into_iter().map(|row| row.key).collect();
    rt.elements().iter().filter_map(|e| e.key.clone()).filter(|key| all.contains(key)).collect()
}

fn versions(s: &State) -> Vec<(String, u64)> {
    let source = s.transcript_rows();
    let run = s.turns[0].process.as_ref().unwrap();
    stretches(run).into_iter().map(|row| (row.key.clone(), source.stretch_version(0, run, &row))).collect()
}

#[test]
fn only_the_stretches_near_the_view_are_laid_out() {
    let mut rt = chat(160);
    let total = stretches(rt.state.turns[0].process.as_ref().unwrap()).len();
    assert!(total >= 150, "{total} rows in the run");
    let end = mounted(&rt);
    assert!(!end.is_empty() && end.len() < 50, "{} of {total} rows at the end", end.len());
    for _ in 0..400 { rt.wheel(550.0, 400.0, 400.0); rt.frame(DT); }
    settle(&mut rt, 30);
    let top = mounted(&rt);
    assert!(top.contains(&format!("{RUN}-seg0-inline")), "the run's first stretch is reached by scrolling: {top:?}");
    assert!(top.len() < 50 && !top.contains(end.last().unwrap()), "and its end is let go: {} rows", top.len());
    // The rows stand apart by the column's own gap, wherever the window is.
    let rects: Vec<[f32; 4]> = rt.elements().iter().filter(|e| e.key.as_ref().is_some_and(|key| top.contains(key))).map(|e| e.rect).collect();
    for pair in rects.windows(2) { assert!((pair[1][1] - pair[0][1] - pair[0][3] - 10.0).abs() < 1.0, "{pair:?}"); }
}

#[test]
fn opening_a_call_or_a_stretch_rebuilds_that_stretch_alone() {
    let rt = &mut chat(40);
    let answer = |s: &State| s.transcript_rows().row_version(0, crate::transcript_rows::Part::Answer);
    for (key, stretch) in [(format!("{RUN}-seg3"), 3), ("call-t5".to_string(), 3)] {
        let (before, answered) = (versions(&rt.state), answer(&rt.state));
        rt.update(|s, _| { s.open.insert(key.clone()); });
        let changed: Vec<String> = before.into_iter().zip(versions(&rt.state)).filter(|(a, b)| a.1 != b.1).map(|(a, _)| a.0).collect();
        assert_eq!(changed, [format!("{RUN}-seg{stretch}")], "{key}");
        assert_eq!(answered, answer(&rt.state), "{key}: the answer holds none of the run's folds");
    }
}

#[test]
fn find_opens_and_reaches_a_call_far_up_a_long_run() {
    let mut rt = chat(160);
    rt.update(|s, _| { crate::find_ui::open(s); s.find.text = rune::TextEdit::new("test part_21"); });
    settle(&mut rt, 6);
    assert_eq!(crate::find_ui::hits(&rt.state), ["u0"]);
    assert!(rt.find("call-t21").is_none(), "the call is not laid out yet");
    rt.update(|s, tx| crate::find_ui::step(s, 1, tx));
    settle(&mut rt, 60);
    let call = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("call-t21")).map(|e| e.rect).expect("its stretch is open and laid out");
    assert!(call[1] > 40.0 && call[1] < 700.0, "and it is on screen: {call:?}");
}
