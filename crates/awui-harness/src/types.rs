//! The normalized events and status every adapter states (`harness/types.ts`), and the two
//! traits that keep the chat registry from being typed against one adapter: a chat talks to a
//! `LiveChat`, and the registry opens one through an `Adapter`.
use serde::{Deserialize, Serialize};


/// Serde's `skip_serializing_if` takes a predicate. The reference's optional capability booleans are
/// omitted when false, not serialized as false, because the client checks `=== true` too.
fn is_false(value: &bool) -> bool {
    !*value
}
/// One picture a prompt or a result carried, already in the image store.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ImageRef {
    pub id: String,
    #[serde(rename = "mimeType")]
    pub mime_type: String,
}

/// What a harness offers, declared honestly so clients hide what is absent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Capabilities {
    #[serde(rename = "supportsSteer")]
    pub supports_steer: bool,
    #[serde(rename = "supportsFollowUp")]
    pub supports_follow_up: bool,
    #[serde(rename = "supportsThinkingLevel")]
    pub supports_thinking_level: bool,
    #[serde(rename = "supportsCompact")]
    pub supports_compact: bool,
    #[serde(rename = "supportsExtensions")]
    pub supports_extensions: bool,
    #[serde(rename = "supportsInteractiveRequests")]
    pub supports_interactive_requests: bool,
    #[serde(rename = "supportsRename")]
    pub supports_rename: bool,
    #[serde(rename = "supportsModelSelection")]
    pub supports_model_selection: bool,
    #[serde(rename = "supportsFork")]
    pub supports_fork: bool,
    /// Whether a session's branches can be listed. The page offers its branch picker on this.
    #[serde(rename = "supportsBranches")]
    pub supports_branches: bool,
    /// A session can be opened read-only (a briefing writer reads a chat as a record).
    #[serde(rename = "supportsReadOnlyOpen")]
    pub supports_read_only_open: bool,
    /// The harness itself is read-only: its chats never write.
    #[serde(rename = "readOnlyHarness")]
    pub read_only_harness: bool,
    /// Per-session OAuth account pin: a native command, not a global setting.
    #[serde(rename = "supportsAccountSelection")]
    pub supports_account_selection: bool,
    #[serde(rename = "supportsHandoff")]
    pub supports_handoff: bool,
    #[serde(rename = "supportsRewind")]
    pub supports_rewind: bool,
    #[serde(rename = "supportsHtmlRender")]
    pub supports_html_render: bool,
    #[serde(rename = "supportsQueueEdit")]
    pub supports_queue_edit: bool,
    /// Steers are observable in flight but cannot be edited individually.
    #[serde(rename = "readOnlySteering", default, skip_serializing_if = "is_false")]
    pub read_only_steering: bool,
    #[serde(rename = "supportsPermissionMode")]
    pub supports_permission_mode: bool,
    /// Empty thinkingLevel clears an override. Absent means unsupported, as the reference's fake.
    #[serde(rename = "supportsThinkingDefault", default, skip_serializing_if = "is_false")]
    pub supports_thinking_default: bool,
    /// Visible primary roles may be picked when a chat starts.
    #[serde(rename = "supportsAgentSelection", default, skip_serializing_if = "is_false")]
    pub supports_agent_selection: bool,
    #[serde(rename = "supportsResumeCommand")]
    pub supports_resume_command: bool,
    #[serde(rename = "jobsSurviveRestart")]
    pub jobs_survive_restart: bool,
    /// Whether the header shows the project's own name as a link that starts a chat in it.
    /// The page reads this to decide whether that link exists at all.
    #[serde(rename = "supportsProjectFolders")]
    pub supports_project_folders: bool,
    /// The harness's chats only make sense on the web UI; terminal clients omit it from their lists.
    #[serde(rename = "webOnly")]
    pub web_only: bool,
}

impl Default for Capabilities {
    fn default() -> Self {
        Self {
            supports_steer: true,
            supports_follow_up: true,
            supports_thinking_level: true,
            supports_compact: true,
            supports_extensions: true,
            supports_interactive_requests: true,
            supports_rename: true,
            supports_model_selection: true,
            supports_fork: true,
            supports_branches: true,
            supports_read_only_open: true,
            read_only_harness: false,
            supports_account_selection: false,
            supports_handoff: true,
            supports_rewind: true,
            supports_html_render: false,
            supports_queue_edit: true,
            read_only_steering: false,
            // The stand-in offers the three modes below (`config.permissionModes`), so the
            // composer draws its picker; the reference's fake declares the same.
            supports_permission_mode: true,
            supports_resume_command: false,
            jobs_survive_restart: false,
            supports_thinking_default: false,
            supports_agent_selection: false,
            supports_project_folders: true,
            web_only: false,
        }
    }
}

