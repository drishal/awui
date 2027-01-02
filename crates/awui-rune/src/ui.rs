//! The screen itself: awui's own shell, drawn the way the web UI on this branch draws it (the sidebar,
//! the tab strip, the chat header, the centred transcript column and the glass composer), plus the
//! spike panel on the right that holds every demo-only control (F9).
//!
//! The colours, radii, spacing and type sizes come from `src/web/styles/tokens.css` and the area
//! stylesheets; `theme.rs` carries them as Rune values. The icons are awui's own 16px stroke paths
//! (`src/web/icons.tsx`), drawn with `Shape::stroke_svg`, never a font glyph.
//!
//! Everything here reads [`State`] and returns elements. The only state mutations are queued
//! handlers, so the view stays a plain function of the state, as Rune expects.

use rune::{Align, Color, Drag, El, GrowthSpec, LineCap, Path, Phase, ScrollSpec, Shape, Shadow, Side, Span, TextEdit, TextStyle, Transition, col, el, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, Markdown};

use crate::effort;
use crate::feed::{self, Block, DiffKind, DiffLine, Message, Part, RowState};
use crate::theme::{self, Theme};
use crate::appearance_ui;
use crate::{Approval, EFFORT_LABELS, SCROLL_AT_MS, State, millis_now};

/// The sidebar's own width (`--sidebar-w`), the chat column's (`--chat-col`), the chat header's
/// (`--header-h`) and the tab strip's (`--tab-h`).
pub(crate) const SIDEBAR_W: f32 = 292.0;
pub(crate) const CHAT_COL: f32 = 960.0;
pub(crate) const HEADER_H: f32 = 44.0;
// The web's 36px row plus its one-pixel strip divider.
pub(crate) const TAB_H: f32 = 37.0;
/// The spike panel holds the cards from the demo spec; it is a scratch column, not an awui surface.
const SPIKE_W: f32 = 300.0;

pub(crate) use crate::icons;
use crate::icons::Glyph;

/// Below this window width the sidebar folds away on its own and comes back as a sheet over the chat (the web's 819 px drawer).
const NARROW_W: f32 = awui_view::sidebar_layout::PHONE_BELOW as f32;
/// From this width a folded sidebar leaves the web's 44 px rail (`SidebarRail`); between the two it folds to nothing.
const RAIL_MIN_W: f32 = awui_view::sidebar_layout::RAIL_MIN as f32;
const RAIL_W: f32 = 44.0;
thread_local! {
    /// Whether the view being built is a narrow window. Each window/runtime builds its layout on its own thread;
    /// a process-wide flag let parallel tests with different window sizes overwrite each other's layout.
    static NARROW: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// The window width of the view being built on this thread, for layout choices and handlers.
    static WINDOW_W: std::cell::Cell<f32> = const { std::cell::Cell::new(1280.0) };
    /// Its height, for a panel that must fit the room beside its chip.
    static WINDOW_H: std::cell::Cell<f32> = const { std::cell::Cell::new(800.0) };
}

/// Whether the window currently being built is narrow (below [`NARROW_W`]).
pub(crate) fn narrow() -> bool {
    NARROW.with(std::cell::Cell::get)
}

pub(crate) fn context_sheet_visible(s: &State) -> bool {
    narrow() && s.ctx_sheet
}

pub(crate) fn set_narrow(value: bool) {
    NARROW.with(|flag| flag.set(value));
}

/// The window width of the last view built on this thread (1280 before the first).
pub(crate) fn window_width() -> f32 {
    WINDOW_W.with(std::cell::Cell::get)
}

pub(crate) fn set_window_width(width: f32) {
    WINDOW_W.with(|cell| cell.set(width));
}

/// The window height of the last view built on this thread (800 before the first).
pub(crate) fn window_height() -> f32 {
    WINDOW_H.with(std::cell::Cell::get)
}

/// Whether the sidebar is on screen now: a scene's override, else the web's saved choice and auto-fold range.
pub(crate) fn sidebar_shown_at(s: &State, window_w: f32) -> bool {
    if let Some(pref) = s.sidebar_pref { return pref; }
    // A phone's sidebar is a drawer opened by the header's menu button (never the auto-fold setting).
    if window_w < NARROW_W { return s.drawer_open; }
    let (auto_range, _) = awui_view::sidebar_layout::responsive_sidebar_widths(window_w as f64);
    !s.sidebar_collapsed && !(auto_range && s.autocollapse && !s.opened_while_narrow)
}

pub(crate) fn sidebar_shown(s: &State) -> bool {
    sidebar_shown_at(s, window_width())
}

/// Apply web `collapseSidebar` semantics and animate only that transition. Code-driven scene seeds use `sidebar_pref`.
pub(crate) fn choose_sidebar(s: &mut State, collapsed: bool, narrow_reopen: bool, tx: &mut rune::Tx) {
    let window_w = window_width();
    let before = sidebar_target(s, sidebar_shown_at(s, window_w), window_w);
    s.sidebar_pref = None;
    s.sidebar_collapsed = collapsed;
    s.opened_while_narrow = narrow_reopen;
    if collapsed { s.prefs.set_flag("sidebarCollapsed", true); } else { s.prefs.remove("sidebarCollapsed"); }
    let after = sidebar_target(s, sidebar_shown_at(s, window_w), window_w);
    s.sidebar_animating = window_w >= NARROW_W && !s.reduced_motion() && (before - after).abs() > 0.5;
    let (_, rail) = awui_view::sidebar_layout::responsive_sidebar_widths(window_w as f64);
    let focus = if collapsed {
        if rail { Some("rail-expand") } else if window_w >= NARROW_W { Some("header-expand-sidebar") } else { None }
    } else {
        Some("collapse-sidebar")
    };
    if let Some(key) = focus { tx.focus_when_shown(key, true); }
}

/// Follow window media transitions; a narrow reopen lasts only until that transition, as web effects do.
pub(crate) fn sync_sidebar_window(s: &mut State, window_w: f32) {
    let (narrow, _) = awui_view::sidebar_layout::responsive_sidebar_widths(window_w as f64);
    // A phone's width takes the animated column away, so its completion never comes: end the animation here, or the
    // folded column would come back with the full sidebar cut to 44 px and no rail.
    if window_w < NARROW_W { s.sidebar_animating = false; }
    if s.sidebar_auto_range == Some(narrow) { return; }
    s.sidebar_auto_range = Some(narrow);
    s.opened_while_narrow = false;
    // An automatic media change never rewrites the deliberate saved hide preference.
    s.sidebar_animating = false;
}

/// The header keeps one expand button when the folded sidebar has no rail.
pub(crate) fn header_expand(s: &State) -> bool {
    let window_w = window_width();
    window_w >= NARROW_W && window_w < RAIL_MIN_W && !sidebar_shown_at(s, window_w)
}

/// The chat column's width now: the server's Chat width setting once its draft has loaded
/// (960 comfortable, 1400 wide, unbounded full), else the comfortable default.
pub(crate) fn chat_col(s: &State) -> f32 { s.chat_width_px }

// Desktop chat contents share the web thread's 20 px inner gutter on each side of the width cap.
pub(crate) const CHAT_GUTTER: f32 = 20.0;
pub(crate) const CHAT_SCROLL_GUTTER: f32 = 8.0;

pub(crate) fn dock_col(s: &State) -> f32 { chat_col(s) - 2.0 * CHAT_GUTTER }

/// The web's font stacks (`tokens.css`): bundled Inter/JetBrains Mono first, system fonts in the
/// second, the Symbols fonts last in both for private-use glyphs. One source for the app's
/// opening families and the Font setting's runtime switch.
pub(crate) const FONT_STACKS_BUNDLED: (&str, &str) = (
    "\"Inter\", system-ui, -apple-system, \"Segoe UI\", Roboto, \"Helvetica Neue\", sans-serif, \"Symbols Nerd Font Mono\", \"Symbols Nerd Font\"",
    "\"JetBrains Mono\", ui-monospace, \"SF Mono\", Menlo, Consolas, monospace, \"Symbols Nerd Font Mono\", \"Symbols Nerd Font\"",
);
pub(crate) const FONT_STACKS_SYSTEM: (&str, &str) = (
    "system-ui, -apple-system, \"Segoe UI\", Roboto, \"Helvetica Neue\", sans-serif, \"Symbols Nerd Font Mono\", \"Symbols Nerd Font\"",
    "ui-monospace, \"SF Mono\", \"JetBrains Mono\", Menlo, Consolas, monospace, \"Symbols Nerd Font Mono\", \"Symbols Nerd Font\"",
);

/// The sidebar column's width at rest: full, the 44 px rail, or gone (the web's grid column).
pub(crate) fn sidebar_target(s: &State, shown: bool, window_w: f32) -> f32 {
    if shown { crate::sidebar_ui::sidebar_width(s, window_w) } else if window_w >= RAIL_MIN_W { RAIL_W } else { 0.0 }
}

/// The one completion token on the sidebar's layout width animation.
pub(crate) const SIDEBAR_ANIM_TOKEN: u64 = 1;

/// The sidebar toggle's layout animation: the web's 180 ms grid transition on CSS's own `ease`,
/// or an instant landing for a drag, resize, breakpoint crossing, or reduced motion.
pub(crate) fn sidebar_motion(animate: bool) -> rune::Anim {
    if animate {
        rune::AnimExt::completion(rune::Curve::tween(0.18, rune::Easing::EASE), SIDEBAR_ANIM_TOKEN)
    } else {
        rune::Anim::INSTANT
    }
}

/// The window when no server could be reached and the demo was not asked for: the reason and
/// the way out, never a silent invented inbox.
fn startup_error_dialog(s: &State, error: &str) -> El {
    let t = &s.theme;
    let quit = row()
        .key("startup-error-quit")
        .role("button")
        .label("Quit")
        .focusable(true)
        .h(32.0)
        .px(14.0)
        .radius(8.0)
        .center_y()
        .fill(t.hover())
        .hover(t.active())
        .motion(theme::SPRING)
        .press_scale(theme::PILL_PRESS)
        .press_motion(theme::PRESS_DOWN, theme::PRESS_UP)
        .on_press(|_s: &mut State, tx: &mut rune::Tx| tx.quit())
        .child(text("Quit").font(theme::small()).color(t.text));
    let quit = crate::ripple::on(quit, "startup-error-quit", 8.0, t.text, 0.16);
    let demo = row()
        .key("startup-error-demo")
        .role("button")
        .label("Open demo")
        .focusable(true)
        .h(32.0)
        .px(14.0)
        .radius(8.0)
        .center_y()
        .fill(t.accent)
        .hover(t.accent_hover)
        .motion(theme::SPRING)
        .press_scale(theme::PILL_PRESS)
        .press_motion(theme::PRESS_DOWN, theme::PRESS_UP)
        .on_press(|s: &mut State, _tx: &mut rune::Tx| {
            s.startup_error = None;
            crate::start_ui::scene(s);
        })
        .child(text("Open demo").font(theme::small()).color(t.accent_fg));
    let demo = crate::ripple::on(demo, "startup-error-demo", 8.0, t.accent_fg, 0.26);
    el()
        .key("startup-error")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .fill(t.bg)
        .center()
        .child(
            col()
                .key("startup-error-card")
                .w(440.0)
                .radius(12.0)
                .px(20.0)
                .py(18.0)
                .gap(14.0)
                .fill(t.surface)
                .border(1.0, t.hairline_strong())
                .child(text("awui couldn't reach its server").font(theme::title()).color(t.text))
                .child(text(error.to_string()).font(theme::body()).color(t.text_2).wrap())
                .child(row().gap(8.0).center_y().child(quit).child(demo)),
        )
}

