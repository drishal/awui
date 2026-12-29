//! Codex rollout history (`src/server/harness/codex-transcript.ts`), read-only.
//!
//! A rollout belongs to Codex, not awui. This module reconstructs its conversation and token
//! calls without creating, changing or deleting it. Normalized app-server items use the same
//! second-stage mapper, which also serves a resumed thread read over JSON-RPC.

use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

pub const MAX_ROLLOUT_BYTES: u64 = 8 * 1024 * 1024;

fn text(value: Option<&Value>) -> String {
    value.and_then(Value::as_str).unwrap_or("").to_string()
}

/// Whole objects only: a half-written last append is not a conversation row.
pub fn parse_rollout(source: &str) -> Vec<Value> {
    source.lines().filter_map(|line| serde_json::from_str::<Value>(line.trim()).ok().filter(Value::is_object)).collect()
}

/// A rollout's read-only listing metadata. Numeric times are seconds only at the native RPC;
/// this JSONL header uses RFC 3339.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RolloutMeta {
    pub id: String,
    pub cwd: Option<PathBuf>,
    pub at: Option<i64>,
    pub cli_version: Option<String>,
}

pub fn rollout_meta(lines: &[Value]) -> Option<RolloutMeta> {
    lines.iter().find_map(|line| {
        if line.get("type").and_then(Value::as_str) != Some("session_meta") { return None }
        let payload = line.get("payload")?.as_object()?;
        let id = [payload.get("id"), payload.get("session_id")].into_iter().find_map(|value| value.and_then(Value::as_str)).filter(|id| !id.is_empty())?.to_string();
        let stamp = payload.get("timestamp").or_else(|| line.get("timestamp")).and_then(crate::pi_sessions::timestamp);
        let cwd = payload.get("cwd").and_then(Value::as_str).filter(|cwd| Path::new(cwd).is_absolute()).map(PathBuf::from);
        Some(RolloutMeta { id, cwd, at: stamp, cli_version: payload.get("cli_version").and_then(Value::as_str).map(str::to_string) })
    })
}

fn message_text(content: Option<&Value>) -> String {
    match content {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Array(blocks)) => blocks.iter().filter_map(|block| block.get("text").and_then(Value::as_str)).filter(|text| !text.is_empty()).collect::<Vec<_>>().join("\n"),
        _ => String::new(),
    }
}

fn output_text(output: Option<&Value>) -> String {
    match output {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Array(parts)) => parts.iter().filter_map(|part| {
            if part.is_object() { part.get("text").and_then(Value::as_str) } else { part.as_str() }
        }).filter(|text| !text.is_empty()).collect::<Vec<_>>().join("\n"),
        Some(Value::Object(object)) => object.get("text").and_then(Value::as_str).unwrap_or("").to_string(),
        _ => String::new(),
    }
}

fn reasoning_text(payload: &Value) -> String {
    let mut parts = Vec::new();
    for key in ["summary", "content"] {
        for entry in payload.get(key).and_then(Value::as_array).into_iter().flatten() {
            let text = if entry.is_object() { entry.get("text").and_then(Value::as_str) } else { entry.as_str() };
            if let Some(text) = text.filter(|text| !text.is_empty()) { parts.push(text); }
        }
    }
    parts.join("\n\n")
}

/// Strip only Codex's own shell wrapper; command bodies stay otherwise untouched.
pub fn shell_command(command: &str) -> String {
    let trimmed = command.trim();
    let mut words = trimmed.splitn(3, char::is_whitespace);
    let shell = words.next().unwrap_or("");
    let flag = words.next().unwrap_or("");
    if !shell.split('/').next_back().unwrap_or(shell).starts_with("bash") || !matches!(flag, "-c" | "-lc") { return trimmed.to_string(); }
    let body = trimmed[shell.len()..].trim_start().strip_prefix(flag).unwrap_or("").trim();
    if body.len() >= 2 && ((body.starts_with('\'') && body.ends_with('\'')) || (body.starts_with('"') && body.ends_with('"'))) {
        body[1..body.len() - 1].to_string()
    } else { body.to_string() }
}

fn status_of(value: Option<&Value>) -> &'static str {
    match value.and_then(Value::as_str) {
        Some("inProgress") => "running",
        Some("completed") => "done",
        _ => "error",
    }
}

fn normalized_from_response_item(payload: &Value) -> Option<Value> {
    let kind = payload.get("type").and_then(Value::as_str)?;
    Some(match kind {
        "message" if payload.get("role").and_then(Value::as_str) == Some("assistant") => json!({
            "type": "agentMessage", "id": text(payload.get("id")),
            "text": message_text(payload.get("content")),
            "phase": payload.get("phase").and_then(Value::as_str).filter(|phase| !phase.is_empty()),
        }),
        "reasoning" => json!({
            "type": "reasoning", "id": text(payload.get("id")),
            "summary": payload.get("summary").filter(|value| value.is_array()).cloned().unwrap_or_else(|| json!([])),
            "content": payload.get("content").filter(|value| value.is_array()).cloned().unwrap_or_else(|| json!([])),
        }),
        "function_call" => {
            let name = text(payload.get("name"));
            let mut args = payload.get("arguments").cloned().unwrap_or(Value::Null);
            if let Some(raw) = args.as_str() {
                args = serde_json::from_str(raw).unwrap_or_else(|_| json!({ "input": raw }));
            }
            json!({ "type": "toolCall", "id": text(payload.get("call_id").or_else(|| payload.get("id"))),
                "name": if name.is_empty() { "tool" } else { &name }, "arguments": if args.is_null() { json!({}) } else { args }, "output": Value::Null })
        }
        "custom_tool_call" => {
            let name = text(payload.get("name"));
            json!({ "type": "toolCall", "id": text(payload.get("call_id").or_else(|| payload.get("id"))),
                "name": if name.is_empty() { "tool".to_string() } else { name },
                "arguments": { "input": text(payload.get("input")) }, "output": Value::Null })
        }
        "web_search_call" => {
            let status = text(payload.get("status"));
            json!({ "type": "webSearch", "id": text(payload.get("id")),
                "action": payload.get("action").filter(|value| value.is_object()).cloned().unwrap_or_else(|| json!({})),
                "status": if status.is_empty() { "completed".to_string() } else { status } })
        }
        _ => return None,
    })
}

