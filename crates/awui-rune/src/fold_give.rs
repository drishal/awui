//! A pressed fold opens and shuts on the web's own clock (`Collapse.tsx`'s unfurl and shut,
//! `--spring` in `motion.css`), frame by frame.
//!
//! The web animates the measured height of the body itself, so the page reflows under it and
//! everything below the fold moves with its edge. Opening, the height runs `--spring` (the sampled
//! `linear()` in `theme::SPRING_STOPS`) over `--dur-open`, 0.38 s: past the body by 5.5 % at 45 %,
//! then back. Shutting, it runs Collapse.tsx's keyframes under CSS `ease-out` over 260 ms: to nothing
//! at 72 %, `min(8, 5 %)` px back up at 88 %, nothing again, and the body stays mounted until 330 ms.
//! While it shuts, its contents ride 10 px up on `--ease-spring` over 220 ms at full strength; opening,
//! they drop out from under the head, 24 px down into place on the height's own spring (a thought's first
//! line comes from its preview instead). Every transcript fold also fills down (`fill`): its moving edge is
//! a soft fade, 26 px deep as it starts opening and gone as it lands (`ease-out`, 380 ms), and 26 px deep
//! again as it shuts (`ease-in`, 208 ms).
//!
//! Rune does the same: a pressed fold's body takes its height from these curves at the frame's
//! clock (the poll hook steps it), and while any fold is driven every fold glide and the transcript's
//! rows land on their layout at once (`Spring::NONE`), so the rows below follow the edge exactly as the
//! web's reflow does. A shut that interrupts an opening starts from the height the body has reached, as
//! the web's measures the box mid-grow; an opening always unfurls from nothing, as the web's does.
//!
//! Only a head pressed by hand runs this: a fold opened by find, a reveal or a restore glides on the
//! fold springs as before, and reduced motion never drives one (its body lands at once).

use std::collections::HashMap;

use rune::{Easing, El, Spring, Tx};

use crate::State;
use crate::theme;

/// `--dur-open`: how long an opening runs.
pub(crate) const OPEN: f64 = 0.38;
/// `SHUT_MS`: how long a shut's keyframes run.
pub(crate) const SHUT: f64 = 0.26;
/// `COLLAPSE_MS + 40`: how long a shut body stays mounted (its contents leave after it has landed).
pub(crate) const MOUNTED: f64 = 0.33;
/// How far a shutting body's contents ride up, and over how long (`.collapse.is-unfurl > * > *`).
const RIDE: f32 = 10.0;
const RIDE_S: f64 = 0.22;
/// How far above its place an opening body's contents start (`Collapse.tsx`'s `DROP`): under the head.
const DROP: f32 = 24.0;
/// How deep a filling body's moving edge fades (`Collapse.tsx`'s `FILL_FADE`), and how long its shut fade takes.
const FILL_FADE: f32 = 26.0;
const FILL_SHUT_S: f64 = SHUT * 0.8;
/// The most a shut gives back up off the floor, and its share of a short body (`Collapse.tsx`'s `give`).
const GIVE_MAX: f32 = 8.0;
const GIVE_SHARE: f32 = 0.05;

/// CSS's `ease-out` and `ease-in` keywords (WAAPI's `easing: "ease-out"`), and `--ease-spring`.
const CSS_EASE_OUT: Easing = Easing::cubic(0.0, 0.0, 0.58, 1.0);
const CSS_EASE_IN: Easing = Easing::cubic(0.42, 0.0, 1.0, 1.0);
const EASE_SPRING: Easing = Easing::cubic(0.34, 1.4, 0.64, 1.0);

/// `--spring` at `x` of its clock: the browser's sampled curve.
fn spring_at(x: f64) -> f32 {
    Easing::Piecewise(&theme::SPRING_STOPS).eval((x as f32).clamp(0.0, 1.0))
}

/// An opening body's height `t` seconds in, for contents `h` tall.
pub(crate) fn open_height(t: f64, h: f32) -> f32 {
    h * spring_at(t / OPEN)
}

/// A shutting body's height `t` seconds in, from `from` tall.
pub(crate) fn shut_height(t: f64, from: f32) -> f32 {
    shut_height_key(t, from, "")
}

/// Only the transient approval takes this 120 ms close; ordinary folds retain their measured shut.
pub(crate) fn quick_close(key: &str) -> bool { key == "questions" }
#[cfg(test)]
pub(crate) fn quick_shut_height(t: f64, from: f32) -> f32 {
    (from * (1.0 - CSS_EASE_OUT.eval(((t / 0.12) as f32).clamp(0.0, 1.0)))).max(0.0)
}

