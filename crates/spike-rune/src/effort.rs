//! A port of awui's effort-slider liquid engine (`src/web/effort-spring.ts`).
//!
//! The browser version integrates the bead, its lagging droplet, the landing wobble and the
//! wetting front at a fixed 1/120 s semi-implicit Euler step in one rAF loop. This is the same
//! simulation in Rust with no DOM: the caller steps it with a fixed 1/120 s and draws what
//! [`geometry`] returns. The neck is one analytic union path, kept as the very same SVG path
//! string the browser builds and parsed by `rune::Path::from_svg`, so the silhouette is not
//! approximated by two circles.

/// One spring's state: position and velocity.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SpringState {
    pub x: f32,
    pub v: f32,
}

/// Everything the sim needs, including the decisions that must happen in the same step as its
/// motion (which stop rang, whether the landing kick is armed).
#[derive(Clone, Debug)]
pub struct LiquidState {
    pub thumb: SpringState,
    pub tail: SpringState,
    pub wobble: SpringState,
    pub wash: SpringState,
    pub target: f32,
    /// A release or a key landing can kick the wobble when the bead reaches its stop.
    pub armed: bool,
    /// The stop this gesture left: it must not ring as the bead moves away from it.
    pub from: usize,
    pub previous_x: f32,
    pub rang: Vec<f64>,
    pub now: f64,
    pub pressed: f32,
}

/// Where the bead and droplet are, whether a separate neck is drawn, the SVG paths, and which
/// stops the wet front has reached.
#[derive(Clone, Debug, Default)]
pub struct Geometry {
    pub sx: f32,
    pub sy: f32,
    /// The analytic bead-to-droplet union; empty when there is no separate material to draw.
    pub neck: String,
    pub wash_body: String,
    pub wash_rim: String,
    pub wet: Vec<bool>,
    /// The far edge of the liquid, from the bead towards the droplet.
    pub tip: f32,
}

pub const THUMB_SPRING: (f32, f32) = (560.0, 36.0);
pub const TAIL_SPRING: (f32, f32) = (300.0, 28.0);
pub const WOBBLE_SPRING: (f32, f32) = (520.0, 15.0);
pub const WASH_SPRING: (f32, f32) = (190.0, 15.0);
pub const WASH_LEAD: f32 = 6.0;
pub const MAX_GAP: f32 = 22.0;
const WAIST_FLARE: f32 = 5.4;
/// The fixed integration step: 1/120 s, as the browser runs it.
pub const STEP: f32 = 1.0 / 120.0;

/// Semi-implicit Euler toward `target`.
pub fn step_spring(s: &mut SpringState, target: f32, stiffness: f32, damping: f32, dt: f32) {
    let a = stiffness * (target - s.x) - damping * s.v;
    s.v += a * dt;
    s.x += s.v * dt;
}

/// Rested: close enough and slow enough that snapping is invisible.
pub fn spring_rested(s: &SpringState, target: f32) -> bool {
    (target - s.x).abs() < 0.3 && s.v.abs() < 8.0
}

/// Smoothstep, including its clamps at both ends.
fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Bounded squash/stretch: the bead gets wider with speed but keeps its drawn area.
pub fn stretch_of(v: f32) -> (f32, f32) {
    let sx = 1.0 + 0.22 * (v.abs() / 900.0).tanh();
    (sx, 1.0 / sx.sqrt())
}

/// The drawn gap and droplet radius for a signed tail lag.
pub fn neck_gap(raw: f32) -> (f32, f32) {
    let gap = MAX_GAP * (raw.abs() / MAX_GAP).tanh();
    (gap, 7.0 - 2.5 * smooth(6.0, 22.0, gap))
}

/// The neck's half-height two thirds along: a bump when the gap is short, flaring wider than the
/// shrinking droplet as it grows, so the silhouette tapers like one teardrop.
pub fn waist(gap: f32, r2: f32) -> f32 {
    let bump = r2 * 0.95;
    bump + (WAIST_FLARE - bump) * smooth(6.0, 22.0, gap)
}

