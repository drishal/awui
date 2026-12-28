//! Tab-strip presentation and actions over the retained-session owner in `tab_state.rs`.
//! Only small `Tab` records move for pin/order/history; readers are never cloned or duplicated.
use std::sync::Arc;

use awui_view::tab_order::{TabDrag, TabRect};

use rune::{Anim, Align, Color, Drag, El, KeyEvent, Phase, ScrollSpec, Side, Transition, col, el, row, text};

use crate::{State, theme, ui};
use crate::ui::{icon, icons};

#[derive(Default)]
pub(crate) struct Controls {
    keyboard_jump: std::cell::Cell<bool>,
    pub action: Option<String>,
    pub overflow: bool,
    /// A pointer drag in progress on the tab at `drag.from` (shared `TabDrag` geometry), and the tab
    /// keys in the order it began: a reorder from elsewhere makes the drag stale and it is dropped.
    pub drag: Option<TabDrag>,
    pub drag_keys: Vec<String>,
    /// The tab under the pointer, for the unread dot's swap with its ✕ (hover reveals the close).
    /// Whether focus is inside the tab, which is the web's :focus-within close condition.
    pub focus_tab: Option<usize>,
    pub hover_tab: Option<usize>,
    /// When the last lifted drag ended (app clock): a press landing within 100 ms of it is that
    /// release's trailing click, not a fresh one, and activates nothing (see the drag's Up).
    pub drag_ended_at: Option<f64>,
}

/// The tab chords the web answers anywhere (`shortcuts.ts`): Ctrl+[ / Ctrl+] step between the
/// shown chats (stopping at either end), Ctrl+W closes the shown tab (a native window gets the
/// key a browser keeps), and Alt+Shift+T reopens the last closed tab. Shared by the global key
/// handler and the composer's: a focused editor takes its command chords before the global
/// handler runs, and the web's capture listener answers from the composer too.
pub(crate) fn global_tab_chord(s: &mut State, key: &KeyEvent) -> bool {
    if !key.mods.alt && !key.mods.shift && key.is_command('[') {
        s.step_tab(-1);
        return true;
    }
    if !key.mods.alt && !key.mods.shift && key.is_command(']') {
        s.step_tab(1);
        return true;
    }
    if !key.mods.alt && !key.mods.shift && key.is_command('w') && !s.tabs.is_empty() {
        let at = s.active_tab;
        s.close_tab(at);
        return true;
    }
    if key.mods.alt && key.mods.shift && !key.mods.ctrl && !key.mods.cmd
        && (key.is_command('t') || matches!(&key.key, rune::Key::Text(t) if t.eq_ignore_ascii_case("t")))
        && s.tab_lifecycle.has_closed_tab() {
        s.reopen_closed_tab();
        return true;
    }
    false
}

impl State {
    /// Whether a tab step from the shown tab lands inside the strip (the palette Back/Forward rows' moment).
    pub(crate) fn has_tab_step(&self, step: i32) -> bool {
        let target = self.tab_lifecycle.active_index() as i32 + step;
        target >= 0 && (target as usize) < self.tab_lifecycle.state.tabs.len()
    }

    /// Show the tab `step` places from the shown one, when there is one (Ctrl+[ / Ctrl+], the web's
    /// visit step): tabs are stepped in strip order here, stopping at either end.
    pub(crate) fn step_tab(&mut self, step: i32) {
        let target = self.tab_lifecycle.active_index() as i32 + step;
        if target >= 0 && (target as usize) < self.tab_lifecycle.state.tabs.len() {
            let index = target as usize;
            self.activate_tab(index);
        }
    }

    fn activate_tab_from_key(&mut self, index: usize) {
        let jump = self.active_tab.abs_diff(index) > 1;
        self.activate_tab(index);
        self.tab_controls.keyboard_jump.set(jump);
    }

    pub(crate) fn activate_tab(&mut self, index: usize) {
        if index >= self.tab_lifecycle.state.tabs.len() { return; }
        self.cancel_splash();
        self.tab_controls.keyboard_jump.set(false);
        self.tab_controls.action = None;
        self.tab_controls.overflow = false;
        self.tab_lifecycle.clear_unread(index);
        let room = self.tab_lifecycle.state.tabs.get(index).and_then(|tab| tab.room_id.clone());
        if self.room_ui.view && room.is_none() {
            self.room_stream = None;
            self.room_ui.view = false;
            self.team.active_room = None;
            self.room_ui.state = None;
            self.draft.focused = true;
        }
        if let Some(room) = room {
            crate::room_ui::open(self, &room);
            return;
        }
        if self.is_draft_tab(index) {
            self.capture_tab_session();
            self.tab_lifecycle.select_index(index);
            self.show_start_surface();
            self.sync_tab_projection();
            self.tab_lifecycle.save(&mut self.prefs);
            return;
        }
        let Some(tab) = self.tab_lifecycle.state.tabs.get(index).cloned() else { return };
        let Some(native) = tab.session_id.clone() else { return };
        let from = self.shown_tab();
        self.capture_tab_session();
        if let Some(session) = self.tab_lifecycle.select(&native) {
            self.session = Some(session);
            self.restore_tab_mementos(&native);
            self.apply_session();
            self.reopen_file();
            self.tab_lifecycle.save(&mut self.prefs);
            self.sync_tab_projection();
            return;
        }
        // A tab restored at startup has no reader yet: open its row directly. `open_row` would see the
        // tab and redirect back here, and that loop overflowed the stack on the first click.
        if let Some(row) = self.tab_rows.get(index).copied().filter(|row| *row < self.rows.len()) {
            self.open_row_direct(row);
            // The press has already moved the strip here: a failed open goes back to the tab it left.
            if self.session.is_none() { self.open_from = Some((from, false)); }
            return;
        }
        self.open_saved_tab(&tab, from, false);
    }

    /// Open a tab that has no reader and no sidebar row, on a worker as a row's open is.
    fn open_saved_tab(&mut self, tab: &awui_view::tabs::Tab, from: Option<String>, reopened: bool) {
        let Some(base) = self.base.clone() else { return };
        self.open_from = Some((from, reopened));
        self.sync_tab_projection();
        match crate::tab_state::NativeOpen::of(tab, &self.sessions.sessions) {
            Ok(open) => self.open_off_thread(&tab.title, &tab.harness_id, &tab.workspace_path, tab.session_id.clone().unwrap_or_default(), move || open.open(&base)),
            Err(error) => self.finish_row_open("", Err(error)),
        }
    }

    /// Reinsert the last closed tab at once, then resume its session at its real workspace.
    pub(crate) fn reopen_closed_tab(&mut self) { self.reopen_tab(None); }

    /// Bring back a closed tab: the newest, or the one a notice names. A draft comes back with its words.
    pub(crate) fn reopen_tab(&mut self, key: Option<&str>) {
        self.tab_controls.action = None;
        self.tab_controls.overflow = false;
        if self.base.is_none() || !key.map_or_else(|| self.tab_lifecycle.has_closed_tab(), |key| self.tab_lifecycle.is_closed(key)) { return; }
        self.cancel_splash();
        let from = self.shown_tab();
        self.capture_tab_session();
        let Some((at, words)) = self.tab_lifecycle.reopen_tab(key) else { return };
        let Some(tab) = self.tab_lifecycle.state.tabs.get(at).cloned() else { return };
        self.room_stream = None;
        self.room_ui.view = false;
        if awui_view::open_chats::is_draft(&tab) {
            self.prefs.set_tab_draft(&tab.key, Some(&words));
            self.sync_tab_projection();
            self.load_draft_tab();
            self.show_start_surface();
            self.tab_lifecycle.save(&mut self.prefs);
            return;
        }
        if tab.session_id.as_deref().is_some_and(|native| self.tab_lifecycle.reader(native).is_some()) {
            self.foreground_current_tab();
            return;
        }
        self.open_saved_tab(&tab, from, true);
    }

    /// The key of the tab on screen, to go back to when another will not open.
    pub(crate) fn shown_tab(&self) -> Option<String> { self.tab_lifecycle.state.tabs.get(self.tab_lifecycle.active_index()).map(|tab| tab.key.clone()) }
}

