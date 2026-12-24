// Which conversation a handed-off chat came from, so its agent can read the original
// through the orchestration tool `handoff_read` (a turn the record folded to one line,
// a tool output it cut). One grant per handoff, keyed by the new chat's native session
// (its chat id until the harness names one), naming the source session only: the
// transcript itself stays in the source harness's own store and is read when asked.
// A grant has no expiry: it lasts while both sessions do, as t3code's thread reads do.
// Kept in the state folder, newest MAX_GRANTS only.

use std::{path::{Path, PathBuf}, sync::Mutex};

use serde::{Deserialize, Serialize};

/// Grants kept; the oldest drop out first.
pub const MAX_GRANTS: usize = 500;

/// Where a handed-off chat came from: the source session, as the harness stores it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HandoffGrant {
    /// The new chat's native session (`harness:nativeId`), or `chat:<chatId>` until it has one.
    pub key: String,
    pub source_harness: String,
    pub source_native_id: String,
    /// The project folder both chats run in (the transcript lookup needs it).
    pub cwd: String,
    /// The source harness as the user knows it, for the tool's heading.
    pub from: String,
    pub at: i64,
    /// A continued chat on another computer: that computer's fingerprint and this continuation id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_computer: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub continuation_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) fallback: Option<crate::fallbacks::Lineage>,
}

pub struct HandoffGrants {
    file: Option<PathBuf>,
    grants: Mutex<Vec<HandoffGrant>>,
}

impl HandoffGrants {
    pub fn open(state_dir: Option<&Path>) -> Self {
        let file = state_dir.map(|dir| dir.join("handoff-grants.json"));
        let mut grants = Vec::new();
        if let Some(file) = &file
            && let Ok(text) = std::fs::read_to_string(file)
            && let Ok(serde_json::Value::Array(rows)) = serde_json::from_str::<serde_json::Value>(&text)
        {
            grants = rows.into_iter().filter_map(|row| serde_json::from_value::<HandoffGrant>(row).ok()).collect::<Vec<_>>();
            if grants.len() > MAX_GRANTS {
                grants = grants.split_off(grants.len() - MAX_GRANTS);
            }
        }
        Self { file, grants: Mutex::new(grants) }
    }

    /// Record a handoff (a later one for the same chat replaces it).
    pub fn add(&self, grant: HandoffGrant) {
        let Ok(mut grants) = self.grants.lock() else { return };
        grants.retain(|existing| existing.key != grant.key);
        grants.push(grant);
        if grants.len() > MAX_GRANTS {
            let overflow = grants.len() - MAX_GRANTS;
            grants.drain(..overflow);
        }
        if let Some(file) = &self.file {
            let _ = awui_core::state::write_json_sync(file, &*grants);
        }
    }

    /// The grant for a chat: by its native session, else by its chat id (moved to the session key once it has one).
    pub fn for_chat(&self, chat_id: &str, harness_id: &str, native_id: Option<&str>) -> Option<HandoffGrant> {
        let session = native_id.map(|native| format!("{harness_id}:{native}"));
        let by_chat = {
            let Ok(grants) = self.grants.lock() else { return None };
            if let Some(session) = &session
                && let Some(found) = grants.iter().find(|grant| &grant.key == session)
            {
                return Some(found.clone());
            }
            grants.iter().find(|grant| grant.key == format!("chat:{chat_id}")).cloned()
        };
        if let (Some(grant), Some(session)) = (&by_chat, &session) {
            let mut moved = grant.clone();
            moved.key = session.clone();
            self.add(moved);
        }
        by_chat
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grant(key: &str, at: i64) -> HandoffGrant {
        HandoffGrant { key: key.into(), source_harness: "fake".into(), source_native_id: "source-native".into(), cwd: "/project".into(), from: "Fake".into(), at, source_computer: None, continuation_id: None, fallback: None }
    }

    #[test]
    fn a_chat_grant_moves_to_the_native_session_key_and_survives_a_reopen() {
        let directory = std::env::temp_dir().join(format!("awui-handoff-grants-{}", rand::random::<u64>()));
        std::fs::create_dir_all(&directory).unwrap();
        let grants = HandoffGrants::open(Some(&directory));
        grants.add(grant("chat:new-chat", 1));
        let found = grants.for_chat("new-chat", "fake-b", Some("native-1")).expect("chat grant");
        assert_eq!(found.key, "chat:new-chat");
        let moved = grants.for_chat("new-chat", "fake-b", Some("native-1")).expect("session grant");
        assert_eq!(moved.key, "fake-b:native-1");
        let reopened = HandoffGrants::open(Some(&directory));
        assert_eq!(reopened.for_chat("another-chat", "fake-b", Some("native-1")).map(|grant| grant.key), Some("fake-b:native-1".into()));
        #[cfg(unix)] {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(directory.join("handoff-grants.json")).unwrap().permissions().mode() & 0o777, 0o600);
        }
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn only_the_newest_grants_survive() {
        let grants = HandoffGrants::open(None);
        for index in 0..(MAX_GRANTS + 5) {
            grants.add(grant(&format!("chat:{index}"), index as i64));
        }
        assert!(grants.for_chat("0", "fake", None).is_none());
        assert!(grants.for_chat(&format!("{}", MAX_GRANTS + 4), "fake", None).is_some());
    }

    #[test]
    fn a_remote_grant_keeps_the_source_computer_and_continuation_id() {
        let directory = std::env::temp_dir().join(format!("awui-handoff-grants-{}", rand::random::<u64>()));
        std::fs::create_dir_all(&directory).unwrap();
        let grants = HandoffGrants::open(Some(&directory));
        let mut remote = grant("fake:target-native", 2);
        remote.source_computer = Some("aa".repeat(32));
        remote.continuation_id = Some("ho_remote".into());
        grants.add(remote);
        let reopened = HandoffGrants::open(Some(&directory));
        let found = reopened.for_chat("target-chat", "fake", Some("target-native")).expect("remote grant");
        assert_eq!(found.source_computer.as_deref(), Some("aa".repeat(32).as_str()));
        assert_eq!(found.continuation_id.as_deref(), Some("ho_remote"));
        std::fs::remove_dir_all(directory).unwrap();
    }
}
