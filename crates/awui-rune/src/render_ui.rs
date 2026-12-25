//! An agent's rendered pages in a native window (`HtmlRenderFrame.tsx`). The web hosts the live document in a sandboxed
//! frame; Rune has no web view on Linux, so the server's own browser draws the page and this module shows the picture: the
//! whole page at the width the transcript gives it, in this window's theme and at twice its pixels, asked for on its own
//! as the page comes into view. "Open in browser" (or a press on the picture) opens the live page, themed the same way.
//!
//! Pictures are taken one at a time, on a worker, and kept by the page's address: a page that is scrolled away and back
//! or whose chat was left is not drawn twice. A changed width or theme takes a new one once it has stood still, over the
//! old one. A failure is worded in the frame with a "Try again" and is never retried by itself. The window owns the state
//! as its `render_ui` field; the pinned-page dialog shows its versions through the same `frame`.

use std::collections::HashMap;
use std::hash::{Hash as _, Hasher as _};
use std::ops::Range;
use std::sync::mpsc::{Receiver, TryRecvError};

use awui_client::Client;
use awui_api::endpoints::{chat_page_path, pinned_page_path};
use awui_view::rendered_page;
use awui_view::turns::HtmlRenderRef;
use rune::{El, Pixels, SurfaceFit, col, el, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize};

use crate::State;
use crate::github_ui;
use crate::model::Turn;
use crate::theme;
use crate::transcript_rows::Part;
use crate::ui::{icon, icons};

/// The theme variables a page may be sent, the server's own allow-list (`THEME_VAR_NAMES`).
#[cfg(test)]
const THEME_VAR_NAMES: [&str; 19] = ["--bg", "--surface", "--surface-2", "--border", "--text", "--text-2", "--muted", "--accent", "--accent-hover", "--link", "--ok", "--danger", "--warn", "--info", "--orange", "--thinking", "--font-sans", "--font-mono", "--accent-fg"];

/// The picture's pixels per CSS pixel: sharp on a dense screen, and an even step down on a plain one.
const SCALE: f64 = 2.0;
/// The frame's hairline, which its picture stands inside.
const EDGE: f32 = 1.0;
/// How many pictures are kept: a tall one is some 20 MB.
const KEPT: usize = 6;
/// How long a changed width or theme stands still before the picture is taken again: a window being dragged is one change.
const SETTLE: f64 = 0.6;

/// What the pages keep: their pictures, what is in view, and the pin menu.
#[derive(Default)]
pub struct RenderState {
    /// By the page's own address on the server, which names its chat (or pin) and its render.
    pages: HashMap<String, Page>,
    /// The transcript rows on screen (`seen`).
    pub(crate) visible: Range<usize>,
    /// Counts what the page rows draw, for their memo.
    epoch: u64,
    rx: Option<Receiver<(String, Result<Shot, String>)>>,
    /// The render whose pin menu stands open, if any (the web's `PageFrameMenu` disclosure).
    pub pin_for: Option<String>,
    /// A pin request is out; its menu rows wait rather than racing a second pin.
    pub pin_busy: bool,
    /// The render the note or the error below is about; an error with none stands on every page.
    pin_of: Option<String>,
    /// The last pin's confirmation, worded from the target it named.
    pub note: Option<String>,
    /// A refused pin, or a browser that would not open.
    pub error: Option<String>,
}

/// One page's picture and how it is doing.
#[derive(Default)]
struct Page {
    shot: Option<Shot>,
    error: Option<String>,
    busy: bool,
    /// What the last picture (or failure) was taken for.
    stamp: Option<Stamp>,
    /// A width or theme the picture does not have yet, and since when.
    next: Option<(Stamp, f64)>,
    /// The person pressed Refresh or Try again: take it now, and show what the page printed.
    again: bool,
    asked: bool,
    seen: f64,
}

/// What a picture depends on besides the page: the width it is drawn at and the colours sent with it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Stamp { width: u32, look: u64 }

/// One finished capture: the page's pixels, its size in CSS pixels, and what it printed.
pub struct Shot {
    pub pixels: Pixels,
    pub console: Vec<String>,
    pub width: u32,
    pub height: u32,
}

/// A pin's answer: the label it pinned to and the pinned page the server answered (the page the dialog opens), or the
/// server's refusal in its own words.
pub type PinReply = Result<(String, Option<serde_json::Value>), String>;

impl RenderState {
    /// A picture is on its way, or a change is waiting to settle: the window keeps polling.
    pub fn waiting(&self) -> bool { self.rx.is_some() || self.pages.values().any(|page| page.next.is_some() || page.again) }

    /// Whether this page's picture must be taken now, for `stamp`; remembers that it was seen.
    fn due(&mut self, path: &str, stamp: Stamp, now: f64) -> bool {
        let page = self.pages.entry(path.to_string()).or_default();
        page.seen = now;
        if page.busy { return false; }
        if page.again || page.stamp.is_none() { return true; }
        if page.stamp == Some(stamp) { page.next = None; return false; }
        match page.next {
            Some((next, since)) if next == stamp => now - since >= SETTLE,
            _ => { page.next = Some((stamp, now)); false }
        }
    }

    fn begin(&mut self, path: &str, stamp: Stamp) {
        let page = self.pages.entry(path.to_string()).or_default();
        (page.busy, page.again, page.next, page.error, page.stamp) = (true, false, None, None, Some(stamp));
        self.epoch += 1;
    }

