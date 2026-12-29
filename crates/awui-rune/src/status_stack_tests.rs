//! Runtime proof of what the status island's sections draw: Activity's Background group its full job cards, Plan the
//! phase tree with live marks and job chips (`StatusStack.tsx`, `TodoTree.tsx`; the `island*` and `status-todos` scenes
//! seed the same record). The island itself is `island_tests.rs`.

use awui_view::island::Section;

use rune::Runtime;

use crate::State;

fn by_key<'a>(elements: &'a [rune::ElementInfo], key: &str) -> &'a rune::ElementInfo {
    elements.iter().find(|e| e.key.as_deref() == Some(key)).unwrap_or_else(|| panic!("{key} is drawn"))
}

fn any_key(elements: &[rune::ElementInfo], key: &str) -> bool {
    elements.iter().any(|e| e.key.as_deref() == Some(key))
}

fn state(working: bool, section: Section) -> State {
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    s.status_place = awui_api::StatusPlace::Composer;
    crate::composer_ui::scene_todos(&mut s, working);
    s.island.picked = Some(section);
    s.island.open = true;
    s
}

fn texts(elements: &[rune::ElementInfo]) -> Vec<String> {
    elements.iter().filter_map(|e| e.text.clone()).collect()
}

#[test]
fn a_two_prompt_composer_queue_uses_the_webs_inline_rows_and_card() {
    let mut s = state(false, Section::Queue);
    s.session = Some(crate::session::Session::recorded("http://127.0.0.1:1", "queue", serde_json::from_str(include_str!("../tests/fixtures/status-queue.json")).expect("the recorded queue")));
    s.apply_session();
    let mut rt = Runtime::new(s, crate::view, (1280.0, 1000.0), rune::Env::new(true, 1.0));
    rt.frame(0.0);
    rt.frame(0.0);
    let elements = rt.elements();
    let first = by_key(&elements, "queued-follow-up-0-0");
    let second = by_key(&elements, "queued-follow-up-1-1");
    for row in [first, second] {
        assert!((row.rect[2] - 552.0).abs() < 0.5, "a row spans the island, 4 px in from each side: {:?}", row.rect);
    }
    assert_eq!(first.rect[3], 36.0, "the web's one-line queued prompt height: {:?}", first.rect);
    assert!(second.rect[3] > 36.0 && second.rect[3] < 60.0, "a long one takes two lines beside its kind: {:?}", second.rect);
    assert!((second.rect[1] - first.rect[1] - 36.0).abs() < 0.01, "one inline row per prompt: first {first:?}, second {second:?}");
    let card = by_key(&elements, "queue-card");
    assert_eq!(first.rect[0], card.rect[0], "the queue lies on the island's own face, with no card edge: {:?}", first.rect);
    for (row, key) in [(first, "queued-follow-up-0-0__prompt"), (second, "queued-follow-up-1-1__prompt")] {
        let prompt = by_key(&elements, key);
        assert!(prompt.rect[0] > row.rect[0] + 100.0 && prompt.rect[1] < row.rect[1] + 12.0, "the prompt stands beside its kind, never under it: {:?}", prompt.rect);
    }
    let card = by_key(&elements, "queue-card");
    assert_eq!(card.rect[3], first.rect[3] + second.rect[3], "two rows and nothing between them: {:?}", card.rect);
}

#[test]
fn activity_draws_background_jobs_whole_and_plan_the_phases() {
    let mut rt = Runtime::new(state(true, Section::Activity), crate::view, (1280.0, 1200.0), rune::Env::new(true, 1.0));
    rt.frame(0.0);
    rt.frame(0.0);
    let elements = rt.elements();
    // Running jobs: the head names and counts the runner, and the job stands as its full card.
    assert!(any_key(&elements, "background-card"));
    assert!(texts(&elements).iter().any(|text| text == "Running jobs"), "the head: {:?}", texts(&elements));
    assert!(any_key(&elements, "job-title"), "the full card's title");
    assert!(any_key(&elements, "job-id"), "a full card keeps its id chip");
    assert!(any_key(&elements, "job-meter-track"), "the widget's meter draws");
    // Plan: phases with numerals, the unfinished Build open, Ship's head and row drawn.
    rt.update(|s, _| s.island.picked = Some(Section::Plan));
    rt.frame(1.0 / 60.0);
    let elements = rt.elements();
    assert!(!any_key(&elements, "todos-head"), "the section's own tab is its head");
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
fn at_rest_the_started_task_wears_the_clock() {
    let mut rt = Runtime::new(state(false, Section::Plan), crate::view, (1280.0, 1200.0), rune::Env::new(true, 1.0));
    rt.frame(0.0);
    rt.frame(0.0);
    let elements = rt.elements();
    assert!(texts(&elements).iter().any(|text| text == "Tag the release"));
    assert!(any_key(&elements, "todo-stalled"), "started, not running now");
    assert!(!any_key(&elements, "todo-running"));
}

#[test]
fn on_a_phone_a_group_starts_shut_until_picked() {
    // The island forced above the composer: under `auto` a phone's status lives in the panel.
    let s = state(true, Section::Activity);
    let mut rt = Runtime::new(s, crate::view, (390.0, 1200.0), rune::Env::new(true, 1.0));
    rt.frame(0.0);
    rt.frame(0.0);
    let elements = rt.elements();
    assert!(any_key(&elements, "background-head"));
    assert!(!any_key(&elements, "job-title"), "the phone shelf keeps the job behind its head");
    rt.click("background-head");
    rt.frame(1.0 / 60.0);
    assert!(any_key(&rt.elements(), "job-title"), "picked open draws the full card");
}

#[test]
fn a_finished_phase_folds_itself_away_until_picked() {
    let mut s = state(true, Section::Plan);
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
fn at_phone_width_the_phase_rows_and_chip_stay_inside_the_island() {
    let s = state(true, Section::Plan);
    let mut rt = Runtime::new(s, crate::view, (390.0, 1200.0), rune::Env::new(true, 1.0));
    rt.frame(0.0);
    rt.frame(0.0);
    let elements = rt.elements();
    let card = by_key(&elements, "island");
    for key in ["todo-phase-head-0", "todo-row-1", "todo-job-bg_1"] {
        let el = by_key(&elements, key);
        assert!(el.rect[0] >= card.rect[0] && el.rect[0] + el.rect[2] <= card.rect[0] + card.rect[2] + 0.5, "{key} at {:?} leaves the island {:?}", el.rect, card.rect);
    }
}
