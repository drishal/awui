//! Git bundles for continuing work on another computer.
//!
//! A snapshot uses a private temporary index: the caller's index, HEAD, and worktree never move.
//! Every git invocation goes through [`crate::git`], so hooks, ambient `GIT_*`, and shell parsing
//! cannot redirect a handoff. Landing accepts only the one handoff ref this protocol creates.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use sha2::Digest as _;

use crate::git::{self, Options};
const HANDOFF_GIT: [&str; 4] = ["-c", "protocol.allow=never", "-c", "protocol.file.allow=always"];

pub const MAX_BUNDLE_BYTES: u64 = 256 * 1024 * 1024;
pub const DEFAULT_KEEP_MS: i64 = 7 * 24 * 60 * 60 * 1_000;
pub const MAX_TREES_PER_COMPUTER: usize = 10;
const MAX_RECORDS: usize = 4_096;

#[derive(Debug)]
pub struct Error { pub message: String }
impl Error { fn new(message: impl Into<String>) -> Self { Self { message: message.into() } } }
impl std::fmt::Display for Error { fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { f.write_str(&self.message) } }
impl std::error::Error for Error {}
impl From<git::Error> for Error { fn from(error: git::Error) -> Self { Self::new(error.message) } }
impl From<std::io::Error> for Error { fn from(error: std::io::Error) -> Self { Self::new(error.to_string()) } }

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot { pub id: String, pub reference: String, pub commit: String, pub head: String }

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bundle { pub file: PathBuf, pub size: u64, pub sha256: String }

// Kept private: ids are opaque on the link, but git ref grammar limits their spelling here.
fn handoff_id() -> String { format!("ho_{}", rand::random::<[u8; 8]>().iter().map(|byte| format!("{byte:02x}")).collect::<String>()) }
fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.bytes().all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'_' | b'-'))
}
fn valid_hash(hash: &str, length: usize) -> bool { hash.len() == length && hash.bytes().all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)) }
fn strings(args: &[&str]) -> Vec<String> { args.iter().map(|arg| (*arg).to_string()).collect() }
async fn run(cwd: &Path, args: &[&str], timeout: Duration) -> Result<String> {
    let args = HANDOFF_GIT.iter().copied().chain(args.iter().copied()).collect::<Vec<_>>();
    Ok(git::text(&git::run(Path::new("git"), cwd, &strings(&args), Options { timeout, ..Default::default() }).await?).trim().to_string())
}
async fn run_at(cwd: &Path, args: &[String], index: Option<&Path>, timeout: Duration) -> Result<String> {
    let args = HANDOFF_GIT.into_iter().map(str::to_string).chain(args.iter().cloned()).collect::<Vec<_>>();
    Ok(git::text(&git::run(Path::new("git"), cwd, &args, Options { timeout, index_file: index.map(Path::to_path_buf), ..Default::default() }).await?).trim().to_string())
}

pub async fn repository_root(cwd: &Path) -> Result<PathBuf> {
    let root = run(cwd, &["rev-parse", "--show-toplevel"], Duration::from_secs(30)).await?;
    if root.is_empty() { return Err(Error::new("this workspace is not a git work tree")); }
    // git writes `C:/project` on Windows. A folder's id is a hash of its path as text, so it has to be spelled the
    // way the rest of awui spells it or the other computer looks for a folder nobody has.
    Ok(crate::platform::real_path_async(root).await?)
}

