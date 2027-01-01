//! The footer theme menu (`ThemeMenu.tsx`) and the Appearance scheme-library writes
//! (`ThemeLibrary.tsx`, minus the editor, which is the next slice).
//!
//! The menu offers System, Light, Dark, then every usable scheme, each with its small
//! swatch and a check on the current one. Pointing at a row (hover, or the arrow keys)
//! previews it on the whole window; leaving, Escape, Tab, or closing without choosing
//! puts the committed theme back. Choosing saves at once through `PUT /api/settings`
//! (the web's `chooseTheme`), optimistically, and goes back when the server refuses.
//! "Manage themes…" opens Settings at Appearance.
//!
//! The library writes act on the server's files at once, like the web's: Upload reads a
//! `.yml` through the file picker and POSTs its text, New, Duplicate and Edit open the
//! theme editor (`theme_editor.rs`), Export fetches the file and writes it through a save
//! dialog, and Delete answers the YAML its Undo toast POSTs back under the same id. The
//! theme in use cannot be deleted.
use awui_client::{ThemeChoice, ThemeList};
use rune::{Align, Color, Curve, El, ScrollSpec, Side, col, el, row, text};

use crate::appearance_ui;
use crate::theme::{self, Theme};
use crate::ui::{icon, icon_button, icons as ui_icons};
use crate::State;

/// An uploaded theme file is read only this far; the server refuses past 64 KB anyway.
const MAX_UPLOAD: usize = 64 * 1024;

/// One finished library write, with the refreshed list its worker read on the way back.
pub enum LibReply {
    Created { verb: String, name: String, list: ThemeList },
    Refreshed { list: ThemeList },
    Deleted { id: String, yaml: String, name: String, list: ThemeList },
    Exported { file_name: String, text: String },
}

/// The options the menu offers now: the shared model over the library read so far.
pub fn options(s: &State) -> Vec<awui_view::themes::ThemeOption> {
    appearance_ui::theme_options(s)
}

/// The committed choice's stable key (`currentThemeKey`): the library pick for a scheme,
/// the bare mode otherwise. The pick is the accepted settings value, else the list's.
pub fn committed_key(s: &State) -> String {
    let scheme = s.appearance.theme_scheme.clone().or_else(|| s.appearance.library.as_ref().and_then(|list| list.selected.clone()));
    match &s.appearance.theme {
        Some(ThemeChoice::Light) => "light".into(),
        Some(ThemeChoice::Dark) => "dark".into(),
        Some(ThemeChoice::System) => "system".into(),
        Some(ThemeChoice::Base16 | ThemeChoice::Custom) => awui_view::themes::scheme_key(scheme.as_deref()),
        None => {
            if s.appearance.server_theme.vars.is_empty() { "system".into() } else { awui_view::themes::scheme_key(scheme.as_deref()) }
        }
        Some(ThemeChoice::Other(_)) => "system".into(),
    }
}

/// The trigger's word: the current option's label, "System" before any list is read.
pub fn current_name(s: &State) -> String {
    let key = committed_key(s);
    options(s).into_iter().find(|option| option.key == key).map(|option| option.label).unwrap_or_else(|| "System".into())
}

fn committed_theme(s: &State) -> Theme {
    appearance_ui::resolve_theme(s.appearance.theme.as_ref(), Some(&s.appearance.server_theme), s.settings.light)
}

/// Paint a look on the whole window, kits and memoized transcript included (the preview's way and the committed way back).
pub(crate) fn paint(s: &mut State, theme: Theme) {
    s.theme = theme;
    s.kit = crate::kit_for(&s.theme);
    s.chat_kit = s.kit.with_text_scale(s.appearance.text_scale);
    s.refresh_transcript_memo();
}

/// What choosing or pointing at `option` paints: built-ins from their own tokens, System from
/// the device, a scheme from its entry's vars over its polarity's built-in (web `optionLook`).
fn option_theme(option: &awui_view::themes::ThemeOption, device_light: bool) -> Theme {
    let device = if device_light { Theme::light() } else { Theme::dark() };
    match &option.entry {
        Some(entry) => {
            let base = match entry.polarity { awui_view::themes::Polarity::Dark => Theme::dark(), awui_view::themes::Polarity::Light => Theme::light() };
            let server = awui_client::ServerTheme { source: "file".into(), name: Some(entry.name.clone()), polarity: Some(match entry.polarity { awui_view::themes::Polarity::Dark => "dark", awui_view::themes::Polarity::Light => "light" }.into()), vars: entry.vars.clone(), ..Default::default() };
            base.with_server(&server)
        }
        None => match option.theme {
            ThemeChoice::Light => Theme::light(),
            ThemeChoice::Dark => Theme::dark(),
            _ => device,
        },
    }
}

/// Point at row `index`: it becomes active and previews on the window.
pub fn preview(s: &mut State, index: usize) {
    let list = options(s);
    let Some(option) = list.get(index) else { return };
    let theme = option_theme(option, s.settings.light);
    s.appearance.theme_menu_active = index;
    s.appearance.theme_previewing = true;
    paint(s, theme);
}

/// Back to the committed theme, after a preview.
pub fn end_preview(s: &mut State) {
    if !s.appearance.theme_previewing { return; }
    s.appearance.theme_previewing = false;
    let theme = committed_theme(s);
    paint(s, theme);
}

/// Close the menu without choosing: the committed theme comes back.
pub fn close_menu(s: &mut State) {
    end_preview(s);
    s.appearance.theme_menu = false;
}

/// Read the library again, as the web does on open, so a theme added elsewhere shows.
pub fn refresh_library(s: &mut State) {
    let Some(client) = crate::metadata_client(s) else { return };
    let (tx, rx) = std::sync::mpsc::channel();
    s.appearance.library_rx = Some(rx);
    std::thread::spawn(move || {
        let _ = tx.send(client.themes().map_err(|error| error.to_string()));
    });
}

/// Open from `anchor` (the footer trigger or the rail's), pointed at the current choice.
pub fn open_menu(s: &mut State, anchor: &str) {
    let key = committed_key(s);
    let at = options(s).iter().position(|option| option.key == key).unwrap_or(0);
    s.appearance.theme_menu = true;
    s.appearance.theme_menu_anchor = anchor.to_string();
    s.appearance.theme_menu_active = at;
    refresh_library(s);
}

