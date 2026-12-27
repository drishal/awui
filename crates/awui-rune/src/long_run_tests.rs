//! A run of hundreds of calls: only its stretches near the view are laid out, a press rebuilds its own stretch alone,
//! a streamed word rebuilds only the stretch it lands in, and what is off screen is still reached by name (find, the
//! panels' jumps).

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

fn shows(rt: &Runtime<State>, needle: &str) -> bool {
    rt.elements().iter().any(|e| e.text.as_deref().is_some_and(|text| text.contains(needle)))
}

/// A live run of `calls` calls whose every visible assistant text is a reply, so the streaming thought after the
/// last tool stays in the process's live stretch rather than being read as an answer followed by work after it.
fn live_chat(calls: usize) -> Runtime<State> {
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    s.player.no_stream = true;
    let mut record = crate::perf_bench_tests::agent_record(calls);
    record["status"] = "running".into();
    let items = record["items"].as_array_mut().unwrap();
    while items.last().is_some_and(|item| item["kind"] != "tool") { items.pop(); }
    if let Some(last_text) = calls.checked_sub(2).map(|i| format!("a{i}")) {
        if let Some(item) = items.iter_mut().find(|item| item["id"] == last_text.as_str()) {
            item["text"] = "Step finished.".into();
        }
    }
    items.push(serde_json::json!({"kind": "assistant", "id": "now", "text": "", "thinking": "Reading on", "streaming": true, "at": 1_700_009_000_000u64}));
    s.load_record(&record.to_string());
    s.session = Some(crate::session::Session::recorded("http://127.0.0.1:9", "long-run", record));
    crate::TRANSCRIPT_OFFSET_Y.with(|offset| offset.set(0.0));
    crate::FROM_END.with(|end| end.set(0.0));
    let mut rt = Runtime::new(s, crate::view, (1100.0, 900.0), rune::Env::new(true, 1.0));
    rt.update(|s, tx| { assert!(s.turns.last().unwrap().running, "the live run streams"); s.apply_stream(tx); });
    settle(&mut rt, 90);
    rt
}

fn stream(rt: &mut Runtime<State>, item: &str, field: &str, words: &str) {
    rt.update(|s, tx| {
        assert!(s.session.as_mut().unwrap().apply_event(&serde_json::json!({"type": "delta", "itemId": item, "field": field, "append": words})));
        s.apply_stream(tx);
    });
}

