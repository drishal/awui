//! A child-host boundary and the background commands an adapter must run. The engine
//! never requires Axum, a HTTP client, or a harness SDK. Returning boxed futures from these
//! methods keeps the trait object-safe without adding another runtime or macro dependency.

use std::{future::Future, pin::Pin, time::Duration};

use tokio::sync::watch;

use std::collections::BTreeMap;

use crate::{ids::KnownTask, now_ms, results::{AssembledReport, ChildItem}, types::{DelegatedTaskView, ChatId, HarnessId, RequestId, SessionId, StoredTask, TaskId, TaskOutcome}, wait::WaitLedger};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CallContext {
    pub chat_id: ChatId,
    pub session_id: Option<SessionId>,
    pub harness_id: HarnessId,
    pub workspace_path: String,
    pub title: Option<String>,
    #[serde(default)] pub depth: u32,
    /// Set only by the receiving computer for a link-origin root task. It is never model input.
    #[serde(default)] pub link_origin: bool,
    /// The leader's delegate limit for this graph. A linked task receives the remainder once.
    #[serde(default)] pub remaining_depth: Option<u32>,
}
impl CallContext {
    pub fn new(chat_id: &str, session_id: Option<&str>) -> Self { Self { chat_id: ChatId::parse(chat_id).expect("test caller"), session_id: session_id.map(|id| SessionId::parse(id).expect("test session")), harness_id: HarnessId::parse("fake").expect("test harness"), workspace_path: "/work".into(), title: Some("Parent".into()), depth: 0, link_origin: false, remaining_depth: None } }
}
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct WakeId(pub String);
impl std::fmt::Display for WakeId { fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { f.write_str(&self.0) } }
use serde::{Deserialize, Serialize};

pub type ChildChatId = ChatId;
pub const MAX_WAKE_MEMBERS_PER_GROUP: usize = 32;
pub const MAX_WAKE_GROUPS: usize = 2;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, thiserror::Error)]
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
    /// The person's limits, read again by whoever is about to use the engine: config.yml changes apply at once.
    pub limits: crate::limits::OrchestrationLimits,
    /// Told on every recorded change, so a caller waiting for a task can let go of the engine meanwhile.
    pub changed: std::sync::Arc<tokio::sync::Notify>,
    /// Who is waiting for which task: a report its reader is waiting for is not also sent.
    pub parked: crate::wait::Parked,
    /// When each parent was last prompted with a report, for `maxWakesPerHour`.
    wake_times: BTreeMap<String, Vec<i64>>,
}
#[derive(Debug, Clone)]
pub enum Effect {
    Interrupt(ChatId),
    Wake { parent: CallContext, text: String, task_ids: Vec<TaskId> },
}
impl<H: ChatHost, S: crate::store::TaskStore> Orchestrator<H, S> {
    pub async fn open(host: H, store: S) -> Result<Self, OrchestrationError> {
        let ledger = store.load().await?;
        Ok(Self { host, store, ledger, effects: Vec::new(), limits: Default::default(), changed: Default::default(), parked: Default::default(), wake_times: BTreeMap::new() })
    }

