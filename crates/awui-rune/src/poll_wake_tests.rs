//! A worker that ends without answering (it panicked) must free its slot. Each poll used to read a
//! closed channel as "not yet" and re-arm a 16 ms wake, so one dead worker kept the window drawing at
//! 60 Hz for the rest of the session and its spinner never stopped.

use crate::State;

#[test]
fn a_worker_that_died_frees_its_slot_and_its_busy_state() {
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    s.player.no_stream = true;
    let (dead, rx) = std::sync::mpsc::channel();
    drop(dead);
    s.rename_rx = Some(rx);
    s.rename.busy = true;
    let (dead, rx) = std::sync::mpsc::channel();
    drop(dead);
    s.usage_rx = Some(rx);
    s.usage.loading = true;
    let (dead, rx) = std::sync::mpsc::channel();
    drop(dead);
    s.files_rx = Some(rx);
    let mut rt = rune::Runtime::new(s, crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
    rt.update(|s, tx| { crate::poll(s, 0.016, tx); });
    let s = &rt.state;
    assert!(s.rename_rx.is_none() && !s.rename.busy, "rename slot freed");
    assert!(s.usage_rx.is_none() && !s.usage.loading, "usage slot freed");
    assert!(s.files_rx.is_none(), "files slot freed");
}