/// Present the two on-disk representations as the app-server's item vocabulary.
pub fn rollout_items(lines: &[Value]) -> Vec<Value> {
    let mut items = Vec::new();
    let mut by_call: HashMap<String, usize> = HashMap::new();
    let mut model = String::new();
    let mut over = std::collections::HashSet::new();
    let saw_prompt = lines.iter().any(|line| line.get("type").and_then(Value::as_str) == Some("event_msg") && line.get("payload").and_then(|payload| payload.get("type")).and_then(Value::as_str) == Some("user_message"));
    for line in lines {
        let Some(payload) = line.get("payload").filter(|payload| payload.is_object()) else { continue };
        match line.get("type").and_then(Value::as_str) {
            // Each turn names its model first; its replies carry it, so a reopened chat still marks where the model changed.
            Some("turn_context") => { let named = text(payload.get("model")); if !named.is_empty() { model = named; } }
            Some("event_msg") => match payload.get("type").and_then(Value::as_str) {
                Some("user_message") => {
                    let images = payload.get("images").and_then(Value::as_array).map_or(0, Vec::len) + payload.get("local_images").and_then(Value::as_array).map_or(0, Vec::len);
                    let mut row = json!({ "type": "userMessage", "id": items.len().to_string(), "content": [{ "type": "text", "text": text(payload.get("message")) }] });
                    if images > 0 { row["imageCount"] = json!(images); }
                    items.push(row);
                }
                Some("context_compacted") => items.push(json!({ "type": "contextCompaction", "id": format!("c{}", items.len()) })),
                Some("turn_aborted") => {
                    let reason = text(payload.get("reason"));
                    items.push(json!({ "type": "notice", "level": "warning", "text": if reason.is_empty() { "Run stopped".to_string() } else { format!("Run stopped ({reason})") } }));
                }
                Some("task_complete") => { over.insert(text(payload.get("turn_id"))); }
                // A command its turn left running ends in a record of its own, after that turn's.
                Some("item_completed") if payload["item"]["type"] == "CommandExecution" && over.contains(&text(payload.get("turn_id"))) => {
                    let item = &payload["item"];
                    let command = text(item["command"].as_array().map_or(item.get("command"), |words| words.last()));
                    let job = crate::jobs::ended_job(&text(item.get("id")), &text(item.get("status")), &command, "", item["exit_code"].as_i64(), "");
                    items.push(json!({ "type": "notice", "level": "info", "title": "Background task", "text": crate::jobs::job_end_line(&job), "at": payload["completed_at_ms"] }));
                }
                Some("mcp_tool_call_end") => {
                    let invocation = payload.get("invocation").filter(|value| value.is_object()).cloned().unwrap_or_else(|| json!({}));
                    let id = text(payload.get("call_id"));
                    let result = payload.get("result").filter(|value| value.is_object()).cloned().unwrap_or_else(|| json!({}));
                    let ok = result.get("Ok").filter(|value| value.is_object());
                    let output = ok.map(|ok| output_text(ok.get("content"))).unwrap_or_else(|| result.get("Err").map(|error| error.to_string().chars().take(400).collect()).unwrap_or_else(|| "{}".to_string()));
                    let mut row = json!({ "type": "toolCall", "id": id, "name": format!("{}.{}", {
                        let server = text(invocation.get("server")); if server.is_empty() { "mcp".to_string() } else { server }
                    }, { let tool = text(invocation.get("tool")); if tool.is_empty() { "tool".to_string() } else { tool } }),
                        "arguments": invocation.get("arguments").cloned().unwrap_or_else(|| json!({})), "output": output });
                    if ok.is_none() || ok.is_some_and(|ok| ok.get("isError").and_then(Value::as_bool) == Some(true)) { row["isError"] = json!(true); }
                    if !id.is_empty() { by_call.insert(id, items.len()); }
                    items.push(row);
                }
                _ => {}
            },
            Some("response_item") => {
                if payload.get("type").and_then(Value::as_str) == Some("message") && payload.get("role").and_then(Value::as_str) == Some("user") {
                    let message = message_text(payload.get("content"));
                    // Codex 0.180 dropped " for <path>" from the AGENTS.md heading; both forms are its own injection.
                    let trimmed = message.trim_start();
                    let injected = ["<environment_context", "<user_instructions", "<permissions instructions", "# AGENTS.md instructions for "].iter().any(|prefix| trimmed.starts_with(prefix))
                        || trimmed.strip_prefix("# AGENTS.md instructions").is_some_and(|rest| rest.trim_start_matches([' ', '\t', '\r']).starts_with('\n'));
                    if !saw_prompt && !message.is_empty() && !injected {
                        items.push(json!({ "type": "userMessage", "id": items.len().to_string(), "content": [{ "type": "text", "text": message }] }));
                    }
                    continue;
                }
                if matches!(payload.get("type").and_then(Value::as_str), Some("function_call_output" | "custom_tool_call_output")) {
                    if let Some(index) = by_call.get(&text(payload.get("call_id"))).copied() {
                        items[index]["output"] = json!(output_text(payload.get("output")));
                    }
                    continue;
                }
                if let Some(mut row) = normalized_from_response_item(payload) {
                    let id = text(row.get("id"));
                    if !id.is_empty() { by_call.insert(id, items.len()); }
                    if !model.is_empty() && row["type"] == "agentMessage" { row["model"] = json!(model); }
                    items.push(row);
                }
            }
            _ => {}
        }
    }
    items
}

fn cut_utf16(source: &str, max: usize) -> &str {
    let mut used = 0;
    let mut end = source.len();
    for (at, ch) in source.char_indices() {
        if used + ch.len_utf16() > max { end = at; break; }
        used += ch.len_utf16();
    }
    &source[..end]
}