    /// A queued wake is not delivered until the parent's ordinary send path accepts it.
    /// Retaining the durable group until this acknowledgement also makes a failed send retryable.
    pub async fn mark_wake_delivered(&mut self, ids: &[TaskId], at: i64) -> Result<(), OrchestrationError> {
        // The hour's budget counts the prompts sent, not the reports each carried.
        if let Some(parent) = ids.first().and_then(|id| self.ledger.task(id)).map(|task| parent_key(&task.parent_chat_id, task.parent_session_id.as_ref())) { self.wake_times.entry(parent).or_default().push(at); }
        for id in ids {
            if let Some(task) = self.ledger.task_mut(id) { task.wake.pending_since = None; task.wake.delivered_at.get_or_insert(at); }
        }
        self.drop_wakes(ids);
        self.persist().await
    }
    /// The parent would not take these reports. They stay owed for another try, up to `MAX_WAKE_ATTEMPTS`; true when
    /// one is worth making.
    pub async fn wake_refused(&mut self, ids: &[TaskId], why: &str) -> Result<bool, OrchestrationError> {
        let mut spent = Vec::new();
        for id in ids {
            let Some(task) = self.ledger.task_mut(id) else { continue };
            task.wake.attempts += 1;
            if task.wake.attempts >= crate::wake::MAX_WAKE_ATTEMPTS { spent.push(id.clone()); }
        }
        self.skip_wakes(&spent, why);
        self.hold_wakes(ids);
        self.persist().await?;
        Ok(spent.len() < ids.len())
    }
    /// The parent is not open: its reports wait for it, and count as no attempt.
    pub fn hold_wakes(&mut self, ids: &[TaskId]) {
        for group in &mut self.ledger.runtime.groups { if group.members.keys().any(|id| ids.contains(id)) { group.dispatched = false; } }
    }
    /// Reports that will not be sent, with the reason the record keeps. The result itself stays readable.
    fn skip_wakes(&mut self, ids: &[TaskId], why: &str) {
        for id in ids {
            if let Some(task) = self.ledger.task_mut(id) { task.wake.pending_since = None; task.wake.skipped = Some(why.chars().take(200).collect()); }
        }
        self.drop_wakes(ids);
    }
    fn drop_wakes(&mut self, ids: &[TaskId]) {
        for group in &mut self.ledger.runtime.groups {
            let before = group.members.len();
            group.members.retain(|id, _| !ids.contains(id));
            // A report that joined while the others were on their way has not been sent with them.
            if group.members.len() != before { group.dispatched = false; }
        }
        self.ledger.runtime.groups.retain(|group| !group.members.is_empty());
    }
    /// Whether a report is still owed to this chat, which will run again to read it.
    pub fn owes_wake(&self, chat: &ChatId, session: Option<&SessionId>) -> bool {
        self.ledger.runtime.groups.iter().any(|group| group.parent.chat_id == *chat || (session.is_some() && group.parent.session_id.as_ref() == session))
    }
    /// The parent has read these results itself (a wait answered with them): sending them too would say it twice.
    pub async fn consume(&mut self, ids: &[TaskId]) -> Result<(), OrchestrationError> {
        let read = ids.iter().filter(|id| self.ledger.task(id).is_some_and(|task| task.state == crate::TaskState::ResultAvailable && task.wake.pending_since.is_some())).cloned().collect::<Vec<_>>();
        if read.is_empty() { return Ok(()); }
        self.skip_wakes(&read, "read by the parent");
        self.persist().await
    }
    /// The task an earlier call with this request id already started.
    pub fn repeat_of(&self, caller: &CallContext, request_id: Option<&crate::RequestId>) -> Option<&StoredTask> {
        let request_id = request_id?;
        self.ledger.tasks.iter().find(|task| (task.parent_chat_id == caller.chat_id || (caller.session_id.is_some() && task.parent_session_id == caller.session_id)) && task.client_request_id.as_ref() == Some(request_id))
    }
    /// The launch limits, asked before anything is created. A repeat of a request already answered is no launch.
    pub fn admit(&self, caller: &CallContext, role: Option<&crate::roles::DelegationRole>, request_id: Option<&crate::RequestId>) -> Result<(), OrchestrationError> {
        if self.repeat_of(caller, request_id).is_some() { return Ok(()); }
        let live = |task: &&StoredTask| task.state.is_live();
        let mine = self.ledger.tasks.iter().filter(|task| task.parent_chat_id == caller.chat_id);
        let root = self.root_of(&caller.chat_id);
        let session = self.root_session(caller);
        let of_role = |task: &&StoredTask| role.is_some_and(|role| task.role == role.id.as_str() || task.role_id.as_ref() == Some(&role.id));
        let in_graph = self.ledger.tasks.iter().filter(of_role).filter(|task| self.root_of(&task.parent_chat_id) == root).collect::<Vec<_>>();
        let counts = crate::limits::LaunchCounts {
            depth: caller.depth.saturating_add(1),
            live_tasks: self.ledger.tasks.iter().filter(live).count() as u32,
            parent_live: mine.clone().filter(live).count() as u32,
            parent_launches: mine.count() as u32,
            role: crate::limits::RoleCounts {
                graph_launches: in_graph.len() as u32,
                graph_live: in_graph.iter().filter(|task| task.state.is_live()).count() as u32,
                session_launches: self.ledger.tasks.iter().filter(of_role).filter(|task| self.root_of(&task.parent_chat_id) == root || (session.is_some() && self.root_task_session(task) == session)).count() as u32,
            },
        };
        crate::limits::admit(&self.limits, role, crate::limits::LaunchOperation::Launch, counts).map_err(|refusal| OrchestrationError::new(refusal.code, refusal.reason))
    }
    /// The task whose child this chat is, walked up to the chat a person started.
    fn root_task(&self, chat: &ChatId) -> Option<&StoredTask> {
        let mut found = self.task_by_child(chat)?;
        // Bounded by the deepest graph config.yml allows, so a corrupted record cannot make it loop.
        for _ in 0..8 { match self.task_by_child(&found.parent_chat_id) { Some(above) => found = above, None => break } }
        Some(found)
    }
    fn root_of(&self, chat: &ChatId) -> ChatId { self.root_task(chat).map_or_else(|| chat.clone(), |task| task.parent_chat_id.clone()) }
    fn root_session(&self, caller: &CallContext) -> Option<SessionId> { self.root_task(&caller.chat_id).map_or_else(|| caller.session_id.clone(), |task| task.parent_session_id.clone()) }
    fn root_task_session(&self, task: &StoredTask) -> Option<SessionId> { self.root_task(&task.parent_chat_id).map_or_else(|| task.parent_session_id.clone(), |above| above.parent_session_id.clone()) }
    fn budget(&self, caller: &CallContext) -> u32 { caller.remaining_depth.unwrap_or(self.limits.max_depth) }
    pub async fn spawn(&mut self, caller: CallContext, request: &DelegateRequest) -> Result<SpawnResult, OrchestrationError> {
        if caller.link_origin && request.computer.is_some() { return Err(OrchestrationError::new("no_second_hop", "A task received over a computer link cannot delegate to another computer")); }
        if caller.depth.checked_add(1).and_then(|depth| self.budget(&caller).checked_sub(depth)).is_none() { return Err(OrchestrationError::new("max_depth", "Delegation depth exceeds the remaining budget")); }
        if request.brief.trim().is_empty() || request.brief.chars().count() > 32_000 { return Err(OrchestrationError::new("invalid_request", "brief must contain 1-32000 characters")); }
        if let Some(request_id) = &request.client_request_id {
            if let Some(task) = self.ledger.tasks.iter().find(|task| (task.parent_chat_id == caller.chat_id || (caller.session_id.is_some() && task.parent_session_id == caller.session_id)) && task.client_request_id.as_ref() == Some(request_id)) { return Ok(SpawnResult::from_task(task, true)); }
        }
        let id = crate::ids::generate().map_err(|error| OrchestrationError::new("id_failed", error.to_string()))?;
        let workspace_path = request.workspace_path.clone().unwrap_or_else(|| caller.workspace_path.clone());
        let mut launch = ChildLaunch::new(caller.harness_id.clone(), &workspace_path, caller.clone());
        launch.permission_mode = request.permission_mode.clone();
        launch.bot = request.profile.clone().filter(|id| !id.starts_with("shared:") && !id.starts_with("preset:"));
        launch.harness_id = request.harness.clone().unwrap_or_else(|| caller.harness_id.clone());
        launch.computer=request.computer.clone();
        if request.access == Some(crate::Access::ReadOnly) && request.computer.is_none() && !self.host.supports_read_only_open(&launch.harness_id) {
            return Err(OrchestrationError::new("read_only_unsupported", format!("read-only access was requested, but harness {} does not declare supportsReadOnlyOpen", launch.harness_id)));
        }
        launch.model = request.model.clone();
        launch.thinking_level = request.thinking_level.clone();
        launch.read_only = request.access == Some(crate::Access::ReadOnly);
        launch.isolation=request.isolation.unwrap_or_default();
        launch.client_request_id = request.client_request_id.clone();
        launch.link_origin=request.link_origin.clone();
        launch.remaining_depth = self.budget(&caller) - caller.depth - 1;
        launch.remaining_depth_graph = Some(launch.remaining_depth);
        launch.computer=request.computer.clone();
        launch.role = request.role.clone();
        launch.role_decides = request.role_decides;
        let mut task = StoredTask {
            id: id.clone(), parent_chat_id: caller.chat_id.clone(), child_chat_id: None, model: request.model.clone(),
            title: request.title.clone().or_else(|| crate::first_line(&request.brief, 120)).unwrap_or_else(|| "Delegated task".into()),
            harness_id: launch.harness_id.clone(), role: request.role.clone().unwrap_or_default(), profile: request.profile.clone(), depth: caller.depth + 1, state: crate::TaskState::Working,
            outcome: None, created_at: request.now, ended_at: None, activity: None, result: None, asking: None, workspace_path: workspace_path.clone(), parent_title: caller.title.clone(),
            parent_session_id: caller.session_id.clone(), child_session_id: None, generation: 0, cancel_requested_at: None, completion_group: request.completion_group.clone(),
            notify: request.notify.unwrap_or_default(), client_request_id: request.client_request_id.clone(), wake: Default::default(),
            // Managed checkout allocation belongs to the transport; no placeholder worktree is claimed here.
            isolation: None,
            scope: scoped(request, &workspace_path, &id), computer: request.computer.as_ref().map(|computer| crate::types::TaskComputer { id: computer.clone(), name: computer.clone(), folder: request.folder.clone(), remote_task: None, link_origin: None }), bot: launch.bot.clone(), access: request.access, role_id: request.role.as_ref().and_then(|role| crate::RoleId::parse(role).ok()), replaces: request.replaces.clone(),
        };
        self.ledger.tasks.insert(0, task.clone());
        self.ledger.runtime.launches.insert(id.clone(), launch.clone());
        self.persist().await?;
        let mut child_launch=launch;child_launch.write_scope=request.write_scope.as_ref().map(|scope|scope.globs.clone());child_launch.target_folder=request.folder.clone();child_launch.remote_brief=Some(request.brief.clone());
        let child = match self.host.spawn(child_launch).await {
            Ok(child) => child,
            Err(error) => {
                task.state = crate::TaskState::ResultAvailable; task.outcome = Some(TaskOutcome::Failed); task.ended_at = Some(request.now);
                task.result = Some(crate::TaskResult { final_text: String::new(), source_chars: Some(0), omitted_chars: Some(0), error: Some(error.message.clone()), usage: None });
                self.ledger.tasks[0] = task; self.persist().await?;
                return Err(error);
            }
        };
        task.child_chat_id = Some(child.chat_id.clone()); task.child_session_id = child.session_id.clone();task.isolation=child.isolated;
        // A linked computer's role may have picked another harness than the one asked with.
        if let Some(harness)=child.harness_id { task.harness_id=harness; }
        if let Some(computer)=task.computer.as_mut() { computer.id=child.computer_id.unwrap_or_else(||computer.id.clone());computer.name=child.computer_name.unwrap_or_else(||computer.name.clone());computer.remote_task=child.remote_task_id; }
        self.ledger.tasks[0] = task.clone(); self.persist().await?;

        let mut settled = self.host.subscribe_settled(&child.chat_id).await.ok();

        let initial = settled.as_ref().and_then(|receiver| receiver.borrow().to_owned());
        if initial.is_none() && settled.is_some() {
            let _ = settled.as_mut().expect("checked receiver").has_changed();
        }
        if child.initial_send
            && let Err(error) = self.host.send(&child.chat_id, &self.briefed(&id, &request.brief)).await {
            // Nothing will run in that chat, so the task must not stay live and count against the limits. The caller is told here.
            self.fail_unsent(&id, &error.message).await?;
            return Err(OrchestrationError::new("send_failed", error.message));
        }

        if settled.is_some() {
            let update = settled.as_mut().expect("subscribed").changed();
            let _ = tokio::time::timeout(Duration::ZERO, update).await;
        }

        let after = settled.as_ref().and_then(|receiver| receiver.borrow().clone());
        if let Some(outcome) = after {
            self.settle(&id, outcome.outcome(), None, None).await?;
        }
        self.persist().await?;
        Ok(SpawnResult::from_task(self.ledger.task(&id).expect("task persisted"), false))
    }

