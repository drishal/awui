// A repository's status as the composer's git row and the GitHub panel read it: `git status
// --porcelain=v2 --branch -z` parsed into branch, head, upstream, ahead/behind, and each file's
// two sides (what is staged, what is not), then the line counts `git diff --numstat` reports and
// the four counts the row's badge shows.
//
// This is the port of `src/server/git-status.ts`'s pure half. `operation` (a merge, rebase,
// cherry-pick or revert in progress) is not ported: it is null here, which draws no banner rather
// than a wrong one. The port exists because the client destructures `status.counts` and cannot
// draw at all without it — a missing field is a crash, not a blank.

use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::Path;

/// What one side of a file's status means, in the reference's own vocabulary.
fn state_of(letter: char) -> Option<&'static str> {
    Some(match letter {
        'M' => "modified",
        'T' => "typechange",
        'A' => "added",
        'D' => "deleted",
        'R' => "renamed",
        'C' => "copied",
        'U' => "conflict",
        '.' => return None,
        _ => "modified",
    })
}

/// One file as porcelain v2 states it: either side may be absent.
#[derive(Debug, Clone, PartialEq)]
pub struct FileStatus {
    pub path: String,
    pub from: Option<String>,
    pub staged: Option<String>,
    pub unstaged: Option<String>,
}

/// The head of a status: which branch, where it points, and how far from its upstream.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct StatusHead {
    pub branch: Option<String>,
    pub head: Option<String>,
    pub upstream: Option<String>,
    pub ahead: u32,
    pub behind: u32,
    pub files: Vec<FileStatus>,
}

fn side(text: &str, at: usize) -> Option<String> {
    let letter = text.chars().nth(at)?;
    state_of(letter).map(str::to_string)
}

/// `git status --porcelain=v2 --branch -z`, parsed. Each record is NUL-terminated, and a rename
/// carries its source as the following record.
pub fn parse_porcelain(out: &str) -> StatusHead {
    let mut head = StatusHead::default();
    let mut parts = out.split('\0').peekable();
    while let Some(line) = parts.next() {
        if line.is_empty() {
            continue;
        }
        if let Some(oid) = line.strip_prefix("# branch.oid ") {
            head.head = (oid != "(initial)").then(|| oid.chars().take(7).collect());
        } else if let Some(name) = line.strip_prefix("# branch.head ") {
            head.branch = (name != "(detached)").then(|| name.to_string());
        } else if let Some(upstream) = line.strip_prefix("# branch.upstream ") {
            head.upstream = Some(upstream.to_string());
        } else if let Some(counts) = line.strip_prefix("# branch.ab ") {
            // `+2 -3`: ahead, behind.
            let mut words = counts.split_whitespace();
            head.ahead = words.next().and_then(|w| w.trim_start_matches('+').parse().ok()).unwrap_or(0);
            head.behind = words.next().and_then(|w| w.trim_start_matches('-').parse().ok()).unwrap_or(0);
        } else if line.starts_with("1 ") {
            let fields: Vec<&str> = line.split(' ').collect();
            let xy = fields.get(1).copied().unwrap_or("..");
            head.files.push(FileStatus {
                path: fields.get(8..).map(|f| f.join(" ")).unwrap_or_default(),
                from: None,
                staged: side(xy, 0),
                unstaged: side(xy, 1),
            });
        } else if line.starts_with("2 ") {
            let fields: Vec<&str> = line.split(' ').collect();
            let xy = fields.get(1).copied().unwrap_or("..");
            let from = parts.next().unwrap_or_default().to_string();
            head.files.push(FileStatus {
                path: fields.get(9..).map(|f| f.join(" ")).unwrap_or_default(),
                from: Some(from),
                staged: side(xy, 0),
                unstaged: side(xy, 1),
            });
        } else if line.starts_with("u ") {
            let fields: Vec<&str> = line.split(' ').collect();
            head.files.push(FileStatus {
                path: fields.get(10..).map(|f| f.join(" ")).unwrap_or_default(),
                from: None,
                staged: Some("conflict".to_string()),
                unstaged: Some("conflict".to_string()),
            });
        } else if let Some(path) = line.strip_prefix("? ") {
            head.files.push(FileStatus {
                path: path.to_string(),
                from: None,
                staged: None,
                unstaged: Some("untracked".to_string()),
            });
        }
    }
    head
}

