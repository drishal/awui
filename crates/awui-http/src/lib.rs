//! The HTTP surface: the router, the trust and sign-in gate, the web bundle,
//! compression, the SSE streams, and the idempotency store. It draws only on
//! `awui-proto`'s wire types and `awui-core`'s state.
#![recursion_limit = "512"]
pub mod app;
pub mod agent_status;
pub mod awui_settings;
pub mod acp_registry;
pub mod model_scores;
pub mod assets;
pub mod attribution;
pub mod boards;
pub mod book_routes;
pub mod web_tools;
pub mod capture;
pub mod compress;
pub mod computers;
mod chat_features;
pub mod guests;
pub mod handover;
pub mod handoff_grants;
mod fallbacks;
pub mod handoff_source;
pub mod herdr;
pub mod html_render;
pub mod harness_marks;
pub mod theme_routes;
pub mod idempotency;
pub mod invites;
pub mod limits;
pub mod shelf;
mod memory_routes;
pub mod model_catalog;
mod memory_tools;
pub mod network;
pub mod notify;
pub mod paste_store;
pub mod presence;
pub mod pinned_pages;
pub mod project_icons;
pub mod races;
pub mod review_threads;
pub mod route_table;
pub mod render_browser;
pub mod render_call;
pub mod render_routes;
pub mod render_tools;
pub mod resume_intents;
pub mod resume_safety;
pub mod normalizer;
pub mod page_routes;
pub(crate) mod operations;
pub(crate) mod proposal_tools;
pub mod agents;
pub(crate) mod role_proposals;
pub(crate) mod pr_tools;
pub(crate) mod review_tools;
pub mod orchestration;
mod orchestration_routes;
pub mod opinion_brief;
pub mod second_opinions;
pub mod routines;
pub mod heartbeat_runner;
pub mod routine_runner;
pub mod runtime_runs;
pub mod security;
pub mod settings_runtime;
pub mod setup_routes;
pub mod session_discovery;
pub mod session_marks;
pub mod session_modes;
pub mod session_order;
pub mod sessions_cache;
pub mod side_chats;
pub mod static_web;
// Unix sweeps a shell's session by signals; Windows ends the shell's whole process tree instead.
#[cfg_attr(not(unix), allow(dead_code))]
pub mod terminal;
#[cfg(unix)]
pub mod terminal_sweep;

mod voice;