    /// Adopt a target-side local chat already opened by the local host. It remains an ordinary
    /// harness-owned session, and the engine still owns its report and durable task record.
    pub async fn spawn_linked(&mut self,caller:CallContext,request:&DelegateRequest,child:ChildHandle,origin:String)->Result<SpawnResult,OrchestrationError>{
        if let Some(request_id)=&request.client_request_id
            && let Some(task)=self.caller_owned_tasks(&caller).into_iter().find(|task|task.client_request_id.as_ref()==Some(request_id)&&task.computer.as_ref().is_some_and(|computer|computer.owns_link_origin(&origin))) {
            return Ok(SpawnResult::from_task(task,true));
        }
        let mut launch=ChildLaunch::new(caller.harness_id.clone(),&caller.workspace_path,caller.clone());
        launch.harness_id=child.harness_id.clone().unwrap_or_else(||caller.harness_id.clone());
        launch.model=request.model.clone();launch.thinking_level=request.thinking_level.clone();launch.read_only=request.access==Some(crate::Access::ReadOnly);launch.isolation=request.isolation.unwrap_or_default();launch.client_request_id=request.client_request_id.clone();launch.remaining_depth=self.budget(&caller).checked_sub(caller.depth).ok_or_else(||OrchestrationError::new("max_depth","The linked delegation budget is exhausted"))?;launch.role=request.role.clone();launch.link_origin=request.link_origin.clone();
        let id=crate::ids::generate().map_err(|error|OrchestrationError::new("id_failed",error.to_string()))?;
        let task=StoredTask{id:id.clone(),parent_chat_id:caller.chat_id.clone(),child_chat_id:Some(child.chat_id.clone()),model:request.model.clone(),title:request.title.clone().or_else(||crate::first_line(&request.brief,120)).unwrap_or_else(||"Delegated task".into()),harness_id:child.harness_id.clone().unwrap_or_else(||caller.harness_id.clone()),role:request.role.clone().unwrap_or_default(),profile:None,depth:caller.depth+1,state:crate::TaskState::Working,outcome:None,created_at:request.now,ended_at:None,activity:None,result:None,asking:None,workspace_path:caller.workspace_path.clone(),parent_title:caller.title.clone(),parent_session_id:caller.session_id.clone(),child_session_id:child.session_id.clone(),generation:0,cancel_requested_at:None,completion_group:None,notify:crate::Notify::None,client_request_id:request.client_request_id.clone(),wake:Default::default(),isolation:child.isolated.clone(),scope:scoped(request,&caller.workspace_path,&id),computer:Some(crate::types::TaskComputer{id:origin.clone(),name:"Leader".into(),folder:None,remote_task:Some(id.to_string()),link_origin:Some(origin)}),bot:None,access:request.access,role_id:request.role.as_ref().and_then(|role|crate::RoleId::parse(role).ok()),replaces:None};
        self.ledger.tasks.insert(0,task);self.ledger.runtime.launches.insert(id.clone(),launch);self.persist().await?;
        // The host watch already spans the first send; retain it before letting the child run.
        let settled=self.host.subscribe_settled(&child.chat_id).await.ok();
        if child.initial_send && !request.brief.is_empty() && let Err(error)=self.host.send(&child.chat_id,&self.briefed(&id,&request.brief)).await {
            self.fail_unsent(&id,&error.message).await?;
            return Err(error);
        }
        if let Some(receiver)=settled.as_ref() && let Some(outcome)={*receiver.borrow()} {self.settle(&id,outcome.outcome(),None,None).await?;}
        self.persist().await?;
        Ok(SpawnResult::from_task(self.ledger.task(&id).expect("target task stored"),false))
    }

