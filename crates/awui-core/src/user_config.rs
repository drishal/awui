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
    config.density = optional_string(file, doc, "density")?;
    config.sidebar_style = optional_string(file, doc, "sidebar_style")?;
    config.tool_style = optional_string(file, doc, "tool_style")?;
    config.status_place = optional_string(file, doc, "status_place")?;
    config.font = optional_string(file, doc, "font")?;
    config.herdr = optional_bool(file, doc, "herdr")?;
    config.settle_after_days = optional_int(file, doc, "settle_after_days")?;
    config.acp_agents = acp_agents(file, doc)?;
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
        .is_some_and(|a| a.password.as_ref().is_some_and(|p| !p.is_empty()));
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
