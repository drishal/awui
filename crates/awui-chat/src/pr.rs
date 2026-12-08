//! Pull-request reading, drafting, watch and CI-repair facts as a native view draws them.
//!
//! This pure model mirrors `PrTour.tsx` and the corresponding cards in `GitHubPanel.tsx`.
//! No `gh`, git, harness, HTTP or approval lives here. The server remains responsible for
//! current heads and fresh evidence: a stale reading guide never claims to be a new review.

use awui_client::{
    ApiError, GithubCheckState, PrDraft, PrSnapshot, PrTourFile, PrTourGuide, PrWatch, ToolDiff,
};

pub const TOUR_GUIDANCE: &str = "Source changes first, then tests, generated output, and mechanical files. A reading guide, not an approval.";
pub const TOUR_STALE: &str = "The PR has changed since this guide was made. Rebuild from the current head before judging it.";
pub const TOUR_EMPTY: &str =
    "No textual file changes to tour. Inspect binary or metadata changes on GitHub.";
pub const TOUR_TRUNCATED: &str =
    "This is a bounded reading view. Inspect the remaining changes before approving.";

/// The reading order is the server's. The last pile is derived, not substituted for a bucket.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrTourPile {
    Source,
    Tests,
    Generated,
    Mechanical,
}

impl PrTourPile {
    fn of(file: &PrTourFile) -> Self {
        if is_mechanical(&file.path) || is_configuration(&file.path) {
            Self::Mechanical
        } else {
            match file.bucket.as_str() {
                "tests" => Self::Tests,
                "generated" => Self::Generated,
                // A future bucket remains visible in the source-sized unknown group.
                _ => Self::Source,
            }
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Source => "Source",
            Self::Tests => "Tests",
            Self::Generated => "Generated",
            Self::Mechanical => "Mechanical",
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PrTourFileView {
    pub path: String,
    /// The exact source/tests/generated word sent by the server, for its progress row.
    pub bucket: String,
    pub progress: String,
    pub note: Option<String>,
    pub added: u64,
    pub removed: u64,
    /// Typed draw data; `None` means render `note`, not an empty textual diff.
    pub diff: Option<ToolDiff>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrTourPileView {
    pub pile: PrTourPile,
    pub label: &'static str,
    pub count: usize,
    pub files: Vec<PrTourFileView>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrTourView {
    pub pr: u32,
    pub title: String,
    pub summary: String,
    pub guidance: &'static str,
    pub stale: bool,
    pub stale_alert: Option<&'static str>,
    pub truncated: bool,
    pub truncation_note: Option<&'static str>,
    pub files: Vec<PrTourFileView>,
    pub piles: Vec<PrTourPileView>,
    pub empty_note: Option<&'static str>,
    pub head: String,
}

impl PrTourView {
    /// Preserve the server's order inside and across piles. Only the pile grouping is added.
    pub fn from_guide(guide: &PrTourGuide) -> Self {
        let count = guide.tour.files.len();
        let files: Vec<PrTourFileView> = guide
            .tour
            .files
            .iter()
            .enumerate()
            .map(|(at, file)| PrTourFileView {
                path: file.path.clone(),
                bucket: file.bucket.clone(),
                progress: format!("{} of {count} · {}", at + 1, file.bucket),
                note: file.note.clone(),
                added: file.diff.as_ref().map_or(0, |diff| diff.added),
                removed: file.diff.as_ref().map_or(0, |diff| diff.removed),
                diff: file.diff.clone(),
            })
            .collect();
        let order = [
            PrTourPile::Source,
            PrTourPile::Tests,
            PrTourPile::Generated,
            PrTourPile::Mechanical,
        ];
        // Select each rank sequentially; a raw source can follow generated output, as in the recorded guide.
        let piles = order
            .into_iter()
            .filter_map(|pile| {
                let rows = guide
                    .tour
                    .files
                    .iter()
                    .zip(&files)
                    .filter(|(file, _)| PrTourPile::of(file) == pile)
                    .map(|(_, file)| file.clone())
                    .collect::<Vec<_>>();
                (!rows.is_empty()).then(|| PrTourPileView {
                    pile,
                    label: pile.label(),
                    count: rows.len(),
                    files: rows,
                })
            })
            .collect();
        Self {
            pr: guide.tour.pr,
            title: guide.tour.title.clone(),
            summary: format!("#{} · {}", guide.tour.pr, guide.tour.title),
            guidance: TOUR_GUIDANCE,
            stale: guide.stale,
            stale_alert: guide.stale.then_some(TOUR_STALE),
            truncated: guide.tour.truncated,
            truncation_note: guide.tour.truncated.then_some(TOUR_TRUNCATED),
            empty_note: guide.tour.files.is_empty().then_some(TOUR_EMPTY),
            head: guide.tour.head.clone(),
            files,
            piles,
        }
    }

    pub fn file(&self, position: usize) -> Option<&PrTourFileView> {
        self.files
            .get(position.min(self.files.len().checked_sub(1)?))
    }
}

/// The same fallback PrTour draws when a binary/metadata file has no textual diff.
pub fn pr_tour_file_note(file: &PrTourFile) -> Option<&str> {
    file.diff.is_none().then(|| {
        file.note
            .as_deref()
            .unwrap_or("No text changes to render for this file. Inspect the full file on GitHub.")
    })
}

/// Port of `orderedTourFiles`'s MECHANICAL test. Case is ignored throughout.
fn is_mechanical(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    lower.contains("lock")
        || lower.contains("license")
        || lower.ends_with(".bundle.js")
        || lower.ends_with(".bundle.map")
        || lower
            .rsplit('/')
            .next()
            .is_some_and(|name| name.split('.').any(|part| part == "min"))
}

fn is_configuration(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    let name = lower.rsplit('/').next().unwrap_or("");
    name.starts_with("tsconfig")
        || [
            "vite.config.",
            "jest.config.",
            "eslint.config.",
            "prettier.config.",
        ]
        .iter()
        .any(|prefix| name.starts_with(prefix))
        || lower.split('/').any(|part| part == ".github")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrWatchAction {
    WaitForSession,
    Watch,
    Unwatch,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrWatchView {
    pub title: String,
    pub url: String,
    pub status_line: String,
    pub action: PrWatchAction,
    pub action_text: &'static str,
    pub owned: bool,
    pub delivered_count: Option<u64>,
    /// An actual last provider refusal; the watch stays active rather than being declared stopped.
    pub last_error: Option<String>,
    pub repair: Option<PrRepairView>,
}

impl PrWatchView {
    pub fn for_pr(watch: Option<&PrWatch>, pr_url: &str, has_session: bool) -> Self {
        let owned = watch.is_some_and(|watch| watch.url == pr_url);
        let action = match (has_session, owned) {
            (false, _) => PrWatchAction::WaitForSession,
            (true, false) => PrWatchAction::Watch,
            (true, true) => PrWatchAction::Unwatch,
        };
        let status_line = if owned {
            "This chat owns the watch. A real check or review change prompts it; repeated polls stay quiet.".to_string()
        } else {
            "One opt-in watch for this chat. Activity goes to you here, never to another workspace chat.".to_string()
        };
        Self {
            title: "Watch this PR".into(),
            url: pr_url.to_string(),
            status_line,
            action,
            action_text: match action {
                PrWatchAction::WaitForSession => {
                    "Wait for this chat's native session, then register."
                }
                PrWatchAction::Watch => "Watch this PR",
                PrWatchAction::Unwatch => "Unwatch this PR",
            },
            owned,
            delivered_count: watch.map(|watch| watch.delivered_count),
            last_error: watch.and_then(|watch| watch.last_error.clone()),
            repair: watch
                .filter(|_| owned)
                .map(|watch| PrRepairView::from_snapshot(&watch.last_snapshot)),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrDraftView {
    pub title: String,
    pub body: String,
    pub base: Option<String>,
    pub diff_cut: bool,
    pub attribution: String,
    pub note: String,
}

impl PrDraftView {
    pub fn from_draft(draft: &PrDraft) -> Self {
        let attribution = format!(
            "{}{}{}{}",
            draft.writer.harness_name,
            draft
                .writer
                .model
                .as_deref()
                .map(|model| format!(" · {model}"))
                .unwrap_or_default(),
            if draft.base.is_some() {
                ""
            } else {
                " · no diff: no such target branch"
            },
            if draft.diff_cut { " · diff cut" } else { "" },
        );
        Self {
            title: draft.title.clone(),
            body: draft.body.clone(),
            base: draft.base.clone(),
            diff_cut: draft.diff_cut,
            note: format!("Written by {attribution}. Read it before you create the pull request."),
            attribution,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrDraftError {
    pub code: String,
    pub message: String,
}

impl PrDraftError {
    /// Keep HTTP refusal codes and text distinct from locally unreadable/transport answers.
    pub fn from_error(error: &ApiError) -> Self {
        match error {
            ApiError::Http { code, message, .. } => Self {
                code: code.clone(),
                message: message.clone(),
            },
            ApiError::Transport(message) => Self {
                code: "transport".into(),
                message: message.clone(),
            },
            ApiError::Decode(message) => Self {
                code: "decode".into(),
                message: format!(
                    "The server's pull-request draft answer could not be read: {message}"
                ),
            },
        }
    }
}

/// A writer failure is a refusal, never an acceptable empty title/body draft.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PrDraftResult {
    Draft(PrDraftView),
    Refusal(PrDraftError),
}

impl PrDraftResult {
    pub fn from_response(response: &Result<PrDraft, ApiError>) -> Self {
        match response {
            Ok(draft) => Self::Draft(PrDraftView::from_draft(draft)),
            Err(error) => Self::Refusal(PrDraftError::from_error(error)),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PrRepairCheck {
    pub name: String,
    pub state: String,
    pub link: Option<String>,
    pub run_id: Option<String>,
}

/// Confirmed snapshot evidence only. CI logs remain in a repair chat's transcript, not this view.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PrRepairView {
    pub title: String,
    pub url: String,
    pub state: String,
    pub is_draft: bool,
    pub failing: Vec<PrRepairCheck>,
    pub failing_count: usize,
    pub review_excerpts: Vec<String>,
}

impl PrRepairView {
    pub fn from_snapshot(snapshot: &PrSnapshot) -> Self {
        let failing = snapshot
            .checks
            .iter()
            .filter(|check| pr_check_failed(&check.state))
            .map(|check| PrRepairCheck {
                name: check.name.clone(),
                state: pr_check_state(&check.state).to_string(),
                link: check.link.clone(),
                run_id: snapshot
                    .failing_runs
                    .iter()
                    .find(|run| run.name == check.name)
                    .and_then(|run| run.run_id.clone()),
            })
            .collect::<Vec<_>>();
        Self {
            title: snapshot.title.clone(),
            url: snapshot.url.clone(),
            state: snapshot.state.clone(),
            is_draft: snapshot.is_draft,
            failing_count: failing.len(),
            failing,
            review_excerpts: snapshot.review_excerpts.clone(),
        }
    }

    pub fn offer_description(&self, agent_name: &str) -> String {
        format!(
            "Start a new {agent_name} chat with the failing checks and their evidence. The agent fixes only those and reports local results; no push happens automatically."
        )
    }
}

pub fn pr_check_state(state: &GithubCheckState) -> &str {
    match state {
        GithubCheckState::Pass => "pass",
        GithubCheckState::Fail => "fail",
        GithubCheckState::Pending => "pending",
        GithubCheckState::Skipped => "skipped",
        GithubCheckState::Other(value) => value,
    }
}

pub fn pr_check_failed(state: &GithubCheckState) -> bool {
    let state = pr_check_state(state).to_ascii_lowercase();
    ["fail", "error", "cancel", "timeout"]
        .iter()
        .any(|word| state.contains(word))
}

#[cfg(test)]
mod tests {
    use super::*;
    use awui_client::{PrDraftRefusal, PrWatches};
    use serde_json::json;

    fn guide() -> PrTourGuide {
        serde_json::from_str(include_str!("../../awui-api/tests/fixtures/pr-tour.json")).unwrap()
    }

    fn watches() -> PrWatches {
        serde_json::from_str(include_str!(
            "../../awui-api/tests/fixtures/pr-watches.json"
        ))
        .unwrap()
    }

    fn file(path: &str, bucket: &str) -> PrTourFile {
        PrTourFile {
            path: path.into(),
            bucket: bucket.into(),
            ..Default::default()
        }
    }

    #[test]
    fn recorded_guide_groups_every_file_in_reading_order_and_keeps_stale_head_and_diffs() {
        let guide = guide();
        let view = PrTourView::from_guide(&guide);
        assert_eq!(
            (view.pr, view.summary.as_str()),
            (42, "#42 · Ordered auth work")
        );
        assert_eq!(view.head, "041009e1d6004fc2");
        assert_eq!(view.stale_alert, Some(TOUR_STALE));
        assert_eq!(view.truncation_note, None);
        assert_eq!(view.guidance, TOUR_GUIDANCE);
        assert_eq!(
            view.files
                .iter()
                .map(|file| file.path.as_str())
                .collect::<Vec<_>>(),
            [
                "src/core.ts",
                "tests/core.spec.ts",
                "dist/core.js",
                "package-lock.json",
                "tsconfig.json"
            ]
        );
        assert_eq!(view.files[0].progress, "1 of 5 · source");
        assert_eq!((view.files[0].added, view.files[0].removed), (1, 0));
        assert_eq!(view.files[0].diff, guide.tour.files[0].diff);
        assert_eq!(
            view.piles
                .iter()
                .map(|pile| (pile.label, pile.count))
                .collect::<Vec<_>>(),
            [
                ("Source", 1),
                ("Tests", 1),
                ("Generated", 1),
                ("Mechanical", 2)
            ]
        );
        let paths: Vec<_> = view.piles[3]
            .files
            .iter()
            .map(|file| file.path.as_str())
            .collect();
        assert_eq!(paths, ["package-lock.json", "tsconfig.json"]);
        assert_eq!(
            view.piles[3].files[1].bucket, "source",
            "configuration does not rewrite its recorded bucket"
        );
        assert_eq!(view.file(usize::MAX).unwrap().path, "tsconfig.json");
        let empty = PrTourView::from_guide(&PrTourGuide::default());
        assert!(empty.empty_note.is_some());
    }

    #[test]
    fn mechanical_and_configuration_paths_follow_server_precedence_not_filename_guesses() {
        for (path, expected) in [
            ("src/main.ts", PrTourPile::Source),
            ("test/check.js", PrTourPile::Source),
            ("src/main.test.ts", PrTourPile::Tests),
            ("dist/out.js", PrTourPile::Generated),
            ("src/thing.min.js", PrTourPile::Mechanical),
            ("src/admin.js", PrTourPile::Source),
            ("src/administer.js", PrTourPile::Source),
            ("LICENSES/readme.md", PrTourPile::Mechanical),
            ("tsconfig.json", PrTourPile::Mechanical),
            (".github/workflows/test.yml", PrTourPile::Mechanical),
            ("src/a.spec.ts", PrTourPile::Tests),
        ] {
            assert_eq!(
                PrTourPile::of(&file(
                    path,
                    if path.contains(".spec.") || path.contains(".test.") {
                        "tests"
                    } else if path.starts_with("dist/") {
                        "generated"
                    } else {
                        "source"
                    }
                )),
                expected,
                "{path}"
            );
        }
        assert_eq!(
            PrTourPile::of(&file("src/cfg.ts", "future_kind")),
            PrTourPile::Source
        );
        assert_eq!(
            PrTourPile::of(&file("src/admin.js", "source")),
            PrTourPile::Source
        );
        let mut empty = guide();
        empty.tour.files.clear();
        empty.tour.truncated = true;
        let empty = PrTourView::from_guide(&empty);
        assert_eq!(empty.empty_note, Some(TOUR_EMPTY));
        assert_eq!(empty.truncation_note, Some(TOUR_TRUNCATED));
        assert!(empty.file(0).is_none());
    }

    #[test]
    fn file_notes_are_used_only_when_there_is_no_text_diff() {
        let binary = file("assets/logo.png", "source");
        assert_eq!(
            pr_tour_file_note(&binary),
            Some("No text changes to render for this file. Inspect the full file on GitHub.")
        );
        let mut binary = PrTourFile {
            note: Some("Binary diff omitted; inspect it on GitHub".into()),
            ..binary
        };
        assert_eq!(
            pr_tour_file_note(&binary),
            Some("Binary diff omitted; inspect it on GitHub")
        );
        binary.diff = guide().tour.files[0].diff.clone();
        assert_eq!(pr_tour_file_note(&binary), None);
    }

    #[test]
    fn watch_owned_state_can_draw_its_snapshot_and_reverse_with_unwatch() {
        let watches = watches();
        let watch = &watches.watches[0];
        let view = PrWatchView::for_pr(Some(watch), &watch.url, true);
        assert_eq!(
            view.status_line,
            "This chat owns the watch. A real check or review change prompts it; repeated polls stay quiet."
        );
        assert_eq!(view.action, PrWatchAction::Unwatch);
        assert_eq!(view.action_text, "Unwatch this PR");
        assert!(view.owned);
        assert_eq!(view.delivered_count, Some(0));
        assert_eq!(view.repair.as_ref().unwrap().failing_count, 1);

        let other = PrWatchView::for_pr(None, &watch.url, false);
        assert_eq!(other.action, PrWatchAction::WaitForSession);
        assert_eq!(
            other.action_text,
            "Wait for this chat's native session, then register."
        );
        let available = PrWatchView::for_pr(None, &watch.url, true);
        assert_eq!(available.action, PrWatchAction::Watch);
        assert_eq!(
            available.status_line,
            "One opt-in watch for this chat. Activity goes to you here, never to another workspace chat."
        );
        assert!(available.repair.is_none());
    }

    #[test]
    fn draft_success_has_exact_attribution_and_refusals_are_never_empty_drafts() {
        let draft: PrDraft =
            serde_json::from_str(include_str!("../../awui-api/tests/fixtures/pr-draft.json"))
                .unwrap();
        let view = PrDraftView::from_draft(&draft);
        assert_eq!(
            view.note,
            "Written by Fake · fake/echo. Read it before you create the pull request."
        );
        assert_eq!(view.attribution, "Fake · fake/echo");
        assert_eq!(view.base.as_deref(), Some("main"));
        let mut no_base = draft;
        no_base.base = None;
        no_base.diff_cut = true;
        no_base.writer.model = None;
        assert_eq!(
            PrDraftView::from_draft(&no_base).note,
            "Written by Fake · no diff: no such target branch · diff cut. Read it before you create the pull request."
        );
        let error = ApiError::Http {
            status: 409,
            code: "writer_unavailable".into(),
            message: "Codex cannot write a pull request read-only".into(),
        };
        assert_eq!(
            PrDraftResult::from_response(&Err(error)),
            PrDraftResult::Refusal(PrDraftError {
                code: "writer_unavailable".into(),
                message: "Codex cannot write a pull request read-only".into()
            })
        );
        let recorded: PrDraftRefusal = serde_json::from_str(include_str!(
            "../../awui-api/tests/fixtures/pr-draft-refusal.json"
        ))
        .unwrap();
        assert_eq!(
            (recorded.code, recorded.error),
            (
                "writer_unavailable".into(),
                "Codex cannot write a pull request read-only".into()
            )
        );
        let decode = PrDraftError::from_error(&ApiError::Decode("unexpected EOF".into()));
        assert_eq!(decode.code, "decode");
        assert!(decode.message.contains("could not be read: unexpected EOF"));
        let transport = PrDraftError::from_error(&ApiError::Transport("offline".into()));
        assert_eq!(transport.code, "transport");
        assert_eq!(transport.message, "offline");
    }

    #[test]
    fn repair_filters_exact_failure_words_and_connects_the_recorded_run() {
        let watches = watches();
        let view = PrRepairView::from_snapshot(&watches.watches[0].last_snapshot);
        assert_eq!(view.failing_count, 1);
        assert_eq!(
            view.failing,
            [PrRepairCheck {
                name: "required verification".into(),
                state: "failure".into(),
                link: Some("https://github.com/example/repo/actions/runs/931".into()),
                run_id: Some("931".into()),
            }]
        );
        assert!(
            view.offer_description("Fake")
                .starts_with("Start a new Fake chat with the failing checks and their evidence.")
        );
        assert_eq!(view.review_excerpts, ["reviewer: First one"]);

        for state in [
            "fail",
            "FAILURE",
            "error",
            "CANCELLED",
            "TIMEOUT",
            "startup_error",
        ] {
            let check: awui_client::GithubCheck =
                serde_json::from_value(json!({"name":"check","state":state})).unwrap();
            assert!(pr_check_failed(&check.state), "{state}");
        }
        for state in [
            "pass",
            "pending",
            "skipped",
            "neutral",
            "blocking",
            "timed_out",
            "unknown",
        ] {
            let check: awui_client::GithubCheck =
                serde_json::from_value(json!({"name":"check","state":state})).unwrap();
            assert!(!pr_check_failed(&check.state), "{state}");
        }
        assert_eq!(pr_check_state(&awui_client::GithubCheckState::Fail), "fail");
        assert_eq!(
            pr_no_repair_reason(),
            "This PR has no reported failing checks right now"
        );
        let empty = PrRepairView::from_snapshot(&PrSnapshot::default());
        assert_eq!(empty.failing_count, 0);
    }
}

/// The Stack card's own wording, kept equal to GitHubPanel's explanation.
pub const PR_STACK_GUIDANCE: &str = "Merged bottom-up: each layer goes in after the one below it. Creating a stacked PR does not push or merge anything by itself.";

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PrStackLayerView {
    pub pr: u32,
    pub number: String,
    pub url: String,
    pub title: String,
    pub state: String,
    pub base_branch: String,
    pub target: String,
    pub checks: Option<String>,
}

/// Drawable stack facts only. Merge and archive remain deliberate client actions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrStackView {
    pub id: String,
    pub layers: Vec<PrStackLayerView>,
    pub guidance: &'static str,
    pub can_merge: bool,
}

impl PrStackView {
    /// The server sends newest first, which is the Stack card's row order. Do not reverse for merging here.
    pub fn from_stack(stack: &awui_client::PrStack) -> Self {
        Self {
            id: stack.id.clone(),
            layers: stack.layers.iter().map(|layer| {
                let passed = layer.checks.iter().filter(|check| pr_check_state(&check.state) == "pass").count();
                PrStackLayerView {
                    pr: layer.pr,
                    number: format!("#{}", layer.pr),
                    url: layer.url.clone(),
                    title: layer.title.clone(),
                    state: layer.state.to_lowercase(),
                    base_branch: layer.base_branch.clone(),
                    target: format!("→ {}", layer.base_branch),
                    checks: (!layer.checks.is_empty()).then(|| format!("{passed}/{} checks", layer.checks.len())),
                }
            }).collect(),
            guidance: PR_STACK_GUIDANCE,
            can_merge: stack.layers.iter().any(|layer| matches!(layer.state.as_str(), "OPEN" | "DRAFT")),
        }
    }
}


#[cfg(test)]
mod stack_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn stack_preserves_server_order_and_derives_only_the_panels_facts() {
        let stacks: awui_client::PrStacks = serde_json::from_str(include_str!("../../awui-api/tests/fixtures/pr-stack.json")).unwrap();
        let mut stack = stacks.stacks.into_iter().next().unwrap();
        stack.layers[0].state = "DRAFT".into();
        stack.layers[0].checks[0].state = awui_client::GithubCheckState::Other("FAILURE".into());
        stack.layers[0].checks.push(serde_json::from_value(json!({"name":"lint","state":"pass","link":null})).unwrap());
        stack.layers[1].state = "MERGED".into();
        stack.layers[1].checks.clear();
        stack.layers[2].state = "CLOSED".into();

        let view = PrStackView::from_stack(&stack);
        assert_eq!(view.guidance, PR_STACK_GUIDANCE);
        assert!(view.can_merge);
        assert_eq!(view.layers.iter().map(|layer| layer.number.as_str()).collect::<Vec<_>>(), ["#105", "#104", "#103"]);
        assert_eq!(view.layers[0].state, "draft");
        assert_eq!(view.layers[0].title, "PR 105");
        assert_eq!(view.layers[0].url, "https://github.com/example/repo/pull/105");
        assert_eq!(view.layers[0].target, "→ layer-2");
        assert_eq!(view.layers[0].checks.as_deref(), Some("1/2 checks"));
        assert_eq!(view.layers[1].state, "merged");
        assert_eq!(view.layers[1].checks, None);

        stack.layers[0].state = "BLOCKED".into();
        assert!(!PrStackView::from_stack(&stack).can_merge);
        stack.layers[0].state = "draft".into();
        assert!(!PrStackView::from_stack(&stack).can_merge, "GitHub lifecycle words are uppercase on the wire");
        assert!(!PrStackView::from_stack(&awui_client::PrStack::default()).can_merge);
    }
}

/// The server's refusal when no snapshot row qualifies for a repair offer.
pub fn pr_no_repair_reason() -> &'static str {
    "This PR has no reported failing checks right now"
}
