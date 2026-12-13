//! The left column: the inbox as `unified-navigation.css` draws it. A header (the agent, new chat,
//! collapse), the search field with its view menu, then one virtual list of section heads (the web's unified inbox:
//! Pinned, Needs you, Working, Done, Idle, Snoozed; `inbox.rs`) and session rows, and the footer.
//!
//! A row is two lines: the title at 14 / 500, and under it the project's badge (a letter on a hue the
//! name picks), the project, and at the end the age, or the state when it is not idle: a turning mark
//! and "Working", or the amber dot of "needs you". The open row takes a wash and a 2 px accent rule on
//! its left edge. The list is one roving focus group, so 300 rows are one Tab stop.

use rune::{El, GrowthSpec, ScrollSpec, col, el, row, text};

use crate::inbox::{SECTIONS, Section};
use crate::session_nav::ListItem;
use crate::theme::{self, Theme};
#[path = "sidebar_view_ui.rs"]
mod views;
pub(crate) use views::session_row;
use views::{project_head, show_more};
use crate::ui::{SIDEBAR_W, hairline, icon, icon_button, icons};
use crate::State;

/// The same size constraints as SidebarResizer.tsx: reverting to 292 px is always available.
pub(crate) fn sidebar_max(window_w: f32) -> f32 { (window_w * 0.5).floor().max(236.0).min(560.0) }
pub(crate) fn clamp_sidebar_width(width: f32, window_w: f32) -> f32 { width.clamp(236.0, sidebar_max(window_w)) }
pub(crate) fn sidebar_width(s: &State, window_w: f32) -> f32 { s.sidebar_width.map_or(SIDEBAR_W, |width| clamp_sidebar_width(width, window_w)) }

const ROW_H: f32 = 56.0;
const HEAD_H: f32 = 32.0;

/// The full sidebar's resizer: pure browser-equivalent bounds, not a fixed 292 pane.
fn sidebar_resizer(s: &State, root_w: f32) -> El {
    let t = &s.theme;
    let width = sidebar_width(s, root_w);
    el().key("sidebar-resizer")
        .absolute(width - 4.0, 0.0)
        .w(8.0)
        .h_full()
        .role("separator")
        .label("Resize sidebar")
        .focusable(true)
        .cursor(rune::Cursor::ResizeColumn)
        .range_value(width as f64, 236.0, sidebar_max(root_w) as f64)
        .hover(t.accent.alpha(0.10))
        .focus_fill(t.accent.alpha(0.16))
        .no_focus_ring()
        .child(el().absolute(2.0, 0.0).w(1.0).h_full().fill(t.hairline()))
        .on_drag(move |s: &mut State, d: &mut rune::Drag, _tx: &mut rune::Tx| {
            match d.phase {
                rune::Phase::Down => {
                    if d.clicks >= 2 { s.set_sidebar_width(None, true); }
                    d.data = sidebar_width(s, root_w);
                }
                _ => {
                    if d.dx == 0.0 { return; }
                    let next = clamp_sidebar_width(d.data + d.dx, root_w);
                    s.set_sidebar_width(Some(next), matches!(d.phase, rune::Phase::Up));
                }
            }
        })

        .on_key(|s: &mut State, key: &rune::KeyEvent, _tx: &mut rune::Tx| {
            let step = if key.mods.shift { 64.0 } else { 16.0 };
            let root_w = rune::memo::layout_with("root", |r| r[2]).unwrap_or(1280.0);
            let next = match key.key {
                rune::Key::Left => Some(sidebar_width(s, root_w) - step),
                rune::Key::Right => Some(sidebar_width(s, root_w) + step),
                rune::Key::Home => Some(236.0),
                rune::Key::End => Some(sidebar_max(root_w)),
                rune::Key::Enter => { s.set_sidebar_width(None, true); return true; }
                _ => return false,
            };
            s.set_sidebar_width(next, true);
            true
        })
}

