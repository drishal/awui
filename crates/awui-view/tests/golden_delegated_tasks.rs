//! `src/web/delegated-tasks.ts` against `awui_view::delegated_tasks`.
mod common;
use awui_view::delegated_tasks::{guard_words, host_badge, meta_text, review_actions, review_words, scope_words, state_class, state_words, task_elapsed, task_line, tasks_meta, DelegatedTaskView, ReviewFacts};
use common::{arg, check, num};
use serde_json::json;

#[test]
fn delegated_tasks_answers_as_the_web_does() {
    check("delegated-tasks", |fun, args| {
        Some(match fun {
            "hostBadge" => json!(host_badge(&arg::<DelegatedTaskView>(args, 0))),
            "metaText" => json!(meta_text(&arg::<DelegatedTaskView>(args, 0), |id| match id { "pi" => "Pi".into(), "omp" => "omp".into(), other => other.into() })),
            "stateClass" => json!(state_class(&arg::<DelegatedTaskView>(args, 0))),
            "stateWords" => json!(state_words(&arg::<DelegatedTaskView>(args, 0))),
            "taskLine" => json!(task_line(&arg::<DelegatedTaskView>(args, 0))),
            "taskElapsed" => json!(task_elapsed(&arg::<DelegatedTaskView>(args, 0), num(args, 1))),
            "tasksMeta" => json!(tasks_meta(&arg::<Vec<DelegatedTaskView>>(args, 0))),
            "scopeWords" => json!(scope_words(&arg::<DelegatedTaskView>(args, 0))),
            "guardWords" => json!(guard_words(&arg::<DelegatedTaskView>(args, 0))),
            "reviewWords" => json!(review_words(&arg::<ReviewFacts>(args, 0))),
            "reviewActions" => json!(review_actions(&arg::<ReviewFacts>(args, 0))),
            _ => return None,
        })
    });
}
