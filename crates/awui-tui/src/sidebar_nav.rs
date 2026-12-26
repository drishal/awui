//! atui's grouped sidebar over the shared navigation model, plus this client's row presentation.
//! The selected key is an occurrence, not a session id: repeated pinned/running rows stay distinct.
use awui_client::{SessionSummary, SessionsOverview};
use awui_view::session_groups::{GroupOptions, ProjectSession, SessionsOverview as ViewOverview};
use awui_view::sidebar_nav::SidebarRow;
use std::collections::HashSet;


pub fn options(app: &crate::app::App) -> GroupOptions {
    let active = app.session.as_ref().and_then(|session| session.value.get("sessionId").and_then(serde_json::Value::as_str)).map(str::to_string);
    let harness = app.boot.as_ref().and_then(|boot| boot.start_harness.clone()).or_else(|| app.overview.sessions.first().map(|session| session.harness_id.clone()));
    GroupOptions { current_id: app.workspace_id.clone(), query: String::new(), harness_id: harness, now: Some(crate::app::now_ms() as f64), active_ids: active.map(|id| vec![id]), ..Default::default() }
}
pub fn project_open(folded: &HashSet<String>, workspace_id: &str, current: bool) -> bool { awui_view::sidebar_nav::project_open(folded, workspace_id, current) }

pub fn rows(overview: &SessionsOverview, opts: &GroupOptions, folded: &HashSet<String>) -> Vec<SidebarRow> {
    let sessions = overview.sessions.iter().map(project_session).collect::<Vec<_>>();
    let checkouts = overview.checkouts.iter().filter_map(|(id, value)| serde_json::from_value(value.clone()).ok().map(|checkout| (id.clone(), checkout))).collect();
    let view = ViewOverview { workspaces: overview.workspaces.clone(), sessions, errors: overview.errors.clone(), checkouts, ..Default::default() };
    capped(awui_view::sidebar_nav::sidebar_rows(&view, opts, folded), opts.active_ids.as_deref().unwrap_or(&[]))
}

/// Projects by their newest session, each group cut to what a glance reads; the history has every one.
/// The chat on screen is never the row that is cut.
fn capped(rows: Vec<SidebarRow>, open: &[String]) -> Vec<SidebarRow> {
    let mut groups: Vec<Vec<SidebarRow>> = Vec::new();
    for row in rows {
        if row.session().is_none() || groups.is_empty() { groups.push(Vec::new()); }
        if let Some(group) = groups.last_mut() { group.push(row); }
    }
    // A stable sort by key keeps the attention sections first and in their own order.
    groups.sort_by_cached_key(|group| match &group[0] {
        SidebarRow::Project { newest, .. } => (1, std::cmp::Reverse(newest.as_ref().and_then(|session| session.updated_at.as_deref()).map(parse_iso).unwrap_or(0))),
        _ => (0, std::cmp::Reverse(0)),
    });
    groups.into_iter().flat_map(|group| {
        let most = if matches!(group[0], SidebarRow::Project { .. }) { 5 } else { 3 };
        let mut shown = 0;
        group.into_iter().filter(move |row| match row.session() {
            Some(session) => { shown += 1; shown <= most || open.contains(&session.id) }
            None => true,
        }).collect::<Vec<_>>()
    }).collect()
}

pub fn project_session(session: &SessionSummary) -> ProjectSession {
    let raw = serde_json::to_value(session).unwrap_or_default();
    serde_json::from_value(raw).unwrap_or_else(|_| ProjectSession {
        id: session.id.clone(), harness_id: session.harness_id.clone(), title: session.title.clone(), workspace_id: session.workspace_id.clone().unwrap_or_default(), ..Default::default()
    })
}

pub fn selected(rows: &[SidebarRow], key: Option<&str>) -> usize { awui_view::sidebar_nav::sidebar_selected_index(rows, key) }
pub fn tab_row(rows: &[SidebarRow], index: usize) -> Option<&SidebarRow> { awui_view::sidebar_nav::sidebar_tab_row(rows, index) }
pub fn fold(rows: &[SidebarRow], index: usize, folded: &HashSet<String>, current_id: Option<&str>) -> HashSet<String> {
    let Some(row) = rows.get(index) else { return folded.clone() };
    awui_view::sidebar_nav::sidebar_folded(folded, row, current_id)
}



pub fn project_of(session: &ProjectSession, overview: &SessionsOverview) -> String {
    overview.workspaces.iter().find(|workspace| workspace.id == session.workspace_id).map(|workspace| workspace.name.clone()).unwrap_or_default()
}

pub fn age(at: Option<&str>, now: i64) -> String {
    let delta = at.map(|at| now.saturating_sub(parse_iso(at)) / 1000).unwrap_or(0);
    match delta.max(0) { 0..=59 => "now".into(), 60..=3599 => format!("{}m", delta / 60), 3600..=86_399 => format!("{}h", delta / 3600), _ => format!("{}d", delta / 86_400) }
}

/// ISO UTC timestamps; a malformed timestamp gets no misleading current age.
pub fn parse_iso(date: &str) -> i64 {
    let part = |at: std::ops::Range<usize>| date.get(at).and_then(|part| part.parse::<i64>().ok());
    let (Some(year), Some(month), Some(day), Some(hour), Some(minute), Some(second)) = (part(0..4), part(5..7), part(8..10), part(11..13), part(14..16), part(17..19)) else { return 0 };
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) { return 0; }
    let (year, month) = if month <= 2 { (year - 1, month + 9) } else { (year, month - 3) };
    let era = year.div_euclid(400);
    let year_of_era = year - era * 400;
    let day_of_year = (153 * month + 2) / 5 + day - 1;
    let days = era * 146_097 + year_of_era * 365 + year_of_era / 4 - year_of_era / 100 - year_of_era / 400 + day_of_year - 719_468;
    (days * 86_400 + hour * 3600 + minute * 60 + second) * 1000
}



#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_project_is_a_new_chat_target_and_a_child_does_not_leak_into_the_next_section() {
        let overview: SessionsOverview = serde_json::from_value(serde_json::json!({
            "workspaces":[{"id":"a","path":"/a","name":"A"},{"id":"b","path":"/b","name":"B"}],
            "sessions":[]
        })).unwrap();
        let overview = SessionsOverview { sessions: vec![serde_json::from_value(serde_json::json!({"id":"one","harnessId":"fake","title":"One","workspaceId":"a"})).unwrap()], ..overview };
        let rows = {
            let options = GroupOptions { current_id: Some("a".into()), harness_id: Some("fake".into()), ..Default::default() };
            rows(&overview, &options, &HashSet::new())
        };
        assert!(matches!(rows.first(), Some(SidebarRow::Project { .. })));
        assert!(tab_row(&rows, 1).is_some());
        let shut = fold(&rows, 0, &HashSet::new(), Some("a"));
        let closed = super::rows(&overview, &GroupOptions { current_id: Some("a".into()), harness_id: Some("fake".into()), ..Default::default() }, &shut);
        assert!(closed.iter().all(|_| tab_row(&closed, 0).is_none()));
        assert!(fold(&rows, 0, &shut, Some("a")).contains("open:project:a"));
    }
}
