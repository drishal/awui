//! One delegation call's runs as the web draws them (`Subagents.tsx`): the run
//! fields a row expands onto, and the words its head and meta carry. The fold's
//! `AgentRun` keeps only name/task/meta for the process card; the typed tool
//! record keeps the whole `SubagentsInfo`, and native clients read it from here.

use serde_json::Value;

/// A run's state, in the web's words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunStatus {
    Pending,
    Running,
    Done,
    Failed,
    Stopped,
}

impl RunStatus {
    /// The status word the web shows ("Queued", "Running", …).
    pub fn label(self) -> &'static str {
        match self {
            RunStatus::Pending => "Queued",
            RunStatus::Running => "Running",
            RunStatus::Done => "Done",
            RunStatus::Failed => "Failed",
            RunStatus::Stopped => "Stopped",
        }
    }

    fn parse(text: &str) -> Self {
        match text {
            "running" => RunStatus::Running,
            "done" => RunStatus::Done,
            "failed" => RunStatus::Failed,
            "stopped" => RunStatus::Stopped,
            _ => RunStatus::Pending,
        }
    }
}

/// One delegated run, whole.
#[derive(Clone, Debug, PartialEq)]
pub struct RunView {
    /// Stable within the call (omp's name, else its launch index).
    pub id: String,
    /// Its agent type (scout, worker, general-purpose).
    pub agent: String,
    /// The brief it was given.
    pub task: String,
    pub status: RunStatus,
    pub model: Option<String>,
    pub tool_count: Option<u64>,
    pub tokens: Option<f64>,
    pub cost: Option<f64>,
    pub duration_ms: Option<f64>,
    /// While it runs: its latest tool calls, newest last.
    pub activity: Vec<String>,
    /// Its final answer (bounded by the server).
    pub output: Option<String>,
    pub error: Option<String>,
    /// Its own transcript is readable through the agent-transcript route.
    pub transcript: bool,
}

/// A delegation call's runs, with how they were launched.
#[derive(Clone, Debug, PartialEq)]
pub struct RunsInfo {
    pub mode: Option<String>,
    pub background: bool,
    pub runs: Vec<RunView>,
}

/// The card head's mode word: a chain says so, several or parallel runs are
/// "Parallel", one run is "Single".
pub fn mode_word(info: &RunsInfo) -> &'static str {
    match info.mode.as_deref() {
        Some("chain") => "Chain",
        Some("parallel") => "Parallel",
        _ if info.runs.len() > 1 => "Parallel",
        _ => "Single",
    }
}

/// How many runs are done, for the head's "done/total done".
pub fn done_count(info: &RunsInfo) -> usize {
    info.runs.iter().filter(|run| run.status == RunStatus::Done).count()
}

/// Parse the typed record's `subagents` value (`ToolItem.subagents`).
pub fn parse_runs(info: &Value) -> Option<RunsInfo> {
    let runs = info.get("runs")?.as_array()?;
    let named = |run: &Value| -> RunView {
        let text = |key: &str| run.get(key).and_then(Value::as_str).filter(|value| !value.is_empty()).map(str::to_string);
        RunView {
            id: text("id").unwrap_or_default(),
            agent: text("agent").unwrap_or_else(|| "agent".into()),
            task: text("task").unwrap_or_default(),
            status: RunStatus::parse(run.get("status").and_then(Value::as_str).unwrap_or("")),
            model: text("model"),
            tool_count: run.get("toolCount").and_then(Value::as_u64),
            tokens: run.get("tokens").and_then(Value::as_f64),
            cost: run.get("cost").and_then(Value::as_f64),
            duration_ms: run.get("durationMs").and_then(Value::as_f64),
            activity: run.get("activity").and_then(Value::as_array).map_or_else(Vec::new, |items| items.iter().filter_map(Value::as_str).map(str::to_string).collect()),
            output: text("output"),
            error: text("error"),
            transcript: run.get("transcript").and_then(Value::as_bool).unwrap_or(false),
        }
    };
    Some(RunsInfo {
        mode: info.get("mode").and_then(Value::as_str).filter(|value| !value.is_empty()).map(str::to_string),
        background: info.get("background").and_then(Value::as_bool).unwrap_or(false),
        runs: runs.iter().take(64).map(named).collect(),
    })
}

/// omp names a run (CrookedThrush); a launch index or a session id is not a name.
pub fn named_run(id: &str) -> bool {
    !id.is_empty() && !id.bytes().all(|byte| byte.is_ascii_digit()) && !(id.len() == 36 && id.bytes().all(|byte| byte.is_ascii_hexdigit() || byte == b'-'))
}

/// The brief's first line as the row shows it: heading marks stripped, boilerplate lines skipped.
pub fn first_line(task: &str) -> String {
    task.lines()
        .map(|line| line.trim_start_matches('#').trim().to_string())
        .find(|line| !line.is_empty() && !eq_ignore_ascii_case(line.trim_end_matches(':'), "complete assignment thoroughly") && !eq_ignore_ascii_case(line, "target"))
        .unwrap_or_default()
}

fn eq_ignore_ascii_case(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).all(|(x, y)| x.eq_ignore_ascii_case(&y))
}

