//! A tool call worded as a sentence the way a person would report the work: "Read src/app.ts",
//! "Searching for quokka in src", "Couldn't run npm test". Running uses the present participle,
//! done the past tense, a failure "Couldn't …". Facts come only from the item or its parsed output;
//! a call that cannot be read shows just its time. This is `src/shared/tool-row.ts`, ported so the
//! native clients word the rows exactly as the web does.

use crate::output_facts::{tool_args, tool_facts};
use crate::turns::ToolItem;
use crate::words::{format_duration, format_span, js_number_to_string, relative_path};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::sync::LazyLock;

/// A call's wording, separate from any client's row layout.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolSentence {
    /// "Read", "Searching for", "Couldn't read".
    pub verb: String,
    /// What it acted on: a path, a pattern, a command, a server.
    pub target: String,
    /// What follows the target: "in src", ": list issues", "(7 steps)".
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rest: Option<String>,
    /// True when the target is code (a path, a pattern, a command) and reads in the mono face.
    pub code: bool,
    /// What is known of the result: ["412 lines"]. Empty when nothing can be said.
    pub facts: Vec<String>,
    /// The first line of the failure, for a call that errored.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// A parsed result tally contains failures, independent of the command's exit status.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failed: Option<bool>,
    /// The whole sentence as plain words, for a name and for the live phase.
    pub text: String,
}

/// A script comment or first code line; the row draws them in different faces.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ScriptPurpose { pub text: String, pub code: bool }

const COMMAND_CUT: usize = 60;
const ERROR_CUT: usize = 140;
const NAMES_SHOWN: usize = 4;
/// Under this a duration says nothing; a quick read's "0.2s" on every row is noise.
pub const TOOK_AFTER_MS: f64 = 1500.0;
/// The orchestration tool names, as the extension registers them.
pub const ORCHESTRATION_TOOLS: [&str; 7] = ["delegate_task", "task_status", "task_cancel", "thread_send", "thread_read", "thread_wait", "list_profiles"];

fn str_arg<'a>(value: Option<&'a Value>) -> Option<&'a str> {
    value.and_then(Value::as_str).map(crate::strings::trim_js).filter(|value| !value.is_empty())
}
fn plural(n: f64, word: &str) -> String { format!("{} {}{}", js_number_to_string(n), word, if n == 1.0 { "" } else { "s" }) }
fn cut(text: &str, cut: usize) -> String {
    if crate::strings::utf16_len(text) > cut { format!("{}…", crate::strings::utf16_slice(text, 0, cut.checked_sub(1).unwrap_or(9))) } else { text.into() }
}

/// `list_issues`, `listIssues`, `list-issues` → "list issues".
pub fn tool_words(name: &str) -> String {
    let mut split = String::new();
    let chars = name.chars().collect::<Vec<_>>();
    for (i, c) in chars.iter().copied().enumerate() {
        if i > 0 && c.is_ascii_uppercase() && chars[i - 1].is_ascii_lowercase() || i > 0 && c.is_ascii_uppercase() && chars[i - 1].is_ascii_digit() { split.push(' '); }
        if c.is_alphanumeric() { split.extend(c.to_lowercase()); } else { split.push(' '); }
    }
    split.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn word_boundary_at(text: &str, at: usize) -> bool {
    let left_is_word = text[..at].chars().next_back().is_some_and(|c| c.is_alphanumeric() || c == '_');
    let right_is_word = at < text.len() && text[at..].chars().next().is_some_and(|c| c.is_alphanumeric() || c == '_');
    left_is_word != right_is_word
}
fn contains_word(text: &str, word: &str) -> bool {
    let lower = text.to_lowercase();
    lower.match_indices(word).any(|(at, _)| word_boundary_at(&lower, at) && word_boundary_at(&lower, at + word.len()))
}
fn contains_any_word(text: &str, words: &[&str]) -> bool { words.iter().any(|word| contains_word(text, word)) }

/// The orchestration tool a call names, plain, as its MCP bridge, or as OpenCode writes it.
pub fn orchestration_tool(name: &str) -> Option<&str> {
    let bare = name.strip_prefix("mcp__awui-orchestrate__").or_else(|| awui_open_code_tool(name, "orchestrate")).unwrap_or(name);
    ORCHESTRATION_TOOLS.contains(&bare).then_some(bare)
}
fn awui_open_code_tool<'a>(name: &'a str, family: &str) -> Option<&'a str> {
    let rest = name.strip_prefix(if family == "render" { "awui-r-" } else { "awui-o-" })?;
    let (id, tool) = rest.split_once('_')?;
    if id.is_empty() || !id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit()) || tool.is_empty() { None } else { Some(tool) }
}
fn mcp_parts(name: &str) -> Option<(&str, &str)> {
    let rest = name.strip_prefix("mcp__")?;
    let (server, tool) = rest.split_once("__")?;
    (!server.is_empty() && !tool.is_empty()).then_some((server, tool))
}

/// Whether the arguments identify awui's own delegation, not a harness's same-named tool.
pub fn awui_delegation(args: &Map<String, Value>) -> bool {
    ["harness", "profile", "brief", "title", "taskId"].iter().any(|key| str_arg(args.get(*key)).is_some())
}
fn delegation_goal(args: &Map<String, Value>) -> Option<String> {
    if awui_delegation(args) { return None; }
    let first = args.get("tasks").and_then(Value::as_array).and_then(|tasks| tasks.iter().find_map(Value::as_object));
    first.and_then(|task| str_arg(task.get("goal"))).or_else(|| first.and_then(|task| str_arg(task.get("context")))).or_else(|| str_arg(args.get("goal"))).map(String::from)
}
fn line_count(output: &str) -> usize {
    let trimmed = output.trim_end_matches('\n');
    if trimmed.is_empty() { 0 } else { trimmed.split('\n').count() }
}

