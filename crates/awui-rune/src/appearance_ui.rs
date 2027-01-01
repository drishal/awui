//! Rune's server-backed Appearance section and its window-level appearance state.
//! Edits stay in the shared Settings draft until Save. Accepted values repaint the window,
//! resize only conversation text, and feed the real sidebar, process, composer and density paths.
use awui_client::{ChatWidth, Density, FollowupMode, ServerTheme, SidebarStyle, StatusPlace, ThemeChoice, ToolStyle, UiFont};
use rune::{El, TextStyle, el, row, text};
use rune_kit::{Select, SelectOption};
use crate::{State, theme};

pub const TEXT_SCALE_MIN: f32 = 0.85;
pub const TEXT_SCALE_MAX: f32 = 1.35;
const SELECT_W: f32 = 260.0;


pub fn resolve_theme(choice: Option<&ThemeChoice>, server: Option<&ServerTheme>, device_light: bool) -> theme::Theme {
    let device = if device_light { theme::Theme::light() } else { theme::Theme::dark() };
    let server = server.filter(|server| !server.vars.is_empty());
    match choice {
        Some(ThemeChoice::Light) => theme::Theme::light(),
        Some(ThemeChoice::Dark) => theme::Theme::dark(),
        Some(ThemeChoice::System) => device,
        Some(ThemeChoice::Base16 | ThemeChoice::Custom) => server.map_or(device, |scheme| device.with_server(scheme)),
        None => server.map_or(device, |scheme| device.with_server(scheme)),
        Some(ThemeChoice::Other(_)) => device,
    }
}

pub fn scale_text(style: TextStyle, factor: f32) -> TextStyle {
    let factor = if factor.is_finite() { factor.clamp(TEXT_SCALE_MIN, TEXT_SCALE_MAX) } else { 1.0 };
    TextStyle { size: style.size * factor, line_height: style.line_height * factor, ..style }
}

/// Appearance has full-width choice controls. Desktop keeps label and control beside one another;
/// a narrow Settings sheet uses the same stacked form as the web, so no label is squeezed to a word column.
fn setting_row(s: &State, key: String, label: &str, hint: &str, control: impl Fn(f32) -> El) -> crate::settings_ui::SettingRow {
    if crate::settings_ui::phone_rows() {
        crate::settings_ui::stack_row(&s.theme, key, label, hint, control(crate::settings_ui::narrow_control_width()), false)
    } else {
        crate::settings_ui::setting_row(&s.theme, key, label, hint, control(SELECT_W), false)
    }
}

/// The kit Markdown renderer has fixed type sizes; derive its profile from the web's `.md` rules
/// (`src/web/styles/conversation.css`, `tokens.css`). Normal UI type continues to use the unscaled
/// kit, so menus never grow with conversation text.
pub fn markdown_style(s: &State) -> rune_kit::MarkdownStyle {
    let t = &s.theme;
    let scale = if s.appearance.text_scale.is_finite() { s.appearance.text_scale.clamp(TEXT_SCALE_MIN, TEXT_SCALE_MAX) } else { 1.0 };
    let body = scale_text(TextStyle::new(14.5, 400.0).lh(23.49), scale);
    let heading = |size: f32, weight: f32| TextStyle {
        size: size * scale,
        weight,
        line_height: size * 1.35 * scale,
        ..body
    };
    let h1 = 14.5 * 1.35;
    let h2 = 14.5 * 1.38;
    let h3 = 14.5 * 1.07;
    let h4 = 14.5;
    let code = TextStyle { size: 12.5 * scale, line_height: 18.75 * scale, ..s.chat_kit.ty.mono };
    rune_kit::MarkdownStyle::from_kit(&s.kit)
        .text(t.text)
        .muted(t.muted)
        .heading_color(t.text)
        .link(t.link)
        .link_underline(t.link)
        .selection(t.selection)
        .body_font(body)
        .paragraph_margin(0.0, 14.5 * 0.7 * scale)
        .heading_font(1, heading(h1, 600.0))
        .heading_font(2, heading(h2, 700.0))
        .heading_font(3, heading(h3, 600.0))
        .heading_font(4, heading(h4, 600.0))
        .heading_margin(1, h1 * 1.1 * scale, h1 * 0.4 * scale)
        .heading_margin(2, 24.0 * scale, h2 * 0.4 * scale)
        .heading_margin(3, h3 * 1.1 * scale, h3 * 0.4 * scale)
        .heading_margin(4, h4 * 1.1 * scale, h4 * 0.4 * scale)
        .list(14.5 * 1.4 * scale, 14.5 * 0.2 * scale)
        .list_markers_outside(true)
        .list_nested_indent(14.5 * 1.4 * scale, 14.5 * 1.4 * scale)
        // GFM's checked task box is filled; its mark reads in the page color.
        .task_checkbox(16.0, 4.0, 0.0, None, t.accent, t.accent_fg, t.bg, t.hairline_strong())
        .quote(t.hairline_strong(), 3.0, 12.0, t.text_2)
        .rule(t.hairline())
        // rune-kit's inline Span::bg cannot draw the web's 1 px hairline border, so on a light page
        // `--code-bg` disappears into `--bg`; step up to `--surface-2` (still a theme.rs token).
        .inline_code_bg(if t.light { t.surface_2 } else { t.code_bg() })
        .inline_code_text(t.text)
        .inline_code_font(0.88, 400.0)
        .inline_code_pad(4.5)
        .shortcut_keycaps(false)
        .code_block_font(code)
}

