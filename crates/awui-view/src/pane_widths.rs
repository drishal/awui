//! Pane widths and keyboard-resize geometry, ported from `src/web/pane-widths.ts`.
//! The widths retained here are the only values CSS and persistence receive. Browser
//! storage, pointer event handling, and React memoization remain in the native host.

use crate::words::{js_number_to_string, js_round};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const MAIN_MIN: f64 = 360.0;
const PANE_MIN: [(&str, f64); 5] = [("side", 320.0), ("terminal", 320.0), ("github", 340.0), ("document", 300.0), ("context", 220.0)];

/// Which panes the layout recognizes, in the same order the browser stores them.
pub const PANE_KINDS: [&str; 5] = ["side", "terminal", "github", "document", "context"];

/// A pane's smallest usable width, where its own header's controls still fit.
pub fn pane_min(kind: &str) -> Option<f64> { PANE_MIN.iter().find(|(name, _)| *name == kind).map(|(_, min)| *min) }

/// The minimum and maximum a pane may take from the chat.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PaneBounds { pub min: f64, pub max: f64 }

/// Bounds from one pane's current width and the main chat's width.
pub fn pane_bounds(kind: &str, width: f64, main_width: f64) -> PaneBounds {
    let min = pane_min(kind).expect("a pane kind declared by the protocol");
    let room = js_round(width + main_width - MAIN_MIN);
    let cap = if kind == "context" { 560.0 } else { f64::INFINITY };
    PaneBounds { min, max: min.max(cap.min(room)) }
}

/// Round a drag or key position into its bounds; panic on reversed bounds.
pub fn clamp_pane(width: f64, bounds: PaneBounds) -> f64 { js_round(width.clamp(bounds.min, bounds.max)) }

/// Enter means reset to the stylesheet's flexible default; arrow keys move the edge.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum PaneKey { Reset, Width(f64), Ignored }

/// Resolve one handle key. Shift takes the larger step.
pub fn pane_key(key: &str, width: f64, bounds: PaneBounds, shift: bool) -> PaneKey {
    if key == "Enter" { return PaneKey::Reset; }
    if key == "Home" { return PaneKey::Width(bounds.min); }
    if key == "End" { return PaneKey::Width(bounds.max); }
    if key != "ArrowLeft" && key != "ArrowRight" { return PaneKey::Ignored; }
    let step = if shift { 64.0 } else { 16.0 };
    PaneKey::Width(clamp_pane(width + step * if key == "ArrowLeft" { 1.0 } else { -1.0 }, bounds))
}

/// Width names to CSS declarations (`side` -> `--pane-side: 640px`).
pub fn pane_style(widths: &BTreeMap<String, f64>) -> BTreeMap<String, String> {
    widths.iter().filter(|(_, width)| width.is_finite()).map(|(kind, width)| (format!("--pane-{kind}"), format!("{}px", js_number_to_string(*width)))).collect()
}

/// Read an untrusted persisted width object, defensively against hand-edited or older values.
pub fn read_pane_widths(raw: &serde_json::Value) -> BTreeMap<String, f64> {
    let Some(raw) = raw.as_object() else { return BTreeMap::new(); };
    PANE_KINDS.iter().filter_map(|kind| {
        let value = raw.get(*kind)?.as_f64()?;
        (value.is_finite() && value >= pane_min(kind).unwrap() && value < 10_000.0).then_some(((*kind).into(), js_round(value)))
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_pane_takes_the_main_chats_room_without_crossing_its_own_min() {
        assert_eq!(pane_bounds("terminal", 600.0, 1000.0), PaneBounds { min: 320.0, max: 1240.0 });
        assert_eq!(pane_bounds("document", 500.0, MAIN_MIN), PaneBounds { min: 300.0, max: 500.0 });
        assert_eq!(pane_bounds("side", 200.0, 100.0), PaneBounds { min: 320.0, max: 320.0 });
        assert_eq!(pane_bounds("context", 280.0, 3000.0).max, 560.0);
    }

    #[test]
    fn clamps_rounds_and_answers_handle_keys() {
        let bounds = PaneBounds { min: 300.0, max: 900.0 };
        assert_eq!(clamp_pane(120.0, bounds), 300.0);
        assert_eq!(clamp_pane(1200.0, bounds), 900.0);
        assert_eq!(clamp_pane(456.6, bounds), 457.0);
        assert_eq!(pane_key("ArrowLeft", 500.0, bounds, false), PaneKey::Width(516.0));
        assert_eq!(pane_key("ArrowRight", 500.0, bounds, false), PaneKey::Width(484.0));
        assert_eq!(pane_key("ArrowLeft", 500.0, bounds, true), PaneKey::Width(564.0));
        assert_eq!(pane_key("ArrowRight", 310.0, bounds, true), PaneKey::Width(300.0));
        assert_eq!(pane_key("Home", 500.0, bounds, false), PaneKey::Width(300.0));
        assert_eq!(pane_key("End", 500.0, bounds, false), PaneKey::Width(900.0));
        assert_eq!(pane_key("Enter", 500.0, bounds, false), PaneKey::Reset);
        assert_eq!(pane_key("a", 500.0, bounds, false), PaneKey::Ignored);
    }

    #[test]
    fn writes_only_real_widths_and_drops_untrusted_storage() {
        let style = pane_style(&BTreeMap::from([("side".into(), 640.0), ("context".into(), 300.0)]));
        assert_eq!(style.get("--pane-side").unwrap(), "640px");
        assert_eq!(style.get("--pane-context").unwrap(), "300px");
        assert!(read_pane_widths(&json!({"terminal":"wide","github":12,"document":300,"context":301.4,"other":500})).contains_key("context"));
        assert!(!read_pane_widths(&json!({"terminal":"wide","github":12,"document":300,"context":301.4,"other":500})).contains_key("side"));
        assert!(!read_pane_widths(&json!({"github":12})).contains_key("github"));
        assert!(read_pane_widths(&json!(null)).is_empty());
        assert!(read_pane_widths(&json!([1,2])).is_empty());
    }
}
