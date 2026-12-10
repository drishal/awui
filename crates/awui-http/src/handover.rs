// Sessions handed off to a terminal, in the state folder (`src/server/handover.ts`): when a
// chat is closed for the purpose of resuming it in the harness's own CLI, the server records
// the exact quoted resume line and refuses to resume the session here until a client says it
// is reclaiming it — a second writer must not start during the handover. The lock is one
// click to undo (the reclaim), and goes stale after a week. The harness's session files are
// never touched, and nothing is run: the user pastes the line into their own terminal.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

/// How many handovers one file keeps: a bound on the file.
pub const MAX_HANDOVERS: usize = 50;
/// A handover older than this is dropped: a lock from last month is not this week's handover.
pub const HANDOVER_TTL_MS: i64 = 7 * 24 * 60 * 60 * 1000;

/// A handover as the file keeps it: the line, and when it was recorded.
#[derive(Debug, Clone, PartialEq)]
struct HandoverMark {
    command: String,
    at: i64,
}

fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

pub struct Handovers {
    file: Option<std::path::PathBuf>,
    by_session: Mutex<HashMap<String, HandoverMark>>,
}

impl Handovers {
    pub fn in_memory() -> Self {
        Self { file: None, by_session: Mutex::new(HashMap::new()) }
    }

    pub fn open(state_dir: &std::path::Path) -> Self {
        let file = state_dir.join("handovers.json");
        let mut store = Self { file: Some(file.clone()), by_session: Mutex::new(HashMap::new()) };
        if let Ok(text) = std::fs::read_to_string(&file)
            && let Ok(value) = serde_json::from_str::<serde_json::Value>(&text)
            && let Some(object) = value.as_object()
        {
            let now = now_ms();
            for (id, mark) in object {
                let (Some(command), Some(at)) = (
                    mark.get("command").and_then(serde_json::Value::as_str),
                    mark.get("at").and_then(serde_json::Value::as_i64),
                ) else {
                    continue;
                };
                if command.is_empty() || command.chars().count() > 2000 || id.is_empty() || id.chars().count() > 512 {
                    continue;
                }
                store.by_session.lock().ok().map(|mut held| held.insert(id.clone(), HandoverMark { command: command.to_string(), at }));
            }
            store.trim(now);
        }
        store
    }

    fn trim(&self, now: i64) {
        if let Ok(mut held) = self.by_session.lock() {
            held.retain(|_, mark| now - mark.at < HANDOVER_TTL_MS);
            while held.len() > MAX_HANDOVERS {
                let Some(oldest) = held.iter().min_by_key(|(_, mark)| mark.at).map(|(id, _)| id.clone()) else { break };
                held.remove(&oldest);
            }
        }
    }

    fn persist(&self) {
        let Some(file) = &self.file else { return };
        let Ok(held) = self.by_session.lock() else { return };
        let mut object = serde_json::Map::new();
        for (id, mark) in held.iter() {
            object.insert(id.clone(), serde_json::json!({ "command": mark.command, "at": mark.at }));
        }
        if let Some(parent)=file.parent(){let _=std::fs::create_dir_all(parent);}
        let tmp=file.with_extension(format!("json.{}.tmp",std::process::id()));
        // Atomic and private from creation: a lease must never be exposed in another account's reads.
        if let Ok(text)=serde_json::to_vec(&serde_json::Value::Object(object)){
            let mut options=std::fs::OpenOptions::new();options.write(true).create(true).truncate(true);
            #[cfg(unix)]{use std::os::unix::fs::OpenOptionsExt;options.mode(0o600);}
            if let Ok(mut held)=options.open(&tmp){
                use std::io::Write as _;
                if held.write_all(&text).and_then(|_|held.sync_all()).is_ok(){let _=std::fs::rename(&tmp,file);}else{let _=std::fs::remove_file(&tmp);}
            }
        }
    }

    /// The session's handover: the line that took it over, or None.
    pub fn get(&self, session_id: &str) -> Option<String> {
        self.by_session.lock().ok()?.get(session_id).map(|mark| mark.command.clone())
    }

    pub fn has(&self, session_id: &str) -> bool {
        self.by_session.lock().is_ok_and(|held| held.contains_key(session_id))
    }

    /// Record the handover.
    pub fn set(&self, session_id: &str, command: &str) {
        if let Ok(mut held) = self.by_session.lock() {
            held.insert(session_id.to_string(), HandoverMark { command: command.to_string(), at: now_ms() });
        }
        self.trim(now_ms());
        self.persist();
    }

    /// Take the handover (a reclaim): the line it held, or None.
    pub fn take(&self, session_id: &str) -> Option<String> {
        let line = self.by_session.lock().ok()?.remove(session_id);
        self.persist();
        line.map(|mark| mark.command)
    }
}
