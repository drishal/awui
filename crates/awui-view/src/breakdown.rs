//! `src/shared/breakdown.ts`: a changed-file set split into source, tests, and generated output. Paths match the
//! project's globs rather than a platform file walker; counts and the card's words are derived from those rules only.

use serde::{Deserialize, Serialize};
use std::collections::HashSet;

/// Which pile a changed path falls in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CodeBucket { Source, Tests, Generated }

pub const CODE_BUCKETS: [CodeBucket; 3] = [CodeBucket::Source, CodeBucket::Tests, CodeBucket::Generated];
const DEFAULT_TESTS: [&str; 8] = ["**/*.test.*", "**/*.spec.*", "**/*_test.*", "**/__tests__/**", "**/test/**", "**/tests/**", "**/spec/**", "**/*.snap"];
const DEFAULT_GENERATED: [&str; 15] = ["**/*.min.*", "**/*.gen.*", "**/*.generated.*", "**/dist/**", "**/build/**", "**/out/**", "**/vendor/**", "**/node_modules/**", "**/*-lock.json", "**/*.lock", "**/package-lock.json", "**/pnpm-lock.yaml", "**/yarn.lock", "**/Cargo.lock", "**/go.sum"];

/// The globs that sort files away from the project's own code. Generated wins over tests.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BreakdownRules {
    pub tests: Vec<String>,
    pub generated: Vec<String>,
}

pub fn default_breakdown_rules() -> BreakdownRules {
    BreakdownRules { tests: DEFAULT_TESTS.iter().map(|s| (*s).to_string()).collect(), generated: DEFAULT_GENERATED.iter().map(|s| (*s).to_string()).collect() }
}

/// One changed file as a card reports it. `binary` is not used to invent line totals.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BreakdownFile {
    pub path: String,
    pub added: f64,
    pub removed: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub binary: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BucketCount {
    pub bucket: CodeBucket,
    pub added: f64,
    pub removed: f64,
    pub lines: f64,
    pub files: u64,
}

/// Match the JavaScript regexp without a regex dependency. A question mark and a single star operate on UTF-16
/// code units, as JavaScript's non-Unicode regexp does; a double star may cross directory boundaries.
fn matches_units(pattern: &[u16], path: &[u16], pi: usize, si: usize, failed: &mut HashSet<(usize, usize)>) -> bool {
    if pi == pattern.len() { return si == path.len(); }
    if failed.contains(&(pi, si)) { return false; }
    let star = pattern[pi] == b'*' as u16;
    let double = star && pattern.get(pi + 1) == Some(&(b'*' as u16));
    let answer = if double && pattern.get(pi + 2) == Some(&(b'/' as u16)) {
        matches_units(pattern, path, pi + 3, si, failed) || (si < path.len() && matches_units(pattern, path, pi, si + 1, failed))
    } else if double {
        matches_units(pattern, path, pi + 2, si, failed) || (si < path.len() && matches_units(pattern, path, pi, si + 1, failed))
    } else if star {
        matches_units(pattern, path, pi + 1, si, failed) || (si < path.len() && path[si] != b'/' as u16 && matches_units(pattern, path, pi, si + 1, failed))
    } else if si == path.len() {
        false
    } else if pattern[pi] == b'?' as u16 {
        path[si] != b'/' as u16 && matches_units(pattern, path, pi + 1, si + 1, failed)
    } else {
        pattern[pi] == path[si] && matches_units(pattern, path, pi + 1, si + 1, failed)
    };
    // A failed state persists: an empty branch of `**` is later retried with a different path position.
    if !answer { failed.insert((pi, si)); }
    answer
}

/// Whether a project-relative path matches one rule glob. A trailing slash includes everything below that folder.
pub fn matches_glob(path: &str, glob: &str) -> bool {
    let mut pattern = glob.trim().strip_prefix("./").unwrap_or(glob.trim()).to_string();
    if pattern.ends_with('/') { pattern.push_str("**"); }
    matches_units(&pattern.encode_utf16().collect::<Vec<_>>(), &path.encode_utf16().collect::<Vec<_>>(), 0, 0, &mut HashSet::new())
}

/// The bucket a changed path belongs to, normalizing Windows separators and absolute-path markers as the web does.
pub fn bucket_of(path: &str, rules: Option<&BreakdownRules>) -> CodeBucket {
    let defaults;
    let rules = match rules { Some(rules) => rules, None => { defaults = default_breakdown_rules(); &defaults } };
    let normalized = path.replace('\\', "/");
    let normalized = normalized.trim_start_matches('/');
    if rules.generated.iter().any(|glob| matches_glob(normalized, glob)) { return CodeBucket::Generated; }
    if rules.tests.iter().any(|glob| matches_glob(normalized, glob)) { return CodeBucket::Tests; }
    CodeBucket::Source
}

/// The split over a card's files, in source / tests / generated order, with empty buckets left out.
pub fn breakdown(files: &[BreakdownFile], rules: Option<&BreakdownRules>) -> Vec<BucketCount> {
    let mut counts: [Option<BucketCount>; 3] = std::array::from_fn(|_| None);
    for file in files {
        let bucket = bucket_of(&file.path, rules);
        let index = CODE_BUCKETS.iter().position(|b| *b == bucket).unwrap();
        let row = counts[index].get_or_insert(BucketCount { bucket, added: 0.0, removed: 0.0, lines: 0.0, files: 0 });
        row.added += file.added.max(0.0);
        row.removed += file.removed.max(0.0);
        row.lines = row.added + row.removed;
        row.files += 1;
    }
    counts.into_iter().flatten().collect()
}

