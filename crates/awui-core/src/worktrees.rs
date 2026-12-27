//! Managed git worktrees (`src/server/worktrees.ts`). Names, git registration and
//! metadata changes are serialized per project; no operation follows a client path.
//! A checked-out PR is fetched by number and must still be the exact commit gh named.


use crate::github::Runner;
use crate::workspaces::{WorkspaceInfo, is_within, normalize};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

const MAX_NAME: usize = 64;
const SUFFIX_ATTEMPTS: usize = 8;
const INCLUDE_FILE: &str = ".worktreeinclude";
const MAX_INCLUDE_ENTRIES: usize = 50;
const MAX_SEED_BYTES: u64 = 20 * 1024 * 1024;
const MAX_SEED_FILES: usize = 2000;
const MAX_SEED_DEPTH: usize = 16;
const MAX_REPORTED_SKIPS: usize = 100;

/// A managed checkout as the project's own `.awui/worktrees.json` records it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorktreeInfo {
    pub id: String,
    pub path: String,
    pub branch: String,
    pub base: String,
    pub created_at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pr: Option<u32>,
}

/// A bounded include report: skipped entries beyond its cap are only counted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct SeedReport {
    pub copied: Vec<String>,
    pub linked: Vec<String>,
    pub skipped: Vec<SkippedEntry>,
    pub more: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkippedEntry {
    pub path: String,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CreatedWorktree {
    #[serde(flatten)]
    pub info: WorktreeInfo,
    pub seeded: SeedReport,
}

/// An actionable refusal; the HTTP layer keeps this code rather than exposing argv.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    pub status: u16,
    pub code: &'static str,
    pub message: String,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { f.write_str(&self.message) }
}
impl std::error::Error for Error {}

fn error(code: &'static str) -> Error {
    let status = match code {
        "unknown_id" => 404,
        "name_taken" | "dirty_tree" | "pr_taken" | "pr_head_moved" | "moved" => 409,
        "bad_base" => 400,
        "internal" => 500,
        _ => 422,
    };
    let message = match code {
        "bad_name" => "Use lowercase letters, numbers, and dashes for the task name",
        "reserved_name" => "That name is reserved",
        "name_taken" => "That task name already has a managed worktree",
        "bad_base" => "Choose a real branch or commit as the base",
        "no_dest" => "Could not find a fresh worktree directory",
        "dirty_tree" => "Commit or resolve this worktree's changes before pruning",
        "unknown_id" => "That managed worktree is not in this project",
        "pr_taken" => "That pull request already has a managed checkout",
        "pr_mismatch" => "That managed worktree tracks a different pull request",
        "pr_head_moved" => "That pull request's head moved between reading it and fetching it; try the checkout again",
        "moved" => "The worktree no longer has its recorded branch checked out",
        _ => "Worktree operation failed",
    };
    Error { status, code, message: message.to_string() }
}

fn internal() -> Error { Error { status: 500, code: "internal", message: "Internal error".to_string() } }
fn now_ms() -> i64 { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0) }

pub(crate) fn random_id(byte_count: usize, dashes: bool) -> String {
    // rand 0.9 cannot fill a dynamically sized array, so take one bounded chunk.
    let random: [u8; 16] = rand::random();
    let hex: String = random.iter().take(byte_count.min(16)).map(|b| format!("{b:02x}")).collect();
    if dashes && byte_count == 16 {
        format!("{}-{}-{}-{}-{}", &hex[..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..])
    } else { hex }
}

fn lock_path(root: &Path) -> PathBuf {
    // Hash the canonical project id rather than making its full path a filename.


    use sha2::Digest;
    crate::workspace_lock_name(&sha2::Sha256::digest(root.to_string_lossy().as_bytes()))
}

/// One shared lock for all services in this process and any other project operation.
fn project_lock(root: &Path) -> Arc<tokio::sync::Mutex<()>> { crate::project_operation_lock(lock_path(root)) }

fn read_options() -> crate::git::Options<'static> { crate::git::Options { timeout: Duration::from_secs(5), ..Default::default() } }

/// Managed-task creation, PR checkout, and merged-PR archival over real git.
pub struct ManagedWorktrees {
    pub(crate) tools: Runner,
}

impl ManagedWorktrees {
    pub fn new(tools: Runner) -> Self { Self { tools } }

