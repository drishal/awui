//! The HTTP surface: the router, the trust and sign-in gate, the web bundle,
//! compression, the SSE streams, and the idempotency store. It draws only on
//! `awui-proto`'s wire types and `awui-core`'s state.
#![recursion_limit = "512"]
pub mod app;
pub mod agent_status;
pub mod awui_settings;
pub mod acp_registry;
pub mod assets;
pub mod attribution;
pub mod boards;
pub mod compress;
pub mod computers;
pub mod guests;
pub mod handover;
pub mod herdr;
pub mod html_render;
pub mod idempotency;
pub mod invites;
pub mod limits;
mod memory_routes;
mod memory_tools;
pub mod network;
pub mod notify;
pub mod paste_store;
pub mod pinned_pages;
pub mod project_icons;
pub mod races;
pub mod review_threads;
pub mod route_table;
pub mod normalizer;
pub mod page_routes;
pub(crate) mod operations;
pub(crate) mod proposal_tools;
pub(crate) mod pr_tools;
pub(crate) mod review_tools;
pub mod orchestration;
mod orchestration_routes;
pub mod routines;
pub mod heartbeat_runner;
pub mod routine_runner;
pub mod runtime_runs;
pub mod security;
pub mod session_marks;
pub mod session_order;
pub mod side_chats;
pub mod static_web;
pub mod terminal;
pub mod unported_guards;
