//! Editing `config.yml` from the Settings dialog (`src/server/settings.ts`): the
//! saved keys are rewritten in place, so comments and keys this port does not know
//! survive a save. A value the schema would refuse is refused before any write.
use std::path::{Path, PathBuf};

use crate::config::Env;
use crate::user_config::{UserConfig, UserConfigError, read_user_config};

/// The keys a save may set, in the file's own spelling.
fn yaml_key(name: &str) -> Option<&'static str> {
    Some(match name {
        "theme" => "theme",
        "themeScheme" => "theme_scheme",
        "textScale" => "text_scale",
        "chatWidth" => "chat_width",
        "density" => "density",
        "sidebarStyle" => "sidebar_style",
        "toolStyle" => "tool_style",
        "statusPlace" => "status_place",
        "font" => "font",
        "autocollapseSidebar" => "autocollapse_sidebar",
        "showStatusBar" => "show_status_bar",
        "desktopBackground" => "desktop_background",
        "herdr" => "herdr",
        "port" => "port",
        "host" => "host",
        "username" => "auth.username",
        "password" => "auth.password",
        "workspaceRoots" => "workspace_roots",
        "allowedHosts" => "allowed_hosts",
        "allowedTailscaleUsers" => "allowed_tailscale_users",
        _ => return None,
    })
}

/// Why a save was refused: a value the schema refuses (400) or a change that would
/// shut the saving device out (422).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettingsError {
    pub message: String,
    pub kind: SettingsErrorKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsErrorKind {
    Schema,
    Lockout,
}

impl SettingsError {
    fn schema(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            kind: SettingsErrorKind::Schema,
        }
    }
}

impl std::fmt::Display for SettingsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

/// One YAML scalar for a value: a string quoted, a number and a boolean bare.
fn yaml_scalar(value: &serde_json::Value) -> Option<String> {
    match value {
        serde_json::Value::String(text) => Some(format!(
            "\"{}\"",
            text.replace('\\', "\\\\").replace('"', "\\\"")
        )),
        serde_json::Value::Number(number) => Some(number.to_string()),
        serde_json::Value::Bool(flag) => Some(if *flag {
            "true".to_string()
        } else {
            "false".to_string()
        }),
        _ => None,
    }
}

/// A string list as a YAML flow sequence: `[a, b]`.
fn yaml_list(values: &[serde_json::Value]) -> Option<String> {
    let mut out = String::from("[");
    for (index, value) in values.iter().enumerate() {
        let text = value.as_str()?;
        if index > 0 {
            out.push_str(", ");
        }
        out.push('"');
        out.push_str(&text.replace('\\', "\\\\").replace('"', "\\\""));
        out.push('"');
    }
    out.push(']');
    Some(out)
}

/// Set one dotted path (`auth.username`) to a scalar or list, or delete it.
fn set_path(lines: &mut Vec<String>, key: &str, value: Option<String>) {
    let (section, leaf) = match key.split_once('.') {
        Some((section, leaf)) => (Some(section), leaf),
        None => (None, key),
    };
    let leaf_indent = if section.is_some() { "  " } else { "" };
    if let Some(section) = section {
        // A section's own line, created when it is missing.
        let header = format!("{section}:");
        if !lines.iter().any(|line| line.trim_end() == header) && value.is_some() {
            lines.push(header.clone());
        }
        let start = lines.iter().position(|line| line.trim_end() == header);
        // The section's block: every line after it that is indented or blank.
        let (from, to) = match start {
            Some(at) => {
                let mut end = at + 1;
                while end < lines.len()
                    && (lines[end].starts_with(' ') || lines[end].trim().is_empty())
                {
                    end += 1;
                }
                (at + 1, end)
            }
            None => (usize::MAX, usize::MAX),
        };
        let existing = if from == usize::MAX {
            None
        } else {
            lines[from..to]
                .iter()
                .position(|line| line.trim_start().starts_with(&format!("{leaf}:")))
        };
        match (existing, value) {
            (Some(offset), Some(value)) => {
                lines[from + offset] = format!("{leaf_indent}{leaf}: {value}")
            }
            (Some(offset), None) => {
                lines.remove(from + offset);
                // An empty section is removed with its last key.
                if let Some(at) = lines.iter().position(|line| line.trim_end() == header)
                    && !lines.get(at + 1).is_some_and(|line| line.starts_with(' '))
                {
                    lines.remove(at);
                }
            }
            (None, Some(value)) => {
                // Add the key at the end of the section's own indented block.
                let at = lines
                    .iter()
                    .position(|line| line.trim_end() == header)
                    .map(|header_at| {
                        let mut at = header_at + 1;
                        while at < lines.len()
                            && (lines[at].starts_with(' ') || lines[at].trim().is_empty())
                        {
                            at += 1;
                        }
                        at
                    })
                    .unwrap_or(lines.len());
                lines.insert(at, format!("{leaf_indent}{leaf}: {value}"));
            }
            (None, None) => {}
        }
        return;
    }
    let prefix = format!("{key}:");
    match lines
        .iter()
        .position(|line| line.trim_end() == prefix || line.starts_with(&format!("{prefix} ")))
    {
        Some(at) => match value {
            Some(value) => lines[at] = format!("{key}: {value}"),
            None => {
                lines.remove(at);
            }
        },
        None => {
            if let Some(value) = value {
                lines.push(format!("{key}: {value}"));
            }
        }
    }
}

