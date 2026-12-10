//! The linked-computers wire contract and its bounded JSON frame codec.
//! Protocol types avoid HTTP and harness dependencies so both ends can share them.

pub mod frame;
pub mod protocol;
pub mod store; pub mod grants; pub mod pairing; pub mod discovery;