    pub async fn list(&self, ws: &WorkspaceInfo) -> Vec<WorktreeInfo> {
        let mut out = Vec::new();
        for tree in load_meta(ws).await {
            if tokio::fs::metadata(&tree.path).await.is_ok_and(|meta| meta.is_dir()) { out.push(tree); }
        }
        out
    }

    pub async fn create(&self, ws: &WorkspaceInfo, name: &str, base: &str, shared: &[String]) -> Result<CreatedWorktree, Error> {
        let lock = project_lock(Path::new(&ws.path));
        let _held = lock.lock().await;
        let root = Path::new(&ws.path);
        let slug = checked_name(name, false)?;
        let mut meta = load_meta(ws).await;
        if name_taken(&meta, &slug) { return Err(error("name_taken")); }
        let resolved = self.tools.git(root, &["rev-parse", "--verify", "--end-of-options", &format!("{base}^{{commit}}")], read_options()).await
            .map_err(|_| error("bad_base"))?.trim().to_string();
        if resolved.is_empty() { return Err(error("bad_base")); }
        let dest = destination(root, &slug).await?;
        ignore_control_area(root).await.map_err(|_| internal())?;
        let branch = format!("awui/{}-{}", slug, random_id(4, false));
        let info = WorktreeInfo { id: random_id(4, false), path: dest.to_string_lossy().to_string(), branch, base: base.to_string(), created_at: now_ms(), pr: None };
        self.register(root, &dest, &info, &resolved, &mut meta).await?;
        let seeded = seed_worktree(root, &dest, shared).await.unwrap_or_else(|_| {
            let mut report = SeedReport::default();
            report.skipped.push(SkippedEntry { path: INCLUDE_FILE.to_string(), reason: "could not be read".to_string() });
            report
        });
        Ok(CreatedWorktree { info, seeded })
    }