/// The device's progress-style choice (the web's browser-local `liquidEffects`, on by default):
/// Liquid capillary and meniscus fills when on, plain bars when off. This is a look, not an
/// accessibility switch: reduced motion (the OS setting or this window's own Reduce motion row)
/// stills every transition independently of it, exactly as the web's `data-fluid-effects` and
/// `prefers-reduced-motion` rules are separate.
pub fn liquid(s: &State) -> bool {
    s.prefs.flag_or("liquidEffects", true)
}

pub fn compact(s: &State) -> bool { matches!(s.appearance.density, Some(Density::Compact)) }
pub fn sidebar_compact(s: &State) -> bool { matches!(s.appearance.sidebar_style, Some(SidebarStyle::Compact)) }
pub fn tool_style(s: &State) -> ToolStyle { s.appearance.tool_style.clone().unwrap_or(ToolStyle::Cards) }
pub fn sidebar_row_height(s: &State) -> f32 {
    if sidebar_compact(s) { 28.0 } else if compact(s) { 44.0 } else { 56.0 }
}
pub fn turn_gap(s: &State) -> f32 { if compact(s) { 16.0 } else { 26.0 } }
pub fn process_gap(s: &State) -> f32 { if compact(s) { 8.0 } else { 12.0 } }
pub fn tool_row_height(s: &State) -> f32 { if compact(s) { 30.0 } else { 33.0 } }


pub fn selected_key(s: &State) -> String {
    let draft = s.settings.draft.as_ref().expect("Appearance draws a draft");
    match draft.values.theme.as_ref() {
        Some(ThemeChoice::Base16) => awui_view::themes::scheme_key(draft.values.theme_scheme.as_deref()),
        Some(ThemeChoice::Light) => "light".into(),
        Some(ThemeChoice::Dark) => "dark".into(),
        _ => "system".into(),
    }
}

fn scheme_entry(s: &State) -> Option<awui_client::ThemeEntry> {
    let id = s.settings.draft.as_ref()?.values.theme_scheme.clone();
    s.appearance.library.as_ref()?.themes.iter().find(|entry| entry.id == id).cloned()
}

/// The shared theme model gets an owned conversion of the wire entry; it never shares transport state.
pub(crate) fn view_entries(list: &awui_client::ThemeList) -> Vec<awui_view::themes::ThemeEntry> {
    list.themes.iter().map(|entry| awui_view::themes::ThemeEntry {
        id: entry.id.clone(), name: entry.name.clone(), polarity: match entry.polarity { awui_client::ThemePolarity::Dark => awui_view::themes::Polarity::Dark, awui_client::ThemePolarity::Light => awui_view::themes::Polarity::Light },
        palette: entry.palette.clone(), vars: entry.vars.clone(), theme_color: entry.theme_color.clone(), fonts: awui_view::themes::ThemeFonts { sans: entry.fonts.sans.clone(), mono: entry.fonts.mono.clone() }, read_only: entry.read_only, problem: entry.problem.clone(),
    }).collect()
}

