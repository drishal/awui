//! Thin blocking HTTP transport over `awui-api`'s endpoint builders and response decoding.
//! ureq owns sockets, timeouts, and redirects; no protocol shapes or server paths live here.
//! The optional credential header is shared with streaming but never printed or returned.
use awui_api::{
    self as api, ApiError, Bootstrap, ChatConfig, ChatSnapshot, GithubCheck, GithubChecks, GithubPrResponse, GithubStatus,
    CompareRequest, CompareResponse, DelegatedTask, Health, InteractionAnswer, PrCreateRequest, PrCreateResult, PrDraft, PrDraftRequest, PrRepairRequest, PrSnapshot,
    PrStack, PrStackCreateRequest, PrStackCreated, PrStackMergeRequest, PrStackMerged, PrTourGuide, PrWatch, PrWatchRequest, PullRequestRef, Race,
    RaceCleanupRequest, RaceCleanupResult, RaceMemberDiff, RaceWinnerRequest, RaceWinnerResult, Response, ResumeOptions, ReviewThread, SecondOpinion, SecondOpinionResult,
    ServerTheme, SessionsOverview, SideChat, Workspace,
ResumeCommand,

};
/// The new chat after a handoff. The snapshot follows SSE, rather than being edited locally.
#[derive(Debug, Clone, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HandoffResult {
    pub chat_id: String,
    pub snapshot: ChatSnapshot,
    pub how: String,
    pub turns: u64,
    #[serde(default)]
    pub fallback: Option<String>,
}

/// The usage-limit route's handoff result; waiting answers without a new chat.
#[derive(Debug, Clone, Default, serde::Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct FallbackAnswer {
    pub chat_id: Option<String>,
}
/// What a continue-on transfer made on the linked computer: the proxy chat here, the target's
/// snapshot, and the ref and worktree the bundle landed as (for the panel's line).
#[derive(Debug, Clone, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContinueOnResult {
    pub chat_id: String,
    pub snapshot: ChatSnapshot,
    #[serde(default)]
    pub handoff_ref: Option<String>,
    #[serde(default)]
    pub worktree: Option<String>,
    #[serde(default)]
    pub head: Option<String>,
}
/// What a bring-back fetched: one ref in the source repository, and the head it points at.
#[derive(Debug, Clone, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BringBackResult {
    pub ref_: String,
    #[serde(default)]
    pub head: Option<String>,
    #[serde(default)]
    pub size: Option<u64>,
}
use serde::de::DeserializeOwned;
use serde_json::Value;
use std::collections::HashMap;
use std::fmt;
use std::sync::Mutex;
use std::time::Duration;

/// Keep the blocking client's original public name while sharing its exact variants with sans-IO callers.
pub type ClientError = ApiError;
const DEFAULT_TIMEOUT: Duration = Duration::from_secs(30);
/// Above every bound a single read sets, so each still refuses in its own words.
const ATTENDED_BODY_BYTES: u64 = 64 * 1024 * 1024;
const STOPPED_WAITING: &str = "stopped waiting for its answer";

thread_local! { static ALIVE: std::cell::RefCell<Option<std::rc::Rc<dyn Fn() -> bool>>> = const { std::cell::RefCell::new(None) }; }

/// Keep this thread awake through its own blocking calls. Every call it makes from now on runs on a worker, and `alive`
/// is called about every 20 ms until the answer is there; when it says false the call fails at once, though the server
/// may still finish it. For a UI thread; the SSE streams have threads of their own.
pub fn keep_alive(alive: Option<std::rc::Rc<dyn Fn() -> bool>>) { ALIVE.with(|slot| *slot.borrow_mut() = alive); }

#[derive(Clone)]
pub(crate) struct ExtraHeader {
    pub name: String,
    pub value: String,
}

#[derive(Clone)]
pub(crate) struct StreamConfig {
    pub base: String,
    pub header: Option<ExtraHeader>,
    pub agent: ureq::Agent,
}

/// Construction options. Debug names the header but never prints its value.
#[derive(Clone)]
pub struct ClientBuilder {
    base: String,
    header: Option<ExtraHeader>,
    timeout: Duration,
}

impl fmt::Debug for ClientBuilder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ClientBuilder")
            .field("base", &self.base)
            .field("extra_header", &self.header.as_ref().map(|header| &header.name))
            .field("timeout", &self.timeout)
            .finish()
    }
}

/// A created project's shell. Only the server's opaque identifier crosses into its subsequent routes.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalCreated {
    pub id: String,
    pub created_at: i64,
}

impl ClientBuilder {
    /// Add one caller-supplied header, such as `Cookie`, to every request including SSE.
    /// No cookie store exists: credentials are not persisted or replayed to another origin.
    pub fn with_header(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.header = Some(ExtraHeader { name: name.into(), value: value.into() });
        self
    }

    /// Set the whole-call budget for non-stream requests, including body reads.
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// Validate the base URL and credential syntax before spawning any request.
    pub fn build(self) -> Result<Client, ClientError> {
        let base = valid_base(&self.base)?;
        if let Some(header) = &self.header {
            api::validate_header(&header.name, &header.value)?;
        }
        let config = ureq::Agent::config_builder()
            .user_agent("awui-client")
            .proxy(None)
            .max_redirects(0)
            .timeout_global(Some(self.timeout))
            .timeout_connect(Some(self.timeout.min(Duration::from_secs(10))))
            .timeout_recv_response(Some(self.timeout))
            .timeout_per_read(Some(self.timeout))
            .http_status_as_error(false)
            .build();
        Ok(Client {
            inner: std::sync::Arc::new(ClientInner {
                base,
                header: self.header,
                agent: config.into(),
                // One mutating call keeps one key across a lost-answer retry; another body gets another.
                keys: Mutex::<HashMap<String, String>>::new(HashMap::new()),
            }),
            key: None,
        })
    }
}

struct ClientInner {
    base: String,
    header: Option<ExtraHeader>,
    agent: ureq::Agent,
    keys: Mutex<HashMap<String, String>>,
}

/// A cheap-to-clone connection-pool handle. It retains configured headers only for requests.
#[derive(Clone)]
pub struct Client {
    inner: std::sync::Arc<ClientInner>,
    /// The receipt every change this handle asks for carries, when the call names none of its own (`keyed`).
    key: Option<std::sync::Arc<str>>,
}

/// Ends a client's calls in flight (`Client::interrupter`); the only way to stop a blocking call early.
#[derive(Debug, Clone)]
pub struct Interrupter(ureq::Agent);

impl Interrupter {
    /// Close every connection the client holds, failing its blocked call now rather than at its timeout.
    pub fn interrupt(self) {
        self.0.shutdown();
    }
}

impl fmt::Debug for Client {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Client").field("base", &self.inner.base).finish_non_exhaustive()
    }
}

impl Client {
    /// Create a blocking client with a 30-second whole-call timeout.
    pub fn new(base: impl Into<String>) -> Result<Self, ClientError> {
        Self::builder(base).build()
    }

    /// Configure one extra header or the request timeout.
    pub fn builder(base: impl Into<String>) -> ClientBuilder {
        let base = base.into();
        ClientBuilder { base: base.trim_end_matches('/').to_string(), header: None, timeout: DEFAULT_TIMEOUT }
    }

    /// Confirm this is awui, not an unrelated program on the recorded port.
    pub fn health(&self) -> Result<Health, ClientError> {
        self.decode(self.execute(api::endpoints::health(), None))
    }

    /// The server-scoped Settings document. A native window supplies harness rows separately from bootstrap.
    pub fn settings(&self) -> Result<api::ServerSettings, ClientError> {
        self.decode(self.execute(api::endpoints::settings_get(), None))
    }

    /// The server-filtered MCP inventory behind Settings → Connectors. No local configuration,
    /// process or credential store is read; the shape's boundary carries no arguments, env values
    /// or header values by construction (`api::mcp_inventory`).
    pub fn mcp_inventory(&self) -> Result<api::mcp_inventory::McpInventory, ClientError> {
        self.decode(self.execute(api::endpoints::mcp_inventory(), None))
    }

    /// The same settings response as raw JSON for a native structured editor. The standard
    /// typed calls above remain unchanged; this keeps explicit null role targets intact.
    pub fn settings_value(&self) -> Result<Value, ClientError> {
        self.decode(self.execute(api::endpoints::settings_get(), None))
    }

    /// A save response as raw JSON, for rebasing the native structured editor.
    pub fn save_settings_value(&self, patch: &Value) -> Result<Value, ClientError> {
        self.decode(self.execute(api::endpoints::settings_save(patch)?, None))
    }

    /// Save only changed Settings keys. The complete returned document is the next draft baseline.
    pub fn save_settings(&self, patch: &Value) -> Result<api::ServerSettings, ClientError> {
        self.decode(self.execute(api::endpoints::settings_save(patch)?, None))
    }

    /// `GET /api/invites`: the limited-session invitations and the grants they may carry.
    pub fn invites(&self) -> Result<api::invite::InvitesReply, ClientError> {
        self.decode(self.execute(api::endpoints::invites(), None))
    }

    /// `POST /api/invites`: mint one invitation; the returned path carries the one-time secret.
    pub fn create_invite(&self, name: &str, grants: &[String]) -> Result<api::invite::InviteCreated, ClientError> {
        let body = serde_json::json!({ "name": name, "grants": grants });
        self.decode(self.execute(api::endpoints::create_invite(&body)?, None))
    }

    /// `DELETE /api/invites/{id}`: revoke one at once.
    pub fn revoke_invite(&self, id: &str) -> Result<(), ClientError> {
        self.discard(self.execute(api::endpoints::revoke_invite(id), None))
    }

    /// One probe of the saved tool-card backend.
    pub fn normalizer_test(&self) -> Result<api::NormalizerProbe, ClientError> {
        self.decode(self.execute(api::endpoints::normalizer_test()?, None))
    }

    /// Ask one harness again now (Settings → Agents' Check again); the answer is its fresh row.
    pub fn harness_check(&self, harness_id: &str) -> Result<api::HarnessStatus, ClientError> {
        self.decode(self.execute(api::endpoints::harness_check(harness_id)?, None))
    }

    /// Where the first-run setup stands and what each agent still needs; `fresh` asks the agents again.
    pub fn setup(&self, fresh: bool) -> Result<api::SetupInfo, ClientError> {
        self.decode(self.execute(api::endpoints::setup(fresh), None))
    }

    /// Record setup as `completed`, `skipped` or `pending`.
    pub fn save_setup(&self, status: &str) -> Result<api::SetupInfo, ClientError> {
        self.decode(self.execute(api::endpoints::setup_save(status)?, None))
    }

    /// Start an agent's own login, or give up on the one that waits.
    pub fn setup_sign_in(&self, harness_id: &str, start: bool) -> Result<api::SetupInfo, ClientError> {
        self.decode(self.execute(api::endpoints::setup_sign_in(harness_id, start)?, None))
    }

    /// The Awui harness's isolated provider settings. Provider keys are never in the answer.
    pub fn awui_settings(&self) -> Result<api::AwuiSettingsSnapshot, ClientError> {
        self.decode(self.execute(api::endpoints::awui_settings_get(), None))
    }

    /// Replace the Awui providers, and share or unshare Pi's login when `shareAuth` is given.
    pub fn save_awui_settings(&self, body: &Value) -> Result<api::AwuiSettingsSnapshot, ClientError> {
        self.decode(self.execute(api::endpoints::awui_settings_save(body)?, None))
    }

    /// Scores and prices for the Compare chart; the server fetched them, not this client.
    pub fn model_scores(&self) -> Result<api::ModelScoresResponse, ClientError> {
        self.decode(self.execute(api::endpoints::model_scores(), None))
    }

    /// The Add an ACP agent dialog's registry feed; the server fetched it, not this client.
    pub fn acp_registry(&self) -> Result<api::AcpRegistryResponse, ClientError> {
        self.decode(self.execute(api::endpoints::acp_registry(), None))
    }

    /// Which static command names this server's machine can run. No path is returned.
    pub fn acp_detect(&self, commands: &[String]) -> Result<api::AcpDetectResponse, ClientError> {
        self.decode(self.execute(api::endpoints::acp_detect(commands)?, None))
    }

    /// One saved ACP agent's handshake probe, by its config.yml id.
    pub fn acp_test(&self, id: &str) -> Result<api::AcpAgentProbe, ClientError> {
        self.decode(self.execute(api::endpoints::acp_test(id)?, None))
    }

    /// Project-relative source paths for a file picker, bounded by the server's own file query.
    pub fn project_files(&self, workspace_id: &str, query: &str) -> Result<Value, ClientError> {
        self.decode(self.execute(api::endpoints::project_files(workspace_id, query), None))
    }
    /// The chat's editable lead/worker plan. Explicit Confirm—not Save—is the only start.
    pub fn chat_plan(&self, chat_id: &str) -> Result<Value, ClientError> {
        self.decode(self.execute(api::endpoints::chat_plan(chat_id), None))
    }
    pub fn edit_chat_plan(&self, chat_id: &str, action: Option<&str>, body: &Value) -> Result<Value, ClientError> {
        self.decode(self.execute(api::endpoints::edit_chat_plan(chat_id, action, body)?, None))
    }

    /// The typed file listing behind Go to file and the @mention picker: ranked and bounded by the server.
    pub fn project_file_list(&self, workspace_id: &str, query: &str) -> Result<api::FileList, ClientError> {
        self.decode(self.execute(api::endpoints::project_files(workspace_id, query), None))
    }

    /// A listed project file's bounded read: its size, lines, binary state and truncation.
    pub fn project_file_view(&self, workspace_id: &str, path: &str) -> Result<api::FileView, ClientError> {
        self.decode(self.execute(api::endpoints::project_file(workspace_id, path), None))
    }

    /// A listed raster image's exact bytes (at most 20 MiB), typed by the server rather than this transport.
    pub fn project_media(&self, workspace_id: &str, path: &str) -> Result<Vec<u8>, ClientError> {
        let response = self.execute(api::endpoints::project_media(workspace_id, path), None)?;
        let (status, bytes) = read_bounded_response(response, api::endpoints::MAX_MEDIA_BYTES, "media body", 20)?;
        if (200..300).contains(&status) { Ok(bytes) } else { Err(api::server_error(status, &bytes)) }
    }

    /// Add one new file through the raw upload route; the bytes reach the server unchanged.
    pub fn project_upload(&self, workspace_id: &str, name: &str, bytes: &[u8], content_type: &str) -> Result<api::FileUpload, ClientError> {
        let request = api::endpoints::project_upload(workspace_id, name, content_type, bytes)?;
        self.decode(self.execute_raw(request))
    }

    /// Send a recording to the server's configured transcription provider; the audio stays in memory.
    /// A rate-limited or invalid query is the caller's error and keeps the server's words.
    pub fn transcribe_voice(&self, bytes: &[u8], mime: &str, duration_ms: Option<u32>, language: Option<&str>) -> Result<api::VoiceTranscript, ClientError> {
        let query = api::TranscribeVoiceQuery { mime: mime.to_string(), duration_ms, language: language.map(str::to_string) };
        if bytes.is_empty() { return Err(ClientError::Decode("The recording is empty".into())); }
        if bytes.len() > api::VOICE_MAX_BYTES { return Err(ClientError::Decode(format!("Recordings can be up to {} MB", api::VOICE_MAX_BYTES / 1024 / 1024))); }
        self.decode(self.execute_raw(api::endpoints::transcribe_voice(&query, bytes.to_vec())))
    }

    /// Ask the server's configured speech provider to read one reply aloud as WAV, which a native client plays directly; the audio bytes stay in memory.
    pub fn speak(&self, text: &str) -> Result<Vec<u8>, ClientError> {
        let request = api::endpoints::speak_voice(text, Some(api::SpeakFormat::Wav))?;
        let (status, body) = read_response(self.execute(request, None)?)?;
        if (200..300).contains(&status) { Ok(body) } else { Err(api::server_error(status, &body)) }
    }

    /// Read pieces of a reply in order on a worker thread. It keeps one piece ahead: a piece is asked for while the one
    /// before it plays, and nothing more is spoken (or paid for) until that piece is taken. An error ends the reading;
    /// dropping the receiver ends the worker.
    pub fn read_aloud(&self, pieces: Vec<String>) -> std::sync::mpsc::Receiver<Result<Vec<u8>, String>> {
        let (tx, rx) = std::sync::mpsc::sync_channel(0);
        // The server gives its speech provider 60 seconds, longer than this client waits for anything else.
        let patient = ClientBuilder { base: self.inner.base.clone(), header: self.inner.header.clone(), timeout: Duration::from_secs(65) }.build();
        std::thread::spawn(move || {
            let client = match patient { Ok(client) => client, Err(error) => { let _ = tx.send(Err(error.to_string())); return } };
            for piece in pieces {
                let audio = client.speak(&piece).map_err(|error| match error { ClientError::Http { message, .. } => message, other => other.to_string() });
                let failed = audio.is_err();
                if tx.send(audio).is_err() || failed { break; }
            }
        });
        rx
    }