    /// Fetch GitHub's own PR ref, never a same-named remote branch (which may be a fork's).
    pub async fn checkout_pr(&self, ws: &WorkspaceInfo, name: &str, pr: u32, head: &str, shared: &[String]) -> Result<CreatedWorktree, Error> {
        let lock = project_lock(Path::new(&ws.path));
        let _held = lock.lock().await;
        let root = Path::new(&ws.path);
        let _ = checked_name(name, true)?;
        if pr == 0 || head.len() != 40 || !head.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) { return Err(error("bad_pr")); }
        let reference = format!("pull/{pr}/head");
        self.tools.git(root, &["fetch", "origin", "--", &reference], crate::git::Options { timeout: Duration::from_secs(60), ..Default::default() })
            .await.map_err(|_| Error { status: 400, code: "bad_pr", message: "GitHub has no pull request like that in this repository".to_string() })?;
        let fetched = self.tools.git(root, &["rev-parse", "--verify", "--end-of-options", "FETCH_HEAD^{commit}"], read_options()).await.map_err(|_| Error {
            status: 400, code: "bad_pr", message: "GitHub has no pull request like that in this repository".to_string(),
        })?.trim().to_string();
        if fetched.is_empty() { return Err(Error { status: 400, code: "bad_pr", message: "GitHub has no pull request like that in this repository".to_string() }); }
        if fetched != head { return Err(error("pr_head_moved")); }
        let mut meta = load_meta(ws).await;
        if meta.iter().any(|tree| tree.pr == Some(pr)) { return Err(error("pr_taken")); }
        let dest = destination(root, &format!("pr-{pr}")).await?;
        ignore_control_area(root).await.map_err(|_| internal())?;
        let branch = format!("awui/pr-{pr}-{}", random_id(4, false));
        let info = WorktreeInfo { id: random_id(4, false), path: dest.to_string_lossy().to_string(), branch, base: fetched.clone(), created_at: now_ms(), pr: Some(pr) };
        self.register(root, &dest, &info, &fetched, &mut meta).await?;
        let seeded = seed_worktree(root, &dest, shared).await.unwrap_or_default();
        Ok(CreatedWorktree { info, seeded })
    }

    /// The metadata commit happens before create can return. A failed save undoes only
    /// this call's registration, so an orphan is never silently claimed as managed.
    async fn register(&self, root: &Path, dest: &Path, info: &WorktreeInfo, resolved: &str, meta: &mut Vec<WorktreeInfo>) -> Result<(), Error> {
        self.tools.git(root, &["worktree", "add", "-b", &info.branch, "--", &dest.to_string_lossy(), resolved], Default::default()).await.map_err(|_| internal())?;
        if !tokio::fs::metadata(dest).await.is_ok_and(|m| m.is_dir()) { return Err(error("create_failed")); }
        meta.push(info.clone());
        if save_meta(root, meta).await.is_err() {
            let _ = self.tools.git(root, &["worktree", "remove", "--force", "--", &dest.to_string_lossy()], Default::default()).await;
            return Err(internal());
        }
        Ok(())
    }

    /// Prune only a clean tree; `-d` deliberately keeps an unmerged task branch.
    pub async fn prune(&self, ws: &WorkspaceInfo, id: &str) -> Result<(), Error> {
        let lock = project_lock(Path::new(&ws.path));
        let _held = lock.lock().await;
        self.remove(ws, id, None).await
    }

    /// Archiving is safe only for the requested PR, on its recorded branch, with no changes.
    pub async fn archive_merged(&self, ws: &WorkspaceInfo, id: &str, pr: u32) -> Result<(), Error> {
        let lock = project_lock(Path::new(&ws.path));
        let _held = lock.lock().await;
        self.remove(ws, id, Some(pr)).await
    }

    async fn remove(&self, ws: &WorkspaceInfo, id: &str, pr: Option<u32>) -> Result<(), Error> {
        let root = Path::new(&ws.path);
        let mut meta = load_meta(ws).await;
        let Some(at) = meta.iter().position(|tree| tree.id == id) else { return Err(error("unknown_id")); };
        let tree = meta[at].clone();
        if pr.is_some() && tree.pr != pr { return Err(error("pr_mismatch")); }
        if !is_within(root, Path::new(&tree.path)) { return Err(error("bad_path")); }
        if !tokio::fs::metadata(&tree.path).await.is_ok_and(|m| m.is_dir()) {
            meta.remove(at);
            return save_meta(root, &meta).await.map_err(|_| internal());
        }
        let status = self.tools.git(Path::new(&tree.path), &["status", "--porcelain"], read_options()).await.map_err(|_| internal())?;
        if status.lines().map(str::trim).any(|line| !line.is_empty() && !line.ends_with(".awui") && !line.contains(".awui/")) { return Err(error("dirty_tree")); }
        if pr.is_some() {
            let head = self.tools.git_read(Path::new(&tree.path), &["symbolic-ref", "-q", "HEAD"], &[1]).await.unwrap_or_default();
            if head.trim() != format!("refs/heads/{}", tree.branch) { return Err(error("moved")); }
        }
        self.tools.git(root, &["worktree", "remove", "--", &tree.path], read_options()).await.map_err(|_| internal())?;
        meta.remove(at);
        save_meta(root, &meta).await.map_err(|_| internal())?;
        let _ = self.tools.git(root, &["branch", "-d", "--", &tree.branch], read_options()).await;
        Ok(())
    }

    /// Drop a record after a race removed its checkout; no git operation belongs to this step.
    pub async fn forget(&self, ws: &WorkspaceInfo, id: &str) {
        // The caller owns the project's mutation lock across its tree removal and this save.
        let mut meta = load_meta(ws).await;
        meta.retain(|tree| tree.id != id);
        let _ = save_meta(Path::new(&ws.path), &meta).await;
    }

    /// Called by the stack merger while it owns the shared project-operation lock.
    pub(crate) async fn archive_merged_now(&self, ws: &WorkspaceInfo, id: &str, pr: u32) -> Result<(), Error> { self.remove(ws, id, Some(pr)).await }
}

fn checked_name(name: &str, checkout: bool) -> Result<String, Error> {
    let slug = name.trim().to_lowercase();
    let valid = !slug.is_empty() && slug == name.trim() && slug.len() <= MAX_NAME && slug.bytes().next().is_some_and(|b| b.is_ascii_alphanumeric())
        && slug.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    if !valid { return Err(error("bad_name")); }
    // The route reserves these ids even though checkout-pr does not create a task slug.
    if !checkout && matches!(slug.as_str(), "new" | "prune" | "list") { return Err(error("reserved_name")); }
    Ok(slug)
}

fn name_taken(meta: &[WorktreeInfo], slug: &str) -> bool {
    meta.iter().any(|tree| Path::new(&tree.path).file_name().map(|n| n.to_string_lossy()).is_some_and(|name| {
        let without_suffix = name.rsplit_once('-').filter(|(_, suffix)| !suffix.is_empty() && suffix.len() <= 8 && suffix.bytes().all(|b| b.is_ascii_hexdigit())).map_or(name.as_ref(), |(stem, _)| stem);
        without_suffix.to_lowercase() == slug
    }))
}

