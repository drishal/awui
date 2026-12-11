// Background jobs: commands and tasks an agent leaves running while it carries on,
// normalized from each harness's own shapes into one row (`src/server/harness/jobs.ts`).
//
// Three harnesses say this three different ways. omp puts `details.async` on a
// backgrounded bash and streams `details.jobs[]` from its `wait`; Claude Code answers
// with a task id and later a notification; the bg_task extension returns the task whole.
// This module is the one place those shapes become a row, so a client never learns a
// harness's vocabulary.
//
// Everything is bounded: a label, a title, and a tail of output. A job's own widget
// (omp's meters and sparks) is not ported yet and is not invented.

use serde_json::Value;

const LABEL_CHARS: usize = 300;
const TITLE_CHARS: usize = 200;
const OUTPUT_CHARS: usize = 2000;
const MAX_JOBS: usize = 20;

/// One row on the status stack.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackgroundJob {
    /// The harness's own id: omp's `bg_3`, Claude Code's task id, bg_task's `bg-1`.
    pub id: String,
    /// `shell` for a command, `task` for a spawned agent task.
    pub kind: &'static str,
    pub status: &'static str,
    /// What it runs, one line, bounded: the command, or the task's name.
    pub label: String,
    /// Why, in words, when the harness says.
    pub title: Option<String>,
    /// The tail of what it printed, when the harness handed it over.
    pub output: Option<String>,
    /// When it began and ended, when the harness says (epoch ms).
    pub started_at: Option<i64>,
    pub ended_at: Option<i64>,
    pub exit_code: Option<i64>,
    /// The job's own surface (omp's meters, a test grid), when the harness states one.
    pub widget: Option<Value>,
    /// How long it took, when the harness says it at the end.
    pub duration_ms: Option<i64>,
}

impl BackgroundJob {
    /// The row as a client reads it: absent fields are absent, never empty strings.
    pub fn from_json(value: &Value) -> BackgroundJob { job_from_json(value) }
    pub fn to_json(&self) -> Value {
        let mut out = serde_json::Map::new();
        out.insert("id".into(), Value::String(self.id.clone()));
        out.insert("kind".into(), Value::String(self.kind.into()));
        out.insert("status".into(), Value::String(self.status.into()));
        out.insert("label".into(), Value::String(self.label.clone()));
        if let Some(title) = &self.title {
            out.insert("title".into(), Value::String(title.clone()));
        }
        if let Some(output) = &self.output {
            out.insert("output".into(), Value::String(output.clone()));
        }
        if let Some(at) = self.started_at {
            out.insert("startedAt".into(), Value::from(at));
        }
        if let Some(at) = self.ended_at {
            out.insert("endedAt".into(), Value::from(at));
        }
        if let Some(code) = self.exit_code {
            out.insert("exitCode".into(), Value::from(code));
        }
        if let Some(widget) = &self.widget {
            out.insert("widget".into(), widget.clone());
        }
        if let Some(duration) = self.duration_ms {
            out.insert("durationMs".into(), Value::from(duration));
        }
        Value::Object(out)
    }
}

fn text(value: Option<&Value>) -> String {
    value.and_then(Value::as_str).unwrap_or("").to_string()
}

fn cut(input: &str, max: usize) -> String {
    if input.chars().count() > max {
        let kept: String = input.chars().take(max.saturating_sub(1)).collect();
        format!("{kept}…")
    } else {
        input.to_string()
    }
}

/// One line, whitespace collapsed and bounded: a row is a row, not a paragraph.
fn one_line(input: &str, max: usize) -> String {
    cut(&input.split_whitespace().collect::<Vec<_>>().join(" "), max)
}

/// The end of what a job printed: the newest lines say where it is.
fn tail(input: &str) -> String {
    let count = input.chars().count();
    if count <= OUTPUT_CHARS {
        return input.to_string();
    }
    let kept: String = input.chars().skip(count - (OUTPUT_CHARS - 1)).collect();
    format!("…{kept}")
}

/// Each harness's words for a job's state, as ours. Anything unknown is still running.
pub fn status_of(raw: &str) -> &'static str {
    let s = raw.to_ascii_lowercase();
    match s.as_str() {
        "completed" | "complete" | "done" | "success" | "succeeded" | "exited" => "done",
        "failed" | "error" | "errored" | "timeout" | "timed_out" => "failed",
        "cancelled" | "canceled" | "stopped" | "killed" | "aborted" | "interrupted" => "stopped",
        _ => "running",
    }
}