    /// The brief as its worker reads it: a scoped one ends with the assignment contract, and markers in the caller's own words are quoted.
    fn briefed(&self, id: &TaskId, brief: &str) -> String {
        match self.ledger.task(id).and_then(|task| task.scope.as_ref()).filter(|scope| !scope.globs.is_empty()) {
            Some(scope) => format!("{}\n\n{}", crate::scope::escape_markers(brief), crate::scope::assignment_envelope(scope)),
            None => brief.into(),
        }
    }
    /// A brief its chat refused: the task is over before it began, and no report is owed for it.
    async fn fail_unsent(&mut self, id: &TaskId, message: &str) -> Result<(), OrchestrationError> {
        if let Some(task) = self.ledger.task_mut(id) { task.notify = crate::Notify::None; }
        self.settle(id, TaskOutcome::Failed, Some(message.into()), None).await.map(|_| ())
    }
    pub async fn settle(&mut self, id: &TaskId, outcome: TaskOutcome, error: Option<String>, report: Option<AssembledReport>) -> Result<StoredTask, OrchestrationError> {
        let error_text = error;
        let items;
        {
            let task = self.ledger.task_mut(id).ok_or_else(|| OrchestrationError::new("unknown_task", id.to_string()))?;
            if task.state == crate::TaskState::ResultAvailable { return Ok(task.clone()); }
            items = if let Some(child) = &task.child_chat_id { self.host.items(child).await.unwrap_or_default() } else { Vec::new() };
            let assembled = report.unwrap_or_else(|| crate::results::assemble_report(&items));
            // The session names itself once the harness is up, often after the task was recorded.
            let usage = task.child_chat_id.as_ref().and_then(|child| self.host.usage(child));
            if let Some(session) = task.child_chat_id.as_ref().and_then(|child| self.host.session_of(child)) { task.child_session_id = Some(session); }
            task.state = crate::TaskState::ResultAvailable; task.outcome = Some(outcome); task.ended_at = Some(now_ms().max(task.created_at + 1)); task.activity = None; task.asking = None;
            task.result = Some(crate::TaskResult { final_text: assembled.text, source_chars: Some(assembled.source_chars), omitted_chars: Some(assembled.omitted_chars), error: error_text.map(|error| error.chars().take(500).collect()), usage });
            if outcome == TaskOutcome::Cancelled { task.wake.skipped = Some("cancelled by the parent".into()); }
            else if task.notify == crate::Notify::Wake { task.wake.pending_since = Some(task.ended_at.unwrap_or(task.created_at)); }
        }
        let task = self.ledger.task(id).cloned().ok_or_else(|| OrchestrationError::new("unknown_task", id.to_string()))?;
        if outcome != TaskOutcome::Cancelled && task.notify == crate::Notify::Wake { self.queue_wake(&task); }
        self.persist().await?; Ok(task)
    }
    /// Whether another agent may take this task's work over. A worker that could write in the shared project may have
    /// left it half changed, and nothing can tell: running the same work again there could undo or double it.
    pub fn may_replace(&self, caller: &CallContext, id: &TaskId) -> Result<(), OrchestrationError> {
        let task = self.owned_task(caller, id)?;
        if task.replaces.is_some() || self.ledger.tasks.iter().any(|other| other.replaces.as_ref() == Some(id)) {
            return Err(OrchestrationError::new("already_replaced", format!("Task {id}'s work was already handed over once; report what went wrong to the person instead of handing it on again")));
        }
        if task.access != Some(crate::Access::ReadOnly) && task.isolation.is_none() {
            return Err(OrchestrationError::new("unsafe_replace", format!("Task {id} can write in the shared project, so it may have left changes there. Stop it with task_cancel, read it with thread_read, check the working tree, then delegate what is left as a new task")));
        }
        Ok(())
    }
    /// Stop a task so the launch in `request` can take its slot. Refused before anything stops when that launch would be.
    pub async fn take_over(&mut self, caller: &CallContext, id: &TaskId, role: Option<&crate::roles::DelegationRole>) -> Result<(), OrchestrationError> {
        self.may_replace(caller, id)?;
        let state = self.ledger.task(id).map(|task| task.state);
        // Counted as if the old task had already freed its slot, or a full house could never hand work over.
        if let Some(task) = self.ledger.task_mut(id) { task.state = crate::TaskState::ResultAvailable; }
        let admitted = self.admit(caller, role, None);
        if let (Some(task), Some(state)) = (self.ledger.task_mut(id), state) { task.state = state; }
        admitted?;
        self.cancel(caller, id).await?;
        self.consume(std::slice::from_ref(id)).await
    }
    pub async fn cancel(&mut self, caller: &CallContext, id: &TaskId) -> Result<StoredTask, OrchestrationError> {
        let existing = self.ledger.task(id).cloned().ok_or_else(|| OrchestrationError::new("unknown_task", id.to_string()))?;
        if existing.parent_chat_id != caller.chat_id && !(caller.session_id.is_some() && existing.parent_session_id == caller.session_id) { return Err(OrchestrationError::new("not_your_task", "Task belongs to another chat")); }
        if existing.state == crate::TaskState::ResultAvailable { return Ok(existing); }
        self.stop(id, TaskOutcome::Cancelled, "Cancelled by the parent").await
    }
    /// Stop one task's whole subtree: what its chat started goes first, deepest first, then its own chat.
    pub async fn stop(&mut self, id: &TaskId, outcome: TaskOutcome, reason: &str) -> Result<StoredTask, OrchestrationError> {
        for below in self.live_below(id, 0) {
            if let Some(child) = self.ledger.task(&below).and_then(|task| task.child_chat_id.clone()) { let _ = self.host.interrupt(&child).await; }
            self.settle(&below, TaskOutcome::Cancelled, Some("Cancelled by the parent".into()), None).await?;
        }
        if let Some(child) = self.ledger.task(id).and_then(|task| task.child_chat_id.clone()) { self.host.interrupt(&child).await?; }
        self.settle(id, outcome, Some(reason.into()), None).await
    }
    /// The live tasks the given task's chat started, and theirs, deepest first.
    fn live_below(&self, id: &TaskId, depth: u32) -> Vec<TaskId> {
        // The walk stops where no delegate can exist, so a corrupted record cannot make it recurse for ever.
        let Some(task) = self.ledger.task(id).filter(|_| depth < 8) else { return Vec::new() };
        let mut found = Vec::new();
        for below in self.live_under(task) { found.extend(self.live_below(&below, depth + 1)); found.push(below); }
        found
    }
    /// The live tasks started from this task's own chat, one level down.
    pub fn live_under(&self, task: &StoredTask) -> Vec<TaskId> {
        self.ledger.tasks.iter().filter(|below| below.id != task.id && below.state.is_live()
            && (task.child_chat_id.as_ref() == Some(&below.parent_chat_id) || (task.child_session_id.is_some() && task.child_session_id == below.parent_session_id)))
            .map(|below| below.id.clone()).collect()
    }
    pub async fn read(&mut self, caller: &CallContext, id: &TaskId, offset: usize, limit: Option<usize>) -> Result<crate::results::ResultPage, OrchestrationError> {
        let task = self.ledger.task(id).ok_or_else(|| OrchestrationError::new("unknown_task", id.to_string()))?;
        if task.parent_chat_id != caller.chat_id && !(caller.session_id.is_some() && task.parent_session_id == caller.session_id) { return Err(OrchestrationError::new("not_your_task", "Task belongs to another chat")); }
        let result = task.result.as_ref().ok_or_else(|| OrchestrationError::new("task_not_finished", "No final result is available yet"))?;
        let page = crate::results::read_result(id, result, offset, limit);
        if page.returned_final_result() { self.mark_read(id).await?; }
        Ok(page)
    }
    pub fn status(&self, caller: &CallContext) -> Vec<DelegatedTaskView> { self.ledger.tasks.iter().filter(|task| task.parent_chat_id == caller.chat_id).map(StoredTask::view).collect() }
    pub fn wait(&mut self, caller: &CallContext, turn: impl Into<String>, ids: &[TaskId], wait_ms: u64) -> Result<Vec<DelegatedTaskView>, OrchestrationError> {
        let turn = turn.into();
        let mut tasks = Vec::with_capacity(ids.len());
        for id in ids { tasks.push(self.owned_task(caller, id)?.clone()); }
        let observations = tasks.iter().map(|task| crate::wait::WaitObservation { state: task.state, generation: task.generation, revision: task.ended_at.unwrap_or(task.created_at).max(0) as u64 }).collect::<Vec<_>>();
        crate::wait::observe_wait(&mut self.ledger.runtime.waits, crate::wait::WaitKey::new(caller, turn, ids.to_vec()), wait_ms, &observations).map_err(|error| OrchestrationError::new(error.code(), error.to_string()))?;
        Ok(tasks.iter().map(StoredTask::view).collect())
    }
    /// Continue the same ordinary child, including a completed generation. No native session
    /// id is taken from the arguments or matched loosely; the stored child chat is authoritative.
    pub async fn thread_send(&mut self, caller: &CallContext, id: &TaskId, text: &str, now: i64) -> Result<DelegatedTaskView, OrchestrationError> {
        let task = self.owned_task(caller, id)?.clone();
        let Some(child) = task.child_chat_id.clone() else { return Err(OrchestrationError::new("task_not_running", format!("Task {id}'s chat is closed; its session can be resumed as an ordinary chat, but nothing is listening now"))); };
        self.host.send(&child, text).await.map_err(|error| OrchestrationError::new("cannot_send", format!("Task {id}'s chat refused the message: {}", error.message)))?;
        if let Some(task) = self.ledger.task_mut(id) {
            if task.state == crate::TaskState::ResultAvailable {
                task.generation += 1; task.state = crate::TaskState::Working; task.outcome = None; task.ended_at = None;
                task.asking = None; task.activity = None; task.result = None; task.cancel_requested_at = None;
                task.wake = Default::default(); task.created_at = task.created_at.max(now);
                // A report still queued is about the answer this message replaces.
                self.drop_wakes(std::slice::from_ref(id));
            }
        }
        self.persist().await?;
        Ok(self.owned_task(caller, id)?.view())
    }
    /// Read the completed response by character offsets. `before` and `limit` retain the older
    /// transcript argument names as aliases; when offset is present it wins, with no second read.
    pub async fn thread_read(&mut self, caller: &CallContext, id: &TaskId, offset: Option<usize>, before: Option<usize>, limit: Option<usize>) -> Result<crate::results::ResultPage, OrchestrationError> {
        let offset = offset.unwrap_or(before.unwrap_or(0));
        self.read(caller, id, offset, limit).await
    }
    pub fn resolve_task_id(&self, caller: &CallContext, prefix: &str) -> Result<TaskId, OrchestrationError> {
        let known = self.caller_owned_tasks(caller).iter().map(|task| KnownTask { id: task.id.clone(), title: task.title.clone(), state: task.state }).collect::<Vec<_>>();
        crate::ids::resolve_for_caller(prefix, &known).map_err(|error| OrchestrationError::new("unknown_task", error.message()))
    }
    pub fn owned_task(&self, caller: &CallContext, id: &TaskId) -> Result<&StoredTask, OrchestrationError> {
        let task = self.ledger.task(id).ok_or_else(|| OrchestrationError::new("unknown_task", format!("Unknown task {id}")))?;
        if task.parent_chat_id != caller.chat_id && !(caller.session_id.is_some() && task.parent_session_id == caller.session_id) { return Err(OrchestrationError::new("not_your_task", "Task belongs to another chat")); }
        Ok(task)
    }
    pub fn task_by_child(&self, child: &ChatId) -> Option<&StoredTask> {
        self.ledger.tasks.iter().find(|task| task.child_chat_id.as_ref() == Some(child))
    }
    /// Every task this caller may recover, by chat or its native session.
    pub fn caller_owned_tasks(&self, caller: &CallContext) -> Vec<&StoredTask> {
        self.ledger.tasks.iter().filter(|task| task.parent_chat_id == caller.chat_id || (task.parent_session_id.is_some() && task.parent_session_id == caller.session_id)).collect()
    }
    fn queue_wake(&mut self, task: &StoredTask) {
        let key = task.completion_group.clone();
        let parent = self.ledger.runtime.launches.get(&task.id).map(|launch| {
            let mut parent=launch.parent_chat_id.clone();
            parent.depth=task.depth.saturating_sub(1);
            parent
        }).unwrap_or_else(|| CallContext { chat_id: task.parent_chat_id.clone(), session_id: task.parent_session_id.clone(), harness_id: task.harness_id.clone(), workspace_path: task.workspace_path.clone(), title: task.parent_title.clone(), depth: task.depth.saturating_sub(1), link_origin: false, remaining_depth: None });
        // Only a named group waits for its other members: an ordinary task's report is its own.
        let place = self.ledger.runtime.groups.iter().position(|group| if key.is_some() { group.parent.chat_id == task.parent_chat_id && group.key == key } else { group.key.is_none() && group.members.contains_key(&task.id) });
        let index = place.unwrap_or_else(|| {
            self.ledger.runtime.groups.push(WakeGroup { id: format!("wake-{}", task.id), parent, key, members: BTreeMap::new(), generation_seen: task.generation, dispatched: false, sends: 0 });
            self.ledger.runtime.groups.len() - 1
        });
        self.ledger.runtime.groups[index].members.insert(task.id.clone(), WakeMember { task_id: task.id.clone(), generation: task.generation, snapshot: task.clone(), delivered: false });
    }
    /// Send what is owed: every report that is ready for one parent leaves as one prompt.
    pub fn flush_wakes(&mut self) -> Result<usize, OrchestrationError> {
        let mut parents = Vec::<(String, Vec<WakeGroup>)>::new();
        for group in &self.ledger.runtime.groups {
            // Somebody waiting for one of them is about to be answered with it.
            if group.dispatched || !self.group_ready(group) || group.members.keys().any(|id| self.parked.holds(id)) { continue; }
            let key = parent_key(&group.parent.chat_id, group.parent.session_id.as_ref());
            match parents.iter_mut().find(|(known, _)| *known == key) { Some((_, groups)) => groups.push(group.clone()), None => parents.push((key, vec![group.clone()])) }
        }
        let mut count = 0;
        for (key, groups) in parents {
            let tasks = groups.iter().flat_map(|group| group.members.values().map(|member| member.snapshot.clone())).collect::<Vec<_>>();
            if tasks.is_empty() { continue; }
            let ids = tasks.iter().map(|task| task.id.clone()).collect::<Vec<_>>();
            // Asked here, at the one place a report leaves: one queued before the switch was turned off is not sent after.
            if !self.limits.wake_parents { self.skip_wakes(&ids, "wakes are off"); continue; }
            let recent = self.wake_times.entry(key).or_default();
            recent.retain(|at| now_ms() - at < 3_600_000);
            if recent.len() >= self.limits.max_wakes_per_hour as usize { self.skip_wakes(&ids, "wake budget used up"); continue; }
            let now = tasks.iter().map(|task| task.ended_at.unwrap_or(task.created_at)).max().unwrap_or(0);
            let report = crate::wake::wake_report(&tasks, now);
            if report.delivered.is_empty() {
                continue;
            }
            // Delivery is confirmed by the adapter; queueing it consumes nothing. What did not fit stays queued for the next prompt.
            let sent = report.delivered.iter().cloned().collect::<Vec<_>>();
            for group in groups.iter().filter(|group| group.members.keys().any(|id| sent.contains(id))) {
                if let Some(group) = self.ledger.runtime.groups.iter_mut().find(|candidate| candidate.id == group.id) { group.sends += 1; group.dispatched = true; }
            }
            self.effects.push(Effect::Wake { parent: groups[0].parent.clone(), text: report.text, task_ids: sent });
            count += 1;
        }
        // Queued groups stay durable until the live adapter confirms their ordinary sends.
        Ok(count)
    }
    pub fn take_effects(&mut self) -> Vec<Effect> { std::mem::take(&mut self.effects) }

