//! The start screen's read-only data: folders under configured roots, and a fresh chat's configuration.
//! These decode the server's existing browser routes; browsing or reading a catalogue starts no chat.
use serde::{Deserialize, Serialize};

/// One folder the picker can open or enter.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DirEntry {
    pub name: String,
    pub path: String,
    pub hidden: bool,
}

/// `GET /api/workspaces/browse`: roots when `path` is null, otherwise its immediate children.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowseResult {
    pub path: Option<String>,
    pub parent: Option<String>,
    #[serde(default)]
    pub entries: Vec<DirEntry>,
}

/// `GET /api/harnesses/:id/models`: the choices a chat takes at creation.
/// The server may omit a capability-specific section; an empty section is not permission to invent one.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ModelCatalog {
    #[serde(default, deserialize_with = "crate::types::nullable_vec")]
    pub models: Vec<crate::ModelInfo>,
    pub default_model: Option<crate::DefaultModel>,
    #[serde(default, deserialize_with = "crate::types::nullable_vec")]
    pub thinking_levels: Vec<String>,
    #[serde(default, deserialize_with = "crate::types::nullable_vec")]
    pub agents: Vec<crate::AgentInfo>,
    #[serde(default, deserialize_with = "crate::types::nullable_vec")]
    pub permission_modes: Vec<crate::PermissionMode>,
    pub default_permission_mode: Option<String>,
}

/// The harness's own default model and thinking level, when it knows them before creation.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DefaultModel {
    #[serde(default, deserialize_with = "crate::types::nullable_string")]
    pub model: String,
    pub thinking_level: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn start_routes_decode_thin_sections_without_inventing_choices() {
        let folders: BrowseResult = serde_json::from_str(r#"{"path":"/project","parent":null,"entries":[{"name":"src","path":"/project/src","hidden":false}]}"#).unwrap();
        assert_eq!(folders.path.as_deref(), Some("/project"));
        assert_eq!(folders.entries[0].name, "src");
        let catalog: ModelCatalog = serde_json::from_str(r#"{"models":[{"key":"pi/model","provider":"pi","id":"model","name":"Model"}]}"#).unwrap();
        assert_eq!(catalog.models.len(), 1);
        assert!(catalog.permission_modes.is_empty());
        assert!(catalog.default_model.is_none());
    }

    #[test]
    fn null_catalog_sections_decode_as_empty_choices() {
        let catalog: ModelCatalog = serde_json::from_str(r#"{"models":null,"thinkingLevels":null,"agents":null,"permissionModes":null,"defaultModel":null}"#).unwrap();
        assert!(catalog.models.is_empty());
        assert!(catalog.thinking_levels.is_empty());
        assert!(catalog.agents.is_empty());
        assert!(catalog.permission_modes.is_empty());
        assert!(catalog.default_model.is_none());
        let catalog: ModelCatalog = serde_json::from_str(r#"{"defaultModel":{"model":null,"thinkingLevel":null}}"#).unwrap();
        assert_eq!(catalog.default_model.unwrap().model, "");
        let workspace: crate::Workspace = serde_json::from_str(r#"{"id":"p","path":null,"name":"drishal"}"#).unwrap();
        assert_eq!(workspace.path, "");
        let bootstrap: crate::Bootstrap = serde_json::from_str(r#"{"version":"x","build":"b","auth":{"mode":"local","username":"u","remoteEnabled":true},"modelPrefs":null}"#).unwrap();
        assert!(bootstrap.model_prefs.is_empty());
    }
}
