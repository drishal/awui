//! `src/web/waterfall.ts`: a turn's model steps, calls, and subagent runs on one rounded axis. Missing times
//! stay missing and `now` ends a live call. Tool labels and kind chips are explicit inputs from their TS modules.

use crate::{turns::{AssistantItem, ChatItem, Turn}, words::{format_duration, js_round, js_to_fixed}};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WaterfallKind { Thinking, Reply, Tool, Agent, Subagent }

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolKindChip {
    pub key: String,
    pub category: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub test: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub script: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WaterfallRow {
    pub id: String,
    pub label: String,
    pub kind: WaterfallKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chip: Option<ToolKindChip>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failed: Option<bool>,
    pub depth: u32,
    pub start: f64,
    pub end: f64,
    pub running: bool,
    pub slowest: bool,
    pub extra: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AxisTick { pub ms: f64, pub label: String }
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NiceAxis { pub total: f64, pub ticks: Vec<AxisTick> }
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Waterfall {
    pub rows: Vec<WaterfallRow>,
    pub total: f64,
    pub span: f64,
    pub ticks: Vec<AxisTick>,
}

pub fn nice_step(total: f64, target: f64) -> f64 {
    if !(total > 0.0) { return 1.0; }
    let raw = total / target;
    let pow = 10.0_f64.powf(raw.log10().floor());
    let f = raw / pow;
    (if f <= 1.0 { 1.0 } else if f <= 2.0 { 2.0 } else if f <= 5.0 { 5.0 } else { 10.0 }) * pow
}

pub fn tick_label(ms: f64, step: f64) -> String {
    if ms == 0.0 { return "0".into(); }
    if step >= 60_000.0 { return format!("{}m", unary_plus(js_to_fixed(ms / 60_000.0, 2))); }
    if ms >= 1000.0 { return format!("{} s", unary_plus(js_to_fixed(ms / 1000.0, 2))); }
    format!("{} ms", js_round(ms))
}

/// Unary plus on the `toFixed` string: the browser's labels have no fixed trailing zeros.
fn unary_plus(fixed: String) -> String { fixed.parse::<f64>().unwrap_or(0.0).to_string() }

pub fn nice_axis(total: f64) -> NiceAxis {
    if !(total > 0.0) { return NiceAxis { total: 0.0, ticks: vec![] }; }
    let step = nice_step(total, 5.0);
    let count = (total / step - 1e-9).ceil().max(0.0) as usize;
    let ticks = (0..=count).map(|i| {
        let ms = i as f64 * step;
        AxisTick { ms: js_round(ms * 1e6) / 1e6, label: tick_label(ms, step) }
    }).collect();
    NiceAxis { total: count as f64 * step, ticks }
}

pub fn at_label(ms: f64) -> String {
    if ms < 1000.0 { format!("{} ms", js_round(ms.max(0.0))) }
    else if ms < 60_000.0 { format!("{} s", js_to_fixed(ms / 1000.0, 1)) }
    else { format_duration(ms) }
}

pub fn row_name(row: &WaterfallRow) -> String {
    let mut parts = vec![row.label.clone(), format!("{} to {}", at_label(row.start), at_label(row.end))];
    if row.running { parts.push("still running".into()); }
    if row.slowest { parts.push("slowest call".into()); }
    if !row.extra.is_empty() { parts.push(row.extra.clone()); }
    parts.join(", ")
}

#[derive(Debug, Clone, PartialEq)]
struct RawRow {
    id: String,
    label: String,
    kind: WaterfallKind,
    chip: Option<ToolKindChip>,
    failed: Option<bool>,
    depth: u32,
    at: f64,
    end_at: f64,
    running: bool,
    extra: String,
}

fn run_extra(run: &Value) -> String {
    let mut parts = Vec::new();
    if let Some(tokens) = run.get("tokens").and_then(Value::as_f64) { parts.push(format!("{} tokens", crate::usage::short_tokens(tokens))); }
    if let Some(cost) = run.get("cost").and_then(Value::as_f64) { parts.push(crate::usage::dollars(cost, true)); }
    parts.join(" · ")
}

fn truncate_task(task: &str) -> String {
    // Strings stay whole Unicode scalars when JavaScript's UTF-16 slice would bisect a surrogate.
    if task.encode_utf16().count() <= 48 { return task.into(); }
    let mut units = 0;
    let mut end = 0;
    for (at, c) in task.char_indices() {
        if units + c.len_utf16() > 47 { break; }
        units += c.len_utf16();
        end = at + c.len_utf8();
    }
    format!("{}…", &task[..end])
}

fn step_row(item: &AssistantItem, answer: bool, now: f64) -> Option<RawRow> {
    let at = item.at?;
    if item.text.is_empty() && item.thinking.is_empty() { return None; }
    let (label, kind) = if !item.text.is_empty() && !item.thinking.is_empty() { (if answer { "Thinking and answer" } else { "Thinking and reply" }, WaterfallKind::Reply) }
        else if !item.text.is_empty() { (if answer { "Answer" } else { "Reply" }, WaterfallKind::Reply) } else { ("Thinking", WaterfallKind::Thinking) };
    Some(RawRow { id: item.id.clone(), label: label.into(), kind, chip: None, failed: None, depth: 0, at, end_at: if item.streaming { now } else { item.ended_at.unwrap_or(at).max(at) }, running: item.streaming, extra: "".into() })
}

/// `toolSentence` and `toolKind` are passed by the caller: the golden adapter computes them with the exact TS
/// helpers. Its `tools` object maps an item's id to `{label, chip}` and needs no harness process or wall clock.
pub fn turn_waterfall(turn: &Turn, tools: &Value, now: f64) -> Waterfall {
    let mut raw = Vec::new();
    let add_item = |item: &ChatItem, raw: &mut Vec<RawRow>| {
        match item {
            ChatItem::Assistant(item) => raw.extend(step_row(item, false, now)),
            ChatItem::Tool(item) => {
                let Some(at) = item.at else { return };
                let decoration = tools.get(&item.id);
                let label = decoration.and_then(|value| value.get("label")).and_then(Value::as_str).unwrap_or(&item.summary).to_string();
                let chip = decoration.and_then(|value| value.get("chip")).cloned().and_then(|value| serde_json::from_value(value).ok());
                let running = item.status == "running" && item.ended_at.is_none();
                raw.push(RawRow {
                    id: item.id.clone(), label, kind: if item.category == "agent" { WaterfallKind::Agent } else { WaterfallKind::Tool }, chip,
                    failed: Some(item.status == "error"), depth: 0, at, end_at: if running { now } else { item.ended_at.unwrap_or(at).max(at) }, running, extra: "".into(),
                });
                for run in item.extra.get("subagents").and_then(|subagents| subagents.get("runs")).and_then(Value::as_array).into_iter().flatten() {
                    let live = matches!(run.get("status").and_then(Value::as_str), Some("running" | "pending"));
                    let duration = run.get("durationMs").and_then(Value::as_f64).or_else(|| live.then_some((now - at).max(0.0)));
                    let Some(ms) = duration else { continue };
                    let task = run.get("task").and_then(Value::as_str).unwrap_or("").split_whitespace().collect::<Vec<_>>().join(" ");
                    let label = format!("{}{}", run.get("agent").and_then(Value::as_str).unwrap_or(""), if task.is_empty() { String::new() } else { format!(": {}", truncate_task(&task)) });
                    raw.push(RawRow {
                        id: format!("{}:{}", item.id, run.get("id").and_then(Value::as_str).unwrap_or("")), label, kind: WaterfallKind::Subagent,
                        chip: None, failed: None, depth: 1, at, end_at: at + ms, running: live && run.get("durationMs").and_then(Value::as_f64).is_none(), extra: run_extra(run),
                    });
                }
            }
            _ => {}
        }
    };
    for item in &turn.process { add_item(item, &mut raw); }
    if let Some(answer) = &turn.answer { raw.extend(step_row(answer, true, now)); }
    for item in &turn.work_after { add_item(item, &mut raw); }
    if raw.is_empty() { return Waterfall { rows: vec![], total: 0.0, span: 0.0, ticks: vec![] }; }
    let origin = raw.iter().map(|row| row.at).fold(turn.prompt.as_ref().and_then(|prompt| prompt.at).unwrap_or(f64::INFINITY), f64::min);
    let ended = raw.iter().map(|row| row.end_at).fold(if turn.live { now } else { turn.ended_at.unwrap_or(0.0) }, f64::max);
    let axis = nice_axis((ended - origin).max(1.0));
    let calls: Vec<&RawRow> = raw.iter().filter(|row| row.depth == 0 && matches!(row.kind, WaterfallKind::Tool | WaterfallKind::Agent)).collect();
    let mut slowest_id: Option<String> = None;
    if calls.len() >= 2 {
        let mut best = 0.0;
        let mut second = 0.0;
        for row in calls {
            let took = row.end_at - row.at;
            if took > best { second = best; best = took; slowest_id = Some(row.id.clone()); }
            else if took > second { second = took; }
        }
        if best < second * 1.2 { slowest_id = None; }
    }
    let rows = raw.into_iter().map(|row| WaterfallRow {
        start: row.at - origin, end: row.end_at - origin, slowest: Some(row.id.as_str()) == slowest_id.as_deref(),
        id: row.id, label: row.label, kind: row.kind, chip: row.chip, failed: row.failed, depth: row.depth, running: row.running, extra: row.extra,
    }).collect();
    Waterfall { rows, span: (ended - origin).max(0.0), total: axis.total, ticks: axis.ticks }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::turns::{build_turns, ChatStatus};

    const T0: f64 = 1_000_000.0;
    fn item(value: Value) -> ChatItem { serde_json::from_value(value).unwrap() }
    fn user(at: Option<f64>) -> ChatItem { item(serde_json::json!({"kind": "user", "id": "u", "text": "go", "at": at})) }
    fn tool(id: &str, at: f64, ended: Option<f64>, extra: Value) -> ChatItem {
        let mut value = serde_json::json!({"kind": "tool", "id": id, "name": "bash", "args": "{\"command\":\"npm test\"}", "status": if ended.is_some() { "done" } else { "running" }, "output": "", "truncated": false, "category": "command", "summary": "npm test", "paths": [], "at": at});
        if let Some(ended) = ended { value["endedAt"] = ended.into(); }
        value.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        item(value)
    }
    fn answer(at: f64, ended: f64) -> crate::turns::AssistantItem {
        serde_json::from_value(serde_json::json!({"kind": "assistant", "id": "a", "text": "Done.", "thinking": "", "streaming": false, "at": at, "endedAt": ended})).unwrap()
    }
    fn decoration(ids: &[&str]) -> Value { serde_json::json!(ids.iter().map(|id| (id.to_string(), serde_json::json!({"label": "Ran npm test", "chip": {"key": "command", "category": "command"}}))).collect::<serde_json::Map<_, _>>()) }

    #[test]
    fn steps_choose_a_round_axis() {
        assert_eq!(nice_step(38_200.0, 5.0), 10_000.0);
        assert_eq!(nice_step(900.0, 5.0), 200.0);
        assert_eq!(nice_step(12.0, 5.0), 5.0);
        assert_eq!(nice_axis(38_200.0).total, 40_000.0);
        assert_eq!(nice_axis(38_200.0).ticks.iter().map(|tick| tick.label.as_str()).collect::<Vec<_>>(), vec!["0", "10 s", "20 s", "30 s", "40 s"]);
        assert_eq!(nice_axis(900.0).ticks.iter().map(|tick| tick.label.as_str()).collect::<Vec<_>>(), vec!["0", "200 ms", "400 ms", "600 ms", "800 ms", "1 s"]);
        assert_eq!(nice_axis(0.0), NiceAxis { total: 0.0, ticks: vec![] });
        assert_eq!(tick_label(120_000.0, 60_000.0), "2m");
        assert_eq!(tick_label(1500.0, 500.0), "1.5 s");
    }

    #[test]
    fn rows_use_turn_order_and_mark_only_a_clear_slowest() {
        let mut turn = build_turns(vec![user(Some(T0)), tool("t1", T0 + 400.0, Some(T0 + 38_600.0), serde_json::json!({})), tool("t2", T0 + 38_700.0, Some(T0 + 38_900.0), serde_json::json!({}))], ChatStatus::Idle, None).remove(0);
        turn.answer = Some(answer(T0 + 39_000.0, T0 + 40_000.0));
        let w = turn_waterfall(&turn, &decoration(&["t1", "t2"]), T0 + 99_000.0);
        assert_eq!(w.rows.iter().map(|row| (row.kind, row.start, row.end, row.slowest)).collect::<Vec<_>>(), vec![(WaterfallKind::Tool, 400.0, 38_600.0, true), (WaterfallKind::Tool, 38_700.0, 38_900.0, false), (WaterfallKind::Reply, 39_000.0, 40_000.0, false)]);
        assert_eq!(w.rows[0].label, "Ran npm test");
        assert_eq!(w.total, 40_000.0);
        assert_eq!(row_name(&w.rows[0]), "Ran npm test, 400 ms to 38.6 s, slowest call");
    }

    #[test]
    fn a_lone_call_is_not_called_slowest() {
        let turn = build_turns(vec![user(Some(T0)), tool("t1", T0 + 10.0, Some(T0 + 900.0), serde_json::json!({}))], ChatStatus::Idle, None).remove(0);
        assert!(!turn_waterfall(&turn, &decoration(&["t1"]), T0 + 1000.0).rows.iter().any(|row| row.slowest));
    }

    #[test]
    fn an_open_call_ends_at_now() {
        let turn = build_turns(vec![user(Some(T0)), tool("t1", T0 + 1000.0, None, serde_json::json!({}))], ChatStatus::Running, None).remove(0);
        let w = turn_waterfall(&turn, &decoration(&["t1"]), T0 + 6000.0);
        assert!(w.rows[0].running && w.rows[0].start == 1000.0 && w.rows[0].end == 6000.0 && w.total == 6000.0);
        assert!(row_name(&w.rows[0]).contains("still running"));
    }

    #[test]
    fn undated_items_leave_an_empty_waterfall() {
        let turn = build_turns(vec![user(None), tool("t1", 0.0, Some(1.0), serde_json::json!({"at": Value::Null}))], ChatStatus::Idle, None).remove(0);
        assert_eq!(turn_waterfall(&turn, &Value::Null, T0), Waterfall { rows: vec![], total: 0.0, span: 0.0, ticks: vec![] });
    }

    #[test]
    fn keeps_the_actual_span_under_the_rounded_axis() {
        let turn = build_turns(vec![user(None), tool("t1", 0.0, Some(1.7), serde_json::json!({}))], ChatStatus::Idle, None).remove(0);
        let w = turn_waterfall(&turn, &decoration(&["t1"]), T0);
        assert!(w.span > 0.0 && w.total >= w.span);
    }

    #[test]
    fn subagent_rows_only_use_reported_tokens_and_cost() {
        let call = tool("t1", T0 + 500.0, Some(T0 + 20_500.0), serde_json::json!({"category": "agent", "summary": "scout the repo", "subagents": {"runs": [
            {"id": "r1", "agent": "scout", "task": "find   the\nentry point", "status": "done", "durationMs": 12000, "tokens": 12400, "cost": 0.04},
            {"id": "r2", "agent": "worker", "task": "", "status": "done", "durationMs": 8000},
            {"id": "r3", "agent": "late", "task": "x", "status": "done"},
        ]}}));
        let mut turn = build_turns(vec![user(Some(T0)), call], ChatStatus::Idle, None).remove(0);
        turn.answer = Some(answer(T0 + 21_000.0, T0 + 21_500.0));
        let w = turn_waterfall(&turn, &serde_json::json!({"t1": {"label": "Ran 3 agents", "chip": {"key": "agent", "category": "agent"}}}), T0 + 30_000.0);
        let subs: Vec<&WaterfallRow> = w.rows.iter().filter(|row| row.depth == 1).collect();
        assert_eq!(subs.iter().map(|row| (row.label.as_str(), row.start, row.end, row.extra.as_str())).collect::<Vec<_>>(), vec![("scout: find the entry point", 500.0, 12_500.0, "12k tokens · $0.04"), ("worker", 500.0, 8500.0, "")]);
        assert_eq!(w.rows[0].kind, WaterfallKind::Agent);
    }

    #[test]
    fn names_thinking_and_replies_and_preserves_chips() {
        let mut turn = build_turns(vec![user(Some(T0)), serde_json::from_value(serde_json::json!({"kind": "assistant", "id": "k", "text": "", "thinking": "hm", "streaming": false, "at": T0 + 100.0, "endedAt": T0 + 900.0})).unwrap()], ChatStatus::Idle, None).remove(0);
        turn.answer = Some(answer(T0 + 1000.0, T0 + 1500.0));
        let w = turn_waterfall(&turn, &Value::Null, T0 + 2000.0);
        assert_eq!(w.rows.iter().map(|row| row.label.as_str()).collect::<Vec<_>>(), vec!["Thinking", "Answer"]);
        let turn = build_turns(vec![user(Some(T0)), tool("p", T0 + 100.0, Some(T0 + 200.0), serde_json::json!({"category": "other"})), tool("b", T0 + 300.0, Some(T0 + 400.0), serde_json::json!({"status": "error"}))], ChatStatus::Idle, None).remove(0);
        let w = turn_waterfall(&turn, &serde_json::json!({"p": {"label": "Updated the plan", "chip": {"key": "plan", "category": "other", "plan": true}}, "b": {"label": "Couldn't run npm test", "chip": {"key": "command", "category": "command"}}}), T0 + 700.0);
        assert_eq!(w.rows[0].chip.as_ref().unwrap().plan, Some(true));
        assert_eq!(w.rows[1].failed, Some(true));
        assert_eq!(w.rows[1].chip.as_ref().unwrap().category, "command");
    }

    #[test]
    fn labels_moments() { assert_eq!([412.0, 38_200.0, 125_000.0].map(at_label), ["412 ms", "38.2 s", "2m 5s"]); }
}
