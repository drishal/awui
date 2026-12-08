//! What kinds of tools a run used, for the card header's icon stack: one chip per kind in first-use order,
//! an MCP server as a kind of its own, and "+N" for the rest. Also the monogram and hue a server's chip wears.

use crate::turns::{ChatItem, ToolItem};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::HashSet;

/// A kind as the icon stack draws it: the category's glyph, a server's monogram, or the checklist.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolKindChip {
    /// Distinct per kind: the category, or `mcp:<server>`.
    pub key: String,
    pub category: String,
    /// The MCP server, for a monogram chip.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub test: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub script: Option<bool>,
}

impl ToolKindChip {
    fn plain(key: &str, category: &str) -> Self { Self { key: key.into(), category: category.into(), server: None, test: None, plan: None, script: None } }
    fn agent() -> Self { Self::plain("agent", "agent") }
}

fn chip_of(kind: &str, category: &str) -> ToolKindChip {
    if let Some(server) = kind.strip_prefix("mcp:") { return ToolKindChip { server: Some(server.into()), ..ToolKindChip::plain(kind, category) }; }
    match kind {
        "test" => ToolKindChip { test: Some(true), ..ToolKindChip::plain("test", "command") },
        "plan" | "todo" => ToolKindChip { plan: Some(true), ..ToolKindChip::plain("plan", category) },
        "script" => ToolKindChip { script: Some(true), ..ToolKindChip::plain("script", category) },
        _ => ToolKindChip::plain(kind, kind),
    }
}

/// The kind of one call: its MCP server, a test run, else its category. The server's decision wins when present.
pub fn tool_kind(item: &ToolItem) -> ToolKindChip {
    if let Some(kind) = item.extra.get("toolKind").and_then(Value::as_str) { return chip_of(kind, &item.category); }
    // Delegation through awui's own surface is an agent call, whichever bridge carried it.
    if orchestration_tool(&item.name) { return ToolKindChip::agent(); }
    if let Some(server) = mcp_server(&item.name) { return ToolKindChip { key: format!("mcp:{server}"), category: item.category.clone(), server: Some(server.into()), test: None, plan: None, script: None }; }
    if awui_open_code_family(&item.name).is_some() { return ToolKindChip { key: "mcp:awui".into(), category: item.category.clone(), server: Some("awui".into()), test: None, plan: None, script: None }; }
    if is_script_call(item) { return ToolKindChip { script: Some(true), ..ToolKindChip::plain("script", &item.category) }; }
    // Agents win over the call's own kind: omp's eval spawns them from inside code.
    if item.extra.contains_key("subagents") { return ToolKindChip::agent(); }
    if item.category == "command" && is_test_output(item) { return ToolKindChip { test: Some(true), ..ToolKindChip::plain("test", "command") }; }
    if is_plan_call(&item.name, item.plan.is_some()) { return ToolKindChip { plan: Some(true), ..ToolKindChip::plain("plan", &item.category) }; }
    ToolKindChip::plain(&item.category, &item.category)
}

/// The glyph a row's lead draws, from the chip its run's stack drew.
pub fn row_mark(kind: &ToolKindChip) -> RowMark { RowMark { category: kind.category.clone(), test: kind.test == Some(true), plan: kind.plan == Some(true), script: kind.script == Some(true) } }

/// A row lead's flags; it never inherits an MCP server monogram from the chip.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RowMark { pub category: String, pub test: bool, pub plan: bool, pub script: bool }

/// A script's inner call family as the category chip the row's lead draws.
fn chip_for_call_kind(kind: &str) -> ToolKindChip { ToolKindChip::plain(match kind { "read" | "edit" | "write" | "command" | "search" => kind, "fetch" | "websearch" => "web", "agents" => "agent", _ => "other" }, match kind { "read" | "edit" | "write" | "command" | "search" => kind, "fetch" | "websearch" => "web", "agents" => "agent", _ => "other" }) }

/// The distinct inner-call kinds a script made, as chips for the row's lead (not marked as script).
pub fn script_call_chips(item: &ToolItem) -> Vec<ToolKindChip> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for kind in script_call_kinds(item) {
        let chip = chip_for_call_kind(&kind);
        if seen.insert(chip.key.clone()) { out.push(chip); }
    }
    out
}

