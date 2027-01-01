//! `~/.config/awui/config.yml`: the person's settings. Read leniently into the
//! fields the server uses today and checked with the same wording the TypeScript
//! schema gives; keys this port does not read yet are ignored (see
//! parity/features.md's open gaps).
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_norway::Value;

use crate::config::Env;
use crate::platform::default_config_dir;

pub const CONFIG_FILE: &str = "config.yml";
pub const THEME_FILE: &str = "theme.yml";
/// The theme library's folder beside config.yml: one base16/base24 scheme per `<id>.yml`.
pub const THEMES_DIR: &str = "themes";

/// A settings file the person has to fix.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserConfigError(pub String);

impl std::fmt::Display for UserConfigError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for UserConfigError {}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AuthBlock {
    pub username: Option<String>,
    pub password: Option<String>,
}

/// One agent `config.yml` defines under `harnesses.acp`: an ACP app awui starts itself.
/// `command` and `env` values keep the file's `~/` until the loader expands them, and
/// `name` is the menus' name after the loader falls back to `id` when the file omits one.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AcpAgentDef {
    pub id: String,
    pub name: Option<String>,
    pub command: String,
    pub args: Vec<String>,
    /// Extra environment for the child, in the file's order. Values never cross an API.
    pub env: Vec<(String, String)>,
    /// The `authenticate` method to call, by the id the agent advertises; None leaves sign-in to the agent.
    pub auth_method: Option<String>,
}

/// At most this many ACP agents: each is a harness in every menu and a child process per chat.
pub const MAX_ACP_AGENTS: usize = 16;
/// Harness ids awui already ships, which an ACP entry may not take over.
pub const BUILT_IN_HARNESS_IDS: [&str; 10] = ["pi", "omp", "hermes", "claude", "codex", "opencode", "grok", "dsh", "awui", "fake"];

/// The eight built-ins a config.yml launch block may name. Awui's read-only harness follows Pi's command, not a block of its own.
pub const LAUNCH_HARNESS_IDS: [&str; 8] = ["pi", "omp", "hermes", "claude", "codex", "opencode", "grok", "dsh"];

/// The variable that names a harness's executable; a set, nonblank value wins over config.yml.
pub fn bin_env_of(id: &str) -> Option<&'static str> {
    Some(match id {
        "pi" => "PI_BIN",
        "omp" => "OMP_BIN",
        "hermes" => "HERMES_BIN",
        "claude" => "CLAUDE_BIN",
        "codex" => "CODEX_BIN",
        "opencode" => "OPENCODE_BIN",
        "grok" => "GROK_BIN",
        "dsh" => "DSH_BIN",
        _ => return None,
    })
}
/// The built-ins an instance may copy. Each keeps its account and sessions in a folder a variable moves.
pub const INSTANCE_BASE_IDS: [&str; 6] = ["pi", "omp", "claude", "codex", "grok", "dsh"];
/// Each instance is another harness in every picker. Keep the list bounded as the schema does.
pub const MAX_INSTANCES: usize = 16;

/// The base an instance id names, e.g. `claude-work`. Its suffix is 1-25 lowercase letters, digits or dashes.
pub fn instance_base_of(id: &str) -> Option<&'static str> {
    INSTANCE_BASE_IDS.iter().find_map(|base| id.strip_prefix(&format!("{base}-")).and_then(|suffix| {
        (!suffix.is_empty() && suffix.len() <= 25 && suffix.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-') && !suffix.starts_with('-')).then_some(*base)
    }))
}

/// The variable that moves this base's account and sessions into an instance's own folder.
pub fn instance_folder_var(base: &str) -> Option<&'static str> {
    Some(match base {
        "pi" => "PI_CODING_AGENT_DIR",
        "omp" => "OMP_AGENT_DIR",
        "claude" => "CLAUDE_CONFIG_DIR",
        "codex" => "CODEX_HOME",
        "grok" => "GROK_HOME",
        "dsh" => "DSH_HOME",
        _ => return None,
    })
}

/// One launch block exactly as the file states it. Environment order matters only to the JSON comparison used by restart detection.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize)]
pub struct HarnessLaunchFile {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub args: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub env: Option<EnvMap>,
}
/// One built-in run again under its own id and name, with a launch of its own.
/// Its command falls back to its base's; its arguments and environment never merge with the base's.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize)]
pub struct HarnessInstance {
    pub id: String,
    pub of: String,
    pub name: String,
    #[serde(flatten)]
    pub launch: HarnessLaunchFile,
}

/// The public part of an instance, in the file's order. Its variable values stay private.
pub fn instance_settings(config: &UserConfig) -> Vec<serde_json::Value> {
    config.instances.iter().map(|entry| serde_json::json!({"id": entry.id, "of": entry.of, "name": entry.name})).collect()
}
/// Insertion-ordered variables serialized as a mapping, never as a sequence of pairs.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EnvMap(pub Vec<(String, String)>);

impl std::ops::Deref for EnvMap {
    type Target = [(String, String)];
    fn deref(&self) -> &Self::Target { &self.0 }
}
impl serde::Serialize for EnvMap {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;
        let mut map = serializer.serialize_map(Some(self.0.len()))?;
        for (name, value) in &self.0 { map.serialize_entry(name, value)?; }
        map.end()
    }
}

impl FromIterator<(String, String)> for EnvMap {
    fn from_iter<T: IntoIterator<Item = (String, String)>>(iter: T) -> Self {
        Self(iter.into_iter().collect())
    }
}


/// One harness's resolved child launch. Values never belong in an API response or a log.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize)]
pub struct LaunchSetting {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    pub args: Vec<String>,
    pub env: EnvMap,
}


/// Names where a launch points, so an answer saved for one is never served for another: its command, its arguments,
/// the names of its variables, and the folders its account and sessions live in. A variable that is no folder may hold
/// a credential, so its value takes no part. `inherited` reads what the child gets when the launch sets nothing.
pub fn launch_identity(command: &str, args: &[String], env: &[(String, String)], inherited: impl Fn(&str) -> Option<String>) -> String {
    use sha2::{Digest as _, Sha256};
    const FOLDERS: [&str; 10] = ["HOME", "XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_STATE_HOME", "PI_CODING_AGENT_DIR", "OMP_AGENT_DIR", "CLAUDE_CONFIG_DIR", "CODEX_HOME", "GROK_HOME", "DSH_HOME"];
    let mut folders: Vec<(String, String)> = FOLDERS.iter().filter(|name| !env.iter().any(|(own, value)| own == *name && !value.is_empty()))
        .filter_map(|name| Some((name.to_string(), inherited(name).filter(|value| !value.is_empty())?))).collect();
    folders.extend(env.iter().filter(|(name, value)| !value.is_empty() && (name == "HOME" || name.ends_with("_HOME") || name.ends_with("_DIR"))).cloned());
    folders.sort();
    let mut names: Vec<&str> = env.iter().map(|(name, _)| name.as_str()).collect();
    names.sort_unstable();
    let said = serde_json::json!([command, args, names, folders]).to_string();
    Sha256::digest(said.as_bytes()).iter().take(8).map(|byte| format!("{byte:02x}")).collect()
}

/// A valid environment name, and not one of the per-chat tool credentials awui owns.
pub fn valid_harness_env_name(name: &str) -> Result<(), &'static str> {
    let mut bytes = name.bytes();
    let valid = matches!(bytes.next(), Some(first) if first.is_ascii_alphabetic() || first == b'_')
        && bytes.all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
        && name.len() <= 64;
    if !valid {
        return Err("must be a variable name: letters, digits, or '_', not starting with a digit");
    }
    if name.starts_with("AWUI_RENDER_") || name.starts_with("AWUI_ORCH_") {
        return Err("AWUI_RENDER_ and AWUI_ORCH_ variables are awui's own, set per chat");
    }
    Ok(())
}
/// One model the person added by key (`models.<harness>.custom`), with an optional label.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct CustomModel {
    pub key: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

/// One harness's model prefs (`models.<harness>`): the models its menus show first, the
/// ones they leave out, and the ones added by key. The harness's own list is never changed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ModelPrefs {
    pub favorites: Vec<String>,
    pub hidden: Vec<String>,
    pub custom: Vec<CustomModel>,
}

/// A shared agent profile (`agent_profiles`): a named harness/model/thinking/mode bundle
/// every room and delegation can use. Credentials never live here.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AgentProfile {
    pub name: String,
    pub harness: String,
    pub model: Option<String>,
    pub thinking: Option<String>,
    pub permission_mode: Option<String>,
    pub note: Option<String>,
}

/// config.yml's `normalizer:` block as written; every field is optional and the defaults
/// apply where it is silent. The keys are secrets: the settings route only reports whether
/// one is set.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct NormalizerFileConfig {
    pub enabled: Option<bool>,
    pub backend: Option<String>,
    pub endpoint: Option<String>,
    pub jev_base_url: Option<String>,
    pub jev_model: Option<String>,
    pub jev_api_key: Option<String>,
    pub command_code_api_key: Option<String>,
    pub cloudflare_account_id: Option<String>,
    pub cloudflare_api_token: Option<String>,
    pub min_choice_probability: Option<f64>,
    pub min_noul: Option<f64>,
    pub cache: Option<bool>,
    pub timeout_ms: Option<i64>,
    pub allow_free_text: Option<bool>,
    /// The model your own decision server or Workers AI is asked for.
    pub decision_model: Option<String>,
    /// The `agent` source: a harness that can open read-only, and one of its models.
    pub agent_harness: Option<String>,
    pub agent_model: Option<String>,
    /// The `openai-api` source: the address before `/chat/completions`, the model, and its key.
    pub api_base_url: Option<String>,
    pub api_model: Option<String>,
    pub api_key: Option<String>,
    /// A chat model may also be asked, once per job, how a running job writes its progress.
    pub live_progress: Option<bool>,
    pub requests_per_hour: Option<u32>,
}

/// Why a source that has to be named first (an agent, an API, your own server) has nowhere to go yet, or None:
/// the settings' refusal and the Test say it in the same words. `api` is its address and model.
pub fn normalizer_unnamed(backend: &str, endpoint: &str, agent: &str, api: (&str, &str)) -> Option<String> {
    match backend {
        "agent" if agent.is_empty() => Some("No agent is chosen yet: pick one in Settings → Tool cards.".into()),
        "openai-api" if api.0.is_empty() || api.1.is_empty() => Some("The API needs an address and a model: set both in Settings → Tool cards.".into()),
        "openai-api" => crate::book::capture::api_address_problem(api.0),
        "local-clef-flash" if endpoint.is_empty() => Some("Your decision server has no address yet: set where it answers.".into()),
        _ => None,
    }
}

impl NormalizerFileConfig {
    /// Whether any provider key is set (the file holds a secret, so it is made 0600).
    pub fn has_key(&self) -> bool {
        [&self.jev_api_key, &self.command_code_api_key, &self.cloudflare_api_token, &self.api_key]
            .iter()
            .any(|key| key.as_ref().is_some_and(|key| !key.is_empty()))
    }
}

/// Per-harness web tool choice: auto follows the harness defaults, on/off force them.
pub type WebHarnessChoice = String;

/// config.yml's `memory:` block: the memory book is off unless `enabled: true`.
/// `dir` is optional; blank follows PI_MEMORY_DIR, pi-book.json, then the pi agent dir's book.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MemoryFileConfig {
    pub enabled: Option<bool>,
    pub dir: Option<String>,
    pub web: Option<MemoryWebFileConfig>,
    pub capture: Option<MemoryCaptureFileConfig>,
}

/// `memory.web:`: the proxied pi-web-access tools, off unless `enabled: true`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MemoryWebFileConfig {
    pub enabled: Option<bool>,
    /// Per-harness overrides (`auto`/`on`/`off`); absent harnesses stay on auto.
    pub harnesses: std::collections::BTreeMap<String, WebHarnessChoice>,
}

/// `memory.capture:`: automatic capture after a settled run. The key is a secret.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MemoryCaptureFileConfig {
    pub enabled: Option<bool>,
    pub model: Option<String>,
    pub base_url: Option<String>,
    pub api_key_env: Option<String>,
    pub api_key: Option<String>,
    pub max_per_hour: Option<i64>,
    pub ttl_days: Option<i64>,
}

/// config.yml's `link:` block. Identity, pins and grants never live in this file.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub struct LinkFileConfig {
    #[serde(default = "enabled_by_default")]
    pub enabled: bool,
    pub name: Option<String>,
    pub reachable_on: Option<String>,
    #[serde(default = "default_link_port")]
    pub port: u16,
}

fn enabled_by_default() -> bool { true }
fn default_link_port() -> u16 { 4784 }

impl LinkFileConfig {
    fn validate(&self) -> Result<(), String> {
        if self.name.as_ref().is_some_and(|name| name.trim().is_empty() || name.chars().count() > 128 || name.chars().any(char::is_control)) { return Err("link.name must be 1-128 printable characters".into()); }
        if self.port == 0 && self.reachable_on.as_deref().is_none_or(|address| matches!(address, "tailscale" | "network")) { return Err("link.port must be between 1 and 65535, unless reachable_on is an explicit socket address".into()); }
        if let Some(address) = self.reachable_on.as_deref()
            && !matches!(address, "tailscale" | "network")
        {
            let socket = address.parse::<std::net::SocketAddr>().map_err(|_| "link.reachable_on must be tailscale, network, or a numeric host:port socket address".to_string())?;
            if socket.port() == 0 && self.port != 0 { return Err("an explicit reachable_on socket with port 0 requires link.port: 0".into()); }
            if socket.port() != 0 && socket.port() != self.port { return Err("link.port must match an explicit reachable_on socket's port".into()); }
        }
        Ok(())
    }
}

/// Resolve the socket address only for an explicit numeric socket; named reachability belongs to discovery.
impl LinkFileConfig {
    pub fn socket_address(&self) -> Option<std::net::SocketAddr> {
        self.reachable_on.as_deref().filter(|address| !matches!(*address, "tailscale" | "network")).and_then(|address| address.parse().ok())
    }
}

