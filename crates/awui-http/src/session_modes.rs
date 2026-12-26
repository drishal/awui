//! The permission mode a person last picked in a session, in the state folder. A harness keeps a mode for its own
//! process only (Claude Code's set_permission_mode, an ACP agent's session/set_mode), and awui starts a new process each
//! time a chat is reopened, wakes from hibernation, or outlives a server restart: without this, a chat set to "Skip all
//! permissions" would be back to asking. Only what a person picked in the chat is recorded, and what that chat's mode
//! then became (an approved plan leaves plan mode); a mode the harness opened in by itself is not. A new chat starts at
//! the harness's own default, as before. (session-modes.ts's twin, and the same file.)
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde_json::{Value, json};

/// Sessions whose mode is kept; the ones picked longest ago drop out first.
pub const MAX_SESSION_MODES: usize = 500;

#[derive(Debug, Default)]
pub struct SessionModes {
    file: Option<PathBuf>,
    /// Session id (`<harness>:<native id>`), its mode, and when it was picked; the oldest pick first.
    held: Mutex<Vec<(String, String, i64)>>,
}

impl SessionModes {
    pub fn open(state_dir: &Path) -> Self {
        let file = state_dir.join("session-modes.json");
        let stored = std::fs::read_to_string(&file).ok().and_then(|text| serde_json::from_str::<Value>(&text).ok()).unwrap_or(Value::Null);
        let mut held: Vec<(String, String, i64)> = stored.as_object().into_iter().flatten().filter_map(|(id, row)| {
            let (mode, at) = (row["mode"].as_str()?, row["at"].as_f64()?);
            valid(id, mode).then(|| (id.clone(), mode.to_string(), at as i64))
        }).collect();
        held.sort_by_key(|(_, _, at)| *at);
        trim(&mut held);
        Self { file: Some(file), held: Mutex::new(held) }
    }

    pub fn get(&self, session_id: &str) -> Option<String> {
        self.held.lock().ok()?.iter().find(|(id, _, _)| id == session_id).map(|(_, mode, _)| mode.clone())
    }

    pub fn set(&self, session_id: &str, mode: &str, at: i64) {
        let Ok(mut held) = self.held.lock() else { return };
        if !valid(session_id, mode) || held.iter().any(|(id, kept, _)| id == session_id && kept == mode) { return; }
        held.retain(|(id, _, _)| id != session_id);
        held.push((session_id.to_string(), mode.to_string(), at));
        trim(&mut held);
        let Some(file) = &self.file else { return };
        let rows: serde_json::Map<String, Value> = held.iter().map(|(id, mode, at)| (id.clone(), json!({ "mode": mode, "at": at }))).collect();
        if let Err(error) = awui_core::state::write_json_sync(file, &Value::Object(rows)) { eprintln!("awui: could not save the permission modes: {error}"); }
    }
}

impl awui_harness::chats::KeptModes for SessionModes {
    fn mode_of(&self, session_id: &str) -> Option<String> { self.get(session_id) }
    fn keep_mode(&self, session_id: &str, mode: &str) { self.set(session_id, mode, crate::security::now_ms()); }
}

fn trim(held: &mut Vec<(String, String, i64)>) {
    let extra = held.len().saturating_sub(MAX_SESSION_MODES);
    held.drain(..extra);
}

fn valid(session_id: &str, mode: &str) -> bool {
    (1..=300).contains(&session_id.len()) && (1..=100).contains(&mode.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_newest_picks_survive_a_restart_and_junk_does_not() {
        let dir = std::env::temp_dir().join(format!("awui-session-modes-{}", rand::random::<u64>()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = SessionModes::open(&dir);
        for at in 0..=MAX_SESSION_MODES as i64 { store.set(&format!("claude:{at}"), "plan", at); }
        store.set("claude:1", "bypassPermissions", 9_999);
        store.set("", "plan", 1);
        let again = SessionModes::open(&dir);
        assert_eq!(again.get("claude:0"), None);
        assert_eq!(again.get("claude:1").as_deref(), Some("bypassPermissions"));
        assert_eq!(again.get("claude:2").as_deref(), Some("plan"));
        std::fs::write(dir.join("session-modes.json"), r#"{"claude:a":{"mode":"plan"},"claude:b":7,"claude:c":{"mode":"plan","at":3}}"#).unwrap();
        let read = SessionModes::open(&dir);
        assert_eq!((read.get("claude:a"), read.get("claude:b"), read.get("claude:c").as_deref()), (None, None, Some("plan")));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
