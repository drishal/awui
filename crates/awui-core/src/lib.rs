//! The server's own state and settings: the environment and `config.yml` as one
//! resolved configuration, the state folder's JSON files, and the theme a page
//! boots with. None of it knows about HTTP.
pub mod config;
pub mod platform;
pub mod pressure;
pub mod project;
pub mod saved_prompts;
pub mod settings_edit;
pub mod state;
pub mod theme;
pub mod user_config;
pub mod workspaces;
