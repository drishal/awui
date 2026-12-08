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

use std::sync::atomic::Ordering;

use crate::live;

use rune::{Align, Color, Drag, El, GrowthSpec, LineCap, Path, Phase, ScrollSpec, Shape, Side, TextEdit, TextStyle, Transition, col, el, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, Markdown, TextInput};

use crate::effort;
use crate::feed::{self, Block, DiffKind, DiffLine, GROUPS, Message, Part, RowState, SidebarItem};
use crate::theme::{self, Theme};
use crate::{Approval, EFFORT_LABELS, EFFORT_STOPS, Ripple, SCROLL_AT_MS, State, millis_now, pulse};

/// The sidebar's own width (`--sidebar-w`), the chat column's (`--chat-col`), the chat header's
/// (`--header-h`) and the tab strip's (`--tab-h`).
const SIDEBAR_W: f32 = 292.0;
pub(crate) const CHAT_COL: f32 = 960.0;
const HEADER_H: f32 = 44.0;
const TAB_H: f32 = 36.0;
/// The spike panel holds the cards from the demo spec; it is a scratch column, not an awui surface.
const SPIKE_W: f32 = 300.0;

/// awui's own 16px stroke icons, as path data (`src/web/icons.tsx`, MIT, same repository).
pub mod icons {
    pub const ARROW_UP: &str = "M8 13V3M3.75 7.25L8 3l4.25 4.25";
    pub const CHEVRON_DOWN: &str = "M4 6l4 4 4-4";
    pub const CHEVRON_RIGHT: &str = "M6 4l4 4-4 4";
    pub const PLUS: &str = "M8 3v10M3 8h10";
    pub const X: &str = "M4 4l8 8M12 4l-8 8";
    pub const SEARCH: &str = "M2.75 7a4.25 4.25 0 1 0 8.5 0 4.25 4.25 0 1 0-8.5 0M10.25 10.25l3.5 3.5";
    pub const TERMINAL: &str = "M3.75 2.75h8.5a2 2 0 0 1 2 2v6.5a2 2 0 0 1-2 2h-8.5a2 2 0 0 1-2-2v-6.5a2 2 0 0 1 2-2M4.5 6.25l2 1.75-2 1.75M8 10.25h3.25";
    pub const FILE: &str = "M4 1.75h5l3 3v9.5H4zM9 1.75v3h3M6 8h4M6 10.5h4";
    pub const BRANCH: &str = "M3 3.5a1.5 1.5 0 1 0 3 0 1.5 1.5 0 1 0-3 0M3 12.5a1.5 1.5 0 1 0 3 0 1.5 1.5 0 1 0-3 0M10 5a1.5 1.5 0 1 0 3 0 1.5 1.5 0 1 0-3 0M4.5 5v6M11.5 6.5c0 3-7 2-7 4.5";
    pub const SIDEBAR: &str = "M2.75 2.75h10.5a1 1 0 0 1 1 1v8.5a1 1 0 0 1-1 1H2.75a1 1 0 0 1-1-1v-8.5a1 1 0 0 1 1-1M6 2.75v10.5";
    pub const IMAGE: &str = "M2 2.75h12v10.5H2zM5.75 6.25a1.1 1.1 0 1 0 0-.01M2.5 11.5l3.25-3 2.5 2.25 2-1.75 3.25 2.75";
    pub const ROOMS: &str = "M2.5 3.5h11v9h-11zM5 6.5a1 1 0 1 0 0-.01M11 6.5a1 1 0 1 0 0-.01M3.5 10.5c.5-1.2 2.5-1.2 3 0M9.5 10.5c.5-1.2 2.5-1.2 3 0";
    pub const CLOCK: &str = "M2.25 8a5.75 5.75 0 1 0 11.5 0 5.75 5.75 0 1 0-11.5 0M8 4.75V8l2.25 1.5";
    pub const SETTINGS: &str = "M5.9 8a2.1 2.1 0 1 0 4.2 0 2.1 2.1 0 1 0-4.2 0M3.4 8a4.6 4.6 0 1 0 9.2 0 4.6 4.6 0 1 0-9.2 0M8 1.6v1.6M8 12.8v1.6M14.4 8h-1.6M3.2 8H1.6";
    pub const MORE: &str = "M3.5 8h.01M8 8h.01M12.5 8h.01";
    pub const EDIT: &str = "M10.5 2.5l3 3-7.75 7.75H2.75v-3zM9 4l3 3";
    pub const TOOL: &str = "M9.75 2.25a3.25 3.25 0 00-3.4 4.4L2.25 10.75v3h3l4.1-4.1a3.25 3.25 0 004.4-3.4l-2 2-2-.5-.5-2z";
    pub const FILE_PLUS: &str = "M4 1.75h5l3 3v9.5H4zM9 1.75v3h3M8 7v4.5M5.75 9.25h4.5";
    pub const FLASK: &str = "M6.25 1.75h3.5M6.75 1.75v4.5L2.9 12.4a1.2 1.2 0 001.05 1.85h8.1a1.2 1.2 0 001.05-1.85L9.25 6.25v-4.5M4.6 10h6.8";
    pub const GLOBE: &str = "M1.75 8a6.25 6.25 0 1 0 12.5 0 6.25 6.25 0 1 0-12.5 0M1.75 8h12.5M8 1.75c1.75 1.9 2.5 3.9 2.5 6.25S9.75 12.35 8 14.25C6.25 12.35 5.5 10.35 5.5 8S6.25 3.65 8 1.75z";
    pub const AGENTS: &str = "M3.75 5a2.25 2.25 0 1 0 4.5 0 2.25 2.25 0 1 0-4.5 0M1.75 13.5c.4-2.4 2.1-3.75 4.25-3.75s3.85 1.35 4.25 3.75M9.5 5.75a1.75 1.75 0 1 0 3.5 0 1.75 1.75 0 1 0-3.5 0M11.5 9.6c1.6.2 2.5 1.3 2.75 3";
    pub const PLAN: &str = "M2.75 4.25 3.75 5.25l1.75-2M2.75 8.75l1 1 1.75-2M7.5 4.25h6M7.5 8.75h6M7.5 12.75h6M3 12.75h1.5";
    pub const BRACES: &str = "M5.5 2.5H5a1.5 1.5 0 0 0-1.5 1.5v2.25L2.5 8l1 1.75V12A1.5 1.5 0 0 0 5 13.5h.5M10.5 2.5h.5A1.5 1.5 0 0 1 12.5 4v2.25L13.5 8l-1 1.75V12a1.5 1.5 0 0 1-1.5 1.5h-.5";
    pub const SPARK: &str = "M8 1.75v3M8 11.25v3M1.75 8h3M11.25 8h3M3.6 3.6l2 2M10.4 10.4l2 2M12.4 3.6l-2 2M5.6 10.4l-2 2";
    pub const RAYS: &str = "M8 1.5v3M12.6 3.4l-2.1 2.1M14.5 8h-3M12.6 12.6l-2.1-2.1M8 14.5v-3M3.4 12.6l2.1-2.1M1.5 8h3M3.4 3.4l2.1 2.1";
    pub const CHECK: &str = "M3.5 8.5l3 3 6-7";
    pub const COPY: &str = "M5.25 7a1.75 1.75 0 0 1 1.75-1.75h5A1.75 1.75 0 0 1 13.75 7v5a1.75 1.75 0 0 1-1.75 1.75H7A1.75 1.75 0 0 1 5.25 12zM10.75 5.25V3.75a1.5 1.5 0 00-1.5-1.5h-5a1.5 1.5 0 00-1.5 1.5v5a1.5 1.5 0 001.5 1.5h1.5";
    pub const UNDO: &str = "M5.5 3.25 2.75 6l2.75 2.75M2.75 6h6.5a4 4 0 0 1 0 8h-2.5";
    pub const LINK: &str = "M6.75 9.25a2.5 2.5 0 0 0 3.5 0l2-2a2.5 2.5 0 0 0-3.5-3.5l-.75.75M9.25 6.75a2.5 2.5 0 0 0-3.5 0l-2 2a2.5 2.5 0 0 0 3.5 3.5l.75-.75";
    pub const SHIELD: &str = "M8 1.75l5.25 2v4.1c0 3-2.2 5.3-5.25 6.4-3.05-1.1-5.25-3.4-5.25-6.4v-4.1z";
    pub const ALERT: &str = "M1.75 8a6.25 6.25 0 1 0 12.5 0 6.25 6.25 0 1 0-12.5 0M8 4.75v4M8 11.2v.05";
    pub const STOP: &str = "M5.75 4.25h4.5a1.5 1.5 0 0 1 1.5 1.5v4.5a1.5 1.5 0 0 1-1.5 1.5h-4.5a1.5 1.5 0 0 1-1.5-1.5v-4.5a1.5 1.5 0 0 1 1.5-1.5z";
    pub const CHEVRON_UP: &str = "M4 10l4-4 4 4";
    pub const GAUGE: &str = "M2.75 11.5a5.25 5.25 0 1 1 10.5 0M8 11.5l3-3.5";
}

