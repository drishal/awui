//! Runtime proof for CHAT-07b slice 2: the status stack's Background group draws full job
//! cards, Todos draws its phase tree with live marks and job chips, and both follow the web's
//! default-open-by-work rule (`StatusStack.tsx`, `TodoTree.tsx`) until picked (`status-todos`
//! scenes seed the same record).

use rune::Runtime;

use crate::State;

fn by_key<'a>(elements: &'a [rune::ElementInfo], key: &str) -> &'a rune::ElementInfo {
    elements.iter().find(|e| e.key.as_deref() == Some(key)).unwrap_or_else(|| panic!("{key} is drawn"))
}

fn any_key(elements: &[rune::ElementInfo], key: &str) -> bool {
    elements.iter().any(|e| e.key.as_deref() == Some(key))
}

fn state(working: bool) -> State {
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    crate::composer_ui::scene_todos(&mut s, working);
    s
}

fn texts(elements: &[rune::ElementInfo]) -> Vec<String> {
    elements.iter().filter_map(|e| e.text.clone()).collect()
}

#[test]
fn a_two_prompt_composer_queue_uses_the_webs_inline_rows_and_card() {
    let mut s = state(false);
    s.session = Some(crate::session::Session::recorded("http://127.0.0.1:1", "queue", serde_json::from_str(include_str!("../tests/fixtures/status-queue.json")).expect("the recorded queue")));
    s.apply_session();
    s.status_place = awui_api::StatusPlace::Composer;
    let mut rt = Runtime::new(s, crate::view, (1280.0, 1000.0), rune::Env::new(true, 1.0));
    rt.frame(0.0);
    rt.frame(0.0);
    let elements = rt.elements();
    let first = by_key(&elements, "queued-follow-up-0-0");
    let second = by_key(&elements, "queued-follow-up-1-1");
    for row in [first, second] {
        assert_eq!(row.rect[3], 36.0, "the web's one-line queued prompt height: {:?}", row.rect);
        assert!(row.rect[2] > 800.0, "row layers keep the card width: {:?}", row.rect);
    }
    assert!((second.rect[1] - first.rect[1] - 36.0).abs() < 0.01, "one inline row per prompt: first {first:?}, second {second:?}");
    let card = by_key(&elements, "queue-card");
    assert!(first.rect[0] >= card.rect[0] + 1.0, "the text's own painted row begins inside the bordered card: {:?}", first.rect);
    let prompt = by_key(&elements, "queued-follow-up-0-0__prompt");
    assert!(prompt.rect[0] < first.rect[0] + 150.0, "the prompt stays inline, not on its own next line: {:?}", prompt.rect);
    let card = by_key(&elements, "queue-card");
    assert_eq!(card.rect[3], 74.0, "the measured web two-row queue card: {:?}", card.rect);
    let chip = by_key(&elements, "status-chip");
    assert_eq!(chip.opacity, 0.0, "the web's open status control fades while the pointer is away");
}

#[test]
fn while_working_the_stack_opens_background_full_and_the_todo_phases() {
    let mut rt = Runtime::new(state(true), crate::view, (1280.0, 1200.0), rune::Env::new(true, 1.0));
    rt.frame(0.0);
    rt.frame(0.0);
    let elements = rt.elements();
    // Background: the head counts the runner, and the job stands as its full card.
    assert!(any_key(&elements, "background-card"));
    assert!(texts(&elements).iter().any(|text| text == "1 running"), "the head's meta: {:?}", texts(&elements));
    assert!(any_key(&elements, "job-title"), "the full card's title");
    assert!(any_key(&elements, "job-id"), "a full card keeps its id chip");
    assert!(any_key(&elements, "job-meter-track"), "the widget's meter draws");
    // Todos: phases with numerals, the unfinished Build open, Ship's head and row drawn.
    assert!(any_key(&elements, "todos-card"));
    assert!(texts(&elements).iter().any(|text| text == "Build"));
    assert!(texts(&elements).iter().any(|text| text == "Ship"));
    assert!(any_key(&elements, "todo-phase-name-0"));
    assert!(any_key(&elements, "todo-phase-name-1"));
    assert!(texts(&elements).iter().any(|text| text == "Run the e2e suite as bg_1"));
    assert!(texts(&elements).iter().any(|text| text == "Tag the release"));
    // The task naming the job carries its chip; the in-progress mark turns while working.
    let chip = by_key(&elements, "todo-job-bg_1");
    assert!(chip.rect[0] > 0.0);
    assert!(texts(&elements).iter().any(|text| text == "bg_1 · running"), "the job chip words: {:?}", texts(&elements));
    assert!(any_key(&elements, "todo-running"), "a working in-progress task spins");
    assert!(!any_key(&elements, "todo-stalled"));
}

