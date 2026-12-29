//! A wait is a short observation, and a result it answers with is read: it is not sent as a report too. Repeat detection is data: the same
//! caller turn, sorted task ids, and unchanged revision tuple. State may change even while
//! ids stay the same, so a wait set alone is insufficient.

use serde::{Deserialize, Serialize};

use std::{collections::HashMap, fmt, sync::{Arc, Mutex}};

use crate::{types::{TaskId, TaskState}, ChatId, HarnessId, SessionId};
use crate::lifecycle::CallContext;

pub const MAX_WAIT_MS: u64 = 25_000;
pub const DEFAULT_WAIT_MS: u64 = MAX_WAIT_MS;
pub const PUSH_FIRST_SENTENCE: &str = "Its report comes to you by itself when it finishes: end your turn now unless you have other work.";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WaitObservation {
    pub state: TaskState,
    pub generation: u32,
    pub revision: u64,
}
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WaitKey {
    pub caller: ChatId,
    pub caller_session: Option<SessionId>,
    pub turn: String,
    pub ids: Vec<TaskId>,
}
impl WaitKey {
    pub fn new(caller: &CallContext, turn: impl Into<String>, mut ids: Vec<TaskId>) -> Self {
        ids.sort(); ids.dedup(); Self { caller: caller.chat_id.clone(), caller_session: caller.session_id.clone(), turn: turn.into(), ids }
    }
}
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct WaitLedger { observations: HashMap<WaitKey, WaitObservation> }

/// How many callers are waiting for each task. The engine is free while they wait, so this is what tells it that a
/// finished task's report has a reader already.
#[derive(Debug, Clone, Default)]
pub struct Parked(Arc<Mutex<HashMap<TaskId, usize>>>);
impl Parked {
    /// Wait for these tasks until the answer is dropped, however the wait ends (its caller may simply go away).
    pub fn enter(&self, ids: &[TaskId]) -> ParkedCaller {
        let mut waiting = self.0.lock().unwrap_or_else(|error| error.into_inner());
        for id in ids { *waiting.entry(id.clone()).or_default() += 1; }
        ParkedCaller { parked: self.clone(), ids: ids.to_vec() }
    }
    pub fn holds(&self, id: &TaskId) -> bool { self.0.lock().unwrap_or_else(|error| error.into_inner()).contains_key(id) }
}
#[derive(Debug)]
pub struct ParkedCaller { parked: Parked, ids: Vec<TaskId> }
impl Drop for ParkedCaller {
    fn drop(&mut self) {
        let mut waiting = self.parked.0.lock().unwrap_or_else(|error| error.into_inner());
        for id in &self.ids {
            if let Some(count) = waiting.get_mut(id) { *count -= 1; if *count == 0 { waiting.remove(id); } }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum WaitRefusal {
    #[error("{0}")]
    Repeated(String),
    #[error("Wait is capped at {MAX_WAIT_MS} ms; do not request a longer wait")]
    TooLong,
}
impl WaitRefusal {
    pub fn code(&self) -> &'static str { match self { Self::Repeated(_) => "wait_unchanged", Self::TooLong => "wait_too_long" } }
}

/// Observe before sleeping. Repeating an otherwise identical wait after a timeout gets the
/// push-first sentence, not another parked promise. This key is independent of wall time.
pub fn observe_wait(ledger: &mut WaitLedger, key: WaitKey, requested_ms: u64, now: &[WaitObservation]) -> Result<(), WaitRefusal> {
    if requested_ms > MAX_WAIT_MS { return Err(WaitRefusal::TooLong); }
    if ledger.observations.get(&key).is_some_and(|before| now.iter().all(|observation| Some(observation) == Some(before))) {
        return Err(WaitRefusal::Repeated(format!("This wait is unchanged in this turn. {PUSH_FIRST_SENTENCE}")));
    }
    ledger.observations.insert(key, now.iter().copied().fold(WaitObservation { state: TaskState::Working, generation: 0, revision: 0 }, |result, observation| WaitObservation { state: observation.state, generation: observation.generation.max(result.generation), revision: observation.revision.max(result.revision) }));
    Ok(())
}

/// The started task in words: which harness, model and saved role took it, so the caller can say who is working.
pub fn delegate_output(id: &TaskId, harness: &HarnessId, model: Option<&str>, role: Option<&str>, title: &str) -> String {
    let role = role.filter(|role| !matches!(*role, "general" | "direct")).map(|role| format!("role {role}"));
    let target = [model.map(str::to_string), role].into_iter().flatten().collect::<Vec<_>>().join(", ");
    let target = if target.is_empty() { String::new() } else { format!(" ({target})") };
    format!("Started task {id} in a fresh {harness} chat{target}: \"{title}\". {PUSH_FIRST_SENTENCE}")
}

impl fmt::Display for WaitObservation {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result { write!(formatter, "{}:{}/{}", self.state, self.generation, self.revision) }
}

