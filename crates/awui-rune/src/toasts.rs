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

use std::collections::HashMap;
use std::sync::Arc;

use awui_view::toast_stack::{self as model, ToastInput, ToastKind};
use rune::{Align, Anim, Drag, El, Phase, Side, Transition, el, row, text};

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

/// What an arrival's card says about its chat (`notice-name.ts`): a unique title stands alone; a
/// shared title carries the project and age which distinguish it, before the verb. With no overview
/// (tests, an invented listing) the plain title and verb stand, as they did before.
fn notice_for(row: &Row, overview: Option<&awui_view::session_groups::SessionsOverview>, verb: &str) -> String {
    let Some(overview) = overview else {
        let title = if row.title.is_empty() { "A chat".to_string() } else { row.title.clone() };
        return format!("{title} {verb}");
    };
    let Some(session) = overview.sessions.iter().find(|s| s.id == row.id) else {
        let title = if row.title.is_empty() { "A chat".to_string() } else { row.title.clone() };
        return format!("{title} {verb}");
    };
    let day = session
        .updated_at
        .as_deref()
        .and_then(|at| at.get(..10))
        .map(|d| {
            const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
            let mut p = d.split('-');
            let m = p.nth(1).and_then(|m| m.parse::<usize>().ok()).unwrap_or(1);
            format!("{} {}", MONTHS[(m - 1).clamp(0, 11)], d.rsplit('-').next().unwrap_or(d))
        })
        .unwrap_or_default();
    awui_view::notice_name::notice_text(session, verb, &overview.sessions, &overview.workspaces, crate::wall_ms(), &day)
}

/// Feed one listing refresh: every background row whose state changed into a need or a finish becomes
/// a session-keyed toast. `open_chat` is the currently opened live chat (already painted on screen).
pub fn apply_arrivals(stack: &mut Stack, before: &[Row], rows: &[Row], open_chat: Option<&str>, now: f64, overview: Option<&awui_view::session_groups::SessionsOverview>) {
    if before.is_empty() {
        // The first listing establishes a baseline: everything in it is old, not an arrival.
        return;
    }
    let previous_states: std::collections::HashMap<&str, RowState> = before.iter().map(|row| (row.id.as_str(), row.state)).collect();
    for row in rows {
        if row.id.is_empty() {
            continue;
        }
        let focused = row.live_chat.as_deref().is_some() && row.live_chat.as_deref() == open_chat;
        if focused {
            continue;
        }
        let previous = previous_states.get(row.id.as_str()).copied();
        let Some(arrival) = row_arrival(previous, row.state) else { continue };
        let (verb, kind) = match arrival {
            Arrival::Asking => ("needs you", Kind::Warn),
            Arrival::Finished => ("finished", Kind::Ok),
        };
        let text = notice_for(row, overview, verb);
        stack.push_session(&row.id, &text, kind, now);
    }
}

/// How many cards are drawn; the rest are only counted.
const CARD_H: f32 = 44.0;
const GAP: f32 = 6.0;
const WIDTH: f32 = 360.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Ok,
    Warn,
    Danger,
    /// A mark change's undo card (`showToast` in App.tsx): the web's 8 s life.
    Undo,
    Plain,
}

impl Kind {
    fn model(self) -> Option<ToastKind> {
        match self {
            Kind::Ok => Some(ToastKind::Ok),
            Kind::Warn => Some(ToastKind::Warn),
            Kind::Danger => Some(ToastKind::Danger),
            Kind::Undo => Some(ToastKind::Undo),
            Kind::Plain => None,
        }
    }

    /// How long a notice of this kind stays, in ms: the web's lives ("finished" 8 s, "needs you" 12 s).
    fn life_ms(self) -> f64 {
        if self == Kind::Warn { 12_000.0 } else { 8_000.0 }
    }
}

/// An action's callback (`Toast.action.run`): kept beside the serializable stack, keyed by the
/// toast's id, and taken out when it runs or the card goes.
pub type Action = Arc<dyn Fn(&mut State) + Send + Sync>;

