//! Where a chat's status pills sit, and the pure dock registry behind that decision,
//! ported from `src/web/status-place.ts`. The DOM element itself never crosses the FFI:
//! a native host identifies its panel slot by chat id and owns mounting portals,
//! subscriptions, and media queries.

use awui_client::StatusPlace;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const PHONE_DOCK_QUERY: &str = "(max-width: 819px)";

/// One chat's news count and whether its stack has a visible card or git lane.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DockContents { pub news: u64, pub present: bool }

/// Whether this placement sends the stack into the context panel.
pub fn status_in_panel(place: StatusPlace, phone: bool) -> bool { matches!(place, StatusPlace::Panel) || (matches!(place, StatusPlace::Auto) && phone) }

/// A panel slot only receives the chat that owns it.
pub fn dock_slot_for<'a>(slot: Option<&'a str>, chat_id: Option<&str>) -> Option<&'a str> { slot.filter(|slot| !slot.is_empty() && !chat_id.unwrap_or_default().is_empty() && Some(*slot) == chat_id) }

/// Whether a new contents record changes a chat's previous dock facts.
pub fn dock_contents_changed(previous: Option<DockContents>, contents: DockContents) -> bool { previous.unwrap_or_default() != contents }

/// An entirely empty stack is forgotten, not drawn as a zero badge.
pub fn dock_contents_kept(contents: DockContents) -> bool { contents.present || contents.news > 0 }

/// Apply a dock-contents update; callers persist this map in their view registry.
pub fn set_dock_contents(contents: &mut BTreeMap<String, DockContents>, chat_id: impl Into<String>, next: DockContents) -> bool {
    let id = chat_id.into();
    if !dock_contents_changed(contents.get(&id).copied(), next) { return false; }
    if dock_contents_kept(next) { contents.insert(id, next); } else { contents.remove(&id); }
    true
}

/// The panel's badge and idle read default to an entirely empty stack.
pub fn dock_contents<'a>(contents: &'a BTreeMap<String, DockContents>, chat_id: Option<&str>) -> &'a DockContents {
    static NOTHING: DockContents = DockContents { news: 0, present: false };
    chat_id.and_then(|id| contents.get(id)).unwrap_or(&NOTHING)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placement_moves_auto_only_on_a_phone() {
        assert!(status_in_panel(StatusPlace::Panel, false));
        assert!(status_in_panel(StatusPlace::Auto, true));
        assert!(!status_in_panel(StatusPlace::Auto, false));
        assert!(!status_in_panel(StatusPlace::Composer, true));
    }

    #[test]
    fn docks_belong_to_their_chat_and_forget_empty_contents() {
        assert_eq!(dock_slot_for(Some("a"), Some("a")), Some("a"));
        assert_eq!(dock_slot_for(Some("a"), Some("b")), None);
        assert_eq!(dock_slot_for(Some("a"), None), None);
        let mut map = BTreeMap::new();
        assert!(!set_dock_contents(&mut map, "a", DockContents::default()));
        assert!(set_dock_contents(&mut map, "a", DockContents { news: 2, present: true }));
        assert!(!set_dock_contents(&mut map, "a", DockContents { news: 2, present: true }));
        assert_eq!(dock_contents(&map, Some("a")).news, 2);
        assert!(set_dock_contents(&mut map, "a", DockContents::default()));
        assert!(map.is_empty());
    }
}
