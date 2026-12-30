//! The closed `awui-link/1` method surface, its envelopes, and the target's local service boundary.
//! Ordinary requests ignore additive fields; opaque snapshots and harness-specific answers stay JSON rather than importing higher crates.
//! `link.redeem` is closed instead: it carries a proof over this TLS channel, never the raw secret or legacy fields.

use std::{collections::BTreeMap, future::Future, pin::Pin};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use thiserror::Error;

/// The frame body cap in bytes, excluding its four-byte length prefix.
pub const MAX_FRAME_BYTES: usize = 1024 * 1024;
pub const MAX_SESSION_ROWS: usize = 500;
pub const MAX_TITLE_CHARS: usize = 200;
pub const MAX_BRIEF_CHARS: usize = 32_000;
pub const MAX_HISTORY_BYTES: usize = 8 * 1024 * 1024;
pub const MAX_PROXY_FRAMES: usize = 2_000;
pub const MAX_PROXY_BYTES: usize = 8 * 1024 * 1024;
pub const UPLOAD_CHUNK_BYTES: usize = 512 * 1024;
pub const MAX_IMAGE_BYTES: usize = 8 * 1024 * 1024;
pub const MAX_IMAGES_PER_MESSAGE: usize = 4;
pub const MAX_CONCURRENT_STREAMS: usize = 64;
pub const MAX_REQUESTS_IN_FLIGHT: usize = 128;
pub const MAX_FS_ENTRIES: usize = 1_000;
pub const MAX_FS_BYTES: usize = UPLOAD_CHUNK_BYTES;
pub const MAX_HANDOFF_BYTES: usize = 256 * 1024 * 1024;
pub const MAX_TERM_INPUT_BYTES: usize = 64 * 1024;
pub const MAX_TERMINALS_PER_COMPUTER: usize = 4;
pub const MAX_PROJECT_REMOTE_URLS: usize = 4;
/// The most bytes a whole chat seed may take on the wire, leaving room for the rest of a session.open inside one 1 MiB frame.
pub const MAX_SEED_BYTES: usize = 640 * 1024;
/// Feature string a target advertises when session.open may carry a whole chat seed.
pub const SEED_FEATURE: &str = "handoff.seed";
/// Feature string a source computer advertises when `handoff.source` reads a continued chat's turns.
pub const SOURCE_FEATURE: &str = "handoff.source";
/// The most bytes one `handoff.source` answer may take, below the 1 MiB frame with its envelope.
pub const MAX_SOURCE_BYTES: usize = 640 * 1024;
pub const MAX_PROJECT_CANDIDATES: usize = 8;

/// Counts characters rather than UTF-8 bytes because the wire bounds are specified in characters.
pub fn chars_bounded(text: &str, maximum: usize) -> bool {
    text.chars().count() <= maximum
}

/// Rejects titles over the 200-character bound before they enter a listing.
pub fn valid_title(title: &str) -> bool {
    chars_bounded(title, MAX_TITLE_CHARS)
}

