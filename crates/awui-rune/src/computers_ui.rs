//! Settings → Computers (the linked-computers plan's G1 and G2): this computer's own card (its name, the four words that
//! name its key, where it can be reached and whether linking is on), then one card per linked computer, each a
//! `roles_ui.rs`-shaped card whose header carries a chevron, a round mark with a status dot inside it, the name over its
//! state line, the level chip and a ⋯ menu, and whose body unfurls into the permission editor.
//!
//! Nothing here waits for the Save bar: every change goes to the server at once through `awui_client`'s computer calls
//! (the device rows work the same way on the web), and each is reversible in the same place. With no server the window
//! draws `fixture::computers()` and applies the change to it locally, so every control still answers. The words and the
//! rules (state lines, when "Ask me first" shows, when a downgrade must ask) are `awui_view::computers`.

use std::collections::{HashMap, HashSet};

use awui_client::{Computer, ComputerCeiling, ComputerLevel, ComputerPatch, ComputersResponse, GrantPatch};
use awui_view::computers as words;
use rune::{Align, Color, El, GrowthSpec, LoopSpec, Side, TextEdit, TextStyle, Transition, col, el, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, TextInput};

use crate::State;
use crate::theme::{self, Theme};
use crate::ui::{icon, icon_button, icons};

/// The mark's circle and the status dot inside its bottom-right quadrant.
const MARK: f32 = 28.0;
const DOT: f32 = 8.0;
/// The dot's top-left: its centre sits 8 px out from the circle's centre on the diagonal, so the dot and its 2 px ring
/// end exactly at the circle's edge and never cross it.
const DOT_AT: f32 = MARK / 2.0 + 8.0 * std::f32::consts::FRAC_1_SQRT_2 - DOT / 2.0;
/// The level pills share one width, so the gliding face's offset is known without measuring (as `segmented` does).
const LEVEL_SLOT: f32 = 112.0;
const LEVEL_GAP: f32 = 6.0;

/// Which of a row's menus is open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Menu {
    Level,
    More,
}

/// What a worker sends back.
pub enum Msg {
    Loaded(Result<ComputersResponse, String>),
    Changed(Result<Computer, String>),
    Unlinked(String, Result<(), String>),
    SelfSaved(Result<(), String>),
    Pairing(Result<awui_client::PairingResponse, String>),
    Linked(Result<Computer, (String, String)>),
    Answered(u64, Result<Option<Computer>, String>),
    /// An ask-first approval answered here; `Ok` is the reloaded list.
    Approval(Result<ComputersResponse, String>),
}

/// Everything the section keeps: the server's answer, which card is unfurled, the open menu and the dialogs over it.
#[derive(Default)]
pub struct ComputersState {
    pub data: Option<ComputersResponse>,
    /// This computer's four words, worked out once from its fingerprint.
    pub words: Vec<String>,
    pub load_error: Option<String>,
    /// The last change the server refused, in its words.
    pub error: Option<String>,
    pub open: Option<String>,
    pub advanced: HashSet<String>,
    pub menu: Option<(String, Menu)>,
    /// When each computer arrived in this window, for the "just linked" wash.
    pub arrived: HashMap<String, f64>,
    pub unlink: Option<String>,
    /// A level change waiting on the downgrade question: the computer and the level asked for.
    pub downgrade: Option<(String, ComputerLevel)>,
    pub rename: Option<(String, TextEdit)>,
    /// The "Add a folder" field, open under one computer's folder list.
    pub folder: Option<(String, TextEdit)>,
    pub busy: bool,
    pub rx: Option<std::sync::mpsc::Receiver<Msg>>,
    pub pairing: crate::pairing_ui::Pairing,
}

/// How many of a computer's agents run here now. The server sends `runningTasks` once delegation reports it; absent is none.
pub fn running(computer: &Computer) -> usize {
    computer.extra.get("runningTasks").and_then(serde_json::Value::as_u64).unwrap_or(0) as usize
}

/// The four words for a fingerprint, as both computers compute them.
pub fn words_of(fingerprint: &str) -> Vec<String> {
    if fingerprint.is_empty() {
        return Vec::new();
    }
    awui_link::identity::sas_words(fingerprint).to_vec()
}

fn client(s: &State) -> Option<awui_client::Client> {
    s.session.as_ref().and_then(|session| session.file_client()).map(|(client, _)| client)
}

/// Read the list: from the server when there is one, else the sample the scenes draw.
pub fn load(s: &mut State) {
    let Some(client) = client(s) else {
        if s.computers.data.is_none() {
            set_data(s, crate::fixture::computers());
        }
        return;
    };
    let (tx, rx) = std::sync::mpsc::channel();
    s.computers.rx = Some(rx);
    std::thread::spawn(move || {
        let _ = tx.send(Msg::Loaded(client.computers().map_err(|e| e.to_string())));
    });
}

/// Take a full answer: rows that were not there before arrive with the wash.
pub fn set_data(s: &mut State, data: ComputersResponse) {
    let st = &mut s.computers;
    let known: HashSet<String> = st.data.as_ref().map(|d| d.computers.iter().map(|c| c.id.clone()).collect()).unwrap_or_default();
    if st.data.is_some() {
        let now = crate::wall_ms();
        for c in data.computers.iter().filter(|c| !known.contains(&c.id)) {
            st.arrived.insert(c.id.clone(), now);
        }
    }
    st.words = words_of(&data.this_computer.fingerprint);
    st.data = Some(data);
}

fn spawn(s: &mut State, work: impl FnOnce(awui_client::Client) -> Msg + Send + 'static) -> bool {
    let Some(client) = client(s) else { return false };
    let (tx, rx) = std::sync::mpsc::channel();
    s.computers.rx = Some(rx);
    s.computers.busy = true;
    std::thread::spawn(move || {
        let _ = tx.send(work(client));
    });
    true
}

/// Change one computer: on the server when there is one (its answer replaces the row), else on the sample.
fn patch(s: &mut State, id: &str, patch: ComputerPatch) {
    s.computers.error = None;
    let id_owned = id.to_string();
    let sent = patch.clone();
    if spawn(s, move |client| Msg::Changed(client.patch_computer(&id_owned, &sent).map_err(|e| e.to_string()))) {
        return;
    }
    if let Some(c) = s.computers.data.as_mut().and_then(|d| d.computers.iter_mut().find(|c| c.id == id)) {
        apply(c, &patch);
    }
}