    fn group_ready(&self, group: &WakeGroup) -> bool { group.key.is_none() || self.ledger.tasks.iter().filter(|task| task.parent_chat_id == group.parent.chat_id && task.completion_group == group.key).all(|task| task.state == crate::TaskState::ResultAvailable) }
    async fn mark_read(&mut self, id: &TaskId) -> Result<(), OrchestrationError> {
        if let Some(task) = self.ledger.task_mut(id) { task.wake.pending_since = None; task.wake.delivered_at = Some(now_ms()); }
        // A group whose other reports are on their way stays marked as sent.
        for group in &mut self.ledger.runtime.groups { group.members.remove(id); }
        self.ledger.runtime.groups.retain(|group| !group.members.is_empty());
        self.persist().await
    }
    /// Persist one caller-visible lifecycle mutation. The pure store remains the single writer.
    pub async fn save(&mut self) -> Result<(), OrchestrationError> { self.persist().await }
    async fn persist(&mut self) -> Result<(), OrchestrationError> {
        let saved = self.store_snapshot().await.map_err(OrchestrationError::from);
        self.changed.notify_waiters();
        saved
    }
    async fn store_snapshot(&mut self) -> Result<(), crate::store::StoreError> {
        self.store.save(crate::store::Snapshot { schema_version: self.ledger.schema_version, revision: self.ledger.revision, tasks: &self.ledger.tasks, runtime: Some(&self.ledger.runtime) }).await
    }
    pub async fn recover(&mut self) -> Result<(), OrchestrationError> {
        let now = now_ms();
        let mut owed = Vec::new();
        for task in &mut self.ledger.tasks {
            if task.state.is_live() && task.computer.is_none() {
                task.state = crate::TaskState::ResultAvailable; task.outcome = Some(TaskOutcome::Interrupted); task.ended_at = Some(now.max(task.created_at + 1));
                task.result = Some(crate::TaskResult { final_text: String::new(), source_chars: Some(0), omitted_chars: Some(0), error: Some("the server restarted before this task settled".into()), usage: None });
                task.asking = None; task.activity = None;
                owed.push(task.clone());
            } else if task.state == crate::TaskState::ResultAvailable && task.wake.pending_since.is_some() && task.wake.delivered_at.is_none() && task.wake.skipped.is_none() {
                owed.push(task.clone());
            }
        }
        self.ledger.runtime.groups.clear();
        for task in owed {
            if task.notify == crate::Notify::Wake && task.outcome != Some(TaskOutcome::Cancelled) {
                let stored = self.ledger.task_mut(&task.id).expect("saved interrupted task");
                stored.wake.pending_since = task.wake.pending_since.or(task.ended_at);
                let task = stored.clone();
                self.queue_wake(&task);
            }
        }
        self.recovery_budgets();
        self.flush_wakes()?;
        self.persist().await
    }
    fn recovery_budgets(&mut self) {
        for task in &mut self.ledger.tasks {
            if task.computer.is_none() { continue; }
            task.activity=Some("Reconnecting to the linked computer".into());
            if let Some(launch)=self.ledger.runtime.launches.get_mut(&task.id) { launch.client_request_id=launch.client_request_id.clone().or(task.client_request_id.clone()); }
        }
    }
}
/// The write scope a request asks for, with the task's own scratch folder beside its globs.
fn scoped(request: &DelegateRequest, workspace_path: &str, id: &TaskId) -> Option<crate::TaskScope> {
    request.write_scope.as_ref().map(|scope| crate::TaskScope { globs: scope.globs.clone(), scratch_dir: Some(crate::scope::scratch_dir_for(workspace_path, id.as_str()).to_string_lossy().into()), ..scope.clone() })
}
/// Whom a report belongs to: the native session when there is one, since its chat may be reopened under another id.
fn parent_key(chat: &ChatId, session: Option<&SessionId>) -> String { session.map_or_else(|| format!("c:{chat}"), |session| format!("s:{session}")) }

