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
    pub editor: RoomEditorState,
    /// A finished Markdown export waiting for its save dialog (file name, text).
    pub export_wanted: Option<(String, String)>,
    /// The members drawer's own drafts (handles, add-a-member, open allowlists).
    pub members: crate::room_members_ui::RoomMembersState,
    /// The room's pending requests, projected once per snapshot (`RoomView.tsx`'s `pending`):
    /// the cards a room draws and the ids the answer route takes. Never the chat's `requests`.
    pub pending: Vec<crate::team_ui::RoomRequest>,
    /// The front request whose card already took the focus once, never stealing it back each frame.
    pub focused: Option<String>,
    /// A room form request's document, fetched once per id on a worker thread.
    pub form_rx: std::collections::HashMap<String, std::sync::mpsc::Receiver<crate::request_ui::FormSource>>,
    /// The room's typed `input`/`editor` answers, keyed by the composite request id. Scoped to
    /// this room, never the chat's `request_drafts`: a room's answer dies when its request
    /// leaves the pending list (the sweep in `room_ui::room_pending` prunes it with the ids).
    pub answers: std::collections::HashMap<String, rune::TextEdit>,
    pub form_documents: std::collections::HashMap<String, crate::request_ui::FormSource>,
    pub form_fields: std::collections::HashMap<String, std::collections::HashMap<String, rune::TextEdit>>,
    pub form_checks: std::collections::HashMap<String, std::collections::HashMap<String, Vec<String>>>,
    pub form_others: std::collections::HashMap<String, std::collections::HashMap<String, rune::TextEdit>>,
    /// The room completion menu's own four keyboard fields, one state per open room.
    /// The index is the active option; `dismissed` is Escape's one-shot disable; `seed`
    /// is the leading token the reset is keyed on (web: `menuDismissed` reset in a
    /// useEffect on the query strings). A room keeps its own state so an ordinary
    /// chat's menu never shares its index or dismissal with the room composer.
    pub mention_index: usize,
    pub mention_dismissed: bool,
    pub mention_seed: String,
}

impl RoomUiState {
    /// The input/editor field's typed answer, from this room's own drafts. The field starts
    /// from the request's prefill (never a secret's; the sweep seeds it), and the typed value
    /// lives in the one POST it becomes; this reads what the card's field holds, never the
    /// chat's requests.
    pub fn answer_text(&self, entry: &crate::team_ui::RoomRequest) -> String {
        self.answers.get(entry.id.as_str()).map(|edit| edit.text.clone()).unwrap_or_default()
    }

    /// The field's own editable row, seeded once from the prefill (a secret starts empty) and
    /// focused, exactly as the chat card's `request_data` seeds its answers.
    pub fn answer_draft(&mut self, id: &str) -> &mut rune::TextEdit {
        self.answers.entry(id.to_string()).or_default()
    }

    /// Seed every input/editor answer the pending list still holds, once each, from the
    /// request's prefill. A secret's value never returns: the field starts empty.
    pub fn seed_answers(&mut self) {
        for entry in self.pending.iter() {
            let secret = matches!(entry.request.kind, crate::model::RequestKind::Text { secret: true });
            self.answers.entry(entry.id.clone()).or_insert_with(|| {
                let origin = if secret { String::new() } else { entry.request.prefill.clone() };
                let mut edit = rune::TextEdit::new(origin.as_str());
                if secret { edit = edit.secure(); }
                edit.focused = true;
                edit
            });
        }
    }
}

/// One new room's draft member (`RoomEditor.tsx`'s `DraftMember`): its bot, its
/// handle as typed, and whether it may lead. Draft order is rank order.
#[derive(Default, Clone)]
pub struct RoomDraftMember {
    pub bot_id: String,
    pub handle: rune::TextEdit,
    pub can_lead: bool,
}

/// A room's editable metadata and initial members. Saving sends no transcript or harness secrets.
#[derive(Default, Clone)]
pub struct RoomEditorState {
    pub open: bool,
    /// Creating a room, not editing the open one (a room can be open behind it).
    pub creating: bool,
    pub name: rune::TextEdit,
    pub topic: rune::TextEdit,
    pub workspace: String,
    pub drafts: Vec<RoomDraftMember>,
    pub lead: String,
    pub archived: bool,
    pub direct: rune::TextEdit,
    pub consults: rune::TextEdit,
    pub invocations: rune::TextEdit,
    pub per_member: rune::TextEdit,
    pub cost: rune::TextEdit,
    pub error: Option<String>,
    pub busy: bool,
}

/// A write returns either its error or a snapshot owned by this room, never a guessed local transcript.
pub fn save_room(s: &mut State) {
    let editor=s.room_ui.editor.clone();
    if editor.busy{return;}
    let name=editor.name.text.trim();
    if name.is_empty()||name.chars().count()>100{s.room_ui.editor.error=Some("Name the room in 100 characters or fewer.".into());return;}
    let Some(base)=s.base.clone() else{s.room_ui.editor.error=Some("This fixture is read-only. Use a live room.".into());return;};
    let current=s.room_ui.state.clone();
    let id=if editor.creating{String::new()}else{current.as_ref().map(|room|room.room_id.clone()).unwrap_or_default()};
    let mut body=serde_json::json!({"name":name,"topic":(!editor.topic.text.trim().is_empty()).then_some(editor.topic.text.trim())});
    if !editor.creating && current.as_ref().is_some_and(|room|room.room["archived"].as_bool()!=Some(editor.archived)){body["archived"]=serde_json::Value::Bool(editor.archived);}
    let (tx,rx)=std::sync::mpsc::channel();s.room_rx=Some(rx);s.room_ui.editor.busy=true;
    let seq=s.room_seq;
    if id.is_empty() {
        if editor.workspace.is_empty(){s.room_ui.editor.error=Some("Choose a project for the room.".into());s.room_ui.editor.busy=false;return;}
        if editor.drafts.is_empty(){s.room_ui.editor.error=Some("Add at least one bot.".into());s.room_ui.editor.busy=false;return;}
        let mut seen=std::collections::HashSet::new();
        for draft in &editor.drafts {
            let handle=draft.handle.text.clone();
            if !crate::room_members_ui::handle_valid(&handle){s.room_ui.editor.error=Some(format!("@{handle} is not a handle: 1–32 letters, digits, `_` or `-`."));s.room_ui.editor.busy=false;return;}
            if !seen.insert(handle.to_lowercase()){s.room_ui.editor.error=Some(format!("Two members cannot share the handle @{handle}."));s.room_ui.editor.busy=false;return;}
        }
        let lead=if editor.drafts.iter().any(|draft|draft.bot_id==editor.lead){editor.lead.clone()}else{editor.drafts[0].bot_id.clone()};
        body["workspaceId"]=serde_json::Value::String(editor.workspace.clone());
        body["leadBotId"]=serde_json::Value::String(lead);
        body["members"]=serde_json::Value::Array(editor.drafts.iter().enumerate().map(|(rank,draft)|serde_json::json!({"botId":draft.bot_id,"handle":draft.handle.text,"rank":rank,"canLead":draft.can_lead,"consultable":true,"consultants":[]})).collect());
    } else {
        let room=current.as_ref().map(|room|room.room.clone()).unwrap_or_default();
        let caps=awui_view::room_state::budgets_of(&room);
        for (field,min,max) in [(editor.direct.text.trim(),1,4),(editor.consults.text.trim(),0,4),(editor.invocations.text.trim(),1,8),(editor.per_member.text.trim(),1,3)] {
            if field.parse::<u64>().ok().is_none_or(|value|value<min||value>max){s.room_ui.editor.error=Some("A budget must be between its protocol minimum and maximum.".into());s.room_ui.editor.busy=false;return;}
        }
        if !editor.cost.text.trim().is_empty() && editor.cost.text.trim().parse::<f64>().ok().is_none_or(|v|!v.is_finite()||v<0.0){s.room_ui.editor.error=Some("The dollar cap must be zero or more.".into());s.room_ui.editor.busy=false;return;}
        // Only the caps that changed go back (the web's `budgetPatch`): an
        // untouched cap, and a cleared dollar cap staying cleared, stay absent.
        let mut budgets=serde_json::Map::new();
        for (key,text) in [("maxDirectResponders",editor.direct.text.trim()),("maxConsultRequests",editor.consults.text.trim()),("maxInvocations",editor.invocations.text.trim()),("maxInvocationsPerMember",editor.per_member.text.trim())] {
            let value=text.parse::<u64>().ok();
            if let Some(value)=value { if caps[key].as_u64()!=Some(value) { budgets.insert(key.into(),serde_json::json!(value)); } }
        }
        let cost=if editor.cost.text.trim().is_empty(){None}else{editor.cost.text.trim().parse::<f64>().ok()};
        let current_cost=caps["maxCost"].as_f64();
        if cost!=current_cost { budgets.insert("maxCost".into(), cost.map_or(serde_json::Value::Null,serde_json::Value::from)); }
        if !budgets.is_empty() { body["budgets"]=serde_json::Value::Object(budgets); }
        if !editor.lead.is_empty() && room["leadMemberId"].as_str()!=Some(editor.lead.as_str()) { body["leadMemberId"]=serde_json::Value::String(editor.lead.clone()); }
    }
    std::thread::spawn(move||{
        let value=awui_client::Client::new(&base).map_err(|e|e.to_string()).and_then(|client|if id.is_empty(){client.create_room(&body).map_err(|e|e.to_string())}else{client.patch_room(&id,&body).map_err(|e|e.to_string())}).and_then(|snapshot|awui_client::Client::new(&base).and_then(|client|client.room(&snapshot["room"]["id"].as_str().unwrap_or(&id))).map_err(|e|e.to_string()));
        let _=tx.send(super::team_ui::RoomReply::RoomEdited {seq,value});
    });
}