    /// The project's managed Git checkouts; only folders that still exist are listed.
    pub fn worktrees(&self, workspace_id: &str) -> Result<Vec<api::worktree::WorktreeInfo>, ClientError> {
        Ok(self.decode::<api::worktree::WorktreeList>(self.execute(api::worktree::worktrees(workspace_id), None))?.worktrees)
    }

    /// Create one managed checkout. The key is stable for one name-and-base attempt, so a retried press cannot
    /// create a second tree.
    pub fn create_worktree(&self, workspace_id: &str, name: &str, base: &str, setup: bool, key: Option<&str>) -> Result<api::worktree::WorktreeCreated, ClientError> {
        self.decode(self.execute(api::worktree::create_worktree(workspace_id, name, base, setup)?, key))
    }

    /// Run the project's trusted `awui.yml` setup command in one of its own checkouts.
    pub fn setup_worktree(&self, workspace_id: &str, tree_id: &str) -> Result<api::worktree::RunResult, ClientError> {
        self.decode(self.execute(api::worktree::setup_worktree(workspace_id, tree_id)?, None))
    }

    /// Remove one managed checkout; the server refuses a dirty tree and says why.
    pub fn prune_worktree(&self, workspace_id: &str, tree_id: &str) -> Result<(), ClientError> {
        self.discard(self.execute(api::worktree::prune_worktree(workspace_id, tree_id), None))
    }

    /// Check out an existing pull request's head into a new managed tree, looked up by number server-side.
    pub fn checkout_pr(&self, workspace_id: &str, pr: u32, name: &str) -> Result<api::worktree::WorktreeCreated, ClientError> {
        self.decode(self.execute(api::worktree::checkout_pr(workspace_id, pr, name)?, None))
    }

    /// The project's checked-in `awui.yml` status, or `None` when it has none.
    pub fn project_config(&self, workspace_id: &str) -> Result<Option<api::worktree::ProjectConfigStatus>, ClientError> {
        Ok(self.decode::<api::worktree::ProjectConfigReply>(self.execute(api::worktree::project_config(workspace_id), None))?.config)
    }

    /// Trust one exact version of the project's `awui.yml`, named by the hash the picker was shown.
    pub fn trust_project_config(&self, workspace_id: &str, hash: &str) -> Result<Value, ClientError> {
        self.decode(self.execute(api::worktree::trust_project_config(workspace_id, hash)?, None))
    }

    /// Save a project's icon pick for every device; the folded icon answers, or null when nothing shows.
    pub fn set_project_icon(&self, workspace_id: &str, pick: &api::project_icon::ProjectIconPick) -> Result<Option<api::project_icon::ProjectIcon>, ClientError> {
        Ok(self.decode::<api::project_icon::ProjectIconReply>(self.execute(api::project_icon::set_project_icon(workspace_id, pick)?, None))?.icon)
    }

    /// Drop a project's icon pick: the badge goes back to the logo, the detected glyph, or its letter.
    pub fn clear_project_icon(&self, workspace_id: &str) -> Result<Option<api::project_icon::ProjectIcon>, ClientError> {
        Ok(self.decode::<api::project_icon::ProjectIconReply>(self.execute(api::project_icon::clear_project_icon(workspace_id), None))?.icon)
    }

    /// The repository's own raster logo bytes, when the server found one inside the project.
    pub fn project_logo(&self, workspace_id: &str) -> Result<Vec<u8>, ClientError> {
        let request = api::project_icon::project_logo(workspace_id);
        let response = self.execute(request, None)?;
        let (status, bytes) = read_bounded_response(response, 5 * 1024 * 1024 + 16, "logo body", 5)?;
        if (200..300).contains(&status) { Ok(bytes) } else { Err(api::server_error(status, &bytes)) }
    }

    /// The items from before the compaction a chat starts at, and whether the oldest were left out.
    pub fn earlier_conversation(&self, chat_id: &str) -> Result<Value, ClientError> {
        self.decode(self.execute(api::endpoints::earlier_conversation(chat_id), None))
    }

    /// One delegated run's own transcript items, as the server folds them from the harness's file.
    pub fn agent_transcript(&self, chat_id: &str, tool_id: &str, run_id: &str) -> Result<Value, ClientError> {
        self.decode(self.execute(api::endpoints::agent_transcript(chat_id, tool_id, run_id), None))
    }

    /// A chat's harness-provided slash commands; merging with awui's own is the client's view model.
    pub fn chat_commands(&self, chat_id: &str) -> Result<Value, ClientError> {
        self.decode(self.execute(api::endpoints::chat_commands(chat_id), None))
    }

    /// A project-relative source file. The server resolves and confines the path inside its workspace.
    pub fn project_file(&self, workspace_id: &str, path: &str) -> Result<Value, ClientError> {
        self.decode(self.execute(api::endpoints::project_file(workspace_id, path), None))
    }

    /// The usage report: totals, per-day bars, harnesses, models and the chats that used the most.
    pub fn usage_report(&self, days: u32) -> Result<Value, ClientError> {
        self.decode(self.execute(api::endpoints::usage_report(days), None))
    }

    /// The usage report, re-read from the session files when `refresh` (the dialog's Refresh button).
    pub fn usage_report_refreshed(&self, days: u32, refresh: bool) -> Result<Value, ClientError> {
        self.decode(self.execute(api::endpoints::usage_report_refreshed(days, refresh), None))
    }
    /// Read this chat's delegated tasks, unwrapped for the Active work view model.
    pub fn chat_tasks(&self, chat_id: &str) -> Result<Vec<DelegatedTask>, ClientError> {
        let response: api::DelegatedTasks = self.decode(self.execute(api::endpoints::chat_tasks(chat_id), None))?;
        Ok(response.tasks)
    }

    /// Cancel a running delegated subtree. The server decides whether the task may still stop.
    pub fn cancel_task(&self, chat_id: &str, task_id: &str) -> Result<(), ClientError> {
        self.decode::<Value>(self.execute(api::endpoints::cancel_task(chat_id, task_id)?, None)).map(|_| ())
    }

    /// Read a checkpoint's file effects without changing the working tree.
    pub fn checkpoint_preview(&self, chat_id: &str, turn: u64) -> Result<Value, ClientError> {
        self.decode(self.execute(api::endpoints::checkpoint_preview(chat_id, turn), None))
    }

    /// Restore only paths chosen by the person. The receipt lets the inverse put them back.
    pub fn checkpoint_restore(&self, chat_id: &str, turn: u64, paths: &[String]) -> Result<Value, ClientError> {
        let body = serde_json::json!({"paths": paths});
        let key = self.idempotency_key("POST", &format!("/api/chats/{chat_id}/checkpoints/{turn}/restore"), &body)?;
        self.decode(self.execute_at_with_body(api::endpoints::checkpoint_restore(chat_id, turn, &body)?, &self.inner.base, Some(&key), &body))
    }

    /// Reverse the previous selected-file restore with the server's returned tree.
    pub fn checkpoint_put_back(&self, chat_id: &str, tree: &str, paths: &[String]) -> Result<Value, ClientError> {
        let body = serde_json::json!({"tree": tree, "paths": paths});
        let key = self.idempotency_key("POST", &format!("/api/chats/{chat_id}/checkpoints/put-back"), &body)?;
        self.decode(self.execute_at_with_body(api::endpoints::checkpoint_put_back(chat_id)?, &self.inner.base, Some(&key), &body))
    }

    /// Reusable bot profiles, not the instructions or memory records their sessions own.
    pub fn bots(&self) -> Result<Vec<Value>, ClientError> { self.decode(self.execute(api::endpoints::bots(), None)) }
    pub fn create_bot(&self, body: Value) -> Result<Value, ClientError> { self.decode(self.execute(api::endpoints::create_bot(&body)?, None)) }
    pub fn patch_bot(&self, bot_id: &str, body: Value) -> Result<Value, ClientError> { self.decode(self.execute(api::endpoints::patch_bot(bot_id, &body)?, None)) }
    pub fn delete_bot(&self, bot_id: &str) -> Result<Value, ClientError> { self.decode(self.execute(api::endpoints::delete_bot(bot_id), None)) }
    /// The `lineups` or `recipes` a native server keeps (404 on one without them).
    pub fn shelf(&self, kind: &str) -> Result<Value, ClientError> { self.decode(self.execute(api::endpoints::shelf(kind), None)) }
    pub fn put_shelf(&self, kind: &str, id: &str, body: Value) -> Result<Value, ClientError> { self.decode(self.execute(api::endpoints::put_shelf(kind, id, &body)?, None)) }
    pub fn delete_shelf(&self, kind: &str, id: &str) -> Result<Value, ClientError> { self.decode(self.execute(api::endpoints::delete_shelf(kind, id), None)) }
    /// One bot's memory rows, as the server holds them.
    pub fn bot_revisions(&self, bot_id: &str) -> Result<Value, ClientError> { self.decode(self.execute(api::endpoints::bot_revisions(bot_id), None)) }
    pub fn restore_bot_revision(&self, bot_id: &str, revision: u64, body: Value) -> Result<Value, ClientError> { self.decode(self.execute(api::endpoints::restore_bot_revision(bot_id, revision, &body)?, None)) }
    pub fn bot_memory(&self, bot_id: &str) -> Result<Value, ClientError> { self.decode(self.execute(api::endpoints::bot_memory(bot_id), None)) }
    /// Apply one Memory-tab row operation; the answer carries the memory and its logged change.
    pub fn bot_memory_row(&self, bot_id: &str, body: Value) -> Result<Value, ClientError> { self.decode(self.execute(api::endpoints::bot_memory_row(bot_id, &body)?, None)) }
    /// Every accepted memory change for one bot, newest first.
    pub fn bot_memory_changes(&self, bot_id: &str) -> Result<Value, ClientError> { self.decode(self.execute(api::endpoints::bot_memory_changes(bot_id), None)) }
    /// Undo one accepted memory change, once; the answer is the memory as it stands.
    pub fn undo_bot_memory_change(&self, bot_id: &str, change_id: &str) -> Result<Value, ClientError> { self.decode(self.execute(api::endpoints::undo_bot_memory_change(bot_id, change_id)?, None)) }
    /// The global About you every bot's injection shares.
    pub fn about_you(&self) -> Result<Value, ClientError> { self.decode(self.execute(api::endpoints::about_you(), None)) }
    pub fn save_about_you(&self, body: Value) -> Result<Value, ClientError> { self.decode(self.execute(api::endpoints::save_about_you(&body)?, None)) }
    pub fn harness_models_raw(&self, harness_id: &str, workspace_id: &str) -> Result<Value, ClientError> { self.decode(self.execute(api::endpoints::harness_models_raw(harness_id, workspace_id), None)) }

    /// The shared memory book's status, project id, listing, chapter text, changes, note edit and undo.
    pub fn memory_status(&self) -> Result<api::memory::MemoryStatus, ClientError> { self.decode(self.execute(api::endpoints::memory_status(), None)) }
    pub fn memory_project(&self, chat: Option<&str>, workspace: Option<&str>) -> Result<api::memory::MemoryProject, ClientError> { self.decode(self.execute(api::endpoints::memory_project(chat, workspace), None)) }
    pub fn memory_list(&self, scope: Option<&str>, project: Option<&str>, query: Option<&str>) -> Result<api::memory::MemoryList, ClientError> { self.decode(self.execute(api::endpoints::memory_list(scope, project, query), None)) }
    pub fn memory_chapter(&self, rel: &str) -> Result<api::memory::MemoryChapterText, ClientError> { self.decode(self.execute(api::endpoints::memory_chapter(rel), None)) }
    pub fn memory_changes(&self) -> Result<api::memory::MemoryChanges, ClientError> { self.decode(self.execute(api::endpoints::memory_changes(), None)) }
    pub fn memory_note(&self, body: &Value) -> Result<api::memory::MemoryNoteResult, ClientError> { self.decode(self.execute(api::endpoints::memory_note(body)?, None)) }
    pub fn memory_undo(&self, id: &str) -> Result<api::memory::MemoryUndoResult, ClientError> { self.decode(self.execute(api::endpoints::memory_undo(id)?, None)) }

    pub fn routines(&self) -> Result<Value, ClientError> { self.decode(self.execute(api::endpoints::routines(), None)) }
    pub fn routine_runs(&self, limit: u32) -> Result<Value, ClientError> { self.decode(self.execute(api::endpoints::routine_runs(limit), None)) }
    pub fn put_routine(&self, body: Value) -> Result<Value, ClientError> { self.decode(self.execute(api::endpoints::save_routine(&body)?, None)) }
    pub fn run_routine(&self, id: &str) -> Result<Value, ClientError> { self.decode(self.execute(api::endpoints::run_routine(id)?, None)) }
    pub fn delete_routine(&self, id: &str) -> Result<Value, ClientError> { self.decode(self.execute(api::endpoints::delete_routine(id), None)) }
    pub fn heartbeats(&self) -> Result<Value, ClientError> { self.decode(self.execute(api::endpoints::heartbeats(), None)) }
    pub fn delete_heartbeat(&self, id: &str) -> Result<Value, ClientError> { self.decode(self.execute(api::endpoints::delete_heartbeat(id), None)) }

    /// Board room summaries for the read-only native room list.
    pub fn rooms(&self) -> Result<Vec<Value>, ClientError> { self.decode(self.execute(api::endpoints::rooms(), None)) }

    /// One Board room's bounded snapshot. Event streaming belongs to a later live-room pass.
    pub fn room(&self, room_id: &str) -> Result<Value, ClientError> { self.decode(self.execute(api::endpoints::room(room_id), None)) }

    /// Post a room message only after the person has explicitly submitted it.
    pub fn room_message(&self, room_id: &str, text: &str, mentions: &[String]) -> Result<Value, ClientError> {
        let mut body = serde_json::json!({"text": text, "mentions": mentions});
        let key = self.idempotency_key("POST", &format!("/api/rooms/{room_id}/messages"), &body)?;
        body["clientId"] = serde_json::Value::String(key.clone());
        self.decode(self.execute_at_with_body(api::endpoints::room_message(room_id, &body)?, &self.inner.base, Some(&key), &body))
    }
    /// Stop this room's turn and its queued work, on the person's explicit press.
    pub fn room_stop(&self, room_id: &str) -> Result<Value, ClientError> { self.decode(self.execute(api::endpoints::room_stop(room_id)?, None)) }
    pub fn room_cancel_queued(&self, room_id: &str, turn_id: &str) -> Result<Value, ClientError> { self.decode(self.execute(api::endpoints::room_cancel_queued(room_id, turn_id), None)) }

    /// Answer a request a room's bot raised; no answer is inferred from a transcript.
    pub fn room_answer(&self, room_id: &str, request_id: &str, answer: Value) -> Result<Value, ClientError> {
        let body = serde_json::json!({"answer": answer});
        self.decode(self.execute(api::endpoints::room_answer(room_id, request_id, &body)?, None))
    }

    pub fn room_events(&self, room_id: &str) -> Result<RoomEvents, ClientError> { self.room_events_from(room_id, None) }

    /// One reconnecting stream of the room's portable events, never a harness's private wire.
    pub fn room_events_from(&self, room_id: &str, last_event_id: Option<u64>) -> Result<RoomEvents, ClientError> {
        let config = self.stream_config();
        let mut request = self.inner.agent.get(format!("{}/api/rooms/{}/events", config.base, api::path_segment(room_id))).header("Accept", "text/event-stream");
        if let Some(header) = config.header { request = request.header(&header.name, &header.value); }
        if let Some(last_event_id)=last_event_id { request = request.header("Last-Event-ID", last_event_id.to_string()); }
        let response = request.call().map_err(|error| ClientError::Transport(error.to_string()))?;
        let status = response.status().as_u16();
        if !(200..300).contains(&status) { let bytes = awui_api::read_bounded(response.into_body().into_reader(), awui_api::MAX_BODY_BYTES)?; return Err(awui_api::server_error(status, &bytes)); }
        Ok(RoomEvents { reader: response.into_body().into_reader(), parser: api::FrameParser::new(), done: false })
    }
}

/// A bounded room SSE body. Every frame parses through the shared SSE parser; a JSON event stays protocol data.
pub struct RoomEvents {
    reader: ureq::BodyReader<'static>,
    parser: api::FrameParser,
    done: bool,
}