/// One harness's row in the sidebar and the Settings dialog.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HarnessStatus {
    pub id: String,
    #[serde(rename = "displayName")]
    pub display_name: String,
    #[serde(rename = "baseId", skip_serializing_if = "Option::is_none")]
    pub base_id: Option<String>,
    pub available: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(rename = "versionDetail", skip_serializing_if = "Option::is_none")]
    pub version_detail: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    pub warnings: Vec<String>,
    pub capabilities: Capabilities,
    pub overrides: serde_json::Map<String, serde_json::Value>,
    pub accent: String,
}

/// One prompt's token counts, as the provider reported them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub struct StepUsage {
    pub input: u64,
    pub output: u64,
    #[serde(rename = "cacheRead")]
    pub cache_read: u64,
    #[serde(rename = "cacheWrite")]
    pub cache_write: u64,
    /// What the harness says the step cost, in USD. `None` when it did not price it, which the
    /// usage report counts as unpriced rather than as free.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost: Option<f64>,
}

/// A native session's accumulated usage (`HarnessUsage`). Zero cost and unspecified cost are different.
#[derive(Clone,Debug,Default,PartialEq)]
pub struct HarnessUsage {
    pub turns:u64,
    pub steps:u64,
    pub input:u64,
    pub cached_input:u64,
    pub cache_write:u64,
    pub output:u64,
    pub cost:Option<f64>,
}
impl HarnessUsage {
    pub fn to_json(&self)->serde_json::Value {serde_json::json!({"turns":self.turns,"steps":self.steps,"input":self.input,"cachedInput":self.cached_input,"cacheWrite":self.cache_write,"output":self.output,"cost":self.cost})}
    /// A later unpriced call makes the total unpriced. Every token line still contributes normally.
    pub fn add_turn(&mut self,turns:u64,steps:u64,step:&StepUsage,cost:Option<f64>){
        let first=self.turns==0;
        self.turns+=turns;self.steps+=steps;self.input+=step.input;self.cached_input+=step.cache_read;self.cache_write+=step.cache_write;self.output+=step.output;
        self.cost=if first&&cost.is_some(){cost}else if cost.is_none(){None}else{Some(self.cost.unwrap_or(0.0)+cost.unwrap_or(0.0))};
    }
}

/// One session the harness's own store lists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeSession {
    pub native_id: String,
    pub title: String,
    pub updated_at: Option<i64>,
    pub message_count: Option<u32>,
}

/// One model call in a harness's own transcript, without starting that harness.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize)]
pub struct UsageEntry {
    pub at: i64,
    pub model: Option<String>,
    pub input: i64,
    #[serde(rename = "cachedInput")]
    pub cached_input: i64,
    #[serde(rename = "cacheWrite")]
    pub cache_write: i64,
    pub output: i64,
    pub cost: Option<f64>,
}

