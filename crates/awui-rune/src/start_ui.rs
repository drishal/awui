//! What a new chat shows (`StartScreen.tsx`, `HeroGrid.tsx`, `hero.css` and the terminal splash's welcoming
//! words): a prompt chevron over a softly travelling hairline sheet, the question and its project, three
//! real starters, then the first message and its start configuration in the composer's own language.
//! Nothing starts or changes an existing chat until Send. The first send's matched dock then hands the
//! space to the transcript, whose first turn arrives on the ordinary eased rise. Reduced motion makes both still.
use rune::{Color, El, LineCap, Shape, TextEdit, TextStyle, Transition, col, el, row, text};
use crate::State;
use crate::composer_ui::{CAPSULE_R, segment_rule};
use crate::theme::{self, Theme};
use crate::ui::{icon, icons};
use awui_view::start_screen::{HarnessOf, HarnessScope, StartSetup, start_heading, start_send_blocked};

/// One offered agent, reduced to what the shared start-screen decisions read.
pub fn harness_of(harness: &awui_client::HarnessStatus) -> HarnessOf {
    HarnessOf { id: harness.id.clone(), display_name: harness.display_name.clone(), available: harness.available, reason: harness.reason.clone(), capabilities: Some(HarnessScope { supports_project_folders: harness.capabilities.supports_project_folders, web_only: harness.capabilities.web_only }) }
}

/// The whole start decision is a pure call into the shared `start_screen` module, never duplicated here.
pub fn setup(s: &State) -> StartSetup {
    // The staged images go with the first prompt; the shared rule then lets an image-only send through.
    StartSetup { harnesses: s.start.harnesses.iter().map(harness_of).collect(), harness_id: Some(s.start.harness.clone()).filter(|h| !h.is_empty()), workspace_name: s.start.workspace.as_ref().filter(|_| s.start_project_scoped()).map(|w| w.name.clone()), draft: s.draft.text.clone(), images: s.composer.images.len() as f64, busy: s.start.busy }
}

/// The first message's text: the draft trimmed, or, with only images staged, the sentence the web's start
/// screen sends ("Look at the attached image."). Image tokens are not prose, as in a chat's send; the message
/// route requires text, so a send is never empty.
pub fn first_prompt(draft: &str, refs: &[awui_view::draft_chips::ImageRefRange], images: usize) -> String {
    let prose = crate::composer_send::image_only_text(draft, refs);
    if prose.trim().is_empty() && images > 0 { "Look at the attached image.".to_string() } else { draft.trim().to_string() }
}

/// Drop images on the start card: the web's StartScreen attaches the dropped image files and ignores anything
/// else (there is no chat yet to reference a project path in).
pub fn drop_start_files(s: &mut State, paths: &[std::path::PathBuf]) {
    for path in paths {
        let is_image = path.extension().and_then(|e| e.to_str()).map(|e| matches!(e.to_ascii_lowercase().as_str(), "png" | "jpg" | "jpeg" | "gif" | "webp")).unwrap_or(false);
        if !is_image { continue; }
        match std::fs::read(path) {
            Ok(bytes) => crate::composer_images::add_image_file(s, path.file_name().and_then(|n| n.to_str()).unwrap_or("image.png"), &bytes),
            Err(error) => s.composer.error = Some(format!("Could not read {}: {error}", path.display())),
        }
    }
    s.composer.dragging = false;
}


/// Offline Pi's declared options. A real server replaces these at bootstrap; these exercise the
/// same start-scoped rendering without spawning a harness or inventing model responses.
pub(crate) fn fixture_harness() -> awui_client::HarnessStatus {
    awui_client::HarnessStatus { id: "pi".into(), display_name: "Pi".into(), base_id: None, available: true, version: None, version_detail: None, reason: None, warnings: Vec::new(), capabilities: awui_client::HarnessCapabilities { supports_project_folders: true, supports_model_selection: true, ..Default::default() }, overrides: Default::default(), accent: "link".into(), enabled: Some(true), setup_command: None, icon: None }
}


/// A screen large enough to be read beside the web's hero, not an invented server.
pub fn scene(s: &mut State) {
    s.messages.clear();
    s.turns.clear();
    s.requests.clear();
    s.approvals.clear();
    s.tabs.clear();
    s.tab_ids.clear();
    s.tab_rows.clear();
    s.active_tab = 0;
    s.sidebar_pref = Some(false);
    s.folders.recent = vec!["/projects/awui".into(), "/projects/dotfiles".into(), "/work/clients/app".into()];
    s.draft = TextEdit::new("");
    s.draft.focused = true;
    s.opening = None;
    s.start = StartState::default();
    s.player.no_stream = true;
    s.player.stream = None;
    s.start.harnesses = vec![fixture_harness()];
    s.start.harness = "pi".into();
    s.start.workspace = Some(awui_client::Workspace { id: "fixture-project".into(), name: "awui".into(), path: "/projects/awui".into(), direnv: None });
    s.start.catalog = fixture_catalog();
    s.start.permission = s.start.catalog.default_permission_mode.clone();
}

/// Two attached images on the start composer: the chips, the image tags in the draft, and a live Send.
pub fn scene_images(s: &mut State) {
    scene(s);
    let mut draft = TextEdit::new("Compare these two screenshots");
    draft.set_caret(draft.text.len());
    s.draft = draft;
    crate::composer_images::add_image_from_bytes(s, "image/png", b"png-bytes", Some(4.0), Some(2.0));
    crate::composer_images::add_image_from_bytes(s, "image/jpeg", b"jpeg-bytes", Some(8.0), Some(6.0));
}

/// A fresh screen with the folder missing: it stands out instead of quietly sending nowhere.
pub fn folderless(s: &mut State) {
    scene(s);
    s.start.workspace = None;
}

/// A held first send. Its chat identity lets only that session's folded record finish the preview.
#[derive(Clone, Debug)]
pub(crate) struct Opening {
    pub chat_id: String,
    pub prompt: String,
    pub at: f64,
    pub fixture: bool,
}

/// Hold the first prompt before the new session's first event. Offline fixtures carry no server answer.
pub fn opening(s: &mut State, prompt: &str) {
    s.close_pops();
    s.folders.open = false;
        s.opening = Some(Opening { chat_id: "local-start".into(), prompt: prompt.to_string(), at: s.now, fixture: true });
        let title = crate::ui::rail_label(prompt);
        if let Some(tab) = s.tabs.get_mut(s.active_tab) { *tab = title; } else { s.tabs.push(title); s.active_tab = s.tabs.len() - 1; }
        let at = s.active_tab;
        if let Some(id) = s.tab_ids.get_mut(at) { *id = "local-start".into(); } else { s.tab_ids.push("local-start".into()); }
        if let Some(row) = s.tab_rows.get_mut(at) { *row = usize::MAX; } else { s.tab_rows.push(usize::MAX); }
}

fn chevron_mark(t: &Theme) -> El {
    // The web's 56 px prompt chevron and its cursor, not a font glyph that may vary by platform.
    let stroke = Shape::new().view_box(56.0, 56.0).stroke_svg("M16 16 29 28 16 40 M34 40h6", 2.5, LineCap::Round, t.accent);
    el().key("start-mark").size(56.0, 56.0).center().child(el().size(56.0, 56.0).shape(stroke))
}

/// Canvas-free native counterpart to `hero_grid::sheet_frame`. The same constants supply the positions
/// and holds; a 2-D radial ellipse rolls the edge off before the words begin rather than drawing a table.
fn hero_grid(s: &State) -> El {
    let t = &s.theme;
    let size = awui_view::hero_grid::SHEET_SIZE as f32;
    let elapsed_ms = if s.draft.text.trim().is_empty() && !s.reduced { (s.now - s.opening.as_ref().map_or(s.now, |opening| opening.at)).max(0.0) * 1000.0 } else { 0.0 };
    let frame = awui_view::hero_grid::sheet_frame(awui_view::hero_grid::sheet_offset(elapsed_ms), awui_view::hero_grid::SHEET_SIZE);
    let mut sheet = el().key("start-hero-grid").absolute(0.0, 0.0).size(size, size).clip_rounded(0.0);
    for (i, at) in frame.lines.iter().enumerate() {
        let at = *at as f32;
        for horizontal in [false, true] {
            // 1.55 px strokes, each fading towards a transparent edge: Rune has no 2-D radial mask,
            // but repeated short sections preserve the same light centre and vanish into the page.
            let ink = theme::srgb_mix(t.bg, t.text, 0.30);
            for segment in 0..24 {
                let start = segment as f32 * size / 24.0;
                let end = (segment + 1) as f32 * size / 24.0;

                let (x, y) = if horizontal { (start, at) } else { (at, start) };
                let (w, h) = if horizontal { (end - start, frame.line_width as f32) } else { (frame.line_width as f32, end - start) };
                let alpha = grid_alpha(x + w * 0.5, y + h * 0.5, size);
                sheet = sheet.child(el().key(format!("grid-{i}-{horizontal}-{segment}")).absolute(x, y).size(w, h).fill(ink.alpha(alpha * frame.line_alpha as f32)));
            }
        }
    }
    el().key("start-grid-window").size(size, size).child(sheet)
}

/// A squared distance in `hero_grid.rs`'s ellipse, then its inner-and-outer faded edge.
fn grid_alpha(x: f32, y: f32, size: f32) -> f32 {
    let dx = (x - size * 0.5) / (size * 0.6);
    let dy = (y - size * 0.38) / (size * 0.5);
    let radius = (dx * dx + dy * dy).sqrt();
    ((0.62 - radius) / (0.62 - 0.20)).clamp(0.0, 1.0)
}

/// The web has two overlapping radial washes, each mixed from the accent. One wide radial fills that
/// role here; its edge falls to transparency, so it never makes a wedge behind the grid.
fn hero_wash(t: &Theme, hue: Color) -> El {
    // Inset fields are the radial-gradient geometry already supported by the renderer. The same
    // sRGB mix keeps base16 schemes and the light polarity legible without inventing a colour.
    el().key("start-hero-wash").absolute(0.0, 0.0).w(420.0).h(280.0)
        .radial_gradient([0.5, 0.45], [124.0, 88.0], [(0.0, theme::srgb_mix(t.bg, hue, 0.15)), (0.98, t.bg.alpha(0.0))])
}

/// One hero example. The button only fills the draft; nothing spawns until the separate Send button.
fn example(t: &Theme, at: usize, example: String) -> El {
    let pressed = example.clone();
    let tile = el().key(format!("start-example-{at}")).role("button").label(example.clone()).focusable(true).h(42.0).px(14.0).radius(10.0).center_y().fill(t.surface).border(1.0, t.hairline()).shadow(2.0, 7.0, t.bg.alpha(0.22)).hover(t.active()).press_scale(theme::TILE_PRESS).press_motion(theme::PRESS_DOWN, theme::PRESS_UP).on_press(move |s: &mut State| { s.draft = TextEdit::new(&pressed); s.draft.focused = true; }).child(text(example).font(theme::body_medium_13()).color(t.text_2));
    crate::ripple::on(tile, &format!("start-example-{at}"), 10.0, t.text, 0.16)
}

fn start_font(width: f32) -> f32 { (width / 960.0).clamp(0.72, 1.0) }
fn start_text_style(width: f32, base: f32, weight: f32) -> TextStyle {
    TextStyle::new(base * start_font(width), weight).lh((base * 1.34 * start_font(width)).round())
}

/// Whether the start screen's harness offers a model list for the joined pill.
fn start_shows_model(s: &State) -> bool {
    s.start.harnesses.iter().find(|h| h.id == s.start.harness).is_some_and(|h| h.capabilities.supports_model_selection) && !s.start.catalog.models.is_empty()
}

/// The joined start pill (`.composer-pill`): who answers, on which model, how hard, in one capsule. The wrapper has the
/// face and clips the outer corners; a short rule stands at each seam. A phone gives it the row's whole width.
fn start_pill(s: &State) -> El {
    let t = &s.theme;
    let phone = crate::ui::narrow();
    let mut group = row().key("start-pill").h(if phone { 44.0 } else { 32.0 }).min_w(0.0).radius(if phone { 22.0 } else { CAPSULE_R }).clip_rounded(if phone { 22.0 } else { CAPSULE_R }).fill(t.hover()).shrink();
    group = if phone { group.w_full() } else { group.max_w(520.0) };
    group = group.child(harness_chip(s));
    if start_shows_model(s) {
        let mut settings = row().key("start-pill-settings").h_full().min_w(0.0).shrink_by(20.0).child(start_model_chip(s));
        if crate::picker_ui::start_stops(s).len() > 1 { settings = settings.child(start_effort_chip(s)); }
        group = group.child(if phone { settings.grow(1.0) } else { settings });
    }
    group
}

