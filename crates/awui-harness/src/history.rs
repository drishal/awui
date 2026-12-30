//! Read-only Pi-family session reconstruction.
//!
//! A JSONL line is reduced to a compact projection while it is in hand; the file itself and a tree of
//! generic JSON Values are never retained. The final entry is the active branch's leaf. Compaction
//! cuts the branch exactly as session-files.ts does. Pi and omp therefore resume the same conversation
//! the harness would offer through get_messages, not a prefix of all attempts written to disk.

use std::collections::{HashMap, HashSet};

use serde_json::{Value, json};

// Reference history keeps every item on the active branch; tool payloads have their own bounds.
const MAX_TOOL_OUTPUT_CHARS: usize = 16_000;
const MAX_TOOL_ARGS_CHARS: usize = 4_000;
pub(crate) const NO_RESULT: &str = "No result: the run ended before this call answered.";
const HANDOFF_MARK: &str = "[Handed off from another harness] ";

#[derive(Debug)]
enum Item {
    User { id: String, text: String, at: Option<i64>, image_count: usize, images: Vec<Value> },
    Assistant { id: String, text: String, thinking: String, at: Option<i64>, model: Option<String>, error: Option<String> },
    Tool(Tool),
    Notice { id: String, title: Option<String>, text: String, detail: Option<String>, format: Option<String>, at: Option<i64>, wakes: bool },
}

#[derive(Debug)]
struct Tool {
    id: String,
    name: String,
    args: String,
    raw_args: Value,
    status: &'static str,
    output: String,
    truncated: bool,
    category: &'static str,
    summary: String,
    paths: Vec<String>,
    at: Option<i64>,
    ended_at: Option<i64>,
    diff: Option<crate::tool_diff::ToolDiff>,
    diff_stat: Option<(usize, usize)>,
    plan: Option<String>,
    subagents: Option<Value>,
    jobs: Vec<crate::jobs::BackgroundJob>,
    images: Vec<Value>,
    render: Option<Value>,
    script: Option<Value>,
    exit_code: Option<i64>,
}

impl Tool {
    fn new(call: &Value, at: Option<i64>) -> Self {
        let id = js_string(call.get("id"));
        let name = call.get("name").and_then(Value::as_str).unwrap_or("tool").to_string();
        let raw_args = call.get("arguments").cloned().unwrap_or_else(|| json!({}));
        let meaningful = tool_summary(&raw_args, &name);
        let summary = if meaningful.is_empty() { summary_from_raw(call) } else { meaningful };
        let category = crate::tool_kind::tool_category(&name).as_str();
        let paths = tool_paths(&raw_args);
        // A write to a tool device (`write xd://render_html`) changes no file: no diff, no change count.
        let edits = matches!(category, "edit" | "write") && !paths.is_empty();
        let diff = if edits { crate::tool_diff::args_diff(&raw_args) } else { None };
        let cell = (name == "eval").then(|| crate::codemode::omp_start(&raw_args));
        Self {
            id, name: name.clone(), args: stringify_args(&raw_args, category == "edit", matches!(name.as_str(),"codemode"|"eval")), summary, paths,
            subagents: (category == "agent").then(|| crate::subagents::runs_from_args(&raw_args)).flatten(),
            plan: crate::tool_kind::plan_from_args(&name, Some(&raw_args)), raw_args, status: "running", output: String::new(), truncated: false,
            category, at, ended_at: None, diff, diff_stat: None, jobs: Vec::new(), images: Vec::new(), render: None,
            script: cell.or_else(|| (name == "codemode").then(|| json!({"calls":[]}))), exit_code: None,
        }
    }

    fn set_diff(&mut self) {
        self.diff_stat = self.diff.as_ref().map(|diff| (diff.added, diff.removed));
        if self.status == "error" { self.diff_stat = None; }
    }
}

#[derive(Debug)]
struct ToolResult {
    call_id: String,
    output: String,
    is_error: bool,
    at: Option<i64>,
    details: Option<Value>,
    nested: Option<Value>,
    images: Vec<Value>,
}

#[derive(Debug)]
enum Projection {
    Empty,
    Items(Vec<Item>),
    Result(ToolResult),
    Compaction { at: Option<i64>, kept: Option<String> },
    BranchSummary,
    /// A page a script's inner call published: the script's call id and the reference.
    ScriptPage(String, Value),
    Custom { kind: Option<String>, text: String, details: Option<Value>, display: bool, at: Option<i64>, wakes: bool },
}

type Record = Projection;

#[derive(Default)]
struct Entries {
    records: Vec<Record>,
    parents: Vec<Option<usize>>,
    latest: HashMap<String, usize>,
    saw_header: bool,
}

impl Entries {
    fn line(&mut self, line: &str) {
        let Ok(entry) = serde_json::from_str::<Value>(line) else { return };
        let Some(entry) = entry.as_object() else { return };
        let kind = entry.get("type").and_then(Value::as_str).unwrap_or("");
        if !self.saw_header && matches!(kind, "title" | "session") {
            self.saw_header |= kind == "session";
            return;
        }
        let index = self.records.len();
        let parent = entry.get("parentId").and_then(Value::as_str).and_then(|id| self.latest.get(id).copied());
        if let Some(id) = entry.get("id").and_then(Value::as_str) { self.latest.insert(id.to_string(), index); }
        self.parents.push(parent);
        self.records.push(project_line(entry, kind));
    }
}