impl RoomEvents {
    /// `Ok(None)` is a blocking-read timeout, not a closed room.
    pub fn next_event(&mut self) -> Result<Option<Value>, ClientError> {
        loop {
            if let api::ParseOutcome::Frame(frame) = self.parser.next()? {
                if frame.event == "heartbeat" { self.done = false; continue; }
                let event: Value = serde_json::from_str(&frame.data).map_err(|error| ClientError::Decode(format!("room SSE JSON: {error}")))?;
                if event.get("type").and_then(Value::as_str) == Some("disposed") { self.done = true; }
                return Ok(Some(event));
            }
            if self.done { return Ok(None); }
            let mut chunk = [0_u8; 64 * 1024];
            match std::io::Read::read(&mut self.reader, &mut chunk) {
                Ok(0) => return Err(ClientError::Transport("room stream ended".into())),
                Ok(count) => self.parser.push(&chunk[..count])?,
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(error) if matches!(error.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => return Ok(None),
                Err(error) => return Err(ClientError::Transport(error.to_string())),
            }
        }
    }
}

impl Client {
    /// Read the parent's side-chat metadata without starting or resuming any child.
    /// Read the parent's side-chat metadata without starting or resuming any child.
    pub fn create_room(&self, body: &Value) -> Result<Value, ClientError> { self.decode(self.execute(api::endpoints::create_room(body)?, None)) }
    pub fn patch_room(&self, room_id: &str, body: &Value) -> Result<Value, ClientError> { self.decode(self.execute(api::endpoints::patch_room(room_id, body)?, None)) }
    pub fn patch_member(&self, room_id: &str, member_id: &str, body: &Value) -> Result<Value, ClientError> { self.decode(self.execute(api::endpoints::patch_member(room_id, member_id, body)?, None)) }
    pub fn add_member(&self, room_id: &str, body: &Value) -> Result<Value, ClientError> { self.decode(self.execute(api::endpoints::add_member(room_id, body)?, None)) }
    pub fn remove_member(&self, room_id: &str, member_id: &str) -> Result<Value, ClientError> { self.decode(self.execute(api::endpoints::remove_member(room_id, member_id), None)) }
    pub fn reset_member(&self, room_id: &str, member_id: &str) -> Result<Value, ClientError> { self.decode(self.execute(api::endpoints::reset_member(room_id, member_id)?, None)) }

    /// The room's Markdown transcript, as text (bounded like every other body).
    pub fn room_export(&self, room_id: &str) -> Result<String, ClientError> {
        let response = self.execute(api::endpoints::room_export(room_id), None)?;
        let (status, bytes) = read_bounded_response(response, 10 * 1024 * 1024, "room export", 10)?;
        if !(200..300).contains(&status) { return Err(api::server_error(status, &bytes)); }
        String::from_utf8(bytes).map_err(|_| ClientError::Decode("the room export was not UTF-8".into()))
    }

    pub fn side_chats(&self, chat_id: &str) -> Result<Vec<SideChat>, ClientError> {
        let response: api::SideChats = self.decode(self.execute(api::endpoints::side_chats(chat_id), None))?;
        Ok(response.side_chats)
    }

    /// Read all comparison summaries; the view model filters by the current workspace.
    pub fn races(&self) -> Result<Vec<Race>, ClientError> {
        let response: api::Races = self.decode(self.execute(api::endpoints::races(), None))?;
        Ok(response.races)
    }

    /// Read one comparison as the panel draws it: each member's status, counts and answer.
    pub fn race(&self, id: &str) -> Result<Race, ClientError> {
        self.decode(self.execute(api::endpoints::race(id), None))
    }

    /// Start one prompt in one isolated worktree per chosen harness. The Idempotency-Key is
    /// stable for the same body, so a retried press cannot create a second set of worktrees.
    pub fn compare(&self, request: &CompareRequest) -> Result<CompareResponse, ClientError> {
        let body = serde_json::to_value(request).map_err(|error| ClientError::Decode(format!("compare request could not be encoded: {error}")))?;
        // The receipt derives from the complete serialized body, so a retried press with the
        // same inputs reuses it and any change of them is a new attempt, as the web dialog does.
        let key = self.idempotency_key("POST", "/api/compare", &body)?;
        self.decode(self.execute_at_with_body(api::endpoints::compare(request)?, &self.inner.base, Some(&key), &body))
    }
    /// Mark the member kept, or also apply its change into the project's working tree.
    pub fn race_winner(&self, id: &str, request: &RaceWinnerRequest) -> Result<RaceWinnerResult, ClientError> {
        self.decode(self.execute(api::endpoints::race_winner(id, request)?, None))
    }

    /// Remove the losers git agrees to drop; anything with uncommitted work is kept and said so.
    pub fn race_cleanup(&self, id: &str, request: &RaceCleanupRequest) -> Result<RaceCleanupResult, ClientError> {
        self.decode(self.execute(api::endpoints::race_cleanup(id, request)?, None))
    }

    /// Read one member's change to a file against the race's fork point, bounded by the server.
    pub fn race_member_diff(&self, id: &str, chat_id: &str, path: &str) -> Result<RaceMemberDiff, ClientError> {
        self.decode(self.execute(api::endpoints::race_member_diff(id, chat_id, path), None))
    }

    /// Ask another harness about one turn; the answer comes back as the record and its chat.
    pub fn ask_second_opinion(&self, chat_id: &str, turn: u64, harness: &str, ask: &str) -> Result<SecondOpinionResult, ClientError> {
        let ask = ask.trim();
        let body = serde_json::json!({"turn":turn,"harness":harness,"ask":ask});
        let key = self.idempotency_key("POST", &format!("/api/chats/{chat_id}/second-opinion"), &body)?;
        self.decode(self.execute_at_with_body(api::endpoints::second_opinion(chat_id, turn, harness, ask)?, &self.inner.base, Some(&key), &body))
    }

    /// Read the chat's second opinions and the bounded reply each currently reports.
    pub fn second_opinions(&self, chat_id: &str) -> Result<Vec<SecondOpinion>, ClientError> {
        let response: api::SecondOpinions = self.decode(self.execute(api::endpoints::second_opinions(chat_id), None))?;
        Ok(response.opinions)
    }

    /// Read pinned comments. The following methods keep mutations in the server's review store.
    pub fn review_threads(&self, chat_id: &str) -> Result<Vec<ReviewThread>, ClientError> {
        let response: api::ReviewThreads = self.decode(self.execute(api::endpoints::review_threads(chat_id), None))?;
        Ok(response.threads)
    }

    pub fn review_create(&self, chat_id: &str, anchor: &api::ReviewAnchor, text: &str) -> Result<ReviewThread, ClientError> { self.decode(self.execute(api::endpoints::review_create(chat_id, anchor, text)?, None)) }
    pub fn review_reply(&self, chat_id: &str, thread_id: &str, text: &str) -> Result<ReviewThread, ClientError> { self.decode(self.execute(api::endpoints::review_reply(chat_id, thread_id, text)?, None)) }
    pub fn review_status(&self, chat_id: &str, thread_id: &str, status: &str) -> Result<ReviewThread, ClientError> { self.decode(self.execute(api::endpoints::review_status(chat_id, thread_id, status)?, None)) }
    /// One owning chat's stored page, captured by the server's own browser into its image store.
    /// The answer carries `{id,url,console,width,height}`; the image bytes arrive through `image`.
    pub fn render_preview(&self, page_path: &str, theme: &Value, appearance: &str, width: u32, scale: f64) -> Result<Value, ClientError> {
        self.decode(self.execute(api::endpoints::render_preview(page_path, theme, appearance, width, scale)?, None))
    }
    /// Pin one of this chat's rendered pages to a bot or room; the server answers the pinned page.
    pub fn pin_page(&self, owner_kind: &str, owner_id: &str, chat_id: &str, render_id: &str) -> Result<Value, ClientError> {
        self.decode(self.execute(api::endpoints::pin_page(owner_kind, owner_id, chat_id, render_id)?, None))
    }
    /// One bot or room's pinned pages (`{pages: [...]}`); each page carries its versions and live guest links.
    pub fn team_pages(&self, owner_kind: &str, owner_id: &str) -> Result<Value, ClientError> {
        self.decode(self.execute(api::endpoints::team_pages(owner_kind, owner_id)?, None))
    }
    /// Unpin one page from its bot or room; the server revokes that pin's guest links with it.
    pub fn unpin_page(&self, owner_kind: &str, owner_id: &str, render_id: &str) -> Result<(), ClientError> {
        self.discard(self.execute(api::endpoints::unpin_page(owner_kind, owner_id, render_id)?, None))
    }
    pub fn review_delete(&self, chat_id: &str, thread_id: &str) -> Result<(), ClientError> { self.discard(self.execute(api::endpoints::review_delete(chat_id, thread_id), None)) }
    pub fn review_reanchor(&self, chat_id: &str, moves: &Value) -> Result<Value, ClientError> { self.decode(self.execute(api::endpoints::review_reanchor(chat_id, moves)?, None)) }
    pub fn review_send(&self, chat_id: &str, stale: &[String]) -> Result<awui_api::ReviewSendResult, ClientError> { self.decode(self.execute(api::endpoints::review_send(chat_id, stale)?, None)) }
    pub fn chat_attribution(&self, chat_id: &str) -> Result<Value, ClientError> { self.decode(self.execute(api::endpoints::chat_attribution(chat_id), None)) }
    pub fn git_status(&self, chat_id: &str) -> Result<Value, ClientError> { self.decode(self.execute(api::endpoints::git_status(chat_id), None)) }
    pub fn git_diff(&self, chat_id: &str, path: &str, side: &str) -> Result<api::GitFileDiff, ClientError> { self.decode(self.execute(api::endpoints::git_diff(chat_id, path, side), None)) }
    pub fn git_write(&self, chat_id: &str, operation: &str, body: &Value) -> Result<Value, ClientError> { self.decode(self.execute(api::endpoints::git_write(chat_id, operation, body)?, None)) }


    /// Read branch and upstream facts without attempting to push or contact a harness.
    pub fn github_status(&self, workspace_id: &str) -> Result<GithubStatus, ClientError> {
        self.decode(self.execute(api::endpoints::github_status(workspace_id), None))
    }

    /// The server's confirmed CI rows, unwrapped for the native view model.
    pub fn github_checks(&self, workspace_id: &str) -> Result<Vec<GithubCheck>, ClientError> {
        let response: GithubChecks = self.decode(self.execute(api::endpoints::github_checks(workspace_id), None))?;
        Ok(response.checks)
    }

    /// Read the branch's PR, or `None` when GitHub has none for this branch.
    pub fn github_pr(&self, workspace_id: &str) -> Result<Option<PullRequestRef>, ClientError> {
        let response: GithubPrResponse = self.decode(self.execute(api::endpoints::github_pr(workspace_id), None))?;
        Ok(response.pr)
    }

    /// Push the server-identified branch once. Refreshed upstream facts are returned as data.
    pub fn github_push(&self, workspace_id: &str) -> Result<GithubStatus, ClientError> {
        self.decode(self.execute(api::endpoints::github_push(workspace_id)?, None))
    }

    /// Create only a pull request. No push, merge or harness call is implied by this method.
    pub fn github_create_pr(&self, workspace_id: &str, title: &str, base: &str, body: &str) -> Result<PrCreateResult, ClientError> {
        let request = PrCreateRequest { title: title.to_string(), base: base.to_string(), body: body.to_string() };
        self.decode(self.execute(api::endpoints::github_create_pr(workspace_id, &request)?, None))
    }
    /// Read saved stacks in the server's order, preserving each stack's layer order.
    pub fn pr_stacks(&self, workspace_id: &str) -> Result<Vec<PrStack>, ClientError> {
        let response: api::PrStacks = self.decode(self.execute(api::endpoints::pr_stacks(workspace_id), None))?;
        Ok(response.stacks)
    }

    /// Create one layer and return both the refreshed stack and the server's new layer record.
    pub fn pr_stack_create(&self, workspace_id: &str, request: &PrStackCreateRequest) -> Result<PrStackCreated, ClientError> {
        self.decode(self.execute(api::endpoints::pr_stack_create(workspace_id, request)?, None))
    }

    /// Forget awui's own record only. Git and pull requests are untouched by this route.
    pub fn pr_stack_delete(&self, workspace_id: &str, stack_id: &str) -> Result<(), ClientError> {
        self.discard(self.execute(api::endpoints::pr_stack_delete(workspace_id, stack_id), None))
    }

    /// Merge bottom-up. A per-layer refusal is data in the returned envelope, not discarded as an error.
    pub fn pr_stack_merge(&self, workspace_id: &str, stack_id: &str, archive: bool) -> Result<PrStackMerged, ClientError> {
        let request = PrStackMergeRequest { archive };
        self.decode(self.execute(api::endpoints::pr_stack_merge(workspace_id, stack_id, &request)?, None))
    }

/// Read the saved guide; only `regenerate: true` replaces its recorded diff.
    pub fn pr_tour(&self, workspace_id: &str, pr: u32, regenerate: bool) -> Result<PrTourGuide, ClientError> {
        self.decode(self.execute(api::endpoints::pr_tour(workspace_id, pr, regenerate), None))
    }

    /// Fill a proposal form through the chat's hidden read-only writer. No PR is created.
    pub fn pr_draft(&self, chat_id: &str, base: &str) -> Result<PrDraft, ClientError> {
        let request = PrDraftRequest { base: base.trim().to_string() };
        self.decode(self.execute(api::endpoints::pr_draft(chat_id, &request)?, None))
    }

    /// List watches owned by this chat's own native session, in the server's order.
    pub fn pr_watches(&self, chat_id: &str) -> Result<Vec<PrWatch>, ClientError> {
        let response: api::PrWatches = self.decode(self.execute(api::endpoints::pr_watches(chat_id), None))?;
        Ok(response.watches)
    }

    /// Return only a matching watch, as the web panel's first-row lookup does.
    pub fn pr_watch_for(&self, chat_id: &str, url: &str) -> Result<Option<PrWatch>, ClientError> {
        Ok(self.pr_watches(chat_id)?.into_iter().find(|watch| watch.url == url))
    }

    /// The repair snapshot is the most recent confirmed PR read held by this watch.
    pub fn pr_repair_snapshot(&self, chat_id: &str, url: &str) -> Result<Option<PrSnapshot>, ClientError> {
        Ok(self.pr_watch_for(chat_id, url)?.map(|watch| watch.last_snapshot))
    }

    /// Create one persisted watch, returning its accepted record and baseline snapshot.
    pub fn pr_watch(&self, chat_id: &str, url: &str) -> Result<PrWatch, ClientError> {
        let request = PrWatchRequest { url: url.to_string() };
        let response: api::PrWatchCreated = self.decode(self.execute(api::endpoints::pr_watch(chat_id, &request)?, None))?;
        Ok(response.watch)
    }

    /// Remove the same URL owned by this chat. False means no matching watch existed.
    pub fn pr_unwatch(&self, chat_id: &str, url: &str) -> Result<bool, ClientError> {
        let request = PrWatchRequest { url: url.to_string() };
        let response: api::PrWatchRemoved = self.decode(self.execute(api::endpoints::pr_unwatch(chat_id, &request)?, None))?;
        Ok(response.removed)
    }

    /// Start and return the new repair chat; the owning chat is not replaced or written to.
    pub fn pr_repair(&self, workspace_id: &str, url: &str, harness_id: &str) -> Result<ChatSnapshot, ClientError> {
        let request = PrRepairRequest { url: url.to_string(), harness_id: harness_id.to_string() };
        let response: api::PrRepairCreated = self.decode(self.execute(api::endpoints::pr_repair(workspace_id, &request)?, None))?;
        Ok(response.chat)
    }

    /// List projects and sessions, including live status and an approval's `asking` mark.
    pub fn sessions(&self) -> Result<SessionsOverview, ClientError> {
        self.decode(self.execute(api::endpoints::sessions(), None))
    }

    /// Alias for callers that use `list_*` for all resource reads.
    pub fn list_sessions(&self) -> Result<SessionsOverview, ClientError> {
        self.sessions()
    }

    /// Cross-session message hits and their honest transcript availability.
    pub fn search_sessions(&self, query: &str, harness_id: Option<&str>) -> Result<api::ChatSearch, ClientError> {
        self.decode(self.execute(api::endpoints::session_search(query, harness_id), None))
    }

    /// Literal text search inside a known project.
    pub fn search_project(&self, workspace_id: &str, query: &str, case_sensitive: bool) -> Result<api::ProjectSearch, ClientError> {
        self.decode(self.execute(api::endpoints::project_search(workspace_id, query, case_sensitive), None))
    }

    /// Read one preview without starting its harness.
    pub fn session_preview(&self, harness_id: &str, workspace_id: &str, session_id: &str) -> Result<api::SessionPreview, ClientError> {
        self.decode(self.execute(api::endpoints::session_preview(harness_id, workspace_id, session_id), None))
    }

