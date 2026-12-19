//! Material's ink ripple, for every pressable control: a circle grows from the press point until it covers the farthest corner,
//! holds, then fades, clipped to the control's own shape, on the web's clocks (`ripple.ts`, `ripple.css`): the circle grows from
//! nothing over 450 ms on cubic-bezier(0.2, 0, 0, 1), and a click's ink holds 220 ms (340 ms once it reaches past 300 px, so a
//! wide row's sweep is seen) before it fades over 280 ms on CSS `ease-out`.
//!
//! A ripple is a few points of time, not app state, so the live ones sit in a UI-thread list a press writes and the frame reads;
//! `tick` (from the window's per-frame update) ages them out and says whether another frame is wanted. Reduced motion starts none.

use std::cell::{Cell, RefCell};

use rune::{Color, Drag, El, Phase, Transition, el};

/// How long the circle takes to reach the farthest corner (`ripple-grow`).
const GROW: f64 = 0.45;
/// How long a click's ink holds before it fades (`MIN_VISIBLE_MS`, `WIDE_VISIBLE_MS` past `WIDE_RADIUS`), and its fade.
const HOLD: f64 = 0.22;
const HOLD_WIDE: f64 = 0.34;
const WIDE_RADIUS: f32 = 300.0;
const FADE: f64 = 0.28;
struct Ink {
    key: String,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    at: f64,
    /// Release time: the fade starts after this and the minimum-visibility delay.
    release: Option<f64>,
}

// Press handlers and painting run on the same thread. Independent runtimes must
// never age or release each other's waves with a different frame clock.
thread_local! {
    static INK: RefCell<Vec<Ink>> = const { RefCell::new(Vec::new()) };
    static NOW: Cell<f64> = const { Cell::new(0.0) };
}

/// The frame clock the drawing reads, set once a frame before the view is built.
pub fn set_now(t: f64) {
    NOW.set(t);
}

fn now() -> f64 {
    NOW.get()
}

/// Begin a ripple for `key` where the press landed, in the control's own points. A second press on the same control replaces its first.
fn spawn(key: &str, x: f32, y: f32, w: f32, h: f32, at: f64) {
    INK.with_borrow_mut(|list| {
        list.retain(|ink| ink.key != key);
        list.push(Ink { key: key.to_string(), x, y, w, h, at, release: None });
    });
}

pub fn start(key: &str, d: &Drag, at: f64) {
    // The browser releases the prior pointer's wave when another control is pressed.
    // Retire every older pointer wave immediately so a wide row cannot cover a small pill beside it.
    INK.with_borrow_mut(|list| {
        for ink in list.iter_mut().filter(|ink| ink.release.is_none()) { ink.release = Some(at); }
    });
    spawn(key, d.x, d.y, d.w, d.h, at);
}

/// Release a ripple, scheduling its fade from now. No-op if it has already been released.
fn release(key: &str, at: f64) {
    INK.with_borrow_mut(|list| {
        for ink in list.iter_mut().filter(|i| i.key == key && i.release.is_none()) {
            ink.release = Some(at);
        }
    });
}

/// A tab has an existing drag handler that can start the pointer's ink itself. Keep this for keyboard only.
/// The tab's square face clips its ink, as `press` does for every other control.
pub fn tab(control: El, key: &str, color: Color, strength: f32) -> El {
    keyboard_clip(control.clip_rounded(0.0), key, color, strength)
}

/// A real tab-drag releases pointer ink through the ordinary tail clock.
pub fn release_key(key: &str, at: f64) {
    release(key, at);
}

/// Age out finished ripples. True while any is still moving, so the window asks for another frame.
pub fn tick(t: f64) -> bool {
    INK.with_borrow_mut(|list| {
        let before = list.len();
        list.retain(|i| {
            let reach = (i.x.max(i.w - i.x)).hypot(i.y.max(i.h - i.y));
            let hold = if reach > WIDE_RADIUS { HOLD_WIDE } else { HOLD };
            i.release.is_none_or(|release| t < release.max(i.at + hold) + FADE)
        });
        // Paint the removal once. A held wave can sleep as soon as it fills the control.
        before != list.len() || list.iter().any(|i| i.release.is_some() || t - i.at <= GROW)
    })
}

/// A ripple already running at an age, for a still (`--scene`) to freeze one mid-spread.
pub fn start_at(key: &str, x: f32, y: f32, w: f32, h: f32, at: f64) {
    INK.with_borrow_mut(|list| {
        list.push(Ink { key: key.to_string(), x, y, w, h, at, release: Some(at) });
    });
}