pub fn view(s: &State, cx: &mut rune::Cx<State>) -> El {
    crate::completion::begin_frame(s.now, s.reduced_motion());
    // The pulse is decoration, not a state: Simple bars (the device's liquidEffects off) draws the
    // settled focused ring, exactly as the web's Appearance -> Motion switch does.
    crate::composer_pulse::begin_frame(s.now, s.reduced_motion() || !appearance_ui::liquid(s));
    crate::sliding_indicator::begin_frame(s.now, s.reduced_motion() || !appearance_ui::liquid(s));
    if let Some(error) = &s.startup_error {
        return startup_error_dialog(s, error);
    }
    let t = &s.theme;
    let mut layer = Vec::new();
    let (window_w, window_h) = cx.window_size();
    WINDOW_H.with(|cell| cell.set(window_h));
    let narrow = window_w < NARROW_W;
    set_narrow(narrow);
    set_window_width(window_w);
    let shown = sidebar_shown_at(s, window_w);
    let mut body = row().key("body").w_full().h_full().fill(t.bg);
    if !narrow {
        // The column's width animates in layout on toggle (the web's 180 ms grid transition): the
        // persistent frame stays mounted so the full sidebar renders through the tween while the
        // chat reflows beside it, and the rail takes over once the animation settles at 44 px.
        let target = sidebar_target(s, shown, window_w);
        let animating = s.sidebar_animating;
        let full = crate::sidebar_ui::sidebar_width(s, window_w);
        let content = if shown || animating {
            crate::sidebar_ui::sidebar_at(s, full)
        } else if window_w >= RAIL_MIN_W {
            rail(s, &mut layer)
        } else {
            el()
        };
        body = body.child(
            row()
                .key("sidebar-frame")
                .frame_motion(rune::Anim::INSTANT)
                .h_full()
                .fill(t.surface)
                .clip_x()
                .animated_width(target, sidebar_motion(animating))
                .on_anim_complete(|s: &mut State, _token, finished, _tx: &mut rune::Tx| {
                    if finished { s.sidebar_animating = false; }
                })
                .child(content),
        );
        if shown && !animating {
            body = body.child(crate::sidebar_ui::sidebar_resizer_at(s, full));
        }
    }
    let chat = centre(s, &mut layer);
    let beside = crate::side_ui::on_screen(s);
    crate::code_ui::set_room(crate::side_ui::room(s));
    crate::code_ui::set_shared(crate::side_ui::shared(s));
    // Any mounted right-slot owner stays live but relinquishes its width while Context is selected.
    if s.file_open.is_some() && s.ctx_open && s.ctx_selected && !narrow {
        body = body.child(crate::code_ui::panel(s, &mut layer).w(0.0).disabled(true));
    }
    // whole row at once: keep the live centre mounted, not negated as a hidden live slot.
    body = body.child(if narrow && s.file_open.is_some() && crate::code_ui::slot_width(crate::code_ui::slot_kind(s)) == window_w {
        chat.w(window_w).offset(-window_w, 0.0).disabled(true)
    } else { chat });
    // A phone's context pane is a modal, not a second squeezed column (the web's ContextPanel sheet).
    // A phone's Context sheet is a separate modal, never a squeezed second column.
    body = body.child(if s.ctx_sheet && narrow {
        el()
    } else if s.room_ui.members_open {
        crate::room_ui::members_drawer(s)
    } else if s.file_open.is_some() && !s.ctx_selected {
        crate::code_ui::panel(s, &mut layer)
    } else if s.ctx_open && s.ctx_selected && !narrow {
        // The slot starts after the actual header and visible tabs, without paying TAB_H twice.
        crate::context_ui::dock(s, window_w).offset(0.0, HEADER_H + crate::open_chats_ui::strip_height(s))
    } else {
        el()
    });
    // The window's other half is beside the whole page, its own panes included. One with no room stays live and out of sight.
    if s.side.open {
        let panel = crate::side_ui::panel(s);
        body = body.child(if beside { panel } else { panel.w(0.0).disabled(true) });
    }
    if s.spike_open {
        body = body.child(spike_panel(s));
    }
    // Every hover wash below without its own curves fades over `--dur-hover` on `ease`, in and out, as the web's do.
    let mut frame = col().key("root").w_full().h_full().fill(t.bg).overlay_target(crate::dialog::MODALS).hover_motion_within(theme::HOVER, theme::HOVER).child(body)
        .on_layout_tx(|s: &mut State, [_, _, width, _], _tx| {
            sync_sidebar_window(s, width);
            if width >= 820.0 && s.ctx_sheet {
                // Regaining desktop space restores the saved preference, never a second mounted Context.
                s.ctx_sheet = false;
                s.ctx_motion = Default::default();
                s.ctx_selected = true;
            }
        });
    // Unlike the old float, an in-flow column never installs an outside-dismissal catcher.
    if narrow {
        frame = frame.child(sidebar_sheet(s, shown, window_w));
        if context_sheet_visible(s) {
            frame = frame.child(crate::context_ui::sheet(s, window_w));
        }
    }
    if s.overlay {
        frame = frame.child(overlay(s, cx));
    }
    if s.settings.open {
        frame = frame.child(crate::settings_ui::dialog(s, cx.window_size()));
        if let Some(face) = crate::pairing_ui::dialog(s, cx.window_size()) {
            frame = frame.child(face);
        }
        if let Some(face) = crate::computers_ui::dialogs(s, cx.window_size()) {
            frame = frame.child(face);
        }
        crate::computers_ui::menus(s, &mut layer);
        crate::appearance_ui::overlay(s, &mut layer);
        crate::instances_ui::overlay(s, &mut layer);
        crate::fallback_settings_ui::overlay(s, &mut layer);
        crate::tool_cards_ui::overlay(s, &mut layer);
        crate::voice_ui::overlay(s, &mut layer);
        crate::remote_ui::presence_menu(s, &mut layer);
    }
    // The theme editor ports to the body on the web, over Settings: it layers last of the settings faces.
    if s.settings.open && s.settings.acp.add_open {
        frame = frame.child(crate::acp_ui::add_dialog(s, cx.window_size()));
    }
    if let Some(face) = crate::theme_editor::dialog(s, cx.window_size()) {
        frame = frame.child(face);
    }
    if s.usage.open {
        frame = frame.child(crate::usage_ui::dialog(s, cx.window_size()));
    }
    if s.dashboard.open {
        frame = frame.child(crate::dashboard_ui::dialog(s, cx.window_size()));
    }
    if let Some(face) = crate::pair_phone_ui::dialog(s, cx.window_size()) {
        frame = frame.child(face);
    }
    if let Some(face) = crate::snooze_ui::dialog(s, cx.window_size()) {
        frame = frame.child(face);
    }
    if let Some(details) = crate::context_details::dialog_ui(s, cx.window_size()) { frame = frame.child(details); }
    if s.folders.open {
        frame = frame.child(crate::workspace_ui::dialog(s, cx.window_size()));
    }
    if s.worktree.open {
        frame = frame.child(crate::worktree_ui::dialog(s, cx.window_size()));
    }
    if let Some(face) = crate::project_icon_ui::dialog(s, cx.window_size()) {
        frame = frame.child(face);
    }
    if let Some(face) = crate::prompt_ui::dialog(s, cx.window_size()) {
        frame = frame.child(face);
    }
    if let Some(face) = crate::guest_ui::dialog(s, cx.window_size()) {
        frame = frame.child(face);
    }
    if let Some(face) = crate::pinned_page_ui::dialog(s, cx.window_size()) {
        frame = frame.child(face);
    }
    if s.compare.open {
        frame = frame.child(crate::compare_ui::dialog(s, cx.window_size()));
    }
    if s.races.open {
        frame = frame.child(crate::race_ui::dialog(s, cx.window_size()));
    }
    if s.rename.open {
        frame = frame.child(crate::rename_ui::dialog(s, cx.window_size()));
    }
    if s.team.editor.open { frame = frame.child(crate::team_ui::dialog(s, cx.window_size())); }
    if let Some(face) = crate::starter_team_ui::dialog(s, cx.window_size()) { frame = frame.child(face); }
    if s.room_ui.editor.open { frame = frame.child(crate::room_ui::editor_dialog(s,cx.window_size())); }
    if s.routines.open { frame = frame.child(crate::routines_ui::dialog(s, cx.window_size())); }
    if s.memory.open { frame = frame.child(crate::memory_ui::dialog(s, cx.window_size())); }
    if s.shortcuts_open {
        frame = frame.child(crate::shortcuts_ui::dialog(s, cx.window_size()));
    }
    if let Some(face) = crate::output_ui::dialog(s, cx.window_size()) { frame = frame.child(face); }
    if let Some(card) = crate::code_picture::offscreen(s) { frame = frame.child(card); }
    // The picture a thumbnail opened: a modal over everything but the palette, closing on Escape.
    if let Some(face) = crate::image_store::viewer(s, cx.window_size()) { frame = frame.child(face); }
    if let Some(face) = crate::agent_transcript_ui::dialog(s, cx.window_size()) { frame = frame.child(face); }
    if let Some(face) = crate::restore_notice::notice(s, cx.window_size()) { frame = frame.child(face); }
    if let Some(face) = crate::turn_actions::menu(s, cx.window_size()) { frame = frame.child(face); }
    if let Some(face) = crate::side_ui::question(s, cx.window_size()) { frame = frame.child(face); }
    if let Some(face) = crate::second_opinion_ui::dialog(s, cx.window_size()) { frame = frame.child(face); }
    if let Some(face) = crate::worker_plan_ui::dialog_ui(s, cx.window_size()) { frame = frame.child(face); }
    if let Some(face) = crate::worker_plan_ui::select_menu(s) { frame = frame.child(face); }
    if let Some(face) = crate::timeline_ui::timing_dialog(s, cx.window_size()) {
        frame = frame.child(face);
    }
    if let Some(face) = crate::timeline_ui::file_dialog(s, cx.window_size()) {
        frame = frame.child(face);
    }
    if let Some(face) = crate::timeline_ui::restore_dialog(s, cx.window_size()) {
        frame = frame.child(face);
    }
    if let Some(face) = crate::handoff_ui::model_dialog(s, cx.window_size()) { frame = frame.child(face); }
    if let Some(face) = crate::handoff_ui::target_dialog(s, cx.window_size()) { frame = frame.child(face); }
    if let Some(face) = crate::handoff_ui::handoff_dialog(s, cx.window_size()) {
        frame = frame.child(face);
    }
    if let Some(face) = crate::handoff_ui::handover_dialog(s, cx.window_size()) {
        frame = frame.child(face);
    }
    if s.palette_open {
        frame = frame.child(crate::palette_ui::palette(s, cx.window_size()));
    }
    if let Some(menus) = crate::side_ui::menus(s) { frame = frame.child(menus); }
    if let Some(menus) = crate::compare_ui::menus(s) { frame = frame.child(menus); }
    crate::dashboard_ui::menus(s, &mut layer, cx.window_size());
    if s.nav.browse {
        frame = frame.child(match s.nav.scope { crate::session_nav::Scope::Sessions => crate::browse_ui::dialog(s, cx.window_size()), crate::session_nav::Scope::Project => crate::project_search_ui::dialog(s, cx.window_size()) });
    }
    if s.nav.harness_menu { layer.push(crate::sidebar_ui::harness_menu(s)); }
    if s.nav.browse_filter.is_some() { layer.push(crate::browse_ui::filter_choices(s)); }
    if s.appearance.theme_menu { layer.push(crate::theme_menu::menu(s)); }
    if s.nav.unified_options { layer.push(crate::unified_sidebar::options_menu(s)); }
    if let Some(tab_overlay) = crate::tab_browser::overlays(s) { layer.push(tab_overlay); }
    layer.extend(crate::side_tabs_ui::menu(s));
    layer.extend(crate::side_ui::composer_menu(s));
    layer.extend(crate::voice_ui::drop_ui(s));
    if s.nav.filters_open { layer.push(crate::browse_ui::filters(s)); }
    if s.nav.view_menu { layer.push(crate::classic_sidebar::view_menu(s)); }
    if let Some(index) = s.nav.row_menu { layer.push(crate::browse_ui::row_actions(s, index)); }
    if let Some(card) = crate::browse_ui::preview(s) { layer.push(card); }
    if let Some(card) = crate::file_preview_ui::preview(s) { layer.push(card); }
    crate::toasts::stack(s, &mut layer);
    // Under every open popover, a clear sheet the size of the window: a press anywhere outside the popover closes it.
    if s.start.menu.is_some() {
        layer.insert(0, el().key("start-pop-dismiss").absolute(0.0, 0.0).w_full().h_full().on_press(|s: &mut State| { s.start.menu = None; s.draft.focused = true; }));
    }
    if s.any_pop() {
        layer.insert(
            0,
            el().key("pop-dismiss").absolute(0.0, 0.0).w_full().h_full().on_press(|s: &mut State| s.close_pops()),
        );
    }
    // The first run's questions stand over everything the window already holds.
    if let Some(face) = crate::setup_ui::view(s, cx.window_size()) { frame = frame.child(face); }
    rune_kit::root(frame, layer).on_window_focus(|s: &mut State, focused, _tx: &mut rune::Tx| s.window_focused = focused)
}

/// The sidebar as the phone drawer over the chat in a narrow window (the web's `.sidebar` under 819 px): `min(88vw, 340px)` wide,
/// sliding in over 0.16 s on CSS `ease` (never sprung, as the web's `transform 0.16s ease`), with the float shadow, over a scrim that
/// closes it (`fade-in 0.18s ease`, and gone at once with the web's `.backdrop.is-open`). Closed, it waits just off the edge, out of every hit test and tab order.
fn sidebar_sheet(s: &State, shown: bool, window_w: f32) -> El {
    let w = (window_w * 0.88).min(340.0);
    let mut sheet = el()
        .key("sidebar-sheet")
        .absolute(0.0, 0.0)
        .w(w)
        .h_full()
        .offset(if shown { 0.0 } else { -(w + 12.0) }, 0.0)
        .offset_motion(rune::Curve::tween(0.16, rune::Easing::EASE))
        .shadow(8.0, 28.0, Color::p3(0.0, 0.0, 0.0).alpha(0.38));
    if shown {
        sheet = sheet.child(crate::sidebar_ui::sidebar_at(s, w)).clip_rounded(0.0);
    }
    let mut layer = el().key("sidebar-layer").absolute(0.0, 0.0).w_full().h_full();
    if shown {
        layer = layer.child(
            el()
                .key("sidebar-scrim")
                .absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .fill(Color::p3(0.0, 0.0, 0.0).alpha(0.45))
                .transition(Transition::opacity())
                .transition_motion(rune::Curve::tween(0.18, rune::Easing::EASE), rune::Anim::INSTANT)
                .on_press(|s: &mut State, tx: &mut rune::Tx| { s.drawer_open = false; s.sidebar_pref = None; tx.return_focus("drawer-open", true); }),
        );
    }
    layer.child(sheet)
}

/// The folded sidebar in a wide window (`SidebarRail`, app-frame.css): a 44 px column on the surface with a hairline edge. From the
/// top: expand, new chat, search; then the needs-you and working counts, each glyph wearing its count as a corner badge; and at the
/// bottom the footer's usage, theme and settings.
fn rail(s: &State, layer: &mut Vec<El>) -> El {
    let t = &s.theme;
    let asking = s.rows.iter().filter(|r| r.state == RowState::Asking).count();
    let working = s.rows.iter().filter(|r| r.state == RowState::Working).count();
    let button = |key: &str, glyph: Glyph, label: &str, ink: Color| icon_button(key.to_string(), glyph, label, ink, t).size(32.0, 32.0);
    let badged = |b: El, count: usize, warn: bool| {
        let mut wrap = el().size(32.0, 32.0).child(b);
        if count > 0 {
            let word = if count > 99 { "99+".to_string() } else { count.to_string() };
            wrap = wrap.child(
                row()
                    .key("rail-badge")
                    .absolute(17.0, -1.0)
                    .min_w(15.0)
                    .h(15.0)
                    .px(4.0)
                    .radius(8.0)
                    .center()
                    .fill(if warn { t.surface } else { t.raised() })
                    .border(1.0, if warn { t.warn.alpha(0.5) } else { t.hairline_strong() })
                    .child(text(word).font(TextStyle::new(10.0, 600.0).lh(13.0)).color(if warn { t.warn } else { t.text_2 })),
            );
        }
        wrap
    };
    let mut counts = col().key("rail-counts").gap(4.0).mt(6.0).items_center();
    let peek = |which: RowState| move |s: &mut State| s.rail_peek = if s.rail_peek == Some(which) { None } else { Some(which) };
    if asking > 0 {
        counts = counts.child(badged(button("rail-asking", icons::WARNING, &format!("{asking} need you"), t.warn).expanded(s.rail_peek == Some(RowState::Asking)).on_press(peek(RowState::Asking)), asking, true));
    }
    if working > 0 {
        counts = counts.child(badged(button("rail-working", icons::RAYS, &format!("{working} working"), t.muted).expanded(s.rail_peek == Some(RowState::Working)).on_press(peek(RowState::Working)), working, false));
    }
    if let Some(which) = s.rail_peek {
        layer.push(rail_peek(s, which));
    }
    row()
        .key("sidebar-rail-wrap")
        .w(RAIL_W)
        .h_full()
        .fill(t.surface)
        .transition(Transition::opacity())
        .transition_motion(theme::ENTER, theme::LEAVE)
        .child(
            col()
                .key("sidebar-rail")
                .grow(1.0)
                .h_full()
                .py(10.0)
                .gap(4.0)
                .items_center()
                .child(button("rail-expand", icons::SIDEBAR, "Expand sidebar", t.muted).on_press(|s: &mut State, tx: &mut rune::Tx| s.toggle_sidebar(tx)))
                .child(button("rail-new", icons::PLUS, "New chat", t.muted).on_press(|s: &mut State| s.show_start()))
                .child(button("rail-search", icons::SEARCH, "Search", t.muted).on_press(|s: &mut State| crate::palette_ui::open(s)))
                .child(counts)
                .child(el().grow(1.0))
                .child(button("rail-usage", icons::GAUGE, "Usage", t.muted).on_press(|s: &mut State| s.open_usage()))
                .child(crate::theme_menu::trigger(s, "rail-theme").size(32.0, 32.0))
                .child(button("rail-settings", icons::SETTINGS, "Settings", t.muted).on_press(|s: &mut State| s.open_settings())),
        )
        .child(el().w(1.0).h_full().fill(t.hairline()))
}

/// The rail's peek (`.menu-list.rail-peek`): the sessions behind a count, as a menu that pops from the right of its button,
/// up to 300 wide and 320 tall (then it scrolls). Each row is the session's title over its project; choosing one opens it.
fn rail_peek(s: &State, which: RowState) -> El {
    let t = &s.theme;
    let (anchor, label) = if which == RowState::Asking { ("rail-asking", "Waiting on you") } else { ("rail-working", "Running") };
    let mut list = col().key("rail-peek-list").w_full().gap(2.0).max_h(308.0).scroll(ScrollSpec { stick_bottom: false });
    let mut any = false;
    for (index, r) in s.rows.iter().enumerate().filter(|(_, r)| r.state == which) {
        any = true;
        list = list.child(
            col()
                .key(format!("rail-peek-{index}"))
                .role("menuitem")
                .label(r.title.clone())
                .focusable(true)
                .w_full()
                .min_h(32.0)
                .px(10.0)
                .py(5.0)
                .gap(1.0)
                .radius(8.0)
                .hover(t.hover())
                .on_press(move |s: &mut State| {
                    s.close_pops();
                    s.open_row(index);
                })
                .child(text(r.title.clone()).font(theme::body_medium_13()).color(t.text).truncate())
                .child(text(r.subtitle.clone()).font(TextStyle::new(11.5, 400.0).lh(15.0)).color(t.muted).truncate()),
        );
    }
    if !any {
        list = list.child(text("Nothing here now.").font(theme::small()).color(t.muted).px(10.0).py(8.0));
    }
    col()
        .key("rail-peek")
        .role("menu")
        .label(label)
        .anchored(anchor.to_string(), Side::Right, Align::Start, 8.0)
        .w(300.0)
        .padding(6.0)
        .radius(14.0)
        .fill(t.raised())
        .border(1.0, t.hairline())
        .shadow(16.0, 28.0, t.bg.alpha(0.55))
        .on_escape(|s: &mut State, _tx: &mut rune::Tx| s.close_pops())
        // `SidebarRail.tsx`'s `menu-list rail-peek`: pop-down, and unmounted at once on close (it has no leave).
        .transition(theme::pop_down())
        .transition_motion(theme::SPRING_ANIM, rune::Anim::INSTANT)
        .child(list)
}

