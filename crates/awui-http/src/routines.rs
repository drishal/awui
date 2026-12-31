//! Saved routines, their bounded run history, and agent heartbeats (`src/server/routines.ts`,
//! `routine-runs.ts`, and `heartbeats.ts`). The HTTP routes and background runtime share these
//! stores and the state-folder JSON files; mutations go through the shared temp-file writer.
//! The cadence clock includes local, named-zone, and five-field cron schedules.
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use axum::extract::{Path as AxumPath, Query, State};
use axum::http::{Request, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::app::AppState;

/// The reference refuses a fifty-first routine.
const MAX_ROUTINES: usize = 50;
/// A routine's own history keeps this many records, newest first when served.
const MAX_RUNS_PER_ROUTINE: usize = 20;
/// All routines together retain at most this many records.
const MAX_RUNS: usize = 200;
/// This session list also retains what the runs opened after their records are pruned.
/// Room for the tool-card reader's own sessions (up to 500 an hour) beside every routine's.
const MAX_HIDDEN_SESSIONS: usize = 5000;
/// One history read may not ask for more than this many runs.
const MAX_RUNS_READ: usize = 100;
/// The server keeps fifty heartbeats, with no more than eight for one owner chat.
const MAX_HEARTBEATS: usize = 50;
const MAX_HEARTBEATS_PER_CHAT: usize = 8;

const MAX_NAME_CHARS: usize = 80;
const MAX_PROMPT_CHARS: usize = 100_000;
const MAX_HEARTBEAT_PROMPT_CHARS: usize = 32_000;
const MAX_DETAIL_CHARS: usize = 300;
const MAX_ID_CHARS: usize = 64;
const MAX_SESSION_CHARS: usize = 200;
const MIN_HEARTBEAT_INTERVAL_MS: i64 = 5 * 60_000;
const MAX_HEARTBEAT_INTERVAL_MS: i64 = 24 * 60 * 60_000;
const MAX_SCHEDULE_RUNS: i64 = 10_000;

fn now_millis() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|span| span.as_millis() as i64).unwrap_or(0)
}

/// A fresh UUID, spelled like Node's randomUUID without adding a dependency.
fn new_id() -> String {
    let mut bytes: [u8; 16] = rand::random();
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let hex: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    format!("{}-{}-{}-{}-{}", &hex[..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..])
}

fn unique_id(used: &HashSet<String>) -> String {
    loop {
        let id = new_id();
        if !used.contains(&id) {
            return id;
        }
    }
}

fn truncated(value: &str, cap: usize) -> String {
    value.chars().take(cap).collect()
}

fn detail(value: Option<&str>) -> Option<String> {
    value.map(str::trim).filter(|text| !text.is_empty()).map(|text| truncated(text, MAX_DETAIL_CHARS))
}


/// JavaScript epochs may be fractional. Read them into the millisecond value this store uses,
/// rather than rejecting a valid old schedule because serde_json gave it a float.
fn epoch_value(value: &Value) -> Option<i64> {
    value.as_f64().filter(|number| number.is_finite()).map(|number| number as i64)
}

fn optional_epoch<'de, D>(deserializer: D) -> Result<Option<i64>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = Value::deserialize(deserializer)?;
    Ok(epoch_value(&value))
}

fn required_epoch<'de, D>(deserializer: D) -> Result<i64, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = Value::deserialize(deserializer)?;
    epoch_value(&value).ok_or_else(|| serde::de::Error::custom("a finite epoch in milliseconds is required"))
}
/// The cadence shape already present in routines.json. This module does not evaluate it on read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Cadence {
    Hourly { minute: i64 },
    Daily { hour: i64, minute: i64 },
    Weekdays { hour: i64, minute: i64 },
    Weekly { weekday: i64, hour: i64, minute: i64 },
    Cron { expr: String },
    Once { #[serde(deserialize_with = "required_epoch")] at: i64 },
}

impl Cadence {
    fn valid(&self) -> bool {
        match self {
            Self::Hourly { minute } => (0..=59).contains(minute),
            Self::Daily { hour, minute } | Self::Weekdays { hour, minute } => (0..=23).contains(hour) && (0..=59).contains(minute),
            Self::Weekly { weekday, hour, minute } => (0..=6).contains(weekday) && (0..=23).contains(hour) && (0..=59).contains(minute),
            Self::Cron { expr } => {
                let len = expr.trim().chars().count();
                (1..=120).contains(&len)
            }
            Self::Once { at } => *at > 0,
        }
    }

    fn normalize(&mut self) {
        match self {
            Self::Cron { expr } => *expr = expr.trim().to_string(),
            _ => {}
        }
    }
}

/// Validate and default the strict routineHookSchema object without rerunning persisted secrets.
fn normalize_hook(hook: &mut Value) -> bool {
    let Some(object) = hook.as_object_mut() else { return false };
    let fields = [("secret", 128), ("header", 64), ("headerValue", 200), ("path", 200), ("pathValue", 200), ("dedupePath", 200)];
    if object.len() != fields.len() || object.keys().any(|key| !fields.iter().any(|(name, _)| key == name)) {
        return false;
    }
    for (name, cap) in fields {
        let Some(value) = object.get_mut(name) else { return false };
        let Some(text) = value.as_str() else { return false };
        *value = json!(text.trim());
        if value.as_str().is_none_or(|text| text.chars().count() > cap) {
            return false;
        }
    }
    true
}

/// The possible verdicts shared by a routine and the persisted history.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Outcome {
    Launched,
    Skipped,
    Failed,
    Posted,
    Quiet,
}

fn normalize_outcome(object: &mut Map<String, Value>, name: &str, allowed: &[Outcome]) {
    let outcome = object.get(name).and_then(Value::as_str);
    let accepted = outcome.is_some_and(|raw| allowed.iter().any(|allowed| outcome_name(allowed) == raw));
    object.insert(name.to_string(), if accepted { json!(outcome) } else { Value::Null });
}

fn outcome_name(outcome: &Outcome) -> &'static str {
    match outcome {
        Outcome::Launched => "launched",
        Outcome::Skipped => "skipped",
        Outcome::Failed => "failed",
        Outcome::Posted => "posted",
        Outcome::Quiet => "quiet",
    }
}

/// A saved routine as both the list route and routines.json represent it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Routine {
    #[serde(default)]
    pub id: String,
    pub name: String,
    pub prompt: String,
    pub harness_id: String,
    pub workspace_id: String,
    pub cadence: Cadence,
    #[serde(default)]
    pub precheck: String,
    #[serde(default)]
    pub timezone: String,
    #[serde(default)]
    pub until: Option<i64>,
    #[serde(default)]
    pub max_runs: Option<i64>,
    #[serde(default)]
    pub grace_minutes: i64,
    #[serde(default)]
    pub hook: Option<Value>,
    #[serde(default)]
    pub bot_id: Option<String>,
    #[serde(default)]
    pub room_id: Option<String>,
    #[serde(default = "default_enabled")]
    pub enabled: bool,
    #[serde(default, deserialize_with = "optional_epoch")]
    pub next_run_at: Option<i64>,
    #[serde(default)]
    pub halted: Option<String>,
    #[serde(default)]
    pub runs: i64,
    #[serde(default, deserialize_with = "optional_epoch")]
    pub last_run_at: Option<i64>,
    #[serde(default)]
    pub last_run_outcome: Option<Outcome>,
    #[serde(default)]
    pub last_run_detail: Option<String>,
}

fn default_enabled() -> bool {
    true
}

impl Routine {
    fn normalize(&mut self, new: bool) -> Result<(), String> {
        self.name = self.name.trim().to_string();
        self.prompt = self.prompt.trim().to_string();
        self.precheck = self.precheck.trim().to_string();
        self.timezone = self.timezone.trim().to_string();
        self.cadence.normalize();
        // routineSchema defaults an object hook's six fields before this store sees them.
        if let Some(hook) = &mut self.hook {
            let mut normalized = hook.clone();
            let Some(object) = normalized.as_object_mut() else { return Err("A webhook must be an object".to_string()) };
            for field in ["secret", "header", "headerValue", "path", "pathValue", "dedupePath"] {
                object.entry(field.to_string()).or_insert_with(|| json!(""));
            }
            if !normalize_hook(&mut normalized) {
                return Err("A webhook field is too long or outside its schema".to_string());
            }
            *hook = normalized;
        }
        let name_len = self.name.chars().count();
        let prompt_len = self.prompt.chars().count();
        let valid_id = if new { self.id.is_empty() || self.id.len() <= MAX_ID_CHARS } else { (1..=MAX_ID_CHARS).contains(&self.id.len()) };
        if !valid_id
            || !(1..=MAX_NAME_CHARS).contains(&name_len)
            || !(1..=MAX_PROMPT_CHARS).contains(&prompt_len)
            || self.harness_id.is_empty()
            || self.harness_id.len() > 64
            || self.workspace_id.is_empty()
            || self.workspace_id.len() > 64
            || !self.cadence.valid()
            || self.precheck.chars().count() > 500
            || self.timezone.chars().count() > 64
            || self.until.is_some_and(|at| at <= 0)
            || self.max_runs.is_some_and(|runs| !(1..=MAX_SCHEDULE_RUNS).contains(&runs))
            || !(0..=1440).contains(&self.grace_minutes)
            || self.bot_id.as_ref().is_some_and(|id| id.is_empty() || id.len() > 64)
            || self.room_id.as_ref().is_some_and(|id| id.is_empty() || id.len() > 64)
        {
            return Err("Routine fields do not match the request schema".to_string());
        }
        if new {
            self.halted = None;
            self.runs = 0;
        } else {
            self.runs = self.runs.max(0);
            self.halted = detail(self.halted.as_deref());
        }
        self.last_run_detail = detail(self.last_run_detail.as_deref());
        Ok(())
    }
}

