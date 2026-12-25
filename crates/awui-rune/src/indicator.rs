//! Persistent marks share Rune's timer-driven loop scheduling, never a second
//! full-display-rate clock. Its viewport and window visibility gates decide
//! when these loops run; finite motion keeps its authored sampling curve.

use rune::{El, LoopSpec};

/// Cap a persistent indicator at the shared 30 Hz css clock (`--indicator-fps`).
/// Reduced motion and the engine's offscreen/hidden-window gating still apply.
pub(crate) fn indicator(mark: El, spec: LoopSpec) -> El {
    mark.looping(spec.fps(crate::theme::INDICATOR_FPS))
}

#[cfg(test)]
mod tests {
    use rune::{Env, Runtime, el};
    use rune::LoopSpec;
    use crate::theme;

    #[test]
    fn every_persistent_indicator_sleeps_between_samples_and_under_reduce() {
        for reduced in [false, true] {
            let mut rt = Runtime::new((), |_, _| crate::indicator::indicator(el().size(14.0, 14.0), LoopSpec::rotation(2.6)), (100.0, 100.0), Env::new(true, 1.0));
            if reduced { rt.set_system_reduced_motion(true); }
            assert!(!rt.frame(0.0), "a persistent mark never requests continuous frames");
            if reduced {
                assert_eq!(rt.wake_deadline(), None, "reduced motion holds the mark still");
            } else {
                let due = rt.wake_deadline().expect("a visible indicator wakes at its own rate");
                assert!((due - 1.0 / f64::from(theme::INDICATOR_FPS)).abs() < 0.0001, "{due}");
            }
        }
    }

    #[test]
    fn offscreen_indicators_do_not_arm_a_frame_or_timer() {
        let mut rt = Runtime::new((), |_, _| el().size(100.0, 100.0).child(crate::indicator::indicator(el().absolute(0.0, 5_000.0).size(14.0, 14.0), LoopSpec::rotation(2.6))), (100.0, 100.0), Env::new(true, 1.0));
        assert!(!rt.frame(0.0));
        assert_eq!(rt.wake_deadline(), None);
    }
}
