//! The open chats as a list: a section at the top of the sidebar, and the menu the strip's chevron and the chat header's
//! button open (the web's `OpenChats.tsx`; the rules are awui-view's `open_chats`). The tab strip is a way between chats,
//! so by default it shows only while there is another one to go to; with the list chosen instead (Settings → This device),
//! this section is where they are, and an unsent new chat, which exists nowhere else, is on it too.
use awui_view::open_chats::{self, OpenChatsPlace};
use rune::{Align, Color, El, GrowthSpec, Key, KeyEvent, ScrollSpec, Side, TextStyle, Transition, col, el, row, text};

use crate::tab_browser::{LiveMark, display_title, harness_ink, live_mark, state_word};
use crate::theme::srgb_mix;
use crate::ui::{self, icon, icons};
use crate::{State, theme};

/// The pref for where they are listed, and the one for the section's fold: the browser's own names.
const PLACE: &str = "openChats";
const SECTION: &str = "openChatsOpen";
/// A row of the section: a 6 px pad around the title's line, and the line under it that says where the chat runs.
const ROW_H: f32 = 47.0;
const ROW_COMPACT_H: f32 = 30.0;
const ROW_GAP: f32 = 2.0;
/// The mark's slot is the section head's glyph and its gap the head's own, so names start on one edge down the panel.
const MARK: f32 = 14.0;
const MARK_GAP: f32 = 7.0;

/// Where this window lists its open chats.
pub(crate) fn place(s: &State) -> OpenChatsPlace { OpenChatsPlace::read(s.prefs.value(PLACE).as_str()) }

pub(crate) fn choose(s: &mut State, place: OpenChatsPlace) {
    match place.word() {
        Some(word) => s.prefs.set_value(PLACE, word.into()),
        None => s.prefs.remove(PLACE),
    }
    s.tab_controls.overflow = false;
}

/// Whether the tab strip is over the chat.
pub(crate) fn strip_shown(s: &State) -> bool { open_chats::strip_shown(place(s), &s.tab_lifecycle.state, ui::narrow()) }

/// How much of the chat's column the strip takes.
pub(crate) fn strip_height(s: &State) -> f32 { if strip_shown(s) { ui::TAB_H } else { 0.0 } }

/// How tall the window's first row is, less the hairline under it: the strip, else the chat's header. A pane beside the
/// chat starts with a row of this height, so one line runs across both.
pub(crate) fn first_row_h(s: &State) -> f32 { if strip_shown(s) { ui::TAB_H } else { ui::HEADER_H - 1.0 } }

/// Whether the sidebar has the list: only while there is another chat to go to.
fn listed(s: &State) -> bool { place(s) == OpenChatsPlace::Sidebar && open_chats::has_others(&s.tab_lifecycle.state) }

/// One open chat as a list draws it.
pub(crate) struct OpenRow {
    pub key: String,
    /// Its place in the tab order, which is what opening and closing go by.
    pub index: usize,
    pub title: String,
    /// Where it runs: "alpha · Claude Code", or "Room".
    pub detail: String,
    harness_id: String,
    room: bool,
    pub draft: bool,
    pub pinned: bool,
    pub current: bool,
    mark: LiveMark,
    /// The one word at the title's end; a run says it with its ring.
    pub word: Option<&'static str>,
    /// The row's accessible name: the title, then its state in full.
    pub label: String,
}

pub(crate) fn rows(s: &State) -> Vec<OpenRow> {
    let state = &s.tab_lifecycle.state;
    state.tabs.iter().enumerate().map(|(index, tab)| {
        let harness = s.harnesses.iter().find(|h| h.id == tab.harness_id);
        let name = harness.map_or_else(|| crate::inbox::harness_name(&tab.harness_id).to_string(), |h| h.display_name.clone());
        let mark = live_mark(s, index, tab);
        let (unread, draft) = (tab.unread == Some(true), open_chats::is_draft(tab));
        let title = match display_title(tab) { title if title.is_empty() => open_chats::NEW_CHAT.into(), title => title };
        let label = match state_word(mark, unread).or(draft.then_some("Draft")) { Some(word) => format!("{title} · {word}"), None => title.clone() };
        OpenRow {
            key: tab.key.clone(),
            index,
            detail: open_chats::detail(tab, &name, harness.is_none_or(|h| h.capabilities.supports_project_folders)),
            harness_id: tab.harness_id.clone(),
            room: tab.room_id.is_some(),
            draft,
            pinned: tab.pinned == Some(true),
            current: index as i64 == state.active,
            word: match mark {
                LiveMark::Asking => Some("Needs you"),
                LiveMark::Working => None,
                LiveMark::Idle if unread => Some("Finished"),
                LiveMark::Idle => draft.then_some("Draft"),
            },
            mark,
            title,
            label,
        }
    }).collect()
}