/// Everything an adapter tells the server about a chat.
#[derive(Debug, Clone, PartialEq)]
pub enum HarnessEvent {
    UserMessage {
        text: String,
        image_count: Option<u32>,
        /// Image references the prompt kept (`ImageRef{id,mimeType}`). Send the bytes to the image
        /// store once and never inline them here; the start screen's handoff must have everything.
        images: Vec<serde_json::Value>,
        source: Option<&'static str>,
        /// Set when a harness echoes a steer as an inline row inside the current run, not a new prompt.
        interjected: bool,
    },
    AssistantStart {
        model: Option<String>,
    },
    AssistantDelta {
        field: DeltaField,
        delta: String,
    },
    AssistantEnd {
        text: String,
        thinking: String,
        error: Option<String>,
        usage: Option<StepUsage>,
    },
    /// A harness asking the server to start a delegated child (the fake's delegate script;
    /// a real harness reaches the same service through the orchestration endpoint).
    Delegate {
        title: String,
        brief: String,
    },
    /// A prompt the harness refused before it ran (pi's "already processing"): the row the
    /// server optimistically recorded is taken back, and the message is the harness's own.
    Rejected {
        message: String,
    },
    /// The model's guess at the person's next prompt, sent after the run settled.
    PromptSuggestion {
        text: String,
    },
    /// A compaction the harness started (`active`) or finished. A finished one is followed by
    /// the harness's own notice, which is the lasting boundary in the transcript.
    Compacting {
        active: bool,
    },
    /// A harness's own status line: a provider wait, a retry counter, a compaction. Absent text
    /// clears the line, which is how a wait ends.
    ExtensionStatus {
        key: String,
        text: Option<String>,
    },
    /// The harness's queue as it stands: steering (taken during a run) and follow-ups (after it).
    Queue {
        steering: Vec<String>,
        follow_up: Vec<String>,
    },
    /// A call began. Said again for one still running, it replaces what the row said: a harness that shows a call
    /// while its arguments are being written says it once more when they are whole.
    ToolStart {
        tool_call_id: String,
        name: String,
        args: serde_json::Value,
    },
    /// The next piece of a call's output, or what it reports while it runs. Only a harness that streams true
    /// deltas (Codex's `outputDelta`) says output this way: it is added to what the call already printed.
    ToolUpdate {
        tool_call_id: String,
        output: String,
        /// What the call reports while it runs (a delegation's `progress`, a job's state); a
        /// harness that streams only output leaves it absent.
        details: Option<serde_json::Value>,
    },
    /// Everything a call has printed so far (Pi's `partialResult`, an ACP update's content): it replaces
    /// what stood there. Said as a delta, each update would repeat all the ones before it.
    ToolOutput {
        tool_call_id: String,
        output: String,
        details: Option<serde_json::Value>,
    },
    ToolEnd {
        tool_call_id: String,
        output: String,
        is_error: bool,
        /// The call's structured result, where a harness puts the machine-readable part a
        /// row is built from (a background job's id and state, a diff, a plan).
        details: Option<serde_json::Value>,
    },
    /// Background jobs reporting in between calls: every call holding one shows how it stands now.
    JobReports {
        jobs: Vec<serde_json::Value>,
    },
    /// Background agent runs reporting in: the call that started them shows it.
    SubagentReports {
        reports: Vec<serde_json::Value>,
    },
    /// The harness's reading of its context window changed: the chat reads it back through `context()`.
    ContextChanged,
    /// The harness's todo list changed on its own; the chat reads it back through `todos()`.
    TodosChanged,
    /// Pictures a call's result carried (a read of a screenshot): the chat keeps them and
    /// puts only their ids on the row, so a snapshot never carries the bytes.
    ToolImages {
        tool_call_id: String,
        images: Vec<InlineImage>,
    },
    Fatal {
        message: String,
    },
    /// A harness-cancelled extension dialog is already resolved on its side.
    RequestCancelled {
        request_id: String,
        /// What the card then reads, in the harness's words when it has some ("answered elsewhere").
        outcome: String,
    },
    Notice {
        level: NoticeLevel,
        text: String,
    },
    /// The harness telling its own agent that a background task ended: a notice, never a prompt.
    TaskNotice {
        text: String,
        /// It woke an idle agent, so the work after it is a turn of its own.
        wakes: bool,
    },
    /// A notice displayed outside the current turn's work, even while it is running.
    AmbientNotice {
        level: NoticeLevel,
        text: String,
    },
    /// Subscription windows the harness just reported. It is replaced, never inferred from tokens.
    Limits(serde_json::Value),
    /// What an extension injected as a displayed message (pi-book's recall): a labelled row whose
    /// full text sits behind a disclosure, unlike a plain notice's one line.
    ExtensionMessage {
        level: NoticeLevel,
        title: String,
        text: String,
        detail: String,
        /// The detail is the harness's own Markdown (pi-book's recall), drawn as such instead of
        /// verbatim — the protocol's `detailFormat: "markdown"`.
        markdown: bool,
    },
    Title {
        title: String,
    },
    Session {
        native_id: String,
    },
    /// A resumed session's transcript, replayed by the harness while it opened. It belongs above anything
    /// said since, and only a harness that `replays_on_open` sends it.
    History { items: Vec<serde_json::Value> },
    /// A live model/role/config update from the server-side adapter.
    Config { config: serde_json::Value },
    Busy,
    Settled,
    /// A reopened chat's harness finished starting. It leaves Starting only: a prompt already sent while it
    /// started, or a run the harness took up itself, ends with its own `Settled`.
    Ready,
    /// The harness is asking the person something (an approval, a question) and will not
    /// continue until it is answered.
    Request(InteractionRequest),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeltaField {
    Text,
    Thinking,
}

impl DeltaField {
    pub fn as_str(self) -> &'static str {
        match self {
            DeltaField::Text => "text",
            DeltaField::Thinking => "thinking",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoticeLevel {
    Info,
    Warning,
    Error,
}

impl NoticeLevel {
    pub fn as_str(self) -> &'static str {
        match self {
            NoticeLevel::Info => "info",
            NoticeLevel::Warning => "warning",
            NoticeLevel::Error => "error",
        }
    }
}

/// A request a chat raises and waits on (an approval, a question).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct InteractionRequest {
    pub id: String,
    pub kind: String,
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub options: Option<Vec<String>>,
    /// A line under each option, where the harness describes them (Claude Code's questions).
    #[serde(rename = "optionDetails", skip_serializing_if = "Option::is_none")]
    pub option_details: Option<Vec<String>>,
    /// A value the person must not be shown back (a sudo password): the card masks it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub secret: Option<bool>,
    #[serde(rename = "createdAt")]
    pub created_at: i64,
}

/// A harness that can open a chat (`HarnessAdapter` in the reference).
///
/// Deliberately small: what the registry needs to label a chat, open one, and declare what it
/// supports. Anything wider would drag the reference's whole surface in at once, and the point
/// of this trait today is that a second implementation can exist at all.
pub trait Adapter: Send + Sync {
    /// The id `config.yml` and the protocol use (`claude`, `fake`).
    fn id(&self) -> &str;
    /// What a session row and the header call it.
    fn display_name(&self) -> &str;
    /// What it offers, declared honestly so clients hide what is absent.
    fn capabilities(&self) -> Capabilities;
    /// Stop any owned shared process this adapter keeps (a shared server), if it has one.
    fn shutdown_shared(&self) {}
    /// Adapters whose saved session resumes durably (Pi, omp, DSH, stdio Codex, owned OpenCode, the test adapter) opt in.
    fn supports_idle_resume(&self) -> bool { false }
    /// An ACP adapter checks a saved agent without exposing its transport or child list.
    fn is_acp(&self) -> bool { false }
    fn same_acp_agent(&self, _agent: &awui_core::user_config::AcpAgentDef) -> Option<bool> { None }
    /// Whether there is no live child to replace; only ACP adapters distinguish this.
    fn acp_idle(&self) -> Option<bool> { None }
    /// The row the harness list shows. The default is an available harness that reports no
    /// version; one that can be discovered overrides it rather than the caller special-casing it.
    fn status(&self) -> HarnessStatus {
        HarnessStatus {
            id: self.id().to_string(),
            display_name: self.display_name().to_string(),
            base_id: awui_core::user_config::instance_base_of(self.id()).map(str::to_string),
            available: true,
            version: None,
            version_detail: None,
            reason: None,
            warnings: Vec::new(),
            capabilities: self.capabilities(),
            overrides: serde_json::Map::new(),
            accent: "link".to_string(),
        }
    }
    /// The row after asking the harness's CLI whether it is here and which version it is. Slow (it starts a child), so
    /// only the harness list and a recheck ask; an adapter whose `status()` already asks needs nothing more.
    fn discover(&self) -> HarnessStatus { self.status() }
    /// The cheap row routes may draw before the adapter's own discovery probe has
    /// run. It must not start a child process; the background probe replaces it with
    /// `status()` once it answers. Adapters that already know a refusal state it here.
    fn provisional_status(&self) -> HarnessStatus {
        HarnessStatus {
            id: self.id().to_string(),
            display_name: self.display_name().to_string(),
            base_id: awui_core::user_config::instance_base_of(self.id()).map(str::to_string),
            available: true,
            version: None,
            version_detail: None,
            reason: None,
            warnings: Vec::new(),
            capabilities: self.capabilities(),
            overrides: serde_json::Map::new(),
            accent: "link".to_string(),
        }
    }
    /// The sessions this harness already has on disk, for projects inside `roots`, newest
    /// first and capped. Empty by default: a harness that keeps no store of its own lists none.
    /// Bind any per-file listing progress to this server's state folder. No harness session is written.
    fn bind_state_dir(&self, _dir: &std::path::Path) {}
    fn recent_sessions(&self, _roots: &[std::path::PathBuf], _limit: usize) -> Vec<SessionRow> {
        Vec::new()
    }
    /// The rows a sidebar draws now: an adapter whose list costs a child process may answer from the last one and ask
    /// again behind it (`bind_listing_changed` tells when that changed something). Only for drawing. Whoever decides by
    /// the list (a resume, a search, usage, another computer) reads `recent_sessions`, which asks the harness.
    fn sidebar_sessions(&self, roots: &[std::path::PathBuf], limit: usize) -> Vec<SessionRow> { self.recent_sessions(roots, limit) }
    /// Called when an ask behind `sidebar_sessions` brought back other rows than it had answered with.
    fn bind_listing_changed(&self, _hook: crate::listing_cache::ListingChanged) {}
    /// The server's own hidden writer sessions stay out of the browser's list. The
    /// underlying harness transcript is not deleted or rewritten.
    fn hidden_session_ids(&self) -> std::collections::BTreeSet<String> { std::collections::BTreeSet::new() }
    /// Register an owned hidden session. Implementations that retain recent sessions
    /// must exclude it from `recent_sessions`, as `hidden_session_ids` states.
    fn hide_session(&self, _native_id: &str) {}
    /// Whether opening a session replays its conversation over the wire, so a resume can show a
    /// record the server has not read from disk.
    fn replays_on_open(&self) -> bool {
        false
    }
    /// Positive lease ownership is a hard refusal; unsupported probes admit no ownership.
    fn held_elsewhere(&self, _native_id: &str) -> Result<bool, String> { Ok(false) }
    /// A session's transcript for searching every chat: as `history`, unless that costs more than a file read.
    fn search_history(&self, cwd: &std::path::Path, native_id: &str) -> Vec<serde_json::Value> { self.history(cwd, native_id) }
    /// The same transcript shared out of the cache, for a search that only reads it.
    fn search_shared(&self, cwd: &std::path::Path, native_id: &str) -> Option<std::sync::Arc<Vec<serde_json::Value>>> {
        self.transcript_shared(cwd, native_id)
    }
    /// A cheap token that changes when a session's saved transcript changes, so a cached
    /// search text misses an edited file even while a short listing cache holds the row.
    fn search_stamp(&self, _cwd: &std::path::Path, _native_id: &str) -> Option<String> { None }