pub(crate) fn theme_options(s: &State) -> Vec<awui_view::themes::ThemeOption> {
    awui_view::themes::theme_options(s.appearance.library.as_ref().map(view_entries).as_deref())
}

fn theme_menu(s: &State) -> Select {
    let options = theme_options(s);
    let key = selected_key(s);
    let current = options.iter().find(|option| option.key == key).map(|option| option.label.clone()).unwrap_or_else(|| {
        if matches!(s.settings.draft.as_ref().and_then(|draft| draft.values.theme.as_ref()), Some(ThemeChoice::Base16)) { "theme.yml".into() } else { "System".into() }
    });
    // The web's Select always reads "base16" for a library pick; the scheme's name is the row's hint.
    let current = if matches!(s.settings.draft.as_ref().and_then(|draft| draft.values.theme.as_ref()), Some(ThemeChoice::Base16)) { "base16".to_string() } else { current };
    let options: Vec<SelectOption> = options.into_iter().map(|option| SelectOption::new(option.key, option.label)).collect();
    Select::options("theme-picker", &options)
        .current(Some(key.as_str()))
        .current_label(Some(current))
        .label("Theme")
        .menu_min_width(220.0)
        .open_state(&s.appearance.theme_select, |s: &mut State| &mut s.appearance.theme_select)
        .on_choose(|s, choice, _| {
            if let Some(option) = theme_options(s).into_iter().find(|option| option.key == choice) {
                crate::settings_ui::edit(s, |draft| { draft.values.theme = Some(option.theme); draft.values.theme_scheme = option.theme_scheme; });
            } else if let Some(choice) = [ThemeChoice::System, ThemeChoice::Light, ThemeChoice::Dark].into_iter().find(|theme| match theme { ThemeChoice::System => choice == "system", ThemeChoice::Light => choice == "light", ThemeChoice::Dark => choice == "dark", _ => false }) {
                crate::settings_ui::edit(s, |draft| { draft.values.theme = Some(choice); draft.values.theme_scheme = None; });
            }
        })
}

/// Publish the select's listbox to the real window layer. A temporary vector would close it.
pub fn overlay(s: &State, layer: &mut Vec<El>) {
    if s.settings.open && s.settings.section == crate::settings_ui::section_at("look") && s.settings.draft.is_some() { theme_menu(s).build_overlay(&s.kit, layer); }
}

fn scale_control(s: &State) -> El {
    let value = s.settings.draft.as_ref().and_then(|draft| draft.values.text_scale).unwrap_or(1.0) as f32;
    let slider = rune_kit::Slider::new("chat-text-scale", value)
        .range(TEXT_SCALE_MIN..=TEXT_SCALE_MAX)
        .step(0.01)
        .keyboard_step(0.01)
        .label("Chat text size")
        .hide_label()
        .width(f32::INFINITY)
        .value_text(format!("{}%", (value * 100.0).round()))
        .on_change(|s: &mut State, value, _done| crate::settings_ui::edit(s, |draft| draft.values.text_scale = Some(f64::from(value))))
        .build(&s.kit);
    let mut control = row().gap(8.0).center_y().child(slider).child(text(format!("{}%", (value * 100.0).round())).font(theme::small()).color(s.theme.text_2));
    if crate::settings_ui::phone_rows() { control = control.w_full(); }
    control
}

fn segmented_row(s: &State, key: &str, label: &str, hint: String, options: &[&str], chosen: usize, set: impl Fn(&mut crate::State, usize) + Clone + 'static) -> crate::settings_ui::SettingRow {
    setting_row(s, key.into(), label, &hint, |width| crate::settings_ui::segmented_width(&s.theme, key, options, chosen, width.is_finite().then_some(width), set.clone()))
}

