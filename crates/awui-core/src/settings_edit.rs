//! Editing `config.yml` from the Settings dialog (`src/server/settings.ts`): the
//! saved keys are rewritten in place, so comments and keys this port does not know
//! survive a save. A value the schema would refuse is refused before any write.
use std::path::{Path, PathBuf};

use crate::config::Env;
use crate::user_config::UserConfig;

/// The keys a save may set, in the file's own spelling.
fn yaml_key(name: &str) -> Option<&'static str> {
    Some(match name {
        "theme" => "theme",
        "themeScheme" => "theme_scheme",
        "textScale" => "text_scale",
        "chatWidth" => "chat_width",
        "density" => "density",
        "sidebarStyle" => "sidebar_style",
        "sidebarLayout" => "sidebar_layout",
        "toolStyle" => "tool_style",
        "statusPlace" => "status_place",
        "followupMode" => "followup_mode",
        "autoResume" => "auto_resume",
        "promptSuggestions" => "prompt_suggestions",
        "modelScores" => "model_scores",
        "font" => "font",
        "tuiIcons" => "tui_icons",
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
        "voiceProvider" => "voice.provider",
        "voiceEndpoint" => "voice.endpoint",
        "voiceModel" => "voice.model",
        "voiceSpeakModel" => "voice.speak_model",
        "voiceSpeakVoice" => "voice.speak_voice",
        "voiceWhisperModel" => "voice.whisper_model",
        "voiceLanguage" => "voice.language",
        "voiceShortcutMode" => "voice.shortcut_mode",
        "voiceApiKey" => "voice.api_key",
        "normalizerEnabled" => "normalizer.enabled",
        "normalizerBackend" => "normalizer.backend",
        "normalizerEndpoint" => "normalizer.endpoint",
        "normalizerJevBaseUrl" => "normalizer.jev_base_url",
        "normalizerJevModel" => "normalizer.jev_model",
        "normalizerCloudflareAccountId" => "normalizer.cloudflare_account_id",
        "normalizerMinChoiceProbability" => "normalizer.min_choice_probability",
        "normalizerMinNoul" => "normalizer.min_noul",
        "normalizerCache" => "normalizer.cache",
        "normalizerTimeoutMs" => "normalizer.timeout_ms",
        "normalizerAllowFreeText" => "normalizer.allow_free_text",
        "normalizerDecisionModel" => "normalizer.decision_model",
        "normalizerAgentHarness" => "normalizer.agent_harness",
        "normalizerAgentModel" => "normalizer.agent_model",
        "normalizerApiBaseUrl" => "normalizer.api_base_url",
        "normalizerApiModel" => "normalizer.api_model",
        "normalizerLiveProgress" => "normalizer.live_progress",
        "normalizerRequestsPerHour" => "normalizer.requests_per_hour",
        "memoryEnabled" => "memory.enabled",
        "memoryDir" => "memory.dir",
        "memoryWebEnabled" => "memory.web.enabled",
        "memoryWebHarnesses" => "memory.web.harnesses",
        "memoryCaptureEnabled" => "memory.capture.enabled",
        "memoryCaptureModel" => "memory.capture.model",
        "memoryCaptureBaseUrl" => "memory.capture.base_url",
        "memoryCaptureApiKey" => "memory.capture.api_key",
        "memoryCaptureMaxPerHour" => "memory.capture.max_per_hour",
        "memoryCaptureTtlDays" => "memory.capture.ttl_days",
        "linkName" => "link.name",
        "linkReachableOn" => "link.reachable_on",
        "linkEnabled" => "link.enabled",
        "orchestrationEnabled" => "orchestration.enabled",
        "orchestrationAllowedModels" => "orchestration.allowedModels",
        "orchestrationDeniedModels" => "orchestration.deniedModels",
        "harnessOrder" => "harnesses.order",
        "harnessesOff" => "harnesses.disabled",
        "harnessCheckMinutes" => "harnesses.check_minutes",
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
    /// A combination the file may not hold (the normalizer on without its endpoint).
    Invalid,
    /// The page saved over a list someone else changed after it loaded (an agent's `role_propose`).
    Conflict,
}

impl SettingsError {
    fn schema(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            kind: SettingsErrorKind::Schema,
        }
    }

    fn conflict(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            kind: SettingsErrorKind::Conflict,
        }
    }

    fn invalid(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            kind: SettingsErrorKind::Invalid,
        }
    }
}

impl std::fmt::Display for SettingsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

/// A JSON value with every null field left out, so an unset field reads the same however a client spelled it.
fn without_nulls(value: &serde_json::Value) -> serde_json::Value {
    match value {
        serde_json::Value::Object(map) => serde_json::Value::Object(map.iter().filter(|(_, value)| !value.is_null()).map(|(key, value)| (key.clone(), without_nulls(value))).collect()),
        serde_json::Value::Array(items) => serde_json::Value::Array(items.iter().map(without_nulls).collect()),
        other => other.clone(),
    }
}

/// One YAML scalar: a plain string when safe, quoted when YAML needs it; numbers and booleans bare.
fn yaml_scalar(value: &serde_json::Value) -> Option<String> {
    match value {
        // Render ordinary words bare, as the reference YAML writer does. Reserved
        // scalars and strings YAML would reinterpret stay quoted.
        serde_json::Value::String(text) => match serde_norway::from_str::<serde_norway::Value>(text) {
            Ok(serde_norway::Value::String(parsed)) if parsed == *text && text.trim() == text && !text.starts_with([' ', '\'', '"', '[', ']', '{', '}', '#', '&', '*', '!', '|', '>', '%', '@', '`', '-', '?', ',']) => Some(text.clone()),
            _ => serde_norway::to_string(value).ok().map(|text| text.trim_end().to_string()),
        },
        serde_json::Value::Number(number) => Some(number.to_string()),
        serde_json::Value::Bool(flag) => Some(if *flag {
            "true".to_string()
        } else {
            "false".to_string()
        }),
        _ => None,
    }
}

/// One setting as the file writes it: a scalar on its key's line, or a block sequence.
enum LineValue {
    Scalar(String),
    List(Vec<String>),
}

/// A list item on its own line, bare unless it needs quoting.
fn yaml_item(value: &str) -> String {
    let bare = !value.is_empty()
        && value.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '.' | '_' | '-' | '*' | '@' | '+' | '='));
    if bare { value.to_string() } else { format!("\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\"")) }
}

/// Set one dotted path (`auth.username`) to a scalar or list, or delete it.
fn set_path(lines: &mut Vec<String>, key: &str, value: Option<LineValue>) {
    let (section, leaf) = match key.split_once('.') {
        Some((section, leaf)) => (Some(section), leaf),
        None => (None, key),
    };
    let leaf_indent = if section.is_some() { "  " } else { "" };
    let list_indent = "  ";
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
            (Some(offset), Some(LineValue::Scalar(value))) => {
                lines[from + offset] = format!("{leaf_indent}{leaf}: {value}")
            }
            (Some(offset), Some(LineValue::List(items))) => {
                let at = from + offset;
                let mut rendered = vec![format!("{leaf_indent}{leaf}:")];
                rendered.extend(items.iter().map(|item| format!("{leaf_indent}{list_indent}- {}", yaml_item(item))));
                // A shorter replacement must remove the old sequence's last items too.
                let mut end = at + 1;
                while end < lines.len() && lines[end].starts_with(&format!("{leaf_indent}{list_indent}- ")) {
                    end += 1;
                }
                lines.splice(at..end, rendered);
            }
            (Some(offset), None) => {
                let at = from + offset;
                let mut end = at + 1;
                // A nested key owns its indented block too: leaving list items
                // behind would attach them to the next key or make invalid YAML.
                while end < lines.len() && (lines[end].starts_with(&format!("{leaf_indent}{list_indent}")) || lines[end].trim().is_empty()) { end += 1; }
                lines.drain(at..end);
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
                match value {
                    LineValue::Scalar(value) => lines.insert(at, format!("{leaf_indent}{leaf}: {value}")),
                    LineValue::List(items) => {
                        let mut rendered = vec![format!("{leaf_indent}{leaf}:")];
                        rendered.extend(items.iter().map(|item| format!("{leaf_indent}{list_indent}- {}", yaml_item(item))));
                        lines.splice(at..at, rendered);
                    }
                }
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
            Some(LineValue::Scalar(value)) => lines[at] = format!("{key}: {value}"),
            Some(LineValue::List(items)) => {
                let mut rendered = vec![format!("{key}:")];
                rendered.extend(items.iter().map(|item| format!("  - {}", yaml_item(item))));
                lines.splice(at..=at, rendered);
            }
            None => {
                lines.remove(at);
            }
        },
        None => {
            match value {
                Some(LineValue::Scalar(value)) => lines.push(format!("{key}: {value}")),
                Some(LineValue::List(items)) => {
                    lines.push(format!("{key}:"));
                    lines.extend(items.iter().map(|item| format!("  - {}", yaml_item(item))));
                }
                None => {}
            }
        }
    }
}

/// A whole top-level key's block: its line and every indented (or sequence) line under it.
fn block_range(lines: &[String], key: &str) -> Option<(usize, usize)> {
    let header = format!("{key}:");
    let from = lines.iter().position(|line| {
        let trimmed = line.trim_end();
        trimmed == header || trimmed.starts_with(&format!("{header} "))
    })?;
    let mut to = from + 1;
    while to < lines.len()
        && (lines[to].starts_with(' ')
            || lines[to].starts_with("- ")
            || lines[to].trim().is_empty())
    {
        to += 1;
    }
    Some((from, to))
}

/// Replace (or remove) one top-level key's whole block with rendered YAML.
fn replace_block(lines: &mut Vec<String>, key: &str, rendered: Option<String>) {
    match (block_range(lines, key), rendered) {
        (Some((from, to)), Some(text)) => {
            let replacement: Vec<String> = text.lines().map(str::to_string).collect();
            lines.splice(from..to, replacement);
        }
        (Some((from, to)), None) => {
            lines.drain(from..to);
        }
        (None, Some(text)) => {
            if lines.last().is_some_and(|line| !line.trim().is_empty()) {
                lines.push(String::new());
            }
            lines.extend(text.lines().map(str::to_string));
        }
        (None, None) => {}
    }
}

/// `key:` and its value rendered as block YAML (sequences and maps included).
fn rendered_key(key: &str, value: serde_json::Value) -> Result<String, SettingsError> {
    let mut object = serde_json::Map::new();
    object.insert(key.to_string(), value);
    serde_norway::to_string(&serde_json::Value::Object(object))
        .map_err(|error| SettingsError::schema(format!("{key}: could not be written: {error}")))
}

