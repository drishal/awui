//! The rendered-page preview (`HtmlRenderFrame.tsx`'s preview block): one owning chat's stored page,
//! captured by the server's own browser into its image store, shown as real raster pixels. The
//! "Check appearance" press POSTs this window's theme as bounded CSS variables — the exact body the
//! web caller sends — and the answer's image id is fetched through the shared client's `image`
//! route and decoded once. "Open in browser" goes through the sanctioned capture-then-open path;
//! there is never an arbitrary URL or an iframe.
//!
//! The window owns the state as its `render_ui` field, the same shape `github_ui` uses; this module
//! draws it and drives the shared client. Loading, the server's own refusals (a page no longer in
//! the chat, an unauthorized render) and a decode failure word themselves; nothing is invented.

use awui_client::Client;
use awui_view::turns::HtmlRenderRef;
use rune::{El, Pixels, SurfaceFit, TextEdit, col, el, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize};

use crate::ui::{icon, icons};
use crate::State;
use crate::github_ui;
use crate::theme;

/// The theme variables the web caller reads from `:root`'s computed styles (`THEME_VAR_NAMES`), the
/// server's own allow-list in `render_routes::valid_theme`.
pub const THEME_VAR_NAMES: [&str; 19] = ["--bg", "--surface", "--surface-2", "--border", "--text", "--text-2", "--muted", "--accent", "--accent-hover", "--link", "--ok", "--danger", "--warn", "--info", "--orange", "--thinking", "--font-sans", "--font-mono", "--accent-fg"];

/// What the preview pane keeps: the captured shot, what the page printed, and what is in flight.
pub struct RenderState {
    /// The last capture: its image (decoded once), the console lines, the viewport, and the
    /// appearance it was taken in.
    pub shot: Option<Shot>,
    /// "capture" or "image" while one of the calls is out.
    pub busy: Option<&'static str>,
    /// The server's own refusal or a decode failure, worded as it came.
    pub error: Option<String>,
    /// The scratch editor the runtime hands a focus race; records nothing.
    pub scratch: TextEdit,
    /// `(chat id, render id)` for the outstanding and most recently accepted capture. A new
    /// request supersedes the old one; no other chat's worker can replace this result.
    pub key: Option<(String, String)>,
    /// The render whose pin menu stands open, if any (the web's `PageFrameMenu` disclosure).
    pub pin_for: Option<String>,
    /// A pin request is out; its menu rows wait rather than racing a second pin.
    pub pin_busy: bool,
    /// The last pin's confirmation, worded from the target it named (the web opens the page
    /// dialog instead; the native client notes it in the frame's own row).
    pub note: Option<String>,
}

/// One finished capture: real raster pixels, the page's own console, and the viewport it took.
pub struct Shot {
    pub pixels: Pixels,
    pub console: Vec<String>,
    pub width: u32,
    pub height: u32,
    pub appearance: &'static str,
    /// The image store id returned by the server; never synthesized from the render id.
    pub image_id: String,
}

impl Default for RenderState {
    fn default() -> Self {
        RenderState { shot: None, busy: None, error: None, scratch: TextEdit::new(""), key: None, pin_for: None, pin_busy: false, note: None }
    }
}

/// What a worker sends back to the window, so `poll` folds it without a second dispatch.
pub enum RenderReply {
    /// The capture POST's answer: `{id,url,console,width,height}`; the image bytes follow.
    Captured(Result<CaptureRef, String>),
    /// The image bytes, decoded into real pixels on the worker.
    Image(Result<Shot, String>),
    /// A pin's answer: the label it pinned to and the pinned page the server answered
    /// (the page the dialog opens), or the server's refusal in its own words.
    Pinned(Result<(String, Option<serde_json::Value>), String>),
}

/// The capture answer's own shape, as `render_routes::preview` answers it.
pub struct CaptureRef {
    pub id: String,
    pub console: Vec<String>,
    pub width: u32,
    pub height: u32,
}

impl RenderState {
    /// Fold one worker reply into the state; pure, so the window's `poll` calls it directly.
    pub fn apply(&mut self, reply: RenderReply) -> bool {
        match reply {
            RenderReply::Captured(result) => {
                self.busy = Some("image");
                match result {
                    Ok(_) => true, // the image fetch is already out; the shot lands with it
                    Err(error) => {
                        self.busy = None;
                        self.shot = None;
                        self.error = Some(error);
                        true
                    }
                }
            }
            RenderReply::Image(result) => {
                self.busy = None;
                match result {
                    Ok(shot) => {
                        self.error = None;
                        self.shot = Some(shot);
                    }
                    Err(error) => {
                        self.shot = None;
                        self.error = Some(error);
                    }
                }
                true
            }
            RenderReply::Pinned(result) => {
                self.pin_busy = false;
                match result {
                    Ok((label, _)) => {
                        self.error = None;
                        self.pin_for = None;
                        self.note = Some(format!("Pinned to {label}"));
                    }
                    Err(error) => self.error = Some(error),
                }
                true
            }
        }
    }
}

