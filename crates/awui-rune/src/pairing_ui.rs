//! The pairing sheet (the linked-computers plan's G3): "Link a computer", three ways in under one segmented control.
//!
//! *Show a code* makes a single-use code at the chosen level and shows it as a QR (`awui_view::qr`, the encoder the web's
//! invite already uses, drawn as one crisp shape) beside the code itself, Copy and its countdown. *Enter a code* takes the
//! code from the other computer and redeems it, with its progress and any refusal inline. *Nearby* lists computers found
//! on Tailscale and this network; asking one shows the four words both screens must agree on. A computer asking to link
//! with this one shows at the top of every tab as an approval card. Success crossfades the body to "Linked with …".
//!
//! The sheet is the shared `dialog::shell` (scrim, card, Close, the spring in and the quick exit).

use awui_client::{ApiError, Computer, ComputerLevel, ComputerPatch, NearbyRequest, PairingRequest, PairingResponse};
use awui_view::computers as words;
use rune::{El, LoopSpec, Shape, TextEdit, TextStyle, Transition, col, el, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, TextArea};

use crate::State;
use crate::computers_ui::{Msg, level_pills, mark};
use crate::theme::{self, Theme};
use crate::ui::{icon, icons};

const QR_BOX: f32 = 176.0;
/// The levels a new link can start at: "Not allowed" is for later, from the row.
const JOIN_LEVELS: [ComputerLevel; 3] = [ComputerLevel::SeeSessions, ComputerLevel::RunAgents, ComputerLevel::FullControl];

/// What the sheet keeps while it is up.
#[derive(Default)]
pub struct Pairing {
    pub open: bool,
    pub tab: usize,
    pub level: Option<ComputerLevel>,
    pub code: Option<PairingResponse>,
    pub qr: Option<Vec<Vec<bool>>>,
    /// The seconds the drawn countdown says are left (`computers_ui::poll`).
    pub left: Option<i64>,
    pub code_error: Option<String>,
    pub copied: bool,
    pub entered: TextEdit,
    pub linking: bool,
    pub link_error: Option<String>,
    /// The computer just linked, and the level the joiner gives it back.
    pub linked: Option<Computer>,
    /// Computers found nearby (name, fingerprint), and the one asked to link.
    pub nearby: Vec<(String, String)>,
    pub asked: Option<usize>,
    pub rx: Option<std::sync::mpsc::Receiver<Msg>>,
}

impl Pairing {
    fn level(&self) -> ComputerLevel {
        self.level.unwrap_or(ComputerLevel::RunAgents)
    }
}

fn client(s: &State) -> Option<awui_client::Client> {
    s.session.as_ref().and_then(|session| session.file_client()).map(|(client, _)| client)
}

fn spawn(s: &mut State, work: impl FnOnce(awui_client::Client) -> Msg + Send + 'static) -> bool {
    let Some(client) = client(s) else { return false };
    let (tx, rx) = std::sync::mpsc::channel();
    s.computers.pairing.rx = Some(rx);
    std::thread::spawn(move || {
        let _ = tx.send(work(client));
    });
    true
}

/// Open the sheet on "Show a code" and make one.
pub fn open(s: &mut State) {
    let p = &mut s.computers.pairing;
    p.open = true;
    p.tab = 0;
    p.link_error = None;
    p.linked = None;
    p.asked = None;
    p.copied = false;
    if p.code.is_none() {
        make_code(s);
    }
}

/// Close the sheet. A code still open on the server is closed with it, so it cannot be used later.
pub fn close(s: &mut State) {
    let had = s.computers.pairing.code.take().is_some();
    s.computers.pairing.open = false;
    s.computers.pairing.qr = None;
    if had && let Some(client) = client(s) {
        std::thread::spawn(move || {
            let _ = client.close_pairing();
        });
    }
}

/// Make a code at the chosen level, replacing any open one (the server keeps one at a time).
pub fn make_code(s: &mut State) {
    let level = s.computers.pairing.level();
    s.computers.pairing.code_error = None;
    s.computers.pairing.copied = false;
    let request = PairingRequest { level, folders: Vec::new(), ttl: None };
    let had = s.computers.pairing.code.is_some();
    if spawn(s, move |client| {
        if had {
            let _ = client.close_pairing();
        }
        Msg::Pairing(client.open_pairing(&request).map_err(|e| e.to_string()))
    }) {
        return;
    }
    on_code(s, Ok(crate::fixture::pairing_code(crate::wall_ms())));
}

