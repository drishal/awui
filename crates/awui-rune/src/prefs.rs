//! This device's own choices (the web keeps them in browser storage through `storage.ts`): a "Don't ask again" and the
//! like, which belong to the person at this machine rather than to the server's config. One small JSON object in the
//! client's own state folder (`$XDG_STATE_HOME/awui-rune/prefs.json`, `%LOCALAPPDATA%` on Windows, never the server's), written whole through a temp
//! file and a rename so a crash mid-write leaves the old file, at mode 0600. A missing or unreadable file is an empty
//! one: a preference is a convenience, never a reason to refuse to start.
//!
//! Per-tab state rides the same object: a tab's half-written prompt under `draft.<id>` (the web's
//! own key), its open cards under `folds.<id>`, and how far it had read under `scroll.<id>`, keyed
//! by the stable session id so a tab switch or a restart brings each tab's own words back. Reads
//! are lenient and bounded like the web's storage caps; the old default folder and an older
//! prefs.json keep working, since unknown keys ride along and every read falls back to empty.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use serde_json::Value;

/// The longest composer draft one tab keeps (characters), the most open folds, and the most tabs
/// whose places are remembered — bounded the way the web's own storage is.
const MAX_DRAFT: usize = 100_000;
const MAX_FOLDS: usize = 64;
/// How long typed words may wait for the disk: the file is written whole, too much for every key.
const DRAFT_WAIT: Duration = Duration::from_millis(400);

/// As much of a draft as is kept.
fn kept(text: &str) -> &str {
    text.char_indices().nth(MAX_DRAFT).map_or(text, |(at, _)| &text[..at])
}

pub struct Prefs {
    path: Option<PathBuf>,
    values: BTreeMap<String, Value>,
    /// Since when typed words are only in memory.
    unsaved: Option<Instant>,
}

impl Prefs {
    /// The device's file, read once at start. `AWUI_RUNE_STATE` names another folder (tests, a second profile); without it, a
    /// demo or headless run keeps its choices in memory.
    pub fn load() -> Prefs {
        // `State::new()` loads the device's prefs, and hundreds of tests build a State: under test they would read and
        // overwrite the person's real tabs and settings. A test that wants a file names one with `Prefs::at`.
        if cfg!(test) { return Prefs::memory(); }
        let named = std::env::var_os("AWUI_RUNE_STATE").map(PathBuf::from);
        // A scene, a still or the demo fills the client with invented tabs and drafts: saved, they would replace the person's own.
        if named.is_none() && (throwaway(std::env::args().skip(1)) || crate::DEMO.load(std::sync::atomic::Ordering::Relaxed)) { return Prefs::memory(); }
        let dir = named.or_else(|| {
            let state = |name: &str| std::env::var_os(name).filter(|value| !value.is_empty()).map(PathBuf::from);
            state("XDG_STATE_HOME").or_else(|| if cfg!(windows) { state("LOCALAPPDATA") } else { None }).or_else(|| state("HOME").map(|home| home.join(".local/state"))).map(|state| state.join("awui-rune"))
        });
        dir.map_or_else(Prefs::memory, |dir| Prefs::at(dir.join("prefs.json")))
    }

    /// An in-memory store that never touches disk, for stills and tests.
    pub fn memory() -> Prefs {
        Prefs { path: None, values: BTreeMap::new(), unsaved: None }
    }

    /// A store at an explicit file, read once (tests, a second profile); never the device's own.
    pub fn at(path: PathBuf) -> Prefs {
        let values = std::fs::read(&path).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default();
        Prefs { path: Some(path), values, unsaved: None }
    }

    pub fn flag(&self, key: &str) -> bool {
        self.values.get(key).and_then(Value::as_bool).unwrap_or(false)
    }

    /// A flag whose default is on (the web's `liquidEffects`, which starts on until Simple is chosen).
    pub fn flag_or(&self, key: &str, default: bool) -> bool {
        self.values.get(key).and_then(Value::as_bool).unwrap_or(default)
    }

    /// Whether anything is remembered under this key.
    pub fn has(&self, key: &str) -> bool { self.values.contains_key(key) }

    /// Forget one choice, so what it overrode applies again.
    pub fn forget(&mut self, key: &str) {
        if self.values.remove(key).is_some() { let _ = self.save(); }
    }

