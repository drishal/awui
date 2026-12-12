//! Real peer-owned chats for the mesh task-host surface.
//!
//! Open reserves capacity before its first await and holds the admission gate
//! through commit. A cancelled or failed opening removes its private task and
//! real Chat. The recording adapter serializes and retains actual Rust harness
//! events, then forwards each one to the ordinary chat pump exactly once.
//! Replay and live subscription share a lock, so a new event cannot slip
//! between the two. Transport, replay history on the wire, and HTTP stay out.

use std::{
    collections::{HashMap, VecDeque},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use awui_core::workspaces::{WorkspaceInfo, workspace_id};
use awui_harness::{
    chats::{Chat, Chats, Status},
    types::{Adapter, Capabilities, HarnessEvent, LiveChat, OpenChat},
};
use serde_json::{Value, json};
use tokio::sync::{Mutex as AsyncMutex, broadcast, mpsc};

use crate::{
    host::Discovery,
    policy::{CEILINGS, Policy, RootResolution, resolve_in_roots},
    rpc::MeshError,
    task_host::{RING_MAX_BYTES, RING_MAX_EVENTS},
};

const MAX_TASKS: usize = 512;
const MAX_OPEN_KEYS: usize = 512;
const MAX_PROMPT_BYTES: usize = 1024 * 1024;
const EVENT_CHANNEL: usize = 1024;

/// A target-open request after the coordinator's policy and harness checks.
#[derive(Debug, Clone)]
pub struct TaskOpenRequest {
    pub client_request_id: String,
    pub harness: String,
    pub cwd: String,
    pub ceiling: String,
    pub max_tasks: usize,
    /// Only these two composer options cross the mesh; permissions stay local.
    pub model: Option<String>,
    pub thinking_level: Option<String>,
}

/// The same task id and live session returned on a retry through another link.
#[derive(Debug, Clone)]
pub struct OpenedTask {
    pub remote_task_id: String,
    pub config: Value,
    pub native_id: Option<String>,
}

/// One actual Rust harness event on the task's ordered stream.
#[derive(Debug, Clone)]
pub struct TaskEvent {
    pub seq: u64,
    pub event: HarnessEvent,
}

/// A bounded recording. It is not a second reduction of the harness transcript.
#[derive(Debug, Clone)]
pub struct Recording {
    pub events: Vec<TaskEvent>,
    pub bytes: usize,
    /// Sequence of the last recorded event, including live-only oversized events.
    pub next_seq: u64,
}

impl Recording {
    /// The serialized task-event envelopes, including the envelope's task id.
    pub fn payload_json(&self, remote_task_id: &str) -> Result<Vec<Value>, serde_json::Error> {
        self.events.iter().map(|event| task_event_json(remote_task_id, event)).collect()
    }
}

/// Replay and the live tail at one event cursor. `replay` has no duplicate of
/// any live event; `recv` also filters the overlap when a caller streams it.
pub struct Subscription {
    pub replay: Recording,
    pub after_seq: u64,
    pub gap: bool,
    live: broadcast::Receiver<TaskEvent>,
}

impl Subscription {
    pub async fn recv(&mut self) -> Result<TaskEvent, broadcast::error::RecvError> {
        loop {
            let event = self.live.recv().await?;
            if event.seq > self.after_seq { return Ok(event); }
        }
    }

    pub fn try_recv(&mut self) -> Result<TaskEvent, broadcast::error::TryRecvError> {
        loop {
            let event = self.live.try_recv()?;
            if event.seq > self.after_seq { return Ok(event); }
        }
    }
}

/// One peer's bounded listing: metadata, not a transcript or native id.
#[derive(Debug, Clone)]
pub struct TaskEntry {
    pub remote_task_id: String,
    pub harness: String,
    pub cwd: String,
    pub state: Status,
    pub last_seq: u64,
    pub created_at: i64,
}

/// The local owner's view. Pending requests and approvals stay on the real Chat.
#[derive(Clone)]
pub struct OwnerTask {
    pub remote_task_id: String,
    pub node_id: String,
    pub peer_name: String,
    pub peer_bot_id: String,
    pub harness: String,
    pub cwd: String,
    pub created_at: i64,
    pub chat: Arc<Chat>,
}

struct RecordedEvent {
    seq: u64,
    event: HarnessEvent,
    payload: Vec<u8>,
}

#[derive(Default)]
struct EventHistory {
    events: VecDeque<RecordedEvent>,
    bytes: usize,
}

impl EventHistory {
    fn record(&mut self, remote_task_id: &str, seq: u64, event: HarnessEvent) -> Result<(), serde_json::Error> {
        let payload = serde_json::to_vec(&task_event_json(remote_task_id, &TaskEvent { seq, event: event.clone() })?)?;
        // One event larger than the whole ring is live-only. It still consumed
        // a sequence number, so a later attach can report the genuine hole.
        if payload.len() <= RING_MAX_BYTES {
            self.bytes += payload.len();
            self.events.push_back(RecordedEvent { seq, event, payload });
            while self.events.len() > RING_MAX_EVENTS || self.bytes > RING_MAX_BYTES {
                let Some(oldest) = self.events.pop_front() else { break };
                self.bytes = self.bytes.saturating_sub(oldest.payload.len());
            }
        }
        Ok(())
    }

    fn snapshot(&self, next_seq: u64, after_seq: Option<u64>) -> Recording {
        Recording {
            events: self.events.iter().filter(|entry| after_seq.is_none_or(|after| entry.seq > after)).map(|entry| TaskEvent { seq: entry.seq, event: entry.event.clone() }).collect(),
            bytes: self.bytes,
            next_seq,
        }
    }

    fn gap(&self, next_seq: u64, after_seq: u64) -> bool {
        if after_seq > next_seq { return true; }
        let expected = after_seq + 1;
        if next_seq < expected { return false; }
        let mut expected = expected;
        for entry in &self.events {
            if entry.seq < expected { continue; }
            if entry.seq != expected { return true; }
            expected += 1;
        }
        next_seq >= expected
    }
}

/// A preregistered task has no Chat, so no public method can expose it. This
/// synchronous registration captures an event emitted synchronously by open.
struct Task {
    node_id: String,
    peer_name: String,
    peer_bot_id: String,
    harness: String,
    cwd: String,
    created_at: i64,
    next_seq: u64,
    history: EventHistory,
    events: broadcast::Sender<TaskEvent>,
    chat: Option<Arc<Chat>>,
}

#[derive(Default)]
struct Tasks {
    entries: HashMap<String, Task>,
    open_order: VecDeque<String>,
    idempotent: HashMap<(String, String), String>,
}

#[derive(Default)]
struct Reservations {
    opening: HashMap<String, usize>,
}
enum Admission {
    Existing(OpenedTask),
    New(Reservation),
}

/// An actual capacity unit, released on every exit, including cancellation.
struct Reservation {
    reservations: Arc<Mutex<Reservations>>,
    node_id: String,
}

impl Drop for Reservation {
    fn drop(&mut self) {
        let mut held = self.reservations.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let Some(count) = held.opening.get_mut(&self.node_id) else { return };
        *count = count.saturating_sub(1);
        if *count == 0 { held.opening.remove(&self.node_id); }
    }
}

/// Rollback order: private event record, reservation, then the real Chat.
/// Late events cannot recreate an entry after PendingTaskGuard removes it.
/// open_new returns its gate with a successful task so panic between commit
/// and returning that task still takes the same cleanup path.
struct OpenGuards {
    task: PendingTaskGuard,
    /// Held through open's final return; tests cannot release this too early.
    _reservation: Reservation,
    chat: ChatGuard,
}

struct ChatGuard {
    chat: Arc<Chat>,
    chats: Arc<Chats>,
    committed: bool,
}

impl Drop for ChatGuard {
    fn drop(&mut self) {
        if self.committed { return; }
        self.chat.dispose("the mesh task open did not complete");
        self.chats.remove(&self.chat.chat_id);
    }
}

struct PendingTaskGuard {
    tasks: Arc<Mutex<Tasks>>,
    task_id: String,
    committed: bool,
}

impl Drop for PendingTaskGuard {
    fn drop(&mut self) {
        if self.committed { return; }
        // A panic elsewhere must not suppress deletion through a poisoned guard.
        // Ordinary callers still see internal_error on the next public access.
        let mut tasks = self.tasks.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        tasks.entries.remove(&self.task_id);
        tasks.open_order.retain(|id| id != &self.task_id);
        tasks.idempotent.retain(|_, id| id != &self.task_id);
    }
}

/// The actual task host. Discovery cannot supply an adapter: an opening needs a
/// concrete `Chats` child, just like every other chat-owning service.
pub struct MeshTaskHost {
    chats: Arc<Chats>,
    adapters: HashMap<String, Arc<dyn Adapter>>,
    discovery: Arc<dyn Discovery>,
    home: PathBuf,
    tasks: Arc<Mutex<Tasks>>,
    reservations: Arc<Mutex<Reservations>>,
    gate: AsyncMutex<()>,
    lifecycle: std::sync::atomic::AtomicU8,
}

impl MeshTaskHost {
    pub fn new(
        chats: Arc<Chats>,
        adapters: impl IntoIterator<Item = Arc<dyn Adapter>>,
        discovery: Arc<dyn Discovery>,
        home: PathBuf,
    ) -> Self {
        Self {
            chats,
            adapters: adapters.into_iter().map(|adapter| (adapter.id().to_string(), adapter)).collect(),
            discovery,
            home,
            tasks: Arc::new(Mutex::new(Tasks::default())),
            reservations: Arc::new(Mutex::new(Reservations::default())),
            gate: AsyncMutex::new(()),
            lifecycle: std::sync::atomic::AtomicU8::new(0),
        }
    }

    /// The gate covers idempotence, capacity reservation, launch, and commit.
    pub async fn open(
        &self,
        node_id: &str,
        peer_name: &str,
        policy: &Policy,
        request: &TaskOpenRequest,
    ) -> Result<OpenedTask, MeshError> {
        if self.lifecycle.load(std::sync::atomic::Ordering::Acquire) != 0 { return Err(MeshError::new("mesh_off", "the mesh task host is closed")); }
        validate_open(request)?;
        if !crate::policy::harness_allowed(policy, &request.harness) {
            return Err(MeshError::new("denied", format!("harness \"{}\" is not in the policy's allowlist", request.harness)));
        }
        match crate::policy::decide(policy, "task.run") {
            crate::policy::Decision::Allow => {}
            crate::policy::Decision::Ask(_) => return Err(MeshError::new("needs_approval", "task.open needs a target-owner approval")),
            crate::policy::Decision::Deny(reason) => return Err(MeshError::new("denied", reason)),
        }
        let gate = self.gate.lock().await;
        match self.reserve(node_id, &request.client_request_id, request.max_tasks)? {
            Admission::Existing(opened) => Ok(opened),
            Admission::New(reservation) => {
                let request = TaskOpenRequest {
                    ceiling: crate::policy::clamp_ceiling(policy, Some(&request.ceiling)).to_string(),
                    max_tasks: policy.max_tasks,
                    ..request.clone()
                };
                self.open_new(node_id, peer_name, policy, &request, reservation, gate).await
            },
        }
    }

    async fn open_new(&self, node_id: &str, peer_name: &str, policy: &Policy, request: &TaskOpenRequest, reservation: Reservation, _gate: tokio::sync::MutexGuard<'_, ()>) -> Result<OpenedTask, MeshError> {
        let adapter = self.adapters.get(&request.harness).cloned()
            .ok_or_else(|| MeshError::new("denied", format!("harness \"{}\" is not registered on this node", request.harness)))?;
        if !self.discovery.available(&request.harness).await {
            return Err(MeshError::new("denied", format!("harness \"{}\" is not available on this node", request.harness)));
        }
        let path = resolve_workspace(policy, &request.cwd, &self.home).await?;
        let capabilities = adapter.capabilities();
        if request.ceiling == "read-only" && !capabilities.supports_read_only_open && !capabilities.read_only_harness {
            return Err(MeshError::new("denied", "the harness cannot enforce a read-only launch"));
        }
        let mut options = adapter.open_options(&path);
        let launch_read_only = options.read_only || request.ceiling == "read-only";
        if (launch_read_only || capabilities.read_only_harness) && request.ceiling == "auto-edit" {
            return Err(MeshError::new("denied", "the harness's read-only default cannot satisfy an auto-edit ceiling"));
        }
        // A requested ceiling never clears an adapter's read-only default.
        options.read_only = launch_read_only;
        options.tool_env = Some(Vec::new());
        options.deferred = false;
        let remote_task_id = remote_task_id();
        let (events, _) = broadcast::channel(EVENT_CHANNEL);
        let recording = RecordingAdapter {
            upstream: Arc::clone(&adapter),
            tap: EventTap { sender: events, remote_task_id: remote_task_id.clone(), tasks: Arc::clone(&self.tasks) },
            metadata: TapMetadata { node_id: node_id.to_string(), peer_name: peer_name.to_string(), peer_bot_id: peer_bot_id(node_id), created_at: now_ms() },
        };
        let workspace = WorkspaceInfo {
            id: workspace_id(&path),
            name: path.file_name().map(|part| part.to_string_lossy().into_owned()).filter(|part| !part.is_empty()).unwrap_or_else(|| path.to_string_lossy().into_owned()),
            path: path.to_string_lossy().into_owned(),
            direnv: None,
        };
        let chat = self.chats.create_with_options(&recording, workspace, None, Vec::new(), Some(options));
        let pending = PendingTaskGuard { tasks: Arc::clone(&self.tasks), task_id: remote_task_id.clone(), committed: false };
        let guard = ChatGuard { chat: Arc::clone(&chat), chats: Arc::clone(&self.chats), committed: false };
        let mut guards = OpenGuards { task: pending, _reservation: reservation, chat: guard };
        chat.attach_bot(&peer_bot_id(node_id), "Peer", adapter.id());
        // The harness validates both the offered options and the active permission ceiling.
        let config = enforce_ceiling(&chat, &capabilities, launch_read_only, &request.ceiling)?;
        let config = configure_open(&chat, request, &config)?;
        let opened = commit_open(&guards, node_id, request, &chat, config, native_id(&chat, adapter.id()), remote_task_id)?;
        guards.chat.committed = true;
        guards.task.committed = true;
        // No cancellation point occurs between the private commit and the
        // caller's final Ok. A panic intentionally goes through rollback.
        drop(guards);
        Ok(opened)
    }

    pub async fn prompt(&self, node_id: &str, remote_task_id: &str, text: &str, mode: &str) -> Result<(), MeshError> {
        if text.is_empty() || text.len() > MAX_PROMPT_BYTES {
            return Err(MeshError::new("invalid_params", "a task prompt holds 1..1048576 bytes"));
        }
        let send_mode = match mode { "prompt" => "normal", "steer" => "steer", "followUp" => "followUp", _ => return Err(MeshError::new("invalid_params", "mode must be prompt, steer, or followUp")) };
        let chat = self.chat(node_id, remote_task_id)?;
        chat.send_mode(text, send_mode).await.map_err(|(_, code)| MeshError::new(if code == "chat_closed" { "not_found" } else { "invalid_params" }, "the task refused the prompt"))
    }

    /// Replay is a bounded snapshot at `after_seq`, not a moving live cursor.
    pub fn subscribe(&self, node_id: &str, remote_task_id: &str, after_seq: u64) -> Result<Subscription, MeshError> {
        let tasks = self.tasks.lock().map_err(|_| MeshError::new("internal_error", "task registry unavailable"))?;
        let task = self.committed(&tasks, node_id, remote_task_id)?;
        Ok(Subscription { replay: task.history.snapshot(task.next_seq, Some(after_seq)), after_seq: task.next_seq, gap: task.history.gap(task.next_seq, after_seq), live: task.events.subscribe() })
    }

    pub fn recording(&self, node_id: &str, remote_task_id: &str) -> Result<Recording, MeshError> {
        let tasks = self.tasks.lock().map_err(|_| MeshError::new("internal_error", "task registry unavailable"))?;
        let task = self.committed(&tasks, node_id, remote_task_id)?;
        Ok(task.history.snapshot(task.next_seq, None))
    }

    pub fn list(&self, node_id: &str) -> Vec<TaskEntry> {
        let Ok(tasks) = self.tasks.lock() else { return Vec::new() };
        tasks.open_order.iter().filter_map(|id| self.committed(&tasks, node_id, id).ok().map(|task| TaskEntry {
            remote_task_id: id.clone(), harness: task.harness.clone(), cwd: task.cwd.clone(), state: task.chat.as_ref().expect("committed tasks only").status(), last_seq: task.next_seq, created_at: task.created_at,
        })).collect()
    }

    pub fn owner(&self, node_id: &str, remote_task_id: &str) -> Result<OwnerTask, MeshError> {
        let tasks = self.tasks.lock().map_err(|_| MeshError::new("internal_error", "task registry unavailable"))?;
        let task = self.committed(&tasks, node_id, remote_task_id)?;
        Ok(OwnerTask {
            remote_task_id: remote_task_id.into(), node_id: task.node_id.clone(), peer_name: task.peer_name.clone(), peer_bot_id: task.peer_bot_id.clone(),
            harness: task.harness.clone(), cwd: task.cwd.clone(), created_at: task.created_at, chat: Arc::clone(task.chat.as_ref().expect("committed tasks only")),
        })
    }
    /// Every peer's real tasks, exposed only to the local owner's authenticated surface.
    /// Peer-scoped list/owner calls keep their node-id privacy checks unchanged.
    /// Host-task disposal and detached cleanup belong to the daemon lifecycle slice.
    pub fn list_all(&self) -> Vec<OwnerTask> {
        let Ok(tasks) = self.tasks.lock() else { return Vec::new() };
        tasks.open_order.iter().filter_map(|id| {
            let task = tasks.entries.get(id)?;
            let chat = task.chat.as_ref()?;
            Some(OwnerTask {
                remote_task_id: id.clone(), node_id: task.node_id.clone(), peer_name: task.peer_name.clone(), peer_bot_id: task.peer_bot_id.clone(),
                harness: task.harness.clone(), cwd: task.cwd.clone(), created_at: task.created_at, chat: Arc::clone(chat),
            })
        }).collect()
    }

    /// The task any peer opened, only for this machine's owner to answer or abort.
    pub fn peek(&self, remote_task_id: &str) -> Option<OwnerTask> {
        self.list_all().into_iter().find(|task| task.remote_task_id == remote_task_id)
    }

    fn chat(&self, node_id: &str, remote_task_id: &str) -> Result<Arc<Chat>, MeshError> {
        Ok(self.owner(node_id, remote_task_id)?.chat)
    }

    /// Exact node/task pairing: another peer's named task is simply not found.
    fn committed<'a>(&self, tasks: &'a Tasks, node_id: &str, remote_task_id: &str) -> Result<&'a Task, MeshError> {
        tasks.entries.get(remote_task_id).filter(|task| task.node_id == node_id && task.chat.is_some())
            .ok_or_else(|| MeshError::new("not_found", "no task is open for this peer"))
    }

    fn reserve(&self, node_id: &str, request_id: &str, cap: usize) -> Result<Admission, MeshError> {
        if self.lifecycle.load(std::sync::atomic::Ordering::Acquire) != 0 { return Err(MeshError::new("mesh_off", "the mesh task host is closed")); }
        let cap = cap.min(MAX_TASKS);
        if cap == 0 { return Err(MeshError::new("limit", "the policy allows no live tasks")); }
        let tasks = self.tasks.lock().map_err(|_| MeshError::new("internal_error", "task registry unavailable"))?;
        if let Some(id) = tasks.idempotent.get(&(node_id.into(), request_id.into())) {
            let task = self.committed(&tasks, node_id, id)?;
            let chat = task.chat.as_ref().expect("committed tasks only");
            return Ok(Admission::Existing(OpenedTask { remote_task_id: id.clone(), config: chat.config_json(), native_id: native_id(chat, &task.harness) }));
        }
        let live = tasks.entries.values().filter(|task| task.node_id == node_id && task.chat.is_some()).count();
        drop(tasks);
        let mut held = self.reservations.lock().map_err(|_| MeshError::new("internal_error", "task reservation unavailable"))?;
        let opening = held.opening.get(node_id).copied().unwrap_or(0);
        let total = live.saturating_add(opening);
        if total >= cap { return Err(MeshError::new("limit", format!("this peer holds {total} live or opening tasks; the limit is {cap}"))); }
        *held.opening.entry(node_id.into()).or_insert(0) += 1;
        Ok(Admission::New(Reservation { reservations: Arc::clone(&self.reservations), node_id: node_id.into() }))
    }
}

