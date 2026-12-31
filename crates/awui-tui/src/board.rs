//! Board's agents dashboard and read-only rooms. Room snapshots use the shared
//! `room_state` fold; mention completion and submission never draft names for the server.
use awui_view::dashboard::{BOARD_COLUMNS, BoardColumn, BoardOptions, RoomSummary, board_cards, card_status_line, card_title};
use awui_view::room_mentions::{RoomMember, resolve_mentions};
use awui_view::room_state::RoomState;
use awui_view::session_groups::ProjectSession;
use crate::app::App;

#[derive(Default)]
pub struct Board {
    pub rooms_focus: bool,
    pub column: usize,
    pub cursor: usize,
    pub project: Option<String>,
    pub pr: usize,
    pub prs: std::collections::BTreeMap<String, awui_view::dashboard::PrState>,
}

impl Board {
    pub fn options(&self) -> BoardOptions { BoardOptions { project: self.project.clone(), pr: Some(awui_view::dashboard::PR_FILTERS[self.pr].into()), pr_states: self.prs.clone(), ..Default::default() } }
    pub fn column_id(&self) -> BoardColumn { BOARD_COLUMNS[self.column.min(2)] }
    pub fn cards(&self, app: &App) -> awui_view::dashboard::BoardCards { board_cards(&app.view_overview(), &self.options()) }
}

#[derive(Default)]
pub struct Rooms {
    pub rooms: Vec<RoomSummary>,
    pub selected: usize,
    pub open: Option<String>,
    pub state: Option<RoomState>,
    pub draft: String,
    pub composing: bool,
    /// Waiting for an explicit second Enter, rather than sending on the first by accident.
    pub submit_ready: bool,
}

pub fn open(app: &mut App, rooms: bool) {
    app.board = Some(Board::default());
    read_prs(app);
    app.pane = Some(crate::panes::PaneKind::Board);
    if rooms {
        match app.client.rooms() {
            Ok(rooms) => { app.rooms = Some(Rooms { rooms: rooms.into_iter().filter_map(|room| serde_json::from_value(room).ok()).collect(), ..Default::default() }); }
            Err(error) => app.notice = format!("Could not read the rooms: {error}"),
        }
    } else { app.notice.clear(); }
}
/// The pull request marks fill in after the board is up: each asks `gh`, up to eight in a row.
fn read_prs(app: &mut App) {
    if app.reading("board prs") { return; }
    let projects = awui_view::dashboard::board_projects(&app.view_overview()).into_iter().take(8).map(|project| project.workspace.id).collect::<Vec<_>>();
    let client = app.client.clone();
    app.later("board prs", move || projects.into_iter().filter_map(|id| {
        let pr = client.github_pr(&id).ok().flatten().map(|pr| awui_view::dashboard::PullRequestShape { url: pr.url, title: pr.title, state: format!("{:?}", pr.state).to_uppercase(), is_draft: pr.is_draft })?;
        Some((id, awui_view::dashboard::pr_state_of(Some(&pr))))
    }).collect::<Vec<_>>(), |app, prs| if let Some(board) = &mut app.board { board.prs.extend(prs); });
}

pub fn cards(app: &App) -> awui_view::dashboard::BoardCards { app.board.as_ref().map(|board| board.cards(app)).unwrap_or_default() }
pub fn for_column(cards: &awui_view::dashboard::BoardCards, column: BoardColumn) -> &[awui_view::dashboard::BoardCard] {
    match column { BoardColumn::Needs => &cards.needs, BoardColumn::Working => &cards.working, BoardColumn::Done => &cards.done }
}
pub fn selected(app: &App) -> Option<awui_view::dashboard::BoardCard> {
    let board = app.board.as_ref()?;
    for_column(&cards(app), board.column_id()).get(board.cursor).cloned()
}
pub fn clamp(app: &mut App) {
    let count = app.board.as_ref().map_or(0, |board| for_column(&cards(app), board.column_id()).len());
    if let Some(board) = &mut app.board { board.cursor = board.cursor.min(count.saturating_sub(1)); }
}
pub fn cycle_project(app: &mut App) {
    let projects = awui_view::dashboard::board_projects(&app.view_overview());
    let Some(board) = &mut app.board else { return };
    let current = board.project.as_ref().and_then(|project| projects.iter().position(|candidate| &candidate.workspace.id == project));
    board.project = match current { None => projects.first().map(|project| project.workspace.id.clone()), Some(index) if index + 1 == projects.len() => None, Some(index) => projects.get(index + 1).map(|project| project.workspace.id.clone()) };
}
pub fn open_selected(app: &mut App) {
    let Some(card) = selected(app) else { app.notice = "Nothing in this column to open.".into(); return };
    app.pane = None;
    if let Err(error) = app.open_external(&card.session.harness_id, &card.session.workspace_id, &card.session.id, card.session.live_chat_id.as_deref()) { app.notice = format!("Could not open the chat: {error}"); }
}

