//! When the phone's composer folds to one pill row (`src/web/composer-fold.ts`). It stays open while the person is
//! writing, when folding would hide anything in use, and while a run needs its Steer, Follow-up, or Stop controls.

use serde::{Deserialize, Serialize};

/// The facts the composer knows about its box and run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FoldState {
    /// A phone-width screen; a wide screen keeps its pickers in view.
    pub phone: bool,
    /// The start screen's main composer never folds.
    pub hero: bool,
    pub closed: bool,
    /// The box has focus, or focus is still inside its card.
    pub writing: bool,
    pub text: String,
    pub images: usize,
    pub pastes: usize,
    pub menu_open: bool,
    pub dragging: bool,
    /// A run is going, stopping, or compacting.
    pub busy: bool,
}

/// Whether folding leaves an idle, empty phone composer with nothing hidden.
pub fn composer_folded(state: &FoldState) -> bool {
    state.phone && !state.hero && !state.closed && !state.writing && state.text.is_empty() && state.images == 0 && state.pastes == 0 && !state.menu_open && !state.dragging && !state.busy
}

#[cfg(test)]
mod tests {
    use super::*;
    fn idle() -> FoldState { FoldState { phone: true, hero: false, closed: false, writing: false, text: String::new(), images: 0, pastes: 0, menu_open: false, dragging: false, busy: false } }
    #[test]
    fn folds_only_an_idle_empty_phone_composer() {
        assert!(composer_folded(&idle()));
        for state in [
            FoldState { writing: true, ..idle() }, FoldState { text: " ".into(), ..idle() }, FoldState { images: 1, ..idle() },
            FoldState { pastes: 1, ..idle() }, FoldState { menu_open: true, ..idle() }, FoldState { dragging: true, ..idle() },
            FoldState { phone: false, ..idle() }, FoldState { hero: true, ..idle() }, FoldState { closed: true, ..idle() }, FoldState { busy: true, ..idle() },
        ] { assert!(!composer_folded(&state)); }
    }
}
