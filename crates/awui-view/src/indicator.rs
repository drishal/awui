//! The geometry of a sliding face: the underline gliding to the active tab, the pill stretching to
//! the chosen option, and the fill following the open section down the settings rail. Pure maths;
//! the component measures viewport pixels and passes them here, in either direction.

use serde::{Deserialize, Serialize};

/// An item's position and length along its strip.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct IndicatorBox {
    /// Where the item starts along the strip, in viewport pixels.
    pub offset: f64,
    /// How long it is along the strip.
    pub size: f64,
}

/// The active item's box against its strip, in strip coordinates, rounded to whole pixels.
pub fn indicator_rect(boxes: &[IndicatorBox], active: usize, strip_offset: f64) -> Option<IndicatorBox> {
    let box_ = *boxes.get(active)?;
    if box_.size <= 0.0 { return None; }
    Some(IndicatorBox { offset: crate::words::js_round(box_.offset - strip_offset), size: crate::words::js_round(box_.size.max(0.0)) })
}

/// Which face edge leads a glide.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LeadingEdge { Start, End }

/// The edge that leads the glide: the far edge moves away from the strip's start; the near edge returns.
pub fn leading_edge(from: Option<IndicatorBox>, to: IndicatorBox) -> LeadingEdge {
    let Some(from) = from else { return LeadingEdge::Start };
    let from_mid = from.offset + from.size / 2.0;
    let to_mid = to.offset + to.size / 2.0;
    if to_mid >= from_mid { LeadingEdge::End } else { LeadingEdge::Start }
}

/// The two insets left at the strip's start and end. A negative far inset preserves width off-screen.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct EdgeInsets { pub start: f64, pub end: f64 }

/// The face's two insets along the strip: room at the start edge and at the end edge.
pub fn edge_insets(rect: IndicatorBox, strip_size: f64) -> EdgeInsets { EdgeInsets { start: rect.offset, end: crate::words::js_round(strip_size - rect.offset - rect.size) } }

#[cfg(test)]
mod tests {
    use super::*;

    fn at(offset: f64, size: f64) -> IndicatorBox { IndicatorBox { offset, size } }

    #[test]
    fn takes_the_active_box_in_strip_coordinates_rounded_to_pixels() {
        let boxes = [at(100.4, 80.2), at(181.6, 60.9), at(243.1, 0.0)];
        assert_eq!(indicator_rect(&boxes, 0, 100.0), Some(at(0.0, 80.0)));
        assert_eq!(indicator_rect(&boxes, 1, 100.0), Some(at(82.0, 61.0)));
        assert_eq!(indicator_rect(&boxes, 5, 100.0), None);
        assert_eq!(indicator_rect(&boxes, 2, 100.0), None);
        assert_eq!(indicator_rect(&[], 0, 100.0), None);
    }

    #[test]
    fn keeps_an_item_past_the_strips_visible_end() {
        assert_eq!(indicator_rect(&[at(900.0, 50.0)], 0, 100.0), Some(at(800.0, 50.0)));
        assert_eq!(indicator_rect(&[at(90.0, 50.0)], 0, 100.0), Some(at(-10.0, 50.0)));
    }

    #[test]
    fn measures_a_downward_strip_the_same_way() {
        let rail = [at(213.6, 32.0), at(247.6, 32.0), at(281.2, 32.0)];
        assert_eq!(indicator_rect(&rail, 2, 195.0), Some(at(86.0, 32.0)));
    }

    #[test]
    fn leads_the_move_and_handles_first_draw_and_equal_centres() {
        assert_eq!(leading_edge(Some(at(0.0, 80.0)), at(100.0, 80.0)), LeadingEdge::End);
        assert_eq!(leading_edge(Some(at(100.0, 80.0)), at(0.0, 80.0)), LeadingEdge::Start);
        assert_eq!(leading_edge(None, at(100.0, 80.0)), LeadingEdge::Start);
        assert_eq!(leading_edge(Some(at(100.0, 80.0)), at(100.0, 80.0)), LeadingEdge::End);
        assert_eq!(leading_edge(Some(at(120.0, 32.0)), at(156.0, 32.0)), LeadingEdge::End);
        assert_eq!(leading_edge(Some(at(156.0, 32.0)), at(120.0, 32.0)), LeadingEdge::Start);
    }

    #[test]
    fn leaves_insets_at_both_ends_and_allows_a_negative_far_inset() {
        assert_eq!(edge_insets(at(40.0, 80.0), 300.0), EdgeInsets { start: 40.0, end: 180.0 });
        assert_eq!(edge_insets(at(86.0, 32.0), 195.0), EdgeInsets { start: 86.0, end: 77.0 });
        assert_eq!(edge_insets(at(280.0, 50.0), 300.0), EdgeInsets { start: 280.0, end: -30.0 });
        assert_eq!(edge_insets(at(10.0, 40.0), 300.6), EdgeInsets { start: 10.0, end: 251.0 });
    }
}