pub fn strip(s: &State) -> El {
    if s.tab_lifecycle.state.tabs.is_empty() { return col().key("tab-strip-empty"); }
    // Selection marks retained tab identity, so only a cached session is any state's visible selected row.
    let t = &s.theme;
    let tabs = &s.tab_lifecycle.state.tabs;
    let available = rune::memo::layout_with("tab-strip-wrap", |r| r[2]).unwrap_or(0.0);
    let desired: Vec<f32> = tabs.iter().map(|tab| if tab.pinned == Some(true) { 104.0 } else { 220.0 }).collect();
    let separators = tabs.len().saturating_sub(1) as f32;
    let required = desired.iter().sum::<f32>() + separators;
    // Closed-session restore remains available on the overflow menu's own last row; that extra
    // history never invents an overflow button when the visible tabs already fit.
    let needs_overflow = available > 0.0 && required > available;
    // Match the web: narrow every tab toward 120 px (never the padding), then scroll the
    // strip horizontally. The overflow chevron is the second way to reach every tab; the
    // selected tab follows its scrollport instead of vanishing into a tiny unreadable rune.
    let mut widths = desired.clone();
    if available > 0.0 {
        let extra = widths.iter().sum::<f32>() + separators - (available - 44.0 - if needs_overflow { 28.0 } else { 0.0 }).max(0.0);
        if extra > 0.0 {
            let shrink = (extra / widths.len().max(1) as f32).min(96.0);
            for (index, w) in widths.iter_mut().enumerate() {
                let floor = if tabs[index].pinned == Some(true) { 104.0 } else { 120.0 };
                *w = (*w - shrink).max(floor);
            }
        }
    }
    let visible: Vec<usize> = (0..tabs.len()).collect();
    // Each tab's layout box (no drag offset), read while the view builds: the drag's slot geometry
    // measures these, as the header row's drag does. Unmeasured tabs fall back to their stacked widths.
    let mut fallback_left = 0.0;
    let rects: Arc<[TabRect]> = Arc::from(tabs.iter().enumerate().map(|(index, _tab)| {
        let w = widths[index];
        let rect = rune::memo::layout_with(&format!("tab-{index}"), |r| TabRect { left: r[0] as f64, width: r[2] as f64 }).unwrap_or(TabRect { left: fallback_left as f64, width: w as f64 });
        fallback_left += w + 1.0;
        rect
    }).collect::<Vec<_>>());
    let drag = s.tab_controls.drag.as_ref().filter(|drag| drag.active);
    let mut widgets = Vec::new();
    for (drawn, index) in visible.iter().enumerate() {
        let tab = &tabs[*index];
        if drawn > 0 { widgets.push(el().w(1.0).h(ui::TAB_H).fill(t.hairline())); }
        widgets.push(tab_widget(s, *index, widths[*index], tab, &rects, drag));
    }
    let list = row().key("tab-list").h(ui::TAB_H).fill(t.surface)
        // SlidingIndicator on web: one box under the active tab, never a fresh line under each.
        .children(widgets)
        .child(active_line(s, drag.map_or(s.active_tab, |drag| drag.from), drag, &widths));
    // Keeps the shown tab in view, as the web's effect on [active, tabs.length] does. Its key names all
    // that can push the tab out of the strip (which one it is, how many there are, how wide the strip is),
    // so any of them changing makes a new element, and a new element is laid out once.
    let active = s.active_tab;
    let reveal = el().key(format!("tabs-reveal-{active}-{}-{}", tabs.len(), available.round())).size(0.0, 0.0)
        .on_layout_tx(move |_s: &mut State, _rect: [f32; 4], tx: &mut rune::Tx| tx.scroll_into_view_in("tabs-scroll", format!("tab-{active}")));
    let strip = row().key("tabs").h(ui::TAB_H).w_full()
        .child(reveal)
        // Web `.tab-list { flex: 0 1 auto }`: the scroller hugs its tabs, so New tab follows the last one.
        .child(el().key("tabs-scroll").shrink().min_w(0.0).h(ui::TAB_H).scroll_x().child(list))
        .child(if needs_overflow {
            crate::ui::icon_button_sized("tab-overflow", icons::CHEVRON_DOWN, "Open all tabs", t.muted, t, 28.0, 14.0)
                .size(28.0, 32.0)
                .expanded(s.tab_controls.overflow)
                .on_press(|s: &mut State| {
                    s.tab_controls.overflow = !s.tab_controls.overflow;
                    s.tab_controls.action = None;
                })
        } else { el().key("tabs-fitting") })
        .child(row().key("tab-new").h(ui::TAB_H - 1.0).px(6.0).center_y().child(
            crate::ui::icon_button_sized("tab-new-button", icons::PLUS, "New chat in a new tab", t.muted, t, 32.0, 14.0)
                .on_press(|s: &mut State| s.show_start()),
        ))
        .child(el().key("tabs-rest").grow(1.0));
    col().key("tab-strip-wrap").w_full().child(strip).child(el().w_full().h(1.0).fill(t.hairline()))
}

/// Popovers live at the root so neither the horizontally scrolling tabs nor the sidebar can swallow them.
/// The tab menus' layer. It comes and goes with its menus, so it has no presence of its own: a fade here would
/// multiply into each menu's pop and outlive a menu the web unmounts at once.
pub fn overlays(s: &State) -> Option<El> {
    let mut overlays = Vec::new();
    if let Some(key) = &s.tab_controls.action {
        if let Some(menu) = action_menu(s, key) { overlays.push(menu); }
    }
    if s.tab_controls.overflow { overlays.push(all_tabs_menu(s)); }
    if overlays.is_empty() { None } else { Some(col().key("session-tab-overlays").transition(Transition::none()).children(overlays)) }
}

