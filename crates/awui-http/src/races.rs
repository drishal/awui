//! Races (`src/server/races.ts`): one prompt sent to several isolated worktree chats, the
//! record of that comparison, what git can say about each member afterwards, and a cleanup
//! that only removes what git itself agrees to. Nothing here commits, pushes, or touches a
//! session file; the records live in the state folder so a comparison outlives its chats.
use std::sync::Mutex;

use serde_json::{Value, json};

pub const MAX_RACES: usize = 50;
pub const MAX_RACE_MEMBERS: usize = 8;

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RaceMember {
    pub chat_id: String,
    pub worktree_id: String,
    pub worktree: String,
    pub path: String,
    pub branch: String,
    pub harness_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    pub started_at: i64,
    /// The commit this member's branch was forked from; empty when the base could not be resolved.
    #[serde(default)]
    pub fork: String,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RaceRecord {
    pub id: String,
    pub workspace_id: String,
    pub workspace_path: String,
    pub workspace_name: String,
    pub prompt: String,
    pub base: String,
    pub created_at: i64,
    pub members: Vec<RaceMember>,
    #[serde(default)]
    pub winner: Option<RaceWinner>,
    #[serde(default)]
    pub cleaned_at: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RaceWinner {
    pub chat_id: String,
    pub mode: String,
    pub at: i64,
}

/// The records, oldest first, in the state folder.
pub struct Races {
    file: Option<std::path::PathBuf>,
    records: Mutex<Vec<RaceRecord>>,
    busy: Mutex<std::collections::HashSet<String>>,
}

pub enum Lock { Open, Busy }
impl Races {
    pub fn in_memory() -> Self {
        Self { file: None, records: Mutex::new(Vec::new()), busy: Mutex::new(std::collections::HashSet::new()) }
    }

    pub fn open(state_dir: &std::path::Path) -> Self {
        let file = state_dir.join("races.json");
        let mut records = Vec::new();
        if let Ok(text) = std::fs::read_to_string(&file)
            && let Ok(Value::Array(rows)) = serde_json::from_str::<Value>(&text)
        {
            for row in rows.into_iter().take(MAX_RACES) {
                if let Ok(record) = serde_json::from_value::<RaceRecord>(row) {
                    if !record.id.is_empty() && !record.members.is_empty() && std::path::Path::new(&record.workspace_path).is_absolute() {
                        records.push(record);
                    }
                }
            }
        }
        Self { file: Some(file), records: Mutex::new(records), busy: Mutex::new(std::collections::HashSet::new()) }
    }

    pub fn all(&self) -> Vec<RaceRecord> {
        self.records.lock().map(|records| records.clone()).unwrap_or_default()
    }

    pub fn get(&self, id: &str) -> Option<RaceRecord> {
        self.records.lock().ok()?.iter().find(|record| record.id == id).cloned()
    }

    /// One cleanup per project, so two removals cannot interleave in one checkout.
    pub fn lock(&self, root: &str) -> Lock {
        let Ok(mut busy) = self.busy.lock() else { return Lock::Busy };
        if !busy.insert(root.to_string()) { return Lock::Busy }
        Lock::Open
    }

    pub fn unlock(&self, root: &str) {
        if let Ok(mut busy) = self.busy.lock() { busy.remove(root); }
    }
    /// Keep a new comparison: bounded, and the oldest with no winner makes room.
    pub fn create(&self, mut record: RaceRecord) -> RaceRecord {
        record.members.truncate(MAX_RACE_MEMBERS);
        if let Ok(mut records) = self.records.lock() {
            records.push(record.clone());
            while records.len() > MAX_RACES {
                if let Some(at) = records.iter().position(|row| row.winner.is_none()) {
                    records.remove(at);
                } else {
                    records.remove(0);
                }
            }
        }
        self.save();
        record
    }

    pub fn set_winner(&self, id: &str, winner: RaceWinner) {
        if let Ok(mut records) = self.records.lock()
            && let Some(record) = records.iter_mut().find(|record| record.id == id)
        {
            record.winner = Some(winner);
        }
        self.save();
    }

    /// Forget only members whose cleanup removed them; retained work stays in the next view.
    pub fn drop_members(&self, id: &str, gone: &[String], at: i64) {
        if let Ok(mut records) = self.records.lock()
            && let Some(record) = records.iter_mut().find(|record| record.id == id)
        {
            record.members.retain(|member| !gone.contains(&member.chat_id));
            if record.winner.as_ref().is_some_and(|winner| gone.contains(&winner.chat_id)) {
                record.winner = None;
            }
            record.cleaned_at = Some(at);
        }
        self.save();
    }

    fn save(&self) {
        let Some(file) = &self.file else { return };
        let rows = self.records.lock().map(|records| records.clone()).unwrap_or_default();
        let text = serde_json::to_string(&Value::Array(rows.into_iter().filter_map(|row| serde_json::to_value(row).ok()).collect())).unwrap_or_default();
        let tmp = file.with_extension("json.tmp");
        if std::fs::write(&tmp, text.as_bytes()).is_ok() {
            let _ = std::fs::rename(&tmp, file);
        }
    }
}

/// One member's tracked files against its fork point: names and counts only, never a diff.
pub async fn numstat(tree: &str, fork: &str) -> (i64, i64, Vec<Value>) {
    if fork.is_empty() {
        return (0, 0, Vec::new());
    }
    let output = tokio::process::Command::from(awui_core::process::command("git", &[]))
        .args(["diff", "--numstat", "--no-color", "--no-ext-diff", "--no-textconv", fork])
        .current_dir(tree)
        .output()
        .await;
    let Ok(done) = output else { return (0, 0, Vec::new()) };
    let mut added = 0;
    let mut removed = 0;
    let mut files = Vec::new();
    for line in String::from_utf8_lossy(&done.stdout).lines() {
        let mut parts = line.splitn(3, '\t');
        let (Some(left), Some(right), Some(file)) = (parts.next(), parts.next(), parts.next()) else { continue };
        if file.is_empty() {
            continue;
        }
        let binary = left == "-" || right == "-";
        let plus = if binary { 0 } else { left.parse::<i64>().unwrap_or(0) };
        let minus = if binary { 0 } else { right.parse::<i64>().unwrap_or(0) };
        added += plus;
        removed += minus;
        if files.len() < 200 {
            files.push(json!({ "path": file, "added": plus, "removed": minus, "binary": binary }));
        }
    }
    (added, removed, files)
}

/// Uncommitted work in a tree, `.awui` aside: what cleanup refuses to delete. A status that
/// fails says nothing about the tree, so it counts as dirty: unknown is not safe.
fn read_options() -> awui_core::git::Options<'static> { awui_core::git::Options { timeout: std::time::Duration::from_secs(20), ..Default::default() } }

pub async fn dirty(tools: &awui_core::github::Runner, tree: &str) -> bool {
    let Ok(status) = tools.git(std::path::Path::new(tree), &["status", "--porcelain"], read_options()).await else { return true };
    status
        .lines()
        .map(str::trim)
        .any(|line| !line.is_empty() && !line.ends_with(".awui") && !line.contains(".awui/"))
}
/// The race's read-side git goes through the same configured runner as its cleanup writes.
pub async fn unmerged(tools: &awui_core::github::Runner, root: &str, branch: &str, reference: &str) -> Option<i64> {
    let excluded = format!("^{reference}");
    let output = tools.git(std::path::Path::new(root), &["rev-list", "--count", branch, &excluded], read_options()).await.ok()?;
    output.trim().parse().ok()
}
/// One file's patch against the fork point, as the tool diff the panel draws.
pub async fn file_diff(tree: &str, fork: &str, file: &str) -> Option<Value> {
    let output = tokio::process::Command::from(awui_core::process::command("git", &[]))
        .args([
            "--literal-pathspecs",
            "diff",
            "-U3",
            "--no-color",
            "--no-ext-diff",
            "--no-textconv",
            "--no-relative",
            "--src-prefix=a/",
            "--dst-prefix=b/",
            fork,
            "--",
            file,
        ])
        .current_dir(tree)
        .output()
        .await
        .ok()?;
    if !output.status.success() {
        return None;
    }
    awui_core::unified_diff::parse_unified(&String::from_utf8_lossy(&output.stdout))
}

/// A status as the panel words it, from the chat's own status string.
pub fn member_status(status: Option<&str>) -> &'static str {
    match status {
        Some("starting" | "running" | "stopping" | "compacting") => "running",
        Some("error") => "failed",
        Some(_) => "settled",
        None => "closed",
    }
}