    /// The current saved row for a session whose source changed under a cached listing, when a
    /// cheap single-file read can supply it. None keeps the listing's row.
    fn session_row(&self, _cwd: &std::path::Path, _native_id: &str) -> Option<SessionRow> { None }
    /// One session's transcript, as items, read from this harness's own store. Empty when the
    /// store holds no such session, which a resume route turns into a 404 rather than an empty chat.
    fn history(&self, _cwd: &std::path::Path, _native_id: &str) -> Vec<serde_json::Value> {
        Vec::new()
    }
    /// What the store holds from before the compaction a session's transcript starts at (the notice stamped `at`), for
    /// a harness whose transcript starts there. One that keeps the compaction in its place has nothing apart.
    fn earlier(&self, _cwd: &std::path::Path, _native_id: &str, _at: Option<i64>) -> Vec<serde_json::Value> { Vec::new() }
    /// The same transcript shared out of a cache when this harness caches parsed files, so
    /// several readers (preview, search, open) do not deep-clone the item tree per call. The
    /// default wraps `history` in a fresh share and caches nothing.
    fn transcript_shared(&self, cwd: &std::path::Path, native_id: &str) -> Option<std::sync::Arc<Vec<serde_json::Value>>> {
        Some(std::sync::Arc::new(self.history(cwd, native_id)))
    }
    /// The name the harness itself keeps for a session, when it has one. Never its first prompt: the chat
    /// falls back to that itself.
    fn stored_title(&self, _cwd: &std::path::Path, _native_id: &str) -> Option<String> { None }
    /// The argv that resumes this session in the harness's own CLI, when its store holds the
    /// session for this folder; None when nothing is saved, which the route turns into a 404.
    fn resume_command(&self, _cwd: &std::path::Path, _native_id: &str) -> Option<Vec<String>> {
        None
    }
    /// The calls a harness's own session store recorded (the reference's readUsage).
    fn native_usage(&self, _cwd: &std::path::Path, _native_id: &str) -> Vec<UsageEntry> {
        Vec::new()
    }
    /// Subscription windows this harness reports, in the shared wire shape and without account ids.
    /// No method means this harness does not publish limits, which is not an error.
    fn usage_limits(&self) -> Option<serde_json::Value> { None }
    /// Project-scoped models and primary agents for a start screen, before a chat exists.
    fn project_catalog(&self, _cwd: &std::path::Path) -> Option<serde_json::Value> { None }
    /// Drop any model list held in memory, so the next `project_catalog` asks the harness (the picker's Refresh).
    fn forget_models(&self) {}
    /// Stored provider accounts as opaque provider/index pairs, never identities or tokens.
    /// None means this harness cannot select one; the live-chat pin gate then says unsupported.
    fn accounts(&self, _cwd: &std::path::Path) -> Option<Vec<serde_json::Value>> { None }
    /// The harness's own default model and reasoning level, for those first choices.
    fn default_model(&self, _cwd: &std::path::Path) -> Option<serde_json::Value> { None }
    /// One isolated session copy through `through_turns`, or through an explicit abandoned leaf.
    /// Writers must create a new native session; they never modify the source file.
    fn fork_session(&self, _cwd: &std::path::Path, _native_id: &str, _through_turns: u32) -> Result<String, String> {
        Err("This harness cannot fork a native session".to_string())
    }
    /// A normalized portable transcript, written only as a new native session. Adapters return
    /// the new id; the manager opens it with `history` and never receives a second live seed.
    fn seed_session(&self, _cwd: &std::path::Path, _seed: &crate::handoff::Seed) -> Result<String, String> {
        Err("This harness cannot start a session from a transcript".to_string())
    }
    fn branches(&self, _cwd: &std::path::Path, _native_id: &str) -> Option<Vec<serde_json::Value>> { None }
    fn fork_branch(&self, _cwd: &std::path::Path, _native_id: &str, _leaf_id: &str) -> Result<String, String> {
        Err("This harness cannot fork a native branch".to_string())
    }
    /// The new-session path and normalized transcript list a deferred native open supplies.
    fn open_options(&self, _cwd: &std::path::Path) -> OpenChat { OpenChat::default() }
    /// The isolated Awui agent directory, for its own settings routes. No other harness exposes one.
    fn awui_agent_dir(&self) -> Option<std::path::PathBuf> { None }
    /// Open one chat in `cwd`, live: its handle and the events it will send. Read-only and
    /// tool scoping are launch-time guarantees, not a transcript-toolbar preference.
    fn open(
        &self,
        resume: Option<&str>,
        cwd: &std::path::Path,
        options: OpenChat,
    ) -> (Box<dyn LiveChat>, tokio::sync::mpsc::UnboundedReceiver<HarnessEvent>);
}

/// Launch-time restrictions and the per-chat tool variables. The manager mints these; the
/// adapter strips inherited credentials before applying exactly this chat's values.
#[derive(Debug, Clone, Default)]
#[must_use]
pub struct OpenChat {
    pub read_only: bool,
    /// Per-chat credentials must include both an endpoint and token. An inherited directory is
    /// never sufficient to load an extension that publishes to another chat.
    pub tool_env: Option<Vec<(String, String)>>,
    pub deferred: bool,
    /// Ask a harness that writes its own next-prompt suggestions (Claude Code) for them: a person's chat, with the setting on.
    pub suggest: bool,
    /// The permission mode the person last picked in this session: the harness goes back to it before it takes a
    /// prompt, and stays in its own when it no longer offers this one. Never beside `read_only`, a mode of its own.
    pub permission_mode: Option<String>,
}

impl OpenChat {
    /// The orchestration token this chat's tools call back with, when it was given those.
    pub(crate) fn orchestration_token(&self) -> Option<String> {
        self.tool_env.as_ref()?.iter().find(|(name, _)| name == "AWUI_ORCH_TOKEN").map(|(_, token)| token.clone())
    }
}

/// The chat an adapter hands back when its child or server never started. A prompt to it still
/// settles: the chat marks itself running on a send, and with nothing left to say `Settled` it
/// would stay running for good, past even Stop.
pub struct DeadChat {
    pub message: String,
    pub events: tokio::sync::mpsc::UnboundedSender<HarnessEvent>,
}

impl LiveChat for DeadChat {
    fn native_id(&self) -> String { String::new() }
    fn prompt(&self, _text: String, _source: Option<&'static str>) {
        let _ = self.events.send(HarnessEvent::Notice { level: NoticeLevel::Error, text: self.message.clone() });
        let _ = self.events.send(HarnessEvent::Settled);
    }
    fn stop(&self) { let _ = self.events.send(HarnessEvent::Settled); }
}

/// One open chat's side of the wire (`LiveChat` in the reference).
pub trait LiveChat: Send + Sync {
    /// The harness's own id for this session, once it has one.
    fn native_id(&self) -> String;
    /// Get a session id without a prompt, for a caller that can only name this chat by one. A harness that has its
    /// session once it is up needs nothing here; one that waits for the first prompt (OpenCode) makes it now.
    fn start_session(&self) {}
    /// Send a prompt. Returns once the harness accepted it; the events follow.
    fn prompt(&self, text: String, source: Option<&'static str>);
    /// A prompt with already-stored image references, as the reference passes attachments.
    /// Ordinary adapters simply implement the text-only path unchanged.
    fn prompt_with_images(&self, text: String, source: Option<&'static str>, _images: Vec<serde_json::Value>) { self.prompt(text, source) }
    /// An adapter rejecting content it cannot take must refuse before a prompt is sent. Existing
    /// native harnesses keep their established attachment handling; ACP adapters override this.
    fn prompt_images(&self, images: &[InlineImage]) -> Result<(), String> {
        let _ = images;
        Ok(())
    }
    /// Ask the harness to rename its own native session. False leaves the harness's title unchanged.
    fn rename(&self, _name: &str) -> bool { false }
    /// Choose one already-stored provider account in this child's auth scope.
    /// Unsupported sessions return an error; the adapter never edits auth files.
    fn pin_account(&self, _index: u32) -> Result<(), String> { Err("This session cannot choose a stored provider account".into()) }
    /// The native session record as the harness lists it after the initial handshake.
    fn history(&self) -> Vec<serde_json::Value> { Vec::new() }
    /// Rewind through the loaded /rewind-to extension, then send `text`. False means no such
    /// extension exists; it is never silently sent as a plain model prompt.
    fn rewind(&self, _turn: u64, _text: String, _images: Vec<serde_json::Value>) -> bool { false }
    /// Ask the model for the person's next prompt, read off this session without adding to it. It costs one
    /// (cached) request; the answer comes as `PromptSuggestion`, and only while no newer turn has begun.
    fn suggest_prompt(&self) {}
    /// Ask the harness to stop the run it is doing. A no-op where it cannot.
    fn stop(&self);
    /// How full the context window is, when the harness can say: what the ring draws and what the
    /// sparkline remembers. Read after a run, as the reference does.
    /// `None` when it cannot say just now (the last reading stays), JSON null when the window is unknown.
    fn context(&self) -> Option<serde_json::Value> {
        None
    }
    /// The same in the middle of a run, every few seconds: a harness that counts the whole session to
    /// answer leaves its parts out here.
    fn context_quick(&self) -> Option<serde_json::Value> {
        self.context()
    }
    /// The session's own usage reading, when the harness states one (the reference's
    /// `getUsage`): the chat prefers it over adding up this run's `usage` frames.
    fn usage(&self) -> Option<serde_json::Value> {
        None
    }
    /// Put a prompt after the current run. False when the harness has no such queue.
    /// Ask the harness to compact its context. True when it started.
    fn compact(&self, _instructions: Option<&str>) -> bool {
        false
    }
    fn follow_up(&self, _text: String) -> bool {
        false
    }
    /// Put a prompt into the current run. False when the harness cannot steer.
    fn steer(&self, _text: String) -> bool {
        false
    }
    /// Steer with image references. Existing adapters keep their text-only behavior by default.
    fn steer_with_images(&self, text: String, _images: Vec<serde_json::Value>) -> bool { self.steer(text) }
    /// Follow-up with image references; the text-only queued path is unchanged otherwise.
    fn follow_up_with_images(&self, text: String, _images: Vec<serde_json::Value>) -> bool { self.follow_up(text) }
    /// Replace the queued prompts the harness holds. Only harnesses that declare
    /// supportsQueueEdit do this; false leaves the editor hidden.
    fn replace_queue(&self, _steering: &[String], _follow_up: &[String]) -> bool { false }
    /// The slash commands this harness offers. `/rewind-to` is never among them: it is Edit's and
    /// Retry's, and run by hand it would move the session without the chat knowing.
    fn commands(&self) -> Vec<serde_json::Value> {
        Vec::new()
    }
    /// The models this harness offers, when it states them itself.
    fn models(&self) -> Option<serde_json::Value> {
        None
    }
    /// Re-read the models the harness offers. False when it cannot (nothing changes).
    fn refresh_models(&self) -> bool {
        false
    }
    /// Ask the harness to change its permission mode. False when it cannot: the chat then says the
    /// change was rejected (`422 config_rejected`) instead of showing a mode the harness never took.
    fn set_permission_mode(&self, _mode: &str) -> bool {
        false
    }
    /// The harness's todo list as it stands, when the harness keeps one. A harness that has no
    /// such list answers empty, and a chat shows none.
    fn todos(&self) -> Vec<TodoItem> {
        Vec::new()
    }
    /// Answer the harness's own request, in the protocol's answer shape
    /// (`{kind:"select", value}`, `{kind:"confirm", confirmed}`). The adapter maps its own
    /// option words onto its own wire; the chat never learns a harness's dialect.
    fn respond(&self, _request_id: &str, _answer: serde_json::Value) {}
    /// No stale live writer remains after the chat closes. Async-only transports may override.
    fn dispose(&self) {}

    /// A waiting `form` request's own HTML, for the opaque-origin page the person fills in.
    /// Only a harness that asks by form (omp's `ask`) implements it.
    fn form_html(&self, _request_id: &str) -> Option<String> {
        None
    }
    /// The full model, reasoning and primary-agent choices this open chat exposes.
    fn config(&self) -> Option<serde_json::Value> { None }
    /// Apply one of model, thinkingLevel or agent. False means refusal, never a claimed
    /// setting the harness did not accept.
    fn set_config(&self, _patch: &serde_json::Value) -> bool { false }
    /// Read a native subagent session, if its parent is this chat's own native
    /// session. Harnesses without native subagent sessions return `None`.
    fn subagent_transcript(&self, _parent: &str, _child: &str) -> Option<Vec<serde_json::Value>> { None }
    /// The transcript file of a run whose harness reported none: where it keeps them beside the session.
    fn subagent_file(&self, _run: &serde_json::Value) -> Option<std::path::PathBuf> { None }
    /// Whether raw harness tool names reach the generic agent-card fold.
    fn raw_tool_names(&self) -> bool { false }
    /// An ACP declared coarse category. Kept inside the adapter because not every harness states one.
    fn tool_kind(&self, _tool_call_id: &str) -> Option<&'static str> { None }
    /// Idle-resume check: a folder-valid saved session, no active turn, queue, dialog, compaction or child.
    /// Absent means false: only a harness with verified durable resume opts in.
    fn can_park(&self, _cwd: &std::path::Path) -> bool { false }
}

/// One picture a harness's result carried, still base64 as its wire sent it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InlineImage {
    pub mime_type: String,
    pub data: String,
}

/// An attachment ready for a harness's wire. The routes hand over stored references (`{id, mimeType}`), so an adapter
/// that reads only `data` would send an empty picture, and one that ignores the list would drop it unseen.
pub fn inline_image(image: &serde_json::Value) -> Result<InlineImage, String> {
    use serde_json::Value;
    let picture = match image.get("data").and_then(Value::as_str) {
        Some(data) => InlineImage { mime_type: image.get("mimeType").and_then(Value::as_str).unwrap_or("image/png").to_string(), data: data.to_string() },
        None => {
            let stored = image.get("id").and_then(Value::as_str).and_then(awui_core::image_store::stored_image).ok_or("an attached image is missing")?;
            InlineImage { mime_type: stored.mime_type, data: base64::Engine::encode(&base64::engine::general_purpose::STANDARD, stored.bytes) }
        }
    };
    if picture.data.is_empty() || !matches!(picture.mime_type.as_str(), "image/png" | "image/jpeg" | "image/gif" | "image/webp") {
        return Err("an attached image is not a supported raster image".into());
    }
    Ok(picture)
}

/// Every attachment of a prompt, or why it cannot go: half of them is not the prompt the person sent.
pub fn inline_images(images: &[serde_json::Value]) -> Result<Vec<InlineImage>, String> { images.iter().map(inline_image).collect() }

/// One item of a harness's own todo list, as the status stack and the snapshot show it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TodoItem {
    pub text: String,
    /// The harness's own word: `pending`, `in_progress`, `completed`, …
    pub status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub phase: Option<String>,
}

/// One session a harness keeps on disk, before it is a sidebar row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionRow {
    /// The harness's own id for the session.
    pub native_id: String,
    pub title: String,
    /// The folder it ran in, when the store records one.
    pub cwd: Option<String>,
    /// Last activity, in milliseconds since the epoch.
    pub updated_at: Option<i64>,
}