pub type Toast = model::Toast;

#[derive(Clone, Default)]
pub struct Stack {
    pub toasts: Vec<Toast>,
    /// The pointer is on the stack: it is fanned out and its timers hold.
    pub fanned: bool,
    /// The "+N" button pinned the stack open (the touch way to fan it, as the web's): fanned
    /// and holding even with no pointer on it, until pressed again or the stack empties.
    pub pinned: bool,
    /// Whether the timers are currently held (pointer or pin), so hold/release run once.
    held: bool,
    /// Action callbacks by toast id; the model carries only the label across its boundary.
    actions: HashMap<String, Action>,
    pub motion: crate::gesture_motion::Motion,
    returning: Option<String>,
    /// The card being swiped sideways and its signed displacement in points.
    pub swipe: Option<(String, f32)>,
    /// A dismissed card keeps its last horizontal displacement for its outgoing sink.
    swiped_leaving: HashMap<String, f32>,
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
        self.toasts = model::push_toast(&self.toasts, &input, ms(now), self.held, &mut self.counter);
    }

    /// Say how something stands now (the zoom): a later word under the same key replaces this one, uncounted.
    pub fn say(&mut self, key: &str, text: &str, now: f64) {
        self.push(key, text, Kind::Plain, now);
        if let Some(front) = self.toasts.first_mut() { front.count = 1.0; }
    }

    /// Add a notice carrying an action button ("Undo" for a mark change): the label crosses into
    /// the model, the callback stays here beside it, keyed by the card's id.
    pub fn push_with_action(&mut self, key: &str, text: &str, label: &str, now: f64, action: impl Fn(&mut State) + Send + Sync + 'static) {
        let input = ToastInput {
            key: key.to_string(),
            text: text.to_string(),
            session_id: None,
            action: Some(model::ToastAction { label: label.to_string() }),
            ms: Kind::Undo.life_ms(),
            kind: Some(ToastKind::Undo),
        };
        self.toasts = model::push_toast(&self.toasts, &input, ms(now), self.held, &mut self.counter);
        if let Some(front) = self.toasts.first() {
            self.actions.insert(front.id.clone(), Arc::new(action));
        }
    }

    /// Take a card's action callback out (to run it without borrowing the stack), if it has one.
    pub fn take_action(&mut self, id: &str) -> Option<Action> {
        self.actions.remove(id)
    }

    /// The front card carrying an action, for Ctrl+Z (the web's `undoToast`): the newest undo wins.
    pub fn undo_front_id(&self) -> Option<String> {
        self.toasts.iter().find(|t| t.action.is_some() && t.leaving.is_none()).map(|t| t.id.clone())
    }

    /// A background chat's arrival keeps its session id, so a press opens that chat instead of a new tab:
    /// the merge key is the stable session id, not its changeable title (`toast-stack.ts` merges on it).
    pub fn push_session(&mut self, session_id: &str, text: &str, kind: Kind, now: f64) {
        let input = ToastInput { key: session_id.to_string(), text: text.to_string(), session_id: Some(session_id.to_string()), action: None, ms: kind.life_ms(), kind: kind.model() };
        self.toasts = model::push_toast(&self.toasts, &input, ms(now), self.held, &mut self.counter);
    }

    fn finish_swipe(&mut self, id: &str, dx: f32, dy: f32, cancelled: bool, now: f64, velocity: f32) {
        // Rune measures the current pointer's speed in points/s (0.4px/ms = 400pt/s).
        // Distance and vertical/horizontal dominance are the model's decision; no intent is faked.
        let flick = dx.abs() > dy.abs() && velocity.abs() > 400.0 && dx * velocity > 0.0;
        if !cancelled && (model::toast_swipe(dx as f64, dy as f64) || flick) {
            self.swipe = Some((id.to_string(), dx));
            self.dismiss(id, now);
            self.motion = Default::default();
        } else {
            self.returning = Some(id.to_string());
        }
        self.swipe = None;
    }

    /// Dismiss one: it sinks from its slot and the cards behind move up into its place.
    pub fn dismiss(&mut self, id: &str, now: f64) {
        // Once the pointer has gone, the outgoing card must still start at the swiped x, not spring back first.
        if !self.toasts.iter().any(|toast| toast.id == id && toast.leaving.is_some()) {
            let dx = self.swipe_dx(id);
            if dx != 0.0 {
                self.swiped_leaving.insert(id.to_string(), dx);
            }
        }
        if self.returning.as_deref() == Some(id) {
            self.returning = None;
            self.motion = Default::default();
        }
        self.toasts = model::dismiss_toast(&self.toasts, id, ms(now));
    }

    /// The stack stands fanned (and its timers hold) while the pointer is on it or the "+N"
    /// button has pinned it open (`ToastStack.tsx`'s `open`).
    pub fn is_open(&self) -> bool {
        self.fanned || self.pinned
    }

    /// Hold or release the timers as the pointer enters or leaves; a released card resumes with the time it had left.
    pub fn hold(&mut self, held: bool, now: f64) {
        self.fanned = held;
        self.refresh_hold(now);
    }

    /// Pin or unpin the fan from the "+N" button; the timers hold while it stands.
    pub fn set_pinned(&mut self, pinned: bool, now: f64) {
        self.pinned = pinned;
        self.refresh_hold(now);
    }

    fn refresh_hold(&mut self, now: f64) {
        let held = self.is_open();
        if held == self.held {
            return;
        }
        self.held = held;
        self.toasts = if held { model::hold_toasts(&self.toasts, ms(now)) } else { model::release_toasts(&self.toasts, ms(now)) };
    }

    /// Drop what has expired or finished sinking; true when something went (the screen must redraw).
    pub fn sweep(&mut self, now: f64) -> bool {
        let before = self.toasts.len();
        self.toasts = model::sweep_toasts(&self.toasts, ms(now));
        if self.toasts.is_empty() {
            self.pinned = false;
            self.fanned = false;
            self.held = false;
        }
        self.actions.retain(|id, _| self.toasts.iter().any(|t| &t.id == id));
        self.swiped_leaving.retain(|id, _| self.toasts.iter().any(|t| &t.id == id));
        before != self.toasts.len()
    }

    /// How far the card `id` is swiped sideways right now (0 when it is not the one being dragged).
    pub fn swipe_dx(&self, id: &str) -> f32 {
        match &self.swipe {
            Some((swiped, dx)) if swiped == id => *dx,
            _ if self.returning.as_deref() == Some(id) => self.motion.position(),
            _ => self.swiped_leaving.get(id).copied().unwrap_or(0.0),
        }
    }

    /// The next moment a deadline falls (app clock), for the frame loop to wake at.
    pub fn next_deadline(&self) -> Option<f64> {
        model::next_deadline(&self.toasts).map(|d| d / 1000.0)
    }

