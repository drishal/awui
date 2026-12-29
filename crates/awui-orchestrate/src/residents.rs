//! Persistent purpose-to-native-session identities and bounded, redacted continuity notes.
//! The ordinary chat and the harness's own transcript remain authoritative: resuming a resident
//! means reopening that native session, never copying its messages here or starting two writers.
//! Files are written whole through a private temp-and-rename; a failed save rolls back memory.

use std::{collections::BTreeMap, fs, path::{Path, PathBuf}};
use regex::Regex;
use serde::{de::DeserializeOwned, Deserialize, Serialize};

use crate::{ChatId, SessionId};

pub const MAX_RESIDENTS: usize = 24;
pub const MAX_RESIDENT_NOTES: usize = 24;
pub const MAX_RESIDENT_NOTE_CHARS: usize = 4_000;
const MAX_SAVED_KEY_CHARS: usize = 512;
const MAX_SAVED_ID_CHARS: usize = 128;
const MAX_SAVED_WORKSPACE_PATH_CHARS: usize = 4096;
const MAX_SAVED_NATIVE_ID_CHARS: usize = 1024;
const MAX_SAVED_TIMESTAMP: i64 = 9_999_999_999_999;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResidentNote {
    pub key: String,
    pub text: String,
    pub updated_at: i64,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResidentRecord {
    pub name: String,
    pub profile: Option<String>,
    pub harness_id: String,
    pub workspace_id: String,
    pub workspace_path: String,
    pub owner_chat_id: ChatId,
    pub owner_session_id: Option<SessionId>,
    /// A bound bot supplies the identity displayed in Team, not a new native session.
    #[serde(default)]
    pub bot_id: Option<String>,
    pub native_id: String,
    pub notes: Vec<ResidentNote>,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResidentCaller { pub chat_id: ChatId, pub session_id: Option<SessionId> }
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StoredResident {
    #[serde(flatten)]
    record: ResidentRecord,
    key: String,
    created_at: i64,
}

pub fn resident_name(value: &str) -> Result<String, ResidentError> {
    let name = value.trim().to_lowercase();
    let mut chars = name.chars();
    if !chars.next().is_some_and(|first| first.is_ascii_lowercase()) || name.len() > 80 || !chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '_' | '-')) {
        return Err(ResidentError::Name("A resident name uses lowercase letters, digits, underscore, or dash and starts with a letter".into()));
    }
    Ok(name)
}
pub fn resident_key(caller: &ResidentCaller, name: &str) -> String {
    format!("{}:{name}", caller.session_id.as_ref().map_or_else(|| format!("chat:{}", caller.chat_id), SessionId::to_string))
}

