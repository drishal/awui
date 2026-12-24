//! The flat Recent view across projects, ported from `src/web/recent-view.ts`.
//! Needs-you, working, and pinned rows live above this list. Calendar headings carry their whole
//! bucket's count as well as the portion one page draws, so paging never misstates what it hides.

use crate::session_groups::{GroupOptions, Place, ProjectSession, SessionsOverview, date_group, is_trunk_branch, place_of, recency};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The flat list's initial page size.
pub const RECENT_PAGE: usize = 12;
/// How many more rows a Show-more page adds.
pub const SHOW_MORE: usize = 20;

/// The project name and non-trunk branch a flat row states.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectTag {
    pub id: String,
    pub name: String,
    pub branch: Option<String>,
}

/// The branch shown for a workspace, or no tag when its workspace is unknown.
pub fn project_tag(overview: &SessionsOverview, session: &ProjectSession) -> Option<ProjectTag> {
    let workspace = overview.workspaces.iter().find(|w| w.id == session.workspace_id)?;
    let branch = overview.checkouts.get(&workspace.id).and_then(|c| c.branch.clone()).filter(|b| !is_trunk_branch(Some(b)));
    Some(ProjectTag { id: workspace.id.clone(), name: workspace.name.clone(), branch })
}

/// One row of Recent: a heading or a session carrying its project tag.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "kind", rename_all_fields = "camelCase")]
pub enum RecentRow {
    #[serde(rename = "divider")]
    Divider { key: String, label: String, count: usize, shown: usize },
    #[serde(rename = "session")]
    Session { s: ProjectSession, tag: Option<ProjectTag> },
}

/// A page of Recent and the number of matching rows the page leaves hidden.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecentPage {
    pub rows: Vec<RecentRow>,
    pub hidden: usize,
    /// The whole list's shape, for `page_that_fits`.
    pub days: Vec<DayCount>,
}

/// One day of the whole list, newest first, and how many rows it can draw (none while it is folded).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DayCount {
    pub key: String,
    pub count: usize,
}

/// The heights a page is measured in: one row with its gap, and one day's heading.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct DaySizes {
    pub row: f64,
    pub heading: f64,
}

/// How many rows of these days fit in `room`, each day's heading paid for: the compact list's first page,
/// which fills a tall panel instead of stopping at twelve over an empty half. Never fewer than
/// `RECENT_PAGE`, so a short panel keeps the ordinary page.
pub fn page_that_fits(days: &[DayCount], room: f64, size: DaySizes) -> usize {
    let (mut left, mut rows) = (room, 0);
    if size.row > 0.0 {
        for day in days {
            left -= size.heading;
            if left < 0.0 { break; }
            let fits = day.count.min((left / size.row) as usize);
            rows += fits;
            left -= fits as f64 * size.row;
            if fits < day.count { break; }
        }
    }
    rows.max(RECENT_PAGE)
}

/// Inputs shared with the project lists; an absent clock means zero in this pure selector.
pub type RecentOptions = GroupOptions;

fn in_flat_list(session: &ProjectSession, opts: &RecentOptions, searching: bool) -> bool {
    if searching { return true; }
    match place_of(session, opts) {
        Place::Needs | Place::Working | Place::Pinned => false,
        Place::Archived => opts.show_archived == Some(true),
        Place::Settled => opts.show_settled == Some(true),
        Place::Snoozed => opts.show_snoozed == Some(true),
        Place::Project => true,
    }
}