/// A patch laid over a computer the way the server lays it, for the window with no server.
fn apply(c: &mut Computer, p: &ComputerPatch) {
    if let Some(name) = &p.nickname {
        c.nickname = (!name.trim().is_empty()).then(|| name.trim().to_string());
    }
    if let Some(paused) = p.paused {
        c.paused = paused;
    }
    if let Some(limit) = p.outbound_limit {
        c.outbound_limit = limit;
        c.outbound_grant.level = c.outbound_offer.map_or(ComputerLevel::NotAllowed, |offer| limit.filter(|l| words::level_index(*l) < words::level_index(offer)).unwrap_or(offer));
    }
    if let Some(g) = &p.grant {
        if let Some(level) = g.level {
            c.grant.level = level;
        }
        if let Some(folders) = &g.folders {
            c.grant.folders = folders.clone();
        }
        if let Some(harnesses) = &g.harnesses {
            c.grant.harnesses = harnesses.clone();
        }
        if g.ceiling.is_some() {
            c.grant.ceiling = g.ceiling;
        }
        if let Some(max) = g.max_tasks {
            c.grant.max_tasks = max;
        }
        if let Some(ask) = g.ask_first {
            c.grant.ask_first = ask;
        }
    }
}

fn grant(s: &mut State, id: &str, g: GrantPatch) {
    patch(s, id, ComputerPatch { grant: Some(g), ..ComputerPatch::default() });
}

fn find<'a>(s: &'a State, id: &str) -> Option<&'a Computer> {
    s.computers.data.as_ref()?.computers.iter().find(|c| c.id == id)
}

/// Pick a level: straight away, unless it would leave running agents above it, which asks first.
pub fn choose_level(s: &mut State, id: &str, level: ComputerLevel) {
    s.computers.menu = None;
    let Some(c) = find(s, id) else { return };
    if c.grant.level == level {
        return;
    }
    if words::downgrade_question(words::shown_name(c), c.grant.level, level, running(c)).is_some() {
        s.computers.downgrade = Some((id.to_string(), level));
        return;
    }
    grant(s, id, words::level_patch(level));
}

/// Answer an ask-first approval: the owner route for a string id (`ask-N`), then the list again.
/// With no server the sample drops the row at once, so the control still answers.
fn answer(s: &mut State, id: &str, approve: bool) {
    s.computers.error = None;
    let owned = id.to_string();
    let decision = owned.clone();
    if spawn(s, move |client| {
        let sent = if approve { client.approve_terminal_request(&decision) } else { client.decline_terminal_request(&decision) };
        let result = match sent {
            Ok(()) => client.computers().map_err(|e| e.to_string()),
            Err(error) => Err(error.to_string()),
        };
        Msg::Approval(result)
    }) {
        return;
    }
    if let Some(d) = s.computers.data.as_mut() {
        d.approvals.retain(|a| a.id != id);
    }
}

fn unlink(s: &mut State, id: &str) {
    s.computers.unlink = None;
    s.computers.menu = None;
    let owned = id.to_string();
    if spawn(s, move |client| {
        let result = client.unlink_computer(&owned).map_err(|e| e.to_string());
        Msg::Unlinked(owned, result)
    }) {
        return;
    }
    remove_row(s, id);
}

fn remove_row(s: &mut State, id: &str) {
    if let Some(d) = s.computers.data.as_mut() {
        d.computers.retain(|c| c.id != id);
    }
    if s.computers.open.as_deref() == Some(id) {
        s.computers.open = None;
    }
}

fn set_reachable(s: &mut State, index: usize) {
    let value = words::reachable_value(index).to_string();
    let patch = awui_client::SelfPatch { reachable_on: Some(value.clone()), ..Default::default() };
    if !spawn(s, move |client| Msg::SelfSaved(client.patch_computer_self(&patch).map(|_| ()).map_err(|e| e.to_string()))) {
        // No server: the sample takes the change at once.
    }
    if let Some(d) = s.computers.data.as_mut() {
        d.this_computer.reachable_on = Some(value);
    }
}

fn set_linking(s: &mut State, on: bool) {
    let patch = serde_json::json!({ "linkEnabled": on });
    spawn(s, move |client| Msg::SelfSaved(client.save_settings(&patch).map(|_| ()).map_err(|e| e.to_string())));
    if let Some(d) = s.computers.data.as_mut() {
        d.this_computer.enabled = on;
    }
}

fn fold(s: &mut State, msg: Msg) {
    match msg {
        Msg::Loaded(Ok(data)) => {
            set_data(s, data);
            s.computers.load_error = None;
        }
        Msg::Loaded(Err(e)) => s.computers.load_error = Some(e),
        Msg::Changed(Ok(c)) => {
            if let Some(row) = s.computers.data.as_mut().and_then(|d| d.computers.iter_mut().find(|r| r.id == c.id)) {
                *row = c;
            }
        }
        Msg::Changed(Err(e)) | Msg::SelfSaved(Err(e)) => s.computers.error = Some(e),
        Msg::SelfSaved(Ok(())) => {}
        Msg::Unlinked(id, Ok(())) => remove_row(s, &id),
        Msg::Unlinked(_, Err(e)) => s.computers.error = Some(e),
        Msg::Pairing(result) => crate::pairing_ui::on_code(s, result),
        Msg::Linked(result) => crate::pairing_ui::on_linked(s, result),
        Msg::Answered(id, result) => crate::pairing_ui::on_answered(s, id, result),
        Msg::Approval(result) => match result {
            Ok(data) => {
                set_data(s, data);
                s.computers.load_error = None;
            }
            Err(error) => s.computers.error = Some(error),
        },
    }
}