/// The line that says why a call failed, cut to a line a row can carry.
pub fn error_line(output: &str) -> Option<String> {
    let lines = output.split('\n').map(crate::strings::trim_js).filter(|line| !line.is_empty()).collect::<Vec<_>>();
    let error_words = ["error", "errors", "fail", "failed", "failure", "fatal", "exception", "denied", "not found", "no such", "cannot", "can't", "unable", "invalid", "timeout", "timed out", "timedout", "refused", "panic"];
    let mut line = lines.last().copied()?;
    for candidate in lines.iter().rev() {
        if contains_any_word(candidate, &error_words) { line = candidate; break; }
    }
    if !has_three_ascii_letters(line) { return None; }
    Some(cut(line, ERROR_CUT))
}

fn split_trimmed_lines(text: &str) -> Vec<&str> { text.split('\n').map(crate::strings::trim_js).filter(|line| !line.is_empty()).collect() }
/// A command's first useful line, dropping leading comments and the initial `cd` into the project.
pub fn command_line(cmd: &str, cut_at: Option<f64>) -> String {
    let lines = split_trimmed_lines(cmd);
    let line = lines.iter().copied().find(|line| !line.starts_with('#') || line.starts_with("#!")).or_else(|| lines.first().copied()).unwrap_or("");
    let mut line = line;
    loop {
        if !strip_cd_prefix(&mut line) { break; }
    }
    match cut_at { Some(n) if n.is_infinite() => line.into(), Some(n) if n.is_finite() => cut(line, n.max(0.0) as usize), Some(_) => cut(line, COMMAND_CUT), None => cut(line, COMMAND_CUT) }
}
fn strip_cd_prefix(line: &mut &str) -> bool {
    let Some(mut rest) = line.strip_prefix("cd") else { return false; };
    if !rest.starts_with(char::is_whitespace) { return false; }
    rest = rest.trim_start();
    if rest.starts_with('"') {
        let Some(end) = rest[1..].find('"') else { return false; };
        rest = &rest[end + 2..];
    } else if rest.starts_with('\'') {
        let Some(end) = rest[1..].find('\'') else { return false; };
        rest = &rest[end + 2..];
    } else {
        let at = rest.find(char::is_whitespace).unwrap_or(rest.len());
        if at == 0 { return false; }
        rest = &rest[at..];
    }
    let after = rest.trim_start();
    if let Some(after) = after.strip_prefix("&&") { rest = after.trim_start(); *line = rest; true }
    else if let Some(after) = after.strip_prefix(';') { rest = after.trim_start(); *line = rest; true }
    else { false }
}

/// What a script is for: its opening useful comment (`//`, or `#` in Python), else its first line of code.
pub fn script_purpose(source: &str, cut_at: Option<f64>, language: Option<&str>) -> Option<ScriptPurpose> {
    let lines = split_trimmed_lines(source);
    let fit = |text: &str| cut_at.map_or_else(|| cut(text, COMMAND_CUT), |n| if n.is_finite() { cut(text, n.max(0.0) as usize) } else { text.into() });
    if language == Some("py") {
        let said = lines.first().filter(|line| line.starts_with('#') && !line.starts_with("#!")).map(|line| line.trim_start_matches('#').trim_start());
        if let Some(said) = said.filter(|said| has_three_ascii_letters(said)) { return Some(ScriptPurpose { text: fit(said), code: false }); }
        let line = lines.into_iter().find(|line| !line.starts_with('#'))?;
        return Some(ScriptPurpose { text: fit(line), code: true });
    }
    if let Some(first) = lines.first().filter(|line| line.starts_with("//")) {
        let comment = first.trim_start_matches('/').trim_start();
        if !comment.starts_with('@') && has_three_ascii_letters(comment) { return Some(ScriptPurpose { text: fit(comment), code: false }); }
    }
    let line = lines.into_iter().find(|line| !line.starts_with("//") && !line.starts_with("/*") && !line.starts_with('*'))?;
    Some(ScriptPurpose { text: fit(line), code: true })
}
fn has_three_ascii_letters(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.windows(3).any(|window| window.iter().all(u8::is_ascii_alphabetic))
}

/// Whether a call is a script (Pi's codemode): server family, its record, or its replayed name.
pub fn is_script_call(item: &ToolItem) -> bool {
    item.extra.get("toolKind").and_then(Value::as_str).map_or_else(|| item.extra.contains_key("script") || item.name == "codemode", |kind| kind == "script")
}
/// A script's source: arguments as its code, with an older snapshot's `{ "code": … }` support.
pub fn script_source(item: &ToolItem) -> String {
    let parsed = tool_args(&item.args);
    parsed.get("code").and_then(Value::as_str).map_or_else(|| item.args.clone(), String::from)
}
fn script_calls(item: &ToolItem) -> &[Value] { item.extra.get("script").and_then(|script| script.get("calls")).and_then(Value::as_array).map_or(&[], Vec::as_slice) }
fn script_dropped(item: &ToolItem) -> f64 { item.extra.get("script").and_then(|script| script.get("dropped")).and_then(Value::as_f64).unwrap_or(0.0) }
/// "4 calls", and "1 failed" when any did, from the script's own record.
pub fn script_facts(item: &ToolItem) -> Vec<String> {
    let calls = script_calls(item);
    let total = calls.len() as f64 + script_dropped(item);
    if total == 0.0 { return Vec::new(); }
    let failed = calls.iter().filter(|call| call.get("status").and_then(Value::as_str) == Some("error")).count();
    let mut facts = vec![plural(total, "call")];
    if failed > 0 { facts.push(format!("{failed} failed")); }
    facts
}