/// The one chip a script row's lead draws: the sole inner kind, or the first-seen when mixed.
pub fn script_lead_chip(item: &ToolItem) -> Option<ToolKindChip> { script_call_chips(item).into_iter().next() }

/// The distinct kinds of tool the items called, in the order each was first used.
pub fn tool_kinds(items: &[ChatItem]) -> Vec<ToolKindChip> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for item in items {
        let ChatItem::Tool(item) = item else { continue };
        let kind = tool_kind(item);
        if seen.insert(kind.key.clone()) { out.push(kind); }
    }
    out
}

/// The chips to draw (at most `max`) and how many kinds are left out.
pub fn icon_stack(kinds: &[ToolKindChip], max: usize) -> IconStack { IconStack { shown: kinds.iter().take(max).cloned().collect(), more: kinds.len().saturating_sub(max) } }

/// The visible part of an icon stack.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IconStack { pub shown: Vec<ToolKindChip>, pub more: usize }

/// An MCP server's chip letters: the first letter, or the first of each of the first two words.
pub fn monogram(server: &str) -> String {
    let words = server.split(|c: char| !(c.is_alphabetic() || c.is_numeric())).filter(|word| !word.is_empty()).collect::<Vec<_>>();
    let first = words.first().and_then(|word| word.chars().next());
    let letters = if words.len() > 1 { format!("{}{}", first.unwrap_or_default(), words.get(1).and_then(|word| word.chars().next()).unwrap_or_default()) } else { first.or_else(|| server.chars().next()).unwrap_or('?').to_string() };
    letters.to_uppercase()
}

/// A stable hue slot (0 to 3) for a server name; the stylesheet maps it onto theme tokens.
pub fn server_hue(server: &str) -> u32 {
    server.chars().fold(0u32, |hash, code| {
        let code = u32::from(code);
        let first = if code > 0xffff { 0xd800 + ((code - 0x10000) >> 10) } else { code };
        hash.wrapping_mul(31).wrapping_add(first)
    }) % 4
}

/// "Used 1 tool", "Used 6 tools".
pub fn used_label(n: usize) -> String { format!("Used {n} {}", if n == 1 { "tool" } else { "tools" }) }

fn orchestration_tool(name: &str) -> bool {
    let bare = name.strip_prefix("mcp__awui-orchestrate__").or_else(|| awui_open_code_tool(name, "orchestrate")).unwrap_or(name);
    ["delegate_task", "task_status", "task_cancel", "thread_send", "thread_read", "thread_wait", "list_profiles"].contains(&bare)
}
fn awui_open_code_tool<'a>(name: &'a str, family: &str) -> Option<&'a str> {
    let rest = name.strip_prefix(if family == "render" { "awui-r-" } else { "awui-o-" })?;
    let (id, tool) = rest.split_once('_')?;
    if id.is_empty() || !id.bytes().all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit()) || tool.is_empty() { None } else { Some(tool) }
}
fn awui_open_code_family(name: &str) -> Option<&'static str> {
    if awui_open_code_tool(name, "render").is_some() { Some("render") } else if awui_open_code_tool(name, "orchestrate").is_some() { Some("orchestrate") } else { None }
}
fn mcp_server(name: &str) -> Option<&str> { name.strip_prefix("mcp__")?.split_once("__").map(|(server, _)| server).filter(|server| !server.is_empty()) }
fn is_script_call(item: &ToolItem) -> bool {
    item.extra.get("toolKind").and_then(Value::as_str).map_or_else(|| item.extra.contains_key("script") || item.name == "codemode", |kind| kind == "script")
}
fn is_plan_call(name: &str, has_plan: bool) -> bool {
    if has_plan { return true; }
    let lower = name.to_ascii_lowercase();
    lower.contains("todo") || lower.contains("exitplanmode") || lower.contains("plan_mode") || lower.split(|c: char| !c.is_ascii_alphanumeric() && c != '_').any(|part| part == "plan" || part.starts_with("plan_") || part.ends_with("_plan") || part.contains("_plan_"))
}

