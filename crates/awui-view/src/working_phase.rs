//! `src/web/working-phase.ts`: a running turn's honest phase, and the hold that keeps a burst of calls from flickering.
//! Waiting on a person wins over every running call. The running-call sentence mirrors `toolSentence`'s running branch;
//! completed-call result facts and failure wording belong to a tool-row port, not to this phase.

use crate::turns::{is_plan_call, says_something, ChatItem, ToolItem, Turn};
use serde_json::Value;

/// A new phase waits this long after the last one so short calls do not flicker through the label.
pub const PHASE_HOLD_MS: f64 = 600.0;

/// Whether any request in the turn's work has not been answered, including work after the answer.
pub fn waiting_on_you(turn: &Turn) -> bool {
    turn.process.iter().chain(&turn.work_after).any(|item| matches!(item, ChatItem::Request(request) if request.outcome.is_none()))
}

/// What the run is doing now, as its own items say it: a request, a running call, a streaming thought or answer, else "Working".
/// What the run is doing now, as its own items say it: a request, a running call, a streaming thought or answer, else "Working".
pub fn working_phase(turn: &Turn, workspace: &str) -> String {
    if waiting_on_you(turn) { return "Waiting for you".into(); }
    // A settled turn's streaming answer remains in `answer`; phase selection still sees it, just as it saw it live.
    for item in turn.process.iter().chain(&turn.work_after).rev() {
        if let ChatItem::Tool(item) = item {
            if item.status == "running" { return tool_sentence(item, workspace); }
        }
    }
    for item in turn.process.iter().chain(&turn.work_after).rev() {
        let ChatItem::Assistant(item) = item else { continue; };
        if !item.streaming { continue; }
        if says_something(&item.text) { return "Writing".into(); }
        if !item.thinking.trim().is_empty() { return "Thinking".into(); }
    }
    if let Some(answer) = &turn.answer {
        if answer.streaming && says_something(&answer.text) { return "Writing".into(); }
        if answer.streaming && !answer.thinking.trim().is_empty() { return "Thinking".into(); }
    }
    "Working".into()
}

/// The part of a phase's minimum display time still left. A zero change time means the first phase is immediate.
pub fn phase_delay(last_change: f64, now: f64, hold_ms: f64) -> f64 {
    if last_change == 0.0 { 0.0 } else { (last_change + hold_ms - now).max(0.0) }
}

fn string(value: Option<&Value>) -> Option<&str> {
    match value {
        Some(Value::String(value)) if !value.trim().is_empty() => Some(value.trim()),
        _ => None,
    }
}

fn string_value(value: Option<&Value>) -> Option<String> { string(value).map(ToOwned::to_owned) }
fn plural(n: usize, word: &str) -> String { format!("{n} {word}{}", if n == 1 { "" } else { "s" }) }

fn as_object(value: &Value) -> Option<&serde_json::Map<String, Value>> { value.as_object() }
fn script_kind(call: &Value, detail: bool) -> &'static str {
    match string(call.get("category")).unwrap_or("other") {
        "read" => "read", "edit" => "edit", "write" => "write", "command" => "command", "search" => "search", "agent" => "agent",
        "web" if detail && (string(call.get("args")).and_then(|args| serde_json::from_str::<Value>(args).ok()).is_some_and(|args| string(args.get("url")).is_some() || args.get("urls").is_some())) => "fetch",
        "web" => "websearch",
        _ => "other",
    }
}
fn script_noun(kind: &str) -> &'static str {
    match kind { "read" | "edit" | "write" => "file", "command" => "command", "search" => "pattern", "fetch" => "page", "websearch" => "query", "agent" => "agent", _ => "tool" }
}
fn tool_args(item: &ToolItem) -> serde_json::Map<String, Value> {
    match serde_json::from_str::<Value>(&item.args).unwrap_or(Value::Null) {
        Value::Object(args) => args,
        _ => serde_json::Map::new(),
    }
}

fn tool_words(name: &str) -> String {
    let mut spaced = String::new();
    let mut previous = None;
    for c in name.chars() {
        if c.is_ascii_uppercase() && previous.is_some_and(|p: char| p.is_ascii_lowercase() || p.is_ascii_digit()) { spaced.push(' '); }
        spaced.push(c);
        previous = Some(c);
    }
    spaced.split(|c: char| matches!(c, '_' | '-' | '.' | ' ' | '\t' | '\n' | '\r')).filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" ").to_lowercase()
}

