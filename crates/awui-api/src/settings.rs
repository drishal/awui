//! Server-scoped Settings wire types, shared by reads and successful writes.
//!
//! These DTOs never hold a password or provider key: only the server's write-only flags.
//! Every map has an `extra` bag so a newer server's fields survive a read/inspection cycle.
//! Closed enums retain unfamiliar words instead of making an older native client reject the
//! whole Settings document.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

fn voice_language_default() -> String { "auto".into() }

macro_rules! open_string_enum {
    ($name:ident, $rename:literal, { $($variant:ident => $word:literal),+ $(,)? }) => {
        #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
        #[serde(rename_all = $rename)]
        pub enum $name {
            $(
                #[serde(rename = $word)]
                $variant,
            )+
            #[serde(untagged)]
            Other(String),
        }

        impl $name {
            /// The exact protocol word, including a value this client does not know yet.
            pub fn as_str(&self) -> &str {
                match self {
                    $(Self::$variant => $word,)+
                    Self::Other(value) => value,
                }
            }
        }
    };
}

open_string_enum!(ListenHost, "lowercase", { Loopback => "127.0.0.1", Everywhere => "0.0.0.0" });
open_string_enum!(ThemeChoice, "lowercase", { System => "system", Light => "light", Dark => "dark", Base16 => "base16", Custom => "custom" });
open_string_enum!(ChatWidth, "lowercase", { Comfortable => "comfortable", Wide => "wide", Full => "full" });
open_string_enum!(Density, "lowercase", { Comfortable => "comfortable", Compact => "compact" });
open_string_enum!(SidebarStyle, "lowercase", { Separated => "separated", Compact => "compact" });
open_string_enum!(ToolStyle, "lowercase", { Cards => "cards", Lines => "lines", Zen => "zen" });
open_string_enum!(StatusPlace, "lowercase", { Auto => "auto", Panel => "panel", Composer => "composer" });
open_string_enum!(FollowupMode, "lowercase", { Steer => "steer", Queue => "queue" });
open_string_enum!(UiFont, "lowercase", { Bundled => "bundled", System => "system" });
open_string_enum!(NormalizerBackend, "kebab-case", {
    Chat => "chat",
    Agent => "agent",
    OpenaiApi => "openai-api",
    LocalClefFlash => "local-clef-flash",
    CommandCodeJev => "command-code-jev",
    Jev => "jev",
    WorkersAiClefFlash => "workers-ai-clef-flash",
});
open_string_enum!(RestartSetting, "camelCase", {
    Port => "port",
    Host => "host",
    Username => "username",
    Password => "password",
    WorkspaceRoots => "workspaceRoots",
    AllowedHosts => "allowedHosts",
    AllowedTailscaleUsers => "allowedTailscaleUsers",
    AcpAgents => "acpAgents",
    HarnessLaunch => "harnessLaunch",
    HarnessInstances => "harnessInstances",
    // Reserved protocol words. TS applies role and limit edits while the server runs.
    Orchestration => "orchestration",
    OrchestrationRoles => "orchestrationRoles",
});

/// One delegation role under `orchestration.roles`. Optional fields absent in config.yml stay absent;
/// native clients can seed a role editor without inventing execution defaults.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct DelegationRoleSettings {
    pub id: String,
    pub route: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prompt: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub access: Option<RoleAccess>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub isolation: Option<RoleIsolation>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub harness: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thinking_level: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fallback_harness: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_per_task: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_concurrent: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_per_session: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_depth: Option<u32>,
}

pub type DelegationRolePatch = DelegationRoleSettings;

open_string_enum!(FallbackHow, "lowercase", { Copy => "copy", Summary => "summary" });
open_string_enum!(FallbackOnLimit, "lowercase", { Handoff => "handoff", Wait => "wait", Ask => "ask" });

/// One configured destination in the server's usage-limit fallback chain.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct FallbackEntry {
    pub harness: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thinking: Option<String>,
}

/// The web FallbackSettings values and `fallbacksSchema`'s server defaults.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", default)]
pub struct FallbackSettings {
    pub chain: Vec<FallbackEntry>,
    pub how: FallbackHow,
    pub on_limit: FallbackOnLimit,
    pub max_hops: u32,
}

impl FallbackSettings { fn is_default(&self) -> bool { self == &Self::default() } }

