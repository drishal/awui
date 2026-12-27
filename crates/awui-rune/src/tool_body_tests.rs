//! Runtime proof for CHAT-06a's command body: a running test command draws its
//! meter under the row (count, failed stretch, current test) and the terminal's
//! blinking cursor in its body; a failed run colours only its FAIL/× lines.

use rune::Runtime;

use crate::State;

fn runtime(turn: crate::model::Turn) -> Runtime<State> {
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    s.open.insert("proc-p1".to_string());
    s.player.no_stream = true;
    // No poll hook: nothing re-folds over these turns.
    s.turns = vec![turn];
    s.ledger.merge(&mut s.turns_drawn, &s.turns.clone());
    Runtime::new(s, crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0))
}

fn by_key<'a>(elements: &'a [rune::ElementInfo], key: &str) -> &'a rune::ElementInfo {
    elements.iter().find(|e| e.key.as_deref() == Some(key)).unwrap_or_else(|| panic!("{key} is drawn"))
}

fn by_text<'a>(elements: &'a [rune::ElementInfo], text: &str) -> &'a rune::ElementInfo {
    elements.iter().find(|e| e.text.as_deref() == Some(text)).unwrap_or_else(|| panic!("\"{text}\" is drawn"))
}

fn set_output(turn: &mut crate::model::Turn, call_id: &str, output: &str) {
    if let Some(process) = &mut turn.process {
        for step in &mut process.steps {
            if let crate::model::Step::Tool(call) = step {
                if call.id == call_id {
                    call.output = output.to_string();
                }
            }
        }
    }
}

#[test]
fn running_test_command_shows_its_meter_and_cursor() {
    let mut turn = crate::fixture::running();
    set_output(&mut turn, "t3", "Running 12 tests using 2 workers\n[3/12] [p] › a.spec.ts › pays (1.2s)\n × 4 [p] › a.spec.ts › breaks\n");
    let mut rt = runtime(turn);
    rt.state.open.insert("call-t3".to_string());
    rt.frame(0.0);
    rt.frame(0.0);
    let elements = rt.elements();
    // The meter sits under the row: done over announced, one failure, the test running now.
    let track = by_key(&elements, "test-meter-track");
    assert_eq!(track.role, "progressbar");
    assert_eq!(track.label.as_deref(), Some("Tests: 4 of 12 tests, 1 failed"));
    assert_eq!(by_key(&elements, "test-meter-done").text.as_deref(), Some("4"));
    assert_eq!(by_key(&elements, "test-meter-failed").text.as_deref(), None, "the failed row carries no text itself");
    let failed_word = by_text(&elements, "1 failed");
    assert_eq!(failed_word.text_color, Some(rt.state.theme.danger));
    let now = by_key(&elements, "test-meter-now");
    assert_eq!(now.text.as_deref(), Some("[p] › a.spec.ts › breaks"));
    // The fill ends where the failures begin: passed share, then the red stretch, then the rest.
    let fill = by_key(&elements, "test-meter-fill");
    let fail = by_key(&elements, "test-meter-fail");
    assert!(fill.rect[0] < fail.rect[0], "the red stretch follows the fill");
    assert!(fail.rect[2] > 0.0 && fail.rect[2] < track.rect[2], "the failed stretch is part of the track");
    assert_eq!(fail.fill, rt.state.theme.danger);
    // The body's cursor is the web's 7 px block in the quiet ink, and no "Running…" word remains.
    let cursor = by_key(&elements, "term-cursor");
    assert_eq!(cursor.rect[2], 7.0);
    assert_eq!(cursor.fill, rt.state.theme.text_2);
    assert!(!elements.iter().any(|e| e.text.as_deref() == Some("Running…")), "the cursor says it is running");
    // No blank bands: the meter sits flush under the head (2 px top padding, nothing reserved
    // between), and the output's first line starts at the box's own 8 px top padding — the
    // copy action rides in the corner instead of reserving a row above the lines.
    let head = by_key(&elements, "call-t3-head");
    let meter = by_key(&elements, "test-meter");
    assert!(meter.rect[1] - (head.rect[1] + head.rect[3]) <= 3.0, "no band between head and meter: {}", meter.rect[1] - (head.rect[1] + head.rect[3]));
    let block = by_key(&elements, "output-block");
    let first = by_key(&elements, "out-head-0");
    assert!(first.rect[1] - block.rect[1] <= 9.0, "first line at the box padding: {}", first.rect[1] - block.rect[1]);
    let actions = by_key(&elements, "output-actions");
    assert_eq!(actions.rect[1], first.rect[1], "the copy action shares the first line's band");
    assert!((actions.rect[0] + actions.rect[2] - (block.rect[0] + block.rect[2]) + 10.0).abs() <= 1.5, "the copy action sits 10 px inside the box's right edge");
}