    /// Remember a flag. A failed write keeps the choice for this run and is not an error the person must handle.
    pub fn set_flag(&mut self, key: &str, on: bool) {
        self.values.insert(key.to_string(), Value::Bool(on));
        let _ = self.save();
    }

    /// A remembered number (a pane's width), or `None` while the person has never set one.
    pub fn number(&self, key: &str) -> Option<f64> {
        self.values.get(key).and_then(Value::as_f64).filter(|n| n.is_finite())
    }

    /// Remember a number, or forget it with `None`. Written like a flag.
    pub fn set_number(&mut self, key: &str, value: Option<f64>) {
        match value.and_then(serde_json::Number::from_f64) {
            Some(n) => self.values.insert(key.to_string(), Value::Number(n)),
            None => self.values.remove(key),
        };
        let _ = self.save();
    }

    // Per-tab capture (main.rs owns State and the wiring): before a chat's session is replaced —
    // at the top of `open_row`, in `open_work_chat`'s own path and in `show_start` — the outgoing
    // tab captures its composer draft (`set_tab_draft`), its open cards and calls
    // (`set_tab_folds`) and, when it stands away from the tail (`scrolled_up`), its reading
    // offset (`set_tab_scroll`); an at-the-tail tab saves nothing, so `stick_bottom` keeps
    // following the run. After `apply_session` brings the chosen chat in, the tab restores all
    // three: the draft verbatim, the folds as its own open set, and the offset through
    // `Tx::scroll_to_y` once the transcript has laid out, which clamps to the content's ends — a
    // session that shrank lands at its new end, never past it. All three key on the stable chat
    // id, so a listing that reorders never moves a tab's place; request cards' typed answers and
    // the composer's secrets never ride prefs (they stay in the in-memory fields).

    /// A tab's half-written prompt (`draft.<id>`, the web's own key), or `None` while it has none.
    pub fn tab_draft(&self, id: &str) -> Option<String> {
        if id.is_empty() { return None; }
        self.values.get(&format!("draft.{id}")).and_then(Value::as_str).filter(|text| !text.trim().is_empty()).map(str::to_string)
    }

    /// Whether the stored draft already is `text` (a whitespace-only draft stores nothing), so
    /// the per-change save the web does on every keystroke writes only while the words moved.
    pub fn tab_draft_is(&self, id: &str, text: &str) -> bool {
        if id.is_empty() { return true; }
        match self.values.get(&format!("draft.{id}")).and_then(Value::as_str) {
            Some(stored) => stored == kept(text),
            None => text.trim().is_empty(),
        }
    }

    /// Remember a tab's draft whole, or forget it with `None` (a cleared composer must not
    /// resurrect old words). Over-long text is cut on save, never refused.
    pub fn set_tab_draft(&mut self, id: &str, text: Option<&str>) {
        if id.is_empty() { return; }
        self.type_tab_draft(id, text);
        let _ = self.save();
    }

    /// Typing's own save: in memory at once, on disk by the next `settle` or `flush`.
    pub fn type_tab_draft(&mut self, id: &str, text: Option<&str>) {
        let key = format!("draft.{id}");
        match text.filter(|text| !text.trim().is_empty()) {
            Some(text) => { self.values.insert(key, Value::String(kept(text).to_string())); }
            None => { self.values.remove(&key); }
        }
        self.save_soon();
    }

    /// Which tabs are open and which one is shown. With its drafts, folds and scroll, a tab switch changes a dozen values:
    /// they reach the disk together, by the next `settle` or `flush`.
    pub fn keep_tabs(&mut self, tabs: Value, shown: Option<&str>) {
        self.values.insert("tabs".to_string(), tabs);
        match shown.filter(|id| !id.is_empty()) {
            Some(id) => { self.values.insert("activeTab".to_string(), Value::String(id.to_string())); }
            None => { self.values.remove("activeTab"); }
        }
        self.save_soon();
    }

    fn save_soon(&mut self) { self.unsaved.get_or_insert_with(Instant::now); }

    /// Write typed words that have waited long enough, or say how much longer they may wait.
    pub fn settle(&mut self) -> Option<Duration> {
        let left = DRAFT_WAIT.saturating_sub(self.unsaved?.elapsed());
        if !left.is_zero() { return Some(left); }
        self.flush();
        // A write that failed (a full disk) waits its turn again.
        self.unsaved.map(|_| DRAFT_WAIT)
    }

