//! Owner-facing linked-computer HTTP shapes, plus the target catalog a new chat configures from.
//! No identity key or harness launch environment crosses this boundary.
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ComputerLevel { #[default] NotAllowed, SeeSessions, RunAgents, FullControl }

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ComputerCeiling { ReadOnly, AutoEdit, FullAccess }

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct ComputerGrant {
    pub level: ComputerLevel,
    pub folders: Vec<String>,
    pub harnesses: Vec<String>,
    pub ceiling: Option<ComputerCeiling>,
    pub max_tasks: Option<usize>,
    pub ask_first: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct GrantPatch {
    pub level: Option<ComputerLevel>,
    pub folders: Option<Vec<String>>,
    pub harnesses: Option<Vec<String>>,
    pub ceiling: Option<ComputerCeiling>,
    pub max_tasks: Option<Option<usize>>,
    pub ask_first: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ComputerState { Online, Offline, Paused, IdentityChanged }

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ComputerInfo {
    pub id: String,
    pub name: String,
    pub state: ComputerState,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Computer {
    pub id: String,
    pub name: String,
    pub nickname: Option<String>,
    pub state: ComputerState,
    pub grant: ComputerGrant,
    /// What this computer may do on the linked one: the level that computer granted. An
    /// answer that omits it means the not-allowed default, so absence never enables a start.
    #[serde(default)]
    pub outbound_grant: ComputerGrant,
    /// The level that computer allows this one, before the limit below; none while it has not said.
    #[serde(default)]
    pub outbound_offer: Option<ComputerLevel>,
    /// The most the owner here lets this computer do there; none uses everything it allows.
    #[serde(default)]
    pub outbound_limit: Option<ComputerLevel>,
    pub paused: bool,
    pub created_at: i64,
    pub last_seen: Option<i64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub addresses: Vec<String>,
    #[serde(flatten)]
    pub extra: std::collections::BTreeMap<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SelfComputer {
    pub name: String,
    pub enabled: bool,
    pub reachable_on: Option<String>,
    pub port: u16,
    pub fingerprint: String,
    pub address: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PairingView {
    pub expires_at: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NearbyRequest {
    pub id: u64,
    pub name: String,
    pub fingerprint: String,
    pub expires_at: i64,
    #[serde(default, skip_serializing_if="Option::is_none")]
    pub words: Option<[String;4]>,
}


#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PendingApproval {
    /// The target ask-first card keeps the existing `ask-N` id used by the owner route.
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fingerprint: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub words: Option<[String;4]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub computer: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capability: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub method: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_at: Option<i64>,
}

#[derive(Debug,Clone,PartialEq,Eq,Serialize,Deserialize)]
#[serde(rename_all="camelCase")]
pub struct NearbyComputerResponse {
    pub name:String,
    pub fingerprint:String,
    pub address:String,
}
#[derive(Debug,Clone,PartialEq,Eq,Serialize,Deserialize)]
#[serde(rename_all="camelCase")]
pub struct NearbyLinkResponse {pub words:[String;4]}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteHarness {
    pub id: String,
    pub display_name: String,
    pub available: bool,
    pub supports_read_only_open: bool,
    pub models: Vec<crate::ModelInfo>,
    pub thinking_levels: Vec<String>,
    pub permission_modes: Vec<String>,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteProject {
    pub id: String,
    pub name: String,
    pub path: String,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteCatalogResponse {
    pub harnesses: Vec<RemoteHarness>,
    pub folders: Vec<RemoteProject>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ComputersResponse {
    #[serde(rename = "self")]
    pub this_computer: SelfComputer,
    pub computers: Vec<Computer>,
    pub pairing: Option<PairingView>,

    pub pending: Vec<NearbyRequest>,
    pub approvals: Vec<PendingApproval>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct SelfPatch {
    pub name: Option<String>,
    pub reachable_on: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PairingRequest {
    pub level: ComputerLevel,
    #[serde(default)]
    pub folders: Vec<String>,
    /// Seconds the owner allows this single-use code to live; omitted keeps the default ten minutes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ttl: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PairingResponse {
    pub code: String,
    pub expires_at: i64,
    /// QR rendering is owned by the UI package; no byte payload belongs in this response yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub qr_png: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LinkRequest { pub code: String }

pub type ComputerResponse = Computer;
pub type EmptyComputerResponse = Value;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct ComputerPatch {
    pub nickname: Option<String>,
    pub name: Option<String>,
    pub grant: Option<GrantPatch>,
    /// The most this computer may do on the linked one: `Some(None)` lifts the limit, none leaves it as it is.
    /// It only holds this side back; what the linked computer allows is changed there.
    #[serde(skip_serializing_if="Option::is_none")]
    pub outbound_limit: Option<Option<ComputerLevel>>,
    pub paused: Option<bool>,
}
