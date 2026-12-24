// Where each session sits: pinned, archived, settled, snoozed, seen, and where it
// began. Kept here, for every device, in the state folder; a harness's own session
// file is never touched (`src/server/session-marks.ts`).
//
// A session is in one place at a time: setting one of the four places clears the
// other three. `unread` and `parked` sit beside a place rather than replacing it.
// `inbox` is the server's own mark — a person ran a turn in the session through this
// server, so the unified sidebar lists it — and a client can never set it, which is
// why the mark routes drop it instead of trusting the body.
//
// The file is a map from session id to mark, and a mark with nothing set is removed
// rather than stored: an empty row would grow the file for every session ever seen.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// Marks are bounded: a state folder that grew without limit would slow every read.
const MAX_MARKS: usize = 20_000;

/// One session's marks. Every field is optional and absent means "not marked", so
/// the stored file carries only what a person or the server actually set.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionMark {
    #[serde(default, skip_serializing_if = "is_false")]
    pub pinned: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub archived: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub settled: bool,
    #[serde(rename = "snoozedUntil", default, skip_serializing_if = "Option::is_none")]
    pub snoozed_until: Option<i64>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub unread: bool,
    /// The server hibernated this chat's harness child. Server-set only.
    #[serde(default, skip_serializing_if = "is_false")]
    pub parked: bool,
    /// How the session began. Server-set only: the marks route never takes it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<String>,
    /// The bot profile this session belongs to. Server-set only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bot: Option<String>,
    /// A person ran a turn in it here. Server-set only.
    #[serde(default, skip_serializing_if = "is_false")]
    pub inbox: bool,
}

fn is_false(value: &bool) -> bool {
    !*value
}

/// The four places a session can sit in. Setting one clears the others.
const PLACES: [&str; 4] = ["pinned", "archived", "settled", "snoozedUntil"];

impl SessionMark {
    fn is_empty(&self) -> bool {
        !self.pinned
            && !self.archived
            && !self.settled
            && self.snoozed_until.is_none()
            && !self.unread
            && !self.parked
            && self.origin.is_none()
            && self.bot.is_none()
            && !self.inbox
    }

    fn drop_places_except(&mut self, keep: &str) {
        for place in PLACES {
            if place == keep {
                continue;
            }
            match place {
                "pinned" => self.pinned = false,
                "archived" => self.archived = false,
                "settled" => self.settled = false,
                _ => self.snoozed_until = None,
            }
        }
    }

    /// The JSON a client reads: camelCase like the wire, absent when unset.
    fn to_json(&self) -> Value {
        let mut out = serde_json::Map::new();
        if self.pinned {
            out.insert("pinned".into(), json!(true));
        }
        if self.archived {
            out.insert("archived".into(), json!(true));
        }
        if self.settled {
            out.insert("settled".into(), json!(true));
        }
        if let Some(until) = self.snoozed_until {
            out.insert("snoozedUntil".into(), json!(until));
        }
        if self.unread {
            out.insert("unread".into(), json!(true));
        }
        if self.parked {
            out.insert("parked".into(), json!(true));
        }
        if let Some(origin) = &self.origin {
            out.insert("origin".into(), json!(origin));
        }
        if let Some(bot) = &self.bot {
            out.insert("bot".into(), json!(bot));
        }
        if self.inbox {
            out.insert("inbox".into(), json!(true));
        }
        Value::Object(out)
    }

    /// Read a mark from a stored or requested object, keeping only what is well formed.
    fn from_json(raw: &Value) -> Self {
        let flag = |name: &str| raw.get(name).and_then(Value::as_bool) == Some(true);
        SessionMark {
            pinned: flag("pinned"),
            archived: flag("archived"),
            settled: flag("settled"),
            snoozed_until: raw
                .get("snoozedUntil")
                .and_then(Value::as_i64)
                .filter(|at| *at > 0),
            unread: flag("unread"),
            parked: flag("parked"),
            origin: raw
                .get("origin")
                .and_then(Value::as_str)
                .filter(|origin| matches!(*origin, "routine" | "agent"))
                .map(str::to_string),
            bot: raw
                .get("bot")
                .and_then(Value::as_str)
                .filter(|bot| !bot.is_empty())
                .map(str::to_string),
            inbox: flag("inbox"),
        }
    }
}

