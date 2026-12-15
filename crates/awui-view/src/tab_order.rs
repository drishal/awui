//! The order of a session tab strip, ported from `src/web/tab-order.ts`. Pinned tabs always sit left
//! of the others. Moves and drags stay inside their group; only pinning crosses the line.

use crate::tabs::{Tab, TabState};
use serde::{Deserialize, Serialize};

/// Where a tab sat when a drag began (pixels in the strip's coordinates).
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TabRect {
    pub left: f64,
    pub width: f64,
}

/// How many tabs are pinned; since pins lead, also the index of the first unpinned one.
pub fn pinned_count(tabs: &[Tab]) -> usize { tabs.iter().filter(|tab| tab.pinned == Some(true)).count() }

/// Pinned tabs first, with each group's original order retained.
pub fn keep_groups(tabs: &[Tab]) -> Vec<Tab> {
    tabs.iter().filter(|tab| tab.pinned == Some(true)).chain(tabs.iter().filter(|tab| tab.pinned != Some(true))).cloned().collect()
}

/// The first and last index of the group the tab belongs to, or `None` for an empty group.
pub fn group_range(tabs: &[Tab], index: i64) -> Option<(i64, i64)> {
    let pinned = pinned_count(tabs) as i64;
    if tabs.get(index.max(0) as usize).filter(|_| index >= 0).is_some_and(|tab| tab.pinned == Some(true)) { Some((0, pinned - 1)) } else if !tabs.is_empty() { Some((pinned, tabs.len() as i64 - 1)) } else { Some((pinned, -1)) }
}

fn reorder(state: &TabState, tabs: &[Tab], from: usize, to: usize) -> TabState {
    let shown = state.tabs.get(state.active.max(0) as usize).filter(|_| state.active >= 0).map(|tab| tab.key.clone());
    let mut next = tabs.to_vec();
    if from >= next.len() { return state.clone(); }
    let tab = next.remove(from);
    next.insert(to.min(next.len()), tab);
    // Key, not object identity: pin updates create a replacement value.
    TabState { active: shown.and_then(|key| next.iter().position(|tab| tab.key == key)).map_or(state.active, |at| at as i64), tabs: next }
}

/// Move a tab, clamped to its pinned or unpinned group.
pub fn move_tab(state: &TabState, from: i64, to: i64) -> TabState {
    if from < 0 || from >= state.tabs.len() as i64 { return state.clone(); }
    let Some((lo, hi)) = group_range(&state.tabs, from) else { return state.clone(); };
    let target = to.clamp(lo, hi);
    if target == from { state.clone() } else { reorder(state, &state.tabs, from as usize, target as usize) }
}

/// Pin to the end of the pinned group, or unpin to the start of the others.
pub fn set_pinned(state: &TabState, index: i64, pinned: bool) -> TabState {
    let Some(tab) = state.tabs.get(index.max(0) as usize).filter(|_| index >= 0) else { return state.clone(); };
    if (tab.pinned == Some(true)) == pinned { return state.clone(); }
    let pinned_count = pinned_count(&state.tabs) as i64;
    let mut tabs = state.tabs.clone();
    tabs[index as usize].pinned = pinned.then_some(true);
    reorder(state, &tabs, index as usize, if pinned { pinned_count } else { (pinned_count - 1).max(0) } as usize)
}

/// Where a dragged tab lands: the count of other group members whose midpoint lies to its left.
pub fn drop_slot(tabs: &[Tab], rects: &[TabRect], from: i64, dx: f64) -> i64 {
    let Some(mine) = rects.get(from.max(0) as usize).filter(|_| from >= 0) else { return from; };
    let Some((lo, hi)) = group_range(tabs, from) else { return from; };
    let middle = mine.left + mine.width / 2.0 + dx;
    let mut slot = lo;
    for i in lo..=hi {
        if i == from { continue; }
        if let Some(rect) = rects.get(i.max(0) as usize) {
            if rect.left + rect.width / 2.0 < middle { slot += 1; }
        }
    }
    slot.min(hi)
}

/// Keep a dragged tab close enough to its neighbours to reach either end of its group.
pub fn clamp_drag(tabs: &[Tab], rects: &[TabRect], from: i64, dx: f64) -> f64 {
    let Some((lo, hi)) = group_range(tabs, from) else { return 0.0; };
    let (Some(mine), Some(first), Some(last)) = (rects.get(from.max(0) as usize).filter(|_| from >= 0), rects.get(lo.max(0) as usize), rects.get(hi.max(0) as usize)) else { return 0.0; };
    let left = first.left + first.width.min(mine.width) / 2.0 - mine.left - mine.width / 2.0;
    let right = last.left + last.width / 2.0 - mine.left - last.width.min(mine.width) / 2.0;
    dx.clamp(left, right)
}

/// Which way another tab slides while `from` is dragged to `to`: left, right, or not at all.
pub fn slide_of(i: i64, from: i64, to: i64) -> i64 {
    if from < to && i > from && i <= to { -1 } else if to < from && i >= to && i < from { 1 } else { 0 }
}