fn action_menu(s: &State, key: &str) -> Option<El> {
    let index = s.tab_lifecycle.state.tabs.iter().position(|tab| tab.key == key)?;
    let tab = s.tab_lifecycle.state.tabs.get(index)?.clone();
    let pinned = tab.pinned == Some(true);
    let Some((start, end)) = awui_view::tab_order::group_range(&s.tab_lifecycle.state.tabs, index as i64) else { return None };
    let mut menu = col().key("tab-actions-menu").w(220.0).radius(12.0).px(12.0).py(8.0).gap(2.0)
        .fill(s.theme.dock()).border(1.0, s.theme.hairline_strong()).role("menu").label("Tab actions")
        .on_escape(|s: &mut State, _| s.tab_controls.action = None)
;
    menu = menu.child(action(s, index, "tab-pin-action", if pinned { "Unpin tab" } else { "Pin tab" }, Action::Pin, false));
    menu = menu.child(action(s, index, "tab-move-left", "Move tab left", Action::Left, start == index as i64));
    menu = menu.child(action(s, index, "tab-move-right", "Move tab right", Action::Right, end == index as i64));
    if tab.session_id.is_some() && !crate::popout::is_child() { menu = menu.child(action(s, index, "tab-popout", crate::popout::OUT, Action::PopOut, false)); }
    if !pinned { menu = menu.child(action(s, index, "tab-close-action", "Close tab", Action::Close, false)); }
    if s.base.is_some() && s.tab_lifecycle.has_closed_tab() {
        menu = menu.child(menu_item("tab-reopen", "Reopen closed tab", s, false)
            .on_press(|s: &mut State| s.reopen_closed_tab()));
    }
    // A `menu-list row-menu tab-menu`: pop-down on the spring; the web unmounts it at once on close, with no leave.
    Some(crate::menus_ui::anchored(menu, &format!("tab-actions-anchor-{}", tab.key), Side::Bottom, Align::Start, 4.0, false))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action { Pin, Left, Right, PopOut, Close }

fn action(s: &State, index: usize, key: &str, label: &str, action: Action, disabled: bool) -> El {
    menu_item(key, label, s, disabled).on_press(move |s: &mut State| {
        s.tab_controls.action = None;
        if disabled || index >= s.tab_lifecycle.state.tabs.len() { return; }
        let shown = s.tab_lifecycle.state.tabs.get(s.active_tab).map(|tab| tab.key.clone());
        match action {
            Action::Pin => s.tab_lifecycle.pin(index),
            Action::Left => s.tab_lifecycle.moved(index, -1),
            Action::Right => s.tab_lifecycle.moved(index, 1),
            Action::PopOut => crate::popout::out(s, index),
            Action::Close => s.close_tab(index),
        }
        if !matches!(action, Action::Close | Action::PopOut) {
            if let Some(index) = shown.and_then(|key| s.tab_lifecycle.state.tabs.iter().position(|tab| tab.key == key)) {
                s.tab_lifecycle.select_index(index);
            }
        }
        s.sync_tab_projection();
        s.tab_lifecycle.save(&mut s.prefs);
    })
}

fn menu_item(key: &str, label: &str, s: &State, disabled: bool) -> El {
    let r = row().key(key.to_string()).w_full().h(38.0).radius(8.0).px(10.0).gap(8.0).center_y()
        .role("menuitem").label(label.to_string()).focusable(!disabled).disabled(disabled)
        .hover(s.theme.active()).fill(s.theme.card())
        .child(text(label.to_string()).font(theme::small()).color(if disabled { s.theme.muted } else { s.theme.text }));
    crate::ripple::row(r, key, 8.0, s.theme.text, 0.16)
}

fn all_tabs_menu(s: &State) -> El {
    let items = s.tab_lifecycle.state.tabs.iter().enumerate().map(|(index, tab)| {
        let word = state_word(live_mark(s, index, tab), tab.unread == Some(true));
        let current = index == s.active_tab;
        let spoken = format!("Open {}{}", display_title(tab), word.map(|word| format!(", {word}")).unwrap_or_default());
        let key = format!("overflow-tab-{}", tab.key);
        let r = row().key(key.clone()).w_full().h(32.0).radius(8.0).px(10.0).gap(8.0).center_y()
            .role("menuitem").label(spoken).focusable(true)
            .hover(s.theme.hover()).fill(if current { s.theme.hover() } else { Color::TRANSPARENT })
            .on_press(move |s: &mut State, tx: &mut rune::Tx| {
                s.activate_tab(index);
                tx.scroll_into_view_in("tabs-scroll", format!("tab-{index}"));
            })
            .child(text(display_title(tab)).font(rune::TextStyle::new(13.5, 400.0).lh(19.5)).color(s.theme.text).truncate().min_w(0.0).shrink())
            .children(word.map(|word| text(word).font(theme::subline()).color(s.theme.muted)))
            .children(current.then(|| icon("current", icons::CHECK, 13.0, s.theme.accent)));
        crate::ripple::row(r, &key, 8.0, s.theme.text, 0.16)
    }).collect::<Vec<_>>();
    let max_rows = rune::memo::layout_with("root", |rect| (rect[3] * 0.6).min(480.0)).unwrap_or(480.0);
    let mut menu = col().key("tab-overflow-menu").w(if ui::narrow() { (ui::window_width() - 24.0).clamp(260.0, 420.0) } else { 420.0 }).radius(12.0).px(5.0).py(6.0).gap(2.0)
        .fill(s.theme.dock()).border(1.0, s.theme.hairline_strong()).role("menu").label("All tabs")
        .on_escape(|s: &mut State, _| s.tab_controls.overflow = false)
        .child(col().key("tab-overflow-rows").max_h(max_rows).scroll(ScrollSpec { stick_bottom: false }).children(items));
    if s.base.is_some() && s.tab_lifecycle.has_closed_tab() {
        menu = menu.child(menu_item("tabs-reopen", "Reopen closed tab", s, false)
            .on_press(|s: &mut State| s.reopen_closed_tab()));
    }
    // `.menu-list.tab-overflow-menu`: pop-down on the spring, unmounted at once on close (no leave).
    crate::menus_ui::anchored(menu, "tab-overflow", Side::Bottom, Align::End, 4.0, false)
}

/// What a tab's live chat is doing, for its leading mark and the state word its name carries.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum LiveMark { Asking, Working, Idle }

pub(crate) fn live_mark(s: &State, index: usize, tab: &awui_view::tabs::Tab) -> LiveMark {
    fn from_value(value: &serde_json::Value) -> LiveMark {
        if value.get("pending").and_then(serde_json::Value::as_array).is_some_and(|p| !p.is_empty()) {
            LiveMark::Asking
        } else if matches!(value.get("status").and_then(serde_json::Value::as_str), Some("running" | "stopping" | "compacting")) {
            LiveMark::Working
        } else {
            LiveMark::Idle
        }
    }
    if index == s.active_tab {
        if let Some(session) = &s.session { return from_value(&session.value); }
    }
    if let Some(native) = &tab.session_id {
        if let Some(reader) = s.tab_lifecycle.reader(native) && !reader.is_paused() { return from_value(&reader.value); }
    }
    match s.tab_rows.get(index).and_then(|row| s.rows.get(*row)).map(|row| row.state) {
        Some(crate::feed::RowState::Asking) => LiveMark::Asking,
        Some(crate::feed::RowState::Working) => LiveMark::Working,
        _ => LiveMark::Idle,
    }
}

/// The words a tab's dot, ring or unread mark stands for, in its accessible name (`TabStrip`'s `stateWord`).
fn state_word(mark: LiveMark, unread: bool) -> Option<&'static str> {
    match mark {
        LiveMark::Asking => Some("Needs you"),
        LiveMark::Working => Some("Working"),
        LiveMark::Idle if unread => Some("Finished while away"),
        LiveMark::Idle => None,
    }
}

/// A tab's title as plain words (the web's `plainTitle`): a harness-named session's Markdown
/// markers read as noise on a tab. The stored title keeps its characters everywhere else.
pub(crate) fn display_title(tab: &awui_view::tabs::Tab) -> String {
    let plain = awui_view::plain_title::plain_title(&tab.title);
    if plain.is_empty() { tab.title.clone() } else { plain }
}

/// A harness's hue for its tab dot and working ring, from the server's accent token; muted when unknown.
fn harness_ink(s: &State, harness_id: &str) -> Color {
    s.harnesses.iter().find(|h| h.id == harness_id).map_or(s.theme.muted, |h| crate::harness_mark::accent(&s.theme, &h.accent))
}

/// Use the same widths and dividers as the row, even before its first layout.
fn line_geometry(s: &State, index: usize, drag: Option<&TabDrag>, widths: &[f32]) -> (f32, f32, f32) {
    let offset = drag.map_or(0.0, |drag| drag.shift(index) as f32);
    let left = widths.iter().take(index).sum::<f32>() + index as f32 + offset;
    crate::sliding_indicator::place("tab-active-line", left.max(0.0),
        widths.get(index).copied().unwrap_or_default(), s.tab_controls.keyboard_jump.take(), drag.is_some())
}

fn active_line(s: &State, index: usize, drag: Option<&TabDrag>, widths: &[f32]) -> El {
    let (x, width, arrival) = line_geometry(s, index, drag, widths);
    el()
        .key("tab-active-line")
        .frame_motion(Anim::INSTANT)
        .offset_motion(Anim::INSTANT)
        .opacity_motion(Anim::INSTANT)
        .absolute(x, ui::TAB_H - 2.0)
        .offset(0.0, 4.0 * (1.0 - arrival))
        .opacity(0.35 + 0.65 * arrival)
        .w(width)
        .h(2.0)
        .paint_order(3)
        .fill(s.theme.accent)
}

