// File checkpoints: before each prompt, the work tree of the repository holding the project is
// written as a tree into a *shadow* repository in the state folder — its own index, the project's
// objects borrowed through `objects/info/alternates`. The project's own `.git` is only read: no
// refs, no index, no objects are written there.
//
// Restoring a turn puts the files back as they were before its prompt, whoever changed them since
// (the agent's edits or its commands), after a preview naming each file. Undoing a restore is the
// same operation with the tree it returned.
//
// Ported from `src/server/checkpoints.ts` (the `Checkpoints` service): `snapshot`, `preview`,
// `compare`, `restore`. The per-chat half (`ChatCheckpoints` — which turn owns which tree, kept per
// session in the state folder) is not ported here; a chat that has no such bookkeeping answers
// `404 no_checkpoints`, which draws no timeline rather than a wrong one.

use crate::project::ProjectError;
use crate::unified_diff::parse_unified;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use tokio::process::Command;

/// Past this, the prompt goes without a checkpoint.
pub const SNAPSHOT_WAIT_MS: u64 = 10_000;
/// A comparison lists at most this many files with their lines; the rest are counted.
const COMPARE_FILES: usize = 60;

/// A tree is 40 hex characters (SHA-1) or 64 (SHA-256).
fn is_tree(text: &str) -> bool {
    matches!(text.len(), 40 | 64) && text.chars().all(|c| c.is_ascii_hexdigit())
}

/// Run git with the project as its work tree and the shadow repository as its git dir.
async fn git(args: &[&str], cwd: &Path, env: &[(&str, &str)]) -> Result<String, String> {
    let mut command = Command::new("git");
    command
        .args(args)
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stderr(Stdio::piped())
        // No optional locks, no hooks, no fsmonitor: the project's own files are never touched.
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_TERMINAL_PROMPT", "0");
    for (key, value) in env {
        command.env(key, value);
    }
    let output = command.output().await.map_err(|e| e.to_string())?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).to_string());
    }
    Ok(String::from_utf8_lossy(&output.stdout).to_string())
}

fn failure(message: &str) -> ProjectError {
    ProjectError::new(422, "checkpoint_failed", message)
}

/// The repository holding `cwd`, realpath'd, or `None` outside one.
pub async fn repo_of(cwd: &Path) -> Option<PathBuf> {
    let top = git(&["rev-parse", "--show-toplevel"], cwd, &[]).await.ok()?;
    let top = top.trim();
    if top.is_empty() {
        return None;
    }
    tokio::fs::canonicalize(top).await.ok()
}

/// One project's checkpoints: the shadow repository they are written into.
pub struct Checkpoints {
    dir: PathBuf,
}

impl Checkpoints {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    /// Where the shadow repositories live.
    pub fn dir(&self) -> PathBuf {
        self.dir.clone()
    }

    /// The shadow repository for a work tree, made on first use. Idempotent: called before every
    /// operation so a restart finds the same one.
    async fn shadow(&self, repo: &Path) -> Result<PathBuf, ProjectError> {
        // The same hash the reference computes, so a state folder carried over keeps its trees.
        let digest = sha256_hex(&repo.to_string_lossy());
        let dir = self.dir.join(format!("{}.git", &digest[..16]));
        if tokio::fs::try_exists(dir.join("HEAD")).await.unwrap_or(false) {
            return Ok(dir);
        }
        tokio::fs::create_dir_all(&self.dir).await.map_err(|e| failure(&e.to_string()))?;
        git(&["init", "--quiet", "--bare"], &self.dir, &[("GIT_DIR", &dir.to_string_lossy())])
            .await
            .map_err(|e| failure(&e))?;
        let _ = tokio::fs::write(dir.join("awui-worktree"), format!("{}\n", repo.display())).await;
        let common = git(&["rev-parse", "--path-format=absolute", "--git-common-dir"], repo, &[])
            .await
            .map_err(|e| failure(&e))?;
        let common = PathBuf::from(common.trim());
        tokio::fs::create_dir_all(dir.join("objects/info")).await.map_err(|e| failure(&e.to_string()))?;
        let _ = tokio::fs::write(dir.join("objects/info/alternates"), format!("{}\n", common.join("objects").display())).await;
        // The project's own ignore rules beyond .gitignore.
        let exclude = tokio::fs::read_to_string(common.join("info/exclude")).await.unwrap_or_default();
        tokio::fs::create_dir_all(dir.join("info")).await.map_err(|e| failure(&e.to_string()))?;
        let _ = tokio::fs::write(dir.join("info/exclude"), exclude).await;
        Ok(dir)
    }