    /// Write typed words now (the window is going).
    pub fn flush(&mut self) {
        if self.unsaved.is_some() { let _ = self.save(); }
    }

    /// A tab's open cards, calls and thoughts (`folds.<id>`), keyed by its stable session id.
    pub fn tab_folds(&self, id: &str) -> Vec<String> {
        if id.is_empty() { return Vec::new(); }
        self.values.get(&format!("folds.{id}")).and_then(Value::as_array).map(|rows| rows.iter().filter_map(|row| row.as_str().filter(|key| !key.is_empty() && key.chars().count() <= 64).map(str::to_string)).take(MAX_FOLDS).collect()).unwrap_or_default()
    }

    /// Remember a tab's open set whole (the caller owns which folds are up).
    pub fn set_tab_folds(&mut self, id: &str, folds: &[String]) {
        if id.is_empty() { return; }
        let rows: Vec<String> = folds.iter().filter(|key| !key.is_empty() && key.chars().count() <= 64).take(MAX_FOLDS).cloned().collect();
        self.values.insert(format!("folds.{id}"), Value::Array(rows.into_iter().map(Value::String).collect()));
        self.save_soon();
    }

    /// How far a tab had scrolled from its top (`scroll.<id>`), or `None` while it followed the tail.
    pub fn tab_scroll(&self, id: &str) -> Option<f64> {
        if id.is_empty() { return None; }
        self.values.get(&format!("scroll.{id}")).and_then(Value::as_f64).filter(|y| y.is_finite() && *y >= 0.0)
    }

    /// Remember a tab's reading offset, or forget it with `None`.
    pub fn set_tab_scroll(&mut self, id: &str, y: Option<f64>) {
        if id.is_empty() { return; }
        match y.filter(|y| y.is_finite() && *y >= 0.0).and_then(serde_json::Number::from_f64) {
            Some(n) => self.values.insert(format!("scroll.{id}"), Value::Number(n)),
            None => self.values.remove(&format!("scroll.{id}")),
        };
        self.save_soon();
    }


    /// The tab the window last showed, by its stable row id.
    #[cfg(test)]
    pub fn saved_tab(&self) -> Option<String> {
        self.value("activeTab").as_str().filter(|id| !id.is_empty()).map(str::to_string)
    }

    /// The prompt stash as the window left it (`stash`), read leniently like the web's loader.
    pub fn stashed(&self) -> Vec<awui_view::stash::StashEntry> {
        awui_view::stash::load_stash(self.value("stash"))
    }

    /// Remember the stash whole; `awui_view::stash` owns the twenty-entry cap and image budget.
    pub fn set_stashed(&mut self, entries: &[awui_view::stash::StashEntry]) {
        let Ok(value) = serde_json::to_value(entries) else { return };
        self.values.insert("stash".to_string(), value);
        let _ = self.save();
    }

    /// A device-local string list (recent model keys per harness), bounded like the web's eight recents.
    pub fn strings(&self, key: &str) -> Vec<String> {
        self.values.get(key).and_then(Value::as_array).map(|rows| rows.iter().filter_map(|row| row.as_str().map(str::to_string)).take(8).collect()).unwrap_or_default()
    }

    /// Remember a string list whole (the caller owns the ordering and cap of what it saves).
    pub fn set_strings(&mut self, key: &str, values: Vec<String>) {
        self.values.insert(key.to_string(), Value::Array(values.into_iter().map(Value::String).collect()));
        let _ = self.save();
    }

    /// This device's recent project paths: newest first, bounded like the web's eight saved places.
    pub fn recent_workspaces(&self) -> Vec<String> {
        self.values.get("recentWorkspaces").and_then(Value::as_array).map(|rows| rows.iter().filter_map(|row| row.as_str().filter(|path| !path.is_empty()).map(str::to_string)).take(8).collect()).unwrap_or_default()
    }
    /// Opening a project moves it to the front rather than adding a second entry.
    pub fn remember_workspace(&mut self, path: &str) {
        if path.is_empty() { return; }
        let mut recent = self.recent_workspaces();
        recent.retain(|other| other != path);
        recent.insert(0, path.to_string());
        recent.truncate(8);
        self.values.insert("recentWorkspaces".to_string(), Value::Array(recent.into_iter().map(Value::String).collect()));
        let _ = self.save();
    }

