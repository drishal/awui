//! Which chat each continuation id names on the computer that created it, for `handoff.source`.
//! A continued chat's `handoff_read` calls back over the link with its continuation id; only the
//! computer the continuation was made for may read the one source chat recorded here.
//! Kept in the state folder, newest MAX_SOURCES only, written like every other state file.
//! The same `answer` builds the heading, page text and bounded items for local and linked reads.
//! `source_call` serves a linked read on the source computer, refusing any other caller or id.

use std::{path::{Path, PathBuf}, sync::Mutex};

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Continuations remembered; the oldest drop out first.
pub const MAX_SOURCES: usize = 500;

/// The source chat a continuation id names, and the computer it was made for.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceRecord {
    pub continuation_id: String,
    pub source_chat_id: String,
    pub source_harness: String,
    pub source_native_id: String,
    /// The project folder the source chat runs in (the cold transcript lookup needs it).
    pub cwd: String,
    /// The source harness as the user knows it, for the tool's heading.
    pub from: String,
    /// The linked computer the continuation was made for (its full fingerprint).
    pub computer: String,
    pub at: i64,
}

pub struct HandoffSources {
    file: Option<PathBuf>,
    records: Mutex<Vec<SourceRecord>>,
}

impl HandoffSources {
    pub fn open(state_dir: Option<&Path>) -> Self {
        let file = state_dir.map(|dir| dir.join("handoff-sources.json"));
        let mut records = Vec::new();
        if let Some(file) = &file
            && let Ok(text) = std::fs::read_to_string(file)
            && let Ok(serde_json::Value::Array(rows)) = serde_json::from_str::<serde_json::Value>(&text)
        {
            records = rows.into_iter().filter_map(|row| serde_json::from_value::<SourceRecord>(row).ok()).collect::<Vec<_>>();
            if records.len() > MAX_SOURCES {
                records = records.split_off(records.len() - MAX_SOURCES);
            }
        }
        Self { file, records: Mutex::new(records) }
    }

    /// Record a continuation (a later one with the same id replaces it).
    pub fn add(&self, record: SourceRecord) {
        let snapshot = {
            let Ok(mut records) = self.records.lock() else { return };
            records.retain(|existing| existing.continuation_id != record.continuation_id);
            records.push(record);
            if records.len() > MAX_SOURCES {
                let overflow = records.len() - MAX_SOURCES;
                records.drain(..overflow);
            }
            records.clone()
        };
        if let Some(file) = &self.file {
            let _ = awui_core::state::write_json_sync(file, &snapshot);
        }
    }

    /// The record for a continuation id, whichever computer it was made for.
    pub fn get(&self, continuation_id: &str) -> Option<SourceRecord> {
        let records = self.records.lock().ok()?;
        records.iter().rev().find(|record| record.continuation_id == continuation_id).cloned()
    }

    /// The record for this continuation id, only when it was made for this computer.
    pub fn for_computer(&self, continuation_id: &str, computer: &str) -> Option<SourceRecord> {
        self.get(continuation_id).filter(|record| record.computer == computer)
    }
}

/// Why a turn read found nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnswerError {
    NoSuchTurn(usize),
}

/// `handoff_read`'s answer: its heading and page as text, the bounded items, and whether more exists.
#[derive(Debug, Clone, PartialEq)]
pub struct Answer {
    pub text: String,
    pub items: Vec<Value>,
    pub truncated: bool,
}

/// A closed source chat's whole conversation, numbered as its handoff numbered it: with the turns from before a compaction.
pub fn stored_conversation(adapter: &dyn awui_harness::types::Adapter, cwd: &std::path::Path, native_id: &str) -> Vec<Value> {
    let items = adapter.history(cwd, native_id);
    [awui_harness::handoff::earlier_items(adapter, cwd, native_id, &items), awui_core::envelope::visible_items(items)].concat()
}

/// Build `handoff_read`'s answer from a source chat's items, for a local read or a linked one.
pub fn answer(items: &[Value], from: &str, turn: Option<usize>, before: Option<usize>, limit: Option<usize>) -> Result<Answer, AnswerError> {
    let selected = match turn {
        Some(turn) => awui_harness::handoff::turn_items(items, turn),
        None => items.to_vec(),
    };
    if let Some(turn) = turn
        && selected.is_empty()
    {
        return Err(AnswerError::NoSuchTurn(turn));
    }
    let page = awui_orchestrate::read::read_page(&selected, awui_orchestrate::read::ReadArgs { before, limit });
    let head = match turn {
        Some(turn) => format!("From {from} · turn {turn}"),
        None => format!("From {from}"),
    };
    Ok(Answer { text: format!("{head}\n\n{}", page.text), items: page.items, truncated: page.truncated })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn record(id: &str, computer: &str) -> SourceRecord {
        SourceRecord {
            continuation_id: id.into(),
            source_chat_id: "chat-source".into(),
            source_harness: "fake".into(),
            source_native_id: "native-source".into(),
            cwd: "/project".into(),
            from: "Fake".into(),
            computer: computer.into(),
            at: 1,
        }
    }

    #[test]
    fn only_the_computer_a_continuation_was_made_for_reads_it_and_the_map_survives_a_reopen() {
        let directory = std::env::temp_dir().join(format!("awui-handoff-sources-{}", rand::random::<u64>()));
        std::fs::create_dir_all(&directory).unwrap();
        let sources = HandoffSources::open(Some(&directory));
        sources.add(record("ho_one", "target-a"));
        assert_eq!(sources.for_computer("ho_one", "target-a").map(|record| record.source_chat_id), Some("chat-source".into()));
        assert!(sources.for_computer("ho_one", "target-b").is_none(), "another computer may not read it");
        assert!(sources.for_computer("ho_unknown", "target-a").is_none(), "an unknown id reads nothing");
        let reopened = HandoffSources::open(Some(&directory));
        assert_eq!(reopened.for_computer("ho_one", "target-a").map(|record| record.continuation_id), Some("ho_one".into()));
        #[cfg(unix)] {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(directory.join("handoff-sources.json")).unwrap().permissions().mode() & 0o777, 0o600);
        }
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn only_the_newest_sources_survive() {
        let sources = HandoffSources::open(None);
        for index in 0..(MAX_SOURCES + 5) {
            sources.add(record(&format!("ho_{index}"), "target-a"));
        }
        assert!(sources.for_computer("ho_0", "target-a").is_none());
        assert!(sources.for_computer(&format!("ho_{}", MAX_SOURCES + 4), "target-a").is_some());
    }

    #[test]
    fn a_turn_answer_reads_one_turn_and_a_page_answer_reads_the_newest_items() {
        let items = vec![
            json!({"kind":"user","id":"u1","text":"first question"}),
            json!({"kind":"assistant","id":"a1","text":"first answer"}),
            json!({"kind":"user","id":"u2","text":"second question"}),
            json!({"kind":"assistant","id":"a2","text":"second answer"}),
        ];
        let turn = answer(&items, "Fake", Some(2), None, None).unwrap();
        assert!(turn.text.starts_with("From Fake · turn 2"), "{}", turn.text);
        assert_eq!(turn.items.len(), 2);
        assert_eq!(turn.items[0]["text"], "second question");
        assert_eq!(answer(&items, "Fake", Some(9), None, None).unwrap_err(), AnswerError::NoSuchTurn(9));
        let page = answer(&items, "Fake", None, Some(1), Some(2)).unwrap();
        assert!(page.text.starts_with("From Fake\n\n2 items, 1 older left out"), "{}", page.text);
        assert!(page.truncated);
    }
}
