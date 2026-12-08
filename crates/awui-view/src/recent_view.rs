//! The flat Recent view across projects, ported from `src/web/recent-view.ts`.
//! Needs-you, working, and pinned rows live above this list. Calendar headings carry their whole
//! bucket's count as well as the portion one page draws, so paging never misstates what it hides.

use crate::session_groups::{GroupOptions, Place, ProjectSession, SessionsOverview, date_group, is_trunk_branch, place_of, recency, visible_sessions};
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
/// sessions while still reporting every filtered session as hidden.
pub fn recent_rows(overview: &SessionsOverview, opts: &RecentOptions, limit: usize) -> RecentPage {
    let searching = !opts.query.trim().is_empty();
    let now = opts.now.unwrap_or(0.0);
    let week_starts_on = opts.week_starts_on.unwrap_or(1);
    let offset = opts.utc_offset_ms.unwrap_or(0.0);
    let mut list = visible_sessions(overview, opts).into_iter().filter(|s| in_flat_list(s, opts, searching)).collect::<Vec<_>>();
    list.sort_by(|a, b| recency(b).total_cmp(&recency(a)));
    let mut counts = BTreeMap::<String, usize>::new();
    for session in &list {
        *counts.entry(date_group(recency(session), now, week_starts_on, offset).key).or_default() += 1;
    }
    let mut rows = Vec::new();
    let mut drawn = BTreeMap::<String, usize>::new();
    let mut hidden = 0;
    let mut key = String::new();
    for (index, session) in list.into_iter().enumerate() {
        if index >= limit {
            hidden += 1;
            continue;
        }
        let group = date_group(recency(&session), now, week_starts_on, offset);
        if group.key != key {
            key = group.key.clone();
            rows.push(RecentRow::Divider { key: key.clone(), label: group.label, count: counts.get(&key).copied().unwrap_or(0), shown: 0 });
        }
        *drawn.entry(group.key).or_default() += 1;
        rows.push(RecentRow::Session { tag: project_tag(overview, &session), s: session });
    }
    for row in &mut rows {
        if let RecentRow::Divider { key, shown, .. } = row { *shown = drawn.get(key).copied().unwrap_or(0); }
    }
    RecentPage { rows, hidden }
}

#[cfg(test)]
mod tests {
    use super::*;
    use awui_client::{ChatStatus, Workspace};