fn script_call_kinds(item: &ToolItem) -> Vec<&str> {
    let mut out = Vec::new();
    for call in item.extra.get("script").and_then(|script| script.get("calls")).and_then(Value::as_array).into_iter().flatten() {
        let category = call.get("category").and_then(Value::as_str).unwrap_or("");
        let kind = match category {
            "read" | "edit" | "write" | "command" | "search" => category,
            "web" => {
                let args = call.get("args").and_then(Value::as_str).and_then(|args| serde_json::from_str::<Map<String, Value>>(args).ok()).unwrap_or_default();
                if args.get("url").and_then(Value::as_str).is_some_and(|url| !crate::strings::trim_js(url).is_empty()) || args.get("urls").is_some_and(Value::is_array) { "fetch" } else { "websearch" }
            }
            "agent" => "agents",
            _ => "other",
        };
        if !out.contains(&kind) { out.push(kind); }
    }
    out
}

/// Whether output-facts.ts's conservative test parsers would claim this output. This is not a loose "passed" search.
fn is_test_output(item: &ToolItem) -> bool {
    if item.status == "running" || crate::strings::trim_js(&item.output).is_empty() { return false; }
    let text = strip_ansi(&item.output);
    let all = text.split('\n').take(600).collect::<Vec<_>>();
    let lines = if item.truncated { all.iter().take(100).chain(all.iter().rev().take(200).rev()).copied().collect() } else { all };
    js_tests(&lines) || playwright(&lines) || pytest(&lines) || cargo_or_go(&lines)
}

fn strip_ansi(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = String::new();
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] == 0x1b && bytes.get(at + 1) == Some(&b'[') {
            at += 2;
            while at < bytes.len() && (bytes[at].is_ascii_digit() || bytes[at] == b';' || bytes[at] == b'?') { at += 1; }
            if at < bytes.len() && bytes[at].is_ascii_alphabetic() { at += 1; }
        } else {
            let c = text[at..].chars().next().expect("a valid string boundary");
            out.push(c);
            at += c.len_utf8();
        }
    }
    out
}

fn count(line: &str, word: &str) -> u32 {
    let bytes = line.as_bytes();
    let mut total = 0;
    for (at, _) in line.match_indices(word) {
        let after = at + word.len();
        if bytes.get(after).is_some_and(|byte| byte.is_ascii_alphanumeric() || *byte == b'_') { continue; }
        let before = line[..at].trim_end();
        let digits = before.bytes().rev().take_while(u8::is_ascii_digit).count();
        if digits == 0 { continue; }
        if let Ok(value) = before[before.len() - digits..].parse::<u32>() { total += value; }
    }
    total
}
fn has_count(line: &str, word: &str) -> bool { count(line, word) > 0 }
fn summary_ms(line: &str) -> Option<f64> {
    let (before, wrapped) = if let Some(before) = line.strip_suffix(')') { (before, true) } else { (line, false) };
    for unit in ["ms", "s", "m"] {
        let Some(before) = before.strip_suffix(unit) else { continue };
        let before = if wrapped { before.trim_end().strip_suffix('(').unwrap_or(before.trim_end()) } else { before };
        let digits = before.trim_end().bytes().rev().take_while(|byte| byte.is_ascii_digit() || *byte == b'.').count();
        if digits == 0 { continue; }
        let trimmed = before.trim_end();
        let number = trimmed[trimmed.len() - digits..].parse::<f64>().ok()?;
        if !wrapped && trimmed.len() > digits { continue; }
        return Some(number * if unit == "m" { 60_000.0 } else if unit == "s" { 1000.0 } else { 1.0 });
    }
    None
}

fn js_tests(lines: &[&str]) -> bool {
    lines.iter().any(|line| {
        let trimmed = line.trim_start();
        let Some(rest) = trimmed.strip_prefix("Tests") else { return false };
        let rest = rest.strip_prefix(':').unwrap_or(rest);
        if !rest.starts_with(char::is_whitespace) { return false; }
        let close = line.trim_end();
        let shape = close.ends_with(" total") || close.ends_with(')') && close.rfind('(').is_some_and(|at| close[at + 1..close.len() - 1].bytes().all(|byte| byte.is_ascii_digit()) && at + 1 < close.len() - 1);
        shape && (has_count(line, "passed") || has_count(line, "failed") || has_count(line, "skipped") || has_count(line, "todo"))
    })
}