pub fn project_name(app: &App, id: &str) -> String { app.overview.workspaces.iter().find(|workspace| workspace.id == id).map(|workspace| workspace.name.clone()).unwrap_or_default() }
pub fn session_title(session: &ProjectSession) -> String { card_title(session) }
pub fn card_detail(session: &ProjectSession) -> String { card_status_line(session).unwrap_or_default() }

pub fn open_room(app: &mut App) {
    let Some(room) = app.rooms.as_ref().and_then(|rooms| rooms.rooms.get(rooms.selected)).cloned() else { return };
    match app.client.room(&room.id) {
        Ok(snapshot) => {
            let state = awui_view::room_state::apply_events(None, &[serde_json::json!({"type":"snapshot", "snapshot": snapshot})]);
            if let Some(rooms) = &mut app.rooms { rooms.state = state; rooms.open = Some(room.id.clone()); rooms.draft.clear(); rooms.composing = false; rooms.submit_ready = false; }
        }
        Err(error) => app.notice = format!("Could not open the room: {error}"),
    }
}

pub fn members(state: Option<&RoomState>) -> Vec<RoomMember> {
    state.and_then(|state| state.room.get("members")).and_then(serde_json::Value::as_array).into_iter().flatten().filter_map(|member| serde_json::from_value(member.clone()).ok()).collect()
}

pub fn send(app: &mut App) {
    let Some(rooms) = &mut app.rooms else { return };
    if rooms.draft.trim().is_empty() { app.notice = "Type a room message first.".into(); return; }
    if !rooms.submit_ready { rooms.submit_ready = true; return; }
    let Some(id) = rooms.open.clone() else { return };
    let text = std::mem::take(&mut rooms.draft);
    let resolved = resolve_mentions(&text, &members(rooms.state.as_ref()));
    if !resolved.unknown.is_empty() { rooms.draft = text; rooms.submit_ready = false; app.notice = format!("Unknown or disabled room handles: @{}", resolved.unknown.join(", @")); return; }
    let result = app.client.room_message(&id, &text, &resolved.ids);
    match result {
        Ok(_) => { if let Some(rooms) = &mut app.rooms { rooms.submit_ready = false; rooms.composing = false; } app.notice = "Message accepted by the room.".into(); open_room(app); }
        Err(error) => { if let Some(rooms) = &mut app.rooms { rooms.draft = text; rooms.submit_ready = false; } app.notice = format!("Could not send the room message: {error}"); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cards_keep_children_and_rooms_fold_their_snapshot_once() {
        let mut app = App::new("http://127.0.0.1:9".into(), awui_client::Client::new("http://127.0.0.1:9").unwrap(), serde_json::from_value(serde_json::json!({
            "workspaces":[{"id":"w","name":"Project","path":"/p"}],
            "sessions":[{"id":"s","harnessId":"fake","title":"Needs review","workspaceId":"w","asking":true,"liveChatId":"parent"},
            {"id":"kid","harnessId":"fake","title":"Worker","workspaceId":"w","liveChatId":"child","lineage":{"kind":"delegate","taskId":"t","parentChatId":"parent","depth":1}}]
        })).unwrap(), crate::theme::Theme::default(), String::new());
        let model = app.view_overview();
        assert_eq!(model.sessions.len(), 2, "sidebar records: {:?}", app.rows);
        assert!(model.sessions[0].asking == Some(true), "parent asking field is preserved");
        assert!(model.sessions[1].lineage.is_some(), "child lineage is preserved");
        app.board = Some(Board::default());
        assert_eq!(cards(&app).needs.len(), 1);
        let snapshot = serde_json::json!({"room":{"id":"r","name":"Review","members":[{"id":"a","handle":"atlas","enabled":true,"rank":0}]},"records":[{"kind":"user","id":"u","seq":1,"text":"hello @atlas"}],"lastEventId":2});
        let state = awui_view::room_state::apply_events(None, &[serde_json::json!({"type":"snapshot", "snapshot":snapshot})]);
        assert_eq!(state.unwrap().records.len(), 1);
    }
}
