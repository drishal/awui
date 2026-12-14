//! The notice stack, as `toasts.css` draws it: background notices ("finished", "needs you", an undo)
//! as cards behind one another, newest in front. A card behind hangs 7 px lower, is 5 % smaller toward its
//! bottom edge and 35 % dimmer per slot; the stack fans out into a list while the pointer is on it. Only
//! offset, scale and opacity change, so nothing is laid out again; every card has the same height.
//!
//! The data side is `awui_view::toast_stack`, the web's `toast-stack.ts` ported: the cap of three drawn plus "+N", a
//! repeat of one key merging into one card, deadlines that freeze while the stack is held and resume with the time they
//! had left, and a dismissed card sinking in its own slot for 180 ms while the ones behind move up. `Stack` only adapts
//! it to the app clock (seconds) and Rune's kinds; `stack` draws it, on the spring for arriving and fanning, quick and
//! unsprung for leaving.

use awui_view::toast_stack::{self as model, ToastInput, ToastKind};
use rune::{Align, El, Side, Transition, col, el, row, text};

use crate::feed::{Row, RowState};
use crate::icons;
use crate::theme::{self, Theme};
use crate::ui::icon_button;
use crate::State;

/// Why a listing refresh put a card in the dock: the background chat asked, or it settled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arrival { Asking, Finished }

/// The arrival rule for one refreshed row, matched across listings by session id (`desktop::alerts`'s
/// own rule, now shared with the dock): a new ask while it was not asking, or a working chat that
/// settled. A chat already on screen never toasts — its waiting card and running pillar say it live.
pub fn row_arrival(before: Option<RowState>, now: RowState) -> Option<Arrival> {
    match (before, now) {
        (Some(prev), RowState::Asking) if prev != RowState::Asking => Some(Arrival::Asking),
        (Some(RowState::Working), RowState::Done | RowState::Idle) => Some(Arrival::Finished),
        _ => None,
    }
}

/// Feed one listing refresh: every background row whose state changed into a need or a finish becomes
/// a session-keyed toast. `open_chat` is the currently opened live chat (already painted on screen).
pub fn apply_arrivals(stack: &mut Stack, before: &[Row], rows: &[Row], open_chat: Option<&str>, now: f64) {
    if before.is_empty() {
        // The first listing establishes a baseline: everything in it is old, not an arrival.
        return;
    }
    for row in rows {
        if row.id.is_empty() {
            continue;
        }
        let focused = row.live_chat.as_deref().is_some() && row.live_chat.as_deref() == open_chat;
        if focused {
            continue;
        }
        let previous = before.iter().find(|o| o.id == row.id).map(|o| o.state);
        let Some(arrival) = row_arrival(previous, row.state) else { continue };
        let title = if row.title.is_empty() { "A chat".to_string() } else { row.title.clone() };
        let (text, kind) = match arrival {
            Arrival::Asking => (format!("{title} needs you"), Kind::Warn),
            Arrival::Finished => (format!("{title} finished"), Kind::Ok),
        };
        stack.push_session(&row.id, &text, kind, now);
    }
}

/// How many cards are drawn; the rest are only counted.
pub const MAX_VISIBLE: usize = model::MAX_VISIBLE;
const CARD_H: f32 = 44.0;
const GAP: f32 = 6.0;
const WIDTH: f32 = 360.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Ok,
    Warn,
    Danger,
    Plain,
}

impl Kind {
    fn model(self) -> Option<ToastKind> {
        match self {
            Kind::Ok => Some(ToastKind::Ok),
            Kind::Warn => Some(ToastKind::Warn),
            Kind::Danger => Some(ToastKind::Danger),
            Kind::Plain => None,
        }
    }

    /// How long a notice of this kind stays, in ms: the web's lives ("finished" 8 s, "needs you" 12 s).
    fn life_ms(self) -> f64 {
        if self == Kind::Warn { 12_000.0 } else { 8_000.0 }
    }
}

pub type Toast = model::Toast;

#[derive(Clone, Debug, Default)]
pub struct Stack {
    pub toasts: Vec<Toast>,
    /// The pointer is on the stack: it is fanned out and its timers hold.
    pub fanned: bool,
    counter: u64,
}

