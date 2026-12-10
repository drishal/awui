// Second opinions: a record of one turn asked of another harness, kept in the state folder.
// The answer itself remains the other harness's transcript; only its opening words are read back
// on listing (`src/server/second-opinions.ts`). A bad stored row never discards unrelated rows.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde_json::{Value, json};

pub const MAX_SECOND_OPINIONS_PER_CHAT: usize = 20;
pub const MAX_OPINION_ASK_CHARS: usize = 2_000;
pub const MAX_OPINION_REPORT_CHARS: usize = 2_000;

#[derive(Debug)]
pub struct SecondOpinions {
    file: Option<PathBuf>,
    /// Insertion order comes from the harness-specific map below; BTreeMap only keeps chat keys stable.
    records: Mutex<BTreeMap<String, Vec<Value>>>,
    /// Serialize the read-modify-write cycle, not just each map insertion.
    writes: tokio::sync::Mutex<()>,
}

impl SecondOpinions {
    pub fn in_memory() -> Self { Self { file: None, records: Mutex::new(BTreeMap::new()), writes: tokio::sync::Mutex::new(()) } }

    pub fn open(dir: &Path) -> Self {
        let store = Self { file: Some(dir.join("second-opinions.json")), records: Mutex::new(BTreeMap::new()), writes: tokio::sync::Mutex::new(()) };
        let Ok(text) = std::fs::read_to_string(store.file.as_ref().unwrap()) else { return store };
        let Ok(Value::Object(rows)) = serde_json::from_str::<Value>(&text) else { return store };
        if let Ok(mut records) = store.records.lock() {
            for (chat_id, list) in rows {
                let Some(list) = list.as_array() else { continue };
                let cleaned: Vec<Value> = list.iter().filter_map(clean_opinion).collect();
                if cleaned.is_empty() { continue; }
                let start = cleaned.len().saturating_sub(MAX_SECOND_OPINIONS_PER_CHAT);
                records.insert(chat_id, cleaned[start..].to_vec());
            }
        }
        store
    }

    /// Records are stored oldest first; the transcript's cards read newest first.
    pub fn list(&self, chat_id: &str) -> Vec<Value> {
        let mut list = self.records.lock().ok().and_then(|records| records.get(chat_id).cloned()).unwrap_or_default();
        list.reverse();
        list
    }

    /// Write synchronously, as the other small state stores do: a record write cannot overtake
    /// the previous one when a caller asks twice in quick succession.
    pub async fn add(&self, chat_id: &str, turn: u32, from: &str, to: &str, other_chat: &str, ask: &str) -> std::io::Result<Value> {
        let _writing = self.writes.lock().await;
        let record = json!({ "id": awui_harness::chats::uuid_v4(), "turn": turn, "from": from, "to": to, "chatId": other_chat, "ask": ask, "askedAt": crate::security::now_ms(), "report": Value::Null });
        let body = {
            let mut records = self.records.lock().map_err(|_| std::io::Error::other("opinion store lock"))?;
            let list = records.entry(chat_id.to_string()).or_default();
            list.push(record.clone());
            if list.len() > MAX_SECOND_OPINIONS_PER_CHAT { list.drain(..list.len() - MAX_SECOND_OPINIONS_PER_CHAT); }
            Value::Object(records.clone().into_iter().map(|(key, rows)| (key, Value::Array(rows))).collect())
        };
        if let Some(file) = &self.file {
            // One process writes this file. Preserve the shared synchronous-store behavior while
            // retaining the helper's atomic temporary file and private permissions.
            awui_core::state::write_json(file, &body).await?;
        }
        Ok(record)
    }

    /// Reports are a view over the harness's own last reply, never another transcript database.
    pub fn set_report(&self, chat_id: &str, id: &str, report: Option<String>) -> Option<Value> {
        let mut records = self.records.lock().ok()?;
        let record = records.get_mut(chat_id)?.iter_mut().find(|record| record.get("id").and_then(Value::as_str) == Some(id));
        let record = record?;
        record["report"] = report.map(Value::from).unwrap_or(Value::Null);
        Some(record.clone())
    }
}

fn clean_opinion(raw: &Value) -> Option<Value> {
    let record = raw.as_object()?;
    let text = |key: &str| record.get(key).and_then(Value::as_str);
    if text("id")?.is_empty() || !record.get("turn")?.as_u64().is_some_and(|turn| turn >= 1) { return None; }
    for key in ["from", "to", "chatId"] {
        if text(key)?.is_empty() || text(key)?.chars().count() > 64 { return None; }
    }
    if text("ask")?.encode_utf16().count() > MAX_OPINION_ASK_CHARS { return None; }
    record.get("askedAt")?.as_f64().filter(|at| at.is_finite())?;
    if !record.get("report")?.is_null() && text("report")?.encode_utf16().count() > 8_000 { return None; }
    Some(json!({ "id": text("id"), "turn": record.get("turn"), "from": text("from"), "to": text("to"), "chatId": text("chatId"), "ask": text("ask"), "askedAt": record.get("askedAt"), "report": record.get("report") }))
}

/// The last nonblank reply's opening words, with the protocol's one-character overflow marker.
pub fn report_excerpt(items: &[Value]) -> Option<String> {
    for item in items.iter().rev() {
        if item.get("kind").and_then(Value::as_str) != Some("assistant") { continue; }
        let Some(text) = item.get("text").and_then(Value::as_str) else { continue };
        let text = text.trim();
        if text.is_empty() { continue; }
        let count = text.encode_utf16().count();
        if count > MAX_OPINION_REPORT_CHARS { return Some(format!("{}…", text.chars().take(MAX_OPINION_REPORT_CHARS).collect::<String>())); }
        return Some(text.to_string());
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn report_is_last_bounded_reply_and_ignores_trailing_blank_assistant_text() {
        let items = vec![json!({"kind":"assistant","text":" first "}),json!({"kind":"assistant","text":"  "})];
        assert_eq!(report_excerpt(&items).as_deref(), Some("first"));
        assert_eq!(report_excerpt(&[json!({"kind":"assistant","text":"y".repeat(3_000)})]), Some(format!("{}…", "y".repeat(2_000))));
        assert_eq!(report_excerpt(&[json!({"kind":"user","text":"nothing"})]), None);
    }

    #[tokio::test]
    async fn records_survive_open_newest_first_and_prune_the_oldest() {
        let dir = std::env::temp_dir().join(format!("awui-opinion-unit-{}", rand::random::<u64>()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = SecondOpinions::open(&dir);
        for turn in 1..=25 { store.add("one", turn, "fake", "fake-b", &format!("child-{turn}"), &format!("q{turn}")).await.unwrap(); }
        store.add("other", 1, "fake", "fake-b", "elsewhere", "").await.unwrap();
        assert_eq!(store.list("one").len(), 20);
        assert_eq!(store.list("one")[0]["ask"], "q25");
        assert_eq!(store.list("other").len(), 1);
        let reopened = SecondOpinions::open(&dir);
        assert_eq!(reopened.list("one").len(), 20);
        #[cfg(unix)] {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(dir.join("second-opinions.json")).unwrap().permissions().mode() & 0o777, 0o600);
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
}
