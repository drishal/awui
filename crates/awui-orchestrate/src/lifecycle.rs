//! A child-host boundary and the background commands an adapter must run. The engine
//! never requires Axum, a HTTP client, or a harness SDK. Returning boxed futures from these
//! methods keeps the trait object-safe without adding another runtime or macro dependency.

use std::{future::Future, pin::Pin};

use tokio::sync::watch;

use std::collections::BTreeMap;

use crate::{results::{AssembledReport, ChildItem}, types::{DelegatedTaskView, ChatId, HarnessId, RequestId, SessionId, StoredTask, TaskId, TaskOutcome}, wait::WaitLedger};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CallContext {
    pub chat_id: ChatId,
    pub session_id: Option<SessionId>,
    pub harness_id: HarnessId,
    pub workspace_path: String,
    pub title: Option<String>,
    #[serde(default)] pub depth: u32,
}
impl CallContext {
    pub fn new(chat_id: &str, session_id: Option<&str>) -> Self { Self { chat_id: ChatId::parse(chat_id).expect("test caller"), session_id: session_id.map(|id| SessionId::parse(id).expect("test session")), harness_id: HarnessId::parse("fake").expect("test harness"), workspace_path: "/work".into(), title: Some("Parent".into()), depth: 0 } }
}
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct WakeId(pub String);
impl std::fmt::Display for WakeId { fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { f.write_str(&self.0) } }
use serde::{Deserialize, Serialize};

pub type ChildChatId = ChatId;
pub const MAX_WAKE_MEMBERS_PER_GROUP: usize = 32;
pub const MAX_WAKE_GROUPS: usize = 2;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{code}: {message}")]
pub struct OrchestrationError { pub code: String, pub message: String }
impl OrchestrationError {
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self { Self { code: code.into(), message: message.into() } }
}
impl From<crate::store::StoreError> for OrchestrationError {
    fn from(error: crate::store::StoreError) -> Self { Self::new("store_failed", error.to_string()) }
}