/// Discovery stays wired to the same AppState adapter the real task openings use.
/// This forwards availability only; it creates no second harness registry.
impl Discovery for MeshTaskHost {
    fn available<'a>(&'a self, harness: &'a str) -> std::pin::Pin<Box<dyn std::future::Future<Output = bool> + Send + 'a>> { self.discovery.available(harness) }
}

impl MeshTaskHost {
    /// Dispose real chats through the ordinary registry and forget their mesh ids.
    async fn dispose_with(&self, state: u8, reason: &str) {
        self.lifecycle.store(state, std::sync::atomic::Ordering::Release);
        {
            // An adapter may configure synchronously on another worker during open.
            // Wait for that open's guards before clearing, then disposing, the registry.
            let _gate = self.gate.lock().await;
            let chats = {
                let mut tasks = self.tasks.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                let chats = tasks.entries.values().filter_map(|task| task.chat.clone()).collect::<Vec<_>>();
                *tasks = Tasks::default();
                chats
            };
            for chat in &chats { chat.dispose(reason); }
            for chat in &chats { self.chats.remove(&chat.chat_id); }
        }
        *self.reservations.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Reservations::default();
    }

    /// Config-off disposal is recoverable on the next valid enabled refresh.
    pub async fn dispose_all(&self, reason: &str) { self.dispose_with(1, reason).await; }