pub fn on_code(s: &mut State, result: Result<PairingResponse, String>) {
    let p = &mut s.computers.pairing;
    match result {
        Ok(code) => {
            p.qr = awui_view::qr::encode_qr(&code.code, None).ok();
            p.code = Some(code);
        }
        Err(e) => p.code_error = Some(e),
    }
}

fn set_level(s: &mut State, level: ComputerLevel) {
    s.computers.pairing.level = Some(level);
    if s.computers.pairing.code.is_some() {
        make_code(s);
    }
}

/// Redeem the pasted code; the refusal, if any, comes back in the sheet's words.
fn link(s: &mut State) {
    let code = s.computers.pairing.entered.text.trim().to_string();
    if let Some(issue) = words::code_issue(&code) {
        s.computers.pairing.link_error = Some(issue.to_string());
        return;
    }
    s.computers.pairing.link_error = None;
    s.computers.pairing.linking = true;
    let sent = code.clone();
    if spawn(s, move |client| {
        Msg::Linked(client.link_computer(&sent).map_err(|e| match e {
            awui_client::ApiError::Http { code, message, .. } => (code, message),
            other => ("transport".into(), other.to_string()),
        }))
    }) {
        return;
    }
    // No server: a code that says it expired is refused as one, any other links the sample's Desk.
    let result = if code.contains("expired") { Err(("code_expired".to_string(), String::new())) } else { Ok(crate::fixture::desk()) };
    on_linked(s, result);
}

pub fn on_linked(s: &mut State, result: Result<Computer, (String, String)>) {
    let p = &mut s.computers.pairing;
    p.linking = false;
    match result {
        Ok(c) => {
            p.entered = TextEdit::default();
            p.linked = Some(c);
        }
        Err((code, message)) => p.link_error = Some(words::link_error(&code, &message, None)),
    }
}

fn answer(s: &mut State, id: u64, approve: bool) {
    if spawn(s, move |client| {
        // Nearby promotion happens on the same peer's original approved socket; this caller then
        // refetches instead of treating that peer's grant as this caller's own grant.
        let result = if approve {
            client.approve_link_request(id).map_err(|error| error.to_string()).and_then(|_| client.computers().map(|data| data.computers.into_iter().next()).map_err(|error| error.to_string()))
        } else {
            client.reject_link_request(id).map(|()| None).map_err(|error: ApiError| error.to_string())
        };
        Msg::Answered(id, result.map_err(|e| e.to_string()))
    }) {
        return;
    }
    let found = s.computers.data.as_ref().and_then(|d| d.pending.iter().find(|r| r.id == id)).cloned();
    let result = Ok(found.filter(|_| approve).map(|r| crate::fixture::from_request(&r)));
    on_answered(s, id, result);
}

pub fn on_answered(s: &mut State, id: u64, result: Result<Option<Computer>, String>) {
    match result {
        Ok(linked) => {
            if let Some(d) = s.computers.data.as_mut() {
                d.pending.retain(|r| r.id != id);
            }
            if let Some(c) = linked {
                s.computers.pairing.linked = Some(c);
            }
        }
        Err(e) => s.computers.pairing.link_error = Some(e),
    }
}

/// Done: the sheet leaves and the new computer arrives in the list with the wash.
fn done(s: &mut State) {
    let linked = s.computers.pairing.linked.take();
    close(s);
    if let Some(c) = linked {
        let id = c.id.clone();
        if let Some(d) = s.computers.data.as_mut() {
            if let Some(row) = d.computers.iter_mut().find(|r| r.id == id) {
                *row = c;
            } else {
                d.computers.push(c);
            }
        }
        s.computers.arrived.insert(id, crate::wall_ms());
    }
}

/// The joiner gives the new computer its level back straight from the success view.
fn set_linked_level(s: &mut State, level: ComputerLevel) {
    let Some(c) = s.computers.pairing.linked.as_mut() else { return };
    c.grant.level = level;
    let id = c.id.clone();
    let patch = ComputerPatch { grant: Some(words::level_patch(level)), ..ComputerPatch::default() };
    spawn(s, move |client| Msg::Changed(client.patch_computer(&id, &patch).map_err(|e| e.to_string())));
}