fn shut_height_key(t: f64, from: f32, key: &str) -> f32 {
    if quick_close(key) {
        return (from * (1.0 - CSS_EASE_OUT.eval(((t / 0.12) as f32).clamp(0.0, 1.0)))).max(0.0);
    }
    let p = CSS_EASE_OUT.eval(((t / SHUT) as f32).clamp(0.0, 1.0));
    let give = (from * GIVE_SHARE).round().min(GIVE_MAX);
    if p <= 0.72 {
        from * (1.0 - p / 0.72)
    } else if p <= 0.88 {
        give * (p - 0.72) / 0.16
    } else {
        give * (1.0 - (p - 0.88) / 0.12)
    }
}

/// A shutting body's contents' ride `t` seconds in (points, up is negative).
pub(crate) fn ride_at(t: f64) -> f32 {
    -RIDE * EASE_SPRING.eval(((t / RIDE_S) as f32).clamp(0.0, 1.0))
}

/// An opening body's contents' drop `t` seconds in: from under the head to their place, on the height's spring.
pub(crate) fn drop_at(t: f64) -> f32 {
    -DROP * (1.0 - spring_at(t / OPEN))
}

/// How deep a filling body's moving edge fades `t` seconds into an opening or a shut (points).
pub(crate) fn fill_at(t: f64, opening: bool) -> f32 {
    if opening {
        FILL_FADE * (1.0 - CSS_EASE_OUT.eval(((t / OPEN) as f32).clamp(0.0, 1.0)))
    } else {
        FILL_FADE * CSS_EASE_IN.eval(((t / FILL_SHUT_S) as f32).clamp(0.0, 1.0))
    }
}

#[derive(Clone, Copy, Debug)]
struct Drive {
    opening: bool,
    /// When it was pressed, on `Tx::clock`.
    start: f64,
    /// Seconds since then as of the last poll step: the frame the view draws.
    at: f64,
    /// A shut's height as it was pressed.
    from: f32,
    /// The chevron's turn as it was pressed (0 shut, 1 open), which a press mid-turn turns back from.
    turn_from: f32,
}

impl Drive {
    /// The chevron's turn now: a CSS transition on `--spring` over `--dur-open`, which a reversal
    /// mid-turn runs over the share of the way it has come (CSS's reversing shortening factor).
    fn turn(&self) -> f32 {
        let to = if self.opening { 1.0 } else { 0.0 };
        let share = f64::from((to - self.turn_from).abs()).clamp(0.05, 1.0);
        self.turn_from + (to - self.turn_from) * spring_at(self.at / (OPEN * share))
    }
}

/// The folds a press drives now, and each open body's last measured height.
#[derive(Default)]
pub(crate) struct Gives {
    driving: HashMap<String, Drive>,
    heights: HashMap<String, f32>,
    /// The run's rows landing as they arrive (`arrivals`): transcript motion the poll hook steps, as it steps the folds.
    pub(crate) arrivals: crate::arrivals::Arrivals,
}

impl Gives {
    /// Where a driven fold is (opening or not, and its frame's time in whole milliseconds): it changes
    /// every frame the fold moves, so a transcript row that hashes it rebuilds once a frame.
    pub(crate) fn phase(&self, key: &str) -> Option<(bool, u32)> {
        self.driving.get(key).map(|d| (d.opening, (d.at * 1000.0) as u32))
    }

    /// Whether any fold is driven now.
    pub(crate) fn active(&self) -> bool {
        !self.driving.is_empty()
    }

    /// Whether the transcript's layout lands at once this frame: a fold is driven, or a run's row is arriving. The web
    /// reflows at once around both (an arriving row takes its height in one frame and only its paint moves), so no glide
    /// of Rune's may ease the rows, a settled body's edge or a card's height after them.
    pub(crate) fn landing(&self) -> bool {
        self.active() || self.arrivals.active()
    }
}

/// A head pressed by hand: the fold `key` starts opening or shutting now. The poll hook is woken
/// for the next frame, and every frame after it until the fold lands (`tick`).
pub(crate) fn start(s: &mut State, key: &str, opening: bool, tx: &mut Tx) {
    if s.reduced {
        return;
    }
    let measured = s.gives.heights.get(key).copied().unwrap_or(0.0);
    // A shut measures the box where it is: mid-way through an opening, that is the height it reached.
    let from = match s.gives.driving.get(key) {
        Some(d) if d.opening => open_height(d.at, measured),
        Some(d) => shut_height(d.at, d.from),
        None => measured,
    };
    let turn_from = s.gives.driving.get(key).map_or(if opening { 0.0 } else { 1.0 }, Drive::turn);
    let start = tx.clock();
    s.gives.driving.insert(key.to_string(), Drive { opening, start, at: 0.0, from, turn_from });
    // Everything else the press moves reflows at once, as the web's page does around its one animated height.
    tx.motion(Spring::NONE);
    tx.wake_at(start);
}

