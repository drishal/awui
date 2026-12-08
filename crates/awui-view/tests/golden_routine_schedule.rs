//! `src/shared/routine-schedule.ts` against `awui_view::routine_schedule`.
mod common;
use awui_view::routine_schedule::{self, RoutineCadence};
use common::{arg, check, num, str};
use serde_json::json;

#[test]
fn routine_schedule_answers_as_the_web_does() {
    check("routine-schedule", |fun, args| {
        Some(match fun {
            "constants" => json!({"MAX_CRON_CHARS":routine_schedule::MAX_CRON_CHARS}),
            "nextRunAt" => json!(routine_schedule::next_run_at(&arg::<RoutineCadence>(args, 0), num(args, 1), str(args, 2))),
            "cadenceProblem" => json!(routine_schedule::cadence_problem(&arg::<RoutineCadence>(args, 0), num(args, 1), str(args, 2))),
            "cronProblem" => json!(routine_schedule::cron_problem(str(args, 0))),
            "zoneProblem" => json!(routine_schedule::zone_problem(str(args, 0))),
            "cadenceLabel" => json!(routine_schedule::cadence_label(&arg::<RoutineCadence>(args, 0), str(args, 1))),
            _ => return None,
        })
    });
}
