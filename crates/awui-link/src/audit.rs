//! `audit.jsonl` beside the identity: one bounded JSON line per decision, never prompt text.
//!
//! The log is evidence for the computer's own owner, so it is append-only and old lines are never
//! rewritten. A line is written with `O_APPEND` and flushed before `record` returns; past the roll
//! bound the writer starts one dated suffix file instead. Prompt or content bytes never enter an
//! [`AuditEvent`], only its kind, a peer fingerprint, a method, an outcome, and small plain fields.

use std::{
    fs::{self, File, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use serde::Serialize;

/// The log's name inside the caller's state folder.
pub const AUDIT_FILE: &str = "audit.jsonl";

/// The plan's bound (B5, F4 adjacent): 16 MiB per file before one dated roll.
pub const DEFAULT_ROLL_BYTES: u64 = 16 * 1024 * 1024;

/// One decision. Every field is a small word or number; the struct is the only public event shape,
/// so a caller cannot sneak a payload in.
#[derive(Debug, Clone, Serialize)]
pub struct AuditEvent {
    /// What was decided, e.g. `link.pin`, `session.attach`, `fs.write`, `link.revoke`.
    pub kind: &'static str,
    /// The other computer's fingerprint, for a call that had one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub computer: Option<String>,
    /// The wire method, when the event is about a request (`session.list`, `fs.read`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub method: Option<&'static str>,
    /// `allow`, `deny`, `ask`, `error`, or `done`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub outcome: Option<&'static str>,
    /// What was acted on, e.g. a session id, a project-relative path, a grant level.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// A byte count the event is about (a file, a bundle); never the bytes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bytes: Option<u64>,
    /// Unix seconds, supplied by the caller when it has one, else the system clock.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub at: Option<u64>,
}

impl AuditEvent {
    /// A bare event of one kind; the caller fills only the fields it has.
    #[must_use]
    pub fn new(kind: &'static str) -> Self {
        Self { kind, computer: None, method: None, outcome: None, detail: None, bytes: None, at: None }
    }

    #[must_use]
    pub fn computer(mut self, fingerprint: impl Into<String>) -> Self {
        self.computer = Some(fingerprint.into());
        self
    }

    #[must_use]
    pub fn method(mut self, method: &'static str) -> Self {
        self.method = Some(method);
        self
    }

    #[must_use]
    pub fn outcome(mut self, outcome: &'static str) -> Self {
        self.outcome = Some(outcome);
        self
    }

    #[must_use]
    pub fn detail(mut self, detail: impl Into<String>) -> Self {
        let detail = detail.into();
        // A caller that passes a whole diff must still get one line: any newline becomes a space,
        // and a bounded cut keeps the record small.
        self.detail = Some(detail.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(DETAIL_MAX_CHARS).collect());
        self
    }

    #[must_use]
    pub fn bytes(mut self, bytes: u64) -> Self {
        self.bytes = Some(bytes);
        self
    }

    #[must_use]
    pub fn at(mut self, epoch_seconds: u64) -> Self {
        self.at = Some(epoch_seconds);
        self
    }
}

/// What detail may hold: one short line, so the field can never smuggle a payload in.
const DETAIL_MAX_CHARS: usize = 200;

/// The append-only writer. One instance is enough for the whole process.
pub struct Audit {
    dir: PathBuf,
    roll_bytes: u64,
    /// The current file's length as this writer sees it; `fs::metadata` also picks up other
    /// writers, but that is one stat per record against a file that is mostly ours.
    written: u64,
}

impl Audit {
    /// Opens the writer for `dir` with the 16 MiB roll, creating the folder if needed.
    ///
    /// # Errors
    /// The folder creation or the current file's metadata read failed.
    pub fn open(dir: &Path) -> io::Result<Self> {
        Self::open_with_roll(dir, DEFAULT_ROLL_BYTES)
    }

    /// The same with a chosen roll bound; `0` means every record starts a new file, which is how a
    /// test drives the roll without 16 MiB of input.
    ///
    /// # Errors
    /// The folder creation or the current file's metadata read failed.
    pub fn open_with_roll(dir: &Path, roll_bytes: u64) -> io::Result<Self> {
        fs::create_dir_all(dir)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(dir, fs::Permissions::from_mode(0o700));
        }
        let written = fs::metadata(dir.join(AUDIT_FILE)).map_or(0, |meta| meta.len());
        Ok(Self { dir: dir.to_owned(), roll_bytes, written })
    }

    /// Appends one event. The line is serialized before the file is opened, so a bad event never
    /// leaves a hole, and the write is flushed so a later reader (or crash) sees it.
    ///
    /// # Errors
    /// The event does not serialize, or the roll or append write failed.
    pub fn record(&mut self, mut event: AuditEvent) -> io::Result<()> {
        if event.at.is_none() {
            event.at = Some(now());
        }
        let mut line = serde_json::to_vec(&event).map_err(io::Error::other)?;
        line.push(b'\n');
        let line_len = line.len() as u64;
        let path = if self.written > 0 && self.written + line_len > self.roll_bytes { self.roll()? } else { self.dir.join(AUDIT_FILE) };
        let mut file = open_append(&path)?;
        file.write_all(&line)?;
        file.flush()?;
        self.written += line_len;
        Ok(())
    }

    /// Records and ignores the error: the audit log is evidence, not a dependency of the decision
    /// it describes, so a failed write must not refuse a link call.
    pub fn record_best_effort(&mut self, event: AuditEvent) {
        let _ = self.record(event);
    }

    /// The current file's path, for a reader (`awui computer log`).
    #[must_use]
    pub fn path(&self) -> PathBuf {
        self.dir.join(AUDIT_FILE)
    }

    /// Moves the current file to `audit.jsonl.<unix-seconds>` and starts a fresh one. An existing
    /// suffix (two rolls in one second) gets `.1`, `.2`, … rather than being replaced.
    fn roll(&mut self) -> io::Result<PathBuf> {
        let seconds = now();
        let mut suffix = self.dir.join(format!("{AUDIT_FILE}.{seconds}"));
        let mut bump = 0_u32;
        while suffix.exists() {
            bump += 1;
            suffix = self.dir.join(format!("{AUDIT_FILE}.{seconds}.{bump}"));
        }
        // The rename leaves no current file; `record`'s append open makes it.
        fs::rename(self.path(), &suffix)?;
        self.written = 0;
        Ok(self.path())
    }

    /// Every log file, oldest first, ending with the current one: what a tail read walks.
    ///
    /// # Errors
    /// The folder could not be listed.
    pub fn files(&self) -> io::Result<Vec<PathBuf>> {
        let mut rolled: Vec<PathBuf> = match fs::read_dir(&self.dir) {
            Ok(entries) => entries
                .filter_map(Result::ok)
                .map(|entry| entry.path())
                .filter(|path| path.file_name().and_then(|name| name.to_str()).is_some_and(|name| name.starts_with(&format!("{AUDIT_FILE}."))))
                .collect(),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Vec::new(),
            Err(error) => return Err(error),
        };
        rolled.sort();
        let current = self.path();
        if current.exists() {
            rolled.push(current);
        }
        Ok(rolled)
    }
}

fn open_append(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.write(true).create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_secs())
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("awui-link-audit-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    fn read(path: &Path) -> Vec<String> {
        fs::read_to_string(path).unwrap_or_default().lines().map(str::to_owned).collect()
    }

    #[test]
    fn records_are_private_append_only_lines() {
        let dir = temp_dir("lines");
        let mut audit = Audit::open(&dir).expect("open");
        audit.record(AuditEvent::new("link.pin").computer("ab".repeat(32)).outcome("allow").detail("Can see sessions")).expect("record");
        audit.record(AuditEvent::new("session.list").outcome("done").bytes(12)).expect("record");

        let path = dir.join(AUDIT_FILE);
        assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        let lines = read(&path);
        assert_eq!(lines.len(), 2);
        let first: serde_json::Value = serde_json::from_str(&lines[0]).unwrap();
        assert_eq!(first["kind"], "link.pin");
        assert_eq!(first["outcome"], "allow");
        assert!(first["at"].as_u64().unwrap() > 1_600_000_000);
        let second: serde_json::Value = serde_json::from_str(&lines[1]).unwrap();
        assert_eq!(second["bytes"], 12);
        assert!(second.get("computer").is_none());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn supplied_timestamp_wins() {
        let dir = temp_dir("at");
        let mut audit = Audit::open(&dir).expect("open");
        audit.record(AuditEvent::new("ping").at(1_700_000_000)).expect("record");
        let value: serde_json::Value = serde_json::from_str(&read(&dir.join(AUDIT_FILE))[0]).unwrap();
        assert_eq!(value["at"], 1_700_000_000);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn no_payload_fields_beyond_the_event_shape() {
        let dir = temp_dir("shape");
        let mut audit = Audit::open(&dir).expect("open");
        audit.record(AuditEvent::new("fs.write").method("fs.write").detail("src/main.rs").bytes(400)).expect("record");
        let value: serde_json::Value = serde_json::from_str(&read(&dir.join(AUDIT_FILE))[0]).unwrap();
        let keys: Vec<&str> = value.as_object().unwrap().keys().map(String::as_str).collect();
        for key in &keys {
            assert!(["kind", "computer", "method", "outcome", "detail", "bytes", "at"].contains(key), "{key}");
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_full_file_rolls_without_touching_old_lines() {
        let dir = temp_dir("roll");
        // 120 bytes: three ~40-byte records, then the fourth rolls.
        let mut audit = Audit::open_with_roll(&dir, 120).expect("open");
        let first = AuditEvent::new("link.pin").outcome("allow").at(1);
        let filler = "x".repeat(20);
        audit.record(AuditEvent::new("a").detail(filler.clone()).at(2)).expect("record");
        audit.record(AuditEvent::new("b").detail(filler.clone()).at(3)).expect("record");
        let original = read(&dir.join(AUDIT_FILE));
        audit.record(AuditEvent::new("c").at(4)).expect("record");

        let files = audit.files().expect("files");
        assert_eq!(files.len(), 2);
        assert_eq!(fs::read_to_string(&files[0]).unwrap().lines().count(), 2);
        let rolled = read(&files[0]);
        assert_eq!(rolled, original[..2], "an old record was modified");
        assert_eq!(read(&files[1]).len(), 1);
        assert_eq!(audit.path(), files[1]);
        let _ = audit.record(first).map_err(|_| ());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_roll_with_the_same_second_never_replaces_a_file() {
        let dir = temp_dir("roll-same-second");
        let mut audit = Audit::open_with_roll(&dir, 1).expect("open");
        for index in 0..4 {
            audit.record(AuditEvent::new("step").at(index)).expect("record");
        }
        let files = audit.files().expect("files");
        let directory: Vec<_> = files.iter().map(|path| path.file_name().unwrap().to_string_lossy().into_owned()).collect();
        assert_eq!(files.len(), 4, "{directory:?}");
        assert!(files[0].to_string_lossy().contains("audit.jsonl."));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_fresh_open_continues_an_existing_file() {
        let dir = temp_dir("reopen");
        Audit::open(&dir).expect("open").record(AuditEvent::new("one")).expect("record");
        let mut again = Audit::open(&dir).expect("reopen");
        again.record(AuditEvent::new("two")).expect("record");
        assert_eq!(read(&dir.join(AUDIT_FILE)).len(), 2);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_detail_is_flattened_to_one_bounded_line() {
        let dir = temp_dir("detail");
        let mut audit = Audit::open(&dir).expect("open");
        audit.record(AuditEvent::new("fs.write").detail(format!("src/main.rs\n\tmore\n{}", "x".repeat(400)))).expect("record");
        let value: serde_json::Value = serde_json::from_str(&read(&dir.join(AUDIT_FILE))[0]).unwrap();
        let detail = value["detail"].as_str().unwrap();
        assert_eq!(detail.len(), DETAIL_MAX_CHARS);
        assert!(!detail.contains('\n'));
        assert!(detail.starts_with("src/main.rs more x"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_missing_folder_is_made_private() {
        let dir = temp_dir("folder").join("nested");
        let _ = Audit::open(&dir).expect("open");
        assert_eq!(fs::metadata(&dir).unwrap().permissions().mode() & 0o777, 0o700);
        let _ = fs::remove_dir_all(dir.parent().unwrap());
    }
}
