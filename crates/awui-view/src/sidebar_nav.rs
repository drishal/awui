//! The sidebar's row model and reversible keyboard navigation, ported from `src/atui/sidebar-nav.ts`.
//! Session occurrences keep selection across regrouping; projects, not arbitrary preceding rows, own their children.

use crate::session_groups::{GroupOptions, ProjectSession, SessionsOverview, group_by_project, sidebar_sections};
use awui_client::Workspace;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SectionId { Needs, Working, Pinned }

impl SectionId {
    fn key(self) -> &'static str { match self { Self::Needs => "needs", Self::Working => "working", Self::Pinned => "pinned" } }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase", rename_all_fields = "camelCase")]
pub enum SidebarRow {
    Section { id: SectionId, label: String, count: usize },
    Project { workspace: Workspace, count: usize, current: bool, #[serde(skip_serializing_if = "Option::is_none")] newest: Option<ProjectSession> },
    /// A heading of a list that is not made of projects: a calendar day, or one of the inbox's places. `id` is its fold
    /// key; `closed` says it starts folded.
    Group { id: String, label: String, count: usize, closed: bool },
    /// What a paged list leaves out; choosing it draws the next page.
    More { count: usize },
    Session { s: ProjectSession, #[serde(skip_serializing_if = "Option::is_none")] project: Option<String>, #[serde(skip_serializing_if = "Option::is_none")] child: Option<bool> },
}

impl SidebarRow {
    pub fn session(&self) -> Option<&ProjectSession> { match self { Self::Session { s, .. } => Some(s), _ => None } }
    /// A heading's fold key, and whether it is folded until somebody opens it. A session or a page has none.
    fn heading(&self, current_id: Option<&str>) -> Option<(String, bool)> {
        match self {
            Self::Section { id, .. } => Some((id.key().into(), false)),
            Self::Project { workspace, .. } => Some((format!("project:{}", workspace.id), current_id != Some(workspace.id.as_str()))),
            Self::Group { id, closed, .. } => Some((id.clone(), *closed)),
            Self::Session { .. } | Self::More { .. } => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NestedSession { pub s: ProjectSession, pub child: bool }

/// A running delegated child follows its parent when both are in the same list.
pub fn nest_delegated(sessions: &[ProjectSession]) -> Vec<NestedSession> {
    let parents = sessions.iter().filter_map(|session| session.live_chat_id.as_ref().map(|chat| (chat, session))).collect::<std::collections::HashMap<_, _>>();
    let mut nested = HashSet::new();
    for session in sessions {
        let Some(parent) = session.lineage.as_ref().and_then(|lineage| parents.get(&lineage.parent_chat_id)) else { continue };
        if parent.id != session.id { nested.insert(session.id.clone()); }
    }
    sessions.iter().filter(|session| !nested.contains(&session.id)).flat_map(|session| {
        let children = sessions.iter().filter(|candidate| nested.contains(&candidate.id) && candidate.lineage.as_ref().is_some_and(|lineage| session.live_chat_id.as_deref() == Some(lineage.parent_chat_id.as_str()))).map(|candidate| NestedSession { s: candidate.clone(), child: true }).collect::<Vec<_>>();
        [NestedSession { s: session.clone(), child: false }].into_iter().chain(children).collect::<Vec<_>>()
    }).collect()
}

/// Web grouping, plus offered empty projects as valid new-chat targets.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectOption { pub workspace: Workspace, pub sessions: Vec<ProjectSession> }

pub fn sidebar_projects(overview: &SessionsOverview, opts: &GroupOptions) -> Vec<ProjectOption> {
    let mut groups = group_by_project(overview, opts).into_iter().map(|group| ProjectOption { workspace: group.workspace, sessions: group.sessions }).collect::<Vec<_>>();
    groups.extend(overview.workspaces.iter().filter(|workspace| opts.current_id.as_deref() != Some(workspace.id.as_str()) && !groups.iter().any(|shown| shown.workspace.id == workspace.id)).map(|workspace| ProjectOption { workspace: workspace.clone(), sessions: Vec::new() }).collect::<Vec<_>>());
    groups
}

pub fn project_open(folded: &HashSet<String>, workspace_id: &str, current: bool) -> bool { heading_open(folded, &format!("project:{workspace_id}"), !current) }

/// Whether a heading's rows are listed, by its fold key.
pub fn heading_open(folded: &HashSet<String>, key: &str, closed: bool) -> bool {
    if folded.contains(&format!("open:{key}")) { true } else if folded.contains(&format!("shut:{key}")) { false } else { !closed }
}

/// What needs a person, what runs, and what is pinned: the rows above every classic list.
pub fn section_rows(overview: &SessionsOverview, opts: &GroupOptions, folded: &HashSet<String>) -> Vec<SidebarRow> {
    let sections = sidebar_sections(overview, opts);
    let mut rows = Vec::new();
    for (id, label, sessions) in [(SectionId::Needs, "Needs you", sections.needs), (SectionId::Working, "Working", sections.working), (SectionId::Pinned, "Pinned", sections.pinned)] {
        if sessions.is_empty() { continue; }
        rows.push(SidebarRow::Section { id, label: label.into(), count: sessions.len() });
        if !heading_open(folded, id.key(), false) { continue; }
        for NestedSession { s, child } in nest_delegated(&sessions) {
            let project = overview.workspaces.iter().find(|workspace| workspace.id == s.workspace_id && opts.current_id.as_deref() != Some(workspace.id.as_str())).map(|workspace| workspace.name.clone());
            rows.push(SidebarRow::Session { s, project, child: child.then_some(true) });
        }
    }
    rows
}

pub fn sidebar_rows(overview: &SessionsOverview, opts: &GroupOptions, folded: &HashSet<String>) -> Vec<SidebarRow> {
    let mut rows = section_rows(overview, opts, folded);
    for option in sidebar_projects(overview, opts) {
        let (workspace, sessions) = (option.workspace, option.sessions);
        let current = opts.current_id.as_deref() == Some(workspace.id.as_str());
        rows.push(SidebarRow::Project { workspace: workspace.clone(), count: sessions.len(), current, newest: sessions.first().cloned() });
        if !project_open(folded, &workspace.id, current) { continue; }
        rows.extend(nest_delegated(&sessions).into_iter().map(|NestedSession { s, child }| SidebarRow::Session { s, project: None, child: child.then_some(true) }));
    }
    rows
}

/// Duplicate session occurrences are identified by their ordinal, not an unstable row index.
pub fn sidebar_key(row: Option<&SidebarRow>, index: usize, rows: &[SidebarRow]) -> Option<String> {
    match row? {
        SidebarRow::More { .. } => Some("more".into()),
        SidebarRow::Session { s, .. } => {
            let ordinal = rows.iter().take(index).filter(|row| row.session().is_some_and(|other| other.id == s.id)).count();
            Some(format!("s:{}:{ordinal}", s.id))
        }
        heading => heading.heading(None).map(|(key, _)| key),
    }
}

pub fn sidebar_selected_index(rows: &[SidebarRow], selected: Option<&str>) -> usize {
    let Some(selected) = selected else { return 0 };
    rows.iter().enumerate().position(|(index, row)| sidebar_key(Some(row), index, rows).as_deref() == Some(selected)).unwrap_or(0)
}

pub fn sidebar_folded(folded: &HashSet<String>, row: &SidebarRow, current_id: Option<&str>) -> HashSet<String> {
    let Some((key, closed)) = row.heading(current_id) else { return folded.clone() };
    let mut next = folded.clone();
    let (from, to) = if heading_open(folded, &key, closed) { ("open", "shut") } else { ("shut", "open") };
    next.remove(&format!("{from}:{key}"));
    next.insert(format!("{to}:{key}"));
    next
}

/// A session's own project when the list has it, else the heading it stands under.
pub fn sidebar_parent_key(rows: &[SidebarRow], row: Option<&SidebarRow>) -> Option<String> {
    let row = row?;
    let SidebarRow::Session { s, .. } = row else { return row.heading(None).map(|(key, _)| key) };
    let project = rows.iter().rev().find(|row| matches!(row, SidebarRow::Project { workspace, .. } if workspace.id == s.workspace_id));
    let above = || { let at = rows.iter().position(|other| std::ptr::eq(other, row))?; rows[..at].iter().rev().find(|row| row.session().is_none()) };
    project.or_else(above)?.heading(None).map(|(key, _)| key)
}

/// A session opens itself; a header opens its first child, never the next section's child.
pub fn sidebar_tab_row(rows: &[SidebarRow], index: usize) -> Option<&SidebarRow> {
    if matches!(rows.get(index), Some(SidebarRow::Session { .. })) { return rows.get(index); }
    let at = rows.get(index..)?.iter().skip(1).take_while(|row| matches!(row, SidebarRow::Session { .. })).next()?;
    Some(at)
}

#[cfg(test)]
mod tests {
    use super::*;
    use awui_client::ChatStatus;

    fn session(id: &str, workspace_id: &str) -> ProjectSession { serde_json::from_value(serde_json::json!({"id":id,"harnessId":"fake","title":id,"workspaceId":workspace_id})).unwrap() }
    fn workspace(id: &str) -> Workspace { Workspace { id: id.into(), path: format!("/{id}"), name: id.into(), direnv: None } }

    #[test]
    fn a_child_moves_behind_its_live_parent() {
        let mut parent = session("parent", "a");
        parent.live_chat_id = Some("live-parent".into());
        let mut child = session("child", "a");
        child.lineage = Some(crate::session_groups::ChatLineage { parent_chat_id: "live-parent".into(), ..Default::default() });
        assert_eq!(nest_delegated(&[child, parent]).iter().map(|row| (row.s.id.as_str(), row.child)).collect::<Vec<_>>(), [("parent", false), ("child", true)]);
    }

    #[test]
    fn folded_groups_retain_occurrence_selection_and_open_inverses() {
        let mut parent = session("parent", "a");
        parent.status = Some(ChatStatus::Running);
        let overview: SessionsOverview = serde_json::from_value(serde_json::json!({"workspaces":[workspace("a"),workspace("b")],"sessions":[parent]})).unwrap();
        let opts = GroupOptions { current_id: Some("a".into()), harness_id: Some("fake".into()), ..Default::default() };
        let rows = sidebar_rows(&overview, &opts, &HashSet::new());
        let working = rows.iter().position(|row| matches!(row, SidebarRow::Section { .. })).unwrap();
        let key = sidebar_key(rows.get(working + 1), working + 1, &rows).unwrap();
        assert_eq!(sidebar_selected_index(&rows, Some(&key)), working + 1);
        assert_eq!(sidebar_parent_key(&rows, rows.get(working + 1)).as_deref(), Some("project:a"));
        assert_eq!(sidebar_tab_row(&rows, working).unwrap().session().unwrap().id, "parent");
        let section = &rows[working];
        let shut = sidebar_folded(&HashSet::new(), section, Some("a"));
        let open = sidebar_folded(&shut, section, Some("a"));
        assert!(open.contains("open:working"));
        assert!(!open.contains("shut:working"));
        assert!(project_open(&open, "irrelevant", true));
        assert_eq!(sidebar_folded(&shut, section, Some("a")), HashSet::from(["open:working".into()]));
        assert!(sidebar_rows(&overview, &opts, &shut).iter().all(|row| row.session().is_none()));
    }
}