/// config.yml's `orchestration:` block, serialized through the same camelCase wire
/// types the new pure crate accepts. Every number remains optional until resolution.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OrchestrationBlock {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_children_per_chat: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_tasks_per_chat: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_live_tasks: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_depth: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task_wall_clock_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wake_parents: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_wakes_per_hour: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub calls_per_minute: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub daily_bot_cost_max: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub daily_bot_invocations_max: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allowed_models: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub denied_models: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pr_tools: Option<awui_orchestrate::limits::PrTools>,
    // The public wire type keeps absent fields absent. Execution defaults belong in
    // `delegation_roles`, never in a GET/PATCH response or a rewritten config.yml.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub roles: Vec<awui_api::DelegationRoleSettings>,
}

impl OrchestrationBlock {
    /// The executor's resolved records, with its read-only and isolation defaults applied at use.
    pub fn delegation_roles(&self) -> Vec<awui_orchestrate::roles::DelegationRole> {
        self.roles.iter().map(|role| awui_orchestrate::roles::DelegationRole {
            id: awui_orchestrate::RoleId::parse(role.id.clone()).expect("saved role ids are schema-validated"),
            route: role.route.clone(),
            prompt: role.prompt.clone().unwrap_or_default(),
            access: match role.access { Some(awui_api::RoleAccess::Write) => awui_orchestrate::Access::Write, Some(awui_api::RoleAccess::Other(_)) => awui_orchestrate::Access::Write, _ => awui_orchestrate::Access::ReadOnly },
            isolation: match role.isolation { Some(awui_api::RoleIsolation::Worktree) => awui_orchestrate::Isolation::Worktree, Some(awui_api::RoleIsolation::Other(_)) => awui_orchestrate::Isolation::None, _ => awui_orchestrate::Isolation::None },
            harness: role.harness.as_ref().and_then(|id| awui_orchestrate::HarnessId::parse(id).ok()),
            model: role.model.clone(),
            thinking_level: role.thinking_level.clone(),
            fallback_harness: role.fallback_harness.as_ref().and_then(|id| awui_orchestrate::HarnessId::parse(id).ok()),
            limits: awui_orchestrate::roles::RoleLimits { max_per_task: role.max_per_task, max_concurrent: role.max_concurrent, max_per_session: role.max_per_session, max_depth: role.max_depth },
        }).collect()
    }

    /// Apply the TypeScript defaults without changing the stored optional block.
    pub fn effective_limits(&self) -> awui_orchestrate::limits::OrchestrationLimits {
        let defaults = awui_orchestrate::limits::OrchestrationLimits::default();
        awui_orchestrate::limits::OrchestrationLimits {
            enabled: self.enabled.unwrap_or(defaults.enabled), max_children_per_chat: self.max_children_per_chat.unwrap_or(defaults.max_children_per_chat),
            max_tasks_per_chat: self.max_tasks_per_chat.unwrap_or(defaults.max_tasks_per_chat), max_live_tasks: self.max_live_tasks.unwrap_or(defaults.max_live_tasks),
            max_depth: self.max_depth.unwrap_or(defaults.max_depth), task_wall_clock_ms: self.task_wall_clock_ms.unwrap_or(defaults.task_wall_clock_ms),
            wake_parents: self.wake_parents.unwrap_or(defaults.wake_parents), max_wakes_per_hour: self.max_wakes_per_hour.unwrap_or(defaults.max_wakes_per_hour),
            calls_per_minute: self.calls_per_minute.unwrap_or(defaults.calls_per_minute), daily_bot_cost_max: self.daily_bot_cost_max,
            daily_bot_invocations_max: self.daily_bot_invocations_max, allowed_models: self.allowed_models.clone(), denied_models: self.denied_models.clone(), pr_tools: self.pr_tools.unwrap_or(defaults.pr_tools),
        }
    }

    fn validate(&self) -> Result<(), String> {
        // Open future words belong to client DTOs, not saved execution: never silently widen
        // an unrecognized access mode or silently discard an unrecognized isolation requirement.
        for role in &self.roles {
            // `delegation_roles` below trusts every id; a bad one in config.yml is a refusal here, never a panic at load or save.
            awui_orchestrate::RoleId::parse(role.id.clone()).map_err(|error| format!("orchestration.roles: role id {:?}: {}", role.id, error.0))?;
            if matches!(role.access, Some(awui_api::RoleAccess::Other(_))) || matches!(role.isolation, Some(awui_api::RoleIsolation::Other(_))) { return Err(format!("orchestration.roles: role {} has an unknown access or isolation mode", role.id)); }
        }
        for (name, value, low, high) in [
            ("maxChildrenPerChat", self.max_children_per_chat, 1, 32), ("maxTasksPerChat", self.max_tasks_per_chat, 1, 500),
            ("maxLiveTasks", self.max_live_tasks, 1, 64), ("maxDepth", self.max_depth, 0, 4),
            ("maxWakesPerHour", self.max_wakes_per_hour, 0, 1000), ("callsPerMinute", self.calls_per_minute, 1, 6000),
        ] {
            if value.is_some_and(|value| !(low..=high).contains(&value)) { return Err(format!("orchestration.{name} must be {low}-{high}")); }
        }
        if self.task_wall_clock_ms.is_some_and(|value| !(60_000..=86_400_000).contains(&value)) { return Err("orchestration.taskWallClockMs must be 60000-86400000".into()); }
        if self.daily_bot_cost_max.is_some_and(|value| !value.is_finite() || value < 0.0) { return Err("orchestration.dailyBotCostMax must be nonnegative".into()); }
        for (key, patterns) in [("allowedModels", &self.allowed_models), ("deniedModels", &self.denied_models)] {
            let patterns = patterns.as_ref().map(Vec::as_slice).unwrap_or_default();
            if patterns.len() > 64 || patterns.iter().any(|pattern| pattern.is_empty() || pattern.len() > 512 || !pattern.split_once('/').is_some_and(|(harness, model)| !harness.is_empty() && !model.is_empty() && !harness.chars().any(char::is_whitespace) && !model.chars().any(char::is_whitespace))) {
                return Err(format!("orchestration.{key} must contain at most 64 harness/model globs"));
            }
        }
        awui_orchestrate::roles::validate_roles(&self.delegation_roles(), &self.effective_limits()).map_err(|error| format!("orchestration.roles: {error}"))
    }
}

/// Effective delegation defaults when the config block is absent.
pub fn orchestration_limits(config: Option<&UserConfig>) -> awui_orchestrate::limits::OrchestrationLimits {
    config.and_then(|config| config.orchestration.as_ref()).map_or_else(awui_orchestrate::limits::OrchestrationLimits::default, OrchestrationBlock::effective_limits)
}

pub const MAX_FALLBACK_HOPS: usize = 16;

#[derive(Debug, Clone, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct FallbackEntry {
    pub harness: String,
    #[serde(default, deserialize_with = "fallback_string", skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, deserialize_with = "fallback_string", skip_serializing_if = "Option::is_none")]
    pub thinking: Option<String>,
}

fn fallback_string<'de, D: serde::Deserializer<'de>>(source: D) -> Result<Option<String>, D::Error> {
    <String as serde::Deserialize>::deserialize(source).map(Some)
}

#[derive(Debug, Clone, Copy, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum FallbackHow { Copy, Summary }

impl FallbackHow {
    pub fn as_str(self) -> &'static str {
        match self { Self::Copy => "copy", Self::Summary => "summary" }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum FallbackMode { Handoff, Wait, Ask }

#[derive(Debug, Clone, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct FallbackSettings {
    pub chain: Vec<FallbackEntry>,
    pub how: FallbackHow,
    pub on_limit: FallbackMode,
    pub max_hops: usize,
}

impl Default for FallbackSettings {
    fn default() -> Self {
        Self { chain: Vec::new(), how: FallbackHow::Summary, on_limit: FallbackMode::Ask, max_hops: 2 }
    }
}

impl FallbackSettings {
    pub(crate) fn checked(mut self) -> Result<Self, &'static str> {
        if self.max_hops > MAX_FALLBACK_HOPS { return Err("max_hops must be an integer between 0 and 16"); }
        if self.chain.len() > 32 { return Err("chain must contain at most 32 entries"); }
        for entry in &mut self.chain {
            entry.harness = entry.harness.trim().to_owned();
            if !is_harness_id(&entry.harness) { return Err("invalid harness id"); }
            for (value, max) in [(&mut entry.model, 512), (&mut entry.thinking, 128)] {
                if let Some(text) = value {
                    *text = text.trim().to_owned();
                    if text.is_empty() || text.encode_utf16().count() > max { return Err("invalid model or thinking level"); }
                }
            }
        }
        Ok(self)
    }
}

/// What the server reads out of config.yml so far.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct UserConfig {
    pub port: Option<i64>,
    pub host: Option<String>,
    pub auth: Option<AuthBlock>,
    pub workspace_roots: Option<Vec<String>>,
    pub allowed_hosts: Option<Vec<String>>,
    pub allowed_tailscale_users: Option<Vec<String>>,
    /// `system`, `light`, `dark`, `base16`, or the legacy `custom`.
    pub theme: Option<String>,
    /// Which theme library file `theme: base16` uses; theme.yml when unset.
    pub theme_scheme: Option<String>,
    pub autocollapse_sidebar: Option<bool>,
    pub show_status_bar: Option<bool>,
    pub desktop_background: Option<bool>,
    pub text_scale: Option<f64>,
    pub chat_width: Option<String>,
    /// Nerd Font Mono glyphs or conservative Unicode for the native terminal client.
    /// `nerd` or `unicode`; it stays in this local config rather than the server settings.
    pub tui_icons: Option<String>,
    pub density: Option<String>,
    pub sidebar_style: Option<String>,
    /// `agents` (a list per agent) or `inbox` (every agent in one list); each device may choose otherwise.
    pub sidebar_layout: Option<String>,
    pub tool_style: Option<String>,
    pub status_place: Option<String>,
    /// `steer` during a run, or `queue` for after it; absent is Steer.
    pub followup_mode: Option<String>,
    /// Continue interrupted runs when their chats are reopened after a server restart.
    pub auto_resume: Option<bool>,
    /// One extra model call after each run, to suggest the next prompt in the empty composer.
    pub prompt_suggestions: Option<bool>,
    /// Read scores and prices from Stencil's public model catalogue, for the Compare chart.
    pub model_scores: Option<bool>,
    pub font: Option<String>,
    pub herdr: Option<bool>,
    pub settle_after_days: Option<i64>,
    /// `hibernate_after_minutes`: idle child release in minutes (0 disables; absent 10).
    pub hibernate_after_minutes: Option<i64>,
    /// `max_live_chats`: soft warm-chat cap (0 disables pressure eviction; absent 4).
    pub max_live_chats: Option<i64>,
    /// A built-in's `harnesses.<id>` launch, in the order the settings API lists them.
    pub launch: Vec<(String, HarnessLaunchFile)>,
    /// The ACP agents under `harnesses.acp`, in the file's own order.
    /// The built-ins run again under their own ids, in config.yml's order.
    pub instances: Vec<HarnessInstance>,
    pub acp_agents: Vec<AcpAgentDef>,
    /// The person's harness order and disabled ids, as the Settings dialog edits them.
    pub harness_order: Vec<String>,
    pub harnesses_off: Vec<String>,
    pub harness_check_minutes: Option<i64>,
    /// `models:`: each harness's model prefs, by harness id.
    pub models: std::collections::BTreeMap<String, ModelPrefs>,
    /// `agent_profiles:`: the shared profiles, in the file's own order.
    pub agent_profiles: Vec<AgentProfile>,
    pub fallbacks: FallbackSettings,
    /// `normalizer:`: the optional tool-card normalizer's block, unresolved.
    pub normalizer: Option<NormalizerFileConfig>,
    pub voice: Option<VoiceFileConfig>,
    /// `memory:`: the long-term memory book, off unless enabled.
    pub memory: Option<MemoryFileConfig>,
    /// `orchestration:`: delegation on or off, and its model globs.
    pub orchestration: Option<OrchestrationBlock>,
    /// `link:`: reachability for linked computers. Their trust records stay in the state folder.
    pub link: Option<LinkFileConfig>,
    /// The untouched mesh YAML node. Core cannot depend on its owning composition's mesh types,
    /// so typed parsing and validation belong to `awui-http`'s mesh configuration resolver.
    pub mesh: Option<Value>,
}

/// A parsed config.yml, the file it came from, and whether its mode was tightened to 0600.
#[derive(Debug, Clone)]
pub struct ReadUserConfig {
    pub file: PathBuf,
    pub config: UserConfig,
    pub tightened: bool,
}

/// The settings folder, or None when AWUI_CONFIG_DIR is set to "".
pub fn config_dir(env: &Env, home: &Path) -> Option<PathBuf> {
    if let Some(explicit) = env.get("AWUI_CONFIG_DIR") {
        return if explicit.is_empty() {
            None
        } else {
            Some(PathBuf::from(explicit))
        };
    }
    Some(default_config_dir(
        &|k| env.get(k).map(str::to_string),
        home,
    ))
}

fn type_error(file: &Path, where_: &str, what: &str) -> UserConfigError {
    UserConfigError(format!("{}: {where_}: {what}", file.display()))
}

fn string_at(file: &Path, value: &Value, where_: &str) -> Result<String, UserConfigError> {
    match value {
        Value::String(s) => Ok(s.clone()),
        _ => Err(type_error(file, where_, "Expected string")),
    }
}

fn optional_string(file: &Path, doc: &Value, key: &str) -> Result<Option<String>, UserConfigError> {
    optional_string_at(file, doc, key, key)
}

fn optional_string_at(
    file: &Path,
    doc: &Value,
    key: &str,
    name: &str,
) -> Result<Option<String>, UserConfigError> {
    match doc.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => string_at(file, value, name).map(Some),
    }
}