fn project_line(entry: &serde_json::Map<String, Value>, kind: &str) -> Projection {
    match kind {
        "message" => {
            let Some(message) = entry.get("message") else { return Projection::Empty };
            let at = message.get("timestamp").and_then(timestamp).or_else(|| entry.get("timestamp").and_then(timestamp)).filter(|at| *at != 0);
            match message.get("role").and_then(Value::as_str).unwrap_or("") {
                "user" => Projection::Items(vec![Item::User { id: String::new(), text: text_of(message.get("content"), false), at, image_count: image_count(message.get("content")), images: image_refs(message.get("content"), 8) }]),
                "assistant" => {
                    let (text, thinking) = assistant_parts(message);
                    let mut items = Vec::new();
                    if message.get("model").and_then(Value::as_str) == Some("handoff") && thinking.is_empty() {
                        if let Some(item) = handoff_record(&text, at) { items.push(item); } else if !text.is_empty() {
                            // An ordinary assistant message from the previous harness is still conversation.
                            // Only the tool marker becomes a foreign tool row, never the whole seed.
                            items.push(Item::Assistant { id: String::new(), text, thinking, at, model: message.get("model").and_then(Value::as_str).map(str::to_string), error:None });
                        }
                    } else {
                        let error = match message.get("stopReason").and_then(Value::as_str) {
                            Some("error") => Some(message.get("errorMessage").and_then(Value::as_str).filter(|text| !text.is_empty()).unwrap_or("Request failed").to_string()),
                            Some("aborted") => Some("Stopped".to_string()),
                            _ => None,
                        };
                        if !text.is_empty() || !thinking.is_empty() || error.is_some() {
                            items.push(Item::Assistant { id: String::new(), text, thinking, at, model: message.get("model").and_then(Value::as_str).map(str::to_string), error });
                        }
                    }
                    for block in message.get("content").and_then(Value::as_array).into_iter().flatten() {
                        if block.get("type").and_then(Value::as_str) == Some("toolCall") { items.push(Item::Tool(Tool::new(block, at))); }
                    }
                    Projection::Items(items)
                }
                // A harness whose own list keeps what stood before its compaction (OpenCode): the notice, nothing dropped.
                "compactionSummary" => Projection::Items(vec![compaction_notice(at)]),
                "branchSummary" => Projection::Items(vec![Item::Notice { id: String::new(), title: None, text: "Returned from another branch (summarized)".to_string(), detail: None, format: None, at, wakes: false }]),
                "custom" => Projection::Custom {
                    kind: message.get("customType").and_then(Value::as_str).map(str::to_string),
                    text: text_of(message.get("content"), false), details: message.get("details").cloned(),
                    display: message.get("display").and_then(Value::as_bool) == Some(true), at,
                    wakes: message.get("wakes").and_then(Value::as_bool) == Some(true),
                },
                "toolResult" => {
                    let output = text_of(message.get("content"), true);
                    let details = message.get("details").cloned();
                    Projection::Result(ToolResult {
                        call_id: js_string(message.get("toolCallId")), is_error: message.get("isError").and_then(Value::as_bool) == Some(true), at,
                        output: if message.get("details").and_then(|details| details.get("nestedCalls")).is_some() { script_output(&output) } else { output },
                        details, nested: message.get("nestedCalls").cloned(), images: image_refs(message.get("content"), 8),
                    })
                }
                _ => Projection::Empty,
            }
        }
        "compaction" => Projection::Compaction { at: entry.get("timestamp").and_then(timestamp).filter(|at| *at != 0), kept: entry.get("firstKeptEntryId").and_then(Value::as_str).map(str::to_string) },
        "branch_summary" => Projection::BranchSummary,
        "custom" if entry.get("customType").and_then(Value::as_str) == Some(crate::render_token::SCRIPT_PAGE_ENTRY) =>
            entry.get("data").and_then(crate::render_token::script_page).map_or(Projection::Empty, |(script, page)| Projection::ScriptPage(script, page)),
        "custom_message" => Projection::Custom {
            kind: entry.get("customType").and_then(Value::as_str).map(str::to_string),
            text: text_of(entry.get("content"), false), details: entry.get("details").cloned(),
            display: entry.get("display").and_then(Value::as_bool) == Some(true), at: None, wakes: false,
        },
        _ => Projection::Empty,
    }
}

#[derive(Default)]
struct History {
    items: Vec<Option<Item>>,
    tools: HashMap<String, usize>,
    next: usize,
}

impl History {
    fn push(&mut self, mut item: Item) {
        if let Item::Tool(tool) = &item { self.tools.insert(tool.id.clone(), self.items.len()); }
        // Ids mint at push, in creation order, exactly as the TS fold's nextId does; minting
        // them later from the final counter gave every row the same suffix.
        match &mut item {
            Item::User { id, .. } => *id = self.mint("u"),
            Item::Assistant { id, .. } => *id = self.mint("a"),
            Item::Notice { id, .. } => *id = self.mint("n"),
            // A handoff record's tool consumed a counter slot in the TS mint (`ht{n}`); keep
            // the sequence aligned even though this port names the record by its tool.
            Item::Tool(tool) if tool.id.starts_with("handoff:") => { self.next += 1; }
            Item::Tool(_) => {}
        }
        self.items.push(Some(item));
    }

    fn append(&mut self, items: Vec<Item>) { for item in items { self.push(item); } }

    fn mint(&mut self, prefix: &str) -> String { let id = format!("h{prefix}{}", self.next); self.next += 1; id }

    fn result(&mut self, result: ToolResult) {
        let Some(index) = self.tools.get(&result.call_id).copied() else { return };
        let Some(Item::Tool(tool)) = self.items.get_mut(index).and_then(Option::as_mut) else { return };
        // A script's report header ("Script completed", a wall time) is said by the row itself.
        let whole = if is_script(&tool.name) { script_output(&result.output) } else { result.output };
        let details = result.details.as_ref().unwrap_or(&Value::Null);
        let (output, truncated) = bound_text(whole.as_str(), MAX_TOOL_OUTPUT_CHARS);
        tool.output = output;
        tool.truncated = truncated;
        tool.status = if result.is_error { "error" } else { "done" };
        tool.ended_at = result.at;
        tool.images = result.images;
        if crate::tool_kind::is_render_call(&tool.name, Some(&tool.raw_args)) {
            tool.render = render_reference(details).or_else(|| render_marker(&tool.output));
            if tool.render.is_some() { tool.output = strip_render_marker(&tool.output); }
        }
        if tool.category == "command" { tool.exit_code = details.get("exit").and_then(Value::as_i64); }
        // The harness's own diff beats the arguments' one; with neither, its output's own count. A call that is
        // not an edit by name can still report one (a script that ran edits).
        let edits = matches!(tool.category, "edit" | "write") && !tool.paths.is_empty();
        let reported = (tool.name == "insert").then(|| crate::tool_diff::insert_diff(details)).flatten()
            .or_else(|| crate::tool_diff::result_diff(details, if edits { &whole } else { "" }));
        if reported.is_some() { tool.diff = reported; }
        if tool.diff.is_some() { tool.set_diff(); } else if edits { tool.diff_stat = output_diff_stat(&tool.output).filter(|_| !result.is_error); }
        for path in changed_paths(details) { if !tool.paths.contains(&path) { tool.paths.push(path); } }
        if tool.category == "agent" || crate::subagents::has_agent_cells(details) {
            if let Some(info) = crate::subagents::runs_from_details(&result.call_id, details, tool.subagents.as_ref()) {
                tool.subagents = Some(crate::subagents::settle_runs(&info, &whole, result.is_error));
            }
        }
        if tool.plan.is_none() { tool.plan = crate::tool_kind::plan_from_details(Some(details)); }
        let mut ended = Vec::new();
        if let Some(mut jobs) = crate::jobs::jobs_from_call(&tool.name, &tool.raw_args, Some(details), &whole) {
            for job in &mut jobs {
                // The call that started it is when it began, for a harness that says no time of its own.
                if job.status == "running" && job.started_at.is_none() { job.started_at = tool.at; }
            }
            ended = jobs.iter().filter(|job| job.status != "running").cloned().collect();
            tool.jobs = jobs;
        }
        if is_script(&tool.name) {
            let mut record = details.clone();
            if tool.name == "eval" { record = crate::codemode::omp_script(Some(details)); }
            if let Some(nested) = result.nested { if !record.is_object() { record = json!({}); } record["nestedCalls"] = nested; }
            let previous = tool.script.clone().unwrap_or_else(||json!({"calls":[]}));
            tool.script = Some(crate::codemode::merge(&previous,Some(&record)));
            // A session from before the page entry existed: a script that returned the render call's own answer
            // still carries the reference line. Only a script whose render call worked is read for one.
            let rendered = tool.name == "codemode" && tool.script.as_ref().and_then(|script| script["calls"].as_array())
                .is_some_and(|calls| calls.iter().any(|call| call["name"] == crate::render_token::RENDER_TOOL && call["status"] == "done"));
            if rendered && tool.render.is_none() { tool.render = render_marker(&tool.output); }
            if let Some(script) = &mut tool.script { crate::codemode::settle(script); }
        }
        // A wait that saw a job end tells the call that started it too, and a wait or a proc read reports
        // on background runs another call launched.
        let reports = crate::subagents::detail_reports(details);
        self.report(&ended, &reports, result.at);
    }