fn hint(t: &Theme, words: &str) -> El {
    text(words.to_string()).font(TextStyle::new(12.5, 400.0).lh(17.0)).color(t.muted).wrap()
}

fn label(t: &Theme, words: &str) -> El {
    text(words.to_string()).font(TextStyle::new(13.0, 500.0).lh(18.0)).color(t.text)
}

/// The QR as one crisp shape: a unit square per dark module on a 4-module quiet zone. A scanner needs dark on light, so
/// the box is the theme's lightest ink whichever scheme is on.
fn qr(t: &Theme, matrix: &[Vec<bool>]) -> El {
    let n = matrix.len();
    let quiet = 4usize;
    let mut d = String::with_capacity(n * n * 4);
    for (y, line) in matrix.iter().enumerate() {
        for (x, dark) in line.iter().enumerate() {
            if *dark {
                d.push_str(&format!("M{} {}h1v1h-1z", x + quiet, y + quiet));
            }
        }
    }
    let side = (n + quiet * 2) as f32;
    let dark_scheme = t.raise_mix > 0.0;
    let (paper, ink) = if dark_scheme { (t.text, t.bg) } else { (t.surface, t.text) };
    el().key("pairing-qr")
        .role("img")
        .label("QR code of the linking code")
        .size(QR_BOX, QR_BOX)
        .radius(12.0)
        .clip_rounded(12.0)
        .fill(paper)
        .border(1.0, t.hairline())
        .child(el().size(QR_BOX, QR_BOX).shape(Shape::new().view_box(side, side).fill_svg_crisp(&d, ink)))
}

fn show_tab(s: &State) -> El {
    let t = &s.theme;
    let p = &s.computers.pairing;
    let mut body = col()
        .key("pairing-show")
        .w_full()
        .gap(14.0)
        .child(col().w_full().gap(8.0).child(label(t, "What can the other computer do here?")).child(level_pills(t, "pairing-levels", &JOIN_LEVELS, p.level(), true, crate::settings_ui::narrow_control_width(), set_level)));
    if let Some(error) = &p.code_error {
        return body.child(text(error.clone()).font(theme::small()).color(t.danger).wrap());
    }
    let Some(code) = &p.code else {
        return body.child(hint(t, "Making a code…"));
    };
    let shown = words::middle_cut(&code.code, 28);
    let copy_text = code.code.clone();
    let expiry = words::expiry_words(code.expires_at, crate::wall_ms());
    let expired = expiry.starts_with("This code");
    let copy = Button::new(if p.copied { "Copied" } else { "Copy" })
        .variant(ButtonVariant::Outline)
        .control_size(ControlSize::Small)
        .leading(icon("copy", if p.copied { icons::CHECK } else { icons::COPY }, 12.0, t.text_2))
        .build(&s.kit)
        .key("pairing-copy")
        .on_press(move |s: &mut State, tx: &mut rune::Tx| {
            s.computers.pairing.copied = true;
            tx.copy(copy_text.clone());
        });
    let mut words_col = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(10.0)
        .child(text("Open awui on the other computer, then Settings → Computers → Enter a code, and paste this.").font(theme::small()).color(t.text_2).wrap())
        .child(row().w_full().gap(8.0).center_y().child(text(shown).font(theme::mono_small()).color(t.text).truncate().grow(1.0).min_w(0.0)).child(copy))
        .child(text(expiry).font(theme::label()).color(if expired { t.danger } else { t.muted }));
    if expired {
        words_col = words_col.child(row().child(Button::new("Make a new code").variant(ButtonVariant::Ghost).control_size(ControlSize::Small).on_press(make_code).build(&s.kit).key("pairing-remake")));
    }
    let mut line = row().key("pairing-code").w_full().gap(16.0).items_start();
    if let Some(matrix) = &p.qr {
        line = line.child(qr(t, matrix));
    }
    body = body.child(line.child(words_col));
    body
}