/// The model segment (`.composer-pill-settings .pill-trigger`): the model alone, its level being the next segment's.
fn start_model_chip(s: &State) -> El {
    let t = &s.theme;
    let open = s.picker.as_ref().is_some_and(|p| p.kind == crate::picker_ui::PickKind::Model);
    let default = s.start.catalog.default_model.clone().map(|d| awui_client::DefaultModel { thinking_level: None, ..d });
    let words = crate::picker_ui::chip_label(&crate::picker_ui::chip_words(&s.start.catalog.models, s.start.model.as_deref(), default, None, "Default model"), s.start.loading);
    let phone = crate::ui::narrow();
    let label = text(words.clone()).font(theme::pill_label()).color(if open { t.text } else { t.text_2 }).truncate().min_w(0.0);
    let chip = row()
        .key("start-model")
        .role("button")
        .label(words)
        .focusable(true)
        .expanded(open)
        .h_full()
        .px(8.0)
        .gap(6.0)
        .shrink_by(20.0)
        .min_w(0.0)
        .center_y()
        .fill(if open { t.active() } else { Color::TRANSPARENT })
        .hover(t.active())
        .on_press(|s: &mut State| {
            if s.picker.as_ref().is_some_and(|p| p.kind == crate::picker_ui::PickKind::Model) { crate::picker_ui::close(s); } else { s.open_model_picker(""); }
        })
        .on_key(|s: &mut State, k: &rune::KeyEvent, _tx: &mut rune::Tx| {
            // Type-ahead on the model chip: a letter opens the picker already searched (ModelPicker's trigger).
            if s.picker.is_some() { return false; }
            match k.key {
                rune::Key::Text(ref c) if c.chars().all(char::is_alphanumeric) && !k.mods.ctrl && !k.mods.cmd && !k.mods.alt => { s.open_model_picker(c); true }
                _ => false,
            }
        })
        .press_scale(theme::PILL_PRESS)
        .press_motion(theme::PRESS_DOWN, theme::PRESS_UP)
        .child(segment_rule(t, phone))
        .child(if phone { label.grow(1.0) } else { label })
        .child(icon("chevron", icons::CHEVRON_DOWN, 12.0, t.muted).rotate(if open { std::f32::consts::PI } else { 0.0 }).rotate_motion(theme::PILL_TURN));
    crate::ripple::on(if phone { chip.grow(1.0) } else { chip.max_w(280.0) }, "start-model", 0.0, t.text, 0.14)
}

/// The level segment (`ThinkingPicker`): the picked level, or the one the harness's own default model starts on.
fn start_effort_chip(s: &State) -> El {
    let t = &s.theme;
    let open = s.start.menu.as_deref() == Some("effort");
    let inherited = if s.start.model.is_none() { s.start.catalog.default_model.as_ref().and_then(|d| d.thinking_level.as_deref()) } else { None };
    let level = if s.start.thinking.is_empty() { inherited.unwrap_or("default") } else { &s.start.thinking };
    let chip = row()
        .key("start-effort")
        .role("button")
        .label("Effort")
        .focusable(true)
        .expanded(open)
        .h_full()
        .pl(8.0)
        .pr(12.0)
        .gap(6.0)
        .center_y()
        .fill(if open { t.active() } else { Color::TRANSPARENT })
        .hover(t.active())
        .on_press(|s: &mut State| {
            s.start.menu = (s.start.menu.as_deref() != Some("effort")).then(|| "effort".into());
            s.close_pops();
            if s.start.menu.is_some() { crate::picker_ui::sync_start_effort(s); }
        })
        .press_scale(theme::PILL_PRESS)
        .press_motion(theme::PRESS_DOWN, theme::PRESS_UP)
        .child(segment_rule(t, crate::ui::narrow()))
        .child(text(awui_view::model_label::level_title(level)).font(theme::pill_label()).color(if open { t.text } else { t.text_2 }))
        .child(icon("chevron", icons::CHEVRON_DOWN, 12.0, t.muted).rotate(if open { std::f32::consts::PI } else { 0.0 }).rotate_motion(theme::PILL_TURN));
    crate::ripple::on(chip, "start-effort", 0.0, t.text, 0.14)
}

/// The start effort menu: the chat's own slider card (menus_ui.rs), whose first stop is the model's default.
fn effort_menu(s: &State) -> Option<El> {
    if s.start.menu.as_deref() != Some("effort") { return None; }
    let stops = crate::picker_ui::start_stops(s);
    let stop = crate::ui::stop_for_level(Some(&s.start.thinking), &stops);
    let title = crate::picker_ui::start_level_title(&s.start.thinking);
    Some(crate::menus_ui::popup(&s.theme, "start-effort-menu", "start-effort", crate::ui::TRACK_W + 24.0)
        .px(12.0)
        .py(10.0)
        .on_escape(|s: &mut State, tx: &mut rune::Tx| { s.start.menu = None; tx.focus("start-effort", true); })
        .child(crate::ui::effort_body(s, stop, stops.len(), crate::ui::TRACK_W, &title, crate::picker_ui::set_start_thinking)))
}

/// A lone start pill (the role chooser): 32 px high, the web's .pill-trigger insets and medium 13 type.
fn start_choice(s: &State, key: &str, label: String, menu: &str, _ink: Color) -> El {
    let t = &s.theme;
    let open = s.start.menu.as_deref() == Some(menu)
        || (menu == "model" && s.picker.as_ref().is_some_and(|p| p.kind == crate::picker_ui::PickKind::Model))
        || (menu == "role" && s.picker.as_ref().is_some_and(|p| p.kind == crate::picker_ui::PickKind::Agent));
    let menu_owned = menu.to_string();
    let menu_key = menu_owned.clone();
    let model_words = if menu == "model" {
        crate::picker_ui::chip_label(&crate::picker_ui::chip_words(&s.start.catalog.models, s.start.model.as_deref(), s.start.catalog.default_model.clone(), (!s.start.thinking.is_empty()).then_some(s.start.thinking.as_str()), "Default model"), s.start.loading)
    } else { label.clone() };
    let shown = if menu == "model" { &model_words } else { &label };
    // The cap never exceeds the controls row itself (the card width less Send and its gaps, floored
    // like the row's own cap): at phone widths a fixed 230 would paint past the row's right edge.
    let card_w = rune::memo::layout_with("composer-card", |r| r[2]).unwrap_or(960.0);
    let chip = row()
        .key(format!("start-{key}"))
        .role("button")
        .label(shown.clone())
        .focusable(true)
        .expanded(open)
        .h(32.0)
        .pl(12.0)
        .pr(12.0)
        .gap(6.0)
        .radius(CAPSULE_R)
        .center_y()
        .fill(if open { t.active() } else { Color::TRANSPARENT })
        .hover(t.active())
        .max_w(if card_w < 640.0 { (card_w - 88.0).max(160.0).min(230.0) } else { 230.0 })
        .on_press(move |s: &mut State| {
            if menu_owned == "model" {
                if s.picker.as_ref().is_some_and(|p| p.kind == crate::picker_ui::PickKind::Model) { crate::picker_ui::close(s); } else { s.open_model_picker(""); }
                return;
            }
            if menu_owned == "role" {
                if s.picker.as_ref().is_some_and(|p| p.kind == crate::picker_ui::PickKind::Agent) { crate::picker_ui::close(s); } else { s.open_agent_picker(); }
                return;
            }
            s.start.menu = if s.start.menu.as_deref() == Some(menu_owned.as_str()) { None } else { Some(menu_owned.clone()) };
            s.close_pops();
        })
        .on_key(move |s: &mut State, k: &rune::KeyEvent, _tx: &mut rune::Tx| {
            if menu_key != "model" || s.picker.is_some() { return false; }
            match k.key {
                rune::Key::Text(ref c) if c.chars().all(char::is_alphanumeric) && !k.mods.ctrl && !k.mods.cmd && !k.mods.alt => { s.open_model_picker(c); true }
                _ => false,
            }
        })
        .press_scale(theme::PILL_PRESS)
        .press_motion(theme::PRESS_DOWN, theme::PRESS_UP)
        .child(text(shown).font(theme::pill_label()).color(t.text_2).truncate().min_w(0.0))
        .child(icon("chevron", icons::CHEVRON_DOWN, 12.0, t.muted).rotate(if open { std::f32::consts::PI } else { 0.0 }).rotate_motion(theme::PILL_TURN));
    crate::ripple::on(chip, &format!("start-{key}"), CAPSULE_R, t.text, 0.14)
}

/// The harness chip (HarnessMenu's chip): the agent's own mark in its hue, its name, then a chevron. A
/// harness with no mark (an ACP agent) wears its initial in the same 16 px tile. Opening it tints the face
/// with the same hue, so the choice reads as the agent's, not as a generic pill. Joined to the model it
/// keeps the left outer corners (the wrapper clips them) and its 10/8 leading/trailing insets.
fn harness_chip(s: &State) -> El {
    let t = &s.theme;
    let harness = s.start.harnesses.iter().find(|h| h.id == s.start.harness);
    let name = s.start_harness_name();
    let open = s.start.menu.as_deref() == Some("agent");
    let hue = harness.map_or(t.muted, |h| crate::harness_mark::accent(t, &h.accent));
    let ink = theme::srgb_mix(hue, t.text, 0.20);
    let mark = match harness {
        Some(h) => crate::start_extras_ui::harness_mark_el(h, 16.0, ink, "start-agent-mark"),
        None => crate::start_extras_ui::fallback_mark_el(16.0, ink, "start-agent-mark"),
    };
    let chip = row()
        .key("start-agent")
        .role("button")
        .label("Agent for this chat".to_string())
        .focusable(true)
        .expanded(open)
        .h_full()
        .pl(12.0)
        .pr(8.0)
        .gap(6.0)
        .shrink()
        .min_w(0.0)
        .max_w(180.0)
        .center_y()
        .fill(if open { t.active() } else { Color::TRANSPARENT })
        .hover(t.active())
        .on_press(|s: &mut State| { s.start.menu = (s.start.menu.as_deref() != Some("agent")).then(|| "agent".into()); s.close_pops(); })
        .press_scale(theme::PILL_PRESS)
        .press_motion(theme::PRESS_DOWN, theme::PRESS_UP)
        .child(mark)
        .child(
            row()
                .gap(6.0)
                .center_y()
                .min_w(0.0)
                .shrink()
                .child(text(name).font(theme::pill_label()).color(if open { t.text } else { t.text_2 }).truncate().min_w(0.0))
                .child(icon("chevron", icons::CHEVRON_DOWN, 12.0, t.muted).rotate(if open { std::f32::consts::PI } else { 0.0 }).rotate_motion(theme::PILL_TURN)),
        );
    // Square: the ripple clips its control, and a rounded half would cut a notch into the seam. The pill rounds the ends.
    crate::ripple::on(chip, "start-agent", 0.0, t.text, 0.14)
}

/// The start permission chip (.pill-trigger + permission mark): the shield reads guarded (green,
/// or neutral when the harness accent is already `ok`) or cautious (warn wash and edge), then the
/// mode word and its own chevron.
fn start_permission_chip(s: &State) -> El {
    let t = &s.theme;
    let open = s.start.menu.as_deref() == Some("permission");
    let caution = s.start.permission.as_deref().and_then(|id| s.start.catalog.permission_modes.iter().find(|m| m.id == id)).and_then(|m| m.caution).unwrap_or(false);
    let accent_ok = s.start.harnesses.iter().find(|h| h.id == s.start.harness).is_some_and(|h| h.accent == "ok");
    let shield_ink = if caution { t.warn } else if accent_ok { t.muted } else { t.ok };
    let card_w = rune::memo::layout_with("composer-card", |r| r[2]).unwrap_or(960.0);
    let cap = if card_w < 640.0 { (card_w - 88.0).max(160.0).min(230.0) } else { 230.0 };
    let mut chip = row()
        .key("start-permission")
        .role("button")
        .label(s.start_permission_label())
        .focusable(true)
        .expanded(open)
        .h(32.0)
        .pl(12.0)
        .pr(12.0)
        .gap(6.0)
        .radius(CAPSULE_R)
        .center_y()
        .max_w(cap)
        .fill(if caution { t.warn.alpha(0.16) } else if open { t.active() } else { t.hover() })
        .hover(if caution { t.warn.alpha(0.16) } else { t.active() })
        .on_press(|s: &mut State| { s.start.menu = (s.start.menu.as_deref() != Some("permission")).then(|| "permission".into()); s.close_pops(); })
        .press_scale(theme::PILL_PRESS)
        .press_motion(theme::PRESS_DOWN, theme::PRESS_UP)
        .child(icon("shield", icons::SHIELD, 14.0, shield_ink))
        .child(text(s.start_permission_label()).font(theme::pill_label()).color(if caution { t.text } else { t.text_2 }).truncate().min_w(0.0))
        .child(icon("chevron", icons::CHEVRON_DOWN, 12.0, t.muted).rotate(if open { std::f32::consts::PI } else { 0.0 }).rotate_motion(theme::PILL_TURN));
    if caution { chip = chip.border(1.0, t.warn.alpha(0.40)); }
    crate::ripple::on(chip, "start-permission", CAPSULE_R, t.text, 0.14)
}