    /// A final runtime stop is permanent; a config refresh must not revoke that terminal state.
    pub async fn refuse_opens(&self, reason: &str) { self.dispose_with(2, reason).await; }

    pub fn resume_opens(&self) {
        let _ = self.lifecycle.compare_exchange(1, 0, std::sync::atomic::Ordering::AcqRel, std::sync::atomic::Ordering::Acquire);
    }
}
/// Finish synchronous registration with a real configured Chat. A forced
/// panic in the test also verifies this entry is removed by the guard above.
fn commit_open(guards: &OpenGuards, node_id: &str, request: &TaskOpenRequest, chat: &Arc<Chat>, config: Value, native_id: Option<String>, remote_task_id: String) -> Result<OpenedTask, MeshError> {
    #[cfg(test)]
    let raise_test_panic = crate::task_lifecycle::tests::commit_panic_requested();
    let (node_id, request_id, remote_task_id) = (node_id.to_string(), request.client_request_id.clone(), remote_task_id);
    let mut tasks = guards.task.tasks.lock().map_err(|_| MeshError::new("internal_error", "task registry unavailable"))?;
    let task = tasks.entries.get_mut(&remote_task_id).ok_or_else(|| MeshError::new("internal_error", "the real harness did not register its task"))?;
    task.chat = Some(Arc::clone(chat));
    tasks.open_order.push_back(remote_task_id.clone());
    tasks.idempotent.insert((node_id, request_id), remote_task_id.clone());
    while tasks.idempotent.len() > MAX_OPEN_KEYS {
        let Some(oldest) = tasks.open_order.pop_front() else { break };
        tasks.idempotent.retain(|_, id| *id != oldest);
    }
    #[cfg(test)] if raise_test_panic { panic!("forced commit panic"); }
    drop(tasks);
    Ok(OpenedTask { remote_task_id, config, native_id })
}

struct EventTap {
    sender: broadcast::Sender<TaskEvent>,
    remote_task_id: String,
    tasks: Arc<Mutex<Tasks>>,
}

impl EventTap {
    fn emit(&self, event: &HarnessEvent) {
        let seq = if let Ok(mut tasks) = self.tasks.lock() {
            let Some(task) = tasks.entries.get_mut(&self.remote_task_id) else { return };
            task.next_seq += 1;
            let seq = task.next_seq;
            // A serialization failure leaves a genuine replay gap. It must not
            // suppress the live event or the ordinary chat's own reduction.
            let _ = task.history.record(&self.remote_task_id, seq, event.clone());
            seq
        } else { return };
        let _ = self.sender.send(TaskEvent { seq, event: event.clone() });
    }
}

struct RecordingAdapter {
    upstream: Arc<dyn Adapter>,
    tap: EventTap,
    metadata: TapMetadata,
}

struct TapMetadata {
    node_id: String,
    peer_name: String,
    peer_bot_id: String,
    created_at: i64,
}

#[cfg(test)]
static LAST_REGISTERED: Mutex<Option<(String, broadcast::Sender<TaskEvent>)>> = Mutex::new(None);

impl RecordingAdapter {
    /// Observe the same synchronous task registration as a cancellation test.
    /// Production task metadata remains hidden until its real Chat commit.
    #[cfg(test)]
    fn record_opening_for_test(&self) {
        if let Ok(mut observer) = LAST_REGISTERED.lock() {
            *observer = Some((self.tap.remote_task_id.clone(), self.tap.sender.clone()));
        }
    }
}

impl Adapter for RecordingAdapter {
    fn id(&self) -> &str { self.upstream.id() }
    fn display_name(&self) -> &str { self.upstream.display_name() }
    fn capabilities(&self) -> Capabilities { self.upstream.capabilities() }
    fn open_options(&self, cwd: &Path) -> OpenChat { self.upstream.open_options(cwd) }
    fn bind_state_dir(&self, dir: &Path) { self.upstream.bind_state_dir(dir) }