fn bound_output(value: &str) -> Value {
    if value.encode_utf16().count() <= 16_000 { return json!(value); }
    let half = (16_000 - 40) / 2;
    let head = cut_utf16(value, half);
    let mut units = 0;
    let mut tail_start = value.len();
    for (at, ch) in value.char_indices().rev() {
        if units + ch.len_utf16() > half { break; }
        tail_start = at;
        units += ch.len_utf16();
    }
    json!(format!("{head}\n…[{} chars omitted]…\n{}", value.encode_utf16().count() - head.encode_utf16().count() - value[tail_start..].encode_utf16().count(), &value[tail_start..]))
}

fn stamp(row: &mut Value, item: &Value) {
    if let Some(at) = item.get("startedAtMs").and_then(Value::as_i64) { row["at"] = json!(at); }
    if row.get("kind").and_then(Value::as_str) == Some("tool") {
        if let Some(at) = item.get("completedAtMs").and_then(Value::as_i64) { row["endedAt"] = json!(at); }
    }
}

fn action_paths(item: &Value) -> Vec<String> {
    item.get("commandActions").and_then(Value::as_array).into_iter().flatten().filter_map(|action| {
        let path = text(action.get("path").or_else(|| action.get("name")));
        (!path.is_empty() && path.len() < 1024).then_some(path)
    }).collect()
}

fn mcp_output(item: &Value) -> String {
    if let Some(result) = item.get("result").filter(|result| result.is_object()) { return output_text(result.get("content")); }
    item.get("error").and_then(|error| error.get("message")).and_then(Value::as_str).unwrap_or("").to_string()
}

/// A call's arguments as the page reads them: compact JSON text, never an object, cut like every other row's.
fn args_text(args: &Value) -> String { crate::history::bound_text(crate::history::js_numbers(args).to_string(), 4000).0 }