    fn script_page(&mut self, script: &str, page: Value) {
        let Some(index) = self.tools.get(script).copied() else { return };
        let Some(Item::Tool(tool)) = self.items.get_mut(index).and_then(Option::as_mut) else { return };
        if tool.name == "codemode" { tool.render = Some(page); }
    }

    /// Fold what one row learned about background work into the calls that started it.
    fn report(&mut self, jobs: &[crate::jobs::BackgroundJob], runs: &[Value], at: Option<i64>) {
        if jobs.is_empty() && runs.is_empty() { return; }
        for item in self.items.iter_mut().flatten() {
            let Item::Tool(tool) = item else { continue };
            if let Some(next) = crate::jobs::apply_job_reports(&tool.jobs, jobs, at) { tool.jobs = next; }
            if let Some(next) = tool.subagents.as_ref().and_then(|info| crate::subagents::apply_reports(info, runs)) { tool.subagents = Some(next); }
        }
    }

    fn custom(&mut self, kind: Option<&str>, text: &str, details: Option<&Value>, display: bool, at: Option<i64>, wakes: bool) {
        self.report(&crate::jobs::job_reports(kind, text, details), &crate::subagents::message_reports(kind, text, details), at);
        if !display { return; }
        let text = text.trim();
        if text.is_empty() { return; }
        let Some((title, summary, detail, markdown)) = extension_message_text(kind,text) else { return };
        let format = markdown.map(|format| format.to_string());
        self.push(Item::Notice { id: String::new(), title:Some(title),text:summary,detail:Some(detail),format,at,wakes });
    }

    fn finish(mut self) -> Vec<Value> {
        let mut out = Vec::new();
        for item in std::mem::take(&mut self.items).into_iter().flatten() {
            out.push(match item {
                Item::User { id, text, at, image_count, images } => {
                    let mut row = json!({"kind":"user","id":id,"text":text});
                    stamp(&mut row, at);
                    if image_count > 0 { row["imageCount"] = json!(image_count); }
                    if !images.is_empty() { row["images"] = json!(images); }
                    row
                }
                Item::Assistant { id, text, thinking, at, model, error } => {
                    let mut row = json!({"kind":"assistant","id":id,"text":text,"thinking":thinking,"streaming":false});
                    stamp(&mut row, at);
                    if let Some(model) = model { row["model"] = json!(model); }
                    if let Some(error) = error { row["error"] = json!(error); }
                    row
                }
                Item::Notice { id, title, text, detail, format, at, wakes } => {
                    let mut row = json!({"kind":"notice","id":id,"level":"info","text":text});
                    stamp(&mut row, at);
                    if let Some(title) = title { row["title"] = json!(title); }
                    if let Some(detail) = detail { row["detail"] = json!(detail); }
                    if let Some(format) = format { row["detailFormat"] = json!(format); }
                    if wakes { row["wakes"] = json!(true); }
                    // The transcript starts at this compaction: what came before it is read apart.
                    if out.is_empty() && row["text"] == COMPACTED { row["earlier"] = json!(true); }
                    row
                }
                Item::Tool(mut tool) => {
                    let completed = tool.status != "running";
                    // A task ends with the session that ran it, so its report will never come; a shell can
                    // outlive the session and is the harness's to report on.
                    for job in tool.jobs.iter_mut().filter(|job| job.kind == "task" && job.status == "running") {
                        job.status = "stopped";
                        job.ended_at = Some(crate::chats::now_ms());
                    }
                    if !completed && let Some(script) = &mut tool.script { crate::codemode::settle(script); }
                    let mut row = json!({
                        "kind":"tool","id":format!("t:{}",tool.id),"name":tool.name,"args":tool.args,"status":tool.status,
                        "output":tool.output,"truncated":tool.truncated,"category":tool.category,"summary":tool.summary,"paths":tool.paths,
                    });
                    stamp(&mut row, tool.at);
                    if let Some(at) = tool.ended_at { row["endedAt"] = json!(at); }
                    if let Some(diff) = tool.diff.take() { row["diff"] = diff.to_json(); }
                    if let Some((added, removed)) = tool.diff_stat { row["diffStat"] = json!({"added":added,"removed":removed}); }
                    if let Some(plan) = tool.plan { row["plan"] = json!(plan); }
                    if let Some(info) = tool.subagents { row["subagents"] = info; }
                    if !tool.jobs.is_empty() { row["jobs"] = json!(tool.jobs.iter().map(crate::jobs::BackgroundJob::to_json).collect::<Vec<_>>()); }
                    crate::subagents::settle_row_runs(&mut row, !completed);
                    if !tool.images.is_empty() { row["images"] = json!(tool.images); }
                    if let Some(render) = tool.render { row["htmlRender"] = render; }
                    if is_script(&tool.name) { row["toolKind"] = json!("script"); }
                    if let Some(script) = tool.script.filter(|script| script["calls"].as_array().is_some_and(|calls| !calls.is_empty())) { row["script"] = script; }
                    if let Some(code) = tool.exit_code { row["exitCode"] = json!(code); }
                    if !completed {
                        row["status"] = json!("done");
                        row["unfinished"] = json!(true);
                        if tool.output.is_empty() { row["output"] = json!(NO_RESULT); }
                    }
                    row
                }
            });
        }
        out
    }
}

fn stamp(row: &mut Value, at: Option<i64>) { if let Some(at) = at { row["at"] = json!(at); } }

/// Streaming a session and projecting one whole string take the same branch and fold.
/// A live `get_messages` answer shares the on-disk history fold. Each message gets a distinct
/// append-only parent, retaining this live native list's order rather than inventing a file fork.
/// `pages` are the session's own page entries (`script_pages`), which no message carries.
pub(crate) fn messages_items(messages: &[Value], pages: &[Value]) -> Vec<Value> {
    let mut entries = Entries::default();
    for (at,message) in messages.iter().enumerate() {
        let mut entry = json!({"type":"message","id":format!("live-{at}"),"parentId":if at == 0 { Value::Null } else { json!(format!("live-{}",at-1)) },"message":message});
        if message.get("timestamp").is_none() { entry["message"]["timestamp"] = message.get("timestamp").cloned().unwrap_or(Value::Null); }
        entries.line(&entry.to_string());
    }
    for (at,page) in pages.iter().enumerate() {
        let at = at + messages.len();
        let entry = json!({"type":"custom","customType":page["customType"],"data":page["data"],"id":format!("live-{at}"),"parentId":if at == 0 { Value::Null } else { json!(format!("live-{}",at-1)) }});
        entries.line(&entry.to_string());
    }
    finish_pi(entries)
}

/// Whether a live message list holds a script, the only call whose pages are kept beside the messages.
pub(crate) fn has_script(messages: &[Value]) -> bool {
    messages.iter().filter_map(|message| message.get("content").and_then(Value::as_array)).flatten()
        .any(|block| block.get("type").and_then(Value::as_str) == Some("toolCall") && block.get("name").and_then(Value::as_str) == Some("codemode"))
}