/// Update built-in launch blocks in place: an empty block disappears, while ACP agents,
/// instances, list preferences, and comments outside the replaced blocks stay untouched.
fn replace_launch_blocks(lines: &mut Vec<String>, launch: &[(String, crate::user_config::HarnessLaunchFile)]) -> Result<(), SettingsError> {
    let replacements = crate::user_config::launch_yaml(launch).map_err(SettingsError::schema)?;
    let replacements = replacements.as_object().expect("launch_yaml always returns an object");
    for id in crate::user_config::LAUNCH_HARNESS_IDS {
        let header = format!("harnesses:");
        let section = block_range(lines, "harnesses");
        let target = section.and_then(|(from, to)| {
            (from + 1..to).find_map(|at| {
                let prefix = format!("  {id}:");
                (lines[at].trim_end() == prefix || lines[at].starts_with(&format!("{prefix} "))).then_some((at, {
                    let mut end = at + 1;
                    while end < to && (lines[end].starts_with("    ") || lines[end].trim().is_empty()) { end += 1; }
                    end
                }))
            })
        });
        if let Some((from, to)) = target {
            lines.drain(from..to);
        }
        let Some(value) = replacements.get(id) else { continue };
        let rendered = rendered_key(id, value.clone())?;
        let added: Vec<String> = rendered.lines().map(|line| format!("  {line}")).collect();
        let at = match block_range(lines, "harnesses") {
            Some((_, to)) => to,
            None => {
                lines.push(header);
                lines.len()
            }
        };
        lines.splice(at..at, added);
    }
    // The map goes with its last launch only when no ACP, instance, or ordering member remains.
    if let Some((from, to)) = block_range(lines, "harnesses")
        && !lines[from + 1..to].iter().any(|line| !line.trim().is_empty())
    {
        lines.drain(from..to);
    }
    Ok(())
}
/// Replace `orchestration.roles` in its own block. The reference YAML writer re-renders every key
/// in this block (including spacing in inline lists); siblings keep their order and all keys outside
/// `roles` keep their parsed values. Empty roles leave no key, and an empty block disappears.
fn replace_orchestration_roles(lines: &mut Vec<String>, roles: &[awui_api::DelegationRoleSettings]) -> Result<(), SettingsError> {
    let Some((section_start, section_end)) = block_range(lines, "orchestration") else {
        if roles.is_empty() { return Ok(()); }
        let rendered = rendered_key("orchestration", serde_json::json!({"roles": roles}))?;
        lines.extend(rendered.lines().map(str::to_string));
        normalize_orchestration_inline_lists(lines);
        return Ok(());
    };
    let roles_at = (section_start + 1..section_end).find_map(|at| {
        (lines[at].trim_end() == "  roles:" || lines[at].starts_with("  roles: ")).then_some(at)
    });
    if let Some(from) = roles_at {
        let mut end = from + 1;
        // Sequence entries under the two-space key are also nested content; stop only at the next sibling key.
        while end < section_end && (lines[end].starts_with("  ") || lines[end].trim().is_empty()) { end += 1; }
        lines.drain(from..end);
    }
    let (current_start, current_end) = block_range(lines, "orchestration").expect("the orchestration block still exists");
    if roles.is_empty() {
        if !lines[current_start + 1..current_end].iter().any(|line| !line.trim().is_empty()) { lines.drain(current_start..current_end); }
        return Ok(());
    }
    let rendered = rendered_key("roles", serde_json::to_value(roles).map_err(|error| SettingsError::schema(error.to_string()))?)?;
    let added = rendered.lines().map(|line| if line.trim().is_empty() { String::new() } else { format!("  {line}") }).collect::<Vec<_>>();
    // Insert after the existing members, which have all survived the removal above.
    lines.splice(current_end..current_end, added);
    normalize_orchestration_inline_lists(lines);
    Ok(())
}

/// Inline model globs in this block correspond to YAML flow nodes that `yaml` puts through JSON.
/// Keep the form inline, including its conventional spaces, without treating values as YAML text.
fn normalize_orchestration_inline_lists(lines: &mut [String]) {
    for line in lines {
        let Some((key, after)) = line.split_once(':') else { continue };
        if key != "  allowedModels" && key != "  deniedModels" { continue; }
        let text = after.trim();
        if !(text.starts_with('[') && text.ends_with(']')) { continue; }
        let parsed = serde_norway::from_str::<serde_json::Value>(text).ok();
        let Some(entries) = parsed.and_then(|value| value.as_array().cloned()) else { continue };
        let values = entries.iter().filter_map(serde_json::Value::as_str).collect::<Vec<_>>();
        if values.len() != entries.len() { continue; }
        let joined = values.iter().map(|value| {
            let needs_quotes = value.is_empty() || value.contains([':', '#', ',', '[', ']', '{', '}', '"', '\'']) || value.trim() != *value || value.starts_with(['-', '?', '!', '&', '*']);
            if needs_quotes { serde_json::to_string(value).unwrap_or_else(|_| format!("\"{value}\"")) } else { (*value).to_string() }
        }).collect::<Vec<_>>();
        *line = format!("{key}: [ {} ]", joined.join(", "));
    }
}

/// Replace `harnesses.instances` without disturbing its siblings, and render the list
/// exactly as config.yml holds it, without disturbing the other members of `harnesses:`.
fn replace_instances(lines: &mut Vec<String>, entries: &[crate::user_config::HarnessInstance]) -> Result<(), SettingsError> {
    let Some(section) = block_range(lines, "harnesses") else {
        if entries.is_empty() { return Ok(()); }
        let rendered = rendered_key("harnesses", serde_json::json!({"instances": entries}))?;
        lines.extend(rendered.lines().map(str::to_string));
        return Ok(());
    };
    let (section_start, section_end) = section;
    let target = (section_start + 1..section_end).find_map(|at| {
        (lines[at].trim_end() == "  instances:" || lines[at].starts_with("  instances: ")).then_some((at, {
            let mut end = at + 1;
            // A sequence may sit four or six spaces below its key depending on the writer.
            while end < section_end && (lines[end].starts_with("  ") || lines[end].trim().is_empty()) { end += 1; }
            end
        }))
    });
    if let Some((from, to)) = target { lines.drain(from..to); }
    if !entries.is_empty() {
        let rendered = rendered_key("instances", serde_json::to_value(entries).map_err(|error| SettingsError::schema(error.to_string()))?)?;
        let added: Vec<String> = rendered.lines().map(|line| {
            // Include the member's header; the entries and descendants belong
            // underneath it. `block_range` later finds its whole nested block.
            if line == "instances:" { format!("  {line}") }
            else if let Some(item) = line.strip_prefix("- ") { format!("    - {item}") }
            else { format!("    {line}") }
        }).collect();
        let at = block_range(lines, "harnesses").map(|(_, to)| to).unwrap_or(lines.len());
        lines.splice(at..at, added);
    }
    if let Some((from, to)) = block_range(lines, "harnesses")
        && !lines[from + 1..to].iter().any(|line| !line.trim().is_empty())
    { lines.drain(from..to); }
    Ok(())
}

fn model_keys_patch(
    value: Option<&serde_json::Value>,
    max: usize,
    what: &str,
) -> Result<Vec<String>, SettingsError> {
    let Some(value) = value.filter(|value| !value.is_null()) else {
        return Ok(Vec::new());
    };
    let Some(items) = value.as_array() else {
        return Err(SettingsError::schema(format!("modelPrefs.{what}: must be a list")));
    };
    if items.len() > max {
        return Err(SettingsError::schema(format!(
            "modelPrefs.{what}: at most {max} models"
        )));
    }
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let Some(key) = item.as_str().filter(|key| crate::user_config::is_model_key(key)) else {
            return Err(SettingsError::schema(format!(
                "modelPrefs.{what}: each model is a provider/id key"
            )));
        };
        out.push(key.trim().to_string());
    }
    Ok(out)
}

/// The patch's one harness block, replaced whole.
fn model_prefs_patch(
    value: &serde_json::Value,
) -> Result<(String, crate::user_config::ModelPrefs), SettingsError> {
    let Some(object) = value.as_object() else {
        return Err(SettingsError::schema("modelPrefs: must be an object"));
    };
    let Some(harness) = object
        .get("harness")
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|harness| crate::user_config::is_harness_id(harness))
    else {
        return Err(SettingsError::schema("modelPrefs.harness: a harness id is required"));
    };
    let favorites = model_keys_patch(object.get("favorites"), 32, "favorites")?;
    let hidden = model_keys_patch(object.get("hidden"), 500, "hidden")?;
    let custom = match object.get("custom").filter(|value| !value.is_null()) {
        None => Vec::new(),
        Some(serde_json::Value::Array(items)) => {
            if items.len() > 64 {
                return Err(SettingsError::schema("modelPrefs.custom: at most 64 models"));
            }
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                let Some(entry) = item.as_object() else {
                    return Err(SettingsError::schema("modelPrefs.custom: must be a list of objects"));
                };
                let Some(key) = entry
                    .get("key")
                    .and_then(serde_json::Value::as_str)
                    .filter(|key| crate::user_config::is_model_key(key))
                else {
                    return Err(SettingsError::schema("modelPrefs.custom: each model needs a provider/id key"));
                };
                let name = match entry.get("name") {
                    None | Some(serde_json::Value::Null) => None,
                    Some(serde_json::Value::String(name)) if (1..=96).contains(&name.trim().chars().count()) => {
                        Some(name.trim().to_string())
                    }
                    Some(_) => {
                        return Err(SettingsError::schema("modelPrefs.custom: a name is 1-96 characters"));
                    }
                };
                out.push(crate::user_config::CustomModel {
                    key: key.trim().to_string(),
                    name,
                });
            }
            out
        }
        Some(_) => return Err(SettingsError::schema("modelPrefs.custom: must be a list")),
    };
    Ok((
        harness.to_string(),
        crate::user_config::ModelPrefs { favorites, hidden, custom },
    ))
}