/// Normalized items as native chat rows. Tool payload bounds are applied at this boundary.
pub fn items_to_chat_items(items: &[Value]) -> Vec<Value> {
    let mut out = Vec::new();
    for (n, item) in items.iter().enumerate() {
        let kind = item.get("type").and_then(Value::as_str).unwrap_or("");
        let mut row = match kind {
            "userMessage" => {
                let content = item.get("content").and_then(Value::as_array);
                let text = content.into_iter().flatten().filter(|part| matches!(part.get("type").and_then(Value::as_str), Some("text" | "input_text"))).filter_map(|part| part.get("text").and_then(Value::as_str)).filter(|text| !text.is_empty()).collect::<Vec<_>>().join("\n");
                let images = item.get("imageCount").and_then(Value::as_u64).unwrap_or_else(|| content.into_iter().flatten().filter(|part| matches!(part.get("type").and_then(Value::as_str), Some("image" | "localImage"))).count() as u64);
                if text.is_empty() && images == 0 { continue; }
                let mut row = json!({ "kind": "user", "id": format!("hu{n}"), "text": text });
                if images > 0 { row["imageCount"] = json!(images); }
                row
            }
            "agentMessage" => {
                let text = text(item.get("text"));
                if text.is_empty() { continue; }
                let mut row = json!({ "kind": "assistant", "id": format!("ha{n}"), "text": text, "thinking": "", "streaming": false });
                if let Some(model) = item.get("model") { row["model"] = model.clone(); }
                row
            }
            "reasoning" => {
                let thinking = reasoning_text(item);
                if thinking.is_empty() { continue; }
                json!({ "kind": "assistant", "id": format!("ha{n}"), "text": "", "thinking": thinking, "streaming": false })
            }
            "commandExecution" => {
                let command = shell_command(&text(item.get("command")));
                let mut row = json!({ "kind": "tool", "id": format!("t:{}", { let id = text(item.get("id")); if id.is_empty() { format!("c{n}") } else { id } }),
                    "name": "shell", "args": args_text(&json!({ "command": command, "cwd": text(item.get("cwd")) })), "status": status_of(item.get("status")),
                    "output": bound_output(&text(item.get("aggregatedOutput"))), "truncated": text(item.get("aggregatedOutput")).encode_utf16().count() > 16_000,
                    "category": "command", "summary": command, "paths": action_paths(item) });
                if let Some(code) = item.get("exitCode").and_then(Value::as_i64) { row["exitCode"] = json!(code); }
                row
            }
            "fileChange" => {
                let changes = item.get("changes").and_then(Value::as_array).cloned().unwrap_or_default();
                let paths = changes.iter().filter_map(|change| change.get("path").and_then(Value::as_str)).filter(|path| !path.is_empty()).map(str::to_string).collect::<Vec<_>>();
                let status = text(item.get("status"));
                let output = if status == "completed" { format!("Applied to {} file{}", paths.len(), if paths.len() == 1 { "" } else { "s" }) } else { status.clone() };
                let mut row = json!({ "kind": "tool", "id": format!("t:{}", { let id = text(item.get("id")); if id.is_empty() { format!("f{n}") } else { id } }),
                    "name": "apply_patch", "args": args_text(&json!({ "files": paths })), "status": status_of(item.get("status")), "output": output, "truncated": false,
                    "category": "edit", "summary": paths.join(", "), "paths": paths });
                if let Some(diff) = crate::tool_diff::result_diff(&json!({ "changes": changes }), &output) {
                    row["diffStat"] = json!({ "added": diff.added, "removed": diff.removed });
                    row["diff"] = diff.to_json();
                }
                row
            }
            "mcpToolCall" => {
                let name = format!("{}.{}", { let server = text(item.get("server")); if server.is_empty() { "mcp".to_string() } else { server } }, { let tool = text(item.get("tool")); if tool.is_empty() { "tool".to_string() } else { tool } });
                let tool = text(item.get("tool"));
                let failure = item.get("error").is_some_and(Value::is_object);
                let is_error = failure || item.get("status").and_then(Value::as_str) == Some("failed") || item.get("result").and_then(|result| result.get("isError")).and_then(Value::as_bool) == Some(true);
                let output = mcp_output(item);
                let args = item.get("arguments").cloned().unwrap_or_else(|| json!({}));
                let mut row = json!({ "kind": "tool", "id": format!("t:{}", { let id = text(item.get("id")); if id.is_empty() { format!("m{n}") } else { id } }),
                    "name": name, "args": args_text(&args), "status": if is_error { "error" } else { status_of(item.get("status")) },
                    "output": bound_output(&output), "truncated": output.encode_utf16().count() > 16_000,
                    "category": crate::tool_kind::tool_category(if tool.is_empty() { &name } else { &tool }).as_str(),
                    "summary": crate::history::tool_summary(&args, if tool.is_empty() { &name } else { &tool }), "paths": crate::chats::tool_paths(&args) });
                if let Some(render) = crate::history::render_from_output(&name, &args, &output) { row["output"] = json!(crate::history::strip_render_marker(&output)); row["htmlRender"] = render; }
                row
            }
            "dynamicToolCall" => {
                let tool = text(item.get("tool"));
                let name = if tool.is_empty() { "tool".to_string() } else { tool };
                let output = item.get("contentItems").and_then(Value::as_array).into_iter().flatten().filter_map(|part| part.get("text").and_then(Value::as_str)).filter(|text| !text.is_empty()).collect::<Vec<_>>().join("\n");
                let args = item.get("arguments").cloned().unwrap_or_else(|| json!({}));
                if let Some(source) = crate::codex_exec::source(item) {
                    let parsed = crate::codex_exec::shape(&source, item);
                    let mut row = json!({ "kind": "tool", "id": format!("t:{}", { let id = text(item.get("id")); if id.is_empty() { format!("d{n}") } else { id } }),
                        "name": "exec", "args": crate::chats::bound_text(source.as_str(), 4000).0,
                        "status": if item.get("success").and_then(Value::as_bool) == Some(false) || parsed.exit_code.is_some_and(|code| code != 0) { "error" } else { status_of(item.get("status")) },
                        "output": parsed.output, "truncated": parsed.truncated || source.encode_utf16().count() > 4000,
                        "category": "command", "summary": parsed.script["calls"][0]["summary"].as_str().unwrap_or("Run a script"),
                        "paths": parsed.script["calls"][0].get("paths").cloned().unwrap_or_else(|| json!([])), "toolKind": "script", "script": parsed.script });
                    if let Some(code) = parsed.exit_code { row["exitCode"] = json!(code); }
                    row
                } else {
                json!({ "kind": "tool", "id": format!("t:{}", { let id = text(item.get("id")); if id.is_empty() { format!("d{n}") } else { id } }),
                    "name": name, "args": args_text(&args), "status": if item.get("success").and_then(Value::as_bool) == Some(false) { "error" } else { status_of(item.get("status")) },
                    "output": bound_output(&output), "truncated": output.encode_utf16().count() > 16_000,
                    "category": crate::tool_kind::tool_category(&name).as_str(), "summary": crate::history::tool_summary(&args, &name), "paths": crate::chats::tool_paths(&args) })
                }
            }
            "webSearch" => {
                let action = item.get("action").filter(|value| value.is_object()).unwrap_or(&Value::Null);
                let query = text(action.get("query").or_else(|| action.get("url")));
                json!({ "kind": "tool", "id": format!("t:{}", { let id = text(item.get("id")); if id.is_empty() { format!("w{n}") } else { id } }),
                    "name": "web_search", "args": args_text(&json!({ "query": query })), "status": status_of(item.get("status")), "output": text(item.get("status")),
                    "truncated": false, "category": "web", "summary": query, "paths": [] })
            }
            "imageView" => {
                let path = text(item.get("path"));
                json!({ "kind": "tool", "id": format!("t:{}", { let id = text(item.get("id")); if id.is_empty() { format!("i{n}") } else { id } }),
                    "name": "view_image", "args": args_text(&json!({ "path": path })), "status": "done", "output": "", "truncated": false,
                    "category": "read", "summary": path, "paths": if path.is_empty() { json!([]) } else { json!([path]) } })
            }
            "plan" => {
                let plan = text(item.get("text"));
                let mut row = json!({ "kind": "tool", "id": format!("t:{}", { let id = text(item.get("id")); if id.is_empty() { format!("p{n}") } else { id } }),
                    "name": "update_plan", "args": "{}", "status": "done", "output": bound_output(&plan), "truncated": plan.encode_utf16().count() > 16_000,
                    "category": "other", "toolKind": "plan", "summary": "Plan", "paths": [] });
                if !plan.trim().is_empty() { row["plan"] = json!(plan); }
                row
            }
            "contextCompaction" => json!({ "kind": "notice", "id": format!("hn{n}"), "level": "info", "text": "Earlier conversation was compacted" }),
            "notice" => {
                let level = item["level"].as_str().filter(|level| matches!(*level, "error" | "info")).unwrap_or("warning");
                let mut row = json!({ "kind": "notice", "id": format!("hn{n}"), "level": level, "text": text(item.get("text")) });
                if item["title"].is_string() { row["title"] = item["title"].clone(); }
                if item["at"].as_i64().is_some_and(|at| at > 0) { row["at"] = item["at"].clone(); }
                row
            }
            "toolCall" => {
                let name = { let name = text(item.get("name")); if name.is_empty() { "tool".to_string() } else { name } };
                let args = item.get("arguments").cloned().unwrap_or_else(|| json!({}));
                let category = crate::tool_kind::tool_category(&name);
                if let Some(source) = crate::codex_exec::source(item) {
                    let parsed = crate::codex_exec::shape(&source, item.get("output").unwrap_or(&Value::Null));
                    let mut row = json!({ "kind": "tool", "id": format!("t:{}", { let id = text(item.get("id")); if id.is_empty() { format!("x{n}") } else { id } }),
                        "name": "exec", "args": crate::chats::bound_text(source.as_str(), 4000).0,
                        "status": if item.get("output").is_none_or(Value::is_null) { "running" } else if parsed.exit_code.is_some_and(|code| code != 0) { "error" } else { "done" },
                        "output": parsed.output, "truncated": parsed.truncated || source.encode_utf16().count() > 4000,
                        "category": "command", "summary": parsed.script["calls"][0]["summary"].as_str().unwrap_or("Run a script"),
                        "paths": parsed.script["calls"][0].get("paths").cloned().unwrap_or_else(|| json!([])), "toolKind": "script", "script": parsed.script });
                    if let Some(code) = parsed.exit_code { row["exitCode"] = json!(code); }
                    stamp(&mut row, item);
                    out.push(row);
                    continue;
                }
                let output = text(item.get("output"));
                let status = if item.get("output").is_none_or(Value::is_null) { "running" } else if item.get("isError").and_then(Value::as_bool) == Some(true) { "error" } else { "done" };
                let mut row = json!({ "kind": "tool", "id": format!("t:{}", { let id = text(item.get("id")); if id.is_empty() { format!("x{n}") } else { id } }),
                    "name": name, "args": args_text(&args), "status": status, "output": bound_output(&output), "truncated": output.encode_utf16().count() > 16_000,
                    "category": category.as_str(), "summary": crate::history::tool_summary(&args, &name), "paths": crate::chats::tool_paths(&args) });
                if matches!(category.as_str(), "edit" | "write") {
                    let diff = crate::tool_diff::args_diff(&args).or_else(|| crate::tool_diff::result_diff(&Value::Null, &output));
                    if let Some(diff) = diff {
                        row["diffStat"] = json!({ "added": diff.added, "removed": diff.removed });
                        row["diff"] = diff.to_json();
                    }
                }
                row
            }
            _ => continue,
        };
        stamp(&mut row, item);
        out.push(row);
    }
    out
}