    /// Change a session's marks; the answer is authoritative, with no local state fabricated.
    pub fn set_session_marks(&self, session_id: &str, change: &api::SessionMarkChange) -> Result<api::SessionMarkState, ClientError> {
        self.decode(self.execute(api::endpoints::session_marks(session_id, change)?, None))
    }

    /// Apply one reversible change to the selected sessions.
    pub fn bulk_session_marks(&self, ids: &[String], change: &api::SessionMarkChange) -> Result<std::collections::BTreeMap<String, api::SessionMarkState>, ClientError> {
        #[derive(serde::Deserialize)] struct Marks { marks: std::collections::BTreeMap<String, api::SessionMarkState> }
        let response: Marks = self.decode(self.execute(api::endpoints::bulk_session_marks(ids, change)?, None))?;
        Ok(response.marks)
    }

    /// Save the complete order the server returned, not a guessed local order.
    pub fn set_session_order(&self, harness_id: &str, workspace_id: &str, ids: &[String]) -> Result<Vec<String>, ClientError> {
        #[derive(serde::Deserialize)] struct Order { ids: Vec<String> }
        let response: Order = self.decode(self.execute(api::endpoints::session_order(harness_id, workspace_id, ids)?, None))?;
        Ok(response.ids)
    }

    /// Read harness capabilities and the server's initial UI data.
    pub fn bootstrap(&self) -> Result<Bootstrap, ClientError> {
        self.decode(self.execute(api::endpoints::bootstrap(), None))
    }
    /// The validated origin of this client, for a subsequent ownership transfer.
    pub fn base(&self) -> String { self.inner.base.to_string() }
    /// Subscription usage for the writer and target choices.
    pub fn limits(&self) -> Result<Value, ClientError> {
        self.decode(self.execute(api::endpoints::limits(), None))
    }

    /// The server's computed custom properties let a native client use the active scheme.
    /// The server's computed custom properties let a native client use the active scheme.
    pub fn theme(&self) -> Result<ServerTheme, ClientError> {
        self.decode(self.execute(api::endpoints::theme(), None))
    }

    /// The server's base16/base24 library. Choosing a scheme remains a Settings write.
    pub fn themes(&self) -> Result<api::ThemeList, ClientError> {
        self.decode(self.execute(api::endpoints::themes(), None))
    }

    /// Upload one `.yml` file's text (`ThemeLibrary`'s Upload; `id` restores a deleted theme under its id).
    pub fn create_theme_yaml(&self, yaml: &str, id: Option<&str>) -> Result<api::ThemeEntry, ClientError> {
        self.decode(self.execute(api::endpoints::theme_create_yaml(yaml, id)?, None))
    }

    /// Create a theme from a caller-built scheme (Duplicate's copy).
    pub fn create_theme_scheme(&self, scheme: &api::ThemeSchemeInput, id: Option<&str>) -> Result<api::ThemeEntry, ClientError> {
        self.decode(self.execute(api::endpoints::theme_create_scheme(scheme, id)?, None))
    }

    /// Replace one library theme's scheme; its id stays.
    pub fn update_theme(&self, id: &str, scheme: &api::ThemeSchemeInput) -> Result<api::ThemeEntry, ClientError> {
        self.decode(self.execute(api::endpoints::theme_update(id, scheme)?, None))
    }

    /// Delete one library theme; the answer carries its YAML so the caller can offer Undo.
    pub fn delete_theme(&self, id: &str) -> Result<api::ThemeDeleted, ClientError> {
        self.decode(self.execute(api::endpoints::theme_delete(id), None))
    }

    /// One library theme's normalized YAML, for Export's save dialog.
    pub fn theme_file(&self, id: &str) -> Result<String, ClientError> {
        let (status, body) = read_response(self.execute(api::endpoints::theme_file(id), None)?)?;
        if !(200..300).contains(&status) { return Err(api::server_error(status, &body)); }
        String::from_utf8(body).map_err(|_| ClientError::Decode("the theme file was not UTF-8".into()))
    }

    /// The project's folder choices. The server confines every path; this client never walks a root.
    pub fn browse_workspaces(&self, path: Option<&str>) -> Result<api::BrowseResult, ClientError> {
        self.decode(self.execute(api::endpoints::browse_workspaces(path), None))
    }
    /// A fresh chat's model, thinking and permission choices for this exact harness and folder.
    pub fn harness_models(&self, harness_id: &str, workspace_id: &str, refresh: bool) -> Result<api::ModelCatalog, ClientError> {
        self.decode(self.execute(api::endpoints::harness_models(harness_id, workspace_id, refresh), None))
    }
    /// Ask the chat's harness to re-read its models. The answer is only an acknowledgement; the
    /// refreshed catalogue reaches the picker through the session's own config event.
    pub fn refresh_chat_models(&self, chat_id: &str) -> Result<(), ClientError> {
        self.discard(self.execute(api::endpoints::chat_models_refresh(chat_id)?, None))
    }
    /// Register a chosen project, create exactly one chat with the start choices, then accept its first prompt.
    ///
    /// The receipt keys come from the create body and the message route/body, so uncertain retries reuse
    /// them against this one client rather than making a second chat on a double press.
    pub fn create_chat_with_message(&self, workspace_path: &str, choices: &Value, text: &str) -> Result<ChatSnapshot, StartChatError> {
        let init = api::endpoints::SendBody { text, mode: "normal", images: &[], attachments: &[], compact_first: false };
        self.create_chat_with_body(workspace_path, choices, &init)
    }

    /// Same first-send, honouring images and parked pastes the composer prepared.
    pub fn create_chat_with_body(&self, workspace_path: &str, choices: &Value, first: &api::endpoints::SendBody<'_>) -> Result<ChatSnapshot, StartChatError> {
        let workspace = self.open_workspace(workspace_path)?;
        let mut body = choices.as_object().cloned().unwrap_or_default();
        body.insert("workspaceId".to_string(), Value::String(workspace.id));
        // The create schema does not take this setting: patch the created, still-unsent chat as the web does.
        let permission = body.remove("permissionMode").and_then(|value| value.as_str().map(str::to_string));
        let body = Value::Object(body);
        let create = self.idempotency_key("POST", "/api/chats", &body)?;
        let chat = self.create_chat_with_key(&body, Some(&create))?;
        if let Some(mode) = permission {
            // The harness's own mode remains in force if it declines an offered pre-chat override.
            let _ = self.patch_config(&chat.chat_id, &serde_json::json!({"permissionMode": mode}));
        }
        self.send_message_body_receipt(&chat.chat_id, first).map_err(|error| StartChatError { chat: Some(chat.clone()), error })?;
        Ok(chat)
    }
    /// Accept a normal message with the same receipt for a lost-answer retry, never a repeated prompt.
    pub fn send_message_receipt(&self, chat_id: &str, text: &str) -> Result<(), ClientError> {
        let body = serde_json::json!({"text": text});
        let key = self.idempotency_key("POST", &format!("/api/chats/{chat_id}/messages"), &body)?;
        self.send_message_with_key(chat_id, text, Some(&key))
    }
    /// Start prompt with images and pastes, same keying so retry never duplicates. The start screen's
    /// first send carries the draft the user pasted or picked.
    pub fn send_message_body_receipt(&self, chat_id: &str, body: &api::endpoints::SendBody<'_>) -> Result<(), ClientError> {
        let value = serde_json::json!({
            "text": body.text,
            "images": body.images,
            "attachments": body.attachments,
        });
        let key = self.idempotency_key("POST", &format!("/api/chats/{chat_id}/messages"), &value)?;
        self.send_message_body(chat_id, body, Some(&key))
    }
    /// Open a project under the server's own roots; this starts no harness.
    pub fn open_workspace(&self, path: &str) -> Result<Workspace, ClientError> {
        self.open_workspace_with_key(path, None)
    }

    /// Every change from a headless invocation carries a receipt, not only prompts.
    pub fn open_workspace_with_key(&self, path: &str, idempotency_key: Option<&str>) -> Result<Workspace, ClientError> {
        self.decode(self.execute(api::endpoints::open_workspace(path)?, idempotency_key))
    }

    /// The request identity includes its origin, matching a full-URL HTTP request.
    /// Create a project shell at the measured grid. Only the workspace and grid are accepted by the server.
    /// The workspace-management grant authorizes this explicit trust decision; no command is run here.
    pub fn direnv_allow(&self, workspace_id: &str) -> Result<(), ClientError> {
        self.discard(self.execute(api::endpoints::direnv_allow(workspace_id)?, None))
    }

    pub fn terminal_create(&self, workspace_id: &str, cols: u16, rows: u16) -> Result<TerminalCreated, ClientError> {
        check_terminal_grid(cols, rows)?;
        self.decode(self.execute(api::endpoints::terminal_create(workspace_id, cols, rows)?, None))
    }
    /// Open a terminal on a linked target. The target chooses its own shell and environment.
    pub fn terminal_create_remote(&self, workspace_id: &str, target: &api::RemoteTerminalTarget, cols: u16, rows: u16) -> Result<TerminalCreated, ClientError> {
        check_terminal_grid(cols, rows)?;
        self.decode(self.execute(api::endpoints::terminal_create_remote(workspace_id, cols, rows, target)?, None))
    }

    /// Send one piece of user input. A terminal worker calls this serially so separate HTTP requests cannot reorder it.
    pub fn terminal_write(&self, workspace_id: &str, terminal_id: &str, data: &str) -> Result<(), ClientError> {
        validate_terminal_write(data)?;
        self.discard(self.execute(api::endpoints::terminal_write(workspace_id, terminal_id, data)?, None))
    }

    pub fn terminal_resize(&self, workspace_id: &str, terminal_id: &str, cols: u16, rows: u16) -> Result<(), ClientError> {
        check_terminal_grid(cols, rows)?;
        self.discard(self.execute(api::endpoints::terminal_resize(workspace_id, terminal_id, cols, rows)?, None))
    }

    pub fn terminal_close(&self, workspace_id: &str, terminal_id: &str) -> Result<(), ClientError> {
        self.discard(self.execute(api::endpoints::terminal_close(workspace_id, terminal_id)?, None))
    }

    pub fn open_workspace_with_key_at(&self, base: &str, path: &str, idempotency_key: Option<&str>) -> Result<Workspace, ClientError> {
        self.decode(self.execute_at(api::endpoints::open_workspace(path)?, base, idempotency_key))
    }

    /// Open a fake or real harness chat. Its model config can be patched afterwards.
    pub fn create_chat(&self, harness_id: &str, workspace_id: &str) -> Result<ChatSnapshot, ClientError> {
        self.create_chat_with(harness_id, workspace_id, None)
    }

    /// Supply a model at creation so the server's first harness start already uses it.
    pub fn create_chat_with(&self, harness_id: &str, workspace_id: &str, model: Option<&str>) -> Result<ChatSnapshot, ClientError> {
        let mut body = serde_json::json!({ "harnessId": harness_id, "workspaceId": workspace_id });
        if let Some(model) = model {
            body["model"] = serde_json::json!(model);
        }
        self.create_chat_with_key(&body, None)
    }

    /// The same creation request with the CLI's idempotency receipt.
    pub fn create_chat_with_key(&self, body: &Value, key: Option<&str>) -> Result<ChatSnapshot, ClientError> {
        self.decode(self.execute(api::endpoints::create_chat(body)?, key))
    }

    /// Resume without optional lease flags, as the terminal clients do.
    pub fn resume_chat(&self, harness_id: &str, workspace_id: &str, session_id: &str) -> Result<ChatSnapshot, ClientError> {
        self.resume_chat_with(harness_id, workspace_id, session_id, &ResumeOptions::default(), None)
    }

    /// Reclaim a native lease or ignore herdr only when the command explicitly asks.
    pub fn resume_chat_with(&self, harness_id: &str, workspace_id: &str, session_id: &str, options: &ResumeOptions, idempotency_key: Option<&str>) -> Result<ChatSnapshot, ClientError> {
        self.decode(self.execute(api::endpoints::resume_chat(harness_id, workspace_id, session_id, options)?, idempotency_key))
    }

    /// Read a complete chat, including its items and the stream cursor to subscribe after.
    pub fn get_chat(&self, chat_id: &str) -> Result<ChatSnapshot, ClientError> {
        self.decode(self.execute(api::endpoints::get_chat(chat_id), None))
    }

    /// Accept a normal prompt. Any 2xx answers success; the run settles only through a status event.
    pub fn send_message(&self, chat_id: &str, text: &str) -> Result<(), ClientError> {
        self.send_message_with_key(chat_id, text, None)
    }

    /// Accept a prompt and optionally attach `Idempotency-Key` for an uncertain retry.
    pub fn send_message_with_key(&self, chat_id: &str, text: &str, idempotency_key: Option<&str>) -> Result<(), ClientError> {
        self.discard(self.execute(api::endpoints::send_message(chat_id, text)?, idempotency_key))
    }

    /// Send with an explicit mode (normal/steer/followUp/stopAndSend), prepared images, server-side paste
    /// attachments, and the compact-first flag, matching `sendMessageSchema`.
    pub fn send_message_body(&self, chat_id: &str, body: &api::endpoints::SendBody<'_>, idempotency_key: Option<&str>) -> Result<(), ClientError> {
        self.discard(self.execute(api::endpoints::send_message_body(chat_id, body)?, idempotency_key))
    }

    /// Park a long paste as a file; the returned id is what the next send's `attachments` names.
    pub fn create_paste(&self, chat_id: &str, text: &str) -> Result<Value, ClientError> {
        self.decode(self.execute(api::endpoints::create_paste(chat_id, text)?, None))
    }

    /// Drop a paste that was chipped but never sent.
    pub fn delete_paste(&self, chat_id: &str, paste_id: &str) -> Result<(), ClientError> {
        self.discard(self.execute(api::endpoints::delete_paste(chat_id, paste_id), None))
    }

    /// Saved prompts (`{prompts: [SavedPrompt]}`), shared with the web and atui menus.
    pub fn saved_prompts(&self) -> Result<Value, ClientError> {
        self.decode(self.execute(api::endpoints::saved_prompts(), None))
    }

    /// Save a new prompt or replace one by id; the answer is the saved prompt itself.
    pub fn save_prompt(&self, body: &Value) -> Result<Value, ClientError> {
        self.decode(self.execute(api::endpoints::save_prompt(body)?, None))
    }

    /// Delete one saved prompt by its server id.
    pub fn delete_prompt(&self, id: &str) -> Result<(), ClientError> {
        self.discard(self.execute(api::endpoints::delete_prompt(id), None))
    }

    /// The live guest links of one native session (`{guests: [...]}`; tokens never return).
    pub fn guest_links(&self, harness_id: &str, native_id: &str) -> Result<Value, ClientError> {
        self.decode(self.execute(api::endpoints::guest_links(harness_id, native_id), None))
    }

    /// Make one expiring guest link for a chat; the answer's `url` is shown once.
    pub fn create_guest_link(&self, harness_id: &str, native_id: &str, workspace_id: &str) -> Result<Value, ClientError> {
        self.decode(self.execute(api::endpoints::create_guest_link(harness_id, native_id, workspace_id)?, None))
    }

    /// Revoke one chat guest link by its server id.
    pub fn revoke_guest_link(&self, id: &str) -> Result<(), ClientError> {
        self.discard(self.execute(api::endpoints::revoke_guest_link(id), None))
    }

    /// Release one queued guest message into its chat.
    pub fn send_guest_message(&self, guest_id: &str, message_id: &str) -> Result<(), ClientError> {
        self.discard(self.execute(api::endpoints::send_guest_message(guest_id, message_id)?, None))
    }

    /// Drop one queued guest message unanswered.
    pub fn dismiss_guest_message(&self, guest_id: &str, message_id: &str) -> Result<(), ClientError> {
        self.discard(self.execute(api::endpoints::dismiss_guest_message(guest_id, message_id)?, None))
    }

    /// Make one expiring guest link for a pinned Team page; the answer's `url` is shown once.
    pub fn create_page_guest_link(&self, owner_kind: &str, owner_id: &str, render_id: &str) -> Result<Value, ClientError> {
        self.decode(self.execute(api::endpoints::create_page_guest_link(owner_kind, owner_id, render_id)?, None))
    }

    /// Revoke one pinned-page guest link.
    pub fn revoke_page_guest_link(&self, owner_kind: &str, owner_id: &str, render_id: &str, guest_id: &str) -> Result<(), ClientError> {
        self.discard(self.execute(api::endpoints::revoke_page_guest_link(owner_kind, owner_id, render_id, guest_id), None))
    }

    /// Ask the harness to stop. This acknowledgement is not a settled status.
    pub fn stop(&self, chat_id: &str) -> Result<(), ClientError> {
        self.discard(self.execute(api::endpoints::stop(chat_id)?, None))
    }

