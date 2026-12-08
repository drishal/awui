//! The agent dashboard's pure board model, ported from `src/web/dashboard.ts`.
//! Cards and rooms use the shared session recency and working rules. Name ties use ordinary
//! Unicode scalar ordering; the web's `localeCompare` can differ for locale-specific names.

use crate::plain_title::plain_title;
use crate::session_groups::{BotProfile, ProjectSession, SessionsOverview, is_working, recency};
use awui_client::Workspace;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet};

/// The board's columns, left to right.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BoardColumn { Needs, Working, Done }

pub const BOARD_COLUMNS: [BoardColumn; 3] = [BoardColumn::Needs, BoardColumn::Working, BoardColumn::Done];
pub const BOARD_TITLES: [(&str, &str); 3] = [("needs", "Needs you"), ("working", "Working"), ("done", "Done")];
pub const BOARD_EMPTY: [(&str, &str); 3] = [("needs", "Nothing waiting on you."), ("working", "Nothing is running."), ("done", "Nothing finished yet.")];
pub const PR_FILTERS: [&str; 6] = ["any", "open", "draft", "merged", "closed", "none"];
pub const PR_FILTER_LABELS: [(&str, &str); 6] = [("any", "Any pull request"), ("open", "Open"), ("draft", "Draft"), ("merged", "Merged"), ("closed", "Closed"), ("none", "No pull request")];

/// The pull-request state used by filters and badges.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PrState { Open, Draft, Merged, Closed, None }

/// A pull request as the board receives it from its project lookup.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PullRequestShape {
    pub url: String,
    pub title: String,
    pub state: String,
    pub is_draft: bool,
}

/// Read a pull request's state. No lookup answer also means no pull request.
pub fn pr_state_of(pr: Option<&PullRequestShape>) -> PrState {
    let Some(pr) = pr else { return PrState::None };
    match pr.state.to_uppercase().as_str() {
        "MERGED" => PrState::Merged,
        "CLOSED" => PrState::Closed,
        _ if pr.is_draft => PrState::Draft,
        _ => PrState::Open,
    }
}

/// One card: a session and the delegated children that nest under it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BoardCard {
    pub session: ProjectSession,
    pub children: Vec<ProjectSession>,
}

/// The board's cards by column.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BoardCards {
    pub needs: Vec<BoardCard>,
    pub working: Vec<BoardCard>,
    pub done: Vec<BoardCard>,
}

/// Filters and the caller's local notion of a live row's work.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct BoardOptions {
    pub project: Option<String>,
    pub bot: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pr: Option<String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub pr_states: BTreeMap<String, PrState>,
}

fn passes_pr(session: &ProjectSession, opts: &BoardOptions) -> bool {
    let Some(filter) = opts.pr.as_deref().filter(|filter| *filter != "any") else { return true };
    opts.pr_states.get(&session.workspace_id).is_none_or(|state| match filter {
        "open" => *state == PrState::Open,
        "draft" => *state == PrState::Draft,
        "merged" => *state == PrState::Merged,
        "closed" => *state == PrState::Closed,
        "none" => *state == PrState::None,
        _ => false,
    })
}

/// Where a session stands under the caller's live-status predicate.
pub fn column_of_with(session: &ProjectSession, working: impl Fn(&ProjectSession) -> bool) -> BoardColumn {
    if session.asking == Some(true) { BoardColumn::Needs } else if working(session) { BoardColumn::Working } else { BoardColumn::Done }
}

/// A session's shared working status, rather than one off-screen chat's override.
pub fn column_of(session: &ProjectSession) -> BoardColumn { column_of_with(session, |s| is_working(s.status.as_ref())) }

/// A room waiting for a person, running or queued, or idle.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RoomSummary {
    pub id: String,
    pub name: String,
    pub topic: Option<String>,
    pub archived: bool,
    pub workspace_id: String,
    pub lead_name: Option<String>,
    pub member_count: f64,
    pub bot_ids: Vec<String>,
    pub status: String,
    pub pending_count: f64,
    pub last_activity_at: Option<f64>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

pub fn room_column_of(room: &RoomSummary) -> BoardColumn {
    match room.status.as_str() {
        "waiting" => BoardColumn::Needs,
        "running" | "queued" => BoardColumn::Working,
        _ => BoardColumn::Done,
    }
}

fn by_recency(a: &ProjectSession, b: &ProjectSession) -> std::cmp::Ordering { recency(b).total_cmp(&recency(a)) }