fn optional_bool(file: &Path, doc: &Value, key: &str) -> Result<Option<bool>, UserConfigError> {
    match doc.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Bool(value)) => Ok(Some(*value)),
        Some(_) => Err(type_error(file, key, "Expected boolean")),
    }
}

fn optional_number(file: &Path, doc: &Value, key: &str) -> Result<Option<f64>, UserConfigError> {
    match doc.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Number(value)) => value
            .as_f64()
            .map(Some)
            .ok_or_else(|| type_error(file, key, "Expected number")),
        Some(_) => Err(type_error(file, key, "Expected number")),
    }
}

fn optional_int(file: &Path, doc: &Value, key: &str) -> Result<Option<i64>, UserConfigError> {
    match doc.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Number(value)) => value
            .as_i64()
            .map(Some)
            .ok_or_else(|| type_error(file, key, "Expected integer")),
        Some(_) => Err(type_error(file, key, "Expected number")),
    }
}

fn optional_string_list(
    file: &Path,
    doc: &Value,
    key: &str,
) -> Result<Option<Vec<String>>, UserConfigError> {
    match doc.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Sequence(items)) => {
            let mut out = Vec::with_capacity(items.len());
            for (index, item) in items.iter().enumerate() {
                out.push(string_at(file, item, &format!("{key}.{index}"))?);
            }
            Ok(Some(out))
        }
        Some(_) => Err(type_error(file, key, "Expected array")),
    }
}

/// Check the parts of config.yml this server reads, with the schema's wording.
pub fn check_user_config(doc: &Value, file: &Path) -> Result<UserConfig, UserConfigError> {
    let Some(map) = doc.as_mapping() else {
        return Err(type_error(
            file,
            "top level",
            "Expected object, received something else",
        ));
    };
    let mut config = UserConfig::default();
    match map.get(Value::String("port".to_string())) {
        None | Some(Value::Null) => {}
        Some(Value::Number(number)) => match number.as_i64() {
            Some(port) => config.port = Some(port),
            None => return Err(type_error(file, "port", "Expected integer")),
        },
        Some(_) => return Err(type_error(file, "port", "Expected number")),
    }
    config.host = optional_string(file, doc, "host")?;
    config.workspace_roots = optional_string_list(file, doc, "workspace_roots")?;
    config.allowed_hosts = optional_string_list(file, doc, "allowed_hosts")?;
    config.allowed_tailscale_users = optional_string_list(file, doc, "allowed_tailscale_users")?;
    config.theme = optional_string(file, doc, "theme")?;
    config.theme_scheme = optional_string(file, doc, "theme_scheme")?;
    config.autocollapse_sidebar = optional_bool(file, doc, "autocollapse_sidebar")?;
    config.show_status_bar = optional_bool(file, doc, "show_status_bar")?;
    config.desktop_background = optional_bool(file, doc, "desktop_background")?;
    config.text_scale = optional_number(file, doc, "text_scale")?;
    config.chat_width = optional_string(file, doc, "chat_width")?;
    config.tui_icons = optional_string(file, doc, "tui_icons")?;
    if config.tui_icons.as_deref().is_some_and(|value| !matches!(value, "nerd" | "unicode")) { return Err(type_error(file, "tui_icons", "Expected 'nerd' or 'unicode'")); }
    config.density = optional_string(file, doc, "density")?;
    config.sidebar_style = optional_string(file, doc, "sidebar_style")?;
    config.sidebar_layout = optional_string(file, doc, "sidebar_layout")?;
    if config.sidebar_layout.as_deref().is_some_and(|value| !matches!(value, "agents" | "inbox")) { return Err(type_error(file, "sidebar_layout", "Expected 'agents' or 'inbox'")); }
    config.tool_style = optional_string(file, doc, "tool_style")?;
    config.status_place = optional_string(file, doc, "status_place")?;
    config.followup_mode = optional_string(file, doc, "followup_mode")?;
    config.auto_resume = optional_bool(file, doc, "auto_resume")?;
    config.prompt_suggestions = optional_bool(file, doc, "prompt_suggestions")?;
    config.model_scores = optional_bool(file, doc, "model_scores")?;
    if let Some(value) = doc.get("fallbacks") {
        config.fallbacks = serde_norway::from_value::<FallbackSettings>(value.clone())
            .map_err(|error| type_error(file, "fallbacks", &error.to_string()))?
            .checked().map_err(|message| type_error(file, "fallbacks", message))?;
    }
    if config.followup_mode.as_deref().is_some_and(|value| !matches!(value, "steer" | "queue")) { return Err(type_error(file, "followup_mode", "Expected 'steer' or 'queue'")); }
    config.font = optional_string(file, doc, "font")?;
    config.herdr = optional_bool(file, doc, "herdr")?;
    config.settle_after_days = optional_int(file, doc, "settle_after_days")?;
    config.hibernate_after_minutes = optional_int(file, doc, "hibernate_after_minutes")?;
    if let Some(minutes) = config.hibernate_after_minutes && !(0..=60 * 24 * 30).contains(&minutes) {
        return Err(UserConfigError(format!("{}: hibernate_after_minutes must be 0-43200", file.display())));
    }
    config.max_live_chats = optional_int(file, doc, "max_live_chats")?;
    if let Some(cap) = config.max_live_chats && !(0..=1000).contains(&cap) {
        return Err(UserConfigError(format!("{}: max_live_chats must be 0-1000", file.display())));
    }
    config.harness_order = harnesses_list(doc, "order");
    config.harnesses_off = harnesses_list(doc, "disabled");
    if let Some(value) = doc.get("harnesses").and_then(|harnesses| harnesses.get("check_minutes")) {
        let Some(minutes) = value.as_i64().filter(|minutes|(0..=1440).contains(minutes)) else { return Err(type_error(file, "harnesses.check_minutes", "Expected integer between 0 and 1440")); };
        config.harness_check_minutes = Some(minutes);
    }
    config.acp_agents = acp_agents(file, doc)?;
    config.launch = launch(file, doc)?;
    config.launch.retain(|(id, _)| LAUNCH_HARNESS_IDS.contains(&id.as_str()));
    let acp_ids = acp_ids(doc);
    config.instances = instances(file, doc, &acp_ids)?;
    config.models = models(file, doc)?;
    config.agent_profiles = agent_profiles(file, doc)?;
    config.normalizer = normalizer(file, doc)?;
    config.voice = voice_config(file, doc)?;
    config.memory = memory(file, doc)?;
    config.orchestration = orchestration(file, doc)?;
    config.link = link(file, doc)?;
    config.mesh = doc.get("mesh").cloned().filter(|mesh| !mesh.is_null());
    match doc.get("auth") {
        None | Some(Value::Null) => {}
        Some(Value::Mapping(auth)) => {
            let block = Value::Mapping(auth.clone());
            let username = optional_string_at(file, &block, "username", "auth.username")?;
            let password = optional_string_at(file, &block, "password", "auth.password")?;
            config.auth = Some(AuthBlock { username, password });
        }
        Some(_) => return Err(type_error(file, "auth", "Expected object")),
    }
    Ok(config)
}

/// `orchestration: { enabled, allowedModels, deniedModels }`: the delegation gate and its globs.
fn orchestration(file: &Path, doc: &Value) -> Result<Option<OrchestrationBlock>, UserConfigError> {
    let Some(value) = doc.get("orchestration") else { return Ok(None) };
    if value.is_null() {
        return Ok(None);
    }
    let Some(map) = value.as_mapping() else {
        return Err(type_error(file, "orchestration", "Expected object"));
    };
    let parsed: OrchestrationBlock = serde_norway::from_value(Value::Mapping(map.clone())).map_err(|error| type_error(file, "orchestration", &error.to_string()))?;
    parsed.validate().map_err(|error| type_error(file, "orchestration", &error))?;
    Ok(Some(parsed))
}

/// Both list fields are bounded, validated ids, with duplicates kept from a manual edit only once.
fn harnesses_list(doc: &Value, key: &str) -> Vec<String> {
    let mut out=Vec::new();
    for id in doc.get("harnesses").and_then(|harnesses| harnesses.get(key)).and_then(Value::as_sequence).into_iter().flatten().filter_map(Value::as_str) {
        if is_harness_id(id) && !out.iter().any(|seen|seen==id) { out.push(id.to_string()); }
    }
    out
}

/// `link:` configures only this computer's display name and listening socket.
fn link(file: &Path, doc: &Value) -> Result<Option<LinkFileConfig>, UserConfigError> {
    let Some(value) = doc.get("link") else { return Ok(None) };
    if value.is_null() { return Ok(None); }
    let Some(map) = value.as_mapping() else { return Err(type_error(file, "link", "Expected object")); };
    let parsed: LinkFileConfig = serde_norway::from_value(Value::Mapping(map.clone())).map_err(|error| type_error(file, "link", &error.to_string()))?;
    parsed.validate().map_err(|error| type_error(file, "link", &error))?;
    Ok(Some(parsed))
}

/// A trimmed command: nonempty, bounded, and with no control characters.
fn launch_command(file: &Path, value: &Value, where_: &str) -> Result<String, UserConfigError> {
    let command = string_at(file, value, where_)?.trim().to_string();
    if command.is_empty() || command.chars().count() > 4096 {
        return Err(type_error(file, where_, "Expected 1-4096 characters"));
    }
    if command.chars().any(|c| c <= '\u{1f}') {
        return Err(type_error(file, where_, "must not hold control characters"));
    }
    Ok(command)
}

/// The per-harness launch blocks. Hermes takes a launcher only; OpenCode takes a launcher and environment.
fn launch(file: &Path, doc: &Value) -> Result<Vec<(String, HarnessLaunchFile)>, UserConfigError> {
    let Some(harnesses) = doc.get("harnesses") else { return Ok(Vec::new()) };
    let Some(map) = harnesses.as_mapping() else { return Ok(Vec::new()) };
    let mut out = Vec::new();
    for id in LAUNCH_HARNESS_IDS {
        let Some(value) = map.get(id) else { continue };
        let where_ = format!("harnesses.{id}");
        out.push((id.to_string(), launch_block(file, value, &where_, id)?));
    }
    Ok(out)
}
/// Validate one launch mapping. The caller supplies its precise schema path.
fn launch_block(file: &Path, value: &Value, where_: &str, id: &str) -> Result<HarnessLaunchFile, UserConfigError> {
    let Some(block) = value.as_mapping() else { return Err(type_error(file, where_, "Expected object")) };
    for key in block.keys().filter_map(Value::as_str) {
        let allowed = matches!(key, "id" | "of" | "name") && instance_base_of(id).is_some() || key == "command" || (id != "hermes" && key == "env") || (id != "hermes" && id != "opencode" && key == "args");
        if !allowed { return Err(type_error(file, &format!("{where_}.{key}"), "Unrecognized key")); }
    }
    let command = match block.get("command") {
        None | Some(Value::Null) => None,
        Some(value) => Some(launch_command(file, value, &format!("{where_}.command"))?),
    };
    let args = if id == "hermes" || id == "opencode" {
        None
    } else {
        match block.get("args") {
            None | Some(Value::Null) => None,
            Some(Value::Sequence(items)) => {
                if items.len() > 64 { return Err(type_error(file, &format!("{where_}.args"), "Array must contain at most 64 element(s)")); }
                let mut args = Vec::with_capacity(items.len());
                for (index, item) in items.iter().enumerate() {
                    let where_ = format!("{where_}.args.{index}");
                    let arg = string_at(file, item, &where_)?;
                    if arg.chars().count() > 4096 { return Err(type_error(file, &where_, "String must contain at most 4096 character(s)")); }
                    if arg.contains('\0') { return Err(type_error(file, &where_, "must not hold a NUL")); }
                    args.push(arg);
                }
                Some(args)
            }
            Some(_) => return Err(type_error(file, &format!("{where_}.args"), "Expected array")),
        }
    };
    let env = if id == "hermes" {
        None
    } else {
        match block.get("env") {
            None | Some(Value::Null) => None,
            Some(Value::Mapping(items)) => {
                let mut env = EnvMap::default();
                for (name, value) in items {
                    let Some(name) = name.as_str() else { return Err(type_error(file, &format!("{where_}.env"), "Expected string keys")) };
                    let where_ = format!("{where_}.env.{name}");
                    if let Err(message) = valid_harness_env_name(name) { return Err(type_error(file, &where_, message)); }
                    let value = string_at(file, value, &where_)?;
                    if value.chars().count() > 8192 { return Err(type_error(file, &where_, "String must contain at most 8192 character(s)")); }
                    if value.contains('\0') { return Err(type_error(file, &where_, "must not hold a NUL")); }
                    env.0.push((name.to_string(), value));
                }
                Some(env)
            }
            Some(_) => return Err(type_error(file, &format!("{where_}.env"), "Expected object")),
        }
    };
    Ok(HarnessLaunchFile { command, args, env })
}
/// `harnesses.instances`, each an ordinary launch plus its fixed id, base and displayed name.
fn instances(file: &Path, doc: &Value, acp_ids: &[String]) -> Result<Vec<HarnessInstance>, UserConfigError> {
    let Some(harnesses) = doc.get("harnesses") else { return Ok(Vec::new()) };
    let Some(Value::Sequence(items)) = harnesses.get("instances") else {
        return match harnesses.get("instances") {
            None | Some(Value::Null) => Ok(Vec::new()),
            Some(_) => Err(type_error(file, "harnesses.instances", "Expected array")),
        };
    };
    if items.len() > MAX_INSTANCES { return Err(type_error(file, "harnesses.instances", "Array must contain at most 16 element(s)")); }
    let mut out: Vec<HarnessInstance> = Vec::with_capacity(items.len());
    for (index, item) in items.iter().enumerate() {
        let where_ = format!("harnesses.instances.{index}");
        let Some(block) = item.as_mapping() else { return Err(type_error(file, &where_, "Expected object")) };
        for key in block.keys().filter_map(Value::as_str) {
            if !matches!(key, "id" | "of" | "name" | "command" | "args" | "env") {
                return Err(type_error(file, &format!("{where_}.{key}"), "Unrecognized key"));
            }
        }
        let id = string_at(file, block.get("id").unwrap_or(&Value::Null), &format!("{where_}.id"))?.trim().to_string();
        if instance_base_of(&id).is_none() { return Err(type_error(file, &format!("{where_}.id"), "must be the harness it copies, a dash, and a slug (claude-work)")); }
        let of = string_at(file, block.get("of").unwrap_or(&Value::Null), &format!("{where_}.of"))?;
        if !INSTANCE_BASE_IDS.contains(&of.as_str()) { return Err(type_error(file, &format!("{where_}.of"), "must be a harness that takes an instance")); }
        if instance_base_of(&id) != Some(of.as_str()) { return Err(type_error(file, &format!("{where_}.id"), format!("\"{id}\" must start with \"{of}-\", the harness it copies").as_str())); }
        if out.iter().any(|seen| seen.id == id) { return Err(type_error(file, &format!("{where_}.id"), format!("\"{id}\" is already defined").as_str())); }
        if acp_ids.contains(&id) { return Err(type_error(file, &format!("{where_}.id"), format!("\"{id}\" is already an ACP agent's id").as_str())); }
        let name = string_at(file, block.get("name").unwrap_or(&Value::Null), &format!("{where_}.name"))?.trim().to_string();
        if name.is_empty() || name.chars().count() > 48 { return Err(type_error(file, &format!("{where_}.name"), "Expected 1-48 characters")); }
        let launch_block = Value::Mapping(block.clone());
        let launch = crate::user_config::launch_block(file, &launch_block, &where_, &id)?;
        out.push(HarnessInstance { id, of, name, launch });
    }
    Ok(out)
}
/// Read the reference's ACP ids as data, without porting the ACP editor as part of instances.
fn acp_ids(doc: &Value) -> Vec<String> {
    let Some(acp) = doc.get("harnesses").and_then(|harnesses| harnesses.get("acp")) else { return Vec::new() };
    match acp {
        Value::Mapping(map) => map.keys().filter_map(Value::as_str).filter(|id| instance_base_of(id).is_some()).map(str::to_string).collect(),
        Value::Sequence(items) => items.iter().filter_map(|agent| agent.get("id")).filter_map(Value::as_str).filter(|id| instance_base_of(id).is_some()).map(str::to_string).collect(),
        _ => Vec::new(),
    }
}

