//! One line for the worktree picker's notice (`src/web/worktree-seed.ts`, ported): what a new checkout was
//! seeded with, read from the create response's WorktreeSeedReport. Pure; the picker raises it as a toast,
//! and nothing is said when the include file seeded none.

use serde::{Deserialize, Serialize};

/// What a new managed worktree was seeded with (`src/shared/protocol.ts`'s `WorktreeSeedReport`); the
/// create response's `seeded` field, as the create route spells it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct WorktreeSeedReport {
    /// Gitignored files and small folders copied into the new tree.
    pub copied: Vec<String>,
    /// Large gitignored folders symlinked into the new tree.
    pub linked: Vec<String>,
    /// Entries the file listed that were not seeded, each with why.
    pub skipped: Vec<SeedSkip>,
    /// Skipped entries past the report's cap that are not listed.
    pub more: f64,
}
/// How many entries the line names before it counts the rest (`MAX_NAMED`).
pub const MAX_NAMED: usize = 6;

/// A skipped entry with its reason (`WorktreeSeedReport.skipped`'s row).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SeedSkip {
    pub path: String,
    pub reason: String,
}

/// A short seeded summary, or `None` when nothing was copied, linked, or skipped (`worktreeSeedSummary`).
pub fn worktree_seed_summary(report: &WorktreeSeedReport) -> Option<String> {
    let mut parts: Vec<String> = Vec::new();
    if !report.copied.is_empty() {
        parts.push(format!("copied {}", named(&report.copied, 0)));
    }
    if !report.linked.is_empty() {
        parts.push(format!("linked {}", named(&report.linked, 0)));
    }
    if !report.skipped.is_empty() || report.more > 0.0 {
        let paths: Vec<String> = report.skipped.iter().map(|skip| format!("{} ({})", skip.path, skip.reason)).collect();
        parts.push(format!("skipped {}", named(&paths, report.more as u64)));
    }
    if parts.is_empty() {
        return None;
    }
    Some(format!("Worktree seeded: {}", parts.join("; ")))
}

/// The first few entries, then "+N more" for the rest (`named`).
fn named(items: &[String], extra: u64) -> String {
    let shown: Vec<&str> = items.iter().take(MAX_NAMED).map(String::as_str).collect();
    let rest = items.len() as u64 - shown.len() as u64 + extra;
    let mut out = shown.join(", ");
    if rest > 0 {
        out.push_str(&format!(" +{rest} more"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn report(value: serde_json::Value) -> WorktreeSeedReport { serde_json::from_value(value).unwrap() }

    #[test]
    fn says_nothing_when_the_include_file_seeded_none() {
        assert!(worktree_seed_summary(&report(json!({"copied": [], "linked": [], "skipped": [], "more": 0}))).is_none());
    }

    #[test]
    fn joins_copied_linked_and_skipped_with_their_reasons() {
        let summary = worktree_seed_summary(&report(json!({
            "copied": [".env", ".vscode"],
            "linked": ["node_modules"],
            "skipped": [{"path": "../x", "reason": "outside the project"}],
        })))
        .unwrap();
        assert_eq!(summary, "Worktree seeded: copied .env, .vscode; linked node_modules; skipped ../x (outside the project)");
    }

    #[test]
    fn counts_past_the_named_few_and_folds_the_unreported_skips_into_the_count() {
        let copied: Vec<String> = (0..8).map(|i| format!("f{i}.txt")).collect();
        let summary = worktree_seed_summary(&report(json!({
            "copied": copied,
            "skipped": [{"path": "a", "reason": "missing"}, {"path": "b", "reason": "missing"}],
            "more": 2,
        })))
        .unwrap();
        assert_eq!(summary, "Worktree seeded: copied f0.txt, f1.txt, f2.txt, f3.txt, f4.txt, f5.txt +2 more; skipped a (missing), b (missing) +2 more");
    }
}
