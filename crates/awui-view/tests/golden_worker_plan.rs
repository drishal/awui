//! `src/shared/worker-plan.ts` against `awui_view::worker_plan`.
mod common;
use awui_view::worker_plan;
use common::check;
use serde_json::{json, Value};

fn result<'a>(args: &'a [Value], validate: impl Fn(&'a Value) -> Result<Value, Vec<awui_view::worker_plan::ValidationIssue>>) -> Value {
    match validate(&args[0]) { Ok(value) => json!({"success":true,"data":value}), Err(errors) => json!({"success":false,"paths":errors.into_iter().map(|error| error.path).collect::<Vec<_>>()}) }
}

#[test]
fn worker_plan_answers_as_the_web_does() {
    check("worker-plan", |fun, args| {
        Some(match fun {
            "constants" => json!({"MAX_PLAN_TASKS":worker_plan::MAX_PLAN_TASKS,"MAX_PLAN_WORKERS":worker_plan::MAX_PLAN_WORKERS,"MAX_PLAN_WRITE_SCOPES":worker_plan::MAX_PLAN_WRITE_SCOPES}),
            "planTaskId" => if let Some(id) = args[0].as_str().filter(|id| worker_plan::valid_task_id(id)) { json!({"success":true,"data":id}) } else { json!({"success":false,"paths":[[]]}) },
            "workerTask" => result(args, |value| worker_plan::worker_task(value).map(|task| json!(task))),
            "workerProposal" => result(args, |value| worker_plan::worker_proposal(value).map(|proposal| json!(proposal))),
            "workerPlan" => result(args, |value| worker_plan::worker_plan(value).map(|plan| json!(plan))),
            _ => return None,
        })
    });
}
