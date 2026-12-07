//! What a settled call's output says it was (`src/shared/output-facts.ts`), as far as the row's
//! family needs it.
//!
//! The reference reads a command's output for a dozen facts (a tally, compiler counts, git, an
//! install, a PR url, a JSON array) and gives the row a family from it: a command that ran a test
//! runner is a *test*, not a command. The web client computes those facts in the browser, but it
//! prefers a `toolKind` the server states — so the server has to state the one fact the family
//! needs, or every test run draws as a plain command. That is exactly what happened: the chip read
//! "1 read, 1 command" for a Vitest run.
//!
//! **Ported:** the runners' summaries — Vitest and Jest (`Tests  1 failed | 1 passed (2)`,
//! `Tests:       3 passed, 3 total`), Playwright (`Test Files`, `3 passed (5.2s)`), pytest
//! (`=== 1 failed, 2 passed in 0.51s ===`) and cargo/go (`test result: FAILED. …`).
//! **Not ported:** every other fact the reference extracts (compiler counts, git, installs, a PR
//! url, JSON arrays, and the `candidates` a decision picks among). This module answers one
//! question, so it says nothing it cannot support.

/// The family a settled call's output names, when it names one.
pub fn parsed_kind(output: &str, category: &str) -> Option<&'static str> {
    // Only a command can be a test run: a read of a test file is still a read.
    if category != "command" && category != "other" {
        return None;
    }
    if is_test_summary(output) {
        return Some("test");
    }
    None
}

/// A runner's summary line. Each runner prints one; a file that merely mentions tests does not.
fn is_test_summary(text: &str) -> bool {
    text.lines().any(|line| {
        let line = line.trim();
        // Vitest and Jest: "Tests  1 failed | 1 passed (2)" or "Tests:       3 passed, 3 total".
        let vitest = line.starts_with("Tests") && (line.ends_with(')') || line.ends_with("total"));
        // Playwright: "Test Files  1 failed (1)" and its "3 passed (5.2s)" line.
        let playwright = line.starts_with("Test Files")
            || (line.ends_with(')')
                && ["passed", "failed", "flaky"].iter().any(|word| line.contains(word))
                && line.split_whitespace().next().is_some_and(|first| first.parse::<f64>().is_ok()));
        // pytest: "=== 1 failed, 2 passed in 0.51s ===".
        let pytest = line.starts_with("===") && line.contains(" in ") && (line.contains("passed") || line.contains("failed"));
        // cargo and go: "test result: FAILED. 1 passed; 0 failed" / "ok   pkg  0.01s".
        let cargo = line.starts_with("test result:") && (line.contains("passed") || line.contains("failed"));
        vitest || playwright || pytest || cargo
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vitest_and_jest_summaries_are_test_runs() {
        let vitest = " RUN  v5.0.3 /work\n\n \u{276f} tests/unit/sum.test.ts (2 tests | 1 failed) 10ms\n\n Test Files  1 failed (1)\n      Tests  1 failed | 1 passed (2)\n   Duration  220ms";
        assert_eq!(parsed_kind(vitest, "command"), Some("test"));
        assert_eq!(parsed_kind("Tests:       3 passed, 3 total", "command"), Some("test"));
    }

    #[test]
    fn playwright_pytest_and_cargo_summaries_are_test_runs() {
        assert_eq!(parsed_kind("  Test Files  1 passed (1)\n  3 passed (5.2s)", "command"), Some("test"));
        assert_eq!(parsed_kind("=== 1 failed, 2 passed in 0.51s ===", "command"), Some("test"));
        assert_eq!(parsed_kind("test result: FAILED. 1 passed; 1 failed; 0 ignored", "command"), Some("test"));
    }

    #[test]
    fn other_output_says_nothing_and_only_a_command_can_be_a_test() {
        assert_eq!(parsed_kind("# Fake README\nhello", "command"), None);
        assert_eq!(parsed_kind("a file that mentions Tests in passing", "command"), None);
        // A read of a test file is a read: its category rules it out before the text is read.
        let vitest = " Tests  1 failed | 1 passed (2)";
        assert_eq!(parsed_kind(vitest, "read"), None);
    }
}