fn command_line(command: &str, cut: usize) -> String {
    let lines: Vec<&str> = command.split('\n').map(str::trim).filter(|line| !line.is_empty()).collect();
    let line = lines.iter().copied().find(|line| !line.starts_with('#') || line.starts_with("#!")).or(lines.first().copied()).unwrap_or("");
    let mut without_cd = line;
    loop {
        let Some(rest) = without_cd.strip_prefix("cd") else { break; };
        if !rest.starts_with(char::is_whitespace) { break; }
        let rest = rest.trim_start();
        let mut quoted = false;
        let mut quote = '\0';
        let mut end = 0;
        for (i, c) in rest.char_indices() {
            if quoted {
                if c == quote { quoted = false; }
                end = i + c.len_utf8();
                continue;
            }
            if matches!(c, '\'' | '"') { quoted = true; quote = c; end = i + c.len_utf8(); }
            else if c.is_whitespace() { break; }
            else { end = i + c.len_utf8(); }
        }
        let after = rest[end..].trim_start();
        let Some(next) = after.strip_prefix("&&").or_else(|| after.strip_prefix(';')) else { break; };
        without_cd = next.trim_start();
    }
    truncate(without_cd, cut)
}

fn truncate(text: &str, max_utf16: usize) -> String {
    if text.encode_utf16().count() <= max_utf16 { return text.into(); }
    let mut units = 0;
    let mut at = 0;
    for (i, c) in text.char_indices() {
        if units + c.len_utf16() > max_utf16 - 1 { break; }
        units += c.len_utf16();
        at = i + c.len_utf8();
    }
    format!("{}…", &text[..at])
}

fn make(kind: &str, target: String, rest: Option<String>) -> String {
    let verb = match kind {
        "read" => "Reading", "search" => "Searching for", "edit" => "Editing", "write" => "Writing", "command" => "Running",
        "fetch" => "Fetching", "websearch" => "Searching the web for", "mcp" | "ask" => "Asking", "agents" => "Running",
        "jobwait" | "thread_wait" => "Waiting on", "joblist" | "task_status" => "Checking", "jobstop" | "task_cancel" => "Stopping",
        "jobstart" => "Starting", "plan" => "Updating", "todo_create" => "Adding", "todo_update" => "Updating", "todo_delete" => "Deleting",
        "todo_get" => "Reading", "todo_list" => "Listing", "todo_clear" => "Clearing", "render" => "Rendering", "delegate" => "Delegating to",
        "delegate_goal" => "Delegating:", "thread_send" => "Messaging", "thread_read" => "Reading", "list_profiles" => "Listing",
        "script" => "Running a script", "script_goal" => "Running a script:", _ => "Using",
    };
    format!("{verb}{}{target}{}", if target.is_empty() { "" } else { " " }, rest.map(|rest| if rest.starts_with(':') { rest } else { format!(" {rest}") }).unwrap_or_default())
}