    /// A JSON choice such as the sidebar view or its filter list. Values come from `awui-view`'s lenient readers.
    pub fn value(&self, key: &str) -> &Value {
        self.values.get(key).unwrap_or(&Value::Null)
    }

    pub fn set_value(&mut self, key: &str, value: Value) {
        self.values.insert(key.to_string(), value);
        let _ = self.save();
    }

    pub fn remove(&mut self, key: &str) {
        self.values.remove(key);
        let _ = self.save();
    }

    /// The folder this file is in; `None` for a store kept in memory.
    pub(crate) fn dir(&self) -> Option<PathBuf> { self.path.as_ref()?.parent().map(PathBuf::from) }

    pub(crate) fn entries(&self) -> &BTreeMap<String, Value> { &self.values }

    /// Change one value, on disk by the next `settle` or `flush`.
    pub(crate) fn put(&mut self, key: &str, value: Option<Value>) {
        match value {
            Some(value) => { self.values.insert(key.to_string(), value); }
            None => { self.values.remove(key); }
        }
        self.save_soon();
    }

    /// Write this whole set in place of what the file held.
    pub(crate) fn replace(&mut self, values: BTreeMap<String, Value>) -> std::io::Result<()> {
        self.values = values;
        self.save()
    }

    fn save(&mut self) -> std::io::Result<()> {
        let saved = self.write();
        self.unsaved = saved.is_err().then(Instant::now);
        saved
    }

