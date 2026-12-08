//! The words and numbers a delegated task's row carries: the chip's state, who runs it, its last line,
//! its clock, the group's count line, and the integration review's actions. The panel supplies names and clocks.

use crate::turn_time::format_span;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// A delegated task as its row needs it. `extra` keeps protocol fields this view does not inspect.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct DelegatedTaskView {
    pub id: String,
    pub parent_chat_id: String,
    pub child_chat_id: Option<String>,
    pub title: String,
    pub harness_id: String,
    pub model: Option<String>,
    pub role: String,
    pub profile: Option<String>,
    pub depth: f64,
    pub state: String,
    pub outcome: Option<String>,
    pub created_at: f64,
    pub ended_at: Option<f64>,
    pub activity: Option<String>,
    pub result: Option<TaskResult>,
    pub asking: Option<String>,
    pub scope: Option<TaskScope>,
    pub reviewable: bool,
    pub host: Option<String>,
    #[serde(flatten)]
    pub extra: serde_json::Map<String, Value>,
}

/// A child's bounded result.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TaskResult { pub final_text: String, pub error: Option<String>, pub usage: Option<Value> }

/// The guard's assignment and what it saw.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TaskScope { pub globs: Vec<String>, pub scratch_dir: Option<String>, pub attempted: usize, pub blocked: usize, pub landed: usize, pub recent: Vec<String> }

/// How much of "harness · model · role" a row carries.
const META_CHARS: usize = 42;

/// The mesh peer a remote task runs on, as a row shows it: "@lab-vm-3".
pub fn host_badge(task: &DelegatedTaskView) -> Option<String> { task.host.as_deref().filter(|host| !host.is_empty()).map(|host| format!("@{host}")) }

/// The agent behind a task: harness, host, model, role, and profile, cropped by whole facts where possible.
pub fn meta_text(task: &DelegatedTaskView, harness_name: impl Fn(&str) -> String) -> String {
    let mut parts = [Some(harness_name(&task.harness_id)), host_badge(task), task.model.clone(), (!task.role.is_empty()).then(|| task.role.clone()), task.profile.clone()].into_iter().flatten().filter(|part| !part.is_empty()).collect::<Vec<_>>();
    for drop in [task.profile.clone(), task.model.clone(), host_badge(task)] {
        if parts.join(" · ").chars().count() <= META_CHARS { break; }
        if let Some(drop) = drop { if let Some(index) = parts.iter().position(|part| *part == drop).filter(|index| *index > 0) { parts.remove(index); } }
    }
    bound(&parts.join(" · "), META_CHARS)
}

/// The chip's class: a finished outcome, else its live state.
pub fn state_class(task: &DelegatedTaskView) -> String {
    if task.state == "result_available" { task.outcome.clone().unwrap_or_else(|| "interrupted".into()) } else { task.state.clone() }
}

fn bound(text: &str, max: usize) -> String { if crate::strings::utf16_len(text) > max { format!("{}…", crate::strings::utf16_slice(text, 0, max - 1)) } else { text.into() } }

/// The chip's words: an outcome once a task has finished, else what it is doing.
pub fn state_words(task: &DelegatedTaskView) -> &'static str {
    if task.state == "result_available" {
        return match task.outcome.as_deref() { Some("done") => "Done", Some("failed") => "Failed", Some("cancelled") => "Cancelled", _ => "Interrupted" };
    }
    if task.state == "working" { "Working" } else { "Waiting" }
}

/// What the row says under its title: the child's own last line, its question, or its answer's first line.
pub fn task_line(task: &DelegatedTaskView) -> Option<String> {
    if let Some(asking) = &task.asking { return Some(format!("Asks: {asking}")); }
    if let Some(activity) = &task.activity { return Some(activity.clone()); }
    let result = task.result.as_ref()?;
    if let Some(error) = &result.error { return Some(error.clone()); }
    result.final_text.split('\n').find(|line| !crate::strings::trim_js(line).is_empty()).map(crate::strings::trim_js).map(Into::into)
}

/// How long a task has run, or how long it took.
pub fn task_elapsed(task: &DelegatedTaskView, now: f64) -> String { format_span(task.ended_at.unwrap_or(now) - task.created_at) }

