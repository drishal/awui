//! Material's ink ripple, for every pressable control: a circle grows from the press point until it covers the farthest corner,
//! holds, then fades, clipped to the control's own shape, on the web's clocks (`ripple.ts`, `ripple.css`): the circle grows from
//! nothing over 450 ms on cubic-bezier(0.2, 0, 0, 1), and a click's ink holds 220 ms (340 ms once it reaches past 300 px, so a
//! wide row's sweep is seen) before it fades over 280 ms on CSS `ease-out`.
//!
//! A ripple is a few points of time, not app state, so the live ones sit in a process-wide list a press writes and the frame reads;
//! `tick` (from the window's per-frame update) ages them out and says whether another frame is wanted. Reduced motion starts none.

use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use rune::{Color, Drag, El, Phase, el};

/// How long the circle takes to reach the farthest corner (`ripple-grow`).
const GROW: f64 = 0.45;
/// How long a click's ink holds before it fades (`MIN_VISIBLE_MS`, `WIDE_VISIBLE_MS` past `WIDE_RADIUS`), and its fade.
const HOLD: f64 = 0.22;
const HOLD_WIDE: f64 = 0.34;
const WIDE_RADIUS: f32 = 300.0;
const FADE: f64 = 0.28;
/// How long one ripple lives at most, in seconds on the frame clock.
pub const LIFE: f64 = HOLD_WIDE + FADE;

struct Ink {
    key: String,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    at: f64,
}

static INK: Mutex<Vec<Ink>> = Mutex::new(Vec::new());
static NOW: AtomicU64 = AtomicU64::new(0);

/// The frame clock the drawing reads, set once a frame before the view is built.
pub fn set_now(t: f64) {
    NOW.store(t.to_bits(), Ordering::Relaxed);
}

fn now() -> f64 {
    f64::from_bits(NOW.load(Ordering::Relaxed))
}

/// Begin a ripple for `key` where the press landed, in the control's own points. A second press on the same control replaces its first.
pub fn start(key: &str, d: &Drag, at: f64) {
    if let Ok(mut list) = INK.lock() {
        list.retain(|i| i.key != key);
        list.push(Ink { key: key.to_string(), x: d.x, y: d.y, w: d.w, h: d.h, at });
    }
}

/// Age out finished ripples. True while any is still moving, so the window asks for another frame.
pub fn tick(t: f64) -> bool {
    let Ok(mut list) = INK.lock() else { return false };
    list.retain(|i| t - i.at < LIFE);
    !list.is_empty()
}

/// A ripple already running at an age, for a still (`--scene`) to freeze one mid-spread.
pub fn start_at(key: &str, x: f32, y: f32, w: f32, h: f32, at: f64) {
    if let Ok(mut list) = INK.lock() {
        list.push(Ink { key: key.to_string(), x, y, w, h, at });
    }
}

/// Where a ripple is `age` seconds after its press: its radius out of `reach` and its strength. The circle grows on its own clock; the
/// colour holds for the click's hold and then fades, so the wave is seen crossing the control before it goes.
fn shape(age: f64, reach: f32) -> (f32, f32) {
    let r = reach * rune::Easing::cubic(0.2, 0.0, 0.0, 1.0).eval(((age / GROW) as f32).clamp(0.0, 1.0));
    let hold = if reach > WIDE_RADIUS { HOLD_WIDE } else { HOLD };
    let fade = 1.0 - rune::Easing::EASE_OUT.eval((((age - hold) / FADE) as f32).clamp(0.0, 1.0));
    (r, fade)
}

/// Make `control` (keyed `key`) hear a press: clip it to `radius` and start a ripple where it lands.
pub fn press(control: El, key: &str, radius: f32) -> El {
    let k = key.to_string();
    control.clip_rounded(radius).on_drag(move |s: &mut crate::State, d: &mut Drag, _: &mut rune::Tx| {
        if d.phase == Phase::Down && !s.reduced {
            start(&k, d, s.now);
        }
    })
}

/// The circle for `key`'s live ripple, if it has one. A control with layers puts this between its fill and its content.
pub fn wave(key: &str, color: Color, strength: f32) -> Option<El> {
    let (x, y, w, h, at) = INK.lock().ok().and_then(|list| list.iter().find(|i| i.key == key).map(|i| (i.x, i.y, i.w, i.h, i.at)))?;
    let reach = (x.max(w - x)).hypot(y.max(h - y));
    let (r, fade) = shape((now() - at).max(0.0), reach);
    Some(el().key("ripple").absolute(x - r, y - r).size(r * 2.0, r * 2.0).radius(r).fill(color.alpha(strength * fade)))
}

/// `press` and `wave` for a control whose face is one fill: the ripple goes over everything in it.
pub fn on(control: El, key: &str, radius: f32, color: Color, strength: f32) -> El {
    let control = press(control, key, radius);
    match wave(key, color, strength) {
        Some(w) => control.child(w),
        None => control,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_wave_runs_the_web_ripple_clocks() {
        let (r0, f0) = shape(0.0, 40.0);
        assert!(r0.abs() < 1e-3 && (f0 - 1.0).abs() < 1e-3, "it grows from nothing at full ink");
        // `ripple-grow`: cubic-bezier(0.2, 0, 0, 1) over 450 ms, to the farthest corner.
        for ms in [50.0, 150.0, 300.0, 450.0] {
            let want = 40.0 * rune::Easing::cubic(0.2, 0.0, 0.0, 1.0).eval((ms / 450.0) as f32);
            assert!((shape(ms / 1000.0, 40.0).0 - want).abs() < 1e-3, "radius at {ms} ms");
        }
        // A click's ink holds 220 ms, then fades over 280 ms on CSS ease-out; a wide one holds 340 ms.
        assert!(shape(0.21, 40.0).1 == 1.0 && shape(0.30, 40.0).1 < 1.0 && shape(0.50, 40.0).1.abs() < 1e-3);
        assert!(shape(0.33, 400.0).1 == 1.0 && shape(0.62, 400.0).1.abs() < 1e-3);
        assert!(((1.0 - shape(0.36, 40.0).1) - rune::Easing::EASE_OUT.eval(0.5)).abs() < 1e-3, "half its fade at 360 ms");
    }
}