/// Record dirty and untracked files, respecting .gitignore, with no change to the user's own staging state.
pub async fn snapshot(cwd: &Path, scratch_parent: &Path) -> Result<Snapshot> {
    let head = run(cwd, &["rev-parse", "--verify", "HEAD"], Duration::from_secs(30)).await.map_err(|_| Error::new("this workspace has no commits yet, so its working tree cannot be continued elsewhere"))?;
    if !valid_hash(&head, 40) { return Err(Error::new("the workspace has no readable HEAD")); }
    let scratch = Scratch::new(scratch_parent, ".awui-handoff-index-").await?;
    let index = scratch.path.join("index");
    run_at(cwd, &strings(&["add", "--all", "--", "."]), Some(&index), Duration::from_secs(120)).await?;
    let tree = run_at(cwd, &strings(&["write-tree"]), Some(&index), Duration::from_secs(120)).await?;
    if !valid_hash(&tree, 40) { return Err(Error::new("git write-tree produced no tree")); }
    let id = handoff_id();
    let message = format!("awui handoff {id}");
    // git refuses to commit where nobody has set a name and email (a fresh Windows install). This commit is awui's
    // own and never lands on a branch, so there it is signed as awui; a person's own identity is used when set.
    let named = run(cwd, &["var", "GIT_AUTHOR_IDENT"], Duration::from_secs(30)).await.is_ok() && run(cwd, &["var", "GIT_COMMITTER_IDENT"], Duration::from_secs(30)).await.is_ok();
    let identity: &[&str] = if named { &[] } else { &["-c", "user.name=awui", "-c", "user.email=awui@localhost"] };
    let commit = run(cwd, &[identity, &["commit-tree", &tree, "-p", &head, "-m", &message]].concat(), Duration::from_secs(120)).await?;
    if !valid_hash(&commit, 40) { return Err(Error::new("git commit-tree produced no commit")); }
    let reference = format!("refs/awui/handoff/{id}");
    run(cwd, &["update-ref", &reference, &commit], Duration::from_secs(30)).await?;
    Ok(Snapshot { id, reference, commit, head })
}

pub async fn sha256(file: &Path) -> Result<String> {
    use tokio::io::AsyncReadExt as _;
    let mut file = tokio::fs::File::open(file).await?;
    let mut digest = sha2::Sha256::new();
    let mut chunk = [0u8; 64 * 1024];
    loop {
        let read = file.read(&mut chunk).await?;
        if read == 0 { break; }
        digest.update(&chunk[..read]);
    }
    Ok(digest.finalize().iter().map(|byte| format!("{byte:02x}")).collect())
}

pub async fn verify(cwd: &Path, file: &Path) -> Result<()> {
    let path = file.to_string_lossy().into_owned();
    let args = ["-c", "protocol.allow=never", "-c", "protocol.file.allow=always", "bundle", "verify", &path];
    // Existing object databases satisfy thin prerequisites; bundles produced here are self-contained.
    run(cwd, &args, Duration::from_secs(300)).await?;
    Ok(())
}

pub async fn create(cwd: &Path, snapshot: &Snapshot, out_dir: &Path, cap: u64) -> Result<Bundle> {
    tokio::fs::create_dir_all(out_dir).await?;
    crate::state::set_dir_private(out_dir).await;
    let file = out_dir.join(format!("{}.bundle", snapshot.id));
    let path = file.to_string_lossy().into_owned();
    run(cwd, &["bundle", "create", &path, "HEAD", &snapshot.reference], Duration::from_secs(300)).await?;
    crate::state::set_file_private(&file).await;
    let size = tokio::fs::metadata(&file).await?.len();
    if size > cap {
        let _ = tokio::fs::remove_file(&file).await;
        return Err(Error::new(format!("the handoff bundle is {size} bytes, over the {cap} byte cap; commit or prune the repository and continue again")));
    }
    let sha256 = sha256(&file).await?;
    Ok(Bundle { file, size, sha256 })
}

/// The only ref an incoming continue-on bundle may introduce.
pub async fn handoff_reference(cwd: &Path, file: &Path) -> Result<String> {
    let path = file.to_string_lossy().into_owned();
    let heads = run(cwd, &["bundle", "list-heads", &path], Duration::from_secs(120)).await?;
    let references = heads.lines().filter_map(|line| line.split_whitespace().nth(1)).filter(|reference| *reference != "HEAD").collect::<Vec<_>>();
    let [reference] = references.as_slice() else { return Err(Error::new("the bundle does not carry exactly one handoff ref")); };
    let Some(id) = reference.strip_prefix("refs/awui/handoff/") else { return Err(Error::new("the bundle carries a ref outside the handoff namespace")); };
    if !valid_id(id) { return Err(Error::new("the bundle's handoff id is invalid")); }
    Ok((*reference).to_string())
}

pub async fn fetch_handoff(cwd: &Path, file: &Path, reference: &str) -> Result<()> {
    if reference.strip_prefix("refs/awui/handoff/").is_none_or(|id| !valid_id(id)) { return Err(Error::new("invalid handoff ref")); }
    let path = file.to_string_lossy().into_owned();
    run(cwd, &["-c", "protocol.allow=never", "-c", "protocol.file.allow=always", "fetch", &path, &format!("{reference}:{reference}")], Duration::from_secs(300)).await?;
    Ok(())
}