fn enter_tab(s: &State) -> El {
    let t = &s.theme;
    let p = &s.computers.pairing;
    let field = TextArea::new(&p.entered)
        .label("Linking code")
        .placeholder("Paste the code from the other computer")
        .width(None)
        .auto_grow(1, 3)
        .wrap_anywhere()
        .invalid(p.link_error.is_some())
        .read_only(p.linking)
        .on_edit(|s: &mut State| &mut s.computers.pairing.entered)
        .on_change(|s: &mut State, _tx: &mut rune::Tx| s.computers.pairing.link_error = None)
        .build(&s.kit)
        .key("pairing-entered");
    let mut status = row().key("pairing-status").grow(1.0).min_w(0.0).gap(8.0).center_y();
    if p.linking {
        let rays = icon("rays", icons::RAYS, 12.0, t.accent);
        status = status
            .child(if s.reduced { rays } else { crate::indicator::indicator(rays, LoopSpec::rotation(2.6)) })
            .child(text(words::link_progress(None, None, false)).font(theme::small()).color(t.muted).truncate());
    } else if let Some(error) = &p.link_error {
        status = status.child(icon("warn", icons::ALERT_CIRCLE, 14.0, t.danger)).child(text(error.clone()).font(theme::small()).color(t.danger).wrap().grow(1.0).min_w(0.0));
    }
    let ready = words::code_issue(&p.entered.text).is_none() && !p.linking;
    let go = Button::new(if p.linking { "Linking" } else { "Link" }).variant(ButtonVariant::Contrast).on_press(link).build(&s.kit).key("pairing-link").opacity(if ready { 1.0 } else { 0.45 });
    col()
        .key("pairing-enter")
        .w_full()
        .gap(10.0)
        .child(field)
        .child(row().w_full().gap(12.0).center_y().child(status.transition(Transition::opacity()).transition_motion(theme::ENTER, theme::LEAVE)).child(go))
}

/// Three dots that ease in and out one after another while Nearby looks; Reduce Motion holds them still.
fn searching(s: &State) -> El {
    let t = &s.theme;
    let mut dots = row().gap(3.0).center_y();
    for i in 0..3 {
        let dot = el().key(format!("dot-{i}")).size(4.0, 4.0).radius(2.0).fill(t.muted);
        dots = dots.child(if s.reduced { dot } else { dot.looping(LoopSpec::opacity(1.2, f64::from(i) * 0.2, 0.25, 1.0)) });
    }
    row().key("nearby-searching").gap(6.0).center_y().child(text(words::NEARBY_SEARCHING).font(theme::small()).color(t.muted)).child(dots)
}

fn nearby_tab(s: &State) -> El {
    let t = &s.theme;
    let p = &s.computers.pairing;
    let mut list = col().key("nearby-rows").role("list").label("Computers nearby").w_full().gap(8.0);
    for (i, (name, fingerprint)) in p.nearby.iter().enumerate() {
        let asked = p.asked == Some(i);
        let four = crate::computers_ui::words_of(fingerprint);
        let mut head = row()
            .key(format!("nearby-{i}-head"))
            .w_full()
            .min_h(44.0)
            .px(12.0)
            .py(6.0)
            .gap(8.0)
            .center_y()
            .child(mark(s, &format!("nearby-{i}-mark"), None, false))
            .child(col().grow(1.0).min_w(0.0).gap(2.0).child(text(name.clone()).font(theme::row_title()).color(t.text).truncate()).child(text(words::words_line(&four)).font(theme::mono_small()).color(t.muted).truncate()));
        if !asked {
            head = head.child(crate::computers_ui::accent_pill(t, &format!("nearby-{i}-link"), "Link", None, move |s: &mut State| s.computers.pairing.asked = Some(i)));
        }
        let mut card = col().key(format!("nearby-{i}")).role("listitem").w_full().radius(12.0).fill(t.hover()).border(1.0, t.hairline()).growth(rune::GrowthSpec::default()).child(head);
        if asked {
            card = card.child(
                col()
                    .key(format!("nearby-{i}-check"))
                    .w_full()
                    .px(12.0)
                    .pb(12.0)
                    .gap(8.0)
                    .transition(Transition::opacity())
                    .transition_motion(theme::SPRING_ANIM, theme::LEAVE)
                    .child(text(four.join("  ")).font(theme::request_title()).color(t.text).wrap())
                    .child(row().w_full().gap(12.0).center_y().child(hint(t, &words::nearby_check(name)).grow(1.0).min_w(0.0)).child(
                        Button::new("Cancel").variant(ButtonVariant::Ghost).control_size(ControlSize::Small).on_press(|s: &mut State| s.computers.pairing.asked = None).build(&s.kit).key("nearby-cancel"),
                    )),
            );
        }
        list = list.child(card);
    }
    let mut body = col().key("pairing-nearby").w_full().gap(10.0).child(searching(s));
    if p.nearby.is_empty() {
        body = body.child(hint(t, "Nothing found yet. The other computer needs linking on, on the same tailnet or network."));
    }
    body.child(list)
}