fn tab_widget(s: &State, index: usize, width: f32, tab: &awui_view::tabs::Tab, rects: &Arc<[TabRect]>, drag: Option<&TabDrag>) -> El {
    let t = &s.theme;
    let pinned = tab.pinned == Some(true);
    let room = tab.room_id.is_some();
    let active = s.active_tab == index && (room || s.session.is_some() || s.opening.is_some() || s.is_draft_tab(index));
    let lifted = drag.is_some_and(|d| d.from == index);
    let offset = drag.map_or(0.0, |d| d.shift(index) as f32);
    let mark = live_mark(s, index, tab);
    let unread = tab.unread == Some(true);
    let shown_title = display_title(tab);
    let mut tab_label = shown_title.clone();
    if let Some(word) = state_word(mark, unread) { tab_label.push_str(" · "); tab_label.push_str(word); }
    if pinned { tab_label.push_str(", pinned"); }
    let mut body = row().key(format!("tab-{index}")).w(width).h(ui::TAB_H)
        .pl(12.0).pr(if pinned { 10.0 } else { 33.0 }).gap(7.0).center_y().role("tab")
        .label(tab_label)
        .focusable(true).expanded(active)
        .fill(if lifted { t.card() } else if active { t.bg } else { Color::TRANSPARENT }).hover(t.hover())
        // The lifted tab follows the pointer at once; the tabs it passes step aside on the spring
        // (instant under reduced motion, which the runtime turns every spring into), and the drop
        // lands in place when the class goes with the new order. Tree order never changes mid-drag.
        .offset(offset, 0.0)
        .offset_motion(if lifted { Anim::INSTANT } else { theme::SPRING_CURVE.into() })
        .frame_motion(theme::SPRING_CURVE)
        .motion(theme::SPRING)
        // `tab-in`: a new tab rises 4 px into the strip as it fades in, 0.2 s on `--ease-out`. A closed one goes at
        // once and the strip reflows at once, as the web's (React keeps the other tabs' elements; nothing plays).
        .transition(Transition::asymmetric(Transition::offset(0.0, 4.0).combined(Transition::opacity()), Transition::opacity()))
        .transition_motion(theme::TAB_IN, Anim::INSTANT)
        .transition_opacity_motion(theme::TAB_IN, Anim::INSTANT)
        .on_hover_change(move |s: &mut State, inside: bool, _tx: &mut rune::Tx| {
            s.tab_controls.hover_tab = inside.then_some(index);
        })
        .on_focus_within_change(move |s: &mut State, within: bool, _tx: &mut rune::Tx| {
            s.tab_controls.focus_tab = within.then_some(index);
        })
        .on_secondary_press_local({
            let key = tab.key.clone();
            move |s: &mut State, _point, _tx: &mut rune::Tx| {
                s.tab_controls.action = Some(key.clone());
                s.tab_controls.overflow = false;
            }
        })
        .on_button(move |s: &mut State, button, _tx: &mut rune::Tx| {
            if button == rune::PointerButton::Middle {
                if s.tab_lifecycle.state.tabs.get(index).is_some_and(|tab| tab.pinned != Some(true)) { s.close_tab(index); }
                true
            } else { false }
        })
        .on_key(move |s: &mut State, key: &KeyEvent, tx: &mut rune::Tx| {
            // The web strip's key map (`TabStrip.tsx`'s onKey), on the focused tab: Escape lets go
            // of a drag without dropping it; Alt+Shift+arrows reorder it inside its group with focus
            // staying on it; plain arrows and Home/End only move focus (wrapping); Enter or Space
            // opens it; Delete/Backspace closes it (a pinned tab stays), focus landing where it stood.
            if key.key == rune::Key::Escape && s.tab_controls.drag.is_some() {
                if s.tab_controls.drag.as_ref().is_some_and(|drag| drag.active) {
                    s.tab_controls.drag_ended_at = Some(s.now);
                }
                s.tab_controls.drag = None;
                s.tab_controls.drag_keys.clear();
                tx.instant();
                tx.cancel_pointer();
                return true;
            }
            let len = s.tab_lifecycle.state.tabs.len();
            if len == 0 || index >= len { return false; }
            let last = len - 1;
            if key.mods.alt && key.mods.shift && !key.mods.ctrl && !key.mods.cmd && matches!(key.key, rune::Key::Left | rune::Key::Right) {
                let step = if key.key == rune::Key::Right { 1 } else { -1 };
                let tab_key = s.tab_lifecycle.state.tabs[index].key.clone();
                s.tab_lifecycle.moved(index, step);
                s.sync_tab_projection();
                s.tab_lifecycle.save(&mut s.prefs);
                let at = s.tab_lifecycle.state.tabs.iter().position(|tab| tab.key == tab_key).unwrap_or(index);
                tx.focus(format!("tab-{at}"), true);
                return true;
            }
            match key.key {
                rune::Key::Right => { tx.scroll_into_view(format!("tab-{}", if index == last { 0 } else { index + 1 })); tx.focus(format!("tab-{}", if index == last { 0 } else { index + 1 }), true); true }
                rune::Key::Left => { tx.scroll_into_view(format!("tab-{}", if index == 0 { last } else { index - 1 })); tx.focus(format!("tab-{}", if index == 0 { last } else { index - 1 }), true); true }
                rune::Key::Home => { tx.scroll_into_view("tab-0"); tx.focus("tab-0", true); true }
                rune::Key::End => { tx.scroll_into_view(format!("tab-{last}")); tx.focus(format!("tab-{last}"), true); true }
                rune::Key::Enter => { s.activate_tab_from_key(index); true }
                rune::Key::Text(ref t) if t.as_str() == " " => { s.activate_tab_from_key(index); true }
                rune::Key::Delete | rune::Key::Backspace => {
                    if s.tab_lifecycle.state.tabs[index].pinned == Some(true) { return true; }
                    s.close_tab(index);
                    let len = s.tab_lifecycle.state.tabs.len();
                    if len > 0 { tx.focus(format!("tab-{}", index.min(len - 1)), true); }
                    true
                }
                _ => false,
            }
        });
    if lifted {
        // The lifted face (`.session-tab.is-lifted`): card, floating shadow, 1.02x, above its neighbours.
        body = body.scale(1.02).shadow(6.0, 16.0, t.bg.alpha(0.55)).paint_order(2);
    }
    let mut surface = row().key(format!("tab-drag-{index}")).min_w(0.0).gap(7.0).center_y();
    // One fixed slot for the leading mark, whatever state it shows: the title never moves when a run
    // starts, stops, or asks (the web's `.session-tab-mark`).
    let ink = harness_ink(s, &tab.harness_id);
    let mark_el = if room {
        icon("room-tab-mark", icons::ROOMS, 13.0, if active { t.accent } else { t.muted })
    } else {
        match mark {
            LiveMark::Asking => el().key(format!("tab-asking-{index}")).size(7.0, 7.0).radius(3.5).fill(t.warn),
            LiveMark::Working => {
                let mut ring = el().key(format!("tab-ring-{index}")).size(10.0, 10.0).radius(5.0).border(1.5, ink);
                if !s.reduced { ring = ring.looping(crate::pulse()); }
                ring
            }
            LiveMark::Idle => el().key(format!("tab-dot-{index}")).size(7.0, 7.0).radius(3.5).fill(ink),
        }
    };
    surface = surface.child(el().key(format!("tab-mark-slot-{index}")).size(13.0, 13.0).center().child(mark_el));
    // The text belongs to its measured tab's inner row. Use the tab's insets and tag-gap
    // (the web's calc(13px + var(--tab-close-slot)), exactly one gap), not its intrinsic
    // string length or an unconstrained flex-grow child. `grow` inside the strict-width row
    // lets intrinsic content win instead of allocating the actual remaining space.
    let title_width = (width - 12.0 - if pinned { 10.0 } else { 33.0 } - 13.0 - 7.0).max(0.0);
    surface = surface.child(
        text(shown_title)
            .key(format!("tab-title-{index}"))
            .font(theme::body_medium_13())
            .color(if active || lifted { t.text } else { t.muted })
            .w(title_width)
            .min_w(0.0)
            .truncate(),
    );
    // The drag rides on the tab body itself: a press that lifts is the drag's, a press that does
    // not is the tab's click, activated by the drag's own release below. Activating there, not in a
    // press handler, is what keeps a drag's release from activating the tab that lands under the
    // pointer after the drop (the web swallows that trailing click explicitly). A press on the ✕
    // or the actions chevron (pressable children) keeps its own press and never starts a drag.
    {
        let start_rects = rects.clone();
        let drag_keys: Vec<String> = s.tab_lifecycle.state.tabs.iter().map(|tab| tab.key.clone()).collect();
        let from = index;
        body = body.on_drag(move |s: &mut State, d: &mut Drag, tx: &mut rune::Tx| match d.phase {
            Phase::Down => {
                if !s.reduced_motion() { crate::ripple::start(&format!("tab-{from}"), d, s.now); }
                if let Some(drag) = TabDrag::begin(&start_rects, drag_keys.len(), from) {
                    s.tab_controls.drag = Some(drag);
                    s.tab_controls.drag_keys = drag_keys.clone();
                }
            }
            Phase::Move => {
                if s.tab_controls.drag_keys != drag_keys { return; }
                let Some(drag) = s.tab_controls.drag.as_mut().filter(|drag| drag.from == from) else { return };
                drag.move_to(&s.tab_lifecycle.state.tabs, d.dx as f64);
                tx.animated();
            }
            Phase::Up => {
                crate::ripple::release_key(&format!("tab-{from}"), s.now);
                let stale = s.tab_controls.drag_keys != drag_keys;
                let Some(drag) = s.tab_controls.drag.take().filter(|drag| drag.from == from) else { return };
                s.tab_controls.drag_keys.clear();
                if d.cancelled() || stale || drag.from != from {
                    // A cancelled or stale lift returns its tabs to rest at once, unsaved.
                    if drag.active {
                        s.tab_controls.drag_ended_at = Some(s.now);
                        tx.instant();
                    }
                    return;
                }
                if !drag.active {
                    // A press that never lifted is this tab's click — unless it lands within 100 ms
                    // of a lifted drag's end: that is the release's trailing click (some dispatch
                    // paths deliver it as a fresh press on whatever tab the drop put under the
                    // pointer), and the web swallows it outright. A human's next click is slower.
                    if s.tab_controls.drag_ended_at.is_some_and(|ended| s.now - ended < 0.1) {
                        s.tab_controls.drag_ended_at = None;
                        return;
                    }
                    // A press that never lifted is this tab's click.
                    s.activate_tab(from);
                    return;
                }
                s.tab_controls.drag_ended_at = Some(s.now);
                tx.animated();
                if let Some((from, to)) = drag.finish() {
                    let shown = s.tab_lifecycle.state.tabs.get(s.active_tab).map(|tab| tab.key.clone());
                    s.tab_lifecycle.move_to(from, to);
                    if let Some(at) = shown.and_then(|key| s.tab_lifecycle.state.tabs.iter().position(|tab| tab.key == key)) {
                        s.tab_lifecycle.select_index(at);
                    }
                    s.sync_tab_projection();
                    s.tab_lifecycle.save(&mut s.prefs);
                    tx.focus(format!("tab-{to}"), true);
                }
            }
        });
    body = body.child(surface);
    }
    // Context menus have no visible menu chevron. They open on secondary release or Shift+F10;
    // both retain their explicit keyboard reorder rows and the matching inverse operations.
    body = body.child(el().key(format!("tab-actions-anchor-{}", tab.key)).size(0.0, ui::TAB_H));
    if pinned { return crate::ripple::tab(body, &format!("tab-{index}"), t.text, 0.16); }
    // A finished-while-away dot takes the ✕'s own place until hover. The 20 px close box stays
    // reserved in every state, and an invisible close does not accept a press.
            let shown_close = active || s.tab_controls.hover_tab == Some(index) || s.tab_controls.focus_tab == Some(index);
    if unread && s.tab_controls.hover_tab != Some(index) && s.tab_controls.focus_tab != Some(index) {
        body = body.child(el().key(format!("tab-unread-{index}")).size(20.0, 20.0).center().role("img").label("Finished while away")
            .child(el().size(6.0, 6.0).radius(3.0).fill(t.accent)));
    } else {
        let name = format!("Close {}", tab.title);
        let key = format!("tab-close-{index}");
        let mut close = el().key(key.clone())
            .center().role("button").label(name.clone()).focusable(false).tab_always(shown_close)
            .size(20.0, 20.0).radius(8.0)
            .hover(t.hover())
            .child(el().key("glyph").size(20.0,20.0).center().opacity(if shown_close {1.0} else {0.0}).transition(Transition::none()).child(icon("path", icons::X, 12.0, t.muted)));
        // Even while invisible, a hover-capable wrapper must remain owned by this button, not
        // let the parent's drag take the press. Read the state when the handler actually runs:
        // by then a real pointer has made its parent hover active, hidden hit targets excluded.
        close = close.on_press(move |s: &mut State| {
            if s.active_tab == index || s.tab_controls.hover_tab == Some(index) || s.tab_controls.focus_tab == Some(index) {
                s.close_tab(index);
            }
        });
        close = crate::ripple::surface(close, &key, 8.0, t.text, 0.14, theme::PILL_PRESS);
        body = body.child(close);
    }
    // Only `active_line` draws the accent line; a per-tab child would jump on selection.
    crate::ripple::tab(body, &format!("tab-{index}"), t.text, 0.16)
}