/// Apply a Settings patch to config.yml and return the config as saved.
pub fn write_patch(
    file: &Path,
    patch: &serde_json::Map<String, serde_json::Value>,
) -> Result<UserConfig, SettingsError> {
    // The schema's own refusals, before anything is written.
    if let Some(port) = patch.get("port").filter(|value| !value.is_null()) {
        let valid = port.as_i64().filter(|port| (1024..=65535).contains(port));
        if valid.is_none() {
            return Err(SettingsError::schema(
                "port: must be an integer between 1024 and 65535",
            ));
        }
    }
    if let Some(host) = patch.get("host").filter(|value| !value.is_null())
        && !matches!(host.as_str(), Some("127.0.0.1") | Some("0.0.0.0"))
    {
        return Err(SettingsError::schema("host: must be 127.0.0.1 or 0.0.0.0"));
    }
    let text = std::fs::read_to_string(file).unwrap_or_default();
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    for (name, value) in patch {
        let Some(key) = yaml_key(name) else {
            return Err(SettingsError::schema(format!(
                "{name}: is not a setting this server saves"
            )));
        };
        if value.is_null() {
            set_path(&mut lines, key, None);
            continue;
        }
        match value {
            serde_json::Value::Array(items) => {
                let Some(list) = yaml_list(items) else {
                    return Err(SettingsError::schema(format!(
                        "{name}: must be a list of strings"
                    )));
                };
                set_path(&mut lines, key, Some(list));
            }
            serde_json::Value::String(text) => {
                if text.is_empty() {
                    set_path(&mut lines, key, None);
                } else {
                    let rendered = yaml_scalar(value).unwrap_or_default();
                    set_path(&mut lines, key, Some(rendered));
                }
            }
            other => {
                let Some(rendered) = yaml_scalar(other) else {
                    return Err(SettingsError::schema(format!(
                        "{name}: must be a string, number, boolean, or list"
                    )));
                };
                set_path(&mut lines, key, Some(rendered));
            }
        }
    }
    let mut body = lines.join("\n");
    body.push('\n');
    if let Some(parent) = file.parent()
        && std::fs::create_dir_all(parent).is_err()
    {
        return Err(SettingsError::schema(
            "The settings folder cannot be created",
        ));
    }
    std::fs::write(file, body).map_err(|error| {
        SettingsError::schema(format!("config.yml could not be written: {error}"))
    })?;
    // The saved file is checked the way startup checks it.
    match read_user_config(file.parent()) {
        Ok(Some(read)) => Ok(read.config),
        Ok(None) => Err(SettingsError::schema("config.yml was not saved")),
        Err(UserConfigError(message)) => Err(SettingsError::schema(message)),
    }
}

/// The settings the running server started with, as `config.yml` stated them at the
/// time (`RunningSettings` in `src/server/settings.ts`): the baseline a save is
/// compared against to say what waits for a restart. The `auth` values are the file's
/// own at startup, not the environment-merged login, so a save is compared against
/// the file it replaced rather than itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunningSettings {
    pub port: u16,
    pub host: String,
    pub username: String,
    pub password: Option<String>,
    pub workspace_roots: Vec<PathBuf>,
    pub allowed_hosts: Vec<String>,
    pub allowed_tailscale_users: Vec<String>,
}

