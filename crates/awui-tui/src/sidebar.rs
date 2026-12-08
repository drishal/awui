//! The sidebar as data, not drawing: asking rows first, then today's work, then older rows.
//! The server supplies ordering within each group; a stable selected id survives list refreshes.
use awui_client::{ChatStatus, SessionSummary, SessionsOverview};
use crate::theme::Role;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group { NeedsYou, Today, Earlier }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark { Working, Asking, None }

#[derive(Clone, Debug)]
pub struct Row {
    pub session: SessionSummary,
    pub project: String,
    pub age: String,
    pub group: Group,
    pub mark: Mark,
    pub role: Role,
}

pub fn group_row(row: &Row) -> &'static str {
    match row.group { Group::NeedsYou => "Needs you", Group::Today => "Today", Group::Earlier => "Earlier" }
}

pub fn rows(overview: &SessionsOverview, now: i64) -> Vec<Row> {
    let mut rows = overview.sessions.iter().filter(|session| session.archived != Some(true) && session.snoozed_until.is_none_or(|at| at <= now)).map(|session| {
        let asking = session.asking == Some(true);
        let working = busy(session.status.as_ref());
        let delta = session.updated_at.as_deref().map(|date| now.saturating_sub(parse_iso(date)) / 1000).unwrap_or(0);
        Row {
            session: session.clone(),
            project: session.workspace_id.as_deref().and_then(|id| overview.workspaces.iter().find(|workspace| workspace.id == id)).map(|workspace| workspace.name.clone()).unwrap_or_default(),
            age: age(delta),
            group: if asking { Group::NeedsYou } else if delta < 86_400 { Group::Today } else { Group::Earlier },
            mark: if asking { Mark::Asking } else if working { Mark::Working } else { Mark::None },
            role: if asking { Role::Warn } else if working { Role::Accent } else { Role::Muted },
        }
    }).collect::<Vec<_>>();
    rows.sort_by_key(|row| match row.group { Group::NeedsYou => 0, Group::Today => 1, Group::Earlier => 2 });
    rows
}

pub fn busy(status: Option<&ChatStatus>) -> bool {
    matches!(status, Some(ChatStatus::Starting | ChatStatus::Running | ChatStatus::Stopping | ChatStatus::Compacting | ChatStatus::Other(_)))
}

pub fn age(seconds: i64) -> String {
    match seconds.max(0) { 0..=59 => "now".into(), 60..=3599 => format!("{}m", seconds / 60), 3600..=86_399 => format!("{}h", seconds / 3600), _ => format!("{}d", seconds / 86_400) }
}

/// ISO UTC dates are the only timestamps this first client's grouping needs.
/// Invalid dates become empty ages and sort with earlier work, never crash the list.
pub fn parse_iso(date: &str) -> i64 {
    let part = |at: std::ops::Range<usize>| date.get(at).and_then(|part| part.parse::<i64>().ok());
    let (Some(year), Some(month), Some(day), Some(hour), Some(minute), Some(second)) = (part(0..4), part(5..7), part(8..10), part(11..13), part(14..16), part(17..19)) else { return 0 };
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) { return 0; }
    let (year, month) = if month <= 2 { (year - 1, month + 9) } else { (year, month - 3) };
    let era = year.div_euclid(400);
    let year_of_era = year - era * 400;
    let day_of_year = (153 * month + 2) / 5 + day - 1;
    let days = era * 146_097 + year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year - 719_468;
    (days * 86_400 + hour * 3600 + minute * 60 + second) * 1000
}

#[cfg(test)]
mod tests {
    use super::*;
    use awui_client::{SessionSummary, Workspace};

    fn session(id: &str, status: ChatStatus, asking: bool) -> SessionSummary {
        serde_json::from_value(serde_json::json!({"id": id, "harnessId": "fake", "title": id, "updatedAt": "2026-12-08T04:01:51.083Z", "workspaceId": "project", "status": status, "asking": asking})).expect("session fixture")
    }

    #[test]
    fn groups_and_marks_follow_server_state() {
        let workspaces = vec![Workspace { id: "project".into(), path: "/tmp/ws".into(), name: "ws".into(), direnv: None }];
        let sessions = vec![session("today", ChatStatus::Running, false), session("ask", ChatStatus::Idle, true), session("old", ChatStatus::Idle, false)];
        let overview = serde_json::from_value(serde_json::json!({"workspaces": workspaces, "sessions": sessions})).expect("listing fixture");
        let now = parse_iso("2026-12-09T04:01:51.083Z");
        let rows = rows(&overview, now);
        assert_eq!(rows[0].session.id, "ask");
        assert_eq!(rows[0].mark, Mark::Asking);
        assert_eq!(rows[1].group, Group::Earlier);
        assert_eq!(rows[2].age, "1d");
        assert_eq!(age(25), "now");
        assert_eq!(age(120), "2m");
    }
}
