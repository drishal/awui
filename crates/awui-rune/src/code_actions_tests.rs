//! Runtime proof for a chat code block's icon actions: Wrap toggles the one device choice and
//! swaps its name both ways, Copy swaps to its check and back, Run names its shell, the run
//! output's Add to message reaches the draft and Close removes it, and the header's fact word
//! is the compact `3L · 25B` with the spoken form as its name.
use rune::Runtime;

use crate::{CodeRun, State};

fn state() -> State {
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    s.turns = vec![crate::model::Turn {
        id: "code".into(),
        prompt: "Try this command".into(),
        time: "9:40 am".into(),
        answer: "```bash\nprintf 'code block proof'\n```\n\n```rust\nfn main() {}\nlet x = 1;\n}\n```\n".into(),
        plan: None,
        process: None,
        work_after: None, pages: Vec::new(), model_switch: None,
        running: false,
        answer_streaming: false,
        prompt_source: None,
        answer_error: None,
        ending: None, errors: Vec::new(), after: Vec::new(),
        files: Vec::new(),
    }];
    s.session = Some(crate::session::Session::recorded("http://127.0.0.1:9", "code-fixture", serde_json::json!({"chatId":"code-fixture","harnessId":"fake","status":"idle","workspace":{"id":"ws","path":"/workspace/demo","name":"demo"},"items":[],"pending":[],"capabilities":{}})));
    s.player.no_stream = true;
    s.ledger.merge(&mut s.turns_drawn, &s.turns.clone());
    s.code_runs.insert("code-0-0-0".into(), CodeRun { command: "printf 'code block proof'".into(), result: Some(serde_json::json!({"exitCode":0,"output":"code block proof\n","timedOut":false,"truncated":false,"durationMs":4})), ..Default::default() });
    s
}

fn runtime(s: State) -> Runtime<State> {
    // No poll hook: the seeded fixture source must not re-fold over these turns.
    Runtime::new(s, crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0))
}

fn by_key<'a>(elements: &'a [rune::ElementInfo], key: &str) -> &'a rune::ElementInfo {
    elements.iter().find(|e| e.key.as_deref() == Some(key)).unwrap_or_else(|| panic!("{key} is drawn"))
}

fn key_of<'a>(elements: &'a [rune::ElementInfo], prefix: &str) -> &'a str {
    elements.iter().find(|e| e.key.as_deref().is_some_and(|k| k.starts_with(prefix)))
        .and_then(|e| e.key.as_deref())
        .unwrap_or_else(|| panic!("a {prefix} control is drawn"))
}

