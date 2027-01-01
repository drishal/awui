//! Wire types for the native client, from src/shared/protocol.ts and chat.ts.
//! Serde ignores fields added by a newer server. Untagged enums retain unknown kinds,
//! while tolerant scalars use defaults or `Value` for harness-specific extensions.
use serde::{Deserialize, Serialize};
use crate::FallbackOffer;
use serde_json::Value;

/// The health response is identified by a present build field; it may be null without a built UI.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Health {
    pub ok: bool,
    pub build: Option<String>,
}

/// The flags the server accepts when a native session becomes a live chat again.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ResumeOptions {
    pub reclaim: bool,
    pub ignore_herdr: bool,
}

/// The shell line resuming a session in its harness's own CLI, plus the live-writer warning.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResumeCommand {
    pub command: String,
    /// Close the current awui chat before resuming so only one process writes the session.
    pub live: bool,
    /// A previous handover locked the session until one send reclaims it.
    #[serde(default)]
    pub held: Option<bool>,
    #[serde(flatten)]
    pub extra: std::collections::BTreeMap<String, Value>,
}
use std::collections::BTreeMap;

/// The person's mark change. A nested snooze option distinguishes absent from an explicit JSON null.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionMarkChange {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pinned: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub archived: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub settled: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub snoozed_until: Option<Option<i64>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unread: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub replace: Option<bool>,
}

/// The server's mark response, including read-only marks the next listing also carries.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SessionMarkState {
    pub pinned: Option<bool>,
    pub archived: Option<bool>,
    pub settled: Option<bool>,
    pub snoozed_until: Option<i64>,
    pub unread: Option<bool>,
    pub replace: Option<bool>,
    pub parked: Option<bool>,
    pub inbox: Option<bool>,
}

/// The read-only preview for a hover card. The server never starts a harness for it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SessionPreview {
    pub prompt: Option<String>,
    pub answer: Option<String>,
    pub turns: f64,
    pub model: Option<String>,
    pub files: Vec<String>,
}

/// One transcript hit and its kind, with the server's precomputed UTF-16 highlight span.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatSearchHit {
    pub kind: String,
    pub turn: Option<u32>,
    pub snippet: String,
    pub ranges: Vec<[u16; 2]>,
}

/// A session and its matching transcript fragments.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatSearchResult {
    pub session: Value,
    pub hits: Vec<ChatSearchHit>,
    pub more: usize,
    pub content_available: Option<bool>,
}

/// The bounded search answer. An unread transcript is distinct from no match.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ChatSearch {
    pub results: Vec<ChatSearchResult>,
    pub workspaces: Vec<Workspace>,
    pub scanned: usize,
    pub total: usize,
    pub truncated: bool,
    pub titular_only: usize,
    pub failed: usize,
    pub content: usize,
}

/// One fixed-string source match.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectSearchMatch {
    pub path: String,
    pub line: u32,
    pub text: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ProjectSearch {
    pub matches: Vec<ProjectSearchMatch>,
    pub truncated: bool,
}

/// A project's file listing for the viewer's Go to file search and the @mention picker.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct FileList {
    pub files: Vec<String>,
}

/// One project file's bounded read (`file-view.ts`): the first 512 KB cut at a line, and no
/// text for a binary file. `text: null` is binary; the extension never decides it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct FileView {
    /// Relative to the project, with forward slashes.
    pub path: String,
    /// Bytes on disk, not only the bytes read.
    pub size: u64,
    /// Its text, or null for a binary file.
    pub text: Option<String>,
    pub binary: bool,
    /// Only the first part was read (the viewer says so).
    pub truncated: bool,
    /// Lines in `text`.
    pub lines: u64,
}

/// One raw upload's answer from the exclusive-create route.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct FileUpload {
    pub path: String,
    pub bytes: u64,
}

/// An epoch timestamp in milliseconds, or the time of an item's completion.
pub type Timestamp = i64;

/// A string field the server may send as an explicit JSON null when it means an empty one.
pub(crate) fn nullable_string<'de, D>(deserializer: D) -> Result<String, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Ok(Option::<String>::deserialize(deserializer)?.unwrap_or_default())
}

