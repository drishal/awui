//! This device's own choices (the web keeps them in browser storage through `storage.ts`): a "Don't ask again" and the
//! like, which belong to the person at this machine rather than to the server's config. One small JSON object in the
//! client's own state folder (`$XDG_STATE_HOME/awui-rune/prefs.json`, never the server's), written whole through a temp
//! file and a rename so a crash mid-write leaves the old file, at mode 0600. A missing or unreadable file is an empty
//! one: a preference is a convenience, never a reason to refuse to start.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde_json::Value;

pub struct Prefs {
    path: Option<PathBuf>,
    values: BTreeMap<String, Value>,
}

impl Prefs {
    /// The device's file, read once at start. `AWUI_RUNE_STATE` names another folder (tests, a second profile).
    pub fn load() -> Prefs {
        let dir = std::env::var_os("AWUI_RUNE_STATE").map(PathBuf::from).or_else(|| {
            std::env::var_os("XDG_STATE_HOME").map(PathBuf::from).or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/state"))).map(|state| state.join("awui-rune"))
        });
        let path = dir.map(|dir| dir.join("prefs.json"));
        let values = path.as_ref().and_then(|path| std::fs::read(path).ok()).and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default();
        Prefs { path, values }
    }

    /// An in-memory store that never touches disk, for stills and tests.
    pub fn memory() -> Prefs {
        Prefs { path: None, values: BTreeMap::new() }
    }

    pub fn flag(&self, key: &str) -> bool {
        self.values.get(key).and_then(Value::as_bool).unwrap_or(false)
    }

    /// Remember a flag. A failed write keeps the choice for this run and is not an error the person must handle.
    pub fn set_flag(&mut self, key: &str, on: bool) {
        self.values.insert(key.to_string(), Value::Bool(on));
        let _ = self.save();
    }

    fn save(&self) -> std::io::Result<()> {
        let Some(path) = &self.path else { return Ok(()) };
        let dir = path.parent().unwrap_or(path);
        std::fs::create_dir_all(dir)?;
        let temp = dir.join(".prefs.json.tmp");
        std::fs::write(&temp, serde_json::to_vec_pretty(&self.values)?)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&temp, std::fs::Permissions::from_mode(0o600))?;
        }
        std::fs::rename(&temp, path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_flag_survives_a_reload_and_a_missing_file_is_empty() {
        let dir = std::env::temp_dir().join(format!("awui-rune-prefs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut prefs = Prefs { path: Some(dir.join("prefs.json")), values: BTreeMap::new() };
        assert!(!prefs.flag("coldResumeOff"));
        prefs.set_flag("coldResumeOff", true);
        let again = Prefs { path: Some(dir.join("prefs.json")), values: serde_json::from_slice(&std::fs::read(dir.join("prefs.json")).unwrap()).unwrap() };
        assert!(again.flag("coldResumeOff"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