#[cfg(test)]
    pub fn hidden(&self) -> usize {
        model::layout_toasts(&self.toasts).hidden
    }
}

/// Run the standing Undo toast, if one stands (Mod+Z, the web's `undo` shortcut): its callback
/// runs, its card sinks, and the key is consumed. Shared by the global key handler and the
/// composer's, where a focused editor would otherwise take Ctrl+Z as a text undo.
pub fn run_front_undo(s: &mut State) -> bool {
    let Some(id) = s.toasts.undo_front_id() else { return false };
    if let Some(run) = s.toasts.take_action(&id) {
        run(s);
    }
    let now = s.now;
    s.toasts.dismiss(&id, now);
    true
}

fn rule(t: &Theme, kind: Option<ToastKind>) -> rune::Color {
    match kind {
        Some(ToastKind::Ok) => t.ok,
        Some(ToastKind::Warn) => t.warn,
        Some(ToastKind::Danger) => t.danger,
        Some(ToastKind::Undo) | None => t.muted,
    }
}

/// One card's sideways swipe (`ToastCard`'s touch drag): the card follows the pointer while
/// it travels mostly sideways, and letting go past the web's threshold dismisses it, else it
/// springs back. Rune's drag carries no pointer kind, so a deliberate mouse drag swipes too
/// (the web reserves this for touch, where there is no hover to fan the stack either).
fn swipe_drag(id: String) -> impl Fn(&mut State, &mut Drag, &mut rune::Tx) + 'static {
    move |s: &mut State, d: &mut Drag, tx: &mut rune::Tx| match d.phase {
        Phase::Down => {
            if s.toasts.returning.take().as_ref() != Some(&id) { s.toasts.motion = Default::default(); }
            s.toasts.motion.start(d.time());
            s.toasts.swipe = Some((id.clone(), s.toasts.motion.position()));
        }
        Phase::Move => {
            if d.dx.abs() > d.dy.abs() {
                s.toasts.motion.sample(d.time(), d.dx);
                s.toasts.swipe = Some((id.clone(), s.toasts.motion.position()));
            }
            tx.animated();
        }
        Phase::Up => {
            if !d.cancelled() && d.dx.abs() > d.dy.abs() { s.toasts.motion.sample(d.time(), d.dx); }
            let dx = s.toasts.motion.position();
            let v = s.toasts.motion.release(d.time(), d.cancelled(), s.reduced_motion());
            s.toasts.finish_swipe(&id, dx, d.dy, d.cancelled(), s.now, v);
            tx.animated();
        }
    }
}