/// How far the pointer travels before a press becomes a drag (the web strip's 5 px of slack, so a click stays a click).
pub const DRAG_LIFT_PX: f64 = 5.0;

/// One pointer drag on the tab strip, as `TabStrip.tsx` holds it: the tabs and their boxes when the
/// press began, how far the pointer has taken the lifted tab (clamped inside its group), and the slot
/// it would drop into. Pure: a host feeds it pointer travel and applies `shift` as offsets; dropping is
/// `finish`, and letting go early (Escape, a cancelled pointer) is dropping the value without `finish`.
#[derive(Debug, Clone, PartialEq)]
pub struct TabDrag {
    /// The dragged tab's index when the press began.
    pub from: usize,
    /// Every tab's box when the press began, in strip order.
    pub rects: Vec<TabRect>,
    /// The dragged tab's width: how far the tabs it passes slide.
    pub width: f64,
    /// Raw pointer travel since the press (latest Move); drives the lift threshold.
    pub pointer_dx: f64,
    /// Clamped travel: where the lifted tab sits. Zero until the lift activates.
    pub dx: f64,
    /// The slot the tab would drop into now (its own index while not lifted).
    pub to: usize,
    /// Whether the pointer travelled past the lift threshold.
    pub active: bool,
}

impl TabDrag {
    /// Begin a press on tab `from`, over the boxes measured at press time; `None` when there is no such tab or box.
    pub fn begin(rects: &[TabRect], tab_count: usize, from: usize) -> Option<TabDrag> {
        if from >= tab_count { return None; }
        let mine = rects.get(from)?;
        Some(TabDrag { from, rects: rects.to_vec(), width: mine.width, pointer_dx: 0.0, dx: 0.0, to: from, active: false })
    }

    /// The pointer travelled `raw_dx` px from the press (signed, latest Move). Past the lift threshold
    /// the lifted tab follows the clamped travel and `to` is the slot under its middle.
    pub fn move_to(&mut self, tabs: &[Tab], raw_dx: f64) {
        self.pointer_dx = raw_dx;
        if !self.active && raw_dx.abs() < DRAG_LIFT_PX { return; }
        self.active = true;
        self.dx = clamp_drag(tabs, &self.rects, self.from as i64, raw_dx);
        self.to = drop_slot(tabs, &self.rects, self.from as i64, self.dx).max(0) as usize;
    }

    /// How far tab `i` is offset right now: the lifted tab follows the pointer; the tabs it passes
    /// slide one dragged width toward the gap (the web's `slideOf(i, from, to) * width`).
    pub fn shift(&self, i: usize) -> f64 {
        if !self.active { return 0.0; }
        if i == self.from { self.dx } else { slide_of(i as i64, self.from as i64, self.to as i64) as f64 * self.width }
    }