pub fn view(s: &State, cx: &mut rune::Cx<State>) -> El {
    let t = &s.theme;
    let mut layer = Vec::new();
    let mut body = row()
        .key("body")
        .w_full()
        .h_full()
        .fill(t.bg)
        .child(sidebar(s))
        .child(centre(s, &mut layer));
    if s.spike_open {
        body = body.child(spike_panel(s));
    }
    let mut frame = col().key("root").w_full().h_full().fill(t.bg).child(body);
    if s.overlay {
        frame = frame.child(overlay(s, cx));
    }
    rune_kit::root(frame, layer)
}

/// A stroked vector icon in awui's 16px grid: the path is drawn, never a glyph that may be missing.
pub fn icon(key: impl Into<String>, path: &str, size: f32, color: Color) -> El {
    el()
        .key(key)
        .size(size, size)
        .child(el().shape(Shape::new().stroke_svg(path, 1.5, LineCap::Round, color)))
}

pub fn hairline(t: &Theme) -> El {
    el().w_full().h(1.0).fill(t.hairline())
}

/// awui's 28px icon button: muted, an 8px radius, a hover wash, a 16px stroked mark centred in it.
pub fn icon_button(key: impl Into<String>, path: &str, label: &str, color: Color, t: &Theme) -> El {
    el()
        .key(key)
        .role("button")
        .label(label)
        .focusable(true)
        .size(28.0, 28.0)
        .radius(8.0)
        .hover(t.hover())
        .center()
        .child(icon("glyph", path, 16.0, color))
}

/// A composer pill (`--pill-h` 32, `--r-control`, `--hover` face, 13 at the medium weight).
fn pill(key: impl Into<String>, label: &str, value: &str, chevron: bool, open: bool, t: &Theme) -> El {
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
        .child(text(value).font(theme::small()).color(t.text));
    if chevron {
        chip = chip.child(icon("chevron", icons::CHEVRON_DOWN, 12.0, t.muted));
    }
    chip
}

// ------------------------------------------------------------------ left column