pub fn sidebar(s: &State) -> El {
    sidebar_at(s, SIDEBAR_W)
}

/// The sidebar at a given width: its own 292 px inline, the phone drawer's `min(88vw, 340px)` as a sheet.
pub fn sidebar_at(s: &State, width: f32) -> El {
    let t = &s.theme;
    let head = row()
        .key("sidebar-head")
        .w_full()
        .h(40.0)
        .gap(2.0)
        .center_y()
        .child(agent_chip(s))
        .child(el().grow(1.0))
        .child(icon_button("new-chat-button", icons::PLUS, "New chat", t.text_2, t).on_press(|s: &mut State| s.show_start()))
        .child(icon_button("collapse-sidebar", icons::SIDEBAR, "Collapse the sidebar", t.muted, t).on_press(|s: &mut State| s.toggle_sidebar()));

    // Unified sessions (Settings → This device) replaces the grouped navigation with the one
    // inbox list: no view menu, since there is one view.
    let unified = s.prefs.flag("unifiedSessions");
    let mut search = col().w_full().gap(4.0)
        .child(row()
            .key("search-sessions")
            .w_full()
            .h(36.0)
            .pl(10.0)
            .gap(8.0)
            .radius(10.0)
            .center_y()
            .role("button")
            .label("Search sessions")
            .description("Browse titles and messages. Ctrl Shift F searches this project.")
            .focusable(true)
            .fill(t.hover())
            .hover(t.active())
            .motion(theme::SPRING)
            .on_press(crate::browse_ui::open)
            .child(icon("search-glyph", icons::SEARCH, 14.0, t.muted))
            .child(text("Search sessions").font(theme::small()).color(t.muted)));
    if !unified {
        search = search.child(row().key("sidebar-tools").w_full().gap(4.0).center_y()
            .child(row()
                .key("view-menu")
                .h(28.0)
                .px(6.0)
                .gap(4.0)
                .radius(8.0)
                .center_y()
                .role("button")
                .label("Sidebar view: Recent, Projects, or Team")
                .focusable(true)
                .hover(t.active())
                .on_press(|s: &mut State| s.nav.filters_open = !s.nav.filters_open)
                .child(text(crate::session_nav::view_name(s)).font(theme::body_medium_13()).color(t.text_2))
                .child(icon("recent-chevron", icons::CHEVRON_DOWN, 12.0, t.muted)))
            .child(el().grow(1.0))
            .child(icon_button("filter", icons::FILTER, "Filters", t.muted, t).on_press(|s: &mut State| s.nav.filters_open = !s.nav.filters_open))
            .child(icon_button("select-sessions", icons::CHECK_SQUARE, if s.nav.selecting { "Finish selecting sessions" } else { "Select sessions for bulk actions" }, t.muted, t).on_press(|s: &mut State| { s.nav.selecting = !s.nav.selecting; if !s.nav.selecting { s.nav.selection.clear(); } })));
    }

    // One virtual list holds the heads and the rows together, so a folded section keeps its head. It is one
    // roving focus group (`focus_group`): Tab lands on the list once and the arrows walk it, which is what keeps
    // 300 rows from being 300 Tab stops.
    let count = crate::session_nav::items(s).len();
    let list = if unified { unified_list(s) } else if s.team.sidebar { crate::team_ui::sidebar(s) } else {
        col().key("sessions-list").w_full().grow(1.0).min_h(0.0).scroll(ScrollSpec { stick_bottom: false }).child(
            col()
                .key("sessions-rows")
                .w_full()
                .growth(GrowthSpec::default())
                .role("list")
                .label("Sessions")
                .focus_group()
                .virtual_rows(
                    count,
                    ROW_H,
                    |s: &State, i| match crate::session_nav::items(s).get(i) {
                        Some(ListItem::Group(group, _)) => format!("head-{group}").into(),
                        Some(ListItem::Session(row)) => format!("session-{row}").into(),
                        Some(ListItem::Project(id, ..)) => format!("project-{id}").into(),
                        Some(ListItem::RecentDivider(label, _)) => format!("date-{label}").into(),
                        Some(ListItem::ShowMore(at)) => format!("more-{at}").into(),
                        None => format!("none-{i}").into(),
                    },
                    |s: &State, i| match crate::session_nav::items(s).get(i).cloned() {
                        Some(ListItem::Group(group, count)) => section_head(s, i, group, count),
                        Some(ListItem::Session(row)) => session_row(s, i, row),
                        Some(ListItem::Project(id, count, current)) => project_head(s, &id, count, current),
                        Some(ListItem::RecentDivider(label, count)) => row().key(format!("date-{label}")).w_full().h(HEAD_H).px(10.0).center_y().child(text(format!("{label} · {count}")).font(theme::label()).color(s.theme.muted)),
                        Some(ListItem::ShowMore(_)) => show_more(s),
                        None => el(),
                    },
                ),
        )
    };
    let footer = row()
        .key("sidebar-foot")
        .w_full()
        .h(36.0)
        .gap(4.0)
        .center_y()
        .child(
            row()
                .key("usage")
                .role("button")
                .label("Usage")
                .focusable(true)
                .h(30.0)
                .px(8.0)
                .gap(8.0)
                .radius(8.0)
                .center_y()
                .hover(t.hover())
                .on_press(|s: &mut State| s.open_usage())
                .child(icon("usage-glyph", icons::GAUGE, 14.0, t.muted))
                .child(text("Usage").font(theme::small()).color(t.muted)),
        )
        .children(crate::remote_ui::presence(s))
        .child(el().grow(1.0))
        .child(icon_button("themes", icons::PALETTE, "Theme: switch light or dark", t.muted, t).on_press(|s: &mut State| { let light = !s.settings.light; s.settings.light = light; s.set_scheme(light); s.prefs.set_flag("lightTheme", light); }))
        .child(icon_button("settings", icons::SETTINGS, "Settings", t.muted, t).on_press(|s: &mut State| s.open_settings()));

    col()
        .key("sidebar")
        .w(width)
        .h_full()
        .fill(t.surface)
        .px(12.0)
        .pt(8.0)
        .pb(8.0)
        .gap(8.0)
        .child(head)
        .child(search)
        .child(if let Some(bar) = crate::browse_ui::bulk_bar(s) { bar } else { el() })
        .child(list)
        .child(hairline(t))
        .child(footer)
}