impl Default for FallbackSettings {
    fn default() -> Self { Self { chain: Vec::new(), how: FallbackHow::Summary, on_limit: FallbackOnLimit::Ask, max_hops: 2 } }
}

pub const MAX_FALLBACK_ENTRIES: usize = 32;
pub const MAX_FALLBACK_HOPS: u32 = 16;

impl Default for FallbackHow { fn default() -> Self { Self::Summary } }
impl Default for FallbackOnLimit { fn default() -> Self { Self::Ask } }

/// The offer carried by a notice until its answer or the server clears it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct FallbackOffer {
    pub target: String,
    pub resets_at: Option<crate::Timestamp>,
}
open_string_enum!(RoleAccess, "kebab-case", { ReadOnly => "read-only", Write => "write" });
open_string_enum!(RoleIsolation, "snake_case", { None => "none", Worktree => "worktree" });

/// An ACP agent's command and variable names. Variable values never cross this boundary.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AcpAgentSettings {
    pub id: String,
    pub name: String,
    pub command: String,
    pub args: Vec<String>,
    pub env_names: Vec<String>,
    pub auth_method: Option<String>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

impl Default for AcpAgentSettings {
    fn default() -> Self {
        Self { id: String::new(), name: String::new(), command: String::new(), args: Vec::new(), env_names: Vec::new(), auth_method: None, extra: BTreeMap::new() }
    }
}

/// A built-in harness or instance launch. A future launch flag stays in `extra`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct HarnessLaunchSettings {
    pub id: String,
    pub command: String,
    pub args: Vec<String>,
    pub env_names: Vec<String>,
    pub command_from_env: Option<String>,
    pub takes_args: bool,
    pub takes_env: bool,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

impl Default for HarnessLaunchSettings {
    fn default() -> Self {
        Self { id: String::new(), command: String::new(), args: Vec::new(), env_names: Vec::new(), command_from_env: None, takes_args: false, takes_env: false, extra: BTreeMap::new() }
    }
}

/// One configured harness instance; `of` remains the protocol's key.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct HarnessInstanceSettings {
    pub id: String,
    pub of: String,
    pub name: String,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}
/// TypeScript shares the public response shape with the strict create/edit shape.
pub type HarnessInstancePatch = HarnessInstanceSettings;

/// The normalizer's counters (`NormalizerStatus`): what a Test shows under its line.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct NormalizerStatus {
    /// The resolved backend id, "disabled" when off, "unusable" when on without its key or endpoint.
    pub backend: String,
    /// An HTTP status and one class of failure, never a provider's body.
    pub last_error: Option<String>,
    pub cache_hits: u64,
    pub cache_misses: u64,
    pub decisions: u64,
    pub spent_input_tokens: u64,
}

/// `POST /api/settings/normalizer/test`'s answer (`NormalizerProbe`): one canned request through the saved backend.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct NormalizerProbe {
    pub ok: bool,
    pub backend: String,
    pub model: String,
    pub latency_ms: u64,
    pub input_tokens: u64,
    pub answers_seen: Vec<String>,
    /// Why it failed, in one line; never the provider's body and never a key.
    pub error: Option<String>,
    /// Absent from a server that has no normalizer yet.
    pub status: Option<NormalizerStatus>,
}

