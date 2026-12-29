//! Validate a lead/worker plan before any child starts. Capability, transport and execution
//! live elsewhere: this module owns dependency order and concurrent write-scope separation.
use serde::{Deserialize, Serialize};

pub const MAX_PLAN_TASKS: usize = 16;
pub const MAX_PLAN_WORKERS: usize = 4;
pub const MAX_PLAN_WRITE_SCOPES: usize = 64;
pub const MAX_PLAN_TITLE_CHARS: usize = 160;
pub const MAX_PLAN_SCOPE_CHARS: usize = 256;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PlanTask {
    pub id: String,
    pub prompt: String,
    #[serde(default)] pub harness: Option<String>,
    #[serde(default)] pub model: Option<String>,
    #[serde(default)] pub title: Option<String>,
    #[serde(default)] pub depends_on: Vec<String>,
    #[serde(default)] pub write_scope: Vec<String>,
    #[serde(default)] pub isolation: Option<String>,
    /// A saved delegation role's id: it brings its own harness, model, access and instructions when the task names none.
    #[serde(default, skip_serializing_if = "Option::is_none")] pub role: Option<String>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Plan { pub title: String, pub tasks: Vec<PlanTask>, pub max_parallel: usize }

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{code}: {message}")]
pub struct PlanProblem { pub code: &'static str, pub message: String }
fn problem(code: &'static str, message: impl Into<String>) -> PlanProblem { PlanProblem { code, message: message.into() } }

fn validate_numbers(plan: &Plan) -> Result<(), PlanProblem> {
    let trimmed = plan.title.trim();
    if trimmed.is_empty() || trimmed.chars().count() > MAX_PLAN_TITLE_CHARS { return Err(problem("invalid_plan", "Plan title must be 1-160 trimmed characters")); }
    if plan.tasks.is_empty() || plan.tasks.len() > MAX_PLAN_TASKS { return Err(problem("invalid_plan", format!("Plan must have 1-{MAX_PLAN_TASKS} tasks"))); }
    if !(1..=MAX_PLAN_WORKERS).contains(&plan.max_parallel) { return Err(problem("invalid_plan", format!("maxParallel must be 1-{MAX_PLAN_WORKERS}"))); }
    for task in &plan.tasks {
        let mut id = task.id.chars();
        if !id.next().is_some_and(|first| first.is_ascii_alphabetic()) || task.id.len() > 48 || !id.all(|character| character.is_ascii_alphanumeric() || character == '-') { return Err(problem("invalid_plan", "Task id must match [a-z][a-z0-9-]{0,47}")); }
        if task.prompt.trim().is_empty() || task.prompt.chars().count() > 32_000 { return Err(problem("invalid_plan", "Task prompt must be 1-32000 characters")); }
        if task.write_scope.len() > MAX_PLAN_WRITE_SCOPES || task.write_scope.iter().any(|scope| scope.trim().is_empty() || scope.chars().count() > MAX_PLAN_SCOPE_CHARS || scope.contains('\0')) { return Err(problem("invalid_plan", format!("Task {} has an invalid write scope", task.id))); }
        if task.isolation.as_deref().is_some_and(|isolation| isolation != "worktree") { return Err(problem("invalid_plan", "Only worktree isolation is supported")); }
    }
    Ok(())
}

/// Independent tasks form one batch in the proposal order; cycles and unknown dependencies fail.
pub fn plan_batches(tasks: &[PlanTask]) -> Result<Vec<Vec<&PlanTask>>, PlanProblem> {
    let mut done = std::collections::BTreeSet::new();
    let all = tasks.iter().map(|task| task.id.clone()).collect::<std::collections::BTreeSet<_>>();
    if all.len() != tasks.len() { return Err(problem("invalid_plan", "Duplicate task id")); }
    let mut batches = Vec::new();
    while done.len() < tasks.len() {
        let batch = tasks.iter().filter(|task| !done.contains(&task.id) && task.depends_on.iter().all(|dependency| done.contains(dependency))).collect::<Vec<_>>();
        if batch.is_empty() {
            if tasks.iter().any(|task| task.depends_on.iter().any(|dependency| !all.contains(dependency))) { return Err(problem("unknown_dependency", "Task depends on unknown dependency")); }
            return Err(problem("cycle", "The task dependencies form a cycle"));
        }
        for task in &batch {
            let unique = task.depends_on.iter().collect::<std::collections::BTreeSet<_>>();
            if unique.len() != task.depends_on.len() { return Err(problem("invalid_plan", format!("Task {} repeats a dependency", task.id))); }
            for dependency in &task.depends_on { if !all.contains(dependency) { return Err(problem("unknown_dependency", format!("Task {} depends on unknown {dependency}", task.id))); } }
            done.insert(task.id.clone());
        }
        batches.push(batch);
    }
    Ok(batches)
}
fn scope_base(scope: &str) -> String {
    let normalized = scope.replace('\\', "/");
    let wildcard = normalized.find(['*', '?', '[', '{']);
    let directory = wildcard.map_or(normalized.as_str(), |index| &normalized[..index]);
    let directory = wildcard.map_or(directory, |_| directory.rsplit_once('/').map_or("", |(parent, _)| parent));
    directory.trim_end_matches('/').to_string()
}
pub fn assert_independent_scopes(tasks: &[PlanTask]) -> Result<(), PlanProblem> {
    for batch in plan_batches(tasks)? {
        for (index, left) in batch.iter().enumerate() {
            for right in &batch[index + 1..] {
                for one in &left.write_scope { for other in &right.write_scope {
                    let a = scope_base(one); let b = scope_base(other);
                    if a == b || a.starts_with(&format!("{b}/")) || b.starts_with(&format!("{a}/")) { return Err(problem("scope_collision", format!("Tasks {} and {} can run together and both allow writes to {one}", left.id, right.id))); }
                } }
            }
        }
    }
    Ok(())
}
/// How one of a plan's workers is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkerState { Live, Done, Failed }
/// What a confirmed plan does next.
#[derive(Debug, PartialEq, Eq)]
pub enum PlanStep<'a> { Start(Vec<&'a PlanTask>), Wait, Settled, Failed(String) }
/// A worker starts once everything it depends on is done, with at most `max_parallel` at work. One that did not finish
/// stops the plan: what comes after was planned on its result.
pub fn next_step<'a>(tasks: &'a [PlanTask], max_parallel: usize, workers: &std::collections::BTreeMap<String, WorkerState>) -> PlanStep<'a> {
    let is = |id: &str, state: WorkerState| workers.get(id) == Some(&state);
    if let Some(task) = tasks.iter().find(|task| is(&task.id, WorkerState::Failed)) { return PlanStep::Failed(format!("Worker {} did not complete successfully", task.title.as_deref().unwrap_or(&task.id))); }
    let live = tasks.iter().filter(|task| is(&task.id, WorkerState::Live)).count();
    let ready = tasks.iter().filter(|task| !workers.contains_key(&task.id) && task.depends_on.iter().all(|id| is(id, WorkerState::Done))).take(max_parallel.max(1).saturating_sub(live)).collect::<Vec<_>>();
    if !ready.is_empty() { PlanStep::Start(ready) } else if live > 0 { PlanStep::Wait } else { PlanStep::Settled }
}
pub fn validate_plan(plan: &Plan) -> Result<(), PlanProblem> { validate_numbers(plan)?; assert_independent_scopes(&plan.tasks) }

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_plan_starts_what_is_ready_and_stops_at_a_failure() {
        use WorkerState::{Done, Failed, Live};
        let tasks = [task("a", &[], &[]), task("b", &[], &[]), task("c", &["a"], &[]), task("d", &["b", "c"], &[])];
        let step = |workers: &[(&str, WorkerState)], parallel| match next_step(&tasks, parallel, &workers.iter().map(|(id, state)| (id.to_string(), *state)).collect()) {
            PlanStep::Start(ready) => ready.iter().map(|task| task.id.as_str()).collect::<Vec<_>>().join(","),
            other => format!("{other:?}"),
        };
        assert_eq!(step(&[], 2), "a,b");
        assert_eq!(step(&[], 1), "a");
        assert_eq!(step(&[("a", Live), ("b", Live)], 2), "Wait");
        assert_eq!(step(&[("a", Done), ("b", Live)], 2), "c");
        assert_eq!(step(&[("a", Done), ("b", Done), ("c", Live)], 2), "Wait");
        assert_eq!(step(&[("a", Done), ("b", Done), ("c", Done)], 2), "d");
        assert_eq!(step(&[("a", Failed), ("b", Live)], 2), "Failed(\"Worker a did not complete successfully\")");
        assert_eq!(step(&[("a", Done), ("b", Done), ("c", Done), ("d", Done)], 2), "Settled");
    }
    fn task(id: &str, dependencies: &[&str], scope: &[&str]) -> PlanTask { PlanTask { id: id.into(), prompt: format!("Do {id}"), harness: None, model: None, title: None, depends_on: dependencies.iter().map(|id| id.to_string()).collect(), write_scope: scope.iter().map(|scope| scope.to_string()).collect(), isolation: None, role: None } }
    #[test]
    fn plans_are_checked_as_workers_not_dummy_strings() {
        let tasks = vec![task("parser", &[], &["src/parser/**"]), task("docs", &["parser"], &["docs/parser.md"]), task("test", &[], &[])];
        assert_eq!(plan_batches(&tasks).expect("valid batches").iter().map(|batch| batch.iter().map(|task| task.id.as_str()).collect::<Vec<_>>()).collect::<Vec<_>>(), vec![vec!["parser", "test"], vec!["docs"]]);
        assert!(assert_independent_scopes(&tasks).is_ok());
        assert_eq!(plan_batches(&[task("a", &["b"], &[]), task("b", &["a"], &[])]).expect_err("cycle").code, "cycle");
        assert_eq!(plan_batches(&[task("parser", &["missing"], &[])]).expect_err("missing").code, "unknown_dependency");
        assert_eq!(assert_independent_scopes(&[task("parser", &[], &["src/**"]), task("test", &[], &["src/parser/a.ts"])]).expect_err("collision").code, "scope_collision");
    }
    #[test]
    fn duplicate_ids_and_repeated_dependencies_are_rejected() {
        assert_eq!(plan_batches(&[task("parser", &[], &[]), task("parser", &[], &[])]).expect_err("duplicate id").code, "invalid_plan");
        assert_eq!(plan_batches(&[task("parser", &[], &[]), task("docs", &["parser", "parser"], &[])]).expect_err("duplicate dependency").code, "invalid_plan");
    }
    #[test]
    fn concurrent_scopes_cannot_overlap_but_dependent_scopes_can() {
        let concurrent = [task("a", &[], &["src/parser/**"]), task("b", &[], &["src/**/*"])];
        assert_eq!(assert_independent_scopes(&concurrent).expect_err("overlap").code, "scope_collision");
        let dependent = [task("a", &[], &["src/parser/**"]), task("b", &["a"], &["src/parser/**"])];
        assert!(assert_independent_scopes(&dependent).is_ok());
    }
    #[test]
    fn read_only_workers_may_share_a_writers_scope() {
        let tasks = [task("a", &[], &["src/**"]), task("b", &[], &[]), task("c", &["b"], &["src/**"])];
        assert!(assert_independent_scopes(&tasks).is_ok());
    }
}