    fn write(&self) -> std::io::Result<()> {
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

/// Whether these arguments ask for a run nobody keeps: the demo, or one of Rune's headless captures (also against a live server).
fn throwaway(args: impl IntoIterator<Item = String>) -> bool {
    args.into_iter().any(|a| matches!(a.as_str(), "--demo" | "--scene" | "--snap" | "--shot" | "--tree" | "--script" | "--bench"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_words_reach_the_disk_once_after_a_wait_or_when_the_window_goes() {
        let dir = std::env::temp_dir().join(format!("awui-rune-typed-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("prefs.json");
        let mut prefs = Prefs::at(path.clone());
        prefs.type_tab_draft("c1", Some("hel"));
        prefs.type_tab_draft("c1", Some("hello"));
        assert!(prefs.tab_draft_is("c1", "hello") && !path.exists(), "in memory, not on disk yet");
        assert!(prefs.settle().is_some_and(|left| left <= DRAFT_WAIT) && !path.exists());
        prefs.unsaved = Instant::now().checked_sub(DRAFT_WAIT);
        assert_eq!(prefs.settle(), None);
        assert_eq!(Prefs::at(path.clone()).tab_draft("c1").as_deref(), Some("hello"));
        prefs.type_tab_draft("c1", Some("hello there"));
        prefs.flush();
        assert_eq!(Prefs::at(path.clone()).tab_draft("c1").as_deref(), Some("hello there"));
        assert_eq!(prefs.settle(), None, "nothing left to write");
        // A folder that cannot be written keeps the words waiting; once it can, they are saved.
        std::fs::remove_dir_all(&dir).unwrap();
        std::fs::write(&dir, "in the way").unwrap();
        prefs.type_tab_draft("c1", Some("kept"));
        prefs.unsaved = Instant::now().checked_sub(DRAFT_WAIT);
        assert_eq!(prefs.settle(), Some(DRAFT_WAIT), "tried, failed, and waits to try again");
        std::fs::remove_file(&dir).unwrap();
        prefs.unsaved = Instant::now().checked_sub(DRAFT_WAIT);
        assert_eq!(prefs.settle(), None);
        assert_eq!(Prefs::at(path.clone()).tab_draft("c1").as_deref(), Some("kept"));
        let long = "x".repeat(MAX_DRAFT + 10);
        prefs.type_tab_draft("c1", Some(&long));
        assert!(prefs.tab_draft_is("c1", &long), "an over-long draft is not written again on every look");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn scenes_stills_and_the_demo_never_keep_their_choices() {
        let run = |line: &str| throwaway(line.split_whitespace().map(str::to_string));
        for line in ["--demo", "--scene compare --snap x.png", "--live http://127.0.0.1:4783 --shot x.png", "--scene browse --tree t.json", "--script s.json", "--bench 5"] {
            assert!(run(line), "{line}");
        }
        for line in ["", "--light", "--live http://127.0.0.1:4783"] {
            assert!(!run(line), "{line}");
        }
    }

    #[test]
    fn a_tab_draft_comes_back_after_a_reload_and_a_cleared_one_does_not() {
        let dir = std::env::temp_dir().join(format!("awui-rune-prefs-tab-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut prefs = Prefs::at(dir.join("prefs.json"));
        prefs.set_tab_draft("chat-1", Some("  Rewrite the rail  "));
        prefs.set_tab_folds("chat-1", &["proc-p1".to_string(), "call-a".to_string()]);
        prefs.set_tab_scroll("chat-1", Some(240.0));
        prefs.flush();
        let again = Prefs::at(dir.join("prefs.json"));
        assert_eq!(again.tab_draft("chat-1").as_deref(), Some("  Rewrite the rail  "));
        assert_eq!(again.tab_folds("chat-1"), vec!["proc-p1".to_string(), "call-a".to_string()]);
        assert_eq!(again.tab_scroll("chat-1"), Some(240.0));
        prefs.set_tab_draft("chat-1", None);
        prefs.set_tab_scroll("chat-1", Some(f64::NAN));
        prefs.flush();
        let cleared = Prefs::at(dir.join("prefs.json"));
        assert_eq!(cleared.tab_draft("chat-1"), None);
        assert_eq!(cleared.tab_scroll("chat-1"), None, "a non-finite offset is dropped");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn bounds_hold_and_an_older_prefs_file_keeps_its_choices() {
        let dir = std::env::temp_dir().join(format!("awui-rune-prefs-old-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("prefs.json");
        std::fs::write(&path, br#"{"coldResumeOff":true,"recentWorkspaces":["~/awui"]}"#).unwrap();
        let mut prefs = Prefs::at(path.clone());
        assert!(prefs.flag("coldResumeOff"), "an older file's own choices survive");
        assert_eq!(prefs.tab_draft("chat-1"), None, "an older file reads as empty per-tab state");
        let long = "x".repeat(MAX_DRAFT + 5_000);
        prefs.set_tab_draft("chat-1", Some(&long));
        assert_eq!(Prefs::at(path.clone()).tab_draft("chat-1").map(|t| t.chars().count()), Some(MAX_DRAFT), "an over-long draft is cut on save");
        let folds: Vec<String> = (0..MAX_FOLDS + 10).map(|i| format!("k{i}")).collect();
        prefs.set_tab_folds("chat-1", &folds);
        prefs.flush();
        assert_eq!(Prefs::at(path).tab_folds("chat-1").len(), MAX_FOLDS);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn tab_draft_is_matches_what_a_save_would_store() {
        let mut prefs = Prefs::memory();
        assert!(prefs.tab_draft_is("c1", ""), "nothing stored reads as an empty draft");
        assert!(prefs.tab_draft_is("c1", "  "), "whitespace stores nothing either");
        assert!(!prefs.tab_draft_is("c1", "words"));
        prefs.set_tab_draft("c1", Some("words"));
        assert!(prefs.tab_draft_is("c1", "words"));
        assert!(!prefs.tab_draft_is("c1", ""));
        assert!(!prefs.tab_draft_is("c1", "words "));
    }

    #[test]
    fn the_stash_round_trips_through_the_devices_own_file() {
        let dir = std::env::temp_dir().join(format!("awui-rune-prefs-stash-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut prefs = Prefs::at(dir.join("prefs.json"));
        let entry = awui_view::stash::StashEntry { id: "s1".to_string(), text: "half-written".to_string(), images: Vec::new(), dropped: 0, from: "live".to_string(), at: 1_700_000_000_000 };
        prefs.set_stashed(&[entry.clone()]);
        assert_eq!(Prefs::at(dir.join("prefs.json")).stashed(), vec![entry]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_flag_survives_a_reload_and_a_missing_file_is_empty() {
        let dir = std::env::temp_dir().join(format!("awui-rune-prefs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut prefs = Prefs { path: Some(dir.join("prefs.json")), values: BTreeMap::new(), unsaved: None };
        assert!(!prefs.flag("coldResumeOff"));
        prefs.set_flag("coldResumeOff", true);
        let again = Prefs::at(dir.join("prefs.json"));
        assert!(again.flag("coldResumeOff"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
