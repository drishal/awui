//! What a notice says about its chat. A unique title needs no qualifier. A shared title carries the
//! project and age which distinguish it, before the verb. Missing facts are left out rather than empty.

use awui_client::Workspace;
use crate::{session_groups::{parse_utc_date, ProjectSession}, turns::short_ago};

/// `“tidy the dock” finished` for a unique title, else `“ask please” · demo, 7m — needs you`.
/// The caller supplies `day`, the locale-formatted date used by `short_ago` beyond 30 days.
pub fn notice_text(session: &ProjectSession, verb: &str, sessions: &[ProjectSession], workspaces: &[Workspace], now: f64, day: &str) -> String {
    let title = format!("“{}”", session.title);
    if !sessions.iter().any(|other| other.id != session.id && other.title == session.title) { return format!("{title} {verb}"); }
    let project = workspaces.iter().find(|workspace| workspace.id == session.workspace_id).map(|workspace| workspace.name.as_str()).unwrap_or("");
    let at = session.updated_at.as_deref().and_then(parse_utc_date);
    let age = at.map(|at| short_ago(at, now, day)).unwrap_or_default();
    let parts = [project, age.as_str()];
    let parts = parts.into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>();
    if parts.is_empty() { format!("{title} {verb}") } else { format!("{title} · {} — {verb}", parts.join(", ")) }
}


#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const NOW: f64 = 1_767_268_800_000.0;
    fn workspaces() -> Vec<Workspace> { serde_json::from_value(json!([{"id":"ws-demo","path":"/tmp/demo","name":"demo"}])).unwrap() }
    fn time() -> String { "2026-01-01T11:53:00.000Z".into() }
    fn session(id: &str, title: &str, workspace: &str, updated_at: Option<String>) -> ProjectSession {
        ProjectSession { id: id.into(), harness_id: "fake".into(), title: title.into(), workspace_id: workspace.into(), updated_at, ..Default::default() }
    }

    #[test]
    fn a_unique_title_needs_no_qualifier() {
        let only = session("fake:a", "tidy the dock", "ws-demo", Some(time()));
        assert_eq!(notice_text(&only, "needs you", &[only.clone(), session("fake:b", "ask please", "ws-demo", None)], &workspaces(), NOW, "day"), "“tidy the dock” needs you");
    }

    #[test]
    fn a_shared_title_carries_project_and_age() {
        let mine = session("fake:a", "ask please", "ws-demo", Some(time()));
        let other = session("fake:b", "ask please", "ws-other", None);
        assert_eq!(notice_text(&mine, "needs you", &[mine.clone(), other], &workspaces(), NOW, "day"), "“ask please” · demo, 7m — needs you");
    }

    #[test]
    fn missing_facts_are_left_out() {
        let mine = session("fake:a", "ask please", "ws-gone", None);
        let other = session("fake:b", "ask please", "ws-demo", None);
        assert_eq!(notice_text(&mine, "finished", &[mine.clone(), other], &workspaces(), NOW, "day"), "“ask please” finished");
        let mine = session("fake:a", "ask please", "ws-gone", Some(time()));
        let other = session("fake:b", "ask please", "ws-demo", None);
        assert_eq!(notice_text(&mine, "finished", &[mine.clone(), other], &workspaces(), NOW, "day"), "“ask please” · 7m — finished");
    }
}
