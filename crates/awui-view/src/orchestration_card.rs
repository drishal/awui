//! Small readable summaries for awui's PR/CI/watch/routine tools, from `src/shared/orchestration-card.ts`.
//! Structured marker data wins; exact old wording is the fallback. Unknown output stays with the ordinary body.
//! Input is bounded protocol JSON, never a harness SDK shape or unbounded raw-result rendering.

use crate::{github_words::check_failed, strings::{trim_js, utf16_len, utf16_slice}};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

pub const ORCH_CARD_MARKER: &str = "awui-orchestration-card:";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OrchCardSummary {
    pub heading: String,
    pub facts: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub log: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolResult { pub name: String, pub args: String, pub output: String, pub truncated: bool }

fn object(value: &Value) -> Option<&Map<String, Value>> { value.as_object() }
fn slice(text: &str, max: usize) -> String { utf16_slice(text, 0, max).into() }
fn word(value: Option<&Value>, max: usize) -> Option<String> {
    let text = value?.as_str().map(trim_js).filter(|text| !text.is_empty())?;
    Some(slice(&text.split_whitespace().collect::<Vec<_>>().join(" "), max))
}
fn int(value: Option<&Value>) -> Option<f64> {
    value.filter(|value| value.is_number()).and_then(Value::as_f64).filter(|number| number.is_finite() && number.fract() == 0.0 && *number >= 0.0 && *number <= 9_007_199_254_740_991.0)
}
fn number_text(number: f64) -> String { crate::words::js_number_to_string(number) }
fn limit(text: &str, max: usize) -> String { if utf16_len(text) > max { format!("{}...", utf16_slice(text, 0, max - 3)) } else { text.into() } }
fn plural(n: usize, word: &str) -> String { format!("{n} {word}{}", if n == 1 { "" } else { "s" }) }
fn url_number(value: Option<&Value>) -> Option<f64> {
    let text = match value { Some(Value::String(text)) => text.clone(), Some(Value::Number(value)) => value.to_string(), Some(Value::Bool(value)) => value.to_string(), _ => String::new() };
    let tail = text.rsplit_once("/pull/")?.1;
    let digits = tail.bytes().take_while(u8::is_ascii_digit).count();
    if digits == 0 { None } else { tail[..digits].parse::<f64>().ok().filter(|number| number.is_finite() && number.fract() == 0.0) }
}

/// Bare recognized orchestration tool name in plain, Pi MCP or OpenCode spellings.
pub fn orchestration_card_tool(name: &str) -> Option<&str> {
    let bare = if let Some(bare) = name.strip_prefix("mcp__awui-orchestrate__") { bare } else if let Some(rest) = name.strip_prefix("awui-o-") {
        let at = rest.find('_')?;
        if at == 0 || !rest[..at].bytes().all(|byte| byte.is_ascii_alphanumeric()) { return None; }
        &rest[at + 1..]
    } else { name };
    ["pr_read", "ci_logs", "pr_watch", "pr_unwatch", "pr_create", "ci_rerun", "routine_propose", "role_propose"].contains(&bare).then_some(bare)
}

/// Encode data as the marker appended to an orchestration result. Declined create/rerun is canonicalized.
pub fn orchestration_card_text(tool: &str, data: &Value) -> String {
    if matches!(tool, "pr_create" | "ci_rerun") && data["state"] == "declined" { return format!("{ORCH_CARD_MARKER}{}", json!({"state":"declined"})); }
    format!("{ORCH_CARD_MARKER}{}", serde_json::to_string(data).unwrap_or_default())
}

fn marked_data(text: &str) -> Option<Value> {
    let needle = format!("\n{ORCH_CARD_MARKER}");
    let start = text.rfind(&needle).map(|at| at + 1).or_else(|| text.starts_with(ORCH_CARD_MARKER).then_some(0))?;
    let raw = text[start + ORCH_CARD_MARKER.len()..].split('\n').next().map(str::trim).filter(|raw| !raw.is_empty())?;
    serde_json::from_str(raw).ok()
}

fn summary(heading: impl Into<String>, facts: Vec<String>) -> OrchCardSummary { OrchCardSummary { heading: heading.into(), facts, log: None } }

fn pr_summary(data: &Map<String, Value>) -> OrchCardSummary {
    let number = int(data.get("number")).or_else(|| url_number(data.get("url")));
    let title = word(data.get("title"), 200).unwrap_or_else(|| "Pull request".into());
    let state = word(data.get("state"), 40).unwrap_or_else(|| "UNKNOWN".into());
    let heading = number.map_or_else(|| limit(&title, 160), |number| limit(&format!("#{} {title}", number_text(number)), 160));
    let mut facts = vec![format!("{state}{}", if data.get("isDraft") == Some(&Value::Bool(true)) { " (draft)" } else { "" })];
    let Some(checks) = data.get("checks").and_then(Value::as_array) else { return summary(heading, facts); };
    let mut failed = 0;
    let mut pending = 0;
    let mut failing = Vec::new();
    for check in checks.iter().take(20) {
        let Some(row) = object(check) else { continue; };
        let (Some(name), Some(state)) = (word(row.get("name"), 120), word(row.get("state"), 40)) else { continue; };
        if check_failed(&state) { failed += 1; if failing.len() < 3 { failing.push(name); } }
        else if !["success", "pass", "neutral", "skipp"].iter().any(|word| state.to_lowercase().contains(word)) { pending += 1; }
    }
    facts.push(format!("{}{}", plural(checks.len(), "check"), if failed > 0 { format!(": {failed} failed") } else if pending > 0 { format!(": {pending} pending") } else if !checks.is_empty() { ": all passing".into() } else { String::new() }));
    if !failing.is_empty() { facts.push(format!("Failed: {}", limit(&failing.join("; "), 160))); }
    summary(heading, facts.into_iter().take(4).collect())
}

fn watch_summary(data: &Map<String, Value>, watching: bool) -> Option<OrchCardSummary> {
    word(data.get("url"), 2048)?;
    let number = url_number(data.get("url"));
    let mut facts = vec![word(data.get("title"), 140).or_else(|| word(data.get("url"), 200)).unwrap_or_default()];
    if data.contains_key("state") { facts.push(format!("State: {}", word(data.get("state"), 40).unwrap_or_default())); }
    if data.contains_key("deliveredCount") { facts.push(format!("Delivered {}", int(data.get("deliveredCount")).unwrap_or(0.0))); }
    Some(summary(format!("{}{}", if watching { "Watching" } else { "Stopped watching" }, number.map_or_else(|| " pull request".into(), |number| format!(" PR #{}", number_text(number)))), facts))
}

fn cadence_label(cadence: &Map<String, Value>, once_label: &str) -> String {
    let number = |name: &str| cadence.get(name).and_then(Value::as_f64).unwrap_or(0.0) as u32;
    let time = format!("{:02}:{:02}", number("hour"), number("minute"));
    match cadence.get("kind").and_then(Value::as_str).unwrap_or("") {
        "hourly" => format!("every hour at :{:02}", number("minute")),
        "daily" => format!("every day at {time}"),
        "weekdays" => format!("weekdays at {time}"),
        "weekly" => format!("{}s at {time}", ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"].get(number("weekday") as usize).copied().unwrap_or("?")),
        "cron" => format!("cron {}", cadence.get("expr").and_then(Value::as_str).unwrap_or("")),
        "once" => format!("once at {once_label}"),
        _ => String::new(),
    }
}

/// Summarize one known tool's structured result, returning `None` for an unrecognized or insufficient shape.
pub fn orchestration_card_of(tool: &str, data: &Value, once_label: &str) -> Option<OrchCardSummary> {
    let empty = Value::Object(Map::new());
    let record = object(if data.is_null() { &empty } else { data });
    let state = record.and_then(|record| record.get("state"));
    if state == Some(&Value::String("declined".into())) && matches!(tool, "pr_create" | "ci_rerun") { return Some(summary("Declined", vec!["Nothing pushed, re-run, or created".into()])); }
    match tool {
        "pr_read" => record.filter(|data| (int(data.get("number")).is_some() || url_number(data.get("url")).is_some()) && word(data.get("title"), 200).is_some() && word(data.get("state"), 40).is_some()).map(|data| pr_summary(data)),
        "ci_logs" => record.and_then(|data| {
            let log = data.get("log")?.as_str()?;
            let name = word(data.get("check"), 120).unwrap_or_else(|| "failing check".into());
            let heading = if data.contains_key("pr") { format!("CI log: PR #{} / {name}", match data.get("pr") { Some(Value::String(text)) => text.clone(), Some(value) => value.to_string(), _ => "undefined".into() }) } else { format!("CI log: {name}") };
            Some(OrchCardSummary { heading, facts: vec![if log.contains("characters of log omitted]") { "Log clipped: head and tail" } else { "CI failing-check output" }.into()], log: Some(log.into()) })
        }),
        "pr_watch" => record.and_then(|data| watch_summary(data, true)),
        "pr_unwatch" => record.and_then(|data| watch_summary(data.get("removed").and_then(Value::as_object).unwrap_or(data), false)),
        "pr_create" => {
            let title = record.and_then(|data| word(data.get("title"), 160)).unwrap_or_else(|| "Pull request".into());
            let number = record.and_then(|data| url_number(data.get("url")));
            let heading = number.map_or_else(|| format!("Created: {title}"), |number| format!("Created PR #{}: {title}", number_text(number)));
            let mut facts = vec![if record.and_then(|data| data.get("draft")) == Some(&Value::Bool(false)) { "Ready for review" } else { "Draft" }.into()];
            if let Some(url) = record.and_then(|data| word(data.get("url"), 2048)) { facts.push(url); }
            Some(summary(heading, facts))
        }
        "ci_rerun" => {
            let number = int(record.and_then(|data| data.get("pr")))?;
            let reruns = record?.get("reruns")?.as_array()?;
            Some(summary(format!("Re-run requested on PR #{}", number_text(number)), reruns.iter().take(4).filter_map(Value::as_str).map(|line| limit(line, 160)).filter(|line| !line.is_empty()).collect()))
        }
        "routine_propose" => {
            let state = word(record.and_then(|data| data.get("state")), 40)?;
            let cadence = record.and_then(|data| data.get("cadence")).and_then(Value::as_object);
            let schedule = cadence.filter(|cadence| cadence.contains_key("kind")).map_or_else(|| "Proposed schedule".into(), |cadence| cadence_label(cadence, once_label));
            let answer = match state.as_str() { "created" => format!("Approved: {}", if record.and_then(|data| data.get("enabled")) == Some(&Value::Bool(true)) { "enabled" } else { "disabled" }), "declined" => "Declined: nothing created".into(), "pending" => "Waiting for approval".into(), _ => limit(&state, 120) };
            Some(summary(record.and_then(|data| word(data.get("name"), 80)).unwrap_or_else(|| "Routine".into()), vec![schedule, answer]))
        }
        "role_propose" => {
            let field = |key: &str, max: usize| word(record.and_then(|data| data.get(key)), max);
            let state = field("state", 40)?;
            let action = field("action", 20).unwrap_or_else(|| "save".into());
            let target = field("harness", 64).filter(|_| action == "save").map(|harness| format!("{harness} · {}", field("model", 160).unwrap_or_else(|| "its default model".into())));
            let done = match action.as_str() { "remove" => "Removed from Settings", "starters" => "Added to Settings", _ => "Saved to Settings" };
            let status = match state.as_str() { "saved" => done.into(), "declined" => "Declined: nothing changed".into(), "failed" => "Approved, but not saved".into(), "pending" => "Waiting for approval".into(), "chat" => "In this chat only".into(), _ => limit(&state, 120) };
            let heading = if action == "starters" { "Starter roles".into() } else { format!("{} {}", if action == "remove" { "Remove role" } else { "Role" }, field("id", 64).unwrap_or_default()).trim().to_string() };
            Some(summary(heading, target.into_iter().chain([status]).collect()))
        }
        _ => None,
    }
}

/// The server's own old `pr_read` wording, and nothing that merely resembles it.
pub fn pr_read_summary(text: &str) -> Option<OrchCardSummary> {
    let lines = text.trim_end().split('\n').collect::<Vec<_>>();
    if lines.len() < 3 { return None; }
    let first = lines[0];
    if !first.starts_with('#') || first.as_bytes().get(1).is_none_or(|byte| !matches!(byte, b'1'..=b'9')) { return None; }
    let after = &first[1..];
    let digits = after.bytes().take_while(u8::is_ascii_digit).count();
    if after[digits..].strip_prefix(' ').is_none_or(|rest| rest.is_empty()) { return None; }
    let second = lines[1];
    let state = second.split(' ').next()?;
    if state.is_empty() || !state.bytes().all(|byte| byte.is_ascii_uppercase()) || !second.contains(" -> ") { return None; }
    if !(lines[2].starts_with("https://") || lines[2] == "No checks reported.") { return None; }
    let mut failed = 0;
    let mut pending = 0;
    let mut names = Vec::new();
    for line in &lines[2..] {
        let check = line.rsplit_once(": ").filter(|(_, state)| state.bytes().all(|byte| byte.is_ascii_alphabetic() || byte == b'_'));
        if let Some((name, status)) = check {
            if check_failed(status) { failed += 1; if names.len() < 3 { names.push(name); } } else { pending += 1; }
        } else if *line != "No checks reported." { pending += 1; }
    }
    let total = lines.len() - 3;
    let mut facts = vec![format!("{state}{}", if first.ends_with(" (draft)") { " (draft)" } else { "" }), format!("{}{}", plural(total, "check"), if failed > 0 { format!(": {failed} failed") } else if pending > 0 { format!(": {pending} pending") } else if total > 0 { ": all passing".into() } else { String::new() })];
    if !names.is_empty() { facts.push(format!("Failed: {}", limit(&names.join("; "), 160))); }
    Some(summary(first.strip_suffix(" (draft)").unwrap_or(first), facts))
}

fn legacy_card(tool: &str, output: &str, args: &Map<String, Value>, once_label: &str) -> Option<OrchCardSummary> {
    let text = output.trim();
    if tool == "pr_read" { return pr_read_summary(text); }
    if matches!(tool, "pr_create" | "ci_rerun") && text == "The person declined; nothing was pushed, re-run, or created." { return orchestration_card_of(tool, &json!({"state":"declined"}), once_label); }
    if tool == "pr_create" {
        let tail = text.strip_prefix("Created ")?;
        let raw = tail.split(|c: char| c == ' ').next().filter(|url| !url.is_empty())?;
        let url = raw.strip_suffix('.').unwrap_or(raw);
        let remainder = &tail[url.len()..];
        if !(remainder.starts_with(". ") || remainder.starts_with(" (draft). ")) { return None; }
        let title = word(args.get("title"), 160);
        let number = url_number(Some(&Value::String(url.into())));
        return Some(summary(match (number, title) { (None, None) => "Created pull request".into(), (number, title) => format!("Created PR #{}{}", number.map_or_else(|| "undefined".into(), number_text), title.map_or(String::new(), |title| format!(": {title}"))) }, vec![if text.contains("(draft)") { "Draft".into() } else { url.into() }]));
    }
    if tool == "ci_rerun" {
        let rest = text.strip_prefix("Re-run requested on #")?;
        let (digits, tail) = rest.split_once(":\n")?;
        if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) { return None; }
        return orchestration_card_of(tool, &json!({"pr":digits.parse::<f64>().ok()?,"reruns":tail.lines().take(4).collect::<Vec<_>>()}), once_label);
    }
    if matches!(tool, "pr_watch" | "pr_unwatch") {
        let url = if tool == "pr_watch" { text.strip_prefix("Watching ")?.split(' ').next()? } else { text.strip_prefix("Stopped watching ")?.rsplit_once('.')?.0 };
        if url.is_empty() { return None; }
        return Some(summary(format!("{}{}", if tool == "pr_watch" { "Watching" } else { "Stopped watching" }, url_number(Some(&Value::String(url.into()))).map_or_else(|| " pull request".into(), |number| format!(" PR #{}", number_text(number)))), vec![url.into()]));
    }
    if tool == "ci_logs" {
        let (name, log) = text.split_once(": ")?;
        let pr = int(args.get("pr"));
        return Some(OrchCardSummary { heading: pr.map_or_else(|| format!("CI log: {name}"), |pr| format!("CI log: PR #{} / {name}", number_text(pr))), facts: vec![if text.contains("characters of log omitted]") { "Log clipped: head and tail" } else { "CI failing-check output" }.into()], log: Some(log.into()) });
    }
    if tool == "routine_propose" {
        let state = if text.starts_with("Still waiting") { "pending" } else if text.starts_with("The person declined") || text.starts_with("Not added:") { "declined" } else if text.starts_with("The person accepted") { "created" } else { return None; };
        return orchestration_card_of(tool, &json!({"state":state,"enabled":state == "created" && text.contains("switched on"),"name":args.get("name"),"cadence":args.get("schedule")}), once_label);
    }
    if tool == "role_propose" {
        // The native server's own result words (it carries no marker), with the card's facts from the call's arguments.
        let state = if text.starts_with("Still waiting") { "pending" } else if text.starts_with("The person declined") { "declined" } else if text.starts_with("The person said yes") { "failed" } else if ["Saved the ", "Removed the ", "Added the "].iter().any(|start| text.starts_with(start)) { "saved" } else if text.starts_with("Made the ") { "chat" } else { return None; };
        return orchestration_card_of(tool, &json!({"state":state,"action":args.get("action"),"id":args.get("id"),"harness":args.get("harness"),"model":args.get("model")}), once_label);
    }
    None
}

/// Same function on a live item and every replayed one: marker data first, exact legacy words second.
pub fn orchestration_card(item: &ToolResult, once_label: &str) -> Option<OrchCardSummary> {
    let tool = orchestration_card_tool(&item.name)?;
    let data = marked_data(&item.output);
    let read_args = || serde_json::from_str::<Value>(&item.args).ok().and_then(|value| value.as_object().cloned()).unwrap_or_default();
    let args = read_args();
    let legacy = |output: &str| legacy_card(tool, output.trim(), &args, once_label);
    match data {
        Some(data) => orchestration_card_of(tool, &data, once_label).or_else(|| item.output.rfind(ORCH_CARD_MARKER).and_then(|at| legacy(&item.output[..at]))),
        None => legacy(&item.output),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn pr() -> Value { json!({"number":42,"title":"A tighter orchestration tool catalogue","state":"OPEN","isDraft":true,"url":"https://example.test/pull/42","checks":[{"name":"unit","state":"success"},{"name":"typecheck","state":"failure"},{"name":"UI","state":"pending"}]}) }

    #[test]
    fn reads_a_pr_and_its_real_check_counts() {
        assert_eq!(orchestration_card_of("pr_read", &pr(), ""), Some(summary("#42 A tighter orchestration tool catalogue", vec!["OPEN (draft)".into(), "3 checks: 1 failed".into(), "Failed: typecheck".into()])));
        for name in ["pr_read", "mcp__awui-orchestrate__pr_read", "awui-o-0123456789abcdef_pr_read"] { assert_eq!(orchestration_card_tool(name), Some("pr_read")); }
        assert_eq!(orchestration_card_tool("awui-o-no_underscore_pr_read"), None);
        assert_eq!(orchestration_card_tool("mcp__awui-other__pr_read"), None);
    }

    #[test]
    fn reports_ci_creation_routines_and_legacy_transcripts() {
        assert_eq!(orchestration_card_of("ci_logs", &json!({"pr":42,"check":"unit","log":"bad\n[awui: 80 characters of log omitted]"}), "").unwrap().facts, ["Log clipped: head and tail"]);
        assert_eq!(orchestration_card_of("pr_create", &json!({"title":"Fix","url":"https://example.test/pull/99","draft":true}), "").unwrap().heading, "Created PR #99: Fix");
        assert_eq!(orchestration_card_of("routine_propose", &json!({"name":"Lint","cadence":{"kind":"daily","hour":9,"minute":30},"state":"declined"}), "").unwrap().facts, ["every day at 09:30", "Declined: nothing created"]);
        assert_eq!(pr_read_summary("#42 Title (draft)\nOPEN main -> feature\nhttps://example.test/pull/42\nunit: success\nUI: failure").unwrap().facts, ["OPEN (draft)", "2 checks: 1 failed", "Failed: UI"]);
    }

    #[test]
    fn stays_bounded_and_refuses_unknown_data() {
        let mut data = pr();
        data["title"] = Value::String("x".repeat(1000));
        data["checks"] = json!([{"name":"y".repeat(20_000),"state":"failure"}]);
        assert!(serde_json::to_string(&orchestration_card_of("pr_read", &data, "")).unwrap().len() < 1000);
        assert_eq!(orchestration_card_of("ci_rerun", &json!({"pr":42,"notReruns":"instead"}), ""), None);
    }
}