/// Fetch into one read-only-to-the-worktree ref. No checkout, merge, or branch update occurs.
pub async fn fetch_return(cwd: &Path, file: &Path, computer: &str, head: &str) -> Result<String> {
    if computer.is_empty() || !computer.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.')) {
        return Err(Error::new("invalid linked-computer ref segment"));
    }
    let short = &head[..head.len().min(12)];
    if !(6..=12).contains(&short.len()) || !valid_hash(short, short.len()) { return Err(Error::new("the export carried no readable HEAD")); }
    verify(cwd, file).await?;
    let reference = format!("refs/awui/from/{computer}/{short}");
    let path = file.to_string_lossy().into_owned();
    run(cwd, &["-c", "protocol.allow=never", "-c", "protocol.file.allow=always", "fetch", &path, &format!("HEAD:{reference}")], Duration::from_secs(300)).await?;
    Ok(reference)
}

/// Receive only after size and sha256 are checked. The temporary part file is always reaped.
pub async fn receive_handoff(repo: &Path, part: &Path) -> Result<(PathBuf, String)> {
    verify(repo, part).await?;
    let reference = handoff_reference(repo, part).await?;
    fetch_handoff(repo, part, &reference).await?;
    let id = reference.strip_prefix("refs/awui/handoff/").expect("validated handoff reference");
    let worktree = repo.join(".awui").join("worktrees").join(format!("continue-{id}"));
    if tokio::fs::symlink_metadata(&worktree).await.is_ok() { return Err(Error::new("the continue-on worktree already exists")); }
    let root = worktree.parent().ok_or_else(|| Error::new("invalid worktree location"))?;
    tokio::fs::create_dir_all(root).await?;
    crate::state::set_dir_private(root).await;
    let location = worktree.to_string_lossy().into_owned();
    run(repo, &["worktree", "add", &location, &reference, "--detach"], Duration::from_secs(120)).await.map_err(|error| Error::new(format!("the handoff could not land: {error}")))?;
    Ok((worktree, reference))
}

pub async fn head(worktree: &Path) -> Result<String> {
    let head = run(worktree, &["rev-parse", "--verify", "HEAD"], Duration::from_secs(30)).await?;
    if !valid_hash(&head, 40) { return Err(Error::new("the worktree has no readable HEAD")); }
    Ok(head)
}

pub async fn create_export(worktree: &Path, out_dir: &Path, cap: u64) -> Result<Bundle> {
    let head = run(worktree, &["rev-parse", "--verify", "HEAD"], Duration::from_secs(30)).await.map_err(|_| Error::new("the requested worktree has no commits to export"))?;
    if !valid_hash(&head, 40) { return Err(Error::new("the worktree has no readable HEAD")); }
    tokio::fs::create_dir_all(out_dir).await?;
    crate::state::set_dir_private(out_dir).await;
    let file = out_dir.join(format!("{}.export", handoff_id()));
    let path = file.to_string_lossy().into_owned();
    run(worktree, &["bundle", "create", &path, "HEAD"], Duration::from_secs(300)).await?;
    crate::state::set_file_private(&file).await;
    let size = tokio::fs::metadata(&file).await?.len();
    if size > cap {
        let _ = tokio::fs::remove_file(&file).await;
        return Err(Error::new(format!("the worktree's bundle is {size} bytes, over the {cap} byte cap")));
    }
    let sha256 = sha256(&file).await?;
    Ok(Bundle { file, size, sha256 })
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Record { pub id: String, pub computer: String, pub repo: PathBuf, pub worktree: PathBuf, pub reference: String, pub created_at: i64 }
#[derive(Debug, Serialize, Deserialize)]
struct Records { v: u32, handoffs: Vec<Record> }

/// Validate persisted bookkeeping before a sweep can name any directory or git ref.
fn valid_record(record: &Record) -> bool {
    valid_id(&record.id) && !record.computer.is_empty() && record.repo.is_absolute() && record.created_at >= 0
        && record.reference == format!("refs/awui/handoff/{}", record.id)
        && record.worktree == record.repo.join(".awui/worktrees").join(format!("continue-{}", record.id))
}

pub async fn read_records(file: &Path) -> Result<Vec<Record>> {
    let text = match tokio::fs::read_to_string(file).await { Ok(text) => text, Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()), Err(error) => return Err(error.into()) };
    let records: Records = serde_json::from_str(&text).map_err(|_| Error::new("the handoff records are not readable JSON"))?;
    if records.v != 1 { return Err(Error::new("the handoff records have an unsupported version")); }
    records.handoffs.into_iter().filter(|record| {
        valid_record(record)
    }).collect::<Vec<_>>().pipe(Ok)
}