/// A map field the server may send as an explicit JSON null when it means no entries.
pub(crate) fn nullable_map<'de, D, V>(deserializer: D) -> Result<BTreeMap<String, V>, D::Error>
where
    D: serde::Deserializer<'de>,
    V: Deserialize<'de>,
{
    Ok(Option::<BTreeMap<String, V>>::deserialize(deserializer)?.unwrap_or_default())
}

/// A list field the server may send as an explicit JSON null when it means no entries.
pub(crate) fn nullable_vec<'de, D, V>(deserializer: D) -> Result<Vec<V>, D::Error>
where
    D: serde::Deserializer<'de>,
    V: Deserialize<'de>,
{
    Ok(Option::<Vec<V>>::deserialize(deserializer)?.unwrap_or_default())
}

/// A project's identity and its server-side path. Clients never construct paths from it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Workspace {
    pub id: String,
    /// Remote linked snapshots deliberately redact this path; an empty value means project-relative files only.
    #[serde(default, deserialize_with = "nullable_string")]
    pub path: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub direnv: Option<Value>,
}

/// What a harness says it can do. Missing capabilities mean false, as older servers omit them.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct HarnessCapabilities {
    pub supports_steer: bool,
    pub supports_follow_up: bool,
    pub supports_thinking_level: bool,
    pub supports_thinking_default: bool,
    pub supports_compact: bool,
    pub supports_extensions: bool,
    pub supports_interactive_requests: bool,
    pub supports_rename: bool,
    pub supports_model_selection: bool,
    pub supports_agent_selection: bool,
    pub supports_fork: bool,
    pub supports_branches: bool,
    pub supports_handoff: bool,
    pub supports_rewind: bool,
    pub supports_html_render: bool,
    pub supports_queue_edit: bool,
    pub supports_permission_mode: bool,
    pub supports_resume_command: bool,
    pub jobs_survive_restart: bool,
    pub supports_account_selection: bool,
    pub supports_project_folders: bool,
    pub web_only: bool,
    pub read_only_harness: bool,
    pub supports_read_only_open: bool,
}

/// One selectable model. Key is provider/id, including that slash when sent to the server.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelInfo {
    pub key: String,
    pub provider: String,
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub provider_name: Option<String>,
    #[serde(default)]
    pub reasoning: Option<bool>,
    #[serde(default)]
    pub vision: Option<bool>,
    #[serde(default)]
    pub levels: Vec<String>,
    #[serde(default)]
    pub favorite: Option<bool>,
    #[serde(default)]
    pub custom: Option<bool>,
}

/// One model of the public catalogue the Compare chart reads (`ModelScore`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelScore {
    /// The model under one name whoever sells it (awui-view's `model_score_key`).
    pub key: String,
    pub name: String,
    /// The catalogue's own 0–100 score.
    pub score: f64,
    /// List price in dollars per million tokens, three input to one output.
    pub price: f64,
}

/// `GET /api/model-scores`: `enabled` is config.yml's `model_scores`; off, nothing is fetched and the list is empty.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ModelScoresResponse {
    pub enabled: bool,
    pub models: Vec<ModelScore>,
}

/// A harness permission mode.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PermissionMode {
    pub id: String,
    pub label: String,
    pub description: String,
    #[serde(default)]
    pub caution: Option<bool>,
    #[serde(default)]
    pub is_default: Option<bool>,
}

/// A conversation role, distinct from a delegated worker type.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentInfo {
    pub id: String,
    pub label: String,
    pub description: String,
}

/// The composer's current model and selectable settings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatConfig {
    pub model: Option<String>,
    pub thinking_level: Option<String>,
    #[serde(default)]
    pub models: Vec<ModelInfo>,
    #[serde(default)]
    pub thinking_levels: Vec<String>,
    #[serde(default)]
    pub agent: Option<String>,
    #[serde(default)]
    pub agents: Vec<AgentInfo>,
    #[serde(default)]
    pub thinking_sent: Option<String>,
    #[serde(default)]
    pub permission_mode: Option<String>,
    #[serde(default)]
    pub permission_modes: Vec<PermissionMode>,
}

/// Harness status for bootstrap and agent pickers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HarnessStatus {
    pub id: String,
    pub display_name: String,
    #[serde(default)]
    pub base_id: Option<String>,
    pub available: bool,
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub version_detail: Option<String>,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub warnings: Vec<String>,
    pub capabilities: HarnessCapabilities,
    #[serde(default)]
    pub overrides: BTreeMap<String, String>,
    pub accent: String,
    #[serde(default)]
    pub enabled: Option<bool>,
    #[serde(default)]
    pub setup_command: Option<String>,
    #[serde(default)]
    pub icon: Option<String>,
}

