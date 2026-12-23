//! The model picker pours out of its chip (`src/web/model-pour.ts`): behind the panel's words a bare surface grows from
//! the chip's own box to the panel's, on the status island's springs, and the words come into focus inside it once it has
//! most of its size. Only that empty surface changes size. The words are laid out once, at rest, and are cut to the
//! surface while it moves, so nothing is scaled. Like `sliding_indicator`, it is sampled on the view clock only while it
//! moves; the springs are closed-form, so a dropped frame costs nothing.
//!
//! Shutting is Rune's own removal (`picker_ui::model_popup`): what has left the tree cannot be sampled here.

use rune::Spring;

use crate::State;

/// Where a panel's pour stands.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Pour {
    /// Just opened: its panel has not been laid out yet, so there is no box to grow to.
    New,
    /// Pouring since this time.
    Since(f64),
    Rest,
}

/// The surface's box in the panel's own coordinates, its corner, and how clear the words are.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Surface {
    pub left: f32,
    pub top: f32,
    pub w: f32,
    pub h: f32,
    pub radius: f32,
    pub ink: f32,
}

/// The longest a pour is watched; the springs are within a pixel well before it.
const LONGEST: f64 = 0.62;

/// How hard a part is held so that it runs `past` points beyond a mark `travel` away (`dampingRatio`).
pub(crate) fn damping(past: f32, travel: f32) -> f32 {
    if past <= 0.0 { return 1.0; }
    let l = (past / travel.abs().max(1.0)).min(0.09).ln();
    -l / (std::f32::consts::PI.powi(2) + l * l).sqrt()
}

/// One part's place `t` seconds in: `stiffness`, damped to run `past` points beyond its mark.
fn part(from: f32, to: f32, stiffness: f32, past: f32, t: f32) -> f32 {
    Spring::from_omega_zeta(stiffness.sqrt(), damping(past, to - from)).sample(from, 0.0, to, t).0
}

/// The surface `t` seconds after it left `chip` (left, top, width, height in the panel's coordinates) for a panel `w` by `h`.
pub(crate) fn sample(chip: [f32; 4], chip_radius: f32, w: f32, h: f32, radius: f32, t: f32) -> Surface {
    let open = part(0.0, 1.0, 330.0, 0.0, t).clamp(0.0, 1.0);
    // Most in the middle of the way, nothing at either end: it thins and its corners round as it pours.
    let bloom = 4.0 * open * (1.0 - open);
    let width = part(chip[2], w, 400.0, 11.0, t).max(0.0) * (1.0 - 0.05 * bloom);
    let height = part(chip[3], h, 400.0, 10.0, t).max(0.0);
    let middle = part(chip[0] + chip[2] / 2.0, w / 2.0, 400.0, 2.0, t);
    let foot = part(chip[1] + chip[3], h, 420.0, 0.0, t);
    let clear = ((open - 0.18) / 0.62).clamp(0.0, 1.0);
    Surface { left: middle - width / 2.0, top: foot - height, w: width, h: height, radius: (part(chip_radius, radius, 400.0, 0.0, t) + 14.0 * bloom).max(0.0), ink: clear * clear * (3.0 - 2.0 * clear) }
}

/// The surface of the open picker this frame, or `None` at rest. A panel that has just opened answers its chip's box
/// with no ink until it has been laid out once.
pub(crate) fn surface(s: &State, panel: &str, chip: &str, radius: f32) -> Option<(Surface, f32, f32)> {
    let since = match s.picker.as_ref()?.pour {
        Pour::Rest => return None,
        Pour::New => s.now,
        Pour::Since(at) => at,
    };
    let at = rune::memo::layout_with(panel, |r| r);
    let from = rune::memo::layout_with(chip, |r| r)?;
    // The words' own height, not the panel's: the panel is held to what is answered here, so it could never correct a
    // first guess (the thinking levels under the list are measured one frame late).
    let tall = rune::memo::layout_with("model-sheet", |r| r[3]).filter(|h| *h > 0.0);
    let at = at.map(|[x, y, w, h]| { let to = tall.unwrap_or(h); [x, y + h - to, w, to] });
    let Some([x, y, w, h]) = at.filter(|r| r[3] > from[3] * 2.0) else {
        return Some((Surface { left: 0.0, top: 0.0, w: 0.0, h: 0.0, radius, ink: 0.0 }, 0.0, 0.0));
    };
    Some((sample([from[0] - x, from[1] - y, from[2], from[3]], 8.0, w, h, radius, (s.now - since).max(0.0) as f32), w, h))
}

/// Start a pour once its panel is laid out, keep the frames coming while it moves, and end it.
pub(crate) fn tick(s: &mut State, now: f64, tx: &mut rune::Tx) -> bool {
    let still = s.reduced_motion() || !crate::appearance_ui::liquid(s);
    let Some(picker) = &mut s.picker else { return false };
    let next = match picker.pour {
        Pour::Rest => return false,
        _ if still => Pour::Rest,
        Pour::New => if picker.laid.get() { Pour::Since(now) } else { Pour::New },
        Pour::Since(at) if now - at > LONGEST => Pour::Rest,
        since => since,
    };
    picker.pour = next;
    if next != Pour::Rest { tx.wake_after(std::time::Duration::ZERO); }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_leaves_the_chips_box_and_lands_on_the_panels() {
        let chip = [4.0, 508.0, 180.0, 32.0];
        let at = |t: f32| sample(chip, 8.0, 440.0, 500.0, 12.0, t);
        let first = at(0.0);
        assert!((first.left - 4.0).abs() < 0.01 && (first.top - 508.0).abs() < 0.01 && (first.w - 180.0).abs() < 0.01 && (first.h - 32.0).abs() < 0.01 && first.ink == 0.0, "{first:?}");
        let last = at(LONGEST as f32);
        assert!(last.left.abs() < 1.0 && last.top.abs() < 1.0 && (last.w - 440.0).abs() < 1.0 && (last.h - 500.0).abs() < 1.0 && last.ink > 0.99, "{last:?}");
        // It runs a few points past its mark, and only a few.
        let most = (0..120).map(|i| at(i as f32 / 120.0).h).fold(0.0, f32::max);
        assert!(most > 503.0 && most < 512.0, "{most}");
    }
}