/// The chat column's width: the window less the sidebar and whatever sits on the right (a work pane, the context
/// panel). Read from the last layout, so the first frame assumes the roomy case.
pub(crate) fn chat_width() -> f32 {
    rune::memo::layout_with("centre", |r| r[2]).unwrap_or(1000.0)
}

/// A stroked vector icon in awui's 16px grid, scaled to `size`: the path is drawn, never a glyph that may be missing.
/// The shape's element is given the icon's own box and a 16-unit view box, so a 12 or 14 px icon is the 16 px drawing
/// shrunk about its centre, not the 16 px drawing hung from the box's top-left corner (which made every spinner droop).
pub fn icon(key: impl rune::IntoMemoKey, glyph: Glyph, size: f32, color: Color) -> El {
    el().key(key).size(size, size).child(el().size(size, size).shape(glyph_shape_at(glyph, color, size)))
}

/// The same shape stretched to a `size` px element: the view box is the 16 px grid and the stroke scales with it,
/// as an SVG's does in the web UI.
pub fn glyph_shape_at(glyph: Glyph, color: Color, size: f32) -> Shape {
    let mut shape = Shape::new().view_box(16.0, 16.0);
    if !glyph.fill.is_empty() {
        shape = shape.fill_svg(glyph.fill, color);
    }
    if !glyph.stroke.is_empty() {
        shape = shape.stroke_svg(glyph.stroke, 1.5 * size / 16.0, LineCap::Round, color);
    }
    shape
}

pub fn hairline(t: &Theme) -> El {
    el().w_full().h(1.0).fill(t.hairline())
}

/// awui's 28px icon button: muted, an 8px radius, a hover wash, a 16px stroked mark centred in it.
pub fn icon_button(key: impl rune::IntoMemoKey, path: Glyph, label: &str, color: Color, t: &Theme) -> El {
    let key: String = key.memo_key_str().to_string();
    let control = el()
        .key(key.clone())
        .role("button")
        .label(label)
        .focusable(true)
        .size(28.0, 28.0)
        .radius(8.0)
        .hover(t.hover())
        // `.icon-btn:active`: it gives to `--pill-press` on `--spring-press` and comes back on `--spring`.
        .press_scale(theme::PILL_PRESS)
        .press_motion(theme::PRESS_DOWN, theme::PRESS_UP)
        .center()
        .child(icon("glyph", path, 16.0, color));
    crate::ripple::on(control, &key, 8.0, t.text, 0.14)
}

pub fn icon_button_sized(key: impl rune::IntoMemoKey, path: Glyph, label: &str, color: Color, t: &Theme, size: f32, glyph_size: f32) -> El {
    icon_button_shaped(key, path, label, color, t, size, glyph_size, 8.0)
}

/// A composer tool (attach, mic): no face until it is touched, then a full circle at the capsules' height.
pub fn composer_tool(key: impl rune::IntoMemoKey, path: Glyph, label: &str, color: Color, t: &Theme, size: f32) -> El {
    icon_button_shaped(key, path, label, color, t, size, 16.0, size / 2.0)
}

/// The corner is one argument because the ripple clips its control to it.
#[allow(clippy::too_many_arguments)]
fn icon_button_shaped(key: impl rune::IntoMemoKey, path: Glyph, label: &str, color: Color, t: &Theme, size: f32, glyph_size: f32, radius: f32) -> El {
    let key: String = key.memo_key_str().to_string();
    let control = el()
        .key(key.clone())
        .role("button")
        .label(label)
        .focusable(true)
        .size(size, size)
        .radius(radius)
        .hover(t.hover())
        // `.icon-btn:active`: it gives to `--pill-press` on `--spring-press` and comes back on `--spring`.
        .press_scale(theme::PILL_PRESS)
        .press_motion(theme::PRESS_DOWN, theme::PRESS_UP)
        .center()
        .child(icon("glyph", path, glyph_size, color));
    crate::ripple::on(control, &key, radius, t.text, 0.14)
}

/// The web's glass rim (`--glass-rim`): a 1 px inset specular along the top and leading edge, sharing the
/// surface radius so the step reads as glass rather than a flat card.
pub(crate) fn glass_rim(mut e: El, t: &Theme) -> El {
    for s in [
        Shadow { x: 0.0, y: 1.0, blur: 0.0, spread: 0.0, color: t.glass_rim_top(), inset: true },
        Shadow { x: 1.0, y: 0.0, blur: 0.0, spread: 0.0, color: t.glass_rim_lead(), inset: true },
    ] {
        e = e.box_shadow(s);
    }
    e
}

/// A composer card's elevation and focus ring (web `.composer-card` and `:focus-within`):
/// the soft/cast shadows under a hairline edge at rest, the float pair plus a 2 px accent ring
/// (55 %) while focus sits inside. The caller keeps the card's border and glass lip.
pub(crate) fn composer_surface(mut e: El, t: &Theme, focused: bool, pulse_key: &str) -> El {
    let strength = if t.light { 0.2 } else { 0.4 };
    let black = |a: f32| Color::p3(0.0, 0.0, 0.0).alpha(a);
    if focused {
        // The focus pulse (composer_pulse.rs, the web's composer-focus-pulse keyframe): the ring's
        // own spread runs out and settles back on the same spring the web's keyframe draws it on.
        // One ring shadow at either spread, so no second accent edge shows mid-pulse, and the
        // card's box, its children and the caret never reflow.
        let ring_spread = crate::composer_pulse::spread(pulse_key).map_or(2.0, |grow| 2.0 + grow);
        e = e.box_shadow(Shadow { x: 0.0, y: 2.0, blur: 6.0, spread: 0.0, color: black(strength), inset: false });
        e = e.box_shadow(Shadow { x: 0.0, y: 16.0, blur: 40.0, spread: 0.0, color: black((strength * 1.4).min(1.0)), inset: false });
        e = e.box_shadow(Shadow { x: 0.0, y: 0.0, blur: 0.0, spread: ring_spread, color: t.accent.alpha(0.55), inset: false });
    } else {
        e = e.box_shadow(Shadow { x: 0.0, y: 1.0, blur: 2.0, spread: 0.0, color: black(strength * 0.8), inset: false });
        e = e.box_shadow(Shadow { x: 0.0, y: 8.0, blur: 24.0, spread: 0.0, color: black(strength * 0.55), inset: false });
        e = e.box_shadow(Shadow { x: 0.0, y: 4.0, blur: 24.0, spread: -2.0, color: black(strength * 0.8), inset: false });
        if t.light { e = e.box_shadow(Shadow { x: 0.0, y: -1.0, blur: 0.0, spread: 0.0, color: t.text.alpha(0.06), inset: true }); }
    }
    e
}

/// The web's `--shadow-float`: two black layers at the scheme's shadow strength (20% light, 40% dark).
pub(crate) fn float_shadow(mut e: El, t: &Theme) -> El {
    e = e.box_shadow(Shadow { x: 0.0, y: 2.0, blur: 6.0, spread: 0.0, color: t.shadow_near(), inset: false });
    e = e.box_shadow(Shadow { x: 0.0, y: 16.0, blur: 40.0, spread: 0.0, color: t.shadow_far(), inset: false });
    e
}

/// The web's small action (\`.btn.btn-small\`): 28 px tall, 8 px radius, 10 px side padding, 13/500 label,
/// one hairline edge for Neutral and none for Ghost/Primary. Used wherever a row or footer carries the
/// compact action family.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum SmallTone { Neutral, Ghost, Primary, Saved, Failed }

pub(crate) fn small_action(t: &Theme, key: impl Into<String>, label: &str, tone: SmallTone, enabled: bool, lead: Option<Glyph>) -> El {
    action_sized(t, key, label, tone, enabled, lead, 28.0, 11.0, theme::body_medium_13())
}

/// The web's standard button (\`.btn\`, \`.btn-ghost\`, \`.btn-primary\`): 34 px tall, 8 px radius,
/// 14 px side padding (+ 1 px border), 14/500 label on a 21 px line.
pub(crate) fn action(t: &Theme, key: impl Into<String>, label: &str, tone: SmallTone, enabled: bool, lead: Option<Glyph>) -> El {
    action_sized(t, key, label, tone, enabled, lead, 34.0, 15.0, TextStyle::new(14.0, 500.0).lh(21.0))
}

/// The dialog field kit (`controls.css` `.input`, `.select` and the dialog `textarea`): the
/// rune-kit field's own 28 px box, 8 px padding and 6 px corners fall a control short of the
/// web's 34 px `--r-sm` well, and its elevation shadow reads as no border at all where the web
/// draws a 1 px `--hairline-strong` edge at rest. The field box is 34 px tall with 10 px side
/// padding; the multi-line field follows the dialog's textarea: the chat font (14.5/21.75) over
/// 6 px of padding, not the kit's 13/1.35 over 8. Scoped to the dialogs' own clone so the
/// app-wide kit's header and composer fields keep their sizes.
pub(crate) fn dialog_kit(s: &State) -> rune_kit::Kit {
    let mut kit = s.kit.clone();
    kit.metrics.field = Some(rune_kit::FieldMetrics {
        height: 34.0,
        padding_x: 10.0,
        radius: 8.0,
        ..rune_kit::FieldMetrics::kit(&kit)
    });
    kit.metrics.text_area = Some(rune_kit::TextAreaMetrics {
        style: appearance_ui::scale_text(TextStyle::new(14.5, 400.0).lh(21.75), s.appearance.text_scale),
        padding: 6.0,
    });
    kit.metrics.text_area_min_height = Some(34.0);
    kit
}

/// A dialog field's visible box (`controls.css` `.input`): the rune-kit shell paints only elevation
/// shadows at rest, so the dialogs draw the web's 1 px `--hairline-strong` edge themselves, outside
/// the field's own 34 px fill. Full-bleed children by design: the field is the box's only content.
pub(crate) fn dialog_field(s: &State, field: El) -> El {
    let t = &s.theme;
    col().w_full().radius(8.0).clip_rounded(8.0).border(1.0, t.hairline_strong()).center_y().child(field)
}

fn action_sized(t: &Theme, key: impl Into<String>, label: &str, tone: SmallTone, enabled: bool, lead: Option<Glyph>, height: f32, pad_x: f32, font: TextStyle) -> El {
    let (fill, hover, ink, edge) = match (tone, enabled) {
        (SmallTone::Neutral, true) => (Color::TRANSPARENT, t.hover(), t.text, t.hairline_strong()),
        (SmallTone::Neutral, false) => (Color::TRANSPARENT, Color::TRANSPARENT, t.text, t.hairline_strong()),
        (SmallTone::Ghost, true) => (Color::TRANSPARENT, t.hover(), t.text, Color::TRANSPARENT),
        (SmallTone::Ghost, false) => (Color::TRANSPARENT, Color::TRANSPARENT, t.text, Color::TRANSPARENT),
        (SmallTone::Primary, true) => (t.text, theme::srgb_mix(t.text, t.bg, 0.15), t.bg, Color::TRANSPARENT),
        (SmallTone::Primary, false) => (t.text.alpha(0.10), t.text.alpha(0.10), t.muted, Color::TRANSPARENT),
        (SmallTone::Saved, _) => (t.ok, t.ok, t.bg, Color::TRANSPARENT),
        (SmallTone::Failed, _) => (t.danger, t.danger_hover, t.bg, Color::TRANSPARENT),
    };
    let mut e = row()
        .key(key.into())
        .role("button")
        .label(label.to_string())
        .focusable(enabled)
        .disabled(!enabled)
        .h(height)
        .px(pad_x)
        .gap(6.0)
        .radius(8.0)
        .center()
        .fill(fill)
        .hover(hover)
        .border(1.0, edge)
        .motion(theme::PRESS)
        .press_scale(theme::PILL_PRESS).press_motion(theme::PRESS_DOWN, theme::PRESS_UP);
    if !enabled && !matches!(tone, SmallTone::Primary) { e = e.opacity(0.5); }
    if let Some(glyph) = lead { e = e.child(icon("lead", glyph, 13.0, ink)); }
    let key = e.key_ref().unwrap_or_default().to_string();
    let e = e.child(text(label.to_string()).font(font).color(ink));
    crate::ripple::on(e, &key, 8.0, if matches!(tone, SmallTone::Primary | SmallTone::Saved | SmallTone::Failed) { t.bg } else { t.text }, if enabled && matches!(tone, SmallTone::Primary | SmallTone::Saved | SmallTone::Failed) { 0.26 } else { 0.16 })
}

/// A composer pill (`--pill-h` 32, `--r-control`, `--hover` face, 13 at the medium weight).
pub(crate) fn pill(key: impl rune::IntoMemoKey, label: &str, value: &str, chevron: bool, open: bool, t: &Theme) -> El {
    let mut chip = row()
        .key(key)
        .role("button")
        .label(label)
        .focusable(true)
        .expanded(open)
        .h(32.0)
        .px(8.0)
        .gap(7.0)
        .radius(8.0)
        .center_y()
        .fill(if open { t.active() } else { t.hover() })
        .hover(t.active())
        // The label truncates inside the pill (ellipsis before the chevron): a capped pill whose text
        // cannot shrink paints its words and chevron past its own background.
        .child(text(value).font(theme::small()).color(t.text).truncate().min_w(0.0));
    if chevron {
        chip = chip.child(icon("chevron", icons::CHEVRON_DOWN, 12.0, t.muted));
    }
    let key = chip.key_ref().unwrap_or_default().to_string();
    crate::ripple::surface(chip, &key, 8.0, t.text, 0.14, theme::PILL_PRESS)
}

// ------------------------------------------------------------------ left column

// ------------------------------------------------------------- centre column

fn centre(s: &State, layer: &mut Vec<El>) -> El {
    // A room view is never the start screen, even with no chat session open.
    let starting = s.session.is_none() && s.opening.is_none() && s.messages.is_empty() && s.turns.is_empty() && !s.room_ui.view;
    let mut column = col().key("centre").grow(1.0).h_full().min_w(0.0).items_center();
    // A sidebar toggle moves the chat on layout animation frames; an instant frame keeps the chat
    // beside the column instead of a second Rune spring trailing it by up to a column's width.
    if s.sidebar_animating { column = column.frame_motion(rune::Anim::INSTANT); }
    let mut column = column
        .on_layout_tx(|s: &mut State, [_, _, width, _], tx| { tx.live_only(); crate::code_ui::record_main_width(s, width); });
    // The strip is a way between chats: by default it is there only while another one is open (`open_chats_ui`).
    if crate::open_chats_ui::strip_shown(s) { column = column.child(tab_strip(s)); }
    // A chat still being opened has the pane to itself, so nothing typed can reach the chat that was left. Once it has
    // landed the splash lies over it for a frame and fades.
    let splash = crate::splash_ui::view(s).map(|splash| {
        let top = crate::open_chats_ui::strip_height(s);
        el().key("splash-pane").pin(Some(0.0), Some(top), Some(0.0), Some(0.0)).child(splash)
    });
    if crate::splash_ui::covers(s) { return column.children(splash); }
    if starting {
        return column.child(chat_header(s)).child(crate::start_ui::view(s, layer));
    }
    column
        .child(if s.room_ui.view { crate::room_ui::header(s) } else { chat_header(s) })
        .child(if s.room_ui.view { crate::room_ui::body(s) } else { stage(s, layer) })
        .children(crate::appearance_ui::status_bar(s))
        .children(splash)
}