/// The outer frame places the separator beyond the padded column instead of consuming its inner inset.
pub(crate) fn sidebar_with_resizer(s: &State, width: f32) -> El {
    let window_w = rune::memo::layout_with("root", |r| r[2]).unwrap_or(1280.0);
    row().key(format!("sidebar-frame-{}", width.round())).w(width).h_full().child(sidebar_at(s, width)).child(sidebar_resizer(s, window_w))
}

/// The agent this window talks to, with the switcher's chevron: a mark and a name.
fn agent_chip(s: &State) -> El {
    let t = &s.theme;
    if s.prefs.flag("unifiedSessions") {
        return row().key("agent-app").h(32.0).px(8.0).center_y().child(icon("agent-mark", icons::SPARK, 16.0, t.accent)).child(el().w(8.0)).child(text("awui").font(theme::title()).color(t.text));
    }
    let name = s.harnesses.iter().find(|h| h.id == s.nav.harness).map(|h| h.display_name.clone()).unwrap_or_else(|| crate::inbox::harness_name(&s.nav.harness).to_string());
    row()
        .key("agent-switch")
        .role("button")
        .label(format!("Choose harness: {name}"))
        .expanded(s.nav.harness_menu)
        .focusable(true)
        .h(32.0)
        .px(8.0)
        .gap(7.0)
        .radius(8.0)
        .center_y()
        .hover(t.hover())
        .on_press(|s: &mut State| s.nav.harness_menu = !s.nav.harness_menu)
        .child(icon("agent-mark", icons::SPARK, 16.0, t.accent))
        .child(text(name).font(theme::title()).color(t.text).truncate())
        .child(icon("agent-chevron", icons::CHEVRON_DOWN, 12.0, t.muted))
}

