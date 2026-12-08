//! Settings → Agents' launch editor, the pure side (`src/web/launch-draft.ts`, ported): one built-in harness's command,
//! its arguments (one per line, since an argument may hold a space) and its own environment variables as rows. A
//! variable's value is never sent to a client, so a stored one arrives as a name with an empty value and `stored: true`;
//! leaving it empty keeps it, typing replaces it, removing the row removes it. The server keeps the same rule.

use awui_client::HarnessLaunchSettings;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

/// One variable row.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct EnvRow {
    pub name: String,
    /// What was typed; empty keeps the stored value when `stored`.
    pub value: String,
    /// The server holds a value for this name (which the client never sees).
    pub stored: bool,
}

/// A launch as it is being edited.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct LaunchDraft {
    pub command: String,
    pub args: String,
    pub env: Vec<EnvRow>,
}

/// The draft a harness's saved launch starts from (`launchDraftOf`).
pub fn launch_draft_of(s: &HarnessLaunchSettings) -> LaunchDraft {
    LaunchDraft { command: s.command.clone(), args: s.args.join("\n"), env: s.env_names.iter().map(|name| EnvRow { name: name.clone(), value: String::new(), stored: true }).collect() }
}

/// The arguments as saved: one per line, trimmed, blank lines dropped.
fn arg_lines(text: &str) -> Vec<&str> {
    text.split('\n').map(str::trim).filter(|line| !line.is_empty()).collect()
}

/// Whether the draft says anything other than what is saved; an empty row and trailing blank lines are nothing (`launchChanged`).
pub fn launch_changed(d: &LaunchDraft, s: &HarnessLaunchSettings) -> bool {
    if d.command.trim() != s.command {
        return true;
    }
    if arg_lines(&d.args) != s.args.iter().map(String::as_str).collect::<Vec<_>>() {
        return true;
    }
    let rows: Vec<&EnvRow> = d.env.iter().filter(|row| !row.name.trim().is_empty()).collect();
    if rows.len() != s.env_names.len() {
        return true;
    }
    rows.iter().zip(&s.env_names).any(|(row, name)| row.name.trim() != name || !row.value.is_empty() || !row.stored)
}

/// The whole entry as the dialog saves it: a blank value of a stored name keeps it, a name left out is removed (`launchPatchOf`).
/// The variables are a JSON object keyed by name, so their order is the map's, not the rows' (the server reads it by name).
pub fn launch_patch_of(id: &str, d: &LaunchDraft) -> Value {
    let mut env = Map::new();
    for row in &d.env {
        let name = row.name.trim();
        if !name.is_empty() {
            env.insert(name.to_string(), json!(row.value));
        }
    }
    let mut patch = Map::new();
    patch.insert("id".into(), json!(id));
    patch.insert("command".into(), json!(d.command.trim()));
    let args = arg_lines(&d.args);
    if !args.is_empty() {
        patch.insert("args".into(), json!(args));
    }
    if !env.is_empty() {
        patch.insert("env".into(), Value::Object(env));
    }
    Value::Object(patch)
}

/// `^[A-Za-z_][A-Za-z0-9_]{0,63}$`.
fn is_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_') && name.len() <= 64 && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Why the draft cannot be saved, or `None`: a bad or repeated name, awui's own per-chat names, a new name left empty (`launchIssue`).
pub fn launch_issue(d: &LaunchDraft) -> Option<String> {
    let mut seen = std::collections::HashSet::new();
    for row in &d.env {
        let name = row.name.trim();
        if name.is_empty() {
            if !row.value.is_empty() {
                return Some("A variable needs a name.".into());
            }
            continue;
        }
        if !is_name(name) {
            return Some(format!("{name} is not a variable name: letters, digits or _, not starting with a digit."));
        }
        if name.starts_with("AWUI_RENDER_") || name.starts_with("AWUI_ORCH_") {
            return Some(format!("{name} is awui's own, set for each chat."));
        }
        if !seen.insert(name) {
            return Some(format!("{name} is set twice."));
        }
        if !row.stored && row.value.is_empty() {
            return Some(format!("{name} needs a value."));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn saved() -> HarnessLaunchSettings {
        HarnessLaunchSettings { id: "claude".into(), command: "~/bin/claude".into(), args: vec!["--verbose".into()], env_names: vec!["CLAUDE_CONFIG_DIR".into()], ..Default::default() }
    }

    #[test]
    fn a_draft_from_the_saved_launch_is_unchanged_until_typed_in() {
        let s = saved();
        let mut d = launch_draft_of(&s);
        assert!(!launch_changed(&d, &s));
        d.args.push_str("\n\n");
        d.env.push(EnvRow::default());
        assert!(!launch_changed(&d, &s), "a blank line and an empty row are nothing");
        d.env[0].value = "/tmp/c".into();
        assert!(launch_changed(&d, &s));
        assert_eq!(launch_patch_of("claude", &d), json!({"id": "claude", "command": "~/bin/claude", "args": ["--verbose"], "env": {"CLAUDE_CONFIG_DIR": "/tmp/c"}}));
    }

    #[test]
    fn names_are_checked_as_the_server_checks_them() {
        let row = |name: &str, value: &str, stored: bool| EnvRow { name: name.into(), value: value.into(), stored };
        let issue = |rows: Vec<EnvRow>| launch_issue(&LaunchDraft { env: rows, ..Default::default() });
        assert_eq!(issue(vec![row("", "x", false)]).as_deref(), Some("A variable needs a name."));
        assert!(issue(vec![row("1A", "x", false)]).unwrap().contains("not a variable name"));
        assert!(issue(vec![row("AWUI_ORCH_URL", "x", false)]).unwrap().contains("awui's own"));
        assert_eq!(issue(vec![row("A", "x", false), row("A", "y", false)]).as_deref(), Some("A is set twice."));
        assert_eq!(issue(vec![row("NEW", "", false)]).as_deref(), Some("NEW needs a value."));
        assert_eq!(issue(vec![row("KEPT", "", true)]), None);
    }
}
