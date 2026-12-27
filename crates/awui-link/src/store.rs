//! The owner-approved computer pins and grants, persisted as one small JSON document.
//! A failed write leaves the previous document in place; a leftover temporary file is never read.
//!
//! New records use [`NewComputer`] so callers choose identity and approval times deliberately.
//! Every mutation is persisted before it is reported successful; a failed write changes no memory.
use std::{fs, io, path::{Path, PathBuf}};

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::{grants::Grant, protocol::{Level, LinkGrant}};

pub const MAX_COMPUTERS: usize = 64;
const MAX_STORE_BYTES: u64 = 2 * 1024 * 1024;
const MAX_NAME_CHARS: usize = 128;
const MAX_FOLDERS: usize = 64;
const MAX_HARNESSES: usize = 64;
/// 64 computers of 64 folders and 64 harnesses this long still fit in `MAX_STORE_BYTES`.
const MAX_LEARNED_BYTES: usize = 240;

/// The pin is separate from its grant because identity is permanent while owner approval can change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ComputerRecord {
    pub id: String,
    pub name: String,
    pub fingerprint: String,
    #[serde(flatten)]
    pub grant: Grant,
    pub created_at: i64,
    pub last_seen: Option<i64>,
    #[serde(default)]
    pub revoked: bool,
    /// Local pause and last known addresses survive a restart; the remote cannot set either.
    #[serde(default)]
    pub paused: bool,
    #[serde(default)]
    pub addresses: Vec<String>,
    /// What the other computer lets this one do there, as it last said; absence preserves older L2 records.
    #[serde(default)]
    pub outbound_grant: Option<Grant>,
    /// The most this side's owner lets this computer do there, when that is less than the other computer allows.
    #[serde(default)]
    pub outbound_limit: Option<Level>,
}

impl ComputerRecord {
    /// What this computer may do on the other one: what that one allows, held back to the owner's limit here.
    /// Only a level is held back. Folders and harnesses are the other computer's to say, and it checks them itself.
    pub fn outbound(&self) -> Option<Grant> {
        let grant = self.outbound_grant.clone()?;
        let Some(limit) = self.outbound_limit.filter(|limit| *limit < grant.level) else { return Some(grant) };
        let defaults = Grant::new(limit);
        let agents = limit >= Level::RunAgents;
        Some(Grant {
            level: limit,
            ceiling: if agents { grant.ceiling } else { defaults.ceiling },
            max_tasks: if agents { grant.max_tasks } else { defaults.max_tasks },
            ask_first: defaults.ask_first,
            ..grant
        })
    }
}

/// Values needed to create a pin; mutation methods never manufacture timestamps for their callers.
#[derive(Debug, Clone, Default)]
pub struct NewComputer {
    pub id: String,
    pub name: String,
    pub fingerprint: String,
    pub grant: Grant,
    pub created_at: i64,
    #[doc(hidden)]
    pub paused: bool,
    #[doc(hidden)]
    pub addresses: Vec<String>,
    #[doc(hidden)]
    pub outbound_grant: Option<Grant>,
}

impl NewComputer {
    pub fn new(id: impl Into<String>, name: impl Into<String>, fingerprint: impl Into<String>, level: crate::protocol::Level, created_at: i64) -> Self {
        Self { id: id.into(), name: name.into(), fingerprint: fingerprint.into(), grant: Grant::new(level), created_at, paused: false, addresses: Vec::new(), outbound_grant: None }
    }
}

