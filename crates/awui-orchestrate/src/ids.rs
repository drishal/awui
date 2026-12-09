//! Opaque delegation ids and forgiving references to them. The alphabet excludes
//! characters agents commonly confuse, while exact and 3+-character prefix lookup
//! never guesses between tasks. Unknown summaries belong to the calling context.

use std::{fs::File, io::Read};

use serde::{Deserialize, Serialize};

use crate::types::{TaskId, TaskState};

pub const ID_LENGTH: usize = 8;
pub const MIN_PREFIX_LENGTH: usize = 3;
pub const ALPHABET: &[u8; 32] = b"23456789abcdefghjkmnpqrstuvwxyzu";

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum IdError {
    #[error("Could not generate a task id from the operating system: {reason}")]
    Source { reason: String },
    #[error("Task could not obtain an unused id after 128 attempts")]
    Collision,
    #[error("Task id {id} looks like a harness-native subagent id, not an awui task id")]
    NativeSubagentId { id: String },
    #[error("Task id prefix must be at least {MIN_PREFIX_LENGTH} characters, or use the exact id")]
    TooShort,
    #[error("Task id prefix {prefix} is ambiguous. Candidates: {candidates}")]
    Ambiguous { prefix: String, candidates: String },
    #[error("Unknown task {id}")]
    Unknown { id: String, tasks: Vec<KnownTask> },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KnownTask {
    pub id: TaskId,
    pub title: String,
    pub state: TaskState,
}
impl KnownTask {
    pub fn line(&self) -> String { format!("{} · {} · {}", self.id, self.title, self.state) }
}

/// The recovery text is part of the error, so every bridge gives the same next step.
impl IdError {
    pub fn message(&self) -> String {
        match self {
            Self::Unknown { id, tasks } if !tasks.is_empty() => {
                format!("Unknown task {id}. Your live and recent tasks are:\n{}", tasks.iter().map(KnownTask::line).collect::<Vec<_>>().join("\n"))
            }
            _ => self.to_string(),
        }
    }
}

/// Draw one id from the OS. The transport owns persistence and collision checking;
/// tests can inject deterministic bytes without seeding a global generator.
pub fn generate() -> Result<TaskId, IdError> {
    generate_with(&mut || random_byte())
}
pub fn generate_with(random: &mut impl FnMut() -> Result<u8, IdError>) -> Result<TaskId, IdError> {
    let mut id = String::with_capacity(ID_LENGTH);
    for _ in 0..ID_LENGTH {
        let byte = random()?;
        // Power-of-two alphabet size makes every byte yield one unbiased symbol.
        id.push(char::from(ALPHABET[usize::from(byte) & 31]));
    }
    TaskId::parse(id).map_err(|error| IdError::Source { reason: error.to_string() })
}
fn random_byte() -> Result<u8, IdError> {
    let mut source = File::open("/dev/urandom").map_err(|error| IdError::Source { reason: error.to_string() })?;
    let mut byte = [0_u8; 1];
    source.read_exact(&mut byte).map_err(|error| IdError::Source { reason: error.to_string() })?;
    Ok(byte[0])
}

/// Mint an unused id while retrying the extremely rare random collision.
pub fn unique_with(known: &[TaskId], random: &mut impl FnMut() -> Result<u8, IdError>) -> Result<TaskId, IdError> {
    for _ in 0..128 {
        let id = generate_with(random)?;
        if !known.contains(&id) { return Ok(id); }
    }
    Err(IdError::Collision)
}

/// Match an exact id first, then one unique prefix. There are no ownership data in
/// this low-level call: use `resolve_for_caller` when recovery needs those summaries.
pub fn resolve(prefix: &str, known_ids: &[TaskId]) -> Result<TaskId, IdError> {
    resolve_for_caller(prefix, &known_ids.iter().map(|id| KnownTask { id: id.clone(), title: String::new(), state: TaskState::Working }).collect::<Vec<_>>())
}
/// An unknown reference returns every supplied caller-owned summary in its error.
pub fn resolve_for_caller(prefix: &str, known: &[KnownTask]) -> Result<TaskId, IdError> {
    if let Some(exact) = known.iter().find(|task| task.id.as_str() == prefix) { return Ok(exact.id.clone()); }
    if looks_native(prefix) { return Err(IdError::NativeSubagentId { id: prefix.to_string() }); }
    if prefix.len() < MIN_PREFIX_LENGTH { return Err(IdError::TooShort); }
    let mut candidates = known.iter().filter(|task| task.id.as_str().starts_with(prefix));
    let Some(first) = candidates.next() else { return Err(IdError::Unknown { id: prefix.to_string(), tasks: known.to_vec() }); };
    if candidates.next().is_some() {
        return Err(IdError::Ambiguous { prefix: prefix.to_string(), candidates: known.iter().filter(|task| task.id.as_str().starts_with(prefix)).map(|task| task.id.to_string()).collect::<Vec<_>>().join(", ") });
    }
    Ok(first.id.clone())
}

/// Opaque harness ids are an incorrect tool reference, not a shortened awui id.
fn looks_native(value: &str) -> bool {
    if value.starts_with("ses_") { return true; }
    let hex_uuidish = value.len() >= 16 && value.contains('-') && value.chars().all(|c| c.is_ascii_hexdigit() || c == '-') && value.chars().any(|c| c.is_ascii_hexdigit());
    let prefixed = ["agent", "task", "subagent", "subagent_", "agent_", "spawn_agent"].iter().any(|prefix| value.starts_with(prefix)) && value.len() > 8;
    hex_uuidish || prefixed
}

#[cfg(test)]
mod tests {
    use super::*;

    fn known() -> Vec<KnownTask> {
        vec![
            KnownTask { id: TaskId::parse("abcdefgh").expect("known id"), title: "Inspect ids".into(), state: TaskState::Working },
            KnownTask { id: TaskId::parse("abcklmnp").expect("known id"), title: "Review limits".into(), state: TaskState::ResultAvailable },
            KnownTask { id: TaskId::parse("zzzzzzzz").expect("known id"), title: "Check roles".into(), state: TaskState::WaitingForUser },
        ]
    }
    fn ids() -> Vec<TaskId> { known().iter().map(|task| task.id.clone()).collect() }

    #[test]
    fn generator_has_only_the_injected_alphabet() {
        let mut input = [0_u8, 1, 2, 3, 15, 16, 31, 255].into_iter();
        let id = generate_with(&mut || input.next().ok_or_else(|| IdError::Source { reason: "test input exhausted".into() })).expect("injected id");
        assert_eq!(id.as_str(), "2345hjuu");
        assert!(id.as_str().bytes().all(|byte| ALPHABET.contains(&byte)));
        assert!(!id.as_str().contains(['0', 'O', '1', 'l', 'I']));
        assert!(generate().is_ok());
    }

    #[test]
    fn collision_retries_instead_of_reusing_an_id() {
        let first = [0_u8; 8];
        let second = [0_u8, 1, 2, 3, 15, 16, 31, 255];
        let mut input = first.into_iter().chain(second);
        let id = unique_with(&[TaskId::parse("22222222").expect("existing")], &mut || input.next().ok_or_else(|| IdError::Source { reason: "test input exhausted".into() })).expect("second id");
        assert_eq!(id.as_str(), "2345hjuu");
    }

    #[test]
    fn prefix_resolution_table() {
        for (prefix, expected) in [("abcdefgh", "abcdefgh"), ("abc", "abc"), ("x", "too_short"), ("z", "too_short"), ("zzzzzzz", "zzzzzzzz"), ("abcd", "abcdefgh")] {
            let ids = ids();
            let result = resolve(prefix, &ids);
            match expected {
                "too_short" => assert!(matches!(result, Err(IdError::TooShort)), "{prefix}"),
                "abc" => assert!(matches!(result, Err(IdError::Ambiguous { .. })), "{prefix}"),
                _ => assert_eq!(result.expect("resolvable id").as_str(), expected, "{prefix}"),
            }
        }
        assert_eq!(resolve("zzzz", &[TaskId::parse("zzzz").expect("id"), TaskId::parse("zzzzzzzz").expect("id")]).expect("exact wins").as_str(), "zzzz");
    }

    #[test]
    fn ambiguity_names_both_real_candidates() {
        let error = resolve("abc", &ids()).expect_err("two candidates");
        assert_eq!(error.message(), "Task id prefix abc is ambiguous. Candidates: abcdefgh, abcklmnp");
    }

    #[test]
    fn unknown_id_lists_the_callers_live_and_recent_tasks() {
        let error = resolve_for_caller("xyzzy", &known()).expect_err("not a known task");
        assert_eq!(error.message(), "Unknown task xyzzy. Your live and recent tasks are:\nabcdefgh · Inspect ids · working\nabcklmnp · Review limits · result_available\nzzzzzzzz · Check roles · waiting_for_user");
        assert!(resolve_for_caller("04b5b6d0-c214-428", &known()).expect_err("native id").message().contains("harness-native subagent id"));
        assert!(resolve_for_caller("task-abcdef12", &known()).is_err());
    }
}
