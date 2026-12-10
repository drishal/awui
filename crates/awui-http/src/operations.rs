//! GitHub tools and managed-tree resources shared with the host, never supplied by a model.
use std::sync::Arc;

#[derive(Clone)]
pub struct Operations {
    pub runner:awui_core::github::Runner,
    pub trees:std::sync::Arc<awui_core::worktrees::ManagedWorktrees>,
    pub board:std::sync::Arc<crate::boards::Board>,
    pub pr_watches:Arc<awui_core::pr_watches::PrWatches>,
    pub wake_pr_watches:Arc<dyn Fn()+Send+Sync>,
}