/// "1 working · 2 done": the group's meta line, or null when every row has ended.
pub fn tasks_meta(tasks: &[DelegatedTaskView]) -> Option<String> {
    let working = tasks.iter().filter(|task| matches!(task.state.as_str(), "working" | "waiting_for_user" | "waiting_for_children")).count();
    let done = tasks.iter().filter(|task| task.state == "result_available").count();
    let parts = [(working > 0).then(|| format!("{working} working")), (done > 0).then(|| format!("{done} finished"))];
    let joined = parts.into_iter().flatten().collect::<Vec<_>>().join(" · ");
    (!joined.is_empty()).then_some(joined)
}

/// The write scope a worker was held to: its globs and its private scratch folder, if any.
pub fn scope_words(task: &DelegatedTaskView) -> Option<String> {
    let scope = task.scope.as_ref()?;
    let where_ = if scope.globs.is_empty() { "anywhere in the project".into() } else { scope.globs.join(", ") };
    Some(scope.scratch_dir.as_ref().map_or_else(|| format!("Scope {where_}"), |scratch| format!("Scope {where_} · scratch {scratch}")))
}

/// How many out-of-scope writes the guard stopped before they ran, and how many only landed as a report.
pub fn guard_words(task: &DelegatedTaskView) -> Option<String> {
    let scope = task.scope.as_ref()?;
    if scope.attempted == 0 { return None; }
    let mut parts = Vec::new();
    if scope.blocked > 0 { parts.push(format!("{} blocked before it ran", scope.blocked)); }
    if scope.landed > 0 { parts.push(format!("{} landed and reported", scope.landed)); }
    if parts.is_empty() { parts.push(format!("{} seen", scope.attempted)); }
    Some(format!("Out of scope: {}{}", parts.join(" · "), scope.recent.first().map_or_else(String::new, |recent| format!(" · {recent}"))))
}

/// The two writes a review record can carry: applied into the lead checkout, or kept without applying.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReviewRecordFacts { pub decision: String, pub note: String, pub by: String, pub at: f64 }

/// A task's integration as its review screen needs it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewFacts {
    pub review: Option<ReviewRecordFacts>,
    pub applied_at: Option<f64>,
    pub discarded_at: Option<f64>,
    /// Whether the recorded heads still stand; null when they could not be read.
    pub heads_match: Option<bool>,
    pub reason: Option<String>,
}

/// What the review screen says about the patch before it offers anything.
pub fn review_words(facts: &ReviewFacts) -> String {
    if facts.applied_at.is_some() { return "Approved and applied into the lead checkout. The lead's files changed; no further automatic integration runs here. Undo apply reverses that patch while the checkout still holds exactly it.".into(); }
    if facts.discarded_at.is_some() { return "Reviewed without applying. The managed worktree stays until you clean it up.".into(); }
    if facts.heads_match == Some(false) { return format!("Cannot apply yet: {}. Open the worktree to inspect it.", facts.reason.as_deref().unwrap_or("a recorded head moved")); }
    "The worker finished in its own checkout. Choose whether to apply its patch, or keep it without applying. Nothing starts until you choose.".into()
}

/// One thing a review screen can do, and whether it may right now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewAction {
    pub id: String,
    pub label: String,
    pub enabled: bool,
    /// Why the action is off, when it is.
    pub why: Option<String>,
    /// A destructive action asks first.
    pub confirms: bool,
}
impl ReviewAction {
    fn new(id: &str, label: &str, enabled: bool, why: Option<String>, confirms: bool) -> Self { Self { id: id.into(), label: label.into(), enabled, why, confirms } }
}