/// All values the server reports, absent optional fields included. The browser derives the same
/// defaults in `draftOf`; native code keeps them explicit instead of treating null as false/zero.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsValues {
    pub port: u16,
    #[serde(default, skip_serializing_if = "FallbackSettings::is_default")]
    pub fallbacks: FallbackSettings,
    pub host: ListenHost,
    pub username: String,
    pub has_password: bool,
    pub workspace_roots: Vec<String>,
    pub allowed_hosts: Vec<String>,
    pub allowed_tailscale_users: Vec<String>,
    pub theme: Option<ThemeChoice>,
    #[serde(default)]
    pub theme_scheme: Option<String>,
    #[serde(default)]
    pub text_scale: Option<f64>,
    pub chat_width: Option<ChatWidth>,
    pub density: Option<Density>,
    pub sidebar_style: Option<SidebarStyle>,
    /// `agents` or `inbox`: the sidebar a device starts with, until its own switch is touched.
    #[serde(default)]
    pub sidebar_layout: Option<String>,
    pub tool_style: Option<ToolStyle>,
    pub status_place: Option<StatusPlace>,
    #[serde(default)]
    pub followup_mode: Option<FollowupMode>,
    /// Continue interrupted runs when their chats are reopened after a server restart.
    #[serde(default = "default_true")]
    pub auto_resume: bool,
    /// Suggest the next prompt in the empty composer after a run; each costs one more model request.
    #[serde(default)]
    pub prompt_suggestions: bool,
    /// Compare draws models by score and price, from Stencil's public catalogue.
    #[serde(default)]
    pub model_scores: bool,
    pub font: Option<UiFont>,
    #[serde(default = "default_tui_icons")]
    pub tui_icons: String,
    pub autocollapse_sidebar: bool,
    pub show_status_bar: bool,
    pub herdr: bool,
    #[serde(default = "default_true")]
    pub orchestration_enabled: bool,
    #[serde(default)]
    pub orchestration_allowed_models: Vec<String>,
    #[serde(default)]
    pub orchestration_denied_models: Vec<String>,
    #[serde(default)]
    pub orchestration_roles: Vec<DelegationRoleSettings>,
    #[serde(default = "default_true")]
    pub desktop_background: bool,
    #[serde(default)]
    pub acp_agents: Vec<AcpAgentSettings>,
    #[serde(default)]
    pub harness_launch: Vec<HarnessLaunchSettings>,
    #[serde(default)]
    pub harness_instances: Vec<HarnessInstanceSettings>,
    #[serde(default)]
    pub model_prefs: BTreeMap<String, Value>,
    #[serde(default)]
    pub agent_profiles: Vec<Value>,
    #[serde(default)]
    pub harness_order: Vec<String>,
    #[serde(default)]
    pub harnesses_off: Vec<String>,
    #[serde(default)]
    pub harness_check_minutes: u32,
    pub normalizer_enabled: bool,
    pub normalizer_backend: NormalizerBackend,
    pub normalizer_endpoint: String,
    pub normalizer_jev_base_url: String,
    pub normalizer_jev_model: String,
    pub normalizer_cloudflare_account_id: String,
    // Defaults: a server from before the chat models does not send these.
    #[serde(default)]
    pub normalizer_decision_model: String,
    #[serde(default)]
    pub normalizer_agent_harness: String,
    #[serde(default)]
    pub normalizer_agent_model: String,
    #[serde(default)]
    pub normalizer_api_base_url: String,
    #[serde(default)]
    pub normalizer_api_model: String,
    #[serde(default)]
    pub normalizer_live_progress: bool,
    #[serde(default)]
    pub normalizer_requests_per_hour: u32,
    pub normalizer_min_choice_probability: f64,
    pub normalizer_min_noul: f64,
    pub normalizer_cache: bool,
    pub normalizer_timeout_ms: Option<u32>,
    pub normalizer_allow_free_text: bool,
    pub has_jev_key: bool,
    pub has_command_code_key: bool,
    pub has_cloudflare_token: bool,
    #[serde(default)]
    pub has_normalizer_api_key: bool,
    #[serde(default)]
    pub voice_provider: Option<crate::VoiceProvider>,
    #[serde(default)]
    pub voice_endpoint: String,
    #[serde(default)]
    pub voice_model: String,
    #[serde(default)]
    pub voice_speak_model: String,
    #[serde(default)]
    pub voice_speak_voice: String,
    #[serde(default)]
    pub voice_whisper_model: String,
    #[serde(default = "voice_language_default")]
    pub voice_language: String,
    #[serde(default)]
    pub voice_shortcut_mode: crate::VoiceMode,
    #[serde(default)]
    pub has_voice_key: bool,
    /// config.yml's `memory.enabled`: the memory book is off unless this is on.
    #[serde(default)]
    pub memory_enabled: bool,
    /// config.yml's `memory.dir`: blank follows pi-book's own book-root order.
    #[serde(default)]
    pub memory_dir: String,
    /// config.yml's `memory.web.enabled`: the proxied pi-web-access tools are off unless this is on.
    #[serde(default)]
    pub memory_web_enabled: bool,
    /// config.yml's `memory.web.harnesses`: per-harness `auto`, `on`, or `off`; absent harnesses are `auto`.
    #[serde(default)]
    pub memory_web_harnesses: BTreeMap<String, String>,
    /// config.yml's `memory.capture:` block: automatic capture after a settled run.
    #[serde(default)]
    pub memory_capture_enabled: bool,
    #[serde(default)]
    pub memory_capture_model: String,
    #[serde(default)]
    pub memory_capture_base_url: String,
    /// A key is set in config.yml or its environment variable. The value never leaves the server.
    #[serde(default)]
    pub memory_capture_has_key: bool,
    #[serde(default)]
    pub memory_capture_max_per_hour: u32,
    /// 0 keeps journal digests forever.
    #[serde(default)]
    pub memory_capture_ttl_days: u32,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