/// The opening chat's header: its name where the chat's own will be, and the sidebar's buttons, which still work.
pub(crate) fn splash_header(s: &State, title: &str) -> El {
    let t = &s.theme;
    row().key("splash-header").w_full().h(HEADER_H).px(12.0).gap(8.0).center_y()
        .children(drawer_button(s, t)).children(expand_button(s, t)).children(crate::open_chats_ui::header_button(s))
        .child(text(title.to_string()).font(theme::header_title()).color(t.text).truncate().min_w(0.0).shrink())
        .child(el().w_full().absolute(0.0, HEADER_H - 1.0).h(1.0).fill(t.hairline()))
}

/// "Jump to latest" (`.jump`): a 32 px round button at the right, outside the chat column when there is room, floating 8 px
/// above the dock's first card in the band's solid part. It rises in on the spring and sinks out quickly, and shows only
/// while the transcript is scrolled away from its end.
fn jump(s: &State, stage_w: f32, y: f32) -> El {
    let t = &s.theme;
    let right = ((stage_w - chat_col(s)) / 2.0 - 42.0).max(8.0);
    let button = el()
        .key("jump")
        .role("button")
        .label("Jump to latest")
        .focusable(true)
        .size(32.0, 32.0)
        .radius(16.0)
        .center()
        .fill(t.card())
        .border(1.0, t.hairline_strong())
        .outline(4.0, 0.0, t.bg)
        .shadow(4.0, 14.0, Color::p3(0.0, 0.0, 0.0).alpha(0.35))
        .hover(t.raised())
        .on_press(|_s: &mut State, tx: &mut rune::Tx| tx.scroll_to_bottom("transcript"))
        .child(icon("jump-arrow", icons::CHEVRON_DOWN, 14.0, t.text_2));
    // On a desk the button waits out of sight until the pointer is over the conversation, as the web's does (its
    // `rise-in-corner` entry and `sink-out` exit are the transition below; the reveal is the quick hover fade).
    el().key("jump-wrap")
        .absolute((stage_w - right - 32.0).max(0.0), y)
        .opacity(if s.stage_hover { 1.0 } else { 0.0 })
        .opacity_motion(rune::Curve::tween(0.12, theme::EASE_OUT))
        .transition(Transition::asymmetric(
            Transition::offset(0.0, 14.0).combined(Transition::opacity()),
            Transition::offset(0.0, 8.0).combined(Transition::opacity()),
        ))
        .transition_motion(theme::SPRING_ANIM, theme::SINK)
        .child(crate::ripple::on(button, "jump", 16.0, t.text, 0.12))
}

/// What the dock is assumed to measure until the first layout has told us (the composer with nothing above it).
pub(crate) const DOCK_H_GUESS: f32 = 166.0;

/// The transcript and the composer over it: the composer's dock floats at the stage's bottom edge and the text scrolls under its
/// scrim, so the reading height is the whole stage. The transcript ends in a spacer as tall as the dock so the last line can
/// always be scrolled clear of it. Both heights are last frame's layout, read back by key.
fn stage(s: &State, layer: &mut Vec<El>) -> El {
    let dock_h = rune::memo::layout_with("dock", |r| r[3]).unwrap_or(DOCK_H_GUESS);
    let stage_h = rune::memo::layout_with("stage", |r| r[3]);
    let dock = crate::composer_ui::dock(s, layer);
    let dock_top = stage_h.map_or(-10_000.0, |h| (h - dock_h).max(0.0));
    let mut stage = col()
        .key("stage")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .on_hover_change(|s: &mut State, inside: bool, _tx: &mut rune::Tx| s.stage_hover = inside)
        .child(crate::remote_ui::banner(s))
        .child(transcript(s, dock_h))
        .children(crate::transcript_nav::bar(s).map(|sticky| sticky.absolute(0.0, 0.0).w_full()))
        // While a first send is in flight the start card follows the dock's normal bottom slot,
        // into place behind the real prompt. Keep one matched card instead of unmounting it in between.
        .child(if s.start.busy && s.start.pending.is_some() && s.session.is_none() {
            crate::start_ui::composer(s, layer).absolute(0.0, dock_top)
        } else {
            dock.absolute(0.0, dock_top)
        });

    if s.opening.is_some() && s.turns.is_empty() {
        stage = stage.child(crate::start_ui::opening_chat(s));
    }
    if let Some(find) = crate::find_ui::bar(s) {
        stage = stage.child(find);
    }
    if s.scrolled_up {
        let stage_w = rune::memo::layout_with("stage", |r| r[2]).unwrap_or(1000.0);
        stage = stage.child(jump(s, stage_w, dock_top + crate::composer_ui::SCRIM_H - 32.0 - 8.0));
    }
    stage
}


/// Every chat, draft and room uses the owned tab controller; no second room-only projection.
fn tab_strip(s: &State) -> El { crate::tab_browser::strip(s) }

/// Prefer the server's own name for a named instance too; built-ins are a
/// fallback for a fixture, not a reason to relabel the running harness.
pub(crate) fn harness_label(s: &State) -> &str {
    let id = match (s.base.is_some(), s.session.as_ref().and_then(|session| session.value.get("harnessId").and_then(serde_json::Value::as_str)), s.open_row.and_then(|i| s.rows.get(i))) {
        (true, Some(id), _) => id,
        (true, _, Some(row)) => &row.harness,
        (_, Some(id), _) => id,
        _ => return "Pi",
    };
    s.harnesses.iter().find(|h| h.id == *id).map_or_else(|| crate::inbox::harness_name(id), |h| h.display_name.as_str())
}


/// A just-created chat uses its returned project's name before the next session listing finds its row.
fn breadcrumb_project(s: &State, t: &Theme, phone: bool) -> El {
    let name = s.session.as_ref().and_then(|session| session.value.get("workspace")?.get("name")?.as_str()).unwrap_or("awui");
    text(name).font(if phone { theme::header_project_phone() } else { theme::header_project() }).color(t.muted).truncate().shrink_by(0.0).max_w(168.0)
}

/// The header's expand button when the folded sidebar has no rail (`App.tsx`: `collapsed && !railed`).
fn expand_button(s: &State, t: &Theme) -> Option<El> {
    crate::ui::header_expand(s).then(|| icon_button("header-expand-sidebar", icons::SIDEBAR, "Expand sidebar", t.muted, t).size(32.0, 32.0).on_press(|s: &mut State, tx: &mut rune::Tx| s.toggle_sidebar(tx)))
}

/// A phone's drawer opener (`App.tsx`: `.drawer-open`, under 820 px only).
fn drawer_button(_s: &State, t: &Theme) -> Option<El> {
    crate::ui::narrow().then(|| icon_button("drawer-open", icons::MENU, "Open menu", t.muted, t).size(32.0, 32.0).on_press(|s: &mut State| s.drawer_open = true))
}

/// The single-line crumb's tail: the harness word, then the identity facts after it, both only
/// when the header has room for them (`header_identity::facts`).
fn append_sub(crumb: El, harness: Option<El>, sub: Vec<El>) -> El {
    let crumb = match harness {
        Some(harness) => crumb.child(harness),
        None => crumb,
    };
    crumb.children(sub)
}

/// The breadcrumb header: the project, the session's name, its state and the toolbar.
fn chat_header(s: &State) -> El {
    let t = &s.theme;
    if s.session.is_none() && s.opening.is_none() && s.turns.is_empty() {
        let mut head = row().key("chat-header").w_full().h(HEADER_H).px(12.0).gap(8.0).center_y();
        if let Some(button) = drawer_button(s, t) { head = head.child(button); }
        if let Some(button) = expand_button(s, t) { head = head.child(button); }
        head = head.children(crate::open_chats_ui::header_button(s));
        return head.child(text("New chat").key("new-chat-title").font(theme::row_title()).color(t.text)).child(el().grow(1.0)).child(icon_button("more", icons::MORE, "More", t.muted, t).size(32.0, 32.0).on_press(|s: &mut State| s.pop(3))).child(el().w_full().absolute(0.0, HEADER_H - 1.0).h(1.0).fill(t.hairline()));
    }
    // The header names the chat on screen: the active tab, which is the newest session when a
    // server is read. Its state is that session's, so the dot and the word agree with its row.
    // The facts after the title are the web's `.chat-sub` in its order (`header_ui`): the live
    // status word, the harness word, a bot thread's glyph and memory, its lineage, the agent's
    // own line, and the device count — each kept whole while the title yields, then giving way
    // in the container order (`header_identity::facts`).
    let title = s.tabs.get(s.active_tab).map(String::as_str).unwrap_or("");
    let width = crate::header_ui::header_width();
    let two_line = awui_view::header_identity::two_line_phone(Some(f64::from(window_width())));
    let facts = awui_view::header_identity::facts(width, two_line);
    let status = crate::header_ui::status_for(s);
    let mut sub: Vec<El> = Vec::new();
    if let Some(bot) = crate::header_ui::bot_glyph(s) { sub.push(bot); }
    if facts.show_memory {
        if let Some(memory) = crate::header_ui::memory_chip(s) { sub.push(memory); }
    }
    if let Some(lineage) = crate::header_ui::lineage_chip(s, facts.lineage_max_ch) { sub.push(lineage); }
    if facts.show_agent_status {
        if let Some(line) = crate::header_ui::agent_status(s) { sub.push(line); }
    }
    if let Some(viewers) = crate::header_ui::viewers_chip(s) { sub.push(viewers); }
    let harness = facts.show_harness.then(|| text(harness_label(s)).key("badge-harness").font(theme::header_fact()).color(t.muted).truncate().shrink_by(0.0));

    let changed = s.turns.iter().map(|t| t.files.len()).sum::<usize>();
    // Web App.tsx: the Review chip shows only once the chat has changed files.
    let review = (changed > 0).then(|| row()
        .key("review-chip")
        .h(28.0)
        .px(9.0)
        .gap(6.0)
        .radius(8.0)
        .center_y()
        .role("button")
        .label(format!("Review, {changed} files"))
        .focusable(true)
        .fill(t.accent.alpha(0.10))
        .border(1.0, t.accent.alpha(0.45))
        .hover(t.accent.alpha(0.18))
        .on_press(|s: &mut State| s.open_review())
        .child(icon("review-glyph", icons::EDIT, 13.0, t.accent))
        .child(text("Review").font(theme::label()).color(t.accent))
        .child(text(format!("{changed}")).font(theme::label()).color(t.accent.alpha(0.8))));
    let tools = crate::header_tools::tools(s);
    // The zero-size stand-in stays in both layouts: without it the growth runtime paces every
    // fold below at its streaming cap (see the single-line row's own note).
    let stand_in = el().key("sidebar-toggle").size(0.0, 0.0).child(el().size(0.0, 0.0));
    if two_line {
        // A phone header is two lines, as the web's: the title takes the first whole beside
        // the tools, and the crumb and the facts share the second on one baseline, so no word
        // is cut to an ellipsis stub while the second line still has room. The project caps at
        // the web's 12ch there; the slash says nothing once the crumb is under the title.
        let mut line1 = row().key("header-line1").h(28.0).gap(8.0).center_y().child(stand_in);
        let drawer = drawer_button(s, t);
        let expand = expand_button(s, t);
        // The second line starts under the title, where the web's crumb starts (its `.chat-path`
        // sits in the title block, after the drawer button), not under the header's own edge:
        // the stand-in's gap, then each lead button with its gap, is the title's offset.
        let lead = 8.0 + if drawer.is_some() { 40.0 } else { 0.0 } + if expand.is_some() { 40.0 } else { 0.0 } + crate::open_chats_ui::header_button_room(s);
        if let Some(button) = drawer { line1 = line1.child(button); }
        if let Some(button) = expand { line1 = line1.child(button); }
        line1 = line1.children(crate::open_chats_ui::header_button(s));
        let mut line2 = row()
            .key("breadcrumb")
            .h(20.0)
            .pl(lead)
            .gap(7.0)
            .center_y()
            .min_w(0.0)
            // On the second line the project may shrink after all (the web's phone crumb is
            // flex-shrink 1 capped at 12ch): at the narrowest widths it, and the lineage chip,
            // are what give line 2 its room, never the state or harness words.
            .child(breadcrumb_project(s, t, true).max_w(96.0).shrink_by(1.0))
            .children(crate::remote_ui::header_chip(s))
            .child(crate::header_ui::status_row(s, &status));
        if let Some(harness) = harness { line2 = line2.child(harness); }
        return col()
            .key("chat-header")
            .w_full()
            .px(12.0)
            .pt(6.0)
            .pb(6.0)
            .gap(2.0)
            .child(
                line1
                    .child(text(title).key("header-title").font(theme::header_title()).color(t.text).truncate().min_w(0.0).shrink())
                    .child(el().grow(1.0))
                    .children(review)
                    .child(tools),
            )
            .child(line2.children(sub))
            .child(el().w_full().absolute(0.0, crate::header_ui::TWO_LINE_H - 1.0).h(1.0).fill(t.hairline()));
    }
    let crumb = append_sub(
        row()
            .key("breadcrumb")
            .gap(7.0)
            .center_y()
            .min_w(0.0)
            .shrink()
            // A squeezed chat's title takes the project's room (`header.css`): the sidebar still names it.
            .children((!header_narrow()).then(|| breadcrumb_project(s, t, false)))
            .children((!header_narrow()).then(|| text("/").font(theme::header_project()).color(t.faint())))
            // The title ellipsizes: `min_w(0)` + `shrink` (the composer's truncating texts'
            // pattern) let the crumb shrink it, so a long title cannot push the header tools
            // past the header's right edge, over another header button, where two buttons would
            // share one press point and either could take it.
            .child(text(title).font(theme::header_title()).color(t.text).truncate().min_w(0.0).shrink())
            .children(crate::remote_ui::header_chip(s))
            .child(crate::header_ui::status_row(s, &status)),
        harness,
        sub,
    );
    let mut head = row()
        .key("chat-header")
        .w_full()
        .h(HEADER_H)
        .px(12.0)
        .gap(8.0)
        .center_y()
        // Under 1100 px the folded sidebar has no rail: the header keeps the one way back. The
        // zero-size stand-in stays: without it the growth runtime paces every fold below at its
        // streaming cap (measured in folds_settle_on_the_webs_clock) — a node identity parity
        // quirk upstream, worked around here until it is fixed there.
        .child(el().key("sidebar-toggle").size(0.0, 0.0).child(el().size(0.0, 0.0)));
    if let Some(button) = drawer_button(s, t) { head = head.child(button); }
    if let Some(button) = expand_button(s, t) { head = head.child(button); }
    head.children(crate::open_chats_ui::header_button(s)).child(crumb)
        .child(el().grow(1.0))
        .children(review)
        .child(tools)
        .child(el().w_full().absolute(0.0, HEADER_H - 1.0).h(1.0).fill(t.hairline()))
}

/// Under this the chat column cannot hold the title, the status, the Review chip and four tool icons: the icons fold into
/// the More menu (`menus_ui`), the way the web's header collapses its own row.
pub(crate) const HEADER_NARROW: f32 = 640.0;

/// The same for a chat squeezed by the splits beside it, where the header's own width decides (the web's
/// `@container chathead (width < 480px)`): it keeps its one line, so it can go narrower than a phone's window.
const HEADER_SQUEEZED: f32 = 480.0;

/// Whether the header folds its project tools into the More menu: a phone's window, or a chat with little room left.
pub(crate) fn header_narrow() -> bool {
    window_width() <= HEADER_NARROW || rune::memo::layout_with("chat-header", |rect| rect[2]).is_some_and(|width| width > 0.0 && width < HEADER_SQUEEZED)
}

