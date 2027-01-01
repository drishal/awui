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

/// This device's own choice, else the server's `sidebar_layout`.
pub(crate) fn enabled(s: &State) -> bool {
    s.prefs.value("unifiedNavigation").as_bool().or_else(|| s.prefs.value("unifiedSessions").as_bool()).unwrap_or(s.inbox_by_default)
}
pub(crate) fn grouped(s: &State) -> bool { s.prefs.flag("inboxGrouped") }

fn active_inputs(s: &State) -> (Option<&str>, bool) {
    let active = s.session.as_ref().map(|session| session.chat_id.as_str());
    let active_id = active.and_then(|active| s.rows.iter().find(|row| row.live_chat.as_deref() == Some(active)).map(|row| row.id.as_str()));
    let active_working = s.working || s.turns.iter().any(|turn| turn.running);
    (active_id, active_working)
}

/// The active chat is fresher than an overview whose next delta is still in flight.
pub(crate) fn sections(s: &State) -> InboxSections {
    #[cfg(test)]
    SECTIONS_CALLS.with(|calls| calls.set(calls.get() + 1));
    let (active_id, active_working) = active_inputs(s);
    inbox_sections_with(&s.sessions.sessions, crate::wall_ms(), |session: &ProjectSession| {
        if Some(session.id.as_str()) == active_id {
            active_working
        } else {
            awui_view::session_groups::is_working(session.status.as_ref())
        }
    })
}

#[cfg(test)]
thread_local! {
    /// How many times one unified sidebar rebuild computes `sections`: the header's count and the
    /// list's rows share one pass, so a rebuild does one walk of every session, not two.
    pub(crate) static SECTIONS_CALLS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn fallbacks(s: &State) -> Vec<(String, String)> {
    inbox_places(&sections(s)).into_iter().map(|row| (row.id, row.place)).collect()
}

/// Everything `sections` reads to place a row, the wall clock's answer about a snooze included (`refresh_places` is
/// handed the frame clock, in seconds, which says nothing about when a snooze ends).
fn place_signature(s: &State, active_id: Option<&str>, active_working: bool, now: f64) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    active_id.hash(&mut h);
    active_working.hash(&mut h);
    for session in &s.sessions.sessions {
        session.id.hash(&mut h);
        session.updated_at.hash(&mut h);
        awui_view::session_groups::is_working(session.status.as_ref()).hash(&mut h);
        session.asking.hash(&mut h);
        session.settled.hash(&mut h);
        session.pinned.hash(&mut h);
        session.snoozed_until.hash(&mut h);
        session.snoozed_until.is_some_and(|at| at as f64 > now).hash(&mut h);
        session.archived.hash(&mut h);
        session.inbox.hash(&mut h);
        session.live_chat_id.hash(&mut h);
    }
    h.finish()
}

/// `place_signature` and `mark_signature` as last worked out, with everything that could change them.
pub(crate) struct Read {
    revision: u64,
    active: Option<String>,
    working: bool,
    /// The wall clock they were read at, and the first snooze to end after it.
    at: f64,
    until: f64,
    marks: u64,
    places: u64,
}

/// Both signatures, `(marks, places)`. They walk every listed chat and this runs on every poll, a key press and each
/// frame of a run's spinner among them, so the walk happens only when one of its inputs moved: with 900 chats it was
/// a quarter of the UI thread's time.
fn signatures(s: &mut State) -> (u64, u64) {
    let now = crate::wall_ms();
    let revision = s.sessions.revision();
    let (active, working) = active_inputs(s);
    if let Some(read) = &s.nav.unified_read {
        if read.revision == revision && read.working == working && read.active.as_deref() == active && read.at <= now && now < read.until {
            return (read.marks, read.places);
        }
    }
    #[cfg(test)]
    SIGNATURE_WALKS.with(|walks| walks.set(walks.get() + 1));
    let marks = mark_signature(&s.sessions.sessions);
    let places = place_signature(s, active, working, now);
    let until = s.sessions.sessions.iter().filter_map(|session| session.snoozed_until).map(|at| at as f64).filter(|at| *at > now).fold(f64::INFINITY, f64::min);
    let active = active.map(str::to_owned);
    s.nav.unified_read = Some(Read { revision, active, working, at: now, until, marks, places });
    (marks, places)
}

