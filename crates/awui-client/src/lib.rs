//! Blocking native HTTP and SSE client for terminal and headless interfaces.
//! Protocol and stream policy belongs to `awui-api`; this crate owns ureq and its reader thread.
mod client;
mod stream;

pub use awui_api::{
    AgentInfo, ApiError, AssistantItem, Bootstrap, BootstrapAuth, ChatConfig, ChatEvent, ChatItem, ChatSnapshot, ChatStatus,
    ContextCategory, ContextPoint, ContextUsage, DiffLine, DiffStat, GithubCheck, GithubCheckState, GithubChecks, GithubPrResponse,
    GithubStatus, HarnessCapabilities, HarnessStatus, Health, ImageRef, InteractionAnswer, InteractionRequest, MAX_BODY_BYTES, MAX_FRAME_BYTES,
    ModelInfo, NoticeItem, PermissionMode, PrCreateRequest, PrCreateResult, PullRequestRef, PullRequestState, QueueState, RequestItem,
    ResumeOptions, ServerTheme, SessionSummary, SessionUsage, SessionsOverview, SseFrame, Timestamp, TodoItem, ToolDiff, ToolItem, ToolResultFacts,
    ToolStatus, UserItem, Workspace,
};
pub use client::{Client, ClientBuilder, ClientError, TerminalCreated};
mod terminal;

pub use stream::{ChatStream, StopHandle, StreamEvent, spawn_chat_stream, spawn_chat_stream_with_client};
pub use terminal::{TerminalStream, TerminalStreamStop};
