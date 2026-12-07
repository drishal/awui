// Delegation calls as subagent runs, one shape for every harness.
//
// The browser draws runs from what a call's *arguments* promise (a `tasks` list, or one agent's
// brief) and then folds what its *details* report as it runs: `progress[]` while live and
// `results[]` once settled, which are authoritative. This is the port of
// `src/server/harness/subagents.ts`, the pure half: the argument reader, the details fold, and the
// settle rule that closes rows a harness never reported on.
//
// Not ported yet, and each visible as a missing capability rather than a wrong answer: omp's eval
// cells (`details.cells`), pi-subagents' late `async-result` notices, and the transcript-file
// registry (`transcriptFile`) — the browser asks for a run's transcript by tool call and run id, so
// without the registry the transcript button has nothing to point at.

use serde_json::{json, Map, Value};

const MAX_ACTIVITY: usize = 4;
const MAX_FILES: usize = 2_000;

/// A run's transcript, folded into the chat items the viewer draws: the reference's
/// `historyToItems` for message records. A transcript is the child's own conversation, so it is
/// folded the way a resumed session's is — a user prompt, assistant messages with their thinking,
/// tool calls paired with their results, and the tool a `t:<call id>` id.
pub fn transcript_items(text: &str) -> Vec<Value> {
    let mut items: Vec<Value> = Vec::new();
    let mut at: u64 = 0;
    for line in text.lines() {
        let Ok(record) = serde_json::from_str::<Value>(line.trim()) else { continue };
        // The record may wrap the message (a pi-subagents transcript's `recordType: "message"`).
        let message = record.get("message").filter(|m| m.is_object()).unwrap_or(&record);
        let Some(message) = message.as_object() else { continue };
        at = record.get("ts").and_then(Value::as_u64).unwrap_or(at);
        let role = message.get("role").and_then(Value::as_str).unwrap_or("");
        let blocks: Vec<&Map<String, Value>> = message
            .get("content")
            .and_then(Value::as_array)
            .map(|list| list.iter().filter_map(Value::as_object).collect())
            .unwrap_or_default();
        let joined = |kind: &str| -> String {
            blocks
                .iter()
                .filter(|b| b.get("type").and_then(Value::as_str) == Some(kind))
                .filter_map(|b| b.get("text").or_else(|| b.get("thinking")).and_then(Value::as_str))
                .collect::<Vec<_>>()
                .join("\n")
        };
        if role == "user" {
            let text = joined("text");
            if text.trim().is_empty() {
                continue;
            }
            items.push(json!({ "kind": "user", "id": format!("hu{}", items.len()), "text": text, "at": at }));
            continue;
        }
        if role != "assistant" {
            continue;
        }
        let text = joined("text");
        let thinking = joined("thinking");
        if !text.is_empty() || !thinking.is_empty() {
            items.push(json!({
                "kind": "assistant",
                "id": format!("ha{}", items.len()),
                "text": text,
                "thinking": thinking,
                "streaming": false,
                "at": at,
            }));
        }
        for call in blocks.iter().filter(|b| b.get("type").and_then(Value::as_str) == Some("toolCall")) {
            let call_id = text_of(call.get("id")).unwrap_or_else(|| items.len().to_string());
            let name = text_of(call.get("name")).unwrap_or_else(|| "tool".to_string());
            let args = call.get("arguments").cloned().unwrap_or(Value::Null);
            items.push(json!({
                "kind": "tool",
                "id": format!("t:{call_id}"),
                "name": name,
                "args": serde_json::to_string_pretty(&args).unwrap_or_default(),
                "status": "running",
                "output": "",
                "truncated": false,
                "category": crate::tool_kind::tool_category(&name).as_str(),
                "summary": crate::chats::tool_summary(&args),
                "paths": crate::chats::tool_paths(&args),
                "at": at,
            }));
        }
    }
    // A tool result closes the call it answers: the transcript lists calls and results separately.
    for line in text.lines() {
        let Ok(record) = serde_json::from_str::<Value>(line.trim()) else { continue };
        let message = record.get("message").filter(|m| m.is_object()).unwrap_or(&record);
        let Some(message) = message.as_object() else { continue };
        if message.get("role").and_then(Value::as_str) != Some("toolResult") {
            continue;
        }
        let Some(call_id) = text_of(message.get("toolCallId")) else { continue };
        let output = message
            .get("content")
            .and_then(Value::as_array)
            .map(|blocks| {
                blocks
                    .iter()
                    .filter_map(|b| b.get("text").and_then(Value::as_str))
                    .collect::<Vec<_>>()
                    .join("\n")
            })
            .unwrap_or_default();
        let is_error = message.get("isError").and_then(Value::as_bool) == Some(true);
        if let Some(item) = items
            .iter_mut()
            .find(|item| item.get("id").and_then(Value::as_str) == Some(format!("t:{call_id}").as_str()))
        {
            item["output"] = json!(bound(&output, 12_000));
            item["status"] = json!(if is_error { "error" } else { "done" });
            item["endedAt"] = json!(at);
        }
    }
    items
}

/// A string that is not blank, as the reference's `str()`.
fn text_of(value: Option<&Value>) -> Option<String> {
    text(value)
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
fn number_value(value: Option<&Value>) -> Option<Value> {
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
        .or_else(|| last_answer(row.get("messages")));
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
    if let Some(model) = text(row.get("model")).or_else(|| text(pick("model"))).or_else(|| text(row.get("resolvedModel"))) {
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
        run["output"] = json!(bound(&output, 12_000));
    } else if let Some(previous) = prior.and_then(|p| p.get("output")) {
        run["output"] = previous.clone();
    }
    if let Some(error) = text(row.get("error")).or_else(|| text(pick("error"))).or_else(|| text(row.get("errorMessage"))) {
        run["error"] = json!(error);
    }
    run
}

/// Cut a long answer head-and-tail, as every payload here is bounded.
fn bound(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let head: String = text.chars().take(max * 2 / 3).collect();
    let tail: String = text.chars().rev().take(max / 3).collect::<String>().chars().rev().collect();
    format!("{head}\n…\n{tail}")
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
    let empty: Vec<Value> = Vec::new();
    let list = |key: &str| details.get(key).and_then(Value::as_array).unwrap_or(&empty).clone();
    let results: Vec<Value> = list("results").into_iter().filter(|v| v.is_object()).collect();
    let progress: Vec<Value> = list("progress").into_iter().filter(|v| v.is_object()).collect();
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
                before.iter().find(|r| {
                    r.get("id").and_then(Value::as_str) == Some(index.to_string().as_str()) && index == i as i64
                })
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
    if let Some(mode) = text(details.get("mode")).or_else(|| prior.and_then(|p| p.get("mode")).and_then(Value::as_str).map(str::to_string)) {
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
                    run["output"] = json!(bound(output, 12_000));
                }
            }
            run
        })
        .collect();
    info["runs"] = json!(settled);
    info
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