/// Apply or keep first, then the inverse of the decision. Apply requires matching recorded heads.
pub fn review_actions(facts: &ReviewFacts) -> Vec<ReviewAction> {
    if facts.review.is_none() {
        let why = (facts.heads_match == Some(false)).then(|| facts.reason.clone().unwrap_or_else(|| "a recorded head moved".into()));
        return vec![ReviewAction::new("apply", "Apply patch into lead", facts.heads_match != Some(false), why, true), ReviewAction::new("discard", "Keep it unapplied", true, None, false)];
    }
    let undo = ReviewAction::new("unreview", if facts.applied_at.is_some() { "Undo apply" } else { "Back to review" }, true, None, false);
    if facts.applied_at.is_some() { return vec![undo]; }
    vec![undo, ReviewAction::new("cleanup", "Remove managed worktree", true, None, true)]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn task() -> DelegatedTaskView { DelegatedTaskView { id: "ab12".into(), parent_chat_id: "parent".into(), child_chat_id: Some("child".into()), title: "Review the parser".into(), harness_id: "pi".into(), state: "working".into(), created_at: 1000.0, depth: 1.0, ..Default::default() } }
    fn name(id: &str) -> String { match id { "pi" => "Pi".into(), "omp" => "omp".into(), other => other.into() } }

    #[test]
    fn says_what_a_task_is_doing_and_how_it_ended() {
        assert_eq!(state_words(&task()), "Working");
        for state in ["waiting_for_user", "waiting_for_children"] { assert_eq!(state_words(&DelegatedTaskView { state: state.into(), ..task() }), "Waiting"); }
        for (outcome, words) in [("done", "Done"), ("failed", "Failed"), ("cancelled", "Cancelled"), ("interrupted", "Interrupted")] {
            let task = DelegatedTaskView { state: "result_available".into(), outcome: Some(outcome.into()), ..task() };
            assert_eq!(state_words(&task), words);
            assert_eq!(state_class(&task), outcome);
        }
        assert_eq!(state_class(&DelegatedTaskView { state: "result_available".into(), ..task() }), "interrupted");
    }

    #[test]
    fn names_harness_then_task_facts_within_the_budget() {
        assert_eq!(meta_text(&task(), name), "Pi");
        assert_eq!(meta_text(&DelegatedTaskView { model: Some("claude-sonnet-4-5".into()), role: "review".into(), ..task() }, name), "Pi · claude-sonnet-4-5 · review");
        assert_eq!(meta_text(&DelegatedTaskView { model: Some("claude-sonnet-4-5-20250929".into()), role: "test".into(), profile: Some("careful-reviewer-profile".into()), ..task() }, name), "Pi · claude-sonnet-4-5-20250929 · test");
        assert_eq!(meta_text(&DelegatedTaskView { model: Some("claude-sonnet-4-5-20250929-with-a-long-tail".into()), role: "test".into(), ..task() }, name), "Pi · test");
        assert_eq!(meta_text(&DelegatedTaskView { profile: Some("reviewer".into()), ..task() }, name), "Pi · reviewer");
        assert_eq!(meta_text(&DelegatedTaskView { harness_id: "dsh".into(), ..task() }, name), "dsh");
        let long = meta_text(&DelegatedTaskView { model: Some("a-model".into()), role: "a-very-long-role-name-that-does-not-fit-the-budget".into(), ..task() }, name);
        assert_eq!(crate::strings::utf16_len(&long), 42);
        assert!(long.ends_with('…'));
    }

    #[test]
    fn places_a_remote_host_after_the_harness() {
        assert_eq!(host_badge(&DelegatedTaskView { host: Some("lab-vm-3".into()), ..task() }).as_deref(), Some("@lab-vm-3"));
        assert_eq!(host_badge(&task()), None);
        assert_eq!(meta_text(&DelegatedTaskView { host: Some("lab-vm-3".into()), model: Some("claude-sonnet-4-5".into()), ..task() }, name), "Pi · @lab-vm-3 · claude-sonnet-4-5");
    }

    #[test]
    fn prefers_a_question_activity_then_first_answer_line() {
        assert_eq!(task_line(&DelegatedTaskView { asking: Some("Allow tool: bash".into()), ..task() }).as_deref(), Some("Asks: Allow tool: bash"));
        assert_eq!(task_line(&DelegatedTaskView { activity: Some("Reading src/app.ts".into()), ..task() }).as_deref(), Some("Reading src/app.ts"));
        assert_eq!(task_line(&DelegatedTaskView { result: Some(TaskResult { final_text: "\n\nEcho: hello\nmore".into(), error: None, usage: None }), ..task() }).as_deref(), Some("Echo: hello"));
        assert_eq!(task_line(&DelegatedTaskView { result: Some(TaskResult { final_text: "".into(), error: Some("Cancelled by the parent".into()), usage: None }), ..task() }).as_deref(), Some("Cancelled by the parent"));
        assert_eq!(task_line(&task()), None);
        assert_eq!(task_elapsed(&task(), 60_000.0), "59s");
        assert_eq!(task_elapsed(&DelegatedTaskView { ended_at: Some(3_000.0), ..task() }, 60_000.0), "2.0s");
    }

    #[test]
    fn counts_work_and_finished_tasks_and_says_nothing_for_an_empty_group() {
        assert_eq!(tasks_meta(&[]), None);
        assert_eq!(tasks_meta(&[task(), DelegatedTaskView { id: "b".into(), state: "waiting_for_user".into(), ..task() }, DelegatedTaskView { id: "c".into(), state: "result_available".into(), outcome: Some("done".into()), ..task() }]).as_deref(), Some("2 working · 1 finished"));
        assert_eq!(tasks_meta(&[DelegatedTaskView { state: "result_available".into(), outcome: Some("failed".into()), ..task() }]).as_deref(), Some("1 finished"));
    }

    #[test]
    fn words_scope_and_guard_counts() {
        assert_eq!(scope_words(&task()), None);
        assert_eq!(scope_words(&DelegatedTaskView { scope: Some(TaskScope { globs: vec!["src/**".into(), "docs/*.md".into()], ..Default::default() }), ..task() }).as_deref(), Some("Scope src/**, docs/*.md"));
        assert_eq!(scope_words(&DelegatedTaskView { scope: Some(TaskScope { scratch_dir: Some(".awui/scratch/ab12".into()), ..Default::default() }), ..task() }).as_deref(), Some("Scope anywhere in the project · scratch .awui/scratch/ab12"));
        assert_eq!(guard_words(&task()), None);
        assert_eq!(guard_words(&DelegatedTaskView { scope: Some(TaskScope { attempted: 3, blocked: 2, landed: 1, recent: vec!["write unsafe-outside.ts".into()], ..Default::default() }), ..task() }).as_deref(), Some("Out of scope: 2 blocked before it ran · 1 landed and reported · write unsafe-outside.ts"));
        assert_eq!(guard_words(&DelegatedTaskView { scope: Some(TaskScope { attempted: 1, ..Default::default() }), ..task() }).as_deref(), Some("Out of scope: 1 seen"));
    }

    #[test]
    fn offers_apply_then_inverse_review_actions() {
        let open = ReviewFacts { review: None, applied_at: None, discarded_at: None, heads_match: Some(true), reason: None };
        assert!(review_words(&open).contains("Choose whether to apply its patch"));
        let applied = ReviewFacts { review: Some(ReviewRecordFacts { decision: "apply".into(), note: "".into(), by: "local".into(), at: 5.0 }), applied_at: Some(5.0), ..open.clone() };
        assert!(review_words(&applied).contains("Approved and applied into the lead checkout"));
        assert!(review_words(&ReviewFacts { review: Some(ReviewRecordFacts { decision: "discard".into(), note: "".into(), by: "local".into(), at: 6.0 }), discarded_at: Some(6.0), ..open.clone() }).contains("Reviewed without applying"));
        assert_eq!(review_words(&ReviewFacts { heads_match: Some(false), reason: Some("lead_moved".into()), ..open.clone() }), "Cannot apply yet: lead_moved. Open the worktree to inspect it.");
        assert_eq!(review_actions(&open).iter().map(|action| (action.id.as_str(), action.enabled)).collect::<Vec<_>>(), [("apply", true), ("discard", true)]);
        assert_eq!(review_actions(&ReviewFacts { heads_match: Some(false), reason: Some("lead_moved".into()), ..open.clone() })[0].why.as_deref(), Some("lead_moved"));
        assert_eq!(review_actions(&ReviewFacts { heads_match: None, ..open.clone() }).iter().map(|action| action.enabled).collect::<Vec<_>>(), [true, true]);
        assert_eq!(review_actions(&applied).iter().map(|action| (action.id.as_str(), action.label.as_str(), action.confirms)).collect::<Vec<_>>(), [("unreview", "Undo apply", false)]);
        let kept = ReviewFacts { review: Some(ReviewRecordFacts { decision: "discard".into(), note: "".into(), by: "local".into(), at: 6.0 }), discarded_at: Some(6.0), ..open };
        assert_eq!(review_actions(&kept).iter().map(|action| (action.id.as_str(), action.confirms)).collect::<Vec<_>>(), [("unreview", false), ("cleanup", true)]);
    }
}
