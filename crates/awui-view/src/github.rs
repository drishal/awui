//! GitHub's server-confirmed branch, pull request and CI facts as a native panel draws them.
//!
//! This is pure: no `gh`, git, HTTP or draft form state belongs here. The server's refusal rules decide
//! which actions a client may offer; raw check states remain visible even when this build does not know them.

use awui_client::{GithubCheck, GithubCheckState, GithubStatus, PullRequestRef, PullRequestState};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PrView {
    /// The number GitHub supplied or the `/pull/N` URL names; None cannot name a real PR.
    pub number: Option<u64>,
    pub title: String,
    /// The panel's state word: `draft` takes precedence over GitHub's `open`.
    pub state: String,
    pub draft: bool,
    pub url: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CheckState {
    Pass,
    Fail,
    Pending,
    Skipped,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CheckView {
    pub name: String,
    pub state: CheckState,
    /// The server's exact state word, not a substituted status. Unrecognized values remain drawable.
    pub detail: String,
    /// The check run's page on the host (`gh`'s link), when the server reported one; the panel's per-check "View" link.
    pub link: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GithubView {
    /// None represents a detached HEAD, as the panel's branch row does.
    pub branch: Option<String>,
    pub remote_ahead: u64,
    /// The current server does not report behind; a missing field therefore stays zero.
    pub remote_behind: u64,
    pub pr: Option<PrView>,
    pub checks: Vec<CheckView>,
    pub summary: String,
    pub can_push: bool,
    pub can_create_pr: bool,
    pub refusal: Option<String>,
}

impl GithubView {
    /// Build from the three route responses. Empty form fields belong to the native composer;
    /// `github` is the confirmed PR/check availability (`available && notGitHub == null` in TSX).
    /// Status alone cannot prove that a remote is a supported GitHub host.
    pub fn from_responses(status: &GithubStatus, pr: Option<&PullRequestRef>, checks: &[GithubCheck], github: bool) -> Self {
        let refusal = (!status.available).then(|| {
            status.reason.clone().unwrap_or_else(|| "GitHub is not available on this machine. Install gh and log in on the server.".into())
        });
        let checks: Vec<CheckView> = checks.iter().map(|check| {
            let detail = state_words(&check.state);
            let recognized = detail.to_ascii_lowercase();
            // `gh` names buckets pass/fail, while a raw check run can say SUCCESS/FAILURE.
            let state = if is_failure(&recognized) {
                CheckState::Fail
            } else if matches!(check.state, GithubCheckState::Pass) || recognized == "success" || recognized == "pass" {
                CheckState::Pass
            } else if matches!(check.state, GithubCheckState::Skipped) || recognized == "neutral" || recognized == "skipped" {
                CheckState::Skipped
            } else {
                // Unknown future words stay pending instead of being claimed as passes.
                CheckState::Pending
            };
            CheckView { name: check.name.clone(), state, detail, link: check.link.clone().filter(|link| !link.is_empty()) }
        }).collect();
        // Failure is a row status; it does not control a row's position in GitHub's report.
        let passed = checks.iter().filter(|check| check.state == CheckState::Pass).count();
        let failing = checks.iter().filter(|check| check.state == CheckState::Fail).count();
        let summary = format!("{passed} passed, {failing} failing");
        let detached = status.branch.is_none();
        Self {
            branch: status.branch.clone(),
            remote_ahead: status.remote_ahead,
            remote_behind: status.remote_behind,
            pr: pr.map(pr_view),
            checks,
            summary,
            // Push has the panel's availability + branch rule; the server also refuses a missing remote.
            can_push: status.available && status.branch.is_some() && refusal.is_none(),
            // Create additionally requires a GitHub remote; ordinary git push still works on other hosts.
            can_create_pr: !detached && status.available && github && refusal.is_none(),
            refusal,
        }
    }

    /// Keep readable rows when a request fails. Ordinary git push remains on other hosts.
    pub fn with_remote_refusal(mut self, reason: String) -> Self {
        self.refusal = Some(reason);
        self.can_create_pr = false;
        self
    }
}

fn state_words(state: &GithubCheckState) -> String {
    match state {
        GithubCheckState::Pass => "pass".into(),
        GithubCheckState::Fail => "fail".into(),
        GithubCheckState::Pending => "pending".into(),
        GithubCheckState::Skipped => "skipped".into(),
        GithubCheckState::Other(value) => value.clone(),
    }
}

/// Match both gh's `timed_out` and a raw `timeout` without constructing a regular expression.
fn is_failure(state: &str) -> bool {
    let state = state.to_ascii_lowercase();
    ["fail", "error", "cancel", "time"].iter().any(|word| state.contains(word))
}

fn pr_view(pr: &PullRequestRef) -> PrView {
    let number = pr.number.or_else(|| pr.url.strip_prefix("https://").and_then(|url| url.rsplit_once("/pull/")).and_then(|(_, tail)| tail.parse().ok()));
    let state = if pr.is_draft {
        "draft".into()
    } else {
        match &pr.state {
            PullRequestState::Open => "open".into(),
            PullRequestState::Closed => "closed".into(),
            PullRequestState::Merged => "merged".into(),
            PullRequestState::Other(value) => value.to_ascii_lowercase(),
        }
    };
    PrView { number, title: pr.title.clone(), state, draft: pr.is_draft, url: pr.url.clone() }
}

#[cfg(test)]
mod tests {
    use awui_client::{GithubChecks, GithubPrResponse};
    use serde_json::json;

    use super::*;

    fn responses(status: serde_json::Value, pr: serde_json::Value, checks: serde_json::Value) -> (GithubStatus, Option<PullRequestRef>, Vec<GithubCheck>) {
        let status = serde_json::from_value(status).unwrap();
        let pr: GithubPrResponse = serde_json::from_value(json!({"pr": pr})).unwrap();
        let checks: GithubChecks = serde_json::from_value(checks).unwrap();
        (status, pr.pr, checks.checks)
    }

    #[test]
    fn real_route_shapes_word_the_tally_and_preserve_server_order() {
        let (status, pr, checks) = responses(
            json!({"available":true,"branch":"feature-audit","upstream":"origin/feature-audit","ahead":2,"remoteBehind":1,"remoteUrl":"https://github.com/example/repo"}),
            json!({"url":"https://github.com/example/repo/pull/42","title":"Audit","state":"OPEN","isDraft":true}),
            json!({"checks":[{"name":"tests","state":"pass","link":"https://github.com/example/repo/actions/42"},{"name":"docs","state":"pending","link":null},{"name":"lint","state":"fail","link":null},{"name":"e2e","state":"TIMED_OUT","link":null},{"name":"beta","state":"SUCCESS","link":null}]}),
        );
        let view = GithubView::from_responses(&status, pr.as_ref(), &checks, true);
        assert_eq!(view.summary, "2 passed, 2 failing");
        assert_eq!(view.checks.iter().map(|check| check.name.as_str()).collect::<Vec<_>>(), ["tests", "docs", "lint", "e2e", "beta"]);
        assert_eq!(view.checks[2], CheckView { name: "lint".into(), state: CheckState::Fail, detail: "fail".into(), link: None });
        assert_eq!(view.checks[3], CheckView { name: "e2e".into(), state: CheckState::Fail, detail: "TIMED_OUT".into(), link: None });
        assert_eq!(view.checks[4], CheckView { name: "beta".into(), state: CheckState::Pass, detail: "SUCCESS".into(), link: None });
        // The one check `gh` linked carries its page; the rest stay linkless.
        assert_eq!(view.checks[0].link.as_deref(), Some("https://github.com/example/repo/actions/42"));
        assert_eq!(view.checks[2].link, None);
        assert_eq!(view.pr.unwrap(), PrView { number: Some(42), title: "Audit".into(), state: "draft".into(), draft: true, url: "https://github.com/example/repo/pull/42".into() });
        assert_eq!((view.remote_ahead, view.remote_behind), (2, 1));
        assert!(view.can_push && view.can_create_pr);
        assert_eq!(view.refusal, None);
    }

    #[test]
    fn unavailable_detached_and_foreign_projects_disable_the_right_actions() {
        let (status, pr, checks) = responses(json!({"available":false,"reason":"gh is not logged in","branch":null,"upstream":null,"ahead":0,"remoteUrl":null}), json!(null), json!({"checks":[]}));
        let unavailable = GithubView::from_responses(&status, pr.as_ref(), &checks, false);
        assert!(!unavailable.can_push && !unavailable.can_create_pr);
        assert_eq!(unavailable.refusal.as_deref(), Some("gh is not logged in"));
        assert_eq!(unavailable.summary, "0 passed, 0 failing");
        assert_eq!(unavailable.branch, None);

        let (status, pr, checks) = responses(json!({"available":true,"branch":"main","upstream":"origin/main","ahead":0,"remoteUrl":"git@gitlab.com:example/repo.git"}), json!(null), json!({"checks":[]}));
        let foreign = GithubView::from_responses(&status, pr.as_ref(), &checks, false).with_remote_refusal("Pull requests and checks need a GitHub remote".into());
        // A non-GitHub refusal leaves ordinary git push available, like the TSX note says.
        assert!(foreign.can_push);
        assert!(!foreign.can_create_pr);

        let (status, pr, checks) = responses(json!({"available":true,"branch":null,"upstream":null,"ahead":0,"remoteUrl":"https://github.com/example/repo"}), json!(null), json!({"checks":[]}));
        let detached = GithubView::from_responses(&status, pr.as_ref(), &checks, true);
        assert!(!detached.can_push);
        assert!(!detached.can_create_pr);
    }

    #[test]
    fn check_words_and_a_failed_read_do_not_invent_passes_or_action_permission() {
        let skipped: GithubChecks = serde_json::from_value(json!({"checks":[{"name":"lint","state":"cancelled"},{"name":"net","state":"START_UP_ERROR"},{"name":"optional","state":"skipped"}]})).unwrap();
        let status = GithubStatus { available: true, branch: Some("main".into()), remote_url: Some("https://github.com/example/repo".into()), ..Default::default() };
        let view = GithubView::from_responses(&status, None, &skipped.checks, true).with_remote_refusal("no_github_remote: no remote".into());
        assert_eq!(view.summary, "0 passed, 2 failing");
        assert_eq!(view.checks[2], CheckView { name: "optional".into(), state: CheckState::Skipped, detail: "skipped".into(), link: None });
        assert_eq!(view.checks[1].detail, "START_UP_ERROR");
        assert!(view.can_push && !view.can_create_pr);
        assert_eq!(view.pr, None);
    }

    #[test]
    fn actual_binary_states_have_four_buckets_and_unknown_actions_stay_unreadable() {
        let checks: GithubChecks = serde_json::from_value(json!({"checks":[{"name":"lint","state":"PENDING"},{"name":"optional","state":"SKIPPED"},{"name":"build","state":"PASS"},{"name":"e2e","state":"FAIL"}]})).unwrap();
        let status: GithubStatus = serde_json::from_value(json!({"available":true,"branch":"main"})).unwrap();
        let view = GithubView::from_responses(&status, None, &checks.checks, true);
        // PR creation cannot require an already-fetched branch, which TSX does not inspect.
        assert!(view.can_push && view.can_create_pr);
        assert_eq!(view.summary, "1 passed, 1 failing");
        assert_eq!(view.checks.iter().map(|check| (check.name.as_str(), check.state)).collect::<Vec<_>>(), [("lint", CheckState::Pending), ("optional", CheckState::Skipped), ("build", CheckState::Pass), ("e2e", CheckState::Fail)]);
        let unreadable = PullRequestRef { url: "https://github.com/example/repo/pull/42/files".into(), title: "Wrong tail".into(), ..Default::default() };
        assert_eq!(pr_view(&unreadable).number, None);
        let unknown = GithubCheck { name: "new-kind".into(), state: GithubCheckState::Other("QUEUED".into()), link: None };
        let view = GithubView::from_responses(&status, None, &[unknown], true);
        assert_eq!(view.checks[0].state, CheckState::Pending);
        assert_eq!(view.checks[0].detail, "QUEUED");
    }
}