// ---- the calls: one bounded call each, taking the window's client ----

/// Capture the owning chat's stored page: the exact body the web caller sends, this window's theme
/// as bounded variables over the active appearance.
pub fn capture(client: &Client, chat_id: &str, render_id: &str, appearance: &'static str, vars: &[(&str, String)]) -> Result<CaptureRef, String> {
    let theme = serde_json::json!(vars.iter().cloned().collect::<std::collections::BTreeMap<_, _>>());
    let value = client.render_preview(chat_id, render_id, &theme).map_err(|e| e.to_string())?;
    let id = value.get("id").and_then(serde_json::Value::as_str).unwrap_or("").to_string();
    if id.is_empty() { return Err("The server produced no image for this page".into()); }
    let console = value.get("console").and_then(serde_json::Value::as_array).map(|lines| lines.iter().filter_map(|line| line.as_str().map(str::to_string)).collect()).unwrap_or_default();
    let width = value.get("width").and_then(serde_json::Value::as_u64).unwrap_or(0) as u32;
    let height = value.get("height").and_then(serde_json::Value::as_u64).unwrap_or(0) as u32;
    Ok(CaptureRef { id, console, width, height })
}

/// Fetch one stored image by the capture's id and decode the real raster bytes; a non-PNG body is
/// a decode failure, never a fake frame.
pub fn fetch_image(client: &Client, id: &str, console: Vec<String>, width: u32, height: u32, appearance: &'static str) -> Result<Shot, String> {
    let bytes = client.image(id).map_err(|e| e.to_string())?;
    let (_, _, pixels) = decode_png(&bytes)?;
    Ok(Shot { pixels, console, width, height, appearance, image_id: id.to_string() })
}

// ---- the window's presses ----