/// A raw routine file loses malformed rows, not the other saved routines.
fn clean_routine(raw: Value, new: bool) -> Result<Routine, String> {
    let Value::Object(mut object) = raw else {
        return Err("A routine must be an object".to_string());
    };
    if !new {
        match object.get("nextRunAt") {
            None => {
                object.insert("nextRunAt".to_string(), Value::Null);
            }
            Some(value) if value.is_null() || value.as_f64().is_some_and(|number| number.is_finite()) => {}
            Some(_) => return Err("nextRunAt must be an epoch or null".to_string()),
        }
        match object.get("lastRunAt") {
            None => {
                object.insert("lastRunAt".to_string(), Value::Null);
            }
            Some(value) if value.is_null() || value.as_i64().is_some() => {}
            Some(_) => return Err("lastRunAt must be an epoch or null".to_string()),
        }
        normalize_outcome(&mut object, "lastRunOutcome", &[Outcome::Launched, Outcome::Skipped, Outcome::Failed, Outcome::Posted, Outcome::Quiet]);
        if !object.get("runs").is_some_and(|runs| runs.as_i64().is_some_and(|runs| runs >= 0)) {
            object.insert("runs".to_string(), json!(0));
        }
        let halted = object.get("halted").and_then(Value::as_str).and_then(|text| detail(Some(text)));
        object.insert("halted".to_string(), json!(halted));
    }
    let mut routine: Routine = serde_json::from_value(Value::Object(object)).map_err(|error| error.to_string())?;
    routine.normalize(new)?;
    Ok(routine)
}

/// Dialog-shaped routine input; defaults match routineSchema, including an enabled routine.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoutineInput {
    #[serde(default)]
    pub id: Option<String>,
    pub name: String,
    pub prompt: String,
    pub harness_id: String,
    pub workspace_id: String,
    pub cadence: Cadence,
    #[serde(default)]
    pub precheck: String,
    #[serde(default)]
    pub timezone: String,
    #[serde(default)]
    pub until: Option<i64>,
    #[serde(default)]
    pub max_runs: Option<i64>,
    #[serde(default)]
    pub grace_minutes: i64,
    #[serde(default)]
    pub hook: Option<Value>,
    #[serde(default)]
    pub bot_id: Option<String>,
    #[serde(default)]
    pub room_id: Option<String>,
    #[serde(default = "default_enabled")]
    pub enabled: bool,
}

impl From<RoutineInput> for Routine {
    fn from(input: RoutineInput) -> Self {
        Self {
            id: input.id.unwrap_or_default(),
            name: input.name,
            prompt: input.prompt,
            harness_id: input.harness_id,
            workspace_id: input.workspace_id,
            cadence: input.cadence,
            precheck: input.precheck,
            timezone: input.timezone,
            until: input.until,
            max_runs: input.max_runs,
            grace_minutes: input.grace_minutes,
            hook: input.hook,
            bot_id: input.bot_id,
            room_id: input.room_id,
            enabled: input.enabled,
            next_run_at: None,
            halted: None,
            runs: 0,
            last_run_at: None,
            last_run_outcome: None,
            last_run_detail: None,
        }
    }
}

/// The file-backed routine catalogue. The route opens it over the configured folder per request,
/// so this slice adds no process-global cache to invalidate after another store changes the file.
#[derive(Debug)]
pub struct Routines {
    records: Vec<Routine>,
    file: PathBuf,
    /// Serializes this file's writes, taken while the caller still holds the data lock so an older
    /// write can never land after a newer one.
    disk: Arc<tokio::sync::Mutex<()>>,
}

/// A file write kept outside the data lock, with the write lock held until it completes.
pub struct PendingWrite { file: PathBuf, stored: Value, _disk: tokio::sync::OwnedMutexGuard<()> }
impl PendingWrite {
    pub async fn land(self) { let _ = awui_core::state::write_json(&self.file, &self.stored).await; }
}

impl Routines {
    pub fn open(state_dir: &Path) -> Self {
        let mut records = Vec::new();
        if let Ok(text) = std::fs::read_to_string(state_dir.join("routines.json"))
            && let Ok(Value::Object(raw)) = serde_json::from_str::<Value>(&text)
        {
            for value in raw.into_values() {
                if let Ok(routine) = clean_routine(value, false)
                    && !records.iter().any(|kept: &Routine| kept.id == routine.id)
                    && records.len() < MAX_ROUTINES
                {
                    records.push(routine);
                }
            }
        }
        Self { records, file: state_dir.join("routines.json"), disk: Arc::new(tokio::sync::Mutex::new(())) }
    }

    /// Soonest first, with routines having no further run at the end as in the reference.
    pub fn all(&self) -> Vec<Routine> {
        let mut records = self.records.clone();
        records.sort_by(|a, b| a.next_run_at.unwrap_or(i64::MAX).cmp(&b.next_run_at.unwrap_or(i64::MAX)).then_with(|| a.name.cmp(&b.name)));
        records
    }

    pub fn get(&self, id: &str) -> Option<Routine> {
        self.records.iter().find(|record| record.id == id).cloned()
    }

    pub fn len(&self) -> usize {
        self.records.len()
    }

    /// Create or replace a record. Only a future one-time slot is scheduled in this slice; the
    /// save route and its full wall-clock/calendar port must add the other cadences explicitly.
    pub async fn save(&mut self, input: RoutineInput, now: i64) -> Result<Routine, String> {
        let wanted_id = input.id.clone();
        let mut routine = Routine::from(input);
        routine.normalize(true)?;
        let existing = wanted_id.as_deref().and_then(|id| self.records.iter().position(|record| record.id == id));
        if existing.is_none() && self.records.len() >= MAX_ROUTINES {
            return Err(format!("At most {MAX_ROUTINES} routines"));
        }
        let previous = existing.and_then(|index| self.records.get(index)).cloned();
        routine.runs = previous.as_ref().map_or(0, |record| record.runs);
        routine.last_run_at = previous.as_ref().and_then(|record| record.last_run_at);
        routine.last_run_outcome = previous.as_ref().and_then(|record| record.last_run_outcome);
        routine.last_run_detail = previous.as_ref().and_then(|record| record.last_run_detail.clone());
        if let Some(problem) = cadence_problem(&routine.cadence, now, &routine.timezone) {
            return Err(problem);
        }
        // An empty secret asks the server to mint one: 24 random bytes, hex.
        if let Some(hook) = &mut routine.hook
            && hook.get("secret").and_then(Value::as_str) == Some("")
        {
            let bytes: [u8; 24] = rand::random();
            hook["secret"] = json!(bytes.iter().map(|byte| format!("{byte:02x}")).collect::<String>());
        }
        if routine.max_runs.is_some_and(|cap| routine.runs >= cap) {
            routine.next_run_at = None;
            routine.halted = Some(format!("stopped after {} run{} (its maxRuns)", routine.runs, if routine.runs == 1 { "" } else { "s" }));
        } else if let Some(next) = next_run_at(&routine.cadence, now, &routine.timezone) {
            routine.next_run_at = Some(next);
            routine.halted = if routine.until.is_some_and(|until| next > until) {
                return Err("that schedule has no run before its expiry".to_string());
            } else {
                None
            };
        } else {
            return Err("that schedule has no run within a year".to_string());
        }
        if routine.id.is_empty() {
            routine.id = unique_id(&self.records.iter().map(|record| record.id.clone()).collect());
        }
        if let Some(index) = existing {
            self.records[index] = routine.clone();
        } else {
            if self.records.iter().any(|record| record.id == routine.id) {
                return Err("A routine already has that id".to_string());
            }
            self.records.push(routine.clone());
        }
        self.write().await.map_err(|error| error.to_string())?;
        Ok(routine)
    }

    /// `markOutcome` records only the verdict. A claim is the only run-count step,
    /// so a posted/quiet reply or a precheck skip cannot count a run twice.
    pub async fn mark_outcome(&mut self, id: &str, outcome: Outcome, detail: Option<&str>, at: i64) {
        if let Some(record) = self.records.iter_mut().find(|record| record.id == id) {
            record.last_run_at = Some(at);
            record.last_run_outcome = Some(outcome);
            record.last_run_detail = crate::routines::detail(detail);
        }
        let _ = self.write().await;
    }

    pub fn due(&self,now:i64)->Vec<Routine>{self.all().into_iter().filter(|routine|routine.enabled&&routine.halted.is_none()&&routine.next_run_at.is_some_and(|at|at<=now)).collect()}

    /// Spend this slot now so an overlapping tick cannot take it. The next slot
    /// (or a halt) is stored before work starts; the settled outcome is separate.
    pub async fn mark_ran(&mut self,id:&str,slot:Option<i64>,at:i64)->Option<Routine>{
        let (next, write) = self.claim_ran(id,slot,at).await?;
        write.land().await;
        Some(next)
    }

    /// Mutate under the data lock and take the write lock while it is still held, so the caller
    /// can drop the data lock before the disk write and readers never wait for disk.
    pub async fn claim_ran(&mut self,id:&str,slot:Option<i64>,at:i64)->Option<(Routine, PendingWrite)>{
        let next = {
            let record=self.records.iter_mut().find(|record|record.id==id&&record.enabled&&record.halted.is_none()&&record.next_run_at==slot&&slot.is_some_and(|slot|slot<=at))?;
            record.runs+=1;
            record.last_run_at=Some(at);
            if record.max_runs.is_some_and(|cap|record.runs>=cap){
                record.next_run_at=None;
                record.halted=Some(format!("stopped after {} run{} (its maxRuns)",record.runs,if record.runs==1{""}else{"s"}));
            }else{
                let next=next_run_at(&record.cadence,at,&record.timezone);
                let expired=record.until.is_some_and(|until| next.is_some_and(|next|next>until));
                if next.is_none(){record.halted=Some(if matches!(record.cadence,Cadence::Once{..}){"ran its one time".to_string()}else{"has no further run".to_string()});}
                else if expired{record.halted=Some(format!("stopped at its expiry ({})",utc_stamp(record.until.unwrap_or_default())));}
                record.next_run_at=if record.halted.is_some(){None}else{next};
            }
            record.clone()
        };
        let disk = self.disk.clone().lock_owned().await;
        let write = PendingWrite { file: self.file.clone(), stored: self.stored(), _disk: disk };
        Some((next, write))
    }


