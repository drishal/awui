//! The start surface's headline follows the harness picked in the classic sidebar menu or shown by
//! the `classic-harness` scene (the old `start_screen` fell back to "Pi" whenever no chat was open).
use rune::Runtime;

use crate::State;

fn runtime(mut s: State, width: f32, height: f32) -> Runtime<State> {
    s.prefs = crate::prefs::Prefs::memory();
    let mut rt = Runtime::new(s, crate::view, (width, height), rune::Env::new(true, 1.0));
    rt.poll = Some(crate::poll);
    rt.frame(0.0);
    rt
}


/// The start screen's title words, joined from the text nodes under its heading row (the project name is a
/// coloured span of the same sentence, as the web's `hero-project` is; the subtitle follows the title in the
/// same block, so callers compare the opening words).
fn heading(rt: &Runtime<State>) -> String {
    rt.elements().iter().filter(|e| e.role == "text" && e.path.contains("/start-heading/")).filter_map(|e| e.text.clone()).collect::<String>()
}

#[test]
fn start_headline_follows_the_selected_harness() {
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    s.sidebar_pref = Some(true);
    s.player.no_stream = true;
    s.messages.clear();
    s.turns.clear();
    s.harnesses = vec![crate::harness_fixture(true, "fake", "Fake"), crate::harness_fixture(true, "fake-b", "Fake B")];
    s.nav.harness = "fake".into();
    s.start.harnesses = s.harnesses.clone();
    s.start.harness = "fake".into();
    let mut rt = runtime(s, 1280.0, 800.0);
    assert!(heading(&rt).starts_with("What should Fake work on?"), "the start screen names the chosen agent: {:?}", heading(&rt));
    rt.click_by_role("button", "Harness: Fake");
    rt.frame(0.0);
    rt.click_by_role("option", "Fake B");
    rt.frame(0.0);
    assert_eq!(rt.state.start.harness, "fake-b");
    assert!(heading(&rt).starts_with("What should Fake B work on?"), "start headline follows the picked harness: {:?}", heading(&rt));

    let mut scene = State::new();
    crate::start_ui::scene(&mut scene);
    crate::scene_classic_harness(&mut scene);
    let rt = runtime(scene, 1280.0, 800.0);
    assert!(heading(&rt).starts_with("What should Fake B work on?"), "the classic-harness scene shows the picked agent's headline: {:?}", heading(&rt));
}
