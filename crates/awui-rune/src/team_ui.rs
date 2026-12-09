//! Team in the sidebar: named bot profiles, then Board rooms. The pure `team` model owns ordering,
//! capabilities and spend; the room rows follow `RoomList.tsx` and board.css. Reads happen on a worker
//! and arrive over the window's channel. No read starts a bot session or changes a room.

use awui_view::dashboard::RoomSummary;
use awui_view::session_groups::{BotProfile, ProjectSession, SessionsOverview};
use awui_view::team::{BuildTeamInput, TeamModel, TeamRoutineInput, build_team};
use rune::{Color, El, TextEdit, Transition, col, el, row, text};
use crate::theme::{self, Theme};
use crate::ui::{icon, icon_button, icons};
use crate::State;

/// The Team sidebar replaces the inbox's session rows, not its project chrome.
/// The room on screen. Its snapshot, event stream and sends share one id; a new room drops the old stream.
#[derive(Default)]
pub struct RoomUiState {
    pub view: bool,
    pub state: Option<awui_view::room_state::RoomState>,
    pub draft: TextEdit,
    pub open_consults: std::collections::HashSet<String>,
    pub busy: Option<&'static str>,
    pub error: Option<String>,
    pub stream_failed: Option<String>,
    pub members_open: bool,
}

/// A live room's responses. The generation belongs to State, so a late read cannot replace a newer room.
pub enum RoomReply {
    Snapshot { seq: u64, value: Result<serde_json::Value, String> },
    Event { seq: u64, events: Vec<serde_json::Value> },
    Failed { seq: u64, error: String },
    Sent { seq: u64, value: Result<serde_json::Value, String> },
    SentText { seq: u64 },
}

/// One SSE connection per open room, interrupted by dropping its client. The room fold is the only transcript.
pub struct RoomStream {
    pub stop: awui_client::Interrupter,
    pub worker: Option<std::thread::JoinHandle<()>>,
}


impl Drop for RoomStream {
    fn drop(&mut self) {
        self.stop.clone().interrupt();
        if let Some(worker) = self.worker.take() { let _ = worker.join(); }
    }
}

/// The fixture follows the same `room_state` snapshot path as the live endpoint.
pub fn room_snapshot(room: serde_json::Value) -> awui_view::room_state::RoomState {
    awui_view::room_state::room_state_from_snapshot(&room, room["room"]["id"].as_str().unwrap_or_default())
}
#[derive(Default)]
pub struct TeamState {
    pub sidebar: bool,
    pub bots: Option<Vec<BotProfile>>,
    pub rooms: Option<Vec<RoomSummary>>,
    pub sessions: Vec<ProjectSession>,
    pub harnesses: Vec<awui_client::HarnessStatus>,
    pub routines: Option<Vec<TeamRoutineInput>>,
    pub rooms_open: bool,
    pub archived_open: bool,
    pub active_room: Option<String>,
    pub error: Option<String>,
    pub loading: bool,
}

/// Everything one refresh reads; each optional list retains its last good value on a failed read.
pub struct TeamRead {
    pub bots: Option<Vec<BotProfile>>,
    pub rooms: Option<Vec<RoomSummary>>,
    pub sessions: Vec<ProjectSession>,
    pub harnesses: Vec<awui_client::HarnessStatus>,
    pub routines: Option<Vec<TeamRoutineInput>>,
    pub error: Option<String>,
}

pub fn read(base: &str) -> Result<TeamRead, String> {
    let client = awui_client::Client::new(base).map_err(|e| e.to_string())?;
    let sessions: SessionsOverview = crate::inbox::fetch(base)?;
    let bots = client.bots().map_err(|e| e.to_string()).and_then(|values| values.into_iter().map(|value| serde_json::from_value(value).map_err(|e| e.to_string())).collect::<Result<Vec<_>, _>>());
    let rooms = client.rooms().map_err(|e| e.to_string()).and_then(|values| values.into_iter().map(|value| serde_json::from_value(value).map_err(|e| e.to_string())).collect::<Result<Vec<_>, _>>());
    let harnesses = client.bootstrap().map(|boot| boot.harnesses).map_err(|e| e.to_string());
    let mut errors = Vec::new();
    if let Err(error) = &bots { errors.push(error.clone()); }
    if let Err(error) = &rooms { errors.push(error.clone()); }
    if let Err(error) = &harnesses { errors.push(error.clone()); }
    let error = errors.join(" · ");
    Ok(TeamRead {
        bots: bots.ok(),
        rooms: rooms.ok(),
        sessions: sessions.sessions,
        harnesses: harnesses.unwrap_or_default(),
        routines: None,
        error: (!error.is_empty()).then_some(error),
    })
}

/// The room list follows recent activity, then name, rather than the server's incidental order.
pub fn sort_rooms(rooms: &mut [RoomSummary]) {
    rooms.sort_by(|a, b| b.last_activity_at.unwrap_or(0.0).total_cmp(&a.last_activity_at.unwrap_or(0.0)).then_with(|| a.name.cmp(&b.name)));
}

