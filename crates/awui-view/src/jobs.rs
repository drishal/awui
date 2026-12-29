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

/// When the first of the ended jobs now on show has had its moment (epoch ms): the next time what is shown changes by itself.
pub fn next_gone(jobs: &[ChatJob], now: f64) -> Option<f64> {
    jobs.iter().filter(|job| job.status() != "running").filter_map(|job| number(job, "endedAt")).map(|end| end + FINISHED_SHOWN_MS).filter(|at| *at > now).reduce(f64::min)
}

/// How a job widget colours a part: the harness's word, mapped to theme tokens by the client.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JobTone {
    Success,
    Error,
    Warning,
    Info,
    Muted,
    Accent,
}

fn tone_of(value: Option<&Value>) -> Option<JobTone> {
    match value.and_then(Value::as_str) {
        Some("success") => Some(JobTone::Success),
        Some("error") => Some(JobTone::Error),
        Some("warning") => Some(JobTone::Warning),
        Some("info") => Some(JobTone::Info),
        Some("muted") => Some(JobTone::Muted),
        Some("accent") => Some(JobTone::Accent),
        _ => None,
    }
}

/// One stat pill's words (`{text} {label}`, the text strong).
#[derive(Clone, Debug, PartialEq)]
pub struct JobStat {
    pub label: String,
    pub text: String,
    pub tone: Option<JobTone>,
}

/// One bar's words and share.
#[derive(Clone, Debug, PartialEq)]
pub struct JobBar {
    pub label: String,
    pub value: f64,
    pub text: Option<String>,
    pub tone: Option<JobTone>,
}

/// One grid cell.
#[derive(Clone, Debug, PartialEq)]
pub struct JobCell {
    pub label: String,
    pub text: Option<String>,
    pub tone: Option<JobTone>,
}

/// One part of a job's widget (omp's job widget: what its progress means, worked out by the harness).
#[derive(Clone, Debug, PartialEq)]
pub enum JobBlock {
    Meter { label: Option<String>, value: f64, text: Option<String>, tone: Option<JobTone> },
    Stat { items: Vec<JobStat> },
    Text { text: String },
    Bars { label: Option<String>, items: Vec<JobBar>, max: Option<f64> },
    Spark { label: Option<String>, values: Vec<f64>, last: Option<String>, min: Option<f64>, max: Option<f64> },
    Grid { label: Option<String>, items: Vec<JobCell> },
}

/// A job's progress as the harness drew it, bounded.
#[derive(Clone, Debug, PartialEq)]
pub struct JobWidget {
    pub title: Option<String>,
    pub stage: Option<String>,
    pub headline: Option<(String, Option<String>)>,
    pub blocks: Vec<JobBlock>,
}

/// One background job, whole: what it runs, its state, and its widget when the harness drew one.
#[derive(Clone, Debug, PartialEq)]
pub struct JobView {
    pub id: String,
    pub kind: String,
    pub status: String,
    pub label: String,
    pub title: Option<String>,
    pub started_at: Option<f64>,
    pub ended_at: Option<f64>,
    pub duration_ms: Option<f64>,
    pub exit_code: Option<i64>,
    pub output: Option<String>,
    pub widget: Option<JobWidget>,
}

fn field_text<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str).filter(|text| !text.is_empty())
}

