//! Pull-request review, drafting, activity watches and CI repair as typed data.
//!
//! Shapes follow the `pr-tour`, `pr-draft`, `pr-watch` and `pr-repair` routes in
//! `crates/awui-http/src/app.rs`. A repair chat carries its evidence in its transcript;
//! a watch's `last_snapshot` carries the CI record a native panel can inspect.
//! Every response object retains fields added by a newer server.

use crate::{ChatSnapshot, GithubCheck, Timestamp, ToolDiff};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

/// One changed file in a PR reading guide. Mechanical ordering is derived from its path.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PrTourFile {
    pub path: String,
    /// The server's source/tests/generated bucket; an unfamiliar future bucket stays data.
    pub bucket: String,
    pub diff: Option<ToolDiff>,
    pub note: Option<String>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PrTour {
    pub pr: u32,
    pub title: String,
    pub files: Vec<PrTourFile>,
    /// The server's opaque head key. Comparing live OIDs belongs to the server.
    pub head: String,
    pub truncated: bool,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

/// A saved guide with its current-head check; `stale` never replaces its recorded diff.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PrTourGuide {
    pub tour: PrTour,
    pub stale: bool,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PrDraftRequest {
    /// The target branch, trimmed by the caller before construction as in the web panel.
    pub base: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PrDraftWriter {
    pub harness: String,
    pub harness_name: String,
    pub model: Option<String>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

/// A proposal only. The caller fills its form; this response creates and pushes nothing.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PrDraft {
    pub title: String,
    pub body: String,
    pub writer: PrDraftWriter,
    /// `None` means no target ref was found; the writer used conversation/uncommitted work.
    pub base: Option<String>,
    pub diff_cut: bool,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PrWatchRequest {
    pub url: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PrFailingRun {
    pub name: String,
    pub run_id: Option<String>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

/// The latest confirmed GitHub read, not a synthesized repair result or live poll.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PrSnapshot {
    pub url: String,
    pub title: String,
    pub state: String,
    pub is_draft: bool,
    pub checks: Vec<GithubCheck>,
    pub failing_runs: Vec<PrFailingRun>,
    pub review_excerpts: Vec<String>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PrWatch {
    pub id: String,
    pub workspace_id: String,
    pub harness_id: String,
    pub native_id: String,
    pub url: String,
    pub title: String,
    pub last_snapshot: PrSnapshot,
    pub last_delivered: Option<String>,
    pub last_error: Option<String>,
    pub delivered_count: u64,
    pub created_at: Option<Timestamp>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PrWatches {
    pub watches: Vec<PrWatch>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PrWatchCreated {
    pub watch: PrWatch,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PrWatchRemoved {
    pub removed: bool,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PrRepairRequest {
    pub url: String,
    /// The owning chat's harness, required by the server for the new repair chat.
    pub harness_id: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PrRepairCreated {
    pub chat: ChatSnapshot,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

/// A recorded draft refusal; an HTTP error is not converted into an empty draft.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PrDraftRefusal {
    pub code: String,
    pub error: String,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}
