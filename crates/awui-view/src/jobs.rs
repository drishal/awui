//! A chat's background jobs, folded from the calls that hold them: starts, waits, lists, and reports.
//! The pure selectors decide which jobs the status stack shows. A job retains the whole harness snapshot,
//! including its widget, because the web's object spread replaces present fields but leaves missing fields alone.

use crate::turns::ChatItem;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::HashMap;

/// One job, its first call, and that call's time as a fallback start.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatJob {
    /// The full BackgroundJob protocol snapshot.
    #[serde(flatten)]
    pub job: Map<String, Value>,
    /// The call that first held it.
    pub tool_id: String,
    /// When that call ran (epoch ms).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seen_at: Option<f64>,
}

/// How long a finished job stays on show, so its end is seen before it goes.
pub const FINISHED_SHOWN_MS: f64 = 12_000.0;
/// A job still running this long after it began has lost its report.
pub const STALE_AFTER_MS: f64 = 12.0 * 3600_000.0;

impl ChatJob {
    /// A protocol field by name.
    pub fn get(&self, field: &str) -> Option<&Value> { self.job.get(field) }
    /// Its id.
    pub fn id(&self) -> &str { text(self, "id") }
    /// Its lifecycle word.
    pub fn status(&self) -> &str { text(self, "status") }
}
fn text<'a>(job: &'a ChatJob, name: &str) -> &'a str { job.get(name).and_then(Value::as_str).unwrap_or("") }
fn number(job: &ChatJob, name: &str) -> Option<f64> { job.get(name).and_then(Value::as_f64) }

/// One snapshot folded into the last. Newer present fields win, but a finished job never returns to running.
fn fold(prior: &ChatJob, next: &Map<String, Value>) -> ChatJob {
    if prior.status() != "running" && next.get("status").and_then(Value::as_str) == Some("running") { return prior.clone(); }
    let label = if next.get("label").and_then(Value::as_str) == next.get("id").and_then(Value::as_str) && text(prior, "label") != text(prior, "id") { Some(Value::String(text(prior, "label").into())) } else { None };
    let mut job = prior.job.clone();
    job.extend(next.clone());
    if let Some(label) = label { job.insert("label".into(), label); }
    ChatJob { job, tool_id: prior.tool_id.clone(), seen_at: prior.seen_at }
}

/// Every job the chat's calls hold, in the order they were first seen.
pub fn chat_jobs(items: &[ChatItem]) -> Vec<ChatJob> {
    let mut by_id = HashMap::<String, ChatJob>::new();
    let mut order = Vec::<String>::new();
    for item in items {
        let ChatItem::Tool(item) = item else { continue };
        let Some(jobs) = item.extra.get("jobs").and_then(Value::as_array) else { continue };
        for job in jobs {
            let Some(fields) = job.as_object() else { continue };
            let Some(id) = fields.get("id").and_then(Value::as_str) else { continue };
            let prior = by_id.get(id);
            if prior.is_none() { order.push(id.into()); }
            by_id.insert(id.into(), match prior {
                Some(prior) => fold(prior, fields),
                None => ChatJob { job: fields.clone(), tool_id: item.id.clone(), seen_at: item.at },
            });
        }
    }
    order.into_iter().filter_map(|id| by_id.remove(&id)).collect()
}

/// When it began: the harness's word, else the call that started it.
pub fn job_start(job: &ChatJob) -> Option<f64> { number(job, "startedAt").or(job.seen_at) }

/// How long it ran (or has run, by `now`).
pub fn job_elapsed(job: &ChatJob, now: f64) -> Option<f64> {
    if let Some(duration) = number(job, "durationMs") { return Some(duration); }
    let start = job_start(job)?;
    let end = if job.status() == "running" { now } else { number(job, "endedAt").unwrap_or(now) };
    Some((end - start).max(0.0))
}

/// The jobs to show above the composer: still-running jobs first, then just-finished ones for a moment.
pub fn shown_jobs(jobs: &[ChatJob], now: f64) -> Vec<ChatJob> {
    let shown = jobs.iter().filter(|job| {
        let start = job_start(job);
        if job.status() == "running" { start.is_none_or(|start| now - start < STALE_AFTER_MS) }
        else { number(job, "endedAt").is_some_and(|end| now - end < FINISHED_SHOWN_MS) }
    });
    shown.clone().filter(|job| job.status() == "running").chain(shown.filter(|job| job.status() != "running")).cloned().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::turns::ToolItem;
    use serde_json::json;

    fn tool(id: &str, at: f64, jobs: Value) -> ChatItem {
        let mut item = ToolItem::new(id, "bash", "command");
        item.at = Some(at);
        item.extra.insert("jobs".into(), jobs);
        ChatItem::Tool(item)
    }
    fn job(over: Value) -> Value {
        let mut base = json!({"id":"bg_1","kind":"shell","status":"running","label":"npm run test:e2e"});
        base.as_object_mut().unwrap().extend(over.as_object().unwrap().clone());
        base
    }

    #[test]
    fn folds_a_later_look_into_the_job_keeping_first_call_and_time() {
        let jobs = chat_jobs(&[tool("t:a", 1000.0, json!([job(json!({}))])), tool("t:b", 5000.0, json!([job(json!({"label":"bg_1","widget":{"title":"e2e","blocks":[]}}))]))]);
        assert_eq!(jobs.len(), 1);
        assert_eq!(jobs[0].tool_id, "t:a");
        assert_eq!(jobs[0].seen_at, Some(1000.0));
        assert_eq!(text(&jobs[0], "label"), "npm run test:e2e");
        assert_eq!(jobs[0].get("widget").unwrap()["title"], "e2e");
        assert_eq!(job_elapsed(&jobs[0], 61_000.0), Some(60_000.0));
    }

    #[test]
    fn never_takes_a_finished_job_back_to_running() {
        let jobs = chat_jobs(&[tool("t:a", 1000.0, json!([job(json!({"status":"done","endedAt":2000}))])), tool("t:b", 3000.0, json!([job(json!({"status":"running"}))]))]);
        assert_eq!(jobs[0].status(), "done");
        assert_eq!(job_elapsed(&jobs[0], 9999.0), Some(1000.0));
    }

    #[test]
    fn duration_metadata_wins_over_start_and_end() {
        let jobs = chat_jobs(&[tool("t:a", 1000.0, json!([job(json!({"durationMs":3000,"startedAt":1,"endedAt":9999,"status":"done"}))]))]);
        assert_eq!(job_elapsed(&jobs[0], 99999.0), Some(3000.0));
        let no_start = chat_jobs(&[tool("t:a", 1000.0, json!([{"id":"b","kind":"shell","status":"running","label":"x"}]))]);
        assert_eq!(job_start(&no_start[0]), Some(1000.0));
    }

    #[test]
    fn shows_running_first_finished_briefly_and_no_lost_report() {
        let now = 10.0 * 3600_000.0;
        let jobs = chat_jobs(&[
            tool("t:a", now - 1000.0, json!([job(json!({"id":"a","status":"done","endedAt":now-500.0}))])),
            tool("t:b", now - 2000.0, json!([job(json!({"id":"b"}))])),
            tool("t:c", now - STALE_AFTER_MS - 1.0, json!([job(json!({"id":"c"}))])),
            tool("t:d", now - FINISHED_SHOWN_MS * 3.0, json!([job(json!({"id":"d","status":"failed","endedAt":now-FINISHED_SHOWN_MS*2.0}))])),
        ]);
        assert_eq!(shown_jobs(&jobs, now).iter().map(ChatJob::id).collect::<Vec<_>>(), ["b", "a"]);
    }
}