/// Fold a worker's answer in. Returns whether anything changed; asks to be woken while a wash or a countdown runs.
pub fn poll(s: &mut State, tx: &mut rune::Tx) -> bool {
    let mut changed = false;
    // The list's own calls and the pairing sheet's each have one channel, so a code being made never drops a save.
    for sheet in [false, true] {
        let slot = if sheet { &mut s.computers.pairing.rx } else { &mut s.computers.rx };
        let Some(rx) = slot else { continue };
        match rx.try_recv() {
            Ok(msg) => {
                *slot = None;
                if !sheet {
                    s.computers.busy = false;
                }
                changed = true;
                fold(s, msg);
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => tx.wake_after(std::time::Duration::from_millis(30)),
            Err(_) => *slot = None,
        }
    }
    // The wash fades frame by frame for its 1.2 s; Reduce Motion draws none, so nothing waits on it.
    let now = crate::wall_ms();
    if s.settings.open && !s.reduced && s.computers.arrived.values().any(|at| now - at < words::JUST_LINKED_MS) {
        tx.wake_after(std::time::Duration::from_millis(16));
        changed = true;
    }
    // The countdown moves once a second: a look between two seconds draws nothing new, and other motion brings one every frame.
    let pairing = &mut s.computers.pairing;
    if let Some(code) = pairing.code.as_ref().filter(|_| pairing.open) {
        let left = ((code.expires_at as f64 - now) / 1000.0).floor().max(0.0) as i64;
        changed |= pairing.left.replace(left) != Some(left);
        if left > 0 { crate::wake_again(tx, std::time::Duration::from_millis(500)); }
    }
    changed
}

fn heading(t: &Theme, words: &str) -> El {
    text(words.to_string()).font(TextStyle::new(14.0, 600.0).lh(20.0)).color(t.text)
}

fn hint(t: &Theme, words: &str) -> El {
    text(words.to_string()).font(TextStyle::new(12.5, 400.0).lh(17.0)).color(t.muted).wrap()
}

fn label(t: &Theme, words: &str) -> El {
    text(words.to_string()).font(TextStyle::new(13.0, 500.0).lh(18.0)).color(t.text)
}

/// Every card in this section insets its content by this much, so the linked computers line up with "This computer" above.
const CARD_PAD: f32 = 16.0;
/// The Advanced rows start under their heading's words: its chevron (14) and gap (6).
const FOLD_INDENT: f32 = 20.0;
/// How far the actions button reaches past the card's inset.
const MORE_HANG: f32 = 8.0;

/// The width a card's content has on a narrow sheet.
fn card_room() -> f32 {
    crate::settings_ui::narrow_pane_width() - CARD_PAD * 2.0
}

pub(crate) fn tone_color(t: &Theme, tone: words::DotTone) -> Color {
    match tone {
        words::DotTone::Online => t.ok,
        words::DotTone::Offline => t.muted,
        words::DotTone::Paused => t.warn,
        words::DotTone::Danger => t.danger,
    }
}

/// The round mark: the monitor glyph, and the status dot inside the circle's bottom-right quadrant. The dot is keyed by
/// its tone, so a change crossfades the old colour out and the new one in (`ENTER`); a busy computer's dot breathes a
/// ring out over the working clock, which Reduce Motion holds still.
pub(crate) fn mark(s: &State, key: &str, tone: Option<words::DotTone>, busy: bool) -> El {
    let t = &s.theme;
    let mut m = el().key(key.to_string()).size(MARK, MARK).radius(MARK / 2.0).fill(t.active()).center().child(icon("monitor", icons::MONITOR, 14.0, t.text_2));
    let Some(tone) = tone else { return m };
    let ink = tone_color(t, tone);
    if busy {
        let ring = el().key("ring").size(DOT, DOT).radius(DOT / 2.0).border(1.0, ink);
        let ring = if s.reduced { ring.opacity(0.5) } else { ring.looping(LoopSpec::scale(theme::PULSE_SECONDS, 0.0, 1.0, 1.8)) };
        let wrap = el().key("ring-wrap").absolute(DOT_AT, DOT_AT).size(DOT, DOT).child(ring);
        m = m.child(if s.reduced { wrap } else { wrap.looping(LoopSpec::opacity(theme::PULSE_SECONDS, 0.0, 0.5, 0.0)) });
    }
    m.child(
        el().key(format!("dot-{tone:?}"))
            .absolute(DOT_AT, DOT_AT)
            .size(DOT, DOT)
            .radius(DOT / 2.0)
            .fill(ink)
            // The ring is cut from the card's own face, so the dot reads apart from the glyph.
            .outline(2.0, 0.0, crate::context_ui::face(t))
            .transition(Transition::opacity())
            .transition_motion(theme::ENTER, theme::ENTER),
    )
}

/// A pill-shaped chip with its label and a chevron (`choice`'s 28 / 14 shape), the anchor of the level menu.
fn level_chip(t: &Theme, key: String, words: &str, open: bool, press: impl Fn(&mut State) + 'static) -> El {
    let chip = row()
        .key(key.clone())
        .role("button")
        .label(format!("Level: {words}"))
        .focusable(true)
        .expanded(open)
        .h(28.0)
        .pl(12.0)
        .pr(10.0)
        .gap(6.0)
        .radius(14.0)
        .center_y()
        .fill(if open { t.active() } else { t.hover() })
        .border(1.0, t.hairline())
        .hover(t.active())
        .motion(theme::SPRING)
        .press_scale(theme::PILL_PRESS)
        .press_motion(theme::PRESS_DOWN, theme::PRESS_UP)
        .on_press(press)
        .child(text(words.to_string()).font(theme::small()).color(t.text))
        .child(icon("chevron", icons::CHEVRON_DOWN, 12.0, t.muted));
    crate::ripple::on(chip, &key, 14.0, t.text, 0.14)
}

/// The danger-outline pill that takes the chip's place when a computer's identity changed.
fn danger_pill(t: &Theme, key: String, words: &str, press: impl Fn(&mut State) + 'static) -> El {
    let chip = row()
        .key(key.clone())
        .role("button")
        .label(words.to_string())
        .focusable(true)
        .h(28.0)
        .px(12.0)
        .radius(14.0)
        .center_y()
        .border(1.0, t.danger)
        .hover(t.danger.alpha(0.10))
        .press_scale(theme::PILL_PRESS)
        .press_motion(theme::PRESS_DOWN, theme::PRESS_UP)
        .on_press(press)
        .child(text(words.to_string()).font(theme::small()).color(t.danger));
    crate::ripple::on(chip, &key, 14.0, t.danger, 0.14)
}

/// The accent pill that opens the pairing sheet.
pub(crate) fn accent_pill(t: &Theme, key: &str, words: &str, glyph: Option<crate::icons::Glyph>, press: impl Fn(&mut State) + 'static) -> El {
    let mut p = row()
        .key(key.to_string())
        .role("button")
        .label(words.to_string())
        .focusable(true)
        .h(28.0)
        .px(12.0)
        .gap(6.0)
        .radius(14.0)
        .center_y()
        .fill(t.accent)
        .hover(t.accent_hover)
        .motion(theme::SPRING)
        .press_scale(theme::PILL_PRESS)
        .press_motion(theme::PRESS_DOWN, theme::PRESS_UP)
        .on_press(press);
    if let Some(g) = glyph {
        p = p.child(icon("glyph", g, 12.0, t.accent_fg));
    }
    let p = p.child(text(words.to_string()).font(theme::body_medium_13()).color(t.accent_fg));
    crate::ripple::on(p, key, 14.0, t.accent_fg, 0.20)
}

/// The level pills with one face that glides to the chosen pill on the spring (the settings rail's face, in a row).
/// `room` is the width they fill on a narrow sheet, two to a row.
pub(crate) fn level_pills(t: &Theme, key: &str, levels: &[ComputerLevel], chosen: ComputerLevel, editable: bool, room: f32, pick: impl Fn(&mut State, ComputerLevel) + Clone + 'static) -> El {
    let at = levels.iter().position(|l| *l == chosen);
    let pill_of = |i: usize, level: ComputerLevel, on: bool, width: f32| -> El {
        let name = words::level_pill(level);
        let item_key = format!("{key}-{i}");
        let mut pill = row()
            .key(item_key.clone())
            .role("radio")
            .label(name.to_string())
            .checked(on)
            .focusable(editable)
            .w(width)
            .h(28.0)
            .radius(14.0)
            .center()
            .border(1.0, if on { Color::TRANSPARENT } else { t.hairline() })
            .child(text(name.to_string()).font(theme::small()).color(if on { t.text } else { t.text_2 }).motion(theme::SPRING));
        if editable && !on {
            let pick = pick.clone();
            pill = pill.hover(t.hover()).on_press(move |s: &mut State| pick(s, level));
        }
        crate::ripple::surface(pill, &item_key, 14.0, t.text, 0.12, if editable { theme::PILL_PRESS } else { 1.0 })
    };
    if crate::ui::narrow() {
        // Two pills per row fit a phone's width; the chosen face lives in its own row.
        let columns = levels.len().min(2).max(1);
        let slot = ((room - LEVEL_GAP * (columns as f32 - 1.0)) / columns as f32).floor();
        let mut outer = col().key(key.to_string()).role("radiogroup").gap(LEVEL_GAP).w_full();
        for row_start in (0..levels.len()).step_by(columns) {
            let mut row_el = row().gap(LEVEL_GAP).h(28.0).w_full();
            if let Some(at) = at {
                if at >= row_start && at < row_start + columns {
                    row_el = row_el.child(
                        el().key(format!("{key}-face"))
                            .absolute(((at - row_start) as f32) * (slot + LEVEL_GAP), 0.0)
                            .w(slot)
                            .h(28.0)
                            .radius(14.0)
                            .fill(t.active())
                            .border(1.0, t.hairline_strong())
                            .motion(theme::SPRING),
                    );
                }
            }
            for (i, level) in levels.iter().copied().enumerate().skip(row_start).take(columns) {
                row_el = row_el.child(pill_of(i, level, at == Some(i), slot));
            }
            outer = outer.child(row_el);
        }
        return outer;
    }
    let mut group = row().key(key.to_string()).role("radiogroup").gap(LEVEL_GAP).center_y();
    if let Some(at) = at {
        group = group.child(
            el().key(format!("{key}-face"))
                .absolute(0.0, 0.0)
                .w(LEVEL_SLOT)
                .h(28.0)
                .radius(14.0)
                .fill(t.active())
                .border(1.0, t.hairline_strong())
                .offset(at as f32 * (LEVEL_SLOT + LEVEL_GAP), 0.0)
                .motion(theme::SPRING),
        );
    }
    for (i, level) in levels.iter().copied().enumerate() {
        group = group.child(pill_of(i, level, at == Some(i), LEVEL_SLOT));
    }
    group
}

/// "This computer": its name over its four words with where it is reached, then the linking switch.
fn this_computer(s: &State, data: &ComputersResponse) -> El {
    let t = &s.theme;
    let me = &data.this_computer;
    let words_line = if s.computers.words.is_empty() { "No key yet: turn on linking to make one".to_string() } else { words::words_line(&s.computers.words) };
    let reach = match words::reachable_index(me.reachable_on.as_deref()) {
        Some(i) => crate::settings_ui::segmented_fit(t, "reachable-pick", &words::REACHABLE, i, |s, i| set_reachable(s, i)),
        None => text(me.reachable_on.clone().unwrap_or_default()).font(theme::mono_small()).color(t.text_2),
    };
    let identity = if crate::ui::narrow() {
        col()
            .key("self-row")
            .w_full()
            .min_h(64.0)
            .px(16.0)
            .py(10.0)
            .gap(8.0)
            .child(
                col()
                    .w_full()
                    .min_w(0.0)
                    .gap(2.0)
                    .child(text(me.name.clone()).font(TextStyle::new(14.0, 500.0).lh(20.0)).color(t.text).truncate())
                    .child(text(words_line).font(theme::mono_small()).color(t.muted).truncate()),
            )
            .child(text("Reachable on").font(theme::small()).color(t.muted))
            .child(reach)
    } else {
        row()
            .key("self-row")
            .w_full()
            .min_h(64.0)
            .px(16.0)
            .py(10.0)
            .gap(12.0)
            .center_y()
            .child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(2.0)
                    .child(text(me.name.clone()).font(TextStyle::new(14.0, 500.0).lh(20.0)).color(t.text).truncate())
                    .child(text(words_line).font(theme::mono_small()).color(t.muted).truncate()),
            )
            .child(row().gap(10.0).center_y().child(text("Reachable on").font(theme::small()).color(t.muted)).child(reach))
    };
    let enabled = me.enabled;
    let linking = row()
        .key("linking-row")
        .w_full()
        .min_h(64.0)
        .px(16.0)
        .py(10.0)
        .gap(16.0)
        .center_y()
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(text("Linking").font(TextStyle::new(14.0, 500.0).lh(20.0)).color(t.text))
                .child(hint(t, if enabled { "Linked computers can find this one. Takes effect when the server restarts." } else { "Off: no computer can reach this one, and linked ones see it offline." })),
        )
        .child(crate::controls::switch(s, "switch-linking".into(), enabled, "Linking", move |s: &mut State| set_linking(s, !enabled)));
    crate::settings_ui::card(t, vec![col().key("self-card-top").w_full().child(identity).child(el().w_full().h(1.0).fill(t.hairline())), linking])
}