/// Scope the classic list and new chat to one harness, as the web's HarnessMenu does.
pub(crate) fn harness_menu(s: &State) -> El {
    let t = &s.theme;
    let mut menu = crate::menus_ui::popup(t, "sidebar-harness-menu", "agent-switch", 252.0).child(row().key("harness-menu-title").w_full().px(10.0).py(6.0).child(text("Choose an agent").font(theme::heading()).color(t.text)));
    for harness in harnesses(s).into_iter().filter(|h| h.enabled != Some(false)) {
        let id = harness.id.clone();
        let reason = if !harness.available { harness.reason.clone().unwrap_or_else(|| "Not available".into()) } else { String::new() };
        let version = if reason.is_empty() { harness.version.clone().unwrap_or_default() } else { reason.clone() };
        menu = menu.child(crate::menus_ui::item(t, format!("harness-option-{id}"), &harness.display_name, &version, id == s.nav.harness, move |s: &mut State| {
            if harness.available { crate::session_nav::choose_harness(s, &id); }
        }));
    }
    rune_kit::popover::anchored(&s.kit, menu, "agent-switch", rune_kit::Placement::BottomStart, 8.0)
}

fn harnesses(s: &State) -> Vec<awui_client::HarnessStatus> {
    if s.harnesses.is_empty() { return vec![crate::start_ui::fixture_harness().clone()]; }
    s.harnesses.clone()
}

/// A section's head: its mark and name (Needs you's in the warning colour and full text, the others quiet), and the count at
/// the end.
/// Pressing it folds the section, by pointer or by Enter/Space while the roving group has the keyboard.
/// One unified-list entry: a section head (foldable ones carry their open state) or a session row index.
#[derive(Clone)]
pub(crate) enum UnifiedItem { Head(String, usize), Session(usize) }

/// The web's categories, all independently foldable and restored with the same client keys.
pub(crate) const UNIFIED_FOLD_KEYS: [(&str, &str); 6] = [
    ("inboxPinnedOpen", "Pinned"),
    ("inboxNeedsOpen", "Needs you"),
    ("inboxWorkingOpen", "Working"),
    ("inboxDoneOpen", "Done"),
    ("inboxIdleOpen", "Idle"),
    ("inboxSnoozedOpen", "Snoozed"),
];

/// Done and Snoozed start folded. The attention groups follow the browser's open default.
pub(crate) fn section_open(s: &State, key: &str) -> bool {
    s.prefs.value(key).as_bool().unwrap_or_else(|| !matches!(key, "inboxDoneOpen" | "inboxSnoozedOpen"))
}

pub(crate) fn unified_items(s: &State) -> Vec<UnifiedItem> {
    let sections = awui_view::unified_navigation::inbox_sections(&s.sessions.sessions, crate::wall_ms());
    let by_id: std::collections::HashMap<&str, usize> = s.rows.iter().enumerate().map(|(i, r)| (r.id.as_str(), i)).collect();
    let separated = !sections.pinned.is_empty() || !sections.needs.is_empty() || !sections.working.is_empty() || !sections.done.is_empty();
    let mut out = Vec::new();
    for (key, sessions) in UNIFIED_FOLD_KEYS.into_iter().zip([&sections.pinned, &sections.needs, &sections.working, &sections.done, &sections.idle, &sections.snoozed]) {
        let (pref, name) = key;
        let rows: Vec<usize> = sessions.iter().filter_map(|sess| by_id.get(sess.id.as_str()).copied()).collect();
        if rows.is_empty() { continue; }
        // A lone Idle head is unnecessary chrome; the web skips it too.
        if name == "Idle" && !separated { continue; }
        out.push(UnifiedItem::Head(name.to_string(), rows.len()));
        if section_open(s, pref) { out.extend(rows.into_iter().map(UnifiedItem::Session)); }
    }
    out
}