fn card(t: &Theme, toast: &Toast, slot: usize, fanned: bool, sigma: f32, dx: f32, width: f32) -> El {
    let s = slot as f32;
    let (y, scale, mut opacity) = if fanned { (s * (CARD_H + GAP), 1.0, 1.0) } else { (s * 7.0, 1.0 - s * 0.05, 1.0 - s * 0.35) };
    // A dismissed card sinks 10 px from its slot and fades (toasts.css's `[data-leaving]`) on the card's own
    // transition: leaving is never sprung, so the sink and the fade both run `--dur-enter` eased out, gone by the web's 180 ms
    // `LEAVE_MS`; the live cards behind it glide up into the gap.
    let leaving = toast.leaving.is_some();
    let y = if leaving { y + 10.0 } else { y };
    if leaving {
        opacity = 0.0;
    }
    let id = toast.id.clone();
    let c = row()
        .key(format!("toast-{id}"))
        .absolute(0.0, 0.0)
        .w(width)
        .h(CARD_H)
        .pl(14.0)
        .pr(6.0)
        .gap(10.0)
        .center_y()
        .radius(12.0)
        .fill(t.dock().alpha(0.92))
        // Glass like the composer's (the web's `--notice-face`), and gated the same way: no blur while the page moves.
        .backdrop_blur(sigma)
        .border(1.0, t.hairline())
        .shadow(4.0, 10.0, t.bg.alpha(0.35))
        .origin(0.5, 1.0)
        .offset(dx, y)
        .scale(scale)
        .opacity(opacity)
        // The drag and return already supply the horizontal position each frame.
        // Only a stack rearrangement needs the layout spring. A dismissal eases out.
        .offset_motion(if leaving { theme::ENTER.into() } else if dx != 0.0 { Anim::INSTANT } else { theme::SPRING_ANIM.into() })
        .scale_motion(theme::SPRING_ANIM)
        .opacity_motion(theme::ENTER)
        .transition(Transition::offset(0.0, -10.0).combined(Transition::opacity()))
        .transition_motion(theme::SPRING_ANIM, theme::LEAVE)
        // `toast-in` fades on the same `--spring` it rises on (the keyframe's opacity, clamped at 1), not the slower default.
        .transition_opacity_motion(theme::SPRING_ANIM, theme::LEAVE)
        // The 3 px rule in the card's meaning, full height at the card's left edge like the web's
        // `.toast::before` (inset 0 auto 0 0): its rounded ends ride the card's own corners, and
        // only the front card carries it — the ones behind are depth, not a louder notice.
        .child(el().key("rule").absolute(0.0, 0.0).w(3.0).h(CARD_H).radius(12.0).fill(if slot == 0 { rule(t, toast.kind) } else { rune::Color::TRANSPARENT }));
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
    // The repeat count hides while the card carries an action (ToastCard's rule): the button
    // is the card's one ask then.
    if toast.count > 1.0 && toast.action.is_none() {
        words = words.child(text(format!("×{}", toast.count)).font(theme::label()).color(t.muted));
    }
    // The action button ("Undo" with its Ctrl+Z hint, as the web draws it): runs the callback
    // behind the label, then sinks the card like any dismissal.
    let action_button = toast.action.as_ref().map(|action| {
        let aid = id.clone();
        row()
            .key(format!("toast-action-{id}"))
            .role("button")
            .label(format!("{} Ctrl+Z", action.label))
            .focusable(true)
            .h(28.0)
            .px(9.0)
            .gap(6.0)
            .radius(8.0)
            .center_y()
            .hover(t.hover())
            .on_press(move |s: &mut State| {
                if let Some(run) = s.toasts.take_action(&aid) {
                    run(s);
                }
                let now = s.now;
                s.toasts.dismiss(&aid, now);
            })
            .child(text(action.label.clone()).font(theme::label()).color(t.text))
            .child(text("Ctrl+Z").font(theme::label()).color(t.muted))
    });
    // Two drag handlers (the card and its open-session row) are made before the close button's
    // press closure takes the id.
    let outer_drag = swipe_drag(id.clone());
    let inner_drag = swipe_drag(id.clone());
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
    let mut body = words;
    if let Some(button) = action_button {
        body = body.child(button);
    }
    let body = body.child(close);
    let c = c.on_drag(outer_drag);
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
        .on_drag(inner_drag)
        .on_press(move |s: &mut State| {
            let now = s.now;
            s.toasts.dismiss(&dismiss_id, now);
            s.open_session_row(&dismiss_id);
        })
        .child(body);
    c.child(click)
}