pub(crate) fn rows(s: &State) -> Vec<crate::settings_ui::SettingRow> {
    if s.settings.draft.is_none() { return Vec::new(); }
    let values = &s.settings.draft.as_ref().expect("checked above").values;
    let t = &s.theme;
    let theme_hint = match values.theme.as_ref() {
        Some(ThemeChoice::Base16) => scheme_entry(s).map_or_else(|| "A base16 scheme: choose one below.".into(), |entry| if entry.id.is_some() { format!("The {} scheme.", entry.name) } else { format!("The {} scheme from theme.yml.", entry.name) }),
        _ => "Follow the system, pin light or dark, or use a base16 scheme.".into(),
    };
    let sidebar_hint = if matches!(values.sidebar_style, Some(SidebarStyle::Compact)) { "One line per chat: its title and its age. Rest on one for its project, branch and status." } else { "Sessions set apart: a line between rows, and each clock against its title." };
    let tool_hint = match values.tool_style.as_ref().unwrap_or(&ToolStyle::Cards) {
        ToolStyle::Zen => "One quiet line per call and nothing more: no card, a hairline rail, and a call's detail only when you open it.",
        ToolStyle::Lines => "Each call its own line under the run's counts, with no card around them.",
        _ => "A run's calls grouped as one card, with a mark per call and an opened call's output under it.",
    };
    vec![
        setting_row(s, "theme".into(), "Theme", &theme_hint, |_| crate::settings_ui::select_button(s, theme_menu(s), None)),
        crate::settings_ui::stack_row(t, "schemes".into(), "Schemes", "base16 and base24 themes, kept in ~/.config/awui/themes. Choosing one makes the theme base16.", schemes(s), false),
        setting_row(s, "text-size".into(), "Chat text size", "The conversation and the composer; menus keep their size.", |_| scale_control(s)),
        segmented_row(s, "width", "Chat width", match values.chat_width { Some(ChatWidth::Wide) => "A 1400px column, for wide code and tables.".into(), Some(ChatWidth::Full) => "The whole pane, edge to edge.".into(), _ => "A 960px column, easy to read.".into() }, &["Comfortable", "Wide", "Full"], match values.chat_width { Some(ChatWidth::Wide) => 1, Some(ChatWidth::Full) => 2, _ => 0 }, |s, i| crate::settings_ui::edit(s, |draft| draft.values.chat_width = (i > 0).then(|| [ChatWidth::Wide, ChatWidth::Full][i - 1].clone()))),
        segmented_row(s, "density", "Density", if matches!(values.density, Some(Density::Compact)) { "Tighter rows and gaps, with a mouse (touch keeps the larger sizes)." } else { "Room to breathe between rows." }.into(), &["Comfortable", "Compact"], usize::from(matches!(values.density, Some(Density::Compact))), |s, i| crate::settings_ui::edit(s, |draft| draft.values.density = (i == 1).then_some(Density::Compact))),
        segmented_row(s, "motion", "Motion", "Liquid capillary and progress fills on this device. System reduced motion keeps them still.".into(), &["Liquid", "Simple bars"], usize::from(!liquid(s)), |s, i| {
            let on = i == 0;
            s.prefs.set_flag("liquidEffects", on);
        }),
        // A native-only accessibility override, kept apart from the progress style above: the web
        // follows only the OS's reduced-motion setting, and a window without that signal needs one.
        crate::settings_ui::toggle_row(t, "reduce-motion".into(), "Reduce motion", "Springs and folds become short fades, whatever Motion is set to. Also follows the system setting.", crate::controls::switch(s, "switch-reduce-motion".into(), s.reduced, "Reduce motion", |s: &mut State| s.reduced = !s.reduced), false),
        segmented_row(s, "sidebar", "Sidebar", sidebar_hint.into(), &["Separated", "Compact"], usize::from(matches!(values.sidebar_style, Some(SidebarStyle::Compact))), |s, i| crate::settings_ui::edit(s, |draft| draft.values.sidebar_style = (i == 1).then_some(SidebarStyle::Compact))),
        segmented_row(s, "tools", "Tool calls", tool_hint.into(), &["Cards", "Lines", "Zen"], match values.tool_style.as_ref().unwrap_or(&ToolStyle::Cards) { ToolStyle::Cards => 0, ToolStyle::Lines => 1, ToolStyle::Zen => 2, ToolStyle::Other(_) => 0 }, |s, i| crate::settings_ui::edit(s, |draft| draft.values.tool_style = match i { 1 => Some(ToolStyle::Lines), 2 => Some(ToolStyle::Zen), _ => None })),
        segmented_row(s, "status", "Status indicators", match values.status_place { Some(StatusPlace::Panel) => "Git, direnv, the queue, todos and jobs sit in the context panel on every screen; its button counts them while it is shut.", Some(StatusPlace::Composer) => "One island above the composer on every screen, phones too. It takes in the Active work panel: agents, side chats, reviews, context and usage.", _ => "Above the composer on a desk; in the context panel's sheet on a phone, where they would cost the conversation its height." }.into(), &["Automatic", "Context panel", "Live Island"], match values.status_place { Some(StatusPlace::Panel) => 1, Some(StatusPlace::Composer) => 2, _ => 0 }, |s, i| crate::settings_ui::edit(s, |draft| draft.values.status_place = match i { 1 => Some(StatusPlace::Panel), 2 => Some(StatusPlace::Composer), _ => None })),
        segmented_row(s, "followup", "While the agent is working, a sent message…", match values.followup_mode { Some(FollowupMode::Queue) => "Wait until this run settles before sending it. The editable queue stays above the composer.", _ => "Correct the active run. A harness that cannot steer queues instead; one that cannot queue steers." }.into(), &["Steer", "Queue"], usize::from(matches!(values.followup_mode, Some(FollowupMode::Queue))), |s, i| crate::settings_ui::edit(s, move |draft| draft.values.followup_mode = (i == 1).then_some(FollowupMode::Queue))),
        // The web's font choices are named Inter and System (`BUNDLED_FONT`); bundled means Inter
        // and JetBrains Mono under the hood, exactly the config.yml `font: bundled` default.
        segmented_row(s, "font", "Font", if values.font == Some(UiFont::System) { "This device's own system font, as other apps here use." } else { "Inter and JetBrains Mono, shipped with awui, so every device reads the same." }.into(), &["Inter", "System"], usize::from(values.font == Some(UiFont::System)), |s, i| crate::settings_ui::edit(s, |draft| draft.values.font = (i == 1).then_some(UiFont::System))),
    ]
}