/// The permission editor under a row: the level, the folders it reaches, Ask me first at Full control, and Advanced.
fn editor(s: &State, c: &Computer) -> El {
    let t = &s.theme;
    let id = c.id.clone();
    let name = words::shown_name(c).to_string();
    let level = c.grant.level;
    let pick_id = id.clone();
    let mut body = col()
        .key(format!("computer-{id}-body"))
        .w_full()
        .px(CARD_PAD)
        .pb(CARD_PAD)
        .gap(12.0)
        .transition(Transition::opacity())
        .transition_motion(theme::SPRING_ANIM, theme::LEAVE)
        .child(
            col()
                .w_full()
                .gap(8.0)
                .child(label(t, &words::editor_title(&name)))
                .child(level_pills(t, &format!("computer-{id}-levels"), &words::LEVELS, level, true, card_room(), move |s, l| choose_level(s, &pick_id, l))),
        );
    if words::shows_folders(level) {
        let mut list = col().key(format!("computer-{id}-folders")).role("list").label(format!("Folders {name} reaches")).w_full().radius(10.0).border(1.0, t.hairline());
        let count = c.grant.folders.len();
        if count == 0 {
            list = list.child(row().w_full().min_h(36.0).px(12.0).center_y().child(text("No folders: add one to let it in").font(theme::small()).color(t.muted)));
        }
        for (i, folder) in c.grant.folders.iter().enumerate() {
            let (rid, f, all) = (id.clone(), folder.clone(), c.grant.folders.clone());
            let remove = icon_button(format!("folder-{i}-remove"), icons::X, &format!("Remove {folder}"), t.muted, t).on_press(move |s: &mut State| grant(s, &rid, words::without_folder(&all, &f)));
            let mut line = col().key(format!("folder-{i}")).role("listitem").w_full().child(
                row().w_full().min_h(36.0).pl(12.0).pr(6.0).gap(8.0).center_y().child(text(folder.clone()).font(theme::mono_small()).color(t.text).truncate().grow(1.0).min_w(0.0)).child(remove),
            );
            if i + 1 < count {
                line = line.child(el().w_full().h(1.0).fill(t.hairline()));
            }
            list = list.child(line);
        }
        let mut folders = col().w_full().gap(8.0).child(hint(t, &words::scope_hint(&name, level))).child(list);
        folders = folders.child(match &s.computers.folder {
            Some((fid, edit)) if *fid == id => {
                let (aid, all) = (id.clone(), c.grant.folders.clone());
                let add = move |s: &mut State| {
                    let typed = s.computers.folder.as_ref().map(|(_, e)| e.text.clone()).unwrap_or_default();
                    if let Some(p) = words::with_folder(&all, &typed) {
                        grant(s, &aid, p);
                    }
                    s.computers.folder = None;
                };
                let add2 = add.clone();
                let roots = s.settings.draft.as_ref().map(|d| d.values.workspace_roots.join(", ")).unwrap_or_default();
                col()
                    .key(format!("computer-{id}-add-folder"))
                    .w_full()
                    .gap(6.0)
                    .transition(Transition::opacity())
                    .transition_motion(theme::ENTER, theme::LEAVE)
                    .child(
                        row()
                            .w_full()
                            .gap(8.0)
                            .center_y()
                            .child(
                                el().grow(1.0).min_w(0.0).child(
                                    TextInput::new(edit)
                                        .label("Folder to add")
                                        .placeholder("~/code/project")
                                        .width(None)
                                        .text_style(theme::mono_small())
                                        .on_edit(|s: &mut State| &mut s.computers.folder.as_mut().expect("the folder field is open").1)
                                        .on_submit(move |s: &mut State, _tx: &mut rune::Tx| add2(s))
                                        .build(&s.kit)
                                        .key("folder-input"),
                                ),
                            )
                            .child(Button::new("Cancel").variant(ButtonVariant::Ghost).on_press(|s: &mut State| s.computers.folder = None).build(&s.kit).key("folder-cancel"))
                            .child(Button::new("Add").variant(ButtonVariant::Contrast).on_press(add).build(&s.kit).key("folder-add")),
                    )
                    .child(hint(t, &if roots.is_empty() { "Inside this computer's workspace roots.".to_string() } else { format!("Inside this computer's workspace roots: {roots}.") }))
            }
            _ => {
                let oid = id.clone();
                row().child(
                    Button::new("Add a folder")
                        .variant(ButtonVariant::Ghost)
                        .control_size(ControlSize::Small)
                        .leading(icon("plus", icons::PLUS, 12.0, t.text_2))
                        .on_press(move |s: &mut State| s.computers.folder = Some((oid.clone(), TextEdit::default())))
                        .build(&s.kit)
                        .key(format!("computer-{id}-add")),
                )
            }
        });
        body = body.child(folders);
    }
    body = body.child(el().w_full().h(1.0).fill(t.hairline()));
    if words::shows_ask_first(level) {
        let (aid, on) = (id.clone(), c.grant.ask_first);
        body = body.child(
            row()
                .key(format!("computer-{id}-ask"))
                .w_full()
                .gap(12.0)
                .center_y()
                .transition(Transition::opacity())
                .transition_motion(theme::ENTER, theme::LEAVE)
                .child(col().gap(2.0).grow(1.0).min_w(0.0).child(label(t, "Ask me first")).child(hint(t, &words::ask_first_hint(&name))))
                .child(crate::controls::switch(s, format!("computer-{id}-ask-switch"), on, "Ask me first", move |s: &mut State| grant(s, &aid, GrantPatch { ask_first: Some(!on), ..GrantPatch::default() }))),
        );
    }
    body.child(advanced(s, c))
}