fn default_true() -> bool { true }
fn default_tui_icons() -> String { "nerd".into() }

/// `GET /api/settings` and a successful `PUT` share this complete document.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerSettings {
    #[serde(default)]
    pub editable: bool,
    #[serde(default)]
    pub writable: bool,
    pub values: SettingsValues,
    #[serde(default)]
    pub restart_pending: Vec<RestartSetting>,
    #[serde(default)]
    pub env_overrides: Vec<String>,
    #[serde(default)]
    pub can_restart: bool,
    #[serde(default)]
    pub harness_default_order: Vec<String>,
    #[serde(default)]
    pub launch_editable: Option<bool>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

/// One provider of the Awui harness's isolated agent folder (`GET /api/awui/settings`). A key is
/// never returned: `hasApiKey` says one is stored, and an omitted `apiKey` on a save keeps it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AwuiProviderSettings {
    pub base_url: String,
    pub api: String,
    pub has_api_key: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model_overrides: Option<Value>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

/// The Awui harness's provider settings as the server reports them: keys redacted to a flag,
/// whether the isolated `auth.json` is linked to the user's Pi login, and whether one exists.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AwuiSettingsSnapshot {
    pub providers: BTreeMap<String, AwuiProviderSettings>,
    pub share_auth: bool,
    pub pi_login: bool,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

/// One sign-in method an ACP agent advertises (`AcpAgentProbe.signInMethods`): a name, no credential.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AcpSignInMethod {
    pub id: String,
    pub name: String,
}

/// `POST /api/settings/acp/test`'s answer (`AcpAgentProbe`): what a saved agent introduced itself
/// as, and whether a session could start with no prompt. No path, token or stderr is carried.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AcpAgentProbe {
    pub agent_name: Option<String>,
    pub version: Option<String>,
    pub resume: bool,
    pub replay: bool,
    pub images: bool,
    pub mcp_http: bool,
    pub auth_methods: Vec<String>,
    pub warnings: Vec<String>,
    #[serde(default)]
    pub ready: Option<bool>,
    #[serde(default)]
    pub needs_sign_in: Option<bool>,
    #[serde(default)]
    pub sign_in_methods: Option<Vec<AcpSignInMethod>>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

/// How a registry entry would start its agent on this server's platform (`AcpRegistryLaunch`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AcpRegistryLaunch {
    /// `npx`, `uvx` or `binary`.
    pub kind: String,
    pub command: String,
    pub args: Vec<String>,
    /// Fixed, non-secret values only; a registry never gives awui a credential.
    pub env: BTreeMap<String, String>,
}

/// One agent the ACP Registry offers (`AcpRegistryAgent`): bounded copy of the registry's own
/// fields and the launch its entry makes here. Nothing is downloaded or run to list it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AcpRegistryAgent {
    pub id: String,
    pub name: String,
    pub description: String,
    pub version: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub license: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub homepage: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// Absent when the entry makes nothing for this platform or architecture.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub launch: Option<AcpRegistryLaunch>,
}

/// `GET /api/settings/acp/registry`: the Add dialog's feed. `live` was fetched now, `cache` is the
/// server's own copy, and `offline` means nothing at all (the dialog falls back to presets).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AcpRegistryResponse {
    pub source: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fetched_at: Option<String>,
    pub agents: Vec<AcpRegistryAgent>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

