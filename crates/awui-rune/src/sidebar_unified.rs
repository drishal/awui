//! Unified-only session projection and shared-element flight. The classic sidebar never reads this module.
//!
//! Shared logic owns identity and held placement; Rune owns each row's spring flight and input state.

use std::collections::HashSet;

use awui_view::session_groups::ProjectSession;
use awui_view::unified_navigation::{InboxSections, held_places, inbox_places, inbox_sections_with, stable_order};
use rune::{El, col, el, row, text};

use crate::{State, theme};
use crate::sidebar_ui::UnifiedItem;
use crate::ui::{icon, icons};

pub(crate) const DONE_PAGE: usize = 12;
pub(crate) const DONE_STEP: usize = awui_view::recent_view::SHOW_MORE;
const POINTER_HOLD_SECONDS: f64 = 0.65;

pub(crate) fn enabled(s: &State) -> bool { s.prefs.value("unifiedNavigation").as_bool().unwrap_or_else(|| s.prefs.flag("unifiedSessions")) }
pub(crate) fn grouped(s: &State) -> bool { s.prefs.flag("inboxGrouped") }

/// The active chat is fresher than an overview whose next delta is still in flight.
pub(crate) fn sections(s: &State) -> InboxSections {
    let active = s.session.as_ref().map(|session| session.chat_id.as_str());
    inbox_sections_with(&s.sessions.sessions, crate::wall_ms(), |session: &ProjectSession| {
        if s.rows.iter().find(|row| row.id == session.id).and_then(|row| row.live_chat.as_deref()).filter(|live| Some(*live) == active).is_some() {
            s.working || s.turns.iter().any(|turn| turn.running)
        } else {
            awui_view::session_groups::is_working(session.status.as_ref())
        }
    })
}

fn fallbacks(s: &State) -> Vec<(String, String)> {
    inbox_places(&sections(s)).into_iter().map(|row| (row.id, row.place)).collect()
}


/// Update remembered identities and places, never the underlying server rows.
/// Hover focus and explicit marks share the web's holding and immediate-move rules.
pub(crate) fn refresh_places(s: &mut State, now: f64) {
    let actual = fallbacks(s);
    let marks = mark_signature(&s.sessions.sessions);
    let holding = marks == s.nav.unified_marks && (s.nav.unified_focus || s.nav.unified_hover_since.is_some_and(|since| now - since < POINTER_HOLD_SECONDS));
    let ordered_ids = stable_order(&s.nav.unified_places.iter().map(|(id, _)| id.clone()).collect::<Vec<_>>(), &actual.iter().map(|(id, _)| id.clone()).collect::<Vec<_>>(), holding);
    let next = held_places(&s.nav.unified_places, &actual_ids(&actual), holding);
    if next != s.nav.unified_places {
        s.nav.unified_places = ordered_ids.into_iter().filter_map(|id| next.iter().find(|(other, _)| other == &id).cloned()).collect();
    }
    s.nav.unified_marks = marks;
}

fn actual_ids(actual: &[(String, String)]) -> Vec<awui_view::unified_navigation::InboxRowPlace> {
    actual.iter().map(|(id, place)| awui_view::unified_navigation::InboxRowPlace { id: id.clone(), place: place.clone() }).collect()
}

pub(crate) fn mark_signature(sessions: &[ProjectSession]) -> String {
    sessions.iter().filter(|session| matches!(session.pinned, Some(true)) || matches!(session.settled, Some(true)) || session.snoozed_until.is_some() || matches!(session.archived, Some(true)))
        .map(|session| format!("{}:{}:{}/{:?}/{:?}", session.id, session.pinned.unwrap_or(false), session.settled.unwrap_or(false), session.snoozed_until, session.archived.unwrap_or(false))).collect::<Vec<_>>().join("\0")
}

/// The marks route confirms deliberate changes into the listing just like web props changing under a held row.
pub(crate) fn note_marks(s: &mut State, ids: &[String]) {
    s.nav.unified_places.retain(|(id, _)| !ids.contains(id));
    s.nav.unified_marks.clear();
}