/// The Advanced fold: which harnesses it may start, the permission ceiling, how many agents at once, and the facts.
fn advanced(s: &State, c: &Computer) -> El {
    let t = &s.theme;
    let id = c.id.clone();
    let open = s.computers.advanced.contains(&id);
    let tid = id.clone();
    let head = row()
        .key(format!("computer-{id}-advanced"))
        .role("button")
        .label("Advanced")
        .focusable(true)
        .expanded(open)
        .h(28.0)
        .gap(6.0)
        .center_y()
        .on_press(move |s: &mut State| {
            if !s.computers.advanced.remove(&tid) {
                s.computers.advanced.insert(tid.clone());
            }
        })
        .child(icon("chevron", if open { icons::CHEVRON_DOWN } else { icons::CHEVRON_RIGHT }, 14.0, t.muted).motion(theme::SPRING))
        .child(label(t, "Advanced"));
    let mut fold = col().key(format!("computer-{id}-advanced-fold")).w_full().gap(8.0).growth(GrowthSpec::default()).child(head);
    if !open {
        return fold;
    }
    let narrow = crate::ui::narrow();
    let line = move |key: String, name: &str, control: El| {
        if narrow {
            col().key(key).w_full().gap(6.0).child(text(name.to_string()).font(theme::small()).color(t.text_2)).child(control)
        } else {
            row().key(key).w_full().min_h(32.0).gap(12.0).center_y().child(text(name.to_string()).font(theme::small()).color(t.text_2).grow(1.0).min_w(0.0)).child(control)
        }
    };
    // The facts are short: on a narrow sheet they stay one line each, their values on one edge.
    let fact = move |key: String, name: &str, value: El| {
        if narrow {
            row().key(key).w_full().gap(12.0).center_y().child(text(name.to_string()).font(theme::small()).color(t.text_2).w(64.0)).child(value.grow(1.0).min_w(0.0))
        } else {
            line(key, name, value)
        }
    };
    let harness_list: Vec<(String, String)> = s.settings.draft.as_ref().map(|d| d.view().harnesses.iter().filter(|h| h.enabled).map(|h| (h.id.clone(), h.name.clone())).collect()).unwrap_or_default();
    let mut harnesses = row().key(format!("computer-{id}-harnesses")).role("group").label("Harnesses").gap(6.0).center_y();
    // Beside its label the row is as wide as its chips: a full width would squeeze the label under them.
    if narrow { harnesses = harnesses.w_full().flex_wrap() }
    let all = c.grant.harnesses.is_empty();
    let hid = id.clone();
    harnesses = harnesses.child(chip(t, format!("computer-{id}-harness-all"), "Any", all, move |s: &mut State| grant(s, &hid, GrantPatch { harnesses: Some(Vec::new()), ..GrantPatch::default() })));
    for (h, name) in harness_list.into_iter().take(4) {
        let on = c.grant.harnesses.contains(&h);
        let (hid, current, hh) = (id.clone(), c.grant.harnesses.clone(), h.clone());
        harnesses = harnesses.child(chip(t, format!("computer-{id}-harness-{h}"), &name, on, move |s: &mut State| {
            let mut next = current.clone();
            if on { next.retain(|x| *x != hh) } else { next.push(hh.clone()) }
            grant(s, &hid, GrantPatch { harnesses: Some(next), ..GrantPatch::default() });
        }));
    }
    let ceiling = match c.grant.ceiling {
        Some(ComputerCeiling::ReadOnly) => 1,
        Some(ComputerCeiling::AutoEdit) => 2,
        _ => 0,
    };
    let cid = id.clone();
    let max = match c.grant.max_tasks {
        Some(1) => 1,
        Some(2) => 2,
        Some(n) if n <= 4 => 3,
        Some(_) => 4,
        None => 0,
    };
    let mid = id.clone();
    // A limit set by another client at a level this list leaves out reads as the nearest one: everything.
    let limit = words::LIMITS.iter().position(|l| *l == c.outbound_limit).unwrap_or(0);
    let lid = id.clone();
    let fingerprint = c.extra.get("fingerprint").and_then(serde_json::Value::as_str).map(words::grouped_hex).unwrap_or_else(|| c.id.clone());
    let address = c.addresses.first().cloned().unwrap_or_else(|| "none known".into());
    let proto = c.extra.get("protoVersion").map(|v| v.to_string().trim_matches('"').to_string()).unwrap_or_else(|| "1".into());
    let mono = |v: String| text(v).font(theme::mono_small()).color(t.text_2).truncate();
    fold = fold.child(
        col()
            .key(format!("computer-{id}-advanced-body"))
            .w_full()
            .pl(FOLD_INDENT)
            // Stacked, a label must sit nearer its own control (6 px) than the row above it.
            .gap(if narrow { 14.0 } else { 6.0 })
            .transition(Transition::opacity())
            .transition_motion(theme::SPRING_ANIM, theme::LEAVE)
            .child(line(format!("computer-{id}-adv-harnesses"), "Harnesses it may start", harnesses))
            .child(line(
                format!("computer-{id}-adv-ceiling"),
                "Most its agents may do",
                crate::settings_ui::segmented_enabled_width(t, &format!("computer-{id}-ceiling"), &["Default", "Read only", "Auto-edit"], ceiling, narrow.then(|| card_room() - FOLD_INDENT), true, move |s, i| {
                    let to = [None, Some(ComputerCeiling::ReadOnly), Some(ComputerCeiling::AutoEdit)][i];
                    // `None` in a patch means "unchanged", so Default is the most this level allows: auto-edit.
                    grant(s, &cid, GrantPatch { ceiling: Some(to.unwrap_or(ComputerCeiling::AutoEdit)), ..GrantPatch::default() });
                }),
            ))
            .child(line(
                format!("computer-{id}-adv-max"),
                "Agents at once",
                crate::settings_ui::segmented_enabled_width(t, &format!("computer-{id}-max"), &["Any", "1", "2", "4", "8"], max, narrow.then(|| card_room() - FOLD_INDENT), true, move |s, i| {
                    grant(s, &mid, GrantPatch { max_tasks: Some([None, Some(1), Some(2), Some(4), Some(8)][i]), ..GrantPatch::default() });
                }),
            ))
            .child(
                col()
                    .key(format!("computer-{id}-adv-limit"))
                    .w_full()
                    .gap(6.0)
                    .child(line(
                        format!("computer-{id}-adv-limit-line"),
                        words::LIMIT_LABEL,
                        crate::settings_ui::segmented_enabled_width(t, &format!("computer-{id}-limit"), &words::LIMITS.map(words::limit_pill), limit, narrow.then(|| card_room() - FOLD_INDENT), true, move |s, i| {
                            patch(s, &lid, ComputerPatch { outbound_limit: Some(words::LIMITS[i]), ..ComputerPatch::default() });
                        }),
                    ))
                    .child(hint(t, &words::limit_hint(c))),
            )
            .child(
                col()
                    .w_full()
                    .gap(6.0)
                    .child(fact(format!("computer-{id}-adv-key"), "Key", mono(fingerprint)))
                    .child(fact(format!("computer-{id}-adv-address"), "Address", mono(address)))
                    .child(fact(format!("computer-{id}-adv-proto"), "Protocol", mono(format!("version {proto}")))),
            ),
    );
    fold
}