/// The web's token count word: "1.5M", "2.3k", else the count.
pub fn tokens_word(n: f64) -> String {
    if n >= 1_000_000.0 {
        format!("{}M", fixed1(n / 1_000_000.0))
    } else if n >= 1_000.0 {
        format!("{}k", fixed1(n / 1_000.0))
    } else {
        crate::words::js_number_to_string(n)
    }
}

fn fixed1(value: f64) -> String {
    // JS `toFixed(1)` rounds half away from zero at the digit; Rust's `{:.1}` rounds half to even.
    format!("{:.1}", (value * 10.0).round() / 10.0)
}

/// The web's cost word: under a cent, four places; else two.
pub fn cost_word(cost: f64) -> String {
    if cost < 0.01 {
        format!("${:.4}", (cost * 10_000.0).round() / 10_000.0)
    } else {
        format!("${:.2}", (cost * 100.0).round() / 100.0)
    }
}

/// A run row's trailing facts ("1 tool · 2.3k tok · 1s · $0.0012").
pub fn meta(run: &RunView) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(count) = run.tool_count.filter(|count| *count > 0) {
        out.push(if count == 1 { "1 tool".into() } else { format!("{count} tools") });
    }
    if let Some(tokens) = run.tokens.filter(|tokens| *tokens > 0.0) {
        out.push(format!("{} tok", tokens_word(tokens)));
    }
    if let Some(duration) = run.duration_ms.filter(|duration| *duration > 0.0) {
        out.push(crate::words::format_duration(duration));
    }
    if let Some(cost) = run.cost.filter(|cost| *cost > 0.0) {
        out.push(cost_word(cost));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn recorded() -> Value {
        // The recorded `subagents` chat's delegation call (tests/fixtures/chats/subagents.json).
        json!({"mode":"parallel","runs":[
            {"agent":"scout","cost":0.0012,"durationMs":1200,"id":"0","model":"fake/echo","output":"`src/server.ts:13` calls `listen(port, host)`.","status":"done","task":"Find where the server starts listening.\n\nReport the file and line.","tokens":2340,"toolCount":1,"transcript":true},
            {"agent":"worker","cost":0.0012,"durationMs":0,"id":"1","model":"fake/echo","output":"The server reads its config, then listens.","status":"done","task":"Summarize the startup path in two sentences.","tokens":2340,"toolCount":1,"transcript":true},
        ]})
    }

    #[test]
    fn parses_the_recorded_runs_whole() {
        let info = parse_runs(&recorded()).unwrap();
        assert_eq!(mode_word(&info), "Parallel");
        assert_eq!(done_count(&info), 2);
        assert!(!info.background);
        let scout = &info.runs[0];
        assert_eq!(scout.id, "0");
        assert_eq!(scout.agent, "scout");
        assert_eq!(scout.status, RunStatus::Done);
        assert_eq!(scout.model.as_deref(), Some("fake/echo"));
        assert!(scout.transcript);
        assert_eq!(meta(scout), ["1 tool", "2.3k tok", "1s", "$0.0012"]);
        // A zero duration and its cost still read: 0 ms is no duration fact, the cost is.
        assert_eq!(meta(&info.runs[1]), ["1 tool", "2.3k tok", "$0.0012"]);
        assert_eq!(first_line(&scout.task), "Find where the server starts listening.");
    }

    #[test]
    fn mode_and_status_words_follow_the_web() {
        let one = parse_runs(&json!({"runs":[{"id":"CrookedThrush","agent":"scout","task":"# Scout the repo\nComplete assignment thoroughly:","status":"running","activity":["read src/main.rs"]}]})).unwrap();
        assert_eq!(mode_word(&one), "Single");
        let run = &one.runs[0];
        assert_eq!(run.status.label(), "Running");
        assert_eq!(run.activity, ["read src/main.rs"]);
        assert!(named_run(&run.id));
        assert_eq!(first_line(&run.task), "Scout the repo");
        let chain = parse_runs(&json!({"mode":"chain","background":true,"runs":[]})).unwrap();
        assert_eq!(mode_word(&chain), "Chain");
        assert!(chain.background);
        assert_eq!(RunStatus::Pending.label(), "Queued");
        assert_eq!(RunStatus::Stopped.label(), "Stopped");
    }

    #[test]
    fn names_indices_and_uuids_are_not_names() {
        assert!(!named_run("0"));
        assert!(!named_run("12"));
        assert!(!named_run(""));
        assert!(!named_run("1c0a1a25-51f0-4e84-b966-634ba0f7606f"));
        assert!(named_run("bg_3"));
        assert!(named_run("CrookedThrush"));
    }

    #[test]
    fn first_line_skips_boilerplate_and_strips_headings() {
        assert_eq!(first_line(""), "");
        assert_eq!(first_line("Target\nFind the bug"), "Find the bug");
        assert_eq!(first_line("##\n### Deep heading"), "Deep heading");
        assert_eq!(first_line("complete assignment thoroughly:\nDo it"), "Do it");
    }

    #[test]
    fn token_and_cost_words_match_the_web_rounding() {
        assert_eq!(tokens_word(999.0), "999");
        assert_eq!(tokens_word(1_500.0), "1.5k");
        assert_eq!(tokens_word(1_500_000.0), "1.5M");
        assert_eq!(tokens_word(2_340.0), "2.3k");
        assert_eq!(cost_word(0.0012), "$0.0012");
        assert_eq!(cost_word(1.5), "$1.50");
        assert_eq!(cost_word(0.125), "$0.13");
    }
}