impl RunningSettings {
    /// What this process started with: the config it bound, and the `auth` block of the
    /// `config.yml` it read then (None when there was no settings folder or file).
    pub fn of(config: &crate::config::ServerConfig, startup: Option<&UserConfig>) -> Self {
        let auth = startup.and_then(|config| config.auth.clone()).unwrap_or_default();
        Self {
            port: config.port,
            host: config.host.as_str().to_string(),
            username: auth.username.unwrap_or_default(),
            password: auth.password,
            workspace_roots: config.workspace_roots.clone(),
            allowed_hosts: config.allowed_hosts.clone(),
            allowed_tailscale_users: config.allowed_tailscale_users.clone(),
        }
    }
}

/// config.yml's saved settings the running server does not use yet, for the dialog's
/// `restartPending`: the fields this port's routes can set, in the dialog's own order.
/// A variable `env` already sets wins over config.yml, so that field is never pending.
/// The harness launch and instance fields the TypeScript server also names are left
/// out: no route here saves them yet.
pub fn needs_restart(
    running: &RunningSettings,
    after: &UserConfig,
    env: &Env,
    home: &Path,
) -> Vec<&'static str> {
    let mut out = Vec::new();
    // An unset port is the default one, which is what the server would bind.
    let port = after.port.unwrap_or(i64::from(crate::config::DEFAULT_PORT));
    if !env.contains("PORT") && port != i64::from(running.port) {
        out.push("port");
    }
    // The dialog shows loopback for every address but the LAN one, so that is what a save means.
    let host = if after.host.as_deref() == Some("0.0.0.0") {
        "0.0.0.0"
    } else {
        "127.0.0.1"
    };
    if !env.contains("HOST") && host != running.host.as_str() {
        out.push("host");
    }
    // An unset auth block and an empty username read alike, so neither is a change.
    let username = after
        .auth
        .as_ref()
        .and_then(|auth| auth.username.as_deref())
        .unwrap_or("");
    if !env.contains("AUTH_USERNAME") && username != running.username.as_str() {
        out.push("username");
    }
    let password = after.auth.as_ref().and_then(|auth| auth.password.clone());
    if !env.contains("AUTH_PASSWORD") && password != running.password {
        out.push("password");
    }
    // Config.yml's roots are read the way startup reads them: expanded, absolute, and this
    // machine's home when the list is empty.
    let roots: Vec<PathBuf> = after
        .workspace_roots
        .as_deref()
        .unwrap_or(&[])
        .iter()
        .map(|root| crate::config::resolve(root, home))
        .collect();
    let roots = if roots.is_empty() {
        vec![home.to_path_buf()]
    } else {
        roots
    };
    if !env.contains("WORKSPACE_ROOTS") && roots != running.workspace_roots {
        out.push("workspaceRoots");
    }
    // An ALLOWED_HOSTS entry the startup schema would refuse is a change the server has
    // not applied, whatever it says.
    let hosts = after
        .allowed_hosts
        .as_deref()
        .unwrap_or(&[])
        .iter()
        .map(|host| crate::config::normalize_authority(host))
        .collect::<Result<Vec<_>, _>>();
    let hosts_changed = match hosts {
        Ok(hosts) => hosts != running.allowed_hosts,
        Err(_) => true,
    };
    if !env.contains("ALLOWED_HOSTS") && hosts_changed {
        out.push("allowedHosts");
    }
    // Tailscale logins are compared the way the server lowercases them.
    let users: Vec<String> = after
        .allowed_tailscale_users
        .as_deref()
        .unwrap_or(&[])
        .iter()
        .map(|user| user.to_lowercase())
        .collect();
    if !env.contains("ALLOWED_TAILSCALE_USERS") && users != running.allowed_tailscale_users {
        out.push("allowedTailscaleUsers");
    }
    out
}

/// The settings folder's config.yml.
pub fn config_file(dir: Option<&Path>) -> Option<std::path::PathBuf> {
    dir.map(|dir| dir.join(crate::user_config::CONFIG_FILE))
}