#[cfg(test)]
thread_local! {
    /// How many times `signatures` walked the whole listing.
    pub(crate) static SIGNATURE_WALKS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Update remembered identities and places, never the underlying server rows.
/// Hover focus and explicit marks share the web's holding and immediate-move rules.
pub(crate) fn refresh_places(s: &mut State, now: f64) {
    let (marks, sig) = signatures(s);
    let holding = Some(marks) == s.nav.unified_marks && (s.nav.unified_focus || s.nav.unified_hover_since.is_some_and(|since| now - since < POINTER_HOLD_SECONDS));
    if Some(sig) == s.nav.unified_sig && holding == s.nav.unified_hold {
        return;
    }
    let actual = fallbacks(s);
    if !holding {
        if actual != s.nav.unified_places {
            s.nav.unified_places = actual;
        }
    } else {
        let ordered_ids = stable_order(&s.nav.unified_places.iter().map(|(id, _)| id.clone()).collect::<Vec<_>>(), &actual.iter().map(|(id, _)| id.clone()).collect::<Vec<_>>(), holding);
        let next = held_places(&s.nav.unified_places, &actual_ids(&actual), holding);
        if next != s.nav.unified_places {
            s.nav.unified_places = ordered_ids.into_iter().filter_map(|id| next.iter().find(|(other, _)| other == &id).cloned()).collect();
        }
    }
    s.nav.unified_marks = Some(marks);
    s.nav.unified_sig = Some(sig);
    s.nav.unified_hold = holding;
}

fn actual_ids(actual: &[(String, String)]) -> Vec<awui_view::unified_navigation::InboxRowPlace> {
    actual.iter().map(|(id, place)| awui_view::unified_navigation::InboxRowPlace { id: id.clone(), place: place.clone() }).collect()
}

pub(crate) fn mark_signature(sessions: &[ProjectSession]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for session in sessions {
        if matches!(session.pinned, Some(true)) || matches!(session.settled, Some(true)) || session.snoozed_until.is_some() || matches!(session.archived, Some(true)) {
            session.id.hash(&mut h);
            session.pinned.unwrap_or(false).hash(&mut h);
            session.settled.unwrap_or(false).hash(&mut h);
            session.snoozed_until.hash(&mut h);
            session.archived.unwrap_or(false).hash(&mut h);
        }
    }
    h.finish()
}

/// The marks route confirms deliberate changes into the listing just like web props changing under a held row.
pub(crate) fn note_marks(s: &mut State, ids: &[String]) {
    s.nav.unified_places.retain(|(id, _)| !ids.contains(id));
    s.nav.unified_marks = None;
    s.nav.unified_sig = None;
    s.nav.unified_hold = false;
}

fn groups(s: &State, actual: InboxSections) -> [Vec<ProjectSession>; 6] {
    use std::collections::HashMap;
    let preferred: HashMap<&str, &str> = s.nav.unified_places.iter().map(|(id, place)| (id.as_str(), place.as_str())).collect();
    let order: HashMap<&str, usize> = s.nav.unified_places.iter().enumerate().map(|(index, (id, _))| (id.as_str(), index)).collect();
    fn place_held(placed: &mut [Vec<ProjectSession>; 6], rows: Vec<ProjectSession>, key: &str, preferred: &std::collections::HashMap<&str, &str>) {
        for session in rows {
            let target = preferred.get(session.id.as_str()).copied().unwrap_or(key);
            let slot = match target { "pinned" => 0, "needs" => 1, "working" => 2, "idle" => 4, _ => continue };
            placed[slot].push(session);
        }
    }
    let mut placed: [Vec<ProjectSession>; 6] = Default::default();
    place_held(&mut placed, actual.pinned, "pinned", &preferred);
    place_held(&mut placed, actual.needs, "needs", &preferred);
    place_held(&mut placed, actual.working, "working", &preferred);
    placed[3] = actual.done;
    place_held(&mut placed, actual.idle, "idle", &preferred);
    placed[5] = actual.snoozed;
    for rows in &mut placed { rows.sort_by_key(|session| order.get(session.id.as_str()).copied().unwrap_or(usize::MAX)); }
    // Grouping now reads the category map once, not all categories for every row.
    placed
}

/// Grouped mode puts all active rows in their project, including done rows; Snoozed keeps its own foot fold.
pub(crate) fn projected_items(s: &State) -> Vec<UnifiedItem> {
    projected_items_with(s, sections(s))
}

/// [`projected_items`] over an already-computed [`sections`]: the sidebar computes it once and
/// hands the same pass to `head_tools_with` and the list.
pub(crate) fn projected_items_with(s: &State, actual: InboxSections) -> Vec<UnifiedItem> {
    let row_of: std::collections::HashMap<&str, usize> = s.rows.iter().enumerate().map(|(index, row)| (row.id.as_str(), index)).collect();
    let row_index = |session: &ProjectSession| row_of.get(session.id.as_str()).copied();
    let [pinned, needs, working, done, idle, snoozed] = groups(s, actual);
    if grouped(s) {
        let top = [pinned, needs, working, done, idle].into_iter().flatten().collect::<Vec<_>>();
        let mut out = grouped_projects(s, &top, &row_of);
        if !snoozed.is_empty() {
            out.push(UnifiedItem::Head("Snoozed".into(), snoozed.len()));
            if !shows(s, "inboxSnoozedOpen", crate::sidebar_ui::section_open(s, "inboxSnoozedOpen")) { return out; }
            out.extend(snoozed.iter().filter_map(|session| row_index(session)).map(UnifiedItem::Session));
        }
        return out;
    }
    let separated = !pinned.is_empty() || !needs.is_empty() || !working.is_empty() || !done.is_empty();
    let mut out = Vec::new();
    for ((pref, name), rows) in crate::sidebar_ui::UNIFIED_FOLD_KEYS.into_iter().zip([pinned, needs, working, done, idle, snoozed]) {
        if rows.is_empty() || (name == "Idle" && !separated) { continue; }
        out.push(UnifiedItem::Head(name.into(), if name == "Done" { rows.len().min(s.done_limit) } else { rows.len() }));
        if !shows(s, pref, crate::sidebar_ui::section_open(s, pref)) { continue; }
        if name == "Done" {
            out.extend(rows.iter().take(s.done_limit).filter_map(|session| row_index(session)).map(UnifiedItem::Session));
            let remaining = rows.len().saturating_sub(s.done_limit).min(DONE_STEP);
            if remaining > 0 { out.push(UnifiedItem::DoneMore(remaining)); }
        } else {
            out.extend(rows.iter().filter_map(|session| row_index(session)).map(UnifiedItem::Session));
        }
    }
    out
}

fn grouped_projects(s: &State, sessions: &[ProjectSession], row_of: &std::collections::HashMap<&str, usize>) -> Vec<UnifiedItem> {
    let mut out = Vec::new();
    for project in awui_view::unified_navigation::inbox_by_project(sessions) {
        let rows = project.sessions.iter().filter_map(|session| row_of.get(session.id.as_str()).copied()).collect::<Vec<_>>();
        if rows.is_empty() { continue; }
        out.push(UnifiedItem::Project(project.workspace_id.clone(), rows.len()));
        if shows(s, &project.workspace_id, !s.nav.project_folds.contains(&project.workspace_id)) { out.extend(rows.into_iter().map(UnifiedItem::Session)); }
    }
    out
}

/// The driven fold (`fold_give`) of a section (its preference key) or a project (its id).
pub(crate) fn fold_key(id: &str) -> String { format!("inbox-fold-{id}") }

/// Whether a head's rows are listed: it is open, or its press is still rolling them up.
fn shows(s: &State, id: &str, open: bool) -> bool { open || crate::fold_give::shutting(s, &fold_key(id)) }

/// The fold a head item opens and shuts (a section's preference key, a project's id), if it is a head.
pub(crate) fn head_id(item: &UnifiedItem) -> Option<&str> {
    match item {
        UnifiedItem::Head(name, _) => crate::sidebar_ui::UNIFIED_FOLD_KEYS.iter().find(|(_, label)| label == name).map(|(pref, _)| *pref),
        UnifiedItem::Project(id, _) => Some(id),
        _ => None,
    }
}

/// How tall one item stands in the list.
pub(crate) fn item_height(s: &State, item: &UnifiedItem) -> f32 {
    if matches!(item, UnifiedItem::Session(_)) { crate::sidebar_ui::row_height(s) } else { crate::sidebar_ui::HEAD_H }
}

/// A head pressed: `toggle` folds it, and its rows unfurl or roll up on the web's clock (`Collapse.tsx`'s `within`). The
/// edge only crosses what the list shows below the head (`head`, its key), read where it stands now: over a long
/// section's whole height the spring would pass the window in a frame or two and land out of sight.
pub(crate) fn press(s: &mut State, id: &str, head: String, opening: bool, toggle: impl FnOnce(&mut State), tx: &mut rune::Tx) {
    let body = |s: &State| -> f32 {
        projected_items(s).iter().skip_while(|item| head_id(item) != Some(id)).skip(1).take_while(|item| head_id(item).is_none()).map(|item| item_height(s, item)).sum()
    };
    let before = if opening { 0.0 } else { body(s) };
    toggle(s);
    if s.reduced { return; }
    let (full, fold) = (if opening { body(s) } else { before }, fold_key(id));
    let floor = std::rc::Rc::new(std::cell::Cell::new(f32::INFINITY));
    let list_floor = floor.clone();
    tx.read_layout("sessions-list", move |_: &mut State, rect: Option<[f32; 4]>, _: &mut rune::Tx| if let Some(r) = rect { list_floor.set(r[1] + r[3]); });
    tx.read_layout(head, move |s: &mut State, rect: Option<[f32; 4]>, tx: &mut rune::Tx| {
        let seen = rect.map_or(full, |r| (floor.get() - r[1] - r[3]).clamp(0.0, full));
        crate::fold_give::start_at(s, &fold, opening, seen, tx);
    });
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
    // Under a driven fold a row is where the edge puts it: a flight of its own would trail behind.
    if s.reduced || s.gives.active() { return row; }
    let id = s.rows.get(index).map(|row| format!("inbox-row:{}", row.id)).unwrap_or_else(|| format!("inbox-row:missing-{index}"));
    row.matched(id).matched_motion(theme::SPRING_CURVE).matched_crop()
}

/// Pointer hover gets a short hold without cancelling the existing preview's own scheduling.
pub(crate) fn hover(s: &mut State, index: Option<usize>, now: f64) {
    s.nav.unified_hover_since = index.map(|_| now);
}

/// The unified header's visible count includes done sessions, but excludes the snoozed fold like the web.
pub(crate) fn head_tools(s: &State) -> El {
    head_tools_with(s, &sections(s))
}

/// [`head_tools`] over an already-computed [`sections`].
pub(crate) fn head_tools_with(s: &State, sections: &InboxSections) -> El {
    let t = &s.theme;
    let count = sections.pinned.len() + sections.needs.len() + sections.working.len() + sections.idle.len() + sections.done.len();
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