    /// Remove a known record. A persistence failure follows the reference's swallowed write error.
    pub async fn remove(&mut self, id: &str) -> bool {
        let Some(index) = self.records.iter().position(|record| record.id == id) else {
            return false;
        };
        self.records.remove(index);
        let _ = self.write().await;
        true
    }

    /// Every write waits for one a claim still has in flight: that one is older, and would land on top of this.
    async fn write(&self) -> std::io::Result<()> {
        let _disk = self.disk.lock().await;
        awui_core::state::write_json(&self.file, &self.stored()).await
    }

    fn stored(&self) -> Value {
        let records: Map<String, Value> = self.records.iter().map(|record| (record.id.clone(), json!(record))).collect();
        Value::Object(records)
    }
}

/// A history this process shares with every runtime caller. A late Session event
/// can therefore hide a waiting routine, and one finalized file trails the verdict.
pub type SharedRoutineRuns = Arc<tokio::sync::Mutex<RoutineRuns>>;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoutineRun {
    pub id: String,
    pub routine_id: String,
    pub name: String,
    #[serde(deserialize_with = "required_epoch")]
    pub started_at: i64,
    #[serde(deserialize_with = "optional_epoch")]
    pub ended_at: Option<i64>,
    pub outcome: Outcome,
    pub detail: Option<String>,
    pub chat_id: Option<String>,
    pub session_id: Option<String>,
}

fn clean_run(raw: Value) -> Option<RoutineRun> {
    let Value::Object(mut object) = raw else { return None };
    if !object.get("outcome").and_then(Value::as_str).is_some_and(|outcome| ["launched", "skipped", "failed", "posted", "quiet"].contains(&outcome)) {
        return None;
    }
    object.insert("name".to_string(), json!(object.get("name").and_then(Value::as_str).map(|name| truncated(name, MAX_NAME_CHARS)).unwrap_or_default()));
    object.insert("detail".to_string(), json!(detail(object.get("detail").and_then(Value::as_str))));
    object.insert("chatId".to_string(), match object.get("chatId").and_then(Value::as_str) {
        Some(id) if !id.is_empty() => json!(id),
        _ => Value::Null,
    });
    object.insert("sessionId".to_string(), match object.get("sessionId").and_then(Value::as_str) {
        Some(id) if !id.is_empty() && id.len() <= MAX_SESSION_CHARS => json!(id),
        _ => Value::Null,
    });
    let run: RoutineRun = serde_json::from_value(Value::Object(object)).ok()?;
    if run.id.is_empty() || run.routine_id.is_empty() {
        return None;
    }
    Some(run)
}

/// Bounded run history and hidden-session ownership, sharing the reference's file format.
#[derive(Debug)]
pub struct RoutineRuns {
    runs: Vec<RoutineRun>,
    hidden: Vec<String>,
    file: PathBuf,
}

impl RoutineRuns {
    /// Close an interrupted record only when this is a fresh startup (or another explicit
    /// recovery caller). A history GET must not keep rewriting finished timestamps.
    pub async fn recover_expect_idle(state_dir:&Path)->std::io::Result<()>{
        let store=Self::open(state_dir).await;
        store.persist().await
    }

    pub fn read(state_dir: &Path) -> Self {
        Self::load(state_dir, false)
    }

    /// The history as a fresh start finds it: runs the last process left open are closed as failed. Nothing is written.
    pub fn recovered(state_dir: &Path) -> Self {
        Self::load(state_dir, true)
    }

    pub async fn open(state_dir: &Path) -> Self {
        let store = Self::recovered(state_dir);
        let _ = store.persist().await;
        store
    }

    fn load(state_dir: &Path, restart: bool) -> Self {
        let raw = std::fs::read_to_string(state_dir.join("routine-runs.json")).ok().and_then(|text| serde_json::from_str::<Value>(&text).ok());
        let listed = raw.as_ref().and_then(|value| match value {
            Value::Array(runs) => Some(runs.clone()),
            Value::Object(object) => object.get("runs").and_then(Value::as_array).cloned(),
            _ => None,
        });
        let mut store = Self { runs: Vec::new(), hidden: Vec::new(), file: state_dir.join("routine-runs.json") };
        if let Some(listed) = listed {
            store.runs = listed.into_iter().filter_map(clean_run).collect();
        }
        if restart {
            let ended = now_millis();
            for run in &mut store.runs {
                if run.ended_at.is_none() {
                    run.outcome = Outcome::Failed;
                    run.detail = Some("stopped by a restart; nothing was approved".to_string());
                    run.ended_at = Some(ended);
                }
            }
        }
        store.trim_all();
        let sessions: Vec<(String, i64)> = store.runs.iter().filter_map(|run| run.session_id.as_deref().map(|session| (session.to_string(), run.started_at))).collect();
        for (session, at) in sessions {
            store.remember(&session, at);
        }
        if let Some(hidden) = raw.as_ref().and_then(|value| value.get("hidden")).and_then(Value::as_array) {
            for session in hidden.iter().filter_map(Value::as_str).filter(|session| !session.is_empty()) {
                store.remember(session, 0);
            }
        }
        store
    }

    /// Record an actual external runner's start. The shared runtime calls this on all its launch paths.
    pub async fn start(&mut self, routine: &Routine, at: i64) -> Result<RoutineRun, String> {
        let run = RoutineRun {
            id: unique_id(&self.runs.iter().map(|run| run.id.clone()).collect()),
            routine_id: routine.id.clone(),
            name: truncated(&routine.name, MAX_NAME_CHARS),
            started_at: at,
            ended_at: None,
            outcome: Outcome::Launched,
            detail: None,
            chat_id: None,
            session_id: None,
        };
        self.runs.push(run.clone());
        self.trim(&run.routine_id);
        self.persist().await.map_err(|error| error.to_string())?;
        Ok(run)
    }

    /// Name the chat a started run opened, once it exists.
    pub async fn attach(&mut self, run_id: &str, chat_id: &str, session_id: Option<&str>) {
        let remembered = if let Some(run) = self.runs.iter_mut().find(|run| run.id == run_id) {
            if run.chat_id.as_deref() == Some(chat_id) && run.session_id.as_deref() == session_id { return; }
            run.chat_id = Some(chat_id.to_string());
            run.session_id = session_id.filter(|session| !session.is_empty() && session.len() <= MAX_SESSION_CHARS).map(str::to_string);
            run.session_id.clone().map(|session|(session,run.started_at))
        } else { None };
        if let Some((session,at))=remembered{self.remember(&session,at);}
        let _ = self.persist().await;
    }

    /// What a started run came to, when its chat settled.
    pub async fn finish(&mut self, run_id: &str, outcome: Outcome, detail: Option<&str>, at: i64) {
        if let Some(run) = self.runs.iter_mut().find(|run| run.id == run_id) {
            run.outcome = outcome;
            run.detail = detail.map(str::to_string);
            run.ended_at = Some(at);
        }
        let _ = self.persist().await;
    }

    /// Newest first, optionally only one routine, with the bounded page size checked at the route.
    pub fn list(&self, routine_id: Option<&str>, limit: usize) -> Vec<RoutineRun> {
        self.runs.iter().rev().filter(|run| routine_id.is_none_or(|id| run.routine_id == id)).take(limit).cloned().collect()
    }

    pub fn len(&self) -> usize {
        self.runs.len()
    }

    pub fn hidden_len(&self) -> usize {
        self.hidden.len()
    }

    /// Deletion forgets records, not session ownership: old agent sessions stay out of the sidebar.
    pub async fn forget(&mut self, routine_id: &str) {
        let before = self.runs.len();
        self.runs.retain(|run| run.routine_id != routine_id);
        if self.runs.len() != before {
            let _ = self.persist().await;
        }
    }

    pub fn is_hidden(&self, session: &str) -> bool {
        self.hidden.iter().any(|known| known == session)
    }

    /// Hide an owned writer/session without touching the harness's own history.
    pub async fn hide(&mut self, session: &str) -> Result<(), String> {
        if session.is_empty() {
            return Ok(());
        }
        self.remember(session, 0);
        self.persist().await.map_err(|error| error.to_string())
    }

    fn remember(&mut self, session: &str, _at: i64) {
        if self.hidden.iter().any(|known| known == session) {
            return;
        }
        self.hidden.push(session.to_string());
        if self.hidden.len() > MAX_HIDDEN_SESSIONS {
            let extra = self.hidden.len() - MAX_HIDDEN_SESSIONS;
            self.hidden.drain(..extra);
        }
    }
    fn trim(&mut self, routine_id: &str) {
        let indexes: Vec<usize> = self.runs.iter().enumerate().filter(|(_, run)| run.routine_id == routine_id).map(|(index, _)| index).collect();
        if indexes.len() > MAX_RUNS_PER_ROUTINE {
            let drop: HashSet<usize> = indexes[..indexes.len() - MAX_RUNS_PER_ROUTINE].iter().copied().collect();
            self.runs = self.runs.drain(..).enumerate().filter(|(index, _)| !drop.contains(index)).map(|(_, run)| run).collect();
        }
        self.trim_all();
    }

    fn trim_all(&mut self) {
        if self.runs.len() > MAX_RUNS {
            let extra = self.runs.len() - MAX_RUNS;
            self.runs.drain(..extra);
        }
    }

    pub(crate) async fn persist(&self) -> std::io::Result<()> {
        awui_core::state::write_json(&self.file, &json!({ "runs": self.runs, "hidden": self.hidden })).await
    }
}

