//! The normalized events and status every adapter states (`harness/types.ts`).
use serde::Serialize;

/// One picture a prompt or a result carried, already in the image store.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ImageRef {
    pub id: String,
    #[serde(rename = "mimeType")]
    pub mime_type: String,
}

/// What a harness offers, declared honestly so clients hide what is absent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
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
    #[serde(rename = "supportsHandoff")]
    pub supports_handoff: bool,
    #[serde(rename = "supportsRewind")]
    pub supports_rewind: bool,
    #[serde(rename = "supportsHtmlRender")]
    pub supports_html_render: bool,
    #[serde(rename = "supportsQueueEdit")]
    pub supports_queue_edit: bool,
    #[serde(rename = "supportsPermissionMode")]
    pub supports_permission_mode: bool,
    #[serde(rename = "supportsResumeCommand")]
    pub supports_resume_command: bool,
    #[serde(rename = "jobsSurviveRestart")]
    pub jobs_survive_restart: bool,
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
            supports_handoff: true,
            supports_rewind: true,
            supports_html_render: false,
            supports_queue_edit: true,
            supports_permission_mode: false,
            supports_resume_command: false,
            jobs_survive_restart: false,
        }
    }
}

/// One harness's row in the sidebar and the Settings dialog.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct HarnessStatus {
    pub id: String,
    #[serde(rename = "displayName")]
    pub display_name: String,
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
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct StepUsage {
    pub input: u64,
    pub output: u64,
    #[serde(rename = "cacheRead")]
    pub cache_read: u64,
    #[serde(rename = "cacheWrite")]
    pub cache_write: u64,
}

/// One session the harness's own store lists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeSession {
    pub native_id: String,
    pub title: String,
    pub updated_at: Option<i64>,
    pub message_count: Option<u32>,
}

/// Everything an adapter tells the server about a chat.
#[derive(Debug, Clone, PartialEq)]
pub enum HarnessEvent {
    UserMessage {
        text: String,
        image_count: Option<u32>,
        source: Option<&'static str>,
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
    ToolStart {
        tool_call_id: String,
        name: String,
        args: serde_json::Value,
    },
    ToolUpdate {
        tool_call_id: String,
        output: String,
    },
    ToolEnd {
        tool_call_id: String,
        output: String,
        is_error: bool,
    },
    Notice {
        level: NoticeLevel,
        text: String,
    },
    Title {
        title: String,
    },
    Session {
        native_id: String,
    },
    Busy,
    Settled,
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
    #[serde(rename = "createdAt")]
    pub created_at: i64,
}
