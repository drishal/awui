//! Material's ink ripple, for every pressable control: a circle grows from the press point until it covers the farthest corner,
//! holds, then fades, clipped to the control's own shape. The web has a one-shot specular sweep on its controls
//! (`motion.css`'s `sheen-sweep`); this is the native client's own pressed-state answer and replaces the composer's old one-off dot.
//!
//! A ripple is a few points of time, not app state, so the live ones sit in a process-wide list a press writes and the frame reads;
//! `tick` (from the window's per-frame update) ages them out and says whether another frame is wanted. Reduced motion starts none.

use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use rune::{Color, Drag, El, Phase, el};

/// How long one ripple lives, in seconds on the frame clock.
pub const LIFE: f64 = 0.55;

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

/// Where a ripple is at an age `p` (0..1): its radius out of `reach` and its strength. The radius eases out over the whole life;
/// the colour holds through the first 40 % and then fades, so the wave is seen crossing the control before it goes.
fn shape(p: f32, reach: f32) -> (f32, f32) {
    let ease = 1.0 - (1.0 - p).powi(3);
    let r = 6.0 + (reach - 6.0) * ease;
    let fade = 1.0 - ((p - 0.4) / 0.6).clamp(0.0, 1.0);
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
    let p = (((now() - at) / LIFE) as f32).clamp(0.0, 1.0);
    let reach = (x.max(w - x)).hypot(y.max(h - y));
    let (r, fade) = shape(p, reach);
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
    fn the_wave_reaches_the_corner_and_is_gone_by_the_end() {
        let (r0, f0) = shape(0.0, 40.0);
        let (r1, f1) = shape(1.0, 40.0);
        assert!((r0 - 6.0).abs() < 1e-3 && (f0 - 1.0).abs() < 1e-3);
        assert!((r1 - 40.0).abs() < 1e-3 && f1.abs() < 1e-3);
        assert!(shape(0.3, 40.0).1 == 1.0, "the colour holds while the wave spreads");
        assert!(shape(0.5, 40.0).0 > shape(0.25, 40.0).0);
    }
}