fn models_json(
    models: &std::collections::BTreeMap<String, crate::user_config::ModelPrefs>,
) -> serde_json::Value {
    let mut map = serde_json::Map::new();
    for (id, prefs) in models {
        let mut entry = serde_json::Map::new();
        if !prefs.favorites.is_empty() {
            entry.insert("favorites".to_string(), serde_json::json!(prefs.favorites));
        }
        if !prefs.hidden.is_empty() {
            entry.insert("hidden".to_string(), serde_json::json!(prefs.hidden));
        }
        if !prefs.custom.is_empty() {
            entry.insert("custom".to_string(), serde_json::json!(prefs.custom));
        }
        // Only a block with something in it; the picker's own filter reads the same way.
        if !entry.is_empty() {
            map.insert(id.clone(), serde_json::Value::Object(entry));
        }
    }
    serde_json::Value::Object(map)
}

fn agent_profiles_patch(
    value: &serde_json::Value,
) -> Result<Vec<crate::user_config::AgentProfile>, SettingsError> {
    let Some(items) = value.as_array() else {
        return Err(SettingsError::schema("agentProfiles: must be a list"));
    };
    if items.len() > 64 {
        return Err(SettingsError::schema("agentProfiles: at most 64 profiles"));
    }
    let mut out: Vec<crate::user_config::AgentProfile> = Vec::with_capacity(items.len());
    for item in items {
        let Some(entry) = item.as_object() else {
            return Err(SettingsError::schema("agentProfiles: each profile is an object"));
        };
        let required = |key: &str, max: usize| -> Result<String, SettingsError> {
            match entry.get(key).and_then(serde_json::Value::as_str).map(str::trim) {
                Some(text) if !text.is_empty() && text.chars().count() <= max => Ok(text.to_string()),
                _ => Err(SettingsError::schema(format!(
                    "agentProfiles: {key} is 1-{max} characters"
                ))),
            }
        };
        let optional = |key: &str, max: usize| -> Result<Option<String>, SettingsError> {
            match entry.get(key) {
                None | Some(serde_json::Value::Null) => Ok(None),
                Some(serde_json::Value::String(text))
                    if !text.trim().is_empty() && text.trim().chars().count() <= max =>
                {
                    Ok(Some(text.trim().to_string()))
                }
                Some(_) => Err(SettingsError::schema(format!(
                    "agentProfiles: {key} is 1-{max} characters"
                ))),
            }
        };
        let profile = crate::user_config::AgentProfile {
            name: required("name", 64)?,
            harness: required("harness", 64)?,
            model: optional("model", 512)?,
            thinking: optional("thinking", 64)?,
            permission_mode: optional("permissionMode", 64)?,
            note: optional("note", 200)?,
        };
        if out
            .iter()
            .any(|seen| seen.name.to_lowercase() == profile.name.to_lowercase())
        {
            return Err(SettingsError::schema(format!(
                "agentProfiles: \"{}\" is already defined",
                profile.name
            )));
        }
        out.push(profile);
    }
    Ok(out)
}

fn agent_profiles_json(profiles: &[crate::user_config::AgentProfile]) -> serde_json::Value {
    serde_json::Value::Array(
        profiles
            .iter()
            .map(|profile| {
                let mut entry = serde_json::Map::new();
                entry.insert("name".to_string(), serde_json::json!(profile.name));
                entry.insert("harness".to_string(), serde_json::json!(profile.harness));
                if let Some(model) = &profile.model {
                    entry.insert("model".to_string(), serde_json::json!(model));
                }
                if let Some(thinking) = &profile.thinking {
                    entry.insert("thinking".to_string(), serde_json::json!(thinking));
                }
                if let Some(mode) = &profile.permission_mode {
                    entry.insert("permission_mode".to_string(), serde_json::json!(mode));
                }
                if let Some(note) = &profile.note {
                    entry.insert("note".to_string(), serde_json::json!(note));
                }
                serde_json::Value::Object(entry)
            })
            .collect(),
    )
}

/// The normalizer's write-only keys: "" keeps the stored one, "-" clears it.
fn normalizer_secret(name: &str) -> Option<&'static str> {
    Some(match name {
        "normalizerJevApiKey" => "normalizer.jev_api_key",
        "normalizerCommandCodeApiKey" => "normalizer.command_code_api_key",
        "normalizerCloudflareApiToken" => "normalizer.cloudflare_api_token",
        "normalizerApiKey" => "normalizer.api_key",
        _ => return None,
    })
}

/// The schema's own refusals for the normalizer's scalar fields, before anything is written.
fn check_normalizer_patch(name: &str, value: &serde_json::Value) -> Result<(), SettingsError> {
    let schema = || SettingsError::schema(format!("{name}: is not a value this server accepts"));
    match name {
        "normalizerEnabled" | "normalizerCache" | "normalizerAllowFreeText" | "normalizerLiveProgress" => {
            if !value.is_boolean() {
                return Err(schema());
            }
        }
        "normalizerBackend" => {
            if !value.as_str().is_some_and(|backend| crate::user_config::NORMALIZER_BACKENDS.contains(&backend)) {
                return Err(schema());
            }
        }
        "normalizerEndpoint" | "normalizerApiBaseUrl" => {
            if !value.as_str().is_some_and(|text| text.chars().count() <= 2048) {
                return Err(schema());
            }
        }
        "normalizerJevBaseUrl" => {
            if !value.as_str().is_some_and(|text| text.chars().count() <= 2048) {
                return Err(schema());
            }
        }
        "normalizerAgentHarness" => {
            if !value.as_str().is_some_and(|text| text.chars().count() <= 64) { return Err(schema()); }
        }
        "normalizerAgentModel" | "normalizerApiModel" => {
            if !value.as_str().is_some_and(|text| text.chars().count() <= 256) { return Err(schema()); }
        }
        "normalizerRequestsPerHour" => {
            if !value.as_u64().is_some_and(|number| (1..=500).contains(&number)) { return Err(schema()); }
        }
        "normalizerJevModel" | "normalizerDecisionModel" => {
            if !value.as_str().is_some_and(|text| text.chars().count() <= 128) {
                return Err(schema());
            }
        }
        "normalizerCloudflareAccountId" => {
            if !value.as_str().is_some_and(|text| text.chars().count() <= 128) {
                return Err(schema());
            }
        }
        "normalizerMinChoiceProbability" | "normalizerMinNoul" => {
            if !value
                .as_f64()
                .is_some_and(|number| (0.05..=1.0).contains(&number))
            {
                return Err(schema());
            }
        }
        "normalizerTimeoutMs" => {
            if !value.is_null()
                && !value
                    .as_i64()
                    .is_some_and(|number| (100..=5000).contains(&number))
            {
                return Err(schema());
            }
        }
        "memoryEnabled" => {
            if !value.is_boolean() { return Err(schema()); }
        }
        "memoryDir" => {
            if !value.as_str().is_some_and(|text| text.trim().chars().count() <= 2048) { return Err(schema()); }
        }
        "memoryWebEnabled" | "memoryCaptureEnabled" => {
            if !value.is_boolean() { return Err(schema()); }
        }
        "memoryWebHarnesses" => {
            let Some(table) = value.as_object() else { return Err(schema()); };
            if table.len() > 64 { return Err(schema()); }
            for (id, choice) in table {
                if !crate::user_config::valid_harness_ref(id.trim()) || !choice.as_str().is_some_and(|choice| matches!(choice, "auto" | "on" | "off")) { return Err(schema()); }
            }
        }
        "memoryCaptureModel" => {
            if !value.as_str().is_some_and(|text| text.trim().chars().count() <= 128) { return Err(schema()); }
        }
        "memoryCaptureBaseUrl" => {
            if !value.as_str().is_some_and(|text| text.trim().chars().count() <= 2048) { return Err(schema()); }
        }
        "memoryCaptureApiKey" => {
            if !value.as_str().is_some_and(|text| text.chars().count() <= 512) { return Err(schema()); }
        }
        "memoryCaptureMaxPerHour" => {
            if !value.as_i64().is_some_and(|n| (1..=200).contains(&n)) { return Err(schema()); }
        }
        "memoryCaptureTtlDays" => {
            if !value.as_i64().is_some_and(|n| (0..=3650).contains(&n)) { return Err(schema()); }
        }
        "linkName" => {
            if !value.as_str().is_some_and(|text| !text.trim().is_empty() && text.chars().count()<=128) { return Err(schema()); }
        }
        "linkEnabled" => {
            if !value.is_boolean() { return Err(schema()); }
        }
        "linkReachableOn" => {
            let valid=value.as_str().is_some_and(|text| text=="tailscale"||text=="network"||text.parse::<std::net::SocketAddr>().is_ok());
            if !valid { return Err(schema()); }
        }
        _ => {}
    }
    Ok(())
}

/// On with an agent, an API or your own server that is not named yet sends nowhere: the save is refused, as the
/// TypeScript server refuses it. A decision service without a key is allowed, for the key may come from the environment.
fn normalizer_problem(config: &crate::user_config::UserConfig) -> Option<String> {
    let file = config.normalizer.as_ref()?;
    if file.enabled != Some(true) {
        return None;
    }
    let text = |value: &Option<String>| value.as_deref().unwrap_or("").trim().to_string();
    let endpoint = text(&file.endpoint);
    let backend = file.backend.as_deref().unwrap_or(if endpoint.is_empty() { "chat" } else { "local-clef-flash" });
    crate::user_config::normalizer_unnamed(backend, &endpoint, &text(&file.agent_harness), (&text(&file.api_base_url), &text(&file.api_model)))
}

/// Drop a nested section (`memory.web`, `memory.capture`) when it holds no keys; `set_path` already drops its parent when it is the last child.
fn remove_empty_section(lines: &mut Vec<String>, parent: &str, child: &str) {
    let Some((from, to)) = block_range(lines, parent) else { return };
    let header = format!("  {child}:");
    let Some(at) = (from + 1..to).find(|&at| lines[at].trim_end() == header) else { return };
    let mut end = at + 1;
    while end < to && (lines[end].starts_with("    ") || lines[end].trim().is_empty()) { end += 1; }
    if lines[at + 1..end].iter().all(|line| line.trim().is_empty()) {
        lines.drain(at..end);
    }
}

/// A nested section's line range: its header at `indent` spaces inside [from, to), plus its indented body.
fn nested_range(lines: &[String], from: usize, to: usize, indent: usize, name: &str) -> Option<(usize, usize)> {
    let pad = " ".repeat(indent);
    let header = format!("{pad}{name}:");
    let at = (from..to).find(|&at| lines[at].trim_end() == header)?;
    let mut end = at + 1;
    while end < to && (lines[end].starts_with(&format!("{pad}  ")) || lines[end].trim().is_empty()) { end += 1; }
    Some((at, end))
}

