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
pub mod review;
pub mod results;
pub mod read;
pub mod roles;
pub mod scope;
pub mod store;
pub mod tools;
pub mod types;
pub mod wait;
pub mod wake;
pub use types::*;