/// Resolve all launch blocks: `~/` expands in commands and own variables, and a `<ID>_BIN` override wins.
fn launch_settings(config: Option<&UserConfig>, env: &Env, home: &Path) -> Vec<(String, LaunchSetting)> {
    let mut out = Vec::new();
    for id in LAUNCH_HARNESS_IDS {
        let file = config.and_then(|config| config.launch.iter().find(|(name, _)| name == id)).map(|(_, launch)| launch);
        let command = env.get(bin_env_of(id).unwrap_or("")).map(str::trim).filter(|value| !value.is_empty()).map(str::to_string).or_else(|| file.and_then(|launch| launch.command.clone()));
        let args = file.and_then(|launch| launch.args.clone()).unwrap_or_default();
        let own = file.and_then(|launch| launch.env.clone()).unwrap_or_default();
        if command.is_none() && args.is_empty() && own.is_empty() {
            continue;
        }
        let command = command.map(|command| crate::platform::expand_home(&command, home).to_string_lossy().to_string());
        let env = own.0.into_iter().map(|(name, value)| (name, crate::platform::expand_home(&value, home).to_string_lossy().to_string())).collect();
        out.push((id.to_string(), LaunchSetting { command, args, env }));
    }
    out
}
/// Resolve every built-in and instance launch. An instance's command, not its arguments
/// or variables, falls back to its base's effective command.
pub fn all_launch_settings(config: Option<&UserConfig>, env: &Env, home: &Path) -> Vec<(String, LaunchSetting)> {
    let mut out = launch_settings(config, env, home);
    for entry in config.map(|config| &config.instances).into_iter().flatten() {
        let base = config.and_then(|config| config.launch.iter().find(|(id, _)| id == &entry.of)).map(|(_, launch)| launch);
        let command = entry.launch.command.clone().or_else(|| env.get(bin_env_of(&entry.of).unwrap_or("")).map(str::trim).filter(|value| !value.is_empty()).map(str::to_string))
            .or_else(|| base.and_then(|launch| launch.command.clone()));
        let args = entry.launch.args.clone().unwrap_or_default();
        let own = entry.launch.env.clone().unwrap_or_default();
        if command.is_none() && args.is_empty() && own.is_empty() { continue; }
        let command = command.map(|command| crate::platform::expand_home(&command, home).to_string_lossy().to_string());
        let env = own.0.into_iter().map(|(name, value)| (name, crate::platform::expand_home(&value, home).to_string_lossy().to_string())).collect();
        out.push((entry.id.clone(), LaunchSetting { command, args, env }));
    }
    out
}

/// A block from a settings patch: strings stay strings, and env remains ordered. The strictness checks above run after a save too.
fn launch_patch(value: &serde_json::Value, stored: Vec<(String, HarnessLaunchFile)>, instances: &[&str]) -> Result<Vec<(String, HarnessLaunchFile)>, String> {
    let Some(items) = value.as_array() else { return Err("harnessLaunch: must be a list".to_string()) };
    if items.len() > 24 {
        return Err("harnessLaunch: at most 24 entries".to_string());
    }
    let allowed: std::collections::HashSet<&str> = LAUNCH_HARNESS_IDS.into_iter().chain(instances.iter().copied()).collect();
    let mut out = stored;
    for entry in items {
        let Some(entry) = entry.as_object() else { return Err("harnessLaunch: each entry must be an object".to_string()) };
        if entry.keys().any(|key| !matches!(key.as_str(), "id" | "command" | "args" | "env")) {
            return Err("harnessLaunch: unrecognized key".to_string());
        }
        let Some(id) = entry.get("id").and_then(serde_json::Value::as_str).map(str::trim).filter(|id| allowed.contains(id)) else {
            return Err(format!("harnessLaunch: {} is not a harness that takes a launch", entry.get("id").and_then(serde_json::Value::as_str).unwrap_or("")));
        };
        let command = match entry.get("command") {
            None | Some(serde_json::Value::Null) => None,
            Some(serde_json::Value::String(command)) => {
                let command = command.trim();
                if command.chars().any(|c| c <= '\u{1f}') { return Err(format!("harnesses.{id}.command: must not hold control characters")) }
                if command.chars().count() > 4096 { return Err(format!("harnesses.{id}.command: at most 4096 characters")) }
                if command.is_empty() { None } else { Some(command.to_string()) }
            }
            Some(_) => return Err(format!("harnesses.{id}.command: must be a string")),
        };
        let args = match entry.get("args") {
            None | Some(serde_json::Value::Null) => Vec::new(),
            Some(serde_json::Value::Array(items)) => {
                if items.len() > 64 { return Err(format!("harnesses.{id}.args: at most 64 arguments")) }
                let mut args = Vec::with_capacity(items.len());
                for item in items {
                    let Some(arg) = item.as_str().filter(|arg| arg.chars().count() <= 4096 && !arg.contains('\0')) else { return Err(format!("harnesses.{id}.args: each argument is a string up to 4096 characters, without NUL")) };
                    args.push(arg.to_string());
                }
                args
            }
            Some(_) => return Err(format!("harnesses.{id}.args: must be a list of strings")),
        };
        let stored_env = out.iter().find(|(name, _)| name == id).and_then(|(_, launch)| launch.env.clone()).unwrap_or_default();
        let mut env = Vec::new();
        if let Some(values) = entry.get("env") {
            let Some(values) = values.as_object() else { return Err(format!("harnesses.{id}.env: must be an object")) };
            for (name, value) in values {
                if let Err(message) = valid_harness_env_name(name) { return Err(format!("harnesses.{id}.env.{name}: {message}")) }
                let Some(value) = value.as_str().filter(|value| value.chars().count() <= 8192 && !value.contains('\0')) else { return Err(format!("harnesses.{id}.env.{name}: must be a string up to 8192 characters, without NUL")) };
                let kept = if value.is_empty() { stored_env.iter().find(|(stored, _)| stored == name).map(|(_, value)| value.clone()).unwrap_or_default() } else { value.to_string() };
                if !kept.is_empty() { env.push((name.clone(), kept)); }
            }
        }
        let launch = HarnessLaunchFile { command, args: (args.len() > 0 && id != "hermes" && id != "opencode").then_some(args), env: (env.len() > 0 && id != "hermes").then_some(EnvMap(env)) };
        if let Some(existing) = out.iter_mut().find(|(name, _)| name == id) {
            existing.1 = launch;
        } else {
            out.push((id.to_string(), launch));
        }
    }
    Ok(out)
}

/// Render just the launch members of `harnesses:`; acp and instances are someone else's to preserve.
pub fn launch_yaml(launch: &[(String, HarnessLaunchFile)]) -> Result<serde_json::Value, String> {
    let mut harnesses = serde_json::Map::new();
    for (id, file) in launch {
        if file.command.is_none() && file.args.is_none() && file.env.is_none() { continue; }
        harnesses.insert(id.clone(), serde_json::to_value(file).map_err(|error| error.to_string())?);
    }
    Ok(serde_json::Value::Object(harnesses))
}

/// The whole instance list in a Settings patch: a matching id and base keeps its launch,
/// an omitted id drops both. The launch patch in the same save is applied afterwards.
pub fn instance_entries_patch(value: &serde_json::Value, stored: &UserConfig, acp_ids: &[String]) -> Result<Vec<HarnessInstance>, String> {
    let Some(items) = value.as_array() else { return Err("harnessInstances: must be a list".to_string()) };
    if items.len() > MAX_INSTANCES { return Err("harnessInstances: at most 16 entries".to_string()) }
    let mut out: Vec<HarnessInstance> = Vec::with_capacity(items.len());
    for item in items {
        let Some(entry) = item.as_object() else { return Err("harnessInstances: each entry must be an object".to_string()) };
        if entry.keys().any(|key| !matches!(key.as_str(), "id" | "of" | "name")) { return Err("harnessInstances: unrecognized key".to_string()) }
        let id = entry.get("id").and_then(serde_json::Value::as_str).map(str::trim).unwrap_or("").to_string();
        if instance_base_of(&id).is_none() { return Err("harnessInstances: id must be the harness it copies, a dash, and a slug".to_string()) }
        let of = entry.get("of").and_then(serde_json::Value::as_str).unwrap_or("").to_string();
        if !INSTANCE_BASE_IDS.contains(&of.as_str()) { return Err("harnessInstances: of must name a harness that takes an instance".to_string()) }
        if instance_base_of(&id) != Some(of.as_str()) { return Err(format!("\"{id}\" must start with \"{of}-\", the harness it copies")) }
        if out.iter().any(|seen| seen.id == id) { return Err("Two instances have the same id".to_string()) }
        if acp_ids.contains(&id) { return Err(format!("\"{id}\" is already an ACP agent's id")) }
        let name = entry.get("name").and_then(serde_json::Value::as_str).map(str::trim).unwrap_or("").to_string();
        if name.is_empty() || name.chars().count() > 48 { return Err("harnessInstances: name must contain 1-48 characters".to_string()) }
        let launch = stored.instances.iter().find(|old| old.id == id && old.of == of).map(|old| old.launch.clone()).unwrap_or_default();
        out.push(HarnessInstance { id, of, name, launch });
    }
    Ok(out)
}

