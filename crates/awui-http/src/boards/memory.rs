//! Per-bot memory and the user's About-you text.
//!
//! One read-modify-write lock protects both the JSON document and its undo log,
//! so an accepted proposal cannot lose an editor's concurrent write. Secret-shaped
//! rows use the same redaction gate as the orchestrator, without ever storing one.
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use awui_orchestrate::lifecycle::OrchestrationError;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::sync::Notify;

pub const MAX_BYTES: usize = 6 * 1024;
pub const MAX_RULES: usize = 50;
pub const MAX_PREFS: usize = 50;
pub const MAX_WORKLOG: usize = 200;
pub const MAX_CHANGES: usize = 20;
const MAX_PROPOSALS: usize = 50;
const MAX_PENDING_PER_BOT: usize = 5;
pub const SECRET_REFUSAL: &str = "That looks like a credential: memory never stores secrets — use your keychain or password manager instead";
const RULES_OVER_CAP: &str = "Rules alone exceed the 6 KB memory cap: delete or shorten a rule first";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RowKind { Rule, Preference, Worklog }

impl RowKind {
    fn index(self, memory: &BotMemory) -> usize { list(self, memory).len() }
    fn cap(self) -> usize { match self { Self::Rule => MAX_RULES, Self::Preference => MAX_PREFS, Self::Worklog => MAX_WORKLOG } }
}
fn list(kind: RowKind, memory: &BotMemory) -> &Vec<String> {
    match kind { RowKind::Rule => &memory.rules, RowKind::Preference => &memory.preferences, RowKind::Worklog => &memory.worklog }
}
fn list_mut(kind: RowKind, memory: &mut BotMemory) -> &mut Vec<String> {
    match kind { RowKind::Rule => &mut memory.rules, RowKind::Preference => &mut memory.preferences, RowKind::Worklog => &mut memory.worklog }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BotMemory {
    #[serde(default)] pub rules: Vec<String>,
    #[serde(default)] pub preferences: Vec<String>,
    #[serde(default)] pub worklog: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AboutYou {
    #[serde(default)] pub name: String,
    #[serde(default)] pub timezone: String,
    #[serde(default)] pub languages: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AddedRow { pub kind: RowKind, pub text: String }

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryChange {
    pub id: String,
    pub at: i64,
    pub kind: String,
    pub row_kind: RowKind,
    pub index: Option<usize>,
    pub text: String,
    pub prev_text: Option<String>,
    pub from_kind: Option<RowKind>,
    pub from_index: Option<usize>,
    pub added: Option<Vec<AddedRow>>,
    pub undone: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryProposal {
    pub id: String,
    pub bot_id: String,
    pub kind: RowKind,
    pub text: String,
    pub chat_id: String,
    pub session_id: Option<String>,
    pub created_at: i64,
    pub state: String,
}

#[derive(Debug, Clone)]
struct BotState {
    memory: BotMemory,
    changes: Vec<MemoryChange>,
}

#[derive(Debug)]
struct Inner {
    dir: Option<PathBuf>,
    about: Mutex<AboutYou>,
    bots: tokio::sync::Mutex<HashMap<String, BotState>>,
    proposals: tokio::sync::Mutex<Vec<MemoryProposal>>,
    /// Serializes file writes so two writers cannot land on disk out of order; taken before the data locks.
    disk: tokio::sync::Mutex<()>,
    refusals: Mutex<HashMap<String, String>>,
    changed: Notify,
}

/// Backed only by awui's own state folder; a harness memory file is never touched.
#[derive(Debug, Clone)]
pub struct MemoryStore { inner: Arc<Inner> }

pub fn looks_secret(text: &str) -> bool { awui_orchestrate::residents::looks_credential_shaped(text) }
fn error(code: &str, message: impl Into<String>) -> OrchestrationError { OrchestrationError::new(code, message.into()) }
fn now_ms() -> i64 { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |duration| duration.as_millis() as i64) }
fn valid_bot_id(id: &str) -> bool { !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-') ) }
fn valid_row(text: &str) -> bool { !text.trim().is_empty() && text.trim().chars().count() <= 500 }

/// Format memory before the 6 KiB cap; the global user text rides only here, not in a row.
pub fn format_memory(memory: &BotMemory, about: &AboutYou) -> String {
    let mut parts = Vec::new();
    for (heading, rows) in [("Rules:", &memory.rules), ("Preferences:", &memory.preferences), ("Work log:", &memory.worklog)] {
        if !rows.is_empty() { parts.push(format!("{}\n{}", heading, rows.iter().map(|row| format!("- {row}")).collect::<Vec<_>>().join("\n"))); }
    }
    let who = [about.name.trim(), about.timezone.trim(), about.languages.trim()].into_iter().filter(|row| !row.is_empty()).collect::<Vec<_>>().join(" · ");
    if !who.is_empty() { parts.push(format!("About you: {who}")); }
    parts.join("\n\n")
}

pub fn cap_memory_text(memory: &BotMemory, about: &AboutYou) -> String {
    if format_memory(memory, about).len() <= MAX_BYTES { return format_memory(memory, about); }
    let mut next = memory.clone();
    while !next.worklog.is_empty() {
        next.worklog.remove(0);
        let text = format_memory(&next, about);
        if text.len() <= MAX_BYTES { return text; }
    }
    while !next.preferences.is_empty() {
        next.preferences.remove(0);
        let text = format_memory(&next, about);
        if text.len() <= MAX_BYTES { return text; }
    }
    format_memory(&BotMemory { rules: next.rules, ..Default::default() }, about)
}

fn rules_bytes(rules: &[String]) -> usize { format_memory(&BotMemory { rules: rules.to_vec(), ..Default::default() }, &AboutYou::default()).len() }
fn check_secret(text: &str) -> Result<(), OrchestrationError> { if looks_secret(text) { Err(error("secret_refused", SECRET_REFUSAL)) } else { Ok(()) } }
fn check_rules(rules: &[String]) -> Result<(), OrchestrationError> { if rules_bytes(rules) > MAX_BYTES { Err(error("memory_full", RULES_OVER_CAP)) } else { Ok(()) } }

impl MemoryStore {
    pub fn open(dir: Option<PathBuf>) -> Self {
        let about = dir.as_deref().and_then(|root| std::fs::read_to_string(root.join("about.json")).ok()).and_then(|text| serde_json::from_str::<AboutYou>(&text).ok()).unwrap_or_default();
        let proposals = dir.as_deref().and_then(|root| std::fs::read_to_string(root.join("proposals.json")).ok())
            .and_then(|text| serde_json::from_str::<Value>(&text).ok())
            .and_then(|raw| raw.get("proposals")?.as_array().cloned())
            .unwrap_or_default().into_iter().filter_map(|raw| serde_json::from_value(raw).ok()).collect();
        Self { inner: Arc::new(Inner { dir, about: Mutex::new(about), bots: tokio::sync::Mutex::new(HashMap::new()), proposals: tokio::sync::Mutex::new(proposals), disk: tokio::sync::Mutex::new(()), refusals: Mutex::new(HashMap::new()), changed: Notify::new() }) }
    }
    pub fn memory() -> Self { Self::open(None) }
    fn bot_file(&self, id: &str) -> Result<Option<PathBuf>, OrchestrationError> {
        if !valid_bot_id(id) { return Err(error("bad_bot_id", "A bot id names its memory file")); }
        Ok(self.inner.dir.as_deref().map(|dir| dir.join(format!("{id}.json"))))
    }
    fn changes_file(&self, id: &str) -> Option<PathBuf> { self.inner.dir.as_deref().map(|dir| dir.join("changes").join(format!("{id}.json"))) }
    async fn save_json(file: Option<&Path>, value: &Value) -> Result<(), OrchestrationError> {
        if let Some(file) = file { awui_core::state::write_json(file, value).await.map_err(|err| error("memory_write", format!("The memory could not be saved: {err}")))?; }
        Ok(())
    }
    async fn read_bot(&self, id: &str) -> Result<BotState, OrchestrationError> {
        let file = self.bot_file(id)?;
        let memory = file.as_deref().and_then(|path| std::fs::read_to_string(path).ok()).and_then(|text| serde_json::from_str::<BotMemory>(&text).ok()).unwrap_or_default();
        let changes = self.changes_file(id).and_then(|path| std::fs::read_to_string(path).ok())
            .and_then(|text| serde_json::from_str::<Value>(&text).ok())
            .and_then(|value| value.get("changes")?.as_array().cloned()).unwrap_or_default()
            .into_iter().filter_map(|value| serde_json::from_value(value).ok()).collect();
        Ok(BotState { memory, changes })
    }
    async fn persist_bot(&self, id: &str, state: &BotState) -> Result<(), OrchestrationError> {
        Self::save_json(self.bot_file(id)?.as_deref(), &serde_json::to_value(&state.memory).unwrap_or(Value::Null)).await?;
        let changes = &state.changes[state.changes.len().saturating_sub(MAX_CHANGES)..];
        Self::save_json(self.changes_file(id).as_deref(), &serde_json::json!({"changes":changes})).await
    }
    async fn update<R>(&self, id: &str, update: impl FnOnce(&mut BotState) -> Result<R, OrchestrationError>) -> Result<R, OrchestrationError> {
        let _disk = self.inner.disk.lock().await;
        let (next, result) = {
            let bots = self.inner.bots.lock().await;
            let state = match bots.get(id) { Some(state) => state.clone(), None => self.read_bot(id).await? };
            let mut next = state.clone();
            let result = update(&mut next)?;
            (next, result)
        };
        self.persist_bot(id, &next).await?;
        self.inner.bots.lock().await.insert(id.to_string(), next);
        self.inner.changed.notify_waiters();
        Ok(result)
    }
    pub async fn get(&self, id: &str) -> BotMemory {
        let bots = self.inner.bots.lock().await;
        if let Some(state) = bots.get(id) { return state.memory.clone(); }
        drop(bots);
        self.read_bot(id).await.map(|bot| bot.memory).unwrap_or_default()
    }
    pub async fn save(&self, id: &str, mut next: BotMemory) -> Result<BotMemory, OrchestrationError> {
        for (name, max) in [("rules", MAX_RULES), ("preferences", MAX_PREFS), ("worklog", MAX_WORKLOG)] {
            let rows = match name { "rules" => &mut next.rules, "preferences" => &mut next.preferences, _ => &mut next.worklog };
            if rows.len() > max { return Err(error("invalid_request", format!("{name}: at most {max} rows"))); }
            for row in rows {
                *row = row.trim().to_string();
                if !valid_row(row) { return Err(error("invalid_request", "Memory rows must be 1-500 characters")); }
                check_secret(row)?;
            }
        }
        check_rules(&next.rules)?;
        self.update(id, |state| { state.memory = next.clone(); Ok(next.clone()) }).await
    }
    pub async fn about(&self) -> AboutYou { self.inner.about.lock().map(|about| about.clone()).unwrap_or_default() }
    pub async fn save_about(&self, about: AboutYou) -> Result<AboutYou, OrchestrationError> {
        if about.name.chars().count() > 80 || about.timezone.chars().count() > 64 || about.languages.chars().count() > 200 { return Err(error("invalid_request", "About you exceeds its field limits")); }
        for text in [&about.name, &about.timezone, &about.languages] { check_secret(text)?; }
        let saved = AboutYou { name:about.name.trim().into(),timezone:about.timezone.trim().into(),languages:about.languages.trim().into() };
        Self::save_json(self.inner.dir.as_deref().map(|dir| dir.join("about.json")).as_deref(), &serde_json::to_value(&saved).unwrap_or(Value::Null)).await?;
        if let Ok(mut slot) = self.inner.about.lock() { *slot = saved.clone(); }
        Ok(saved)
    }
    pub async fn text_for(&self, id: &str, enabled: bool) -> String {
        if !enabled { return String::new(); }
        cap_memory_text(&self.get(id).await, &self.about().await)
    }
    pub async fn bytes_for(&self, id: &str, enabled: bool) -> usize { self.text_for(id, enabled).await.len() }
    pub async fn changes(&self, id: &str) -> Vec<MemoryChange> {
        let bots=self.inner.bots.lock().await;
        if let Some(state)=bots.get(id){state.changes.iter().rev().cloned().collect()}else{self.read_bot(id).await.map(|bot|bot.changes.into_iter().rev().collect()).unwrap_or_default()}
    }

    pub async fn apply_row(&self, id: &str, operation: &Value) -> Result<Value, OrchestrationError> {
        let op = operation.get("op").and_then(Value::as_str).unwrap_or("");
        let kind = match operation.get("kind").and_then(Value::as_str) {
            Some("rule") => RowKind::Rule, Some("preference") => RowKind::Preference, Some("worklog") => RowKind::Worklog,
            _ => return Err(error("bad_memory_row", "A row kind is rule, preference, or worklog")),
        };
        let text = operation.get("text").and_then(Value::as_str).unwrap_or("").trim().to_string();
        if !text.is_empty() { check_secret(&text)?; }
        let index = operation.get("index").and_then(Value::as_u64).map(|index| index as usize);
        let about = self.about().await;
        self.update(id, |state| {
            let (row_kind, index, word, prev_text, from_kind, from_index, change_text) = match op {
                "add" => {
                    if !valid_row(&text) { return Err(error("invalid_request", "A memory row must be 1-500 characters")); }
                    if kind == RowKind::Rule { check_rules(&[state.memory.rules.clone(), vec![text.clone()]].concat())?; }
                    if state.memory_count(kind) >= kind.cap() && kind != RowKind::Worklog { return Err(error("bad_memory_row", format!("Those {} are full (at most {} rows): delete or pin one first", list_label(kind), kind.cap()))); }
                    let text = if kind == RowKind::Worklog { date_stamp(&text, &about) } else { text.clone() };
                    let mut drop = None;
                    if kind == RowKind::Worklog && state.memory.worklog.len() >= MAX_WORKLOG {
                        let prev = state.memory.worklog.remove(0);
                        drop = Some(MemoryChange { id:uuid(),at:now_ms(),kind:"delete".into(),row_kind:kind,index:Some(0),text:String::new(),prev_text:Some(prev),from_kind:None,from_index:None,added:None,undone:false });
                    }
                    list_mut(kind, &mut state.memory).push(text.clone());
                    let index = kind.index(&state.memory) - 1;
                    if let Some(drop) = drop { state.changes.push(drop); }
                    (kind,Some(index),"add".to_string(),None,None,None,text)
                },
                "edit" => {
                    if !valid_row(&text) { return Err(error("invalid_request", "A memory row must be 1-500 characters")); }
                    let at = index.ok_or_else(|| error("bad_memory_row", "An edit names its row"))?;
                    let rows = list_mut(kind, &mut state.memory);
                    let previous = rows.get(at).cloned().ok_or_else(|| error("bad_memory_row", "No such memory row: the list changed under it"))?;
                    rows[at] = text.clone();
                    if kind == RowKind::Rule { check_rules(&state.memory.rules)?; }
                    (kind,Some(at),"edit".into(),Some(previous),None,None,text)
                },
                "delete" => {
                    let at = index.ok_or_else(|| error("bad_memory_row", "A delete names its row"))?;
                    let previous = list_mut(kind, &mut state.memory).get(at). cloned().ok_or_else(|| error("bad_memory_row", "No such memory row: the list changed under it"))?;
                    list_mut(kind, &mut state.memory).remove(at);
                    (kind,Some(at),"delete".into(),Some(previous),None,None,String::new())
                },
                "pin" => {
                    if kind == RowKind::Rule { return Err(error("bad_memory_row", "Only a preference or work-log row can be pinned")); }
                    if state.memory.rules.len() >= MAX_RULES { return Err(error("bad_memory_row", "Rules are full: delete or edit one first")); }
                    if text == "__pin_action__" { return Err(error("invalid_request", "A pin does not edit its row")); }
                    let at = index.ok_or_else(|| error("bad_memory_row", "A pin names its row"))?;
                    let row = list_mut(kind, &mut state.memory).get(at).cloned().ok_or_else(|| error("bad_memory_row", "No such memory row: the list changed under it"))?;
                    check_rules(&[vec![row.clone()],state.memory.rules.clone()].concat())?;
                    list_mut(kind, &mut state.memory).remove(at);
                    state.memory.rules.insert(0,row.clone());
                    (RowKind::Rule,Some(0),"pin".into(),None,Some(kind),Some(at),row)
                },
                _ => return Err(error("bad_memory_row", "A row operation is add, edit, delete, or pin")),
            };
            let change = MemoryChange { id:uuid(),at:now_ms(),kind:word,row_kind,index,text:change_text,prev_text,from_kind,from_index,added:None,undone:false };
            state.changes.push(change.clone());
            Ok(serde_json::json!({"memory":state.memory,"change":change}))
        }).await
    }

    pub async fn undo(&self, id: &str, change_id: &str) -> Result<BotMemory, OrchestrationError> {
        self.update(id, |state| {
                let at = state.changes.iter().position(|change| change.id == change_id).ok_or_else(|| error("bad_memory_undo", "No such memory change: it may have been pruned"))?;
            let change = state.changes[at].clone();
            if change.undone { return Err(error("bad_memory_undo", "That change is already undone")); }
            match change.kind.as_str() {
                "add" => { if !drop_row(&mut state.memory, change.row_kind, &change.text) { return Err(error("bad_memory_undo", "That row is already gone, so there is nothing to undo")); } },
                "delete" => {
                    let rows = list_mut(change.row_kind, &mut state.memory);
                    if rows.len() >= change.row_kind.cap() { return Err(error("bad_memory_undo", "That list is full: undo or delete a newer row first, then restore this one")); }
                    rows.insert(change.index.unwrap_or(rows.len()).min(rows.len()), change.prev_text.unwrap_or_default());
                },
                "edit" => {
                    let rows = list_mut(change.row_kind, &mut state.memory);
                    let at = change.index.filter(|at| rows.get(*at) == Some(&change.text)).or_else(|| rows.iter().position(|row| row == &change.text)).ok_or_else(|| error("bad_memory_undo", "That row changed since, so Undo cannot put it back safely"))?;
                    rows[at] = change.prev_text.unwrap_or_default();
                },
                "pin" => {
                    if !drop_row(&mut state.memory, RowKind::Rule, &change.text) { return Err(error("bad_memory_undo", "That row is already gone, so there is nothing to undo")); }
                    let kind = change.from_kind.unwrap_or(RowKind::Worklog);
                    let rows = list_mut(kind, &mut state.memory);
                    if rows.len() >= kind.cap() { return Err(error("bad_memory_undo", "That list is full: undo or delete a newer row first, then restore this one")); }
                    rows.insert(change.from_index.unwrap_or(rows.len()).min(rows.len()), change.text.clone());
                },
                "import" => { for row in change.added.unwrap_or_default() { drop_row(&mut state.memory, row.kind, &row.text); } },
                _ => return Err(error("bad_memory_undo", "That change cannot be undone")),
            }
            check_rules(&state.memory.rules)?;
            state.changes[at].undone = true;
            Ok(state.memory.clone())
        }).await
    }

    pub async fn import_notes(&self, id: &str, notes: Vec<(String,String)>) -> Result<Value, OrchestrationError> {
        self.update(id, |state| {
            let mut added = 0;
            let mut added_rows = Vec::new();
            let mut skipped = Vec::new();
            for (key,raw) in &notes {
                let text = raw.trim().chars().take(500).collect::<String>();
                if text.is_empty() { continue; }
                if looks_secret(raw) || raw.contains("[redacted") { skipped.push(key.clone()); continue; }
                let kind = if key.to_lowercase().starts_with("rule") { RowKind::Rule } else if key.to_lowercase().starts_with("pref") { RowKind::Preference } else { RowKind::Worklog };
                let rows = list_mut(kind, &mut state.memory);
                if rows.contains(&text) { continue; }
                if rows.len() >= kind.cap() { skipped.push(key.clone()); continue; }
                rows.push(text.clone());
                added += 1;
                added_rows.push(AddedRow {kind,text});
            }
            if added > 0 {
                check_rules(&state.memory.rules)?;
                state.changes.push(MemoryChange { id:uuid(),at:now_ms(),kind:"import".into(),row_kind:RowKind::Worklog,index:None,text:format!("{added} imported"),prev_text:None,from_kind:None,from_index:None,added:Some(added_rows),undone:false });
            }
            Ok(serde_json::json!({"added":added,"skipped":skipped,"noteCount":notes.len()}))
        }).await
    }

    pub async fn propose(&self, bot_id:&str, kind:RowKind, text:&str, chat_id:&str, session_id:Option<String>) -> Result<MemoryProposal, OrchestrationError> {
        let _disk = self.inner.disk.lock().await;
        let (proposal, bounded) = {
            let mut proposals = self.inner.proposals.lock().await;
            if proposals.iter().filter(|proposal|proposal.bot_id == bot_id && proposal.state == "pending").count() >= MAX_PENDING_PER_BOT { return Err(error("too_many_proposals", format!("That bot already has {MAX_PENDING_PER_BOT} unanswered memory proposals: answer or decline one before proposing again"))); }
            let proposal = MemoryProposal {id:uuid(),bot_id:bot_id.into(),kind,text:text.into(),chat_id:chat_id.into(),session_id,created_at:now_ms(),state:"pending".into()};
            proposals.push(proposal.clone());
            let pending = proposals.iter().filter(|proposal|proposal.state == "pending").cloned().collect::<Vec<_>>();
            let settled = proposals.iter().filter(|proposal|proposal.state != "pending").cloned().rev().take(MAX_PROPOSALS).collect::<Vec<_>>();
            let mut bounded = settled.into_iter().rev().collect::<Vec<_>>(); bounded.extend(pending);
            if bounded.len() > MAX_PROPOSALS*2 { bounded = bounded[bounded.len()-MAX_PROPOSALS*2..].to_vec(); }
            (proposal, bounded)
        };
        Self::save_json(self.inner.dir.as_deref().map(|dir|dir.join("proposals.json")).as_deref(),&serde_json::json!({"proposals":bounded})).await?;
        *self.inner.proposals.lock().await = bounded; self.inner.changed.notify_waiters(); Ok(proposal)
    }
    pub async fn proposal(&self, id: &str) -> Option<MemoryProposal> { self.inner.proposals.lock().await.iter().find(|proposal|proposal.id == id).cloned() }
    pub async fn pending_for(&self, chat_id:&str, session_id:Option<&str>) -> Vec<MemoryProposal> { self.inner.proposals.lock().await.iter().filter(|proposal|proposal.state == "pending" && (proposal.chat_id == chat_id || session_id.is_some() && proposal.session_id.as_deref() == session_id)).cloned().collect() }
    pub async fn set_proposal_state(&self, id:&str, state:&str) -> Option<MemoryProposal> {
        let _disk = self.inner.disk.lock().await;
        let mut proposals = self.inner.proposals.lock().await;
        let proposal = proposals.iter_mut().find(|proposal|proposal.id == id)?;
        if proposal.state != "pending" && state != "declined" { return Some(proposal.clone()); }
        proposal.state = state.into();
        let result = proposal.clone(); let saved = proposals.clone(); drop(proposals);
        Self::save_json(self.inner.dir.as_deref().map(|dir|dir.join("proposals.json")).as_deref(),&serde_json::json!({"proposals":saved})).await.ok()?;
        self.inner.changed.notify_waiters(); Some(result)
    }
    pub fn refusal(&self, id:&str) -> Option<String> { let mut refusals = self.inner.refusals.lock().ok()?; refusals.remove(id) }
    pub fn refuse(&self, id:&str, reason:String) {
        if let Ok(mut refusals) = self.inner.refusals.lock() {
            if refusals.len() >= 32 { if let Some(oldest) = refusals.keys().next().cloned() { refusals.remove(&oldest); } }
            refusals.insert(id.into(),reason);
        }
    }
    pub async fn forget_bot(&self, id:&str) -> Result<(), OrchestrationError> {
        let _disk = self.inner.disk.lock().await;
        let mut bots = self.inner.bots.lock().await; bots.remove(id); drop(bots);
        if let Some(root) = self.inner.dir.as_deref() { for file in [root.join(format!("{id}.json")),root.join("changes").join(format!("{id}.json"))] { tokio::fs::remove_file(file).await.ok(); } }
        let mut proposals = self.inner.proposals.lock().await; let mut changed = false;
        for proposal in proposals.iter_mut() { if proposal.bot_id == id && proposal.state == "pending" { proposal.state="declined".into();changed=true; } }
        let saved=proposals.clone(); drop(proposals);
        if changed { Self::save_json(self.inner.dir.as_deref().map(|dir|dir.join("proposals.json")).as_deref(),&serde_json::json!({"proposals":saved})).await?; }
        self.inner.changed.notify_waiters(); Ok(())
    }
    pub async fn notified(&self) { self.inner.changed.notified().await; }
}
impl BotState {
    fn memory_count(&self, kind: RowKind) -> usize { list(kind, &self.memory).len() }
}
fn list_label(kind: RowKind) -> &'static str { match kind { RowKind::Rule => "rules", RowKind::Preference => "preferences", RowKind::Worklog => "worklog" } }
fn drop_row(memory:&mut BotMemory, kind:RowKind, text:&str) -> bool { let rows=list_mut(kind,memory); if let Some(at)=rows.iter().position(|row|row == text) {rows.remove(at);true}else{false} }
fn uuid() -> String { awui_harness::chats::uuid_v4() }
/// An undated worklog gets today's date in the user's IANA zone when the runtime exposes it.
fn date_stamp(text:&str, about:&AboutYou) -> String {
    let bytes=text.as_bytes();
    if bytes.len()>=10 && bytes[0..4].iter().all(u8::is_ascii_digit) && &bytes[4..5]==b"-" && bytes[5..7].iter().all(u8::is_ascii_digit) && &bytes[7..8]==b"-" && bytes[8..10].iter().all(u8::is_ascii_digit) && (bytes.len()==10||matches!(bytes[10],b' '|b'T'|b':')) {return text.into();}
    let date=if about.timezone.trim().is_empty() { local_date(now_ms()) } else { zoned_date(now_ms(),about.timezone.trim()).unwrap_or_else(||local_date(now_ms())) };
    format!("{date}: {text}")
}
fn civil_from_days(days:i64)->(i32,u32,u32){
    let z=days+719_468; let era=if z>=0{z}else{z-146_096}/146_097; let doe=z-era*146_097; let yoe=(doe-doe/1460+doe/36_524-doe/146_096)/365; let mut y=yoe+era*400; let doy=doe-(365*yoe+yoe/4-yoe/100); let mp=(5*doy+2)/153; let d=doy-(153*mp+2)/5+1; let m=mp+if mp<10{3}else{-9}; if m<=2{y+=1}; (y as i32,d as u32,m as u32)
}
fn local_date(now:i64)->String{let(year,month,day)=civil_from_days(now.div_euclid(86_400_000));format!("{year:04}-{month:02}-{day:02}")}
#[cfg(unix)]
fn zoned_date(now:i64,zone:&str)->Option<String>{
    // The machine supplies libc's timezone database; no environment is mutated globally.
    // A fork gives its TZ mutation process-local, as does its subsequent localtime_r call.
    use std::ffi::CString;
    if zone.bytes().any(|byte|byte==0){return None;}
    let zone=CString::new(zone).ok()?;
    let seconds=(now.div_euclid(1000)) as libc::time_t;
    // SAFETY: the child gets valid C strings and a live time_t pointer. The read-side pipe stays
    // valid until waitpid. No Rust memory is shared writable with the child; only its fd is used.
    unsafe {
        let mut fds=[0i32;2];
        if libc::pipe(fds.as_mut_ptr())!=0{return None;}
        let pid=libc::fork();
        if pid<0{libc::close(fds[0]);libc::close(fds[1]);return None;}
        if pid==0 {
            libc::close(fds[0]);
            let name=CString::new("TZ").expect("constant");
            libc::setenv(name.as_ptr(),zone.as_ptr(),1);
            let mut tm=std::mem::MaybeUninit::<libc::tm>::zeroed();
            let ok=!libc::localtime_r(&seconds,tm.as_mut_ptr()).is_null();
            if ok {let tm=tm.assume_init();let text=format!("{:04}-{:02}-{:02}",tm.tm_year+1900,tm.tm_mon+1,tm.tm_mday);libc::write(fds[1],text.as_ptr().cast(),text.len());}
            libc::close(fds[1]);libc::_exit(if ok{0}else{1});
        }
        libc::close(fds[1]);
        let mut result=[0u8;10];let mut count=0usize;
        while count<result.len(){let got=libc::read(fds[0],result[count..].as_mut_ptr().cast(),result.len()-count);if got<=0{break;}count+=got as usize;}
        libc::close(fds[0]);let mut status=0;libc::waitpid(pid,&mut status,0);
        (status==0 && count==10).then(||String::from_utf8_lossy(&result).into_owned())
    }
}
#[cfg(not(unix))] fn zoned_date(_now:i64,_zone:&str)->Option<String>{None}

#[cfg(test)]
mod tests {
    use super::*;
    fn seed_rows(count:usize)->Vec<String>{(0..count).map(|index|format!("2026-12-01: work line {index:03} with enough words to fill the cap quickly and deterministically")).collect()}
    #[test]
    fn the_injection_keeps_rules_and_sheds_the_oldest_lines_first(){
        let memory=BotMemory{rules:vec!["Always cite the failing test first.".into()],preferences:vec![],worklog:seed_rows(200)};
        let text=cap_memory_text(&memory,&AboutYou::default());
        assert!(text.len()<=MAX_BYTES);assert!(text.contains(&memory.rules[0]));assert!(text.contains("work line 199"));assert!(!text.contains("work line 000 with"));
        let fat=(1..=3).map(|n|format!("{}variant {n}","Prefer a long line ".repeat(90))).collect::<Vec<_>>();
        let cut=cap_memory_text(&BotMemory{rules:memory.rules,preferences:fat,worklog:vec!["old log".into()]},&AboutYou::default());
        assert!(cut.len()<=MAX_BYTES);assert!(cut.contains("variant 2"));assert!(cut.contains("- old log"));assert!(!cut.contains("variant 0"));
    }
    #[test]
    fn secret_shapes_include_private_keys_and_not_password_prose(){
        for sample in ["api-key: sk-abcdef123456","-----BEGIN PRIVATE KEY-----\nunterminated","glpat-abcdefghij23456789","xoxp-987654321098-zyxwvutsrqpo","the sudo password is hunter2"] {assert!(looks_secret(sample),"{sample}");}
        assert!(!looks_secret("The password is stored in your keychain, never here."));
    }
    #[tokio::test]
    async fn row_changes_and_undo_are_durable_and_only_undo_once(){
        let root=std::env::temp_dir().join(format!("awui-wp6-memory-{}",uuid()));std::fs::create_dir_all(&root).unwrap();let store=MemoryStore::open(Some(root.clone()));
        store.apply_row("bot",&serde_json::json!({"op":"add","kind":"preference","text":"Short answers."})).await.unwrap();
        store.apply_row("bot",&serde_json::json!({"op":"pin","kind":"preference","index":0})).await.unwrap();
        store.apply_row("bot",&serde_json::json!({"op":"edit","kind":"rule","index":0,"text":"Short answers, always."})).await.unwrap();
        let changes=store.changes("bot").await;assert_eq!(changes.iter().map(|change|change.kind.as_str()).collect::<Vec<_>>(),vec!["edit","pin","add"]);
        let restored=store.undo("bot",&changes[0].id).await.unwrap();assert_eq!(restored.rules,vec!["Short answers."]);assert!(store.undo("bot",&changes[0].id).await.is_err());
        let reopened=MemoryStore::open(Some(root.clone()));assert_eq!(reopened.get("bot").await,restored);let _=std::fs::remove_dir_all(root);
    }
    #[tokio::test]
    async fn a_full_worklog_keeps_the_undo_of_both_the_drop_and_the_add(){
        let store=MemoryStore::memory();store.save("bot",BotMemory{worklog:seed_rows(200),..Default::default()}).await.unwrap();
        store.apply_row("bot",&serde_json::json!({"op":"add","kind":"worklog","text":"2026-12-02: brand-new line"})).await.unwrap();
        let mem=store.get("bot").await;let saved=seed_rows(200);assert_eq!(mem.worklog.len(),200);assert_eq!(mem.worklog[0],saved[1]);
        let changes=store.changes("bot").await;let added=&changes[0].id;let dropped=changes.iter().find(|change|change.kind=="delete").unwrap().id.clone();
        store.undo("bot",added).await.unwrap();store.undo("bot",&dropped).await.unwrap();assert_eq!(store.get("bot").await.worklog,seed_rows(200));
    }
}