fn groups(s: &State) -> [Vec<ProjectSession>; 6] {
    use std::collections::HashMap;
    let actual = sections(s);
    let preferred = s.nav.unified_places.iter().map(|(id, place)| (id.clone(), place.clone())).collect::<HashMap<_, _>>();
    let actual_places = inbox_places(&actual).into_iter().map(|place| (place.id, place.place)).collect::<HashMap<_, _>>();
    let place = |id: &str| preferred.get(id).map(String::as_str).or_else(|| actual_places.get(id).map(String::as_str)).unwrap_or("idle");
    let held = |rows: &[ProjectSession], key: &str| rows.iter().filter(|session| place(&session.id) == key).cloned().collect::<Vec<_>>();
    let mut placed = [
        held(&actual.pinned, "pinned"), held(&actual.needs, "needs"), held(&actual.working, "working"), actual.done, held(&actual.idle, "idle"), actual.snoozed,
    ];
    let order = s.nav.unified_places.iter().enumerate().map(|(index, (id, _))| (id.clone(), index)).collect::<HashMap<_, _>>();
    for rows in &mut placed { rows.sort_by_key(|session| order.get(&session.id).copied().unwrap_or(usize::MAX)); }
    // Grouping now reads the category map once, not all categories for every row.
    placed
}

fn row_index(s: &State, session: &ProjectSession) -> Option<usize> {
    s.rows.iter().position(|row| row.id == session.id)
}
/// Grouped mode puts all active rows in their project, including done rows; Snoozed keeps its own foot fold.
pub(crate) fn projected_items(s: &State) -> Vec<UnifiedItem> {
    let [pinned, needs, working, done, idle, snoozed] = groups(s);
    if grouped(s) {
        let top = [pinned, needs, working, done, idle].into_iter().flatten().collect::<Vec<_>>();
        let mut out = grouped_projects(s, &top);
        if !snoozed.is_empty() {
            out.push(UnifiedItem::Head("Snoozed".into(), snoozed.len()));
            if !crate::sidebar_ui::section_open(s, "inboxSnoozedOpen") { return out; }
            out.extend(snoozed.iter().filter_map(|session| row_index(s, session)).map(UnifiedItem::Session));
        }
        return out;
    }
    let separated = !pinned.is_empty() || !needs.is_empty() || !working.is_empty() || !done.is_empty();
    let mut out = Vec::new();
    for ((pref, name), rows) in crate::sidebar_ui::UNIFIED_FOLD_KEYS.into_iter().zip([pinned, needs, working, done, idle, snoozed]) {
        if rows.is_empty() || (name == "Idle" && !separated) { continue; }
        out.push(UnifiedItem::Head(name.into(), if name == "Done" { rows.len().min(s.done_limit) } else { rows.len() }));
        if !crate::sidebar_ui::section_open(s, pref) { continue; }
        if name == "Done" {
            out.extend(rows.iter().take(s.done_limit).filter_map(|session| row_index(s, session)).map(UnifiedItem::Session));
            let remaining = rows.len().saturating_sub(s.done_limit).min(DONE_STEP);
            if remaining > 0 { out.push(UnifiedItem::DoneMore(remaining)); }
        } else {
            out.extend(rows.iter().filter_map(|session| row_index(s, session)).map(UnifiedItem::Session));
        }
    }
    out
}

fn grouped_projects(s: &State, sessions: &[ProjectSession]) -> Vec<UnifiedItem> {
    let mut out = Vec::new();
    for project in awui_view::unified_navigation::inbox_by_project(sessions) {
        let rows = project.sessions.iter().filter_map(|session| row_index(s, session)).collect::<Vec<_>>();
        if rows.is_empty() { continue; }
        out.push(UnifiedItem::Project(project.workspace_id.clone(), rows.len()));
        if !s.nav.project_folds.contains(&project.workspace_id) { out.extend(rows.into_iter().map(UnifiedItem::Session)); }
    }
    out
}

pub(crate) fn fold(s: &mut State, pref: &str) {
    let next = !crate::sidebar_ui::section_open(s, pref);
    let pref = pref.to_string();
    s.prefs.set_flag(&pref, next);
}