/// What stands in front of a title: the room's glyph, the asking dot, the working ring, or the harness's dot.
fn mark(s: &State, r: &OpenRow) -> El {
    let ink = harness_ink(s, &r.harness_id);
    let face = if r.room {
        icon("open-chat-room", icons::ROOMS, 13.0, s.theme.muted)
    } else {
        match r.mark {
            LiveMark::Asking => el().size(7.0, 7.0).radius(3.5).fill(s.theme.warn),
            LiveMark::Working => {
                let ring = el().size(10.0, 10.0).radius(5.0).border(1.5, ink);
                if s.reduced { ring } else { ring.looping(crate::pulse()) }
            }
            LiveMark::Idle => el().size(7.0, 7.0).radius(3.5).fill(ink),
        }
    };
    el().size(MARK, 18.0).center().child(face)
}

/// The title's line and the line under it: the title gives way, its state word stays whole.
fn words(s: &State, r: &OpenRow, title: TextStyle, compact: bool) -> El {
    let t = &s.theme;
    let ink = match r.word {
        Some("Needs you") => srgb_mix(t.warn, t.text, 0.15),
        Some("Finished") => srgb_mix(t.accent, t.text, 0.15),
        _ => t.muted,
    };
    col().grow(1.0).min_w(0.0).gap(1.0)
        .child(row().w_full().gap(MARK_GAP).center_y()
            .child(text(r.title.clone()).font(title).color(if r.current { t.text } else { srgb_mix(t.text, t.muted, 0.12) }).truncate().grow(1.0).min_w(0.0))
            .children(r.word.map(|word| text(word).font(theme::meta_strong()).color(ink))))
        .children((!compact).then(|| text(r.detail.clone()).font(theme::subline()).color(t.muted).truncate().min_w(0.0)))
}

/// Close from the keyboard keeps the keyboard in the list, on the row that took this one's place.
fn close_from_key(s: &mut State, index: usize, tx: &mut rune::Tx) {
    s.close_tab(index);
    let tabs = &s.tab_lifecycle.state.tabs;
    if let Some(next) = tabs.get(index.min(tabs.len().saturating_sub(1))) { tx.focus(format!("open-chat-{}", next.key), true); }
}

/// The inset of the headings around the section, which its own heading and rows share: 8 in the classic sidebar
/// (`sidebar_ui::section_head`), 10 in the unified one.
fn edge(s: &State) -> f32 { if crate::unified_sidebar::enabled(s) { 10.0 } else { 8.0 } }

fn section_row(s: &State, r: &OpenRow, compact: bool, height: f32) -> El {
    let t = &s.theme;
    let (index, pinned) = (r.index, r.pinned);
    let key = format!("open-chat-{}", r.key);
    // The ✕ keeps its place in every state, so a title is cut in one place whether or not it shows.
    let shown = r.current || r.pinned || s.tab_controls.hover_tab == Some(index) || s.tab_controls.focus_tab == Some(index);
    let end_key = format!("open-chat-end-{}", r.key);
    let end = el().key(end_key.clone()).size(24.0, 24.0).radius(8.0).center().role("button").focusable(false).tab_always(shown)
        .label(format!("{} {}", if pinned { "Unpin" } else { "Close" }, r.title)).hover(t.active())
        .on_press(move |s: &mut State| if pinned { s.pin_tab(index) } else { s.close_tab(index) })
        .child(el().key("glyph").size(24.0, 24.0).center().opacity(if shown { 1.0 } else { 0.0 }).opacity_motion(theme::HOVER)
            .child(icon("path", if pinned { icons::PIN } else { icons::X }, 12.0, t.muted)));
    let line = row().key(key.clone()).w_full().h(height).pl(edge(s)).pr(edge(s) - 6.0).gap(MARK_GAP).center_y().radius(8.0)
        .role("button").label(r.label.clone()).description(r.detail.clone()).a11y_selected(r.current).focus_selected(r.current).focusable(true)
        .hover(if r.current { Color::TRANSPARENT } else { t.hover() }).focus_fill(t.active()).no_focus_ring()
        .on_hover_change(move |s: &mut State, inside: bool, _tx: &mut rune::Tx| {
            if inside { s.tab_controls.hover_tab = Some(index); } else if s.tab_controls.hover_tab == Some(index) { s.tab_controls.hover_tab = None; }
        })
        .on_focus_within_change(move |s: &mut State, within: bool, _tx: &mut rune::Tx| {
            if within { s.tab_controls.focus_tab = Some(index); } else if s.tab_controls.focus_tab == Some(index) { s.tab_controls.focus_tab = None; }
        })
        .on_key(move |s: &mut State, key: &KeyEvent, tx: &mut rune::Tx| {
            if !matches!(key.key, Key::Delete | Key::Backspace) { return false; }
            if !pinned { close_from_key(s, index, tx); }
            true
        })
        .on_button(move |s: &mut State, button, _tx: &mut rune::Tx| {
            if button != rune::PointerButton::Middle { return false; }
            if !pinned { s.close_tab(index); }
            true
        })
        .press_on_return()
        .on_press(move |s: &mut State| s.activate_tab(index))
        // The mark stands on the title's line, not between the two.
        .child(col().h_full().pt(6.0).child(mark(s, r)))
        .child(words(s, r, TextStyle::new(13.5, if r.current { 500.0 } else { 400.0 }).lh(18.0), compact))
        .child(crate::ripple::surface(end, &end_key, 8.0, t.text, 0.14, theme::PILL_PRESS));
    crate::ripple::row(line, &key, 8.0, t.text, 0.16)
        .transition(Transition::offset(0.0, 4.0).combined(Transition::opacity()))
        .transition_motion(theme::TAB_IN, theme::LEAVE)
        .transition_opacity_motion(theme::TAB_IN, theme::LEAVE)
}

