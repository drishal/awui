//! Signed drag samples in points and seconds. The return uses the web effort spring.
use crate::effort::{STEP, SpringState, THUMB_SPRING, spring_rested, step_spring};

#[derive(Clone, Default)]
pub(crate) struct Motion {
    samples: Vec<(f64, f32)>,
    origin: f32,
    state: SpringState,
    returning: bool,
    remainder: f64,
}

impl Motion {
    pub fn start(&mut self, time: f64) {
        self.returning = false;
        self.origin = self.state.x;
        self.samples.clear();
        self.sample(time, 0.0);
    }

    pub fn sample(&mut self, time: f64, delta: f32) {
        self.state.x = self.origin + delta;
        self.samples.retain(|(at, _)| time - at <= 0.080000001);
        self.samples.push((time, self.state.x));
    }

    pub fn sample_sheet(&mut self, time: f64, delta: f32) {
        // Match swipeOffset(), including a new grip while the sheet is above rest.
        let raw = if self.origin < 0.0 { 4.0 * self.origin } else { self.origin } + delta;
        let y = if raw < 0.0 { (raw * 0.25).max(-24.0) } else { raw };
        self.sample(time, y - self.origin);
    }

    pub fn position(&self) -> f32 { self.state.x }

    pub fn release(&mut self, time: f64, cancelled: bool, reduced: bool) -> f32 {
        self.samples.retain(|(at, _)| time - at <= 0.080000001);
        let v = match self.samples.first() {
            Some(&(at, x)) if !cancelled && time > at => (self.state.x - x) / (time - at) as f32,
            _ => 0.0,
        };
        self.state.v = v;
        self.remainder = 0.0;
        self.returning = !reduced && !spring_rested(&self.state, 0.0);
        if !self.returning { self.state = SpringState::default(); }
        v
    }

    pub fn tick(&mut self, dt: f64, reduced: bool) -> bool {
        if !self.returning { return false; }
        self.remainder += dt;
        while self.remainder >= 1.0 / 120.0 {
            self.remainder -= 1.0 / 120.0;
            step_spring(&mut self.state, 0.0, THUMB_SPRING.0, THUMB_SPRING.1, STEP);
        }
        if reduced || spring_rested(&self.state, 0.0) { *self = Self::default(); }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_held_drag_drops_stale_speed_and_stops_at_rest() {
        let mut m = Motion::default();
        m.start(0.0);
        m.sample_sheet(0.01, -140.0);
        assert_eq!(m.position(), -24.0);
        m.sample_sheet(0.02, 60.0);
        assert_eq!(m.release(0.15, false, false), 0.0);
        for _ in 0..60 { m.tick(1.0 / 60.0, false); }
        assert_eq!(m.position(), 0.0);
        assert!(!m.tick(0.1, false));
    }

    #[test]
    fn release_cancel_and_reversal_follow_web_frames() {
        for (cancel, frames) in [(false, [37.79846, 31.77907, 24.67573, 17.96973, 12.33497, 7.96164]), (true, [35.86049, 29.14482, 22.04462, 15.68407, 10.51734, 6.61092])] {
            let mut m = Motion::default();
            m.start(0.0);
            m.sample(0.2, 24.0);
            m.sample(0.28, 40.0);
            assert_eq!(m.release(0.28, cancel, false), if cancel { 0.0 } else { 200.0 });
            for expected in frames {
                assert!(m.tick(1.0 / 60.0, false));
                assert!((m.position() - expected).abs() < 0.001);
            }
            let x = m.position();
            m.start(0.4);
            assert_eq!(m.position(), x);
            m.sample(0.44, -20.0);
            assert_eq!(m.release(0.44, false, true), -500.0);
            assert_eq!(m.position(), 0.0);
            assert!(!m.tick(0.1, false));
        }
    }
}
