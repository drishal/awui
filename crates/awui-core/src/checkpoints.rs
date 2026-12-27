// File checkpoints: before each prompt, the work tree of the repository holding the project is
// written as a tree into a *shadow* repository in the state folder — its own index, the project's
// objects borrowed through `objects/info/alternates`. The project's own `.git` is only read: no
// refs, no index, no objects are written there.
//
// Restoring a turn puts the files back as they were before its prompt, whoever changed them since
// (the agent's edits or its commands), after a preview naming each file. Undoing a restore is the
// same operation with the tree it returned. Every command uses the one hardened git runner.

use crate::project::ProjectError;
use crate::unified_diff::parse_unified;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tokio::sync::OwnedMutexGuard;

/// Past this, the prompt goes without a checkpoint.
pub const SNAPSHOT_WAIT_MS: u64 = 10_000;
/// A comparison lists at most this many files with their lines; the rest are counted.
const COMPARE_FILES: usize = 60;

/// A tree is lowercase hexadecimal, exactly as the request schema accepts it.
fn is_tree(text: &str) -> bool {
    matches!(text.len(), 40 | 64) && text.bytes().all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}

/// One call through the same no-hooks, no-fsmonitor, bound-output git boundary as every other route.
async fn git(args: &[String], cwd: &Path) -> Result<(String, String), String> {
    crate::git::run(Path::new("git"), cwd, args, Default::default()).await
        .map(|out| crate::git::detailed_text(&out))
        .map_err(|error| error.message.trim().to_string())
}

fn failure(message: &str) -> ProjectError {
    ProjectError::new(422, "checkpoint_failed", message)
}

/// The repository holding `cwd`, realpath'd, or `None` outside one.
pub async fn repo_of(cwd: &Path) -> Option<PathBuf> {
    let (top, _) = git(&["rev-parse".into(), "--show-toplevel".into()], cwd).await.ok()?;
    let top = top.trim();
    if top.is_empty() { return None; }
    crate::platform::real_path_async(top).await.ok()
}

/// One shared service: a repository's operations serialize on its shadow index, and its
/// alternates and excludes are refreshed beyond first use, as the reference does.
#[derive(Debug)]
pub struct Checkpoints {
    dir: PathBuf,
    repos: Mutex<std::collections::HashMap<PathBuf, Arc<Repo>>>,
}

#[derive(Debug)]
struct Repo {
    operations: std::sync::Arc<tokio::sync::Mutex<()>>,
    shadow: tokio::sync::OnceCell<PathBuf>,
}

