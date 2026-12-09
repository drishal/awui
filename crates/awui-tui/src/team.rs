//! Read-only bots and their threads. Grouping, order, facts, and opening rules
//! come from awui-view; the server remains the one owner of sessions.
use std::collections::BTreeSet;
use awui_view::session_groups::BotProfile;
use awui_view::team::{BuildTeamInput, TeamModel};
use crate::app::App;

#[derive(Default)]
pub struct Team {
    /// Null profiles are still being read and must not draw an empty bot list.
    pub model: Option<TeamModel>,
    pub selected: usize,
    pub folded: BTreeSet<String>,
}

pub fn refresh(app: &mut App, open: bool) {
    match (app.client.bots(), app.client.sessions(), app.client.bootstrap()) {
        (Ok(profiles), Ok(overview), Ok(bootstrap)) => {
            let bots: Vec<BotProfile> = profiles.into_iter().filter_map(|profile| serde_json::from_value(profile).ok()).collect();
            let sessions: Vec<awui_view::session_groups::ProjectSession> = overview.sessions.iter().map(crate::sidebar_nav::project_session).filter(|session| session.bot.is_some()).collect();
            let input = BuildTeamInput { bots: Some(bots), sessions, harnesses: bootstrap.harnesses, ..Default::default() };
            if open || app.team.is_none() {
                let (selected, folded) = if open { (0, Default::default()) } else { app.team.as_ref().map(|team| (team.selected, team.folded.clone())).unwrap_or_default() };
                app.team = Some(Team { model: Some(awui_view::team::build_team(&input)), selected, folded });
            }
            else if let Some(team) = &mut app.team { team.model = Some(awui_view::team::build_team(&input)); }
            if open { app.pane = Some(crate::panes::PaneKind::Team); }
        }
        (bots, sessions, _) => {
            app.notice = match (bots.err(), sessions.err()) {
                (Some(bot), Some(session)) => format!("Could not read the team: {bot} · {session}"),
                (Some(bot), None) => format!("Could not read the bot profiles: {bot}"),
                (None, Some(session)) => format!("Could not read the team's threads: {session}"),
                (None, None) => "Could not read the harnesses.".into(),
            };
        }
    }
}

pub fn rows(app: &App) -> Vec<awui_view::tui_tasks::TeamRow> {
    app.team.as_ref().and_then(|team| team.model.as_ref()).map(|model| awui_view::tui_tasks::team_rows(model, &app.team.as_ref().map(|team| &team.folded).cloned().unwrap_or_default())).unwrap_or_default()
}

pub fn toggle(app: &mut App, row: &awui_view::tui_tasks::TeamRow) {
    let awui_view::tui_tasks::TeamRow::Bot { bot, .. } = row else { return };
    if let Some(team) = &mut app.team { team.folded = awui_view::tui_tasks::toggle_team_fold(&team.folded, &awui_view::tui_tasks::team_bot_key(bot)); }
}

pub fn open_thread(app: &mut App, thread: &awui_view::team::TeamThread) {
    let reason = app.boot.as_ref().map(|boot| awui_view::tui_tasks::open_thread_reason(&boot.harnesses, thread)).unwrap_or(Some("This server's harness list is not available.".into()));
    if let Some(reason) = reason { app.notice = reason; return; }
    crate::panes::close(app);
    let session = thread.session.clone();
    if app.rows.iter().any(|row| row.session().is_some_and(|candidate| candidate.id == session.id)) {
        app.open_row_by_id(&session.id, false);
        return;
    }
    if let Err(error) = app.open_external(&session.harness_id, &session.workspace_id, &session.id, session.live_chat_id.as_deref()) { app.notice = format!("Could not open the thread: {error}"); }
}
