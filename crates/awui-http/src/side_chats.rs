// Side chats' durable records, in the state folder (`src/server/side-chats.ts`): which child
// belongs to which parent's native session, how it was given that parent's context, and what
// its last run came to. Metadata only: no parent chat id (that is ephemeral), no transcript,
// no digest, no question, no answer, no path. A side chat is hidden from every ordinary list
// while it exists, and its native sessions stay hidden after it is discarded, so a discarded
// one cannot come back as an ordinary chat. The file is bounded: at most
// MAX_SIDE_CHATS_PER_PARENT active children per parent and MAX_SIDE_CHATS in total (a new one
// is refused, never a silent drop), and the newest MAX_HIDDEN_SESSIONS hidden ids are kept.
use std::collections::VecDeque;
use std::sync::Mutex;

use serde_json::{Value, json};

/// Active side chats one parent may have; past this a new one is refused (409 side_limit).
pub const MAX_SIDE_CHATS_PER_PARENT: usize = 20;
/// Every active side chat together, so the file and the right rail stay small.
pub const MAX_SIDE_CHATS: usize = 200;
/// Native sessions remembered as never-listable, after their side chat was discarded.
pub const MAX_HIDDEN_SESSIONS: usize = 2_000;
/// A title is one line of at most this many characters.
const MAX_TITLE_CHARS: usize = 80;
const MAX_ID_CHARS: usize = 64;
const MAX_SESSION_CHARS: usize = 400;

/// One side chat as the server records it: everything a later open, list, or discard needs.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SideChatRecord {
    pub id: String,
    /// The parent's stable native session (`harnessId:nativeId`): the durable parent link.
    pub parent_session_id: String,
    pub parent_workspace_id: String,
    /// The child's namespaced native session; empty until the harness assigns one.
    pub session_id: String,
    pub harness_id: String,
    pub workspace_id: String,
    /// One line, at most 80 characters: the question's opening words, or a title the harness gave.
    pub title: String,
    pub anchor_turn: Option<i64>,
    pub through_turn: i64,
    /// How many of its first prompts are copies of the parent's; None on a record older than this field.
    pub inherited_turns: Option<i64>,
    pub context_mode: String,
    /// True only when the harness enforces read-only; a chat asked to change nothing says false.
    pub read_only: bool,
    /// A prompt-only chat's first tool call: the guard can no longer trust the shared worktree.
    pub tool_activity: bool,
    pub last_status: String,
    /// Its run was cut by an awui restart: needs attention until a new side turn starts.
    pub interrupted: bool,
    pub created_at: i64,
    pub updated_at: i64,
    pub last_opened_at: i64,
}

impl Default for SideChatRecord {
    fn default() -> Self {
        Self {
            id: String::new(),
            parent_session_id: String::new(),
            parent_workspace_id: String::new(),
            session_id: String::new(),
            harness_id: String::new(),
            workspace_id: String::new(),
            title: String::new(),
            anchor_turn: None,
            through_turn: 0,
            inherited_turns: None,
            context_mode: "brief".to_string(),
            read_only: false,
            tool_activity: false,
            last_status: "done".to_string(),
            interrupted: false,
            created_at: 0,
            updated_at: 0,
            last_opened_at: 0,
        }
    }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn short(value: &str, cap: usize) -> bool {
    !value.is_empty() && value.chars().count() <= cap
}

/// A stored record, kept only when it still reads (a hand-edited file loses nothing else).
fn clean(mut raw: SideChatRecord) -> Option<SideChatRecord> {
    if !short(&raw.id, MAX_ID_CHARS) || !short(&raw.parent_session_id, MAX_SESSION_CHARS) || !short(&raw.harness_id, 40) {
        return None;
    }
    if raw.session_id.is_empty() && raw.workspace_id.is_empty() {
        return None;
    }
    if !matches!(raw.context_mode.as_str(), "fork" | "seed" | "brief") {
        raw.context_mode = "brief".to_string();
    }
    if !matches!(raw.last_status.as_str(), "running" | "done" | "error" | "needs_attention") {
        raw.last_status = "needs_attention".to_string();
    }
    // A run that was going when the last process stopped is not running now: nothing resumes it.
    if raw.interrupted || raw.last_status == "running" {
        raw.interrupted = true;
        raw.last_status = "needs_attention".to_string();
    }
    raw.anchor_turn = raw.anchor_turn.filter(|turn| *turn >= 1);
    raw.through_turn = raw.through_turn.max(0);
    raw.inherited_turns = raw.inherited_turns.map(|turns| turns.max(0));
    raw.title = raw.title.chars().take(MAX_TITLE_CHARS).collect();
    if raw.created_at == 0 {
        return None;
    }
    if raw.updated_at == 0 {
        raw.updated_at = raw.created_at;
    }
    if raw.last_opened_at == 0 {
        raw.last_opened_at = raw.created_at;
    }
    Some(raw)
}

pub struct SideChats {
    file: Option<std::path::PathBuf>,
    records: Mutex<Vec<SideChatRecord>>,
    /// Native sessions never listed again: discarded, or left behind by a re-key. Newest last.
    hidden: Mutex<VecDeque<String>>,
}

impl SideChats {
    pub fn in_memory() -> Self {
        Self { file: None, records: Mutex::new(Vec::new()), hidden: Mutex::new(VecDeque::new()) }
    }