async fn destination(root: &Path, slug: &str) -> Result<PathBuf, Error> {
    for _ in 0..SUFFIX_ATTEMPTS {
        let candidate = root.join(".awui/worktrees").join(format!("{slug}-{}", random_id(4, false)));
        if tokio::fs::metadata(&candidate).await.is_err() {
            if !is_within(root, &candidate) { return Err(error("bad_dest")); }
            return Ok(candidate);
        }
    }
    Err(error("no_dest"))
}

async fn ignore_control_area(root: &Path) -> std::io::Result<()> {
    let control = root.join(".awui");
    tokio::fs::create_dir_all(&control).await?;
    match tokio::fs::OpenOptions::new().write(true).create_new(true).open(control.join(".gitignore")).await {
        Ok(mut file) => { use tokio::io::AsyncWriteExt; file.write_all(b"*\n").await?; file.flush().await },
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => Ok(()),
        Err(error) => Err(error),
    }
}

fn meta_file(root: &Path) -> PathBuf { root.join(".awui/worktrees.json") }

/// Drop malformed and out-of-project records, without treating their path as authority.
async fn load_meta(ws: &WorkspaceInfo) -> Vec<WorktreeInfo> {
    let root = normalize(Path::new(&ws.path));
    crate::state::read_json::<Vec<serde_json::Value>>(Some(&meta_file(&root))).await.unwrap_or_default().into_iter().filter_map(|row| clean_tree(&root, row)).collect()
}

/// One row, without rejecting its valid siblings when its own shape is malformed.
fn clean_tree(root: &Path, value: serde_json::Value) -> Option<WorktreeInfo> {
    let object = value.as_object()?;
    let text = |key: &str| object.get(key)?.as_str().map(str::to_string);
    let id = text("id")?;
    let path = text("path")?;
    let branch = text("branch")?;
    let base = text("base")?;
    let created_at = object.get("createdAt")?.as_i64()?;
    let pr = object.get("pr").and_then(serde_json::Value::as_u64).filter(|pr| *pr > 0).map(|pr| pr as u32);
    if id.is_empty() || branch.is_empty() || !is_within(root, &normalize(Path::new(&path))) { return None; }
    Some(WorktreeInfo { id, path, branch, base, created_at, pr })
}

async fn save_meta(root: &Path, meta: &[WorktreeInfo]) -> std::io::Result<()> {
    // Project records are confined like state writes; a root symlink itself cannot make
    // this file a target outside the workspace the routes already revalidated.
    let control = root.join(".awui");
    if let Ok(actual) = crate::platform::real_path_async(&control).await {
        if !is_within(root, &actual) { return Err(std::io::Error::other("control area left the project")); }
    }
    crate::state::write_json(&meta_file(root), meta).await
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IncludeEntry { pub path: String, pub link: bool }

pub fn parse_worktree_include(text: &str) -> Vec<IncludeEntry> {
    let mut entries = Vec::new();
    let mut link = false;
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') { continue; }
        if line == "[link]" { link = true; continue; }
        if line == "[copy]" { link = false; continue; }
        entries.push(IncludeEntry { path: line.trim_end_matches('/').to_string(), link });
    }
    entries
}

fn skip(report: &mut SeedReport, path: String, reason: &str) {
    if report.skipped.len() >= MAX_REPORTED_SKIPS { report.more += 1; } else { report.skipped.push(SkippedEntry { path, reason: reason.to_string() }); }
}

