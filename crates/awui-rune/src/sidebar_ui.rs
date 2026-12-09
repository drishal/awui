//! The left column: the inbox as `unified-navigation.css` draws it. A header (the agent, new chat,
//! collapse), the search field with its view menu, then one virtual list of section heads (the web's unified inbox:
//! Pinned, Needs you, Working, Done, Idle, Snoozed; `inbox.rs`) and session rows, and the footer.
//!
//! A row is two lines: the title at 14 / 500, and under it the project's badge (a letter on a hue the
//! name picks), the project, and at the end the age, or the state when it is not idle: a turning mark
//! and "Working", or the amber dot of "needs you". The open row takes a wash and a 2 px accent rule on
//! its left edge. The list is one roving focus group, so 300 rows are one Tab stop.

use crate::icons::Glyph;
use rune::{Color, El, GrowthSpec, ScrollSpec, col, el, row, text};

use crate::feed::RowState;
use crate::inbox::{SECTIONS, Section, SidebarItem};
use crate::theme::{self, Theme};
use crate::ui::{SIDEBAR_W, hairline, icon, icon_button, icons};
use crate::State;

const ROW_H: f32 = 56.0;
const HEAD_H: f32 = 32.0;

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
        .child(agent_chip(t))
        .child(el().grow(1.0))
        .child(icon_button("new-chat-button", icons::PLUS, "New chat", t.text_2, t).on_press(|s: &mut State| s.show_start()))
        .child(icon_button("collapse-sidebar", icons::SIDEBAR, "Collapse the sidebar", t.muted, t));

    let search = row()
        .key("search-sessions")
        .w_full()
        .h(36.0)
        .pl(10.0)
        .pr(4.0)
        .gap(8.0)
        .radius(10.0)
        .center_y()
        .role("button")
        .label("Search sessions")
        .focusable(true)
        .fill(t.hover())
        .hover(t.active())
        .child(icon("search-glyph", icons::SEARCH, 14.0, t.muted))
        .child(text("Search sessions").font(theme::small()).color(t.muted))
        .child(el().grow(1.0))
        .child(
            row()
                .key("view-menu")
                .h(28.0)
                .px(6.0)
                .gap(4.0)
                .radius(7.0)
                .center_y()
                .role("button")
                .label("Sidebar view: Recent or Team")
                .focusable(true)
                .hover(t.active())
                .on_press(|s: &mut State| { if s.team.sidebar { s.team.sidebar = false; } else { crate::team_ui::open_sidebar(s); } })
                .child(text(if s.team.sidebar { "Team" } else { "Recent" }).font(theme::body_medium_13()).color(t.text_2))
                .child(icon("recent-chevron", icons::CHEVRON_DOWN, 12.0, t.muted)),
        )
        .child(icon_button("filter", icons::FILTER, "Filter sessions", t.muted, t));

    // One virtual list holds the heads and the rows together, so a folded section keeps its head. It is one
    // roving focus group (`focus_group`): Tab lands on the list once and the arrows walk it, which is what keeps
    // 300 rows from being 300 Tab stops.
    let count = s.items.len();
    let list = if s.team.sidebar { crate::team_ui::sidebar(s) } else {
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
                    |s: &State, i| match s.items.get(i) {
                        Some(SidebarItem::GroupHead { group, .. }) => format!("head-{group}").into(),
                        Some(SidebarItem::Session(row)) => format!("session-{row}").into(),
                        None => format!("none-{i}").into(),
                    },
                    |s: &State, i| match s.items.get(i).copied() {
                        Some(SidebarItem::GroupHead { group, count }) => section_head(s, i, group, count),
                        Some(SidebarItem::Session(row)) => session_row(s, i, row),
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
        .child(el().grow(1.0))
        .child(icon_button("themes", icons::PALETTE, "Theme", t.muted, t))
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
        .child(list)
        .child(hairline(t))
        .child(footer)
}

/// The agent this window talks to, with the switcher's chevron: a mark and a name.
fn agent_chip(t: &Theme) -> El {
    row()
        .key("agent-switch")
        .role("button")
        .label("Agent")
        .focusable(true)
        .h(32.0)
        .px(8.0)
        .gap(7.0)
        .radius(8.0)
        .center_y()
        .hover(t.hover())
        .child(icon("agent-mark", icons::SPARK, 16.0, t.accent))
        .child(text("awui").font(theme::title()).color(t.text))
        .child(icon("agent-chevron", icons::CHEVRON_DOWN, 12.0, t.muted))
}

/// A section's head: its mark and name (Needs you's in the warning colour and full text, the others quiet), and the count at
/// the end.
/// Pressing it folds the section, by pointer or by Enter/Space while the roving group has the keyboard.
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

/// A project's badge: its first letter on a hue the name picks, 16 px, a 4 px radius.
fn badge(t: &Theme, name: &str) -> El {
    let palette = [t.accent, t.ok, t.orange, t.info, t.thinking, t.danger, t.warn];
    let hash = name.bytes().fold(7u32, |h, b| h.wrapping_mul(31).wrapping_add(u32::from(b)));
    let hue = palette[(hash as usize) % palette.len()];
    let letter = name.chars().next().map(|c| c.to_ascii_uppercase().to_string()).unwrap_or_default();
    el()
        .key("badge")
        .size(16.0, 16.0)
        .radius(4.0)
        .center()
        .fill(hue.alpha(0.22))
        .child(text(letter).font(theme::monogram()).color(hue))
}

fn session_row(s: &State, i: usize, index: usize) -> El {
    let t = &s.theme;
    let Some(r) = s.rows.get(index) else {
        return el();
    };
    let open = index == s.active_tab_row();
    let end: El = match r.state {
        RowState::Working => row()
            .key("end")
            .gap(5.0)
            .center_y()
            .child(icon("rays", icons::RAYS, 12.0, t.accent).looping(rune::LoopSpec::rotation(2.6)))
            .child(text("Working").font(theme::label()).color(t.accent)),
        RowState::Asking => row()
            .key("end")
            .gap(6.0)
            .center_y()
            .child(el().size(7.0, 7.0).radius(3.5).fill(t.warn).looping(crate::pulse()))
            .child(text(r.time.as_str()).font(theme::label()).color(t.muted)),
        _ => text(r.time.as_str()).font(theme::label()).color(t.muted),
    };
    let status = match r.state {
        RowState::Working => "working",
        RowState::Asking => "needs you",
        RowState::Done => "done",
        RowState::Idle => "idle",
    };
    let mut line = row()
        .key(format!("session-{i}"))
        .w_full()
        .h(ROW_H - 2.0)
        .px(10.0)
        .radius(10.0)
        .role("button")
        .label(format!("{} — {}, {}", r.title, r.subtitle, status))
        .focusable(true)
        .hover(t.hover())
        .focus_fill(t.active())
        .no_focus_ring()
        .on_press(move |s: &mut State| s.open_row(index))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(3.0)
                .justify_center()
                .child(text(r.title.as_str()).font(theme::row_title()).color(t.text).truncate())
                .child(
                    row()
                        .w_full()
                        .gap(6.0)
                        .center_y()
                        .child(badge(t, &r.subtitle))
                        .child(text(r.subtitle.as_str()).font(theme::label()).color(t.muted).truncate().grow(1.0))
                        .child(end),
                ),
        );
    if open {
        line = line.fill(t.accent.alpha(0.14)).child(el().key("rule").absolute(0.0, 10.0).w(2.0).h(ROW_H - 22.0).radius(1.0).fill(t.accent));
    }
    // The row's slot is the full pitch; the row inside leaves a 2 px seam so neighbours never touch.
    col().key(format!("slot-{i}")).w_full().h(ROW_H).child(line)
}

#[allow(dead_code)]
fn _unused(_: Color) {}