/// A heartbeat's owner and workspace stay server-side; the list gets a separate wire projection.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Heartbeat {
    pub id: String,
    pub name: String,
    pub prompt: String,
    pub interval_ms: i64,
    #[serde(default = "default_schedule_runs")]
    pub max_runs: i64,
    pub owner_harness_id: String,
    pub owner_native_id: String,
    pub workspace_path: String,
    #[serde(deserialize_with = "required_epoch")]
    pub created_at: i64,
    #[serde(default, deserialize_with = "optional_epoch")]
    pub next_run_at: Option<i64>,
    #[serde(default)]
    pub runs: i64,
    #[serde(default, deserialize_with = "optional_epoch")]
    pub last_run_at: Option<i64>,
    #[serde(default)]
    pub last_run_outcome: Option<Outcome>,
    #[serde(default)]
    pub last_run_detail: Option<String>,
    #[serde(default)]
    pub halted: Option<String>,
    #[serde(default, deserialize_with = "optional_epoch")]
    pub cancelled_at: Option<i64>,
}

fn default_schedule_runs() -> i64 {
    MAX_SCHEDULE_RUNS
}

fn clean_heartbeat(raw: Value) -> Option<Heartbeat> {
    let Value::Object(mut object) = raw else { return None };
    let name = object.get("name")?.as_str()?.trim();
    if name.is_empty() {
        return None;
    }
    object.insert("name".to_string(), json!(truncated(name, MAX_NAME_CHARS)));
    if !object.get("prompt").and_then(Value::as_str).is_some_and(|prompt| !prompt.trim().is_empty()) {
        return None;
    }
    let interval = object.get("intervalMs").and_then(Value::as_i64);
    if !interval.is_some_and(|interval| (MIN_HEARTBEAT_INTERVAL_MS..=MAX_HEARTBEAT_INTERVAL_MS).contains(&interval)) {
        return None;
    }
    object.insert("maxRuns".to_string(), json!(object.get("maxRuns").and_then(Value::as_i64).filter(|runs| (1..=MAX_SCHEDULE_RUNS).contains(runs)).unwrap_or(MAX_SCHEDULE_RUNS)));
    object.insert("runs".to_string(), json!(object.get("runs").and_then(Value::as_i64).filter(|runs| (0..=MAX_SCHEDULE_RUNS).contains(runs)).unwrap_or(0)));
    for field in ["createdAt", "nextRunAt", "lastRunAt", "cancelledAt"] {
        if !object.get(field).is_some_and(|value| value.is_null() || value.as_f64().is_some_and(|number| number.is_finite())) {
            object.insert(field.to_string(), Value::Null);
        }
    }
    normalize_outcome(&mut object, "lastRunOutcome", &[Outcome::Launched, Outcome::Skipped, Outcome::Failed]);
    object.insert("lastRunDetail".to_string(), json!(detail(object.get("lastRunDetail").and_then(Value::as_str))));
    object.insert("halted".to_string(), json!(detail(object.get("halted").and_then(Value::as_str))));
    if object.get("createdAt").is_none_or(Value::is_null) {
        object.insert("createdAt".to_string(), json!(now_millis()));
    }
    if object.get("cancelledAt").and_then(epoch_value).is_some() {
        object.insert("nextRunAt".to_string(), Value::Null);
    }
    let beat: Heartbeat = serde_json::from_value(Value::Object(object)).ok()?;
    if beat.id.is_empty()
        || beat.owner_harness_id.is_empty()
        || beat.owner_native_id.is_empty()
        || beat.workspace_path.is_empty()
    {
        return None;
    }
    Some(beat)
}

/// The exact public heartbeat shape, never its workspace binding.
fn heartbeat_view(beat: &Heartbeat) -> Value {
    json!({
        "id": &beat.id,
        "prompt": beat.prompt,
        "intervalMs": beat.interval_ms,
        "maxRuns": beat.max_runs,
        "runs": beat.runs,
        "nextRunAt": beat.next_run_at,
        "lastRunAt": beat.last_run_at,
        "lastRunOutcome": beat.last_run_outcome,
        "lastRunDetail": beat.last_run_detail,
        "halted": beat.halted,
        "cancelledAt": beat.cancelled_at,
        "ownerSessionId": format!("{}:{}", beat.owner_harness_id, beat.owner_native_id),
    })
}

/// Heartbeats as heartbeats.json stores them, in insertion order like the reference's Map.
#[derive(Debug)]
pub struct Heartbeats {
    records: Vec<Heartbeat>,
    file: PathBuf,
    disk: Arc<tokio::sync::Mutex<()>>,
}

impl Heartbeats {
    pub fn open(state_dir: &Path) -> Self {
        let mut records = Vec::new();
        if let Ok(text) = std::fs::read_to_string(state_dir.join("heartbeats.json"))
            && let Ok(raw) = serde_json::from_str::<Value>(&text)
            && let Some(heartbeats) = raw.get("heartbeats").and_then(Value::as_object)
        {
            for value in heartbeats.values().cloned() {
                if let Some(beat) = clean_heartbeat(value)
                    && !records.iter().any(|kept: &Heartbeat| kept.id == beat.id)
                    && records.len() < MAX_HEARTBEATS
                {
                    records.push(beat);
                }
            }
        }
        Self { records, file: state_dir.join("heartbeats.json"), disk: Arc::new(tokio::sync::Mutex::new(())) }
    }

    pub fn all(&self) -> Vec<Heartbeat> {
        let mut records = self.records.clone();
        records.sort_by(|a, b| a.next_run_at.unwrap_or(i64::MAX).cmp(&b.next_run_at.unwrap_or(i64::MAX)).then_with(|| a.name.cmp(&b.name)));
        records
    }

    pub fn get(&self, id: &str) -> Option<Heartbeat> {
        self.records.iter().find(|beat| beat.id == id).cloned()
    }

    pub fn len(&self) -> usize {
        self.records.len()
    }

    /// Persist a heartbeat for its server-derived owner. The scheduling tool will call this;
    /// this slice exposes no new HTTP or orchestration endpoint for creating one.
    pub async fn save(&mut self, owner: (&str, &str, &str), name: &str, prompt: &str, interval_ms: i64, max_runs: Option<i64>, now: i64) -> Result<Heartbeat, String> {
        let (harness, native, workspace) = owner;
        let name = name.trim();
        let prompt = prompt.trim();
        if harness.is_empty() || native.is_empty() || workspace.is_empty() {
            return Err("A heartbeat needs a chat and workspace".to_string());
        }
        if name.is_empty() || name.chars().count() > MAX_NAME_CHARS || prompt.is_empty() || prompt.chars().count() > MAX_HEARTBEAT_PROMPT_CHARS {
            return Err("Heartbeat name or prompt is outside its bounds".to_string());
        }
        if !(MIN_HEARTBEAT_INTERVAL_MS..=MAX_HEARTBEAT_INTERVAL_MS).contains(&interval_ms) || max_runs.is_some_and(|runs| !(1..=MAX_SCHEDULE_RUNS).contains(&runs)) {
            return Err("Heartbeat interval or run cap is outside its bounds".to_string());
        }
        if self.records.len() >= MAX_HEARTBEATS {
            return Err(format!("At most {MAX_HEARTBEATS} heartbeats on this server"));
        }
        if self.records.iter().filter(|beat| beat.owner_harness_id == harness && beat.owner_native_id == native).count() >= MAX_HEARTBEATS_PER_CHAT {
            return Err(format!("A chat may schedule at most {MAX_HEARTBEATS_PER_CHAT} heartbeats"));
        }
        let beat = Heartbeat {
            id: unique_id(&self.records.iter().map(|beat| beat.id.clone()).collect()),
            name: name.to_string(),
            prompt: prompt.to_string(),
            interval_ms,
            max_runs: max_runs.unwrap_or(MAX_SCHEDULE_RUNS),
            owner_harness_id: harness.to_string(),
            owner_native_id: native.to_string(),
            workspace_path: workspace.to_string(),
            created_at: now,
            next_run_at: now.checked_add(interval_ms),
            runs: 0,
            last_run_at: None,
            last_run_outcome: None,
            last_run_detail: None,
            halted: None,
            cancelled_at: None,
        };
        self.records.push(beat.clone());
        self.write().await.map_err(|error| error.to_string())?;
        Ok(beat)
    }

    /// Cancellation is idempotent for an owner's existing heartbeat, as in the reference.
    pub async fn cancel(&mut self, id: &str, harness: &str, native: &str) -> bool {
        let Some(index) = self.records.iter().position(|beat| beat.id == id && beat.owner_harness_id == harness && beat.owner_native_id == native) else {
            return false;
        };
        let Some(beat) = self.records.get(index) else { return false };
        if beat.cancelled_at.is_some() {
            return true;
        }
        if let Some(beat) = self.records.get_mut(index) {
            beat.cancelled_at = Some(now_millis());
            beat.next_run_at = None;
        }
        let _ = self.write().await;
        true
    }

    /// Every write waits for one a claim still has in flight: that one is older, and would land on top of this.
    async fn write(&self) -> std::io::Result<()> {
        let _disk = self.disk.lock().await;
        awui_core::state::write_json(&self.file, &self.stored()).await
    }

    fn stored(&self) -> Value {
        let heartbeats: Map<String, Value> = self.records.iter().map(|beat| (beat.id.clone(), json!(beat))).collect();
        json!({ "heartbeats": heartbeats })
    }
    pub fn due(&self,now:i64)->Vec<Heartbeat>{self.all().into_iter().filter(|beat|beat.cancelled_at.is_none()&&beat.halted.is_none()&&beat.next_run_at.is_some_and(|at|at<=now)).collect()}

    /// Claim this heartbeat before resolving its owner. Its next interval is
    /// persisted whether the target is live, known-but-closed, busy, or missing.
    pub async fn mark_ran(&mut self,id:&str,slot:Option<i64>,at:i64)->Option<Heartbeat>{
        let (next, write)=self.claim_ran(id,slot,at).await?;
        write.land().await;
        Some(next)
    }

