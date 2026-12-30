// Delegation calls as subagent runs, one shape for every harness.
//
// The browser draws runs from what a call's *arguments* promise (a `tasks` list, or one agent's
// brief) and then folds what its *details* report as it runs: `progress[]` while live and
// `results[]` once settled, which are authoritative. This is the port of
// `src/server/harness/subagents.ts`, the pure half: the argument reader, the details fold, and the
// settle rule that closes rows a harness never reported on.
//
// A run's transcript path stays on the server (`transcript_file`): the browser asks by tool call
// and run id and never names a file.

use serde_json::{json, Map, Value};

const MAX_ACTIVITY: usize = 4;
const MAX_FILES: usize = 2_000;
const MAX_OUTPUT_CHARS: usize = 12_000;

/// The most of one transcript file read: past it, its head and tail (the brief and how it ended).
const MAX_TRANSCRIPT_BYTES: u64 = 8 * 1024 * 1024;

/// A run's transcript as the chat items the viewer draws, folded the way a resumed session's is:
/// pi-subagents' `recordType` lines as plain messages, anything else as a Pi-family session file.
pub fn transcript_items(text: &str) -> Vec<Value> {
    match transcript_records(text) { Some(messages) => crate::history::messages_items(&messages, &[]), None => crate::history::pi_items(text) }
}

fn transcript_records(text: &str) -> Option<Vec<Value>> {
    let mut out = Vec::new();
    let mut records = false;
    for line in text.lines() {
        let Ok(entry) = serde_json::from_str::<Value>(line.trim()) else { continue };
        let Some(kind) = entry.get("recordType").and_then(Value::as_str) else { return records.then_some(out) };
        records = true;
        let Some(message) = entry.get("message").filter(|message| kind == "message" && message.is_object()) else { continue };
        let role = message.get("role").and_then(Value::as_str);
        if role == Some("system") { continue; }
        // The launcher's audit copy of the prompt; the real brief follows it.
        let content = message.get("content");
        let said = content.and_then(Value::as_str).or_else(|| content?.get(0)?.get("text")?.as_str()).unwrap_or("");
        if role == Some("user") && said.starts_with("[prompt redacted]") { continue; }
        let mut message = message.clone();
        if let Some(at) = entry.get("ts").filter(|at| at.is_number()) { message["timestamp"] = at.clone(); }
        out.push(message);
    }
    records.then_some(out)
}

/// A transcript file's text, bounded.
pub fn read_transcript(file: &std::path::Path) -> Option<String> {
    use std::io::{Read, Seek, SeekFrom};
    let mut handle = std::fs::File::open(file).ok()?;
    let size = handle.metadata().ok()?.len();
    let mut read = |from: u64, bytes: u64| -> Option<Vec<u8>> {
        let mut out = Vec::new();
        handle.seek(SeekFrom::Start(from)).ok()?;
        handle.by_ref().take(bytes).read_to_end(&mut out).ok()?;
        Some(out)
    };
    if size <= MAX_TRANSCRIPT_BYTES { return Some(String::from_utf8_lossy(&read(0, size)?).into_owned()); }
    let half = MAX_TRANSCRIPT_BYTES / 2;
    // Cut lines are dropped by the JSONL readers.
    Some(format!("{}\n{}", String::from_utf8_lossy(&read(0, half)?), String::from_utf8_lossy(&read(size - half, half)?)))
}

/// A run id or name safe to look for as part of a file name.
fn plain_name(text: &str, max: usize) -> bool {
    !text.is_empty() && text.len() <= max && text.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.'))
}

/// omp keeps each subagent's transcript beside its parent session: `<session>/<id>.jsonl`, and a
/// nested agent's as `<session>/<parent>/<parent>.<id>.jsonl`. A session omp copied (its
/// `parentSession`) keeps the calls but not their transcripts, so the copies are followed back.
pub fn omp_run_file(session: &std::path::Path, root: &std::path::Path, run: &Value) -> Option<std::path::PathBuf> {
    fn search(dir: &std::path::Path, exact: &str, nested: &str, depth: u32) -> Option<std::path::PathBuf> {
        let names: Vec<_> = std::fs::read_dir(dir).ok()?.flatten().filter_map(|entry| entry.file_name().into_string().ok()).collect();
        if let Some(hit) = names.iter().find(|name| *name == exact || name.ends_with(nested)) { return Some(dir.join(hit)); }
        if depth == 0 { return None; }
        names.iter().filter(|name| !name.contains('.')).find_map(|name| search(&dir.join(name), exact, nested, depth - 1))
    }
    let id = run.get("id").and_then(Value::as_str).filter(|id| plain_name(id, 128))?;
    let (exact, nested) = (format!("{id}.jsonl"), format!(".{id}.jsonl"));
    let mut file = session.to_path_buf();
    for _ in 0..4 {
        if let Some(found) = search(&file.with_extension(""), &exact, &nested, 3) { return Some(found); }
        let parent = parent_session(&file)?;
        let path = std::path::PathBuf::from(&parent);
        file = if path.is_absolute() { path } else { crate::pi_sessions::session_file(root, &parent)? };
    }
    None
}

fn parent_session(file: &std::path::Path) -> Option<String> {
    use std::io::Read;
    let mut head = Vec::new();
    std::fs::File::open(file).ok()?.take(16 * 1024).read_to_end(&mut head).ok()?;
    String::from_utf8_lossy(&head).lines().take(8).find_map(|line| {
        let entry = serde_json::from_str::<Value>(line).ok()?;
        text(entry.get("parentSession"))
    })
}