/// The app clock is seconds; the model counts in ms like the web.
fn ms(now: f64) -> f64 {
    now * 1000.0
}

impl Stack {
    /// Add a notice in front. One with the same key merges into the card there: it moves to the front and counts up.
    pub fn push(&mut self, key: &str, text: &str, kind: Kind, now: f64) {
        let input = ToastInput { key: key.to_string(), text: text.to_string(), session_id: None, action: None, ms: kind.life_ms(), kind: kind.model() };
        self.toasts = model::push_toast(&self.toasts, &input, ms(now), self.fanned, &mut self.counter);
    }

    /// A background chat's arrival keeps its session id, so a press opens that chat instead of a new tab:
    /// the merge key is the stable session id, not its changeable title (`toast-stack.ts` merges on it).
    pub fn push_session(&mut self, session_id: &str, text: &str, kind: Kind, now: f64) {
        let input = ToastInput { key: session_id.to_string(), text: text.to_string(), session_id: Some(session_id.to_string()), action: None, ms: kind.life_ms(), kind: kind.model() };
        self.toasts = model::push_toast(&self.toasts, &input, ms(now), self.fanned, &mut self.counter);
    }

    /// Dismiss one: it sinks from its slot and the cards behind move up into its place.
    pub fn dismiss(&mut self, id: &str, now: f64) {
        self.toasts = model::dismiss_toast(&self.toasts, id, ms(now));
    }

    /// Hold or release the timers as the pointer enters or leaves; a released card resumes with the time it had left.
    pub fn hold(&mut self, held: bool, now: f64) {
        self.fanned = held;
        self.toasts = if held { model::hold_toasts(&self.toasts, ms(now)) } else { model::release_toasts(&self.toasts, ms(now)) };
    }

    /// Drop what has expired or finished sinking; true when something went (the screen must redraw).
    pub fn sweep(&mut self, now: f64) -> bool {
        let before = self.toasts.len();
        self.toasts = model::sweep_toasts(&self.toasts, ms(now));
        before != self.toasts.len()
    }

    /// The next moment a deadline falls (app clock), for the frame loop to wake at.
    pub fn next_deadline(&self) -> Option<f64> {
        model::next_deadline(&self.toasts).map(|d| d / 1000.0)
    }

    pub fn hidden(&self) -> usize {
        model::layout_toasts(&self.toasts).hidden
    }
}

fn rule(t: &Theme, kind: Option<ToastKind>) -> rune::Color {
    match kind {
        Some(ToastKind::Ok) => t.ok,
        Some(ToastKind::Warn) => t.warn,
        Some(ToastKind::Danger) => t.danger,
        Some(ToastKind::Undo) | None => t.muted,
    }
}

