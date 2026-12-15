//! The git panel's words and grouping from `src/shared/git-words.ts`: state badges, their tones, the four status groups,
//! operation names, branch/sync/commit words and the change tally. Pure; status polling belongs to the host.
//! `commit_words` takes its clock and the locale's older-than-thirty-days date explicitly.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// One side of a file's git state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GitFileState { Modified, Added, Deleted, Renamed, Copied, Typechange, Untracked, Conflict }

/// Which diff a grouped file opens.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GitDiffSide { Staged, Unstaged, Untracked }

/// Added and removed lines; `None` marks a binary or unreported count.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChangeLines { pub added: Option<f64>, pub removed: Option<f64> }

/// The repository's status as the server returns it; presentation helpers stay in this module.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct GitStatus {
    pub root: String, pub branch: Option<String>, pub head: Option<String>, pub upstream: Option<String>,
    pub ahead: f64, pub behind: f64, pub operation: Option<String>, pub last_commit: Option<GitCommit>, pub stashes: f64,
    pub files: Vec<GitFile>, pub counts: GitCounts, pub added: f64, pub removed: f64, pub more: f64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct GitCommit { pub hash: String, pub subject: String, pub author: String, pub at: f64 }

/// One file as git status reports it, with fields added by newer servers preserved.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitFile {
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    pub staged: Option<GitFileState>,
    pub unstaged: Option<GitFileState>,
    pub added: Option<f64>,
    pub removed: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub staged_lines: Option<ChangeLines>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unstaged_lines: Option<ChangeLines>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}
/// The project's environment as direnv loaded it (`DirenvState`): the nearest .envrc, whether
/// direnv refuses it, and whether it is allowed to load.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct DirenvState {
    pub rc_path: Option<String>,
    pub blocked: bool,
    pub allowed: Option<bool>,
}

/// Whether the composer's direnv row shows: an .envrc exists, direnv does not refuse it, and it
/// is allowed to load into every spawn here (`DirenvRow`).
pub fn direnv_shown(direnv: &DirenvState) -> bool {
    direnv.rc_path.is_some() && !direnv.blocked && direnv.allowed == Some(true)
}

/// The .envrc's file name, as the row shows it.
pub fn direnv_file(rc_path: &str) -> &str {
    rc_path.rsplit('/').next().unwrap_or(rc_path)
}

/// A status group's heading word (`GROUP_LABEL`).
pub fn group_label(group: &str) -> &'static str {
    match group {
        "conflicts" => "Conflicts",
        "staged" => "Staged",
        "changed" => "Changed",
        "untracked" => "Untracked",
        _ => "Changed",
    }
}

/// The letter a file's state shows.
pub fn state_letter(state: GitFileState) -> &'static str {
    match state { GitFileState::Modified => "M", GitFileState::Added => "A", GitFileState::Deleted => "D", GitFileState::Renamed => "R", GitFileState::Copied => "C", GitFileState::Typechange => "T", GitFileState::Untracked => "U", GitFileState::Conflict => "!" }
}

/// The colour role a file's state shows in.
pub fn state_tone(state: GitFileState) -> &'static str {
    match state { GitFileState::Modified | GitFileState::Typechange => "warn", GitFileState::Added | GitFileState::Copied | GitFileState::Untracked => "ok", GitFileState::Deleted | GitFileState::Conflict => "danger", GitFileState::Renamed => "info" }
}

/// A file under one status group, including which side of it that group means.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GroupedFile { pub file: GitFile, pub state: GitFileState, pub lines: Option<ChangeLines>, pub side: GitDiffSide }

/// A non-empty status group.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GitGroup { pub group: String, pub files: Vec<GroupedFile> }

/// As `git status` lists them: a file with staged and unstaged changes is under both.
pub fn group_files(files: &[GitFile]) -> Vec<GitGroup> {
    let mut groups: Vec<(&str, Vec<GroupedFile>)> = vec![("conflicts", vec![]), ("staged", vec![]), ("changed", vec![]), ("untracked", vec![])];
    for file in files {
        if file.staged == Some(GitFileState::Conflict) { groups[0].1.push(GroupedFile { file: file.clone(), state: GitFileState::Conflict, lines: None, side: GitDiffSide::Unstaged }); }
        else if file.unstaged == Some(GitFileState::Untracked) { groups[3].1.push(GroupedFile { file: file.clone(), state: GitFileState::Untracked, lines: None, side: GitDiffSide::Untracked }); }
        else {
            if let Some(state) = file.staged { groups[1].1.push(GroupedFile { file: file.clone(), state, lines: file.staged_lines.clone(), side: GitDiffSide::Staged }); }
            if let Some(state) = file.unstaged { groups[2].1.push(GroupedFile { file: file.clone(), state, lines: file.unstaged_lines.clone(), side: GitDiffSide::Unstaged }); }
        }
    }
    groups.into_iter().filter(|(_, files)| !files.is_empty()).map(|(group, files)| GitGroup { group: group.into(), files }).collect()
}

/// The operation name the status row shows, or `None` for no operation.
pub fn operation_label(operation: &str) -> Option<&'static str> {
    match operation { "merge" => Some("Merging"), "rebase" => Some("Rebasing"), "cherry-pick" => Some("Cherry-picking"), "revert" => Some("Reverting"), "bisect" => Some("Bisecting"), _ => None }
}

/// The branch's name, or where a detached HEAD stands.
pub fn branch_words(branch: Option<&str>, head: Option<&str>) -> String { branch.map_or_else(|| format!("detached at {}", head.unwrap_or("?")), str::to_string) }