/// pi-subagents' background runs report no transcript path; their transcripts sit in the session
/// folder's subagent-artifacts as `<launch>_<agent>[_<index>]_transcript.jsonl`.
pub fn pi_run_file(session: &std::path::Path, run: &Value) -> Option<std::path::PathBuf> {
    let launch = run.get("ref").and_then(Value::as_str).filter(|name| plain_name(name, 128) && !name.contains('.'))?;
    let agent = run.get("agent").and_then(Value::as_str).filter(|name| plain_name(name, 64))?;
    let id = run.get("id").and_then(Value::as_str).unwrap_or("");
    let dir = session.parent()?.join("subagent-artifacts");
    let names: Vec<_> = std::fs::read_dir(&dir).ok()?.flatten().filter_map(|entry| entry.file_name().into_string().ok()).collect();
    [format!("{launch}_{agent}_{id}_transcript.jsonl"), format!("{launch}_{agent}_transcript.jsonl")].into_iter()
        .find(|name| names.contains(name)).map(|name| dir.join(name))
}

/// Where each run's transcript lives, keyed `"<tool call>/<run>"`. Process-wide because the runs
/// outlive any one request, and bounded so a long session cannot grow it without limit.
fn transcript_files() -> &'static std::sync::Mutex<Vec<(String, String)>> {
    static FILES: std::sync::OnceLock<std::sync::Mutex<Vec<(String, String)>>> = std::sync::OnceLock::new();
    FILES.get_or_init(|| std::sync::Mutex::new(Vec::new()))
}

/// Remember a run's transcript file and say whether it was one.
fn remember_file(tool_call_id: &str, run_id: &str, file: Option<&str>) -> bool {
    let Some(file) = file.filter(|f| f.ends_with(".jsonl")) else { return false };
    let key = format!("{tool_call_id}/{run_id}");
    if let Ok(mut files) = transcript_files().lock() {
        files.retain(|(k, _)| k != &key);
        files.push((key, file.to_string()));
        if files.len() > MAX_FILES {
            files.remove(0);
        }
    }
    true
}

/// The transcript file a run's harness reported, if any.
pub fn transcript_file(tool_call_id: &str, run_id: &str) -> Option<String> {
    let key = format!("{tool_call_id}/{run_id}");
    transcript_files()
        .lock()
        .ok()?
        .iter()
        .rev()
        .find(|(k, _)| k == &key)
        .map(|(_, file)| file.clone())
}

fn obj(value: &Value) -> Option<&Map<String, Value>> {
    value.as_object()
}

fn text(value: Option<&Value>) -> Option<String> {
    let s = value?.as_str()?;
    let trimmed = s.trim();
    (!trimmed.is_empty()).then(|| s.to_string())
}

/// A number the harness stated, ignoring NaN and infinities as the reference does.
fn number(value: Option<&Value>) -> Option<f64> {
    value?.as_f64().filter(|n| n.is_finite())
}

/// A figure as the harness wrote it: an integer stays an integer, so `1800` does not become
/// `1800.0` on the wire and a client comparing counts reads the same value as the reference's.
pub(crate) fn number_value(value: Option<&Value>) -> Option<Value> {
    let n = number(value)?;
    Some(if n.fract() == 0.0 && n.abs() < 9e15 { json!(n as i64) } else { json!(n) })
}

fn integer(value: Option<&Value>) -> Option<i64> {
    number(value).map(|n| n as i64)
}

/// Whether a tool delegates to subagents. `delegate` is awui's and pi-subagents' spelling; Hermes
/// adds `delegate_task`.
pub fn is_agent_tool(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "task" | "subagent" | "agent" | "delegate" | "delegate_task" | "spawn_agent" | "spawn_agents" | "spawn_subagent"
    )
}

/// awui's own delegation names its child in `brief`/`title`; that child is `chat.delegated`, so
/// these arguments must never become a run here.
fn awui_delegation(args: &Map<String, Value>) -> bool {
    args.contains_key("brief") || args.contains_key("title")
}

/// The run's label: what the harness called the work, not the wrapper it was given.
fn brief(raw: &Map<String, Value>) -> String {
    let named = text(raw.get("agent")).or_else(|| text(raw.get("subagent_type")));
    let words = if named.is_some() {
        text(raw.get("task"))
            .or_else(|| text(raw.get("assignment")))
            .or_else(|| text(raw.get("prompt")))
            .or_else(|| text(raw.get("description")))
    } else {
        text(raw.get("task"))
            .or_else(|| text(raw.get("assignment")))
            .or_else(|| text(raw.get("description")))
            .or_else(|| text(raw.get("prompt")))
    };
    // Hermes names each task's work in `goal`; `context` is what it was given around it.
    text(raw.get("goal"))
        .or(words)
        .or_else(|| text(raw.get("context")))
        .unwrap_or_default()
}

/// A harness says a run outlives the call: OpenCode in `background`, Hermes in `mode`.
fn background_run(raw: &Map<String, Value>) -> bool {
    raw.get("async").and_then(Value::as_bool) == Some(true)
        || raw.get("background").and_then(Value::as_bool) == Some(true)
        || raw.get("mode").and_then(Value::as_str) == Some("background")
}

/// The status a harness's word means. A row with no word says how it exited instead.
fn status_of(raw: Option<&Value>, exit_code: Option<i64>) -> &'static str {
    let word = raw.and_then(Value::as_str).unwrap_or("").to_ascii_lowercase();
    let has = |needle: &str| word.contains(needle);
    if has("complete") || has("success") || has("done") || has("finish") {
        return "done";
    }
    if has("fail") || has("error") {
        return "failed";
    }
    if has("abort") || has("cancel") || has("stop") || has("kill") || has("interrupt") {
        return "stopped";
    }
    if has("run") || has("active") || has("start") || has("detached") {
        return "running";
    }
    if has("pend") || has("queue") || has("wait") {
        return "pending";
    }
    match exit_code {
        Some(0) => "done",
        Some(_) => "failed",
        None => "running",
    }
}

