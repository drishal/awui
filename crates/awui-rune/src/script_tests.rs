//! Runtime proof for CHAT-06c's codemode script body (`ScriptBody.tsx`): the
//! recorded `codemode` chat draws its four inner calls with state words, times
//! and the ENOENT error; its 13-line source folds at ten behind "Show all 13
//! lines" and opens from that button; console and the two returned values keep
//! their sections. A generated script past both folds shows the newest eight
//! calls behind "Show 4 earlier calls", the dropped note only once opened, the
//! incomplete note, and its diff on the shared renderer. Empty, failed and
//! running scripts with nothing else draw the web's three fallbacks.

use rune::Runtime;

use crate::State;

fn by_key<'a>(elements: &'a [rune::ElementInfo], key: &str) -> &'a rune::ElementInfo {
    elements.iter().find(|e| e.key.as_deref() == Some(key)).unwrap_or_else(|| panic!("{key} is drawn"))
}

fn by_text<'a>(elements: &'a [rune::ElementInfo], text: &str) -> &'a rune::ElementInfo {
    elements.iter().find(|e| e.text.as_deref() == Some(text)).unwrap_or_else(|| panic!("\"{text}\" is drawn"))
}

fn has_key(elements: &[rune::ElementInfo], key: &str) -> bool {
    elements.iter().any(|e| e.key.as_deref() == Some(key))
}

fn has_text(elements: &[rune::ElementInfo], text: &str) -> bool {
    elements.iter().any(|e| e.text.as_deref() == Some(text))
}

fn contains(elements: &[rune::ElementInfo], text: &str) -> bool {
    elements.iter().any(|e| e.text.as_deref().is_some_and(|part| part.contains(text)))
}

/// A record opened on its script call (`proc-…` and `call-…` in the open set).
fn record_runtime(record: &str, call_id: &str) -> Runtime<State> {
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    s.load_record(record);
    for turn in &s.turns {
        if let Some(process) = &turn.process {
            if process.steps.iter().any(|step| matches!(step, crate::model::Step::Tool(call) if call.id == call_id)) {
                s.open.insert(format!("proc-{}", process.id));
                s.open.insert(format!("call-{call_id}"));
            }
        }
    }
    Runtime::new(s, crate::view, (1280.0, 2400.0), rune::Env::new(true, 1.0))
}

const CODEMODE: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/codemode.json"));

/// A script of several kinds leads with a glyph for each: they keep the row's own inset and stay clear of its words.
#[test]
fn a_mixed_scripts_glyphs_stay_inside_the_card_and_off_its_words() {
    let mut rt = record_runtime(CODEMODE, "fake-codemode-1");
    for _ in 0..3 { rt.frame(0.0); }
    let elements = rt.elements();
    let row = by_key(&elements, "call-fake-codemode-1").rect;
    let kinds = elements.iter().find(|e| e.key.as_deref() == Some("kinds") && e.rect[1] >= row[1] && e.rect[1] < row[1] + 40.0).expect("the script's glyphs").rect;
    assert!(kinds[0] >= row[0] + 9.5, "glyphs {kinds:?} in row {row:?}");
    let words = elements.iter().filter(|e| e.text.is_some() && e.rect[1] < kinds[1] + kinds[3] && e.rect[1] + e.rect[3] > kinds[1] && e.rect[0] >= kinds[0] + 20.0)
        .map(|e| e.rect[0]).fold(f32::MAX, f32::min);
    assert!(kinds[0] + kinds[2] <= words, "glyphs {kinds:?} run into words at {words}");
}

