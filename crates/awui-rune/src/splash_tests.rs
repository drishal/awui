//! The loading screens: when they show, what they cover, and how they leave.
use super::*;

fn row(id: &str) -> feed::Row {
    let mut row = feed::inbox(1).remove(0);
    row.id = id.into();
    row.title = "Rename the fold keys".into();
    row.harness = "fake".into();
    row.harness_id = "fake".into();
    row.workspace = "/work/demo".into();
    row.live_chat = None;
    row
}

fn opening() -> State {
    let mut s = State::new();
    s.prefs = prefs::Prefs::memory();
    // Port 1 refuses at once; the tests send the answer themselves.
    s.base = Some("http://127.0.0.1:1".into());
    s.rows = vec![row("fake:a"), row("fake:b")];
    s.open_row(0);
    s
}

fn serial(s: &State) -> u64 { s.ops.expected[crate::r2::Destination::Main as usize] }
fn has(rt: &rune::Runtime<State>, key: &str) -> bool { rt.elements().iter().any(|e| e.key.as_deref() == Some(key)) }

#[test]
fn a_fast_open_never_shows_the_splash() {
    let mut s = opening();
    let mut tx = Tx::default();
    splash_ui::poll(&mut s, 1.0, &mut tx);
    splash_ui::poll(&mut s, 1.1, &mut tx);
    assert!(!splash_ui::covers(&s), "a chat that opens within the wait flashes nothing");
    s.land_splash();
    assert!(s.splash.is_none(), "and leaves nothing behind");
}

#[test]
fn a_slow_open_takes_the_pane_then_fades_over_the_chat() {
    let mut s = opening();
    let mut tx = Tx::default();
    splash_ui::poll(&mut s, 1.0, &mut tx);
    splash_ui::poll(&mut s, 1.2, &mut tx);
    assert!(splash_ui::covers(&s));
    let mut rt = rune::Runtime::new(s, crate::view, (1360.0, 860.0), rune::Env::new(true, 1.0));
    rt.frame(0.0);
    assert!(has(&rt, "splash-title") && has(&rt, "splash-mark"));
    assert!(!has(&rt, "composer-input"), "the chat that was left cannot be typed into meanwhile");
    rt.update(|s, _| s.land_splash());
    rt.frame(0.02);
    assert!(has(&rt, "splash-title") && has(&rt, "stage"), "the chat is drawn under the splash first");
    rt.update(|s, tx| { splash_ui::poll(s, 1.3, tx); });
    assert!(rt.state.splash.is_some(), "one frame together");
    rt.update(|s, tx| { splash_ui::poll(s, 1.32, tx); });
    assert!(rt.state.splash.is_none());
    for i in 1..40 { rt.frame(0.02 + f64::from(i) / 60.0); }
    assert!(!has(&rt, "splash-title"), "the splash has faded away");
}

#[test]
fn a_failed_open_gives_the_pane_back() {
    let mut s = opening();
    let mut tx = Tx::default();
    splash_ui::poll(&mut s, 1.0, &mut tx);
    splash_ui::poll(&mut s, 1.2, &mut tx);
    s.finish_row_open("fake:a", Err("refused".into()));
    assert!(!splash_ui::covers(&s));
    assert!(s.toasts.toasts.iter().any(|toast| toast.text.contains("refused")), "and says why");
}

#[test]
fn a_later_choice_drops_the_open_and_its_splash() {
    let mut s = opening();
    let first = serial(&s);
    s.show_start();
    assert!(s.splash.is_none() && serial(&s) != first, "New chat wins: the late answer has no serial to land on");
    s.open_row(0);
    let second = serial(&s);
    s.open_row(1);
    assert_ne!(serial(&s), second);
    assert_eq!(s.splash.as_ref().map(|splash| splash.serial), Some(serial(&s)), "the splash is the newest open's");
}

#[test]
fn a_starting_chat_wears_the_splash_without_moving_its_composer() {
    let mut s = State::new();
    splash_ui::scene_starting(&mut s);
    s.start.splash = false;
    let mut rt = rune::Runtime::new(s, crate::view, (1360.0, 860.0), rune::Env::new(true, 1.0));
    rt.frame(0.0);
    let card = |rt: &rune::Runtime<State>| rt.elements().iter().find(|e| e.key.as_deref() == Some("composer-card")).map(|e| e.rect).expect("start card");
    rt.frame(1.0);
    let before = card(&rt);
    assert!(!has(&rt, "start-waiting"));
    rt.update(|s, _| s.start.splash = true);
    for i in 1..60 { rt.frame(1.0 + f64::from(i) / 60.0); }
    assert!(has(&rt, "start-waiting") && has(&rt, "splash-mark"));
    assert!((card(&rt)[1] - before[1]).abs() < 1.0, "the card the prompt flies from stays put: {:?} then {:?}", before, card(&rt));
}

#[test]
fn reduced_motion_holds_the_splash_still() {
    let mut s = State::new();
    splash_ui::scene(&mut s);
    s.reduced = true;
    let mut rt = rune::Runtime::new(s, crate::view, (1360.0, 860.0), rune::Env::new(true, 1.0));
    rt.set_system_reduced_motion(true);
    rt.frame(0.0);
    assert!(has(&rt, "splash-track"));
    assert!(!has(&rt, "splash-run-0") && !has(&rt, "sheen"), "no comet and no sheen");
}
