//! The server's own state and settings: the environment and `config.yml` as one
//! resolved configuration, the state folder's JSON files, and the theme a page
//! boots with. None of it knows about HTTP.
pub mod book;
pub mod chat_search;
pub mod accounts;
pub mod bundle;
pub mod checkpoints;
pub mod config;
pub mod direnv;
pub mod envelope;
pub mod platform;
pub mod git;
pub mod git_status;
pub mod pressure;
pub mod process;
pub mod github;
pub mod image_store;
pub mod html_render;
pub mod pr_shared;
pub mod pr_tour;
pub mod pr_watches;
pub mod pr_writer;
pub mod project;
pub mod orchestration_store;
pub mod project_config;
pub mod saved_prompts;
pub mod settings_edit;
pub mod setup;
pub mod state;
pub mod theme;
pub mod theme_library;
pub mod unified_diff;
pub mod usage_report;
pub mod user_config;
pub mod workspaces;
pub mod stacks;
pub mod worktrees;

/// Stable project ids for the process-wide operation locks, without exposing a path.
pub(crate) fn workspace_lock_name(digest: &[u8]) -> std::path::PathBuf {
    let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
    std::path::PathBuf::from(hex)
}

// At most one lock per project in this process's small active project set. Weak refs
// can expire between a caller's lookup and locking; holding Arc keeps registration atomic.
static PROJECT_OPERATIONS: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<std::path::PathBuf, std::sync::Arc<tokio::sync::Mutex<()>>>>> = std::sync::OnceLock::new();

/// Worktree mutations and stack-triggered archive use the same per-project lock.
pub(crate) fn project_operation_lock(key: std::path::PathBuf) -> std::sync::Arc<tokio::sync::Mutex<()>> {
    let mut map = PROJECT_OPERATIONS.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new())).lock().expect("project lock registry poisoned");
    if map.len() >= 256 && !map.contains_key(&key) {
        if let Some((first, _)) = map.iter().next() { let remove = first.clone(); map.remove(&remove); }
    }
    map
        .entry(key).or_insert_with(|| std::sync::Arc::new(tokio::sync::Mutex::new(()))).clone()
}