#[test]
fn the_recorded_script_draws_calls_source_fold_console_and_returns() {
    let mut rt = record_runtime(CODEMODE, "fake-codemode-1");
    rt.frame(0.0);
    rt.frame(0.0);
    let elements = rt.elements();
    // The header's lead summarizes the script's three inner families, not generic braces.
    for key in ["stack-0", "stack-1", "stack-2"] {
        let glyph = by_key(&elements, key);
        assert_eq!(glyph.rect[2], 13.0, "{key} is one of the inner-kind glyphs");
        assert!(glyph.rect[0] < by_text(&elements, "Searched for 1 pattern, read 2 files, ran 1 command").rect[0], "{key} precedes the sentence");
    }
    // Four inner calls, each named by its sentence and state word.
    for i in 0..4 {
        assert!(has_key(&elements, &format!("script-call-{i}")), "inner call {i} is drawn");
    }
    assert!(by_key(&elements, "script-call-0").label.as_deref().unwrap_or("").ends_with(", done"), "call 0 done: {:?}", by_key(&elements, "script-call-0").label);
    assert!(by_key(&elements, "script-call-2").label.as_deref().unwrap_or("").ends_with(", failed"), "call 2 failed");
    assert!(by_key(&elements, "script-call-3").label.as_deref().unwrap_or("").ends_with(", stopped"), "call 3 stopped");
    // Times: milliseconds where quick, the word itself for the stopped call.
    assert_eq!(by_key(&elements, "script-call-time-0").text.as_deref(), Some("42ms"));
    assert_eq!(by_key(&elements, "script-call-time-2").text.as_deref(), Some("1ms"));
    assert_eq!(by_key(&elements, "script-call-time-3").text.as_deref(), Some("stopped"));
    // The failed read's reason, in the danger ink under its sentence.
    let error = by_key(&elements, "script-call-error-2");
    assert_eq!(error.text.as_deref(), Some("ENOENT: no such file or directory, open 'tests/unit/session-order.test.ts'"));
    assert_eq!(error.text_color, Some(rt.state.theme.danger));
    // The source: comment first, folded at ten lines of thirteen.
    let first = by_key(&elements, "script-source-line-0");
    assert_eq!(first.text.as_deref(), Some("// Find where the session list is sorted, then check its tests"));
    assert!(has_key(&elements, "script-source-line-9"), "the tenth line is drawn");
    assert!(!has_key(&elements, "script-source-line-10"), "the eleventh line waits behind the fold");
    assert!(!has_text(&elements, "return [summary, \"done\"];"), "the last line waits behind the fold");
    let more = by_key(&elements, "script-source-more");
    assert_eq!(more.role, "button");
    assert_eq!(more.label.as_deref(), Some("Show all 13 lines"));
    // Console and returned values keep their sections; no Pi report header survives.
    assert_eq!(by_text(&elements, "matches: 1").text_color, Some(rt.state.theme.text_2));
    assert!(has_text(&elements, "1 of 2") && has_text(&elements, "2 of 2"), "both returned parts are numbered");
    assert!(!elements.iter().any(|e| e.text.as_deref().is_some_and(|t| t.contains("Wall time"))), "Pi's report header is gone");

    // The fold button opens the rest of the source.
    rt.click_by_role("button", "Show all 13 lines");
    assert!(rt.state.is_open("script-source-fake-codemode-1"), "the source fold opened");
    rt.frame(0.0);
    rt.frame(0.0);
    rt.frame(0.0);
    let elements = rt.elements();
    assert!(has_key(&elements, "script-source-line-12"), "every source line is drawn once opened");
    assert!(has_text(&elements, "return [summary, \"done\"];"), "the last line is drawn once opened");
}

fn codex_record() -> String {
    serde_json::json!({
        "items": [
            {"id": "u-exec", "kind": "user", "text": "check the branch"},
            {"id": "exec-1", "kind": "tool", "name": "exec", "category": "command", "toolKind": "script", "status": "done", "exitCode": 0,
             "args": "text(await tools.exec_command({cmd:`git status -sb`}))\n", "paths": [], "output": "* rust...origin/rust\n", "summary": "git status -sb", "truncated": false,
             "script": {"calls": [{"id": "exec:1", "name": "exec_command", "category": "command", "args": "{\"cmd\":\"git status -sb\"}", "summary": "git status -sb", "paths": [], "status": "done", "durationMs": 5700}]}},
            {"id": "a-exec", "kind": "assistant", "text": "Checked."}
        ],
        "title": "codex script", "status": "idle", "pending": []
    }).to_string()
}

#[test]
fn a_codex_exec_draws_the_existing_script_card_not_a_raw_input_row() {
    let mut rt = record_runtime(&codex_record(), "exec-1");
    rt.frame(0.0);
    rt.frame(0.0);
    let elements = rt.elements();
    assert!(elements.iter().any(|e| e.text.as_deref() == Some("Ran git status -sb")));
    assert!(elements.iter().any(|e| e.text.as_deref().is_some_and(|text| text.contains("Run git status -sb") || text.contains("Ran git status -sb"))));
    assert_eq!(by_key(&elements, "script-call-time-0").text.as_deref(), Some("5.7s"));
    assert!(contains(&elements, "* rust...origin/rust"), "the command's own text is the returned value");
    assert!(contains(&elements, "text(await tools.exec_command({cmd:`git status -sb`}))"), "the source draws, not input: …");
    assert!(!elements.iter().any(|e| e.text.as_deref().is_some_and(|text| text.contains("Script completed") || text.contains("chunk_id"))));
}