/// Defensive credential-shaped redaction, in the TypeScript store's replacement order.
/// This is not a detector of every secret and never licenses treating notes as a secret store.
pub fn redact_note(input: &str) -> String {
    let credential = Regex::new(r"(?i)(?:Bearer|Basic|token|api[_ -]?key|apikey|authorization|password|secret|session[_ -]?id)[\s:=]+[A-Za-z0-9_./+=:@%\-]{6,}").expect("constant regex");
    let phrase = Regex::new(r#"(?i)\b(?:password|passphrase|secret|token|api[_ -]?key)\s+is\s+["']?[^\s"']*[0-9][^\s"']*"#).expect("constant regex");
    let jwt = Regex::new(r"(?:eyJ[a-zA-Z0-9_-]{10,}\.){2}[a-zA-Z0-9_-]{8,}").expect("constant regex");
    let dotted = Regex::new(r"[a-zA-Z0-9_\-]{24,}\.[a-zA-Z0-9_\-]{8,}\.[a-zA-Z0-9_\-]{20,}").expect("constant regex");
    let named = Regex::new(r"(?:sk|rk|ghp|gho|ghs|ghu|glpat|github_pat_)[_-]?[A-Za-z0-9_-]{8,}").expect("constant regex");
    let aws = Regex::new(r"(?:AKIA|ASIA)[A-Za-z0-9]{8,}").expect("constant regex");
    let slack = Regex::new(r"xox[abpr]-[A-Za-z0-9-]{10,}").expect("constant regex");
    let mut out = redact_private_keys(input);
    out = credential.replace_all(&out, "[redacted credential]").into_owned();
    out = phrase.replace_all(&out, "[redacted credential]").into_owned();
    out = jwt.replace_all(&out, "[redacted token]").into_owned();
    out = dotted.replace_all(&out, "[redacted token]").into_owned();
    out = named.replace_all(&out, "[redacted credential]").into_owned();
    out = aws.replace_all(&out, "[redacted credential]").into_owned();
    out = slack.replace_all(&out, "[redacted credential]").into_owned();
    out
}
fn redact_private_keys(input: &str) -> String {
    // The body is removed whether its closing marker is present or the document was cut off.
    Regex::new(r"(?s)-----BEGIN [A-Z0-9 ]*PRIVATE KEY-----.*?(?:-----END [A-Z0-9 ]*PRIVATE KEY-----|$)")
        .expect("constant regex").replace_all(input, "[redacted credential]").into_owned()
}

/// Bot-memory writes exercise two shapes beyond the resident import's redaction:
/// base64 beneath a private-key header, and prose naming a passphrase with a digit.
pub fn looks_credential_shaped(input: &str) -> bool {
    if redact_note(input) != input { return true; }
    if input.contains("PRIVATE KEY-----") {
        return input.lines().any(|line|{
            let text=line.trim();
            text.len()>=8 && text.bytes().all(|byte|byte.is_ascii_alphanumeric()||matches!(byte,b'+'|b'/'|b'=')) && text.bytes().any(|byte|byte.is_ascii_digit())
        });
    }
    let pattern=Regex::new(r#"(?i)^\s*(?:sudo\s+)?(?:password|passphrase|secret|token|api[_ -]?key)\s+is\s+["']?[^\s"']*[0-9][^\s"']*["']?\s*$"#).expect("constant regex");
    pattern.is_match(input)
}

/// Whether a row repeats a live form answer or a credential-named environment value.
/// Values stay in this process; only fixed refusal text reaches the wire.
pub fn contains_live_secret(text:&str, chat_values:&[String]) -> bool {
    if looks_credential_shaped(text) { return true; }
    if chat_values.iter().any(|value|value.len()>=8 && !value.is_empty() && text.contains(value)) { return true; }
    std::env::vars().any(|(name,value)|{
        let name=name.to_ascii_lowercase();
        value.len()>=8 && ["key","token","secret","password","pat"].iter().any(|word|name.contains(word)&&!(word==&"pat"&&name.contains("path"))) && text.contains(&value)
    })
}

fn clip_chars(text: &str, limit: usize) -> String { text.chars().take(limit).collect() }

#[derive(Debug, thiserror::Error)]
pub enum ResidentError {
    #[error("{0}")] Name(String),
    #[error("{0}")] Invalid(String),
    #[error("Resident {0} already belongs here")] Duplicate(String),
    #[error("Resident is not registered")] NotRegistered,
    #[error("Could not persist residents: {0}")] Store(String),
}

#[derive(Debug, Default)]
pub struct ResidentStore {
    records: BTreeMap<String, StoredResident>,
    file: Option<PathBuf>,
}
impl ResidentStore {
    pub fn memory() -> Self { Self::default() }
    pub fn new(file: Option<PathBuf>) -> Self { Self { records: BTreeMap::new(), file } }
    pub fn ready(mut self) -> Self {
        let Some(file) = self.file.as_deref() else { return self; };
        let raw: Option<ResidentFile> = read_json(file);
        let Some(raw) = raw.filter(|raw| raw.version == 1) else { return self; };
        for stored in raw.residents.into_iter().take(MAX_RESIDENTS) {
            if !valid_record(&stored) || self.records.contains_key(&stored.key) { continue; }
            let mut stored = stored;
            for note in &mut stored.record.notes { note.text = redact_note(&note.text); }
            self.records.insert(stored.key.clone(), stored);
        }
        self
    }
    pub fn for_caller(&self, caller: &ResidentCaller, name: &str) -> Option<&ResidentRecord> { self.records.get(&resident_key(caller, name)).map(|stored| &stored.record) }
    pub fn by_name(&self, caller: &ResidentCaller, name: &str) -> Option<&ResidentRecord> { self.for_caller(caller, name) }
    pub fn for_owner(&self, caller: &ResidentCaller) -> Vec<&ResidentRecord> { self.records.values().filter(|stored| self.owned(&stored.record, caller)).map(|stored| &stored.record).collect() }
    pub fn owned(&self, record: &ResidentRecord, caller: &ResidentCaller) -> bool {
        record.owner_chat_id == caller.chat_id || (record.owner_session_id.is_some() && record.owner_session_id == caller.session_id)
    }
    pub fn owns(&self, record: &ResidentRecord, caller: &ResidentCaller) -> bool { self.owned(record, caller) }
    pub fn bound_by_name(&self, name: &str) -> Option<&ResidentRecord> {
        let normalized = resident_name(name).ok()?;
        self.records.values().map(|stored| &stored.record).find(|record| record.name == normalized && record.bot_id.is_some())
    }

    pub fn create(&mut self, mut record: ResidentRecord, now: i64) -> Result<&ResidentRecord, ResidentError> {
        record.name = resident_name(&record.name)?;
        let caller = ResidentCaller { chat_id: record.owner_chat_id.clone(), session_id: record.owner_session_id.clone() };
        let key = resident_key(&caller, &record.name);
        if self.records.contains_key(&key) { return Err(ResidentError::Duplicate(record.name)); }
        self.records.insert(key.clone(), StoredResident { record, key: key.clone(), created_at: now });
        if let Err(error) = self.save() { self.records.remove(&key); return Err(error); }
        Ok(&self.records.get(&key).expect("inserted resident").record)
    }
    fn find_key(&self, record: &ResidentRecord) -> Option<String> {
        let caller = ResidentCaller { chat_id: record.owner_chat_id.clone(), session_id: record.owner_session_id.clone() };
        let direct = resident_key(&caller, &record.name);
        if self.records.contains_key(&direct) { return Some(direct); }
        self.records.iter().find(|(_, stored)| stored.record.name == record.name && stored.record.owner_chat_id == record.owner_chat_id && (record.owner_session_id.is_none() || record.owner_session_id == stored.record.owner_session_id)).map(|(key, _)| key.clone())
    }
    fn mutate<T>(&mut self, record: &ResidentRecord, action: impl FnOnce(&mut StoredResident) -> T) -> Result<T, ResidentError> {
        let key = self.find_key(record).ok_or(ResidentError::NotRegistered)?;
        let before = self.records.get(&key).cloned().expect("found resident");
        let output = action(self.records.get_mut(&key).expect("found resident"));
        if let Err(error) = self.save() { self.records.insert(key, before); return Err(error); }
        Ok(output)
    }
    pub fn write(&mut self, record: &ResidentRecord, key: &str, text: &str, now: i64) -> Result<(), ResidentError> {
        if key.trim().is_empty() || key.len() > 80 { return Err(ResidentError::Invalid("A note key must be 1-80 characters".into())); }
        let text = clip_chars(&redact_note(text), MAX_RESIDENT_NOTE_CHARS);
        self.mutate(record, |stored| {
            stored.record.notes.retain(|note| note.key != key);
            stored.record.notes.push(ResidentNote { key: key.into(), text, updated_at: now });
            if stored.record.notes.len() > MAX_RESIDENT_NOTES { let excess = stored.record.notes.len() - MAX_RESIDENT_NOTES; stored.record.notes.drain(..excess); }
        })
    }
    pub fn forget(&mut self, record: &ResidentRecord, key: &str) -> Result<bool, ResidentError> {
        if self.find_key(record).is_none() { return Ok(false); }
        self.mutate(record, |stored| {
            let before = stored.record.notes.len();
            stored.record.notes.retain(|note| note.key != key);
            stored.record.notes.len() != before
        })
    }
    pub fn set_bot(&mut self, record: &ResidentRecord, bot_id: Option<String>) -> Result<(), ResidentError> {
        self.mutate(record, |stored| { stored.record.bot_id = bot_id; })
    }
    pub fn set_native(&mut self, record: &ResidentRecord, native: &str) -> Result<(), ResidentError> {
        self.mutate(record, |stored| { stored.record.native_id = native.to_string(); })
    }
    pub fn save_identity(&self) -> Result<(), ResidentError> { self.save() }

    fn save(&self) -> Result<(), ResidentError> {
        let residents = self.records.values().rev().take(MAX_RESIDENTS).map(|stored| {
            let mut stored = stored.clone();
            for note in &mut stored.record.notes { note.text = redact_note(&note.text); }
            stored
        }).collect::<Vec<_>>();
        write_json_checked(self.file.as_deref(), &ResidentFile { version: 1, residents })
    }
}
#[derive(Serialize, Deserialize)]
struct ResidentFile { version: u32, residents: Vec<StoredResident> }
fn valid_record(stored: &StoredResident) -> bool {
    let record = &stored.record;
    resident_name(&record.name).as_ref().is_ok_and(|name| *name == record.name)
        && (1..=MAX_SAVED_KEY_CHARS).contains(&stored.key.len())
        && record.profile.as_ref().is_none_or(|id| id.len() <= MAX_SAVED_ID_CHARS)
        && (1..=64).contains(&record.harness_id.len())
        && (1..=MAX_SAVED_ID_CHARS).contains(&record.workspace_id.len())
        && (1..=MAX_SAVED_WORKSPACE_PATH_CHARS).contains(&record.workspace_path.len())
        && record.owner_session_id.as_ref().is_none_or(|id| (1..=512).contains(&id.as_str().len()))
        && record.bot_id.as_ref().is_none_or(|id| (1..=MAX_SAVED_ID_CHARS).contains(&id.len()))
        && (1..=MAX_SAVED_NATIVE_ID_CHARS).contains(&record.native_id.len())
        && stored.created_at >= 0 && stored.created_at <= MAX_SAVED_TIMESTAMP
        && record.notes.len() <= MAX_RESIDENT_NOTES
        && record.notes.iter().all(|note| !note.key.trim().is_empty() && note.key.trim().len() <= 80 && note.text.len() <= MAX_RESIDENT_NOTE_CHARS && (0..=MAX_SAVED_TIMESTAMP).contains(&note.updated_at))
}
fn read_json<T: DeserializeOwned>(file: &Path) -> Option<T> { serde_json::from_str(&fs::read_to_string(file).ok()?).ok() }
fn write_json_checked<T: Serialize>(file: Option<&Path>, value: &T) -> Result<(), ResidentError> {
    let Some(file) = file else { return Ok(()); };
    let parent = file.parent().ok_or_else(|| ResidentError::Store("the residents file has no parent directory".into()))?;
    fs::create_dir_all(parent).map_err(|error| ResidentError::Store(error.to_string()))?;
    #[cfg(unix)] {
        use std::{io::Write, os::unix::fs::{OpenOptionsExt, PermissionsExt}};
        fs::set_permissions(parent, fs::Permissions::from_mode(0o700)).map_err(|error| ResidentError::Store(error.to_string()))?;
        let temporary = file.with_extension(format!("{}.tmp", std::process::id()));
        let text = serde_json::to_vec(value).map_err(|error| ResidentError::Store(error.to_string()))?;
        let write = (|| {
            let mut writer = fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&temporary)?;
            writer.write_all(&text)?;
            writer.flush()?;
            fs::rename(&temporary, file)
        })();
        write.map_err(|error: std::io::Error| ResidentError::Store(error.to_string()))
    }
    #[cfg(not(unix))] {
        let temporary = file.with_extension(format!("{}.tmp", std::process::id()));
        fs::write(&temporary, serde_json::to_vec(value).map_err(|error| ResidentError::Store(error.to_string()))?).map_err(|error| ResidentError::Store(error.to_string()))?;
        fs::rename(&temporary, file).map_err(|error| ResidentError::Store(error.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn caller(session: Option<&str>) -> ResidentCaller { ResidentCaller { chat_id: ChatId::parse("parent").unwrap(), session_id: session.map(|id| SessionId::parse(id).unwrap()) } }
    fn resident(name: &str, session: Option<&str>) -> ResidentRecord { ResidentRecord { name: name.into(), profile: None, harness_id: "fake".into(), workspace_id: "project".into(), workspace_path: "/work".into(), owner_chat_id: ChatId::parse("parent").unwrap(), owner_session_id: session.map(|id| SessionId::parse(id).unwrap()), bot_id: None, native_id: "native-1".into(), notes: Vec::new() } }
    #[test]
    fn names_and_keys_scope_one_purpose_to_its_native_session() {
        assert_eq!(resident_name(" Reviewer ").unwrap(), "reviewer");
        assert!(resident_name("1bad").is_err());
        assert!(resident_name("bad name").is_err());
        let caller = caller(Some("fake:parent"));
        assert_eq!(resident_key(&caller, "reviewer"), "fake:parent:reviewer");
        assert_eq!(resident_key(&self::caller(None), "reviewer"), "chat:parent:reviewer");
    }
    #[test]
    fn every_credential_shape_is_redacted_before_a_note_is_kept() {
        let source = "Core only. apiKey=abc123XYZ456 Bearer unsafeTokenSHOULDNOTLEAK password is hunter2 ghp_abcdef123456 AKIA1234567890 xoxb-1234567890ab";
        let out = redact_note(source);
        for secret in ["abc123XYZ456", "unsafeTokenSHOULDNOTLEAK", "hunter2", "ghp_abcdef123456", "AKIA1234567890", "xoxb-1234567890ab"] { assert!(!out.contains(secret)); }
        assert!(out.contains("Core only."));
        assert!(out.contains("[redacted credential]"));
        let jwt = format!("eyJabcdefghijk.eyJabcdefghijk.abcdefghij");
        assert!(!redact_note(&jwt).contains("eyJ"));
        let pem = "before\n-----BEGIN PRIVATE KEY-----\nsecret\n-----END PRIVATE KEY-----\nafter";
        assert_eq!(redact_note(pem), "before\n[redacted credential]\nafter");
    }
    #[test]
    fn memory_shapes_redact_private_keys_prose_and_live_form_values() {
        assert!(looks_credential_shaped("-----BEGIN OPENSSH PRIVATE KEY-----\nb3BlbnNzaC1rZXk"));
        assert!(looks_credential_shaped("the sudo password is hunter2"));
        assert!(!looks_credential_shaped("The password is stored in your keychain, never here."));
        assert!(contains_live_secret("the answer uses a live value", &["a live value".into()]));
        assert!(!contains_live_secret("a plain memory preference", &[]));
    }

    #[test]
    fn a_resumed_resident_reuses_its_identity_and_redacts_bounded_notes() {
        let mut store = ResidentStore::memory();
        let created = store.create(resident("reviewer", Some("fake:parent")), 10).unwrap().clone();
        store.write(&created, "focus", "Core only. apiKey=abc123XYZ456", 20).unwrap();
        store.set_bot(&created, Some("keeper".into())).unwrap();
        let reopened = store.for_caller(&caller(Some("fake:parent")), "reviewer").unwrap().clone();
        assert_eq!(reopened.native_id, "native-1");
        assert_eq!(reopened.bot_id.as_deref(), Some("keeper"));
        assert_eq!(reopened.notes[0].text, "Core only. [redacted credential]");
        assert!(store.for_caller(&caller(Some("fake:other")), "reviewer").is_none());
        assert!(store.by_name(&caller(None), "reviewer").is_none(), "a chat without a session does not guess another native identity");
        assert!(store.bound_by_name("REVIEWER").is_some());
        assert!(store.forget(&reopened, "focus").unwrap());
        assert!(!store.forget(&reopened, "focus").unwrap());
        assert!(store.create(resident("reviewer", Some("fake:parent")), 30).is_err());
    }
    #[test]
    fn notes_keep_only_the_newest_twenty_four_and_text_four_thousand_chars() {
        let mut store = ResidentStore::memory();
        let record = store.create(resident("memory", None), 0).unwrap().clone();
        for index in 0..26 { store.write(&record, &format!("note-{index}"), "x", index).unwrap(); }
        let record = store.by_name(&caller(None), "memory").unwrap();
        assert_eq!(record.notes.len(), 24);
        assert_eq!(record.notes[0].key, "note-2");
        store.write(&record.clone(), "big", &"é".repeat(4_100), 27).unwrap();
        let record = store.by_name(&caller(None), "memory").unwrap();
        assert_eq!(record.notes.last().unwrap().text.chars().count(), 4_000);
    }
    #[test]
    fn disk_restart_preserves_resident_and_never_plaintext_credentials() {
        let dir = std::env::temp_dir().join(format!("awui-residents-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let file = dir.join("residents.json");
        let mut store = ResidentStore::new(Some(file.clone()));
        let record = store.create(resident("reviewer", Some("fake:parent")), 10).unwrap().clone();
        store.write(&record, "focus", "Core only. apiKey=abc123XYZ456 Bearer unsafeTokenSHOULDNOTLEAK", 20).unwrap();
        let raw = fs::read_to_string(&file).unwrap();
        assert!(!raw.contains("abc123XYZ456"));
        assert!(!raw.contains("unsafeTokenSHOULDNOTLEAK"));
        assert!(raw.contains("Core only."));
        let reopened = ResidentStore::new(Some(file.clone())).ready();
        assert_eq!(reopened.for_caller(&caller(Some("fake:parent")), "reviewer").unwrap().notes[0].text, "Core only. [redacted credential] [redacted credential]");
        let _ = fs::remove_dir_all(&dir);
    }
    #[test]
    fn failed_persistence_rolls_back_a_create_or_note_change() {
        let file = PathBuf::from("/dev/null/not-a-directory/residents.json");
        let mut store = ResidentStore::new(Some(file));
        assert!(store.create(resident("reviewer", None), 0).is_err());
        assert!(store.records.is_empty());
    }
}