#[derive(Debug, Clone)]
pub struct SpawnResult { pub task: DelegatedTaskView, pub deduplicated: bool }
impl SpawnResult { fn from_task(task: &StoredTask, deduplicated: bool) -> Self { Self { task: task.view(), deduplicated } } }

#[derive(Debug, Clone, Default, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DelegateRequest {
    pub brief: String,
    #[serde(default)] pub title: Option<String>,
    #[serde(default)] pub harness: Option<HarnessId>,
    #[serde(default)] pub model: Option<String>,
    #[serde(default)] pub thinking_level: Option<String>,
    #[serde(default)] pub role: Option<String>,
    #[serde(default)] pub access: Option<crate::Access>,
    #[serde(default)] pub isolation: Option<crate::Isolation>,
    #[serde(default)] pub write_scope: Option<crate::TaskScope>,
    #[serde(default)] pub client_request_id: Option<RequestId>,
    #[serde(default)] pub completion_group: Option<String>,
    #[serde(default)] pub notify: Option<crate::Notify>,
    #[serde(default)] pub now: i64,
    /// Internal target-only lineage, never accepted from a model's tool arguments.
    #[serde(default)] pub link_origin: Option<String>,
    #[serde(default)] pub computer: Option<String>,
    #[serde(default)] pub folder: Option<String>,
    /// Only for a linked computer: `role` was named alone, so that computer's saved role decides the rest.
    #[serde(default)] pub role_decides: bool,
    /// The mode the child opens in. None lets the host pick the one that asks nobody.
    #[serde(default)] pub permission_mode: Option<String>,
    /// The saved bot or shared profile it answers as.
    #[serde(default)] pub profile: Option<String>,
    /// Another open project to work in, not the caller's own.
    #[serde(default)] pub workspace_path: Option<String>,
    /// The task whose work this one takes over; `take_over` stopped it first.
    #[serde(default)] pub replaces: Option<TaskId>,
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
    pub isolation:crate::Isolation,
    pub read_only: bool,
    pub delegated: bool,
    pub parent_chat_id: CallContext,
    pub client_request_id: Option<crate::RequestId>,
    /// Internal lineage for a task received by this target computer.
    #[serde(default)] pub link_origin: Option<String>,
    /// The caller's requested target folder, not the local parent's project path.
    #[serde(default)] pub target_folder: Option<String>,
    /// The remote adapter's task.open brief; not inherited by a local child.
    #[serde(default)] pub remote_brief: Option<String>,
    /// The number of local descendants still permitted below this child, across one link hop.
    pub remaining_depth: u32,
    pub role: Option<String>,
    /// Only a linked launch carries it: see `DelegateRequest::role_decides`.
    #[serde(default)] pub role_decides: bool,
    /// Only a linked task carries scope over the wire; local launch scope uses the engine ledger.
    #[serde(default)] pub write_scope: Option<Vec<String>>,
    /// Graph limits are coordinated by awui-http; the transport does not widen them on restart.
    #[serde(default)] pub remaining_depth_graph: Option<u32>,
    /// The selected linked computer, serialized only for durable reattachment.
    #[serde(default)]
    pub computer: Option<String>,
    #[serde(default)] pub bot: Option<String>,
    #[serde(default)] pub permission_mode: Option<String>,
}
impl ChildLaunch {
    pub fn new(harness_id: HarnessId, workspace_path: impl Into<String>, parent: CallContext) -> Self {
        Self { harness_id, workspace_path: workspace_path.into(), model: None, thinking_level: None, read_only: false,isolation:crate::Isolation::None, delegated: true, parent_chat_id: parent, client_request_id: None, link_origin: None, target_folder: None, remote_brief: None, remaining_depth: 0, role: None, role_decides: false, write_scope: None, remaining_depth_graph: None, computer: None, bot: None, permission_mode: None }
    }
}

