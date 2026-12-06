//! Board bots and rooms (`src/server/boards/`), the web-only surfaces: a bot is a
//! named harness profile, a room is a project's set of members. This port keeps the
//! profiles, the rooms, and their reads; the turn engine is still to come.
use std::path::PathBuf;
use std::sync::Mutex;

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

/// The profiles and rooms this server keeps.
#[derive(Debug)]
pub struct Board {
    bots: Mutex<Vec<BotRecord>>,
    rooms: Mutex<Vec<RoomRecord>>,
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
            file,
        }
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
            "records": [],
            "activeTurn": null,
            "queued": [],
            "pending": [],
            "usage": {
                "cost": 0,
                "invocations": 0,
                "members": [],
            },
            "lastEventId": 0,
        })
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
}