/// What an agent is doing, newest last: a tool and its arguments, squeezed to one line.
fn activity(raw: Option<&Value>) -> Option<Vec<String>> {
    let list = raw?.as_array()?;
    let mut lines: Vec<String> = Vec::new();
    for item in list {
        match item {
            Value::String(s) => lines.push(s.clone()),
            Value::Object(row) => {
                let tool = text(row.get("tool")).or_else(|| text(row.get("name"))).unwrap_or_else(|| "tool".to_string());
                let args = text(row.get("args")).or_else(|| text(row.get("summary"))).unwrap_or_default();
                let squeezed: String = args.split_whitespace().collect::<Vec<_>>().join(" ");
                let cut: String = squeezed.chars().take(140).collect();
                lines.push(if cut.is_empty() { tool } else { format!("{tool} {cut}") });
            }
            _ => {}
        }
    }
    if lines.is_empty() {
        return None;
    }
    let start = lines.len().saturating_sub(MAX_ACTIVITY);
    Some(lines[start..].to_vec())
}

/// The runs a call's arguments describe, before anything has started.
pub fn runs_from_args(args: &Value) -> Option<Value> {
    let args = obj(args)?;
    let names_task = args.get("tasks").and_then(Value::as_array).is_some_and(|l| !l.is_empty())
        || args.get("chain").and_then(Value::as_array).is_some_and(|l| !l.is_empty())
        || text(args.get("goal")).is_some();
    if !names_task && awui_delegation(args) {
        return None;
    }
    let one = |raw: &Map<String, Value>, i: usize| -> Value {
        json!({
            "id": text(raw.get("name")).or_else(|| text(raw.get("id"))).unwrap_or_else(|| i.to_string()),
            "agent": text(raw.get("agent")).or_else(|| text(raw.get("subagent_type"))).unwrap_or_else(|| "agent".to_string()),
            "task": brief(raw),
            "status": "pending",
        })
    };
    for (key, mode) in [("tasks", "parallel"), ("chain", "chain")] {
        if let Some(Value::Array(list)) = args.get(key) {
            let runs: Vec<Value> = list
                .iter()
                .filter_map(Value::as_object)
                .enumerate()
                .map(|(i, raw)| one(raw, i))
                .collect();
            if !runs.is_empty() {
                let mut info = json!({ "mode": mode, "runs": runs });
                if background_run(args) {
                    info["background"] = json!(true);
                }
                return Some(info);
            }
        }
    }
    let named = ["agent", "subagent_type", "task", "prompt", "description", "goal"]
        .iter()
        .any(|key| text(args.get(*key)).is_some());
    if named {
        let mut info = json!({ "mode": "single", "runs": [one(args, 0)] });
        if background_run(args) {
            info["background"] = json!(true);
        }
        return Some(info);
    }
    None
}

/// Fold one details row onto the run it describes, keeping what the arguments promised.
fn merge(prior: Option<&Value>, row: &Map<String, Value>, fallback_id: &str) -> Value {
    let progress = row.get("progress").and_then(Value::as_object);
    let usage = row.get("usage").and_then(Value::as_object);
    let pick = |key: &str| row.get(key).or_else(|| progress.and_then(|p| p.get(key)));
    let exit_code = integer(row.get("exitCode"));
    let prior_str = |key: &str| prior.and_then(|p| p.get(key)).cloned();
    // pi-subagents redacts the brief in its details; the arguments' copy stays.
    let task = text(row.get("assignment")).unwrap_or_else(|| {
        match text(row.get("task")) {
            Some(task) if !task.starts_with("[prompt redacted]") => task,
            _ => prior_str("task").and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default(),
        }
    });
    let output = text(row.get("finalOutput"))
        .or_else(|| text(row.get("output")))
        .or_else(|| text(row.get("result")))
        .or_else(|| last_answer(row.get("messages")))
        .or_else(|| yielded_answer(row));
    let mut run = json!({
        "id": fallback_id,
        "agent": text(row.get("agent"))
            .or_else(|| prior_str("agent").and_then(|v| v.as_str().map(str::to_string)))
            .unwrap_or_else(|| "agent".to_string()),
        "task": task,
        // A live row says how it is doing; a finished one only how it exited.
        "status": status_of(pick("status"), exit_code),
    });
    if row.get("stopped").and_then(Value::as_bool) == Some(true) || row.get("interrupted").and_then(Value::as_bool) == Some(true) {
        run["status"] = json!("stopped");
    }
    if let Some(model) = text(row.get("model")).or_else(|| text(pick("model"))).or_else(|| text(row.get("resolvedModel"))).or_else(|| text(prior.and_then(|p| p.get("model")))) {
        run["model"] = json!(model);
    }
    let tool_count = integer(pick("toolCount"))
        .or_else(|| row.get("toolCalls").and_then(Value::as_array).map(|l| l.len() as i64))
        .or_else(|| prior_str("toolCount").and_then(|v| v.as_i64()));
    if let Some(count) = tool_count {
        run["toolCount"] = json!(count);
    }
    let tokens = number_value(pick("tokens")).or_else(|| {
        let input = number(usage.and_then(|u| u.get("input")));
        input.map(|i| {
            let total = i + number(usage.and_then(|u| u.get("output"))).unwrap_or(0.0);
            if total.fract() == 0.0 { json!(total as i64) } else { json!(total) }
        })
    });
    if let Some(tokens) = tokens {
        run["tokens"] = tokens;
    }
    if let Some(cost) = number_value(pick("cost")).or_else(|| number_value(usage.and_then(|u| u.get("cost")))).or_else(|| number_value(prior.and_then(|p| p.get("cost")))) {
        run["cost"] = cost;
    }
    if let Some(duration) = integer(pick("durationMs")).or_else(|| integer(prior.and_then(|p| p.get("durationMs")))) {
        run["durationMs"] = json!(duration);
    }
    // A running agent's last tools are what the Active work card shows; a settled one shows none.
    let recent = activity(pick("recentTools")).or_else(|| {
        let running = run["status"] == json!("running");
        // A row with no tools of its own keeps the last line the previous update showed.
        running
            .then(|| {
                prior
                    .and_then(|p| p.get("activity"))
                    .and_then(Value::as_array)
                    .map(|list| list.iter().filter_map(|v| v.as_str().map(str::to_string)).collect::<Vec<_>>())
            })
            .flatten()
            .filter(|kept: &Vec<String>| !kept.is_empty())
    });
    if let Some(recent) = recent {
        if run["status"] == json!("running") {
            run["activity"] = json!(recent);
        }
    }
    if let Some(output) = output {
        run["output"] = json!(bound(&output));
    } else if let Some(previous) = prior.and_then(|p| p.get("output")) {
        run["output"] = previous.clone();
    }
    if let Some(error) = text(row.get("error")).or_else(|| text(pick("error"))).or_else(|| text(row.get("errorMessage"))) {
        run["error"] = json!(error);
    }
    if prior.and_then(|p| p.get("transcript")).and_then(Value::as_bool) == Some(true) {
        run["transcript"] = json!(true);
    }
    run
}

