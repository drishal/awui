//! Sidebar width geometry persisted by `src/web/sidebar-layout.ts` and
//! `src/web/components/SidebarResizer.tsx`. Window width is explicit instead of
//! `window.innerWidth`. React state, media-query subscriptions, stored preferences,
//! focus movement, and the collapse-animation timer remain native-client effects.

use crate::words::js_round;

pub const SIDEBAR_DEFAULT: f64 = 292.0;
pub const SIDEBAR_MAX: f64 = 560.0;
/// Below this the Recent/Projects control loses its word and the search field truncates.
pub const SIDEBAR_MIN: f64 = 236.0;

/// At most half the window, but never narrower than the usable control width.
pub fn sidebar_max(window_width: f64) -> f64 { SIDEBAR_MIN.max(SIDEBAR_MAX.min(js_round(window_width * 0.5))) }

/// Restore or resize a width into the current window's available bounds.
pub fn clamp_sidebar(width: f64, window_width: f64) -> f64 { js_round(width.clamp(SIDEBAR_MIN, sidebar_max(window_width))) }

/// The key's candidate width before the resizer's clamp; unsupported keys do nothing.
pub fn sidebar_key(key: &str, width: f64, window_width: f64, shift: bool) -> Option<f64> {
    let step = if shift { 64.0 } else { 16.0 };
    match key {
        "ArrowLeft" => Some(width - step), "ArrowRight" => Some(width + step),
        "Home" => Some(SIDEBAR_MIN), "End" => Some(sidebar_max(window_width)), "Enter" => Some(SIDEBAR_DEFAULT),
        _ => None,
    }
}

/// A default-sized drag is stored as zero/unset; the native host chooses its storage key.
pub fn stored_sidebar_width(width: f64) -> Option<f64> { (width != SIDEBAR_DEFAULT).then_some(width) }

/// Below this width (and above the phone drawer's 820 px) the sidebar folds away by itself.
pub const AUTO_COLLAPSE_BELOW: f64 = 1200.0;
pub const PHONE_BELOW: f64 = 820.0;
/// From this width a folded sidebar leaves its 44 px rail; narrower, it hides completely.
pub const RAIL_MIN: f64 = 1100.0;

/// The two media queries web `useSidebarLayout` subscribes to: (auto-fold range, rail shown).
pub fn responsive_sidebar_widths(window_width: f64) -> (bool, bool) {
    (PHONE_BELOW <= window_width && window_width < AUTO_COLLAPSE_BELOW, window_width >= RAIL_MIN)
}

#[cfg(test)]
mod responsive_tests {
    use super::*;

    #[test]
    fn breakpoints_leave_a_rail_in_the_whole_auto_fold_range() {
        assert_eq!(responsive_sidebar_widths(1000.0), (true, false));
        assert_eq!(responsive_sidebar_widths(1099.0), (true, false));
        assert_eq!(responsive_sidebar_widths(1100.0), (true, true));
        assert_eq!(responsive_sidebar_widths(1199.0), (true, true));
        assert_eq!(responsive_sidebar_widths(1200.0), (false, true));
        assert_eq!(responsive_sidebar_widths(1280.0), (false, true));
        assert_eq!(responsive_sidebar_widths(390.0), (false, false));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clamps_to_the_usable_minimum_and_half_the_window() {
        assert_eq!(sidebar_max(1400.0), 560.0);
        assert_eq!(sidebar_max(300.0), SIDEBAR_MIN);
        assert_eq!(clamp_sidebar(100.0, 1400.0), SIDEBAR_MIN);
        assert_eq!(clamp_sidebar(700.0, 1400.0), 560.0);
        assert_eq!(clamp_sidebar(400.4, 1400.0), 400.0);
        assert_eq!(clamp_sidebar(SIDEBAR_DEFAULT, 500.0), 250.0);
    }

    #[test]
    fn arrows_home_end_and_enter_return_the_same_candidate() {
        assert_eq!(sidebar_key("ArrowLeft", 300.0, 1400.0, false), Some(284.0));
        assert_eq!(sidebar_key("ArrowRight", 300.0, 1400.0, true), Some(364.0));
        assert_eq!(sidebar_key("Home", 300.0, 1400.0, false), Some(236.0));
        assert_eq!(sidebar_key("End", 300.0, 1400.0, false), Some(560.0));
        assert_eq!(sidebar_key("Enter", 300.0, 1400.0, false), Some(292.0));
        assert_eq!(sidebar_key("a", 300.0, 1400.0, false), None);
        assert_eq!(stored_sidebar_width(292.0), None);
        assert_eq!(stored_sidebar_width(300.0), Some(300.0));
    }
}