/// Runs in the command writer, not in parallel futures that can overwrite each other's state.
#[derive(Debug)]
pub enum Command {
    Spawn(ChildLaunch),
    Settle { task_id: TaskId, outcome: TaskOutcome, error: Option<String>, result: Option<AssembledReport> },
    Cancel(&'static str),
    Recover,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemberSnapshot {
    pub task_id: TaskId,
    pub generation: u32,
    pub finished_at: i64,
    pub result_chars: usize,
}
impl MemberSnapshot {
    pub fn of(task: &StoredTask) -> Self { Self { task_id: task.id.clone(), generation: task.generation, finished_at: task.ended_at.unwrap_or(task.created_at), result_chars: task.result.as_ref().map_or(0, |result| result.final_text.chars().count()) } }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WakeMember {
    pub task_id: TaskId,
    pub generation: u32,
    pub snapshot: StoredTask,
    pub delivered: bool,
}

/// A group is held for exactly two logically related tasks in O2 (one per request in otherwise
/// ungrouped calls). Bounded reports protect restarts; this is not a second transcript database.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WakeGroup {
    pub id: String,
    pub parent: CallContext,
    pub key: Option<String>,
    pub members: BTreeMap<TaskId, WakeMember>,
    pub generation_seen: u32,
    pub dispatched: bool,
    pub sends: u32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeLedger {
    #[serde(default)]
    pub groups: Vec<WakeGroup>,
    #[serde(default)]
    pub launches: BTreeMap<TaskId, ChildLaunch>,
    #[serde(skip)]
    pub waits: WaitLedger,
}
impl PartialEq for RuntimeLedger {
    fn eq(&self, other: &Self) -> bool { self.groups == other.groups && self.launches == other.launches }
}

/// One public engine owns a store-backed writer. The adapter supplies child host calls and
/// observes effects; the references stay small so awui-http can implement this directly later.
pub struct Orchestrator<H, S> {
    pub host: H,
    pub store: S,
    pub ledger: crate::store::TaskLedger,
    pub effects: Vec<Effect>,
}
#[derive(Debug, Clone)]
pub enum Effect {
    Interrupt(ChatId),
    Wake { parent: CallContext, text: String, task_ids: Vec<TaskId> },
}
impl<H: ChatHost, S: crate::store::TaskStore> Orchestrator<H, S> {
    pub async fn open(host: H, store: S) -> Result<Self, OrchestrationError> {
        let ledger = store.load().await?;
        Ok(Self { host, store, ledger, effects: Vec::new() })
    }
    pub async fn spawn(&mut self, caller: CallContext, request: &DelegateRequest) -> Result<SpawnResult, OrchestrationError> {
        if let Some(request_id) = &request.client_request_id {
            if let Some(task) = self.ledger.tasks.iter().find(|task| task.parent_chat_id == caller.chat_id && task.client_request_id.as_ref() == Some(request_id)) { return Ok(SpawnResult::from_task(task, true)); }
        }
        let id = crate::ids::generate().map_err(|error| OrchestrationError::new("id_failed", error.to_string()))?;
        let child_request_id = request.client_request_id.clone();
        let now = request.now;
        let title = request.title.clone().or_else(|| crate::first_line(&request.brief, 120)).unwrap_or_else(|| "Delegated task".into());
        let launch = ChildLaunch::new(caller.harness_id.clone(), &caller.workspace_path, caller.clone());
        let mut task = StoredTask {
            id: id.clone(), parent_chat_id: caller.chat_id.clone(), child_chat_id: None, title, harness_id: caller.harness_id.clone(), model: request.model.clone(),
            role: request.role.clone().unwrap_or_default(), profile: None, depth: caller.depth + 1, state: crate::TaskState::Working, outcome: None,
            created_at: now, ended_at: None, activity: None, result: None, asking: None, workspace_path: caller.workspace_path.clone(), parent_title: caller.title.clone(),
            parent_session_id: caller.session_id.clone(), child_session_id: None, generation: 0, cancel_requested_at: None, completion_group: request.completion_group.clone(),
            notify: request.notify.unwrap_or_default(), client_request_id: child_request_id.clone(), wake: Default::default(), isolation: None, scope: None, peer: None, bot: None, access: None, role_id: None,
        };
        self.ledger.tasks.insert(0, task.clone());
        self.persist().await?;
        let child = match self.host.spawn(launch.clone()).await {
            Ok(child) => child,
            Err(error) => {
                task.state = crate::TaskState::ResultAvailable; task.outcome = Some(TaskOutcome::Failed); task.ended_at = Some(now);
                task.result = Some(crate::TaskResult { final_text: String::new(), source_chars: Some(0), omitted_chars: Some(0), error: Some(error.message.clone()), usage: None });
                self.ledger.tasks[0] = task.clone(); self.persist().await?;
                return Err(error);
            }
        };
        task.child_chat_id = Some(child.chat_id.clone()); task.child_session_id = child.session_id.clone();
        self.ledger.tasks[0] = task.clone(); self.ledger.revision += 1; self.persist().await?;
        let settle = self.host.subscribe_settled(&child.chat_id).await.ok().map(|receiver| receiver.borrow().clone()).flatten();
        self.host.send(&child.chat_id, &request.brief).await.map_err(|error| OrchestrationError::new("send_failed", error.message))?;
        if let Some(ChildSettled::Done) = settle { self.settle(&task.id, TaskOutcome::Done, None, None).await?; }
        let task = self.ledger.task(&id).cloned().unwrap_or(task);
        Ok(SpawnResult::from_task(&task, false))
    }
    pub async fn settle(&mut self, id: &TaskId, outcome: TaskOutcome, error: Option<String>, report: Option<AssembledReport>) -> Result<StoredTask, OrchestrationError> {
        let error_text = error;
        let items;
        {
            let task = self.ledger.task_mut(id).ok_or_else(|| OrchestrationError::new("unknown_task", id.to_string()))?;
            if task.state == crate::TaskState::ResultAvailable { return Ok(task.clone()); }
            items = if let Some(child) = &task.child_chat_id { self.host.items(child).await.unwrap_or_default() } else { Vec::new() };
            let assembled = report.unwrap_or_else(|| crate::results::assemble_report(&items));
            task.state = crate::TaskState::ResultAvailable; task.outcome = Some(outcome); task.ended_at = Some(task.created_at + 1); task.activity = None;
            task.result = Some(crate::TaskResult { final_text: assembled.text, source_chars: Some(assembled.source_chars), omitted_chars: Some(assembled.omitted_chars), error: error_text.map(|error| error.chars().take(500).collect()), usage: None });
            if outcome == TaskOutcome::Cancelled { task.wake.skipped = Some("cancelled by the parent".into()); }
            else if task.notify == crate::Notify::Wake { task.wake.pending_since = Some(task.ended_at.unwrap_or(task.created_at)); }
        }
        let task = self.ledger.task(id).cloned().ok_or_else(|| OrchestrationError::new("unknown_task", id.to_string()))?;
        if outcome != TaskOutcome::Cancelled && task.notify == crate::Notify::Wake { self.queue_wake(&task); let _ = self.flush_wakes(); }
        self.persist().await?; Ok(task)
    }
    pub async fn cancel(&mut self, caller: &CallContext, id: &TaskId) -> Result<StoredTask, OrchestrationError> {
        let existing = self.ledger.task(id).cloned().ok_or_else(|| OrchestrationError::new("unknown_task", id.to_string()))?;
        if existing.parent_chat_id != caller.chat_id { return Err(OrchestrationError::new("not_your_task", "Task belongs to another chat")); }
        if existing.state == crate::TaskState::ResultAvailable { return Ok(existing); }
        if let Some(child) = existing.child_chat_id.clone() { self.host.interrupt(&child).await?; }
        let mut report = None;
        if let Some(child) = existing.child_chat_id.clone() { let items = self.host.items(&child).await.unwrap_or_default(); report = Some(crate::results::assemble_report(&items)); }
        self.settle(id, TaskOutcome::Cancelled, Some("Cancelled by the parent".into()), report).await
    }
    pub async fn read(&mut self, caller: &CallContext, id: &TaskId, offset: usize, limit: Option<usize>) -> Result<crate::results::ResultPage, OrchestrationError> {
        let task = self.ledger.task(id).ok_or_else(|| OrchestrationError::new("unknown_task", id.to_string()))?;
        if task.parent_chat_id != caller.chat_id { return Err(OrchestrationError::new("not_your_task", "Task belongs to another chat")); }
        let result = task.result.as_ref().ok_or_else(|| OrchestrationError::new("task_not_finished", "No final result is available yet"))?;
        let page = crate::results::read_result(id, result, offset, limit);
        if page.returned_final_result() { self.mark_read(id).await?; }
        Ok(page)
    }
    pub fn status(&self, caller: &CallContext) -> Vec<DelegatedTaskView> { self.ledger.tasks.iter().filter(|task| task.parent_chat_id == caller.chat_id).map(StoredTask::view).collect() }
    fn queue_wake(&mut self, task: &StoredTask) {
        let key = task.completion_group.clone();
        let parent = CallContext { chat_id: task.parent_chat_id.clone(), session_id: task.parent_session_id.clone(), harness_id: task.harness_id.clone(), workspace_path: task.workspace_path.clone(), title: task.parent_title.clone(), depth: task.depth.saturating_sub(1) };
        if !self.ledger.runtime.groups.iter().any(|group| group.parent.chat_id == parent.chat_id && group.key == key) {
            self.ledger.runtime.groups.push(WakeGroup { id: format!("wake-{}", task.id), parent, key, members: BTreeMap::new(), generation_seen: task.generation, dispatched: false, sends: 0 });
            let group = self.ledger.runtime.groups.last_mut().expect("inserted group");
            group.members.insert(task.id.clone(), WakeMember { task_id: task.id.clone(), generation: task.generation, snapshot: task.clone(), delivered: false });
        }
        self.ledger.runtime.groups.last_mut().expect("existing group").members.insert(task.id.clone(), WakeMember { task_id: task.id.clone(), generation: task.generation, snapshot: task.clone(), delivered: false });
    }
    pub fn flush_wakes(&mut self) -> Result<usize, OrchestrationError> {
        let snapshots = self.ledger.runtime.groups.iter().filter(|group| !group.dispatched && self.group_ready(group)).cloned().collect::<Vec<_>>();
        let mut count = 0;
        for group in snapshots {
            let tasks = group.members.values().map(|member| member.snapshot.clone()).collect::<Vec<_>>();
            let report = crate::wake::wake_report(&tasks, group.members.values().map(|member| member.snapshot.ended_at.unwrap_or(0)).max().unwrap_or(0));
            if report.text.is_empty() { continue; }
            self.effects.push(Effect::Wake { parent: group.parent.clone(), text: report.text, task_ids: tasks.iter().map(|task| task.id.clone()).collect() });
            let ledger = &mut self.ledger;
            if let Some(group) = ledger.runtime.groups.iter_mut().find(|candidate| candidate.id == group.id) {
                group.dispatched = true; group.sends += 1;
                for (id, member) in &mut group.members { member.delivered = report.delivered.contains(id); }
            }
            count += 1;
        }
        Ok(count)
    }
    fn group_ready(&self, group: &WakeGroup) -> bool { self.ledger.tasks.iter().filter(|task| task.parent_chat_id == group.parent.chat_id && task.completion_group == group.key).all(|task| task.state == crate::TaskState::ResultAvailable) }
    async fn mark_read(&mut self, id: &TaskId) -> Result<(), OrchestrationError> {
        if let Some(task) = self.ledger.task_mut(id) { let now = task.ended_at.unwrap_or(task.created_at) + 1; task.wake.pending_since = None; task.wake.delivered_at = Some(now); }
        for group in &mut self.ledger.runtime.groups { if let Some(member) = group.members.get_mut(id) { if !member.delivered { group.members.remove(id); break; } } }
        self.persist().await
    }
    async fn persist(&mut self) -> Result<(), OrchestrationError> {
        let snapshot = crate::store::Snapshot { schema_version: self.ledger.schema_version, revision: self.ledger.revision, tasks: &self.ledger.tasks, runtime: Some(&self.ledger.runtime) };
        self.store.save(snapshot).await.map_err(OrchestrationError::from)
    }
    pub async fn recover(&mut self) -> Result<(), OrchestrationError> {
        for task in &mut self.ledger.tasks { if task.state.is_live() { task.state = crate::TaskState::ResultAvailable; task.outcome = Some(TaskOutcome::Interrupted); task.ended_at = Some(task.created_at + 1); task.wake.pending_since = Some(task.created_at + 1); } }
        for group in &mut self.ledger.runtime.groups { if !group.dispatched { group.dispatched = false; } }
        self.persist().await
    }
}

#[derive(Debug, Clone)]
pub struct SpawnResult { pub task: DelegatedTaskView, pub deduplicated: bool }
impl SpawnResult { fn from_task(task: &StoredTask, deduplicated: bool) -> Self { Self { task: task.view(), deduplicated } } }

#[derive(Debug, Clone, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DelegateRequest {
    pub brief: String,
    #[serde(default)] pub title: Option<String>,
    #[serde(default)] pub model: Option<String>,
    #[serde(default)] pub role: Option<String>,
    #[serde(default)] pub client_request_id: Option<RequestId>,
    #[serde(default)] pub completion_group: Option<String>,
    #[serde(default)] pub notify: Option<crate::Notify>,
    #[serde(default)] pub now: i64,
}


pub type HostFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, OrchestrationError>> + Send + 'a>>;

/// Parent/chat identity is attached to a spawned child through its launch context, not
/// guessed from names in a listing. `read_only` is a requirement, never advice to the harness.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChildLaunch {
    pub harness_id: HarnessId,
    pub workspace_path: String,
    pub model: Option<String>,
    pub thinking_level: Option<String>,
    pub read_only: bool,
    pub delegated: bool,
    pub parent_chat_id: CallContext,
    pub client_request_id: Option<crate::RequestId>,
}
impl ChildLaunch {
    pub fn new(harness_id: HarnessId, workspace_path: impl Into<String>, parent: CallContext) -> Self {
        Self { harness_id, workspace_path: workspace_path.into(), model: None, thinking_level: None, read_only: false, delegated: true, parent_chat_id: parent, client_request_id: None }
    }
}

/// A spawned ordinary chat. The server owns the underlying native session; this is only
/// its orchestration-owned handle. `session_id` survives a close or reopen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChildHandle {
    pub chat_id: ChildChatId,
    pub session_id: Option<SessionId>,
}

