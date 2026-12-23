//! A dialog that pours out of what opened it (`src/web/sheet-pour.ts`): the status island's pill, its bubble and its git
//! row lead to the Git panel, which grows from the box that was pressed and is drawn back into it, on the island's springs.
//! Like the model picker's (picker_pour.rs) only a bare surface changes size, while the words are laid out once at rest and
//! cut to it. This one stays in the tree on its way back, so that way is sampled too: what is thrown away is a surface that
//! has already melted into the pill.

use std::cell::Cell;

use rune::{El, Spring, Transition, col, el};

use crate::State;
use crate::picker_pour::damping;

/// The surface's parts in the window: width, height, middle, foot, corner, and how far open it is.
type Parts = [f32; 6];

/// What each part is pulled with, and how many points past its mark it may run (`SHAPES`, `PAST` in island-motion.ts).
const OUT: [(f32, f32); 6] = [(400.0, 11.0), (400.0, 10.0), (400.0, 2.0), (420.0, 0.0), (400.0, 0.0), (330.0, 0.0)];
const BACK: [(f32, f32); 6] = [(520.0, 0.0), (560.0, 0.0), (420.0, 0.0), (420.0, 0.0), (560.0, 0.0), (620.0, 0.0)];
/// How long each way is watched; the way back is over once the surface has melted (`POUR_BACK_MS`).
const LONGEST: f64 = 0.62;
const BACK_FOR: f64 = 0.32;
/// How open the surface is when it is whole: under this it is melting out of what was pressed (`MELT`).
const MELT: f32 = 0.08;

#[derive(Debug, Clone, Copy, PartialEq, Default)]
enum Phase {
    /// Opened from somewhere else: an ordinary dialog.
    #[default]
    Plain,
    /// Just opened: not laid out yet, so there is no box to grow to.
    New,
    Moving { from: Parts, speed: Parts, since: f64, back: bool },
    Rest,
}

/// What one dialog remembers of its pour.
#[derive(Default)]
pub struct SheetPour {
    phase: Phase,
    /// The key it came out of and the one it goes back into: a row's island shuts behind it, and leaves the pill.
    from: &'static str,
    to: &'static str,
    /// The card at rest and what was pressed, as the last views had them: layout is only answered while a view is built, and
    /// a press and the clock both run outside one. The pressed box is kept from the first view that still has it.
    card: Cell<Option<[f32; 4]>>,
    pressed: Cell<Option<[f32; 4]>>,
}

/// The surface this frame in the card's own coordinates, the card's size at rest, and how much of everything is there.
pub struct Frame { left: f32, top: f32, w: f32, h: f32, radius: f32, ink: f32, melt: f32, pub card: [f32; 2], pub open: f32 }

fn box_of(key: &str) -> Option<[f32; 4]> { rune::memo::layout_with(key, |r| r).filter(|r| r[2] > 0.0 && r[3] > 0.0) }

fn parts([x, y, w, h]: [f32; 4], radius: f32, open: f32) -> Parts { [w, h, x + w / 2.0, y + h, radius, open] }

/// Each part and its speed `t` seconds on its way from `from` to `to`.
fn run(from: Parts, speed: Parts, to: Parts, back: bool, t: f32) -> (Parts, Parts) {
    let (mut at, mut v) = (to, [0.0; 6]);
    for (i, (stiffness, past)) in if back { BACK } else { OUT }.into_iter().enumerate() {
        (at[i], v[i]) = Spring::from_omega_zeta(stiffness.sqrt(), damping(past, to[i] - from[i])).sample(from[i], speed[i], to[i], t);
    }
    (at, v)
}

impl SheetPour {
    /// Opened by a press on `from`, to be drawn back into `to`.
    pub fn out_of(from: &'static str, to: &'static str, still: bool) -> Self {
        SheetPour { phase: if still { Phase::Plain } else { Phase::New }, from, to, ..Default::default() }
    }

    /// On its way back: still drawn, though its dialog is shut.
    pub fn leaving(&self) -> bool { matches!(self.phase, Phase::Moving { back: true, .. }) }

    /// Whether this dialog came out of something, and so neither rises in nor blurs the page.
    pub fn poured(&self) -> bool { self.phase != Phase::Plain }

    /// Shut: turn round from wherever it is. A plain dialog just goes.
    pub fn shut(&mut self, radius: f32, now: f64, still: bool) {
        let at = self.card.get().map(|r| parts(r, radius, 1.0));
        self.phase = match (self.phase, at) {
            (Phase::Rest, Some(rest)) if !still => Phase::Moving { from: rest, speed: [0.0; 6], since: now, back: true },
            (Phase::Moving { from, speed, since, back: false }, Some(rest)) if !still => {
                let (at, speed) = run(from, speed, rest, false, (now - since) as f32);
                Phase::Moving { from: at, speed, since: now, back: true }
            }
            (Phase::Moving { back: true, .. }, _) => return,
            _ => Phase::Plain,
        };
    }