/// Why a frame could not be written to `agent`. A closed pipe only means the child is gone, and
/// "Broken pipe (os error 32)" in a chat says that to nobody.
pub(crate) fn write_problem(agent: &str, error: &std::io::Error) -> String {
    if error.kind() == std::io::ErrorKind::BrokenPipe { format!("{agent} is not running") } else { error.to_string() }
}

#[cfg(test)]
mod dead_chat_tests {
    use super::*;

    #[tokio::test]
    async fn a_chat_that_never_started_settles_a_prompt_and_a_stop() {
        let (events, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let chat = DeadChat { message: "could not start".into(), events };
        chat.prompt("hello".into(), None);
        assert_eq!(rx.recv().await, Some(HarnessEvent::Notice { level: NoticeLevel::Error, text: "could not start".into() }));
        assert_eq!(rx.recv().await, Some(HarnessEvent::Settled));
        chat.stop();
        assert_eq!(rx.recv().await, Some(HarnessEvent::Settled));
    }

    #[test]
    fn a_closed_pipe_reads_as_an_agent_that_is_gone() {
        assert_eq!(write_problem("pi", &std::io::Error::from(std::io::ErrorKind::BrokenPipe)), "pi is not running");
        assert_eq!(write_problem("pi", &std::io::Error::other("disk full")), "disk full");
    }
}