/// [`start`] for a body no layout measures: a run of list rows, whose `height` the press works out itself.
pub(crate) fn start_at(s: &mut State, key: &str, opening: bool, height: f32, tx: &mut Tx) {
    s.gives.heights.insert(key.to_string(), height);
    start(s, key, opening, tx);
    // The rows change hands with the driven body in this commit. A growth stack would keep the space of the rows it loses
    // for 0.15 s, under the body; a cut keeps none.
    tx.instant();
}

/// Whether a driven fold's body still moves: past it, an open one stands at its own height and a shut one has gone
/// (its chevron may still finish its turn).
pub(crate) fn moving(s: &State, key: &str) -> bool {
    s.gives.driving.get(key).is_some_and(|d| d.at < if d.opening { OPEN } else { MOUNTED })
}

/// The height a driven fold opens to, or shut from.
pub(crate) fn full_height(s: &State, key: &str) -> f32 {
    s.gives.heights.get(key).copied().unwrap_or(0.0)
}

/// The poll hook's step: each driven fold takes the frame's time, and one that has landed lets go.
/// The change animates, since nothing in this window's input caused it.
pub(crate) fn tick(s: &mut State, clock: f64, tx: &mut Tx) -> bool {
    if s.gives.driving.is_empty() {
        return false;
    }
    // Both ways run the chevron's whole turn (0.38 s), past a shut body's 330 ms. The first frame past
    // it still draws, at the curves' ends, so the fold lands on its layout and nothing glides after.
    let mut leaving = false;
    s.gives.driving.retain(|key, d| {
        let was = d.at;
        d.at = (clock - d.start).max(0.0);
        let mounted = if !d.opening && quick_close(key) { 0.12 } else { MOUNTED };
        leaving |= !d.opening && was < mounted && d.at >= mounted;
        was < OPEN
    });
    if leaving {
        // A shut body's contents unmount this frame, at once as the web's do: no exit fade lingers past 330 ms (a thought's
        // preview shows again in this very frame, where its line stood).
        tx.instant();
    } else {
        // The frame's edges are the drive's: the layout around them lands where it reflows, never on its own spring.
        tx.animated();
        tx.motion(Spring::NONE);
    }
    if !s.gives.driving.is_empty() {
        // Due now: the next frame wakes the hook again.
        tx.wake_at(clock);
    }
    true
}

/// The spring a fold's glides ride: none while any fold is driven (each edge is its layout, which the
/// drive moves), else the open spring opening and the shut one shutting (a fold find or a restore moves).
pub(crate) fn spring(s: &State, open: bool) -> Spring {
    if s.gives.landing() {
        Spring::NONE
    } else if open {
        theme::SPRING
    } else {
        theme::FOLD_CLOSE
    }
}

/// A transcript growth stack's glide: its rows land on their layout at once while a fold is driven or a row arrives (the
/// driven edge or the arriving row's paint is the motion, and a row easing behind it would clip what it holds or open a gap), else Rune's growth spring.
pub(crate) fn growth(s: &State) -> rune::GrowthSpec {
    let spec = rune::GrowthSpec::default();
    if s.gives.landing() { rune::GrowthSpec { spring: Spring::NONE, ..spec } } else { spec }
}

/// `el` as a row of a transcript growth stack: while a fold is driven or a row arrives it lands on its layout at once. A growth stack paces a
/// row with no glide of its own at its streaming speed cap whatever the stack's spring, so a card or a reply under a driven
/// fold would crawl behind its edge (clipping the card's last rows, or opening a gap above the reply).
pub(crate) fn riding(s: &State, el: El) -> El {
    if s.gives.landing() { el.fold_glide(Spring::NONE) } else { el }
}

/// A driven body's height this frame (none when the fold is not driven).
pub(crate) fn height(s: &State, key: &str) -> Option<f32> {
    let d = s.gives.driving.get(key)?;
    if !d.opening && d.at >= MOUNTED {
        return Some(0.0);
    }
    Some(if d.opening {
        // The contents' own height, read from their layout in this commit (`layout_with` settles on the
        // first layout), else the last one kept.
        let h = rune::memo::layout_with(&unfurl_key(key), |r| r[3]).or_else(|| s.gives.heights.get(key).copied()).unwrap_or(0.0);
        open_height(d.at, h)
    } else {
        shut_height_key(d.at, d.from, key)
    })
}

