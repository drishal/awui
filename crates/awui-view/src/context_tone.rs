//! The context ring's colour and draw thresholds (`src/web/context-tone.ts`, ported): quiet until the
//! window is 75 % full, the warning tone from there, and danger from 90 %. Pure, so a unit test pins the
//! two lines and the ring only maps the tone onto its CSS classes; the colours themselves are CSS tokens
//! (--warn, --danger), never values here.

use awui_client::ContextUsage;
use serde::{Deserialize, Serialize};

/// The share of the window where the ring turns amber.
pub const CONTEXT_WARN_PERCENT: f64 = 75.0;
/// The share of the window where the ring turns red.
pub const CONTEXT_DANGER_PERCENT: f64 = 90.0;

/// The ring's tone (`ContextTone`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ContextTone { Ok, Warn, Danger }

/// How full the context is, as the ring's tone (`contextTone`).
pub fn context_tone(percent: f64) -> ContextTone {
    if percent >= CONTEXT_DANGER_PERCENT {
        return ContextTone::Danger;
    }
    if percent >= CONTEXT_WARN_PERCENT {
        return ContextTone::Warn;
    }
    ContextTone::Ok
}

/// Whether the harness reported enough for the ring to be drawn: a percentage is the one figure every
/// harness that knows its window also knows. A zero (or a fraction of a percent) stays hidden, since an
/// empty ring reads like a spinner (`hasContextFigure`). The caller reads `percent` only when this says so.
pub fn has_context_figure(context: Option<&ContextUsage>) -> bool {
    context.is_some_and(|context| context.percent.is_some_and(|percent| percent >= 0.5))
}

/// The share the ring draws, in tenths of a percent — the same step as the capacity bar's slices. A token
/// tick is a fraction of that (a hundredth of a percent on a 100k window), and repainting the arc, its
/// meniscus, and the bar for it would be work nobody can see (`ringPercent`).
pub fn ring_percent(percent: f64) -> f64 {
    (crate::words::js_round(percent * 10.0) / 10.0).clamp(0.0, 100.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn context(value: serde_json::Value) -> Option<ContextUsage> { serde_json::from_value(value).ok() }

    #[test]
    fn stays_quiet_until_the_window_is_75_percent_full() {
        assert_eq!(context_tone(0.0), ContextTone::Ok);
        assert_eq!(context_tone(42.0), ContextTone::Ok);
        assert_eq!(context_tone(74.9), ContextTone::Ok);
    }

    #[test]
    fn turns_amber_at_75_and_stays_amber_below_90() {
        assert_eq!(context_tone(75.0), ContextTone::Warn);
        assert_eq!(context_tone(82.0), ContextTone::Warn);
        assert_eq!(context_tone(89.9), ContextTone::Warn);
    }

    #[test]
    fn turns_red_at_90_and_keeps_the_red_past_it() {
        assert_eq!(context_tone(90.0), ContextTone::Danger);
        assert_eq!(context_tone(100.0), ContextTone::Danger);
    }

    #[test]
    fn pins_the_two_lines_the_ring_draws_against() {
        assert_eq!(CONTEXT_WARN_PERCENT, 75.0);
        assert_eq!(CONTEXT_DANGER_PERCENT, 90.0);
        assert_eq!(context_tone(CONTEXT_WARN_PERCENT - 0.1), ContextTone::Ok);
        assert_eq!(context_tone(CONTEXT_DANGER_PERCENT - 0.1), ContextTone::Warn);
    }

    #[test]
    fn hides_the_ring_while_the_harness_cannot_say_how_full_the_window_is() {
        assert!(!has_context_figure(None));
        assert!(!has_context_figure(context(json!({"tokens": null, "window": 200_000, "percent": null})).as_ref()));
        assert!(!has_context_figure(context(json!({"tokens": 0, "window": 200_000, "percent": 0})).as_ref()));
        assert!(!has_context_figure(context(json!({"tokens": 0.8, "window": 200_000, "percent": 0.4})).as_ref()));
        assert!(has_context_figure(context(json!({"tokens": 1, "window": 200_000, "percent": 0.5})).as_ref()));
        assert!(has_context_figure(context(json!({"tokens": 100_000, "window": 200_000, "percent": 50})).as_ref()));
    }

    #[test]
    fn draws_the_share_in_tenths_of_a_percent() {
        assert_eq!(ring_percent(42.44), 42.4);
        assert_eq!(ring_percent(42.45), 42.5);
        assert_eq!(ring_percent(0.04), 0.0);
        assert_eq!(ring_percent(-1.0), 0.0);
        assert_eq!(ring_percent(120.0), 100.0);
    }
}