/// Choose `option`: paint it now, save it for every device, and go back if the save is refused.
pub fn choose(s: &mut State, option: &awui_view::themes::ThemeOption) -> bool {
    if !s.appearance.theme_menu { return false; }
    let before = (s.appearance.theme.clone(), s.appearance.theme_scheme.clone(), s.appearance.server_theme.clone());
    s.appearance.theme_previewing = false;
    s.appearance.theme_menu = false;
    s.appearance.theme = Some(option.theme.clone());
    let scheme = matches!(option.theme, ThemeChoice::Base16 | ThemeChoice::Custom);
    if scheme {
        s.appearance.theme_scheme = option.theme_scheme.clone();
        if let Some(entry) = &option.entry {
            s.appearance.server_theme = view_entry_server_theme(entry);
        }
    }
    let theme = committed_theme(s);
    paint(s, theme);
    let Some(client) = crate::metadata_client(s) else {
        s.appearance.theme_error = Some("This window has no server, so the theme cannot be saved.".into());
        return true;
    };
    let patch = if scheme {
        serde_json::json!({"theme": option.theme, "themeScheme": option.theme_scheme})
    } else {
        serde_json::json!({"theme": option.theme})
    };
    s.appearance.theme_save_before = Some(before);
    let (tx, rx) = std::sync::mpsc::channel();
    s.appearance.theme_save_rx = Some(rx);
    std::thread::spawn(move || {
        let _ = tx.send(client.save_settings(&patch).map_err(|error| error.to_string()));
    });
    true
}

/// One row's element key, from its option key (`scheme:<id>` reads `scheme-<id>`).
fn row_key(option_key: &str) -> String {
    format!("theme-opt-{}", option_key.replace(':', "-"))
}

/// The footer and rail trigger: the palette glyph named for the current theme, like the web's.
pub fn trigger(s: &State, key: &str) -> El {
    let t = &s.theme;
    let open = s.appearance.theme_menu && s.appearance.theme_menu_anchor == key;
    let key = key.to_string();
    let press_key = key.clone();
    icon_button(key, ui_icons::PALETTE, &format!("Theme: {}", current_name(s)), t.muted, t)
        .expanded(open)
        .on_press(move |s: &mut State, tx: &mut rune::Tx| {
            if s.appearance.theme_menu && s.appearance.theme_menu_anchor == press_key {
                close_menu(s);
                tx.return_focus(press_key.clone(), true);
            } else {
                open_menu(s, &press_key);
                let current = committed_key(s);
                tx.focus(row_key(&current), true);
            }
        })
}

fn menu_key(s: &mut State, key: &rune::KeyEvent, tx: &mut rune::Tx) -> bool {
    let list = options(s);
    if list.is_empty() { return false; }
    let last = list.len() - 1;
    let active = s.appearance.theme_menu_active.min(last);
    match &key.key {
        rune::Key::Down => { preview(s, (active + 1).min(last)); true }
        rune::Key::Up => { preview(s, active.saturating_sub(1)); true }
        rune::Key::Home => { preview(s, 0); true }
        rune::Key::End => { preview(s, last); true }
        rune::Key::Enter => {
            let anchor = s.appearance.theme_menu_anchor.clone();
            let picked = list.get(active).is_some_and(|option| choose(s, &option.clone()));
            if picked { tx.return_focus(anchor, true); }
            picked
        }
        rune::Key::Text(text) if text == " " => {
            let anchor = s.appearance.theme_menu_anchor.clone();
            let picked = list.get(active).is_some_and(|option| choose(s, &option.clone()));
            if picked { tx.return_focus(anchor, true); }
            picked
        }
        rune::Key::Tab => { close_menu(s); true }
        _ => false,
    }
}

/// One menu row: the small swatch, the name, a quiet note, and a check on the current choice.
/// Pointing at it (hover or focus) previews it; pressing it chooses it.
fn menu_row(s: &State, option: &awui_view::themes::ThemeOption, index: usize) -> El {
    let t = &s.theme;
    let key = committed_key(s);
    let current = option.key == key;
    let active = index == s.appearance.theme_menu_active;
    let option = option.clone();
    let pressed = option.clone();
    let mut r = row()
        .key(row_key(&option.key))
        .role("menuitemradio")
        .label(option.label.clone())
        .checked(current)
        .focusable(true)
        .w_full()
        .h(36.0)
        .px(10.0)
        .gap(8.0)
        .radius(8.0)
        .center_y()
        .fill(if current { t.active() } else if active && s.appearance.theme_previewing { t.hover() } else { Color::TRANSPARENT })
        .hover(t.hover())
        .on_hover(move |s: &mut State| preview(s, index))
        .focus_selected(current)
        .on_focus_change(move |s: &mut State, focused: bool, _tx: &mut rune::Tx| {
            // As the web's onFocus: arriving on the already-active row previews nothing.
            if focused && index != s.appearance.theme_menu_active { preview(s, index); }
        })
        .on_press(move |s: &mut State, tx: &mut rune::Tx| {
            let anchor = s.appearance.theme_menu_anchor.clone();
            if choose(s, &pressed) { tx.return_focus(anchor, true); }
        })
        .child(el().w(2.0).h(26.0).radius(1.0).fill(if active && !current { t.muted } else { Color::TRANSPARENT }))
        .child(swatch(s, &option))
        .child(text(option.label.clone()).font(if current { theme::heading() } else { theme::body_medium_13() }).color(t.text).truncate().grow(1.0).min_w(0.0));
    if let Some(note) = &option.note {
        r = r.child(text(note.clone()).font(theme::label()).color(t.muted).truncate());
    }
    if current {
        r = r.child(icon("theme-check", ui_icons::CHECK, 14.0, t.muted));
    }
    crate::ripple::row(r.press_on_return(), &row_key(&option.key), 8.0, t.text, 0.16)
}