/// What setup knows of one agent: no credential, only what the agent's own CLI says of itself.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetupAgent {
    /// The page that says how to install it.
    #[serde(default)]
    pub install_page: Option<String>,
    /// Its program is on the computer, whether or not it starts.
    #[serde(default)]
    pub installed: bool,
    /// `in`, `out` or `waiting`; absent where the agent gives no answer worth trusting.
    #[serde(default)]
    pub sign_in: Option<String>,
    /// The page a waiting login opened, for a browser that did not open by itself.
    #[serde(default)]
    pub sign_in_page: Option<String>,
    #[serde(default)]
    pub sign_in_failed: bool,
}

/// `GET /api/setup`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetupInfo {
    #[serde(default)]
    pub pending: bool,
    #[serde(default)]
    pub agents: BTreeMap<String, SetupAgent>,
}

/// The sign-in URLs another device signs in at (bootstrap's `pairing`). Empty while other devices are off.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BootstrapPairing {
    #[serde(default)]
    pub urls: Vec<String>,
}

/// Authentication state, never credentials. This is the only auth data bootstrap carries.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BootstrapAuth {
    pub mode: String,
    pub username: Option<String>,
    pub remote_enabled: bool,
}

/// The server state a native shell needs before its first paint.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Bootstrap {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voice_mode: Option<crate::VoiceMode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voice_speak: Option<bool>,
    pub version: String,
    pub build: String,
    pub auth: BootstrapAuth,
    #[serde(default)]
    pub harnesses: Vec<HarnessStatus>,
    #[serde(default)]
    pub roots: Vec<String>,
    #[serde(default)]
    pub home: String,
    #[serde(default)]
    pub grants: Option<Vec<String>>,
    #[serde(default)]
    pub start_harness: Option<String>,
    #[serde(default, deserialize_with = "nullable_map")]
    pub model_prefs: BTreeMap<String, Value>,
    #[serde(default)]
    pub limits: Value,
    #[serde(default)]
    pub pairing: BootstrapPairing,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

/// A chat's lifecycle. A status not known by this client remains drawable as JSON.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChatStatus {
    Starting,
    Idle,
    Running,
    Stopping,
    Compacting,
    Error,
    Disposed,
    #[serde(untagged)]
    Other(String),
}

impl ChatStatus {
    /// Whether the server says the run has settled. This never infers settlement from an item.
    pub fn is_settled(&self) -> bool {
        matches!(self, Self::Idle | Self::Error | Self::Disposed)
    }
}

/// Token and timing figures for a session. JSON numbers may be non-integral on a real server.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SessionUsage {
    pub turns: f64,
    pub steps: f64,
    pub input: f64,
    pub cached_input: f64,
    pub cache_write: f64,
    pub output: f64,
    pub cost: Option<f64>,
    pub llm_ms: Option<f64>,
    pub ttft_ms: Option<f64>,
    pub tokens_per_second: Option<f64>,
    pub prompt_cache_ttl_ms: Option<f64>,
    pub prompt_cache_expires_at: Option<f64>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

/// A session row, including the optional live-chat fields absent from disk-only sessions.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionSummary {
    pub id: String,
    pub harness_id: String,
    pub title: String,
    pub updated_at: Option<String>,
    #[serde(default)]
    pub message_count: Option<u64>,
    #[serde(default)]
    pub usage: Option<SessionUsage>,
    #[serde(default)]
    pub live_chat_id: Option<String>,
    #[serde(default)]
    pub status: Option<ChatStatus>,
    #[serde(default)]
    pub pinned: Option<bool>,
    #[serde(default)]
    pub archived: Option<bool>,
    #[serde(default)]
    pub settled: Option<bool>,
    #[serde(default)]
    pub snoozed_until: Option<Timestamp>,
    #[serde(default)]
    pub unread: Option<bool>,
    #[serde(default)]
    pub inbox: Option<bool>,
    #[serde(default)]
    pub parked: Option<bool>,
    #[serde(default)]
    pub asking: Option<bool>,
    #[serde(default)]
    pub origin: Option<String>,
    #[serde(default)]
    pub workspace_id: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub agent_status: Option<Value>,
    #[serde(default)]
    pub delegated_count: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub computer: Option<crate::computers::ComputerInfo>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

