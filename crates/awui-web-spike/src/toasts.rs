//! The notice stack, as `toasts.css` draws it: background notices ("finished", "needs you", an undo)
//! as cards behind one another, newest in front. A card behind hangs 7 px lower, is 5 % smaller toward its
//! bottom edge and 35 % dimmer per slot; the stack fans out into a list while the pointer is on it. Only
//! offset, scale and opacity change, so nothing is laid out again; every card has the same height.
//!
//! The data side is pure (`push`, `dismiss`, `sweep`, `slot`) and mirrors `src/web/toast-stack.ts`: the cap of
//! three drawn plus "+N", a repeat of one key merging into one card, and deadlines that freeze while the
//! stack is held. `stack` draws it, on the spring for arriving and fanning, quick and unsprung for leaving.

use rune::{Align, El, Side, Transition, col, el, row, text};

use crate::icons;
use crate::theme::{self, Theme};
use crate::ui::icon_button;
use crate::State;

/// How many cards are drawn; the rest are only counted.
pub const MAX_VISIBLE: usize = 3;
const CARD_H: f32 = 44.0;
const GAP: f32 = 6.0;
const WIDTH: f32 = 360.0;
/// How long a notice stays before it goes (the web's default for a plain notice).
pub const LIFE: f64 = 5.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Ok,
    Warn,
    Danger,
    Plain,
}

#[derive(Clone, Debug)]
pub struct Toast {
    pub id: u64,
    /// Notices with the same key are one card: a chat that finishes twice.
    pub key: String,
    pub text: String,
    pub kind: Kind,
    pub count: u32,
    /// When it goes (the app clock); `None` while it is held.
    pub deadline: Option<f64>,
}

#[derive(Clone, Debug, Default)]
pub struct Stack {
    pub toasts: Vec<Toast>,
    /// The pointer is on the stack: it is fanned out and its timers hold.
    pub fanned: bool,
    next: u64,
}

impl Stack {
    /// Add a notice in front. One with the same key merges into the card there: it moves to the front, counts up,
    /// and its timer starts over.
    pub fn push(&mut self, key: &str, text: &str, kind: Kind, now: f64) {
        let same = self.toasts.iter().position(|t| t.key == key);
        let count = same.map(|i| self.toasts.remove(i).count).unwrap_or(0) + 1;
        self.next += 1;
        self.toasts.insert(
            0,
            Toast { id: self.next, key: key.to_string(), text: text.to_string(), kind, count, deadline: if self.fanned { None } else { Some(now + LIFE) } },
        );
    }

    /// Dismiss one; the cards behind move up into its place.
    pub fn dismiss(&mut self, id: u64) {
        self.toasts.retain(|t| t.id != id);
    }

    /// Hold or release the timers as the pointer enters or leaves; a released card gets a fresh life.
    pub fn hold(&mut self, held: bool, now: f64) {
        self.fanned = held;
        for t in &mut self.toasts {
            t.deadline = if held { None } else { Some(now + LIFE) };
        }
    }

    /// Drop what has expired; true when something went (the screen must redraw).
    pub fn sweep(&mut self, now: f64) -> bool {
        let before = self.toasts.len();
        self.toasts.retain(|t| t.deadline.is_none_or(|d| d > now));
        before != self.toasts.len()
    }

    /// The next moment a deadline falls, for the frame loop to wake at.
    pub fn next_deadline(&self) -> Option<f64> {
        self.toasts.iter().filter_map(|t| t.deadline).reduce(f64::min)
    }

    pub fn hidden(&self) -> usize {
        self.toasts.len().saturating_sub(MAX_VISIBLE)
    }
}

fn rule(t: &Theme, kind: Kind) -> rune::Color {
    match kind {
        Kind::Ok => t.ok,
        Kind::Warn => t.warn,
        Kind::Danger => t.danger,
        Kind::Plain => t.muted,
    }
}