    fn open(&self, resume: Option<&str>, cwd: &Path, options: OpenChat) -> (Box<dyn LiveChat>, mpsc::UnboundedReceiver<HarnessEvent>) {
        // Registration is synchronous, before an adapter can emit an event.
        // chat=None prevents the pending task becoming a public ghost.
        if let Ok(mut tasks) = self.tap.tasks.lock() {
            tasks.entries.insert(self.tap.remote_task_id.clone(), Task {
                node_id: self.metadata.node_id.clone(), peer_name: self.metadata.peer_name.clone(), peer_bot_id: self.metadata.peer_bot_id.clone(),
                harness: self.upstream.id().to_string(), cwd: cwd.to_string_lossy().into_owned(), created_at: self.metadata.created_at,
                next_seq: 0, history: EventHistory::default(), events: self.tap.sender.clone(), chat: None,
            });
        }
        #[cfg(test)]
        self.record_opening_for_test();
        let (live, mut upstream) = self.upstream.open(resume, cwd, options);
        let (events, receiver) = mpsc::unbounded_channel();
        // A peer's retained native session is not an ordinary session to resume.
        // Use the adapter's existing hidden-session rule, not another ownership registry.
        let native = live.native_id();
        if !native.is_empty() { self.upstream.hide_session(&native); }
        let tap = EventTap { sender: self.tap.sender.clone(), remote_task_id: self.tap.remote_task_id.clone(), tasks: Arc::clone(&self.tap.tasks) };
        tokio::spawn(async move {
            while let Some(event) = upstream.recv().await {
                tap.emit(&event);
                if events.send(event).is_err() { break; }
            }
        });
        (live, receiver)
    }
}
async fn resolve_workspace(policy: &Policy, requested: &str, home: &Path) -> Result<PathBuf, MeshError> {
    let RootResolution::Allowed { real, .. } = resolve_in_roots(policy, Path::new(requested), home) else {
        return Err(MeshError::new("denied", "the requested workspace is outside the policy's roots"));
    };
    let real = tokio::fs::canonicalize(&real).await.map_err(|_| MeshError::new("not_found", "the requested workspace does not exist"))?;
    let metadata = tokio::fs::metadata(&real).await.map_err(|_| MeshError::new("not_found", "the requested workspace cannot be inspected"))?;
    if !metadata.is_dir() { return Err(MeshError::new("denied", "the requested workspace is not a directory")); }
    if let RootResolution::Refused(reason) = resolve_in_roots(policy, &real, home) {
        return Err(MeshError::new("denied", format!("the requested workspace is refused: {reason}")));
    }
    Ok(real)
}

fn enforce_ceiling(chat: &Chat, capabilities: &Capabilities, launch_read_only: bool, ceiling: &str) -> Result<Value, MeshError> {
    let config = chat.config_json();
    let modes = config.get("permissionModes").and_then(Value::as_array).map(|modes| modes.iter().filter_map(|mode| mode.get("id").and_then(Value::as_str)).collect::<Vec<_>>());
    let mode = match modes.as_deref() {
        Some(modes) if !modes.is_empty() => {
            let mode = match (chat.harness_id.as_str(), ceiling) {
                ("claude", "read-only") => "plan",
                ("claude", "default") => "default",
                ("claude", "auto-edit") => "acceptEdits",
                ("codex", "read-only" | "default") => "read-only",
                ("codex", "auto-edit") => "auto",
                ("fake", _) if launch_read_only => "default",
                ("fake", "auto-edit") => "acceptEdits",
                ("fake", _) => "default",
                _ => return Err(MeshError::new("denied", "the harness reports permission modes but has no mesh ceiling mapping")),
            };
            if matches!(mode, "bypassPermissions" | "full-access") || !capabilities.supports_permission_mode || !modes.contains(&mode) {
                return Err(MeshError::new("denied", "the harness cannot enforce the requested permission ceiling"));
            }
            Some(mode)
        }
        // An adapter supporting a real read-only launch needs no synthetic
        // permission mode for that ceiling; the actual OpenChat remains true.
        Some(_) if ceiling == "read-only" => None,
        Some(_) if ceiling != "auto-edit" => return Err(MeshError::new("denied", "the harness lacks permission modes for this ceiling")),
        Some(_) | None => None,
    };
    match mode {
        Some(mode) => chat.set_config(&json!({ "permissionMode": mode })).map_err(|(_, code)| MeshError::new(if code == "unsupported" { "denied" } else { "invalid_params" }, format!("the harness refused the ceiling: {code}"))),
        None => Ok(config),
    }
}

fn configure_open(chat: &Chat, request: &TaskOpenRequest, permission_config: &Value) -> Result<Value, MeshError> {
    if request.model.is_none() && request.thinking_level.is_none() { return Ok(permission_config.clone()); }
    let config = chat.config_json();
    let model = request.model.as_ref().map(|requested| {
        let Some(models) = config.get("models").and_then(Value::as_array) else { return Err(MeshError::new("invalid_params", "the requested model is not offered by this harness")); };
        models.iter().find(|entry| entry.get("key").and_then(Value::as_str) == Some(requested) || entry.get("id").and_then(Value::as_str) == Some(requested))
            .map(|entry| entry.get("key").and_then(Value::as_str).unwrap_or(requested).to_string())
            .ok_or_else(|| MeshError::new("invalid_params", "the requested model is not offered by this harness"))
    }).transpose()?;
    if let Some(level) = &request.thinking_level {
        let offered = config.get("thinkingLevels").and_then(Value::as_array).is_some_and(|levels| levels.iter().any(|entry| entry.as_str() == Some(level) || entry.get("id").and_then(Value::as_str) == Some(level)));
        if !offered { return Err(MeshError::new("invalid_params", "the requested thinking level is not offered by this harness")); }
    }
    let mut patch = serde_json::Map::new();
    if let Some(model) = model { patch.insert("model".into(), json!(model)); }
    if let Some(level) = &request.thinking_level { patch.insert("thinkingLevel".into(), json!(level)); }
    chat.set_config(&Value::Object(patch)).map_err(|(_, code)| MeshError::new(if code == "unsupported" { "denied" } else { "invalid_params" }, format!("the harness refused the requested model or thinking level: {code}")))
}

fn peer_bot_id(node_id: &str) -> String { format!("mesh-peer:{node_id}") }
fn remote_task_id() -> String { format!("rt_{:024x}", rand::random::<u128>()) }
fn now_ms() -> i64 { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |duration| duration.as_millis() as i64) }
fn native_id(chat: &Chat, harness: &str) -> Option<String> {
    chat.session_id().and_then(|session| session.strip_prefix(&format!("{harness}:")).map(str::to_string))
}

/// Serialize the complete local task-event envelope, with no ephemeral harness
/// configuration copied into any shared catalog.
pub fn task_event_json(remote_task_id: &str, event: &TaskEvent) -> Result<Value, serde_json::Error> {
    Ok(json!({ "remoteTaskId": remote_task_id, "seq": event.seq, "event": event_json(&event.event)? }))
}

/// Exhaustive serialization preserves each Rust variant's semantic properties.
/// Absent optional fields stay absent, and raw image bytes become shared references.
fn event_json(event: &HarnessEvent) -> Result<Value, serde_json::Error> {
    use HarnessEvent as E;
    Ok(match event {
        E::UserMessage { text, image_count, images, source, interjected } => {
            let mut fields = json!({ "text": text });
            if !images.is_empty() { fields["images"] = json!(images); }
            if *interjected { fields["interjected"] = json!(true); }
            if let Some(count) = image_count { fields["imageCount"] = json!(count); }
            if let Some(source) = source { fields["source"] = json!(source); }
            wire("user_message", fields)
        }
        E::AssistantStart { model } => {
            let mut fields = json!({});
            if let Some(model) = model { fields["model"] = json!(model); }
            wire("assistant_start", fields)
        }
        E::AssistantDelta { field, delta } => wire("assistant_delta", json!({ "field": field.as_str(), "delta": delta })),
        E::AssistantEnd { text, thinking, error, usage } => {
            let mut fields = json!({ "text": text, "thinking": thinking });
            if let Some(error) = error { fields["error"] = json!(error); }
            if let Some(usage) = usage {
                fields["usage"] = json!({ "input": usage.input, "output": usage.output, "cachedInput": usage.cache_read, "cacheWrite": usage.cache_write, "cost": usage.cost });
            }
            wire("assistant_end", fields)
        }
        E::Delegate { title, brief } => wire("delegate", json!({ "title": title, "brief": brief })),
        E::Rejected { message } => wire("rejected", json!({ "message": message })),
        E::Compacting { active } => wire("compacting", json!({ "active": active })),
        E::ExtensionStatus { key, text } => wire("extension_status", json!({ "key": key, "text": text })),
        E::Queue { steering, follow_up } => wire("queue", json!({ "queue": { "steering": steering, "followUp": follow_up } })),
        E::ToolStart { tool_call_id, name, args } => wire("tool_start", json!({ "toolCallId": tool_call_id, "name": name, "args": args })),
        E::ToolUpdate { tool_call_id, output, details } => wire("tool_update", json!({ "toolCallId": tool_call_id, "output": output, "details": details })),
        E::ToolEnd { tool_call_id, output, is_error, details } => wire("tool_end", json!({ "toolCallId": tool_call_id, "output": output, "isError": is_error, "details": details })),
        E::JobReports { jobs } => wire("job_reports", json!({ "jobs": jobs })),
        E::ToolImages { tool_call_id, images } => wire("tool_images", json!({ "toolCallId": tool_call_id, "images": images.iter().map(|image| awui_core::image_store::remember_image(&image.mime_type, &image.data)).collect::<Vec<_>>() })),
        E::Fatal { message } => wire("fatal", json!({ "message": message })),
        E::RequestCancelled { request_id } => wire("request_cancelled", json!({ "requestId": request_id, "outcome": "Dismissed" })),
        E::Notice { level, text } => wire("notice", json!({ "level": level.as_str(), "text": text })),
        E::Limits(account) => wire("limits", json!({ "account": account })),
        E::ExtensionMessage { level, title, text, detail, markdown } => wire("extension_message", json!({ "level": level.as_str(), "title": title, "text": text, "detail": detail, "detailFormat": if *markdown { "markdown" } else { "text" } })),
        E::Title { title } => wire("title", json!({ "title": title })),
        E::Session { native_id } => wire("session", json!({ "nativeId": native_id })),
        E::Config { config } => wire("config", json!({ "config": config })),
        E::Busy => json!({ "type": "busy" }),
        E::Settled => json!({ "type": "settled" }),
        E::Request(request) => wire("request", json!({ "request": serde_json::to_value(request)? })),
    })
}

