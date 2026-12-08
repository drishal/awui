//! The start screen's hairline sheet (`src/web/hero-grid.ts`, ported): where its lines are at a moment.
//! The painted frame is genuinely canvas-bound (a 2-D radial-gradient mask), so `drawSheet` stays in the
//! web client; the geometry the sheet animates with is ported. It is drawn, not animated in CSS, for two
//! measured reasons. A 1px line that a compositor slides by a fraction of a pixel is resampled by Chromium
//! (it flickers between one sharp pixel and two faint ones, so the grid reads as uneven) and snapped to
//! whole pixels by Firefox (a 6 px/s drift becomes six ticks a second). Here every line is a soft stroke
//! whose total ink is the same wherever it falls, and every line shares one phase, so the sheet moves
//! smoothly and evenly in both.

use serde::{Deserialize, Serialize};

/// The window is square, 288px: the mark sits in the middle of a cell, 12 cells across (`SHEET_SIZE`).
pub const SHEET_SIZE: f64 = 288.0;
/// One cell of the sheet. A whole cell of travel is the loop, so its seam is invisible (`CELL`).
pub const CELL: f64 = 24.0;
/// How fast the sheet travels, in pixels a second along each axis (`SPEED`).
pub const SPEED: f64 = 6.0;
/// A line's width and the share of the colour's alpha it keeps: 1.5px at 70% is the ink of the old 1px hairline.
pub const LINE_WIDTH: f64 = 1.5;
pub const LINE_ALPHA: f64 = 0.7;

/// How far the sheet has travelled `ms` into its run, wrapped to one cell (`sheetOffset`).
pub fn sheet_offset(ms: f64) -> f64 {
    ((ms.max(0.0) / 1000.0) * SPEED) % CELL
}

/// The centres of the lines along one axis for a given offset: half a cell in, so the glyph sits mid-cell (`linePositions`).
pub fn line_positions(offset: f64, size: f64) -> Vec<f64> {
    let mut out: Vec<f64> = Vec::new();
    let mut at = CELL / 2.0 - CELL + offset;
    while at <= size + CELL {
        out.push(at);
        at += CELL;
    }
    out
}

/// The frame `drawSheet` paints, as data a canvas host binds: the line centres along each axis, and the
/// window fade's ellipse. The web client draws it; a native host paints the same geometry (`SheetFrame`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SheetFrame {
    pub size: f64,
    /// Line centres along the vertical axis; the same run draws the horizontal ones.
    pub lines: Vec<f64>,
    /// The line's width and the share of the colour's alpha it keeps.
    pub line_width: f64,
    pub line_alpha: f64,
    /// The window fade: an ellipse 60% of the width by 50% of the height centred a little above the
    /// middle, solid out to a fifth of its radius and gone by 62%.
    pub fade_cx: f64,
    pub fade_cy: f64,
    pub fade_rx: f64,
    pub fade_ry: f64,
    pub fade_solid: f64,
    pub fade_gone: f64,
}

/// The one frame at `offset` (`SheetFrame`'s constructor, `drawSheet`'s data).
pub fn sheet_frame(offset: f64, size: f64) -> SheetFrame {
    SheetFrame {
        size,
        lines: line_positions(offset, size),
        line_width: LINE_WIDTH,
        line_alpha: LINE_ALPHA,
        fade_cx: size * 0.5,
        fade_cy: size * 0.38,
        fade_rx: size * 0.6,
        fade_ry: size * 0.5,
        fade_solid: 0.2,
        fade_gone: 0.62,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starts_at_rest_and_wraps_at_one_cell() {
        assert_eq!(sheet_offset(0.0), 0.0);
        assert_eq!(sheet_offset(-50.0), 0.0);
        assert!((sheet_offset(1000.0) - SPEED).abs() < 1e-9, "{}", sheet_offset(1000.0));
        assert!((sheet_offset((CELL / SPEED) * 1000.0) - 0.0).abs() < 1e-9);
        assert!((sheet_offset((CELL / SPEED) * 1000.0 + 500.0) - SPEED / 2.0).abs() < 1e-9);
    }

    #[test]
    fn repeats_its_lines_after_one_cell_of_travel() {
        let at = |offset: f64| line_positions(offset, SHEET_SIZE).iter().map(|x| ((x + CELL * 100.0) % CELL).round()).collect::<Vec<_>>();
        let first = at(0.0);
        assert!(first.iter().all(|x| (*x - first[0]).abs() < 1e-9));
        assert!((at(CELL - 0.0001)[0] - first[0]).abs() < 1e-6);
    }

    #[test]
    fn covers_the_whole_window_with_lines_a_cell_apart() {
        let lines = line_positions(7.0, SHEET_SIZE);
        for pair in lines.windows(2) {
            assert!((pair[1] - pair[0] - CELL).abs() < 1e-9);
        }
        assert!(lines.first().unwrap() <= &0.0);
        assert!(lines.last().unwrap() >= &SHEET_SIZE);
    }
}
