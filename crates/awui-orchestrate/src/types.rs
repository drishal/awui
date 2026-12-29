//! The durable and wire-visible delegation records, from the TypeScript orchestrator.
//! JSON uses the existing camelCase contract. Missing optional fields mean the same
//! as `null` at this boundary; explicit null companions are retained on output where
//! the existing task schema requires them. New report constants describe the revised
//! result-preview contract, not the older 4 000-character truncation.

use std::{fmt, str::FromStr};

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

pub const MAX_TASK_AGE_MS: i64 = 7 * 24 * 60 * 60_000;
pub const MAX_TASKS: usize = 200;
/// The preview bound; the stored final text remains larger in the lifecycle port.
pub const MAX_RESULT_CHARS: usize = 12_000;
pub const MAX_STORED_RESULT_CHARS: usize = 20_000;
pub const MAX_TITLE_CHARS: usize = 120;
pub const MAX_ACTIVITY_CHARS: usize = 300;
pub const MAX_ERROR_CHARS: usize = 500;
pub const TASK_SCHEMA_VERSION: u32 = 1;

macro_rules! identifier {
    ($name:ident, $what:literal, $max:expr) => {
        /// An opaque, bounded identifier rather than a string with an implicit grammar.
        #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
        #[serde(transparent)]
        pub struct $name(String);

        impl $name {
            pub fn parse(value: impl Into<String>) -> Result<Self, IdentifierError> {
                let value = value.into();
                if value.is_empty() || value.len() > $max {
                    return Err(IdentifierError(format!(concat!($what, " must be 1-", $max, " bytes"))));
                }
                Ok(Self(value))
            }

            pub fn as_str(&self) -> &str { &self.0 }
        }

        impl FromStr for $name {
            type Err = IdentifierError;
            fn from_str(value: &str) -> Result<Self, Self::Err> { Self::parse(value) }
        }
        impl TryFrom<String> for $name {
            type Error = IdentifierError;
            fn try_from(value: String) -> Result<Self, Self::Error> { Self::parse(value) }
        }
        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { f.write_str(&self.0) }
        }
        impl AsRef<str> for $name {
            fn as_ref(&self) -> &str { self.as_str() }
        }
        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                Self::parse(String::deserialize(deserializer)?).map_err(serde::de::Error::custom)
            }
        }
    };
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct IdentifierError(pub String);