fn card(t: &Theme, toast: &Toast, slot: usize, fanned: bool, sigma: f32) -> El {
    let s = slot as f32;
    let (y, scale, mut opacity) = if fanned { (s * (CARD_H + GAP), 1.0, 1.0) } else { (s * 7.0, 1.0 - s * 0.05, 1.0 - s * 0.35) };
    // A dismissed card sinks 10 px from its slot and fades (toasts.css's `[data-leaving]`), quick and never sprung,
    // while the live cards behind it glide up into the gap.
    let leaving = toast.leaving.is_some();
    let y = if leaving { y + 10.0 } else { y };
    if leaving {
        opacity = 0.0;
    }
    let id = toast.id.clone();
    let c = row()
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
        // Glass like the composer's (the web's `--notice-face`), and gated the same way: no blur while the page moves.
        .backdrop_blur(sigma)
        .border(1.0, t.hairline())
        .shadow(4.0, 10.0, t.bg.alpha(0.35))
        .origin(0.5, 1.0)
        .offset(0.0, y)
        .scale(scale)
        .opacity(opacity)
        .offset_motion(if leaving { theme::LEAVE } else { theme::SPRING_ANIM })
        .scale_motion(theme::SPRING_ANIM)
        .opacity_motion(if leaving { theme::LEAVE } else { theme::ENTER })
        .transition(Transition::offset(0.0, -10.0).combined(Transition::opacity()))
        .transition_motion(theme::SPRING_ANIM, theme::LEAVE)
        // The 3 px rule in the card's meaning, on the front card only: the ones behind are depth, not a louder notice.
        .child(el().key("rule").absolute(0.0, 10.0).w(3.0).h(CARD_H - 20.0).radius(1.5).fill(if slot == 0 { rule(t, toast.kind) } else { rune::Color::TRANSPARENT }));
    // A card behind is the stack's depth, not a second notice to read: in the browser the front card's glass blurs it,
    // here its words fade out under the front card and come back as the stack fans out.
    let mut words = row()
        .key("words")
        .grow(1.0)
        .min_w(0.0)
        .gap(10.0)
        .center_y()
        .opacity(if slot == 0 || fanned { 1.0 } else { 0.0 })
        .opacity_motion(theme::ENTER)
        .child(text(toast.text.clone()).font(theme::small()).color(t.text).truncate().grow(1.0));
    if toast.count > 1.0 {
        words = words.child(text(format!("×{}", toast.count)).font(theme::label()).color(t.muted));
    }
    let close = icon_button(format!("toast-close-{id}"), icons::X, "Dismiss", t.muted, t);
    let close = if leaving {
        close
    } else {
        close.on_press(move |s: &mut State| {
            let now = s.now;
            s.toasts.dismiss(&id, now)
        })
    };
    // A background row's toast opens its own session: no second writer and no new tab for a chat that is
    // already live (its sidebar row already knows how to open it, and one Session stays the writer).
    let body = words.child(close);
    let Some(open_session) = toast.session_id.clone() else { return c.child(body) };
    let dismiss_id = open_session.clone();
    let click = row()
        .key(format!("toast-open-{open_session}"))
        .role("button")
        .label(format!("Open {}", toast.text))
        .focusable(true)
        .grow(1.0)
        .min_w(0.0)
        .h(CARD_H)
        .center_y()
        .on_press(move |s: &mut State| {
            let now = s.now;
            s.toasts.dismiss(&dismiss_id, now);
            s.open_session_row(&dismiss_id);
        })
        .child(body);
    c.child(click)
}