/// The page entries on the branch a live `get_entries` answer is on, oldest first.
pub(crate) fn script_pages(answer: &Value) -> Vec<Value> {
    let entries = answer.get("entries").and_then(Value::as_array).map_or(&[] as &[Value], Vec::as_slice);
    let by_id: HashMap<&str, &Value> = entries.iter().filter_map(|entry| Some((entry.get("id")?.as_str()?, entry))).collect();
    let mut current = answer.get("leafId").and_then(Value::as_str).and_then(|id| by_id.get(id).copied()).or_else(|| entries.last());
    let (mut pages, mut seen) = (Vec::new(), HashSet::new());
    while let Some(entry) = current {
        if entry.get("id").and_then(Value::as_str).is_some_and(|id| !seen.insert(id)) { break; }
        if entry.get("customType").and_then(Value::as_str) == Some(crate::render_token::SCRIPT_PAGE_ENTRY) { pages.push(entry.clone()); }
        current = entry.get("parentId").and_then(Value::as_str).and_then(|id| by_id.get(id).copied());
    }
    pages.reverse();
    pages
}

pub(crate) fn pi_items(text: &str) -> Vec<Value> {
    let mut entries = Entries::default();
    for line in text.lines() { if !line.trim().is_empty() { entries.line(line.trim()); } }
    finish_pi(entries)
}

/// The file active branch, without projecting the attempts a fork left behind. The first pass
/// reads only each entry id, parent and kind (a shallow borrowed parse, with a full parse as
/// the fallback for a line the shallow shape refuses); the second pass projects just the
/// branch lines. A long-lived session file is mostly dead branches and tool output, and
/// projecting all of it cost seconds where the branch is a hundred lines.
pub(crate) fn pi_items_file(file: &std::path::Path) -> std::io::Result<Vec<Value>> { items_file(file, false, Part::Shown) }

/// What a file holds from before the compaction its transcript starts at (the one stamped `at`, else the last), with
/// any compaction among it in its place.
pub(crate) fn earlier_items_file(file: &std::path::Path, at: Option<i64>, omp: bool) -> std::io::Result<Vec<Value>> { items_file(file, omp, Part::Earlier(at)) }

/// Which side of a compaction to read: the transcript, which starts at the last one, or what stood before one.
#[derive(Clone, Copy)]
enum Part { Shown, Earlier(Option<i64>) }

fn compaction_notice(at: Option<i64>) -> Item {
    Item::Notice { id: String::new(), title: None, text: COMPACTED.to_string(), detail: None, format: None, at, wakes: false }
}
pub(crate) const COMPACTED: &str = "Earlier conversation was compacted";

/// omp's own session file. A request that failed or was stopped is not part of the conversation omp
/// reopens, so its row is left out (`readTranscript` in the reference's omp adapter).
pub(crate) fn omp_items_file(file: &std::path::Path) -> std::io::Result<Vec<Value>> { items_file(file, true, Part::Shown) }

fn items_file(file: &std::path::Path, omp: bool, part: Part) -> std::io::Result<Vec<Value>> {
    #[derive(serde::Deserialize)]
    struct Head<'a> {
        #[serde(rename = "type", borrow)]
        kind: Option<&'a serde_json::value::RawValue>,
        #[serde(borrow)]
        id: Option<&'a serde_json::value::RawValue>,
        #[serde(rename = "parentId", borrow)]
        parent: Option<&'a serde_json::value::RawValue>,
        #[serde(rename = "firstKeptEntryId", borrow)]
        kept: Option<&'a serde_json::value::RawValue>,
    }
    fn raw_string(raw: Option<&serde_json::value::RawValue>) -> Option<String> {
        raw.and_then(|raw| serde_json::from_str::<String>(raw.get()).ok())
    }
    struct Indexed { offset: u64, parent: Option<usize>, is_compaction: bool, compaction_kept: Option<String> }
    let mut indexed: Vec<Indexed> = Vec::new();
    let mut latest: HashMap<String, usize> = HashMap::new();
    let mut saw_header = false;
    crate::jsonl::stream_lines_offset(file, |offset, line| {
        // The fields the full-Value reader in Entries::line reads, in its order.
        let fields = match serde_json::from_str::<Head<'_>>(line) {
            Ok(head) => (raw_string(head.kind).unwrap_or_default(), raw_string(head.id), raw_string(head.parent), raw_string(head.kept)),
            Err(_) => {
                let Ok(value) = serde_json::from_str::<Value>(line) else { return };
                let Some(entry) = value.as_object() else { return };
                (entry.get("type").and_then(Value::as_str).unwrap_or("").to_string(),
                 entry.get("id").and_then(Value::as_str).map(str::to_string),
                 entry.get("parentId").and_then(Value::as_str).map(str::to_string),
                 entry.get("firstKeptEntryId").and_then(Value::as_str).map(str::to_string))
            }
        };
        let (kind, id, parent_id, kept) = fields;
        if !saw_header && matches!(kind.as_str(), "title" | "session") {
            saw_header |= kind == "session";
            return;
        }
        let index = indexed.len();
        let parent = parent_id.as_deref().and_then(|id| latest.get(id).copied());
        if let Some(id) = id { latest.insert(id, index); }
        indexed.push(Indexed { offset, parent, is_compaction: kind == "compaction", compaction_kept: (kind == "compaction").then(|| kept).flatten() });
    })?;
    let mut branch = Vec::new();
    let mut seen = HashSet::new();
    let mut current = indexed.len().checked_sub(1);
    while let Some(index) = current {
        if !seen.insert(index) { break; }
        branch.push(index);
        current = indexed.get(index).and_then(|record| record.parent);
    }
    branch.reverse();
    let last = branch.iter().rposition(|index| indexed[*index].is_compaction);
    let stamp_of = |at: usize| -> std::io::Result<Option<i64>> {
        Ok(crate::jsonl::read_lines_at(file, &[indexed[branch[at]].offset])?.into_iter().next().flatten()
            .and_then(|line| serde_json::from_str::<Value>(line.trim()).ok())
            .and_then(|value| value.get("timestamp").and_then(timestamp).filter(|at| *at != 0)))
    };
    // Where what a compaction kept word for word begins, or the compaction itself when it kept nothing.
    let kept_from = |at: usize| indexed[branch[at]].compaction_kept.as_ref().and_then(|id| latest.get(id))
        .and_then(|index| branch.iter().position(|at| at == index)).filter(|kept| *kept < at).unwrap_or(at);
    let mut history = History::default();
    let range: Vec<usize> = match (part, last) {
        (Part::Shown, None) => branch,
        (Part::Shown, Some(at)) => {
            // The notice stands first, minted before every branch item: read its time now.
            history.push(compaction_notice(stamp_of(at)?));
            [&branch[kept_from(at)..at], &branch[at + 1..]].concat()
        }
        (Part::Earlier(_), None) => Vec::new(),
        (Part::Earlier(wanted), Some(last)) => {
            let mut cut = last;
            for at in (0..=last).rev().filter(|at| wanted.is_some() && indexed[branch[*at]].is_compaction) {
                if stamp_of(at)? == wanted { cut = at; break; }
            }
            branch[..kept_from(cut)].to_vec()
        }
    };
    let offsets: Vec<u64> = range.iter().map(|index| indexed[*index].offset).collect();
    let lines = crate::jsonl::read_lines_at(file, &offsets)?;
    let blobs = blob_folder(file);
    for line in lines.iter().flatten() {
        let Ok(mut value) = serde_json::from_str::<Value>(line.trim()) else { continue };
        if omp && value.get("message").is_some_and(|message| message.get("role").and_then(Value::as_str) == Some("assistant")
            && matches!(message.get("stopReason").and_then(Value::as_str), Some("error" | "aborted"))) { continue; }
        // omp keeps a picture's bytes in a file of their own: the message names it by hash.
        let pictures = if line.contains(BLOB_MARK) { blobs.as_deref().map(|dir| take_blobs(&mut value, dir)).unwrap_or_default() } else { Vec::new() };
        let Some(entry) = value.as_object() else { continue };
        let kind = entry.get("type").and_then(Value::as_str).unwrap_or("");
        match project_line(entry, kind) {
            Projection::Items(mut items) => {
                if let Some(Item::User { images, .. }) = items.first_mut() { images.extend(pictures); images.truncate(8); }
                history.append(items);
            }
            Projection::Result(mut result) => {
                result.images.extend(pictures);
                result.images.truncate(8);
                history.result(result);
            }
            Projection::Compaction { at, .. } => history.push(compaction_notice(at)),
            Projection::BranchSummary => history.push(Item::Notice { id: String::new(), title: None, text: "Returned from another branch (summarized)".to_string(), detail: None, format: None, at: None, wakes: false }),
            Projection::Custom { kind, text, details, display, at, wakes } => history.custom(kind.as_deref(), &text, details.as_ref(), display, at, wakes),
            Projection::ScriptPage(script, page) => history.script_page(&script, page),
            Projection::Empty => {}
        }
    }
    Ok(history.finish())
}