fn playwright(lines: &[&str]) -> bool {
    let mut claimed = false;
    let mut timed = false;
    for line in lines.iter().rev().take(40) {
        let trimmed = line.trim();
        for word in ["passed", "failed", "flaky", "skipped"] {
            let Some(before) = trimmed.rsplit_once(&format!(" {word}")).map(|(before, _)| before) else { continue };
            if before.is_empty() || !before.bytes().all(|byte| byte.is_ascii_digit()) { continue; }
            let after = &trimmed[before.len() + word.len() + 1..];
            if summary_ms(line).is_none() && !after.is_empty() && !(after.starts_with('(') && after.ends_with(')') && after[1..after.len() - 1].find(['(', ')']).is_none()) { continue; }
            claimed = true;
            timed |= summary_ms(line).is_some();
        }
    }
    claimed && timed
}

fn pytest(lines: &[&str]) -> bool {
    lines.iter().rev().any(|line| {
        let trimmed = line.trim_end();
        let Some(start) = trimmed.strip_prefix('=') else { return false };
        if start.starts_with('=') == false || !trimmed.ends_with('=') { return false; }
        let middle = trimmed.trim_matches('=');
        let Some(time) = middle.rsplit_once(" in ") else { return false };
        let seconds = time.1.trim_end().trim_start_matches('(');
        let seconds = seconds.split(' ').next().unwrap_or("");
        seconds.strip_suffix('s').is_some_and(|n| !n.is_empty() && n.bytes().all(|byte| byte.is_ascii_digit() || byte == b'.'))
            && (has_count(line, "passed") || has_count(line, "failed") || has_count(line, "errors") || has_count(line, "skipped"))
    })
}