async fn seed_worktree(root: &Path, dest: &Path, shared: &[String]) -> std::io::Result<SeedReport> {
    let mut entries = tokio::fs::read_to_string(root.join(INCLUDE_FILE)).await.map(|text| parse_worktree_include(&text)).unwrap_or_default();
    entries.extend(shared.iter().map(|entry| IncludeEntry { path: entry.trim_end_matches('/').to_string(), link: true }));
    let mut report = SeedReport::default();
    let mut budget = (0_u64, 0_usize);
    for entry in entries {
        if report.copied.len() + report.linked.len() >= MAX_INCLUDE_ENTRIES { skip(&mut report, entry.path, "too many entries"); continue; }
        if Path::new(&entry.path).is_absolute() || entry.path.split('/').any(|part| part == "..") { skip(&mut report, entry.path, "outside the project"); continue; }
        let Ok(real) = crate::platform::real_path_async(root.join(&entry.path)).await else { skip(&mut report, entry.path, "missing"); continue; };
        if !is_within(root, &real) { skip(&mut report, entry.path, "outside the project"); continue; }
        let to = dest.join(&entry.path);
        if tokio::fs::symlink_metadata(&to).await.is_ok() { skip(&mut report, entry.path, "already exists"); continue; }
        let Some(parent) = to.parent() else { continue; };
        if ensure_inside_parent(dest, parent).await.is_err() { skip(&mut report, entry.path, "outside the new tree"); continue; }
        let (Ok(real_dest), Ok(real_parent)) = (crate::platform::real_path_async(dest).await, crate::platform::real_path_async(parent).await) else { skip(&mut report, entry.path, "outside the new tree"); continue; };
        // A checked-out symlink at a parent must never turn seeding into an outside write.
        if !is_within(&real_dest, &real_parent) { skip(&mut report, entry.path, "outside the new tree"); continue; }
        let target = relative_path(dest, &real);
        let worked = if entry.link {
            #[cfg(unix)] { std::os::unix::fs::symlink(&target, &to).is_ok() }
            #[cfg(not(unix))] { let _ = target; false }
        } else { copy_entry(root, &real, &to, &entry.path, 1, &mut budget, &mut report).await };
        if worked {
            if entry.link { report.linked.push(entry.path); } else { report.copied.push(entry.path); }
        } else if entry.link { skip(&mut report, entry.path, "could not be linked"); }
    }
    Ok(report)
}

/// Make each missing parent only when its real parent is inside the destination.
/// create_dir_all first would follow a checked-out link into the outside folder.
async fn ensure_inside_parent(root: &Path, parent: &Path) -> std::io::Result<()> {
    let Ok(relative) = parent.strip_prefix(root) else { return Err(std::io::Error::other("outside the new tree")); };
    let root_real = crate::platform::real_path_async(root).await?;
    let mut current = root.to_path_buf();
    let mut missing = Vec::new();
    for part in relative.components() {
        let std::path::Component::Normal(name) = part else { return Err(std::io::Error::other("outside the new tree")); };
        current.push(name);
        if !missing.is_empty() { missing.push(name.to_os_string()); continue; }
        match tokio::fs::symlink_metadata(&current).await {
            Ok(meta) if meta.is_symlink() => {
                let real = crate::platform::real_path_async(&current).await?;
                if !is_within(&root_real, &real) { return Err(std::io::Error::other("outside the new tree")); }
            }
            Ok(meta) if meta.is_dir() => {}
            Ok(_) => return Err(std::io::Error::other("not a directory")),
            Err(_) => missing.push(name.to_os_string()),
        }
    }
    // Rebuild only the tail below a confirmed real directory; no candidate parent of
    // these mkdir calls can be a link planted in the checked-out base.
    let mut built = root_real;
    for name in missing { built.push(name); tokio::fs::create_dir(&built).await?; }
    Ok(())
}

/// Box the filesystem recursion so its future stays Send without a runtime dependency.
fn copy_entry<'a>(root: &'a Path, from: &'a Path, to: &'a Path, rel: &'a str, depth: usize, budget: &'a mut (u64, usize), report: &'a mut SeedReport) -> std::pin::Pin<Box<dyn std::future::Future<Output = bool> + Send + 'a>> {
    Box::pin(async move {
        let Ok(meta) = tokio::fs::metadata(from).await else { skip(report, rel.to_string(), "missing"); return false; };
        if meta.is_file() { return copy_file(from, to, rel, meta.len(), budget, report).await; }
        if !meta.is_dir() { skip(report, rel.to_string(), "not a regular file"); return false; }
        if depth > MAX_SEED_DEPTH { skip(report, rel.to_string(), "nested too deep"); return false; }
        if tokio::fs::create_dir_all(to).await.is_err() { skip(report, rel.to_string(), "could not be copied"); return false; }
        let Ok(mut read) = tokio::fs::read_dir(from).await else { skip(report, rel.to_string(), "could not be copied"); return true; };
        let worked = true;
        while let Ok(Some(item)) = read.next_entry().await {
            let name = item.file_name().to_string_lossy().to_string();
            let mut child = item.path();
            let child_rel = format!("{rel}/{name}");
            if item.file_type().await.is_ok_and(|kind| kind.is_symlink()) {
                let Ok(real) = crate::platform::real_path_async(&child).await else { skip(report, child_rel, "missing"); continue; };
                if !is_within(root, &real) { skip(report, child_rel, "outside the project"); continue; }
                child = real;
            }
            copy_entry(root, &child, &to.join(&name), &child_rel, depth + 1, budget, report).await;
        }
        worked
    })
}