/// Rejects briefs that are blank or longer than the orchestration contract permits.
pub fn valid_brief(brief: &str) -> bool {
    !brief.trim().is_empty() && chars_bounded(brief, MAX_BRIEF_CHARS)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LinkMethod {
    #[serde(rename = "link.hello")] LinkHello,
    #[serde(rename = "link.redeem")] LinkRedeem,
    #[serde(rename = "link.request")] LinkRequest,
    #[serde(rename = "link.request.reply")] LinkRequestReply,
    #[serde(rename = "link.request.decision")] LinkRequestDecision,
    #[serde(rename = "link.info")] LinkInfo,
    #[serde(rename = "link.revoke")] LinkRevoke,
    #[serde(rename = "ping")] Ping,
    #[serde(rename = "overview.subscribe")] OverviewSubscribe,
    #[serde(rename = "session.list")] SessionList,
    #[serde(rename = "session.history")] SessionHistory,
    #[serde(rename = "session.attach")] SessionAttach,
    #[serde(rename = "session.detach")] SessionDetach,
    #[serde(rename = "catalog.get")] CatalogGet,
    #[serde(rename = "projects.match")] ProjectsMatch,
    #[serde(rename = "task.open")] TaskOpen,
    #[serde(rename = "task.attach")] TaskAttach,
    #[serde(rename = "task.cancel")] TaskCancel,
    #[serde(rename = "task.decision")] TaskDecision,
    #[serde(rename = "task.decision.answer")] TaskDecisionAnswer,
    #[serde(rename = "session.open")] SessionOpen,
    #[serde(rename = "session.command")] SessionCommand,
    #[serde(rename = "session.upload")] SessionUpload,
    #[serde(rename = "fs.stat")] FsStat,
    #[serde(rename = "fs.list")] FsList,
    #[serde(rename = "fs.read")] FsRead,
    #[serde(rename = "fs.write")] FsWrite,
    #[serde(rename = "handoff.continued")] HandoffContinued,
    #[serde(rename = "handoff.export")] HandoffExport,
    #[serde(rename = "handoff.read")] HandoffRead,
    #[serde(rename = "handoff.source")] HandoffSource,
    #[serde(rename = "handoff.begin")] HandoffBegin,
    #[serde(rename = "handoff.chunk")] HandoffChunk,
    #[serde(rename = "handoff.finish")] HandoffFinish,
    #[serde(rename = "handoff.abort")] HandoffAbort,
    #[serde(rename = "term.open")] TermOpen,
    #[serde(rename = "term.detach")] TermDetach,
    #[serde(rename = "term.input")] TermInput,
    #[serde(rename = "term.resize")] TermResize,
    #[serde(rename = "term.close")] TermClose,
    #[serde(rename = "term.attach")] TermAttach,
    #[serde(rename = "term.list")] TermList,
}

impl LinkMethod {
    pub const ALL: [Self; 42] = [
        Self::LinkHello, Self::LinkRedeem, Self::LinkRequest, Self::LinkRequestReply, Self::LinkRequestDecision, Self::LinkInfo, Self::LinkRevoke, Self::Ping,
        Self::OverviewSubscribe, Self::SessionList, Self::SessionHistory, Self::SessionAttach, Self::SessionDetach,
        Self::CatalogGet, Self::ProjectsMatch, Self::TaskOpen, Self::TaskAttach, Self::TaskCancel, Self::TaskDecision,
        Self::TaskDecisionAnswer, Self::SessionOpen, Self::SessionCommand, Self::SessionUpload,
        Self::FsStat, Self::FsList, Self::FsRead, Self::FsWrite, Self::HandoffContinued, Self::HandoffExport, Self::HandoffRead, Self::HandoffSource, Self::HandoffBegin,
        Self::HandoffChunk, Self::HandoffFinish, Self::HandoffAbort, Self::TermOpen, Self::TermDetach, Self::TermInput,
        Self::TermResize, Self::TermClose, Self::TermAttach, Self::TermList,
    ];
}

/// Only the transport envelope uses tagging; method payloads are fully separate types.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "t")]
pub enum Envelope {
    #[serde(rename = "req")]
    Request {
        /// Unique in this direction, allowing simultaneous calls on one connection.
        id: u64,
        m: String,
        #[serde(default)]
        p: Value,
    },
    #[serde(rename = "res")]
    Response {
        id: u64,
        ok: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        r: Option<Value>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        e: Option<LinkError>,
    },
    #[serde(rename = "push")]
    Push {
        /// The attach or subscription cursor that opened this stream.
        s: String,
        seq: u64,
        p: Value,
    },
    #[serde(rename = "cancel")]
    Cancel { id: u64 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    ParseError,
    InvalidRequest,
    InvalidParams,
    MethodNotFound,
    InternalError,
    Forbidden,
    NotLinked,
    IdentityChanged,
    NeedsApproval,
    Busy,
    NotFound,
    Conflict,
    Limit,
    Unsupported,
    NoSecondHop,
    Superseded,
    Timeout,
    Cancelled,
}

impl ErrorCode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ParseError => "parse_error",
            Self::InvalidRequest => "invalid_request",
            Self::InvalidParams => "invalid_params",
            Self::MethodNotFound => "method_not_found",
            Self::InternalError => "internal_error",
            Self::Forbidden => "forbidden",
            Self::NotLinked => "not_linked",
            Self::IdentityChanged => "identity_changed",
            Self::NeedsApproval => "needs_approval",
            Self::Busy => "busy",
            Self::NotFound => "not_found",
            Self::Conflict => "conflict",
            Self::Limit => "limit",
            Self::Unsupported => "unsupported",
            Self::NoSecondHop => "no_second_hop",
            Self::Superseded => "superseded",
            Self::Timeout => "timeout",
            Self::Cancelled => "cancelled",
        }
    }
}

/// The refusal code is fixed; explanatory text never changes its meaning.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Error)]
#[error("{}: {}", code.as_str(), message)]
pub struct LinkError {
    pub code: ErrorCode,
    pub message: String,
}