fn cargo_or_go(lines: &[&str]) -> bool {
    if lines.iter().any(|line| line.starts_with("test result: ok.") || line.starts_with("test result: FAILED.")) { return true; }
    let verbose = lines.iter().any(|line| line.trim_start().starts_with("--- PASS:") || line.trim_start().starts_with("--- FAIL:"));
    if verbose { return true; }
    lines.iter().any(|line| {
        let Some(rest) = line.strip_prefix("ok ").or_else(|| line.strip_prefix("FAIL ")) else { return false };
        let mut words = rest.split_whitespace();
        let Some(_package) = words.next() else { return false };
        words.next().is_some_and(|word| word == "(cached)" || word.strip_suffix('s').is_some_and(|number| !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit() || byte == b'.')))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tool(name: &str, category: &str) -> ToolItem { ToolItem::new(name, name, category) }
    fn with(item: &ToolItem, key: &str, value: Value) -> ToolItem { let mut item = item.clone(); item.extra.insert(key.into(), value); item }

    #[test]
    fn lists_each_kind_once_in_first_use_order() {
        let items = [tool("read", "read"), tool("bash", "command"), tool("read", "read"), tool("grep", "search"), tool("bash", "command")].into_iter().map(ChatItem::Tool).collect::<Vec<_>>();
        assert_eq!(tool_kinds(&items).iter().map(|kind| kind.key.as_str()).collect::<Vec<_>>(), ["read", "command", "search"]);
        let mcp = [tool("mcp__linear__list_issues", "other"), tool("mcp__github__get_pr", "other"), tool("mcp__linear__get_issue", "other"), tool("lsp", "other")].into_iter().map(ChatItem::Tool).collect::<Vec<_>>();
        let kinds = tool_kinds(&mcp);
        assert_eq!(kinds.iter().map(|kind| kind.key.as_str()).collect::<Vec<_>>(), ["mcp:linear", "mcp:github", "other"]);
        assert_eq!(kinds[0].server.as_deref(), Some("linear"));
        let notices: Vec<ChatItem> = serde_json::from_value(serde_json::json!([{"kind":"notice","id":"n","level":"info","text":"x"}])).unwrap();
        assert!(tool_kinds(&notices).is_empty());
    }

    #[test]
    fn plans_tests_and_scripts_have_their_own_glyphs() {
        for name in ["todo", "TodoWrite", "ExitPlanMode"] { assert_eq!(tool_kind(&tool(name, "other")), ToolKindChip { plan: Some(true), ..ToolKindChip::plain("plan", "other") }); }
        assert_eq!(tool_kind(&tool("explain", "other")).key, "other");
        let run = ToolItem { output: " Test Files  1 passed (1)\n      Tests  3 passed (3)\n   Duration  200ms".into(), args: "{\"command\":\"npm test\"}".into(), ..tool("bash", "command") };
        assert_eq!(tool_kind(&run), ToolKindChip { test: Some(true), ..ToolKindChip::plain("test", "command") });
        assert_eq!(tool_kind(&ToolItem { output: "hello, all tests passed I think".into(), ..run.clone() }).key, "command");
        assert_eq!(row_mark(&tool_kind(&run)), RowMark { category: "command".into(), test: true, plan: false, script: false });
        assert!(tool_kind(&with(&tool("codemode", "other"), "toolKind", Value::String("script".into()))).script == Some(true));
    }

    #[test]
    fn mcp_and_orchestration_families_agree_with_the_server() {
        assert_eq!(tool_kind(&tool("awui-r-0123456789abcdef_render_html", "other")).key, "mcp:awui");
        assert_eq!(tool_kind(&tool("awui-o-0123456789abcdef_delegate_task", "other")), ToolKindChip::agent());
        assert_eq!(tool_kind(&tool("delegate_task", "other")), ToolKindChip::agent());
        assert_eq!(tool_kind(&tool("mcp__awui-orchestrate__thread_wait", "other")), ToolKindChip::agent());
        assert_eq!(tool_kind(&tool("mcp__github__list_issues", "other")).key, "mcp:github");
        assert_eq!(tool_kind(&tool("task_status_report", "other")).key, "other");
    }

    #[test]
    fn reads_server_kinds_first() {
        assert_eq!(tool_kind(&with(&tool("read", "read"), "toolKind", Value::String("test".into()))).category, "command");
        assert!(tool_kind(&with(&tool("TodoWrite", "other"), "toolKind", Value::String("todo".into()))).plan == Some(true));
        assert_eq!(tool_kind(&with(&tool("mcp__linear__list_issues", "search"), "toolKind", Value::String("mcp:linear".into()))).server.as_deref(), Some("linear"));
    }

    #[test]
    fn stacks_three_icons_and_counts_the_rest() {
        let kinds = ["a", "b", "c", "d", "e"].map(|key| ToolKindChip::plain(key, "other"));
        assert_eq!(icon_stack(&kinds, 3).shown.len(), 3);
        assert_eq!(icon_stack(&kinds, 3).more, 2);
        assert_eq!(icon_stack(&kinds[..2], 3).more, 0);
    }

    #[test]
    fn server_chips_and_labels_match() {
        assert_eq!(monogram("linear"), "L");
        assert_eq!(monogram("git-hub"), "GH");
        assert_eq!(monogram("context7"), "C");
        assert_eq!(server_hue("linear"), server_hue("linear"));
        assert!(server_hue("github") < 4);
        assert_eq!(used_label(1), "Used 1 tool");
        assert_eq!(used_label(6), "Used 6 tools");
    }

    #[test]
    fn reads_script_inner_calls_once_in_order() {
        let script = ToolItem { extra: Map::from_iter([("script".into(), serde_json::json!({"calls":[
            {"id":"1","name":"grep","category":"search","args":"{}","status":"done","summary":"","paths":[]},
            {"id":"2","name":"read","category":"read","args":"{}","status":"done","summary":"","paths":[]},
            {"id":"3","name":"bash","category":"command","args":"{}","status":"done","summary":"","paths":[]},
            {"id":"4","name":"grep2","category":"search","args":"{}","status":"done","summary":"","paths":[]},
        ]})), ("toolKind".into(), Value::String("script".into()))]), ..tool("codemode", "other") };
        assert_eq!(script_call_chips(&script).iter().map(|kind| kind.key.as_str()).collect::<Vec<_>>(), ["search", "read", "command"]);
        assert_eq!(script_lead_chip(&script).unwrap().key, "search");
        let empty = with(&script, "script", serde_json::json!({"calls":[]}));
        assert!(script_call_chips(&empty).is_empty());
        assert_eq!(script_lead_chip(&empty), None);
    }
}
