//! The linked-computers wire contract and its bounded JSON frame codec.
//! Protocol types avoid HTTP and harness dependencies so both ends can share them.

pub mod audit;
pub mod cert;
pub mod frame;
pub mod identity;
pub mod manager;
pub mod protocol;
pub mod store; pub mod grants; pub mod pairing; pub mod discovery;
pub mod rpc;
pub mod tls;

pub use manager::LinkManager;