fn parse_block(value: &Value) -> Option<JobBlock> {
    let number = |key: &str| value.get(key).and_then(Value::as_f64);
    match value.get("kind")?.as_str()? {
        "meter" => {
            let share = number("value")?;
            Some(JobBlock::Meter { label: field_text(value, "label").map(str::to_string), value: share.clamp(0.0, 1.0), text: field_text(value, "text").map(str::to_string), tone: tone_of(value.get("tone")) })
        }
        "stat" => {
            let items = value.get("items")?.as_array()?;
            Some(JobBlock::Stat { items: items.iter().filter_map(|item| Some(JobStat { label: field_text(item, "label")?.to_string(), text: field_text(item, "text")?.to_string(), tone: tone_of(item.get("tone")) })).collect() })
        }
        "text" => Some(JobBlock::Text { text: field_text(value, "text")?.to_string() }),
        "bars" => {
            let items = value.get("items")?.as_array()?;
            Some(JobBlock::Bars {
                label: field_text(value, "label").map(str::to_string),
                items: items.iter().filter_map(|item| Some(JobBar { label: field_text(item, "label")?.to_string(), value: item.get("value")?.as_f64()?, text: field_text(item, "text").map(str::to_string), tone: tone_of(item.get("tone")) })).collect(),
                max: number("max"),
            })
        }
        "spark" => {
            let values = value.get("values")?.as_array()?;
            Some(JobBlock::Spark {
                label: field_text(value, "label").map(str::to_string),
                values: values.iter().filter_map(Value::as_f64).collect(),
                last: field_text(value, "last").map(str::to_string),
                min: number("min"),
                max: number("max"),
            })
        }
        "grid" => {
            let items = value.get("items")?.as_array()?;
            Some(JobBlock::Grid {
                label: field_text(value, "label").map(str::to_string),
                items: items.iter().filter_map(|item| Some(JobCell { label: field_text(item, "label")?.to_string(), text: field_text(item, "text").map(str::to_string), tone: tone_of(item.get("tone")) })).collect(),
            })
        }
        _ => None,
    }
}

fn parse_widget(value: &Value) -> Option<JobWidget> {
    let blocks = value.get("blocks")?.as_array()?;
    Some(JobWidget {
        title: field_text(value, "title").map(str::to_string),
        stage: field_text(value, "stage").map(str::to_string),
        headline: value.get("headline").and_then(|headline| field_text(headline, "text").map(|text| (text.to_string(), field_text(headline, "label").map(str::to_string)))),
        blocks: blocks.iter().filter_map(parse_block).collect(),
    })
}

/// One `jobs[]` entry, whole. `None` without an id, kind, status and label.
pub fn parse_job(value: &Value) -> Option<JobView> {
    Some(JobView {
        id: field_text(value, "id")?.to_string(),
        kind: field_text(value, "kind")?.to_string(),
        status: field_text(value, "status")?.to_string(),
        label: field_text(value, "label")?.to_string(),
        title: field_text(value, "title").map(str::to_string),
        started_at: value.get("startedAt").and_then(Value::as_f64),
        ended_at: value.get("endedAt").and_then(Value::as_f64),
        duration_ms: value.get("durationMs").and_then(Value::as_f64),
        exit_code: value.get("exitCode").and_then(Value::as_i64),
        output: field_text(value, "output").map(str::to_string),
        widget: value.get("widget").and_then(parse_widget),
    })
}

/// A folded chat job as a view (its snapshot map carries the widget whole).
pub fn job_view(job: &ChatJob) -> JobView {
    parse_job(&Value::Object(job.job.clone())).unwrap_or_else(|| JobView {
        id: job.id().to_string(), kind: String::new(), status: job.status().to_string(), label: String::new(),
        title: None, started_at: None, ended_at: None, duration_ms: None, exit_code: None, output: None, widget: None,
    })
}

/// Every job one tool item reports, in order.
pub fn jobs_of_item(item: &crate::turns::ToolItem) -> Vec<JobView> {
    item.extra.get("jobs").and_then(Value::as_array).map_or_else(Vec::new, |jobs| jobs.iter().filter_map(parse_job).collect())
}

/// How long a job ran (or has run, by `now`): its stated duration, else start to end.
pub fn view_elapsed(job: &JobView, now: f64) -> Option<f64> {
    if let Some(duration) = job.duration_ms { return Some(duration); }
    let start = job.started_at?;
    let end = if job.status == "running" { now } else { job.ended_at.unwrap_or(now) };
    Some((end - start).max(0.0))
}

/// The share of a widget's grid that failed: a meter measuring the same tests takes it as the red
/// cap at its end, the way the dots below it already colour it.
pub fn failed_share(blocks: &[JobBlock]) -> f64 {
    for block in blocks {
        if let JobBlock::Grid { items, .. } = block {
            if items.is_empty() { continue; }
            return items.iter().filter(|item| item.tone == Some(JobTone::Error)).count() as f64 / items.len() as f64;
        }
    }
    0.0
}

