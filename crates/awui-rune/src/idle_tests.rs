//! What an idle window costs: the poll's own timers must not multiply with use.
use crate::State;
use rune::{Env, Runtime};

#[test]
fn a_busy_spell_leaves_no_extra_wakes_behind() {
    let mut s = State::new();
    s.player.no_stream = true;
    s.player.paused = true;
    let (_rows, rx) = std::sync::mpsc::channel();
    s.rows_rx = Some(rx);
    let mut rt = Runtime::new(s, |_, _| rune::el(), (100.0, 100.0), Env::new(true, 1.0));
    rt.poll = Some(crate::poll);
    // Typing, streaming or a moving pointer: a second and a half of frames, each of them a poll that asks for its timers.
    for _ in 0..90 { rt.frame(1.0 / 60.0); }
    let until = rt.clock + 5.0;
    let mut wakes = 0;
    while let Some(due) = rt.wake_deadline().filter(|due| *due < until) {
        rt.frame((due - rt.clock).max(0.001));
        wakes += 1;
        assert!(wakes < 400, "the window never rests");
    }
    assert!(wakes >= 8, "the poll still looks for news twice a second, not {wakes} times in five");
    assert!(wakes <= 15, "an idle window wakes about twice a second, not {wakes} times in five");
}
