//! The view models every native client draws (`src/web`'s pure modules ported): the chat fold, turns, sessions, work, PRs, races.
//! This crate owns no drawing or presentation state; clients choose how to render it.

#![forbid(unsafe_code)]

pub mod github;
pub mod fold;
pub mod model;
pub mod session;
pub mod settings;
pub mod pr;
pub mod race;

pub use pr::{
    PrDraftError, PrDraftResult, PrDraftView, PrRepairCheck, PrRepairView, PrTourFileView, PrTourPile, PrTourPileView, PrTourView, PrWatchAction,
    PR_STACK_GUIDANCE, PrStackLayerView, PrStackView, PrWatchView,
};
pub mod work;
