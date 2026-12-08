//! `src/web/jobs.ts` against `awui_view::jobs`.
mod common;
use awui_view::jobs::{chat_jobs, job_elapsed, job_start, shown_jobs, ChatJob};
use awui_view::turns::ChatItem;
use common::{arg, check, num};
use serde_json::json;

#[test]
fn jobs_answers_as_the_web_does() {
    check("jobs", |fun, args| {
        Some(match fun {
            "chatJobs" => json!(chat_jobs(&arg::<Vec<ChatItem>>(args, 0))),
            "jobStart" => json!(job_start(&arg::<ChatJob>(args, 0))),
            "jobElapsed" => json!(job_elapsed(&arg::<ChatJob>(args, 0), num(args, 1))),
            "shownJobs" => json!(shown_jobs(&arg::<Vec<ChatJob>>(args, 0), num(args, 1))),
            _ => return None,
        })
    });
}