pub fn bucket_name(bucket: CodeBucket) -> &'static str {
    match bucket { CodeBucket::Source => "Source", CodeBucket::Tests => "Tests", CodeBucket::Generated => "Generated" }
}

/// A whole count in the card's fixed English grouping, not the device's locale.
fn figure(n: f64) -> String {
    let digits = crate::words::js_round(n).max(0.0) as u64;
    let digits = digits.to_string();
    let mut out = String::new();
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 { out.push(','); }
        out.push(ch);
    }
    out
}

/// The chip's comparison, or nothing when only one pile carries lines.
pub fn breakdown_text(counts: &[BucketCount]) -> Option<String> {
    let with_lines: Vec<&BucketCount> = counts.iter().filter(|row| row.lines > 0.0).collect();
    if with_lines.len() < 2 { return None; }
    Some(with_lines.into_iter().map(|row| format!("{} {}", bucket_name(row.bucket), figure(row.lines))).collect::<Vec<_>>().join(" · "))
}

/// The card's hover explanation, including the exact rules behind each non-source bucket.
pub fn breakdown_title(counts: &[BucketCount], rules: Option<&BreakdownRules>) -> String {
    let defaults;
    let rules = match rules { Some(rules) => rules, None => { defaults = default_breakdown_rules(); &defaults } };
    let rows = counts.iter().filter(|row| row.lines > 0.0 || row.files > 0).map(|row| {
        let globs = match row.bucket { CodeBucket::Source => "everything else".to_string(), CodeBucket::Tests => rules.tests.join(", "), CodeBucket::Generated => rules.generated.join(", ") };
        format!("{}: {} file{}, +{} −{} ({globs})", bucket_name(row.bucket), figure(row.files as f64), if row.files == 1 { "" } else { "s" }, figure(row.added), figure(row.removed))
    }).collect::<Vec<_>>();
    format!("Lines changed against the fork point, by kind:\n{}", rows.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn file(path: &str, added: f64, removed: f64) -> BreakdownFile { BreakdownFile { path: path.into(), added, removed, binary: None } }

    #[test]
    fn reads_tests_from_names_and_folders() {
        for path in ["src/app.test.ts", "src/app.spec.tsx", "src/__tests__/app.ts", "tests/unit/app.ts", "app_test.go"] { assert_eq!(bucket_of(path, None), CodeBucket::Tests); }
        assert_eq!(bucket_of("src/app.ts", None), CodeBucket::Source);
    }

    #[test]
    fn reads_generated_files_and_platform_independent_paths() {
        for path in ["package-lock.json", "dist/web/index.js", "src/app.min.js", "Cargo.lock", "dist\\web\\index.js", "dist/out.test.js"] { assert_eq!(bucket_of(path, None), CodeBucket::Generated); }
    }

    #[test]
    fn configured_rules_replace_the_defaults() {
        let rules = BreakdownRules { tests: vec!["**/*_spec.rb".into()], generated: vec!["**/assets/**".into()] };
        assert_eq!(bucket_of("spec/models/user.rb", Some(&rules)), CodeBucket::Source);
        assert_eq!(bucket_of("app/models/user_spec.rb", Some(&rules)), CodeBucket::Tests);
        assert_eq!(bucket_of("src/assets/logo.svg", Some(&rules)), CodeBucket::Generated);
        assert_eq!(bucket_of("src/models/user.rb", Some(&rules)), CodeBucket::Source);
    }

    #[test]
    fn stars_stay_within_their_documented_boundaries() {
        assert!(matches_glob("a/b/c.ts", "**/*.ts"));
        assert!(matches_glob("c.ts", "**/*.ts"));
        assert!(!matches_glob("a/b/c.ts", "src/**"));
        assert!(matches_glob("src/app.ts", "src/*.ts"));
        assert!(!matches_glob("src/deep/app.ts", "src/*.ts"));
        assert!(matches_glob("build/anything/x.js", "build/"));
        assert!(!matches_glob("buildx/x.js", "build/"));
    }

    #[test]
    fn adds_counts_in_bucket_order_without_negative_lines() {
        let counts = breakdown(&[file("src/a.ts", 40.0, 2.0), file("src/b.ts", 10.0, 0.0), file("tests/a.test.ts", 30.0, 0.0), file("package-lock.json", 1200.0, 0.0)], None);
        assert_eq!(counts.iter().map(|row| (row.bucket, row.lines, row.files)).collect::<Vec<_>>(), vec![(CodeBucket::Source, 52.0, 2), (CodeBucket::Tests, 30.0, 1), (CodeBucket::Generated, 1200.0, 1)]);
        assert_eq!(breakdown(&[file("src/a.ts", 5.0, 0.0)], None).len(), 1);
        assert_eq!(breakdown(&[file("logo.png", 0.0, 0.0)], None)[0].files, 1);
        assert_eq!(breakdown(&[file("src/a.ts", -4.0, 3.0)], None)[0].lines, 3.0);
    }

    #[test]
    fn words_a_comparable_split_and_its_hover() {
        assert_eq!(breakdown_text(&breakdown(&[file("src/a.ts", 5.0, 0.0)], None)), None);
        let counts = breakdown(&[file("src/a.ts", 320.0, 0.0), file("tests/a.test.ts", 80.0, 0.0), file("yarn.lock", 1204.0, 0.0)], None);
        assert_eq!(breakdown_text(&counts).as_deref(), Some("Source 320 · Tests 80 · Generated 1,204"));
        assert!(breakdown_title(&counts, None).contains("Tests: 1 file, +80 −0 (**/*.test.*"));
        assert!(breakdown_title(&counts, None).contains("Source: 1 file, +320 −0 (everything else)"));
    }
}