/// The environment's own overrides, for the dialog's `envOverrides`: the settings the
/// variables already set beat config.yml on. Named as `ServerSettingsValues` fields and
/// in the dialog's order, so a client can ask "is this field overridden" directly.
pub fn env_overrides(env: &Env) -> Vec<&'static str> {
    const PAIRS: [(&str, &str); 10] = [
        ("PORT", "port"),
        ("HOST", "host"),
        ("AUTH_USERNAME", "username"),
        ("AUTH_PASSWORD", "hasPassword"),
        ("WORKSPACE_ROOTS", "workspaceRoots"),
        ("ALLOWED_HOSTS", "allowedHosts"),
        ("ALLOWED_TAILSCALE_USERS", "allowedTailscaleUsers"),
        ("AWUI_HERDR", "herdr"),
        // The tool-card normalizer's two provider keys: the dialog learns they are set, never what they are.
        ("TYPESAFE_API_KEY", "hasJevKey"),
        ("CMD_API_KEY", "hasCommandCodeKey"),
    ];
    PAIRS
        .iter()
        .filter(|(name, _)| env.contains(name))
        .map(|(_, field)| *field)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{BindHost, ServerConfig};
    use crate::user_config::AuthBlock;

    /// A server that started on the default port, loopback, with this machine's home as
    /// its only root and no logins (`tests/unit/settings.test.ts`'s `running`).
    fn running() -> RunningSettings {
        RunningSettings {
            port: 4783,
            host: "127.0.0.1".to_string(),
            username: String::new(),
            password: None,
            workspace_roots: vec![PathBuf::from("/home/me")],
            allowed_hosts: Vec::new(),
            allowed_tailscale_users: Vec::new(),
        }
    }

    /// A config.yml holding only what `apply` sets.
    fn saved(apply: impl FnOnce(&mut UserConfig)) -> UserConfig {
        let mut config = UserConfig::default();
        apply(&mut config);
        config
    }

    #[test]
    fn a_scalar_is_set_and_removed_in_place() {
        let mut lines = vec!["# comment".to_string(), "port: 4800".to_string()];
        set_path(&mut lines, "text_scale", Some("1".to_string()));
        assert!(lines.contains(&"text_scale: 1".to_string()));
        assert_eq!(lines[0], "# comment");
        set_path(&mut lines, "text_scale", None);
        assert!(!lines.iter().any(|line| line.starts_with("text_scale")));
    }

    #[test]
    fn a_section_key_is_written_below_its_section() {
        let mut lines = vec!["auth:".to_string(), "  username: \"me\"".to_string()];
        set_path(&mut lines, "auth.password", Some("\"pw\"".to_string()));
        assert_eq!(
            lines,
            vec![
                "auth:".to_string(),
                "  username: \"me\"".to_string(),
                "  password: \"pw\"".to_string()
            ]
        );
    }

    #[test]
    fn a_saved_port_and_roots_wait_for_a_restart() {
        let after = saved(|config| {
            config.port = Some(4800);
            config.workspace_roots = Some(vec!["/home/me/code".to_string()]);
        });
        assert_eq!(
            needs_restart(&running(), &after, &Env::default(), Path::new("/home/me")),
            vec!["port", "workspaceRoots"]
        );
        // Nothing saved is the configuration that is running: the default port, and the
        // home folder an unset root list means.
        let empty = saved(|_| {});
        assert!(needs_restart(&running(), &empty, &Env::default(), Path::new("/home/me")).is_empty());
    }

    #[test]
    fn an_environment_variable_settles_the_field_it_overrides() {
        let after = saved(|config| {
            config.port = Some(4800);
            config.host = Some("0.0.0.0".to_string());
        });
        let env = Env::from_pairs(&[("PORT", "4800"), ("HOST", "0.0.0.0")]);
        // The variables win, so config.yml's new values change nothing a restart could apply.
        assert!(needs_restart(&running(), &after, &env, Path::new("/home/me")).is_empty());
        assert_eq!(env_overrides(&env), vec!["port", "host"]);
    }

    #[test]
    fn a_new_host_and_login_wait_for_a_restart() {
        let after = saved(|config| {
            config.host = Some("0.0.0.0".to_string());
            config.auth = Some(AuthBlock {
                username: Some("me".to_string()),
                password: Some("pw".to_string()),
            });
        });
        assert_eq!(
            needs_restart(&running(), &after, &Env::default(), Path::new("/home/me")),
            vec!["host", "username", "password"]
        );
        // Back to loopback with no login: the running server already is that.
        let cleared = saved(|_| {});
        assert!(needs_restart(&running(), &cleared, &Env::default(), Path::new("/home/me")).is_empty());
        // An auth block with an empty username is not a username change.
        let nameless = saved(|config| {
            config.auth = Some(AuthBlock {
                username: None,
                password: None,
            });
        });
        assert!(needs_restart(&running(), &nameless, &Env::default(), Path::new("/home/me")).is_empty());
    }

    #[test]
    fn tailscale_logins_and_allowed_hosts_compare_normalized() {
        let mut before = running();
        before.allowed_hosts = vec!["box.tail.ts.net".to_string()];
        before.allowed_tailscale_users = vec!["me@example.com".to_string()];
        let same = saved(|config| {
            config.allowed_hosts = Some(vec!["Box.Tail.ts.net".to_string()]);
            config.allowed_tailscale_users = Some(vec!["Me@Example.com".to_string()]);
        });
        assert!(needs_restart(&before, &same, &Env::default(), Path::new("/home/me")).is_empty());
        let other = saved(|config| {
            config.allowed_hosts = Some(vec!["box.tail.ts.net".to_string()]);
            config.allowed_tailscale_users = Some(vec!["someone@else.com".to_string()]);
        });
        assert_eq!(
            needs_restart(&before, &other, &Env::default(), Path::new("/home/me")),
            vec!["allowedTailscaleUsers"]
        );
        // An entry startup would refuse is a change this server has not applied.
        let broken = saved(|config| {
            config.allowed_hosts = Some(vec!["bad host/path".to_string()]);
            config.allowed_tailscale_users = Some(vec!["me@example.com".to_string()]);
        });
        assert_eq!(
            needs_restart(&before, &broken, &Env::default(), Path::new("/home/me")),
            vec!["allowedHosts"]
        );
    }

    #[test]
    fn env_overrides_name_the_fields_the_environment_sets() {
        let env = Env::from_pairs(&[
            ("AUTH_PASSWORD", "pw"),
            ("PORT", "4900"),
            ("AWUI_HERDR", "0"),
            ("TYPESAFE_API_KEY", "key"),
            // Not a field the dialog shows: it only chooses which theme file the server reads.
            ("THEME_FILE", "/tmp/theme.yml"),
        ]);
        assert_eq!(
            env_overrides(&env),
            vec!["port", "hasPassword", "herdr", "hasJevKey"]
        );
        assert!(env_overrides(&Env::default()).is_empty());
    }

    #[test]
    fn running_settings_keep_the_auth_the_file_stated_at_startup() {
        let config = ServerConfig {
            port: 4783,
            host: BindHost::Lan,
            credentials_file: PathBuf::from("/home/me/.local/state/awui/credentials.json"),
            login: None,
            workspace_roots: vec![PathBuf::from("/home/me/code")],
            allowed_hosts: vec!["box.tail.ts.net".to_string()],
            allowed_tailscale_users: vec!["me@example.com".to_string()],
            harnesses: vec!["fake".to_string()],
            acp_agents: Vec::new(),
            config_dir: Some(PathBuf::from("/home/me/.config/awui")),
            theme_file: PathBuf::from("/home/me/.config/awui/theme.yml"),
            theme_file_explicit: false,
            state_dir: PathBuf::from("/home/me/.local/state/awui"),
            home: PathBuf::from("/home/me"),
        };
        let startup = UserConfig {
            auth: Some(AuthBlock {
                username: Some("me".to_string()),
                password: Some("pw".to_string()),
            }),
            ..Default::default()
        };
        let before = RunningSettings::of(&config, Some(&startup));
        assert_eq!(before.host, "0.0.0.0");
        assert_eq!(before.username, "me");
        assert_eq!(before.password.as_deref(), Some("pw"));
        assert_eq!(before.workspace_roots, config.workspace_roots);
        // A server that read no settings file starts from no login, with the defaults.
        let blank = RunningSettings::of(&config, None);
        assert_eq!(blank.username, "");
        assert_eq!(blank.password, None);
        // A save that leaves the file's own values as they were has nothing waiting.
        let after = UserConfig {
            port: Some(4783),
            host: Some("0.0.0.0".to_string()),
            workspace_roots: Some(vec!["/home/me/code".to_string()]),
            allowed_hosts: Some(vec!["box.tail.ts.net".to_string()]),
            allowed_tailscale_users: Some(vec!["me@example.com".to_string()]),
            ..startup
        };
        assert!(needs_restart(&before, &after, &Env::default(), Path::new("/home/me")).is_empty());
    }
}