/// One harness row (`HarnessMenu`'s option): its mark in its hue, its name, the reason it cannot be picked or
/// its version, and a check on the current one. A blocked row is dimmed, disabled and presses nothing.
fn harness_option(s: &State, h: &awui_client::HarnessStatus, index: usize) -> El {
    let t = &s.theme;
    let current = h.id == s.start.harness;
    let blocked = !h.available;
    let hue = crate::harness_mark::accent(t, &h.accent);
    let ink = theme::srgb_mix(hue, t.text, 0.20);
    let mark = crate::start_extras_ui::harness_mark_el(h, 17.0, ink, "mark");
    let meta = if blocked { h.reason.clone().unwrap_or_else(|| "Not available".into()) } else { h.version.clone().or_else(|| h.version_detail.clone()).unwrap_or_default() };
    let id = h.id.clone();
    let mut row = row()
        .key(format!("start-agent-{index}"))
        .role("option")
        .label(h.display_name.clone())
        .checked(current)
        .focusable(!blocked)
        .w_full()
        .min_h(32.0)
        .px(8.0)
        .py(6.0)
        .gap(9.0)
        .radius(10.0)
        .center_y()
        .fill(if current { t.hover() } else { Color::TRANSPARENT })
        .hover(if blocked { Color::TRANSPARENT } else { t.hover() });
    row = if blocked { row.disabled(true).opacity(0.55) } else { row.on_press(move |s: &mut State| harness_pick(s, id.clone(), String::new())) };
    let row = if blocked { row } else { crate::ripple::row(row, &format!("start-agent-{index}"), 10.0, t.text, 0.16) };
    row.child(mark)
        .child(text(h.display_name.clone()).font(theme::body_medium_13()).color(t.text).truncate())
        .child(el().grow(1.0).min_w(0.0))
        .child(if meta.is_empty() { el() } else { text(meta).font(theme::label()).color(t.muted).truncate().max_w(120.0) })
        .child(if current { icon("check", icons::CHECK, 13.0, t.accent) } else { el().w(13.0) })
}

/// The harness menu's listbox: an "Agent" head and every harness the server knows, blocked ones included.
fn harness_menu(s: &State) -> Option<El> {
    if s.start.menu.as_deref() != Some("agent") { return None; }
    let t = &s.theme;
    let popup = crate::menus_ui::popup_fit(t, "start-agent-menu", "start-agent")
        .min_w(240.0)
        .max_w(340.0)
        .px(6.0)
        .pt(4.0)
        .pb(6.0)
        .gap(0.0)
        .role("listbox")
        .label("Agent")
        .focus_group()
        .on_escape(|s: &mut State, tx: &mut rune::Tx| { s.start.menu = None; tx.focus("start-agent", true); })
        .on_key(|s: &mut State, k: &rune::KeyEvent, tx: &mut rune::Tx| {
            if matches!(k.key, rune::Key::Tab) { s.start.menu = None; tx.focus("start-agent", true); return true; }
            false
        });
    let mut list = col().key("start-agent-list").w_full().gap(2.0).max_h(320.0).scroll(rune::ScrollSpec { stick_bottom: false })
        .child(text("Agent").font(theme::label()).color(t.muted).px(8.0).pt(6.0).pb(4.0));
    for (index, harness) in s.start.harnesses.iter().enumerate() {
        list = list.child(harness_option(s, harness, index));
    }
    Some(popup.child(list))
}

/// The start permission listbox (`PermissionPicker.tsx`): 300 px wide, heading, wrapped descriptions,
/// caution mode names in `t.warn`, and focus return to `start-permission` on Escape/Tab.
fn permission_menu(s: &State) -> Option<El> {
    if s.start.menu.as_deref() != Some("permission") { return None; }
    let t = &s.theme;
    let current = s.start.permission.as_deref().unwrap_or("");
    let popup = crate::menus_ui::popup(t, "start-permission-menu", "start-permission", 300.0)
        .px(6.0)
        .pt(4.0)
        .pb(6.0)
        .gap(0.0)
        .role("listbox")
        .label("Permission mode")
        .focus_group()
        .on_escape(|s: &mut State, tx: &mut rune::Tx| { s.start.menu = None; tx.focus("start-permission", true); })
        .on_key(|s: &mut State, k: &rune::KeyEvent, tx: &mut rune::Tx| {
            if matches!(k.key, rune::Key::Tab) { s.start.menu = None; tx.focus("start-permission", true); return true; }
            false
        });
    let mut list = col().key("start-permission-list").w_full().gap(2.0).max_h(320.0).scroll(rune::ScrollSpec { stick_bottom: false })
        .child(text("Permission mode").font(theme::label()).color(t.muted).px(8.0).pt(6.0).pb(4.0));
    for (index, mode) in s.start.catalog.permission_modes.iter().enumerate() {
        let key = mode.id.clone();
        let label = mode.label.clone();
        let caution = mode.caution.unwrap_or(false);
        list = list.child(crate::menus_ui::permission_item(t, format!("start-permission-{index}"), &mode.label, &mode.description, mode.id == current, caution, move |s: &mut State| permission_pick(s, key.clone(), label.clone())));
    }
    Some(popup.child(list))
}

/// One row inside the start screen's folder chip menu (`.folder-menu button`).
fn folder_menu_row(t: &Theme, key: String, name: &str, path: &str, with_icon: bool, on_press: impl Fn(&mut State) + 'static) -> El {
    let mut r = row()
        .key(key.clone())
        .role("menuitem")
        .label(if path.is_empty() { name.to_string() } else { format!("{name} {path}") })
        .focusable(true)
        .w_full()
        .min_h(37.0)
        .px(10.0)
        .py(8.0)
        .gap(8.0)
        .radius(8.0)
        .center_y()
        .hover(t.hover())
        .on_press(on_press);
    if with_icon {
        r = r.child(icon("folder", icons::FOLDER, 13.0, t.muted));
    }
    r = r.child(text(name.to_string()).font(theme::body()).color(t.text).truncate().shrink());
    if !path.is_empty() {
        r = r.child(text(path.to_string()).font(TextStyle::new(12.0, 400.0).lh(16.0)).color(t.muted).truncate().grow(1.0).min_w(0.0));
    } else {
        r = r.child(el().grow(1.0).min_w(0.0));
    }
    crate::ripple::row(r, &key, 8.0, t.text, 0.16)
}

/// Picking a harness reloads the other choices for that agent and this same folder, not the last chat.
/// The sidebar moves with it, as the web's one harness choice does, so the new chat lands in the list shown.
fn harness_pick(s: &mut State, id: String, _name: String) {
    let Some(harness) = s.start.harnesses.iter().find(|h| h.id == id) else { return };
    if !harness.available { s.start.error = Some(harness.reason.clone().unwrap_or_else(|| "Not available".into())); return; }
    s.start.menu = None;
    crate::session_nav::choose_harness(s, &id);
    // `choose_harness` sets the start screen itself only while no chat is open behind it.
    if s.start.harness != id { s.start.harness = id; s.load_start_config(false); }
    s.draft.focused = true;
}
fn permission_pick(s: &mut State, key: String, _name: String) {
    s.start.permission = Some(key);
    s.start.menu = None;
    s.draft.focused = true;
}

fn menus(s: &State, layer: &mut Vec<El>) -> El {
    if let Some(menu) = harness_menu(s) { layer.push(menu); }
    crate::remote_ui::target_menu(s, layer);
    // The model and primary-role chips open the shared searchable picker (picker_ui.rs), not a flat list.
    if s.picker.as_ref().is_some_and(|p| p.kind == crate::picker_ui::PickKind::Model && p.host == crate::picker_ui::PickerHost::Start) {
        let source = crate::picker_ui::start_source(s);
        let pop = crate::picker_ui::model_popup(crate::picker_ui::PickerHost::Start);
        layer.push(crate::picker_ui::model_menu(s, &source, pop));
    }
    if s.picker.as_ref().is_some_and(|p| p.kind == crate::picker_ui::PickKind::Agent && p.host == crate::picker_ui::PickerHost::Start) {
        let (agents, current) = s.agents_and_current();
        let pop = crate::picker_ui::popup(&s.theme, "start-role-menu", "start-role", 300.0).px(6.0).pt(4.0).pb(6.0);
        layer.push(crate::picker_ui::agent_menu(s, &agents, current.as_deref(), true, pop));
    }
    if let Some(menu) = permission_menu(s) { layer.push(menu); }
    if let Some(menu) = effort_menu(s) { layer.push(menu); }
    if s.start.menu.as_deref() == Some("folder") {
        let t = &s.theme;
        let mut menu = crate::menus_ui::popup(t, "start-folder-menu", "start-folder", 320.0)
            .padding(5.0)
            .gap(1.0)
            .radius(10.0)
            .border(1.0, t.hairline_strong())
            .role("menu")
            .label("Folder")
            .focus_group()
            .on_escape(|s: &mut State, tx: &mut rune::Tx| { s.start.menu = None; tx.focus("start-folder", true); })
            .on_key(|s: &mut State, k: &rune::KeyEvent, tx: &mut rune::Tx| {
                if matches!(k.key, rune::Key::Tab) { s.start.menu = None; tx.focus("start-folder", true); return true; }
                false
            });
        let current = s.start.workspace.as_ref().map(|w| w.path.as_str());
        if crate::remote_ui::target(s).is_some() {
            for (id, workspace) in &s.remote.folders {
                let workspace = workspace.clone();
                let name = workspace.name.clone();
                let path = workspace.path.clone();
                menu = menu.child(folder_menu_row(t, format!("remote-folder-{id}"), &name, &path, true, move |s| {
                    s.start.workspace = Some(workspace.clone());
                    s.start.menu = None;
                    s.draft.focused = true;
                }));
            }
        }
        for (i, path) in if crate::remote_ui::target(s).is_some() { Vec::new() } else { awui_view::start_screen::recent_for_chip(&s.folders.recent, current, 6) }.into_iter().enumerate() {
            let short = awui_view::project_path::short_path(&path, &std::env::var("HOME").unwrap_or_default(), 34.0);
            menu = menu.child(folder_menu_row(t, format!("recent-{i}"), &crate::workspace_ui::folder_name(&path), &short, true, move |s| crate::workspace_ui::open_path(s, path.clone())));
        }
        if crate::remote_ui::target(s).is_none() {
            menu = menu.child(el().w_full().h(1.0).my(4.0).fill(t.hairline())).child(folder_menu_row(t, "browse-other".into(), "Choose another folder…", "", false, move |s| { s.start.menu = None; crate::workspace_ui::open(s); }));
            if s.start.workspace.is_some() {
                menu = menu.child(folder_menu_row(t, "set-project-icon".into(), "Set an icon…", "", false, crate::project_icon_ui::open));
            }
        }
        layer.push(menu);
    }
    el().key("start-menus-anchor")
}

