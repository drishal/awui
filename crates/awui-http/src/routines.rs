//! Saved routines, their bounded run history, and agent heartbeats (`src/server/routines.ts`,
//! `routine-runs.ts`, and `heartbeats.ts`). These six HTTP routes read the same three state-folder
//! JSON files as the TypeScript server; mutations go through the shared temp-file-and-rename writer.
//!
//! The timer and runner are not ported. A known routine therefore answers `routine_no_runner`
//! with 501 rather than opening a chat or recording a fictitious run. `PUT /api/routines`, the
//! scheduling tool, timezone/cron calculation, and live run production belong to their later
//! workstreams. The internal routine store accepts a future one-time cadence; it deliberately
//! rejects other new schedules instead of silently computing the wrong local or zoned time.
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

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
const MAX_HIDDEN_SESSIONS: usize = 500;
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
        Self { records, file: state_dir.join("routines.json") }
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
        if routine.max_runs.is_some_and(|cap| routine.runs >= cap) {
            routine.next_run_at = None;
            routine.halted = Some(format!("stopped after {} run{} (its maxRuns)", routine.runs, if routine.runs == 1 { "" } else { "s" }));
        } else if let Cadence::Once { at } = routine.cadence {
            if at <= now {
                return Err("a one-time run has to be in the future".to_string());
            }
            if let Some(hook) = &mut routine.hook
                && hook.get("secret").and_then(Value::as_str) == Some("")
            {
                let bytes: [u8; 24] = rand::random();
                hook["secret"] = json!(bytes.iter().map(|byte| format!("{byte:02x}")).collect::<String>());
            }
            routine.next_run_at = Some(at);
            routine.halted = if routine.until.is_some_and(|until| at > until) {
                return Err("that schedule has no run before its expiry".to_string());
            } else {
                None
            };
        } else {
            return Err("Timezone and repeating-cadence calculation is not ported yet".to_string());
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
        awui_core::state::write_json(&self.file, &self.stored()).await.map_err(|error| error.to_string())?;
        Ok(routine)
    }

    /// Remove a known record. A persistence failure follows the reference's swallowed write error.
    pub async fn remove(&mut self, id: &str) -> bool {
        let Some(index) = self.records.iter().position(|record| record.id == id) else {
            return false;
        };
        self.records.remove(index);
        let _ = awui_core::state::write_json(&self.file, &self.stored()).await;
        true
    }

    fn stored(&self) -> Value {
        let records: Map<String, Value> = self.records.iter().map(|record| (record.id.clone(), json!(record))).collect();
        Value::Object(records)
    }
}

/// One run in routine-runs.json. `chatId` remains persisted even though the read route may hide it.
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
    pub fn read(state_dir: &Path) -> Self {
        Self::load(state_dir, false)
    }

    pub async fn open(state_dir: &Path) -> Self {
        let store = Self::load(state_dir, true);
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

    /// Record an actual external runner's start. The unported run route never calls this.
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

    async fn persist(&self) -> std::io::Result<()> {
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
        Self { records, file: state_dir.join("heartbeats.json") }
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
        awui_core::state::write_json(&self.file, &self.stored()).await.map_err(|error| error.to_string())?;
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
        let _ = awui_core::state::write_json(&self.file, &self.stored()).await;
        true
    }

    fn stored(&self) -> Value {
        let heartbeats: Map<String, Value> = self.records.iter().map(|beat| (beat.id.clone(), json!(beat))).collect();
        json!({ "heartbeats": heartbeats })
    }
}

/// Every route this module owns; PUT, hooks, and the timer's runner remain outside this slice.
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/routines", get(list_routines))
        .route("/api/routines/runs", get(list_runs))
        .route("/api/routines/{id}/run", post(run_routine))
        .route("/api/routines/{id}", delete(remove_routine))
        .route("/api/heartbeats", get(list_heartbeats))
        .route("/api/heartbeats/{id}", delete(cancel_heartbeat))
}

/// `GET /api/routines`: every saved routine, soonest first.
async fn list_routines(State(state): State<AppState>, req: Request<axum::body::Body>) -> Response {
    if let Some(refusal) = crate::app::require_grant(&state, crate::app::trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    Json(json!({ "routines": Routines::open(&state.config().state_dir).all() })).into_response()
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
    let runs = RoutineRuns::read(&state.config().state_dir);
    let runs: Vec<RoutineRun> = runs
        .list(routine_id, limit)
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

/// `POST /api/routines/:id/run`: an unknown id is a 404; no run is faked for a known one.
async fn run_routine(State(state): State<AppState>, AxumPath(id): AxumPath<String>, req: Request<axum::body::Body>) -> Response {
    if let Some(refusal) = crate::app::require_grant(&state, crate::app::trusted_of(&req).as_ref(), "routines.manage") {
        return refusal;
    }
    if Routines::open(&state.config().state_dir).get(&id).is_none() {
        return crate::app::error_response(StatusCode::NOT_FOUND, "no_routine", "No such routine", None);
    }
    crate::app::error_response(
        StatusCode::NOT_IMPLEMENTED,
        "routine_no_runner",
        "The timer that runs routines is not ported to the Rust server yet; no run was started",
        None,
    )
}

/// `DELETE /api/routines/:id`: remove its records but retain its hidden-session ownership.
async fn remove_routine(State(state): State<AppState>, AxumPath(id): AxumPath<String>, req: Request<axum::body::Body>) -> Response {
    if let Some(refusal) = crate::app::require_grant(&state, crate::app::trusted_of(&req).as_ref(), "routines.manage") {
        return refusal;
    }
    if !Routines::open(&state.config().state_dir).remove(&id).await {
        return crate::app::error_response(StatusCode::NOT_FOUND, "no_routine", "No such routine", None);
    }
    RoutineRuns::open(&state.config().state_dir).await.forget(&id).await;
    Json(json!({ "ok": true })).into_response()
}

/// `GET /api/heartbeats`: the public view, without the workspace or separate owner fields.
async fn list_heartbeats(State(state): State<AppState>, req: Request<axum::body::Body>) -> Response {
    if let Some(refusal) = crate::app::require_grant(&state, crate::app::trusted_of(&req).as_ref(), "routines.manage") {
        return refusal;
    }
    let heartbeats: Vec<Value> = Heartbeats::open(&state.config().state_dir).all().iter().map(heartbeat_view).collect();
    Json(json!({ "heartbeats": heartbeats })).into_response()
}

/// `DELETE /api/heartbeats/:id`: cancel as the stored owner, never trusting caller ownership input.
async fn cancel_heartbeat(State(state): State<AppState>, AxumPath(id): AxumPath<String>, req: Request<axum::body::Body>) -> Response {
    if let Some(refusal) = crate::app::require_grant(&state, crate::app::trusted_of(&req).as_ref(), "routines.manage") {
        return refusal;
    }
    let mut heartbeats = Heartbeats::open(&state.config().state_dir);
    let Some(beat) = heartbeats.get(&id) else {
        return crate::app::error_response(StatusCode::NOT_FOUND, "no_heartbeat", "No such heartbeat", None);
    };
    let _ = heartbeats.cancel(&id, &beat.owner_harness_id, &beat.owner_native_id).await;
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
