//! Which way the sidebar's session list slides when its view changes: leaving a folder for all projects goes back
//! (the new list comes from the left), and everything else goes forward (from the right). Keys are `all` or a
//! workspace id. This is `src/web/view-slide.ts`; the host owns the animation and reduced-motion policy.

use serde::{Deserialize, Serialize};

/// The slide's duration, in milliseconds.
pub const VIEW_SLIDE_MS: u32 = 190;
/// How far a forward slide starts from, in pixels; a backward one starts negative.
pub const VIEW_SLIDE_OFFSET: i32 = 22;

/// Which side the incoming view enters from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ViewSlideDirection {
    Forward,
    Back,
}

/// Go back only when leaving a folder for all projects.
pub fn view_slide_direction(previous: &str, next: &str) -> ViewSlideDirection {
    if previous != "all" && next == "all" { ViewSlideDirection::Back } else { ViewSlideDirection::Forward }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn goes_forward_into_a_folder_and_from_one_to_another() {
        assert_eq!(view_slide_direction("all", "w1"), ViewSlideDirection::Forward);
        assert_eq!(view_slide_direction("w1", "w2"), ViewSlideDirection::Forward);
    }

    #[test]
    fn goes_back_only_when_leaving_a_folder_for_all_projects() {
        assert_eq!(view_slide_direction("w1", "all"), ViewSlideDirection::Back);
        assert_eq!(view_slide_direction("all", "all"), ViewSlideDirection::Forward);
        assert_eq!(view_slide_direction("w1", "w1"), ViewSlideDirection::Forward);
    }

    #[test]
    fn timing_and_offset_are_the_webs() {
        assert_eq!(VIEW_SLIDE_MS, 190);
        assert_eq!(VIEW_SLIDE_OFFSET, 22);
    }
}