fn folder_chip(s: &State) -> El {
    let t = &s.theme;
    let name = s.start.workspace.as_ref().map(|w| w.name.clone()).unwrap_or_else(|| "Choose a folder".into());
    let label = format!("Folder: {}", s.start.workspace.as_ref().map(|w| w.name.as_str()).unwrap_or("none chosen"));
    let open = s.start.menu.as_deref() == Some("folder");
    let face: El = match &s.start.workspace {
        Some(workspace) => crate::project_icon_ui::badge_el(s, Some(&workspace.id), &workspace.name, 16.0, 4.0, theme::monogram()),
        None => icon("folder", icons::FOLDER, 14.0, t.accent),
    };
    let mut chip = row().key("start-folder").role("button").label(label).focusable(true).expanded(open).h(32.0).px(12.0).gap(6.0).radius(CAPSULE_R).center_y().fill(if s.start.workspace.is_none() { t.accent.alpha(0.12) } else { t.hover() }).border(if s.start.workspace.is_none() { 1.5 } else { 0.0 }, t.accent).hover(t.active()).press_scale(theme::PILL_PRESS).press_motion(theme::PRESS_DOWN, theme::PRESS_UP).on_press(|s: &mut State| { s.start.menu = (s.start.menu.as_deref() != Some("folder")).then(|| "folder".into()); s.close_pops(); }).child(face).child(text(name).font(theme::pill_label()).color(if s.start.workspace.is_none() { t.accent } else { t.text_2 }).truncate().max_w(180.0)).child(icon("chevron", icons::CHEVRON_DOWN, 12.0, t.muted).rotate(if open { std::f32::consts::PI } else { 0.0 }).rotate_motion(theme::PILL_TURN));
    if open { chip = chip.fill(t.active()); }
    crate::ripple::on(chip, "start-folder", CAPSULE_R, t.text, 0.14)
}

/// The first prompt box and its configuration. A 20 px radius echoes the browser's composer face.
pub(crate) fn composer(s: &State, layer: &mut Vec<El>) -> El {
    let t = &s.theme;
    let phone = crate::ui::narrow();
    let text_kit = crate::composer_ui::text_kit(s);
    let input = rune_kit::TextArea::new(&s.draft)
        .label("Message")
        .plain()
        .width(None)
        .rows(2)
        .auto_grow(2, 12)
        .max_height(252.0)
        .wrap_anywhere()
        .placeholder(format!("Ask {} to…", s.start_harness_name()))
        .on_edit(|s: &mut State| &mut s.draft)
        .on_submit(|s: &mut State, tx: &mut rune::Tx| { s.submit_start(); launch_first_prompt(s, tx); })
        .on_focus_change(|s: &mut State, focused, _tx| s.draft.focused = focused)
        .on_input_paste(|s: &mut State, content: &rune::ClipboardContent, _tx| crate::composer_images::handle_start_paste(s, content))
        .build(&text_kit)
        .key("composer-input")
        .px(2.0)
        .py(4.0);
    let mut blocked = start_send_blocked(&setup(s));
    if s.start.busy { blocked = Some("Starting the chat…".into()); }
    let disabled = blocked.is_some();
    let (fill, ink, hover) = if disabled { (t.hover(), t.muted, t.hover()) } else { (t.accent, t.accent_fg, t.accent_hover) };
    let mut send = el().key("composer-send").role("button").label("Send").disabled(disabled).focusable(!disabled).size(if phone { 44.0 } else { 40.0 }, if phone { 44.0 } else { 40.0 }).radius(if phone { 22.0 } else { 20.0 }).center().motion(theme::PRESS).press_scale(theme::PILL_PRESS).press_motion(theme::PRESS_DOWN, theme::PRESS_UP).fill(fill).hover(hover)
        .child(if s.start.busy { crate::indicator::indicator(icon("sending", icons::RAYS, 16.0, ink), rune::LoopSpec::rotation(2.6)) } else { icon("send-arrow", icons::ARROW_UP, 16.0, ink) });
    if !disabled {
        send = send.on_press(|s: &mut State, tx: &mut rune::Tx| { if !s.start.busy { s.submit_start(); launch_first_prompt(s, tx); } });
        send = crate::ripple::on(send, "composer-send", if phone { 22.0 } else { 20.0 }, t.accent_fg, 0.30);
    }
    let width = rune::memo::layout_with("composer-card", |r| r[2]).unwrap_or(960.0);
    // Content-sized, capped at the card's inner width less the send button and its gaps: the spacer beside
    // it is the row's only grow, so the chips keep one row while they fit (the web's bar) and wrap under
    // it only when the card is too narrow for them all.
    // On a phone who answers has a row of its own over the tools, the mode, the folder and Send, as the web's card does;
    // on the desk they stay content-sized beside the grown spacer and Send.
    let mut controls = row().key("start-controls").gap(6.0).min_w(0.0).items_start().flex_wrap();
    if phone { controls = controls.grow(1.0).center_y(); } else { controls = controls.max_w((width - 88.0).max(160.0)); }
    // Where the chat starts leads the row once any computer is linked (G7): this computer or a linked one.
    controls = controls.children(crate::remote_ui::target_chip(s));
    // The web's start bar leads with the same Attach-images button a chat's composer has, and refuses it at
    // the per-message cap.
    controls = controls.child(crate::start_extras_ui::attach_button(s));
    controls = controls.children(crate::voice_ui::composer_button(s));
    if !s.start.catalog.agents.is_empty() {
        controls = controls.child(start_choice(s, "role", s.start_agent_label(), "role", t.text));
    }
    if !phone { controls = controls.child(start_pill(s)); }
    if !s.start.catalog.permission_modes.is_empty() {
        controls = controls.child(start_permission_chip(s));
    }
    if s.start_project_scoped() { controls = controls.child(folder_chip(s)); }
    let focused = s.composer_focus || s.draft.focused;
    // The phone card keeps the web's 8px 8px 6px 12px insets once Rune's own 1px border
    // is counted, so the field starts at 20px and the chips wrap at the same 354px.
    let (pad_l, pad_r, pad_t, pad_b) = if phone {
        (12.0, 8.0, 8.0, 6.0)
    } else if crate::appearance_ui::compact(s) {
        (14.0, 14.0, 8.0, 7.0)
    } else {
        (14.0, 14.0, 12.0, 10.0)
    };
    let bar = if phone {
        col().key("start-bar").w_full().mt(2.0).gap(6.0)
            .child(start_pill(s))
            .child(row().w_full().min_h(44.0).gap(6.0).items_start().child(controls).child(send))
    } else {
        row().w_full().min_h(40.0).mt(6.0).gap(6.0).center_y().child(controls).child(el().grow(1.0).min_w(0.0)).child(send)
    };
    let mut card = col().key("composer-card").matched("start-card").matched_motion(theme::SPRING_ANIM).w_full().gap(0.0).pl(pad_l).pr(pad_r).pt(pad_t).pb(pad_b).radius(20.0).fill(t.dock()).border(1.0, if focused { Color::TRANSPARENT } else { t.hairline() }).on_drop_files(|s: &mut State, paths: &[std::path::PathBuf], _tx: &mut rune::Tx| drop_start_files(s, paths)).on_drop_hover(|s: &mut State, inside: bool, _tx: &mut rune::Tx| s.composer.dragging = inside);
    if let Some(note) = crate::composer_images::note_line(s) { card = card.child(note); }
    if let Some(chips) = crate::composer_images::composer_chips(s) { card = card.child(chips); }
    card = card.child(input);
    let mut card = card.child(bar).child(menus(s, layer));
    if let Some(error) = &s.start.error { card = card.child(text(error.clone()).key("start-error").role("alert").font(theme::label()).color(t.danger).wrap()); }
    // The web's drop target covers the card in the accent's words while files are over it.
    if s.composer.dragging {
        card = card.child(el().key("start-drop").absolute(0.0, 0.0).w_full().h_full().radius(20.0).center().fill(t.card().alpha(0.88)).child(text("Drop images to attach them").font(theme::small()).color(t.accent)));
    }
    // The focus pulse (composer_pulse.rs), the start card's own: a real outside focus gain arms it
    // at the State clock; an outside blur clears a running one, so the next gain pulses again.
    card = card.on_focus_within_change(|s: &mut State, within, _tx: &mut rune::Tx| {
        s.composer_focus = within;
        if within && s.draft.focused { crate::composer_pulse::arm(crate::composer_pulse::START, s.now); }
        else { crate::composer_pulse::clear(crate::composer_pulse::START); }
    });
    crate::ui::composer_surface(crate::ui::glass_rim(card, t), t, focused, crate::composer_pulse::START)
}

/// The complete no-chat screen: it replaces the demo's in-conversation placeholder, never sits inside the dock.
pub fn view(s: &State, layer: &mut Vec<El>) -> El {
    let t = &s.theme;
    let title = start_heading(&setup(s));
    let width = rune::memo::layout_with("composer-card", |r| r[2]).unwrap_or(ui_col(s));
    let phone = crate::ui::narrow();
    // The web's phone hero fixes the display at 20/30 (responsive.css) and keeps the sentence's
    // own 13.5/20.25; the desk still scales both with the column. A scaled 28px title rewraps the
    // same words into two lines on a phone, which is the gap this branch closes.
    let display = if phone { TextStyle::new(20.0, 600.0).lh(30.0) } else { start_text_style(width, 40.0, 600.0) };
    let sub_style = if phone { TextStyle::new(13.5, 400.0).lh(20.25) } else { start_text_style(width, 13.5, 400.0) };
    let mut title_row = row().w_full().justify_center().items_center().flex_wrap();
    title_row = title_row.child(text(title.before.clone()).font(display).color(t.text).wrap());
    if let Some(project) = title.project {
        // A folder before the name, as the web's `.hero-project-icon`: "in pi" reads as a place even when it shares a harness's name.
        let size = if phone { 20.0 } else { 40.0 * start_font(width) };
        title_row = title_row.child(row().key("start-project").items_center().gap(size * 0.16)
            .child(icon("start-project-icon", icons::FOLDER, size * 0.78, t.accent))
            .child(text(project).font(display).color(t.accent).wrap()));
    }
    title_row = title_row.child(text(title.after).font(display).color(t.text).wrap());
    if title.before.is_empty() {
        title_row = title_row.child(text(title.title.clone()).font(display).color(t.text).truncate());
    }
    let subtitle = if s.start_read_only() { "It reads, searches, and computes — it never edits your files." } else if s.start.workspace.is_some() { "It runs with its normal tools, as you, in this folder." } else { "Choose the folder it should work in." };
    let mut sub = text(subtitle).font(sub_style).color(t.text_2);
    // Once the first prompt is accepted and the harness is still coming up, the hero says so: the comet in the prompt mark's
    // place, whose chat it is, and the answer to come where the examples were. Every box keeps its size and the examples
    // their room, so the composer below (the first prompt flies from it) does not move.
    let starting = crate::splash_ui::starting(s);
    let hue = crate::sidebar_ui::harness_hue(s, &s.start.harness);
    if starting {
        title_row = row().w_full().justify_center().items_center()
            .child(text(format!("Starting {}\u{2026}", s.start_harness_name())).key("start-waiting").font(display).color(t.text).truncate().min_w(0.0));
        let project = s.start.workspace.as_ref().filter(|_| s.start_project_scoped()).map(|workspace| workspace.name.as_str());
        sub = crate::splash_ui::place(s, &s.start.harness, project);
    }
    let hero_mark = || if starting {
        el().key("start-loader").role("status").label(format!("Starting {}", s.start_harness_name())).size(56.0, 56.0).center().child(crate::splash_ui::mark(hue, t, s.reduced))
    } else { chevron_mark(t) };
    let examples_row = row().key("start-examples").w_full().gap(10.0).justify_center().items_center().flex_wrap().children(awui_view::start_screen::start_examples(Some(&s.start.harness)).into_iter().enumerate().map(|(i, e)| example(t, i, e)));
    let examples_row = if starting {
        el().key("start-examples-slot").w_full()
            .child(examples_row.opacity(0.0).inert())
            .child(col().key("start-ghost").absolute(0.0, 0.0).w_full().h_full().px(8.0).items_center().justify_center().child(crate::splash_ui::answer(t, hue, s.reduced, 2).max_w(460.0)))
    } else {
        // Dictation's island stands where the examples are, so they make room while it does.
        let island = crate::island_ui::floating(s);
        el().key("start-examples-slot").w_full()
            .child(if island.is_some() { examples_row.opacity(0.0).inert() } else { examples_row }.opacity_motion(theme::ENTER))
            .children(island.map(|island| col().key("start-island").absolute(0.0, 0.0).w_full().h_full().items_center().justify_end().transition(Transition::none()).child(island)))
    };
    let mut inner = col().key("start-inner").w_full().max_w(ui_col(s)).px(if phone { 8.0 } else { 16.0 }).gap(if phone { 0.0 } else { 15.0 }).items_center().justify_center().grow(if phone { 1.0 } else { 0.0 }).min_h(if phone { 0.0 } else { 0.0 });
    if phone {
        // The web's `.hero-inner` puts `margin-top: auto` on its first child and its composer:
        // two equal shares of the free height, one above the mark and one above the box. The
        // mark's wash and grid are absolutely behind a 56px box, so only 56px takes part in the
        // split. The 30px top and 8px bottom convert Rune's 44px header into the web's 50px one
        // plus the hero's 24px top padding and the composer's 8px floor inset.
        let window_w = crate::ui::window_width();
        let stage_w = (window_w * 0.92).min(420.0);
        let mark = el().w_full().pb(16.0).child(
            el().w_full().h(56.0).center().child(
                el().key("start-mark-stage").size(stage_w, 280.0)
                    .child(hero_wash(t, if starting { hue } else { t.accent }).w(stage_w))
                    .child(hero_grid(s).absolute((stage_w - awui_view::hero_grid::SHEET_SIZE as f32) * 0.5, -4.0))
                    .child(hero_mark().absolute((stage_w - 56.0) * 0.5, 112.0)),
            ),
        );
        inner = inner
            .justify_start()
            .child(el().grow(1.0))
            .child(mark)
            .child(title_row.key("start-heading").px(8.0).pb(8.0))
            .child(el().w_full().px(8.0).center().pb(18.0).child(sub.max_w(312.0)))
            .child(examples_row.px(8.0).pb(16.0))
            .child(el().grow(1.0))
            .child(el().h(4.0))
            .child(composer(s, layer))
            .pb(8.0);
        col().key("start-screen").w_full().grow(1.0).min_h(0.0).items_center().justify_center().pt(30.0).child(inner)
    } else {
        let head = col().key("start-heading").w_full().gap(8.0).items_center().child(title_row).child(sub);
        let mark = el().w_full().h(56.0).center().child(el().key("start-mark-stage").size(420.0, 280.0).child(hero_wash(t, if starting { hue } else { t.accent })).child(hero_grid(s).absolute(66.0, -4.0)).child(hero_mark().absolute(182.0, 112.0)));
        inner = inner.child(mark).child(head).child(examples_row).child(composer(s, layer));
        col().key("start-screen").w_full().grow(1.0).min_h(0.0).items_center().justify_center().child(inner)
    }
    .transition(Transition::opacity()).transition_motion(theme::ENTER, theme::LEAVE)
}

