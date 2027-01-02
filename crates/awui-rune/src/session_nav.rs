//! Session-management state, kept apart from the live transcript and its composer. The same
//! authoritative overview feeds the unified inbox, Recent and Projects, never three copies of it.
//! Requests carry a generation so a late search, preview, or mark answer cannot overwrite newer state.

use std::collections::HashSet;
use std::time::Duration;
use awui_api::{SessionMarkChange, SessionMarkState};
use awui_view::recent_view::{RECENT_PAGE, RecentRow, recent_rows};
use awui_view::session_groups::{GroupOptions, ProjectSession, SessionsOverview};
use awui_view::sidebar_filter::{HideContext, HideGroup, QuickFilter, apply_hidden, apply_quick, hide_counts, quick_counts};
use awui_view::sidebar_view::SidebarView;
use rune::TextEdit;
use crate::unified_sidebar;
use crate::{State, local_offset_ms, wall_ms};

pub const FILTER_KEY: &str = "sidebarFilter";
pub const HIDE_KEY: &str = "sidebarHide";
pub const VIEW_KEY: &str = "sidebarView";
/// The web's saved classic harness (`App.tsx` `"harness"`); unified sessions stay cross-harness.
pub const HARNESS_KEY: &str = "harness";
pub const PROJECT_KEY: &str = "sidebarFocusProject";
/// Project search draws this many matches at a time (the web's `WINDOW`); stepping onto the
/// last drawn row, or the Show-more button, draws the next window.
pub const SEARCH_WINDOW: usize = 80;