pub(crate) fn projects_from_prefs(s: &mut State) {
    s.nav.project_folds = match s.prefs.value("inboxFolded") {
        serde_json::Value::Array(ids) => ids.iter().filter_map(serde_json::Value::as_str).map(str::to_string).collect(),
        _ => HashSet::new(),
    };
}

pub(crate) fn toggle_project(s: &mut State, id: &str) {
    if !s.nav.project_folds.remove(id) { s.nav.project_folds.insert(id.to_string()); }
    project_folds(s);
}

fn project_folds(s: &mut State) {
    let ids = s.nav.project_folds.iter().cloned().collect::<std::collections::BTreeSet<_>>();
    // Shared with the web: even one folded project is a JSON array, never a bare string.
    s.prefs.set_value("inboxFolded", serde_json::json!(ids));
}

/// The native equivalent of `morph:inbox-row`: one identity and Rune's 0.38 s spring.
pub(crate) fn travelling(s: &State, row: El, index: usize) -> El {
    if s.reduced { return row; }
    let id = s.rows.get(index).map(|row| format!("inbox-row:{}", row.id)).unwrap_or_else(|| format!("inbox-row:missing-{index}"));
    row.matched(id).matched_motion(theme::SPRING_CURVE).matched_crop()
}

/// Pointer hover gets a short hold without cancelling the existing preview's own scheduling.
pub(crate) fn hover(s: &mut State, index: Option<usize>, now: f64) {
    s.nav.unified_hover_since = index.map(|_| now);
}

/// The unified header's visible count includes done sessions, but excludes the snoozed fold like the web.
pub(crate) fn head_tools(s: &State) -> El {
    let t = &s.theme;
    let count = { let sections = sections(s); sections.pinned.len() + sections.needs.len() + sections.working.len() + sections.idle.len() + sections.done.len() };
    row().key("unified-inbox-head").w_full().min_h(28.0).pt(6.0).pb(2.0).pl(8.0).pr(4.0).center_y()
        .on_hover_change(|s: &mut State, inside, _tx: &mut rune::Tx| { s.nav.header_hover = inside; })
        .child(row().gap(6.0).center_y().child(text("Sessions").font(rune::TextStyle::new(12.0, 600.0).lh(16.0)).color(t.muted)).child(text(count.to_string()).font(theme::label()).color(t.muted)))
        .child(el().grow(1.0))
        .child(crate::ripple::on(rune::el().key("unified-options").size(24.0, 24.0).role("button").label("Session list options").focusable(true).radius(8.0).center().hover(t.hover()).hover_motion(theme::HOVER, theme::HOVER).press_scale(theme::PILL_PRESS).press_motion(theme::PRESS_DOWN, theme::PRESS_UP).expanded(s.nav.unified_options).on_focus_change(|s: &mut State, focused, _tx: &mut rune::Tx| s.nav.options_focus = focused).on_press(|s: &mut State| s.nav.unified_options = !s.nav.unified_options)
            .child(icon("options-glyph", icons::MORE, 16.0, t.muted).opacity(if s.nav.header_hover || s.nav.options_focus || s.nav.unified_options || crate::ui::narrow() { 1.0 } else { 0.0 }).transition_opacity_motion(theme::HOVER, theme::HOVER)), "unified-options", 8.0, t.text, 0.14))
}