/// An inner call's family; a page read is told from a web query by its arguments.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CallKind { Read, Edit, Write, Command, Search, Fetch, Websearch, Agents, Step, Other }
impl CallKind {
    pub fn as_str(self) -> &'static str { match self { Self::Read => "read", Self::Edit => "edit", Self::Write => "write", Self::Command => "command", Self::Search => "search", Self::Fetch => "fetch", Self::Websearch => "websearch", Self::Agents => "agents", Self::Step => "step", Self::Other => "other" } }
    fn verb(self) -> &'static str { self.as_str() }
    fn noun(self) -> &'static str { match self { Self::Read | Self::Edit | Self::Write => "file", Self::Command => "command", Self::Search => "pattern", Self::Fetch => "page", Self::Websearch => "query", Self::Agents => "agent", Self::Step => "call", Self::Other => "tool" } }
}
/// A call on an object the harness put in the script's scope (omp's `commit`, `browser`), not a tool.
fn is_step(call: &Value) -> bool { call.get("step").and_then(Value::as_bool) == Some(true) }
fn script_call_kind(call: &Value) -> CallKind {
    if is_step(call) { return CallKind::Step; }
    match call.get("category").and_then(Value::as_str).unwrap_or("") {
        "read" => CallKind::Read, "edit" => CallKind::Edit, "write" => CallKind::Write, "command" => CallKind::Command, "search" => CallKind::Search,
        "web" => {
            let args = tool_args(call.get("args").and_then(Value::as_str).unwrap_or(""));
            if str_arg(args.get("url")).is_some() || args.get("urls").is_some_and(Value::is_array) { CallKind::Fetch } else { CallKind::Websearch }
        },
        "agent" => CallKind::Agents, _ => CallKind::Other,
    }
}

/// Distinct inner-call families in first-seen order.
pub fn script_call_kinds(item: &ToolItem) -> Vec<&'static str> {
    let mut kinds = Vec::new();
    for kind in script_calls(item).iter().map(script_call_kind) {
        if !kinds.contains(&kind) { kinds.push(kind); }
    }
    kinds.into_iter().map(CallKind::as_str).collect()
}
/// An inner call worded exactly as its own row would be. A step is the code it called, whatever its arguments look like.
pub fn script_call_sentence(call: &Value, workspace: &str) -> ToolSentence {
    let sentence = sentence_of(&call_item(call), workspace, false);
    if !is_step(call) { return sentence; }
    let target = call.get("summary").and_then(Value::as_str).unwrap_or("").to_string();
    ToolSentence { text: format!("{} {target}", sentence.verb), target, code: true, ..sentence }
}
fn call_item(call: &Value) -> ToolItem {
    let id = call.get("id").and_then(Value::as_str).unwrap_or("");
    let name = call.get("name").and_then(Value::as_str).unwrap_or("");
    let category = call.get("category").and_then(Value::as_str).unwrap_or("other");
    let mut item = ToolItem::new(id, name, category);
    item.args = call.get("args").and_then(Value::as_str).unwrap_or("{}").into();
    item.status = match call.get("status").and_then(Value::as_str).unwrap_or("") { "running" => "running", "error" => "error", _ => "done" }.into();
    item.output = call.get("error").and_then(Value::as_str).unwrap_or("").into();
    item.summary = call.get("summary").and_then(Value::as_str).unwrap_or("").into();
    item.paths = call.get("paths").and_then(Value::as_array).map(|paths| paths.iter().filter_map(Value::as_str).map(String::from).collect()).unwrap_or_default();
    item
}

fn verb(kind: &str, tense: &str) -> &'static str {
    let words = match kind {
        "read" => ["Reading", "Read", "Couldn't read"], "cwd" => ["Checking", "Checked", "Couldn't check"], "search" => ["Searching for", "Searched for", "Couldn't search for"],
        "edit" => ["Editing", "Edited", "Couldn't edit"], "write" => ["Writing", "Wrote", "Couldn't write"],
        "command" => ["Running", "Ran", "Couldn't run"], "fetch" => ["Fetching", "Fetched", "Couldn't fetch"],
        "websearch" => ["Searching the web for", "Searched the web for", "Couldn't search the web for"],
        "mcp" | "ask" => ["Asking", "Asked", "Couldn't ask"], "skill" => ["Loading skill", "Loaded skill", "Couldn't load skill"], "agents" => ["Running", "Ran", "Couldn't run"],
        "jobwait" => ["Waiting on", "Waited on", "Couldn't wait on"], "joblist" => ["Checking", "Checked", "Couldn't check"],
        "jobstop" => ["Stopping", "Stopped", "Couldn't stop"], "jobstart" => ["Starting", "Started", "Couldn't start"], "plan" => ["Updating", "Updated", "Couldn't update"],
        "todo_create" => ["Adding", "Added", "Couldn't add"], "todo_update" => ["Updating", "Updated", "Couldn't update"],
        "todo_delete" => ["Deleting", "Deleted", "Couldn't delete"], "todo_get" => ["Reading", "Read", "Couldn't read"],
        "todo_list" => ["Listing", "Listed", "Couldn't list"], "todo_clear" => ["Clearing", "Cleared", "Couldn't clear"], "render" => ["Rendering", "Rendered", "Couldn't render"],
        "delegate" => ["Delegating to", "Delegated to", "Couldn't delegate to"], "delegate_goal" => ["Delegating:", "Delegated:", "Couldn't delegate:"],
        "task_status" => ["Checking", "Checked", "Couldn't check"], "task_cancel" => ["Stopping", "Stopped", "Couldn't stop"],
        "thread_send" => ["Messaging", "Messaged", "Couldn't message"], "thread_read" => ["Reading", "Read", "Couldn't read"],
        "thread_wait" => ["Waiting on", "Waited on", "Couldn't wait on"], "list_profiles" => ["Listing", "Listed", "Couldn't list"],
        "script" => ["Running a script", "Ran a script", "Script failed"], "script_goal" => ["Running a script:", "Ran a script:", "Script failed:"],
        "step" => ["Making", "Made", "Couldn't make"],
        _ => ["Using", "Used", "Couldn't use"],
    };
    match tense { "running" => words[0], "done" => words[1], _ => words[2] }
}
fn later_verb(kind: CallKind, tense: &str) -> String {
    let text = verb(kind.verb(), tense).strip_prefix("Couldn't ").unwrap_or(verb(kind.verb(), tense));
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |first| first.to_lowercase().collect::<String>() + chars.as_str())
}

