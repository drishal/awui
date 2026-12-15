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
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("start-heading") && e.text.as_deref() == Some("What should Fake work on?")), "headings: {:?}", rt.elements().iter().filter(|e| e.key.as_deref() == Some("start-heading")).map(|e| e.text.clone()).collect::<Vec<_>>());
    rt.click_by_role("button", "Harness: Fake");
    rt.frame(0.0);
    rt.click_by_role("option", "Fake B");
    rt.frame(0.0);
    assert_eq!(rt.state.start.harness, "fake-b");
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("start-heading") && e.text.as_deref() == Some("What should Fake B work on?")), "start headline follows the picked harness: {:?}", rt.elements().iter().filter(|e| e.key.as_deref() == Some("start-heading")).map(|e| e.text.clone()).collect::<Vec<_>>());

    let mut scene = State::new();
    crate::start_ui::scene(&mut scene);
    crate::scene_classic_harness(&mut scene);
    let rt = runtime(scene, 1280.0, 800.0);
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("start-heading") && e.text.as_deref() == Some("What should Fake B work on?")), "the classic-harness scene shows the picked agent's headline");
}