#[cfg(test)]
mod native_interaction_tests {
    use super::*;
    use awui_view::session::Session;
    use serde_json::json;

    fn fixture(native: &str) -> Session {
        Session::recorded("http://127.0.0.1:1", native, json!({
            "chatId": native, "sessionId": native,             "harnessId": "fake", "title":native, "status":"running",
            "workspace": {"id":"ws", "name":"local", "path":"/tmp/demo"}, "config":{}, "capabilities":{}, "items":[], "pending":[]
        }))
    }

    #[test]
    fn resizing_after_a_keyboard_jump_does_not_replay_arrival() {
        let mut s = State::new();
        s.prefs = crate::prefs::Prefs::memory();
        for native in ["fake:a", "fake:b", "fake:c"] { s.adopt_native_session(fixture(native)); }
        s.activate_tab(0);
        crate::sliding_indicator::begin_frame(0.0, false);
        line_geometry(&s, s.active_tab, None, &[160.0; 3]);
        s.activate_tab_from_key(2);
        crate::sliding_indicator::begin_frame(1.0, false);
        assert_eq!(line_geometry(&s, s.active_tab, None, &[160.0; 3]).2, 0.0);
        crate::sliding_indicator::begin_frame(2.0, false);
        assert_eq!(line_geometry(&s, s.active_tab, None, &[160.0; 3]).2, 1.0);
        crate::sliding_indicator::begin_frame(3.0, false);
        assert_eq!(line_geometry(&s, s.active_tab, None, &[130.0; 3]).2, 1.0);
    }

    #[test]
    fn an_untouched_start_has_no_strip_and_a_retained_draft_becomes_one_tab() {
        let mut s = State::new();
        s.prefs = crate::prefs::Prefs::memory();
        s.tab_lifecycle.new_draft("fake", "/tmp/demo");
        s.sync_tab_projection();
        let mut rt = rune::Runtime::new(s, crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
        for _ in 0..3 { rt.frame(0.0); }
        assert_eq!(rt.elements().iter().filter(|e| e.role == "tab" && !e.exiting).count(), 1, "a draft is a tab, not an empty strip");
        rt.update(|s, _tx| s.adopt_native_session(fixture("fake:only")));
        for _ in 0..3 { rt.frame(0.0); }
        assert_eq!(rt.elements().iter().filter(|e| e.role == "tab" && !e.exiting).count(), 1, "a live session keeps the same tab slot");
        assert_eq!(rt.state.tabs.len(), 1);
    }

    #[test]
    fn a_new_start_tab_is_drawn_once_without_an_empty_toolbar() {
        let mut s = State::new();
        s.prefs = crate::prefs::Prefs::memory();
        s.show_start();
        let mut rt = rune::Runtime::new(s, crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
        for _ in 0..3 { rt.frame(0.0); }
        assert_eq!(rt.elements().iter().filter(|e| e.role == "tab" && !e.exiting).count(), 1);
        assert!(rt.state.is_draft_tab(rt.state.active_tab));
    }

    #[test]
    fn overflow_selects_a_cached_tab_and_outside_press_dismisses_menu() {
        let mut s = State::new();
        s.prefs = crate::prefs::Prefs::memory();
        for native in ["fake:a", "fake:b", "fake:c", "fake:d", "fake:e", "fake:f"] { s.adopt_native_session(fixture(native)); }
        s.activate_tab(0);
        let mut rt = rune::Runtime::new(s, crate::view, (760.0, 700.0), rune::Env::new(true, 1.0));
        rt.frame(0.0);
        rt.click("tab-overflow");
        rt.frame(0.0);
        // Closing selects its cached tab; no history-row changes happen until reopen is used.

        assert_eq!(rt.elements().iter().find(|e| e.key.as_deref() == Some("tab-overflow-menu")).expect("the live overflow list").rect[2], 420.0);
        assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("current")), "the shown tab is marked");
        rt.click_by_role("menuitem", "Open fake:f, Working");
        assert_eq!(crate::tab_state::canonical(rt.state.session.as_ref().unwrap()), "fake:f");
        assert!(!rt.state.tab_controls.overflow);
        rt.click("tab-overflow");
        rt.frame(0.0);
        rt.click("pop-dismiss");
        assert!(!rt.state.tab_controls.overflow);
        let scroll = rt.elements().iter().find(|element| element.key.as_deref() == Some("tabs-scroll")).map(|element| element.rect).expect("tab scroller");
        let new_tab = rt.elements().iter().find(|element| element.key.as_deref() == Some("tab-new-button")).map(|element| element.rect).expect("New tab stays beside the scroller");
        assert!(new_tab[0] >= scroll[0] + scroll[2], "the New tab button is not inside the scrolling tab list");
        assert!(new_tab[0] - (scroll[0] + scroll[2]) <= 6.0 + 28.0 + 1.0, "New tab follows the tabs (past the overflow chevron), not the strip's far edge");
        // Existing 760px fixture: exactly two whole tabs fit before overflow takes the rest.
        assert_eq!(rt.elements().iter().find(|element| element.key.as_deref() == Some("tab-new-button")).expect("new-tab control").rect[2], 32.0);
        let before = rt.state.tab_lifecycle.state.tabs.len();
        rt.click_by_role("button", "New chat in a new tab");
        assert_eq!(rt.state.tab_lifecycle.state.tabs.len(), before + 1);
        assert!(rt.state.is_draft_tab(rt.state.active_tab));
    }