/// Every unarchived matching session, with visible delegated children nested by live parent id.
pub fn board_cards_with(overview: &SessionsOverview, opts: &BoardOptions, working: impl Fn(&ProjectSession) -> bool) -> BoardCards {
    let visible = overview.sessions.iter().filter(|s| {
        s.archived != Some(true)
            && opts.project.as_ref().is_none_or(|project| project.is_empty() || project == &s.workspace_id)
            && opts.bot.as_ref().is_none_or(|bot| bot.is_empty() || s.bot.as_ref() == Some(bot))
            && passes_pr(s, opts)
    }).cloned().collect::<Vec<_>>();
    let by_live_chat = visible.iter().filter_map(|s| s.live_chat_id.as_ref().map(|id| (id.clone(), s.id.clone()))).collect::<HashMap<_, _>>();
    let mut nested = HashSet::new();
    let mut children_of = HashMap::<String, Vec<ProjectSession>>::new();
    for session in &visible {
        let parent = session.lineage.as_ref().and_then(|lineage| by_live_chat.get(&lineage.parent_chat_id));
        let Some(parent) = parent.filter(|parent| **parent != session.id) else { continue };
        nested.insert(session.id.clone());
        children_of.entry(parent.clone()).or_default().push(session.clone());
    }
    let mut out = BoardCards::default();
    for session in visible {
        if nested.contains(&session.id) { continue; }
        let cards = match column_of_with(&session, &working) { BoardColumn::Needs => &mut out.needs, BoardColumn::Working => &mut out.working, BoardColumn::Done => &mut out.done };
        let mut children = children_of.remove(&session.id).unwrap_or_default();
        children.sort_by(by_recency);
        cards.push(BoardCard { session, children });
    }
    out.needs.sort_by(|a, b| by_recency(&a.session, &b.session));
    out.working.sort_by(|a, b| by_recency(&a.session, &b.session));
    out.done.sort_by(|a, b| by_recency(&a.session, &b.session));
    out
}

pub fn board_cards(overview: &SessionsOverview, opts: &BoardOptions) -> BoardCards {
    board_cards_with(overview, opts, |s| is_working(s.status.as_ref()))
}

/// The number of cards, not their nested children.
/// The number of cards, not their nested children.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BoardCounts {
    pub needs: usize,
    pub working: usize,
    pub done: usize,
}

pub fn board_counts<T>(cards: &BoardColumns<T>) -> BoardCounts {
    BoardCounts { needs: cards.needs.len(), working: cards.working.len(), done: cards.done.len() }
}

/// Any board's three lists, shared by session and room counts.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct BoardColumns<T> {
    pub needs: Vec<T>,
    pub working: Vec<T>,
    pub done: Vec<T>,
}

/// An unarchived room by column, with filters and newest-activity ordering.
pub fn board_rooms(rooms: &[RoomSummary], opts: &BoardOptions) -> BoardColumns<RoomSummary> {
    let mut out = BoardColumns::default();
    for room in rooms {
        if room.archived
            || opts.project.as_ref().is_some_and(|project| !project.is_empty() && project != &room.workspace_id)
            || opts.bot.as_ref().is_some_and(|bot| !bot.is_empty() && !room.bot_ids.contains(bot))
        { continue; }
        let rows = match room_column_of(room) { BoardColumn::Needs => &mut out.needs, BoardColumn::Working => &mut out.working, BoardColumn::Done => &mut out.done };
        rows.push(room.clone());
    }
    for rows in [&mut out.needs, &mut out.working, &mut out.done] {
        rows.sort_by(|a, b| b.last_activity_at.unwrap_or(0.0).total_cmp(&a.last_activity_at.unwrap_or(0.0)).then_with(|| a.name.cmp(&b.name)));
    }
    out
}

/// One bot the filter offers, with its count of unarchived sessions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BotChoice {
    pub id: String,
    pub name: String,
    pub count: usize,
}

/// Every supplied bot profile, most sessions first. Missing profiles mean no choices.
pub fn board_bots(overview: &SessionsOverview, bots: Option<&[BotProfile]>) -> Vec<BotChoice> {
    let Some(bots) = bots else { return vec![] };
    let mut counts = HashMap::<&str, usize>::new();
    for session in &overview.sessions {
        if session.archived != Some(true) && let Some(bot) = &session.bot { *counts.entry(bot).or_default() += 1; }
    }
    let mut choices = bots.iter().map(|bot| BotChoice { id: bot.id.clone(), name: bot.name.clone(), count: counts.get(bot.id.as_str()).copied().unwrap_or(0) }).collect::<Vec<_>>();
    choices.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.name.cmp(&b.name)));
    choices
}