/// A reference ACP id read from either the current list form or the older map this crate reads.
pub fn reference_acp_ids(doc: &Value) -> Vec<String> { acp_ids(doc) }
/// Apply built-in and instance launches to their existing entries. Only the ids supplied change.
pub fn launch_entries_patch(value: &serde_json::Value, stored: &UserConfig) -> Result<Vec<(String, HarnessLaunchFile)>, String> {
    let stored_launch = stored.launch.iter().filter(|(id, _)| LAUNCH_HARNESS_IDS.contains(&id.as_str())).cloned().chain(stored.instances.iter().map(|entry| (entry.id.clone(), entry.launch.clone()))).collect();
    launch_patch(value, stored_launch, &stored.instances.iter().map(|entry| entry.id.as_str()).collect::<Vec<_>>())
}
/// The launch rows Settings exposes. No environment values are included.
pub fn launch_settings_values(config: &UserConfig, env: &Env) -> Vec<serde_json::Value> {
    LAUNCH_HARNESS_IDS.iter().map(|id| {
        let file = config.launch.iter().find(|(name, _)| name == id).map(|(_, launch)| launch);
        serde_json::json!({
            "id": id,
            "command": file.and_then(|launch| launch.command.clone()).unwrap_or_default(),
            "args": file.and_then(|launch| launch.args.clone()).unwrap_or_default(),
            "envNames": file.and_then(|launch| launch.env.as_ref()).map(|env| env.iter().map(|(name, _)| name.clone()).collect::<Vec<_>>()).unwrap_or_default(),
            "commandFromEnv": env.contains(bin_env_of(id).unwrap_or("")).then(|| bin_env_of(id).unwrap_or("")),
            "takesArgs": *id != "hermes" && *id != "opencode",
            "takesEnv": *id != "hermes",
        })
    }).collect::<Vec<_>>()
    .into_iter().chain(config.instances.iter().map(|entry| {
        let launch = &entry.launch;
        serde_json::json!({
            "id": entry.id,
            "command": launch.command.clone().unwrap_or_default(),
            "args": launch.args.clone().unwrap_or_default(),
            "envNames": launch.env.as_ref().map(|env| env.iter().map(|(name, _)| name.clone()).collect::<Vec<_>>()).unwrap_or_default(),
            "commandFromEnv": null,
            "takesArgs": true,
            "takesEnv": true,
        })
    })).collect()
}
/// `harnesses.acp`: the reference's list of agents, each a harness of its own.
fn acp_agents(file: &Path, doc: &Value) -> Result<Vec<AcpAgentDef>, UserConfigError> {
    let Some(harnesses) = doc.get("harnesses") else { return Ok(Vec::new()) };
    let Some(acp) = harnesses.get("acp") else { return Ok(Vec::new()) };
    let Some(items) = acp.as_sequence() else {
        return match harnesses.get("acp") {
            None | Some(Value::Null) => Ok(Vec::new()),
            Some(_) => Err(type_error(file, "harnesses.acp", "Expected array")),
        };
    };
    if items.len() > MAX_ACP_AGENTS { return Err(type_error(file, "harnesses.acp", "Array must contain at most 16 element(s)")); }
    let mut out: Vec<AcpAgentDef> = Vec::with_capacity(items.len());
    for (index, item) in items.iter().enumerate() {
        let where_ = format!("harnesses.acp.{index}");
        let Some(block) = item.as_mapping() else { return Err(type_error(file, &where_, "Expected object")) };
        for key in block.keys().filter_map(Value::as_str) {
            if !matches!(key, "id" | "name" | "command" | "args" | "env" | "auth_method") {
                return Err(type_error(file, &format!("{where_}.{key}"), "Unrecognized key"));
            }
        }
        let id = string_at(file, block.get("id").unwrap_or(&Value::Null), &format!("{where_}.id"))?.trim().to_string();
        if !is_acp_agent_id(&id) { return Err(type_error(file, &format!("{where_}.id"), "must be a slug: lowercase letters, digits, or '-', at most 32 characters, starting with a letter or digit")); }
        if BUILT_IN_HARNESS_IDS.contains(&id.as_str()) { return Err(type_error(file, &format!("{where_}.id"), format!("\"{id}\" is one of awui's own harness ids").as_str())); }
        if out.iter().any(|seen| seen.id == id) { return Err(type_error(file, &format!("{where_}.id"), format!("\"{id}\" is already defined").as_str())); }
        let name = match block.get("name") {
            None | Some(Value::Null) => None,
            Some(value) => {
                let name = string_at(file, value, &format!("{where_}.name"))?.trim().to_string();
                if name.is_empty() || name.chars().count() > 64 { return Err(type_error(file, &format!("{where_}.name"), "Expected 1-64 characters")); }
                Some(name)
            }
        };
        let command = launch_command(file, block.get("command").unwrap_or(&Value::Null), &format!("{where_}.command"))?;
        let args = match block.get("args") {
            None | Some(Value::Null) => Vec::new(),
            Some(Value::Sequence(args)) => {
                if args.len() > 64 { return Err(type_error(file, &format!("{where_}.args"), "Array must contain at most 64 element(s)")); }
                args.iter().enumerate().map(|(index, arg)| {
                    let where_ = format!("{where_}.args.{index}");
                    let arg = string_at(file, arg, &where_)?;
                    if arg.chars().count() > 4096 { return Err(type_error(file, &where_, "String must contain at most 4096 character(s)")); }
                    if arg.contains('\0') { return Err(type_error(file, &where_, "must not hold a NUL")); }
                    Ok(arg)
                }).collect::<Result<Vec<_>, _>>()?
            }
            Some(_) => return Err(type_error(file, &format!("{where_}.args"), "Expected array")),
        };
        let env = match block.get("env") {
            None | Some(Value::Null) => Vec::new(),
            Some(Value::Mapping(entries)) => {
                let mut env: Vec<(String, String)> = Vec::with_capacity(entries.len());
                for (name, value) in entries {
                    let Some(name) = name.as_str() else { return Err(type_error(file, &format!("{where_}.env"), "Expected string keys")) };
                    let where_ = format!("{where_}.env.{name}");
                    if let Err(message) = valid_harness_env_name(name) { return Err(type_error(file, &where_, message)); }
                    let value = string_at(file, value, &where_)?;
                    if value.chars().count() > 8192 { return Err(type_error(file, &where_, "String must contain at most 8192 character(s)")); }
                    if value.contains('\0') { return Err(type_error(file, &where_, "must not hold a NUL")); }
                    env.push((name.to_string(), value));
                }
                env
            }
            Some(_) => return Err(type_error(file, &format!("{where_}.env"), "Expected object")),
        };
        let auth_method = match block.get("auth_method") {
            None | Some(Value::Null) => None,
            Some(value) => {
                let method = string_at(file, value, &format!("{where_}.auth_method"))?.trim().to_string();
                if method.is_empty() || method.chars().count() > 128 { return Err(type_error(file, &format!("{where_}.auth_method"), "Expected 1-128 characters")); }
                Some(method)
            }
        };
        out.push(AcpAgentDef { id, name, command, args, env, auth_method });
    }
    Ok(out)
}

/// Serialize an ACP entry in config.yml's spelling, without JSON-only authMethod leaking through.
pub fn acp_agent_json(agent: &AcpAgentDef) -> serde_json::Value {
    let mut row=serde_json::Map::new();row.insert("id".into(),agent.id.clone().into());
    if let Some(name)=agent.name.as_ref().filter(|name|!name.is_empty()){row.insert("name".into(),name.clone().into());}
    row.insert("command".into(),agent.command.clone().into());
    if !agent.args.is_empty(){row.insert("args".into(),agent.args.clone().into());}
    if !agent.env.is_empty(){row.insert("env".into(),agent.env.iter().map(|(name,value)|(name.clone(),serde_json::Value::String(value.clone()))).collect::<serde_json::Map<_,_>>().into());}
    if let Some(method)=agent.auth_method.as_ref().filter(|method|!method.is_empty()){row.insert("auth_method".into(),method.clone().into());}
    serde_json::Value::Object(row)
}

/// A whole ACP list from the dialog. An empty env value keeps the existing secret,
/// never returns one. Full schema validation also runs over the final YAML before writing.
pub fn acp_entries_patch(value:&serde_json::Value,existing:&UserConfig) -> Result<Vec<AcpAgentDef>,String> {
    let Some(items)=value.as_array().filter(|items|items.len()<=MAX_ACP_AGENTS)else{return Err("acpAgents: at most 16 entries are accepted".into())};
    let mut out=Vec::new();
    for entry in items {
        let Some(entry)=entry.as_object()else{return Err("acpAgents: every entry must be an object".into())};
        if entry.keys().any(|key|!matches!(key.as_str(),"id"|"name"|"command"|"args"|"env"|"authMethod")){return Err("acpAgents: unrecognized key".into())}
        let Some(id)=entry.get("id").and_then(serde_json::Value::as_str).filter(|id|is_acp_agent_id(id)&&!BUILT_IN_HARNESS_IDS.contains(id))else{return Err("acpAgents: an id is a lowercase slug, at most 32 characters".into())};
        if out.iter().any(|seen:&AcpAgentDef|seen.id==id){return Err(format!("acpAgents: \"{id}\" is already defined"))}
        let Some(command)=entry.get("command").and_then(serde_json::Value::as_str).map(str::trim).filter(|command|!command.is_empty()&&command.len()<=4096&&!command.chars().any(|c|c<=' '))else{return Err("acpAgents.command: must be 1-4096 characters without control characters".into())};
        let name=match entry.get("name"){None|Some(serde_json::Value::Null)=>None,Some(serde_json::Value::String(name))=>{let name=name.trim();if name.is_empty()||name.chars().count()>64{return Err("acpAgents.name: must be 1-64 characters".into())}Some(name.to_string())},_=>return Err("acpAgents.name: must be a string".into())};
        let args=entry.get("args").and_then(serde_json::Value::as_array).map(|args|args.iter().map(|arg|arg.as_str().filter(|arg|arg.chars().count()<=4096&&!arg.contains('\0')).map(str::to_string).ok_or("acpAgents.args: every argument is a string at most 4096 characters".to_string())).collect::<Result<Vec<_>,_>>()).transpose()?.unwrap_or_default();
        if args.len()>64{return Err("acpAgents.args: at most 64 arguments".into())}
        let mut env=Vec::new();let before=existing.acp_agents.iter().find(|before|before.id==id);
        if let Some(values)=entry.get("env"){
            let Some(values)=values.as_object().filter(|values|values.len()<=64)else{return Err("acpAgents.env: at most 64 variables".into())};
            for (key,value) in values{
                if let Err(message)=valid_harness_env_name(key){return Err(format!("acpAgents.env.{key}: {message}"))}
                let Some(value)=value.as_str().filter(|value|value.chars().count()<=8192&&!value.contains('\0'))else{return Err(format!("acpAgents.env.{key}: must be a string up to 8192 characters"))};
                let kept=if value.is_empty(){before.and_then(|before|before.env.iter().find(|(name,_)|name==key).map(|(_,value)|value.clone())).unwrap_or_default()}else{value.to_string()};
                if !kept.is_empty(){env.push((key.clone(),kept))}
            }
        }
        let auth_method=match entry.get("authMethod"){None|Some(serde_json::Value::Null)=>None,Some(serde_json::Value::String(method))=>{let method=method.trim();if method.is_empty()||method.chars().count()>128{return Err("acpAgents.authMethod: must be 1-128 characters".into())}Some(method.to_string())},_=>return Err("acpAgents.authMethod: must be a string or null".into())};
        out.push(AcpAgentDef{id:id.to_string(),name,command:command.to_string(),args,env,auth_method});
    }
    Ok(out)
}

/// An ACP agent's id: `^[a-z0-9][a-z0-9-]{0,31}$`, the reference's schema.
pub fn is_acp_agent_id(id: &str) -> bool {
    let mut bytes = id.bytes();
    !id.is_empty()
        && id.len() <= 32
        && matches!(bytes.next(), Some(first) if first.is_ascii_lowercase() || first.is_ascii_digit())
        && bytes.all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}


/// Every resolved ACP agent: `~/` expands in the command (as the reference does; arguments and
/// values are passed as written), and an omitted name falls back to the id. Nothing else is
/// inferred, because the agent's own config is not awui's to read; a value is never echoed back.
pub fn acp_agents_resolved(config: Option<&UserConfig>, home: &Path) -> Vec<AcpAgentDef> {
    config.into_iter().flat_map(|config| &config.acp_agents).map(|agent| AcpAgentDef {
        id: agent.id.clone(),
        name: Some(agent.name.clone().unwrap_or_else(|| agent.id.clone())),
        command: crate::platform::expand_home(&agent.command, home).to_string_lossy().to_string(),
        args: agent.args.clone(),
        env: agent.env.clone(),
        auth_method: agent.auth_method.clone(),
    }).collect()
}

/// A harness id as `models:` and the agent list spell it: lowercase, digits, dashes.
pub fn is_harness_id(id: &str) -> bool {
    let mut bytes = id.bytes();
    matches!(bytes.next(), Some(first) if first.is_ascii_lowercase() || first.is_ascii_digit())
        && bytes.all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
        && id.len() <= 64
}

/// A model key as the pickers write it: `provider/id`, no spaces.
pub fn is_model_key(value: &str) -> bool {
    let value = value.trim();
    if value.chars().count() < 3 || value.chars().count() > 256 {
        return false;
    }
    match value.split_once('/') {
        Some((provider, rest)) => {
            !provider.is_empty()
                && !provider.contains('/')
                && !provider.chars().any(char::is_whitespace)
                && !rest.is_empty()
                && !rest.chars().any(char::is_whitespace)
        }
        None => false,
    }
}

fn model_keys_at(
    file: &Path,
    block: &Value,
    key: &str,
    max: usize,
    where_: &str,
) -> Result<Vec<String>, UserConfigError> {
    match block.get(key) {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::Sequence(items)) => {
            if items.len() > max {
                return Err(type_error(file, where_, &format!("{key}: at most {max} models")));
            }
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                let Some(text) = item.as_str() else {
                    return Err(type_error(file, where_, &format!("{key} must be a list of strings")));
                };
                if !is_model_key(text) {
                    return Err(type_error(file, where_, &format!("{key}: a model key is provider/id")));
                }
                out.push(text.trim().to_string());
            }
            Ok(out)
        }
        Some(_) => Err(type_error(file, where_, &format!("{key} must be a list"))),
    }
}

/// `models.<harness>`: favorites, hidden, and models added by key.
fn models(file: &Path, doc: &Value) -> Result<std::collections::BTreeMap<String, ModelPrefs>, UserConfigError> {
    let Some(value) = doc.get("models") else {
        return Ok(Default::default());
    };
    if value.is_null() {
        return Ok(Default::default());
    }
    let Some(map) = value.as_mapping() else {
        return Err(type_error(file, "models", "Expected object"));
    };
    let mut out = std::collections::BTreeMap::new();
    for (key, value) in map {
        let Some(id) = key.as_str() else {
            return Err(type_error(file, "models", "Expected harness ids as keys"));
        };
        if !is_harness_id(id) {
            return Err(type_error(file, "models", &format!("{id}: is not a harness id")));
        }
        let Some(block) = value.as_mapping() else {
            return Err(type_error(file, "models", "Expected an object per harness"));
        };
        let block = Value::Mapping(block.clone());
        let where_ = format!("models.{id}");
        let mut prefs = ModelPrefs {
            favorites: model_keys_at(file, &block, "favorites", 32, &where_)?,
            hidden: model_keys_at(file, &block, "hidden", 500, &where_)?,
            custom: Vec::new(),
        };
        match block.get("custom") {
            None | Some(Value::Null) => {}
            Some(Value::Sequence(items)) => {
                if items.len() > 64 {
                    return Err(type_error(file, &where_, "custom: at most 64 models"));
                }
                for item in items {
                    let Some(entry) = item.as_mapping() else {
                        return Err(type_error(file, &where_, "custom must be a list of objects"));
                    };
                    let Some(key) = entry.get("key").and_then(Value::as_str).filter(|k| is_model_key(k)) else {
                        return Err(type_error(file, &where_, "custom: each model needs a provider/id key"));
                    };
                    let name = match entry.get("name") {
                        None | Some(Value::Null) => None,
                        Some(Value::String(name)) if (1..=96).contains(&name.trim().chars().count()) => {
                            Some(name.trim().to_string())
                        }
                        Some(_) => return Err(type_error(file, &where_, "custom: a name is 1-96 characters")),
                    };
                    prefs.custom.push(CustomModel {
                        key: key.trim().to_string(),
                        name,
                    });
                }
            }
            Some(_) => return Err(type_error(file, &where_, "custom must be a list")),
        }
        if !(prefs.favorites.is_empty() && prefs.hidden.is_empty() && prefs.custom.is_empty()) {
            out.insert(id.to_string(), prefs);
        }
    }
    Ok(out)
}

