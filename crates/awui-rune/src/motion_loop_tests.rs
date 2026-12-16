//! A run's looping marks keep the web's clocks, sampled frame by frame: a running call's `Spinner` turns once every 0.8 s,
//! linear (`.spinner`), and the card's `RaySpinner` swells its eight rays in a ring on `--dur-pulse` without turning
//! (`.rays path`'s `ray-fade`, each ray an eighth of the clock ahead).

use crate::model::{Kind, Status, ToolCall};
use crate::motion_fold_tests::{FRAME, runtime_with, turn};

/// `ray-fade` at `p` of its loop: lit, 0.4 at half, lit, CSS `ease-in-out` each way.
fn ray_fade(p: f64) -> f32 {
    let p = p.rem_euclid(1.0);
    let ease = |x: f64| rune::Easing::cubic(0.42, 0.0, 0.58, 1.0).eval(x as f32);
    if p <= 0.5 { 1.0 - 0.6 * ease(p / 0.5) } else { 0.4 + 0.6 * ease((p - 0.5) / 0.5) }
}

fn running(reduced: bool) -> rune::Runtime<crate::State> {
    let mut t = turn();
    t.running = true;
    t.answer.clear();
    if let Some(p) = &mut t.process {
        p.live = true;
        let mut call = ToolCall::new("t9", Kind::Command, "Bash", "npm test");
        call.status = Status::Running;
        p.steps.push(crate::model::Step::Tool(call));
    }
    runtime_with(vec![t], reduced)
}

fn turn_of(rt: &rune::Runtime<crate::State>, key: &str) -> f32 {
    rt.presented_pose(key).map_or(f32::NAN, |p| p.rotation())
}

/// A rotation loop's turn this frame (its phase of a whole turn, in radians).
fn spun(rt: &rune::Runtime<crate::State>, key: &str) -> f32 {
    let e = rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key));
    e.and_then(|e| e.loop_phase).map_or(0.0, |p| (p * std::f64::consts::TAU) as f32)
}

#[test]
fn a_running_calls_spinner_turns_once_every_0_8_s_linear() {
    let mut rt = running(false);
    let mut last = spun(&rt, "spinner");
    let step = std::f32::consts::TAU * (FRAME / 0.8) as f32;
    for i in 0..96 {
        rt.frame(FRAME);
        let now = spun(&rt, "spinner");
        let moved = (now - last).rem_euclid(std::f32::consts::TAU);
        assert!((moved - step).abs() < 1e-3, "frame {i}: turned {moved:.5} rad, the web's linear 0.8 s turn is {step:.5}");
        last = now;
    }
}

#[test]
fn the_cards_rays_swell_in_a_travelling_ring_without_turning() {
    let mut rt = running(false);
    // Ray 0's opacity tells the clock's phase; every other ray stands k/8 of it further on.
    for _ in 0..40 {
        rt.frame(FRAME);
        assert!(turn_of(&rt, "rays").abs() < 1e-6 && spun(&rt, "rays").abs() < 1e-6, "the ring never turns");
        let opacity = |k: usize| rt.presented(&format!("ray-{k}")).map_or(f32::NAN, |(_, o)| o);
        // Find the phase from ray 0 and ray 2 (ray 0 alone is ambiguous between the falling and rising halves).
        let phase = (0..1000).map(|n| n as f64 / 1000.0).min_by(|a, b| {
            let fit = |p: f64| (ray_fade(p) - opacity(0)).abs() + (ray_fade(p + 0.25) - opacity(2)).abs();
            fit(*a).total_cmp(&fit(*b))
        }).unwrap();
        for k in 0..8 {
            let web = ray_fade(phase + k as f64 / 8.0);
            assert!((opacity(k) - web).abs() < 0.01, "ray {k}: {:.4} vs the web's {web:.4}", opacity(k));
        }
    }
}

#[test]
fn reduced_motion_holds_the_spinner_and_lights_every_ray() {
    let mut rt = running(true);
    for _ in 0..30 {
        rt.frame(FRAME);
        assert!(spun(&rt, "spinner").abs() < 1e-6, "the spinner holds still");
    }
    for k in 0..8 {
        let o = rt.presented(&format!("ray-{k}")).map_or(f32::NAN, |(_, o)| o);
        assert!((o - 1.0).abs() < 1e-3, "ray {k} is lit: {o}");
    }
}
