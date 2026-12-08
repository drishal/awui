//! A blocking HTTP and SSE client for awui's native (thread-based) interfaces.
//! Protocol types are tolerant of newer fields, responses are bounded, and chat
//! streams reconnect on a plain thread without Tokio or a JavaScript client.
mod client;
mod stream;
mod types;

pub use client::{Client, ClientBuilder, ClientError, MAX_BODY_BYTES};
pub use stream::{
    ChatStream, MAX_FRAME_BYTES, SseFrame, StopHandle, StreamEvent, spawn_chat_stream,
    spawn_chat_stream_with_client,
};
pub use types::{
    AgentInfo, AssistantItem, Bootstrap, BootstrapAuth, ChatConfig, ChatEvent, ChatItem,
    ChatSnapshot, ChatStatus, Health, ResumeOptions, ContextCategory, ContextPoint, ContextUsage, DiffLine, DiffStat,
    HarnessCapabilities, HarnessStatus, ImageRef, InteractionAnswer, InteractionRequest, ModelInfo,
    NoticeItem, PermissionMode, QueueState, RequestItem, SessionSummary, SessionUsage,
    ServerTheme, SessionsOverview, Timestamp, TodoItem, ToolDiff, ToolItem, ToolResultFacts, ToolStatus,
    UserItem, Workspace,
};