/// A long answer keeps its head, and says it goes on.
fn bound(text: &str) -> String {
    let head = crate::history::cut_utf16(text, MAX_OUTPUT_CHARS);
    if head.len() == text.len() { head } else { format!("{head}\n…") }
}

/// omp's eval cells: an `agent()` in the cell's code spawns an agent, so the call that runs it is
/// a code run, not a delegation tool. Each cell's `statusEvents[]` carries one row per agent, live
/// while the cell runs and settled at its end. The rows, and how many cells launched one.
fn eval_cells(details: &Map<String, Value>) -> Option<(Vec<Value>, usize)> {
    let mut rows = Vec::new();
    let mut cells = 0;
    for cell in details.get("cells").and_then(Value::as_array)? {
        let before = rows.len();
        // A cell's shell steps sit in the same list; only an agent row names an agent and its own id.
        rows.extend(cell.get("statusEvents").and_then(Value::as_array).into_iter().flatten().filter(|event| {
            text(event.get("id")).is_some() && text(event.get("agent")).is_some() && text(event.get("op")).is_none_or(|op| op == "agent")
        }).cloned());
        cells += usize::from(rows.len() > before);
    }
    (cells > 0).then_some((rows, cells))
}

/// Whether a call's details hold agents a non-delegation tool launched (omp's eval).
pub fn has_agent_cells(details: &Value) -> bool {
    obj(details).and_then(eval_cells).is_some()
}

/// The answer omp's eval agent reports through `yield`: its rows keep no output field.
fn yielded_answer(row: &Map<String, Value>) -> Option<String> {
    row.get("extractedToolData")?.get("yield")?.as_array()?.iter().rev().filter_map(|entry| entry.as_object()?.get("data")).find_map(|data| match data {
        Value::String(text) => Some(text.trim().to_string()).filter(|text| !text.is_empty()),
        other => serde_json::to_string_pretty(other).ok(),
    })
}

/// The final assistant text in Pi-family messages.
fn last_answer(messages: Option<&Value>) -> Option<String> {
    let messages = messages?.as_array()?;
    for message in messages.iter().rev() {
        let Some(message) = message.as_object() else { continue };
        if message.get("role").and_then(Value::as_str) != Some("assistant") {
            continue;
        }
        let Some(content) = message.get("content").and_then(Value::as_array) else { continue };
        let text = content
            .iter()
            .filter_map(|block| {
                let block = block.as_object()?;
                (block.get("type").and_then(Value::as_str) == Some("text")).then(|| block.get("text").and_then(Value::as_str).unwrap_or(""))
            })
            .collect::<Vec<_>>()
            .join("\n");
        if !text.trim().is_empty() {
            return Some(text);
        }
    }
    None
}

/// Fold a call's details (a live update or its result) into its runs. Results are authoritative;
/// progress fills in the runs that have no result yet.
pub fn runs_from_details(tool_call_id: &str, details: &Value, prior: Option<&Value>) -> Option<Value> {
    let Some(details) = obj(details) else { return prior.cloned() };
    // pi-subagents' background launch: no rows yet, only the run's id; its notice comes later.
    if let (Some(launch), Some(prior)) = (text(details.get("asyncId")), prior) {
        let mut info = prior.clone();
        info["background"] = json!(true);
        for run in info.get_mut("runs").and_then(Value::as_array_mut).into_iter().flatten() {
            run["ref"] = json!(launch);
            run["transcript"] = json!(true);
            if run["status"] == "pending" { run["status"] = json!("running"); }
        }
        return Some(info);
    }
    let empty: Vec<Value> = Vec::new();
    let list = |key: &str| details.get(key).and_then(Value::as_array).unwrap_or(&empty).clone();
    let results: Vec<Value> = list("results").into_iter().filter(|v| v.is_object()).collect();
    let mut progress: Vec<Value> = list("progress").into_iter().filter(|v| v.is_object()).collect();
    // Agents launched inside omp's eval cells report as the cell's own rows.
    let mut cells = 0;
    if results.is_empty() && progress.is_empty() && let Some((rows, count)) = eval_cells(details) {
        progress = rows;
        cells = count;
    }
    if results.is_empty() && progress.is_empty() {
        return prior.cloned();
    }
    let before: Vec<Value> = prior.and_then(|p| p.get("runs")).and_then(Value::as_array).cloned().unwrap_or_default();
    let key_of = |row: &Map<String, Value>, i: usize| -> String {
        text(row.get("id"))
            .or_else(|| integer(row.get("index")).map(|n| n.to_string()))
            .unwrap_or_else(|| i.to_string())
    };
    // A row is identified once: a result and a progress row for one run are one run.
    let mut seen: Vec<String> = Vec::new();
    let mut rows: Vec<(String, Map<String, Value>)> = Vec::new();
    for (i, row) in results.iter().enumerate() {
        let row = row.as_object().expect("filtered to objects");
        let key = key_of(row, i);
        seen.push(key.clone());
        rows.push((key, row.clone()));
    }
    for (i, row) in progress.iter().enumerate() {
        let row = row.as_object().expect("filtered to objects");
        let key = key_of(row, i);
        if !seen.contains(&key) {
            rows.push((key, row.clone()));
        }
    }
    let mut runs: Vec<Value> = Vec::new();
    let mut used: Vec<String> = Vec::new();
    for (i, (key, row)) in rows.iter().enumerate() {
        // A run the arguments named by position takes the id the harness gave it.
        let matched = before
            .iter()
            .find(|r| r.get("id").and_then(Value::as_str) == Some(key.as_str()))
            .or_else(|| {
                let index = integer(row.get("index")).unwrap_or(i as i64);
                usize::try_from(index).ok().and_then(|index| before.get(index)).filter(|r| r.get("id").and_then(Value::as_str) == Some(index.to_string().as_str()))
            });
        if let Some(id) = matched.and_then(|m| m.get("id")).and_then(Value::as_str) {
            used.push(id.to_string());
        }
        let mut run = merge(matched, row, key);
        // A run the harness names by id may have its transcript beside the parent session; the
        // row's own path is the one to read, and a run without one still offers its card.
        if remember_file(tool_call_id, key, text(row.get("transcriptPath")).or_else(|| text(row.get("sessionFile"))).as_deref()) {
            run["transcript"] = json!(true);
        } else if text(row.get("id")).is_some() {
            run["transcript"] = json!(true);
        }
        runs.push(run);
    }
    // Runs the arguments named that no row mentions yet stay as they were.
    for run in &before {
        let id = run.get("id").and_then(Value::as_str).unwrap_or_default();
        if !used.iter().any(|u| u == id) && !runs.iter().any(|r| r.get("id").and_then(Value::as_str) == Some(id)) {
            runs.push(run.clone());
        }
    }
    let mut info = json!({ "runs": runs });
    // Eval's cells run one after another; agents inside one cell were launched together.
    let cell_mode = (cells > 0).then(|| if cells > 1 { "chain" } else { "parallel" }.to_string());
    if let Some(mode) = text(details.get("mode")).or(cell_mode).or_else(|| prior.and_then(|p| p.get("mode")).and_then(Value::as_str).map(str::to_string)) {
        info["mode"] = json!(mode);
    }
    if details.get("async").is_some_and(Value::is_object) || details.get("background").and_then(Value::as_bool) == Some(true) || prior.and_then(|p| p.get("background")).and_then(Value::as_bool) == Some(true) {
        info["background"] = json!(true);
    }
    Some(info)
}