pub(crate) fn navigation(s: &State) -> El {
    let t = &s.theme;
    let action = |key: &'static str, glyph: crate::icons::Glyph, label: &'static str, hint: &'static str, on_press: fn(&mut State)| {
        let hint_shown = s.nav.unified_hover_row.as_deref() == Some(key);
        let r = row().key(key).role("button").label(label).focusable(true).h(if crate::ui::narrow() { 44.0 } else { 32.0 }).px(8.0).gap(8.0).radius(8.0).center_y().hover(t.active()).on_press(on_press)
            .child(icon("nav-glyph", glyph, 14.0, t.muted)).child(text(label).font(theme::small()).color(t.text_2).grow(1.0))
            .child(if crate::ui::narrow() { el() } else {
                text(hint).font(rune::TextStyle::new(11.0, 400.0).lh(16.0).mono()).color(t.muted).opacity(if hint_shown { 1.0 } else { 0.0 }).transition_opacity_motion(theme::HOVER, theme::HOVER)
            })
            .on_hover_change({let key = key.to_string(); let current = key.clone(); move |s: &mut State, inside: bool, _tx: &mut rune::Tx| {
                if inside { s.nav.unified_hover_row = Some(key.clone()); }
                else if s.nav.unified_hover_row.as_deref() == Some(current.as_str()) { s.nav.unified_hover_row = None; }
            }});
        crate::ripple::row(r, key, 8.0, t.text, 0.16)
    };
    let mut list = col().key("unified-nav").w_full().gap(1.0)
        .child(action("unified-new", icons::PLUS, "New chat", "Ctrl+N", |s| s.show_start()))
        .child(action("unified-search", icons::SEARCH, "Search sessions", "Ctrl+Shift+H", crate::browse_ui::open));
    if s.harnesses.iter().any(|h| h.id == "awui") || s.sessions.sessions.iter().any(|session| session.bot.is_some()) {
        list = list.child(action("unified-team", icons::AGENTS, "Team", "", |s| crate::team_ui::open_sidebar(s)));
    }
    list
}

pub(crate) fn empty(s: &State) -> El {
    let t = &s.theme;
    col().key("unified-empty").w_full().px(16.0).py(12.0).gap(6.0)
        .child(text("No active sessions").font(theme::heading()).color(t.text))
        .child(text("Start a chat, or open an older one with Search sessions. A session stays here while you work in it, until you settle it.").font(theme::small()).color(t.text_2).wrap())
        .child(crate::menus_ui::item(t, "unified-empty-search".into(), "Search sessions", "", false, crate::browse_ui::open))
}

pub(crate) fn options_menu(s: &State) -> El {
    let t = &s.theme;
    let mut menu = crate::menus_ui::popup(t, "unified-options-menu", "unified-options", 196.0).on_escape(|s: &mut State, _tx| s.nav.unified_options = false);
    menu = menu.child(crate::menus_ui::item(t, "inbox-group".into(), "Group by project", "", grouped(s), |s| {
        s.nav.grouped_changed_at = Some(s.now);
        s.prefs.set_value("inboxGrouped", serde_json::Value::Bool(!grouped(s)));
        s.nav.unified_options = false;
    }));
    menu = menu.child(crate::menus_ui::item(t, "inbox-select".into(), "Select sessions", "", false, |s| { s.nav.selecting = true; s.nav.unified_options = false; }));
    menu = menu.child(crate::menus_ui::item(t, "inbox-refresh".into(), "Refresh", "", false, |s| { s.refresh_listing(); s.nav.unified_options = false; }));
    menu = menu.child(crate::menus_ui::item(t, "inbox-classic".into(), "Classic sidebar", "", false, |s| {
        s.prefs.set_value("unifiedNavigation", serde_json::Value::Bool(false));
        s.nav.unified_options = false;
        crate::session_nav::choose_view(s, awui_view::sidebar_view::SidebarView::Recent);
    }));
    // `UnifiedRecentSidebar.tsx`'s `menu-list view-menu inbox-menu`: pop-down, and `pop-down-leave` as it closes.
    crate::menus_ui::anchored(menu, "unified-options", rune::Side::Bottom, rune::Align::End, 6.0, true)
}

#[cfg(test)]
mod epoch_tests {
    #[test]
    fn bounded_entry_epochs_end() {
        let mut s = crate::session_nav::SessionNav::default();
        assert_eq!(s.grouped_index(0, false, 1.0), 0.0, "an ungrouped control never delays");
        s.grouped_changed_at = Some(1.0);
        assert_eq!(s.grouped_index(0, true, 1.0), 0.0, "the first arrives at once");
        assert_eq!(s.grouped_index(3, true, 1.06), 0.06, "step four is 60ms");
        assert_eq!(s.grouped_index(15, true, 1.06), 0.06, "nothing beyond four moves");
  assert_eq!(s.grouped_index(1, true, 1.25), 0.0, "no stream update replays the batch");
    }
}
