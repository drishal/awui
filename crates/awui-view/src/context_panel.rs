//! Pure selectors for the right-hand context panel, ported from `src/web/context-panel.ts`.
//! Native callers supply the snapshot and related project records. Turn placement uses `turns`;
//! no DOM, server call, or client-owned approval is involved.

use crate::session_groups::ChatLineage;
use crate::turns::{ChatItem, Turn, build_turns, turn_of_tool};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, HashMap};

pub const SECTION_IDS: [&str; 10] = ["chapters", "agents", "tasks", "jobs", "sideChats", "questions", "races", "opinions", "review", "memory"];
pub const CONTEXT_LABELS: [(&str, &str); 10] = [
    ("chapters", "Chapters"), ("agents", "Agents and lineage"), ("tasks", "Delegated work"), ("jobs", "Background jobs"),
    ("sideChats", "Side chats"), ("questions", "Questions and permissions"), ("races", "Comparisons and races"),
    ("opinions", "Second opinions"), ("review", "Review comments"), ("memory", "Context and usage"),
];
const CARD_ROWS: usize = 8;

/// Keep only boolean folds for sections this selector knows.
pub fn validated_folds(raw: &BTreeMap<String, Value>) -> BTreeMap<String, bool> {
    SECTION_IDS.iter().filter_map(|id| raw.get(*id).and_then(Value::as_bool).map(|folded| ((*id).into(), folded))).collect()
}

/// One delegated subagent, deduplicated by its reported run reference.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunSummary {
    pub key: String,
    pub tool_id: String,
    pub id: String,
    pub label: String,
    pub agent: String,
    pub status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub activity: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failed: Option<bool>,
}

/// One background job, scoped by the call whose report carries it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JobSummary {
    pub key: String,
    pub tool_id: String,
    pub id: String,
    pub kind: String,
    pub label: String,
    pub status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

fn subagent_runs(item: &ChatItem) -> Option<&Vec<Value>> {
    match item { ChatItem::Tool(item) => item.extra.get("subagents")?.get("runs")?.as_array(), _ => None }
}
fn jobs(item: &ChatItem) -> Option<&Vec<Value>> {
    match item { ChatItem::Tool(item) => item.extra.get("jobs")?.as_array(), _ => None }
}
fn text(value: &Value, key: &str) -> String { value.get(key).and_then(Value::as_str).unwrap_or("").into() }

/// Keep each run's latest meaningful state while retaining its first map position.
pub fn run_entries(items: &[ChatItem]) -> Vec<RunSummary> {
    let mut by_key = HashMap::<String, RunSummary>::new();
    let mut order = Vec::<String>::new();
    for item in items {
        let Some(runs) = subagent_runs(item) else { continue };
        for run in runs {
            let id = text(run, "id");
            let key = run.get("ref").and_then(Value::as_str).map_or_else(|| id.clone(), str::to_string);
            let status = text(run, "status");
            let label = text(run, "task");
            if let Some(previous) = by_key.get(&key) {
                if previous.status == status && previous.label == label { continue; }
            } else { order.push(key.clone()); }
            let activity = run.get("activity").and_then(Value::as_array).and_then(|values| values.first()).and_then(Value::as_str).map(str::to_string);
            by_key.insert(key.clone(), RunSummary { key, tool_id: item.id().into(), id, label, agent: text(run, "agent"), status, activity, failed: run.get("error").and_then(Value::as_str).filter(|error| !error.is_empty()).map(|_| true) });
        }
    }
    order.into_iter().filter_map(|key| by_key.remove(&key)).collect()
}

/// Keep each call/job pair's latest state change; a rename alone does not replace a settled status.
pub fn job_entries(items: &[ChatItem]) -> Vec<JobSummary> {
    let mut by_key = HashMap::<String, JobSummary>::new();
    let mut order = Vec::<String>::new();
    for item in items {
        let Some(jobs) = jobs(item) else { continue };
        for job in jobs {
            let key = format!("{}/{}", item.id(), text(job, "id"));
            let status = text(job, "status");
            if let Some(previous) = by_key.get(&key) {
                if previous.status == status { continue; }
            } else { order.push(key.clone()); }
            let title = text(job, "title");
            let label = if !title.is_empty() { title } else { text(job, "label") };
            by_key.insert(key.clone(), JobSummary { key, tool_id: item.id().into(), id: text(job, "id"), kind: text(job, "kind"), label, status, detail: job.get("output").and_then(Value::as_str).map(|output| output.split('\n').next().unwrap_or("").into()) });
        }
    }
    order.into_iter().filter_map(|key| by_key.remove(&key)).collect()
}