/// A spawned ordinary chat. The server owns the underlying native session; this is only
/// its orchestration-owned handle. `session_id` survives a close or reopen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChildHandle {
    pub chat_id: ChildChatId,
    pub isolated: Option<crate::WorktreeIsolation>,
    pub session_id: Option<SessionId>,
    /// Whether the engine must deliver the brief after spawning. Remote open delivers it itself.
    pub initial_send: bool,
    /// Resolved by a remote host; local hosts leave these absent.
    pub computer_id: Option<String>,
    pub computer_name: Option<String>,
    pub remote_task_id: Option<String>,
    /// Target-side adoption uses the actual selected target harness, not a caller-provided default.
    pub harness_id: Option<HarnessId>,
}

/// The small chat service needed by the orchestrator. The implementing adapter subscribes
/// before it prompts, so a fake that settles inside `send` still returns one true result.
pub trait ChatHost: Send + Sync + 'static {
    /// The live adapter must never silently downgrade a read-only launch to write access.
    fn supports_read_only_open(&self, harness_id: &HarnessId) -> bool { let _ = harness_id; true }
    fn spawn(&self, launch: ChildLaunch) -> HostFuture<'_, ChildHandle>;
    fn send(&self, child: &ChildChatId, prompt: &str) -> HostFuture<'_, ()>;
    fn interrupt(&self, child: &ChildChatId) -> HostFuture<'_, ()>;
    fn items(&self, child: &ChildChatId) -> HostFuture<'_, Vec<ChildItem>>;
    /// What the child's chat has spent, as its harness reports it.
    fn usage(&self, child: &ChildChatId) -> Option<serde_json::Value> { let _ = child; None }
    /// The child's native session, once its harness has named it.
    fn session_of(&self, child: &ChildChatId) -> Option<SessionId> { let _ = child; None }
    /// A receiver yields only settled outcomes (never mere idle/message-end events).
    /// A closed channel is an adapter failure, not a successful child settle. A host that watches its children
    /// itself refuses the subscription, and settles each task when its own watch sees the work is over.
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
fn remote_send(host:&std::sync::Arc<dyn RemoteHost>,child:&ChatId,prompt:&str)->HostFuture<'static,()> {
    Box::pin({let host=host.clone();let child=child.clone();let prompt=prompt.to_string();async move {host.send(&child,&prompt).await}})
}
fn remote_interrupt(host:&std::sync::Arc<dyn RemoteHost>,child:&ChatId)->HostFuture<'static,()> {
    Box::pin({let host=host.clone();let child=child.clone();async move {host.interrupt(&child).await}})
}
fn remote_items(host:&std::sync::Arc<dyn RemoteHost>,child:&ChatId)->HostFuture<'static,Vec<ChildItem>> {
    Box::pin({let host=host.clone();let child=child.clone();async move {host.items(&child).await}})
}
fn remote_subscribe(host:&std::sync::Arc<dyn RemoteHost>,child:&ChatId)->HostFuture<'static,watch::Receiver<Option<ChildSettled>>> {
    Box::pin({let host=host.clone();let child=child.clone();async move {host.subscribe_settled(&child).await}})
}

