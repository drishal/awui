//! GitHub tools and managed-tree resources shared with the host, never supplied by a model.
#[derive(Clone)]
pub struct Operations {
    pub runner:awui_core::github::Runner,
    pub trees:std::sync::Arc<awui_core::worktrees::ManagedWorktrees>,
    pub board:std::sync::Arc<crate::boards::Board>,
}