/// "Check appearance": POST the capture, then fetch the image by its id, on one worker.
pub fn check_appearance(s: &mut State, render: &HtmlRenderRef) {
    if s.render_ui.busy.is_some() { return; }
    let Some(session) = s.session.as_ref() else {
        s.render_ui.error = Some("Open a chat first: a preview is one of this chat's own pages.".into());
        return;
    };
    let (client, chat_id) = (session.action_client().0, session.chat_id.clone());
    let appearance: &'static str = if s.theme.raise_mix > 0.0 { "dark" } else { "light" };
    let vars: Vec<(&'static str, String)> = theme_vars(s);
    let render_id = render.id.clone();
    s.render_ui.busy = Some("capture");
    s.render_ui.error = None;
    s.render_ui.note = None;
    s.render_ui.pin_for = None;
    s.render_ui.key = Some((session.chat_id.clone(), render.id.clone()));
    s.render_ui.shot = None;
    let key = s.render_ui.key.clone().expect("the capture key was just assigned");
    let (tx, rx) = std::sync::mpsc::channel();
    s.render_rx = Some(rx);
    std::thread::spawn(move || {
        // The capture and its image fetch are one worker: a failed capture words itself; a
        // failed fetch words the decode failure, so the busy state always clears.
        let reply = match capture(&client, &chat_id, &render_id, appearance, &vars) {
            Ok(reference) => match fetch_image(&client, &reference.id, reference.console.clone(), reference.width, reference.height, appearance) {
                Ok(shot) => RenderReply::Image(Ok(shot)),
                Err(error) => RenderReply::Image(Err(error)),
            },
            Err(error) => RenderReply::Captured(Err(error)),
        };
        let _ = tx.send((key, reply));
    });
}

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

/// Pin this chat's page to one bot or room target: first read the owner's pins, so a render
/// that is already a version of a pin opens that page instead of duplicating it
/// (`PageActionProvider`'s open), else `POST /api/pages`. One bounded worker, folded by
/// `receive` as `Pinned`, which opens the answered page's dialog. A capture already in
/// flight keeps the receiver.
pub fn pin_page(s: &mut State, chat_id: &str, render_id: &str, target: awui_view::rendered_page::PinTarget) {
    if s.render_ui.pin_busy || s.render_ui.busy.is_some() || s.render_rx.is_some() { return; }
    let Some(session) = s.session.as_ref() else {
        s.render_ui.error = Some("Open a chat first: a page pins from its own chat.".into());
        return;
    };
    let client = session.action_client().0;
    let (chat_id, render_id, label) = (chat_id.to_string(), render_id.to_string(), target.label.clone());
    s.render_ui.pin_busy = true;
    s.render_ui.key = Some((chat_id.clone(), render_id.clone()));
    let key = s.render_ui.key.clone().expect("the pin key was just assigned");
    let (tx, rx) = std::sync::mpsc::channel();
    s.render_rx = Some(rx);
    std::thread::spawn(move || {
        let reply = match client.team_pages(target.kind, &target.id) {
            Ok(list) => {
                let existing = list.get("pages").and_then(serde_json::Value::as_array)
                    .and_then(|rows| rows.iter().find(|row| {
                        row.get("versions").and_then(serde_json::Value::as_array)
                            .is_some_and(|versions| versions.iter().any(|v| v.get("id").and_then(serde_json::Value::as_str) == Some(render_id.as_str())))
                    }).cloned());
                match existing {
                    Some(page) => RenderReply::Pinned(Ok((label, Some(page)))),
                    None => match client.pin_page(target.kind, &target.id, &chat_id, &render_id) {
                        Ok(page) => RenderReply::Pinned(Ok((label, Some(page)))),
                        Err(error) => RenderReply::Pinned(Err(error.to_string())),
                    },
                }
            }
            Err(error) => RenderReply::Pinned(Err(error.to_string())),
        };
        let _ = tx.send((key, reply));
    });
}

/// This window's theme as the bounded variables the caller sends, in the server's own order.
fn theme_vars(s: &State) -> Vec<(&'static str, String)> {
    let t = &s.theme;
    [
        ("--bg", t.bg), ("--surface", t.surface), ("--surface-2", t.surface_2), ("--border", t.border), ("--text", t.text),
        ("--text-2", t.text_2), ("--muted", t.muted), ("--accent", t.accent), ("--accent-hover", t.accent_hover),
        ("--link", t.link), ("--ok", t.ok), ("--danger", t.danger), ("--warn", t.warn), ("--info", t.info),
        ("--orange", t.orange), ("--thinking", t.thinking),
    ]
    .into_iter()
    .map(|(name, color)| (name, color.hex()))
    .collect()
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

/// Fold a reply only if it still belongs to the page in flight. A worker for a request
/// that finished earlier must not replace this page or leave it stuck in its busy state.
pub fn receive_state(state: &mut RenderState, key: (&str, &str), reply: RenderReply) -> bool {
    if state.key.as_ref().is_none_or(|active| active.0 != key.0 || active.1 != key.1) { return false; }
    // A failed capture forgets its page (the shot is gone with the error); a finished one keeps
    // its key, so the card keeps drawing the shot it just took for that page.
    let failed = matches!(&reply, RenderReply::Captured(Err(_)) | RenderReply::Image(Err(_)));
    let changed = state.apply(reply);
    if failed && state.busy.is_none() { state.key = None; }
    changed
}

/// Fold one worker reply; the window's `poll` calls this each frame it holds a receiver.
pub fn receive(s: &mut State) -> bool {
    let Some(rx) = &s.render_rx else { return false };
    match rx.try_recv() {
        Ok((key, reply)) => {
            // A landed pin opens the answered page's dialog (`PageActionProvider`), but
            // only when the reply still belongs to the page in flight.
            let pinned_page = match &reply {
                RenderReply::Pinned(Ok((_, Some(page)))) => Some(page.clone()),
                _ => None,
            };
            let changed = receive_state(&mut s.render_ui, (&key.0, &key.1), reply);
            s.render_rx = None;
            if changed {
                if let Some(page) = pinned_page {
                    crate::pinned_page_ui::open_value(s, &page);
                }
            }
            changed
        }
        Err(std::sync::mpsc::TryRecvError::Empty) => false,
        Err(std::sync::mpsc::TryRecvError::Disconnected) => {
            s.render_rx = None;
            s.render_ui.busy = None;
            s.render_ui.key = None;
            true
        }
    }
}

// ---- the view ----

/// The page frame in the transcript's tool body (`HtmlRenderFrame.tsx`'s block, native form): the
/// tools row (Check appearance — Refresh once a shot exists — Pin page where the chat's bot gives
/// it targets, then Open in browser), the web's bordered 12 px frame holding the captured raster
/// at its own aspect, and the page's console under it. No live document stands in the frame: before
/// a capture the frame is its measured height (capped, `rendered_page::empty_frame_height`) with
/// the page's title centred in it.
pub fn card(s: &State, chat_id: &str, render: &HtmlRenderRef) -> El {
    let t = &s.theme;
    let capture_action = PaneAction::Capture { chat_id: chat_id.to_string(), render_id: render.id.clone() };
    let current = s.render_ui.key.as_ref().is_some_and(|key| key.0 == chat_id && key.1 == render.id);
    let busy = current && s.render_ui.busy.is_some();
    let shot = if current { s.render_ui.shot.as_ref() } else { None };
    let error = if current { s.render_ui.error.as_ref() } else { None };
    let note = if current { s.render_ui.note.as_ref() } else { None };
    let targets = pin_targets(s);
    let pin_open = s.render_ui.pin_for.as_deref() == Some(render.id.as_str());
    let title = awui_view::rendered_page::page_title(&render.title);
    let mut column = col().key(format!("render-preview-{}", render.id)).w_full().gap(8.0);
    let mut tools = row().key("render-preview-tools").w_full().gap(8.0).center_y();
    let capture_label = if busy { "Checking appearance…" } else if shot.is_some() { "Refresh" } else { "Check appearance" };
    let b = Button::new(capture_label)
        .variant(ButtonVariant::Ghost)
        .control_size(ControlSize::Small)
        .on_press(move |st: &mut State, tx: &mut rune::Tx| capture_action.clone().run(st, tx))
        .build(&s.kit)
        .key(format!("render-check-{}", render.id))
        .opacity(if s.render_ui.busy.is_some() { 0.45 } else { 1.0 });
    tools = tools.child(crate::ripple::on(b, &format!("render-check-{}", render.id), 8.0, t.text, 0.12));
    if !targets.is_empty() {
        let render_id = render.id.clone();
        let pin = Button::new("Pin page")
            .variant(ButtonVariant::Ghost)
            .control_size(ControlSize::Small)
            .on_press(move |st: &mut State| {
                st.render_ui.pin_for = if st.render_ui.pin_for.as_deref() == Some(render_id.as_str()) { None } else { Some(render_id.clone()) };
            })
            .build(&s.kit)
            .key(format!("render-pin-{}", render.id))
            .expanded(pin_open);
        tools = tools.child(crate::ripple::on(pin, &format!("render-pin-{}", render.id), 8.0, t.text, 0.12));
    }
    // On a phone column the tools pack left with no spacer and no dimensions, and Open
    // shrinks to its glyph (its name stays the accessible label): nothing is cut at the
    // card's right inset and no label ellipsises mid-word.
    let narrow_tools = crate::ui::window_width() < 500.0;
    if !narrow_tools {
        tools = tools.child(el().grow(1.0));
    }
    if let Some(shot) = shot {
        if !narrow_tools {
            tools = tools.child(text(format!("{} × {}", shot.width, shot.height)).font(theme::label()).color(t.muted));
        }
        let base = s.session.as_ref().filter(|session| session.chat_id == chat_id).map(|session| session.base.trim_end_matches('/')).unwrap_or("");
        let open = PaneAction::Open { url: format!("{base}/api/images/{}", shot.image_id) };
        if narrow_tools {
            let b = crate::ui::icon_button(format!("render-open-{}", render.id), icons::NEW_TAB, "Open in browser", t.muted, t)
                .on_press(move |st: &mut State, tx: &mut rune::Tx| open.clone().run(st, tx));
            tools = tools.child(crate::ripple::on(b, &format!("render-open-{}", render.id), 8.0, t.text, 0.12));
        } else {
            let b = Button::new("Open in browser")
                .variant(ButtonVariant::Ghost)
                .control_size(ControlSize::Small)
                .on_press(move |st: &mut State, tx: &mut rune::Tx| open.clone().run(st, tx))
                .build(&s.kit)
                .key(format!("render-open-{}", render.id));
            tools = tools.child(crate::ripple::on(b, &format!("render-open-{}", render.id), 8.0, t.text, 0.12));
        }
    }
    column = column.child(tools);
    if pin_open && !targets.is_empty() {
        // The pin menu stands in the frame's own column (the web's anchored `page-pin-menu` rows):
        // one `Pin to <label>` row per target, on the menu rows' 36 px pitch.
        let mut menu = col().key(format!("render-pin-menu-{}", render.id)).w_full().radius(12.0).clip_rounded(12.0).fill(t.card()).border(1.0, t.hairline()).py(6.0).role("menu").label(format!("Pin {title} to"));
        for (i, target) in targets.iter().enumerate() {
            let action = PaneAction::Pin { chat_id: chat_id.to_string(), render_id: render.id.clone(), target: target.clone() };
            menu = menu.child(
                row().key(format!("render-pin-to-{i}")).w_full().h(36.0).px(12.0).gap(8.0).center_y().role("menuitem").label(format!("Pin to {}", target.label)).focusable(true).hover(t.hover())
                    .opacity(if s.render_ui.pin_busy { 0.45 } else { 1.0 })
                    .on_press(move |st: &mut State, tx: &mut rune::Tx| action.clone().run(st, tx))
                    .child(text(format!("Pin to {}", target.label)).font(theme::small()).color(t.text_2).truncate().grow(1.0).min_w(0.0)),
            );
        }
        column = column.child(menu);
    }
    if let Some(error) = error {
        column = column.child(github_ui::notice(t, &format!("render-error-{}", render.id), error, t.danger));
    } else if let Some(note) = note {
        column = column.child(text(note.clone()).key(format!("render-pin-note-{}", render.id)).role("status").font(theme::small()).color(t.muted));
    }
    // The web's one frame box: bordered, 12 px radius, the page's measured height before a shot.
    let frame_w = (crate::ui::chat_col(s) - 46.0).max(200.0) as f64;
    let heights = render.heights.as_deref();
    let frame = |inner: El| el().key(format!("render-frame-{}", render.id)).w_full().radius(12.0).clip_rounded(12.0).border(1.0, t.hairline()).fill(t.bg).child(inner);
    if let Some(shot) = shot {
        // The captured page at its own aspect ratio: a real raster, never a re-render.
        column = column.child(frame(
            el().key(format!("render-shot-{}", render.id)).w_full().role("img").label(awui_view::rendered_page::preview_alt(&render.title))
                .pixels_fit(&shot.pixels, SurfaceFit::Fit)
                .transition(rune::Transition::opacity()),
        ));
        if !shot.console.is_empty() {
            column = column.child(
                col().key(format!("render-console-{}", render.id)).w_full().radius(12.0).clip_rounded(12.0).border(1.0, t.hairline()).fill(t.code_bg()).px(12.0).py(8.0).gap(1.0)
                    .children(shot.console.iter().enumerate().take(20).map(|(i, line)| {
                        text(line.clone()).key(format!("render-console-line-{i}")).font(theme::mono_small()).color(t.muted).wrap()
                    })),
            );
        }
    } else {
        let h = awui_view::rendered_page::empty_frame_height(render.height, heights, frame_w) as f32;
        let inner = if busy {
            el().key("render-frame-loading").w_full().h(h).center()
                .child(row().key("render-loading").gap(8.0).center_y().child(icon("render-rays", icons::RAYS, 12.0, t.accent).looping(rune::LoopSpec::rotation(2.6))).child(text("Capturing the page…").font(theme::small()).color(t.muted)))
        } else {
            el().key("render-frame-title").w_full().h(h).center()
                .child(text(title.clone()).key("render-frame-title-text").font(theme::small()).color(t.muted).px(12.0).truncate())
        };
        column = column.child(frame(inner));
    }
    column
}

/// The preview's own actions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PaneAction {
    Capture { chat_id: String, render_id: String },
    Pin { chat_id: String, render_id: String, target: awui_view::rendered_page::PinTarget },
    Open { url: String },
}

impl PaneAction {
    fn run(self, s: &mut State, tx: &mut rune::Tx) {
        match self {
            PaneAction::Capture { render_id, .. } => {
                let render = HtmlRenderRef { id: render_id, title: String::new(), height: 0.0, heights: None, extra: Default::default() };
                check_appearance(s, &render);
            }
            PaneAction::Pin { chat_id, render_id, target } => pin_page(s, &chat_id, &render_id, target),
            PaneAction::Open { url } => {
                if let Err(error) = tx.open_url(&url) {
                    s.render_ui.error = Some(format!("Could not open the captured page: {error}"));
                }
            }
        }
    }
}

/// The still's page (`rendered-page` scenes): a bot chat whose page can be pinned, drawn through
/// the real card. `shot` seeds the captured raster and its console; without it the empty frame
/// stands at its measured height with the pin menu open.
pub fn scene(s: &mut State, shot: bool) {
    const RECORD: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/src/scenes/rendered-page.json"));
    s.load_record(RECORD);
    // The session carries the same record: poll re-folds a session's value, so a thinner one
    // would empty the transcript the still is meant to show.
    s.session = Some(crate::session::Session::recorded("http://127.0.0.1:4783/", "chat-a", serde_json::from_str(RECORD).expect("the scene record is JSON")));
    s.sessions.sessions = vec![awui_view::session_groups::ProjectSession { id: "fake:chat-a".into(), bot: Some("atlas".into()), ..Default::default() }];
    s.team.bots = Some(vec![awui_view::session_groups::BotProfile { id: "atlas".into(), name: "Atlas".into(), ..Default::default() }]);
    s.team.rooms = Some(vec![awui_view::dashboard::RoomSummary { id: "room-launch".into(), name: "Launch room".into(), bot_ids: vec!["atlas".into()], ..Default::default() }]);
    let render = HtmlRenderRef { id: "0123456789abcdef0123456789abcdef".into(), title: "Quarterly chart".into(), height: 520.0, heights: Some(vec![[728.0, 520.0]]), extra: Default::default() };
    s.render_ui.key = Some(("chat-a".into(), render.id.clone()));
    s.render_ui.pin_for = Some(render.id.clone());
    if shot {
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
        s.render_ui.shot = Some(Shot { pixels: Pixels::from_rgba(w, h, rgba), console: vec!["chart ready".into(), "rendered in 42 ms".into()], width: w, height: h, appearance: "dark", image_id: "img1".into() });
    }
    for turn in &s.turns {
        if let Some(process) = &turn.process {
            if process.steps.iter().any(|step| matches!(step, crate::model::Step::Tool(call) if call.id == "call-render-1")) {
                s.open.insert(format!("proc-{}", process.id));
                s.open.insert("call-call-render-1".to_string());
            }
        }
    }
    s.scene_into = Some(("transcript".into(), "call-call-render-1".into()));
    let _ = render;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reference() -> CaptureRef {
        CaptureRef { id: "abc123".to_string(), console: vec!["hello".into()], width: 1280, height: 900 }
    }

    #[test]
    fn a_late_capture_from_another_page_cannot_poison_the_current_one() {
        let mut state = RenderState::default();
        state.key = Some(("chat-a".into(), "page-new".into()));
        state.busy = Some("capture");
        assert!(!receive_state(&mut state, ("chat-b", "page-old"), RenderReply::Captured(Err("late".into()))));
        assert_eq!(state.key, Some(("chat-a".into(), "page-new".into())));
        assert_eq!(state.busy, Some("capture"));
        assert_eq!(state.error, None);
        assert!(receive_state(&mut state, ("chat-a", "page-new"), RenderReply::Captured(Err("This page is not in the chat".into()))));
        assert_eq!(state.busy, None);
        assert!(state.key.is_none());
        assert_eq!(state.error.as_deref(), Some("This page is not in the chat"));
    }

    #[test]
    fn open_preview_in_browser_opens_the_capture_url_through_rune() {
        let mut state = State::new();
        state.session = Some(crate::session::Session::recorded("http://127.0.0.1:4783/", "chat-a", serde_json::json!({"chatId":"chat-a"})));
        let reference = HtmlRenderRef { id: "page-a".into(), title: String::new(), height: 0.0, heights: None, extra: Default::default() };
        state.render_ui.key = Some(("chat-a".into(), reference.id.clone()));
        state.render_ui.shot = Some(Shot { pixels: Pixels::from_rgba(1, 1, vec![255, 0, 0, 255]), console: Vec::new(), width: 800, height: 720, appearance: "light", image_id: "actual-image".into() });
        let mut runtime = rune::Runtime::new(state, |s: &State, _cx: &mut rune::Cx<State>| card(s, "chat-a", &HtmlRenderRef { id: "page-a".into(), title: String::new(), height: 0.0, heights: None, extra: Default::default() }), (760.0, 240.0), rune::Env::new(true, 1.0));
        runtime.frame(0.0);
        runtime.click("render-open-page-a");
        runtime.frame(1.0 / 60.0);
        assert_eq!(runtime.take_url_requests(), ["http://127.0.0.1:4783/api/images/actual-image"]);
        assert!(runtime.state.render_ui.error.is_none());
    }

    #[test]
    fn malformed_preview_image_clears_the_previous_shot() {
        let mut state = RenderState::default();
        state.busy = Some("image");
        state.key = Some(("chat-a".into(), "page-a".into()));
        state.shot = Some(Shot { pixels: Pixels::from_rgba(1, 1, vec![255, 0, 0, 255]), console: Vec::new(), width: 800, height: 720, appearance: "light", image_id: "outdated-picture".into() });
        assert!(receive_state(&mut state, ("chat-a", "page-a"), RenderReply::Image(Err("invalid image".into()))));
        assert!(state.key.is_none());
        assert_eq!(state.error.as_deref(), Some("invalid image"));
        assert!(state.busy.is_none());
        assert!(state.shot.is_none());
    }

    #[test]
    fn a_capture_ref_keeps_the_servers_own_shape() {
        let r = reference();
        assert_eq!(r.id, "abc123");
        assert_eq!(r.console, ["hello"]);
        assert_eq!((r.width, r.height), (1280, 900));
    }

    #[test]
    fn a_failed_capture_words_the_refusal_and_clears_the_busy() {
        let mut state = RenderState::default();
        state.busy = Some("image");
        state.apply(RenderReply::Captured(Err("render_missing: That page is not in this chat".into())));
        assert_eq!(state.busy, None);
        assert_eq!(state.error.as_deref(), Some("render_missing: That page is not in this chat"));
        assert!(state.shot.is_none());
    }

    #[test]
    fn a_failed_image_words_the_decode_failure_and_clears_the_busy() {
        let mut state = RenderState::default();
        state.busy = Some("image");
        state.apply(RenderReply::Image(Err("The preview image could not be decoded: bad".into())));
        assert_eq!(state.busy, None);
        assert_eq!(state.error.as_deref(), Some("The preview image could not be decoded: bad"));
        assert!(state.shot.is_none());
    }

    #[test]
    fn a_finished_shot_replaces_the_last_one_and_clears_the_error() {
        let mut state = RenderState::default();
        state.error = Some("stale".into());
        let pixels = Pixels::from_rgba(2, 2, vec![255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 0, 255]);
        state.apply(RenderReply::Image(Ok(Shot { pixels, console: vec![], width: 2, height: 2, appearance: "dark", image_id: "img1".into() })));
        let shot = state.shot.as_ref().unwrap();
        assert_eq!((shot.width, shot.height), (2, 2));
        assert_eq!(shot.appearance, "dark");
        assert_eq!(state.error, None);
        assert_eq!(state.busy, None);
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
    fn a_finished_shot_stays_on_its_page_and_the_button_becomes_refresh() {
        let mut state = RenderState::default();
        state.key = Some(("chat-a".into(), "page-a".into()));
        state.busy = Some("capture");
        let pixels = Pixels::from_rgba(1, 1, vec![255, 0, 0, 255]);
        assert!(receive_state(&mut state, ("chat-a", "page-a"), RenderReply::Image(Ok(Shot { pixels, console: vec!["chart ready".into()], width: 1, height: 1, appearance: "dark", image_id: "img1".into() }))));
        assert_eq!(state.key, Some(("chat-a".into(), "page-a".into())), "the shot's page keeps its key");
        let mut full = bot_state("http://127.0.0.1:4783/");
        full.render_ui = state;
        let mut runtime = rune::Runtime::new(full, |s: &State, _cx: &mut rune::Cx<State>| card(s, "chat-a", &page()), (760.0, 560.0), rune::Env::new(true, 1.0));
        runtime.frame(0.0);
        let texts = all_texts(&runtime);
        assert!(texts.iter().any(|text| text == "Refresh"), "after a capture the button refreshes: {texts:?}");
        assert!(texts.iter().any(|text| text == "chart ready"), "the console stands under the frame");
        assert!(runtime.elements().iter().any(|e| e.key.as_deref() == Some("render-frame-page-a")));
        assert!(runtime.elements().iter().any(|e| e.key.as_deref() == Some("render-shot-page-a")));
    }

    #[test]
    fn the_empty_frame_stands_at_its_measured_height_with_the_title() {
        let mut state = bot_state("http://127.0.0.1:4783/");
        state.render_ui.key = Some(("chat-a".into(), "page-a".into()));
        let mut runtime = rune::Runtime::new(state, |s: &State, _cx: &mut rune::Cx<State>| card(s, "chat-a", &page()), (760.0, 560.0), rune::Env::new(true, 1.0));
        runtime.frame(0.0);
        let frame = runtime.elements().into_iter().find(|e| e.key.as_deref() == Some("render-frame-page-a")).expect("the frame is drawn");
        // The measured height at the column width, capped for the empty frame (520 -> 320).
        assert_eq!(frame.rect[3], 320.0, "the empty frame caps at the measured height's bound: {:?}", frame.rect);
        assert!(all_texts(&runtime).iter().any(|text| text == "Quarterly chart"));
        assert!(all_texts(&runtime).iter().any(|text| text == "Check appearance"));
        assert!(all_texts(&runtime).iter().any(|text| text == "Pin page"), "a bot chat's frame offers the pin menu");
    }

    #[test]
    fn an_ordinary_chat_has_no_pin_menu() {
        let mut state = State::new();
        state.session = Some(crate::session::Session::recorded("http://127.0.0.1:4783/", "chat-a", serde_json::json!({"chatId": "chat-a", "sessionId": "fake:chat-a"})));
        state.sessions.sessions = vec![awui_view::session_groups::ProjectSession { id: "fake:chat-a".into(), ..Default::default() }];
        let mut runtime = rune::Runtime::new(state, |s: &State, _cx: &mut rune::Cx<State>| card(s, "chat-a", &page()), (760.0, 400.0), rune::Env::new(true, 1.0));
        runtime.frame(0.0);
        assert!(!all_texts(&runtime).iter().any(|text| text == "Pin page"));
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
        let mut runtime = rune::Runtime::new(state, |s: &State, _cx: &mut rune::Cx<State>| card(s, "chat-a", &page()), (760.0, 560.0), rune::Env::new(true, 1.0));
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
            runtime.update(|s, _tx| done = receive(s));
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
    fn the_scene_record_folds_to_the_render_call() {
        let mut state = State::new();
        state.load_record(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/src/scenes/rendered-page.json")));
        assert_eq!(state.turns.len(), 1, "one prompt, one turn");
        let call = state.turns[0].process.as_ref().expect("a process").steps.iter().find_map(|step| match step { crate::model::Step::Tool(call) => Some(call.clone()), _ => None }).expect("the render call");
        assert_eq!(call.id, "call-render-1");
        let item = crate::tool_body::call_item(&state, &state.turns[0], &call).expect("the typed item");
        let render = item.html_render.as_ref().expect("the page");
        assert_eq!((render.id.as_str(), render.title.as_str()), ("0123456789abcdef0123456789abcdef", "Quarterly chart"));
    }

    #[test]
    fn at_phone_width_every_tool_stays_inside_the_frame_row() {
        let mut state = bot_state("http://127.0.0.1:4783/");
        state.render_ui.key = Some(("chat-a".into(), "page-a".into()));
        state.render_ui.shot = Some(Shot { pixels: Pixels::from_rgba(1, 1, vec![255, 0, 0, 255]), console: Vec::new(), width: 640, height: 400, appearance: "dark", image_id: "img1".into() });
        crate::ui::set_window_width(390.0);
        let mut runtime = rune::Runtime::new(state, |s: &State, _cx: &mut rune::Cx<State>| card(s, "chat-a", &page()), (390.0, 560.0), rune::Env::new(true, 1.0));
        runtime.frame(0.0);
        let elements = runtime.elements();
        let preview = elements.iter().find(|e| e.key.as_deref() == Some("render-preview-page-a")).expect("the card");
        for key in ["render-check-page-a", "render-pin-page-a", "render-open-page-a"] {
            let el = elements.iter().find(|e| e.key.as_deref() == Some(key)).unwrap_or_else(|| panic!("{key} is drawn"));
            assert!(el.rect[0] >= preview.rect[0] && el.rect[0] + el.rect[2] <= preview.rect[0] + preview.rect[2] + 0.5, "{key} at {:?} leaves the card {:?}", el.rect, preview.rect);
        }
        assert!(!elements.iter().any(|e| e.text.as_deref() == Some("640 × 400")), "the dimensions give way at phone width");
        // Open shrinks to its glyph on the phone: no worded button to clip at the inset, and
        // the tools pack left instead of spacing across the row.
        let open_el = elements.iter().find(|e| e.key.as_deref() == Some("render-open-page-a")).expect("the open control");
        assert_eq!(open_el.label.as_deref(), Some("Open in browser"), "its accessible name keeps the words");
        assert!(!elements.iter().any(|e| e.text.as_deref() == Some("Open in browser")), "no worded label to cut mid-word");
        assert!(open_el.rect[0] + open_el.rect[2] < preview.rect[0] + preview.rect[2] - 60.0, "the tools pack left: {:?} in {:?}", open_el.rect, preview.rect);
    }

    #[test]
    fn the_theme_variables_are_the_servers_own_allow_list_in_order() {
        assert_eq!(THEME_VAR_NAMES.first(), Some(&"--bg"));
        assert_eq!(THEME_VAR_NAMES.get(5), Some(&"--text-2"));
        assert!(THEME_VAR_NAMES.contains(&"--font-mono"));
        assert_eq!(THEME_VAR_NAMES.len(), 19);
    }

    // The one real roundtrip: a scripted HTTP server speaking the routes' recorded shapes, the
    // shared client on top, one capture → image fetch sequence over real bytes.
    #[test]
    fn the_capture_image_sequence_roundtrips_over_real_http() {
        use std::io::Write;
        // A 1×2 red/green PNG, the smallest real raster the route's image store would hold.
        let png = sample_png();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let png_for_server = png.clone();
        let server = std::thread::spawn(move || {
            // 1. the capture POST: the theme is bounded variables, the appearance names the scheme.
            let (mut socket, _) = listener.accept().unwrap();
            let text = request(&mut socket);
            assert!(text.starts_with("POST /api/chats/chat%2Fone/html-render/ren1/preview "), "{text}");
            let parsed: serde_json::Value = serde_json::from_str(text.split("\r\n\r\n").nth(1).unwrap()).unwrap();
            assert_eq!(parsed["appearance"], "dark");
            assert_eq!(parsed["theme"]["--bg"], "#0e1014");
            let answer = serde_json::json!({"id": "img1", "url": "/api/images/img1", "console": ["page log"], "width": 1, "height": 2});
            let body = answer.to_string();
            socket.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).unwrap();
            // 2. the image GET: real raster bytes come back.
            let (mut socket, _) = listener.accept().unwrap();
            let text = request(&mut socket);
            assert!(text.starts_with("GET /api/images/img1 "), "{text}");
            socket.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", png_for_server.len()).as_bytes()).unwrap();
            socket.write_all(&png_for_server).unwrap();
        });
        let client = Client::new(base.as_str()).unwrap();
        let vars = vec![("--bg", "#0e1014".to_string()), ("--text", "#f5f6f7".to_string())];
        let reference = capture(&client, "chat/one", "ren1", "dark", &vars).unwrap();
        assert_eq!(reference.id, "img1");
        assert_eq!(reference.console, ["page log"]);
        assert_eq!((reference.width, reference.height), (1, 2));
        let shot = fetch_image(&client, &reference.id, reference.console.clone(), reference.width, reference.height, "dark").unwrap();
        assert_eq!((shot.width, shot.height), (1, 2));
        assert_eq!(shot.console, ["page log"]);
        assert_eq!(shot.appearance, "dark");
        assert_eq!(shot.image_id, "img1");
        server.join().unwrap();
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