/// Where a ripple is `age` seconds after its press: its radius out of `reach` and its strength.
/// The grow keeps running; the fade begins after release and its minimum-visibility delay.
/// `released` is the fade start on the same absolute clock as `age`. Held ink never fades;
/// release asks for a fade once the press has stayed visible for its minimum time.
fn shape(age: f64, released: Option<f64>, reach: f32) -> (f32, f32) {
    let r = reach * rune::Easing::cubic(0.2, 0.0, 0.0, 1.0).eval(((age / GROW) as f32).clamp(0.0, 1.0));
    let hold = if reach > WIDE_RADIUS { HOLD_WIDE } else { HOLD };
    let fade = released.map_or(1.0, |released| {
        let start = released.max(hold);
        1.0 - rune::Easing::EASE_OUT.eval((((age - start).max(0.0) / FADE) as f32).clamp(0.0, 1.0))
    });
    (r, fade)
}

/// Make `control` (keyed `key`) hear a press: clip it to `radius` and start a ripple where it lands.
pub fn press(control: El, key: &str, radius: f32) -> El {
    let k = key.to_string();
    control.clip_rounded(radius).on_drag(move |s: &mut crate::State, d: &mut Drag, _: &mut rune::Tx| {
        match d.phase {
            Phase::Down if !s.reduced_motion() => start(&k, d, s.now),
            Phase::Up => release(&k, s.now),
            _ => {}
        }
    })
}

/// The circle for `key`'s live ripple, if it has one. A control with layers puts this between its fill and its content.
pub fn wave(key: &str, color: Color, strength: f32) -> Option<El> {
    let ink = INK.with_borrow(|list| list.iter().find(|ink| ink.key == key).map(|ink| (ink.x, ink.y, ink.w, ink.h, ink.at, ink.release)))?;
    let (x, y, w, h, at, release) = ink;
    let reach = (x.max(w - x)).hypot(y.max(h - y));
    let (r, fade) = shape((now() - at).max(0.0), release.map(|t| t - at), reach);
    // Its explicit clock owns the fade. When `tick` retires it, Rune must not schedule a second removal fade.
    Some(el().key("ripple").absolute(x - r, y - r).size(r * 2.0, r * 2.0).radius(r).fill(color).opacity(strength * fade).opacity_motion(rune::Anim::INSTANT).transition(Transition::none()))
}

/// A shared keyboard observer: look up the control's measured rect through the event's deferred
/// `Tx::read_layout`, then start and release centre ink. It never consumes activation.
pub(crate) fn keyboard_ink(key: &str, s: &mut crate::State, event: &rune::KeyEvent, tx: &mut rune::Tx) -> bool {
    if event.key != rune::Key::Enter && !matches!(&event.key, rune::Key::Text(text) if text == " ") { return false; }
    if tx.key_repeat() { return false; }
    if s.reduced_motion() {
        // Become quiet immediately on the preference change, not a fade later.
        INK.with_borrow_mut(Vec::clear);
        return false;
    }
    let key = key.to_string();
    tx.read_layout(key.clone(), move |s: &mut crate::State, rect: Option<[f32; 4]>, _tx: &mut rune::Tx| {
        // The deferred read can land after Escape or a preference change: never start an out-of-date wave.
        if s.reduced_motion() { return; }
        let Some([_, _, w, h]) = rect else { return };
        spawn(&key, w / 2.0, h / 2.0, w, h, now());
        release(&key, now());
    });
    false
}

/// Discard active waves as soon as reduced motion starts. No fade should linger on the old clock.
pub fn begin_frame(reduced: bool) {
    // A held pointer's ink is decoration too. Reduced motion hides it immediately; release is not needed to retire it.
    if reduced { INK.with_borrow_mut(Vec::clear); }
}

/// One press surface with pointer and keyboard ink plus the web's matching give. A small control
/// uses `scale == 1.0` only when the web leaves its kind still (a full-width session row, menu
/// item or tab); a pill uses `theme::PILL_PRESS`, a whole tile `theme::TILE_PRESS`.
pub fn surface(control: El, key: &str, radius: f32, color: Color, strength: f32, scale: f32) -> El {
    on(control.press_scale(scale).press_motion(crate::theme::PRESS_DOWN, crate::theme::PRESS_UP), key, radius, color, strength)
}

/// A still full-width row, menu item or tab: the web's ripple, without a scale.
pub fn row(control: El, key: &str, radius: f32, color: Color, strength: f32) -> El {
    on(control, key, radius, color, strength)
}

/// Attach a keyboard-ink observer without changing a control's existing press handler. Shared by
/// the ordinary surface and tabs, whose own drag starts pointer ink.
pub fn keyboard_clip(control: El, key: &str, color: Color, strength: f32) -> El {
    let control = control.chain_on_key_preview({
        let key = key.to_string();
        move |s: &mut crate::State, event: &rune::KeyEvent, tx: &mut rune::Tx| {
            if keyboard_ink(&key, s, event, tx) { /* activation belongs to the control */ }
            false
        }
    });
    match wave(key, color, strength) {
        Some(w) => control.child(w),
        None => control,
    }
}

