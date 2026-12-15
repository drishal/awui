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
        work_after: None, model_switch: None,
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
