//! The clock of a "hold to confirm" press: `down` starts, `tick` advances and returns the fill 0..1,
//! firing its callback once past `hold_ms`; `up` and `cancel` reset. The caller supplies every clock value.

use serde::{Deserialize, Serialize};

/// A caller-driven hold clock.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Hold {
    pub hold_ms: f64,
    pub started: Option<f64>,
    pub fired: bool,
    pub progress: f64,
}

/// A new hold-to-confirm clock. It stores no callback: the host observes `tick`'s fire transition.
pub fn make_hold(hold_ms: f64) -> Hold { Hold { hold_ms, started: None, fired: false, progress: 0.0 } }

impl Hold {
    /// True while a press is under way.
    pub fn holding(&self) -> bool { self.started.is_some() }
    /// Start a press; another down in the same press is ignored.
    pub fn down(&mut self, now: f64) {
        if self.started.is_some() { return; }
        self.started = Some(now);
        self.fired = false;
        self.progress = 0.0;
    }
    /// Letting go early cancels; a press that already fired just ends.
    pub fn up(&mut self) { self.started = None; self.progress = 0.0; }
    /// Cancel a press and clear its fire marker.
    pub fn cancel(&mut self) { self.started = None; self.fired = false; self.progress = 0.0; }
    /// Advance the clock; the boolean says whether this tick crossed the threshold and should fire once.
    pub fn tick(&mut self, now: f64) -> TickResult {
        let Some(started) = self.started else { return TickResult::default() };
        self.progress = { let ratio = (now - started) / self.hold_ms; let ratio = if ratio > 1.0 { 1.0 } else { ratio }; if ratio < 0.0 { 0.0 } else { ratio } };
        let fire = !self.fired && now - started >= self.hold_ms;
        if fire { self.fired = true; }
        TickResult { progress: self.progress, fire }
    }
}

/// One clock advance: the ring's fill and whether to call the one-shot action now.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TickResult { pub progress: f64, pub fire: bool }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fills_and_fires_once_past_the_threshold() {
        let mut h = make_hold(600.0);
        assert!(!h.holding());
        assert_eq!(h.tick(0.0), TickResult::default());
        h.down(1000.0);
        assert!(h.holding());
        assert_eq!(h.tick(1000.0).progress, 0.0);
        assert_eq!(h.tick(1300.0).progress, 0.5);
        assert!(!h.tick(1599.0).fire);
        assert!(h.tick(1600.0).fire);
        assert_eq!(h.tick(1700.0), TickResult { progress: 1.0, fire: false });
    }

    #[test]
    fn early_release_cancels_and_the_next_press_starts_over() {
        let mut h = make_hold(600.0);
        h.down(0.0);
        h.tick(300.0);
        h.up();
        assert!(!h.holding());
        assert_eq!(h.tick(400.0), TickResult::default());
        h.down(500.0);
        h.tick(1050.0);
        h.up();
        assert!(!h.fired);
    }

    #[test]
    fn cancel_resets_without_firing() {
        let mut h = make_hold(600.0);
        h.down(0.0);
        h.tick(300.0);
        h.cancel();
        assert!(!h.holding());
        assert!(h.tick(1000.0).progress == 0.0);
        assert!(!h.fired);
    }

    #[test]
    fn second_down_during_a_press_does_not_restart() {
        let mut h = make_hold(600.0);
        h.down(100.0);
        h.down(200.0);
        assert!(h.tick(700.0).fire);
    }

    #[test]
    fn a_second_press_can_fire_again() {
        let mut h = make_hold(600.0);
        h.down(0.0);
        assert!(h.tick(700.0).fire);
        h.up();
        h.down(2000.0);
        assert!(!h.tick(2599.0).fire);
        h.up();
        assert!(!h.fired);
        h.down(3000.0);
        assert!(h.tick(3600.0).fire);
    }

    #[test]
    fn past_threshold_never_repeats_the_fire() {
        let mut h = make_hold(600.0);
        h.down(0.0);
        let fires = [100.0, 300.0, 600.0, 900.0, 1200.0].into_iter().filter(|at| h.tick(*at).fire).count();
        assert_eq!(fires, 1);
    }
}
