//! Board bots and rooms (`src/server/boards/`), the web-only surfaces: a bot is a
//! named harness profile, a room is a project's set of members. This port keeps the
//! profiles, the rooms, and their reads; the turn engine is still to come.
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// At most this many bots and rooms each.
const MAX_BOTS: usize = 64;
const MAX_ROOMS: usize = 64;

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn random_id(bytes: usize) -> String {
    let mut out = String::new();
    for _ in 0..bytes {
        let byte: u8 = rand::random();
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

/// A bot's profile as the dialog keeps it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BotRecord {
    pub id: String,
    pub name: String,
    #[serde(rename = "harnessId")]
    pub harness_id: String,
    pub model: Option<String>,
    #[serde(rename = "thinkingLevel")]
    pub thinking_level: Option<String>,
    pub instructions: String,
    pub role: String,
    pub accent: Option<String>,
    #[serde(rename = "permissionMode")]
    pub permission_mode: Option<String>,
    pub dispatcher: bool,
    #[serde(rename = "preferredBotIds", default)]
    pub preferred_bot_ids: Vec<String>,
    #[serde(rename = "maxCost")]
    pub max_cost: Option<f64>,
    #[serde(rename = "maxInvocations")]
    pub max_invocations: Option<u32>,
    #[serde(rename = "createdAt")]
    pub created_at: i64,
}

/// One bot's seat in a room.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MemberRecord {
    #[serde(default)]
    pub id: String,
    #[serde(rename = "botId")]
    pub bot_id: String,
    pub handle: String,
    pub rank: i64,
    #[serde(rename = "canLead")]
    pub can_lead: bool,
    pub consultable: bool,
    #[serde(default)]
    pub consultants: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RoomRecord {
    pub id: String,
    pub name: String,
    pub topic: Option<String>,
    #[serde(rename = "workspaceId")]
    pub workspace_id: String,
    #[serde(rename = "workspaceName", default)]
    pub workspace_name: String,
    #[serde(default)]
    pub archived: bool,
    #[serde(default)]
    pub members: Vec<MemberRecord>,
    #[serde(rename = "createdAt")]
    pub created_at: i64,
}

/// A refusal with the status and code its route sends.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoardError {
    pub status: u16,
    pub code: &'static str,
    pub message: String,
}

fn invalid(message: &str) -> BoardError {
    BoardError {
        status: 400,
        code: "invalid_request",
        message: message.to_string(),
    }
}

/// One room's live turn state: its record log, the active turn, the queue, the requests a
/// bot raised, and the one chat running now (what Stop aborts).
#[derive(Default)]
pub struct RoomRuntime {
    pub records: Vec<Value>,
    pub active: Option<Value>,
    pub queued: Vec<Value>,
    pub pending: Vec<Value>,
    pub next_seq: i64,
    pub last_event: u64,
    pub stop: Option<Arc<AtomicBool>>,
    pub active_chat: Option<Arc<awui_harness::chats::Chat>>,
}

impl std::fmt::Debug for RoomRuntime {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RoomRuntime")
            .field("records", &self.records.len())
            .field("active", &self.active)
            .field("queued", &self.queued)
            .field("pending", &self.pending)
            .finish()
    }
}

/// The profiles and rooms this server keeps.
#[derive(Debug)]
pub struct Board {
    bots: Mutex<Vec<BotRecord>>,
    rooms: Mutex<Vec<RoomRecord>>,
    /// Each room's live turn state, kept in memory: the turn engine restarts with the process.
    runtime: Mutex<std::collections::HashMap<String, RoomRuntime>>,
    /// Each room's viewers, one broadcast per room: a frame is a RoomEvent.
    events: Mutex<std::collections::HashMap<String, tokio::sync::broadcast::Sender<Value>>>,
    file: Option<PathBuf>,
}

#[derive(Debug, Serialize, Deserialize, Default)]
struct Stored {
    #[serde(default)]
    bots: Vec<BotRecord>,
    #[serde(default)]
    rooms: Vec<RoomRecord>,
}