    pub async fn claim_ran(&mut self,id:&str,slot:Option<i64>,at:i64)->Option<(Heartbeat, PendingWrite)>{
        let next = {
            let beat=self.records.iter_mut().find(|beat|beat.id==id&&beat.cancelled_at.is_none()&&beat.halted.is_none()&&beat.next_run_at==slot&&slot.is_some_and(|due|due<=at))?;
            beat.runs+=1;beat.last_run_at=Some(at);
            if beat.runs>=beat.max_runs{
                beat.next_run_at=None;
                beat.halted=Some(format!("stopped after {} run{} (its maxRuns)",beat.runs,if beat.runs==1{""}else{"s"}));
            }else{beat.next_run_at=Some(at+beat.interval_ms)}
            beat.clone()
        };
        let disk = self.disk.clone().lock_owned().await;
        let write = PendingWrite { file: self.file.clone(), stored: self.stored(), _disk: disk };
        Some((next, write))
    }

    pub async fn outcome(&mut self,id:&str,outcome:Outcome,detail:Option<&str>)->Option<Heartbeat>{
        let beat=self.records.iter_mut().find(|beat|beat.id==id)?;
        beat.last_run_outcome=Some(outcome);beat.last_run_detail=crate::routines::detail(detail);let next=beat.clone();let _=self.write().await;Some(next)
    }

    pub fn from_chat(&self,harness:&str,native:&str)->Vec<Heartbeat>{self.all().into_iter().filter(|beat|beat.owner_harness_id==harness&&beat.owner_native_id==native).collect()}
}

/// Every route this module owns; PUT, hooks, and the timer's runner remain outside this slice.
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/routines", get(list_routines).put(save_routine))
        .route("/api/routines/runs", get(list_runs))
        .route("/api/routines/{id}/run", post(run_routine))
        .route("/api/hooks/{id}", post(routine_hook))
        .route("/api/routines/{id}", delete(remove_routine))
        .route("/api/heartbeats", get(list_heartbeats))
        .route("/api/heartbeats/{id}", delete(cancel_heartbeat))
}

