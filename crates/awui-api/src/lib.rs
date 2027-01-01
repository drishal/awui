//! Sans-IO client protocol for awui's native and browser transports.
//! Transports supply I/O, time and randomness; this crate supplies requests, bounded decoding,
//! SSE frames and the same replay/reconnect decisions without threads or clocks.
#![forbid(unsafe_code)]

pub mod endpoints;
pub mod project_icon;
pub mod worktree;
pub mod memory;
pub mod invite;
pub mod computers;
pub mod mcp_inventory;
pub mod state;
pub use endpoints::RemoteTerminalTarget;
mod delegation;
mod http;
mod pr;
mod sse;
mod start;
mod settings;
mod theme_list;
mod stack;
mod stream;
mod types;
mod work;
mod voice;
pub use voice::*;

pub use memory::*;
pub use computers::*;
pub use pr::*;
pub use start::{BrowseResult, DefaultModel, DirEntry, ModelCatalog};
pub use stack::*;
pub use work::*;

pub use delegation::*;
pub use settings::*;
pub use theme_list::*;
pub use http::{ApiError, IDEMPOTENCY_HEADER, MAX_BODY_BYTES, Method, RawReq, Req, Response, ResponseBounds, decode, json_body, path_segment, read_bounded, server_error, validate_header};
pub use sse::{FrameParser, MAX_FRAME_BYTES, ParseOutcome, SseFrame};
pub use stream::{HEARTBEAT_DEAD_MS, Reconnect, StreamEvent, StreamRequest};
pub use types::{
    AgentInfo, AssistantItem, Bootstrap, BootstrapAuth, BootstrapPairing, ChatConfig, ChatEvent, ChatItem, ChatSearch, ChatSearchHit, ChatSearchResult, ChatSnapshot, ChatStatus,
    ContextCategory, ContextPoint, ContextUsage, DiffLine, DiffStat, FileList, FileUpload, FileView, GithubCheck, GithubCheckState, GithubChecks, GithubPrResponse,
    GithubStatus, HarnessCapabilities, HarnessStatus, SetupAgent, SetupInfo, Health, ImageRef, InteractionAnswer, InteractionRequest, ModelInfo, ModelScore, ModelScoresResponse, NoticeItem,
    PermissionMode, PrCreateRequest, PrCreateResult, ProjectSearch, ProjectSearchMatch, PullRequestRef, PullRequestState, QueueState, RequestItem, ResumeCommand, ResumeOptions, ServerTheme,
    SessionMarkChange, SessionMarkState, SessionPreview, SessionSummary, SessionUsage, SessionsOverview, Timestamp, TodoItem, ToolDiff, ToolItem, ToolResultFacts, ToolStatus, UserItem, Workspace,
};