    /// Put a finished picture on its page, and let go of the ones seen longest ago.
    fn land(&mut self, path: &str, result: Result<Shot, String>, now: f64) {
        self.epoch += 1;
        if let Some(page) = self.pages.get_mut(path) {
            page.busy = false;
            match result {
                Ok(shot) => page.shot = Some(shot),
                // A picture that could not be taken again is of the old width or theme, still the page.
                Err(error) => page.error = Some(error),
            }
        }
        let mut kept: Vec<(f64, String)> = self.pages.iter().filter(|(_, page)| page.shot.is_some()).map(|(path, page)| (page.seen, path.clone())).collect();
        kept.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (seen, path) in kept.iter().take(kept.len().saturating_sub(KEPT)) {
            // Never one in view: it would be taken again at once.
            if now - seen > 1.0 { self.pages.remove(path); }
        }
    }

    fn apply_pin(&mut self, reply: PinReply) {
        self.pin_busy = false;
        self.epoch += 1;
        match reply {
            Ok((label, _)) => {
                self.error = None;
                self.pin_for = None;
                self.note = Some(format!("Pinned to {label}"));
            }
            Err(error) => self.error = Some(error),
        }
    }
}

/// The page rows' memo version: everything `pages` draws that is not the turn's own.
pub fn version(s: &State) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    let ui = &s.render_ui;
    (ui.epoch, &ui.pin_for, ui.pin_busy, &ui.pin_of, &ui.note, &ui.error, s.team.bots.as_ref().map(Vec::len), s.team.rooms.as_ref().map(Vec::len), narrow()).hash(&mut hasher);
    hasher.finish()
}

fn narrow() -> bool { crate::ui::window_width() < 500.0 }

// ---- taking pictures ----

/// The transcript's rows on screen changed (`transcript_rows::element`). Returns whether the view reads them: the tick
/// rail and the prompt bar read the turns on screen, not their rows, and a page on screen has its picture taken in the
/// frame that follows.
pub fn seen(s: &mut State, rows: Range<usize>) -> bool {
    let before = crate::transcript_nav::turns_in_view(s);
    s.render_ui.visible = rows;
    before != crate::transcript_nav::turns_in_view(s) || !in_view(s).is_empty()
}

/// The render ids of the pages on screen, in order.
fn in_view(s: &State) -> Vec<String> {
    if s.turns.iter().all(|turn| turn.pages.is_empty()) { return Vec::new(); }
    let rows = s.row_index();
    let last = s.render_ui.visible.end.min(rows.row_count());
    (s.render_ui.visible.start..last).filter_map(|i| rows.row(i)).filter(|(_, part)| *part == Part::Pages)
        .filter_map(|(turn, _)| s.turns.get(turn)).flat_map(|turn| turn.pages.iter().map(|page| page.id.clone())).collect()
}

/// Fold a landed picture or pin, and take the next picture that is due. Returns whether anything drawn changed.
pub fn tick(s: &mut State) -> bool {
    let before = s.render_ui.epoch;
    if let Some(rx) = &s.render_ui.rx {
        match rx.try_recv() {
            Ok((path, result)) => {
                s.render_ui.rx = None;
                let now = s.now;
                s.render_ui.land(&path, result, now);
            }
            Err(TryRecvError::Empty) => {}
            // The worker ended without an answer: say so instead of drawing its spinner for good.
            Err(TryRecvError::Disconnected) => {
                s.render_ui.rx = None;
                let now = s.now;
                let lost: Vec<String> = s.render_ui.pages.iter().filter(|(_, page)| page.busy).map(|(path, _)| path.clone()).collect();
                for path in lost { s.render_ui.land(&path, Err("The picture of this page could not be taken".into()), now); }
            }
        }
    }
    let pinned = receive_pin(s);
    pump(s);
    pinned || s.render_ui.epoch != before
}

/// Take the picture of the first page in view that needs one: the open pinned page's, else the transcript's.
fn pump(s: &mut State) {
    let Some(session) = s.session.as_ref() else { return };
    // A recorded chat's address is not a server to ask (the stills and the tests).
    if session.is_recorded() { return; }
    let (client, chat_id) = session.action_client();
    let mut wanted: Vec<(String, f32)> = Vec::new();
    if let Some((path, width)) = pinned_in_view(s) { wanted.push((path, width)); }
    let pages = in_view(s);
    if !pages.is_empty() {
        let width = column_width(s);
        wanted.extend(pages.iter().map(|id| (chat_page_path(&chat_id, id), width)));
    }
    if wanted.is_empty() { return; }
    let (appearance, vars) = (appearance(s), theme_vars(s));
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    (appearance, &vars).hash(&mut hasher);
    let look = hasher.finish();
    let now = s.now;
    for (path, width) in wanted {
        let stamp = Stamp { width: rendered_page::capture_width(f64::from(width - 2.0 * EDGE)), look };
        // Every page in view is marked as seen; one picture is taken at a time.
        if !s.render_ui.due(&path, stamp, now) || s.render_ui.rx.is_some() { continue; }
        s.render_ui.begin(&path, stamp);
        let (tx, rx) = std::sync::mpsc::channel();
        s.render_ui.rx = Some(rx);
        let (client, vars) = (client.clone(), vars.clone());
        std::thread::spawn(move || {
            let shot = capture(&client, &path, appearance, &vars, stamp.width);
            let _ = tx.send((path, shot));
        });
    }
}

/// The shown version of the open pinned page, and the width its dialog draws it at.
fn pinned_in_view(s: &State) -> Option<(String, f32)> {
    let page = s.pinned_page.page.as_ref()?;
    let version = page.versions.get(s.pinned_page.version.min(page.versions.len().saturating_sub(1)))?;
    let window = rune::memo::layout_with("root", |r| (r[2], r[3])).unwrap_or((1280.0, 800.0));
    Some((pinned_page_path(&page.owner_kind, &page.owner_id, &version.id), crate::pinned_page_ui::frame_width(window)))
}

