//! Which sessions the sidebar has selected for a bulk action, ported from
//! `src/web/session-selection.ts`. A toggle preserves prior selection order, and a shift-run follows
//! the displayed list in either direction. `IndexSet` is on this machine's native TUI; it may not be
//! a dependency of this crate, so the public result is an insertion-ordered `Vec<String>`.

use std::collections::HashSet;

/// Ctrl/⌘-click: add one missing id, or remove the one already selected, preserving the others.
pub fn toggled(selection: &[String], id: &str) -> Vec<String> {
    let mut next = selection.to_vec();
    if let Some(at) = next.iter().position(|selected| selected == id) { next.remove(at); }
    else { next.push(id.into()); }
    next
}

/// Shift-click: every id from the anchor to the clicked row in display order, inclusive.
/// An absent anchor or an id no list holds selects only `id`.
pub fn ranged(ordered: &[String], anchor: Option<&str>, id: &str) -> Vec<String> {
    let Some(to) = ordered.iter().position(|candidate| candidate == id) else { return vec![id.into()]; };
    let Some(anchor) = anchor.and_then(|anchor| ordered.iter().position(|candidate| candidate == anchor)) else { return vec![id.into()]; };
    ordered[anchor.min(to)..=anchor.max(to)].to_vec()
}

/// Keep only selections that still name rows the refreshed display holds, preserving their order.
pub fn retained(selection: &[String], ordered: &[String]) -> Vec<String> {
    let present: HashSet<&String> = ordered.iter().collect();
    selection.iter().filter(|id| present.contains(id)).cloned().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(ids: &[&str]) -> Vec<String> { ids.iter().map(|id| (*id).into()).collect() }

    #[test]
    fn toggle_preserves_other_ids_and_input_order() {
        let before = strings(&["a", "c"]);
        assert_eq!(toggled(&before, "b"), strings(&["a", "c", "b"]));
        assert_eq!(toggled(&before, "a"), strings(&["c"]));
        assert_eq!(before, strings(&["a", "c"]));
    }

    #[test]
    fn a_range_works_in_either_direction() {
        let ordered = strings(&["a", "b", "c", "d"]);
        assert_eq!(ranged(&ordered, Some("a"), "c"), strings(&["a", "b", "c"]));
        assert_eq!(ranged(&ordered, Some("d"), "b"), strings(&["b", "c", "d"]));
        assert_eq!(ranged(&ordered, Some("b"), "b"), strings(&["b"]));
    }

    #[test]
    fn a_missing_anchor_or_row_falls_back_to_the_clicked_row() {
        let ordered = strings(&["a", "b"]);
        assert_eq!(ranged(&ordered, None, "b"), strings(&["b"]));
        assert_eq!(ranged(&ordered, Some("gone"), "b"), strings(&["b"]));
        assert_eq!(ranged(&ordered, Some("a"), "gone"), strings(&["gone"]));
    }

    #[test]
    fn a_refresh_never_leaves_a_selection_for_a_row_no_longer_shown() {
        assert_eq!(retained(&strings(&["a", "b", "c"]), &strings(&["b", "c", "d"])), strings(&["b", "c"]));
        assert!(retained(&strings(&["a"]), &[]).is_empty());
        assert!(retained(&[], &strings(&["a"])).is_empty());
    }
}
