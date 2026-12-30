//! One live chat as the server keeps it (`src/server/chats/chat.ts`): the items a
//! client draws, the event log every stream replays from, and the status of the
//! run. It draws what the adapter states and nothing else.
use awui_core::process::blocking;
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};
use tokio::sync::broadcast;

use awui_core::workspaces::WorkspaceInfo;

use crate::fake::FAKE_MODEL;
#[cfg(test)]
use crate::fake::FakeAdapter;
pub use awui_orchestrate::lifecycle::DelegateRequest;
/// An in-process harness's only delegation transport: the server turns the event into the
/// same stored task its token-gated endpoint creates, rather than a shadow in-memory row.
pub type ToolEnvHook = Arc<dyn Fn() -> Option<Vec<(String, String)>> + Send + Sync>;
pub type RenderEnvHook = Arc<dyn Fn(&str) -> Option<Vec<(String, String)>> + Send + Sync>;
pub type ChatOpenHook = Arc<dyn Fn(&str) + Send + Sync>;
/// The subscription limits a harness reported during a run, with the harness's id.
pub type ChatLimitsHook = Arc<dyn Fn(&str, Value) + Send + Sync>;
pub type ChatStructuralHook = Arc<dyn Fn(std::sync::Weak<Chat>) + Send + Sync>;
pub type ChatSettledHook = Arc<dyn Fn(&Arc<Chat>) + Send + Sync>;
/// Earlier notes for a prompt (the memory book's recallFor), never failing; "" when there are none.
pub type ChatRecallHook = Arc<dyn Fn(&Chat, &str) -> String + Send + Sync>;
pub type ChatLifecycleHook = Arc<dyn Fn(&Arc<Chat>, ChatLifecycle) + Send + Sync>;
/// Server-owned work that still needs this chat (a handover lock, a fallback offer, an ownership guard).
pub type ChatBusyHook = Arc<dyn Fn(&Chat) -> bool + Send + Sync>;
/// Told when a chat parks its child (tokens and cached secrets are dropped there).
pub type ChatParkHook = Arc<dyn Fn(&Chat) + Send + Sync>;

/// Why a command got no harness child.
#[derive(Debug, Clone)]
pub struct WakeError { pub status: u16, pub code: &'static str, pub message: String }
impl WakeError {
    pub fn new(status: u16, code: &'static str, message: impl Into<String>) -> Self { Self { status, code, message: message.into() } }
}
pub type DelegateHook = Arc<dyn Fn(&Arc<Chat>, DelegateRequest) + Send + Sync>;

#[derive(Debug, Clone, PartialEq)]
pub enum ChatLifecycle {
    Started,
    Asked(Value),
    Done(Option<String>),
    Failed(Option<String>),
}

/// The first line of the newest answer or error notice, as the reference's push text does.
fn last_line(items: &[Value], notice: bool) -> Option<String> {
    for item in items.iter().rev() {
        if item.get("kind").and_then(Value::as_str) == Some("user") { return None; }
        let text = if notice && item.get("kind").and_then(Value::as_str) == Some("notice") && item.get("level").and_then(Value::as_str) == Some("error") {
            item.get("text").and_then(Value::as_str).unwrap_or("")
        } else if !notice && item.get("kind").and_then(Value::as_str) == Some("assistant") {
            item.get("text").and_then(Value::as_str).unwrap_or("")
        } else { continue };
        for line in text.split('\n') {
            let line = line.trim_start_matches(|ch: char| ch.is_whitespace() || matches!(ch, '>' | '#' | '*' | '+' | '-')).trim_matches(|ch| matches!(ch, '*' | '_' | '`' | ' '));
            if line.is_empty() { continue; }
            return Some(if line.chars().count() > 140 { format!("{}…", line.chars().take(139).collect::<String>()) } else { line.to_string() });
        }
    }
    None
}
use crate::types::{Adapter, LiveChat};
use crate::types::{Capabilities,HarnessEvent,NoticeLevel,StepUsage};

/// The event log's capacity: how far behind a reconnecting client may fall.
const LOG_CAPACITY: usize = 4096;
/// How long a viewer count holds before it is announced. A page that swaps one stream for another (a reload, Make main)
/// is seen twice until its old socket closes, and Chromium keeps a dropped one up to 5 s to drain it.
const VIEWERS_SETTLE: std::time::Duration = std::time::Duration::from_secs(6);
/// What goes when a usage limit resets: the harness carries on from the cut
/// (`CONTINUE_TEXT` in the reference's own `shared/limit-stop.ts`).
const CONTINUE_TEXT: &str = "Continue from where you stopped.";
/// A call's output and arguments, as `agent-events.ts` bounds them.
const MAX_TOOL_OUTPUT_CHARS: usize = 16_000;
/// A run's context is read as its calls end, at most this often: some harnesses count the session to answer.
const CONTEXT_LIVE_MS: i64 = 3000;
/// Per-turn context readings kept, as `MAX_CONTEXT_HISTORY` in the shared protocol.
const MAX_CONTEXT_HISTORY: usize = 200;

/// When the context is read: a turn or a compaction just ended, something else moved it, or a run goes on.
#[derive(Clone, Copy, PartialEq, Eq)]
enum ContextAt { Settled, Changed, Live }
/// Subscribers are dropped when they fall this far behind; they then take a snapshot.
const BROADCAST_CAPACITY: usize = 1024;

/// One log entry a stream sends as `id: <n>\nevent: chat\ndata: <json>`.
#[derive(Debug, Clone)]
pub struct Frame {
    pub id: u64,
    event: Arc<std::sync::OnceLock<Value>>,
    kind: FrameKind,
    bytes: Arc<bytes::Bytes>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FrameKind {
    Snapshot,
    Status,
    Other,
}

impl Frame {
    /// Serialize the whole SSE message while assigning its cursor. Every receiver and replay
    /// shares these bytes; serializing the event per subscriber would repeat the same work.
    fn new(id: u64, event: Value) -> Self {
        let kind = match event.get("type").and_then(Value::as_str) {
            Some("snapshot") => FrameKind::Snapshot,
            Some("status") => FrameKind::Status,
            _ => FrameKind::Other,
        };
        let data = serde_json::to_vec(&event).unwrap_or_else(|_| b"{}".to_vec());
        let mut wire = format!("id: {id}\nevent: chat\ndata: ").into_bytes();
        wire.extend_from_slice(&data);
        wire.extend_from_slice(b"\n\n");
        let event_cell = std::sync::OnceLock::new();
        let _ = event_cell.set(event);
        Self { id, event: Arc::new(event_cell), kind, bytes: Arc::new(bytes::Bytes::from(wire)) }
    }

    /// A snapshot frame from an already serialized snapshot body: the event stays bytes until a
    /// reader asks for it, so a chat receiver that only watches status never parses the transcript.
    fn snapshot(id: u64, body: &str) -> Self {
        let mut wire = format!("id: {id}\nevent: chat\ndata: {{\"type\":\"snapshot\",\"snapshot\":").into_bytes();
        wire.extend_from_slice(body.as_bytes());
        wire.push(b'}');
        wire.extend_from_slice(b"\n\n");
        Self { id, event: Arc::new(std::sync::OnceLock::new()), kind: FrameKind::Snapshot, bytes: Arc::new(bytes::Bytes::from(wire)) }
    }

    /// The event's already serialized bytes, shared by the log and every subscriber.
    pub fn bytes(&self) -> bytes::Bytes {
        (*self.bytes).clone()
    }

    /// The event's `type`, known without parsing a snapshot frame.
    pub fn kind(&self) -> &'static str {
        match self.kind {
            FrameKind::Snapshot => "snapshot",
            FrameKind::Status => "status",
            FrameKind::Other => "other",
        }
    }

    /// The event itself. Ordinary frames carry it from creation; a snapshot parses it on first use.
    pub fn event(&self) -> &Value {
        self.event.get_or_init(|| {
            let prefix = format!("id: {}\nevent: chat\ndata: ", self.id).len();
            let end = self.bytes.len().saturating_sub(2);
            serde_json::from_slice(&self.bytes[prefix..end]).unwrap_or(Value::Null)
        })
    }
}

/// A chat's live frame receiver. Its drop records when the last viewer left, so the idle
/// reaper's clock starts at the disconnect rather than at the last message or event.
#[derive(Debug)]
pub struct Subscription {
    inner: Option<broadcast::Receiver<Frame>>,
    chat: Option<std::sync::Weak<Chat>>,
}

impl Subscription {
    /// A receiver for a channel with no owning chat (an offline external view): dropping it records nothing.
    pub fn detached_with(inner: broadcast::Receiver<Frame>) -> Self {
        Self { inner: Some(inner), chat: None }
    }
}

impl std::ops::Deref for Subscription {
    type Target = broadcast::Receiver<Frame>;
    fn deref(&self) -> &Self::Target { self.inner.as_ref().expect("receiver until drop") }
}

impl std::ops::DerefMut for Subscription {
    fn deref_mut(&mut self) -> &mut Self::Target { self.inner.as_mut().expect("receiver until drop") }
}

impl Drop for Subscription {
    fn drop(&mut self) {
        // Drop the inner receiver first: receiver_count must see this disconnect before the clock records it.
        let _ = self.inner.take();
        if let Some(chat) = self.chat.as_ref().and_then(std::sync::Weak::upgrade) && chat.viewers() == 0 { chat.note_viewer_left(); }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Idle,
    Running,
    /// Stopped by a person, and the harness has not said yet that the run is over.
    Stopping,
    Starting,
    Compacting,
    Error,
    Disposed,
}

impl Status {
    pub fn as_str(self) -> &'static str {
        match self {
            Status::Idle => "idle",
            Status::Running => "running",
            Status::Stopping => "stopping",
            Status::Starting => "starting",
            Status::Compacting => "compacting",
            Status::Error => "error",
            Status::Disposed => "disposed",
        }
    }

    /// The harness is at work in this chat: an ordinary prompt has to wait.
    pub fn is_busy(self) -> bool { matches!(self, Status::Running | Status::Stopping | Status::Compacting) }
}

/// How long a stop waits for the harness to say the run is over, before the chat calls it over (the reference's
/// `SETTLE_TIMEOUT_MS`).
const SETTLE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(20);

/// A stop on its way: which one, the reply it cut, and whether it stopped a run (not a compaction between runs).
#[derive(Debug)]
struct Stop {
    seq: u64,
    reply: Option<usize>,
    ran: bool,
}

#[derive(Debug)]
/// Images sent into or behind a run, until the harness echoes their prompt: most echo only a count.
struct PendingSteerImages {
    request: String,
    /// A queued follow-up is echoed by a later run, so the end of this one keeps its pictures.
    queued: bool,
    text: String,
    images: Vec<Value>,
}

#[derive(Debug)]
struct State {
    status: Status,
    items: Vec<Value>,
    session_id: Option<String>,
    /// `session_id` is the one asked for, and the harness has not answered with it yet.
    reopening: bool,
    title: String,
    run_started_at: Option<i64>,
    /// When someone last talked in this chat here (a prompt sent, a reply finished), in
    /// milliseconds; `None` until then. A session list orders by it, and opening an old
    /// session is not talking in it: the saved session's own date stands until this is set.
    talked_at: Option<i64>,
    /// The record's newest item, or the moment a chat with no record was made: the date of a
    /// chat nobody has talked in here and no saved session dates.
    last_activity: i64,
    next_item: u64,
    /// The item an open assistant reply streams into. It does not exist until the
    /// reply says something: a run that answers nothing leaves no empty bubble.
    stream_item: Option<usize>,
    /// The model `assistant_start` named, so the item it creates later carries it.
    current_model: Option<String>,
    /// The model picked for the chat. `current_model` is one step's and is cleared when that step ends.
    picked_model: Option<String>,
    /// The mode the composer's permission picker shows, and the thinking level beside it. Held here
    /// because a change must survive the next snapshot, not only the frame that announced it.
    permission_mode: String,
    thinking_level: String,
    /// The harness's queue: steering for this run, follow-ups for the next.
    queue: (Vec<String>, Vec<String>),
    links: queue_links::Links,
    /// The harness's own status lines, by key: a provider wait, a retry, a compaction.
    extension_status: std::collections::BTreeMap<String, String>,
    /// The next prompt offered for the empty composer, until anything else starts.
    suggestion: Option<String>,
    /// The last context reading (what the ring draws) and the recent ones (the sparkline).
    context: Option<Value>,
    context_history: Vec<Value>,
    /// When a run last had its context read, and a count of the asks, so a slow answer never replaces a newer one.
    context_live_at: i64,
    context_asked: u64,
    context_shown: u64,
    pending: Vec<Value>,
    /// The prompt this chat just sent, waiting for a harness that echoes it back. ACP agents do
    /// (Grok's own does), and the echo must not become a second row: the person said it once.
    expected_echo: Option<(String, String)>,
    steer_images: Vec<PendingSteerImages>,
    /// The arguments of the calls still open, whole: the row keeps only a bounded text of them.
    tool_args: std::collections::HashMap<String, Arc<Value>>,
    usage: Option<Value>,
    /// The user's scheduled carry-on after a usage limit resets. The timer lives on
    /// the chat, so it fires with no viewer attached; null means none.
    continue_at: Option<i64>,
    /// A compaction inside a run: the status returns to running when it ends, as pi's does.
    ran_before_compact: bool,
    /// Steps that run after this run settles, even with no page open (the composer's Then).
    chain: Vec<Value>,
    /// Why the chain waits; None means it goes on by itself.
    chain_paused: Option<String>,
    /// The step just sent from the chain, until its run settles: a harness that refuses it gives it back.
    chain_sent: Option<Value>,
    /// This chat's own accounts at their usage limit, as last read.
    limited_accounts: Vec<String>,
    /// When the current model step started and when its first token arrived: the panel's timing.
    step_started_at: Option<i64>,
    first_token_at: Option<i64>,
    /// The tasks this chat delegated, as the composer's panel reads them.
    delegated: Vec<Value>,
    /// Set on a delegated child: who started it, so its header says where it came from.
    lineage: Option<Value>,
    disposed_reason: Option<String>,
    /// A secret form's answered value, used only to refuse its repetition in bot memory.
    /// Bounded and in-memory only: it never enters snapshots or a transcript.
    secret_answers: Vec<String>,
    /// A routine that answers QUIET settles without producing a phone note.
    quiet: bool,
    /// Reopened with no stored transcript to show: the harness is replaying it, once.
    awaiting_replay: bool,
    /// A person stopped the run. A later Settled must not count as a fresh completion.
    stopped: bool,
    /// The stop under way while the status says `Stopping`, and how many there have been.
    stopping: Option<Stop>,
    stops: u64,
    /// The harness rejected a contend-while-running prompt before accepting a turn.
    rejected: bool,
    /// The notice row a rejection wrote (its id and the harness's message), until the
    /// adapter's own error notice for it arrives and words it instead of adding a second row.
    rejection_notice: Option<(String, String)>,
    /// The user item whose prompt carried recalled notes the agent still has in context;
    /// None asks the next prompt for them. Cleared by a finished compaction or a cut that takes it.
    recalled_in: Option<String>,
}


/// How a pause for a usage limit begins, which its end recognises.
const LIMITED_CHAIN: &str = "The provider is limited";
fn limited_reason(accounts: &[String]) -> String {
    format!("{LIMITED_CHAIN} ({}); queued work waits until expiry or manual Continue", accounts.join(", "))
}
fn is_handoff_step(step: &Value) -> bool { step["kind"] == "handoff" }

/// Take one context reading; the event the viewers are told, or nothing when it says what they already have.
fn take_context(held: &mut Option<Value>, history: &mut Vec<Value>, reading: Value, running: bool) -> Option<Value> {
    let context = crate::context_reading::carry_parts(held.as_ref(), reading);
    let figure = |of: &Value, key: &str| of.get(key).and_then(Value::as_f64);
    let by = if figure(&context, "tokens").is_some() { "tokens" } else { "percent" };
    let now = figure(&context, by);
    let point = !running && now.is_some() && history.last().is_none_or(|last| figure(last, by) != now);
    let context = (!context.is_null()).then_some(context);
    if !point && context == *held { return None }
    *held = context;
    let mut event = json!({ "type": "context", "context": held });
    if point {
        history.push(json!({ "percent": event["context"]["percent"], "tokens": event["context"]["tokens"] }));
        let extra = history.len().saturating_sub(MAX_CONTEXT_HISTORY);
        history.drain(..extra);
    } else {
        event["interim"] = json!(true);
    }
    Some(event)
}

impl State {
    /// Side-effect-free: whether this chat still holds work that closing it would lose.
    fn has_outstanding_work(&self) -> bool {
        if self.status == Status::Starting || self.status.is_busy() { return true; }
        if self.run_started_at.is_some() || self.awaiting_replay { return true; }
        if !self.tool_args.is_empty() || !self.pending.is_empty() { return true; }
        if !self.queue.0.is_empty() || !self.queue.1.is_empty() || !self.steer_images.is_empty() { return true; }
        if self.continue_at.is_some() || !self.chain.is_empty() { return true; }
        if self.delegated.iter().any(|task| matches!(task.get("state").and_then(Value::as_str), Some("working" | "waiting_for_user" | "waiting_for_children"))) { return true; }
        self.items.iter().any(|item| {
            if item.get("kind").and_then(Value::as_str) != Some("tool") { return false; }
            let job_running = item.get("jobs").and_then(Value::as_array).is_some_and(|jobs| jobs.iter().any(|job| job.get("status").and_then(Value::as_str) == Some("running")));
            let run_live = item.get("subagents").and_then(|info| info.get("runs")).and_then(Value::as_array).is_some_and(|runs| runs.iter().any(|run| matches!(run.get("status").and_then(Value::as_str), Some("running" | "pending"))));
            job_running || run_live
        })
    }

    /// A fallback offer still waiting for the person's answer, after the newest prompt.
    fn has_pending_fallback_offer(&self) -> bool {
        self.items.iter().rev().take_while(|item| item.get("kind").and_then(Value::as_str) != Some("user")).any(|item| item.get("fallback").is_some_and(Value::is_object))
    }
}

#[derive(Debug)]
struct Log {
    frames: std::collections::VecDeque<Frame>,
    next: u64,
}

/// The newest call with this id, for the output it streams.
fn tool_of<'a>(items: &'a mut [Value], id: &str) -> Option<&'a mut Value> {
    items.iter_mut().rev().find(|item| item["kind"] == "tool" && item["id"] == id)
}

/// Whether a stream's cursor still sits inside the replay window (chat.ts's `canReplay`):
/// not past the newest event, and no older than the oldest frame kept — a cursor one
/// before the oldest has seen every frame the log dropped.
fn in_window(log: &Log, last: u64) -> bool {
    let oldest = log
        .frames
        .front()
        .map_or(log.next.saturating_add(1), |frame| frame.id);
    last <= log.next && last.saturating_add(1) >= oldest
}

/// Where this chat's child is. A park and a wake each hold the phase until they are done, and every command waits
/// for them: a prompt never meets a child on its way out, and one session never gets two.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase { Live, Parking, Parked, Waking, Closed }

struct Lifecycle {
    phase: Phase,
    /// Why the last wake failed: the answer for every command that waited on it.
    refused: Option<WakeError>,
}

/// What a parked chat still answers with, read from its child just before that went.
struct Parked {
    config: Option<Value>,
    models: Option<Value>,
    todos: Vec<crate::types::TodoItem>,
    commands: Vec<Value>,
    /// The saved session as the child left it: another one at the wake means someone else carried it on.
    tail: Option<String>,
}

/// How long a parked chat's harness gets to resume its session.
const WAKE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);

/// One conversation with an adapter's session.
pub struct Chat {
    pub chat_id: String,
    pub harness_id: String,
    pub workspace: WorkspaceInfo,
    capabilities: Capabilities,
    /// The open chat behind the registry's trait; None while parked (child released, shell kept).
    live: Mutex<Option<Arc<dyn LiveChat>>>,
    /// The child options this chat opened with, reused by a wake.
    open_options: Mutex<crate::types::OpenChat>,
    lifecycle: Mutex<Lifecycle>,
    /// Told whenever `lifecycle` moves.
    moved: std::sync::Condvar,
    /// Told whenever an event moves the status, for whoever waits out a stop.
    status_moved: tokio::sync::Notify,
    parked: Mutex<Option<Parked>>,
    /// The session was given something a fresh child would not come back with: a pinned account, another
    /// permission mode. Its child stays.
    unreplayable: std::sync::atomic::AtomicBool,
    /// The permission mode a person picked here, followed as the chat's mode changes; None while nobody has.
    kept_mode: Mutex<Option<String>>,
    /// When this chat last did anything, in milliseconds: the idle cleanup's clock.
    idle_since: std::sync::atomic::AtomicI64,
    /// Bumped on every release and wake, so a late event from an old child is dropped.
    generation: std::sync::atomic::AtomicU64,
    /// The event pump's abort handle, so a detach stops the old generation.
    pump: Mutex<Option<tokio::task::AbortHandle>>,
    /// The running jobs that write a file of their own (`job_files.rs`), and what each said last. A task reads
    /// them once a second while there are any.
    job_files: Mutex<std::collections::HashMap<String, crate::job_files::Followed>>,
    /// The events the pump reads, for a stop to take the ones already waiting (`drain`). The pump owns them.
    inbox: Mutex<std::sync::Weak<Mutex<tokio::sync::mpsc::UnboundedReceiver<HarnessEvent>>>>,
    /// The runtime that started the original pump, used by a wake from a non-runtime thread.
    runtime: Option<tokio::runtime::Handle>,
    state: Mutex<State>,
    log: Mutex<Log>,
    tx: broadcast::Sender<Frame>,
    /// A person ran a turn in this chat through this server. The sidebar lists such a
    /// session; one found on disk is browsed instead until someone works in it.
    ran_here: std::sync::atomic::AtomicBool,
    /// When this chat last had activity or a reader: the idle reaper's own clock.
    last_seen: std::sync::atomic::AtomicI64,
    /// The overview stream this chat announces its own status changes on, so a sidebar
    /// stops drawing a finished run as running.
    overview: Option<Arc<OverviewSink>>,
    /// A chat the server made for itself (a briefing writer, a PR writer): never in the
    /// person's session list, never a tab. It is removed when its work is done.
    hidden: std::sync::atomic::AtomicBool,
    /// File checkpoints, when the server keeps them: a snapshot before each prompt.
    pub checkpoints: Option<Arc<crate::checkpoints::ChatCheckpoints>>,
    /// Whether a model refresh was taken since this chat opened.
    refreshed: std::sync::atomic::AtomicBool,
    /// The viewer count clients were last told, and the count last seen with when it became that.
    viewers_said: std::sync::atomic::AtomicUsize,
    viewers_seen: Mutex<(usize, tokio::time::Instant)>,
    /// Set when this chat is a side question asked beside another: its own metadata, never the
    /// parent's content (the reference's SideAttachment).
    side: Mutex<Option<SideMeta>>,
    /// Set on a chat a side chat belongs to: its bounded children, as the panel lists them.
    side_chats: Mutex<Value>,
    /// Optional late decisions for settled calls. Shared by every chat on this server;
    /// the service's own config switch makes a disabled server inert before any request.
    normalizer: Option<Arc<crate::normalizer::service::NormalizerService>>,
    adapter: Option<std::sync::Weak<dyn Adapter>>,
    orchestration_token: Mutex<Option<String>>,
    /// Server-assigned bot ownership. A tool argument can ask whose proposal this chat may create,
    /// but only the bot actually bound here can receive it.
    bot: Mutex<Option<(String, String, String)>>,
    /// A late normalizer update needs this chat alive until it applies. Weak, never a cycle.
    self_ref: std::sync::OnceLock<std::sync::Weak<Chat>>,
    fallback_handoff: Mutex<bool>,
    seen_fallback: Mutex<Option<String>>,
    /// Registry for lifecycle callbacks; the reference itself remains a Weak link.
    registry: Option<std::sync::Weak<Chats>>,
    /// Earlier notes for a prompt, installed by the server when memory is wired.
    recall: Option<ChatRecallHook>,
    /// Whether chats offer a suggested next prompt; read per run.
    suggestions: Option<Arc<dyn Fn() -> bool + Send + Sync>>,
    /// True when a Board room owns this chat (hidden from ordinary routes, never recalls).
    owned: std::sync::atomic::AtomicBool,
    /// True when the server opened this chat for its own work (a briefing or PR writer).
    purpose: std::sync::atomic::AtomicBool,
    /// Short-lived owner operations (a send, a close, a handoff): work the idle cleanup must not take.
    reservations: std::sync::atomic::AtomicUsize,
    /// When the last viewer left; None while someone is watching.
    unviewed_since: std::sync::atomic::AtomicI64,
    /// The close in flight or done: a repeated close waits for it instead of starting another teardown.
    closing: Mutex<Option<Arc<CloseGate>>>,
}

/// One explicit close's completion, shared by every caller that asks while it runs.
#[derive(Default)]
struct CloseGate {
    done: Mutex<bool>,
    wake: std::sync::Condvar,
}

/// A short-lived owner operation holding a chat from the idle reaper; dropping it releases the hold.
pub struct WorkClaim(Arc<Chat>);

impl Drop for WorkClaim {
    fn drop(&mut self) { self.0.reservations.fetch_sub(1, std::sync::atomic::Ordering::SeqCst); }
}

/// A command's hold on its chat's child: nothing parks or reaps the chat until it is dropped.
struct Hold<'a>(&'a Chat);

impl Drop for Hold<'_> {
    fn drop(&mut self) {
        self.0.idle_since.store(now_ms(), std::sync::atomic::Ordering::SeqCst);
        self.0.reservations.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
    }
}

pub struct HandoffClaim<'a>(&'a Chat);

impl Drop for HandoffClaim<'_> {
    fn drop(&mut self) {
        if let Ok(mut busy) = self.0.fallback_handoff.lock() { *busy = false; }
    }
}

/// A side chat's attachment: what its own pane labels it with, and its durable store key.
#[derive(Debug, Clone, PartialEq)]
pub struct SideMeta {
    /// The durable side id: the store's key, and what a discard names.
    pub id: String,
    /// The parent's stable native session (`harnessId:nativeId`).
    pub parent_session_id: String,
    /// True only when the harness enforces read-only; a chat merely asked to change nothing says false.
    pub read_only: bool,
    /// `fork`, `seed`, or `brief`.
    pub context_mode: String,
    /// The parent turn this side chat was opened on; None for a slash-created one.
    pub anchor_turn: Option<i64>,
    pub through_turn: i64,
    /// How many of its first prompts are copies of the parent's, once they are in; None on a record older than this.
    pub inherited_turns: Option<i64>,
    pub created_at: i64,
}

/// A v4-shaped uuid: 16 random bytes with the version and variant bits set.
pub fn uuid_v4() -> String {
    let mut bytes: [u8; 16] = rand::random();
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    format!(
        "{}-{}-{}-{}-{}",
        &hex[..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..]
    )
}

pub(crate) fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// A new item id: the chat's name plus a counter, unique inside the log.
/// What an answer says in words, as the reference's `describeAnswer` does: the option's own text
/// for a choice, and approved/denied for a yes-or-no card.
/// How a request's answer is recorded, in the reference's own words — a client draws this exactly
/// as it stands, so the capitalisation and the quotes are part of the contract.
fn describe_answer(request: &Value, answer: &Value) -> String {
    match answer.get("kind").and_then(|kind| kind.as_str()) {
        Some("cancel") => "Dismissed".to_string(),
        Some("select") => {
            let value = answer.get("value").and_then(|value| value.as_str()).unwrap_or("");
            format!("Chose \u{201c}{value}\u{201d}")
        }
        Some("form") => "Submitted".to_string(),
        Some("confirm") => {
            if answer.get("confirmed").and_then(|confirmed| confirmed.as_bool()) == Some(true) {
                "Approved".to_string()
            } else {
                "Denied".to_string()
            }
        }
        _ => {
            if request.get("kind").and_then(|kind| kind.as_str()) == Some("editor") {
                "Edited".to_string()
            } else {
                "Answered".to_string()
            }
        }
    }
}

/// Whether this answer is the request's explicit Deny (the reference's `isDenial`): a
/// confirm's false, or the Deny option of a two-option Approve/Deny select.
fn is_denial(request: &Value, answer: &Value) -> bool {
    match request.get("kind").and_then(Value::as_str) {
        Some("confirm") => answer.get("confirmed").and_then(Value::as_bool) == Some(false),
        Some("select") => {
            let options = request.get("options").and_then(Value::as_array).cloned().unwrap_or_default();
            let has = |word: &str| options.iter().any(|option| option.as_str().is_some_and(|option| option.eq_ignore_ascii_case(word)));
            if options.len() != 2 || !has("approve") || !has("deny") {
                return false;
            }
            let deny = options
                .iter()
                .find_map(|option| option.as_str().filter(|option| option.eq_ignore_ascii_case("deny")))
                .unwrap_or("Deny");
            answer.get("kind").and_then(Value::as_str) == Some("select")
                && answer.get("value").and_then(Value::as_str) == Some(deny)
        }
        _ => false,
    }
}

/// What a chat is called until its harness names it: the opening of its first prompt, without recalled notes.
fn first_user_text(items: &[Value]) -> String {
    items.iter().find(|item| item["kind"] == "user").and_then(|item| item["text"].as_str())
        .map(|text| crate::history::cut_utf16(awui_core::envelope::visible_of_prompt(text).as_str(), 80)).unwrap_or_default()
}

/// The row that shows what a prompt brought from the memory book. Named by its prompt: a reload draws the same
/// row, and no counted id is taken from the harness's own.
fn recall_row(user_id: &str, sent: &str, at: Option<i64>) -> Option<Value> {
    let block = awui_core::envelope::memory_block_of(sent)?;
    let (title, text, detail, markdown) = crate::history::extension_message(None, Some(&Value::String(block)))?;
    let mut row = json!({ "kind": "notice", "id": format!("{user_id}-memory"), "level": "info", "title": title, "text": text, "detail": detail });
    if markdown { row["detailFormat"] = json!("markdown"); }
    if let Some(at) = at { row["at"] = json!(at); }
    Some(row)
}

/// A stored transcript with each prompt as the person wrote it and its recalled notes as a row after it, and the
/// last prompt that carried any.
fn split_recall(items: Vec<Value>) -> (Vec<Value>, Option<String>) {
    let mut loaded = Vec::with_capacity(items.len());
    let mut recalled = None;
    for mut item in items {
        let mut row = None;
        if item["kind"] == "user" && let Some(raw) = item["text"].as_str().map(str::to_string) {
            if let Some(id) = item["id"].as_str() {
                row = recall_row(id, &raw, item["at"].as_i64());
                if row.is_some() { recalled = Some(id.to_string()); }
            }
            item["text"] = json!(awui_core::envelope::visible_of_prompt(&raw));
        }
        loaded.push(item);
        loaded.extend(row);
    }
    (loaded, recalled)
}

/// `/^\/[\w:-]+(?:\s|$)/`: a slash command opens the line and never recalls.
fn is_slash_command(words: &str) -> bool {
    let Some(rest) = words.strip_prefix('/') else { return false };
    let end = rest.find(|c: char| c.is_whitespace()).unwrap_or(rest.len());
    if end == 0 { return false; }
    let name = &rest[..end];
    if !name.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '-' || c == ':') { return false; }
    rest[end..].is_empty() || rest[end..].starts_with(|c: char| c.is_whitespace())
}

/// A stored call can still say its job or its agent is running, but they died with the harness process that ran them.
fn stop_loaded_jobs(items: &mut [Value]) {
    // A pi-subagents run with a `ref` is a process of its own.
    for info in items.iter_mut().filter_map(|item| item.get_mut("subagents")) { crate::subagents::stop_runs(info, |run| run["ref"].is_null()); }
    for job in items.iter_mut().filter_map(|item| item.get_mut("jobs").and_then(Value::as_array_mut)).flatten() {
        // An `awui jobwatch` job runs in tmux whatever the harness does: its own files say how it stands.
        if job["status"] != "running" || job["id"].as_str().is_some_and(crate::job_files::is_jobwatch_id) { continue; }
        job["status"] = json!("stopped");
        if job.get("endedAt").is_none_or(Value::is_null) { job["endedAt"] = json!(now_ms()); }
    }
}

fn item_id(chat_id: &str, counter: u64) -> String {
    format!("{chat_id}-i{counter}")
}

impl Chat {
    /// The bound child, or None while parked.
    pub(crate) fn live(&self) -> Option<Arc<dyn LiveChat>> { self.live.lock().ok().and_then(|live| live.clone()) }

    /// Whether this chat currently has a harness child bound.
    pub fn has_live(&self) -> bool { self.live.lock().is_ok_and(|live| live.is_some()) }

    /// A reading of the bound child, else of what was kept when it was released.
    fn read_child<T>(&self, live: impl FnOnce(&dyn LiveChat) -> T, parked: impl FnOnce(&Parked) -> T) -> Option<T> {
        match self.live() {
            Some(child) => Some(live(&*child)),
            None => self.parked.lock().ok()?.as_ref().map(parked),
        }
    }
    fn live_todos(&self) -> Vec<crate::types::TodoItem> { self.read_child(|live| live.todos(), |kept| kept.todos.clone()).unwrap_or_default() }
    fn live_config(&self) -> Option<Value> { self.read_child(|live| live.config(), |kept| kept.config.clone()).flatten() }
    fn live_models(&self) -> Option<Value> { self.read_child(|live| live.models(), |kept| kept.models.clone()).flatten() }

    fn lifecycle(&self) -> std::sync::MutexGuard<'_, Lifecycle> { self.lifecycle.lock().unwrap_or_else(std::sync::PoisonError::into_inner) }

    /// Whether this chat is parked (the chat stays, its child was released).
    pub fn is_parked(&self) -> bool { self.lifecycle().phase == Phase::Parked }

    pub fn status(&self) -> Status {
        self.state
            .lock()
            .map(|state| state.status)
            .unwrap_or(Status::Idle)
    }

    /// The session id, waiting for a harness that is still starting to say it (Codex, Hermes, DSH) or that makes one
    /// only when asked (OpenCode). `None` when the harness failed first or `limit` ran out.
    pub async fn session_ready(&self, limit: std::time::Duration) -> Option<String> {
        let deadline = tokio::time::Instant::now() + limit;
        let mut asked = false;
        loop {
            if let Some(id) = self.session_id() { return Some(id); }
            let status = self.status();
            if matches!(status, Status::Error | Status::Disposed) || tokio::time::Instant::now() >= deadline { return None; }
            // Asked once it is up: before that a harness has nowhere to make a session.
            if !asked && status != Status::Starting && let Some(live) = self.live() { live.start_session(); asked = true; }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    }

    /// Wait for a chat that is still opening (a copied session opens like a resumed one): until its harness is up it
    /// refuses a model or level as busy. Returns at `limit` whatever the state.
    pub async fn opened(&self, limit: std::time::Duration) {
        let deadline = tokio::time::Instant::now() + limit;
        while self.status() == Status::Starting && tokio::time::Instant::now() < deadline {
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    }

    pub fn session_id(&self) -> Option<String> {
        self.state
            .lock()
            .ok()
            .and_then(|state| state.session_id.clone())
    }

    pub fn title(&self) -> String {
        self.state
            .lock()
            .map(|state| state.title.clone())
            .unwrap_or_default()
    }

    pub fn read_only_harness(&self) -> bool { self.capabilities.read_only_harness }
    pub fn has_session(&self, native_id: &str) -> bool {
        self.session_id()
            .is_some_and(|id| id == format!("{}:{native_id}", self.harness_id))
    }

    /// Take the native session the harness names. Another live chat may hold it already (a resume can answer
    /// with a different id than it was asked for): this one closes then, so a session never has two writers.
    fn claim_session(&self, native_id: &str, session_id: &str) -> bool {
        let take = || if let Ok(mut state) = self.state.lock() {
            state.session_id = Some(session_id.to_string());
            state.reopening = false;
        };
        let Some(chats) = self.registry.as_ref().and_then(std::sync::Weak::upgrade) else { take(); return true };
        {
            // Looked at and taken under the registry's lock: of two chats named at once, one wins.
            let held = chats.by_id.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if !held.iter().any(|chat| chat.chat_id != self.chat_id && chat.harness_id == self.harness_id && chat.has_session(native_id) && !chat.is_closing()) {
                take();
                return true;
            }
        }
        if let (Some(chat), Some(runtime)) = (self.self_ref.get().and_then(std::sync::Weak::upgrade), &self.runtime) {
            // Off the event pump, which the close itself ends.
            runtime.spawn_blocking(move || {
                chat.dispose("Session already open in another chat");
                chats.remove(&chat.chat_id);
            });
        }
        false
    }

    /// A reopen that ended before the harness took the session never owned it: opening it again must try again.
    fn forget_unopened(&self) {
        let forgot = self.state.lock().is_ok_and(|mut state| {
            let unopened = std::mem::take(&mut state.reopening);
            if unopened { state.session_id = None; }
            unopened
        });
        if forgot { self.changed(); }
    }

    /// A routine's QUIET answer still settles; its own run reports the verdict.
    fn is_quiet(&self) -> bool { self.state.lock().is_ok_and(|state| state.quiet) }

    /// A hold on the child for a prompt. Without one the transcript says why, and the run a route
    /// may have announced already ends.
    fn child_for_prompt(&self) -> Option<Hold<'_>> {
        self.with_child().map_err(|error| {
            if self.status() == Status::Disposed { return; }
            self.apply(HarnessEvent::Notice { level: NoticeLevel::Error, text: error.message });
            self.apply(HarnessEvent::Settled);
        }).ok()
    }

    /// Accept a prompt: it returns once accepted, the run streams as events.
    pub fn send(&self, text: &str) { self.send_as(text, None); }

    /// Accept a prompt with attached images: the user item holds references, never the bytes.
    pub fn send_with_images(&self, text: &str, images: Vec<Value>) {
        let Some(_child) = self.child_for_prompt() else { return };
        // An image is not converted into text. Ask the transport before accepting this prompt:
        // ACP advertises this capability, and refused images never reach session/prompt.
        let inline = images.iter().filter_map(|image| {
            let data = image.get("data").and_then(Value::as_str).unwrap_or("").to_string();
            let mime_type = image.get("mimeType").and_then(Value::as_str).unwrap_or("application/octet-stream").to_string();
            (!data.is_empty()).then_some(crate::types::InlineImage { mime_type, data })
        }).collect::<Vec<_>>();
        if let Err(message) = self.live().map(|live| live.prompt_images(&inline)).unwrap_or_else(|| Err("This chat has no live harness".to_string())) {
            // The route may have said "running" already: say why, and end that run.
            self.apply_event(HarnessEvent::Notice { level: NoticeLevel::Error, text: format!("Image rejected: {message}") });
            self.apply_event(HarnessEvent::Settled);
            return;
        }
        // Attachment bytes have already been stored by the route. The new row carries both the harness's
        // count and the references the browser fetches through /api/images/:id, as chat.ts does.
        self.send_as_with_images(text, None, images);
    }

    /// Say a run is starting before a slow pre-prompt step (the checkpoint takes a git
    /// snapshot first). The reference sets the status before its own checkpoint for the same
    /// reason: the chat already says busy, so nothing else starts meanwhile, and a client's
    /// "wait until idle" never sees the old state while the snapshot is taken.
    pub fn mark_running(&self) -> bool {
        let Ok(handoff) = self.fallback_handoff.lock() else { return false };
        if *handoff { return false; }
        let mut started = None;
        if let Ok(mut state) = self.state.lock() {
            if matches!(state.status, Status::Disposed | Status::Stopping) {
                return false;
            }
            if state.status != Status::Running {
                state.status = Status::Running;
                state.run_started_at = Some(now_ms());
                state.talked_at = Some(now_ms());
                started = Some(state.run_started_at);
            }
        }
        drop(handoff);
        if let Some(at) = started {
            self.clear_suggestion();
            self.publish(json!({ "type": "status", "status": "running", "runStartedAt": at }));
            self.announce_row();
        }
        true
    }

    /// Tell the sidebar's overview stream that this row changed: its status, its title, or the
    /// requests waiting on a person. A hidden chat (a writer, a routine's run) is not listed.
    fn announce_row(&self) {
        if !self.hidden.load(std::sync::atomic::Ordering::Relaxed)
            && let Some(overview) = &self.overview
        {
            overview.emit(self);
        } else if let Some(overview) = &self.overview {
            overview.changed();
        }
    }

    /// A sidebar-visible change the overview frame does not carry (a title, a session id, a
    /// disposal, a hidden delegated child's run): let a cached listing know.
    fn changed(&self) {
        if let Some(overview) = &self.overview { overview.changed(); }
    }

    /// When someone last talked in this chat here, in milliseconds; `None` for one only opened.
    pub fn talked_at(&self) -> Option<i64> {
        self.state.lock().ok().and_then(|state| state.talked_at)
    }

    /// The chat's own date where no saved session gives one: its last talk here, else its
    /// record's newest item, else when it was made.
    pub fn last_activity(&self) -> i64 {
        self.state.lock().map(|state| state.talked_at.unwrap_or(state.last_activity)).unwrap_or(0)
    }

    /// Whether a person ran a turn in this chat here: its session belongs in the inbox.
    pub fn ran_here(&self) -> bool {
        self.ran_here.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// A prompt the person did not type here (an owner released a guest's message).
    /// Take the next queued prompt, if any, as a turn of its own: steering first, then follow-ups.
    /// Only an idle chat does this, so a settle that arrives while another turn runs is ignored.
    fn drain_queue(&self) {
        if self.harness_id != "fake" && self.harness_id != "fake-b" { return }
        if self.status() != Status::Idle {
            return;
        }
        let next = {
            let Ok(mut state) = self.state.lock() else { return };
            let steer = !state.queue.0.is_empty();
            let lane = if steer { &mut state.queue.0 } else { &mut state.queue.1 };
            if lane.is_empty() { return; }
            let text = lane.remove(0);
            let (steering, follow) = state.queue.clone();
            state.links.sync(&steering, &follow);
            let id = state.links.take(&text, steer);
            (text, id, steering, follow)
        };
        let (text, id, steering, follow) = next;
        // Keep the fake adapter's backing queue in sync for subsequent appends.
        if let Some(live) = self.live() { live.replace_queue(&steering, &follow); }
        self.publish_queue();
        self.send_linked(&text, None, Vec::new(), id);
    }

    fn publish_queue(&self) {
        let queue = {
            let Ok(state) = self.state.lock() else { return };
            let mut queue = json!({"steering":state.queue.0, "followUp":state.queue.1});
            let ids = state.links.ids();
            if !ids.is_empty() { queue["ids"] = json!(ids); }
            queue
        };
        self.publish(json!({"type":"queue","queue":queue}));
    }
    /// Replace a queue before the harness drains it, and return the published next queue.
    pub fn replace_queue(&self, steering: Vec<String>, follow_up: Vec<String>) -> Result<Value, (u16, &'static str)> {
        if !self.capabilities.supports_queue_edit { return Err((400, "unsupported")); }
        if self.status() != Status::Running { return Err((409, "not_running")); }
        // Queue events are folded by the reader thread after the adapter accepts.
        let mut state = self.state.lock().map_err(|_| (500, "closed"))?;
        if !self.live().is_some_and(|live| live.replace_queue(&steering, &follow_up)) { return Err((400, "unsupported")); }
        state.links.revise(&steering, &follow_up);
        Ok(json!({"steering":steering,"followUp":follow_up}))
    }

    /// Send a prompt in one of the modes a client may ask for. A mode the chat cannot take is
    /// refused with the reference's own codes, so the page can word the refusal.
    pub async fn send_mode(&self, text: &str, mode: &str) -> Result<(), (u16, &'static str)> {
        self.send_mode_with_images(text, mode, Vec::new()).await
    }

    /// A linked viewer's image ids resolve before its mode enters the same queue as a local one.
    pub async fn send_mode_with_images(&self, text: &str, mode: &str, images: Vec<Value>) -> Result<(), (u16, &'static str)> {
        let _child = self.with_child().map_err(|error| (error.status, error.code))?;
        let capabilities = &self.capabilities;
        let status = self.status();
        let running = status == Status::Running;
        let asked = if matches!(mode, "steer" | "followUp") { self.ask_read_only(text) } else { text.to_string() };
        let text = asked.as_str();
        match mode {
            "steer" => {
                if !capabilities.supports_steer {
                    return Err((400, "unsupported"));
                }
                if !running {
                    return Err((409, "not_running"));
                }
                self.checkpoint_before(text).await;
                let image_request = if images.is_empty() {
                    None
                } else {
                    Some(self.expect_images(text, &images, false))
                };
                if !self.live().is_some_and(|live| live.steer_with_images(text.to_string(), images.clone())) {
                    if let Some(request) = image_request { self.drop_images(&request); }
                    return Err((400, "unsupported"));
                }
                Ok(())
            }
            "followUp" => {
                if !capabilities.supports_follow_up {
                    return Err((400, "unsupported"));
                }
                if !running {
                    return Err((409, "not_running"));
                }
                self.checkpoint_before(text).await;
                let image_request = (!images.is_empty()).then(|| self.expect_images(text, &images, true));
                if !self.live().is_some_and(|live| live.follow_up_with_images(text.to_string(), images.clone())) {
                    if let Some(request) = image_request { self.drop_images(&request); }
                    return Err((400, "unsupported"));
                }
                Ok(())
            }
            "stopAndSend" => {
                self.checkpoint_before(text).await;
                if status.is_busy() { self.abort_and_wait().await; }
                self.send_with_images(text, images);
                Ok(())
            }
            _ => {
                if status.is_busy() {
                    return Err((409, "busy"));
                }
                self.checkpoint_before(text).await;
                self.send_with_images(text, images);
                Ok(())
            }
        }
    }

    /// Hold a prompt's pictures for the harness's echo of it; the token takes them back if it is refused.
    fn expect_images(&self, text: &str, images: &[Value], queued: bool) -> String {
        let request = uuid_v4();
        if let Ok(mut state) = self.state.lock() {
            // A handful at most: a prompt the harness never echoes must not pin images forever.
            if state.steer_images.len() == 8 { state.steer_images.remove(0); }
            state.steer_images.push(PendingSteerImages { request: request.clone(), queued, text: text.to_string(), images: images.to_vec() });
        }
        request
    }
    fn drop_images(&self, request: &str) {
        if let Ok(mut state) = self.state.lock() { state.steer_images.retain(|entry| entry.request != request); }
    }

    /// The opaque accounts offered only by this session's own adapter.
    pub fn accounts(&self) -> Vec<Value> {
        if !self.capabilities.supports_account_selection { return Vec::new(); }
        self.adapter.as_ref().and_then(std::sync::Weak::upgrade).and_then(|adapter| Adapter::accounts(&*adapter, std::path::Path::new(&self.workspace.path))).unwrap_or_default()
    }

    /// A pin belongs to this chat's live session, never to a harness-global auth file.
    pub fn pin_account(&self, id: &str) -> Result<(), (u16, &'static str, String)> {
        if !matches!(self.status(), Status::Idle | Status::Error) { return Err((409, "busy", "Wait until this session is idle to choose an account".into())); }
        if !self.capabilities.supports_account_selection { return Err((400, "unsupported", "This session cannot choose a stored provider account".into())); }
        let Some(account) = self.accounts().into_iter().find(|account| account.get("id").and_then(Value::as_str) == Some(id) && account.get("supported").and_then(Value::as_bool) == Some(true)) else {
            return Err((404, "unknown_account", "That account is not offered by this session".into()));
        };
        let provider = account.get("provider").and_then(Value::as_str).unwrap_or_default();
        if let Some(current) = self.config_json().get("model").and_then(Value::as_str).and_then(|model| model.split('/').next())
            && current != provider
        { return Err((409, "different_provider", format!("This session has a {current} model; its account must match"))); }
        let index = account.get("index").and_then(Value::as_u64).unwrap_or(0) as u32;
        let _child = self.with_child().map_err(|error| (error.status, error.code, error.message))?;
        self.live().ok_or_else(|| "This chat has no live harness".to_string()).and_then(|live| live.pin_account(index)).map_err(|_| (422, "account_rejected", "The harness refused that stored provider account".to_string()))?;
        self.unreplayable.store(true, std::sync::atomic::Ordering::SeqCst);
        Ok(())
    }

    /// The slash commands the harness offers, as the chat's own list.
    pub fn commands(&self) -> Vec<Value> {
        let commands = self.read_child(|live| blocking(|| live.commands()), |kept| kept.commands.clone()).unwrap_or_default();
        commands.into_iter().filter(|command| command.get("name").and_then(Value::as_str) != Some("rewind-to")).collect()
    }

    /// Re-read the models the harness offers and say the config that follows, and with them how full the context
    /// is: a model's window is part of what the harness says of it.
    pub fn refresh_models(&self) -> Value {
        let _child = self.with_child();
        // The adapter's own kept list goes too, or the next new chat starts on the old one.
        if let Some(adapter) = self.adapter.as_ref().and_then(std::sync::Weak::upgrade) { adapter.forget_models(); }
        if self.live().is_some_and(|live| blocking(move || live.refresh_models())) {
            self.refreshed.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        let config = self.config_json();
        self.publish(json!({ "type": "config", "config": config.clone() }));
        self.refresh_context(ContextAt::Changed);
        config
    }

    /// Take the checkpoint a prompt is about to need. A chat with no checkpoints does nothing.
    pub async fn checkpoint_before(&self, text: &str) {
        if let Some(checkpoints) = &self.checkpoints {
            checkpoints.update_turns(self.user_turn_texts());
            checkpoints.before_prompt(text).await;
        }
    }

    /// The prompt was recorded as a user turn: give its snapshot to that turn. A command's own
    /// turn takes none — the harness never ran it.
    fn user_turn_texts(&self) -> Vec<String> {
        self.state.lock().map(|state| state.items.iter().filter(|item| item.get("kind").and_then(Value::as_str) == Some("user") && item.get("command").and_then(Value::as_bool) != Some(true)).filter_map(|item| item.get("text").and_then(Value::as_str).map(str::to_string)).collect()).unwrap_or_default()
    }

    fn sync_checkpoint_turns(&self) {
        let texts = self.user_turn_texts();
        if let Some(checkpoints) = &self.checkpoints { checkpoints.update_turns(texts); }
    }

    fn tie_checkpoint(&self, text: &str, command: bool) {
        let Some(checkpoints) = &self.checkpoints else { return };
        checkpoints.update_turns(self.user_turn_texts());
        // Commands appear as records, but fork/point ordinals count only genuine prompts.
        let ordinal = self.user_turn_texts().len() as u32;
        checkpoints.on_user_turn(text, command, ordinal);
        // A later load may run after the harness's Session event: keep the prompts it must validate.
        // The page keeps its own copy of the turns: without this frame a chat opened before its
        // first prompt would offer no timeline until it was reloaded.
        let turns: Vec<Value> = checkpoints
            .points()
            .as_array()
            .map(|points| points.iter().filter_map(|p| p.get("turn").cloned()).collect())
            .unwrap_or_default();
        self.publish(serde_json::json!({ "type": "checkpoints", "turns": turns }));
    }
    /// Schedule (or cancel with `None`) the carry-on a user asked for after a usage
    /// limit resets. The timer is the server's, so it fires with no viewer attached;
    /// any prompt of the user's own, a stop, or a close calls it off.
    pub fn schedule_continue(self: &Arc<Self>, at: Option<i64>) -> Result<Option<i64>, (u16, &'static str)> {
        if self.status() == Status::Disposed { return Err((410, "chat_closed")); }
        if let Some(at) = at {
            if at <= now_ms() { return Err((400, "bad_continue")); }
            if at > now_ms() + 24 * 86_400_000 { return Err((400, "bad_continue")); }
        }
        self.clear_continue(false);
        if let Some(at) = at {
            if let Ok(mut state) = self.state.lock() { state.continue_at = Some(at); }
            let chat = Arc::clone(self);
            tokio::spawn(async move {
                let wait = (at - now_ms()).max(0) as u64;
                tokio::time::sleep(std::time::Duration::from_millis(wait)).await;
                // The appointment may have moved or been called off while this slept.
                let still = chat.state.lock().ok().and_then(|state| state.continue_at);
                if still != Some(at) { return; }
                chat.run_continue(at);
            });
        }
        let set = self.state.lock().ok().and_then(|state| state.continue_at);
        self.publish_snapshot();
        Ok(set)
    }

    /// The appointment fired: continue from where the run stopped, unless the chat
    /// has moved on. A clock that moved back waits again rather than continue early.
    fn run_continue(self: &Arc<Self>, at: i64) {
        if now_ms() < at {
            let _ = self.schedule_continue(Some(at));
            return;
        }
        if let Ok(mut state) = self.state.lock() { state.continue_at = None; }
        self.publish_snapshot();
        let status = self.status();
        if status != Status::Idle && status != Status::Error { return; }
        self.publish_snapshot();
        self.send_as(CONTINUE_TEXT, None);
    }

    /// Drop a scheduled continuation, telling the clients when one was pending.
    fn clear_continue(&self, notify: bool) {
        let pending = self.state.lock().ok().and_then(|state| state.continue_at).is_some();
        if let Ok(mut state) = self.state.lock() { state.continue_at = None; }
        if pending && notify {
            self.publish_snapshot();
        }
    }

    pub fn send_as(&self, text: &str, source: Option<&'static str>) {
        let Some(_child) = self.child_for_prompt() else { return };
        self.send_as_with_images(text, source, Vec::new());
    }

    fn send_as_with_images(&self, text: &str, source: Option<&'static str>, images: Vec<Value>) {
        self.send_linked(text, source, images, None);
    }

    fn send_linked(&self, text: &str, source: Option<&'static str>, images: Vec<Value>, queue_id: Option<String>) {
        // A prompt of the server's own that cannot wait for the stop: that run is over as far as this chat goes.
        if self.status() == Status::Stopping {
            self.apply(HarnessEvent::Settled);
            self.drain();
        }
        let Ok(handoff) = self.fallback_handoff.lock() else { return };
        if *handoff { return; }
        self.ran_here.store(true, std::sync::atomic::Ordering::SeqCst);
        if let Ok(mut state) = self.state.lock() {
            if state.status == Status::Disposed {
                return;
            }
            if state.title.is_empty() {
                let visible = awui_core::envelope::visible_of_prompt(text);
                state.title = visible
                    .lines()
                    .next()
                    .unwrap_or("")
                    .chars()
                    .take(80)
                    .collect::<String>();
            }
            state.status = Status::Running;
            // A pre-prompt mark already named this run's start; both frames must name one moment.
            if state.run_started_at.is_none() {
                state.run_started_at = Some(now_ms());
            }
            state.talked_at = Some(now_ms());
            // The user's own prompt takes the place of a scheduled continuation.
            let had = state.continue_at.is_some();
            state.continue_at = None;
            let mut closed_offer = false;
            for item in state.items.iter_mut().rev().take_while(|item| item["kind"] != "user") {
                if let Some(fields) = item.as_object_mut()
                    && fields.remove("fallback").is_some()
                {
                    fields.insert("text".into(), json!("Fallback offer closed."));
                    closed_offer = true;
                }
            }
            drop(state);
            drop(handoff);
            if had || closed_offer {
                self.publish_snapshot();
            }
        }
        // The row starts working and may take its title from this prompt: the sidebar must hear it
        // now, not on the next reload (the reference notes the chat on every user message).
        self.announce_row();
        // The prompt is recorded here. The harness may replay it later into the turn it opens.
        let sent = self.with_recall(text);
        let user_item = {
            let Ok(mut state) = self.state.lock() else {
                return;
            };
            state.next_item += 1;
            let id = item_id(&self.chat_id, state.next_item);
            state.stopped = false;
            state.rejected = false;
            state.quiet = false;
            // send() owns this prompt's arrival. The harness's echo is its own user item and is
            // not filtered: the first prompt may arrive only this way, and a same-text later
            // turn must still appear. When images arrived, the echo keeps them on that item.
            state.expected_echo = Some((id.clone(), sent.clone()));
            let mut item = serde_json::json!({
                "kind": "user",
                "id": id,
                "text": text,
                "at": now_ms(),
            });
            if let Some(id) = queue_id { item["queueId"] = json!(id); }
            if !images.is_empty() {
                item["imageCount"] = json!(images.len());
                item["images"] = json!(images);
            }
            if let Some(source) = source {
                item["source"] = serde_json::Value::String(source.to_string());
            }
            item
        };
        self.push_item(user_item.clone());
        self.publish(serde_json::json!({ "type": "item", "item": user_item.clone() }));
        // A slash command is a turn of the chat's own, not work the harness ran.
        let command = sent.trim_start().starts_with('/');
        self.tie_checkpoint(text, command);
        let title = self.title();
        let session_id = self.session_id();
        // The stream reports the run's own start instant, not a fresh one: the snapshot and
        // the event must name the same moment, or a client comparing a prompt's time with
        // `runStartedAt` decides the live turn belongs to a different run.
        self.clear_suggestion();
        self.publish(json!({ "type": "status", "status": "running", "runStartedAt": self.state.lock().ok().and_then(|state| state.run_started_at) }));
        self.publish(json!({ "type": "title", "title": title, "sessionId": session_id }));
        // The ring and the context panel are drawn while the run goes, not only once it settles:
        // a harness that knows the window reports it at the prompt, as the reference's does. Pi reads
        // every message to answer, and nothing has changed since the last run ended: not before a prompt.
        let known = matches!(self.harness_id.as_str(), "pi" | "awui") && self.state.lock().is_ok_and(|state| state.context.is_some());
        if !known { self.refresh_context(ContextAt::Changed); }
        if let Some(live) = self.live() { blocking(move || live.prompt_with_images(sent, source, images)); }
    }

    /// Replace the prompt at `turn` (1-based among the user's prompts) and everything after it, in the
    /// harness's own session. The cut shows at once; a harness that refuses it gives the old rows back.
    pub async fn rewind(&self, turn: u64, text: &str, images: Vec<Value>) -> Result<(), (u16, &'static str)> {
        if !self.capabilities.supports_rewind {
            return Err((400, "unsupported"));
        }
        if !matches!(self.status(), Status::Idle | Status::Error) {
            return Err((409, "busy"));
        }
        let find_cut = || self.state.lock().ok().and_then(|state| {
            let mut seen = 0u64;
            // A command is a row, never a prompt of the harness's: it does not count, here or in its history.
            state.items.iter().position(|item| {
                if item["kind"] != "user" || item["command"] == true { return false; }
                seen += 1;
                seen == turn
            })
        });
        if find_cut().is_none() { return Err((404, "no_turn")); }
        let _child = self.with_child().map_err(|error| (error.status, error.code))?;
        if !self.mark_running() { return Err((409, "handoff_running")); }
        self.checkpoint_before(text).await;
        // Stopped or closed while the snapshot was taken: nothing was replaced.
        if self.status() != Status::Running { return Ok(()); }
        let Some(cut) = find_cut() else { return Err((404, "no_turn")); };
        let mut kept = Vec::new();
        if let Ok(mut state) = self.state.lock() {
            kept = state.items.split_off(cut);
            if let Some(recalled) = &state.recalled_in
                && !state.items.iter().any(|item| item["id"].as_str() == Some(recalled.as_str()))
            {
                state.recalled_in = None;
            }
            state.stream_item = None;
            state.expected_echo = None;
            state.disposed_reason = None;
        }
        if let Some(checkpoints) = &self.checkpoints { checkpoints.forget_from(turn as u32); }
        self.publish_snapshot();
        // Stand-ins have no session to cut: the item list is theirs.
        if self.harness_id == "fake" || self.harness_id == "fake-b" {
            self.send_with_images(text, images);
            return Ok(());
        }
        let sent = self.with_recall(text);
        let request = (!images.is_empty()).then(|| self.expect_images(&sent, &images, false));
        if self.live().is_some_and(|live| { let (turn, sent, images) = (turn, sent.clone(), images.clone()); blocking(move || live.rewind(turn, sent, images)) }) { return Ok(()); }
        if let Some(request) = request { self.drop_images(&request); }
        // The harness kept its history: show that again, with whatever it said about the refusal after it.
        if let Ok(mut state) = self.state.lock() {
            let at = cut.min(state.items.len());
            let said = state.items.split_off(at);
            state.items.append(&mut kept);
            state.items.extend(said);
        }
        self.sync_checkpoint_turns();
        self.apply_event(HarnessEvent::Notice { level: NoticeLevel::Error, text: "Could not replace the message; the conversation is unchanged".into() });
        self.apply_event(HarnessEvent::Settled);
        self.publish_snapshot();
        Err((422, "rewind_failed"))
    }

    /// Compact the context: the harness does the work; `status` says compacting until its own
    /// end event. A refusal is the reference's `400 unsupported` / `409 busy`.
    pub fn compact(&self, instructions: Option<&str>) -> Result<(), (u16, &'static str)> {
        let _child = self.with_child().map_err(|error| (error.status, error.code))?;
        if !self.capabilities.supports_compact {
            return Err((400, "unsupported"));
        }
        if self.status() != Status::Idle {
            return Err((409, "busy"));
        }
        if let Ok(mut state) = self.state.lock() && state.status != Status::Disposed {
            state.status = Status::Compacting;
        }
        self.clear_suggestion();
        self.publish(json!({ "type": "status", "status": "compacting", "runStartedAt": Value::Null }));
        if !self.live().is_some_and(|live| live.compact(instructions)) {
            if let Ok(mut state) = self.state.lock() && state.status == Status::Compacting {
                state.status = Status::Idle;
            }
            self.publish(json!({ "type": "status", "status": "idle", "runStartedAt": Value::Null }));
            return Err((500, "compact_failed"));
        }
        Ok(())
    }

    /// Stop the run. The chat says `stopping` until the harness says the run is over, so nothing is sent into one
    /// that still winds down; a harness that takes the stop and never says so is given `SETTLE_TIMEOUT`. A stop calls
    /// off a continuation the user scheduled, as the reference's own stop does.
    pub fn abort(&self) {
        self.clear_continue(true);
        let mut started = None;
        let mut begun = None;
        if let Ok(mut state) = self.state.lock() {
            if !state.status.is_busy() { return; }
            state.links = Default::default();
            state.queue = Default::default();
            // Pressed again while it stops: the harness is asked again, and the first stop's clock runs on.
            if state.status != Status::Stopping {
                state.stops += 1;
                let ran = state.status == Status::Running || state.ran_before_compact;
                state.stopping = Some(Stop { seq: state.stops, reply: state.stream_item, ran });
                state.status = Status::Stopping;
                state.stopped = true;
                started = state.run_started_at;
                begun = Some(state.stops);
            }
        }
        if begun.is_some() {
            self.publish(json!({ "type": "status", "status": "stopping", "runStartedAt": started }));
            self.announce_row();
        }
        self.cancel_requests();
        // A stop pauses what is left of the chain; Resume is the person's own press.
        self.pause_chain("Stopped");
        if let Some(live) = self.live() { blocking(move || live.stop()); }
        if let Some(seq) = begun { self.end_stop_later(seq); }
    }

    /// Stop the run and wait until it is over.
    pub async fn abort_and_wait(&self) {
        self.abort();
        self.stopped().await;
    }

    /// Wait for a stop under way to end, at once when there is none.
    pub async fn stopped(&self) {
        loop {
            let moved = self.status_moved.notified();
            if self.status() != Status::Stopping { return; }
            moved.await;
        }
    }

    /// A harness can take the stop and never say the run is over (pi stopped inside an ask_user question did): end
    /// what its settle would have, so no row spins and the chat can be used again.
    fn end_stop_later(&self, seq: u64) {
        let Some(chat) = self.self_ref.get().cloned() else { return };
        let task = async move {
            tokio::time::sleep(SETTLE_TIMEOUT).await;
            let Some(chat) = chat.upgrade() else { return };
            let waiting = chat.state.lock().is_ok_and(|state| state.status == Status::Stopping && state.stopping.as_ref().is_some_and(|stop| stop.seq == seq));
            if waiting { chat.apply(HarnessEvent::Settled); }
        };
        match &self.runtime { Some(runtime) => runtime.spawn(task), None => tokio::spawn(task) };
    }

    /// Replace the chain's steps; `resume` clears a pause and starts the next step now.
    pub fn set_chain(&self, steps: Vec<Value>, resume: bool) {
        if let Ok(mut state) = self.state.lock() {
            if resume || steps.is_empty() {
                state.chain_paused = None;
            }
            state.chain = steps;
        }
        self.publish_chain();
        // A chain set while the run already settled starts at once; while one runs, its
        // settle starts it (run_chain no-ops for a busy chat).
        self.settle_chain();
    }

    /// The steps still to run, and why they wait.
    pub fn chain(&self) -> (Vec<Value>, Option<String>) {
        self.state.lock().map(|state| (state.chain.clone(), state.chain_paused.clone())).unwrap_or_default()
    }

    fn publish_chain(&self) {
        let Ok(state) = self.state.lock() else { return };
        let frame = json!({ "type": "chain", "chain": state.chain, "paused": state.chain_paused });
        drop(state);
        self.publish(frame);
    }

    /// Hold what is left of the chain until the person says to go on.
    fn pause_chain(&self, reason: &str) {
        {
            let Ok(mut state) = self.state.lock() else { return };
            if state.chain.is_empty() || state.chain_paused.is_some() { return; }
            state.chain_paused = Some(reason.to_string());
        }
        self.publish_chain();
    }

    /// The accounts of this chat's harness that are at their usage limit now. A limit holds the chain and its end lets
    /// it go on, but never a chain whose next step is a handoff: that calls no model here, and is why one queues it.
    pub fn set_limited(&self, accounts: Vec<String>) {
        let (limited, freed) = {
            let Ok(mut state) = self.state.lock() else { return };
            if state.limited_accounts == accounts { return; }
            state.limited_accounts = accounts.clone();
            let freed = accounts.is_empty() && state.chain_paused.as_ref().is_some_and(|reason| reason.starts_with(LIMITED_CHAIN));
            if freed { state.chain_paused = None; }
            let handoff = state.chain.first().is_some_and(is_handoff_step);
            ((!accounts.is_empty() && !handoff).then(|| limited_reason(&accounts)), freed)
        };
        self.publish(json!({ "type": "limits", "accounts": accounts }));
        if let Some(reason) = limited { self.pause_chain(&reason); }
        if freed { self.publish_chain(); }
    }

    /// Go on with the chain, by way of the server when there is one: it reads the limits first and carries out handoffs.
    fn settle_chain(&self) {
        if self.state.lock().map_or(true, |state| state.chain.is_empty()) { return; }
        if let Some(hook) = self.registry.as_ref().and_then(std::sync::Weak::upgrade).and_then(|registry| registry.chain_hook.get().cloned())
            && let Some(this) = self.self_ref.get().and_then(std::sync::Weak::upgrade)
        {
            return hook(&this);
        }
        if let Some((step, rest)) = self.run_chain() {
            self.chain_failed(std::iter::once(step).chain(rest).collect(), "Could not hand off: Handoffs cannot run here");
        }
    }

    /// Run the chain's next step when the chat is idle and the chain is not paused. A handoff is the server's to carry
    /// out: it is returned with the steps that go along with the chat, and `chain_failed` gives them back.
    pub fn run_chain(&self) -> Option<(Value, Vec<Value>)> {
        let ready = |state: &State| !state.chain.is_empty() && matches!(state.status, Status::Idle | Status::Error);
        if !self.state.lock().is_ok_and(|state| ready(&state)) || self.fallback_busy_claim() { return None; }
        let step = {
            let Ok(mut state) = self.state.lock() else { return None };
            if !ready(&state) { return None; }
            let handoff = is_handoff_step(&state.chain[0]);
            let limited = state.chain_paused.as_ref().is_some_and(|reason| reason.starts_with(LIMITED_CHAIN));
            if state.chain_paused.is_some() && !(handoff && limited) { return None; }
            if !handoff && !state.limited_accounts.is_empty() {
                let reason = limited_reason(&state.limited_accounts);
                drop(state);
                self.pause_chain(&reason);
                return None;
            }
            state.chain_paused = None;
            if handoff {
                let rest = state.chain.split_off(1);
                state.chain.pop().map(|step| (step, rest))
            } else {
                Some((state.chain.remove(0), Vec::new()))
            }
        };
        self.publish_chain();
        let (step, rest) = step?;
        if is_handoff_step(&step) { return Some((step, rest)); }
        // The hold keeps the child for the send; without one the step goes back instead of being lost.
        let _child = match self.with_child() {
            Ok(child) => child,
            Err(error) => {
                self.chain_failed(vec![step], &format!("Could not send the next message: {}", error.message));
                return None;
            }
        };
        let text = step.get("text").and_then(Value::as_str).unwrap_or_default().to_string();
        if let Ok(mut state) = self.state.lock() { state.chain_sent = Some(step); }
        self.send_as(&text, Some("agent"));
        None
    }

    /// Put steps that could not run back in front of the chain, and wait.
    pub fn chain_failed(&self, mut steps: Vec<Value>, reason: &str) {
        if let Ok(mut state) = self.state.lock() {
            steps.append(&mut state.chain);
            state.chain = steps;
            state.chain_paused = Some(reason.to_string());
        }
        self.publish_chain();
    }

    /// A line in this chat's transcript that no harness said: a server-side event the person
    /// must read, worded by whoever knows what happened (a handoff's own account).
    /// Record a task this chat delegated, newest first and bounded.
    pub fn add_delegated(&self, task: Value) {
        if let Ok(mut state) = self.state.lock() {
            state.delegated.insert(0, task);
            state.delegated.truncate(20);
        }
    }

    /// Merge fields onto one delegated row and tell the parent's viewers, so a cancel names its
    /// own outcome at once (the reference's task row does the same).
    pub fn update_delegated(&self, id: &str, patch: Value) -> Option<Value> {
        let row = {
            let mut state = self.state.lock().ok()?;
            let row = state.delegated.iter_mut().find(|row| row.get("id").and_then(Value::as_str) == Some(id))?;
            if let (Some(row), Some(patch)) = (row.as_object_mut(), patch.as_object()) {
                for (key, value) in patch {
                    row.insert(key.clone(), value.clone());
                }
            }
            row.clone()
        };
        self.publish(json!({ "type": "task", "task": row }));
        self.changed();
        Some(row)
    }

    /// The task store is the snapshot's owner; events update the existing row in place, not a
    /// second copy of the transcript. Older saved snapshots keep the creation row they carry.
    pub fn replace_delegated(&self, tasks: Vec<Value>, publish: bool) {
        if let Ok(mut state) = self.state.lock() { state.delegated = tasks; }
        if publish { self.publish_snapshot(); }
        self.changed();
    }

    /// The delegated row a task id names.
    pub fn delegated_row(&self, id: &str) -> Option<Value> {
        self.state
            .lock()
            .ok()?
            .delegated
            .iter()
            .find(|row| row.get("id").and_then(Value::as_str) == Some(id))
            .cloned()
    }

    /// Mark this chat as another's delegated child.
    pub fn set_lineage(&self, lineage: Value) {
        if let Ok(mut state) = self.state.lock() {
            state.lineage = Some(lineage);
        }
        self.changed();
    }

    /// A delegated child keeps its parent-task fact on the session row, never its transcript there.
    pub fn lineage(&self) -> Option<Value> { self.state.lock().ok()?.lineage.clone() }

    /// Serialize the borrowed snapshot once and log it as the one snapshot frame. The snapshot's
    /// `lastEventId` is the cursor before this frame's id, as the value-built frame always had.
    pub fn publish_snapshot(&self) {
        // The state stays locked until the frame is in the log, so nothing the body lacks can be published before it.
        // An event published meanwhile was a change made earlier, or one kept outside the state (a checkpoint, the
        // config): the body is written again for those, a few times at most on a chat that never pauses.
        for attempt in 0..4 {
            let Some(snapshot) = SnapshotBorrowed::new(self) else { return };
            let body = serde_json::to_string(&snapshot).unwrap_or_else(|_| "{}".to_string());
            let Ok(mut log) = self.log.lock() else { return };
            if log.next != snapshot.last_event_id && attempt < 3 { continue; }
            log.next += 1;
            let frame = Frame::snapshot(log.next, &body);
            // A snapshot stands for everything before it, as chat.ts's EventLog keeps only the newest.
            log.frames.clear();
            log.frames.push_back(frame.clone());
            let _ = self.tx.send(frame);
            return;
        }
    }

    /// Reserve a source chat while a handoff opens its target.
    pub fn claim_handoff(&self, require_settled: bool) -> Option<HandoffClaim<'_>> {
        let mut busy = self.fallback_handoff.lock().ok()?;
        if *busy || (require_settled && !matches!(self.status(), Status::Idle | Status::Error)) { return None; }
        *busy = true;
        Some(HandoffClaim(self))
    }

    pub fn fallback_ready(&self) -> bool {
        self.state.lock().is_ok_and(|state| state.chain.is_empty()
            && state.queue.1.is_empty() && state.continue_at.is_none())
    }

    pub fn mark_fallback_seen(&self, id: &str) -> bool {
        let Ok(mut seen) = self.seen_fallback.lock() else { return false };
        if seen.as_deref() == Some(id) { return false; }
        *seen = Some(id.to_owned());
        true
    }

    /// Checks that do not reacquire State while it is held: the handoff claim and a waiting fallback offer.
    fn fallback_busy_claim(&self) -> bool { self.fallback_handoff.lock().is_ok_and(|busy| *busy) }

    fn keep_for_fallback(&self) -> bool {
        self.fallback_busy_claim() || self.state.lock().is_ok_and(|state| state.continue_at.is_some() || state.has_pending_fallback_offer())
    }

    pub fn fallback_notice(&self, id: &str, text: &str, fallback: Option<Value>, chat_id: Option<&str>) {
        let mut item = json!({ "kind": "notice", "id": id, "level": "info", "text": text, "ambient": true });
        if let Some(fallback) = fallback { item["fallback"] = fallback; }
        if let Some(chat_id) = chat_id { item["chatId"] = json!(chat_id); }
        if let Ok(mut state) = self.state.lock() {
            if state.status == Status::Disposed { return; }
            if let Some(held) = state.items.iter_mut().find(|old| old["id"] == id) {
                *held = item.clone();
            } else {
                state.items.push(item.clone());
            }
        }
        self.publish(json!({ "type": "item", "item": item }));
    }

    pub fn note(&self, text: &str, chat_id: Option<&str>) {
        self.note_with(text, chat_id, None);
    }

    /// The same line with a client-side action (the web's `NoticeAction`): a continued-on notice carries "bring-back".
    pub fn note_with(&self, text: &str, chat_id: Option<&str>, action: Option<Value>) {
        let id = {
            let Ok(mut state) = self.state.lock() else {
                return;
            };
            state.next_item += 1;
            item_id(&self.chat_id, state.next_item)
        };
        let mut item = json!({
            "kind": "notice",
            "id": id,
            "level": "info",
            "text": text,
            "at": now_ms(),
        });
        if let Some(chat_id) = chat_id {
            item["chatId"] = json!(chat_id);
        }
        if let Some(action) = action {
            item["action"] = action;
        }
        self.push_item(item.clone());
        self.publish(json!({ "type": "item", "item": item }));
    }


    /// Hold a chat from the reaper for one owner operation. Dropping the claim is idempotent.
    pub fn reserve_work(self: &Arc<Self>) -> WorkClaim {
        self.reservations.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        WorkClaim(Arc::clone(self))
    }

    fn reserved(&self) -> bool { self.reservations.load(std::sync::atomic::Ordering::SeqCst) > 0 }

    /// Whether this chat still holds work that closing it would lose (the reference's hasOutstandingWork).
    pub fn has_outstanding_work(&self) -> bool {
        self.state.lock().is_ok_and(|state| state.has_outstanding_work())
    }

    /// When the last viewer left, or None while one is watching: the abandoned cleanup's clock start.
    fn idle_since(&self) -> i64 { self.idle_since.load(std::sync::atomic::Ordering::SeqCst) }

    fn unviewed_since(&self) -> Option<i64> {
        let at = self.unviewed_since.load(std::sync::atomic::Ordering::SeqCst);
        (self.viewers() == 0 && at >= 0).then_some(at)
    }

    /// How many streams hold this chat open right now.
    pub fn viewers(&self) -> usize {
        self.tx.receiver_count()
    }

    /// Say the subscriber count once it has held for VIEWERS_SETTLE, and only when it differs from what clients
    /// were told (`noteViewers` in the reference). Called when a stream opens and on the server's half-second clock,
    /// which is what sees a stream leave.
    pub fn note_viewers(&self) {
        let count = self.viewers();
        let mut seen = self.viewers_seen.lock().unwrap_or_else(|e| e.into_inner());
        if seen.0 != count {
            *seen = (count, tokio::time::Instant::now());
        }
        let settled = seen.1.elapsed() >= VIEWERS_SETTLE;
        drop(seen);
        if settled && self.viewers_said.swap(count, std::sync::atomic::Ordering::SeqCst) != count {
            self.publish(json!({ "type": "viewers", "viewers": count }));
        }
    }

    fn session_native(&self) -> Option<String> {
        self.session_id().and_then(|id| id.split_once(':').map(|(_, native)| native.to_string())).filter(|native| !native.is_empty())
    }

    /// A fingerprint of the saved session's turns, read from the harness's own store, never its child.
    fn saved_tail(&self, adapter: &dyn Adapter) -> Option<String> {
        let items = adapter.transcript_shared(std::path::Path::new(&self.workspace.path), &self.session_native()?)?;
        let said: Vec<&Value> = items.iter().filter(|item| matches!(item.get("kind").and_then(Value::as_str), Some("user" | "assistant"))).collect();
        let tail: Vec<Value> = said[said.len().saturating_sub(2)..].iter().map(|item| json!([item["kind"], item["text"]])).collect();
        Some(json!([said.len(), tail]).to_string())
    }

    /// An ordinary chat, neither a Board's, a writer's, a side chat nor a delegated one: what the idle policy counts.
    fn is_ordinary(&self) -> bool { !self.is_owned() && !self.has_purpose() && self.side_id().is_none() && self.lineage().is_none() }

    /// Whether a fresh child on the saved session would be the same chat.
    fn is_replayable(&self) -> bool {
        self.is_ordinary() && self.session_native().is_some()
            && !self.unreplayable.load(std::sync::atomic::Ordering::SeqCst)
            && self.state.lock().is_ok_and(|state| state.delegated.is_empty())
            && self.adapter.as_ref().and_then(std::sync::Weak::upgrade).is_some_and(|adapter| adapter.supports_idle_resume())
    }

    /// Whether anything still needs this chat: work of its own, a command under way, a fallback, the server.
    fn is_needed(&self) -> bool {
        self.reserved() || self.has_outstanding_work() || self.keep_for_fallback()
            || self.registry.as_ref().and_then(std::sync::Weak::upgrade).is_some_and(|chats| chats.busy_hook.get().is_some_and(|hook| hook(self)))
    }

    /// Release the harness child and keep the chat: its id, transcript, streams and last readings.
    /// False when anything still needs the child, which then stays.
    pub fn try_park(&self) -> bool {
        {
            let mut held = self.lifecycle();
            if held.phase != Phase::Live { return false; }
            held.phase = Phase::Parking;
        }
        let parked = blocking(|| self.release());
        self.settle_phase(if parked { Phase::Parked } else { Phase::Live }, None);
        parked
    }

    fn settle_phase(&self, phase: Phase, refused: Option<WakeError>) {
        *self.lifecycle() = Lifecycle { phase, refused };
        self.moved.notify_all();
    }

    fn release(&self) -> bool {
        let idle = || self.status() == Status::Idle && !self.is_closing() && self.is_replayable() && !self.is_needed();
        if !idle() { return false; }
        let (Some(adapter), Some(live)) = (self.adapter.as_ref().and_then(std::sync::Weak::upgrade), self.live()) else { return false };
        // Asked, and read, while the child can still answer.
        if !live.can_park(std::path::Path::new(&self.workspace.path)) { return false; }
        let kept = Parked { config: live.config(), models: live.models(), todos: live.todos(), commands: live.commands(), tail: None };
        // The last look, with nothing slow between it and the detach. A command that came in meanwhile holds the chat
        // already, so it keeps the child; a later one waits for the park and wakes the chat.
        if !idle() { return false; }
        self.generation.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        if let Some(pump) = self.pump.lock().ok().and_then(|mut pump| pump.take()) { pump.abort(); }
        self.drop_tools();
        if let Ok(mut parked) = self.parked.lock() { *parked = Some(kept); }
        if let Ok(mut slot) = self.live.lock() { *slot = None; }
        live.dispose();
        // Read once the child is gone: what it wrote on its way out is its own.
        let tail = self.saved_tail(&*adapter);
        if let Ok(mut parked) = self.parked.lock() && let Some(parked) = parked.as_mut() { parked.tail = tail; }
        true
    }

    /// The child's tool tokens stop working with it.
    fn drop_tools(&self) {
        if let Ok(mut token) = self.orchestration_token.lock() { *token = None; }
        if let Some(chats) = self.registry.as_ref().and_then(std::sync::Weak::upgrade) && let Some(hook) = chats.park_hook.get() { hook(self); }
    }

    /// Hold the child for one command, waking a parked chat first. Held before the look, so a park under way
    /// stands down or is waited for.
    fn with_child(&self) -> Result<Hold<'_>, WakeError> {
        self.reservations.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let hold = Hold(self);
        blocking(|| self.ensure_live())?;
        Ok(hold)
    }

    /// Have a child: wait for a park or a wake under way, wake a parked chat (once, however many ask).
    fn ensure_live(&self) -> Result<(), WakeError> {
        let mut waited = false;
        let mut held = self.lifecycle();
        loop {
            match held.phase {
                Phase::Live => return Ok(()),
                Phase::Closed => return Err(WakeError::new(410, "chat_closed", "This chat was closed")),
                Phase::Parked => match held.refused.clone().filter(|_| waited) {
                    Some(refused) => return Err(refused),
                    None => break,
                },
                Phase::Waking => waited = true,
                Phase::Parking => {}
            }
            held = self.moved.wait(held).unwrap_or_else(std::sync::PoisonError::into_inner);
        }
        held.phase = Phase::Waking;
        drop(held);
        let woken = self.wake();
        self.settle_phase(if woken.is_ok() { Phase::Live } else { Phase::Parked }, woken.clone().err());
        // A chat that no longer matches its session can never wake: closing it lets a reopen read the real one.
        if let Err(error) = &woken && error.code == "session_changed"
            && let (Some(chats), Some(chat)) = (self.registry.as_ref().and_then(std::sync::Weak::upgrade), self.self_ref.get().and_then(std::sync::Weak::upgrade))
            && let Some(gate) = self.claim_close()
        { chats.close_claimed(&chat, gate, &error.message); }
        woken
    }

    fn wake(&self) -> Result<(), WakeError> {
        let (Some(adapter), Some(chats)) = (self.adapter.as_ref().and_then(std::sync::Weak::upgrade), self.registry.as_ref().and_then(std::sync::Weak::upgrade)) else {
            return Err(WakeError::new(502, "harness_init_failed", "This chat has no harness to resume"));
        };
        let name = adapter.display_name();
        let Some(native) = self.session_native() else { return Err(WakeError::new(409, "not_started", "This chat has no saved session to reopen")) };
        // A probe that cannot answer blocks no resume, here as when a session is opened.
        if adapter.held_elsewhere(&native).unwrap_or(false) {
            return Err(WakeError::new(409, "session_held", format!("This session is open in another {name}: close that one first, or opening it here would run a second {name} on the same session")));
        }
        let Some(saved) = self.saved_tail(&*adapter) else { return Err(WakeError::new(404, "session_not_found", "That session is not in this workspace's session list")) };
        let kept = self.parked.lock().ok().and_then(|parked| parked.as_ref().map(|parked| (parked.tail.clone(), parked.config.clone())));
        let (tail, wanted) = kept.unwrap_or_default();
        if tail.is_some_and(|tail| tail != saved) {
            return Err(WakeError::new(409, "session_changed", "This session went on in another program: open it again to see what was added"));
        }
        let mut options = self.open_options.lock().map(|options| options.clone()).unwrap_or_default();
        options.deferred = true;
        if let Some(env) = options.tool_env.as_mut() { chats.renew_tools(&self.chat_id, env); }
        let token = options.orchestration_token();
        let (live, mut rx) = adapter.open(Some(&native), std::path::Path::new(&self.workspace.path), options);
        let live: Arc<dyn LiveChat> = Arc::from(live);
        let started = self.startup(&mut rx).map_err(|message| WakeError::new(502, "harness_init_failed", format!("{name} failed to resume: {message}")))
            .and_then(|events| self.restore(&*live, name, &native, wanted).map(|restored| (events, restored)))
            .and_then(|events| if self.is_closing() { Err(WakeError::new(410, "chat_closed", "This chat was closed")) } else { Ok(events) });
        let (events, restored) = match started {
            Ok(started) => started,
            Err(error) => {
                live.dispose();
                self.drop_tools();
                return Err(error);
            }
        };
        let generation = self.generation.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
        if let Ok(mut slot) = self.live.lock() { *slot = Some(Arc::clone(&live)); }
        if let Ok(mut parked) = self.parked.lock() { *parked = None; }
        if token.is_some() {
            if let Ok(mut held) = self.orchestration_token.lock() { *held = token; }
            if let Some(hook) = chats.chat_open_hook.get() { hook(&self.chat_id); }
        }
        for event in events { self.apply(event); }
        // What the child opened with was said before its settings were given back.
        if restored && let Some(config) = live.config() { self.apply(HarnessEvent::Config { config }); }
        if let Some(chat) = self.self_ref.get().and_then(std::sync::Weak::upgrade) { chat.spawn_pump(live, rx, generation); }
        Ok(())
    }

    /// What a resumed child says until it is ready, for the chat to apply once it is bound. The conversation it
    /// replays is on the transcript already.
    fn startup(&self, rx: &mut tokio::sync::mpsc::UnboundedReceiver<HarnessEvent>) -> Result<Vec<HarnessEvent>, String> {
        let deadline = std::time::Instant::now() + WAKE_TIMEOUT;
        let mut events = Vec::new();
        let mut problem = None;
        loop {
            match rx.try_recv() {
                Ok(HarnessEvent::Ready) => return Ok(events),
                Ok(HarnessEvent::Fatal { message }) => return Err(message),
                Ok(HarnessEvent::Settled) => if let Some(problem) = problem { return Err(problem) },
                Ok(HarnessEvent::History { .. }) => {}
                Ok(event) => {
                    if let HarnessEvent::Notice { level: NoticeLevel::Error, text } = &event { problem = Some(text.clone()); }
                    events.push(event);
                }
                Err(tokio::sync::mpsc::error::TryRecvError::Disconnected) => return Err("the harness closed before it was ready".into()),
                Err(tokio::sync::mpsc::error::TryRecvError::Empty) => {
                    if self.is_closing() { return Err("this chat was closed".into()); }
                    if std::time::Instant::now() > deadline { return Err("it did not resume in time".into()); }
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
            }
        }
    }

    /// Give a resumed child the settings this chat last had, and say whether any had to be. A model it will not take
    /// back refuses the wake, so no prompt runs on one nobody chose; picking another lifts that ([`Self::set_config`]).
    fn restore(&self, live: &dyn LiveChat, name: &str, native: &str, wanted: Option<Value>) -> Result<bool, WakeError> {
        // Anything but this very session would write someone else's.
        let opened = live.native_id();
        if !opened.is_empty() && opened != native {
            return Err(WakeError::new(409, "session_changed", format!("{name} resumed a different session: open this one again from the session list")));
        }
        let Some(wanted) = wanted else { return Ok(false) };
        let actual = live.config().unwrap_or(Value::Null);
        // Only a mode the person picked here is put back (`OpenChat::permission_mode`, before this). One that is still
        // another is never replayed: a mode is a grant, so such a session is opened afresh.
        if actual["permissionMode"] != wanted["permissionMode"] {
            return Err(WakeError::new(409, "session_changed", format!("{name} resumed this session with another permission mode: open it again to check it")));
        }
        let caps = &self.capabilities;
        let mut patch = serde_json::Map::new();
        for (key, allowed) in [("model", caps.supports_model_selection), ("agent", caps.supports_agent_selection)] {
            if allowed && let Some(want) = wanted[key].as_str().filter(|want| !want.is_empty()) && actual[key].as_str() != Some(want) { patch.insert(key.into(), json!(want)); }
        }
        let chosen = !patch.is_empty();
        if chosen && !live.set_config(&Value::Object(patch.clone())) {
            let what = patch.get("model").or(patch.get("agent")).and_then(Value::as_str).unwrap_or_default();
            return Err(WakeError::new(502, "harness_init_failed", format!("{name} no longer takes {what}, which this chat was using: pick another to go on")));
        }
        // The level is the model's own, so it goes after it; one that is not offered any more is left where the harness has it.
        let level = wanted["thinkingLevel"].as_str().unwrap_or_default();
        let now = if chosen { live.config().unwrap_or(Value::Null) } else { actual };
        let levelled = now["thinkingLevel"].as_str().unwrap_or_default() != level
            && if level.is_empty() { caps.supports_thinking_default } else { caps.supports_thinking_level }
            && live.set_config(&json!({ "thinkingLevel": level }));
        Ok(chosen || levelled)
    }

    /// Consume one child's event stream for as long as its generation is current.
    fn spawn_pump(self: &Arc<Self>, live: Arc<dyn LiveChat>, rx: tokio::sync::mpsc::UnboundedReceiver<HarnessEvent>, generation: u64) {
        let (chat, inbox) = (Arc::clone(self), Arc::new(Mutex::new(rx)));
        *self.inbox.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Arc::downgrade(&inbox);
        let task = async move {
            while let Some(event) = std::future::poll_fn(|cx| inbox.lock().unwrap_or_else(std::sync::PoisonError::into_inner).poll_recv(cx)).await {
                if chat.generation.load(std::sync::atomic::Ordering::SeqCst) != generation { break; }
                chat.hear(event);
            }
            let _ = live;
        };
        let handle = match &self.runtime { Some(runtime) => runtime.spawn(task), None => tokio::spawn(task) };
        if let Ok(mut pump) = self.pump.lock() { if let Some(previous) = pump.replace(handle.abort_handle()) { previous.abort(); } }
    }

    /// What the child had already said when its run was stopped, taken now: read after the next prompt, a stopped
    /// reply's last words would open that one's answer.
    fn drain(&self) {
        let Some(chat) = self.self_ref.get().and_then(std::sync::Weak::upgrade) else { return };
        let Some(inbox) = self.inbox.lock().ok().and_then(|inbox| inbox.upgrade()) else { return };
        let next = || inbox.lock().ok().and_then(|mut inbox| inbox.try_recv().ok());
        let waiting = inbox.lock().map_or(0, |inbox| inbox.len());
        for event in std::iter::from_fn(next).take(waiting) { chat.hear(event); }
    }

    /// One event from the child: a request to delegate goes to the orchestrator, the rest to the transcript.
    fn hear(self: &Arc<Self>, event: HarnessEvent) {
        if let HarnessEvent::Delegate { title, brief } = &event {
            if let Some(chats) = self.registry.as_ref().and_then(std::sync::Weak::upgrade)
                && let Some(hook) = chats.delegate_hook.get().cloned()
            {
                let (computer, folder) = title.strip_prefix("delegate computer:").map(|target| {
                    let (computer, folder) = target.split_once(" folder:").unwrap_or((target, ""));
                    (Some(computer.split_whitespace().next().unwrap_or("").to_string()), (!folder.is_empty()).then(|| folder.trim().to_string()))
                }).unwrap_or((None, None));
                let request = DelegateRequest { brief: brief.clone(), title: Some(title.clone()), harness: None, model: None, thinking_level: None, role: None, access: None, isolation: None, write_scope: None, client_request_id: None, completion_group: None, notify: None, now: crate::chats::now_ms(), computer, folder, ..Default::default() };
                hook(self, request);
            } else {
                self.apply(HarnessEvent::Notice { level: NoticeLevel::Error, text: "awui orchestration is not wired on this server".into() });
            }
            return;
        }
        if event == HarnessEvent::Settled && self.status() == Status::Disposed { return; }
        let called = matches!(event, HarnessEvent::ToolEnd { .. });
        self.apply(event);
        if called { self.context_soon(); }
    }

    /// When this chat last had activity or a reader, in milliseconds.
    pub fn last_seen(&self) -> i64 {
        self.last_seen.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// Claim the one close of this chat. False when another close already claimed it or it is disposed.
    fn claim_close(&self) -> Option<Arc<CloseGate>> {
        let mut closing = self.closing.lock().ok()?;
        if closing.is_some() || self.status() == Status::Disposed { return None; }
        let gate = Arc::new(CloseGate::default());
        *closing = Some(Arc::clone(&gate));
        Some(gate)
    }

    /// Close the chat once: concurrent and repeated calls share one teardown and wait for it.
    pub fn dispose(&self, reason: &str) {
        match self.claim_close() {
            Some(gate) => self.finish_close(gate, reason),
            None => self.await_close(),
        }
    }

    /// Claim the close of a chat nothing needs and nobody watches. The claim and the look are one step: a command
    /// that comes in later is told the chat is closed, never lost with it.
    fn claim_idle_close(&self) -> Option<Arc<CloseGate>> {
        let mut held = self.lifecycle();
        if !matches!(held.phase, Phase::Live | Phase::Parked) || self.reserved() || self.has_outstanding_work() || self.viewers() > 0 { return None; }
        let gate = self.claim_close()?;
        held.phase = Phase::Closed;
        Some(gate)
    }

    /// The single teardown for a claimed close.
    fn finish_close(&self, gate: Arc<CloseGate>, reason: &str) {
        // A closed chat keeps no timer.
        self.clear_continue(false);
        if let Ok(mut state) = self.state.lock() {
            state.status = Status::Disposed;
        }
        self.status_moved.notify_waiters();
        // The harness's stop and dispose can take seconds; readers must still get items() meanwhile.
        blocking(|| {
            // A park or a wake under way ends first, so the child it leaves is the one stopped here.
            let mut held = self.lifecycle();
            while matches!(held.phase, Phase::Parking | Phase::Waking) { held = self.moved.wait(held).unwrap_or_else(std::sync::PoisonError::into_inner); }
            held.phase = Phase::Closed;
            drop(held);
            self.moved.notify_all();
            if let Some(live) = self.live() { live.stop(); live.dispose(); }
        });
        // The pump holds the chat and its child: left waiting for one more event, it would keep both for good.
        if let Some(pump) = self.pump.lock().ok().and_then(|mut pump| pump.take()) { pump.abort(); }
        if let Ok(mut state) = self.state.lock() {
            state.disposed_reason = Some(reason.to_string());
            state.run_started_at = None;
        }
        self.publish(json!({ "type": "disposed", "reason": reason }));
        self.changed();
        if let Ok(mut done) = gate.done.lock() { *done = true; }
        gate.wake.notify_all();
    }

    /// Test helper: this chat as if nothing had happened in it, and nobody had watched it, for `ms`.
    #[doc(hidden)]
    pub fn age_by(&self, ms: i64) {
        let at = now_ms() - ms;
        self.idle_since.store(at, std::sync::atomic::Ordering::SeqCst);
        if self.viewers() == 0 { self.unviewed_since.store(at, std::sync::atomic::Ordering::SeqCst); }
    }

    /// Whether a close is in flight or done.
    pub fn is_closing(&self) -> bool {
        self.closing.lock().is_ok_and(|closing| closing.is_some()) || self.status() == Status::Disposed
    }

    /// Wait for a close in progress (or done) to finish its teardown.
    pub fn await_close(&self) {
        let gate = self.closing.lock().ok().and_then(|closing| closing.clone());
        if let Some(gate) = gate {
            let mut done = gate.done.lock().unwrap_or_else(|error| error.into_inner());
            while !*done { done = gate.wake.wait(done).unwrap_or_else(|error| error.into_inner()); }
        }
    }

    /// Record the moment the last viewer disconnected: the abandoned cleanup measures from here.
    fn note_viewer_left(&self) {
        let at = now_ms();
        self.last_seen.store(at, std::sync::atomic::Ordering::SeqCst);
        self.unviewed_since.store(at, std::sync::atomic::Ordering::SeqCst);
    }

    /// The frames a stream resumes from, the live stream, and whether `last` was a cursor
    /// still inside the replay window. A cursor that is not (no cursor at all, one past the
    /// newest event, or one older than the window) replays nothing: the caller sends a fresh
    /// snapshot instead, which stands for every frame before it.
    pub fn subscribe(&self, last: Option<u64>) -> (Vec<Frame>, Subscription, bool) {
        self.last_seen.store(now_ms(), std::sync::atomic::Ordering::SeqCst);
        self.unviewed_since.store(-1, std::sync::atomic::Ordering::SeqCst);
        let Ok(log) = self.log.lock() else { return (Vec::new(), self.subscription(), false) };
        // Joined under the log's lock, as `publish` sends: the replay and the live frames meet with no gap and no repeat.
        let live = self.subscription();
        match last {
            Some(last) if in_window(&log, last) => (log.frames.iter().filter(|frame| frame.id > last).cloned().collect(), live, true),
            // No cursor, or one this log cannot resume: the caller opens with its own snapshot, which
            // stands for every frame before it (the web's EventLog.subscribe replays nothing too).
            _ => (Vec::new(), live, false),
        }
    }

    fn subscription(&self) -> Subscription {
        Subscription { inner: Some(self.tx.subscribe()), chat: self.self_ref.get().cloned() }
    }

    /// The newest event id in this chat's log (the snapshot's `lastEventId`).
    pub fn last_event_id(&self) -> u64 {
        self.log.lock().map(|log| log.next).unwrap_or(0)
    }

    /// Every buffered frame in order. A live attach with no cursor (a new external viewer)
    /// needs the transcript events beside its reset snapshot, while the SSE contract for
    /// `subscribe(None)` is snapshot only, no replay.
    pub fn buffered_frames(&self) -> Vec<Frame> {
        self.log.lock().map(|log| log.frames.iter().cloned().collect()).unwrap_or_default()
    }

    /// A chat's items as they are now (a fork seeds a new session with them).
    /// The requests waiting on a person: what the snapshot's `pending` carries.
    /// A waiting `form` request's HTML, when the harness asks by form.
    pub fn pending_form(&self, request_id: &str) -> Option<String> {
        let is_form = self.state.lock().ok().is_some_and(|state| {
            state
                .pending
                .iter()
                .any(|request| request.get("id").and_then(Value::as_str) == Some(request_id) && request.get("kind").and_then(Value::as_str) == Some("form"))
        });
        is_form.then(|| self.live().and_then(|live| live.form_html(request_id))).flatten()
    }

    pub fn pending_requests(&self) -> Vec<Value> {
        self.state.lock().map(|state| state.pending.clone()).unwrap_or_default()
    }

    /// How many requests are waiting, without cloning their bodies.
    fn pending_len(&self) -> usize {
        self.state.lock().map(|state| state.pending.len()).unwrap_or(0)
    }

    /// Answer one of the harness's requests. The outcome is what the reference's route returns:
    /// the option the person picked, or approved/denied for a yes-or-no card.
    ///
    /// A request that is no longer pending is refused rather than answered twice — the harness
    /// has moved on, and a second answer would be sent to a child that is not waiting.
    /// Change what the composer may change: a permission mode mid-run, the rest only at rest.
    ///
    /// The rules are the reference's (`setConfig`): a busy run refuses a model, thinking level or
    /// agent change with `409 busy`; a harness that declares no such setting is `400 unsupported`;
    /// a mode the chat does not offer is `400 unsupported` too, rather than stored and ignored.
    /// An empty thinking level clears an override only when the harness declares
    /// `supportsThinkingDefault`; otherwise it is not silently reinterpreted as "default".
    /// A person's own change from the chat's pickers: a permission mode among it is this session's from now on, past
    /// this harness process ([`KeptModes`]).
    pub fn pick_config(&self, patch: &Value) -> Result<Value, (u16, &'static str)> {
        let config = self.set_config(patch)?;
        if let Some(mode) = patch.get("permissionMode").and_then(Value::as_str) { self.keep_mode(mode); }
        Ok(config)
    }

    /// The permission mode a person picked in this chat, if anyone did.
    pub fn kept_mode(&self) -> Option<String> {
        self.kept_mode.lock().ok().and_then(|kept| kept.clone())
    }

    fn keep_mode(&self, mode: &str) {
        if let Ok(mut kept) = self.kept_mode.lock() { *kept = Some(mode.to_string()); }
        // A sleeping chat wakes with the options it was opened with.
        if let Ok(mut options) = self.open_options.lock() && !options.read_only { options.permission_mode = Some(mode.to_string()); }
        self.store_mode();
    }

    /// Record the kept mode under the session as it is named now: once it has a name, and again when it moves to another.
    fn store_mode(&self) {
        if let (Some(mode), Some(session), Some(chats)) = (self.kept_mode(), self.session_id(), self.registry.as_ref().and_then(std::sync::Weak::upgrade))
            && let Some(kept) = chats.kept_modes.get()
        {
            kept.keep_mode(&session, &mode);
        }
    }

    pub fn set_config(&self, patch: &Value) -> Result<Value, (u16, &'static str)> {
        // A sleeping chat is not asked to take back the choice being replaced: that one may be gone, and then no pick could ever land.
        let edit = |edit: &mut dyn FnMut(&mut Value)| if let Ok(mut parked) = self.parked.lock() && let Some(config) = parked.as_mut().and_then(|parked| parked.config.as_mut()) { edit(config); };
        let mut replaced = Vec::new();
        edit(&mut |config| for key in ["model", "agent"] {
            if patch.get(key).is_some() && let Some(slept_on) = config.get_mut(key) { replaced.push((key, slept_on.take())); }
        });
        let _child = self.with_child().map_err(|error| {
            edit(&mut |config| for (key, slept_on) in &replaced { config[*key] = slept_on.clone(); });
            (error.status, error.code)
        })?;
        let idle = matches!(self.status(), Status::Idle | Status::Error);
        let wants_model = patch.get("model").is_some();
        let wants_thinking = patch.get("thinkingLevel").is_some();
        let wants_agent = patch.get("agent").is_some();
        if !idle && (wants_model || wants_thinking || wants_agent) {
            return Err((409, "busy"));
        }
        if wants_model && !self.capabilities.supports_model_selection {
            return Err((400, "unsupported"));
        }
        if wants_thinking && !self.capabilities.supports_thinking_level {
            return Err((400, "unsupported"));
        }
        if wants_thinking
            && patch.get("thinkingLevel").and_then(Value::as_str) == Some("")
            && !self.capabilities.supports_thinking_default
        {
            return Err((400, "unsupported"));
        }
        if wants_agent && !self.capabilities.supports_agent_selection {
            return Err((400, "unsupported"));
        }
        let mut changed_mode = false;
        if let Some(mode) = patch.get("permissionMode").and_then(Value::as_str) {
            if !self.capabilities.supports_permission_mode {
                return Err((400, "unsupported"));
            }
            if !self.permission_modes().iter().any(|id| id == mode) {
                return Err((400, "unsupported"));
            }
            if let Ok(mut state) = self.state.lock() {
                state.permission_mode = mode.to_string();
            }
            changed_mode = true;
        }
        if let Some(level) = patch.get("thinkingLevel").and_then(Value::as_str) {
            if let Ok(mut state) = self.state.lock() {
                state.thinking_level = level.to_string();
            }
        }
        if let Some(model) = patch.get("model").and_then(Value::as_str) {
            if let Ok(mut state) = self.state.lock() {
                state.current_model = Some(model.to_string());
                state.picked_model = Some(model.to_string());
            }
        }
        if (wants_model || wants_thinking || wants_agent || changed_mode) && !self.live().is_some_and(|live| { let patch = patch.clone(); blocking(move || live.set_config(&patch)) }) {
            return Err((422, "config_rejected"));
        }
        if changed_mode { self.unreplayable.store(true, std::sync::atomic::Ordering::SeqCst); }
        let config = self.config_json();
        self.publish(json!({ "type": "config", "config": config }));
        if wants_model { self.refresh_context(ContextAt::Changed); }
        Ok(config)
    }

    /// The mode ids this chat offers.
    fn permission_modes(&self) -> Vec<String> {
        self.config_json().get("permissionModes").and_then(Value::as_array).cloned().map(|modes| modes.iter().filter_map(|mode| mode.get("id").and_then(Value::as_str).map(str::to_string)).collect())
            .unwrap_or_else(|| ["default", "acceptEdits", "bypass"].iter().map(|id| id.to_string()).collect())
    }

    pub fn answer(&self,request_id:&str,answer:Value,denial_reason:Option<&str>)->Result<String,(u16,&'static str,&'static str)>{
        self.answer_local(request_id,answer,denial_reason)
    }
    pub fn answer_local(
        &self,
        request_id: &str,
        answer: Value,
        denial_reason: Option<&str>,
    ) -> Result<String, (u16, &'static str, &'static str)> {
        let request = {
            let Ok(state) = self.state.lock() else {
                return Err((409, "request_resolved", "This request was already answered or cancelled"));
            };
            let Some(request) = state
                .pending
                .iter()
                .find(|request| request.get("id").and_then(|id| id.as_str()) == Some(request_id))
                .cloned()
            else {
                return Err((409, "request_resolved", "This request was already answered or cancelled"));
            };
            request
        };
        if request.get("secret").and_then(Value::as_bool) == Some(true)
            && answer.get("kind").and_then(Value::as_str) == Some("input")
            && let Some(value) = answer.get("value").and_then(Value::as_str).map(str::trim).filter(|value| value.len() >= 8)
            && let Ok(mut state) = self.state.lock()
        {
            state.secret_answers.push(value.to_string());
            let excess = state.secret_answers.len().saturating_sub(32);
            state.secret_answers.drain(..excess);
        }
        // A reason belongs only with this approval's Deny, never beside another answer: it is an
        // explanation of a refusal, never a second implicit approval.
        if let Some(reason) = denial_reason
            && !is_denial(&request, &answer)
        {
            let _ = reason;
            return Err((
                400,
                "bad_denial_reason",
                "A reason belongs only with this approval's Deny answer",
            ));
        }
        let outcome = {
            let Ok(mut state) = self.state.lock() else {
                return Err((409, "request_resolved", "This request was already answered or cancelled"));
            };
            let Some(at) = state
                .pending
                .iter()
                .position(|request| request.get("id").and_then(|id| id.as_str()) == Some(request_id))
            else {
                return Err((409, "request_resolved", "This request was already answered or cancelled"));
            };
            state.pending.remove(at);
            // The item keeps the answer beside the question, as the reference's reducer does.
            let effect = state.items.iter().find(|item| item["kind"] == "request" && item["request"]["id"] == request_id).and_then(|item| item["outcome"].as_str().map(str::to_string));
            let outcome = effect.unwrap_or_else(||describe_answer(&request, &answer));
            if let Some(item) = state.items.iter_mut().find(|item| {
                item.get("kind").and_then(|kind| kind.as_str()) == Some("request")
                    && item.get("request").and_then(|r| r.get("id")).and_then(|id| id.as_str()) == Some(request_id)
            }) {
                item["outcome"] = Value::String(outcome.clone());
                if let Some(reason) = denial_reason {
                    item["denialReason"] = Value::String(reason.to_string());
                }
            }
            outcome
        };
        if !request_id.starts_with("rtn-") && !request_id.starts_with("dc-") && let Some(live) = self.live() { live.respond(request_id, answer.clone()); }
        let mut resolved = json!({ "type": "request_resolved", "requestId": request_id, "outcome": outcome });
        if let Some(reason) = denial_reason {
            resolved["denialReason"] = Value::String(reason.to_string());
        }
        self.publish(resolved);
        // The item keeps the answer beside the question, so a reopened chat shows what was decided.
        if let Ok(state) = self.state.lock() {
            if let Some(item) = state.items.iter().find(|item| {
                item.get("kind").and_then(|kind| kind.as_str()) == Some("request")
                    && item.get("request").and_then(|r| r.get("id")).and_then(|id| id.as_str()) == Some(request_id)
            }) {
                self.publish(json!({ "type": "item", "item": item }));
            }
        }
        Ok(outcome)
    }

    /// Bind only a server-chosen bot identity; it is never accepted from a tool argument.
    pub fn attach_bot(&self,id:&str,name:&str,harness:&str){if let Ok(mut bot)=self.bot.lock(){*bot=Some((id.into(),name.into(),harness.into()));}self.changed();}
    pub fn bot_identity(&self)->Option<(String,String,String)>{self.bot.lock().ok()?.clone()}
    /// A memory editor can refuse an exact secret the person typed into a form.
    /// Values never leave the server through this accessor's public callers.
    pub fn secret_values(&self) -> Vec<String> { self.state.lock().map(|state|state.secret_answers.clone()).unwrap_or_default() }
    /// Replace the already-answered card's effect text, not its explicit user choice.
    pub fn settle_orchestration_request(&self,id:&str,outcome:&str){
        let published = if let Ok(mut state)=self.state.lock(){
            let Some(item)=state.items.iter_mut().find(|item|item["kind"]=="request"&&item["request"]["id"]==id)else{return};
            item["outcome"]=outcome.into();
            Some(item.clone())
        }else{return};
        if let Some(item)=published{self.publish(json!({"type":"item","item":item}));}
    }

    pub fn items(&self) -> Vec<Value> {
        self.state
            .lock()
            .map(|state| state.items.clone())
            .unwrap_or_default()
    }

    /// What this session's store holds from before the compaction the transcript starts at, never part of its turns.
    pub fn earlier(&self) -> Vec<Value> {
        let first: Vec<Value> = self.state.lock().map(|state| state.items.first().cloned().into_iter().collect()).unwrap_or_default();
        let (Some(adapter), Some(native)) = (self.adapter.as_ref().and_then(std::sync::Weak::upgrade), self.session_native()) else { return Vec::new() };
        blocking(|| crate::handoff::earlier_items(adapter.as_ref(), std::path::Path::new(&self.workspace.path), &native, &first))
    }

    /// The whole conversation, for a handoff: the transcript behind what stood before its compaction.
    pub fn whole_items(&self) -> Vec<Value> { [self.earlier(), self.items()].concat() }

    /// Publish a server-owned request through the ordinary reducer. The harness remains the only
    /// source of conversation events; owui's own review cards use this deliberately small door.
    pub fn publish_orchestration_event(&self, event: crate::types::HarnessEvent) { self.apply(event); }
    pub fn orchestration_token(&self) -> Option<String> { self.orchestration_token.lock().ok()?.clone() }
    /// A resumed worker's new scoped token is server metadata, not a harness credential.
    pub fn orchestration_slot(&self)->&std::sync::Mutex<Option<String>> { &self.orchestration_token }
    /// Set the model the next run starts on, as the composer's picker does.
    pub fn set_model(&self, model: &str) {
        self.apply(HarnessEvent::Config { config: serde_json::json!({ "model": model }) });
    }

    /// Keep this chat out of the person's session list: the server made it for itself.
    pub fn hide(&self) {
        self.hidden.store(true, std::sync::atomic::Ordering::Relaxed);
        self.changed();
    }

    pub fn is_hidden(&self) -> bool {
        self.hidden.load(std::sync::atomic::Ordering::Relaxed)
    }
    /// Mark this chat as a Board room's own (never recalls from the shared book).
    pub fn mark_owned(&self) { self.owned.store(true, std::sync::atomic::Ordering::Relaxed); }
    pub fn is_owned(&self) -> bool { self.owned.load(std::sync::atomic::Ordering::Relaxed) }
    /// Mark this chat as the server's own writer (a briefing or PR writer; never recalls).
    pub fn mark_purpose(&self) { self.purpose.store(true, std::sync::atomic::Ordering::Relaxed); }
    pub fn has_purpose(&self) -> bool { self.purpose.load(std::sync::atomic::Ordering::Relaxed) }


    /// Mark this chat as a side question asked beside another: hidden from every list, and
    /// labelled by its own pane with this metadata.
    pub fn attach_side(&self, meta: SideMeta) {
        self.hide();
        if let Ok(mut side) = self.side.lock() {
            *side = Some(meta);
        }
        self.publish_snapshot();
    }

    /// This chat's side id, when it is a side chat.
    pub fn side_id(&self) -> Option<String> {
        self.side.lock().ok().and_then(|side| side.as_ref().map(|meta| meta.id.clone()))
    }

    pub fn side_meta(&self) -> Option<SideMeta> {
        self.side.lock().ok().and_then(|side| side.clone())
    }

    /// The side chats this chat's own store lists, as its snapshot and the panel read them.
    pub fn set_side_chats(&self, list: Value) {
        if let Ok(mut held) = self.side_chats.lock() {
            *held = list;
        }
        self.publish_snapshot();
    }

    /// The child list this chat last carried, to tell whether it changed.
    pub fn side_chats_json(&self) -> Value {
        self.side_chats.lock().map(|list| list.clone()).unwrap_or(Value::Null)
    }

    /// Tell this chat's viewers the child list changed (a new side chat, a status, a discard).
    pub fn announce_side_chats(&self) {
        let list = self.side_chats.lock().map(|list| list.clone()).unwrap_or(Value::Null);
        self.publish(json!({ "type": "side_chats", "sideChats": list }));
    }

    /// Rename the chat: the title a person sees and the sidebar lists. The harness's own
    /// session keeps its own name only on a harness that does not implement native rename.
    pub fn rename(&self, name: &str) -> Result<(), (u16, &'static str)> {
        // The reference's `Chat.rename`: a harness that declares no native rename refuses it,
        // so the route can answer 400 instead of claiming a title the agent never took.
        if !self.capabilities.supports_rename { return Err((400, "unsupported")) }
        let _child = self.with_child().map_err(|error| (error.status, error.code))?;
        if let Some(live) = self.live() { let _ = blocking(move || live.rename(name)); }
        if let Ok(mut state) = self.state.lock() {
            if state.status == Status::Disposed {
                return Err((409, "disposed"));
            }
            state.title = name.to_string();
        }
        let session_id = self.session_id();
        self.publish(serde_json::json!({ "type": "title", "title": name, "sessionId": session_id }));
        self.changed();
        Ok(())
    }

    /// Show what a prompt brought from the memory book, as pi-book's own recall row is shown:
    /// sets the chat's recalled marker to the prompt's item and appends the notice row.
    fn note_recall_into(&self, state: &mut State, user_id: &str, sent: &str, at: Option<i64>) -> Option<Value> {
        let row = recall_row(user_id, sent, at)?;
        state.recalled_in = Some(user_id.to_string());
        state.items.push(row.clone());
        Some(row)
    }

    /// A prompt-only side chat asks for read-only with every prompt (a steer and a queued one alike): its harness has
    /// no mode to enforce it. Said once, however many ways the prompt came through.
    fn ask_read_only(&self, text: &str) -> String {
        let line = crate::handoff::SIDE_READ_ONLY_LINE;
        if self.side_meta().is_none_or(|side| side.read_only) || text.starts_with(line) || is_slash_command(text.trim()) { return text.to_string(); }
        format!("{line}\n\n{text}")
    }

    /// The prompt with the earlier notes it should carry: once, then again after a compaction or
    /// a cut took them away. Never for a slash command, for work the server does itself, or
    /// beside another chat that has them already.
    fn with_recall(&self, text: &str) -> String {
        if self.side_id().is_some() { return self.ask_read_only(text); }
        let Some(recall) = &self.recall else { return text.to_string() };
        if self.state.lock().ok().and_then(|state| state.recalled_in.clone()).is_some() { return text.to_string(); }
        if self.is_owned() || self.has_purpose() { return text.to_string(); }
        let visible = awui_core::envelope::visible_of_envelope(text);
        let words = visible.trim();
        if words.is_empty() || is_slash_command(words) { return text.to_string(); }
        let block = blocking(|| recall(self, words));
        if block.is_empty() { text.to_string() } else { format!("{text}\n\n{block}") }
    }

    /// Fill a new chat with a previous transcript: the fork's session starts where
    /// the old one was at that turn, never with its abandoned branch.
    pub fn seed(&self, mut items: Vec<Value>) {
        if !self.capabilities.jobs_survive_restart { stop_loaded_jobs(&mut items); }
        if let Ok(mut state) = self.state.lock() {
            let (loaded, recalled) = split_recall(items);
            state.recalled_in = recalled;
            state.next_item = loaded.len() as u64;
            state.title = first_user_text(&loaded);
            let newest = loaded.iter().filter_map(|item| {
                item.get("at").and_then(Value::as_i64).or_else(|| item.get("endedAt").and_then(Value::as_i64))
            }).max().filter(|at| *at > 0);
            if let Some(at) = newest { state.last_activity = at; }
            state.items = loaded;
        }
        self.sync_checkpoint_turns();
        self.follow_jobs(&self.items());
    }

    /// The name the harness keeps for a reopened session, over the first prompt `seed` fell back to.
    fn name_from_store(&self, title: Option<String>) {
        let Some(title) = title.filter(|title| !title.trim().is_empty()) else { return };
        let visible = awui_core::envelope::title_without_memory(&awui_core::envelope::visible_of_envelope(&title));
        if let Ok(mut state) = self.state.lock() { state.title = visible; }
    }

    /// The transcript a harness replayed while it opened, put above whatever was said since.
    fn load_replay(&self, mut items: Vec<Value>) {
        if items.is_empty() { return; }
        if !self.capabilities.jobs_survive_restart { stop_loaded_jobs(&mut items); }
        if let Ok(mut state) = self.state.lock() {
            // Only a chat opened without a stored transcript takes a replay; a second one is the same record.
            if !std::mem::take(&mut state.awaiting_replay) { return; }
            let fallback = first_user_text(&state.items);
            let (mut loaded, recalled) = split_recall(items);
            if recalled.is_some() { state.recalled_in = recalled; }
            state.next_item += loaded.len() as u64;
            if state.title.is_empty() || state.title == fallback { state.title = first_user_text(&loaded); }
            let shift = loaded.len();
            loaded.append(&mut state.items);
            state.items = loaded;
            if let Some(at) = state.stream_item.as_mut() { *at += shift; }
        }
        self.sync_checkpoint_turns();
        self.follow_jobs(&self.items());
        self.publish_snapshot();
    }

    /// Recorded and sent in one step: a viewer that joins between the two would miss the frame or get it twice.
    /// Whether this chat offers a next prompt: the setting, and that a person is the one who writes here.
    fn suggests(&self) -> bool {
        !self.is_owned() && !self.has_purpose() && self.side_id().is_none() && self.lineage().is_none() && self.suggestions.as_ref().is_some_and(|on| on())
    }

    /// Whatever starts now was not what the last suggestion was guessed for.
    fn clear_suggestion(&self) {
        if self.state.lock().is_ok_and(|mut state| state.suggestion.take().is_some()) { self.publish(json!({ "type": "suggestion", "text": null })); }
    }

    fn publish(&self, event: Value) {
        let Ok(mut log) = self.log.lock() else { return };
        log.next += 1;
        let frame = Frame::new(log.next, event);
        log.frames.push_back(frame.clone());
        while log.frames.len() > LOG_CAPACITY { log.frames.pop_front(); }
        let _ = self.tx.send(frame);
    }

    /// The item an open reply streams into, created on first use (chat.ts's
    /// `ensureAssistant`): a reply with no item yet opens one that carries the model
    /// its start named.
    fn ensure_assistant(&self, chat_id: &str) -> Option<usize> {
        let Ok(mut state) = self.state.lock() else {
            return None;
        };
        if let Some(at) = state.stream_item {
            return Some(at);
        }
        state.next_item += 1;
        let id = item_id(chat_id, state.next_item);
        let mut item = json!({
            "kind": "assistant",
            "id": id,
            "text": "",
            "thinking": "",
            "streaming": true,
            "at": now_ms(),
        });
        // Unlike a turn-ending `assistant_end`, a tool start does not imply a new model.
        // The web retains `currentModel` for subsequent segments in the same run.
        if let Some(model) = state.current_model.clone() {
            item["model"] = json!(model);
        }
        let at = state.items.len();
        state.items.push(item.clone());
        state.stream_item = Some(at);
        drop(state);
        self.publish(json!({ "type": "item", "item": item }));
        Some(at)
    }

    fn push_item(&self, item: Value) -> usize {
        if let Ok(mut state) = self.state.lock() {
            state.items.push(item);
            return state.items.len() - 1;
        }
        0
    }

    fn edit_item(&self, at: usize, edit: impl FnOnce(&mut Value)) -> Option<Value> {
        let Ok(mut state) = self.state.lock() else {
            return None;
        };
        let item = state.items.get_mut(at)?;
        edit(item);
        Some(item.clone())
    }

    /// Extend one item's text and publish only what was added. Both happen under the state lock: appending is the one
    /// change a client cannot apply twice, so no snapshot may hold the text while its cursor is still before the frame.
    fn stream_text(&self, item: impl FnOnce(&mut [Value]) -> Option<&mut Value>, field: &str, delta: &str) {
        let Ok(mut state) = self.state.lock() else { return };
        let Some(item) = item(&mut state.items) else { return };
        Self::append_text(item, field, delta);
        let id = item.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
        self.publish(json!({ "type": "delta", "itemId": id, "field": field, "append": delta }));
    }

    /// Append to a text field without copying its current contents.
    fn append_text(item: &mut Value, key: &str, delta: &str) {
        let Some(Value::String(text)) = item.get_mut(key) else {
            // A harness whose first field was not a string keeps the old attachment behavior.
            // This is not streamed into all text; a normal delta stays contiguous in one String.
            let previous = item.get(key).and_then(Value::as_str).unwrap_or("").to_string();
            item[key] = json!(format!("{previous}{delta}"));
            return;
        };
        text.push_str(delta);
    }


    /// A snapshot's state-derived fields borrow one lock for the whole serialization. The
    /// adapter's config/models live outside that lock and are read first, as they were before.
    fn write_snapshot_with_cursor(&self) -> (String, u64) {
        match SnapshotBorrowed::new(self) {
            Some(snapshot) => {
                let cursor = snapshot.last_event_id;
                (serde_json::to_string(&snapshot).unwrap_or_else(|_| "{}".to_string()), cursor)
            }
            None => ("{}".to_string(), 0),
        }
    }

    /// Run one synchronous read over the transcript without cloning its `Value` tree. Search
    /// and guest-history folds can therefore borrow items while omitting all snapshot metadata.
    pub fn with_items<R>(&self, read: impl FnOnce(&[Value]) -> R) -> R {
        match self.state.lock() {
            Ok(state) => read(&state.items),
            Err(_) => read(&[]),
        }
    }

    /// The list page needs one coherent metadata row, never a deep clone of a live transcript.
    pub fn session_meta(&self) -> Value {
        let Ok(state) = self.state.lock() else { return json!({}) };
        let session_id = state.session_id.clone().unwrap_or_else(|| format!("{}:live-{}", self.harness_id, self.chat_id));
        let mut event = json!({
            "id": session_id,
            "harnessId": self.harness_id,
            "title": if state.title.is_empty() { "New chat" } else { state.title.as_str() },
            "liveChatId": self.chat_id,
            "status": state.status.as_str(),
            "updatedAt": iso_of(state.talked_at.unwrap_or(state.last_activity)),
        });
        // A request waiting on a person is the sidebar's "Needs you" mark.
        if !state.pending.is_empty()
            && let Some(row) = event.as_object_mut()
        {
            row.insert("asking".to_string(), json!(true));
        }
        if self.ran_here()
            && state.lineage.is_none()
            && let Some(row) = event.as_object_mut()
        {
            row.insert("inbox".to_string(), json!(true));
        }
        if let Some(lineage)=&state.lineage {event["lineage"]=lineage.clone();}
        if !state.delegated.is_empty() {event["delegatedCount"]=json!(state.delegated.len());}
        event
    }

    /// The row as a live event tells it: a chat only opened names no date (null), so a client
    /// keeps the one its saved session has.
    pub fn overview_meta(&self) -> Value {
        let mut meta = self.session_meta();
        if self.talked_at().is_none() { meta["updatedAt"] = Value::Null; }
        meta
    }

    /// The usage report's metadata, including only the harness's own small usage record.
    pub fn usage_meta(&self) -> Option<Value> {
        let state = self.state.lock().ok()?;
        let usage = state.usage.as_ref()?;
        let model = usage.get("model").cloned().unwrap_or(Value::Null);
        let mut meta = json!({
            "sessionId": state.session_id,
            "title": state.title,
            "talkedAt": state.talked_at.unwrap_or(state.last_activity),
            "usage": usage,
            "model": model,
        });
        drop(state);
        if meta["model"].is_null() {
            meta["model"] = self.config_json().get("model").cloned().unwrap_or(Value::Null);
        }
        Some(meta)
    }

    /// Take one event from the adapter into the items and the log.
    fn apply(&self, event: HarnessEvent) {
        self.last_seen.store(now_ms(), std::sync::atomic::Ordering::SeqCst);
        if matches!(event, HarnessEvent::UserMessage { .. } | HarnessEvent::Settled) {
            self.idle_since.store(now_ms(), std::sync::atomic::Ordering::SeqCst);
        }
        // Opening must not promote the chat: only real conversation counts for the sidebar's
        // order. What a harness says while it starts (config, title, usage, context) stays quiet.
        // Grok and DSH close a resumed session's load with an empty reply to carry its usage: with
        // no run going and nothing said, that is part of opening too.
        let said = match &event {
            HarnessEvent::UserMessage { .. } => true,
            HarnessEvent::AssistantEnd { text, thinking, error, .. } => {
                !text.is_empty() || !thinking.is_empty() || error.is_some() || matches!(self.status(), Status::Running | Status::Stopping)
            }
            _ => false,
        };
        if said && let Ok(mut state) = self.state.lock() {
            state.talked_at = Some(now_ms());
        }
        let before = self.status();
        let pending_before = self.pending_len();
        let structural = matches!(event, HarnessEvent::Session { .. } | HarnessEvent::Title { .. } | HarnessEvent::Request { .. } | HarnessEvent::RequestCancelled { .. } | HarnessEvent::ToolStart { .. } | HarnessEvent::Settled);
        let stopped = self.state.lock().is_ok_and(|state| state.stopped);
        let rejected = self.state.lock().is_ok_and(|state| state.rejected);
        let started = before != Status::Running && self.status() == Status::Running;
        let settled = matches!(event, HarnessEvent::Settled)
            && (matches!(before, Status::Running | Status::Compacting | Status::Error) || rejected)
            && !stopped && self.ran_here();
        // A stopped run settles too: memory capture still sees it, though nobody is told it finished.
        let stop_settled = matches!(event, HarnessEvent::Settled) && before == Status::Stopping
            && self.state.lock().is_ok_and(|state| state.stopping.as_ref().is_some_and(|stop| stop.ran));
        let requesting = matches!(event, HarnessEvent::Request(_));
        let request = match &event { HarnessEvent::Request(request) => serde_json::to_value(request).unwrap_or(Value::Null), _ => Value::Null };
        let user_message = matches!(event, HarnessEvent::UserMessage { .. });
        self.apply_event(event);
        let after = self.status();
        if settled && matches!(after, Status::Idle | Status::Error) && !self.is_quiet()
            && let Some(registry) = self.registry.as_ref().and_then(std::sync::Weak::upgrade)
            && let Some(this) = self.self_ref.get().and_then(std::sync::Weak::upgrade)
        {
            if !self.is_hidden() && let Some(callback) = registry.settled_hook.get() { callback(&this); }
            // Memory capture sees hidden delegated children and routine runs too, but only a run: not a refused prompt or a compaction.
            if before == Status::Running && !rejected { for callback in registry.settled_hooks.lock().unwrap_or_else(|error| error.into_inner()).iter() { callback(&this); } }
        }
        if stop_settled
            && let Some(registry) = self.registry.as_ref().and_then(std::sync::Weak::upgrade)
            && let Some(this) = self.self_ref.get().and_then(std::sync::Weak::upgrade)
        {
            for callback in registry.settled_hooks.lock().unwrap_or_else(|error| error.into_inner()).iter() { callback(&this); }
        }
        if settled && before == Status::Running && !rejected && after == Status::Idle && !self.is_quiet() && self.viewers() > 0
            && self.state.lock().is_ok_and(|state| state.chain.is_empty()) && self.suggests() && let Some(live) = self.live() { live.suggest_prompt(); }
        let lifecycle = if requesting {
            Some(ChatLifecycle::Asked(request))
        } else if user_message && started {
            Some(ChatLifecycle::Started)
        } else if self.is_hidden() || self.is_quiet() {
            None
        } else if after == Status::Error && before != Status::Error && before != Status::Starting {
            Some(ChatLifecycle::Failed(self.with_items(|items| last_line(items, true))))
        } else if matches!(before, Status::Running | Status::Compacting) && after == Status::Idle && !stopped && !rejected {
            Some(ChatLifecycle::Done(Some(self.with_items(|items| last_line(items, false)).unwrap_or_else(|| "Finished".into()))))
        } else { None };
        if let Some(lifecycle) = lifecycle
            && let Some(registry) = self.registry.as_ref().and_then(std::sync::Weak::upgrade)
            && let Some(callback) = registry.lifecycle_hook.lock().ok().and_then(|hook| hook.clone())
            && let Some(this) = self.self_ref.get().and_then(std::sync::Weak::upgrade)
        { callback(&this, lifecycle); }
        if structural
            && let Some(registry) = self.registry.as_ref().and_then(std::sync::Weak::upgrade)
            && let Some(callback) = registry.structural_hook.lock().ok().and_then(|hook| hook.clone())
            && let Some(this) = self.self_ref.get()
        { callback(this.clone()); }
        // A sidebar draws the row by its status, and its Needs you mark by the requests waiting:
        // a run that settled must say so, and so must a harness that starts (or stops) asking,
        // which leaves the status running. Without the second the dot only appeared on a reload.
        if self.status() != before { self.status_moved.notify_waiters(); }
        if self.status() != before || self.pending_len() != pending_before {
            if !self.hidden.load(std::sync::atomic::Ordering::Relaxed)
                && let Some(overview) = &self.overview
            {
                overview.emit(self);
            } else {
                self.changed();
            }
        }
    }

    fn apply_event(&self, event: HarnessEvent) {
        let chat_id = self.chat_id.clone();
        match event {
            HarnessEvent::UserMessage {
                text,
                image_count,
                source,
                mut images,
                interjected,
            } => {
                let (item, finished, tied, notice) = {
                    let Ok(mut state) = self.state.lock() else { return };
                    // The opening echo can arrive after a tool or assistant frame. Merge it
                    // into the original row without interrupting the answer now on screen.
                    // OpenCode uses steer delivery for its initial inbox entry too.
                    let opening = state.expected_echo.as_ref().is_some_and(|(_, expected)| {
                        let pi = matches!(self.harness_id.as_str(), "pi" | "omp" | "awui");
                        (!interjected || self.harness_id == "opencode") && (expected == &text || pi)
                    });
                    let existing = if opening {
                        let (id, _) = state.expected_echo.take().unwrap();
                        state.items.iter().rposition(|item| item["id"] == id)
                    } else {
                        None
                    };
                    let finished = if existing.is_none() && let Some(at) = state.stream_item.take() {
                        state.current_model = None;
                        state.items.get_mut(at).map(|item| {
                            item["streaming"] = json!(false);
                            item["endedAt"] = json!(now_ms());
                            item.clone()
                        })
                    } else {
                        None
                    };
                    if existing.is_none()
                        && let Some(count) = image_count.filter(|count| *count > 0)
                        && let Some(at) = state.steer_images.iter().position(|entry|
                            entry.text == text && entry.images.len() == count as usize)
                    {
                        let entry = state.steer_images.remove(at);
                        if images.is_empty() { images = entry.images; }
                    }
                    let visible = awui_core::envelope::visible_of_prompt(&text);
                    let mut item = if let Some(at) = existing {
                        state.items[at].clone()
                    } else {
                        state.next_item += 1;
                        json!({ "kind": "user", "id": item_id(&chat_id, state.next_item), "text": visible, "at": now_ms() })
                    };
                    item["text"] = json!(visible);
                    if existing.is_none() && let Some(id) = state.links.take(&text, interjected) {
                        item["queueId"] = json!(id);
                    }
                    if interjected && existing.is_none() { item["interjected"] = json!(true); }
                    if let Some(count) = image_count { item["imageCount"] = json!(count); }
                    if !images.is_empty() { item["images"] = Value::Array(images); }
                    if let Some(source) = source { item["source"] = json!(source); }
                    if let Some(at) = existing { state.items[at] = item.clone(); }
                    else { state.items.push(item.clone()); }
                    let notice = item["id"].as_str().and_then(|id| self.note_recall_into(&mut state, id, &text, item["at"].as_i64()));
                    (item, finished, existing.is_some(), notice)
                };
                if let Some(finished) = finished {
                    self.publish(json!({ "type": "item", "item": finished }));
                }
                let arrived = !tied;
                let text = item["text"].as_str().unwrap_or_default().to_string();
                self.publish(json!({ "type": "item", "item": item }));
                if let Some(row) = notice { self.publish(json!({ "type": "item", "item": row })); }
                // A steered, queued or replacing prompt becomes a turn only now: its snapshot belongs to it.
                if arrived { self.tie_checkpoint(&text, text.trim_start().starts_with('/')); }
            }
            HarnessEvent::Limits(account) => {
                if let Some(hook) = self.registry.as_ref().and_then(std::sync::Weak::upgrade).and_then(|registry| registry.limits_hook.get().cloned()) {
                    hook(&self.harness_id, account.clone());
                }
                let limited = account["limited"] == true;
                self.set_limited(account["id"].as_str().filter(|_| limited).map(str::to_string).into_iter().collect());
                if !limited { self.settle_chain(); }
            }
            HarnessEvent::AssistantStart { model } => {
                // A reply's bubble is created by its first token, not by its start: a run
                // that says nothing must not leave an empty one behind (chat.ts's
                // `ensureAssistant`).
                if let Ok(mut state) = self.state.lock() {
                    state.current_model = model;
                    state.step_started_at = Some(now_ms());
                    state.first_token_at = None;
                }
            }
            HarnessEvent::AssistantDelta { field, delta } => {
                // After a stop the harness's in-flight chunks are not a new reply: without this
                // the first late delta opened a second, still-streaming bubble beside the stopped one.
                if self.status() == Status::Idle {
                    return;
                }
                let Some(at) = self.ensure_assistant(&chat_id) else {
                    return;
                };
                if let Ok(mut state) = self.state.lock()
                    && state.first_token_at.is_none()
                {
                    state.first_token_at = Some(now_ms());
                }
                self.stream_text(|items| items.get_mut(at), field.as_str(), &delta);
            }
            HarnessEvent::AssistantEnd {
                text,
                thinking,
                error,
                usage,
            } => {
                // A reply that streamed nothing and then said nothing (a quiet run) leaves
                // no bubble; one that streamed only thinking keeps what it streamed, because
                // the closing frame's own text may be empty.
                // Nor does a stopped run's last word that comes once the chat called the run over.
                let (open, late) = self.state.lock().map(|state| (state.stream_item, state.stopped && state.status == Status::Idle)).unwrap_or_default();
                // Measured by this server, over the step it just watched: the panel's three figures.
                let ended = now_ms();
                let timing = {
                    let state = self.state.lock().ok();
                    let start = state.as_ref().and_then(|s| s.step_started_at);
                    let first = state.as_ref().and_then(|s| s.first_token_at);
                    let llm = start.map(|s| ended - s);
                    let ttft = match (start, first) {
                        (Some(s), Some(f)) => Some(f - s),
                        _ => None,
                    };
                    let tps = match (first, usage.as_ref()) {
                        (Some(f), Some(u)) if ended > f && u.output > 0 => {
                            Some(((u.output as f64) * 1000.0 / (ended - f) as f64).round() as i64)
                        }
                        _ => None,
                    };
                    (llm, ttft, tps)
                };
                // The harness's own reading of the session wins, with this step's measured time on it, as the reference
                // composes `getUsage`; a harness that states none keeps the running sum of this chat's frames.
                let prior = self.state.lock().ok().and_then(|s| s.usage.clone());
                let merged = match self.live().and_then(|live| live.usage()) {
                    Some(mut session) => {
                        for (key, value) in [("llmMs", timing.0), ("ttftMs", timing.1), ("tokensPerSecond", timing.2)] {
                            if let Some(value) = value { session[key] = json!(value); }
                        }
                        Some(session)
                    }
                    None => usage.map(|usage| accumulate_usage(prior.as_ref(), usage, timing.0, timing.1, timing.2)),
                };
                let at = match open {
                    Some(at) => at,
                    None if late || (text.is_empty() && thinking.is_empty() && error.is_none()) => {
                        // A step whose words its own tool call closed was timed all the same.
                        if let Some(value) = merged {
                            if let Ok(mut state) = self.state.lock() {
                                state.usage = Some(value.clone());
                                state.current_model = None;
                                state.step_started_at = None;
                                state.first_token_at = None;
                            }
                            self.publish(json!({ "type": "usage", "usage": value }));
                        }
                        return;
                    }
                    None => match self.ensure_assistant(&chat_id) {
                        Some(at) => at,
                        None => return,
                    },
                };
                if let Ok(mut state) = self.state.lock()
                    && (text.starts_with("QUIET") || (text.is_empty() && thinking.is_empty() && error.is_none()))
                {
                    state.quiet = true;
                }
                let Some(item) = self.edit_item(at, |item| {
                    // A turn ending carries no new message when all text streamed first.
                    if !text.is_empty() || item["text"].as_str().unwrap_or("").is_empty() { item["text"] = json!(text); }
                    if !thinking.is_empty() || item["thinking"].as_str().unwrap_or("").is_empty() { item["thinking"] = json!(thinking); }
                    item["streaming"] = json!(false);
                    item["endedAt"] = json!(ended);
                    if let Some(error) = &error {
                        item["error"] = json!(error);
                    }
                }) else {
                    return;
                };
                if let Ok(mut state) = self.state.lock() {
                    state.stream_item = None;
                    state.current_model = None;
                    state.step_started_at = None;
                    state.first_token_at = None;
                    if let Some(merged) = &merged {
                        state.usage = Some(merged.clone());
                    }
                }
                self.publish(json!({ "type": "item", "item": item }));
                if let Some(merged) = &merged {
                    self.publish(json!({ "type": "usage", "usage": merged.clone() }));
                }
            }
            HarnessEvent::Config { config } => {
                let mut current = self.config_json();
                let model = current.get("model").cloned();
                // Config is a whole object, but adapters may report an update at a
                // time. Merge onto the latest view instead of dropping required
                // fields such as config.models and agents when a role changes.
                if let (Some(current), Some(update)) = (current.as_object_mut(),config.as_object()) {
                    for (name,value) in update { current.insert(name.clone(),value.clone()); }
                }
                if let Ok(mut state) = self.state.lock() {
                    if let Some(model) = current.get("model").and_then(Value::as_str) {
                        state.current_model = Some(model.to_string());
                        state.picked_model = Some(model.to_string());
                    }
                    if let Some(level) = current.get("thinkingLevel").and_then(Value::as_str) {
                        state.thinking_level = level.to_string();
                    }
                }
                if let Some(mode) = config.get("permissionMode").and_then(Value::as_str)
                    && self.kept_mode().is_some_and(|kept| kept != mode)
                {
                    self.keep_mode(mode);
                }
                // Another model is another window (a switch the harness made itself, or a pick it confirmed late).
                let switched = current.get("model").cloned() != model;
                self.publish(json!({ "type": "config", "config": current }));
                if switched { self.refresh_context(ContextAt::Changed); }
            }
            HarnessEvent::PromptSuggestion { text } => {
                // Kept only where it can be used: the chat is still resting and nothing else is due to run.
                if !self.suggests() { return; }
                let Some(text) = crate::suggestion::offerable(&text) else { return };
                let offered = self.state.lock().is_ok_and(|mut state| {
                    let free = state.status == Status::Idle && state.pending.is_empty() && state.chain.is_empty();
                    if free { state.suggestion = Some(text.clone()); }
                    free
                });
                if offered { self.publish(json!({ "type": "suggestion", "text": text })); }
            }
            HarnessEvent::ExtensionStatus { key, text } => {
                if let Ok(mut state) = self.state.lock() {
                    match &text {
                        Some(line) if !line.trim().is_empty() => {
                            state.extension_status.insert(key.clone(), line.clone());
                        }
                        _ => {
                            state.extension_status.remove(&key);
                        }
                    }
                }
                self.publish(json!({
                    "type": "extension_status",
                    "key": key,
                    "text": text,
                }));
            }
            HarnessEvent::Queue { steering, follow_up } => {
                if let Ok(mut state) = self.state.lock() {
                    state.links.sync(&steering, &follow_up);
                    state.queue = (steering, follow_up);
                }
                self.publish_queue();
            }
            HarnessEvent::ToolStart {
                tool_call_id,
                name,
                args,
            } => {
                // A call shown while its arguments were being written is said again as they arrive: the same row, not a
                // new stretch.
                let shown = self.with_items(|items| items.iter().rposition(|item| item["kind"] == "tool" && item["id"] == tool_call_id && item["status"] == "running"));
                // A tool starts a new process segment: later reasoning must not join the previous tool's assistant row.
                if shown.is_none() && let Some(at) = self.state.lock().ok().and_then(|state| state.stream_item) {
                    if let Some(item) = self.edit_item(at, |item| { item["streaming"] = json!(false); item["endedAt"] = json!(now_ms()); }) { self.publish(json!({ "type": "item", "item": item })); }
                }
                // `ensureAssistant` retains this model across the new segment until a switch says otherwise.
                if shown.is_none() && let Ok(mut state) = self.state.lock() { state.stream_item = None; }
                let category = tool_category(&name);
                let summary = tool_summary(&args, &name);
                let declared_kind = self.live().and_then(|live| live.tool_kind(&tool_call_id));
                let mut item = json!({
                    "kind": "tool",
                    "id": tool_call_id,
                    "name": name,
                    "args": crate::history::stringify_args(&args, category == "edit", matches!(name.as_str(), "codemode" | "eval")),
                    "status": "running",
                    "output": "",
                    "truncated": false,
                    "category": category,
                    "summary": summary,
                    "paths": tool_paths(&args),
                    "at": now_ms(),
                });
                // ACP states its coarse kind alongside the call: honor it rather than sniffing its name.
                if let Some(kind) = declared_kind { item["category"] = json!(kind); item["toolKind"] = json!(kind); }
                let mut item = item;
                // What the call says it will change is shown while it runs, as the reference does; the result's own diff
                // replaces it. A write to a tool device (`write xd://render_html`) changes no file.
                if is_edit(&item) && let Some(diff) = crate::tool_diff::args_diff(&args) { set_diff(&mut item, &diff); }
                // The arguments already name the agents a delegation starts and the plan handed over.
                if (category == "agent" || crate::subagents::is_agent_tool(&name)) && let Some(runs) = crate::subagents::runs_from_args(&args) { item["subagents"] = runs; }
                if let Some(plan) = crate::tool_kind::plan_from_args(&name,Some(&args)) { item["plan"] = json!(plan); }
                // An omp cell states its title and its language before it runs.
                if name == "eval" { item["script"] = crate::codemode::omp_start(&args); }
                if self.live().is_some_and(|live| live.raw_tool_names()) {
                    if name.eq_ignore_ascii_case("codemode") && let Some(code) = args.get("code").and_then(Value::as_str) { item["args"] = json!(code); item["script"] = json!({"calls":[]}); }
                    if name == "exec" && let Some(source) = args.as_str().map(str::to_string).or_else(|| crate::codex_exec::source(&args)) {
                        let parsed = crate::codex_exec::shape(&source, &Value::Null);
                        item["args"] = json!(crate::chats::bound_text(source.as_str(), 4000).0);
                        item["script"] = parsed.script;
                        item["summary"] = json!(item["script"]["calls"][0]["summary"].as_str().unwrap_or("Run a script"));
                        item["paths"] = item["script"]["calls"][0].get("paths").cloned().unwrap_or_else(|| json!([]));
                        item["toolKind"] = json!("script");
                    }
                }
                // The row family from what the call already says; its result settles it again.
                if declared_kind.is_none() && item.get("toolKind").is_none() { item["toolKind"] = json!(crate::tool_kind::tool_kind_of(&item, None)); }
                if let Ok(mut state) = self.state.lock() { state.tool_args.insert(tool_call_id, Arc::new(args)); }
                match shown {
                    Some(at) => { self.edit_item(at, |row| *row = item.clone()); }
                    None => { self.push_item(item.clone()); }
                }
                self.publish(json!({ "type": "item", "item": item }));
            }
            HarnessEvent::ToolOutput { tool_call_id, output, details } => {
                let args = self.open_args(&tool_call_id);
                let (text, truncated) = bound_text(output.as_str(), MAX_TOOL_OUTPUT_CHARS);
                // Output that only grew travels as what was added, not as the whole row again.
                let grown = (!truncated && details.is_none()).then(|| self.with_items(|items| {
                    let item = items.iter().rev().find(|item| item["kind"] == "tool" && item["id"] == tool_call_id)?;
                    text.strip_prefix(item["output"].as_str().unwrap_or("")).map(str::to_string)
                })).flatten();
                if let Some(added) = grown {
                    if !added.is_empty() { self.stream_text(|items| tool_of(items, &tool_call_id), "output", &added); }
                    return;
                }
                let updated = self.update_tool(&tool_call_id, |item| {
                    // A script's update is its record of calls so far: the output it has stays.
                    if !(text.is_empty() && details.is_some()) {
                        item["output"] = json!(text);
                        item["truncated"] = json!(truncated);
                    }
                    if let Some(details) = details.as_ref() { Self::fold_details(item, args.as_deref(), details, &output); }
                });
                if let Some(item) = updated { self.publish(json!({ "type": "item", "item": item })); }
            }
            HarnessEvent::ToolUpdate {
                tool_call_id,
                output,
                details,
            } => {
                // A details update changes the item's own subagent rows; an output delta cannot
                // carry them, so the whole row is published. Text-only updates stay deltas.
                let Some(details) = details else {
                    self.stream_text(|items| tool_of(items, &tool_call_id), "output", &output);
                    return;
                };
                let args = self.open_args(&tool_call_id);
                let updated = self.update_tool(&tool_call_id, |item| {
                    Self::append_text(item, "output", &output);
                    Self::fold_details(item, args.as_deref(), &details, &output);
                });
                if let Some(item) = updated {
                    self.publish(json!({ "type": "item", "item": item }));
                }
            }
            HarnessEvent::ToolEnd {
                tool_call_id,
                output,
                is_error,
                details,
            } => {
                // A call may have rewritten the harness's todo list, and the page listens for it:
                // `chat-state.ts` applies a `todos` frame and nothing else. Published before the
                // call's own row so a settled chat's last frame already carries the list.
                // Pi and omp answer with a round trip to the child, so they are asked only about a call that
                // could have changed the list (a run's end asks again).
                let name = self.state.lock().ok().and_then(|state| state.items.iter().rev().find(|item| item["id"] == tool_call_id.as_str()).and_then(|item| item["name"].as_str().map(str::to_lowercase))).unwrap_or_default();
                if !matches!(self.harness_id.as_str(), "pi" | "omp" | "awui") || name.contains("todo") || matches!(name.as_str(), "codemode" | "eval") || details.as_ref().is_some_and(|details| details.get("todos").is_some() || details.get("tasks").is_some()) {
                    self.publish(json!({ "type": "todos", "todos": self.live_todos() }));
                }
                let open_args = self.state.lock().ok().and_then(|mut state| state.tool_args.remove(&tool_call_id));
                let (text, truncated) = bound_text(output.as_str(), MAX_TOOL_OUTPUT_CHARS);
                let item = self.update_tool(&tool_call_id, |item| {
                    item["output"] = json!(text);
                    item["truncated"] = json!(truncated);
                    item["status"] = json!(if is_error { "error" } else { "done" });
                    item["endedAt"] = json!(now_ms());
                    // The call's own structured result says what jobs it started or looked
                    // at; they ride on the item, which is where the panel reads them.
                    let name = item.get("name").and_then(|v| v.as_str()).unwrap_or("").to_string();
                    let parsed_args = if open_args.is_none() { row_args(item) } else { Value::Null };
                    let args = open_args.as_deref().unwrap_or(&parsed_args);
                    if let Some(row) = item.as_object_mut() { row.shift_remove("unfinished"); }
                    // omp's eval spawns agents from inside code: its name is not a delegation
                    // tool, but a call already carrying runs takes its own results too.
                    let facts = details.as_ref().unwrap_or(&Value::Null);
                    if carries_runs(item) || crate::subagents::has_agent_cells(facts) {
                        Self::fold_runs(item, Some(args), facts);
                        Self::settle_item_runs(item, &output, is_error);
                    }
                    Self::fold_jobs(item, args, facts, &output);
                    let category = item
                        .get("category")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    // A shell call's exit rides on the item when the harness reported one, and only
                    // a command's: an edit's details may carry an unrelated number.
                    if category == "command"
                        && let Some(code) = details
                            .as_ref()
                            .and_then(|details| details.get("exit"))
                            .and_then(Value::as_i64)
                    {
                        item["exitCode"] = json!(code);
                    }
                    // The harness's own diff beats the arguments' one; with neither, its output's own count. A call
                    // that is not an edit by name can still report one, in its structured side only.
                    let edits = is_edit(item);
                    let reported = (name == "insert").then(|| crate::tool_diff::insert_diff(facts)).flatten()
                        .or_else(|| crate::tool_diff::details_diff(facts))
                        .or_else(|| crate::tool_diff::result_diff(facts, if edits { &output } else { "" }))
                        .or_else(|| if edits && item.get("diff").is_none() { crate::tool_diff::args_diff(args) } else { None });
                    if let Some(diff) = reported {
                        set_diff(item, &diff);
                    } else if edits && item.get("diff").is_none() && let Some((added, removed)) = crate::history::output_diff_stat(&text) {
                        item["diffStat"] = json!({ "added": added, "removed": removed });
                    }
                    // A failed edit keeps the diff it tried, but changed nothing to count.
                    if is_error && let Some(row) = item.as_object_mut() { row.shift_remove("diffStat"); }
                    // The result can name the files it changed when the call's arguments did not (a script's calls).
                    let changed = crate::history::changed_paths(facts);
                    if !changed.is_empty() {
                        let mut paths: Vec<String> = item.get("paths").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect();
                        for path in changed { if !paths.contains(&path) { paths.push(path); } }
                        item["paths"] = json!(paths);
                    }
                    // A plan handed over for review is shown as a card, not as a tool row
                    // with JSON arguments: its Markdown lives apart from the 4 KB cut.
                    // Never trust tool output alone to name a page: render_token checks the tool and shape.
                    if let Some(render)=crate::render_token::html_render_from_details(&name,args,&json!({"htmlRender":details.as_ref().and_then(|details|details.get("htmlRender").cloned()).unwrap_or(Value::Null)})) {
                        item["htmlRender"]=render;
                    }
                    if let Some(plan) = crate::tool_kind::plan_from_args(&name, Some(args))
                        .or_else(|| crate::tool_kind::plan_from_details(details.as_ref()))
                    {
                        item["plan"] = json!(plan);
                    }
                    // A render call's result carries its page; the row shows it, and only a render
                    // call's details are read, so a tool's imitating text cannot publish a card.
                    if let Some(page) = crate::render_token::html_render_from_details(&name, args, details.as_ref().unwrap_or(&Value::Null)) {
                        item["htmlRender"] = page;
                    }
                    // A codemode call is the script it ran: the harness's record of the calls made
                    // from inside it, worded here so every client draws one row and not ten.
                    if name == "exec" && let Some(source) = args.as_str().map(str::to_string).or_else(|| item.get("args").and_then(Value::as_str).map(str::to_string).or_else(|| crate::codex_exec::source(args))) {
                        let parsed = crate::codex_exec::shape(&source, details.as_ref().unwrap_or(&Value::Null));
                        item["output"] = json!(parsed.output);
                        item["status"] = json!(if is_error || parsed.exit_code.is_some_and(|code| code != 0) { "error" } else { "done" });
                        if let Some(code) = parsed.exit_code { item["exitCode"] = json!(code); }
                        } else if matches!(name.as_str(),"codemode"|"eval") {
                        // Pi's report header ("Script completed", a wall time, "Output:") is the
                        // server's to take off: what is left is the log, a failure, and the values.
                        // An omp cell has no such header, and may well print that word itself.
                        if name == "codemode" && let Some(text) = item.get("output").and_then(Value::as_str)
                            && let Some((_, body)) = text.split_once("Output:\n")
                        {
                            item["output"] = json!(body);
                        }
                        Self::fold_script(item,details.as_ref(),true);
                    }
                    // The row family is decided once, on settle, so no client re-derives it. The
                    // output's own kind is read here: a command that ran a test runner is a
                    // test run, and the page prefers this field over reading the facts itself.
                    let parsed = crate::output_facts::parsed_kind(
                        item.get("output").and_then(|v| v.as_str()).unwrap_or(""),
                        item.get("category").and_then(|v| v.as_str()).unwrap_or(""),
                    );
                    item["toolKind"] = json!(crate::tool_kind::tool_kind_of(item, parsed));
                });
                if let Some(item) = item {
                    self.publish(json!({ "type": "item", "item": item }));
                    // A wait that saw a job end tells the call that started it too, and a wait or a read of a
                    // background process reports on runs another call launched.
                    let ended: Vec<_> = item.get("jobs").and_then(Value::as_array).into_iter().flatten()
                        .filter(|job| job.get("status").and_then(Value::as_str) != Some("running")).map(crate::jobs::job_from_json).collect();
                    self.apply_reports(&ended, &details.as_ref().map(crate::subagents::detail_reports).unwrap_or_default());
                    self.follow_jobs(std::slice::from_ref(&item));
                    self.tool_settled(item);
                }
            }
            HarnessEvent::Request(request) => {
                let request_json = serde_json::to_value(&request).unwrap_or(serde_json::Value::Null);
                let at = {
                    let Ok(mut state) = self.state.lock() else {
                        return;
                    };
                    state.next_item += 1;
                    // The snapshot's `pending` is what a client answers against; the item is what the
                    // transcript keeps, question and outcome together. Both arrive under one lock: an
                    // answer that found the request waiting but no row yet would leave the card unanswered.
                    let id = item_id(&chat_id, state.next_item);
                    state.pending.push(request_json.clone());
                    state.items.push(json!({
                        "kind": "request",
                        "id": id,
                        "request": request_json,
                        "at": now_ms(),
                    }));
                    state.items.len() - 1
                };
                // The page keeps its pending stack from this frame, and the transcript keeps the
                // item: `chat-state.ts` answers `request` and nothing else.
                self.publish(json!({ "type": "request", "request": request_json }));
                // Read back as it is now: an answer may already be on it.
                if let Some(item) = self.edit_item(at, |_| {}) { self.publish(json!({ "type": "item", "item": item })); }
                self.publish(json!({ "type": "status", "status": self.status().as_str(), "pending": self.pending_requests() }));
            }
            HarnessEvent::ExtensionMessage { level, title, text, detail, markdown } => {
                let id = {
                    let Ok(mut state) = self.state.lock() else {
                        return;
                    };
                    state.next_item += 1;
                    item_id(&chat_id, state.next_item)
                };
                // A labelled row whose full text sits behind the disclosure, as the protocol's
                // `NoticeItem` says with `title` and `detail`.
                let mut item = json!({
                    "kind": "notice",
                    "id": id,
                    "level": level.as_str(),
                    "text": text,
                    "title": title,
                    "detail": detail,
                    "at": now_ms(),
                });
                if markdown {
                    item["detailFormat"] = json!("markdown");
                }
                self.push_item(item.clone());
                self.publish(json!({ "type": "item", "item": item }));
            }
            HarnessEvent::JobReports { jobs } => self.apply_reports(&jobs.iter().map(crate::jobs::job_from_json).collect::<Vec<_>>(), &[]),
            HarnessEvent::SubagentReports { reports } => self.apply_reports(&[], &reports),
            HarnessEvent::ContextChanged => self.refresh_context(ContextAt::Changed),
            HarnessEvent::TodosChanged => self.publish(json!({ "type": "todos", "todos": self.live_todos() })),
            HarnessEvent::ToolImages { tool_call_id, images } => {
                // The bytes stay here: the row keeps ids, and the browser fetches them.
                let refs: Vec<Value> = images
                    .iter()
                    .filter_map(|image| {
                        awui_core::image_store::remember_image(&image.mime_type, &image.data)
                    })
                    .collect();
                if refs.is_empty() {
                    return;
                }
                if let Some(item) = self.update_tool(&tool_call_id, |item| {
                    item["images"] = Value::Array(refs.clone());
                }) {
                    self.publish(json!({ "type": "item", "item": item }));
                }
            }
            HarnessEvent::Fatal { message } => {
                self.forget_unopened();
                // One that fails holds the chain until the person says to go on; a chat that never opened ran nothing.
                if self.status() != Status::Starting { self.pause_chain("The run failed"); }
                if let Ok(mut state) = self.state.lock() {
                    if state.status != Status::Disposed {
                        state.status = Status::Error;
                        state.run_started_at = None;
                    }
                }
                self.close_open_rows();
                // Nothing is left to take an answer: a card still asking would be a dead end.
                self.cancel_requests();
                self.apply(HarnessEvent::Notice { level:NoticeLevel::Error,text:message });
                self.clear_suggestion();
                self.publish(json!({"type":"status","status":"error","runStartedAt":null}));
            }
            HarnessEvent::RequestCancelled { request_id, outcome } => {
                if let Ok(mut state) = self.state.lock() {
                    let waiting = state.pending.len();
                    state.pending.retain(|request| request.get("id").and_then(Value::as_str) != Some(request_id.as_str()));
                    // Already answered here: this is the harness acknowledging that answer, which stays (the reference's `resolveRequest`).
                    if state.pending.len() == waiting { return; }
                    for item in &mut state.items {
                        if item.get("kind").and_then(Value::as_str) == Some("request") && item.get("request").and_then(|request| request.get("id")).and_then(Value::as_str) == Some(request_id.as_str()) {
                            item["outcome"] = json!(outcome);
                        }
                    }
                }
                self.publish_snapshot();
            }
            event @ (HarnessEvent::Notice { .. } | HarnessEvent::AmbientNotice { .. }) => {
                let (level, text, ambient) = match event {
                    HarnessEvent::Notice { level, text } => (level, text, false),
                    HarnessEvent::AmbientNotice { level, text } => (level, text, true),
                    _ => unreachable!(),
                };
                let (id, between) = {
                    let Ok(mut state) = self.state.lock() else {
                        return;
                    };
                    // The error notice that follows a rejection rewords the row the rejection wrote.
                    if !ambient
                        && let Some((row_id, message)) = state.rejection_notice.take()
                        && level == NoticeLevel::Error
                        && text.contains(message.as_str())
                        && let Some(row) = state.items.iter_mut().rev().find(|item| item.get("id").and_then(Value::as_str) == Some(row_id.as_str()))
                    {
                        row["text"] = json!(text);
                        let row = row.clone();
                        drop(state);
                        self.publish(json!({ "type": "item", "item": row }));
                        return;
                    }
                    state.next_item += 1;
                    // A notice that arrives while nothing runs belongs to no turn.
                    let between = ambient || !state.status.is_busy();
                    (item_id(&chat_id, state.next_item), between)
                };
                let mut item = json!({ "kind": "notice", "id": id, "level": level.as_str(), "text": text, "at": now_ms() });
                if between { item["ambient"] = json!(true); }
                self.push_item(item.clone());
                self.publish(json!({ "type": "item", "item": item }));
            }
            HarnessEvent::TaskNotice { text, wakes } => {
                let id = {
                    let Ok(mut state) = self.state.lock() else { return };
                    state.next_item += 1;
                    item_id(&chat_id, state.next_item)
                };
                let mut item = json!({ "kind": "notice", "id": id, "title": "Background task", "level": "info", "text": text, "at": now_ms() });
                if wakes { item["wakes"] = json!(true); }
                self.push_item(item.clone());
                self.publish(json!({ "type": "item", "item": item }));
            }
            HarnessEvent::History { items } => self.load_replay(items),
            HarnessEvent::Title { title } => {
                let visible = awui_core::envelope::title_without_memory(&awui_core::envelope::visible_of_envelope(&title));
                if visible.contains(awui_core::envelope::ENVELOPE_BEGIN) { return; }
                if let Ok(mut state) = self.state.lock() {
                    state.title = visible.clone();
                }
                let session_id = self.session_id();
                self.publish(json!({ "type": "title", "title": visible, "sessionId": session_id }));
                self.changed();
            }
            HarnessEvent::Session { native_id } => {
                let session_id = format!("{}:{native_id}", self.harness_id);
                if !self.claim_session(&native_id, &session_id) { return; }
                if let Some(checkpoints) = &self.checkpoints {
                    checkpoints.set_native_id(&native_id);
                }
                self.store_mode();
                self.publish(json!({ "type": "title", "title": self.title(), "sessionId": session_id }));
                self.changed();
            }
            HarnessEvent::Rejected { message } => {
                // The harness refused the prompt before running it: take back the row `send_as`
                // recorded (the reference never adds it), then say why as a notice.
                if let Ok(mut state) = self.state.lock() {
                    state.expected_echo = None;
                    // The just-sent prompt is the last row: the harness refused it before running.
                    if state
                        .items
                        .last()
                        .is_some_and(|item| item.get("kind").and_then(Value::as_str) == Some("user"))
                    {
                        state.items.pop();
                    }
                    // The reason is written in the same step that makes the chat idle: a reader that
                    // waits for idle (the headless CLI) must never see a quiet idle chat in between and
                    // call the refused prompt a success. The adapter's own notice follows and rewords it.
                    state.next_item += 1;
                    let id = item_id(&chat_id, state.next_item);
                    state.items.push(json!({ "kind": "notice", "id": id.clone(), "level": NoticeLevel::Error.as_str(), "text": message, "at": now_ms() }));
                    state.rejection_notice = Some((id, message.clone()));
                    if !matches!(state.status, Status::Disposed | Status::Error) {
                        state.status = Status::Idle;
                        state.run_started_at = None;
                        state.rejected = true;
                    }
                    if let Some(step) = state.chain_sent.take() {
                        state.chain.insert(0, step);
                        state.chain_paused = Some(format!("Could not send the next message: {message}"));
                    }
                }
                self.publish_snapshot();
                self.publish(json!({ "type": "status", "status": "idle", "runStartedAt": Value::Null }));
            }
            HarnessEvent::Delegate { .. } => {}
            HarnessEvent::Compacting { active } => {
                let mut restored = None;
                // A stop that caught a compaction between runs ends with it: no run is left to settle. One inside a
                // run waits for the run.
                let stopping = self.state.lock().ok().and_then(|state| state.stopping.as_ref().filter(|_| state.status == Status::Stopping).map(|stop| stop.ran));
                if let Some(ran) = stopping {
                    if !active && !ran { self.apply_event(HarnessEvent::Settled); }
                    return;
                }
                if let Ok(mut state) = self.state.lock() {
                    if active {
                        if state.status != Status::Compacting {
                            state.ran_before_compact = state.status == Status::Running;
                        }
                        if state.status != Status::Disposed { state.status = Status::Compacting; }
                    } else if state.status == Status::Compacting {
                        state.status = if state.ran_before_compact { Status::Running } else { Status::Idle };
                        state.ran_before_compact = false;
                        // The summary may have dropped the notes: the next prompt brings them again.
                        state.recalled_in = None;
                        restored = Some(state.status);
                    }
                }
                self.clear_suggestion();
                self.publish(json!({ "type": "status", "status": self.status().as_str(), "runStartedAt": self.state.lock().ok().and_then(|s| s.run_started_at) }));
                if restored.is_some() {
                    self.refresh_context(ContextAt::Settled);
                }
            }
            HarnessEvent::Busy => {
                if let Ok(mut state) = self.state.lock()
                    && matches!(state.status, Status::Starting | Status::Idle)
                {
                    state.status = Status::Running;
                    state.run_started_at = Some(now_ms());
                    let at = state.run_started_at;
                    drop(state);
                    self.clear_suggestion();
                    self.publish(json!({"type":"status","status":"running","runStartedAt":at}));
                }
            }
            HarnessEvent::Ready => {
                if let Ok(mut state) = self.state.lock() { state.reopening = false; }
                if self.status() == Status::Starting { return self.apply_event(HarnessEvent::Settled); }
                self.refresh_context(ContextAt::Settled);
                self.refresh_usage();
            }
            HarnessEvent::Settled => {
                self.forget_unopened();
                let mut cut = None;
                if let Ok(mut state) = self.state.lock()
                    && !matches!(state.status, Status::Disposed | Status::Error)
                {
                    // The reply a stop cut ends as stopped, whether or not its harness said so: the page marks that turn.
                    if state.status == Status::Stopping
                        && let Some(at) = state.stopping.take().and_then(|stop| stop.reply).or(state.stream_item)
                        && let Some(item) = state.items.get_mut(at)
                        && item["kind"] == "assistant" && item["error"].is_null()
                    {
                        if item["streaming"] == true { item["endedAt"] = json!(now_ms()); }
                        item["streaming"] = json!(false);
                        item["error"] = json!("Stopped");
                        cut = Some(item.clone());
                    }
                    state.status = Status::Idle;
                    state.run_started_at = None;
                    state.ran_before_compact = false;
                    state.stream_item = None;
                    // A prompt stopped before the harness took it is still echoed a moment later: while its
                    // row is the last one, that echo belongs to it. Pi's echoes match any text, so not there.
                    let unanswered = !matches!(self.harness_id.as_str(), "pi" | "omp" | "awui")
                        && state.expected_echo.as_ref().is_some_and(|(id, _)| state.items.last().is_some_and(|item| item["id"] == *id));
                    if !unanswered { state.expected_echo = None; }
                    state.steer_images.retain(|entry| entry.queued);
                }
                if let Some(item) = cut { self.publish(json!({ "type": "item", "item": item })); }
                self.close_open_rows();
                self.refresh_context(ContextAt::Settled);
                self.refresh_usage();
                // A run that ended takes the next queued prompt: a person who steered or queued a
                // follow-up expects it spoken, not left in a list nobody empties.
                self.drain_queue();
                self.publish(json!({ "type": "status", "status": self.status().as_str(), "runStartedAt": null }));
                // A harness's list is a reading taken when the run ends (the reference refreshes
                // todos on agent_settled), so this frame follows the idle one: a settled chat
                // draws its todos folded instead of closing a group it opened while running.
                self.publish(json!({ "type": "todos", "todos": self.live_todos() }));
                // A refused prompt was no run: what is queued behind it waits for one.
                let ran = self.state.lock().is_ok_and(|mut state| { state.chain_sent = None; !state.rejected });
                if ran { self.settle_chain(); }
            }
        }
    }

    /// Pi's `parentToolCallId` events have the same result fields as its persisted
    /// script record. Normalize all shapes through the one pure codemode merger.
    fn fold_script(item: &mut Value, details: Option<&Value>, settle: bool) {
        let name = item.get("name").and_then(Value::as_str).unwrap_or("");
        if matches!(name.to_ascii_lowercase().as_str(),"codemode"|"eval") || name == "exec" {
            let previous = item.get("script").cloned().unwrap_or_else(||json!({"calls":[]}));
            // omp's eval records its steps and calls in shapes of its own, beside whatever else its result says.
            let changes = details.filter(|details| name.eq_ignore_ascii_case("eval") || details.get("changes").is_some()).map(|details| {
                let mut record = crate::codemode::omp_script(Some(details));
                if let Some(nested) = details.get("nestedCalls") { record["nestedCalls"] = nested.clone(); }
                record
            });
            item["script"] = crate::codemode::merge(&previous,changes.as_ref().or(details));
            if settle && let Some(script) = item.get_mut("script") { crate::codemode::settle(script); }
            let reports = crate::codemode::jobs(item.get("script").unwrap_or(&Value::Null));
            let prior = item.get("jobs").and_then(Value::as_array).map(|jobs| jobs.iter().map(crate::jobs::BackgroundJob::from_json).collect::<Vec<_>>()).unwrap_or_default();
            let jobs = crate::jobs::merge_call_jobs(Some(&prior),&reports);
            if !jobs.is_empty() { item["jobs"] = json!(jobs.iter().map(crate::jobs::BackgroundJob::to_json).collect::<Vec<_>>()); }
            let todos = crate::codemode::todos(item.get("script").unwrap_or(&Value::Null));
            if !todos.is_empty() { item["todos"] = json!(todos); }
            item["toolKind"] = json!("script");
            // A page an inner call published is the script's to show: the inner call has no row of its own.
            if let Some(page) = details.and_then(crate::render_token::nested_page) { item["htmlRender"] = page; }
        } else if let Some(script) = details.filter(|details| details.get("nestedCalls").is_some()) {
            item["script"] = crate::codemode::merge(item.get("script").unwrap_or(&Value::Null),Some(script));
        }
    }

    /// A run that is over leaves nothing spinning: the reply ends where it stands, a call whose result never came
    /// reads as cut off, and an agent task it held can never report again. A shell job is not touched: a
    /// backgrounded command can still be alive past the settle.
    fn close_open_rows(&self) {
        let mut closed = Vec::new();
        if let Ok(mut state) = self.state.lock() {
            state.stream_item = None;
            state.tool_args.clear();
            let now = now_ms();
            for item in state.items.iter_mut() {
                let running = item.get("status").and_then(Value::as_str) == Some("running");
                match item.get("kind").and_then(Value::as_str) {
                    Some("assistant") if item.get("streaming").and_then(Value::as_bool) == Some(true) => {
                        item["streaming"] = json!(false);
                        item["endedAt"] = json!(now);
                    }
                    Some("tool") => {
                        let mut orphaned = false;
                        for job in item.get_mut("jobs").and_then(Value::as_array_mut).into_iter().flatten().filter(|job| job["kind"] == "task" && job["status"] == "running") {
                            job["status"] = json!("stopped");
                            job["endedAt"] = json!(now);
                            orphaned = true;
                        }
                        if !running && !orphaned { continue; }
                        crate::subagents::settle_row_runs(item, running);
                        if running {
                            item["status"] = json!("done");
                            item["unfinished"] = json!(true);
                            item["endedAt"] = json!(now);
                            if item.get("output").and_then(Value::as_str).unwrap_or("").is_empty() { item["output"] = json!(crate::history::NO_RESULT); }
                            if let Some(script) = item.get_mut("script").filter(|script| !script.is_null()) { crate::codemode::settle(script); }
                        }
                    }
                    _ => continue,
                }
                closed.push(item.clone());
            }
        }
        for item in closed { self.publish(json!({ "type": "item", "item": item })); }
    }

    fn cancel_requests(&self) {
        for request in self.pending_requests() {
            if let Some(request_id) = request.get("id").and_then(Value::as_str) { self.apply(HarnessEvent::RequestCancelled { request_id: request_id.to_string(), outcome: "Cancelled".into() }); }
        }
    }

    /// What a running call reports beside its output: its runs, its jobs, a script's calls.
    fn fold_details(item: &mut Value, args: Option<&Value>, details: &Value, output: &str) {
        if carries_runs(item) || crate::subagents::has_agent_cells(details) { Self::fold_runs(item, args, details); }
        let parsed = if args.is_none() { row_args(item) } else { Value::Null };
        Self::fold_jobs(item, args.unwrap_or(&parsed), details, output);
        Self::fold_script(item, Some(details), false);
    }

    fn open_args(&self, tool_call_id: &str) -> Option<Arc<Value>> { self.state.lock().ok()?.tool_args.get(tool_call_id).cloned() }

    /// Take up the running jobs these rows started that write a file of their own.
    fn follow_jobs(&self, items: &[Value]) {
        let found: Vec<_> = items.iter().filter(|item| item["kind"] == "tool").flat_map(|item| {
            let output = item["output"].as_str().unwrap_or("");
            item["jobs"].as_array().into_iter().flatten().filter(|job| job["status"] == "running").filter_map(|job| job["id"].as_str())
                .filter_map(|id| Some((id.to_string(), crate::job_files::job_file_of(id, output)?)))
        }).collect();
        if found.is_empty() { return; }
        let Ok(mut files) = self.job_files.lock() else { return };
        let idle = files.is_empty();
        for (id, path) in found { files.entry(id).or_insert_with(|| crate::job_files::Followed::new(path, now_ms())); }
        drop(files);
        if !idle { return; }
        let this = self.self_ref.get().cloned();
        let task = async move {
            loop {
                tokio::time::sleep(std::time::Duration::from_secs(1)).await;
                let Some(chat) = this.as_ref().and_then(std::sync::Weak::upgrade) else { return };
                if tokio::task::spawn_blocking(move || chat.read_job_files()).await.unwrap_or(true) { return; }
            }
        };
        match &self.runtime { Some(runtime) => { runtime.spawn(task); } None => { tokio::spawn(task); } }
    }

    /// One look at every followed file; true when none is left to follow.
    fn read_job_files(&self) -> bool {
        if self.state.lock().is_ok_and(|state| state.status == Status::Disposed) { return true; }
        let files = self.job_files.lock().map(|files| files.clone()).unwrap_or_default();
        for (id, mut file) in files {
            // Asked before the read, so a job that ends meanwhile is read once more, whole.
            let running = self.state.lock().is_ok_and(|state| state.items.iter().filter_map(|item| item["jobs"].as_array()).flatten().any(|job| job["id"] == id.as_str() && job["status"] == "running"));
            if let Some(mut now) = crate::job_files::read_job_file(&id, &file.path, &file.stamp) {
                file.stamp = now.stamp;
                let ask = file.learned(&mut now.patch, now_ms()) && running;
                self.lay_job(&id, &now.patch);
                if ask { self.learn_progress(&id, now.patch["output"].as_str().unwrap_or("")); }
            }
            let Ok(mut files) = self.job_files.lock() else { return true };
            if !running { files.remove(&id); } else if let Some(kept) = files.get_mut(&id) {
                // Rules that arrived while this look was made are kept, with the stamp they cleared.
                if kept.rules.is_none() || file.rules.is_some() { *kept = file; }
            }
        }
        self.job_files.lock().map_or(true, |files| files.is_empty())
    }

    /// Ask once how a job's own lines say its progress, where a chat model may be asked at all.
    fn learn_progress(&self, id: &str, output: &str) {
        let (Some(normalizer), Some(this)) = (self.normalizer.clone().filter(|normalizer| !self.has_purpose() && normalizer.learns_progress()), self.self_ref.get().and_then(std::sync::Weak::upgrade)) else { return };
        let label = self.state.lock().ok().and_then(|state| state.items.iter().filter_map(|item| item["jobs"].as_array()).flatten().find(|job| job["id"] == id).and_then(|job| job["label"].as_str().map(str::to_string)));
        let (Some(label), Some(runtime)) = (label, self.runtime.clone()) else { return };
        let (id, output) = (id.to_string(), output.to_string());
        runtime.spawn(async move {
            let Some(rules) = normalizer.progress_rules(&label, &output, &this.chat_id, &this.workspace.path).await else { return };
            // The stamp goes, so the next look reads the file again with them.
            if let Ok(mut files) = this.job_files.lock() && let Some(file) = files.get_mut(&id) { file.rules = Some(rules); file.stamp.clear(); }
        });
    }

    /// What a job's own file says, laid over every row that holds it.
    fn lay_job(&self, id: &str, patch: &Value) {
        let mut changed = Vec::new();
        if let Ok(mut state) = self.state.lock() {
            for item in state.items.iter_mut() {
                let mut touched = false;
                for job in item.get_mut("jobs").and_then(Value::as_array_mut).into_iter().flatten().filter(|job| job["id"] == id) {
                    let running = job["status"] == "running";
                    for (key, value) in patch.as_object().into_iter().flatten() {
                        // Read after the harness said how it ended: only what it printed is news then.
                        if running || !matches!(key.as_str(), "status" | "exitCode") { job[key] = value.clone(); }
                    }
                    if running && job["status"] != "running" { job["endedAt"] = json!(now_ms()); }
                    touched = true;
                }
                if touched { changed.push(item.clone()); }
            }
        }
        for row in changed { self.publish(json!({ "type": "item", "item": row })); }
    }

    /// Background work reporting in reaches every call that carries it, not only the one that reported: the
    /// command that started a job keeps its own card, and it must read the same state as the wait that watched it.
    fn apply_reports(&self, jobs: &[crate::jobs::BackgroundJob], runs: &[Value]) {
        if jobs.is_empty() && runs.is_empty() { return; }
        let mut changed: Vec<Value> = Vec::new();
        if let Ok(mut state) = self.state.lock() {
            for item in state.items.iter_mut() {
                if item.get("kind").and_then(Value::as_str) != Some("tool") { continue; }
                let mut touched = false;
                if !jobs.is_empty() && let Some(rows) = item.get("jobs").and_then(Value::as_array) {
                    let known: Vec<_> = rows.iter().map(crate::jobs::job_from_json).collect();
                    if let Some(next) = crate::jobs::apply_job_reports(&known, jobs, Some(now_ms())).filter(|next| *next != known) {
                        item["jobs"] = json!(next.iter().map(crate::jobs::BackgroundJob::to_json).collect::<Vec<_>>());
                        touched = true;
                    }
                }
                if !runs.is_empty() && let Some(next) = item.get("subagents").and_then(|info| crate::subagents::apply_reports(info, runs)) {
                    touched |= item["subagents"] != next;
                    item["subagents"] = next;
                }
                if touched { changed.push(item.clone()); }
            }
        }
        for row in changed { self.publish(json!({ "type": "item", "item": row })); }
    }

    /// The jobs a call names, from its own structured result, each over what the row already knew. The call that
    /// started one is when it began, for a harness that says no time of its own.
    fn fold_jobs(item: &mut Value, args: &Value, details: &Value, output: &str) {
        let name = item.get("name").and_then(Value::as_str).unwrap_or("");
        let Some(jobs) = crate::jobs::jobs_from_call(name, args, Some(details), output) else { return };
        let prior: Vec<_> = item.get("jobs").and_then(Value::as_array).into_iter().flatten().map(crate::jobs::job_from_json).collect();
        let began = item.get("at").and_then(Value::as_i64);
        let merged = crate::jobs::merge_call_jobs(Some(&prior), &jobs).into_iter().map(|mut job| {
            if job.status == "running" && job.started_at.is_none() { job.started_at = began; }
            job.to_json()
        }).collect();
        item["jobs"] = Value::Array(merged);
    }

    /// A call's plain row is already out when this fires. The response is a later item update;
    /// the fold never waits on a provider, and a failed decision leaves that row untouched.
    fn tool_settled(&self, item: Value) {
        // A hidden writer's rows are never seen, and one of them may be this very model at work.
        let Some(normalizer) = self.normalizer.clone().filter(|_| !self.has_purpose()) else { return };
        let where_ = crate::normalizer::service::DecisionContext {
            chat_id: self.chat_id.clone(),
            harness: self.harness_id.clone(),
            workspace: self.workspace.path.clone(),
            run_started_at: self.state.lock().ok().and_then(|state| state.run_started_at),
        };
        let this = self.self_ref.get().and_then(std::sync::Weak::upgrade);
        tokio::spawn(async move {
            let Some(patch) = normalizer.decide(&item, &where_).await else { return };
            let Some(this) = this else { return };
            let Some(item_id) = item.get("id").and_then(Value::as_str).map(str::to_string) else { return };
            if let Some(updated) = this.update_tool(&item_id, |current| {
                // An adapter or another decision may have settled the row while the model answered.
                // Apply only to its current fallback family, never to a stale copy of the output.
                if current.get("status").and_then(Value::as_str) == Some("running") || current.get("decided").is_some() { return; }
                let family = current.get("toolKind").and_then(Value::as_str).or_else(|| current.get("category").and_then(Value::as_str));
                if !matches!(family, Some("command" | "other")) { return; }
                current["toolKind"] = json!(patch.tool_kind);
                current["decided"] = serde_json::to_value(&patch.decided).unwrap_or(Value::Null);
            }) {
                this.publish(json!({ "type": "item", "item": updated }));
            }
        });
    }

    fn update_tool(&self, tool_call_id: &str, edit: impl FnOnce(&mut Value)) -> Option<Value> {
        let Ok(mut state) = self.state.lock() else {
            return None;
        };
        let at = state.items.iter().position(|item| {
            item.get("kind").and_then(|k| k.as_str()) == Some("tool")
                && item.get("id").and_then(|id| id.as_str()) == Some(tool_call_id)
        })?;
        let item = state.items.get_mut(at)?;
        edit(item);
        Some(item.clone())
    }

    /// A result can close cumulative usage after the answer's message-stop. Read it at settlement,
    /// as the reference does, preserving the step timing the harness itself does not report.
    fn refresh_usage(&self) {
        let Some(mut usage) = self.live().and_then(|live| live.usage()) else { return };
        if let (Some(usage), Some(prior)) = (usage.as_object_mut(), self.state.lock().ok().and_then(|state| state.usage.clone())) {
            for key in ["llmMs", "ttftMs", "tokensPerSecond"] {
                if let Some(value) = prior.get(key).filter(|value| !value.is_null()) {
                    usage.insert(key.to_string(), value.clone());
                }
            }
        }
        let changed = self.state.lock().ok().is_some_and(|mut state| {
            if state.usage.as_ref() == Some(&usage) { return false }
            state.usage = Some(usage.clone());
            true
        });
        if changed { self.publish(json!({"type": "usage", "usage": usage})); }
    }

    /// Ask the harness how full the context is and tell the viewers. A reading in the middle of a run, or one of
    /// another window over the same tokens, moves the figure and is no point of the per-turn history. Best effort: a
    /// harness that cannot say leaves the last reading as it is.
    fn refresh_context(&self, when: ContextAt) {
        let Some(live) = self.live() else { return };
        let Ok(asked) = self.state.lock().map(|mut state| { state.context_asked += 1; state.context_asked }) else { return };
        let Some(reading) = blocking(move || if when == ContextAt::Live { live.context_quick() } else { live.context() }) else { return };
        let event = self.state.lock().ok().and_then(|mut state| {
            // A slow answer never replaces a newer one.
            if state.status == Status::Disposed || asked < state.context_shown { return None }
            state.context_shown = asked;
            let running = when != ContextAt::Settled && state.status == Status::Running;
            let state = &mut *state;
            take_context(&mut state.context, &mut state.context_history, reading, running)
        });
        if let Some(event) = event { self.publish(event); }
    }

    /// The same while a run goes, as its calls end and a few seconds apart at most: some harnesses count the
    /// session to answer, so it is asked off the pump.
    fn context_soon(self: &Arc<Self>) {
        let due = self.state.lock().is_ok_and(|mut state| {
            let due = state.status == Status::Running && now_ms() - state.context_live_at >= CONTEXT_LIVE_MS;
            if due { state.context_live_at = now_ms(); }
            due
        });
        if !due { return }
        let chat = Arc::clone(self);
        std::thread::spawn(move || chat.refresh_context(ContextAt::Live));
    }

    /// One run's own transcript, for the viewer: the file its harness wrote, folded into items.
    /// A run the chat does not know is a 404 the route maps; a run with no file is an empty list.
    pub fn subagent_transcript(&self, tool_id: &str, run_id: &str) -> Option<(Value, Vec<Value>)> {
        // A live row is named by its call and a reopened one as `t:<call>`: either spelling finds it.
        let tool_id = tool_id.trim_start_matches("t:");
        let named = |item: &&Value| item.get("id").and_then(|v| v.as_str()).is_some_and(|id| id.trim_start_matches("t:") == tool_id);
        let shown = self.state.lock().ok()?.items.iter().find(named).cloned();
        // A call from before a compaction is read from the same place its row was.
        let item = shown.or_else(|| self.earlier().iter().find(named).cloned())?;
        if item.get("kind").and_then(|v| v.as_str()) != Some("tool") {
            return None;
        }
        let run = item
            .get("subagents")?
            .get("runs")?
            .as_array()?
            .iter()
            .find(|run| run.get("id").and_then(|v| v.as_str()) == Some(run_id))?
            .clone();
        // The run's file is the harness's to find, so a parked chat wakes for it.
        let _child = self.with_child();
        if let Some(live) = self.live() && let Some(items) = live.subagent_transcript(&live.native_id(), run_id) { return Some((run, items)); }
        let file = crate::subagents::transcript_file(tool_id, run_id).map(std::path::PathBuf::from).or_else(|| self.live().and_then(|live| live.subagent_file(&run)));
        let items = file.and_then(|file| crate::subagents::read_transcript(&file)).map(|text| crate::subagents::transcript_items(&text)).unwrap_or_default();
        Some((run, items))
    }


    /// Fold a delegation call's details onto the item's runs. The arguments promised the runs; the
/// details say how they are doing, and results are authoritative once they arrive.
fn fold_runs(item: &mut Value, args: Option<&Value>, details: &Value) {
    let tool_call_id = item.get("id").and_then(|v| v.as_str()).unwrap_or_default().to_string();
    // A first update has nothing to fold onto: the call's own arguments say what the runs are.
    let prior = item.get("subagents").filter(|v| !v.is_null()).cloned()
        .or_else(|| args.map_or_else(|| crate::subagents::runs_from_args(&row_args(item)), crate::subagents::runs_from_args));
    if let Some(info) = crate::subagents::runs_from_details(&tool_call_id, details, prior.as_ref()) {
        item["subagents"] = info;
    }
}

/// A settled call closes the runs its harness never reported on: a single open run takes the
/// answer, and every open one becomes done or failed as the call did.
fn settle_item_runs(item: &mut Value, output: &str, is_error: bool) {
    let Some(info) = item.get("subagents").filter(|v| !v.is_null()).cloned() else { return };
    item["subagents"] = crate::subagents::settle_runs(&info, output, is_error);
}

/// The config the composer draws: the model, its list, the thinking levels, and the permission
    /// modes with the one this chat is in.
    /// The models this chat offers: the harness's list, plus the one a refresh added. A getter
    /// never asks the harness anything — it reads what a refresh already recorded.
    fn models_json(&self) -> Value {
        let mut models = self.live_models().unwrap_or_else(|| if self.harness_id.starts_with("fake-") { json!(crate::fake::fake_models()) } else { json!([]) });
        if self.refreshed.load(std::sync::atomic::Ordering::Relaxed) {
            if let Some(list) = models.as_array_mut() {
                if !list.iter().any(|model| model.get("key").and_then(|k| k.as_str()) == Some("fake/fresh")) {
                    list.push(json!({ "key": "fake/fresh", "provider": "fake", "id": "fresh", "name": "Fake Fresh" }));
                }
            }
        }
        models
    }

    pub fn config_json(&self) -> Value {
        if let Some(config) = self.live_config() { return config; }
        let (model, thinking_level, permission_mode) = {
            let Ok(state) = self.state.lock() else {
                return json!({});
            };
            (state.picked_model.clone().or_else(|| state.current_model.clone()), state.thinking_level.clone(), state.permission_mode.clone())
        };
        json!({
            "model": model.unwrap_or_else(|| FAKE_MODEL.to_string()),
            "thinkingLevel": thinking_level,
            "models": self.models_json(),
            "thinkingLevels": crate::fake::fake_thinking_levels(),
            "permissionMode": permission_mode,
            // The reference's own three (`FAKE_PERMISSION_MODES`): a picker reads `id`, `label`,
            // `description` and `isDefault` from each, so a list of bare strings drew nothing.
            "permissionModes": [
                { "id": "default", "label": "Ask first", "description": "Asks before edits and commands", "isDefault": true },
                { "id": "acceptEdits", "label": "Accept edits", "description": "Edits files without asking; asks before commands" },
                { "id": "bypass", "label": "Bypass", "description": "Runs everything without asking", "caution": true }
            ],
        })
    }

    /// The owned compatibility view, for folds that require a `Value` rather than JSON bytes.
    /// Direct serialization routes should use `snapshot_json` to avoid cloning this tree first.
    pub fn snapshot(&self) -> Value {
        match SnapshotBorrowed::new(self) {
            Some(snapshot) => serde_json::to_value(snapshot).unwrap_or_else(|_| json!({})),
            None => json!({}),
        }
    }

    /// One borrowed, coherent snapshot serialized exactly once, ready for a JSON response.
    pub fn snapshot_json(&self) -> Box<serde_json::value::RawValue> {
        self.write_snapshot_json(None)
    }

    /// The whole chat for one stream that cannot resume. Its id is the last event it holds: a frame up to that id
    /// is already in it, and sending it again would repeat streamed text.
    pub fn snapshot_frame(&self) -> Frame {
        let (body, marker) = self.write_snapshot_with_cursor();
        Frame::snapshot(marker, &body)
    }

    /// The full snapshot route adds the parent's durable children beside the live items.
    pub fn snapshot_json_with_side_chats(&self, children: Value) -> Box<serde_json::value::RawValue> {
        self.write_snapshot_json(Some(children))
    }

    fn write_snapshot_json(&self, children: Option<Value>) -> Box<serde_json::value::RawValue> {
        match children {
            Some(children) => SnapshotBorrowed::new(self).map(|snapshot| Self::raw_snapshot(serde_json::to_string(&snapshot.with_side_chats(children)).unwrap_or_else(|_| "{}".to_string()))),
            None => Some(Self::raw_snapshot(self.write_snapshot_with_cursor().0)),
        }
        .unwrap_or_else(|| Self::raw_snapshot("{}".to_string()))
    }

    fn raw_snapshot(body: String) -> Box<serde_json::value::RawValue> {
        serde_json::value::RawValue::from_string(body).unwrap_or_else(|_| serde_json::value::RawValue::from_string("{}".to_string()).expect("{} is JSON"))
    }

}

/// An ISO-8601 timestamp for an overview row.
/// A read-only snapshot view. Its guard is held through serde's synchronous walk of the items,
/// so no transcript clone can go stale while another thread streams a delta into it.
struct SnapshotBorrowed<'a> {
    chat: &'a Chat,
    state: std::sync::MutexGuard<'a, State>,
    config: Value,
    todos: Vec<crate::types::TodoItem>,
    checkpoints: Vec<Value>,
    last_event_id: u64,
    side_chats: Option<Value>,
    side: Option<SideMeta>,
}

impl<'a> SnapshotBorrowed<'a> {
    fn new(chat: &'a Chat) -> Option<Self> {
        let config = chat.config_json();
        let todos = chat.live_todos();
        let checkpoints = chat.checkpoints.as_ref().and_then(|checkpoints| checkpoints.points().as_array().map(|points| points.iter().filter_map(|p| p.get("turn").cloned()).collect())).unwrap_or_default();
        let side = chat.side_meta();
        let state = chat.state.lock().ok()?;
        // Publisher mutations take state before log; never hold these locks in reverse order.
        let last_event_id = chat.log.lock().map(|log| log.next).unwrap_or(0);
        let side_chats = chat.side_chats.lock().ok().and_then(|children| {
            let children = children.clone();
            (!children.is_null()).then_some(children)
        });
        Some(Self { chat, state, config, todos, checkpoints, last_event_id, side_chats, side })
    }

    fn with_side_chats(mut self, children: Value) -> Self {
        self.side_chats = Some(children);
        self
    }
}

impl serde::Serialize for SnapshotBorrowed<'_> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        #[derive(serde::Serialize)]
        #[serde(rename_all = "camelCase")]
        struct Queue<'a> {
            steering: &'a [String],
            follow_up: &'a [String],
            #[serde(skip_serializing_if = "Vec::is_empty")]
            ids: Vec<&'a str>,
        }
        let state = &*self.state;
        let status = state.status.as_str();
        let side = self.side.as_ref().map(|side| {
            let pending = state.pending.len();
            let status = match state.status {
                status if status.is_busy() => "running",
                Status::Error => "error",
                _ if pending > 0 => "needs_attention",
                _ => "done",
            };
            let tool_activity = state.items.iter().any(|item| item.get("kind").and_then(Value::as_str) == Some("tool"));
            let mut wire = json!({
                "id": side.id,
                "chatId": self.chat.chat_id,
                "sessionId": state.session_id,
                "title": state.title,
                "status": if pending > 0 && status == "done" { "needs_attention" } else { status },
                "anchorTurn": side.anchor_turn,
                "throughTurn": side.through_turn,
                "contextMode": side.context_mode,
                "readOnly": side.read_only,
                "toolActivity": tool_activity && !side.read_only,
                "createdAt": side.created_at,
                "updatedAt": now_ms(),
            });
            if let Some(turns) = side.inherited_turns { wire["inheritedTurns"] = json!(turns); }
            wire
        });
        use serde::ser::SerializeStruct;
        let mut wire = serializer.serialize_struct("Snapshot", 31)?;
        wire.serialize_field("chatId", &self.chat.chat_id)?;
        wire.serialize_field("harnessId", &self.chat.harness_id)?;
        wire.serialize_field("sessionId", &state.session_id)?;
        wire.serialize_field("workspace", &self.chat.workspace)?;
        wire.serialize_field("title", &state.title)?;
        wire.serialize_field("status", status)?;
        wire.serialize_field("runStartedAt", &state.run_started_at)?;
        wire.serialize_field("items", &state.items)?;
        wire.serialize_field("queue", &Queue { steering: &state.queue.0, follow_up: &state.queue.1, ids: state.links.ids() })?;
        wire.serialize_field("pending", &state.pending)?;
        wire.serialize_field("config", &self.config)?;
        wire.serialize_field("capabilities", &self.chat.capabilities)?;
        wire.serialize_field("extensionStatus", &state.extension_status)?;
        if let Some(suggestion) = &state.suggestion {
            wire.serialize_field("suggestion", suggestion)?;
        }
        wire.serialize_field("context", &state.context)?;
        wire.serialize_field("delegated", &state.delegated)?;
        wire.serialize_field("lineage", &state.lineage)?;
        wire.serialize_field("contextHistory", &state.context_history)?;
        wire.serialize_field("usage", &state.usage)?;
        wire.serialize_field("todos", &self.todos)?;
        wire.serialize_field("checkpoints", &self.checkpoints)?;
        wire.serialize_field("chain", &state.chain)?;
        wire.serialize_field("chainPaused", &state.chain_paused)?;
        wire.serialize_field("continueAt", &state.continue_at)?;
        // What clients were told, not the live count: one that settles back unsaid would never be corrected.
        wire.serialize_field("viewers", &self.chat.viewers_said.load(std::sync::atomic::Ordering::SeqCst))?;
        wire.serialize_field("generation", &1)?;
        wire.serialize_field("lastEventId", &self.last_event_id)?;
        wire.serialize_field("limitedAccounts", &state.limited_accounts)?;
        if let Some(reason) = &state.disposed_reason {
            wire.serialize_field("disposedReason", reason)?;
        }
        if let Some(side) = &side {
            wire.serialize_field("side", side)?;
        }
        if let Some(children) = &self.side_chats {
            wire.serialize_field("sideChats", children)?;
        }
        wire.end()
    }
}

/// The wire's timestamp for one moment in milliseconds.
pub fn iso_of(millis: i64) -> String {
    let secs = millis.div_euclid(1000);
    // The milliseconds are kept: a session list ordered by this field needs them, or a
    // burst of chats shares one stamp and the order falls back to whatever the sort does.
    let thous = millis.rem_euclid(1000);
    let days = secs.div_euclid(86_400);
    let time = secs.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{thous:03}Z",
        time / 3600,
        (time % 3600) / 60,
        time % 60
    )
}

fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

fn accumulate_usage(prior: Option<&Value>, usage: StepUsage, llm: Option<i64>, ttft: Option<i64>, tps: Option<i64>) -> Value {
    let number = |key: &str| prior.and_then(|p| p.get(key)).and_then(Value::as_f64).unwrap_or(0.0);
    let cost = match (prior.and_then(|p| p.get("cost")).and_then(Value::as_f64), usage.cost) {
        (Some(a), Some(b)) => Some(a + b),
        (None, Some(b)) => Some(b),
        (Some(a), None) => Some(a),
        (None, None) => None,
    };
    json!({
        "turns": number("turns") + 1.0,
        "steps": number("steps") + 1.0,
        "input": number("input") + usage.input as f64,
        "cachedInput": number("cachedInput") + usage.cache_read as f64,
        "cacheWrite": number("cacheWrite") + usage.cache_write as f64,
        "output": number("output") + usage.output as f64,
        "cost": cost,
        "llmMs": llm,
        "ttftMs": ttft,
        "tokensPerSecond": tps,
    })
}

pub(crate) use crate::history::{bound_text, tool_paths, tool_summary};

/// A row's own arguments, for a call this chat did not see start: bounded text, so whole only when short.
fn row_args(item: &Value) -> Value {
    item.get("args").and_then(Value::as_str).and_then(|text| serde_json::from_str(text).ok()).unwrap_or(Value::Null)
}

/// Whether a call changes files: an edit or a write that names one.
fn is_edit(item: &Value) -> bool {
    matches!(item.get("category").and_then(Value::as_str), Some("edit" | "write")) && item.get("paths").and_then(Value::as_array).is_some_and(|paths| !paths.is_empty())
}

/// Whether a call is a delegation, or already shows runs of its own.
fn carries_runs(item: &Value) -> bool {
    item.get("category").and_then(Value::as_str) == Some("agent") || item.get("subagents").is_some_and(|info| !info.is_null())
}

/// `diffStat` beside the diff: the row draws its `+1 −1` badge from that field alone.
fn set_diff(item: &mut Value, diff: &crate::tool_diff::ToolDiff) {
    item["diffStat"] = json!({ "added": diff.added, "removed": diff.removed });
    item["diff"] = diff.to_json();
}

/// The text a call's arguments are shown as: pretty JSON, bounded like any other
/// payload (agent-events.ts's `stringifyArgs`).
pub fn stringify_args(args: &Value) -> String {
    crate::history::stringify_args(args, false, false)
}

/// The family a call row draws, from the reference's one ordered rule chain. This used to be
/// a second, shorter table here, and it read `web_fetch` as "other" while the settle pass read
/// it as a web call: one source now.
fn tool_category(name: &str) -> &'static str {
    crate::tool_kind::tool_category(name).as_str()
}

/// The permission mode a person last picked in each session, kept by the server past the harness's process.
pub trait KeptModes: Send + Sync {
    fn mode_of(&self, session_id: &str) -> Option<String>;
    fn keep_mode(&self, session_id: &str, mode: &str);
}

/// The chats this process keeps, one live chat per native session, and the
/// metadata-only overview stream every tab shares (no transcripts in it).
pub struct Chats {
    /// Shared normalizer: set once before chats are created, and read without a lock.
    pub normalizer: std::sync::OnceLock<Arc<crate::normalizer::service::NormalizerService>>,
    /// Where file checkpoints are kept, when the server keeps them at all.
    pub checkpoint_service: Option<Arc<crate::checkpoints::CheckpointRoot>>,
    /// App-owned adapters provide their live, read-only account listing to their own chats.
    adapters: Mutex<std::collections::HashMap<String, Arc<dyn Adapter>>>,
    by_id: Mutex<Vec<Arc<Chat>>>,
    /// Held over a saved session's check-and-create, so two opens never start two writers.
    open_lock: Mutex<()>,
    overview: Arc<OverviewSink>,
    /// The server's own handle, set once it has one: a chat that delegates starts its child
    /// through the same service the orchestration endpoint uses.
    self_ref: std::sync::OnceLock<std::sync::Weak<Chats>>,
    delegate_hook: std::sync::OnceLock<DelegateHook>,
    tool_env_hook: std::sync::OnceLock<ToolEnvHook>,
    /// Whether the server serves the memory book: while on, pi's own pi-book stays off (PI_BOOK=off)
    /// in every child, even when orchestration is disabled or the chat is opened bare.
    memory_hook: std::sync::OnceLock<Arc<dyn Fn() -> bool + Send + Sync>>,
    render_env_hook:std::sync::OnceLock<RenderEnvHook>,
    dispose_hook: std::sync::OnceLock<ChatOpenHook>,
    limits_hook: std::sync::OnceLock<ChatLimitsHook>,
    chain_hook: std::sync::OnceLock<ChatSettledHook>,
    chat_open_hook: std::sync::OnceLock<ChatOpenHook>,
    structural_hook: Mutex<Option<ChatStructuralHook>>,
    lifecycle_hook: Mutex<Option<ChatLifecycleHook>>,
    settled_hook: std::sync::OnceLock<ChatSettledHook>,
    settled_hooks: Mutex<Vec<ChatSettledHook>>,
    recall_hook: std::sync::OnceLock<ChatRecallHook>,
    suggestions_hook: std::sync::OnceLock<Arc<dyn Fn() -> bool + Send + Sync>>,
    /// Server-owned checks (handover locks, fallback offers) that keep a chat out of automatic cleanup.
    busy_hook: std::sync::OnceLock<ChatBusyHook>,
    park_hook: std::sync::OnceLock<ChatParkHook>,
    /// Per-chat monotonic idle timestamp (initialized at open, reset on commands/wake/settle/work clearing).
    /// Told after a true automatic removal to set the durable parked mark.
    on_parked: std::sync::OnceLock<ChatParkHook>,
    kept_modes: std::sync::OnceLock<Arc<dyn KeptModes>>,
}

/// The metadata-only overview stream and its replay window: one per server, shared by
/// every chat so a chat can announce its own status change without a handle to `Chats`.
struct OverviewSink {
    tx: broadcast::Sender<Frame>,
    log: Mutex<Vec<Frame>>,
    next: Mutex<u64>,
    /// Called after any sidebar-visible change, so a cached listing drops its copy even
    /// when the change was a hidden chat's status or a title the frame does not carry.
    hook: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
}

impl Default for Chats {
    fn default() -> Self {
        Self::new()
    }
}

/// How many overview entries a reconnecting client may replay.
const OVERVIEW_LOG: usize = 500;

impl Chats {
    pub fn new() -> Self {
        let (overview, _) = broadcast::channel(BROADCAST_CAPACITY);
        Self {
            checkpoint_service: None,
            adapters: Mutex::new(Default::default()),
            normalizer: std::sync::OnceLock::new(),
            by_id: Mutex::new(Vec::new()),
            open_lock: Mutex::new(()),
            overview: Arc::new(OverviewSink {
                tx: overview,
                log: Mutex::new(Vec::new()),
                next: Mutex::new(0),
                hook: Mutex::new(None),
            }),
            self_ref: std::sync::OnceLock::new(),
            delegate_hook: std::sync::OnceLock::new(),
            tool_env_hook: std::sync::OnceLock::new(),
            memory_hook: std::sync::OnceLock::new(),
            render_env_hook:std::sync::OnceLock::new(),
            dispose_hook: std::sync::OnceLock::new(),
            limits_hook: std::sync::OnceLock::new(),
            chain_hook: std::sync::OnceLock::new(),
            chat_open_hook: std::sync::OnceLock::new(),
            structural_hook: Mutex::new(None),
            lifecycle_hook: Mutex::new(None),
            settled_hook: std::sync::OnceLock::new(),
            settled_hooks: Mutex::new(Vec::new()),
            recall_hook: std::sync::OnceLock::new(),
            suggestions_hook: std::sync::OnceLock::new(),
            busy_hook: std::sync::OnceLock::new(),
            park_hook: std::sync::OnceLock::new(),
            on_parked: std::sync::OnceLock::new(),
            kept_modes: std::sync::OnceLock::new(),
        }
    }

    /// One metadata row on the overview stream: a chat's status, title or last activity.
    fn emit_overview(&self, chat: &Chat) {
        self.overview.emit(chat);
    }

    /// Told after any change a sidebar's session list draws: a chat's status, title, session
    /// or disposal, a registration, a room, or a hidden chat's run changing. The server uses
    /// it to invalidate its short session-list cache.
    pub fn set_overview_hook(&self, hook: Arc<dyn Fn() + Send + Sync>) {
        if let Ok(mut current) = self.overview.hook.lock() { *current = Some(hook); }
    }

    /// The overview stream: a snapshot marker when there is no replay point, the
    /// entries after `last`, then live rows.
    pub fn subscribe_overview(
        &self,
        last: Option<u64>,
    ) -> (Vec<Frame>, broadcast::Receiver<Frame>, u64) {
        self.overview.subscribe(last)
    }

    /// Let the chats reach the server's own handle: the fake's delegate script starts its
    /// child through the same service the orchestration endpoint uses.
    pub fn set_self(self: &Arc<Self>) {
        let _ = self.self_ref.set(Arc::downgrade(self));
    }

    /// Owned by the application, not the child; a Weak link cannot create an ownership cycle.
    pub fn install_adapter(&self, adapter: Arc<dyn Adapter>) {
        if let Ok(mut adapters) = self.adapters.lock() { adapters.entry(adapter.id().to_string()).or_insert(adapter); }
    }

    /// Install the shared normalizer once before any chat can settle a call.
    pub fn set_normalizer(&self, service: Arc<crate::normalizer::service::NormalizerService>) {
        let _ = self.normalizer.set(service);
    }

    /// The server's live ChatHost, installed before the first chat can run a delegate script.
    pub fn set_delegate_hook(&self, hook: DelegateHook) {
        let _ = self.delegate_hook.set(hook);
    }
    /// Mint credentials for an ordinary open; a bare internal open never invokes this hook.
    pub fn set_tool_env_hook(&self, hook: ToolEnvHook) { let _ = self.tool_env_hook.set(hook); }
    /// Told whether the server serves the memory book (config.yml's `memory.enabled` at each open).
    pub fn set_memory_hook(&self, hook: Arc<dyn Fn() -> bool + Send + Sync>) { let _ = self.memory_hook.set(hook); }
    pub fn set_render_env_hook(&self, hook: RenderEnvHook) { let _=self.render_env_hook.set(hook); }
    /// Relinquish per-chat server state (a live browser page) wherever the chat dies:
    /// the dispose route, the idle reaper and an orchestrated close all call `dispose`.
    pub fn set_limits_hook(&self, hook: ChatLimitsHook) { let _ = self.limits_hook.set(hook); }
    pub fn set_dispose_hook(&self, hook: ChatOpenHook) { let _ = self.dispose_hook.set(hook); }
    /// Attach the exact reserved token to its just-created chat, rather than guessing a caller.
    pub fn set_chat_open_hook(&self, hook: ChatOpenHook) { let _ = self.chat_open_hook.set(hook); }
    /// Side metadata is attached only when a harness announces structure, never transcript text.
    pub fn set_structural_hook(&self, hook: ChatStructuralHook) { if let Ok(mut current) = self.structural_hook.lock() { *current = Some(hook); } }
    /// Register before any ordinary run. The callback runs outside the chat status lock.
    pub fn set_lifecycle_hook(self: &Arc<Self>, hook: ChatLifecycleHook) {
        // Lifecycle callbacks hold a Weak registry link, like the other hook factories.
        // Already registered is fine: repeated app initialization is not an ownership cycle.
        let _ = self.self_ref.set(Arc::downgrade(self));
        if let Ok(mut current) = self.lifecycle_hook.lock() { *current = Some(hook); }
    }
    /// Told when a chat's chain may go on: the server reads the limits, then calls `run_chain`.
    pub fn set_chain_hook(&self, hook: ChatSettledHook) {
        let _ = self.chain_hook.set(hook);
    }

    pub fn set_settled_hook(&self, hook: ChatSettledHook) {
        let _ = self.settled_hook.set(hook);
    }
    /// A second settled consumer (memory capture): the first slot stays with fallbacks.
    pub fn add_settled_hook(&self, hook: ChatSettledHook) {
        self.settled_hooks.lock().unwrap_or_else(|error| error.into_inner()).push(hook);
    }
    /// Earlier notes for a prompt; installed once by the server when memory is wired.
    pub fn set_recall_hook(&self, hook: ChatRecallHook) { let _ = self.recall_hook.set(hook); }
    /// Told whether chats offer a suggested next prompt (config.yml's `prompt_suggestions`, read per run and per open).
    pub fn set_suggestions_hook(&self, hook: Arc<dyn Fn() -> bool + Send + Sync>) { let _ = self.suggestions_hook.set(hook); }
    /// Server-owned work that keeps a chat out of automatic cleanup (a handover lock, a fallback offer).
    pub fn set_busy_hook(&self, hook: ChatBusyHook) { let _ = self.busy_hook.set(hook); }
    /// Where the permission mode picked in each session is kept, so a reopened chat goes back to it.
    pub fn set_kept_modes(&self, kept: Arc<dyn KeptModes>) { let _ = self.kept_modes.set(kept); }
    /// An edited or retried prompt carries on as the chat it came from: its new session keeps the picked mode.
    pub fn carry_mode(&self, from: &Chat, native_id: &str) {
        if let (Some(kept), Some(mode)) = (self.kept_modes.get(), from.kept_mode()) { kept.keep_mode(&format!("{}:{native_id}", from.harness_id), &mode); }
    }
    /// Told when a chat parks its child, so old per-chat tool tokens can be dropped.
    pub fn set_park_hook(&self, hook: ChatParkHook) { let _ = self.park_hook.set(hook); }
    /// Told when automatic removal (or explicit early hibernation) truly removes a chat, to set `parked`.
    pub fn set_parked_hook(&self, hook: ChatParkHook) { let _ = self.on_parked.set(hook); }
    /// Fresh credentials for a woken chat: the kinds of tools it was opened with, and never one it was not.
    fn renew_tools(&self, chat_id: &str, env: &mut Vec<(String, String)>) {
        for (kind, mint) in [
            ("AWUI_RENDER_", &(|| self.render_env_hook.get().and_then(|hook| hook(chat_id))) as &dyn Fn() -> Option<Vec<(String, String)>>),
            ("AWUI_ORCH_", &|| self.tool_env_hook.get().and_then(|hook| hook())),
        ] {
            if !env.iter().any(|(name, _)| name.starts_with(kind)) { continue; }
            env.retain(|(name, _)| !name.starts_with(kind));
            env.extend(mint().unwrap_or_default());
        }
    }

    /// One pass of the idle policy, off the async workers (a harness is asked and closed): children idle past `age_ms` go,
    /// oldest first, then more until `cap` are left; chats nobody has watched for `retention_ms` close, parked ones after
    /// `early_ms`. Says how many it parked and how many it closed.
    pub fn sweep_idle(&self, age_ms: i64, cap: i64, retention_ms: i64, early_ms: Option<i64>) -> (usize, usize) {
        let now = now_ms();
        // A chat holding work is not idle: its clock starts when the work ends.
        for chat in self.list() {
            if chat.reserved() || chat.has_outstanding_work() { chat.idle_since.store(now, std::sync::atomic::Ordering::SeqCst); }
        }
        let mut parked = 0;
        if age_ms > 0 {
            let mut warm: Vec<(i64, Arc<Chat>)> = self.list().into_iter().filter(|chat| chat.has_live() && !chat.is_closing() && chat.is_ordinary()).map(|chat| (chat.idle_since(), chat)).collect();
            warm.sort_by(|(a, one), (b, two)| a.cmp(b).then_with(|| one.chat_id.cmp(&two.chat_id)));
            for (since, chat) in &warm {
                let crowded = cap > 0 && (warm.len() - parked) as i64 > cap && now - since >= 60_000;
                if (crowded || now - since > age_ms) && self.is_current(chat) && chat.try_park() { parked += 1; }
            }
        }
        (parked, self.reap(retention_ms, early_ms))
    }

    fn suggestions_on(&self) -> bool { self.suggestions_hook.get().is_some_and(|hook| hook()) }

    /// Bind the exact reserved token to the registry's own chat id after registration.


    pub fn create(&self, adapter: &dyn Adapter, workspace: WorkspaceInfo) -> Arc<Chat> {
        self.create_with(adapter, workspace, None, Vec::new())
    }

    /// An owned agent's internal child: no browser/render/orchestration credentials, and an
    /// explicitly enforced read-only open when launch.access asks for it.
    pub fn create_bare(&self, adapter: &dyn Adapter, workspace: WorkspaceInfo, read_only: bool) -> Arc<Chat> {
        let mut options = blocking(|| adapter.open_options(std::path::Path::new(&workspace.path)));
        options.read_only = read_only;
        options.tool_env = Some(Vec::new());
        options.deferred = false;
        // Every child shares create_with's native-session registration and event pump.
        self.create_with_options(adapter, workspace, None, Vec::new(), Some(options))
    }

    /// Open a chat that already has a record: a session read from the harness's own store.
    ///
    /// `resume` names the harness's session, so the next prompt continues it instead of starting
    /// a new one, and `history` is what that session already said, in the order it said it.
    pub fn create_with(
        &self,
        adapter: &dyn Adapter,
        workspace: WorkspaceInfo,
        resume: Option<&str>,
        history: Vec<Value>,
    ) -> Arc<Chat> {
        self.create_with_options(adapter, workspace, resume, history, None)
    }

    /// The one way to open a saved session after reading its record off the async threads: the
    /// chat that opened it meanwhile, or a new one. The lookup and the creation are one step, so
    /// a native session never gets two writers. `true` says this call created the chat.
    pub fn attach_or_create(&self, adapter: &dyn Adapter, workspace: WorkspaceInfo, native: &str, history: Vec<Value>, options: Option<crate::types::OpenChat>) -> (Arc<Chat>, bool) {
        let _open = self.open_lock.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(existing) = self.live_for(adapter.id(), native) {
            if !existing.is_closing() { return (existing, false); }
            // Its child is still going: a new one before that would be a second writer.
            blocking(|| existing.await_close());
            self.remove(&existing.chat_id);
        }
        (self.create_with_options(adapter, workspace, Some(native), history, options), true)
    }

    /// Swap a chat's child for a fresh one on the same session. `None` when the chat was closed,
    /// replaced or given work since the caller looked: there is nothing idle left to restart.
    pub fn replace(&self, old: &Arc<Chat>, adapter: &dyn Adapter, native: &str, history: Vec<Value>) -> Option<Arc<Chat>> {
        let _open = self.open_lock.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let held = self.get(&old.chat_id)?;
        if !Arc::ptr_eq(&held, old) { return None; }
        if old.is_closing() {
            old.await_close();
            return None;
        }
        if !matches!(old.status(), Status::Idle | Status::Error) { return None; }
        old.dispose("Restarted");
        self.remove(&old.chat_id);
        Some(self.create_with(adapter, old.workspace.clone(), Some(native), history))
    }

    /// A hidden reader must run read-only, even though it is not shown as a side chat.
    pub fn create_read_only(&self, adapter: &dyn Adapter, workspace: WorkspaceInfo) -> Arc<Chat> {
        self.create_bare(adapter,workspace,true)
    }

    /// Open a seed the adapter has already saved as a distinct native session. There is one writer:
    /// if another chat claimed it while the seed was written, attach to that chat instead.
    pub fn create_seeded(&self,adapter:&dyn Adapter,workspace:WorkspaceInfo,native:&str,read_only:bool)->Arc<Chat>{
        if let Some(existing)=self.live_for(adapter.id(),native) {return existing;}
        let history=blocking(|| adapter.history(std::path::Path::new(&workspace.path),native));
        let mut options=blocking(|| adapter.open_options(std::path::Path::new(&workspace.path)));
        options.read_only=read_only&&adapter.capabilities().supports_read_only_open;
        options.suggest=!read_only&&self.suggestions_on();
        self.attach_or_create(adapter,workspace,native,history,Some(options)).0
    }

    /// A side question receives no awui tools and uses read-only mode when the harness supports it.
    pub fn create_side_read_only(&self, adapter: &dyn Adapter, workspace: WorkspaceInfo, resume: Option<&str>, history: Vec<Value>) -> Arc<Chat> {
        self.create_with_options(adapter, workspace, resume, history, Some(Self::side_options(adapter)))
    }

    /// How every side chat opens, new or saved.
    pub fn side_options(adapter: &dyn Adapter) -> crate::types::OpenChat {
        crate::types::OpenChat { read_only: adapter.capabilities().supports_read_only_open, ..Default::default() }
    }

    /// How an ordinary chat opens when nobody is at its composer (a routine's run, a room's bot): no next prompt is suggested.
    pub fn unattended_options(&self, adapter: &dyn Adapter, workspace: &WorkspaceInfo) -> crate::types::OpenChat {
        let mut options = blocking(|| adapter.open_options(std::path::Path::new(&workspace.path)));
        if let Some(hook) = self.tool_env_hook.get().and_then(|hook| hook()) {
            let env = options.tool_env.get_or_insert_with(Vec::new);
            for (name, value) in hook {
                if let Some(existing) = env.iter_mut().find(|(own, _)| own == &name) { existing.1 = value; } else { env.push((name, value)); }
            }
        }
        options
    }

    /// One native-session writer and pump for every kind of open, including a bare owned child.
    pub fn create_with_options(
        &self,
        adapter: &dyn Adapter,
        workspace: WorkspaceInfo,
        resume: Option<&str>,
        history: Vec<Value>,
        options: Option<crate::types::OpenChat>,
    ) -> Arc<Chat> {
        // Explicit open options carry read-only and per-chat tool credentials. Ordinary callers
        // still use the adapter's defaults; no handler can accidentally turn a child writable.
        let chat_id = crate::chats::uuid_v4();
        let mut options = options.unwrap_or_else(|| crate::types::OpenChat { suggest: self.suggestions_on(), ..self.unattended_options(adapter, &workspace) });
        if let Some(hook)=self.render_env_hook.get().and_then(|hook|hook(&chat_id)) {
            let env=options.tool_env.get_or_insert_with(Vec::new);
            for (name,value) in hook {if let Some(existing)=env.iter_mut().find(|(own,_)|own==&name){existing.1=value}else{env.push((name,value));}}
        }
        // While memory is on, awui's shared book is the one recall: pi's own pi-book is turned
        // off in every child, even a bare or side chat or a server with orchestration disabled.
        if self.memory_hook.get().is_some_and(|hook| hook()) {
            let env=options.tool_env.get_or_insert_with(Vec::new);
            if let Some(existing)=env.iter_mut().find(|(own,_)|own=="PI_BOOK"){existing.1="off".into();}else{env.push(("PI_BOOK".into(),"off".into()));}
        }
        let orchestration_token = options.orchestration_token();
        // A harness that replays the session shows nothing until it is up, so that chat is starting too.
        let awaiting_replay = resume.is_some() && history.is_empty() && adapter.replays_on_open();
        options.deferred = resume.is_some() && (!history.is_empty() || awaiting_replay);
        // A session a person picked a mode in goes back to it; never over a read-only open, which is a mode of its own.
        if options.permission_mode.is_none() && !options.read_only && let (Some(native), Some(kept)) = (resume, self.kept_modes.get()) {
            options.permission_mode = kept.mode_of(&format!("{}:{native}", adapter.id()));
        }
        let kept_mode = options.permission_mode.clone();
        let (live, rx) = blocking(|| adapter.open(resume,std::path::Path::new(&workspace.path),options.clone()));
        let (tx, _) = broadcast::channel(BROADCAST_CAPACITY);
        let checkpoint_native = std::sync::Arc::new(Mutex::new(resume.map(str::to_string)));
        let checkpoints = self.checkpoint_service.as_ref().map(|service| {
            Arc::new(crate::checkpoints::ChatCheckpoints::new(
                service.service(),
                service.sessions_dir(),
                adapter.id(),
                std::path::PathBuf::from(&workspace.path),
                checkpoint_native.clone(),
            ))
        });
        let chat = Arc::new(Chat {
            adapter: self.adapters.lock().ok().and_then(|adapters| adapters.get(adapter.id()).map(std::sync::Arc::downgrade)),
            normalizer: self.normalizer.get().cloned(),
            orchestration_token: Mutex::new(orchestration_token.clone()),
            bot: Mutex::new(None),
            self_ref: std::sync::OnceLock::new(),
            registry: self.self_ref.get().cloned(),
            fallback_handoff: Mutex::new(false),
            seen_fallback: Mutex::new(None),
            recall: self.recall_hook.get().cloned(),
            suggestions: self.suggestions_hook.get().cloned(),
            owned: std::sync::atomic::AtomicBool::new(false),
            purpose: std::sync::atomic::AtomicBool::new(false),
            reservations: std::sync::atomic::AtomicUsize::new(0),
            unviewed_since: std::sync::atomic::AtomicI64::new(-1),
            closing: Mutex::new(None),
            checkpoints: checkpoints.clone(),
            refreshed: std::sync::atomic::AtomicBool::new(false),
            viewers_said: std::sync::atomic::AtomicUsize::new(0),
            viewers_seen: Mutex::new((0, tokio::time::Instant::now())),
            side: Mutex::new(None),
            side_chats: Mutex::new(Value::Null),
            overview: Some(Arc::clone(&self.overview)),
            hidden: std::sync::atomic::AtomicBool::new(false),
            ran_here: std::sync::atomic::AtomicBool::new(false),
            last_seen: std::sync::atomic::AtomicI64::new(now_ms()),
            chat_id: chat_id.clone(),
            harness_id: adapter.id().to_string(),
            workspace,
            capabilities: adapter.capabilities(),
            live: Mutex::new(Some(Arc::from(live))),
            open_options: Mutex::new(options.clone()),
            lifecycle: Mutex::new(Lifecycle { phase: Phase::Live, refused: None }),
            moved: std::sync::Condvar::new(),
            status_moved: tokio::sync::Notify::new(),
            parked: Mutex::new(None),
            unreplayable: std::sync::atomic::AtomicBool::new(false),
            kept_mode: Mutex::new(kept_mode.clone()),
            idle_since: std::sync::atomic::AtomicI64::new(now_ms()),
            generation: std::sync::atomic::AtomicU64::new(0),
            pump: Mutex::new(None),
            job_files: Mutex::default(),
            inbox: Mutex::default(),
            runtime: tokio::runtime::Handle::try_current().ok(),
            state: Mutex::new(State {
                status: if options.deferred { Status::Starting } else { Status::Idle },
                items: Vec::new(),
                session_id: resume.map(|native| format!("{}:{native}",adapter.id())),
                reopening: false,
                title: String::new(),
                run_started_at: None,
                talked_at: None,
                last_activity: now_ms(),
                next_item: 0,
                stream_item: None,
                current_model: None,
                picked_model: None,
                permission_mode: kept_mode.unwrap_or_else(|| "default".to_string()),
                thinking_level: "low".to_string(),
                queue: (Vec::new(), Vec::new()),
                links: Default::default(),
                extension_status: std::collections::BTreeMap::new(),
                suggestion: None,
                context: None,
                context_history: Vec::new(),
                context_live_at: 0,
                context_asked: 0,
                context_shown: 0,
                pending: Vec::new(),
                expected_echo: None,
                steer_images: Vec::new(),
                tool_args: Default::default(),
                usage: None,
                continue_at: None,
                ran_before_compact: false,
                chain: Vec::new(),
                chain_paused: None,
                chain_sent: None,
                limited_accounts: Vec::new(),
                step_started_at: None,
                first_token_at: None,
                delegated: Vec::new(),
                lineage: None,
                disposed_reason: None,
                secret_answers: Vec::new(),
                quiet: false,
                awaiting_replay,
                stopped: false,
                stopping: None,
                stops: 0,
                rejected: false,
                rejection_notice: None,
                recalled_in: None,
            }),
            log: Mutex::new(Log {
                frames: std::collections::VecDeque::new(),
                next: 0,
            }),
            tx,
        });
        let _ = chat.self_ref.set(Arc::downgrade(&chat));
        chat.unviewed_since.store(now_ms(), std::sync::atomic::Ordering::SeqCst);
        // What the session already said. Seeded before the chat is handed out, so its first
        // snapshot is the whole record and no subscriber has to replay into an empty one; the
        // seed also names the chat from its last prompt, as a reopened tab is expected to be.
        if !history.is_empty() {
            chat.seed(history);
        }
        if let Some(native) = resume { chat.name_from_store(blocking(|| adapter.stored_title(std::path::Path::new(&chat.workspace.path), native))); }
        // The session id the adapter assigned at open, announced before the first prompt.
        let native = chat.live().map(|live| live.native_id()).unwrap_or_default();
        if let Ok(mut state) = chat.state.lock() {
            // A lazy adapter has no id until the first prompt. Never present a bare
            // "harness:" prefix as a session; the real Session event supplies it.
            // A saved session still starting keeps the id it was asked for: without it a second
            // open in that moment finds no live chat and starts a second writer.
            state.reopening = native.is_empty() && options.deferred;
            if !state.reopening { state.session_id = (!native.is_empty()).then(|| format!("{}:{native}", adapter.id())); }
        }
        if !native.is_empty() { *checkpoint_native.lock().unwrap() = Some(native); }
        // An adapter that already read its own context during startup belongs in the initial
        // snapshot. Seed directly: publishing here adds a frame to an otherwise empty log.
        if let Ok(mut state) = chat.state.lock() {
            if let Some(live) = chat.live() {
                if let Some(context) = live.context() { let state = &mut *state; take_context(&mut state.context, &mut state.context_history, context, false); }
                if let Some(usage) = live.usage() { state.usage = Some(usage); }
            }
        }
        let pump_live: Arc<dyn LiveChat> = chat.live().unwrap_or_else(|| Arc::from(crate::types::DeadChat { message: String::new(), events: tokio::sync::mpsc::unbounded_channel().0 }));
        chat.spawn_pump(pump_live, rx, 0);
        if let Ok(mut chats) = self.by_id.lock() {
            chats.push(Arc::clone(&chat));
        }
        self.emit_overview(&chat);
        if orchestration_token.is_some()
            && let Some(hook) = self.chat_open_hook.get() { hook(&chat.chat_id); }
        chat
    }

    /// Continue in a fresh native session. Only the adapter writes its own new store; the source
    /// session remains untouched. A snapshot is read before the new prompt can change anything.
    pub fn rotate(&self, source: &Arc<Chat>, adapter: &dyn Adapter) -> Result<Arc<Chat>,String> {
        let snapshot = source.snapshot();
        let seed = crate::handoff::to_seed(&source.whole_items(),Some(source.title()),snapshot.get("todos").and_then(Value::as_array).cloned().unwrap_or_default(),None,None,false);
        if seed.is_empty() { return Err("There is nothing to carry over yet".into()); }
        let native = adapter.seed_session(std::path::Path::new(&source.workspace.path),&seed)?;
        let history = blocking(|| adapter.history(std::path::Path::new(&source.workspace.path),&native));
        let fresh = self.create_with(adapter,source.workspace.clone(),Some(&native),history);
        let mut patch = serde_json::Map::new();
        let config = source.config_json();
        let capabilities = adapter.capabilities();
        if capabilities.supports_model_selection && let Some(model) = config.get("model").and_then(Value::as_str) { patch.insert("model".into(),json!(model)); }
        if capabilities.supports_thinking_level && let Some(level) = config.get("thinkingLevel").and_then(Value::as_str) { patch.insert("thinkingLevel".into(),json!(level)); }
        if !patch.is_empty() { let _ = fresh.set_config(&Value::Object(patch)); }
        if let Some(mode) = source.kept_mode() { let _ = fresh.pick_config(&json!({ "permissionMode": mode })); }
        if capabilities.supports_rename && let Some(title) = seed.title { let _ = fresh.rename(&title); }
        Ok(fresh)
    }

    /// The newest overview id, which a lagging receiver resubscribes from.
    pub fn overview_head(&self) -> u64 {
        self.overview.next.lock().map(|next| *next).unwrap_or(0)
    }

    /// Announce a chat's overview row again, after something a sidebar draws changed.
    pub fn announce(&self, chat: &Chat) {
        self.overview.emit(chat);
    }

    /// Close every chat that is finished and unwatched, and say how many went.
    ///
    /// A run outlives its clients: closing a browser never stops one. The other half of that
    /// rule is this — an idle chat with nobody reading it is reaped, or a long-lived server
    /// keeps every chat it ever served in memory and in every session list. A chat waiting on
    /// an answer, and one still running, are never taken.
    pub fn reap_idle(&self, max_idle_ms: i64) -> usize { self.reap(max_idle_ms, None) }

    /// `reap_idle`, with a shorter wait for a chat that is parked already. Closing one of those says so (`on_parked`):
    /// its session is marked as set aside, not finished.
    fn reap(&self, max_idle_ms: i64, early_ms: Option<i64>) -> usize {
        let now = now_ms();
        let mut count = 0;
        for chat in self.list() {
            let parked = chat.is_parked();
            let limit = early_ms.filter(|_| parked).map_or(max_idle_ms, |early| early.min(max_idle_ms));
            let absent = chat.unviewed_since().is_some_and(|since| now - since.max(chat.idle_since()) > limit);
            if !absent || !matches!(chat.status(), Status::Idle | Status::Error) || chat.is_needed() || !self.is_current(&chat) { continue; }
            let Some(gate) = chat.claim_idle_close() else { continue };
            self.close_claimed(&chat, gate, "Closed after being idle with no viewers");
            count += 1;
            if parked && let Some(hook) = self.on_parked.get() { hook(&chat); }
        }
        count
    }

    /// Finish a close that was claimed, and forget the chat.
    fn close_claimed(&self, chat: &Arc<Chat>, gate: Arc<CloseGate>, reason: &str) {
        chat.drop_tools();
        chat.finish_close(gate, reason);
        self.remove(&chat.chat_id);
    }

    /// Whether `chat` is still the one mapped for its chat id and native session.
    fn is_current(&self, chat: &Arc<Chat>) -> bool {
        let Some(held) = self.get(&chat.chat_id) else { return false };
        if !Arc::ptr_eq(&held, chat) { return false; }
        match chat.session_id() {
            Some(session) => session.split_once(':').is_some_and(|(harness, native)| self.live_for(harness, native).is_some_and(|live| Arc::ptr_eq(&live, chat))),
            None => true,
        }
    }

    /// Announce a room on the overview stream. A sidebar learns about a new room from this
    /// row, not from a refetch: without it the room exists and never appears.
    pub fn announce_room(&self, room: serde_json::Value) {
        self.overview.publish(json!({ "type": "room", "room": room }));
    }

    /// Ask every sidebar to read the session list again: a harness's own list changed behind the rows it was given.
    pub fn announce_listing(&self) {
        self.overview.publish(json!({ "type": "snapshot" }));
    }

    /// Tell every page the harness rows it was given have been replaced (`/api/bootstrap` has the new ones).
    pub fn announce_harnesses(&self) {
        self.overview.publish(json!({ "type": "harnesses" }));
    }

    pub fn get(&self, chat_id: &str) -> Option<Arc<Chat>> {
        self.by_id
            .lock()
            .ok()?
            .iter()
            .find(|chat| chat.chat_id == chat_id)
            .cloned()
    }

    /// The chat that already holds a native session, so a second one is never opened.
    pub fn live_for(&self, harness_id: &str, native_id: &str) -> Option<Arc<Chat>> {
        self.by_id
            .lock()
            .ok()?
            .iter()
            .find(|chat| chat.harness_id == harness_id && chat.has_session(native_id))
            .cloned()
    }

    pub fn list(&self) -> Vec<Arc<Chat>> {
        self.by_id
            .lock()
            .map(|chats| chats.clone())
            .unwrap_or_default()
    }

    /// Drop a chat a client closed.
    pub fn remove(&self, chat_id: &str) {
        if let Some(hook) = self.dispose_hook.get() { hook(chat_id); }
        let removed = if let Ok(mut chats) = self.by_id.lock() {
            let before = chats.len();
            chats.retain(|chat| chat.chat_id != chat_id);
            chats.len() != before
        } else {
            false
        };
        // The sidebar's row must learn the chat is gone: without this it keeps the dead
        // `liveChatId` and opening the session asks for a chat that answers 404.
        if removed {
            self.overview.emit_gone(chat_id);
        }
    }
}


impl OverviewSink {
    /// Tell the registry's listener a row may have changed, without publishing a frame.
    fn changed(&self) {
        let hook = self.hook.lock().ok().and_then(|hook| hook.clone());
        if let Some(hook) = hook { hook(); }
    }

    /// One metadata row: a chat's status, title or last activity, with the marks a
    /// sidebar places it by.
    fn emit(&self, chat: &Chat) {
        let mut event = chat.overview_meta();
        let native_id = event["id"].as_str().unwrap_or("").to_string();
        event["type"] = json!("session");
        event["nativeId"] = json!(native_id.split_once(':').map(|(_, native)| native).unwrap_or(""));
        event["workspaceId"] = json!(chat.workspace.id);
        let frame = {
            let Ok(mut next) = self.next.lock() else {
                return;
            };
            *next += 1;
            let frame = Frame::new(*next, event);
            if let Ok(mut log) = self.log.lock() {
                log.push(frame.clone());
                while log.len() > OVERVIEW_LOG {
                    log.remove(0);
                }
            }
            frame
        };
        let _ = self.tx.send(frame);
        self.changed();
    }

    /// One chat leaving the registry: a sidebar drops its row rather than drawing it for ever.
    fn emit_gone(&self, chat_id: &str) {
        let frame = {
            let Ok(mut next) = self.next.lock() else {
                return;
            };
            *next += 1;
            let frame = Frame::new(*next, json!({ "type": "session", "liveChatId": chat_id, "disposed": true }));
            if let Ok(mut log) = self.log.lock() {
                log.push(frame.clone());
                while log.len() > OVERVIEW_LOG {
                    log.remove(0);
                }
            }
            frame
        };
        let _ = self.tx.send(frame);
        self.changed();
    }

    /// One event on the overview stream that names no chat (a room's row, a list to read again).
    fn publish(&self, event: Value) {
        let frame = {
            let Ok(mut next) = self.next.lock() else {
                return;
            };
            *next += 1;
            let frame = Frame::new(*next, event);
            if let Ok(mut log) = self.log.lock() {
                log.push(frame.clone());
                while log.len() > OVERVIEW_LOG {
                    log.remove(0);
                }
            }
            frame
        };
        let _ = self.tx.send(frame);
        self.changed();
    }

    /// Subscribe before reading the log. Reading first leaves a window where a frame
    /// is appended and broadcast between the two, so it is in neither the replay nor
    /// the live receiver and a sidebar silently misses a session. Subscribing first
    /// can only duplicate a frame, and an id tells the two apart, so the duplicates
    /// are dropped here instead of being sent twice or lost.
    fn subscribe(&self, last: Option<u64>) -> (Vec<Frame>, broadcast::Receiver<Frame>, u64) {
        let mut live = self.tx.subscribe();
        let (replay, marker, replayed_through) = {
            let log = self.log.lock().ok();
            let next = self.next.lock().map(|next| *next).unwrap_or(0);
            match log {
                Some(log) => {
                    let oldest = log.first().map(|frame| frame.id).unwrap_or(next + 1);
                    let replayable =
                        last.is_some_and(|last| last <= next && last.saturating_add(1) >= oldest - 1);
                    if replayable {
                        let replay: Vec<Frame> = log
                            .iter()
                            .filter(|frame| last.is_some_and(|last| frame.id > last))
                            .cloned()
                            .collect();
                        let through = replay.last().map(|frame| frame.id).unwrap_or(last.unwrap_or(0));
                        (replay, None, through)
                    } else {
                        (Vec::new(), Some(next), next)
                    }
                }
                None => (Vec::new(), Some(next), next),
            }
        };
        while let Ok(frame) = live.try_recv() {
            if frame.id > replayed_through {
                break;
            }
        }
        (replay, live, marker.unwrap_or(0))
    }
}

/// The last exchange and edit targets of a session, as a hover card reads them.
/// This folds recorded items. It never starts a harness for the preview.
pub fn session_preview(items: &[Value], cwd: &str) -> Value {
    let cut = |text: &str, limit: usize| {
        let text = text.trim();
        if text.chars().count() <= limit { text.to_string() }
        else { text.chars().take(limit - 1).collect::<String>().trim_end().to_string() + "…" }
    };
    let prompts: Vec<usize> = items.iter().enumerate().filter_map(|(at, item)| {
        (item.get("kind").and_then(Value::as_str) == Some("user") && item.get("command").and_then(Value::as_bool) != Some(true)).then_some(at)
    }).collect();
    let last = prompts.last().copied();
    let tail = last.map_or(items, |at| &items[at + 1..]);
    let answer = tail.iter().rev().find(|item| item.get("kind").and_then(Value::as_str) == Some("assistant") && item.get("text").and_then(Value::as_str).is_some_and(|text| !text.trim().is_empty()));
    let model = tail.iter().rev().find(|item| item.get("kind").and_then(Value::as_str) == Some("assistant") && item.get("model").is_some());
    let mut files: Vec<String> = Vec::new();
    for item in items.iter().filter(|item| item.get("kind").and_then(Value::as_str) == Some("tool") && item.get("status").and_then(Value::as_str) != Some("error") && matches!(item.get("category").and_then(Value::as_str), Some("edit" | "write"))) {
        for path in item.get("paths").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str) {
            let inside = std::path::Path::new(path).is_absolute() && std::path::Path::new(path).starts_with(cwd);
            if std::path::Path::new(path).is_absolute() && !inside { continue; }
            let file = if inside { std::path::Path::new(path).strip_prefix(cwd).unwrap_or(std::path::Path::new(path)).to_string_lossy().to_string() } else { path.to_string() };
            if file.is_empty() || file.starts_with("..") { continue; }
            files.retain(|other| other != &file);
            files.push(file);
        }
    }
    json!({
        "prompt": last.and_then(|at| items[at].get("text")).and_then(Value::as_str).map(|text| cut(text,400)),
        "answer": answer.and_then(|item| item.get("text")).and_then(Value::as_str).map(|text| cut(text,1500)),
        "turns": prompts.len(),
        "model": model.and_then(|item| item.get("model")).cloned().unwrap_or(Value::Null),
        "files": files.iter().rev().take(8).rev().collect::<Vec<_>>(),
    })
}


#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use awui_core::workspaces::WorkspaceInfo;

    fn workspace() -> WorkspaceInfo {
        WorkspaceInfo {
            id: "w".to_string(),
            path: "/tmp".to_string(),
            name: "tmp".to_string(), direnv: None,
        }
    }

    #[tokio::test]
    async fn a_picture_belongs_to_the_prompt_it_came_with() {
        let chat = Chats::new().create(&FakeAdapter::default(), workspace());
        let idle = async || while chat.status() != Status::Idle { tokio::time::sleep(std::time::Duration::from_millis(5)).await };
        chat.send("again"); idle().await;
        chat.send_with_images("again", vec![json!({"type":"image","id":"ref","mimeType":"image/png"})]); idle().await;
        let users = chat.items().into_iter().filter(|item| item["kind"] == "user").collect::<Vec<_>>();
        assert_eq!((users[0].get("images"), &users[1]["imageCount"]), (None, &json!(1)), "the first prompt with the same words took it: {users:?}");
    }

    #[tokio::test]
    async fn a_normalizer_patches_the_row_as_it_is_now_without_overwriting_a_newer_output() {
        struct Slow;
        impl crate::normalizer::service::NormalizerTransport for Slow {
            fn post<'a>(&'a self, _request: crate::normalizer::service::TransportRequest) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<crate::normalizer::service::TransportResponse, crate::normalizer::service::TransportError>> + Send + 'a>> {
                Box::pin(async {
                    tokio::time::sleep(std::time::Duration::from_millis(60)).await;
                    Ok(crate::normalizer::service::TransportResponse {
                        status: 200,
                        body: json!({"model":"clef-flash","answers":{"show_test_card":{"type":"noul","noul":0.9},"kind":{"type":"choice","choice":"test","probabilities":{"test":0.94,"command":0.04,"other":0.02}}},"usage":{"input_tokens":10,"output_tokens":2}}).to_string(),
                    })
                })
            }
        }
        let chats = Chats::new();
        let config = crate::normalizer::config::NormalizerConfig {
            enabled: true,
            backend: crate::normalizer::config::NormalizerBackend::LocalClefFlash,
            endpoint: "http://127.0.0.1:8000/v1/systemone".to_string(),
            min_choice: 0.7, min_noul: 0.7, ..Default::default()
        };
        chats.set_normalizer(Arc::new(crate::normalizer::service::NormalizerService::new(Arc::new(move || Some(config.clone())), Arc::new(|| "/home/dev".to_string()), Arc::new(Slow), None, Arc::new(now_ms))));
        let chat = chats.create(&FakeAdapter::default(), workspace());
        chat.send("toolfail");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        let id = loop {
            if let Some(tool) = chat.items().into_iter().find(|item| item.get("status").and_then(Value::as_str) == Some("error")) {
                break tool.get("id").and_then(Value::as_str).unwrap().to_string();
            }
            assert!(std::time::Instant::now() < deadline, "no failed call settled");
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        };
        // A newer row merge must survive an answer that arrives after this change, as in chat.ts's patchTool.
        let row = chat.update_tool(&id, |item| item["output"] = json!("newer output"));
        assert_eq!(row.unwrap()["output"], "newer output");
        loop {
            if let Some(tool) = chat.items().into_iter().find(|item| item.get("decided").is_some()) {
                assert_eq!(tool["toolKind"], "test");
                assert_eq!(tool["output"], "newer output");
                break;
            }
            assert!(std::time::Instant::now() < deadline, "no normalizer decision landed");
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    }

    #[tokio::test]
    async fn a_rejected_prompt_is_never_idle_without_its_reason() {
        let chats = Chats::new();
        let chat = chats.create(&FakeAdapter::default(), workspace());
        chat.mark_running();
        chat.publish_orchestration_event(HarnessEvent::UserMessage { text: "hello".into(), image_count: None, images: Vec::new(), source: None, interjected: false });
        chat.publish_orchestration_event(HarnessEvent::Rejected { message: "No API key found".into() });
        // Between the rejection and the adapter's own notice, a reader waiting for idle already reads the reason.
        assert_eq!(chat.status(), Status::Idle);
        let notices = |chat: &Chat| chat.items().into_iter().filter(|item| item["kind"] == "notice").collect::<Vec<_>>();
        let early = notices(&chat);
        assert_eq!(early.len(), 1);
        assert_eq!((early[0]["level"].as_str(), early[0]["text"].as_str()), (Some("error"), Some("No API key found")));
        assert!(!chat.items().iter().any(|item| item["kind"] == "user"), "the refused prompt's row is taken back");
        // The adapter's notice words the same row: one reason, not two.
        chat.publish_orchestration_event(HarnessEvent::Notice { level: NoticeLevel::Error, text: "Prompt rejected: No API key found".into() });
        let after = notices(&chat);
        assert_eq!(after.len(), 1);
        assert_eq!((after[0]["id"].clone(), after[0]["text"].as_str()), (early[0]["id"].clone(), Some("Prompt rejected: No API key found")));
        // A later, unrelated notice is its own row.
        chat.publish_orchestration_event(HarnessEvent::Notice { level: NoticeLevel::Error, text: "No API key found".into() });
        assert_eq!(notices(&chat).len(), 2);
    }

    #[tokio::test]
    async fn a_queued_step_that_is_refused_or_follows_a_failed_run_is_kept() {
        let chats = Chats::new();
        let chat = chats.create(&FakeAdapter::default(), workspace());
        let (one, two) = (json!({"kind":"send","text":"one"}), json!({"kind":"send","text":"two"}));
        chat.mark_running();
        chat.set_chain(vec![one.clone(), two.clone()], false);
        chat.publish_orchestration_event(HarnessEvent::Fatal { message: "the harness died".into() });
        chat.publish_orchestration_event(HarnessEvent::Settled);
        assert_eq!(chat.chain(), (vec![one.clone(), two.clone()], Some("The run failed".into())));
        // The step went out, and the harness would not take it.
        {
            let mut state = chat.state.lock().unwrap();
            state.status = Status::Running;
            state.chain_paused = None;
            state.chain_sent = Some(state.chain.remove(0));
        }
        chat.publish_orchestration_event(HarnessEvent::Rejected { message: "No API key found".into() });
        chat.publish_orchestration_event(HarnessEvent::Settled);
        assert_eq!(chat.chain(), (vec![one, two], Some("Could not send the next message: No API key found".into())));
    }

    #[tokio::test]
    async fn lifecycle_callbacks_exclude_quiet_and_aborted_runs_but_keep_requests_and_errors() {
        let chats = Arc::new(Chats::new());
        let reported = Arc::new(Mutex::new(Vec::new()));
        let target = Arc::clone(&reported);
        chats.set_lifecycle_hook(Arc::new(move |_chat, event| { target.lock().unwrap().push(event); }));
        let chat = chats.create(&FakeAdapter::default(),workspace());
        chat.publish_orchestration_event(crate::types::HarnessEvent::UserMessage { text:"quiet work".into(),image_count:None,images:Vec::new(),source:None,interjected:false });
        chat.publish_orchestration_event(crate::types::HarnessEvent::AssistantEnd {text:"QUIET".into(),thinking:String::new(),error:None,usage:None});
        chat.publish_orchestration_event(crate::types::HarnessEvent::Settled);
        assert!(!reported.lock().unwrap().iter().any(|event|matches!(event,ChatLifecycle::Done(_))),"QUIET produces no device note");
        chat.abort();
        chat.publish_orchestration_event(crate::types::HarnessEvent::UserMessage { text:"wait".into(), image_count:None, images:Vec::new(), source:None, interjected:false });
        chat.publish_orchestration_event(crate::types::HarnessEvent::Request(crate::types::InteractionRequest { id:"permission".into(),kind:"confirm".into(),title:"Allow this change".into(),message:None,options:None,option_details:None,secret:None,created_at:0 }));
        assert!(reported.lock().unwrap().iter().any(|event|matches!(event,ChatLifecycle::Asked(_))),"human question is news");
        chat.abort();
        chat.publish_orchestration_event(crate::types::HarnessEvent::Settled);
        assert!(!reported.lock().unwrap().iter().any(|event|matches!(event,ChatLifecycle::Done(_))),"stopping an asking run produces no done note");
        chat.dispose("test");
        chat.mark_running();
        chat.publish_orchestration_event(crate::types::HarnessEvent::Notice {level:NoticeLevel::Error,text:"compiler failed".into()});
        chat.publish_orchestration_event(crate::types::HarnessEvent::Settled);
        assert!(!reported.lock().unwrap().iter().any(|event|matches!(event,ChatLifecycle::Failed(_))),"a closed chat sends no error note");
    }

    /// A request is waiting and in the transcript at once: an answer that comes the moment it shows still lands on its row.
    #[tokio::test]
    async fn an_answer_as_fast_as_the_question_lands_on_its_row() {
        let chat = Chats::new().create(&FakeAdapter::default(),workspace());
        for turn in 0..400 {
            let id = format!("ask-{turn}");
            let asker = Arc::clone(&chat);
            let asked = id.clone();
            let asking = std::thread::spawn(move || asker.publish_orchestration_event(crate::types::HarnessEvent::Request(crate::types::InteractionRequest { id:asked,kind:"confirm".into(),title:"Allow".into(),message:None,options:None,option_details:None,secret:None,created_at:0 })));
            while chat.answer(&id,json!({"kind":"confirm","confirmed":true}),None).is_err() { std::hint::spin_loop(); }
            asking.join().unwrap();
            let row = chat.items().into_iter().find(|item|item["request"]["id"]==id.as_str()).expect("the card row");
            assert_eq!(row["outcome"],json!("Approved"),"answer {turn}");
        }
    }

    #[tokio::test]
    async fn completed_and_failed_runs_report_those_events_once() {
        let chats = Arc::new(Chats::new());
        let reported = Arc::new(Mutex::new(Vec::new()));
        let target = Arc::clone(&reported);
        chats.set_lifecycle_hook(Arc::new(move |_chat, event| { target.lock().unwrap().push(event); }));
        let chat = chats.create(&FakeAdapter::default(),workspace());
        chat.send("hello");
        reported.lock().unwrap().clear();
        chat.publish_orchestration_event(crate::types::HarnessEvent::AssistantEnd {text:"hello complete".into(),thinking:String::new(),error:None,usage:None});
        chat.publish_orchestration_event(crate::types::HarnessEvent::Settled);
        assert!(reported.lock().unwrap().iter().any(|event|matches!(event,ChatLifecycle::Done(Some(text)) if text.contains("hello"))),"{:?}",reported.lock().unwrap());
        chat.mark_running();
        chat.publish_orchestration_event(crate::types::HarnessEvent::Fatal {message:"failed model step".into()});
        chat.publish_orchestration_event(crate::types::HarnessEvent::Settled);
        assert!(reported.lock().unwrap().iter().any(|event|matches!(event,ChatLifecycle::Failed(_))),"{:?}",reported.lock().unwrap());
        assert_eq!(reported.lock().unwrap().iter().filter(|event|matches!(event,ChatLifecycle::Done(_))).count(),1);
    }

    /// A harness that replays its sessions, driven by hand: it says only what the test sends.
    struct Replaying {
        name: Option<String>,
        jobs_survive: bool,
        events: Mutex<Option<tokio::sync::mpsc::UnboundedSender<HarnessEvent>>>,
    }
    impl Replaying {
        fn new() -> Self { Self { name: None, jobs_survive: false, events: Mutex::new(None) } }
        fn say(&self, event: HarnessEvent) { self.events.lock().unwrap().as_ref().unwrap().send(event).unwrap(); }
        fn reopen(&self, history: Vec<Value>) -> Arc<Chat> {
            Chats::new().create_with_options(self, workspace(), Some("native"), history, Some(crate::types::OpenChat::default()))
        }
    }
    impl Adapter for Replaying {
        fn id(&self) -> &str { "fake" }
        fn display_name(&self) -> &str { "Fake" }
        fn capabilities(&self) -> Capabilities { Capabilities { jobs_survive_restart: self.jobs_survive, ..Capabilities::default() } }
        fn replays_on_open(&self) -> bool { true }
        fn stored_title(&self, _cwd: &std::path::Path, _native: &str) -> Option<String> { self.name.clone() }
        fn open(&self, _resume: Option<&str>, _cwd: &std::path::Path, _options: crate::types::OpenChat) -> (Box<dyn LiveChat>, tokio::sync::mpsc::UnboundedReceiver<HarnessEvent>) {
            struct Inert;
            impl LiveChat for Inert {
                fn native_id(&self) -> String { "native".into() }
                fn prompt(&self, _text: String, _source: Option<&'static str>) {}
                fn stop(&self) {}
            }
            let (sender, receiver) = tokio::sync::mpsc::unbounded_channel();
            *self.events.lock().unwrap() = Some(sender);
            (Box::new(Inert), receiver)
        }
    }
    async fn soon(check: impl Fn() -> bool) {
        let end = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while !check() {
            assert!(std::time::Instant::now() < end, "condition was not reached");
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
    }
    fn past() -> Vec<Value> {
        vec![json!({"kind":"user","id":"r1","text":"the first question","at":1}), json!({"kind":"assistant","id":"r2","text":"the first answer","at":2})]
    }

    #[tokio::test]
    async fn a_replayed_transcript_goes_above_a_prompt_sent_while_the_chat_started() {
        let adapter = Replaying::new();
        let chat = adapter.reopen(Vec::new());
        assert_eq!(chat.status(), Status::Starting, "nothing to show yet, so the chat says it is starting");
        chat.send("asked early");
        adapter.say(HarnessEvent::History { items: past() });
        adapter.say(HarnessEvent::History { items: past() });
        adapter.say(HarnessEvent::Ready);
        adapter.say(HarnessEvent::AssistantStart { model: None });
        adapter.say(HarnessEvent::AssistantDelta { field: crate::types::DeltaField::Text, delta: "the late answer".into() });
        soon(|| chat.items().iter().any(|item| item["text"] == "the late answer")).await;
        let said: Vec<String> = chat.items().iter().filter_map(|item| item["text"].as_str().map(str::to_string)).collect();
        assert_eq!(said, ["the first question", "the first answer", "asked early", "the late answer"]);
        assert_eq!(chat.status(), Status::Running, "the harness coming up does not end the prompt it was sent");
        assert_eq!(chat.title(), "the first question");
        adapter.say(HarnessEvent::Settled);
        soon(|| chat.status() == Status::Idle).await;
    }

    /// A harness that names its session only in its events, as Hermes does once its handshake answers.
    #[derive(Default)]
    struct Unnamed { opened: Mutex<Vec<tokio::sync::mpsc::UnboundedSender<HarnessEvent>>> }
    impl Unnamed {
        fn say(&self, at: usize, event: HarnessEvent) { self.opened.lock().unwrap()[at].send(event).unwrap(); }
    }
    impl Adapter for Unnamed {
        fn id(&self) -> &str { "fake" }
        fn display_name(&self) -> &str { "Fake" }
        fn capabilities(&self) -> Capabilities { Capabilities::default() }
        fn open(&self, _resume: Option<&str>, _cwd: &std::path::Path, _options: crate::types::OpenChat) -> (Box<dyn LiveChat>, tokio::sync::mpsc::UnboundedReceiver<HarnessEvent>) {
            let (sender, receiver) = tokio::sync::mpsc::unbounded_channel();
            self.opened.lock().unwrap().push(sender.clone());
            (Box::new(crate::types::DeadChat { message: String::new(), events: sender }), receiver)
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_session_opened_twice_while_its_harness_starts_is_one_chat() {
        let (chats, adapter) = (Arc::new(Chats::new()), Unnamed::default());
        chats.set_self();
        let open = |native: &str| chats.attach_or_create(&adapter, workspace(), native, past(), Some(crate::types::OpenChat::default()));
        let (first, created) = open("saved");
        assert!(created);
        assert_eq!((first.status(), first.session_id().as_deref()), (Status::Starting, Some("fake:saved")));
        let (again, created) = open("saved");
        assert!(!created && Arc::ptr_eq(&first, &again), "the second open joins the first");
        // A start that failed never owned the session, so the next open tries again.
        adapter.say(0, HarnessEvent::Settled);
        soon(|| first.session_id().is_none()).await;
        let (retried, created) = open("saved");
        assert!(created && !Arc::ptr_eq(&first, &retried));
        adapter.say(1, HarnessEvent::Session { native_id: "saved".into() });
        adapter.say(1, HarnessEvent::Ready);
        soon(|| retried.status() == Status::Idle).await;
        assert_eq!(retried.session_id().as_deref(), Some("fake:saved"));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_chat_named_as_a_session_open_elsewhere_closes() {
        let (chats, adapter) = (Arc::new(Chats::new()), Unnamed::default());
        chats.set_self();
        let open = |native: &str| chats.attach_or_create(&adapter, workspace(), native, past(), Some(crate::types::OpenChat::default())).0;
        let owner = open("tip");
        adapter.say(0, HarnessEvent::Session { native_id: "tip".into() });
        // An older id of the same session: the harness answers with the one it became.
        let late = open("root");
        adapter.say(1, HarnessEvent::Session { native_id: "tip".into() });
        soon(|| late.status() == Status::Disposed && chats.list().len() == 1).await;
        assert!(Arc::ptr_eq(&chats.live_for("fake", "tip").unwrap(), &owner));
        assert_ne!(owner.status(), Status::Disposed);
    }

    #[tokio::test]
    async fn a_stop_is_over_when_the_harness_says_so() {
        let adapter = Replaying::new();
        let chat = adapter.reopen(Vec::new());
        adapter.say(HarnessEvent::Ready);
        soon(|| chat.status() == Status::Idle).await;
        chat.send("first");
        adapter.say(HarnessEvent::AssistantDelta { field: crate::types::DeltaField::Text, delta: "one".into() });
        soon(|| chat.items().iter().any(|item| item["text"] == "one")).await;
        chat.abort();
        assert_eq!(chat.snapshot()["status"], "stopping");
        assert_eq!(chat.send_mode("second", "prompt").await, Err((409, "busy")), "nothing is sent into a run that has not ended");
        // What the run still says belongs to it.
        adapter.say(HarnessEvent::AssistantDelta { field: crate::types::DeltaField::Text, delta: " two".into() });
        soon(|| chat.items().iter().any(|item| item["text"] == "one two")).await;
        assert_eq!(chat.status(), Status::Stopping);
        adapter.say(HarnessEvent::Settled);
        chat.stopped().await;
        assert_eq!(chat.status(), Status::Idle);
        let reply = chat.items().into_iter().find(|item| item["kind"] == "assistant").unwrap();
        assert_eq!((&reply["error"], &reply["streaming"]), (&json!("Stopped"), &json!(false)));
        // A last word after that opens no reply of its own.
        adapter.say(HarnessEvent::AssistantEnd { text: "one two three".into(), thinking: String::new(), error: Some("Stopped".into()), usage: None });
        adapter.say(HarnessEvent::Title { title: "read".into() });
        soon(|| chat.title() == "read").await;
        assert_eq!(chat.items().iter().filter(|item| item["kind"] == "assistant").count(), 1);
    }

    #[tokio::test]
    async fn a_compaction_stopped_between_runs_ends_with_the_compaction() {
        let adapter = Replaying::new();
        let chat = adapter.reopen(Vec::new());
        adapter.say(HarnessEvent::Ready);
        soon(|| chat.status() == Status::Idle).await;
        adapter.say(HarnessEvent::Compacting { active: true });
        soon(|| chat.status() == Status::Compacting).await;
        chat.abort();
        assert_eq!(chat.status(), Status::Stopping);
        adapter.say(HarnessEvent::Compacting { active: false });
        soon(|| chat.status() == Status::Idle).await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_stop_the_harness_never_confirms_ends_by_itself() {
        let chat = Chats::new().create(&FakeAdapter::default(), workspace());
        chat.send("stopstuck");
        while !chat.items().iter().any(|item| item["kind"] == "tool") { tokio::time::sleep(std::time::Duration::from_millis(10)).await; }
        chat.abort();
        tokio::time::sleep(SETTLE_TIMEOUT - std::time::Duration::from_secs(1)).await;
        assert_eq!(chat.status(), Status::Stopping);
        assert_eq!(chat.items().iter().find(|item| item["kind"] == "tool").unwrap()["status"], "running");
        tokio::time::timeout(std::time::Duration::from_secs(5), chat.stopped()).await.expect("the chat calls the run over");
        assert_eq!(chat.status(), Status::Idle);
        assert_eq!(chat.items().iter().find(|item| item["kind"] == "tool").unwrap()["unfinished"], true);
    }

    #[tokio::test]
    async fn stop_and_send_waits_for_the_stop() {
        let chat = Chats::new().create(&FakeAdapter::default(), workspace());
        chat.send("slow please");
        soon(|| chat.items().iter().any(|item| item["kind"] == "assistant")).await;
        chat.send_mode("hello", "stopAndSend").await.unwrap();
        soon(|| chat.status() == Status::Idle).await;
        let rows: Vec<_> = chat.items().iter().filter(|item| matches!(item["kind"].as_str(), Some("user" | "assistant"))).map(|item| (item["kind"].clone(), item["error"].clone())).collect();
        assert_eq!(rows, [(json!("user"), Value::Null), (json!("assistant"), json!("Stopped")), (json!("user"), Value::Null), (json!("assistant"), Value::Null)]);
    }

    #[tokio::test]
    async fn a_stopped_replys_last_words_never_open_the_next_answer() {
        let adapter = Replaying::new();
        let chat = adapter.reopen(Vec::new());
        adapter.say(HarnessEvent::Ready);
        soon(|| chat.status() == Status::Idle).await;
        let text = |delta: &str| HarnessEvent::AssistantDelta { field: crate::types::DeltaField::Text, delta: delta.into() };
        chat.send("first");
        adapter.say(HarnessEvent::AssistantStart { model: None });
        adapter.say(text("one "));
        soon(|| chat.items().iter().any(|item| item["text"] == "one ")).await;
        // Nothing is awaited from here on, so the pump has read none of these when the next prompt goes out.
        adapter.say(text("stale "));
        adapter.say(text("words "));
        chat.abort();
        chat.send("second");
        adapter.say(HarnessEvent::AssistantStart { model: None });
        adapter.say(text("two"));
        adapter.say(HarnessEvent::Settled);
        soon(|| chat.status() == Status::Idle).await;
        let said: Vec<String> = chat.items().iter().filter(|item| item["kind"] == "assistant").filter_map(|item| item["text"].as_str().map(str::to_string)).collect();
        assert_eq!(said, ["one ", "two"]);
    }

    #[tokio::test]
    async fn a_reopened_chat_is_idle_once_its_harness_is_up() {
        let adapter = Replaying::new();
        let chat = adapter.reopen(Vec::new());
        adapter.say(HarnessEvent::History { items: past() });
        adapter.say(HarnessEvent::Ready);
        soon(|| chat.status() == Status::Idle).await;
        assert_eq!(chat.items().len(), 2);
    }

    #[tokio::test]
    async fn a_reopened_chat_takes_the_stores_title_else_its_first_prompt() {
        let mut later = past();
        later.push(json!({"kind":"user","id":"r3","text":"a later question","at":3}));
        assert_eq!(Replaying::new().reopen(later.clone()).title(), "the first question");
        let named = Replaying { name: Some("What it is called".into()), ..Replaying::new() };
        assert_eq!(named.reopen(later.clone()).title(), "What it is called");
        let blank = Replaying { name: Some("  ".into()), ..Replaying::new() };
        assert_eq!(blank.reopen(later).title(), "the first question");
    }

    #[tokio::test]
    async fn a_stored_running_job_is_stopped_unless_its_harness_keeps_it() {
        let call = vec![json!({"kind":"tool","id":"t1","name":"bash","jobs":[{"id":"j1","status":"running"},{"id":"j2","status":"completed"}],
            "subagents":{"background":true,"runs":[{"id":"a","status":"running","activity":["read"]},{"id":"0","ref":"run-1","status":"running"}]}})];
        let jobs = |chat: &Chat| chat.items()[0]["jobs"].clone();
        let reopened = Replaying::new().reopen(call.clone());
        // Its agents went the same way, but for one that is a process of its own.
        assert_eq!(reopened.items()[0]["subagents"]["runs"], json!([{"id":"a","status":"stopped"},{"id":"0","ref":"run-1","status":"running"}]));
        let stopped = jobs(&reopened);
        assert_eq!((stopped[0]["status"].as_str(), stopped[1]["status"].as_str()), (Some("stopped"), Some("completed")));
        assert!(stopped[0]["endedAt"].is_i64());
        let kept = Replaying { jobs_survive: true, ..Replaying::new() };
        assert_eq!(jobs(&kept.reopen(call))[0]["status"], "running");
    }

    #[tokio::test]
    async fn fatal_harness_events_publish_error_status_and_notification() {
        struct Failed;
        impl Adapter for Failed {
            fn id(&self) -> &str {"fake"}
            fn display_name(&self) -> &str {"Fake"}
            fn capabilities(&self)->Capabilities{Capabilities::default()}
            fn open(&self, _resume:Option<&str>, _cwd:&std::path::Path, _options:crate::types::OpenChat)->(Box<dyn LiveChat>,tokio::sync::mpsc::UnboundedReceiver<HarnessEvent>) {
                let (sender, receiver) = tokio::sync::mpsc::unbounded_channel();
                sender.send(HarnessEvent::Fatal {message:"model failed".into()}).unwrap();
                sender.send(HarnessEvent::Settled).unwrap();
                struct Inert;
                impl LiveChat for Inert {
                    fn native_id(&self)->String{"fail-native".into()}
                    fn prompt(&self,_text:String,_source:Option<&'static str>){}
                    fn stop(&self){}
                }
                (Box::new(Inert), receiver)
            }
        }
        let chats=Arc::new(Chats::new());
        let target=Arc::new(Mutex::new(Vec::new()));
        let seen=Arc::clone(&target);
        chats.set_lifecycle_hook(Arc::new(move |_chat,event| {seen.lock().unwrap().push(event);}));
        let chat=chats.create(&Failed,workspace());
        let deadline=std::time::Instant::now()+std::time::Duration::from_secs(3);
        while !target.lock().unwrap().iter().any(|event|matches!(event,ChatLifecycle::Failed(_))) {
            assert!(deadline.elapsed()<std::time::Duration::from_secs(3),"{:?}; status={:?}",target.lock().unwrap(),chat.status());
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        assert_eq!(chat.status(),Status::Error);
    }
    #[tokio::test]
    async fn a_prompt_stopped_before_its_echo_stays_one_row() {
        let chats = Chats::new();
        let chat = chats.create(&FakeAdapter::default(), workspace());
        chat.seed(Vec::new());
        let echo = |text: &str| HarnessEvent::UserMessage { text: text.to_string(), image_count: None, images: Vec::new(), source: None, interjected: false };
        {
            let mut state = chat.state.lock().unwrap();
            state.items.push(json!({ "kind": "user", "id": "mine", "text": "a long story" }));
            state.expected_echo = Some(("mine".to_string(), "a long story".to_string()));
        }
        // The stop settles the run before the harness has said it took the prompt.
        chat.apply(HarnessEvent::Settled);
        chat.apply(echo("a long story"));
        let said = |chat: &Chat| chat.items().iter().filter(|item| item["kind"] == "user").count();
        assert_eq!(said(&chat), 1, "the late echo is that prompt's own");
        chat.apply(HarnessEvent::Settled);
        chat.apply(echo("a long story"));
        assert_eq!(said(&chat), 2, "one prompt answers to one echo");
        chat.dispose("test");
    }

    fn row(chat: &Chat, id: &str) -> Value { chat.items().into_iter().find(|item| item["id"] == id).unwrap_or(Value::Null) }
    fn open_call(id: &str, name: &str, args: Value) -> HarnessEvent { HarnessEvent::ToolStart { tool_call_id: id.into(), name: name.into(), args } }

    #[tokio::test]
    async fn whole_output_reports_replace_what_a_call_has_shown() {
        let chat = Replaying::new().reopen(Vec::new());
        chat.apply(open_call("c1", "bash", json!({ "command": "make" })));
        assert_eq!(row(&chat, "c1")["toolKind"], "command", "the family is known from the start");
        for output in ["one\n", "one\ntwo\n", "one\ntwo\n"] {
            chat.apply(HarnessEvent::ToolOutput { tool_call_id: "c1".into(), output: output.into(), details: None });
            assert_eq!(row(&chat, "c1")["output"], output);
        }
        // A redrawn terminal line is not an addition to the one before it.
        chat.apply(HarnessEvent::ToolOutput { tool_call_id: "c1".into(), output: "50%".into(), details: None });
        assert_eq!(row(&chat, "c1")["output"], "50%");
    }

    #[tokio::test]
    async fn a_run_that_ends_leaves_no_row_open() {
        for end in [HarnessEvent::Settled, HarnessEvent::Fatal { message: "gone".into() }] {
            let chat = Replaying::new().reopen(Vec::new());
            chat.apply(open_call("c1", "bash", json!({ "command": "make" })));
            chat.apply(HarnessEvent::AssistantStart { model: None });
            chat.apply(HarnessEvent::AssistantDelta { field: crate::types::DeltaField::Text, delta: "half".into() });
            chat.apply(end);
            assert_ne!(row(&chat, "c1")["status"], "running");
            assert!(chat.items().iter().all(|item| item["streaming"] != true), "{:?}", chat.items());
        }
    }

    #[tokio::test]
    async fn a_run_is_found_from_a_live_row_and_from_a_reopened_one() {
        let stored = json!({ "kind": "tool", "id": "t:call-9", "name": "task", "status": "done", "subagents": { "runs": [{ "id": "Scout", "agent": "scout", "status": "done" }] } });
        let chat = Replaying::new().reopen(vec![stored]);
        for id in ["t:call-9", "call-9"] { assert_eq!(chat.subagent_transcript(id, "Scout").expect("the run").0["agent"], "scout"); }
        assert!(chat.subagent_transcript("t:call-9", "Other").is_none());
    }

    #[tokio::test]
    async fn a_steer_echo_is_one_inline_interjection_not_another_prompt() {
        let chats = Chats::new();
        let chat = chats.create(&FakeAdapter::default(), workspace());
        chat.send("hold please");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        while chat.items().iter().filter(|item| item.get("kind").and_then(Value::as_str) == Some("user")).count() < 1 && std::time::Instant::now() < deadline { tokio::time::sleep(std::time::Duration::from_millis(5)).await; }
        chat.apply(HarnessEvent::UserMessage { text: "use the other file".to_string(), image_count: None, images: Vec::new(), source: None, interjected: true });
        let users: Vec<Value> = chat.items().into_iter().filter(|item| item.get("kind").and_then(Value::as_str) == Some("user")).collect();
        assert_eq!(users.iter().filter_map(|item| item.get("text").and_then(Value::as_str)).collect::<Vec<_>>(), vec!["hold please", "use the other file"]);
        assert_eq!(users[1]["interjected"], true);
        chat.dispose("test");
    }

    #[tokio::test(start_paused = true)]
    async fn a_stream_a_page_is_dropping_is_not_a_second_viewer() {
        let chat = Chats::new().create(&FakeAdapter::default(), workspace());
        let clock = async |ms: u64| for _ in 0..ms / 500 { tokio::time::sleep(std::time::Duration::from_millis(500)).await; chat.note_viewers(); };
        let told = || chat.snapshot()["viewers"].clone();
        let old = chat.subscribe(None);
        chat.note_viewers();
        clock(1_000).await;
        let page = chat.subscribe(None);
        chat.note_viewers();
        clock(5_000).await;
        assert_eq!(told(), 0, "two streams are open, and nothing is said yet");
        drop(old);
        clock(7_000).await;
        assert_eq!(told(), 1);
        let other = chat.subscribe(None);
        chat.note_viewers();
        clock(7_000).await;
        assert_eq!(told(), 2, "one that stays is a viewer");
        drop((page, other));
    }

    #[tokio::test]
    async fn a_viewer_that_joins_while_events_arrive_gets_each_one_once() {
        let chats = Chats::new();
        let chat = chats.create(&FakeAdapter::default(), workspace());
        std::thread::scope(|scope| {
            let writer = scope.spawn(|| for at in 0..3_000 { chat.publish(json!({ "type": "tick", "at": at })); });
            while !writer.is_finished() {
                let from = chat.last_event_id();
                let (replay, mut live, resumable) = chat.subscribe(Some(from));
                if !resumable { continue; }
                let last = replay.last().map_or(from, |frame| frame.id);
                if let Ok(frame) = live.try_recv() { assert_eq!(frame.id, last + 1, "the first live frame follows the replay"); }
            }
        });
    }

    #[tokio::test]
    async fn large_stream_delta_frames_are_identical_across_receivers_and_replay() {
        let chats = Chats::new();
        let chat = chats.create(&FakeAdapter::default(), workspace());
        chat.seed(Vec::new());
        {
            let mut state = chat.state.lock().unwrap();
            state.status = Status::Running;
            state.next_item = 1;
            state.stream_item = Some(0);
            state.items.push(json!({ "kind": "assistant", "id": "large", "text": "prefix", "thinking": "", "streaming": true }));
        }
        chat.publish(json!({ "type": "item", "item": { "kind": "assistant", "id": "large" } }));
        let mut subscribers: Vec<_> = (0..5).map(|_| chat.subscribe(None).1).collect();
        let mut ids = Vec::new();
        for _ in 0..20 {
            chat.apply(HarnessEvent::AssistantDelta { field: crate::types::DeltaField::Text, delta: "d".repeat(100 * 1024) });
            let mut shared: Option<Frame> = None;
            for subscriber in &mut subscribers {
                let frame = subscriber.try_recv().unwrap();
                ids.push(frame.id);
                std::hint::black_box(frame.bytes());
                assert_eq!(frame.event(), &json!({ "type": "delta", "itemId": "large", "field": "text", "append": "d".repeat(100 * 1024) }));
                if let Some(shared) = &shared {
                    assert!(std::ptr::eq(frame.event(), shared.event()) && Arc::ptr_eq(&frame.bytes, &shared.bytes), "every receiver shares one event and byte allocation");
                } else {
                    shared = Some(frame);
                }
            }
        }
        assert!(ids.chunks(5).all(|window| window.iter().all(|id| *id == window[0])), "one event goes to every subscriber before the next delta");
        assert_eq!(chat.state.lock().unwrap().items[0]["text"].as_str().unwrap().len(), 6 + 20 * 100 * 1024);
        let (replay, _, _) = chat.subscribe(Some(1));
        assert_eq!(replay.len(), 20, "the replay keeps one small delta per chunk, never the growing body");
        for (at, frame) in replay.iter().enumerate() {
            assert_eq!(frame.id, at as u64 + 2);
            let replayed = replay[at].clone();
            assert!(Arc::ptr_eq(&frame.bytes, &replayed.bytes), "replay shares the same serialized allocation");
            let bytes = frame.bytes();
            let text = std::str::from_utf8(&bytes).unwrap();
            assert!(text.starts_with(&format!("id: {}\nevent: chat\ndata: ", at + 2)) && text.ends_with("\n\n"));
            assert!(!text.contains(&format!("\"text\":\"{}\"", "x".repeat(100))));
            assert!(frame.bytes().len() < 103_000, "the complete SSE frame, not a transcript clone");
        }
        assert_eq!(chat.items(), chat.snapshot()["items"].as_array().unwrap().as_slice());
        let snapshot = chat.snapshot_json();
        assert_eq!(serde_json::from_str::<Value>(snapshot.get()).unwrap(), chat.snapshot(), "borrowed JSON keeps the snapshot's wire shape");
        let expected = ["chatId", "harnessId", "sessionId", "workspace", "title", "status", "runStartedAt", "items", "queue", "pending", "config", "capabilities", "extensionStatus", "context", "delegated", "lineage", "contextHistory", "usage", "todos", "checkpoints", "chain", "chainPaused", "continueAt", "viewers", "generation", "lastEventId", "limitedAccounts"];
        let positions = expected.map(|key| snapshot.get().find(&format!("\"{key}\":")).unwrap_or_else(|| panic!("{key} is in the wire snapshot")));
        assert!(positions.windows(2).all(|pair| pair[0] < pair[1]), "top-level field order stays identical");
    }
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn dispose_releases_the_state_lock_while_the_harness_stops() {
        // stop() waits until a reader has returned items(); holding the state lock across stop() deadlocks.
        struct SlowStop { done: Arc<(Mutex<bool>, std::sync::Condvar)> }
        impl LiveChat for SlowStop {
            fn native_id(&self) -> String { "slow-stop".into() }
            fn prompt(&self, _: String, _: Option<&'static str>) {}
            fn stop(&self) {
                let (lock, wake) = &*self.done;
                let mut done = lock.lock().unwrap();
                while !*done { done = wake.wait(done).unwrap(); }
            }
        }
        struct SlowAdapter { done: Arc<(Mutex<bool>, std::sync::Condvar)> }
        impl Adapter for SlowAdapter {
            fn id(&self) -> &str { "slow" }
            fn display_name(&self) -> &str { "Slow" }
            fn capabilities(&self) -> crate::types::Capabilities { Default::default() }
            fn open(&self, _: Option<&str>, _: &std::path::Path, _: crate::types::OpenChat) -> (Box<dyn LiveChat>, tokio::sync::mpsc::UnboundedReceiver<HarnessEvent>) {
                (Box::new(SlowStop { done: Arc::clone(&self.done) }), tokio::sync::mpsc::unbounded_channel().1)
            }
        }
        let done = Arc::new((Mutex::new(false), std::sync::Condvar::new()));
        let chat = Chats::new().create(&SlowAdapter { done: Arc::clone(&done) }, workspace());
        chat.state.lock().unwrap().items.push(json!({"kind": "assistant", "id": "a", "text": "kept"}));
        let reader = Arc::clone(&chat);
        let signal = Arc::clone(&done);
        let read = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(30));
            let result = (reader.items().len(), reader.status());
            *signal.0.lock().unwrap() = true;
            signal.1.notify_all();
            result
        });
        chat.dispose("test");
        let (count, status) = read.join().unwrap();
        assert_eq!(count, 1);
        assert_eq!(status, Status::Disposed);
    }
    #[tokio::test]
    async fn session_and_usage_metadata_do_not_build_the_transcript() {
        let chats = Chats::new();
        let chat = chats.create(&FakeAdapter::default(), workspace());
        chat.send("hello");
        while chat.status() == Status::Running {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        let row = chat.session_meta();
        assert_eq!(row["status"], "idle");
        assert!(row.get("items").is_none());
        chat.state.lock().unwrap().usage = Some(json!({ "model": "harness/model", "output": 1 }));
        let usage = chat.usage_meta().unwrap();
        assert_eq!(usage["model"], usage["usage"]["model"], "the harness's own model wins over config");
        assert!(usage.get("items").is_none());
    }


    #[tokio::test]
    async fn tool_output_is_a_delta_but_details_keep_the_whole_item_event() {
        let chats = Chats::new();
        let chat = chats.create(&FakeAdapter::default(), workspace());
        let (_, mut live, _) = chat.subscribe(None);
        chat.apply(HarnessEvent::ToolStart { tool_call_id: "call-1".into(), name: "read".into(), args: json!({ "path": "/tmp/a" }) });
        let _ = live.try_recv().unwrap();
        chat.apply(HarnessEvent::ToolUpdate { tool_call_id: "call-1".into(), output: "part".into(), details: None });
        let frame = live.try_recv().unwrap();
        assert_eq!(frame.event(), &json!({ "type": "delta", "itemId": "call-1", "field": "output", "append": "part" }));
        chat.apply(HarnessEvent::ToolUpdate { tool_call_id: "call-1".into(), output: " two".into(), details: Some(json!({ "runs": [] })) });
        let frame = live.try_recv().unwrap();
        assert_eq!(frame.event()["type"], "item");
        assert_eq!(frame.event()["item"]["output"], "part two");
        assert_eq!(chat.items()[0]["output"], "part two");
    }

    #[test]
    fn bound_text_keeps_the_head_and_tail_and_says_it_cut() {
        let short = bound_text("hello", 16_000);
        assert_eq!(short, ("hello".to_string(), false));
        let long = "x".repeat(20_000);
        let (text, truncated) = bound_text(long.as_str(), 16_000);
        assert!(truncated, "past the cap the text is marked as cut");
        let omitted = 20_000 - ((16_000 - 40) / 2) * 2;
        assert!(
            text.contains(&format!("…[{omitted} chars omitted]…")),
            "the marker names how much went: {text:?}"
        );
        assert_eq!(text.chars().filter(|c| *c == 'x').count(), 20_000 - omitted);
    }

    #[test]
    fn arguments_are_pretty_json_and_bounded() {
        let args = json!({ "path": "README.md" });
        assert_eq!(stringify_args(&args), "{\n  \"path\": \"README.md\"\n}");
        // A caller that passes a string keeps it as it is, not as a JSON string.
        assert_eq!(stringify_args(&json!("raw text")), "raw text");
        let heavy = json!({ "code": "y".repeat(9_000) });
        assert!(stringify_args(&heavy).chars().count() < 4_100);
    }

    /// The log as the window's boundary cases need it: kept frames `oldest..=next`.
    fn log_with(oldest: u64, next: u64) -> Log {
        Log {
            frames: (oldest..=next)
                .map(|id| Frame::new(id, json!({ "type": "status" })))
                .collect(),
            next,
        }
    }

    #[test]
    fn a_cursor_is_resumable_only_inside_the_replay_window() {
        let log = log_with(100, 105);
        assert!(
            in_window(&log, 99),
            "one before the oldest has seen everything the log dropped"
        );
        assert!(in_window(&log, 102));
        assert!(
            in_window(&log, 105),
            "the newest event is a place a stream can resume from"
        );
        assert!(
            !in_window(&log, 98),
            "older than the window: the frames after it are gone"
        );
        assert!(
            !in_window(&log, 106),
            "a future id claims an event that does not exist"
        );
        // An empty log has nothing to replay, so only the newest id (0) is inside.
        let empty = log_with(1, 0);
        assert!(in_window(&empty, 0));
        assert!(!in_window(&empty, 1));
    }

    #[tokio::test]
    async fn an_overview_cursor_outside_the_window_requests_a_snapshot() {
        let chats = Chats::new();
        let _chat = chats.create(&FakeAdapter::default(), workspace());

        let (_, _, marker) = chats.subscribe_overview(Some(1));
        assert_eq!(marker, 0, "the newest overview id needs no snapshot");
        assert_eq!(marker, 0, "one before the oldest kept id has seen every dropped frame");
        let (_, _, marker) = chats.subscribe_overview(Some(1_000));
        assert_eq!(marker, 1, "a future id needs a fresh list snapshot");
    }

    #[tokio::test]
    async fn a_named_native_session_is_stored_when_the_chat_is_created() {
        let chats = Chats::new();
        let chat = chats.create_with(&FakeAdapter::default(),workspace(),Some("native-origin"),Vec::new());
        assert_eq!(chat.session_id().as_deref(),Some("fake:native-origin"));
    }

    #[tokio::test]
    async fn an_adapter_config_patch_cannot_drop_the_rest_of_the_catalog() {
        let chats = Chats::new();
        let chat = chats.create(&FakeAdapter::default(),workspace());
        chat.apply(HarnessEvent::Config { config: json!({"model":"fake/another"}) });
        let config = chat.config_json();
        assert_eq!(config["model"],json!("fake/another"));
        assert!(!config["models"].as_array().unwrap().is_empty());
        assert_eq!(config["thinkingLevels"],json!(crate::fake::fake_thinking_levels()));
        assert_eq!(config["permissionMode"],json!("default"));
    }

    #[test]
    fn a_timestamp_carries_its_milliseconds() {
        // 2026-12-06T16:34:54.501Z, the shape every row and event sends.
        assert_eq!(iso_of(1_796_574_894_501), "2026-12-06T16:34:54.501Z");
        assert!(iso_of(1_796_574_894_000).ends_with(".000Z"));
        assert_ne!(
            iso_of(1_796_574_894_001),
            iso_of(1_796_574_894_002),
            "two chats opened in one second are ordered by their milliseconds"
        );
    }

    #[tokio::test]
    async fn a_todo_run_puts_the_harness_list_in_the_snapshot() {
        let chats = Chats::new();
        let chat = chats.create(&FakeAdapter::default(), workspace());
        chat.send("make a todo list");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        let mut todos = Vec::new();
        while std::time::Instant::now() < deadline {
            let snapshot = chat.snapshot();
            todos = snapshot
                .get("todos")
                .and_then(|todos| todos.as_array())
                .map(|rows| rows.iter().filter_map(|row| row.get("text").and_then(|t| t.as_str()).map(str::to_string)).collect())
                .unwrap_or_default();
            if !todos.is_empty() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        assert_eq!(
            todos,
            vec!["Read the code".to_string(), "Ship the change".to_string(), "Run the tests".to_string()],
            "the chat carries the list the harness wrote"
        );
        // The list is a reading at the run's end, as the reference's `getTodos` is: the prompt
        // writes no todo tool row of its own.
        assert!(
            !chat
                .items()
                .iter()
                .any(|item| item.get("name").and_then(|n| n.as_str()) == Some("todo_write")),
            "a todo reading is not a tool call"
        );
    }

    #[tokio::test]
    async fn a_plan_call_puts_its_plan_on_the_item() {
        let chats = Chats::new();
        let chat = chats.create(&FakeAdapter::default(), workspace());
        chat.send("planned");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while chat.status() == Status::Running && std::time::Instant::now() < deadline {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        let plan = chat
            .items()
            .into_iter()
            .find_map(|item| item.get("plan").and_then(|plan| plan.as_str()).map(str::to_string))
            .expect("the plan call carries its plan");
        assert!(plan.starts_with("## Plan"), "{plan}");
        assert!(plan.contains("Run the suite"), "{plan}");
        // The reference fake's own ten steps, which the browser test asserts on by name.
        assert!(plan.contains("Split the handler") && plan.contains("Tell the user"), "{plan}");
    }

    #[tokio::test]
    async fn an_edit_call_puts_its_diff_on_the_item() {
        let chats = Chats::new();
        let chat = chats.create(&FakeAdapter::default(), workspace());
        chat.send("showcase");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while chat.status() == Status::Running && std::time::Instant::now() < deadline {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        let edit = chat
            .items()
            .into_iter()
            .find(|item| item.get("name").and_then(|n| n.as_str()) == Some("edit"))
            .expect("the showcase's edit call");
        let diff = edit.get("diff").unwrap_or_else(|| panic!("the edit carries a diff: {edit}"));
        // The showcase's edit replaces two of the file's three lines and adds one.
        assert_eq!(diff["added"], 3, "{diff}");
        assert_eq!(diff["removed"], 2, "{diff}");
        assert!(diff["lines"].as_array().is_some_and(|rows| !rows.is_empty()));
        // A read changes nothing, so it carries no diff.
        let read = chat
            .items()
            .into_iter()
            .find(|item| item.get("name").and_then(|n| n.as_str()) == Some("read"))
            .expect("the showcase's read call");
        assert!(read.get("diff").is_none(), "{read}");
    }

    #[tokio::test]
    async fn a_call_that_starts_a_job_puts_it_on_the_item() {
        let chats = Chats::new();
        let chat = chats.create(&FakeAdapter::default(), workspace());
        chat.send("bgjob please");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while chat.status() == Status::Running && std::time::Instant::now() < deadline {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        let jobs: Vec<_> = chat
            .items()
            .into_iter()
            .filter(|item| item.get("kind").and_then(|k| k.as_str()) == Some("tool"))
            .filter_map(|item| item.get("jobs").cloned())
            .collect();
        assert_eq!(jobs.len(), 2, "both the spawn and the wait carry jobs: {jobs:?}");
        // The spawn's own shell row, as the harness described it; the wait's report then
        // reaches it too, so the command and the wait draw one state.
        assert_eq!(jobs[0][0]["id"], "bg_1");
        assert_eq!(jobs[0][0]["kind"], "shell");
        assert_eq!(jobs[0][0]["status"], "done");
        assert_eq!(jobs[0][0]["title"], "Running the e2e suite");
        // The wait's row, its widget and how long it took.
        assert_eq!(jobs[1][0]["id"], "bg_1");
        assert_eq!(jobs[1][0]["status"], "done");
        assert!(jobs[1][0]["widget"]["blocks"].is_array(), "{jobs:?}");
        assert_eq!(jobs[1][0]["durationMs"], 4200);
    }

    fn ask(chat: &Chat, id: &str) {
        chat.publish_orchestration_event(crate::types::HarnessEvent::Request(crate::types::InteractionRequest { id: id.into(), kind: "confirm".into(), title: "Allow".into(), message: None, options: None, option_details: None, secret: None, created_at: 0 }));
    }

    #[tokio::test]
    async fn idle_request_survives_reap_and_is_answerable() {
        let chats = Chats::new();
        let chat = chats.create(&FakeAdapter::default(), workspace());
        ask(&chat, "req-1");
        assert_eq!(chat.status(), Status::Idle);
        std::thread::sleep(std::time::Duration::from_millis(5));
        assert_eq!(chats.reap_idle(1), 0, "a chat waiting on an answer is kept");
        assert!(chat.answer("req-1", json!({"kind":"confirm","confirmed":true}), None).is_ok());
        std::thread::sleep(std::time::Duration::from_millis(5));
        assert_eq!(chats.reap_idle(1), 1, "once answered it is reaped");
    }

    #[tokio::test]
    async fn each_deferred_work_kind_vetoes_reap() {
        let kinds: Vec<(&str, Box<dyn Fn(&Chat)>)> = vec![
            ("queue", Box::new(|chat| { chat.state.lock().unwrap().queue.1.push("next".into()); })),
            ("continueAt", Box::new(|chat| { chat.state.lock().unwrap().continue_at = Some(now_ms() + 60_000); })),
            ("chain", Box::new(|chat| { chat.set_chain(vec![json!({"text":"then"})], false); })),
            ("tool job", Box::new(|chat| { chat.state.lock().unwrap().items.push(json!({"kind":"tool","id":"t1","jobs":[{"id":"j1","status":"running"}]})); })),
            ("subagent", Box::new(|chat| { chat.state.lock().unwrap().items.push(json!({"kind":"tool","id":"t2","subagents":{"runs":[{"id":"r1","status":"pending"}]}})); })),
            ("delegated", Box::new(|chat| { chat.add_delegated(json!({"id":"d1","state":"working"})); })),
        ];
        for (name, mark) in kinds {
            let chats = Chats::new();
            let chat = chats.create(&FakeAdapter::default(), workspace());
            mark(&chat);
            std::thread::sleep(std::time::Duration::from_millis(5));
            assert_eq!(chats.reap_idle(1), 0, "{name} keeps the chat");
            assert!(chats.get(&chat.chat_id).is_some());
        }
    }

    #[tokio::test]
    async fn last_drop_starts_absence() {
        let chats = Chats::new();
        let chat = chats.create(&FakeAdapter::default(), workspace());
        let viewer = chat.subscribe(None).1;
        std::thread::sleep(std::time::Duration::from_millis(5));
        assert_eq!(chats.reap_idle(1), 0, "a viewer holds the chat");
        drop(viewer);
        assert_eq!(chats.reap_idle(1), 0, "the clock starts at the last disconnect");
        std::thread::sleep(std::time::Duration::from_millis(5));
        assert_eq!(chats.reap_idle(1), 1);
    }

    #[tokio::test]
    async fn owner_release_allows_cleanup() {
        let chats = Chats::new();
        let chat = chats.create(&FakeAdapter::default(), workspace());
        let held = chat.reserve_work();
        std::thread::sleep(std::time::Duration::from_millis(5));
        assert_eq!(chats.reap_idle(1), 0, "a reservation keeps the chat while an operation runs");
        // A viewer joining while a candidate was scanned but before the close keeps the chat.
        let viewer = chat.subscribe(None).1;
        std::thread::sleep(std::time::Duration::from_millis(5));
        assert_eq!(chats.reap_idle(1), 0, "a subscriber prevents removal");
        drop(viewer);
        // Dropping the reservation lets the next sweep take it.
        drop(held);
        std::thread::sleep(std::time::Duration::from_millis(5));
        assert_eq!(chats.reap_idle(1), 1, "owner release allows cleanup");
    }

    fn idle_registry(adapter: FakeAdapter) -> (Arc<FakeAdapter>, Arc<Chats>) {
        let adapter = Arc::new(adapter);
        let chats = Arc::new(Chats::new());
        chats.set_self();
        chats.install_adapter(adapter.clone());
        (adapter, chats)
    }
    async fn settled(chat: &Chat) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(8);
        while chat.status() != Status::Idle {
            assert!(std::time::Instant::now() < deadline, "the chat did not settle: {:?}", chat.status());
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
    }
    /// A chat with one finished turn, released.
    async fn parked_chat(adapter: FakeAdapter) -> (Arc<FakeAdapter>, Arc<Chats>, Arc<Chat>) {
        let (adapter, chats) = idle_registry(adapter);
        let chat = chats.create(adapter.as_ref(), workspace());
        chat.send("hello");
        settled(&chat).await;
        assert!(chat.try_park() && chat.is_parked() && !chat.has_live());
        (adapter, chats, chat)
    }
    fn said(chat: &Chat) -> Vec<String> {
        chat.items().into_iter().filter(|item| item["kind"] == "user").filter_map(|item| item["text"].as_str().map(str::to_string)).collect()
    }
    const HOUR: i64 = 60 * 60_000;

    #[tokio::test]
    async fn the_sweep_keeps_the_newest_children_up_to_the_cap_and_never_a_busy_one() {
        let (adapter, chats) = idle_registry(FakeAdapter::default());
        let all: Vec<_> = (0..10).map(|_| chats.create(adapter.as_ref(), workspace())).collect();
        for (index, chat) in all.iter().enumerate() { chat.age_by(300_000 - index as i64 * 1_000); }
        // Off keeps every child, whatever the cap says.
        assert_eq!(chats.sweep_idle(0, 4, HOUR, None), (0, 0));
        all[0].state.lock().unwrap().status = Status::Running;
        assert_eq!(chats.sweep_idle(HOUR, 4, HOUR, None), (6, 0));
        let warm: Vec<usize> = all.iter().enumerate().filter(|(_, chat)| chat.has_live()).map(|(index, _)| index).collect();
        assert_eq!(warm, [0, 7, 8, 9], "the busy one, then the last used");
        // Under the cap, only a child past the age goes.
        all[7].age_by(2 * HOUR);
        assert_eq!(chats.sweep_idle(HOUR, 4, 10 * HOUR, None), (1, 0));
        // A chat used a moment ago stays, however many there are.
        for chat in &all { chat.age_by(1_000); }
        assert_eq!(chats.sweep_idle(HOUR, 1, HOUR, None), (0, 0));
    }

    #[tokio::test]
    async fn a_parked_chat_closes_when_nobody_watches_it_and_says_so() {
        let (_adapter, chats, chat) = parked_chat(FakeAdapter::default()).await;
        let marked = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&marked);
        chats.set_parked_hook(Arc::new(move |chat| sink.lock().unwrap().push(chat.chat_id.clone())));
        let viewer = chat.subscribe(None).1;
        chat.age_by(2 * HOUR);
        assert_eq!(chats.sweep_idle(0, 0, HOUR, None), (0, 0), "a watched chat stays");
        drop(viewer);
        chat.age_by(10 * 60_000);
        assert_eq!(chats.sweep_idle(0, 0, HOUR, None), (0, 0));
        assert!(marked.lock().unwrap().is_empty(), "the release alone sets no mark");
        assert_eq!(chats.sweep_idle(0, 0, HOUR, Some(5 * 60_000)), (0, 1), "a parked chat has the shorter wait");
        assert_eq!(marked.lock().unwrap().as_slice(), std::slice::from_ref(&chat.chat_id));
        assert!(chats.get(&chat.chat_id).is_none());
    }

    #[tokio::test]
    async fn a_parked_chat_answers_its_readers_without_a_child() {
        let (adapter, chats) = idle_registry(FakeAdapter::default());
        let chat = chats.create(adapter.as_ref(), workspace());
        chat.send("hello");
        settled(&chat).await;
        let _viewer = chat.subscribe(None).1;
        let (id, seen, config, commands) = (chat.session_id(), chat.last_event_id(), chat.config_json(), chat.commands());
        assert!(chat.try_park());
        assert_eq!((chat.session_id(), chat.config_json(), chat.commands()), (id, config, commands));
        assert!(chat.last_event_id() >= seen && said(&chat) == ["hello"]);
        let _ = (chat.snapshot(), chat.live_models());
        assert!(chat.is_parked(), "reading never wakes");
    }

    #[tokio::test]
    async fn compact_and_rewind_wake_the_child_first() {
        let (_adapter, _chats, chat) = parked_chat(FakeAdapter::default()).await;
        assert!(chat.compact(None).is_ok() && chat.has_live());
        settled(&chat).await;
        assert!(chat.try_park());
        assert!(chat.rewind(1, "replaced", Vec::new()).await.is_ok() && chat.has_live());
        settled(&chat).await;
        assert_eq!(said(&chat), ["replaced"]);
    }

    #[tokio::test]
    async fn concurrent_prompts_share_one_wake() {
        let (adapter, _chats, chat) = parked_chat(FakeAdapter::default()).await;
        let opened = adapter.opened.load(std::sync::atomic::Ordering::SeqCst);
        let wakes: Vec<_> = (0..4).map(|_| { let chat = Arc::clone(&chat); std::thread::spawn(move || chat.ensure_live().is_ok()) }).collect();
        assert!(wakes.into_iter().all(|wake| wake.join().unwrap()));
        assert_eq!(adapter.opened.load(std::sync::atomic::Ordering::SeqCst), opened + 1);
        chat.send("again");
        settled(&chat).await;
        assert_eq!(said(&chat), ["hello", "again"]);
    }

    /// The race the phases exist for: prompts land while the sweep releases the same chat, and none is lost.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_prompt_during_a_release_is_never_lost() {
        let (adapter, chats) = idle_registry(FakeAdapter::default());
        let chat = chats.create(adapter.as_ref(), workspace());
        for turn in 0..40 {
            settled(&chat).await;
            let parker = { let chat = Arc::clone(&chat); std::thread::spawn(move || for _ in 0..3 { chat.try_park(); }) };
            chat.send(&format!("turn {turn}"));
            tokio::task::spawn_blocking(move || parker.join().unwrap()).await.unwrap();
        }
        settled(&chat).await;
        assert_eq!(said(&chat), (0..40).map(|turn| format!("turn {turn}")).collect::<Vec<_>>());
        let answers = chat.items().iter().filter(|item| item["kind"] == "assistant").count();
        assert_eq!(answers, 40, "every prompt reached a child");
    }

    #[tokio::test]
    async fn a_refused_wake_says_why_and_sends_nothing() {
        for (failure, code) in [("missing", "session_not_found"), ("held", "session_held")] {
            let (_adapter, _chats, chat) = parked_chat(FakeAdapter::default().with_park_failure(failure)).await;
            assert_eq!(chat.ensure_live().unwrap_err().code, code);
            chat.send("after");
            assert!(chat.is_parked() && chat.status() == Status::Idle, "{failure}");
            assert_eq!(said(&chat), ["hello"], "{failure}");
            assert!(chat.items().iter().any(|item| item["kind"] == "notice"), "{failure}");
        }
    }

    #[tokio::test]
    async fn a_session_that_changed_meanwhile_closes_the_chat() {
        // The harness resumed another session.
        let (_adapter, chats, chat) = parked_chat(FakeAdapter::default().with_park_failure("wrong")).await;
        assert_eq!(chat.ensure_live().unwrap_err().code, "session_changed");
        assert!(chat.status() == Status::Disposed && !chat.has_live() && chats.get(&chat.chat_id).is_none());
        // Another program carried this one on.
        let (_adapter, chats, chat) = parked_chat(FakeAdapter::default()).await;
        chat.parked.lock().unwrap().as_mut().unwrap().tail = Some("what it said before".into());
        assert_eq!(chat.ensure_live().unwrap_err().code, "session_changed");
        assert!(chats.get(&chat.chat_id).is_none());
        assert_eq!(chat.ensure_live().unwrap_err().code, "chat_closed");
    }

    #[tokio::test]
    async fn a_woken_chat_gets_fresh_tokens_of_the_kinds_it_had() {
        let recorder = Arc::new(Mutex::new(Vec::new()));
        let mut fake = FakeAdapter::default();
        fake.credential_recorder = Some(Arc::clone(&recorder));
        let (adapter, chats) = idle_registry(fake);
        let minted = Arc::new(std::sync::atomic::AtomicU64::new(0));
        chats.set_tool_env_hook(Arc::new(move || {
            let n = minted.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Some(vec![("AWUI_ORCH_URL".into(), "http://127.0.0.1/orchestrate".into()), ("AWUI_ORCH_TOKEN".into(), format!("token-{n}"))])
        }));
        let token = |chat: &Chat| chat.orchestration_token.lock().unwrap().clone();
        let tooled = chats.create(adapter.as_ref(), workspace());
        let bare = chats.create_bare(adapter.as_ref(), workspace(), false);
        let first = token(&tooled).expect("an ordinary chat has tools");
        for chat in [&tooled, &bare] {
            chat.send("hello");
            settled(chat).await;
            assert!(chat.try_park() && token(chat).is_none());
            chat.ensure_live().unwrap();
        }
        let second = token(&tooled).expect("and has them again");
        assert_ne!(first, second);
        let given = recorder.lock().unwrap().clone();
        assert!(given[2].contains(&("AWUI_ORCH_TOKEN".into(), second)) && given[2].iter().filter(|(name, _)| name == "AWUI_ORCH_TOKEN").count() == 1);
        assert!(given[3].is_empty() && token(&bare).is_none(), "a chat opened without tools wakes without them");
    }

    #[tokio::test]
    async fn a_chat_that_slept_on_a_model_now_gone_sends_nothing_until_another_is_picked() {
        let (_adapter, _chats, chat) = parked_chat(FakeAdapter::default()).await;
        let slept = json!({ "model": "fake/gone", "thinkingLevel": "high" });
        chat.parked.lock().unwrap().as_mut().unwrap().config = Some(slept.clone());
        chat.send("after");
        assert!(chat.is_parked() && said(&chat) == ["hello"], "no prompt runs on a model nobody chose");
        assert!(chat.items().iter().any(|item| item["kind"] == "notice" && item["text"].as_str().is_some_and(|text| text.contains("fake/gone") && text.contains("pick another"))), "{:?}", chat.items());
        assert_eq!(chat.set_config(&json!({ "thinkingLevel": "low" })).unwrap_err().1, "harness_init_failed");
        assert_eq!(chat.set_config(&json!({ "model": "fake/slow" })).unwrap()["model"], "fake/slow");
        assert!(chat.has_live());
        chat.send("after");
        settled(&chat).await;
        assert_eq!(said(&chat), ["hello", "after"]);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_switch_shows_the_new_models_window_and_a_turn_adds_one_point() {
        let (adapter, chats) = idle_registry(FakeAdapter::default());
        let chat = chats.create(adapter.as_ref(), workspace());
        let context = |chat: &Chat| { let snap = chat.snapshot(); (snap["context"].clone(), snap["contextHistory"].as_array().unwrap().len()) };
        let (before, points) = context(&chat);
        assert_eq!((&before["window"], points), (&json!(100_000), 1));
        chat.set_config(&json!({ "model": "fake/slow" })).unwrap();
        let (after, points) = context(&chat);
        assert_eq!((&after["window"], &after["tokens"], points), (&json!(50_000), &before["tokens"], 1), "another window over the same tokens is no turn");
        chat.send("tool please");
        settled(&chat).await;
        let (after, points) = context(&chat);
        assert!(after["tokens"].as_f64() > before["tokens"].as_f64());
        assert_eq!(points, 2);
    }

    #[test]
    fn a_reading_that_is_no_turn_moves_the_figure_and_not_the_history() {
        let (mut held, mut history) = (None, Vec::new());
        let mut take = |reading: Value, running: bool| take_context(&mut held, &mut history, reading, running);
        let at = |tokens: Value, window: u64| json!({ "tokens": tokens, "window": window, "percent": null });
        assert_eq!(take(Value::Null, false), None);
        assert_eq!(take(at(Value::Null, 100), false).unwrap()["interim"], true, "a window alone is no point");
        assert!(take(at(json!(10), 100), false).unwrap().get("interim").is_none());
        assert_eq!(take(at(json!(10), 100), false), None);
        assert_eq!(take(at(json!(20), 100), true).unwrap()["interim"], true);
        assert!(take(at(json!(20), 100), false).unwrap().get("interim").is_none(), "the turn's end counts a figure a run already showed");
        assert_eq!(take(Value::Null, false).unwrap(), json!({ "type": "context", "context": null, "interim": true }));
        assert_eq!(history.len(), 2);
    }

    #[tokio::test]
    async fn a_wake_that_fails_keeps_the_model_the_chat_slept_on() {
        let (_adapter, _chats, chat) = parked_chat(FakeAdapter::default().with_park_failure("held")).await;
        let slept = json!({ "model": "fake/slow" });
        chat.parked.lock().unwrap().as_mut().unwrap().config = Some(slept.clone());
        assert_eq!(chat.set_config(&json!({ "model": "fake/other" })).unwrap_err().1, "session_held");
        assert_eq!(chat.parked.lock().unwrap().as_ref().unwrap().config, Some(slept));
    }

    #[tokio::test]
    async fn a_wake_gives_the_child_its_settings_back_and_a_new_permission_mode_keeps_it() {
        let (_adapter, _chats, chat) = parked_chat(FakeAdapter::default()).await;
        chat.set_config(&json!({ "model": "fake/slow" })).unwrap();
        settled(&chat).await;
        assert!(chat.try_park());
        chat.ensure_live().unwrap();
        assert_eq!(chat.config_json()["model"], "fake/slow");
        chat.unreplayable.store(true, std::sync::atomic::Ordering::SeqCst);
        assert!(!chat.try_park() && chat.has_live());
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_close_during_a_wake_leaves_no_child_behind() {
        for _ in 0..20 {
            let (_adapter, _chats, chat) = parked_chat(FakeAdapter::default()).await;
            let waker = { let chat = Arc::clone(&chat); std::thread::spawn(move || chat.ensure_live()) };
            chat.dispose("test");
            let _ = tokio::task::spawn_blocking(move || waker.join().unwrap()).await.unwrap();
            assert_eq!(chat.status(), Status::Disposed);
            assert_eq!(chat.ensure_live().unwrap_err().code, "chat_closed");
        }
    }

    #[tokio::test]
    async fn a_command_that_holds_the_chat_keeps_the_sweep_off_it() {
        let (adapter, chats) = idle_registry(FakeAdapter::default());
        let chat = chats.create(adapter.as_ref(), workspace());
        let held = chat.with_child().unwrap();
        chat.age_by(5 * HOUR);
        assert_eq!(chats.sweep_idle(HOUR, 1, HOUR, None), (0, 0));
        assert!(chat.claim_idle_close().is_none() && !chat.is_closing(), "a claim that is refused leaves no trace");
        drop(held);
        chat.age_by(5 * HOUR);
        assert_eq!(chats.sweep_idle(0, 0, HOUR, None), (0, 1));
        assert_eq!(chat.with_child().err().unwrap().code, "chat_closed");
    }

    #[tokio::test]
    async fn a_stream_of_a_closed_chat_ends() {
        let chats = Chats::new();
        let chat = chats.create(&FakeAdapter::default(), workspace());
        let mut viewer = chat.subscribe(None).1;
        chat.dispose("test");
        drop((chat, chats));
        let ended = tokio::time::timeout(std::time::Duration::from_secs(5), async { while viewer.recv().await.is_ok() {} }).await;
        assert!(ended.is_ok(), "nothing but the chat keeps its stream open");
    }

    #[tokio::test]
    async fn an_idle_unwatched_chat_is_reaped_and_a_watched_one_is_not() {
        let chats = Chats::new();
        let watched = chats.create(&FakeAdapter::default(), workspace());
        let ignored = chats.create(&FakeAdapter::default(), workspace());
        let viewer = watched.subscribe(None).1;
        // Nothing has run, so both are idle; the clock is pushed past the window by hand.
        std::thread::sleep(std::time::Duration::from_millis(5));
        let reaped = chats.reap_idle(1);
        assert_eq!(reaped, 1, "only the unwatched chat is taken");
        assert!(chats.get(&ignored.chat_id).is_none(), "the unwatched idle chat went");
        assert!(chats.get(&watched.chat_id).is_some(), "a chat with a viewer stays");
        drop(viewer);
        // Once nobody is watching, the next sweep takes it.
        std::thread::sleep(std::time::Duration::from_millis(5));
        assert_eq!(chats.reap_idle(1), 1);
        assert!(chats.get(&watched.chat_id).is_none());
    }

    #[tokio::test]
    async fn a_running_chat_is_never_reaped() {
        let chats = Chats::new();
        let chat = chats.create(&FakeAdapter::default(), workspace());
        // A run is accepted and the chat is Running at once, with no viewer attached.
        chat.send("hello");
        assert_eq!(chat.status(), Status::Running, "the send started a run");
        std::thread::sleep(std::time::Duration::from_millis(5));
        assert_eq!(chats.reap_idle(1), 0, "a running chat is never taken");
        assert!(chats.get(&chat.chat_id).is_some());
    }

    #[tokio::test]
    async fn a_rotation_carries_the_whole_record_into_a_new_chat() {
        let chats = Chats::new();
        let chat = chats.create(&FakeAdapter::default(), workspace());
        chat.send("carry me over");
        // Wait for the run to settle, as a rotation requires.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while chat.status() == Status::Running && std::time::Instant::now() < deadline {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        assert_eq!(chat.status(), Status::Idle, "the run settled");
        let kept = chat.items();
        assert!(kept.len() >= 2, "a prompt and an answer: {}", kept.len());

        let fresh = chats.rotate(&chat,&FakeAdapter::default()).expect("the fake accepts a native seed");
        assert_ne!(fresh.chat_id, chat.chat_id, "a rotation is a new chat");
        assert_eq!(fresh.workspace.id, chat.workspace.id, "same project");
        assert_eq!(fresh.harness_id, chat.harness_id, "same harness");
        assert_eq!(fresh.items().len(), kept.len(), "every item carried over");
        assert_eq!(
            fresh.items().first().unwrap()["text"],
            kept.first().unwrap()["text"],
            "the first prompt is the same"
        );
        // The source is untouched: a rotation adds a chat, it never rewrites one.
        assert_eq!(chat.items().len(), kept.len());
    }

    #[tokio::test]
    async fn a_resumed_overview_stream_delivers_each_frame_once() {
        let chats = Chats::new();
        // Creating a chat announces it, so this is frame 1.
        let chat = chats.create(&FakeAdapter::default(), workspace());
        chats.emit_overview(&chat);
        // A client that saw frame 1 resumes: it gets 2 as replay and must not get it again live.
        let (replay, mut live, marker) = chats.subscribe_overview(Some(1));
        assert_eq!(marker, 0, "a resumable cursor needs no snapshot");
        assert_eq!(replay.iter().map(|f| f.id).collect::<Vec<_>>(), vec![2]);
        chats.emit_overview(&chat);
        let next = live.recv().await.expect("the live frame after the resume");
        assert_eq!(next.id, 3, "the next frame is 3, not a repeat of 2");
    }

    #[tokio::test]
    async fn a_frame_after_a_full_snapshot_is_not_delivered_twice() {
        let chats = Chats::new();
        // Creating a chat announces it: that is the frame a snapshot would already hold.
        let chat = chats.create(&FakeAdapter::default(), workspace());
        // No cursor: the client takes a list snapshot that already holds frame 1.
        let (replay, mut live, marker) = chats.subscribe_overview(None);
        assert!(replay.is_empty());
        assert_eq!(marker, 1);
        chats.emit_overview(&chat);
        let next = live.recv().await.expect("the frame after the snapshot");
        assert_eq!(next.id, 2, "the snapshot's own frame is not repeated live");
    }

    #[tokio::test]
    async fn an_overview_receiver_reports_lag_at_the_current_head() {
        let chats = Chats::new();
        let chat = chats.create(&FakeAdapter::default(), workspace());
        let (_, mut live, _) = chats.subscribe_overview(None);
        for _ in 0..BROADCAST_CAPACITY + 1 {
            chats.emit_overview(&chat);
        }
        assert!(matches!(
            live.try_recv(),
            Err(tokio::sync::broadcast::error::TryRecvError::Lagged(_))
        ));
        assert_eq!(chats.overview_head(), BROADCAST_CAPACITY as u64 + 2);
    }

    #[tokio::test]
    async fn a_snapshot_frame_serializes_the_borrowed_snapshot_and_parses_on_demand() {
        let chats = Chats::new();
        let chat = chats.create(&FakeAdapter::default(), workspace());
        chat.publish(json!({ "type": "status", "status": "running" }));
        let before = chat.snapshot();
        chat.publish_snapshot();
        let (replay, _, _) = chat.subscribe(Some(1));
        assert_eq!(replay.len(), 1);
        let frame = &replay[0];
        assert_eq!(frame.id, 2, "the snapshot's own cursor is the step before its frame id");
        assert_eq!(frame.kind(), "snapshot", "known without parsing the transcript");
        let wire = frame.bytes();
        let text = std::str::from_utf8(&wire).unwrap();
        let data = text.strip_prefix("id: 2\nevent: chat\ndata: ").unwrap().strip_suffix("\n\n").unwrap();
        let parsed: Value = serde_json::from_str(data).unwrap();
        let old = json!({ "type": "snapshot", "snapshot": before });
        assert_eq!(parsed["snapshot"]["lastEventId"], 1, "the snapshot names the cursor before its own frame");
        assert_eq!(parsed, old, "same bytes as the value-built frame, parsed");
        let keys: Vec<&String> = parsed.as_object().unwrap().keys().collect();
        assert_eq!(keys, vec!["type", "snapshot"]);
        assert_eq!(parsed["snapshot"].as_object().unwrap().keys().collect::<Vec<_>>(), old["snapshot"].as_object().unwrap().keys().collect::<Vec<_>>());
        assert_eq!(frame.event(), &parsed, "the lazy event matches the frame's bytes");
        assert_eq!(frame.event(), &old);
    }

    #[tokio::test]
    async fn only_the_newest_snapshot_stays_in_the_log() {
        let chats = Chats::new();
        let chat = chats.create(&FakeAdapter::default(), workspace());
        chat.publish(json!({ "type": "status", "status": "running" }));
        chat.publish_snapshot();
        chat.publish(json!({ "type": "status", "status": "idle" }));
        chat.publish_snapshot();
        let (replay, _, resumable) = chat.subscribe(Some(3));
        assert!(resumable, "a cursor right before the newest snapshot still resumes");
        assert_eq!(replay.len(), 1);
        assert_eq!(replay[0].id, 4);
        assert_eq!(replay[0].kind(), "snapshot");
        assert_eq!(replay.iter().filter(|frame| frame.kind() == "snapshot").count(), 1, "only the newest snapshot stays");
        // A client resuming from a cursor before the dropped snapshot gets a fresh snapshot instead.
        let (replay, _, resumable) = chat.subscribe(Some(1));
        assert!(!resumable, "the dropped snapshot makes an older cursor unresumable");
        assert!(replay.is_empty());
        let snapshot = chat.snapshot();
        assert_eq!(snapshot["lastEventId"], 4);
        assert_eq!(snapshot["status"], "idle");
        let (_, _, replayable) = chat.subscribe(Some(4));
        assert!(replayable);
        let fresh = chat.snapshot_frame();
        let fresh_event = fresh.event();
        assert_eq!(fresh_event["snapshot"]["lastEventId"], 4);
        assert_eq!(fresh_event["snapshot"]["status"], "idle");
    }

    #[tokio::test]
    async fn a_chat_receiver_reports_lag() {
        let chats = Chats::new();
        let chat = chats.create(&FakeAdapter::default(), workspace());
        let (_, mut live, resumable) = chat.subscribe(None);
        assert!(!resumable);
        assert_eq!(chat.snapshot()["lastEventId"].as_u64().unwrap_or(0), 0);
        for _ in 0..BROADCAST_CAPACITY + 1 {
            chat.publish(json!({ "type": "status", "status": "running" }));
        }
        assert!(matches!(
            live.try_recv(),
            Err(tokio::sync::broadcast::error::TryRecvError::Lagged(_))
        ));
        assert!(chat.snapshot()["lastEventId"].as_u64().unwrap_or(0) > BROADCAST_CAPACITY as u64);
        chat.publish(json!({ "type": "status", "status": "idle" }));
    }

    #[tokio::test]
    async fn a_cursor_outside_the_window_replays_nothing() {
        let chats = Chats::new();
        let chat = chats.create(&FakeAdapter::default(), workspace());
        chat.publish(json!({ "type": "status", "status": "running" }));
        chat.publish(json!({ "type": "status", "status": "idle" }));
        let next = chat.snapshot()["lastEventId"].as_u64().unwrap_or(0);
        assert!(next >= 2);

        let (replay, _live, resumable) = chat.subscribe(Some(0));
        assert!(resumable);
        assert_eq!(replay.last().map(|frame| frame.id), Some(next));

        let (replay, _live, resumable) = chat.subscribe(Some(next));
        assert!(resumable, "the newest id needs no snapshot");
        assert!(replay.is_empty());

        let (replay, _live, resumable) = chat.subscribe(Some(next + 1_000));
        assert!(!resumable, "a future id cannot be resumed from");
        assert!(replay.is_empty(), "the caller sends a snapshot instead");

        let (replay, _live, resumable) = chat.subscribe(None);
        assert!(!resumable);
        assert!(replay.is_empty(), "a cursor-less subscribe replays nothing; the caller's snapshot stands for every frame before it");
        assert_eq!(chat.last_event_id(), next, "the snapshot's cursor is the newest event id");
    }

    #[test]
    fn a_session_preview_sums_the_last_exchange_and_real_edit_targets() {
        let items = vec![
            json!({"kind":"user","text":"first"}),
            json!({"kind":"assistant","text":"first answer","model":"fake/echo"}),
            json!({"kind":"command","text":"/ignored"}),
            json!({"kind":"user","text":"second prompt"}),
            json!({"kind":"tool","category":"edit","status":"done","paths":["/ws/lib/a.rs","/outside/b.rs"]}),
            json!({"kind":"assistant","text":"final answer","model":"fake/echo"}),
        ];
        let preview = session_preview(&items, "/ws");
        assert_eq!(preview["prompt"],json!("second prompt"));
        assert_eq!(preview["answer"],json!("final answer"));
        assert_eq!(preview["turns"],2);
        assert_eq!(preview["model"],"fake/echo");
        assert_eq!(preview["files"],json!(["lib/a.rs"]));
        let command_only = session_preview(&[json!({"kind":"command","text":"/compact"})], "/ws");
        assert_eq!(command_only["prompt"], Value::Null);
        assert_eq!(command_only["answer"], Value::Null);
    }

    #[tokio::test]
    async fn refused_queue_operations_and_abort_leave_no_delivery() {
        struct Refuse;
        impl LiveChat for Refuse {
            fn native_id(&self) -> String { "refuse".into() }
            fn prompt(&self, _: String, _: Option<&'static str>) {}
            fn stop(&self) {}
        }
        impl Adapter for Refuse {
            fn id(&self) -> &str { "fake" }
            fn display_name(&self) -> &str { "Fake" }
            fn capabilities(&self) -> Capabilities { Capabilities::default() }
            fn open(&self, _: Option<&str>, _: &std::path::Path, _: crate::types::OpenChat)
                -> (Box<dyn LiveChat>, tokio::sync::mpsc::UnboundedReceiver<HarnessEvent>) {
                (Box::new(Refuse), tokio::sync::mpsc::unbounded_channel().1)
            }
        }
        let chat = Chats::new().create(&Refuse, workspace());
        assert!(chat.replace_queue(vec![], vec![]).is_err());
        chat.send("begin");
        chat.apply(HarnessEvent::Queue { steering: vec![], follow_up: vec!["same".into()] });
        let original = chat.snapshot()["queue"].clone();
        assert_eq!(original["ids"].as_array().unwrap().len(), 1);
        for mode in ["steer", "followUp"] {
            assert!(chat.send_mode("same", mode).await.is_err());
        }
        assert!(chat.replace_queue(vec![], vec![]).is_err());
        assert_eq!(chat.snapshot()["queue"], original);
        chat.abort();
        assert!(chat.snapshot()["queue"].get("ids").is_none());
        chat.send("same");
        assert!(chat.items().iter().all(|item| item.get("queueId").is_none()));
    }

    #[tokio::test]
    async fn a_replaced_queue_is_the_one_the_harness_drains() {
        let chats = Chats::new();
        let chat = chats.create(&FakeAdapter::default(),workspace());
        chat.send_mode("slow", "prompt").await.unwrap();
        chat.send_mode("one", "followUp").await.unwrap();
        chat.send_mode("two", "followUp").await.unwrap();
        let deadline = std::time::Instant::now()+std::time::Duration::from_secs(2);
        while chat.snapshot()["queue"]["followUp"] != json!(["one","two"]) {
            assert!(std::time::Instant::now() < deadline);
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        let original = chat.snapshot()["queue"]["ids"].clone();
        assert_eq!(original.as_array().unwrap().len(), 2);
        assert_eq!(chat.replace_queue(vec!["steer".into()],vec!["edited".into()]).unwrap()["followUp"],json!(["edited"]));
        let deadline = std::time::Instant::now()+std::time::Duration::from_secs(4);
        while chat.status()==Status::Running && std::time::Instant::now()<deadline {
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        let delivered: Vec<_> = chat.items().iter().filter_map(|item| item.get("queueId").cloned()).collect();
        assert_eq!(delivered.len(), 2);
        assert_ne!(delivered[0], delivered[1]);
        assert!(delivered.iter().all(|id| !original.as_array().unwrap().contains(id)));
        assert_eq!(chat.snapshot()["queue"],json!({"steering":[],"followUp":[]}));
        assert!(chat.items().iter().any(|item|item.get("kind").and_then(Value::as_str)==Some("user") && item.get("text").and_then(Value::as_str)==Some("edited")));
        assert!(!chat.items().iter().any(|item|item.get("kind").and_then(Value::as_str)==Some("user") && item.get("text").and_then(Value::as_str)==Some("two")));
    }
    #[tokio::test]
    async fn a_scheduled_continue_fires_and_a_prompt_calls_it_off() {
        let chats = Chats::new();
        let chat = chats.create(&FakeAdapter::default(),workspace());
        chat.send("fail here");
        let deadline = std::time::Instant::now()+std::time::Duration::from_secs(4);
        while chat.status()==Status::Running && std::time::Instant::now()<deadline {
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        // A past time is refused; a near one is set and then cancelled by the user's own prompt.
        assert!(chat.schedule_continue(Some(now_ms()-1)).is_err());
        let at = now_ms()+250;
        assert_eq!(chat.schedule_continue(Some(at)).unwrap(), Some(at));
        assert_eq!(chat.snapshot()["continueAt"],serde_json::Value::from(at));
        chat.send("my own prompt");
        for _ in 0..200 {
            if chat.snapshot()["continueAt"] == Value::Null && chat.status()==Status::Idle { break; }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        assert_eq!(chat.snapshot()["continueAt"],Value::Null);
        assert!(chat.items().iter().any(|item|item.get("kind").and_then(Value::as_str)==Some("user") && item.get("text").and_then(Value::as_str)==Some("my own prompt")));
        assert!(!chat.items().iter().any(|item|item.get("kind").and_then(Value::as_str)==Some("user") && item.get("text").and_then(Value::as_str)==Some(CONTINUE_TEXT)));
    }

    #[tokio::test]
    async fn a_fired_continue_sends_the_cut_text_when_idle() {
        let chats = Chats::new();
        let chat = chats.create(&FakeAdapter::default(),workspace());
        let at = now_ms()+180;
        assert_eq!(chat.schedule_continue(Some(at)).unwrap(), Some(at));
        for _ in 0..250 {
            if chat.items().iter().any(|item|item.get("kind").and_then(Value::as_str)==Some("user") && item.get("text").and_then(Value::as_str)==Some(CONTINUE_TEXT)) { break; }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        assert!(chat.items().iter().any(|item|item.get("kind").and_then(Value::as_str)==Some("user") && item.get("text").and_then(Value::as_str)==Some(CONTINUE_TEXT)));
        assert_eq!(chat.snapshot()["continueAt"],Value::Null);
        // A stop calls off a later appointment too.
        let later = now_ms()+400;
        let _ = chat.schedule_continue(Some(later));
        assert_eq!(chat.snapshot()["continueAt"],serde_json::Value::from(later));
        chat.abort();
        for _ in 0..100 {
            if chat.snapshot()["continueAt"] == Value::Null { break; }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        assert_eq!(chat.snapshot()["continueAt"],Value::Null);
    }
    #[tokio::test]
    async fn an_empty_turn_close_keeps_the_text_that_already_streamed() {
        let chats = Chats::new();
        let chat = chats.create(&FakeAdapter::default(), workspace());
        chat.send("reply");
        chat.apply(HarnessEvent::AssistantDelta { field:crate::types::DeltaField::Text, delta:"committed".into() });
        chat.apply(HarnessEvent::AssistantDelta { field:crate::types::DeltaField::Thinking, delta:"thought".into() });
        chat.apply(HarnessEvent::AssistantEnd { text:String::new(), thinking:String::new(), error:None, usage:None });
        let item = chat.items().into_iter().find(|item|item["kind"]=="assistant").unwrap();
        assert_eq!(item["text"],"committed");
        assert_eq!(item["thinking"],"thought");
        assert_eq!(item["streaming"],false);
    }
    #[tokio::test(flavor = "current_thread")]
    async fn a_later_tool_thought_does_not_join_the_previous_calls_process() {
        let chats = Chats::new();
        let chat = chats.create(&FakeAdapter::default(), workspace());
        chat.send("go");
        chat.publish_orchestration_event(HarnessEvent::AssistantStart { model: Some("fake/model".into()) });
        chat.publish_orchestration_event(HarnessEvent::AssistantDelta { field:crate::types::DeltaField::Thinking, delta:"think before first call".into() });
        chat.publish_orchestration_event(HarnessEvent::ToolStart { tool_call_id:"first".into(), name:"read".into(), args:json!({"path":"first.ts"}) });
        chat.publish_orchestration_event(HarnessEvent::AssistantDelta { field:crate::types::DeltaField::Thinking, delta:"think before second call".into() });
        chat.publish_orchestration_event(HarnessEvent::ToolStart { tool_call_id:"second".into(), name:"read".into(), args:json!({"path":"second.ts"}) });
        chat.publish_orchestration_event(HarnessEvent::AssistantEnd { text:"answer".into(), thinking:String::new(), error:None, usage:None });
        let items = chat.items();
        let order: Vec<&str> = items.iter().map(|item| item["kind"].as_str().unwrap_or("")).collect();
        assert_eq!(order, ["user", "assistant", "tool", "assistant", "tool", "assistant"]);
        assert!(items.iter().filter(|item| item["kind"] == "assistant").all(|item| item["model"] == "fake/model"), "a tool boundary preserves that announced model");
        let thoughts = items.iter().filter(|item| item["kind"] == "assistant").map(|item| item["thinking"].as_str().unwrap_or("")).collect::<Vec<_>>();
        assert_eq!(thoughts, ["think before first call", "think before second call", ""], "thinking attaches to the tool that follows it, not the preceding tool");
    }

    #[tokio::test(flavor = "current_thread")]
    async fn native_pi_only_nested_rows_keep_real_results_and_background_state() {
        let chats = Chats::new();
        let chat = chats.create(&FakeAdapter::default(),workspace());
        chat.seed(json!([{"kind":"tool","id":"outer","name":"codemode","args":"// nested","category":"other","summary":"","paths":[],"status":"running","output":"","script":{"calls":[]}}]).as_array().unwrap().clone());
        let mut fold = crate::pi_events::PiFold::default();
        let events = vec![
            json!({"type":"tool_execution_start","toolCallId":"outer/1","parentToolCallId":"outer","toolName":"todo","args":{"action":"create","subject":"proof"}}),
            json!({"type":"tool_execution_end","toolCallId":"outer/1","parentToolCallId":"outer","toolName":"todo","args":{"action":"create","subject":"proof"},"isError":false,"durationMs":2,"result":{"content":[{"type":"text","text":"Created #1: proof"}],"details":{"tasks":[{"id":1,"subject":"proof","status":"pending"}]}}}),
            json!({"type":"tool_execution_start","toolCallId":"outer/2","parentToolCallId":"outer","toolName":"bg_task","args":{"action":"spawn","command":"cargo test","title":"focused tests"}}),
            json!({"type":"tool_execution_update","toolCallId":"outer/2","parentToolCallId":"outer","toolName":"bg_task","partialResult":{"content":[{"type":"text","text":"Started"}],"details":{"task":{"id":"bg-1","command":"cargo test","status":"running"}}}}),
            json!({"type":"tool_execution_end","toolCallId":"outer/2","parentToolCallId":"outer","toolName":"bg_task","args":{"action":"spawn","command":"cargo test","title":"focused tests"},"isError":false,"result":{"content":[{"type":"text","text":"Started"}],"details":{"task":{"id":"bg-1","command":"cargo test","title":"focused tests","status":"running","startedAt":1,"updatedAt":1}}}}),
            json!({"type":"tool_execution_end","toolCallId":"outer/3","parentToolCallId":"outer","toolName":"read","args":{"path":"missing.ts"},"isError":true,"result":{"content":[{"type":"text","text":"ENOENT: missing.ts"}]}}),
        ];
        for event in events { for event in fold.record(&event,false) { chat.apply(event); } }
        let item = &chat.items()[0];
        assert_eq!(item["toolKind"],"script");
        assert_eq!(item["status"],"running");
        assert_eq!(item["script"]["calls"].as_array().unwrap().len(),3);
        assert_eq!(item["script"]["calls"][0]["status"],"done");
        assert_eq!(item["script"]["calls"][0]["details"]["tasks"][0]["subject"],"proof");
        assert_eq!(item["script"]["calls"][1]["output"],"Started");
        assert_eq!(item["script"]["calls"][2]["error"],"ENOENT: missing.ts");
        assert_eq!(item["todos"][0]["text"],"proof");
        assert_eq!(item["jobs"][0]["kind"],"shell");
        assert!(item["output"].as_str().unwrap().is_empty(),"nested results do not overwrite outer output");
        for event in fold.record(&json!({"type":"tool_execution_end","toolCallId":"outer","toolName":"codemode","result":{"nestedCalls":{"calls":item["script"]["calls"].clone()},"content":[{"type":"text","text":"Script completed\nWall time 0.1 seconds\nOutput:\nouter log"}],"details":{"calls":item["script"]["calls"].clone()}},"isError":false}),false) { chat.apply(event); }
        let settled = &chat.items()[0];
        assert_eq!(settled["status"],"done");
        assert!(settled["script"].get("incomplete").is_none());
        assert_eq!(settled["script"]["calls"].as_array().unwrap().len(),3);
        assert_eq!(settled["script"]["calls"][1]["output"],"Started");
        assert_eq!(settled["script"]["calls"][2]["error"],"ENOENT: missing.ts");
        assert_eq!(settled["jobs"][0]["title"],"focused tests");
        for event in fold.record(&json!({"type":"message_start","message":{"role":"custom","customType":"kendex-background-tasks:event","content":"Background task bg-1 finished.","details":{"task":{"id":"bg-1","title":"focused tests","command":"cargo test","status":"completed","exitCode":0,"startedAt":1,"updatedAt":42},"outputTail":"3 passed"}}}),false) { chat.apply(event); }
        assert_eq!(chat.items()[0]["jobs"][0]["status"],"done");
        assert_eq!(chat.items()[0]["jobs"][0]["endedAt"],42);
        assert_eq!(chat.items()[0]["jobs"][0]["output"],"3 passed");
    }

    #[tokio::test(flavor = "current_thread")]
    async fn a_page_an_inner_call_publishes_shows_on_its_script_and_no_other_tool_can() {
        let page = json!({"htmlRender":{"id":"0123456789abcdef0123456789abcdef","title":"Architecture","height":400}});
        for (tool,failed,shown) in [("render_html",false,true),("render_html",true,false),("bash",false,false)] {
            let chats = Chats::new();
            let chat = chats.create(&FakeAdapter::default(),workspace());
            chat.seed(json!([{"kind":"tool","id":"outer","name":"codemode","args":"// draw","category":"other","summary":"","paths":[],"status":"running","output":"","script":{"calls":[]}}]).as_array().unwrap().clone());
            let mut fold = crate::pi_events::PiFold::default();
            for event in [
                json!({"type":"tool_execution_start","toolCallId":"outer/1","parentToolCallId":"outer","toolName":tool,"args":{"title":"Architecture"}}),
                json!({"type":"tool_execution_end","toolCallId":"outer/1","parentToolCallId":"outer","toolName":tool,"isError":failed,"result":{"content":[{"type":"text","text":"Rendered"}],"details":page}}),
                json!({"type":"tool_execution_end","toolCallId":"outer","toolName":"codemode","isError":false,"result":{"content":[{"type":"text","text":"done"}],"nestedCalls":{"calls":[{"id":"outer/1","name":tool,"arguments":{"title":"Architecture"},"status":"ok"}]}}}),
            ] { for event in fold.record(&event,false) { chat.apply(event); } }
            let item = &chat.items()[0];
            assert_eq!(item["status"],"done");
            assert_eq!(item.get("htmlRender").is_some_and(|page| page["title"] == "Architecture"),shown,"{tool} failed={failed}: {item}");
        }
    }

    #[tokio::test(flavor = "current_thread")]
    async fn direct_codemode_records_keep_objects_those_summary_rows_describe() {
        let chats = Chats::new();
        let chat = chats.create(&FakeAdapter::default(),workspace());
        chat.seed(json!([{"kind":"tool","id":"direct","name":"codemode","args":"// direct result","category":"other","summary":"","paths":[],"status":"running","output":"","script":{"calls":[]}}]).as_array().unwrap().clone());
        chat.apply(HarnessEvent::ToolEnd { tool_call_id:"direct".into(), output:"outer log".into(), is_error:false, details:Some(json!({"calls":[{"id":"direct/1","name":"read","args":"{\"path\":\"a.ts\"}","status":"done"},{"id":"direct/2","name":"read","arguments":{"path":"b.ts"},"status":"ok","output":"file B"}]})) });
        assert_eq!(chat.items()[0]["script"]["calls"][0]["paths"][0],"a.ts");
        assert_eq!(chat.items()[0]["script"]["calls"][1]["paths"][0],"b.ts");
        assert_eq!(chat.items()[0]["script"]["calls"][1]["output"],"file B");
        assert_eq!(chat.items()[0]["output"],"outer log");
    }

    #[tokio::test(flavor = "current_thread")]
    async fn the_pi_recording_keeps_one_script_row_with_its_own_args_and_output() {
        let chats = Chats::new();
        let mut fold = crate::pi_events::PiFold::default();
        let mut code = String::new();
        let mut started = Vec::new();
        for line in include_str!("../../../tests/fixtures/pi-1.10/live-events.jsonl").lines() {
            let event: Value = serde_json::from_str(line).unwrap();
            for event in fold.record(&event,false) {
                if let HarnessEvent::ToolStart { tool_call_id, name, args } = &event {
                    code = args.get("code").and_then(Value::as_str).unwrap().to_string();
                    started.push(format!("{tool_call_id}:{name}"));
                }
            }
        }
        // A settled call's header is stripped on every path, including a result without `details`.
        struct RawLive { inner: Box<dyn crate::types::LiveChat> }
        impl crate::types::LiveChat for RawLive {
            fn native_id(&self) -> String { self.inner.native_id() }
            fn prompt(&self,text:String,source:Option<&'static str>) { self.inner.prompt(text,source) }
            fn stop(&self) { self.inner.stop() }
            fn raw_tool_names(&self) -> bool { true }
        }
        struct RawChat { inner: FakeAdapter }
        impl crate::types::Adapter for RawChat {
            fn id(&self) -> &str { "pi" }
            fn display_name(&self) -> &str { "Pi" }
            fn capabilities(&self) -> crate::types::Capabilities { crate::types::Capabilities::default() }
            fn open(&self,native:Option<&str>,cwd:&std::path::Path,options:crate::types::OpenChat)->(Box<dyn crate::types::LiveChat>,tokio::sync::mpsc::UnboundedReceiver<crate::types::HarnessEvent>) {
                let (chat,rx) = crate::types::Adapter::open(&self.inner,native,cwd,options);
                (Box::new(RawLive { inner:chat }),rx)
            }
        }
        let direct = chats.create(&RawChat { inner:FakeAdapter::default() },workspace());
        direct.seed(Vec::new());
        for line in include_str!("../../../tests/fixtures/pi-1.10/live-events.jsonl").lines() {
            let event: Value = serde_json::from_str(line).unwrap();
            for event in fold.record(&event,false) { direct.apply(event); }
        }
        let history = direct.items();
        assert_eq!(started, ["chatcmpl-tool-954a2c5d894ee470:codemode"], "the inner call never starts its own row");
        assert!(!code.is_empty());
        assert_eq!(history.len(),1);
        assert_eq!(history[0]["args"],code);
        assert_eq!(history[0]["output"],"{\"lines\":302}");
        assert_eq!(history[0]["script"]["calls"][0]["summary"],"flake.nix");
        assert_eq!(history[0]["script"]["calls"].as_array().unwrap().len(),1);
        let item: awui_view::turns::ToolItem = serde_json::from_value(history[0].clone()).unwrap();
        assert_eq!(awui_view::tool_row::tool_sentence(&item,"/tmp/proj").text,"Read flake.nix");

        let session = crate::history::pi_items(include_str!("../../../tests/fixtures/pi-1.10/session.jsonl"));
        let tools: Vec<_> = session.iter().filter(|item| item["kind"]=="tool").collect();
        assert_eq!(tools.len(),8);
        for item in &tools {
            assert!(item["args"].as_str().unwrap().contains("tools."));
            assert!(!item["args"].as_str().unwrap().starts_with('{'));
            assert!(!item["output"].as_str().unwrap().starts_with("Script completed\n") && !item["output"].as_str().unwrap().starts_with("Script failed\n"));
            assert!(item["script"]["calls"].as_array().unwrap().iter().all(|call| call["args"].as_str().unwrap().starts_with('{')));
        }
        assert!(tools[1]["output"].as_str().unwrap().starts_with("15: inputs"));
        assert!(tools[2]["output"].as_str().unwrap().starts_with("Script error:"));
        assert!(tools[5]["script"]["calls"][0]["error"].as_str().unwrap().contains("ENOENT"));
        let multi: awui_view::turns::ToolItem = serde_json::from_value(tools[5].clone()).unwrap();
        assert_eq!(awui_view::tool_row::tool_sentence(&multi,"/tmp/proj").text,"Read 2 files: mult-inputs-debug, flake.nix");
    }

    #[tokio::test(flavor = "current_thread")]
    async fn the_omp_eval_recording_keeps_its_inner_tool_invocations() {
        let recorded = include_str!("../../../tests/fixtures/omp-eval-call-result.jsonl").lines().map(|line|serde_json::from_str::<Value>(line).unwrap()).collect::<Vec<_>>();
        let call = recorded.iter().find(|row|row["message"]["role"]=="assistant").unwrap();
        let result = recorded.iter().find(|row|row["message"]["role"]=="toolResult" && row["message"]["toolName"]=="eval").unwrap();
        let args = &call["message"]["content"][0]
            ["arguments"];
        let mut fold = crate::pi_events::PiFold::default();
        let chats = Chats::new();
        let live = chats.create(&FakeAdapter::default(),workspace());
        live.seed(Vec::new());
        for event in fold.record(&json!({"type":"tool_execution_start","toolCallId":result["message"]["toolCallId"],"toolName":"eval","args":args}),true) { live.apply(event); }
        for event in fold.record(&json!({"type":"tool_execution_end","toolCallId":result["message"]["toolCallId"],"toolName":"eval","result":{"content":result["message"]["content"],"details":result["message"]["details"]},"isError":false}),true) { live.apply(event); }
        let stored = crate::history::pi_items(include_str!("../../../tests/fixtures/omp-eval-call-result.jsonl"));
        let current = live.items();
        let live_item = current.iter().find(|item| item["kind"] == "tool").unwrap();
        let stored_item = stored.iter().find(|item| item["kind"] == "tool" && item["name"] == "eval").unwrap();
        assert_eq!(stored_item["script"]["calls"].as_array().unwrap().len(),29);
        assert_eq!(stored_item["script"]["calls"][0]["category"],"write");
        assert_eq!(stored_item["script"]["calls"][0]["summary"],"/home/drishal/awui/vendor/tern/src/atui/assist.ts");
        for item in [live_item,stored_item] {
            assert_eq!(item["script"]["calls"].as_array().unwrap().len(),29);
            assert!(item["args"].as_str().unwrap().contains("Recompute full closure"));
            let viewed: awui_view::turns::ToolItem = serde_json::from_value(item.clone()).unwrap();
            let text = awui_view::tool_row::tool_sentence(&viewed,"/home/drishal/awui").text;
            assert!(text.starts_with("Wrote 29 files: assist.ts"),"{text}");
        }
    }

    /// omp 19.8's cells: a title, steps, shown values and a failure read as the TypeScript server reads them
    /// (`tests/fixtures/chats/evalcells.json` is its snapshot of the same chat), live and from the saved file.
    #[tokio::test(flavor = "current_thread")]
    async fn omp_cells_keep_their_title_steps_and_values_live_and_stored() {
        let cells = serde_json::from_str::<Vec<Value>>(crate::fake::EVAL_CELLS).unwrap();
        let recorded = serde_json::from_str::<Value>(include_str!("../../../tests/fixtures/chats/evalcells.json")).unwrap();
        let expected = recorded["items"].as_array().unwrap().iter().filter(|item| item["kind"] == "tool").cloned().collect::<Vec<_>>();
        let mut fold = crate::pi_events::PiFold::default();
        let chats = Chats::new();
        let live = chats.create(&FakeAdapter::default(),workspace());
        live.seed(Vec::new());
        let mut file = String::new();
        let mut parent = None::<String>;
        for (i, cell) in cells.iter().enumerate() {
            let id = format!("fake-eval-{}", i + 1);
            let failed = cell["isError"] == true;
            let result = crate::fake::eval_result(cell, usize::MAX, true);
            for event in [
                json!({"type":"tool_execution_start","toolCallId":id,"toolName":"eval","args":cell["args"]}),
                json!({"type":"tool_execution_update","toolCallId":id,"toolName":"eval","partialResult":crate::fake::eval_result(cell, 1, false)}),
                json!({"type":"tool_execution_end","toolCallId":id,"toolName":"eval","result":result,"isError":failed}),
            ] { for event in fold.record(&event,true) { live.apply(event); } }
            for message in [
                json!({"role":"assistant","content":[{"type":"toolCall","id":id,"name":"eval","arguments":cell["args"]}]}),
                json!({"role":"toolResult","toolCallId":id,"toolName":"eval","content":result["content"],"details":result["details"],"isError":failed}),
            ] {
                let row = format!("{id}-{}", message["role"].as_str().unwrap());
                file.push_str(&json!({"type":"message","id":row,"parentId":parent,"message":message}).to_string());
                file.push('\n');
                parent = Some(row);
            }
        }
        let stored = crate::history::pi_items(&file);
        let rows = |items: &[Value]| items.iter().filter(|item| item["kind"] == "tool").cloned().collect::<Vec<_>>();
        let current = live.items().iter().map(|item| json!(item)).collect::<Vec<_>>();
        for items in [rows(&current), rows(&stored)] {
            assert_eq!(items.len(), expected.len());
            for (item, wanted) in items.iter().zip(&expected) {
                for key in ["args", "output", "status", "toolKind", "script"] { assert_eq!(item[key], wanted[key], "{key} of {}", wanted["id"]); }
            }
        }
    }

    /// A cell that prints "Output:" keeps what it printed before it: only Pi's report header is taken off.
    #[tokio::test]
    async fn an_omp_cell_may_print_the_word_pi_heads_its_report_with() {
        let chat = Replaying::new().reopen(Vec::new());
        chat.apply(open_call("c1", "eval", json!({ "language": "py", "code": "print(x)" })));
        chat.apply(HarnessEvent::ToolEnd { tool_call_id: "c1".into(), output: "Input:\n1\nOutput:\n2".into(), is_error: false, details: Some(json!({ "cells": [] })) });
        assert_eq!(row(&chat, "c1")["output"], "Input:\n1\nOutput:\n2");
    }

    #[tokio::test]
    async fn a_prompt_becomes_a_user_item_and_an_answer() {
        let chats = Chats::new();
        let chat = chats.create(&FakeAdapter::default(), workspace());
        chat.send("hello there");
        for _ in 0..200 {
            if chat.status() == Status::Idle {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        let snapshot = chat.snapshot();
        let items = snapshot["items"].as_array().cloned().unwrap_or_default();
        assert!(
            items
                .iter()
                .any(|item| item["kind"] == "user" && item["text"] == "hello there")
        );
        assert!(items.iter().any(|item| {
            item["kind"] == "assistant"
                && item["text"]
                    .as_str()
                    .unwrap_or("")
                    .starts_with("Echo: hello there")
        }));
        assert_eq!(snapshot["status"], "idle");
        assert!(snapshot["lastEventId"].as_u64().unwrap_or(0) > 0);
    }
    #[tokio::test]
    async fn a_harness_that_declares_no_rename_refuses_it() {
        struct NoRename(FakeAdapter);
        impl Adapter for NoRename {
            fn id(&self) -> &str { "no-rename" }
            fn display_name(&self) -> &str { "No rename" }
            fn capabilities(&self) -> Capabilities { Capabilities { supports_rename: false, ..Capabilities::default() } }
            fn open(&self, resume: Option<&str>, cwd: &std::path::Path, options: crate::types::OpenChat) -> (Box<dyn LiveChat>, tokio::sync::mpsc::UnboundedReceiver<HarnessEvent>) { Adapter::open(&self.0, resume, cwd, options) }
        }
        let chats = Chats::new();
        let chat = chats.create(&NoRename(FakeAdapter::default()), workspace());
        // The reference throws ChatError(400, "unsupported"); the title never changes.
        assert_eq!(chat.rename("Not allowed"), Err((400, "unsupported")));
        assert_ne!(chat.title(), "Not allowed");
        chat.dispose("test");
    }

}

#[path = "queue_links.rs"]
mod queue_links;