impl Checkpoints {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into(), repos: Mutex::new(Default::default()) }
    }

    /// Where the shadow repositories live.
    pub fn dir(&self) -> PathBuf { self.dir.clone() }

    fn repository(&self, repo: &Path) -> Arc<Repo> {
        let mut repos = self.repos.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        repos.entry(repo.to_path_buf()).or_insert_with(|| Arc::new(Repo { operations: std::sync::Arc::new(tokio::sync::Mutex::new(())), shadow: tokio::sync::OnceCell::new() })).clone()
    }

    async fn operation(&self, repo: &Path) -> (Arc<Repo>, OwnedMutexGuard<()>) {
        let entry = self.repository(repo);
        let guard = entry.operations.clone().lock_owned().await;
        (entry, guard)
    }

    /// Shadow metadata is read on every operation before anything acquires the work queue.
    /// This keeps the shared setup cache without letting a concurrent first write corrupt it.
    async fn shadow(&self, repo: &Path) -> Result<PathBuf, ProjectError> {
        let entry = self.repository(repo);
        let _prepared = entry.shadow.get_or_try_init(|| async {
            let dir = self.dir.join(format!("{}.git", &sha256_hex(&repo.to_string_lossy())[..16]));
            if !tokio::fs::try_exists(dir.join("HEAD")).await.unwrap_or(false) {
                tokio::fs::create_dir_all(&self.dir).await.map_err(|error| failure(&error.to_string()))?;
                crate::state::set_dir_private(&self.dir).await;
                git(&["init".into(), "--quiet".into(), "--bare".into(), dir.to_string_lossy().into_owned()], &self.dir).await.map_err(|error| failure(&error))?;
                tokio::fs::write(dir.join("awui-worktree"), format!("{}\n", repo.display())).await.map_err(|error| failure(&error.to_string()))?;
            }
            Ok(dir)
        }).await?.clone();
        let (common, _) = git(&["rev-parse".into(), "--path-format=absolute".into(), "--git-common-dir".into()], repo).await.map_err(|error| failure(&error))?;
        let common = PathBuf::from(common.trim());
        tokio::fs::create_dir_all(_prepared.join("objects/info")).await.map_err(|error| failure(&error.to_string()))?;
        tokio::fs::write(_prepared.join("objects/info/alternates"), format!("{}\n", common.join("objects").display())).await.map_err(|error| failure(&error.to_string()))?;
        // The project's own ignore rules beyond .gitignore also belong in the shadow index.
        let exclude = tokio::fs::read_to_string(common.join("info/exclude")).await.unwrap_or_default();
        tokio::fs::create_dir_all(_prepared.join("info")).await.map_err(|error| failure(&error.to_string()))?;
        tokio::fs::write(_prepared.join("info/exclude"), exclude).await.map_err(|error| failure(&error.to_string()))?;
        Ok(_prepared)
    }

    /// Git against the shadow repository with the project's work tree.
    async fn run(&self, repo: &Path, shadow: &Path, args: &[String]) -> Result<String, ProjectError> {
        let mut all = vec![format!("--git-dir={}", shadow.display()), format!("--work-tree={}", repo.display())];
        all.extend_from_slice(args);
        git(&all, repo).await.map(|(out, _)| out).map_err(|error| failure(&error))
    }

    async fn snapshot_locked(&self, repo: &Path, shadow: &Path) -> Result<String, ProjectError> {
        let result = self.run(repo, shadow, &["add".into(), "--all".into(), "--ignore-errors".into(), "--".into(), ".".into()]).await;
        // --ignore-errors reports an unreadable path on stderr without making the other paths fail.
        if let Err(error) = result
            && !error.message.contains("error: ") && !error.message.contains("warning: ")
        { return Err(error); }
        self.run(repo, shadow, &["write-tree".into()]).await.map(|out| out.trim().to_string())
    }

    /// The work tree as a tree object in the shadow repository.
    pub async fn snapshot(&self, repo: &Path) -> Result<String, ProjectError> {
        let shadow = self.shadow(repo).await?;
        let (_, _operation) = self.operation(repo).await;
        self.snapshot_locked(repo, &shadow).await
    }

    async fn preview_locked(&self, repo: &Path, shadow: &Path, then: &str) -> Result<(String, Vec<Value>), ProjectError> {
        let now = self.snapshot_locked(repo, shadow).await?;
        let out = self.run(repo, shadow, &["diff-tree".into(), "-r".into(), "-z".into(), "--no-renames".into(), "--name-status".into(), then.into(), now.clone()]).await?;
        let mut parts = out.split('\0').filter(|part| !part.is_empty());
        let mut files = Vec::new();
        while let (Some(kind), Some(path)) = (parts.next(), parts.next()) {
            let change = match kind.chars().next() {
                Some('M' | 'T') => Some("restore"),
                Some('A') => Some("delete"),
                Some('D') => Some("recreate"),
                _ => None,
            };
            if let Some(change) = change { files.push(json!({ "path": path, "change": change })); }
        }
        Ok((now, files))
    }

    /// What restoring `then` over the files as they are now would do, file by file.
    pub async fn preview(&self, repo: &Path, then: &str) -> Result<(String, Vec<Value>), ProjectError> {
        if !is_tree(then) { return Err(failure("Not a checkpoint")); }
        let shadow = self.shadow(repo).await?;
        let (_, _operation) = self.operation(repo).await;
        self.preview_locked(repo, &shadow, then).await
    }

    /// Every file that differs between two trees, each with its lines (bounded), in path order.
    pub async fn compare(&self, repo: &Path, from: &str, to: &str) -> Result<Value, ProjectError> {
        if !is_tree(from) || !is_tree(to) { return Err(failure("Not a checkpoint")); }
        let shadow = self.shadow(repo).await?;
        let (_, _operation) = self.operation(repo).await;
        let out = self.run(repo, &shadow, &["diff-tree".into(), "-r".into(), "-z".into(), "--no-renames".into(), "--name-status".into(), from.into(), to.into()]).await?;
        let mut parts = out.split('\0').filter(|part| !part.is_empty());
        let mut listed = Vec::new();
        while let (Some(kind), Some(path)) = (parts.next(), parts.next()) {
            let change = match kind.chars().next() {
                Some('A') => Some("added"),
                Some('D') => Some("deleted"),
                Some('M' | 'T') => Some("modified"),
                _ => None,
            };
            if let Some(change) = change { listed.push((path.to_string(), change)); }
        }
        let mut files = Vec::new();
        for (path, change) in listed.iter().take(COMPARE_FILES) {
            let patch = self.run(repo, &shadow, &["--literal-pathspecs".into(), "diff-tree".into(), "-p".into(), "--no-color".into(), "--no-ext-diff".into(), from.into(), to.into(), "--".into(), path.clone()]).await.unwrap_or_default();
            let mut row = json!({ "path": path, "change": change });
            match parse_unified(&patch) {
                Some(diff) => row["diff"] = diff,
                None => {
                    row["diff"] = Value::Null;
                    row["note"] = json!(if patch.lines().any(|line| line.starts_with("Binary files ")) { "Binary file" } else { "No line changes (its mode only)" });
                }
            }
            files.push(row);
        }
        Ok(json!({ "files": files, "more": listed.len().saturating_sub(COMPARE_FILES) }))
    }

    /// Put `paths` back as they were in `then`; files that did not exist then are deleted.
    /// Answers the tree from just before, so a restore can be undone.
    pub async fn restore(&self, repo: &Path, then: &str, paths: &[String]) -> Result<Value, ProjectError> {
        if !is_tree(then) { return Err(failure("Not a checkpoint")); }
        let shadow = self.shadow(repo).await?;
        let (_, _operation) = self.operation(repo).await;
        let (now, files) = self.preview_locked(repo, &shadow, then).await?;
        let chosen: Vec<Value> = files.into_iter().filter(|file| file.get("path").and_then(Value::as_str).is_some_and(|path| paths.iter().any(|want| want == path))).collect();
        let back: Vec<String> = chosen.iter().filter(|file| file.get("change").and_then(Value::as_str) != Some("delete")).filter_map(|file| file.get("path").and_then(Value::as_str).map(str::to_string)).collect();
        if !back.is_empty() {
            let list = format!("{}\0", back.join("\0")).into_bytes();
            let mut args = vec![format!("--git-dir={}", shadow.display()), format!("--work-tree={}", repo.display())];
            args.extend(["--literal-pathspecs".into(), "checkout".into(), then.into(), "--pathspec-from-file=-".into(), "--pathspec-file-nul".into()]);
            crate::git::run(Path::new("git"), repo, &args, crate::git::Options { input: Some(list), ..Default::default() }).await.map_err(|error| failure(&error.message))?;
        }
        // A file that did not exist then is gone now — but only inside the repository.
        for file in chosen.iter().filter(|file| file.get("change").and_then(Value::as_str) == Some("delete")) {
            let Some(path) = file.get("path").and_then(Value::as_str) else { continue };
            let target = repo.join(path);
            if target.starts_with(repo) { let _ = tokio::fs::remove_file(target).await; }
        }
        Ok(json!({ "files": chosen, "undo": now }))
    }
}