async fn copy_file(from: &Path, to: &Path, rel: &str, bytes: u64, budget: &mut (u64, usize), report: &mut SeedReport) -> bool {
    if budget.1 >= MAX_SEED_FILES || budget.0 >= MAX_SEED_BYTES || budget.0 + bytes > MAX_SEED_BYTES { skip(report, rel.to_string(), "over the copy budget"); return false; }
    if tokio::fs::OpenOptions::new().write(true).create_new(true).open(to).await.is_err() { skip(report, rel.to_string(), "could not be copied"); return false; }
    // The file was just exclusively created; copying by path cannot replace existing content.
    match tokio::fs::copy(from, to).await {
        Ok(_) => { budget.0 += bytes; budget.1 += 1; true },
        Err(_) => { skip(report, rel.to_string(), "could not be copied"); false },
    }
}

/// A link is relative to the destination root, so it stays valid if the project moves.
/// Both inputs are canonical before this runs; no path normalization is guessed here.
fn relative_path(from: &Path, to: &Path) -> PathBuf {
    let a: Vec<_> = from.components().collect();
    let b: Vec<_> = to.components().collect();
    let common = a.iter().zip(&b).take_while(|(a, b)| a == b).count();
    let mut path = PathBuf::new();
    for _ in common..a.len() { path.push(".."); }
    for part in &b[common..] { path.push(part.as_os_str()); }
    path
}