fn call_name(kind: CallKind, target: &str) -> String {
    // "commit.take(**)" is a `commit.take`, "open app http://…" an `open`.
    if kind == CallKind::Step { return target.split(|c: char| c == '(' || c.is_whitespace()).next().unwrap_or(target).into(); }
    let name = if kind == CallKind::Command { target.split_whitespace().next().unwrap_or(target) } else if matches!(kind, CallKind::Read | CallKind::Edit | CallKind::Write) { target.split('/').next_back().unwrap_or(target) } else { target };
    cut(name, COMMAND_CUT)
}
fn name_list(names: &[String]) -> String {
    let mut unique: Vec<(String, usize)> = Vec::new();
    for name in names.iter().filter(|name| !name.is_empty()) {
        if let Some((_, n)) = unique.iter_mut().find(|(seen, _)| seen == name) { *n += 1; } else { unique.push((name.clone(), 1)); }
    }
    let mut shown = Vec::new();
    let mut width = 0;
    for (name, n) in &unique {
        let label = if *n > 1 { format!("{name} ×{n}") } else { name.clone() };
        let cost = crate::strings::utf16_len(&label) + if shown.is_empty() { 0 } else { 2 };
        if shown.len() >= NAMES_SHOWN || (!shown.is_empty() && width + cost > COMMAND_CUT) { break; }
        shown.push(label);
        width += cost;
    }
    format!("{}{}", shown.join(", "), if shown.len() < unique.len() { ", …" } else { "" })
}

/// A script's title from the calls it made: one as its own row, one family as a count with names,
/// several families as ordered counts. Undefined when the script recorded no calls.
pub fn script_summary(item: &ToolItem, workspace: &str) -> Option<ToolSentence> {
    let calls = script_calls(item);
    if calls.is_empty() { return None; }
    let facts = script_facts(item);
    if calls.len() == 1 {
        let mut sentence = script_call_sentence(&calls[0], workspace);
        sentence.facts = facts;
        sentence.error = None;
        sentence.failed = None;
        return Some(sentence);
    }
    let mut groups: Vec<(CallKind, Vec<ToolSentence>)> = Vec::new();
    for call in calls {
        let kind = script_call_kind(call);
        let row = script_call_sentence(call, workspace);
        if let Some((_, rows)) = groups.iter_mut().find(|(seen, _)| *seen == kind) { rows.push(row); } else { groups.push((kind, vec![row])); }
    }
    if groups.len() == 1 {
        let (kind, rows) = &groups[0];
        let text = verb(kind.verb(), &item.status);
        let target = plural(rows.len() as f64, kind.noun());
        let named = name_list(&rows.iter().map(|row| call_name(*kind, &row.target)).collect::<Vec<_>>());
        let rest = (!named.is_empty()).then(|| format!(": {named}"));
        return Some(ToolSentence { verb: text.into(), target: target.clone(), rest: rest.clone(), code: false, facts, error: None, failed: None, text: format!("{text} {target}{}", rest.unwrap_or_default()) });
    }
    let segments = groups.into_iter().enumerate().map(|(i, (kind, rows))| {
        let count = plural(rows.len() as f64, kind.noun());
        let word = if i == 0 { verb(kind.verb(), &item.status) } else { &later_verb(kind, &item.status) };
        format!("{word} {count}")
    }).collect::<Vec<_>>().join(", ");
    Some(ToolSentence { verb: segments.clone(), target: String::new(), rest: None, code: false, facts, error: None, failed: None, text: segments })
}

/// "+12 −3" for an edit, when the diff reports changed lines.
pub fn change_fact(added: f64, removed: f64) -> Option<String> {
    let mut parts = Vec::new();
    if added > 0.0 { parts.push(format!("+{}", js_number_to_string(added))); }
    if removed > 0.0 { parts.push(format!("−{}", js_number_to_string(removed))); }
    (!parts.is_empty()).then(|| parts.join(" "))
}
/// Whether the harness's whole acknowledgment agrees exactly with the diff on screen.
pub fn echoes_diff(output: Option<&str>, added: f64, removed: f64) -> bool {
    let Some(line) = output.map(crate::strings::trim_js) else { return false; };
    if !line.starts_with("Edited ") || line.contains('\n') { return false; }
    let Some(start) = line.rfind(" (+") else { return false; };
    if start <= "Edited".len() { return false; }

    // The echo ends in `(+<added> <-|−<removed>)`; split it on whitespace and compare both numbers.
    let tally = &line[start + 1..];
    if !tally.starts_with("(+") || !tally.ends_with(')') { return false; }
    let numbers = &tally[2..tally.len() - 1];
    let Some((added_text, removed_text)) = numbers.split_once(' ') else { return false; };
    let Some(minor) = removed_text.strip_prefix('-').or_else(|| removed_text.strip_prefix('−')) else { return false; };
    let Some(a) = added_text.parse::<f64>().ok() else { return false; };
    let Some(r) = minor.parse::<f64>().ok() else { return false; };
    a == added && r == removed
}
/// A todo or plan call in any harness's spelling.
pub fn is_plan_call(name: &str, has_plan: bool) -> bool {
    if has_plan { return true; }
    let lower = name.to_ascii_lowercase();
    lower.contains("todo") || lower.contains("exitplanmode") || lower.contains("plan_mode") || lower.split('_').any(|part| part == "plan")
}

