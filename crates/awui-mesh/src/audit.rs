//! Bounded decision evidence. Entries are method/path summaries and skeletons only,
//! never prompt text, file bytes, or answers. A logging failure never fails a request.
use std::{fs, io::{Read,Seek,Write}, path::PathBuf, sync::{Arc,Mutex}};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditEntry { pub ts: i64, pub peer: Option<String>, pub method: String, #[serde(skip_serializing_if = "Option::is_none")] pub target: Option<String>, pub decision: String, #[serde(skip_serializing_if = "Option::is_none")] pub outcome: Option<String>, #[serde(skip_serializing_if = "Option::is_none")] pub detail: Option<String> }
const MAX_TEXT: usize = 500;
const MAX_FILE_BYTES: u64 = 16 * 1024 * 1024;
const TAIL_BYTES: u64 = 512 * 1024;
fn cut(text: &str) -> String { text.chars().take(MAX_TEXT).collect() }
#[derive(Clone)]
pub struct AuditLog { file: Option<PathBuf>, guard: Arc<Mutex<()>> }
impl AuditLog {
    pub fn new(file: Option<PathBuf>) -> Self { Self { file, guard: Arc::new(Mutex::new(())) } }
    pub fn append(&self, mut entry: AuditEntry, now: i64) -> Result<(), String> {
        let Some(file) = &self.file else { return Ok(()) };
        entry.ts = now; entry.peer = entry.peer.map(|value| cut(&value)); entry.method = cut(&entry.method);
        entry.target = entry.target.map(|value| cut(&value)); entry.outcome = entry.outcome.map(|value| cut(&value)); entry.detail = entry.detail.map(|value| cut(&value));
        let _lock = self.guard.lock().unwrap_or_else(|error| error.into_inner());
        let dir = file.parent().ok_or_else(|| "audit file has no parent".to_string())?;
        fs::create_dir_all(dir).map_err(|error| error.to_string())?;
        if fs::metadata(file).ok().is_some_and(|meta| meta.len() > MAX_FILE_BYTES) { let _ = fs::rename(file, file.with_extension("1")); }
        let text = serde_json::to_string(&entry).map_err(|error| error.to_string())?;
        let mut file = fs::OpenOptions::new().create(true).append(true).open(file).map_err(|error| error.to_string())?;
        file.write_all(format!("{text}\n").as_bytes()).map_err(|error| error.to_string())
    }
    pub fn tail(&self, n: usize) -> Vec<AuditEntry> {
        let Some(file) = &self.file else { return Vec::new() };
        if n == 0 { return vec![] }
        let Ok(mut file) = fs::File::open(file) else { return vec![] };
        let length = file.metadata().map(|meta| meta.len()).unwrap_or(0);
        let start = length.saturating_sub(TAIL_BYTES);
        if file.seek(std::io::SeekFrom::Start(start)).is_err() { return vec![] };
        let mut text = String::new(); if file.read_to_string(&mut text).is_err() { return vec![] };
        if start > 0 && let Some(cut) = text.find('\n') { text = text[cut + 1..].to_string(); }
        let mut output = Vec::new();
        for line in text.lines().rev().filter(|line| !line.trim().is_empty()) {
            if let Ok(entry) = serde_json::from_str(line) { output.push(entry); }
            if output.len() == n { break }
        }
        output.reverse();output
    }
}
#[cfg(test)] mod tests {
    use super::*;
    #[test] fn append_and_tail_only_keep_bounded_evidence() {
        let dir = std::env::temp_dir().join(format!("awui-audit-{}",rand::random::<u64>()));std::fs::create_dir_all(&dir).unwrap();
        let log = AuditLog::new(Some(dir.join("audit.jsonl")));
        log.append(AuditEntry { ts: 0, peer: Some("lab".into()), method: "fs.write".into(), target: Some("~/file".into()), decision: "deny".into(), outcome: None, detail: Some("x".repeat(MAX_TEXT + 10)) }, 123).unwrap();
        log.append(AuditEntry { ts: 0, peer: Some("lab2".into()), method: "task.run".into(), target: Some("/work".into()), decision: "allow".into(), outcome: None, detail: Some("no prompt".into()) }, 124).unwrap();
        let entries = log.tail(1);
        assert_eq!(entries.len(),1);assert_eq!(entries[0].method,"task.run");assert_eq!(entries[0].ts,124);
        assert_eq!(fs::metadata(dir.join("audit.jsonl")).unwrap().len() > 1,true);
        log.append(AuditEntry { ts: 0, peer: Some("lab3".into()), method: "fs.write".into(), target: Some("folder".into()), decision: "allow".into(), outcome: None, detail: None }, 125).unwrap();
        assert_eq!(log.tail(2).len(),2);
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test] fn missing_files_and_bad_lines_do_not_fail_evidence_reads() {
        assert!(AuditLog::new(None).tail(4).is_empty());
        let dir = std::env::temp_dir().join(format!("awui-audit-bad-{}",rand::random::<u64>()));std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("audit.jsonl"), "not-json\n").unwrap();
        assert!(AuditLog::new(Some(dir.join("audit.jsonl"))).tail(4).is_empty());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