/// The stack, pushed onto the overlay layer and hung off the right edge below the header.
pub fn stack(s: &State, layer: &mut Vec<El>) {
    let t = &s.theme;
    let layout = model::layout_toasts(&s.toasts.toasts);
    if layout.cards.is_empty() {
        return;
    }
    let fanned = s.toasts.fanned;
    let sigma = s.blur_sigma();
    let live = layout.cards.iter().filter(|c| c.toast.leaving.is_none()).count().max(1);
    let h = if fanned { live as f32 * (CARD_H + GAP) - GAP } else { CARD_H + 14.0 };
    let mut cards = el()
        .key("toast-stack")
        .anchored("chat-header".to_string(), Side::Bottom, Align::End, 8.0)
        .w(WIDTH)
        .h(h)
        .on_hover_change(|s: &mut State, on: bool, _tx: &mut rune::Tx| {
            let now = s.now;
            s.toasts.hold(on, now)
        });
    // Back to front, so the newest paints last (on top); a sinking card paints under the live one in its slot.
    let mut order: Vec<&model::Card> = layout.cards.iter().collect();
    order.sort_by_key(|c| (std::cmp::Reverse(c.slot), c.toast.leaving.is_none()));
    for c in order {
        cards = cards.child(card(t, &c.toast, c.slot, fanned, sigma));
    }
    layer.push(cards);
    if layout.hidden > 0 {
        layer.push(
            col()
                .key("toast-more")
                .anchored("toast-stack".to_string(), Side::Bottom, Align::End, 4.0)
                .child(text(format!("+{} more", layout.hidden)).font(theme::label()).color(t.muted)),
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
        assert_eq!(s.toasts[0].count, 2.0);
    }

    #[test]
    fn a_held_card_resumes_with_the_time_it_had_left() {
        let mut s = Stack::default();
        s.push("a", "A", Kind::Plain, 0.0);
        s.hold(true, 6.0);
        assert!(!s.sweep(100.0), "held cards never expire");
        s.hold(false, 100.0);
        assert!(!s.sweep(101.9), "two seconds were left when it was held");
        assert!(s.sweep(102.1));
        assert!(s.toasts.is_empty());
    }

    #[test]
    fn a_dismissed_card_sinks_before_it_goes() {
        let mut s = Stack::default();
        s.push("a", "A", Kind::Ok, 0.0);
        let id = s.toasts[0].id.clone();
        s.dismiss(&id, 1.0);
        assert!(s.toasts[0].leaving.is_some());
        assert!(!s.sweep(1.1));
        assert!(s.sweep(1.2));
    }

    #[test]
    fn only_three_are_drawn_the_rest_are_counted() {
        let mut s = Stack::default();
        for i in 0..5 {
            s.push(&format!("k{i}"), "x", Kind::Plain, 0.0);
        }
        assert_eq!(s.hidden(), 2);
    }

    fn listing(id: &str, state: RowState) -> Row {
        Row { title: format!("Chat {id}"), subtitle: String::new(), time: String::new(), state, harness: "pi".into(), id: id.into(), live_chat: None, workspace: String::new(), harness_id: "pi".into(), handover: false, computer: None, detail: None }
    }

    #[test]
    fn a_first_listing_never_toasts_and_a_repeat_merges_on_the_session() {
        let mut stack = Stack::default();
        apply_arrivals(&mut stack, &[], &[listing("a", RowState::Done)], None, 0.0);
        assert!(stack.toasts.is_empty(), "the baseline is not an arrival");
        let before = vec![listing("a", RowState::Working), listing("b", RowState::Working)];
        apply_arrivals(&mut stack, &before, &[listing("a", RowState::Done), listing("b", RowState::Asking)], None, 1.0);
        assert_eq!(stack.toasts.len(), 2);
        assert_eq!(stack.toasts[0].key, "b");
        assert_eq!(stack.toasts[0].text, "Chat b needs you");
        assert_eq!(stack.toasts[1].text, "Chat a finished");
        assert_eq!(stack.toasts[0].session_id.as_deref(), Some("b"));
        // The same session asking again merges into its one card, not a second row for the same chat.
        apply_arrivals(&mut stack, &[listing("a", RowState::Done), listing("b", RowState::Working)], &[listing("a", RowState::Done), listing("b", RowState::Asking)], None, 2.0);
        let b = stack.toasts.iter().filter(|t| t.key == "b").count();
        assert_eq!(b, 1);
        assert!(stack.toasts.iter().find(|t| t.key == "b").unwrap().count >= 2.0);
    }

    #[test]
    fn the_first_listing_after_the_baseline_only_reports_asked_or_finished_changes() {
        // A chat whose id was never in the listing is new history, not an arrival: matches desktop::alerts.
        assert!(row_arrival(None, RowState::Asking).is_none());
        assert_eq!(row_arrival(Some(RowState::Working), RowState::Done), Some(Arrival::Finished));
        assert_eq!(row_arrival(Some(RowState::Idle), RowState::Asking), Some(Arrival::Asking));
    }

    #[test]
    fn the_chat_on_screen_stays_quiet_even_against_the_os_notification_path() {
        let before = vec![listing("open", RowState::Working), listing("bg", RowState::Working)];
        let mut next = vec![listing("open", RowState::Asking), listing("bg", RowState::Done)];
        next[0].live_chat = Some("live-open".into());
        next[1].live_chat = Some("live-bg".into());
        let mut stack = Stack::default();
        // Seed the baseline so this refresh is a real transition, not the first listing.
        stack.push_session("seed", "old", Kind::Plain, 0.0);
        apply_arrivals(&mut stack, &before, &next, Some("live-open"), 1.0);
        assert!(stack.toasts.iter().all(|t| t.key != "open"), "the open chat already draws its own waiting card");
        assert_eq!(stack.toasts.iter().find(|t| t.key == "bg").map(|t| t.text.as_str()), Some("Chat bg finished"));
    }

    #[test]
    fn unchanged_rows_and_new_rows_say_nothing() {
        let before = vec![listing("a", RowState::Idle)];
        let mut stack = Stack::default();
        stack.push_session("seed", "old", Kind::Plain, 0.0);
        apply_arrivals(&mut stack, &before, &[listing("a", RowState::Idle), listing("brand-new", RowState::Asking)], None, 1.0);
        assert!(stack.toasts.iter().all(|t| t.key == "seed"), "no history is rewritten into arrivals");
    }
}
