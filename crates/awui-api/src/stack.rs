//! Stacked pull requests as typed data for the native GitHub pane.
//!
//! Shapes follow the `pr-stack` routes in `crates/awui-http/src/app.rs` and
//! `crates/awui-core/src/stacks.rs`. Layers arrive newest first; no client reorders them.
//! Every response object retains fields added by a newer server.

use crate::{GithubCheck, Timestamp};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

/// One layer's confirmed PR record. State remains a string so an unfamiliar gh result survives.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PrStackLayer {
    pub pr: u32,
    pub url: String,
    pub title: String,
    pub state: String,
    pub base_branch: String,
    pub head_branch: String,
    pub worktree_id: Option<String>,
    pub checks: Vec<GithubCheck>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

/// The stack's bottom target is `base`; its layers are newest first.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PrStack {
    pub id: String,
    pub workspace_id: String,
    pub workspace_name: String,
    pub created_at: Timestamp,
    pub base: String,
    pub layers: Vec<PrStackLayer>,
    pub merged_through: Option<u32>,
    pub merged_at: Option<Timestamp>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PrStacks {
    pub stacks: Vec<PrStack>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

/// Name either `above` or `base`. Supplying both is legal, but the server uses `above`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PrStackCreateRequest {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub above: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub base: Option<String>,
    pub title: String,
    pub body: String,
    /// Push is one explicit choice. Creating a stack never merges a layer.
    pub push: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PrStackMergeRequest {
    pub archive: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PrStackCreated {
    pub stack: PrStack,
    pub layer: PrStackLayer,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

/// A failed merge or archive is a result beside the refreshed stack, not an HTTP error.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PrStackRefusal {
    pub pr: u32,
    pub message: String,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PrStackMerged {
    pub stack: PrStack,
    pub merged_through: Option<u32>,
    pub refusal: Option<PrStackRefusal>,
    pub archive_refusals: Vec<PrStackRefusal>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}