pub async fn write_records(file: &Path, mut records: Vec<Record>) -> Result<()> {
    records.retain(valid_record);
    if records.len() > MAX_RECORDS { records = records.split_off(records.len() - MAX_RECORDS); }
    crate::state::write_json(file, &Records { v: 1, handoffs: records }).await?;
    crate::state::set_file_private(file).await;
    Ok(())
}

trait Pipe: Sized { fn pipe<T>(self, f: impl FnOnce(Self) -> T) -> T { f(self) } }
impl<T> Pipe for T {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kept { Young, Dirty, Ahead, RefMissing, Refused }
#[derive(Debug, Default)]
pub struct Sweep { pub removed: Vec<Record>, pub kept: Vec<(Record, Kept)>, pub forgotten: Vec<Record> }

/// A sweep keeps any tree that is young, dirty, ahead of its original ref, or not safely readable.
pub async fn sweep(file: &Path, now: i64, keep_ms: i64, repo: Option<&Path>, dry_run: bool) -> Result<Sweep> {
    let records = read_records(file).await?;
    let mut answer = Sweep::default();
    let mut remaining = records.clone();
    let mut repos = Vec::new();
    for record in records {
        if repo.is_some_and(|repo| repo != record.repo) { continue; }
        remaining.retain(|entry| entry.id != record.id);
        if !tokio::fs::try_exists(&record.repo).await.unwrap_or(false) {
            answer.forgotten.push(record);
            continue;
        }
        repos.push(record.repo.clone());
        if !tokio::fs::try_exists(&record.worktree).await.unwrap_or(false) {
            if !dry_run { let _ = run(&record.repo, &["update-ref", "-d", &record.reference], Duration::from_secs(60)).await; }
            answer.forgotten.push(record);
            continue;
        }
        remaining.push(record.clone());
        if now.saturating_sub(record.created_at) < keep_ms {
            answer.kept.push((record, Kept::Young));
            continue;
        }
        let status = run(&record.worktree, &["status", "--porcelain"], Duration::from_secs(60)).await;
        match status {
            Err(_) => { answer.kept.push((record, Kept::Refused)); continue; }
            Ok(status) if !status.trim().is_empty() => { answer.kept.push((record, Kept::Dirty)); continue; }
            _ => {}
        }
        let reference = run(&record.repo, &["rev-parse", "--verify", &record.reference], Duration::from_secs(60)).await.unwrap_or_default();
        if reference.is_empty() { answer.kept.push((record, Kept::RefMissing)); continue; }
        let head = run(&record.worktree, &["rev-parse", "--verify", "HEAD"], Duration::from_secs(60)).await.unwrap_or_default();
        if head != reference { answer.kept.push((record, Kept::Ahead)); continue; }
        if dry_run { answer.removed.push(record); continue; }
        let tree = record.worktree.to_string_lossy().into_owned();
        if run(&record.repo, &["worktree", "remove", &tree], Duration::from_secs(120)).await.is_err() {
            answer.kept.push((record, Kept::Refused));
            continue;
        }
        let _ = run(&record.repo, &["update-ref", "-d", &record.reference], Duration::from_secs(60)).await;
        remaining.retain(|entry| entry.id != record.id);
        answer.removed.push(record);
    }
    if !dry_run {
        write_records(file, remaining).await?;
        repos.sort(); repos.dedup();
        for repo in repos { let _ = run(&repo, &["worktree", "prune", "--expire", "now"], Duration::from_secs(60)).await; }
    }
    Ok(answer)
}

pub async fn live_count(file: &Path, computer: &str, repo: &Path) -> usize {
    let Ok(records) = read_records(file).await else { return 0 };
    let mut count = 0;
    for record in records.into_iter().filter(|record| record.computer == computer && record.repo == repo) {
        if tokio::fs::symlink_metadata(record.worktree).await.is_ok() { count += 1; }
    }
    count
}

struct Scratch { path: PathBuf }
impl Scratch {
    async fn new(parent: &Path, prefix: &str) -> Result<Self> {
        tokio::fs::create_dir_all(parent).await?;
        crate::state::set_dir_private(parent).await;
        for _ in 0..16 {
            let path = parent.join(format!("{prefix}{}", rand::random::<u64>()));
            match tokio::fs::create_dir(&path).await {
                Ok(()) => { crate::state::set_dir_private(&path).await; return Ok(Self { path }); }
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(error.into()),
            }
        }
        Err(Error::new("could not create private handoff scratch space"))
    }
}
impl Drop for Scratch { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.path); } }