#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    struct Repo(PathBuf);
    impl Repo {
        fn new() -> Self {
            let root = std::env::temp_dir().join(format!("awui-worktrees-{}", random_id(8, false)));
            std::fs::create_dir_all(&root).unwrap();
            let git = |args: &[&str]| {
                let out = Command::new("git").current_dir(&root).args(["-c", "user.name=t", "-c", "user.email=t@t"]).args(args).output().unwrap();
                assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
                String::from_utf8_lossy(&out.stdout).trim().to_string()
            };
            git(&["init", "-q"]);
            std::fs::write(root.join("app.ts"), "const a = 1;\n").unwrap();
            git(&["add", "."]);
            git(&["commit", "-qm", "init"]);
            Self(root)
        }
        fn ws(&self) -> WorkspaceInfo { WorkspaceInfo { id: "w".into(), path: self.0.to_string_lossy().to_string(), name: "repo".into(), direnv: None } }
    }
    impl Drop for Repo { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); } }

    #[test]
    fn include_sections_are_exact_and_trailing_slashes_are_removed() {
        assert_eq!(parse_worktree_include("# note\n\n.env\n.vscode/\n[link]\nnode_modules\n[copy]\n.envrc\n"), vec![
            IncludeEntry { path: ".env".into(), link: false }, IncludeEntry { path: ".vscode".into(), link: false }, IncludeEntry { path: "node_modules".into(), link: true }, IncludeEntry { path: ".envrc".into(), link: false },
        ]);
    }

    #[tokio::test]
    async fn create_lists_duplicates_and_rejects_names_and_bad_bases_without_a_tree() {
        let repo = Repo::new();
        let trees = ManagedWorktrees::new(Runner::default());
        for name in ["", "Feature_X", "-lead", "../escape", "/abs", &"a".repeat(65), "prune", "list", "new"] {
            assert!(trees.create(&repo.ws(), name, "HEAD", &[]).await.is_err());
        }
        for base in ["nope-does-not-exist", "../.."] { assert_eq!(trees.create(&repo.ws(), "ok-name", base, &[]).await.unwrap_err().code, "bad_base"); }
        assert!(!repo.0.join(".awui/worktrees").exists());
        let first = trees.create(&repo.ws(), "feature-x", "HEAD", &[]).await.unwrap();
        assert!(first.info.path.starts_with(repo.0.join(".awui/worktrees/feature-x-").to_string_lossy().as_ref()));
        assert_eq!(first.info.branch.len(), "awui/feature-x-".len() + 8);
        assert_eq!(first.info.id.len(), 8);
        assert_eq!(trees.list(&repo.ws()).await.len(), 1);
        assert_eq!(trees.create(&repo.ws(), "feature-x", "HEAD", &[]).await.unwrap_err().code, "name_taken");
        trees.create(&repo.ws(), "other", "HEAD", &[]).await.unwrap();
        assert!(std::fs::read_to_string(Path::new(&first.info.path).join("app.ts")).is_ok());
        assert_eq!(std::fs::read_to_string(repo.0.join(".awui/.gitignore")).unwrap(), "*\n");
    }


    #[tokio::test]
    async fn stale_and_foreign_metadata_is_never_listed_or_used_for_pruning() {
        let repo = Repo::new();
        let trees = ManagedWorktrees::new(Runner::default());
        let kept = trees.create(&repo.ws(), "kept", "HEAD", &[]).await.unwrap();
        let outside = repo.0.join(".awui/worktrees/ghost-x");
        let file = meta_file(&repo.0);
        std::fs::write(&file, serde_json::to_string(&vec![
            serde_json::to_value(&kept.info).unwrap(),
            serde_json::json!({"id":"deadbeef","path":&outside,"branch":"awui/ghost","base":"HEAD","createdAt":1}),
            serde_json::json!({"id":"escapee","path":repo.0.join("..").join("elsewhere"),"branch":"awui/esc","base":"HEAD","createdAt":1}),
            serde_json::json!(null),
        ]).unwrap()).unwrap();
        assert_eq!(trees.list(&repo.ws()).await.len(), 1);
        // A stale in-project directory is forgotten; an outside one never becomes a target.
        trees.prune(&repo.ws(), "deadbeef").await.unwrap();
        assert_eq!(trees.prune(&repo.ws(), "escapee").await.unwrap_err().code, "unknown_id");
    }

    #[tokio::test]
    async fn prune_refuses_dirt_and_archive_refuses_a_different_pr_or_detached_head() {
        let repo = Repo::new();
        let trees = ManagedWorktrees::new(Runner::default());
        let tree = trees.create(&repo.ws(), "work", "HEAD", &[]).await.unwrap();
        std::fs::write(Path::new(&tree.info.path).join("app.ts"), "dirty\n").unwrap();
        assert_eq!(trees.prune(&repo.ws(), &tree.info.id).await.unwrap_err().code, "dirty_tree");
        assert!(Path::new(&tree.info.path).exists());
        let git = |args: &[&str]| { assert!(Command::new("git").current_dir(&tree.info.path).args(["-c", "user.name=t", "-c", "user.email=t@t"]).args(args).status().unwrap().success()); };
        git(&["add", "."]);
        git(&["commit", "-qm", "work"]);
        trees.prune(&repo.ws(), &tree.info.id).await.unwrap();
        assert!(!Path::new(&tree.info.path).exists());
        assert!(trees.list(&repo.ws()).await.is_empty());
        assert_eq!(trees.archive_merged(&repo.ws(), &tree.info.id, 1).await.unwrap_err().code, "unknown_id");
    }

    #[tokio::test]
    async fn seeds_copy_and_link_only_confined_sources_without_overwriting() {
        let repo = Repo::new();
        std::fs::write(repo.0.join(".env"), "secret\n").unwrap();
        std::fs::create_dir(repo.0.join("vendor")).unwrap();
        std::fs::write(repo.0.join("vendor/lib.js"), "export {};\n").unwrap();
        std::fs::write(repo.0.join(".worktreeinclude"), ".env\n[link]\nvendor\n[copy]\nmissing\napp.ts\n../outside\n").unwrap();
        let created = ManagedWorktrees::new(Runner::default()).create(&repo.ws(), "seeded", "HEAD", &[]).await.unwrap();
        assert_eq!(created.seeded.copied, [".env"]);
        assert_eq!(created.seeded.linked, ["vendor"]);
        assert_eq!(created.seeded.skipped.iter().map(|s| (s.path.as_str(), s.reason.as_str())).collect::<Vec<_>>(), [("missing", "missing"), ("app.ts", "already exists"), ("../outside", "outside the project")]);
        assert_eq!(std::fs::read_to_string(Path::new(&created.info.path).join(".env")).unwrap(), "secret\n");
        assert_eq!(std::fs::read_link(Path::new(&created.info.path).join("vendor")).unwrap(), PathBuf::from("../../../vendor"));
    }

    #[tokio::test]
    async fn seeding_never_writes_through_a_symlink_in_the_checked_out_base() {
        let repo = Repo::new();
        let outside = repo.0.parent().unwrap().join(format!("awui-outside-{}", random_id(4, false)));
        std::fs::create_dir(&outside).unwrap();
        let git = |args: &[&str]| { let done = Command::new("git").current_dir(&repo.0).args(["-c","user.name=t","-c","user.email=t@t"]).args(args).output().unwrap(); assert!(done.status.success(), "{:?} {}", args, String::from_utf8_lossy(&done.stderr)); };
        git(&["checkout", "-qb", "evil"]);
        std::os::unix::fs::symlink(&outside, repo.0.join("foo")).unwrap();
        git(&["add", "foo"]);
        git(&["commit", "-qm", "link"]);
        git(&["checkout", "-q", "master"]);
        if repo.0.join("foo").exists() { std::fs::remove_dir_all(repo.0.join("foo")).unwrap(); }
        std::fs::create_dir(repo.0.join("foo")).unwrap_or_else(|e| panic!("root={} foo={:?} error={e}", repo.0.display(), repo.0.join("foo").metadata()));
        std::fs::write(repo.0.join("foo/x"), "inside\n").unwrap();
        std::fs::write(repo.0.join(".worktreeinclude"), "foo/x\n").unwrap();
        let created = ManagedWorktrees::new(Runner::default()).create(&repo.ws(), "through-link", "evil", &[]).await.unwrap();
        assert!(created.seeded.copied.is_empty());
        assert!(created.seeded.skipped.iter().any(|entry| entry.path == "foo/x" && entry.reason == "outside the new tree"));
        assert!(!outside.join("x").exists());
        let _ = std::fs::remove_dir_all(outside);
    }

    #[tokio::test]
    async fn source_symlinks_stay_inside_the_project_and_outside_links_are_skipped() {
        let repo = Repo::new();
        std::fs::write(repo.0.join(".env"), "secret\n").unwrap();
        std::fs::create_dir(repo.0.join("secrets")).unwrap();
        std::fs::write(repo.0.join("secrets/key"), "k\n").unwrap();
        std::os::unix::fs::symlink("..", repo.0.join("up-link")).unwrap();
        std::os::unix::fs::symlink(repo.0.parent().unwrap(), repo.0.join("sibling-link")).unwrap();
        std::os::unix::fs::symlink(repo.0.parent().unwrap(), repo.0.join("secrets/escape")).unwrap();
        std::fs::write(repo.0.join(".worktreeinclude"), "../outside\n/etc/passwd\n.env\nup-link\nsibling-link\nsecrets\n").unwrap();
        let created = ManagedWorktrees::new(Runner::default()).create(&repo.ws(), "confined", "HEAD", &[]).await.unwrap();
        assert_eq!(created.seeded.copied, [".env", "secrets"]);
        assert_eq!(created.seeded.skipped.iter().map(|s| (s.path.as_str(), s.reason.as_str())).collect::<Vec<_>>(), [("../outside", "outside the project"), ("/etc/passwd", "outside the project"), ("up-link", "outside the project"), ("sibling-link", "outside the project"), ("secrets/escape", "outside the project")]);
        assert_eq!(std::fs::read_to_string(Path::new(&created.info.path).join("secrets/key")).unwrap(), "k\n");
        assert!(!Path::new(&created.info.path).join("secrets/escape").exists());
    }

    #[tokio::test]
    async fn byte_and_entry_budgets_bound_seeding() {
        let repo = Repo::new();
        std::fs::write(repo.0.join("big.bin"), vec![0; 21 * 1024 * 1024]).unwrap();
        let mut lines = vec!["big.bin".to_string()];
        for i in 0..51 { std::fs::write(repo.0.join(format!("f{i}.txt")), "12345").unwrap(); lines.push(format!("f{i}.txt")); }
        std::fs::write(repo.0.join(".worktreeinclude"), lines.join("\n")).unwrap();
        let made = ManagedWorktrees::new(Runner::default()).create(&repo.ws(), "bounded", "HEAD", &[]).await.unwrap();
        assert_eq!(made.seeded.copied.len(), 50);
        assert_eq!(made.seeded.copied[0], "f0.txt");
        assert!(made.seeded.skipped.contains(&SkippedEntry { path: "big.bin".into(), reason: "over the copy budget".into() }));
        assert!(made.seeded.skipped.contains(&SkippedEntry { path: "f50.txt".into(), reason: "too many entries".into() }));
    }
}
