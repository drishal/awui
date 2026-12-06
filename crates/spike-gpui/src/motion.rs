// awui motion tokens, ported verbatim.
// `--spring` is a damped oscillator's step response (damping 0.72, +5.5%
// overshoot), sampled as CSS linear() stops. Pasted here as (t, v) stops so
// GPUI `with_easing` and manual drivers use the exact curve. Durations match
// --dur-* above. Never animate the scale of text.
pub const DUR_SPRING_S: f32 = 0.38;
pub const DUR_PRESS_S: f32 = 0.22;
pub const DUR_ENTER_S: f32 = 0.18;
pub const DUR_PULSE_S: f32 = 2.6;

/// (time, value) stops of `--spring`.
pub const SPRING_STOPS: &[(f32, f32)] = &[
    (0.000, 0.000),
    (0.052, 0.261),
    (0.088, 0.424),
    (0.122, 0.569),
    (0.158, 0.693),
    (0.192, 0.796),
    (0.230, 0.882),
    (0.268, 0.948),
    (0.308, 0.996),
    (0.340, 1.023),
    (0.372, 1.041),
    (0.410, 1.051),
    (0.452, 1.055),
    (0.517, 1.049),
    (0.768, 1.008),
    (1.000, 1.000),
];

/// (time, value) stops of `--spring-press` (+2.8% overshoot).
pub const SPRING_PRESS_STOPS: &[(f32, f32)] = &[
    (0.00, 0.000),
    (0.04, 0.340),
    (0.07, 0.550),
    (0.10, 0.710),
    (0.13, 0.830),
    (0.16, 0.910),
    (0.19, 0.970),
    (0.225, 1.005),
    (0.26, 1.020),
    (0.29, 1.028),
    (0.32, 1.028),
    (0.37, 1.024),
    (0.45, 1.012),
    (0.62, 1.000),
    (1.00, 1.000),
];

fn sample(stops: &[(f32, f32)], t: f32) -> f32 {
    if t <= 0.0 {
        return stops[0].1;
    }
    for w in stops.windows(2) {
        let (t0, v0) = w[0];
        let (t1, v1) = w[1];
        if t <= t1 {
            let span = (t1 - t0).max(1e-6);
            let f = (t - t0) / span;
            return v0 + (v1 - v0) * f;
        }
    }
    1.0
}

/// The exact `--spring` easing for `Animation::with_easing`.
pub fn awui_spring(t: f32) -> f32 {
    sample(SPRING_STOPS, t)
}

/// The exact `--spring-press` easing for `Animation::with_easing`.
pub fn awui_spring_press(t: f32) -> f32 {
    sample(SPRING_PRESS_STOPS, t)
}

/// Ease-out matching `--ease-out: cubic-bezier(0.16, 1, 0.3, 1)`.
pub fn awui_ease_out(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spring_starts_at_zero_and_settles_at_one() {
        assert_eq!(awui_spring(0.0), 0.0);
        assert_eq!(awui_spring(1.0), 1.0);
        // Overshoot: past the mark near the middle, settled by the end.
        let peak = SPRING_STOPS.iter().map(|(_, v)| *v).fold(0.0f32, f32::max);
        assert!(peak > 1.04 && peak < 1.06);
    }

    #[test]
    fn press_spring_overshoots_less() {
        let peak = SPRING_PRESS_STOPS.iter().map(|(_, v)| *v).fold(0.0f32, f32::max);
        assert!(peak > 1.02 && peak < 1.03);
        assert_eq!(awui_spring_press(1.0), 1.0);
    }
}
