//! `~/.config/awui/config.yml`: the person's settings. Read leniently into the
//! fields the server uses today and checked with the same wording the TypeScript
//! schema gives; keys this port does not read yet are ignored (see
//! parity/features.md's open gaps).
use std::path::{Path, PathBuf};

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
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AcpAgentDef {
    pub id: String,
    pub command: String,
    pub args: Vec<String>,
}

/// One model the person added by key (`models.<harness>.custom`), with an optional label.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct CustomModel {
    pub key: String,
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
}

impl NormalizerFileConfig {
    /// Whether any provider key is set (the file holds a secret, so it is made 0600).
    pub fn has_key(&self) -> bool {
        [&self.jev_api_key, &self.command_code_api_key, &self.cloudflare_api_token]
            .iter()
            .any(|key| key.as_ref().is_some_and(|key| !key.is_empty()))
    }
}

/// config.yml's `orchestration:` block: whether delegation is on, and the model globs it
/// may and may not use (the Settings dialog's two lists).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OrchestrationBlock {
    pub enabled: Option<bool>,
    pub allowed_models: Option<Vec<String>>,
    pub denied_models: Option<Vec<String>>,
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
    pub density: Option<String>,
    pub sidebar_style: Option<String>,
    pub tool_style: Option<String>,
    pub status_place: Option<String>,
    pub font: Option<String>,
    pub herdr: Option<bool>,
    pub settle_after_days: Option<i64>,
    /// The ACP agents under `harnesses.acp`, in the file's own order.
    pub acp_agents: Vec<AcpAgentDef>,
    /// `models:`: each harness's model prefs, by harness id.
    pub models: std::collections::BTreeMap<String, ModelPrefs>,
    /// `agent_profiles:`: the shared profiles, in the file's own order.
    pub agent_profiles: Vec<AgentProfile>,
    /// `normalizer:`: the optional tool-card normalizer's block, unresolved.
    pub normalizer: Option<NormalizerFileConfig>,
    /// `orchestration:`: delegation on or off, and its model globs.
    pub orchestration: Option<OrchestrationBlock>,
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

fn optional_bool_at(
    file: &Path,
    doc: &Value,
    key: &str,
    name: &str,
) -> Result<Option<bool>, UserConfigError> {
    match doc.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Bool(value)) => Ok(Some(*value)),
        Some(_) => Err(type_error(file, name, "Expected boolean")),
    }
}

fn optional_string_list_at(
    file: &Path,
    doc: &Value,
    key: &str,
    name: &str,
) -> Result<Option<Vec<String>>, UserConfigError> {
    match doc.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Sequence(items)) => {
            let mut out = Vec::with_capacity(items.len());
            for (index, item) in items.iter().enumerate() {
                out.push(string_at(file, item, &format!("{name}.{index}"))?);
            }
            Ok(Some(out))
        }
        Some(_) => Err(type_error(file, name, "Expected array")),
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
    config.density = optional_string(file, doc, "density")?;
    config.sidebar_style = optional_string(file, doc, "sidebar_style")?;
    config.tool_style = optional_string(file, doc, "tool_style")?;
    config.status_place = optional_string(file, doc, "status_place")?;
    config.font = optional_string(file, doc, "font")?;
    config.herdr = optional_bool(file, doc, "herdr")?;
    config.settle_after_days = optional_int(file, doc, "settle_after_days")?;
    config.acp_agents = acp_agents(file, doc)?;
    config.models = models(file, doc)?;
    config.agent_profiles = agent_profiles(file, doc)?;
    config.normalizer = normalizer(file, doc)?;
    config.orchestration = orchestration(file, doc)?;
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
    let block = Value::Mapping(map.clone());
    Ok(Some(OrchestrationBlock {
        enabled: optional_bool_at(file, &block, "enabled", "orchestration.enabled")?,
        allowed_models: optional_string_list_at(file, &block, "allowedModels", "orchestration.allowedModels")?,
        denied_models: optional_string_list_at(file, &block, "deniedModels", "orchestration.deniedModels")?,
    }))
}

/// `harnesses.acp.<id>: { command, args }`: the ACP apps this server starts itself.
///
/// Only what is needed to start one: a command and its arguments. An entry without a command is
/// refused here rather than starting something that cannot run, and the id keeps the file's
/// spelling because it is what a chat's `harnessId` names.
fn acp_agents(file: &Path, doc: &Value) -> Result<Vec<AcpAgentDef>, UserConfigError> {
    let Some(harnesses) = doc.get("harnesses") else { return Ok(Vec::new()) };
    let Some(acp) = harnesses.get("acp") else { return Ok(Vec::new()) };
    let Some(agents) = acp.as_mapping() else {
        return Err(type_error(file, "harnesses.acp", "Expected object"));
    };
    let mut out = Vec::new();
    for (key, value) in agents {
        let Some(id) = key.as_str() else {
            return Err(type_error(file, "harnesses.acp", "Expected agent ids as keys"));
        };
        let Some(def) = value.as_mapping() else {
            return Err(type_error(file, "harnesses.acp", "Expected an object per agent"));
        };
        let Some(command) = def.get("command").and_then(Value::as_str).filter(|c| !c.is_empty()) else {
            return Err(type_error(file, "harnesses.acp", "Each agent needs a command"));
        };
        let args = match def.get("args") {
            None | Some(Value::Null) => Vec::new(),
            Some(Value::Sequence(items)) => items
                .iter()
                .map(|item| item.as_str().map(str::to_string).ok_or_else(|| type_error(file, "harnesses.acp", "args must be strings")))
                .collect::<Result<Vec<_>, _>>()?,
            Some(_) => return Err(type_error(file, "harnesses.acp", "args must be a list")),
        };
        out.push(AcpAgentDef { id: id.to_string(), command: command.to_string(), args });
    }
    Ok(out)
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

const NORMALIZER_BACKENDS: [&str; 4] = ["local-clef-flash", "command-code-jev", "jev", "workers-ai-clef-flash"];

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
    let mut tightened = false;
    let holds_secret = config
        .auth
        .as_ref()
        .is_some_and(|a| a.password.as_ref().is_some_and(|p| !p.is_empty()))
        || config.normalizer.as_ref().is_some_and(NormalizerFileConfig::has_key);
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
        let env = config_env_of(&config);
        assert!(env.contains(&("PORT".to_string(), "4800".to_string())));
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
}