fn sidebar(s: &State) -> El {
    let t = &s.theme;
    let head = row()
        .key("sidebar-head")
        .w_full()
        .h(30.0)
        .px(6.0)
        .gap(2.0)
        .center_y()
        .child(icon("awui-mark", icons::CHEVRON_DOWN, 12.0, t.muted))
        .child(text("awui").font(theme::title()).color(t.text))
        .child(el().grow(1.0))
        .child(icon_button("new-chat-button", icons::PLUS, "New chat", t.muted, t).on_press(|_: &mut State| {}))
        .child(
            icon_button("spike-toggle", icons::SIDEBAR, "Toggle the spike panel (F9)", if s.spike_open { t.accent } else { t.muted }, t)
                .on_press(|s: &mut State| s.spike_open = !s.spike_open),
        );

    let new_chat = row()
        .key("new-chat")
        .w_full()
        .h(32.0)
        .px(10.0)
        .gap(9.0)
        .radius(8.0)
        .center_y()
        .role("button")
        .label("New chat")
        .focusable(true)
        .hover(t.hover())
        .on_press(|s: &mut State| {
            s.messages = feed::seed_transcript();
            let (paused, no_stream) = (s.player.paused, s.player.no_stream);
            s.player = feed::Player::new();
            s.player.paused = paused;
            s.player.no_stream = no_stream;
            s.flown = false;
        })
        .child(icon("new-chat-glyph", icons::PLUS, 14.0, t.accent))
        .child(text("New chat").font(theme::small()).color(t.text_2));

    let search = row()
        .key("search-sessions")
        .w_full()
        .h(32.0)
        .px(8.0)
        .gap(8.0)
        .radius(8.0)
        .center_y()
        .role("button")
        .label("Search sessions")
        .focusable(true)
        .fill(t.hover())
        .hover(t.active())
        .child(icon("search-glyph", icons::SEARCH, 14.0, t.muted))
        .child(text("Search sessions").font(theme::small()).color(t.muted))
        .child(el().grow(1.0))
        .child(text("Recent").font(theme::label()).color(t.muted))
        .child(icon("recent-chevron", icons::CHEVRON_DOWN, 12.0, t.muted));

    let team = row()
        .key("team")
        .w_full()
        .h(32.0)
        .px(10.0)
        .gap(9.0)
        .radius(8.0)
        .center_y()
        .role("button")
        .label("Team")
        .focusable(true)
        .hover(t.hover())
        .child(icon("team-glyph", icons::ROOMS, 14.0, t.muted))
        .child(text("Team").font(theme::small()).color(t.text_2));

    let sessions_head = row()
        .key("sessions-head")
        .w_full()
        .h(28.0)
        .px(10.0)
        .center_y()
        .child(text("SESSIONS").font(theme::label()).color(t.muted))
        .child(el().grow(1.0))
        .child(text(format!("{}", s.rows.len())).font(theme::label()).color(t.faint()));

    // One virtual list holds the heads and the rows together, so a folded group keeps its head.
    //
    // It is also one roving focus group (`El::focus_group`), which is what keeps 300 rows from
    // being 300 Tab stops: Tab lands on the group once, ↑/↓ walk its heads and rows with Home and
    // End at either end, and no wrapping. Rune spends one Tab stop per focus group, so a stop per
    // group of rows would need three separate lists; this list is deliberately one scroller, so
    // the whole list is one stop and fewer than asked, never more. The group's role is `list`
    // because that is what tells Rune to rove on ↑/↓ only and to stop at the ends, as awui's
    // sidebar does. The items are still focusable and pressable, so the keyboard keeps the heads'
    // disclosure: Enter or Space on a focused head runs its own `on_press`, which folds the group.
    let count = s.items.len();
    let list = col()
        .key("sessions-list")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec { stick_bottom: false })
        .child(
            col().key("sessions-rows")
                .w_full()
                .growth(GrowthSpec::default())
                .role("list")
                .label("Sessions")
                .focus_group()
                .virtual_rows(
                    count,
                    54.0,
                    |s: &State, i| match s.items.get(i) {
                        Some(SidebarItem::GroupHead { group, .. }) => format!("head-{group}").into(),
                        Some(SidebarItem::Session(row)) => format!("session-{row}").into(),
                        None => format!("none-{i}").into(),
                    },
                    |s: &State, i| match s.items.get(i).copied() {
                        Some(SidebarItem::GroupHead { group, count }) => group_head(s, i, group, count),
                        Some(SidebarItem::Session(row)) => session_row(s, i, row),
                        None => el(),
                    },
                ),
        );

    let footer = row()
        .key("sidebar-foot")
        .w_full()
        .h(34.0)
        .px(10.0)
        .gap(4.0)
        .center_y()
        .child(icon("usage-glyph", icons::CLOCK, 14.0, t.muted))
        .child(text("Usage").font(theme::small()).color(t.muted))
        .child(el().grow(1.0))
        .child(icon_button("history", icons::GAUGE, "Usage report", t.muted, t))
        .child(icon_button("settings", icons::SETTINGS, "Settings", t.muted, t));

    col()
        .key("sidebar")
        .w(SIDEBAR_W)
        .h_full()
        .fill(t.surface)
        .padding(12.0)
        .gap(6.0)
        .child(head)
        .child(new_chat)
        .child(search)
        .child(team)
        .child(el().w_full().h(6.0))
        .child(sessions_head)
        .child(list)
        .child(hairline(t))
        .child(footer)
}

/// A group's head: its chevron, its name and how many sessions it holds. Pressing it folds the
/// group, by pointer or by Enter or Space while the list's roving group has the keyboard on it.
fn group_head(s: &State, i: usize, group: usize, count: usize) -> El {
    let t = &s.theme;
    let name = GROUPS.get(group).copied().unwrap_or("Sessions");
    let folded = s.folded.get(group).copied().unwrap_or(false);
    row()
        .key(format!("group-{i}"))
        .w_full()
        .h(28.0)
        .px(10.0)
        .gap(6.0)
        .center_y()
        .role("button")
        .label(format!("{name} sessions, {count}"))
        .expanded(!folded)
        .focusable(true)
        // An item of a list focus group draws no default ring (Rune reserves the ring for
        // controls outside lists), so the head states its own keyboard focus with a fill. It is
        // a fill, not a ring: a ring would sit outside this full-width head and be clipped to
        // its top and bottom edges by the list's scroller.
        .focus_fill(t.active())
        .no_focus_ring()
        .child(
            el()
                .size(12.0, 12.0)
                .rotate(if folded { 0.0 } else { 90f32.to_radians() })
                .motion(theme::SPRING)
                .child(icon("group-chevron", icons::CHEVRON_RIGHT, 12.0, t.faint())),
        )
        .child(text(name).font(theme::label()).color(t.muted))
        .child(el().grow(1.0))
        .child(text(format!("{count}")).font(theme::label()).color(t.faint()))
        .on_press(move |s: &mut State| s.toggle_fold(group))
}

/// One session row: its title and time on the first line, its harness and subject on the second.
/// It is an item of the list's roving focus group, not a Tab stop of its own.
fn session_row(s: &State, i: usize, index: usize) -> El {
    let t = &s.theme;
    let Some(r) = s.rows.get(index) else {
        return el();
    };
    let (dot, status) = match r.state {
        RowState::Working => (t.accent, "working"),
        RowState::Asking => (t.warn, "needs you"),
        RowState::Done => (t.ok, "done"),
        RowState::Idle => (t.muted.alpha(0.55), "idle"),
    };
    let mut mark = el().size(7.0, 7.0).radius(3.5).fill(dot);
    if r.state == RowState::Working {
        mark = mark.looping(pulse());
    }
    row()
        .key(format!("session-{i}"))
        .w_full()
        .h(54.0)
        .px(10.0)
        .gap(9.0)
        .radius(8.0)
        .hover(t.hover())
        .role("button")
        .label(format!("{} — {}, {}", r.title, r.subtitle, status))
        .focusable(true)
        // Same focus statement as a group head's: the list's focus group suppresses the default
        // ring on its items, and a row shows keyboard focus as the active wash instead.
        .focus_fill(t.active())
        .no_focus_ring()
        .on_press(|_: &mut State| {})
        .child(mark)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(
                    row()
                        .w_full()
                        .child(text(r.title.as_str()).font(theme::row_title()).color(t.text).truncate())
                        .child(el().grow(1.0))
                        .child(text(r.time.as_str()).font(theme::label()).color(t.muted)),
                )
                .child(
                    text(format!("{} · {}", r.harness, r.subtitle))
                        .font(theme::label())
                        .color(t.muted)
                        .truncate(),
                ),
        )
}