/// `press` and `wave` for a control whose face is one fill: the ripple goes over everything in it.
/// Keyboard activation shares the same ripple and its release tail.
pub fn on(control: El, key: &str, radius: f32, color: Color, strength: f32) -> El {
    keyboard_clip(press(control, key, radius), key, color, strength)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::State;
    use rune::{Cx, Runtime};

    fn harness(s: &State, _: &mut Cx<State>) -> El {
        begin_frame(false);
        on(el().key("button").size(80.0, 40.0), "button", 8.0, s.theme.text, 0.2)
    }

    fn clear() {
        INK.with_borrow_mut(Vec::clear);
    }

    #[test]
    fn the_wave_runs_the_web_ripple_clocks() {
        let (r0, f0) = shape(0.0, Some(0.0), 40.0);
        assert!(r0.abs() < 1e-3 && (f0 - 1.0).abs() < 1e-3, "it grows from nothing at full ink");
        // `ripple-grow`: cubic-bezier(0.2, 0, 0, 1) over 450 ms, to the farthest corner.
        for ms in [50.0, 150.0, 300.0, 450.0] {
            let want = 40.0 * rune::Easing::cubic(0.2, 0.0, 0.0, 1.0).eval((ms / 450.0) as f32);
            assert!((shape(ms / 1000.0, Some(0.0), 40.0).0 - want).abs() < 1e-3, "radius at {ms} ms");
        }
        // A click's ink holds 220 ms, then fades over 280 ms on CSS ease-out; a wide one holds 340 ms.
        assert!(shape(0.21, Some(0.0), 40.0).1 == 1.0 && shape(0.30, Some(0.0), 40.0).1 < 1.0 && shape(0.50, Some(0.0), 40.0).1.abs() < 1e-3);
        assert!(shape(0.33, Some(0.0), 400.0).1 == 1.0 && shape(0.62, Some(0.0), 400.0).1.abs() < 1e-3);
        assert!(((1.0 - shape(0.36, Some(0.0), 40.0).1) - rune::Easing::EASE_OUT.eval(0.5)).abs() < 1e-3, "half its fade at 360 ms");
        // Held ink keeps full strength. An early release still waits out minimum visibility.
        assert_eq!(shape(0.4, None, 40.0).1, 1.0);
        assert_eq!(shape(0.21, Some(0.1), 40.0).1, 1.0);
        assert!(shape(0.62, Some(0.4), 40.0).1 > 0.0);
        assert!(shape(0.68, Some(0.4), 40.0).1 < 1e-3);
    }

    // A second press on any other control retires the old pointer's ink before the next wave.
    #[test]
    fn another_control_releases_the_previous_pointer_wave() {
        clear();
        fn both(s: &State, _: &mut Cx<State>) -> El {
            rune::row()
                .child(on(el().key("first").size(160.0, 34.0), "first", 8.0, s.theme.text, 0.16))
                .child(on(el().key("second").size(90.0, 34.0), "second", 8.0, s.theme.text, 0.16))
        }
        let mut rt = Runtime::new(State::new(), both, (260.0, 70.0), rune::Env::new(true, 1.0));
        rt.poll = Some(|_s: &mut State, now: f64, _tx: &mut rune::Tx| { set_now(now); tick(now) });
        rt.frame(0.0);
        rt.pointer_down(40.0, 16.0);
        rt.frame(0.016);
        assert!(rt.presented("first/ripple").is_some());
        rt.pointer_down(210.0, 16.0);
        rt.frame(0.032);
        assert!(INK.with_borrow(|list| list.iter().find(|ink| ink.key == "first").is_some_and(|ink| ink.release.is_some())), "pressing elsewhere releases the old row's ink into its tail");
        assert!(rt.presented("second/ripple").is_some());
        rt.pointer_up(40.0, 16.0);
        clear();
    }

    #[test]
    fn a_held_pointer_keeps_ink_then_releases_it_after_minimum_visibility() {
        clear();
        let mut rt = Runtime::new(State::new(), harness, (100.0, 60.0), rune::Env::new(true, 1.0));
        rt.poll = Some(|_s: &mut State, now: f64, _tx: &mut rune::Tx| {
            set_now(now);
            tick(now)
        });
        for _ in 0..3 { rt.frame(0.0); }
        rt.state.now = 0.0;
        rt.pointer_move(20.0, 20.0);
        rt.pointer_down(20.0, 20.0);
        rt.frame(0.0);
        assert!(rt.presented("ripple").is_some(), "pressing paints ink");
        for _ in 0..60 { rt.frame(0.02); }
        let opacity = rt.presented("ripple").expect("held ink has no lifetime cap").1;
        assert_eq!(opacity, 0.2, "held ink stays at its full strength");
        rt.state.now = 1.2;
        rt.pointer_up(20.0, 20.0);
        // A long press has already satisfied minimum visibility. Fade immediately on release.
        for _ in 0..7 { rt.frame(0.02); }
        let fading = rt.presented("ripple").expect("fading ink").1;
        assert!(fading > 0.0 && fading < opacity);
        for _ in 0..9 { rt.frame(0.02); }
        assert!(rt.presented("ripple").is_none(), "released ink is retired after its fade");
        clear();
    }
}