/// A card's visible title, without a bot's hidden board envelope.
pub fn card_title(session: &ProjectSession) -> String {
    let title = plain_title(&session.title);
    if !title.is_empty() { title } else if session.bot.as_ref().is_some_and(|bot| !bot.is_empty()) { "Bot chat".into() } else { "New chat".into() }
}

/// The project's pull request as a badge's words and link.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrBadge { pub words: String, pub url: String }

pub fn pr_badge(session: &ProjectSession, prs: Option<&BTreeMap<String, Option<PullRequestShape>>>) -> Option<PrBadge> {
    let pr = prs?.get(&session.workspace_id)?.as_ref()?;
    let words = match pr_state_of(Some(pr)) { PrState::Open => "PR open", PrState::Draft => "PR draft", PrState::Merged => "PR merged", PrState::Closed | PrState::None => "PR closed" };
    Some(PrBadge { words: words.into(), url: pr.url.clone() })
}

/// A workspace with the number of unarchived cards it would show.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BoardProject {
    #[serde(flatten)]
    pub workspace: Workspace,
    pub count: usize,
}

pub fn board_projects(overview: &SessionsOverview) -> Vec<BoardProject> {
    let mut counts = HashMap::<&str, usize>::new();
    for session in &overview.sessions {
        if session.archived != Some(true) { *counts.entry(&session.workspace_id).or_default() += 1; }
    }
    let mut projects = overview.workspaces.iter().filter_map(|workspace| {
        let count = counts.get(workspace.id.as_str()).copied().unwrap_or(0);
        (count > 0).then(|| BoardProject { workspace: workspace.clone(), count })
    }).collect::<Vec<_>>();
    projects.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.workspace.name.cmp(&b.workspace.name)));
    projects
}

/// The delegated child's mesh host, if it runs on another machine.
pub fn child_host(child: &ProjectSession) -> Option<String> {
    child.lineage.as_ref()?.host.as_ref().filter(|host| !host.is_empty()).map(|host| format!("@{host}"))
}

/// The agent-published status comment, or its state when the comment is empty.
pub fn card_status_line(session: &ProjectSession) -> Option<String> {
    let line = session.agent_status.as_ref()?;
    Some(if line.comment.is_empty() { match line.state { crate::session_groups::AgentStatusState::Working => "working", crate::session_groups::AgentStatusState::Blocked => "blocked", crate::session_groups::AgentStatusState::Review => "review", crate::session_groups::AgentStatusState::Done => "done" }.into() } else { line.comment.clone() })
}

#[cfg(test)]
mod tests {
    use super::*;
    use awui_client::{ChatStatus, Workspace};
    use crate::session_groups::{AgentStatusLine, AgentStatusState, ChatLineage};

    const NOW: f64 = 1_793_102_400_000.0;
    fn at(hours_ago: f64) -> String { crate::session_groups::tests::iso_utc(NOW - hours_ago * 3_600_000.0) }
    fn session(id: &str) -> ProjectSession { ProjectSession { id: id.into(), harness_id: "pi".into(), title: id.into(), updated_at: Some(at(1.0)), workspace_id: "w".into(), ..Default::default() } }
    fn overview() -> SessionsOverview {
        let ws = |id: &str, name: &str| Workspace { id: id.into(), path: format!("/{id}"), name: name.into(), direnv: None };
        let lineage = |task: &str, parent: &str| ChatLineage { task_id: task.into(), parent_chat_id: parent.into(), ..Default::default() };
        SessionsOverview {
            workspaces: vec![ws("w", "alpha"), ws("v", "beta")],
            sessions: vec![
                ProjectSession { updated_at: Some(at(2.0)), asking: Some(true), live_chat_id: Some("c-ask".into()), ..session("ask") },
                ProjectSession { updated_at: Some(at(1.0)), status: Some(ChatStatus::Running), live_chat_id: Some("c-busy".into()), ..session("busy") },
                ProjectSession { updated_at: Some(at(3.0)), status: Some(ChatStatus::Idle), live_chat_id: Some("c-quiet".into()), ..session("quiet") },
                ProjectSession { archived: Some(true), ..session("gone") },
                ProjectSession { updated_at: Some(at(4.0)), workspace_id: "v".into(), live_chat_id: Some("c-other".into()), ..session("other") },
                ProjectSession { updated_at: Some(at(0.5)), status: Some(ChatStatus::Running), live_chat_id: Some("c-kid".into()), lineage: Some(lineage("t1", "c-busy")), ..session("kid") },
                ProjectSession { live_chat_id: Some("c-orphan".into()), lineage: Some(lineage("t2", "c-elsewhere")), ..session("orphan") },
            ], ..Default::default()
        }
    }
    fn ids(cards: &BoardCards) -> Vec<String> { [&cards.needs, &cards.working, &cards.done].into_iter().flatten().map(|c| c.session.id.clone()).collect() }
    fn room(id: &str, status: &str) -> RoomSummary { RoomSummary { id: id.into(), name: id.into(), workspace_id: "w".into(), status: status.into(), last_activity_at: Some(NOW - 3_600_000.0), ..Default::default() } }
    fn bot(id: &str, name: &str) -> BotProfile { BotProfile { id: id.into(), name: name.into(), ..Default::default() } }

