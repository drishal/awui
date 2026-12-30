// Background jobs: commands and tasks an agent leaves running while it carries on,
// normalized from each harness's own shapes into one row (`src/server/harness/jobs.ts`).
//
// Every harness says this its own way. omp puts `details.async` on a
// backgrounded bash and streams `details.jobs[]` from its `wait`; Claude Code answers
// with a task id and later a notification; the bg_task extension returns the task whole.
// OpenCode's shell, Hermes's terminal, and DeepSeek Harness's bash name the job in their own
// answers; Grok and Codex say it outside the result, so their adapters state it as
// `details.backgroundJob`. Those five read their own end record into an `ended_job`, which
// every client then shows as one line (`job_end_line`).
// This module is the one place those shapes become a row, so a client never learns a
// harness's vocabulary.
//
// Everything is bounded: a label, a title, a tail of output, and a widget cut to a few
// blocks of a few items. Bounds count UTF-16 units, as the reference does.

use crate::types::HarnessEvent;
use serde_json::{Value, json};

const LABEL_CHARS: usize = 300;
const TITLE_CHARS: usize = 200;
const OUTPUT_CHARS: usize = 2000;
const MAX_JOBS: usize = 20;
const WORD_CHARS: usize = 120;
const MAX_BLOCKS: usize = 6;
const MAX_ITEMS: usize = 40;
const MAX_VALUES: usize = 60;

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
    if input.encode_utf16().count() > max {
        format!("{}…", crate::history::cut_utf16(input, max - 1))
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
    if input.encode_utf16().count() <= OUTPUT_CHARS {
        return input.to_string();
    }
    let (mut units, mut at) = (0, input.len());
    for (start, ch) in input.char_indices().rev() {
        if units + ch.len_utf16() > OUTPUT_CHARS - 1 {
            break;
        }
        units += ch.len_utf16();
        at = start;
    }
    format!("…{}", &input[at..])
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

/// A figure as JavaScript prints and stores it: a whole number has no fraction.
fn number(value: Option<&Value>) -> Option<Value> {
    crate::subagents::number_value(value)
}

fn millis(value: Option<&Value>) -> Option<i64> {
    value.and_then(Value::as_f64).filter(|n| n.is_finite()).map(|n| n.round() as i64)
}

/// A widget's word: one short line; a number is written as one.
fn word(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(text)) => one_line(text, WORD_CHARS),
        Some(Value::Number(_)) => number(value).map(|n| n.to_string()).unwrap_or_default(),
        _ => String::new(),
    }
}

/// Keep only what a widget said: an empty word is an absent field.
fn put(out: &mut Value, key: &str, text: String) {
    if !text.is_empty() {
        out[key] = json!(text);
    }
}

fn put_tone(out: &mut Value, raw: Option<&Value>) {
    if let Some(tone) = raw.and_then(Value::as_str).filter(|tone| matches!(*tone, "success" | "error" | "warning" | "info" | "muted" | "accent")) {
        out["tone"] = json!(tone);
    }
}

/// One widget block in our shape, or `None` for a kind no client draws.
fn block(raw: &Value) -> Option<Value> {
    let items: Vec<&Value> = raw.get("items").and_then(Value::as_array).into_iter().flatten().filter(|item| item.is_object()).take(MAX_ITEMS).collect();
    let kind = raw.get("kind").and_then(Value::as_str)?;
    let mut out = json!({ "kind": kind });
    match kind {
        "meter" => {
            let value = raw.get("value").and_then(Value::as_f64)?.clamp(0.0, 1.0);
            put(&mut out, "label", word(raw.get("label")));
            out["value"] = number(Some(&json!(value)))?;
            put(&mut out, "text", word(raw.get("text")));
            put_tone(&mut out, raw.get("tone"));
        }
        "text" => {
            let text = word(raw.get("text"));
            if text.is_empty() {
                return None;
            }
            out["text"] = json!(text);
        }
        "stat" | "grid" => {
            if items.is_empty() {
                return None;
            }
            if kind == "grid" {
                put(&mut out, "label", word(raw.get("label")));
            }
            out["items"] = items
                .iter()
                .map(|item| {
                    let mut row = json!({ "label": word(item.get("label")) });
                    if kind == "stat" {
                        row["text"] = json!(word(item.get("text").filter(|text| !text.is_null()).or_else(|| item.get("value"))));
                    } else {
                        put(&mut row, "text", word(item.get("text")));
                    }
                    put_tone(&mut row, item.get("tone"));
                    row
                })
                .collect();
        }
        "bars" => {
            let bars: Vec<Value> = items
                .iter()
                .filter_map(|item| {
                    let mut row = json!({ "label": word(item.get("label")), "value": number(item.get("value"))? });
                    put(&mut row, "text", word(item.get("text")));
                    put_tone(&mut row, item.get("tone"));
                    Some(row)
                })
                .collect();
            if bars.is_empty() {
                return None;
            }
            put(&mut out, "label", word(raw.get("label")));
            out["items"] = json!(bars);
            if let Some(max) = number(raw.get("max")) {
                out["max"] = max;
            }
        }
        "spark" => {
            let values: Vec<Value> = raw.get("values").and_then(Value::as_array).into_iter().flatten().filter_map(|value| number(Some(value))).collect();
            if values.is_empty() {
                return None;
            }
            put(&mut out, "label", word(raw.get("label")));
            out["values"] = json!(values[values.len().saturating_sub(MAX_VALUES)..]);
            put(&mut out, "last", word(raw.get("last")));
            for key in ["min", "max"] {
                if let Some(bound) = number(raw.get(key)) {
                    out[key] = bound;
                }
            }
        }
        _ => return None,
    }
    Some(out)
}