fn wire(kind: &str, fields: Value) -> Value {
    let mut fields = fields;
    fields["type"] = json!(kind);
    fields
}

fn validate_open(request: &TaskOpenRequest) -> Result<(), MeshError> {
    if request.client_request_id.is_empty() || request.client_request_id.len() > 256 || request.harness.is_empty() || request.harness.len() > 64 || request.cwd.is_empty() || request.cwd.len() > 4096
        || request.model.as_ref().is_some_and(|model| model.is_empty() || model.len() > 256)
        || request.thinking_level.as_ref().is_some_and(|level| level.is_empty() || level.len() > 256) {
        return Err(MeshError::new("invalid_params", "task.open params were not the promised shape"));
    }
    if !CEILINGS.contains(&request.ceiling.as_str()) {
        return Err(MeshError::new("invalid_params", "ceiling must be read-only, default, or auto-edit"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    thread_local! { static COMMIT_PANIC: std::cell::Cell<bool> = const { std::cell::Cell::new(false) }; }
    pub(super) fn commit_panic_requested() -> bool { COMMIT_PANIC.take() }
    use super::*;
    use awui_harness::types::{DeltaField, InlineImage, InteractionRequest, NoticeLevel, StepUsage};
    use crate::policy::{RawPolicy, resolve_policies};
    use std::{collections::BTreeMap, future::{Future}, pin::Pin, time::Duration};
    use awui_harness::fake::FakeAdapter;

    #[derive(Default)]
    struct FakeDiscovery;
    impl Discovery for FakeDiscovery {
        fn available<'a>(&'a self, harness: &'a str) -> Pin<Box<dyn Future<Output = bool> + Send + 'a>> { Box::pin(async move { harness == "fake" }) }
    }

    #[derive(Clone)]
    struct Probe {
        options: Arc<Mutex<Vec<OpenChat>>>,
        events: Arc<Mutex<Vec<mpsc::UnboundedSender<HarnessEvent>>>>,
        hold: Arc<(Mutex<Hold>, std::sync::Condvar)>,
        fail_config: Arc<std::sync::atomic::AtomicBool>,
        prompts: Arc<Mutex<Vec<String>>>,
        synchronous_session: bool,
    }
    #[derive(Default)]
    struct Hold { requested: bool, entered: bool }

    struct ProbeChat {
        native: String,
        probe: Probe,
        config: Value,
        permission: Mutex<String>,
        stopped: std::sync::atomic::AtomicBool,
    }

    impl LiveChat for ProbeChat {
        fn native_id(&self) -> String { if self.probe.synchronous_session { self.native.clone() } else { String::new() } }
        fn prompt(&self, text: String, _source: Option<&'static str>) { self.probe.prompts.lock().unwrap().push(text); }
        fn stop(&self) { self.stopped.store(true, std::sync::atomic::Ordering::SeqCst); }
        fn dispose(&self) { self.stop(); }
        fn config(&self) -> Option<Value> {
            let mut config = self.config.clone();
            config["permissionMode"] = json!(*self.permission.lock().unwrap());
            Some(config)
        }

        fn set_config(&self, patch: &Value) -> bool {
            let (lock, wait) = &*self.probe.hold;
            let mut hold = lock.lock().unwrap();
            hold.entered = hold.requested;
            wait.notify_all();
            while hold.requested { hold = wait.wait(hold).unwrap(); }
            drop(hold);
            if self.probe.fail_config.load(std::sync::atomic::Ordering::SeqCst) { return false; }
            if let Some(mode) = patch["permissionMode"].as_str() { *self.permission.lock().unwrap() = mode.into(); }
            true
        }
    }

    struct ScriptedAdapter {
        upstream: FakeAdapter,
        capabilities: Capabilities,
        config: Value,
        read_only_default: bool,
        probe: Probe,
    }

    impl ScriptedAdapter {
        fn new(probe: &Probe) -> Self {
            Self {
                upstream: FakeAdapter::default(), capabilities: FakeAdapter::default().capabilities(),
                config: json!({"model":"fake/echo","permissionMode":"default","permissionModes":[{"id":"default"},{"id":"acceptEdits"}]}),
                read_only_default: false, probe: probe.clone(),
            }
        }
        fn without_modes(mut self) -> Self {
            self.capabilities.supports_permission_mode = false;
            self.config = json!({"model":"fake/echo","permissionModes":[]});
            self
        }
        fn read_only_default(mut self) -> Self { self.read_only_default = true; self }
        fn hold_commit(&self, hold: bool) { self.probe.hold.0.lock().unwrap().requested = hold; self.probe.hold.1.notify_all(); }
        fn await_commit(&self) {
            let (lock, wait) = &*self.probe.hold;
            let mut hold = lock.lock().unwrap();
            while !hold.entered { hold = wait.wait(hold).unwrap(); }
        }
        fn late(&self, event: HarnessEvent) { for sender in self.probe.events.lock().unwrap().iter() { let _ = sender.send(event.clone()); } }
    }

    impl Adapter for ScriptedAdapter {
        fn id(&self) -> &str { "fake" }
        fn display_name(&self) -> &str { "Test live adapter" }
        fn capabilities(&self) -> Capabilities { self.capabilities.clone() }
        fn open_options(&self, cwd: &Path) -> OpenChat { OpenChat { read_only: self.read_only_default, ..self.upstream.open_options(cwd) } }
        fn open(&self, _resume: Option<&str>, _cwd: &Path, options: OpenChat) -> (Box<dyn LiveChat>, mpsc::UnboundedReceiver<HarnessEvent>) {
            self.probe.options.lock().unwrap().push(options.clone());
            let (launch, receiver) = mpsc::unbounded_channel();
            self.probe.events.lock().unwrap().push(launch.clone());
            let chat = ProbeChat {
                native: format!("native-{}", self.probe.options.lock().unwrap().len()), probe: self.probe.clone(), config: self.config.clone(),
                permission: Mutex::new("default".into()), stopped: std::sync::atomic::AtomicBool::new(false),
            };
            (Box::new(chat), receiver)
        }
    }

    struct Fixture {
        root: PathBuf,
        policy: Policy,
        chats: Arc<Chats>,
        probe: Probe,
    }

    impl Fixture {
        fn new() -> Self {
            let root = std::env::temp_dir().join(format!("awui-lifecycle-{}", rand::random::<u64>()));
            std::fs::create_dir_all(&root).unwrap();
            let policy = resolve_policies(&BTreeMap::from([("worker".into(), RawPolicy {
                roots: Some(vec![root.to_string_lossy().into_owned()]), harnesses: Some(vec!["fake".into()]),
                permission_ceiling: Some("auto-edit".into()), max_tasks: Some(8), ..Default::default()
            })])).unwrap().remove("worker").unwrap();
            let chats = Arc::new(Chats::new());
            chats.set_self();
            let probe = Probe { options: Arc::new(Mutex::new(Vec::new())), events: Arc::new(Mutex::new(Vec::new())), hold: Arc::new((Mutex::new(Hold::default()), std::sync::Condvar::new())), fail_config: Arc::new(std::sync::atomic::AtomicBool::new(false)), prompts: Arc::new(Mutex::new(Vec::new())), synchronous_session: true };
            Self { root, policy, chats, probe }
        }
        fn host(&self, adapter: Arc<ScriptedAdapter>) -> MeshTaskHost { MeshTaskHost::new(Arc::clone(&self.chats), vec![adapter as Arc<dyn Adapter>], Arc::new(FakeDiscovery), self.root.clone()) }
        fn request(&self, id: &str, ceiling: &str, cap: usize) -> TaskOpenRequest { TaskOpenRequest { client_request_id: id.into(), harness: "fake".into(), cwd: self.root.to_string_lossy().into_owned(), ceiling: ceiling.into(), max_tasks: cap, model: None, thinking_level: None } }
        async fn wait_for(&self, mut condition: impl FnMut() -> bool) {
            tokio::time::timeout(Duration::from_secs(5), async {
                while !condition() { tokio::time::sleep(Duration::from_millis(5)).await; }
            }).await.expect("real state must make progress");
        }
    }


    impl Drop for Fixture {
        fn drop(&mut self) {
            for chat in self.chats.list() { chat.dispose("test finished"); }
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn panic_after_real_commit_rolls_back_task_and_chat() {
        let f = Fixture::new();
        let f = Arc::new(f);
        let host = Arc::new(f.host(Arc::new(ScriptedAdapter::new(&f.probe))));
        let policy = f.policy.clone();
        let request = f.request("commit-panic", "auto-edit", 1);
        let task = tokio::task::spawn_blocking({
            let host = host.clone();
            move || {
                let open = || {
                COMMIT_PANIC.with(|cell| cell.set(true));
                    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
                    rt.block_on(host.open("node-a", "A", &policy, &request))
                };
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(open)).is_err()
            }
        });
        let result = task.await;
        COMMIT_PANIC.set(false);
        assert!(result.expect("worker joins without panicking"), "the forced post-commit panic is caught and rolled back");
        let tasks = host.tasks.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        assert!(tasks.entries.is_empty(), "PendingTaskGuard removed the real committed entry on panic");
        assert!(tasks.open_order.is_empty());
        assert!(tasks.idempotent.is_empty());
        assert!(f.chats.list().is_empty(), "ChatGuard removed the real chat on the same panic path");
        assert!(host.reservations.lock().unwrap_or_else(std::sync::PoisonError::into_inner).opening.is_empty());
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn real_fake_runs_one_tool_without_a_second_reduction() {
        let f = Fixture::new();
        let host = MeshTaskHost::new(Arc::clone(&f.chats), vec![Arc::new(FakeAdapter::default()) as Arc<dyn Adapter>], Arc::new(FakeDiscovery), f.root.clone());
        let opened = host.open("node-a", "A", &f.policy, &f.request("real", "auto-edit", 1)).await.unwrap();
        assert!(opened.native_id.is_some());
        assert!(opened.config["permissionMode"] == "acceptEdits");
        host.prompt("node-a", &opened.remote_task_id, "use the tool now", "prompt").await.unwrap();
        let owner = host.owner("node-a", &opened.remote_task_id).unwrap();
        f.wait_for(|| owner.chat.status() == Status::Idle && owner.chat.items().iter().any(|item| item["kind"] == "assistant")).await;
        let items = owner.chat.items();
        assert_eq!(items.iter().filter(|item| item["kind"] == "tool").count(), 1);
        assert_eq!(items.iter().find(|item| item["kind"] == "tool").unwrap()["output"], "# Fake README\nhello");
        let recording = host.recording("node-a", &opened.remote_task_id).unwrap();
        assert!(recording.next_seq >= 7);
        assert!(recording.events.iter().any(|event| matches!(&event.event, HarnessEvent::ToolEnd { output, is_error:false, .. } if output == "# Fake README\nhello")));
        assert_eq!(recording.payload_json(&opened.remote_task_id).unwrap().len(), recording.events.len());
        let reopened = host.open("node-a", "A", &f.policy, &f.request("real", "auto-edit", 1)).await.unwrap();
        assert_eq!(reopened.native_id, opened.native_id);
        assert_eq!(f.chats.list().len(), 1);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn disabling_disposes_all_peer_chats_without_allowing_late_records() {
        let f = Fixture::new();
        let host = f.host(Arc::new(ScriptedAdapter::new(&f.probe)));
        let first_open = host.open("peer-a", "A", &f.policy, &f.request("one", "auto-edit", 2)).await.unwrap();
        let second_open = host.open("peer-b", "B", &f.policy, &f.request("two", "auto-edit", 2)).await.unwrap();
        assert_eq!(f.chats.list().len(), 2);
        host.dispose_all("config off removes real fake children").await;
        assert!(host.list_all().is_empty());
        assert!(f.chats.list().is_empty());
        for id in [&first_open.remote_task_id, &second_open.remote_task_id] {
            let error = host.prompt("peer-a", id, "late response", "prompt").await.unwrap_err();
            assert_eq!(error.code(), "not_found");
        }
        host.refuse_opens("permanent shutdown").await;
        assert_eq!(host.open("peer-a", "A", &f.policy, &f.request("after-stop", "auto-edit", 2)).await.unwrap_err().code(), "mesh_off");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn disposal_waits_for_an_in_flight_open_and_removes_its_chat() {
        let f = Fixture::new();
        let adapter = Arc::new(ScriptedAdapter::new(&f.probe));
        let host = Arc::new(f.host(adapter.clone()));
        adapter.hold_commit(true);
        let opening = tokio::spawn({ let host = host.clone(); let policy = f.policy.clone(); let request = f.request("opening", "auto-edit", 1); async move { host.open("node-a", "A", &policy, &request).await } });
        let probe = adapter.clone();
        tokio::time::timeout(Duration::from_secs(5), tokio::task::spawn_blocking(move || probe.await_commit())).await.unwrap().unwrap();
        let disposal = host.dispose_all("config off while an actual adapter is configuring");
        adapter.hold_commit(false);
        tokio::time::timeout(Duration::from_secs(5), disposal).await.unwrap();
        tokio::time::timeout(Duration::from_secs(5), opening).await.unwrap().unwrap();
        assert!(f.chats.list().is_empty(), "a late adapter configuration must not re-register a disposed peer Chat");
        assert!(host.list_all().is_empty());
    }

    #[test]
    fn every_rust_event_variant_serializes_and_preserves_semantics() {
        let inputs = [
            HarnessEvent::UserMessage { text:"hello".into(), image_count:Some(1), images:vec![json!({"id":"image","mimeType":"image/png"})], source:Some("steer"), interjected:true },
            HarnessEvent::AssistantStart { model:Some("fake/echo".into()) },
            HarnessEvent::AssistantDelta { field:DeltaField::Thinking, delta:"thinking".into() },
            HarnessEvent::AssistantEnd { text:"answer".into(), thinking:"reason".into(), error:None, usage:Some(StepUsage { input:1, output:2, cache_read:3, cache_write:4, cost:Some(0.1) }) },
            HarnessEvent::Delegate { title:"child".into(), brief:"work".into() },
            HarnessEvent::Rejected { message:"busy".into() },
            HarnessEvent::Compacting { active:true },
            HarnessEvent::ExtensionStatus { key:"wait".into(), text:None },
            HarnessEvent::Queue { steering:vec!["now".into()], follow_up:vec!["next".into()] },
            HarnessEvent::ToolStart { tool_call_id:"call".into(), name:"read".into(), args:json!({"path":"a"}) },
            HarnessEvent::ToolUpdate { tool_call_id:"call".into(), output:"running".into(), details:Some(json!({"jobs":[]})) },
            HarnessEvent::ToolEnd { tool_call_id:"call".into(), output:"done".into(), is_error:false, details:Some(json!({"jobs":[]})) },
            HarnessEvent::JobReports { jobs:vec![json!({"id":"job"})] },
            HarnessEvent::ToolImages { tool_call_id:"read".into(), images:vec![InlineImage { mime_type:"image/png".into(), data:"iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==".into() }] },
            HarnessEvent::Fatal { message:"fatal".into() },
            HarnessEvent::RequestCancelled { request_id:"req".into() },
            HarnessEvent::Notice { level:NoticeLevel::Info, text:"notice".into() },
            HarnessEvent::Limits(json!({"window":"weekly"})),
            HarnessEvent::ExtensionMessage { level:NoticeLevel::Info, title:"recall".into(), text:"text".into(), detail:"**md**".into(), markdown:true },
            HarnessEvent::Title { title:"title".into() },
            HarnessEvent::Session { native_id:"native".into() },
            HarnessEvent::Config { config:json!({"model":"fake/echo","permissionModes":[{"id":"acceptEdits"}]}) },
            HarnessEvent::Busy,
            HarnessEvent::Settled,
            HarnessEvent::Request(InteractionRequest { id:"req".into(), kind:"confirm".into(), title:"Approve".into(), message:Some("may I?".into()), options:Some(vec!["yes".into()]), option_details:Some(vec!["permit".into()]), secret:Some(false), created_at:42 }),
        ];
        let mut found = 0;
        for event in inputs {
            let json = event_json(&event).unwrap();
            match &event {
                HarnessEvent::UserMessage { text, image_count, images: _, source, interjected } => assert_eq!((json["type"].as_str(), json["text"].as_str(), json["imageCount"].as_u64(), json["source"].as_str(), json["interjected"].as_bool()), (Some("user_message"), Some(text.as_str()), image_count.map(u64::from), *source, Some(*interjected))),
                HarnessEvent::Config { config } => assert_eq!(json["config"], *config),
                HarnessEvent::ToolImages { .. } => {
                    assert!(json["images"][0]["id"].as_str().is_some_and(|id| id.len() == 32));
                    assert_eq!(json["images"][0]["mimeType"], "image/png");
                    assert!(json["images"][0].get("data").is_none());
                },
                HarnessEvent::AssistantEnd { usage: Some(usage), .. } => {
                    assert_eq!(json["usage"]["cachedInput"], usage.cache_read);
                    assert_eq!(json["usage"]["cacheWrite"], usage.cache_write);
                    assert!(json.get("error").is_none());
                },
                HarnessEvent::AssistantStart { .. } => assert_eq!(json, json!({"type":"assistant_start","model":"fake/echo"})),
                HarnessEvent::JobReports { jobs } => assert_eq!(json["jobs"], json!(jobs)),
                HarnessEvent::RequestCancelled { .. } => assert_eq!(json["outcome"], "Dismissed"),
                HarnessEvent::Request(_) => assert_eq!(json["request"]["createdAt"], 42),
                HarnessEvent::Limits(limits) => assert_eq!(json["account"], *limits),
                _ => assert!(json["type"].is_string()),
            }
            found += 1;
        }
        assert_eq!(found, 25, "all variants in the current Rust enum are exercised");
        assert_eq!(event_json(&HarnessEvent::Session { native_id:"one".into() }).unwrap(), json!({"type":"session","nativeId":"one"}));
        let task = TaskEvent { seq:9, event:HarnessEvent::RequestCancelled { request_id:"req".into() } };
        assert_eq!(task_event_json("rt-a", &task).unwrap(), json!({"remoteTaskId":"rt-a","seq":9,"event":{"type":"request_cancelled","requestId":"req","outcome":"Dismissed"}}));
        assert_eq!(event_json(&HarnessEvent::UserMessage { text:"plain".into(), image_count:None, images:vec![], source:None, interjected:false }).unwrap(), json!({"type":"user_message","text":"plain"}));
        assert_eq!(event_json(&HarnessEvent::AssistantStart { model:None }).unwrap(), json!({"type":"assistant_start"}));
    }

    #[test]
    fn bounded_history_has_real_json_byte_counts_and_precise_gap_cursors() {
        let mut history = EventHistory::default();
        for seq in 1..=(RING_MAX_EVENTS as u64 + 5) { history.record("rt", seq, HarnessEvent::Settled).unwrap(); }
        assert_eq!(history.events.len(), RING_MAX_EVENTS);
        assert_eq!(history.events.front().unwrap().seq, 6);
        assert!(history.gap(RING_MAX_EVENTS as u64 + 5, 0));
        assert!(!history.gap(RING_MAX_EVENTS as u64 + 5, 5));
        assert!(history.gap(RING_MAX_EVENTS as u64 + 5, RING_MAX_EVENTS as u64 + 6));
        for seq in 1..=2_000u64 {
            history.record("rt", 10_000 + seq, HarnessEvent::ToolUpdate { tool_call_id:"large".into(), output:"x".repeat(6 * 1024), details:None }).unwrap();
            assert!(history.bytes <= RING_MAX_BYTES);
        }
        history.record("rt", 20_000, HarnessEvent::ToolEnd { tool_call_id:"large".into(), output:"x".repeat(RING_MAX_BYTES), is_error:false, details:None }).unwrap();
        assert!(!history.events.iter().any(|event| event.seq == 20_000));
        assert!(history.gap(20_000, 19_999), "a live-only oversized event is a real replay gap");
        let retained: usize = history.events.iter().map(|entry| entry.payload.len()).sum();
        assert_eq!(history.bytes, retained);
        let recording = history.snapshot(20_000, None);
        assert_eq!(recording.next_seq, 20_000);
        assert!(!history.gap(20_000, 20_000));
        let payload = recording.payload_json("rt").unwrap();
        assert_eq!(payload.iter().map(|value| serde_json::to_vec(value).unwrap().len()).sum::<usize>(), recording.bytes);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn idempotent_open_keeps_one_real_chat_and_one_child_per_cap() {
        let f = Fixture::new();
        let host = f.host(Arc::new(ScriptedAdapter::new(&f.probe)));
        let opened = host.open("node-a", "A", &f.policy, &f.request("one", "auto-edit", 1)).await.unwrap();
        assert_eq!(opened.config["permissionMode"], "acceptEdits");
        assert_eq!(opened.native_id.as_deref(), Some("native-1"));
        let retry = host.open("node-a", "A", &f.policy, &f.request("one", "auto-edit", 1)).await.unwrap();
        assert_eq!(retry.remote_task_id, opened.remote_task_id);
        assert_eq!(f.chats.list().len(), 1);
        assert_eq!(f.probe.options.lock().unwrap().len(), 1);
        assert_eq!(host.open("node-a", "A", &f.policy, &f.request("two", "auto-edit", 1)).await.unwrap_err().code(), "limit");
        assert_eq!(f.chats.list().len(), 1);
        assert_eq!(host.list("node-a").len(), 1);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn owner_comparison_protects_prompt_subscribe_recording_and_owner() {
        let f = Fixture::new();
        let host = f.host(Arc::new(ScriptedAdapter::new(&f.probe)));
        let a = host.open("node-a", "A", &f.policy, &f.request("a", "auto-edit", 1)).await.unwrap();
        let b = host.open("node-b", "B", &f.policy, &f.request("b", "auto-edit", 1)).await.unwrap();
        host.prompt("node-b", &b.remote_task_id, "name prefix from B", "prompt").await.unwrap();
        host.prompt("node-a", &a.remote_task_id, "name prefix from A", "prompt").await.unwrap();
        for (correct, other, task) in [("node-a", "node-b", &a), ("node-b", "node-a", &b)] {
            assert_eq!(host.owner(correct, &task.remote_task_id).unwrap().node_id, correct);
            assert_eq!(host.owner(other, &task.remote_task_id).err().unwrap().code(), "not_found");
            assert_eq!(host.subscribe(other, &task.remote_task_id, 0).err().unwrap().code(), "not_found");
            assert_eq!(host.recording(other, &task.remote_task_id).err().unwrap().code(), "not_found");
            assert!(host.prompt(other, &task.remote_task_id, "wrong peer", "prompt").await.is_err());
        }
        assert_eq!(*f.probe.prompts.lock().unwrap(), ["name prefix from B", "name prefix from A"]);
        assert_eq!(host.list("node-a").len(), 1);
        assert_eq!(host.list("node-b").len(), 1);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn admission_remains_reserved_until_the_first_chat_commit() {
        let f = Fixture::new();
        let adapter = Arc::new(ScriptedAdapter::new(&f.probe));
        adapter.hold_commit(true);
        let host = Arc::new(f.host(adapter.clone()));
        let first = tokio::spawn({ let host = host.clone(); let policy = f.policy.clone(); let request = f.request("one", "auto-edit", 1); async move { host.open("node-a", "A", &policy, &request).await } });
        let adapter_wait = adapter.clone();
        tokio::time::timeout(Duration::from_secs(5), tokio::task::spawn_blocking(move || adapter_wait.await_commit())).await.unwrap().unwrap();
        let second = tokio::time::timeout(Duration::from_millis(50), host.open("node-a", "A", &f.policy, &f.request("two", "auto-edit", 1))).await;
        assert!(second.is_err(), "the second open must actually be waiting behind the first admission");
        adapter.hold_commit(false);
        assert_eq!(first.await.unwrap().unwrap().config["permissionMode"], "acceptEdits");
        assert_eq!(host.open("node-a", "A", &f.policy, &f.request("two", "auto-edit", 1)).await.unwrap_err().code(), "limit");
        assert_eq!(f.probe.options.lock().unwrap().len(), 1, "the refused second task never created a Chat");
        assert_eq!(f.chats.list().len(), 1);
        assert!(host.reservations.lock().unwrap().opening.is_empty());
    }


    struct PendingDiscovery {
        reservation_seen: std::sync::atomic::AtomicBool,
        proceed: tokio::sync::watch::Sender<bool>,
    }
    impl PendingDiscovery {
        fn new() -> Self {
            let (proceed, _) = tokio::sync::watch::channel(false);
            Self { reservation_seen: std::sync::atomic::AtomicBool::new(false), proceed }
        }
    }
    impl Discovery for PendingDiscovery {
        fn available<'a>(&'a self, harness: &'a str) -> Pin<Box<dyn Future<Output = bool> + Send + 'a>> {
            Box::pin(async move {
                self.reservation_seen.store(true, std::sync::atomic::Ordering::SeqCst);
                self.proceed.subscribe().wait_for(|allowed| *allowed).await.unwrap();
                harness == "fake"
            })
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn cancelling_after_reservation_frees_capacity_without_a_ghost() {
        let f = Fixture::new();
        let discovery = Arc::new(PendingDiscovery::new());
        let host = Arc::new(MeshTaskHost::new(Arc::clone(&f.chats), vec![Arc::new(ScriptedAdapter::new(&f.probe)) as Arc<dyn Adapter>], discovery.clone(), f.root.clone()));
        let opening = tokio::spawn({ let host = host.clone(); let policy = f.policy.clone(); let request = f.request("cancel", "auto-edit", 1); async move { host.open("node-a", "A", &policy, &request).await } });
        f.wait_for(|| discovery.reservation_seen.load(std::sync::atomic::Ordering::SeqCst)).await;
        assert_eq!(host.reservations.lock().unwrap().opening.get("node-a"), Some(&1));
        opening.abort();
        assert!(opening.await.unwrap_err().is_cancelled());
        discovery.proceed.send_replace(true);
        assert!(host.reservations.lock().unwrap().opening.is_empty());
        assert!(host.tasks.lock().unwrap().entries.is_empty());
        assert!(f.chats.list().is_empty());
        assert!(host.tasks.lock().unwrap().idempotent.is_empty());
        let opened = host.open("node-a", "A", &f.policy, &f.request("retry", "auto-edit", 1)).await.unwrap();
        assert!(host.recording("node-a", &opened.remote_task_id).unwrap().events.is_empty());
        assert_eq!(f.chats.list().len(), 1);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn failed_configuration_removes_pending_task_and_late_events() {
        let f = Fixture::new();
        let adapter = Arc::new(ScriptedAdapter::new(&f.probe));
        adapter.probe.fail_config.store(true, std::sync::atomic::Ordering::SeqCst);
        let host = f.host(adapter.clone());
        let error = host.open("node-a", "A", &f.policy, &f.request("denied", "auto-edit", 1)).await.unwrap_err();
        assert_eq!(error.code(), "invalid_params");
        assert!(f.chats.list().is_empty(), "the real failed launch was removed");
        assert!(host.tasks.lock().unwrap().entries.is_empty());
        assert!(host.reservations.lock().unwrap().opening.is_empty());
        adapter.late(HarnessEvent::Settled);
        let (failed_id, sender) = LAST_REGISTERED.lock().unwrap().take().unwrap();
        assert!(host.owner("node-a", &failed_id).is_err());
        tokio::time::timeout(Duration::from_secs(2), tokio::task::yield_now()).await.unwrap();
        assert!(host.owner("node-a", &failed_id).is_err());
        assert_eq!(host.recording("node-a", &failed_id).unwrap_err().code(), "not_found");
        assert!(host.subscribe("node-a", &failed_id, 0).is_err());
        assert!(host.tasks.lock().unwrap().entries.is_empty(), "an event cannot recreate the dead task");
        drop(sender);
        adapter.probe.fail_config.store(false, std::sync::atomic::Ordering::SeqCst);
        let opened = host.open("node-a", "A", &f.policy, &f.request("retry", "auto-edit", 1)).await.unwrap();
        assert!(host.recording("node-a", &opened.remote_task_id).unwrap().events.is_empty());
        assert_eq!(f.chats.list().len(), 1);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn subscribe_replays_real_stream_once_without_live_duplicates() {
        let f = Fixture::new();
        let adapter = Arc::new(ScriptedAdapter::new(&f.probe));
        let host = f.host(adapter.clone());
        let opened = host.open("node-a", "A", &f.policy, &f.request("one", "auto-edit", 1)).await.unwrap();
        let mut first = host.subscribe("node-a", &opened.remote_task_id, 0).unwrap();
        assert!(first.replay.events.is_empty());
        adapter.late(HarnessEvent::Busy);
        assert_eq!(first.recv().await.unwrap().seq, 1);
        adapter.late(HarnessEvent::AssistantDelta { field:DeltaField::Text, delta:"hello".into() });
        adapter.late(HarnessEvent::Settled);
        f.wait_for(|| host.recording("node-a", &opened.remote_task_id).map(|recording| recording.next_seq == 3).unwrap_or(false)).await;
        let mut next = host.subscribe("node-a", &opened.remote_task_id, 0).unwrap();
        assert_eq!(next.replay.events.len(), 3);
        assert!(!next.gap);
        assert_eq!(next.after_seq, 3);
        assert!(matches!(next.live.try_recv(), Err(broadcast::error::TryRecvError::Empty)));
        adapter.late(HarnessEvent::Settled);
        assert_eq!(next.recv().await.unwrap().seq, 4);
        let recording = host.recording("node-a", &opened.remote_task_id).unwrap();
        assert_eq!(recording.next_seq, 4);
        let json = recording.payload_json(&opened.remote_task_id).unwrap();
        assert_eq!(json.iter().map(|payload| serde_json::to_vec(payload).unwrap().len()).sum::<usize>(), recording.bytes);
        assert!(json.iter().all(|payload| payload["remoteTaskId"] == opened.remote_task_id && payload["event"]["type"].is_string()));
        assert_eq!(host.owner("node-a", &opened.remote_task_id).unwrap().chat.items().len(), 0);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn mode_free_readonly_launch_works_and_inherent_ro_never_becomes_editable() {
        let f = Fixture::new();
        let host = f.host(Arc::new(ScriptedAdapter::new(&f.probe).without_modes()));
        host.open("node-a", "A", &f.policy, &f.request("read", "read-only", 1)).await.unwrap();
        assert!(f.probe.options.lock().unwrap()[0].read_only, "OpenChat.read_only enforces the requested launch, not an invented permission mode");
        let f = Fixture::new();
        let adapter = Arc::new(ScriptedAdapter::new(&f.probe).without_modes().read_only_default());
        let host = f.host(adapter);
        assert_eq!(host.open("node-a", "A", &f.policy, &f.request("writable", "auto-edit", 1)).await.unwrap_err().code(), "denied");
        assert!(f.chats.list().is_empty());
        host.open("node-a", "A", &f.policy, &f.request("read", "read-only", 1)).await.unwrap();
        assert!(f.probe.options.lock().unwrap()[0].read_only);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn default_fake_readonly_support_keeps_modes_and_launch_ceiling() {
        let f = Fixture::new();
        let host = f.host(Arc::new(ScriptedAdapter::new(&f.probe)));
        let editable = host.open("node-a", "A", &f.policy, &f.request("edit", "auto-edit", 2)).await.unwrap();
        assert_eq!(editable.config["permissionMode"], "acceptEdits");
        assert!(!f.probe.options.lock().unwrap()[0].read_only);
        let readonly = host.open("node-a", "A", &f.policy, &f.request("read", "read-only", 2)).await.unwrap();
        assert_eq!(readonly.config["permissionMode"], "default");
        assert!(f.probe.options.lock().unwrap()[1].read_only);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_session_announced_after_open_appears_on_the_idempotent_retry() {
        let mut f = Fixture::new();
        f.probe.synchronous_session = false;
        let adapter = Arc::new(ScriptedAdapter::new(&f.probe));
        let host = f.host(adapter.clone());
        let first = host.open("node-a", "A", &f.policy, &f.request("late", "auto-edit", 1)).await.unwrap();
        assert!(first.native_id.is_none(), "a launching adapter can legitimately have no session id yet");
        adapter.late(HarnessEvent::Session { native_id: "session-later".into() });
        f.wait_for(|| host.owner("node-a", &first.remote_task_id).unwrap().chat.session_id().is_some()).await;
        let reopened = host.open("node-a", "A", &f.policy, &f.request("late", "auto-edit", 1)).await.unwrap();
        assert_eq!(reopened.remote_task_id, first.remote_task_id);
        assert_eq!(reopened.native_id.as_deref(), Some("session-later"));
        assert_eq!(f.chats.list().len(), 1, "a late session does not cause another child");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn target_policy_blocks_harnesses_requests_and_clamps_the_ceiling() {
        let f = Fixture::new();
        let host = f.host(Arc::new(ScriptedAdapter::new(&f.probe)));
        let mut denied = f.policy.clone();
        denied.harnesses.retain(|id| id != "fake");
        assert_eq!(host.open("node-a", "A", &denied, &f.request("harness", "auto-edit", 1)).await.unwrap_err().code(), "denied");
        let mut ask = f.policy.clone();
        ask.caps.retain(|cap| cap != "task.run");
        ask.ask.push("task.run".into());
        assert_eq!(host.open("node-a", "A", &ask, &f.request("cap", "auto-edit", 1)).await.unwrap_err().code(), "needs_approval");
        let mut few = f.policy.clone();
        few.max_tasks = 1;
        assert_eq!(host.open("node-a", "A", &few, &f.request("first", "auto-edit", few.max_tasks)).await.unwrap().config["permissionMode"], "acceptEdits");
        assert_eq!(host.open("node-a", "A", &few, &f.request("second", "auto-edit", few.max_tasks)).await.unwrap_err().code(), "limit");
        let mut read_only = f.policy.clone();
        read_only.permission_ceiling = "read-only".into();
        let held = host.open("node-b", "B", &read_only, &f.request("clamp", "auto-edit", 9)).await.unwrap();
        assert_eq!(held.config["permissionMode"], "default");
        assert!(f.probe.options.lock().unwrap().last().unwrap().read_only);
    }
}
