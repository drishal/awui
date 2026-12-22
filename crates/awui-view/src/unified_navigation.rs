//! The unified inbox and Browse's pure list rules, ported from `src/web/unified-navigation.ts`.
//! React hooks and per-browser storage are outside this module. The caller supplies live status,
//! clocks, and the UTC offset applicable to Browse's calendar-day boundary.

use crate::session_groups::{ProjectSession, SessionsOverview, is_working, recency};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

/// Hold existing identities in their drawn order; append genuine arrivals in next order.
pub fn stable_order(previous: &[String], next: &[String], hold: bool) -> Vec<String> {
    if !hold || previous.is_empty() { return next.to_vec(); }
    let mut available = next.iter().collect::<HashSet<_>>();
    let held = previous.iter().filter(|id| available.remove(*id)).cloned().collect::<Vec<_>>();
    held.into_iter().chain(next.iter().filter(|id| available.remove(*id)).cloned()).collect()
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct InboxSections {
    pub pinned: Vec<ProjectSession>,
    pub needs: Vec<ProjectSession>,
    pub working: Vec<ProjectSession>,
    pub idle: Vec<ProjectSession>,
    pub snoozed: Vec<ProjectSession>,
    pub done: Vec<ProjectSession>,
}

fn descending_recency_key(s: &ProjectSession) -> std::cmp::Reverse<u64> {
    let bits = recency(s).to_bits();
    let ordered = if bits & (1 << 63) != 0 { !bits } else { bits | (1 << 63) };
    std::cmp::Reverse(ordered)
}

/// Place only sessions worked here, pinned, asking, or running in the unified inbox.
pub fn inbox_sections_with(sessions: &[ProjectSession], now: f64, working: impl Fn(&ProjectSession) -> bool) -> InboxSections {
    let mut out = InboxSections::default();
    for session in sessions {
        if session.archived == Some(true) { continue; }
        let busy = working(session);
        if session.inbox != Some(true) && session.pinned != Some(true) && session.asking != Some(true) && !busy { continue; }
        let rows = if session.snoozed_until.is_some_and(|at| at as f64 > now) && session.asking != Some(true) { &mut out.snoozed }
            else if session.settled == Some(true) && session.asking != Some(true) && !busy { &mut out.done }
            else if session.pinned == Some(true) { &mut out.pinned }
            else if session.asking == Some(true) { &mut out.needs }
            else if busy { &mut out.working }
            else { &mut out.idle };
        rows.push(session.clone());
    }
    out.pinned.sort_by_cached_key(|s| {
        let rank = if s.asking == Some(true) { 0u8 } else if working(s) { 1 } else { 2 };
        (rank, descending_recency_key(s))
    });
    out.needs.sort_by_cached_key(|s| descending_recency_key(s));
    out.working.sort_by_cached_key(|s| descending_recency_key(s));
    out.idle.sort_by_cached_key(|s| descending_recency_key(s));
    out.done.sort_by_cached_key(|s| descending_recency_key(s));
    out.snoozed.sort_by_cached_key(|s| s.snoozed_until.unwrap_or(0));
    out
}
pub fn inbox_sections(sessions: &[ProjectSession], now: f64) -> InboxSections { inbox_sections_with(sessions, now, |s| is_working(s.status.as_ref())) }

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InboxRowPlace { pub id: String, pub place: String }
/// Every row above the folds, in draw order, with its section name.
pub fn inbox_places(sections: &InboxSections) -> Vec<InboxRowPlace> {
    [&sections.pinned, &sections.needs, &sections.working, &sections.done, &sections.idle].into_iter().zip(["pinned", "needs", "working", "done", "idle"])
        .flat_map(|(rows, place)| rows.iter().map(|row| InboxRowPlace { id: row.id.clone(), place: place.into() }).collect::<Vec<_>>()).collect()
}

/// Preserve a row's old section while a pointer or keyboard interaction is held.
/// A vector of entries preserves the Map's insertion order for serialization.
pub fn held_places(previous: &[(String, String)], next: &[InboxRowPlace], hold: bool) -> Vec<(String, String)> {
    next.iter().map(|row| {
        let place = if hold { previous.iter().find(|(id, _)| id == &row.id).map_or(row.place.clone(), |(_, place)| place.clone()) } else { row.place.clone() };
        (row.id.clone(), place)
    }).collect()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InboxProject { pub workspace_id: String, pub sessions: Vec<ProjectSession> }
/// Group consecutive inbox rows by project, ordered by each project's first row.
pub fn inbox_by_project(rows: &[ProjectSession]) -> Vec<InboxProject> {
    let mut groups = Vec::<InboxProject>::new();
    for session in rows {
        if let Some(group) = groups.iter_mut().find(|group| group.workspace_id == session.workspace_id) { group.sessions.push(session.clone()); }
        else { groups.push(InboxProject { workspace_id: session.workspace_id.clone(), sessions: vec![session.clone()] }); }
    }
    groups
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SessionBrowserFilters {
    pub harness_id: Option<String>,
    pub workspace_id: Option<String>,
    pub status: String,
    pub age: String,
}
impl Default for SessionBrowserFilters {
    fn default() -> Self { Self { harness_id: None, workspace_id: None, status: "all".into(), age: "all".into() } }
}
pub fn empty_browser_filters() -> SessionBrowserFilters { SessionBrowserFilters::default() }

fn status_matches(session: &ProjectSession, status: &str, now: f64) -> bool {
    match status {
        "needs" => session.asking == Some(true) && session.archived != Some(true) && session.settled != Some(true) && session.snoozed_until.is_none_or(|at| at as f64 <= now),
        "working" => session.status.as_ref().is_some_and(|status| !matches!(status, awui_client::ChatStatus::Idle | awui_client::ChatStatus::Error | awui_client::ChatStatus::Disposed))
            && session.asking != Some(true) && session.archived != Some(true) && session.settled != Some(true) && session.snoozed_until.is_none_or(|at| at as f64 <= now),
        "all" => true,
        "archived" => session.archived == Some(true),
        "settled" => session.settled == Some(true),
        _ => session.snoozed_until.is_some_and(|at| at as f64 > now),
    }
}
fn age_matches(session: &ProjectSession, age: &str, now: f64, utc_offset_ms: f64) -> bool {
    if age == "all" { return true; }
    let at = recency(session);
    if at <= 0.0 { return age == "older"; }
    let start = crate::session_groups::day_start(now, utc_offset_ms);
    match age {
        "today" => at >= start,
        "week" => now - at <= 7.0 * 86_400_000.0,
        "month" => now - at <= 30.0 * 86_400_000.0,
        _ => at < start,
    }
}

/// One session against Browse's filters, with the local midnight supplied as an epoch offset.
pub fn matches_browser_filters_at(session: &ProjectSession, filters: &SessionBrowserFilters, now: f64, utc_offset_ms: f64) -> bool {
    (filters.harness_id.is_none() || filters.harness_id.as_ref() == Some(&session.harness_id))
        && (filters.workspace_id.is_none() || filters.workspace_id.as_ref() == Some(&session.workspace_id))
        && status_matches(session, &filters.status, now)
        && age_matches(session, &filters.age, now, utc_offset_ms)
}
/// UTC-only convenience for native callers without a browser timezone.
pub fn matches_browser_filters(session: &ProjectSession, filters: &SessionBrowserFilters, now: f64) -> bool { matches_browser_filters_at(session, filters, now, 0.0) }

/// Metadata-only Browse rows, newest first. `names` is the caller's harness display-name map.
pub fn browser_sessions_at(overview: &SessionsOverview, filters: &SessionBrowserFilters, query: &str, names: &HashMap<String, String>, now: f64, utc_offset_ms: f64) -> Vec<ProjectSession> {
    let query = query.trim();
    let words = query.to_lowercase().split_whitespace().filter(|word| !word.is_empty()).map(str::to_string).collect::<Vec<_>>();
    let mut rows = overview.sessions.iter().filter(|session| {
        if !matches_browser_filters_at(session, filters, now, utc_offset_ms) { return false; }
        let project = overview.workspaces.iter().find(|workspace| workspace.id == session.workspace_id).map_or("", |workspace| workspace.name.as_str());
        let harness = names.get(&session.harness_id).map_or(session.harness_id.as_str(), String::as_str);
        let haystack = format!("{title} {project} {harness} {native}", title=session.title, harness=harness, native=session.harness_id).to_lowercase();
        words.iter().all(|word| haystack.contains(word))
    }).cloned().collect::<Vec<_>>();
    rows.sort_by(|a, b| recency(b).total_cmp(&recency(a)));
    rows
}
pub fn browser_sessions(overview: &SessionsOverview, filters: &SessionBrowserFilters, query: &str, names: &HashMap<String, String>, now: f64) -> Vec<ProjectSession> { browser_sessions_at(overview, filters, query, names, now, 0.0) }

/// A modifier click requests a new tab. The browser supplies Mac status rather than a platform probe.
pub fn opens_new_tab(ctrl_key: bool, meta_key: bool, mac: bool) -> bool { ctrl_key || (mac && meta_key) }

#[cfg(test)]
mod tests {
    use super::*;
    use awui_client::{ChatStatus, Workspace};

    const NOW: f64 = 1_796_212_800_000.0;
    fn at(minutes: f64) -> String { crate::session_groups::tests::iso_utc(NOW - minutes * 60_000.0) }
    fn session(id: &str, harness: &str) -> ProjectSession { ProjectSession { id: format!("{harness}:{id}"), harness_id: harness.into(), title: id.into(), workspace_id: "w".into(), updated_at: Some(NOW_ISO.into()), ..Default::default() } }
    const NOW_ISO: &str = "2026-12-02T12:00:00.000Z";
    fn overview(sessions: Vec<ProjectSession>) -> SessionsOverview { SessionsOverview { workspaces: vec![Workspace { id: "w".into(), path: "/w".into(), name: "Webui".into(), direnv: None }], sessions, ..Default::default() } }
    fn filters() -> SessionBrowserFilters { SessionBrowserFilters::default() }
    fn working(s: &ProjectSession) -> bool { s.status == Some(ChatStatus::Running) }

    #[test]
    fn inbox_lists_work_here_pins_asks_and_runs_not_disk_or_archived() {
        let disk = session("disk", "codex");
        let mut worked = session("worked", "claude"); worked.inbox = Some(true);
        let pin = ProjectSession { pinned: Some(true), ..session("pin", "pi") };
        let ask = ProjectSession { asking: Some(true), ..session("asks", "pi") };
        let run = ProjectSession { status: Some(ChatStatus::Running), ..session("runs", "pi") };
        let gone = ProjectSession { inbox: Some(true), archived: Some(true), ..session("gone", "pi") };
        let sections = inbox_sections_with(&[disk, worked, pin, ask, run, gone], NOW, working);
        assert_eq!(sections.needs[0].title, "asks");
        assert_eq!(sections.working[0].title, "runs");
        assert_eq!(sections.idle[0].title, "worked");
        assert_eq!(sections.pinned[0].title, "pin");
        assert!(!inbox_places(&sections).iter().any(|row| row.id == "codex:disk" || row.id == "pi:gone"));
        let same = inbox_sections_with(&[ProjectSession { inbox: Some(true), ..session("same", "pi") }, ProjectSession { inbox: Some(true), ..session("same", "claude") }], NOW, working);
        assert_eq!(same.idle.iter().map(|s| s.id.clone()).collect::<HashSet<_>>(), HashSet::from(["claude:same".into(), "pi:same".into()]));
    }

    #[test]
    fn settled_and_snoozed_folds_wake_on_asking_or_running() {
        let done = ProjectSession { inbox: Some(true), settled: Some(true), updated_at: Some(at(5.0)), ..session("done", "pi") };
        let older = ProjectSession { inbox: Some(true), settled: Some(true), updated_at: Some(at(50.0)), ..session("older", "pi") };
        let later = ProjectSession { inbox: Some(true), snoozed_until: Some((NOW + 60_000.0) as i64), ..session("later", "pi") };
        let woken = ProjectSession { asking: Some(true), ..later.clone() }; let woken = ProjectSession { id: "pi:woken".into(), title: "woken".into(), ..woken };
        let rerun = ProjectSession { inbox: Some(true), settled: Some(true), status: Some(ChatStatus::Running), ..session("rerun", "pi") };
        let sections = inbox_sections_with(&[done, older, later, woken, rerun], NOW, working);
        assert_eq!(sections.done.iter().map(|s| s.title.as_str()).collect::<Vec<_>>(), ["done", "older"]);
        assert_eq!(sections.snoozed[0].title, "later");
        assert_eq!(sections.needs[0].title, "woken");
        assert_eq!(sections.working[0].title, "rerun");
    }

    #[test]
    fn rows_order_places_hold_and_group_by_project() {
        let a = ProjectSession { inbox: Some(true), updated_at: Some(at(30.0)), ..session("a", "pi") };
        let b = ProjectSession { inbox: Some(true), updated_at: Some(at(1.0)), workspace_id: "x".into(), ..session("b", "pi") };
        let c = ProjectSession { inbox: Some(true), updated_at: Some(at(10.0)), ..session("c", "pi") };
        let idle = inbox_sections_with(&[a, b, c], NOW, working).idle;
        assert_eq!(idle.iter().map(|s| s.title.as_str()).collect::<Vec<_>>(), ["b", "c", "a"]);
        assert_eq!(inbox_by_project(&idle).iter().map(|g| (g.workspace_id.clone(), g.sessions.iter().map(|s| s.title.clone()).collect::<Vec<_>>())).collect::<Vec<_>>(), [("x".into(), vec!["b".into()]), ("w".into(), vec!["c".into(), "a".into()])]);
        let before = [InboxRowPlace { id: "pi:run".into(), place: "working".into() }, InboxRowPlace { id: "pi:idle".into(), place: "idle".into() }];
        let previous = before.iter().map(|row| (row.id.clone(), row.place.clone())).collect::<Vec<_>>();
        let after = [InboxRowPlace { id: "pi:run".into(), place: "needs".into() }, before[1].clone(), InboxRowPlace { id: "pi:new".into(), place: "idle".into() }];
        assert_eq!(held_places(&previous, &after, true), before.iter().map(|row| (row.id.clone(), row.place.clone())).chain([("pi:new".into(), "idle".into())]).collect::<Vec<_>>());
        assert_eq!(held_places(&previous, &after, false)[0].1, "needs");
    }

    #[test]
    fn stable_order_appends_arrivals_unless_released() {
        assert_eq!(stable_order(&["pi:a".into(), "pi:b".into(), "pi:c".into()], &["pi:c".into(), "pi:d".into(), "pi:a".into(), "pi:b".into()], true), ["pi:a", "pi:b", "pi:c", "pi:d"]);
        assert_eq!(stable_order(&["pi:a".into(), "pi:b".into()], &["pi:b".into(), "pi:a".into()], false), ["pi:b", "pi:a"]);
    }

    #[test]
    fn browse_applies_lifecycle_metadata_age_and_newest_order() {
        let settled = ProjectSession { settled: Some(true), ..session("x", "pi") };
        assert!(matches_browser_filters(&settled, &SessionBrowserFilters { status: "settled".into(), ..filters() }, NOW));
        assert!(!matches_browser_filters(&session("y", "pi"), &SessionBrowserFilters { status: "settled".into(), ..filters() }, NOW));
        let old = ProjectSession { updated_at: Some("2026-11-01T00:00:00Z".into()), ..session("old", "pi") };
        assert_eq!(browser_sessions(&overview(vec![old, session("new", "pi")]), &filters(), "", &HashMap::new(), NOW).iter().map(|s| s.title.as_str()).collect::<Vec<_>>(), ["new", "old"]);
        let names = HashMap::from([("claude".into(), "Claude Code".into())]);
        assert_eq!(browser_sessions(&overview(vec![session("Fix the parser", "claude")]), &filters(), "webui claude", &names, NOW).len(), 1);
        let ask = ProjectSession { asking: Some(true), status: Some(ChatStatus::Running), ..session("ask", "pi") };
        let run = ProjectSession { status: Some(ChatStatus::Running), ..session("run", "claude") };
        let old = ProjectSession { archived: Some(true), updated_at: Some("2020-01-01T00:00:00Z".into()), ..session("old", "codex") };
        let data = overview(vec![ask, run, old]);
        assert_eq!(browser_sessions(&data, &filters(), "", &HashMap::new(), NOW).len(), 3);
        assert_eq!(browser_sessions(&data, &SessionBrowserFilters { status: "needs".into(), ..filters() }, "", &HashMap::new(), NOW)[0].title, "ask");
        assert_eq!(browser_sessions(&data, &SessionBrowserFilters { status: "working".into(), ..filters() }, "", &HashMap::new(), NOW)[0].title, "run");
        assert_eq!(browser_sessions(&data, &SessionBrowserFilters { status: "archived".into(), ..filters() }, "", &HashMap::new(), NOW)[0].title, "old");
        assert_eq!(browser_sessions(&data, &SessionBrowserFilters { age: "older".into(), ..filters() }, "", &HashMap::new(), NOW)[0].title, "old");
    }
}
