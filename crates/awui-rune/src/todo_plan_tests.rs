//! Runtime proof for CHAT-06b's todo and plan bodies: a todo call draws its
//! phases and status icons from its own arguments (the web's `TodoList`), and
//! a proposed plan draws its Markdown whole — heading, prose, lists, fence —
//! with Revise and Implement under it, not title-plus-numbered-lines.

use rune::Runtime;

use crate::State;

fn by_key<'a>(elements: &'a [rune::ElementInfo], key: &str) -> &'a rune::ElementInfo {
    elements.iter().find(|e| e.key.as_deref() == Some(key)).unwrap_or_else(|| panic!("{key} is drawn"))
}

fn has_key(elements: &[rune::ElementInfo], key: &str) -> bool {
    elements.iter().any(|e| e.key.as_deref() == Some(key))
}

fn runtime(s: State, width: f32) -> Runtime<State> {
    Runtime::new(s, crate::view, (width, 1800.0), rune::Env::new(true, 1.0))
}

#[test]
fn todo_phases_and_statuses_draw_from_the_calls_arguments() {
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    crate::scene_todo_phases(&mut s, false);
    let mut rt = runtime(s, 1280.0);
    rt.frame(0.0);
    rt.frame(0.0);
    let elements = rt.elements();
    assert!(has_key(&elements, "todo-card"));
    // A header where the phase changes, uppercased as the web's label is.
    assert_eq!(by_key(&elements, "todo-phase-0").text.as_deref(), Some("DESIGN"));
    assert_eq!(by_key(&elements, "todo-phase-2").text.as_deref(), Some("BUILD"));
    assert!(!has_key(&elements, "todo-phase-1"), "no header repeats the same phase");
    // Pending rows sit quiet in text-2; done mutes, active firms, cancelled mutes.
    assert_eq!(by_key(&elements, "todo-text-0").text.as_deref(), Some("Sketch the diff layout"));
    assert_eq!(by_key(&elements, "todo-text-0").text_color, Some(rt.state.theme.text_2));
    assert_eq!(by_key(&elements, "todo-text-4").text.as_deref(), Some("Ship the diff view"));
    assert_eq!(by_key(&elements, "todo-text-4").text_color, Some(rt.state.theme.muted), "done rows are muted");
    assert_eq!(by_key(&elements, "todo-text-5").text_color, Some(rt.state.theme.text), "the active row is the firm ink");
    assert_eq!(by_key(&elements, "todo-text-6").text_color, Some(rt.state.theme.muted), "cancelled rows are muted");
    // Every row carries its status icon in the shared 18 px column.
    for i in 0..7 {
        assert!(has_key(&elements, &format!("todo-glyph-{i}")), "row {i} has its icon");
        assert_eq!(by_key(&elements, &format!("todo-icon-{i}")).rect[2], 18.0);
    }
    let done_icon = by_key(&elements, "todo-glyph-4");
    assert_ne!(done_icon.rect[2], 0.0, "the done check is drawn");
}

#[test]
fn a_completion_sweep_follows_the_two_clocks_on_a_live_row_and_not_on_history() {
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    s.todos = vec![crate::model::Todo { phase: None, text: "Finish this one".into(), status: "pending".into(), done: false }, crate::model::Todo { phase: None, text: "Another step".into(), status: "pending".into(), done: false }];
    s.island.open_at(awui_view::island::Section::Plan);
    s.working = true;
    let mut rt = runtime(s, 1280.0);
    for _ in 0..3 { rt.frame(0.016); }
    rt.update(|s, _tx| { s.todos[0].status = "completed".into(); s.now = 2.0; });
    rt.frame(0.05);
    assert!(by_key(&rt.elements(), "todo-glyph-0").rect[2] <= 14.0 && by_key(&rt.elements(), "todo-glyph-0").rect[2] > 0.0, "trimmed check bounds stay the control's width");
    rt.update(|s, _tx| { s.now = 2.3; });
    for _ in 0..30 { rt.frame(0.016); }
    assert_eq!(by_key(&rt.elements(), "todo-text-0").text_color, Some(rt.state.theme.muted));
    let mut history = State::new();
    history.prefs = crate::prefs::Prefs::memory();
    history.todos = vec![crate::model::Todo { phase: None, text: "Historical work".into(), status: "completed".into(), done: true }, crate::model::Todo { phase: None, text: "Still doing another step".into(), status: "in_progress".into(), done: false }];
    history.working = true;
    history.island.open_at(awui_view::island::Section::Plan);
    let mut history = runtime(history, 1280.0);
    for _ in 0..2 { history.frame(0.016); }
    assert_eq!(by_key(&history.elements(), "todo-text-0").text_color, Some(history.state.theme.muted));
}