/// Only a chat long enough for the rail earns one: the web client's own threshold.
const RAIL_MIN_PROMPTS: usize = 3;

/// The web hides the turn rail under 1100 px (`responsive.css`): a narrow window reads its chapters card
/// instead, so the chat column keeps its width. The first frame has no width and draws wide.
const RAIL_HIDE_W: f32 = 1100.0;

/// Whether the turn rail fits the window: the desk's gutter, not a phone's.
fn rail_fits() -> bool {
    rune::memo::layout_with("root", |rect| rect[2]).is_none_or(|width| width >= RAIL_HIDE_W)
}

/// One prompt's rail entry: the first line worth naming it, its markdown marks stripped because
/// the label is drawn as plain text (`chapters.ts`'s `chapterLabel`).
pub(crate) fn rail_label(prompt: &str) -> String {
    let mut lines = prompt.lines().map(str::trim).filter(|line| !line.is_empty());
    let first = lines.find(|line| !line.starts_with('>')).or_else(|| lines.next()).unwrap_or("");
    let mut flat = String::with_capacity(first.len());
    let mut rest = first;
    loop {
        let next = rest.find("**").or_else(|| rest.find("__")).or_else(|| rest.find('`'));
        let Some(at) = next else { break };
        flat.push_str(&rest[..at]);
        let skip = if rest[at..].starts_with('`') { 1 } else { 2 };
        rest = &rest[at + skip..];
    }
    flat.push_str(rest);
    let collapsed = flat.split_whitespace().collect::<Vec<_>>().join(" ");
    let label = if collapsed.is_empty() { "Untitled request".to_string() } else { collapsed };
    if label.chars().count() > 80 {
        format!("{}\u{2026}", label.chars().take(79).collect::<String>())
    } else {
        label
    }
}

fn turn_rail_height(s: &State, height: f32) -> f32 {
    (s.turns.len() as f32 * 16.0 - 4.0).max(12.0).min(height * 0.7)
}

/// The turn rail: a thin column of ticks for a long chat, one per prompt, the viewport's current one lit.
fn turn_rail(s: &State, height: f32) -> El {
    // The web rail is the chat column's right gutter, centred vertically with 4 px gaps
    // (`conversation.css`: absolute, right 8px, top 50%, translateY(-50%), gap 4px, max-height 70%).
    // `.rail-mark` is a 26 px column ending at the tick's right edge; the marks stack on 12 px
    // rows with a 4 px gap. The column is a bounded viewport of its own so a long chat's marks stay
    // inside the frame; the web scrolls the same overflow. Only the marks in that viewport are built.
    let latest = crate::transcript_nav::active_id(s);
    col().key("turn-rail").w(26.0).h(height).items_start().justify_center().pr(4.0).scroll(rune::ScrollSpec { stick_bottom: false })
        .child(col().key("turn-rail-marks").w(26.0).gap(4.0).growth(rune::GrowthSpec::default()).virtual_rows(s.turns.len(), 12.0,
            |_: &State, at| format!("rail-{at}").into(),
            move |s: &State, at| s.turns.get(at).map_or_else(el, |turn| crate::transcript_nav::tick(s, at, turn, latest.as_deref() == Some(turn.id.as_str()))))
            .virtual_rows_version(0))
}

/// The three things the start screen offers, as the web client words them (`start-screen.ts`).
/// The awui harness has its own three; every other agent shares these.
const START_EXAMPLES: [&str; 3] = [
    "Explain this project's structure",
    "Review the last change and list risks",
    "Find a bug and write a failing test",
];

/// What the main pane shows while a chat has said nothing: the question, and three things to try.
/// Pressing one fills the composer; nothing starts until the person sends it.
fn start_screen(s: &State) -> El {
    let t = &s.theme;
    let name = s.start.harnesses.iter().find(|h| h.id == s.start.harness).map(|h| h.display_name.clone()).unwrap_or_else(|| harness_label(s).to_string());
    let heading = if s.base.is_some() && name == "Awui" {
        "Ask anything".to_string()
    } else {
        format!("What should {name} work on?")
    };
    let col = col()
        .key("start-screen")
        .w_full()
        .max_w(chat_col(s))
        .grow(1.0)
        .px(20.0)
        .gap(14.0)
        .items_center()
        .justify_center()
        .child(
            // The web's `.hero-title` is 40 px/600, tracked tight; the demo's window is 1280 pt
            // wide with a 960 column, so it takes a smaller size and still wraps to one line.
            text(heading)
                .key("start-heading")
                .font(TextStyle::new(30.0, 600.0).lh(38.0))
                .color(t.text)
                .wrap(),
        );
    // The web's `.hero-examples` is a wrapping row (flex-wrap, centred, 10 px gap), each chip
    // 42 px tall with `--r-md` corners, not a stack.
    let mut examples = row().key("start-examples").w_full().gap(10.0).items_center().justify_center().flex_wrap();
    for (at, example) in START_EXAMPLES.iter().enumerate() {
        let text_src = (*example).to_string();
        let pressed = text_src.clone();
        examples = examples.child(
            el()
                .key(format!("start-example-{at}"))
                .h(42.0)
                .px(14.0)
                .radius(12.0)
                .center_y()
                .fill(t.surface)
                .border(1.0, t.hairline())
                .role("button")
                .label(text_src.as_str())
                .focusable(true)
                .hover(t.hover())
                .on_press(move |s: &mut State| {
                    s.draft = TextEdit::new(pressed.as_str());
                    s.draft.focused = true;
                })
                .child(text(text_src.as_str()).font(theme::label()).color(t.text_2)),
        );
    }
    col.child(examples)
}

fn transcript(s: &State, reserve: f32) -> El {
    if !s.turns.is_empty() {
        return real_transcript(s, reserve);
    }
    let mut turns = col().key("turns").w_full().max_w(chat_col(s)).gap(appearance_ui::turn_gap(s)).growth(GrowthSpec::default());
    for (i, m) in s.messages.iter().enumerate() {
        let streaming = s.player.target() == Some(m.id) && !m.user;
        turns = turns.child(message(s, i, m, streaming));
    }
    if s.flown {
        turns = turns.child(queued_bubble(s));
    }
    // An empty tail row as tall as the dock that floats over the transcript, so `stick_bottom` lands the last line clear of it.
    turns = turns.child(el().key("transcript-tail").w_full().h(reserve + 8.0));

    if s.messages.is_empty() && s.turns.is_empty() && s.opening.is_none() {
        // An accepted turn can arrive without the older demo-message projection. Its real rows must not share the stage with a start placeholder.
        return col().w_full().grow(1.0).min_h(0.0).items_center().child(start_screen(s));
    }
    let old_prompts: Vec<String> = s.messages.iter().filter(|m| m.user).map(user_text).collect();
    let rail = old_prompts.len() >= RAIL_MIN_PROMPTS && rail_fits();

    let scroll = col()
        .key("transcript")
        .w_full()
        .max_w(chat_col(s))
        .grow(1.0)
        .min_h(0.0)
        .px(CHAT_GUTTER)
        // While the find bar floats over the top, the transcript keeps its clearance at the top so the first row
        // does not open under the card (the web's 40 px thread inset holds its find bar).
        .pt(if s.find.open { crate::find_ui::CLEARANCE } else { 24.0 })
        .items_center()
        .scroll(ScrollSpec::stick_bottom())
        .on_scroll_offset(viewport_scroll(s))
        .child(turns);

    transcript_column(s, scroll, rail)
}

/// Emit a scroll position with its emitting session's native ID, not a borrowed `State`.
fn viewport_scroll(s: &State) -> impl Fn(rune::ScrollPos) + 'static {
    let native = s.session.as_ref().map(crate::tab_state::canonical);
    move |pos| {
        crate::note_viewport_native(native.as_deref());
        SCROLL_AT_MS.with(|at| at.set(millis_now()));
        crate::TRANSCRIPT_OFFSET_Y.with(|offset| offset.set(pos.offset[1]));
        crate::FROM_END.with(|end| end.set((pos.max[1] - pos.offset[1]).max(0.0)));
    }
}

/// The chat drawn from the view model (`chat_ui`), in the same scroller and with the same rail.
fn real_transcript(s: &State, _reserve: f32) -> El {
    let scroll = col()
        .key("transcript")
        .w_full()
        .max_w(chat_col(s))
        .grow(1.0)
        .min_h(0.0)
        .px(CHAT_GUTTER)
        .pt(if s.find.open { crate::find_ui::CLEARANCE } else { 24.0 })
        // The dock clearance lives in the virtual list's tail row (transcript_rows::element):
        // padding here would not extend the list's scrollable height, and the last line
        // would still stay under the composer.
        .items_center()
        .scroll(ScrollSpec::stick_bottom())
        .on_scroll_offset(viewport_scroll(s))
        .on_scroll_tail_gap(0.0, |s: &mut State, off| s.off_tail = off)
        .child(turns_face(s));
    transcript_column(s, scroll, s.turns.len() >= RAIL_MIN_PROMPTS && rail_fits())
}

fn transcript_column(s: &State, scroll: El, rail: bool) -> El {
    // Reserve the same desktop scrollbar gutter as the web, even before there is overflow.
    let mut column = col().key("transcript-column").w_full().grow(1.0).min_w(0.0).min_h(0.0)
        .pr(if narrow() { 0.0 } else { CHAT_SCROLL_GUTTER }).items_center().child(scroll);
    // A rail floats in the gutter; adding a chapter must not shove either chat edge sideways.
    if rail && let Some([_, _, w, h]) = rune::memo::layout_with("transcript-column", |rect| rect) {
        let height = turn_rail_height(s, h);
        column = column.child(turn_rail(s, height).absolute((w - 28.0).max(0.0), (h - height) / 2.0));
    }
    column
}

/// The chosen session's arriving turns fade in on the curves every surface shares (the web's
/// whole-surface swap is its view transition; this is the native one), wrapped and keyed per chat
/// so a swap replays the entrance instead of reusing the old column. The scroller keeps its
/// `transcript` key, so find hits, reveals and jump-to-latest keep their scope. The runtime's
/// motion gate shortens the fade under Reduce Motion.
///
/// The live chat's list is Rune's index-built lazy rows (`transcript_rows::element`): layout
/// builds only the rows in the mounted window, so a 2 000-turn chat never constructs its whole
/// tree per frame. The demo transcript keeps the eager column (`ui.rs::transcript`).
/// The whole-surface swap guard (the web `viewTransition()`'s own): a swapped surface
/// fades in only when nothing visible streams — a running chat's rows must not
/// crossfade while they update — and never on a handheld-width screen, where the
/// keyboard resizes the window mid-swap. Reduced motion is the kit runtime's gate.
fn surface_swap_fade_ok(s: &State) -> bool {
    !s.working && !s.turns.iter().any(|t| t.running) && window_width() > 600.0
}

fn turns_face(s: &State) -> El {
    let key = match &s.session {
        Some(session) => format!("turns-{}", session.chat_id),
        None => "turns".to_string(),
    };
    let mut face = col().key(key).w_full();
    face = if surface_swap_fade_ok(s) {
        face.transition(Transition::opacity()).transition_motion(theme::ENTER, theme::LEAVE)
    } else {
        face.transition(Transition::none())
    };
    face.child(crate::transcript_rows::element(s))
}

fn message(s: &State, i: usize, m: &Message, streaming: bool) -> El {
    let t = &s.theme;
    if m.user {
        let text_src = user_text(m);
        return row()
            .key(format!("msg-{i}"))
            .w_full()
            .justify_end()
            .child(
                col()
                    .max_w(640.0)
                    .px(16.0)
                    .py(10.0)
                    .radius(14.0)
                    .fill(t.bubble())
                    .border(1.0, t.text.alpha(0.21))
                    .child(text(text_src.as_str()).font(appearance_ui::scale_text(theme::body(), s.appearance.text_scale)).color(t.text).wrap())
                    .transition(Transition::offset(0.0, 6.0).combined(Transition::opacity()))
                    .transition_motion(theme::ENTER, theme::LEAVE),
            )
            .transition(Transition::offset(0.0, 6.0).combined(Transition::opacity()))
            .transition_motion(theme::ENTER, theme::LEAVE);
    }

    let mut body = col().key(format!("msg-{i}")).w_full().gap(12.0);
    for (j, part) in m.parts.iter().enumerate() {
        body = match part {
            Part::Markdown(src) => {
                let key = format!("find-turn-{i}");
                let marks = crate::find_ui::Marks { current: crate::find_ui::wash(s, &format!("turn-{i}")) == 2, spot: None, key: &key };
                body.child(markdown_part(s, i, j, src, streaming && j + 1 == m.parts.len(), Some(marks)))
            }
            Part::Diff(lines) => body.child(diff_block(s, lines)),
        };
    }
    col()
        .key(format!("turn-{i}"))
        .w_full()
        .gap(appearance_ui::process_gap(s))
        .child(tool_row(s, i))
        .child(body)
        .transition(Transition::offset(0.0, 6.0).combined(Transition::opacity()))
        .transition_motion(theme::ENTER, theme::LEAVE)
}

fn user_text(m: &Message) -> String {
    match m.parts.first() {
        Some(Part::Markdown(s)) => s.clone(),
        _ => String::new(),
    }
}

/// A message's Markdown drawn block by block: prose through the kit's parser, a fence as a numbered
/// panel and a pipe table as a table. While the answer streams, the line still being typed rides
/// the last prose block's source with the kit's `streaming` parse, so its words fade in through the
/// Markdown reveal instead of popping as plain text; an unfinished block never redraws the ones
/// above it.
///
/// `marks` is find in chat's own mark: the body that holds the occurrence being stepped draws its words in
/// the stronger ink, and every body names its highlights so a step can reach them. The marks ride on the
/// Markdown builder, whose cache keys them, because a rendered document is a cached subtree that find's paint
/// cannot reach from the row.
pub fn markdown_part(s: &State, i: usize, j: usize, src: &str, streaming: bool, marks: Option<crate::find_ui::Marks<'_>>) -> El {
    markdown_part_styled(s, i, j, src, streaming, marks, &crate::appearance_ui::markdown_style(s), crate::appearance_ui::scale_text(theme::body(), s.appearance.text_scale), s.theme.text)
}