pub enum Reply {
    Search { seq: u64, result: Result<awui_api::ChatSearch, String> },
    ProjectSearch { seq: u64, result: Result<awui_api::ProjectSearch, String> },
    /// `undo` is each session's mark state from before the change (the web's `before`, restored
    /// with `replace`); `toast` is the change's notice text, present only on a fresh mark call.
    Marks { seq: u64, ids: Vec<String>, undo: Vec<(String, SessionMarkChange)>, toast: Option<String>, result: Result<std::collections::BTreeMap<String, SessionMarkState>, String> },
    Order { seq: u64, key: String, before: Option<Vec<String>>, result: Result<Vec<String>, String> },
    Preview { key: String, result: Result<Option<awui_view::session_preview::SessionPreview>, String> },
    Resume { result: Result<String, String> },
    /// The latest full limit window's reset (`limitResetAt`), read when a snooze fold first opens.
    Limits(Option<i64>),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Scope { Sessions, Project }
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SearchMode { Titles, Messages }

pub struct SessionNav {
    pub browse: bool,
    /// The classic sidebar's local title query, kept separate from the Browse sheet's `text`.
    pub query: rune::TextEdit,
    pub scope: Scope,
    pub text: TextEdit,
    pub mode: SearchMode,
    pub filters: awui_view::unified_navigation::SessionBrowserFilters,
    /// The busy one of the four inline selects (changing a select never opens two menus).
    pub browse_filter: Option<String>,
    pub case_sensitive: bool,
    pub selected: usize,
    pub search_at: f64,
    pub results: Vec<ProjectSession>,
    pub hits: Vec<awui_api::ChatSearchResult>,
    pub matches: Vec<awui_api::ProjectSearchMatch>,
    /// How many project matches the dialog currently draws (the web's `shown`).
    pub shown: usize,
    /// The project query the drawn matches answer, and the one last sent: while they differ the
    /// list is stale and picking from it would mislead (the web's `result.q`).
    pub sent_query: String,
    pub answered_query: String,
    pub truncated: bool,
    pub unavailable: usize,
    pub busy: bool,
    pub error: Option<String>,
    pub seq: u64,
    pub sent_seq: u64,
    pub answered_seq: u64,
    pub filters_open: bool,
    pub view: SidebarView,
    pub harness: String,
    pub harness_menu: bool,
    pub view_menu: bool,
    pub unified_options: bool,
    /// Timestamp of the user's last Group by project choice for bounded arrival painting.
    pub grouped_changed_at: Option<f64>,
    pub header_hover: bool,
    pub options_focus: bool,
    pub unified_hover_row: Option<String>,
    pub quick: Option<QuickFilter>,
    pub hide: Vec<HideGroup>,
    pub project_focus: Option<String>,
    pub project_folds: HashSet<String>,
    /// The unified list's held row identities and their displayed categories, compared by id.
    pub unified_places: Vec<(String, String)>,
    /// Hover delay protects the pointer from live status moves without suspending its preview clock.
    pub unified_hover_since: Option<f64>,
    /// Keyboard focus anywhere in the unified panel pins displayed places until focus leaves it.
    pub unified_focus: bool,
    /// The deliberate-mark signature whose last update took effect immediately.
    pub unified_marks: Option<u64>,
    /// The place-input signature and hold state last folded into `unified_places`.
    pub unified_sig: Option<u64>,
    pub unified_hold: bool,
    /// The signatures above as last read, and what they stay true for (`sidebar_unified::signatures`).
    pub unified_read: Option<crate::unified_sidebar::Read>,
    pub recent_page: usize,
    pub row_menu: Option<usize>,
    pub selection: HashSet<String>,
    pub selecting: bool,
    pub copy_notice: Option<String>,
    pub previews: Vec<(String, Option<awui_view::session_preview::SessionPreview>)>,
    /// Preview keys with a fetch in flight, so resting the pointer on one row queues one fetch, not one per enter.
    pub preview_pending: Vec<String>,
    pub hover: Option<usize>,
    /// The row whose ⋯ button has keyboard focus: it shows then, as the web's `:has(:focus-visible)` shows it.
    pub more_focus: Option<usize>,
    pub marks_seq: u64,
    pub busy_ids: HashSet<String>,
    pub order_seq: u64,
    /// The row whose snooze fold is open (its session id); the fold follows the menu it opened in.
    pub snooze_open_for: Option<String>,
    /// The session the custom "Snooze until" dialog is open for.
    pub snooze_dialog: Option<String>,
    /// The dialog's datetime-local value, and its past-time refusal.
    pub snooze_value: TextEdit,
    pub snooze_error: Option<String>,
    /// The latest full limit window's reset, once read; the fold's "Until the limit resets" row.
    pub snooze_reset: Option<i64>,
    pub snooze_limits_tried: bool,
}

impl Default for SessionNav {
    fn default() -> Self {
        Self { browse: false, scope: Scope::Sessions, text: TextEdit::new(""), query: TextEdit::new(""), mode: SearchMode::Titles, filters: awui_view::unified_navigation::empty_browser_filters(), browse_filter: None, case_sensitive: false, selected: 0, search_at: 0.0, results: Vec::new(), hits: Vec::new(), matches: Vec::new(), shown: SEARCH_WINDOW, sent_query: String::new(), answered_query: String::new(), truncated: false, unavailable: 0, busy: false, error: None, seq: 0, sent_seq: 0, answered_seq: 0, filters_open: false, view: SidebarView::Recent, harness: "pi".into(), harness_menu: false, view_menu: false, unified_options: false, grouped_changed_at: None, header_hover: false, options_focus: false, unified_hover_row: None, quick: None, hide: Vec::new(), project_focus: None, project_folds: HashSet::new(), unified_places: Vec::new(), unified_hover_since: None, unified_focus: false, unified_marks: None, unified_sig: None, unified_hold: false, unified_read: None, recent_page: RECENT_PAGE, row_menu: None, selection: HashSet::new(), selecting: false, copy_notice: None, previews: Vec::new(), preview_pending: Vec::new(), hover: None, more_focus: None, marks_seq: 0, busy_ids: HashSet::new(), order_seq: 0, snooze_open_for: None, snooze_dialog: None, snooze_value: TextEdit::new(""), snooze_error: None, snooze_reset: None, snooze_limits_tried: false }
    }
}

/// Every list mode reads this filtered view; only the original server answer is authoritative.
pub fn filtered(s: &State) -> SessionsOverview {
    let ctx = HideContext { now: wall_ms(), checkouts: s.sessions.checkouts.clone(), ..Default::default() };
    let quick = if s.nav.quick.is_some() { apply_quick(&s.sessions, s.nav.quick, wall_ms(), local_offset_ms()) } else { s.sessions.clone() };
    if s.nav.hide.is_empty() { quick } else { apply_hidden(&quick, &s.nav.hide, &ctx) }
}

/// The filtered overview without cloning it when neither a quick filter nor a hide rule is set.
pub fn filtered_ref(s: &State) -> std::borrow::Cow<'_, SessionsOverview> {
    if s.nav.quick.is_none() && s.nav.hide.is_empty() {
        std::borrow::Cow::Borrowed(&s.sessions)
    } else {
        std::borrow::Cow::Owned(filtered(s))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ListItem { Group(usize, usize), Session(usize), Project { id: String, count: usize, current: bool, heading: bool }, ProjectDate(String), ProjectMore(usize), RecentDivider { key: String, label: String, count: usize, shown: usize, folded: bool }, ShowMore(usize), Tail }

/// The classic sidebar's list and the tail counts it draws, from one filtered overview.
pub struct SidebarModel {
    pub items: Vec<ListItem>,
    pub counts: awui_view::session_groups::PlaceCounts,
}

/// Ordinary rows keep their original indices, so `open_row` and mark actions retain session identity.
pub fn items(s: &State) -> Vec<ListItem> {
    sidebar_model(s).items
}

pub fn sidebar_model(s: &State) -> SidebarModel {
    // Each listed session finds its row through one index, not a scan of every row: with ~700
    // sessions the scans (and a re-filtered overview per row in the classic list) made this
    // quadratic, and it runs on every redraw. Classic lists carry every session, including those
    // the unified inbox excludes; their project/status subline must come from the complete model.
    let mut row_of: std::collections::HashMap<&str, usize> = std::collections::HashMap::with_capacity(s.rows.len());
    for (index, row) in s.rows.iter().enumerate() { row_of.entry(row.id.as_str()).or_insert(index); }
    let row_index = |id: &str| row_of.get(id).copied();
    if unified_sidebar::enabled(s) && s.nav.project_focus.is_none() && s.nav.quick.is_none() && s.remote.filter.is_none() && s.nav.hide.is_empty() && s.nav.query.text.is_empty() {
        let items = s.items.iter().filter_map(|item| match *item {
            crate::inbox::SidebarItem::GroupHead { group: group_index, count } => Some(ListItem::Group(group_index, count)),
            crate::inbox::SidebarItem::Session(inbox_row) => { let row = s.inbox.rows.get(inbox_row)?; row_index(&row.id).map(ListItem::Session) }
        }).collect();
        return SidebarModel { items, counts: Default::default() };
    }
    let mut out = Vec::new();
    if s.nav.view == SidebarView::Recent {
        let opts = GroupOptions { query: s.nav.query.text.clone(), ..group_options(s) };
        let filtered = filtered_ref(s);
        // Classic Recent draws Needs you, Working and Pinned ahead of the ordinary dated page.
        // `sidebarSections` returns no attention lists during a title search. Searching only
        // narrows the ordinary page; prepending Needs you / Working / Pinned here would resurrect
        // rows the query missed and leave their empty headings behind.
        let sections = awui_view::session_groups::sidebar_sections(&filtered, &opts);
        let counts = sections.counts.clone();
        for (index, sessions) in [(1, sections.needs), (2, sections.working), (0, sections.pinned)] {
            if sessions.is_empty() { continue; }
            out.push(ListItem::Group(index, sessions.len()));
            if !s.folded[index] {
                out.extend(sessions.iter().filter_map(|session| row_index(&session.id).map(ListItem::Session)));
            }
        }
        let page = recent_page(s, &filtered, &opts);
        let folded = folded_days(s);
        for row in page.rows {
            match row {
                RecentRow::Divider { key, label, count, shown } => { let folded = folded.contains(&key); out.push(ListItem::RecentDivider { key, label, count, shown, folded }) }
                RecentRow::Session { s: session, .. } => if let Some(row) = row_index(&session.id) { out.push(ListItem::Session(row)); }
            }
        }
        let hidden = page.hidden;
        if hidden > 0 { out.push(ListItem::ShowMore(hidden)); }
        if s.nav.quick.is_none() && s.remote.filter.is_none() && s.nav.project_focus.is_none() && s.nav.query.text.trim().is_empty() { out.push(ListItem::Tail); }
        return SidebarModel { items: out, counts };
    }
    if s.nav.view == SidebarView::Projects {
        out.extend(project_rows(s));
    } else {
        let full = crate::inbox::inbox_for(&s.sessions, crate::wall_ms(), s.remote.filter.as_deref());
        let listed = &full;
        let shown = filtered_ref(s);
        let shown: std::collections::HashSet<&str> = shown.sessions.iter().map(|session| session.id.as_str()).collect();
        for (index, section) in listed.sections.iter().enumerate() {
            let rows = section.iter().filter(|index| s.rows.get(**index).is_some_and(|row| shown.contains(row.id.as_str()))).collect::<Vec<_>>();
            if rows.is_empty() { continue; }
            out.push(ListItem::Group(index, rows.len()));
            if !s.folded[index] { out.extend(rows.into_iter().map(|index| ListItem::Session(*index))); }
        }
    }
    SidebarModel { items: out, counts: Default::default() }
}

impl SessionNav {
    pub fn grouped_index(&self, position: usize, grouping: bool, now: f64) -> f32 {
        if !grouping || self.grouped_changed_at.is_none() { return 0.0; }
        if now - self.grouped_changed_at.unwrap_or(f64::NEG_INFINITY) > 0.24 { return 0.0; }
        (position.min(3) as f32 * 0.02).max(0.0)
    }
}

pub fn view_name(s: &State) -> &'static str {
    if s.team.sidebar { "Team" } else { match s.nav.view { SidebarView::Recent => "Recent", SidebarView::Projects => "Projects", SidebarView::Team => "Team" } }
}

/// Current-project focus is a filter, never a switch to another project's chat.
pub fn current_project(s: &State) -> Option<String> {
    let index = s.open_row?;
    let workspace = s.rows.get(index)?.workspace.clone();
    (!workspace.is_empty()).then_some(workspace)
}

pub fn open(s: &mut State, scope: Scope) {
    s.nav.browse = true;
    s.nav.scope = scope;
    s.nav.text = TextEdit::new("");
    s.nav.text.focused = true;
    s.nav.results.clear();
    s.nav.hits.clear();
    s.nav.matches.clear();
    s.nav.shown = SEARCH_WINDOW;
    s.nav.sent_query.clear();
    s.nav.answered_query.clear();
    s.nav.unavailable = 0;
    s.nav.error = None;
    s.nav.selected = 0;
    s.nav.busy = false;
    s.nav.seq = s.nav.seq.wrapping_add(1);
    s.draft.focused = false;
}

pub fn close(s: &mut State) {
    s.nav.browse = false;
    s.nav.busy = false;
    s.nav.seq = s.nav.seq.wrapping_add(1);
    s.draft.focused = true;
}

pub fn edit(s: &mut State) {
    s.nav.selected = 0;
    s.nav.shown = SEARCH_WINDOW;
    s.nav.seq = s.nav.seq.wrapping_add(1);
    s.nav.busy = search_wanted(s);
    s.nav.search_at = crate::millis_now() as f64 / 1000.0 + 0.220;
    s.nav.error = None;
}

pub fn search_wanted(s: &State) -> bool {
    // Both searches wait for two characters (the web's project search minimum).
    match s.nav.scope { Scope::Project => s.nav.text.text.trim().chars().count() >= 2, Scope::Sessions => s.nav.mode == SearchMode::Messages && s.nav.text.text.trim().chars().count() >= 2 }
}

/// No more than one search thread is in flight: each keypress replaces its generation.
pub fn request_search(s: &mut State) {
    if s.nav.browse && s.nav.scope == Scope::Sessions && s.nav.mode == SearchMode::Titles {
        s.nav.results = titles(s);
        s.nav.hits = s.nav.results.iter().map(|session| awui_api::ChatSearchResult { session: serde_json::to_value(session).unwrap_or(serde_json::Value::Null), hits: vec![], more: 0, content_available: None }).collect();
        s.nav.answered_seq = s.nav.seq;
        s.nav.sent_seq = s.nav.seq;
        return;
    }
    if !search_wanted(s) || s.nav.sent_seq == s.nav.seq { return; }
    let Some(base) = s.base.clone() else {
        // Fixtures use only their visible sessions; no invented server hits.
        s.nav.sent_seq = s.nav.seq;
        let query = s.nav.text.text.to_lowercase();
        let out = s.sessions.sessions.iter().filter(|session| session.title.to_lowercase().contains(&query)).take(60).cloned().collect::<Vec<_>>();
        s.nav.results = out;
        s.nav.hits = s.nav.results.iter().map(|session| awui_api::ChatSearchResult { session: serde_json::to_value(session).unwrap_or(serde_json::Value::Null), hits: vec![], more: 0, content_available: None }).collect();
        s.nav.busy = false;
        s.nav.answered_seq = s.nav.seq;
        return;
    };
    s.nav.sent_seq = s.nav.seq;
    let seq = s.nav.seq;
    let query = s.nav.text.text.trim().to_string();
    s.nav.sent_query = query.clone();
    let scope = s.nav.scope;
    let sensitive = s.nav.case_sensitive;
    let filters = s.nav.filters.clone();
    let workspace = s.session.as_ref().and_then(|session| session.file_client()).map(|(_, workspace)| workspace);
    let tx = s.nav_reply_tx.clone();
    std::thread::spawn(move || {
        let reply = awui_client::Client::new(base).map_err(|error| error.to_string()).and_then(|client| match scope {
            Scope::Sessions => client.search_sessions(&query, filters.harness_id.as_deref()).map_err(|error| error.to_string()).map(|answer| Reply::Search { seq, result: Ok(answer) }),
            Scope::Project => client.search_project(&workspace.unwrap_or_default(), &query, sensitive).map_err(|error| error.to_string()).map(|answer| Reply::ProjectSearch { seq, result: Ok(answer) }),
        });
        let reply = match reply { Ok(reply) => reply, Err(error) if scope == Scope::Sessions => Reply::Search { seq, result: Err(error) }, Err(error) => Reply::ProjectSearch { seq, result: Err(error) } };
        let _ = tx.send(reply);
    });
}

/// The drawn project matches answer an older query (the web's `stale`): picking one would mislead.
pub fn project_stale(s: &State) -> bool {
    s.nav.scope == Scope::Project && !s.nav.answered_query.is_empty() && s.nav.answered_query != s.nav.text.text.trim()
}

/// How many project matches the dialog draws now: the window, held inside the answer.
pub fn project_visible(s: &State) -> usize { s.nav.shown.min(s.nav.matches.len()) }

/// Draw the next window of project matches (the web's Show-more button, and stepping off the last drawn row).
pub fn project_show_more(s: &mut State) { s.nav.shown = s.nav.shown.saturating_add(SEARCH_WINDOW); }

/// Put match `index` into the message as `@path:line` and close (the web's `pick`).
pub fn mention_match(s: &mut State, index: usize) {
    if !s.nav.browse || project_stale(s) { return; }
    let Some(found) = s.nav.matches.get(index) else { return };
    let mention = format!("@{}:{}", found.path, found.line);
    close(s);
    s.add_to_draft(&mention);
    s.draft.set_caret(s.draft.text.len());
}

/// Open match `index` in the file viewer at its line (the web's Alt+Enter and path-button paths).
pub fn open_match(s: &mut State, index: usize) {
    if !s.nav.browse || project_stale(s) { return; }
    let Some(found) = s.nav.matches.get(index).cloned() else { return };
    close(s);
    s.read_file_at(&found.path, found.line);
}

pub fn key(s: &mut State, key: &rune::KeyEvent, tx: &mut rune::Tx) -> bool {
    if !s.nav.browse { return false; }
    match key.key {
        rune::Key::Down => {
            if s.nav.scope == Scope::Project {
                let visible = project_visible(s);
                s.nav.selected = (s.nav.selected + 1).min(visible.saturating_sub(1));
                if visible > 0 && s.nav.selected == visible - 1 && s.nav.shown < s.nav.matches.len() { project_show_more(s); }
            } else {
                let max = s.nav.results.len();
                s.nav.selected = (s.nav.selected + 1).min(max.saturating_sub(1));
            }
            true
        },
        rune::Key::Up => { s.nav.selected = s.nav.selected.saturating_sub(1); true },
        rune::Key::Enter => {
            // Project search: Enter mentions the line, Alt+Enter opens it (the web's split).
            if s.nav.scope == Scope::Project {
                if key.mods.alt { open_match(s, s.nav.selected); } else { mention_match(s, s.nav.selected); }
            } else {
                select(s, key.mods.ctrl || key.mods.cmd);
            }
            true
        },
        _ => { let _ = tx; false },
    }
}

/// Apply the same polling clock to all sidebar async requests; 220 ms matches the browser Browse field.
pub fn poll(s: &mut State, t: f64, tx: &mut rune::Tx) -> bool {
    let mut changed = false;
    let replies = s.nav_reply.as_ref().map(|rx| rx.try_iter().collect::<Vec<_>>()).unwrap_or_default();
    for reply in replies { apply(s, reply); changed = true; }
    if s.nav.busy || s.nav.answered_seq != s.nav.sent_seq || !s.nav.busy_ids.is_empty() { tx.wake_after(Duration::from_millis(16)); }
    if s.nav.browse && t >= s.nav.search_at && s.nav.sent_seq != s.nav.seq { request_search(s); changed = true; }
    // A preview's answer draws a card: without this it waited for whatever frame came next.
    if !s.nav.preview_pending.is_empty() { crate::wake_again(tx, Duration::from_millis(33)); }
    if s.nav.browse && s.nav.sent_seq != s.nav.answered_seq { tx.wake_after(Duration::from_millis(16)); }
    if let Some(command) = s.pending_copy.take() { copy_result(s, &command, tx); changed = true; }
    changed
}

pub fn retain_tab(s: &mut State, session: &ProjectSession) {
    if session.live_chat_id.is_some() && !s.tab_ids.contains(&session.id) { s.tab_ids.push(session.id.clone()); }
}

pub fn select(s: &mut State, new_tab: bool) {
    match s.nav.scope {
        Scope::Project => mention_match(s, s.nav.selected),
        Scope::Sessions => {
            let Some(session) = s.nav.results.get(s.nav.selected).cloned() else { return };
            let index = s.rows.iter().position(|row| row.id == session.id);
            close(s);
            if let Some(index) = index {
                if new_tab { retain_tab(s, &session); }
                s.open_row(index);
            } else if let Some(live) = session.live_chat_id.clone() {
                if new_tab { retain_tab(s, &session); }
                s.open_work_chat(&live);
            } else {
                let shown = SessionNav::session_as_row(s, &session);
                s.rows.push(shown);
                let index = s.rows.len() - 1;
                if new_tab { retain_tab(s, &session); }
                s.open_row(index);
            }
        }
    }
}

impl SessionNav {
    fn session_as_row(s: &State, session: &ProjectSession) -> crate::feed::Row {
        let project = s.sessions.workspaces.iter().find(|workspace| workspace.id == session.workspace_id).map(|workspace| workspace.name.clone()).unwrap_or_else(|| session.workspace_id.clone());
        crate::feed::Row { title: session.title.clone(), subtitle: project, time: String::new(), state: crate::feed::RowState::Idle, harness: session.harness_id.clone(), id: session.id.clone(), live_chat: session.live_chat_id.clone(), workspace: session.workspace_id.clone(), harness_id: session.harness_id.clone(), handover: session.handover.unwrap_or(false), computer: session.computer.clone(), detail: Some(session.clone()) }
    }
    #[cfg(test)]
    pub(crate) fn test_row(s: &State, session: &ProjectSession) -> crate::feed::Row { Self::session_as_row(s, session) }
}

/// The classic local query follows the web's immediate title-only narrowing.
pub fn edit_query(s: &mut State) { set_query(s, s.nav.query.text.clone()); }

/// Enter falls through to the full-text form only when the title query has no local matches.
pub fn no_local_matches(s: &State) -> bool {
    awui_view::session_groups::visible_sessions(&filtered_ref(s), &group_options(s)).is_empty()
}

pub fn set_query(s: &mut State, query: String) {
    s.nav.query.text = query;
    s.nav.recent_page = RECENT_PAGE;
}

pub fn search_everywhere(s: &mut State) {
    let query = s.nav.query.text.clone();
    open(s, Scope::Sessions);
    s.nav.text = TextEdit::new(query);
    s.nav.text.focused = true;
    edit(s);
}

pub fn views(s: &State) -> Vec<SidebarView> {
    if s.nav.harness == "awui" && s.harnesses.iter().any(|h| h.id == "awui") { vec![SidebarView::Recent, SidebarView::Projects, SidebarView::Team] }
    else { vec![SidebarView::Recent, SidebarView::Projects] }
}
/// Classic navigation and a new chat share the web's harness selection. Opening an existing chat keeps its own harness.
pub fn choose_harness(s: &mut State, id: &str) {
    s.nav.harness = id.to_string();
    s.nav.harness_menu = false;

    s.nav.recent_page = RECENT_PAGE;
    if s.team.sidebar || (s.nav.view == SidebarView::Team && (id != "awui" || !s.harnesses.iter().any(|h| h.id == "awui"))) {
        s.team.sidebar = false;
        s.nav.view = SidebarView::Recent;
    }
    s.prefs.set_value(HARNESS_KEY, serde_json::Value::String(id.to_string()));
    if s.session.is_none() { s.start.harness = id.to_string(); s.load_start_config(false); }
    rebuild(s);
}

pub fn choose_view(s: &mut State, view: SidebarView) {
    if s.nav.view != view { s.nav.recent_page = RECENT_PAGE; }
    s.nav.view = view;
    s.nav.harness_menu = false;
    s.nav.view_menu = false;
    s.nav.filters_open = false;
    s.nav.project_focus = None;
    s.nav.quick = None;
    match view {
        SidebarView::Team => { s.team.sidebar = false; crate::team_ui::open_sidebar(s); }
        SidebarView::Recent => { s.team.sidebar = false; rebuild(s); }
        SidebarView::Projects => { s.team.sidebar = false; rebuild(s); }
    }
    match awui_view::sidebar_view::stored_sidebar_view(view) {
        Some(_) => s.prefs.set_value(VIEW_KEY, serde_json::Value::String(view.as_str().into())),
        None => s.prefs.remove(VIEW_KEY),
    }
}

pub fn toggle_quick(s: &mut State, quick: QuickFilter) {
    s.nav.quick = (s.nav.quick != Some(quick)).then_some(quick);
    if s.nav.quick.is_none() && s.nav.project_focus.is_some() { s.nav.project_focus = None; }
    s.prefs.set_value(FILTER_KEY, s.nav.quick.map_or(serde_json::Value::Null, |filter| serde_json::json!(filter)));
    rebuild(s);
}

pub fn toggle_hide(s: &mut State, group: HideGroup) {
    if let Some(index) = s.nav.hide.iter().position(|known| *known == group) { s.nav.hide.remove(index); } else { s.nav.hide.push(group); }
    s.nav.hide.sort_by_key(|group| awui_view::sidebar_filter::HIDE_GROUPS.iter().position(|known| known == group).unwrap_or(0));
    s.prefs.set_value(HIDE_KEY, serde_json::json!(s.nav.hide));
    rebuild(s);
}

pub fn saved_project(prefs: &crate::prefs::Prefs) -> Option<String> {
    prefs.value(PROJECT_KEY).as_str().filter(|id| !id.is_empty()).map(str::to_string)
}

pub fn toggle_project(s: &mut State, workspace: &str) {
    if s.nav.project_folds.contains(workspace) { s.nav.project_folds.remove(workspace); } else { s.nav.project_folds.insert(workspace.to_string()); }
}

pub fn focus_project(s: &mut State, workspace: Option<String>) {
    s.nav.project_focus = workspace;
    s.nav.view = SidebarView::Projects;
    s.prefs.set_value(PROJECT_KEY, s.nav.project_focus.clone().map_or(serde_json::Value::Null, serde_json::Value::String));
    rebuild(s);
}

pub fn rebuild(s: &mut State) {
    // The canonical overview supplies `apply_listing` before it changes the row vector. It reconnects every index by id.
    let overview = s.sessions.clone();
    s.apply_listing(&overview);
}

/// Replace exactly the client-owned mark fields the server returned. Parking and inbox remain server-owned.
pub fn apply_mark(session: &mut ProjectSession, mark: &SessionMarkState) {
    session.pinned = mark.pinned;
    session.archived = mark.archived;
    session.settled = mark.settled;
    session.snoozed_until = mark.snoozed_until;
    session.unread = mark.unread;
    if mark.inbox.is_some() { session.inbox = mark.inbox; }
    if mark.parked.is_some() { session.parked = mark.parked; }
}

pub fn counts(s: &State) -> (awui_view::sidebar_filter::QuickCounts, awui_view::sidebar_filter::HideCounts) {
    let now = wall_ms();
    let opts = GroupOptions { harness_id: Some("all".into()), now: Some(now), utc_offset_ms: Some(local_offset_ms()), ..Default::default() };
    (quick_counts(&s.sessions, &opts), hide_counts(&s.sessions, &HideContext { now, checkouts: s.sessions.checkouts.clone(), ..Default::default() }))
}

fn change_for(session: &ProjectSession, kind: &str) -> SessionMarkChange {
    let mut change = SessionMarkChange::default();
    match kind {
        "pin" => { change.pinned = Some(!session.pinned.unwrap_or(false)); change.archived = Some(false); }
        "settle" => change.settled = Some(!session.settled.unwrap_or(false)),
        "snooze" => { let now = wall_ms(); change.snoozed_until = Some(if session.snoozed_until.is_some_and(|until| until as f64 > now) { None } else { Some((now + 86_400_000.0) as i64) }); }
        "archive" => { change.archived = Some(!session.archived.unwrap_or(false)); change.pinned = Some(false); }
        "unread" => change.unread = Some(!session.unread.unwrap_or(false)),
        _ => {}
    }
    change
}

/// A session's mark state from before a change, as the web's undo restores it (`markSessionAs`'s
/// `before`): only the marks that stand are named, and `replace` makes the rest fall away.
fn undo_change_for(session: &ProjectSession) -> SessionMarkChange {
    SessionMarkChange {
        pinned: session.pinned.filter(|value| *value),
        archived: session.archived.filter(|value| *value),
        settled: session.settled.filter(|value| *value),
        snoozed_until: session.snoozed_until.map(Some),
        replace: Some(true),
        ..Default::default()
    }
}

/// A mark change's toast text (`markToast` in App.tsx): the change's word and the session's
/// name in quotes, the name cut past forty characters.
fn mark_text(change: &SessionMarkChange, title: &str) -> String {
    let name: String = if title.chars().count() > 40 {
        format!("{}…", title.chars().take(39).collect::<String>())
    } else {
        title.to_string()
    };
    let quoted = format!("“{name}”");
    if let Some(pinned) = change.pinned {
        format!("{} {quoted}", if pinned { "Pinned" } else { "Unpinned" })
    } else if let Some(archived) = change.archived {
        format!("{} {quoted}", if archived { "Archived" } else { "Unarchived" })
    } else if let Some(settled) = change.settled {
        format!("{} {quoted}", if settled { "Settled" } else { "Unsettled" })
    } else if let Some(Some(until)) = change.snoozed_until {
        format!("Snoozed {quoted} until {}", awui_view::session_groups::wake_label(until as f64, wall_ms(), local_offset_ms()))
    } else {
        format!("Woke {quoted}")
    }
}

fn bulk_text(count: usize) -> String {
    format!("{count} {} updated", if count == 1 { "session" } else { "sessions" })
}

pub fn mark(s: &mut State, ids: Vec<String>, kind: &str) {
    if ids.is_empty() || s.nav.busy_ids.iter().any(|id| ids.contains(id)) { return; }
    if s.base.is_none() { s.nav.row_menu = None; return; }
    let Some(first) = ids.first().and_then(|id| s.sessions.sessions.iter().find(|session| &session.id == id)).cloned() else { return; };
    // The bulk bar's Pin and hour-snooze set absolutes (the web's selection bar), never toggles.
    let change = match kind {
        "pin" => SessionMarkChange { pinned: Some(true), ..Default::default() },
        "snooze-hour" => SessionMarkChange { snoozed_until: Some(Some((wall_ms() + 3_600_000.0) as i64)), ..Default::default() },
        _ if ids.len() == 1 => change_for(&first, kind),
        _ => match kind {
            "settle" => SessionMarkChange { settled: Some(true), ..Default::default() },
            "snooze" => SessionMarkChange { snoozed_until: Some(Some((wall_ms() + 86_400_000.0) as i64)), ..Default::default() },
            "archive" => SessionMarkChange { archived: Some(true), pinned: Some(false), ..Default::default() },
            "unread" => SessionMarkChange { unread: Some(true), ..Default::default() },
            _ => change_for(&first, kind),
        },
    };
    mark_change(s, &ids, &first, change);
}

/// One marks write for an explicit change (a snooze preset, a wake, the custom dialog): same Undo and
/// toast the toggle marks carry, decided from `first` before the write lands.
fn mark_change(s: &mut State, ids: &[String], first: &ProjectSession, change: SessionMarkChange) {
    let ids = ids.to_vec();
    let Some(base) = s.base.clone() else { s.nav.row_menu = None; return; };
    // What an Undo would restore, and the words its card carries, decided before the change lands.
    let (undo, toast) = if ids.len() == 1 {
        (vec![(ids[0].clone(), undo_change_for(&first))], Some(mark_text(&change, &first.title)))
    } else {
        let undo: Vec<(String, SessionMarkChange)> = ids
            .iter()
            .filter_map(|id| s.sessions.sessions.iter().find(|session| &session.id == id).map(|session| (id.clone(), undo_change_for(session))))
            .collect();
        (undo, Some(bulk_text(ids.len())))
    };
    s.nav.marks_seq = s.nav.marks_seq.wrapping_add(1);
    let seq = s.nav.marks_seq;
    s.nav.busy_ids.extend(ids.iter().cloned());
    s.nav.row_menu = None;
    s.nav.snooze_open_for = None;
    let tx = s.nav_reply_tx.clone();
    std::thread::spawn(move || {
        let reply = awui_client::Client::new(base).map_err(|error| error.to_string()).and_then(|client| if ids.len() == 1 {
            client.set_session_marks(&ids[0], &change).map(|mark| std::collections::BTreeMap::from([(ids[0].clone(), mark)])).map_err(|error| error.to_string())
        } else { client.bulk_session_marks(&ids, &change).map_err(|error| error.to_string()) });
        let _ = tx.send(Reply::Marks { seq, ids, undo, toast, result: reply });
    });
}

pub fn bulk_mark_read(s: &mut State) {
    let ids = s.nav.selection.iter().cloned().collect::<Vec<_>>();
    if ids.is_empty() || s.nav.busy_ids.iter().any(|id| ids.contains(id)) { return; }
    let Some(base) = s.base.clone() else { return; };
    let ids = ids;
    // Marking read is a mark change too: its Undo puts the unread ones back.
    let undo: Vec<(String, SessionMarkChange)> = ids
        .iter()
        .filter_map(|id| {
            let session = s.sessions.sessions.iter().find(|session| &session.id == id)?;
            session.unread.filter(|value| *value).map(|_| (id.clone(), SessionMarkChange { unread: Some(true), replace: Some(true), ..Default::default() }))
        })
        .collect();
    let toast = Some(bulk_text(ids.len()));
    s.nav.marks_seq = s.nav.marks_seq.wrapping_add(1);
    let seq = s.nav.marks_seq;
    s.nav.busy_ids.extend(ids.iter().cloned());
    s.nav.selection.clear();
    s.nav.selecting = false;
    let tx = s.nav_reply_tx.clone();
    std::thread::spawn(move || {
        let result = awui_client::Client::new(base).map_err(|error| error.to_string()).and_then(|client| client.bulk_session_marks(&ids, &SessionMarkChange { unread: Some(false), ..Default::default() }).map_err(|error| error.to_string()));
        let _ = tx.send(Reply::Marks { seq, ids, undo, toast, result });
    });
}

pub fn mark_selected(s: &mut State, kind: &str) {
    let ids = s.nav.selection.iter().cloned().collect();
    mark(s, ids, kind);
    s.nav.selection.clear();
    s.nav.selecting = false;
}

/// Write an explicit mark change for sessions (the snooze presets and the custom dialog pick the time,
/// so the toggle kinds cannot name it).
pub fn mark_at(s: &mut State, ids: Vec<String>, change: SessionMarkChange) {
    if ids.is_empty() || s.nav.busy_ids.iter().any(|id| ids.contains(id)) { return; }
    let Some(first) = ids.first().and_then(|id| s.sessions.sessions.iter().find(|session| &session.id == id)).cloned() else { return; };
    mark_change(s, &ids, &first, change);
}

/// Snooze one session until `until` (epoch ms), through the marks route.
pub fn snooze_until(s: &mut State, id: &str, until: i64) {
    mark_at(s, vec![id.to_string()], SessionMarkChange { snoozed_until: Some(Some(until)), ..Default::default() });
}

/// Wake a snoozed session now: the inverse of every snooze.
pub fn wake(s: &mut State, id: &str) {
    mark_at(s, vec![id.to_string()], SessionMarkChange { snoozed_until: Some(None), ..Default::default() });
}

/// Read the accounts' latest full-window reset once (`GET /api/limits` → `limit_reset_at`), for the
/// snooze fold's "Until the limit resets" row. A failed read simply leaves the row out.
pub fn fetch_snooze_limit(s: &mut State) {
    if s.nav.snooze_limits_tried { return; }
    s.nav.snooze_limits_tried = true;
    let Some(base) = s.base.clone() else { return };
    let tx = s.nav_reply_tx.clone();
    std::thread::spawn(move || {
        let reset = awui_client::Client::new(base).ok()
            .and_then(|client| client.limits().ok())
            .and_then(|value| serde_json::from_value::<awui_view::usage::UsageLimitsInput>(value).ok())
            .and_then(|limits| awui_view::limit_stop::limit_reset_at(Some(&limits), wall_ms(), None))
            .map(|at| at as i64);
        let _ = tx.send(Reply::Limits(reset));
    });
}

/// Open the custom snooze dialog for a session, seeded tomorrow at nine in the local zone (the web's default).
pub fn open_snooze_until(s: &mut State, id: &str) {
    s.nav.snooze_value = TextEdit::new(&awui_view::session_groups::snooze_input_default(wall_ms(), local_offset_ms()));
    s.nav.snooze_value.focused = true;
    s.nav.snooze_error = None;
    s.nav.snooze_dialog = Some(id.to_string());
    s.nav.snooze_open_for = None;
    s.nav.row_menu = None;
}

pub fn close_snooze_until(s: &mut State) {
    s.nav.snooze_dialog = None;
    s.nav.snooze_error = None;
}

/// The dialog's Snooze: a past or unparseable time refuses in the dialog's own words (the marks route
/// refuses it too); a future time snoozes through the marks route and closes.
pub fn submit_snooze_until(s: &mut State) {
    let Some(id) = s.nav.snooze_dialog.clone() else { return };
    match awui_view::session_groups::snooze_input_at(&s.nav.snooze_value.text, wall_ms(), local_offset_ms()) {
        Some(at) => { close_snooze_until(s); snooze_until(s, &id, at); }
        None => s.nav.snooze_error = Some("Pick a time in the future".into()),
    }
}

pub fn resume(s: &mut State, index: usize) {
    let Some(row) = s.rows.get(index) else { return };
    let Some(base) = s.base.clone() else { s.nav.row_menu = None; return; };
    let (harness, workspace, id) = (row.harness_id.clone(), row.workspace.clone(), row.id.clone());
    s.nav.row_menu = None;
    let tx = s.nav_reply_tx.clone();
    std::thread::spawn(move || {
        let result = awui_client::Client::new(base).map_err(|error| error.to_string()).and_then(|client| client.resume_command(&harness, &workspace, &id).map(|answer| answer.command).map_err(|error| error.to_string()));
        let _ = tx.send(Reply::Resume { result });
    });
}

pub fn copy_result(s: &mut State, text: &str, tx: &mut rune::Tx) {
    s.nav.copy_notice = Some(s.copy_label.take().unwrap_or_else(|| "Copied resume command".into()));
    tx.copy(text.to_string());
}

pub fn queue_preview(s: &mut State, index: usize) {
    s.nav.hover = Some(index);
    let Some(session) = s.rows.get(index).and_then(|row| s.sessions.sessions.iter().find(|session| session.id == row.id)).cloned() else { return };
    let key = awui_view::session_preview::preview_key(&session.id, session.updated_at.as_deref());
    if s.nav.previews.iter().any(|(known, _)| known == &key) { return; }
    if s.nav.preview_pending.iter().any(|pending| pending == &key) { return; }
    let Some(base) = s.base.clone() else { return; };
    s.nav.preview_pending.push(key.clone());
    let tx = s.nav_reply_tx.clone();
    std::thread::spawn(move || {
        let result = awui_client::Client::new(base).map_err(|error| error.to_string()).and_then(|client| match client.session_preview(&session.harness_id, &session.workspace_id, &session.id) {
            Ok(preview) => Ok(Some(preview)),
            // No readable transcript is a settled absence, not a failure repeatedly fetched while the pointer rests.
            Err(error) if matches!(error, awui_api::ApiError::Http { status: 404, .. }) => Ok(None),
            Err(error) => Err(error.to_string()),
        });
        let result = result.map(|value| value.map(|preview| awui_view::session_preview::SessionPreview { prompt: preview.prompt, answer: preview.answer, turns: preview.turns, model: preview.model, files: preview.files }));
        let _ = tx.send(Reply::Preview { key, result });
    });
}

pub fn hover_card(s: &State) -> Option<ElData> {
    let index = s.nav.hover?;
    let row = s.rows.get(index)?;
    let session = s.sessions.sessions.iter().find(|session| session.id == row.id)?;
    let key = awui_view::session_preview::preview_key(&session.id, session.updated_at.as_deref());
    let data = s.nav.previews.iter().find(|(known, _)| known == &key).and_then(|(_, data)| data.clone());
    let line = data.as_ref().map(|data| awui_view::session_preview::preview_line(Some(data))).flatten();
    let provenance = awui_view::sidebar_filter::provenance_of(session, &HideContext { now: wall_ms(), checkouts: s.sessions.checkouts.clone(), ..Default::default() });
    let turns = data.as_ref().map(|data| if data.turns == 1.0 { "1 turn".into() } else { format!("{} turns", data.turns) });
    Some(ElData { title: row.title.clone(), subtitle: row.subtitle.clone(), line, model: data.as_ref().and_then(|data| data.model.clone()), turns, provenance, files: data.map(|data| data.files).unwrap_or_default() })
}

pub struct ElData { pub title: String, pub subtitle: String, pub line: Option<String>, pub model: Option<String>, pub turns: Option<String>, pub provenance: Option<String>, pub files: Vec<String> }

/// Classic Recent hides its three quiet tails until the person asks to see them, like the web's list toggles.
pub fn group_options(s: &State) -> GroupOptions {
    GroupOptions { query: s.nav.query.text.clone(), current_id: current_project(s), harness_id: Some(s.nav.harness.clone()), now: Some(wall_ms()), utc_offset_ms: Some(local_offset_ms()), show_archived: Some(s.prefs.flag("classicArchived")), show_snoozed: Some(s.prefs.flag("classicSnoozed")), show_settled: Some(s.prefs.flag("classicSettled")), ..Default::default() }
}

#[cfg(test)]
pub fn recent_hidden(s: &State) -> usize { recent_page(s, &filtered_ref(s), &group_options(s)).hidden }

/// The browser-storage key's twin: the compact list's folded days, kept across restarts.
pub const FOLDED_DAYS: &str = "sidebarFoldedDays";

/// The days the compact list has folded. The separated list draws every day open, as the web's does.
pub fn folded_days(s: &State) -> Vec<String> {
    if crate::appearance_ui::sidebar_compact(s) { s.prefs.strings(FOLDED_DAYS) } else { Vec::new() }
}

pub fn toggle_day(s: &mut State, key: &str) {
    let mut days = s.prefs.strings(FOLDED_DAYS);
    if let Some(at) = days.iter().position(|day| day == key) { days.remove(at); } else { days.push(key.to_string()); }
    s.prefs.set_strings(FOLDED_DAYS, days);
}

/// Recent's dated page. A compact list's first page is as many rows as the list has room for (`page_that_fits`),
/// measured on the list's laid-out height; each Show more still adds `SHOW_MORE` to it. The room is the whole list's,
/// not what the sections above leave (the web measures those once and then only grows): a Needs you row arriving
/// above never takes a row away from under the pointer, it only pushes the page's end below the fold.
fn recent_page(s: &State, overview: &SessionsOverview, opts: &GroupOptions) -> awui_view::recent_view::RecentPage {
    let folded = folded_days(s);
    let page = recent_rows(overview, opts, s.nav.recent_page, &folded);
    if !crate::appearance_ui::sidebar_compact(s) { return page; }
    let Some(room) = rune::memo::layout_with("sessions-list", |rect| rect[3]) else { return page };
    let row = crate::appearance_ui::sidebar_row_height(s) as f64;
    // Room for Show more's row and the quiet tails below the last day.
    let fit = awui_view::recent_view::page_that_fits(&page.days, room as f64 - 38.0 - 3.0 * 28.0, awui_view::recent_view::DaySizes { row, heading: crate::sidebar_ui::HEAD_H as f64 });
    if fit <= RECENT_PAGE { return page; }
    recent_rows(overview, opts, s.nav.recent_page - RECENT_PAGE + fit, &folded)
}

pub fn tail_counts(s: &State) -> awui_view::session_groups::PlaceCounts {
    awui_view::session_groups::sidebar_sections(&filtered_ref(s), &group_options(s)).counts
}

pub fn project_rows(s: &State) -> Vec<ListItem> {
    let mut out = awui_view::sidebar_nav::sidebar_rows(&filtered_ref(s), &group_options(s), &HashSet::new()).into_iter().filter_map(|row| match row {
        awui_view::sidebar_nav::SidebarRow::Section { id, count, .. } => Some(ListItem::Group(match id { awui_view::sidebar_nav::SectionId::Needs => 1, awui_view::sidebar_nav::SectionId::Working => 2, awui_view::sidebar_nav::SectionId::Pinned => 0 }, count)),
        awui_view::sidebar_nav::SidebarRow::Session { s: session, .. } => s.rows.iter().position(|row| row.id == session.id).map(ListItem::Session),
        _ => None,
    }).collect::<Vec<_>>();
    out.extend(project_rows_impl(s));
    out
}

fn project_rows_impl(s: &State) -> Vec<ListItem> {
    let overview = filtered_ref(s);
    let opts = GroupOptions { current_id: s.nav.project_focus.clone().or_else(|| current_project(s)), query: s.nav.query.text.clone(), ..group_options(s) };
    let mut out = Vec::new();
    for project in awui_view::sidebar_nav::sidebar_projects(&overview, &opts) {
        let id = project.workspace.id.clone();
        let focused = s.nav.project_focus.as_deref() == Some(id.as_str());
        out.push(ListItem::Project { id, count: project.sessions.len(), current: focused, heading: true });
        if focused {
            for row in awui_view::session_groups::project_rows(&project.sessions, &opts).into_iter().take(8 + s.nav.recent_page.saturating_sub(RECENT_PAGE)) {
                match row {
                    awui_view::session_groups::ProjectRow::Divider { label, .. } => out.push(ListItem::ProjectDate(label)),
                    awui_view::session_groups::ProjectRow::Session { s: session, .. } => if let Some(row) = s.rows.iter().position(|row| row.id == session.id) { out.push(ListItem::Session(row)); },
                }
            }
            let remaining = project.sessions.len().saturating_sub(8 + s.nav.recent_page.saturating_sub(RECENT_PAGE));
            if remaining > 0 { out.push(ListItem::ProjectMore(remaining)); }
        } else if !s.nav.project_folds.contains(&project.workspace.id) && s.nav.project_focus.is_none() {
            // A preview is VISIBLE_OTHER=4. An explicitly focused page hides other folders' sessions.
            out.extend(project.sessions.iter().take(4).filter_map(|session| s.rows.iter().position(|row| row.id == session.id).map(ListItem::Session)));
        }
    }
    out
}

/// Adopt only the server's confirmed state. Refusals leave the previous listing untouched.
pub fn apply(s: &mut State, reply: Reply) {
    match reply {
        Reply::Search { seq, result } => {
            if !s.nav.browse || s.nav.scope != Scope::Sessions || seq != s.nav.seq { return; }
            s.nav.busy = false;
            match result {
                Ok(answer) => {
                    match answer.results.into_iter().map(|result| match serde_json::from_value::<ProjectSession>(result.session.clone()) { Ok(_) => Ok(result), Err(error) => Err(error.to_string()) }).collect::<Result<Vec<_>, _>>() {
                        Ok(found) => {
                            let filters = s.nav.filters.clone();
                            let found = found.into_iter().filter(|result| serde_json::from_value::<ProjectSession>(result.session.clone()).is_ok_and(|session| awui_view::unified_navigation::matches_browser_filters_at(&session, &filters, wall_ms(), local_offset_ms()))).collect::<Vec<_>>();
                            s.nav.results = found.iter().filter_map(|result| serde_json::from_value::<ProjectSession>(result.session.clone()).ok()).collect();
                            s.nav.hits = found;
                            s.nav.truncated = answer.truncated; s.nav.unavailable = answer.titular_only + answer.failed; s.nav.error = None;
                        }
                        Err(error) => s.nav.error = Some(format!("Could not read the search answer: {error}")),
                    }
                }
                Err(error) => s.nav.error = Some(error),
            }
            s.nav.answered_seq = seq;
        }
        Reply::ProjectSearch { seq, result } => {
            if !s.nav.browse || s.nav.scope != Scope::Project || seq != s.nav.seq { return; }
            s.nav.busy = false;
            match result { Ok(answer) => { s.nav.matches = answer.matches; s.nav.truncated = answer.truncated; s.nav.answered_query = s.nav.sent_query.clone(); s.nav.error = None; }, Err(error) => s.nav.error = Some(error) }
            s.nav.answered_seq = seq;
        }
        Reply::Marks { seq, ids, undo, toast, result } => {
            if seq != s.nav.marks_seq { return; }
            match result {
                Ok(marks) => {
                    for (id, mark) in marks {
                        if let Some(session) = s.sessions.sessions.iter_mut().find(|session| session.id == id) {
                            apply_mark(session, &mark);
                        }
                    }
                    unified_sidebar::note_marks(s, &ids);
                    rebuild(s);
                    s.nav.error = None;
                    // The change's Undo stands only while its card does (the web's showToast):
                    // pressing it puts each session's marks back as they were, one call each.
                    if let Some(text) = &toast {
                        if !undo.is_empty() {
                            let base = s.base.clone();
                            let restore = undo.clone();
                            let text = text.clone();
                            let now = s.now;
                            s.toasts.push_with_action("undo", &text, "Undo", now, move |s: &mut State| {
                                let Some(base) = base.clone() else { return };
                                let restore = restore.clone();
                                let ids: Vec<String> = restore.iter().map(|(id, _)| id.clone()).collect();
                                s.nav.marks_seq = s.nav.marks_seq.wrapping_add(1);
                                let seq = s.nav.marks_seq;
                                s.nav.busy_ids.extend(ids.iter().cloned());
                                let tx = s.nav_reply_tx.clone();
                                std::thread::spawn(move || {
                                    let result = awui_client::Client::new(base).map_err(|error| error.to_string()).and_then(|client| {
                                        let mut marks = std::collections::BTreeMap::new();
                                        for (id, change) in &restore {
                                            marks.insert(id.clone(), client.set_session_marks(id, change).map_err(|error| error.to_string())?);
                                        }
                                        Ok(marks)
                                    });
                                    let _ = tx.send(Reply::Marks { seq, ids, undo: Vec::new(), toast: None, result });
                                });
                            });
                        }
                    }
                }
                Err(error) => {
                    s.nav.error = Some(format!("Session change refused: {error}"));
                    let now = s.now;
                    s.toasts.push("session-change-failed", &format!("Session change refused: {error}"), crate::toasts::Kind::Danger, now);
                }
            }
            for id in ids { s.nav.busy_ids.remove(&id); }
        }
        Reply::Order { seq, key, result, before } if seq == s.nav.order_seq => {
            match result {
                Ok(ids) => { s.sessions.orders.insert(key, ids); rebuild(s); s.nav.error = None; }
                Err(error) => { if let Some(previous) = before { s.sessions.orders.insert(key, previous); } s.nav.error = Some(format!("Order change refused: {error}")); }
            }
        },
        Reply::Preview { key, result } => {
            // Cache whatever arrived, hovered or not: dropping a reply because the pointer moved on
            // meant every pass over a row refetched it.
            s.nav.preview_pending.retain(|pending| pending != &key);
            let value = result.ok().flatten();
            awui_view::session_preview::preview_fetch(&mut s.nav.previews, &key, value);
        }
        Reply::Resume { result } => match result { Ok(command) => s.pending_copy = Some(command), Err(error) => s.nav.error = Some(format!("Could not copy the resume command: {error}")) },
        Reply::Limits(reset) => s.nav.snooze_reset = reset,
        Reply::Order { .. } => {}
    }
}

pub fn titles(s: &State) -> Vec<ProjectSession> {
    let names = s.harnesses.iter().map(|harness| (harness.id.clone(), harness.display_name.clone())).collect::<std::collections::HashMap<String, String>>();
    awui_view::unified_navigation::browser_sessions_at(&s.sessions, &s.nav.filters, &s.nav.text.text, &names, wall_ms(), local_offset_ms()).into_iter().take(200).collect()
}

/// Same-group order permutations; a cross-group move stays entirely local.
pub fn move_permutation(s: &State, source: usize, up: bool) -> Option<Vec<String>> {
    if s.nav.selecting || !s.nav.query.text.trim().is_empty() || unified_sidebar::enabled(s) { return None; }
    let current = s.rows.get(source)?;
    let values = filtered_ref(s).sessions.iter().filter(|session| session.workspace_id == current.workspace).cloned().collect::<Vec<_>>();
    let opts = GroupOptions { current_id: current_project(s), ..group_options(s) };
    awui_view::session_groups::moved_order(&awui_view::session_groups::project_rows(&values, &opts), &current.id, &awui_view::session_groups::MoveTo::Delta { delta: if up { -1 } else { 1 } })
}

pub fn order(s: &mut State, source: usize, up: bool) {
    let Some(current) = s.rows.get(source).cloned() else { return };
    let Some(ids) = move_permutation(s, source, up) else { return };
    let key = format!("{}:{}", current.harness_id, current.workspace);
    let before = s.sessions.orders.get(&key).cloned();
    let Some(base) = s.base.clone() else { return };
    s.nav.order_seq = s.nav.order_seq.wrapping_add(1);
    let seq = s.nav.order_seq;
    s.nav.row_menu = None;
    let tx = s.nav_reply_tx.clone();
    std::thread::spawn(move || {
        let result = awui_client::Client::new(base).map_err(|error| error.to_string()).and_then(|client| client.set_session_order(&current.harness_id, &current.workspace, &ids).map_err(|error| error.to_string()));
        let _ = tx.send(Reply::Order { seq, key, before, result });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state() -> State {
        let mut state = State::new();
        state.base = None;
        state
    }

    fn classic_state() -> State {
        let mut s = state();
        s.prefs = crate::prefs::Prefs::memory();
        s.sessions.workspaces = vec![awui_client::Workspace { id: "ws".into(), path: "/ws".into(), name: "Workspace".into(), direnv: None }];
        s.sessions.sessions = (0..20).map(|index| ProjectSession { id: format!("plain-{index}"), title: format!("Plain {index}"), harness_id: "pi".into(), workspace_id: "ws".into(), updated_at: Some("2026-12-09T10:00:00Z".into()), ..Default::default() }).collect();
        let plain = s.sessions.sessions.clone();
        s.sessions.sessions.extend([
            ProjectSession { id: "needs".into(), title: "Fix an empty state".into(), asking: Some(true), live_chat_id: Some("needs-live".into()), ..plain[0].clone() },
            ProjectSession { id: "working".into(), title: "Add the approval card".into(), status: Some(awui_client::ChatStatus::Running), ..plain[1].clone() },
            ProjectSession { id: "pinned".into(), title: "Keep this chat".into(), pinned: Some(true), ..plain[2].clone() },
        ]);
        s.apply_listing(&s.sessions.clone());
        s
    }

    fn item_names(s: &State) -> Vec<String> {
        items(s).into_iter().map(|item| match item {
            ListItem::Session(index) => s.rows[index].id.clone(),
            ListItem::Group(1, _) => "Needs you".into(),
            ListItem::Group(2, _) => "Working".into(),
            ListItem::Group(_, _) => "Pinned".into(),
            ListItem::RecentDivider { label, .. } => label,
            ListItem::ShowMore(count) => format!("Show {count} more"),
            ListItem::Tail => "Tail".into(),
            ListItem::Project { id, .. } => format!("Project {id}"),
            ListItem::ProjectDate(label) => label,
            ListItem::ProjectMore(count) => format!("Show {count} more"),
        }).collect()
    }

    #[test]
    fn classic_recent_prepends_active_rows_once_then_dates_and_show_more() {
        let mut s = classic_state();
        s.prefs.set_flag("unifiedSessions", false);
        let names = item_names(&s);
        assert_eq!(&names[..6], ["Needs you", "needs", "Working", "working", "Pinned", "pinned"]);
        assert_eq!(names.get(names.len() - 2).map(String::as_str), Some("Show 8 more"));
        assert_eq!(names.last().map(String::as_str), Some("Tail"));
        for id in ["needs", "working", "plain-0", "pinned"] {
            assert_eq!(names.iter().filter(|name| *name == id).count(), 1, "{id} has one session occurrence");
        }
        assert!(names.iter().any(|name| name == "plain-0"), "the fixture's first ordinary session remains in its twelve-row page");
        assert!(!names.contains(&"Show 9 more".into()), "active rows never count toward the ordinary page");

        s.nav.recent_page += awui_view::recent_view::SHOW_MORE;
        assert!(!item_names(&s).iter().any(|name| name.starts_with("Show ")), "active rows never count toward the ordinary page");
    }

    #[test]
    fn classic_recent_sections_share_fold_search_filter_and_view_rules() {
        let mut s = classic_state();
        s.prefs.set_flag("unifiedSessions", false);
        s.toggle_fold(1);
        s.toggle_fold(2);
        let names = item_names(&s);
        assert_eq!(&names[..4], ["Needs you", "Working", "Pinned", "pinned"]);
        assert!(!names.iter().any(|name| name == "needs" || name == "working"));
        s.toggle_fold(1);
        s.toggle_fold(2);
        assert_eq!(&item_names(&s)[..6], ["Needs you", "needs", "Working", "working", "Pinned", "pinned"]);

        set_query(&mut s, "Fix an empty".into());
        let day = awui_view::session_groups::date_group(awui_view::session_groups::recency(&s.sessions.sessions[0]), wall_ms(), 1, local_offset_ms()).label;
        assert_eq!(item_names(&s), vec![day.clone(), "needs".into()], "search keeps active matches in the flat list without section heads");
        set_query(&mut s, "plain".into());
        let names = item_names(&s);
        assert!(!names.iter().any(|name| matches!(name.as_str(), "Needs you" | "Working" | "Pinned" | "needs" | "working" | "pinned")), "a search that misses the active rows drops their empty headings and rows");
        assert_eq!(names.get(1).map(String::as_str), Some("plain-0"), "the ordinary dates and matches remain");
        set_query(&mut s, "Fix an empty".into());
        assert_eq!(item_names(&s), vec![day, "needs".into()], "clearing and restoring the query leaves no repeated sections");
        set_query(&mut s, String::new());
        toggle_quick(&mut s, QuickFilter::Needs);
        let names = item_names(&s);
        assert_eq!(&names[..2], ["Needs you", "needs"]);
        assert!(!names.iter().any(|name| name == "working" || name == "plain-0"));

        let mut projects = classic_state();
        projects.prefs.set_flag("unifiedSessions", false);
        projects.nav.view = SidebarView::Projects;
        assert_eq!(&item_names(&projects)[..6], ["Needs you", "needs", "Working", "working", "Pinned", "pinned"], "Projects' existing active sections stay in place");

        let mut unified = classic_state();
        unified.prefs.set_flag("unifiedSessions", true);
        let names = item_names(&unified);
        assert!(!names.iter().any(|name| name == "Show 8 more" || name == "Today"));
        assert_eq!(&names[..6], ["Pinned", "pinned", "Needs you", "needs", "Working", "working"], "unified keeps its own Pinned-first sections");
        assert_eq!(names.iter().filter(|name| *name == "needs").count(), 1);
    }

    #[test]
    fn projects_show_four_session_previews_counts_and_fold_inverses() {
        let mut s = classic_state();
        s.sessions.sessions.truncate(20);
        s.apply_listing(&s.sessions.clone());
        s.nav.view = SidebarView::Projects;
        s.open_row = None;
        s.opening = None;
        s.session = None;
        assert!(!items(&s).is_empty(), "projects list the grouped rows");
        let names = item_names(&s);
        assert_eq!(names.iter().filter(|name| name.starts_with("plain-")).count(), 4, "a preview is four ordinary sessions, not a head alone or the whole folder");
        assert!(names.contains(&"Project ws".into()), "the group keeps its name");
        toggle_project(&mut s, "ws");
        assert!(item_names(&s).iter().all(|name| !name.starts_with("plain-")), "folding withdraws the preview");
        toggle_project(&mut s, "ws");
        assert_eq!(item_names(&s).iter().filter(|name| name.starts_with("plain-")).count(), 4, "opening restores the same four rows");
        assert!(items(&s).iter().any(|row| matches!(row, ListItem::Project { count: 20, .. })), "group counts include active rows, not just the preview");
    }

    #[test]
    fn project_current_is_a_flag_not_a_date_or_an_implicit_focus() {
        let mut s = state();
        s.sessions.workspaces = vec![awui_client::Workspace { id: "ws".into(), path: "/ws".into(), name: "ws".into(), direnv: None }];
        s.sessions.sessions = vec![ProjectSession { id: "mine".into(), live_chat_id: Some("live".into()), workspace_id: "ws".into(), harness_id: "fake".into(), updated_at: Some("2026-12-17T10:00:00Z".into()), ..Default::default() }];
        s.apply_listing(&s.sessions.clone());
        s.nav.harness = "fake".into();
        s.open_row = Some(0);
        s.sessions.sessions[0].live_chat_id = None;
        s.sessions.sessions[0].status = None;
        s.apply_listing(&s.sessions.clone());
        s.nav.view = SidebarView::Projects;
        assert_eq!(items(&s), vec![ListItem::Project { id: "ws".into(), count: 1, current: false, heading: true }, ListItem::Session(0)], "the current project keeps its four-row preview");
        assert!(project_rows(&s).iter().all(|row| !matches!(row, ListItem::Group(_, _))), "no Needs-you section without a pending request");
    }

    #[test]
    fn focused_project_has_dates_and_an_eight_row_first_page() {
        let mut s = classic_state();
        s.sessions.sessions.truncate(20);
        s.apply_listing(&s.sessions.clone());
        s.nav.view = SidebarView::Projects;
        focus_project(&mut s, Some("ws".into()));
        for session in &mut s.sessions.sessions { session.updated_at = Some("2026-12-09T10:00:00Z".into()); }
        s.sessions.sessions.push(ProjectSession { id: "older".into(), title: "older".into(), harness_id: "pi".into(), workspace_id: "ws".into(), updated_at: Some("2026-11-01T10:00:00Z".into()), ..Default::default() });
        s.apply_listing(&s.sessions.clone());
        assert_eq!(items(&s).iter().filter(|row| matches!(row, ListItem::Session(_))).count(), 8, "a project's first page is eight ordinary sessions");
        s.nav.recent_page += awui_view::recent_view::SHOW_MORE;
        assert!(items(&s).iter().any(|row| matches!(row, ListItem::ProjectDate(label) if label.starts_with("November"))), "the older divider follows its new rows in the expanded page");
        assert_eq!(items(&s).iter().filter(|row| matches!(row, ListItem::Session(_))).count(), 21, "Show more follows the focused page");
        focus_project(&mut s, None);
        s.nav.project_focus = None;
        s.nav.recent_page = RECENT_PAGE;
        assert_eq!(s.nav.view, SidebarView::Projects, "the focus clearing restores Projects");
        assert_eq!(items(&s).iter().filter(|row| matches!(row, ListItem::Session(_))).count(), 4, "returning to all projects restores the four-row ordinary preview");
    }

    #[test]
    fn classic_recent_respects_harness_and_hide_choices() {
        let mut s = classic_state();
        s.prefs.set_flag("unifiedSessions", false);
        let plain = s.sessions.sessions[0].clone();
        s.sessions.sessions.push(ProjectSession { id: "omp-needs".into(), harness_id: "omp".into(), title: "Elsewhere".into(), asking: Some(true), ..plain });
        s.apply_listing(&s.sessions.clone());
        assert!(!item_names(&s).iter().any(|name| name == "omp-needs"));
        choose_harness(&mut s, "omp");
        assert!(item_names(&s).contains(&"omp-needs".into()));
        assert!(!item_names(&s).contains(&"needs".into()));
        choose_harness(&mut s, "pi");
        s.nav.hide.push(HideGroup::DefaultBranch);
        s.sessions.checkouts.insert("ws".into(), awui_view::session_groups::Checkout { repo: "awui".into(), branch: Some("main".into()), primary: true });
        assert_eq!(item_names(&s), ["Tail"], "hidden-section sessions stay hidden from Recent and its active heads");
    }

    #[test]
    fn stale_search_answers_cannot_replace_the_current_query() {
        let mut s = state();
        s.nav.browse = true;
        s.nav.seq = 2;
        s.nav.results = vec![ProjectSession { id: "new".into(), title: "new".into(), ..Default::default() }];
        apply(&mut s, Reply::Search { seq: 1, result: Ok(awui_api::ChatSearch { results: vec![awui_api::ChatSearchResult { session: serde_json::json!({"id":"old", "harnessId":"fake", "workspaceId":"w", "title":"old"}), hits: vec![], more: 0, content_available: None }], ..Default::default() }) });
        assert_eq!(s.nav.results[0].id, "new");
        apply(&mut s, Reply::Search { seq: 2, result: Ok(awui_api::ChatSearch { results: vec![awui_api::ChatSearchResult { session: serde_json::json!({"id":"old", "harnessId":"fake", "workspaceId":"w", "title":"old"}), hits: vec![], more: 0, content_available: None }], ..Default::default() }) });
        assert_eq!(s.nav.results[0].id, "old");
        s.nav.browse = false;
        apply(&mut s, Reply::Search { seq: 3, result: Ok(awui_api::ChatSearch::default()) });
        assert_eq!(s.nav.results.len(), 1);
    }

    #[test]
    fn browse_titles_matches_whole_words_in_stable_recency_order() {
        let mut s = state();
        s.harnesses = vec![serde_json::from_value(serde_json::json!({"id":"fake","displayName":"Fake Agent","available":true,"accent":"blue","capabilities":{}})).unwrap()];
        s.sessions.sessions.clear();
        s.sessions.workspaces = vec![awui_client::Workspace { id: "a".into(), path: "/a".into(), name: "awui".into(), direnv: None }];
        s.sessions.sessions = vec![
            ProjectSession { id: "older".into(), title: "Review navigate".into(), workspace_id: "a".into(), updated_at: Some("2026-12-09T10:00:00Z".into()), ..Default::default() },
            ProjectSession { id: "newer".into(), title: "Other navigate".into(), workspace_id: "a".into(), updated_at: Some("2026-12-10T10:00:00Z".into()), ..Default::default() },
            ProjectSession { id: "last".into(), title: "Different title".into(), workspace_id: "a".into(), updated_at: Some("2026-12-11T10:00:00Z".into()), ..Default::default() },
        ];
        s.nav.text = rune::TextEdit::new("navigate awui");
        assert_eq!(titles(&s).iter().map(|session| session.id.as_str()).collect::<Vec<_>>(), ["newer", "older"], "every word can match, including project names; recency wins");
        // The display-name map matches by harness family, including a non-null harness id.
        for session in &mut s.sessions.sessions { session.harness_id = "fake".into(); }
        s.nav.text = rune::TextEdit::new("fake navigate");
        assert_eq!(titles(&s).len(), 2, "display harness names participate in the combined searchable string");
        s.nav.text = rune::TextEdit::new("unmatched-suffix");
        assert!(titles(&s).is_empty(), "all words must match one session, not timestamps or the state seed");
        s.nav.text = rune::TextEdit::new("2026 navigate");
        assert!(titles(&s).is_empty(), "timestamps do not make up matches");
    }

    #[test]
    fn an_undo_change_restores_only_the_marks_that_stood() {
        let session = ProjectSession { pinned: Some(true), archived: Some(false), settled: Some(true), snoozed_until: Some(42), ..Default::default() };
        let undo = undo_change_for(&session);
        assert_eq!(undo.pinned, Some(true));
        assert_eq!(undo.archived, None, "an unarchived mark is restored by replace, not named");
        assert_eq!(undo.settled, Some(true));
        assert_eq!(undo.snoozed_until, Some(Some(42)));
        assert_eq!(undo.replace, Some(true));
        let bare = undo_change_for(&ProjectSession::default());
        assert_eq!(bare, SessionMarkChange { replace: Some(true), ..Default::default() });
    }

    #[test]
    fn mark_text_reads_as_the_web_reads_it() {
        let pinned = SessionMarkChange { pinned: Some(true), ..Default::default() };
        assert_eq!(mark_text(&pinned, "Demo chat"), "Pinned “Demo chat”");
        let unarchived = SessionMarkChange { archived: Some(false), ..Default::default() };
        assert_eq!(mark_text(&unarchived, "Demo chat"), "Unarchived “Demo chat”");
        let long = "x".repeat(50);
        assert!(mark_text(&pinned, &long).starts_with(&format!("Pinned “{}…", "x".repeat(39))), "long names cut at forty");
        let woke = SessionMarkChange { snoozed_until: Some(None), ..Default::default() };
        assert_eq!(mark_text(&woke, "Demo chat"), "Woke “Demo chat”");
        let snoozed = SessionMarkChange { snoozed_until: Some(Some(1_700_000_000_000)), ..Default::default() };
        assert!(mark_text(&snoozed, "Demo chat").starts_with("Snoozed “Demo chat” until "), "a snooze names its wake");
        assert_eq!(bulk_text(1), "1 session updated");
        assert_eq!(bulk_text(3), "3 sessions updated");
    }

    #[test]
    fn a_confirmed_mark_call_raises_its_undo_card() {
        let mut s = state();
        let session = ProjectSession { id: "one".into(), harness_id: "fake".into(), workspace_id: "w".into(), title: "Demo".into(), ..Default::default() };
        s.sessions.sessions.push(session.clone());
        let seq = s.nav.marks_seq;
        let mut marks = std::collections::BTreeMap::new();
        marks.insert("one".to_string(), SessionMarkState { pinned: Some(true), ..Default::default() });
        apply(&mut s, Reply::Marks { seq, ids: vec!["one".into()], undo: vec![("one".into(), undo_change_for(&session))], toast: Some(mark_text(&SessionMarkChange { pinned: Some(true), ..Default::default() }, "Demo")), result: Ok(marks) });
        assert_eq!(s.sessions.sessions[0].pinned, Some(true), "the confirmed mark lands");
        assert_eq!(s.toasts.toasts.len(), 1, "the change raises one card");
        assert_eq!(s.toasts.toasts[0].text, "Pinned “Demo”");
        assert_eq!(s.toasts.toasts[0].action.as_ref().map(|a| a.label.as_str()), Some("Undo"));
        let id = s.toasts.toasts[0].id.clone();
        let run = s.toasts.take_action(&id).expect("the undo stands behind its card");
        run(&mut s); // no base in this fixture: the restore call itself stands down quietly
    }

    #[test]
    fn a_refused_mark_does_not_change_the_listing() {
        let mut s = state();
        let original = ProjectSession { id: "one".into(), harness_id: "fake".into(), workspace_id: "w".into(), title: "keep".into(), ..Default::default() };
        s.sessions.sessions.push(original);
        s.nav.busy_ids.insert("one".into());
        let seq = s.nav.marks_seq;
        apply(&mut s, Reply::Marks { seq, ids: vec!["one".into()], undo: Vec::new(), toast: None, result: Err("refused".into()) });
        assert_eq!(s.sessions.sessions[0].pinned, None);
        assert!(s.nav.busy_ids.is_empty());
        assert!(s.nav.error.is_some());
    }

    #[test]
    fn confirmed_marks_replace_only_client_state_and_clear_place_inverses() {
        let mut session = ProjectSession { id: "one".into(), inbox: Some(true), parked: Some(true), pinned: Some(true), settled: Some(true), snoozed_until: Some(42), unread: Some(true), ..Default::default() };
        apply_mark(&mut session, &SessionMarkState::default());
        assert_eq!((session.pinned, session.settled, session.snoozed_until, session.unread), (None, None, None, None));
        assert_eq!(session.inbox, Some(true));
        assert_eq!(session.parked, Some(true));
        apply_mark(&mut session, &SessionMarkState { unread: Some(true), ..Default::default() });
        assert_eq!(session.unread, Some(true));
    }

    #[test]
    fn the_current_project_stays_focused_and_the_fold_is_reversible() {
        let mut s = state();
        s.nav.project_focus = Some("current".into());
        s.sessions.workspaces = vec![awui_client::Workspace { id: "other".into(), path: "/other".into(), name: "Other".into(), direnv: None }];
        s.sessions.sessions = vec![ProjectSession { id: "other".into(), harness_id: "fake".into(), workspace_id: "other".into(), inbox: Some(true), updated_at: Some("2026-12-09T10:00:00Z".into()), ..Default::default() }];
        s.inbox = crate::inbox::inbox(&s.sessions, crate::wall_ms());
        s.rows = s.inbox.rows.clone();
        // Rows opened in a different project do not replace the current-project scope.
        s.open_row = Some(0);
        assert_eq!(s.nav.project_focus.as_deref(), Some("current"));
        assert!(project_rows(&s).into_iter().all(|row| !matches!(row, ListItem::Project { current: true, .. })));
        toggle_project(&mut s, "current");
        assert!(s.nav.project_folds.contains("current"));
        toggle_project(&mut s, "current");
        assert!(!s.nav.project_folds.contains("current"));
    }

    #[test]
    fn move_stays_inside_the_current_project_or_date_group() {
        let mut s = classic_state();
        s.sessions.sessions.truncate(20);
        s.sessions.sessions.reverse();
        s.nav.view = SidebarView::Projects;
        s.apply_listing(&s.sessions.clone());
        s.open_row = None;
        s.session = None;
        let index = s.rows.iter().position(|row| row.id == "plain-0").unwrap();
        let rows = awui_view::session_groups::project_rows(&s.sessions.sessions, &group_options(&s));
        let expected = awui_view::session_groups::moved_order(&rows, "plain-0", &awui_view::session_groups::MoveTo::Delta { delta: -1 });
        assert!(expected.is_some(), "fixture has a move inside its date/group");
        assert_eq!(move_permutation(&s, index, true), expected);
    }

    #[test]
    fn no_move_can_cross_a_project_or_date_or_search_boundary() {
        let mut s = classic_state();
        let row = s.rows.iter().position(|row| row.id == "plain-0").unwrap_or_else(|| panic!("fixture rows {:?}", s.rows.iter().map(|row| row.id.as_str()).take(15).collect::<Vec<_>>()));
        s.nav.project_focus = Some("another".into());
        s.nav.view = SidebarView::Projects;
        assert!(move_permutation(&s, row, true).is_none(), "unfocused project has no move");
        s.nav.project_focus = Some("ws".into());
        s.nav.selecting = true;
        assert!(move_permutation(&s, row, true).is_none(), "selection mode owns bulk actions, not hand order");
        s.nav.selecting = false;
        s.nav.query.text = "plain".into();
        assert!(move_permutation(&s, row, true).is_none(), "search results are not a hand-ordered list");
    }

    #[test]
    fn an_order_refusal_restores_the_order_before_the_request() {
        let mut s = classic_state();
        s.sessions.orders.insert("pi:ws".into(), vec!["a".into(), "b".into()]);
        s.nav.order_seq = 3;
        apply(&mut s, Reply::Order { seq: 3, key: "pi:ws".into(), before: None, result: Err("read-only".into()) });
        assert_eq!(s.sessions.orders.get("pi:ws").map(Vec::as_slice), Some([String::from("a"), String::from("b")].as_slice()), "a refusal retains the prior order");
        assert!(s.nav.error.as_deref().is_some_and(|error| error.contains("Order change refused")));
    }

    #[test]
    fn a_new_tab_is_not_a_bulk_selection() {
        let mut s = state();
        let session = ProjectSession { id: "new-tab".into(), live_chat_id: Some("live-tab".into()), ..Default::default() };
        retain_tab(&mut s, &session);
        assert_eq!(s.tab_ids, ["new-tab"]);
        assert!(s.nav.selection.is_empty());
        retain_tab(&mut s, &session);
        assert_eq!(s.tab_ids.len(), 1);
    }

    #[test]
    fn a_snooze_has_an_explicit_wake_inverse() {
        let session = ProjectSession { snoozed_until: Some(4_000_000_000_000), ..Default::default() };
        assert_eq!(change_for(&session, "snooze").snoozed_until, Some(None));
        let session = ProjectSession::default();
        assert!(change_for(&session, "snooze").snoozed_until.is_some_and(|until| until.unwrap_or_default() > 0));
    }
}