fn card(t: &Theme, toast: &Toast, slot: usize, fanned: bool) -> El {
    let s = slot as f32;
    let (y, scale, opacity) = if fanned { (s * (CARD_H + GAP), 1.0, 1.0) } else { (s * 7.0, 1.0 - s * 0.05, 1.0 - s * 0.35) };
    let id = toast.id;
    let mut c = row()
        .key(format!("toast-{id}"))
        .absolute(0.0, 0.0)
        .w(WIDTH)
        .h(CARD_H)
        .pl(14.0)
        .pr(6.0)
        .gap(10.0)
        .center_y()
        .radius(14.0)
        .fill(t.dock().alpha(0.92))
        .border(1.0, t.hairline())
        .shadow(4.0, 10.0, t.bg.alpha(0.35))
        .origin(0.5, 1.0)
        .offset(0.0, y)
        .scale(scale)
        .opacity(opacity)
        .offset_motion(theme::SPRING_ANIM)
        .scale_motion(theme::SPRING_ANIM)
        .opacity_motion(theme::ENTER)
        .transition(Transition::offset(0.0, -10.0).combined(Transition::opacity()))
        .transition_motion(theme::SPRING_ANIM, theme::LEAVE)
        // The 3 px rule in the card's meaning, on the front card only: the ones behind are depth, not a louder notice.
        .child(el().key("rule").absolute(0.0, 10.0).w(3.0).h(CARD_H - 20.0).radius(1.5).fill(if slot == 0 { rule(t, toast.kind) } else { rune::Color::TRANSPARENT }))
        .child(text(toast.text.clone()).font(theme::small()).color(t.text).truncate().grow(1.0));
    if toast.count > 1 {
        c = c.child(text(format!("×{}", toast.count)).font(theme::label()).color(t.muted));
    }
    c.child(icon_button(format!("toast-close-{id}"), icons::X, "Dismiss", t.muted, t).on_press(move |s: &mut State| s.toasts.dismiss(id)))
}

/// The stack, pushed onto the overlay layer and hung off the right edge below the header.
pub fn stack(s: &State, layer: &mut Vec<El>) {
    let t = &s.theme;
    let shown: Vec<&Toast> = s.toasts.toasts.iter().take(MAX_VISIBLE).collect();
    if shown.is_empty() {
        return;
    }
    let fanned = s.toasts.fanned;
    let h = if fanned { shown.len() as f32 * (CARD_H + GAP) - GAP } else { CARD_H + 14.0 };
    let mut cards = el()
        .key("toast-stack")
        .anchored("chat-header".to_string(), Side::Bottom, Align::End, 8.0)
        .w(WIDTH)
        .h(h)
        .on_hover_change(|s: &mut State, on: bool, _tx: &mut rune::Tx| {
            let now = s.now;
            s.toasts.hold(on, now)
        });
    // Back to front, so the newest paints last (on top).
    for (slot, toast) in shown.iter().enumerate().rev() {
        cards = cards.child(card(t, toast, slot, fanned));
    }
    layer.push(cards);
    if s.toasts.hidden() > 0 {
        layer.push(
            col()
                .key("toast-more")
                .anchored("toast-stack".to_string(), Side::Bottom, Align::End, 4.0)
                .child(text(format!("+{} more", s.toasts.hidden())).font(theme::label()).color(t.muted)),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_repeat_merges_into_one_card_in_front() {
        let mut s = Stack::default();
        s.push("chat-1", "Fix a queue finished", Kind::Ok, 0.0);
        s.push("chat-2", "Other finished", Kind::Ok, 1.0);
        s.push("chat-1", "Fix a queue finished", Kind::Ok, 2.0);
        assert_eq!(s.toasts.len(), 2);
        assert_eq!(s.toasts[0].key, "chat-1");
        assert_eq!(s.toasts[0].count, 2);
    }

    #[test]
    fn deadlines_hold_while_fanned_and_restart_on_release() {
        let mut s = Stack::default();
        s.push("a", "A", Kind::Plain, 0.0);
        s.hold(true, 1.0);
        assert!(!s.sweep(100.0), "held cards never expire");
        s.hold(false, 10.0);
        assert!(!s.sweep(12.0));
        assert!(s.sweep(10.0 + LIFE + 0.1));
        assert!(s.toasts.is_empty());
    }

    #[test]
    fn only_three_are_drawn_the_rest_are_counted() {
        let mut s = Stack::default();
        for i in 0..5 {
            s.push(&format!("k{i}"), "x", Kind::Plain, 0.0);
        }
        assert_eq!(s.hidden(), 2);
    }
}