/// The wash front follows the bead with a short lead; its bulge follows the front's velocity.
pub fn wash_paths(thumb_x: f32, wash: &SpringState, width: f32, cy: f32) -> (String, String) {
    let wl = wash.x - thumb_x - WASH_LEAD;
    let xw = width.min(0.0f32.max(thumb_x + WASH_LEAD + 26.0 * (wl / 26.0).tanh())).max(0.0);
    let b = (1.5 + 0.012 * wash.v).clamp(-4.0, 7.0);
    let k = (4.0 * b) / 3.0;
    let body = format!(
        "M-1 {:.2}H{:.2}C{:.2} {:.2} {:.2} {:.2} {:.2} {:.2}H-1Z",
        -cy + 14.0,
        xw,
        xw + k,
        6.0 - cy + 15.0,
        xw + k,
        24.0 - cy + 15.0,
        xw,
        cy + 16.0
    );
    let rim = format!(
        "M{:.2} {:.2}C{:.2} {:.2} {:.2} {:.2} {:.2} {:.2}",
        xw,
        0.6 - cy + 15.0,
        xw + k,
        6.6 - cy + 15.0,
        xw + k,
        23.4 - cy + 15.0,
        xw,
        cy + 14.4
    );
    (body, rim)
}

/// A stop rings on a bead-centre crossing, except the stop being left, a recent ring, or a fast
/// fly-by that is not landing on it.
pub fn ring_crossed(stop_x: f32, index: usize, state: &LiquidState) -> bool {
    let a = state.previous_x - stop_x;
    let b = state.thumb.x - stop_x;
    let speed = state.thumb.v.abs();
    a * b < 0.0
        && index != state.from
        && state.now - state.rang.get(index).copied().unwrap_or(f64::NEG_INFINITY) > 260.0
        && speed > 20.0
        && (speed < 900.0 || (state.target - stop_x).abs() < 0.5)
}

/// Integrate one fixed step. The returned stop indices are the only events the caller animates.
pub fn simulate(state: &mut LiquidState, stop_xs: &[f32], h: f32) -> Vec<usize> {
    let mut rings = Vec::new();
    step_spring(&mut state.thumb, state.target, THUMB_SPRING.0, THUMB_SPRING.1, h);
    let thumb_x = state.thumb.x;
    step_spring(&mut state.tail, thumb_x, TAIL_SPRING.0, TAIL_SPRING.1, h);
    step_spring(&mut state.wobble, 1.0, WOBBLE_SPRING.0, WOBBLE_SPRING.1, h);
    step_spring(&mut state.wash, thumb_x + WASH_LEAD, WASH_SPRING.0, WASH_SPRING.1, h);
    for (i, stop_x) in stop_xs.iter().enumerate() {
        if ring_crossed(*stop_x, i, state) {
            if let Some(slot) = state.rang.get_mut(i) {
                *slot = state.now;
            }
            rings.push(i);
        }
    }
    // Kick on arrival, including an overshoot. The amplitude comes from the arrival speed.
    if state.armed
        && ((state.previous_x - state.target) * (state.thumb.x - state.target) <= 0.0
            || (state.thumb.x - state.target).abs() < 0.5)
    {
        state.armed = false;
        let amplitude = (state.thumb.v.abs() / 1600.0).clamp(0.04, 0.12);
        state.wobble.v += amplitude * 22.8;
    }
    state.previous_x = state.thumb.x;
    state.now += f64::from(h) * 1000.0;
    rings
}

