//! The sidebar's bulk-selection mode behind `src/web/selection-mode.ts`: enter, leave,
//! toggle, and shift-range selection. It reuses `session_selection`'s insertion-ordered
//! vector, rather than JavaScript's `Set`. Listener subscription and React state stay in the host.

use crate::session_selection;
use serde::{Deserialize, Serialize};

/// Which ids are selected, and the row a Shift-click runs from.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SelectionMode {
    pub on: bool,
    pub ids: Vec<String>,
    pub anchor: Option<String>,
}

/// Select only the entered row, or enter empty selection mode.
pub fn enter_selection(id: Option<&str>) -> SelectionMode {
    SelectionMode { on: true, ids: id.map_or_else(Vec::new, |id| vec![id.into()]), anchor: id.map(Into::into) }
}

/// The fully off state, with no anchor carried over.
pub fn leave_selection() -> SelectionMode { SelectionMode::default() }

/// Toggle one id, or select the displayed range from the prior anchor. Off mode is inert.
pub fn toggle_selection(state: &SelectionMode, order: &[String], id: &str, shift: bool) -> SelectionMode {
    if !state.on { return state.clone(); }
    SelectionMode { on: true, ids: if shift { session_selection::ranged(order, state.anchor.as_deref(), id) } else { session_selection::toggled(&state.ids, id) }, anchor: Some(id.into()) }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn ids(values: &[&str]) -> Vec<String> { values.iter().map(|value| (*value).into()).collect() }

    #[test]
    fn entering_leaving_and_toggling_obeys_the_mode_and_anchor() {
        let mut state = enter_selection(Some("b"));
        assert_eq!(state.ids, ids(&["b"]));
        assert_eq!(state.anchor.as_deref(), Some("b"));
        state = toggle_selection(&state, &ids(&["a", "b", "c", "d"]), "d", false);
        assert_eq!(state.ids, ids(&["b", "d"]));
        state = toggle_selection(&state, &ids(&["a", "b", "c", "d"]), "a", true);
        assert_eq!(state.ids, ids(&["a", "b", "c", "d"]));
        assert_eq!(leave_selection(), SelectionMode::default());
    }

    #[test]
    fn an_off_state_does_not_quietly_toggle_and_an_empty_entry_has_no_anchor() {
        assert_eq!(toggle_selection(&SelectionMode::default(), &[], "a", false), SelectionMode::default());
        assert_eq!(enter_selection(None), SelectionMode { on: true, ids: vec![], anchor: None });
    }
}