#[derive(Debug, Error)]
pub enum StoreError {
    #[error("computer {0:?} is not linked")]
    UnknownComputer(String),
    #[error("computer id {0:?} is already linked")]
    DuplicateId(String),
    #[error("fingerprint is already pinned to a different computer id")]
    DuplicateFingerprint,
    #[error("at most {MAX_COMPUTERS} computers can be linked")]
    AtCapacity,
    #[error("invalid computer record: {0}")]
    InvalidRecord(String),
    #[error("cannot read {path}")]
    Read { path: PathBuf, #[source] source: io::Error },
    #[error("cannot parse {path}")]
    Parse { path: PathBuf, #[source] source: serde_json::Error },
    #[error("cannot write {path}")]
    Write { path: PathBuf, #[source] source: io::Error },
}

/// The in-memory store used for per-request lookups; its path must be `$STATE/link/computers.json` in production.
#[derive(Debug)]
pub struct ComputerStore {
    path: PathBuf,
    computers: Vec<ComputerRecord>,
}

impl ComputerStore {
    /// A missing document means no links. Invalid JSON is a hard error rather than silently losing pins.
    pub fn load(path: impl Into<PathBuf>) -> Result<Self, StoreError> {
        let path = path.into();
        let computers = match fs::read(&path) {
            Ok(bytes) => {
                if bytes.len() as u64 > MAX_STORE_BYTES {
                    return Err(StoreError::InvalidRecord("computers.json exceeds its size bound".into()));
                }
                let records: Vec<ComputerRecord> = serde_json::from_slice(&bytes).map_err(|source| StoreError::Parse { path: path.clone(), source })?;
                validate_records(&records)?;
                records
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => Vec::new(),
            Err(source) => return Err(StoreError::Read { path: path.clone(), source }),
        };
        Ok(Self { path, computers })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn records(&self) -> &[ComputerRecord] {
        &self.computers
    }

    pub fn get(&self, id: &str) -> Option<&ComputerRecord> {
        self.computers.iter().find(|computer| computer.id == id)
    }

    pub fn by_fingerprint(&self, fingerprint: &str) -> Option<&ComputerRecord> {
        self.computers.iter().find(|computer| computer.fingerprint == fingerprint)
    }

    /// Inserts and persists one pin atomically. A revoked id may not be resurrected by insert; unlink first.
    pub fn insert(&mut self, new: NewComputer) -> Result<&ComputerRecord, StoreError> {
        if self.computers.len() >= MAX_COMPUTERS {
            return Err(StoreError::AtCapacity);
        }
        if self.get(&new.id).is_some() {
            return Err(StoreError::DuplicateId(new.id));
        }
        if self.by_fingerprint(&new.fingerprint).is_some() {
            return Err(StoreError::DuplicateFingerprint);
        }
        let record = ComputerRecord {
            id: new.id,
            name: new.name,
            fingerprint: new.fingerprint,
            grant: new.grant,
            created_at: new.created_at,
            last_seen: None,
            revoked: false,
            paused: new.paused,
            addresses: new.addresses,
            outbound_grant: new.outbound_grant,
            outbound_limit: None,
        };
        validate_record(&record)?;
        self.computers.push(record);
        if let Err(error) = self.persist() {
            self.computers.pop();
            return Err(error);
        }
        let index = self.computers.len() - 1;
        Ok(&self.computers[index])
    }

    /// Replaces the whole grant; no caller-provided capability list can bypass the level table.
    pub fn set_grant(&mut self, id: &str, grant: Grant) -> Result<&ComputerRecord, StoreError> {
        self.change(id, |record| record.grant = grant)
    }

    pub fn rename(&mut self, id: &str, name: impl Into<String>) -> Result<&ComputerRecord, StoreError> {
        let name = name.into();
        self.change(id, |record| record.name = name)
    }

    pub fn mark_seen(&mut self, id: &str, seen_at: i64) -> Result<&ComputerRecord, StoreError> {
        self.change(id, |record| record.last_seen = Some(seen_at))
    }

    /// Revocation retains the record for the UI but makes its grants unusable. Unlink removes it completely.
    pub fn revoke(&mut self, id: &str) -> Result<&ComputerRecord, StoreError> {
        self.change(id, |record| record.revoked = true)
    }

    pub fn set_paused(&mut self, id: &str, paused: bool) -> Result<&ComputerRecord, StoreError> {
        self.change(id, |record| record.paused = paused)
    }

    pub fn update(&mut self, id: &str, name: String, grant: Grant, paused: bool, outbound_limit: Option<Level>) -> Result<&ComputerRecord, StoreError> {
        self.change(id, |record| { record.name = name; record.grant = grant; record.paused = paused; record.outbound_limit = outbound_limit; })
    }

    /// Keep what the other computer says this one may do there; true when that is news. It is told on every
    /// connect, so the file is written only for a change.
    pub fn learn_outbound(&mut self, id: &str, mut grant: Grant) -> Result<bool, StoreError> {
        // Another computer's words: bounded like this one's own, so a peer cannot grow the file past what loads.
        grant.folders.retain(|folder| folder.as_os_str().len() <= MAX_LEARNED_BYTES);
        grant.folders.truncate(MAX_FOLDERS);
        grant.harnesses.retain(|harness| harness.len() <= MAX_LEARNED_BYTES);
        grant.harnesses.truncate(MAX_HARNESSES);
        if self.get(id).is_some_and(|record| record.outbound_grant.as_ref() == Some(&grant)) { return Ok(false); }
        self.change(id, |record| record.outbound_grant = Some(grant)).map(|_| true)
    }

    /// The target stores what this peer may read here, and the reverse grant advertised by link.info.
    pub fn update_from_peer(&mut self, id: &str, name: String, grant: Grant, outbound_grant: Option<Grant>) -> Result<&ComputerRecord, StoreError> {
        self.change(id, |record| { record.name = name; record.grant = grant; record.outbound_grant = outbound_grant; })
    }

    pub fn unlink(&mut self, id: &str) -> Result<ComputerRecord, StoreError> {
        let Some(index) = self.computers.iter().position(|computer| computer.id == id) else {
            return Err(StoreError::UnknownComputer(id.into()));
        };
        let removed = self.computers.remove(index);
        if let Err(error) = self.persist() {
            self.computers.insert(index, removed);
            return Err(error);
        }
        Ok(removed)
    }

    fn change(&mut self, id: &str, update: impl FnOnce(&mut ComputerRecord)) -> Result<&ComputerRecord, StoreError> {
        let Some(index) = self.computers.iter().position(|computer| computer.id == id) else {
            return Err(StoreError::UnknownComputer(id.into()));
        };
        let previous = self.computers[index].clone();
        update(&mut self.computers[index]);
        if let Err(error) = validate_record(&self.computers[index]).and_then(|()| self.persist()) {
            self.computers[index] = previous;
            return Err(error);
        }
        Ok(&self.computers[index])
    }

    /// The fixed temporary name also matches `writeJson`; load ignores it even when it contains valid new JSON.
    fn persist(&self) -> Result<(), StoreError> {
        // Serialize before touching disk so a serialization error cannot leave a torn temporary file.
        let mut bytes = serde_json::to_vec(&self.computers).map_err(|source| StoreError::Parse { path: self.path.clone(), source })?;
        bytes.push(b'\n');
        let parent = self.path.parent().unwrap_or_else(|| Path::new("."));
        create_private_dir(parent).map_err(|source| StoreError::Write { path: self.path.clone(), source })?;
        let temporary = self.path.with_extension(format!("{}.tmp", std::process::id()));
        write_private(&temporary, &bytes).map_err(|source| StoreError::Write { path: temporary.clone(), source })?;
        if let Err(source) = fs::rename(&temporary, &self.path) {
            let _ = fs::remove_file(&temporary);
            return Err(StoreError::Write { path: self.path.clone(), source });
        }
        // Existing destination files can outlive earlier permissive implementations.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&self.path, fs::Permissions::from_mode(0o600));
        }
        Ok(())
    }
}

fn validate_records(records: &[ComputerRecord]) -> Result<(), StoreError> {
    if records.len() > MAX_COMPUTERS {
        return Err(StoreError::AtCapacity);
    }
    for (index, record) in records.iter().enumerate() {
        validate_record(record)?;
        if records[..index].iter().any(|prior| prior.id == record.id) {
            return Err(StoreError::DuplicateId(record.id.clone()));
        }
        if records[..index].iter().any(|prior| prior.fingerprint == record.fingerprint) {
            return Err(StoreError::DuplicateFingerprint);
        }
    }
    Ok(())
}

fn validate_record(record: &ComputerRecord) -> Result<(), StoreError> {
    let fingerprint_ok = record.fingerprint.len() == 64 && record.fingerprint.bytes().all(|byte| byte.is_ascii_hexdigit());
    if record.id.trim().is_empty() || record.id.chars().count() > 128 || record.id.contains(['/', '\0']) {
        return Err(StoreError::InvalidRecord("id must be non-empty, bounded, and contain no path separator".into()));
    }
    if record.name.trim().is_empty() || record.name.chars().count() > MAX_NAME_CHARS || record.name.chars().any(char::is_control) {
        return Err(StoreError::InvalidRecord("name must be non-empty text within the bound".into()));
    }
    if !fingerprint_ok {
        return Err(StoreError::InvalidRecord("fingerprint must be a SHA-256 hex digest".into()));
    }
    if record.created_at < 0 || record.last_seen.is_some_and(|seen| seen < 0 || seen < record.created_at) {
        return Err(StoreError::InvalidRecord("timestamps must be non-negative and last_seen follows created_at".into()));
    }
    if record.grant.folders.len() > MAX_FOLDERS || record.grant.harnesses.len() > MAX_HARNESSES {
        return Err(StoreError::InvalidRecord("grant lists exceed their bounds".into()));
    }
    if record.grant.folders.iter().any(|folder| folder.as_os_str().is_empty() || folder.as_os_str().as_encoded_bytes().contains(&0) || !folder.is_absolute()) {
        return Err(StoreError::InvalidRecord("granted folders must be absolute paths".into()));
    }
    if record.grant.max_tasks == Some(0) || record.grant.max_tasks.is_some_and(|maximum| maximum > 64) {
        return Err(StoreError::InvalidRecord("max_tasks must be between 1 and 64".into()));
    }
    Ok(())
}

fn create_private_dir(directory: &Path) -> io::Result<()> {
    fs::create_dir_all(directory)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(directory, fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

fn write_private(path: &Path, bytes: &[u8]) -> io::Result<()> {
    #[cfg(unix)]
    {
        use io::Write;
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        // Privacy comes from open(2), including with a permissive umask, not a later chmod.
        let mut options = fs::OpenOptions::new();
        options.write(true).create(true).truncate(true).mode(0o600);
        let mut file = options.open(path)?;
        file.write_all(bytes)?;
        file.flush()?;
        // The caller wants the exact private mode even when reusing a torn-write temporary file.
        file.set_permissions(fs::Permissions::from_mode(0o600))?;
    }
    #[cfg(not(unix))]
    fs::write(path, bytes)?;
    Ok(())
}

impl From<Grant> for LinkGrant {
    fn from(grant: Grant) -> Self {
        Self {
            level: grant.level,
            folders: grant.folders.into_iter().map(|folder| folder.to_string_lossy().into_owned()).collect(),
            harnesses: grant.harnesses,
            ceiling: grant.ceiling,
            max_tasks: grant.max_tasks,
            ask_first: grant.ask_first,
        }
    }
}

impl From<LinkGrant> for Grant {
    fn from(grant: LinkGrant) -> Self {
        Self {
            level: grant.level,
            folders: grant.folders.into_iter().map(PathBuf::from).collect(),
            harnesses: grant.harnesses,
            ceiling: grant.ceiling,
            max_tasks: grant.max_tasks,
            ask_first: grant.ask_first,
        }
    }
}