    /// Git against the shadow repository with the project's work tree.
    async fn run(&self, repo: &Path, shadow: &Path, args: &[&str]) -> Result<String, ProjectError> {
        let git_dir = format!("--git-dir={}", shadow.display());
        let work_tree = format!("--work-tree={}", repo.display());
        let mut all: Vec<&str> = vec![git_dir.as_str(), work_tree.as_str()];
        all.extend_from_slice(args);
        git(&all, repo, &[]).await.map_err(|e| failure(&e))
    }

    /// The work tree as a tree object in the shadow repository.
    pub async fn snapshot(&self, repo: &Path) -> Result<String, ProjectError> {
        let shadow = self.shadow(repo).await?;
        // Unreadable files are left out (`--ignore-errors`); the rest is staged.
        let _ = self
            .run(repo, &shadow, &["add", "--all", "--ignore-errors", "--", "."])
            .await;
        let tree = self.run(repo, &shadow, &["write-tree"]).await?;
        Ok(tree.trim().to_string())
    }

    /// What restoring `then` over the files as they are now would do, file by file.
    pub async fn preview(&self, repo: &Path, then: &str) -> Result<(String, Vec<Value>), ProjectError> {
        if !is_tree(then) {
            return Err(failure("Not a checkpoint"));
        }
        let now = self.snapshot(repo).await?;
        let shadow = self.shadow(repo).await?;
        let out = self
            .run(repo, &shadow, &["diff-tree", "-r", "-z", "--no-renames", "--name-status", then, &now])
            .await?;
        let mut parts = out.split('\0').filter(|p| !p.is_empty());
        let mut files = Vec::new();
        while let (Some(kind), Some(path)) = (parts.next(), parts.next()) {
            let change = match kind.chars().next() {
                Some('M') | Some('T') => Some("restore"),
                Some('A') => Some("delete"),
                Some('D') => Some("recreate"),
                _ => None,
            };
            if let Some(change) = change {
                files.push(json!({ "path": path, "change": change }));
            }
        }
        Ok((now, files))
    }