/// The menu, popped from its trigger on the menu spring and left quickly, never sprung.
pub fn menu(s: &State) -> El {
    let t = &s.theme;
    let list = options(s);
    let builtins = list.iter().filter(|option| option.entry.is_none()).count();
    let narrow = crate::ui::narrow();
    let mut rows = col().key("theme-list").role("menu").label("Theme").focus_group().w_full().gap(2.0).on_key(|s: &mut State, key: &rune::KeyEvent, tx: &mut rune::Tx| menu_key(s, key, tx));
    rows = rows.child(text("Theme").font(theme::label()).color(t.muted).px(10.0).pt(8.0).pb(4.0));
    for (index, option) in list.iter().enumerate() {
        if index == builtins && builtins > 0 {
            rows = rows.child(text("Schemes").font(theme::label()).color(t.muted).px(10.0).pt(8.0).pb(4.0));
        }
        rows = rows.child(menu_row(s, option, index));
    }
    // Leaving the list (not one row for the next) puts the committed theme back.
    let rows = rows.on_hover_change(|s: &mut State, inside: bool, _tx: &mut rune::Tx| {
        if !inside { end_preview(s); }
    });
    let scrolled = col().key("theme-list-scroll").w_full().max_h(520.0).scroll(ScrollSpec { stick_bottom: false }).child(rows);
    col()
        .key("theme-menu")
        .anchored(s.appearance.theme_menu_anchor.clone(), Side::Top, if narrow { Align::End } else { Align::Start }, 8.0)
        .w(300.0)
        .padding(6.0)
        .gap(2.0)
        .radius(14.0)
        .fill(t.raised())
        .border(1.0, t.hairline())
        .shadow(16.0, 28.0, t.bg.alpha(0.55))
        .on_escape(|s: &mut State, tx: &mut rune::Tx| {
            let anchor = s.appearance.theme_menu_anchor.clone();
            close_menu(s);
            tx.return_focus(anchor, true);
        })
        .transition(theme::pop_up())
        .transition_motion(theme::SPRING_ANIM, theme::LEAVE)
        .child(scrolled)
        .child(el().key("theme-manage-rule").w_full().h(1.0).fill(t.hairline()))
        .child(
            crate::ripple::row(row()
                .key("theme-manage")
                .role("menuitem")
                .label("Manage themes…")
                .focusable(true)
                .w_full()
                .h(38.0)
                .px(10.0)
                .gap(8.0)
                .radius(8.0)
                .center_y()
                .hover(t.hover())
                .on_press(|s: &mut State| {
                    close_menu(s);
                    s.settings.section = crate::settings_ui::section_at("look");
                    s.open_settings();
                })
                .child(text("Manage themes…").font(theme::body_medium_13()).color(t.text_2)), "theme-manage", 8.0, t.text, 0.16),
        )
}

/// A shared-model entry as the wire theme the window paints from.
fn view_entry_server_theme(entry: &awui_view::themes::ThemeEntry) -> awui_client::ServerTheme {
    let info = awui_view::themes::entry_info(entry);
    awui_client::ServerTheme { source: info.source, name: Some(info.name), polarity: Some(match info.polarity { awui_view::themes::Polarity::Dark => "dark", awui_view::themes::Polarity::Light => "light" }.into()), vars: info.vars, ..Default::default() }
}

/// The small swatch (`ThemeSwatch` at `sm`, 30 by 20): a sidebar strip, one line, three chips,
/// drawn from the scheme's own vars or the built-in's tokens. System shows both halves.
pub fn swatch(s: &State, option: &awui_view::themes::ThemeOption) -> El {
    let t = &s.theme;
    let face = |theme: &Theme, width: f32, name: &str| -> El {
        // A half-width face (System's split) keeps two chips and a shorter line, as the web's sm swatch
        // drops what would be dust; nothing may clip at the face's edge.
        let small = width < 30.0;
        let chips: &[Color] = if small { &[theme.danger, theme.warn] } else { &[theme.danger, theme.warn, theme.ok] };
        let mut main = col().key("sw-main").grow(1.0).min_w(0.0).px(3.0).py(4.0).gap(3.0);
        main = main.child(el().w(if small { 6.0 } else { 14.0 }).h(3.0).radius(1.5).fill(theme.text));
        let mut chip_row = row().key("sw-chips").gap(if small { 1.0 } else { 2.0 });
        for colour in chips {
            let dot = if small { 4.0 } else { 5.0 };
            chip_row = chip_row.child(el().size(dot, dot).radius(dot / 2.0).fill(*colour));
        }
        main = main.child(chip_row);
        row()
            .key(format!("sw-face-{name}"))
            .w(width)
            .h(20.0)
            .fill(theme.bg)
            .child(col().key("sw-side").w(if small { 5.0 } else { 8.0 }).h_full().px(2.0).py(3.0).child(el().w(if small { 1.0 } else { 4.0 }).h(3.0).radius(1.0).fill(theme.accent)).fill(theme.surface))
            .child(main)
    };
    let mut box_el = row().key("theme-swatch").size(30.0, 20.0).radius(4.0).border(1.0, t.hairline_strong()).clip_rounded(4.0).fill(t.surface);
    box_el = match &option.entry {
        Some(entry) => {
            let base = view_entry_server_theme(entry);
            let painted = {
                let seed = match entry.polarity { awui_view::themes::Polarity::Dark => Theme::dark(), awui_view::themes::Polarity::Light => Theme::light() };
                seed.with_server(&base)
            };
            box_el.child(face(&painted, 30.0, "scheme"))
        }
        None => match option.theme {
            ThemeChoice::System => box_el.child(face(&Theme::light(), 15.0, "light")).child(face(&Theme::dark(), 15.0, "dark")),
            ThemeChoice::Light => box_el.child(face(&Theme::light(), 30.0, "light")),
            _ => box_el.child(face(&Theme::dark(), 30.0, "dark")),
        },
    };
    box_el
}

/// The web's `repeat(auto-fill, minmax(132px, 1fr))` for the scheme cards: as many 132 px
/// tracks as fit with their 10 px gaps, then the free room shared evenly between them.
pub(crate) fn scheme_grid(width: f32) -> (usize, f32) {
    const MIN: f32 = 132.0;
    const GAP: f32 = 10.0;
    let cols = (((width + GAP) / (MIN + GAP)).floor() as usize).max(1);
    let card = ((width - GAP * (cols - 1) as f32) / cols as f32).max(1.0);
    (cols, card)
}