/// `POST /api/settings/acp/detect`: which of these command names this machine can run. The
/// answer carries no path.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AcpDetectResponse {
    pub found: BTreeMap<String, bool>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn server_shapes_decode_and_future_fields_and_words_survive() {
        // One inline document shapes both route responses, as tests/unit/settings.test.ts expects them.
        let input: Value = serde_json::from_str(r#"{
            "editable": true, "writable": true, "canRestart": false, "launchEditable": true,
            "restartPending": ["port", "futureRestart"], "envOverrides": ["host", "futureOverride"], "futureServer": {"kept": true},
            "values": {
                "port": 4800, "host": "0.0.0.0", "username": "me", "hasPassword": true,
                "workspaceRoots": ["/home/me/code"], "allowedHosts": ["box.tail.ts.net"], "allowedTailscaleUsers": ["Me@Example.com"],
                "theme": "base16", "themeScheme": "ocean", "textScale": 1.22, "chatWidth": "wide", "density": "compact",
                "sidebarStyle": "separated", "sidebarLayout": "inbox", "toolStyle": "lines", "statusPlace": "panel", "followupMode": "queue", "font": "system",
                "autocollapseSidebar": true, "showStatusBar": false, "herdr": true, "desktopBackground": true,
                "orchestrationEnabled": true, "orchestrationAllowedModels": [], "orchestrationDeniedModels": [],
                "orchestrationRoles": [{"id":"explorer","route":"Read paths.","access":"read-only","isolation":"none","harness":"pi","model":"acme/good","maxDepth":0}],
                "acpAgents": [{"id":"gemini","name":"Gemini","command":"gemini","args":["--acp"],"envNames":["GEMINI_API_KEY"],"authMethod":null,"futureAgent":1}],
                "harnessLaunch": [{"id":"claude","command":"/opt/claude","args":[],"envNames":["ANTHROPIC_API_KEY"],"commandFromEnv":null,"takesArgs":true,"takesEnv":true}],
                "harnessInstances": [{"id":"claude-work","of":"claude","name":"Work"}],
                "modelPrefs": {"fake":{"favorites":["fake/echo"]}}, "agentProfiles": [], "harnessOrder": ["pi"], "harnessesOff": ["grok"], "harnessCheckMinutes": 15,
                "normalizerEnabled": false, "normalizerBackend": "workers-ai-clef-flash", "normalizerEndpoint": "",
                "normalizerJevBaseUrl": "https://api.typesafe.ai/v1/systemone", "normalizerJevModel": "jev-latest", "normalizerCloudflareAccountId": "",
                "normalizerMinChoiceProbability": 0.7, "normalizerMinNoul": 0.7, "normalizerCache": true, "normalizerTimeoutMs": null, "normalizerAllowFreeText": false,
                "hasJevKey": false, "hasCommandCodeKey": false, "hasCloudflareToken": false, "futureValue": [1,2]
            }
        }"#).unwrap();
        let settings: ServerSettings = serde_json::from_value(input).unwrap();
        assert_eq!(settings.values.port, 4800);
        assert_eq!(settings.values.host, ListenHost::Everywhere);
        assert_eq!(settings.values.normalizer_backend, NormalizerBackend::WorkersAiClefFlash);
        assert_eq!(settings.values.tui_icons, "nerd");
        assert_eq!(settings.values.followup_mode, Some(FollowupMode::Queue));
        assert_eq!(settings.restart_pending[1], RestartSetting::Other("futureRestart".into()));
        assert_eq!(settings.extra["futureServer"], json!({"kept":true}));
        assert_eq!(settings.values.extra["futureValue"], json!([1,2]));
        assert_eq!(settings.values.acp_agents[0].extra["futureAgent"], json!(1));
        assert_eq!(settings.values.orchestration_roles[0].id, "explorer");
        assert_eq!(settings.values.orchestration_roles[0].access, Some(RoleAccess::ReadOnly));
        assert_eq!(settings.values.orchestration_roles[0].max_depth, Some(0));
        let minimal = DelegationRolePatch { id: "reviewer".into(), route: "Review changes.".into(), ..Default::default() };
        assert_eq!(serde_json::to_value(minimal).unwrap(), json!({"id":"reviewer","route":"Review changes."}), "the editor never invents executor defaults");
        let instance: HarnessInstancePatch = serde_json::from_value(json!({"id":"claude-work", "of":"claude", "name":"Work"})).unwrap();
        assert_eq!(instance, HarnessInstanceSettings { id: "claude-work".into(), of: "claude".into(), name: "Work".into(), extra: Default::default() });
        assert_eq!(serde_json::to_value(instance).unwrap(), json!({"id":"claude-work", "of":"claude", "name":"Work"}));
        let complete: HarnessInstanceSettings = serde_json::from_value(json!({"id":"claude-work", "of":"claude", "name":"Work", "env":{"HIDDEN":"value"}})).unwrap();
        // Older clients retain an unrecognized field instead of rejecting the whole document.
        assert_eq!(complete.extra.get("env").and_then(|field| field.get("HIDDEN")), Some(&json!("value")));
        let back = serde_json::to_value(settings).unwrap();
        assert_eq!(back["values"]["normalizerBackend"], "workers-ai-clef-flash");
        assert_eq!(back["values"]["followupMode"], "queue");
        assert_eq!(back["restartPending"][1], "futureRestart");
        assert_eq!(back["futureServer"], json!({"kept":true}));
    }

    #[test]
    fn every_open_scalar_survives_serde_in_both_directions() {
        let values = [
            serde_json::to_value(ListenHost::Everywhere).unwrap(),
            serde_json::to_value(ThemeChoice::Base16).unwrap(),
            serde_json::to_value(ChatWidth::Wide).unwrap(),
            serde_json::to_value(Density::Compact).unwrap(),
            serde_json::to_value(SidebarStyle::Separated).unwrap(),
            serde_json::to_value(ToolStyle::Lines).unwrap(),
            serde_json::to_value(StatusPlace::Panel).unwrap(),
            serde_json::to_value(FollowupMode::Queue).unwrap(),
            serde_json::to_value(UiFont::System).unwrap(),
            serde_json::to_value(NormalizerBackend::CommandCodeJev).unwrap(),
            serde_json::to_value(NormalizerBackend::Jev).unwrap(),
            serde_json::to_value(NormalizerBackend::WorkersAiClefFlash).unwrap(),
            serde_json::to_value(RestartSetting::AllowedTailscaleUsers).unwrap(),
            serde_json::to_value(RestartSetting::OrchestrationRoles).unwrap(),
        ];
        for value in values {
            match value.as_str().unwrap() {
                "0.0.0.0" => assert_eq!(serde_json::from_value::<ListenHost>(value).unwrap(), ListenHost::Everywhere),
                "base16" => assert_eq!(serde_json::from_value::<ThemeChoice>(value).unwrap(), ThemeChoice::Base16),
                "wide" => assert_eq!(serde_json::from_value::<ChatWidth>(value).unwrap(), ChatWidth::Wide),
                "compact" => { let style: Density = serde_json::from_value(value).unwrap(); assert_eq!(style, Density::Compact); },
                "separated" => assert_eq!(serde_json::from_value::<SidebarStyle>(value).unwrap(), SidebarStyle::Separated),
                "lines" => assert_eq!(serde_json::from_value::<ToolStyle>(value).unwrap(), ToolStyle::Lines),
                "panel" => assert_eq!(serde_json::from_value::<StatusPlace>(value).unwrap(), StatusPlace::Panel),
                "queue" => assert_eq!(serde_json::from_value::<FollowupMode>(value).unwrap(), FollowupMode::Queue),
                "system" => assert_eq!(serde_json::from_value::<UiFont>(value).unwrap(), UiFont::System),
                "command-code-jev" => assert_eq!(serde_json::from_value::<NormalizerBackend>(value).unwrap(), NormalizerBackend::CommandCodeJev),
                "jev" => assert_eq!(serde_json::from_value::<NormalizerBackend>(value).unwrap(), NormalizerBackend::Jev),
                "workers-ai-clef-flash" => assert_eq!(serde_json::from_value::<NormalizerBackend>(value).unwrap(), NormalizerBackend::WorkersAiClefFlash),
                "allowedTailscaleUsers" => assert_eq!(serde_json::from_value::<RestartSetting>(value).unwrap(), RestartSetting::AllowedTailscaleUsers),
                "orchestrationRoles" => assert_eq!(serde_json::from_value::<RestartSetting>(value).unwrap(), RestartSetting::OrchestrationRoles),
                word => panic!("missing round-trip case for {word}"),
            }
        }
    }

    #[test]
    fn distant_future_appearance_and_backend_words_are_not_lost() {
        for (value, expected) in [
            (serde_json::to_value(ThemeChoice::Other("sepia".into())).unwrap(), "sepia"),
            (serde_json::to_value(ChatWidth::Other("theatre".into())).unwrap(), "theatre"),
            (serde_json::to_value(NormalizerBackend::Other("private-new".into())).unwrap(), "private-new"),
        ] {
            assert_eq!(value.as_str(), Some(expected));
        }
    }
}
