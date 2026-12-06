//! The HTTP surface: the router, the trust and sign-in gate, the web bundle,
//! compression, the SSE streams, and the idempotency store. It draws only on
//! `awui-proto`'s wire types and `awui-core`'s state.
pub mod app;
pub mod assets;
pub mod compress;
pub mod network;
pub mod security;
pub mod static_web;