/// A small choice chip, as `roles_ui`'s harness line draws one.
fn chip(t: &Theme, key: String, name: &str, on: bool, press: impl Fn(&mut State) + 'static) -> El {
    let control = row()
        .key(key.clone())
        .h(28.0)
        .px(12.0)
        .radius(14.0)
        .center_y()
        .role("button")
        .label(name.to_string())
        .focusable(true)
        .checked(on)
        .fill(if on { t.active() } else { t.hover() })
        .border(1.0, if on { t.hairline_strong() } else { t.hairline() })
        .motion(theme::SPRING)
        .hover(t.active())
        .press_scale(theme::PILL_PRESS)
        .press_motion(theme::PRESS_DOWN, theme::PRESS_UP)
        .on_press(press)
        .child(text(name.to_string()).font(theme::small()).color(if on { t.text } else { t.text_2 }));
    crate::ripple::on(control, &key, 14.0, t.text, 0.14)
}

/// One linked computer's card: the header row, and the editor when it is unfurled.
fn computer_card(s: &State, c: &Computer, now: f64) -> El {
    let t = &s.theme;
    let id = c.id.clone();
    let open = s.computers.open.as_deref() == Some(id.as_str());
    let name = words::shown_name(c).to_string();
    let changed = words::identity_changed(c);
    let busy = running(c) > 0 && !changed;
    let menu = s.computers.menu.as_ref().filter(|(m, _)| *m == id).map(|(_, k)| *k);
    let chevron = icon(format!("computer-{id}-chevron"), if open { icons::CHEVRON_DOWN } else { icons::CHEVRON_RIGHT }, 14.0, t.muted).motion(theme::SPRING);
    let mark_el = mark(s, &format!("computer-{id}-mark"), Some(words::dot_tone(c)), busy);
    let narrow = crate::ui::narrow();
    let state_line = words::state_line(c, running(c), now);
    // A narrow row has no room for the level's chip: its state line says the level, and the editor (which says it
    // on its own pills) is where it changes.
    let state_line = if narrow && !changed && !open { format!("{} · {state_line}", words::level_chip(c.grant.level)) } else { state_line };
    let state_el = text(state_line).key(format!("computer-{id}-state")).font(theme::label()).color(if changed { t.danger } else { t.muted });
    let state_el = if narrow { state_el.wrap() } else { state_el.truncate() };
    let title = text(name.clone()).font(theme::row_title()).color(t.text).truncate();
    let uid = id.clone();
    let unlink = || danger_pill(t, format!("computer-{id}-unlink"), "Unlink", move |s: &mut State| s.computers.unlink = Some(uid.clone()));
    let mid = id.clone();
    let more = icon_button(format!("computer-{id}-more"), icons::MORE, &format!("{name} actions"), t.muted, t)
        .expanded(menu == Some(Menu::More))
        .on_press(move |s: &mut State| s.computers.menu = if s.computers.menu == Some((mid.clone(), Menu::More)) { None } else { Some((mid.clone(), Menu::More)) });
    let tid = id.clone();
    let head = if narrow { col() } else { row().gap(8.0).center_y() }
        .key(format!("computer-{id}-head"))
        .w_full()
        .min_h(44.0)
        .pl(CARD_PAD)
        // The actions glyph sits in the middle of its button: the button hangs into the inset so the glyph ends
        // where the content below it does.
        .pr(CARD_PAD - MORE_HANG)
        .py(if narrow { 12.0 } else { 8.0 })
        .role("button")
        .label(format!("{name}, {}", words::level_chip(c.grant.level)))
        .focusable(true)
        .expanded(open)
        .on_press(move |s: &mut State| s.computers.open = if s.computers.open.as_deref() == Some(tid.as_str()) { None } else { Some(tid.clone()) });
    let header = if narrow && changed {
        // The warning is a paragraph on a phone: it and its one action go under the name, on the name's own edge.
        head.gap(4.0)
            .child(row().w_full().gap(8.0).center_y().child(chevron).child(mark_el).child(title.grow(1.0).min_w(0.0)).child(more))
            .child(col().w_full().pl(14.0 + 8.0 + MARK + 8.0).pr(MORE_HANG).gap(10.0).child(state_el).child(row().child(unlink())))
    } else {
        let name_block = col().grow(1.0).min_w(0.0).gap(2.0).child(title).child(state_el);
        if narrow {
            head.child(row().w_full().gap(8.0).center_y().child(chevron).child(mark_el).child(name_block).child(more))
        } else {
            let lid = id.clone();
            let control = if changed {
                unlink()
            } else {
                level_chip(t, format!("computer-{id}-level"), words::level_chip(c.grant.level), menu == Some(Menu::Level), move |s: &mut State| {
                    s.computers.menu = if s.computers.menu == Some((lid.clone(), Menu::Level)) { None } else { Some((lid.clone(), Menu::Level)) };
                })
            };
            head.child(chevron).child(mark_el).child(name_block).child(control).child(more)
        }
    };
    let mut card = col()
        .key(format!("computer-{id}"))
        .role("listitem")
        .w_full()
        .radius(12.0)
        .clip_rounded(12.0)
        .fill(crate::context_ui::face(t))
        .border(1.0, t.hairline())
        .growth(GrowthSpec::default())
        .transition(Transition::opacity())
        .transition_motion(theme::ENTER, theme::LEAVE);
    // "Just linked": an accent wash under the header that fades over 1.2 s. It is a fill, not a word, and Reduce Motion skips it.
    if let Some(at) = s.computers.arrived.get(&id).filter(|_| !s.reduced) {
        let left = words::just_linked(*at, now);
        if left > 0.0 {
            card = card.child(el().key("wash").absolute(0.0, 0.0).w_full().h_full().fill(t.accent.alpha(0.10)).opacity(left));
        }
    }
    card = card.child(header);
    if open && !changed {
        card = card.child(editor(s, c));
    }
    card
}

