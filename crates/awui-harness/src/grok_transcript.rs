//! Grok's ACP session updates as one fold for `updates.jsonl` and a later live adapter.
//! This module never spawns a process or opens a credential. Native sessions stay unchanged.
use crate::jobs::BackgroundJob;
use std::collections::{HashMap, HashSet};
use serde::Serialize;
use serde_json::{Value, json};
use crate::types::{HarnessUsage, StepUsage, TodoItem};

const MAX_PLAN: usize = 500;
fn text(value: Option<&Value>) -> &str { value.and_then(Value::as_str).unwrap_or("") }
fn finite(value: Option<&Value>) -> f64 { value.and_then(Value::as_f64).filter(|value| value.is_finite()).unwrap_or(0.0) }
fn uint(value: Option<&Value>) -> u64 { finite(value).max(0.0).min(u64::MAX as f64) as u64 }
pub(crate) fn one(text: &str, max: usize) -> String { text.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(max).collect() }
/// One native Grok UUID, exactly 36 characters. It is never okay to guess another path segment.
pub fn is_session_id(id: &str) -> bool { id.len() == 36 && id.bytes().all(|byte| byte == b'-' || byte.is_ascii_hexdigit()) && id.bytes().all(|byte| byte != b'/') && !id.contains("..") }
/// Grok's encoded cwd directory name. Rust's reserved set differs only on a few literal letters.
pub fn encoded_cwd(cwd: &std::path::Path) -> String {
    let path = if cwd.is_absolute() { cwd.to_path_buf() } else { std::env::current_dir().unwrap_or_default().join(cwd) };
    percent_encode(&path.to_string_lossy())
}
fn percent_encode(value: &str) -> String {
    let mut encoded = String::new();
    for byte in value.as_bytes() {
        if byte.is_ascii_alphanumeric() || matches!(*byte, b'-' | b'_' | b'.' | b'!') { encoded.push(*byte as char) }
        else { encoded.push_str(&format!("%{byte:02X}")); }
    }
    encoded
}