/// `agent_profiles`: the shared harness/model/thinking/mode bundles, names unique.
fn agent_profiles(file: &Path, doc: &Value) -> Result<Vec<AgentProfile>, UserConfigError> {
    let Some(value) = doc.get("agent_profiles") else {
        return Ok(Vec::new());
    };
    if value.is_null() {
        return Ok(Vec::new());
    }
    let Some(list) = value.as_sequence() else {
        return Err(type_error(file, "agent_profiles", "Expected array"));
    };
    if list.len() > 64 {
        return Err(type_error(file, "agent_profiles", "at most 64 profiles"));
    }
    let mut out: Vec<AgentProfile> = Vec::with_capacity(list.len());
    for item in list {
        let Some(entry) = item.as_mapping() else {
            return Err(type_error(file, "agent_profiles", "Expected an object per profile"));
        };
        let required = |key: &str, max: usize| -> Result<String, UserConfigError> {
            match entry.get(key).and_then(Value::as_str).map(str::trim) {
                Some(text) if !text.is_empty() && text.chars().count() <= max => Ok(text.to_string()),
                _ => Err(type_error(file, "agent_profiles", &format!("{key} is 1-{max} characters"))),
            }
        };
        let optional = |key: &str, max: usize| -> Result<Option<String>, UserConfigError> {
            match entry.get(key) {
                None | Some(Value::Null) => Ok(None),
                Some(Value::String(text)) if !text.trim().is_empty() && text.trim().chars().count() <= max => {
                    Ok(Some(text.trim().to_string()))
                }
                Some(_) => Err(type_error(file, "agent_profiles", &format!("{key} is 1-{max} characters"))),
            }
        };
        let profile = AgentProfile {
            name: required("name", 64)?,
            harness: required("harness", 64)?,
            model: optional("model", 512)?,
            thinking: optional("thinking", 64)?,
            permission_mode: optional("permission_mode", 64)?,
            note: optional("note", 200)?,
        };
        if out.iter().any(|seen| seen.name.to_lowercase() == profile.name.to_lowercase()) {
            return Err(type_error(
                file,
                "agent_profiles",
                &format!("\"{}\" is already defined", profile.name),
            ));
        }
        out.push(profile);
    }
    Ok(out)
}

pub(crate) const NORMALIZER_BACKENDS: [&str; 7] = ["chat", "agent", "openai-api", "local-clef-flash", "command-code-jev", "jev", "workers-ai-clef-flash"];

/// Dictation settings with defaults. The key is server-side and has no debug representation.
#[derive(Clone, Default, PartialEq, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct VoiceFileConfig {
    pub provider: Option<awui_api::VoiceProvider>,
    pub endpoint: String,
    pub model: String,
    pub speak_model: String,
    pub speak_voice: Option<String>,
    pub whisper_model: String,
    pub language: Option<String>,
    pub shortcut_mode: awui_api::VoiceMode,
    pub api_key: String,
}

impl std::fmt::Debug for VoiceFileConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VoiceFileConfig").finish_non_exhaustive()
    }
}

pub fn valid_voice_language(text: &str) -> bool {
    let (language, region) = text.split_once('-').map_or((text, None), |(language, tag)| (language, Some(tag)));
    (2..=3).contains(&language.len()) && language.bytes().all(|byte| byte.is_ascii_lowercase())
        && region.is_none_or(|tag| (2..=8).contains(&tag.len()) && tag.bytes().all(|byte| byte.is_ascii_alphanumeric()))
        || text == "auto"
}

pub fn valid_voice_text(field: &str, text: &str) -> bool {
    let units = text.encode_utf16().count();
    match field {
        "endpoint" => units <= 2048 && (text.is_empty() || url::Url::parse(text).is_ok_and(|url| {
            let lower = text.to_ascii_lowercase();
            (lower.starts_with("http://") || lower.starts_with("https://"))
                && url.username().is_empty() && url.password().is_none()
                && url.query().is_none() && url.fragment().is_none()
        })),
        "model" | "speak_model" | "speak_voice" => units <= 128,
        "whisper_model" => units <= 4096,
        "language" => valid_voice_language(text),
        "api_key" => units <= 512 && text.bytes().all(|byte| byte.is_ascii_graphic()),
        _ => false,
    }
}

fn voice_config(file: &Path, doc: &Value) -> Result<Option<VoiceFileConfig>, UserConfigError> {
    let Some(value) = doc.get("voice") else { return Ok(None); };
    let mut voice: VoiceFileConfig = serde_norway::from_value(value.clone())
        .map_err(|_| type_error(file, "voice", "Invalid voice settings"))?;
    for (field, value) in [
        ("endpoint", &mut voice.endpoint),
        ("model", &mut voice.model),
        ("speak_model", &mut voice.speak_model),
        ("whisper_model", &mut voice.whisper_model),
        ("api_key", &mut voice.api_key),
    ].into_iter().chain(voice.language.as_mut().map(|language| ("language", language)))
        .chain(voice.speak_voice.as_mut().map(|speak_voice| ("speak_voice", speak_voice))) {
        *value = value.trim().to_string();
        if !valid_voice_text(field, value) {
            return Err(type_error(file, "voice", &format!("{field}: Invalid voice setting")));
        }
    }
    Ok(Some(voice))
}

/// `normalizer:`: the tool-card normalizer's block, checked against the schema's types.
fn normalizer(file: &Path, doc: &Value) -> Result<Option<NormalizerFileConfig>, UserConfigError> {
    let Some(value) = doc.get("normalizer") else {
        return Ok(None);
    };
    if value.is_null() {
        return Ok(None);
    }
    let Some(block) = value.as_mapping() else {
        return Err(type_error(file, "normalizer", "Expected object"));
    };
    let mut out = NormalizerFileConfig::default();
    let flag = |key: &str| -> Result<Option<bool>, UserConfigError> {
        match block.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::Bool(flag)) => Ok(Some(*flag)),
            Some(_) => Err(type_error(file, "normalizer", &format!("{key}: Expected boolean"))),
        }
    };
    let text = |key: &str, max: usize| -> Result<Option<String>, UserConfigError> {
        match block.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::String(text)) if text.chars().count() <= max => Ok(Some(text.clone())),
            Some(_) => Err(type_error(file, "normalizer", &format!("{key}: Expected string (at most {max} characters)"))),
        }
    };
    let probability = |key: &str| -> Result<Option<f64>, UserConfigError> {
        match block.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::Number(number)) => match number.as_f64().filter(|value| (0.05..=1.0).contains(value)) {
                Some(value) => Ok(Some(value)),
                None => Err(type_error(file, "normalizer", &format!("{key}: must be between 0.05 and 1"))),
            },
            Some(_) => Err(type_error(file, "normalizer", &format!("{key}: Expected number"))),
        }
    };
    out.enabled = flag("enabled")?;
    match text("backend", 64)? {
        Some(backend) if NORMALIZER_BACKENDS.contains(&backend.as_str()) => out.backend = Some(backend),
        Some(_) => return Err(type_error(file, "normalizer", "backend: is not a backend this server knows")),
        None => {}
    }
    out.endpoint = text("endpoint", 2048)?;
    out.jev_base_url = text("jev_base_url", 2048)?;
    out.jev_model = text("jev_model", 128)?;
    out.jev_api_key = text("jev_api_key", 512)?;
    out.command_code_api_key = text("command_code_api_key", 512)?;
    out.cloudflare_account_id = text("cloudflare_account_id", 128)?;
    out.cloudflare_api_token = text("cloudflare_api_token", 512)?;
    out.min_choice_probability = probability("min_choice_probability")?;
    out.min_noul = probability("min_noul")?;
    out.decision_model = text("decision_model", 128)?;
    out.agent_harness = text("agent_harness", 64)?;
    out.agent_model = text("agent_model", 256)?;
    out.api_base_url = text("api_base_url", 2048)?;
    out.api_model = text("api_model", 256)?;
    out.api_key = text("api_key", 512)?;
    out.live_progress = flag("live_progress")?;
    out.requests_per_hour = match block.get("requests_per_hour") {
        None | Some(Value::Null) => None,
        Some(Value::Number(number)) => match number.as_u64().filter(|value| (1..=500).contains(value)) {
            Some(value) => Some(value as u32),
            None => return Err(type_error(file, "normalizer", "requests_per_hour: must be 1-500")),
        },
        Some(_) => return Err(type_error(file, "normalizer", "requests_per_hour: Expected number")),
    };
    out.cache = flag("cache")?;
    out.timeout_ms = match block.get("timeout_ms") {
        None | Some(Value::Null) => None,
        Some(Value::Number(number)) => match number.as_i64().filter(|value| (100..=5000).contains(value)) {
            Some(value) => Some(value),
            None => return Err(type_error(file, "normalizer", "timeout_ms: must be 100-5000")),
        },
        Some(_) => return Err(type_error(file, "normalizer", "timeout_ms: Expected number")),
    };
    out.allow_free_text = flag("allow_free_text")?;
    Ok(Some(out))
}

/// `memory:`: the memory book's block, off unless `enabled: true`.
fn memory(file: &Path, doc: &Value) -> Result<Option<MemoryFileConfig>, UserConfigError> {
    let Some(value) = doc.get("memory") else { return Ok(None) };
    if value.is_null() {
        return Ok(None);
    }
    let Some(block) = value.as_mapping() else {
        return Err(type_error(file, "memory", "Expected object"));
    };
    if block.keys().any(|key| !matches!(key.as_str(), Some("enabled" | "dir" | "web" | "capture"))) {
        return Err(type_error(file, "memory", "Unrecognized key: use enabled, dir, web and capture"));
    }
    let mut out = MemoryFileConfig::default();
    match block.get(Value::String("enabled".to_string())) {
        None | Some(Value::Null) => {}
        Some(Value::Bool(flag)) => out.enabled = Some(*flag),
        Some(_) => return Err(type_error(file, "memory", "enabled: Expected boolean")),
    }
    match block.get(Value::String("dir".to_string())) {
        None | Some(Value::Null) => {}
        Some(Value::String(text)) if text.chars().count() <= 2048 => out.dir = Some(text.trim().to_string()),
        Some(Value::String(_)) => return Err(type_error(file, "memory", "dir: Expected string (at most 2048 characters)")),
        Some(_) => return Err(type_error(file, "memory", "dir: Expected string")),
    }
    out.web = memory_web(file, block.get(Value::String("web".to_string())))?;
    out.capture = memory_capture(file, block.get(Value::String("capture".to_string())))?;
    Ok(Some(out))
}

fn memory_web(file: &Path, value: Option<&Value>) -> Result<Option<MemoryWebFileConfig>, UserConfigError> {
    let Some(value) = value else { return Ok(None) };
    if value.is_null() { return Ok(None); }
    let Some(block) = value.as_mapping() else { return Err(type_error(file, "memory.web", "Expected object")) };
    if block.keys().any(|key| !matches!(key.as_str(), Some("enabled" | "harnesses"))) {
        return Err(type_error(file, "memory.web", "Unrecognized key: use enabled and harnesses"));
    }
    let mut out = MemoryWebFileConfig::default();
    match block.get(Value::String("enabled".to_string())) {
        None | Some(Value::Null) => {}
        Some(Value::Bool(flag)) => out.enabled = Some(*flag),
        Some(_) => return Err(type_error(file, "memory.web", "enabled: Expected boolean")),
    }
    match block.get(Value::String("harnesses".to_string())) {
        None | Some(Value::Null) => {}
        Some(Value::Mapping(table)) => {
            if table.len() > 64 { return Err(type_error(file, "memory.web", "harnesses: at most 64 harness overrides")); }
            for (key, choice) in table {
                let Some(id) = key.as_str() else { return Err(type_error(file, "memory.web", "harnesses: keys are harness ids")) };
                if !valid_harness_ref(id) { return Err(type_error(file, "memory.web", "harnesses: must be a harness id")); }
                let Some(choice) = choice.as_str().filter(|choice| matches!(*choice, "auto" | "on" | "off")) else {
                    return Err(type_error(file, "memory.web", "harnesses: choice must be auto, on, or off"));
                };
                out.harnesses.insert(id.to_string(), choice.to_string());
            }
        }
        Some(_) => return Err(type_error(file, "memory.web", "harnesses: Expected object")),
    }
    Ok(Some(out))
}

/// The harness-id shape settings accept (`harnessRefSchema`): lowercase letters, digits and dashes, 1-64.
pub fn valid_harness_ref(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.starts_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit()) && id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