pub use crate::types::UsageEntry;

fn read_tokens(value: &Value) -> Option<[i64; 4]> {
    let input = value.get("input_tokens").and_then(Value::as_i64)?;
    let output = value.get("output_tokens").and_then(Value::as_i64)?;
    let cached = value.get("cached_input_tokens").and_then(Value::as_i64).unwrap_or(0);
    let write = value.get("cache_write_input_tokens").and_then(Value::as_i64).unwrap_or(0);
    Some([(input - cached - write).max(0), cached, write, output])
}

/// One request's tokens; the snapshot shape is used only when no record shape exists.
pub fn rollout_usage(lines: &[Value]) -> Vec<UsageEntry> {
    let model = lines.iter().rev().find_map(|line| {
        (line.get("type").and_then(Value::as_str) == Some("turn_context")).then(|| text(line.get("payload").and_then(|payload| payload.get("model"))).into()).filter(|model: &String| !model.is_empty())
    });
    let usage = |line: &Value| {
        let payload = line.get("payload")?;
        let (Some(tokens), at) = (if line.get("type").and_then(Value::as_str) == Some("token_usage_record") {
            (read_tokens(payload.get("usage")?), crate::pi_sessions::timestamp(line.get("timestamp")?).unwrap_or_else(now_ms))
        } else if line.get("type").and_then(Value::as_str) == Some("event_msg") && payload.get("type").and_then(Value::as_str) == Some("token_count") {
            (read_tokens(payload.get("info").and_then(|info| info.get("last_token_usage"))?), crate::pi_sessions::timestamp(line.get("timestamp")?).unwrap_or_else(now_ms))
        } else { return None; }) else { return None; };
        if tokens.iter().sum::<i64>() == 0 { return None; }
        Some(UsageEntry { at, model: model.clone(), input: tokens[0], cached_input: tokens[1], cache_write: tokens[2], output: tokens[3], cost: None })
    };
    let records = lines.iter().filter(|line| line.get("type").and_then(Value::as_str) == Some("token_usage_record")).filter_map(usage).collect::<Vec<_>>();
    if !records.is_empty() { return records; }
    lines.iter().filter(|line| line.get("type").and_then(Value::as_str) == Some("event_msg")).filter_map(usage).collect()
}

fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|time| time.as_millis() as i64).unwrap_or(0)
}

/// Locate an exact id in Codex's date folders, never by opening an arbitrary caller path.
pub fn find_rollout_file(sessions_dir: &Path, native_id: &str) -> Option<PathBuf> {
    if native_id.len() < 8 || native_id.len() > 64 || !native_id.chars().all(|ch| ch.is_ascii_hexdigit() || ch == '-') { return None; }
    let mut years = names(sessions_dir, 4);
    years.sort_by(|a, b| b.cmp(a));
    for year in years {
        let mut months = names(&sessions_dir.join(&year), 2);
        months.sort_by(|a, b| b.cmp(a));
        for month in months {
            let mut days = names(&sessions_dir.join(&year).join(&month), 2);
            days.sort_by(|a, b| b.cmp(a));
            for day in days {
                let dir = sessions_dir.join(&year).join(&month).join(&day);
                let Ok(files) = std::fs::read_dir(&dir) else { continue };
                let mut matches = files.flatten().filter_map(|entry| {
                    let name = entry.file_name().to_string_lossy().to_string();
                    (name.ends_with(".jsonl") && name.contains(native_id)).then(|| dir.join(name))
                });
                if let Some(path) = matches.next() { return Some(path); }
            }
        }
    }
    None
}

pub fn numeric_dirs(dir: &Path, digits: usize) -> Vec<String> {
    let mut entries = names(dir, digits);
    entries.sort_by(|a, b| b.cmp(a));
    entries
}

fn names(dir: &Path, digits: usize) -> Vec<String> {
    std::fs::read_dir(dir).ok().into_iter().flatten().flatten().filter_map(|entry| {
        let name = entry.file_name().into_string().ok()?;
        (name.len() == digits && name.chars().all(|ch| ch.is_ascii_digit())).then_some(name)
    }).collect()
}

/// Read whole below 8 MiB, otherwise keep its first and last halves at complete-line starts.
pub fn read_rollout_text(file: &Path) -> Option<String> {
    let metadata = file.metadata().ok()?;
    if !metadata.is_file() { return None; }
    if metadata.len() <= MAX_ROLLOUT_BYTES { return std::fs::read_to_string(file).ok(); }
    let mut handle = std::fs::File::open(file).ok()?;
    let half = MAX_ROLLOUT_BYTES / 2;
    let mut head = vec![0; half as usize];
    let mut tail = vec![0; half as usize];
    handle.read_exact(&mut head).ok()?;
    handle.seek(SeekFrom::Start(metadata.len() - half)).ok()?;
    handle.read_exact(&mut tail).ok()?;
    let head = String::from_utf8_lossy(&head);
    let tail = String::from_utf8_lossy(&tail);
    let head = head.split_once('\n').map(|(_, rest)| rest).unwrap_or("");
    let tail = tail.split_once('\n').map(|(_, rest)| rest).unwrap_or("");
    Some(format!("{head}\n{tail}"))
}