    const NOW: f64 = 1_795_694_400_000.0; // 2026-11-26T12:00:00Z
    const DAY: f64 = 86_400_000.0;
    fn iso(days: f64) -> String {
        let days_from_epoch = (NOW - days * DAY) as i64 / 86_400_000;
        // Unit fixtures use whole days and a fixed UTC zone, so format the calendar without a host clock.
        let z = days_from_epoch + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z - era * 146_097;
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let mut year = yoe + era * 400;
        let yday = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * yday + 2) / 153;
        let day = yday - (153 * mp + 2) / 5 + 1;
        let month = mp + if mp < 10 { 3 } else { -9 };
        if month <= 2 { year += 1; }
        format!("{year:04}-{month:02}-{day:02}T12:00:00Z")
    }
    fn ws(id: &str) -> Workspace { Workspace { id: id.into(), path: format!("/{id}"), name: id.into(), direnv: None } }
    fn session(id: &str, ws: &str, harness: &str, days: f64) -> ProjectSession { ProjectSession { id: id.into(), workspace_id: ws.into(), harness_id: harness.into(), title: id.into(), updated_at: Some(iso(days)), ..Default::default() } }
    fn opts() -> RecentOptions { GroupOptions { current_id: Some("webui".into()), harness_id: Some("pi".into()), now: Some(NOW), utc_offset_ms: Some(0.0), ..Default::default() } }
    fn ov(sessions: Vec<ProjectSession>) -> SessionsOverview { SessionsOverview { workspaces: vec![ws("webui"), ws("dotfiles")], sessions, ..Default::default() } }
    fn ids(rows: &[RecentRow]) -> Vec<&str> { rows.iter().filter_map(|r| match r { RecentRow::Session { s, .. } => Some(s.id.as_str()), _ => None }).collect() }

    #[test]
    fn rows_are_newest_across_projects_and_each_is_tagged() {
        let out = recent_rows(&ov(vec![session("d1", "dotfiles", "pi", 0.0), session("w1", "webui", "pi", 1.0), session("d2", "dotfiles", "pi", 2.0)]), &opts(), RECENT_PAGE);
        assert_eq!(ids(&out.rows), ["d1", "w1", "d2"]);
        let tags = out.rows.iter().filter_map(|r| match r { RecentRow::Session { tag, .. } => tag.as_ref().map(|t| t.name.as_str()), _ => None }).collect::<Vec<_>>();
        assert_eq!(tags, ["dotfiles", "webui", "dotfiles"]);
    }

    #[test]
    fn every_first_calendar_run_has_a_heading() {
        let out = recent_rows(&ov(vec![session("today", "webui", "pi", 0.0), session("yesterday", "webui", "pi", 1.0), session("lastweek", "webui", "pi", 9.0)]), &opts(), RECENT_PAGE);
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
        assert_eq!(ids(&recent_rows(&ov, &opts(), RECENT_PAGE).rows), ["plain"]);
        let all = RecentOptions { show_archived: Some(true), show_settled: Some(true), show_snoozed: Some(true), ..opts() };
        assert_eq!(ids(&recent_rows(&ov, &all, RECENT_PAGE).rows), ["settled", "snoozed", "archived", "plain"]);
        for (title, expected) in [("settled", "settled"), ("snoozed", "snoozed"), ("archived", "archived")] {
            assert_eq!(ids(&recent_rows(&ov, &RecentOptions { query: title.into(), ..opts() }, RECENT_PAGE).rows), [expected]);
        }
    }

    #[test]
    fn pages_count_hidden_rows_and_full_bucket_sizes() {
        let sessions = (0..35).map(|i| session(&format!("r{i:02}"), "webui", "pi", 0.0)).collect();
        let ov = ov(sessions);
        let first = recent_rows(&ov, &opts(), RECENT_PAGE);
        assert_eq!(ids(&first.rows).len(), RECENT_PAGE);
        assert_eq!(first.hidden, SHOW_MORE + 3);
        let second = recent_rows(&ov, &opts(), RECENT_PAGE + SHOW_MORE);
        assert_eq!(ids(&second.rows).len(), RECENT_PAGE + SHOW_MORE);
        assert_eq!(second.hidden, 3);
        let all = recent_rows(&ov, &opts(), 35);
        assert_eq!(all.hidden, 0);
        assert!(matches!(all.rows[0], RecentRow::Divider { ref key, ref label, count: 35, shown: 35 } if key == "today" && label == "Today"));
        assert_eq!(recent_rows(&ov, &opts(), 0).hidden, 35);
    }

    #[test]
    fn partial_pages_name_drawn_and_total_rows() {
        let sessions = vec![session("t1", "webui", "pi", 0.0), session("t2", "webui", "pi", 0.0), session("y1", "webui", "pi", 1.0), session("w1", "webui", "pi", 9.0)];
        let ov = ov(sessions);
        let heads = |limit| recent_rows(&ov, &opts(), limit).rows.into_iter().filter_map(|r| match r { RecentRow::Divider { label, shown, count, .. } => Some(format!("{label}:{shown} of {count}")), _ => None }).collect::<Vec<_>>();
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
        assert_eq!(ids(&recent_rows(&ov, &opts(), RECENT_PAGE).rows), ["a", "c"]);
        assert_eq!(ids(&recent_rows(&ov, &RecentOptions { query: "sidebar".into(), ..opts() }, RECENT_PAGE).rows), ["a"]);
    }
}