/// Build one page of flattened sessions and calendar headings. `limit == 0` intentionally draws no
/// sessions while still reporting every filtered session as hidden. A day in `folded` (the compact style's
/// headings fold) draws its heading alone and spends none of the page, so the days after it move up; a
/// search opens every day, since it lists its matches wherever they sit.
pub fn recent_rows(overview: &SessionsOverview, opts: &RecentOptions, limit: usize, folded: &[String]) -> RecentPage {
    let searching = !opts.query.trim().is_empty();
    let now = opts.now.unwrap_or(0.0);
    let week_starts_on = opts.week_starts_on.unwrap_or(1);
    let offset = opts.utc_offset_ms.unwrap_or(0.0);
    let q = opts.query.trim().to_lowercase();
    let mut list: Vec<(f64, &ProjectSession)> = overview.sessions.iter()
        .filter(|s| (opts.harness_id.as_deref() == Some("all") || Some(s.harness_id.as_str()) == opts.harness_id.as_deref())
            && (q.is_empty() || s.title.to_lowercase().contains(&q))
            && in_flat_list(s, opts, searching))
        .map(|s| (recency(s), s))
        .collect();
    list.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut counts = BTreeMap::<String, usize>::new();
    let shut = |key: &str| !searching && folded.iter().any(|day| day == key);
    let mut days = Vec::<DayCount>::new();
    for (at, _) in &list {
        let key = date_group(*at, now, week_starts_on, offset).key;
        *counts.entry(key.clone()).or_default() += 1;
        if days.last().is_none_or(|day| day.key != key) { days.push(DayCount { key, count: 0 }); }
        if let Some(day) = days.last_mut().filter(|day| !shut(&day.key)) { day.count += 1; }
    }
    let mut rows = Vec::new();
    let mut drawn = BTreeMap::<String, usize>::new();
    let (mut hidden, mut on_page) = (0, 0);
    let mut key = String::new();
    for (at, session) in &list {
        let group = date_group(*at, now, week_starts_on, offset);
        let closed = shut(&group.key);
        // Once a row is left out nothing after it is drawn, a folded day's heading included: the list stops in one place.
        if hidden > 0 || (!closed && on_page >= limit) {
            hidden += 1;
            continue;
        }
        if group.key != key {
            key = group.key.clone();
            rows.push(RecentRow::Divider { key: key.clone(), label: group.label, count: counts.get(&key).copied().unwrap_or(0), shown: 0 });
        }
        if closed { continue; }
        on_page += 1;
        *drawn.entry(group.key).or_default() += 1;
        rows.push(RecentRow::Session { tag: project_tag(overview, session), s: (*session).clone() });
    }
    for row in &mut rows {
        if let RecentRow::Divider { key, shown, .. } = row { *shown = drawn.get(key).copied().unwrap_or(0); }
    }
    RecentPage { rows, hidden, days }
}

#[cfg(test)]
mod tests {
    use super::*;
    use awui_client::{ChatStatus, Workspace};

    const NOW: f64 = 1_795_694_400_000.0; // 2026-11-26T12:00:00Z
    const DAY: f64 = 86_400_000.0;
    fn iso(days: f64) -> String { crate::session_groups::tests::iso_utc(NOW - days * DAY) }
    fn ws(id: &str) -> Workspace { Workspace { id: id.into(), path: format!("/{id}"), name: id.into(), direnv: None } }
    fn session(id: &str, ws: &str, harness: &str, days: f64) -> ProjectSession { ProjectSession { id: id.into(), workspace_id: ws.into(), harness_id: harness.into(), title: id.into(), updated_at: Some(iso(days)), ..Default::default() } }
    fn opts() -> RecentOptions { GroupOptions { current_id: Some("webui".into()), harness_id: Some("pi".into()), now: Some(NOW), utc_offset_ms: Some(0.0), ..Default::default() } }
    fn ov(sessions: Vec<ProjectSession>) -> SessionsOverview { SessionsOverview { workspaces: vec![ws("webui"), ws("dotfiles")], sessions, ..Default::default() } }
    fn ids(rows: &[RecentRow]) -> Vec<&str> { rows.iter().filter_map(|r| match r { RecentRow::Session { s, .. } => Some(s.id.as_str()), _ => None }).collect() }