/// `GET /api/sessions`: project rows and non-fatal per-harness errors.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionsOverview {
    #[serde(default)]
    pub workspaces: Vec<Workspace>,
    #[serde(default)]
    pub sessions: Vec<SessionSummary>,
    #[serde(default)]
    pub errors: Vec<String>,
    #[serde(default)]
    pub checkouts: BTreeMap<String, Value>,
    #[serde(default)]
    pub orders: BTreeMap<String, Vec<String>>,
    #[serde(default)]
    pub icons: BTreeMap<String, Value>,
}

/// A reference to raster bytes held by the server, never an inline image payload.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImageRef {
    pub id: String,
    pub mime_type: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UserItem {
    pub id: String,
    pub text: String,
    #[serde(default)]
    pub image_count: Option<u64>,
    #[serde(default)]
    pub images: Vec<ImageRef>,
    #[serde(default)]
    pub command: Option<bool>,
    #[serde(default)]
    pub interjected: Option<bool>,
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default)]
    pub at: Option<Timestamp>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AssistantItem {
    pub id: String,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub thinking: String,
    #[serde(default)]
    pub streaming: bool,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub at: Option<Timestamp>,
    #[serde(default)]
    pub ended_at: Option<Timestamp>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiffLine {
    pub kind: String,
    pub text: String,
    #[serde(default)]
    pub line: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolDiff {
    #[serde(default)]
    pub lines: Vec<DiffLine>,
    pub added: u64,
    pub removed: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiffStat {
    pub added: u64,
    pub removed: u64,
}

/// The normalized result facts that have an established shared shape; further facts stay in `extra`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ToolResultFacts {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub diff: Option<ToolDiff>,
    pub paths: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub script: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plan: Option<String>,
    pub todos: Vec<TodoItem>,
    pub jobs: Vec<Value>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

/// Structured tool fields are named separately from `extra` so callers can render them directly. An absent field
/// stays absent when written again: the views read a present `script` or `subagents` as what the call is.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolItem {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub args: String,
    pub status: ToolStatus,
    #[serde(default)]
    pub output: String,
    #[serde(default)]
    pub truncated: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unfinished: Option<bool>,
    pub category: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_kind: Option<String>,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub paths: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diff_stat: Option<DiffStat>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diff: Option<ToolDiff>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub facts: Option<ToolResultFacts>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subagents: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub script: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub html_render: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i64>,
    #[serde(default)]
    pub images: Vec<ImageRef>,
    #[serde(default)]
    pub jobs: Vec<Value>,
    #[serde(default)]
    pub candidates: Vec<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decided: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<Timestamp>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended_at: Option<Timestamp>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolStatus {
    Running,
    Done,
    Error,
    #[serde(untagged)]
    Other(String),
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct NoticeItem {
    pub id: String,
    pub level: String,
    pub text: String,
    pub title: Option<String>,
    pub detail: Option<String>,
    pub detail_format: Option<String>,
    pub action: Option<Value>,
    pub at: Option<Timestamp>,
    pub ambient: Option<bool>,
    pub chat_id: Option<String>,
    pub fallback: Option<FallbackOffer>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

/// An approval, question, editor, or form. Unknown kinds use `Other` rather than vanishing.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InteractionRequest {
    pub id: String,
    pub kind: String,
    pub title: String,
    #[serde(default)]
    pub message: Option<String>,
    #[serde(default)]
    pub options: Vec<String>,
    #[serde(default)]
    pub option_details: Vec<String>,
    #[serde(default)]
    pub placeholder: Option<String>,
    #[serde(default)]
    pub prefill: Option<String>,
    #[serde(default)]
    pub secret: Option<bool>,
    #[serde(default)]
    pub expires_at: Option<Timestamp>,
    #[serde(default)]
    pub created_at: Timestamp,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RequestItem {
    pub id: String,
    pub request: InteractionRequest,
    #[serde(default)]
    pub outcome: Option<String>,
    #[serde(default)]
    pub denial_reason: Option<String>,
    #[serde(default)]
    pub at: Option<Timestamp>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

/// The transcript uses `kind`; item `type` is also accepted for forward-compatible transports.
/// The item tag is inspected by a custom Deserialize implementation, never inferred from fields.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(untagged)]
pub enum ChatItem {
    User(UserItem),
    Assistant(AssistantItem),
    Tool(Box<ToolItem>),
    Request(RequestItem),
    Notice(NoticeItem),
    Other(Value),
}

impl ChatItem {
    /// Deserialize by `kind` first, not by field shapes: a notice and a request can overlap.
    pub fn from_value(value: Value) -> Self {
        let kind = value
            .get("kind")
            .or_else(|| value.get("type"))
            .and_then(Value::as_str);
        match kind {
            Some("user") => {
                serde_json::from_value(value.clone()).map_or(Self::Other(value), Self::User)
            }
            Some("assistant") => {
                serde_json::from_value(value.clone()).map_or(Self::Other(value), Self::Assistant)
            }
            Some("tool") => serde_json::from_value(value.clone())
                .map_or(Self::Other(value.clone()), |item| {
                    Self::Tool(Box::new(item))
                }),
            Some("request") => {
                serde_json::from_value(value.clone()).map_or(Self::Other(value), Self::Request)
            }
            Some("notice") => {
                serde_json::from_value(value.clone()).map_or(Self::Other(value), Self::Notice)
            }
            _ => Self::Other(value),
        }
    }

    /// The stable item id when the item belongs to the current protocol.
    pub fn id(&self) -> Option<&str> {
        match self {
            Self::User(item) => Some(&item.id),
            Self::Assistant(item) => Some(&item.id),
            Self::Tool(item) => Some(&item.id),
            Self::Request(item) => Some(&item.id),
            Self::Notice(item) => Some(&item.id),
            Self::Other(value) => value.get("id").and_then(Value::as_str),
        }
    }
}

/// Unit deserialization looks at the discriminant before attempting a typed variant.
impl<'de> Deserialize<'de> for ChatItem {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        Ok(Self::from_value(Value::deserialize(deserializer)?))
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct QueueState {
    /// Live occurrence IDs in steering, then follow-up order. Absent on older servers.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub ids: Vec<String>,
    pub steering: Vec<String>,
    pub follow_up: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TodoItem {
    pub phase: Option<String>,
    pub text: String,
    pub status: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ContextCategory {
    pub id: String,
    pub label: String,
    pub tokens: f64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ContextUsage {
    pub tokens: Option<f64>,
    pub window: f64,
    pub percent: Option<f64>,
    pub categories: Vec<ContextCategory>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ContextPoint {
    pub percent: Option<f64>,
    pub tokens: Option<f64>,
}

/// One whole chat. Newer orchestration, page, and side-chat fields stay in `extra`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatSnapshot {
    pub chat_id: String,
    pub harness_id: String,
    pub session_id: Option<String>,
    pub workspace: Workspace,
    pub title: String,
    pub status: ChatStatus,
    pub run_started_at: Option<Timestamp>,
    #[serde(default)]
    pub items: Vec<ChatItem>,
    #[serde(default)]
    pub queue: QueueState,
    #[serde(default)]
    pub pending: Vec<InteractionRequest>,
    pub config: ChatConfig,
    pub capabilities: HarnessCapabilities,
    #[serde(default)]
    pub extension_status: BTreeMap<String, String>,
    /// What the model thinks you will ask next, for the empty composer.
    #[serde(default)]
    pub suggestion: Option<String>,
    #[serde(default)]
    pub context: Option<ContextUsage>,
    #[serde(default)]
    pub usage: Option<SessionUsage>,
    #[serde(default)]
    pub todos: Vec<TodoItem>,
    #[serde(default)]
    pub checkpoints: Vec<u64>,
    #[serde(default)]
    pub context_history: Vec<ContextPoint>,
    #[serde(default)]
    pub generation: u64,
    #[serde(default)]
    pub last_event_id: u64,
    #[serde(default)]
    pub viewers: u64,
    #[serde(default)]
    pub continue_at: Option<Timestamp>,
    #[serde(default)]
    pub chain: Vec<Value>,
    #[serde(default)]
    pub chain_paused: Option<String>,
    #[serde(default)]
    pub limited_accounts: Vec<String>,
    #[serde(default)]
    pub delegated: Vec<Value>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

/// The accepted answer vocabulary. Form data and future harness answers remain JSON.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum InteractionAnswer {
    Select {
        value: String,
    },
    Confirm {
        confirmed: bool,
    },
    Input {
        value: String,
    },
    Editor {
        value: String,
    },
    Form {
        data: BTreeMap<String, Value>,
    },
    Cancel,
    #[serde(untagged)]
    Other(Value),
}

/// `ChatEvent` from the protocol. Every frame is sent as SSE `event: chat`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", rename_all_fields = "camelCase")]
pub enum ChatEvent {
    Snapshot {
        snapshot: Box<ChatSnapshot>,
    },
    Item {
        item: ChatItem,
    },
    Delta {
        item_id: String,
        field: String,
        append: String,
    },
    Status {
        status: ChatStatus,
        #[serde(default)]
        run_started_at: Option<Timestamp>,
        #[serde(default)]
        pending: Option<Vec<InteractionRequest>>,
    },
    Limits {
        accounts: Vec<String>,
    },
    Queue {
        queue: QueueState,
    },
    Config {
        config: ChatConfig,
    },
    Title {
        title: String,
        session_id: Option<String>,
    },
    Request {
        request: InteractionRequest,
    },
    RequestResolved {
        request_id: String,
        outcome: String,
        #[serde(default)]
        denial_reason: Option<String>,
    },
    ExtensionStatus {
        key: String,
        text: Option<String>,
    },
    Context {
        context: Option<ContextUsage>,
    },
    Viewers {
        viewers: u64,
    },
    Usage {
        usage: Option<SessionUsage>,
    },
    Todos {
        todos: Vec<TodoItem>,
    },
    Checkpoints {
        turns: Vec<u64>,
    },
    Chain {
        chain: Vec<Value>,
        paused: Option<String>,
    },
    Plan {
        plan: Value,
    },
    Task {
        task: Value,
    },
    SideChats {
        side_chats: Vec<Value>,
    },
    Disposed {
        reason: String,
    },
    #[serde(untagged)]
    Other(Value),
}

/// The branch and `gh` facts shared by the GitHub routes. Older servers call the local
/// ahead count `ahead`; the native view names both sides of the remote comparison.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct GithubStatus {
    pub available: bool,
    pub reason: Option<String>,
    pub branch: Option<String>,
    pub upstream: Option<String>,
    #[serde(alias = "ahead")]
    pub remote_ahead: u64,
    pub remote_behind: u64,
    pub remote_url: Option<String>,
    /// The refreshed upstream name returned by a push, when one was needed.
    pub remote: Option<String>,
}

/// The raw state is data, not a closed enum: a newer `gh` can report a new failure word.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GithubCheckState {
    #[serde(alias = "PASS", alias = "Pass")]
    Pass,
    #[serde(alias = "FAIL", alias = "Fail")]
    Fail,
    #[serde(alias = "PENDING", alias = "Pending")]
    Pending,
    #[serde(alias = "SKIPPED", alias = "Skipped")]
    Skipped,
    #[serde(untagged)]
    Other(String),
}

/// One check reported by `gh pr checks`. The view model, not the DTO, decides its grouping.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct GithubCheck {
    pub name: String,
    pub state: GithubCheckState,
    pub link: Option<String>,
}

impl Default for GithubCheckState {
    fn default() -> Self { Self::Other("unknown".into()) }
}

/// GitHub's lifecycle values are uppercase on the wire. An unfamiliar value remains readable.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum PullRequestState {
    Open,
    Closed,
    Merged,
    #[serde(untagged)]
    Other(String),
}

impl Default for PullRequestState {
    fn default() -> Self { Self::Other("UNKNOWN".into()) }
}

/// The branch's current PR. The read route omits `number`, so it is recovered from its URL.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PullRequestRef {
    pub number: Option<u64>,
    pub url: String,
    pub title: String,
    pub state: PullRequestState,
    pub is_draft: bool,
}

/// Envelope of `GET /api/workspaces/:id/github/pr`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GithubPrResponse {
    #[serde(default)]
    pub pr: Option<PullRequestRef>,
}

/// Envelope of `GET /api/workspaces/:id/github/checks`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GithubChecks {
    #[serde(default)]
    pub checks: Vec<GithubCheck>,
}

/// Explicit PR creation fields. The client never merges or pushes as part of this request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PrCreateRequest {
    pub title: String,
    pub base: String,
    pub body: String,
}

/// Only the server's confirmed PR URL and submitted fields enter the native model.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrCreateResult {
    pub url: String,
    pub title: String,
    pub base: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn github_shapes_read_real_routes_and_retain_future_scalars() {
        let status: GithubStatus = serde_json::from_value(json!({"available":true,"branch":"feature-audit","upstream":"origin/feature-audit","ahead":3,"remoteBehind":2,"remoteUrl":"https://github.com/example/repo","ignored":{"future":true}})).unwrap();
        assert_eq!(status.remote_ahead, 3);
        assert_eq!(status.remote_behind, 2);
        let response: GithubPrResponse = serde_json::from_value(json!({"pr":{"url":"https://github.com/example/repo/pull/42","title":"Audit","state":"OPEN","isDraft":true,"futureField":1}})).unwrap();
        let pr = response.pr.unwrap();
        assert!(pr.is_draft);
        assert_eq!(pr.state, PullRequestState::Open);
        let checks: GithubChecks = serde_json::from_value(json!({"checks":[{"name":"test","state":"timed_out","link":null}]})).unwrap();
        assert_eq!(checks.checks[0].state, GithubCheckState::Other("timed_out".into()));
        let future: PullRequestRef = serde_json::from_value(json!({"url":"u","title":"t","state":"REVIEW_REQUIRED","isDraft":false})).unwrap();
        assert_eq!(future.state, PullRequestState::Other("REVIEW_REQUIRED".into()));
    }


    #[test]
    fn items_read_their_kind_not_their_field_shape() {
        let item = ChatItem::from_value(
            json!({"kind":"tool","id":"t","name":"read","status":"done","category":"read"}),
        );
        assert!(matches!(item, ChatItem::Tool(_)));
        let other =
            ChatItem::from_value(json!({"kind":"future_widget","id":"future","payload":42}));
        assert_eq!(other.id(), Some("future"));
        assert!(matches!(other, ChatItem::Other(_)));
    }

    #[test]
    fn wire_events_keep_their_camel_case_fields_and_items_serialize_flat() {
        let delta: ChatEvent = serde_json::from_value(json!({"type":"delta","itemId":"a1","field":"text","append":"x"})).unwrap();
        assert!(matches!(delta, ChatEvent::Delta { ref item_id, .. } if item_id == "a1"), "a delta must not fall into Other");
        let resolved: ChatEvent = serde_json::from_value(json!({"type":"request_resolved","requestId":"q","outcome":"approved"})).unwrap();
        assert!(matches!(resolved, ChatEvent::RequestResolved { .. }));
        let item = ChatItem::from_value(json!({"kind":"user","id":"u1","text":"hi","at":1}));
        let back = serde_json::to_value(&item).unwrap();
        assert_eq!(back["id"], "u1", "an item serializes as its own JSON, not wrapped in its variant name");
    }

    #[test]
    fn a_calls_absent_fields_stay_absent_when_written_again() {
        // A client opens a chat by writing the parsed snapshot back as JSON: a null `script` there made every stored call a script.
        let wire = json!({"kind":"tool","id":"t1","name":"shell","args":"{}","status":"done","output":"ok","truncated":false,"category":"command","summary":"ls","paths":[],"facts":{"exitCode":0}});
        let back = serde_json::to_value(ChatItem::from_value(wire)).unwrap();
        assert!(back.as_object().unwrap().values().all(|value| !value.is_null()), "{back}");
        assert!(back["facts"].as_object().unwrap().values().all(|value| !value.is_null()), "{back}");
        assert_eq!(back["facts"]["exitCode"], 0);
    }

    #[test]
    fn unknown_scalars_are_not_dropped() {
        let status: ChatStatus = serde_json::from_value(json!("waiting_for_provider")).unwrap();
        assert_eq!(status, ChatStatus::Other("waiting_for_provider".into()));
        assert!(!status.is_settled());
        let event: ChatEvent =
            serde_json::from_value(json!({"type":"future","value":{"kept":true}})).unwrap();
        assert!(matches!(event, ChatEvent::Other(_)));
    }
}

/// `GET /api/theme`: the active scheme's tokens (`--bg`, `--text`, …) as the server's `buildThemeVars` computed them,
/// already contrast-checked, so a native client never re-derives them from a base16 palette.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerTheme {
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub name: Option<String>,
    /// `"dark"` or `"light"`.
    #[serde(default)]
    pub polarity: Option<String>,
    #[serde(default)]
    pub vars: std::collections::BTreeMap<String, String>,
}