/// One cached rollout parse: its metadata and items, parsed once per file stamp and project folder.
struct CachedRollout {
    meta: RolloutMeta,
    items: std::sync::Arc<Vec<Value>>,
}

fn rollout_cache() -> &'static crate::file_cache::VersionedCache<CachedRollout> {
    static CACHE: std::sync::OnceLock<crate::file_cache::VersionedCache<CachedRollout>> = std::sync::OnceLock::new();
    CACHE.get_or_init(|| crate::file_cache::VersionedCache::new(64, 16 * 1024 * 1024))
}

fn cached_rollout(file: &Path, cwd: &Path) -> Option<std::sync::Arc<CachedRollout>> {
    let tag = awui_core::platform::real_path(cwd).unwrap_or_else(|_| cwd.to_path_buf()).to_string_lossy().to_string();
    crate::file_cache::cached(rollout_cache(), file, &tag, || {
        let (meta, items, _) = read_rollout(file, cwd)?;
        let weight = crate::file_cache::Weight::of_items(&items, 0);
        Some((CachedRollout { meta, items: std::sync::Arc::new(items) }, weight))
    })
}

/// The rollout's items from the shared bounded cache, keyed on its stamp and project folder.
pub fn cached_rollout_items(file: &Path, cwd: &Path) -> Option<std::sync::Arc<Vec<Value>>> {
    cached_rollout(file, cwd).map(|cached| cached.items.clone())
}

/// The rollout's usage calls, kept with every other harness's: a report reads far more sessions than the
/// parsed rollouts above have room for.
pub fn cached_rollout_usage(file: &Path, cwd: &Path) -> Option<std::sync::Arc<Vec<UsageEntry>>> {
    crate::file_cache::cached(crate::file_cache::usage(), file, &cwd.to_string_lossy(), || {
        let (_, _, usage) = read_rollout(file, cwd)?;
        let bytes = usage.len() * 128;
        Some((usage, bytes))
    })
}

/// The rollout's metadata from the shared bounded cache (checks the project folder like a read).
pub fn cached_rollout_meta(file: &Path, cwd: &Path) -> Option<RolloutMeta> {
    cached_rollout(file, cwd).map(|cached| cached.meta.clone())
}

