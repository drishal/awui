// Port of src/web/effort-spring.ts: the effort slider's liquid engine.
// Same constants, same 1/120 s semi-implicit Euler, same neck/wash maths.
// Only the output differs: drawable segments instead of SVG path strings,
// painted with GPUI PathBuilder by cards.rs.

pub const THUMB_STIFFNESS: f32 = 560.0;
pub const THUMB_DAMPING: f32 = 36.0;
pub const TAIL_STIFFNESS: f32 = 300.0;
pub const TAIL_DAMPING: f32 = 28.0;
pub const WOBBLE_STIFFNESS: f32 = 520.0;
pub const WOBBLE_DAMPING: f32 = 15.0;
pub const WASH_STIFFNESS: f32 = 190.0;
pub const WASH_DAMPING: f32 = 15.0;
const WASH_LEAD: f32 = 6.0;
const MAX_GAP: f32 = 22.0;
const WAIST_FLARE: f32 = 5.4;
pub const DT: f32 = 1.0 / 120.0;

#[derive(Clone, Copy)]
pub struct SpringState {
    pub x: f32,
    pub v: f32,
}

#[derive(Clone)]
pub struct LiquidState {
    pub thumb: SpringState,
    pub tail: SpringState,
    pub wobble: SpringState,
    pub wash: SpringState,
    pub target: f32,
    pub armed: bool,
    pub from: usize,
    pub previous_x: f32,
    pub rang: Vec<f32>,
    pub now_ms: f32,
    pub pressed: f32,
}

impl LiquidState {
    pub fn new(from: f32, stops: usize) -> Self {
        LiquidState {
            thumb: SpringState { x: from, v: 0.0 },
            tail: SpringState { x: from, v: 0.0 },
            wobble: SpringState { x: 1.0, v: 0.0 },
            wash: SpringState {
                x: from + WASH_LEAD,
                v: 0.0,
            },
            target: from,
            armed: false,
            from: 0,
            previous_x: from,
            rang: vec![f32::NEG_INFINITY; stops],
            now_ms: 0.0,
            pressed: 1.0,
        }
    }
}

/// Semi-implicit Euler toward `target`.
pub fn step_spring(s: &mut SpringState, target: f32, stiffness: f32, damping: f32, dt: f32) {
    let a = stiffness * (target - s.x) - damping * s.v;
    s.v += a * dt;
    s.x += s.v * dt;
}

pub fn spring_rested(s: &SpringState, target: f32) -> bool {
    (target - s.x).abs() < 0.3 && s.v.abs() < 8.0
}

fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Bounded squash/stretch: wider with speed, constant drawn area.
pub fn stretch_of(v: f32) -> (f32, f32) {
    let sx = 1.0 + 0.22 * (v.abs() / 900.0).tanh();
    (sx, 1.0 / sx.sqrt())
}

/// Drawn gap and droplet radius for a signed tail lag.
pub fn neck_gap(raw: f32) -> (f32, f32) {
    let gap = MAX_GAP * (raw.abs() / MAX_GAP).tanh();
    (gap, 7.0 - 2.5 * smooth(6.0, 22.0, gap))
}

/// Half-height of the neck two thirds along.
pub fn waist(gap: f32, r2: f32) -> f32 {
    let bump = r2 * 0.95;
    bump + (WAIST_FLARE - bump) * smooth(6.0, 22.0, gap)
}

/// One drawable segment. Coordinates are absolute (track space, cy = 15).
#[derive(Clone, Copy)]
pub enum Seg {
    M(f32, f32),
    L(f32, f32),
    /// Cubic to (x, y) with controls (c1x, c1y), (c2x, c2y).
    C(f32, f32, f32, f32, f32, f32),
    /// Elliptical arc to (x, y).
    A(f32, f32, f32, bool, bool, f32, f32),
    Z,
}

/// Integrate one fixed step. Returns rung indices (stop rings).
pub fn simulate(state: &mut LiquidState, stop_xs: &[f32], h: f32) -> Vec<usize> {
    let mut rings = Vec::new();
    step_spring(
        &mut state.thumb,
        state.target,
        THUMB_STIFFNESS,
        THUMB_DAMPING,
        h,
    );
    step_spring(
        &mut state.tail,
        state.thumb.x,
        TAIL_STIFFNESS,
        TAIL_DAMPING,
        h,
    );
    step_spring(
        &mut state.wobble,
        1.0,
        WOBBLE_STIFFNESS,
        WOBBLE_DAMPING,
        h,
    );
    step_spring(
        &mut state.wash,
        state.thumb.x + WASH_LEAD,
        WASH_STIFFNESS,
        WASH_DAMPING,
        h,
    );
    for (i, &stop_x) in stop_xs.iter().enumerate() {
        let a = state.previous_x - stop_x;
        let b = state.thumb.x - stop_x;
        let speed = state.thumb.v.abs();
        if a * b < 0.0
            && i != state.from
            && state.now_ms - state.rang[i] > 260.0
            && speed > 20.0
            && (speed < 900.0 || (state.target - stop_x).abs() < 0.5)
        {
            state.rang[i] = state.now_ms;
            rings.push(i);
        }
    }
    // Kick on arrival, amplitude from arrival speed.
    if state.armed
        && ((state.previous_x - state.target) * (state.thumb.x - state.target) <= 0.0
            || (state.thumb.x - state.target).abs() < 0.5)
    {
        state.armed = false;
        let amplitude = (state.thumb.v.abs() / 1600.0).clamp(0.04, 0.12);
        state.wobble.v += amplitude * 22.8;
    }
    state.previous_x = state.thumb.x;
    state.now_ms += h * 1000.0;
    rings
}