/// A SHA-256 as lowercase hex, so a work tree's shadow directory name is stable across restarts.
fn sha256_hex(text: &str) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(text.as_bytes());
    hasher.finalize().iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn git_command(repo: &Path, args: &[&str]) -> Result<(), String> {
        git(&args.iter().map(|arg| (*arg).to_string()).collect::<Vec<_>>(), repo).await.map(|_| ())
    }

    /// The ref names under the project's own `refs` folder, so a test can prove nothing wrote one.
    async fn refs_of(repo: &Path) -> Vec<String> {
        let mut names = Vec::new();
        let mut stack = vec![repo.join(".git/refs")];
        while let Some(dir) = stack.pop() {
            let Ok(mut entries) = tokio::fs::read_dir(&dir).await else { continue };
            while let Ok(Some(entry)) = entries.next_entry().await {
                let path = entry.path();
                if path.is_dir() {
                    stack.push(path);
                } else {
                    names.push(path.display().to_string());
                }
            }
        }
        names.sort();
        names
    }

    /// A scratch directory that removes itself: the project and the shadows folder inside it.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new() -> Self {
            let dir = std::env::temp_dir().join(format!("awui-cp-{}-{}", std::process::id(), rand::random::<u64>()));
            std::fs::create_dir_all(dir.join("project")).expect("a scratch dir");
            Self(dir)
        }

        fn project(&self) -> PathBuf {
            self.0.join("project")
        }

        fn state(&self) -> PathBuf {
            // A sibling, never inside the work tree: a snapshot would otherwise capture the
            // shadow repository's own files.
            self.0.join("state")
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// A scratch repository with one committed file, and the shadows folder beside it.
    async fn scratch() -> (Scratch, PathBuf) {
        let scratch = Scratch::new();
        let repo = scratch.project();
        let repo = repo.as_path();
        git_command(repo, &["init", "--quiet"]).await.expect("git init");
        git_command(repo, &["config", "user.email", "test@example.com"]).await.unwrap();
        git_command(repo, &["config", "user.name", "Test"]).await.unwrap();
        tokio::fs::write(repo.join("a.txt"), "one\n").await.unwrap();
        git_command(repo, &["add", "--all"]).await.expect("add");
        git_command(repo, &["commit", "-qm", "first"]).await.expect("commit");
        let root = crate::platform::real_path_async(repo).await.expect("realpath");
        (scratch, root)
    }

    #[tokio::test]
    async fn a_snapshot_captures_the_work_tree_and_the_preview_names_what_would_change() {
        let (scratch, root) = scratch().await;
        let repo = scratch.project();
        let repo = repo.as_path();
        let checkpoints = Checkpoints::new(scratch.state());
        let before = checkpoints.snapshot(&root).await.expect("a tree");
        assert!(is_tree(&before));
        // A change after the snapshot is what a restore would put back.
        tokio::fs::write(repo.join("a.txt"), "two\n").await.unwrap();
        tokio::fs::write(repo.join("new.txt"), "hello\n").await.unwrap();
        let (_now, files) = checkpoints.preview(&root, &before).await.expect("a preview");
        let changes: Vec<(String, String)> = files
            .iter()
            .map(|f| {
                (
                    f["path"].as_str().unwrap().to_string(),
                    f["change"].as_str().unwrap().to_string(),
                )
            })
            .collect();
        assert!(changes.contains(&("a.txt".to_string(), "restore".to_string())) || changes.contains(&("a.txt".to_string(), "recreate".to_string())));
        assert_eq!(changes.iter().find(|(p, _)| p == "new.txt").map(|(_, c)| c.as_str()), Some("delete"));
    }

    #[tokio::test]
    async fn a_restore_puts_the_file_back_and_answers_the_tree_to_undo_with() {
        let (scratch, root) = scratch().await;
        let repo = scratch.project();
        let repo = repo.as_path();
        let checkpoints = Checkpoints::new(scratch.state());
        let before = checkpoints.snapshot(&root).await.expect("a tree");
        tokio::fs::write(repo.join("a.txt"), "changed\n").await.unwrap();
        let restored = checkpoints.restore(&root, &before, &["a.txt".to_string()]).await.expect("a restore");
        assert_eq!(tokio::fs::read_to_string(repo.join("a.txt")).await.unwrap(), "one\n");
        // The tree from just before puts the change back.
        let undo = restored["undo"].as_str().unwrap().to_string();
        assert!(is_tree(&undo));
        checkpoints.restore(&root, &undo, &["a.txt".to_string()]).await.expect("an undo");
        assert_eq!(tokio::fs::read_to_string(repo.join("a.txt")).await.unwrap(), "changed\n");
    }

    #[tokio::test]
    async fn a_file_that_did_not_exist_then_is_deleted_not_recreated() {
        let (scratch, root) = scratch().await;
        let repo = scratch.project();
        let repo = repo.as_path();
        let checkpoints = Checkpoints::new(scratch.state());
        let before = checkpoints.snapshot(&root).await.expect("a tree");
        tokio::fs::write(repo.join("added.txt"), "new\n").await.unwrap();
        let _ = checkpoints.restore(&root, &before, &["added.txt".to_string()]).await.expect("a restore");
        assert!(!tokio::fs::try_exists(repo.join("added.txt")).await.unwrap());
        // The tracked file is untouched.
        assert_eq!(tokio::fs::read_to_string(repo.join("a.txt")).await.unwrap(), "one\n");
    }

    #[tokio::test]
    async fn a_comparison_states_each_changed_file_with_its_lines() {
        let (scratch, root) = scratch().await;
        let repo = scratch.project();
        let repo = repo.as_path();
        let checkpoints = Checkpoints::new(scratch.state());
        let from = checkpoints.snapshot(&root).await.expect("a tree");
        tokio::fs::write(repo.join("a.txt"), "two\n").await.unwrap();
        let to = checkpoints.snapshot(&root).await.expect("a tree");
        let comparison = checkpoints.compare(&root, &from, &to).await.expect("a comparison");
        let files = comparison["files"].as_array().unwrap();
        assert_eq!(files.len(), 1);
        assert_eq!(files[0]["path"], json!("a.txt"));
        assert_eq!(files[0]["change"], json!("modified"));
        assert_eq!(files[0]["diff"]["added"], json!(1));
        assert_eq!(comparison["more"], json!(0));
    }

    #[tokio::test]
    async fn the_projects_own_git_is_only_read() {
        let (scratch, root) = scratch().await;
        let repo = scratch.project();
        let repo = repo.as_path();
        let checkpoints = Checkpoints::new(scratch.state());
        let refs_before = refs_of(repo).await;
        let head_before = tokio::fs::read_to_string(repo.join(".git/HEAD")).await.unwrap();
        let tree = checkpoints.snapshot(&root).await.expect("a tree");
        tokio::fs::write(repo.join("a.txt"), "three\n").await.unwrap();
        let _ = checkpoints.restore(&root, &tree, &["a.txt".to_string()]).await.expect("a restore");
        let refs_after = refs_of(repo).await;
        assert_eq!(refs_before, refs_after, "no ref is written in the project's own repository");
        assert_eq!(head_before, tokio::fs::read_to_string(repo.join(".git/HEAD")).await.unwrap());
    }

    #[tokio::test]
    async fn a_tree_that_is_not_a_tree_is_refused() {
        let (scratch, root) = scratch().await;
        let checkpoints = Checkpoints::new(scratch.state());
        assert!(checkpoints.preview(&root, "not-a-tree").await.is_err());
        assert!(checkpoints.compare(&root, "abc", "def").await.is_err());
    }
}