/// The sidebar's section, when it has the list. It comes and goes as a body that unfurls, and folds by its own head.
pub(crate) fn section(s: &State) -> Option<El> {
    if !listed(s) { return None; }
    let t = &s.theme;
    let rows = rows(s);
    let open = s.prefs.flag_or(SECTION, true);
    // Each sidebar's headings put the chevron in their own place: after the name in the unified one, last in the classic.
    let unified = crate::unified_sidebar::enabled(s);
    let chevron = el().size(12.0, 12.0).rotate(if open { std::f32::consts::FRAC_PI_2 } else { 0.0 }).rotate_motion(theme::FOLD_TURN)
        .child(icon("open-chats-chevron", icons::CHEVRON_RIGHT, 12.0, if unified { t.muted } else { t.faint() }));
    let count = text(rows.len().to_string()).font(theme::label()).color(t.muted);
    let mut head = row().key("open-chats-head").w_full().h(crate::sidebar_ui::HEAD_H).px(edge(s)).gap(MARK_GAP).center_y().radius(8.0)
        .role("button").label(format!("Open chats, {}", rows.len())).expanded(open).focusable(true)
        .hover(t.active()).focus_fill(t.active()).no_focus_ring()
        .on_press(move |s: &mut State| s.prefs.set_flag(SECTION, !open))
        .press_on_return()
        .child(icon("open-chats-glyph", icons::CHAT, MARK, t.muted))
        .child(text("Open chats").font(theme::heading()).color(t.text_2));
    head = if unified { head.child(chevron).child(el().grow(1.0)).child(count) } else { head.child(el().grow(1.0)).child(count).child(chevron) };
    let mut body = crate::fold_give::sized(col(), open, None).key("open-chats-body").w_full().clip_rounded(8.0).fold_glide(if open { theme::SPRING } else { theme::FOLD_CLOSE });
    if open {
        let compact = crate::appearance_ui::sidebar_compact(s);
        let height = if compact { ROW_COMPACT_H } else { ROW_H };
        let mut list = col().key("open-chats-rows").w_full().gap(ROW_GAP).role("list").label("Open chats").focus_group();
        // The shown chat's face: one box that glides from row to row, as the settings rail's does.
        if let Some((at, shown)) = rows.iter().enumerate().find(|(_, r)| r.current) {
            list = list.child(el().key("open-chats-face").absolute(0.0, 0.0).w_full().h(height).radius(8.0)
                .fill(srgb_mix(t.surface_2, harness_ink(s, &shown.harness_id), 0.12))
                .offset(0.0, at as f32 * (height + ROW_GAP)).motion(theme::SPRING));
        }
        let room = rune::memo::layout_with("root", |r| r[3] * 0.4).unwrap_or(340.0).min(340.0);
        body = body.child(col().w_full()
            .transition(Transition::offset(0.0, -10.0).combined(Transition::opacity()))
            .transition_motion(theme::SPRING_ANIM, theme::LEAVE)
            .transition_opacity_motion(theme::ENTER, theme::LEAVE)
            .child(col().key("open-chats-list").w_full().max_h(room).scroll(ScrollSpec { stick_bottom: false })
                .child(list.children(rows.iter().map(|r| section_row(s, r, compact, height))))));
    }
    Some(col().key("open-chats").w_full().growth(GrowthSpec::default())
        .transition(Transition::offset(0.0, -10.0).combined(Transition::opacity()))
        .transition_motion(theme::SPRING_ANIM, theme::LEAVE)
        .transition_opacity_motion(theme::ENTER, theme::LEAVE)
        .child(head).child(body))
}

/// The header button's key, which the menu hangs from.
pub(crate) const BUTTON: &str = "open-chats-button";