fn droplet(x2: f32, r2: f32, cy: f32) -> Vec<Seg> {
    // SVG: M(x2-r2) cy a(r2 r2) 0 1 w (2r2) 0 a(r2 r2) 0 1 w (-2r2) 0 Z.
    // In PathBuilder arc terms: two arcs, same sweep flag w.
    let sweep = true;
    vec![
        Seg::M(x2 - r2, cy),
        Seg::A(r2, r2, 0.0, false, sweep, x2 + r2, cy),
        Seg::A(r2, r2, 0.0, false, sweep, x2 - r2, cy),
        Seg::Z,
    ]
}

/// The bead-to-droplet union: tangent cubic halves plus the droplet circle.
pub fn neck_path(x1: f32, r1: f32, x2: f32, r2: f32, h: f32, cy: f32) -> Vec<Seg> {
    if r1 < 0.0 || r2 < 0.0 {
        return Vec::new();
    }
    let s = (x2 - x1).signum();
    let s = if s == 0.0 { 1.0 } else { s };
    let d = (x2 - x1).abs();
    let mut h = h;
    if h <= 0.0 || d < r1 - r2 + 0.5 {
        return droplet(x2, r2, cy);
    }
    if d < r1 + r2 {
        let a = (d * d + r1 * r1 - r2 * r2) / (2.0 * d);
        h = h.max((r1 * r1 - a * a).max(0.0).sqrt() + 0.3);
    }
    h = h.min((r2 * 0.98).max(r1 * 0.9));
    let h1 = (r1 * 0.94).min(h + 0.55 * (r1 - h));
    let h2 = (r2 * 0.94).min(h + 0.4 * (r2 - h));
    let c1 = (r1 * r1 - h1 * h1).max(0.0).sqrt();
    let c2 = (r2 * r2 - h2 * h2).max(0.0).sqrt();
    let p1x = x1 + s * c1;
    let p2x = x2 - s * c2;
    let mx = p1x + (p2x - p1x) * 0.6;
    let t1x = if r1 > 0.0 { s * h1 / r1 } else { 0.0 };
    let t1y = if r1 > 0.0 { c1 / r1 } else { 0.0 };
    let t2x = if r2 > 0.0 { -s * h2 / r2 } else { 0.0 };
    let t2y = if r2 > 0.0 { c2 / r2 } else { 0.0 };
    let k1 = (mx - p1x).abs() * 0.55;
    let k2 = (p2x - mx).abs() * 0.55;
    let half = |sg: f32, out: &mut Vec<Seg>| {
        let y1 = cy + sg * h1;
        let y2 = cy + sg * h2;
        let ym = cy + sg * h;
        out.push(Seg::C(
            p1x + t1x * k1,
            y1 - sg * t1y * k1,
            mx - s * k1,
            ym,
            mx,
            ym,
        ));
        out.push(Seg::C(
            mx + s * k2,
            ym,
            p2x + t2x * k2,
            y2 - sg * t2y * k2,
            p2x,
            y2,
        ));
    };
    let mut out = vec![Seg::M(p1x, cy - h1)];
    half(-1.0, &mut out);
    out.push(Seg::L(p2x, cy + h2));
    // Return edge back to the bead.
    let y1 = cy + h1;
    let y2 = cy + h2;
    let ym = cy + h;
    out.push(Seg::C(
        p2x + t2x * k2,
        y2 - t2y * k2,
        mx + s * k2,
        ym,
        mx,
        ym,
    ));
    out.push(Seg::C(
        mx - s * k1,
        ym,
        p1x + t1x * k1,
        y1 - t1y * k1,
        p1x,
        y1,
    ));
    out.push(Seg::Z);
    out.extend(droplet(x2, r2, cy));
    out
}