    pub fn open(state_dir: &std::path::Path) -> Self {
        let file = state_dir.join("side-chats.json");
        let store = Self { file: Some(file.clone()), records: Mutex::new(Vec::new()), hidden: Mutex::new(VecDeque::new()) };
        if let Ok(text) = std::fs::read_to_string(&file)
            && let Ok(raw) = serde_json::from_str::<Value>(&text)
        {
            if let Some(rows) = raw.get("records").and_then(Value::as_array)
                && let Ok(mut records) = store.records.lock()
            {
                for row in rows {
                    if let Ok(record) = serde_json::from_value::<SideChatRecord>(row.clone())
                        && let Some(record) = clean(record)
                    {
                        records.push(record);
                    }
                }
            }
            if let Some(ids) = raw.get("hidden").and_then(Value::as_array)
                && let Ok(mut hidden) = store.hidden.lock()
            {
                for id in ids.iter().filter_map(Value::as_str).filter(|id| !id.is_empty()) {
                    remember(&mut hidden, id);
                }
            }
        }
        if store.records.lock().is_ok_and(|records| records.iter().any(|record| record.interrupted)) {
            store.persist();
        }
        store
    }

    /// Why another side chat cannot start here, or None: the parent's own cap, or the global one.
    pub fn limit_problem(&self, parent_session_id: &str) -> Option<&'static str> {
        let Ok(records) = self.records.lock() else { return Some("total") };
        if records.len() >= MAX_SIDE_CHATS {
            return Some("total");
        }
        if records.iter().filter(|record| record.parent_session_id == parent_session_id).count() >= MAX_SIDE_CHATS_PER_PARENT {
            return Some("parent");
        }
        None
    }

    /// Take a new record. One with an empty `session_id` stays in memory only: it has no native
    /// session yet to orphan, and it becomes durable the moment the harness names one.
    pub fn add(&self, record: SideChatRecord) {
        let durable = !record.session_id.is_empty();
        if let Ok(mut records) = self.records.lock() {
            records.push(record);
        }
        if durable {
            self.persist();
        }
    }

    pub fn get(&self, id: &str) -> Option<SideChatRecord> {
        self.records.lock().ok()?.iter().find(|record| record.id == id).cloned()
    }

    /// The active record of one namespaced native session, when it is a side chat's.
    pub fn for_session(&self, session_id: &str) -> Option<SideChatRecord> {
        self.records.lock().ok()?.iter().find(|record| record.session_id == session_id).cloned()
    }

    /// The records of one parent, most recently used first: what the right rail lists.
    pub fn of(&self, parent_session_id: &str) -> Vec<SideChatRecord> {
        let Ok(records) = self.records.lock() else { return Vec::new() };
        let mut mine: Vec<SideChatRecord> = records.iter().filter(|record| record.parent_session_id == parent_session_id).cloned().collect();
        mine.sort_by(|a, b| b.last_opened_at.cmp(&a.last_opened_at).then(b.created_at.cmp(&a.created_at)));
        mine
    }

    /// The parents that still hold a record, so a refresher knows whose list may change.
    pub fn parent_sessions(&self) -> Vec<String> {
        let Ok(records) = self.records.lock() else { return Vec::new() };
        let mut out = Vec::new();
        for record in records.iter() {
            if !out.contains(&record.parent_session_id) {
                out.push(record.parent_session_id.clone());
            }
        }
        out
    }

    /// Whether a native session is a side chat's, active or discarded: such a session is never
    /// listed, previewed, shared, handed over, or resumed as an ordinary chat.
    pub fn owns_session(&self, session_id: &str) -> bool {
        if self.hidden.lock().is_ok_and(|hidden| hidden.iter().any(|id| id == session_id)) {
            return true;
        }
        self.records.lock().is_ok_and(|records| records.iter().any(|record| record.session_id == session_id))
    }

    /// What every client sees of one record; `chat_id` is the live chat, when one is open.
    pub fn summary(&self, record: &SideChatRecord, chat_id: Option<&str>) -> Value {
        let mut out = json!({
            "id": record.id,
            "chatId": chat_id,
            "sessionId": if record.session_id.is_empty() { Value::Null } else { json!(record.session_id) },
            "title": record.title,
            "status": record.last_status,
            "anchorTurn": record.anchor_turn,
            "throughTurn": record.through_turn,
            "contextMode": record.context_mode,
            "readOnly": record.read_only,
            "toolActivity": record.tool_activity,
            "createdAt": record.created_at,
            "updatedAt": record.updated_at,
        });
        if let Some(turns) = record.inherited_turns {
            out["inheritedTurns"] = json!(turns);
        }
        if record.interrupted {
            out["interrupted"] = json!(true);
        }
        out
    }