/// The recorded showcase chat, opened on the named calls (the source-backed body path).
fn record_runtime(open: &[&str]) -> Runtime<State> {
    record_runtime_sized(open, 1280.0)
}

fn record_runtime_sized(open: &[&str], width: f32) -> Runtime<State> {
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    s.load_record(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/showcase.json")));
    for turn in &s.turns {
        if let Some(process) = &turn.process {
            for step in &process.steps {
                if let crate::model::Step::Tool(call) = step {
                    if open.contains(&call.id.as_str()) {
                        s.open.insert(format!("proc-{}", process.id));
                        s.open.insert(format!("call-{}", call.id));
                    }
                }
            }
        }
    }
    // A tall window: the recorded turn's rows all sit inside the viewport, clickable.
    Runtime::new(s, crate::view, (width, 1800.0), rune::Env::new(true, 1.0))
}

#[test]
fn read_link_names_its_range_and_opens_the_file_viewer() {
    let mut rt = record_runtime(&["show-5"]);
    rt.frame(0.0);
    rt.frame(0.0);
    let elements = rt.elements();
    let link = by_key(&elements, "file-link-show-5");
    assert_eq!(link.text.as_deref(), Some("src/net.ts"));
    assert_eq!(link.role, "button");
    assert_eq!(link.label.as_deref(), Some("Open src/net.ts, lines 1–20"));
    assert_eq!(by_key(&elements, "read-range").text.as_deref(), Some("lines 1–20"));
    rt.click_by_role("button", "Open src/net.ts, lines 1–20");
    rt.frame(0.0);
    match rt.state.file_open.as_ref() {
        Some(crate::FileOpen::File(file)) => assert_eq!(file.path(), "src/net.ts"),
        _ => panic!("the viewer opened the read file"),
    }
}

#[test]
fn web_url_is_a_link_and_the_command_body_shows_its_chip() {
    let mut rt = record_runtime(&["show-6", "show-3"]);
    rt.frame(0.0);
    rt.frame(0.0);
    let elements = rt.elements();
    let link = by_key(&elements, "web-link");
    assert_eq!(link.text.as_deref(), Some("https://example.com/docs/listen"));
    assert_eq!(link.role, "button");
    assert_eq!(link.label.as_deref(), Some("Open https://example.com/docs/listen"));
    assert_eq!(link.text_color, Some(rt.state.theme.link));
    // The recorded command: its timeout is a quiet chip, its prompt takes the ok ink.
    let chip = by_key(&elements, "chip-timeout 120");
    assert_eq!(chip.help.as_deref(), Some("timeout: 120"));
    by_text(&elements, "timeout 120");
    let prompt = by_key(&elements, "term-prompt");
    assert_eq!(prompt.text.as_deref(), Some("$"));
    assert_eq!(prompt.text_color, Some(rt.state.theme.ok));
    assert_eq!(by_key(&elements, "command-line").text.as_deref(), Some("npm test -- --run tool-diff"));
    assert!(!elements.iter().any(|e| e.text.as_deref() == Some("Arguments")), "the chips replaced the argument rows");
    // The terminal's output starts one gap below the command line: no actions band between.
    let command = by_key(&elements, "command-line");
    let first = by_key(&elements, "out-head-0");
    assert!(first.rect[1] - (command.rect[1] + command.rect[3]) <= 9.0, "output follows the command line: {}", first.rect[1] - (command.rect[1] + command.rect[3]));
}

#[test]
fn read_json_stays_plain_while_a_generic_calls_json_is_a_tree() {
    let mut rt = record_runtime(&["show-5", "show-8"]);
    // The read's file happens to be JSON today; the web still draws it as text.
    for web in rt.state.source.iter_mut() {
        for item in web.process.iter_mut().chain(web.work_after.iter_mut()) {
            if let awui_view::turns::ChatItem::Tool(tool) = item {
                if tool.id == "show-5" {
                    tool.output = "{\"a\": 1}".into();
                }
            }
        }
    }
    rt.frame(0.0);
    rt.frame(0.0);
    let elements = rt.elements();
    assert!(!elements.iter().any(|e| e.key.as_deref() == Some("output-show-5")), "a read never trees its output");
    by_text(&elements, "{\"a\": 1}");
    assert!(elements.iter().any(|e| e.key.as_deref() == Some("output-show-8")), "the generic MCP result stays a tree");
}

#[test]
fn failed_test_lines_take_danger_ink_and_plain_lines_do_not() {
    let mut turn = crate::fixture::failed();
    set_output(&mut turn, "t2", " FAIL tests/tool-diff.test.ts > adds numbers\n × flaky thing\n      Tests  2 failed | 3 passed (5)\n");
    let mut rt = runtime(turn);
    rt.state.open.insert("call-t2".to_string());
    rt.frame(0.0);
    rt.frame(0.0);
    let elements = rt.elements();
    let danger = by_text(&elements, " FAIL tests/tool-diff.test.ts > adds numbers");
    assert_eq!(danger.text_color, Some(rt.state.theme.danger));
    let cross = by_text(&elements, " × flaky thing");
    assert_eq!(cross.text_color, Some(rt.state.theme.danger));
    let summary = by_text(&elements, "      Tests  2 failed | 3 passed (5)");
    assert_eq!(summary.text_color, Some(rt.state.theme.text_2));
    assert!(!elements.iter().any(|e| e.key.as_deref() == Some("term-cursor")), "a settled call has no cursor");
    assert!(!elements.iter().any(|e| e.key.as_deref() == Some("test-meter-track")), "a settled call has no meter");
}

#[test]
fn at_phone_width_the_sentence_keeps_its_line_and_the_fact_drops_below() {
    let mut rt = record_runtime_sized(&["show-4"], 390.0);
    rt.frame(0.0);
    rt.frame(0.0);
    let elements = rt.elements();
    // One text element carries the whole sentence (it ellipsises once, never word by word)…
    let sentence = by_text(&elements, "Searched for listen\\( in src");
    assert!(sentence.rect[2] >= 150.0, "the label keeps a wide first line: {}", sentence.rect[2]);
    // …and the fact gives way below it, right-aligned on the head's 12 px inset.
    let fact = by_text(&elements, "2 results in 2 files");
    assert!(fact.rect[1] > sentence.rect[1] + sentence.rect[3], "the fact sits under the sentence");
    let head = by_key(&elements, "call-show-4-head");
    let right_inset = head.rect[0] + head.rect[2] - (fact.rect[0] + fact.rect[2]);
    assert!((right_inset - 12.0).abs() <= 1.5, "the fact hugs the head's right inset: {right_inset}");
    // The command row's sentence likewise keeps its full first line at this width.
    let ran = by_text(&elements, "Ran npm test -- --run tool-diff");
    assert!(ran.rect[2] >= 150.0, "the command label is not crushed by 5 passed: {}", ran.rect[2]);
}

#[test]
fn zen_phone_keeps_the_test_count_out_of_zero_width_space() {
    let mut rt = record_runtime_sized(&["show-3"], 390.0);
    rt.state.appearance.tool_style = Some(awui_client::ToolStyle::Zen);
    rt.frame(0.0);
    rt.frame(0.0);
    let elements = rt.elements();
    let count = by_text(&elements, "5 passed");
    assert!(count.rect[2] > 40.0, "a quiet outcome stays legible: {count:?}");
}

#[test]
fn failed_test_lines_take_danger_ink_and_a_done_failure_keeps_its_test_name() {
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    s.load_record(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/testrun.json")));
    let mut rt = Runtime::new(s, crate::view, (1280.0, 900.0), rune::Env::new(true, 1.0));
    rt.frame(0.0);
    rt.frame(0.0);
    let elements = rt.elements();
    assert!(elements.iter().any(|e| e.text.as_deref().is_some_and(|text| text.contains("keeps the order of two lists"))), "a settled failing test retains its name");
    assert!(elements.iter().any(|e| e.key.as_deref() == Some("failed")), "an outcome failure has the quiet failure icon");
    assert!(elements.iter().any(|e| e.key.as_deref() == Some("fact") && e.text.as_deref().is_some_and(|text| text.contains("1 failed"))), "the tally agrees");
}

#[test]
fn opened_calls_keep_their_failure_reason_only_in_the_body() {
    let mut turn = crate::fixture::failed();
    set_output(&mut turn, "t2", "boom");
    let mut rt = runtime(turn);
    rt.state.open.insert("call-t2".to_string());
    rt.frame(0.0);
    rt.frame(0.0);
    assert!(rt.elements().iter().all(|e| !e.path.ends_with("call-t2/sentence") || e.text.as_deref().is_none_or(|text| !text.contains("boom"))), "the head no longer repeats the body's failure");
}

/// A command's stopwatch sits by its timeout and moves on its own each second, though nothing else in the row changes; a
/// shut row says no time; a settled call keeps the time it took.
#[test]
fn a_running_command_wears_a_stopwatch_beside_its_timeout() {
    let now = crate::wall_ms();
    let call = |id: &str, status: &str, at: f64, ended: Option<f64>| {
        let mut item = serde_json::json!({"id":id,"kind":"tool","name":"Bash","category":"command","toolKind":"command","status":status,
            "args":"{\"command\":\"npm test\",\"timeout\":560000}","paths":[],"output":"","summary":"npm test","truncated":false,"at":at});
        if let Some(ended) = ended { item["endedAt"] = serde_json::json!(ended); }
        item
    };
    let record = serde_json::json!({"items":[
        {"id":"u","kind":"user","text":"test it","at":now - 90_000.0},
        call("w1", "done", now - 80_000.0, Some(now - 75_800.0)),
        call("w2", "running", now - 72_000.0, None)
    ],"title":"watch","status":"running","pending":[]}).to_string();
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    s.load_record(&record);
    let folds: Vec<String> = s.turns.iter().filter_map(|turn| turn.process.as_ref()).map(|process| format!("proc-{}", process.id)).collect();
    s.open.extend(folds);
    s.open.insert("call-w2".into());
    let mut rt = Runtime::new(s, crate::view, (1280.0, 1200.0), rune::Env::new(true, 1.0));
    // The window's own update loop: a second passing is what redraws the row.
    rt.poll = Some(crate::poll);
    for _ in 0..3 { rt.frame(0.0); }
    let label = |rt: &Runtime<State>| by_key(&rt.elements(), "stopwatch").label.clone().unwrap_or_default();
    let elements = rt.elements();
    let (watch, timeout) = (by_key(&elements, "stopwatch"), by_key(&elements, "chip-timeout 560000"));
    assert!(watch.rect[0] + watch.rect[2] <= timeout.rect[0], "left of the timeout");
    assert!((watch.rect[1] + watch.rect[3] / 2.0 - timeout.rect[1] - timeout.rect[3] / 2.0).abs() < 0.6, "on its line");
    assert!((watch.rect[3] - timeout.rect[3]).abs() < 0.6, "and as tall: {} vs {}", watch.rect[3], timeout.rect[3]);
    let first = label(&rt);
    assert!(first.starts_with("Running for 1m 1"), "{first}");
    assert_eq!(elements.iter().filter(|e| e.key.as_deref() == Some("tool-time")).count(), 0, "no row says a time: the shut call's is hidden, the open one's is the stopwatch");
    std::thread::sleep(std::time::Duration::from_millis(1_050));
    for _ in 0..3 { rt.frame(0.35); }
    assert_ne!(label(&rt), first, "a second later the stopwatch has moved");
    // What redraws a quiet command in the live window is the poll calling the new second a change, and only the once.
    let poll = |rt: &mut Runtime<State>| { let mut changed = false; rt.update(|s, tx| changed = crate::poll(s, 5.0, tx)); changed };
    let second = || (crate::wall_ms() / 1000.0) as u64;
    let quiet = (0..400).find(|_| { let at = second(); !poll(&mut rt) && second() == at });
    assert!(quiet.is_some(), "with nothing new, the poll settles");
    std::thread::sleep(std::time::Duration::from_millis(1_005));
    assert!(poll(&mut rt), "a new second is a change while a call runs");

    rt.update(|s, _| { s.open.insert("call-w1".into()); s.open.remove("call-w2"); });
    for _ in 0..3 { rt.frame(0.35); }
    assert_eq!(label(&rt), "Took 4.2s");
}

/// A call with no timeout to stand beside says its time on its own row, and only while it is open.
#[test]
fn a_call_that_is_not_a_command_says_its_time_only_while_open() {
    let now = crate::wall_ms();
    let record = serde_json::json!({"items":[
        {"id":"u","kind":"user","text":"read it","at":now - 90_000.0},
        {"id":"r1","kind":"tool","name":"Read","category":"read","toolKind":"read","status":"done","args":"{\"file_path\":\"a.ts\"}","paths":["a.ts"],"output":"one\n","summary":"a.ts","truncated":false,"at":now - 80_000.0,"endedAt":now - 75_800.0},
        {"id":"r2","kind":"tool","name":"Read","category":"read","toolKind":"read","status":"done","args":"{\"file_path\":\"b.ts\"}","paths":["b.ts"],"output":"two\n","summary":"b.ts","truncated":false,"at":now - 70_000.0,"endedAt":now - 67_000.0}
    ],"title":"read","status":"idle","pending":[]}).to_string();
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    s.load_record(&record);
    let folds: Vec<String> = s.turns.iter().filter_map(|turn| turn.process.as_ref()).map(|process| format!("proc-{}", process.id)).collect();
    s.open.extend(folds);
    let mut rt = Runtime::new(s, crate::view, (1280.0, 1200.0), rune::Env::new(true, 1.0));
    let times = |rt: &Runtime<State>| rt.elements().iter().filter(|e| e.key.as_deref() == Some("tool-time")).count();
    for _ in 0..3 { rt.frame(0.35); }
    assert_eq!(times(&rt), 0, "shut rows say no time");
    rt.update(|s, _| { s.open.insert("call-r1".into()); });
    for _ in 0..3 { rt.frame(0.35); }
    assert_eq!(times(&rt), 1, "the opened one does");
}