/// [`markdown_part`] under a caller's own style (a thought's quieter size and ink, `.thought-body`):
/// the blocks, pacing and find marks are the same, only the dress differs.
pub fn markdown_part_styled(s: &State, i: usize, j: usize, src: &str, streaming: bool, marks: Option<crate::find_ui::Marks<'_>>, style: &rune_kit::MarkdownStyle, tail_font: rune::TextStyle, tail_color: rune::Color) -> El {
    let (blocks, tail) = feed::blocks(src, streaming);
    let last_block = blocks.len().saturating_sub(1);
    let mut body = col().w_full().gap(10.0);
    // A long answer lays out only the blocks near the view (t3code-rune's markdown view does the same). Not only while it
    // streams: the switch back at the end would lay every block out again and lose a reader's place.
    if let Some(marks) = marks.filter(|_| blocks.len() >= 8) {
        // Named, so that find can go to a block that is not laid out yet.
        body = body.key(format!("{}-blocks", marks.key)).growth(rune::GrowthSpec { spring: rune::Spring::NONE, edge: rune::growth::edge::NO_MASK }).virtualize(300.0);
    }
    // While it streams only the last block changes, so the ones above are kept as built. What they draw besides their
    // own words is what the row's own memo is versioned by (`transcript_rows::row_version`).
    let around = marks.filter(|_| streaming).map(|marks| {
        let rows = s.transcript_rows();
        (marks.key, rows.find, rows.code_actions, rows.images_version, rows.keys_version, s.appearance.text_scale.to_bits())
    });
    for (k, block) in blocks.iter().enumerate() {
        let draw = || match block {
            Block::Prose(source) => {
                // The block carrying the streaming tail parses as a stream: unfinished markers
                // and spans draw as what they are about to become and the tail's words fade in
                // one by one (the kit's reveal, queued across the part's blocks). Settled
                // blocks above parse whole; their keys never change, so their reveal state and
                // cache survive each chunk.
                let last = streaming && k == last_block;
                let mut page = crate::markdown_ui::configure(
                    Markdown::new(source.as_str())
                        .streaming(last)
                        .selectable(true)
                        .reveal(if streaming { 0.18 } else { 0.0 }),
                );
                if let Some(marks) = marks.and_then(|marks| crate::find_ui::markdown(s, source, marks, k)) { page = page.highlights(marks); }
                page.render(style).key(block_key(block, i, j, k))
            }
            Block::Code { lang, lines } => {
                let scope = marks.map_or_else(|| format!("md-{i}-{j}"), |marks| marks.key.to_string());
                // The web's `MermaidDiagram` waits for the answer item's own streaming flag; keep
                // the turn's run flag too so an answer still under a running turn stays quiet.
                let answer_streaming = marks
                    .and_then(|marks| marks.key.strip_prefix("find-ans-"))
                    .and_then(|id| s.turns.iter().find(|turn| turn.id == id))
                    .is_some_and(|turn| turn.answer_streaming);
                code_panel(s, block_key(block, i, j, k), lang, lines, streaming || answer_streaming, &scope)
            }
            Block::Table { head, rows } => table_block(s, block_key(block, i, j, k), head, rows),
        };
        // A mermaid panel follows its own render's state, which no version here carries.
        let still = !matches!(block, Block::Code { lang, .. } if awui_view::code_blocks::is_mermaid_fence(Some(lang)));
        body = body.child(match around {
            Some(around) if still && k < last_block => rune::memo(block_key(block, i, j, k), (around, block), draw),
            _ => draw(),
        });
    }
    if !tail.is_empty() {
        body = body.child(
            text(tail.as_str())
                .key(format!("tail-{i}-{j}"))
                .font(tail_font)
                .color(tail_color)
                .wrap(),
        );
    }
    body
}

/// A block's key: its kind and its place, so it is the same element from its first word to long after the stream.
pub(crate) fn block_key(block: &Block, i: usize, j: usize, k: usize) -> String {
    let kind = match block { Block::Prose(_) => "md", Block::Code { .. } => "code", Block::Table { .. } => "table" };
    format!("{kind}-{i}-{j}-{k}")
}

/// A fenced block as awui draws it (`CodeBlock.tsx`): a rounded panel with its language header,
/// syntax colours and a line-number gutter once settled and small enough, wrapped or scrolled
/// sideways by the device's one `codeWrap` choice. An unwrapped long line scrolls; it never
/// truncates.
fn code_panel(s: &State, key: String, lang: &str, lines: &[String], streaming: bool, scope: &str) -> El {
    if awui_view::code_blocks::is_mermaid_fence(Some(lang)) {
        return crate::code_ui_actions::mermaid_panel(s, key, lines, scope, streaming);
    }
    let t = &s.theme;
    let code = lines.join("\n");
    let wrap = crate::code_ui_actions::wrap(s);
    let rows = code_rows(s, &key, lang, lines, streaming, wrap, true, appearance_ui::scale_text(theme::mono(), s.appearance.text_scale));
    let body = if wrap {
        rows
    } else {
        el().key(format!("code-scroll-{key}")).w_full().min_w(0.0).scroll_x().child(rows)
    };
    let panel = if crate::code_ui_actions::is_bare(lang, &code) {
        // A bare block has no header band: its Wrap and Copy actions float in a rounded capsule over
        // its top-right corner, matching `.code-block.is-bare` (`conversation.css`).
        el()
            .key(key.clone())
            .w_full()
            .radius(10.0)
            .clip_rounded(10.0)
            .fill(t.code_bg())
            .border(1.0, t.hairline())
            .child(body)
            .child(crate::code_ui_actions::bare_actions(s, &key, &code))
    } else {
        col()
            .key(key.clone())
            .w_full()
            .radius(10.0)
            .clip_rounded(10.0)
            .fill(t.code_bg())
            .border(1.0, t.hairline())
            .child(crate::code_ui_actions::panel_header(s, &key, lang, lines.len(), &code))
            .child(hairline(t))
            .child(body)
    };
    if let Some(result) = crate::code_ui_actions::run_result(s, &key) {
        return col().key(format!("code-block-{key}")).w_full().gap(6.0).child(panel).child(result);
    }
    panel
}

/// A block's lines: its colours and, where `numbers` are wanted, its gutter once settled, wrapped or as long as they are.
pub(crate) fn code_rows(s: &State, key: &str, lang: &str, lines: &[String], streaming: bool, wrap: bool, numbers: bool, font: TextStyle) -> El {
    let t = &s.theme;
    let code = lines.join("\n");
    // The web colours and numbers only a settled block under both bounds; while streaming or on a
    // huge block it stays plain text, with no gutter.
    let rich = !streaming && awui_view::code_blocks::rich_block(&code);
    let lang_id = awui_view::code_blocks::highlight_language(Some(lang));
    let tokens = rich.then(|| awui_view::highlight::highlight_lines(&code, lang_id));
    let line_h = font.line_height;
    let numbered = numbers && rich && lines.len() >= awui_view::code_blocks::NUMBERED_FROM;
    let gutter = if numbered {
        let digits = awui_view::code_blocks::gutter_digits(lines.len());
        rune::text::measure("0", &[], font, None).0 * digits as f32
    } else { 0.0 };
    let mut rows = col().key(format!("code-lines-{key}"));
    if wrap { rows = rows.w_full(); }
    for (n, line) in lines.iter().enumerate() {
        let line_tokens = tokens.as_ref().and_then(|all| all.get(n)).map(Vec::as_slice);
        let content = code_line_el(t, line, line_tokens, font);
        let mut row = row().key(format!("code-line-{n}")).min_h(line_h);
        row = if wrap { row.w_full().items_start() } else { row.center_y() };
        if numbered {
            row = row.gap(14.0).child(
                text(format!("{}", n + 1)).key(format!("code-no-{n}")).font(font).color(t.faint()).w(gutter).align(Align::End),
            );
        }
        row = row.child(if wrap { content.grow(1.0).min_w(0.0).wrap_anywhere() } else { content.nowrap() });
        rows = rows.child(row);
    }
    rows.px(14.0).py(12.0)
}

/// One code line: the web's token colours when the block is rich, otherwise plain text. Spaces
/// stay in the tokens exactly as the highlighter scanned them.
pub(crate) fn code_line_el(t: &Theme, line: &str, tokens: Option<&[awui_view::highlight::Token]>, font: TextStyle) -> El {
    let Some(tokens) = tokens.filter(|tokens| !tokens.is_empty()) else {
        return text(line.to_string()).font(font).color(t.text).selectable(true).selection_color(t.selection);
    };
    let mut content = String::with_capacity(line.len());
    let mut spans: Vec<Span> = Vec::new();
    for token in tokens {
        let start = content.len();
        content.push_str(&token.text);
        let end = content.len();
        if token.kind == awui_view::highlight::TokenKind::Plain || start == end {
            continue;
        }
        let mut span = Span::new(start, end).color(syntax_ink(t, token.kind));
        if token.kind == awui_view::highlight::TokenKind::Comment {
            span = span.italic();
        }
        if token.kind == awui_view::highlight::TokenKind::Heading {
            span = span.weight(700.0);
        }
        spans.push(span);
    }
    if spans.is_empty() {
        return text(content).font(font).color(t.text).selectable(true).selection_color(t.selection);
    }
    El::rich_shared(content, std::rc::Rc::from(spans)).font(font).color(t.text).selectable(true).selection_color(t.selection)
}

/// The web's `.tk-*` token inks (`src/web/styles/file-viewer.css`), mixed from awui's tokens.
pub(crate) fn syntax_ink(t: &Theme, kind: awui_view::highlight::TokenKind) -> Color {
    use awui_view::highlight::TokenKind::*;
    match kind {
        Plain => t.text,
        Comment => t.muted,
        String => theme::srgb_mix(t.ok, t.text, 0.15),
        Number | Literal => theme::srgb_mix(t.orange, t.text, 0.15),
        Keyword => theme::srgb_mix(t.thinking, t.text, 0.12),
        Type => theme::srgb_mix(t.info, t.text, 0.15),
        Key => theme::srgb_mix(t.link, t.text, 0.15),
        Heading => t.accent,
    }
}

/// Measure a table cell's visible single-line width, stripping link URLs and accounting for inline
/// code's mono font and chip padding so short spans like `` `0.02 ms` `` do not wrap unnecessarily.
fn table_cell_width(src: &str, cell_font: TextStyle, mono_font: TextStyle) -> f32 {
    let mut width = 0.0_f32;
    let mut buf = String::with_capacity(src.len());
    let mut in_code = false;
    let flush = |buf: &mut String, width: &mut f32, font: TextStyle, extra: f32| {
        if !buf.is_empty() {
            *width += rune::text::measure(buf, &[], font, None).0 + extra;
            buf.clear();
        }
    };
    let bytes = src.as_bytes();
    let mut i = 0;
    while i < src.len() {
        if !in_code && bytes[i] == b'[' {
            if let Some(close) = src[i + 1..].find("](") {
                let label_end = i + 1 + close;
                if let Some(paren_end) = src[label_end + 2..].find(')') {
                    buf.push_str(&src[i + 1..label_end]);
                    i = label_end + 2 + paren_end + 1;
                    continue;
                }
            }
        }
        if bytes[i] == b'`' {
            if in_code {
                flush(&mut buf, &mut width, mono_font, 12.0);
            } else {
                flush(&mut buf, &mut width, cell_font, 0.0);
            }
            in_code = !in_code;
            i += 1;
            continue;
        }
        let ch = src[i..].chars().next().unwrap_or(' ');
        if !in_code && ch == '*' {
            i += ch.len_utf8();
            continue;
        }
        if !in_code && ch == '~' && bytes.get(i + 1) == Some(&b'~') {
            i += 2;
            continue;
        }
        buf.push(ch);
        i += ch.len_utf8();
    }
    flush(&mut buf, &mut width, if in_code { mono_font } else { cell_font }, 0.0);
    width
}

/// A pipe table matching `.md-table` / `.md table` (`conversation.css`): no outer rounded card
/// border, tinted uppercase label header over a 2 px strong rule, inline Markdown in cells, zebra
/// striping on alternate body rows, row hover, hairline rules between rows only (none after the
/// last), and horizontal scrolling whenever columns exceed the available width.
fn table_block(s: &State, key: String, head: &[String], rows: &[Vec<String>]) -> El {
    let t = &s.theme;
    let scale = s.appearance.text_scale;
    let col_count = head.len().max(rows.iter().map(Vec::len).max().unwrap_or(0)).max(1);
    let head_font = appearance_ui::scale_text(TextStyle::new(11.0, 700.0).lh(17.82).tracking(0.66), scale);
    let cell_font = appearance_ui::scale_text(TextStyle::new(13.0, 400.0).lh(21.06), scale);
    let cell_mono = TextStyle { size: cell_font.size * 0.88, line_height: cell_font.line_height, ..s.chat_kit.ty.mono };
    let cell_style = appearance_ui::markdown_style(s)
        .text(t.text_2)
        .muted(t.muted)
        .link(t.link)
        .link_underline(t.link)
        .body_font(cell_font)
        .paragraph_margin(0.0, 0.0)
        .inline_code_bg(if t.light { t.surface_2 } else { t.code_bg() })
        .inline_code_text(t.text)
        .inline_code_font(0.88, 400.0)
        .inline_code_pad(4.5)
        .shortcut_keycaps(false)
        .selection(t.selection);

    let mut widths: Vec<f32> = vec![64.0; col_count];
    for c in 0..col_count {
        let h_text = head.get(c).map(|v| v.to_uppercase()).unwrap_or_default();
        let h_w = table_cell_width(&h_text, head_font, cell_mono) + 22.0;
        let mut w = h_w.max(64.0);
        for r in rows {
            if let Some(cell) = r.get(c) {
                let cw = table_cell_width(cell, cell_font, cell_mono) + 24.0;
                w = w.max(cw);
            }
        }
        widths[c] = w.min(340.0);
    }
    let avail = rune::memo::layout_with("turns", |r| r[2]).unwrap_or_else(|| (chat_col(s) - 40.0).max(120.0));
    let natural_total: f32 = widths.iter().sum();
    let overflow = natural_total > avail + 0.5;
    let total_w = if overflow {
        natural_total
    } else {
        avail
    };
    let size_col = |el: El, c: usize| -> El {
        if overflow {
            el.w(widths[c])
        } else {
            el.grow(widths[c]).min_w(0.0)
        }
    };

    let mut header = row().key("table-head").w_full().min_h(32.0).fill(t.code_bg());
    for c in 0..col_count {
        let cell = head.get(c).map(String::as_str).unwrap_or("");
        header = header.child(
            size_col(row().px(10.0).py(7.0).center_y(), c).child(
                text(cell.to_uppercase())
                    .font(head_font)
                    .color(t.muted)
                    .wrap(),
            ),
        );
    }
    let mut table = col()
        .key(if overflow { format!("{key}-inner") } else { key.clone() })
        .w(if overflow { total_w } else { avail })
        .child(header)
        .child(el().w_full().h(2.0).fill(t.hairline_strong()));
    if !overflow {
        table = table.w_full();
    }
    for (n, cells) in rows.iter().enumerate() {
        let mut line = row().key(format!("table-row-{n}")).w_full().min_h(32.0).hover(t.hover());
        if n % 2 == 1 {
            line = line.fill(t.surface_2);
        }
        for c in 0..col_count {
            let cell = cells.get(c).map(String::as_str).unwrap_or("");
            let content = if cell.trim().is_empty() {
                el()
            } else {
                crate::markdown_ui::configure(Markdown::new(cell).selectable(true))
                    .render(&cell_style)
                    .key(format!("cell-{n}-{c}"))
            };
            line = line.child(size_col(row().px(10.0).py(7.0).center_y(), c).child(content));
        }
        table = table.child(line);
        if n + 1 < rows.len() {
            table = table.child(hairline(t));
        }
    }
    if overflow {
        el().key(format!("{key}-scroll")).w_full().min_w(0.0).scroll_x().child(table)
    } else {
        table
    }
}