    #[test]
    fn long_tab_labels_fill_their_measured_inner_width_with_one_ellipsis() {
        let mut s = State::new();
        s.prefs = crate::prefs::Prefs::memory();
        crate::scene_tabs_overflow_many(&mut s);
        let mut rt = rune::Runtime::new(s, crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
        for _ in 0..4 { rt.frame(0.0); }
        assert_eq!(rt.elements().iter().filter(|element| element.role == "tab").count(), 12, "the scene contains twelve tabs");
        for index in 0..12 {
            let elements = rt.elements();
            let tab = elements.iter().find(|element| element.key.as_deref().is_some_and(|key| key == format!("tab-{index}"))).expect("tab box");
            let title = elements.iter().find(|element| element.key.as_deref().is_some_and(|key| key == format!("tab-title-{index}"))).expect("tab's label");
            let expected = tab.rect[2] - 12.0 - 33.0 - 13.0 - 7.0;
            assert!((title.rect[2] - expected).abs() < 0.5,
                "tab-{index}'s text should use its inner width, not an intrinsic letter budget: tab {:?}, title {:?}", tab.rect, title.rect);
            assert!(title.rect[2] > 40.0, "tab-{index} labels more than one glyph: {:?}", title);
            assert!(title.text_cut, "tab-{index}'s long title ends in Rune's single ellipsis");
        }
    }

    /// A chat that starts in a new tab, and a pane that then narrows the strip, both leave the shown tab in view.
    #[test]
    fn the_shown_tab_stays_in_view_when_it_arrives_and_when_the_strip_narrows() {
        let mut s = State::new();
        s.prefs = crate::prefs::Prefs::memory();
        for index in 0..8 { s.adopt_native_session(fixture(&format!("fake:start-{index}"))); }
        let mut rt = rune::Runtime::new(s, crate::view, (1280.0, 700.0), rune::Env::new(true, 1.0));
        for _ in 0..8 { rt.frame(1.0 / 60.0); }
        let shown = |rt: &rune::Runtime<State>, when: &str| {
            let elements = rt.elements();
            let find = |key: &str| elements.iter().find(|e| e.key.as_deref() == Some(key)).unwrap_or_else(|| panic!("{key}")).rect;
            let (tab, strip) = (find(&format!("tab-{}", rt.state.active_tab)), find("tabs-scroll"));
            assert!(tab[0] >= strip[0] - 1.0 && tab[0] + tab[2] <= strip[0] + strip[2] + 1.0, "{when}: tab {tab:?}, strip {strip:?}");
        };
        rt.update(|s: &mut State, _| s.adopt_native_session(fixture("fake:new")));
        for _ in 0..32 { rt.frame(1.0 / 60.0); }
        assert_eq!(rt.state.active_tab, 8);
        shown(&rt, "a new tab");
        rt.set_viewport((760.0, 700.0), 1.0);
        for _ in 0..32 { rt.frame(1.0 / 60.0); }
        shown(&rt, "a narrower strip");
    }

    #[test]
    fn selection_at_twelve_tabs_stays_readable_and_end_enters_last_tab() {
        let mut s = State::new();
        s.prefs = crate::prefs::Prefs::memory();
        for native in (0..12).map(|index| format!("fake:overflow-{index}")).collect::<Vec<_>>() { s.adopt_native_session(fixture(&native)); }
        let mut rt = rune::Runtime::new(s, crate::view, (760.0, 700.0), rune::Env::new(true, 1.0));
        for _ in 0..4 { rt.frame(0.0); }
        let elements = rt.elements();
        let tabs: Vec<_> = elements.iter().filter(|element| element.role == "tab").collect();
        assert!(tabs.len() >= 12, "every tab stays in the strip's horizontally scrolling content: {}", tabs.len());
        assert!(tabs.iter().all(|tab| tab.rect[2] >= 120.0 - 0.5), "tabs never crush to a title fragment: {:?}", tabs.iter().map(|tab| tab.rect).collect::<Vec<_>>());
        assert!(elements.iter().any(|element| element.key.as_deref() == Some("tab-overflow")), "overflow retains its ordinary chevron menu");
        assert!(rt.elements().iter().filter(|element| element.text.as_deref().is_some_and(|text| text.chars().count() > 2)).count() > 0);
        let shown = elements.iter().find(|element| element.key.as_deref() == Some("tab-11")).expect("the shown tab laid out");
        let viewport = elements.iter().find(|element| element.key.as_deref() == Some("tabs-scroll")).expect("horizontal scroll viewport");
        assert!(shown.rect[0] >= viewport.rect[0] - 1.0 && shown.rect[0] + shown.rect[2] <= viewport.rect[0] + viewport.rect[2] + 1.0,
            "the shown tab is visible: {:?} vs {:?}", shown.rect, viewport.rect);
        assert_eq!(crate::tab_state::canonical(rt.state.session.as_ref().unwrap()), "fake:overflow-11", "adoption foregrounds the last cached tab");
        rt.update(|_, tx| tx.focus("tab-0", true));
        for _ in 0..3 { rt.frame(0.0); }
        rt.key(rune::KeyEvent { key: rune::Key::End, mods: rune::Mods::default() });
        rt.frame(0.0);
        assert!(rt.elements().iter().find(|element| element.key.as_deref() == Some("tab-11")).is_some_and(|tab| tab.focused), "focus lands at the last tab");
        rt.key(rune::KeyEvent { key: rune::Key::Enter, mods: rune::Mods::default() });
        for _ in 0..32 { rt.frame(1.0 / 60.0); }
        let chosen = rt.state.tab_lifecycle.index_of("fake:overflow-11").unwrap();
        assert_eq!(chosen, 11);
        let elements = rt.elements();
        let active = elements.iter().find(|element| element.key.as_deref() == Some("tab-11")).expect("active tab laid out");
        let viewport = elements.iter().find(|element| element.key.as_deref() == Some("tabs-scroll")).expect("horizontal scroll viewport");
        assert!(active.rect[0] >= viewport.rect[0] - 1.0 && active.rect[0] + active.rect[2] <= viewport.rect[0] + viewport.rect[2] + 1.0,
            "the keyboard-selected tab is revealed: tab {:?}, strip {:?}", active.rect, viewport.rect);
        rt.click("tab-overflow");
        rt.frame(0.0);
        rt.click_by_role("menuitem", "Open fake:overflow-0, Working");
        for _ in 0..32 { rt.frame(1.0 / 60.0); }
        let elements = rt.elements();
        let active = elements.iter().find(|element| element.key.as_deref() == Some("tab-0")).expect("menu-selected tab");
        let viewport = elements.iter().find(|element| element.key.as_deref() == Some("tabs-scroll")).expect("horizontal scroll viewport");
        assert!(active.rect[0] >= viewport.rect[0] - 1.0 && active.rect[0] + active.rect[2] <= viewport.rect[0] + viewport.rect[2] + 1.0,
            "the menu-selected tab is revealed: tab {:?}, strip {:?}", active.rect, viewport.rect);
    }

    #[test]
    fn new_tab_follows_the_last_tab_when_the_strip_has_room() {
        let mut s = State::new();
        s.prefs = crate::prefs::Prefs::memory();
        s.adopt_native_session(fixture("fake:a"));
        s.activate_tab(0);
        let mut rt = rune::Runtime::new(s, crate::view, (1280.0, 700.0), rune::Env::new(true, 1.0));
        rt.frame(0.0);
        rt.frame(0.0);
        let rect = |key: &str| rt.elements().iter().find(|e| e.key.as_deref() == Some(key)).map(|e| e.rect).unwrap_or_else(|| panic!("{key} draws"));
        let (tab, plus, strip) = (rect("tab-0"), rect("tab-new-button"), rect("tab-strip-wrap"));
        // Web `.tab-list { flex: 0 1 auto }`: + sits 6px past the last tab, the rest of the strip stays empty.
        assert!((plus[0] - (tab[0] + tab[2]) - 6.0).abs() <= 1.5, "+ follows the tab: tab {tab:?} plus {plus:?}");
        assert!(plus[0] + plus[2] < strip[0] + strip[2] - 200.0, "+ is not pushed to the strip's far edge");
        assert!(rt.elements().iter().all(|e| e.key.as_deref() != Some("tab-overflow")), "one tab never shows the overflow chevron");
    }

    #[test]
    fn inactive_close_reopens_at_its_full_workspace_and_does_not_reconnect_foreground() {
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let snapshot = json!({
            "chatId":"reopened-b", "sessionId":"fake-b:beta", "harnessId":"fake-b", "title":"B reopened", "status":"running",
            "workspace":{"id":"ws-b", "name":"Beta", "path":"/tmp/beta"}, "config":{}, "capabilities":{}, "items":[], "pending":[]
        });
        let body = snapshot.to_string();
        let (requests_tx, requests_rx) = std::sync::mpsc::channel();
        let server = std::thread::spawn(move || {
            for _ in 0..3 {
                let (mut socket, _) = listener.accept().unwrap();
                let request = crate::tests::request(&mut socket);
                let first = request.lines().next().unwrap_or_default().to_string();
                if first.starts_with("POST /api/chats/resume ") {
                    let payload: serde_json::Value = serde_json::from_str(request.split("\r\n\r\n").nth(1).unwrap_or("{}")).unwrap();
                    assert_eq!(payload["harnessId"], "fake-b");
                    assert_eq!(payload["workspaceId"], "ws-b");
                    assert_eq!(payload["sessionId"], "fake-b:beta");
                    requests_tx.send("resume".to_string()).unwrap();
                    std::io::Write::write_all(&mut socket, format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}", body.len()).as_bytes()).unwrap();
                } else if first.starts_with("GET /api/chats/reopened-b/events ") {
                    requests_tx.send("events".to_string()).unwrap();
                    std::io::Write::write_all(&mut socket, b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\nContent-Length: 0\r\n\r\n").unwrap();
                } else {
                    assert!(first.starts_with("GET /api/chats/reopened-b "), "{first}");
                    requests_tx.send("snapshot".to_string()).unwrap();
                    std::io::Write::write_all(&mut socket, format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}", body.len()).as_bytes()).unwrap();
                }
            }
        });
        let mut s = State::new();
        s.prefs = crate::prefs::Prefs::memory();
        s.base = Some(base);
        let snapshot = |native: &str, title: &str| json!({
            "chatId":title, "sessionId":native, "harnessId":"fake-b", "title":title, "status":"running",
            "workspace":{"id":"ws-b", "name":"Beta", "path":"/tmp/beta"}, "config":{}, "capabilities":{}, "items":[], "pending":[]
        });
        s.adopt_native_session(Session::recorded("http://127.0.0.1:1", "a", snapshot("fake-b:alpha", "A")));
        s.adopt_native_session(Session::recorded("http://127.0.0.1:1", "b", snapshot("fake-b:beta", "B")));
        s.sessions.sessions.push(awui_view::session_groups::ProjectSession { id:"fake-b:beta".into(), harness_id:"fake-b".into(), workspace_id:"ws-b".into(), ..Default::default() });
        s.activate_tab(s.tab_lifecycle.index_of("fake-b:alpha").unwrap());
        let mut rt = rune::Runtime::new(s, crate::view, (1000.0,700.0), rune::Env::new(true,1.0));
        rt.frame(0.0);
        rt.click_by_role("button", "Close B");
        assert_eq!(crate::tab_state::canonical(rt.state.session.as_ref().unwrap()), "fake-b:alpha");
        assert!(rt.state.tab_lifecycle.has_closed_tab());
        assert_eq!(crate::tab_state::canonical(rt.state.session.as_ref().unwrap()), "fake-b:alpha");
        assert!(rt.state.tab_lifecycle.has_closed_tab());
        // The tabs themselves still fit: history does not create a phantom overflow chevron.
        assert!(rt.elements().iter().all(|e| e.key.as_deref() != Some("tab-overflow")));
        rt.update(|s, _tx| s.reopen_closed_tab());
        assert_eq!(rt.state.tab_lifecycle.current_id().as_deref(), Some("fake-b:beta"), "the tab is back and marked before its harness answers");
        assert!(rt.state.session.is_none());
        let reply = rt.state.ops.rx.recv_timeout(std::time::Duration::from_secs(5)).expect("the worker answers");
        rt.state.ops.tx.send(reply).unwrap();
        rt.update(|s, tx| s.take_operations(tx));
        assert_eq!(crate::tab_state::canonical(rt.state.session.as_ref().unwrap()), "fake-b:beta");
        assert_eq!(rt.state.session.as_ref().unwrap().value["workspace"]["id"], "ws-b");
        assert!(!rt.state.tab_lifecycle.has_closed_tab());
        server.join().unwrap();
        assert_eq!(requests_rx.try_iter().collect::<Vec<_>>(), ["resume", "snapshot", "events"]);
        let alpha = rt.state.tab_lifecycle.index_of("fake-b:alpha").unwrap();
        rt.state.activate_tab(alpha);
        assert_eq!(crate::tab_state::canonical(rt.state.session.as_ref().unwrap()), "fake-b:alpha");
        let beta = rt.state.tab_lifecycle.index_of("fake-b:beta").unwrap();
        rt.state.activate_tab(beta);
        assert_eq!(crate::tab_state::canonical(rt.state.session.as_ref().unwrap()), "fake-b:beta");
    }

    #[test]
    fn native_menu_and_draft_switch_keep_owners_and_pending_text() {
        let mut s = State::new();
        s.prefs = crate::prefs::Prefs::memory();
        let mk = |native: &str, harness: &str, workspace: &str| Session::recorded("http://127.0.0.1:1", native, json!({
            "chatId": native, "sessionId": native, "harnessId": harness, "title": native,
            "status": "running", "workspace": {"id": format!("ws-{native}"), "name":"local", "path":workspace},
            "config": {}, "capabilities":{}, "items": [], "pending": []
        }));
        s.adopt_native_session(mk("fake:alpha", "fake", "/tmp/alpha"));
        s.adopt_native_session(mk("fake-b:beta", "fake-b", "/tmp/beta"));
        s.sessions.workspaces = s.tab_lifecycle.state.tabs.iter().map(|tab| awui_client::Workspace {
            id: format!("ws-{}", tab.session_id.as_deref().unwrap_or_default()), name: "local".into(), path: tab.workspace_path.clone(), direnv: None,
        }).collect();
        let native = crate::tab_state::canonical(s.session.as_ref().unwrap());
        let mut rt = rune::Runtime::new(s, crate::view, (1000.0, 700.0), rune::Env::new(true, 1.0));
        rt.frame(0.0);
        let open_menu = |rt: &mut rune::Runtime<State>| {
            let rect = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("tab-0") && !e.exiting).expect("the first tab").rect;
            let (x, y) = (rect[0] + rect[2] / 2.0, rect[1] + rect[3] / 2.0);
            rt.button_down(x, y, rune::PointerButton::Secondary);
            rt.button_up(x, y, rune::PointerButton::Secondary);
        };
        open_menu(&mut rt);
        rt.frame(0.0);
        rt.click_by_role("menuitem", "Pin tab");
        assert_eq!(rt.state.tab_lifecycle.state.tabs[0].pinned, Some(true));
        assert_eq!(crate::tab_state::canonical(rt.state.session.as_ref().unwrap()), native);
        open_menu(&mut rt);
        rt.frame(0.0);
        rt.click_by_role("menuitem", "Unpin tab");
        open_menu(&mut rt);
        rt.frame(0.0);
        rt.click_by_role("menuitem", "Move tab right");
        assert_eq!(rt.state.tab_lifecycle.state.tabs[0].session_id.as_deref(), Some(native.as_str()));
        assert_eq!(rt.state.session.as_ref().unwrap().value["workspace"]["path"], "/tmp/beta");
        // Foreground B through State; select moves a channel rather than duplicating its reader.
        let displayed = rt.state.tab_lifecycle.index_of("fake-b:beta").expect("B metadata remains");
        rt.state.activate_tab(displayed);
        assert_eq!(crate::tab_state::canonical(rt.state.session.as_ref().unwrap()), "fake-b:beta");
        assert_eq!(rt.state.session.as_ref().unwrap().value["harnessId"], "fake-b");
        assert_eq!(rt.state.session.as_ref().unwrap().value["workspace"]["path"], "/tmp/beta");
        rt.state.show_start();
        let first = rt.state.tab_lifecycle.active_index();
        let first_key = rt.state.tab_lifecycle.state.tabs[first].key.clone();
        assert_eq!(rt.state.start.harness, "fake-b");
        rt.state.draft.text = "unfinished local prompt".into();
        rt.state.activate_tab(displayed);
        rt.state.show_start();
        assert_eq!(rt.state.draft.text, "", "the new draft must start without typed content");
        let alpha_index = rt.state.tab_lifecycle.index_of("fake:alpha").expect("A metadata remains");
        rt.state.activate_tab(alpha_index);
        assert_eq!(crate::tab_state::canonical(rt.state.session.as_ref().unwrap()), "fake:alpha");
        assert_eq!(rt.state.session.as_ref().unwrap().value["workspace"]["path"], "/tmp/alpha");
        rt.state.show_start();
        assert_eq!(rt.state.draft.text, "", "A's new draft is blank and its origin remains local");
        assert_eq!(rt.state.start.harness, "fake");
        assert_eq!(rt.state.start.workspace.as_ref().map(|workspace| workspace.path.as_str()), Some("/tmp/alpha"));
        assert_eq!(rt.state.start.workspace.as_ref().map(|workspace| workspace.id.as_str()), Some("ws-fake:alpha"));
        let return_index = rt.state.tab_lifecycle.state.tabs.iter().position(|tab| tab.key == first_key).expect("same draft key retained");
        rt.state.activate_tab(return_index);
        assert_eq!(rt.state.prefs.tab_draft(&first_key).as_deref(), Some("unfinished local prompt"));
        assert_eq!(rt.state.draft.text, "unfinished local prompt", "the editor returns the text associated with its stable tab key");
        assert_eq!(rt.state.start.harness, "fake-b");
        assert_eq!(rt.state.start.workspace.as_ref().map(|workspace| workspace.path.as_str()), Some("/tmp/beta"));
        assert_eq!(rt.state.start.workspace.as_ref().map(|workspace| workspace.id.as_str()), Some("ws-fake-b:beta"));
    }

    /// One running chat, and a start screen that holds words nobody has sent yet.
    fn beside_a_draft() -> State {
        let mut s = State::new();
        s.prefs = crate::prefs::Prefs::memory();
        s.base = Some("http://127.0.0.1:1".into());
        s.adopt_native_session(Session::recorded("http://127.0.0.1:1", "a", json!({
            "chatId":"a", "sessionId":"fake:a", "harnessId":"fake", "title":"Alpha", "status":"running",
            "workspace":{"id":"ws-a", "name":"Alpha", "path":"/tmp/alpha"}, "config":{}, "capabilities":{}, "items":[], "pending":[]
        })));
        s.sessions.workspaces = vec![awui_client::Workspace { id: "ws-a".into(), name: "Alpha".into(), path: "/tmp/alpha".into(), direnv: None }];
        s.show_start();
        s.draft.text = "words that wait".into();
        s
    }

    #[test]
    fn closing_an_unsent_chat_offers_its_words_back() {
        let mut s = beside_a_draft();
        let at = s.tab_lifecycle.active_index();
        let key = s.tab_lifecycle.state.tabs[at].key.clone();
        s.close_tab(at);
        assert!(s.tab_lifecycle.state.tabs.iter().all(|tab| tab.key != key));
        assert_eq!(crate::tab_state::canonical(s.session.as_ref().expect("the other chat is shown")), "fake:a");
        assert_eq!(s.draft.text, "", "the closed draft's words do not land in the chat beside it");
        s.reopen_tab(Some(&key));
        assert_eq!(s.shown_tab().as_deref(), Some(key.as_str()));
        assert!(s.session.is_none());
        assert_eq!(s.draft.text, "words that wait");
    }

    #[test]
    fn a_new_chat_or_another_one_never_takes_the_place_of_unsent_words() {
        let mut s = beside_a_draft();
        let key = s.shown_tab().unwrap();
        s.show_start();
        assert_ne!(s.shown_tab().as_deref(), Some(key.as_str()), "New chat over a written draft is a second one");
        assert_eq!(s.draft.text, "");
        let kept = s.tab_lifecycle.state.tabs.iter().position(|tab| tab.key == key).expect("the first is still open");
        assert_eq!(s.tab_lifecycle.state.tabs[kept].title, "words that wait", "and it is named after its words");
        s.activate_tab(kept);
        assert_eq!(s.draft.text, "words that wait");
        // A chat opened from the sidebar goes beside it too.
        s.adopt_native_session(Session::recorded("http://127.0.0.1:1", "b", json!({
            "chatId":"b", "sessionId":"fake:b", "harnessId":"fake", "title":"Beta", "status":"idle",
            "workspace":{"id":"ws-a", "name":"Alpha", "path":"/tmp/alpha"}, "config":{}, "capabilities":{}, "items":[], "pending":[]
        })));
        let kept = s.tab_lifecycle.state.tabs.iter().position(|tab| tab.key == key).expect("still open beside the chat");
        s.activate_tab(kept);
        assert_eq!(s.draft.text, "words that wait");
    }

    #[test]
    fn closing_the_only_tab_leaves_an_empty_start_screen() {
        let mut s = State::new();
        s.prefs = crate::prefs::Prefs::memory();
        s.adopt_native_session(Session::recorded("http://127.0.0.1:1", "a", json!({
            "chatId":"a", "sessionId":"fake:a", "harnessId":"fake", "title":"Alpha", "status":"running",
            "workspace":{"id":"ws-a", "name":"Alpha", "path":"/tmp/alpha"}, "config":{}, "capabilities":{}, "items":[], "pending":[]
        })));
        s.draft.text = "for alpha".into();
        s.close_tab(0);
        assert!(s.session.is_none());
        assert_eq!(s.draft.text, "", "words written to that chat do not start a new one");
        assert_eq!(s.prefs.tab_draft("fake:a").as_deref(), Some("for alpha"));
    }

    #[test]
    fn a_room_is_an_ordinary_tab_without_a_native_reader() {
        let mut s = State::new();
        s.prefs = crate::prefs::Prefs::memory();
        s.adopt_native_session(Session::recorded("http://127.0.0.1:1", "native-a", serde_json::json!({
            "chatId": "native-a", "sessionId": "fake:a", "harnessId": "fake", "title": "Native chat", "status": "running",
            "workspace": {"id":"ws-a", "name":"Project A", "path":"/tmp/a"}, "config": {}, "capabilities":{}, "items": [], "pending": []
        })));
        s.show_start();
        crate::room_ui::open(&mut s, "release");
        assert!(s.room_ui.view);
        assert_eq!(s.tab_lifecycle.state.tabs[s.active_tab].room_id.as_deref(), Some("release"));
        assert!(!s.is_draft_tab(s.active_tab));
        s.close_tab(s.active_tab);
        assert!(!s.room_ui.view);
        assert!(s.is_draft_tab(s.active_tab));
        assert!(s.session.is_none(), "leaving a room cannot reconnect an unrelated foreground reader");
        let native = s.tab_lifecycle.index_of("fake:a").expect("the retained native tab");
        s.activate_tab(native);
        assert_eq!(crate::tab_state::canonical(s.session.as_ref().unwrap()), "fake:a");
        crate::room_ui::open(&mut s, "release");
        s.activate_tab(native);
        assert!(!s.room_ui.view);
        let room_index = s.tab_lifecycle.state.tabs.iter().position(|tab| tab.room_id.as_deref() == Some("release")).expect("retained room record");
        s.activate_tab(room_index);
        assert!(s.room_ui.view);
        crate::room_ui::leave(&mut s);
        assert_eq!(crate::tab_state::canonical(s.session.as_ref().unwrap()), "fake:a");
    }
}
