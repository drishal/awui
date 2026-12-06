//! Editing `config.yml` from the Settings dialog (`src/server/settings.ts`): the
//! saved keys are rewritten in place, so comments and keys this port does not know
//! survive a save. A value the schema would refuse is refused before any write.
use std::path::Path;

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

/// The running configuration after a save, for the response's `restartPending`.
pub fn needs_restart(
    before: &crate::config::ServerConfig,
    after: &UserConfig,
) -> Vec<&'static str> {
    let mut out = Vec::new();
    if after.port.is_some_and(|port| port as u16 != before.port) {
        out.push("port");
    }
    if after
        .host
        .as_deref()
        .is_some_and(|host| host != before.host.as_str())
    {
        out.push("host");
    }
    out
}

/// The settings folder's config.yml.
pub fn config_file(dir: Option<&Path>) -> Option<std::path::PathBuf> {
    dir.map(|dir| dir.join(crate::user_config::CONFIG_FILE))
}

/// The environment's own overrides, for the dialog's `envOverrides`.
pub fn env_overrides(env: &Env) -> Vec<&'static str> {
    const PAIRS: [(&str, &str); 8] = [
        ("PORT", "port"),
        ("HOST", "host"),
        ("AUTH_USERNAME", "username"),
        ("AUTH_PASSWORD", "password"),
        ("WORKSPACE_ROOTS", "workspaceRoots"),
        ("ALLOWED_HOSTS", "allowedHosts"),
        ("ALLOWED_TAILSCALE_USERS", "allowedTailscaleUsers"),
        ("THEME_FILE", "theme"),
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
}