fn memory_capture(file: &Path, value: Option<&Value>) -> Result<Option<MemoryCaptureFileConfig>, UserConfigError> {
    let Some(value) = value else { return Ok(None) };
    if value.is_null() { return Ok(None); }
    let Some(block) = value.as_mapping() else { return Err(type_error(file, "memory.capture", "Expected object")) };
    if block.keys().any(|key| !matches!(key.as_str(), Some("enabled" | "model" | "base_url" | "api_key_env" | "api_key" | "max_per_hour" | "ttl_days"))) {
        return Err(type_error(file, "memory.capture", "Unrecognized key"));
    }
    let mut out = MemoryCaptureFileConfig::default();
    match block.get(Value::String("enabled".to_string())) {
        None | Some(Value::Null) => {}
        Some(Value::Bool(flag)) => out.enabled = Some(*flag),
        Some(_) => return Err(type_error(file, "memory.capture", "enabled: Expected boolean")),
    }
    let text = |key: &str, max: usize, trim: bool| -> Result<Option<String>, UserConfigError> {
        match block.get(Value::String(key.to_string())) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::String(value)) if value.chars().count() <= max => Ok(Some(if trim { value.trim().to_string() } else { value.clone() })),
            Some(Value::String(_)) => Err(type_error(file, "memory.capture", &format!("{key}: Expected string (at most {max} characters)"))),
            Some(_) => Err(type_error(file, "memory.capture", &format!("{key}: Expected string"))),
        }
    };
    out.model = text("model", 128, true)?;
    out.base_url = text("base_url", 2048, true)?;
    out.api_key_env = text("api_key_env", 128, true)?;
    out.api_key = text("api_key", 512, false)?;
    let int = |key: &str, min: i64, max: i64| -> Result<Option<i64>, UserConfigError> {
        match block.get(Value::String(key.to_string())) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::Number(value)) => match value.as_f64().filter(|v| v.fract() == 0.0).map(|v| v as i64).filter(|v| (min..=max).contains(v)) {
                Some(value) => Ok(Some(value)),
                None => Err(type_error(file, "memory.capture", &format!("{key}: Expected integer {min}-{max}"))),
            },
            Some(_) => Err(type_error(file, "memory.capture", &format!("{key}: Expected number"))),
        }
    };
    out.max_per_hour = int("max_per_hour", 1, 200)?;
    out.ttl_days = int("ttl_days", 0, 3650)?;
    Ok(Some(out))
}

/// config.yml parsed and checked, or None when there is none. A file holding a
/// password is made 0600.
pub fn read_user_config(dir: Option<&Path>) -> Result<Option<ReadUserConfig>, UserConfigError> {
    let Some(dir) = dir else { return Ok(None) };
    let file = dir.join(CONFIG_FILE);
    let text = match std::fs::read_to_string(&file) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => {
            return Err(UserConfigError(format!(
                "cannot read {}: {error}",
                file.display()
            )));
        }
    };
    let doc: Value = match serde_norway::from_str(&text) {
        Ok(doc) => doc,
        Err(error) => {
            let first = error.to_string();
            let first = first.lines().next().unwrap_or("invalid YAML");
            return Err(UserConfigError(format!(
                "{} is not valid YAML: {first}",
                file.display()
            )));
        }
    };
    let doc = if doc.is_null() {
        Value::Mapping(Default::default())
    } else {
        doc
    };
    let config = check_user_config(&doc, &file)?;
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut tightened = false;
    let holds_secret = config
        .auth
        .as_ref()
        .is_some_and(|a| a.password.as_ref().is_some_and(|p| !p.is_empty()))
        || config.voice.as_ref().is_some_and(|voice| !voice.api_key.is_empty())
        || config.memory.as_ref().and_then(|m| m.capture.as_ref()).and_then(|c| c.api_key.as_ref()).is_some_and(|key| !key.is_empty())
        || config.normalizer.as_ref().is_some_and(NormalizerFileConfig::has_key)
        || config.launch.iter().any(|(_, launch)| launch.env.as_ref().is_some_and(|env| !env.is_empty())) || config.instances.iter().any(|entry| entry.launch.env.as_ref().is_some_and(|env| !env.is_empty())) || config.acp_agents.iter().any(|agent| !agent.env.is_empty());
    if holds_secret {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if let Ok(meta) = std::fs::metadata(&file)
                && meta.permissions().mode() & 0o077 != 0
            {
                let _ = std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600));
                tightened = true;
            }
        }
    }
    Ok(Some(ReadUserConfig {
        file,
        config,
        tightened,
    }))
}

/// The file's settings as the environment variables the loader reads.
pub fn config_env_of(config: &UserConfig) -> Vec<(String, String)> {
    let mut env = Vec::new();
    if let Some(port) = config.port {
        env.push(("PORT".to_string(), port.to_string()));
    }
    if let Some(host) = &config.host {
        env.push(("HOST".to_string(), host.clone()));
    }
    if let Some(auth) = &config.auth {
        if let Some(username) = auth.username.as_ref().filter(|u| !u.is_empty()) {
            env.push(("AUTH_USERNAME".to_string(), username.clone()));
        }
        if let Some(password) = auth.password.as_ref().filter(|p| !p.is_empty()) {
            env.push(("AUTH_PASSWORD".to_string(), password.clone()));
        }
    }
    if let Some(roots) = config.workspace_roots.as_ref().filter(|r| !r.is_empty()) {
        env.push((
            "WORKSPACE_ROOTS".to_string(),
            roots.join(if cfg!(windows) { ";" } else { ":" }),
        ));
    }
    if let Some(hosts) = config.allowed_hosts.as_ref().filter(|h| !h.is_empty()) {
        env.push(("ALLOWED_HOSTS".to_string(), hosts.join(",")));
    }
    if let Some(users) = config
        .allowed_tailscale_users
        .as_ref()
        .filter(|u| !u.is_empty())
    {
        env.push(("ALLOWED_TAILSCALE_USERS".to_string(), users.join(",")));
    }
    env
}