    /// Send through the server's named run transition (`stopAndSend` only when the queue explicitly asks for it).
    pub fn send_message_mode(&self, chat_id: &str, text: &str, mode: &str) -> Result<(), ClientError> {
        self.discard(self.execute(api::endpoints::send_message_mode(chat_id, text, mode)?, None))
    }

    /// Replace a running chat's queue. The server's queue event confirms these rows before the client draws new ones.
    pub fn replace_queue(&self, chat_id: &str, queue: &api::QueueState) -> Result<(), ClientError> {
        let body = serde_json::to_value(queue).map_err(|error| ClientError::Decode(format!("queue request could not be encoded: {error}")))?;
        let key = self.idempotency_key("PUT", &format!("/api/chats/{chat_id}/queue"), &body)?;
        self.discard(self.execute_at_with_body(api::endpoints::replace_queue(chat_id, queue)?, &self.inner.base, Some(&key), &body))
    }

    /// Replace a chat's chain (`steps` already in the wire's plain form, ids left out).
    /// `resume` lets a paused chain go on; the server's chain event confirms the rows.
    pub fn replace_chain(&self, chat_id: &str, steps: &[Value], resume: bool) -> Result<(), ClientError> {
        let mut body = serde_json::json!({ "steps": steps });
        if resume { body["resume"] = Value::Bool(true); }
        let key = self.idempotency_key("PUT", &format!("/api/chats/{chat_id}/chain"), &body)?;
        self.discard(self.execute_at_with_body(api::endpoints::replace_chain(chat_id, &body)?, &self.inner.base, Some(&key), &body))
    }

    /// Answer an approval, question, form, or editor using its protocol answer object.
    pub fn answer_request(&self, chat_id: &str, request_id: &str, answer: &InteractionAnswer) -> Result<(), ClientError> {
        self.discard(self.execute(api::endpoints::answer_request(chat_id, request_id, answer)?, None))
    }

    /// The same with the optional denial note, bounded and trimmed by the server (`answerSchema`'s `denialReason`).
    pub fn answer_request_with(&self, chat_id: &str, request_id: &str, answer: &InteractionAnswer, denial_reason: Option<&str>) -> Result<(), ClientError> {
        self.discard(self.execute(api::endpoints::answer_request_with(chat_id, request_id, answer, denial_reason)?, None))
    }

    /// Answer a usage-limit offer. A handoff can name the new chat; the snapshot follows streaming.
    pub fn fallback(&self, chat_id: &str, item_id: &str, action: &str) -> Result<FallbackAnswer, ClientError> {
        self.decode(self.execute(api::endpoints::fallback(chat_id, item_id, action)?, None))
    }

    /// Change model and optional thinking level, returning the server's complete config.
    pub fn set_model(&self, chat_id: &str, model: &str, thinking_level: Option<&str>) -> Result<ChatConfig, ClientError> {
        self.decode(self.execute(api::endpoints::set_model(chat_id, model, thinking_level)?, None))
    }

    /// Change only the thinking level.
    pub fn set_thinking(&self, chat_id: &str, thinking_level: &str) -> Result<ChatConfig, ClientError> {
        self.set_thinking_level(chat_id, thinking_level)
    }

    /// Patch a chat's configuration with a JSON object (`model`, `thinkingLevel`, `permissionMode`, …).
    pub fn patch_config(&self, chat_id: &str, patch: &Value) -> Result<ChatConfig, ClientError> {
        self.decode(self.execute(api::endpoints::patch_config(chat_id, patch)?, None))
    }

    pub fn set_thinking_level(&self, chat_id: &str, level: &str) -> Result<ChatConfig, ClientError> {
        self.patch_config(chat_id, &serde_json::json!({ "thinkingLevel": level }))
    }

    /// Return the title the server accepted after trimming and validation.
    pub fn rename(&self, chat_id: &str, title: &str) -> Result<String, ClientError> {
        let result: Value = self.decode(self.execute(api::endpoints::rename(chat_id, title)?, None))?;
        result.get("title").and_then(Value::as_str).map(str::to_string).ok_or_else(|| ClientError::Decode("rename response has no string title".into()))
    }

    /// Ask an idle chat to compact its context. The harness does the work; the chat's own events report it.
    pub fn compact(&self, chat_id: &str, instructions: Option<&str>) -> Result<(), ClientError> {
        self.discard(self.execute(api::endpoints::compact(chat_id, instructions)?, None))
    }

    /// Appoint the server to send "continue" at `at` (epoch ms), or cancel with `None`; returns the time it accepted.
    pub fn continue_at(&self, chat_id: &str, at: Option<i64>) -> Result<Option<i64>, ClientError> {
        let result: Value = self.decode(self.execute(api::endpoints::continue_at(chat_id, at)?, None))?;
        Ok(result.get("continueAt").and_then(Value::as_i64))
    }

    /// Run an answer's one-line shell command in this chat's project. The response is its real exit and output.
    pub fn run_command(&self, chat_id: &str, shell: &str, command: &str) -> Result<Value, ClientError> {
        self.decode(self.execute(api::endpoints::run_command(chat_id, shell, command)?, None))
    }

    /// Close a live chat without altering its harness session record.
    pub fn close(&self, chat_id: &str) -> Result<(), ClientError> {
        self.discard(self.execute(api::endpoints::close(chat_id)?, None))
    }

    /// A side question becomes its own live chat, with read-only enforcement stated by the server.
    /// `pick` is what the person changed of who answers (`awui_view::side::pick_body`); no question reopens the latest.
    pub fn side_thread(&self, chat_id: &str, question: &str, turn: Option<u64>, pick: serde_json::Map<String, Value>) -> Result<ChatSnapshot, ClientError> {
        let mut body = Value::Object(pick);
        if !question.is_empty() { body["question"] = serde_json::json!(question); }
        if let Some(turn) = turn { body["turn"] = serde_json::json!(turn); }
        let answer: Value = self.decode(self.execute(api::endpoints::side_thread(chat_id, &body)?, None))?;
        serde_json::from_value(answer["snapshot"].clone()).map_err(|error| ClientError::Decode(format!("side chat snapshot: {error}")))
    }
    pub fn side_open(&self, chat_id: &str, side_id: &str) -> Result<ChatSnapshot, ClientError> {
        let body = serde_json::json!({"sideId":side_id});
        let answer: Value = self.decode(self.execute(api::endpoints::side_thread(chat_id, &body)?, None))?;
        serde_json::from_value(answer["snapshot"].clone()).map_err(|error| ClientError::Decode(format!("side chat snapshot: {error}")))
    }
    pub fn side_discard(&self, chat_id: &str) -> Result<(), ClientError> {
        self.discard(self.execute(api::endpoints::side_discard(chat_id), None))
    }
    /// One receipt belongs to one target and way of continuing, including the writer choice.
    pub fn handoff(&self, chat_id: &str, target: &str, options: &Value, draft: &str) -> Result<HandoffResult, ClientError> {
        let body = {
    let writer = options.get("writer").filter(|writer| !writer.is_null());
    let how = if writer.is_some() { "summary" } else { options["how"].as_str().unwrap_or_default() };
    let mut body = serde_json::json!({"harness":target,"how":how});
    if writer.is_none() && how == "copy" { body["whole"] = serde_json::Value::Bool(true); }
    if options["model"].as_str().is_some_and(|model| !model.is_empty()) { body["model"] = options["model"].clone(); }
    if let Some(writer) = writer { body["writer"] = writer.clone(); }
    if !draft.trim().is_empty() { body["prompt"] = serde_json::Value::String(draft.into()); }
    body
};
        let key = self.idempotency_key("POST", &format!("/api/chats/{chat_id}/handoff"), &body)?;
        self.decode(self.execute_at_with_body(api::endpoints::handoff(chat_id, &body)?, &self.inner.base, Some(&key), &body))
    }
    pub fn handoff_stop(&self, chat_id: &str) -> Result<(), ClientError> {
        self.discard(self.execute(api::endpoints::handoff_stop(chat_id), None))
    }
    /// Seed a fresh chat from this transcript, only on an explicit rotation action.
    /// The caller gates late replies before opening the returned snapshot.
    pub fn rotate(&self, chat_id: &str) -> Result<Value, ClientError> {
        let body = serde_json::json!({});
        let key = self.idempotency_key("POST", &format!("/api/chats/{chat_id}/rotate"), &body)?;
        self.decode(self.execute_at_with_body(api::endpoints::rotate(chat_id)?, &self.inner.base, Some(&key), &body))
    }
    pub fn checkpoint_points(&self, chat_id: &str) -> Result<Value, ClientError> {
        self.decode(self.execute(api::endpoints::checkpoints(chat_id), None))
    }
    pub fn checkpoint_compare(&self, chat_id: &str, from: &str, to: &str) -> Result<Value, ClientError> {
        self.decode(self.execute(api::endpoints::checkpoint_compare(chat_id, from, to), None))
    }
    pub fn fork_chat(&self, chat_id: &str, through: u64) -> Result<ChatSnapshot, ClientError> {
        let body = serde_json::json!({"through":through});
        let key = self.idempotency_key("POST", &format!("/api/chats/{chat_id}/fork"), &body)?;
        self.decode(self.execute_at_with_body(api::endpoints::fork_chat(chat_id, through)?, &self.inner.base, Some(&key), &body))
    }
    pub fn resume_command(&self, harness_id: &str, workspace_id: &str, session_id: &str) -> Result<ResumeCommand, ClientError> {
        self.decode(self.execute(api::endpoints::resume_command(harness_id, workspace_id, session_id), None))
    }
    pub fn session_handover(&self, harness_id: &str, workspace_id: &str, session_id: &str) -> Result<ResumeCommand, ClientError> {
        self.decode(self.execute(api::endpoints::session_action("handover", harness_id, workspace_id, session_id)?, None))
    }
    /// Reclaim only releases the lock. It never runs the terminal's command.
    pub fn session_reclaim(&self, harness_id: &str, workspace_id: &str, session_id: &str) -> Result<Value, ClientError> {
        self.decode(self.execute(api::endpoints::session_action("reclaim", harness_id, workspace_id, session_id)?, None))
    }
    pub fn rewind(&self, chat_id: &str, turn: u64, text: &str, images: &[Value]) -> Result<(), ClientError> {
        self.discard(self.execute(api::endpoints::rewind(chat_id, turn, text, images)?, None))
    }

    /// Alias for the session list's Delete action.
    pub fn delete(&self, chat_id: &str) -> Result<(), ClientError> {
        self.close(chat_id)
    }

    /// Read one stored image by the server's opaque id. The protocol's content
    /// type is not trusted as decoding proof; the renderer validates the bytes.
    pub fn image(&self, id: &str) -> Result<Vec<u8>, ClientError> {
        if !id.is_ascii() || !id.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')) { return Err(ClientError::Decode("invalid image id".into())); }
        if id.len() > 256 { return Err(ClientError::Decode("image id exceeds 256 bytes".into())); }
        let request = api::Req { method: api::Method::Get, path: format!("/api/images/{}", api::path_segment(id)), body: None, query: Vec::new() };
        let response = self.execute(request, None)?;
        let (status, bytes) = read_bounded_response(response, 5 * 1024 * 1024 + 16, "image body", 5)?;
        if (200..300).contains(&status) { Ok(bytes) } else { Err(api::server_error(status, &bytes)) }
    }

    /// The one configured credential header for terminal SSE. Diagnostics must not print its value.
    pub fn terminal_config(&self) -> Result<(Option<(String, String)>, (String, u16, String)), ClientError> {
        if let Some(header) = &self.inner.header { api::validate_header(&header.name, &header.value)?; }
        Ok((self.inner.header.clone().map(|header| (header.name, header.value)), http_origin(&self.inner.base)?))
    }


    /// A handle that ends this client's calls in flight from another thread: the blocked call fails with a transport
    /// error and its connection closes, so the server sees the request go away (a pull request writer stops with it).
    /// The client and its clones refuse new calls afterwards, so a cancellable call gets a client of its own.
    pub fn interrupter(&self) -> Interrupter {
        Interrupter(self.inner.agent.clone())
    }

    pub(crate) fn stream_config(&self) -> StreamConfig {
        // StopHandle calls Agent::shutdown on a clone: its socket handle interrupts a
        // blocked read without borrowing the client's private transport.
        let agent = ureq::Agent::config_builder()
            .user_agent("awui-client")
            .proxy(None)
            .max_redirects(0)
            .http_status_as_error(false)
            .timeout_connect(Some(Duration::from_secs(10)))
            .timeout_recv_response(Some(DEFAULT_TIMEOUT))
            // The server sends a heartbeat every 20 s. A read that waits past the dead-heartbeat
            // bound has lost its peer (a sleep, a dropped route) without a FIN, and without this
            // deadline it would block forever, so the heartbeat check after it could never run.
            .timeout_per_read(Some(Duration::from_millis(awui_api::HEARTBEAT_DEAD_MS)))
            .input_buffer_size(128 * 1024)
            .build()
            .into();
        StreamConfig { base: self.inner.base.clone(), header: self.inner.header.clone(), agent }
    }