fn read_facts(item: &ToolItem) -> Vec<String> {
    let n = line_count(&item.output);
    if n == 0 { Vec::new() } else if item.truncated { vec!["partial".into()] } else { vec![plural(n as f64, "line")] }
}
fn make(kind: &str, target: &str, code: bool, rest: Option<String>, facts: Vec<String>, item: &ToolItem, parsed: &crate::output_facts::ToolFacts) -> ToolSentence {
    let known = if !parsed.facts.is_empty() { parsed.facts.clone() } else if item.status == "error" { facts.into_iter().filter(|fact| fact.starts_with("exit ")).collect() } else { facts };
    let error = parsed.error.clone().or_else(|| (item.status == "error").then(|| error_line(&item.output)).flatten());
    let verb = verb(kind, &item.status);
    let tail = rest.as_deref().map_or_else(String::new, |rest| if rest.starts_with(':') { rest.into() } else { format!(" {rest}") });
    ToolSentence { verb: verb.into(), target: target.into(), rest, code, facts: known, error, failed: parsed.failed, text: format!("{verb}{}{tail}", if target.is_empty() { "".into() } else { format!(" {target}") }) }
}
fn extra_tools<'a>(item: &'a ToolItem, key: &str) -> &'a [Value] { item.extra.get(key).and_then(Value::as_array).map_or(&[], Vec::as_slice) }
fn todo_count(args: &Map<String, Value>) -> Option<(usize, usize)> {
    let todos = args.get("todos")?.as_array()?.iter().filter_map(Value::as_object).collect::<Vec<_>>();
    let done = todos.iter().filter(|todo| todo.get("status").map_or("", |value| match value { Value::String(v) => v.as_str(), _ => "" }).contains("done") || todo.get("status").and_then(Value::as_str).is_some_and(|status| status.contains("complete"))).count();
    Some((done, todos.len()))
}

/// A call as a sentence. `workspace` makes paths project-relative; output-facts wins over basic counts.
pub fn tool_sentence(item: &ToolItem, workspace: &str) -> ToolSentence { sentence_of(item, workspace, true) }