/// The wash body and rim with the meniscus on the wet edge.
pub fn wash_paths(thumb_x: f32, wash: &SpringState, width: f32, cy: f32) -> (Vec<Seg>, Vec<Seg>) {
    let wl = wash.x - thumb_x - WASH_LEAD;
    let xw = (thumb_x + WASH_LEAD + 26.0 * (wl / 26.0).tanh()).clamp(0.0, width);
    let xw = xw.max(0.0);
    let b = (1.5 + 0.012 * wash.v).clamp(-4.0, 7.0);
    let k = (4.0 * b) / 3.0;
    let body = vec![
        Seg::M(-1.0, -cy + 14.0),
        Seg::L(xw, -cy + 14.0),
        Seg::C(xw + k, 6.0 - cy + 15.0, xw + k, 24.0 - cy + 15.0, xw, cy + 16.0),
        Seg::L(-1.0, cy + 16.0),
        Seg::Z,
    ];
    let rim = vec![
        Seg::M(xw, 0.6 - cy + 15.0),
        Seg::C(
            xw + k,
            6.6 - cy + 15.0,
            xw + k,
            23.4 - cy + 15.0,
            xw,
            cy + 14.4,
        ),
    ];
    (body, rim)
}

pub struct EffortGeometry {
    pub sx: f32,
    pub sy: f32,
    pub neck: Vec<Seg>,
    pub wash_body: Vec<Seg>,
    pub wash_rim: Vec<Seg>,
    pub wash_alpha: f32,
    pub wet: Vec<bool>,
    pub tip: f32,
    pub thumb_x: f32,
}

/// All per-frame geometry in one pure calculation.
pub fn geometry_of(
    state: &LiquidState,
    stop_xs: &[f32],
    width: f32,
    cy: f32,
) -> EffortGeometry {
    let (stretch_sx, stretch_sy) = stretch_of(state.thumb.v);
    let sx = stretch_sx * state.wobble.x * state.pressed;
    let sy = stretch_sy / state.wobble.x.max(0.01).sqrt() * state.pressed;
    let raw = state.tail.x - state.thumb.x;
    let s = if raw.signum() == 0.0 { 1.0 } else { raw.signum() };
    let (gap, r2) = neck_gap(raw);
    let r1 = (10.0 * sx).min(12.0 * sy) * state.pressed - 0.5;
    let h = waist(gap, r2);
    let tip = (state.thumb.x + s * gap).clamp(r2 + 1.0, width - r2 - 1.0);
    let neck = if gap < 0.5 {
        Vec::new()
    } else {
        neck_path(state.thumb.x, r1, tip, r2, h, cy)
    };
    let (wash_body, wash_rim) = wash_paths(state.thumb.x, &state.wash, width, cy);
    EffortGeometry {
        sx,
        sy,
        neck,
        wash_body,
        wash_rim,
        wash_alpha: (state.wash.v.abs() / 400.0).min(1.0),
        wet: stop_xs.iter().map(|&stop_x| stop_x <= tip - 2.0).collect(),
        tip,
        thumb_x: state.thumb.x,
    }
}

pub fn initial_rested(from: f32, stops: usize) -> LiquidState {
    LiquidState::new(from, stops)
}

pub fn rested(state: &LiquidState) -> bool {
    spring_rested(&state.thumb, state.target)
        && spring_rested(&state.tail, state.thumb.x)
        && spring_rested(&state.wash, state.thumb.x + WASH_LEAD)
        && spring_rested(&state.wobble, 1.0)
}

pub fn snap_rest(state: &mut LiquidState) {
    state.thumb.x = state.target;
    state.thumb.v = 0.0;
    state.tail.x = state.thumb.x;
    state.tail.v = 0.0;
    state.wash.x = state.thumb.x + WASH_LEAD;
    state.wash.v = 0.0;
    state.wobble.x = 1.0;
    state.wobble.v = 0.0;
    state.armed = false;
    state.previous_x = state.thumb.x;
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spring_rests_at_target() {
        let mut s = LiquidState::new(10.0, 5);
        s.target = 90.0;
        for _ in 0..600 {
            simulate(&mut s, &[20.0, 40.0, 60.0, 80.0, 100.0], DT);
        }
        assert!(rested(&s));
        assert!((s.thumb.x - 90.0).abs() < 0.5);
        assert!((s.tail.x - 90.0).abs() < 1.0);
    }

    #[test]
    fn neck_is_empty_at_rest() {
        // Zero gap draws no bridge; the bead covers the attachment.
        let g = geometry_of(
            &LiquidState::new(50.0, 5),
            &[20.0, 40.0, 60.0, 80.0, 100.0],
            300.0,
            15.0,
        );
        assert!(g.neck.is_empty());
        assert!(g.wet[0] && g.wet[1]);
        assert!(!g.wet[4]);
    }

    #[test]
    fn neck_path_is_closed_bridge_plus_drop() {
        let segs = neck_path(100.0, 9.5, 130.0, 5.0, 5.0, 15.0);
        assert!(matches!(segs[0], Seg::M(..)));
        assert!(segs.iter().any(|s| matches!(s, Seg::Z)));
        assert!(segs.iter().any(|s| matches!(s, Seg::A(..))));
    }

    #[test]
    fn wash_stays_sane() {
        let wash = SpringState { x: 60.0, v: 0.0 };
        let (body, rim) = wash_paths(54.0, &wash, 300.0, 15.0);
        assert_eq!(body.len(), 5);
        assert_eq!(rim.len(), 2);
    }
}