#[test]
fn code_block_header_actions_are_icons_with_names_and_the_wrap_toggle_reverses() {
    let clipboard = rune::clipboard::memory();
    let mut rt = runtime(state());
    rt.use_clipboard(&clipboard);
    rt.frame(0.0);
    rt.frame(0.0);
    let elements = rt.elements();
    // The facts word is compact, its spoken form is the name: never "3 lines".
    let facts = by_key(&elements, "code-facts");
    assert_eq!(facts.text.as_deref(), Some("3L · 25B"));
    assert_eq!(facts.label.as_deref(), Some("3 lines, 25 bytes"));
    assert_eq!(facts.help.as_deref(), Some("3 lines, 25 bytes"));
    // Run, Wrap and Copy are 28 px icon ghosts in the 30 px head, named for their action.
    let run_key = key_of(&elements, "run-code-").to_string();
    let run = by_key(&elements, &run_key);
    assert_eq!(run.role, "button");
    assert_eq!(run.label.as_deref(), Some("Run (bash)"));
    assert_eq!(run.help.as_deref(), Some("Run in the project folder (bash)"));
    assert_eq!(run.fill, rt.state.theme.active(), "Run carries the reference's faint accent tile");
    assert_eq!(run.rect[2], 28.0);
    assert_eq!(run.rect[3], 28.0);
    let wrap_key = key_of(&elements, "wrap-").to_string();
    let wrap_btn = by_key(&elements, &wrap_key);
    assert_eq!(wrap_btn.label.as_deref(), Some("Wrap long lines"));
    assert_eq!(wrap_btn.help.as_deref(), Some("Wrap long lines"));
    assert_eq!(wrap_btn.rect[2], 28.0);
    // The second block's copy (the rust block, whose facts are asserted above).
    let copy_key = elements.iter().filter_map(|e| e.key.as_deref()).filter(|k| k.starts_with("code-copy-")).last().expect("both blocks copy").to_string();
    assert_eq!(by_key(&elements, &copy_key).label.as_deref(), Some("Copy code"));

    // Wrap flips the one device choice, and back: the name follows the state both ways.
    rt.click(&wrap_key);
    for _ in 0..4 { rt.frame(1.0 / 60.0); }
    assert!(rt.state.prefs.flag("codeWrap"));
    rt.frame(0.0);
    let elements = rt.elements();
    assert!(elements.iter().any(|e| !e.exiting && e.key.as_deref().is_some_and(|k| k.starts_with("wrap-")) && e.label.as_deref() == Some("Scroll long lines sideways")), "the wrap name follows the state");
    let on_key = key_of(&elements, "wrap-").to_string();
    rt.click(&on_key);
    for _ in 0..4 { rt.frame(1.0 / 60.0); }
    assert!(!rt.state.prefs.flag("codeWrap"));
    let elements = rt.elements();
    assert!(elements.iter().any(|e| !e.exiting && e.key.as_deref().is_some_and(|k| k.starts_with("wrap-")) && e.label.as_deref() == Some("Wrap long lines")), "and back again");

    // Copy writes the block text, swaps its name to the check's word, then returns.
    rt.click(&copy_key);
    rt.frame(0.02);
    assert_eq!(clipboard.text().as_deref().map(String::as_str), Some("fn main() {}\nlet x = 1;\n}"));
    let elements = rt.elements();
    assert!(elements.iter().any(|e| e.key.as_deref().is_some_and(|k| k.starts_with(copy_key.as_str())) && e.label.as_deref() == Some("Copied")), "the check swaps in");
    rt.frame(1.6);
    // Without the poll hook `now` stays at the copy's stamp; step the clock past the hold, then tick.
    rt.update(|s, _tx| { s.now += 1.6; s.tick_transcript_actions(); });
    for _ in 0..4 { rt.frame(1.0 / 60.0); }
    let elements = rt.elements();
    assert!(elements.iter().any(|e| !e.exiting && e.key.as_deref().is_some_and(|k| k.starts_with(copy_key.as_str())) && e.label.as_deref() == Some("Copy code")), "the check returns after the hold");
}

#[test]
fn run_output_actions_add_to_the_draft_and_close_removes_the_output() {
    let clipboard = rune::clipboard::memory();
    let mut rt = runtime(state());
    rt.use_clipboard(&clipboard);
    rt.frame(0.0);
    rt.frame(0.0);
    let elements = rt.elements();
    let copy = by_key(&elements, "run-output-copy-code-0-0-0");
    assert_eq!(copy.label.as_deref(), Some("Copy output"));
    assert_eq!(copy.help.as_deref(), Some("Copy output"));
    let add = by_key(&elements, "run-add-code-0-0-0");
    assert_eq!(add.label.as_deref(), Some("Add to message"));
    assert_eq!(add.help.as_deref(), Some("Add the command and its output to your message"));
    let close = by_key(&elements, "run-close-code-0-0-0");
    assert_eq!(close.label.as_deref(), Some("Close output"));

    rt.click("run-output-copy-code-0-0-0");
    rt.frame(0.02);
    assert_eq!(clipboard.text().as_deref().map(String::as_str), Some("code block proof\n"));
    let elements = rt.elements();
    assert!(elements.iter().any(|e| e.key.as_deref().is_some_and(|k| k.starts_with("run-output-copy-")) && e.label.as_deref() == Some("Copied")), "the output check swaps in");

    rt.click("run-add-code-0-0-0");
    rt.frame(0.0);
    assert!(rt.state.draft.text.contains("$ printf 'code block proof'"), "the draft gains the command: {}", rt.state.draft.text);
    assert!(rt.state.draft.text.contains("code block proof"), "the draft gains the output: {}", rt.state.draft.text);

    rt.click("run-close-code-0-0-0");
    rt.frame(0.0);
    assert!(!rt.state.code_runs.contains_key("code-0-0-0"), "Close output removes the run");
    let elements = rt.elements();
    assert!(!elements.iter().any(|e| !e.exiting && e.key.as_deref() == Some("run-add-code-0-0-0")), "the output card is gone");
}