fn ui_col(s: &State) -> f32 { crate::ui::chat_col(s) + 8.0 }

/// The short-lived first prompt while the newly opened live chat is still reading its stream.
/// Only server events show an answer or tool work from here. The card morph itself belongs to the ordinary dock.
pub fn opening_chat(s: &State) -> El {
    let Some(opening) = &s.opening else { return rune::el() };
    let t = &s.theme;
    // The loading screen carried on: the same comet over the prompt, and the answer's ghost under it, centred in what the
    // dock leaves free. The prompt's own bubble is where its words land from the start card.
    let hue = crate::sidebar_ui::harness_hue(s, &s.start.harness);
    let floor = rune::memo::layout_with("dock", |r| r[3]).unwrap_or(crate::ui::DOCK_H_GUESS);
    col().key("opening-chat").pin(Some(0.0), Some(0.0), Some(0.0), Some(floor)).items_center().justify_center().gap(22.0).px(16.0)
        .child(crate::splash_ui::mark(hue, t, s.reduced))
        .child(col().key("opening-prompt").max_w(560.0).px(16.0).py(10.0).radius(14.0).fill(t.bubble()).border(1.0, t.hairline_strong()).child(text(opening.prompt.clone()).font(theme::body()).color(t.text).wrap()))
        .child(crate::splash_ui::answer(t, hue, s.reduced, 3).max_w(560.0))
        .transition(Transition::offset(0.0, 6.0).combined(Transition::opacity())).transition_motion(crate::theme::ENTER, crate::theme::LEAVE)
}

/// The first prompt leaves the start card's words for its bubble (`Conversation.tsx`'s `start-prompt:`
/// handoff on the web; Rune's text launch is the same flight): the bubble the opening preview draws, or
/// the real first turn's bubble when its record already arrived in this commit. A no-op until an opening
/// exists (a live send still busy), and Rune launches nothing under reduced motion.
pub(crate) fn launch_first_prompt(s: &State, tx: &mut rune::Tx) {
    let Some(opening) = &s.opening else { return };
    let destination = match s.turns.iter().find(|turn| !turn.prompt.is_empty() && turn.prompt.trim() == opening.prompt.trim()) {
        Some(turn) if awui_view::turns::is_emoji_only(&turn.prompt) => format!("reaction-{}", turn.id),
        Some(turn) => format!("bubble-{}", turn.id),
        None => "opening-prompt".to_string(),
    };
    tx.motion_curve(theme::SEND_CURVE);
    tx.launch("composer-input", destination);
}

/// Once this session's genuine record arrives, its normal chat supplies the screen. A missing
/// live event never holds the start preview past the page's short opening beat.
pub(crate) fn opening_finished(s: &State, now: f64) -> bool {
    let Some(opening) = &s.opening else { return true };
    let record_arrived = !s.turns.is_empty() && (s.session.as_ref().is_some_and(|session| session.chat_id == opening.chat_id) || opening.fixture && s.session.is_none());
    record_arrived || now - opening.at >= 0.65
}

/// Everything that belongs to a future chat, kept apart from an open session's own model and permission chips.
#[derive(Debug)]
pub(crate) struct StartState {
    pub harnesses: Vec<awui_client::HarnessStatus>,
    pub harness: String,
    pub workspace: Option<awui_client::Workspace>,
    pub catalog: awui_client::ModelCatalog,
    pub model_prefs: std::collections::BTreeMap<String, awui_view::model_prefs::ModelPrefs>,
    pub model: Option<String>,
    pub model_name: String,
    pub thinking: String,
    /// The shared slider's stop for this screen's level, kept apart from a chat's own.
    pub effort_stop: usize,
    pub permission: Option<String>,
    pub agent: Option<String>,
    /// A bot whose task this start screen is: the chat it creates carries its id.
    pub bot: Option<String>,
    pub menu: Option<String>,
    pub busy: bool,
    /// The hero has given its words to the chat being started (`splash_ui`), and when that wait began.
    pub splash: bool,
    pub splash_since: Option<f64>,
    pub loading: bool,
    pub pending: Option<String>,
    /// Stable across retries of one unchanged remote start, so the target returns its original proxy.
    pub remote_attempt: Option<(String, String)>,
    pub error: Option<String>,
    pub config_seq: u64,
}
impl Default for StartState {
    fn default() -> Self {
        Self { harnesses: Vec::new(), harness: String::new(), workspace: None, catalog: Default::default(), model_prefs: Default::default(), model: None, model_name: "DeepSeek V4.1 Flash".into(), thinking: String::new(), effort_stop: 2, permission: Some("auto-edit".into()), agent: None, bot: None, menu: None, busy: false, splash: false, splash_since: None, loading: false, pending: None, remote_attempt: None, error: None, config_seq: 0 }
    }
}


pub(crate) enum StartReply {
    Bootstrap(Result<(Vec<awui_client::HarnessStatus>, Option<awui_client::Workspace>, std::collections::BTreeMap<String, awui_view::model_prefs::ModelPrefs>), String>),
    Catalog { seq: u64, result: Result<(awui_client::ModelCatalog, Option<awui_client::Workspace>), String> },
    Created { base: String, result: Result<Started, String> },
}

/// A chat the start screen made, opened by the worker that made it. `refused`: its first message was turned down.
pub(crate) struct Started { chat: String, opened: Result<crate::chat_page::Opened, String>, refused: Option<String> }

impl Started {
    pub(crate) fn open(base: &str, chat: &str, snapshot: Option<&serde_json::Value>, refused: Option<String>) -> Started {
        let opened = if chat.is_empty() { Err(String::new()) } else {
            crate::chat_page::opened(match snapshot.filter(|value| value.get("computer").is_some()) {
                Some(snapshot) => crate::session::Session::from_remote(base, chat, snapshot.clone()),
                None => crate::session::Session::open(base, chat),
            })
        };
        Started { chat: chat.to_string(), opened, refused }
    }
    /// A create that failed: with the chat it left behind, when there is one.
    fn refused(base: &str, error: awui_client::StartChatError) -> Result<Started, String> {
        let Some(left) = serde_json::to_value(error.chat).ok().filter(|value| !value.is_null()) else { return Err(error.error.to_string()) };
        Ok(Started::open(base, left.get("chatId").and_then(serde_json::Value::as_str).unwrap_or_default(), left.get("snapshot"), Some(error.error.to_string())))
    }
}

impl State {

