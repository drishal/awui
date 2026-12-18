//! The composer's focus pulse (polish item 3): when the composer card takes focus from outside
//! itself — a click, Tab, or the programmatic focus a link or a handoff lands there — its ring
//! expands 6 px and settles back on the web's spring over 0.46 s (`--dur-focus-pulse`).
//!
//! The web arms it in `Composer.tsx`'s card `onFocus` (a keystroke never changes focus, and a menu
//! the composer opened returns focus to a chip inside the card, so neither pulses again) and draws
//! it as a box-shadow-spread keyframe on `--spring`: only the ring's spread moves, the box, its
//! children and the caret never reflow. Rune draws the same spread as an outer stroke on the card's
//! existing shadow, sampled from the frame clock (`completion.rs`'s pattern), so the geometry and
//! timing match and nothing requests a frame while the ring rests.

use std::collections::{HashMap, HashSet};
use std::cell::{Cell, RefCell};

use rune::Easing;

use crate::theme;

thread_local! {
    static FRAME: RefCell<Pulse> = RefCell::new(Pulse::default());
    static NOW: Cell<f64> = const { Cell::new(0.0) };
    static REDUCED: Cell<bool> = const { Cell::new(false) };
}

/// Frame-local Rune presentation state (the same thread that renders El trees). Called from
/// `ui::view`, which re-commits every frame a pulse keeps alive (`active()`).
pub(crate) fn begin_frame(now: f64, reduced: bool) { NOW.set(now); REDUCED.set(reduced); }

/// One focused card, keyed the way `completion.rs` keys a todo: the chat composer and the start
/// composer are separate cards, so each pulses on its own focus gain.
pub(crate) const COMPOSER: &str = "composer";
pub(crate) const START: &str = "start-composer";

/// The frame's focus gain, at the State clock the callbacks read (`s.now`, which the poll hook has
/// already advanced this frame). Only a card the ring is not already running for arms a pulse, so a
/// re-render never restarts it; reduced motion arms nothing (the focused ring draws at rest).
pub(crate) fn arm(key: &str, now: f64) {
    FRAME.with_borrow_mut(|state| state.arm(key, now, REDUCED.get()));
}

pub(crate) fn spread(key: &str) -> Option<f32> {
    FRAME.with_borrow(|state| state.spread(key, NOW.get(), REDUCED.get()))
}

/// Focus left the card: retire its running pulse, so the next outside focus gain pulses again
/// (the web clears `is-pulsing` on outside blur the same way).
pub(crate) fn clear(key: &str) {
    FRAME.with_borrow_mut(|state| state.clear(key));
}

/// Per textual card, never a duplicated state database: only presentation memory.
#[derive(Default)]
struct Pulse {
    start: HashMap<String, f64>,
    live: HashSet<String>,
}

impl Pulse {
    fn arm(&mut self, key: &str, now: f64, reduced: bool) {
        if reduced || self.live.contains(key) { return; }
        self.live.insert(key.to_string());
        self.start.insert(key.to_string(), now);
    }

    /// The ring's grown spread at `now`: the rise reaches the pulse's grow at the spring's 45 %
    /// mark (the web keyframe's peak, riding the spring's own overshoot), then eases back to 0 as
    /// the clock runs out. `None` never draws a pulse: the card shows the ordinary focused ring,
    /// and no frame is asked for.
    fn spread(&self, key: &str, now: f64, reduced: bool) -> Option<f32> {
        let start = *self.start.get(key)?;
        if reduced { return None; }
        let t = ((now - start) / crate::theme::FOCUS_PULSE_SECONDS).clamp(0.0, 1.0) as f32;
        if t >= 1.0 { return None; }
        let eased = if t <= 0.45 {
            Easing::Piecewise(&theme::SPRING_STOPS).eval(t / 0.45)
        } else {
            // The web keyframe eases the grown ring back down to the resting one (8 px -> 2 px on
            // --ease-out): the grow shrinks from its mark back to nothing.
            1.0 - theme::EASE_OUT.eval((t - 0.45) / 0.55)
        };
        Some(theme::FOCUS_PULSE_GROW * eased)
    }

    fn clear(&mut self, key: &str) {
        self.start.remove(key);
        self.live.remove(key);
    }
}

/// A running pulse wakes a bounded series of frames while the ring travels, then no further updates:
/// idle costs nothing.
pub(crate) fn tick(now: f64, tx: &mut rune::Tx) {
    FRAME.with_borrow_mut(|state| {
        state.start.retain(|key, at| {
            let live = state.live.contains(key) && now - *at < theme::FOCUS_PULSE_SECONDS;
            if !live { state.live.remove(key); }
            live
        });
        if !state.start.is_empty() {
            // The next frame's time: a poll that keeps asking draws the ring at the display's rate until it lands.
            tx.wake_after(std::time::Duration::ZERO);
        }
    });
}

/// Whether a pulse is still within its clock (an expired one is done, not running). The poll hook
/// folds this into its changed answer, so the view re-commits each frame a pulse runs.
pub(crate) fn active() -> bool {
    let now = NOW.get();
    FRAME.with_borrow(|state| state.start.values().any(|at| now - *at < theme::FOCUS_PULSE_SECONDS))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reset() {
        FRAME.with_borrow_mut(|state| *state = Pulse::default());
    }

    #[test]
    fn the_pulse_runs_out_on_the_spring_and_settles_back() {
        reset();
        NOW.set(10.0);
        REDUCED.set(false);
        arm(COMPOSER, 10.0);
        // The rise reaches the full 6px at the spring's 45% mark, riding the spring's own overshoot.
        let before = super::spread(COMPOSER).expect("mid-pulse");
        NOW.set(10.0 + 0.45 * theme::FOCUS_PULSE_SECONDS);
        let at_peak = super::spread(COMPOSER).expect("at the mark");
        assert!((at_peak - theme::FOCUS_PULSE_GROW).abs() < 0.001, "{at_peak}");
        assert!(before < at_peak, "the ring grows into the mark: {before} -> {at_peak}");
        // Past the mark it eases back and lands on the resting ring.
        NOW.set(10.0 + theme::FOCUS_PULSE_SECONDS);
        assert_eq!(super::spread(COMPOSER), None, "the pulse ends on the resting focused ring");
    }

    #[test]
    fn reduced_motion_draws_no_pulse_and_the_resting_ring() {
        reset();
        NOW.set(10.0);
        REDUCED.set(true);
        arm(COMPOSER, 10.0);
        assert_eq!(super::spread(COMPOSER), None, "reduced motion holds the focused ring at rest");
        assert!(!super::active());
    }

    #[test]
    fn a_pulse_never_restarts_while_it_runs() {
        reset();
        NOW.set(10.0);
        REDUCED.set(false);
        arm(COMPOSER, 10.0);
        NOW.set(10.0 + 0.1);
        arm(COMPOSER, 10.0 + 0.1);
        NOW.set(10.0 + 0.1 + theme::FOCUS_PULSE_SECONDS);
        assert_eq!(super::spread(COMPOSER), None, "the re-arm during the run could not extend it");
        assert!(!super::active());
    }
}