/// The neck: a bead circle joined to a droplet with tangent cubic halves and a union droplet
/// circle. The returned string is exactly what the browser's `neckPath` builds.
pub fn neck_path(x1: f32, r1: f32, x2: f32, r2: f32, h: f32, cy: f32) -> String {
    let finite = [x1, r1, x2, r2, h, cy].iter().all(|v| v.is_finite());
    if !finite || r1 < 0.0 || r2 < 0.0 {
        return String::new();
    }
    let s = if x2 - x1 < 0.0 { -1.0 } else { 1.0 };
    let d = (x2 - x1).abs();
    // Match the droplet's winding with the neck, including reversed travel; otherwise the fill
    // cuts out their union.
    let w = if s > 0.0 { 1 } else { 0 };
    let circle = format!(
        "M{:.2} {:.2}a{:.2} {:.2} 0 1 {w} {:.2} 0a{:.2} {:.2} 0 1 {w} {:.2} 0Z",
        x2 - r2,
        cy,
        r2,
        r2,
        2.0 * r2,
        r2,
        r2,
        -2.0 * r2
    );
    if h <= 0.0 || d < r1 - r2 + 0.5 {
        return circle;
    }
    let mut h = h;
    // The intersection lens is the thinnest usable waist; a narrower bridge would notch the union.
    if d < r1 + r2 {
        let a = (d * d + r1 * r1 - r2 * r2) / (2.0 * d);
        h = h.max((r1 * r1 - a * a).max(0.0).sqrt() + 0.3);
    }
    h = h.min((r2 * 0.98).max(r1 * 0.9));
    // A broad bead attachment tapering toward a smaller droplet makes a teardrop, not a barbell's
    // straight bar.
    let h1 = (r1 * 0.94).min(h + 0.55 * (r1 - h));
    let h2 = (r2 * 0.94).min(h + 0.4 * (r2 - h));
    let c1 = (r1 * r1 - h1 * h1).sqrt();
    let c2 = (r2 * r2 - h2 * h2).sqrt();
    let p1x = x1 + s * c1;
    let p2x = x2 - s * c2;
    let mx = p1x + (p2x - p1x) * 0.6;
    // Start and finish each cubic along the circle tangent, keeping the bridge smooth at both
    // attachments.
    let t1x = if r1 == 0.0 { 0.0 } else { s * h1 / r1 };
    let t1y = if r1 == 0.0 { 0.0 } else { c1 / r1 };
    let t2x = if r2 == 0.0 { 0.0 } else { -s * h2 / r2 };
    let t2y = if r2 == 0.0 { 0.0 } else { c2 / r2 };
    let k1 = (mx - p1x).abs() * 0.55;
    let k2 = (p2x - mx).abs() * 0.55;
    let half = |sg: f32| {
        let y1 = cy + sg * h1;
        let y2 = cy + sg * h2;
        let ym = cy + sg * h;
        format!(
            "C{:.2} {:.2} {:.2} {:.2} {:.2} {:.2}C{:.2} {:.2} {:.2} {:.2} {:.2} {:.2}",
            p1x + t1x * k1,
            y1 - sg * t1y * k1,
            mx - s * k1,
            ym,
            mx,
            ym,
            mx + s * k2,
            ym,
            p2x + t2x * k2,
            y2 - sg * t2y * k2,
            p2x,
            y2
        )
    };
    let y1 = cy + h1;
    let y2 = cy + h2;
    let ym = cy + h;
    // The return edge runs back to the bead: one closed bridge plus the droplet.
    let bottom = format!(
        "C{:.2} {:.2} {:.2} {:.2} {:.2} {:.2}C{:.2} {:.2} {:.2} {:.2} {:.2} {:.2}",
        p2x + t2x * k2,
        y2 - t2y * k2,
        mx + s * k2,
        ym,
        mx,
        ym,
        mx - s * k1,
        ym,
        p1x + t1x * k1,
        y1 - t1y * k1,
        p1x,
        y1
    );
    format!(
        "M{:.2} {:.2}{}L{:.2} {:.2}{}Z{circle}",
        p1x,
        cy - h1,
        half(-1.0),
        p2x,
        cy + h2,
        bottom
    )
}

/// All per-frame geometry in one pure calculation, including which dots the wet front reached.
pub fn geometry(state: &LiquidState, stop_xs: &[f32], width: f32, cy: f32) -> Geometry {
    let (stretch_x, stretch_y) = stretch_of(state.thumb.v);
    let sx = stretch_x * state.wobble.x * state.pressed;
    let sy = stretch_y / state.wobble.x.max(0.01).sqrt() * state.pressed;
    let raw = state.tail.x - state.thumb.x;
    let s = if raw < 0.0 { -1.0 } else { 1.0 };
    let (gap, r2) = neck_gap(raw);
    let r1 = (10.0 * sx).min(12.0 * sy) * state.pressed - 0.5;
    let h = waist(gap, r2);
    // Keep the hidden part of the droplet inside the bead's own box at either end of the track.
    let tip = (width - r2 - 1.0).min((r2 + 1.0).max(state.thumb.x + s * gap));
    let neck = if gap < 0.5 { String::new() } else { neck_path(state.thumb.x, r1, tip, r2, h, cy) };
    let (wash_body, wash_rim) = wash_paths(state.thumb.x, &state.wash, width, cy);
    Geometry {
        sx,
        sy,
        neck,
        wash_body,
        wash_rim,
        wet: stop_xs.iter().map(|stop_x| *stop_x <= tip - 2.0).collect(),
        tip,
    }
}

/// A fresh state resting on `from`, with no stop having rung.
pub fn initial_state(from: f32, stop_xs: &[f32]) -> LiquidState {
    LiquidState {
        thumb: SpringState { x: from, v: 0.0 },
        tail: SpringState { x: from, v: 0.0 },
        wobble: SpringState { x: 1.0, v: 0.0 },
        wash: SpringState { x: from + WASH_LEAD, v: 0.0 },
        target: from,
        armed: false,
        from: 0,
        previous_x: from,
        rang: vec![f64::NEG_INFINITY; stop_xs.len()],
        now: 0.0,
        pressed: 1.0,
    }
}