/// Remove one nested memory key (`memory.capture.model`, `memory.web.harnesses`), its indented block,
/// and each parent section left empty, innermost first then `memory:`.
fn remove_dotted(lines: &mut Vec<String>, key: &str) {
    let parts: Vec<&str> = key.split('.').collect();
    if parts.len() != 3 || parts[0] != "memory" { return; }
    let Some((web_at, web_end)) = nested_range(lines, 0, lines.len(), 2, parts[1]) else { return };
    let prefix = format!("    {}:", parts[2]);
    let Some(at) = (web_at + 1..web_end).find(|&at| lines[at].trim_start().starts_with(&format!("{}:", parts[2])) && lines[at].starts_with("    ")) else { return };
    let mut end = at + 1;
    while end < web_end && (lines[end].starts_with("      ") || lines[end].trim().is_empty()) { end += 1; }
    lines.drain(at..end);
    // Drop the child section if it is now empty, then `memory:` if it is.
    let (child_at, child_end) = nested_range(lines, 0, lines.len(), 2, parts[1]).unwrap_or((web_at, web_at));
    if child_at < child_end && lines[child_at + 1..child_end].iter().all(|line| line.trim().is_empty()) {
        lines.drain(child_at..child_end);
    }
    if let Some((from, to)) = block_range(lines, "memory")
        && lines[from + 1..to].iter().all(|line| line.trim().is_empty())
    {
        lines.drain(from..to);
    }
    let _ = prefix;
}

/// Replace a nested memory section's key block (`memory.web.harnesses`, `memory.web.enabled`),
/// creating the section headers when they are missing.
fn replace_dotted_block(lines: &mut Vec<String>, section: &str, leaf: &str, block: Vec<String>) {
    let Some((from, to)) = block_range(lines, "memory") else {
        lines.push("memory:".to_string());
        lines.push(format!("  {section}:"));
        lines.extend(block);
        return;
    };
    let (child_at, child_end) = match nested_range(lines, from, to, 2, section) {
        Some(range) => range,
        None => {
            lines.splice(to..to, [format!("  {section}:")]);
            let at = to + 1;
            lines.splice(at..at, block);
            return;
        }
    };
    let prefix = format!("    {leaf}:");
    if let Some(at) = (child_at + 1..child_end).find(|&at| lines[at].trim_end() == prefix || lines[at].starts_with(&format!("{prefix} "))) {
        let mut end = at + 1;
        while end < child_end && (lines[end].starts_with("      ") || lines[end].trim().is_empty()) { end += 1; }
        lines.splice(at..end, block);
    } else {
        lines.splice(child_end..child_end, block);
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
    // Read before replacing any block, including a missing config: defaults are the starting point.
    let existing = crate::user_config::read_user_config(file.parent())
        .map_err(|error| SettingsError::schema(error.0))?
        .map(|read| read.config)
        .unwrap_or_default();
    let yaml_text = text.clone();
    let yaml_doc: serde_norway::Value = serde_norway::from_str(&yaml_text).unwrap_or_default();
    let acp_ids = crate::user_config::reference_acp_ids(&yaml_doc);
    // The role list is saved whole, so a page that loaded before an agent saved a role must not drop it.
    if let Some(base) = patch.get("orchestrationRolesBase") {
        let current = serde_json::to_value(existing.orchestration.as_ref().map(|block| block.roles.clone()).unwrap_or_default()).unwrap_or_default();
        if without_nulls(base) != without_nulls(&current) {
            return Err(SettingsError::conflict("Delegation roles changed since Settings opened (an agent may have saved one). Reopen Settings to see them, then make the change again."));
        }
    }
    let mut working = existing.clone();
    if let Some(value) = patch.get("harnessInstances") {
        working.instances = crate::user_config::instance_entries_patch(value, &existing, &acp_ids).map_err(SettingsError::schema)?;
    }
    if patch.contains_key("harnessInstances") { replace_instances(&mut lines, &working.instances)?; }
    // A key belongs to the address it was typed for: a new address without a new key never gets the old one.
    if let Some(address) = patch.get("normalizerApiBaseUrl").and_then(serde_json::Value::as_str)
        && address.trim() != existing.normalizer.as_ref().and_then(|block| block.api_base_url.as_deref()).unwrap_or("").trim()
    {
        set_path(&mut lines, "normalizer.api_key", None);
    }
    let mut models = existing.models.clone();
    for (name, value) in patch {
        if name == "harnessInstances" || name == "orchestrationRolesBase" { continue; }
        if name == "acpAgents" {
            let entries=crate::user_config::acp_entries_patch(value,&existing).map_err(SettingsError::schema)?;
            set_path(&mut lines,"harnesses.acp",None);
            if let Some((from,to))=block_range(&lines,"harnesses") && !lines[from+1..to].iter().any(|line|!line.trim().is_empty()){lines.drain(from..to);}
            if !entries.is_empty() {
                let rendered=rendered_key("acp",serde_json::Value::Array(entries.iter().map(crate::user_config::acp_agent_json).collect()))?;
                let lines_to_add=rendered.lines().map(|line| {
                    if line == "acp:" { "  acp:".to_string() }
                    else if let Some(item) = line.strip_prefix("- ") { format!("    - {item}") }
                    else { format!("    {line}") }
                }).collect::<Vec<_>>();
                let at=match block_range(&lines,"harnesses") {Some((_,to))=>to,None=>{lines.push("harnesses:".to_string());lines.len()}};
                lines.splice(at..at,lines_to_add);
            }
            continue;
        }
        if name == "harnessCheckMinutes" {
            let Some(minutes) = value.as_i64().filter(|minutes|(0..=1440).contains(minutes)) else { return Err(SettingsError::schema("harnessCheckMinutes: must be an integer between 0 and 1440")); };
            let saved=(minutes!=0).then_some(LineValue::Scalar(minutes.to_string()));
            set_path(&mut lines,"harnesses.check_minutes",saved);
            continue;
        }
        if name == "harnessLaunch" {
            let launch = crate::user_config::launch_entries_patch(value, &working).map_err(SettingsError::schema)?;
            working.launch = launch.iter().filter(|(id, _)| crate::user_config::LAUNCH_HARNESS_IDS.contains(&id.as_str())).cloned().collect();
            working.instances = working.instances.iter().map(|entry| crate::user_config::HarnessInstance {
                id: entry.id.clone(), of: entry.of.clone(), name: entry.name.clone(),
                launch: launch.iter().find(|(id, _)| id == &entry.id).map(|(_, launch)| launch.clone()).unwrap_or_default(),
            }).collect();
            replace_launch_blocks(&mut lines, &working.launch)?;
            replace_instances(&mut lines, &working.instances)?;
            continue;
        }
        if name == "modelPrefs" {
            let (harness, prefs) = model_prefs_patch(value)?;
            if prefs.favorites.is_empty() && prefs.hidden.is_empty() && prefs.custom.is_empty() {
                models.remove(&harness);
            } else {
                models.insert(harness, prefs);
            }
            let rendered = if models.is_empty() {
                None
            } else {
                Some(rendered_key("models", models_json(&models))?)
            };
            replace_block(&mut lines, "models", rendered);
            continue;
        }
        if name == "fallbacks" {
            let settings = serde_json::from_value::<crate::user_config::FallbackSettings>(value.clone())
                .map_err(|error| SettingsError::schema(format!("fallbacks: {error}")))?
                .checked().map_err(|message| SettingsError::schema(format!("fallbacks: {message}")))?;
            replace_block(&mut lines, "fallbacks", Some(rendered_key("fallbacks", serde_json::json!(settings))?));
            continue;
        }
        if name == "agentProfiles" {
            let profiles = agent_profiles_patch(value)?;
            let rendered = if profiles.is_empty() {
                None
            } else {
                Some(rendered_key(
                    "agent_profiles",
                    agent_profiles_json(&profiles),
                )?)
            };
            replace_block(&mut lines, "agent_profiles", rendered);
            continue;
        }
        if name == "orchestrationRoles" {
            let roles = awui_api::delegation_roles_patch(value).map_err(SettingsError::schema)?;
            let roles = serde_json::from_value::<Vec<awui_api::DelegationRoleSettings>>(serde_json::Value::Array(roles)).map_err(|error| SettingsError::schema(error.to_string()))?;
            replace_orchestration_roles(&mut lines, &roles)?;
            continue;
        }
        if name == "memoryWebEnabled" {
            let enabled = value.as_bool().ok_or_else(|| SettingsError::schema("memoryWebEnabled: must be a boolean"))?;
            replace_dotted_block(&mut lines, "web", "enabled", vec![format!("    enabled: {enabled}")]);
            continue;
        }
        if name == "memoryWebHarnesses" {
            let table = value.as_object().ok_or_else(|| SettingsError::schema("memoryWebHarnesses: must be an object"))?;
            let kept: serde_json::Map<String, serde_json::Value> = table.iter().filter(|(_, choice)| choice.as_str() != Some("auto")).map(|(id, choice)| (id.trim().to_string(), choice.clone())).collect();
            if kept.is_empty() {
                remove_dotted(&mut lines, "memory.web.harnesses");
            } else {
                let mut block = vec!["    harnesses:".to_string()];
                for (id, choice) in &kept {
                    block.push(format!("      {}: {}", yaml_scalar(&serde_json::Value::String(id.clone())).unwrap_or_else(|| id.clone()), yaml_scalar(choice).unwrap_or_default()));
                }
                replace_dotted_block(&mut lines, "web", "harnesses", block);
            }
            continue;
        }
        if let Some(key) = yaml_key(name).filter(|key| key.starts_with("memory.capture.")) {
            let field = key.trim_start_matches("memory.capture.");
            if name == "memoryCaptureApiKey" {
                let text = value.as_str().ok_or_else(|| SettingsError::schema("memoryCaptureApiKey: must be a string"))?;
                let trimmed = text.trim();
                if trimmed == "-" {
                    remove_dotted(&mut lines, key);
                } else if !trimmed.is_empty() {
                    replace_dotted_block(&mut lines, "capture", "api_key", vec![format!("    api_key: {}", serde_json::to_string(trimmed).map_err(|_| SettingsError::schema("memoryCaptureApiKey: invalid"))?)]);
                }
                continue;
            }
            if value.is_null() {
                remove_dotted(&mut lines, key);
                continue;
            }
            let rendered = match field {
                "model" | "base_url" => {
                    let text = value.as_str().ok_or_else(|| SettingsError::schema(format!("{name}: must be a string")))?;
                    let trimmed = text.trim();
                    Some(LineValue::Scalar(serde_json::to_string(trimmed).map_err(|_| SettingsError::schema(format!("{name}: invalid")))?))
                }
                "enabled" => Some(LineValue::Scalar(value.as_bool().ok_or_else(|| SettingsError::schema(format!("{name}: must be a boolean")))?.to_string())),
                "max_per_hour" | "ttl_days" => Some(LineValue::Scalar(value.as_i64().ok_or_else(|| SettingsError::schema(format!("{name}: must be an integer")))?.to_string())),
                _ => None,
            };
            match rendered {
                Some(LineValue::Scalar(text)) if text == "\"\"" => remove_dotted(&mut lines, key),
                Some(LineValue::Scalar(text)) => replace_dotted_block(&mut lines, "capture", field, vec![format!("    {field}: {text}")]),
                _ => {}
            }
            continue;
        }
        if let Some(key) = yaml_key(name).filter(|key| key.starts_with("voice.")) {
            let field = key.trim_start_matches("voice.");
            if field == "provider" && value.is_null() {
                set_path(&mut lines, key, None);
                continue;
            }
            let invalid = || SettingsError::schema(format!("{name}: Invalid voice setting"));
            let text = value.as_str().ok_or_else(invalid)?;
            let trimmed = text.trim();
            let valid = match field {
                "provider" => matches!(text, "openai-compatible" | "whisper-cli"),
                "shortcut_mode" => matches!(text, "hold" | "toggle"),
                _ => crate::user_config::valid_voice_text(field, trimmed),
            };
            if !valid { return Err(invalid()); }
            if field == "api_key" && trimmed.is_empty() { continue; }
            let rendered = if trimmed.is_empty() || (field == "api_key" && trimmed == "-") {
                None
            } else {
                Some(LineValue::Scalar(serde_json::to_string(trimmed).map_err(|_| invalid())?))
            };
            set_path(&mut lines, key, rendered);
            continue;
        }
        if let Some(key) = normalizer_secret(name) {
            let Some(text) = value
                .as_str()
                .filter(|text| text.chars().count() <= 512)
            else {
                return Err(SettingsError::schema(format!(
                    "{name}: must be a string of at most 512 characters"
                )));
            };
            let trimmed = text.trim();
            if trimmed == "-" {
                set_path(&mut lines, key, None);
            } else if !trimmed.is_empty() {
                set_path(
                    &mut lines,
                    key,
                    Some(LineValue::Scalar(format!(
                        "\"{}\"",
                        trimmed.replace('\\', "\\\\").replace('"', "\\\"")
                    ))),
                );
            }
            continue;
        }
        // The theme editor's words, as the protocol's schemas check them (`themeChoiceSchema`,
        // `themeIdSchema`): a choice from the fixed set, and a scheme id shaped like the file name it names.
        if name == "theme" && let Some(choice)=value.as_str()
            && !matches!(choice,"system"|"light"|"dark"|"base16"|"custom") {
            return Err(SettingsError::schema("theme: must be system, light, dark, base16, or custom"));
        }
        if name == "themeScheme" && let Some(id)=value.as_str()
            && !crate::theme_library::valid_id(id) {
            return Err(SettingsError::schema("themeScheme: a theme id is lower-case letters, digits, and dashes"));
        }
        if name == "followupMode" && value.as_str().is_some_and(|mode| !matches!(mode, "steer" | "queue")) {
            return Err(SettingsError::schema("followupMode: must be steer or queue"));
        }
        if matches!(name.as_str(), "autoResume" | "promptSuggestions" | "modelScores") && !value.is_boolean() {
            return Err(SettingsError::schema(format!("{name}: must be a boolean")));
        }
        if name.starts_with("normalizer") {
            check_normalizer_patch(name, value)?;
        }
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
                if (name == "harnessOrder" || name == "harnessesOff") && items.len() > 64 { return Err(SettingsError::schema(format!("{name}: at most 64 ids"))); }
                let mut list = Vec::with_capacity(items.len());
                for item in items {
                    let Some(text) = item.as_str() else {
                        return Err(SettingsError::schema(format!(
                            "{name}: must be a list of strings"
                        )));
                    };
                    if (name == "harnessOrder" || name == "harnessesOff") && !crate::user_config::is_harness_id(text) { return Err(SettingsError::schema(format!("{name}: ids are lowercase letters, digits and dashes"))); }
                    if !list.iter().any(|seen|seen==text) { list.push(text.to_string()); }
                }
                let setting=if (name == "harnessOrder" || name == "harnessesOff") && list.is_empty() { None } else { Some(LineValue::List(list)) };
                set_path(&mut lines, key, setting);
            }
            serde_json::Value::String(text) => {
                if text.is_empty() {
                    set_path(&mut lines, key, None);
                } else {
                    let rendered = yaml_scalar(value).unwrap_or_default();
                    set_path(&mut lines, key, Some(LineValue::Scalar(rendered)));
                }
            }
            other => {
                let Some(rendered) = yaml_scalar(other) else {
                    return Err(SettingsError::schema(format!(
                        "{name}: must be a string, number, boolean, or list"
                    )));
                };
                set_path(&mut lines, key, Some(LineValue::Scalar(rendered)));
            }
        }
    }
    if let Some((from,to))=block_range(&lines,"harnesses") && !lines[from+1..to].iter().any(|line|!line.trim().is_empty()){lines.drain(from..to);}
    // An empty memory.web or memory.capture block goes with its last key, then an empty memory block.
    remove_empty_section(&mut lines, "memory", "web");
    remove_empty_section(&mut lines, "memory", "capture");
    if let Some((from,to))=block_range(&lines,"memory") && !lines[from+1..to].iter().any(|line|!line.trim().is_empty()){lines.drain(from..to);}
    let mut body = lines.join("\n");
    body.push('\n');
    // Checked in memory first, the way startup checks it, so a save the schema would refuse
    // never reaches the file.
    let mut document: serde_norway::Value = serde_norway::from_str(&body)
        .map_err(|error| SettingsError::schema(format!("config.yml: {error}")))?;
    // Removing the last settings block leaves an empty document, which starts as an empty map.
    if document.is_null() { document = serde_norway::Value::Mapping(Default::default()); }
    let next = crate::user_config::check_user_config(&document, file)
        .map_err(|error| SettingsError::schema(error.0))?;
    if let Some(problem) = normalizer_problem(&next) {
        return Err(SettingsError::invalid(problem));
    }
    if let Some(parent) = file.parent()
        && std::fs::create_dir_all(parent).is_err()
    {
        return Err(SettingsError::schema(
            "The settings folder cannot be created",
        ));
    }
    write_private(file, body.as_bytes()).map_err(|error| {
        SettingsError::schema(format!("config.yml could not be written: {error}"))
    })?;
    Ok(next)
}