/// A call's runs once it ended without details worth folding: a single open run takes the answer,
/// and every open run becomes done or failed as the call did.
pub fn settle_runs(info: &Value, output: &str, is_error: bool) -> Value {
    let mut info = info.clone();
    if info.get("background").and_then(Value::as_bool) == Some(true) {
        return info;
    }
    let Some(runs) = info.get("runs").and_then(Value::as_array).cloned() else { return info };
    let open: Vec<&Value> = runs
        .iter()
        .filter(|r| matches!(r.get("status").and_then(Value::as_str), Some("pending") | Some("running")))
        .collect();
    if open.is_empty() {
        return info;
    }
    let settled: Vec<Value> = runs
        .iter()
        .map(|run| {
            let mut run = run.clone();
            if matches!(run.get("status").and_then(Value::as_str), Some("pending") | Some("running")) {
                run["status"] = json!(if is_error { "failed" } else { "done" });
                let has_output = run.get("output").is_some_and(|o| !o.is_null());
                if open.len() == 1 && !output.trim().is_empty() && !has_output {
                    run["output"] = json!(bound(output));
                }
            }
            run
        })
        .collect();
    info["runs"] = json!(settled);
    info
}

/// The open runs `gone` picks can never report again: stopped, with what they were doing dropped.
pub fn stop_runs(info: &mut Value, gone: impl Fn(&Value) -> bool) {
    for run in info.get_mut("runs").and_then(Value::as_array_mut).into_iter().flatten() {
        if !matches!(run["status"].as_str(), Some("pending" | "running")) || !gone(run) { continue; }
        run["status"] = json!("stopped");
        if let Some(run) = run.as_object_mut() { run.remove("activity"); }
    }
}

/// A settled row's runs: a call cut off (`cut_off`) takes its own agents with it, and omp's background agent ends with
/// the job of its name.
pub fn settle_row_runs(item: &mut Value, cut_off: bool) {
    let jobs = item["jobs"].as_array().cloned().unwrap_or_default();
    let Some(info) = item.get_mut("subagents") else { return };
    let cut_off = cut_off && info["background"] != true;
    stop_runs(info, |run| cut_off || jobs.iter().any(|job| job["kind"] == "task" && job["id"] == run["id"] && job["status"] != "running"));
}

/// The answer inside omp's `<task-result …>` text: its `<output>`, else its `<preview>`.
fn result_body(raw: &str) -> Option<String> {
    let inside = |tag: &str, end: &str| -> Option<String> {
        let rest = &raw[raw.find(tag)? + tag.len()..];
        // `<preview` may carry attributes; `<output>` is matched whole.
        let rest = if tag.ends_with('>') { rest } else { rest.split_once('>')?.1 };
        Some(rest.split(end).next().unwrap_or(rest).trim().to_string())
    };
    inside("<output>", "</output>").or_else(|| inside("<preview", "</preview>")).filter(|body| !body.is_empty())
}

fn report(id: &str, status: &str, output: Option<String>) -> Value {
    let mut out = json!({ "id": id, "status": status });
    if let Some(output) = output { out["output"] = json!(bound(&output)); }
    out
}

/// omp's job snapshots (`jobs[]` in a wait, a proc read or kill, a delivery) as reports on its task runs.
fn task_job_reports(jobs: Option<&Value>) -> Vec<Value> {
    jobs.and_then(Value::as_array).into_iter().flatten().filter_map(|job| {
        let id = text(job.get("id")).or_else(|| text(job.get("jobId")))?;
        if job.get("type").and_then(Value::as_str) != Some("task") { return None }
        let output = match job.get("schema").and_then(|schema| schema.get("data")) {
            Some(Value::String(said)) => Some(said.clone()).filter(|said| !said.is_empty()),
            Some(data) => serde_json::to_string_pretty(data).ok(),
            None => job.get("resultText").and_then(Value::as_str).and_then(result_body),
        };
        let mut out = report(&id, job.get("status").map_or("done", |status| status_of(Some(status), None)), output);
        if let Some(duration) = number_value(job.get("durationMs")) { out["durationMs"] = duration; }
        if let Some(model) = text(job.get("resolvedModel")) { out["model"] = json!(model); }
        Some(out)
    }).collect()
}