fn many_record() -> String {
    use serde_json::json;
    let calls: Vec<_> = (1..=12).map(|n| json!({
        "id": format!("script-1/{n}"), "name": "read", "category": "read",
        "args": format!("{{\"path\":\"src/file{n}.ts\"}}"), "summary": format!("src/file{n}.ts"),
        "paths": [format!("src/file{n}.ts")], "status": "done", "durationMs": 4,
    })).collect();
    json!({
        "items": [
            {"id": "u-script", "kind": "user", "text": "run a script"},
            {"id": "script-1", "kind": "tool", "name": "codemode", "category": "other", "toolKind": "script", "status": "done",
             "args": "{\"code\":\"const a = 1;\\nreturn a;\"}", "paths": [], "output": "done", "summary": "", "truncated": false,
             "script": {"calls": calls, "dropped": 5, "incomplete": true},
             "diff": {"added": 1, "removed": 1, "lines": [
                 {"kind": "hunk", "text": "src/a.ts"},
                 {"kind": "del", "line": 3, "text": "const mode = \"old\";"},
                 {"kind": "add", "line": 3, "text": "const mode = \"new\";"},
             ]}},
            {"id": "a-script", "kind": "assistant", "text": "Done."}
        ],
        "title": "script many", "status": "idle", "pending": []
    }).to_string()
}

#[test]
fn a_long_script_folds_calls_shows_dropped_and_incomplete_and_draws_its_diff() {
    let mut rt = record_runtime(&many_record(), "script-1");
    rt.frame(0.0);
    rt.frame(0.0);
    let elements = rt.elements();
    // Newest eight calls: indexes 4..12. The four earlier wait behind the button.
    assert!(!has_key(&elements, "script-call-0"), "the earliest call waits behind the fold");
    assert!(!has_key(&elements, "script-call-3"), "the fourth call waits behind the fold");
    assert!(has_key(&elements, "script-call-4"), "the ninth call is the first shown");
    assert!(has_key(&elements, "script-call-11"), "the newest call is shown");
    let more = by_key(&elements, "script-calls-more");
    assert_eq!(more.role, "button");
    assert_eq!(more.label.as_deref(), Some("Show 4 earlier calls"));
    // The dropped note waits for the fold to open; the incomplete note does not.
    assert!(!has_text(&elements, "5 earlier calls not kept"), "dropped waits behind the fold");
    assert!(has_text(&elements, "Pi recorded only some of this script's calls"), "the incomplete note is drawn");
    // The diff its edits made, on the shared renderer (hunk, gutter, marks).
    assert!(has_key(&elements, "diff"), "the script diff block is drawn");
    assert_eq!(by_key(&elements, "diff-text-2").text.as_deref(), Some("const mode = \"new\";"));

    rt.click_by_role("button", "Show 4 earlier calls");
    assert!(rt.state.is_open("script-calls-script-1"), "the calls fold opened");
    rt.frame(0.0);
    rt.frame(0.0);
    rt.frame(0.0);
    let elements = rt.elements();
    assert!(has_key(&elements, "script-call-0"), "every call is drawn once opened");
    assert!(has_text(&elements, "5 earlier calls not kept"), "the dropped note appears once opened");
}

fn bare_script_record(status: &str, output: &str) -> String {
    serde_json::json!({
        "items": [
            {"id": "u-bare", "kind": "user", "text": "bare script"},
            {"id": "bare-1", "kind": "tool", "name": "codemode", "category": "other", "toolKind": "script", "status": status,
             "args": "", "paths": [], "output": output, "summary": "", "truncated": false,
             "script": {"calls": []}},
            {"id": "a-bare", "kind": "assistant", "text": "Done."}
        ],
        "title": "bare script", "status": "idle", "pending": []
    }).to_string()
}