/// The page's theme choice (`uiSettings`): `custom` was the old name for `base16`.
pub fn theme_choice(config: Option<&UserConfig>) -> Option<String> {
    config.and_then(|c| c.theme.as_ref()).map(|theme| {
        if theme == "custom" {
            "base16".to_string()
        } else {
            theme.clone()
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file() -> PathBuf {
        PathBuf::from("/tmp/config.yml")
    }

    #[test]
    fn hibernate_and_cap_bounds_and_precedence_inputs() {
        let config = |yaml: &str| check_user_config(&serde_norway::from_str::<Value>(yaml).unwrap(), &file());
        assert_eq!(config("{}").unwrap().hibernate_after_minutes, None);
        assert_eq!(config("hibernate_after_minutes: 0\n").unwrap().hibernate_after_minutes, Some(0));
        assert_eq!(config("hibernate_after_minutes: 120\n").unwrap().hibernate_after_minutes, Some(120));
        assert_eq!(config("max_live_chats: 0\n").unwrap().max_live_chats, Some(0));
        assert_eq!(config("max_live_chats: 10\n").unwrap().max_live_chats, Some(10));
        for bad in ["hibernate_after_minutes: -1\n", "hibernate_after_minutes: 43201\n", "hibernate_after_minutes: 1.5\n", "max_live_chats: -1\n", "max_live_chats: 1001\n", "max_live_chats: 2.5\n"] {
            assert!(config(bad).is_err(), "accepted {bad}");
        }
    }

    #[test]
    fn reads_the_fields_the_server_uses() {
        let doc: Value = serde_norway::from_str(
            "port: 4800\nhost: \"0.0.0.0\"\nauth:\n  username: me\n  password: pw\nallowed_hosts: [a.ts.net]\ntheme: custom\ntheme_scheme: dracula\n",
        )
        .unwrap();
        let config = check_user_config(&doc, &file()).unwrap();
        assert_eq!(config.port, Some(4800));
        assert_eq!(config.host.as_deref(), Some("0.0.0.0"));
        assert_eq!(
            config.auth.as_ref().unwrap().username.as_deref(),
            Some("me")
        );
        assert_eq!(
            config.allowed_hosts.as_deref(),
            Some(&["a.ts.net".to_string()][..])
        );
        assert_eq!(theme_choice(Some(&config)).as_deref(), Some("base16"));
        assert_eq!(config.theme_scheme.as_deref(), Some("dracula"));
        let queued: Value = serde_norway::from_str("followup_mode: queue\n").unwrap();
        let queued = check_user_config(&queued, &file()).expect("follow-up behaviour");
        assert_eq!(queued.followup_mode.as_deref(), Some("queue"));
        for invalid in ["followup_mode: stop\n", "followup_mode: true\n"] {
            let parsed: Value = serde_norway::from_str(invalid).unwrap();
            assert!(check_user_config(&parsed, &file()).unwrap_err().0.contains("followup_mode"));
        }
        let env = config_env_of(&config);
        assert!(env.contains(&("PORT".to_string(), "4800".to_string())));
    }

    #[test]
    fn link_config_is_validated_without_storing_identity_or_grants() {
        let parsed = check_user_config(&serde_norway::from_str("link:\n  enabled: true\n  name: Desk\n  reachable_on: 127.0.0.1:0\n  port: 0\n").unwrap(), &file()).unwrap();
        let link = parsed.link.expect("link config");
        assert!(link.enabled);
        assert_eq!(link.socket_address().expect("socket").port(), 0);
        let default = check_user_config(&serde_norway::from_str("link: {}\n").unwrap(), &file()).unwrap().link.unwrap();
        assert_eq!(default.port, 4784);
        assert!(default.reachable_on.is_none());
        for yaml in [
            "link: true\n",
            "link:\n  unknown: true\n",
            "link:\n  name: ''\n",
            "link:\n  reachable_on: example.com:4784\n",
            "link:\n  reachable_on: 127.0.0.1:0\n",
            "link:\n  reachable_on: tailscale\n  port: 0\n",
            "link:\n  reachable_on: 127.0.0.1:4784\n  port: 4785\n",
        ] {
            let error = check_user_config(&serde_norway::from_str(yaml).expect("valid YAML"), &file());
            assert!(error.is_err(), "invalid link config was accepted: {yaml}");
        }
    }

    #[test]
    fn mesh_is_preserved_as_raw_yaml_for_its_owner_to_validate() {
        let parsed = check_user_config(&serde_norway::from_str("mesh:\n  enabled: true\n").unwrap(), &file()).unwrap();
        assert_eq!(parsed.mesh.as_ref().and_then(|mesh| mesh.get("enabled")).and_then(Value::as_bool), Some(true));
        // Core keeps the source data intact; only the composing HTTP owner knows MeshFileConfig.
        for yaml in ["mesh:\n  listen:\n    host: 'bad host'\n", "mesh:\n  future_key: true\n"] {
            let parsed = check_user_config(&serde_norway::from_str(yaml).unwrap(), &file()).unwrap();
            assert_eq!(parsed.mesh, Some(serde_norway::from_str::<serde_norway::Value>(yaml).unwrap().get("mesh").unwrap().clone()));
        }
        for yaml in ["mesh:\n", "{}\n"] {
            assert_eq!(check_user_config(&serde_norway::from_str(yaml).unwrap(), &file()).unwrap().mesh, None);
        }
    }

    #[test]
    fn orchestration_settings_round_trip_with_launch_and_roles() {
        let text = "harnesses:\n  claude:\n    command: ~/bin/claude\norchestration:\n  maxLiveTasks: 12\n  maxDepth: 2\n  allowedModels: [pi/acme/**]\n  roles:\n    - id: explorer\n      route: Read-only inventories\n      prompt: Cite paths and lines\n      access: read-only\n      isolation: none\n      harness: pi\n      model: acme/good\n      thinkingLevel: low\n      maxPerTask: 6\n      maxConcurrent: 3\n      maxPerSession: 20\n      maxDepth: 1\n";
        let doc: Value = serde_norway::from_str(text).expect("config YAML");
        let parsed = check_user_config(&doc, &file()).expect("roles and launch parse");
        let role = &parsed.orchestration.as_ref().expect("orchestration").roles[0];
        assert_eq!(serde_json::to_value(role).expect("role wire")["thinkingLevel"], "low");
        let encoded = serde_norway::to_string(parsed.orchestration.as_ref().expect("orchestration")).expect("block YAML");
        let decoded: OrchestrationBlock = serde_norway::from_str(&encoded).expect("orchestration round trip");
        assert_eq!(decoded, parsed.orchestration.expect("block"));
        assert_eq!(parsed.launch[0].0, "claude");
    }

    #[test]
    fn a_bad_role_id_is_refused_at_config_load_not_a_panic() {
        let long = "r".repeat(65);
        for id in ["\"\"", long.as_str()] {
            let yaml = format!("orchestration:\n  roles:\n    - {{id: {id}, route: Inspect}}\n");
            let error = check_user_config(&serde_norway::from_str(&yaml).expect("YAML"), &file()).expect_err("a bad role id").to_string();
            assert!(error.contains("role id"), "{error}");
        }
    }

    #[test]
    fn a_role_breaking_an_outer_bound_is_refused_at_config_load() {
        let errors = [
            "orchestration:\n  maxDepth: 1\n  roles:\n    - {id: explorer, route: Inspect, maxDepth: 2}\n",
            "orchestration:\n  allowedModels: [pi/other/**]\n  roles:\n    - {id: explorer, route: Inspect, harness: pi, model: acme/bad}\n",
        ];
        for yaml in errors {
            let error = check_user_config(&serde_norway::from_str(yaml).expect("YAML"), &file()).expect_err("invalid role").to_string();
            assert!(error.lines().count() <= 2, "{error}");
            assert!(error.contains("explorer"), "{error}");
        }
    }

    #[test]
    fn terminal_icons_default_to_nerd_and_validate_the_choice() {
        let empty = check_user_config(&serde_norway::from_str("{}").unwrap(), &file()).unwrap();
        assert_eq!(empty.tui_icons, None);
        let config = check_user_config(&serde_norway::from_str("tui_icons: unicode").unwrap(), &file()).unwrap();
        assert_eq!(config.tui_icons.as_deref(), Some("unicode"));
        let invalid = check_user_config(&serde_norway::from_str("tui_icons: patched").unwrap(), &file());
        assert!(invalid.unwrap_err().0.contains("nerd"));
    }

    #[test]
    fn reads_model_prefs_profiles_and_the_normalizer() {
        let doc: Value = serde_norway::from_str(
            "models:\n  fake:\n    favorites: [acme/gpt-5.5-mini]\n    hidden: [zeta/glm-5.3-flash]\n    custom:\n      - key: local/llama-4\n        name: Llama\nagent_profiles:\n  - name: Reviewer\n    harness: claude\n    model: acme/opus\n    permission_mode: acceptEdits\n    note: Review it\nnormalizer:\n  enabled: true\n  backend: jev\n  endpoint: http://127.0.0.1:8000/v1/systemone\n  min_choice_probability: 0.8\n  timeout_ms: 400\n",
        )
        .unwrap();
        let config = check_user_config(&doc, &file()).unwrap();
        let prefs = &config.models["fake"];
        assert_eq!(prefs.favorites, vec!["acme/gpt-5.5-mini".to_string()]);
        assert_eq!(prefs.hidden, vec!["zeta/glm-5.3-flash".to_string()]);
        assert_eq!(prefs.custom[0].key, "local/llama-4");
        assert_eq!(prefs.custom[0].name.as_deref(), Some("Llama"));
        assert_eq!(config.agent_profiles[0].name, "Reviewer");
        assert_eq!(config.agent_profiles[0].permission_mode.as_deref(), Some("acceptEdits"));
        let normalizer = config.normalizer.as_ref().unwrap();
        assert_eq!(normalizer.enabled, Some(true));
        assert_eq!(normalizer.backend.as_deref(), Some("jev"));
        assert_eq!(normalizer.timeout_ms, Some(400));
        assert!(!normalizer.has_key());
    }

    #[test]
    fn a_bad_model_key_or_a_duplicate_profile_is_refused() {
        let doc: Value = serde_norway::from_str("models:\n  fake:\n    favorites: [no-provider]\n").unwrap();
        assert!(check_user_config(&doc, &file()).unwrap_err().0.contains("provider/id"));
        let doc: Value = serde_norway::from_str(
            "agent_profiles:\n  - {name: One, harness: pi}\n  - {name: one, harness: omp}\n",
        )
        .unwrap();
        assert!(check_user_config(&doc, &file()).unwrap_err().0.contains("already defined"));
        let doc: Value = serde_norway::from_str("normalizer:\n  backend: elsewhere\n").unwrap();
        assert!(check_user_config(&doc, &file()).unwrap_err().0.contains("backend"));
    }

    #[test]
    fn launch_blocks_expand_and_honor_the_executable_override() {
        let doc: Value = serde_norway::from_str("harnesses:\n  claude:\n    command: ~/bin/claude\n    env:\n      CLAUDE_CONFIG_DIR: ~/.claude-work\n  opencode:\n    env:\n      OPENCODE_CONFIG: /etc/oc.json\n  hermes:\n    command: hermes-dev\n").unwrap();
        let config = check_user_config(&doc, &file()).unwrap();
        let values = all_launch_settings(Some(&config), &Env::from_pairs(&[("CLAUDE_BIN", " /opt/claude ")]), Path::new("/home/x"));
        let claude = &values.iter().find(|(id, _)| id == "claude").unwrap().1;
        assert_eq!(claude.command.as_deref(), Some("/opt/claude"));
        assert_eq!(claude.env.0, vec![("CLAUDE_CONFIG_DIR".to_string(), "/home/x/.claude-work".to_string())]);
        let opencode = &values.iter().find(|(id, _)| id == "opencode").unwrap().1;
        assert!(opencode.command.is_none());
        assert_eq!(opencode.env.0, vec![("OPENCODE_CONFIG".to_string(), "/etc/oc.json".to_string())]);
        assert_eq!(values.iter().find(|(id, _)| id == "hermes").unwrap().1.command.as_deref(), Some("hermes-dev"));
        let rows = launch_settings_values(&config, &Env::default());
        assert_eq!(rows.iter().find(|row| row["id"] == "hermes").unwrap()["takesEnv"], false);
        assert_eq!(rows.iter().find(|row| row["id"] == "hermes").unwrap()["takesArgs"], false);
        assert_eq!(rows.iter().find(|row| row["id"] == "opencode").unwrap()["takesArgs"], false);
        assert!(!serde_json::Value::Array(rows).to_string().contains("/home/x/.claude-work"));
    }
    #[test]
    fn launch_validation_refuses_its_own_variables_and_unsupported_fields() {
        let doc: Value = serde_norway::from_str("harnesses:\n  claude:\n    env:\n      AWUI_RENDER_TOKEN: x\n").unwrap();
        assert!(check_user_config(&doc, &file()).unwrap_err().0.contains("AWUI_RENDER_"));
        let doc: Value = serde_norway::from_str("harnesses:\n  hermes:\n    args: [\"--x\"]\n").unwrap();
        assert!(check_user_config(&doc, &file()).unwrap_err().0.contains("Unrecognized key"));
        let doc: Value = serde_norway::from_str("harnesses:\n  opencode:\n    args: [\"--x\"]\n").unwrap();
        assert!(check_user_config(&doc, &file()).unwrap_err().0.contains("Unrecognized key"));
        let doc: Value = serde_norway::from_str("harnesses:\n  pi:\n    command: \"\"\n").unwrap();
        assert!(check_user_config(&doc, &file()).is_err());
    }
    #[test]
    fn instances_validate_identity_and_resolve_only_their_base_command() {
        let text = "harnesses:\n  claude:\n    command: ~/bin/claude\n    args: [--base]\n    env:\n      BASE_SECRET: hidden\n  instances:\n    - {id: claude-work, of: claude, name: Work, args: [--own], env: {CLAUDE_CONFIG_DIR: ~/.claude-work}}\n";
        let config = check_user_config(&serde_norway::from_str(text).unwrap(), &file()).unwrap();
        let values = all_launch_settings(Some(&config), &Env::from_pairs(&[("CLAUDE_BIN", "/opt/claude")]), Path::new("/home/x"));
        let own = values.iter().find(|(id, _)| id == "claude-work").unwrap();
        assert_eq!(own.1.command.as_deref(), Some("/opt/claude"));
        assert_eq!(own.1.args, vec!["--own"]);
        assert_eq!(own.1.env.0, vec![("CLAUDE_CONFIG_DIR".to_string(), "/home/x/.claude-work".to_string())]);
        assert_eq!(instance_settings(&config), vec![serde_json::json!({"id":"claude-work","of":"claude","name":"Work"})]);
        assert!(!serde_json::to_string(&launch_settings_values(&config, &Env::default())).unwrap().contains("~/.claude-work"));
        assert!(!serde_json::to_string(&instance_settings(&config)).unwrap().contains("~/.claude-work"));
        assert_eq!(instance_base_of("claude-work"), Some("claude"));
        assert_eq!(instance_base_of("hermes-work"), None);
        for invalid in [
            "harnesses: {instances: [{id: work, of: claude, name: Work}]}",
            "harnesses: {instances: [{id: codex-work, of: claude, name: Work}]}",
            "harnesses: {instances: [{id: claude-work, of: claude, name: Work}, {id: claude-work, of: claude, name: Twin}]}",
            "harnesses: {instances: [{id: claude-work, of: claude, name: Work}], acp: [{id: claude-work, command: claude}]}",
        ] {
            let doc: Value = serde_norway::from_str(invalid).unwrap();
            assert!(check_user_config(&doc, &file()).is_err(), "accepted {invalid}");
        }
    }

    #[test]
    fn acp_agents_read_the_reference_list_shape_and_resolve_names_and_home() {
        let text = "harnesses:\n  acp:\n    - {id: gemini, name: Gemini CLI, command: ~/bin/gemini, args: [--acp], env: {GEMINI_API_KEY: key, AWUI_NOTE: x}, auth_method: oauth-personal}\n    - {id: qwen, command: qwen}\n";
        let config = check_user_config(&serde_norway::from_str(text).unwrap(), &file()).unwrap();
        assert_eq!(config.acp_agents[0].id, "gemini");
        assert_eq!(config.acp_agents[0].name.as_deref(), Some("Gemini CLI"));
        assert_eq!(config.acp_agents[0].args, vec!["--acp"]);
        assert_eq!(config.acp_agents[0].env, vec![("GEMINI_API_KEY".to_string(), "key".to_string()), ("AWUI_NOTE".to_string(), "x".to_string())]);
        assert_eq!(config.acp_agents[0].auth_method.as_deref(), Some("oauth-personal"));
        assert_eq!(config.acp_agents[1].name, None);
        let resolved = acp_agents_resolved(Some(&config), Path::new("/home/x"));
        assert_eq!(resolved[0].command, "/home/x/bin/gemini");
        assert_eq!(resolved[0].name.as_deref(), Some("Gemini CLI"));
        assert_eq!(resolved[1].command, "qwen");
        assert_eq!(resolved[1].name.as_deref(), Some("qwen"), "a missing name falls back to the id");
        // The resolved list expands only the command; a value and an argument stay as written.
        let written = "harnesses:\n  acp:\n    - {id: gemini, command: gemini, args: [~/arg], env: {DIR: ~/dir}}\n";
        let config = check_user_config(&serde_norway::from_str(written).unwrap(), &file()).unwrap();
        let resolved = &acp_agents_resolved(Some(&config), Path::new("/home/x"))[0];
        assert_eq!(resolved.args, vec!["~/arg"]);
        assert_eq!(resolved.env, vec![("DIR".to_string(), "~/dir".to_string())]);
        // No block is no agent, and an empty list is no agent.
        assert!(acp_agents_resolved(None, Path::new("/home")).is_empty());
        assert!(check_user_config(&serde_norway::from_str("harnesses:\n  acp: []\n").unwrap(), &file()).unwrap().acp_agents.is_empty());
    }
    #[test]
    fn acp_agents_validate_ids_duplicates_keys_and_bounds() {
        for invalid in [
            // the older mapping form is refused, as the list is what the reference reads
            "harnesses: {acp: {gemini: {command: gemini}}}",
            // a slug: no capitals, no leading dash, at most 32 characters
            "harnesses: {acp: [{id: Gemini, command: gemini}]}",
            "harnesses: {acp: [{id: -gemini, command: gemini}]}",
            "harnesses: {acp: [{id: gemini-cli-agent-extra-long-suffix, command: gemini}]}",
            // a built-in's id, and a repeat
            "harnesses: {acp: [{id: claude, command: gemini}]}",
            "harnesses: {acp: [{id: gemini, command: gemini}, {id: gemini, command: other}]}",
            // a name is not empty, a command is needed, and no unknown key is read
            "harnesses: {acp: [{id: gemini, name: ' ', command: gemini}]}",
            "harnesses: {acp: [{id: gemini}]}",
            "harnesses: {acp: [{id: gemini, command: gemini, futureKey: 1}]}",
            // a variable name, and an auth method's bounds
            "harnesses: {acp: [{id: gemini, command: gemini, env: {1BAD: x}}]}",
            "harnesses: {acp: [{id: gemini, command: gemini, env: {AWUI_RENDER_TOKEN: x}}]}",
            "harnesses: {acp: [{id: gemini, command: gemini, auth_method: ' '}]}",
        ] {
            let doc: Value = serde_norway::from_str(invalid).unwrap();
            assert!(check_user_config(&doc, &file()).is_err(), "accepted {invalid}");
        }
        let many = (0..17).map(|index| format!("{{id: agent-{index}, command: x}}")).collect::<Vec<_>>().join(", ");
        let doc: Value = serde_norway::from_str(&format!("harnesses: {{acp: [{many}]}}")).unwrap();
        assert!(check_user_config(&doc, &file()).unwrap_err().0.contains("at most 16 element(s)"));
    }
    #[test]
    fn acp_agents_join_the_default_harness_list_and_tighten_a_secret_file() {
        let text = "harnesses:\n  acp:\n    - {id: gemini, command: gemini}\n";
        let config = check_user_config(&serde_norway::from_str(text).unwrap(), &file()).unwrap();
        let loaded = crate::config::load_config(&Env::default(), Some(&config)).unwrap();
        assert_eq!(loaded.harnesses.last().map(String::as_str), Some("gemini"), "{:?}", loaded.harnesses);
        let named = crate::config::load_config(&Env::from_pairs(&[("AWUI_HARNESSES", "fake,gemini")]), Some(&config)).unwrap();
        assert_eq!(named.harnesses, vec!["fake".to_string(), "gemini".to_string()]);
        // A configured variable is a secret in the file, so a world-readable file is tightened.
        let dir = std::env::temp_dir().join(format!("awui-acp-config-{}", rand::random::<u64>()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(CONFIG_FILE), "harnesses:\n  acp:\n    - {id: gemini, command: gemini, env: {KEY: x}}\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(dir.join(CONFIG_FILE), std::fs::Permissions::from_mode(0o644)).unwrap();
            let read = read_user_config(Some(&dir)).unwrap().unwrap();
            assert!(read.tightened);
            assert_eq!(std::fs::metadata(dir.join(CONFIG_FILE)).unwrap().permissions().mode() & 0o077, 0);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_wrong_type_names_its_key() {
        let doc: Value = serde_norway::from_str("port: nope\n").unwrap();
        assert_eq!(
            check_user_config(&doc, &file()).unwrap_err().0,
            "/tmp/config.yml: port: Expected number"
        );
        let doc: Value = serde_norway::from_str("allowed_hosts: 3\n").unwrap();
        assert_eq!(
            check_user_config(&doc, &file()).unwrap_err().0,
            "/tmp/config.yml: allowed_hosts: Expected array"
        );
    }

    #[test]
    fn a_launch_is_named_by_its_folders_and_never_by_a_secret() {
        let env = |pairs: &[(&str, &str)]| pairs.iter().map(|(name, value)| (name.to_string(), value.to_string())).collect::<Vec<_>>();
        let of = |pairs: &[(&str, &str)]| launch_identity("codex", &[], &env(pairs), |name| (name == "HOME").then(|| "/home/me".to_string()));
        assert_ne!(of(&[]), of(&[("CODEX_HOME", "/work")]), "another account's folder is another store");
        assert_ne!(of(&[("CODEX_HOME", "/home")]), of(&[("CODEX_HOME", "/work")]));
        assert_eq!(of(&[("OPENAI_API_KEY", "one")]), of(&[("OPENAI_API_KEY", "two")]), "a credential's value takes no part");
        assert_ne!(of(&[]), launch_identity("codex", &["-c".into()], &[], |name| (name == "HOME").then(|| "/home/me".to_string())));
        assert_ne!(of(&[]), launch_identity("codex", &[], &[], |_| None), "the inherited home counts");
    }
}