    /// The first assignment of a native session: the record becomes durable here. A record that
    /// already had one is re-keyed instead (which keeps the old id hidden).
    pub fn assign_session(&self, id: &str, session_id: &str) -> bool {
        if session_id.is_empty() {
            return false;
        }
        let changed = if let Ok(mut records) = self.records.lock()
            && let Some(record) = records.iter_mut().find(|record| record.id == id)
            && record.session_id.is_empty()
        {
            record.session_id = session_id.to_string();
            record.updated_at = now_ms();
            true
        } else {
            false
        };
        if changed {
            self.persist();
        }
        changed
    }

    /// A structural change (a run, a title, a request, a first tool call); false when nothing changed.
    pub fn note(&self, id: &str, patch: SideNote) -> bool {
        let changed = if let Ok(mut records) = self.records.lock()
            && let Some(record) = records.iter_mut().find(|record| record.id == id)
        {
            let mut changed = false;
            if let Some(status) = patch.status
                && record.last_status != status
            {
                record.last_status = status.to_string();
                changed = true;
            }
            if let Some(title) = patch.title
                && !title.is_empty()
                && record.title != title
            {
                record.title = title.chars().take(MAX_TITLE_CHARS).collect();
                changed = true;
            }
            if let Some(activity) = patch.tool_activity
                && record.tool_activity != activity
            {
                record.tool_activity = activity;
                changed = true;
            }
            if let Some(interrupted) = patch.interrupted
                && record.interrupted != interrupted
            {
                record.interrupted = interrupted;
                changed = true;
            }
            if changed {
                record.updated_at = now_ms();
            }
            changed
        } else {
            false
        };
        if changed {
            self.persist();
        }
        changed
    }

    /// An open: the record moves to the front of the right rail without any other change.
    pub fn opened(&self, id: &str) {
        if let Ok(mut records) = self.records.lock()
            && let Some(record) = records.iter_mut().find(|record| record.id == id)
        {
            record.last_opened_at = now_ms();
            let _ = record;
        }
        self.persist();
    }

    /// Discard: the record goes, and its native session joins the hidden list, so it can never
    /// return as an ordinary chat and no list has to carry a tombstone. The native transcript
    /// itself is left to its harness: adapters have no common delete.
    pub fn discard(&self, id: &str) -> bool {
        let removed = if let Ok(mut records) = self.records.lock() {
            let found = records.iter().position(|record| record.id == id).map(|at| records.remove(at));
            found
        } else {
            None
        };
        let Some(record) = removed else { return false };
        if !record.session_id.is_empty()
            && let Ok(mut hidden) = self.hidden.lock()
        {
            remember(&mut hidden, &record.session_id);
        }
        self.persist();
        true
    }

    fn persist(&self) {
        let Some(file) = &self.file else { return };
        let records: Vec<SideChatRecord> = self.records.lock().map(|records| records.clone()).unwrap_or_default();
        let hidden: Vec<String> = self.hidden.lock().map(|hidden| hidden.iter().cloned().collect()).unwrap_or_default();
        let text = serde_json::to_string(&json!({ "records": records, "hidden": hidden })).unwrap_or_default();
        let tmp = file.with_extension(format!("json.{}.tmp",std::process::id()));
        if let Some(parent)=file.parent(){let _=std::fs::create_dir_all(parent);}
        let mut options=std::fs::OpenOptions::new();options.write(true).create(true).truncate(true);
        #[cfg(unix)]{use std::os::unix::fs::OpenOptionsExt;options.mode(0o600);}
        if let Ok(mut held)=options.open(&tmp){
            use std::io::Write as _;
            if held.write_all(text.as_bytes()).and_then(|_|held.sync_all()).is_ok(){let _=std::fs::rename(&tmp,file);}else{let _=std::fs::remove_file(&tmp);}
        }
    }
}

/// The fields a structural change may state; absent ones are left as they are.
#[derive(Debug, Clone, Copy, Default)]
pub struct SideNote<'a> {
    pub status: Option<&'a str>,
    pub title: Option<&'a str>,
    pub tool_activity: Option<bool>,
    pub interrupted: Option<bool>,
}

fn remember(hidden: &mut VecDeque<String>, session_id: &str) {
    hidden.retain(|id| id != session_id);
    hidden.push_back(session_id.to_string());
    while hidden.len() > MAX_HIDDEN_SESSIONS {
        hidden.pop_front();
    }
}