#[test]
fn a_script_with_nothing_else_draws_the_webs_fallbacks() {
    // Done and empty: Returned "(nothing)".
    let mut rt = record_runtime(&bare_script_record("done", ""), "bare-1");
    rt.frame(0.0);
    rt.frame(0.0);
    let elements = rt.elements();
    assert_eq!(by_text(&elements, "(nothing)").text_color, Some(rt.state.theme.muted));
    assert!(has_text(&elements, "Returned"), "the empty fallback keeps its section word");

    // Failed and wordless beyond its output: Error with the output, or "(no output)".
    let mut rt = record_runtime(&bare_script_record("error", ""), "bare-1");
    rt.frame(0.0);
    rt.frame(0.0);
    let elements = rt.elements();
    assert_eq!(by_text(&elements, "(no output)").text_color, Some(rt.state.theme.danger));

    let mut rt = record_runtime(&bare_script_record("error", "kaboom: the harness said no\n"), "bare-1");
    rt.frame(0.0);
    rt.frame(0.0);
    let elements = rt.elements();
    assert!(has_text(&elements, "kaboom: the harness said no"), "a failed script's own words draw as its error");

    // Running and silent: the Output section with its three pending dots.
    let mut rt = record_runtime(&bare_script_record("running", ""), "bare-1");
    rt.frame(0.0);
    rt.frame(0.0);
    let elements = rt.elements();
    assert!(has_text(&elements, "Output"), "the running fallback keeps its section word");
    let pending = by_key(&elements, "script-pending");
    assert_eq!(pending.label.as_deref(), Some("Running"));
    for i in 0..3 {
        assert!(has_key(&elements, &format!("script-pending-dot-{i}")), "pending dot {i} is drawn");
    }
    // The dots wave as the web's `dot-wave` does: dim at rest, lit and 3 px up at 30 % of 1.1 s, each 0.15 s behind the last.
    let rest = rt.presented("script-pending-dot-0").map(|(r, _)| r[1]).unwrap();
    for _ in 0..60 { rt.frame(1.0 / 120.0); }
    let samples: Vec<[(f32, f32); 3]> = (0..132).map(|_| {
        rt.frame(1.0 / 120.0);
        std::array::from_fn(|i| rt.presented(&format!("script-pending-dot-{i}")).map(|(r, o)| (r[1] - rest, o)).unwrap())
    }).collect();
    let peak = |i: usize| (0..samples.len()).max_by(|a, b| samples[*a][i].1.total_cmp(&samples[*b][i].1)).unwrap();
    for i in 0..3 {
        let (dy, o) = samples[peak(i)][i];
        assert!(o > 0.99 && (dy + 3.0).abs() < 0.05, "dot {i} peaks lit and 3 px up: {o} at {dy}");
        let low = samples.iter().map(|s| s[i].1).fold(1.0f32, f32::min);
        assert!((low - 0.3).abs() < 0.01, "dot {i} rests at 0.3: {low}");
    }
    let lag = |a: usize, b: usize| (peak(b) as i64 - peak(a) as i64).rem_euclid(132);
    assert!((lag(0, 1) - 18).abs() <= 1 && (lag(1, 2) - 18).abs() <= 1, "each dot 0.15 s behind: {} {}", lag(0, 1), lag(1, 2));
}

const EVAL_CELLS: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/evalcells.json"));

/// omp's eval cells: its own title names the row, the steps it recorded are the calls, and what it printed reads in
/// pieces: the files `commit` listed, its hunks on the shared diff, and the shown value as a tree.
#[test]
fn an_omp_cell_draws_its_steps_files_hunks_and_shown_value() {
    let mut rt = record_runtime(EVAL_CELLS, "fake-eval-2");
    rt.frame(0.0);
    rt.frame(0.0);
    let elements = rt.elements();
    assert!(contains(&elements, "Draft selective commit"), "a titled cell's row is its title");
    assert_eq!(by_key(&elements, "script-call-0").label.as_deref(), Some("Ran commit.take(**), done"));
    assert!(has_key(&elements, "script-call-3") && !has_key(&elements, "script-call-4"), "four steps");
    assert!(has_text(&elements, "Output") && !has_text(&elements, "Returned"), "omp prints, it does not return");
    // The listing: three files, each marked as going into the commit.
    let list = elements.iter().find(|e| e.label.as_deref() == Some("Files")).expect("the listing").rect;
    assert_eq!(elements.iter().filter(|e| e.label.as_deref() == Some("selected")).count(), 3);
    // Both shown files are diffs, side by side with the rest of the output and inside its column.
    let diffs: Vec<_> = elements.iter().filter(|e| e.role == "table" && e.label.as_deref() == Some("Changes")).collect();
    assert_eq!(diffs.len(), 2, "one diff per shown file");
    for diff in diffs { assert!(diff.rect[0] >= list[0] - 0.5, "a diff keeps the output's left edge"); }
    assert!(elements.iter().any(|e| e.label.as_deref() == Some("Shown value as JSON")), "the shown value is a tree");
    assert!(!contains(&elements, "hunk 1"), "no line of omp's own layout is left as text");
}

#[test]
fn a_failed_omp_cell_keeps_what_it_printed_apart_from_its_error() {
    let mut rt = record_runtime(EVAL_CELLS, "fake-eval-3");
    rt.frame(0.0);
    rt.frame(0.0);
    let elements = rt.elements();
    let printed = by_key(&elements, "eval-text-0");
    assert_eq!((printed.text.as_deref(), printed.text_color), (Some("awui"), Some(rt.state.theme.text_2)));
    let error = elements.iter().find(|e| e.text.as_deref().is_some_and(|t| t.starts_with("ToolError:"))).expect("the error");
    assert_eq!(error.text_color, Some(rt.state.theme.danger));
    assert!(by_key(&elements, "script-call-2").label.as_deref().unwrap_or("").ends_with(", failed"));
}

#[test]
fn an_empty_omp_cell_says_its_output_is_nothing() {
    let mut rt = record_runtime(&bare_script_record("done", "").replace("codemode", "eval"), "bare-1");
    rt.frame(0.0);
    rt.frame(0.0);
    let elements = rt.elements();
    assert!(has_text(&elements, "Output") && has_text(&elements, "(nothing)") && !has_text(&elements, "Returned"));
}
