//! Delegation's transport-independent records, identifiers, admission limits, and roles.
//! No harness or HTTP types cross this boundary: the server supplies model availability
//! and launch capabilities, and receives a checked launch specification.

pub mod ids;
pub mod limits;
pub mod model_policy;
pub mod roles;
pub mod types;