const BLOB_MARK: &str = "blob:sha256:";
/// The largest picture file read into a transcript.
const MAX_BLOB_BYTES: u64 = 20 * 1024 * 1024;

/// omp's picture store for a session file: `blobs` beside the `sessions` folder it is under.
fn blob_folder(file: &std::path::Path) -> Option<std::path::PathBuf> {
    let sessions = file.ancestors().find(|dir| dir.file_name().is_some_and(|name| name == "sessions"))?;
    Some(sessions.parent()?.join("blobs"))
}

/// The pictures a message names by hash, read from omp's store. The name is a hash and nothing else,
/// so a session file cannot point this at another file.
fn take_blobs(entry: &mut Value, dir: &std::path::Path) -> Vec<Value> {
    use std::io::Read;
    let Some(blocks) = entry.get_mut("message").and_then(|message| message.get_mut("content")).and_then(Value::as_array_mut) else { return Vec::new() };
    blocks.iter_mut().filter(|block| block.get("type").and_then(Value::as_str) == Some("image")).filter_map(|block| {
        let mime = block.get("mimeType").and_then(Value::as_str)?.to_string();
        let hash = block.get("data").and_then(Value::as_str)?.strip_prefix(BLOB_MARK)?.to_string();
        if hash.len() != 64 || !hash.bytes().all(|byte| byte.is_ascii_hexdigit()) { return None; }
        let mut bytes = Vec::new();
        std::fs::File::open(dir.join(hash)).ok()?.take(MAX_BLOB_BYTES + 1).read_to_end(&mut bytes).ok()?;
        if bytes.len() as u64 > MAX_BLOB_BYTES { return None; }
        awui_core::image_store::remember_bytes(&mime, bytes)
    }).take(8).collect()
}

fn finish_pi(mut entries: Entries) -> Vec<Value> {
    let mut branch = Vec::new();
    let mut seen = HashSet::new();
    let mut current = entries.records.len().checked_sub(1);
    while let Some(index) = current {
        if !seen.insert(index) { break; }
        branch.push(index);
        current = entries.parents.get(index).copied().flatten();
    }
    branch.reverse();
    let compaction = branch.iter().rposition(|index| matches!(entries.records[*index], Projection::Compaction { .. }));
    let mut range = branch.as_slice();
    let mut compacted = Vec::new();
    let mut history = History::default();
    if let Some(at) = compaction {
        let Projection::Compaction { at: timestamp, kept } = &entries.records[branch[at]] else { unreachable!() };
        history.push(compaction_notice(*timestamp));
        let kept = kept.as_ref().and_then(|id| entries.latest.get(id)).and_then(|index| branch.iter().position(|at| at == index));
        if let Some(kept) = kept.filter(|kept| *kept < at) { compacted.extend_from_slice(&branch[kept..at]); }
        compacted.extend_from_slice(&branch[at + 1..]);
        range = &compacted;
    }
    for index in range {
        match std::mem::replace(&mut entries.records[*index], Projection::Empty) {
            Projection::Items(items) => history.append(items),
            Projection::Result(result) => history.result(result),
            Projection::Compaction { at, .. } => history.push(compaction_notice(at)),
            Projection::BranchSummary => history.push(Item::Notice { id: String::new(), title: None, text: "Returned from another branch (summarized)".to_string(), detail: None, format: None, at: None, wakes: false }),
            Projection::Custom { kind, text, details, display, at, wakes } => history.custom(kind.as_deref(), &text, details.as_ref(), display, at, wakes),
            Projection::ScriptPage(script, page) => history.script_page(&script, page),
            Projection::Empty => {}
        }
    }
    history.finish()
}

fn text_of(content: Option<&Value>, images_placeholder: bool) -> String {
    match content {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Array(blocks)) => {
            let text = blocks.iter().filter(|block| block.get("type").and_then(Value::as_str) == Some("text")).filter_map(|block| block.get("text").and_then(Value::as_str)).collect::<Vec<_>>().join("\n");
            let count = image_count(content);
            if images_placeholder && text.is_empty() && count > 0 { format!("[{count} image{}]", if count == 1 { "" } else { "s" }) } else { text }
        }
        _ => String::new(),
    }
}

fn js_string(value: Option<&Value>) -> String {
    match value { Some(Value::String(text)) => text.clone(), Some(Value::Null) | None => "undefined".to_string(), Some(other) => other.to_string() }
}

fn assistant_parts(message: &Value) -> (String, String) {
    let blocks = message.get("content").and_then(Value::as_array).into_iter().flatten();
    let mut text = Vec::new();
    let mut thinking = Vec::new();
    for block in blocks {
        match block.get("type").and_then(Value::as_str) {
            Some("text") => { if let Some(part) = block.get("text").and_then(Value::as_str) { text.push(part); } }
            Some("thinking") if block.get("redacted").and_then(Value::as_bool) != Some(true) => { if let Some(part) = block.get("thinking").and_then(Value::as_str) { thinking.push(part); } }
            _ => {}
        }
    }
    (text.join("\n"), thinking.join("\n"))
}

fn timestamp(value: &Value) -> Option<i64> { crate::pi_sessions::timestamp(value) }
fn image_count(content: Option<&Value>) -> usize { content.and_then(Value::as_array).map_or(0, |blocks| blocks.iter().filter(|block| block.get("type").and_then(Value::as_str) == Some("image")).count()) }
fn image_refs(content: Option<&Value>, max: usize) -> Vec<Value> { awui_core::image_store::image_refs(content).into_iter().take(max).collect() }
fn is_script(name: &str) -> bool { matches!(name, "codemode" | "eval") }

/// Files only the result names: the ones a script's calls edited, and the one omp's patch snapshot is of.
pub(crate) fn changed_paths(details: &Value) -> Vec<String> {
    let calls = crate::tool_diff::call_paths(details);
    if !calls.is_empty() { return calls; }
    details.get("snapshotId").and_then(Value::as_str).filter(|id| id.len() < 1024 && id.split('|').count() > 2)
        .and_then(|id| id.split('|').nth(1)).filter(|path| !path.is_empty()).map(str::to_string).into_iter().collect()
}