// ------------------------------------------------------------- centre column

fn centre(s: &State, layer: &mut Vec<El>) -> El {
    col()
        .key("centre")
        .grow(1.0)
        .h_full()
        .min_w(0.0)
        .items_center()
        .child(tab_strip(s))
        .child(chat_header(s))
        .child(transcript(s))
        .child(composer(s, layer))
}

/// The open chats as tabs: the shown one takes the page's colour and an accent underline.
fn tab_strip(s: &State) -> El {
    let t = &s.theme;
    // The tabs are the open chats: a live screen names the server's sessions, the demo names
    // its own three. The first is the one on screen.
    let mut strip = row().key("tab-list").h(TAB_H).fill(t.surface);
    for (i, title) in s.tabs.iter().enumerate() {
        if i > 0 {
            strip = strip.child(el().w(1.0).h(TAB_H).fill(t.hairline()));
        }
        strip = strip.child(tab(s, i, title, i == 0));
    }
    col()
        .key("tab-strip-wrap")
        .w_full()
        .child(
            row()
                .key("tabs")
                .h(TAB_H)
                .child(strip)
                .child(
                    row()
                        .key("tab-new")
                        .h(TAB_H)
                        .px(8.0)
                        .center_y()
                        .child(icon_button("tab-new-button", icons::PLUS, "New tab", t.muted, t)),
                ),
        )
        .child(el().w_full().h(1.0).fill(t.hairline()))
}

fn tab(s: &State, i: usize, title: &str, close: bool) -> El {
    let t = &s.theme;
    let active = s.active_tab == i;
    let mut body = row()
        .key(format!("tab-{i}"))
        .w(220.0)
        .h(TAB_H)
        .pl(12.0)
        .pr(10.0)
        .gap(7.0)
        .center_y()
        .role("button")
        .label(title)
        .focusable(true)
        .expanded(active)
        .fill(if active { t.bg } else { Color::TRANSPARENT })
        .hover(if active { t.bg } else { t.hover() })
        .on_press(move |s: &mut State| s.active_tab = i)
        .child(el().size(7.0, 7.0).radius(3.5).fill(if active { t.accent } else { t.muted.alpha(0.6) }))
        .child(text(title).font(theme::small()).color(if active { t.text } else { t.muted }).truncate())
        .child(el().grow(1.0));
    if close {
        body = body.child(icon("tab-close", icons::X, 12.0, if active { t.muted } else { t.faint() }));
    }
    if active {
        // The shown tab's accent underline, two pixels along its own bottom edge.
        body = body.child(el().absolute(0.0, TAB_H - 2.0).w_full().h(2.0).fill(t.accent));
    }
    body
}

/// The harness the screen's chat runs, as the chip beside its state names it: the row's own
/// harness when a server is read, and the demo's `pi` otherwise.
fn harness_label(s: &State) -> &str {
    match (s.live.is_some(), s.rows.first()) {
        (true, Some(row)) => crate::live::harness_name(row.harness),
        _ => "pi",
    }
}

/// The breadcrumb header: the project, the session's name, its state and the toolbar.
fn chat_header(s: &State) -> El {
    let t = &s.theme;
    // The header names the chat on screen: the active tab, which is the newest session when a
    // server is read. Its state is that session's, so the dot and the word agree with its row.
    let title = s.tabs.first().map(String::as_str).unwrap_or("");
    let state = match (s.live.is_some(), s.rows.first()) {
        (true, Some(row)) => row.state,
        _ => RowState::Done,
    };
    let (dot, status) = match state {
        RowState::Working => (t.accent, "Working"),
        RowState::Asking => (t.warn, "Needs you"),
        RowState::Done => (t.ok, "Done"),
        RowState::Idle => (t.muted.alpha(0.55), "Idle"),
    };
    let crumb = row()
        .key("breadcrumb")
        .gap(7.0)
        .center_y()
        .min_w(0.0)
        .child(text("awui").font(theme::small()).color(t.muted))
        .child(text("/").font(theme::small()).color(t.faint()))
        .child(text(title).font(theme::row_title()).color(t.text).truncate())
        .child(
            row()
                .key("state")
                .gap(5.0)
                .center_y()
                .child(el().size(6.0, 6.0).radius(3.0).fill(dot))
                .child(text(status).font(theme::label()).color(t.muted)),
        )
        .child(
            row()
                .key("harness-chip")
                .h(20.0)
                .px(7.0)
                .radius(6.0)
                .center_y()
                .fill(t.accent.alpha(0.14))
                .child(text(harness_label(s)).font(theme::label()).color(t.accent)),
        );

    let review = row()
        .key("review-chip")
        .h(28.0)
        .px(9.0)
        .gap(6.0)
        .radius(8.0)
        .center_y()
        .role("button")
        .label("Review, 2 files")
        .focusable(true)
        .fill(t.accent.alpha(0.10))
        .border(1.0, t.accent.alpha(0.45))
        .hover(t.accent.alpha(0.18))
        .child(icon("review-glyph", icons::EDIT, 13.0, t.accent))
        .child(text("Review").font(theme::label()).color(t.accent))
        .child(text("2").font(theme::label()).color(t.accent.alpha(0.8)));

    row()
        .key("chat-header")
        .w_full()
        .h(HEADER_H)
        .px(12.0)
        .gap(8.0)
        .center_y()
        .child(crumb)
        .child(el().grow(1.0))
        .child(review)
        .child(icon_button("files", icons::FILE, "Files", t.muted, t))
        .child(icon_button("terminal", icons::TERMINAL, "Terminal", t.muted, t))
        .child(icon_button("git", icons::BRANCH, "Git", t.muted, t))
        .child(icon_button("find", icons::SEARCH, "Find in chat", t.muted, t))
        .child(icon_button("more", icons::MORE, "More", t.muted, t))
        .child(el().w_full().absolute(0.0, HEADER_H - 1.0).h(1.0).fill(t.hairline()))
}

/// Only a chat long enough for the rail earns one: the web client's own threshold.
const RAIL_MIN_PROMPTS: usize = 3;