    #[test]
    fn columns_split_and_nest_delegated_children() {
        let cards = board_cards(&overview(), &BoardOptions::default());
        assert_eq!(cards.needs.iter().map(|c| c.session.id.as_str()).collect::<Vec<_>>(), ["ask"]);
        assert_eq!(cards.working.iter().map(|c| c.session.id.as_str()).collect::<Vec<_>>(), ["busy"]);
        assert_eq!(cards.done.iter().map(|c| c.session.id.as_str()).collect::<Vec<_>>(), ["orphan", "quiet", "other"]);
        assert_eq!(cards.working[0].children.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), ["kid"]);
        assert!(!ids(&cards).contains(&"kid".into()));
        assert_eq!(board_counts(&BoardColumns { needs: cards.needs.clone(), working: cards.working.clone(), done: cards.done.clone() }), BoardCounts { needs: 1, working: 1, done: 3 });
        assert_eq!(column_of_with(&ProjectSession { status: Some(ChatStatus::Idle), ..session("x") }, |_| true), BoardColumn::Working);
        assert_eq!(column_of(&ProjectSession { asking: Some(true), status: Some(ChatStatus::Running), ..session("x") }), BoardColumn::Needs);
        assert_eq!(ids(&board_cards(&overview(), &BoardOptions { project: Some("v".into()), ..Default::default() })), ["other"]);
    }

    #[test]
    fn mesh_hosts_and_card_lines_are_optional() {
        let remote = ProjectSession { lineage: Some(ChatLineage { host: Some("lab-vm-3".into()), ..Default::default() }), ..session("remote") };
        assert_eq!(child_host(&remote).as_deref(), Some("@lab-vm-3"));
        assert_eq!(child_host(&session("local")), None);
        let line = ProjectSession { agent_status: Some(AgentStatusLine { state: AgentStatusState::Blocked, comment: "waiting on CI".into(), at: 1 }), ..session("a") };
        assert_eq!(card_status_line(&line).as_deref(), Some("waiting on CI"));
        let done = ProjectSession { agent_status: Some(AgentStatusLine { state: AgentStatusState::Done, comment: String::new(), at: 1 }), ..session("a") };
        assert_eq!(card_status_line(&done).as_deref(), Some("done"));
        assert_eq!(card_status_line(&session("a")), None);
    }

    #[test]
    fn pull_requests_filter_and_badge() {
        let pr = PullRequestShape { url: "https://x/1".into(), title: String::new(), state: "OPEN".into(), is_draft: false };
        assert_eq!(pr_state_of(Some(&pr)), PrState::Open);
        assert_eq!(pr_state_of(Some(&PullRequestShape { is_draft: true, ..pr.clone() })), PrState::Draft);
        assert_eq!(pr_state_of(Some(&PullRequestShape { state: "MERGED".into(), ..pr.clone() })), PrState::Merged);
        assert_eq!(pr_state_of(Some(&PullRequestShape { state: "CLOSED".into(), ..pr.clone() })), PrState::Closed);
        assert_eq!(pr_state_of(None), PrState::None);
        let opts = BoardOptions { pr: Some("open".into()), pr_states: BTreeMap::from([("w".into(), PrState::Open), ("v".into(), PrState::None)]), ..Default::default() };
        assert_eq!(ids(&board_cards(&overview(), &opts)), ["ask", "busy", "orphan", "quiet"]);
        assert_eq!(ids(&board_cards(&overview(), &BoardOptions { pr: Some("none".into()), ..opts })), ["other"]);
        let unknown = BoardOptions { pr: Some("open".into()), ..Default::default() };
        assert_eq!(board_cards(&overview(), &unknown).done.iter().map(|c| c.session.id.as_str()).collect::<Vec<_>>(), ["orphan", "quiet", "other"]);
        let prs = BTreeMap::from([("w".into(), Some(PullRequestShape { is_draft: true, ..pr }))]);
        assert_eq!(pr_badge(&session("a"), Some(&prs)), Some(PrBadge { words: "PR draft".into(), url: "https://x/1".into() }));
        assert_eq!(pr_badge(&session("a"), Some(&BTreeMap::from([("w".into(), None)]))), None);
    }

    #[test]
    fn projects_and_bot_envelopes_supply_card_headings() {
        assert_eq!(board_projects(&overview()).into_iter().map(|p| (p.workspace.name, p.count)).collect::<Vec<_>>(), [("alpha".into(), 5), ("beta".into(), 1)]);
        let envelope = ProjectSession { bot: Some("b1".into()), title: "<<<AWUI_BOARD_CONTROL\n{\"version\":1,\"bot\":{\"id\":\"b1\"}}\nAWUI_BOARD_CONTROL\nask about the failing test".into(), ..session("a") };
        assert_eq!(card_title(&envelope), "ask about the failing test");
        let cut = ProjectSession { title: "<<<AWUI_BOARD_CONTROL\n{\"version\":1,\"bot\":{\"id\"".into(), ..envelope };
        assert_eq!(card_title(&cut), "Bot chat");
    }

    #[test]
    fn rooms_filter_and_sort_by_activity() {
        assert_eq!(room_column_of(&room("a", "waiting")), BoardColumn::Needs);
        assert_eq!(room_column_of(&room("a", "running")), BoardColumn::Working);
        assert_eq!(room_column_of(&room("a", "queued")), BoardColumn::Working);
        assert_eq!(room_column_of(&room("a", "idle")), BoardColumn::Done);
        let rooms = vec![
            RoomSummary { last_activity_at: Some(NOW - 2_000.0), ..room("waiting", "waiting") },
            RoomSummary { last_activity_at: Some(NOW - 1_000.0), ..room("going", "running") },
            RoomSummary { last_activity_at: Some(NOW - 5_000.0), ..room("queued", "queued") },
            room("idle", "idle"), RoomSummary { archived: true, ..room("archived", "idle") },
        ];
        assert_eq!((&board_rooms(&rooms, &BoardOptions::default()).working).iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), ["going", "queued"]);
        let mine = RoomSummary { bot_ids: vec!["b1".into()], ..room("mine", "waiting") };
        let other_project = RoomSummary { workspace_id: "v".into(), bot_ids: vec!["b1".into()], ..room("other-project", "waiting") };
        let other_bot = RoomSummary { bot_ids: vec!["b2".into()], ..room("other-bot", "waiting") };
        let rooms = vec![mine, other_project, other_bot];
        assert_eq!((&board_rooms(&rooms, &BoardOptions::default()).needs).iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), ["mine", "other-bot", "other-project"]);
        assert_eq!((&board_rooms(&rooms, &BoardOptions { project: Some("w".into()), ..Default::default() }).needs).iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), ["mine", "other-bot"]);
        assert_eq!((&board_rooms(&rooms, &BoardOptions { bot: Some("b1".into()), ..Default::default() }).needs).iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), ["mine", "other-project"]);
    }

    #[test]
    fn bots_filter_across_harnesses_and_count_profiles() {
        let tagged = SessionsOverview { sessions: vec![
            ProjectSession { harness_id: "fake".into(), bot: Some("b1".into()), updated_at: Some(at(2.0)), ..session("one-first") },
            ProjectSession { harness_id: "fake-b".into(), bot: Some("b1".into()), ..session("one-second") },
            ProjectSession { harness_id: "fake-b".into(), bot: Some("b2".into()), updated_at: Some(at(3.0)), ..session("two") },
            ProjectSession { updated_at: Some(at(4.0)), ..session("plain") },
            ProjectSession { bot: Some("b1".into()), archived: Some(true), ..session("gone-tagged") },
        ], ..Default::default() };
        assert_eq!(ids(&board_cards(&tagged, &BoardOptions { bot: Some("b1".into()), ..Default::default() })), ["one-second", "one-first"]);
        assert!(ids(&board_cards(&tagged, &BoardOptions::default())).contains(&"plain".into()));
        assert_eq!(ids(&board_cards(&tagged, &BoardOptions { bot: Some("b2".into()), ..Default::default() })), ["two"]);
        assert_eq!(board_bots(&tagged, None), vec![]);
        assert_eq!(board_bots(&tagged, Some(&[bot("b1", "Fake bot"), bot("b2", "Other bot"), bot("b3", "Idle bot")])), vec![BotChoice { id: "b1".into(), name: "Fake bot".into(), count: 2 }, BotChoice { id: "b2".into(), name: "Other bot".into(), count: 1 }, BotChoice { id: "b3".into(), name: "Idle bot".into(), count: 0 }]);
    }
}