/// The transcript's tool row: one collapsed line per run ("Worked for 2s · Used 9 tools") whose
/// body unfolds on awui's spring.
fn tool_row(s: &State, i: usize) -> El {
    let t = &s.theme;
    let open = s.tool_open;
    let head = row()
        .w_full()
        .h((40.0 * s.appearance.text_scale).round())

        .px(10.0)
        .gap(8.0)
        .center_y()
        .role("button")
        .label("Worked for 2s, used 9 tools")
        .expanded(open)
        .focusable(true)
        .on_press(|s: &mut State| s.tool_open = !s.tool_open)
        .child(
            el()
                .key("tool-chevron")
                .size(12.0, 12.0)
                .rotate(if open { 90f32.to_radians() } else { 0.0 })
                .rotate_motion(theme::FOLD_TURN)
                .child(icon("tool-chevron-glyph", icons::CHEVRON_RIGHT, 12.0, t.faint())),
        )
        .child(icon("tool-glyph", icons::TOOL, 13.0, t.muted))
        .child(text("Worked for 2s").font(theme::small()).color(t.text_2))
        .child(text("· Used 9 tools").font(theme::small()).color(t.muted))
        .child(el().grow(1.0))
        .child(icon("tool-more", icons::MORE, 13.0, t.faint()));

    let mut card = col()
        .key(format!("tool-row-{i}"))
        .w_full()
        .radius(if matches!(crate::appearance_ui::tool_style(s), awui_client::ToolStyle::Cards) { 10.0 } else { 0.0 })
        .clip_rounded(if matches!(crate::appearance_ui::tool_style(s), awui_client::ToolStyle::Cards) { 10.0 } else { 0.0 })
        .fill(if matches!(crate::appearance_ui::tool_style(s), awui_client::ToolStyle::Cards) { t.card() } else { Color::TRANSPARENT })
        .border(1.0, if matches!(crate::appearance_ui::tool_style(s), awui_client::ToolStyle::Cards) { t.hairline() } else { Color::TRANSPARENT })
        .child(head);
    if open {
        let body = col()
            .key("tool-body")
            .w_full()
            .px(if matches!(crate::appearance_ui::tool_style(s), awui_client::ToolStyle::Zen) { 13.0 } else { 10.0 })
            .pb(10.0)
            .gap(6.0)
            .transition(Transition::opacity())
            .transition_motion(theme::SPRING_ANIM, theme::LEAVE)
            .child(tool_line(s, "grep", "styles/composer.css · 3 matches", "done"))
            .child(tool_line(s, "thought", "the gate reads two booleans and a timer", "2.4 s"))
            .child(tool_line(s, "edit", "styles/composer.css +7 −2", "done"))
            .child(diff_block(s, &feed::demo_diff()));
        card = card.child(body);
    }
    card
}

/// One tool call inside the collapsed row: a small mono kind chip and what it did.
fn tool_line(s: &State, kind: &'static str, what: &'static str, status: &'static str) -> El {
    let t = &s.theme;
    let tone = match kind {
        "thought" => t.thinking,
        "grep" => t.info,
        _ => t.accent,
    };
    let status_color = if status == "done" { t.ok } else { t.muted };
    row()
        .w_full()
        .h(26.0)
        .gap(8.0)
        .center_y()
        .child(
            row()
                .h(18.0)
                .px(6.0)
                .radius(5.0)
                .center_y()
                .fill(tone.alpha(0.14))
                .child(text(kind).font(theme::mono_small()).color(tone)),
        )
        .child(text(what).font(theme::small()).color(t.text_2).truncate())
        .child(el().grow(1.0))
        .child(text(status).font(theme::label()).color(status_color))
}

/// The transcript's small diff block: one mono line per row, tinted by kind.
fn diff_block(s: &State, lines: &[DiffLine]) -> El {
    let t = &s.theme;
    let mut block = col().key("diff").w_full().radius(8.0).clip_rounded(8.0).fill(t.code_bg()).py(4.0);
    for (i, line) in lines.iter().enumerate() {
        let (bg, fg) = match line.kind {
            DiffKind::Add => (t.ok.alpha(0.12), t.ok),
            DiffKind::Remove => (t.danger.alpha(0.12), t.danger),
            DiffKind::Hunk => (Color::TRANSPARENT, t.info),
            DiffKind::Context => (Color::TRANSPARENT, t.text_2),
        };
        let gutter = match line.kind {
            DiffKind::Add => "+",
            DiffKind::Remove => "−",
            DiffKind::Context => " ",
            DiffKind::Hunk => "@",
        };
        block = block.child(
            row()
                .key(format!("diff-{i}"))
                .w_full()
                .px(10.0)
                .py(1.0)
                .gap(8.0)
                .fill(bg)
                .child(text(gutter).font(theme::mono_small()).color(fg))
                .child(text(line.text).font(theme::mono()).color(fg).truncate()),
        );
    }
    block
}

fn queued_bubble(s: &State) -> El {
    let t = &s.theme;
    row()
        .key("queue-strip")
        .w_full()
        .justify_end()
        .child(
            el()
                .key("queue-bubble")
                .matched("queue-pill")
                .matched_motion(theme::SPRING_ANIM)
                .px(14.0)
                .py(9.0)
                .radius(14.0)
                .fill(t.accent.alpha(0.16))
                .border(1.0, t.accent.alpha(0.4))
                .child(text("queued: the blur keeps flickering").font(theme::body()).color(t.accent)),
        )
}

// ---------------------------------------------------------------- composer

pub(crate) fn send(s: &mut State, tx: &mut rune::Tx) {
    let draft = s.draft.text.trim().to_string();
    if awui_view::chat_actions::side_command(&draft).is_some() {
        let images = crate::composer_send::outgoing(&s.composer.images).iter().map(|image| serde_json::json!(image)).collect();
        let input = awui_view::chat_actions::ActionInput { text: draft.clone(), images, attachments: crate::composer_send::attachments_of(&s.composer.pastes), side: false, on_side_opened: true, ..Default::default() };
        match awui_view::chat_actions::action_for_send(&input) {
            awui_view::chat_actions::ActionOutcome::Side { question: Some(question), .. } => {
                if !s.side_question.busy { crate::side_ui::ask_now(s, &question, awui_view::chat_actions::attachment_fields(&input.images, &input.attachments)); }
            }
            awui_view::chat_actions::ActionOutcome::Side { error: Some(error), .. } => {
                let now = s.now;
                s.toasts.push("side-failed", &error, crate::toasts::Kind::Danger, now);
            }
            awui_view::chat_actions::ActionOutcome::Side { question: None, .. } => {
                s.draft = TextEdit::new("");
                // The latest side chat, or the form when there is none to reopen.
                if s.session.as_ref().is_some_and(|session| session.value["sideChats"].as_array().is_some_and(|sides| !sides.is_empty())) { s.open_latest_side(); } else { crate::side_ui::ask(s, None); }
            }
            _ => {}
        }
        return;
    }
    if draft.is_empty() {
        return;
    }
    // A prompt being sent stops any reading aloud (web App.tsx send).
    crate::voice_ui::stop_reading(s);
    feed::push_capped(&mut s.messages, Message::prompt(&draft));
    s.draft = TextEdit::new("");
    s.draft.focused = true;
    // The user's prompt interrupts the demo's answer where it stopped; the demo resumes after the
    // gap, and its answer lands in its own message, never in this prompt.
    s.player.stream = None;
    s.player.next_turn_at = s.now + feed::TURN_GAP_SECONDS;
    tx.request_poll();
}

// ------------------------------------------------------------- spike panel

/// The spike-only column: every demo-spec control that is not part of awui's own screen, tucked
/// behind F9 and drawn with awui's cards.
fn spike_panel(s: &State) -> El {
    let t = &s.theme;
    let head = row()
        .key("spike-head")
        .w_full()
        .h(30.0)
        .px(12.0)
        .center_y()
        .child(text("Spike").font(theme::heading()).color(t.text))
        .child(el().grow(1.0))
        .child(text("F9").font(theme::label()).color(t.muted));

    let cards = col()
        .key("spike-rows")
        .w_full()
        .gap(12.0)
        .growth(GrowthSpec::default())
        .child(tool_card(s))
        .child(liquid_card(s))
        .child(effort_card(s))
        .child(morph_card(s));

    row()
        .key("spike-panel")
        .w(SPIKE_W)
        .h_full()
        .fill(t.surface)
        .child(el().w(1.0).h_full().fill(t.hairline()))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .h_full()
                .child(head)
                .child(hairline(t))
                .child(
                    col()
                        .w_full()
                        .grow(1.0)
                        .min_h(0.0)
                        .scroll(ScrollSpec { stick_bottom: false })
                        .px(12.0)
                        .py(12.0)
                        .child(cards),
                ),
        )
}

fn card_head(t: &Theme, title: &str, note: &str) -> El {
    row()
        .w_full()
        .justify_between()
        .center_y()
        .child(text(title).font(theme::heading()).color(t.text))
        .child(text(note).font(theme::label()).color(t.muted))
}

fn tool_card(s: &State) -> El {
    let t = &s.theme;
    let chevron = el()
        .key("card-chevron")
        .size(12.0, 12.0)
        .rotate(if s.card_open { 90f32.to_radians() } else { 0.0 })
        .rotate_motion(theme::FOLD_TURN)
        .child(icon("card-chevron-glyph", icons::CHEVRON_RIGHT, 12.0, t.text_2));
    let header = row()
        .key("card-header")
        .w_full()
        .px(12.0)
        .py(10.0)
        .gap(9.0)
        .center_y()
        .role("button")
        .label("Tool call: edit styles/composer.css")
        .expanded(s.card_open)
        .focusable(true)
        .on_press(|s: &mut State| s.card_open = !s.card_open)
        .child(chevron)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(text("Edit styles/composer.css").font(theme::row_title()).color(t.text).truncate())
                .child(text("edit · 2 files · 0.8 s").font(theme::label()).color(t.muted)),
        )
        .child(text("done").font(theme::label()).color(t.ok));

    let mut card = col()
        .key("card")
        .w_full()
        .radius(10.0)
        .clip_rounded(10.0)
        .fill(t.card())
        .border(1.0, t.hairline())
        .child(header);
    if s.card_open {
        let body = col()
            .key("card-body")
            .w_full()
            .gap(10.0)
            .px(12.0)
            .pb(12.0)
            .transition(Transition::opacity())
            .transition_motion(theme::SPRING_ANIM, theme::LEAVE)
            .child(diff_block(s, &feed::demo_diff()))
            .child(
                text("The gate reads two booleans and a 600 ms timer. Blur under a moving transcript is the costliest thing on the page.")
                    .font(theme::small())
                    .color(t.text_2)
                    .wrap(),
            );
        card = card.child(body);
    }
    card
}

/// The liquid progress bar: a spring fill, a meniscus at its wet edge and a ring that swells.
/// Settings → Appearance → Motion = Simple bars drops the meniscus but keeps the fill and its number
/// (the web's `data-fluid-effects` rule: the decoration is off, the fill stays).
fn liquid_card(s: &State) -> El {
    let t = &s.theme;
    let pct = (s.progress * 100.0).round();
    let mut fill = el()
        .key("bar-fill")
        .h_full()
        .w_frac(s.progress.clamp(0.0, 1.0))
        .radius(6.0)
        .fill(t.accent)
        .motion(theme::SPRING)
        .width_leads();
    if crate::appearance_ui::liquid(s) {
        fill = fill.child(
            el()
                .key("bar-meniscus")
                .absolute(-0.0, -2.0)
                .w(3.0)
                .h(16.0)
                .radius(2.0)
                .fill(t.info.alpha(0.8)),
        );
    }
    let track = el()
        .key("bar-track")
        .w_full()
        .h(12.0)
        .radius(6.0)
        .clip_rounded(6.0)
        .fill(t.surface_2)
        .child(fill);
    let ring = ring_view(s, 54.0, s.context);
    row()
        .key("liquid-card")
        .w_full()
        .radius(10.0)
        .padding(12.0)
        .gap(14.0)
        .fill(t.card())
        .border(1.0, t.hairline())
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(10.0)
                .child(
                    col()
                        .gap(4.0)
                        .child(text("Liquid progress").font(theme::heading()).color(t.text))
                        .child(text(format!("{pct:.0}% · --filled spring, loop 2.4 s")).font(theme::label()).color(t.muted)),
                )
                .child(track)
                .child(
                    row()
                        .w_full()
                        .gap(8.0)
                        .justify_between()
                        .child(text("context").font(theme::label()).color(t.muted))
                        .child(text(format!("{:.0}% of 200k", s.context * 100.0)).font(theme::label()).color(t.text_2)),
                ),
        )
        .child(ring)
}

/// A context ring: an arc drawn as one stroked path, the share in the middle.
fn ring_view(s: &State, size: f32, share: f32) -> El {
    let t = &s.theme;
    let r = size / 2.0 - 4.0;
    let c = size / 2.0;
    let a = share.clamp(0.0, 1.0) * std::f32::consts::TAU;
    let (sx, sy) = (c + r * a.cos(), c + r * a.sin());
    let large = if share > 0.5 { 1 } else { 0 };
    let track = Path::from_svg(&format!(
        "M{c} {}a{r} {r} 0 1 1 0 {}a{r} {r} 0 1 1 0 -{}Z",
        2.0 * r,
        2.0 * r,
        2.0 * r
    ));
    let arc = Path::from_svg(&format!("M{c} {}A{r} {r} 0 {large} 1 {sx:.2} {sy:.2}", c - r));
    el()
        .key("context-ring")
        .size(size, size)
        .child(el().shape(Shape::new().stroke_path(&track, 5.0, LineCap::Round, t.surface_2)))
        .child(el().shape(Shape::new().stroke_path(&arc, 5.0, LineCap::Round, t.info)))
        .child(
            el()
                .absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .center()
                .child(text(format!("{:.0}%", share * 100.0)).font(theme::body_medium()).color(t.text)),
        )
}

/// The effort slider's track: the web's 280 px popover less its 12 px sides (`.effort-pop`). The stops sit from
/// the track's half height in (`--inset`), so the bead at either end stays inside the pill (`EFFORT_STOPS`).
pub(crate) const TRACK_W: f32 = 256.0;

/// The slider with its words, as the web's `EffortSlider` draws it: "Effort" quiet and the level bold on one
/// 14 px line, "Faster" and "Smarter" over the two ends, then the track. Every host (the composer's popover, the
/// start picker's footer, the spike card) draws this one body, so they cannot drift apart.
pub(crate) fn effort_body(s: &State, stop: usize, count: usize, width: f32, title: &str, apply: fn(&mut State, usize)) -> El {
    let t = &s.theme;
    col()
        .key("effort-body")
        .w(width)
        .child(
            row()
                .key("effort-head")
                .w_full()
                .center_y()
                .gap(10.0)
                .child(text("Effort").font(TextStyle::new(14.0, 400.0).lh(20.0)).color(t.muted))
                .child(el().grow(1.0))
                .child(s.effort_motion(text(title.to_string()).font(TextStyle::new(14.0, 600.0).lh(20.0)).color(t.text))),
        )
        .child(
            // `.effort-ends`: 14 px above, 6 px over the track, in the muted 13 px of the web.
            row()
                .key("effort-ends")
                .w_full()
                .pt(14.0)
                .pb(6.0)
                .child(text("Faster").font(TextStyle::new(13.0, 400.0).lh(16.0)).color(t.muted))
                .child(el().grow(1.0))
                .child(text("Smarter").font(TextStyle::new(13.0, 400.0).lh(16.0)).color(t.muted)),
        )
        .child(effort_track(s, stop, count, width, apply))
}