/// The stretch holding the streaming thought "now-thought".
fn live_key(rt: &Runtime<State>) -> String {
    let run = rt.state.turns[0].process.as_ref().unwrap();
    stretches(run).into_iter().find_map(|row| {
        run.steps.get(row.steps.clone()).is_some_and(|steps| steps.iter().any(|step| matches!(step, crate::model::Step::Thought { id, .. } if id == "now-thought"))).then_some(row.key)
    }).expect("the live stretch holds the streaming thought")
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
fn a_call_whose_time_alone_is_corrected_draws_the_new_time() {
    let mut rt = chat(40);
    let before = versions(&rt.state);
    rt.update(|s, _| {
        let tool = s.source[0].process.iter_mut().find_map(|item| match item {
            awui_view::turns::ChatItem::Tool(tool) if tool.id == "t5" => Some(tool),
            _ => None,
        }).unwrap();
        tool.ended_at = Some(tool.at.unwrap() + 95_000.0);
    });
    let changed: Vec<String> = before.into_iter().zip(versions(&rt.state)).filter(|(a, b)| a.1 != b.1).map(|(a, _)| a.0).collect();
    assert_eq!(changed, [format!("{RUN}-seg3")], "only the stretch holding the call is drawn again");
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

#[test]
fn a_streamed_word_updates_only_its_stretch_and_the_screen() {
    let mut rt = live_chat(40);
    let key = live_key(&rt);
    let outer_before = rt.state.transcript_rows().row_version(0, crate::transcript_rows::Part::Process);
    let before = versions(&rt.state);
    stream(&mut rt, "now", "thinking", " alpha");
    rt.frame(DT);
    let changed: Vec<String> = before.into_iter().zip(versions(&rt.state)).filter(|(a, b)| a.1 != b.1).map(|(a, _)| a.0).collect();
    assert_eq!(changed, [key.clone()], "a word rebuilds only the stretch it streams in");
    assert_eq!(rt.state.transcript_rows().row_version(0, crate::transcript_rows::Part::Process), outer_before, "the run's outer row holds");
    assert!(shows(&rt, "Reading on alpha"), "the streamed word is on screen");

    // A reply's word rebuilds only that reply's row; the live stretch keeps its memo.
    let reply = "interim-a38-reply";
    let before = versions(&rt.state);
    stream(&mut rt, "a38", "text", " replyword");
    rt.frame(DT);
    let changed: Vec<String> = before.into_iter().zip(versions(&rt.state)).filter(|(a, b)| a.1 != b.1).map(|(a, _)| a.0).collect();
    assert_eq!(changed, [reply.to_string()], "a reply word rebuilds only its reply row");
    assert!(shows(&rt, "replyword"), "the reply word is on screen");

    // A tool's output streams into the live stretch only, and its opened body shows the new line.
    rt.update(|s, _| { s.open.insert("call-t39".into()); });
    rt.frame(DT);
    settle(&mut rt, 4);
    let before = versions(&rt.state);
    stream(&mut rt, "t39", "output", "\nstreamed tool line");
    rt.frame(DT);
    let changed: Vec<String> = before.into_iter().zip(versions(&rt.state)).filter(|(a, b)| a.1 != b.1).map(|(a, _)| a.0).collect();
    assert_eq!(changed, [key], "tool output rebuilds only its stretch");
    assert!(shows(&rt, "streamed tool line"), "the streamed tool output is on screen");
}

#[test]
fn settling_a_thought_only_stretch_changes_its_shape() {
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    s.player.no_stream = true;
    let mut record = crate::perf_bench_tests::agent_record(40);
    record["status"] = "running".into();
    let items = record["items"].as_array_mut().unwrap();
    while items.last().is_some_and(|item| item["id"].as_str() != Some("a38")) { items.pop(); }
    items.push(serde_json::json!({"kind": "assistant", "id": "now", "text": "", "thinking": "Reading on", "streaming": true, "at": 1_700_009_000_000u64}));
    s.load_record(&record.to_string());
    s.session = Some(crate::session::Session::recorded("http://127.0.0.1:9", "long-run", record));
    crate::TRANSCRIPT_OFFSET_Y.with(|offset| offset.set(0.0));
    crate::FROM_END.with(|end| end.set(0.0));
    let mut rt = Runtime::new(s, crate::view, (1100.0, 900.0), rune::Env::new(true, 1.0));
    rt.update(|s, tx| { assert!(s.turns.last().unwrap().running); s.apply_stream(tx); });
    settle(&mut rt, 90);
    let live = live_key(&rt);
    assert_eq!(live, format!("{RUN}-seg20"));
    assert!(mounted(&rt).contains(&live), "the live thought-only stretch is laid out: {:?}", mounted(&rt));

    // The run settles with the final answer: the same thought-only stretch becomes the untouched inline shape.
    rt.update(|s, tx| {
        let session = s.session.as_mut().unwrap();
        session.value["status"] = "idle".into();
        let items = session.value["items"].as_array_mut().unwrap();
        for item in items.iter_mut() { if item["id"] == "now" { item["streaming"] = false.into(); } }
        items.push(serde_json::json!({"kind": "assistant", "id": "end", "text": "All done.", "thinking": "", "streaming": false, "at": 1_700_009_001_000u64}));
        let record = session.value.to_string();
        s.load_record(&record);
        s.apply_stream(tx);
        assert!(!s.turns.last().unwrap().running);
    });
    rt.frame(DT);
    settle(&mut rt, 20);
    let run = rt.state.turns[0].process.as_ref().unwrap();
    let keys: Vec<String> = stretches(run).into_iter().map(|row| row.key).collect();
    assert!(keys.contains(&format!("{RUN}-seg20-inline")), "the settled thought-only stretch is inline: {keys:?}");
    assert!(!keys.contains(&format!("{RUN}-seg20")), "its old card key is gone");
    assert!(shows(&rt, "Reading on"), "the settled thought still reads on screen");
}

fn percentile(sorted: &[f64], q: f64) -> f64 {
    if sorted.is_empty() { return 0.0; }
    sorted[(((sorted.len() - 1) as f64) * q).round() as usize]
}

#[test]
#[ignore]
fn perf_streamed_word_by_run_length() {
    for calls in [160usize, 640, 1600] {
        let mut rt = live_chat(calls);
        let (mut updates, mut frames, mut totals) = (Vec::new(), Vec::new(), Vec::new());
        // One warm token first, so the first render's re-key and initial mount are not in the sample.
        stream(&mut rt, "now", "thinking", " warm");
        rt.frame(DT);
        for i in 0..30 {
            let t0 = std::time::Instant::now();
            stream(&mut rt, "now", "thinking", &format!(" word{i}"));
            let updated = t0.elapsed().as_secs_f64() * 1000.0;
            let t1 = std::time::Instant::now();
            rt.frame(DT);
            let framed = t1.elapsed().as_secs_f64() * 1000.0;
            updates.push(updated);
            frames.push(framed);
            totals.push(updated + framed);
        }
        for list in [&mut updates, &mut frames, &mut totals] { list.sort_by(f64::total_cmp); }
        println!("{calls:>4} calls: update p50={:.3} p95={:.3}  frame p50={:.3} p95={:.3}  total p50={:.3} p95={:.3} ms",
            percentile(&updates, 0.5), percentile(&updates, 0.95),
            percentile(&frames, 0.5), percentile(&frames, 0.95),
            percentile(&totals, 0.5), percentile(&totals, 0.95));
    }
}