    pub(crate) fn start_client(&self) -> Option<awui_client::Client> {
        crate::live_base().and_then(|base| awui_client::Client::new(base).ok())
    }
    pub(crate) fn start_project_scoped(&self) -> bool {
        self.start.harnesses.iter().find(|h| &h.id == &self.start.harness).map_or(true, |h| h.capabilities.supports_project_folders)
    }
    pub(crate) fn start_harness_name(&self) -> String {
        self.start.harnesses.iter().find(|h| h.id == self.start.harness).map(|h| h.display_name.clone()).unwrap_or_else(|| if self.start.harness.is_empty() { "the agent".into() } else { self.start.harness.clone() })
    }
    pub(crate) fn start_read_only(&self) -> bool { self.start.harnesses.iter().find(|h| h.id == self.start.harness).is_some_and(|h| h.capabilities.read_only_harness) }
    pub(crate) fn start_permission_label(&self) -> String {
        let id = self.start.permission.as_deref().unwrap_or("");
        self.start.catalog.permission_modes.iter().find(|m| m.id == id).map(|m| m.label.clone()).unwrap_or_else(|| "Default permissions".into())
    }
    pub(crate) fn start_agent_label(&self) -> String {
        self.start.agent.as_deref().and_then(|id| self.start.catalog.agents.iter().find(|a| a.id == id).map(|a| a.label.clone())).unwrap_or_else(|| "Harness default".into())
    }
    /// The first reads choose the start harness and reopen the device's last project, never start a child.
    pub(crate) fn boot_start(&mut self) {

        let Some(client) = self.start_client() else { return };
        // The linked computers, read once here so the start screen's target and the sidebar's hostnames know them before
        // Settings → Computers is ever opened (that section reads them again itself).
        if self.computers.data.is_none() && self.computers.rx.is_none() {
            let (tx, rx) = std::sync::mpsc::channel();
            self.computers.rx = Some(rx);
            let reader = client.clone();
            std::thread::spawn(move || { let _ = tx.send(crate::computers_ui::Msg::Loaded(reader.computers().map_err(|e| e.to_string()))); });
        }
        self.folders.recent = self.prefs.recent_workspaces();
        let recent = self.folders.recent.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        self.start_rx = Some(rx);
        std::thread::spawn(move || {
            let answer = (|| {
                let boot = client.bootstrap().map_err(|e| e.to_string())?;
                // A stale recent folder is not a server failure. Try each saved place, then the roots; the picker remains the fallback.
                let workspace = recent.iter().chain(boot.roots.iter()).find_map(|path| client.open_workspace(path).ok());
                let mut harnesses: Vec<_> = boot.harnesses.into_iter().filter(|h| h.enabled != Some(false)).collect();
                let start = boot.start_harness.clone().unwrap_or_default();
                harnesses.sort_by_key(|h| (!start.is_empty() && h.id != start, !h.available));
                Ok((harnesses, workspace, boot.model_prefs.into_iter().filter_map(|(key, value)| serde_json::from_value::<awui_view::model_prefs::ModelPrefs>(value).ok().map(|prefs| (key, prefs))).collect::<std::collections::BTreeMap<_, _>>()))
            })();
            let _ = tx.send(StartReply::Bootstrap(answer));
        });
    }
    pub(crate) fn load_start_config(&mut self, refresh: bool) {
        if let Some(computer) = crate::remote_ui::target(self).map(|computer| computer.id.clone()) {
            self.start.loading = true;
            crate::remote_ui::load_catalog(self, computer);
            return;
        }
        self.start.menu = None;
        self.start.config_seq = self.start.config_seq.wrapping_add(1);
        let seq = self.start.config_seq;
        self.start.loading = true;
        self.start.catalog = Default::default();
        self.start.model_name = "Default model".into();
        self.start.model = None;
        self.start.thinking.clear();
        self.start.permission = None;
        self.start.agent = None;
        self.start.error = None;
        let Some(client) = self.start_client() else {
            self.start.loading = false;
            self.apply_start_catalog(fixture_catalog());
            return;
        };
        let workspace = self.start.workspace.clone();
        // A projectless agent uses the server's home target, as the web does. The folder chip stays absent.
        let home_target = !self.start_project_scoped();
        let (tx, rx) = std::sync::mpsc::channel();
        self.start_rx = Some(rx);
        let harness = self.start.harness.clone();
        std::thread::spawn(move || {
            let answer = (|| {
                match workspace {
                    Some(workspace) if !home_target => Ok((client.harness_models(&harness, &workspace.id, refresh).map_err(|e| e.to_string())?, None)),
                    _ => {
                        let home = client.bootstrap().map_err(|e| e.to_string())?.home;
                        let opened = client.open_workspace(&home).map_err(|e| e.to_string())?;
                        let catalog = client.harness_models(&harness, &opened.id, refresh).map_err(|e| e.to_string())?;
                        // A new chat with no folder chosen yet still shows the model chip, read for the home folder;
                        // the folder stays unchosen, and picking one reloads the list for it.
                        Ok((catalog, home_target.then_some(opened)))
                    }
                }
            })();
            let _ = tx.send(StartReply::Catalog { seq, result: answer });
        });
    }
    pub(crate) fn apply_start_catalog(&mut self, catalog: awui_client::ModelCatalog) {
        let default = catalog.default_model.as_ref().filter(|d| catalog.models.iter().any(|m| m.key == d.model));
        // A refreshed project may no longer support the previously offered options. Keep only real picks.
        self.start.model = self.start.model.take().filter(|picked| catalog.models.iter().any(|m| &m.key == picked));
        // A model's own levels (omp's per-model efforts) are offered too, not only the harness's list.
        let levels = self.start.model.as_ref().and_then(|picked| catalog.models.iter().find(|m| &m.key == picked).map(|m| m.levels.clone())).filter(|levels| !levels.is_empty()).unwrap_or_else(|| catalog.thinking_levels.clone());
        if !levels.contains(&self.start.thinking) { self.start.thinking.clear(); }
        self.start.agent = self.start.agent.take().filter(|picked| catalog.agents.iter().any(|a| &a.id == picked));
        self.start.permission = self.start.permission.as_ref().filter(|picked| catalog.permission_modes.iter().any(|m| &m.id == *picked)).cloned().or_else(|| catalog.default_permission_mode.clone());
        let shown = self.start.model.as_ref().filter(|picked| catalog.models.iter().any(|m| &m.key == *picked)).or_else(|| default.map(|d| &d.model));
        self.start.model_name = shown.and_then(|key| catalog.models.iter().find(|m| &m.key == key).map(|m| m.name.clone())).unwrap_or_else(|| "Default model".into());
        self.start.catalog = catalog;
    }
    pub(crate) fn receive_start(&mut self, reply: StartReply) -> bool {
        match reply {
            StartReply::Bootstrap(result) => match result {
                Ok((harnesses, workspace, model_prefs)) => {
                    self.harnesses = harnesses.clone();
                    if let Some(first) = harnesses.iter().find(|h| h.id == self.nav.harness && h.available).or_else(|| harnesses.iter().find(|h| h.available)).or_else(|| harnesses.first()) { self.start.harness = first.id.clone(); self.nav.harness = first.id.clone(); }
                    self.model_prefs = model_prefs.clone();
                    self.start.model_prefs = model_prefs;
                    self.start.harnesses = harnesses;
                    self.start.workspace = workspace;
                    self.start.error = None;
                    self.load_start_config(false);
                }
                Err(error) => self.start.error = Some(error),
            },
            StartReply::Catalog { seq, result } => {
                if seq != self.start.config_seq { return false; }
                self.start.loading = false;
                // The model picker's refresh spinner settles only on the newest catalog reply.
                if let Some(picker) = &mut self.picker { if picker.kind == crate::picker_ui::PickKind::Model && picker.host == crate::picker_ui::PickerHost::Start { picker.refreshing = false; } }
                match result {
                    Ok((catalog, home)) => {
                        if let Some(home) = home {
                            self.prefs.remember_workspace(&home.path);
                        self.folders.recent = self.prefs.recent_workspaces();
                        self.start.workspace = Some(home);
                        }
                        self.apply_start_catalog(catalog);
                        self.start.error = None;
                    },
                    Err(error) => self.start.error = Some(error),
                }
            }
            StartReply::Created { base, result } => {
                self.start.busy = false;
                if self.session.is_some() { return false; }
                self.opening = None;
                match result {
                    Ok(started) if started.chat.is_empty() => {
                        self.start.remote_attempt = None;
                        self.start.error = Some(started.refused.map_or_else(|| "The computer did not name its chat".into(), |error| format!("The chat was created, but could not be opened: {error}")));
                    }
                    Ok(started) => {
                        // The first send went through: drop the staged images so they don't re-attach on retry.
                        if started.refused.is_none() { crate::composer_send::clear_after_send(&mut self.composer); }
                        self.show_started_chat(&base, started);
                    }
                    Err(error) => { self.start.error = Some(error); }
                }
            }
        }
        true
    }
    /// Show the id the server returned, even when its first message was refused. The error is
    /// attached to the new chat and its draft restored, so Retry never creates a second session.
    fn show_started_chat(&mut self, base: &str, Started { chat, opened, refused }: Started) {
        self.picker = None;
        self.remote = crate::remote_ui::RemoteLink::default();
        self.start.remote_attempt = None;
        match opened {
            Ok((opened, page)) => {
                // Sent words are no draft: the tab they were typed in becomes the chat. A refused send keeps its attachments.
                self.draft = TextEdit::new("");
                let attached = (std::mem::take(&mut self.composer.images), std::mem::take(&mut self.composer.refs), std::mem::take(&mut self.composer.pastes));
                self.capture_tab_session();
                self.base = Some(base.to_string());
                self.keep_page(page);
                self.adopt_native_session(opened);
                let draft = self.start.pending.clone().filter(|_| refused.is_some()).unwrap_or_default();
                self.opening = self.start.pending.take().map(|prompt| Opening { chat_id: chat, prompt, at: self.now, fixture: false });
                self.draft = TextEdit::new(&draft);
                self.draft.focused = true;
                if refused.is_some() { (self.composer.images, self.composer.refs, self.composer.pastes) = attached; }
                if let Some(session) = &self.session {
                    let title = session.value.get("title").and_then(serde_json::Value::as_str).unwrap_or_else(|| self.tabs.get(self.active_tab).map_or("New chat", String::as_str)).to_string();
                    if let Some(tab) = self.tabs.get_mut(self.active_tab) { *tab = title; }
                }
                if let Some(error) = refused { self.toasts.push("start-send", &error, crate::toasts::Kind::Danger, self.now); }
            }
            Err(error) => self.start.error = Some(format!("The chat was created, but could not be opened: {error}. Chat id: {chat}")),
        }
    }

    /// Only the shared action decides whether Send is legal. The create and its prompt each carry an idempotency receipt.
    pub(crate) fn submit_start(&mut self) {

        if self.start.busy { return; }
        // Sending dismisses the picker's chips, like the web's dismiss count on the start screen.
        self.picker = None;
        match awui_view::start_screen::start_action(&setup(self)) {
            awui_view::start_screen::StartAction::Blocked(_) => return,
            awui_view::start_screen::StartAction::PickFolder => { crate::workspace_ui::open(self); return; }
            awui_view::start_screen::StartAction::Send => {}
        }
        // An image-only first message says what to do with it, as the web's start screen sends it.
        let draft = first_prompt(&self.draft.text, &self.composer.refs, self.composer.images.len());
        if crate::remote_ui::target(self).is_some() {
            let Some(id) = self.remote.target.clone() else { return };
            if self.remote.last_loaded.as_deref() != Some(id.as_str()) {
                self.start.error = Some("The linked computer's catalogue is not ready".into());
                return;
            }
            if self.start.model.is_none() {
                self.start.error = Some("Choose a model on the linked computer before starting".into());
                self.start.model = self.start.catalog.default_model.as_ref().map(|model| model.model.clone()).or_else(|| self.start.catalog.models.first().map(|model| model.key.clone()));
                let catalog = self.start.catalog.clone();
                self.apply_start_catalog(catalog);
            }
            if self.start.permission.is_none() && self.start.catalog.permission_modes.is_empty() && !self.start_read_only() {
                self.start.error = Some("The linked computer does not expose a permission mode".into());
                return;
            }
            }
        let Some(client) = self.start_client() else {
            self.start.busy = false;
            self.opening = None;
            self.start.pending = None;
            self.start.menu = None;
            self.draft.focused = true;
            let snapshot = serde_json::json!({"chatId":"local-start","harnessId":"pi","title":crate::ui::rail_label(&draft),"workspace":{"id":"fixture-project","name":"awui","path":"/projects/awui"},"status":"idle","items":[{"id":"local-prompt","kind":"user","text":draft.clone()}]});
            self.load_record(&snapshot.to_string());
            self.base = None;
            self.draft = TextEdit::new("");
            opening(self, &draft);
            return;
        };
        let mut choices = serde_json::json!({ "harnessId": self.start.harness });
        if let Some(bot) = self.start.bot.take() { choices["botId"] = serde_json::json!(bot); }
        if let Some(model) = self.start.model.clone() { choices["model"] = serde_json::json!(model); }
        if !self.start.thinking.is_empty() { choices["thinkingLevel"] = serde_json::json!(self.start.thinking); }
        if let Some(agent) = self.start.agent.clone() { choices["agent"] = serde_json::json!(agent); }
        if let Some(mode) = self.start.permission.clone().filter(|m| Some(m.as_str()) != self.start.catalog.default_permission_mode.as_deref()) { choices["permissionMode"] = serde_json::json!(mode); }
        let Some(workspace) = self.start.workspace.clone() else { return };
        let base = crate::live_base().unwrap_or_default();
        // A linked computer as the target: the chat opens over the link (`session.open` there), and this server answers with
        // the proxy chat it keeps for it. The folder is named by its path; the computer checks it against its grant.
        if let Some(computer) = crate::remote_ui::target(self).map(|c| c.id.clone()) {
            self.start.busy = true;
            self.start.error = None;
            self.start.pending = Some(draft.clone());
            self.start.menu = None;
            let (tx, rx) = std::sync::mpsc::channel();
            self.start_rx = Some(rx);
            let attempt = match &self.start.remote_attempt {
                Some((key, prior)) if *prior == draft => key.clone(),
                _ => format!("rune-start-{}", crate::composer_send::new_key()),
            };
            self.start.remote_attempt = Some((attempt.clone(), draft.clone()));
            let body = serde_json::json!({
                "harnessId": choices["harnessId"], "workspaceId": workspace.id, "workspacePath": workspace.path, "prompt": draft,
                "model": choices.get("model"), "thinkingLevel": choices.get("thinkingLevel"), "permissionMode": choices.get("permissionMode"), "readOnly": false, "clientRequestId": attempt,
            });
            std::thread::spawn(move || {
                let result = client.start_remote_chat(&computer, &workspace.id, &body).map_err(|e| e.to_string())
                    .map(|opened| Started::open(&base, opened.get("chatId").and_then(serde_json::Value::as_str).unwrap_or_default(), opened.get("snapshot"), None));
                let _ = tx.send(StartReply::Created { base, result });
            });
            return;
        }
        if !self.start_project_scoped() {
            self.start.busy = true;
            self.start.error = None;
            self.folders.open = false;
            self.opening = None;
            let (tx, rx) = std::sync::mpsc::channel();
            self.start_rx = Some(rx);
            self.start.pending = Some(draft.clone());
            std::thread::spawn(move || {
                let result = client.bootstrap().map_err(|e| e.to_string()).and_then(|boot| {
                    let workspace = awui_client::Workspace { id: "__home".into(), path: boot.home, name: "home".into(), direnv: None };
                    client.create_chat_with_message(&workspace.path, &choices, &draft)
                        .map_or_else(|error| Started::refused(&base, error), |chat| Ok(Started::open(&base, &chat.chat_id, serde_json::to_value(&chat).ok().as_ref(), None)))
                });
                let _ = tx.send(StartReply::Created { base, result });
            });
            return;
        }
        self.start.busy = true;
        self.opening = None;
        self.start.pending = Some(draft.clone());
        self.start.error = None;
        self.start.menu = None;
        self.folders.open = false;
        // Prepared images and parked pastes travel with the first prompt exactly as a chat's send carries them.
        let prepared_images = crate::composer_send::outgoing(&self.composer.images);
        let attachment_ids = crate::composer_send::attachments_of(&self.composer.pastes);
        let (tx, rx) = std::sync::mpsc::channel();
        self.start_rx = Some(rx);
        std::thread::spawn(move || {
            let send_body = crate::composer_send::body_for(&draft, "normal", &prepared_images, &attachment_ids, false);
            let result = client.create_chat_with_body(&workspace.path, &choices, &send_body)
                .map_or_else(|error| Started::refused(&base, error), |chat| Ok(Started::open(&base, &chat.chat_id, None, None)));
            let _ = tx.send(StartReply::Created { base, result });
        });
    }
    pub(crate) fn choose_workspace(&mut self, workspace: awui_client::Workspace) {

        self.prefs.remember_workspace(&workspace.path);
        self.folders.recent = self.prefs.recent_workspaces();
        self.folders.open = false;
        self.folders.error = None;
        self.folders.loading = false;
        self.start.workspace = Some(workspace);
        self.start.menu = None;
        self.load_start_config(false);
        self.draft.focused = true;
    }
    /// Offline fixtures are safe only without a named real server; they must never masquerade as a live harness.
fn fixtures_allowed(live: bool) -> bool { !live }