/// When the harness states its tally as counts beside a grid of the same tests, the stat block's
/// index: the head says it once, and the pills and stage would say it twice more.
pub fn counted_stat(blocks: &[JobBlock]) -> Option<usize> {
    if !blocks.iter().any(|block| matches!(block, JobBlock::Grid { .. })) { return None; }
    blocks.iter().position(|block| matches!(block, JobBlock::Stat { .. }))
}

/// A job's title: its own, else its widget's.
pub fn view_title(job: &JobView) -> Option<&str> {
    job.title.as_deref().filter(|title| !title.is_empty()).or_else(|| job.widget.as_ref().and_then(|widget| widget.title.as_deref()))
}

/// Where a job is now, when its widget states a stage other than its title.
pub fn view_stage(job: &JobView) -> Option<&str> {
    let stage = job.widget.as_ref()?.stage.as_deref()?;
    (view_title(job) != Some(stage)).then_some(stage)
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
        assert_eq!(next_gone(&jobs, now), Some(now - 500.0 + FINISHED_SHOWN_MS));
        assert_eq!(next_gone(&jobs, now + FINISHED_SHOWN_MS), None);
    }

    fn widget_job() -> Value {
        json!({"id":"bg_1","kind":"shell","status":"running","label":"npm run test:e2e","startedAt":1000,
          "widget":{"title":"e2e","stage":"running shard 3","headline":{"text":"208","label":"passed"},"blocks":[
            {"kind":"stat","items":[{"label":"passed","text":"11","tone":"success"},{"label":"failed","text":"1","tone":"error"}]},
            {"kind":"meter","label":"tests","value":0.75},
            {"kind":"grid","items":[{"label":"a","tone":"success"},{"label":"b","tone":"error"},{"label":"c"},{"label":"d","tone":"error"}]},
            {"kind":"spark","label":"per min","values":[1,4,2],"last":"9"},
            {"kind":"bars","items":[{"label":"unit","value":3,"text":"3"},{"label":"e2e","value":6}]},
            {"kind":"text","text":"waiting on shard 3"},
          ]}})
    }

    #[test]
    fn parses_a_job_widget_whole_and_reads_its_shares() {
        let job = parse_job(&widget_job()).unwrap();
        assert_eq!(view_title(&job), Some("e2e"));
        assert_eq!(view_stage(&job), Some("running shard 3"));
        let widget = job.widget.as_ref().unwrap();
        assert_eq!(widget.headline, Some(("208".to_string(), Some("passed".to_string()))));
        assert_eq!(widget.blocks.len(), 6);
        // Two errors in four cells is a half share: the meter's red cap.
        assert_eq!(failed_share(&widget.blocks), 0.5);
        // A stat beside a grid is the counted tally (index 0); a grid over twenty cells draws nothing.
        assert_eq!(counted_stat(&widget.blocks), Some(0));
        let meter = &widget.blocks[1];
        assert!(matches!(meter, JobBlock::Meter { value, .. } if *value == 0.75));
        assert_eq!(view_elapsed(&job, 61_000.0), Some(60_000.0));
        let done = parse_job(&json!({"id":"b","kind":"task","status":"done","label":"x","startedAt":1000,"endedAt":2500})).unwrap();
        assert_eq!(view_elapsed(&done, 99_999.0), Some(1500.0));
        assert_eq!(counted_stat(&[]), None);
    }

    #[test]
    fn jobs_of_a_tool_item_parse_in_order_and_skip_malformed() {
        let mut item = ToolItem::new("t:a", "bash", "command");
        item.extra.insert("jobs".into(), json!([widget_job(), {"kind":"shell"}, {"id":"bg_2","kind":"task","status":"failed","label":"build","exitCode":2}]));
        let jobs = jobs_of_item(&item);
        assert_eq!(jobs.iter().map(|job| job.id.as_str()).collect::<Vec<_>>(), ["bg_1", "bg_2"]);
        assert_eq!(jobs[1].exit_code, Some(2));
        assert!(parse_job(&json!({"id":"x"})).is_none(), "a job without kind/status/label is not a job");
    }
}
