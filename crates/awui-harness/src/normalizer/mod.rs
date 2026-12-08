//! The optional tool-card decision model. It is off unless config.yml turns it on;
//! the pure modules describe one request, and service.rs owns every request to it.
//! No tool output is ever part of a cache record, a status answer, or a log message.

pub mod cache;
pub mod config;
pub mod redact;
pub mod systemone;
pub mod service;

#[cfg(test)]
mod replay;

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

pub use config::NormalizerBackend;

/// What the decision model said about one call, recorded beside the row it upgraded.
/// Confidence is diagnostic: only the selected option's own probability is gated.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolDecision {
    pub by: NormalizerBackend,
    pub probability: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confidence: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub field: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picks: Option<BTreeMap<String, String>>,
    pub at: i64,
}

/// The two fields a gated answer may add to an already published tool row.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolDecisionPatch {
    pub tool_kind: String,
    pub decided: ToolDecision,
}