/// Reports on task runs in any tool result's details (omp's wait, read proc://, write proc://…/kill).
pub fn detail_reports(details: &Value) -> Vec<Value> {
    let mut out = task_job_reports(details.get("jobs"));
    out.extend(task_job_reports(details.get("proc").and_then(|proc| proc.get("jobs"))));
    out
}

/// A tag's quoted attribute. The space before the name keeps `id` from matching `grid`.
fn attr<'a>(attributes: &'a str, name: &str) -> Option<&'a str> {
    let tail = &attributes[attributes.find(&format!(" {name}=\""))? + name.len() + 3..];
    Some(&tail[..tail.find('"')?]).filter(|value| !value.is_empty())
}

/// omp's background delivery (an `async-result` message): which task runs finished, how, and what they said.
fn async_reports(content: &str, details: Option<&Value>) -> Vec<Value> {
    let mut out = task_job_reports(details.and_then(|details| details.get("jobs")));
    for part in content.split("<task-result").skip(1) {
        let Some((attributes, body)) = part.split_once('>') else { continue };
        let (Some(id), Some(status)) = (attr(attributes, "id"), attr(attributes, "status")) else { continue };
        let said = result_body(body.split("</task-result>").next().unwrap_or(body));
        let status = status_of(Some(&json!(status)), None);
        match out.iter_mut().find(|known| known["id"] == id) {
            Some(known) => {
                known["status"] = json!(status);
                if known.get("output").is_none() && let Some(said) = said { known["output"] = json!(bound(&said)); }
            }
            None => out.push(report(id, status, said)),
        }
    }
    out
}

/// The word after a lead, up to the character that ends it.
fn word_after<'a>(raw: &'a str, lead: &str, end: char) -> Option<&'a str> {
    raw.strip_prefix(lead)?.split_once(end).map(|(word, _)| word).filter(|word| !word.is_empty() && word.chars().all(|ch| ch.is_alphanumeric() || ch == '_'))
}

/// pi-subagents' background completion (a `subagent-notify` message): "Background task completed:
/// **scout** …", a preview of the answer, and the run's async directory, which ends in its run id;
/// several come as a numbered list.
fn notify_reports(content: &str) -> Vec<Value> {
    let single = word_after(content, "Detached foreground task ", ':').or_else(|| word_after(content, "Background task ", ':'));
    let grouped = word_after(content, "Background tasks ", ' ');
    let Some(state) = single.or(grouped) else { return Vec::new() };
    let mut blocks: Vec<String> = Vec::new();
    if single.is_some() { blocks.push(content.to_string()) } else {
        for line in content.lines() {
            let numbered = line.split_once(". ").is_some_and(|(n, _)| !n.is_empty() && n.bytes().all(|byte| byte.is_ascii_digit()));
            if numbered { blocks.push(line.to_string()) } else if let Some(open) = blocks.last_mut() { open.push('\n'); open.push_str(line); }
        }
    }
    const FACTS: [&str; 6] = ["Retention-managed async directory:", "Workflow run:", "Child runs:", "Reconciled detached child:", "Session:", "Parallel handoff:"];
    blocks.iter().filter_map(|block| {
        let directory = block.split_once("async directory: ")?.1.split_whitespace().next()?;
        let id = directory.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next().filter(|id| !id.is_empty())?;
        let agent = block.split("**").nth(1).or_else(|| block.split_once(". ").and_then(|(_, rest)| rest.split_whitespace().next())).unwrap_or("");
        let said = block.lines().skip(1).filter(|line| !FACTS.iter().any(|fact| line.starts_with(fact))).collect::<Vec<_>>().join("\n");
        // The preview opens with the agent's name ("scout:"), which the row already shows.
        let said = said.trim();
        let said = said.split_once('\n').filter(|(head, _)| head.trim_end().strip_suffix(':') == Some(agent)).map_or(said, |(_, rest)| rest);
        Some(report(id, status_of(Some(&json!(state)), None), (!said.is_empty() && said != "(no output)").then(|| said.to_string())))
    }).collect()
}

/// The task runs a message the harness injects reports on.
pub fn message_reports(custom_type: Option<&str>, content: &str, details: Option<&Value>) -> Vec<Value> {
    match custom_type {
        Some("async-result") => async_reports(content, details),
        Some("subagent-notify") => notify_reports(content),
        _ => Vec::new(),
    }
}