identifier!(TaskId, "task id", 16);
identifier!(ChatId, "chat id", 128);
identifier!(HarnessId, "harness id", 64);
identifier!(RoleId, "role id", 64);
identifier!(SessionId, "session id", 512);
identifier!(RequestId, "request id", 128);

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskState {
    #[default]
    Working,
    WaitingForUser,
    WaitingForChildren,
    ResultAvailable,
}
impl TaskState {
    pub fn is_live(self) -> bool { self != Self::ResultAvailable }
}
impl fmt::Display for TaskState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Working => "working",
            Self::WaitingForUser => "waiting_for_user",
            Self::WaitingForChildren => "waiting_for_children",
            Self::ResultAvailable => "result_available",
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskOutcome { Done, Failed, Cancelled, Interrupted }
impl fmt::Display for TaskOutcome {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self { Self::Done => "done", Self::Failed => "failed", Self::Cancelled => "cancelled", Self::Interrupted => "interrupted" })
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Access { #[default] ReadOnly, Write }
impl fmt::Display for Access {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { f.write_str(match self { Self::ReadOnly => "read-only", Self::Write => "write" }) }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Isolation { #[default] None, Worktree }

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Notify { #[default] Wake, None }

/// The managed checkout that isolates a child's writes from its caller's.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorktreeIsolation {
    pub worktree_id: String,
    pub branch: String,
    pub fork: String,
}

/// The assignment and observations of a delegated task's write guard.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TaskScope {
    pub globs: Vec<String>,
    pub scratch_dir: Option<String>,
    pub attempted: u64,
    pub blocked: u64,
    pub landed: u64,
    pub recent: Vec<String>,
}

/// A thorough final response is retained separately from any preview the caller sees.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TaskResult {
    pub final_text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_chars: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub omitted_chars: Option<usize>,
    pub error: Option<String>,
    pub usage: Option<Value>,
}

/// A bounded presentation of a stored response; no stored text is lost here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReportPreview {
    pub task_id: TaskId,
    pub text: String,
    pub total_chars: usize,
    pub next_offset: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub omitted_chars: Option<usize>,
}
impl ReportPreview {
    pub fn is_cut(&self) -> bool { self.next_offset.is_some() }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskWake {
    pub pending_since: Option<i64>,
    pub delivered_at: Option<i64>,
    pub attempts: u32,
    pub skipped: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskComputer {
    pub id: String,
    pub name: String,
    pub folder: Option<String>,
    pub remote_task: Option<String>,
    /// Authenticated inbound caller for a target-side root. Ordinary routing records have no owner.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link_origin: Option<String>,
}
impl TaskComputer {
    pub fn owns_link_origin(&self, origin: &str) -> bool { self.link_origin.as_deref() == Some(origin) }
}

/// What an ordinary client sees. Server-only session and ownership fields stay in `StoredTask`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DelegatedTaskView {
    pub id: TaskId,
    pub parent_chat_id: ChatId,
    pub child_chat_id: Option<ChatId>,
    pub title: String,
    pub harness_id: HarnessId,
    pub model: Option<String>,
    pub role: String,
    pub profile: Option<String>,
    pub depth: u32,
    pub state: TaskState,
    pub outcome: Option<TaskOutcome>,
    pub created_at: i64,
    pub ended_at: Option<i64>,
    pub activity: Option<String>,
    pub result: Option<TaskResult>,
    pub asking: Option<String>,
    pub scope: Option<TaskScope>,
    pub reviewable: bool,
    pub host: Option<String>,
    pub access: Option<Access>,
    pub role_id: Option<RoleId>,
}

/// The state folder's bounded record; the harness session remains the transcript authority.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredTask {
    pub id: TaskId,
    pub parent_chat_id: ChatId,
    pub child_chat_id: Option<ChatId>,
    pub title: String,
    pub harness_id: HarnessId,
    pub model: Option<String>,
    pub role: String,
    pub profile: Option<String>,
    pub depth: u32,
    pub state: TaskState,
    pub outcome: Option<TaskOutcome>,
    pub created_at: i64,
    pub ended_at: Option<i64>,
    pub activity: Option<String>,
    pub result: Option<TaskResult>,
    pub asking: Option<String>,
    pub workspace_path: String,
    pub parent_title: Option<String>,
    pub parent_session_id: Option<SessionId>,
    pub child_session_id: Option<SessionId>,
    pub generation: u32,
    pub cancel_requested_at: Option<i64>,
    #[serde(default)]
    pub completion_group: Option<String>,
    pub notify: Notify,
    pub client_request_id: Option<RequestId>,
    pub wake: TaskWake,
    #[serde(default)]
    pub isolation: Option<WorktreeIsolation>,
    #[serde(default)]
    pub scope: Option<TaskScope>,
    #[serde(default)]
    pub computer: Option<TaskComputer>,
    #[serde(default)]
    pub bot: Option<String>,
    #[serde(default)]
    pub access: Option<Access>,
    #[serde(default)]
    pub role_id: Option<RoleId>,
    /// The task this one took over from (`delegate_task`'s `replaces`): work is handed over once, never in a circle.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replaces: Option<TaskId>,
}
impl StoredTask {
    /// Derive the browser's ownership-neutral projection instead of serializing session pointers.
    pub fn view(&self) -> DelegatedTaskView {
        DelegatedTaskView {
            id: self.id.clone(), parent_chat_id: self.parent_chat_id.clone(), child_chat_id: self.child_chat_id.clone(), title: self.title.clone(),
            harness_id: self.harness_id.clone(), model: self.model.clone(), role: self.role.clone(), profile: self.profile.clone(), depth: self.depth,
            state: self.state, outcome: self.outcome, created_at: self.created_at, ended_at: self.ended_at, activity: self.activity.clone(),
            result: self.result.clone(), asking: self.asking.clone(), scope: self.scope.clone(), reviewable: self.isolation.is_some(),
            host: self.computer.as_ref().map(|computer| computer.name.clone()), access: self.access, role_id: self.role_id.clone(),
        }
    }
}

/// Newest first; live records are never evicted, however many there are.
pub fn prune_tasks(tasks: &mut Vec<StoredTask>, now: i64) {
    tasks.retain(|task| task.state.is_live() || task.ended_at.unwrap_or(task.created_at) >= now - MAX_TASK_AGE_MS);
    tasks.sort_by_key(|task| std::cmp::Reverse(task.created_at));
    while tasks.len() > MAX_TASKS {
        let Some(victim) = tasks.iter().rposition(|task| !task.state.is_live()) else { break };
        tasks.remove(victim);
    }
}

pub fn first_line(text: &str, limit: usize) -> Option<String> {
    let line = text.lines().map(str::trim).find(|line| !line.is_empty())?;
    if line.chars().count() <= limit { return Some(line.to_string()); }
    Some(format!("{}…", line.chars().take(limit.saturating_sub(1)).collect::<String>()))
}