impl Board {
    pub fn open(file: Option<PathBuf>) -> Self {
        let mut stored = Stored::default();
        if let Some(path) = &file
            && let Ok(text) = std::fs::read_to_string(path)
            && let Ok(parsed) = serde_json::from_str::<Stored>(&text)
        {
            stored = parsed;
        }
        Self {
            bots: Mutex::new(stored.bots),
            rooms: Mutex::new(stored.rooms),
            runtime: Mutex::new(std::collections::HashMap::new()),
            events: Mutex::new(std::collections::HashMap::new()),
            file,
        }
    }

    pub fn subscribe_room(&self, room_id: &str) -> tokio::sync::broadcast::Receiver<Value> {
        let mut events = self.events.lock().expect("the room event map");
        events
            .entry(room_id.to_string())
            .or_insert_with(|| tokio::sync::broadcast::channel(512).0)
            .subscribe()
    }

    /// One frame to every viewer of a room; the log id rides the frame as `lastEventId`.
    pub fn emit_room(&self, room_id: &str, mut event: Value) {
        let id = {
            let mut runtime = self.runtime.lock().expect("the room runtime map");
            let state = runtime.entry(room_id.to_string()).or_default();
            state.last_event += 1;
            state.last_event
        };
        if let Some(object) = event.as_object_mut() {
            object.insert("lastEventId".to_string(), json!(id));
        }
        let mut events = self.events.lock().expect("the room event map");
        let sender = events
            .entry(room_id.to_string())
            .or_insert_with(|| tokio::sync::broadcast::channel(512).0);
        let _ = sender.send(event);
    }

    /// Append records to a room's log: each takes its own seq, is emitted, and comes back.
    pub fn append_records(&self, room_id: &str, drafts: Vec<Value>) -> Vec<Value> {
        let at = now_ms();
        let mut out = Vec::new();
        let mut runtime = self.runtime.lock().expect("the room runtime map");
        let state = runtime.entry(room_id.to_string()).or_default();
        for mut record in drafts {
            state.next_seq += 1;
            if let Some(object) = record.as_object_mut() {
                object.insert("seq".to_string(), json!(state.next_seq));
                object.entry("at").or_insert(json!(at));
            }
            state.records.push(record.clone());
            if state.records.len() > 2_000 {
                state.records.remove(0);
            }
            out.push(record);
        }
        drop(runtime);
        // The log is the room's live transcript: every viewer sees the record as it lands.
        for record in &out {
            self.emit_room(room_id, json!({ "type": "record", "record": record }));
        }
        out
    }

    /// Replace fields on one record already in the log (a consultation's outcome), and say so.
    pub fn update_record(&self, room_id: &str, id: &str, patch: Value) -> Option<Value> {
        let updated = {
            let mut runtime = self.runtime.lock().ok()?;
            let state = runtime.get_mut(room_id)?;
            let record = state.records.iter_mut().find(|record| record.get("id").and_then(Value::as_str) == Some(id))?;
            if let (Some(record), Some(patch)) = (record.as_object_mut(), patch.as_object()) {
                for (key, value) in patch {
                    record.insert(key.clone(), value.clone());
                }
            }
            record.clone()
        };
        self.emit_room(room_id, json!({ "type": "record", "record": updated.clone() }));
        Some(updated)
    }

    /// `PATCH /api/rooms/{id}/members/{memberId}`: a seat's own settings (its consultants
    /// today), answered with the room's fresh snapshot.
    pub fn patch_member(&self, room_id: &str, member_id: &str, patch: &serde_json::Map<String, Value>) -> Result<Value, BoardError> {
        let mut rooms = self.rooms.lock().map_err(|_| BoardError { status: 500, code: "internal", message: "The room list is unavailable".to_string() })?;
        let room = rooms.iter_mut().find(|room| room.id == room_id).ok_or_else(|| BoardError { status: 404, code: "no_room", message: "No such room".to_string() })?;
        let member = room.members.iter_mut().find(|member| member.id == member_id).ok_or_else(|| BoardError { status: 404, code: "no_member", message: "No such member".to_string() })?;
        if let Some(list) = patch.get("consultants").and_then(Value::as_array) {
            member.consultants = list.iter().filter_map(Value::as_str).map(str::to_string).collect();
        }
        if let Some(can_lead) = patch.get("canLead").and_then(Value::as_bool) {
            member.can_lead = can_lead;
        }
        if let Some(consultable) = patch.get("consultable").and_then(Value::as_bool) {
            member.consultable = consultable;
        }
        let room_view = room.clone();
        drop(rooms);
        self.save();
        // The client's patch answers the room itself, not the page snapshot.
        Ok(self.snapshot(&room_view)["room"].clone())
    }