/// A failed job wants attention only while its originating call is in the newest turn.
pub fn job_in_latest_turn(job: &JobSummary, turns: &[Turn]) -> bool {
    !turns.is_empty() && turn_of_tool(turns, &job.tool_id) == Some((turns.len() - 1) as f64)
}

/// Build the idle status turns this selector needs to place background job calls.
pub fn turns_of_items(items: &[ChatItem]) -> Vec<Turn> { build_turns(items.to_vec(), crate::turns::ChatStatus::Idle, None) }

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct DelegatedTaskView {
    pub id: String,
    pub child_chat_id: Option<String>,
    pub title: String,
    pub harness_id: String,
    pub state: String,
    pub outcome: Option<String>,
    pub reviewable: bool,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// Count delegated work that has no result to read yet.
pub fn task_attention(tasks: &[DelegatedTaskView]) -> usize { tasks.iter().filter(|task| task.state != "result_available").count() }

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ContextPriority { Requests, Work, Status }

/// The three independent categories of the header's one priority badge. Status is never added to work.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContextSummary {
    pub requests: usize,
    pub work: usize,
    pub status: usize,
    pub priority: Option<ContextPriority>,
    pub count: usize,
    pub name: String,
    pub description: String,
}

/// The exact inputs of `context_summary`: the active snapshot plus the separately computed hidden-status count.
pub fn context_summary(chat: &PanelChat, hidden_status: usize) -> ContextSummary {
    summary_of(&chat.items, chat.pending.len(), chat.delegated.as_deref().unwrap_or_default(), chat.side_chats.as_deref().unwrap_or_default(), hidden_status)
}

/// The same summary over items already typed: the header asks on every draw, and typing a long chat again each time was most of the draw.
pub fn summary_of(items: &[ChatItem], requests: usize, delegated: &[DelegatedTaskView], side_chats: &[SideChatSummary], hidden_status: usize) -> ContextSummary {
    let work = task_attention(delegated)
        + run_entries(items).iter().filter(|run| matches!(run.status.as_str(), "running" | "pending")).count()
        + job_entries(items).iter().filter(|job| job.status == "running").count()
        + side_chats.iter().filter(|side| side_chat_wants_attention(side)).count();
    let (priority, count, suffix) = if requests > 0 {
        (Some(ContextPriority::Requests), requests, format!("{} awaiting your answer", count_words(requests, "request")))
    } else if work > 0 {
        (Some(ContextPriority::Work), work, format!("{work} active"))
    } else if hidden_status > 0 {
        (Some(ContextPriority::Status), hidden_status, format!("{hidden_status} in status"))
    } else {
        (None, 0, String::new())
    };
    let mut descriptions = Vec::new();
    if requests > 0 { descriptions.push(format!("{} awaiting your answer", count_words(requests, "request"))); }
    if work > 0 { descriptions.push(count_words(work, "active work item")); }
    if hidden_status > 0 { descriptions.push(count_words(hidden_status, "hidden status item")); }
    ContextSummary { requests, work, status: hidden_status, priority, count, name: suffix, description: descriptions.join("; ") }
}

/// One exact number and its correctly inflected unit, shared by the header and its description.
pub fn count_words(count: usize, singular: &str) -> String { format!("{count} {singular}{}", if count == 1 { "" } else { "s" }) }

/// The badge caps only its visible count; the accessible text retains the real total.
pub fn summary_badge(count: usize) -> String { if count > 9 { "9+".into() } else { count.to_string() } }

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageAction { pub label: String, pub percent: Option<f64> }