/// omp's job widget, bounded; `None` when it says nothing drawable.
pub fn job_widget(raw: Option<&Value>) -> Option<Value> {
    let raw = raw.filter(|raw| raw.is_object())?;
    let blocks: Vec<Value> = raw.get("blocks").and_then(Value::as_array).into_iter().flatten().filter_map(block).take(MAX_BLOCKS).collect();
    let mut out = json!({});
    put(&mut out, "title", word(raw.get("title")));
    put(&mut out, "stage", word(raw.get("stage")));
    if let Some(headline) = raw.get("headline") {
        let text = word(headline.get("text"));
        if !text.is_empty() {
            out["headline"] = json!({ "text": text });
            put(&mut out["headline"], "label", word(headline.get("label")));
        }
    }
    if blocks.is_empty() && out.as_object().is_some_and(serde_json::Map::is_empty) {
        return None;
    }
    out["blocks"] = json!(blocks);
    Some(out)
}

/// One of omp's job records (a `wait` result's, or an `async-result` message's).
fn omp_job(raw: &Value) -> Option<BackgroundJob> {
    let id = [text(raw.get("id")), text(raw.get("jobId"))].into_iter().find(|id| !id.is_empty())?;
    let label = text(raw.get("label"));
    let intent = text(raw.get("intent"));
    let output = text(raw.get("resultText"));
    Some(BackgroundJob {
        kind: if text(raw.get("type")) == "task" { "task" } else { "shell" },
        status: status_of(&text(raw.get("status"))),
        label: one_line(if label.is_empty() { &id } else { &label }, LABEL_CHARS),
        id,
        title: (!intent.is_empty()).then(|| one_line(&intent, TITLE_CHARS)),
        output: (!output.is_empty()).then(|| tail(&output)),
        started_at: None,
        ended_at: None,
        exit_code: raw.get("exitCode").and_then(Value::as_i64),
        widget: job_widget(raw.get("widget")),
        duration_ms: millis(raw.get("durationMs")),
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
        ended_at: (status != "running").then(|| raw.get("updatedAt")).flatten().and_then(Value::as_i64),
        exit_code: raw.get("exitCode").and_then(Value::as_i64),
        widget: None,
        duration_ms: None,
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
    if let Some(job) = watched_job(args, output) { return Some(vec![job]); }
    if let Some(stated) = details.get("backgroundJob") { return Some(vec![job_from_json(stated)]); }
    // OpenCode's shell, Hermes's terminal, and DSH's bash: asked for, or moved there after a timeout.
    let shell = if text(details.get("status")) == "running" { text(details.get("shellID")) } else { String::new() };
    let session = text(details.get("session_id"));
    let moved = if !shell.is_empty() { shell }
        else if session.strip_prefix("proc_").is_some_and(|rest| !rest.is_empty() && rest.chars().all(|ch| ch.is_ascii_alphanumeric() || ch == '_')) { session }
        else if name == "bash" { dsh_background(output).unwrap_or_default() }
        else { String::new() };
    if !moved.is_empty() { return Some(vec![ended_job(&moved, "running", &text(args.get("command")), &text(args.get("description")), None, "")]); }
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
        if !gone.is_empty() && starts_with_words(output, "Background job or service not found") {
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
        if !task_id.is_empty() && starts_with_words(&said, "Successfully stopped") {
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

/// `awui jobwatch`'s job, from a call that ran it and its first line: a command in a tmux session, whose log
/// `job_files.rs` follows.
fn watched_job(args: &Value, output: &str) -> Option<BackgroundJob> {
    let command = match args.get("command") {
        Some(Value::Array(words)) => words.iter().map(|word| text(Some(word))).collect::<Vec<_>>().join(" "),
        Some(Value::String(command)) if !command.is_empty() => command.clone(),
        _ => text(args.get("cmd")),
    };
    // The words after the launcher and its own option: what it runs.
    let (before, rest) = command.split_once(" jobwatch ").or_else(|| command.split_once("\tjobwatch "))?;
    let program = before.split_whitespace().next_back()?;
    if !matches!(program.rsplit(|c: char| !c.is_ascii_alphanumeric() && c != '-').next()?, "awui" | "awui-serve") { return None; }
    let mut rest = rest.trim_start();
    if let Some(named) = rest.strip_prefix("--tmux").filter(|named| named.starts_with([' ', '='])) {
        rest = named[1..].trim_start().split_once(char::is_whitespace).map_or("", |(_, rest)| rest.trim_start());
    }
    let rest = rest.strip_prefix("-- ").unwrap_or(rest);
    let id = output.lines().find_map(|line| line.strip_prefix("jobwatch: ")?.split_once(" /").map(|(id, _)| id)).filter(|id| crate::job_files::is_jobwatch_id(id))?;
    let title = ["description", "i", "intent"].iter().map(|key| text(args.get(*key))).find(|title| !title.is_empty());
    Some(BackgroundJob {
        id: id.to_string(),
        kind: "shell",
        status: "running",
        label: one_line(if rest.is_empty() { id } else { rest }, LABEL_CHARS),
        title: title.map(|title| one_line(&title, TITLE_CHARS)),
        output: None,
        started_at: None,
        ended_at: None,
        exit_code: None,
        widget: None,
        duration_ms: None,
    })
}

/// The job in DeepSeek Harness's answer to a backgrounded bash, or to one it moved there after its timeout.
fn dsh_background(output: &str) -> Option<String> {
    let said = output.trim_end();
    let said = said.strip_suffix(']').unwrap_or(said);
    let id = said.strip_prefix("started background job ").or_else(|| said.rsplit_once("; moved to background job ").map(|(_, id)| id))?;
    (!id.is_empty() && id.chars().all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-'))).then(|| id.to_string())
}

/// How a harness says a job stands, bounded. A command that ran to its end but exited badly failed,
/// whatever the harness calls it.
pub fn ended_job(id: &str, state: &str, label: &str, title: &str, exit_code: Option<i64>, output: &str) -> BackgroundJob {
    let said = status_of(state);
    BackgroundJob {
        id: id.to_string(),
        kind: "shell",
        status: if said == "done" && exit_code.is_some_and(|code| code != 0) { "failed" } else { said },
        label: one_line(if label.is_empty() { id } else { label }, LABEL_CHARS),
        title: (!title.trim().is_empty()).then(|| one_line(title, TITLE_CHARS)),
        output: (!output.trim().is_empty()).then(|| tail(output.trim())),
        started_at: None,
        ended_at: None,
        exit_code,
        widget: None,
        duration_ms: None,
    }
}

/// A job's end as the one line the chat shows for it, in the words Claude Code uses for its own.
pub fn job_end_line(job: &BackgroundJob) -> String {
    let how = match job.status { "done" => "completed", "failed" => "failed", "stopped" => "was stopped", _ => "is still running" };
    let what = if job.kind == "task" { "agent" } else { "command" };
    let exit = job.exit_code.map(|code| format!(" (exit code {code})")).unwrap_or_default();
    format!("Background {what} \"{}\" {how}{exit}", cut(job.title.as_deref().unwrap_or(&job.label), WORD_CHARS))
}

/// The same end as the history fold's message for it: the line, and the report for the call that started the job.
pub fn job_end_message(job: &BackgroundJob, wakes: bool) -> Value {
    let mut message = json!({"role":"custom","customType":"background-task","display":true,"content":job_end_line(job),"details":{"jobs":[job.to_json()]}});
    if wakes { message["wakes"] = json!(true); }
    message
}

/// The end reported to a transcript an adapter builds itself: the line, and the calls that hold the job.
pub fn apply_job_end(items: &mut Vec<Value>, job: &BackgroundJob, id: &str, wakes: bool, at: Option<i64>) {
    for item in items.iter_mut() {
        let Some(rows) = item.get("jobs").and_then(Value::as_array) else { continue };
        let known: Vec<_> = rows.iter().map(job_from_json).collect();
        if let Some(next) = apply_job_reports(&known, std::slice::from_ref(job), at) { item["jobs"] = next.iter().map(BackgroundJob::to_json).collect(); }
    }
    let mut row = json!({"kind":"notice","id":id,"level":"info","title":"Background task","text":job_end_line(job)});
    if wakes { row["wakes"] = json!(true); }
    if let Some(at) = at { row["at"] = json!(at); }
    items.push(row);
}

/// The end reported live. `wakes` when it began a run, which the adapter has already said is busy.
pub fn job_end_events(job: &BackgroundJob, wakes: bool) -> [HarnessEvent; 2] {
    [HarnessEvent::JobReports { jobs: vec![job.to_json()] }, HarnessEvent::TaskNotice { text: job_end_line(job), wakes }]
}

/// A Claude Code task's state (a `task_notification` or `task_updated` frame, or its file's record), as a report.
/// Its usual summary is a sentence about the end, which the notice shows whole: the exit code is read from it,
/// and the job keeps its own name.
pub fn claude_task_report(id: &str, state: &str, summary: &str) -> BackgroundJob {
    let said = summary.trim();
    let ended = ["Background command \"", "Agent \"", "Monitor \""].iter().any(|start| said.starts_with(start));
    let exit = said.rsplit_once("exit code ").and_then(|(_, code)| code.trim_end_matches(')').parse().ok()).filter(|_| ended);
    // The state is Claude Code's own word: an exit code never changes it.
    BackgroundJob { exit_code: exit, ..ended_job(id, state, "", if ended { "" } else { said }, None, "") }
}

/// Whether an answer opens with these words, in any case and after any blank lines.
fn starts_with_words(text: &str, words: &str) -> bool {
    text.trim_start().get(..words.len()).is_some_and(|head| head.eq_ignore_ascii_case(words))
}

/// The jobs a message the harness injects reports on: omp's `async-result`, the bg_task
/// extension's exit event, or the `background-task` record Claude Code's file gives. Live
/// completions and a reopened transcript both read this, so the row says the same thing.
pub fn job_reports(custom_type: Option<&str>, content: &str, details: Option<&Value>) -> Vec<BackgroundJob> {
    let Some(details) = details else { return Vec::new() };
    let rows = || details.get("jobs").and_then(Value::as_array).into_iter().flatten().filter(|row| row.is_object());
    match custom_type {
        Some("async-result") => {
            let mut jobs: Vec<BackgroundJob> = rows().filter_map(omp_job).collect();
            // One job without output of its own: the message is its output, wrapped in a notice.
            let said = content.trim_start();
            let said = said.strip_prefix("<system-notice>").map_or(content, str::trim_start);
            let said = said.trim_end().strip_suffix("</system-notice>").unwrap_or(said);
            if let [job] = jobs.as_mut_slice() && job.output.is_none() && !said.is_empty() {
                job.output = Some(tail(said));
            }
            jobs
        }
        Some("kendex-background-tasks:event") => details
            .get("task")
            .and_then(bg_task)
            .map(|mut job| {
                job.output = details.get("outputTail").and_then(Value::as_str).filter(|output| !output.is_empty()).map(tail);
                job
            })
            .into_iter()
            .collect(),
        Some("background-task") => rows()
            .filter(|row| !text(row.get("id")).is_empty())
            .map(|row| ended_job(&text(row.get("id")), &text(row.get("status")), &text(row.get("label")), &text(row.get("title")), row.get("exitCode").and_then(Value::as_i64), &text(row.get("output"))))
            .collect(),
        _ => Vec::new(),
    }
}

/// Merge a job reporting in into the row a client already shows: the report wins on what it
/// carries, the earlier row keeps what the report does not mention, and a finished job never
/// goes back to running (a late, stale snapshot).
pub fn merge_job(prior: &BackgroundJob, report: &BackgroundJob) -> BackgroundJob {
    if prior.status != "running" && report.status == "running" {
        return prior.clone();
    }
    BackgroundJob {
        id: report.id.clone(),
        kind: report.kind,
        // omp calls an agent it was told to cancel "failed".
        status: if prior.status == "stopped" && report.status == "failed" { prior.status } else { report.status },
        // A report that knows only the id does not take the command's name away.
        label: if report.label.is_empty() || report.label == report.id && prior.label != prior.id { prior.label.clone() } else { report.label.clone() },
        title: report.title.clone().or_else(|| prior.title.clone()),
        output: report.output.clone().or_else(|| prior.output.clone()),
        started_at: report.started_at.or(prior.started_at),
        ended_at: report.ended_at.or(prior.ended_at),
        exit_code: report.exit_code.or(prior.exit_code),
        widget: report.widget.clone().or_else(|| prior.widget.clone()),
        duration_ms: report.duration_ms.or(prior.duration_ms),
    }
}

/// The jobs a call names now, each over what the call already knew about it.
pub fn merge_call_jobs(prior: Option<&[BackgroundJob]>, reported: &[BackgroundJob]) -> Vec<BackgroundJob> {
    reported
        .iter()
        .map(|job| match prior.and_then(|prior| prior.iter().find(|known| known.id == job.id)) {
            Some(known) => merge_job(known, job),
            None => job.clone(),
        })
        .collect()
}

/// Apply reports to a call's jobs; `None` when none of them is this call's. When a report ends
/// a job and says no time of its own, `at` is when it ended.
pub fn apply_job_reports(jobs: &[BackgroundJob], reports: &[BackgroundJob], at: Option<i64>) -> Option<Vec<BackgroundJob>> {
    let mut changed = false;
    let next = jobs
        .iter()
        .map(|job| {
            let Some(report) = reports.iter().find(|report| report.id == job.id) else { return job.clone() };
            changed = true;
            let mut merged = merge_job(job, report);
            if merged.status != "running" && job.status == "running" && merged.ended_at.is_none() {
                merged.ended_at = at;
            }
            merged
        })
        .collect();
    changed.then_some(next)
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
            { "id": "bg_1", "type": "bash", "status": "completed", "label": "make", "intent": "Building", "durationMs": 111501, "resultText": "ok",
              "widget": { "title": "make", "blocks": [{ "kind": "meter", "value": 1.0, "tone": "loud" }, { "kind": "nope" }] } },
            { "id": "bg_2", "type": "bash", "status": "failed", "label": "pytest" },
        ]});
        let jobs = jobs_from_call("wait", &json!({}), Some(&details), "").expect("jobs");
        assert_eq!(jobs.len(), 2);
        assert_eq!(jobs[0].status, "done");
        assert_eq!(jobs[1].status, "failed");
        assert_eq!((jobs[0].label.as_str(), jobs[0].title.as_deref(), jobs[0].output.as_deref(), jobs[0].duration_ms), ("make", Some("Building"), Some("ok"), Some(111_501)));
        assert_eq!(jobs[0].widget, Some(json!({ "title": "make", "blocks": [{ "kind": "meter", "value": 1 }] })), "an unknown tone or block is left out");
    }

    #[test]
    fn omps_async_result_gives_one_job_the_message_as_its_output() {
        let details = json!({ "jobs": [{ "jobId": "bg_1", "type": "bash", "status": "completed" }] });
        let reports = job_reports(Some("async-result"), "<system-notice>\nBuilt it.\n</system-notice>\n", Some(&details));
        assert_eq!((reports[0].id.as_str(), reports[0].status, reports[0].output.as_deref()), ("bg_1", "done", Some("Built it.\n")));
        assert!(job_reports(Some("anything"), "", Some(&details)).is_empty());
    }

    #[test]
    fn a_report_ends_only_the_row_it_names_and_keeps_its_command() {
        let job = |id: &str, label: &str, status| BackgroundJob { status, ..job_from_json(&json!({ "id": id, "label": label })) };
        let held = [job("a", "make", "running"), job("b", "test", "running")];
        let next = apply_job_reports(&held, &[job("a", "a", "done")], Some(9)).expect("a is this call's");
        assert_eq!((next[0].label.as_str(), next[0].status, next[0].ended_at), ("make", "done", Some(9)));
        assert_eq!((next[1].status, next[1].ended_at), ("running", None));
        assert!(apply_job_reports(&held, &[job("c", "c", "done")], None).is_none());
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
        let reports = job_reports(Some("kendex-background-tasks:event"), "", Some(&task));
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
        let stopped = BackgroundJob { status: "stopped", ..prior.clone() };
        assert_eq!(merge_job(&stopped, &failed).status, "stopped");
    }

    #[test]
    fn every_field_a_row_carries_is_bounded() {
        let long = "y".repeat(500);
        let label = one_line(&long, LABEL_CHARS);
        assert!(label.chars().count() <= LABEL_CHARS);
        assert!(label.ends_with('…'));
        let tailed = job_output(&"z".repeat(5_000));
        assert_eq!(tailed.chars().count(), OUTPUT_CHARS);
        assert!(tailed.starts_with('…'), "the tail is what is kept");
    }
}
