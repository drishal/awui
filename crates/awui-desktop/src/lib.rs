//! Native desktop services: one window per state folder, a reused or embedded
//! awui server, and notifications. There is deliberately no toolkit dependency.
pub mod native;
pub mod notify;
pub mod server;
pub mod single_instance;

pub use server::{ServerHandle, ensure};
pub use single_instance::{Activation, Instance, InstanceGuard, acquire};