fn handoff_record(text: &str, at: Option<i64>) -> Option<Item> {
    let rest = text.strip_prefix(HANDOFF_MARK)?;
    let (head, output) = rest.split_once('\n').unwrap_or((rest, ""));
    let (name, summary) = head.split_once(": ").unwrap_or((head, head));
    if name.is_empty() { return None; }
    Some(Item::Tool(Tool {
        id: format!("handoff:{name}"), name: name.to_string(), args: "{}".to_string(), raw_args: json!({}), status: "done", output: output.to_string(), truncated: false,
        category: crate::tool_kind::tool_category(name).as_str(), summary: summary.to_string(), paths: Vec::new(), at, ended_at: None,
        diff: None, diff_stat: None, plan: None, subagents: None, jobs: Vec::new(), images: Vec::new(), render: None, script: None, exit_code: None,
    }))
}

/// Keep the head and the tail of oversized text, and say that it was cut (`boundText`): payloads stay bounded
/// on the wire, and a client can tell a short answer from a long one that was trimmed.
pub(crate) fn bound_text(text: impl Into<String>, max: usize) -> (String, bool) {
    let text = text.into();
    // A UTF-8 string is never shorter than its UTF-16 one, so most text is settled without counting.
    if text.len() <= max { return (text, false); }
    let length = text.encode_utf16().count();
    if length <= max { return (text, false); }
    let half = (max - 40) / 2;
    let head = cut_utf16(&text, half);
    let (mut units, mut at) = (0, text.len());
    for (start, ch) in text.char_indices().rev() {
        if units + ch.len_utf16() > half { break; }
        units += ch.len_utf16();
        at = start;
    }
    let tail = &text[at..];
    (format!("{head}\n…[{} chars omitted]…\n{tail}",length - head.encode_utf16().count() - units), true)
}

pub(crate) fn cut_utf16(text: &str, max: usize) -> String {
    let mut units = 0;
    let mut cut = text.len();
    for (at, ch) in text.char_indices() {
        if units + ch.len_utf16() > max { cut = at; break; }
        units += ch.len_utf16();
    }
    text[..cut].to_string()
}

const PATH_KEYS: [&str; 9] = ["path", "file_path", "filePath", "file", "filename", "target", "target_file", "target_directory", "notebook_path"];

/// A slot that is not a workspace file: an agent tool device (`xd://render_html`), an artifact, or a URL.
fn not_a_file(path: &str) -> bool {
    path.split_once("://").is_some_and(|(scheme, _)| scheme.starts_with(|ch: char| ch.is_ascii_alphabetic())
        && scheme.chars().all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '+' | '.' | '-')))
}

/// The file omp's patch block names in its `[path#hash]` header.
pub(crate) fn hashline_path(line: &str) -> Option<&str> {
    let (path, rest) = line.strip_prefix('[')?.split_once('#')?;
    let hash = rest.split(']').next()?;
    (!path.is_empty() && rest.len() > hash.len() && !hash.is_empty() && hash.chars().all(|ch| ch.is_ascii_alphanumeric() || ch == '_')).then_some(path)
}

/// File paths named in tool arguments, as given (absolute or relative): agent-events.ts's `toolPaths`.
pub fn tool_paths(args: &Value) -> Vec<String> {
    if !args.is_object() { return Vec::new(); }
    let short = |path: &str| path.encode_utf16().count() < 1024;
    let mut out: Vec<String> = Vec::new();
    for key in PATH_KEYS {
        let Some(path) = args.get(key).and_then(Value::as_str).filter(|path| !path.is_empty() && short(path)) else { continue };
        // `target` is a path for some tools and a mode for others (Hermes search_files: content | files).
        if key == "target" && !path.contains(['/', '.']) { continue; }
        out.push(path.to_string());
    }
    if let Some(path) = args.get("input").and_then(Value::as_str).and_then(|input| input.lines().find_map(hashline_path)) { out.push(path.to_string()); }
    for key in ["paths", "files", "edits"] {
        for entry in args.get(key).and_then(Value::as_array).into_iter().flatten().take(50) {
            let path = entry.as_str().or_else(|| ["path", "file_path", "file"].iter().find_map(|key| entry.get(key)).and_then(Value::as_str));
            if let Some(path) = path.filter(|path| short(path)) { out.push(path.to_string()); }
        }
    }
    let mut seen = HashSet::new();
    out.retain(|path| !not_a_file(path) && seen.insert(path.clone()));
    out
}