/// Apply background reports to a call's runs; `None` when none of them is this call's.
pub fn apply_reports(info: &Value, reports: &[Value]) -> Option<Value> {
    let mut next = info.clone();
    let mut touched = false;
    for run in next.get_mut("runs").and_then(Value::as_array_mut).into_iter().flatten() {
        let Some(report) = reports.iter().find(|report| report["id"] == run["id"] || run.get("ref").is_some_and(|launch| *launch == report["id"])) else { continue };
        touched = true;
        // Still running: keep what it was doing.
        if report["status"] != "running" && let Some(run) = run.as_object_mut() { run.shift_remove("activity"); }
        for key in ["status", "durationMs", "output", "model"] {
            if let Some(value) = report.get(key) { run[key] = value.clone(); }
        }
    }
    touched.then_some(next)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_run_without_a_reported_file_is_found_beside_its_session() {
        let root = std::env::temp_dir().join(format!("awui-run-files-{}", rand::random::<u64>()));
        let bucket = root.join("-p-");
        let old = bucket.join("2026_first.jsonl");
        let copy = bucket.join("2026_copy.jsonl");
        std::fs::create_dir_all(bucket.join("2026_first").join("Lead")).unwrap();
        std::fs::create_dir_all(bucket.join("subagent-artifacts")).unwrap();
        std::fs::write(&old, "{\"type\":\"session\",\"id\":\"first\"}\n").unwrap();
        std::fs::write(&copy, "{\"type\":\"session\",\"id\":\"copy\",\"parentSession\":\"first\"}\n").unwrap();
        std::fs::write(bucket.join("2026_first").join("Lead.jsonl"), "").unwrap();
        std::fs::write(bucket.join("2026_first").join("Lead").join("Lead.Scout.jsonl"), "").unwrap();
        std::fs::write(bucket.join("subagent-artifacts").join("r7_scout_transcript.jsonl"), "").unwrap();
        let run = |id: &str| json!({ "id": id, "agent": "scout", "ref": "r7" });
        assert!(omp_run_file(&old, &root, &run("Lead")).unwrap().ends_with("2026_first/Lead.jsonl"));
        assert!(omp_run_file(&copy, &root, &run("Scout")).unwrap().ends_with("Lead/Lead.Scout.jsonl"), "a copied session's runs stay with the original");
        assert!(omp_run_file(&old, &root, &run("../2026_copy")).is_none());
        assert!(pi_run_file(&old, &run("0")).unwrap().ends_with("r7_scout_transcript.jsonl"));
        std::fs::remove_dir_all(&root).unwrap();
    }


    #[test]
    fn agent_tools_are_the_delegation_names_and_nothing_else() {
        for name in ["task", "subagent", "agent", "delegate", "delegate_task", "spawn_agent", "spawn_agents", "spawn_subagent", "Task", "AGENT"] {
            assert!(is_agent_tool(name), "{name} delegates");
        }
        for name in ["bash", "read", "subagents", "delegate_task_extra", "agentx"] {
            assert!(!is_agent_tool(name), "{name} does not delegate");
        }
    }

    #[test]
    fn arguments_promise_one_run_per_task_with_its_brief() {
        let info = runs_from_args(&json!({
            "tasks": [
                { "agent": "scout", "task": "Find where the server starts listening.\n\nReport the file and line." },
                { "agent": "worker", "task": "Summarize the startup path in two sentences." }
            ]
        }))
        .expect("two runs");
        assert_eq!(info["mode"], json!("parallel"));
        let runs = info["runs"].as_array().unwrap();
        assert_eq!(runs.len(), 2);
        assert_eq!(runs[0]["agent"], json!("scout"));
        assert!(runs[0]["task"].as_str().unwrap().starts_with("Find where the server"));
        assert_eq!(runs[0]["status"], json!("pending"));
    }

    #[test]
    fn a_single_agent_is_one_run_and_a_chain_says_so() {
        let one = runs_from_args(&json!({ "subagent_type": "reviewer", "prompt": "Review the diff" })).unwrap();
        assert_eq!(one["mode"], json!("single"));
        assert_eq!(one["runs"][0]["agent"], json!("reviewer"));
        assert_eq!(one["runs"][0]["task"], json!("Review the diff"));
        let chain = runs_from_args(&json!({ "chain": [{ "agent": "a", "task": "one" }, { "agent": "b", "task": "two" }] })).unwrap();
        assert_eq!(chain["mode"], json!("chain"));
    }

    #[test]
    fn a_background_run_is_marked_and_a_hermes_mode_counts_too() {
        let background = runs_from_args(&json!({ "agent": "x", "task": "y", "background": true })).unwrap();
        assert_eq!(background["background"], json!(true));
        let hermes = runs_from_args(&json!({ "tasks": [{ "goal": "do the thing" }], "mode": "background" })).unwrap();
        assert_eq!(hermes["background"], json!(true));
        assert_eq!(hermes["runs"][0]["task"], json!("do the thing"));
    }

    #[test]
    fn awui_delegation_never_becomes_a_run() {
        // awui's own `delegate_task` names its child in `brief`; that child is `chat.delegated`.
        assert!(runs_from_args(&json!({ "brief": "Fix the parser" })).is_none());
        assert!(runs_from_args(&json!({ "title": "Fix", "brief": "Fix the parser" })).is_none());
        // A Hermes task list is still a run: it names its work in `goal`.
        assert!(runs_from_args(&json!({ "tasks": [{ "goal": "go" }] })).is_some());
        assert!(runs_from_args(&json!({ "unrelated": 1 })).is_none());
    }

    #[test]
    fn results_are_authoritative_and_progress_fills_the_rest() {
        let args = runs_from_args(&json!({ "tasks": [{ "agent": "scout", "task": "find" }, { "agent": "worker", "task": "write" }] })).unwrap();
        let live = runs_from_details(
            "call-1",
            &json!({
                "mode": "parallel",
                "progress": [
                    { "index": 0, "agent": "scout", "status": "running", "recentTools": [{ "tool": "bash", "args": "rg -n listen src" }], "toolCount": 1, "tokens": 1800, "durationMs": 1200 },
                    { "index": 1, "agent": "worker", "status": "pending" }
                ]
            }),
            Some(&args),
        )
        .unwrap();
        let runs = live["runs"].as_array().unwrap();
        assert_eq!(runs[0]["status"], json!("running"));
        assert_eq!(runs[0]["activity"], json!(["bash rg -n listen src"]));
        assert_eq!(runs[0]["toolCount"], json!(1));
        assert_eq!(runs[0]["tokens"], json!(1800));
        assert_eq!(runs[0]["task"], json!("find"), "the arguments' brief survives a row that does not carry it");
        assert_eq!(runs[1]["status"], json!("pending"));
        let done = runs_from_details(
            "call-1",
            &json!({
                "mode": "parallel",
                "results": [
                    { "index": 0, "agent": "scout", "exitCode": 0, "finalOutput": "`src/server.ts:13` calls `listen(port, host)`." },
                    { "index": 1, "agent": "worker", "exitCode": 1, "error": "no such file" }
                ]
            }),
            Some(&live),
        )
        .unwrap();
        let runs = done["runs"].as_array().unwrap();
        assert_eq!(runs[0]["status"], json!("done"));
        assert!(runs[0]["output"].as_str().unwrap().contains("listen(port, host)"));
        assert_eq!(runs[1]["status"], json!("failed"));
        assert_eq!(runs[1]["error"], json!("no such file"));
    }

    #[test]
    fn a_settled_call_closes_what_the_harness_left_open() {
        let info = json!({ "runs": [
            { "id": "0", "agent": "a", "task": "t", "status": "running" },
            { "id": "1", "agent": "b", "task": "u", "status": "done" }
        ]});
        let settled = settle_runs(&info, "the answer", false);
        assert_eq!(settled["runs"][0]["status"], json!("done"));
        // One open run takes the answer; a settled run is left alone.
        assert_eq!(settled["runs"][0]["output"], json!("the answer"));
        assert!(settled["runs"][1].get("output").is_none());
        let failed = settle_runs(&info, "", true);
        assert_eq!(failed["runs"][0]["status"], json!("failed"));
        assert!(failed["runs"][0].get("output").is_none());
        // A background run is the harness's to settle, not the call's.
        let background = json!({ "background": true, "runs": [{ "id": "0", "status": "running" }] });
        assert_eq!(settle_runs(&background, "x", false)["runs"][0]["status"], json!("running"));
    }

    #[test]
    fn a_redacted_brief_keeps_the_one_the_arguments_named() {
        let args = runs_from_args(&json!({ "tasks": [{ "agent": "scout", "task": "Find the listener" }] })).unwrap();
        let folded = runs_from_details("call-1", &json!({ "progress": [{ "index": 0, "task": "[prompt redacted]", "status": "running" }] }), Some(&args)).unwrap();
        assert_eq!(folded["runs"][0]["task"], json!("Find the listener"));
    }

    #[test]
    fn a_rows_transcript_path_is_remembered_against_its_run() {
        let info = runs_from_details(
            "call-9",
            &json!({ "results": [{ "index": 0, "agent": "scout", "exitCode": 0, "transcriptPath": "/tmp/x/9_0_transcript.jsonl", "finalOutput": "done" }] }),
            None,
        )
        .unwrap();
        assert_eq!(info["runs"][0]["transcript"], json!(true));
        assert_eq!(transcript_file("call-9", "0").as_deref(), Some("/tmp/x/9_0_transcript.jsonl"));
        // Only a `.jsonl` is a transcript; anything else is not remembered and not offered.
        let other = runs_from_details("call-8", &json!({ "results": [{ "index": 0, "sessionFile": "/tmp/x/notes.txt" }] }), None).unwrap();
        assert!(other["runs"][0].get("transcript").is_none());
        assert!(transcript_file("call-8", "0").is_none());
    }

    #[test]
    fn a_status_word_maps_to_the_four_states_a_card_draws() {
        assert_eq!(status_of(Some(&json!("completed")), None), "done");
        assert_eq!(status_of(Some(&json!("success")), None), "done");
        assert_eq!(status_of(Some(&json!("failed")), None), "failed");
        assert_eq!(status_of(Some(&json!("cancelled")), None), "stopped");
        assert_eq!(status_of(Some(&json!("running")), None), "running");
        assert_eq!(status_of(Some(&json!("queued")), None), "pending");
        // No word: the exit code is the verdict.
        assert_eq!(status_of(None, Some(0)), "done");
        assert_eq!(status_of(None, Some(2)), "failed");
        assert_eq!(status_of(None, None), "running");
    }

    #[test]
    fn an_eval_cells_agents_are_runs_with_the_answer_they_yielded() {
        let details = json!({ "cells": [{ "statusEvents": [
            { "op": "bash", "id": "x" },
            { "op": "agent", "id": "scout-1", "agent": "scout", "status": "completed", "resolvedModel": "m", "extractedToolData": { "yield": [{ "data": "Found it" }, { "data": " " }] } },
        ] }, { "statusEvents": [] }] });
        assert!(has_agent_cells(&details));
        assert!(!has_agent_cells(&json!({ "cells": [{ "statusEvents": [{ "op": "bash", "id": "x" }] }] })));
        let info = runs_from_details("eval-1", &details, None).unwrap();
        assert_eq!(info["mode"], "parallel");
        assert_eq!(info["runs"], json!([{ "id": "scout-1", "agent": "scout", "task": "", "status": "done", "model": "m", "output": "Found it", "transcript": true }]));
    }

    #[test]
    fn a_background_launch_waits_for_its_notice() {
        let args = runs_from_args(&json!({ "agent": "scout", "task": "look" })).unwrap();
        let launched = runs_from_details("c", &json!({ "asyncId": "run-7" }), Some(&args)).unwrap();
        assert_eq!((&launched["background"], &launched["runs"][0]["status"], &launched["runs"][0]["ref"]), (&json!(true), &json!("running"), &json!("run-7")));
        let notice = "Background task completed: **scout** (1m)\nscout:\nIt is in main.rs\nSession: abc\nRetention-managed async directory: /tmp/runs/run-7/";
        let reports = message_reports(Some("subagent-notify"), notice, None);
        let ended = apply_reports(&launched, &reports).unwrap();
        assert_eq!((&ended["runs"][0]["status"], &ended["runs"][0]["output"]), (&json!("done"), &json!("It is in main.rs")));
        let grouped = "Background tasks completed (2):\n1. **a** ok\nasync directory: /t/r1\n2. **b** ok\nasync directory: /t/r2";
        assert_eq!(message_reports(Some("subagent-notify"), grouped, None).len(), 2);
    }

    #[test]
    fn an_async_result_reports_the_owning_task_with_its_model() {
        let details = json!({ "jobs": [{ "id": "bg-one", "type": "task", "status": "running", "resolvedModel": "fake", "durationMs": 5 }, { "id": "sh", "type": "bash" }] });
        let content = "<task-result id=\"bg-one\" agent=\"x\" status=\"completed\"><preview lines=\"1\">Task answered</preview></task-result>";
        assert_eq!(message_reports(Some("async-result"), content, Some(&details)), vec![json!({ "id": "bg-one", "status": "done", "durationMs": 5, "model": "fake", "output": "Task answered" })]);
        assert_eq!(detail_reports(&json!({ "proc": details })).len(), 1);
    }
}