/// The small chat service needed by the orchestrator. The implementing adapter subscribes
/// before it prompts, so a fake that settles inside `send` still returns one true result.
pub trait ChatHost: Send + Sync + 'static {
    fn spawn(&self, launch: ChildLaunch) -> HostFuture<'_, ChildHandle>;
    fn send(&self, child: &ChildChatId, prompt: &str) -> HostFuture<'_, ()>;
    fn interrupt(&self, child: &ChildChatId) -> HostFuture<'_, ()>;
    fn items(&self, child: &ChildChatId) -> HostFuture<'_, Vec<ChildItem>>;
    /// A receiver yields only settled outcomes (never mere idle/message-end events).
    /// A closed channel is an adapter failure, not a successful child settle.
    fn subscribe_settled(&self, child: &ChildChatId) -> HostFuture<'_, watch::Receiver<Option<ChildSettled>>>;

    /// A confirmation the parent has accepted an already-sent idempotent wake prompt.
    /// A transport may use this to coalesce a returned acknowledgement and delivery record.
    fn wake_sent(&self, parent: &CallContext, _wake_id: WakeId) -> HostFuture<'_, ()> {
        let _ = parent;
        Box::pin(async { Ok(()) })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChildSettled { Done, Failed, Closed }
impl ChildSettled {
    pub fn outcome(self) -> crate::TaskOutcome {
        match self { Self::Done => crate::TaskOutcome::Done, Self::Failed | Self::Closed => crate::TaskOutcome::Failed }
    }
}

/// The adapter may run these in command queue order. `response_completions` uses the same
/// mechanism as a direct awaited command; only the sender moves from the caller to a task.
#[derive(Debug)]
pub struct Outbound {
    pub wake: Option<WakeDispatch>,
    pub interrupts: Vec<ChildChatId>,
}
impl Outbound { pub fn empty() -> Self { Self { wake: None, interrupts: Vec::new() } } }

/// Sent only while holding this dispatch's identity claim. The client-request-like wake id
/// makes a retry after timeout converge instead of inserting a second report prompt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WakeDispatch {
    pub id: WakeId,
    pub parent: CallContext,
    pub text: String,
    pub parent_version: u64,
}