/// omp's `details.jobs[]` row.
fn omp_job(raw: &Value) -> Option<BackgroundJob> {
    let id = text(raw.get("jobId"));
    if id.is_empty() {
        return None;
    }
    let intent = text(raw.get("intent"));
    Some(BackgroundJob {
        id,
        kind: if text(raw.get("type")) == "task" { "task" } else { "shell" },
        status: status_of(&text(raw.get("state"))),
        label: one_line(&{
            let command = text(raw.get("command"));
            if command.is_empty() { text(raw.get("jobId")) } else { command }
        }, LABEL_CHARS),
        title: (!intent.is_empty()).then(|| one_line(&intent, TITLE_CHARS)),
        output: None,
        started_at: raw.get("startedAt").and_then(Value::as_i64),
        ended_at: raw.get("endedAt").and_then(Value::as_i64),
        exit_code: raw.get("exitCode").and_then(Value::as_i64),
        widget: raw.get("widget").filter(|value| value.is_object()).cloned(),
        duration_ms: raw.get("durationMs").and_then(Value::as_i64),
    })
}

/// The bg_task extension's task, whole.
fn bg_task(raw: &Value) -> Option<BackgroundJob> {
    let id = text(raw.get("id"));
    if id.is_empty() {
        return None;
    }
    let title = text(raw.get("title"));
    let label = {
        let command = text(raw.get("command"));
        if command.is_empty() { id.clone() } else { command }
    };
    let status = status_of(&text(raw.get("status")));
    Some(BackgroundJob {
        id,
        // Kendex's bg_task runs shell commands, not delegated agents. The protocol's
        // `task` kind is reserved for a spawned agent task.
        kind: "shell",
        status,
        label: one_line(&label, LABEL_CHARS),
        title: (!title.is_empty()).then(|| one_line(&title, TITLE_CHARS)),
        output: None,
        started_at: raw.get("startedAt").and_then(Value::as_i64),
        ended_at: (status != "running").then(|| raw.get("updatedAt").or_else(|| raw.get("endedAt"))).flatten().and_then(Value::as_i64),
        exit_code: raw.get("exitCode").and_then(Value::as_i64),
        widget: raw.get("widget").filter(|value| value.is_object()).cloned(),
        duration_ms: raw.get("durationMs").and_then(Value::as_i64),
    })
}

/// A job's own surface, read from the name and the raw arguments, as the row family reads it.
fn surface_of(name: &str, args: &Value) -> Option<&'static str> {
    crate::tool_kind::job_surface_of(name, Some(args))
}

/// The jobs one call made or looked at, or `None` when it says nothing about one.
///
/// `details` is the call's structured result, which is where every harness puts the
/// machine-readable part; `output` is the text, which is all some of them give.
pub fn job_from_json(row: &Value) -> BackgroundJob {
    BackgroundJob {
        id: row.get("id").and_then(Value::as_str).unwrap_or("").to_string(),
        kind: if row.get("type").or_else(|| row.get("kind")).and_then(Value::as_str) == Some("task") { "task" } else { "shell" },
        status: status_of(row.get("status").and_then(Value::as_str).unwrap_or("")),
        label: row.get("label").or_else(|| row.get("id")).and_then(Value::as_str).unwrap_or("").to_string(),
        title: row.get("title").and_then(Value::as_str).map(str::to_string), output: row.get("output").and_then(Value::as_str).map(str::to_string),
        started_at: row.get("startedAt").and_then(Value::as_i64), ended_at: row.get("endedAt").and_then(Value::as_i64),
        exit_code: row.get("exitCode").and_then(Value::as_i64), widget: row.get("widget").cloned(), duration_ms: row.get("durationMs").and_then(Value::as_i64),
    }
}