/// The section: its name, this computer's card, the linked computers and the button that links another.
/// The "Ask-first approvals" block: one line per request with Approve and Deny, or the empty line.
fn approvals(s: &State, data: &ComputersResponse, now: f64) -> El {
    let t = &s.theme;
    let mut rows = col().key("approval-rows").w_full();
    if data.approvals.is_empty() {
        rows = rows.child(col().w_full().px(16.0).py(10.0).child(hint(t, words::NOTHING_ASKING)));
    } else {
        for (i, approval) in data.approvals.iter().enumerate() {
            let id = approval.id.clone();
            let id_approve = id.clone();
            let approve = Button::new("Approve")
                .variant(ButtonVariant::Contrast)
                .control_size(ControlSize::Small)
                .on_press(move |s: &mut State| answer(s, &id_approve, true))
                .build(&s.kit)
                .key(format!("approval-{}-approve", approval.id));
            let deny = Button::new("Deny")
                .variant(ButtonVariant::Ghost)
                .control_size(ControlSize::Small)
                .on_press(move |s: &mut State| answer(s, &id, false))
                .build(&s.kit)
                .key(format!("approval-{}-deny", approval.id));
            if i > 0 {
                rows = rows.child(el().w_full().h(1.0).fill(t.hairline()));
            }
            rows = rows.child(
                row()
                    .key(format!("approval-{}", approval.id))
                    .w_full()
                    .min_h(48.0)
                    .px(16.0)
                    .py(10.0)
                    .gap(10.0)
                    .center_y()
                    .child(text(words::approval_words(approval, now)).font(theme::small()).color(t.text_2).wrap().grow(1.0).min_w(0.0))
                    .child(approve)
                    .child(deny),
            );
        }
    }
    col()
        .key("approvals-block")
        .w_full()
        .gap(10.0)
        .child(heading(t, words::APPROVALS_LABEL))
        .child(hint(t, words::APPROVALS_HINT))
        .child(crate::settings_ui::card(t, vec![rows]))
}

pub fn section(s: &State) -> El {
    let t = &s.theme;
    let mut body = col().key("settings-section").w_full().max_w(880.0).gap(14.0);
    body = body.child(text("Computers").font(TextStyle::new(17.0, 600.0).lh(24.0)).color(t.text));
    if let Some(error) = &s.computers.load_error {
        body = body.child(text(format!("Could not read the linked computers: {error}")).font(theme::small()).color(t.danger).wrap());
    }
    let Some(data) = s.computers.data.as_ref() else {
        return body.child(hint(t, "Reading the linked computers…"));
    };
    body = body.child(heading(t, "This computer")).child(this_computer(s, data));
    let now = crate::wall_ms();
    let mut list = col().key("computer-rows").role("list").label("Linked computers").w_full().gap(8.0).growth(GrowthSpec::default());
    if data.computers.is_empty() {
        list = list.child(hint(t, words::EMPTY_HINT));
    }
    for c in &data.computers {
        list = list.child(computer_card(s, c, now));
    }
    body = body
        .child(
            row()
                .key("linked-head")
                .w_full()
                .pt(10.0)
                .gap(12.0)
                .center_y()
                // The web-size phone pane is narrower than the heading plus the pill; wrap the pill
                // under the words instead of letting it run out of the card.
                .flex_wrap()
                .child(heading(t, "Linked computers"))
                .child(el().grow(1.0))
                .child(accent_pill(t, "link-a-computer", "Link a computer", Some(icons::PLUS), |s: &mut State| crate::pairing_ui::open(s))),
        )
        .child(list)
        .child(approvals(s, data, now));
    if let Some(error) = &s.computers.error {
        body = body.child(text(error.clone()).font(theme::small()).color(t.danger).wrap().key("computers-error"));
    }
    body
}

/// The face every menu here shares: the composer popovers' (raised, hairlined, shadowed), dropped under its anchor.
fn popup(t: &Theme, key: &str, anchor: String, width: f32) -> El {
    col()
        .key(key.to_string())
        .role("menu")
        .anchored(anchor, Side::Bottom, Align::End, 6.0)
        .w(width)
        .padding(6.0)
        .gap(2.0)
        .radius(14.0)
        .fill(t.raised())
        .border(1.0, t.hairline())
        .shadow(16.0, 28.0, t.bg.alpha(0.55))
        .on_escape(|s: &mut State, _tx: &mut rune::Tx| s.computers.menu = None)
        .transition(theme::pop_down())
        .transition_motion(theme::SPRING_ANIM, theme::LEAVE)
}

