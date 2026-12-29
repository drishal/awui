//! Delegation's transport-independent records, identifiers, admission limits, and roles.
//! No harness or HTTP types cross this boundary: the server supplies model availability
//! and launch capabilities, and receives a checked launch specification.

pub mod decisions;
pub mod ids;
pub mod limits;
pub mod lifecycle;
pub mod model_policy;
pub mod plans;
pub mod plan_store;
pub mod pr;
pub mod skills;
pub mod residents;
pub mod propose;
pub mod recipes;
pub mod review;
pub mod results;
pub mod read;
pub mod roles;
pub mod scope;
pub mod store;
pub mod targets;
pub mod tools;
pub mod types;
pub mod wait;
pub mod wake;
pub use types::*;

/// Milliseconds since the epoch, as every record here dates itself.
pub(crate) fn now_ms() -> i64 { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.as_millis() as i64) }