/// Replace a settings file whole, as the reference does: a temp file beside it at 0600 (it may hold the
/// sign-in password and API keys), then a rename. A crash or a full disk mid-write leaves the old file,
/// never a truncated one.
fn write_private(file: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let name = file.file_name().map(|name| name.to_string_lossy().to_string()).unwrap_or_default();
    let tmp = file.with_file_name(format!("{name}.{}.tmp", std::process::id()));
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)] { use std::os::unix::fs::OpenOptionsExt; options.mode(0o600); }
    let written = options.open(&tmp)
        .and_then(|mut out| { out.write_all(bytes)?; out.sync_all() })
        .and_then(|()| std::fs::rename(&tmp, file));
    if written.is_err() { let _ = std::fs::remove_file(&tmp); }
    written
}

/// The settings the running server started with, as `config.yml` stated them at the
/// time (`RunningSettings` in `src/server/settings.ts`): the baseline a save is
/// compared against to say what waits for a restart. The `auth` values are the file's
/// own at startup, not the environment-merged login, so a save is compared against
/// the file it replaced rather than itself.
#[derive(Debug, Clone, PartialEq)]
pub struct RunningSettings {
    pub port: u16,
    pub host: String,
    pub username: String,
    pub password: Option<String>,
    pub workspace_roots: Vec<PathBuf>,
    pub allowed_hosts: Vec<String>,
    pub allowed_tailscale_users: Vec<String>,
    /// The effective launch at startup, including its private environment values (server-side only).
    pub harness_launch: Vec<(String, crate::user_config::LaunchSetting)>,
    /// The public instance entries at startup; an id, base, or name change rebuilds an adapter on restart.
    pub harness_instances: Vec<serde_json::Value>,
    /// A future role executor consumes this baseline; the current HTTP port still loads it at startup.
    pub orchestration: awui_orchestrate::limits::OrchestrationLimits,
    pub roles: Vec<awui_orchestrate::roles::DelegationRole>,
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
            harness_launch: config.launch.clone(),
            harness_instances: crate::user_config::instance_settings(startup.unwrap_or(&UserConfig::default())),
            orchestration: config.orchestration.clone(),
            roles: config.roles.clone(),
        }
    }
}

