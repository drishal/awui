//! The GitHub panel's words from `src/shared/github-words.ts`: failing checks, their tally, a PR number from its URL,
//! upstream distance, stack layer words, mergeability and merge refusals. Pure; no `gh`, HTTP, or draft form state.

use awui_client::{GithubCheck, GithubCheckState, PrStack, PrStackLayer, PrStackRefusal};
use serde::{Deserialize, Serialize};

/// A check that has not passed and is not merely queued.
pub fn check_failed(state: &str) -> bool {
    let lower = state.to_lowercase();
    ["fail", "error", "cancel", "timeout"].iter().any(|word| lower.contains(word))
}

fn check_state(state: &GithubCheckState) -> String {
    match state { GithubCheckState::Pass => "pass".into(), GithubCheckState::Fail => "fail".into(), GithubCheckState::Pending => "pending".into(), GithubCheckState::Skipped => "skipped".into(), GithubCheckState::Other(state) => state.clone() }
}

/// Passed, failed and total checks, with the failing names in their original order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckTally { pub pass: usize, pub fail: usize, pub total: usize, pub failing: Vec<String> }

/// Count exactly `pass` as passing and retain the names of checks matching the failing rule.
pub fn check_tally(checks: &[GithubCheck]) -> CheckTally {
    let failing = checks.iter().filter(|check| check_failed(&check_state(&check.state))).map(|check| check.name.clone()).collect::<Vec<_>>();
    CheckTally { pass: checks.iter().filter(|check| matches!(check.state, GithubCheckState::Pass)).count(), fail: failing.len(), total: checks.len(), failing }
}

/// The one line a header shows for the checks, including failing names.
pub fn check_words(checks: &[GithubCheck]) -> String {
    if checks.is_empty() { return "No reported checks are available for the current PR.".into(); }
    let tally = check_tally(checks);
    let base = format!("{}/{} checks passing", tally.pass, tally.total);
    if tally.failing.is_empty() { base } else { format!("{base} · failing: {}", tally.failing.join(", ")) }
}

/// The PR number a URL ends with (`/pull/42`), or `None` when it names none. Its value has JavaScript double precision.
pub fn pr_number_of(url: &str) -> Option<f64> {
    let tail = url.rsplit_once("/pull/")?.1;
    if tail.is_empty() || !tail.bytes().all(|byte| byte.is_ascii_digit()) { return None; }
    let number = tail.parse::<f64>().ok()?;
    number.is_finite().then_some(number)
}

/// The branch's sync as the web panel writes it.
pub fn upstream_words(upstream: Option<&str>, ahead: f64) -> String {
    if upstream.is_none_or(str::is_empty) { return "No upstream yet. The first push sets it to the current branch on origin.".into(); }
    if ahead == 0.0 { return "Everything recorded on the upstream branch.".into(); }
    format!("{} local commit{} not on upstream.", crate::words::js_number_to_string(ahead), if ahead == 1.0 { "" } else { "s" })
}

/// A stack layer's state in one word for the panel's colours. JavaScript preserves Unicode case conversion here.
pub fn layer_word(state: &str) -> String {
    match state.to_uppercase().as_str() { "OPEN" => "open".into(), "MERGED" => "merged".into(), "CLOSED" => "closed".into(), "DRAFT" => "draft".into(), _ => state.to_lowercase() }
}

/// A layer's checks as the row shows them, only when some are reported.
pub fn layer_checks(layer: &PrStackLayer) -> String {
    if layer.checks.is_empty() { String::new() } else { format!("{}/{} checks", layer.checks.iter().filter(|check| matches!(check.state, GithubCheckState::Pass)).count(), layer.checks.len()) }
}

/// Whether a stack still has an open or draft layer a merge can land.
pub fn mergeable(stack: &PrStack) -> bool { stack.layers.iter().any(|layer| matches!(layer.state.as_str(), "OPEN" | "DRAFT")) }

/// What a merge left behind: the layer that would not merge, then checkout archive refusals.
pub fn merge_notes(refusal: Option<&PrStackRefusal>, archive_refusals: &[PrStackRefusal]) -> String {
    refusal.map(|refusal| format!("#{} could not be merged: {}", refusal.pr, refusal.message)).into_iter().chain(archive_refusals.iter().map(|refusal| format!("#{}'s checkout could not be archived: {}", refusal.pr, refusal.message))).collect::<Vec<_>>().join(" · ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn check(name: &str, state: &str) -> GithubCheck { serde_json::from_value(json!({"name":name,"state":state,"link":null})).unwrap() }
    fn layer(state: &str) -> PrStackLayer { serde_json::from_value(json!({"pr":1,"url":"","title":"","state":state,"baseBranch":"main","headBranch":"t","checks":[]})).unwrap() }

    #[test]
    fn counts_what_passed_and_names_what_failed() {
        let checks = [check("build", "pass"), check("lint", "fail"), check("deploy", "failure"), check("e2e", "cancel"), check("docs", "pending")];
        assert_eq!(check_tally(&checks), CheckTally { pass: 1, fail: 3, total: 5, failing: vec!["lint".into(), "deploy".into(), "e2e".into()] });
        assert_eq!(check_words(&checks[..2]), "1/2 checks passing · failing: lint");
        assert_eq!(check_words(&checks[..1]), "1/1 checks passing");
        assert_eq!(check_words(&[]), "No reported checks are available for the current PR.");
        assert!(!check_failed("pending"));
        assert!(check_failed("TIMEOUT"));
    }

    #[test]
    fn reads_a_pr_number_from_its_complete_url() {
        assert_eq!(pr_number_of("https://github.com/acme/repo/pull/42"), Some(42.0));
        assert_eq!(pr_number_of("https://github.com/acme/repo/pull/42/files"), None);
        assert_eq!(pr_number_of(""), None);
    }

    #[test]
    fn words_the_branch_distance_and_a_stack_lifecycle() {
        assert!(upstream_words(None, 0.0).contains("No upstream yet"));
        assert_eq!(upstream_words(Some("origin/main"), 0.0), "Everything recorded on the upstream branch.");
        assert_eq!(upstream_words(Some("origin/main"), 1.0), "1 local commit not on upstream.");
        assert_eq!(upstream_words(Some("origin/main"), 3.0), "3 local commits not on upstream.");
        assert_eq!(layer_word("OPEN"), "open");
        assert_eq!(layer_word("MERGED"), "merged");
        assert_eq!(layer_word("UNKNOWN"), "unknown");
        let stack = |state: &str| PrStack { layers: vec![layer(state)], ..Default::default() };
        assert!(!mergeable(&PrStack::default()));
        assert!(!mergeable(&stack("MERGED")));
        assert!(mergeable(&stack("OPEN")));
    }

    #[test]
    fn words_merge_refusals_in_their_original_order() {
        let refusal = PrStackRefusal { pr: 7, message: "not mergeable".into(), ..Default::default() };
        let archive = PrStackRefusal { pr: 8, message: "dirty tree".into(), ..Default::default() };
        assert_eq!(merge_notes(Some(&refusal), &[archive]), "#7 could not be merged: not mergeable · #8's checkout could not be archived: dirty tree");
        assert_eq!(merge_notes(None, &[]), "");
    }
}

