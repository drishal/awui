//! The web's bounce on a tool card's fold (`Collapse.tsx`'s unfurl and shut, `--spring` in `motion.css`),
//! played on Rune's fold glides.
//!
//! The web grows a body's measured height on `--spring` over 0.38 s: it reaches its mark at 31 %, runs
//! 5.5 % past it, and settles back. It shuts in 260 ms: down to nothing at 72 %, a give of
//! `min(8, 5 %)` px back up at 88 %, and still. Rune's fold glide (`El::fold_glide`) lands a spring
//! the moment it reaches its target, so on its own it opens and shuts with no give at either end.
//! This module runs the two ends as phases on the clock instead. Opening, the body first aims 5.5 %
//! past what it holds (`Rise`, on the open spring) and then settles back (`Settle`, on the shut
//! spring), so the edge overshoots and comes back over the web's own plateau. Shutting, it falls on
//! the shut spring (`Fall`), then gives back up off the floor on the press spring (`Rebound`) and
//! lands (`Land`). Every glide that carries the fold (its row and its body) reads the same phase, so
//! they retarget together on one spring. The phase boundaries were fitted to the web's curves by
//! simulating Rune's spring with its landing clamp: the open peak sits at 4.5 % to 5.5 % from 120 ms
//! to 190 ms (the web's is 5.5 % from 140 ms to 200 ms) and is back by 330 ms (the web's by 300 ms).
//!
//! Only a head pressed by hand gives: a fold opened by find, a reveal or a restore lands as before,
//! and reduced motion never gives.

use std::collections::HashMap;

use rune::{El, Spring, Tx, el};

use crate::State;
use crate::theme;

/// How far past its body an unfurl runs: `--spring`'s peak (1.055 at 45 % of its clock).
const OVERSHOOT: f32 = 0.055;
/// The most a shut gives back up off the floor, and its share of a short body (`Collapse.tsx`'s `give`).
const GIVE_MAX: f32 = 8.0;
const GIVE_SHARE: f32 = 0.05;
/// The rebound aims past the give, since the press spring turns back before reaching its aim.
const REBOUND_AIM: f32 = 1.5;

/// Where a pressed fold is in its bounce.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Phase {
    /// Opening: aiming past the body on the open spring.
    Rise,
    /// Opening: settling back onto the body on the shut spring.
    Settle,
    /// Shutting: falling to nothing on the shut spring.
    Fall,
    /// Shutting: giving back up off the floor on the press spring.
    Rebound,
    /// Shutting: landing from the give on the press spring.
    Land,
}

impl Phase {
    /// How long this phase lasts, and the phase after it (none: the bounce is over).
    fn span(self) -> (f64, Option<Phase>) {
        match self {
            Phase::Rise => (0.19, Some(Phase::Settle)),
            Phase::Settle => (0.23, None),
            Phase::Fall => (0.175, Some(Phase::Rebound)),
            Phase::Rebound => (0.03, Some(Phase::Land)),
            Phase::Land => (0.125, None),
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Give {
    phase: Phase,
    /// When this phase ends, on `Tx::clock`.
    due: f64,
}

/// The folds giving now, and each open body's last measured height (what a shut's give is a share of).
#[derive(Default)]
pub(crate) struct Gives {
    giving: HashMap<String, Give>,
    heights: HashMap<String, f32>,
}

impl Gives {
    /// The phase a fold is in, if it is giving.
    pub(crate) fn phase(&self, key: &str) -> Option<Phase> {
        self.giving.get(key).map(|give| give.phase)
    }
}

/// A head pressed by hand: the fold `key` starts its bounce, opening or shutting, now. The poll hook
/// is woken when its first phase ends (`tick` asks for each later one).
pub(crate) fn start(s: &mut State, key: &str, opening: bool, tx: &mut Tx) {
    if s.reduced {
        return;
    }
    let phase = if opening { Phase::Rise } else { Phase::Fall };
    let due = tx.clock() + phase.span().0;
    s.gives.giving.insert(key.to_string(), Give { phase, due });
    tx.wake_at(due);
}

/// The poll hook's step: each fold whose phase has run out moves to the next (a late poll catches up
/// through every phase it missed, so the bounce keeps the clock its glide started on). A change
/// animates, since nothing in this window's input caused it and Rune would land it at once otherwise.
pub(crate) fn tick(s: &mut State, clock: f64, tx: &mut Tx) -> bool {
    if s.gives.giving.is_empty() {
        return false;
    }
    let mut changed = false;
    s.gives.giving.retain(|_, give| {
        while clock >= give.due {
            changed = true;
            match give.phase.span().1 {
                Some(next) => {
                    give.phase = next;
                    give.due += next.span().0;
                }
                None => return false,
            }
        }
        true
    });
    if changed {
        tx.animated();
    }
    if let Some(due) = s.gives.giving.values().map(|give| give.due).min_by(f64::total_cmp) {
        tx.wake_at(due);
    }
    changed
}

/// The spring a fold's glides ride now: its phase's, else the open spring opening and the shut one shutting.
pub(crate) fn spring(s: &State, key: &str, open: bool) -> Spring {
    match s.gives.phase(key) {
        Some(Phase::Rise) => theme::SPRING,
        Some(Phase::Settle | Phase::Fall) => theme::FOLD_CLOSE,
        Some(Phase::Rebound | Phase::Land) => theme::PRESS,
        None if open => theme::SPRING,
        None => theme::FOLD_CLOSE,
    }
}

/// The room below an opening body's contents while it rises: 5.5 % of what it holds, read from its
/// layout in the same commit (`layout_with` settles on the first layout), so the first frame
/// already aims past it.
pub(crate) fn overshoot(s: &State, key: &str) -> Option<El> {
    if s.gives.phase(key) != Some(Phase::Rise) {
        return None;
    }
    let room = rune::memo::layout_with(&unfurl_key(key), |r| (r[3] * OVERSHOOT).round())?;
    (room >= 1.0).then(|| el().key(format!("{key}-give")).w_full().h(room))
}

/// A shut body's height while it gives back up off the floor (none at any other time).
pub(crate) fn rebound(s: &State, key: &str) -> Option<f32> {
    if s.gives.phase(key) != Some(Phase::Rebound) {
        return None;
    }
    let body = s.gives.heights.get(key).copied().unwrap_or(GIVE_MAX / GIVE_SHARE);
    let give = (body * GIVE_SHARE).round().min(GIVE_MAX);
    (give >= 1.0).then_some(give * REBOUND_AIM)
}

/// The key an open body's contents take, which its overshoot reads.
pub(crate) fn unfurl_key(key: &str) -> String {
    format!("{key}-unfurl")
}

/// Keep an open body's height for the give its shut will have. A move that keeps the height (a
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
    })
}