impl ChildSettled {
    pub fn outcome(self) -> crate::TaskOutcome {
        match self { Self::Done => crate::TaskOutcome::Done, Self::Failed | Self::Closed => crate::TaskOutcome::Failed }
    }
}

/// A transport-independent router. awui-http supplies the remote implementation without
/// coupling this crate to link RPC or HTTP. Once a remote child has a chat id, it behaves
/// like any other child for sends, cancellation, result reads, and settlement.
pub struct HostRouter<L> {
    local: L,
    remotes: std::sync::Arc<std::sync::RwLock<std::collections::BTreeMap<String, std::sync::Arc<dyn RemoteHost>>>>,
}
impl<L: Clone> Clone for HostRouter<L> {
    fn clone(&self)->Self{Self{local:self.local.clone(),remotes:self.remotes.clone()}}
}
impl<L: Clone> HostRouter<L> {
    pub fn new(local: L) -> Self { Self { local, remotes: Default::default() } }
    pub fn insert(&self, id: String, remote: std::sync::Arc<dyn RemoteHost>) { self.remotes.write().unwrap_or_else(|error|error.into_inner()).insert(id,remote); }
    pub fn local(&self)->&L {&self.local}
    pub fn select_computer_public(&self,name:&str)->Result<std::sync::Arc<dyn RemoteHost>,OrchestrationError>{self.select_computer(name)}
    fn select_computer(&self, name: &str) -> Result<std::sync::Arc<dyn RemoteHost>, OrchestrationError> {
        let remotes=self.remotes.read().unwrap_or_else(|error|error.into_inner());
        remotes.values().find(|host| host.matches_name(name)).cloned().ok_or_else(||OrchestrationError::new("unknown_computer", format!("Unknown linked computer {name}. Linked computers: {}", remotes.values().map(|host|host.name()).collect::<Vec<_>>().join(", "))))
    }
    fn host_for(&self,child:&ChatId)->Option<std::sync::Arc<dyn RemoteHost>> {self.remotes.read().ok().and_then(|remotes|remotes.values().find(|host|host.owns(child)).cloned())}
}
impl<L: Clone + ChatHost> ChatHost for HostRouter<L> {
    fn supports_read_only_open(&self, harness_id:&HarnessId)->bool { self.local.supports_read_only_open(harness_id) }
    fn spawn(&self, mut launch:ChildLaunch)->HostFuture<'_,ChildHandle> {
        let computer=launch.computer.take();
        Box::pin(async move {
            if let Some(computer)=computer {
                let host=self.select_computer(&computer)?;
                host.spawn(launch).await
            } else { self.local.spawn(launch).await }
        })
    }
    fn send(&self,child:&ChatId,prompt:&str)->HostFuture<'_,()> {
        if let Some(host)=self.host_for(child) {remote_send(&host,child,prompt)} else {self.local.send(child,prompt)}
    }
    fn interrupt(&self,child:&ChatId)->HostFuture<'_,()> {
        if let Some(host)=self.host_for(child) {remote_interrupt(&host,child)} else {self.local.interrupt(child)}
    }
    fn items(&self,child:&ChatId)->HostFuture<'_,Vec<ChildItem>> {
        if let Some(host)=self.host_for(child) {remote_items(&host,child)} else {self.local.items(child)}
    }
    fn subscribe_settled(&self,child:&ChatId)->HostFuture<'_,watch::Receiver<Option<ChildSettled>>> {
        if let Some(host)=self.host_for(child) {remote_subscribe(&host,child)} else {self.local.subscribe_settled(child)}
    }
    fn usage(&self,child:&ChatId)->Option<serde_json::Value> { if self.host_for(child).is_some() {None} else {self.local.usage(child)} }
    fn session_of(&self,child:&ChatId)->Option<SessionId> { if self.host_for(child).is_some() {None} else {self.local.session_of(child)} }
}

/// A remote host is semantically a second ChatHost selected for one launch. Its remote
/// operations remain behind the same boundary, so the engine cannot bypass target authorization.
pub trait RemoteHost: Send + Sync + 'static {
    fn matches_name(&self,name:&str)->bool;
    fn name(&self)->String;
    fn owns(&self,child:&ChatId)->bool;
    fn supports_read_only_open(&self,harness:&HarnessId)->bool;
    fn spawn(&self,launch:ChildLaunch)->HostFuture<'_,ChildHandle>;
    fn send(&self,child:&ChatId,prompt:&str)->HostFuture<'_,()>;
    fn interrupt(&self,child:&ChatId)->HostFuture<'_,()>;
    fn items(&self,child:&ChatId)->HostFuture<'_,Vec<ChildItem>>;
    fn subscribe_settled(&self,child:&ChatId)->HostFuture<'_,watch::Receiver<Option<ChildSettled>>>;
    fn computer_id(&self,child:&ChatId)->Option<String>;
    fn computer_name(&self,child:&ChatId)->Option<String>;
    fn remote_task(&self,child:&ChatId)->Option<String>;
    fn activity_text(&self)->Option<String>;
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