/// One requested change: the places, seen, parked, or a whole replacement.
#[derive(Debug, Clone, Default)]
pub struct MarkChange {
    pub pinned: Option<bool>,
    pub archived: Option<bool>,
    pub settled: Option<bool>,
    /// `Some(None)` clears the snooze; `Some(Some(at))` sets it.
    pub snoozed_until: Option<Option<i64>>,
    pub unread: Option<bool>,
    pub parked: Option<bool>,
    /// Set exactly these marks and clear the rest of the places.
    pub replace: bool,
}

impl MarkChange {
    /// The change a request body asks for, ignoring every server-owned mark.
    pub fn from_json(raw: &Value) -> Self {
        let boolean = |name: &str| raw.get(name).and_then(Value::as_bool);
        let snooze = match raw.get("snoozedUntil") {
            None => None,
            Some(Value::Null) => Some(None),
            Some(value) => value.as_i64().map(|at| Some(at)),
        };
        MarkChange {
            pinned: boolean("pinned"),
            archived: boolean("archived"),
            settled: boolean("settled"),
            snoozed_until: snooze,
            unread: boolean("unread"),
            parked: boolean("parked"),
            replace: boolean("replace") == Some(true),
        }
    }

    /// Whether a body tried to set one of the marks only the server owns. The route
    /// refuses the request rather than silently dropping it.
    pub fn server_owned_attempt(raw: &Value) -> Option<&'static str> {
        ["inbox", "origin", "bot"]
            .into_iter()
            .find(|name| raw.get(*name).is_some())
    }
}

/// Every session's mark, and the file they live in.
pub struct SessionMarks {
    marks: Mutex<BTreeMap<String, SessionMark>>,
    file: Option<PathBuf>,
    /// Told after any mark changes, so the session-list cache drops its copy (the
    /// reference's `onChange`).
    on_change: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
}