/// `GET /api/routines`: every saved routine, soonest first.
async fn list_routines(State(state): State<AppState>, req: Request<axum::body::Body>) -> Response {
    if let Some(refusal) = crate::app::require_grant(&state, crate::app::trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    Json(json!({ "routines": state.routines().lock().await.all() })).into_response()
}

/// `GET /api/routines/runs`: bounded, newest-first history from routine-runs.json.
async fn list_runs(State(state): State<AppState>, req: Request<axum::body::Body>) -> Response {
    if let Some(refusal) = crate::app::require_grant(&state, crate::app::trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    let Ok(Query(params)) = Query::<BTreeMap<String, String>>::try_from_uri(req.uri()) else {
        return crate::app::error_response(StatusCode::BAD_REQUEST, "invalid_request", "Invalid routine run query", None);
    };
    let routine_id = params.get("routineId").map(String::as_str);
    if routine_id.is_some_and(|id| id.is_empty() || id.len() > MAX_ID_CHARS) {
        return crate::app::error_response(StatusCode::BAD_REQUEST, "invalid_request", "routineId: must be 1-64 characters", None);
    }
    let limit = match params.get("limit") {
        None => 20,
        Some(raw) => match raw.parse::<f64>() {
            Ok(number) if number.fract() == 0.0 && (1.0..=MAX_RUNS_READ as f64).contains(&number) => number as usize,
            _ => return crate::app::error_response(StatusCode::BAD_REQUEST, "invalid_request", "limit: must be an integer from 1 to 100", None),
        },
    };
    let runs = {
        let history=state.routine_runs().lock().await;
        history.list(routine_id,limit)
    };
    let runs: Vec<RoutineRun> = runs
        .into_iter()
        .into_iter()
        .map(|mut run| {
            if run.chat_id.as_ref().is_some_and(|id| state.chats().get(id).is_none()) {
                run.chat_id = None;
            }
            run
        })
        .collect();
    Json(json!({ "runs": runs })).into_response()
}

/// `DELETE /api/routines/:id`: remove its records but retain its hidden-session ownership.
async fn remove_routine(State(state): State<AppState>, AxumPath(id): AxumPath<String>, req: Request<axum::body::Body>) -> Response {
    if let Some(refusal) = crate::app::require_grant(&state, crate::app::trusted_of(&req).as_ref(), "routines.manage") {
        return refusal;
    }
    if !state.routines().lock().await.remove(&id).await {
        return crate::app::error_response(StatusCode::NOT_FOUND, "no_routine", "No such routine", None);
    }
    state.routine_runs().lock().await.forget(&id).await;
    Json(json!({ "ok": true })).into_response()
}

/// `GET /api/heartbeats`: the public view, without the workspace or separate owner fields.
async fn list_heartbeats(State(state): State<AppState>, req: Request<axum::body::Body>) -> Response {
    if let Some(refusal) = crate::app::require_grant(&state, crate::app::trusted_of(&req).as_ref(), "routines.manage") {
        return refusal;
    }
    let heartbeats: Vec<Value> = state.heartbeats().lock().await.all().iter().map(heartbeat_view).collect();
    Json(json!({ "heartbeats": heartbeats })).into_response()
}

/// `DELETE /api/heartbeats/:id`: cancel as the stored owner, never trusting caller ownership input.
async fn cancel_heartbeat(State(state): State<AppState>, AxumPath(id): AxumPath<String>, req: Request<axum::body::Body>) -> Response {
    if let Some(refusal) = crate::app::require_grant(&state, crate::app::trusted_of(&req).as_ref(), "routines.manage") {
        return refusal;
    }
        let mut heartbeats=state.heartbeats().lock().await;
        let Some(beat)=heartbeats.get(&id) else {return crate::app::error_response(StatusCode::NOT_FOUND,"no_heartbeat","No such heartbeat",None)};
        let _=heartbeats.cancel(&id,&beat.owner_harness_id,&beat.owner_native_id).await;
    Json(json!({ "cancelled": true })).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TestDir(PathBuf);

    impl TestDir {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("awui-routines-{name}-{}-{}", std::process::id(), rand::random::<u64>()));
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn once(at: i64, name: &str) -> RoutineInput {
        serde_json::from_value(json!({
            "name": name,
            "prompt": "Review today's commits",
            "harnessId": "fake",
            "workspaceId": "project",
            "cadence": { "kind": "once", "at": at }
        }))
        .unwrap()
    }

    fn run_routine(id: &str) -> Routine {
        clean_routine(json!({
            "id": id,
            "name": "Nightly review",
            "prompt": "Review today's commits",
            "harnessId": "fake",
            "workspaceId": "project",
            "cadence": { "kind": "once", "at": 1000 }
        }), true)
        .unwrap()
    }

    #[tokio::test]
    async fn a_saved_routine_survives_a_fresh_store() {
        let dir = TestDir::new("reload");
        let first = once(4_000_000_000_000, "Nightly");
        let saved = Routines::open(dir.path()).save(first, 1_000).await.unwrap();
        let reopened = Routines::open(dir.path());
        assert_eq!(reopened.get(&saved.id), Some(saved));
    }

    #[tokio::test]
    async fn two_saves_make_distinct_noncolliding_ids() {
        let dir = TestDir::new("ids");
        let mut store = Routines::open(dir.path());
        let a = store.save(once(4_000_000_000_000, "A"), 1_000).await.unwrap();
        let b = store.save(once(4_000_000_000_100, "B"), 1_000).await.unwrap();
        assert_ne!(a.id, b.id);
        assert_eq!(store.len(), 2);
        assert!(!a.id.is_empty());
        assert!(!b.id.is_empty());
    }

    #[tokio::test]
    async fn every_collection_stays_within_its_documented_cap() {
        let dir = TestDir::new("caps");
        let mut routines = Routines::open(dir.path());
        for index in 0..MAX_ROUTINES {
            routines.save(once(4_000_000_000_000 + index as i64, &format!("Routine {index}")), 1_000).await.unwrap();
        }
        assert!(routines.save(once(4_000_001_000_000, "One too many"), 1_000).await.is_err());
        assert_eq!(routines.len(), MAX_ROUTINES);

        let mut runs = RoutineRuns::open(dir.path()).await;
        let routine = run_routine("r1");
        for index in 0..MAX_RUNS_PER_ROUTINE + 3 {
            runs.start(&routine, 1_000 + index as i64).await.unwrap();
        }
        assert_eq!(runs.list(Some("r1"), MAX_RUNS_READ).len(), MAX_RUNS_PER_ROUTINE);
        for index in 0..MAX_RUNS + MAX_RUNS_PER_ROUTINE + 1 {
            let other = run_routine(&format!("r{}", index + 2));
            runs.start(&other, 2_000 + index as i64).await.unwrap();
        }
        assert_eq!(runs.len(), MAX_RUNS);
        let listed = runs.list(None, MAX_RUNS);
        assert!(listed.windows(2).all(|pair| pair[0].started_at >= pair[1].started_at));
        assert_eq!(listed.iter().map(|run| &run.id).collect::<HashSet<_>>().len(), listed.len());
        for index in 0..MAX_HIDDEN_SESSIONS + 5 {
            runs.remember(&format!("fake:session-{index}"), index as i64);
        }
        assert_eq!(runs.hidden_len(), MAX_HIDDEN_SESSIONS);
        assert!(listed.iter().all(|run| run.routine_id != "r1"), "older r1 records yield to the newest 200 overall");
        let mut same_routine = RoutineRuns::open(&TestDir::new("same-runs").path()).await;
        for index in 0..MAX_RUNS_PER_ROUTINE + 5 {
            same_routine.start(&routine, 3_000 + index as i64).await.unwrap();
        }
        assert_eq!(same_routine.list(Some("r1"), MAX_RUNS_READ).len(), MAX_RUNS_PER_ROUTINE);

        let owner_dir = TestDir::new("owner-cap");
        let mut owner_store = Heartbeats::open(owner_dir.path());
        for index in 0..MAX_HEARTBEATS_PER_CHAT {
            owner_store.save(("fake", "one", "/project"), &format!("Beat {index}"), "Work", MIN_HEARTBEAT_INTERVAL_MS, None, 1_000).await.unwrap();
        }
        assert!(owner_store.save(("fake", "one", "/project"), "One too many", "Work", MIN_HEARTBEAT_INTERVAL_MS, None, 1_000).await.is_err());
        assert_eq!(owner_store.len(), MAX_HEARTBEATS_PER_CHAT);

        let mut heartbeats = Heartbeats::open(dir.path());
        for index in 0..MAX_HEARTBEATS {
            heartbeats.save(("fake", &format!("chat-{index}"), "/project"), "Beat", "Work", MIN_HEARTBEAT_INTERVAL_MS, None, 1_000).await.unwrap();
        }
        assert!(heartbeats.save(("fake", "another", "/project"), "One too many", "Work", MIN_HEARTBEAT_INTERVAL_MS, None, 1_000).await.is_err());
        assert_eq!(heartbeats.len(), MAX_HEARTBEATS);
    }

    #[tokio::test]
    async fn a_due_claim_is_once_and_next_slot_is_the_retry(){
        let dir=TestDir::new("claim-before-launch");
        let mut store=Routines::open(dir.path());
        let mut input=once(4_000_000_000_000,"claim");
        input.cadence=Cadence::Hourly{minute:59};
        let routine=store.save(input,100).await.unwrap();
        let claimed=store.mark_ran(&routine.id,routine.next_run_at,routine.next_run_at.unwrap()).await.unwrap();
        assert_eq!(claimed.runs,1);
        assert!(claimed.next_run_at.is_some());
        assert!(store.mark_ran(&routine.id,routine.next_run_at,500).await.is_none());
        assert!(store.due(499).is_empty());
        store.mark_outcome(&routine.id,Outcome::Posted,Some("done"),501).await;
        assert_eq!(store.get(&routine.id).unwrap().runs,1);
    }

    #[test]
    fn named_zones_and_calendar_cadences_match_the_reference_clock() {
        let utc=|year,month,day,hour,minute|chrono::DateTime::<chrono::Utc>::from_naive_utc_and_offset(
            chrono::NaiveDate::from_ymd_opt(year,month,day).unwrap().and_hms_opt(hour,minute,0).unwrap(),chrono::Utc,
        ).timestamp_millis();
        assert_eq!(next_run_at(&Cadence::Daily{hour:9,minute:0},utc(2026,1,15,6,0),"Europe/Berlin"),Some(utc(2026,1,15,8,0)));
        assert_eq!(next_run_at(&Cadence::Daily{hour:9,minute:0},utc(2026,7,15,5,30),"Europe/Berlin"),Some(utc(2026,7,15,7,0)));
        assert_eq!(next_run_at(&Cadence::Weekly{weekday:1,hour:9,minute:0},utc(2026,10,12,9,30),"UTC"),Some(utc(2026,10,19,9,0)));
        assert_eq!(next_run_at(&Cadence::Weekdays{hour:9,minute:0},utc(2026,10,10,10,0),"UTC"),Some(utc(2026,10,12,9,0)));
        assert_eq!(next_run_at(&Cadence::Cron{expr:"0 12 1 * 0".into()},utc(2026,10,9,8,7),"UTC"),Some(utc(2026,10,11,12,0)));
        assert_eq!(cadence_problem(&Cadence::Cron{expr:"0 9 30 2 *".into()},utc(2026,10,9,8,7),""),Some("that schedule has no run in the next year".into()));
        assert_eq!(cadence_problem(&Cadence::Cron{expr:"0 9 * * 1-9".into()},utc(2026,10,9,8,7),""),Some("cron field 5 is not one of *, n, a-b, */n, a-b/n, or a comma list".into()));
        assert!(cadence_problem(&Cadence::Daily{hour:9,minute:0},utc(2026,10,9,8,7),"Mars/Olympus").unwrap().contains("not a timezone name"));
        assert_eq!(utc_stamp(4_000_000_000_000),"2096-10-02T07:06:40.000Z");
    }

    #[tokio::test]
    async fn a_heartbeat_claim_is_for_one_exact_slot_and_cancellation_closes_the_schedule() {
        let dir=TestDir::new("heartbeat-slot");
        let mut store=Heartbeats::open(dir.path());
        let beat=store.save(("fake","native","/project"),"Pulse","Go",MIN_HEARTBEAT_INTERVAL_MS,Some(1),0).await.unwrap();
        let claimed=store.mark_ran(&beat.id,beat.next_run_at,beat.next_run_at.unwrap()).await.unwrap();
        assert_eq!(claimed.runs,1);
        assert!(claimed.halted.as_deref().is_some_and(|reason|reason.contains("after 1 run")));
        assert!(store.mark_ran(&beat.id,beat.next_run_at,beat.next_run_at.unwrap()+1000).await.is_none());
        let cancelled=store.save(("fake","native","/project"),"Cancel","Go",MIN_HEARTBEAT_INTERVAL_MS,None,0).await.unwrap();
        assert!(store.cancel(&cancelled.id,"fake","native").await);
        assert!(store.mark_ran(&cancelled.id,cancelled.next_run_at,cancelled.next_run_at.unwrap()).await.is_none());
    }

    #[tokio::test]
    async fn a_claim_still_being_written_never_brings_a_cancelled_schedule_back() {
        let dir=TestDir::new("claim-order");
        let mut beats=Heartbeats::open(dir.path());
        let beat=beats.save(("fake","native","/project"),"Pulse","Go",MIN_HEARTBEAT_INTERVAL_MS,None,0).await.unwrap();
        let (_,write)=beats.claim_ran(&beat.id,beat.next_run_at,beat.next_run_at.unwrap()).await.unwrap();
        let mut routines=Routines::open(dir.path());
        let routine=routines.save(once(10,"Later"),0).await.unwrap();
        let (_,claim)=routines.claim_ran(&routine.id,routine.next_run_at,10).await.unwrap();
        // The person cancels while the claims are on their way to the disk.
        tokio::join!(
            async { assert!(beats.cancel(&beat.id,"fake","native").await); },
            async { assert!(routines.remove(&routine.id).await); },
            async { tokio::task::yield_now().await; write.land().await; claim.land().await; },
        );
        assert!(Heartbeats::open(dir.path()).get(&beat.id).unwrap().cancelled_at.is_some());
        assert!(Routines::open(dir.path()).get(&routine.id).is_none());
    }

    #[tokio::test]
    async fn removal_distinguishes_a_missing_routine() {
        let dir = TestDir::new("remove");
        let mut store = Routines::open(dir.path());
        assert!(!store.remove("missing").await);
        let saved = store.save(once(4_000_000_000_000, "Nightly"), 1_000).await.unwrap();
        assert!(store.remove(&saved.id).await);
        assert!(store.get(&saved.id).is_none());
        assert!(!store.remove(&saved.id).await);
    }

    #[tokio::test]
    async fn cancelling_a_missing_heartbeat_reports_not_found() {
        let dir = TestDir::new("heartbeat-cancel");
        let mut store = Heartbeats::open(dir.path());
        assert!(!store.cancel("missing", "fake", "native").await);
        let saved = store.save(("fake", "native", "/project"), "Beat", "Work", MIN_HEARTBEAT_INTERVAL_MS, None, 1_000).await.unwrap();
        assert!(store.cancel(&saved.id, "fake", "native").await);
        assert!(store.get(&saved.id).and_then(|beat| beat.cancelled_at).is_some());
    }


    #[tokio::test]
    async fn legacy_rows_keep_defaults_fractional_epochs_and_immutable_history_reads() {
        let dir = TestDir::new("legacy");
        std::fs::write(dir.path().join("routines.json"), json!({
            "r1": {
                "id": "r1", "name": "Old", "prompt": "go", "harnessId": "pi", "workspaceId": "w1",
                "cadence": { "kind": "daily", "hour": 9, "minute": 0 }, "enabled": true,
                "nextRunAt": 1000.5, "lastRunAt": null, "hook": { "secret": "kept" }
            }
        }).to_string()).unwrap();
        let saved = Routines::open(dir.path()).get("r1").expect("a routine written before later schema fields");
        assert_eq!(saved.next_run_at, Some(1000));
        assert!(saved.last_run_outcome.is_none());
        assert_eq!(saved.hook.as_ref().and_then(|hook| hook.get("secret")).and_then(Value::as_str), Some("kept"));
        assert!(saved.hook.as_ref().is_some_and(|hook| hook.get("nonsense").is_none()));

        let before = json!({
            "runs": [{
                "id": "run", "routineId": "r1", "name": "Old", "startedAt": 1000.5,
                "endedAt": null, "outcome": "launched", "detail": null, "chatId": "c1", "sessionId": "fake:s1"
            }],
            "hidden": ["fake:old"]
        });
        let file = dir.path().join("routine-runs.json");
        std::fs::write(&file, before.to_string()).unwrap();
        let read = RoutineRuns::read(dir.path());
        assert_eq!(before, serde_json::from_str::<Value>(&std::fs::read_to_string(&file).unwrap()).unwrap());
        let listed = read.list(None, 1);
        let run = listed.first().unwrap();
        assert_eq!(run.started_at, 1000);
        assert_eq!(run.ended_at, None);
        let reopened = RoutineRuns::open(dir.path()).await;
        assert!(!reopened.list(None, 1).is_empty());
        let stored: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(stored["runs"][0]["outcome"], "failed");
        assert_eq!(stored["runs"][0]["id"], "run");
        assert_eq!(stored["hidden"], json!(["fake:s1", "fake:old"]));
    }

    #[test]
    fn cancelled_heartbeats_do_not_reschedule_reopened_records() {
        let dir = TestDir::new("cancel-open");
        let beat = Heartbeat {
            id: "beat".to_string(), name: "Beat".to_string(), prompt: "Work".to_string(),
            interval_ms: MIN_HEARTBEAT_INTERVAL_MS, max_runs: 3, owner_harness_id: "fake".to_string(),
            owner_native_id: "native".to_string(), workspace_path: "/project".to_string(), created_at: 1,
            next_run_at: None, runs: 0, last_run_at: None, last_run_outcome: None,
            last_run_detail: None, halted: None, cancelled_at: Some(1000),
        };
        // Synchronous coverage of persistence uses a short-lived runtime, not the process state folder.
        let runtime = tokio::runtime::Runtime::new().unwrap();
        runtime.block_on(async {
            awui_core::state::write_json(&dir.path().join("heartbeats.json"), &json!({ "heartbeats": { "beat": beat } })).await.unwrap();
        });
        let reopened = Heartbeats::open(dir.path()).get("beat").unwrap();
        assert_eq!(reopened.next_run_at, None);
        assert_eq!(reopened.cancelled_at, Some(1000));
        assert_eq!(reopened.owner_native_id, "native");
    }
    #[tokio::test]
    async fn a_truncated_routines_file_reads_as_an_empty_list() {
        let dir = TestDir::new("corrupt");
        std::fs::write(dir.path().join("routines.json"), b"{\"a\": {").unwrap();
        let store = Routines::open(dir.path());
        assert!(store.all().is_empty());
        assert_eq!(store.len(), 0);
    }
}

// ---- schedule ---------------------------------------------------------------------------

/// Why a cron expression cannot run, or None. Five fields (`*`, `n`, `a-b`, `*/n`, `a-b/n`,
/// comma lists), as the shared schedule states them.
fn cron_problem(expr: &str) -> Option<String> {
    let fields: Vec<&str> = expr.split_whitespace().collect();
    if fields.len() != 5 {
        return Some("a cron expression has five fields: minute hour day-of-month month day-of-week".to_string());
    }
    let bounds = [(0, 59), (0, 23), (1, 31), (1, 12), (0, 6)];
    for (index, field) in fields.iter().enumerate() {
        if cron_field(field, bounds[index].0, bounds[index].1).is_none() {
            return Some(format!("cron field {} is not one of *, n, a-b, */n, a-b/n, or a comma list", index + 1));
        }
    }
    None
}

/// One cron field as the set of values it allows.
fn cron_field(field: &str, min: i64, max: i64) -> Option<Vec<bool>> {
    let mut allowed = vec![false; (max + 1) as usize];
    for part in field.split(',') {
        let (range, step) = match part.split_once('/') {
            Some((range, step)) => (range, Some(step.parse::<i64>().ok().filter(|s| *s > 0)?)),
            None => (part, None),
        };
        let (from, to) = if range == "*" {
            (min, max)
        } else if let Some((from, to)) = range.split_once('-') {
            (from.parse::<i64>().ok()?, to.parse::<i64>().ok()?)
        } else {
            let value = range.parse::<i64>().ok()?;
            (value, value)
        };
        if from < min || to > max || from > to {
            return None;
        }
        let step = step.unwrap_or(1);
        let mut value = from;
        while value <= to {
            allowed[value as usize] = true;
            value += step;
        }
    }
    allowed.iter().any(|set| *set).then_some(allowed)
}

/// Whether this wall-clock minute matches a parsed expression; when both day fields are
/// restricted, either matching runs (Vixie cron's rule).
fn cron_matches(tm: &chrono::DateTime<chrono::Utc>, fields: &[Vec<bool>]) -> bool {
    use chrono::{Datelike,Timelike};
    if !fields[0][tm.minute() as usize] || !fields[1][tm.hour() as usize] || !fields[3][tm.month() as usize] {
        return false;
    }
    let dom = fields[2][tm.day() as usize];
    let dow = fields[4][tm.weekday().num_days_from_sunday() as usize];
    let dom_any = fields[2].iter().skip(1).all(|set| *set);
    let dow_any = fields[4].iter().all(|set| *set);
    if dom_any && dow_any {
        return true;
    }
    if dom_any {
        return dow;
    }
    if dow_any {
        return dom;
    }
    dom || dow
}

/// The next epoch this cadence runs at, strictly after `now`.
///
/// Calendar arithmetic happens on a timezone's wall reading. Converting it back
/// through the local offset on the wall, then at that instant, mirrors the
/// reference's DST-fold/gap behavior. Empty timezone names use the host's clock.
pub fn next_run_at(cadence: &Cadence, now: i64, timezone: &str) -> Option<i64> {
    if let Cadence::Once { at }=cadence {
        return (*at>now).then_some(*at);
    }
    let zone = if timezone.is_empty() { None } else { Some(timezone.parse::<chrono_tz::Tz>().ok()?) };
    let mut cursor=now;
    for _ in 0..4 {
        let wall=wall_now(cursor,zone)?;
        let at=wall_epoch(wall_next(cadence,wall)?,zone)?;
        if at>cursor {return Some(at)}
        cursor=at.checked_add(60_000)?;
    }
    None
}

/// Milliseconds are relevant only for comparing strictly after the tick.
fn wall_now(now:i64,zone:Option<chrono_tz::Tz>)->Option<i64>{
    use chrono::{TimeZone,Timelike};
    let instant=chrono::DateTime::<chrono::Utc>::from_timestamp(now.div_euclid(1000),0)?;
    let local=match zone {Some(zone)=>instant.with_timezone(&zone).naive_local(),None=>chrono::Local.from_utc_datetime(&instant.naive_utc()).naive_local()};
    let minute=local.checked_sub_signed(chrono::TimeDelta::try_seconds(i64::from(local.second())).unwrap())?;
    Some(minute.and_utc().timestamp().checked_mul(1000)?)
}
fn wall_epoch(wall:i64,zone:Option<chrono_tz::Tz>)->Option<i64>{
    // Read the wall as UTC twice, just like wallToEpoch. This also carries the
    // reference's gap choice and handles folds without using an arbitrary offset.
    let offset=|at:i64|wall_now(at,zone).and_then(|local|local.checked_sub(at));
    let guess=wall.checked_sub(offset(wall)?)?;
    wall.checked_sub(offset(guess)?)
}

fn wall_next(cadence:&Cadence,wall:i64)->Option<i64>{
    use chrono::Datelike;
    match cadence {
        Cadence::Once{at}=>Some(*at),
        Cadence::Hourly{minute}=>{
            let same=(wall.div_euclid(3_600_000)*3_600_000).checked_add(minute.checked_mul(60_000)?)?;
            if same>wall{Some(same)}else{same.checked_add(3_600_000)}
        }
        Cadence::Daily{hour,minute}|Cadence::Weekdays{hour,minute}|Cadence::Weekly{hour,minute,..}=>{
            let next_time=(hour.checked_mul(60)?.checked_add(*minute)?).checked_mul(60_000)?;
            let midnight=wall-wall.rem_euclid(86_400_000);
            for offset in 0i64..=8 {
                let day=midnight.checked_add(offset.checked_mul(86_400_000)?)?;
                let date=chrono::DateTime::<chrono::Utc>::from_timestamp(day.div_euclid(1000),0)?;
                if cadence.valid_weekday(date.weekday().num_days_from_sunday() as i64) && day.checked_add(next_time)?>wall {
                    return Some(day.checked_add(next_time)?)
                }
            }
            None
        }
        Cadence::Cron{expr}=>{
            let bounds=[(0,59),(0,23),(1,31),(1,12),(0,6)];
            let fields:Vec<Vec<bool>>=expr.split_whitespace().enumerate().map(|(index,part)|cron_field(part,bounds[index].0,bounds[index].1)).collect::<Option<_>>()?;
            if fields.len()!=5{return None}
            let mut candidate=wall.div_euclid(60_000).checked_add(1)?.checked_mul(60_000)?;
            let horizon=candidate.checked_add(366*86_400_000)?;
            while candidate<=horizon {
                let clock=chrono::DateTime::<chrono::Utc>::from_timestamp(candidate.div_euclid(1000),0)?;
                if cron_matches(&clock,&fields){return Some(candidate)}
                // Skip disallowed months, then disallowed days, and hours that cannot match.
                if !fields[3][(clock.month0()+1)as usize] {
                    candidate=chrono::NaiveDate::from_ymd_opt(clock.year(),clock.month(),1)?.checked_add_months(chrono::Months::new(1))?.and_hms_opt(0,0,0)?.and_utc().timestamp().checked_mul(1000)?;
                }else{
                    candidate=candidate.checked_add(60_000)?;
                }
            }
            None
        }
    }
}

trait CadenceWeekday {
    fn valid_weekday(&self,weekday:i64)->bool;
}
impl CadenceWeekday for Cadence {
    fn valid_weekday(&self,weekday:i64)->bool{
        match self {Cadence::Weekdays{..}=> (1..=5).contains(&weekday),Cadence::Weekly{weekday:wanted,..}=>weekday==*wanted,_=>true}
    }
}

/// The instance-stop message spells the exact UTC expiry, not the current date.
fn utc_stamp(at:i64)->String{
    chrono::DateTime::<chrono::Utc>::from_timestamp_millis(at).map(|instant|instant.format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string()).unwrap_or_default()
}

/// The cadence's problem in words, or None: a shape and a next run that exist.
pub fn cadence_problem(cadence: &Cadence, now: i64, timezone: &str) -> Option<String> {
    if !timezone.is_empty()&&timezone.parse::<chrono_tz::Tz>().is_err() {
        return Some(format!("\"{timezone}\" is not a timezone name this machine knows (try Europe/Berlin)"));
    }
    if !cadence.valid() {
        return Some("that schedule's values are outside their ranges".to_string());
    }
    if let Cadence::Cron { expr } = cadence
        && let Some(problem) = cron_problem(expr)
    {
        return Some(problem);
    }
    if matches!(cadence, Cadence::Once { .. }) {
        return (next_run_at(cadence,now,timezone).is_none()).then(||"a one-time run has to be in the future".to_string());
    }
    (next_run_at(cadence,now,timezone).is_none()).then(||"that schedule has no run in the next year".to_string())
}

// ---- running ----------------------------------------------------------------------------

fn epoch_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// `PUT /api/routines`: one routine saved through the dialog's own checks.
async fn save_routine(State(state): State<AppState>, req: Request<axum::body::Body>) -> Response {
    if let Some(refusal) = crate::app::require_grant(&state, crate::app::trusted_of(&req).as_ref(), "routines.manage") {
        return refusal;
    }
    let value = match read_body(req, 256 * 1024).await {
        Ok(value) => value,
        Err(response) => return response,
    };
    let input: RoutineInput = match serde_json::from_value(value) {
        Ok(input) => input,
        Err(error) => return crate::app::error_response(StatusCode::BAD_REQUEST, "invalid_request", &error.to_string(), None),
    };
    if input.name.trim().is_empty() || input.name.chars().count() > 80 {
        return crate::app::error_response(StatusCode::BAD_REQUEST, "invalid_request", "name: must be 1-80 characters", None);
    }
    if input.prompt.trim().is_empty() {
        return crate::app::error_response(StatusCode::BAD_REQUEST, "invalid_request", "prompt: must not be empty", None);
    }
    if input.timezone.chars().count() > 64 {
        return crate::app::error_response(StatusCode::BAD_REQUEST, "bad_cadence", "a timezone name is at most 64 characters", None);
    }
    let now = epoch_ms();
    if let Some(problem) = cadence_problem(&input.cadence, now, &input.timezone) {
        return crate::app::error_response(StatusCode::BAD_REQUEST, "bad_cadence", &problem, None);
    }
    if input.until.is_some_and(|until| until <= now) {
        return crate::app::error_response(StatusCode::BAD_REQUEST, "bad_expiry", "The expiry has already passed", None);
    }
    if input.bot_id.is_some() && input.room_id.is_some() {
        return crate::app::error_response(StatusCode::BAD_REQUEST,"bot_and_room","Choose either a bot or a room, not both",None);
    }
    if let Some(bot_id)=&input.bot_id {
        let Some(bot)=state.boards().bot(bot_id) else {return crate::app::error_response(StatusCode::NOT_FOUND,"no_bot","No such bot profile",None)};
        if bot.harness_id!=input.harness_id {
            return crate::app::error_response(StatusCode::BAD_REQUEST,"bot_harness_mismatch",&format!("\"{}\" runs on {}; the routine names {}",bot.name,bot.harness_id,input.harness_id),None);
        }
    }
    if input.room_id.as_ref().is_some_and(|room|state.boards().room(room).is_none()) {
        return crate::app::error_response(StatusCode::NOT_FOUND,"no_room","No such room",None);
    }
    if state.workspaces().get(&input.workspace_id).await.is_err() {
        return crate::app::error_response(StatusCode::NOT_FOUND, "unknown_workspace", "Open the workspace again", None);
    }
    if state.adapter_for(&input.harness_id).is_none() {
        return crate::app::error_response(StatusCode::NOT_FOUND, "unknown_harness", "No such harness", None);
    }
    let mut routines = state.routines().lock().await;
    match routines.save(input, now).await {
        Ok(routine) => Json(routine).into_response(),
        Err(message) if message.starts_with("At most ") => crate::app::error_response(StatusCode::CONFLICT, "too_many_routines", &message, None),
        Err(message) => crate::app::error_response(StatusCode::BAD_REQUEST, "bad_routine", &message, None),
    }
}

async fn read_body(req: Request<axum::body::Body>, limit: usize) -> Result<Value, Response> {
    let bytes = axum::body::to_bytes(req.into_body(), limit)
        .await
        .map_err(|_| crate::app::error_response(StatusCode::PAYLOAD_TOO_LARGE, "too_large", "The request body is too large", None))?;
    serde_json::from_slice(&bytes)
        .map_err(|_| crate::app::error_response(StatusCode::BAD_REQUEST, "invalid_request", "Expected a JSON body", None))
}

/// One target runtime for the direct run button and an external webhook.
/// A room routine returns its room; ordinary routines return their hidden chat.
async fn launch_routine(state: &AppState, routine: &Routine, prompt: &str) -> Result<crate::runtime_runs::LaunchResult, Response> {
    crate::runtime_runs::run_now(state, routine, prompt).await
}

/// `POST /api/routines/:id/run`: the same run the next slot would make, outside its cadence.
async fn run_routine(State(state): State<AppState>, AxumPath(id): AxumPath<String>, req: Request<axum::body::Body>) -> Response {
    if let Some(refusal) = crate::app::require_grant(&state, crate::app::trusted_of(&req).as_ref(), "routines.manage") {
        return refusal;
    }
    let Some(routine) = state.routines().lock().await.get(&id) else {
        return crate::app::error_response(StatusCode::NOT_FOUND, "no_routine", "No such routine", None);
    };
    match launch_routine(&state, &routine, &routine.prompt).await {
        Ok(launched) => {
            (StatusCode::ACCEPTED,Json(json!({
                "runId":launched.run_id,
                "chatId":launched.chat_id,
                "roomId":launched.room_id,
            })) ).into_response()
        },
        Err(response) => response,
    }
}

/// Deliveries already seen, per routine: one key, one run (the reference's HookGate).
fn seen_deliveries() -> &'static std::sync::Mutex<std::collections::HashMap<String, std::collections::VecDeque<String>>> {
    static SEEN: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<String, std::collections::VecDeque<String>>>> = std::sync::OnceLock::new();
    SEEN.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}

fn first_delivery(routine_id: &str, key: &str) -> bool {
    let Ok(mut seen) = seen_deliveries().lock() else { return true };
    let list = seen.entry(routine_id.to_string()).or_default();
    if list.iter().any(|seen| seen == key) {
        return false;
    }
    list.push_back(key.to_string());
    while list.len() > 200 {
        list.pop_front();
    }
    true
}

fn dotted<'a>(body: &'a Value, path: &str) -> Option<&'a Value> {
    let mut value = body;
    for part in path.split('.').filter(|part| !part.is_empty()) {
        value = value.get(part)?;
    }
    Some(value)
}