    /// Open the start screen in a tab of its own (the tab strip's `+`, a sidebar's New
    /// chat). The chats already open keep their tabs; a start screen already showing is
    /// not doubled.
    pub(crate) fn show_start(&mut self) {
        self.room_stream = None;
        self.room_ui.view = false;
        // A new chat never takes the place of one with something unsent in it.
        let unsent = !self.start.busy && (!self.draft.text.trim().is_empty() || !self.composer.images.is_empty() || !self.composer.pastes.is_empty());
        let fresh = self.session.is_some() || self.opening.is_some() || (unsent && self.is_draft_tab(self.active_tab))
            || (!self.is_draft_tab(self.active_tab) && (self.tab_lifecycle.state.active >= 0 || self.tabs.iter().any(|tab| tab != "New chat")));
        if fresh {
            let harness = self.session.as_ref().and_then(|session| session.value.get("harnessId").and_then(serde_json::Value::as_str)).unwrap_or(&self.nav.harness).to_string();
            let workspace = self.session.as_ref().and_then(|session| session.value.pointer("/workspace/path").and_then(serde_json::Value::as_str)).map(str::to_string)
                .or_else(|| self.start.workspace.as_ref().map(|workspace| workspace.path.clone())).unwrap_or_default();
            let origin = self.session.as_ref().and_then(|session| session.value.get("workspace").cloned())
                .and_then(|value| serde_json::from_value::<awui_client::Workspace>(value).ok());
            self.capture_tab_session();
            self.tab_lifecycle.new_draft(&harness, &workspace);
            if origin.is_some() { self.start.workspace = origin; }
            self.sync_tab_projection();
            // The surface saves what the composer holds under the shown tab, which is the new one by now.
            self.load_draft_tab();
        }
        self.show_start_surface();
    }

    /// Blank the transcript to the start form without touching the tab strip.
    pub(crate) fn show_start_surface(&mut self) {
        crate::voice_ui::stop_reading(self);
        self.cancel_splash();
        self.capture_tab_session();
        self.open.clear();
        self.pending_scroll = None;
        self.memento_session = None;
        self.scrolled_up = false;
        self.session = None;
        self.rotation = None;
        let target = self.remote.target.take();
        self.remote = crate::remote_ui::RemoteLink::default();
        self.remote.target = target;
        self.open_row = None;
        self.opening = None;
        self.picker = None;

        self.player.no_stream = true;
        self.player.stream = None;
        self.player.next_turn_at = f64::INFINITY;
        self.park_page();
        self.messages.clear();
        self.requests.clear();
        self.todos.clear();
        self.jobs = None;
        self.working = false;
        self.close_file();
        self.start.model = None;
        if self.start.harnesses.is_empty() && Self::fixtures_allowed(crate::live_base().is_some()) {
            self.start.harness = "pi".into();
            self.start.harnesses = vec![fixture_harness()];
            self.start.catalog = fixture_catalog();
            if self.start.workspace.is_none() {
                self.start.workspace = Some(awui_client::Workspace { id: "fixture-project".into(), name: "awui".into(), path: "/projects/awui".into(), direnv: None });
            }
        }
        self.start.thinking.clear();
        self.start.permission = self.start.catalog.default_permission_mode.clone();
        self.start.agent = None;
        self.start.menu = None;
        self.start.busy = false;
        self.start.pending = None;
        self.start.error = None;
        self.start_rx = None;
        let active_draft = self.tab_lifecycle.state.tabs.get(self.tab_lifecycle.active_index())
            .filter(|tab| tab.session_id.is_none() && tab.chat_id.is_none() && tab.room_id.is_none())
            .cloned();
        if let Some(tab) = active_draft {
            self.nav.harness = tab.harness_id.clone();
            self.start.harness = tab.harness_id;
            self.start.workspace = self.sessions.workspaces.iter()
                .find(|workspace| workspace.path == tab.workspace_path)
                .cloned()
                .or_else(|| self.start.workspace.take().filter(|project| project.path == tab.workspace_path));
        }
        if self.tab_lifecycle.has_sessions() || self.is_draft_tab(self.tab_lifecycle.active_index()) { self.load_draft_tab(); }
        self.draft.focused = true;
        self.load_start_config(false);
    }
}

fn fixture_catalog() -> awui_client::ModelCatalog {
    awui_client::ModelCatalog {
        models: vec![awui_client::ModelInfo { key: "pi/deepseek-v4.1-flash".into(), provider: "pi".into(), id: "deepseek-v4.1-flash".into(), name: "DeepSeek V4.1 Flash".into(), provider_name: None, reasoning: Some(true), vision: Some(true), levels: vec![], favorite: None, custom: None }],
        default_model: Some(awui_client::DefaultModel { model: "pi/deepseek-v4.1-flash".into(), thinking_level: Some("medium".into()) }),
        thinking_levels: vec!["low".into(), "medium".into(), "high".into()],
        agents: vec![],
        permission_modes: vec![awui_client::PermissionMode { id: "auto-edit".into(), label: "Auto-edit".into(), description: "Edits, asks for commands".into(), caution: None, is_default: Some(true) }],
        default_permission_mode: Some("auto-edit".into()),
    }
}


#[cfg(test)]
mod tests {
    use base64::Engine as _;
    use super::*;

    #[test]
    fn the_setup_reads_the_real_folder_draft_and_config() {
        let mut s = State::new();
        scene(&mut s);
        s.draft = TextEdit::new("Read the diff");
        let set = setup(&s);

        assert_eq!(start_heading(&set).project.as_deref(), Some("awui"));
        assert_eq!(start_send_blocked(&set), None);
        assert!(!s.start.busy);
    }
    #[test]
    fn a_new_chat_does_not_mutate_the_current_session() {
        let mut s = State::new();
        s.draft = TextEdit::new("not a live send");
        s.show_start();
        assert!(s.session.is_none());
        assert_eq!(s.start.harness, "pi");
        assert!(s.draft.focused);
    }

    #[test]
    fn an_offline_send_holds_one_local_first_turn_then_opens_it() {
        let mut s = State::new();
        scene(&mut s);
        s.draft = TextEdit::new("Explain this");
        s.submit_start();
        assert!(!s.start.busy);
        assert_eq!(s.opening.as_ref().map(|o| o.prompt.as_str()), Some("Explain this"));
        assert_eq!(s.turns.len(), 1);
        assert!(s.turns[0].answer.is_empty());
        assert!(s.messages.is_empty());
        assert!(opening_finished(&s, s.now + 0.20));
    }

    #[test]
    fn a_successful_catalog_reload_clears_a_previous_start_error() {
        let mut s = State::new();
        scene(&mut s);
        s.start.error = Some("response could not be decoded: invalid type: null, expected a string at line 1 column 73".into());
        assert!(s.receive_start(StartReply::Catalog { seq: s.start.config_seq, result: Ok((fixture_catalog(), None)) }));
        assert_eq!(s.start.error, None);
    }

    #[test]
    fn a_failed_catalog_refresh_keeps_the_loaded_catalog_and_reports_the_new_error() {
        let mut s = State::new();
        scene(&mut s);
        s.start.error = Some("old error".into());
        assert!(s.receive_start(StartReply::Catalog { seq: s.start.config_seq, result: Err("catalog unavailable".into()) }));
        assert_eq!(s.start.error.as_deref(), Some("catalog unavailable"));
        assert!(!s.start.catalog.models.is_empty());
    }

    #[test]
    fn an_unavailable_harness_cannot_replace_the_available_one() {
        let mut s = State::new();
        scene(&mut s);
        let mut unavailable = fixture_harness();
        unavailable.id = "missing".into();
        unavailable.available = false;
        unavailable.reason = Some("Install it first".into());
        s.start.harnesses.push(unavailable);
        harness_pick(&mut s, "missing".into(), "Missing".into());
        assert_eq!(s.start.harness, "pi");
        assert_eq!(s.start.error.as_deref(), Some("Install it first"));
        assert!(s.start_rx.is_none());
    }

    #[test]
    fn picking_an_agent_moves_the_sidebar_to_its_sessions() {
        let mut s = State::new();
        s.prefs = crate::prefs::Prefs::memory();
        scene(&mut s);
        let mut other = fixture_harness();
        other.id = "other".into();
        s.start.harnesses.push(other);
        harness_pick(&mut s, "other".into(), "Other".into());
        assert_eq!((s.start.harness.as_str(), s.nav.harness.as_str()), ("other", "other"));
    }

    /// The start view plus its overlay layer, so an open menu is clickable and inspectable.
    fn start_runtime(s: State) -> rune::Runtime<State> {
        rune::Runtime::new(s, |s, _cx| {
            let mut layer = Vec::new();
            let mut root = col().w_full().h_full().child(view(s, &mut layer));
            for menu in layer { root = root.child(menu); }
            root
        }, (1200.0, 900.0), rune::Env::new(true, 1.0))
    }