impl std::fmt::Debug for SessionMarks { fn fmt(&self,f:&mut std::fmt::Formatter<'_>)->std::fmt::Result { f.debug_struct("SessionMarks").field("file",&self.file).finish() } }

impl SessionMarks {
    /// A store with no file, for tests.
    pub fn in_memory() -> Self {
        Self {
            marks: Mutex::new(BTreeMap::new()),
            file: None,
            on_change: Mutex::new(None),
        }
    }

    /// Told after any mark changes.
    pub fn set_on_change(&self, hook: Arc<dyn Fn() + Send + Sync>) {
        if let Ok(mut current) = self.on_change.lock() { *current = Some(hook); }
    }

    fn changed(&self) {
        let hook = self.on_change.lock().ok().and_then(|hook| hook.clone());
        if let Some(hook) = hook { hook(); }
    }

    /// Open the store in a state folder, keeping every mark that says something.
    pub fn open(state_dir: &std::path::Path) -> Self {
        let file = state_dir.join("session-marks.json");
        let mut marks = BTreeMap::new();
        if let Ok(text) = std::fs::read_to_string(&file)
            && let Ok(Value::Object(rows)) = serde_json::from_str::<Value>(&text)
        {
            for (id, raw) in rows {
                let mark = SessionMark::from_json(&raw);
                if !mark.is_empty() {
                    marks.insert(id, mark);
                }
            }
        }
        Self {
            marks: Mutex::new(marks),
            file: Some(file),
            on_change: Mutex::new(None),
        }
    }

    pub fn get(&self, session_id: &str) -> Option<SessionMark> {
        self.marks.lock().ok()?.get(session_id).cloned()
    }

    /// What a change makes of one session's current mark: `replace` wins, else a new
    /// place clears the other three and `unread`/`parked` stay beside it.
    fn merged(&self, session_id: &str, change: &MarkChange) -> SessionMark {
        let current = self.get(session_id).unwrap_or_default();
        if change.replace {
            // An undo replaces the places, not where the session came from or the inbox.
            let mut next = SessionMark {
                origin: current.origin.clone(),
                bot: current.bot.clone(),
                inbox: current.inbox,
                ..SessionMark::default()
            };
            next.pinned = change.pinned == Some(true);
            next.archived = change.archived == Some(true);
            next.settled = change.settled == Some(true);
            next.snoozed_until = change.snoozed_until.flatten();
            return next;
        }
        let mut next = current;
        if change.pinned == Some(true) {
            next.drop_places_except("pinned");
            next.pinned = true;
        } else if change.pinned == Some(false) {
            next.pinned = false;
        }
        if change.archived == Some(true) {
            next.drop_places_except("archived");
            next.archived = true;
        } else if change.archived == Some(false) {
            next.archived = false;
        }
        if change.settled == Some(true) {
            next.drop_places_except("settled");
            next.settled = true;
        } else if change.settled == Some(false) {
            next.settled = false;
        }
        match change.snoozed_until {
            Some(Some(at)) => {
                next.drop_places_except("snoozedUntil");
                next.snoozed_until = Some(at);
            }
            Some(None) => next.snoozed_until = None,
            None => {}
        }
        // Unread sits beside a place instead of replacing it.
        if let Some(unread) = change.unread {
            next.unread = unread;
        }
        // Parked too: the scheduler's mark, beside wherever the session sits.
        if let Some(parked) = change.parked {
            next.parked = parked;
        }
        next
    }

    /// Apply one change and save. Returns the mark as a client reads it.
    pub fn set(&self, session_id: &str, change: &MarkChange) -> Value {
        self.store(session_id, self.merged(session_id, change))
    }

    /// One change applied to a whole selection, with one write: a loop of `set`
    /// would rewrite the file per row and race its own snapshots.
    pub fn set_many(&self, session_ids: &[String], change: &MarkChange) -> Value {
        let mut out = serde_json::Map::new();
        for id in session_ids {
            let next = self.merged(id, change);
            out.insert(id.clone(), next.to_json());
            self.remember(id, next);
        }
        self.save();
        self.changed();
        Value::Object(out)
    }

    /// Remember how a session began, once: a later call keeps the first.
    pub fn set_origin(&self, session_id: &str, origin: &str) {
        let mut next = self.get(session_id).unwrap_or_default();
        next.origin = Some(origin.to_string());
        self.store(session_id, next);
    }

    /// A first-marked bot owns the session; later calls cannot retag ownership.
    pub fn set_bot(&self,session_id:&str,bot_id:&str){
        let mut next=self.get(session_id).unwrap_or_default();
        if next.bot.is_some() {return;}
        next.bot=Some(bot_id.to_string());
        self.store(session_id,next);
    }

    /// A person ran a turn in this session here: it joins the inbox and stays.
    pub fn note_worked(&self, session_id: &str) {
        let current = self.get(session_id).unwrap_or_default();
        if current.inbox {
            return;
        }
        let next = SessionMark {
            inbox: true,
            ..current
        };
        self.store(session_id, next);
    }

    /// A session failed or asked for something: it is awake whether it was settled or
    /// snoozed, because both mean "not now" rather than "not even if I am needed".
    pub fn wake(&self, session_id: &str) {
        self.drop_keys(session_id, &["settled", "snoozedUntil"]);
    }

    /// A run started in the session: a settled one is back in the list, but a snoozed
    /// one stays quiet, so a snooze that keeps working does not return on its own.
    pub fn unsettle(&self, session_id: &str) {
        self.drop_keys(session_id, &["settled"]);
    }

    fn drop_keys(&self, session_id: &str, keys: &[&str]) {
        let Some(mark) = self.get(session_id) else { return };
        let mut next = mark;
        for key in keys {
            match *key {
                "settled" => next.settled = false,
                "snoozedUntil" => next.snoozed_until = None,
                "pinned" => next.pinned = false,
                "archived" => next.archived = false,
                "unread" => next.unread = false,
                "parked" => next.parked = false,
                _ => {}
            }
        }
        self.store(session_id, next);
    }

    /// The sessions tagged with this bot, or with any bot when given no id.
    pub fn tagged(&self, bot_id: Option<&str>) -> Vec<String> {
        let Ok(marks) = self.marks.lock() else {
            return Vec::new();
        };
        marks
            .iter()
            .filter(|(_, mark)| {
                mark.bot
                    .as_deref()
                    .is_some_and(|bot| bot_id.is_none_or(|wanted| wanted == bot))
            })
            .map(|(id, _)| id.clone())
            .collect()
    }

    /// The mark an id carries, as a client reads it, or `None` when it sits nowhere.
    pub fn json_of(&self, session_id: &str) -> Option<Value> {
        let mark = self.get(session_id)?;
        if mark.is_empty() { None } else { Some(mark.to_json()) }
    }

    fn remember(&self, session_id: &str, mark: SessionMark) {
        let Ok(mut marks) = self.marks.lock() else {
            return;
        };
        if mark.is_empty() {
            marks.remove(session_id);
            return;
        }
        // A store that grew past the cap loses its oldest id: bounded, and a session
        // whose mark is gone is merely unmarked.
        if marks.len() >= MAX_MARKS && !marks.contains_key(session_id) {
            if let Some(first) = marks.keys().next().cloned() {
                marks.remove(&first);
            }
        }
        marks.insert(session_id.to_string(), mark);
    }

    fn store(&self, session_id: &str, mark: SessionMark) -> Value {
        self.remember(session_id, mark.clone());
        self.save();
        self.changed();
        mark.to_json()
    }

    /// Write the whole map, atomically and in order.
    ///
    /// This is synchronous on purpose. A mark change is rare and the map is bounded,
    /// and a spawned write would race the previous one: two tasks would share one temp
    /// name and the file could be left holding an older map than the store does. The
    /// on-disk guarantees match `state-file.ts`: a private temp file, then a rename.
    fn save(&self) {
        let Some(file) = &self.file else { return };
        let Ok(marks) = self.marks.lock() else { return };
        let rows: serde_json::Map<String, Value> = marks
            .iter()
            .map(|(id, mark)| (id.clone(), mark.to_json()))
            .collect();
        let Ok(text) = serde_json::to_string(&Value::Object(rows)) else {
            return;
        };
        let Some(parent) = file.parent() else { return };
        let _ = std::fs::create_dir_all(parent);
        let tmp = file.with_extension(format!("{}.tmp", rand::random::<u64>()));
        #[cfg(unix)]
        let written = {
            use std::io::Write;
            use std::os::unix::fs::OpenOptionsExt;
            std::fs::OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(true)
                .mode(0o600)
                .open(&tmp)
                .and_then(|mut created| created.write_all(text.as_bytes()))
        };
        #[cfg(not(unix))]
        let written = std::fs::write(&tmp, text.as_bytes());
        if written.is_ok() {
            let _ = std::fs::rename(&tmp, file);
        } else {
            let _ = std::fs::remove_file(&tmp);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn change(pairs: &[(&str, Value)]) -> MarkChange {
        let mut body = serde_json::Map::new();
        for (key, value) in pairs {
            body.insert((*key).to_string(), value.clone());
        }
        MarkChange::from_json(&Value::Object(body))
    }

    #[test]
    fn one_place_clears_the_others() {
        let marks = SessionMarks::in_memory();
        marks.set("s", &change(&[("pinned", json!(true))]));
        let after = marks.set("s", &change(&[("settled", json!(true))]));
        assert_eq!(after["settled"], json!(true));
        assert!(after.get("pinned").is_none(), "settling leaves the pin: {after:?}");
    }

    #[test]
    fn unread_and_parked_sit_beside_a_place() {
        let marks = SessionMarks::in_memory();
        let after = marks.set(
            "s",
            &change(&[("pinned", json!(true)), ("unread", json!(true)), ("parked", json!(true))]),
        );
        assert_eq!(after["pinned"], json!(true));
        assert_eq!(after["unread"], json!(true));
        assert_eq!(after["parked"], json!(true));
        // Setting another place keeps them: they are not places.
        let moved = marks.set("s", &change(&[("archived", json!(true))]));
        assert_eq!(moved["archived"], json!(true));
        assert_eq!(moved["unread"], json!(true), "{moved:?}");
    }

    #[test]
    fn a_replacement_keeps_the_server_owned_marks() {
        let marks = SessionMarks::in_memory();
        marks.set("s", &change(&[("pinned", json!(true)), ("settled", json!(true))]));
        marks.note_worked("s");
        // An undo replaces the places, not the inbox.
        let after = marks.set("s", &change(&[("replace", json!(true)), ("archived", json!(true))]));
        assert_eq!(after["archived"], json!(true));
        assert!(after.get("pinned").is_none(), "replace clears the old place: {after:?}");
        assert_eq!(after["inbox"], json!(true), "the inbox survives an undo: {after:?}");
    }

    #[test]
    fn the_inbox_mark_is_set_once_and_stays() {
        let marks = SessionMarks::in_memory();
        assert!(marks.json_of("s").is_none());
        marks.note_worked("s");
        assert_eq!(marks.json_of("s").unwrap()["inbox"], json!(true));
        // Settling takes it out of view without erasing where it belongs.
        marks.set("s", &change(&[("settled", json!(true))]));
        assert_eq!(marks.json_of("s").unwrap()["inbox"], json!(true));
    }

    #[test]
    fn a_failure_wakes_what_a_snooze_and_a_settle_hid() {
        let marks = SessionMarks::in_memory();
        marks.set("s", &change(&[("settled", json!(true))]));
        marks.set("s", &change(&[("snoozedUntil", json!(4_000_000_000i64))]));
        marks.wake("s");
        let after = marks.json_of("s").unwrap_or_default();
        assert!(after.get("settled").is_none(), "{after:?}");
        assert!(after.get("snoozedUntil").is_none(), "{after:?}");
    }

    #[test]
    fn a_run_unsettles_but_a_snooze_holds() {
        let marks = SessionMarks::in_memory();
        marks.set("s", &change(&[("snoozedUntil", json!(4_000_000_000i64))]));
        marks.unsettle("s");
        assert!(
            marks.json_of("s").unwrap().get("snoozedUntil").is_some(),
            "a snooze that keeps working stays quiet"
        );
    }

    #[test]
    fn a_client_cannot_set_the_servers_own_marks() {
        for name in ["inbox", "origin", "bot"] {
            let body = json!({ "sessionId": "s", name: true });
            assert_eq!(MarkChange::server_owned_attempt(&body), Some(name));
        }
        assert_eq!(
            MarkChange::server_owned_attempt(&json!({ "pinned": true })),
            None
        );
    }

    #[test]
    fn a_bulk_change_is_one_answer_per_row() {
        let marks = SessionMarks::in_memory();
        let ids = vec!["a".to_string(), "b".to_string()];
        let out = marks.set_many(&ids, &change(&[("archived", json!(true))]));
        assert_eq!(out["a"]["archived"], json!(true));
        assert_eq!(out["b"]["archived"], json!(true));
        // Clearing every mark removes the row instead of storing an empty one.
        marks.set_many(&ids, &change(&[("archived", json!(false))]));
        assert!(marks.json_of("a").is_none());
        assert!(marks.get("a").is_none());
    }

    #[test]
    fn a_saved_mark_survives_a_reopen_and_an_empty_row_does_not() {
        let directory = std::env::temp_dir().join(format!(
            "awui-marks-{}-{}",
            std::process::id(),
            rand::random::<u64>()
        ));
        std::fs::create_dir_all(&directory).unwrap();
        let opened = SessionMarks::open(&directory);
        opened.set("kept", &change(&[("pinned", json!(true))]));
        opened.set("cleared", &change(&[("pinned", json!(true))]));
        opened.set("cleared", &change(&[("pinned", json!(false))]));
        // The write is synchronous, so the file already says what the store said.
        let file = directory.join("session-marks.json");
        let text = std::fs::read_to_string(&file).expect("the marks file was written");
        assert!(text.contains("kept") && !text.contains("cleared"), "{text}");
        let reopened = SessionMarks::open(&directory);
        assert_eq!(reopened.json_of("kept").unwrap()["pinned"], json!(true));
        assert!(
            reopened.get("cleared").is_none(),
            "a mark with nothing set is not stored"
        );
        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn a_bot_tag_finds_its_sessions() {
        let marks = SessionMarks::in_memory();
        marks.remember(
            "s1",
            SessionMark {
                bot: Some("b1".into()),
                ..SessionMark::default()
            },
        );
        marks.remember(
            "s2",
            SessionMark {
                bot: Some("b2".into()),
                ..SessionMark::default()
            },
        );
        assert_eq!(marks.tagged(Some("b1")), vec!["s1".to_string()]);
        assert_eq!(marks.tagged(None).len(), 2);
    }
}