/// config.yml's saved settings the running server does not use yet, for the dialog's
/// `restartPending`: the fields this port's routes can set, in the dialog's own order.
/// A variable `env` already sets wins over config.yml, so that field is never pending.
/// Launch adapters hold their startup command, arguments and environment, so those changes wait too.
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
    // Adapters are built once: even a command whose environment override hides it waits,
    // because its own arguments and variables still change a child after restart.
    if crate::user_config::all_launch_settings(Some(after), env, home) != running.harness_launch {
        out.push("harnessLaunch");
    }
    if crate::user_config::instance_settings(after) != running.harness_instances { out.push("harnessInstances"); }
    // The orchestration service reads limits and roles from config.yml for each invocation,
    // so neither a role nor a limit edit waits for a restart (as `pending` in settings.ts).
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
    use crate::user_config::{AuthBlock, check_user_config};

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
            harness_launch: Vec::new(),
            harness_instances: Vec::new(),
            orchestration: Default::default(), roles: Vec::new(),
        }
    }

    /// A config.yml holding only what `apply` sets.
    fn saved(apply: impl FnOnce(&mut UserConfig)) -> UserConfig {
        let mut config = UserConfig::default();
        apply(&mut config);
        config
    }

    #[cfg(unix)]
    #[test]
    fn a_settings_file_is_replaced_whole_and_private() {
        use std::os::unix::fs::PermissionsExt;
        let file = scratch("private");
        std::fs::write(&file, "old: true\n").unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
        write_private(&file, b"new: true\n").unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "new: true\n");
        assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
        let leftovers = std::fs::read_dir(file.parent().unwrap()).unwrap().filter_map(Result::ok).filter(|entry| entry.file_name().to_string_lossy().ends_with(".tmp")).count();
        assert_eq!(leftovers, 0);
    }

    #[test]
    fn a_launch_keeps_hidden_values_drops_unsupported_fields_and_preserves_acp() {
        let file = scratch("launch");
        std::fs::write(&file, "# keep\nharnesses:\n  claude:\n    env:\n      ANTHROPIC_API_KEY: hidden-value\n  acp:\n    - {id: custom, command: custom}\n").unwrap();
        let saved = write_patch(&file, serde_json::json!({
            "harnessLaunch": [{"id":"claude","command":" ~/bin/claude ","args":["--verbose"],"env":{"ANTHROPIC_API_KEY":"","CLAUDE_CONFIG_DIR":"~/.claude-work"}},
                               {"id":"hermes","command":"hermes-dev","args":["--not-written"],"env":{"ALSO_NOT_WRITTEN":"x"}}]
        }).as_object().unwrap()).unwrap();
        assert_eq!(saved.launch.len(), 2);
        let claude = &saved.launch.iter().find(|(id, _)| id == "claude").unwrap().1;
        assert_eq!(claude.command.as_deref(), Some("~/bin/claude"));
        assert_eq!(claude.env.as_ref().unwrap().len(), 2);
        let hermes = &saved.launch.iter().find(|(id, _)| id == "hermes").unwrap().1;
        assert!(hermes.args.is_none());
        assert!(hermes.env.is_none());
        assert_eq!(saved.acp_agents[0].id, "custom");
        let text = std::fs::read_to_string(&file).unwrap();
        assert_eq!(text.matches("  claude:").count(), 1);
        assert!(text.starts_with("# keep\n"));
        assert!(text.contains("ANTHROPIC_API_KEY: hidden-value"));
        assert!(text.contains("  acp:\n    - {id: custom, command: custom}"));
        assert!(text.contains("hermes-dev"));
        assert!(!text.contains("--not-written"));
        assert!(!text.contains("ALSO_NOT_WRITTEN"));

        // A name left out removes it; an entirely empty entry removes the whole block.
        let saved = write_patch(&file, serde_json::json!({"harnessLaunch":[{"id":"claude","command":"","env":{}}],"theme":"dark"}).as_object().unwrap()).unwrap();
        assert!(saved.launch.iter().find(|(id, _)| id == "claude").is_none());
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(!text.contains("hidden-value"));
        assert!(!text.contains("claude"));
        assert!(text.contains("hermes-dev"));
        assert!(text.contains("custom"));
        assert!(text.contains("theme: dark"));
    }
    #[test]
    fn instances_add_keep_hidden_launches_on_rename_and_remove_together() {
        let file = scratch("instances");
        std::fs::write(&file, "theme: dark\nharnesses:\n  acp:\n    - id: custom\n      command: custom\n").unwrap();
        let saved = write_patch(&file, serde_json::json!({
            "harnessInstances": [{"id":"codex-side","of":"codex","name":"Codex (side)"}],
            "harnessLaunch": [{"id":"codex-side","env":{"CODEX_HOME":"~/.codex-side","PRIVATE_KEY":"do-not-echo"},"args":["--own"]}]
        }).as_object().unwrap()).unwrap();
        assert_eq!(saved.instances.len(), 1);
        assert_eq!(saved.instances[0].launch.args.as_deref(), Some(&["--own".to_string()][..]));
        let text = std::fs::read_to_string(&file).unwrap();
        let document: serde_norway::Value = serde_norway::from_str(&text).expect("instance addition keeps valid YAML");
        assert_eq!(document["harnesses"]["instances"][0]["env"]["CODEX_HOME"], "~/.codex-side");
        assert!(text.contains("    - id: codex-side\n      of: codex\n      name: Codex (side)\n"), "{text}");
        assert!(text.contains("command: custom"));
        assert!(!text.contains("\n  codex-side:"));
        assert_eq!(crate::user_config::instance_settings(&saved), vec![serde_json::json!({"id":"codex-side","of":"codex","name":"Codex (side)"})]);
        let rows = crate::user_config::launch_settings_values(&saved, &Env::default());
        let launch = rows.iter().find(|row| row["id"] == "codex-side").unwrap();
        assert_eq!(launch["takesArgs"], true);
        assert_eq!(launch["takesEnv"], true);
        assert!(!serde_json::to_string(&rows).unwrap().contains("do-not-echo"));

        let saved = write_patch(&file, serde_json::json!({"harnessInstances":[{"id":"codex-side","of":"codex","name":"Codex (spare)"}]}).as_object().unwrap()).unwrap();
        assert_eq!(saved.instances[0].name, "Codex (spare)");
        assert_eq!(saved.instances[0].launch.env.as_ref().unwrap().len(), 2);
        assert!(std::fs::read_to_string(&file).unwrap().contains("do-not-echo"));
        write_patch(&file, serde_json::json!({"harnessInstances":[]}).as_object().unwrap()).unwrap();
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.starts_with("theme: dark\n"));
        assert!(!text.contains("do-not-echo"));
        assert!(!text.contains("codex-side"));
        assert!(text.contains("command: custom"));
        let error = write_patch(&file, serde_json::json!({"harnessLaunch":[{"id":"claude-ghost","command":"ghost"}]}).as_object().unwrap()).unwrap_err();
        assert!(error.message.contains("not a harness that takes a launch"));
    }

    #[test]
    fn terminal_icon_choice_writes_and_clears_the_native_setting() {
        let file = scratch("tui-icons");
        std::fs::write(&file, "# keep\n").unwrap();
        let saved = write_patch(&file, serde_json::json!({"tuiIcons":"unicode"}).as_object().unwrap()).unwrap();
        assert_eq!(saved.tui_icons.as_deref(), Some("unicode"));
        assert!(std::fs::read_to_string(&file).unwrap().contains("tui_icons: unicode"));
        let saved = write_patch(&file, serde_json::json!({"tuiIcons":null}).as_object().unwrap()).unwrap();
        assert_eq!(saved.tui_icons, None);
        assert!(!std::fs::read_to_string(&file).unwrap().contains("tui_icons"));
        assert!(write_patch(&file, serde_json::json!({"tuiIcons":"elsewhere"}).as_object().unwrap()).is_err());
    }

    #[test]
    fn a_launch_change_waits_for_a_restart_with_the_same_effective_baseline() {
        let dir = PathBuf::from(std::env::temp_dir()).join(format!("awui-launch-home-{}", std::process::id()));
        let text = "harnesses:\n  claude:\n    command: ~/bin/claude\n    args: [--verbose]\n    env:\n      CLAUDE_CONFIG_DIR: ~/.claude-work\n";
        let before = check_user_config(&serde_norway::from_str(text).unwrap(), Path::new("config.yml")).unwrap();
        let mut running = running();
        running.workspace_roots = vec![dir.clone()];
        running.harness_launch = crate::user_config::all_launch_settings(Some(&before), &Env::default(), &dir);
        let after = check_user_config(&serde_norway::from_str(&text.replace("--verbose", "--quiet")).unwrap(), Path::new("config.yml")).unwrap();
        assert_eq!(needs_restart(&running, &after, &Env::default(), &dir), vec!["harnessLaunch"]);
        assert!(needs_restart(&running, &before, &Env::default(), &dir).is_empty());
    }
    #[test]
    fn instance_identity_and_launch_have_their_own_restart_reasons() {
        let home = PathBuf::from("/home/me");
        let before = check_user_config(&serde_norway::from_str("harnesses:\n  instances:\n    - id: claude-work\n      of: claude\n      name: Work\n      env: {CLAUDE_CONFIG_DIR: ~/.claude-work}\n").unwrap(), Path::new("config.yml")).unwrap();
        let mut running = running();
        running.harness_launch = crate::user_config::all_launch_settings(Some(&before), &Env::default(), &home);
        running.harness_instances = crate::user_config::instance_settings(&before);
        assert!(needs_restart(&running, &before, &Env::default(), &home).is_empty());
        let after = check_user_config(&serde_norway::from_str("harnesses:\n  instances:\n    - id: claude-work\n      of: claude\n      name: Spare\n      env: {CLAUDE_CONFIG_DIR: ~/.claude-work}\n").unwrap(), Path::new("config.yml")).unwrap();
        assert!(needs_restart(&running, &after, &Env::default(), &home).contains(&"harnessInstances"));
        let after = check_user_config(&serde_norway::from_str("harnesses:\n  instances:\n    - id: claude-work\n      of: claude\n      name: Work\n      args: [--new]\n      env: {CLAUDE_CONFIG_DIR: ~/.claude-work}\n").unwrap(), Path::new("config.yml")).unwrap();
        assert!(needs_restart(&running, &after, &Env::default(), &home).contains(&"harnessLaunch"));
    }

    #[test]
    fn a_scalar_is_set_and_removed_in_place() {
        let mut lines = vec!["# comment".to_string(), "port: 4800".to_string()];
        set_path(&mut lines, "text_scale", Some(LineValue::Scalar("1".to_string())));
        assert!(lines.contains(&"text_scale: 1".to_string()));
        assert_eq!(lines[0], "# comment");
        set_path(&mut lines, "text_scale", None);
        assert!(!lines.iter().any(|line| line.starts_with("text_scale")));
    }

    #[test]
    fn a_delegation_model_list_stays_a_block_list_when_it_changes() {
        let file = scratch("delegation-lists");
        std::fs::write(&file, "# preserved\norchestration:\n  enabled: false\n").unwrap();
        let patch = serde_json::json!({
            "orchestrationAllowedModels": ["fake/acme/gpt-5.5-mini", "pi/local2/**", "missing/model"],
            "orchestrationDeniedModels": ["claude/opus"],
        });
        let saved = write_patch(&file, patch.as_object().unwrap()).unwrap();
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.starts_with("# preserved\n"));
        assert!(text.contains("  allowedModels:\n    - fake/acme/gpt-5.5-mini\n    - pi/local2/**\n    - missing/model\n"), "{text}");
        assert!(text.contains("  deniedModels:\n    - claude/opus\n"), "{text}");
        assert!(!text.contains("[ fake/"));
        assert_eq!(saved.orchestration.as_ref().unwrap().allowed_models.as_deref(), Some(&["fake/acme/gpt-5.5-mini".to_string(), "pi/local2/**".to_string(), "missing/model".to_string()][..]));

        let patch = serde_json::json!({ "orchestrationAllowedModels": ["acme/gpt-5.5"] });
        write_patch(&file, patch.as_object().unwrap()).unwrap();
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.contains("  allowedModels:\n    - acme/gpt-5.5\n"), "{text}");
        assert!(!text.contains("gpt-5.5-mini"), "the replaced list leaves no stale item: {text}");
        assert!(text.contains("  deniedModels:\n    - claude/opus\n"), "an unrelated list stays intact: {text}");
    }
    #[test]
    fn a_section_key_is_written_below_its_section() {
        let mut lines = vec!["auth:".to_string(), "  username: \"me\"".to_string()];
        set_path(&mut lines, "auth.password", Some(LineValue::Scalar("\"pw\"".to_string())));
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
    fn linked_computer_scalars_are_saved_by_the_config_writer() {
        let file = scratch("link");
        std::fs::write(&file, "link:\n  enabled: true\n  port: 4784\n").unwrap();
        let saved=write_patch(&file,serde_json::json!({"linkName":"Desk","linkReachableOn":"tailscale"}).as_object().unwrap()).unwrap();
        assert_eq!(saved.link.as_ref().unwrap().name.as_deref(),Some("Desk"));
        let text=std::fs::read_to_string(&file).unwrap();
        assert!(text.contains("link:")&&text.contains("name: Desk")&&text.contains("reachable_on: tailscale"),"{text}");
        let saved=write_patch(&file,serde_json::json!({"linkEnabled":false}).as_object().unwrap()).unwrap();
        assert!(!saved.link.unwrap().enabled);
        assert!(write_patch(&file,serde_json::json!({"linkReachableOn":"https://elsewhere.test"}).as_object().unwrap()).is_err());
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "awui-settings-{}-{name}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("config.yml")
    }

    #[test]
    fn appearance_scalars_and_custom_models_match_the_reference_yaml() {
        let file = scratch("appearance-yaml");
        std::fs::write(&file, "").unwrap();
        let patch = serde_json::json!({
            "theme": "dark",
            "chatWidth": "wide",
            "density": "compact",
            "toolStyle": "zen",
            "sidebarLayout": "inbox",
            "statusPlace": "panel",
            "followupMode": "queue",
            "username": "alice",
            "modelPrefs": {"harness":"fake","custom":[{"key":"local/llama-4"}]},
        });
        let saved = write_patch(&file, patch.as_object().unwrap()).expect("save");
        assert_eq!(saved.tool_style.as_deref(), Some("zen"));
        assert_eq!(saved.followup_mode.as_deref(), Some("queue"));
        let text = std::fs::read_to_string(&file).unwrap();
        for expected in ["theme: dark", "chat_width: wide", "density: compact", "tool_style: zen", "sidebar_layout: inbox", "status_place: panel", "followup_mode: queue", "  username: alice", "    - key: local/llama-4\n"] {
            assert!(text.contains(expected), "{expected:?} missing from {text}");
        }
        assert!(!text.contains("name: null"));

        // Quoting remains necessary where YAML would not read the same string back.
        for (input, expected) in [("true", "true"), ("yes", "yes"), ("off", "off"), ("123", "123"), ("a: b", "a: b"), ("a # b", "a # b"), ("  leading", "  leading")] {
            let config: serde_norway::Value = serde_norway::from_str(&rendered_key("setting", serde_json::json!(input)).unwrap()).unwrap();
            assert_eq!(config.get("setting").unwrap().as_str(), Some(expected), "{input:?}");
        }
        let saved = write_patch(&file, serde_json::json!({"followupMode":null}).as_object().unwrap()).expect("a clear saves");
        assert_eq!(saved.followup_mode, None);
        assert!(!std::fs::read_to_string(&file).unwrap().contains("followup_mode"));
        assert!(write_patch(&file, serde_json::json!({"followupMode":"stop"}).as_object().unwrap()).is_err());
    }

    #[test]
    fn a_theme_choice_and_scheme_id_are_checked_like_the_protocol_schemas() {
        let file = scratch("theme-choice");
        std::fs::write(&file, "").unwrap();
        // A save the schemas would refuse is refused before anything is written.
        assert_eq!(write_patch(&file, serde_json::json!({"theme":"sepia"}).as_object().unwrap()).unwrap_err().message, "theme: must be system, light, dark, base16, or custom");
        assert_eq!(write_patch(&file, serde_json::json!({"themeScheme":"../evil"}).as_object().unwrap()).unwrap_err().message, "themeScheme: a theme id is lower-case letters, digits, and dashes");
        assert_eq!(write_patch(&file, serde_json::json!({"themeScheme":"Bad Id"}).as_object().unwrap()).unwrap_err().message, "themeScheme: a theme id is lower-case letters, digits, and dashes");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "", "a refused save writes nothing");
        // The legacy `custom` name stays accepted, a clear removes the key, and a good id saves.
        let saved = write_patch(&file, serde_json::json!({"theme":"custom","themeScheme":"gruvbox-dark"}).as_object().unwrap()).expect("legacy name and a good id save");
        assert_eq!(saved.theme.as_deref(), Some("custom"));
        assert_eq!(saved.theme_scheme.as_deref(), Some("gruvbox-dark"));
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.contains("theme: custom") && text.contains("theme_scheme: gruvbox-dark"), "{text}");
        let saved = write_patch(&file, serde_json::json!({"theme":null,"themeScheme":null}).as_object().unwrap()).expect("a clear saves");
        assert_eq!(saved.theme, None);
        assert_eq!(saved.theme_scheme, None);
        assert!(!std::fs::read_to_string(&file).unwrap().contains("theme_scheme"));
    }

    #[test]
    fn clearing_an_agent_list_removes_its_items_and_keeps_valid_yaml() {
        let file = scratch("clear-agent-list");
        std::fs::write(&file, "harnesses:\n  order:\n    - fake-b\n    - fake\n  disabled:\n    - fake\n  check_minutes: 30\n").unwrap();
        write_patch(&file, &serde_json::json!({"harnessOrder":[],"harnessesOff":[]}).as_object().unwrap()).expect("clear lists");
        let text = std::fs::read_to_string(&file).unwrap();
        let document: serde_norway::Value = serde_norway::from_str(&text).expect("valid YAML after clearing nested lists");
        assert_eq!(document["harnesses"]["check_minutes"], 30);
        assert!(!text.contains("order:"));
        assert!(!text.contains("disabled:"));
        assert!(!text.contains("- fake-b"));

        // ACP and launch edits preserve the public list's exact nesting too.
        let file = scratch("acp-yaml");
        std::fs::write(&file, "").unwrap();
        write_patch(&file, &serde_json::json!({"acpAgents":[{"id":"custom","name":"Custom","command":"fake","args":["--acp"]}]}).as_object().unwrap()).expect("add ACP agents");
        let text = std::fs::read_to_string(&file).unwrap();
        let document: serde_norway::Value = serde_norway::from_str(&text).expect("ACP YAML stays valid");
        assert_eq!(document["harnesses"]["acp"][0]["id"], "custom");
        assert_eq!(document["harnesses"]["acp"][0]["args"][0], "--acp");
    }

    #[test]
    fn a_new_instance_and_its_folder_write_valid_yaml() {
        let file = scratch("instance-folder");
        std::fs::write(&file, "").unwrap();
        write_patch(&file, &serde_json::json!({
            "harnessInstances": [{"id":"codex-side","of":"codex","name":"Codex (side)"}],
            "harnessLaunch": [{"id":"codex-side","command":"","args":[],"env":{"CODEX_HOME":"~/.codex-side"}}]
        }).as_object().unwrap()).expect("exact instance folder save");
        let text = std::fs::read_to_string(&file).unwrap();
        let config: serde_norway::Value = serde_norway::from_str(&text).expect("valid instance YAML");
        assert_eq!(config["harnesses"]["instances"][0]["env"]["CODEX_HOME"], "~/.codex-side");
        assert_eq!(config["harnesses"]["instances"][0]["id"], "codex-side");
    }

    #[test]
    fn model_prefs_profiles_and_the_normalizer_round_trip() {
        let file = scratch("round-trip");
        std::fs::write(&file, "# keep me\nport: 4800\n").unwrap();
        let mut patch = serde_json::Map::new();
        patch.insert(
            "modelPrefs".to_string(),
            serde_json::json!({
                "harness": "fake",
                "favorites": ["acme/gpt-5.5-mini"],
                "custom": [{ "key": "local/llama-4" }]
            }),
        );
        patch.insert(
            "agentProfiles".to_string(),
            serde_json::json!([
                { "name": "Reviewer", "harness": "claude", "permissionMode": "acceptEdits" }
            ]),
        );
        patch.insert("normalizerEnabled".to_string(), serde_json::json!(true));
        patch.insert("normalizerBackend".to_string(), serde_json::json!("jev"));
        patch.insert("normalizerJevApiKey".to_string(), serde_json::json!("secret"));
        let saved = write_patch(&file, &patch).unwrap();
        assert_eq!(saved.models["fake"].favorites, vec!["acme/gpt-5.5-mini".to_string()]);
        assert_eq!(saved.models["fake"].custom[0].key, "local/llama-4");
        assert_eq!(saved.agent_profiles[0].permission_mode.as_deref(), Some("acceptEdits"));
        let normalizer = saved.normalizer.as_ref().unwrap();
        assert_eq!(normalizer.enabled, Some(true));
        assert_eq!(normalizer.backend.as_deref(), Some("jev"));
        assert_eq!(normalizer.jev_api_key.as_deref(), Some("secret"));
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.contains("# keep me"));
        assert_eq!(text.matches("agent_profiles:").count(), 1);

        // A blank write-only key keeps the stored one; "-" clears it.
        let mut blank = serde_json::Map::new();
        blank.insert("normalizerJevApiKey".to_string(), serde_json::json!(""));
        let saved = write_patch(&file, &blank).unwrap();
        assert_eq!(saved.normalizer.as_ref().unwrap().jev_api_key.as_deref(), Some("secret"));
        let mut clear = serde_json::Map::new();
        clear.insert("normalizerJevApiKey".to_string(), serde_json::json!("-"));
        let saved = write_patch(&file, &clear).unwrap();
        assert!(saved.normalizer.as_ref().unwrap().jev_api_key.is_none());

        // Emptying the one harness removes its block with it.
        let mut empty = serde_json::Map::new();
        empty.insert(
            "modelPrefs".to_string(),
            serde_json::json!({ "harness": "fake", "favorites": [], "hidden": [], "custom": [] }),
        );
        let saved = write_patch(&file, &empty).unwrap();
        assert!(saved.models.is_empty());
        assert!(!std::fs::read_to_string(&file).unwrap().contains("models:"));
    }

    #[test]
    fn memory_web_and_capture_settings_round_trip_and_empty_blocks_vanish() {
        use serde_json::json;
        let file = scratch("memory-web-capture");
        std::fs::write(&file, "theme: dark\n").unwrap();
        let patch = json!({
            "memoryEnabled": true,
            "memoryWebEnabled": true,
            "memoryWebHarnesses": {"claude": "off", "codex": "on", "hermes": "auto"},
            "memoryCaptureEnabled": true,
            "memoryCaptureModel": " m ",
            "memoryCaptureBaseUrl": "https://api.example.com/v1",
            "memoryCaptureApiKey": "secret-key",
            "memoryCaptureMaxPerHour": 5,
            "memoryCaptureTtlDays": 0
        });
        let saved = write_patch(&file, patch.as_object().unwrap()).unwrap();
        let memory = saved.memory.as_ref().unwrap();
        let web = memory.web.as_ref().unwrap();
        assert_eq!(web.enabled, Some(true));
        assert_eq!(web.harnesses.get("claude").map(String::as_str), Some("off"));
        assert_eq!(web.harnesses.get("codex").map(String::as_str), Some("on"));
        assert_eq!(web.harnesses.get("hermes"), None, "auto keeps no stored override");
        let capture = memory.capture.as_ref().unwrap();
        assert_eq!(capture.enabled, Some(true));
        assert_eq!(capture.model.as_deref(), Some("m"));
        assert_eq!(capture.base_url.as_deref(), Some("https://api.example.com/v1"));
        assert_eq!(capture.api_key.as_deref(), Some("secret-key"));
        assert_eq!(capture.max_per_hour, Some(5));
        assert_eq!(capture.ttl_days, Some(0));
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.contains("capture:") && text.contains("harnesses:"), "{text}");
        // A blank key keeps the stored one; "-" clears it; auto choices drop their override.
        let blank = json!({"memoryCaptureApiKey": " ", "memoryCaptureModel": ""});
        assert_eq!(write_patch(&file, blank.as_object().unwrap()).unwrap().memory.unwrap().capture.unwrap().api_key.as_deref(), Some("secret-key"));
        let cleared = json!({"memoryCaptureApiKey": "-", "memoryWebHarnesses": {"claude": "auto"}, "memoryWebEnabled": false});
        let after = write_patch(&file, cleared.as_object().unwrap()).unwrap();
        assert_eq!(after.memory.as_ref().unwrap().capture.as_ref().unwrap().api_key, None);
        assert!(after.memory.as_ref().unwrap().web.as_ref().unwrap().harnesses.is_empty());
        // Clearing every key of the nested blocks removes the empty blocks and their memory header.
        let fresh = scratch("memory-web-capture-empty");
        std::fs::write(&fresh, "theme: dark\n").unwrap();
        let add = json!({"memoryCaptureModel": "m", "memoryCaptureApiKey": "key", "memoryWebHarnesses": {"claude": "off"}});
        write_patch(&fresh, add.as_object().unwrap()).unwrap();
        let text = std::fs::read_to_string(&fresh).unwrap();
        assert!(text.contains("memory:") && text.contains("capture:") && text.contains("web:"), "{text}");
        let clear = json!({"memoryCaptureModel": "", "memoryCaptureApiKey": "-", "memoryWebHarnesses": {}});
        let saved = write_patch(&fresh, clear.as_object().unwrap()).unwrap();
        let text = std::fs::read_to_string(&fresh).unwrap();
        assert!(!text.contains("memory:"), "{text}");
        assert!(!text.contains("capture:"), "{text}");
        assert!(!text.contains("web:"), "{text}");
        assert_eq!(saved.theme.as_deref(), Some("dark"));
    }

    #[test]
    fn voice_fields_apply_live_and_key_can_be_kept_or_cleared() {
        use serde_json::json;
        let file = scratch("voice");
        let patch = json!({
            "voiceProvider": "openai-compatible", "voiceEndpoint": "http://127.0.0.1:4000/v1",
            "voiceModel": "whisper-1", "voiceSpeakModel": "tts-1", "voiceSpeakVoice": "nova",
            "voiceShortcutMode": "toggle", "voiceLanguage": "auto",
            "voiceApiKey": "fixture-key"
        });
        let saved = write_patch(&file, patch.as_object().unwrap()).unwrap().voice.unwrap();
        assert_eq!(saved.provider, Some(awui_api::VoiceProvider::OpenaiCompatible));
        assert_eq!(saved.shortcut_mode, awui_api::VoiceMode::Toggle);
        assert_eq!(saved.language.as_deref(), Some("auto"));
        assert_eq!(saved.speak_model, "tts-1");
        assert_eq!(saved.speak_voice.as_deref(), Some("nova"));
        let cleared = json!({"voiceSpeakModel": ""});
        assert!(write_patch(&file, cleared.as_object().unwrap()).unwrap().voice.unwrap().speak_model.is_empty());
        let overlong = json!({"voiceSpeakVoice": "x".repeat(129)});
        assert!(write_patch(&file, overlong.as_object().unwrap()).is_err());
        assert_eq!(saved.api_key, "fixture-key");
        assert!(!format!("{saved:?}").contains("fixture-key"));
        let blank = json!({"voiceApiKey": " "});
        assert_eq!(write_patch(&file, blank.as_object().unwrap()).unwrap().voice.unwrap().api_key, "fixture-key");
        let clear = json!({"voiceApiKey": "-"});
        assert!(write_patch(&file, clear.as_object().unwrap()).unwrap().voice.unwrap().api_key.is_empty());
        let invalid = json!({"voiceEndpoint": "http://user:password@example.test"});
        assert!(write_patch(&file, invalid.as_object().unwrap()).is_err());
        std::fs::remove_dir_all(file.parent().unwrap()).unwrap();
    }

    #[test]
    fn an_api_key_stays_with_the_address_it_was_typed_for() {
        let file = scratch("normalizer-key");
        let key = || crate::user_config::read_user_config(file.parent()).unwrap().unwrap().config.normalizer.unwrap().api_key;
        let save = |patch: serde_json::Value| write_patch(&file, patch.as_object().unwrap()).unwrap();
        save(serde_json::json!({ "normalizerEnabled": true, "normalizerBackend": "openai-api", "normalizerApiBaseUrl": "https://a.test/v1", "normalizerApiModel": "m", "normalizerApiKey": "secret" }));
        assert_eq!(key().as_deref(), Some("secret"));
        save(serde_json::json!({ "normalizerApiBaseUrl": "https://a.test/v1", "normalizerApiModel": "n" }));
        assert_eq!(key().as_deref(), Some("secret"));
        save(serde_json::json!({ "normalizerApiBaseUrl": "https://b.test/v1" }));
        assert_eq!(key(), None, "another address never gets the old key");
        save(serde_json::json!({ "normalizerApiBaseUrl": "https://c.test/v1", "normalizerApiKey": "next" }));
        assert_eq!(key().as_deref(), Some("next"));
        let refused = write_patch(&file, serde_json::json!({ "normalizerApiBaseUrl": "http://c.test/v1" }).as_object().unwrap()).unwrap_err();
        assert!(refused.message.starts_with("The API address uses http"));
    }

    #[test]
    fn a_source_that_is_not_named_yet_cannot_be_turned_on() {
        let file = scratch("normalizer-refusal");
        std::fs::write(&file, "port: 4800\n").unwrap();
        let before = std::fs::read_to_string(&file).unwrap();
        let mut patch = serde_json::Map::new();
        patch.insert("normalizerEnabled".to_string(), serde_json::json!(true));
        for (backend, words) in [("local-clef-flash", "no address yet"), ("agent", "No agent is chosen"), ("openai-api", "needs an address and a model")] {
            patch.insert("normalizerBackend".to_string(), serde_json::json!(backend));
            let error = write_patch(&file, &patch).unwrap_err();
            assert_eq!(error.kind, SettingsErrorKind::Invalid);
            assert!(error.message.contains(words), "{}", error.message);
        }
        // Refused before the write: the file is exactly as it was.
        assert_eq!(std::fs::read_to_string(&file).unwrap(), before);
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
    fn orchestration_roles_round_trip_without_disturbing_launch_settings() {
        let file = scratch("orchestration-roles");
        std::fs::write(&file, "# keep this comment\nharnesses:\n  pi:\n    command: pi-dev\norchestration:\n  enabled: true\n  maxDepth: 2\n  roles:\n    - id: explorer\n      route: Inspect and cite paths\n      prompt: Read only\n      access: read-only\n      harness: pi\n      model: acme/good\n      thinkingLevel: low\n      maxPerTask: 4\n      maxConcurrent: 2\n      maxPerSession: 20\n      maxDepth: 1\n").expect("initial settings");
        let saved = crate::user_config::read_user_config(file.parent()).expect("read").expect("file").config;
        let roles = &saved.orchestration.as_ref().expect("block").roles;
        assert_eq!(roles.len(), 1);
        assert_eq!(roles[0].access, Some(awui_api::RoleAccess::ReadOnly));
        let updated = write_patch(&file, &serde_json::from_value(serde_json::json!({"orchestrationEnabled": false})).expect("patch")).expect("save preserves roles");
        assert_eq!(updated.orchestration.as_ref().expect("block").roles, *roles);
        assert_eq!(updated.launch[0].1.command.as_deref(), Some("pi-dev"));
        let reloaded = crate::user_config::read_user_config(file.parent()).expect("read back").expect("file").config;
        assert_eq!(reloaded, updated);
        let replacement = write_patch(&file, &serde_json::from_value(serde_json::json!({"orchestrationRoles": []})).expect("patch")).expect("empty roles");
        assert!(replacement.orchestration.expect("block").roles.is_empty());
        std::fs::remove_file(&file).expect("cleanup");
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
            launch: Vec::new(), acp_agents: Vec::new(),
            instances: Vec::new(),
            config_dir: Some(PathBuf::from("/home/me/.config/awui")),
            theme_file: PathBuf::from("/home/me/.config/awui/theme.yml"),
            theme_file_explicit: false,
            state_dir: PathBuf::from("/home/me/.local/state/awui"),
            orchestration: Default::default(), roles: Vec::new(), fallbacks: Default::default(),
            hibernate_after_minutes: 10, hibernate_after_minutes_explicit: false, max_live_chats: 4,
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