    /// The drop: `(from, to)` to reorder by, when the drag lifted and would land elsewhere. A press that
    /// never lifted is a click, and a lifted tab over its own slot changes nothing: both return `None`.
    pub fn finish(&self) -> Option<(usize, usize)> {
        if self.active && self.to != self.from { Some((self.from, self.to)) } else { None }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tab(key: &str, pinned: bool) -> Tab { Tab { key: key.into(), pinned: pinned.then_some(true), ..Default::default() } }
    fn make_state(keys: &str, active: i64) -> TabState {
        TabState { tabs: keys.split(' ').map(|key| tab(key.trim_end_matches('*'), key.ends_with('*'))).collect(), active }
    }
    fn show(state: &TabState) -> String { state.tabs.iter().map(|tab| format!("{}{}", tab.key, if tab.pinned == Some(true) { "*" } else { "" })).collect::<Vec<_>>().join(" ") }
    fn rects() -> Vec<TabRect> { [(0.0, 60.0), (60.0, 60.0), (120.0, 100.0), (220.0, 100.0)].into_iter().map(|(left, width)| TabRect { left, width }).collect() }

    #[test]
    fn moves_within_groups_and_keeps_the_shown_tab() {
        let state = make_state("a b c", 1);
        let moved = move_tab(&state, 2, 0);
        assert_eq!(show(&moved), "c a b");
        assert_eq!(moved.active, 2);
        assert_eq!(move_tab(&state, 1, 1), state);
        assert_eq!(move_tab(&state, -1, 1), state);
        let grouped = make_state("a* b* c d", 0);
        assert_eq!(group_range(&grouped.tabs, 0), Some((0, 1)));
        assert_eq!(group_range(&grouped.tabs, 3), Some((2, 3)));
        assert_eq!(show(&move_tab(&grouped, 3, 0)), "a* b* d c");
        assert_eq!(show(&move_tab(&grouped, 0, 3)), "b* a* c d");
    }

    #[test]
    fn pins_and_unpins_at_the_group_edges() {
        let mut state = set_pinned(&make_state("a b c d", 3), 2, true);
        assert_eq!(show(&state), "c* a b d");
        assert_eq!(state.active, 3);
        state = set_pinned(&state, 2, true);
        state = set_pinned(&state, 0, false);
        assert_eq!(show(&state), "b* c a d");
        assert_eq!(state.tabs[1].pinned, None);
        assert_eq!(pinned_count(&state.tabs), 1);
        assert_eq!(keep_groups(&make_state("a b* c d*", 0).tabs).iter().map(|t| t.key.as_str()).collect::<Vec<_>>(), ["b", "d", "a", "c"]);
    }

    #[test]
    fn drag_positions_respect_midpoints_and_edges() {
        let state = make_state("a* b* c d", 0);
        let rects = rects();
        for (from, dx, expected) in [(3, -40.0, 3), (3, -110.0, 2), (2, 110.0, 3), (0, 70.0, 1), (0, 10.0, 0), (3, -1000.0, 2), (0, 1000.0, 1)] {
            assert_eq!(drop_slot(&state.tabs, &rects, from, dx), expected);
        }
        for (from, dx, expected) in [(3, -1000.0, -100.0), (2, 1000.0, 100.0), (0, -50.0, 0.0), (0, 1000.0, 60.0)] {
            assert_eq!(clamp_drag(&state.tabs, &rects, from, dx), expected);
        }
        let unequal = [TabRect { left: 0.0, width: 150.0 }, TabRect { left: 150.0, width: 330.0 }];
        assert_eq!(clamp_drag(&make_state("c d", 0).tabs, &unequal, 1, -240.0), -240.0);
        assert_eq!(drop_slot(&make_state("c d", 0).tabs, &unequal, 1, -240.0), 0);
    }

    #[test]
    fn a_press_lifts_only_past_five_px_and_a_click_drops_nowhere() {
        let state = make_state("a b c d", 0);
        let mut drag = TabDrag::begin(&rects(), state.tabs.len(), 1).expect("a press on b");
        drag.move_to(&state.tabs, 4.9);
        assert!(!drag.active && drag.dx == 0.0 && drag.shift(1) == 0.0, "4.9 px is still a click");
        assert_eq!(drag.finish(), None);
        drag.move_to(&state.tabs, 5.0);
        assert!(drag.active, "5 px lifts (the web's < 5 check)");
        assert_eq!(drag.finish(), None, "lifted over its own slot drops nowhere");
        assert_eq!(TabDrag::begin(&rects(), 4, 9), None, "no tab, no drag");
        assert_eq!(TabDrag::begin(&rects()[..2], 4, 3), None, "no box, no drag");
    }

    #[test]
    fn a_drag_clamps_to_its_group_slides_the_passed_tabs_and_finishes_at_the_slot() {
        let state = make_state("a* b* c d", 2);
        let rects = rects();
        // d (index 3, unpinned group 2..4) dragged left past c's middle: lands at 2, c slides right by d's width.
        let mut drag = TabDrag::begin(&rects, state.tabs.len(), 3).expect("a press on d");
        drag.move_to(&state.tabs, -1000.0);
        assert_eq!(drag.dx, -100.0, "clamped so its middle can reach c's edge, no further into the pins");
        assert_eq!(drag.to, 2);
        assert_eq!(drag.shift(3), -100.0, "the lifted tab follows the clamped pointer");
        assert_eq!(drag.shift(2), 100.0, "c slides one dragged width toward the gap");
        assert_eq!((drag.shift(0), drag.shift(1)), (0.0, 0.0), "the pinned group never moves");
        assert_eq!(drag.finish(), Some((3, 2)));
        // The web's tie at a group's far middle: a dragged right, its middle meets b's exactly at the
        // clamp, and dropSlot's strict < keeps it home; dragged left, b does cross into a's slot.
        let mut first = TabDrag::begin(&rects, state.tabs.len(), 0).expect("a press on a");
        first.move_to(&state.tabs, 1000.0);
        assert_eq!((first.dx, first.to, first.finish()), (60.0, 0, None));
        let mut second = TabDrag::begin(&rects, state.tabs.len(), 1).expect("a press on b");
        second.move_to(&state.tabs, -1000.0);
        assert_eq!((second.dx, second.to, second.finish()), (-60.0, 0, Some((1, 0))));
        assert_eq!((second.shift(0), second.shift(1)), (60.0, -60.0));
    }

    #[test]
    fn passed_tabs_slide_toward_the_gap() {
        assert_eq!((0..4).map(|i| slide_of(i, 3, 1)).collect::<Vec<_>>(), [0, 1, 1, 0]);
        assert_eq!((0..4).map(|i| slide_of(i, 0, 2)).collect::<Vec<_>>(), [0, -1, -1, 0]);
        assert_eq!((0..4).map(|i| slide_of(i, 2, 2)).collect::<Vec<_>>(), [0, 0, 0, 0]);
    }
}