/// A row's open menu on the overlay layer, over a catcher that closes it.
pub fn menus(s: &State, layer: &mut Vec<El>) {
    let t = &s.theme;
    let Some((id, kind)) = s.computers.menu.clone() else { return };
    let Some(c) = find(s, &id) else { return };
    // A window narrowed while the level menu was open has no chip left to hang it from.
    if kind == Menu::Level && crate::ui::narrow() {
        return;
    }
    layer.push(el().key("computer-menu-dismiss").absolute(0.0, 0.0).w_full().h_full().on_press(|s: &mut State| s.computers.menu = None));
    match kind {
        Menu::Level => {
            let mut m = popup(t, "computer-level-menu", format!("computer-{id}-level"), 340.0);
            for (i, level) in words::LEVELS.iter().copied().enumerate() {
                let lid = id.clone();
                m = m.child(crate::menus_ui::item(t, format!("level-{i}"), words::level_pill(level), words::level_hint(level), level == c.grant.level, move |s: &mut State| choose_level(s, &lid, level)));
            }
            layer.push(m);
        }
        Menu::More => {
            let (rid, pid, uid, paused, name) = (id.clone(), id.clone(), id.clone(), c.paused, words::shown_name(c).to_string());
            let m = popup(t, "computer-more-menu", format!("computer-{id}-more"), 220.0)
                .child(crate::menus_ui::item(t, "more-rename".into(), "Rename", "", false, move |s: &mut State| {
                    s.computers.menu = None;
                    s.computers.rename = Some((rid.clone(), TextEdit::new(name.clone())));
                }))
                .child(crate::menus_ui::item(t, "more-pause".into(), if paused { "Resume" } else { "Pause" }, if paused { "" } else { "keeps the link" }, false, move |s: &mut State| {
                    s.computers.menu = None;
                    patch(s, &pid, ComputerPatch { paused: Some(!paused), ..ComputerPatch::default() });
                }))
                .child(crate::menus_ui::item(t, "more-unlink".into(), "Unlink…", "", false, move |s: &mut State| {
                    s.computers.menu = None;
                    s.computers.unlink = Some(uid.clone());
                }));
            layer.push(m);
        }
    }
}

fn actions(s: &State, key: &str, cancel: impl Fn(&mut State) + 'static, go_words: &str, variant: ButtonVariant, go: impl Fn(&mut State) + 'static) -> El {
    row()
        .key(key.to_string())
        .w_full()
        .px(20.0)
        .pb(18.0)
        .gap(8.0)
        .child(el().grow(1.0))
        .child(Button::new("Cancel").variant(ButtonVariant::Ghost).on_press(cancel).build(&s.kit).key(format!("{key}-cancel")))
        .child(Button::new(go_words.to_string()).variant(variant).on_press(go).build(&s.kit).key(format!("{key}-go")))
}

/// The small dialogs over the section: Unlink, a downgrade under running agents, and Rename.
pub fn dialogs(s: &State, window: (f32, f32)) -> Option<El> {
    let t = &s.theme;
    if let Some(c) = s.computers.unlink.as_deref().and_then(|id| find(s, id)) {
        let (title, sentence) = words::unlink_question(words::shown_name(c));
        let id = c.id.clone();
        let body = col().w_full().child(col().w_full().px(20.0).py(16.0).child(hint(t, &sentence))).child(actions(s, "unlink-actions", |s: &mut State| s.computers.unlink = None, "Unlink", ButtonVariant::Danger, move |s: &mut State| unlink(s, &id)));
        return Some(crate::dialog::shell(s, "unlink", &title, 440.0, window, |s: &mut State| s.computers.unlink = None, body));
    }
    if let Some((c, level)) = s.computers.downgrade.as_ref().and_then(|(id, l)| find(s, id).map(|c| (c, *l))) {
        let name = words::shown_name(c);
        let question = words::downgrade_question(name, c.grant.level, level, running(c)).unwrap_or_default();
        let id = c.id.clone();
        let body = col().w_full().child(col().w_full().px(20.0).py(16.0).child(hint(t, &question))).child(actions(
            s,
            "downgrade-actions",
            |s: &mut State| s.computers.downgrade = None,
            &format!("Change to {}", words::level_pill(level)),
            ButtonVariant::Contrast,
            move |s: &mut State| {
                s.computers.downgrade = None;
                grant(s, &id, words::level_patch(level));
            },
        ));
        return Some(crate::dialog::shell(s, "downgrade", &format!("Change what {name} can do?"), 460.0, window, |s: &mut State| s.computers.downgrade = None, body));
    }
    if let Some((id, edit)) = &s.computers.rename {
        let id = id.clone();
        let rid = id.clone();
        let save = move |s: &mut State| {
            let name = s.computers.rename.take().map(|(_, e)| e.text.clone()).unwrap_or_default();
            patch(s, &rid, ComputerPatch { nickname: Some(name), ..ComputerPatch::default() });
        };
        let save2 = save.clone();
        let field = TextInput::new(edit)
            .label("Computer name")
            .placeholder("A name for this computer")
            .width(None)
            .on_edit(|s: &mut State| &mut s.computers.rename.as_mut().expect("the rename field is open").1)
            .on_submit(move |s: &mut State, _tx: &mut rune::Tx| save2(s))
            .build(&s.kit)
            .key("computer-rename-input");
        let body = col()
            .w_full()
            .child(col().w_full().px(20.0).py(16.0).gap(8.0).child(field).child(hint(t, "Only this computer sees the name; an empty one shows the name it gave itself.")))
            .child(actions(s, "rename-actions", |s: &mut State| s.computers.rename = None, "Rename", ButtonVariant::Contrast, save));
        let _ = id;
        return Some(crate::dialog::shell(s, "computer-rename", "Rename computer", 440.0, window, |s: &mut State| s.computers.rename = None, body));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_dot_sits_inside_the_circle_with_its_ring() {
        // Centre to the dot's far edge plus its 2 px ring stays within the 14 px radius.
        let centre = DOT_AT + DOT / 2.0;
        let reach = ((centre - MARK / 2.0) * std::f32::consts::SQRT_2) + DOT / 2.0 + 2.0;
        assert!(reach <= MARK / 2.0 + 0.01, "{reach}");
        assert!(DOT_AT + DOT <= MARK);
    }

    #[test]
    fn a_patch_lands_on_the_sample_as_the_server_would() {
        let mut data = crate::fixture::computers();
        let c = &mut data.computers[0];
        apply(c, &ComputerPatch { nickname: Some("  ".into()), paused: Some(true), grant: Some(words::level_patch(ComputerLevel::SeeSessions)), ..ComputerPatch::default() });
        assert_eq!(c.nickname, None);
        assert!(c.paused);
        assert_eq!(c.grant.level, ComputerLevel::SeeSessions);
        assert!(!c.grant.ask_first);
    }
}