/// One-line description matching agent-events.ts: meaningful arguments first, never raw JSON alone.
pub fn tool_summary(args: &Value, name: &str) -> String {
    if let Value::String(text) = args { return one_line(text); }
    if name.to_ascii_lowercase().contains("todo")
        && let Some(action) = args.get("action").and_then(Value::as_str)
        && matches!(action, "create" | "update" | "list" | "get" | "delete" | "clear")
    {
        let id = args.get("id").and_then(Value::as_i64).map_or_else(|| "a todo".to_string(), |id| format!("#{id}"));
        return match action {
            "list" => "Listed the todos".to_string(),
            "clear" => "Cleared the todos".to_string(),
            "create" => {
                let count = args.get("tasks").and_then(Value::as_array).map_or(0, Vec::len);
                if count > 0 { format!("Added {}", plural(count, "todo")) }
                else { args.get("subject").and_then(Value::as_str).map_or_else(|| "Added a todo".to_string(), |subject| format!("Added a todo: {}", one_line(subject))) }
            }
            "update" => {
                let suffix = args.get("status").and_then(Value::as_str).map_or(String::new(), |status| format!(" to {}", status.replace('_', " ")));
                format!("Updated {id}{suffix}")
            }
            "delete" => format!("Deleted {id}"),
            _ => format!("Read {id}"),
        };
    }
    if let Some(todos) = args.get("todos").and_then(Value::as_array).filter(|todos| todos.iter().all(Value::is_object)) {
        let done = todos.iter().filter(|todo| todo.get("status").and_then(Value::as_str).unwrap_or("").contains("done") || todo.get("status").and_then(Value::as_str).unwrap_or("").contains("complete")).count();
        let current = todos.iter().find(|todo| todo.get("status").and_then(Value::as_str).unwrap_or("").contains("progress") || todo.get("status").and_then(Value::as_str).unwrap_or("").contains("active"));
        let label = current.and_then(|todo| todo.get("activeForm").or_else(|| todo.get("content")).or_else(|| todo.get("text"))).and_then(Value::as_str).unwrap_or("");
        return one_line(&format!("{done}/{} done{}", plural(todos.len(), "todo"), if label.is_empty() { String::new() } else { format!(" · {label}") }));
    }
    let ops = if let Some(ops) = args.get("ops").and_then(Value::as_array) { Some(ops.clone()) }
        else if args.get("op").and_then(Value::as_str).is_some() || args.get("list").and_then(Value::as_array).is_some() || args.get("items").and_then(Value::as_array).is_some() { Some(vec![args.clone()]) }
        else { None };
    if let Some(ops) = ops {
        let mut merged: Vec<String> = Vec::new();
        for op in ops {
            let kind = op.get("op").and_then(Value::as_str).map(str::to_string).unwrap_or_else(|| if op.get("list").and_then(Value::as_array).is_some() { "init".to_string() } else if op.get("items").and_then(Value::as_array).is_some() { if op.get("phase").and_then(Value::as_str).is_some() { "append".to_string() } else { "init".to_string() } } else { String::new() });
            let what = op.get("task").or_else(|| op.get("text")).and_then(Value::as_str).unwrap_or("");
            let count = op.get("list").and_then(Value::as_array).map(|phases| phases.iter().map(|phase| phase.get("items").and_then(Value::as_array).map_or(0, Vec::len)).sum()).unwrap_or_else(|| op.get("items").and_then(Value::as_array).map_or(0, Vec::len));
            let text = match kind.as_str() {
                "init" | "replace" => format!("Planned {}", plural(count, "task")),
                "done" | "complete" => format!("Done: {what}"),
                "start" | "progress" => format!("Started: {what}"),
                "add" | "append" => format!("Added {}", if what.is_empty() { plural(if op.get("items").is_some_and(Value::is_array) { count } else { 1 }, "task") } else { what.to_string() }),
                _ => if what.is_empty() { kind } else { format!("{kind}: {what}") },
            };
            if merged.last().is_some_and(|prior| prior.starts_with("Done: ") && text.starts_with("Done: ") || prior.starts_with("Started: ") && text.starts_with("Started: ")) {
                let lead = if text.starts_with("Done: ") { "Done: " } else { "Started: " };
                let tail = text[lead.len()..].to_string();
                if let Some(last) = merged.last_mut() { *last = format!("{last}, {tail}"); }
            } else { merged.push(text); }
        }
        return one_line(&merged.join(" · "));
    }
    let paths = tool_paths(args);
    // Module names precede one of the module's files: `skill_view(name, file_path)`.
    if matches!(name, "skill" | "load_skill" | "skill_view") {
        if let Some(skill) = args.get("name").and_then(Value::as_str).filter(|text| !text.trim().is_empty()) { return one_line(skill); }
    }
    for key in ["command", "cmd", "script", "code"] { if let Some(text) = args.get(key).and_then(Value::as_str) { return one_line(text); } }
    for key in ["pattern", "query", "glob", "regex", "q"] {
        let Some(text) = args.get(key).and_then(Value::as_str).filter(|text| !text.trim().is_empty()) else { continue };
        let place = paths.iter().find(|path| !matches!(path.as_str(), "." | "./"));
        return one_line(&place.map_or_else(|| text.to_string(), |place| format!("{text} in {place}")));
    }
    if !paths.is_empty() { return if paths.len() == 1 { paths[0].clone() } else { format!("{} +{}", paths[0], paths.len() - 1) }; }
    for key in ["url", "prompt", "description", "title"] { if let Some(text) = args.get(key).and_then(Value::as_str).filter(|text| !text.trim().is_empty()) { return one_line(text); } }
    summary_fields(args)
}
fn plural(count: usize, word: &str) -> String { format!("{count} {word}{}", if count == 1 { "" } else { "s" }) }
fn one_line(text: &str) -> String { cut_utf16(&text.split_whitespace().collect::<Vec<_>>().join(" "), 160) }

fn summary_from_raw(call: &Value) -> String {
    call.get("arguments").map(summary_fields).unwrap_or_default()
}

fn summary_fields(args: &Value) -> String {
    let fields = args.as_object().into_iter().flatten().filter(|(_, value)| !value.is_null() && value.as_str() != Some("")).filter_map(|(key, value)| {
        let text = match value {
            Value::String(text) => one_line(text),
            Value::Array(list) => format!("[{}]", list.iter().map(|entry| entry.as_str().map(str::to_string).unwrap_or_else(|| entry.to_string())).collect::<Vec<_>>().join(", ")),
            Value::Object(object) => format!("{{{}}}", object.iter().map(|(key, value)| format!("{key}: {}", value.as_str().map(str::to_string).unwrap_or_else(|| value.to_string()))).collect::<Vec<_>>().join(", ")),
            _ => value.to_string(),
        };
        (!text.is_empty()).then(|| format!("{key}: {text}"))
    }).collect::<Vec<_>>();
    cut_utf16(&fields.join(", "), 160)
}
/// Numbers as JavaScript writes them: a whole float (`10000.0`, as Codex's own files have it) is the
/// integer it stands for, so a call reads the same from either server.
pub(crate) fn js_numbers(value: &Value) -> std::borrow::Cow<'_, Value> {
    fn whole(value: &Value) -> Option<i64> { value.as_number().filter(|n| n.is_f64()).and_then(serde_json::Number::as_f64).filter(|n| n.fract() == 0.0 && n.abs() < 9e15).map(|n| n as i64) }
    fn has(value: &Value) -> bool { match value { Value::Array(list) => list.iter().any(has), Value::Object(map) => map.values().any(has), _ => whole(value).is_some() } }
    fn fix(value: &mut Value) { match value {
        Value::Array(list) => list.iter_mut().for_each(fix), Value::Object(map) => map.values_mut().for_each(fix),
        _ => if let Some(n) = whole(value) { *value = json!(n) },
    } }
    if !has(value) { return std::borrow::Cow::Borrowed(value); }
    let mut value = value.clone();
    fix(&mut value);
    std::borrow::Cow::Owned(value)
}
pub(crate) fn stringify_args(args: &Value, edit: bool, code: bool) -> String {
    let text = if edit && args.get("input").and_then(Value::as_str).is_some_and(|text| !text.trim().is_empty()) { args["input"].as_str().unwrap_or_default().to_string() }
        else if code && args.get("code").and_then(Value::as_str).is_some_and(|text| !text.trim().is_empty()) { args["code"].as_str().unwrap_or_default().to_string() }
        else { match args { Value::String(text) => text.clone(), _ => serde_json::to_string_pretty(&*js_numbers(args)).unwrap_or_default() } };
    bound_text(text, MAX_TOOL_ARGS_CHARS).0
}

pub(crate) fn output_diff_stat(output: &str) -> Option<(usize, usize)> {
    let start = output.find("(+")? + 2;
    let text = &output[start..];
    let end = text.find(|ch: char| !ch.is_ascii_digit())?;
    let added = text[..end].parse::<usize>().ok()?;
    let rest = text[end..].trim_start().strip_prefix(['-', '−'])?;
    let end = rest.find(|ch: char| !ch.is_ascii_digit())?;
    let removed = rest[..end].parse::<usize>().ok()?;
    rest[end..].starts_with(')').then_some((added, removed))
}

pub(crate) fn script_output(text: &str) -> String {
    let Some(rest) = text.strip_prefix("Script completed").or_else(|| text.strip_prefix("Script failed")) else { return text.to_string() };
    let Some(rest) = rest.trim_start_matches([' ', '\t', '\r']).strip_prefix('\n') else { return text.to_string() };
    let rest = rest.strip_prefix("Wall time ").and_then(|rest| rest.split_once('\n').map(|(_, rest)| rest)).unwrap_or(rest);
    rest.strip_prefix("Output:").unwrap_or(rest).trim_start_matches([' ', '\t']).trim_start_matches('\n').to_string()
}