    /// The surface this frame, or `None` at rest and for a plain dialog. One that was not laid out yet has no size.
    pub fn frame(&self, key: &str, radius: f32, now: f64) -> Option<Frame> {
        let none = Frame { left: 0.0, top: 0.0, w: 0.0, h: 0.0, radius, ink: 0.0, melt: 0.0, card: [0.0, 0.0], open: 0.0 };
        let Phase::Moving { from, speed, since, back } = self.phase else { return (self.phase == Phase::New).then_some(none) };
        let Some(rest) = card(key) else { return Some(none) };
        let to = if back { box_of(self.to).map_or(from, |r| parts(r, r[3] / 2.0, 0.0)) } else { parts(rest, radius, 1.0) };
        let (at, _) = run(from, speed, to, back, (now - since).max(0.0) as f32);
        let open = at[5].clamp(0.0, 1.0);
        let bloom = 4.0 * open * (1.0 - open);
        let (w, h) = (at[0].max(0.0) * (1.0 - 0.05 * bloom), at[1].max(0.0));
        let clear = ((open - 0.18) / 0.62).clamp(0.0, 1.0);
        Some(Frame {
            left: at[2] - w / 2.0 - rest[0],
            top: at[3] - h - rest[1],
            w,
            h,
            radius: (at[4] + 14.0 * bloom).max(0.0),
            ink: clear * clear * (3.0 - 2.0 * clear),
            melt: (open / MELT).min(1.0),
            card: [rest[2], rest[3]],
            open,
        })
    }

    /// Called by every view that draws the dialog: remember where things are.
    pub(crate) fn seen(&self, key: &str) {
        if self.pressed.get().is_none() { self.pressed.set(box_of(self.from)); }
        if let Some(card) = card(key) { self.card.set(Some(card)); }
    }

    /// Start once the card is laid out, keep the frames coming, and end it. True while it moved.
    pub fn tick(&mut self, now: f64, still: bool, tx: &mut rune::Tx) -> bool {
        self.phase = match self.phase {
            Phase::Plain | Phase::Rest => return false,
            Phase::Moving { back: true, .. } if still => Phase::Plain,
            _ if still => Phase::Rest,
            Phase::New => match self.pressed.get().filter(|_| self.card.get().is_some()) {
                Some(r) => Phase::Moving { from: parts(r, r[3] / 2.0, 0.0), speed: [0.0; 6], since: now, back: false },
                // Laid out, and what was pressed is nowhere: there is nothing to come out of.
                None if self.card.get().is_some() => Phase::Rest,
                None => Phase::New,
            },
            Phase::Moving { since, back: false, .. } if now - since > LONGEST => Phase::Rest,
            Phase::Moving { since, back: true, .. } if now - since > BACK_FOR => Phase::Plain,
            moving => moving,
        };
        if !matches!(self.phase, Phase::Plain | Phase::Rest) { tx.wake_after(std::time::Duration::ZERO); }
        true
    }
}

/// The dialog's card at rest in the window. Its height is its contents' own: the card itself is held to what is answered
/// here, so it could never correct a first guess.
fn card(key: &str) -> Option<[f32; 4]> {
    let (w, h) = rune::memo::layout_with("root", |r| (r[2], r[3]))?;
    let [_, _, own, tall] = box_of(&format!("{key}-scroll"))?;
    Some([(w - own) / 2.0, (h - tall) / 2.0, own, tall])
}

/// A fill and a shadow only take a spring: one that is there within a frame.
const AT_ONCE: Spring = Spring::from_omega_zeta(4000.0, 1.0);

/// Nothing of its own moves: not its box, nor the fill and shadow the card hands to the bare surface and back.
pub fn still(e: El) -> El { e.motion(AT_ONCE).frame_motion(rune::Anim::INSTANT).opacity_motion(rune::Anim::INSTANT).transition(Transition::none()) }

/// The words of a poured card at rest, held as they are while it pours: the same elements in the same place, so they keep
/// their scroll and focus when it lands, and leave no copy fading behind when it goes.
pub fn rested(contents: El) -> El { still(col().key("sheet-words")).w_full().child(still(contents)) }

/// The card `room` around its contents while it pours: a bare surface behind words that are cut to it.
pub fn poured(s: &State, room: El, contents: El, at: &Frame) -> El {
    let t = &s.theme;
    if at.card[1] == 0.0 { return still(room).opacity(0.0).child(rested(contents)); }
    let shell = el().key("sheet-shell").absolute(at.left, at.top).size(at.w, at.h).radius(at.radius).fill(t.card()).border(1.0, t.hairline_strong());
    still(room).h(at.card[1])
        .child(still(crate::ui::float_shadow(shell, t)).opacity(at.melt))
        .child(still(el().key("sheet-words")).absolute(at.left + 1.0, at.top + 1.0).size((at.w - 2.0).max(0.0), (at.h - 2.0).max(0.0)).clip_rounded((at.radius - 1.0).max(0.0)).opacity(at.ink)
            .child(still(contents).absolute(-at.left - 1.0, -at.top - 1.0).w(at.card[0])))
}