    #[test]
    fn rows_are_newest_across_projects_and_each_is_tagged() {
        let out = recent_rows(&ov(vec![session("d1", "dotfiles", "pi", 0.0), session("w1", "webui", "pi", 1.0), session("d2", "dotfiles", "pi", 2.0)]), &opts(), RECENT_PAGE, &[]);
        assert_eq!(ids(&out.rows), ["d1", "w1", "d2"]);
        let tags = out.rows.iter().filter_map(|r| match r { RecentRow::Session { tag, .. } => tag.as_ref().map(|t| t.name.as_str()), _ => None }).collect::<Vec<_>>();
        assert_eq!(tags, ["dotfiles", "webui", "dotfiles"]);
    }

    #[test]
    fn every_first_calendar_run_has_a_heading() {
        let out = recent_rows(&ov(vec![session("today", "webui", "pi", 0.0), session("yesterday", "webui", "pi", 1.0), session("lastweek", "webui", "pi", 9.0)]), &opts(), RECENT_PAGE, &[]);
        let labels = out.rows.iter().filter_map(|r| match r { RecentRow::Divider { label, .. } => Some(label.as_str()), _ => None }).collect::<Vec<_>>();
        assert_eq!(labels, ["Today", "Yesterday", "Last week"]);
    }

    #[test]
    fn sections_and_hidden_rows_are_kept_out_except_by_toggle_or_search() {
        let longer = NOW + 3_600_000.0;
        let sessions = vec![
            ProjectSession { asking: Some(true), ..session("asking", "webui", "pi", 0.0) },
            ProjectSession { status: Some(ChatStatus::Running), ..session("running", "webui", "pi", 1.0) },
            ProjectSession { pinned: Some(true), ..session("pinned", "webui", "pi", 2.0) },
            session("plain", "webui", "pi", 4.0),
            ProjectSession { settled: Some(true), ..session("settled", "webui", "pi", 1.0) },
            ProjectSession { snoozed_until: Some(longer as i64), ..session("snoozed", "webui", "pi", 2.0) },
            ProjectSession { archived: Some(true), ..session("archived", "webui", "pi", 3.0) },
        ];
        let ov = ov(sessions);
        assert_eq!(ids(&recent_rows(&ov, &opts(), RECENT_PAGE, &[]).rows), ["plain"]);
        let all = RecentOptions { show_archived: Some(true), show_settled: Some(true), show_snoozed: Some(true), ..opts() };
        assert_eq!(ids(&recent_rows(&ov, &all, RECENT_PAGE, &[]).rows), ["settled", "snoozed", "archived", "plain"]);
        for (title, expected) in [("settled", "settled"), ("snoozed", "snoozed"), ("archived", "archived")] {
            assert_eq!(ids(&recent_rows(&ov, &RecentOptions { query: title.into(), ..opts() }, RECENT_PAGE, &[]).rows), [expected]);
        }
    }

    #[test]
    fn pages_count_hidden_rows_and_full_bucket_sizes() {
        let sessions = (0..35).map(|i| session(&format!("r{i:02}"), "webui", "pi", 0.0)).collect();
        let ov = ov(sessions);
        let first = recent_rows(&ov, &opts(), RECENT_PAGE, &[]);
        assert_eq!(ids(&first.rows).len(), RECENT_PAGE);
        assert_eq!(first.hidden, SHOW_MORE + 3);
        let second = recent_rows(&ov, &opts(), RECENT_PAGE + SHOW_MORE, &[]);
        assert_eq!(ids(&second.rows).len(), RECENT_PAGE + SHOW_MORE);
        assert_eq!(second.hidden, 3);
        let all = recent_rows(&ov, &opts(), 35, &[]);
        assert_eq!(all.hidden, 0);
        assert!(matches!(all.rows[0], RecentRow::Divider { ref key, ref label, count: 35, shown: 35 } if key == "today" && label == "Today"));
        assert_eq!(recent_rows(&ov, &opts(), 0, &[]).hidden, 35);
    }