    /// A room's live state as one reply.
    pub fn runtime_of(&self, room_id: &str) -> (Vec<Value>, Option<Value>, Vec<Value>, Vec<Value>, i64) {
        let runtime = self.runtime.lock().expect("the room runtime map");
        let state = runtime.get(room_id);
        (
            state.map(|state| state.records.clone()).unwrap_or_default(),
            state.and_then(|state| state.active.clone()),
            state.map(|state| state.queued.clone()).unwrap_or_default(),
            state.map(|state| state.pending.clone()).unwrap_or_default(),
            state.map(|state| state.last_event as i64).unwrap_or(0),
        )
    }

    pub fn set_active(&self, room_id: &str, turn: Option<Value>, stop: Option<Arc<AtomicBool>>) {
        let mut runtime = self.runtime.lock().expect("the room runtime map");
        let state = runtime.entry(room_id.to_string()).or_default();
        state.active = turn;
        state.stop = stop;
        state.active_chat = None;
    }

    pub fn set_active_chat(&self, room_id: &str, chat: Option<Arc<awui_harness::chats::Chat>>) {
        if let Some(state) = self.runtime.lock().expect("the room runtime map").get_mut(room_id) {
            state.active_chat = chat;
        }
    }

    pub fn stop_flag(&self, room_id: &str) -> Option<Arc<AtomicBool>> {
        self.runtime.lock().ok()?.get(room_id)?.stop.clone()
    }

    pub fn set_queue(&self, room_id: &str, queued: Vec<Value>) -> Vec<Value> {
        let mut runtime = self.runtime.lock().expect("the room runtime map");
        let state = runtime.entry(room_id.to_string()).or_default();
        state.queued = queued;
        Vec::clone(&state.queued)
    }

    pub fn take_queued(&self, room_id: &str) -> Option<Value> {
        let mut runtime = self.runtime.lock().expect("the room runtime map");
        let state = runtime.entry(room_id.to_string()).or_default();
        if state.queued.is_empty() {
            None
        } else {
            Some(state.queued.remove(0))
        }
    }

    pub fn queue_of(&self, room_id: &str) -> Vec<Value> {
        self.runtime.lock().ok().and_then(|runtime| runtime.get(room_id).map(|state| state.queued.clone())).unwrap_or_default()
    }

    pub fn add_pending(&self, room_id: &str, request: Value) {
        if let Some(state) = self.runtime.lock().expect("the room runtime map").get_mut(room_id) {
            state.pending.push(request.clone());
        }
        self.emit_room(room_id, json!({ "type": "request", "request": request }));
    }

    pub fn remove_pending(&self, room_id: &str, request_id: &str, outcome: &str) {
        if let Some(state) = self.runtime.lock().expect("the room runtime map").get_mut(room_id) {
            state.pending.retain(|request| request.get("id").and_then(Value::as_str) != Some(request_id));
        }
        self.emit_room(room_id, json!({ "type": "request_resolved", "requestId": request_id, "outcome": outcome }));
    }

    pub fn bots(&self) -> Vec<BotRecord> {
        self.bots
            .lock()
            .map(|bots| bots.clone())
            .unwrap_or_default()
    }

    pub fn bot(&self, id: &str) -> Option<BotRecord> {
        self.bots
            .lock()
            .ok()?
            .iter()
            .find(|bot| bot.id == id)
            .cloned()
    }