/// The chat header's button for the same list, for when neither the strip nor the sidebar shows it.
pub(crate) fn header_button(s: &State) -> Option<El> {
    if !listed(s) || ui::sidebar_shown(s) { return None; }
    let t = &s.theme;
    let tabs = &s.tab_lifecycle.state.tabs;
    let asking = tabs.iter().enumerate().any(|(index, tab)| tab.room_id.is_none() && live_mark(s, index, tab) == LiveMark::Asking);
    let button = row().key(BUTTON).h(32.0).px(8.0).gap(5.0).center_y().radius(8.0).shrink_by(0.0)
        .role("button").label(format!("Open chats, {}{}", tabs.len(), if asking { ", one needs you" } else { "" }))
        .expanded(s.tab_controls.overflow).focusable(true).hover(t.hover())
        .fill(if s.tab_controls.overflow { t.active() } else { Color::TRANSPARENT }).motion(theme::SPRING)
        .on_press(|s: &mut State| {
            s.tab_controls.overflow = !s.tab_controls.overflow;
            s.tab_controls.action = None;
        })
        .child(icon("open-chats-button-glyph", icons::CHAT, 16.0, t.muted))
        .child(text(tabs.len().to_string()).font(TextStyle::new(12.0, 500.0).lh(16.0)).color(t.text_2))
        .children(asking.then(|| el().key("open-chats-asking").size(7.0, 7.0).radius(3.5).fill(t.warn)));
    Some(crate::ripple::surface(button, BUTTON, 8.0, t.text, 0.14, theme::PILL_PRESS))
}

/// How far the header button pushes what stands after it: its own width and the header's gap.
pub(crate) fn header_button_room(s: &State) -> f32 {
    if !listed(s) || ui::sidebar_shown(s) { 0.0 } else { rune::memo::layout_with(BUTTON, |r| r[2]).unwrap_or(44.0) + 8.0 }
}

/// Every open chat as a menu, hung from the strip's chevron or the header's button.
pub(crate) fn menu(s: &State) -> Option<El> {
    let strip = strip_shown(s);
    if !strip && header_button_room(s) == 0.0 { return None; }
    let t = &s.theme;
    let items = rows(s).into_iter().map(|r| {
        let (index, current) = (r.index, r.current);
        let key = format!("overflow-tab-{}", r.key);
        let line = row().key(key.clone()).w_full().px(10.0).py(6.0).gap(8.0).radius(8.0)
            .role("menuitem").label(r.label.clone()).description(r.detail.clone()).a11y_selected(current).focusable(true)
            .hover(t.hover()).fill(if current { t.hover() } else { Color::TRANSPARENT })
            .on_press(move |s: &mut State, tx: &mut rune::Tx| {
                s.activate_tab(index);
                if strip_shown(s) { tx.scroll_into_view_in("tabs-scroll", format!("tab-{index}")); } else { tx.return_focus(BUTTON, true); }
            })
            .child(mark(s, &r))
            .child(words(s, &r, TextStyle::new(13.5, 400.0).lh(18.0), false))
            .child(el().size(13.0, 18.0).center().children(current.then(|| icon("current", icons::CHECK, 13.0, t.accent))));
        crate::ripple::row(line, &key, 8.0, t.text, 0.16)
    }).collect::<Vec<_>>();
    let max_rows = rune::memo::layout_with("root", |rect| (rect[3] * 0.6).min(480.0)).unwrap_or(480.0);
    let mut menu = col().key("tab-overflow-menu").w(if ui::narrow() { (ui::window_width() - 24.0).clamp(260.0, 420.0) } else { 420.0 }).radius(12.0).px(5.0).py(6.0).gap(2.0)
        .fill(t.dock()).border(1.0, t.hairline_strong()).role("menu").label(if strip { "All tabs" } else { "Open chats" })
        .on_escape(move |s: &mut State, tx: &mut rune::Tx| {
            s.tab_controls.overflow = false;
            tx.return_focus(if strip { "tab-overflow" } else { BUTTON }, true);
        })
        .child(col().key("tab-overflow-rows").w_full().max_h(max_rows).gap(1.0).scroll(ScrollSpec { stick_bottom: false }).children(items));
    if s.base.is_some() && s.tab_lifecycle.has_closed_tab() {
        menu = menu.child(crate::tab_browser::menu_item("tabs-reopen", "Reopen closed tab", s, false).on_press(|s: &mut State| s.reopen_closed_tab()));
    }
    // `.menu-list.open-chats-menu`: pop-down on the spring, unmounted at once on close (no leave).
    Some(crate::menus_ui::anchored(menu, if strip { "tab-overflow" } else { BUTTON }, Side::Bottom, if strip { Align::End } else { Align::Start }, 4.0, false))
}