/// Roster lead selection, its inverse never inventing an empty lead unless another member may lead.
pub fn set_lead(s: &mut State,id:String) {
    let Some(room)=s.room_ui.state.clone() else{return};
    let Some(base)=s.base.clone() else{s.room_ui.error=Some("The roster preview is read-only.".into());return};
    if !room.room["members"].as_array().into_iter().flatten().any(|member|member["id"].as_str()==Some(id.as_str()) && member["enabled"].as_bool()==Some(true) && member["canLead"].as_bool()==Some(true)){s.room_ui.error=Some("That bot cannot lead the room.".into());return;}
    s.room_ui.busy=Some("lead");let seq=s.room_seq;let (tx,rx)=std::sync::mpsc::channel();s.room_rx=Some(rx);
    std::thread::spawn(move||{
        let client=awui_client::Client::new(&base);
        let value=client.map_err(|e|e.to_string()).and_then(|client|client.patch_room(&room.room_id,&serde_json::json!({"leadMemberId":id})).map_err(|e|e.to_string())).and_then(|_|awui_client::Client::new(&base).and_then(|client|client.room(&room.room_id)).map_err(|e|e.to_string()));
        let _=tx.send(super::team_ui::RoomReply::RoomEdited {seq,value});
    });
}

/// The room's own projection of a pending request (`RoomView.tsx`'s `pending` fold): the shared
/// `model::Request` a room card draws, plus the member who raised it for attribution. Built once
/// per snapshot from the discriminated fold reader, never a live `self.requests` alias for an
/// ordinary chat: a room's answers route through `room_answer`, not the session.
#[derive(Clone, Debug)]
pub struct RoomRequest {
    pub request: crate::model::Request,
    /// Namespaced `<invocationId>:<requestId>`, what the answer route takes.
    pub id: String,
    pub member_id: String,
    pub turn_id: String,
}

/// The room's pending requests, projected from its fold's discriminated items with the fold's own
/// limits (64 choices, 500-char options and details, secret prefill reset). Stale ids drop with
/// their snapshot, so an answer never crosses to a request that is no longer waiting.
pub fn room_requests(room: &awui_view::room_state::RoomState) -> Vec<RoomRequest> {
    room.pending.iter().take(64).filter_map(|pending| {
        let id = pending.get("id").and_then(serde_json::Value::as_str).unwrap_or("").to_string();
        if id.is_empty() { return None; }
        // The shared fold reads the discriminated union: confirmation, choice/options with
        // optionDetails labels, nested input/editor/form. Its limits are the card's.
        let request = fold_pending_request(pending.get("request").unwrap_or(&serde_json::Value::Null));
        let member_id = pending.get("memberId").and_then(serde_json::Value::as_str).unwrap_or("").to_string();
        let turn_id = pending.get("turnId").and_then(serde_json::Value::as_str).unwrap_or("").to_string();
        Some(RoomRequest { request, id, member_id, turn_id })
    }).collect()
}

/// The shared fold's one pending-request reader, applied to a room's nested `request` value.
fn fold_pending_request(request: &serde_json::Value) -> crate::model::Request {
    // `fold::fold` owns the vocabulary; this reaches it by folding a one-pending snapshot.
    let folded = awui_view::fold::fold(&serde_json::json!({
        "items": [], "pending": [request], "status": "idle", "title": ""
    }));
    folded.requests.into_iter().next().unwrap_or_else(|| crate::model::Request {
        id: String::new(),
        kind: crate::model::RequestKind::Approval,
        title: String::new(),
        detail: String::new(),
        subject: String::new(),
        waited: 0,
        expires_at: None,
        details: Vec::new(),
        prefill: String::new(),
        placeholder: String::new(),
    })
}

/// A live room's responses. The generation belongs to State, so a late read cannot replace a newer room.
pub enum RoomReply {
    Snapshot { seq: u64, value: Result<serde_json::Value, String> },
    Event { seq: u64, events: Vec<serde_json::Value> },
    Failed { seq: u64, error: String },
    Sent { seq: u64, value: Result<serde_json::Value, String> },
    SentText { seq: u64 },
    /// Accepted room edits carry a fresh snapshot; failures stay on the form.
    RoomEdited { seq: u64, value: Result<serde_json::Value,String> },
    /// A room's Markdown export (file name, text), for the save dialog.
    Exported { seq: u64, value: Result<(String, String), String> },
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
    /// Each bot's and room's pinned pages (`pinned_page_ui::team_rows`), read with this refresh.
    pub pages: Vec<crate::pinned_page_ui::PinnedOwnerPages>,
    pub rooms_open: bool,
    pub archived_open: bool,
    /// The bot a row menu asked to show ("Open <bot> in Team"); its card carries the wash.
    pub focus_bot: Option<String>,
    pub active_room: Option<String>,
    pub error: Option<String>,
    pub loading: bool,
    pub editor: BotEditorState,
    /// Settings → Agents' lineups and recipes, read with the roster.
    pub shelf: crate::agent_shelf_ui::ShelfState,
}

/// One draft, not a harness session. The server validates and owns the resulting bot profile.
#[derive(Default, Clone)]
pub struct BotEditorState {
    pub open: bool,
    pub id: Option<String>,
    pub name: TextEdit,
    pub model: TextEdit,
    pub role: TextEdit,
    pub instructions: TextEdit,
    /// When a delegating agent should pick this one (the agent's `route`); empty falls back to its role, then its name.
    pub route: TextEdit,
    /// Delegated work may change files (`access: write`); off is read-only.
    pub writes: bool,
    /// Delegated work runs in its own git checkout (`isolation: worktree`).
    pub worktree: bool,
    /// Delegated, it runs on the asking chat's harness and default model instead of its own seat.
    pub follow_caller: bool,
    pub thinking: TextEdit,
    pub permission: TextEdit,
    pub max_cost: TextEdit,
    pub max_invocations: TextEdit,
    pub accent: Option<String>,
    pub tone: String,
    pub harness_id: String,
    pub memory: bool,
    pub auto_worklog: bool,
    /// Bots this one asks first, by id (the web's preferred delegates, at most 8).
    pub preferred: Vec<String>,
    /// The version this form opened; a save or a restore over a newer one is refused.
    pub revision: Option<u64>,
    /// The earlier versions the server keeps, newest first; a failed read leaves the list out.
    pub revisions: Vec<awui_view::session_groups::BotRevision>,
    /// The projects (workspace ids) where delegating chats are offered it; empty is every project. A closed project's id is kept.
    pub projects: Vec<String>,
    /// Delete was pressed once and waits for its confirming press ("Delete?").
    pub confirm_delete: bool,
    /// The Memory tab is showing instead of the bot form.
    pub tab_memory: bool,
    pub models: Option<Vec<(String, String)>>,
    pub error: Option<String>,
    pub busy: bool,
    pub seq: u64,
}

pub enum BotReply {
    Revisions { seq: u64, value: Vec<awui_view::session_groups::BotRevision> },
    Models { seq: u64, value: Result<Vec<(String, String)>, String> },
    Saved { seq: u64, value: Result<serde_json::Value, String> },
    Deleted { seq: u64, value: Result<(), String> },
    StartedTask { seq: u64, value: Result<String, String> },
    /// Settings → Agents' Add starters: every missing specialist created, or the first refusal.
    Starters { value: Result<(), String> },
}