/// `git diff --numstat -z -M`: lines added and removed per path. A binary file has no counts
/// (`-`), so it is absent from the map rather than counted as zero.
pub fn parse_numstat(out: &str) -> HashMap<String, (u64, u64)> {
    let mut stats = HashMap::new();
    let mut parts = out.split('\0').peekable();
    while let Some(record) = parts.next() {
        if record.is_empty() {
            continue;
        }
        let mut fields = record.splitn(3, '\t');
        let added = fields.next().unwrap_or("");
        let removed = fields.next().unwrap_or("");
        let path = fields.next().unwrap_or("");
        // A rename is `a\tb\t` followed by the source and the target as their own records.
        if path.is_empty() {
            let _from = parts.next();
            let to = parts.next().unwrap_or("");
            if let (Ok(a), Ok(r)) = (added.parse(), removed.parse()) {
                stats.insert(to.to_string(), (a, r));
            }
            continue;
        }
        if let (Ok(a), Ok(r)) = (added.parse::<u64>(), removed.parse::<u64>()) {
            stats.insert(path.to_string(), (a, r));
        }
    }
    stats
}

async fn git(root: &Path, args: &[&str]) -> Option<String> {
    let args = args.iter().map(|arg| (*arg).to_string()).collect::<Vec<_>>();
    crate::git::run(Path::new("git"), root, &args, crate::git::Options::default())
        .await
        .ok()
        .map(|output| crate::git::text(&output))
}

async fn status_reads(top: &Path, include_total: bool) -> [String; 5] {
    let top = top.to_path_buf();
    bounded_status_reads(include_total, move |args| {
        let top = top.to_path_buf();
        async move { git(&top, &args).await.unwrap_or_default() }
    }).await
}