    #[test]
    fn partial_pages_name_drawn_and_total_rows() {
        let sessions = vec![session("t1", "webui", "pi", 0.0), session("t2", "webui", "pi", 0.0), session("y1", "webui", "pi", 1.0), session("w1", "webui", "pi", 9.0)];
        let ov = ov(sessions);
        let heads = |limit| recent_rows(&ov, &opts(), limit, &[]).rows.into_iter().filter_map(|r| match r { RecentRow::Divider { label, shown, count, .. } => Some(format!("{label}:{shown} of {count}")), _ => None }).collect::<Vec<_>>();
        assert_eq!(heads(RECENT_PAGE), ["Today:2 of 2", "Yesterday:1 of 1", "Last week:1 of 1"]);
        assert_eq!(heads(1), ["Today:1 of 2"]);
    }

    #[test]
    fn tags_say_a_feature_branch_not_trunk_or_an_unknown_project() {
        let mut ov = SessionsOverview { workspaces: vec![ws("webui"), ws("wt")], ..ov(vec![]) };
        ov.checkouts.insert("webui".into(), crate::session_groups::Checkout { repo: "awui".into(), branch: Some("main".into()), primary: true });
        ov.checkouts.insert("wt".into(), crate::session_groups::Checkout { repo: "awui".into(), branch: Some("feat/sidebar".into()), primary: false });
        assert_eq!(project_tag(&ov, &session("x", "webui", "pi", 0.0)).unwrap().branch, None);
        assert_eq!(project_tag(&ov, &session("x", "wt", "pi", 0.0)).unwrap().branch.as_deref(), Some("feat/sidebar"));
        assert_eq!(project_tag(&ov, &session("x", "gone", "pi", 0.0)), None);
    }

    #[test]
    fn search_never_crosses_the_harness_choice() {
        let ov = ov(vec![ProjectSession { title: "sidebar fix".into(), ..session("a", "webui", "pi", 0.0) }, ProjectSession { title: "sidebar fix".into(), ..session("b", "dotfiles", "omp", 1.0) }, session("c", "webui", "pi", 2.0)]);
        assert_eq!(ids(&recent_rows(&ov, &opts(), RECENT_PAGE, &[]).rows), ["a", "c"]);
        assert_eq!(ids(&recent_rows(&ov, &RecentOptions { query: "sidebar".into(), ..opts() }, RECENT_PAGE, &[]).rows), ["a"]);
    }

    #[test]
    fn a_folded_day_draws_its_heading_alone_and_gives_its_rows_away() {
        let ov = ov(vec![session("t1", "webui", "pi", 0.0), session("t2", "webui", "pi", 0.0), session("y1", "webui", "pi", 1.0), session("w1", "webui", "pi", 9.0)]);
        let page = recent_rows(&ov, &opts(), 1, &["today".into()]);
        assert_eq!(ids(&page.rows), ["y1"]);
        assert!(matches!(page.rows[0], RecentRow::Divider { ref key, count: 2, shown: 0, .. } if key == "today"));
        assert_eq!(page.hidden, 1);
        assert_eq!(page.days.iter().map(|d| d.count).collect::<Vec<_>>(), [0, 1, 1]);
        assert_eq!(recent_rows(&ov, &opts(), 1, &["yesterday".into()]).rows.len(), 2, "nothing is drawn past the page's end");
        assert_eq!(ids(&recent_rows(&ov, &RecentOptions { query: "t1".into(), ..opts() }, RECENT_PAGE, &["today".into()]).rows), ["t1"]);
    }

    #[test]
    fn the_first_page_fills_its_room_and_never_goes_under_twelve() {
        let day = |key: &str, count| DayCount { key: key.into(), count };
        let size = DaySizes { row: 29.0, heading: 34.0 };
        assert_eq!(page_that_fits(&[day("today", 0), day("yesterday", 100)], 34.0 * 2.0 + 29.0 * 20.0, size), 20);
        assert_eq!(page_that_fits(&[day("today", 100)], -50.0, size), RECENT_PAGE);
        assert_eq!(page_that_fits(&[day("today", 100)], 5000.0, DaySizes { row: 0.0, heading: 0.0 }), RECENT_PAGE);
    }
}