#[cfg(test)]
mod tests {
    use super::*;

    struct Temp(PathBuf);
    impl Temp { fn new(name: &str) -> Self { let path = std::env::temp_dir().join(format!("awui-bundle-{name}-{}", rand::random::<u64>())); std::fs::create_dir_all(&path).unwrap(); Self(path) } }
    impl Drop for Temp { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); } }
    async fn git(repo: &Path, args: &[&str]) -> String { run(repo, args, Duration::from_secs(30)).await.unwrap() }
    async fn content(repo: &Path, args: &[&str]) -> String {
        let args = args.iter().map(|arg|(*arg).to_string()).collect::<Vec<_>>();
        String::from_utf8(crate::git::run(Path::new("git"), repo, &args, crate::git::Options::default()).await.unwrap().stdout).unwrap()
    }
    async fn make_repo(path: &Path) {
        std::fs::create_dir_all(path).unwrap();
        git(Path::new("/"), &["init", "-q", &path.to_string_lossy()]).await;
        git(path, &["config", "user.email", "tests@awui"]).await;
        git(path, &["config", "user.name", "awui tests"]).await;
        std::fs::write(path.join("base.txt"), "base\n").unwrap();
        git(path, &["add", "--all", "--", "."]).await;
        git(path, &["commit", "-qm", "base"]).await;
    }

    #[tokio::test]
    async fn a_snapshot_carries_untracked_work_without_moving_the_index_or_head() {
        let dir = Temp::new("snapshot"); let repo = dir.0.join("repo"); make_repo(&repo).await;
        std::fs::write(repo.join("base.txt"), "edited\n").unwrap();
        std::fs::write(repo.join("new.txt"), "untracked\n").unwrap();
        std::fs::write(repo.join("ignored.bin"), "ignored\n").unwrap();
        std::fs::write(repo.join(".gitignore"), "ignored.bin\n").unwrap();
        let before = git(&repo, &["status", "--porcelain"]).await;
        let head = git(&repo, &["rev-parse", "HEAD"]).await;
        let index = std::fs::read(repo.join(".git/index")).unwrap();
        let snapshot = snapshot(&repo, &dir.0.join("state")).await.unwrap();
        assert_eq!(git(&repo, &["status", "--porcelain"]).await, before);
        assert_eq!(git(&repo, &["rev-parse", "HEAD"]).await, head);
        assert_eq!(std::fs::read(repo.join(".git/index")).unwrap(), index);
        assert_eq!(content(&repo, &["show", &format!("{}:new.txt", snapshot.reference)]).await, "untracked\n");
        assert_eq!(content(&repo, &["show", &format!("{}:base.txt", snapshot.reference)]).await, "edited\n");
        assert!(run(&repo, &["show", &format!("{}:ignored.bin", snapshot.reference)], Duration::from_secs(30)).await.is_err());
    }

    #[tokio::test]
    async fn a_snapshot_needs_no_git_identity_and_keeps_one_that_is_set() {
        let dir = Temp::new("identity"); let repo = dir.0.join("repo"); make_repo(&repo).await;
        let own = snapshot(&repo, &dir.0.join("state")).await.unwrap();
        assert_eq!(git(&repo, &["show", "-s", "--format=%an <%ae>", &own.commit]).await, "awui tests <tests@awui>");
        // An empty name is refused exactly as a missing one is, whatever the machine's own config says.
        git(&repo, &["config", "user.name", ""]).await;
        let nobody = snapshot(&repo, &dir.0.join("state")).await.unwrap();
        assert_eq!(git(&repo, &["show", "-s", "--format=%an <%ae>", &nobody.commit]).await, "awui <awui@localhost>");
    }

    #[tokio::test]
    async fn the_bundle_cap_leaves_no_bundle_behind() {
        let dir = Temp::new("cap"); let repo = dir.0.join("repo"); make_repo(&repo).await;
        let snapshot = snapshot(&repo, &dir.0.join("state")).await.unwrap();
        assert!(create(&repo, &snapshot, &dir.0.join("out"), 32).await.is_err());
        assert!(!tokio::fs::try_exists(dir.0.join("out").join(format!("{}.bundle", snapshot.id))).await.unwrap());
    }
}
