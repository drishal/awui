//! The server's own state and settings: the environment and `config.yml` as one
//! resolved configuration, the state folder's JSON files, and the theme a page
//! boots with. None of it knows about HTTP.
pub mod chat_search;
pub mod checkpoints;
pub mod config;
pub mod direnv;
pub mod platform;
pub mod git;
pub mod git_status;
pub mod pressure;
pub mod github;
pub mod image_store;
pub mod project;
pub mod project_config;
pub mod saved_prompts;
pub mod settings_edit;
pub mod state;
pub mod theme;
pub mod unified_diff;
pub mod usage_report;
pub mod user_config;
pub mod workspaces;