impl TeamState {
    pub fn model(&self) -> TeamModel {
        build_team(&BuildTeamInput { bots: self.bots.clone(), sessions: self.sessions.clone(), rooms: self.rooms.clone().unwrap_or_default(), harnesses: self.harnesses.clone(), routines: self.routines.clone() })
    }

    pub fn apply_read(&mut self, read: TeamRead) {
        if read.bots.is_some() { self.bots = read.bots; }
        if read.rooms.is_some() { self.rooms = read.rooms; }
        self.sessions = read.sessions;
        if !read.harnesses.is_empty() { self.harnesses = read.harnesses; }
        self.routines = read.routines;
        self.error = read.error;
        self.loading = false;
        if self.rooms.as_ref().is_some_and(|rooms| !rooms.is_empty()) { self.rooms_open = true; }
    }

    /// A believable no-server roster for the stills, in the same model a live read fills.
    pub fn sample() -> Self {
        let bots = vec![
            BotProfile { id: "atlas".into(), name: "Atlas".into(), harness_id: Some("pi".into()), role: Some("lead".into()), model: Some("deepseek-v4.1-flash".into()), permission_mode: Some("default".into()), ..Default::default() },
            BotProfile { id: "scout".into(), name: "Scout".into(), harness_id: Some("claude".into()), role: Some("research".into()), model: Some("sonnet-4.6".into()), permission_mode: Some("read-only".into()), ..Default::default() },
        ];
        let rooms = vec![
            RoomSummary { id: "release".into(), name: "Release room".into(), lead_name: Some("Atlas".into()), member_count: 3.0, status: "running".into(), last_activity_at: Some(1.0), ..Default::default() },
            RoomSummary { id: "review".into(), name: "Design review".into(), lead_name: Some("Scout".into()), member_count: 2.0, status: "waiting".into(), pending_count: 1.0, last_activity_at: Some(2.0), ..Default::default() },
        ];
        TeamState { sidebar: true, bots: Some(bots), rooms: Some(rooms), rooms_open: true, ..Default::default() }
    }
}

pub fn open_sidebar(s: &mut State) {
    s.team.sidebar = true;
    if s.base.is_none() && s.team.bots.is_none() { s.team = TeamState::sample(); }
    refresh(s);
}

pub fn refresh(s: &mut State) {
    if s.team.loading { return; }
    let Some(base) = s.base.clone() else { return };
    s.team.loading = true;
    let (tx, rx) = std::sync::mpsc::channel();
    s.team_rx = Some(rx);
    std::thread::spawn(move || { let _ = tx.send(read(&base)); });
}

/// Team replaces only the scroll portion of the ordinary sidebar.
pub fn sidebar(s: &State) -> El {
    let t = &s.theme;
    let model = s.team.model();
    let mut list = col().key("team-list").w_full().grow(1.0).min_h(0.0).scroll(rune::ScrollSpec { stick_bottom: false }).role("list").label("Team").focus_group();
    let bots_head = row().key("team-bots-head").w_full().h(32.0).px(8.0).gap(7.0).center_y()
        .child(icon("bots-mark", icons::AGENTS, 14.0, t.muted))
        .child(text("Bots").font(theme::label()).color(t.text_2))
        .child(el().grow(1.0))
        .child(text(format!("{}", model.bots.len())).font(theme::label()).color(t.muted));
    list = list.child(bots_head);
    for bot in &model.bots {
        let detail = bot.capability.clone().unwrap_or_else(|| "Named agent".into());
        list = list.child(col().key(format!("team-bot-{}", bot.id)).w_full().px(8.0).py(5.0).gap(2.0)
            .child(row().w_full().gap(6.0).center_y().child(el().size(6.0, 6.0).radius(3.0).fill(t.accent)).child(text(bot.name.clone()).font(theme::row_title()).color(t.text).truncate().grow(1.0).min_w(0.0)).child(text(bot.role.clone().unwrap_or_default()).font(theme::label()).color(t.muted).truncate()))
            .child(text(detail).font(theme::label()).color(t.muted).truncate().pl(12.0)));
    }
    if s.team.bots.is_none() { list = list.child(text("Loading bots…").font(theme::small()).color(t.muted).px(8.0).py(6.0)); }
    list = list.child(rooms_section(s));
    if let Some(error) = &s.team.error { list = list.child(text(error.clone()).font(theme::label()).color(t.warn).wrap().px(8.0).py(6.0)); }
    list
}