async fn bounded_status_reads<F, Fut>(include_total: bool, read: F) -> [String; 5]
where
    F: Fn(Vec<&'static str>) -> Fut + Send + Sync + 'static,
    Fut: std::future::Future<Output = String> + Send + 'static,
{
    let commands = [
        include_total.then_some(vec!["diff", "HEAD", "--numstat", "-z", "-M", "--no-ext-diff"]),
        Some(vec!["diff", "--cached", "--numstat", "-z", "-M", "--no-ext-diff"]),
        Some(vec!["diff", "--numstat", "-z", "-M", "--no-ext-diff"]),
        Some(vec!["log", "-1", "--format=%h%x00%s%x00%an%x00%ct"]),
        Some(vec!["rev-list", "--walk-reflogs", "--count", "refs/stash"]),
    ];
    let mut jobs: tokio::task::JoinSet<(usize, String)> = tokio::task::JoinSet::new();
    let read = std::sync::Arc::new(read);
    let mut next = commands.into_iter().enumerate();
    let mut results: [String; 5] = std::array::from_fn(|_| String::new());
    loop {
        while jobs.len() < 4
            && let Some((index, args)) = next.next()
        {
            let read = read.clone();
            jobs.spawn(async move {
                let output = match args {
                    Some(args) => read(args).await,
                    None => String::new(),
                };
                (index, output)
            });
        }
        let Some(done) = jobs.join_next().await else { break };
        if let Ok((index, output)) = done
            && let Some(result) = results.get_mut(index)
        {
            *result = output;
        }
    }
    results
}
/// The status of the repository holding `root`, or `None` outside one. The shape is the
/// reference's: a client reads `counts` and each file's two sides.
pub async fn status_of(root: &Path) -> Option<Value> {
    let top = git(root, &["rev-parse", "--show-toplevel"]).await?;
    let top = top.trim();
    if top.is_empty() {
        return None;
    }
    let top = Path::new(top).to_path_buf();
    let porcelain = parse_porcelain(&git(&top, &["status", "--porcelain=v2", "--branch", "-z", "--untracked-files=all"]).await?);
    // HEAD and the working tree are read-only during these commands, so the
    // numstat and metadata reads can overlap without changing their response.
    let [total, cached, worktree, log, stashes] = status_reads(&top, porcelain.head.is_some()).await;
    let stats = parse_numstat(&total);
    let staged_stats = parse_numstat(&cached);
    let unstaged_stats = parse_numstat(&worktree);
    let mut counts = json!({ "staged": 0, "changed": 0, "untracked": 0, "conflicts": 0 });
    let mut added = 0u64;
    let mut removed = 0u64;
    let mut files: Vec<(u8, Value)> = Vec::new();
    for file in &porcelain.files {
        let mine = stats.get(&file.path).copied();
        let conflict = file.staged.as_deref() == Some("conflict");
        let untracked = file.unstaged.as_deref() == Some("untracked");
        if conflict {
            counts["conflicts"] = json!(counts["conflicts"].as_u64().unwrap_or(0) + 1);
        } else if untracked {
            counts["untracked"] = json!(counts["untracked"].as_u64().unwrap_or(0) + 1);
        } else {
            if file.staged.is_some() {
                counts["staged"] = json!(counts["staged"].as_u64().unwrap_or(0) + 1);
            }
            if file.unstaged.is_some() {
                counts["changed"] = json!(counts["changed"].as_u64().unwrap_or(0) + 1);
            }
        }
        added += mine.map(|(a, _)| a).unwrap_or(0);
        removed += mine.map(|(_, r)| r).unwrap_or(0);
        let mut row = json!({
            "path": file.path,
            "staged": file.staged,
            "unstaged": file.unstaged,
            "added": mine.map(|(a, _)| a),
            "removed": mine.map(|(_, r)| r),
        });
        if let Some(from) = &file.from {
            row["from"] = json!(from);
        }
        if !conflict {
            if let Some((a, r)) = staged_stats.get(&file.path) {
                row["stagedLines"] = json!({ "added": a, "removed": r });
            }
        }
        if !conflict && !untracked {
            if let Some((a, r)) = unstaged_stats.get(&file.path) {
                row["unstagedLines"] = json!({ "added": a, "removed": r });
            }
        }
        // Conflicts first, then staged, changed, untracked; each group by path.
        let rank = if conflict { 0 } else if untracked { 3 } else if file.staged.is_some() { 1 } else { 2 };
        files.push((rank, row));
    }
    files.sort_by(|a, b| {
        a.0.cmp(&b.0).then_with(|| {
            let left = a.1.get("path").and_then(Value::as_str).unwrap_or("");
            let right = b.1.get("path").and_then(Value::as_str).unwrap_or("");
            left.cmp(right)
        })
    });
    let total_files = files.len();
    let files: Vec<Value> = files.into_iter().map(|(_, row)| row).take(2_000).collect();
    let more = total_files.saturating_sub(files.len());
    let fields: Vec<&str> = log.trim().split('\0').collect();
    let last_commit = match fields.first() {
        Some(hash) if !hash.is_empty() => json!({
            "hash": hash,
            "subject": fields.get(1).copied().unwrap_or(""),
            "author": fields.get(2).copied().unwrap_or(""),
            "at": fields.get(3).and_then(|t| t.parse::<u64>().ok()).map(|s| s * 1000).unwrap_or(0),
        }),
        _ => Value::Null,
    };
    Some(json!({
        "root": top.to_string_lossy(),
        "branch": porcelain.branch,
        "head": porcelain.head,
        "upstream": porcelain.upstream,
        "ahead": porcelain.ahead,
        "behind": porcelain.behind,
        // A merge or rebase in progress is not ported; no banner is drawn rather than a wrong one.
        "operation": Value::Null,
        "lastCommit": last_commit,
        "stashes": stashes.trim().parse::<u64>().unwrap_or(0),
        "files": files,
        "more": more,
        "counts": counts,
        "added": added,
        "removed": removed,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn porcelain_v2_states_both_sides_of_a_file() {
        // Every record ends with NUL, headers included: that is what `-z` writes.
        let out = "# branch.oid 1234567890abcdef\0# branch.head main\0# branch.upstream origin/main\0# branch.ab +2 -3\0\
                   1 .M N... 100644 100644 100644 abc def src/app.ts\0\
                   1 M. N... 100644 100644 100644 abc def src/added.ts\0\
                   ? notes.txt\0\
                   2 R. N... 100644 100644 100644 abc def R100 src/new.ts\0src/old.ts\0";
        let head = parse_porcelain(out);
        assert_eq!(head.branch.as_deref(), Some("main"));
        assert_eq!(head.head.as_deref(), Some("1234567"));
        assert_eq!(head.upstream.as_deref(), Some("origin/main"));
        assert_eq!((head.ahead, head.behind), (2, 3));
        assert_eq!(
            head.files[0],
            FileStatus { path: "src/app.ts".into(), from: None, staged: None, unstaged: Some("modified".into()) }
        );
        assert_eq!(head.files[1].staged.as_deref(), Some("modified"));
        assert_eq!(head.files[1].unstaged, None);
        assert_eq!(head.files[2].unstaged.as_deref(), Some("untracked"));
        assert_eq!(head.files[3].path, "src/new.ts");
        assert_eq!(head.files[3].from.as_deref(), Some("src/old.ts"));
        assert_eq!(head.files[3].staged.as_deref(), Some("renamed"));
    }

    #[test]
    fn a_detached_head_has_no_branch_and_an_initial_repository_no_head() {
        let head = parse_porcelain("# branch.oid (initial)\0# branch.head (detached)\0");
        assert_eq!(head.head, None);
        assert_eq!(head.branch, None);
        assert!(head.files.is_empty());
    }

    #[test]
    fn a_conflict_is_its_own_side_on_both_sides() {
        let head = parse_porcelain("u UU N... 100644 100644 100644 100644 a b c src/conflict.ts\0");
        assert_eq!(head.files[0].staged.as_deref(), Some("conflict"));
        assert_eq!(head.files[0].unstaged.as_deref(), Some("conflict"));
        assert_eq!(head.files[0].path, "src/conflict.ts");
    }

    #[test]
    fn numstat_counts_lines_and_leaves_a_binary_alone() {
        let stats = parse_numstat("3\t1\tsrc/app.ts\0-\t-\tlogo.png\0");
        assert_eq!(stats.get("src/app.ts"), Some(&(3, 1)));
        assert_eq!(stats.get("logo.png"), None);
        // A rename's counts are recorded against its new path.
        let renamed = parse_numstat("2\t2\t\0src/old.ts\0src/new.ts\0");
        assert_eq!(renamed.get("src/new.ts"), Some(&(2, 2)));
        assert_eq!(renamed.get("src/old.ts"), None);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn status_reads_overlap_at_four_and_keep_their_named_slots() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let running = std::sync::Arc::new(AtomicUsize::new(0));
        let maximum = std::sync::Arc::new(AtomicUsize::new(0));
        let started = std::time::Instant::now();
        let highest = maximum.clone();
        let results = bounded_status_reads(true, move |args| {
            let running = running.clone();
            let maximum = highest.clone();
            async move {
                let now = running.fetch_add(1, Ordering::SeqCst) + 1;
                maximum.fetch_max(now, Ordering::SeqCst);
                tokio::time::sleep(std::time::Duration::from_millis(25)).await;
                running.fetch_sub(1, Ordering::SeqCst);
                args[..2.min(args.len())].join(":")
            }
        }).await;
        assert!(maximum.load(Ordering::SeqCst) <= 4);
        assert!(started.elapsed() < std::time::Duration::from_millis(100));
        assert_eq!(results[0], "diff:HEAD");
        assert_eq!(results[1], "diff:--cached");
        assert_eq!(results[2], "diff:--numstat");
        assert_eq!(results[3], "log:-1");
        assert_eq!(results[4], "rev-list:--walk-reflogs");
        let initial = bounded_status_reads(false, |_| async { unreachable!("an unborn HEAD has no total diff") }).await;
        assert!(initial.iter().all(String::is_empty));
    }
}