/// The transcript column as it is laid out: the width a page's frame has.
fn column_width(s: &State) -> f32 {
    rune::memo::layout_with("turns", |r| r[2]).filter(|width| *width > 1.0).unwrap_or_else(|| {
        let col = crate::ui::chat_col(s);
        (if col.is_finite() { col } else { rendered_page::COLUMN_WIDTH as f32 }).max(200.0)
    })
}

/// Have the server draw one page and fetch the picture: a bounded call each, on a worker.
fn capture(client: &Client, path: &str, appearance: &str, vars: &[(&str, String)], width: u32) -> Result<Shot, String> {
    let theme: serde_json::Map<String, serde_json::Value> = vars.iter().map(|(name, value)| (name.to_string(), value.clone().into())).collect();
    let answer = client.render_preview(path, &theme.into(), appearance, width, SCALE).map_err(|e| e.to_string())?;
    let id = answer.get("id").and_then(serde_json::Value::as_str).filter(|id| !id.is_empty()).ok_or("The server produced no image for this page")?;
    let bytes = client.image(id).map_err(|e| e.to_string())?;
    let (_, _, pixels) = decode_png(&bytes)?;
    let side = |name: &str| answer.get(name).and_then(serde_json::Value::as_u64).unwrap_or(0) as u32;
    let console = answer.get("console").and_then(serde_json::Value::as_array).map(|lines| lines.iter().filter_map(|line| line.as_str().map(str::to_string)).collect()).unwrap_or_default();
    Ok(Shot { pixels, console, width: side("width").max(1), height: side("height").max(1) })
}

fn appearance(s: &State) -> &'static str { if s.theme.raise_mix > 0.0 { "dark" } else { "light" } }

