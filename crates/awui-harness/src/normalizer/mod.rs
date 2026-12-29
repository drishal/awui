//! The optional tool-card decision model. It is off unless config.yml turns it on;
//! the pure modules describe one request, and service.rs owns every request to it.
//! No tool output is ever part of a cache record, a status answer, or a log message.

pub mod cache;
pub mod config;
pub mod reader;
pub mod redact;
pub mod systemone;
pub mod service;

#[cfg(test)]
mod replay;

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

pub use config::NormalizerBackend;

/// What a model said about one call, recorded beside the row it upgraded. A decision service gives a
/// probability (the only gate; confidence is diagnostic); a chat model gives the facts the row draws.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolDecision {
    pub by: NormalizerBackend,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub probability: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confidence: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub field: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picks: Option<BTreeMap<String, String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub facts: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failed: Option<bool>,
    pub at: i64,
}

/// The two fields a gated answer may add to an already published tool row.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolDecisionPatch {
    pub tool_kind: String,
    pub decided: ToolDecision,
}