fn unified_head(s: &State, name: &str, count: usize) -> El {
    let t = &s.theme;
    let Some((pref, _)) = UNIFIED_FOLD_KEYS.iter().find(|(_, label)| *label == name) else { return el() };
    let pref = pref.to_string();
    let open = section_open(s, &pref);
    row()
        .key(format!("uhead-{name}"))
        .w_full()
        .h(HEAD_H)
        .px(10.0)
        .gap(7.0)
        .center_y()
        .role("button")
        .label(format!("{name}, {count} sessions"))
        .expanded(open)
        .focusable(true)
        .hover(t.active())
        .child(text(name.to_string()).font(theme::heading()).color(t.text_2))
        .child(el().grow(1.0))
        .child(text(format!("{count}")).font(theme::label()).color(t.muted))
        .child(
            el()
                .size(12.0, 12.0)
                .rotate(if open { 90f32.to_radians() } else { 0.0 })
                .motion(theme::SPRING)
                .child(icon("unified-chevron", icons::CHEVRON_RIGHT, 12.0, t.faint())),
        )
        .on_press(move |s: &mut State| {
            let next = !section_open(s, &pref);
            s.prefs.set_flag(&pref, next);
        })
}

/// The unified list in the classic list's own frame: one roving-focus virtual list of heads and rows.
fn unified_list(s: &State) -> El {
    let count = unified_items(s).len();
    col().key("sessions-list").w_full().grow(1.0).min_h(0.0).scroll(ScrollSpec { stick_bottom: false }).child(
        col()
            .key("unified-rows")
            .w_full()
            .growth(GrowthSpec::default())
            .role("list")
            .label("Sessions")
            .focus_group()
            .virtual_rows(
                count,
                ROW_H,
                |s: &State, i| match unified_items(s).get(i) {
                    Some(UnifiedItem::Head(name, ..)) => format!("uhead-{name}").into(),
                    Some(UnifiedItem::Session(row)) => format!("session-{row}").into(),
                    None => format!("none-{i}").into(),
                },
                |s: &State, i| match unified_items(s).get(i).cloned() {
                    Some(UnifiedItem::Head(name, count)) => unified_head(s, &name, count),
                    Some(UnifiedItem::Session(row)) => session_row(s, i, row),
                    None => el(),
                },
            ),
    )
}

fn section_head(s: &State, i: usize, group: usize, count: usize) -> El {
    let t = &s.theme;
    let section = SECTIONS.get(group).copied().unwrap_or(Section::Idle);
    let name = section.label();
    let folded = s.folded.get(group).copied().unwrap_or(false);
    let needs = section == Section::Needs;
    let mut r = row()
        .key(format!("group-{i}"))
        .w_full()
        .h(HEAD_H)
        .px(8.0)
        .gap(7.0)
        .center_y()
        .role("button")
        .label(format!("{name}, {count} sessions"))
        .expanded(!folded)
        .focusable(true)
        // A list item draws no default ring (Rune keeps it for controls outside lists), so the head states
        // its keyboard focus as a fill; a ring would be clipped to the head's edges by the scroller.
        .focus_fill(t.active())
        .no_focus_ring();
    r = r.child(icon("section-mark", section.glyph(), 14.0, if needs { t.warn } else { t.muted }));
    r.child(text(name).font(theme::heading()).color(if needs { t.text } else { t.text_2 }))
        .child(el().grow(1.0))
        .child(text(format!("{count}")).font(theme::label()).color(t.muted))
        .child(
            el()
                .size(12.0, 12.0)
                .rotate(if folded { 0.0 } else { 90f32.to_radians() })
                .motion(theme::SPRING)
                .child(icon("group-chevron", icons::CHEVRON_RIGHT, 12.0, t.faint())),
        )
        .on_press(move |s: &mut State| s.toggle_fold(group))
}
