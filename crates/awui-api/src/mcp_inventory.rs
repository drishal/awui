//! Connector descriptions filtered by the server before any read-only native client receives them.
//! Arguments, environment values and headers have no place in this wire boundary.
use serde::{Deserialize, Serialize};

/// A configured server as clients may display it: no arguments, env values or header values.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpServerEntry {
    pub name: String,
    pub transport: String,
    pub target: String,
    pub disabled: bool,
    #[serde(rename = "awuiOwn")]
    pub awui_own: bool,
}

/// Which servers one harness is already configured to reach, and the bounded reason when empty.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpInventoryGroup {
    #[serde(rename = "harnessId")]
    pub harness_id: String,
    #[serde(rename = "displayName")]
    pub display_name: String,
    pub installed: bool,
    pub source: Option<String>,
    pub note: Option<String>,
    pub servers: Vec<McpServerEntry>,
}

/// The read-only inventory, with Awui's isolated harness folder distinct from user-level tools.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpInventory {
    pub scope: String,
    pub groups: Vec<McpInventoryGroup>,
    pub awui: McpInventoryGroup,
}