fn render_reference(details: &Value) -> Option<Value> {
    let page = details.get("htmlRender")?;
    let id = page.get("id").and_then(Value::as_str)?;
    if id.len() != 32 || !id.chars().all(|ch| ch.is_ascii_digit() || ('a'..='f').contains(&ch)) { return None; }
    Some(json!({"id":id,"title":page.get("title").and_then(Value::as_str).unwrap_or(""),"height":page.get("height").and_then(Value::as_f64)?.round().clamp(80.0,2000.0) as i64}))
}
fn render_marker(output: &str) -> Option<Value> {
    let marker = output.strip_prefix("awui-html-render:").or_else(|| output.rsplit_once("\nawui-html-render:").map(|(_, tail)| tail))?;
    render_reference(&json!({"htmlRender":serde_json::from_str::<Value>(marker.lines().next()?).ok()?}))
}
pub(crate) fn render_from_output(name: &str, args: &Value, output: &str) -> Option<Value> {
    if !crate::render_token::is_html_render_call(name, args) { return None; }
    crate::render_token::split_render_marker(output).1
}

pub(crate) fn strip_render_marker(output: &str) -> String {
    crate::render_token::split_render_marker(output).0
}

pub(crate) fn extension_message(custom_type: Option<&str>, content: Option<&Value>) -> Option<(String, String, String, bool)> { extension_message_text(custom_type,&text_of(content,false)).map(|(title,text,detail,format)| (title,text,detail,format.as_deref() == Some("markdown"))) }
fn extension_message_text(custom_type: Option<&str>, raw: &str) -> Option<(String, String, String, Option<String>)> {
    let mut label = custom_type.unwrap_or("Extension").to_string();
    let mut inner = raw.trim();
    if let Some((head, tail)) = inner.strip_prefix('<').and_then(|text| text.split_once('>'))
        && let Some(tag) = head.split_whitespace().next()
        && tag.chars().next().is_some_and(|ch| ch.is_ascii_alphabetic()) && tag.chars().all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-'))
        && inner.ends_with(&format!("</{tag}>"))
    {
        label = tag.to_string();
        inner = tail[..tail.len() - tag.len() - 3].trim();
    }
    let mut title = label.replace(['-', '_'], " ");
    if let Some(first) = title.get_mut(0..1) { first.make_ascii_uppercase(); }
    let markdown = label == "memory" && inner != raw.trim();
    let first = inner.lines().find(|line| !line.trim().is_empty()).unwrap_or("");
    if first.is_empty() { return None }
    Some((title, cut_utf16(first.trim(), 160), if markdown { recall_markdown(inner) } else { inner.to_string() }, markdown.then(|| "markdown".to_string())))
}

fn recall_markdown(text: &str) -> String {
    let mut out = Vec::new();
    for line in text.lines() {
        if line.starts_with('[') && line.ends_with(']') {
            if out.last().is_some_and(|last: &String| !last.is_empty()) { out.push(String::new()); }
            out.push(format!("**{}**", line[1..line.len() - 1].replace('*', "\\*")));
            out.push(String::new());
        } else if let Some(rest) = line.strip_prefix("- ") {
            let mut words = rest.split_whitespace();
            if let Some(path) = words.next().filter(|path| path.contains('/') && path.chars().all(|ch| ch.is_ascii_alphanumeric() || "/._-".contains(ch))) {
                out.push(format!("- `{path}` {}", words.collect::<Vec<_>>().join(" ")));
            } else { out.push(line.to_string()); }
        } else { out.push(line.to_string()); }
    }
    let mut text = out.join("\n");
    while text.contains("\n\n\n") { text = text.replace("\n\n\n", "\n\n"); }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_row_mints_its_own_id_in_creation_order() {
        // The TS fold mints hu0, ha1, ha2... as rows are created; minting at serialization
        // from the final counter gave every assistant row the same id, so clients keyed
        // thought open-state by it and one toggle opened them all.
        let messages = vec![
            json!({"role":"user","content":"turn off emojify?","timestamp":1}),
            json!({"role":"assistant","content":[{"type":"thinking","thinking":"let me look"},{"type":"toolCall","id":"c1","name":"read","arguments":{"path":"x"}}],"timestamp":2}),
            json!({"role":"toolResult","toolCallId":"c1","content":[{"type":"text","text":"ok"}],"timestamp":3}),
            json!({"role":"assistant","content":[{"type":"thinking","thinking":"now answer"},{"type":"text","text":"Delete the line."}],"timestamp":4}),
        ];
        let items = messages_items(&messages,&[]);
        let ids: Vec<&str> = items.iter().map(|item| item["id"].as_str().expect("every row has an id")).collect();
        assert_eq!(ids, ["hu0", "ha1", "t:c1", "ha2"], "ids in creation order: {ids:?}");
    }

    #[test]
    fn hashline_insert_names_its_file_and_diffs_its_patch() {
        let items = messages_items(&[
            json!({"role":"assistant","content":[{"type":"toolCall","id":"ins1","name":"insert","arguments":{"anchor":"a1b2c3","direction":"after","text":"Added line"}}]}),
            json!({"role":"toolResult","toolCallId":"ins1","content":[{"type":"text","text":"Added (+1 -0)"}],"details":{"snapshotId":"v2|/tmp/proj/src/readme.md|7|10|11|30","patch":" 1 unchanged\n+2 Added line","batch":{"batched":true}}}),
        ],&[]);
        assert_eq!(items.len(),1);
        let tool = &items[0];
        assert_eq!(tool["category"],"edit");
        assert_eq!(tool["paths"],json!(["/tmp/proj/src/readme.md"]));
        assert_eq!(tool["diffStat"],json!({"added":1,"removed":0}));
        assert_eq!(tool["diff"]["lines"][1]["text"],"Added line");
    }

    #[test]
    fn a_page_a_script_published_comes_back_with_its_script() {
        let text = include_str!("../../../tests/fixtures/pi-1.10/script-page.jsonl");
        let entries: Vec<Value> = text.lines().map(|line| serde_json::from_str(line).unwrap()).collect();
        let messages: Vec<Value> = entries.iter().filter_map(|entry| entry.get("message").cloned()).collect();
        assert!(has_script(&messages) && !has_script(&messages[..1]));
        let live = messages_items(&messages,&script_pages(&json!({"entries":entries,"leafId":"f"})));
        for items in [pi_items(text), live] {
            let row = |id: &str| items.iter().find(|item| item["id"] == id).unwrap().clone();
            assert_eq!(row("t:s1")["htmlRender"],json!({"id":"0123456789abcdef0123456789abcdef","title":"Architecture","height":400}));
            assert!(row("t:c1").get("htmlRender").is_none(),"only a script's row takes a page from an entry");
        }
    }

    #[test]
    fn an_older_script_that_returned_its_render_answer_still_shows_the_page() {
        let read = |inner: &str, status: &str| messages_items(&[
            json!({"role":"assistant","content":[{"type":"toolCall","id":"s1","name":"codemode","arguments":{"code":"return await tools.render_html({html})"}}]}),
            json!({"role":"toolResult","toolCallId":"s1","content":[{"type":"text","text":"Script completed\nWall time 0.1 seconds\nOutput:\n"},{"type":"text","text":"Rendered\nawui-html-render: {\"id\":\"0123456789abcdef0123456789abcdef\",\"title\":\"Old\",\"height\":660}"}],"details":{"calls":[{"id":"s1/1","name":inner,"args":"{}","status":status}]}}),
        ],&[])[0].get("htmlRender").cloned();
        assert_eq!(read("render_html","ok").expect("the page")["title"],"Old");
        assert!(read("render_html","error").is_none() && read("bash","ok").is_none(),"only a render call that worked can have published one");
    }
}