/// An actual context report also opens from the header when a replacement request hides the composer ring.
pub fn usage_action(context: Option<&ContextUsage>) -> Option<UsageAction> {
    let context = context?;
    let has_figure = context.percent.is_some_and(|percent| percent >= 0.5);
    let label = context.percent.filter(|_| has_figure).map_or_else(|| "Open context and model usage".into(), |percent| format!("Context used: {}% of {}", crate::words::js_number_to_string(crate::words::js_round(percent)), token_count(context.window)));
    Some(UsageAction { label, percent: context.percent.filter(|_| has_figure) })
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RaceSummary {
    pub id: String,
    pub workspace_id: String,
    pub prompt: String,
    pub winner_chat_id: Option<String>,
    pub members: Vec<RaceMember>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RaceMember {
    pub status: String,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}
pub fn race_count(races: Option<&[RaceSummary]>, workspace_id: &str) -> usize {
    races.unwrap_or_default().iter().filter(|race| race.workspace_id == workspace_id && race.winner_chat_id.is_none()).count()
}

/// A row's status in both colour tone and words.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatusReadout { pub tone: String, pub word: String }
fn readout(tone: &str, word: &str) -> StatusReadout { StatusReadout { tone: tone.into(), word: word.into() } }
pub fn run_readout(status: &str) -> StatusReadout {
    match status { "pending" => readout("waiting", "Queued"), "running" => readout("working", "Working"), "done" => readout("done", "Done"), "failed" => readout("failed", "Failed"), "stopped" => readout("quiet", "Stopped"), _ => readout("quiet", "Unknown") }
}
pub fn side_chat_readout(status: &str) -> StatusReadout {
    match status { "running" => readout("working", "Running"), "done" => readout("done", "Done"), "error" => readout("failed", "Error"), "needs_attention" => readout("waiting", "Needs attention"), _ => readout("quiet", "Unknown") }
}
pub fn job_readout(status: &str) -> StatusReadout { run_readout(status) }

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SideChatSummary {
    pub id: String,
    pub title: String,
    pub status: String,
    pub interrupted: bool,
    pub read_only: bool,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}
pub fn side_chat_wants_attention(side: &SideChatSummary) -> bool { matches!(side.status.as_str(), "running" | "needs_attention") }

/// The protocol's result availability does not describe success by itself.
pub fn task_readout(task: &DelegatedTaskView) -> StatusReadout {
    match task.state.as_str() {
        "working" => readout("working", "Working"),
        "waiting_for_user" => readout("waiting", "Waiting for you"),
        "waiting_for_children" => readout("waiting", "Waiting"),
        "result_available" => match task.outcome.as_deref() {
            Some("failed") => readout("failed", "Failed"), Some("cancelled") => readout("quiet", "Cancelled"), Some("interrupted") => readout("quiet", "Interrupted"), _ => readout("done", "Done"),
        },
        _ => readout("quiet", "Unknown"),
    }
}

/// The project's branch and its changed file and line counts.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct GitStatus {
    pub branch: Option<String>,
    pub head: Option<String>,
    pub operation: Option<String>,
    pub files: Vec<Value>,
    pub more: usize,
    pub added: f64,
    pub removed: f64,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GitSummary {
    pub branch: String,
    pub files: usize,
    pub operation: Option<String>,
    pub added: f64,
    pub removed: f64,
}
pub fn git_summary(status: Option<&GitStatus>) -> Option<GitSummary> {
    let status = status?;
    Some(GitSummary { branch: status.branch.clone().unwrap_or_else(|| format!("detached at {}", status.head.as_deref().unwrap_or("?"))), files: status.files.len() + status.more, operation: status.operation.clone(), added: status.added, removed: status.removed })
}
pub fn git_summary_line(status: Option<&GitStatus>) -> Option<String> {
    let summary = git_summary(status)?;
    let files = if summary.files == 0 { "clean".into() } else { format!("{} {} +{} −{}", summary.files, if summary.files == 1 { "file" } else { "files" }, crate::words::js_number_to_string(summary.added), crate::words::js_number_to_string(summary.removed)) };
    let operation = summary.operation.as_ref().filter(|operation| !operation.is_empty()).map_or_else(String::new, |operation| format!(" · {operation} in progress"));
    Some(format!("{}{} · {files}", summary.branch, operation))
}

/// A context figure as the panel writes it, never a raw six-digit number.
pub fn token_count(value: Option<f64>) -> String {
    let Some(value) = value else { return "unknown".into() };
    if value < 1_000.0 { crate::words::js_number_to_string(value) }
    else if value < 10_000.0 { format!("{}k", crate::words::js_to_fixed(value / 1_000.0, 1)) }
    else if value < 1_000_000.0 { format!("{}k", crate::words::js_number_to_string(crate::words::js_round(value / 1_000.0))) }
    else { format!("{}M", crate::words::js_to_fixed(value / 1_000_000.0, 1)) }
}

/// A target tells a client which screen owns the row.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "kind", rename_all_fields = "camelCase")]
pub enum ContextTarget {
    Chat { chat_id: String }, Side { side_id: String }, Tool { tool_id: String }, Review { thread_id: String }, Race { race_id: String },
    #[serde(rename = "usage")] Usage,
    #[serde(rename = "questions")] Questions,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContextCardRow {
    pub key: String,
    pub title: String,
    pub meta: String,
    pub status: StatusReadout,
    pub target: ContextTarget,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub task_id: Option<String>,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ContextCard {
    pub id: String,
    pub label: String,
    pub count: usize,
    pub attention: Value,
    pub rows: Vec<ContextCardRow>,
}
fn card(id: &str, count: usize, attention: &str, rows: Vec<ContextCardRow>) -> ContextCard {
    let label = CONTEXT_LABELS.iter().find(|(key, _)| *key == id).map_or("", |(_, label)| *label);
    let attention = if attention == "false" { Value::Bool(false) } else { Value::String(attention.into()) };
    ContextCard { id: id.into(), label: label.into(), count, attention, rows }
}
fn row(key: String, title: String, meta: String, status: StatusReadout, target: ContextTarget) -> ContextCardRow {
    ContextCardRow { key, title, meta, status, target, note: None, task_id: None }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SecondOpinion {
    pub id: String,
    pub turn: f64,
    pub to: String,
    pub chat_id: String,
    pub ask: String,
    pub report: Option<String>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ReviewThread {
    pub id: String,
    pub anchor: ReviewAnchor,
    pub notes: Vec<ReviewNote>,
    pub status: String,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ReviewAnchor {
    pub path: String,
    pub line: Option<f64>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ReviewNote {
    pub text: String,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct InteractionRequest {
    pub id: String,
    pub kind: String,
    pub title: String,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ContextUsage {
    pub percent: Option<f64>,
    pub tokens: Option<f64>,
    pub window: Option<f64>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PanelChat {
    pub items: Vec<ChatItem>,
    pub pending: Vec<InteractionRequest>,
    pub delegated: Option<Vec<DelegatedTaskView>>,
    pub lineage: Option<ChatLineage>,
    pub workspace: Value,
    pub context: Option<ContextUsage>,
    pub side_chats: Option<Vec<SideChatSummary>>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}
impl PanelChat { fn workspace_id(&self) -> &str { self.workspace.get("id").and_then(Value::as_str).unwrap_or("") } }
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ContextCardsInput {
    pub chat: PanelChat,
    pub races: Option<Vec<RaceSummary>>,
    pub opinions: Option<Vec<SecondOpinion>>,
    pub threads: Option<Vec<ReviewThread>>,
}

/// Draw the rail as groups of rows, including the always-present context usage card.
pub fn context_cards(input: &ContextCardsInput) -> Vec<ContextCard> {
    let chat = &input.chat;
    let mut cards = Vec::new();
    let runs = run_entries(&chat.items);
    let jobs = job_entries(&chat.items);
    let job_turns = if jobs.iter().any(|job| job.status == "failed") { turns_of_items(&chat.items) } else { vec![] };
    let tasks = chat.delegated.as_deref().unwrap_or_default();
    let races = input.races.as_deref().unwrap_or_default().iter().filter(|race| race.workspace_id == chat.workspace_id()).collect::<Vec<_>>();
    let mut agents = Vec::new();
    if let Some(lineage) = &chat.lineage {
        agents.push(row(format!("lineage:{}", lineage.task_id), format!("Delegated from {}", lineage.parent_title.as_deref().filter(|title| !title.is_empty()).unwrap_or("another chat")), format!("Depth {}", lineage.depth), readout("quiet", "Parent"), ContextTarget::Chat { chat_id: lineage.parent_chat_id.clone() }));
    }
    for run in runs.iter().skip(runs.len().saturating_sub(CARD_ROWS)) {
        let activity = run.activity.as_ref().filter(|activity| !activity.is_empty()).map_or_else(String::new, |activity| format!(" · {activity}"));
        agents.push(row(format!("run:{}", run.key), if run.label.is_empty() { run.agent.clone() } else { run.label.clone() }, format!("Agent · {}{activity}", run.agent), run_readout(&run.status), ContextTarget::Tool { tool_id: run.tool_id.clone() }));
    }
    if !agents.is_empty() { cards.push(card("agents", agents.len(), "false", agents)); }
    if !tasks.is_empty() {
        let rows = tasks.iter().map(|task| {
            let title = if task.title.is_empty() { task.id.clone() } else { task.title.clone() };
            let harness = task.harness_id.clone();
            let target = task.child_chat_id.as_ref().filter(|id| !id.is_empty()).map_or_else(|| ContextTarget::Tool { tool_id: task.id.clone() }, |id| ContextTarget::Chat { chat_id: id.clone() });
            ContextCardRow {
                key: format!("task:{}", task.id), title, meta: format!("Agent · {}", if harness.is_empty() { "delegated" } else { &harness }), status: task_readout(task), target,
                note: (task.reviewable && task.state == "result_available").then(|| "Finished in its own checkout: its review applies or keeps the patch.".into()), task_id: Some(task.id.clone()),
            }
        }).collect::<Vec<_>>();
        cards.push(card("tasks", tasks.len(), if task_attention(tasks) > 0 { "accent" } else { "false" }, rows));
    }
    if !jobs.is_empty() {
        let attention = jobs.iter().any(|job| job.status == "failed" && job_in_latest_turn(job, &job_turns));
        let rows = jobs.iter().skip(jobs.len().saturating_sub(CARD_ROWS)).map(|job| {
            row(format!("job:{}", job.key), job.label.clone(), if job.kind == "shell" { "Shell job".into() } else { "Task job".into() }, job_readout(&job.status), ContextTarget::Tool { tool_id: job.tool_id.clone() })
        }).collect::<Vec<_>>();
        cards.push(card("jobs", jobs.len(), if attention { "accent" } else { "false" }, rows));
    }
    let sides = chat.side_chats.as_deref().unwrap_or_default();
    if !sides.is_empty() {
        let attention = sides.iter().any(side_chat_wants_attention);
        let rows = sides.iter().take(CARD_ROWS).map(|side| {
            let title = if side.title.is_empty() { "Side chat".into() } else { side.title.clone() };
            let meta = if side.interrupted { "Stopped when awui restarted." } else if side.read_only { "Read-only" } else { "Prompt-only" };
            row(format!("side:{}", side.id), title, meta.into(), side_chat_readout(&side.status), ContextTarget::Side { side_id: side.id.clone() })
        }).collect::<Vec<_>>();
        cards.push(card("sideChats", sides.len(), if attention { "accent" } else { "false" }, rows));
    }
    if !chat.pending.is_empty() {
        let rows = chat.pending.iter().map(|request| {
            let noun = match request.kind.as_str() { "confirm" => "Approval", "select" => "Choice", "input" => "Question", "editor" => "Editor", "form" => "Form", _ => "Question" };
            row(format!("request:{}", request.id), request.title.clone(), noun.into(), readout("waiting", "Needs you"), ContextTarget::Questions)
        }).collect::<Vec<_>>();
        cards.push(card("questions", chat.pending.len(), "accent", rows));
    }
    if !races.is_empty() {
        let rows = races.iter().take(CARD_ROWS).map(|race| {
            let title = if race.prompt.is_empty() { "Comparison".into() } else { race.prompt.clone() };
            let status = if race.winner_chat_id.is_some() { readout("done", "Chosen") } else if race.members.iter().any(|member| member.status == "running") { readout("working", "Working") } else { readout("waiting", "Awaiting review") };
            row(format!("race:{}", race.id), title, format!("{} {}", race.members.len(), if race.members.len() == 1 { "chat" } else { "chats" }), status, ContextTarget::Race { race_id: race.id.clone() })
        }).collect::<Vec<_>>();
        cards.push(card("races", races.len(), "false", rows));
    }
    let opinions = input.opinions.as_deref().unwrap_or_default();
    if !opinions.is_empty() {
        let rows = opinions.iter().map(|opinion| {
            let title = if opinion.ask.is_empty() { format!("Second opinion from turn {}", crate::words::js_number_to_string(opinion.turn)) } else { opinion.ask.clone() };
            let replied = opinion.report.as_ref().is_some_and(|report| !report.is_empty());
            row(format!("opinion:{}", opinion.id), title, format!("Asked {}", opinion.to), readout(if replied { "done" } else { "working" }, if replied { "Replied" } else { "Working" }), ContextTarget::Chat { chat_id: opinion.chat_id.clone() })
        }).collect::<Vec<_>>();
        cards.push(card("opinions", opinions.len(), "false", rows));
    }
    let threads = input.threads.as_deref().unwrap_or_default();
    if !threads.is_empty() {
        let rows = threads.iter().take(12).map(|thread| {
            let title = format!("{}:{}", thread.anchor.path, thread.anchor.line.map_or_else(|| "?".into(), crate::words::js_number_to_string));
            let meta = thread.notes.first().map_or_else(|| "Comment thread".into(), |note| note.text.clone());
            let open = thread.status == "open";
            row(format!("thread:{}", thread.id), title, meta, readout(if open { "waiting" } else { "quiet" }, if open { "Open" } else { "Resolved" }), ContextTarget::Review { thread_id: thread.id.clone() })
        }).collect::<Vec<_>>();
        cards.push(card("review", threads.len(), "false", rows));
    }
    let context = chat.context.as_ref();
    let meta = context.map_or_else(|| "This harness has not reported a context window".into(), |context| format!("{} of {} tokens", token_count(context.tokens), token_count(context.window)));
    let percent = context.and_then(|context| context.percent);
    let word = percent.map_or_else(|| "—".into(), |percent| format!("{}%", crate::words::js_number_to_string(crate::words::js_round(percent))));
    let attention = percent.is_some_and(|percent| percent >= 80.0);
    cards.push(card("memory", 0, if attention { "warn" } else { "false" }, vec![row("usage".into(), "Context used".into(), meta, readout("quiet", &word), ContextTarget::Usage)]));
    cards
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::turns::{ToolItem, UserItem};

    fn tool(id: &str, subagents: Option<Value>, jobs: Option<Value>) -> ChatItem {
        let mut extra = Map::new();
        if let Some(runs) = subagents { extra.insert("subagents".into(), json_runs(runs)); }
        if let Some(jobs) = jobs { extra.insert("jobs".into(), jobs); }
        ChatItem::Tool(ToolItem { kind: "tool".into(), id: id.into(), name: "subagent".into(), args: String::new(), status: "done".into(), output: String::new(), truncated: false, category: "agent".into(), summary: String::new(), paths: vec![], diff_stat: None, diff: None, html_render: None, plan: None, at: None, ended_at: None, extra })
    }
    fn json_runs(runs: Value) -> Value { serde_json::json!({"runs": runs}) }
    fn run(id: &str, status: &str) -> Value { serde_json::json!({"id":id,"agent":"scout","task":"Read code","status":status}) }
    fn task(state: &str, outcome: Option<&str>) -> DelegatedTaskView { DelegatedTaskView { id: "t1".into(), state: state.into(), outcome: outcome.map(Into::into), ..Default::default() } }
    fn gg(status: &str) -> GitStatus { serde_json::from_value(serde_json::json!({"branch":"main","head":"abc1234","files":[{"path":"a.ts"},{"path":"b.ts"}],"more":3,"operation":status,"added":12,"removed":4})).unwrap() }
    fn chat(items: Vec<ChatItem>) -> ContextCardsInput {
        ContextCardsInput { chat: PanelChat { items, workspace: serde_json::json!({"id":"ws-1","name":"alpha","path":"/tmp/alpha"}), ..Default::default() }, ..Default::default() }
    }

    #[test]
    fn header_summary_keeps_priority_exact_counts_and_chat_identity() {
        let mut input = chat(vec![tool("run", Some(serde_json::json!([{"id":"r","agent":"scout","task":"Run","status":"running"}])), Some(serde_json::json!([{"id":"j","kind":"shell","label":"Tests","status":"running"}]))) ]);
        input.chat.pending = vec![InteractionRequest::default(), InteractionRequest { id: "two".into(), ..Default::default() }];
        input.chat.delegated = Some(vec![DelegatedTaskView { id: "working".into(), state: "working".into(), ..Default::default() }, DelegatedTaskView { id: "done".into(), state: "result_available".into(), ..Default::default() }]);
        input.chat.side_chats = Some(vec![SideChatSummary { status: "needs_attention".into(), ..Default::default() }]);
        let summary = context_summary(&input.chat, 2);
        assert_eq!((summary.requests, summary.work, summary.status, summary.count), (2, 4, 2, 2));
        assert_eq!(summary.description, "2 requests awaiting your answer; 4 active work items; 2 hidden status items");
        input.chat.pending.clear();
        let work = context_summary(&input.chat, 0);
        assert!(!work.description.contains("awaiting your answer"));
        assert_eq!(work.count, 4);
        input.chat.pending = (0..10).map(|_| InteractionRequest::default()).collect();
        assert_eq!(summary_badge(context_summary(&input.chat, 0).count), "9+");
        input.chat.pending.clear();
        let next = PanelChat { items: vec![], pending: vec![], delegated: Some(vec![]), side_chats: Some(vec![]), ..input.chat.clone() };
        assert_eq!(context_summary(&next, 0).priority, None, "switching to an empty chat clears the old count");
        assert_eq!(usage_action(Some(&ContextUsage { percent: None, window: Some(200000.0), ..Default::default() })).unwrap().label, "Open context and model usage");
        assert_eq!(usage_action(None), None);
    }

    #[test]
    fn status_fallback_works_with_an_empty_chat() {
        assert_eq!(context_summary(&PanelChat::default(), 2).priority, Some(ContextPriority::Status));
    }
    #[test]
    fn run_views_deduplicate_under_the_latest_call_id() {
        let start = tool("first", Some(serde_json::json!([{"id":"0","agent":"scout","task":"Read code","status":"running","activity":["bash rg listen"]}])), None);
        let update = tool("wait", Some(serde_json::json!([run("0", "done")])), None);
        assert_eq!(run_entries(&[start, update]).len(), 1);
        assert_eq!(run_entries(&[tool("wait", Some(serde_json::json!([run("0", "done")])), None)])[0].tool_id, "wait");
    }

    #[test]
    fn folds_and_counts_use_only_their_own_scope() {
        assert_eq!(validated_folds(&BTreeMap::from([("memory".into(), true.into()), ("jobs".into(), false.into()), ("sideChats".into(), false.into()), ("sideChat".into(), true.into())])), BTreeMap::from([("memory".into(), true), ("jobs".into(), false), ("sideChats".into(), false)]));
        assert_eq!(task_attention(&[task("working", None), task("waiting_for_user", None), task("result_available", Some("done"))]), 2);
        let races = vec![RaceSummary { workspace_id: "ours".into(), winner_chat_id: Some("done".into()), ..Default::default() }, RaceSummary { workspace_id: "ours".into(), ..Default::default() }, RaceSummary { workspace_id: "other".into(), ..Default::default() }];
        assert_eq!(race_count(Some(&races), "ours"), 1);
    }

    #[test]
    fn statuses_use_human_words_and_task_outcomes() {
        assert_eq!(["pending", "running", "done", "failed", "stopped"].map(run_readout).iter().map(|r| r.word.as_str()).collect::<Vec<_>>(), ["Queued", "Working", "Done", "Failed", "Stopped"]);
        assert_eq!(run_readout("running").tone, "working");
        assert_eq!(run_readout("failed").tone, "failed");
        assert_eq!(["running", "done", "failed", "stopped"].map(job_readout).iter().map(|r| r.word.as_str()).collect::<Vec<_>>(), ["Working", "Done", "Failed", "Stopped"]);
        assert_eq!(task_readout(&task("working", None)), readout("working", "Working"));
        assert_eq!(task_readout(&task("waiting_for_user", None)), readout("waiting", "Waiting for you"));
        assert_eq!(task_readout(&task("waiting_for_children", None)), readout("waiting", "Waiting"));
        assert_eq!(task_readout(&task("result_available", None)), readout("done", "Done"));
        assert_eq!(task_readout(&task("result_available", Some("failed"))), readout("failed", "Failed"));
        assert_eq!(task_readout(&task("result_available", Some("cancelled"))), readout("quiet", "Cancelled"));
        assert_eq!(task_readout(&task("result_available", Some("interrupted"))), readout("quiet", "Interrupted"));
        assert_eq!(side_chat_readout("needs_attention"), readout("waiting", "Needs attention"));
    }

    #[test]
    fn git_and_tokens_keep_the_panels_figures() {
        let mut git = gg("rebase");
        assert_eq!(git_summary(Some(&git)).unwrap().files, 5);
        git.branch = None;
        assert_eq!(git_summary(Some(&git)).unwrap().branch, "detached at abc1234");
        assert_eq!(git_summary(None), None);
        git.files.clear(); git.more = 0;
        assert_eq!(git_summary_line(Some(&git)).as_deref(), Some("detached at abc1234 · rebase in progress · clean"));
        assert_eq!(token_count(Some(840.0)), "840");
        assert_eq!(token_count(Some(8_400.0)), "8.4k");
        assert_eq!(token_count(Some(21_150.0)), "21k");
        assert_eq!(token_count(Some(100_000.0)), "100k");
        assert_eq!(token_count(Some(1_250_000.0)), "1.3M");
        assert_eq!(token_count(None), "unknown");
    }

    #[test]
    fn cards_include_records_and_never_invent_empty_groups() {
        let mut input = chat(vec![tool("call-1", Some(serde_json::json!([{"id":"0","agent":"scout","task":"Read the parser","status":"running","activity":["bash rg parse"]}])), Some(serde_json::json!([{"id":"j1","kind":"shell","label":"npm test","title":"Running the suite","status":"running","output":"ok 1"}])))]);
        input.chat.pending = vec![InteractionRequest { id: "r1".into(), kind: "confirm".into(), title: "Allow tool: bash".into(), extra: Map::new() }];
        input.chat.delegated = Some(vec![DelegatedTaskView { id: "t1".into(), child_chat_id: Some("c1".into()), title: "Review the parser".into(), harness_id: "pi".into(), state: "result_available".into(), outcome: Some("done".into()), reviewable: true, extra: Map::new() }]);
        input.chat.context = Some(ContextUsage { percent: Some(42.0), tokens: Some(8_400.0), window: Some(20_000.0), extra: Map::new() });
        input.races = Some(vec![RaceSummary { id: "race-1".into(), workspace_id: "ws-1".into(), prompt: "Which parser?".into(), members: vec![RaceMember { status: "running".into(), extra: Map::new() }, RaceMember::default()], ..Default::default() }]);
        input.opinions = Some(vec![SecondOpinion { id: "op-1".into(), turn: 2.0, to: "claude".into(), chat_id: "op-chat".into(), ask: "Is this sound?".into(), ..Default::default() }]);
        input.threads = Some(vec![ReviewThread { id: "th-1".into(), anchor: ReviewAnchor { path: "src/app.ts".into(), line: Some(12.0), extra: Map::new() }, notes: vec![ReviewNote { text: "Name this better".into(), extra: Map::new() }], status: "open".into(), extra: Map::new() }]);
        let cards = context_cards(&input);
        assert_eq!(cards.iter().map(|card| card.id.as_str()).collect::<Vec<_>>(), ["agents", "tasks", "jobs", "questions", "races", "opinions", "review", "memory"]);
        assert_eq!(cards[0].rows[0].meta, "Agent · scout · bash rg parse");
        assert_eq!(cards[1].rows[0].note.as_deref(), Some("Finished in its own checkout: its review applies or keeps the patch."));
        assert_eq!(cards[2].rows[0].meta, "Shell job");
        assert_eq!(cards[3].rows[0].meta, "Approval");
        assert_eq!(cards[4].rows[0].meta, "2 chats");
        assert_eq!(cards[5].rows[0].meta, "Asked claude");
        assert_eq!(cards[6].rows[0].title, "src/app.ts:12");
        assert_eq!(cards[7].rows[0].meta, "8.4k of 20k tokens");
        let empty = context_cards(&chat(vec![]));
        assert_eq!(empty.iter().map(|card| card.id.as_str()).collect::<Vec<_>>(), ["memory"]);
        assert_eq!(empty[0].rows[0].status.word, "—");
        input.chat.context.as_mut().unwrap().percent = Some(81.0);
        assert_eq!(context_cards(&input).last().unwrap().attention, "warn");
    }

    #[test]
    fn side_chats_describe_attention_and_restart_interruption() {
        let mut input = chat(vec![]);
        input.chat.side_chats = Some(vec![SideChatSummary { id: "a".into(), title: "why is it slow?".into(), status: "running".into(), read_only: true, ..Default::default() }, SideChatSummary { id: "b".into(), title: "why again?".into(), status: "done".into(), read_only: true, ..Default::default() }]);
        let cards = context_cards(&input);
        assert_eq!(cards[0].attention, "accent");
        assert_eq!(cards[0].rows[1].meta, "Read-only");
        input.chat.side_chats.as_mut().unwrap()[0].interrupted = true;
        input.chat.side_chats.as_mut().unwrap()[0].status = "needs_attention".into();
        assert_eq!(context_cards(&input)[0].rows[0].meta, "Stopped when awui restarted.");
    }

    #[test]
    fn failed_jobs_only_dot_when_their_call_is_in_the_newest_turn() {
        let failed = tool("call-1", None, Some(serde_json::json!([{"id":"j1","kind":"shell","label":"npm test","title":"Running the suite","status":"failed","output":""}])));
        assert_eq!(context_cards(&chat(vec![failed.clone()]))[0].attention, "accent");
        let user = ChatItem::User(UserItem { kind: "user".into(), id: "u2".into(), text: "next".into(), image_count: None, images: None, interjected: None, source: None, command: None, at: None, extra: Map::new() });
        let next = tool("call-2", None, Some(serde_json::json!([{"id":"j2","kind":"shell","label":"npm test","title":"Running newer","status":"running"}])));
        assert_eq!(context_cards(&chat(vec![failed, user, next]))[0].attention, false);
    }
}