/// This window's theme as the variables a page may be sent, in the web's own fonts (the page is drawn by a browser).
fn theme_vars(s: &State) -> Vec<(&'static str, String)> {
    let t = &s.theme;
    let mut vars: Vec<(&'static str, String)> = [
        ("--bg", t.bg), ("--surface", t.surface), ("--surface-2", t.surface_2), ("--border", t.border), ("--text", t.text),
        ("--text-2", t.text_2), ("--muted", t.muted), ("--accent", t.accent), ("--accent-hover", t.accent_hover), ("--accent-fg", t.accent_fg),
        ("--link", t.link), ("--ok", t.ok), ("--danger", t.danger), ("--warn", t.warn), ("--info", t.info),
        ("--orange", t.orange), ("--thinking", t.thinking),
    ]
    .into_iter()
    .map(|(name, color)| (name, color.hex()))
    .collect();
    vars.push(("--font-sans", r#""Inter", system-ui, sans-serif"#.into()));
    vars.push(("--font-mono", r#""JetBrains Mono", ui-monospace, monospace"#.into()));
    vars
}

/// Decode the bytes the image store returns into Rune pixels. Only a server-issued image id
/// is retained by `fetch_image`; this only decodes validated server-returned raster bytes.
fn decode_png(bytes: &[u8]) -> Result<(u32, u32, Pixels), String> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().map_err(|e| format!("The preview image could not be decoded: {e}"))?;
    let mut buf = vec![0; reader.output_buffer_size().ok_or("The preview image is too large")?];
    let info = reader.next_frame(&mut buf).map_err(|e| format!("The preview image could not be read: {e}"))?;
    let data = &buf[..info.buffer_size()];
    let mut rgba = Vec::with_capacity((info.width as usize) * (info.height as usize) * 4);
    match info.color_type {
        png::ColorType::Rgba => rgba.extend_from_slice(data),
        png::ColorType::Rgb => for px in data.chunks_exact(3) { rgba.extend_from_slice(&[px[0], px[1], px[2], 255]); },
        png::ColorType::Grayscale => for g in data { rgba.extend_from_slice(&[*g, *g, *g, 255]); },
        png::ColorType::GrayscaleAlpha => for px in data.chunks_exact(2) { rgba.extend_from_slice(&[px[0], px[0], px[0], px[1]]); },
        png::ColorType::Indexed => return Err("The preview image is not a raster the renderer can draw".into()),
    }
    if rgba.len() != (info.width as usize) * (info.height as usize) * 4 || rgba.is_empty() {
        return Err("The preview image was empty".into());
    }
    Ok((info.width, info.height, Pixels::from_rgba(info.width, info.height, rgba)))
}

// ---- pinning ----

/// Where this chat's pages may be pinned: its bot (from the overview row its native session
/// names) first, then the bot's live rooms (`awui_view::rendered_page::pin_targets`). An ordinary
/// chat, or a team list that has not loaded, has no targets and the frame draws no pin menu.
pub fn pin_targets(s: &State) -> Vec<awui_view::rendered_page::PinTarget> {
    let Some(session) = s.session.as_ref() else { return Vec::new() };
    let native = session.value.get("sessionId").and_then(serde_json::Value::as_str).unwrap_or("");
    let bot_id = s.sessions.sessions.iter().find(|row| row.id == native).and_then(|row| row.bot.as_deref());
    let Some(bot_id) = bot_id else { return Vec::new() };
    let Some(bots) = s.team.bots.as_ref() else { return Vec::new() };
    let Some(bot) = bots.iter().find(|bot| bot.id == bot_id) else { return Vec::new() };
    awui_view::rendered_page::pin_targets(Some(bot), s.team.rooms.as_deref().unwrap_or(&[]))
}

/// Pin this chat's page to one bot or room target: first read the owner's pins, so a render that is already a version of
/// a pin opens that page instead of duplicating it (`PageActionProvider`'s open), else `POST /api/pages`. One bounded
/// worker, whose answered page opens in the dialog.
fn pin_page(s: &mut State, render_id: &str, target: rendered_page::PinTarget) {
    if s.render_ui.pin_busy || s.render_rx.is_some() { return; }
    s.render_ui.pin_of = Some(render_id.to_string());
    (s.render_ui.note, s.render_ui.error) = (None, None);
    let Some(session) = s.session.as_ref() else {
        s.render_ui.error = Some("Open a chat first: a page pins from its own chat.".into());
        return;
    };
    let (client, chat_id) = session.action_client();
    let render_id = render_id.to_string();
    s.render_ui.pin_busy = true;
    let (tx, rx) = std::sync::mpsc::channel();
    s.render_rx = Some(rx);
    std::thread::spawn(move || {
        let run = || -> PinReply {
            let list = client.team_pages(target.kind, &target.id).map_err(|e| e.to_string())?;
            let existing = list.get("pages").and_then(serde_json::Value::as_array).and_then(|rows| {
                rows.iter().find(|row| {
                    row.get("versions").and_then(serde_json::Value::as_array)
                        .is_some_and(|versions| versions.iter().any(|v| v.get("id").and_then(serde_json::Value::as_str) == Some(render_id.as_str())))
                }).cloned()
            });
            let page = match existing {
                Some(page) => page,
                None => client.pin_page(target.kind, &target.id, &chat_id, &render_id).map_err(|e| e.to_string())?,
            };
            Ok((target.label.clone(), Some(page)))
        };
        let _ = tx.send(run());
    });
}

fn receive_pin(s: &mut State) -> bool {
    let Some(rx) = &s.render_rx else { return false };
    let reply = match rx.try_recv() {
        Ok(reply) => reply,
        Err(TryRecvError::Empty) => return false,
        Err(TryRecvError::Disconnected) => Err("The page could not be pinned".into()),
    };
    s.render_rx = None;
    let page = reply.as_ref().ok().and_then(|(_, page)| page.clone());
    s.render_ui.apply_pin(reply);
    if let Some(page) = page { crate::pinned_page_ui::open_value(s, &page); }
    true
}

// ---- the view ----

/// The pages a turn rendered, above its answer as on the web, one under another.
pub fn pages(s: &State, turn: &Turn) -> El {
    let chat_id = s.session.as_ref().map_or(turn.id.as_str(), |session| session.chat_id.as_str());
    let width = column_width(s);
    col().key(format!("pages-{}", turn.id)).w_full().gap(16.0).children(turn.pages.iter().map(|page| card(s, chat_id, page, width)))
}

/// One page: its title with what can be done with it (Pin page where the chat's bot gives it targets, Refresh, Open in
/// browser), its picture, and what it printed once the person has asked for a fresh one.
fn card(s: &State, chat_id: &str, render: &HtmlRenderRef, width: f32) -> El {
    let t = &s.theme;
    let id = &render.id;
    let path = chat_page_path(chat_id, id);
    let page = s.render_ui.pages.get(&path);
    let title = rendered_page::page_title(&render.title);
    let targets = pin_targets(s);
    let pin_open = s.render_ui.pin_for.as_deref() == Some(id.as_str());
    // The row's own glyph and words sit on the frame's edges: it has no box of its own to inset from.
    let mut tools = row().key("render-tools").w_full().gap(4.0).center_y()
        .child(text(title.clone()).key("render-title").font(theme::small()).color(t.muted).truncate().grow(1.0).min_w(0.0));
    if !targets.is_empty() {
        let render_id = id.clone();
        tools = tools.child(tool(s, format!("render-pin-{id}"), None, "Pin page", move |st: &mut State, _| {
            st.render_ui.pin_for = if st.render_ui.pin_for.as_deref() == Some(render_id.as_str()) { None } else { Some(render_id.clone()) };
        }).expanded(pin_open));
    }
    let again = path.clone();
    tools = tools.child(tool(s, format!("render-refresh-{id}"), Some(icons::REFRESH), "Refresh", move |st, _| refresh(st, &again)).opacity(if page.is_some_and(|page| page.busy) { 0.45 } else { 1.0 }));
    let live = path.clone();
    tools = tools.child(tool(s, format!("render-open-{id}"), Some(icons::NEW_TAB), "Open in browser", move |st, tx| open_live(st, tx, &live)));
    let mut column = col().key(format!("render-page-{id}")).w_full().gap(8.0).child(tools);
    if pin_open && !targets.is_empty() {
        // The pin menu stands in the frame's own column (the web's anchored `page-pin-menu` rows):
        // one `Pin to <label>` row per target, on the menu rows' 36 px pitch.
        let mut menu = col().key(format!("render-pin-menu-{id}")).w_full().radius(12.0).clip_rounded(12.0).fill(t.card()).border(1.0, t.hairline()).py(6.0).role("menu").label(format!("Pin {title} to"));
        for (i, target) in targets.iter().enumerate() {
            let (render_id, place) = (id.clone(), target.clone());
            menu = menu.child(
                row().key(format!("render-pin-to-{i}")).w_full().h(36.0).px(12.0).gap(8.0).center_y().role("menuitem").label(format!("Pin to {}", target.label)).focusable(true).hover(t.hover())
                    .opacity(if s.render_ui.pin_busy { 0.45 } else { 1.0 })
                    .on_press(move |st: &mut State| pin_page(st, &render_id, place.clone()))
                    .child(text(format!("Pin to {}", target.label)).font(theme::small()).color(t.text_2).truncate().grow(1.0).min_w(0.0)),
            );
        }
        column = column.child(menu);
    }
    if s.render_ui.pin_of.as_ref().is_none_or(|of| of == id) {
        if let Some(error) = &s.render_ui.error {
            column = column.child(github_ui::notice(t, &format!("render-error-{id}"), error, t.danger));
        } else if let Some(note) = &s.render_ui.note {
            column = column.child(text(note.clone()).key(format!("render-pin-note-{id}")).role("status").font(theme::small()).color(t.muted));
        }
    }
    column = column.child(frame(s, &path, id, &render.title, render.height, render.heights.as_deref(), width));
    if let Some(shot) = page.filter(|page| page.asked && !page.busy).and_then(|page| page.shot.as_ref()).filter(|shot| !shot.console.is_empty()) {
        column = column.child(
            col().key(format!("render-console-{id}")).w_full().radius(12.0).clip_rounded(12.0).border(1.0, t.hairline()).fill(t.code_bg()).px(12.0).py(8.0).gap(1.0)
                .children(shot.console.iter().enumerate().take(20).map(|(i, line)| {
                    text(line.clone()).key(format!("render-console-line-{i}")).font(theme::mono_small()).color(t.muted).wrap()
                })),
        );
    }
    column
}

/// One of a page's quiet buttons; on a phone column one with a glyph is that glyph, its words staying its name.
fn tool(s: &State, key: String, glyph: Option<crate::icons::Glyph>, label: &str, act: impl Fn(&mut State, &mut rune::Tx) + 'static) -> El {
    let t = &s.theme;
    if let Some(glyph) = glyph.filter(|_| narrow()) {
        return crate::ui::icon_button(key, glyph, label, t.muted, t).on_press(act);
    }
    let button = Button::new(label.to_string()).variant(ButtonVariant::Ghost).control_size(ControlSize::Small).on_press(act).build(&s.kit).key(key.clone());
    crate::ripple::on(button, &key, 8.0, t.text, 0.12)
}

/// The bordered frame a page stands in: its picture, the wait for one at the height the page was measured at, or why there
/// is none. The picture carries the page to its edges, as the web's frame does.
pub fn frame(s: &State, path: &str, id: &str, title: &str, height: f64, heights: Option<&[[f64; 2]]>, width: f32) -> El {
    let t = &s.theme;
    let page = s.render_ui.pages.get(path);
    let inner = if let Some(shot) = page.and_then(|page| page.shot.as_ref()) {
        let live = path.to_string();
        el().key(format!("render-shot-{id}")).w_full().h((width - 2.0 * EDGE) * shot.height as f32 / shot.width as f32).role("img").label(rendered_page::preview_alt(title))
            .pixels_fit(&shot.pixels, SurfaceFit::Fit)
            .on_press(move |st: &mut State, tx: &mut rune::Tx| open_live(st, tx, &live))
            .transition(rune::Transition::opacity())
    } else if let Some(error) = page.and_then(|page| page.error.as_ref()) {
        let again = path.to_string();
        col().key(format!("render-failed-{id}")).w_full().px(12.0).py(12.0).gap(8.0).role("alert")
            .child(text("This page could not be drawn here").font(theme::small()).color(t.text_2))
            .child(text(error.clone()).font(theme::small()).color(t.muted).wrap())
            .child(row().child(Button::new("Try again").variant(ButtonVariant::Outline).control_size(ControlSize::Small).on_press(move |st: &mut State| refresh(st, &again)).build(&s.kit).key(format!("render-again-{id}"))))
    } else {
        el().key(format!("render-loading-{id}")).w_full().h(rendered_page::empty_frame_height(height, heights, f64::from(width)) as f32 - 2.0 * EDGE).center()
            .child(row().key("render-loading").gap(8.0).center_y().role("status")
                .child(crate::indicator::indicator(icon("render-rays", icons::RAYS, 12.0, t.accent), rune::LoopSpec::rotation(2.6)))
                .child(text("Drawing the page…").font(theme::small()).color(t.muted)))
    };
    el().key(format!("render-frame-{id}")).w_full().radius(12.0).clip_rounded(12.0).border(1.0, t.hairline()).padding(EDGE).fill(t.bg).child(inner)
}

/// Take a page's picture again, now.
fn refresh(s: &mut State, path: &str) {
    let page = s.render_ui.pages.entry(path.to_string()).or_default();
    if page.busy { return; }
    (page.again, page.asked) = (true, true);
}

/// Open the live page in the person's browser, in this window's theme.
pub fn open_live(s: &mut State, tx: &mut rune::Tx, path: &str) {
    let Some(base) = s.session.as_ref().map(|session| session.base.clone()) else { return };
    let url = rendered_page::live_url(&base, path, appearance(s), &theme_vars(s));
    if let Err(error) = tx.open_url(&url) {
        s.render_ui.pin_of = None;
        s.render_ui.error = Some(format!("Could not open the page: {error}"));
    }
}

// ---- the stills ----

/// What a still's page is.
#[derive(Clone, Copy, PartialEq)]
pub enum Still { Loading, Drawn, Failed }

/// The still's page (`rendered-page` scenes): a bot chat whose page can be pinned, drawn through the real card. The wait
/// stands with the pin menu open.
pub fn scene(s: &mut State, still: Still) {
    const RECORD: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/src/scenes/rendered-page.json"));
    s.load_record(RECORD);
    // The session carries the same record: poll re-folds a session's value, so a thinner one
    // would empty the transcript the still is meant to show.
    s.session = Some(crate::session::Session::recorded("http://127.0.0.1:4783/", "chat-a", serde_json::from_str(RECORD).expect("the scene record is JSON")));
    s.sessions.sessions = vec![awui_view::session_groups::ProjectSession { id: "fake:chat-a".into(), bot: Some("atlas".into()), ..Default::default() }];
    s.team.bots = Some(vec![awui_view::session_groups::BotProfile { id: "atlas".into(), name: "Atlas".into(), ..Default::default() }]);
    s.team.rooms = Some(vec![awui_view::dashboard::RoomSummary { id: "room-launch".into(), name: "Launch room".into(), bot_ids: vec!["atlas".into()], ..Default::default() }]);
    const ID: &str = "0123456789abcdef0123456789abcdef";
    let page = s.render_ui.pages.entry(chat_page_path("chat-a", ID)).or_default();
    match still {
        Still::Loading => s.render_ui.pin_for = Some(ID.into()),
        Still::Failed => page.error = Some("HTML preview is unavailable: no Chromium-family browser was found on the server".into()),
        Still::Drawn => {
            page.asked = true;
            page.shot = Some(sample_shot());
        }
    }
    s.render_ui.epoch += 1;
    s.scene_into = Some(("transcript".into(), "pages-u1".into()));
}

/// A drawn page for the stills: a small bar chart.
pub(crate) fn sample_shot() -> Shot {
    let (w, h) = (640u32, 400u32);
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    let bars = [(70u32, 150u32), (190, 220), (310, 120), (430, 260)];
    for y in 0..h {
        for x in 0..w {
            let bar = bars.iter().any(|(bx, bh)| x >= *bx && x < bx + 80 && y >= 330 - *bh && y < 330);
            let px = if y < 44 { [70, 60, 110, 255] } else if bar { [99, 170, 140, 255] } else if y == 330 { [90, 96, 108, 255] } else if y > 340 { [44, 48, 58, 255] } else { [30, 33, 42, 255] };
            rgba.extend_from_slice(&px);
        }
    }
    Shot { pixels: Pixels::from_rgba(w, h, rgba), console: vec!["chart ready".into(), "rendered in 42 ms".into()], width: w, height: h }
}

/// Put a drawn page in the state for another module's still or test.
pub(crate) fn seed(s: &mut State, path: &str, shot: Shot) {
    s.render_ui.pages.entry(path.to_string()).or_default().shot = Some(shot);
    s.render_ui.epoch += 1;
}

#[cfg(test)]
mod tests {
    use super::*;

    const PATH: &str = "/api/chats/chat-a/html-render/page-a";
    const WIDTH: f32 = 760.0;

    fn shot() -> Shot { Shot { pixels: Pixels::from_rgba(1, 1, vec![255, 0, 0, 255]), console: vec!["chart ready".into()], width: 758, height: 400 } }

    fn runtime(state: State, size: (f32, f32)) -> rune::Runtime<State> {
        let mut runtime = rune::Runtime::new(state, |s: &State, cx: &mut rune::Cx<State>| card(s, "chat-a", &page(), cx.window_size().0), size, rune::Env::new(true, 1.0));
        runtime.frame(0.0);
        runtime
    }

    fn height_of(runtime: &rune::Runtime<State>, key: &str) -> Option<f32> {
        runtime.elements().into_iter().find(|e| e.key.as_deref() == Some(key)).map(|e| e.rect[3])
    }

    fn bot_state(base: &str) -> State {
        let mut state = State::new();
        state.session = Some(crate::session::Session::recorded(base, "chat-a", serde_json::json!({"chatId": "chat-a", "sessionId": "fake:chat-a"})));
        state.sessions.sessions = vec![awui_view::session_groups::ProjectSession { id: "fake:chat-a".into(), bot: Some("atlas".into()), ..Default::default() }];
        state.team.bots = Some(vec![awui_view::session_groups::BotProfile { id: "atlas".into(), name: "Atlas".into(), ..Default::default() }]);
        state.team.rooms = Some(vec![awui_view::dashboard::RoomSummary { id: "room-launch".into(), name: "Launch room".into(), bot_ids: vec!["atlas".into()], ..Default::default() }]);
        state
    }

    fn page() -> HtmlRenderRef {
        HtmlRenderRef { id: "page-a".into(), title: "Quarterly chart".into(), height: 520.0, heights: Some(vec![[728.0, 520.0]]), extra: Default::default() }
    }

    fn all_texts(runtime: &rune::Runtime<State>) -> Vec<String> {
        runtime.elements().iter().filter_map(|e| e.text.clone()).collect()
    }

    #[test]
    fn a_picture_is_taken_once_and_again_only_for_a_change_that_stands() {
        let mut ui = RenderState::default();
        let (wide, thin) = (Stamp { width: 760, look: 1 }, Stamp { width: 500, look: 1 });
        assert!(ui.due(PATH, wide, 1.0), "a page in view with no picture");
        ui.begin(PATH, wide);
        assert!(!ui.due(PATH, wide, 1.2), "one is already on its way");
        ui.land(PATH, Ok(shot()), 2.0);
        assert!(!ui.due(PATH, wide, 3.0));
        assert!(!ui.waiting(), "a drawn page asks for no frames");
        // A window being dragged is many widths; only the one it stops at is drawn, over the old picture.
        assert!(!ui.due(PATH, Stamp { width: 600, look: 1 }, 4.0));
        assert!(!ui.due(PATH, thin, 4.5));
        assert!(ui.waiting());
        assert!(!ui.due(PATH, thin, 5.0));
        assert!(ui.due(PATH, thin, 5.2));
        assert!(ui.pages[PATH].shot.is_some());
        // Back to the drawn width before that: nothing to do.
        assert!(!ui.due(PATH, wide, 6.0));
        assert!(!ui.waiting());
    }

    #[test]
    fn a_failure_waits_for_the_person() {
        let mut state = bot_state("http://127.0.0.1:4783/");
        let stamp = Stamp { width: 760, look: 1 };
        state.render_ui.begin(PATH, stamp);
        state.render_ui.land(PATH, Err("no browser was found".into()), 1.0);
        assert!(!state.render_ui.due(PATH, stamp, 60.0), "never retried by itself");
        let mut runtime = runtime(state, (WIDTH, 560.0));
        assert!(all_texts(&runtime).iter().any(|text| text == "no browser was found"));
        runtime.click("render-again-page-a");
        assert!(runtime.state.render_ui.due(PATH, stamp, 61.0));
    }

    #[test]
    fn the_pictures_seen_longest_ago_are_let_go() {
        let mut ui = RenderState::default();
        for i in 0..KEPT + 2 {
            let path = format!("page-{i}");
            ui.due(&path, Stamp { width: 1, look: 1 }, i as f64 * 10.0);
            ui.land(&path, Ok(shot()), i as f64 * 10.0);
        }
        assert_eq!(ui.pages.len(), KEPT);
        assert!(!ui.pages.contains_key("page-0") && !ui.pages.contains_key("page-1"));
        // All in view at once: none is dropped, or it would be taken again for ever.
        let mut ui = RenderState::default();
        for i in 0..KEPT + 2 { ui.due(&format!("page-{i}"), Stamp { width: 1, look: 1 }, 5.0); }
        for i in 0..KEPT + 2 { ui.land(&format!("page-{i}"), Ok(shot()), 5.0); }
        assert_eq!(ui.pages.len(), KEPT + 2);
    }

    #[test]
    fn the_wait_stands_at_the_pages_height_and_its_picture_at_the_pictures() {
        let runtime_wait = runtime(bot_state("http://127.0.0.1:4783/"), (WIDTH, 700.0));
        assert_eq!(height_of(&runtime_wait, "render-frame-page-a"), Some(520.0), "the page's measured height");
        let texts = all_texts(&runtime_wait);
        for words in ["Quarterly chart", "Drawing the page…", "Pin page", "Refresh", "Open in browser"] { assert!(texts.iter().any(|text| text == words), "{words}: {texts:?}"); }
        let mut state = bot_state("http://127.0.0.1:4783/");
        seed(&mut state, PATH, shot());
        let mut drawn = runtime(state, (WIDTH, 700.0));
        assert_eq!(height_of(&drawn, "render-shot-page-a"), Some(400.0), "the picture's own shape at the frame's width");
        assert!(!all_texts(&drawn).iter().any(|text| text == "chart ready"), "what a page prints is for who asks");
        drawn.click("render-refresh-page-a");
        drawn.frame(1.0 / 60.0);
        assert!(all_texts(&drawn).iter().any(|text| text == "chart ready"));
    }

    #[test]
    fn open_in_browser_and_the_picture_open_the_live_page_in_this_theme() {
        let mut state = bot_state("http://127.0.0.1:4783/");
        seed(&mut state, PATH, shot());
        let mut runtime = runtime(state, (WIDTH, 700.0));
        for key in ["render-open-page-a", "render-shot-page-a"] {
            runtime.click(key);
            runtime.frame(1.0 / 60.0);
            let urls = runtime.take_url_requests();
            assert_eq!(urls.len(), 1, "{key}");
            assert!(urls[0].starts_with("http://127.0.0.1:4783/api/chats/chat-a/html-render/page-a#awui-theme=%7B"), "{}", urls[0]);
        }
        assert!(runtime.state.render_ui.error.is_none());
    }

    #[test]
    fn an_ordinary_chat_has_no_pin_menu() {
        let mut state = bot_state("http://127.0.0.1:4783/");
        state.sessions.sessions = vec![awui_view::session_groups::ProjectSession { id: "fake:chat-a".into(), ..Default::default() }];
        assert!(!all_texts(&runtime(state, (WIDTH, 400.0))).iter().any(|text| text == "Pin page"));
    }

    #[test]
    fn pinning_posts_the_pages_owner_to_the_server_and_notes_it() {
        use std::io::Write;
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            // First the owner's pins are read, so an already-pinned render opens instead
            // of duplicating; with none pinned, the pin POST follows.
            let (mut socket, _) = listener.accept().unwrap();
            let text = request(&mut socket);
            assert!(text.starts_with("GET /api/team-pages/bot/atlas "), "{text}");
            let body = r#"{"pages":[]}"#;
            socket.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).unwrap();
            let (mut socket, _) = listener.accept().unwrap();
            let text = request(&mut socket);
            assert!(text.starts_with("POST /api/pages "), "{text}");
            let parsed: serde_json::Value = serde_json::from_str(text.split("\r\n\r\n").nth(1).unwrap()).unwrap();
            assert_eq!(parsed, serde_json::json!({"owner": {"kind": "bot", "id": "atlas"}, "chatId": "chat-a", "renderId": "page-a"}));
            let body = r#"{"owner":{"kind":"bot","id":"atlas"},"renderId":"page-a","title":"Quarterly chart","versions":[{"id":"page-a","title":"Quarterly chart","height":520,"at":1,"source":"chat"}],"createdAt":1,"updatedAt":1,"guests":[]}"#;
            socket.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).unwrap();
        });
        let state = bot_state(&base);
        let mut runtime = rune::Runtime::new(state, |s: &State, _cx: &mut rune::Cx<State>| card(s, "chat-a", &page(), WIDTH), (760.0, 560.0), rune::Env::new(true, 1.0));
        runtime.frame(0.0);
        runtime.click("render-pin-page-a");
        runtime.frame(1.0 / 60.0);
        let texts = all_texts(&runtime);
        assert!(texts.iter().any(|text| text == "Pin to Atlas"), "the menu names the bot: {texts:?}");
        assert!(texts.iter().any(|text| text == "Pin to Launch room"), "then the bot's rooms: {texts:?}");
        runtime.click("render-pin-to-0");
        // Fold the reply in through `update`, so the runtime redraws what it changes.
        for _ in 0..200 {
            let mut done = false;
            runtime.update(|s, _tx| done = receive_pin(s));
            if done { break; }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        runtime.frame(1.0 / 60.0);
        assert_eq!(runtime.state.render_ui.note.as_deref(), Some("Pinned to Atlas"));
        let texts = all_texts(&runtime);
        assert!(texts.iter().any(|text| text == "Pinned to Atlas"), "the note stands under the tools: {texts:?}");
        // The answered page opens the pinned-page dialog (`PageActionProvider`).
        assert_eq!(runtime.state.pinned_page.page.as_ref().map(|page| page.title.as_str()), Some("Quarterly chart"));
        server.join().unwrap();
    }

    #[test]
    fn the_scene_record_folds_to_a_turn_with_its_page() {
        let mut state = State::new();
        state.load_record(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/src/scenes/rendered-page.json")));
        assert_eq!(state.turns.len(), 1, "one prompt, one turn");
        let pages: Vec<_> = state.turns[0].pages.iter().map(|page| (page.id.as_str(), page.title.as_str())).collect();
        assert_eq!(pages, [("0123456789abcdef0123456789abcdef", "Quarterly chart")]);
        let rows = state.row_index();
        let parts: Vec<_> = (0..rows.row_count()).filter_map(|i| rows.row(i)).map(|(_, part)| part).collect();
        assert_eq!(parts, [Part::Prompt, Part::Process, Part::Pages, Part::Answer, Part::Tail], "above the answer, as on the web");
        // The turn arriving is news; another of its rows is not, until one is a page to draw.
        assert!(seen(&mut state, 0..1));
        assert!(!seen(&mut state, 0..2));
        assert!(seen(&mut state, 1..4));
    }

    #[test]
    fn at_phone_width_every_tool_stays_inside_the_frame_row() {
        crate::ui::set_window_width(390.0);
        let runtime = runtime(bot_state("http://127.0.0.1:4783/"), (390.0, 560.0));
        let elements = runtime.elements();
        for (key, name) in [("render-pin-page-a", "Pin page"), ("render-refresh-page-a", "Refresh"), ("render-open-page-a", "Open in browser")] {
            let el = elements.iter().find(|e| e.key.as_deref() == Some(key)).unwrap_or_else(|| panic!("{key} is drawn"));
            assert!(el.rect[0] >= 0.0 && el.rect[0] + el.rect[2] <= 390.5, "{key} at {:?}", el.rect);
            if key != "render-pin-page-a" { assert_eq!(el.label.as_deref(), Some(name), "a glyph keeps its words as its name"); }
        }
        assert!(!elements.iter().any(|e| e.text.as_deref() == Some("Open in browser")), "no worded label to cut mid-word");
    }

    #[test]
    fn every_variable_sent_is_on_the_servers_allow_list() {
        let vars = theme_vars(&State::new());
        assert_eq!(vars.len(), THEME_VAR_NAMES.len());
        for (name, value) in vars { assert!(THEME_VAR_NAMES.contains(&name) && !value.contains([';', '{', '}']), "{name}: {value}"); }
    }

    // The one real roundtrip: a scripted HTTP server speaking the routes' recorded shapes, the shared client on top, over
    // real bytes.
    #[test]
    fn a_page_is_drawn_by_the_server_and_its_picture_fetched() {
        use std::io::Write;
        let png = sample_png();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            let text = request(&mut socket);
            assert!(text.starts_with("POST /api/chats/chat%2Fone/html-render/ren1/preview "), "{text}");
            let parsed: serde_json::Value = serde_json::from_str(text.split("\r\n\r\n").nth(1).unwrap()).unwrap();
            assert_eq!(parsed["appearance"], "dark");
            assert_eq!(parsed["theme"]["--bg"], "#0e1014");
            assert_eq!((&parsed["width"], &parsed["scale"]), (&serde_json::json!(700), &serde_json::json!(2.0)));
            let body = serde_json::json!({"id": "img1", "url": "/api/images/img1", "console": ["page log"], "width": 700, "height": 1400}).to_string();
            socket.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).unwrap();
            let (mut socket, _) = listener.accept().unwrap();
            let text = request(&mut socket);
            assert!(text.starts_with("GET /api/images/img1 "), "{text}");
            socket.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", png.len()).as_bytes()).unwrap();
            socket.write_all(&png).unwrap();
        });
        let client = Client::new(base.as_str()).unwrap();
        let shot = capture(&client, &chat_page_path("chat/one", "ren1"), "dark", &[("--bg", "#0e1014".to_string())], 700).unwrap();
        assert_eq!((shot.width, shot.height), (700, 1400));
        assert_eq!(shot.console, ["page log"]);
        server.join().unwrap();
    }

    #[test]
    fn a_body_that_is_no_picture_is_a_failure_not_a_blank_frame() {
        assert!(decode_png(b"not a picture").is_err());
    }

    fn request(socket: &mut std::net::TcpStream) -> String {
        use std::io::Read;
        socket.set_read_timeout(Some(std::time::Duration::from_secs(5))).unwrap();
        let mut input = Vec::new();
        let mut chunk = [0u8; 8192];
        let end = loop {
            let count = socket.read(&mut chunk).expect("request bytes");
            assert!(count > 0);
            input.extend_from_slice(&chunk[..count]);
            let Some(split) = input.windows(4).position(|window| window == b"\r\n\r\n").map(|at| at + 4) else { continue };
            let len = String::from_utf8_lossy(&input[..split]).lines().find_map(|line| line.split_once(':').filter(|(name, _)| name.eq_ignore_ascii_case("content-length")).map(|(_, v)| v.trim().parse::<usize>().unwrap())).unwrap_or(0);
            break split + len;
        };
        while input.len() < end { let count = socket.read(&mut chunk).unwrap(); input.extend_from_slice(&chunk[..count]); }
        String::from_utf8(input[..end].to_vec()).unwrap()
    }

    /// A 1×2 red/green PNG, hand-assembled once so the roundtrip reads real bytes.
    fn sample_png() -> Vec<u8> {
        let mut out = Vec::new();
        let mut encoder = png::Encoder::new(&mut out, 1, 2);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(&[255, 0, 0, 255, 0, 255, 0, 255]).unwrap();
        drop(writer);
        out
    }
}
