//! The chat view model, snapshot fold and live session shared by native clients.
//! This crate owns no drawing or presentation state; clients choose how to render it.

#![forbid(unsafe_code)]

mod answer;
pub use answer::Answer;
pub mod fold;
pub mod model;
#[cfg(feature = "native")]
pub mod session;