/// A computer asking to link with this one: the approval card's shape (r 16, a warning glyph), its words, and the answer.
fn incoming(s: &State, r: &NearbyRequest) -> El {
    let t = &s.theme;
    let id = r.id;
    let four = crate::computers_ui::words_of(&r.fingerprint);
    col()
        .key(format!("incoming-{id}"))
        .w_full()
        .padding(12.0)
        .gap(10.0)
        .radius(16.0)
        .fill(t.warn.alpha(0.08))
        .border(1.0, t.warn.alpha(0.35))
        .transition(Transition::opacity())
        .transition_motion(theme::ENTER, theme::LEAVE)
        .child(row().w_full().gap(8.0).center_y().child(icon("warn", icons::WARNING, 16.0, t.warn)).child(text(format!("{} wants to link", r.name)).font(theme::heading()).color(t.text).truncate().grow(1.0).min_w(0.0)))
        .child(text(four.join("  ")).font(theme::request_title()).color(t.text).wrap())
        .child(hint(t, "Approve only if the other computer shows these same four words."))
        .child(
            row()
                .w_full()
                .gap(8.0)
                .child(el().grow(1.0))
                .child(Button::new("Decline").variant(ButtonVariant::Ghost).on_press(move |s: &mut State| answer(s, id, false)).build(&s.kit).key(format!("incoming-{id}-decline")))
                .child(Button::new("Approve").variant(ButtonVariant::Contrast).on_press(move |s: &mut State| answer(s, id, true)).build(&s.kit).key(format!("incoming-{id}-approve"))),
        )
}

fn success(s: &State, c: &Computer) -> El {
    let t = &s.theme;
    let name = words::shown_name(c).to_string();
    col()
        .key("pairing-success")
        .w_full()
        .gap(14.0)
        .transition(Transition::opacity())
        .transition_motion(theme::ENTER, theme::LEAVE)
        .child(row().gap(10.0).center_y().child(icon("ok", icons::CHECK, 20.0, t.ok)).child(text(format!("Linked with {name}")).font(theme::request_title()).color(t.text)))
        .child(col().w_full().gap(8.0).child(label(t, &format!("What can {name} do here?"))).child(level_pills(t, "linked-levels", &JOIN_LEVELS, c.grant.level, true, crate::settings_ui::narrow_control_width(), set_linked_level)))
        .child(row().w_full().child(el().grow(1.0)).child(Button::new("Done").variant(ButtonVariant::Contrast).on_press(done).build(&s.kit).key("pairing-done")))
}

/// The sheet, when it is open.
pub fn dialog(s: &State, window: (f32, f32)) -> Option<El> {
    let p = &s.computers.pairing;
    if !p.open {
        return None;
    }
    let t = &s.theme;
    let mut content = col().key("pairing-content").w_full().px(20.0).pt(16.0).pb(20.0).gap(14.0);
    if let Some(c) = &p.linked {
        content = content.child(success(s, c));
    } else {
        for r in s.computers.data.as_ref().map(|d| d.pending.clone()).unwrap_or_default() {
            content = content.child(incoming(s, &r));
        }
        content = content.child(match p.tab {
            1 => enter_tab(s),
            2 => nearby_tab(s),
            _ => show_tab(s),
        });
    }
    let mut body = col().key("pairing-body").w_full();
    if p.linked.is_none() {
        body = body
            .child(row().key("pairing-tabs-row").w_full().px(20.0).py(12.0).child(crate::settings_ui::segmented(t, "pairing-tabs", &words::PAIRING_TABS, p.tab, |s, i| {
                s.computers.pairing.tab = i;
                if i == 0 && s.computers.pairing.code.is_none() {
                    make_code(s);
                }
            })))
            .child(crate::ui::hairline(t));
    }
    Some(crate::dialog::shell(s, "pairing", "Link a computer", 520.0, window, close, body.child(content)))
}
