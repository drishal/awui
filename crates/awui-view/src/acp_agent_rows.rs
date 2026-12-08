//! The Settings ACP editor keeps arguments and environment variables as strings (`src/web/acp-agent-rows.ts`,
//! ported): the row the form edits, the settings entry it reads from, and the protocol patch it saves as.

use awui_client::AcpAgentSettings;
use serde::{Deserialize, Serialize};
use serde_json::Map;
use std::collections::BTreeMap;

/// One entry the Settings dialog saves (`src/shared/protocol.ts`'s `AcpAgentPatch`): the whole row, as the
/// acpAgentPatchSchema spells it. A blank value keeps the one already stored for that name; a name left out
/// is removed.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AcpAgentPatch {
    pub id: String,
    pub name: Option<String>,
    pub command: String,
    pub args: Option<Vec<String>>,
    /// A blank value keeps the one already stored for that name; a name left out is removed.
    pub env: Option<BTreeMap<String, String>>,
    pub auth_method: Option<String>,
    #[serde(flatten)]
    pub extra: Map<String, serde_json::Value>,
}

/// One row the ACP editor draws (`AcpAgentRow`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AcpAgentRow {
    pub id: String,
    pub name: String,
    pub command: String,
    pub args: String,
    pub env: String,
    pub auth_method: String,
}

/// The settings entry's row: its names only, one argument per line, `NAME=` per variable (`settingsToAcpRow`).
pub fn settings_to_acp_row(agent: &AcpAgentSettings) -> AcpAgentRow {
    AcpAgentRow {
        id: agent.id.clone(),
        name: agent.name.clone(),
        command: agent.command.clone(),
        args: agent.args.join("\n"),
        env: agent.env_names.iter().map(|name| format!("{name}=")).collect::<Vec<_>>().join("\n"),
        auth_method: agent.auth_method.clone().unwrap_or_default(),
    }
}

/// A saved change's row (`patchToAcpRow`).
pub fn patch_to_acp_row(patch: &AcpAgentPatch) -> AcpAgentRow {
    let env = match &patch.env {
        Some(env) => env.keys().map(|name| format!("{name}=")).collect::<Vec<_>>().join("\n"),
        None => String::new(),
    };
    AcpAgentRow {
        id: patch.id.clone(),
        name: patch.name.clone().unwrap_or_default(),
        command: patch.command.clone(),
        args: patch.args.as_ref().map(|args| args.join("\n")).unwrap_or_default(),
        env,
        auth_method: patch.auth_method.clone().unwrap_or_default(),
    }
}

/// The row's change, as the Settings dialog saves it (`acpRowToPatch`). A blank name or argument body keeps
/// what is stored; an environment line without a name is nothing.
pub fn acp_row_to_patch(row: &AcpAgentRow) -> AcpAgentPatch {
    let mut env: BTreeMap<String, String> = BTreeMap::new();
    for line in row.env.split('\n') {
        let (name, value) = match line.find('=') {
            Some(at) => (line[..at].trim(), line[at + 1..].trim()),
            None => (line.trim(), ""),
        };
        if !name.is_empty() {
            env.insert(name.to_string(), value.to_string());
        }
    }
    AcpAgentPatch {
        id: row.id.trim().to_string(),
        name: (!row.name.trim().is_empty()).then(|| row.name.trim().to_string()),
        command: row.command.trim().to_string(),
        args: (!row.args.trim().is_empty()).then(|| row.args.split('\n').map(str::to_string).collect::<Vec<_>>()),
        env: (!env.is_empty()).then_some(env),
        auth_method: (!row.auth_method.trim().is_empty()).then(|| row.auth_method.trim().to_string()).or(None),
        extra: Map::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn settings(value: serde_json::Value) -> AcpAgentSettings { serde_json::from_value(value).unwrap() }
    fn patch(value: serde_json::Value) -> AcpAgentPatch { serde_json::from_value(value).unwrap() }

    #[test]
    fn reads_a_settings_entry_as_the_form_edits_it() {
        let row = settings_to_acp_row(&settings(json!({
            "id": "gemini", "name": "Gemini CLI", "command": "gemini", "args": ["--acp"],
            "envNames": ["GEMINI_API_KEY", "GOOGLE_CLOUD_PROJECT"], "authMethod": null,
        })));
        assert_eq!(row.id, "gemini");
        assert_eq!(row.args, "--acp");
        assert_eq!(row.env, "GEMINI_API_KEY=\nGOOGLE_CLOUD_PROJECT=");
        assert_eq!(row.auth_method, "");
    }

    #[test]
    fn reads_a_saved_change_as_the_form_edits_it() {
        let row = patch_to_acp_row(&patch(json!({
            "id": "amp", "name": "Amp", "command": "amp", "args": ["--acp"],
            "env": {"AMP_API_KEY": "x"}, "authMethod": "api-key",
        })));
        assert_eq!(row.args, "--acp");
        assert_eq!(row.env, "AMP_API_KEY=");
        assert_eq!(row.auth_method, "api-key");
        let bare = patch_to_acp_row(&patch(json!({"id": "x", "command": "x"})));
        assert_eq!(bare.name, "");
        assert_eq!(bare.args, "");
        assert_eq!(bare.env, "");
    }

    #[test]
    fn saves_the_row_as_the_dialog_sends_it() {
        let patch = acp_row_to_patch(&AcpAgentRow {
            id: " gemini ".into(), name: " Gemini CLI ".into(), command: " gemini ".into(),
            args: " --acp \n--yolo ".into(), env: "GEMINI_API_KEY=abc\n \n=x\nBARE".into(), auth_method: " api-key ".into(),
        });
        assert_eq!(patch.id, "gemini");
        assert_eq!(patch.name.as_deref(), Some("Gemini CLI"));
        assert_eq!(patch.command, "gemini");
        assert_eq!(patch.args.as_ref().unwrap().len(), 2);
        assert_eq!(patch.env.as_ref().unwrap().get("GEMINI_API_KEY").map(String::as_str), Some("abc"));
        // A line without an `=` is a name with an empty value.
        assert_eq!(patch.env.as_ref().unwrap().get("BARE").map(String::as_str), Some(""));
        assert_eq!(patch.auth_method.as_deref(), Some("api-key"));
    }

    #[test]
    fn omits_what_the_row_left_blank() {
    #[test]
    fn omits_what_the_row_left_blank() {
        let saved = acp_row_to_patch(&AcpAgentRow { id: "x".into(), command: "x".into(), ..Default::default() });
        assert_eq!(saved.name, None);
        assert_eq!(saved.args, None);
        assert_eq!(saved.env, None);
        assert_eq!(saved.auth_method, None);
        // An explicit null clears the method; an empty one is the same from the row.
        let cleared = patch(json!({"id": "x", "command": "x", "authMethod": null}));
        assert_eq!(cleared.auth_method, None);
    }
}
}