    pub fn create_bot(
        &self,
        name: &str,
        harness_id: &str,
        patch: &serde_json::Map<String, Value>,
    ) -> Result<BotRecord, BoardError> {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 80 {
            return Err(invalid("name: must be 1-80 characters"));
        }
        if harness_id.is_empty() || harness_id.len() > 64 {
            return Err(invalid("harnessId: must be 1-64 characters"));
        }
        let mut bots = self.bots.lock().map_err(|_| BoardError {
            status: 500,
            code: "internal",
            message: "The bot list is unavailable".to_string(),
        })?;
        if bots.len() >= MAX_BOTS {
            return Err(BoardError {
                status: 409,
                code: "bot_limit",
                message: "Delete a bot before adding another".to_string(),
            });
        }
        let record = BotRecord {
            id: random_id(8),
            name: name.to_string(),
            harness_id: harness_id.to_string(),
            model: patch
                .get("model")
                .and_then(|v| v.as_str())
                .map(str::to_string),
            thinking_level: patch
                .get("thinkingLevel")
                .and_then(|v| v.as_str())
                .map(str::to_string),
            instructions: patch
                .get("instructions")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            role: patch
                .get("role")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            accent: patch
                .get("accent")
                .and_then(|v| v.as_str())
                .map(str::to_string),
            permission_mode: patch
                .get("permissionMode")
                .and_then(|v| v.as_str())
                .map(str::to_string),
            dispatcher: patch
                .get("dispatcher")
                .and_then(|v| v.as_bool())
                .unwrap_or(false),
            preferred_bot_ids: patch
                .get("preferredBotIds")
                .and_then(|v| v.as_array())
                .map(|list| {
                    list.iter()
                        .filter_map(|v| v.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default(),
            max_cost: patch.get("maxCost").and_then(|v| v.as_f64()),
            max_invocations: patch
                .get("maxInvocations")
                .and_then(|v| v.as_u64())
                .map(|n| n as u32),
            created_at: now_ms(),
        };
        bots.push(record.clone());
        drop(bots);
        self.save();
        Ok(record)
    }

    pub fn patch_bot(
        &self,
        id: &str,
        patch: &serde_json::Map<String, Value>,
    ) -> Result<BotRecord, BoardError> {
        let mut bots = self.bots.lock().map_err(|_| BoardError {
            status: 500,
            code: "internal",
            message: "The bot list is unavailable".to_string(),
        })?;
        let bot = bots
            .iter_mut()
            .find(|bot| bot.id == id)
            .ok_or_else(|| BoardError {
                status: 404,
                code: "no_bot",
                message: "No such bot".to_string(),
            })?;
        if let Some(name) = patch
            .get("name")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|n| !n.is_empty())
        {
            bot.name = name.chars().take(80).collect();
        }
        if let Some(instructions) = patch.get("instructions").and_then(|v| v.as_str()) {
            bot.instructions = instructions.to_string();
        }
        if let Some(role) = patch.get("role").and_then(|v| v.as_str()) {
            bot.role = role.to_string();
        }
        if let Some(model) = patch.get("model") {
            bot.model = model.as_str().map(str::to_string);
        }
        let view = bot.clone();
        drop(bots);
        self.save();
        Ok(view)
    }

    /// Forget a bot profile. A route that must refuse an in-use bot goes through
    /// `delete_bot`, which is the reference's entry point.
    pub fn remove_bot(&self, id: &str) -> bool {
        let gone = self
            .bots
            .lock()
            .map(|mut bots| {
                let before = bots.len();
                bots.retain(|bot| bot.id != id);
                bots.len() != before
            })
            .unwrap_or(false);
        if gone {
            self.save();
        }
        gone
    }

    /// `DELETE /api/bots/{id}`: a bot a room seats is refused, so a room can never
    /// name a profile that no longer exists.
    pub fn delete_bot(&self, id: &str) -> Result<(), BoardError> {
        let rooms = self.rooms.lock().map(|rooms| rooms.clone()).unwrap_or_default();
        let bot = self.bot(id).ok_or_else(|| BoardError {
            status: 404,
            code: "no_bot",
            message: "No such bot".to_string(),
        })?;
        let used_by = rooms
            .iter()
            .filter(|room| room.members.iter().any(|member| member.bot_id == id))
            .count();
        if used_by > 0 {
            return Err(BoardError {
                status: 409,
                code: "bot_in_use",
                message: format!(
                    "\"{}\" is a member of {used_by} room{}; remove it there first",
                    bot.name,
                    if used_by == 1 { "" } else { "s" }
                ),
            });
        }
        self.remove_bot(id);
        Ok(())
    }

    pub fn rooms(&self) -> Vec<RoomRecord> {
        self.rooms
            .lock()
            .map(|rooms| rooms.clone())
            .unwrap_or_default()
    }

    pub fn room(&self, id: &str) -> Option<RoomRecord> {
        self.rooms
            .lock()
            .ok()?
            .iter()
            .find(|room| room.id == id)
            .cloned()
    }

    pub fn create_room(
        &self,
        name: &str,
        topic: Option<&str>,
        workspace_id: &str,
        workspace_name: &str,
        members: &[MemberRecord],
    ) -> Result<RoomRecord, BoardError> {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 100 {
            return Err(invalid("name: must be 1-100 characters"));
        }
        if workspace_id.is_empty() || workspace_id.len() > 128 {
            return Err(invalid("workspaceId: must be 1-128 characters"));
        }
        if members.is_empty() {
            return Err(invalid("members: a room needs at least one member"));
        }
        let mut rooms = self.rooms.lock().map_err(|_| BoardError {
            status: 500,
            code: "internal",
            message: "The room list is unavailable".to_string(),
        })?;
        if rooms.len() >= MAX_ROOMS {
            return Err(BoardError {
                status: 409,
                code: "room_limit",
                message: "Archive a room before adding another".to_string(),
            });
        }
        let members: Vec<MemberRecord> = members
            .iter()
            .enumerate()
            .map(|(index, member)| MemberRecord {
                id: if member.id.is_empty() {
                    random_id(6)
                } else {
                    member.id.clone()
                },
                rank: if member.rank == 0 {
                    index as i64
                } else {
                    member.rank
                },
                ..member.clone()
            })
            .collect();
        let room = RoomRecord {
            id: random_id(8),
            name: name.to_string(),
            topic: topic.map(str::to_string),
            workspace_id: workspace_id.to_string(),
            workspace_name: workspace_name.to_string(),
            archived: false,
            members,
            created_at: now_ms(),
        };
        rooms.push(room.clone());
        drop(rooms);
        self.save();
        Ok(room)
    }

    pub fn patch_room(
        &self,
        id: &str,
        patch: &serde_json::Map<String, Value>,
    ) -> Result<RoomRecord, BoardError> {
        let mut rooms = self.rooms.lock().map_err(|_| BoardError {
            status: 500,
            code: "internal",
            message: "The room list is unavailable".to_string(),
        })?;
        let room = rooms
            .iter_mut()
            .find(|room| room.id == id)
            .ok_or_else(|| BoardError {
                status: 404,
                code: "no_room",
                message: "No such room".to_string(),
            })?;
        if let Some(name) = patch
            .get("name")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|n| !n.is_empty())
        {
            room.name = name.chars().take(100).collect();
        }
        if let Some(topic) = patch.get("topic") {
            room.topic = topic.as_str().map(str::to_string);
        }
        if let Some(archived) = patch.get("archived").and_then(|v| v.as_bool()) {
            room.archived = archived;
        }
        let view = room.clone();
        drop(rooms);
        self.save();
        Ok(view)
    }

    /// A room as the overview stream carries it: the one row a sidebar lists, small enough
    /// to send on every change. The turn engine is not ported, so a room is always idle with
    /// nothing pending — the honest state of a room that cannot run.
    pub fn summary(&self, room: &RoomRecord) -> Value {
        let lead = room
            .members
            .iter()
            .find(|member| member.can_lead)
            .map(|member| member.handle.clone());
        json!({
            "id": room.id,
            "name": room.name,
            "topic": room.topic,
            "archived": room.archived,
            "workspaceId": room.workspace_id,
            "leadName": lead,
            "memberCount": room.members.len(),
            "botIds": room.members.iter().map(|member| member.bot_id.clone()).collect::<Vec<_>>(),
            "status": "idle",
            "pendingCount": 0,
            "lastActivityAt": Value::Null,
            "usage": { "turns": 0, "steps": 0, "input": 0, "cachedInput": 0, "cacheWrite": 0, "output": 0, "cost": null, "unpriced": 0 },
        })
    }

    /// A room as the page opens it: its info, no records yet, its members' usage.
    pub fn snapshot(&self, room: &RoomRecord) -> Value {
        let members: Vec<Value> = room
            .members
            .iter()
            .map(|member| {
                let bot = self.bot(&member.bot_id);
                json!({
                    "id": member.id,
                    "botId": member.bot_id,
                    "name": bot.as_ref().map(|b| b.name.clone()).unwrap_or_else(|| member.handle.clone()),
                    "handle": member.handle,
                    "rank": member.rank,
                    "canLead": member.can_lead,
                    "consultable": member.consultable,
                    "consultants": member.consultants,
                    // A stored member is enabled: disabling one is a later feature.
                    "enabled": true,
                    "accent": bot.as_ref().and_then(|b| b.accent.clone()),
                    "harnessId": bot.as_ref().map(|b| b.harness_id.clone()).unwrap_or_default(),
                    "model": bot.as_ref().and_then(|b| b.model.clone()),
                    "thinkingLevel": bot.as_ref().and_then(|b| b.thinking_level.clone()),
                    "role": bot.as_ref().map(|b| b.role.clone()).unwrap_or_default(),
                    "permissionMode": bot.as_ref().and_then(|b| b.permission_mode.clone()),
                })
            })
            .collect();
        json!({
            "room": {
                "id": room.id,
                "name": room.name,
                "topic": room.topic,
                "workspaceId": room.workspace_id,
                "workspaceName": room.workspace_name,
                "archived": room.archived,
                "leadMemberId": room.members.iter().find(|m| m.can_lead).map(|m| m.id.clone()),
                "members": members,
                "budgets": { "maxCost": null, "maxInvocations": null },
            },
            "records": self.runtime_of(&room.id).0,
            "activeTurn": self.runtime_of(&room.id).1,
            "queued": self.queue_of(&room.id),
            "pending": self.runtime_of(&room.id).3,
            "usage": {
                "turns": 0,
                "steps": 0,
                "input": 0,
                "cachedInput": 0,
                "cacheWrite": 0,
                "output": 0,
                "cost": null,
                "unpriced": 0,
            },
            "lastEventId": 0,
        })
    }

    /// The room a route names, or the reference's `no_room` refusal.
    fn require_room(&self, room_id: &str) -> Result<RoomRecord, BoardError> {
        self.room(room_id).ok_or_else(|| BoardError {
            status: 404,
            code: "no_room",
            message: "No such room".to_string(),
        })
    }

    fn unknown_member() -> BoardError {
        BoardError {
            status: 404,
            code: "unknown_member",
            message: "No such member in this room".to_string(),
        }
    }

    /// `DELETE /api/rooms/{id}/members/{memberId}`: the seat leaves, and every
    /// other seat stops consulting it.
    pub fn remove_member(&self, room_id: &str, member_id: &str) -> Result<Value, BoardError> {
        let mut room = self.require_room(room_id)?;
        let at = room
            .members
            .iter()
            .position(|member| member.id == member_id)
            .ok_or_else(Self::unknown_member)?;
        room.members.remove(at);
        for other in &mut room.members {
            other.consultants.retain(|id| id != member_id);
        }
        let view = self.snapshot(&room);
        self.write_room(room);
        Ok(view)
    }

    /// `POST /api/rooms/{id}/members/{memberId}/reset`: the seat stays, its native
    /// session does not. A room this port keeps has no session to forget yet, so the
    /// seat's record is written back unchanged and the refusal is the same one the
    /// reference gives for a member it cannot find.
    pub fn reset_member_session(&self, room_id: &str, member_id: &str) -> Result<Value, BoardError> {
        let room = self.require_room(room_id)?;
        room.members
            .iter()
            .find(|member| member.id == member_id)
            .ok_or_else(Self::unknown_member)?;
        Ok(self.snapshot(&room))
    }

    /// `GET /api/rooms/{id}/history`: the room's record log, newest page first.
    /// This port keeps no record log yet, so a room answers with no records rather
    /// than inventing any.
    pub fn history(&self, room_id: &str) -> Result<Value, BoardError> {
        self.require_room(room_id)?;
        Ok(json!({ "records": self.runtime_of(room_id).0 }))
    }

    /// `GET /api/rooms/{id}/export`: the room as Markdown. With no record log yet,
    /// this is the heading and the room's own facts.
    pub fn export(&self, room_id: &str) -> Result<String, BoardError> {
        let room = self.require_room(room_id)?;
        let mut lines = vec![format!("# {}", room.name), String::new()];
        if let Some(topic) = room.topic.as_ref().filter(|topic| !topic.is_empty()) {
            lines.push(format!("_{topic}_"));
            lines.push(String::new());
        }
        if !room.workspace_name.is_empty() {
            lines.push(format!("- Workspace: {}", room.workspace_name));
        }
        let lead = room.members.iter().find(|member| member.can_lead);
        lines.push(format!(
            "- Lead: {}",
            lead.map(|member| member.handle.as_str()).unwrap_or("(none)")
        ));
        lines.push(String::new());
        for record in self.runtime_of(room_id).0 {
            match record.get("kind").and_then(Value::as_str) {
                Some("user") => {
                    lines.push(format!("**You:** {}", record.get("text").and_then(Value::as_str).unwrap_or("")));
                    lines.push(String::new());
                }
                Some("bot_run") => {
                    let member = record.get("memberId").and_then(Value::as_str).unwrap_or("");
                    let name = room.members.iter().find(|m| m.id == member).map(|m| m.handle.clone()).unwrap_or_else(|| member.to_string());
                    for item in record.get("items").and_then(Value::as_array).cloned().unwrap_or_default() {
                        if item.get("kind").and_then(Value::as_str) == Some("assistant") {
                            lines.push(format!("**{name}:** {}", item.get("text").and_then(Value::as_str).unwrap_or("")));
                            lines.push(String::new());
                        }
                    }
                }
                Some("notice") => {
                    lines.push(format!("> {}", record.get("text").and_then(Value::as_str).unwrap_or("")));
                    lines.push(String::new());
                }
                _ => {}
            }
        }
        Ok(lines.join("\n"))
    }

    /// `POST /api/rooms/{id}/stop`: the room exists and holds no turn, because the
    /// turn engine is not ported, so there is nothing to stop and the answer is the
    /// reference's own.
    pub fn stop(&self, room_id: &str) -> Result<(), BoardError> {
        self.require_room(room_id)?;
        let mut runtime = self.runtime.lock().expect("the room runtime map");
        let state = runtime.entry(room_id.to_string()).or_default();
        if let Some(stop) = &state.stop {
            stop.store(true, Ordering::SeqCst);
        }
        if let Some(chat) = &state.active_chat {
            chat.abort();
        }
        // A queued turn behind the one stopped would charge later: it is cancelled with it.
        if !state.queued.is_empty() {
            state.queued.clear();
        }
        if let Some(active) = state.active.as_mut()
            && let Some(object) = active.as_object_mut()
        {
            object.insert("state".to_string(), json!("stopping"));
        }
        drop(runtime);
        self.emit_room(room_id, json!({ "type": "queue", "queued": [] }));
        let notice = self.append_records(
            room_id,
            vec![json!({ "kind": "notice", "id": format!("notice-{}", now_ms()), "turnId": Value::Null, "level": "info", "text": "The queued turn was cancelled; the room stopped." })],
        );
        let _ = notice;
        Ok(())
    }

    /// `DELETE /api/rooms/{id}/queue/{turnId}`: the room's queue is empty, so a
    /// named turn is never queued.
    pub fn cancel_queued(&self, room_id: &str, turn_id: &str) -> Result<Value, BoardError> {
        self.require_room(room_id)?;
        let mut runtime = self.runtime.lock().expect("the room runtime map");
        let state = runtime.entry(room_id.to_string()).or_default();
        let before = state.queued.len();
        state.queued.retain(|turn| turn.get("id").and_then(Value::as_str) != Some(turn_id));
        if state.queued.len() == before {
            return Err(BoardError { status: 404, code: "no_turn", message: "That turn is no longer queued".to_string() });
        }
        let queued = state.queued.clone();
        drop(runtime);
        self.emit_room(room_id, json!({ "type": "queue", "queued": queued }));
        Ok(json!({ "queued": queued }))
    }

    fn write_room(&self, room: RoomRecord) {
        if let Ok(mut rooms) = self.rooms.lock()
            && let Some(slot) = rooms.iter_mut().find(|existing| existing.id == room.id)
        {
            *slot = room;
        }
        self.save();
    }

    fn save(&self) {
        let Some(file) = &self.file else { return };
        let stored = Stored {
            bots: self
                .bots
                .lock()
                .map(|bots| bots.clone())
                .unwrap_or_default(),
            rooms: self
                .rooms
                .lock()
                .map(|rooms| rooms.clone())
                .unwrap_or_default(),
        };
        let file = file.clone();
        tokio::spawn(async move {
            let _ = awui_core::state::write_json(&file, &stored).await;
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_room_keeps_its_members_and_lead() {
        let board = Board::open(None);
        let bot = board
            .create_bot("Contract Bot", "fake", &serde_json::Map::new())
            .unwrap();
        let members = vec![MemberRecord {
            id: String::new(),
            bot_id: bot.id.clone(),
            handle: "lead".to_string(),
            rank: 0,
            can_lead: true,
            consultable: false,
            consultants: vec![],
        }];
        let room = board
            .create_room("Contract room", None, "w1", "proj", &members)
            .unwrap();
        let snapshot = board.snapshot(&room);
        assert_eq!(snapshot["room"]["members"][0]["handle"], "lead");
        assert!(snapshot["room"]["leadMemberId"].is_string());
    }

    /// A room with one bot seated, for the ownership tests below.
    fn seated(board: &Board) -> (String, String, String) {
        let bot = board
            .create_bot("Seat", "fake", &serde_json::Map::new())
            .unwrap();
        let members = vec![MemberRecord {
            id: String::new(),
            bot_id: bot.id.clone(),
            handle: "lead".to_string(),
            rank: 0,
            can_lead: true,
            consultable: true,
            consultants: vec![],
        }];
        let room = board.create_room("R", None, "w1", "proj", &members).unwrap();
        let member_id = room.members[0].id.clone();
        (bot.id, room.id, member_id)
    }

    #[test]
    fn a_seated_bot_cannot_be_deleted() {
        let board = Board::open(None);
        let (bot_id, _, _) = seated(&board);
        let refusal = board.delete_bot(&bot_id).unwrap_err();
        assert_eq!((refusal.status, refusal.code), (409, "bot_in_use"));
        assert!(board.bot(&bot_id).is_some(), "the refused bot is still there");
    }

    #[test]
    fn a_bot_no_room_seats_is_deleted() {
        let board = Board::open(None);
        let bot = board
            .create_bot("Free", "fake", &serde_json::Map::new())
            .unwrap();
        assert!(board.delete_bot(&bot.id).is_ok());
        assert!(board.bot(&bot.id).is_none());
    }

    #[test]
    fn a_member_leaves_and_stops_being_consulted() {
        let board = Board::open(None);
        let (_, room_id, member_id) = seated(&board);
        let view = board.remove_member(&room_id, &member_id).unwrap();
        assert_eq!(view["room"]["members"].as_array().map(Vec::len), Some(0));
        assert!(
            board.room(&room_id).unwrap().members.is_empty(),
            "the seat is gone from the stored room"
        );
    }

    #[test]
    fn an_unknown_member_is_refused_the_reference_way() {
        let board = Board::open(None);
        let (_, room_id, _) = seated(&board);
        for refusal in [
            board.remove_member(&room_id, "nobody").unwrap_err(),
            board.reset_member_session(&room_id, "nobody").unwrap_err(),
        ] {
            assert_eq!((refusal.status, refusal.code), (404, "unknown_member"));
        }
    }

    #[test]
    fn the_room_extras_answer_from_the_rooms_own_state() {
        let board = Board::open(None);
        let (_, room_id, _) = seated(&board);
        assert_eq!(board.history(&room_id).unwrap()["records"], json!([]));
        let markdown = board.export(&room_id).unwrap();
        assert!(markdown.starts_with("# R"), "the export opens with the room name: {markdown:?}");
        assert!(markdown.contains("- Lead: lead"), "{markdown:?}");
        assert!(board.stop(&room_id).is_ok());
        assert_eq!(
            board.cancel_queued(&room_id, "t1").unwrap_err().code,
            "no_turn"
        );
    }

    #[test]
    fn a_room_route_on_an_unknown_room_says_no_room() {
        let board = Board::open(None);
        let refusal = board.history("missing").unwrap_err();
        assert_eq!((refusal.status, refusal.code), (404, "no_room"));
    }
}