/// How far the branch is from its upstream: ↑N, ↓N, even, or that it has none.
pub fn sync_words_of(upstream: Option<&str>, ahead: f64, behind: f64) -> String {
    if upstream.is_none() { return "not pushed".into(); }
    if ahead == 0.0 && behind == 0.0 { return "even".into(); }
    [if ahead > 0.0 { format!("↑{}", crate::words::js_number_to_string(ahead)) } else { String::new() }, if behind > 0.0 { format!("↓{}", crate::words::js_number_to_string(behind)) } else { String::new() }].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" ")
}

/// Counts of files in each of the four groups.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct GitCounts { pub staged: f64, pub changed: f64, pub untracked: f64, pub conflicts: f64 }

/// One line of what changed, with conflicts and staged files first.
pub fn counts_line(file_count: usize, counts: GitCounts) -> String {
    if file_count == 0 { return "clean".into(); }
    let plural = |n: f64, singular: &str| format!("{} {singular}{}", crate::words::js_number_to_string(n), if n == 1.0 { "" } else { "s" });
    [if counts.conflicts != 0.0 { plural(counts.conflicts, "conflict") } else { String::new() }, if counts.staged != 0.0 { format!("{} staged", crate::words::js_number_to_string(counts.staged)) } else { String::new() }, if counts.changed != 0.0 { format!("{} changed", crate::words::js_number_to_string(counts.changed)) } else { String::new() }, if counts.untracked != 0.0 { format!("{} new", crate::words::js_number_to_string(counts.untracked)) } else { String::new() }].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" · ")
}

/// The last commit as one phrase: "init · by t · 4m ago". `older_date` is the locale's date for a month-old commit.
pub fn commit_words(subject: &str, author: &str, at: f64, now: f64, older_date: &str) -> String {
    let age = if crate::words::js_round((now - at) / 60_000.0).max(0.0) >= 43_200.0 { older_date.to_string() } else { crate::words::ago(at, now) };
    format!("{subject} · by {author} · {age}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn file(staged: Option<GitFileState>, unstaged: Option<GitFileState>) -> GitFile { serde_json::from_value(json!({"path":"a.ts","staged":staged,"unstaged":unstaged,"added":null,"removed":null})).unwrap() }

    #[test]
    fn the_direnv_lane_shows_only_an_allowed_unblocked_envrc() {
        let shown = |rc_path: Option<&str>, blocked: bool, allowed: Option<bool>| direnv_shown(&DirenvState { rc_path: rc_path.map(str::to_string), blocked, allowed });
        assert!(shown(Some("/p/.envrc"), false, Some(true)));
        assert!(!shown(Some("/p/.envrc"), true, Some(true)), "blocked draws nothing");
        assert!(!shown(Some("/p/.envrc"), false, Some(false)));
        assert!(!shown(Some("/p/.envrc"), false, None), "direnv could not say: nothing");
        assert!(!shown(None, false, Some(true)));
        assert_eq!(direnv_file("/a/b/.envrc"), ".envrc");
        assert_eq!(direnv_file(".envrc"), ".envrc");
        assert_eq!(group_label("staged"), "Staged");
        assert_eq!(group_label("changed"), "Changed");
    }

    #[test]
    fn every_state_has_its_letter_and_colour_role() {
        let states = [GitFileState::Modified, GitFileState::Added, GitFileState::Deleted, GitFileState::Renamed, GitFileState::Copied, GitFileState::Typechange, GitFileState::Untracked, GitFileState::Conflict];
        assert_eq!(states.map(state_letter), ["M", "A", "D", "R", "C", "T", "U", "!"]);
        assert_eq!(states.map(state_tone), ["warn", "ok", "danger", "info", "ok", "warn", "ok", "danger"]);
    }

    #[test]
    fn a_partly_staged_file_is_in_both_groups_without_reordering_files() {
        let groups = group_files(&[file(Some(GitFileState::Modified), Some(GitFileState::Modified)), file(Some(GitFileState::Conflict), None), file(None, Some(GitFileState::Untracked)), file(None, None)]);
        assert_eq!(groups.iter().map(|group| (group.group.as_str(), group.files.len())).collect::<Vec<_>>(), [("conflicts", 1), ("staged", 1), ("changed", 1), ("untracked", 1)]);
        assert_eq!(groups[0].files[0].side, GitDiffSide::Unstaged);
        assert!(group_files(&[file(None, None)]).is_empty());
    }

    #[test]
    fn words_branch_sync_counts_and_the_last_commit() {
        assert_eq!(branch_words(Some("main"), Some("abc")), "main");
        assert_eq!(branch_words(None, None), "detached at ?");
        assert_eq!(sync_words_of(None, 1.0, 2.0), "not pushed");
        assert_eq!(sync_words_of(Some("origin/main"), 2.0, 3.0), "↑2 ↓3");
        assert_eq!(counts_line(0, GitCounts { staged: 9.0, changed: 9.0, untracked: 9.0, conflicts: 9.0 }), "clean");
        assert_eq!(counts_line(4, GitCounts { staged: 1.0, changed: 2.0, untracked: 1.0, conflicts: 1.0 }), "1 conflict · 1 staged · 2 changed · 1 new");
        assert_eq!(commit_words("init", "t", 0.0, 240_000.0, "1/1/1970"), "init · by t · 4m ago");
        assert_eq!(commit_words("old", "t", 0.0, 40.0 * 86_400_000.0, "1/1/1970"), "old · by t · 1/1/1970");
    }

    #[test]
    fn names_every_operation_under_way() {
        assert_eq!(["merge", "rebase", "cherry-pick", "revert", "bisect"].map(|operation| operation_label(operation).unwrap()), ["Merging", "Rebasing", "Cherry-picking", "Reverting", "Bisecting"]);
    }
}