fn schemes(s: &State) -> El { crate::theme_menu::library(s) }

/// The thin app-wide bar (`StatusBar.tsx`): the connection's own word, then either the shown
/// room's name and turn state with its workspace, or the open chat's project folder, and the
/// server version at the right. A shown room takes the place of the chat's items, as the web's
/// does; with nothing open the bar says so.
pub fn status_bar(s: &State) -> Option<El> {
    if !s.appearance.show_status_bar { return None; }
    let t = &s.theme;
    let conn_item = |word: &str, tone: rune::Color| text(word.to_string()).key("sb-connection").font(theme::label()).color(tone);
    let mut bar = row().key("status-bar").role("status").label("Status").w_full().h(28.0).px(12.0).gap(12.0).center_y().fill(t.surface);
    let tone = |conn: awui_view::header_identity::Conn| match conn {
        awui_view::header_identity::Conn::Connected => t.ok,
        awui_view::header_identity::Conn::Disconnected => t.danger,
        _ => t.muted,
    };
    if s.room_ui.view {
        // The room's own stream: connected while it feeds, disconnected once it has failed or
        // gone, still connecting before its first snapshot lands.
        let conn = if s.room_ui.stream_failed.is_some() || s.room_ui.state.as_ref().is_some_and(|room| room.gone.is_some()) {
            awui_view::header_identity::Conn::Disconnected
        } else if s.room_ui.state.is_some() {
            awui_view::header_identity::Conn::Connected
        } else {
            awui_view::header_identity::Conn::Connecting
        };
        bar = bar.child(conn_item(conn.bar_word(), tone(conn)));
        if let Some(room) = s.room_ui.state.as_ref() {
            let name = room.room.get("name").and_then(serde_json::Value::as_str).unwrap_or("Room");
            let status = room.active_turn.as_ref().and_then(|turn| turn.get("state")).and_then(serde_json::Value::as_str).map_or_else(|| "Idle".to_string(), awui_view::header_identity::room_turn_word);
            bar = bar.child(text(format!("{name} · {status}")).key("sb-room").font(theme::label()).color(t.muted).truncate().min_w(0.0).shrink());
            let workspace = room.room.get("workspaceName").and_then(serde_json::Value::as_str).unwrap_or("");
            if !workspace.is_empty() {
                bar = bar.child(text(workspace.to_string()).key("sb-workspace").font(theme::label()).color(t.muted).truncate().min_w(0.0).shrink());
            }
        }
    } else if s.session.is_some() {
        let conn = crate::header_ui::conn_of(s);
        bar = bar.child(conn_item(conn.bar_word(), tone(conn)));
        let path = s.session.as_ref().and_then(|session| session.value.get("workspace")?.get("path")?.as_str()).unwrap_or("");
        let folder = awui_view::header_identity::folder_name(path);
        bar = bar.child(text(if folder.is_empty() { "awui" } else { folder }.to_string()).key("sb-workspace").font(theme::label()).color(t.muted).truncate().min_w(0.0).shrink());
    } else {
        bar = bar.child(text("No chat open").font(theme::label()).color(t.muted));
    }
    Some(bar.child(el().grow(1.0)).child(text(format!("v{}", s.appearance.server_version)).font(theme::label()).color(t.muted)).child(el().w_full().absolute(0.0, 0.0).h(1.0).fill(t.hairline())))
}

