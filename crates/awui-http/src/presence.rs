// Which client is visibly watching a chat or room, for push suppression.
// Only ids and flags live here: this never enters the state folder. An old entry
// expires, so background work cannot stay silent after a browser disappears.

use std::sync::Mutex;

const TTL_MS: i64 = 60_000;
const MAX_CLIENTS: usize = 200;

#[derive(Default)]
pub struct Presence {
    entries: Mutex<Vec<(String, Entry)>>,
}

struct Entry {
    chat_id: Option<String>,
    room_id: Option<String>,
    visible: bool,
    focused: bool,
    at: i64,
}

impl Presence {
    pub fn report(&self, client_id: &str, chat_id: Option<&str>, room_id: Option<&str>, visible: bool, focused: bool, at: i64) {
        if client_id.is_empty() || client_id.chars().count() > 200 || chat_id.is_some_and(|id| id.chars().count() > 200) || room_id.is_some_and(|id| id.chars().count() > 200) { return; }
        let Ok(mut entries) = self.entries.lock() else { return };
        entries.retain(|(_, entry)| at - entry.at < TTL_MS);
        entries.retain(|(id, _)| id != client_id);
        entries.push((client_id.to_string(), Entry { chat_id: chat_id.map(str::to_string), room_id: room_id.map(str::to_string), visible, focused, at }));
        // A HashMap makes eviction dependent on hash iteration order. This bounded vector
        // preserves the reference's oldest-report-first rule.
        let remove = entries.len().saturating_sub(MAX_CLIENTS);
        entries.drain(..remove);
    }

    pub fn viewed(&self, chat_id: Option<&str>, room_id: Option<&str>, at: i64) -> bool {
        let Ok(entries) = self.entries.lock() else { return false };
        entries.iter().any(|(_, entry)| {
            at - entry.at < TTL_MS
                && entry.visible
                && entry.focused
                && (chat_id.is_some_and(|id| entry.chat_id.as_deref() == Some(id)) || room_id.is_some_and(|id| entry.room_id.as_deref() == Some(id)))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suppresses_only_a_live_focused_target_and_evicts_oldest() {
        let p = Presence::default();
        p.report("one", Some("c1"), None, true, true, 1_000);
        assert!(p.viewed(Some("c1"), None, 1_001));
        assert!(!p.viewed(Some("c2"), None, 1_001));
        assert!(!p.viewed(None, Some("c1"), 1_001));
        p.report("one", Some("c1"), None, true, false, 1_002);
        assert!(!p.viewed(Some("c1"), None, 1_002));
        p.report("two", None, Some("room"), true, true, 1_003);
        assert!(p.viewed(None, Some("room"), 1_003));
        assert!(p.viewed(None, Some("room"), 60_999));
        assert!(!p.viewed(None, Some("room"), 61_003));
        for i in 0..201 { p.report(&format!("tab-{i}"), Some("c"), None, true, true, 70_000); }
        assert!(!p.viewed(Some("room"), None, 70_000));
    }
}