fn sentence_of(item: &ToolItem, workspace: &str, script: bool) -> ToolSentence {
    let parsed = tool_facts(item);
    let args = tool_args(&item.args);
    let settled = item.status != "running";
    let path = item.paths.first().cloned().or_else(|| str_arg(args.get("path")).map(String::from)).or_else(|| str_arg(args.get("file_path")).map(String::from));
    let rel = |path: &str| relative_path(path, workspace).into_owned();
    let named = &item.name;
    if named.eq_ignore_ascii_case("delegate_task") || named.eq_ignore_ascii_case("delegatetask") {
        if let Some(goal) = delegation_goal(&args) { return make("delegate_goal", &command_line(&goal, Some(50.0)), false, None, Vec::new(), item, &parsed); }
    }
    if let Some(subagents) = item.extra.get("subagents").filter(|value| !value.is_null()) {
        let runs = subagents.get("runs").and_then(Value::as_array).map_or(&[][..], Vec::as_slice);
        let names = runs.iter().filter_map(|run| run.get("agent").and_then(Value::as_str)).filter(|agent| !agent.is_empty()).fold(Vec::<String>::new(), |mut names, agent| { if !names.iter().any(|name| name == agent) && names.len() < 3 { names.push(agent.into()); } names });
        let counts = ["done", "failed", "running"].into_iter().filter_map(|status| {
            let n = runs.iter().filter(|run| run.get("status").and_then(Value::as_str) == Some(status)).count();
            (n > 0).then(|| format!("{n} {status}"))
        }).collect::<Vec<_>>();
        return make("agents", &plural(runs.len() as f64, "agent"), false, (!names.is_empty()).then(|| format!(": {}", names.join(", "))), counts, item, &parsed);
    }
    if let Some(render) = &item.html_render { return make("render", &render.title, false, None, Vec::new(), item, &parsed); }
    if script && is_script_call(item) {
        // What the agent called it (omp's title), else the calls it made, else what it was for.
        let said = |key: &str| item.extra.get("script").and_then(|script| script.get(key)).and_then(Value::as_str).filter(|text| !text.is_empty());
        let titled = said("title").map(|title| make("script_goal", title, false, None, Vec::new(), item, &parsed));
        let sentence = titled.or_else(|| script_summary(item, workspace)).unwrap_or_else(|| script_purpose(&script_source(item), None, said("language")).map_or_else(|| make("script", "", false, None, Vec::new(), item, &parsed), |purpose| make("script_goal", &purpose.text, purpose.code, None, Vec::new(), item, &parsed)));
        return ToolSentence { failed: None, facts: script_facts(item), ..sentence };
    }
    let jobs = extra_tools(item, "jobs");
    let tool_kind = item.extra.get("toolKind").and_then(Value::as_str);
    let job_row = tool_kind.map_or_else(|| !jobs.is_empty() && item.category != "command", |kind| kind == "job");
    if job_row {
        let one = (jobs.len() == 1).then(|| &jobs[0]);
        let job_id = one.and_then(|job| job.get("id").and_then(Value::as_str)).map_or_else(|| plural(jobs.len() as f64, "job"), String::from);
        let why = one.and_then(|job| job.get("title").and_then(Value::as_str)).map(|title| format!(": {title}"));
        let finished = jobs.iter().filter(|job| job.get("status").and_then(Value::as_str) != Some("running")).count();
        let counts = if settled && jobs.len() > 1 && finished > 0 { vec![format!("{finished} of {} finished", jobs.len())] } else { Vec::new() };
        if named.eq_ignore_ascii_case("wait") || named.eq_ignore_ascii_case("await") { return make("jobwait", &job_id, one.is_some(), why, counts, item, &parsed); }
        if named.to_ascii_lowercase().contains("stop") || named.to_ascii_lowercase().contains("kill") || str_arg(args.get("action")) == Some("stop") { return make("jobstop", &job_id, one.is_some(), why, Vec::new(), item, &parsed); }
        if str_arg(args.get("action")) == Some("spawn") && let Some(one) = one {
            let target = one.get("title").and_then(Value::as_str).or_else(|| one.get("label").and_then(Value::as_str)).unwrap_or("");
            return make("jobstart", target, false, Some("in the background".into()), vec![one.get("id").and_then(Value::as_str).unwrap_or("").into()], item, &parsed);
        }
        return make("joblist", if jobs.len() == 1 { &job_id } else { "background jobs" }, one.is_some(), why, if !counts.is_empty() { counts } else if jobs.len() > 1 { vec![plural(jobs.len() as f64, "job")] } else { Vec::new() }, item, &parsed);
    }
    if let Some(orchestration) = orchestration_tool(named) {
        let id = str_arg(args.get("taskId"));
        let ids = args.get("taskIds").and_then(Value::as_array).map(|values| values.iter().filter_map(Value::as_str).collect::<Vec<_>>()).unwrap_or_default();
        return match orchestration {
            "delegate_task" => {
                let to = str_arg(args.get("harness")).or_else(|| str_arg(args.get("profile"))).unwrap_or("another agent");
                let title = str_arg(args.get("title")).map(String::from).or_else(|| str_arg(args.get("brief")).and_then(|brief| brief.split('\n').next()).map(String::from)).unwrap_or_default();
                make("delegate", to, false, (!title.is_empty()).then(|| format!(": {}", command_line(&title, Some(50.0)))), Vec::new(), item, &parsed)
            }
            "thread_wait" => make("thread_wait", &if ids.len() > 1 { plural(ids.len() as f64, "task") } else if let Some(id) = ids.first() { format!("task {id}") } else { "a task".into() }, false, None, Vec::new(), item, &parsed),
            "list_profiles" => make("list_profiles", "the agents", false, None, Vec::new(), item, &parsed),
            other => {
                let (kind, empty) = match other { "task_status" => ("task_status", "its tasks"), "thread_read" => ("thread_read", "a task"), "thread_send" => ("thread_send", "a task"), _ => ("task_cancel", "a task") };
                make(kind, &id.map_or_else(|| empty.into(), |id| format!("task {id}")), false, None, Vec::new(), item, &parsed)
            }
        };
    }
    if let Some((server, tool)) = mcp_parts(named) { return make("mcp", server, false, Some(format!(": {}", tool_words(tool))), Vec::new(), item, &parsed); }
    let todo_action = tool_kind.map_or_else(|| named.to_ascii_lowercase().contains("todo"), |kind| kind == "todo").then(|| str_arg(args.get("action"))).flatten().filter(|action| ["create", "update", "list", "get", "delete", "clear"].contains(action));
    if let Some(action) = todo_action {
        match action {
            "list" | "clear" => return make(if action == "list" { "todo_list" } else { "todo_clear" }, "the todos", false, None, Vec::new(), item, &parsed),
            "create" => {
                let batch = args.get("tasks").and_then(Value::as_array).map_or(0, |tasks| tasks.iter().filter(|task| task.is_object()).count());
                if batch > 0 { return make("todo_create", &plural(batch as f64, "todo"), false, None, Vec::new(), item, &parsed); }
                let subject = str_arg(args.get("subject"));
                return make("todo_create", "a todo", false, subject.map(|subject| format!(": {subject}")), Vec::new(), item, &parsed);
            }
            _ => {
                let id = args.get("id").and_then(Value::as_f64).map_or_else(String::new, |id| format!("#{}", js_number_to_string(id)));
                let status = (action == "update").then(|| str_arg(args.get("status")).map(|status| format!("to {}", status.replace('_', " ")))).flatten();
                return make(match action { "update" => "todo_update", "delete" => "todo_delete", _ => "todo_get" }, if id.is_empty() { "a todo" } else { &id }, false, status, Vec::new(), item, &parsed);
            }
        }
    }
    let plan_row = tool_kind.map_or_else(|| is_plan_call(named, item.plan.is_some()), |kind| kind == "plan" || kind == "todo");
    if plan_row {
        let todos = todo_count(&args);
        return make("plan", "the plan", false, todos.map(|(_, total)| format!("({})", plural(total as f64, "step"))), todos.filter(|(_, total)| *total > 0).map_or_else(Vec::new, |(done, total)| vec![format!("{done} of {total} done")]), item, &parsed);
    }
    if tool_kind.map_or_else(|| (named == "ask" || named == "clarify") && item.category == "other", |kind| kind == "ask") { return make("ask", "a question", false, None, Vec::new(), item, &parsed); }
    if tool_kind == Some("cwd") { return make("cwd", "the working directory", false, None, Vec::new(), item, &parsed); }
    match item.category.as_str() {
        "read" => {
            // A named module is not a file read: its instructions are its body.
            let skill = named == "skill" || named == "load_skill" || named == "skill_view";
            if skill {
                let name = str_arg(args.get("name")).unwrap_or(&item.summary);
                let rest = path.as_deref().map(rel).map(|path| format!("({path})"));
                make(if named == "skill_view" { "read" } else { "skill" }, name, false, rest, Vec::new(), item, &parsed)
            } else {
                make("read", path.as_deref().map(rel).unwrap_or_else(|| item.summary.clone()).as_str(), true, None, if settled { read_facts(item) } else { Vec::new() }, item, &parsed)
            }
        },
        "edit" | "write" => {
            let stat = item.diff_stat.as_ref().map(|stat| (stat.added, stat.removed)).or_else(|| item.diff.as_ref().map(|diff| (diff.added, diff.removed)));
            let change = stat.and_then(|(added, removed)| change_fact(added, removed));
            let facts = if item.category == "write" { stat.filter(|(added, _)| *added > 0.0).map_or_else(Vec::new, |(added, _)| vec![format!("+{}", js_number_to_string(added))]) } else { change.map_or_else(Vec::new, |fact| vec![fact]) };
            make(&item.category, path.as_deref().map(rel).unwrap_or_else(|| item.summary.clone()).as_str(), true, None, if settled { facts } else { Vec::new() }, item, &parsed)
        }
        "command" => {
            let cmd = ["command", "cmd", "script", "code", "input"].iter().find_map(|key| str_arg(args.get(*key))).map_or_else(|| if item.summary.is_empty() { tool_words(named) } else { item.summary.clone() }, String::from);
            let n = line_count(&item.output);
            let exit = item.extra.get("exitCode").and_then(Value::as_f64).filter(|code| item.status == "error" || *code != 0.0).map_or_else(Vec::new, |code| vec![format!("exit {}", js_number_to_string(code))]);
            if let Some(job) = jobs.first() {
                let fact = if settled { vec![format!("in background · {}", job.get("id").and_then(Value::as_str).unwrap_or(""))] } else { Vec::new() };
                return make("command", &command_line(&cmd, None), true, None, fact, item, &parsed);
            }
            make("command", &command_line(&cmd, None), true, None, if settled { if !exit.is_empty() { exit } else { vec![if n > 0 { plural(n as f64, "line") } else { "no output".into() }] } } else { Vec::new() }, item, &parsed)
        }
        "search" => {
            let pattern = ["pattern", "query", "regex", "glob", "name", "q"].iter().find_map(|key| str_arg(args.get(*key))).map_or_else(|| item.summary.clone(), String::from);
            let dir = ["path", "directory", "dir"].iter().find_map(|key| str_arg(args.get(*key))).map_or_else(|| item.paths.first().cloned(), |dir| Some(dir.into()));
            let where_ = dir.filter(|dir| rel(dir) != "." && dir != workspace).map(|dir| format!("in {}", rel(&dir)));
            let n = line_count(&item.output);
            let facts = if !settled { Vec::new() } else if n == 0 { vec!["no results".into()] } else if item.truncated { Vec::new() } else { vec![plural(n as f64, "result")] };
            make("search", &pattern, true, where_, facts, item, &parsed)
        }
        "web" => {
            let url = str_arg(args.get("url")).or_else(|| args.get("urls").and_then(Value::as_array).and_then(|urls| urls.first()).and_then(|url| str_arg(Some(url))));
            if let Some(url) = url { return make("fetch", &host_and_path(url), true, None, Vec::new(), item, &parsed); }
            let query = str_arg(args.get("query")).or_else(|| str_arg(args.get("q"))).or_else(|| args.get("queries").and_then(Value::as_array).and_then(|queries| queries.first()).and_then(|query| str_arg(Some(query)))).unwrap_or(&item.summary);
            make("websearch", query, false, None, Vec::new(), item, &parsed)
        }
        "agent" => make("agents", &if item.summary.is_empty() { tool_words(named) } else { item.summary.clone() }, false, None, Vec::new(), item, &parsed),
        _ => make("other", &tool_words(named), false, None, Vec::new(), item, &parsed),
    }
}
fn host_and_path(url: &str) -> String {
    let url = url.split_once("://").filter(|(scheme, _)| {
        let mut chars = scheme.chars();
        chars.next().is_some_and(|c| c.is_ascii_alphabetic()) && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '.' | '-'))
    }).map_or(url, |(_, rest)| rest);
    let url = url.split(['?', '#']).next().unwrap_or(url);
    url.trim_end_matches('/').into()
}