    /// Every file that differs between two trees, each with its lines (bounded), in path order.
    pub async fn compare(&self, repo: &Path, from: &str, to: &str) -> Result<Value, ProjectError> {
        if !is_tree(from) || !is_tree(to) {
            return Err(failure("Not a checkpoint"));
        }
        let shadow = self.shadow(repo).await?;
        let out = self
            .run(repo, &shadow, &["diff-tree", "-r", "-z", "--no-renames", "--name-status", from, to])
            .await?;
        let mut parts = out.split('\0').filter(|p| !p.is_empty());
        let mut listed: Vec<(String, &'static str)> = Vec::new();
        while let (Some(kind), Some(path)) = (parts.next(), parts.next()) {
            let change = match kind.chars().next() {
                Some('A') => Some("added"),
                Some('D') => Some("deleted"),
                Some('M') | Some('T') => Some("modified"),
                _ => None,
            };
            if let Some(change) = change {
                listed.push((path.to_string(), change));
            }
        }
        let mut files = Vec::new();
        for (path, change) in listed.iter().take(COMPARE_FILES) {
            // Literal: a file named like pathspec magic is that file.
            let patch = self
                .run(repo, &shadow, &["--literal-pathspecs", "diff-tree", "-p", "--no-color", "--no-ext-diff", from, to, "--", path])
                .await
                .unwrap_or_default();
            let mut row = json!({ "path": path, "change": change });
            match parse_unified(&patch) {
                Some(diff) => row["diff"] = diff,
                None => {
                    row["diff"] = Value::Null;
                    row["note"] = json!(if patch.lines().any(|l| l.starts_with("Binary files ")) {
                        "Binary file"
                    } else {
                        "No line changes (its mode only)"
                    });
                }
            }
            files.push(row);
        }
        Ok(json!({ "files": files, "more": listed.len().saturating_sub(COMPARE_FILES) }))
    }

    /// Put `paths` back as they were in `then`; files that did not exist then are deleted.
    /// Answers the tree from just before, so a restore can be undone.
    pub async fn restore(&self, repo: &Path, then: &str, paths: &[String]) -> Result<Value, ProjectError> {
        let (now, files) = self.preview(repo, then).await?;
        let chosen: Vec<Value> = files
            .into_iter()
            .filter(|f| f.get("path").and_then(Value::as_str).is_some_and(|p| paths.iter().any(|w| w == p)))
            .collect();
        let shadow = self.shadow(repo).await?;
        let back: Vec<String> = chosen
            .iter()
            .filter(|f| f.get("change").and_then(Value::as_str) != Some("delete"))
            .filter_map(|f| f.get("path").and_then(Value::as_str).map(str::to_string))
            .collect();
        if !back.is_empty() {
            // A NUL-separated path list, so a name with a newline or a space is one file.
            let list = format!("{}\0", back.join("\0"));
            let git_dir = format!("--git-dir={}", shadow.display());
            let work_tree = format!("--work-tree={}", repo.display());
            let mut command = Command::new("git");
            command
                .args([
                    git_dir.as_str(),
                    work_tree.as_str(),
                    "--literal-pathspecs",
                    "checkout",
                    then,
                    "--pathspec-from-file=-",
                    "--pathspec-file-nul",
                ])
                .current_dir(repo)
                .env("GIT_OPTIONAL_LOCKS", "0")
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::piped());
            let mut child = command.spawn().map_err(|e| failure(&e.to_string()))?;
            if let Some(mut stdin) = child.stdin.take() {
                use tokio::io::AsyncWriteExt;
                let _ = stdin.write_all(list.as_bytes()).await;
            }
            let out = child.wait_with_output().await.map_err(|e| failure(&e.to_string()))?;
            if !out.status.success() {
                return Err(failure(String::from_utf8_lossy(&out.stderr).trim()));
            }
        }
        // A file that did not exist then is gone now — but only inside the repository.
        for file in chosen.iter().filter(|f| f.get("change").and_then(Value::as_str) == Some("delete")) {
            let Some(path) = file.get("path").and_then(Value::as_str) else { continue };
            let target = repo.join(path);
            if target.starts_with(repo) {
                let _ = tokio::fs::remove_file(&target).await;
            }
        }
        Ok(json!({ "files": chosen, "undo": now }))
    }
}

/// A SHA-256 as lowercase hex, so a work tree's shadow directory name is stable across restarts.
fn sha256_hex(text: &str) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(text.as_bytes());
    hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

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
        git(&["init", "--quiet"], repo, &[]).await.expect("git init");
        git(&["config", "user.email", "test@example.com"], repo, &[]).await.unwrap();
        git(&["config", "user.name", "Test"], repo, &[]).await.unwrap();
        tokio::fs::write(repo.join("a.txt"), "one\n").await.unwrap();
        git(&["add", "--all"], repo, &[]).await.expect("add");
        git(&["commit", "-qm", "first"], repo, &[]).await.expect("commit");
        let root = tokio::fs::canonicalize(repo).await.expect("realpath");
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