/// Whether the whole sim is at rest at `target` (the caller stops its frame loop).
pub fn rested(state: &LiquidState) -> bool {
    spring_rested(&state.thumb, state.target)
        && spring_rested(&state.tail, state.thumb.x)
        && spring_rested(&state.wobble, 1.0)
        && spring_rested(&state.wash, state.thumb.x + WASH_LEAD)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whether Rune's SVG parser turns `d` into a fillable shape (an unparsed path fills nothing).
    fn filled(d: &str) -> bool {
        !rune::Shape::new().fill_path(&rune::Path::from_svg(d), rune::Color::WHITE).is_empty()
    }

    fn stops() -> [f32; 5] {
        [0.0, 65.0, 130.0, 195.0, 260.0]
    }

    #[test]
    fn a_spring_converges_without_overshooting_far() {
        let mut s = SpringState::default();
        let mut peak: f32 = 0.0;
        for _ in 0..600 {
            step_spring(&mut s, 100.0, THUMB_SPRING.0, THUMB_SPRING.1, STEP);
            peak = peak.max(s.x);
        }
        assert!((s.x - 100.0).abs() < 0.1, "lands: {}", s.x);
        assert!(peak < 140.0, "bounded overshoot: {peak}");
    }

    #[test]
    fn the_bead_lands_on_the_next_stop_and_rings_it_once() {
        let xs = stops();
        let mut st = initial_state(0.0, &xs);
        st.target = 65.0;
        st.armed = true;
        let mut rings = Vec::new();
        for _ in 0..240 {
            rings.extend(simulate(&mut st, &xs, STEP));
        }
        assert!((st.thumb.x - 65.0).abs() < 0.5, "arrives: {}", st.thumb.x);
        assert!(st.wobble.v.abs() < 20.0, "the landing wobble rings out");
        assert_eq!(rings, vec![1], "the crossed stop rings once, and only it");
    }

    #[test]
    fn the_stop_a_gesture_leaves_never_rings() {
        let xs = stops();
        let mut st = initial_state(65.0, &xs);
        st.from = 1;
        st.target = 195.0;
        let mut rings = Vec::new();
        for _ in 0..300 {
            rings.extend(simulate(&mut st, &xs, STEP));
        }
        assert!(!rings.contains(&1), "leaving stop 1 does not ring it: {rings:?}");
        assert!(rings.contains(&3), "the far stop rings on arrival: {rings:?}");
    }

    #[test]
    fn a_short_gap_draws_no_separate_neck() {
        let xs = stops();
        let st = initial_state(100.0, &xs);
        let g = geometry(&st, &xs, 260.0, 15.0);
        assert!(g.neck.is_empty(), "at rest the bead covers its own attachment");
        assert!((g.sx - 1.0).abs() < 1e-6 && (g.sy - 1.0).abs() < 1e-6);
        assert_eq!(g.wet.len(), 5);
    }

    #[test]
    fn a_lagging_tail_draws_one_tapering_neck() {
        let xs = stops();
        let mut st = initial_state(60.0, &xs);
        st.thumb.x = 120.0;
        st.tail.x = 104.0;
        let g = geometry(&st, &xs, 260.0, 15.0);
        assert!(g.neck.starts_with('M'), "a path: {:?}", g.neck);
        assert!(g.neck.contains('a'), "and the droplet circle is appended");
        assert!(g.tip <= 260.0 && g.tip >= 0.0, "the tip stays on the track");
        // The parser that draws it must accept exactly what the browser builds.
        assert!(filled(&g.neck), "Rune parses the browser's path string");
    }

    #[test]
    fn the_wash_front_leads_the_bead_and_stays_on_the_track() {
        let xs = stops();
        let st = initial_state(200.0, &xs);
        let g = geometry(&st, &xs, 260.0, 15.0);
        assert!(g.wash_body.starts_with("M-1 -1.00H"), "starts at the track's left edge: {}", g.wash_body);
        assert!(filled(&g.wash_body) && filled(&g.wash_rim));

        let mut past = initial_state(0.0, &xs);
        past.thumb.x = 400.0;
        past.wash.x = 406.0;
        let g = geometry(&past, &xs, 260.0, 15.0);
        assert!(g.wash_body.contains("H260.00"), "clamped to the track's right edge: {}", g.wash_body);
    }
}