/// One prompt's rail entry: the first line worth naming it, its markdown marks stripped because
/// the label is drawn as plain text (`chapters.ts`'s `chapterLabel`).
fn rail_label(prompt: &str) -> String {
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

/// The turn rail: a thin column of ticks for a long chat, one per prompt, the newest lit.
fn turn_rail(s: &State) -> El {
    let t = &s.theme;
    let prompts: Vec<&Message> = s.messages.iter().filter(|m| m.user).collect();
    // The web rail is the chat column's right gutter, centred vertically with 4 px gaps
    // (`conversation.css`: absolute, right 8px, top 50%, translateY(-50%), gap 4px).
    // `.rail-mark` is a 26 px column ending at the tick's right edge; the marks stack on 12 px
    // rows with a 4 px gap.
    let mut rail = col().key("turn-rail").w(26.0).h_full().gap(4.0).items_start().justify_center().pr(4.0);
    let last = prompts.len().saturating_sub(1);
    for (at, message) in prompts.iter().enumerate() {
        let label = rail_label(&user_text(message));
        // A tick, not a dot: `.rail-tick` is 12x3 and grows to 18 wide when it is the active
        // turn (`conversation.css`).
        let active = at == last;
        let width = if active { 18.0 } else { 12.0 };
        rail = rail.child(
            el()
                .key(format!("rail-{at}"))
                .w(width)
                .h(3.0)
                .radius(2.0)
                .role("button")
                .label(format!("Turn {}: {label}", at + 1))
                .fill(if active { t.accent } else { t.hairline() }),
        );
    }
    rail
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
    let name = harness_label(s);
    let heading = if s.live.is_some() && name == "awui" {
        "Ask anything".to_string()
    } else {
        format!("What should {name} work on?")
    };
    let mut col = col()
        .key("start-screen")
        .w_full()
        .max_w(CHAT_COL)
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

fn transcript(s: &State) -> El {
    if !s.turns.is_empty() {
        return real_transcript(s);
    }
    let mut turns = col().key("turns").w_full().max_w(CHAT_COL).gap(26.0).growth(GrowthSpec::default());
    for (i, m) in s.messages.iter().enumerate() {
        let streaming = s.player.target() == Some(m.id) && !m.user;
        turns = turns.child(message(s, i, m, streaming));
    }
    if s.flown {
        turns = turns.child(queued_bubble(s));
    }
    // An empty tail row, so `stick_bottom` lands the last line clear of the composer's edge.
    turns = turns.child(el().key("transcript-tail").w_full().h(8.0));

    if s.messages.is_empty() {
        return el().w_full().grow(1.0).min_h(0.0).items_center().child(start_screen(s));
    }
    let prompts = s.messages.iter().filter(|m| m.user).count();
    let rail = prompts >= RAIL_MIN_PROMPTS;

    let scroll = col()
        .key("transcript")
        .w_full()
        .max_w(CHAT_COL)
        .grow(1.0)
        .min_h(0.0)
        .px(20.0)
        .pt(24.0)
        .items_center()
        .scroll(ScrollSpec::stick_bottom())
        .on_scroll_offset(|_pos| {
            SCROLL_AT_MS.store(millis_now(), Ordering::Relaxed);
        })
        .child(turns);

    if !rail {
        return el().w_full().grow(1.0).min_h(0.0).items_center().child(scroll);
    }
    // The rail sits outside the scroller, so it does not scroll away — the closest Rune has to
    // the web's absolutely placed rail in the conversation's right gutter. Centring the pair
    // keeps the column where it was and puts the rail just beside it.
    row()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .items_center()
        .child(scroll)
        .child(turn_rail(s))
}

/// The chat drawn from the view model (`chat_ui`), in the same scroller and with the same rail.
fn real_transcript(s: &State) -> El {
    let scroll = col()
        .key("transcript")
        .w_full()
        .max_w(CHAT_COL)
        .grow(1.0)
        .min_h(0.0)
        .px(20.0)
        .pt(24.0)
        .items_center()
        .scroll(ScrollSpec::stick_bottom())
        .on_scroll_offset(|_pos| {
            SCROLL_AT_MS.store(millis_now(), Ordering::Relaxed);
        })
        .child(crate::chat_ui::turns(s));
    // A column, so the scroller's `grow` is a share of a bounded height and it clips to it.
    col().w_full().grow(1.0).min_h(0.0).items_center().child(scroll)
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
                    .child(text(text_src.as_str()).font(theme::body()).color(t.text).wrap())
                    .transition(Transition::offset(0.0, 6.0).combined(Transition::opacity()))
                    .transition_motion(theme::ENTER, theme::LEAVE),
            )
            .transition(Transition::offset(0.0, 6.0).combined(Transition::opacity()))
            .transition_motion(theme::ENTER, theme::LEAVE);
    }

    let mut body = col().key(format!("msg-{i}")).w_full().gap(12.0);
    for (j, part) in m.parts.iter().enumerate() {
        body = match part {
            Part::Markdown(src) => body.child(markdown_part(s, i, j, src, streaming && j + 1 == m.parts.len())),
            Part::Diff(lines) => body.child(diff_block(s, lines)),
        };
    }
    col()
        .key(format!("turn-{i}"))
        .w_full()
        .gap(10.0)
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
/// panel and a pipe table as a table. While the answer streams, the line still being typed is plain
/// text under the last complete block, so an unfinished block never redraws the ones above it.
pub fn markdown_part(s: &State, i: usize, j: usize, src: &str, streaming: bool) -> El {
    let t = &s.theme;
    let (blocks, tail) = feed::blocks(src, streaming);
    let mut body = col().w_full().gap(10.0);
    for (k, block) in blocks.iter().enumerate() {
        body = body.child(match block {
            Block::Prose(source) => Markdown::new(source.as_str())
                .selectable(true)
                .reveal(if streaming { 0.18 } else { 0.0 })
                .build(&s.kit)
                .key(format!("md-{i}-{j}-{k}")),
            Block::Code { lang, lines } => code_panel(s, format!("code-{i}-{j}-{k}"), lang, lines),
            Block::Table { head, rows } => table_block(s, format!("table-{i}-{j}-{k}"), head, rows),
        });
    }
    if !tail.is_empty() {
        body = body.child(
            text(tail.as_str())
                .key(format!("tail-{i}-{j}"))
                .font(theme::body())
                .color(t.text)
                .wrap(),
        );
    }
    body
}

/// A fenced block as awui draws it: a rounded dark panel, the language in its header and a line
/// number beside every line.
fn code_panel(s: &State, key: String, lang: &str, lines: &[String]) -> El {
    let t = &s.theme;
    let label = if lang.is_empty() { "code".to_string() } else { lang.to_string() };
    let mut panel = col()
        .key(key)
        .w_full()
        .radius(10.0)
        .clip_rounded(10.0)
        .fill(t.code_bg())
        .border(1.0, t.hairline())
        .child(
            row()
                .key("code-head")
                .w_full()
                .h(30.0)
                .px(12.0)
                .center_y()
                .child(text(label).font(theme::mono_small()).color(t.muted))
                .child(el().grow(1.0))
                .child(text(format!("{} lines", lines.len())).font(theme::mono_small()).color(t.faint())),
        )
        .child(hairline(t));
    for (n, line) in lines.iter().enumerate() {
        panel = panel.child(
            row()
                .key(format!("code-line-{n}"))
                .w_full()
                .px(12.0)
                .gap(12.0)
                .child(
                    el().w(18.0).child(
                        text(format!("{}", n + 1))
                            .font(theme::mono_small())
                            .color(t.faint()),
                    ),
                )
                .child(text(line.as_str()).font(theme::mono()).color(t.text_2).truncate()),
        );
    }
    panel.child(el().w_full().h(8.0))
}

/// A pipe table: a tinted label band over its rules, then one row per record.
fn table_block(s: &State, key: String, head: &[String], rows: &[Vec<String>]) -> El {
    let t = &s.theme;
    let mut header = row().key("table-head").w_full().h(32.0).fill(t.code_bg());
    for cell in head {
        header = header.child(
            row()
                .grow(1.0)
                .px(10.0)
                .center_y()
                .child(text(cell.to_uppercase()).font(TextStyle::new(11.0, 700.0)).color(t.muted)),
        );
    }
    let mut table = col()
        .key(key)
        .w_full()
        .radius(10.0)
        .clip_rounded(10.0)
        .fill(t.card())
        .border(1.0, t.hairline())
        .child(header)
        .child(el().w_full().h(2.0).fill(t.hairline_strong()));
    for (n, cells) in rows.iter().enumerate() {
        let mut line = row().key(format!("table-row-{n}")).w_full().h(32.0);
        for cell in cells {
            line = line.child(
                row()
                    .grow(1.0)
                    .px(10.0)
                    .center_y()
                    .child(text(cell.as_str()).font(theme::small()).color(t.text_2).truncate()),
            );
        }
        table = table.child(line);
        if n + 1 < rows.len() {
            table = table.child(hairline(t));
        }
    }
    table
}

/// The transcript's tool row: one collapsed line per run ("Worked for 2s · Used 9 tools") whose
/// body unfolds on awui's spring.
fn tool_row(s: &State, i: usize) -> El {
    let t = &s.theme;
    let open = s.tool_open;
    let head = row()
        .w_full()
        .h(40.0)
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
                .motion(theme::SPRING)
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
        .radius(10.0)
        .clip_rounded(10.0)
        .fill(t.card())
        .border(1.0, t.hairline())
        .child(head);
    if open {
        let body = col()
            .key("tool-body")
            .w_full()
            .px(10.0)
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

/// The composer: a glass card at the bottom of the chat column, awui's own height, pills and the one
/// solid control on the row.
fn composer(s: &State, layer: &mut Vec<El>) -> El {
    let t = &s.theme;
    let sigma = s.blur_sigma();
    // The solid tier is opaque when there is no blur, so text never shows through it.
    let glass = if sigma > 0.0 { t.dock().alpha(0.92) } else { t.dock() };

    let field = TextInput::new(&s.draft)
        .label("Message")
        .plain()
        .width(None)
        .placeholder("Message the agent…")
        .on_edit(|s: &mut State| &mut s.draft)
        .on_submit(|s: &mut State, tx: &mut rune::Tx| {
            send(s, tx);
        })
        .build(&s.kit)
        .key("composer-input");

    let send_btn = el()
        .key("composer-send")
        .role("button")
        .label("Send")
        .focusable(true)
        .size(40.0, 40.0)
        .radius(20.0)
        .fill(t.accent)
        .motion(theme::PRESS)
        .press_scale(0.94)
        .on_drag(|s: &mut State, d: &mut Drag, _: &mut rune::Tx| {
            if d.phase == Phase::Down {
                s.ripple = Some(Ripple { x: d.x, y: d.y, at: s.now });
            }
        })
        .on_press_tx(|s: &mut State, tx: &mut rune::Tx| send(s, tx))
        .center()
        .child(icon("send-arrow", icons::ARROW_UP, 16.0, t.accent_fg));

    // The agent, model and effort pills, then the context figure and the send.
    let bar = row()
        .key("composer-bar")
        .w_full()
        .h(40.0)
        .gap(6.0)
        .center_y()
        .child(icon_button("attach", icons::IMAGE, "Attach images", t.muted, t))
        .child(
            pill("agent-chip", "Agent for this chat", "awui", true, false, t).on_press(|_: &mut State| {}),
        )
        .child(
            pill("model-chip", "Model", "deepseek-v4.1-flash", true, s.menu_open, t)
                .on_press(|s: &mut State| s.menu_open = !s.menu_open),
        )
        .child(pill("effort-chip", "Effort", "Max", true, false, t).on_press(|_: &mut State| {}))
        .child(pill("permission-chip", "Permission mode", "Ask first", true, false, t).on_press(|_: &mut State| {}))
        .child(el().grow(1.0))
        .child(
            row()
                .key("context-figure")
                .gap(6.0)
                .center_y()
                .child(icon("context-glyph", icons::GAUGE, 13.0, t.muted))
                .child(text("25%").font(theme::label()).color(t.muted)),
        )
        .child(send_btn);

    let mut actions = row().key("composer-actions").gap(6.0).center_y();
    if s.ripple.is_some() {
        actions = actions.child(ripple_dot(s));
    }
    layer.push(actions);

    // Only one side of a matched pair is mounted: the pill in the dock before it flies, the bubble in
    // the transcript after, so Rune morphs one into the other instead of crossfading.
    let queued = if s.flown {
        row()
            .key("queue-ghost")
            .px(10.0)
            .py(4.0)
            .radius(9.0)
            .child(text("queued · in the transcript").font(theme::label()).color(t.muted))
    } else {
        el()
            .key("queue-pill")
            .matched("queue-pill")
            .matched_motion(theme::SPRING_ANIM)
            .role("button")
            .label("Queued prompt: the blur keeps flickering")
            .focusable(true)
            .px(10.0)
            .py(4.0)
            .radius(9.0)
            .fill(t.accent.alpha(0.14))
            .hover(t.accent.alpha(0.22))
            .on_press(|s: &mut State| s.flown = true)
            .child(text("queued · the blur keeps flickering").font(theme::label()).color(t.accent))
    };
    let queue = row()
        .key("queue-row")
        .w_full()
        .gap(8.0)
        .center_y()
        .justify_between()
        .child(
            row()
                .gap(8.0)
                .center_y()
                .child(queued)
                .child(
                    text(if sigma > 0.0 { "blur 12px" } else { "no blur · streaming" })
                        .font(theme::label())
                        .color(if sigma > 0.0 { t.muted } else { t.warn }),
                ),
        )
        .child(model_menu(s, layer));

    let card = col()
        .key("composer-card")
        .w_full()
        .max_w(CHAT_COL)
        .gap(6.0)
        .padding(12.0)
        .radius(24.0)
        .fill(glass)
        .backdrop_blur(sigma)
        .border(1.0, t.hairline())
        .motion(theme::SPRING)
        .child(queue)
        .child(field)
        .child(bar);

    let mut dock = col()
        .key("dock")
        .w_full()
        .px(20.0)
        .pb(14.0)
        .pt(6.0)
        .items_center();
    // A request waiting on a person sits over the composer, where the reference puts it: the
    // answer is the next thing they do, so it is never a panel away. A chat that has said
    // nothing has no requests, so the start screen keeps the composer alone.
    for r in &s.requests {
        dock = dock.child(crate::chat_ui::request_card(s, r)).child(el().h(8.0));
    }
    if s.turns.is_empty() && !s.approvals.is_empty() && !s.messages.is_empty() {
        dock = dock.child(approvals_card(s));
    }
    dock.child(card)
}

fn ripple_dot(s: &State) -> El {
    let t = &s.theme;
    let Some(r) = s.ripple else {
        return el();
    };
    let p = (((s.now - r.at) / 0.45) as f32).clamp(0.0, 1.0);
    let d = 12.0 + 46.0 * p;
    el()
        .key("ripple")
        .absolute(r.x - d / 2.0, r.y - d / 2.0)
        .size(d, d)
        .radius(d / 2.0)
        .fill(t.accent.alpha(0.28 * (1.0 - p)))
}

/// The model menu, anchored above its pill. Only the pill's own press opens it; Escape closes it.
fn model_menu(s: &State, layer: &mut Vec<El>) -> El {
    let t = &s.theme;
    if !s.menu_open {
        return el().key("model-anchor");
    }
    let mut menu = col()
        .key("model-menu")
        .anchored("model-chip", Side::Top, Align::End, 6.0)
        .w(220.0)
        .padding(6.0)
        .gap(2.0)
        .radius(12.0)
        .fill(t.raised())
        .border(1.0, t.hairline())
        .shadow(16.0, 24.0, t.bg.alpha(0.5))
        .on_escape(|s: &mut State, _tx: &mut rune::Tx| s.menu_open = false)
        .transition(Transition::scale(0.96).combined(Transition::opacity()))
        .transition_motion(theme::SPRING_ANIM, theme::LEAVE);
    for (i, (id, note)) in [
        ("deepseek-v4.1-flash", "fast, cheap"),
        ("opus-4.6", "deep reasoning"),
        ("sonnet-4.6", "balanced"),
        ("local-qwen", "on device"),
    ]
    .iter()
    .enumerate()
    {
        let current = *id == s.model;
        menu = menu.child(
            row()
                .key(format!("model-{i}"))
                .w_full()
                .px(9.0)
                .py(6.0)
                .gap(8.0)
                .radius(8.0)
                .center_y()
                .justify_between()
                .fill(if current { t.accent.alpha(0.16) } else { Color::TRANSPARENT })
                .hover(t.hover())
                .role("menuitem")
                .label(*id)
                .focusable(true)
                .on_press(move |s: &mut State| {
                    s.model = id;
                    s.menu_open = false;
                })
                .child(text(*id).font(theme::body_medium()).color(if current { t.accent } else { t.text }))
                .child(text(*note).font(theme::label()).color(t.muted)),
        );
    }
    layer.push(menu);
    el().key("model-menu-anchor")
}

fn send(s: &mut State, tx: &mut rune::Tx) {
    let draft = s.draft.text.trim().to_string();
    if draft.is_empty() {
        return;
    }
    // A live screen sends to the real chat: the server accepts it and streams the answer,
    // which this demo does not subscribe to yet. The prompt is drawn either way, and a
    // refusal is said out loud rather than swallowed.
    if let Some((base, chat_id)) = s.live.clone() {
        match live::send_prompt(&base, &chat_id, &draft) {
            Ok(()) => {}
            Err(error) => eprintln!("awui: send to {chat_id}: {error}"),
        }
        feed::push_capped(&mut s.messages, Message::prompt(&draft));
        s.draft = TextEdit::new("");
        s.draft.focused = true;
        return;
    }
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
        .motion(theme::SPRING)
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
fn liquid_card(s: &State) -> El {
    let t = &s.theme;
    let pct = (s.progress * 100.0).round();
    let track = el()
        .key("bar-track")
        .w_full()
        .h(12.0)
        .radius(6.0)
        .clip_rounded(6.0)
        .fill(t.surface_2)
        .child(
            el()
                .key("bar-fill")
                .h_full()
                .w_frac(s.progress.clamp(0.0, 1.0))
                .radius(6.0)
                .fill(t.accent)
                .motion(theme::SPRING)
                .width_leads()
                .child(
                    el()
                        .key("bar-meniscus")
                        .absolute(-0.0, -2.0)
                        .w(3.0)
                        .h(16.0)
                        .radius(2.0)
                        .fill(t.info.alpha(0.8)),
                ),
        );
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

/// The effort slider: the ported liquid engine, five stops, drag or click to move.
const TRACK_W: f32 = 264.0;

fn effort_card(s: &State) -> El {
    let t = &s.theme;
    let width = TRACK_W;
    let cy = 15.0;
    let g = effort::geometry(&s.effort, &EFFORT_STOPS, width, cy);
    let label = EFFORT_LABELS[s.effort_last_stop.min(4)];

    let mut stops = row().key("effort-stops").w_full().h(30.0).items_center();
    for (i, stop) in EFFORT_STOPS.iter().enumerate() {
        let wet = g.wet.get(i).copied().unwrap_or(false);
        stops = stops.child(
            el()
                .absolute(stop - 3.0, cy - 3.0)
                .size(6.0, 6.0)
                .radius(3.0)
                .fill(if wet { t.accent } else { t.muted.alpha(0.5) }),
        );
    }

    let mut liquid = el()
        .key("effort-liquid")
        .w(width)
        .h(30.0)
        .clip_rounded(15.0)
        .child(el().absolute(0.0, cy - 3.0).w(width).h(6.0).radius(3.0).fill(t.surface_2))
        .child(stops);
    liquid = liquid.child(
        el()
            .key("effort-wash")
            .absolute(0.0, 0.0)
            .w(width)
            .h(30.0)
            .shape(
                Shape::new()
                    .fill_path(&Path::from_svg(&g.wash_body), t.accent.alpha(0.22))
                    .stroke_path(&Path::from_svg(&g.wash_rim), 1.5, LineCap::Round, t.accent),
            ),
    );
    if !g.neck.is_empty() {
        liquid = liquid.child(
            el()
                .key("effort-neck")
                .absolute(0.0, 0.0)
                .w(width)
                .h(30.0)
                .shape(Shape::new().fill_path(&Path::from_svg(&g.neck), t.accent)),
        );
    }
    liquid = liquid.child(
        el()
            .key("effort-bead")
            .absolute(s.effort.thumb.x - 10.0 * g.sx, cy - 10.0 * g.sy)
            .size(20.0 * g.sx, 20.0 * g.sy)
            .radius(10.0)
            .fill(t.text)
            .shadow(8.0, 16.0, t.bg.alpha(0.55)),
    );

    let hit = el()
        .key("effort-hit")
        .w(width)
        .h(30.0)
        .role("slider")
        .label("Effort")
        .focusable(true)
        .range_value(s.effort_last_stop as f64, 0.0, 4.0)
        .range_step(1.0f64)
        .on_drag(|s: &mut State, d: &mut Drag, _: &mut rune::Tx| {
            let x = d.x.clamp(0.0, TRACK_W);
            let stop = nearest_stop(x);
            match d.phase {
                Phase::Down => {
                    s.effort_dragging = true;
                    s.effort.from = s.effort_last_stop;
                }
                Phase::Up => {
                    s.effort_dragging = false;
                    s.effort.from = s.effort_last_stop;
                    s.effort.target = EFFORT_STOPS[stop];
                    s.effort.armed = true;
                    s.effort_last_stop = stop;
                    return;
                }
                Phase::Move => {}
            }
            s.effort.target = x;
            // While the pointer holds the bead, the bead follows the pointer directly.
            s.effort.thumb.x = x;
            s.effort.thumb.v = 0.0;
            s.effort_last_stop = stop;
        })
        .on_key(|s: &mut State, key: &rune::KeyEvent, _: &mut rune::Tx| {
            let step = match key.key {
                rune::Key::Left => -1i32,
                rune::Key::Right => 1,
                _ => return false,
            };
            let next = (s.effort_last_stop as i32 + step).clamp(0, 4) as usize;
            if next != s.effort_last_stop {
                s.effort.from = s.effort_last_stop;
                s.effort_last_stop = next;
                s.effort.target = EFFORT_STOPS[next];
                s.effort.armed = true;
            }
            true
        })
        .child(liquid)
        .child(opacity_label(t, label, width));

    col()
        .key("effort-card")
        .w_full()
        .radius(10.0)
        .padding(12.0)
        .gap(10.0)
        .fill(t.card())
        .border(1.0, t.hairline())
        .child(card_head(t, "Effort", label))
        .child(el().w_full().h(34.0).child(hit))
}

fn opacity_label(t: &Theme, label: &str, width: f32) -> El {
    row()
        .key("effort-labels")
        .absolute(0.0, 26.0)
        .w(width)
        .justify_between()
        .child(text("none").font(theme::label()).color(t.faint()))
        .child(text(label).font(theme::label()).color(t.accent))
        .child(text("max").font(theme::label()).color(t.faint()))
}

fn nearest_stop(x: f32) -> usize {
    let mut best = (f32::MAX, 0);
    for (i, stop) in EFFORT_STOPS.iter().enumerate() {
        let d = (x - stop).abs();
        if d < best.0 {
            best = (d, i);
        }
    }
    best.1
}

/// Three approval cards; Approve or Deny takes one out and the rest glide up.
fn approvals_card(s: &State) -> El {
    let t = &s.theme;
    let mut card = col()
        .key("approvals")
        .w_full()
        .max_w(CHAT_COL)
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

/// Approve or deny one request. A live request is answered on the server, and the row stays
/// until the stream says the request is settled; the demo's own rows just leave.
fn answer(s: &mut State, id: u32, approve: bool) {
    let live = s
        .approvals
        .iter()
        .find(|a| a.id == id)
        .and_then(|a| a.live.clone());
    if let Some((request_id, approved, denied)) = live {
        if let Some((base, chat_id)) = s.live.clone() {
            let body = if approve { approved } else { denied };
            match live::answer(&base, &chat_id, &request_id, &body) {
                Ok(()) => {}
                Err(error) => eprintln!("awui: answer {request_id}: {error}"),
            }
        }
    }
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
        .child(
            Button::new("Deny")
                .variant(ButtonVariant::Ghost)
                .control_size(ControlSize::Small)
                .on_press(move |s: &mut State| answer(s, id, false))
                .build(&s.kit),
        )
        .child(
            Button::new("Approve")
                .variant(ButtonVariant::Contrast)
                .control_size(ControlSize::Small)
                .on_press(move |s: &mut State| answer(s, id, true))
                .build(&s.kit),
        )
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
    let (w, _) = cx.window_size();
    let scale = s.scale_hint;
    let stats = &s.stats;
    let refresh = stats.refresh_hz.map(|hz| format!("{hz:.0} Hz")).unwrap_or_else(|| "refresh ?".into());
    let physical = format!("{:.0}×{:.0} pt · {:.0}×{:.0} px", w, cx.window_size().1, w * scale, cx.window_size().1 * scale);
    let lines = [
        format!("{:.0} fps  ·  {}  ·  scale {scale:.2}", stats.avg_fps, refresh),
        format!("p50 {:.1}  p95 {:.1}  max {:.1} ms", stats.p50_ms, stats.p95_ms, stats.max_ms),
        format!("missed {}  ·  {}", stats.missed, physical),
        format!(
            "{}  ·  {}",
            if s.player.paused { "stream paused (F10)" } else { "streaming" },
            if s.reduced { "reduced motion (F11)" } else { "motion on (F11)" }
        ),
    ];
    let mut panel = col()
        .key("overlay")
        // Below the tab strip and the chat header, over the transcript's top-right corner: the
        // header's own toolbar stays reachable while the HUD is on.
        .absolute((w - if s.spike_open { SPIKE_W } else { 0.0 } - 244.0).max(8.0), HEADER_H + TAB_H + 8.0)
        .w(236.0)
        .padding(8.0)
        .gap(2.0)
        .radius(8.0)
        .fill(t.card().alpha(0.94))
        .border(1.0, t.hairline());
    for (i, line) in lines.iter().enumerate() {
        panel = panel.child(
            text(line.as_str())
                .key(format!("overlay-line-{i}"))
                .font(theme::mono_small())
                .color(if i == 0 { t.text } else { t.text_2 }),
        );
    }
    panel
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