    /// Run one request, or on a thread that called `keep_alive`, run it on a worker while that thread stays awake.
    fn attended(&self, send: impl FnOnce(&Self) -> Result<ureq::http::Response<ureq::Body>, ClientError> + Send + 'static) -> Result<ureq::http::Response<ureq::Body>, ClientError> {
        let Some(alive) = ALIVE.with(|alive| alive.borrow().clone()) else { return send(self) };
        if !alive() { return Err(ClientError::Transport(STOPPED_WAITING.into())); }
        let client = self.clone();
        let (sender, answer) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            // The body is read here too: a long one over a slow link is as much of a wait as the headers.
            let whole = send(&client).and_then(|response| {
                let (parts, mut body) = response.into_parts();
                let bytes = body.with_config().limit(ATTENDED_BODY_BYTES).read_to_vec().map_err(|error| ClientError::Transport(format!("the response cannot be read: {error}")))?;
                Ok(ureq::http::Response::from_parts(parts, ureq::Body::builder().data(bytes)))
            });
            let _ = sender.send(whole);
        });
        loop {
            match answer.recv_timeout(Duration::from_millis(20)) {
                Ok(answer) => return answer,
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) if alive() => {}
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => return Err(ClientError::Transport(STOPPED_WAITING.into())),
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return Err(ClientError::Transport("the request ended without an answer".into())),
            }
        }
    }

    pub(crate) fn execute(&self, request: api::Req, key: Option<&str>) -> Result<ureq::http::Response<ureq::Body>, ClientError> {
        self.execute_at(request, &self.inner.base, key)
    }

    /// Send one raw-body request: the upload route takes the file's own bytes, never a JSON string.
    fn execute_raw(&self, request: api::RawReq) -> Result<ureq::http::Response<ureq::Body>, ClientError> {
        self.attended(move |client| client.send_raw(request))
    }

    fn send_raw(&self, request: api::RawReq) -> Result<ureq::http::Response<ureq::Body>, ClientError> {
        let mut url = format!("{}{}", self.inner.base, request.path);
        for (index, (name, value)) in request.query.iter().enumerate() {
            url.push(if index == 0 { '?' } else { '&' });
            url.push_str(&format!("{}={}", api::path_segment(name), api::path_segment(value)));
        }
        let mut outgoing = match request.method {
            api::Method::Post => self.inner.agent.post(&url),
            _ => return Err(ClientError::Decode("raw requests support POST only".into())),
        }
        .header("Accept", "application/json")
        .header("Content-Type", &request.content_type);
        if let Some(header) = &self.inner.header {
            outgoing = outgoing.header(&header.name, &header.value);
        }
        outgoing.send(request.body.as_slice()).map_err(|error| ClientError::Transport(error.to_string()))
    }

    /// Send one request whose exact body bytes the caller already encoded, so an
    /// Idempotency-Key derives from the same Value the receipt hashed.
    pub(crate) fn execute_at_with_body(&self, request: api::Req, base: &str, key: Option<&str>, body: &Value) -> Result<ureq::http::Response<ureq::Body>, ClientError> {
        let mut exact = request;
        exact.body = Some(serde_json::to_string(body).map_err(|error| ClientError::Decode(format!("request could not be encoded: {error}")))?);
        self.execute_at(exact, base, key)
    }

    /// The same connections, for one command that may be asked again: the server runs a key once and repeats its answer.
    pub fn keyed(&self, key: &str) -> Self {
        Self { inner: self.inner.clone(), key: Some(key.into()) }
    }

    fn execute_at(&self, request: api::Req, base: &str, key: Option<&str>) -> Result<ureq::http::Response<ureq::Body>, ClientError> {
        let (base, key) = (base.to_string(), key.map(str::to_string));
        self.attended(move |client| client.send_at(request, &base, key.as_deref()))
    }

    fn send_at(&self, request: api::Req, base: &str, key: Option<&str>) -> Result<ureq::http::Response<ureq::Body>, ClientError> {
        let key = key.or(self.key.as_deref());
        let mut url = format!("{base}{}", request.path);
        for (index, (name, value)) in request.query.iter().enumerate() {
            url.push(if index == 0 { '?' } else { '&' });
            url.push_str(&format!("{}={}", api::path_segment(name), api::path_segment(value)));
        }
        match request.method {
            api::Method::Get => {
                let mut outgoing = self.inner.agent.get(&url).header("Accept", "application/json");
                if let Some(header) = &self.inner.header {
                    outgoing = outgoing.header(&header.name, &header.value);
                }
                outgoing.call().map_err(|error| ClientError::Transport(error.to_string()))
            }
            // A bodyless DELETE is not a bodyless GET, and must not gain an invented `{}` JSON body.
            api::Method::Delete if request.body.is_none() => {
                let mut outgoing = self.inner.agent.delete(&url).header("Accept", "application/json");
                if let Some(header) = &self.inner.header {
                    outgoing = outgoing.header(&header.name, &header.value);
                }
                if let Some(key) = key {
                    api::validate_header(api::IDEMPOTENCY_HEADER, key)?;
                    outgoing = outgoing.header(api::IDEMPOTENCY_HEADER, key);
                }
                outgoing.call().map_err(|error| ClientError::Transport(error.to_string()))
            }
            method => {
                let mut outgoing = match method {
                    api::Method::Post => self.inner.agent.post(&url),
                    api::Method::Put => self.inner.agent.put(&url),
                    api::Method::Patch => self.inner.agent.patch(&url),
                    api::Method::Get => unreachable!("the GET branch is above"),
                    api::Method::Delete => self.inner.agent.delete(&url).force_send_body(),
                }
                .header("Accept", "application/json")
                .header("Content-Type", "application/json");
                if let Some(header) = &self.inner.header {
                    outgoing = outgoing.header(&header.name, &header.value);
                }
                if let Some(key) = key {
                    api::validate_header(api::IDEMPOTENCY_HEADER, key)?;
                    outgoing = outgoing.header(api::IDEMPOTENCY_HEADER, key);
                }
                let body = request.body.ok_or_else(|| ClientError::Decode("a JSON-bearing endpoint lost its body".into()))?;
                outgoing.send(body).map_err(|error| ClientError::Transport(error.to_string()))
            }
        }
    }

    pub(crate) fn decode<T: DeserializeOwned>(&self, result: Result<ureq::http::Response<ureq::Body>, ClientError>) -> Result<T, ClientError> {
        let (status, body) = read_response(result?)?;
        api::decode(Response { status, body })
    }

    pub(crate) fn discard(&self, result: Result<ureq::http::Response<ureq::Body>, ClientError>) -> Result<(), ClientError> {
        let (status, body) = read_response(result?)?;
        if (200..300).contains(&status) {
            Ok(())
        } else {
            Err(api::server_error(status, &body))
        }
    }

    /// One form request's HTML document, for the native controls in `awui_view::interaction_form`.
    /// Bounded like every other body; a form that is no longer waiting is the server's own error words.
    pub fn form_document(&self, chat_id: &str, request_id: &str) -> Result<String, ClientError> {
        let (status, body) = read_response(self.execute(api::endpoints::form_document(chat_id, request_id), None)?)?;
        if !(200..300).contains(&status) { return Err(api::server_error(status, &body)); }
        String::from_utf8(body).map_err(|_| ClientError::Decode("the form document was not UTF-8".into()))
    }

    /// A room's own form request; it must use the room token, never the ordinary chat's request id.
    pub fn room_form_document(&self, room_id: &str, request_id: &str) -> Result<String, ClientError> {
        let (status, body) = read_response(self.execute(api::endpoints::room_form_document(room_id, request_id), None)?)?;
        if !(200..300).contains(&status) { return Err(api::server_error(status, &body)); }
        String::from_utf8(body).map_err(|_| ClientError::Decode("the room form document was not UTF-8".into()))
    }

    /// A receipt derives from the complete request, so a retry cannot repeat another body or route.
    pub fn idempotency_key(&self, method: &str, route: &str, body: &Value) -> Result<String, ClientError> {
        let request_id = format!("{method} {route} {}", api::json_body(body)?);
        if let Some(key) = self.inner.keys.lock().map_err(|_| ClientError::Transport("idempotency receipt lock failed".into()))?.get(&request_id) {
            return Ok(key.clone());
        }
        let key = receipt_id(rand::random());
        self.inner.keys.lock().map_err(|_| ClientError::Transport("idempotency receipt lock failed".into()))?.insert(request_id, key.clone());
        Ok(key)
    }
}
/// First-send setup succeeded but the prompt was not accepted: the live chat and its workspace must
/// not be discarded or duplicated on retry. The error keeps the original transport error as its text.
#[derive(Debug)]
pub struct StartChatError {
    pub chat: Option<ChatSnapshot>,
    pub error: ClientError,
}
impl fmt::Display for StartChatError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { self.error.fmt(f) }
}
impl From<ClientError> for StartChatError {
    fn from(error: ClientError) -> Self { Self { chat: None, error } }
}

/// Randomness is provided only by this native adapter; the core receipt identity stays data-only.
fn receipt_id(bytes: [u8; 16]) -> String {
    let mut key = String::with_capacity(36);
    for (index, byte) in bytes.iter().enumerate() {
        let value = match index {
            6 => (byte & 0x0f) | 0x40,
            8 => (byte & 0x3f) | 0x80,
            _ => *byte,
        };
        key.push_str(&format!("{value:02x}"));
        if matches!(index, 3 | 5 | 7 | 9) {
            key.push('-');
        }
    }
    key
}

fn read_bounded_response(mut response: ureq::http::Response<ureq::Body>, limit: u64, what: &str, bound_mib: u64) -> Result<(u16, Vec<u8>), ClientError> {
    let status = response.status().as_u16();
    let bytes = response.body_mut().with_config().limit(limit).read_to_vec().map_err(|error| ClientError::Transport(format!("{what} exceeds its {bound_mib} MiB bound or cannot be read: {error}")))?;
    Ok((status, bytes))
}

/// Both current servers speak http; https is for one behind a proxy such as Tailscale's.
/// Non-local IP literals are not silently altered. This build defaults to loopback/Tailscale http.
fn valid_base(base: &str) -> Result<String, ClientError> {
    let url = ureq::http::Uri::try_from(base).map_err(|error| ClientError::Transport(format!("invalid server URL: {error}")))?;
    if !matches!(url.scheme_str(), Some("http" | "https")) || url.host().is_none() || url.authority().is_none() {
        return Err(ClientError::Transport("server URL must have an http(s) scheme and host".into()));
    }
    if url.query().is_some() || base.contains('#') || (!url.path().is_empty() && url.path() != "/") {
        return Err(ClientError::Transport("server URL must be an origin without a path, query, or fragment".into()));
    }
    Ok(base.trim_end_matches('/').to_string())
}

fn check_terminal_grid(cols: u16, rows: u16) -> Result<(), ClientError> {
    if (10..=400).contains(&cols) && (4..=120).contains(&rows) { Ok(()) } else { Err(ClientError::Decode("terminal grid must be 10-400 columns and 4-120 rows".into())) }
}

fn validate_terminal_write(data: &str) -> Result<(), ClientError> {
    if data.chars().count() > 16_384 { return Err(ClientError::Decode("terminal input exceeds 16,384 characters".into())); }
    if data.contains('\0') { return Err(ClientError::Decode("terminal input contains NUL".into())); }
    Ok(())
}