/// `body` at a fold's height: the driven one, else nothing when shut, else its contents' own. An open body leaves
/// its height unset: a NaN height is not `auto` to Rune, and a scroller inside it would count for nothing.
pub(crate) fn sized(body: El, open: bool, driven: Option<f32>) -> El {
    match driven.or((!open).then_some(0.0)) {
        Some(h) => body.h(h),
        None => body,
    }
}

/// Whether a shut fold's contents are still mounted (driven shut, not yet past `MOUNTED`).
pub(crate) fn shutting(s: &State, key: &str) -> bool {
    s.gives.driving.get(key).is_some_and(|d| !d.opening && d.at < MOUNTED)
}

/// A driven fold's chevron this frame, as the share of its turn from shut (0) to open (1).
pub(crate) fn turn(s: &State, key: &str) -> Option<f32> {
    s.gives.driving.get(key).map(Drive::turn)
}

/// A fold chevron's angle at `share` of its turn, between its shut and open angles.
pub(crate) fn angle(shut: f32, open: f32, share: f32) -> f32 {
    shut + (open - shut) * share
}

/// How far a thought's first line is from its place in the body this frame, as a share of the way to its folded
/// preview (1 at the preview, 0 in place), while its fold is driven (`Collapse.tsx`'s `from` and `anchor`).
/// Opening, it starts at the preview and rides `--spring` home over 0.38 s, past its place and back with the edge;
/// shutting, it runs the open backwards on the shut's clock: up to the preview by 72 % (CSS `ease-out` over 260 ms),
/// then held there until the body leaves.
pub(crate) fn line_share(s: &State, key: &str) -> Option<f32> {
    let d = s.gives.driving.get(key)?;
    Some(if d.opening {
        1.0 - spring_at(d.at / OPEN)
    } else {
        (CSS_EASE_OUT.eval(((d.at / SHUT) as f32).clamp(0.0, 1.0)) / 0.72).min(1.0)
    })
}

/// Whether the fold `key` is driven by a press now (opening, shutting, or its chevron finishing its turn).
pub(crate) fn driving(s: &State, key: &str) -> bool {
    s.gives.driving.contains_key(key)
}

/// A driven body's contents' ride this frame: down out of the head as it opens, up a little as it shuts.
pub(crate) fn ride(s: &State, key: &str) -> Option<f32> {
    s.gives.driving.get(key).filter(|_| !quick_close(key)).map(|d| if d.opening { drop_at(d.at) } else { ride_at(d.at) })
}

/// A filling body's soft edge this frame, as the share of its `height` the fade covers.
pub(crate) fn fill(s: &State, key: &str, height: f32) -> Option<f32> {
    let d = s.gives.driving.get(key)?;
    let depth = fill_at(d.at, d.opening);
    (depth > 0.01 && height > 0.5).then(|| (depth / height).min(1.0))
}

/// The key an open body's contents take, whose layout gives the height an opening grows to.
pub(crate) fn unfurl_key(key: &str) -> String {
    format!("{key}-unfurl")
}

/// Keep an open body's height for the shut that follows it. A move that keeps the height (a
/// scroll) changes nothing and runs no view.
pub(crate) fn measured(contents: El, key: &str) -> El {
    let key = key.to_string();
    contents.on_layout_tx(move |s: &mut State, rect: [f32; 4], tx: &mut Tx| {
        let h = rect[3];
        if s.gives.heights.get(&key).is_some_and(|old| (old - h).abs() < 0.5) {
            tx.live_only();
            return;
        }
        if s.gives.heights.len() > 512 {
            s.gives.heights.clear();
        }
        s.gives.heights.insert(key.clone(), h);
        if s.sidebar_animating { tx.live_only(); }
    })
}

/// A test runtime with the poll hook's fold step (the app's `poll` runs it every frame a press wakes): without it a
/// pressed fold would hold its first frame.
#[cfg(test)]
pub(crate) fn stepped(mut rt: rune::Runtime<State>) -> rune::Runtime<State> {
    rt.poll = Some(|s: &mut State, t: f64, tx: &mut Tx| {
        let folds = tick(s, t, tx);
        crate::arrivals::tick(s, t, tx) | folds
    });
    rt
}
