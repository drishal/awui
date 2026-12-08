//! `src/web/job-progress.ts` against `awui_view::job_progress`.
mod common;
use awui_view::job_progress::{job_line, job_progress, JobProgress};
use awui_view::turns::ChatItem;
use common::{arg, check};
use serde_json::json;

#[test]
fn job_progress_answers_as_the_web_does() {
    check("job-progress", |fun, args| {
        Some(match fun {
            "jobProgress" => json!(job_progress(&arg::<Vec<ChatItem>>(args, 0), args.get(1).and_then(serde_json::Value::as_bool).unwrap_or(true))),
            "jobLine" => json!(job_line(&arg::<JobProgress>(args, 0))),
            _ => return None,
        })
    });
}