/// Parse the client's already validated origin for its terminal SSE socket. The normal HTTP
/// lifecycle still goes through ureq; this small reader exists so close can interrupt a live read.
fn http_origin(base: &str) -> Result<(String, u16, String), ClientError> {
    let url = ureq::http::Uri::try_from(base).map_err(|error| ClientError::Transport(format!("invalid server URL: {error}")))?;
    let scheme = url.scheme_str().unwrap_or("");
    if scheme != "http" { return Err(ClientError::Transport("terminal streaming requires an http origin in this build".into())); }
    let port = url.port_u16().unwrap_or(80);
    let authority = url.authority().expect("Client validates an origin authority");
    let host = authority.host().trim_start_matches('[').trim_end_matches(']');
    let at = if authority.as_str().contains('@') { return Err(ClientError::Transport("server URL must not contain userinfo".into())); } else { authority.as_str().to_string() };
    Ok((host.to_string(), port, at))
}
/// Keep ureq's early body limit: a large Content-Length must not allocate before it is refused.
fn read_response(mut response: ureq::http::Response<ureq::Body>) -> Result<(u16, Vec<u8>), ClientError> {
    let status = response.status().as_u16();
    let bytes = response.body_mut().with_config().limit(api::MAX_BODY_BYTES as u64).read_to_vec().map_err(|error| {
        ClientError::Transport(format!("response body exceeds {} MiB or cannot be read: {error}", api::MAX_BODY_BYTES / 1024 / 1024))
    })?;
    Ok((status, bytes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use awui_api::{CompareChoice, CompareRequest, RaceCleanupRequest, RaceWinnerRequest};

    #[test]
    fn header_values_never_appear_in_debug_or_refusals() {
        let builder = Client::builder("http://127.0.0.1:4783/").with_header("Cookie", "awui=secret-value");
        assert!(!format!("{builder:?}").contains("secret-value"));
        assert!(!format!("{:?}", builder.clone().build()).contains("secret-value"));
        let error = builder.with_header("Cookie", "bad\nsecret-value").build().unwrap_err();
        assert!(!error.to_string().contains("secret-value"));
    }
    /// Built alone, this crate must carry TLS itself: a program that takes it from a sibling's features loses it with the sibling.
    #[test]
    fn an_https_server_is_greeted_with_tls() {
        use std::io::Read;
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("listener");
        let address = listener.local_addr().expect("address");
        listener.set_nonblocking(true).expect("nonblocking");
        let server = std::thread::spawn(move || {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
            let mut socket = loop {
                match listener.accept() {
                    Ok((socket, _)) => break socket,
                    Err(_) if std::time::Instant::now() < deadline => std::thread::sleep(std::time::Duration::from_millis(5)),
                    Err(error) => panic!("no connection: {error}"),
                }
            };
            socket.set_nonblocking(false).expect("blocking");
            socket.set_read_timeout(Some(std::time::Duration::from_secs(10))).expect("timeout");
            let mut first = [0; 1];
            socket.read_exact(&mut first).expect("a first byte");
            first[0]
        });
        assert!(Client::new(format!("https://{address}")).expect("client").health().is_err(), "nothing real answers");
        assert_eq!(server.join().expect("server"), 0x16, "a TLS handshake record");
    }
    #[test]
    fn image_reads_server_bytes_and_rejects_non_opaque_ids() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("listener");
        let address = listener.local_addr().expect("address");
        let server = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().expect("connection");
            let mut request = [0; 1024];
            let count = socket.read(&mut request).expect("request");
            let request = String::from_utf8_lossy(&request[..count]);
            assert!(request.starts_with("GET /api/images/abc-1_2.png "), "{request}");
            socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nContent-Length: 8\r\nConnection: close\r\n\r\n\x89PNG\r\n\x1a\n").expect("response");
        });
        let client = Client::new(format!("http://{address}")).expect("client");
        assert_eq!(client.image("abc-1_2.png").expect("image"), b"\x89PNG\r\n\x1a\n");
        assert!(client.image("../escape").is_err());
        assert!(client.image(&"x".repeat(257)).is_err());
        server.join().expect("request thread");
    }

    #[test]
    fn start_reads_and_first_send_keep_the_servers_ids_and_stable_retry_receipts() {
        use std::io::{Read, Write};
        let server = std::net::TcpListener::bind("127.0.0.1:0").expect("test listener");
        let addr = server.local_addr().expect("test address");
        let replay = std::thread::spawn(move || {
            for _ in 0..4 {
                let (mut socket, _) = server.accept().expect("request");
                let mut input = Vec::new();
                let mut chunk = [0; 8192];
                loop {
                    let n = socket.read(&mut chunk).expect("request bytes");
                    if n == 0 { break input.len(); }
                    input.extend_from_slice(&chunk[..n]);
                    let Some(end) = input.windows(4).position(|x| x == b"\r\n\r\n").map(|x| x + 4) else { continue };
                    let length = String::from_utf8_lossy(&input[..end]).lines().find_map(|line| {
                        let (name, value) = line.split_once(':')?;
                        name.eq_ignore_ascii_case("content-length").then(|| value.trim().parse::<usize>().unwrap_or(0))
                    }).unwrap_or(0);
                    if input.len() >= end + length { break end + length; }
                };
                let request = String::from_utf8_lossy(&input);
                let (status, body) = if request.starts_with("GET /api/workspaces/browse ") {
                    (200, r#"{"path":null,"parent":null,"entries":[{"name":"/projects/awui","path":"/projects/awui","hidden":false}]}"#)
                } else if request.starts_with("GET /api/harnesses/pi/models?workspaceId=ws&refresh=1 ") {
                    (200, r#"{"models":[{"key":"pi/fake","provider":"pi","id":"fake","name":"Fake"}],"thinkingLevels":["high"],"permissionModes":[]}"#)
                } else if request.starts_with("POST /api/workspaces/open ") {
                    assert!(request.contains(r#""path":"/projects/awui"#));
                    (200, r#"{"id":"ws","path":"/projects/awui","name":"awui"}"#)
                } else if request.starts_with("POST /api/chats ") {
                    (200, r#"{"chatId":"c1","harnessId":"pi","sessionId":null,"workspace":{"id":"ws","path":"/projects/awui","name":"awui"},"title":"New chat","status":"idle","items":[],"config":{"model":"pi/fake","thinkingLevel":"high","models":[]},"capabilities":{"supportsProjectFolders":true},"queue":{},"pending":[]}"#)
                } else {
                    (404, r#"{"code":"case_error","error":"unexpected route"}"#)
                };
                if request.starts_with("POST /api/chats/c1/messages ") {
                    assert!(request.contains(r#""text":"first prompt"#));
                    assert!(request.contains("idempotency-key:") || request.contains("Idempotency-Key:"));
                    socket.write_all(format!("HTTP/1.1 500 Boom\r\nContent-Type: application/json\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").as_bytes()).expect("failure reply");
                } else {
                    socket.write_all(format!("HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).expect("reply");
                }
            }
        });
        let client = Client::new(format!("http://{addr}")).expect("test client");
        let browse = client.browse_workspaces(None).expect("browse");
        assert_eq!(browse.entries[0].path, "/projects/awui");
        let catalog = client.harness_models("pi", "ws", true).expect("catalog");
        assert_eq!(catalog.models[0].key, "pi/fake");
        let error = client.create_chat_with_message("/projects/awui", &serde_json::json!({"harnessId":"pi", "agent":null}), "first prompt").expect_err("send refused");
        let snapshot = error.chat.expect("created snapshot remains recoverable");
        assert_eq!(snapshot.chat_id, "c1");
        replay.join().expect("start reads checked");
    }


    #[test]
    fn file_reads_stay_in_the_projects_routes_and_decode_source() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        let server = TcpListener::bind("127.0.0.1:0").expect("test listener");
        let addr = server.local_addr().expect("test address");
        let receive = std::thread::spawn(move || {
            for expected in ["/api/workspaces/proj%2Fone/files?q=a%26b", "/api/workspaces/proj%2Fone/file?path=src%2Fa%26b.txt"] {
                let (mut socket, _) = server.accept().expect("request");
                let mut data = [0; 1024];
                let n = socket.read(&mut data).expect("route");
                let text = String::from_utf8_lossy(&data[..n]);
                assert!(text.starts_with("GET "), "the getter uses the project's GET route: {text}");
                assert!(text.split_whitespace().nth(1).is_some_and(|route| route == expected), "the actual path is preserved: {text}");
                let body = r#"{"path":"src/a&b.txt","binary":false,"truncated":false,"size":3,"lines":1,"text":"fn x()"}"#;
                socket.write_all(format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).expect("response");
            }
        });
        let client = Client::new(format!("http://{addr}")).expect("test client");
        let files = client.project_files("proj/one", "a&b").expect("list");
        let source = client.project_file("proj/one", "src/a&b.txt").expect("source");
        assert_eq!(source["text"], "fn x()");
        assert_eq!(files["path"], "src/a&b.txt");
        receive.join().expect("two requests checked");
    }
    #[test]
    fn chat_command_reads_use_the_real_commands_route() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        let server = TcpListener::bind("127.0.0.1:0").expect("test listener");
        let addr = server.local_addr().expect("test address");
        let receive = std::thread::spawn(move || {
            let (mut socket, _) = server.accept().expect("request");
            let mut data = [0; 1024];
            let n = socket.read(&mut data).expect("request bytes");
            let text = String::from_utf8_lossy(&data[..n]);
            assert!(text.starts_with("GET /api/chats/chat%2Fid/commands "), "actual chat id is one escaped segment: {text}");
            let body = r#"{"commands":[{"name":"review","source":"builtin","description":"Review"}]}"#;
            socket.write_all(format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).expect("response");
        });
        let answer = Client::new(format!("http://{addr}")).expect("client").chat_commands("chat/id").expect("command response");
        assert_eq!(answer["commands"][0]["name"], "review");
        receive.join().expect("route tested");
    }
    #[test]
    fn agent_transcript_reads_use_the_real_agents_route() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        let server = TcpListener::bind("127.0.0.1:0").expect("test listener");
        let addr = server.local_addr().expect("test address");
        let receive = std::thread::spawn(move || {
            let (mut socket, _) = server.accept().expect("request");
            let mut data = [0; 1024];
            let n = socket.read(&mut data).expect("request bytes");
            let text = String::from_utf8_lossy(&data[..n]);
            assert!(text.starts_with("GET /api/chats/chat%2Fid/tools/tool%2F1/agents/run%201 "), "every id is one escaped segment: {text}");
            let body = r#"{"items":[{"kind":"user","id":"u1","text":"Brief"}]}"#;
            socket.write_all(format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).expect("response");
        });
        let answer = Client::new(format!("http://{addr}")).expect("client").agent_transcript("chat/id", "tool/1", "run 1").expect("transcript response");
        assert_eq!(answer["items"][0]["text"], "Brief");
        receive.join().expect("route tested");
    }


    #[test]
    fn github_methods_use_escaped_routes_and_decode_their_typed_responses() {
        use std::io::{Read, Write};
        use std::net::TcpListener;

        let server = TcpListener::bind("127.0.0.1:0").expect("test listener");
        let addr = server.local_addr().expect("test address");
        let receive = std::thread::spawn(move || {
            let cases = [
                ("GET", "/api/workspaces/proj%2Fone/github", r#"{"available":true,"branch":"feature-audit","upstream":"origin/feature-audit","ahead":2,"remoteBehind":1,"remoteUrl":"https://github.com/example/repo"}"#),
                ("GET", "/api/workspaces/proj%2Fone/github/checks", r#"{"checks":[{"name":"tests","state":"pass","link":"https://github.com/example/repo/actions/42"}]}"#),
                ("GET", "/api/workspaces/proj%2Fone/github/pr", r#"{"pr":{"url":"https://github.com/example/repo/pull/42","title":"Audit","state":"OPEN","isDraft":true}}"#),
                ("POST", "/api/workspaces/proj%2Fone/github/push", r#"{"available":true,"branch":"feature-audit","upstream":"origin/feature-audit","ahead":0,"remoteUrl":"https://github.com/example/repo"}"#),
                ("POST", "/api/workspaces/proj%2Fone/github/pr", r#"{"url":"https://github.com/example/repo/pull/42","title":"Audit flow","base":"main"}"#),
            ];
            for (method, path, body) in cases {
                let (mut socket, _) = server.accept().expect("request");
                let mut data = Vec::new();
                let mut chunk = [0; 1024];
                let expected_bytes = loop {
                    let n = socket.read(&mut chunk).expect("request bytes");
                    assert!(n > 0, "request ended before its headers");
                    data.extend_from_slice(&chunk[..n]);
                    let Some(header_end) = data.windows(4).position(|bytes| bytes == b"\r\n\r\n").map(|at| at + 4) else { continue };
                    let headers = String::from_utf8_lossy(&data[..header_end]);
                    let length = headers.lines().find_map(|line| {
                        let (name, value) = line.split_once(':')?;
                        name.eq_ignore_ascii_case("content-length").then(|| value.trim().parse::<usize>().expect("content length"))
                    }).unwrap_or(0);
                    break header_end + length;
                };
                while data.len() < expected_bytes {
                    let n = socket.read(&mut chunk).expect("request body bytes");
                    assert!(n > 0, "request ended before its declared body");
                    data.extend_from_slice(&chunk[..n]);
                }
                let text = String::from_utf8_lossy(&data[..expected_bytes]);
                assert!(text.starts_with(&format!("{method} {path} ")), "actual HTTP route: {text}");
                if method == "POST" {
                    assert!(text.contains("\r\ncontent-type: application/json\r\n"), "typed JSON request: {text}");
                    assert!(text.ends_with("{}") || text.ends_with(r#"{"title":"Audit flow","base":"main","body":"Verified locally"}"#), "request body: {text}");
                }
                socket.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).expect("response");
            }
        });
        let client = Client::new(format!("http://{addr}")).expect("test client");
        let status = client.github_status("proj/one").expect("status");
        assert_eq!((status.remote_ahead, status.remote_behind), (2, 1));
        assert_eq!(client.github_checks("proj/one").expect("checks")[0].name, "tests");
        assert!(client.github_pr("proj/one").expect("PR").expect("present").is_draft);
        assert_eq!(client.github_push("proj/one").expect("push").remote_ahead, 0);
        let created = client.github_create_pr("proj/one", "Audit flow", "main", "Verified locally").expect("create");
        assert_eq!(created.url, "https://github.com/example/repo/pull/42");
        receive.join().expect("all five HTTP requests checked");
    }

#[test]
    fn pr_methods_use_the_typed_routes_bodies_and_recorded_responses() {
        use std::io::{Read, Write};
        use std::net::TcpListener;

        let server = TcpListener::bind("127.0.0.1:0").expect("test listener");
        let addr = server.local_addr().expect("test address");
        let receive = std::thread::spawn(move || {
            let url = "https://github.com/example/repo/pull/42";
            let cases = [
                ("GET", "/api/workspaces/proj%2Fone%3F%23/pr-tour?pr=42&regenerate=true", include_str!("../../awui-api/tests/fixtures/pr-tour.json"), None),
                ("POST", "/api/chats/chat%2Fone%3F%23/pr-draft", include_str!("../../awui-api/tests/fixtures/pr-draft.json"), Some(serde_json::json!({"base":"main"}))),
                ("GET", "/api/chats/chat%2Fone%3F%23/pr-watches", include_str!("../../awui-api/tests/fixtures/pr-watches.json"), None),
                ("GET", "/api/chats/chat%2Fone%3F%23/pr-watches", include_str!("../../awui-api/tests/fixtures/pr-watches.json"), None),
                ("POST", "/api/chats/chat%2Fone%3F%23/pr-watch", include_str!("../../awui-api/tests/fixtures/pr-watch.json"), Some(serde_json::json!({"url":url}))),
                ("DELETE", "/api/chats/chat%2Fone%3F%23/pr-watch", include_str!("../../awui-api/tests/fixtures/pr-unwatch.json"), Some(serde_json::json!({"url":url}))),
                ("POST", "/api/workspaces/proj%2Fone%3F%23/pr-repair", include_str!("../../awui-api/tests/fixtures/pr-repair.json"), Some(serde_json::json!({"url":url,"harnessId":"fake"}))),
            ];
            for (method, path, body, expected) in cases {
                let (mut socket, _) = server.accept().expect("request");
                let mut data = Vec::new();
                let mut chunk = [0; 1024];
                let expected_bytes = loop {
                    let n = socket.read(&mut chunk).expect("request bytes");
                    assert!(n > 0, "request ended before its headers");
                    data.extend_from_slice(&chunk[..n]);
                    let Some(header_end) = data.windows(4).position(|bytes| bytes == b"\r\n\r\n").map(|at| at + 4) else { continue };
                    let headers = String::from_utf8_lossy(&data[..header_end]);
                    let length = headers.lines().find_map(|line| {
                        let (name, value) = line.split_once(':')?;
                        name.eq_ignore_ascii_case("content-length").then(|| value.trim().parse::<usize>().expect("content length"))
                    }).unwrap_or(0);
                    break header_end + length;
                };
                while data.len() < expected_bytes {
                    let n = socket.read(&mut chunk).expect("request body bytes");
                    assert!(n > 0, "request ended before its declared body");
                    data.extend_from_slice(&chunk[..n]);
                }
                let text = String::from_utf8_lossy(&data[..expected_bytes]);
                assert!(text.starts_with(&format!("{method} {path} ")), "actual HTTP route: {text}");
                if let Some(expected) = expected {
                    let actual = text.split("\r\n\r\n").last().expect("request body");
                    assert_eq!(serde_json::from_str::<Value>(actual).unwrap(), expected, "JSON body: {text}");
                    assert!(text.contains("\r\ncontent-type: application/json\r\n"), "typed JSON request: {text}");
                } else {
                    assert!(!text.contains("\r\ncontent-length:"), "GET has no body: {text}");
                }
                let status = if method == "POST" && (path.ends_with("/pr-watch") || path.ends_with("/pr-repair")) { "201 Created" } else { "200 OK" };
                socket.write_all(format!("HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).expect("response");
            }
        });
        let client = Client::new(format!("http://{addr}")).expect("test client");
        let url = "https://github.com/example/repo/pull/42";
        let guide = client.pr_tour("proj/one?#", 42, true).expect("tour");
        assert_eq!(guide.tour.files.len(), 5);
        assert!(guide.stale);
        assert_eq!(client.pr_draft("chat/one?#", "  main  ").expect("draft").writer.model.as_deref(), Some("fake/echo"));
        let watches = client.pr_watches("chat/one?#").expect("watch list");
        assert_eq!(watches[0].last_snapshot.failing_runs[0].run_id.as_deref(), Some("931"));
        assert_eq!(client.pr_repair_snapshot("chat/one?#", url).expect("snapshot").unwrap().checks.len(), 2);
        assert_eq!(client.pr_watch("chat/one?#", url).expect("watch").title, "Fix the integration race");
        assert!(client.pr_unwatch("chat/one?#", url).expect("unwatch"));
        assert_eq!(client.pr_repair("proj/one?#", url, "fake").expect("repair").chat_id, "22222222-2222-4222-8222-222222222222");
        receive.join().expect("all PR HTTP requests checked");
    }

    #[test]
    fn pr_stack_methods_use_typed_routes_and_preserve_bodyless_delete() {
        use std::io::{Read, Write};
        use std::net::TcpListener;

        let server = TcpListener::bind("127.0.0.1:0").expect("test listener");
        let addr = server.local_addr().expect("test address");
        let receive = std::thread::spawn(move || {
            let list: Value = serde_json::from_str(include_str!("../../awui-api/tests/fixtures/pr-stack.json")).unwrap();
            let stack = list["stacks"][0].clone();
            let cases = [
                ("GET", "/api/workspaces/proj%2Fone%3F%23/pr-stack", include_str!("../../awui-api/tests/fixtures/pr-stack.json").to_string(), None),
                ("POST", "/api/workspaces/proj%2Fone%3F%23/pr-stack", serde_json::json!({"stack":stack,"layer":stack["layers"][0]}).to_string(), Some(serde_json::json!({"above":105,"title":"Top","body":"Why","push":true}))),
                ("DELETE", "/api/workspaces/proj%2Fone%3F%23/pr-stack/stack%2Fone%3F%23", r#"{"ok":true}"#.to_string(), None),
                ("POST", "/api/workspaces/proj%2Fone%3F%23/pr-stack/stack%2Fone%3F%23/merge", serde_json::json!({"stack":stack,"mergedThrough":null,"refusal":{"pr":105,"message":"not mergeable"},"archiveRefusals":[{"pr":103,"message":"dirty tree"}]}).to_string(), Some(serde_json::json!({"archive":false}))),
            ];
            for (method, path, body, expected) in cases {
                let (mut socket, _) = server.accept().expect("request");
                let mut data = Vec::new();
                let mut chunk = [0; 1024];
                let expected_bytes = loop {
                    let n = socket.read(&mut chunk).expect("request bytes");
                    assert!(n > 0, "request ended before its headers");
                    data.extend_from_slice(&chunk[..n]);
                    let Some(header_end) = data.windows(4).position(|bytes| bytes == b"\r\n\r\n").map(|at| at + 4) else { continue };
                    let headers = String::from_utf8_lossy(&data[..header_end]);
                    let length = headers.lines().find_map(|line| {
                        let (name, value) = line.split_once(':')?;
                        name.eq_ignore_ascii_case("content-length").then(|| value.trim().parse::<usize>().expect("content length"))
                    }).unwrap_or(0);
                    break header_end + length;
                };
                while data.len() < expected_bytes {
                    let n = socket.read(&mut chunk).expect("request body bytes");
                    assert!(n > 0, "request ended before its declared body");
                    data.extend_from_slice(&chunk[..n]);
                }
                let text = String::from_utf8_lossy(&data[..expected_bytes]);
                assert!(text.starts_with(&format!("{method} {path} ")), "actual HTTP route: {text}");
                if let Some(expected) = expected {
                    let actual = text.split("\r\n\r\n").last().expect("request body");
                    assert_eq!(serde_json::from_str::<Value>(actual).unwrap(), expected, "JSON body: {text}");
                    assert!(text.contains("\r\ncontent-type: application/json\r\n"), "typed JSON request: {text}");
                } else {
                    assert!(!text.to_ascii_lowercase().contains("\r\ncontent-length:"), "read and stack delete carry no body: {text}");
                    assert!(!text.to_ascii_lowercase().contains("\r\ncontent-type:"), "no body content type is invented: {text}");
                }
                let status = if method == "POST" && path.ends_with("/pr-stack") { "201 Created" } else { "200 OK" };
                socket.write_all(format!("HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).expect("response");
            }
        });
        let client = Client::new(format!("http://{addr}")).expect("test client");
        assert_eq!(client.pr_stacks("proj/one?#").expect("stack list")[0].layers.len(), 3);
        let request = PrStackCreateRequest { above: Some(105), base: None, title: "Top".into(), body: "Why".into(), push: true };
        assert_eq!(client.pr_stack_create("proj/one?#", &request).expect("create").layer.pr, 105);
        client.pr_stack_delete("proj/one?#", "stack/one?#").expect("delete");
        let merged = client.pr_stack_merge("proj/one?#", "stack/one?#", false).expect("merge");
        assert_eq!(merged.refusal.expect("refusal").pr, 105);
        assert_eq!(merged.archive_refusals[0].pr, 103);
        receive.join().expect("all stack HTTP requests checked");
    }

    #[test]
    fn work_reads_are_get_only_and_decode_recorded_route_shapes() {
        use std::io::{Read, Write};
        use std::net::TcpListener;

        let server = TcpListener::bind("127.0.0.1:0").expect("test listener");
        let addr = server.local_addr().expect("test address");
        let receive = std::thread::spawn(move || {
            let cases = [
                ("/api/chats/chat%2Fone%3F%23/tasks", include_str!("../../awui-api/tests/fixtures/work-tasks.json")),
                ("/api/chats/chat%2Fone%3F%23/side", include_str!("../../awui-api/tests/fixtures/work-side-chats.json")),
                ("/api/races", include_str!("../../awui-api/tests/fixtures/work-races.json")),
                ("/api/chats/chat%2Fone%3F%23/second-opinion", include_str!("../../awui-api/tests/fixtures/work-opinions.json")),
                ("/api/chats/chat%2Fone%3F%23/review-threads", include_str!("../../awui-api/tests/fixtures/work-review-threads.json")),
            ];
            for (path, body) in cases {
                let (mut socket, _) = server.accept().expect("request");
                let mut data = [0; 1024];
                let n = socket.read(&mut data).expect("request bytes");
                assert!(n > 0, "request ended before its headers");
                let text = String::from_utf8_lossy(&data[..n]);
                assert!(text.starts_with(&format!("GET {path} ")), "read-only route: {text}");
                assert!(!text.contains("\r\ncontent-length:"), "a read carries no request body: {text}");
                socket.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).expect("response");
            }
        });
        let client = Client::new(format!("http://{addr}")).expect("test client");
        assert_eq!(client.chat_tasks("chat/one?#").expect("tasks")[0].title, "Panel row");
        assert_eq!(client.side_chats("chat/one?#").expect("side chats")[0].title, "First question");
        assert_eq!(client.races().expect("races")[0].members.len(), 2);
        assert_eq!(client.second_opinions("chat/one?#").expect("opinions")[0].to, "fake-b");
        assert_eq!(client.review_threads("chat/one?#").expect("review threads")[0].anchor.line, Some(12));
        receive.join().expect("all five GET requests checked");
    }

    #[test]
    fn asking_a_second_opinion_posts_the_turn_harness_and_question_and_decodes_the_record() {
        use std::io::{Read, Write};
        use std::net::TcpListener;

        let server = TcpListener::bind("127.0.0.1:0").expect("test listener");
        let addr = server.local_addr().expect("test address");
        let receive = std::thread::spawn(move || {
            let (mut socket, _) = server.accept().expect("request");
            let mut data = Vec::new();
            let mut chunk = [0u8; 1024];
            let header_end = loop {
                let n = socket.read(&mut chunk).expect("request bytes");
                assert!(n > 0, "request ended before its headers");
                data.extend_from_slice(&chunk[..n]);
                if let Some(end) = data.windows(4).position(|w| w == b"\r\n\r\n") { break end + 4; }
            };
            let head = String::from_utf8_lossy(&data[..header_end]).to_string();
            assert!(head.starts_with("POST /api/chats/chat-one/second-opinion "), "the opinion route: {head}");
            let len: usize = head.lines().find_map(|line| line.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse().expect("length"))).expect("content length");
            while data.len() < header_end + len {
                let n = socket.read(&mut chunk).expect("body bytes");
                assert!(n > 0, "request ended before its body");
                data.extend_from_slice(&chunk[..n]);
            }
            let body: serde_json::Value = serde_json::from_slice(&data[header_end..header_end + len]).expect("json body");
            assert_eq!(body, serde_json::json!({"turn":2,"harness":"claude","ask":"and?"}));
            socket.write_all(b"HTTP/1.1 201 OK\r\nContent-Type: application/json\r\nConnection: close\r\n\r\n").expect("response");
            socket.write_all(include_str!("../../awui-api/tests/fixtures/work-opinion-result.json").as_bytes()).expect("fixture");
        });
        let client = Client::new(format!("http://{addr}")).expect("test client");
        let asked = client.ask_second_opinion("chat-one", 2, "claude", " and? ").expect("opinion");
        assert_eq!(asked.opinion.to, "fake-b");
        assert_eq!(asked.snapshot.expect("its chat").chat_id, "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa");
        receive.join().expect("the one POST checked");
    }

    #[test]
    fn compare_and_race_actions_use_the_typed_routes_bodies_and_recorded_responses() {
        use std::io::{Read, Write};
        use std::net::TcpListener;

        let server = TcpListener::bind("127.0.0.1:0").expect("test listener");
        let addr = server.local_addr().expect("test address");
        let receive = std::thread::spawn(move || {
            let cases: [(&str, &str, Option<serde_json::Value>, &str); 5] = [
                ("GET", "/api/races/66666666-6666-4666-8666-666666666666", None, include_str!("../../awui-api/tests/fixtures/race.json")),
                ("POST", "/api/compare", Some(serde_json::json!({"workspaceId":"ws-alpha","name":"compare","base":"HEAD","prompt":"edit","choices":[{"harnessId":"fake","model":"fake/echo"},{"harnessId":"fake-b"}]})), include_str!("../../awui-api/tests/fixtures/compare.json")),
                ("POST", "/api/races/66666666-6666-4666-8666-666666666666/winner", Some(serde_json::json!({"chatId":"77777777-7777-4777-8777-777777777777","mode":"apply"})), include_str!("../../awui-api/tests/fixtures/race-winner.json")),
                ("POST", "/api/races/66666666-6666-4666-8666-666666666666/cleanup", Some(serde_json::json!({"discard":["88888888-8888-4888-8888-888888888888"]})), include_str!("../../awui-api/tests/fixtures/race-cleanup.json")),
                ("GET", "/api/races/66666666-6666-4666-8666-666666666666/members/77777777-7777-4777-8777-777777777777/diff?path=src%2Fa.ts", None, include_str!("../../awui-api/tests/fixtures/race-member-diff.json")),
            ];
            for (method, path, expected, body) in cases {
                let (mut socket, _) = server.accept().expect("request");
                let mut data = Vec::new();
                let mut chunk = [0; 1024];
                let expected_bytes = loop {
                    let n = socket.read(&mut chunk).expect("request bytes");
                    assert!(n > 0, "request ended before its headers");
                    data.extend_from_slice(&chunk[..n]);
                    let Some(header_end) = data.windows(4).position(|bytes| bytes == b"\r\n\r\n").map(|at| at + 4) else { continue };
                    let headers = String::from_utf8_lossy(&data[..header_end]);
                    let length = headers.lines().find_map(|line| {
                        let (name, value) = line.split_once(':')?;
                        name.eq_ignore_ascii_case("content-length").then(|| value.trim().parse::<usize>().expect("content length"))
                    }).unwrap_or(0);
                    break header_end + length;
                };
                while data.len() < expected_bytes {
                    let n = socket.read(&mut chunk).expect("request body bytes");
                    assert!(n > 0, "request ended before its declared body");
                    data.extend_from_slice(&chunk[..n]);
                }
                let text = String::from_utf8_lossy(&data[..expected_bytes]);
                assert!(text.starts_with(&format!("{method} {path} ")), "actual HTTP route: {text}");
                if let Some(expected) = expected {
                    let actual = text.split("\r\n\r\n").last().expect("request body");
                    assert_eq!(serde_json::from_str::<Value>(actual).unwrap(), expected, "JSON body: {text}");
                    assert!(text.contains("\r\ncontent-type: application/json\r\n"), "typed JSON request: {text}");
                } else {
                    assert!(!text.contains("\r\ncontent-length:"), "GET has no body: {text}");
                }
                let status = if method == "POST" && path.ends_with("/compare") { "201 Created" } else { "200 OK" };
                socket.write_all(format!("HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).expect("response");
            }
        });
        let client = Client::new(format!("http://{addr}")).expect("test client");
        let race = client.race("66666666-6666-4666-8666-666666666666").expect("race");
        assert_eq!(race.winner_chat_id.as_deref(), Some("77777777-7777-4777-8777-777777777777"));
        let request = CompareRequest {
            workspace_id: "ws-alpha".into(),
            name: "compare".into(),
            base: "HEAD".into(),
            prompt: "edit".into(),
            choices: vec![
                CompareChoice { harness_id: "fake".into(), model: Some("fake/echo".into()), thinking_level: None, extra: Default::default() },
                CompareChoice { harness_id: "fake-b".into(), model: None, thinking_level: None, extra: Default::default() },
            ],
            extra: Default::default(),
        };
        let started = client.compare(&request).expect("compare");
        assert_eq!(started.race_id.as_deref(), Some("66666666-6666-4666-8666-666666666666"));
        assert!(started.results[0].snapshot.is_some());
        assert_eq!(started.results[1].error.as_deref(), Some("fatal: invalid reference: no-such-ref"));
        // The same receipt the request stored: a retried press reuses it; a changed body
        // derives a different key.
        let key = client.idempotency_key("POST", "/api/compare", &serde_json::to_value(&request).unwrap()).expect("receipt");
        assert!(!key.is_empty());
        let winner = client.race_winner("66666666-6666-4666-8666-666666666666", &RaceWinnerRequest { chat_id: "77777777-7777-4777-8777-777777777777".into(), mode: Some("apply".into()), extra: Default::default() }).expect("winner");
        assert_eq!(winner.mode, "keep");
        assert!(!winner.applied);
        let cleanup = client.race_cleanup("66666666-6666-4666-8666-666666666666", &RaceCleanupRequest { discard: vec!["88888888-8888-4888-8888-888888888888".into()], extra: Default::default() }).expect("cleanup");
        assert!(cleanup.results[0].removed);
        // The escaped query the endpoint builds: the file path reaches the server as one word.
        let diff = client.race_member_diff("66666666-6666-4666-8666-666666666666", "77777777-7777-4777-8777-777777777777", "src/a.ts").expect("member diff");
        assert_eq!(diff.path, "src/a.ts");
        assert_eq!(diff.diff.as_ref().unwrap().added, 2);
        receive.join().expect("all compare HTTP requests checked");
    }

    #[test]
    fn continue_on_and_bring_back_post_their_routes_and_decode_the_typed_answers() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        let server = TcpListener::bind("127.0.0.1:0").expect("test listener");
        let addr = server.local_addr().expect("test address");
        let receive = std::thread::spawn(move || {
            let snapshot = r#"{"chatId":"r-desk1234-remote","harnessId":"fake","sessionId":null,"workspace":{"id":"w1","path":"/home/desk/demo","name":"demo"},"title":"first","status":"idle","items":[],"queue":{"steering":[],"followUp":[]},"pending":[],"config":{"model":null,"thinkingLevel":null,"models":[],"thinkingLevels":[]},"capabilities":{},"extensionStatus":{},"context":null,"usage":null,"todos":[],"checkpoints":[],"chain":[],"chainPaused":null,"continueAt":null,"viewers":0,"contextHistory":[],"generation":0,"lastEventId":0,"limitedAccounts":[]}"#;
            for expected in [
                ("POST", "/api/chats/chat%2Fone%3F%23/computers/desk%2F1%3F%23/continue", 201, format!(r#"{{"chatId":"r-desk1234-remote","snapshot":{snapshot},"handoffRef":"refs/continue/abc","worktree":"/home/desk/demo/.awui/worktrees/continue-abc","head":"abc123"}}"#)),
                ("POST", "/api/chats/chat%2Fone%3F%23/bring-back", 200, r#"{"ref":"refs/remotes/link-desk/main","head":"abc123","size":4096}"#.to_string()),
            ] {
                let (method, path, status, body) = expected;
                let (mut socket, _) = server.accept().expect("request");
                let mut data = Vec::new();
                let mut chunk = [0; 4096];
                let expected_bytes = loop {
                    let n = socket.read(&mut chunk).expect("request bytes");
                    assert!(n > 0, "request ended before its headers");
                    data.extend_from_slice(&chunk[..n]);
                    let Some(end) = data.windows(4).position(|x| x == b"\r\n\r\n").map(|x| x + 4) else { continue };
                    let length = String::from_utf8_lossy(&data[..end]).lines().find_map(|line| {
                        let (name, value) = line.split_once(':')?;
                        name.eq_ignore_ascii_case("content-length").then(|| value.trim().parse::<usize>().unwrap_or(0))
                    }).unwrap_or(0);
                    if data.len() >= end + length { break end + length; }
                };
                let text = String::from_utf8_lossy(&data[..expected_bytes]);
                assert!(text.starts_with(&format!("{method} {path} ")), "actual HTTP route: {text}");
                assert!(text.contains("idempotency-key:") || text.contains("Idempotency-Key:"), "mutating calls carry a receipt: {text}");
                socket.write_all(format!("HTTP/1.1 {status} OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).expect("response");
            }
        });
        let client = Client::new(format!("http://{addr}")).expect("test client");
        let made = client.continue_on("chat/one?#", "desk/1?#", &serde_json::json!({"how":"copy","whole":true,"targetRepo":"/home/desk/demo"})).expect("continue");
        assert_eq!(made.chat_id, "r-desk1234-remote");
        assert_eq!(made.handoff_ref.as_deref(), Some("refs/continue/abc"));
        let back = client.bring_back("chat/one?#", &serde_json::json!({})).expect("bring back");
        assert_eq!(back.ref_, "refs/remotes/link-desk/main");
        assert_eq!(back.size, Some(4096));
        receive.join().expect("both transfer requests checked");
    }

    #[test]
    fn origins_must_be_http_without_an_api_path_or_query() {
        assert!(valid_base("http://127.0.0.1:4783/").is_ok());
        assert!(valid_base("127.0.0.1:4783").is_err());
        assert!(valid_base("http://127.0.0.1:4783/api").is_err());
        assert!(valid_base("http://127.0.0.1:4783/?x=1").is_err());
        assert!(valid_base("http://127.0.0.1:4783/#other").is_err());
    }

    #[test]
    fn transcribe_voice_sends_the_audio_bytes_and_query_to_the_voice_route() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("listener");
        let address = listener.local_addr().expect("address");
        let audio = b"RIFF\x24\x00\x00\x00WAVE".to_vec();
        let sent = audio.clone();
        let server = std::thread::spawn(move || {
            for expected in [None, Some(r#""code":"voice_not_configured","message":"Configure a transcription provider in Settings → Voice""#)] {
                let (mut socket, _) = listener.accept().expect("connection");
                let mut data = Vec::new();
                let mut chunk = [0; 4096];
                let header_end = loop {
                    let n = socket.read(&mut chunk).expect("request");
                    assert!(n > 0, "headers ended early");
                    data.extend_from_slice(&chunk[..n]);
                    if let Some(at) = data.windows(4).position(|w| w == b"\r\n\r\n") { break at + 4; }
                };
                let headers = String::from_utf8_lossy(&data[..header_end]).to_string();
                assert!(headers.starts_with("POST /api/voice/transcribe?mime=audio%2Fwav&durationMs=7800&language=pt-BR "), "route and query: {headers}");
                assert!(headers.contains("\r\ncontent-type: audio/wav\r\n") || headers.contains("\r\nContent-Type: audio/wav\r\n"), "audio type: {headers}");
                let length = headers.lines().find_map(|line| {
                    let (name, value) = line.split_once(':')?;
                    name.eq_ignore_ascii_case("content-length").then(|| value.trim().parse::<usize>().expect("length"))
                }).expect("content length");
                while data.len() < header_end + length {
                    let n = socket.read(&mut chunk).expect("body");
                    assert!(n > 0);
                    data.extend_from_slice(&chunk[..n]);
                }
                assert_eq!(&data[header_end..header_end + length], sent.as_slice(), "the WAV bytes reach the server unchanged");
                let (status, body) = match expected {
                    None => ("200 OK", r#"{"text":"make the header sticky","provider":"openai-compatible"}"#),
                    Some(error) => ("409 Conflict", Box::leak(format!(r#"{{"error":{{{error}}}}}"#).into_boxed_str()) as &str),
                };
                socket.write_all(format!("HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).expect("response");
            }
        });
        let client = Client::new(format!("http://{address}")).expect("client");
        let transcript = client.transcribe_voice(&audio, "audio/wav", Some(7_800), Some("pt-BR")).expect("transcript");
        assert_eq!(transcript.text, "make the header sticky");
        assert_eq!(transcript.provider, api::VoiceProvider::OpenaiCompatible);
        let refused = client.transcribe_voice(&audio, "audio/wav", Some(7_800), Some("pt-BR")).expect_err("missing provider");
        assert!(refused.to_string().contains("Configure a transcription provider in Settings → Voice"), "{refused}");
        assert!(client.transcribe_voice(b"", "audio/wav", None, None).is_err(), "empty audio is refused before a request");
        server.join().expect("request thread");
    }

    #[test]
    fn speak_sends_text_to_the_voice_route_and_returns_the_audio_bytes() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("listener");
        let address = listener.local_addr().expect("address");
        let server = std::thread::spawn(move || {
            for expected in [None, Some(r#""error":"Reading aloud is not set up","code":"voice_off""#)] {
                let (mut socket, _) = listener.accept().expect("connection");
                let mut data = Vec::new();
                let mut chunk = [0; 4096];
                let header_end = loop {
                    let n = socket.read(&mut chunk).expect("request");
                    assert!(n > 0, "headers ended early");
                    data.extend_from_slice(&chunk[..n]);
                    if let Some(at) = data.windows(4).position(|w| w == b"\r\n\r\n") { break at + 4; }
                };
                let headers = String::from_utf8_lossy(&data[..header_end]).to_string();
                assert!(headers.starts_with("POST /api/voice/speak "), "route: {headers}");
                assert!(headers.to_ascii_lowercase().contains("\r\ncontent-type: application/json\r\n"), "type: {headers}");
                let length = headers.lines().find_map(|line| {
                    let (name, value) = line.split_once(':')?;
                    name.eq_ignore_ascii_case("content-length").then(|| value.trim().parse::<usize>().expect("length"))
                }).expect("content length");
                while data.len() < header_end + length {
                    let n = socket.read(&mut chunk).expect("body");
                    assert!(n > 0);
                    data.extend_from_slice(&chunk[..n]);
                }
                assert_eq!(serde_json::from_slice::<Value>(&data[header_end..header_end + length]).unwrap(), serde_json::json!({"text":"Read this.","format":"wav"}));
                let (status, content_type, body) = match expected {
                    None => ("200 OK", "audio/wav", b"RIFF-audio".to_vec()),
                    Some(error) => ("409 Conflict", "application/json", format!(r#"{{{error}}}"#).into_bytes()),
                };
                socket.write_all(format!("HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).as_bytes()).expect("response");
                socket.write_all(&body).expect("body");
            }
        });
        let client = Client::new(format!("http://{address}")).expect("client");
        assert_eq!(client.speak("Read this.").expect("audio"), b"RIFF-audio");
        let refused = client.speak("Read this.").expect_err("off");
        assert!(refused.to_string().contains("Reading aloud is not set up"), "{refused}");
        server.join().expect("request thread");
    }
}