/// The card swatch (`ThemeSwatch` at `md`): the scheme as a miniature app, drawn from its own
/// tokens — a sidebar, two text lines, the six status chips and a composer with an accent send.
/// A broken scheme is the hatched face alone, never its palette. The whole preview is one
/// [`Shape`], so every measure is a percentage of the card exactly as the web's CSS draws it.
fn swatch_md(s: &State, entry: Option<&awui_client::ThemeEntry>, broken: bool, w: f32) -> El {
    let t = &s.theme;
    let h = (w * 9.0 / 16.0).round();
    if broken {
        let mut shape = rune::Shape::new().view_box(w, h).rect([0.0, 0.0, w, h], t.surface_2);
        // The web's repeating 135° hatch: 6 px bands on a 12 px pitch, the two surfaces alternating.
        let mut x = -h;
        while x < w + h {
            shape = shape.line([x, h], [x + h, 0.0], 6.0, rune::LineCap::Butt, t.surface);
            x += 12.0;
        }
        return el().key("theme-swatch-broken").w(w).h(h).radius(8.0).border(1.0, t.hairline_strong()).clip_rounded(8.0).shape(shape);
    }
    let painted = entry.map_or_else(|| t.clone(), |entry| {
        let base = view_entry_server_theme(&appearance_ui::view_entries(&ThemeList { themes: vec![entry.clone()], selected: None, writable: false, max: 0 })[0]);
        let seed = match entry.polarity {
            awui_client::ThemePolarity::Dark => Theme::dark(),
            awui_client::ThemePolarity::Light => Theme::light(),
        };
        seed.with_server(&base)
    });
    el().key("theme-swatch-md").w(w).h(h).radius(8.0).border(1.0, t.hairline_strong()).clip_rounded(8.0).shape(miniature(&painted, w, h))
}

/// The same card for a look that is not a library entry: one theme, or two halves for System (light, then dark).
pub(crate) fn swatch_of(s: &State, faces: &[Theme], w: f32) -> El {
    let h = (w * 9.0 / 16.0).round();
    let part = w / faces.len().max(1) as f32;
    let mut card = row().key("theme-swatch-md").w(w).h(h).radius(8.0).border(1.0, s.theme.hairline_strong()).clip_rounded(8.0);
    for (i, face) in faces.iter().enumerate() {
        let whole = el().key(format!("sw-face-{i}")).absolute(-part * i as f32, 0.0).w(w).h(h).shape(miniature(face, w, h));
        card = card.child(el().key(format!("sw-half-{i}")).w(part).h(h).clip_rounded(0.0).child(whole));
    }
    card
}

/// An app drawn in a theme's own tokens, `w` by `h`.
fn miniature(painted: &Theme, w: f32, h: f32) -> rune::Shape {
    let line = |shape: rune::Shape, x: f32, y: f32, w: f32, h: f32, r: f32, c: Color| shape.rounded_rect([x, y, w, h], r, c);
    let mut shape = rune::Shape::new().view_box(w, h).rect([0.0, 0.0, w, h], painted.bg);
    // The sidebar: surface, three bars (the middle one accent), 9% top and 4% side padding.
    let side_w = 0.28 * w;
    shape = shape.rect([0.0, 0.0, side_w, h], painted.surface);
    let bar_h = (0.06 * h).max(2.0);
    for (i, ink) in [painted.text_2.alpha(0.55), painted.accent, painted.text_2.alpha(0.55)].into_iter().enumerate() {
        shape = line(shape, 0.04 * w, 0.09 * w + i as f32 * (bar_h + 0.08 * h), side_w - 0.08 * w, bar_h, (bar_h / 2.0).min(2.0), ink);
    }
    // The two text lines and the six chips.
    let main_x = side_w + 0.07 * w;
    let main_w = w - side_w - 0.14 * w;
    shape = line(shape, main_x, 0.09 * w, 0.82 * main_w, bar_h, (bar_h / 2.0).min(2.0), painted.text);
    let y2 = 0.09 * w + bar_h + 0.07 * h;
    shape = line(shape, main_x, y2, 0.56 * main_w, bar_h, (bar_h / 2.0).min(2.0), painted.text_2);
    let chip_d = 0.125 * main_w;
    let chips_y = y2 + bar_h + 0.07 * h;
    for (i, ink) in [painted.danger, painted.warn, painted.ok, painted.info, painted.accent, painted.thinking].into_iter().enumerate() {
        shape = shape.rounded_rect([main_x + i as f32 * (chip_d + 0.05 * main_w), chips_y, chip_d, chip_d], chip_d / 2.0, ink);
    }
    // The composer: surface-2 with the accent send at its right, bottom-aligned by margin-top:auto.
    let input_h = 0.16 * h;
    let input_y = h - 0.07 * w - input_h;
    shape = line(shape, main_x, input_y, main_w, input_h, 3.0, painted.surface_2);
    let send_d = 0.6 * input_h;
    shape.rounded_rect([main_x + main_w - 0.04 * main_w - send_d, input_y + (input_h - send_d) / 2.0, send_d, send_d], send_d / 2.0, painted.accent)
}

