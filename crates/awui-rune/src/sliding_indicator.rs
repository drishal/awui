//! SlidingIndicator's horizontal insets. Like composer_pulse, sample on the view clock only
//! while a face is moving. No frame or matched motion on the box can interpolate it a second time.
use crate::theme;
use rune::Easing;
use std::{cell::RefCell, collections::HashMap};

#[derive(Clone, Copy, PartialEq)]
struct Edges(f32, f32);

struct Flight {
    from: Edges,
    to: Edges,
    start: f64,
    arrival: bool,
    seen: bool,
}

impl Flight {
    fn sample(&self, now: f64) -> (Edges, f32) {
        let elapsed = (now - self.start).max(0.0) as f32;
        if self.from == self.to { return (self.to, 1.0); }
        if self.arrival {
            return (self.to, theme::EASE_OUT.eval((elapsed / theme::TAB_IN.logical_duration()).min(1.0)));
        }
        let lead = theme::EASE_OUT.eval((elapsed / 0.16).min(1.0));
        // CSS delays the tail half a lead beat and bounds the spring at its first crossing.
        let lag = Easing::Piecewise(&theme::SPRING_STOPS)
            .eval(((elapsed - 0.08) / theme::SPRING_CURVE.logical_duration()).clamp(0.0, 1.0)).min(1.0);
        let right = self.to.0 + self.to.1 >= self.from.0 + self.from.1;
        let (l, r) = if right { (lag, lead) } else { (lead, lag) };
        let mix = |a, b, t| if t == 1.0 { b } else { a + (b - a) * t };
        (Edges(mix(self.from.0, self.to.0, l), mix(self.from.1, self.to.1, r)), 1.0)
    }

    fn retarget(&mut self, to: Edges, now: f64, jump: bool) {
        self.from = self.sample(now).0;
        self.to = to;
        self.start = now;
        self.arrival = jump;
    }
}

#[derive(Default)]
struct Frame {
    now: f64,
    simple: bool,
    moving: bool,
    faces: HashMap<String, Flight>,
}

thread_local! { static FRAME: RefCell<Frame> = RefCell::new(Frame::default()); }

pub(crate) fn begin_frame(now: f64, simple: bool) {
    FRAME.with_borrow_mut(|frame| {
        frame.faces.retain(|_, face| std::mem::take(&mut face.seen));
        frame.now = now;
        frame.simple = simple;
        frame.moving = false;
    });
}

pub(crate) fn tick(tx: &mut rune::Tx) -> bool {
    let moving = FRAME.with_borrow(|frame| frame.moving);
    if moving { tx.wake_after(std::time::Duration::ZERO); }
    moving
}

/// Return the painted left, width and TAB_IN progress. A missing face mounts at rest.
pub(crate) fn place(key: &str, left: f32, width: f32, jump: bool, drag: bool) -> (f32, f32, f32) {
    FRAME.with_borrow_mut(|frame| {
        let now = frame.now;
        let to = Edges(left, left + width);
        let face = frame.faces.entry(key.to_owned()).or_insert(Flight {
            from: to, to, start: now, arrival: false, seen: true,
        });
        face.seen = true;
        if frame.simple || drag || width <= 0.0 || face.to.1 <= face.to.0 {
            face.from = to;
            face.to = to;
        } else if face.to != to {
            face.retarget(to, now, jump);
        }
        let (edges, progress) = face.sample(now);
        if edges == to && progress == 1.0 { face.from = to; }
        else { frame.moving = true; }
        (edges.0, edges.1 - edges.0, progress)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_edges_reverse_from_the_sample_and_stop_at_the_tab() {
        let mut f = Flight { from: Edges(440.0, 660.0), to: Edges(0.0, 220.0), start: 0.0, arrival: false, seen: true };
        for [at, value] in theme::SPRING_STOPS {
            let drawn = f.sample(0.08 + 0.38 * at as f64).0;
            assert!((drawn.1 - (660.0 - 440.0 * value.min(1.0))).abs() < 0.001);
        }
        let mid = f.sample(0.15).0;
        assert!(mid.0 < 1.0 && mid.1 > 300.0);
        f.retarget(Edges(440.0, 660.0), 0.15, false);
        assert!(f.sample(0.15).0 == mid);
        for frame in 0..60 {
            let Edges(l, r) = f.sample(0.15 + frame as f64 / 120.0).0;
            assert!(l >= mid.0 && l <= 440.0 && r >= mid.1 && r <= 660.0 && r - l >= 219.99);
        }
    }

    #[test]
    fn keyboard_arrives_in_place_and_simple_bars_cancel_motion() {
        begin_frame(0.0, false);
        place("tabs", 0.0, 90.0, false, false);
        assert_eq!(place("tabs", 200.0, 100.0, true, false), (200.0, 100.0, 0.0));
        begin_frame(0.05, false);
        let (x, w, p) = place("tabs", 200.0, 100.0, false, false);
        assert!(x == 200.0 && w == 100.0 && p > 0.0 && p < 1.0);
        begin_frame(0.06, true);
        assert_eq!(place("tabs", 0.0, 90.0, false, false), (0.0, 90.0, 1.0));
        assert!(!FRAME.with_borrow(|frame| frame.moving));
    }
}