#[test]
fn at_rest_todos_start_shut_and_the_started_task_wears_the_clock_until_opened() {
    let mut rt = Runtime::new(state(false), crate::view, (1280.0, 1200.0), rune::Env::new(true, 1.0));
    rt.frame(0.0);
    rt.frame(0.0);
    let elements = rt.elements();
    assert!(any_key(&elements, "todos-head"), "the head and its count still show");
    assert!(!any_key(&elements, "todo-phase-name-0"), "idle: the phases rest behind the head");
    assert!(!elements.iter().any(|e| e.text.as_deref() == Some("Tag the release")));
    rt.click("todos-head");
    rt.frame(1.0 / 60.0);
    let elements = rt.elements();
    assert!(texts(&elements).iter().any(|text| text == "Tag the release"), "picked open shows the tree");
    assert!(any_key(&elements, "todo-stalled"), "started, not running now");
    assert!(!any_key(&elements, "todo-running"));
}

#[test]
fn on_a_phone_every_group_starts_shut_until_picked() {
    // The stack forced above the composer: under `auto` a phone's stack lives in the panel.
    let mut s = state(true);
    s.status_place = awui_api::StatusPlace::Composer;
    let mut rt = Runtime::new(s, crate::view, (390.0, 1200.0), rune::Env::new(true, 1.0));
    rt.frame(0.0);
    rt.frame(0.0);
    let elements = rt.elements();
    assert!(any_key(&elements, "background-head"));
    assert!(!any_key(&elements, "job-title"), "the phone shelf keeps the job behind its head");
    assert!(!any_key(&elements, "todo-phase-name-0"));
    rt.click("background-head");
    rt.frame(1.0 / 60.0);
    assert!(any_key(&rt.elements(), "job-title"), "picked open draws the full card");
}

#[test]
fn a_finished_phase_folds_itself_away_until_picked() {
    let mut s = state(true);
    for todo in s.todos.iter_mut().filter(|todo| todo.phase.as_deref() == Some("Build")) {
        todo.status = "completed".into();
        todo.done = true;
    }
    let mut rt = Runtime::new(s, crate::view, (1280.0, 1200.0), rune::Env::new(true, 1.0));
    rt.frame(0.0);
    rt.frame(0.0);
    let elements = rt.elements();
    assert!(any_key(&elements, "todo-phase-name-0"), "the finished phase's head stands");
    assert!(!elements.iter().any(|e| e.text.as_deref() == Some("Normalize each harness's diff")), "its rows rest folded");
    assert!(elements.iter().any(|e| e.text.as_deref() == Some("Tag the release")), "the next phase stays open");
    rt.click("todo-phase-head-0");
    rt.frame(1.0 / 60.0);
    assert!(rt.elements().iter().any(|e| e.text.as_deref() == Some("Normalize each harness's diff")), "picked open shows its rows");
}

#[test]
fn at_phone_width_the_phase_rows_and_chip_stay_inside_the_card() {
    let mut s = state(true);
    s.status_place = awui_api::StatusPlace::Composer;
    s.open.insert("todos".to_string());
    let mut rt = Runtime::new(s, crate::view, (390.0, 1200.0), rune::Env::new(true, 1.0));
    rt.frame(0.0);
    rt.frame(0.0);
    let elements = rt.elements();
    let card = by_key(&elements, "todos-card");
    for key in ["todo-phase-head-0", "todo-row-1", "todo-job-bg_1"] {
        let el = by_key(&elements, key);
        assert!(el.rect[0] >= card.rect[0] && el.rect[0] + el.rect[2] <= card.rect[0] + card.rect[2] + 0.5, "{key} at {:?} leaves the card {:?}", el.rect, card.rect);
    }
}
