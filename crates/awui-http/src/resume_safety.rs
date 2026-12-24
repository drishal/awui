//! One-live-writer guards for native session resumes.
//!
//! Board membership is not a UI filter: a room owns its current and tombstoned
//! native sessions. A side chat keeps its identity and enforced read-only launch;
//! a discarded one never resurrects as an ordinary chat. Harness lease probes are
//! optional: an old/unsupported/timeout answer is no reason to invent ownership.

use awui_harness::types::Adapter;
use crate::app::AppState;
use crate::boards::{MemberRecord, NativeSessionRef, RoomRecord};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    pub status: u16,
    pub code: &'static str,
    pub message: String,
}

fn refusal(status: u16, code: &'static str, message: impl Into<String>) -> Refusal {
    Refusal { status, code, message: message.into() }
}

fn member_session(member: &MemberRecord) -> Option<&NativeSessionRef> {
    member.native_session.as_ref()
}

/// Compare IDs without holding a Board room's lock throughout a network probe.
pub fn owned_session(rooms: &[RoomRecord], harness_id: &str, native_id: &str) -> bool {
    rooms.iter().any(|room| {
        room.members.iter().filter_map(member_session).chain(room.tombstones.iter())
            .any(|native| native.harness_id == harness_id && native.native_id == native_id)
    })
}

pub fn owns_board_session(state: &AppState, harness_id: &str, native_id: &str) -> bool {
    owned_session(&state.boards().rooms(), harness_id, native_id)
}

pub fn check_board(state: &AppState, adapter: &dyn Adapter, native_id: &str) -> Result<(), Refusal> {
    if owns_board_session(state, adapter.id(), native_id) {
        return Err(refusal(404, "not_found", "That session belongs to a Board room"));
    }
    Ok(())
}

/// Pure side continuity rule, so the reference discard/read-only refusal is exercised
/// without a running server or credentials.
pub fn check_side(
    record: Option<&crate::side_chats::SideChatRecord>,
    owned: bool,
    read_only: bool,
    display: &str,
) -> Result<Option<crate::side_chats::SideChatRecord>, Refusal> {
    if let Some(record) = record {
        if record.read_only && !read_only {
            return Err(refusal(409, "side_read_only_unavailable", format!("{display} can no longer open a session read-only, so this side chat cannot be reopened safely")));
        }
        return Ok(Some(record.clone()));
    }
    if owned {
        return Err(refusal(409, "side_discarded", "This side chat was discarded; start a new one with /btw"));
    }
    Ok(None)
}

pub fn side_record(state: &AppState, adapter: &dyn Adapter, session_id: &str) -> Result<Option<crate::side_chats::SideChatRecord>, Refusal> {
    let record = state.side_chats().for_session(session_id);
    check_side(record.as_ref(), state.side_chats().owns_session(session_id), adapter.capabilities().supports_read_only_open, adapter.display_name())
}

/// A wake always asks whether another writer holds the native session, even though the parked
/// shell is in the live map: an unanswered probe refuses (a check with no answer is not "none").
pub fn check_for_wake(state: &AppState, adapter: &dyn Adapter, native_id: &str) -> Result<(), Refusal> {
    match adapter.held_elsewhere(native_id) {
        Ok(false) => Ok(()),
        Ok(true) => Err(refusal(409, "session_held", format!("This session is open in another {}: close that one first, or opening it here would run a second {} on the same session", adapter.display_name(), adapter.display_name()))),
        Err(_) => Err(refusal(409, "session_held", format!("Could not check whether this session is open in another {}", adapter.display_name()))),
    }
}

/// A Board-owned session never attaches to a server's ordinary list or creates a second writer.
pub fn check_lease(state: &AppState, adapter: &dyn Adapter, native_id: &str) -> Result<(), Refusal> {
    if state.chats().live_for(adapter.id(), native_id).is_none() && adapter.held_elsewhere(native_id).unwrap_or(false) {
        return Err(refusal(409, "session_held", format!("This session is open in another {}: close that one first, or opening it here would run a second {} on the same session", adapter.display_name(), adapter.display_name())));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn active_members_and_tombstones_both_own_sessions() {
        let room = |session: Option<NativeSessionRef>, tombs: &[&'static str]| {
            crate::boards::RoomRecord {
                id: "room".into(), name: "Room".into(), topic: None, workspace_id: "w".into(), workspace_name: String::new(), workspace_path: String::new(), archived: false,
                lead_member_id: None, members: vec![MemberRecord { id: "m".into(), bot_id: "b".into(), handle: "bot".into(), rank: 0, can_lead: true, consultable: false, consultants: vec![], enabled: true, native_session: session, delivered_seq: 0, session_revision: 0 }],
                budgets: Default::default(), tombstones: tombs.iter().map(|id| NativeSessionRef { harness_id: "fake".into(), native_id: id.to_string() }).collect(), created_at: 0, updated_at: 0,
            }
        };
        let active = NativeSessionRef { harness_id: "fake".into(), native_id: "active".into() };
        let rooms = [room(Some(active), &["old"]), room(None, &[])];
        assert!(owned_session(&rooms, "fake", "active"));
        assert!(owned_session(&rooms, "fake", "old"));
        assert!(!owned_session(&rooms, "fake", "new"));
    }

    #[test]
    fn a_discarded_side_and_a_removed_read_only_capability_are_explicit_refusals() {
        let discarded = check_side(None, true, false, "Fake").unwrap_err();
        assert_eq!(discarded.code, "side_discarded");
        let read_only = crate::side_chats::SideChatRecord {
            id: "side".into(), parent_session_id: "fake:parent".into(), read_only: true,
            ..Default::default()
        };
        assert_eq!(check_side(Some(&read_only), true, false, "Fake").unwrap_err().code, "side_read_only_unavailable");
        assert_eq!(check_side(Some(&read_only), true, true, "Fake").unwrap(), Some(read_only));
        assert_eq!(check_side(None, false, false, "Fake").unwrap(), None);
    }
}