/// The effort slider: the ported liquid engine, one stop per level, drag or click to move. The pill, its wash and its
/// dots are clipped to the track's rounded ends; the neck and the bead are not, so the bead's shadow and hairline
/// are whole at either end (the web's `.effort-liquid` and `.effort-thumb` sit outside the wash's clip too).
pub(crate) fn effort_track(s: &State, stop: usize, count: usize, width: f32, apply: fn(&mut State, usize)) -> El {
    let t = &s.theme;
    let cy = 15.0;
    let xs = crate::effort_stops(count, width);
    let last = xs.len() - 1;
    let stop = stop.min(last);
    let liquid_style = crate::appearance_ui::liquid(s);
    let g = effort::geometry(&s.effort, &xs, width, cy);
    // `--effort-thumb-fill`: white on a light page, white with a touch of the thinking hue on a dark one.
    let bead_fill = if t.raise_mix > 0.0 { theme::srgb_mix(Color::WHITE, t.thinking, 0.14) } else { Color::WHITE };
    let hairline = Color::BLACK.alpha(0.16);

    let mut stops = el().key("effort-stops").absolute(0.0, 0.0).w(width).h(30.0);
    for (i, at) in xs.iter().enumerate() {
        // Liquid lights a dot as the wet front reaches it; Simple bars marks the chosen stop and
        // everything under it, the same read without the animation (web's `.effort-stop.has-passed`).
        let wet = if liquid_style { g.wet.get(i).copied().unwrap_or(false) } else { i <= stop };
        stops = stops.child(el().key(format!("effort-stop-{i}")).absolute(at - 2.5, cy - 2.5).size(5.0, 5.0).radius(2.5).fill(if wet { t.thinking } else { t.muted }));
    }

    // The wash deepens toward the strong end, .22 to .42 of the thinking hue across the track; its rim is drawn
    // at no opacity on the web, so it is not drawn here.
    let wash = rune::ShapeGradient::linear([0.0, 0.0], [width, 0.0], [(0.0, t.thinking.alpha(0.22)), (1.0, t.thinking.alpha(0.42))]);
    let mut liquid = el()
        .key("effort-liquid")
        .absolute(0.0, 0.0)
        .w(width)
        .h(30.0)
        .clip_rounded(15.0)
        .child(el().key("effort-pill").absolute(0.0, 0.0).w(width).h(30.0).radius(15.0).fill(t.surface_2));
    if liquid_style {
        liquid = liquid.child(el().key("effort-wash").absolute(0.0, 0.0).w(width).h(30.0).shape(Shape::new().fill_path_gradient(&Path::from_svg(&g.wash_body), wash)));
    } else {
        // Simple bars: a plain fill up to the bead, no wash, no meniscus, no neck (the web's
        // `data-fluid-effects`-off track keeps its pill, its lit stops and its bead alone).
        let fill_w = s.effort.thumb.x.max(15.0);
        liquid = liquid.child(el().key("effort-fill").absolute(0.0, 0.0).w(fill_w).h(30.0).radius(15.0).fill(t.thinking.alpha(0.30)));
    }
    liquid = liquid.child(stops);

    let (bw, bh) = (20.0 * g.sx, 24.0 * g.sy);
    let radius = 10.0 * g.sx.min(g.sy);
    // `.effort-thumb::after`: a quiet specular across the bead's upper left, at the web's .6 opacity.
    let gloss = rune::ShapeGradient::linear_angle(108f32.to_radians(), [(0.0, Color::WHITE.alpha(0.36)), (0.38, Color::WHITE.alpha(0.072)), (0.54, Color::WHITE.alpha(0.0))]);
    let bead = el()
        .key("effort-bead")
        .absolute(s.effort.thumb.x - bw / 2.0, cy - bh / 2.0)
        .size(bw, bh)
        .radius(radius)
        .fill(bead_fill)
        .border(0.75, hairline)
        .shadow(1.0, 3.0, Color::BLACK.alpha(0.32))
        .child(el().absolute(0.0, 0.0).size(bw, bh).shape(Shape::new().rounded_rect_gradient([0.0, 0.0, bw, bh], radius, gloss)));

    let mut hit = el()
        .key("effort-hit")
        .w(width)
        .h(30.0)
        .role("slider")
        .label("Effort")
        .focusable(true)
        .range_value(stop as f64, 0.0, last as f64)
        .range_step(1.0f64)
        .on_drag(move |s: &mut State, d: &mut Drag, _: &mut rune::Tx| {
            // The bead's centre never leaves the stops' span, as the web clamps it between the insets.
            let xs = crate::effort_stops(count, width);
            let x = d.x.clamp(xs[0], xs[last]);
            let target_stop = nearest_stop(x, &xs);
            match d.phase {
                Phase::Down => {
                    s.effort_dragging = true;
                    s.effort.from = stop;
                }
                Phase::Up => {
                    s.effort_dragging = false;
                    s.effort.from = target_stop;
                    s.effort.target = xs[target_stop];
                    s.effort.armed = true;
                    apply(s, target_stop);
                    return;
                }
                Phase::Move => {}
            }
            s.effort.target = x;
            // While the pointer holds the bead, the bead follows the pointer directly.
            s.effort.thumb.x = x;
            s.effort.thumb.v = 0.0;
        })
        .on_key(move |s: &mut State, key: &rune::KeyEvent, _: &mut rune::Tx| {
            let step = match key.key {
                rune::Key::Left => -1i32,
                rune::Key::Right => 1,
                _ => return false,
            };
            let next = (stop as i32 + step).clamp(0, last as i32) as usize;
            if next != stop {
                s.effort.from = stop;
                s.effort.target = crate::effort_stop_x(count, width, next);
                s.effort.armed = true;
                apply(s, next);
            }
            true
        })
        .child(liquid);
    if liquid_style && !g.neck.is_empty() {
        // `.effort-neck`: the bead's own fill, its hairline stroked under it (`paint-order: stroke`).
        let neck = Path::from_svg(&g.neck);
        hit = hit.child(
            el().key("effort-neck").absolute(0.0, 0.0).w(width).h(30.0).shape(Shape::new().stroke_path(&neck, 1.5, LineCap::Round, hairline).fill_path(&neck, bead_fill)),
        );
    }
    hit.child(bead)
}

fn effort_card(s: &State) -> El {
    let t = &s.theme;
    col()
        .key("effort-card")
        .w_full()
        .radius(10.0)
        .padding(12.0)
        .fill(t.card())
        .border(1.0, t.hairline())
        .child(effort_body(s, s.effort_last_stop, level_count(&s.levels), TRACK_W, &awui_view::model_label::level_title(&s.effort_label()), State::set_effort_stop))
}

/// How many stops a level list gets: one per level, the five stand-in words for a harness that lists none.
pub(crate) fn level_count(levels: &[String]) -> usize {
    if levels.is_empty() { EFFORT_LABELS.len() } else { levels.len().max(2) }
}

/// The level a slider stop names: the list's own level at that place, the stand-in word when it lists none.
pub(crate) fn level_at(stop: usize, levels: &[String]) -> String {
    if levels.is_empty() { return EFFORT_LABELS[stop.min(EFFORT_LABELS.len() - 1)].to_string(); }
    levels[stop.min(levels.len() - 1)].clone()
}

/// The stop a level sits on, for opening a slider on an existing choice; the middle one for a level the list
/// does not name.
pub(crate) fn stop_for_level(level: Option<&str>, levels: &[String]) -> usize {
    level.and_then(|level| levels.iter().position(|own| own == level)).unwrap_or(level_count(levels) / 2)
}

fn nearest_stop(x: f32, xs: &[f32]) -> usize {
    let mut best = (f32::MAX, 0);
    for (i, stop) in xs.iter().enumerate() {
        let d = (x - stop).abs();
        if d < best.0 {
            best = (d, i);
        }
    }
    best.1
}

/// Three approval cards; Approve or Deny takes one out and the rest glide up.
pub(crate) fn approvals_card(s: &State) -> El {
    let t = &s.theme;
    let mut card = col()
        .key("approvals")
        .w_full()
        .max_w(chat_col(s))
        .radius(10.0)
        .padding(12.0)
        .gap(8.0)
        .fill(t.card())
        .border(1.0, t.hairline())
        .child(card_head(t, "Needs you", &format!("{} left", s.approvals.len())));
    if s.approvals.is_empty() {
        card = card
            .child(text("All clear.").font(theme::small()).color(t.text_2).wrap())
            .child(
                Button::new("Reset the stack")
                    .variant(ButtonVariant::Outline)
                    .control_size(ControlSize::Small)
                    .on_press(|s: &mut State| {
                        s.approvals = crate::demo_approvals();
                    })
                    .build(&s.kit),
            );
        return card;
    }
    for a in &s.approvals {
        card = card.child(approval_row(s, a));
    }
    card
}

/// Approve or deny one of the demo's requests: it just leaves. A server's requests are answered from the request card,
/// through the chat's session.
fn answer(s: &mut State, id: u32, _approve: bool) {
    s.approvals.retain(|x| x.id != id);
}

fn approval_row(s: &State, a: &Approval) -> El {
    let t = &s.theme;
    let id = a.id;
    row()
        .key(format!("approval-{id}"))
        .w_full()
        .gap(8.0)
        .px(10.0)
        .py(8.0)
        .radius(8.0)
        .center_y()
        .fill(t.surface)
        .border(1.0, t.hairline())
        .items_start()
        .transition(Transition::offset(0.0, -8.0).combined(Transition::opacity()))
        .transition_motion(theme::SPRING_ANIM, theme::LEAVE)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(3.0)
                .child(text(a.title.as_str()).font(theme::row_title()).color(t.text).truncate())
                .child(text(a.detail.as_str()).font(theme::label()).color(t.muted).truncate()),
        )
        .child(crate::ripple::on(
            Button::new("Deny")
                .variant(ButtonVariant::Ghost)
                .control_size(ControlSize::Small)
                .on_press(move |s: &mut State| answer(s, id, false))
                .build(&s.kit)
                .key("approval-deny"),
            "approval-deny",
            8.0,
            t.text,
            0.12,
        ))
        .child(crate::ripple::on(
            Button::new("Approve")
                .variant(ButtonVariant::Contrast)
                .control_size(ControlSize::Small)
                .on_press(move |s: &mut State| answer(s, id, true))
                .build(&s.kit)
                .key("approval-approve"),
            "approval-approve",
            8.0,
            t.inverse_fg,
            0.20,
        ))
}

/// The morph demo: the queued pill in the composer has already flown to the transcript.
fn morph_card(s: &State) -> El {
    let t = &s.theme;
    col()
        .key("morph-card")
        .w_full()
        .radius(10.0)
        .padding(12.0)
        .gap(8.0)
        .fill(t.card())
        .border(1.0, t.hairline())
        .child(card_head(t, "Shared element", if s.flown { "flew" } else { "in the composer" }))
        .child(
            text(if s.flown {
                "The queued pill is in the transcript. Press Reset to fly it back (matched geometry, no crossfade)."
            } else {
                "Press the queued pill in the composer: it flies into the transcript and resizes."
            })
            .font(theme::small())
            .color(t.text_2)
            .wrap()
            .max_lines(4),
        )
        .child(
            row().gap(8.0).child(
                Button::new(if s.flown { "Reset the flight" } else { "Fly it" })
                    .variant(ButtonVariant::Outline)
                    .control_size(ControlSize::Small)
                    .on_press(|s: &mut State| s.flown = !s.flown)
                    .build(&s.kit),
            ),
        )
}

// ------------------------------------------------------------------- overlay

fn overlay(s: &State, cx: &mut rune::Cx<State>) -> El {
    let t = &s.theme;
    let (w, h) = cx.window_size();
    let stats = &s.performance;
    let frame = &stats.frames;
    let right = w - if s.spike_open { SPIKE_W } else { 0.0 }
        - if s.ctx_open && !narrow() { crate::context_ui::PANEL_W } else { 0.0 };
    let inset = 12.0;
    let width = (right - 2.0 * inset).clamp(0.0, 376.0);
    let scale = s.scale_hint;
    let pair = |[p50, p95]: [f64; 2]| format!("{p50:.2} / {p95:.2} ms");
    let figure = |value: Option<f64>, unit| value.map_or_else(|| "n/a".into(), |n| format!("{n:.1}{unit}"));
    let refresh = frame.refresh_hz.map_or_else(|| "n/a".into(), |hz| format!("{hz:.0} Hz"));
    let frame_times = if frame.frames > 0 {
        format!("{:.1} / {:.1} / {:.1} / {:.1} ms", frame.p50_ms, frame.p95_ms, frame.p99_ms, frame.max_ms)
    } else {
        "n/a".into()
    };
    let lines = [
        ("Frames drawn/s · display", format!("{:.1} · {refresh}", frame.drawn_per_second)),
        ("Frame time p50/95/99/max", frame_times),
        ("Input to frame p50 / p95", frame.input_ms.map_or_else(|| "n/a".into(), pair)),
        ("Missed refreshes", frame.missed.to_string()),
        ("Process CPU", figure(stats.cpu, "%")),
        ("Process RSS", figure(stats.rss_mib, " MiB")),
        ("Chat SSE events/s", format!("{:.1}", stats.sse_per_second)),
        ("SSE reconnect attempts", stats.reconnects.to_string()),
        ("Fold p50 / p95", pair(frame.fold_ms)),
        ("View build p50 / p95", pair(frame.view_ms)),
        ("Idle redraws/s", figure(stats.idle_per_second, "")),
        ("Viewport · scale", format!("{:.0}×{:.0} px · {scale:.2}×", w * scale, h * scale)),
    ];

    let mut header = row().key("performance-header").w_full().center_y().justify_between().gap(12.0)
        .child(text(crate::performance::LABEL).font(theme::body_medium_13()).color(t.text).min_w(0.0).truncate());
    if width >= 230.0 {
        if let Some(sparkline) = frame_sparkline(frame, t) {
            header = header.child(sparkline);
        }
    }
    let mut panel = col()
        .key("overlay")
        .role("group").label(crate::performance::LABEL)
        // Below the header and any tab strip, so their controls stay reachable.
        .absolute(right - width - inset, HEADER_H + crate::open_chats_ui::strip_height(s) + inset)
        .w(width)
        .padding(inset)
        .gap(3.0)
        .radius(12.0)
        .fill(t.card())
        .border(1.0, t.hairline())
        .child(header);
    panel = if s.reduced_motion() {
        panel.transition(Transition::none())
    } else {
        panel.transition(Transition::opacity())
            .transition_motion(theme::SPRING_ANIM, theme::LEAVE)
            .transition_opacity_motion(theme::SPRING_ANIM, theme::LEAVE)
    };
    for (label, value) in lines {
        panel = panel.child(row().key(label).w_full().center_y().justify_between().gap(12.0)
            .child(text(label).font(theme::small()).color(t.text_2).min_w(0.0).truncate())
            .child(text(value).key("value").font(theme::mono_small()).color(t.text).min_w(0.0).truncate()));
    }
    panel
}

fn frame_sparkline(frame: &crate::frames::Snapshot, t: &Theme) -> Option<El> {
    let times = &frame.frames_ms;
    if times.len() < 2 { return None; }
    let buckets = times.chunks(times.len().div_ceil(32));
    let last = (buckets.len() - 1) as f64;
    let width = 70.0;
    let height = 18.0;
    let budget = frame.refresh_hz.map_or(1000.0 / 60.0, |hz| 1000.0 / hz);
    let top = frame.max_ms.max(budget * 1.5);
    let mut path = String::new();
    for (i, bucket) in buckets.enumerate() {
        use std::fmt::Write as _;
        // Keep spikes visible when many frames share one pixel-wide sample.
        let peak = bucket.iter().copied().fold(0.0, f64::max);
        let x = 1.0 + (width - 2.0) * i as f64 / last;
        let y = height - 1.0 - (height - 2.0) * peak / top;
        let command = if i == 0 { 'M' } else { 'L' };
        let _ = write!(path, "{command}{x:.2} {y:.2}");
    }
    let path = Path::from_svg(&path);
    let shape = Shape::new().view_box(width as f32, height as f32).stroke_path(&path, 1.4, LineCap::Round, t.accent);
    Some(el().key("performance-sparkline").role("img").label("Frame times over two seconds")
        .size(width as f32, height as f32).shape(shape))
}

#[cfg(test)]
mod rail_tests {
    use super::rail_label;

    #[test]
    fn a_label_strips_markdown_marks_and_collapses_space() {
        assert_eq!(rail_label("**Fix** the `loop`  now"), "Fix the loop now");
        assert_eq!(rail_label("__bold__ and _plain_"), "bold and _plain_");
    }

    #[test]
    fn a_label_skips_a_quoted_first_line_and_names_what_is_left() {
        assert_eq!(rail_label("> quoted only"), "Untitled request");
        assert_eq!(rail_label("> quoted\nReal request"), "Real request");
    }

    #[test]
    fn a_label_is_cut_at_eighty_characters_with_an_ellipsis() {
        let long = "x".repeat(120);
        let label = rail_label(&long);
        assert_eq!(label.chars().count(), 80, "79 characters and the ellipsis");
        assert!(label.ends_with('\u{2026}'));
        // A blank prompt still reads as a request rather than as an empty rail entry.
        assert_eq!(rail_label("   \n\n"), "Untitled request");
    }
}