/// History or usage, restricted to the rollout whose own cwd is this project's.
pub fn read_rollout(file: &Path, cwd: &Path) -> Option<(RolloutMeta, Vec<Value>, Vec<UsageEntry>)> {
    let source = read_rollout_text(file)?;
    let lines = parse_rollout(&source);
    let meta = rollout_meta(&lines)?;
    if let Some(owner) = &meta.cwd {
        let current = awui_core::platform::real_path(cwd).unwrap_or_else(|_| cwd.to_path_buf());
        let owner = awui_core::platform::real_path(owner).unwrap_or_else(|_| owner.clone());
        if owner != current { return None; }
    }
    let items = items_to_chat_items(&rollout_items(&lines));
    let usage = rollout_usage(&lines);
    Some((meta, items, usage))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reopened_chats_replies_name_the_model_of_their_turn() {
        let turn = |model: &str, reply: &str| format!("{}\n{}\n", json!({"type":"turn_context","payload":{"model":model}}), json!({"type":"response_item","payload":{"type":"message","role":"assistant","content":[{"type":"output_text","text":reply}]}}));
        let rows = items_to_chat_items(&rollout_items(&parse_rollout(&(turn("fake-1","one") + &turn("fake-2","two")))));
        assert_eq!(rows.iter().map(|row| row["model"].as_str().unwrap()).collect::<Vec<_>>(), ["fake-1", "fake-2"]);
    }

    #[test]
    fn arguments_are_text_with_numbers_as_the_reference_writes_them() {
        let rows = items_to_chat_items(&[
            json!({ "type": "commandExecution", "id": "a", "command": "ls", "cwd": "/p", "status": "completed" }),
            json!({ "type": "toolCall", "id": "b", "name": "wait", "arguments": { "yield_time_ms": 10000.0, "ratio": 0.5 }, "output": "ok" }),
            json!({ "type": "plan", "id": "c", "text": "1. go" }),
        ]);
        assert_eq!(rows.iter().map(|row| row["args"].as_str().unwrap()).collect::<Vec<_>>(), [r#"{"command":"ls","cwd":"/p"}"#, r#"{"yield_time_ms":10000,"ratio":0.5}"#, "{}"]);
    }


    const FIXTURE_ROLLOUT: &str = r#"{"timestamp":"2026-12-07T10:00:00.000Z","type":"session_meta","payload":{"id":"a3fdf5fb-dcb2-4cb5-ae1a-36ecc47abefa","timestamp":"2026-12-07T10:00:00.000Z","cwd":"/w/proj","cli_version":"0.167.0"}}
{"timestamp":"2026-12-07T10:00:01.000Z","type":"turn_context","payload":{"turn_id":"turn-1","model":"fake-1"}}
{"timestamp":"2026-12-07T10:00:02.000Z","type":"event_msg","payload":{"type":"user_message","message":"hello there"}}
{"timestamp":"2026-12-07T10:00:03.000Z","type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"<environment_context>hidden</environment_context>"}]}}
{"timestamp":"2026-12-07T10:00:04.000Z","type":"response_item","payload":{"type":"function_call","name":"exec_command","call_id":"exec-1","arguments":"{\\\"cmd\\\":\\\"ls\\\"}"}}
{"timestamp":"2026-12-07T10:00:05.000Z","type":"response_item","payload":{"type":"function_call_output","call_id":"exec-1","output":"fake output\n"}}
{"timestamp":"2026-12-07T10:00:06.000Z","type":"response_item","payload":{"type":"reasoning","id":"r1","summary":[{"type":"summary_text","text":"Checking"}],"content":[]}}
{"timestamp":"2026-12-07T10:00:07.000Z","type":"response_item","payload":{"type":"custom_tool_call","call_id":"f1","name":"apply_patch","input":"*** Begin Patch\n*** Update File: a.txt\n@@\n-old\n+new\n*** Add File: b.txt\n+fresh\n*** End Patch"}}
{"timestamp":"2026-12-07T10:00:08.000Z","type":"response_item","payload":{"type":"custom_tool_call_output","call_id":"f1","output":"Success"}}
{"timestamp":"2026-12-07T10:00:09.000Z","type":"response_item","payload":{"type":"message","role":"assistant","content":[{"type":"output_text","text":"Fake reply: hello there"}],"phase":"final_answer"}}
{"timestamp":"2026-12-07T10:00:10.000Z","type":"event_msg","payload":{"type":"context_compacted"}}
{"timestamp":"2026-12-07T10:00:11.000Z","type":"event_msg","payload":{"type":"turn_aborted","reason":"stop"}}
{"timestamp":"2026-12-07T10:00:12.000Z","type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"input_tokens":2000,"cached_input_tokens":1000,"output_tokens":400},"last_token_usage":{"input_tokens":1000,"cached_input_tokens":600,"cache_write_input_tokens":0,"output_tokens":200}}}}
{"type":"torn""#;

    /// Codex 0.179 leads its injected message with the project's AGENTS.md, and the prompt itself has no `user_message` event.
    #[test]
    fn injected_agents_md_is_not_a_prompt() {
        let user = |text: &str| json!({ "type": "response_item", "payload": { "type": "message", "role": "user", "content": [{ "type": "input_text", "text": text }] } }).to_string();
        let lines = parse_rollout(&[user("# AGENTS.md instructions for /w/proj\n\n<INSTRUCTIONS>\nBe brief.\n</INSTRUCTIONS>"), user("# AGENTS.md instructions\n\n<INSTRUCTIONS>\nBe brief.\n</INSTRUCTIONS>"), user("acp")].join("\n"));
        let items = items_to_chat_items(&rollout_items(&lines));
        assert_eq!(items.iter().map(|item| item["text"].as_str().unwrap_or_default()).collect::<Vec<_>>(), ["acp"]);
    }

    /// Recorded from Codex 0.180: a command that outlived its turn has an end of its own; one inside its turn is only a call.
    #[test]
    fn a_command_left_running_ends_as_one_line() {
        let end = |turn: &str, exit: i64| json!({ "type": "event_msg", "payload": { "type": "item_completed", "turn_id": turn, "completed_at_ms": 1798542965055i64, "item": { "type": "CommandExecution", "id": "exec-1", "command": ["/bin/bash", "-lc", "sleep 12; echo finished"], "status": if exit == 0 { "completed" } else { "failed" }, "aggregated_output": "finished\n", "exit_code": exit } } });
        let over = json!({ "type": "event_msg", "payload": { "type": "task_complete", "turn_id": "t1" } });
        let items = items_to_chat_items(&rollout_items(&[end("t1", 0), over, end("t2", 0), end("t1", 0), end("t1", 3)]));
        assert_eq!(items, [
            json!({ "kind": "notice", "id": "hn0", "level": "info", "title": "Background task", "text": "Background command \"sleep 12; echo finished\" completed (exit code 0)", "at": 1798542965055i64 }),
            json!({ "kind": "notice", "id": "hn1", "level": "info", "title": "Background task", "text": "Background command \"sleep 12; echo finished\" failed (exit code 3)", "at": 1798542965055i64 }),
        ]);
    }

    #[test]
    fn recorded_rollout_shapes_reconstruct_native_history_and_usage() {
        let lines = parse_rollout(FIXTURE_ROLLOUT);
        assert_eq!(lines.len(), 13, "the fixture has 14 complete records; the torn 15th is ignored");
        let meta = rollout_meta(&lines).expect("a session header");
        assert_eq!(meta.cwd, Some(PathBuf::from("/w/proj")));
        let items = items_to_chat_items(&rollout_items(&lines));
        assert_eq!(items[0]["kind"], "user");
        assert_eq!(items[0]["text"], "hello there");
        assert!(!items.iter().any(|item| item["text"].as_str().is_some_and(|text| text.contains("environment_context"))));
        let exec = items.iter().find(|item| item["name"] == "exec_command").expect("the call survived joining its output");
        assert_eq!(exec["output"], "fake output\n");
        assert_eq!(exec["status"], "done");
        assert!(items.iter().any(|item| item["thinking"] == "Checking"));
        assert!(items.iter().any(|item| item["text"] == "Fake reply: hello there"));
        let patch = items.iter().find(|item| item["name"] == "apply_patch").expect("the recorded patch becomes a diff");
        assert_eq!(patch["diffStat"]["added"], 2, "diff was {}", patch["diff"]);
        assert_eq!(patch["diffStat"]["removed"], 1);
        assert_eq!(patch["diff"]["lines"].as_array().unwrap().iter().filter(|line| line["kind"] == "hunk").count(), 3, "the custom patch has two real files and an update hunk header");
        let usage = rollout_usage(&lines);
        assert_eq!(usage.len(), 1);
        assert_eq!(usage[0].input, 400);
        assert_eq!(usage[0].cached_input, 600);
        assert_eq!(usage[0].output, 200);
        assert_eq!(usage[0].model.as_deref(), Some("fake-1"));
    }

    #[test]
    fn items_cover_the_remaining_recorded_native_kinds() {
        let rows = items_to_chat_items(&[
            json!({"type":"userMessage","id":"u","content":[{"type":"text","text":"look"}],"imageCount":1}),
            json!({"type":"commandExecution","id":"e","command":"/bin/bash -lc 'git status'","status":"completed","aggregatedOutput":"ok","exitCode":0,"commandActions":[{"path":"README.md"}],"startedAtMs":1,"completedAtMs":2}),
            json!({"type":"fileChange","id":"f","changes":[{"path":"/w/a.txt","kind":{"type":"update"},"diff":"@@ -1 +1 @@\n-old\n+new\n"},{"path":"/w/b.txt","kind":{"type":"add"},"diff":"fresh\n"}],"status":"completed"}),
            json!({"type":"mcpToolCall","id":"m","server":"awui","tool":"render_html","arguments":{"html":"<title>a</title>"},"result":{"content":[{"text":"normal\nawui-html-render:{\"id\":\"0123456789abcdef0123456789abcdef\",\"title\":\"a\",\"height\":200}"}]},"status":"completed"}),
            json!({"type":"dynamicToolCall","id":"d","tool":"dynamic","arguments":{"action":"look"},"contentItems":[{"text":"done"}],"status":"completed"}),
            json!({"type":"webSearch","id":"w","action":{"query":"rust"},"status":"completed"}),
            json!({"type":"imageView","id":"i","path":"/w/a.png"}),
            json!({"type":"plan","id":"p","text":"1. inspect"}),
        ]);
        assert_eq!(rows[0]["imageCount"], 1);
        assert_eq!(rows[1]["summary"], "git status");
        assert_eq!(rows[1]["paths"][0], "README.md");
        assert_eq!(rows[2]["diffStat"]["added"], 2);
        assert_eq!(rows[3]["htmlRender"]["id"], "0123456789abcdef0123456789abcdef");
        assert_eq!(rows[3]["output"], "normal");
        assert_eq!(rows[4]["summary"], "action: look", "an otherwise unstructured dynamic call states its action field");
        assert_eq!(rows[5]["summary"], "rust");
        assert_eq!(rows[6]["paths"][0], "/w/a.png");
        assert_eq!(rows[7]["plan"], "1. inspect");
    }

    #[test]
    fn recorded_exec_is_the_same_script_card_as_the_typescript_reference() {
        let input = "text(await tools.exec_command({cmd:`git status -sb`}))\n";
        let output = "{\"chunk_id\":\"2cc5c6\",\"wall_time_seconds\":5.48,\"exit_code\":0,\"original_token_count\":211,\"output\":\"* rust...origin/rust\\n\"}";
        let lines = parse_rollout(&format!("{}\n{}",
            json!({"type":"response_item","payload":{"type":"custom_tool_call","status":"completed","call_id":"call_X","name":"exec","input":input}}),
            json!({"type":"response_item","payload":{"type":"custom_tool_call_output","call_id":"call_X","output":[{"type":"input_text","text":"Script completed\nWall time 5.7 seconds\nOutput:\n"},{"type":"input_text","text":output}]}})));
        let rows = items_to_chat_items(&rollout_items(&lines));
        assert_eq!(rows, vec![json!({
            "kind":"tool", "id":"t:call_X", "name":"exec", "args":input,
            "status":"done", "output":"* rust...origin/rust\n", "truncated":false,
            "category":"command", "summary":"git status -sb", "paths":[], "exitCode":0,
            "toolKind":"script", "script":{"calls":[{"id":"exec:1","name":"exec_command","args":"{\"cmd\":\"git status -sb\"}","category":"command","summary":"git status -sb","paths":[],"status":"done","durationMs":5700}]},
        })]);
    }

    #[test]
    fn newer_token_records_take_precedence_over_snapshot_usage() {
        let lines = parse_rollout(r#"{"type":"turn_context","payload":{"model":"fake-2"}}
{"timestamp":"2026-12-07T10:00:00.000Z","type":"event_msg","payload":{"type":"token_count","info":{"last_token_usage":{"input_tokens":1,"output_tokens":1}}}}
{"timestamp":"2026-12-07T10:00:01.000Z","type":"token_usage_record","payload":{"usage":{"input_tokens":5,"cached_input_tokens":2,"cache_write_input_tokens":1,"output_tokens":3}}}"#);
        let entries = rollout_usage(&lines);
        assert_eq!(entries.len(), 1);
        assert_eq!((entries[0].input, entries[0].cached_input, entries[0].cache_write, entries[0].output), (2, 2, 1, 3));
    }

    #[test]
    fn malformed_ids_and_foreign_projects_are_never_read() {
        let scratch = crate::testing::Scratch::new("codex-rollout");
        let day = scratch.path.join("2026/12/07");
        std::fs::create_dir_all(&day).unwrap();
        let id = "a3fdf5fb-dcb2-4cb5-ae1a-36ecc47abefa";
        let file = day.join(format!("rollout-test-{id}.jsonl"));
        std::fs::write(&file, FIXTURE_ROLLOUT.replace("/w/proj", &scratch.path.to_string_lossy())).unwrap();
        assert_eq!(find_rollout_file(&scratch.path, id), Some(file.clone()));
        assert!(find_rollout_file(&scratch.path, "../../etc/passwd").is_none());
        assert!(find_rollout_file(&scratch.path, "zz-not-a-native-id").is_none());
        assert!(read_rollout(&file, Path::new("/does/not/belong")).is_none());
        let before = std::fs::read(&file).unwrap();
        assert!(read_rollout(&file, &scratch.path).is_some());
        assert_eq!(std::fs::read(&file).unwrap(), before, "reading never rewrites a native session");
    }

    #[test]
    fn an_oversized_rollout_is_read_as_bounded_head_and_tail() {
        let scratch = crate::testing::Scratch::new("codex-rollout-bound");
        let file = scratch.path.join("large.jsonl");
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"{\"type\":\"session_meta\",\"payload\":{\"id\":\"ignored\"}}\n");
        for n in 0..20_000 {
            bytes.extend_from_slice(format!("{{\"type\":\"ignored\",\"payload\":\"{n}\"}}\n").as_bytes());
        }
        std::fs::write(&file, format!("{}{}", String::from_utf8_lossy(&bytes), "x".repeat(MAX_ROLLOUT_BYTES as usize + 20))).unwrap();
        let text = read_rollout_text(&file).expect("a bounded read");
        assert!(text.len() <= MAX_ROLLOUT_BYTES as usize + 100);
        assert!(!text.starts_with("{\"type\":\"session_meta\""), "a partial line is not trusted");
        assert!(text.starts_with("{\"type\":\"ignored\""));
    }
}