/// The frame loop's theme work: a finished menu save (apply or revert), a library write's
/// answer, and the file dialogs a button press asked for.
pub fn poll(s: &mut State, tx: &mut rune::Tx) -> bool {
    let mut changed = false;
    // The library read's answer (the frame poll drains the same channel first when both run).
    if let Some(rx) = &s.appearance.library_rx {
        match rx.try_recv() {
            Ok(Ok(list)) => {
                s.appearance.library = Some(list);
                s.appearance.library_error = None;
                s.appearance.library_rx = None;
                changed = true;
            }
            Ok(Err(error)) => {
                s.appearance.library_error = Some(format!("Could not read the server's theme library: {error}"));
                s.appearance.library_rx = None;
                changed = true;
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => tx.wake_after(std::time::Duration::from_millis(16)),
            Err(std::sync::mpsc::TryRecvError::Disconnected) => s.appearance.library_rx = None,
        }
    }
    if s.appearance.theme_upload_wanted {
        s.appearance.theme_upload_wanted = false;
        pick_theme_file(tx);
    }
    if let Some((file_name, text)) = s.appearance.theme_export_wanted.take() {
        save_theme_file(tx, &file_name, &text);
    }
    if let Some(rx) = &s.appearance.theme_save_rx {
        match rx.try_recv() {
            Ok(Ok(server)) => {
                s.appearance.theme_save_rx = None;
                let before = s.appearance.theme_save_before.take();
                s.appearance.theme = server.values.theme.clone();
                s.appearance.theme_scheme = server.values.theme_scheme.clone();
                if let Some(list) = &mut s.appearance.library {
                    list.selected = server.values.theme_scheme.clone();
                }
                rebase_draft(s, server, before.as_ref());
                if matches!(s.appearance.theme, Some(ThemeChoice::Base16 | ThemeChoice::Custom)) {
                    crate::read_current_theme(s);
                }
                if s.appearance.theme_menu {
                    // A save that lands while the menu reopened must not repaint over a preview.
                } else if !s.appearance.theme_previewing {
                    let theme = committed_theme(s);
                    paint(s, theme);
                }
                changed = true;
            }
            Ok(Err(error)) => {
                s.appearance.theme_save_rx = None;
                if let Some((theme, scheme, server_theme)) = s.appearance.theme_save_before.take() {
                    s.appearance.theme = theme;
                    s.appearance.theme_scheme = scheme;
                    s.appearance.server_theme = server_theme;
                }
                s.appearance.theme_error = Some(format!("Could not save the theme: {error}"));
                let now = s.now;
                let words = format!("Could not save the theme: {error}");
                s.toasts.push("theme-save-error", &words, crate::toasts::Kind::Danger, now);
                if !s.appearance.theme_previewing {
                    let theme = committed_theme(s);
                    paint(s, theme);
                }
                changed = true;
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => tx.wake_after(std::time::Duration::from_millis(16)),
            Err(std::sync::mpsc::TryRecvError::Disconnected) => s.appearance.theme_save_rx = None,
        }
    }
    changed |= crate::theme_editor::poll(s, tx);
    changed |= poll_lib(s, tx);
    changed
}

/// Rebasing the Settings draft on a menu save: the server's answer becomes the baseline, the
/// person's other unsaved edits stand, and a theme they edited in the draft stays edited.
fn rebase_draft(s: &mut State, server: awui_client::ServerSettings, before: Option<&(Option<ThemeChoice>, Option<String>, awui_client::ServerTheme)>) {
    let Some(draft) = s.settings.draft.as_mut() else { return };
    let kept = draft.values.clone();
    let chosen = (server.values.theme.clone(), server.values.theme_scheme.clone());
    let edited = before.is_some_and(|(theme, scheme, _)| kept.theme != *theme || kept.theme_scheme != *scheme);
    draft.saved(server, None);
    draft.values = kept;
    if !edited {
        draft.values.theme = chosen.0;
        draft.values.theme_scheme = chosen.1;
    }
    s.settings.reseed();
}

/// Run one library write on a worker thread; its answer lands in `poll_lib`.
fn run_lib(s: &mut State, work: impl FnOnce(awui_client::Client) -> Result<LibReply, String> + Send + 'static) -> bool {
    if s.appearance.theme_lib_busy { return false; }
    let Some(client) = crate::metadata_client(s) else {
        s.appearance.theme_lib_error = Some("This window has no server, so the library cannot be changed.".into());
        return false;
    };
    s.appearance.theme_lib_busy = true;
    s.appearance.theme_lib_error = None;
    let (tx, rx) = std::sync::mpsc::channel();
    s.appearance.theme_lib_rx = Some(rx);
    std::thread::spawn(move || {
        let _ = tx.send(work(client));
    });
    true
}

fn refreshed(client: &awui_client::Client) -> Result<ThemeList, String> {
    client.themes().map_err(|error| error.to_string())
}

/// Upload one picked file's text; Undo's restore is the same call with its id, answered
/// quietly (the toast card's own press already said it went back).
fn upload_yaml(s: &mut State, yaml: String, id: Option<String>) -> bool {
    let restored = id.is_some();
    run_lib(s, move |client| {
        let made = client.create_theme_yaml(&yaml, id.as_deref()).map_err(|error| error.to_string())?;
        if restored {
            Ok(LibReply::Refreshed { list: refreshed(&client)? })
        } else {
            Ok(LibReply::Created { verb: "Added".into(), name: made.name, list: refreshed(&client)? })
        }
    })
}

/// Delete one file; the worker also reads the list the drawer shows next.
fn delete(s: &mut State, entry: &awui_client::ThemeEntry) -> bool {
    let id = entry.id.clone().unwrap_or_default();
    let name = entry.name.clone();
    run_lib(s, move |client| {
        let gone = client.delete_theme(&id).map_err(|error| error.to_string())?;
        Ok(LibReply::Deleted { id: gone.id, yaml: gone.yaml, name, list: refreshed(&client)? })
    })
}

/// Export: a library file is fetched, theme.yml is written out from its palette (the web's way).
fn export(s: &mut State, entry: &awui_client::ThemeEntry) {
    let file_name = awui_view::themes::theme_file_name(entry.id.as_deref(), &entry.name);
    match &entry.id {
        Some(id) => {
            let id = id.clone();
            run_lib(s, move |client| {
                let text = client.theme_file(&id).map_err(|error| error.to_string())?;
                Ok(LibReply::Exported { file_name, text })
            });
        }
        None => {
            s.appearance.theme_export_wanted = Some((file_name, theme_yml_yaml(entry)));
        }
    }
}

/// theme.yml as a file: its scheme written with the shared YAML writer.
fn theme_yml_yaml(entry: &awui_client::ThemeEntry) -> String {
    let palette: serde_json::Map<String, serde_json::Value> = entry.palette.iter().map(|(key, value)| (key.clone(), serde_json::Value::String(value.clone()))).collect();
    let scheme = awui_view::theme_scheme::Scheme {
        name: entry.name.clone(),
        polarity: match entry.polarity { awui_client::ThemePolarity::Dark => awui_view::theme_scheme::Polarity::Dark, awui_client::ThemePolarity::Light => awui_view::theme_scheme::Polarity::Light },
        palette,
        fonts: awui_view::theme_scheme::SchemeFonts { sans: entry.fonts.sans.clone(), mono: entry.fonts.mono.clone() },
    };
    awui_view::theme_scheme::scheme_to_yaml(&scheme)
}

/// Open the platform picker for one `.yml` and POST what it holds (the web's Upload).
fn pick_theme_file(tx: &mut rune::Tx) {
    let mut options = rune::file_dialog::FileDialogOptions::default();
    options.title = "Upload theme".into();
    options.filters.push(("Theme YAML".into(), vec!["yml".into(), "yaml".into()]));
    tx.pick_file(options, |s: &mut State, answer, _tx| {
        let handle = match answer {
            Ok(Some(handle)) => handle,
            Ok(None) => return,
            Err(error) => {
                s.appearance.theme_lib_error = Some(format!("Could not open the file picker: {error}"));
                return;
            }
        };
        let name = handle.name().to_string();
        match handle.read_bytes() {
            Ok(bytes) if bytes.len() <= MAX_UPLOAD => match String::from_utf8(bytes) {
                Ok(text) => {
                    upload_yaml(s, text, None);
                }
                Err(_) => s.appearance.theme_lib_error = Some(format!("Could not read {name}: not a text file")),
            },
            Ok(_) => s.appearance.theme_lib_error = Some("A theme file is at most 64 KB".into()),
            Err(error) => s.appearance.theme_lib_error = Some(format!("Could not read {name}: {error}")),
        }
    });
}

/// Open the platform save dialog for one export and write the YAML there.
fn save_theme_file(tx: &mut rune::Tx, file_name: &str, text: &str) {
    let mut options = rune::file_dialog::FileDialogOptions::default();
    options.title = "Export theme".into();
    options.file_name = Some(file_name.to_string());
    options.filters.push(("Theme YAML".into(), vec!["yml".into()]));
    let text = text.to_string();
    tx.pick_save_file(options, move |s: &mut State, answer, _tx| match answer {
        Ok(Some(handle)) => {
            if let Err(error) = handle.write_bytes(text.as_bytes()) {
                s.appearance.theme_lib_error = Some(format!("Could not write {}: {error}", handle.name()));
            }
        }
        Ok(None) => {}
        Err(error) => s.appearance.theme_lib_error = Some(format!("Could not open the save dialog: {error}")),
    });
}

fn poll_lib(s: &mut State, tx: &mut rune::Tx) -> bool {
    let mut changed = false;
    let Some(rx) = &s.appearance.theme_lib_rx else { return false };
    match rx.try_recv() {
        Ok(Ok(reply)) => {
            s.appearance.theme_lib_rx = None;
            s.appearance.theme_lib_busy = false;
            match reply {
                LibReply::Created { verb, name, list } => {
                    s.appearance.library = Some(list);
                    s.appearance.theme_lib_removed = None;
                    let now = s.now;
                    s.toasts.push("theme-created", &format!("{verb} “{name}”."), crate::toasts::Kind::Plain, now);
                }
                LibReply::Refreshed { list } => {
                    s.appearance.library = Some(list);
                    s.appearance.theme_lib_removed = None;
                }
                LibReply::Deleted { id, yaml, name, list } => {
                    s.appearance.library = Some(list);
                    s.appearance.theme_lib_removed = Some((id.clone(), yaml.clone(), name.clone()));
                    // The draft may still hold the deleted pick: it goes back to theme.yml.
                    let deleted = id.clone();
                    crate::settings_ui::edit(s, |draft| {
                        if draft.values.theme_scheme.as_deref() == Some(deleted.as_str()) {
                            draft.values.theme_scheme = None;
                        }
                    });
                    let undo_id = id.clone();
                    let undo_yaml = yaml.clone();
                    let now = s.now;
                    s.toasts.push_with_action(
                        &format!("theme-deleted-{id}"),
                        &format!("Deleted “{name}”."),
                        "Undo",
                        now,
                        move |s: &mut State| {
                            upload_yaml(s, undo_yaml.clone(), Some(undo_id.clone()));
                        },
                    );
                }
                LibReply::Exported { file_name, text } => save_theme_file(tx, &file_name, &text),
            }
            changed = true;
        }
        Ok(Err(error)) => {
            s.appearance.theme_lib_rx = None;
            s.appearance.theme_lib_busy = false;
            s.appearance.theme_lib_error = Some(error);
            changed = true;
        }
        Err(std::sync::mpsc::TryRecvError::Empty) => tx.wake_after(std::time::Duration::from_millis(16)),
        Err(std::sync::mpsc::TryRecvError::Disconnected) => {
            s.appearance.theme_lib_rx = None;
            s.appearance.theme_lib_busy = false;
        }
    }
    changed
}

/// Whether `entry` is the theme in use: the library's selected id, or the committed scheme pick.
fn in_use(s: &State, entry: &awui_client::ThemeEntry) -> bool {
    let Some(id) = &entry.id else { return false };
    if s.appearance.library.as_ref().and_then(|list| list.selected.as_ref()) == Some(id) {
        return true;
    }
    matches!(s.appearance.theme, Some(ThemeChoice::Base16 | ThemeChoice::Custom)) && s.appearance.theme_scheme.as_ref() == Some(id)
}

/// The offline library the scenes draw: theme.yml, the selected Ocean, an editable Nord, a broken file.
fn scene_library_list(selected: Option<&str>) -> awui_client::ThemeList {
    let entry = |id: Option<&str>, name: &str, bg: &str, read_only: bool, problem: Option<&str>| {
        let mut value = serde_json::json!({
            "id": id, "name": name, "polarity": "dark",
            "palette": {"base00": bg, "base01": "#343d46", "base02": "#4f5b66", "base03": "#65737e", "base04": "#a7adba", "base05": "#c0c5ce", "base08": "#bf616a", "base09": "#d08770", "base0A": "#ebcb8b", "base0B": "#a3be8c", "base0C": "#96b5b4", "base0D": "#8fa1b3", "base0E": "#b48ead", "base0F": "#ab7967"},
            "vars": {"--bg": bg, "--surface": "#343d46", "--surface-2": "#4f5b66", "--text": "#eff1f5", "--text-2": "#c0c5ce", "--muted-text": "#a7adba", "--accent": "#8fa1b3", "--accent-fg": "#0f1115", "--danger": "#bf616a", "--warn": "#ebcb8b", "--ok": "#a3be8c", "--info": "#96b5b4", "--thinking": "#b48ead"},
            "themeColor": bg, "fonts": {}, "readOnly": read_only
        });
        if let Some(problem) = problem {
            value["problem"] = serde_json::json!(problem);
        }
        value
    };
    serde_json::from_value(serde_json::json!({
        "themes": [
            entry(None, "Stylix", "#11111b", true, None),
            entry(Some("ocean"), "Ocean", OCEAN_SCENE_BG, false, None),
            entry(Some("nord"), "Nord", "#2e3440", false, None),
            entry(Some("broken"), "Broken scheme", "#202020", false, Some("Cannot parse this file")),
        ],
        "selected": selected, "writable": true, "max": 64
    }))
    .expect("scene theme library")
}

const OCEAN_SCENE_BG: &str = "#2b303b";

/// Scene: the theme menu open from the footer trigger, on the builtin or the Ocean page.
pub fn scene_menu(s: &mut State, light: bool, base16: bool) {
    crate::appearance_scene::scene(s, light, base16);
    s.settings.open = false;
    s.drawer_open = true;
    s.appearance.library = Some(scene_library_list(base16.then_some("ocean")));
    if !base16 {
        s.appearance.theme_scheme = None;
        s.appearance.server_theme = Default::default();
        s.theme = crate::appearance_ui::resolve_theme(s.appearance.theme.as_ref(), None, light);
        s.kit = crate::kit_for(&s.theme);
        s.chat_kit = s.kit.with_text_scale(1.0);
        if let Some(draft) = &mut s.settings.draft {
            draft.values.theme_scheme = None;
        }
    }
    let key = committed_key(s);
    s.appearance.theme_menu_active = options(s).iter().position(|option| option.key == key).unwrap_or(0);
    s.appearance.theme_menu_anchor = "themes".into();
    s.appearance.theme_menu = true;
}

/// Scene: Appearance's schemes with their write actions, Ocean selected and in use.
/// The light still stands on the Light page, with Ocean only chosen in the draft.
pub fn scene_library(s: &mut State, light: bool) {
    crate::appearance_scene::scene(s, light, !light);
    if light {
        if let Some(draft) = &mut s.settings.draft {
            draft.values.theme = Some(ThemeChoice::Base16);
            draft.values.theme_scheme = Some("ocean".into());
        }
    }
    s.appearance.library = Some(scene_library_list(Some("ocean")));
}

/// Appearance's Schemes body: the library rows with their write actions and the Upload bar.
/// (The web draws cards; Rune's scheme rows are the accepted list here, actions added at the right.)
pub fn library(s: &State) -> El {
    let t = &s.theme;
    let Some(list) = s.appearance.library.as_ref() else {
        let message = s.appearance.library_error.clone().unwrap_or_else(|| "Reading schemes…".into());
        return text(message).font(theme::small()).color(t.muted).wrap();
    };
    let chosen = appearance_ui::selected_key(s);
    let busy = s.appearance.theme_lib_busy;
    let can_write = list.writable && s.settings.draft.as_ref().is_some_and(|draft| draft.editable());
    let full = list.max > 0 && list.themes.iter().filter(|entry| entry.id.is_some()).count() as u32 >= list.max;
    let mut out = col().key("scheme-library").w_full().gap(10.0);
    if list.themes.is_empty() {
        out = out.child(text("No schemes yet. Upload a base16 or base24 .yml, or make one.").font(theme::small()).color(t.muted).wrap());
    }
    // The web's auto-fill card grid: the section's own width minus the card's two borders.
    let (columns, card_w) = scheme_grid(crate::settings_ui::narrow_control_width() - 2.0);
    let mut cards: Vec<El> = Vec::new();
    for entry in &list.themes {
        let key = awui_view::themes::scheme_key(entry.id.as_deref());
        let broken = entry.problem.as_ref().is_some_and(|problem| !problem.is_empty());
        let selected = key == chosen;
        let name = if entry.id.is_none() { format!("{} (theme.yml)", entry.name) } else { entry.name.clone() };
        let note = if broken {
            "Cannot be used".to_string()
        } else if entry.id.is_none() {
            "theme.yml".to_string()
        } else if entry.read_only {
            format!("{} · read-only", match entry.polarity { awui_client::ThemePolarity::Dark => "dark", awui_client::ThemePolarity::Light => "light" })
        } else {
            match entry.polarity { awui_client::ThemePolarity::Dark => "dark", awui_client::ThemePolarity::Light => "light" }.to_string()
        };
        let id = entry.id.clone();
        // The whole tile is the radio (`theme-card-pick`): preview, name and note over the actions.
        let pick = col().key(format!("scheme-{key}")).role("radio").label(name.clone()).checked(selected).focusable(!broken).w_full().px(6.0).pt(6.0).pb(4.0).gap(2.0).corners([10.0, 10.0, 0.0, 0.0]);
        let pick = if broken { pick } else { pick.hover(t.hover()) };
        let pick = if broken {
            pick
        } else {
            pick.on_press(move |s: &mut State| {
                crate::settings_ui::edit(s, |draft| {
                    draft.values.theme = Some(ThemeChoice::Base16);
                    draft.values.theme_scheme = id.clone();
                })
            })
        };
        let swatch = swatch_md(s, Some(entry), broken, (card_w - 12.0).max(24.0));
        let pick = pick
            .child(col().pb(2.0).child(swatch))
            .child(text(name).font(rune::TextStyle::new(13.0, 500.0).lh(18.0)).color(if broken { t.muted } else { t.text }).truncate().min_w(0.0))
            .child(text(note).font(rune::TextStyle::new(11.5, 400.0).lh(16.0)).color(if broken { t.danger } else { t.muted }).truncate().min_w(0.0));
        // Write actions (ThemeLibrary), in the web's order: Edit on an editable library file,
        // Duplicate and Export on every usable theme, Delete only on an editable file, never
        // on the theme in use. New, Duplicate and Edit open the theme editor.
        let entry = entry.clone();
        let mut actions = row().key("scheme-actions").px(4.0).pb(4.0).gap(2.0).center_y();
        // Every card reserves all four action slots, filled or empty, so the buttons line up in
        // the same columns on cards that carry only some of them, and a broken card keeps its
        // Delete in the Delete column.
        if !entry.read_only && entry.id.is_some() && !broken {
            let ed = entry.clone();
            actions = actions.child(
                icon_button(format!("scheme-edit-{}", entry.id.clone().unwrap_or_default()), ui_icons::EDIT, &format!("Edit {}", entry.name), t.muted, t)
                    .size(26.0, 26.0)
                    .disabled(!can_write || busy)
                    .on_press(move |s: &mut State| crate::theme_editor::open_edit(s, &ed)),
            );
        } else {
            actions = actions.child(el().size(26.0, 26.0));
        }
        if !broken {
            let dup = entry.clone();
            actions = actions.child(
                icon_button(format!("scheme-duplicate-{}", entry.id.clone().unwrap_or_else(|| "theme-yml".into())), ui_icons::COPY, &format!("Duplicate {}", entry.name), t.muted, t)
                    .size(26.0, 26.0)
                    .disabled(!can_write || busy || full)
                    .on_press(move |s: &mut State| {
                        crate::theme_editor::open_duplicate(s, &dup);
                    }),
            );
            let exp = entry.clone();
            actions = actions.child(
                icon_button(format!("scheme-export-{}", entry.id.clone().unwrap_or_else(|| "theme-yml".into())), ui_icons::DOWNLOAD, &format!("Export {}", entry.name), t.muted, t)
                    .size(26.0, 26.0)
                    .disabled(busy)
                    .on_press(move |s: &mut State| export(s, &exp)),
            );
        } else {
            actions = actions.child(el().size(26.0, 26.0)).child(el().size(26.0, 26.0));
        }
        if !entry.read_only && entry.id.is_some() {
            let used = in_use(s, &entry);
            let del = entry.clone();
            let mut button = icon_button(format!("scheme-delete-{}", entry.id.clone().unwrap_or_default()), ui_icons::X, &format!("Delete {}", entry.name), if used { t.faint() } else { t.muted }, t)
                .size(26.0, 26.0)
                .disabled(!can_write || busy || used);
            if used {
                button = button.description("In use: choose another theme and save first");
            }
            actions = actions.child(button.on_press(move |s: &mut State| {
                delete(s, &del);
            }));
        } else {
            actions = actions.child(el().size(26.0, 26.0));
        }
        // The background clip owns its own inset: text, preview and action controls are not scaled
        // or faded when it grows from the center, the web's `.theme-card::before` exactly.
        let background = col().key(format!("scheme-card-{key}"))
            .w(card_w).radius(10.0).clip_rounded(10.0)
            .border(if selected { 2.0 } else { 1.0 }, if selected { t.accent } else { t.hairline() })
            .fill(t.card())
            .transition(rune::Transition::none());
        let content = col().key(format!("scheme-content-{key}")).child(pick).child(actions)
            .transition(rune::Transition::none());
        let mut card = background.transition(rune::Transition::none())
            .child(el().key(format!("scheme-chosen-{key}"))
                .pin_frac(if selected { Some(0.0) } else { Some(0.06) }, Some(if selected { 0.0 } else { 0.46 }), if selected { Some(0.0) } else { Some(0.06) }, if selected { Some(0.0) } else { Some(0.46) })
                .fill(theme::srgb_mix(t.accent, t.raised(), 0.10))
                .opacity(if selected { 1.0 } else { 0.0 })
                .opacity_motion(Curve::tween(0.18, theme::EASE_OUT))
                .frame_motion(Curve::tween(0.38, theme::EASE_OUT)));
        card = card.child(content);
        cards.push(card);
    }
    for (row_index, row_cards) in cards.chunks(columns).enumerate() {
        let mut grid_row = row().key(format!("scheme-grid-row-{row_index}")).w_full().gap(10.0);
        for card in row_cards {
            grid_row = grid_row.child(card.clone());
        }
        out = out.child(grid_row);
    }
    // The Upload bar (ThemeLibrary's): one action, then the library's own notes.
    let mut bar = row().key("scheme-upload-bar").gap(8.0).center_y();
    let mut upload = rune_kit::Button::new("Upload .yml").variant(rune_kit::ButtonVariant::Neutral).control_size(rune_kit::ControlSize::Small);
    if !can_write || busy || full {
        upload = upload.disabled(true);
    }
    upload = upload.on_press(|s: &mut State| {
        s.appearance.theme_upload_wanted = true;
    });
    bar = bar.child(upload.build(&s.kit).key("scheme-upload"));
    // New theme opens the editor on the starter scheme (ThemeLibrary's bar), after Upload.
    let mut new_theme = rune_kit::Button::new("New theme").variant(rune_kit::ButtonVariant::Neutral).control_size(rune_kit::ControlSize::Small);
    if !can_write || busy || full {
        new_theme = new_theme.disabled(true);
    }
    bar = bar.child(new_theme.on_press(|s: &mut State| crate::theme_editor::open_new(s)).build(&s.kit).key("scheme-new-theme"));
    out = out.child(bar);
    if !list.writable {
        out = out.child(text("This server has no config folder, so it keeps no themes.").font(theme::small()).color(t.muted).wrap());
    }
    if full {
        out = out.child(text(format!("The library holds at most {} themes: delete one to add another.", list.max)).font(theme::small()).color(t.muted).wrap());
    }
    if let Some(error) = &s.appearance.theme_lib_error {
        out = out.child(text(error.clone()).key("scheme-library-error").role("alert").font(theme::small()).color(t.danger).wrap());
    }
    out
}

#[cfg(test)]
mod grid_tests {
    use super::scheme_grid;

    #[test]
    fn the_card_grid_is_the_webs_auto_fill() {
        // The measured web grid at 1280x800: 5 columns of 160 in the 840 px library.
        assert_eq!(scheme_grid(840.0), (5, 160.0));
        // At 960x720 the library is 520 wide: 3 columns of 166.666...
        let (cols, w) = scheme_grid(520.0);
        assert_eq!(cols, 3);
        assert!((w - (520.0 - 20.0) / 3.0).abs() < 0.001);
        // At 641 the library is 201 wide: a single column, never squeezed below the window.
        assert_eq!(scheme_grid(201.0), (1, 201.0));
        // At 390 the phone library is 260 wide: one full-width card (the web's 260x234 tile).
        assert_eq!(scheme_grid(260.0), (1, 260.0));
        // Exactly two tracks fit at 274 (132 + 10 + 132), never three.
        assert_eq!(scheme_grid(274.0).0, 2);
        assert_eq!(scheme_grid(273.0).0, 1);
        // An empty or degenerate pane still yields one card, not a division by zero.
        assert_eq!(scheme_grid(0.0).0, 1);
    }
}