fn signature_hex(secret: &str, body: &[u8]) -> String {
    use hmac::{KeyInit, Mac};
    let mut mac = hmac::Hmac::<sha2::Sha256>::new_from_slice(secret.as_bytes()).expect("HMAC takes any key length");
    mac.update(body);
    mac.finalize().into_bytes().iter().map(|byte| format!("{byte:02x}")).collect()
}

/// `POST /api/hooks/:id`: a signed delivery runs the routine whose hook it matches.
async fn routine_hook(State(state): State<AppState>, AxumPath(id): AxumPath<String>, req: Request<axum::body::Body>) -> Response {
    let headers = req.headers().clone();
    let bytes = match axum::body::to_bytes(req.into_body(), 64 * 1024).await {
        Ok(bytes) => bytes,
        Err(_) => return crate::app::error_response(StatusCode::PAYLOAD_TOO_LARGE, "too_large", "The delivery is too large", None),
    };
    let Some(routine) = state.routines().lock().await.get(&id) else {
        return crate::app::error_response(StatusCode::NOT_FOUND, "no_hook", "No such webhook", None);
    };
    let Some(hook) = routine.hook.as_ref().and_then(Value::as_object) else {
        return crate::app::error_response(StatusCode::NOT_FOUND, "no_hook", "No such webhook", None);
    };
    let hook_text = |key: &str| hook.get(key).and_then(Value::as_str).unwrap_or("");
    let secret = hook_text("secret");
    let signature = headers
        .get("x-awui-signature")
        .or_else(|| headers.get("x-github-signature"))
        .and_then(|value| value.to_str().ok())
        .map(|value| value.strip_prefix("sha256=").unwrap_or(value));
    if signature != Some(signature_hex(secret, &bytes).as_str()) {
        return crate::app::error_response(StatusCode::UNAUTHORIZED, "bad_signature", "The signature does not match this body and secret", None);
    }
    let body: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    let header = |name: &str| headers.get(name).and_then(|value| value.to_str().ok()).map(str::to_string);
    let wanted_header = hook_text("header");
    if !wanted_header.is_empty() && header(wanted_header).as_deref() != Some(hook_text("headerValue")) {
        return StatusCode::NO_CONTENT.into_response();
    }
    let path = hook_text("path");
    if !path.is_empty() && dotted(&body, path).map(Value::to_string).as_deref().map(|text| text.trim_matches('"')) != Some(hook_text("pathValue")) {
        return StatusCode::NO_CONTENT.into_response();
    }
    let delivery = header("x-github-delivery")
        .filter(|value| !value.is_empty())
        .or_else(|| dotted(&body, hook_text("dedupePath")).map(|value| value.to_string().trim_matches('"').to_string()))
        .unwrap_or_else(|| format!("{}-{}", epoch_ms(), rand::random::<u32>()));
    if !first_delivery(&routine.id, &delivery) {
        return Json(json!({ "ok": true, "duplicate": true })).into_response();
    }
    let prompt = routine.prompt.replace("{{webhook}}", &serde_json::to_string(&body).unwrap_or_default());
    match launch_routine(&state, &routine, &prompt).await {
        Ok(launched) => (StatusCode::ACCEPTED, Json(json!({ "ok": true, "chatId": launched.chat_id, "runId": launched.run_id, "roomId":launched.room_id }))).into_response(),
        Err(response) => response,
    }
}