#[test]
fn the_recorded_todo_call_draws_done_rows_not_json() {
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    crate::scene_record_todo(&mut s, false);
    let mut rt = runtime(s, 390.0);
    rt.frame(0.0);
    rt.frame(0.0);
    let elements = rt.elements();
    assert_eq!(by_key(&elements, "todo-text-0").text.as_deref(), Some("Normalize each harness's diff"));
    assert_eq!(by_key(&elements, "todo-text-1").text.as_deref(), Some("Ship the diff view"));
    assert_eq!(by_key(&elements, "todo-text-0").text_color, Some(rt.state.theme.muted));
    assert!(!elements.iter().any(|e| e.text.as_deref() == Some("Input")), "the checklist replaces the argument tree");
    // At phone width every row stays inside the card.
    let card = by_key(&elements, "todo-card");
    let last = by_key(&elements, "todo-text-1");
    assert!(last.rect[0] + last.rect[2] <= card.rect[0] + card.rect[2] + 0.5, "rows end inside the card at 390 px");
}

#[test]
fn the_plan_body_is_the_plans_own_markdown() {
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    crate::scene_plan_record(&mut s, false);
    let mut rt = runtime(s, 1280.0);
    rt.frame(0.0);
    rt.frame(0.0);
    let elements = rt.elements();
    assert_eq!(by_key(&elements, "plan-head-text").text.as_deref(), Some("PLAN"));
    assert!(has_key(&elements, "plan-body"));
    // The Markdown survives whole: its heading, its prose and its fenced code.
    assert!(elements.iter().any(|e| e.text.as_deref() == Some("Ship the diff")), "the plan's heading is drawn");
    assert!(elements.iter().any(|e| e.text.as_deref().is_some_and(|text| text.contains("small pieces"))), "the prose keeps its emphasis");
    assert!(elements.iter().any(|e| e.text.as_deref().is_some_and(|text| text.contains("const folded"))), "the fence is drawn as code");
    assert!(elements.iter().any(|e| e.text.as_deref().is_some_and(|text| text.contains("tint every row"))), "nested list items survive");
    // No title-plus-numbered-lines remains, and the two answers sit under the body.
    assert!(!has_key(&elements, "plan-0"), "the old numbered rows are gone");
    assert!(has_key(&elements, "btn-revise"));
    assert!(has_key(&elements, "btn-implement"));
    let body = by_key(&elements, "plan-body");
    let foot = by_key(&elements, "plan-foot");
    assert!(foot.rect[1] >= body.rect[1] + body.rect[3] - 0.5, "the answers sit under the Markdown");
}

#[test]
fn a_fixture_plan_without_a_record_falls_back_to_title_and_steps() {
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    s.load_fixture("planned");
    s.ledger.merge(&mut s.turns_drawn, &s.turns.clone());
    s.todos = crate::fixture::todos();
    s.scene_into = Some(("transcript".into(), "plan-turn-planned".into()));
    let mut rt = runtime(s, 1280.0);
    rt.frame(0.0);
    rt.frame(0.0);
    let elements = rt.elements();
    assert!(has_key(&elements, "plan-body"));
    assert!(elements.iter().any(|e| e.text.as_deref() == Some("Plan")), "the fallback heading is the plan's title");
    assert!(elements.iter().any(|e| e.text.as_deref().is_some_and(|text| text.contains("Split the handler"))), "the steps survive as a list");
}
