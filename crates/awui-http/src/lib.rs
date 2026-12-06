//! The HTTP surface: the router, the trust and sign-in gate, the web bundle,
//! compression, the SSE streams, and the idempotency store. It draws only on
//! `awui-proto`'s wire types and `awui-core`'s state.
#![recursion_limit = "512"]
pub mod app;
pub mod assets;
pub mod boards;
pub mod compress;
pub mod guests;
pub mod idempotency;
pub mod invites;
pub mod network;
pub mod route_table;
pub mod security;
pub mod static_web;
pub mod terminal;