/// The phase's one needed `ToolSentence` field. It still follows all call-family selection, not just the category fallback.
fn tool_sentence(item: &ToolItem, workspace: &str) -> String {
    let args = tool_args(item);
    let get = |key: &str| string(args.get(key));
    let path = item.paths.first().map(String::as_str).or_else(|| get("path")).or_else(|| get("file_path"));
    let field = |name: &str| item.extra.get(name);
    let relative = |path: &str| crate::words::relative_path(path, workspace).into_owned();
    let name = item.name.to_ascii_lowercase();
    let known_tools = ["delegate_task", "task_status", "task_cancel", "thread_send", "thread_read", "thread_wait", "list_profiles"];
    let orchestration = item.name.strip_prefix("mcp__awui-orchestrate__").unwrap_or(&item.name);
    let delegate = if name == "delegate_task" || name == "delegatetask" {
        if ["harness", "profile", "brief", "title", "taskId"].iter().any(|key| string(args.get(*key)).is_some()) { None }
        else {
            let first = args.get("tasks").and_then(Value::as_array).and_then(|tasks| tasks.first()).and_then(Value::as_object);
            string_value(first.and_then(|task| task.get("goal")).or_else(|| first.and_then(|task| task.get("context"))).or_else(|| args.get("goal")))
        }
    } else { None };
    if let Some(goal) = delegate { return make("delegate_goal", command_line(&goal, 50), None); }
    if let Some(runs) = field("subagents").and_then(|s| s.get("runs")).and_then(Value::as_array) {
        let mut agents: Vec<&str> = Vec::new();
        for agent in runs.iter().filter_map(|run| string(run.get("agent"))) {
            if !agents.contains(&agent) { agents.push(agent); }
        }
        let rest = (!agents.is_empty()).then(|| format!(": {}", agents[..agents.len().min(3)].join(", ")));
        return make("agents", plural(runs.len(), "agent"), rest);
    }
    if let Some(render) = &item.html_render { return make("render", render.title.clone(), None); }
    if field("toolKind").and_then(Value::as_str) == Some("script") || field("script").is_some() || item.name == "codemode" {
        if let Some(calls) = field("script").and_then(|s| s.get("calls")).and_then(Value::as_array) {
            if let Some(call) = calls.first() {
                if calls.len() == 1 {
                    let category = string(call.get("category")).unwrap_or("other");
                    let inner_args = string(call.get("args")).and_then(|args| serde_json::from_str::<Value>(args).ok()).unwrap_or(Value::Null);
                    let args_obj = as_object(&inner_args);
                    let target = match category {
                        "command" => string_value(call.get("summary")).unwrap_or_else(|| tool_words(string(call.get("name")).unwrap_or(""))),
                        "read" | "edit" | "write" => string_value(call.get("paths").and_then(|v| v.get(0))).or_else(|| string_value(call.get("summary"))).unwrap_or_default(),
                        "search" => args_obj.and_then(|a| string(a.get("pattern")).or_else(|| string(a.get("query"))).or_else(|| string(a.get("regex"))).or_else(|| string(a.get("glob"))).or_else(|| string(a.get("name"))).or_else(|| string(a.get("q")))).unwrap_or_else(|| string(call.get("summary")).unwrap_or("")).to_string(),
                        "web" => string_value(args_obj.and_then(|a| a.get("url"))).unwrap_or_else(|| string_value(args_obj.and_then(|a| a.get("query"))).unwrap_or_else(|| string_value(call.get("summary")).unwrap_or_default())),
                        _ => string_value(call.get("summary")).unwrap_or_else(|| tool_words(string(call.get("name")).unwrap_or(""))),
                    };
                    let kind = match category { "command" => "command", "read" => "read", "edit" => "edit", "write" => "write", "search" => "search", "web" => if args_obj.and_then(|a| a.get("url")).is_some() { "fetch" } else { "websearch" }, _ => "other" };
                    let target = if matches!(category, "read" | "edit" | "write") { relative(&target) } else { target };
                    return make(kind, target, None);
                }
                let first_category = string(calls[0].get("category")).unwrap_or("other");
                if calls.iter().all(|call| string(call.get("category")).unwrap_or("other") == first_category) {
                    let kind = match first_category { "read" => "read", "edit" => "edit", "write" => "write", "command" => "command", "search" => "search", "web" => "fetch", _ => "other" };
                    return make(kind, plural(calls.len(), match first_category { "read" | "edit" | "write" => "file", "command" => "command", "search" => "pattern", "web" => "page", _ => "tool" }), None);
                }
                // Mixed script calls use the family verb of each stretch, with later verbs lowercased.
                let mut kinds: Vec<&str> = Vec::new();
                for call in calls {
                    let kind = script_kind(call, true);
                    if !kinds.contains(&kind) { kinds.push(kind); }
                }
                let segments = kinds.iter().enumerate().map(|(i, kind)| {
                    let n = calls.iter().filter(|call| script_kind(call, true) == *kind).count();
                    let past = match (*kind, i == 0) {
                        ("read", true) => "Read", ("read", false) => "read", ("edit", true) => "Edited", ("edit", false) => "edited",
                        ("write", true) => "Wrote", ("write", false) => "wrote", ("command", true) => "Ran", ("command", false) => "ran",
                        ("search", true) => "Searched for", ("search", false) => "searched for", ("fetch", true) => "Fetched", ("fetch", false) => "fetched",
                        ("websearch", true) => "Searched the web for", ("websearch", false) => "searched the web for",
                        ("agent", true) => "Ran", ("agent", false) => "ran", (_, true) => "Used", (_, false) => "used",
                    };
                    let running = match *kind { "read" => "Reading", "edit" => "Editing", "write" => "Writing", "command" => "Running", "search" => "Searching for", "fetch" => "Fetching", "websearch" => "Searching the web for", "agent" => "Running", _ => "Using" };
                    format!("{} {}|{}", running, past, plural(n, script_noun(kind)))
                }).collect::<Vec<_>>().join(", ").replace('|', "");
                return segments;
            }
        }
        let source = string(args.get("code")).unwrap_or(&item.args);
        let lines: Vec<&str> = source.split('\n').map(str::trim).filter(|line| !line.is_empty()).collect();
        let first = lines.first().copied().unwrap_or("");
        let comment = first.strip_prefix("//").map(str::trim_start);
        if let Some(comment) = comment {
            if !comment.starts_with('@') && comment.chars().any(char::is_alphabetic) { return make("script_goal", truncate(comment, 60), None); }
        }
        if let Some(line) = lines.iter().find(|line| !line.starts_with("//") && !line.starts_with("/*") && !line.starts_with('*')) { return make("script_goal", truncate(line, 60), None); }
        return make("script", "".into(), None);
    }
    let jobs = field("jobs").and_then(Value::as_array).cloned().unwrap_or_default();
    let is_job = field("toolKind").and_then(Value::as_str).map_or_else(|| !jobs.is_empty() && item.category != "command", |kind| kind == "job");
    if is_job {
        let one = (jobs.len() == 1).then(|| &jobs[0]);
        let named = one.and_then(|job| string(job.get("id"))).map(ToOwned::to_owned).unwrap_or_else(|| plural(jobs.len(), "job"));
        let why = one.and_then(|job| string(job.get("title"))).map(|title| format!(": {title}"));
        if matches!(name.as_str(), "wait" | "await") { return make("jobwait", named, why); }
        if name.contains("stop") || name.contains("kill") || get("action") == Some("stop") { return make("jobstop", named, why); }
        if get("action") == Some("spawn") {
            if let Some(job) = one {
                return make("jobstart", string_value(job.get("title")).or_else(|| string_value(job.get("label"))).unwrap_or_default(), Some("in the background".into()));
            }
        }
        return make("joblist", if jobs.len() == 1 { named } else { "background jobs".into() }, why);
    }
    if known_tools.contains(&orchestration) {
        let id = get("taskId");
        let ids = args.get("taskIds").and_then(Value::as_array).map(|ids| ids.iter().filter_map(Value::as_str).collect::<Vec<_>>()).unwrap_or_default();
        return match orchestration {
            "delegate_task" => {
                let to = get("harness").or_else(|| get("profile")).unwrap_or("another agent");
                let title = get("title").map(ToOwned::to_owned).or_else(|| get("brief").map(|brief| brief.split('\n').next().unwrap_or("").to_string())).unwrap_or_default();
                make("delegate", to.into(), (!title.is_empty()).then(|| format!(": {}", command_line(&title, 50))))
            }
            "thread_wait" => make("thread_wait", if ids.len() > 1 { plural(ids.len(), "task") } else { ids.first().map(|id| format!("task {id}")).unwrap_or_else(|| "a task".into()) }, None),
            "task_status" => make("task_status", id.map_or_else(|| "its tasks".into(), |id| format!("task {id}")), None),
            "thread_read" => make("thread_read", id.map_or_else(|| "a task".into(), |id| format!("task {id}")), None),
            "thread_send" => make("thread_send", id.map_or_else(|| "a task".into(), |id| format!("task {id}")), None),
            "task_cancel" => make("task_cancel", id.map_or_else(|| "a task".into(), |id| format!("task {id}")), None),
            _ => make("list_profiles", "the agents".into(), None),
        };
    }
    if let Some(rest) = item.name.strip_prefix("mcp__") {
        if let Some((server, tool)) = rest.split_once("__") {
            if !server.is_empty() && !tool.is_empty() { return make("mcp", server.into(), Some(format!(": {}", tool_words(tool)))); }
        }
    }
    let todo_action = (field("toolKind").and_then(Value::as_str).map_or_else(|| name.contains("todo"), |kind| kind == "todo")).then(|| get("action")).flatten();
    if let Some(action) = todo_action.filter(|a| ["create", "update", "list", "get", "delete", "clear"].contains(a)) {
        if matches!(action, "list" | "clear") { return make(&format!("todo_{action}"), "the todos".into(), None); }
        if action == "create" {
            let batch = args.get("tasks").and_then(Value::as_array).map(|tasks| tasks.iter().filter(|task| task.is_object()).count()).unwrap_or(0);
            if batch > 0 { return make("todo_create", plural(batch, "todo"), None); }
            return make("todo_create", "a todo".into(), get("subject").map(|s| format!(": {s}")));
        }
        let id = args.get("id").and_then(Value::as_f64).map_or_else(|| "a todo".into(), |id| format!("#{id}"));
        return make(&format!("todo_{action}"), id, (action == "update").then(|| get("status").map(|status| format!("to {}", status.replace('_', " ")))).flatten());
    }
    let tool_kind = field("toolKind").and_then(Value::as_str);
    if tool_kind.map_or_else(|| is_plan_call(&item.name, item.plan.is_some()), |kind| matches!(kind, "plan" | "todo")) {
        let todos = args.get("todos").and_then(Value::as_array);
        return make("plan", "the plan".into(), todos.map(|todos| format!("({})", plural(todos.len(), "step"))));
    }
    if tool_kind.map_or_else(|| item.name == "ask" && item.category == "other", |kind| kind == "ask") { return make("ask", "a question".into(), None); }
    match item.category.as_str() {
        "read" | "edit" | "write" => make(&item.category, path.map_or_else(|| item.summary.clone(), relative), None),
        "command" => {
            let command = get("command").or_else(|| get("cmd")).or_else(|| get("script")).or_else(|| get("code")).or_else(|| get("input")).unwrap_or_else(|| if item.summary.is_empty() { &item.name } else { &item.summary });
            let command = if item.summary.is_empty() && get("command").is_none() && get("cmd").is_none() && get("script").is_none() && get("code").is_none() && get("input").is_none() { &tool_words(&item.name) } else { command };
            make("command", command_line(command, 60), if let Some(job) = jobs.first() { Some(format!("in background · {}", string(job.get("id")).unwrap_or(""))) } else { None })
        }
        "search" => {
            let pattern = get("pattern").or_else(|| get("query")).or_else(|| get("regex")).or_else(|| get("glob")).or_else(|| get("name")).or_else(|| get("q")).unwrap_or(&item.summary);
            let dir = get("path").or_else(|| get("directory")).or_else(|| get("dir")).or_else(|| item.paths.first().map(String::as_str));
            return make("search", pattern.into(), dir.filter(|dir| relative(dir) != "." && *dir != workspace).map(|dir| format!("in {}", relative(dir))));
        }
        "web" => {
            let url = get("url").or_else(|| args.get("urls").and_then(|v| v.get(0)).and_then(Value::as_str).filter(|s| !s.trim().is_empty()));
            if let Some(url) = url {
                let mut target = url;
                if let Some(scheme) = target.find("://") { target = &target[scheme + 3..]; }
                target = target.split(['?', '#']).next().unwrap_or("").trim_end_matches('/');
                return make("fetch", target.into(), None);
            }
            let query = get("query").or_else(|| get("q")).or_else(|| args.get("queries").and_then(|v| v.get(0)).and_then(Value::as_str).filter(|s| !s.trim().is_empty())).unwrap_or(&item.summary);
            make("websearch", query.into(), None)
        }
        "agent" => make("agents", if item.summary.is_empty() { tool_words(&item.name) } else { item.summary.clone() }, None),
        _ => make("other", tool_words(&item.name), None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::turns::{build_turns, ChatStatus};
    use serde_json::{Map, Value};

    fn user() -> ChatItem {
        let mut value = Map::new();
        value.insert("kind".into(), "user".into());
        value.insert("id".into(), "u".into());
        value.insert("text".into(), "go".into());
        value.insert("at".into(), 1.into());
        serde_json::from_value(Value::Object(value)).unwrap()
    }
    fn assistant(text: &str, thinking: &str, streaming: bool) -> ChatItem {
        let mut value = serde_json::Map::new();
        value.insert("kind".into(), "assistant".into());
        value.insert("id".into(), "a".into());
        value.insert("text".into(), text.into());
        value.insert("thinking".into(), thinking.into());
        value.insert("streaming".into(), streaming.into());
        serde_json::from_value(Value::Object(value)).unwrap()
    }
    fn bash(status: &str, command: &str) -> ChatItem {
        let mut value = serde_json::Map::new();
        for (key, val) in [("id", command), ("name", "bash"), ("args", command), ("summary", command)] { value.insert(key.into(), val.into()); }
        value.insert("kind".into(), "tool".into());
        value.insert("status".into(), status.into());
        value.insert("output".into(), "".into());
        value.insert("truncated".into(), false.into());
        value.insert("category".into(), "command".into());
        value.insert("paths".into(), Value::Array(Vec::new()));
        serde_json::from_value(Value::Object(value)).unwrap()
    }
    fn request(outcome: Option<&str>) -> ChatItem {
        let mut request = serde_json::Map::new();
        request.insert("id".into(), "req1".into());
        request.insert("kind".into(), "confirm".into());
        request.insert("title".into(), "Allow tool: read".into());
        request.insert("createdAt".into(), 1.into());
        let mut value = serde_json::Map::new();
        value.insert("kind".into(), "request".into());
        value.insert("id".into(), "r1".into());
        value.insert("request".into(), Value::Object(request));
        if let Some(outcome) = outcome { value.insert("outcome".into(), outcome.into()); }
        serde_json::from_value(Value::Object(value)).unwrap()
    }
    fn turn(items: Vec<ChatItem>) -> Turn { build_turns(vec![user()].into_iter().chain(items).collect(), ChatStatus::Running, None).remove(0) }
    fn phase(items: Vec<ChatItem>) -> String { working_phase(&turn(items), "/p") }

    #[test]
    fn starts_working_then_thinks_runs_and_writes() {
        assert_eq!(phase(vec![]), "Working");
        assert_eq!(phase(vec![assistant("", "Let me look", true)]), "Thinking");
        assert_eq!(phase(vec![assistant("", "x", false), bash("running", "npm test")]), "Running npm test");
        assert_eq!(phase(vec![bash("done", "ls"), bash("running", "npm run lint"), bash("running", "npm test")]), "Running npm test");
        assert_eq!(phase(vec![bash("done", "ls"), assistant("", "", false)]), "Working");
        let assistant = assistant("Here is", "", true);
        match &assistant { ChatItem::Assistant(a) => { assert_eq!(a.text, "Here is"); assert!(a.streaming); }, _ => panic!("not an assistant") };
        assert_eq!(phase(vec![bash("done", "ls"), assistant]), "Writing");
    }

    #[test]
    fn a_person_outranks_every_running_call_until_answered() {
        assert_eq!(phase(vec![request(None)]), "Waiting for you");
        assert_eq!(phase(vec![bash("running", "npm test"), request(None)]), "Waiting for you");
        assert_eq!(phase(vec![request(Some("Approved"))]), "Working");
        assert!(waiting_on_you(&turn(vec![bash("running", "npm test"), request(None)])));
        assert!(!waiting_on_you(&turn(vec![request(Some("Approved"))])));
        assert!(!waiting_on_you(&turn(vec![bash("running", "npm test")])));
    }

    #[test]
    fn the_first_phase_is_immediate_and_the_next_waits_the_remainder() {
        assert_eq!(phase_delay(0.0, 5000.0, PHASE_HOLD_MS), 0.0);
        assert_eq!(phase_delay(1000.0, 1200.0, PHASE_HOLD_MS), 400.0);
        assert_eq!(phase_delay(1000.0, 1700.0, PHASE_HOLD_MS), 0.0);
        assert_eq!(PHASE_HOLD_MS, 600.0);
    }
}