pub fn ensure_library(s: &mut State) {
    if s.appearance.library.is_some() || s.appearance.library_rx.is_some() { return; }
    let Some(client) = crate::metadata_client(s) else { s.appearance.library = Some(awui_client::ThemeList { themes: Vec::new(), selected: None, writable: false, max: 0 }); return; };
    let (tx, rx) = std::sync::mpsc::channel();
    s.appearance.library_rx = Some(rx);
    std::thread::spawn(move || { let _ = tx.send(client.themes().map_err(|error| error.to_string())); });
}

pub fn apply(s: &mut State, tx: &mut rune::Tx) {
    let Some(values) = s.settings.draft.as_ref().map(|draft| draft.values.clone()) else { return; };
    // Somebody who changes to System means this computer's own, whatever its window was switched to before.
    let was = std::mem::replace(&mut s.appearance.theme, values.theme.clone());
    if values.theme == Some(ThemeChoice::System) && was.is_some_and(|was| was != ThemeChoice::System) && s.prefs.has("lightTheme") { s.follow_device(); }
    s.appearance.theme_scheme = values.theme_scheme.clone();
    s.appearance.text_scale = values.text_scale.unwrap_or(1.0) as f32;
    s.appearance.sidebar_style = values.sidebar_style.clone();
    s.appearance.tool_style = values.tool_style.clone();
    s.appearance.density = values.density.clone();
    s.appearance.show_status_bar = values.show_status_bar;
    s.theme = resolve_theme(s.appearance.theme.as_ref(), Some(&s.appearance.server_theme), s.settings.light);
    s.kit = crate::kit_for(&s.theme);
    s.chat_kit = s.kit.with_text_scale(s.appearance.text_scale);
    let system = matches!(values.font, Some(UiFont::System));
    if s.font_system != system {
        s.font_system = system;
        if system { tx.set_font_families(crate::ui::FONT_STACKS_SYSTEM.0, crate::ui::FONT_STACKS_SYSTEM.1); }
        else { let (sans, mono) = crate::ui::FONT_STACKS_BUNDLED; tx.set_font_families(sans, mono); }
    }
    s.chat_width_px = match values.chat_width { Some(ChatWidth::Wide) => 1400.0, Some(ChatWidth::Full) => f32::INFINITY, _ => crate::ui::CHAT_COL };
    s.autocollapse = values.autocollapse_sidebar;
    s.place_status(values.status_place.clone().unwrap_or(StatusPlace::Auto));
    s.followup_mode = values.followup_mode.clone();
    s.refresh_transcript_memo();
    // An accepted scheme needs its computed server tokens before it can paint. A built-in repaints now.
    crate::read_current_theme(s);
}

pub fn receive_theme(s: &mut State, result: Result<ServerTheme, String>, seq: u64) -> bool {
    if seq != s.theme_seq { return false; }
    if let Ok(server) = result { s.appearance.server_theme = server; }
    s.theme = resolve_theme(s.appearance.theme.as_ref(), Some(&s.appearance.server_theme), s.settings.light);
    s.kit = crate::kit_for(&s.theme);
    s.chat_kit = s.kit.with_text_scale(s.appearance.text_scale);
    true
}
