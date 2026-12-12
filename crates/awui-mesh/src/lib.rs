//! The legacy awui-mesh/1 service: node identity, pins, peer and policy records.
//! awui-link is the newer linked-computer protocol. They have different keys,
//! codes, grants, and wire shapes, so this crate does not alias either into the other.

pub mod approvals;
#[cfg(unix)]
pub mod attach;
pub mod config;
pub mod handshake;
pub mod audit;
pub mod host;
pub mod identity;
pub mod manager;
pub mod pairing;
pub mod rpc;
pub mod policy;
pub mod serve;
pub mod store;
pub mod spawn;
pub mod transport;
pub mod tls;
pub mod task_host;
pub mod task_lifecycle;