#[test]
fn bare_code_block_floats_a_capsule_without_a_header_band_and_wrap_shows_its_active_fill() {
    let mut s = state();
    s.turns[0].answer = "```\nplain one\nplain two\n```\n".into();
    s.ledger.merge(&mut s.turns_drawn, &s.turns.clone());
    let mut rt = runtime(s);
    rt.frame(0.0);
    rt.frame(0.0);
    let elements = rt.elements();
    assert!(elements.iter().all(|e| e.text.as_deref() != Some("code")), "bare block has no fallback label");
    assert!(elements.iter().all(|e| e.key.as_deref() != Some("code-facts")), "bare block has no facts band");
    let block = by_key(&elements, "code-0-0-0");
    let head = by_key(&elements, "code-head");
    assert!(head.radius >= 999.0, "bare actions wear a capsule radius: {}", head.radius);
    let first_line = by_key(&elements, "code-line-0");
    assert!((first_line.rect[1] - (block.rect[1] + 13.0)).abs() <= 2.0, "code starts at the top of the card, with no header band above it: block {:?} line {:?}", block.rect, first_line.rect);
    let wrap_key = key_of(&elements, "wrap-").to_string();
    assert_eq!(by_key(&elements, &wrap_key).fill, rune::Color::TRANSPARENT);
    rt.click(&wrap_key);
    for _ in 0..4 { rt.frame(1.0 / 60.0); }
    let elements = rt.elements();
    let wrap_on_key = elements.iter().find(|e| !e.exiting && e.key.as_deref().is_some_and(|k| k.starts_with("wrap-"))).and_then(|e| e.key.as_deref()).expect("active wrap button");
    assert_eq!(by_key(&elements, wrap_on_key).fill, rt.state.theme.active(), "active wrap paints --active");
}

#[test]
fn run_output_is_a_separate_card_with_status_edge_and_one_header_row() {
    let mut rt = runtime(state());
    rt.frame(0.0);
    rt.frame(0.0);
    let elements = rt.elements();
    let code = by_key(&elements, "code-0-0-0");
    let run = by_key(&elements, "run-result-code-0-0-0");
    assert!(run.rect[1] >= code.rect[1] + code.rect[3] + 5.0, "run output sits below the code block as its own card: code {:?} run {:?}", code.rect, run.rect);
    let edge = by_key(&elements, "run-edge");
    assert_eq!(edge.fill, rt.state.theme.ok, "exit 0 wears the ok left edge");
    assert!((edge.rect[2] - 2.0).abs() <= 0.1, "left edge is 2 px wide: {:?}", edge.rect);
    let cmd = by_key(&elements, "run-cmd");
    let meta = by_key(&elements, "run-meta");
    let close = by_key(&elements, "run-close-code-0-0-0");
    let row_y = cmd.rect[1] + cmd.rect[3] / 2.0;
    assert!((row_y - (meta.rect[1] + meta.rect[3] / 2.0)).abs() <= 2.0 && (row_y - (close.rect[1] + close.rect[3] / 2.0)).abs() <= 2.0, "command, meta and actions share one header row");

    // Failed exit swaps the left edge to danger and keeps code_bg rather than a red wash.
    rt.update(|s, _| {
        s.code_runs.insert("code-0-0-0".into(), CodeRun { command: "exit 1".into(), result: Some(serde_json::json!({"exitCode":1,"output":"","timedOut":false,"truncated":false,"durationMs":2})), ..Default::default() });
    });
    for _ in 0..3 { rt.frame(1.0 / 60.0); }
    rt.frame(0.5);
    let elements = rt.elements();
    assert_eq!(by_key(&elements, "run-edge").fill, rt.state.theme.danger, "non-zero exit wears the danger left edge");
    assert_eq!(by_key(&elements, "run-result-code-0-0-0").fill, rt.state.theme.code_bg(), "failed output keeps code_bg fill");
    assert!(elements.iter().any(|e| e.text.as_deref() == Some("(no output)")));
}