/// The short clock used by task rows and wake envelopes.
pub fn format_elapsed(ms: i64) -> String {
    // Milliseconds are integral, so this is exactly Math.round(ms / 1000) for nonnegative input.
    let seconds = (ms.max(0) + 500) / 1000;
    if seconds < 60 { return format!("{seconds}s"); }
    let minutes = seconds / 60;
    if minutes < 60 { return format!("{minutes}m{:02}s", seconds % 60); }
    format!("{}h{:02}m", minutes / 60, minutes % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stored_json() -> Value {
        serde_json::json!({
            "id": "cdefghjk", "parentChatId": "parent", "childChatId": null, "title": "Recover the parser fixtures",
            "harnessId": "fake", "model": null, "role": "", "profile": null, "depth": 1,
            "state": "working", "outcome": null, "createdAt": 1765123456789_i64, "endedAt": null,
            "activity": null, "result": { "finalText": "First finding\nSecond finding", "error": null, "usage": null }, "asking": null,
            "workspacePath": "/work/project", "parentTitle": "Parent", "parentSessionId": "fake:parent-session",
            "childSessionId": "fake:gone-session", "generation": 0, "cancelRequestedAt": null, "notify": "wake",
            "clientRequestId": null, "wake": { "pendingSince": null, "deliveredAt": null, "attempts": 0, "skipped": null }
        })
    }

    #[test]
    fn task_json_matches_the_typescript_fixture_and_adds_explicit_defaults() {
        let fixture = stored_json();
        let task: StoredTask = serde_json::from_value(fixture.clone()).expect("existing task fixture");
        assert!(task.isolation.is_none());
        assert!(task.computer.is_none());
        let encoded = serde_json::to_value(&task).expect("wire JSON");
        for key in ["isolation", "scope", "computer", "bot", "access", "roleId"] {
            assert_eq!(encoded.get(key), Some(&Value::Null), "{key}");
        }
        for (key, value) in fixture.as_object().expect("fixture object") { assert_eq!(encoded.get(key), Some(value), "{key}"); }
        let decoded: StoredTask = serde_json::from_value(encoded).expect("stored task round-trip");
        assert_eq!(decoded, task);
        assert!(!decoded.view().reviewable);
    }

    #[test]
    fn a_malformed_id_does_not_become_a_stored_task() {
        let mut fixture = stored_json();
        fixture["id"] = Value::String(String::new());
        assert!(serde_json::from_value::<StoredTask>(fixture).is_err());
    }

    #[test]
    fn report_storage_outlives_the_preview_and_a_cut_preview_is_marked_for_paging() {
        assert_eq!(MAX_STORED_RESULT_CHARS, 20_000);
        assert_eq!(MAX_RESULT_CHARS, 12_000);
        let preview = ReportPreview { task_id: TaskId::parse("abcdefgh").expect("id"), text: "Answer prefix".into(), total_chars: MAX_STORED_RESULT_CHARS, next_offset: Some(MAX_RESULT_CHARS), omitted_chars: None };
        let json = serde_json::to_value(preview).expect("preview wire");
        assert_eq!(json["nextOffset"], 12_000);
        assert_eq!(json["totalChars"], 20_000);
    }

    #[test]
    fn pruning_keeps_live_tasks_and_newest_recent_tasks() {
        let fixture = stored_json();
        let task: StoredTask = serde_json::from_value(fixture).expect("task");
        let now = 7 * 24 * 60 * 60_000 + 10_000_i64;
        let mut tasks = (0..3).map(|index| StoredTask { id: TaskId::parse(format!("abcdefg{index}")).expect("id"), created_at: now - index * 10, ..task.clone() }).collect::<Vec<_>>();
        tasks.push(StoredTask { id: TaskId::parse("oldtask9").expect("id"), state: TaskState::ResultAvailable, ended_at: Some(0), ..task });
        prune_tasks(&mut tasks, now);
        assert_eq!(tasks.len(), 3);
        assert!(tasks.iter().all(|task| task.state.is_live()));
        assert_eq!(tasks.iter().map(|task| task.created_at).collect::<Vec<_>>(), vec![now, now - 10, now - 20]);
    }

    #[test]
    fn previews_keep_the_paging_identity_and_endposition() {
        let preview = ReportPreview { task_id: TaskId::parse("abcdefgh").expect("id"), text: "A response".into(), total_chars: 20_000, next_offset: Some(12_000), omitted_chars: None };
        assert!(preview.is_cut());
        let decoded: ReportPreview = serde_json::from_value(serde_json::to_value(&preview).expect("preview JSON")).expect("preview round-trip");
        assert_eq!(decoded, preview);
        assert_eq!(decoded.task_id.as_str(), "abcdefgh");
    }

    #[test]
    fn elapsed_rounds_as_the_current_server_does() {
        for (ms, expected) in [(0, "0s"), (249, "0s"), (499, "0s"), (500, "1s"), (38_000, "38s"), (252_000, "4m12s"), (3_600_000, "1h00m")] {
            assert_eq!(format_elapsed(ms), expected);
        }
    }
}