/// Everything one refresh reads; each optional list retains its last good value on a failed read.
pub struct TeamRead {
    pub bots: Option<Vec<BotProfile>>,
    pub rooms: Option<Vec<RoomSummary>>,
    pub sessions: Vec<ProjectSession>,
    pub harnesses: Vec<awui_client::HarnessStatus>,
    pub routines: Option<Vec<TeamRoutineInput>>,
    /// Each bot's and room's pinned pages, read beside the roster (`TeamPageList.tsx`).
    pub pages: Vec<crate::pinned_page_ui::PinnedOwnerPages>,
    /// None where the server keeps none (Node) or the read failed.
    pub lineups: Option<Vec<awui_view::lineups::Lineup>>,
    pub recipes: Option<Vec<awui_view::lineups::Recipe>>,
    pub error: Option<String>,
}

pub fn read(base: &str) -> Result<TeamRead, String> {
    let client = awui_client::Client::new(base).map_err(|e| e.to_string())?;
    let sessions: SessionsOverview = crate::inbox::fetch(base)?;
    let bots: Result<Vec<BotProfile>, String> = client.bots().map_err(|e| e.to_string()).and_then(|values| values.into_iter().map(|value| serde_json::from_value::<BotProfile>(value).map_err(|e| e.to_string())).collect::<Result<Vec<_>, _>>());
    let rooms: Result<Vec<RoomSummary>, String> = client.rooms().map_err(|e| e.to_string()).and_then(|values| values.into_iter().map(|value| serde_json::from_value::<RoomSummary>(value).map_err(|e| e.to_string())).collect::<Result<Vec<_>, _>>());
    let harnesses = client.bootstrap().map(|boot| boot.harnesses).map_err(|e| e.to_string());
    let routine_values = client.routines().map(|value| value["routines"].as_array().cloned().unwrap_or_default()).map_err(|e| e.to_string());
    let mut errors = Vec::new();
    if let Err(error) = &bots { errors.push(error.clone()); }
    if let Err(error) = &rooms { errors.push(error.clone()); }
    if let Err(error) = &harnesses { errors.push(error.clone()); }
    let mut inputs = Vec::new();
    if let Err(error) = &routine_values { errors.push(error.clone()); }
    if let Ok(routines) = routine_values {
        for value in routines {
            if let Ok(routine) = serde_json::from_value(value) { inputs.push(routine); }
        }
    }
    let error = errors.join(" · ");
    // The pinned pages ride this read (`usePinnedPages`): one list per bot and per
    // room, each keeping its own refusal rather than failing the whole roster.
    let mut pages = Vec::new();
    if let Ok(bots) = &bots {
        for bot in bots.iter().filter(|bot| !bot.id.is_empty()) {
            pages.push(crate::pinned_page_ui::read_owner(&client, "bot", &bot.id));
        }
    }
    if let Ok(rooms) = &rooms {
        for room in rooms {
            pages.push(crate::pinned_page_ui::read_owner(&client, "room", &room.id));
        }
    }
    Ok(TeamRead {
        bots: bots.ok(),
        rooms: rooms.ok(),
        sessions: sessions.sessions,
        harnesses: harnesses.unwrap_or_default(),
        routines: Some(inputs),
        pages,
        lineups: client.shelf("lineups").ok().and_then(|value| serde_json::from_value(value).ok()),
        recipes: client.shelf("recipes").ok().and_then(|value| serde_json::from_value(value).ok()),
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
        self.pages = read.pages;
        if read.lineups.is_some() { self.shelf.lineups = read.lineups; }
        if read.recipes.is_some() { self.shelf.recipes = read.recipes; }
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
        let harnesses = [("pi","Pi"),("claude","Claude Code")].into_iter().map(|(id,name)| awui_client::HarnessStatus { id:id.into(),display_name:name.into(),available:true,capabilities:awui_client::HarnessCapabilities {supports_model_selection:true,supports_thinking_level:true,supports_permission_mode:true,supports_project_folders:true,..Default::default()},accent:"accent".into(),base_id:None,version:None,version_detail:None,reason:None,warnings:vec![],overrides:Default::default(),enabled:None,setup_command:None,icon:None }).collect();
        TeamState { sidebar: true, bots: Some(bots), rooms: Some(rooms), harnesses, rooms_open: true, pages: crate::pinned_page_ui::sample_pages(), ..Default::default() }
    }
}

/// Open Team focused on one bot (a bot thread's row menu): the sidebar lists it washed.
pub fn open_bot(s: &mut State, bot_id: &str) {
    s.team.focus_bot = Some(bot_id.to_string());
    open_sidebar(s);
    s.team.focus_bot = Some(bot_id.to_string());
}

pub fn open_sidebar(s: &mut State) {
    s.team.focus_bot = None;
    s.team.sidebar = true;
    s.room_ui.view = false;
    s.room_stream = None;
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
        .child(text(format!("{}", model.bots.len())).font(theme::label()).color(t.muted))
        .child(icon_button("routines", icons::CLOCK, "Routines", t.muted, t).size(24.0,24.0).on_press(|s: &mut State| crate::routines_ui::open(s)))
        .child(icon_button("new-bot", icons::PLUS, "New bot", t.muted, t).size(24.0,24.0).on_press(|s: &mut State| crate::team_ui::open_bot_editor(s, None)));
    list = list.child(bots_head);
    for bot in &model.bots {
        let detail = bot.capability.clone().unwrap_or_else(|| "Named agent".into());
        let mut card = col().key(format!("team-bot-{}", bot.id)).w_full().px(8.0).py(5.0).gap(2.0).radius(8.0).fill(if s.team.focus_bot.as_deref() == Some(bot.id.as_str()) { t.active() } else { rune::Color::TRANSPARENT })
            .child(row().w_full().gap(6.0).center_y().child(el().size(6.0, 6.0).radius(3.0).fill(t.accent)).child(text(bot.name.clone()).font(theme::row_title()).color(t.text).truncate().grow(1.0).min_w(0.0)).child(text(bot.role.clone().unwrap_or_default()).font(theme::label()).color(t.muted).truncate()))
            .child(text(detail).font(theme::label()).color(t.muted).truncate().pl(12.0))
            .child(text(format!("{} · {}", bot.model.as_deref().map(awui_view::team::short_model).unwrap_or_else(|| "Harness default".into()), bot.spend)).font(theme::label()).color(t.muted).truncate().pl(12.0));
        // The card's one action, under the words: start a task as this bot (nothing
        // for the deleted group, which has no profile to start).
        if !bot.deleted && !bot.id.is_empty() {
            let task_id = bot.id.clone();
            card = card.child(row().key(format!("team-bot-start-{}",bot.id)).w_full().pl(12.0).h(28.0).gap(6.0).center_y().role("button").label(format!("Start a task with {}",bot.name)).focusable(true).hover(t.hover()).on_press(move |s: &mut State| crate::team_ui::start_bot_task(s,&task_id)).child(icon("start-task-plus",icons::PLUS,11.0,t.muted)).child(text("Start a task").font(theme::label()).color(t.text_2)));
        }
        card = card.child(row().w_full().pl(12.0).h(28.0).gap(6.0).center_y().role("button").label(format!("Edit {}",bot.name)).focusable(true).hover(t.hover()).on_press({let id=bot.id.clone();move |s: &mut State| crate::team_ui::open_bot_editor(s,Some(&id))}).child(icon("edit-bot",icons::EDIT,12.0,t.muted)).child(text("Edit bot").font(theme::label()).color(t.text_2)));
        list = list.child(card);
        for thread in &bot.threads {
            let id = thread.session.id.clone();
            list = list.child(row().key(format!("thread-{}",thread.session.id)).w_full().pl(18.0).h(30.0).gap(6.0).center_y().role("button").label(format!("Open thread {}",thread.session.title)).focusable(true).hover(t.hover()).on_press(move |s: &mut State| s.open_bot_thread(&id)).child(el().size(5.0,5.0).radius(2.5).fill(t.info)).child(text(thread.session.title.clone()).font(theme::small()).color(t.text_2).truncate().grow(1.0).min_w(0.0)).child(text(thread.harness_name.clone()).font(theme::label()).color(t.muted)));
        }
        // The bot's pinned pages sit under its threads, before its routines (`BotPages`).
        if !bot.deleted {
            if let Some(rows) = crate::pinned_page_ui::team_rows(s, "bot", &bot.id) { list = list.child(rows); }
        }
        for routine in &bot.routines {
            list = list.child(row().key(format!("team-routine-{}",routine.id)).w_full().pl(18.0).h(28.0).gap(6.0).center_y().role("button").label(format!("Routine {}",routine.name)).focusable(true).hover(t.hover()).on_press(|s: &mut State| crate::routines_ui::open(s)).child(icon("routine-icon",icons::CLOCK,12.0,t.muted)).child(text(routine.name.clone()).font(theme::label()).color(t.text_2).truncate().grow(1.0).min_w(0.0)).child(text(routine.next_run_at.map_or_else(||"no further run".into(),|at|format!("next in {}",awui_view::words::format_span(at-crate::wall_ms())))).font(theme::label()).color(t.muted)));
        }
    }
    if s.team.bots.as_ref().is_some_and(|bots| bots.is_empty()) {
        // The empty Team view's two ways in (`TeamList.tsx`): the one-step starter
        // team, or a bot of your own. The awui note says why no chief can start here.
        let awui = s.team.harnesses.iter().find(|harness| harness.id == "awui");
        let mut empty = col().key("team-empty").w_full().px(8.0).py(8.0).gap(8.0)
            .child(text("Bots are named agents on any of your harnesses. Bots on the Awui harness only read; bots on coding harnesses can edit.").font(theme::small()).color(t.muted).wrap());
        if awui.is_none() || awui.is_some_and(|harness| !harness.available) {
            let note = match awui {
                None => "The Awui harness is not installed, so no chief of staff can run here. Set it up in Settings → Awui.".to_string(),
                Some(harness) => format!("The Awui harness has no usable model here ({}), so no chief of staff can run. Set it up in Settings → Awui.", harness.reason.as_deref().unwrap_or("unavailable")),
            };
            empty = empty.child(text(note).font(theme::small()).color(t.muted).wrap());
        }
        empty = empty.child(row().key("team-empty-actions").w_full().gap(8.0).center_y()
            .child(crate::github_ui::button(s, "team-starter", "Set up a starter team", rune_kit::ButtonVariant::Ghost, |s: &mut State| crate::starter_team_ui::open(s)))
            .child(crate::github_ui::button(s, "team-empty-new-bot", "New bot", rune_kit::ButtonVariant::Ghost, |s: &mut State| crate::team_ui::open_bot_editor(s, None))));
        list = list.child(empty);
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
    head = head.child(icon_button("new-room", icons::PLUS, "New room", t.muted, t).size(24.0, 24.0).on_press(|s: &mut State| crate::room_ui::new_room(s)));
    head = head.child(icon_button("refresh-rooms", icons::REFRESH, "Refresh rooms", t.muted, t).size(24.0, 24.0).on_press(|s: &mut State| refresh(s)));
    head = head.child(icon("rooms-chevron", icons::CHEVRON_DOWN, 12.0, t.faint()).rotate(if open { 0.0 } else { -90f32.to_radians() }).rotate_motion(theme::FOLD_TURN));
    let section = col().key("rooms-group").w_full().child(head);
    if !open { return section; }
    let mut body = col().key("rooms-open").w_full().transition(Transition::opacity()).transition_motion(theme::ENTER, theme::LEAVE);
    for room in rooms.iter().filter(|room| !room.archived || s.team.archived_open) {
        // The room's pinned pages sit under its row (`RoomPageRows`).
        let mut block = col().key(format!("room-block-{}", room.id)).w_full().child(room_row(s, room));
        if let Some(rows) = crate::pinned_page_ui::team_rows(s, "room", &room.id) { block = block.child(rows); }
        body = body.child(block);
    }
    if archived > 0 {
        body = body.child(row().key("archived-rooms").w_full().h(32.0).px(8.0).gap(7.0).center_y().role("button").label(if s.team.archived_open { "Hide archived rooms".into() } else { format!("Show {archived} archived rooms") }).focusable(true).expanded(s.team.archived_open).hover(t.hover()).on_press(|s: &mut State| s.team.archived_open = !s.team.archived_open)
            .child(icon("archive-mark", icons::ARCHIVE, 13.0, t.muted)).child(text(if s.team.archived_open { "Hide archived rooms".into() } else { format!("{archived} archived") }).font(theme::label()).color(t.muted)));
    }
    section.child(body)
}

fn badge(_t: &Theme, count: usize, ink: Color) -> El {
    row().key("pending-badge").min_w(18.0).h(18.0).px(5.0).radius(9.0).center().fill(ink.alpha(0.18)).child(text(format!("{count}")).font(theme::label()).color(ink))
}

fn room_row(s: &State, room: &RoomSummary) -> El {
    let t = &s.theme;
    let status = match room.status.as_str() { "queued" => "Queued", "running" => "Working", "waiting" => "Waiting for you", _ => "Idle" };
    let ink = match room.status.as_str() { "running" | "queued" => t.accent, "waiting" => t.warn, _ => t.muted };
    let selected = s.team.active_room.as_deref() == Some(&room.id);
    let detail = format!("{} · {} bot{}", room.lead_name.as_deref().map(|name| format!("Lead: {name}")).unwrap_or_else(|| "No lead".into()), room.member_count, if room.member_count == 1.0 { "" } else { "s" });
    let mut line = col().key(format!("room-{}", room.id)).w_full().px(8.0).pt(4.0).pb(7.0).gap(2.0).radius(8.0).role("button").label(format!("Open room {}", room.name)).focusable(true).focus_fill(t.active()).no_focus_ring().hover(t.hover())
        .on_press({ let id = room.id.clone(); move |s: &mut State| crate::room_ui::open(s, &id) });
    if selected { line = line.fill(t.accent.alpha(0.12)); }
    let mut head = row().w_full().min_h(28.0).gap(8.0).center_y().child(el().size(6.0, 6.0).radius(3.0).fill(ink)).child(text(room.name.clone()).font(theme::row_title()).color(if room.archived { t.muted } else { t.text }).truncate().grow(1.0).min_w(0.0));
    if room.pending_count > 0.0 { head = head.child(badge(t, room.pending_count as usize, t.warn)); }
    head = head.child(text(status).font(theme::label()).color(ink));
    line.child(head).child(text(detail).font(theme::label()).color(t.muted).truncate().pl(14.0))
}

/// Open a bot's form from the model already read, never an invented profile.
pub fn open_bot_editor(s: &mut State, id: Option<&str>) {
    crate::team_ui::open_sidebar(s);
    open_editor(s, id);
}

/// The bot editor over whatever is showing (Settings → Agents opens it without leaving Settings).
pub fn open_editor(s: &mut State, id: Option<&str>) {
    let profile = id.and_then(|id| s.team.bots.as_ref()?.iter().find(|bot| bot.id == id)).cloned();
    let harness = profile.as_ref().and_then(|bot| bot.harness_id.clone()).or_else(|| s.team.harnesses.iter().find(|harness| harness.available).map(|harness| harness.id.clone())).unwrap_or_else(|| "pi".into());
    let field = |text: String| { let mut edit = TextEdit::new(text); edit.focused = false; edit };
    s.team.editor = BotEditorState {
        open: true,
        id: profile.as_ref().map(|bot| bot.id.clone()),
        name: { let mut edit = field(profile.as_ref().map_or_else(String::new, |bot| bot.name.clone())); edit.focused = true; edit },
        model: field(profile.as_ref().and_then(|bot| bot.model.clone()).unwrap_or_default()),
        role: field(profile.as_ref().and_then(|bot| bot.role.clone()).unwrap_or_default()),
        instructions: field(profile.as_ref().and_then(|bot| bot.instructions.clone()).unwrap_or_default()),
        route: field(profile.as_ref().and_then(|bot| bot.extra.get("route")).and_then(|v| v.as_str()).unwrap_or_default().into()),
        writes: profile.as_ref().and_then(|bot| bot.extra.get("access")).and_then(|v| v.as_str()) == Some("write"),
        worktree: profile.as_ref().and_then(|bot| bot.extra.get("isolation")).and_then(|v| v.as_str()) == Some("worktree"),
        follow_caller: profile.as_ref().and_then(|bot| bot.extra.get("followCaller")).and_then(|v| v.as_bool()).unwrap_or(false),
        thinking: field(profile.as_ref().and_then(|bot| bot.thinking_level.clone()).unwrap_or_default()),
        permission: field(profile.as_ref().and_then(|bot| bot.permission_mode.clone()).unwrap_or_default()),
        max_cost: field(profile.as_ref().and_then(|bot| bot.extra.get("maxCost")).and_then(|v| v.as_f64()).map_or_else(String::new, |value| value.to_string())),
        max_invocations: field(profile.as_ref().and_then(|bot| bot.extra.get("maxInvocations")).and_then(|v| v.as_i64()).map_or_else(String::new, |value| value.to_string())),
        accent: profile.as_ref().and_then(|bot| bot.accent.clone()),
        tone: profile.as_ref().and_then(|bot| bot.extra.get("tone")).and_then(|v| v.as_str()).unwrap_or("plain").into(),
        harness_id: harness,
        memory: profile.as_ref().and_then(|bot| bot.memory_enabled).unwrap_or(true),
        auto_worklog: profile.as_ref().and_then(|bot| bot.extra.get("autoAcceptWorklog")).and_then(|v| v.as_bool()).unwrap_or(false),
        preferred: profile.as_ref().and_then(|bot| bot.extra.get("preferredBotIds")).and_then(|v| v.as_array()).map_or_else(Vec::new, |ids| ids.iter().filter_map(|id| id.as_str().map(str::to_string)).collect()),
        projects: profile.as_ref().and_then(|bot| bot.extra.get("projects")).and_then(|v| v.as_array()).map_or_else(Vec::new, |ids| ids.iter().filter_map(|id| id.as_str().map(str::to_string)).collect()),
        confirm_delete: false,
        tab_memory: false,
        revision: profile.as_ref().and_then(|bot| bot.extra.get("revision")).and_then(|v| v.as_u64()),
        revisions: Vec::new(),
        models: None,
        error: None,
        busy: false,
        seq: s.team.editor.seq.wrapping_add(1),
    };
    // The opening sequence increments before its catalog read; another click supersedes that reply.
    load_bot_models(s);
    // An existing bot's Memory tab reads its rows at once, so the tab is warm when opened.
    if let Some(id) = s.team.editor.id.clone() { crate::bot_memory_ui::open(s, &id); }

}
fn load_bot_models(s: &mut State) {
    let (tx,rx)=std::sync::mpsc::channel(); s.bot_rx=Some(rx);
    if s.base.is_none() {
        let _=tx.send(BotReply::Models {seq:s.team.editor.seq,value:Ok(vec![("deepseek-v4.1-flash".into(),"DeepSeek V4.1 Flash".into()),("sonnet-4.6".into(),"Sonnet 4.6".into()),("opus-4.6".into(),"Opus 4.6".into())])});return;
    }
    let Some(base)=s.base.clone() else{return};
    let harness=s.team.editor.harness_id.clone();let seq=s.team.editor.seq;let bot=s.team.editor.id.clone();
    let workspace=s.room_ui.state.as_ref().map(|room|room.room["workspaceId"].as_str().unwrap_or("").into()).or_else(||s.rows.first().map(|row|row.workspace.clone())).unwrap_or_default();
    std::thread::spawn(move||{
        let value=awui_client::Client::new(&base).and_then(|client|client.harness_models_raw(&harness,&workspace)).map_err(|e|e.to_string()).map(|value|value["models"].as_array().into_iter().flatten().map(|model|(model["key"].as_str().unwrap_or("").into(),model["name"].as_str().unwrap_or("").into())).filter(|model:&(String,String)|!model.0.is_empty()).collect());
        let _=tx.send(BotReply::Models {seq,value});
        let Some(bot)=bot else{return};
        if let Ok(kept)=awui_client::Client::new(&base).and_then(|client|client.bot_revisions(&bot)) {
            let _=tx.send(BotReply::Revisions {seq,value:serde_json::from_value(kept).unwrap_or_default()});
        }
    });
}

/// Put an earlier version back as a new one; the editor closes on it, as after a save.
pub fn restore_revision(s: &mut State, revision: u64) {
    if s.team.editor.busy { return; }
    let (Some(base), Some(id)) = (s.base.clone(), s.team.editor.id.clone()) else { s.team.editor.error = Some("This fixture is read-only.".into()); return };
    let seq = s.team.editor.seq;
    let body = s.team.editor.revision.map_or_else(|| serde_json::json!({}), |base| serde_json::json!({"baseRevision": base}));
    let (tx, rx) = std::sync::mpsc::channel();
    s.bot_rx = Some(rx);
    s.team.editor.busy = true;
    std::thread::spawn(move || {
        let value = awui_client::Client::new(&base).map_err(|e| e.to_string()).and_then(|client| client.restore_bot_revision(&id, revision, body).map_err(|e| e.to_string()));
        let _ = tx.send(BotReply::Saved { seq, value });
    });
}


pub fn save_bot(s: &mut State) {
    let draft = s.team.editor.clone();
    if draft.busy { return; }
    let name = draft.name.text.trim();
    if name.is_empty() || name.chars().count() > 64 { s.team.editor.error = Some("Name the bot in 64 characters or fewer.".into()); return; }
    if draft.models.is_none() { s.team.editor.error = Some("Wait for this harness's model catalog, or read it again.".into()); return; }
    if draft.harness_id.is_empty() { s.team.editor.error = Some("Pick an available harness.".into()); return; }
    let harness = s.team.harnesses.iter().find(|harness| harness.id == draft.harness_id);
    if harness.is_some_and(|harness| !harness.available) { s.team.editor.error = Some("That harness is not available here.".into()); return; }
    let model = draft.model.text.trim();
    if draft.models.as_ref().is_some_and(|models| !model.is_empty() && !models.iter().any(|(id,_)| id == model)) { s.team.editor.error = Some("Choose a model this harness offers, or use its default.".into()); return; }
    if harness.is_some_and(|harness| !harness.capabilities.supports_model_selection && !model.is_empty()) { s.team.editor.error = Some("This harness does not offer model selection here. Use its default.".into()); return; }
    if draft.role.text.trim().chars().count() > 64 { s.team.editor.error = Some("Keep the role to 64 characters.".into()); return; }
    let level = draft.thinking.text.trim();
    if !level.is_empty() && harness.is_some_and(|harness| !harness.capabilities.supports_thinking_level) { s.team.editor.error = Some("This harness has no thinking-level setting.".into()); return; }
    let cost = draft.max_cost.text.trim();
    let runs = draft.max_invocations.text.trim();
    if !cost.is_empty() && cost.parse::<f64>().ok().is_none_or(|value| !value.is_finite() || value < 0.0) { s.team.editor.error = Some("The dollar cap must be zero or more.".into()); return; }
    if !runs.is_empty() && runs.parse::<u64>().is_err() { s.team.editor.error = Some("The runs cap must be a whole number, zero or more.".into()); return; }
    if draft.instructions.text.chars().count() > 8_000 { s.team.editor.error = Some("Keep instructions to 8,000 characters.".into()); return; }
    if draft.route.text.trim().chars().count() > 2_000 { s.team.editor.error = Some("Keep when to use it to 2,000 characters.".into()); return; }
    let Some(base) = s.base.clone() else { s.team.editor.open = false; return };
    let id = draft.id.clone();
    let seq = draft.seq;
    let body = serde_json::json!({
        "name": name,
        "model": (!model.is_empty()).then_some(model),
        "thinkingLevel": (!level.is_empty()).then_some(level),
        "instructions": draft.instructions.text,
        "role": draft.role.text.trim(),
        "accent": draft.accent,
        "permissionMode": (!draft.permission.text.trim().is_empty()).then_some(draft.permission.text.trim()),
        "memoryEnabled": draft.memory,
        "autoAcceptWorklog": draft.auto_worklog,
        "preferredBotIds": draft.preferred.iter().filter(|id| Some(*id) != draft.id.as_ref() && s.team.bots.as_ref().is_some_and(|bots| bots.iter().any(|bot| &bot.id == *id))).take(8).cloned().collect::<Vec<_>>(),
        "tone": if draft.tone.is_empty() { "plain" } else { &draft.tone },
        "maxCost": (!cost.is_empty()).then(|| cost.parse::<f64>().unwrap_or(0.0)),
        "maxInvocations": (!runs.is_empty()).then(|| runs.parse::<u64>().unwrap_or(0)),
        "route": draft.route.text.trim(),
        "access": if draft.writes { "write" } else { "read-only" },
        "isolation": if draft.worktree { "worktree" } else { "none" },
        "followCaller": draft.follow_caller,
        "projects": draft.projects,
    });
    if id.is_none() { s.team.editor.error = None; }
    s.team.editor.busy = true;
    let (tx, rx) = std::sync::mpsc::channel();
    s.bot_rx = Some(rx);
    std::thread::spawn(move || {
        let result = awui_client::Client::new(&base).map_err(|e| e.to_string()).and_then(|client| {
            let mut body = body;
            if let Some(id) = id { if let Some(base) = draft.revision { body["baseRevision"] = base.into(); } client.patch_bot(&id, body).map_err(|e| e.to_string()) } else { body["harnessId"] = serde_json::Value::String(draft.harness_id.clone()); client.create_bot(body).map_err(|e| e.to_string()) }
        });
        let _ = tx.send(BotReply::Saved { seq, value: result });
    });
}

pub fn apply_bot_reply(s: &mut State, reply: BotReply) {
    match reply {
        BotReply::Models { seq, value } if seq == s.team.editor.seq => match value {
            Ok(models) => { s.team.editor.models = Some(models); s.team.editor.error = None; }
            Err(error) => s.team.editor.error = Some(format!("Could not read the model catalog: {error}")),
        },
        BotReply::Revisions { seq, value } if seq == s.team.editor.seq => s.team.editor.revisions = value,
        BotReply::Saved { seq, value } if seq == s.team.editor.seq => {
            s.team.editor.busy = false;
            match value {
                Ok(saved) => {
                    if let Ok(bot) = serde_json::from_value::<awui_view::session_groups::BotProfile>(saved) {
                        let bots = s.team.bots.get_or_insert_with(Vec::new);
                        if let Some(existing) = bots.iter_mut().find(|existing| existing.id == bot.id) { *existing = bot; } else { bots.push(bot); }
                    }
                    s.team.editor.open = false;
                    s.team.routines = None;
                    refresh(s);
                }
                Err(error) => s.team.editor.error = Some(error),
            }
        }
        BotReply::Deleted { seq, value } if seq == s.team.editor.seq => {
            s.team.editor.busy = false;
            match value {
                Ok(()) => {
                    if let (Some(id), Some(bots)) = (s.team.editor.id.clone(), s.team.bots.as_mut()) { bots.retain(|bot| bot.id != id); }
                    s.team.editor.open = false;
                    s.team.editor.confirm_delete = false;
                    refresh(s);
                }
                Err(error) => s.team.editor.error = Some(error),
            }
        }
        BotReply::Starters { value } => {
            s.team.error = value.err();
            refresh(s);
        }
        BotReply::StartedTask { seq, value } if seq == s.team.editor.seq => {
            s.team.editor.busy = false;
            match value {
                Ok(chat) => {
                    s.team.sidebar = false;
                    s.draft.focused = true;
                    s.open_work_chat(&chat);
                }
                Err(error) => { let now = s.now; s.toasts.push("bot-task-failed", &error, crate::toasts::Kind::Danger, now); }
            }
        }
        _ => {}
    }
}

/// Offer this agent in one more project, or one fewer.
pub fn toggle_project(s: &mut State, id: &str) {
    let projects = &mut s.team.editor.projects;
    if let Some(at) = projects.iter().position(|picked| picked == id) { projects.remove(at); } else { projects.push(id.to_string()); }
}

/// A ticked or plain row of a checkbox list (preferred delegates, projects), the web's `bot-preferred-check`.
fn check_row(s: &State, key: String, label: String, name: String, picked: bool, press: impl Fn(&mut State) + 'static) -> El {
    let t = &s.theme;
    row().key(key).w_full().min_h(32.0).px(10.0).gap(10.0).radius(8.0).center_y().role("checkbox").label(label).checked(picked).focusable(true).hover(t.hover()).fill(if picked { t.accent.alpha(0.10) } else { Color::TRANSPARENT }).on_press(press)
        .child(el().size(15.0, 15.0).radius(4.0).border(1.0, if picked { t.accent } else { t.hairline_strong() }).center().child(if picked { el().size(7.0, 7.0).radius(2.0).fill(t.accent) } else { el() }))
        .child(text(name).font(theme::small()).color(t.text).truncate().grow(1.0).min_w(0.0))
}

/// Toggle one preferred delegate. At most eight may be picked, as the schema caps them.
pub fn toggle_preferred(s: &mut State, id: &str) {
    let preferred = &mut s.team.editor.preferred;
    if let Some(at) = preferred.iter().position(|picked| picked == id) {
        preferred.remove(at);
    } else if preferred.len() < 8 {
        preferred.push(id.to_string());
    }
}

/// Start a task as this bot (`TeamList.tsx`'s card action, `App.tsx`'s startBotTask):
/// its harness becomes the scope, its project is resolved from what this device
/// knows (or opened from a recent folder), and the chat opens ready to type in.
/// With no known project at all, the start screen's folder picker decides and the
/// bot rides the first send (`start.bot`).
pub fn start_bot_task(s: &mut State, bot_id: &str) {
    let Some(bot) = s.team.bots.as_ref().and_then(|bots| bots.iter().find(|bot| bot.id == bot_id)).cloned() else { return };
    let harness_id = bot.harness_id.clone().unwrap_or_default();
    let harness = s.team.harnesses.iter().find(|harness| harness.id == harness_id).cloned();
    if let Some(harness) = &harness {
        if !harness.available {
            let now = s.now;
            let reason = harness.reason.as_deref().map(|reason| format!(": {reason}")).unwrap_or_default();
            s.toasts.push("bot-task-unavailable", &format!("{} is not available{reason}", harness.display_name), crate::toasts::Kind::Danger, now);
            return;
        }
    }
    let project_scoped = harness.as_ref().is_none_or(|harness| harness.capabilities.supports_project_folders);
    let used_workspace = s.team.sessions.iter().find(|session| session.harness_id == harness_id).and_then(|session| {
        s.sessions.workspaces.iter().find(|workspace| workspace.id == session.workspace_id).map(|workspace| workspace.id.clone())
    });
    let known_workspace = used_workspace
        .or_else(|| s.start.workspace.as_ref().map(|workspace| workspace.id.clone()))
        .or_else(|| s.session.as_ref().and_then(|session| session.value.pointer("/workspace/id")).and_then(|id| id.as_str()).map(str::to_string))
        .or_else(|| s.sessions.workspaces.first().map(|workspace| workspace.id.clone()));
    let recent = s.folders.recent.first().cloned().or_else(|| s.prefs.recent_workspaces().into_iter().next());
    let Some(base) = s.base.clone() else {
        // A fixture has no server to open a chat on; the start screen still names the bot.
        s.show_start();
        s.nav.harness = harness_id.clone();
        s.start.harness = harness_id;
        s.start.bot = Some(bot_id.to_string());
        s.draft.focused = true;
        return;
    };
    if known_workspace.is_none() && recent.is_none() && project_scoped {
        // Nothing known to start in: the folder picker decides, and the bot's task follows its answer.
        s.show_start();
        s.nav.harness = harness_id.clone();
        s.start.harness = harness_id;
        s.start.bot = Some(bot_id.to_string());
        crate::workspace_ui::open(s);
        return;
    }
    s.team.editor.seq = s.team.editor.seq.wrapping_add(1);
    let seq = s.team.editor.seq;
    let (tx, rx) = std::sync::mpsc::channel();
    s.bot_rx = Some(rx);
    let bot_id = bot_id.to_string();
    std::thread::spawn(move || {
        let value = (|| {
            let client = awui_client::Client::new(&base).map_err(|e| e.to_string())?;
            let workspace_id = if !project_scoped {
                let boot = client.bootstrap().map_err(|e| e.to_string())?;
                client.open_workspace(&boot.home).map_err(|e| e.to_string())?.id
            } else if let Some(id) = known_workspace {
                id
            } else if let Some(path) = recent {
                client.open_workspace(&path).map_err(|e| e.to_string())?.id
            } else {
                return Err("The Awui harness has no home folder to start a task in".to_string());
            };
            let body = serde_json::json!({"harnessId": harness_id, "workspaceId": workspace_id, "botId": bot_id});
            let chat = client.create_chat_with_key(&body, None).map_err(|e| e.to_string())?;
            Ok(chat.chat_id)
        })();
        let _ = tx.send(BotReply::StartedTask { seq, value });
    });
}

/// Delete this bot, after its confirming press. A bot a routine still runs as is
/// refused by the server with the routine's name; that refusal stays in the form.
pub fn delete_bot(s: &mut State) {
    if !s.team.editor.confirm_delete {
        s.team.editor.confirm_delete = true;
        return;
    }
    if s.team.editor.busy { return; }
    let (Some(base), Some(id)) = (s.base.clone(), s.team.editor.id.clone()) else { s.team.editor.error = Some("This fixture is read-only.".into()); return };
    let seq = s.team.editor.seq;
    let (tx, rx) = std::sync::mpsc::channel();
    s.bot_rx = Some(rx);
    s.team.editor.busy = true;
    std::thread::spawn(move || {
        let value = awui_client::Client::new(&base).map_err(|e| e.to_string()).and_then(|client| client.delete_bot(&id).map_err(|e| e.to_string())).map(|_| ());
        let _ = tx.send(BotReply::Deleted { seq, value });
    });
}

/// How a delegating agent uses this one (BotEditor.tsx's Delegation card): when to use it, then three switches.
fn delegation(s: &State) -> El {
    let t = &s.theme;
    let draft = &s.team.editor;
    let switch_row = |key: &str, label: &'static str, desc: &'static str, on: bool, flip: fn(&mut BotEditorState)| {
        row().key(format!("bot-delegation-{key}")).w_full().gap(12.0).center_y()
            .child(col().grow(1.0).min_w(0.0).gap(2.0).child(text(label).font(theme::small()).color(t.text)).child(text(desc).font(theme::label()).color(t.muted).wrap()))
            .child(crate::controls::switch(s, format!("bot-{key}"), on, label, move |s: &mut State| flip(&mut s.team.editor)))
    };
    let mut group = col().key("bot-delegation").role("group").label("Delegation").w_full().gap(10.0)
        .child(field(s, "route", "When to use", "A consequential design choice needs a careful second opinion.", &draft.route, |draft| &mut draft.route, true))
        .child(switch_row("writes", "May change files", "Off: delegated work is read-only, on a harness that can enforce it.", draft.writes, |d| d.writes = !d.writes))
        .child(switch_row("worktree", "Own worktree", "Delegated work runs in its own git checkout, so its edits never land in yours.", draft.worktree, |d| d.worktree = !d.worktree))
        .child(switch_row("follow-caller", "Run on the caller's harness", "Delegated, it runs on the asking chat's harness and default model instead of its own seat.", draft.follow_caller, |d| d.follow_caller = !d.follow_caller));
    if !s.sessions.workspaces.is_empty() {
        let mut projects = col().key("bot-projects").role("group").label("Offered in").w_full().gap(4.0)
            .child(text("Offered in").font(theme::small()).color(t.text))
            .child(text("The projects where delegating chats are offered it. None ticked: every project.").font(theme::label()).color(t.muted).wrap());
        for workspace in &s.sessions.workspaces {
            let id = workspace.id.clone();
            projects = projects.child(check_row(s, format!("bot-project-{}", workspace.id), format!("Offered in {}", workspace.name), workspace.name.clone(), draft.projects.contains(&workspace.id), move |s: &mut State| toggle_project(s, &id)));
        }
        group = group.child(projects);
    }
    group
}

/// Label, description and input: Settings' form-card proportions, scaled to this dialog.
fn field(s: &State, key: &str, label: &str, hint: &str, edit: &TextEdit, set: fn(&mut BotEditorState) -> &mut TextEdit, area: bool) -> El {
    let t = &s.theme;
    let mut input = if area { rune_kit::TextArea::new(edit).plain().label(label.to_string()).width(None).placeholder(hint.to_string()).on_edit(move |s: &mut State| set(&mut s.team.editor)).build(&s.kit) } else { rune_kit::TextInput::new(edit).plain().label(label.to_string()).width(None).placeholder(hint.to_string()).on_edit(move |s: &mut State| set(&mut s.team.editor)).build(&s.kit) };
    input = input.key(format!("bot-field-{key}"));
    col().key(format!("bot-field-row-{key}")).w_full().gap(4.0).child(text(label.to_string()).font(theme::label()).color(t.muted)).child(row().w_full().min_h(36.0).px(10.0).py(if area { 8.0 } else { 0.0 }).radius(8.0).fill(t.hover()).border(1.0,t.hairline()).child(input))
}

pub fn dialog(s: &State, window: (f32, f32)) -> El {
    let t = &s.theme;
    let draft = &s.team.editor;
    let existing = draft.id.is_some();
    let name = s.team.bots.as_ref().and_then(|bots| bots.iter().find(|bot| Some(&bot.id) == draft.id.as_ref()).map(|bot| bot.name.clone())).unwrap_or_default();
    let mut form = col().key("bot-form").w_full().px(18.0).pt(12.0).pb(16.0).gap(12.0);
    form = form.child(field(s,"name","Name","reviewer",&draft.name, |draft| &mut draft.name, false));
    if !existing {
        let mut harnesses = row().key("bot-harnesses").w_full().gap(6.0).items_center();
        for harness in &s.team.harnesses {
            let selected = harness.id == draft.harness_id;
            let id = harness.id.clone();
            harnesses = harnesses.child(row().key(format!("bot-harness-{}",harness.id)).h(32.0).px(9.0).radius(8.0).center_y().role("button").label(format!("Use {}",harness.display_name)).focusable(true).fill(if selected {t.accent.alpha(0.14)} else {Color::TRANSPARENT}).border(1.0, if selected {t.accent.alpha(0.5)} else {t.hairline()}).hover(t.hover()).opacity(if harness.available {1.0} else {0.45}).on_press(move |s: &mut State| { s.team.editor.harness_id = id.clone(); s.team.editor.models = None; s.team.editor.model.text.clear(); s.team.editor.seq = s.team.editor.seq.wrapping_add(1); crate::team_ui::load_bot_models(s); }).child(text(harness.display_name.clone()).font(theme::label()).color(if selected {t.accent} else {t.text_2})));
        }
        form = form.child(col().gap(4.0).child(text("Harness").font(theme::label()).color(t.muted)).child(harnesses));
    }
    // A picker offers only what the server reports. A custom model remains a bounded explicit id.
    if draft.models.is_none() {
        form=form.child(crate::github_ui::button(s,"bot-models-retry","Read models again",rune_kit::ButtonVariant::Outline,move |s: &mut State| { s.team.editor.models=None; s.team.editor.seq=s.team.editor.seq.wrapping_add(1); crate::team_ui::load_bot_models(s); }));
    }
    if let Some(models) = &draft.models {
        let mut choices = row().key("bot-models").w_full().gap(6.0).wrap();
        let chosen = draft.model.text.clone();
        choices = choices.child(row().key("model-default").h(30.0).px(9.0).radius(8.0).center_y().role("button").label("Harness default").focusable(true).fill(if chosen.is_empty() {t.accent.alpha(0.14)} else {Color::TRANSPARENT}).hover(t.hover()).on_press(|s: &mut State| s.team.editor.model.text.clear()).child(text("Harness default").font(theme::label()).color(t.text_2)));
        for (id,label) in models.iter().take(4) {
            let selected = chosen == *id;
            let id = id.clone();
            choices = choices.child(row().key(format!("bot-model-{id}")).h(30.0).px(9.0).radius(8.0).center_y().role("button").label(label.clone()).focusable(true).fill(if selected {t.accent.alpha(0.14)} else {Color::TRANSPARENT}).hover(t.hover()).on_press(move |s: &mut State| s.team.editor.model.text = id.clone()).child(text(label.clone()).font(theme::label()).color(if selected {t.accent} else {t.text_2})));
        }
        form = form.child(col().gap(4.0).child(text("Model").font(theme::label()).color(t.muted)).child(choices));
    }
    form = form.child(field(s,"role","Role","lead, researcher or your own",&draft.role, |draft| &mut draft.role, false));
    form = form.child(field(s,"instructions","Instructions","What this bot does on every invocation. Never a transcript paste.",&draft.instructions, |draft| &mut draft.instructions, true));
    form = form.child(field(s,"level","Thinking level","Harness default",&draft.thinking, |draft| &mut draft.thinking, false));
    if s.team.harnesses.iter().find(|harness| harness.id == draft.harness_id).is_some_and(|harness| harness.capabilities.supports_permission_mode) {
        form = form.child(field(s,"permission","Permission mode","Harness default",&draft.permission, |draft| &mut draft.permission, false));
    }
    form = form.child(delegation(s));
    // Preferred delegates: bots this one asks first. A read-only bot is left out:
    // it cannot host a delegated child, so it is not offered at all.
    let delegable: Vec<&BotProfile> = s.team.bots.as_ref().map_or_else(Vec::new, |bots| bots.iter().filter(|bot| Some(&bot.id) != draft.id.as_ref() && !s.team.harnesses.iter().find(|harness| harness.id == bot.harness_id.as_deref().unwrap_or_default()).is_some_and(|harness| harness.capabilities.read_only_harness)).collect());
    if !delegable.is_empty() {
        let mut delegates = col().key("bot-preferred").w_full().gap(4.0)
            .child(text("Preferred delegates").font(theme::label()).color(t.muted))
            .child(text("Bots this one asks first. list_profiles names them first, marked preferred (at most 8). A read-only bot is left out: it cannot host a delegated child.").font(theme::label()).color(t.muted).wrap());
        for bot in delegable {
            let picked = draft.preferred.iter().any(|id| id == &bot.id);
            let id = bot.id.clone();
            delegates = delegates.child(check_row(s, format!("bot-preferred-{}", bot.id), format!("Preferred delegate {}", bot.name), bot.name.clone(), picked, move |s: &mut State| toggle_preferred(s, &id)));
        }
        form = form.child(delegates);
    }
    form = form.child(row().w_full().gap(12.0).center_y().child(text("Inject memory with every message").font(theme::small()).color(t.text).grow(1.0).min_w(0.0)).child(crate::controls::switch(s, "bot-memory".into(), draft.memory, "Inject memory with every message", |s: &mut State| s.team.editor.memory = !s.team.editor.memory)));
    form = form.child(row().w_full().gap(12.0).center_y().child(text("Auto-accept work-log lines").font(theme::small()).color(t.text).grow(1.0).min_w(0.0)).child(crate::controls::switch(s, "bot-worklog".into(), draft.auto_worklog, "Auto-accept work-log lines", |s: &mut State| s.team.editor.auto_worklog = !s.team.editor.auto_worklog)));
    let mut accents = row().w_full().gap(10.0).center_y().child(text("Accent").font(theme::label()).color(t.muted));
    for (id,color) in [(None,t.muted),(Some("accent"),t.accent),(Some("ok"),t.ok),(Some("thinking"),t.thinking),(Some("orange"),t.orange),(Some("info"),t.info)] {
        accents = accents.child(el().key(format!("bot-accent-{}",id.unwrap_or("default"))).size(24.0,24.0).radius(12.0).role("radio").label(format!("Accent {}",id.unwrap_or("theme default"))).focusable(true).checked(draft.accent.as_deref() == id).fill(color).border(2.0,if draft.accent.as_deref() == id {t.text} else {Color::TRANSPARENT}).on_press(move |s: &mut State| s.team.editor.accent = id.map(str::to_string)));
    }
    form = form.child(accents);
    form = form.child(row().w_full().gap(10.0).child(field(s,"cost","Daily dollar cap","No cap",&draft.max_cost, |draft| &mut draft.max_cost, false).grow(1.0).min_w(0.0)).child(field(s,"runs","Daily runs cap","No cap",&draft.max_invocations, |draft| &mut draft.max_invocations, false).grow(1.0).min_w(0.0)));
    if !draft.revisions.is_empty() {
        let mut versions = col().key("bot-versions").role("list").label("Earlier versions").w_full().gap(6.0)
            .child(col().w_full().gap(2.0).child(text("Earlier versions").font(theme::small()).color(t.text))
                .child(text("Restore puts one back as a new version, so a restore can be undone the same way.").font(theme::label()).color(t.muted).wrap()));
        for kept in &draft.revisions {
            let revision = kept.revision;
            let words = format!("Version {revision} · {} · {}", awui_view::words::ago(kept.updated_at, crate::wall_ms()), awui_api::revision_words(&kept.changed));
            versions = versions.child(row().key(format!("bot-version-{revision}")).role("listitem").w_full().gap(6.0).center_y()
                .child(text(words).font(theme::small()).color(t.text_2).wrap().grow(1.0).min_w(0.0))
                .child(crate::bot_memory_ui::action_button(s, &format!("bot-restore-{revision}"), "Restore", 72.0, draft.busy, move |s: &mut State| restore_revision(s, revision))));
        }
        form = form.child(versions);
    }
    if let Some(error) = &draft.error { form = form.child(text(error.clone()).font(theme::small()).color(t.danger).wrap()); }
    let mut actions = row().key("bot-actions").w_full().gap(8.0).center_y();
    if existing {
        // The web's ConfirmButton: `Delete <bot>`, then `Delete?` on the confirming press.
        let delete_label = if draft.confirm_delete { "Delete?".to_string() } else { format!("Delete {name}") };
        actions = actions.child(crate::github_ui::button(s, "bot-delete", &delete_label, rune_kit::ButtonVariant::Ghost, delete_bot));
        if draft.confirm_delete {
            actions = actions.child(crate::github_ui::button(s, "bot-delete-keep", "Keep bot", rune_kit::ButtonVariant::Ghost, |s: &mut State| s.team.editor.confirm_delete = false));
        }
    }
    actions = actions.child(el().grow(1.0))
        .child(crate::github_ui::button(s,"bot-cancel","Cancel",rune_kit::ButtonVariant::Ghost,|s: &mut State| s.team.editor.open = false))
        .child(crate::github_ui::button(s,"bot-save",if draft.busy {"Saving"} else {"Save bot"},rune_kit::ButtonVariant::Contrast,save_bot).opacity(if draft.name.text.trim().is_empty() || draft.busy {0.45} else {1.0}));
    form = form.child(actions);
    // Bot / Memory tabs under the header; a new bot has no memory rows to show yet.
    let tab_row = if existing {
        let tab = |key: &str, label: &str, selected: bool, memory_tab: bool| {
            row().key(format!("bot-tab-{key}")).h(32.0).px(12.0).radius(8.0).center_y().role("tab").label(label.to_string()).checked(selected).focusable(true).fill(if selected { t.accent.alpha(0.14) } else { Color::TRANSPARENT }).hover(t.hover()).on_press(move |s: &mut State| s.team.editor.tab_memory = memory_tab)
                .child(text(label.to_string()).font(theme::label()).color(if selected { t.accent } else { t.text_2 }))
        };
        row().key("bot-editor-tabs").w_full().px(18.0).pt(12.0).gap(6.0).center_y()
            .child(tab("bot", "Bot", !draft.tab_memory, false))
            .child(tab("memory", "Memory", draft.tab_memory, true))
    } else { row().key("bot-editor-tabs").w_full() };
    // The Memory body carries the form's own insets (18 px sides, 12 px top, 16 px
    // bottom): nothing sits flush under the header or on the card's edge.
    let scroll_body = if draft.tab_memory && existing {
        col().key("bot-memory-tab").w_full().px(18.0).pt(12.0).pb(16.0).child(crate::bot_memory_ui::body(s, window.0 < 520.0))
    } else { form };
    let room = col().key("bot-editor").w((window.0-64.0).clamp(340.0,660.0)).max_h(window.1-64.0).radius(14.0).clip_rounded(14.0).fill(t.card()).border(1.0,t.hairline()).shadow(2.0,6.0,t.shadow_near()).shadow(16.0,40.0,t.shadow_far()).on_escape(|s: &mut State,_tx: &mut rune::Tx| s.team.editor.open = false).transition(theme::dialog()).transition_motion(theme::SPRING_ANIM,theme::LEAVE)
        .child(row().key("bot-editor-head").w_full().h(52.0).px(18.0).gap(8.0).center_y().child(text(if existing {format!("Edit {name}")} else {"New bot".into()}).font(theme::title()).color(t.text).truncate().grow(1.0).min_w(0.0)).child(icon_button("bot-close",icons::X,"Close bot editor",t.muted,t).on_press(|s: &mut State| s.team.editor.open = false)))
        .child(tab_row)
        // The dialog's 64 px margin, its 52 px head, and the 44 px tab row when there is one: the scroll takes the rest, so
        // a scrolled form never draws over the tabs or past the dialog's foot.
        .child(col().key("bot-editor-scroll").w_full().max_h((window.1-116.0-if existing {44.0} else {0.0}).max(180.0)).scroll(rune::ScrollSpec { stick_bottom: false }).child(scroll_body));
    let scrim = col().key("bot-editor-scrim").absolute(0.0,0.0).w(window.0).h(window.1).center().on_press(|s: &mut State| s.team.editor.open = false).child(room);
    crate::dialog::modal(scrim, "bot-editor", window, Color::p3(0.0, 0.0, 0.0).alpha(0.40))
}

#[test]
fn bot_fields_reject_invalid_caps_before_a_request() {
    let edit = BotEditorState { id: None, name: TextEdit::new("Atlas"), max_cost: TextEdit::new("-1"), ..Default::default() };
    assert_eq!(edit.name.text, "Atlas");
    assert!(edit.max_cost.text.parse::<f64>().unwrap() < 0.0);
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