    #[test]
    fn the_harness_chip_wears_its_mark_and_the_menu_names_each_harnesss_state() {
        let mut s = State::new();
        scene(&mut s);
        let mut claude = fixture_harness();
        claude.id = "claude".into();
        claude.display_name = "Claude Code".into();
        claude.accent = "orange".into();
        claude.version = Some("2.1.0".into());
        let mut codex = fixture_harness();
        codex.id = "codex".into();
        codex.display_name = "Codex".into();
        codex.available = false;
        codex.reason = Some("Codex is not signed in".into());
        s.start.harnesses = vec![fixture_harness(), claude, codex];
        let mut rt = start_runtime(s);
        rt.frame(0.0);
        let chip = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("start-agent")).expect("the harness chip is drawn");
        assert_eq!(chip.rect[3], 32.0, "the chip is a composer pill");
        let mark = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("start-agent-mark")).expect("the chip wears the harness's own mark");
        assert_eq!((mark.rect[2], mark.rect[3]), (16.0, 16.0));
        assert!(mark.rect[0] > chip.rect[0] && mark.rect[0] - chip.rect[0] < 20.0, "the mark leads the name inside the chip's inset");

        rt.click("start-agent");
        rt.frame(0.0);
        let labels: Vec<Option<String>> = rt.elements().into_iter().filter(|e| e.role == "option").map(|e| e.label).collect();
        assert_eq!(labels, vec![Some("Pi".into()), Some("Claude Code".into()), Some("Codex".into())], "the list keeps the server's own order and names");
        let blocked = rt.elements().into_iter().find(|e| e.role == "option" && e.label.as_deref() == Some("Codex")).expect("the blocked row");
        assert!(blocked.disabled, "a harness that cannot start is dimmed and presses nothing");

        rt.click_by_role("option", "Claude Code");
        rt.frame(0.0);
        assert_eq!(rt.state.start.harness, "claude", "choosing a row picks that harness");
        assert!(rt.state.start.menu.is_none(), "the menu closes on the pick");
    }

    #[test]
    fn an_image_alone_lets_the_start_send_and_says_what_to_do_with_it() {
        let mut s = State::new();
        scene(&mut s);
        s.draft = TextEdit::new("   ");
        crate::composer_images::add_image_from_bytes(&mut s, "image/png", b"png-bytes", Some(4.0), Some(2.0));
        assert_eq!(setup(&s).images, 1.0, "the shared rule reads the staged images");
        assert_eq!(awui_view::start_screen::start_action(&setup(&s)), awui_view::start_screen::StartAction::Send, "an image-only first message is allowed");
        assert_eq!(first_prompt(&s.draft.text, &s.composer.refs, s.composer.images.len()), "Look at the attached image.", "an image's token is not prose");
        s.draft = TextEdit::new(" Read this ");
        assert_eq!(first_prompt(&s.draft.text, &s.composer.refs, 1), "Read this", "a draft keeps its own words");
        assert_eq!(first_prompt("  ", &[], 0), "", "nothing is invented without an image");
    }

    #[test]
    fn the_start_bar_attaches_images_and_an_os_drop_takes_only_image_files() {
        let mut s = State::new();
        scene(&mut s);
        let mut rt = start_runtime(s);
        rt.frame(0.0);
        let attach = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("start-attach")).expect("the attach button is drawn");
        assert_eq!(attach.label.as_deref(), Some("Attach images"));
        assert_eq!((attach.rect[2], attach.rect[3]), (32.0, 32.0), "it is the composer's own 32 px icon button");
        rt.settle_all();
        rt.frame(0.0);
        let send = |rt: &rune::Runtime<State>| rt.elements().into_iter().find(|e| e.key.as_deref() == Some("composer-send")).expect("the send button");
        assert!(send(&rt).disabled && !send(&rt).focusable, "an empty start cannot send");
        assert_eq!(send(&rt).fill, rt.state.theme.hover(), "disabled Send uses the web's hover surface");

        rt.update(|s, _| crate::composer_images::add_image_from_bytes(s, "image/png", b"png-bytes", Some(4.0), Some(2.0)));
        rt.frame(0.0);
        rt.settle_all();
        rt.frame(0.0);
        let read = |key: &str| rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key) && !e.exiting).map(|e| e.rect).unwrap_or_else(|| panic!("{key} has no layout"));
        let (input, chips, bar) = (read("composer-input"), read("composer-chips"), read("start-controls"));
        assert!(chips[1] + chips[3] <= input[1] && input[1] + input[3] <= bar[1], "the attachments {:?}, the prompt {:?}, then the controls {:?}", chips, input, bar);
        assert_eq!(start_send_blocked(&setup(&rt.state)), None, "an image alone sends, as the web's start screen allows ({} staged, draft {:?})", rt.state.composer.images.len(), rt.state.draft.text);
        assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("image-chip-1")), "the chip sits above the bar");

        let dir = std::env::temp_dir().join(format!("awui-start-drop-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let image = dir.join("shot.png");
        std::fs::write(&image, base64::Engine::decode(&base64::engine::general_purpose::STANDARD, "iVBORw0KGgoAAAANSUhEUgAAAAgAAAAICAYAAADED76LAAAAFElEQVR4nGP8z8DwnwEKmBgYGJ4BACTUA/9rVnpxAAAAAElFTkSuQmCC").unwrap()).unwrap();
        let note = dir.join("notes.txt");
        std::fs::write(&note, b"hi").unwrap();
        rt.update(|s, _| drop_start_files(s, &[note.clone(), image.clone()]));
        rt.frame(0.0);
        assert_eq!(rt.state.composer.images.len(), 2, "only the dropped image attached; a text file is not a start-screen attachment");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_changed_catalog_drops_missing_picks_but_keeps_the_valid_permission() {
        let mut s = State::new();
        s.start.model = Some("not/offered".into());
        s.start.thinking = "ultra".into();
        s.start.permission = Some("auto-edit".into());
        s.apply_start_catalog(fixture_catalog());
        assert_eq!(s.start.model, None);
        assert_eq!(s.start.thinking, "");
        assert_eq!(s.start.permission.as_deref(), Some("auto-edit"));
        assert_eq!(s.start.model_name, "DeepSeek V4.1 Flash");
    }

    #[test]
    fn offline_fixtures_cannot_substitute_for_a_real_server() {
        assert!(State::fixtures_allowed(false));
        assert!(!State::fixtures_allowed(true));
    }


    #[test]
    fn a_missing_project_is_seen_by_the_shared_send_rule() {
        let mut s = State::new();
        folderless(&mut s);
        s.draft = TextEdit::new("Review this");
        assert_eq!(awui_view::start_screen::start_action(&setup(&s)), awui_view::start_screen::StartAction::PickFolder);
    }

    #[test]
    fn the_sheet_holds_still_while_writing_and_off_in_reduced_motion() {
        let mut s = State::new();
        scene(&mut s);
        s.reduced = true;
        s.now = 10.0;
        assert_eq!(awui_view::hero_grid::sheet_offset(0.0), 0.0);
        assert_eq!(awui_view::hero_grid::sheet_offset(4000.0), 0.0);
    }

    #[test]
    fn the_effort_menu_offers_the_chosen_models_own_levels() {
        let mut s = State::new();
        scene(&mut s);
        // The harness lists three levels; this model takes two of its own. The menu must use the model's.
        s.start.catalog.thinking_levels = vec!["low".into(), "medium".into(), "high".into()];
        s.start.catalog.models[0].levels = vec!["low".into(), "xhigh".into()];
        // A short name keeps the level inside the chip's one-line cap, as the web's shortName does.
        s.start.catalog.models[0].name = "Flash".into();
        s.start.catalog.models[0].provider_name = None;
        let mut rt = start_runtime(s);
        rt.frame(0.0);
        rt.click("start-model");
        rt.frame(0.0);
        assert!(!rt.elements().iter().any(|e| e.role == "slider"), "the model picker leaves the level to its own menu");
        crate::picker_ui::close(&mut rt.state);
        rt.frame(0.0);
        rt.click("start-effort");
        rt.frame(0.0);
        // The keyboard moves the shared slider one stop at a time, whatever the popover's visible width is.
        rt.focus_by_role_in("start-effort-menu", "slider", "Effort");
        rt.key(rune::KeyEvent { key: rune::Key::Right, mods: rune::Mods::default() });
        rt.key(rune::KeyEvent { key: rune::Key::Right, mods: rune::Mods::default() });
        rt.frame(0.0);
        assert_eq!(rt.state.start.thinking, "xhigh", "the stop maps across the chosen model's own levels");
        // The level's own segment says it, and the model's says the model alone.
        rt.key(rune::KeyEvent { key: rune::Key::Escape, mods: rune::Mods::default() });
        rt.frame(0.0);
        assert!(rt.state.start.menu.is_none(), "Escape closes the menu");
        assert!(rt.elements().iter().any(|e| e.path.contains("start-effort") && e.text.as_deref() == Some("Extra high")), "the effort segment names the level");
        assert!(!rt.elements().iter().any(|e| e.path.contains("start-model") && e.text.as_deref().is_some_and(|t| t.contains("Extra"))), "the model segment does not");
    }

    #[test]
    fn a_new_tab_keeps_the_open_tabs_and_the_sidebar() {
        let mut s = State::new();
        s.session = Some(crate::session::Session::recorded("http://127.0.0.1:1", "one", serde_json::json!({
            "chatId": "one", "harnessId": "pi", "status": "idle", "title": "one",
            "items": [], "pending": [], "capabilities": {},
            "workspace": {"id": "ws", "path": "/workspace/demo", "name": "demo"}
        })));
        s.tabs = vec!["one".into()];
        s.tab_ids = vec!["one".into()];
        s.tab_rows = vec![0];
        s.active_tab = 0;
        s.sidebar_pref = Some(true);
        s.player.no_stream = true;
        s.show_start();
        assert_eq!(s.tabs, vec!["one".to_string(), "New chat".to_string()], "the open tab stays and the new chat gets its own");
        assert_eq!(s.active_tab, 1, "the new tab is the one shown");
        assert!(s.is_draft_tab(1), "the new tab is a draft");
        assert_eq!(s.sidebar_pref, Some(true), "the person's sidebar choice is untouched");
        let mut rt = rune::Runtime::new(s, crate::view, (1200.0, 844.0), rune::Env::new(true, 1.0));
        rt.frame(0.0);
        let keys: Vec<String> = rt.elements().into_iter().filter_map(|e| e.key).collect();
        assert!(keys.iter().any(|key| key == "tabs"), "the tab strip stays over the start screen");
        assert!(keys.iter().any(|key| key == "sidebar-head"), "the sidebar stays");
    }

    #[test]
    fn an_empty_start_screen_does_not_restart_the_demo_stream() {
        let mut s = State::new();
        scene(&mut s);
        s.player.tick(&mut s.messages, 1.0, 0.016);
        assert!(s.messages.is_empty());
        assert!(s.player.no_stream);
    }

    #[test]
    fn a_live_preview_ends_at_its_deadline_or_its_own_first_turn() {
        let mut s = State::new();
        scene(&mut s);
        s.opening = Some(Opening { chat_id: "chat-1".into(), prompt: "Read this".into(), at: s.now, fixture: false });
        let at = s.opening.as_ref().expect("held first send").at;
        assert!(!opening_finished(&s, at + 0.20));
        assert!(opening_finished(&s, at + 0.65));
        s.now = at + 0.20;
        s.turns.push(crate::fixture::plain());
        assert!(!opening_finished(&s, s.now));
    }

    #[test]
    fn start_menus_permission_shield_and_blind_note_match_web() {
        let mut s = State::new();
        scene(&mut s);
        s.start.harnesses = vec![fixture_harness()];
        s.start.harnesses[0].accent = "ok".into();
        s.start.catalog.permission_modes = vec![
            awui_client::PermissionMode { id: "default".into(), label: "Ask first".into(), description: "Asks before edits and commands".into(), caution: None, is_default: Some(true) },
            awui_client::PermissionMode { id: "bypass".into(), label: "Bypass".into(), description: "Runs everything without asking".into(), caution: Some(true), is_default: None },
        ];
        s.start.permission = Some("default".into());
        s.start.catalog.models[0].vision = Some(false);
        crate::composer_images::add_image_from_bytes(&mut s, "image/png", b"png-bytes", Some(4.0), Some(2.0));
        assert_eq!(s.start_agent_label(), "Harness default");

        let mut rt = start_runtime(s);
        rt.frame(0.0);
        // `ok` accent harness renders a neutral muted shield rather than repeating its hue.
        assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("shield") && e.path.contains("start-permission")), "shield drawn");
        // Blind hint appears once, above the input, not beside the image tile.
        let note = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("image-file-only-note")).expect("blind note");
        let input = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("composer-input")).expect("input");
        assert!(note.rect[1] + note.rect[3] <= input.rect[1] + 0.5);
        assert_eq!(rt.elements().iter().filter(|e| e.text.as_deref() == Some("Sent as a file: this model can't see images")).count(), 1);

        // Permission menu is 300px wide, wrapped, caution mode name uses `warn`.
        rt.click("start-permission");
        rt.frame(0.0);
        let pm = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("start-permission-menu")).expect("perm menu");
        assert!((pm.rect[2] - 300.0).abs() <= 1.0, "perm menu width {}", pm.rect[2]);
        let bypass_txt = rt.elements().into_iter().find(|e| e.text.as_deref() == Some("Bypass")).expect("bypass label");
        assert_eq!(bypass_txt.text_color, Some(rt.state.theme.warn));
        rt.key(rune::KeyEvent { key: rune::Key::Escape, mods: rune::Mods::default() });
        rt.frame(0.0);
        assert!(rt.state.start.menu.is_none());

        // Harness menu hugs >=240px and <=340px with neutral current fill.
        rt.click("start-agent");
        rt.frame(0.0);
        let hm = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("start-agent-menu")).expect("harness menu");
        assert!(hm.rect[2] >= 239.0 && hm.rect[2] <= 341.0, "harness menu width {}", hm.rect[2]);
        let h0 = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("start-agent-0")).expect("harness option");
        assert_eq!(h0.fill, rt.state.theme.hover());
    }

    #[test]
    fn the_grid_is_solid_at_its_centre_and_gone_at_its_edge() {
        assert!(grid_alpha(144.0, 109.44, 288.0) > 0.9);
        assert_eq!(grid_alpha(0.0, 0.0, 288.0), 0.0);
        for polarity in [Theme::dark(), Theme::light()] { let _ = polarity; }
    }
}