/// JSONL timestamps are seconds, while summary timestamps are RFC 3339.
pub fn epoch_ms(value: &Value) -> i64 {
    match value {
        Value::Number(number) => number.as_f64().map(|value| if value < 1e12 { value * 1000.0 } else { value }).filter(|value| value.is_finite()).map(|value| value.round() as i64).unwrap_or_else(crate::chats::now_ms),
        Value::String(_) => crate::pi_sessions::timestamp(value).unwrap_or_else(crate::chats::now_ms),
        _ => crate::chats::now_ms(),
    }
}
/// Cost ticks are one ten-billionth of a dollar. Missing/zero is not free; it is unpriced.
pub fn cost_usd(ticks: Option<&Value>) -> Option<f64> {
    let value = ticks.and_then(Value::as_f64)?;
    (value.is_finite() && value.fract() == 0.0 && value > 0.0 && value.abs() <= 9e15).then_some(value / 1e10)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Summary {
    pub id: String,
    pub cwd: String,
    pub generated_title: Option<String>,
    pub updated_at: Option<String>,
    pub message_count: Option<u64>,
}
/// Read both the current `info` form and older summaries using top-level ids.
pub fn parse_summary(raw: &Value) -> Option<Summary> {
    let info = raw.get("info").unwrap_or(raw);
    let id = text(info.get("id")).to_string();
    let cwd = text(info.get("cwd")).to_string();
    if !is_session_id(&id) || cwd.is_empty() { return None }
    let title = text(raw.get("generated_title")).trim().to_string();
    Some(Summary { id, cwd, generated_title: (!title.is_empty()).then_some(title), updated_at: raw.get("updated_at").or_else(|| raw.get("last_active_at")).and_then(Value::as_str).map(str::to_string), message_count: raw.get("num_messages").and_then(Value::as_u64) })
}

fn block_text(block: &Value) -> String {
    if let Some(text) = block.as_str() { return text.to_string() }
    if block.get("type").and_then(Value::as_str) == Some("diff") { return String::new() }
    if let Some(text) = block.get("text").and_then(Value::as_str) { return text.to_string() }
    if block.get("type").and_then(Value::as_str) == Some("content") {
        if let Some(text) = block.get("content").and_then(Value::as_str) { return text.to_string() }
        return block.get("content").map(|inner| {
            inner.get("text").and_then(Value::as_str).or_else(|| inner.get("content").and_then(Value::as_str)).unwrap_or("").to_string()
        }).unwrap_or_default()
    }
    String::new()
}
fn content_text(content: &Value) -> String {
    match content {
        Value::String(text) => text.clone(),
        Value::Array(blocks) => blocks.iter().map(block_text).filter(|text| !text.is_empty()).collect::<Vec<_>>().join("\n"),
        block => block_text(block),
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct UsageFold { pub at: i64, pub model: Option<String>, pub step: StepUsage, pub cost: Option<f64>, pub steps: u64 }
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChildPhase { Spawned, Finished }
#[derive(Debug, Clone, PartialEq)]
pub struct Child {
    pub phase: ChildPhase,
    pub id: String,
    pub agent: Option<String>,
    pub task: Option<String>,
    pub model: Option<String>,
    pub status: String,
    pub error: Option<String>,
    pub tool_count: Option<u64>,
    pub tokens: Option<u64>,
    pub duration_ms: Option<u64>,
    pub output: Option<String>,
}
#[derive(Debug, Clone, PartialEq)]
pub enum GrokFold {
    User { text: String, at: i64 },
    Delta { thinking: bool, delta: String, at: i64 },
    ToolStart { id: String, name: String, args: Value, at: i64 },
    ToolUpdate { id: String, output: String },
    ToolEnd { id: String, output: String, is_error: bool, details: Option<Value>, facts: Option<Value>, at: i64 },
    Usage { usage: UsageFold, turn_ended: bool },
    Context { used: f64, size: f64 },
    Notice { text: String, at: i64 },
    Todos { todos: Vec<TodoItem>, at: i64 },
    Subagent(Child),
    /// A background command ended; Grok then tells the agent in a prompt of its own (`SelfPrompt`).
    JobEnd { job: BackgroundJob, at: i64 },
    /// A prompt Grok wrote for the agent and hides from its own transcript.
    SelfPrompt { at: i64 },
    Ignore,
}

fn tool_name(update: &Value) -> String {
    update.get("_meta").and_then(|meta| meta.get("x.ai/tool")).and_then(|tool| tool.get("name")).and_then(Value::as_str)
        .or_else(|| update.get("title").and_then(Value::as_str)).filter(|name| !name.is_empty()).unwrap_or("tool").to_string()
}
fn qualified_tool(name: &str) -> Option<(&str, &str)> {
    let (server, tool) = name.split_once("__")?;
    if server.contains("__") || tool.contains("__") || !tool.bytes().next().is_some_and(|byte| byte.is_ascii_alphanumeric()) { return None }
    if !tool.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-')) { return None }
    let mut chars = server.chars();
    if !chars.next().is_some_and(|ch| ch.is_ascii_alphabetic() || ch == '_') || !chars.all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-')) { return None }
    Some((server, tool))
}
/// Grok qualifies an MCP call as `server__tool`, or wraps it in `use_tool`.
/// Only awui's own two families are normalized to the internal render/orchestration spelling.
pub(crate) fn mcp_call(name: &str, args: &Value) -> (String, Value) {
    let target = (name == "use_tool").then(|| text(args.get("tool_name"))).unwrap_or(name);
    let Some((server, tool)) = qualified_tool(target) else { return (name.to_string(), args.clone()) };
    let arguments = (name == "use_tool").then(|| args.get("tool_input").cloned()).flatten().unwrap_or_else(|| args.clone());
    (if matches!(server, "awui" | "awui-orchestrate") { format!("mcp__{server}__{tool}") } else { target.to_string() }, arguments)
}

fn clip_text(update: &Value, name:&str, max:usize) -> Option<String> {
    let original=text(update.get(name)).trim();
    if original.is_empty() {return None}
    let clipped: String = original.chars().take(max).collect();
    (original.chars().count() > max).then(||format!("{clipped}\n…")).or(Some(clipped))
}
fn subagent(update: &Value, phase: ChildPhase) -> GrokFold {
    let id = text(update.get("child_session_id").or_else(|| update.get("subagent_id"))).to_string();
    if !is_session_id(&id) { return GrokFold::Ignore }

    let status = match phase { ChildPhase::Spawned => "running", ChildPhase::Finished => { let value = text(update.get("status")).trim(); if value.is_empty() { "completed" } else { value } } }.to_string();
    GrokFold::Subagent(Child {
        phase, id, agent:clip_text(update,"subagent_type",80), task:clip_text(update,"description",500), model:clip_text(update,"model",80), status,
        error:(phase == ChildPhase::Finished).then(|| clip_text(update,"error",2000)).flatten(),
        tool_count:(phase == ChildPhase::Finished).then(|| uint(update.get("tool_calls"))),
        tokens:(phase == ChildPhase::Finished).then(|| uint(update.get("tokens_used"))),
        duration_ms:(phase == ChildPhase::Finished).then(|| uint(update.get("duration_ms"))),
        output:(phase == ChildPhase::Finished).then(|| clip_text(update,"output",12_000)).flatten(),
    })
}

/// A plan with status on every entry is a todo list; a plan without one is a one-line notice.
pub fn plan_todos(update: &Value) -> Vec<TodoItem> {
    update.get("entries").and_then(Value::as_array).into_iter().flatten().take(100).filter_map(|entry| {
        let value = entry.get("content").or_else(|| entry.get("text")).or_else(|| entry.get("title"));
        let content = text(value).trim().chars().take(500).collect::<String>();
        (!content.is_empty()).then(|| TodoItem { text:content, status:text(entry.get("status")).to_string(), phase:None })
    }).collect()
}
fn plan_text(update: &Value) -> String {
    let text = if let Some(entries) = update.get("entries").and_then(Value::as_array) {
        entries.iter().map(|entry| if entry.is_object() { entry.get("content").or_else(|| entry.get("text")).or_else(|| entry.get("title")).map(|value| if let Some(text) = value.as_str() { text.to_string() } else { value.to_string() }).unwrap_or_default() } else if let Some(text) = entry.as_str() { text.to_string() } else { entry.to_string() }).filter(|text| !text.is_empty()).collect::<Vec<_>>().join("; ")
    } else { text(update.get("content")).to_string() };
    let text = one(&text,MAX_PLAN);
    if text.is_empty() { "Plan updated".into() } else { text }
}

/// Fold a single ACP update without trusting optional content blocks.
pub fn fold_session_update(update: &Value, at: i64) -> GrokFold {
    if !update.is_object() { return GrokFold::Ignore }
    match text(update.get("sessionUpdate")) {
        "user_message_chunk" if update.pointer("/_meta/hideFromScrollback") == Some(&Value::Bool(true)) => GrokFold::SelfPrompt { at },
        "user_message_chunk" => { let text = content_text(update.get("content").unwrap_or(&Value::Null)); if text.is_empty() { GrokFold::Ignore } else { GrokFold::User { text, at } } }
        kind @ ("agent_message_chunk" | "agent_thought_chunk") => {
            let delta = content_text(update.get("content").unwrap_or(&Value::Null));
            if delta.is_empty() { GrokFold::Ignore } else { GrokFold::Delta { thinking:kind == "agent_thought_chunk", delta, at } }
        }
        "tool_call" => {
            let id = { let id = text(update.get("toolCallId")); if id.is_empty() { "tool" } else { id } }.to_string();
            let (name, args) = mcp_call(&tool_name(update),update.get("rawInput").unwrap_or(&Value::Null));
            GrokFold::ToolStart { id, name, args:(!args.is_null()).then_some(args).unwrap_or_else(||json!({})), at }
        }
        "tool_call_update" => {
            let id = { let id = text(update.get("toolCallId")); if id.is_empty() { "tool" } else { id } }.to_string();
            let status = text(update.get("status"));
            let content = update.get("content").unwrap_or(&Value::Null);
            let blocks = match content { Value::Array(blocks) => blocks.clone(), Value::Null | Value::Bool(_) | Value::Number(_) => vec![content.clone()], block => vec![block.clone()] };
            let mut texts = Vec::new();
            let mut diff = None;
            for block in blocks {
                if block.get("type").and_then(Value::as_str) == Some("diff") && block.get("path").and_then(Value::as_str).is_some() {
                    diff = Some((text(block.get("path")).to_string(),text(block.get("oldText")).to_string(),text(block.get("newText")).to_string()));
                } else {
                    let text_block = block_text(&block);
                    if !text_block.is_empty() { texts.push(text_block); }
                }
            }
            let output = if texts.is_empty() { text(update.get("rawOutput")).to_string() } else { texts.join("\n") };
            if !matches!(status,"completed" | "failed") { return if output.is_empty() { GrokFold::Ignore } else { GrokFold::ToolUpdate { id, output } } }
            let (output, page) = crate::render_token::split_render_marker(&output);
            let mut details = page.map(|page| json!({"htmlRender":page})).unwrap_or_else(||json!({}));
            if let Some((path,old,new)) = diff { details["diff"] = json!(crate::tool_diff::render_unified_diff(&path,&old,&new)); }
            let raw = update.get("rawOutput").unwrap_or(&Value::Null);
            if text(raw.get("type")) == "BackgroundTaskStarted" && !text(raw.get("task_id")).is_empty() {
                details["backgroundJob"] = crate::jobs::ended_job(text(raw.get("task_id")), "running", text(raw.get("command")), text(update.pointer("/rawInput/description")), None, "").to_json();
            }
            let detail_opt = details.as_object().filter(|fields| !fields.is_empty()).cloned().map(Value::Object);
            let facts = crate::tool_diff::result_diff_opt(detail_opt.as_ref(),&output).map(|diff|json!({"diff":diff.to_json()}));
            GrokFold::ToolEnd { id, output, is_error:status == "failed", details:detail_opt, facts, at }
        }
        "turn_completed" => {
            let usage = update.get("usage").unwrap_or(&Value::Null);
            let models = usage.get("modelUsage").and_then(Value::as_object).map(|models|models.keys().cloned().collect::<Vec<_>>()).unwrap_or_default();
            GrokFold::Usage {
                usage:UsageFold { at, model:(models.len()==1).then(||models[0].clone()), step:StepUsage { input:uint(usage.get("inputTokens")), output:uint(usage.get("outputTokens")), cache_read:uint(usage.get("cachedReadTokens")), cache_write:uint(usage.get("cacheCreationTokens")), cost:None }, cost:cost_usd(usage.get("costUsdTicks")), steps:uint(usage.get("modelCalls")).max(1) },
                turn_ended:true,
            }
        }
        "usage_update" => { let size=finite(update.get("size")); if size>0.0 { GrokFold::Context { used:finite(update.get("used")),size } } else { GrokFold::Ignore } }
        "plan" => {
            let todos = plan_todos(update);
            if !todos.is_empty() && todos.iter().all(|todo|!todo.status.is_empty()) { GrokFold::Todos { todos, at } } else { GrokFold::Notice { text:plan_text(update), at } }
        }
        "task_completed" => {
            let task = update.get("task_snapshot").unwrap_or(&Value::Null);
            let id = text(task.get("task_id"));
            if id.is_empty() { return GrokFold::Ignore }
            let killed = task.get("explicitly_killed") == Some(&Value::Bool(true)) || task.get("signal").is_some_and(Value::is_string);
            GrokFold::JobEnd { job: crate::jobs::ended_job(id, if killed { "killed" } else { "completed" }, text(task.get("command")), text(task.get("description")), task.get("exit_code").and_then(Value::as_i64), text(task.get("output"))), at }
        }
        "subagent_spawned" => subagent(update,ChildPhase::Spawned),
        "subagent_finished" => subagent(update,ChildPhase::Finished),
        _ => GrokFold::Ignore,
    }
}

/// ACP's own method and the names Grok's extension sends the rest under yield the same nested update: 2.0.31 ends a
/// turn and a child in a `session_notification`, a command in a `task_completed`.
pub fn update_of(frame: &Value) -> Option<&Value> {
    if !matches!(frame.get("method").and_then(Value::as_str),Some("session/update" | "_x.ai/session/update" | "_x.ai/session_notification" | "_x.ai/task_completed")) { return None }
    let params = frame.get("params")?;
    params.get("update").filter(|update|update.is_object()).or_else(||params.get("sessionUpdate").filter(|update|update.is_string()).map(|_|params))
}
/// A torn final line is not a record. Invalid lines are ignored rather than fabricated into turns.
pub fn folds_from_jsonl(text: &str) -> Vec<GrokFold> {
    let trimmed = text.strip_suffix('\n').unwrap_or(text);
    if trimmed.is_empty() { return Vec::new() }
    trimmed.lines().filter_map(|line|serde_json::from_str::<Value>(line).ok()).filter(|row|row.is_object()).filter_map(|row| {
        let update = update_of(&row)?;
        let fold = fold_session_update(update,epoch_ms(row.get("timestamp").unwrap_or(&Value::Null)));
        (!matches!(fold,GrokFold::Ignore)).then_some(fold)
    }).collect()
}
/// When the newest message or turn end in this stretch of `updates.jsonl` was written, in milliseconds. The log
/// also takes hooks, tasks, and memory runs, which Grok adds whenever a session is merely loaded.
pub fn last_said(jsonl: &str) -> Option<i64> {
    jsonl.lines().rev().filter(|line| line.contains("_message_chunk") || line.contains("turn_completed")).find_map(|line| {
        let record = serde_json::from_str::<Value>(line).ok()?;
        let kind = record.pointer("/params/update/sessionUpdate")?.as_str()?;
        if !matches!(kind, "user_message_chunk" | "agent_message_chunk" | "turn_completed") { return None }
        record.get("timestamp")?.as_i64().filter(|at| *at > 0).map(|at| at * 1000)
    })
}

pub fn first_prompt(head: &str) -> Option<String> {
    folds_from_jsonl(head).into_iter().find_map(|fold|match fold { GrokFold::User{text,..} if !text.trim().is_empty()=>Some(one(&text,80)), _=>None })
}
/// Cached input tokens are already part of large Grok input counts. Add cache only when it is larger.
pub fn context_tokens(step: StepUsage) -> u64 {
    let cache = step.cache_read.saturating_add(step.cache_write);
    if cache > step.input { step.input.saturating_add(cache) } else { step.input.saturating_add(step.output) }
}
/// Any unpriced turn makes the total explicitly null from then on.
pub fn usage_from_folds(folds: &[GrokFold]) -> (HarnessUsage,Vec<Value>,Option<UsageFold>) {
    let mut total = HarnessUsage { turns:0,steps:0,input:0,cached_input:0,cache_write:0,output:0,cost:Some(0.0) };
    let mut unpriced = false;
    let mut entries = Vec::new();
    let mut last = None;
    for fold in folds {
        let GrokFold::Usage { usage, .. } = fold else { continue };
        unpriced |= usage.cost.is_none();
        total.turns += 1;
        total.steps += usage.steps;
        total.input += usage.step.input;
        total.cached_input += usage.step.cache_read;
        total.cache_write += usage.step.cache_write;
        total.output += usage.step.output;
        total.cost = if unpriced { None } else { Some(total.cost.unwrap_or(0.0) + usage.cost.unwrap_or(0.0)) };
        entries.push(json!({"at":usage.at,"model":usage.model,"input":usage.step.input,"cachedInput":usage.step.cache_read,"cacheWrite":usage.step.cache_write,"output":usage.step.output,"cost":usage.cost}));
        last = Some(usage.clone());
    }
    (total,entries,last)
}

#[derive(Default)]
struct SpawnState { background:bool, ended:bool, task:String, runs:Vec<Value> }
/// Join child-session updates to their spawn call; one call may retry more than one child.
#[derive(Default)]
pub struct GrokSubagentBook { tools:HashMap<String,SpawnState>, order:Vec<String>, child_tool:HashMap<String,String> }
impl GrokSubagentBook {
    fn attach(&mut self, tool_id:&str, child:&Child) -> Option<Value> {
        let state = self.tools.get_mut(tool_id)?;
        let index = state.runs.iter().position(|run|text(run.get("id"))==child.id);
        let mut run = index.map(|index|state.runs[index].clone()).unwrap_or_else(||json!({"id":child.id,"agent":child.agent.as_deref().unwrap_or("agent"),"task":child.task.as_deref().unwrap_or(&state.task),"status":child.status}));
        if let Some(agent) = &child.agent { run["agent"] = json!(agent); }
        if let Some(task) = &child.task { run["task"] = json!(task); } else if text(run.get("task")).is_empty() { run["task"] = json!(state.task); }
        run["status"] = json!(child.status);
        if let Some(model) = &child.model { run["model"] = json!(model); }
        if let Some(count) = child.tool_count { run["toolCount"] = json!(count); }
        if let Some(tokens) = child.tokens { run["tokens"] = json!(tokens); }
        if let Some(duration) = child.duration_ms { run["durationMs"] = json!(duration); }
        if let Some(error) = &child.error { run["error"] = json!(error); }
        if let Some(output) = &child.output { run["output"] = json!(output); }
        if let Some(index) = index { state.runs[index] = run; } else { state.runs.push(run); }
        let pending = state.runs.iter().filter(|run|matches!(text(run.get("status")),"running" | "pending")).cloned().collect::<Vec<_>>();
        let done = state.runs.iter().filter(|run|!matches!(text(run.get("status")),"running" | "pending")).cloned().collect::<Vec<_>>();
        let mut details = json!({});
        if state.background { details["background"] = json!(true); }
        if !pending.is_empty() { details["progress"] = json!(pending); }
        if !done.is_empty() { details["results"] = json!(done); }
        Some(json!({"toolCallId":tool_id,"details":details}))
    }
    pub fn ingest(&mut self, fold:&GrokFold) -> Option<Value> {
        match fold {
            GrokFold::ToolStart { id,name,args,.. } => {
                if name.eq_ignore_ascii_case("spawn_subagent") && !self.tools.contains_key(id) {
                    let task = text(args.get("description")).trim().chars().take(500).collect::<String>();
                    let task = if task.is_empty() { one(text(args.get("prompt")),200) } else { task };
                    self.tools.insert(id.clone(),SpawnState { background:args.get("background").and_then(Value::as_bool)==Some(true)||args.get("run_in_background").and_then(Value::as_bool)==Some(true),ended:false,task,runs:Vec::new() });
                    self.order.push(id.clone());
                }
                None
            }
            GrokFold::ToolEnd { id,.. } => { if let Some(tool)=self.tools.get_mut(id) { tool.ended=true; } None }
            GrokFold::Subagent(child) => {
                let target = if child.phase == ChildPhase::Finished { self.child_tool.get(&child.id).cloned().or_else(||self.target()) } else { self.target() }?;
                self.child_tool.insert(child.id.clone(),target.clone());
                self.attach(&target,child)
            }
            _ => None,
        }
    }
    fn target(&self) -> Option<String> { self.order.iter().rev().find(|id|self.tools.get(*id).is_some_and(|tool|!tool.ended)).or_else(||self.order.last()).cloned() }
}

fn tool_item(id:&str,name:&str,args:&Value,at:i64) -> Value {
    let category = crate::tool_kind::tool_category(name).as_str();
    json!({"kind":"tool","id":format!("t:{id}"),"name":name,"args":crate::chats::stringify_args(args),"status":"running","output":"","truncated":false,"category":category,"summary":crate::chats::tool_summary(args, name),"paths":crate::chats::tool_paths(args),"at":at})
}
/// Fold the stored transcript into UI items. Unfinished tools failed with their session, not with the UI.
pub fn items_from_folds(folds:&[GrokFold]) -> Vec<Value> {
    let mut items = Vec::<Value>::new();
    let mut assistant: Option<usize> = None;
    let mut open = HashMap::<String,usize>::new();
    let mut tool_at = HashMap::<String,usize>::new();
    let mut book = GrokSubagentBook::default();
    let mut render = HashSet::<String>::new();
    let mut n = 0;
    // The turn before is over, so what a background command's end starts is a turn of its own.
    let mut turn_over = false;
    let close = |assistant:&mut Option<usize>,items:&mut [Value]| { if let Some(index)=assistant.take() { items[index]["streaming"]=json!(false);} };
    for fold in folds {
        match fold {
            GrokFold::Usage { turn_ended, .. } => turn_over = *turn_ended,
            GrokFold::User { .. } | GrokFold::Delta { .. } | GrokFold::ToolStart { .. } => turn_over = false,
            _ => {}
        }
        match fold {
            GrokFold::JobEnd { job, at } => { close(&mut assistant,&mut items); n+=1; crate::jobs::apply_job_end(&mut items, job, &format!("n{n}"), turn_over, Some(*at)); }
            // What the agent says next answers Grok, not the prompt before.
            GrokFold::SelfPrompt { .. } => close(&mut assistant,&mut items),
            GrokFold::User {text,at} => { close(&mut assistant,&mut items); n+=1;items.push(json!({"kind":"user","id":format!("u{n}"),"text":text,"at":at})); }
            GrokFold::Delta { thinking,delta,at } => {
                // A stored answer keeps the times it was written at, not the time it is read.
                let index = *assistant.get_or_insert_with(||{n+=1;let index=items.len();items.push(json!({"kind":"assistant","id":format!("a{n}"),"text":"","thinking":"","streaming":true,"at":at}));index});
                items[index]["endedAt"] = json!(at);
                let key = if *thinking { "thinking" } else { "text" };
                let prior = text(items[index].get(key)).to_string();items[index][key]=json!(prior+delta);
            }
            GrokFold::ToolStart{id,name,args,at} => {
                close(&mut assistant,&mut items);book.ingest(fold);
                if crate::render_token::is_html_render_call(name,args) { render.insert(id.clone()); }
                let mut item=tool_item(id,name,args,*at);
                if item["category"]=="agent" && let Some(runs)=crate::subagents::runs_from_args(args) { item["subagents"]=runs; }
                open.insert(id.clone(),items.len());tool_at.insert(id.clone(),items.len());items.push(item);
            }
            GrokFold::Subagent(_) => {
                if let Some(linked) = book.ingest(fold) && let Some(index)=linked.get("toolCallId").and_then(Value::as_str).and_then(|id|tool_at.get(id)).copied() {
                    let prior=items[index].get("subagents").cloned();
                    if let Some(runs)=crate::subagents::runs_from_details(linked["toolCallId"].as_str().unwrap(),&linked["details"],prior.as_ref()) { items[index]["subagents"]=runs; }
                }
            }
            GrokFold::ToolUpdate{id,output} | GrokFold::ToolEnd{id,output,..} => {
                let index = if let Some(index)=open.get(id).copied() {index} else {
                    let GrokFold::ToolEnd{at,..}=fold else{continue};
                    let index=items.len();
                    items.push(tool_item(id,"tool",&json!({}),*at));
                    open.insert(id.clone(),index);tool_at.insert(id.clone(),index);
                    index
                };
                let (output,truncated)=crate::history::bound_text(output,16_000);
                let is_error=matches!(fold,GrokFold::ToolEnd{is_error,..} if *is_error);
                items[index]["output"]=json!(output);items[index]["truncated"]=json!(truncated);
                if let GrokFold::ToolEnd{details,at,..}=fold {
                    if !is_error && matches!(text(items[index].get("category")),"edit" | "write") && let Some(diff)=crate::tool_diff::result_diff_opt(details.as_ref(),&output) {
                        items[index]["diff"]=diff.to_json();items[index]["diffStat"]=json!({"added":diff.added,"removed":diff.removed});
                    }
                    if let Some(job)=details.as_ref().and_then(|details|details.get("backgroundJob")) {
                        let mut job=job.clone();
                        job["startedAt"]=items[index]["at"].clone();
                        items[index]["jobs"]=json!([job]);
                    }
                    if render.remove(id) && let Some(page)=crate::render_token::html_render_ref(details.as_ref().unwrap_or(&Value::Null)) { items[index]["htmlRender"]=page; }
                    items[index]["status"]=json!(if is_error{"error"}else{"done"});items[index]["endedAt"]=json!(*at);
                    book.ingest(fold);
                    if let Some(info)=items[index].get("subagents").cloned() { items[index]["subagents"]=crate::subagents::settle_runs(&info,&output,is_error); }
                    open.remove(id);
                }
            }
            GrokFold::Notice{text,at} => {n+=1;items.push(json!({"kind":"notice","id":format!("n{n}"),"level":"info","text":text,"at":at})); }
            GrokFold::Usage{..} | GrokFold::Context{..} | GrokFold::Todos{..} | GrokFold::Ignore => {}
        }
    }
    for index in open.values().copied().collect::<Vec<_>>() {
        if items[index]["status"]=="running" {
            items[index]["status"]=json!("error");items[index]["endedAt"]=items[index]["at"].clone();
            if let Some(info)=items[index].get("subagents").cloned() {items[index]["subagents"]=crate::subagents::settle_runs(&info,"",true);}
        }
    }
    close(&mut assistant,&mut items);
    items
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn grok_model_calls_keep_mcp_identity_and_pages() {
        let direct=fold_session_update(&json!({"sessionUpdate":"tool_call","toolCallId":"t1","rawInput":{"html":"<p>x</p>"},"_meta":{"x.ai/tool":{"name":"awui__render_html"}}}),1);
        assert!(matches!(direct,GrokFold::ToolStart{ref name,ref args,..}if name=="mcp__awui__render_html"&&args["html"]=="<p>x</p>"));
        let dispatched=fold_session_update(&json!({"sessionUpdate":"tool_call","toolCallId":"t2","rawInput":{"tool_name":"awui-orchestrate__delegate_task","tool_input":{"task":"hi"}},"_meta":{"x.ai/tool":{"name":"use_tool"}}}),1);
        assert!(matches!(dispatched,GrokFold::ToolStart{ref name,ref args,..}if name=="mcp__awui-orchestrate__delegate_task"&&args["task"]=="hi"));
        assert!(matches!(fold_session_update(&json!({"sessionUpdate":"tool_call","toolCallId":"t3","_meta":{"x.ai/tool":{"name":"github__search_repositories"}}}),0),GrokFold::ToolStart{ref name,..}if name=="github__search_repositories"));
        let done=fold_session_update(&json!({"sessionUpdate":"tool_call_update","toolCallId":"t1","status":"completed","content":[{"type":"text","text":"Rendered \"Probe page\" into the chat.\nawui-html-render: {\"id\":\"0123456789abcdef0123456789abcdef\",\"title\":\"Probe page\",\"height\":300}"}]}),2);
        assert!(matches!(&done,GrokFold::ToolEnd{output,details:Some(details),..}if output=="Rendered \"Probe page\" into the chat."&&details["htmlRender"]["height"]==300));
        assert_eq!(items_from_folds(&[direct,done])[0]["htmlRender"]["title"],"Probe page");
    }
    fn line(update:Value)->String {json!({"timestamp":1792245548,"method":"session/update","params":{"update":update}}).to_string()}
    #[test]
    fn diffs_tools_unfinished_calls_and_turn_boundaries() {
        let folds=folds_from_jsonl(&[
            line(json!({"sessionUpdate":"tool_call","toolCallId":"t1","title":"Edit file.txt","rawInput":{"file_path":"file.txt"},"_meta":{"x.ai/tool":{"name":"search_replace"}}})),
            line(json!({"sessionUpdate":"tool_call_update","toolCallId":"t1","status":"completed","content":[{"type":"diff","path":"file.txt","oldText":"a\n","newText":"b\n"}]})),
            line(json!({"sessionUpdate":"tool_call","toolCallId":"t2","rawInput":{"command":"true"},"_meta":{"x.ai/tool":{"name":"bash"}}})),
        ].join("\n"));
        assert!(matches!(&folds[0],GrokFold::ToolStart{at,..}if *at==1792245548*1000));
        let items=items_from_folds(&folds);
        assert_eq!(items[0]["diffStat"],json!({"added":1,"removed":1}));
        assert!(items[0]["diff"]["lines"].as_array().unwrap().iter().any(|line|line["kind"]=="add"&&line["text"]=="b"));
        assert_eq!(items[1]["status"],"error");
        assert!(matches!(fold_session_update(&json!({"sessionUpdate":"turn_completed","usage":{"inputTokens":1,"outputTokens":2}}),0),GrokFold::Usage{turn_ended:true,..}));
    }
    #[test]
    fn cost_usage_and_context_preserve_groks_token_contract() {
        assert_eq!(cost_usd(Some(&json!(100000000))),Some(0.01));
        assert_eq!(cost_usd(Some(&json!(0))),None);
        assert_eq!(context_tokens(StepUsage{input:224866,output:3037,cache_read:176768,cache_write:0,cost:None}),227903);
        assert_eq!(context_tokens(StepUsage{input:10,output:12,cache_read:100,cache_write:2,cost:None}),112);
        let folds=vec![
            GrokFold::Usage{usage:UsageFold{at:1,model:Some("grok-4.7".into()),step:StepUsage{input:10,output:12,cache_read:100,cache_write:2,cost:None},cost:Some(0.01),steps:1},turn_ended:true},
            GrokFold::Usage{usage:UsageFold{at:2,model:None,step:StepUsage{input:4,output:2,cache_read:0,cache_write:0,cost:None},cost:None,steps:1},turn_ended:true},
            fold_session_update(&json!({"sessionUpdate":"usage_update","used":2200,"size":500000}),0),
        ];
        let (total,entries,last)=usage_from_folds(&folds);
        assert_eq!(total.turns,2);assert_eq!(total.cost,None);assert_eq!(entries[0]["cost"],0.01);assert_eq!(last.unwrap().at,2);
        assert!(matches!(&folds[2],GrokFold::Context{used,size}if *used==2200.0&&*size==500000.0));
    }
    #[test]
    fn retries_and_background_finish_join_their_own_spawn_call() {
        let a="11111111-1111-4111-8111-111111111111";
        let b="22222222-2222-4222-8222-222222222222";
        let spawn=|background,description|line(json!({"sessionUpdate":"tool_call","toolCallId":"c1","title":"spawn_subagent","rawInput":{"description":description,"prompt":"Reply with pong","background":background},"_meta":{"x.ai/tool":{"name":"spawn_subagent"}}}));
        let folds=folds_from_jsonl(&[
            spawn(false,"Ping a subagent"),
            line(json!({"sessionUpdate":"subagent_spawned","child_session_id":a,"subagent_type":"general-purpose","description":"Ping a subagent","model":"opencode-go"})),
            line(json!({"sessionUpdate":"subagent_finished","child_session_id":a,"status":"failed","error":"expired key","tool_calls":0,"tokens_used":0,"duration_ms":30})),
            line(json!({"sessionUpdate":"subagent_spawned","child_session_id":b,"subagent_type":"general-purpose","description":"Ping a subagent","model":"opencode-go"})),
            line(json!({"sessionUpdate":"subagent_finished","child_session_id":b,"status":"cancelled","error":"Subagent was cancelled","tool_calls":9,"tokens_used":80,"duration_ms":90})),
            line(json!({"sessionUpdate":"tool_call_update","toolCallId":"c1","status":"failed","content":[{"type":"text","text":"expired key"}]})),
        ].join("\n"));
        let items=items_from_folds(&folds);let runs=items[0]["subagents"]["runs"].as_array().unwrap();
        assert_eq!(runs.len(),2);assert_eq!(runs[0]["status"],"failed");assert_eq!(runs[1]["status"],"stopped");
        assert_eq!(runs[1]["toolCount"],9);assert_eq!(runs[1]["transcript"],true);
        let background=folds_from_jsonl(&[
            spawn(true,"Implement Grok harness"),
            line(json!({"sessionUpdate":"subagent_spawned","child_session_id":a,"subagent_type":"general-purpose","description":"Implement Grok harness","model":"opencode-go"})),
            line(json!({"sessionUpdate":"tool_call_update","toolCallId":"c1","status":"completed","content":[{"type":"text","text":"Subagent started in background."}]})),
        ].join("\n"));
        let midway=items_from_folds(&background);
        assert_eq!(midway[0]["subagents"]["background"],true);assert_eq!(midway[0]["subagents"]["runs"][0]["status"],"running");
        let mut book=GrokSubagentBook::default();for fold in &background{book.ingest(fold);}
        let late=fold_session_update(&json!({"sessionUpdate":"subagent_finished","child_session_id":a,"status":"completed","output":"pong","tool_calls":2,"tokens_used":9,"duration_ms":4}),0);
        let linked=book.ingest(&late).unwrap();
        assert_eq!(linked["toolCallId"],"c1");assert_eq!(linked["details"]["results"][0]["toolCount"],2);
        let done=items_from_folds(&[background.as_slice(),std::slice::from_ref(&late)].concat());
        assert_eq!(done[0]["subagents"]["runs"][0]["status"],"done");assert_eq!(done[0]["subagents"]["runs"][0]["output"],"pong");
        assert!(matches!(fold_session_update(&json!({"sessionUpdate":"subagent_spawned","child_session_id":"../escape"}),0),GrokFold::Ignore));
    }
    #[test]
    fn summaries_and_the_first_prompt_remain_read_only_data() {
        let id="55555555-5555-4555-8555-555555555555";
        let summary=parse_summary(&json!({"info":{"id":id,"cwd":"/work"},"generated_title":" Named ","updated_at":"2026-12-05T10:00:00Z","num_messages":1})).unwrap();
        assert_eq!(summary.generated_title.as_deref(),Some("Named"));
        assert_eq!(summary.cwd,"/work");
        assert!(parse_summary(&json!({"info":{"id":"../escape","cwd":"/work"}})).is_none());
        assert_eq!(first_prompt(&line(json!({"sessionUpdate":"user_message_chunk","content":[{"type":"text","text":"  Fix  this now "}]}))).as_deref(),Some("Fix this now"));
        assert_eq!(epoch_ms(&json!(1792245548)),1792245548000);
        assert!(!folds_from_jsonl(&line(json!({"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"torn"}}))).is_empty());
        assert!(matches!(fold_session_update(&json!({"sessionUpdate":"plan","entries":[{"content":"work","status":"in_progress"}]}),0),GrokFold::Todos{..}));
    }
}