/// The stack, pushed onto the overlay layer and hung off the chat pane's right edge, 12 px inside
/// it, below the header. The pane is the column the header spans (the rail beside it is not the
/// chat's), and the stack never widens past it minus that inset on both sides: at phone widths a
/// fixed 360 px card spanned past the pane over the rail.
pub fn stack(s: &State, layer: &mut Vec<El>) {
    let t = &s.theme;
    let layout = model::layout_toasts(&s.toasts.toasts);
    if layout.cards.is_empty() {
        return;
    }
    // Measured placement (the jump button's idiom): the anchored gap is spacing from the anchor,
    // not an inset, so the stack is put at the pane's right edge minus 12 px by hand; the anchored
    // form only stands in until the first layout has measured the pane.
    let pane = rune::memo::layout_with("centre", |r| (r[0], r[2]));
    let top = rune::memo::layout_with("chat-header", |r| r[1] + r[3]);
    // A phone keeps the centred stack docked above the composer (`toasts.css` at 819 px and under),
    // where a right-hand column would sit over the chat's own text; wider, it hangs off the pane's
    // right edge below the header, left of the context rail beside it.
    let root_w = rune::memo::layout_with("root", |r| r[2]).unwrap_or(1280.0);
    let phone = root_w < 820.0;
    // At phone widths the stack takes the composer card's own edges, so the two columns line up.
    let composer = if phone { rune::memo::layout_with("composer-card", |r| (r[0], r[2])) } else { None };
    let width = match (pane, composer) {
        (Some((_, pw)), Some((_, cw))) if phone => cw.min((pw - 16.0).max(0.0)),
        (Some((_, pw)), None) if phone => 420.0f32.min((pw - 32.0).max(0.0)),
        (Some((_, pw)), _) => WIDTH.min((pw - 24.0).max(0.0)),
        (None, _) => WIDTH,
    };
    let fanned = s.toasts.is_open();
    let sigma = s.blur_sigma();
    let live = layout.cards.iter().filter(|c| c.toast.leaving.is_none()).count().max(1);
    let h = if fanned { live as f32 * (CARD_H + GAP) - GAP } else { CARD_H + 14.0 };
    let mut cards = el().key("toast-stack");
    cards = match (pane, top) {
        (Some((px, pw)), _) if phone => {
            let dock_top = rune::memo::layout_with("dock", |r| r[1]).unwrap_or(0.0);
            let x = composer.map(|(cx, _)| cx).unwrap_or(px + ((pw - width) / 2.0).max(16.0));
            cards.absolute(x, (dock_top - 8.0 - h).max(8.0))
        }
        (Some((px, pw)), Some(top)) => cards.absolute((px + pw - 12.0 - width).max(px + 12.0), top + 8.0),
        _ => cards.anchored("chat-header".to_string(), Side::Bottom, Align::End, 8.0),
    };
    let mut cards = cards.w(width)
        .h(h)
        // The stack has no motion of its own (`.toast-stack`): mounted with the first notice, it must not fade in over the
        // card's own `toast-in`, which only plays when the card is the outermost node to arrive.
        .transition(Transition::none())
        .on_hover_change(|s: &mut State, on: bool, _tx: &mut rune::Tx| {
            let now = s.now;
            s.toasts.hold(on, now)
        });
    // Back to front, so the newest paints last (on top); a sinking card paints under the live one in its slot.
    let mut order: Vec<&model::Card> = layout.cards.iter().collect();
    order.sort_by_key(|c| (std::cmp::Reverse(c.slot), c.toast.leaving.is_none()));
    for c in order {
        let dx = s.toasts.swipe_dx(&c.toast.id);
        cards = cards.child(card(t, &c.toast, c.slot, fanned, sigma, dx, width));
    }
    layer.push(cards);
    if layout.hidden > 0 {
        // The "+N" overflow is a button (the web's `.toast-more`): pressing it pins the stack
        // fanned open, which is the touch way to reach the cards behind the front one.
        let pinned = s.toasts.pinned;
        layer.push(
            row()
                .key("toast-more")
                .role("button")
                .label(format!("{} more notices", layout.hidden))
                .focusable(true)
                .expanded(pinned)
                .anchored("toast-stack".to_string(), Side::Bottom, Align::End, 4.0)
                .h(24.0)
                .px(8.0)
                .radius(12.0)
                .center_y()
                .fill(t.dock().alpha(0.92))
                .border(1.0, t.hairline())
                .hover(t.raised())
                .on_press(move |s: &mut State| {
                    let now = s.now;
                    let pinned = !s.toasts.pinned;
                    s.toasts.set_pinned(pinned, now);
                })
                .child(text(format!("+{}", layout.hidden)).font(theme::label()).color(t.muted)),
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
    fn a_swiped_card_keeps_its_horizontal_position_as_it_sinks() {
        let mut stack = Stack::default();
        stack.push("a", "A", Kind::Plain, 0.0);
        let id = stack.toasts[0].id.clone();
        stack.swipe = Some((id.clone(), -120.0));
        stack.finish_swipe(&id, -120.0, 0.0, false, 1.0, 0.0);
        assert!(stack.swipe.is_none());
        assert_eq!(stack.swipe_dx(&id), -120.0, "the outgoing card stays horizontally swiped while it sinks");
        assert!(stack.sweep(1.2));
        assert_eq!(stack.swipe_dx(&id), 0.0, "the displacement dies with the card");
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
        apply_arrivals(&mut stack, &[], &[listing("a", RowState::Done)], None, 0.0, None);
        assert!(stack.toasts.is_empty(), "the baseline is not an arrival");
        let before = vec![listing("a", RowState::Working), listing("b", RowState::Working)];
        apply_arrivals(&mut stack, &before, &[listing("a", RowState::Done), listing("b", RowState::Asking)], None, 1.0, None);
        assert_eq!(stack.toasts.len(), 2);
        assert_eq!(stack.toasts[0].key, "b");
        assert_eq!(stack.toasts[0].text, "Chat b needs you");
        assert_eq!(stack.toasts[1].text, "Chat a finished");
        assert_eq!(stack.toasts[0].session_id.as_deref(), Some("b"));
        // The same session asking again merges into its one card, not a second row for the same chat.
        apply_arrivals(&mut stack, &[listing("a", RowState::Done), listing("b", RowState::Working)], &[listing("a", RowState::Done), listing("b", RowState::Asking)], None, 2.0, None);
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
        apply_arrivals(&mut stack, &before, &next, Some("live-open"), 1.0, None);
        assert!(stack.toasts.iter().all(|t| t.key != "open"), "the open chat already draws its own waiting card");
        assert_eq!(stack.toasts.iter().find(|t| t.key == "bg").map(|t| t.text.as_str()), Some("Chat bg finished"));
    }

    #[test]
    fn an_action_stands_behind_its_label_until_taken() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let ran = Arc::new(AtomicBool::new(false));
        let flagged = ran.clone();
        let mut s = Stack::default();
        s.push_with_action("undo", "Pinned “Demo”", "Undo", 0.0, move |_state| flagged.store(true, Ordering::SeqCst));
        assert_eq!(s.toasts[0].action.as_ref().map(|a| a.label.as_str()), Some("Undo"));
        assert_eq!(s.toasts[0].kind, Some(ToastKind::Undo));
        assert!(s.undo_front_id().is_some());
        let run = s.take_action(&s.toasts[0].id.clone()).expect("the callback stands beside the card");
        let mut state = State::new();
        run(&mut state);
        assert!(ran.load(Ordering::SeqCst), "the taken callback runs");
        assert!(s.take_action("toast-1").is_none(), "a taken action does not run twice");
        assert!(s.sweep(100.0), "the expired card goes");
        assert!(s.actions.is_empty(), "no callback outlives its card");
    }

    #[test]
    fn a_pinned_stack_holds_its_timers_until_unpinned() {
        let mut s = Stack::default();
        s.push("a", "A", Kind::Plain, 0.0);
        s.set_pinned(true, 1.0);
        assert!(s.is_open());
        assert!(!s.sweep(100.0), "pinned cards never expire");
        s.set_pinned(false, 100.0);
        assert!(!s.is_open());
        assert!(!s.sweep(106.9), "seven seconds were left when it was pinned");
        assert!(s.sweep(107.1));
        assert!(!s.pinned, "an emptied stack unpins itself, as the web's does");
    }

    #[test]
    fn a_shared_title_carries_its_project_before_the_verb() {
        use awui_view::session_groups::{ProjectSession, SessionsOverview};
        let session = |id: &str, ws: &str| ProjectSession { id: id.into(), harness_id: "fake".into(), title: "ask please".into(), workspace_id: ws.into(), ..Default::default() };
        let overview = SessionsOverview {
            workspaces: vec![serde_json::from_value(serde_json::json!({"id":"ws-demo","path":"/tmp/demo","name":"demo"})).unwrap()],
            sessions: vec![session("a", "ws-demo"), session("b", "ws-other")],
            ..Default::default()
        };
        let mut stack = Stack::default();
        stack.push_session("seed", "old", Kind::Plain, 0.0);
        apply_arrivals(
            &mut stack,
            &[listing("a", RowState::Working)],
            &[listing("a", RowState::Asking)],
            None,
            1.0,
            Some(&overview),
        );
        let said = stack.toasts.iter().find(|t| t.key == "a").expect("the arrival toasts");
        assert_eq!(said.text, "“ask please” · demo — needs you", "the shared title is disambiguated by project, as notice-name.ts words it");
    }

    #[test]
    fn unchanged_rows_and_new_rows_say_nothing() {
        let before = vec![listing("a", RowState::Idle)];
        let mut stack = Stack::default();
        stack.push_session("seed", "old", Kind::Plain, 0.0);
        apply_arrivals(&mut stack, &before, &[listing("a", RowState::Idle), listing("brand-new", RowState::Asking)], None, 1.0, None);
        assert!(stack.toasts.iter().all(|t| t.key == "seed"), "no history is rewritten into arrivals");
    }
}