/// A call's time as a row shows it: milliseconds under a second, tenths under ten seconds, then the fold's duration.
pub fn call_time(ms: f64) -> String {
    if ms < 1000.0 { format!("{}ms", crate::words::js_round(ms.max(0.0))) } else { format_span(ms) }
}
/// A running or settled call's duration, or nothing under the shared threshold. `now` is only needed when running.
pub fn call_duration(item: &ToolItem, now: f64) -> Option<String> {
    let at = item.at?;
    let running = item.status == "running";
    let ms = if running { (now - at).max(0.0) } else { item.ended_at? - at };
    if ms < TOOK_AFTER_MS { None } else { Some(if running { format_duration(ms) } else { call_time(ms) }) }
}

static JOB_END: LazyLock<regex::Regex> = LazyLock::new(|| {
    regex::Regex::new(r#"(?s)^(Background command|Background agent|Agent|Monitor) "(.+)" (completed|finished|stream ended|failed|was stopped)\b(.*)$"#).expect("a fixed pattern")
});
static JOB_EXIT: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"\s*(?:\(exit code ([0-9]+)\)|with exit code ([0-9]+))").expect("a fixed pattern"));

/// A background task's end as a call's sentence, and whether the task was an agent (`tool-row.ts` `jobEndSentence`).
/// `None` for any other notice, which keeps its own words.
pub fn job_end(line: &str) -> Option<(ToolSentence, bool)> {
    let found = JOB_END.captures(line.trim())?;
    let (target, how, tail) = (&found[2], &found[3], &found[4]);
    let failed = how == "failed";
    let verb = if failed { "Failed" } else if how == "was stopped" { "Stopped" } else { "Finished" };
    let exit = JOB_EXIT.captures(tail).and_then(|exit| exit.get(1).or(exit.get(2)).map(|code| code.as_str().to_string()));
    let said = JOB_EXIT.replace(tail, "").trim().to_string();
    let error = said.strip_prefix(':').map(|reason| reason.trim().to_string());
    let mut facts = vec!["in background".to_string()];
    facts.extend(exit.filter(|code| code != "0").map(|code| format!("exit {code}")));
    let sentence = ToolSentence {
        verb: verb.into(),
        target: target.into(),
        rest: Some(said).filter(|said| !said.is_empty() && error.is_none()),
        code: false,
        facts,
        error,
        failed: failed.then_some(true),
        text: format!("{verb} {target}"),
    };
    Some((sentence, found[1].to_lowercase().contains("agent")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    const WS: &str = "/home/me/proj";
    fn tool(name: &str, category: &str) -> ToolItem { ToolItem::new("t", name, category) }
    #[test]
    fn words_names_commands_and_paths() {
        assert_eq!(tool_words("list_issues"), "list issues");
        assert_eq!(tool_words("resolve-library-id"), "resolve library id");
        assert_eq!(tool_words("getPullRequest"), "get pull request");
        assert_eq!(command_line("cd /home/me/app && git status", None), "git status");
        assert_eq!(command_line("cd \"/tmp/a b\"; cd src && ls", None), "ls");
        assert_eq!(command_line("# note\nls", None), "ls");
        let read = ToolItem { paths: vec!["/etc/hosts".into()], ..tool("read", "read") };
        assert_eq!(tool_sentence(&read, WS).target, "/etc/hosts");
    }
    #[test]
    fn words_three_states_and_basic_counts() {
        let mut read = ToolItem { paths: vec![format!("{WS}/src/app.ts")], output: "a\nb\nc\n".into(), ..tool("read", "read") };
        assert_eq!(tool_sentence(&read, WS).text, "Read src/app.ts");
        assert_eq!(tool_sentence(&read, WS).facts, ["3 lines"]);
        read.status = "running".into();
        assert_eq!(tool_sentence(&read, WS).text, "Reading src/app.ts");
        read.status = "error".into();
        read.output = "ENOENT: no such file\nmore".into();
        assert_eq!(tool_sentence(&read, WS).text, "Couldn't read src/app.ts");
        assert_eq!(tool_sentence(&read, WS).error.as_deref(), Some("ENOENT: no such file"));
        assert_eq!(tool_sentence(&read, WS).facts, Vec::<String>::new());
    }
    #[test]
    fn words_the_working_directory_query() {
        let mut cwd = tool("working_directory", "other");
        cwd.extra.insert("toolKind".into(), "cwd".into());
        assert_eq!(tool_sentence(&cwd, WS).text, "Checked the working directory");
    }
    #[test]
    fn edits_commands_and_test_output() {
        let mut edit = ToolItem { paths: vec![format!("{WS}/src/app.ts")], ..tool("edit", "edit") };
        edit.diff_stat = Some(crate::turns::ChangeLines { added: 12.0, removed: 3.0, extra: Map::new() });
        assert_eq!(tool_sentence(&edit, WS).facts, ["+12 −3"]);
        assert!(echoes_diff(Some("Edited src/app.ts (+12 -3)"), 12.0, 3.0));
        assert!(!echoes_diff(Some("Wrote src/app.ts (+12 -3)"), 12.0, 3.0));
        let mut bash = tool("bash", "command");
        bash.args = json!({"command":"npm test"}).to_string();
        bash.output = "a\nb".into();
        assert_eq!(tool_sentence(&bash, WS).text, "Ran npm test");
        assert_eq!(tool_sentence(&bash, WS).facts, ["2 lines"]);
        bash.output = " Tests  1 failed | 1 passed (2)".into();
        bash.extra.insert("exitCode".into(), 1.into());
        assert_eq!(tool_sentence(&bash, WS).facts, ["1 passed", "1 failed"]);
    }
    #[test]
    fn words_agents_plans_delegations_and_job_calls() {
        let agents = ToolItem { extra: Map::from_iter([("subagents".into(), json!({"runs":[
            {"id":"1","agent":"scout","task":"a","status":"done"}, {"id":"2","agent":"worker","task":"b","status":"running"}
        ]}))]), ..tool("subagent", "agent") };
        assert_eq!(tool_sentence(&agents, WS).text, "Ran 2 agents: scout, worker");
        let null_agents = ToolItem { extra: Map::from_iter([("subagents".into(), serde_json::Value::Null)]), paths: vec!["src/app.ts".into()], ..tool("read", "read") };
        assert_eq!(tool_sentence(&null_agents, WS).text, "Read src/app.ts");
        assert_eq!(tool_sentence(&agents, WS).facts, ["1 done", "1 running"]);
        let mut plan = tool("TodoWrite", "other");
        plan.args = json!({"todos":[{"content":"a","status":"completed"},{"content":"b","status":"pending"}]}).to_string();
        assert_eq!(tool_sentence(&plan, WS).text, "Updated the plan (2 steps)");
        let mut delegated = tool("delegate_task", "other");
        delegated.args = json!({"harness":"pi","brief":"x","title":"Review"}).to_string();
        assert_eq!(tool_sentence(&delegated, WS).text, "Delegated to pi: Review");
        let mut wait = tool("wait", "other");
        wait.extra.insert("jobs".into(), json!([{"id":"bg_1","kind":"shell","status":"running","label":"npm test","title":"Run tests"}]));
        assert_eq!(tool_sentence(&wait, WS).text, "Waited on bg_1: Run tests");
    }
    #[test]
    fn folds_script_calls_into_counts_and_names() {
        let mut script = tool("codemode", "other");
        script.args = "// Find the order\nawait tools.read()".into();
        script.extra.insert("toolKind".into(), "script".into());
        let mut script = script;
        script.extra.insert("script".into(), json!({"calls":[{"id":"1","name":"bash","category":"command","args":"{\"command\":\"grep a\"}","summary":"","paths":[],"status":"done"},{"id":"2","name":"bash","category":"command","args":"{\"command\":\"cat b\"}","summary":"","paths":[],"status":"done"}]}));
        assert_eq!(tool_sentence(&script, WS).text, "Ran 2 commands: grep, cat");
        assert_eq!(tool_sentence(&script, WS).facts, ["2 calls"]);
        script.extra.insert("script".into(), json!({"calls":[],"dropped":3}));
        assert_eq!(tool_sentence(&script, WS).text, "Ran a script: Find the order");
        assert_eq!(script_call_kinds(&script), Vec::<String>::new());
    }
    #[test]
    fn limits_errors_and_hides_quick_times() {
        assert_eq!(error_line("0\n"), None);
        assert_eq!(error_line("compiling...\nsegmentation fault").as_deref(), Some("segmentation fault"));
        assert_eq!(call_time(760.0), "760ms");
        assert_eq!(call_time(1200.0), "1.2s");
        let item = ToolItem { at: Some(1000.0), ended_at: Some(2700.0), ..tool("bash", "command") };
        assert_eq!(call_duration(&item, 5000.0).as_deref(), Some("1.7s"));
        let item = ToolItem { at: Some(1000.0), status: "running".into(), ..tool("bash", "command") };
        assert_eq!(call_duration(&item, 2499.0), None, "a running call hides its first 1499ms");
    assert_eq!(call_duration(&item, 5000.0).as_deref(), Some("4s"));
    }
    #[test]
    fn a_background_tasks_end_reads_as_a_call() {
        // The same cases the web's `jobEndSentence` answers.
        let cases: Vec<Value> = serde_json::from_str(include_str!("../../../tests/fixtures/job-ends.json")).unwrap();
        for case in cases {
            let line = case["line"].as_str().unwrap();
            match job_end(line) {
                None => assert!(case["sentence"].is_null(), "{line}"),
                Some((sentence, agent)) => {
                    assert_eq!(serde_json::to_value(sentence).unwrap(), case["sentence"], "{line}");
                    assert_eq!(agent, case["agent"], "{line}");
                }
            }
        }
    }
}
