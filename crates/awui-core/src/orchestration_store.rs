//! The delegated task ledger's state-folder adapter. `awui-orchestrate` owns the records
//! and revision protocol; this module uses the same atomic JSON writer as the other stores,
//! without reversing the existing awui-core -> awui-orchestrate dependency direction.

use std::{future::Future,path::{Path,PathBuf},pin::Pin};

use awui_orchestrate::store::{Snapshot, StoreError, TaskLedger};
use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize, Deserialize)]
struct StoredFile {
    schema_version: u32,
    #[serde(default)]
    tasks: Vec<serde_json::Value>,
    #[serde(default)]
    runtime: awui_orchestrate::lifecycle::RuntimeLedger,
}

#[derive(Clone)]
pub struct TaskStore {
    file: Option<PathBuf>,
    /// Prevents an older concurrent write from replacing a newer one.
    revision: std::sync::Arc<tokio::sync::Mutex<u64>>,
}
impl TaskStore {
    pub fn new(state_dir: Option<&Path>) -> Self { Self { file: state_dir.map(|dir| dir.join("orchestration").join("tasks.json")), revision: std::sync::Arc::new(tokio::sync::Mutex::new(0)) } }
    pub fn at(file: impl Into<PathBuf>) -> Self { Self { file: Some(file.into()), revision: std::sync::Arc::new(tokio::sync::Mutex::new(0)) } }

    pub async fn open(self) -> Result<(Self, TaskLedger), StoreError> {
        let ledger = TaskStore::load(&self).await?;
        Ok((self, ledger))
    }
    pub async fn load(&self) -> Result<TaskLedger, StoreError> {
        let revision = *self.revision.lock().await;
        let raw = match self.file.as_ref() {
            Some(file) => match tokio::fs::read_to_string(file).await { Ok(text) => serde_json::from_str::<serde_json::Value>(&text).ok(), Err(_) => None },
            None => None,
        };
        let runtime = raw.as_ref().and_then(|value| value.get("runtime")).and_then(|value| serde_json::from_value(value.clone()).ok()).unwrap_or_default();
        let rows = raw.as_ref().and_then(|value| value.get("tasks")).and_then(serde_json::Value::as_array).cloned().unwrap_or_default();
        let mut tasks = Vec::new();
        let mut dropped = 0;
        for row in rows { if let Ok(task) = serde_json::from_value(row) { tasks.push(task); } else { dropped += 1; } }
        let mut ledger = TaskLedger::from_rows(tasks, dropped);
        ledger.runtime = runtime;
        ledger.revision = revision;
        Ok(ledger)
    }
    pub async fn save(&self, snapshot: Snapshot<'_>) -> Result<(), StoreError> {
        let mut revision = self.revision.lock().await;
        if snapshot.revision <= *revision && *revision > 0 { return Err(StoreError(format!("stale ledger revision {}", snapshot.revision))); }
        let stored = StoredFile { schema_version: snapshot.schema_version, tasks: snapshot.tasks.iter().map(serde_json::to_value).collect::<Result<_, _>>().map_err(StoreError::other)?, runtime: snapshot.runtime.cloned().unwrap_or_default() };
        if let Some(file) = &self.file { crate::state::write_json(file, &stored).await.map_err(StoreError::other)?; }
        *revision = snapshot.revision;
        Ok(())
    }
    pub async fn write_tasks(&self, tasks: &[awui_orchestrate::StoredTask]) -> Result<(), StoreError> {
        let mut sorted = tasks.to_vec();
        sorted.sort_by_key(|task| std::cmp::Reverse(task.created_at));
        self.save(Snapshot::from_tasks(&sorted)).await
    }
}
impl awui_orchestrate::store::TaskStore for TaskStore {
    fn load(&self) -> Pin<Box<dyn Future<Output = Result<TaskLedger, StoreError>> + Send + '_>> { Box::pin(TaskStore::load(self)) }
    fn save(&self, snapshot: Snapshot<'_>) -> Pin<Box<dyn Future<Output = Result<(), StoreError>> + Send + 'static>> {
        let this = self.clone();
        let snapshot = snapshot.to_owned();
        Box::pin(async move { TaskStore::save(&this, snapshot.as_ref()).await })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use awui_orchestrate::StoredTask;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT: AtomicU64 = AtomicU64::new(0);
    fn scratch() -> PathBuf {
        let root = std::env::temp_dir().join(format!("awui-o2-core-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        std::fs::create_dir_all(&root).unwrap(); root
    }
    fn task() -> StoredTask {
        serde_json::from_value(serde_json::json!({
            "id": "lost234", "parentChatId": "forgotten", "childChatId": null, "title": "Original work", "harnessId": "fake", "model": null,
            "role": "", "profile": null, "depth": 1, "state": "working", "outcome": null, "createdAt": 0, "endedAt": null,
            "activity": null, "result": null, "asking": null, "workspacePath": "/work", "parentTitle": "Parent", "parentSessionId": "fake:parent",
            "childSessionId": "fake:unknown-session", "generation": 0, "cancelRequestedAt": null, "notify": "wake", "clientRequestId": null,
            "wake": { "pendingSince": null, "deliveredAt": null, "attempts": 0, "skipped": null }
        })).unwrap()
    }
    #[tokio::test]
    async fn the_shared_atomic_writer_retains_whole_tasks_and_alert_metadata() {
        let root = scratch(); let file = root.join("orchestration").join("tasks.json");
        let store = TaskStore::at(&file);
        let ledger = store.load().await.unwrap();
        assert!(ledger.tasks.is_empty());
        store.save(awui_orchestrate::store::Snapshot { schema_version: 1, revision: 1, tasks: &[task()], runtime: None }).await.unwrap();
        assert_eq!(store.load().await.unwrap().tasks[0].id.as_str(), "lost234");
        assert_eq!(store.load().await.unwrap().schema_version, 1);
        let mut raw: serde_json::Value = serde_json::from_str(&tokio::fs::read_to_string(&file).await.unwrap()).unwrap();
        raw["tasks"].as_array_mut().unwrap().insert(0, serde_json::json!({"id": 5}));
        tokio::fs::write(&file, serde_json::to_vec(&raw).unwrap()).await.unwrap();
        let (_, ledger) = TaskStore::at(&file).open().await.unwrap();
        assert_eq!(ledger.tasks.len(), 1);
        assert_eq!(ledger.dropped, 1);
        assert!(!file.with_extension(format!("{}.tmp", std::process::id())).exists());
        #[cfg(unix)] {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
        }
        std::fs::remove_dir_all(root).unwrap();
    }
}
