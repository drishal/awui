//! Repository-neutral durable task storage. External commands and settlement callbacks
//! share one writer: an old operation cannot overwrite a newer result after awaiting I/O.
//! The `awui-core::orchestration_store` adapter supplies `state::write_json` persistence.

use std::{future::Future, pin::Pin, sync::{Arc, Mutex}};

use crate::{types::{prune_tasks, StoredTask, TASK_SCHEMA_VERSION}};
use crate::lifecycle::RuntimeLedger;

#[derive(Debug, Clone, PartialEq)]
pub struct TaskLedger {
    pub schema_version: u32,
    /// Newest first, as the browser and tool listings expect.
    pub tasks: Vec<StoredTask>,
    pub dropped: usize,
    pub revision: u64,
    pub runtime: RuntimeLedger,
}
impl TaskLedger {
    pub fn empty() -> Self { Self { schema_version: TASK_SCHEMA_VERSION, tasks: Vec::new(), dropped: 0, revision: 0, runtime: RuntimeLedger::default() } }
    pub fn from_rows(tasks: Vec<StoredTask>, dropped: usize) -> Self {
        let mut ledger = Self { tasks, dropped, ..Self::empty() };
        ledger.prune(0);
        ledger
    }
    pub fn task(&self, id: &crate::TaskId) -> Option<&StoredTask> { self.tasks.iter().find(|task| &task.id == id) }
    pub fn task_mut(&mut self, id: &crate::TaskId) -> Option<&mut StoredTask> { self.tasks.iter_mut().find(|task| &task.id == id) }
    pub fn prune(&mut self, now: i64) { if now > 0 { prune_tasks(&mut self.tasks, now); } }
}

/// A versioned whole-ledger write is intentionally simple: these stores are at most 200 rows.
#[derive(Debug)]
pub struct Snapshot<'a> {
    pub schema_version: u32,
    pub revision: u64,
    pub tasks: &'a [StoredTask],
    pub runtime: Option<&'a RuntimeLedger>,
}
impl<'a> Snapshot<'a> {
    pub fn from_tasks(tasks: &'a [StoredTask]) -> Self { Self { schema_version: TASK_SCHEMA_VERSION, revision: 1, tasks, runtime: None } }
    pub fn to_owned(&self) -> OwnedSnapshot { OwnedSnapshot { schema_version: self.schema_version, revision: self.revision, tasks: self.tasks.to_vec(), runtime: self.runtime.cloned() } }
}
pub struct OwnedSnapshot {
    pub schema_version: u32,
    pub revision: u64,
    pub tasks: Vec<StoredTask>,
    pub runtime: Option<RuntimeLedger>,
}
impl OwnedSnapshot {
    pub fn as_ref(&self) -> Snapshot<'_> { Snapshot { schema_version: self.schema_version, revision: self.revision, tasks: &self.tasks, runtime: self.runtime.as_ref() } }
}

#[derive(Debug, thiserror::Error)]
#[error("could not persist delegated task state: {0}")]
pub struct StoreError(pub String);
impl StoreError { pub fn other(error: impl std::fmt::Display) -> Self { Self(error.to_string()) } }

pub trait TaskStore: Send + Sync {
    fn load(&self) -> Pin<Box<dyn Future<Output = Result<TaskLedger, StoreError>> + Send + '_>>;
    fn save(&self, snapshot: Snapshot<'_>) -> Pin<Box<dyn Future<Output = Result<(), StoreError>> + Send + 'static>>;
}

/// Tests may use real durable behavior without choosing a state directory. No concurrent
/// test or application mutation goes through this map directly: the service owns writes.
#[derive(Debug)]
pub struct MemoryStore { rows: Arc<Mutex<Option<TaskLedger>>> }
impl Default for MemoryStore { fn default() -> Self { Self { rows: Arc::new(Mutex::new(None)) } } }
impl Clone for MemoryStore { fn clone(&self) -> Self { Self { rows: self.rows.clone() } } }
impl TaskStore for MemoryStore {
    fn load(&self) -> Pin<Box<dyn Future<Output = Result<TaskLedger, StoreError>> + Send + '_>> {
        Box::pin(async { Ok(self.rows.lock().map_err(|_| StoreError("memory store lock poisoned".into()))?.clone().unwrap_or_else(TaskLedger::empty)) })
    }
    fn save(&self, snapshot: Snapshot<'_>) -> Pin<Box<dyn Future<Output = Result<(), StoreError>> + Send + 'static>> {
        let ledger = TaskLedger { schema_version: snapshot.schema_version, tasks: snapshot.tasks.to_vec(), dropped: 0, revision: snapshot.revision, runtime: snapshot.runtime.cloned().unwrap_or_default() };
        let rows = self.rows.clone();
        Box::pin(async move { *rows.lock().map_err(|_| StoreError("memory store lock poisoned".into()))? = Some(ledger); Ok(()) })
    }
}