fn rooms_section(s: &State) -> El {
    let t = &s.theme;
    let mut rooms = s.team.rooms.clone().unwrap_or_default();
    sort_rooms(&mut rooms);
    let live = rooms.iter().filter(|room| !room.archived).count();
    let archived = rooms.iter().filter(|room| room.archived).count();
    let pending: usize = rooms.iter().filter(|room| !room.archived).map(|room| room.pending_count as usize).sum();
    let open = s.team.rooms_open;
    let mut head = row().key("rooms-head").w_full().h(32.0).px(8.0).gap(7.0).center_y().role("button").label(format!("Rooms, {live} rooms")).expanded(open).focusable(true).focus_fill(t.active()).no_focus_ring()
        .on_press(|s: &mut State| s.team.rooms_open = !s.team.rooms_open)
        .child(icon("rooms-mark", icons::ROOMS, 14.0, t.muted))
        .child(text("Rooms").font(theme::label()).color(t.text_2))
        .child(el().grow(1.0))
        .child(text(format!("{live}")).font(theme::label()).color(t.muted));
    if pending > 0 { head = head.child(badge(t, pending, t.warn)); }
    head = head.child(icon_button("refresh-rooms", icons::REFRESH, "Refresh rooms", t.muted, t).size(24.0, 24.0).on_press(|s: &mut State| refresh(s)));
    head = head.child(icon("rooms-chevron", icons::CHEVRON_DOWN, 12.0, t.faint()).rotate(if open { 0.0 } else { -90f32.to_radians() }).motion(theme::SPRING));
    let mut section = col().key("rooms-group").w_full().child(head);
    if !open { return section; }
    let mut body = col().key("rooms-open").w_full().transition(Transition::opacity()).transition_motion(theme::ENTER, theme::LEAVE);
    if s.team.rooms.is_none() { body = body.child(text("Loading rooms…").font(theme::small()).color(t.muted).px(8.0).py(6.0)); }
    for room in rooms.iter().filter(|room| !room.archived || s.team.archived_open) { body = body.child(room_row(s, room)); }
    if archived > 0 {
        body = body.child(row().key("archived-rooms").w_full().h(32.0).px(8.0).gap(7.0).center_y().role("button").label(if s.team.archived_open { "Hide archived rooms".into() } else { format!("Show {archived} archived rooms") }).focusable(true).expanded(s.team.archived_open).hover(t.hover()).on_press(|s: &mut State| s.team.archived_open = !s.team.archived_open)
            .child(icon("archive-mark", icons::ARCHIVE, 13.0, t.muted)).child(text(if s.team.archived_open { "Hide archived rooms".into() } else { format!("{archived} archived") }).font(theme::label()).color(t.muted)));
    }
    section.child(body)
}

fn badge(t: &Theme, count: usize, ink: Color) -> El {
    row().key("pending-badge").min_w(18.0).h(18.0).px(5.0).radius(9.0).center().fill(ink.alpha(0.18)).child(text(format!("{count}")).font(theme::label()).color(ink))
}

fn room_row(s: &State, room: &RoomSummary) -> El {
    let t = &s.theme;
    let status = match room.status.as_str() { "queued" => "Queued", "running" => "Working", "waiting" => "Waiting for you", _ => "Idle" };
    let ink = match room.status.as_str() { "running" | "queued" => t.accent, "waiting" => t.warn, _ => t.muted };
    let selected = s.team.active_room.as_deref() == Some(&room.id);
    let detail = format!("{} · {} bot{}", room.lead_name.as_deref().map(|name| format!("Lead: {name}")).unwrap_or_else(|| "No lead".into()), room.member_count, if room.member_count == 1.0 { "" } else { "s" });
    let mut line = col().key(format!("room-{}", room.id)).w_full().px(8.0).py(4.0).gap(2.0).radius(8.0).role("button").label(format!("Open room {}", room.name)).focusable(true).focus_fill(t.active()).no_focus_ring().hover(t.hover())
        .on_press({ let id = room.id.clone(); move |s: &mut State| crate::room_ui::open(s, &id) });
    if selected { line = line.fill(t.accent.alpha(0.12)); }
    let mut head = row().w_full().min_h(28.0).gap(8.0).center_y().child(el().size(6.0, 6.0).radius(3.0).fill(ink)).child(text(room.name.clone()).font(theme::row_title()).color(if room.archived { t.muted } else { t.text }).truncate().grow(1.0).min_w(0.0));
    if room.pending_count > 0.0 { head = head.child(badge(t, room.pending_count as usize, t.warn)); }
    head = head.child(text(status).font(theme::label()).color(ink));
    line.child(head).child(text(detail).font(theme::label()).color(t.muted).truncate().pl(14.0))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rooms_use_activity_then_name() {
        let mut rooms = vec![
            RoomSummary { id: "old".into(), name: "Old".into(), last_activity_at: Some(1.0), ..Default::default() },
            RoomSummary { id: "a".into(), name: "A".into(), last_activity_at: Some(2.0), ..Default::default() },
            RoomSummary { id: "b".into(), name: "B".into(), last_activity_at: Some(2.0), ..Default::default() },
        ];
        sort_rooms(&mut rooms);
        assert_eq!(rooms.iter().map(|room| room.id.as_str()).collect::<Vec<_>>(), ["a", "b", "old"]);
    }
}