impl LinkError {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self { code, message: message.into() }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Capability {
    #[serde(rename = "discover")] Discover,
    #[serde(rename = "sessions.read")] SessionsRead,
    #[serde(rename = "sessions.write")] SessionsWrite,
    #[serde(rename = "task.run")] TaskRun,
    #[serde(rename = "fs.read")] FsRead,
    #[serde(rename = "fs.write")] FsWrite,
    #[serde(rename = "term.open")] TermOpen,
}

impl LinkMethod {
    /// Calls without a capability are gated specifically by pairing or revocation state.
    pub fn capability(self) -> Option<Capability> {
        match self {
            Self::LinkHello | Self::LinkRedeem | Self::LinkRequest | Self::LinkRequestReply | Self::LinkRequestDecision | Self::LinkRevoke => None,
            Self::LinkInfo | Self::Ping | Self::OverviewSubscribe | Self::CatalogGet => Some(Capability::Discover),
            Self::SessionList | Self::SessionHistory | Self::SessionAttach | Self::SessionDetach => Some(Capability::SessionsRead),
            Self::SessionOpen | Self::SessionCommand | Self::SessionUpload => Some(Capability::SessionsWrite),
            Self::ProjectsMatch | Self::TaskOpen | Self::TaskAttach | Self::TaskCancel | Self::TaskDecision | Self::TaskDecisionAnswer => Some(Capability::TaskRun),
            Self::FsStat | Self::FsList | Self::FsRead | Self::HandoffContinued | Self::HandoffExport | Self::HandoffRead => Some(Capability::FsRead),
            // Reading a continued chat's turns is a session read on the source computer.
            Self::HandoffSource => Some(Capability::SessionsRead),
            // A bundle writes files and creates a worktree that runs the continued task.
            Self::FsWrite | Self::HandoffBegin | Self::HandoffChunk | Self::HandoffFinish | Self::HandoffAbort => Some(Capability::FsWrite),
            Self::TermOpen | Self::TermDetach | Self::TermInput | Self::TermResize | Self::TermClose | Self::TermAttach | Self::TermList => Some(Capability::TermOpen),
        }
    }
}

pub type LinkHello = EmptyRequest;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkHelloResponse {
    pub name: String,
    pub fp: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LinkRedeem {
    /// Standard base64 encoding of HMAC-SHA256 over the TLS exporter, with both fingerprints as context.
    pub proof: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkRedeemResponse {
    pub name: String,
    pub grants_to_you: LinkGrant,
}

#[derive(Debug,Clone,Default,PartialEq,Eq,Serialize,Deserialize)]
pub struct LinkRequest {
    #[serde(default,skip_serializing_if="Option::is_none")]
    pub name:Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkRequestResponse {
    pub words:[String;4],
}

/// The target reuses the request's mTLS connection for this additive approval call.
/// It changes no code-redemption fields or behavior.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkApprovalsRequest {
    pub id: u64,
    pub words: [String; 4],
    #[serde(default)]
    pub grant: LinkGrant,
    #[serde(default)]
    pub grants_to_you: LinkGrant,
}
pub type LinkApprovalsResponse = EmptyResponse;

pub type LinkApprovalsDecision = EmptyResponse;

pub type LinkRevoke = EmptyRequest;

/// A grant is a level, never an open-ended capability bitmask sent by a caller.
/// The order is the order of access: each level includes the ones before it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    #[default]
    NotAllowed,
    SeeSessions,
    RunAgents,
    FullControl,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct LinkGrant {
    pub level: Level,
    pub folders: Vec<String>,
    pub harnesses: Vec<String>,
    pub ceiling: Option<PermissionCeiling>,
    pub max_tasks: Option<usize>,
    pub ask_first: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PermissionCeiling {
    ReadOnly,
    AutoEdit,
    FullAccess,
}

/// Feature negotiation is a string list so a later minor release can advertise additive work.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LinkInfo {
    pub proto: u32,
    pub features: Vec<String>,
    pub version: String,
    pub name: String,
    pub capabilities: Vec<Capability>,
    pub folders: Vec<WorkspaceInfo>,
    pub harnesses: Vec<HarnessInfo>,
    pub roles: Vec<RoleInfo>,
    pub running: u64,
    pub asking: u64,
}

impl LinkInfo {
    pub const PROTOCOL_VERSION: u32 = 1;

    pub fn new(features: Vec<String>, version: impl Into<String>) -> Self {
        Self {
            proto: Self::PROTOCOL_VERSION,
            features,
            version: version.into(),
            name: String::new(),
            capabilities: Vec::new(),
            folders: Vec::new(),
            harnesses: Vec::new(),
            roles: Vec::new(),
            running: 0,
            asking: 0,
        }
    }

    pub fn has_supported_protocol(&self) -> bool {
        self.proto == Self::PROTOCOL_VERSION
    }
}

pub type PingRequest = EmptyRequest;

pub type PingResponse = EmptyResponse;

pub type LinkRevokeResponse = EmptyResponse;

pub type OverviewSubscribe = EmptyRequest;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OverviewSubscribeResponse {
    pub cursor: u64,
    pub reset: bool,
    pub replayed: Vec<OverviewEvent>,
    /// What the target allows the subscriber now. The code that linked them said it once, and the owner may have
    /// changed it since, also while the two were apart. A target from before this field leaves it out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grant: Option<LinkGrant>,
}

/// The one push of an overview stream that is not about a session: the target's owner changed what the subscriber
/// may do there, and the rows after it follow the new grant. A subscriber from before it reads an event about no
/// session it knows, which only makes it list the sessions again.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum OverviewNotice {
    GrantChanged { grant: LinkGrant },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OverviewEvent {
    #[serde(rename = "type")]
    pub kind: String,
    pub id: Option<String>,
    #[serde(flatten)]
    pub summary: SessionSummaryDelta,
}

/// The target answers the same metadata fields its ordinary overview stream publishes.
/// `kind` retains the extensible event discriminator while all rows use the same typed projection.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionSummaryDelta {
    pub native_id: Option<String>,
    pub harness_id: Option<String>,
    pub workspace_id: Option<String>,
    pub title: Option<String>,
    pub updated_at: Option<String>,
    pub message_count: Option<u64>,
    pub live_chat_id: Option<String>,
    pub status: Option<String>,
    pub asking: Option<bool>,
    pub inbox: Option<bool>,
    pub disposed: Option<bool>,
    pub agent_status: Option<Value>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EmptyRequest {}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EmptyResponse {}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionListRequest {
    #[serde(default)]
    pub limit: Option<usize>,
}

impl SessionListRequest {
    /// Applies the listing cap to an absent or excessive request; zero has no meaningful page.
    /// Assumes a positive bound; validate the request first or use the normal 500-row page.
    pub fn effective_limit(&self) -> usize {
        self.limit.unwrap_or(MAX_SESSION_ROWS).min(MAX_SESSION_ROWS)
    }

    /// Rejects a zero page before the target uses its clamped limit.
    pub fn validate(&self) -> Result<(), LinkError> {
        if self.limit == Some(0) {
            return Err(LinkError::new(ErrorCode::InvalidParams, "session.list limit must be positive"));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionListResponse {
    pub sessions: Vec<SessionSummary>,
    pub workspaces: Vec<WorkspaceInfo>,
    pub errors: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionSummary {
    pub id: String,
    pub harness_id: String,
    pub title: String,
    pub updated_at: Option<String>,
    pub workspace_id: String,
    pub message_count: Option<u64>,
    pub live_chat_id: Option<String>,
    pub status: Option<String>,
    pub asking: Option<bool>,
    pub origin: Option<String>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

impl SessionSummary {
    /// A target should call this before sorting and answering its newest rows.
    pub fn title_within_bound(&self) -> bool {
        valid_title(&self.title)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionHistoryRequest {
    pub session_id: String,
    pub tail: bool,
    pub head_chars: Option<usize>,
    pub tail_chars: Option<usize>,
}

/// Chat items remain the server's genuine normalized JSON, not a second link-owned transcript model.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionHistoryResponse {
    pub session_id: String,
    pub snapshot: ChatSnapshot,
    pub history: ChatHistory,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatHistory {
    pub items: Vec<Value>,
    pub truncated: bool,
    pub reset: bool,
    pub seq: u64,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatSnapshot {
    pub chat_id: String,
    pub session_id: Option<String>,
    pub harness_id: String,
    pub status: String,
    pub capabilities: BTreeMap<String, bool>,
    pub items: Vec<Value>,
    pub title: String,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionAttachRequest {
    pub session_id: String,
    /// Null requests a fresh snapshot; otherwise this is the last successfully applied seq.
    pub after_seq: Option<u64>,
    /// Opaque, bounded name used for this attachment's pushes.
    #[serde(default, skip_serializing_if="Option::is_none")]
    pub stream: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionAttachResponse {
    pub remote_chat_id: String,
    pub snapshot: ChatSnapshot,
    pub seq: u64,
    pub reset: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionDetachRequest {
    pub remote_chat_id: String,
}

pub type CatalogGetRequest = EmptyRequest;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogGetResponse {
    pub harnesses: Vec<HarnessInfo>,
    pub roles: Vec<RoleInfo>,
    pub folders: Vec<WorkspaceInfo>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceInfo {
    pub id: String,
    pub path: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HarnessInfo {
    pub id: String,
    pub display_name: String,
    pub available: bool,
    pub supports_read_only_open: bool,
    pub permission_modes: Vec<String>,
    pub models: Vec<ModelInfo>,
    pub thinking_levels: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelInfo {
    pub key: String,
    pub provider: String,
    pub name: String,
    pub levels: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoleInfo {
    pub id: String,
    pub label: String,
    pub description: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectsMatchRequest {
    pub remote_urls: Vec<String>,
    pub basename: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectsMatchResponse {
    pub projects: Vec<WorkspaceInfo>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskOpenRequest {
    #[serde(flatten)]
    pub routing: TaskRouting,
    pub launch: TaskLaunch,
    pub brief: Option<String>,
    pub client_request_id: String,
    /// Remaining local fan-out depth; this is not permission for another cross-computer hop.
    pub remaining_depth: u32,
    pub parent_title: Option<String>,
}

impl TaskOpenRequest {
    pub fn brief_within_bound(&self) -> bool {
        self.brief.as_deref().is_none_or(valid_brief)
    }
}

/// The target resolves ids and scope with its own registries; a caller cannot identify a harness instance by local object.
/// A routing helper shared with the delegate tool's argument projection.
/// `computer` replaces the retired selector without accepting the old spelling everywhere.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskRouting {
    #[serde(default, alias = "peer")]
    pub computer: Option<String>,
    #[serde(default, alias = "peer_cwd")]
    pub folder: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskLaunch {
    pub harness_id: String,
    pub workspace_path: String,
    pub model: Option<String>,
    pub thinking_level: Option<String>,
    pub role: Option<String>,
    /// The caller named the role and nothing else, so the target's saved role decides harness, model, access and isolation.
    /// Without it `role` beside the (always present) harness is a label; an older target ignores this.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub role_decides: bool,
    pub isolation: TaskIsolation,
    /// With `role_decides`: the caller may only start read-only work, so a role that writes is refused.
    pub read_only: bool,
    pub write_scope: Option<Vec<String>>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskIsolation {
    #[default]
    None,
    Worktree,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskOpenResponse {
    pub remote_task_id: String,
    pub chat_id: String,
    pub session_id: Option<String>,
    pub isolated: Option<WorktreeIsolation>,
    pub config: Value,
    pub attach: SessionAttachResponse,
    pub deduplicated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorktreeIsolation {
    pub worktree_id: String,
    pub branch: String,
    pub fork: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskAttachRequest {
    pub remote_task_id: String,
    pub after_seq: Option<u64>,
    #[serde(default, skip_serializing_if="Option::is_none")]
    pub stream: Option<String>,
}

pub type TaskAttachResponse = SessionAttachResponse;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskCancelRequest {
    pub remote_task_id: String,
}

pub type TaskCancelResponse = EmptyResponse;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskDecisionRequest {
    pub remote_task_id: String,
    pub decision: Decision,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Decision {
    pub decision_id: String,
    pub question: String,
    pub message: Option<String>,
    pub kind: DecisionKind,
    pub options: Vec<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DecisionKind {
    #[default]
    Confirm,
    Select,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskDecisionResponse {
    pub decision_id: String,
    pub answer: InteractionAnswer,
    pub outcome: Option<String>,
    pub denial_reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskDecisionAnswerRequest {
    pub remote_task_id: String,
    pub decision_id: String,
    pub answer: InteractionAnswer,
    pub outcome: Option<String>,
    pub denial_reason: Option<String>,
}

pub type TaskDecisionAnswerResponse = EmptyResponse;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum InteractionAnswer {
    Select { value: String },
    Confirm { confirmed: bool },
    Input { value: String },
    Editor { value: String },
    Form { data: BTreeMap<String, Value> },
    Cancel,
}

/// One step of a turn as Continue on carries it: what the agent said, a note that steered it, or a tool call's record.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum SeedStep {
    Text { text: String, #[serde(default, skip_serializing_if = "String::is_empty")] thinking: String },
    Steer { text: String },
    Tool { name: String, summary: String, #[serde(default, skip_serializing_if = "String::is_empty")] output: String, #[serde(default, skip_serializing_if = "String::is_empty")] diff: String, #[serde(default, skip_serializing_if = "Option::is_none")] status: Option<String> },
}

/// One prompt turn of a whole chat seed: the prompt, its attached pictures, and the steps it ran.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SeedTurn {
    pub prompt: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<Value>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub steps: Vec<SeedStep>,
}

/// A whole chat offered by Continue on: the target seeds it natively where its harness stores turns, else sends the numbered record.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WholeSeed {
    /// The source harness's display name and project name, for the record's opening frame.
    #[serde(default)]
    pub from: String,
    #[serde(default)]
    pub project: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub todos: Vec<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    #[serde(default)]
    pub count: usize,
    #[serde(default)]
    pub turns: Vec<SeedTurn>,
}

impl WholeSeed {
    pub fn is_empty(&self) -> bool { self.turns.is_empty() }
    /// The seed's encoded JSON size, which the frame bound is measured in.
    pub fn encoded_bytes(&self) -> usize { serde_json::to_vec(self).map_or(usize::MAX, |bytes| bytes.len()) }
    /// Re-checks the wire seed's shape and size on arrival, before a target creates any chat or session file.
    pub fn validate(&self) -> Result<(), LinkError> {
        if self.count != self.turns.len() { return Err(LinkError::new(ErrorCode::InvalidParams, "seed.count must equal its number of turns")); }
        if !chars_bounded(&self.from, MAX_TITLE_CHARS) || !chars_bounded(&self.project, MAX_TITLE_CHARS) { return Err(LinkError::new(ErrorCode::InvalidParams, "seed.from and seed.project must be short names")); }
        if self.title.as_deref().is_some_and(|title| !valid_title(title)) { return Err(LinkError::new(ErrorCode::InvalidParams, "seed.title is too long")); }
        if self.encoded_bytes() > MAX_SEED_BYTES { return Err(LinkError::new(ErrorCode::Limit, "The seed exceeds its link size bound")); }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionOpenRequest {
    pub harness_id: String,
    /// The target's catalogue identifies the project; folder grants alone do not make a workspace id.
    pub workspace_id: String,
    pub workspace_path: String,
    pub prompt: Option<String>,
    pub model: Option<String>,
    pub thinking_level: Option<String>,
    pub permission_mode: Option<String>,
    pub read_only: bool,
    pub client_request_id: Option<String>,
    /// The already-verified detached worktree made by handoff.finish, when this is Continue on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub continued_upload_id: Option<String>,
    /// The target's continuation id, recorded for a later ref-only Bring changes back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub continuation_id: Option<String>,
    /// The whole chat when this is Continue on and the target advertises SEED_FEATURE.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seed: Option<WholeSeed>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionOpenResponse {
    pub chat_id: String,
    pub session_id: Option<String>,
    pub isolated: Option<WorktreeIsolation>,
    pub attach: SessionAttachResponse,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionCommandRequest {
    pub remote_chat_id: String,
    pub command: SessionCommand,
    pub idempotency_key: String,
}

/// Only commands meaningful to another viewer cross a link; local filesystem and session operations are deliberately absent.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum SessionCommand {
    Send {
        text: String,
        /// Image ids already returned by `session.upload`; the target resolves them in its own image store.
        images: Vec<String>,
        mode: SendMode,
    },
    Stop,
    Answer {
        request_id: String,
        answer: InteractionAnswer,
        denial_reason: Option<String>,
    },
    Configure {
        model: Option<String>,
        thinking_level: Option<String>,
        permission_mode: Option<String>,
        agent: Option<String>,
    },
    Rename {
        name: String,
    },
    Steer {
        text: String,
    },
    FollowUp {
        text: String,
    },
    QueueEdit {
        steering: Vec<String>,
        follow_up: Vec<String>,
    },
}

/// Refusals use `Envelope::Response.e`; `r` holds the successful result for this command's variant.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Accepted {
    pub accepted: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SendAccepted {
    pub accepted: bool,
    pub mode: SendMode,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SendMode {
    Normal,
    Steer,
    FollowUp,
    StopAndSend,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AnswerAccepted {
    /// The target's own answer projection, not a synthesized boolean acceptance.
    pub outcome: Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RenameAccepted {
    pub title: String,
}

/// The target's own accepted result for the command variant, never a synthesized success.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "of", rename_all = "camelCase")]
pub enum SessionCommandResponse {
    Send(SendAccepted),
    Stop(Accepted),
    Answer(AnswerAccepted),
    Configure(Value),
    Rename(RenameAccepted),
    Steer(Accepted),
    FollowUp(Accepted),
    QueueEdit(Accepted),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionUploadRequest {
    pub remote_chat_id: String,
    pub name: String,
    /// The target still admits raster MIME types only.
    pub mime: String,
    /// One standard-base64 slice, decoded to no more than `UPLOAD_CHUNK_BYTES`.
    pub bytes: String,
    /// Identifies this image across calls, allowing its ordered chunks to share one server-side image id.
    pub upload_id: String,
    pub index: u32,
    pub total_bytes: u64,
    pub last_chunk: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionUploadResponse {
    pub id: String,
    pub mime_type: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FsPathRequest {
    pub path: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FsEntryType {
    File,
    Dir,
    Symlink,
    Other,
}

pub type FsStatRequest = FsPathRequest;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FsStatResponse {
    #[serde(rename = "type")]
    pub kind: FsEntryType,
    pub size: u64,
    pub mtime_ms: i64,
    pub mode: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FsListRequest {
    pub path: String,
    pub limit: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FsListResponse {
    pub entries: Vec<FsListEntry>,
    pub truncated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FsListEntry {
    pub name: String,
    #[serde(rename = "type")]
    pub kind: FsEntryType,
    pub size: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "FsReadRequestWire")]
pub struct FsReadRequest {
    pub path: String,
    pub offset: Option<u64>,
    pub length: Option<usize>,
}

#[derive(Debug, Deserialize)]
struct FsReadRequestWire {
    path: String,
    offset: Option<u64>,
    length: Option<usize>,
}

impl TryFrom<FsReadRequestWire> for FsReadRequest {
    type Error = LinkError;

    fn try_from(request: FsReadRequestWire) -> Result<Self, Self::Error> {
        let request = Self { path: request.path, offset: request.offset, length: request.length };
        request.validate()?;
        Ok(request)
    }
}

impl FsReadRequest {
    pub fn validate(&self) -> Result<(), LinkError> {
        if self.length == Some(0) {
            return Err(LinkError::new(ErrorCode::InvalidParams, "fs.read length must be positive"));
        }
        if self.length.is_some_and(|length| length > MAX_FS_BYTES) {
            return Err(LinkError::new(ErrorCode::Limit, format!("fs.read is bounded to {MAX_FS_BYTES} bytes per call")));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FsReadResponse {
    /// Standard base64 with bounded decoded size, never a host-side file reference.
    pub data: String,
    pub size: u64,
    pub eof: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FsWriteMode {
    Create,
    Overwrite,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FsWriteRequest {
    pub path: String,
    /// The receiver caps the decoded body at 512 KiB, below the 1 MiB frame body including base64 expansion.
    pub data: String,
    pub mode: FsWriteMode,
    pub expect_mtime_ms: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FsWriteResponse {
    pub size: u64,
    pub mtime_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HandoffBeginRequest {
    pub repo_cwd: String,
    pub size: u64,
    pub sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HandoffBeginResponse {
    pub upload_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HandoffChunkRequest {
    pub upload_id: String,
    pub index: u64,
    pub data: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HandoffFinishRequest {
    pub upload_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HandoffFinishResponse {
    pub worktree: String,
    /// The server's generated upload receipt; continues cannot substitute a caller-chosen worktree.
    #[serde(default)]
    pub upload_id: String,
    /// The handoff id beneath this server's `.awui/worktrees/continue-<id>` location.
    #[serde(default)]
    pub continuation_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContinuationRequest { pub session_id: String }
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContinuationResponse { pub worktree: String }

pub type HandoffAbortRequest = HandoffFinishRequest;
pub type HandoffAbortResponse = EmptyResponse;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HandoffExportRequest {
    pub worktree: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HandoffExportResponse {
    pub export_id: String,
    pub size: u64,
    pub sha256: String,
    pub head: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HandoffReadRequest {
    pub export_id: String,
    pub index: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HandoffReadResponse {
    pub data: String,
    pub eof: bool,
}

/// `handoff.source` reads a continued chat's turns from the computer that created the continuation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HandoffSourceRequest {
    pub continuation_id: String,
    /// One turn in full, numbered as `handoff_read` numbers them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn: Option<u64>,
    /// The number of newest items to skip, the same offset local `handoff_read` calls `before`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page: Option<u64>,
    /// The most items to return, bounded as local `handoff_read` bounds `limit`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u64>,
}

/// The same answer `handoff_read` gives locally: its heading and page as text, the bounded items, and truncation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HandoffSourceResponse {
    pub text: String,
    pub items: Vec<Value>,
    pub truncated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TermOpenRequest {
    pub cwd: String,
    pub cols: u16,
    pub rows: u16,
    /// A retry gets the same target-side terminal; it never spawns a second PTY.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client_request_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TermOpenResponse {
    pub term_id: String,
    pub created_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TermIdRequest {
    pub term_id: String,
    /// A caller-owned lease identifies which attachment is closing or detaching.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub viewer_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TermInputRequest {
    pub term_id: String,
    /// Standard base64. Decoded bytes are bounded and may contain any terminal input.
    pub data: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub viewer_id: Option<String>,
}

pub type TermCloseRequest = TermIdRequest;
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TermDetachRequest { pub term_id: String, pub viewer_id: String }

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TermResizeRequest {
    pub term_id: String,
    pub cols: u16,
    pub rows: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub viewer_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TermAttachRequest {
    pub term_id: String,
    pub after_seq: u64,
    /// Repeated with the same id, attach replaces that viewer, not its shell or peer output.
    pub viewer_id: String,
    /// When present, the target spawns a bounded replay-and-follow lease. It ends when this request future is dropped.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stream: Option<String>,
    /// Optional long poll for the client without RPC changes: return live output once in this request's bounded lease.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wait: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TermAttachResponse {
    pub replayed: u64,
    pub gap: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub output: Vec<TermOutputFrame>,
}
impl TermAttachResponse {
    /// Measure the exact response envelope instead of wasting valid payload on a hypothetical long ID.
    pub fn fits_response(&self, request_id: u64) -> bool {
        serde_json::to_value(self).is_ok_and(|value| {
            let envelope = Envelope::Response { id: request_id, ok: true, r: Some(value), e: None };
            serde_json::to_vec(&envelope).is_ok_and(|body| body.len() <= MAX_FRAME_BYTES)
        })
    }
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TermOutputKind { #[default] Output, Exit }
impl TermOutputKind { fn is_output(&self) -> bool { *self == Self::Output } }

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TermOutputFrame {
    pub seq: u64,
    pub data: String,
    pub code: Option<i32>,
    /// An exit without a known code still has an explicit kind; old output JSON is unchanged.
    #[serde(default, skip_serializing_if = "TermOutputKind::is_output")]
    pub kind: TermOutputKind,
}
impl TermOutputFrame {
    pub fn output(seq: u64, data: String) -> Self { Self { seq, data, code: None, kind: TermOutputKind::Output } }
    pub fn exit(seq: u64, code: Option<i32>) -> Self { Self { seq, data: String::new(), code, kind: TermOutputKind::Exit } }
    pub fn is_exit(&self) -> bool { self.kind == TermOutputKind::Exit || self.code.is_some() }
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TermInfo {
    pub term_id: String,
    pub cwd: String,
    pub cols: u16,
    pub rows: u16,
    pub created_at: i64,
    pub exited: bool,
    pub last_seq: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TermListResponse {
    pub terminals: Vec<TermInfo>,
}

/// An owned boxed future keeps the host object-safe without a macro dependency.
pub type HostFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, LinkError>> + Send + 'a>>;

/// The server-facing half of every v1 request. The transport attaches its caller's grants; this trait does no authorization.
/// A streamed method returns its initial snapshot and true replay position; transport owns subsequent push frames.
pub trait LocalHost: Send + Sync {
    fn link_hello(&self, request: LinkHello) -> HostFuture<'_, LinkHelloResponse>;
    fn link_redeem(&self, request: LinkRedeem) -> HostFuture<'_, LinkRedeemResponse>;
    fn link_request(&self, request: LinkRequest) -> HostFuture<'_, LinkRequestResponse>;
    fn link_info(&self) -> HostFuture<'_, LinkInfo>;
    fn link_revoke(&self, request: LinkRevoke) -> HostFuture<'_, EmptyResponse>;
    fn ping(&self) -> HostFuture<'_, PingResponse>;
    fn overview_subscribe(&self, request: OverviewSubscribe) -> HostFuture<'_, OverviewSubscribeResponse>;
    fn session_list(&self, request: SessionListRequest) -> HostFuture<'_, SessionListResponse>;
    fn session_history(&self, request: SessionHistoryRequest) -> HostFuture<'_, SessionHistoryResponse>;
    fn session_attach(&self, request: SessionAttachRequest) -> HostFuture<'_, SessionAttachResponse>;
    fn session_detach(&self, request: SessionDetachRequest) -> HostFuture<'_, EmptyResponse>;
    fn catalog_get(&self) -> HostFuture<'_, CatalogGetResponse>;
    fn projects_match(&self, request: ProjectsMatchRequest) -> HostFuture<'_, ProjectsMatchResponse>;
    fn task_open(&self, request: TaskOpenRequest) -> HostFuture<'_, TaskOpenResponse>;
    fn task_attach(&self, request: TaskAttachRequest) -> HostFuture<'_, TaskAttachResponse>;
    fn task_cancel(&self, request: TaskCancelRequest) -> HostFuture<'_, EmptyResponse>;
    fn task_decision(&self, request: TaskDecisionRequest) -> HostFuture<'_, TaskDecisionResponse>;
    fn task_decision_answer(&self, request: TaskDecisionAnswerRequest) -> HostFuture<'_, EmptyResponse>;
    fn session_open(&self, request: SessionOpenRequest) -> HostFuture<'_, SessionOpenResponse>;
    fn session_command(&self, request: SessionCommandRequest) -> HostFuture<'_, SessionCommandResponse>;
    fn session_upload(&self, request: SessionUploadRequest) -> HostFuture<'_, SessionUploadResponse>;
    fn fs_stat(&self, request: FsStatRequest) -> HostFuture<'_, FsStatResponse>;
    fn fs_list(&self, request: FsListRequest) -> HostFuture<'_, FsListResponse>;
    fn fs_read(&self, request: FsReadRequest) -> HostFuture<'_, FsReadResponse>;
    fn fs_write(&self, request: FsWriteRequest) -> HostFuture<'_, FsWriteResponse>;
    fn continuation(&self, request: ContinuationRequest) -> HostFuture<'_, ContinuationResponse>;
    fn handoff_export(&self, request: HandoffExportRequest) -> HostFuture<'_, HandoffExportResponse>;
    fn handoff_read(&self, request: HandoffReadRequest) -> HostFuture<'_, HandoffReadResponse>;
    fn handoff_source(&self, request: HandoffSourceRequest) -> HostFuture<'_, HandoffSourceResponse>;
    fn handoff_begin(&self, request: HandoffBeginRequest) -> HostFuture<'_, HandoffBeginResponse>;
    fn handoff_chunk(&self, request: HandoffChunkRequest) -> HostFuture<'_, EmptyResponse>;
    fn handoff_finish(&self, request: HandoffFinishRequest) -> HostFuture<'_, HandoffFinishResponse>;
    fn handoff_abort(&self, request: HandoffAbortRequest) -> HostFuture<'_, EmptyResponse>;
    fn term_detach(&self, request: TermDetachRequest) -> HostFuture<'_, EmptyResponse>;
    fn term_open(&self, request: TermOpenRequest) -> HostFuture<'_, TermOpenResponse>;
    fn term_input(&self, request: TermInputRequest) -> HostFuture<'_, EmptyResponse>;
    fn term_resize(&self, request: TermResizeRequest) -> HostFuture<'_, EmptyResponse>;
    fn term_close(&self, request: TermCloseRequest) -> HostFuture<'_, EmptyResponse>;
    fn term_attach(&self, request: TermAttachRequest) -> HostFuture<'_, TermAttachResponse>;
    /// Actual RPC request id used by the concrete computer's pager. Non-terminal hosts need no paging changes.
    fn term_attach_with_id(&self, request: TermAttachRequest, _request_id: u64) -> HostFuture<'_, TermAttachResponse> {
        self.term_attach(request)
    }
    fn term_list(&self) -> HostFuture<'_, TermListResponse>;
}