/// Reconstruct a job row on the reducer's own merge path.
pub fn jobs_from_call(name: &str, args: &Value, details: Option<&Value>, output: &str) -> Option<Vec<BackgroundJob>> {
    let empty = Value::Null;
    let details = details.unwrap_or(&empty);
    // omp's backgrounded bash, which carries `details.async`.
    if let Some(r#async) = details.get("async") {
        let job_id = text(r#async.get("jobId"));
        if !job_id.is_empty() {
            let command = text(args.get("command"));
            let intent = {
                let short = text(args.get("i"));
                if short.is_empty() { text(args.get("intent")) } else { short }
            };
            return Some(vec![BackgroundJob {
                id: job_id.clone(),
                kind: if text(r#async.get("type")) == "task" { "task" } else { "shell" },
                status: status_of(&text(r#async.get("state"))),
                label: one_line(if command.is_empty() { &job_id } else { &command }, LABEL_CHARS),
                title: (!intent.is_empty()).then(|| one_line(&intent, TITLE_CHARS)),
                output: None,
                started_at: None,
                ended_at: None,
                exit_code: None,
                widget: None,
                duration_ms: None,
            }]);
        }
    }
    let surface = surface_of(name, args);
    // omp's `wait` and `bg_status` stream the list they were asked about.
    if matches!(surface, Some("wait") | Some("list"))
        && let Some(rows) = details.get("jobs").and_then(Value::as_array)
    {
        let jobs: Vec<BackgroundJob> = rows.iter().filter_map(omp_job).take(MAX_JOBS).collect();
        return (!jobs.is_empty()).then_some(jobs);
    }
    // A read of a job the harness no longer holds: no end report will ever come, so the
    // answer itself says the job is gone rather than leaving it running for ever.
    if name.eq_ignore_ascii_case("read")
        && let Some(path) = args.get("path").and_then(Value::as_str)
        && let Some(rest) = path.strip_prefix("proc://")
    {
        let gone: String = rest
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'))
            .collect();
        if !gone.is_empty() && output.trim_start().starts_with("Background job or service not found") {
            return Some(vec![BackgroundJob {
                id: gone.clone(),
                kind: "shell",
                status: "stopped",
                label: gone,
                title: None,
                output: None,
                started_at: None,
                ended_at: None,
                exit_code: None,
                widget: None,
                duration_ms: None,
            }]);
        }
    }
    // The bg_task extension: one task, or the list.
    if matches!(surface, Some("start"))
        || (matches!(surface, Some("list")) && name.to_ascii_lowercase().starts_with("bg_"))
    {
        let rows: Vec<&Value> = match details.get("task") {
            Some(task) if task.is_object() => vec![task],
            _ => details
                .get("tasks")
                .and_then(Value::as_array)
                .map(|tasks| tasks.iter().collect())
                .unwrap_or_default(),
        };
        let jobs: Vec<BackgroundJob> = rows.into_iter().filter_map(bg_task).take(MAX_JOBS).collect();
        return (!jobs.is_empty()).then_some(jobs);
    }
    // Claude Code: a backgrounded Bash, and TaskStop.
    if surface == Some("background") {
        let from_details = text(details.get("backgroundTaskId"));
        let id = if from_details.is_empty() {
            // The CLI also prints the id: "Command running in background with ID: <id>".
            output
                .split_once("background with ID:")
                .map(|(_, rest)| {
                    rest.trim_start()
                        .chars()
                        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
                        .collect::<String>()
                })
                .unwrap_or_default()
        } else {
            from_details
        };
        if id.is_empty() {
            return None;
        }
        let command = text(args.get("command"));
        let description = text(args.get("description"));
        return Some(vec![BackgroundJob {
            id: id.clone(),
            kind: "shell",
            status: "running",
            label: one_line(if command.is_empty() { &id } else { &command }, LABEL_CHARS),
            title: (!description.is_empty()).then(|| one_line(&description, TITLE_CHARS)),
            output: None,
            started_at: None,
            ended_at: None,
            exit_code: None,
            widget: None,
            duration_ms: None,
        }]);
    }
    if surface == Some("stop") {
        let task_id = text(args.get("task_id"));
        let said = {
            let message = text(details.get("message"));
            if message.is_empty() { output.to_string() } else { message }
        };
        if !task_id.is_empty() && said.starts_with("Successfully stopped") {
            let command = text(details.get("command"));
            return Some(vec![BackgroundJob {
                id: task_id.clone(),
                kind: "shell",
                status: "stopped",
                label: one_line(if command.is_empty() { &task_id } else { &command }, LABEL_CHARS),
                title: None,
                output: None,
                started_at: None,
                ended_at: None,
                exit_code: None,
                widget: None,
                duration_ms: None,
            }]);
        }
    }
    None
}

/// Kendex's background-task state and event messages carry the same whole task record.
/// Keeping that conversion here lets live completion and persisted history report one row.
pub fn kendex_reports(custom_type: Option<&str>, details: Option<&Value>) -> Vec<BackgroundJob> {
    if custom_type != Some("kendex-background-tasks:event") { return Vec::new() }
    let Some(task) = details.and_then(|details| details.get("task")) else { return Vec::new() };
    let Some(mut job) = bg_task(task) else { return Vec::new() };
    job.output = details.and_then(|details| details.get("outputTail")).and_then(Value::as_str).filter(|output| !output.is_empty()).map(tail);
    vec![job]
}

/// Merge a job reporting in into the row a client already shows: the report wins on
/// what it carries, and the earlier row keeps what the report does not mention.
pub fn merge_job(prior: &BackgroundJob, report: &BackgroundJob) -> BackgroundJob {
    BackgroundJob {
        id: if report.id.is_empty() { prior.id.clone() } else { report.id.clone() },
        kind: if report.kind.is_empty() { prior.kind } else { report.kind },
        status: if report.status == "running" && prior.status != "running" {
            // A row that already ended is not reopened by a later "still running": the
            // harness repeats its state on every poll, and the last word is the end.
            prior.status
        } else {
            report.status
        },
        label: if report.label.is_empty() { prior.label.clone() } else { report.label.clone() },
        title: report.title.clone().or_else(|| prior.title.clone()),
        output: report.output.clone().or_else(|| prior.output.clone()),
        started_at: report.started_at.or(prior.started_at),
        // A row that reached an end without a clock still gets one: the status stack keeps a
        // finished job on show for a moment only, and that window starts at `endedAt`.
        ended_at: report.ended_at.or(prior.ended_at).or_else(|| {
            let ended = report.status != "running" && prior.status == "running";
            ended.then(now_ms)
        }),
        exit_code: report.exit_code.or(prior.exit_code),
        widget: report.widget.clone().or_else(|| prior.widget.clone()),
        duration_ms: report.duration_ms.or(prior.duration_ms),
    }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// Every report merged over the rows the item already had, in the item's own order.
pub fn merge_call_jobs(prior: Option<&[BackgroundJob]>, reported: &[BackgroundJob]) -> Vec<BackgroundJob> {
    let mut out: Vec<BackgroundJob> = prior.map(<[BackgroundJob]>::to_vec).unwrap_or_default();
    for report in reported {
        match out.iter().position(|job| job.id == report.id) {
            Some(at) => out[at] = merge_job(&out[at], report),
            None => out.push(report.clone()),
        }
    }
    out.truncate(MAX_JOBS);
    out
}

/// A job's output as a row shows it: the tail, bounded.
pub fn job_output(text: &str) -> String {
    tail(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn each_harnesss_word_for_a_state_is_ours() {
        for (raw, ours) in [
            ("completed", "done"),
            ("success", "done"),
            ("error", "failed"),
            ("timed_out", "failed"),
            ("killed", "stopped"),
            ("in_progress", "running"),
            ("", "running"),
        ] {
            assert_eq!(status_of(raw), ours, "{raw}");
        }
    }

    #[test]
    fn omps_backgrounded_bash_becomes_one_shell_row() {
        let args = json!({ "command": "npm run dev", "i": "the dev server" });
        let details = json!({ "async": { "jobId": "bg_3", "state": "running" } });
        let jobs = jobs_from_call("bash", &args, Some(&details), "").expect("a job");
        assert_eq!(jobs.len(), 1);
        assert_eq!(jobs[0].id, "bg_3");
        assert_eq!(jobs[0].kind, "shell");
        assert_eq!(jobs[0].status, "running");
        assert_eq!(jobs[0].label, "npm run dev");
        assert_eq!(jobs[0].title.as_deref(), Some("the dev server"));
    }

    #[test]
    fn a_wait_list_reports_every_job_it_names() {
        let details = json!({ "jobs": [
            { "jobId": "bg_1", "state": "completed", "command": "make" },
            { "jobId": "bg_2", "state": "failed", "command": "pytest" },
        ]});
        let jobs = jobs_from_call("wait", &json!({}), Some(&details), "").expect("jobs");
        assert_eq!(jobs.len(), 2);
        assert_eq!(jobs[0].status, "done");
        assert_eq!(jobs[1].status, "failed");
    }

    #[test]
    fn the_bg_task_extension_returns_the_task_whole() {
        let details = json!({ "task": { "id": "bg-1", "status": "running", "command": "sleep 100", "title": "a nap" } });
        let jobs = jobs_from_call("bg_task", &json!({ "action": "spawn" }), Some(&details), "").expect("a job");
        assert_eq!(jobs[0].id, "bg-1");
        assert_eq!(jobs[0].kind, "shell");
        assert_eq!(jobs[0].title.as_deref(), Some("a nap"));
    }

    #[test]
    fn a_kendex_exit_is_the_same_shell_job_with_its_output_and_clock() {
        let task = json!({"task":{"id":"bg-1","command":"npm test","status":"completed","exitCode":0,"startedAt":1,"updatedAt":99},"outputTail":"all good"});
        let reports = kendex_reports(Some("kendex-background-tasks:event"), Some(&task));
        assert_eq!(reports.len(), 1);
        assert_eq!(reports[0].kind, "shell");
        assert_eq!(reports[0].status, "done");
        assert_eq!(reports[0].ended_at, Some(99));
        assert_eq!(reports[0].output.as_deref(), Some("all good"));
    }

    #[test]
    fn a_read_of_a_job_the_harness_dropped_says_it_is_gone() {
        let args = json!({ "path": "proc://bg_7" });
        let output = "Background job or service not found";
        let jobs = jobs_from_call("read", &args, None, output).expect("a job");
        assert_eq!(jobs[0].id, "bg_7");
        assert_eq!(jobs[0].status, "stopped", "no end report will ever come");
        // The same read on a job that is still there says nothing.
        assert!(jobs_from_call("read", &args, None, "still running").is_none());
    }

    #[test]
    fn a_call_about_no_job_reports_none() {
        assert!(jobs_from_call("read", &json!({ "path": "README.md" }), None, "# Notes").is_none());
        assert!(jobs_from_call("grep", &json!({ "pattern": "x" }), None, "a.ts").is_none());
    }

    #[test]
    fn a_report_merges_into_the_row_without_reopening_it() {
        let prior = BackgroundJob {
            id: "bg_1".into(),
            kind: "shell",
            status: "done",
            label: "make".into(),
            title: None,
            output: None,
            started_at: None,
            ended_at: None,
            exit_code: None,
            widget: None,
            duration_ms: None,
        };
        // A later poll repeating "running" must not undo the end.
        let repeated = BackgroundJob {
            status: "running",
            ..prior.clone()
        };
        assert_eq!(merge_job(&prior, &repeated).status, "done");
        // A real failure does replace it, and the report's own fields win.
        let failed = BackgroundJob {
            status: "failed",
            output: Some("boom".into()),
            ..prior.clone()
        };
        let merged = merge_job(&prior, &failed);
        assert_eq!(merged.status, "failed");
        assert_eq!(merged.output.as_deref(), Some("boom"));
    }

    #[test]
    fn merging_keeps_the_items_order_and_never_grows_past_the_cap() {
        let prior: Vec<BackgroundJob> = (0..3)
            .map(|n| BackgroundJob {
                id: format!("bg_{n}"),
                kind: "shell",
                status: "running",
                label: "x".into(),
                title: None,
                output: None,
                started_at: None,
                ended_at: None,
                exit_code: None,
                widget: None,
                duration_ms: None,
            })
            .collect();
        let report = BackgroundJob {
            status: "done",
            ..prior[1].clone()
        };
        let merged = merge_call_jobs(Some(&prior), &[report]);
        assert_eq!(merged.len(), 3, "a report updates a row, it does not add one");
        assert_eq!(merged[1].status, "done");
        assert_eq!(merged[0].status, "running");
    }

    #[test]
    fn every_field_a_row_carries_is_bounded() {
        let long = "y".repeat(500);
        let label = one_line(&long, LABEL_CHARS);
        assert!(label.chars().count() <= LABEL_CHARS);
        assert!(label.ends_with('…'));
        let tailed = job_output(&"z".repeat(5_000));
        assert!(tailed.chars().count() <= OUTPUT_CHARS);
        assert!(tailed.starts_with('…'), "the tail is what is kept");
    }
}
