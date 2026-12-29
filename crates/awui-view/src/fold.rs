//! A server's chat snapshot as the view model a native client draws.
//!
//! The wire is normalized by the server, but it is not the screen's shape. This pure fold groups
//! a prompt with the work that followed it, words calls as `shared/tool-row.ts` does, and keeps
//! bounded output and diffs. Missing or unknown fields stay empty; a live call is never presented
//! as a finished one, and parsed output never changes a call's own status.

use std::collections::{BTreeSet, HashMap};

use serde_json::{Map, Value};

use crate::turns::{self, AssistantItem, ChatItem, ChatStatus, ToolItem};
use crate::model::{AgentRun, BackgroundJob, DiffKind, DiffRow, FileChange, JobKind, JobStatus, Kind, Notice, Plan, Process, Request, RequestKind, Status, Step, Todo, ToolCall, Turn};
use awui_client::QueueState;

const MAX_OUTPUT: usize = 16 * 1024;
const MAX_ARGS: usize = 4 * 1024;
const MAX_DIFF_ROWS: usize = 800;
const MAX_FACTS: usize = 8;
const MAX_CHOICES: usize = 64;
const MAX_TODOS: usize = 200;
const MAX_JOBS: usize = 20;
const MAX_THOUGHT: usize = 16 * 1024;
const MAX_TITLE: usize = 80;

/// Everything a chat screen needs from one snapshot.
#[derive(Clone, Debug)]
pub struct Folded {
    /// The server's queue is not transcript history: it keeps steering first and disappears while a run is idle.
    pub queue: QueueState,
    pub turns: Vec<Turn>,
    pub requests: Vec<Request>,
    pub todos: Vec<Todo>,
    /// The same jobs as `context_panel::job_entries`, transferred from the record before
    /// turn projection. Older callers that drop plans keep a second, turn-derived view.
    pub jobs: Vec<BackgroundJob>,
    pub working: bool,
    pub title: String,
    /// The same items grouped by the web's own turn rules (`turns.ts`), for the ported readers that take them: find in
    /// chat, chapters, the sticky prompt, Copy turn. The drawn turns above take their grouping, answer and liveness from it.
    pub source: Vec<turns::Turn>,
    /// The items `source` was built from, in order, for the readers that take the whole list (the job strip).
    pub items: Vec<ChatItem>,
    /// The chat is compacting its context now: the web draws the live line at the thread's end
    /// (`Conversation.tsx` `CompactionLive`), which no settled item says yet.
    pub compacting: bool,
    /// The status word this snapshot gave the web fold, reused by callers that need it again.
    pub source_status: turns::ChatStatus,
    /// A fresh identity per fold, so a cache keyed on a folded chat notices a replacement.
    pub revision: u64,
    /// The turns before this one were kept from the last fold as they were (`refold`); 0 when every turn is new.
    pub fresh_from: usize,
    /// What the next `refold` of this same record can keep without reading it again.
    #[doc(hidden)]
    pub cache: FoldCache,
}

/// What a fold leaves for the next one of the same chat (`refold`).
#[derive(Default)]
pub struct Kept {
    pub turns: Vec<Turn>,
    pub source: Vec<turns::Turn>,
    pub items: Vec<ChatItem>,
    #[doc(hidden)]
    pub cache: FoldCache,
}

/// What the previous fold found in the last group: enough to patch a streamed tail item without reading the run again.
#[derive(Clone, Debug, Default)]
pub struct FoldCache {
    valid: bool,
    items_len: usize,
    group_start: usize,
    group_index: usize,
    fresh_from: usize,
    status: String,
    working: bool,
    workspace: String,
    run_started_at: Option<f64>,
    jobs: Vec<BackgroundJob>,
    todos_index: Option<usize>,
    todos_from_tool: Vec<Todo>,
    live_label: Option<String>,
    /// Set when this fold patched only the tail instead of folding the group again (tests read it).
    patched: bool,
}

impl From<Folded> for Kept {
    fn from(folded: Folded) -> Self { Kept { turns: folded.turns, source: folded.source, items: folded.items, cache: folded.cache } }
}

/// A fold's own identity. Both the whole fold and the tail patch take it here: two counters would hand one number to
/// two different folds, and a cache keyed on it would keep drawing the older words.
fn next_revision() -> u64 {
    static NEXT_REVISION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT_REVISION.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

/// Fold one chat record, whole: its newest turns are at the end of a list no server cuts short.
/// Text is cut on UTF-8 character boundaries rather than bytes.
pub fn fold(snapshot: &Value) -> Folded { refold(Kept::default(), snapshot, 0) }

/// Fold the record again after a change that left every item before `from` as it was. Only the turn holding that
/// item, the last turn before (it may have just ended) and what follows are read; the rest is taken from `kept`,
/// so a streamed word patches only its tail item and costs its own turn, not the whole chat. The answer is the one `fold` gives.
/// shortcut: an item the typed protocol first refused and then reads is seen only from its own turn on; no server sends one.
pub fn refold(kept: Kept, snapshot: &Value, from: usize) -> Folded {
    match refold_tail(kept, snapshot, from) {
        Ok(folded) => folded,
        Err(mut kept) => {
            let workspace = snapshot.get("workspace").and_then(|w| w.get("path")).and_then(Value::as_str).unwrap_or("");
            let from = if kept.cache.valid && kept.cache.workspace != workspace {
                kept = Kept::default();
                0
            } else {
                from
            };
            let mut folded = refold_slow(kept, snapshot, from);
            folded.cache = cache_after(&folded, snapshot);
            folded
        }
    }
}

/// Whether a turn's group begins at `at`: a prompt, a line that woke the agent, or the work after one (`turns::build_turns`).
fn splits(items: &[Value], at: usize) -> bool {
    let wakes = |item: &Value| kind_of(item) == "notice" && item["wakes"] == true;
    kind_of(&items[at]) == "user" || wakes(&items[at]) || at.checked_sub(1).is_some_and(|before| wakes(&items[before]))
}

/// Group starts in the item list, including the divider a leading compaction split adds.
fn group_starts(items: &[Value]) -> Vec<usize> {
    let mut starts = Vec::new();
    let mut start = 0;
    for at in 0..items.len() {
        if at > start && splits(items, at) {
            starts.push(start);
            start = at;
        }
    }
    if start < items.len() { starts.push(start); }
    if let Some(&first_start) = starts.first() {
        let first_len = starts.get(1).copied().unwrap_or(items.len()) - first_start;
        let first = &items[first_start..first_start + first_len];
        if let Some(kept) = first.iter().position(|item| kind_of(item) != "notice")
            && kind_of(&first[kept]) != "user"
            && first[..kept].iter().any(|item| is_compaction_notice(&notice_of(item)))
        {
            starts.splice(..1, [first_start, first_start + kept]);
        }
    }
    starts
}

/// The previous fold's metadata for the last group, or an invalid cache when the record is too irregular to keep one.
fn cache_after(folded: &Folded, snapshot: &Value) -> FoldCache {
    let empty = Vec::new();
    let items = snapshot.get("items").and_then(Value::as_array).unwrap_or(&empty);
    let starts = group_starts(items);
    let whole = folded.items.len() == items.len();
    let aligned = whole && folded.source.len() == starts.len() && folded.turns.len() == starts.len();
    if !aligned || starts.is_empty() {
        return FoldCache::default();
    }
    let last = starts.len() - 1;
    let group_start = starts[last];
    let prompt = matches!(folded.items.get(group_start), Some(ChatItem::User(user)) if user.id == text_at(&items[group_start], "id"));
    let fresh_from = if last >= 2 && prompt && folded.source[last].id == text_at(&items[group_start], "id") && folded.turns[last].id == folded.source[last].id { last } else { 0 };
    let todos_index = items.iter().enumerate().rev().find(|(_, item)| kind_of(item) == "tool" && (item.get("todos").is_some() || item.get("facts").is_some_and(|facts| facts.get("todos").is_some()))).map(|(at, _)| at);
    let todos_from_tool = todos_index.map(|at| read_todos_from_tool(&items[at])).unwrap_or_default();
    let live_label = folded.turns.last().filter(|turn| turn.running).and_then(|turn| turn.process.as_ref().map(|process| process.label.clone()).or_else(|| turn.work_after.as_ref().map(|process| process.label.clone())));
    FoldCache {
        valid: true,
        items_len: items.len(),
        group_start,
        group_index: last,
        fresh_from,
        status: string_at(snapshot, "status").to_string(),
        working: matches!(string_at(snapshot, "status"), "starting" | "running" | "stopping" | "compacting"),
        workspace: snapshot.get("workspace").and_then(|w| w.get("path")).and_then(Value::as_str).unwrap_or("").to_string(),
        run_started_at: snapshot.get("runStartedAt").and_then(Value::as_f64),
        jobs: folded.jobs.clone(),
        todos_index,
        todos_from_tool,
        live_label,
        patched: false,
    }
}

fn answer_text(text: &str) -> String {
    if text.ends_with('\n') { bounded(text, MAX_THOUGHT) } else { format!("{}\n", bounded(text, MAX_THOUGHT)) }
}

fn same_assistant_except_text(a: &AssistantItem, b: &AssistantItem) -> bool {
    a.id == b.id && a.streaming == b.streaming && a.error == b.error && a.model == b.model && a.at == b.at && a.ended_at == b.ended_at && a.extra == b.extra
}

fn same_tool_except_output(a: &ToolItem, b: &ToolItem) -> bool {
    a.id == b.id && a.name == b.name && a.args == b.args && a.status == b.status && a.truncated == b.truncated
        && a.category == b.category && a.summary == b.summary && a.paths == b.paths && a.diff_stat == b.diff_stat
        && a.diff == b.diff && a.html_render == b.html_render && a.plan == b.plan && a.at == b.at
        && a.ended_at == b.ended_at && a.extra == b.extra
}

#[derive(Clone, Copy)]
enum TailPlace { Answer, WorkAfter, Process }

fn assistant_tail_place(kept: &Kept, from: usize, old: &AssistantItem, new: &AssistantItem) -> Option<(TailPlace, bool)> {
    if from >= kept.items.len() || !same_assistant_except_text(old, new) { return None; }
    if turns::says_something(&old.text) != turns::says_something(&new.text) { return None; }
    if visible(&old.text) != visible(&new.text) || visible(&old.thinking) != visible(&new.thinking) { return None; }
    let web = kept.source.last()?;
    let drawn = kept.turns.last()?;
    let place = if web.answer.as_ref() == Some(old) {
        TailPlace::Answer
    } else if matches!(web.work_after.last(), Some(ChatItem::Assistant(item)) if item == old) {
        TailPlace::WorkAfter
    } else if matches!(web.process.last(), Some(ChatItem::Assistant(item)) if item == old) {
        TailPlace::Process
    } else {
        return None;
    };
    let has_thought = visible(&old.thinking);
    let thought_ok = |step: &Step| match step {
        Step::Thought { text, streaming, .. } => *text == bounded(&old.thinking, MAX_THOUGHT) && *streaming == (old.streaming && !visible(&old.text)),
        _ => false,
    };
    match place {
        TailPlace::Answer => {
            if drawn.answer != answer_text(&old.text) { return None; }
            if has_thought && !drawn.process.as_ref().and_then(|process| process.steps.last()).is_some_and(thought_ok) { return None; }
        }
        TailPlace::WorkAfter | TailPlace::Process => {
            // A visible last assistant is always the live answer; this tail only holds a thought-only or quiet block.
            if turns::says_something(&old.text) || turns::says_something(&new.text) || visible(&old.text) || visible(&new.text) { return None; }
            if has_thought {
                let process = match place { TailPlace::WorkAfter => drawn.work_after.as_ref(), _ => drawn.process.as_ref() }?;
                if !process.steps.last().is_some_and(thought_ok) { return None; }
            }
        }
    }
    Some((place, has_thought))
}

fn tool_tail_place(kept: &Kept, from: usize, old: &ToolItem, new: &ToolItem, value: &Value) -> Option<(TailPlace, bool)> {
    if from >= kept.items.len() || !same_tool_except_output(old, new) { return None; }
    let web = kept.source.last()?;
    let drawn = kept.turns.last()?;
    let place = if matches!(web.work_after.last(), Some(ChatItem::Tool(item)) if item == old) {
        TailPlace::WorkAfter
    } else if matches!(web.process.last(), Some(ChatItem::Tool(item)) if item == old) {
        TailPlace::Process
    } else {
        return None;
    };
    let process = match place { TailPlace::WorkAfter => drawn.work_after.as_ref(), _ => drawn.process.as_ref() };
    if tool_kind(value).0.eq_ignore_ascii_case("plan") { return None; }
    let replace = match process.and_then(|process| process.steps.last()) {
        Some(Step::Tool(call)) if call.id == old.id && call.output == bounded(&old.output, MAX_OUTPUT) && call.status == status_of(value) => true,
        Some(Step::Agents { id, .. }) if *id == old.id => false,
        _ => return None,
    };
    Some((place, replace))
}

fn set_live_label(kept: &mut Kept, label: Option<&str>) {
    let Some(label) = label else { return };
    let Some(turn) = kept.turns.last_mut() else { return };
    if !turn.running { return; }
    if let Some(process) = turn.process.as_mut() { process.label = label.to_string(); }
    if let Some(after) = turn.work_after.as_mut() { after.label = label.to_string(); }
}

/// Patch only a streamed tail item of the last group; anything else falls back to the group fold.
fn refold_tail(mut kept: Kept, snapshot: &Value, from: usize) -> Result<Folded, Kept> {
    let valid = kept.cache.valid;
    let items_len = kept.cache.items_len;
    let group_start = kept.cache.group_start;
    let group_index = kept.cache.group_index;
    let fresh_from = kept.cache.fresh_from;
    let old_status = kept.cache.status.clone();
    let old_working = kept.cache.working;
    let old_workspace = kept.cache.workspace.clone();
    let old_run_started_at = kept.cache.run_started_at;
    let old_label = kept.cache.live_label.clone();
    let empty = Vec::new();
    let items = snapshot.get("items").and_then(Value::as_array).unwrap_or(&empty);
    let status = string_at(snapshot, "status");
    let working = matches!(status, "starting" | "running" | "stopping" | "compacting");
    let workspace = snapshot.get("workspace").and_then(|w| w.get("path")).and_then(Value::as_str).unwrap_or("");
    let run_started_at = snapshot.get("runStartedAt").and_then(Value::as_f64);
    let len = items.len();
    if !valid || len != items_len || kept.items.len() != len || kept.source.len() != group_index + 1 || kept.turns.len() != group_index + 1 || kept.source.len() != kept.turns.len() {
        return Err(kept);
    }
    if workspace != old_workspace.as_str() || run_started_at != old_run_started_at || working != old_working {
        return Err(kept);
    }
    // Running, stopping and compacting are all the same busy fold; an idle-to-error change can alter an ending.
    if !working && status != old_status.as_str() { return Err(kept); }
    let metadata_only = from >= len;
    if !metadata_only && !kept.turns.last().is_some_and(|turn| turn.running) { return Err(kept); }
    let mut next_label = old_label.clone();
    if !metadata_only && (from != len - 1 || from <= group_start) { return Err(kept); }
    if !metadata_only {
        let new_typed = match ChatItem::from_ref(&items[from]) {
            Ok(item) => item,
            Err(_) => return Err(kept),
        };
        match new_typed {
            ChatItem::Assistant(new_assistant) => {
                let check = {
                    let old = match &kept.items[from] { ChatItem::Assistant(old) => old, _ => return Err(kept) };
                    assistant_tail_place(&kept, from, old, &new_assistant)
                };
                let Some((place, has_thought)) = check else { return Err(kept) };
                next_label = if new_assistant.streaming {
                    match old_label.as_deref() {
                        Some("Working" | "Thinking" | "Writing") => {
                            if turns::says_something(&new_assistant.text) { Some("Writing".to_string()) }
                            else if !new_assistant.thinking.trim().is_empty() { Some("Thinking".to_string()) }
                            else { old_label.clone() }
                        }
                        other => other.map(str::to_string),
                    }
                } else {
                    old_label.clone()
                };
                match place {
                    TailPlace::Answer => {
                        kept.source.last_mut().unwrap().answer = Some(new_assistant.clone());
                        let drawn = kept.turns.last_mut().unwrap();
                        drawn.answer = answer_text(&new_assistant.text);
                        drawn.answer_streaming = new_assistant.streaming;
                        if has_thought {
                            if let Some(Step::Thought { text, .. }) = drawn.process.as_mut().and_then(|process| process.steps.last_mut()) {
                                *text = bounded(&new_assistant.thinking, MAX_THOUGHT);
                            }
                        }
                    }
                    TailPlace::WorkAfter | TailPlace::Process => {
                        let web = kept.source.last_mut().unwrap();
                        let list = if matches!(place, TailPlace::WorkAfter) { &mut web.work_after } else { &mut web.process };
                        if let Some(ChatItem::Assistant(item)) = list.last_mut() { *item = new_assistant.clone(); } else { unreachable!() }
                        if has_thought {
                            let drawn = kept.turns.last_mut().unwrap();
                            let process = if matches!(place, TailPlace::WorkAfter) { drawn.work_after.as_mut() } else { drawn.process.as_mut() };
                            if let Some(Step::Thought { text, .. }) = process.and_then(|process| process.steps.last_mut()) {
                                *text = bounded(&new_assistant.thinking, MAX_THOUGHT);
                            }
                        }
                    }
                }
                kept.items[from] = ChatItem::Assistant(new_assistant);
            }
            ChatItem::Tool(new_tool) => {
                let check = {
                    let old = match &kept.items[from] { ChatItem::Tool(old) => old, _ => return Err(kept) };
                    tool_tail_place(&kept, from, old, &new_tool, &items[from])
                };
                let Some((place, replace)) = check else { return Err(kept) };
                let new_call = replace.then(|| read_tool_call(&items[from], workspace));
                {
                    let web = kept.source.last_mut().unwrap();
                    let list = if matches!(place, TailPlace::WorkAfter) { &mut web.work_after } else { &mut web.process };
                    if let Some(ChatItem::Tool(item)) = list.last_mut() { *item = new_tool.clone(); } else { unreachable!() }
                }
                if let Some(call) = new_call {
                    let drawn = kept.turns.last_mut().unwrap();
                    let process = if matches!(place, TailPlace::WorkAfter) { drawn.work_after.as_mut() } else { drawn.process.as_mut() };
                    if let Some(Step::Tool(old)) = process.and_then(|process| process.steps.last_mut()) { *old = call; } else { unreachable!() }
                }
                kept.items[from] = ChatItem::Tool(new_tool);
            }
            _ => return Err(kept),
        }
    }
    set_live_label(&mut kept, next_label.as_deref());
    let queue = if working { snapshot.get("queue").cloned().and_then(|queue| serde_json::from_value(queue).ok()).unwrap_or_default() } else { QueueState::default() };
    let jobs = kept.cache.jobs.clone();
    let todos = if kept.cache.todos_index.is_some() { kept.cache.todos_from_tool.clone() } else { todos_at(snapshot, "todos") };
    let requests = snapshot.get("pending").and_then(Value::as_array).unwrap_or(&empty).iter().take(64).map(pending_request).collect();
    let title = snapshot.get("title").and_then(Value::as_str).map(|title| cut(title, MAX_TITLE)).unwrap_or_default();
    let source_status = serde_json::from_value::<ChatStatus>(Value::String(status.to_string())).unwrap_or(ChatStatus::Idle);
    let revision = next_revision();

    kept.cache.status = status.to_string();
    kept.cache.working = working;
    kept.cache.live_label = next_label;
    kept.cache.patched = true;
    let Kept { turns, source, items: typed, cache } = kept;
    Ok(Folded { turns, requests, todos, jobs, working, title, source, queue, items: typed, compacting: status == "compacting", source_status, revision, fresh_from, cache })
}

fn refold_slow(mut kept: Kept, snapshot: &Value, from: usize) -> Folded {
    let status = string_at(snapshot, "status");
    let working = matches!(status, "starting" | "running" | "stopping" | "compacting");
    // Nothing waits after a busy state settles; the web hides the queue even if its last server record was stopped.
    let queue = if working { snapshot.get("queue").cloned().and_then(|queue| serde_json::from_value(queue).ok()).unwrap_or_default() } else { QueueState::default() };
    let empty = Vec::new();
    let items = snapshot.get("items").and_then(Value::as_array).unwrap_or(&empty);
    let mut groups: Vec<&[Value]> = Vec::new();
    let mut start = 0;
    for at in 0..items.len() {
        if at > start && splits(items, at) {
            groups.push(&items[start..at]);
            start = at;
        }
    }
    if start < items.len() {
        groups.push(&items[start..]);
    }
    // A compaction's divider is a group of its own above the calls it kept, as `turns::build_turns` splits them.
    if let Some(&first) = groups.first()
        && let Some(kept) = first.iter().position(|item| kind_of(item) != "notice")
        && kind_of(&first[kept]) != "user"
        && first[..kept].iter().any(|item| is_compaction_notice(&notice_of(item)))
    {
        groups.splice(..1, [&first[..kept], &first[kept..]]);
    }

    let source_status = serde_json::from_value::<ChatStatus>(Value::String(status.to_string())).unwrap_or(ChatStatus::Idle);
    let mut starts = groups.iter().scan(0, |at, group| { let start = *at; *at += group.len(); Some(start) }).collect::<Vec<_>>();
    starts.truncate(kept.source.len());
    let same = |at: usize| kept.items.get(starts[at]).zip(kept.source.get(at)).zip(kept.turns.get(at)).is_some_and(|((item, web), drawn)| {
        matches!(item, ChatItem::User(_)) && item.id() == text_at(&groups[at][0], "id") && web.id == item.id() && drawn.id == web.id
    });
    // The first two groups may be one turn a compaction split, so they are only ever kept with a turn after them.
    let fresh_from = starts.iter().rposition(|start| *start <= from).filter(|&at| at >= 2 && same(at)).unwrap_or(0);
    let first_item = if fresh_from == 0 { 0 } else { starts[fresh_from] };
    kept.items.truncate(first_item);
    kept.source.truncate(fresh_from);
    kept.turns.truncate(fresh_from);
    let whole = web_turns(&mut kept, snapshot, &items[first_item..], source_status);
    // Both folds split at each prompt, so the web's turn at an index is this group's. An item the typed protocol
    // refuses would leave the two out of step (a missing answer, a shifted group), so then every group keeps its own rules.
    let aligned = whole && kept.source.len() == groups.len();
    if fresh_from > 0 && !aligned { return fold(snapshot); }
    let Kept { mut turns, source, items: typed, cache: _ } = kept;
    let workspace = snapshot.get("workspace").and_then(|w| w.get("path")).and_then(Value::as_str).unwrap_or("");
    let switches: HashMap<String, String> = turns::model_switches(&source).0.into_iter().collect();
    for (at, group) in groups.iter().enumerate().skip(fresh_from) {
        let web = source.get(at).filter(|_| aligned);
        let running = web.map_or(working && at + 1 == groups.len(), |turn| turn.live);
        // One id for both shapes, so a match or a chapter found in the web's turn names the drawn one.
        let id = web.map(|turn| turn.id.clone()).unwrap_or_else(|| {
            group.iter().find(|item| kind_of(item) == "user").map_or_else(|| format!("pre-{at}"), |prompt| text_at(prompt, "id").to_string())
        });
        let model_switch = switches.get(&id).cloned();
        turns.push(fold_turn(id, group, at, running, web, model_switch, workspace));
    }
    forget_old_rows();

    let calls = || items.iter().filter(|item| kind_of(item) == "tool");
    let jobs = calls().flat_map(jobs_of).collect();
    // The newest list a call left, else the record's own.
    let todos = calls().rev().find(|item| item.get("todos").is_some() || item.get("facts").is_some_and(|facts| facts.get("todos").is_some()))
        .map_or_else(|| todos_at(snapshot, "todos"), read_todos_from_tool);
    let requests = snapshot
        .get("pending")
        .and_then(Value::as_array)
        .unwrap_or(&empty)
        .iter()
        .take(64)
        .map(pending_request)
        .collect();
    let title = snapshot.get("title").and_then(Value::as_str).map(|title| cut(title, MAX_TITLE)).unwrap_or_default();
    let revision = next_revision();
    Folded { turns, requests, todos, jobs, working, title, source, queue, items: typed, compacting: status == "compacting", source_status, revision, fresh_from, cache: FoldCache::default() }
}

/// Add these items and the turns the web groups them into to what is kept. Items are read one by one, so one the typed
/// protocol does not know (an old record's `thinking` row) is left out rather than costing the whole chat its turns.
/// Says whether every item was read.
fn web_turns(kept: &mut Kept, snapshot: &Value, items: &[Value], status: ChatStatus) -> bool {
    let typed: Vec<ChatItem> = items.iter().filter_map(|item| ChatItem::from_ref(item).ok()).collect();
    let whole = typed.len() == items.len();
    kept.items.extend(typed.iter().cloned());
    let before = kept.source.len() as f64;
    let prompts = kept.source.iter().rev().map(|turn| turn.through).find(|through| *through > 0.0).unwrap_or(0.0);
    kept.source.extend(turns::build_turns(typed, status, snapshot.get("runStartedAt").and_then(Value::as_f64)).into_iter().map(|mut turn| {
        turn.index += before;
        if turn.through > 0.0 { turn.through += prompts; }
        turn
    }));
    whole
}

fn fold_turn(id: String, group: &[Value], index: usize, running: bool, web: Option<&turns::Turn>, model_switch: Option<String>, workspace: &str) -> Turn {
    let prompt_at = group.iter().position(|item| kind_of(item) == "user");
    let prompt = prompt_at.and_then(|at| group.get(at));
    let rest = prompt_at.map_or(group, |at| &group[at + 1..]);
    // The web chooses the answer (a reply-shaped message, never a streaming fragment while calls run on); its choice
    // wins, and without one, or while it has none, the last visible prose is this turn's answer as before.
    let answer_at = match web {
        // Assistant items in one turn can share an id (every block of a Pi turn carries the same
        // one), so the id alone would take the first — often a thinking-only row — for the answer.
        // The web's chosen text says which one it is; the id-only match remains the fallback.
        Some(turn) => turn.answer.as_ref().and_then(|answer| {
            rest.iter().position(|item| kind_of(item) == "assistant" && text_at(item, "id") == answer.id && string_at(item, "text") == answer.text)
                .or_else(|| rest.iter().position(|item| kind_of(item) == "assistant" && text_at(item, "id") == answer.id))
        }),
        None => last_answer(rest),
    };
    let mut steps = Vec::new();
    // Work after the answer folds below it, not above (`turns.ts` `workAfter`): items past the
    // answer keep their own steps, and their prose is process text, never an interim reply.
    let mut after_steps = Vec::new();
    // Thought/reply step ids derive from the item id, which a turn's assistant blocks can
    // share; occurrence suffixes keep each row's open state its own (see unique_thought_id).
    let mut thought_counts: HashMap<String, usize> = HashMap::new();
    // Error and ambient notices leave the process for the turn's foot, as `turns.ts` splits them:
    // errors under the answer, ambient ones after the changed files.
    let mut errors: Vec<Notice> = Vec::new();
    let mut after: Vec<Notice> = Vec::new();
    let mut files: Vec<FileChange> = Vec::new();
    let mut shared = BTreeSet::new();
    let mut totals = HashMap::new();
    let mut plan = None;
    // The plan step comes from the newest successful plan call; keep its index so no item is cloned to compare against.
    let latest_plan_at = rest.iter().enumerate().rev().find(|(_, item)| kind_of(item) == "tool" && status_of(item) != Status::Failed && tool_plan(item).is_some()).map(|(at, _)| at);

    for (at, item) in rest.iter().enumerate() {
        let after_answer = answer_at.is_some_and(|answer| at > answer);
        let list = if after_answer { &mut after_steps } else { &mut steps };
        match kind_of(item) {
            "tool" => {
                if Some(at) == latest_plan_at {
                    plan = tool_plan(item);
                }
                if let Some(subagents) = item.get("subagents").filter(|value| value.get("runs").is_some()) {
                    list.push(agents_step(item, subagents));
                } else if !tool_kind(item).0.eq_ignore_ascii_case("plan") || plan.is_none() {
                    list.push(Step::Tool(tool_call(item, workspace)));
                }
                change_files(item, &mut files, &mut totals, &mut shared);
            }
            "thinking" => push_thought(list, item, string_at(item, "text"), item.get("streaming").and_then(Value::as_bool).unwrap_or(false), &mut thought_counts),
            "assistant" => {
                push_thought(list, item, string_at(item, "thinking"), item.get("streaming").and_then(Value::as_bool).unwrap_or(false) && !visible(string_at(item, "text")), &mut thought_counts);
                if Some(at) != answer_at && visible(string_at(item, "text")) {
                    // Before the answer a reply to the user closes its work stretch (`InterimReply`);
                    // after it the prose belongs to the fold below as grey process text. Either way its
                    // own thought already stands above it, in the stretch it closes.
                    if after_answer {
                        list.push(Step::Text { id: unique_thought_id(&mut thought_counts, format!("{}-text", text_at(item, "id"))), text: bounded(string_at(item, "text"), MAX_THOUGHT) });
                    } else {
                        list.push(Step::Reply { id: unique_thought_id(&mut thought_counts, format!("{}-reply", text_at(item, "id"))), text: bounded(string_at(item, "text"), MAX_THOUGHT), streaming: item.get("streaming").and_then(Value::as_bool).unwrap_or(false) });
                    }
                }
            }
            "notice" => {
                let notice = notice_of(item);
                if item.get("ambient").and_then(Value::as_bool).unwrap_or(false) {
                    after.push(notice);
                } else if notice.level == "error" {
                    errors.push(notice);
                } else {
                    list.push(Step::Notice(notice));
                }
            }
            "request" => {
                // A request without an outcome is still waiting: the dock card shows it, the run has nothing to say yet.
                if let Some(request) = item.get("request").filter(|_| item.get("outcome").is_none_or(Value::is_null)) {
                    let kind_word = request_kind_word(request);
                    let subject_line = turns::request_subject(request_title(request));
                    list.push(Step::Waiting {
                        id: text_at(item, "id").to_string(),
                        text: format!("{kind_word} · {subject_line}"),
                        kind_word,
                        subject: subject_line,
                        detail: bounded(&request_detail(request, None), MAX_THOUGHT),
                    });
                } else if let Some(request) = item.get("request") {
                    let outcome = item.get("outcome").and_then(Value::as_str).unwrap_or("");
                    let approved = outcome.to_ascii_lowercase().contains("approv");
                    let title = turns::first_line(request_title(request)).to_string();
                    let denial = item.get("denialReason").and_then(Value::as_str).filter(|reason| !reason.is_empty());
                    list.push(Step::Settled {
                        id: text_at(item, "id").to_string(),
                        text: format!("{title} → {outcome}"),
                        kind_word: request_kind_word(request),
                        title,
                        outcome: outcome.to_string(),
                        detail: bounded(&request_detail(request, denial), MAX_THOUGHT),
                        approved,
                    });
                }
            }
            _ => {}
        }
    }
    let compact = compact_plans(steps);
    let compact_after = compact_plans(after_steps);

    // The web's clock (notices never stretch a turn) when it has one, else the items' own.
    let started: Option<u64> = web.and_then(|turn| turn.started_at).map(|at| at as u64)
        .or_else(|| prompt.and_then(|item| timestamp(item, "at")).or_else(|| rest.iter().find_map(|item| timestamp(item, "at"))));
    let ended: Option<u64> = web.and_then(|turn| turn.ended_at).map(|at| at as u64)
        .or_else(|| rest.iter().filter_map(|item| timestamp(item, "endedAt").or_else(|| timestamp(item, "at"))).max());
    let seconds = started.and_then(|start| ended.map(|end| end.saturating_sub(start) as f64 / 1000.0)).unwrap_or(0.0);
    let process_label = |_steps: &[Step]| {
        // A live fold's head is the working phase the web words it by (`working-phase.ts`):
        // a waiting request, a running call's sentence, a streaming thought, else "Working".
        // The phase's 600 ms hold is a drawing-clock concern, not the fold's.
        if running {
            web.map_or_else(|| "Working".to_string(), |turn| crate::working_phase::working_phase(turn, workspace))
        } else {
            format!("Worked for {}", duration(seconds * 1000.0))
        }
    };
    let process = (!compact.is_empty()).then(|| Process { id: format!("process-{id}-{index}"), label: process_label(&compact), steps: compact, live: running });
    // The after-answer fold is a last stretch: the web gives it no duration word once settled,
    // only its counts; while the run goes it carries the live phase like any last fold.
    let work_after = (!compact_after.is_empty()).then(|| {
        let label = if running { process_label(&compact_after) } else { String::new() };
        Process { id: format!("process-{id}-{index}-after"), label, steps: compact_after, live: running }
    });
    let answer_item = answer_at.and_then(|at| rest.get(at));
    let answer_streaming = answer_item.and_then(|item| item.get("streaming")).and_then(Value::as_bool).unwrap_or(false);
    let answer = answer_item.map(|item| {
        let text = string_at(item, "text");
        if text.ends_with('\n') { bounded(text, MAX_THOUGHT) } else { format!("{}\n", bounded(text, MAX_THOUGHT)) }
    }).unwrap_or_default();
    let answer_error = answer_item.and_then(|item| item.get("error")).and_then(Value::as_str).filter(|error| !error.is_empty()).map(str::to_string)
        .or_else(|| web.and_then(|turn| turn.answer.as_ref()).and_then(|answer| answer.error.clone()).filter(|error| !error.is_empty()));
    Turn {
        id,
        prompt: prompt.map_or_else(String::new, |item| string_at(item, "text").to_string()),
        prompt_source: prompt.and_then(|item| item.get("source")).and_then(Value::as_str).filter(|source| !source.is_empty()).map(str::to_string),
        time: prompt.map(clock).unwrap_or_default(),
        process,
        work_after,
        model_switch,
        answer,
        files: files.into_iter().map(|mut file| {
            if shared.contains(&format!("{}{}", file.dir, file.name)) {
                file.added = 0;
                file.removed = 0;
            }
            file
        }).collect(),
        plan,
        // From the items themselves: a turn the web's grouping could not be matched to still shows its pages.
        pages: group.iter().filter(|item| kind_of(item) == "tool").filter_map(|item| serde_json::from_value(item.get("htmlRender")?.clone()).ok()).collect(),
        running,
        answer_streaming,
        answer_error,
        ending: web.and_then(|turn| turn.ending.clone()),
        errors,
        after,
    }
}

/// One notice item, bounded like the thought text behind it.
fn notice_of(item: &Value) -> Notice {
    let action = item.get("action");
    Notice {
        id: text_at(item, "id").to_string(),
        fallback: item.get("fallback").cloned().and_then(|value| serde_json::from_value(value).ok()),
        level: string_at(item, "level").to_string(),
        text: bounded(string_at(item, "text"), MAX_THOUGHT),
        title: item.get("title").and_then(Value::as_str).filter(|title| !title.is_empty()).map(|title| cut(title, MAX_TITLE).to_string()),
        detail: item.get("detail").and_then(Value::as_str).filter(|detail| !detail.is_empty()).map(|detail| bounded(detail, MAX_THOUGHT)),
        detail_markdown: item.get("detailFormat").and_then(Value::as_str) == Some("markdown"),
        chat_id: item.get("chatId").and_then(Value::as_str).filter(|id| !id.is_empty()).map(str::to_string),
        budget_bot: action.and_then(|action| action.get("botId")).and_then(Value::as_str).filter(|id| !id.is_empty()).map(str::to_string),
        budget_room: action.and_then(|action| action.get("roomId")).and_then(Value::as_str).filter(|id| !id.is_empty()).map(str::to_string),
        bring_back: action.and_then(|action| action.get("kind")).and_then(Value::as_str) == Some(crate::handoff::BRING_BACK_ACTION),
        earlier: item["earlier"] == true,
    }
}

/// What the divider's second span says (`Conversation.tsx` `CompactionDivider`).
pub const COMPACTION_DETAIL: &str = "The agent continued from a summary";

/// A successful compaction is a lasting boundary in the thread, not a disposable notice
/// (`Conversation.tsx` `isCompactionNotice`): an info notice in the compaction wording.
pub fn is_compaction_notice(notice: &Notice) -> bool {
    crate::turns::is_compaction(&notice.level, &notice.text)
}

/// The divider's title: a kept summary's marker reads as the boundary it is.
pub fn compaction_title(notice: &Notice) -> &str {
    if notice.text.starts_with("Earlier") { "Earlier conversation compacted" } else { &notice.text }
}

/// The last assistant with visible text is the answer, including a reply-shaped message followed by
/// more calls. The model has one answer slot, so the other assistant prose stays in its process.
fn last_answer(rest: &[Value]) -> Option<usize> {
    rest.iter().enumerate().rev().find_map(|(at, item)| {
        (kind_of(item) == "assistant" && visible(string_at(item, "text"))).then_some(at)
    })
}

fn visible(text: &str) -> bool {
    text.chars().any(char::is_alphanumeric)
}

/// A step id made unique within its turn: the first use keeps the plain id, repeats (the same
/// item id shared by a turn's blocks) gain an occurrence suffix, so opening one thought can
/// never open its same-id siblings.
fn unique_thought_id(counts: &mut HashMap<String, usize>, base: String) -> String {
    let n = counts.entry(base.clone()).or_insert(0);
    *n += 1;
    if *n == 1 { base } else { format!("{base}#{}", *n) }
}

fn push_thought(steps: &mut Vec<Step>, item: &Value, text: &str, streaming: bool, counts: &mut HashMap<String, usize>) {
    if !visible(text) {
        return;
    }
    steps.push(Step::Thought { id: unique_thought_id(counts, format!("{}-thought", text_at(item, "id"))), text: bounded(text, MAX_THOUGHT), took: thought_took(timestamp(item, "at"), timestamp(item, "endedAt")), streaming });
}

/// How long a settled thought ran, once that is worth saying: under the web's floor
/// (`tool-row.ts` `TOOK_AFTER_MS`, the same floor a call's row takes) a duration is noise.
pub fn thought_took(at: Option<u64>, ended_at: Option<u64>) -> Option<String> {
    let (at, ended_at) = (at?, ended_at?);
    let ms = ended_at.saturating_sub(at) as f64;
    (ms >= crate::tool_row::TOOK_AFTER_MS).then(|| duration(ms))
}

/// A thought's one-line summary (`Conversation.tsx` `summaryLine`): the first line with the markers
/// its body renders as style taken out, and inline code kept as code so the folded line keeps its
/// shape as it opens into the body's first line. With no code span it is one plain run.
pub fn thought_summary(text: &str) -> Vec<crate::model::SummaryPart> {
    use crate::model::SummaryPart;
    let first = text.trim().lines().find(|line| !line.trim().is_empty()).unwrap_or("");
    let cleaned: String = first.replace("**", "").replace("__", "");
    // Split on `code` spans like the web's /(`[^`]+`)/: a span needs both backticks and a body.
    let mut parts: Vec<SummaryPart> = Vec::new();
    let mut rest = cleaned.as_str();
    let mut saw_code = false;
    loop {
        let Some(open) = rest.find('`') else { break };
        let Some(close_rel) = rest[open + 1..].find('`') else { break };
        let close = open + 1 + close_rel;
        if close == open + 1 {
            // An empty `` pair is no span (the web's [^`]+): its backticks fall to the plain run.
            rest = &rest[close + 1..];
            parts.push(SummaryPart::Text(String::from("`")));
            continue;
        }
        saw_code = true;
        if open > 0 {
            parts.push(SummaryPart::Text(rest[..open].to_string()));
        }
        parts.push(SummaryPart::Code(rest[open + 1..close].to_string()));
        rest = &rest[close + 1..];
    }
    if !saw_code {
        // No span matched: the web's split is one part and returns the line as it stands.
        return vec![SummaryPart::Text(cleaned)];
    }
    if !rest.is_empty() {
        parts.push(SummaryPart::Text(rest.replace('`', "")));
    }
    // Plain runs around a span keep their backticks stripped, as the web strips them per part.
    for part in parts.iter_mut() {
        if let SummaryPart::Text(run) = part {
            *run = run.replace('`', "");
        }
    }
    parts.into_iter().filter(|part| !matches!(part, SummaryPart::Text(run) if run.is_empty())).collect()
}

/// One call's row. The whole chat is folded again on every streamed word, and reading a call's output for what it says is
/// most of that work, so the rows are kept by what they were read from (without their output, which the item still holds).
fn tool_call(item: &Value, workspace: &str) -> ToolCall {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut hasher = DefaultHasher::new();
    (item, workspace).hash(&mut hasher);
    let key = hasher.finish();
    let kept = rows().get_mut(&key).map(|(row, used)| { *used = true; row.clone() });
    if let Some(mut row) = kept {
        row.output = bounded(string_at(item, "output"), MAX_OUTPUT);
        return row;
    }
    let mut row = read_tool_call(item, workspace);
    let output = std::mem::take(&mut row.output);
    rows().insert(key, (row.clone(), true));
    row.output = output;
    row
}

/// Rows `tool_call` read, and whether a fold since the last tidy used them. One store for every thread: a chat opened on
/// a worker leaves its rows for the window's own folds.
fn rows() -> std::sync::MutexGuard<'static, HashMap<u64, (ToolCall, bool)>> {
    static ROWS: std::sync::LazyLock<std::sync::Mutex<HashMap<u64, (ToolCall, bool)>>> = std::sync::LazyLock::new(Default::default);
    ROWS.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
/// Rows of other chats kept beside the open one's.
const SPARE_ROWS: usize = 2_000;

/// After a fold: once the rows it did not use outnumber the ones it did, only its own are kept.
fn forget_old_rows() {
    let mut rows = rows();
    let used = rows.values().filter(|(_, used)| *used).count();
    if rows.len() > 2 * used + SPARE_ROWS { rows.retain(|_, (_, used)| *used); }
    for (_, used) in rows.values_mut() { *used = false; }
}

fn read_tool_call(item: &Value, workspace: &str) -> ToolCall {
    let (declared, server) = tool_kind(item);
    let category = string_at(item, "category");
    let args = args_of(item);
    let status = status_of(item);
    let output = bounded(string_at(item, "output"), MAX_OUTPUT);
    let name = string_at(item, "name");
    let mut kind = match_kind(declared, category, name);
    let facts = output_facts(item, output.as_str());
    if declared == "command" && category == "command" && facts.test {
        kind = Kind::Test;
    }
    let first_path = paths(item).first().cloned().unwrap_or_else(|| args.get("path").and_then(Value::as_str).unwrap_or("").to_string());
    let target_summary = string_at(item, "summary");
    let tense = Tense(status);
    let prefix = |running: &str, done: &str, error: &str| tense.word(running, done, error).to_string();
    let (verb, target, mut tail, mut fact) = match kind {
        Kind::Read => (prefix("Reading", "Read", "Couldn't read"), first_path.or_empty(target_summary), String::new(), String::new()),
        Kind::Edit | Kind::Write => {
            let done = if kind == Kind::Edit { "Edited" } else { "Wrote" };
            let failed = if kind == Kind::Edit { "Couldn't edit" } else { "Couldn't write" };
            (prefix(if kind == Kind::Edit { "Editing" } else { "Writing" }, done, failed), first_path.or_empty(target_summary), String::new(), String::new())
        }
        Kind::Command | Kind::Test => {
            let command = ["command", "cmd", "script", "code", "input"].iter().find_map(|key| args.get(*key).and_then(Value::as_str)).unwrap_or(target_summary);
            (prefix("Running", "Ran", "Couldn't run"), command_line(command), String::new(), String::new())
        }
        Kind::Search => {
            let pattern = ["pattern", "query", "regex", "glob", "q"].iter().find_map(|key| args.get(*key).and_then(Value::as_str)).unwrap_or(target_summary);
            let directory = args.get("path").and_then(Value::as_str).or_else(|| first_path.is_empty().then_some("")).map_or_else(|| first_path.clone(), str::to_string);
            (prefix("Searching for", "Searched for", "Couldn't search for"), bound_line(pattern, 160), if directory.is_empty() { String::new() } else { format!("in {directory}") }, String::new())
        }
        Kind::Web => {
            if let Some(url) = args.get("url").and_then(Value::as_str) {
                (prefix("Fetching", "Fetched", "Couldn't fetch"), web_target(url), String::new(), String::new())
            } else {
                let query = args.get("query").or_else(|| args.get("q")).and_then(Value::as_str).unwrap_or_else(|| args.get("summary").and_then(Value::as_str).unwrap_or("")).to_string();
                (prefix("Searching the web for", "Searched the web for", "Couldn't search the web for"), query, String::new(), String::new())
            }
        }
        Kind::Plan => (prefix("Updating", "Updated", "Couldn't update"), "the plan".to_string(), String::new(), String::new()),
        Kind::Mcp => {
            let raw_name = string_at(item, "name");
            let server_name = server.unwrap_or("mcp");
            let tool = raw_name.split_once("__").and_then(|(_, rest)| rest.split_once("__")).map_or(raw_name, |(_, tool)| tool);
            (
                format!("{} {server_name}:", tense.word("Asking", "Asked", "Couldn't ask")),
                tool.split(['_', '-', '.']).collect::<Vec<_>>().join(" ").to_lowercase(),
                String::new(),
                String::new(),
            )
        }
        Kind::Script => {
            let purpose = args.get("code").and_then(Value::as_str).unwrap_or(args_text(item)).lines().map(str::trim).find(|line| !line.is_empty() && !line.starts_with("//")).unwrap_or("");
            (prefix("Running a script:", "Ran a script:", "Script failed:"), bound_line(purpose, 60), String::new(), String::new())
        }
        Kind::Other | Kind::Agent => (prefix("Using", "Used", "Couldn't use"), if target_summary.is_empty() { name.to_string() } else { target_summary.to_string() }, String::new(), String::new()),
    };
    if tense.0 == Status::Running {
        fact.clear();
    } else if matches!(kind, Kind::Edit | Kind::Write) {
        if let Some((added, removed)) = diff_stat(item) {
            fact = if kind == Kind::Write {
                if added > 0 { format!("+{added}") } else { String::new() }
            } else {
                change_fact(added, removed)
            };
        }
    } else if matches!(kind, Kind::Command | Kind::Test | Kind::Search | Kind::Read) {
        fact = facts.words.join(" · ");
        if fact.is_empty() && item.get("facts").and_then(Value::as_array).is_some() {
            fact = fact_strings(item.get("facts")).join(" · ");
        }
        if fact.is_empty() {
            if let Some(exit) = item.get("exitCode").and_then(Value::as_i64)
                && matches!(kind, Kind::Command | Kind::Test) && (status == Status::Failed || exit != 0) {
                fact = format!("exit {exit}");
            }
            if fact.is_empty() && kind == Kind::Read && !item.get("truncated").and_then(Value::as_bool).unwrap_or(false) {
                let lines = line_count(&output);
                if lines > 0 {
                    fact = plural(lines, "line");
                }
            } else if fact.is_empty() && kind == Kind::Search {
                let lines = line_count(&output);
                fact = if item.get("truncated").and_then(Value::as_bool).unwrap_or(false) { String::new() } else if lines == 0 { "no results".to_string() } else { plural(lines, "result") };
            }
        }
        if fact.is_empty() && matches!(kind, Kind::Command | Kind::Test) && status == Status::Done {
            let lines = line_count(&output);
            fact = if lines > 0 { plural(lines, "line") } else { "no output".to_string() };
        }
    } else if kind == Kind::Plan {
        let list = item.get("todos").or_else(|| item.get("facts").and_then(|facts| facts.get("todos"))).and_then(Value::as_array);
        if let Some(list) = list {
            let done = list.iter().filter(|entry| entry.get("status").and_then(Value::as_str).map(is_done).unwrap_or(false)).count();
            fact = format!("{done} of {} done", list.len());
            tail = format!("({})", plural(list.len(), "step"));
        }
    } else if kind == Kind::Script
        && let Some(calls) = item.get("script").and_then(|script| script.get("calls")).and_then(Value::as_array) {
        fact = plural(calls.len(), "call");
        let failed = calls.iter().filter(|call| status_of(call) == Status::Failed).count();
        if failed > 0 {
            fact.push_str(&format!(" · {failed} failed"));
        }
    }
    if matches!(kind, Kind::Mcp) {
        fact.clear();
    }
    if !facts.words.is_empty() && matches!(kind, Kind::Command | Kind::Test | Kind::Search) {
        fact = facts.words.join(" · ");
    }
    if status == Status::Failed && !fact.starts_with("exit ") && !facts.test && !facts.search {
        fact.clear();
    }
    let error = if status == Status::Failed {
        bounded(&item.get("error").and_then(Value::as_str).map(str::to_string).unwrap_or_else(|| error_line(&output)), MAX_THOUGHT)
    } else {
        facts.error.as_deref().map(|error| bounded(error, 140)).unwrap_or_default()
    };
    // The web's own sentence (shared/tool-row.ts, ported) words the row when the item reads as one; the wording above is the fallback.
    let (mut verb, mut target) = (verb, target);
    let mut error = error;
    if let Ok(typed) = <crate::turns::ToolItem as serde::Deserialize>::deserialize(item) {
        let sentence = crate::tool_row::tool_sentence(&typed, workspace);
        verb = sentence.verb;
        target = sentence.target;
        tail = sentence.rest.unwrap_or_default();
        if tense.0 != Status::Running && kind != Kind::Mcp {
            fact = sentence.facts.join(" · ");
        }
        if let Some(line) = sentence.error {
            error = bounded(&line, MAX_THOUGHT);
        }
    }
    let mut call = ToolCall::new(text_at(item, "id"), kind, &verb, &target).status(status).tail(&tail).fact(&fact).diff(diff_rows(item)).output(&output);
    // The `error` builder marks a call failed; a done call keeps only its quiet note.
    call.error = error;
    call.status = status;
    if kind == Kind::Mcp
        && let Some(letter) = server.and_then(|name| name.chars().next()) {
        call.monogram = Some(letter.to_ascii_uppercase());
    }
    call.jobs = jobs_of(item);
    call
}

fn jobs_of(item: &Value) -> Vec<BackgroundJob> {
    item.get("jobs").and_then(Value::as_array).into_iter().flatten().take(MAX_JOBS).filter_map(background_job).collect()
}

/// Read the normalized job report only: a live report stays monotonic from here, since the server has already
/// merged progress and prevented a later poll from reopening work that ended.
fn background_job(item: &Value) -> Option<BackgroundJob> {
    let kind = match item.get("kind")?.as_str()? {
        "shell" => JobKind::Shell,
        "task" => JobKind::Task,
        _ => return None,
    };
    let status = match item.get("status")?.as_str()? {
        "running" => JobStatus::Running,
        "done" => JobStatus::Done,
        "failed" => JobStatus::Failed,
        "stopped" => JobStatus::Stopped,
        _ => return None,
    };
    let text = |key| item.get(key).and_then(Value::as_str).filter(|text| !text.trim().is_empty());
    Some(BackgroundJob {
        id: text("id")?.to_string(),
        kind,
        status,
        label: text("label")?.to_string(),
        title: text("title").map(str::to_string),
        started_at: item.get("startedAt").and_then(Value::as_u64),
        ended_at: item.get("endedAt").and_then(Value::as_u64),
        duration_ms: item.get("durationMs").and_then(Value::as_u64),
        exit_code: item.get("exitCode").and_then(Value::as_i64),
        output: item.get("output").and_then(Value::as_str).map(str::to_string),
    })
}

fn read_todos_from_tool(item: &Value) -> Vec<Todo> {
    if let Some(todos) = item.get("facts").and_then(|facts| facts.get("todos")) {
        return read_todos(todos);
    }
    read_todos(item.get("todos").unwrap_or(&Value::Null))
}

fn read_todos(value: &Value) -> Vec<Todo> {
    value.as_array().into_iter().flatten().take(MAX_TODOS).filter_map(|entry| {
        let text = ["text", "content", "task"].iter().find_map(|key| entry.get(*key).and_then(Value::as_str)).filter(|text| !text.trim().is_empty())?;
        let status = entry.get("status").and_then(Value::as_str).unwrap_or_else(|| if entry.get("done").and_then(Value::as_bool).unwrap_or(false) { "completed" } else { "pending" });
        Some(Todo { phase: entry.get("phase").and_then(Value::as_str).map(str::trim).filter(|phase| !phase.is_empty()).map(str::to_string), text: cut(text, MAX_THOUGHT), status: status.to_string(), done: is_done(status) })
    }).collect()
}

fn todos_at(snapshot: &Value, key: &str) -> Vec<Todo> {
    snapshot.get(key).map(read_todos).unwrap_or_default()
}

/// Where a delegated run went: its `computer` (a name, or `{name, state}` as the server tags remote rows) and how that link
/// stands. A run still going on a computer that dropped waits for it; one that settled interrupted there lost it.
fn run_computer(run: &Value, status: &str) -> Option<(String, crate::computers::RunLink)> {
    use crate::computers::RunLink;
    let computer = run.get("computer")?;
    let name = computer.as_str().or_else(|| computer.get("name").and_then(Value::as_str)).filter(|n| !n.trim().is_empty())?;
    let offline = computer.get("state").and_then(Value::as_str).is_some_and(|s| s != "online") || run.get("linkState").and_then(Value::as_str) == Some("reconnecting");
    let lower = status.to_ascii_lowercase();
    let link = if lower.contains("interrupt") && offline { RunLink::Lost } else if offline && !is_done(status) { RunLink::Waiting } else { RunLink::Live };
    Some((cut(name, 80), link))
}

fn is_done(status: &str) -> bool {
    let lower = status.to_ascii_lowercase().replace([' ', '-'], "_");
    lower == "done" || lower == "completed" || lower == "complete" || lower.contains("done") || lower.contains("complete")
}

fn tool_plan(item: &Value) -> Option<Plan> {
    if status_of(item) == Status::Failed {
        return None;
    }
    let facts = item.get("facts");
    let argument_plan = args_of(item);
    let body = item.get("plan").or_else(|| facts.and_then(|facts| facts.get("plan"))).or_else(|| argument_plan.get("plan"))?;
    let (title, markdown) = match body {
        Value::String(markdown) => (None, markdown.clone()),
        Value::Object(_) => {
            let title = body.get("title").and_then(Value::as_str).unwrap_or("Plan");
            let entries = body.get("items").or_else(|| body.get("entries")).and_then(Value::as_array).map(|items| items.iter().filter_map(|entry| entry.as_str().or_else(|| entry.get("text")?.get("content")?.as_str()).or_else(|| entry.get("content").and_then(Value::as_str))).collect::<Vec<_>>()).unwrap_or_default();
            let markdown = body.get("plan").and_then(Value::as_str).map(str::to_string).unwrap_or_else(|| entries.iter().map(|entry| format!("1. {entry}")).collect::<Vec<_>>().join("\n"));
            (Some(title.to_string()), markdown)
        }
        _ => return None,
    };
    let mut title = title.unwrap_or_default();
    let mut items = Vec::new();
    let mut in_code = false;
    for raw in markdown.lines() {
        let line = raw.trim();
        if line.starts_with("```") {
            in_code = !in_code;
            continue;
        }
        if in_code {
            continue;
        }
        if line.starts_with('#') {
            if title.is_empty() {
                title = line.trim_start_matches('#').trim().to_string();
            }
            continue;
        }
        let cleaned = strip_list_marker(line).trim();
        if !cleaned.is_empty() {
            items.push(cut(cleaned, 500));
        }
        if items.len() >= 100 {
            break;
        }
    }
    (!items.is_empty()).then(|| Plan { title: if title.is_empty() { "Plan".to_string() } else { title }, items })
}

fn strip_list_marker(line: &str) -> &str {
    if line.starts_with('-') || line.starts_with('*') || line.starts_with('+') {
        return line[1..].trim_start();
    }
    let digits = line.chars().take_while(char::is_ascii_digit).count();
    if digits > 0 && matches!(line.as_bytes().get(digits), Some(b'.' | b')')) {
        return line[digits + 1..].trim_start();
    }
    line
}

fn agents_step(item: &Value, info: &Value) -> Step {
    let runs = info.get("runs").and_then(Value::as_array).map(|runs| runs.iter().take(64).map(|run| {
        let name = ["agent", "name", "subagent_type"].iter().find_map(|key| run.get(*key).and_then(Value::as_str)).unwrap_or("agent");
        let task = ["task", "assignment", "brief", "description", "goal", "prompt"].iter().find_map(|key| run.get(*key).and_then(Value::as_str)).unwrap_or("");
        let status = string_at(run, "status");
        let mut meta = Vec::new();
        if let Some(n) = run.get("toolCount").and_then(Value::as_u64) {
            meta.push(plural(n as usize, "tool"));
        }
        if let Some(n) = run.get("tokens").and_then(Value::as_u64) {
            meta.push(short_number(n));
        }
        if let Some(n) = run.get("durationMs").and_then(Value::as_u64) {
            meta.push(run_span(n as f64));
        }
        if let Some(n) = run.get("cost").and_then(Value::as_f64) {
            meta.push(format!("${n:.4}"));
        }
        AgentRun { name: name.to_string(), task: cut(task, 4000), meta: meta.join(" · "), done: is_done(status), computer: run_computer(run, status) }
    }).collect::<Vec<_>>()).unwrap_or_default();
    let names = runs.iter().map(|run| run.name.as_str()).take(3).collect::<Vec<_>>().join(", ");
    let verb = Tense(status_of(item)).word("Running", "Ran", "Couldn't run");
    Step::Agents { id: text_at(item, "id").to_string(), title: format!("{verb} {}: {names}", plural(runs.len(), "agent")), runs, jobs: jobs_of(item) }
}

fn short_number(n: u64) -> String {
    if n >= 1_000_000 { format!("{:.1}M tok", n as f64 / 1_000_000.0) }
    else if n >= 1_000 { format!("{:.1}k tok", n as f64 / 1_000.0) }
    else { format!("{n} tok") }
}

fn change_files(item: &Value, files: &mut Vec<FileChange>, totals: &mut HashMap<String, (u32, u32)>, shared: &mut BTreeSet<String>) {
    // A key that is present but null (the server writes `diff: null` on a read) is not a change.
    let set = |v: &Value, key: &str| v.get(key).is_some_and(|x| !x.is_null());
    let changes = matches!(string_at(item, "category"), "edit" | "write") || set(item, "diff") || set(item, "diffStat") || item.get("facts").is_some_and(|facts| set(facts, "diff") || set(facts, "diffStat"));
    if !changes || status_of(item) == Status::Failed {
        return;
    }
    let paths = paths(item);
    if let Some((added, removed)) = diff_stat(item) {
        if paths.len() == 1 {
            let entry = totals.entry(paths[0].clone()).or_default();
            entry.0 = entry.0.saturating_add(added);
            entry.1 = entry.1.saturating_add(removed);
        } else {
            shared.extend(paths.iter().cloned());
        }
    }
    for path in paths {
        let split = path.rfind('/');
        let (dir, name) = split.map_or(("", path.as_str()), |at| (&path[..=at], &path[at + 1..]));
        if !files.iter().any(|file| file.dir == dir && file.name == name) {
            files.push(FileChange { dir: dir.to_string(), name: name.to_string(), added: 0, removed: 0 });
        }
    }
    for file in files.iter_mut() {
        let path = format!("{}{}", file.dir, file.name);
        if !shared.contains(&path)
            && let Some((added, removed)) = totals.get(&path) {
            file.added = *added;
            file.removed = *removed;
        }
    }
}

/// A diff's lines (`item.diff`, or `item.facts.diff`) as numbered rows, bounded; the PR tour reuses it for a file's diff.
pub fn diff_rows(item: &Value) -> Vec<DiffRow> {
    let diff = item.get("diff").or_else(|| item.get("facts").and_then(|facts| facts.get("diff")));
    let Some(lines) = diff.and_then(|diff| diff.get("lines")).and_then(Value::as_array) else { return Vec::new() };
    let mut rows = Vec::new();
    let mut old: Option<u32> = None;
    let mut new: Option<u32> = None;
    for line in lines.iter().take(MAX_DIFF_ROWS) {
        let kind = match string_at(line, "kind") {
            "add" => DiffKind::Add,
            "del" | "remove" => DiffKind::Remove,
            "hunk" | "gap" => DiffKind::Hunk,
            "ctx" | "context" => DiffKind::Context,
            _ => continue,
        };
        if kind == DiffKind::Hunk {
            if let Some(spec) = line.get("oldStart").and_then(Value::as_u64) {
                old = u32::try_from(spec).ok();
                new = line.get("newStart").and_then(Value::as_u64).and_then(|n| u32::try_from(n).ok());
            } else {
                old = None;
                new = None;
            }
            rows.push(DiffRow { kind, old: 0, new: 0, text: bounded(string_at(line, "text"), 400) });
            continue;
        }
        let explicit = line.get("line").and_then(Value::as_u64).and_then(|n| u32::try_from(n).ok());
        let (o, n) = match kind {
            DiffKind::Remove => {
                let value = explicit.or(old).unwrap_or(0);
                old = Some(value.saturating_add(1));
                (value, 0)
            }
            DiffKind::Add => {
                let value = explicit.or(new).unwrap_or(0);
                if line.get("line").is_some() { old = new; }
                new = Some(value.saturating_add(1));
                (0, value)
            }
            _ => {
                let value = explicit.or(new).unwrap_or(0);
                let old_value = if line.get("line").is_some() { value } else { old.unwrap_or(value) };
                old = Some(old_value.saturating_add(1));
                new = Some(value.saturating_add(1));
                (old_value, value)
            }
        };
        rows.push(DiffRow { kind, old: o, new: n, text: bounded(string_at(line, "text"), 400) });
    }
    if let Some(more) = lines.len().checked_sub(MAX_DIFF_ROWS).filter(|more| *more > 0) {
        rows.push(DiffRow { kind: DiffKind::Hunk, old: 0, new: 0, text: format!("{more} more lines") });
    }
    rows
}

#[derive(Clone, Copy)]
struct Tense(Status);
impl Tense {
    fn word<'a>(self, running: &'a str, done: &'a str, failed: &'a str) -> &'a str {
        match self.0 { Status::Running => running, Status::Done => done, Status::Failed => failed }
    }
}

struct OutputFacts {
    words: Vec<String>,
    error: Option<String>,
    test: bool,
    search: bool,
}

fn output_facts(item: &Value, output: &str) -> OutputFacts {
    let mut facts = fact_strings(item.get("facts"));
    let mut error = item.get("error").and_then(Value::as_str).map(str::to_string).or_else(|| item.get("facts").and_then(|facts| facts.get("error")).and_then(Value::as_str).map(str::to_string));
    let mut test = item.get("toolKind").and_then(Value::as_str) == Some("test") || item.get("facts").and_then(|facts| facts.get("kind").or_else(|| facts.get("failed"))).is_some();
    let mut search = false;
    let truncated = item.get("truncated").and_then(Value::as_bool).unwrap_or(false);
    let lines = output.lines().take(if truncated { 200 } else { 600 }).collect::<Vec<_>>();
    if facts.is_empty() && status_of(item) != Status::Running {
        if let Some(summary) = lines.iter().find(|line| line.trim_start().starts_with("Tests:") || line.trim_start().starts_with("Tests ")) {
            let passed = count_word(summary, "passed");
            let failed = count_word(summary, "failed");
            let skipped = count_word(summary, "skipped") + count_word(summary, "todo");
            if passed + failed + skipped > 0 {
                tally(&mut facts, passed, failed, skipped);
                test = true;
                error = error.or_else(|| lines.iter().find_map(|line| line.trim_start().strip_prefix("FAIL ").and_then(|rest| rest.split_once(" > ").map(|(_, name)| name.to_string()))));
            }
        }
        if facts.is_empty() {
            let results = lines.iter().filter(|line| line.starts_with("test result:")).collect::<Vec<_>>();
            if !results.is_empty() {
                let passed = results.iter().map(|line| count_word(line, "passed")).sum();
                let failed = results.iter().map(|line| count_word(line, "failed")).sum();
                let skipped = results.iter().map(|line| count_word(line, "ignored")).sum();
                tally(&mut facts, passed, failed, skipped);
                test = true;
                error = error.or_else(|| lines.iter().find_map(|line| line.strip_prefix("test ").and_then(|line| line.strip_suffix(" ... FAILED")).map(str::to_string)));
            }
        }
        if matches!(string_at(item, "category"), "search" | "other") && facts.is_empty() && !truncated {
            let mut matched = 0;
            let mut files = BTreeSet::new();
            for line in lines.iter().filter(|line| !line.trim().is_empty()) {
                if let Some(hit) = grep_hit(line) {
                    files.insert(hit.to_string());
                    matched += 1;
                }
            }
            if matched > 0 {
                facts = vec![format!("{} in {}", plural(matched, "result"), plural(files.len(), "file"))];
                search = true;
            }
        }
    }
    facts.truncate(MAX_FACTS);
    OutputFacts { words: facts, error, test, search }
}

fn fact_strings(facts: Option<&Value>) -> Vec<String> {
    match facts {
        Some(Value::Array(values)) => values.iter().filter_map(Value::as_str).map(|fact| cut(fact, 140)).collect(),
        Some(Value::Object(map)) => ["facts", "lines", "summary"].iter().find_map(|key| map.get(*key)).and_then(|value| value.as_array()).map(|values| values.iter().filter_map(Value::as_str).map(|fact| cut(fact, 140)).collect()).unwrap_or_default(),
        _ => Vec::new(),
    }
}

/// Return the path part only for the two number-separated forms that grep and rg emit.
fn grep_hit(line: &str) -> Option<&str> {
    let colon = line.find(':')?;
    let path = &line[..colon];
    if path.is_empty() || path.contains(char::is_whitespace) || !line[colon + 1..].starts_with(|c: char| c.is_ascii_digit()) {
        return None;
    }
    let digits = line[colon + 1..].chars().take_while(char::is_ascii_digit).count();
    (line.as_bytes().get(colon + 1 + digits) == Some(&b':')).then_some(path)
}

fn tally(facts: &mut Vec<String>, passed: u64, failed: u64, skipped: u64) {
    if passed > 0 { facts.push(format!("{passed} passed")); }
    if failed > 0 { facts.push(format!("{failed} failed")); }
    if skipped > 0 { facts.push(format!("{skipped} skipped")); }
}

fn count_word(line: &str, word: &str) -> u64 {
    let words = line.split_whitespace().collect::<Vec<_>>();
    words.windows(2).find_map(|pair| (pair[1].trim_matches(|c: char| !c.is_alphabetic()) == word).then(|| pair[0].trim_start_matches(|c: char| !c.is_ascii_digit())).and_then(|n| n.parse().ok())).unwrap_or(0)
}


/// The 4 KB argument bound is applied before parsing; a value cut at a JSON boundary falls back to summary.
fn bounded_args(text: &str) -> String {
    bounded(text, MAX_ARGS)
}
fn diff_stat(item: &Value) -> Option<(u32, u32)> {
    let stat = item.get("diffStat").or_else(|| item.get("diff")).or_else(|| item.get("facts").and_then(|facts| facts.get("diffStat").or_else(|| facts.get("diff"))))?;
    Some((stat.get("added")?.as_u64()?.min(u32::MAX as u64) as u32, stat.get("removed")?.as_u64()?.min(u32::MAX as u64) as u32))
}

fn change_fact(added: u32, removed: u32) -> String {
    [(added > 0).then(|| format!("+{added}")), (removed > 0).then(|| format!("−{removed}"))].into_iter().flatten().collect::<Vec<_>>().join(" ")
}

fn args_of(item: &Value) -> Map<String, Value> {
    let args = item.get("args").unwrap_or(&Value::Null);
    args.as_object().cloned().or_else(|| serde_json::from_str::<Value>(&bounded_args(args.as_str().unwrap_or(""))).ok().and_then(|value| value.as_object().cloned())).unwrap_or_default()
}

fn args_text(item: &Value) -> &str {
    item.get("args").and_then(Value::as_str).unwrap_or_else(|| item.get("code").and_then(Value::as_str).unwrap_or(""))
}

fn tool_kind(item: &Value) -> (&str, Option<&str>) {
    let declared = item.get("toolKind").and_then(Value::as_str).unwrap_or_else(|| item.get("category").and_then(Value::as_str).unwrap_or("other"));
    if let Some(server) = declared.strip_prefix("mcp:") {
        return ("mcp", Some(server));
    }
    if declared == "mcp" {
        return ("mcp", Some(item.get("name").and_then(Value::as_str).and_then(|name| name.strip_prefix("mcp__")).and_then(|rest| rest.split("__").next()).unwrap_or("m")));
    }
    (declared, None)
}

fn match_kind(declared: &str, category: &str, name: &str) -> Kind {
    match declared {
        "read" => Kind::Read,
        "edit" => Kind::Edit,
        "write" => Kind::Write,
        "command" => Kind::Command,
        "test" => Kind::Test,
        "search" => Kind::Search,
        "web" => Kind::Web,
        "agent" => Kind::Agent,
        "plan" | "todo" => Kind::Plan,
        "script" => Kind::Script,
        _ if name.starts_with("mcp__") => Kind::Mcp,
        _ if !category.is_empty() && category != "other" => match_kind(category, "", name),
        _ => Kind::Other,
    }
}


fn is_plan(call: &ToolCall) -> bool { call.kind == Kind::Plan }

/// Compact successive plan updates as the web fold does, retaining the newest id and state.
fn compact_plans(steps: Vec<Step>) -> Vec<Step> {
    let mut compact = Vec::new();
    for step in steps {
        if let Some(Step::Tool(last)) = compact.last_mut()
            && is_plan(last) && matches!(&step, Step::Tool(next) if is_plan(next)) {
            *last = match step { Step::Tool(call) => call, _ => unreachable!() };
            continue;
        }
        compact.push(step);
    }
    compact
}



fn status_of(item: &Value) -> Status {
    match string_at(item, "status") {
        "done" | "completed" | "complete" | "success" | "succeeded" | "ok" | "stopped" | "cancelled" | "canceled" | "finished" => Status::Done,
        "error" | "failed" | "failure" => Status::Failed,
        // An explicit unfinished flag, or an unknown live state, never reads as a result.
        _ => Status::Running,
    }
}

fn pending_request(request: &Value) -> Request {
    let options = request.get("options").and_then(Value::as_array).map(|list| list.iter().take(MAX_CHOICES).filter_map(Value::as_str).map(|choice| cut(choice, 500)).collect::<Vec<_>>()).unwrap_or_default();
    let kind = string_at(request, "kind");
    let lowered = options.iter().map(|choice| choice.to_lowercase()).collect::<Vec<_>>();
    let is_approval = kind == "confirm" || (kind == "select" && lowered.len() == 2 && lowered.contains(&"approve".to_string()) && lowered.contains(&"deny".to_string()));
    let choices = options;
    let details = request.get("optionDetails").and_then(Value::as_array).map(|list| list.iter().take(MAX_CHOICES).map(|detail| cut(detail.as_str().unwrap_or(""), 500)).collect()).unwrap_or_default();
    let secret = request.get("secret").and_then(Value::as_bool).unwrap_or(false);
    // A secret input never starts from the prefill: nothing the harness already saw is typed back into the mask.
    let prefill = if secret { String::new() } else { request.get("prefill").and_then(Value::as_str).unwrap_or("").to_string() };
    Request {
        id: text_at(request, "id").to_string(),
        kind: match kind {
            "input" => RequestKind::Text { secret },
            "editor" => RequestKind::Editor,
            "form" => RequestKind::Form,
            _ if is_approval => RequestKind::Approval,
            _ => RequestKind::Question { choices },
        },
        title: request.get("title").and_then(Value::as_str).unwrap_or("Request").to_string(),
        detail: ["description", "detail"].iter().find_map(|key| request.get(*key).and_then(Value::as_str)).unwrap_or("").to_string(),
        subject: cut(subject(request), 1000),
        waited: request.get("waited").and_then(Value::as_u64).unwrap_or(0).min(u32::MAX as u64) as u32,
        expires_at: request.get("expiresAt").and_then(Value::as_u64),
        details,
        prefill,
        placeholder: request.get("placeholder").and_then(Value::as_str).unwrap_or("").to_string(),
    }
}

fn request_title(request: &Value) -> &str {
    request.get("title").and_then(Value::as_str).unwrap_or("")
}

fn request_kind_word(request: &Value) -> String {
    let options: Vec<String> = request.get("options").and_then(Value::as_array).map(|list| list.iter().filter_map(Value::as_str).map(str::to_string).collect()).unwrap_or_default();
    turns::request_kind_word(string_at(request, "kind"), Some(&options))
}

/// The opened request row's whole ask (`RequestRow`'s `<pre>`): the title, the message, and the
/// denial reason when there was one, each kept only when present.
fn request_detail(request: &Value, denial: Option<&str>) -> String {
    let reason = denial.map(|denial| format!("Denial reason: {denial}"));
    [Some(request_title(request)), request.get("message").and_then(Value::as_str), reason.as_deref()]
        .into_iter()
        .flatten()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("\n\n")
}

fn subject(request: &Value) -> &str {
    ["message", "subject", "description", "detail"].iter().find_map(|key| request.get(*key).and_then(Value::as_str)).unwrap_or("")
}

fn error_line(output: &str) -> String {
    let lines = output.lines().map(str::trim).filter(|line| !line.is_empty()).collect::<Vec<_>>();
    let line = lines.iter().rev().find(|line| has_error_word(line)).or_else(|| lines.last()).copied();
    line.map(|line| bound_line(line, 140)).unwrap_or_default()
}

fn has_error_word(line: &str) -> bool {
    let mut word = String::new();
    for c in line.chars().chain(std::iter::once(' ')) {
        if c.is_ascii_alphabetic() {
            word.push(c.to_ascii_lowercase());
            continue;
        }
        if matches!(word.as_str(), "error" | "errors" | "failed" | "failure" | "fatal" | "exception" | "denied" | "cannot" | "unable" | "invalid" | "refused" | "panic" | "timeout" | "timed out" | "not found" | "no such") {
            return true;
        }
        word.clear();
    }
    false
}

fn command_line(command: &str) -> String {
    let line = command.lines().map(str::trim).find(|line| !line.is_empty() && (!line.starts_with('#') || line.starts_with("#!"))).unwrap_or("");
    bound_line(line, 60)
}

fn web_target(url: &str) -> String {
    let Some((_, rest)) = url.split_once("://") else { return bound_line(url, 300) };
    let without_query = rest.split(['?', '#']).next().unwrap_or(rest);
    cut(without_query.trim_end_matches('/'), 300)
}


fn paths(item: &Value) -> Vec<String> {
    let args = args_of(item);
    let mut out = Vec::new();
    if let Some(paths) = item.get("paths").and_then(Value::as_array) {
        for path in paths.iter().take(50).filter_map(Value::as_str) {
            push_path(&mut out, path);
        }
    }
    if out.is_empty() {
        for key in ["path", "file_path", "filePath", "file", "filename", "target_file", "target_directory", "notebook_path"] {
            if let Some(path) = args.get(key).and_then(Value::as_str) {
                push_path(&mut out, path);
            }
        }
    }
    out
}

fn push_path(out: &mut Vec<String>, path: &str) {
    if out.len() < 50 && !path.is_empty() && !out.iter().any(|existing| existing == path) && !path.contains("://") {
        out.push(path.to_string());
    }
}

fn kind_of(item: &Value) -> &str { item.get("kind").and_then(Value::as_str).unwrap_or("") }
fn string_at<'a, T: ValueGet + ?Sized>(item: &'a T, key: &str) -> &'a str { item.get_value(key).and_then(Value::as_str).unwrap_or("") }

trait ValueGet {
    fn get_value(&self, key: &str) -> Option<&Value>;
}
impl ValueGet for Value {
    fn get_value(&self, key: &str) -> Option<&Value> { self.get(key) }
}
impl ValueGet for Map<String, Value> {
    fn get_value(&self, key: &str) -> Option<&Value> { self.get(key) }
}
fn text_at<'a>(item: &'a Value, key: &str) -> &'a str { string_at(item, key) }
/// A timestamp in ms; zero (a session resumed from disk carries none) is no timestamp.
fn timestamp(item: &Value, key: &str) -> Option<u64> { item.get(key).and_then(Value::as_u64).filter(|ms| *ms > 0) }

/// The machine's offset from UTC in seconds, set once by the app at startup. Tests leave it at zero, so a prompt's
/// clock is deterministic there.
pub static UTC_OFFSET_SECS: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);

fn clock(item: &Value) -> String {
    let Some(ms) = timestamp(item, "at") else { return String::new() };
    let total = (ms / 1000) as i64 + UTC_OFFSET_SECS.load(std::sync::atomic::Ordering::Relaxed);
    let local = total.rem_euclid(86_400);
    let hour = local / 3600;
    let minute = local % 3600 / 60;
    format!("{}:{minute:02} {}", match hour % 12 { 0 => 12, h => h }, if hour < 12 { "am" } else { "pm" })
}

pub fn duration(ms: f64) -> String {
    let seconds = (ms / 1000.0).round().max(0.0) as u64;
    if seconds == 0 { return "<1s".to_string(); }
    if seconds < 60 { return format!("{seconds}s"); }
    let minutes = seconds / 60;
    let rest = seconds % 60;
    if minutes < 60 {
        return if rest > 0 { format!("{minutes}m {rest}s") } else { format!("{minutes}m") };
    }
    format!("{}h {}m", minutes / 60, minutes % 60)
}

/// A run's duration as the agents step shows it: tenths of a second under ten seconds ("1.2s"),
/// where a whole second hides what is worth seeing, else the duration.
fn run_span(ms: f64) -> String {
    if ms < 10_000.0 { format!("{:.1}s", ms.max(0.0) / 1000.0) } else { duration(ms) }
}

/// "40m", "3h 12m", "2d 4h": a span of time, shortest form that stays readable
/// (`src/web/cold-resume.ts`'s `span`, which the web's usage.ts imports).
pub fn span(ms: f64) -> String {
    let min = (ms / 60_000.0).round().max(0.0) as i64;
    if min < 60 { return format!("{min}m"); }
    let h = min / 60;
    if h < 48 { return format!("{h}h {}m", min % 60); }
    format!("{}d {}h", h / 24, h % 24)
}

fn plural(n: usize, word: &str) -> String {
    let suffix = if n == 1 { "" } else { "s" };
    format!("{n} {word}{suffix}")
}

fn line_count(text: &str) -> usize {
    let trimmed = text.trim_end_matches('\n');
    if trimmed.is_empty() { 0 } else { trimmed.lines().count() }
}

fn bound_line(text: &str, limit: usize) -> String {
    one_line(text).chars().take(limit).collect()
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn cut(text: &str, limit: usize) -> String {
    if text.len() <= limit { return text.to_string(); }
    let floor = text.floor_char_boundary(limit);
    let mut out = text[..floor].to_string();
    out.push('…');
    out
}

/// Keep the head and tail of wire text, with an explicit gap instead of pretending it was complete.
fn bounded(text: &str, limit: usize) -> String {
    if text.len() <= limit { return text.to_string(); }
    let half = limit / 2;
    let mut head = text[..text.floor_char_boundary(half)].to_string();
    let mut tail_start = text.len() - half;
    while !text.is_char_boundary(tail_start) { tail_start += 1; }
    head.push_str("\n…\n");
    head.push_str(&text[tail_start..]);
    head
}

/// Prefer the normalized path, falling back to the summary when it names nothing.
trait OrEmpty {
    fn or_empty(self, fallback: &str) -> String;
}
impl<T: AsRef<str>> OrEmpty for T {
    fn or_empty(self, fallback: &str) -> String {
        if self.as_ref().is_empty() { fallback.to_string() } else { self.as_ref().to_string() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every recorded chat one after another, played as its stream would bring it: an item at a time, each prompt with
    /// its run going, each reply a word later, a call from earlier settling late. The kept fold must say what a whole one says.
    #[test]
    fn a_kept_fold_says_what_a_whole_one_says() {
        let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats");
        let mut files = std::fs::read_dir(folder).unwrap().map(|file| file.unwrap().path()).collect::<Vec<_>>();
        files.sort();
        let chats = files.iter().map(|file| serde_json::from_str::<Value>(&std::fs::read_to_string(file).unwrap()).unwrap()).collect::<Vec<_>>();
        let shown = |folded: &Folded| format!("{:#?}", (&folded.turns, &folded.source, &folded.items, &folded.todos, &folded.jobs, &folded.requests, folded.working));
        // A chat that begins below a compaction, whose calls lost their prompt.
        let compacted = json!([
            {"kind":"notice","id":"c0","level":"info","text":"Earlier messages were compacted","at":1},
            {"kind":"tool","id":"c1","name":"read","args":"{}","status":"done","output":"x","truncated":false,"category":"read","summary":"a.rs","paths":["a.rs"],"at":2},
            {"kind":"assistant","id":"c2","text":"Carried on.","thinking":"","streaming":false,"model":"one","at":3},
        ]);
        let played = std::iter::once((usize::MAX, compacted.as_array().unwrap())).chain(chats.iter().enumerate().chain(chats.iter().enumerate().map(|(at, chat)| (at + 100, chat))).map(|(at, chat)| (at, chat["items"].as_array().unwrap())));
        let mut record = json!({"status":"idle","items":[],"workspace":{"path":"/p"}});
        let (mut kept, mut reused, mut drawn) = (Kept::default(), 0, 0);
        let mut check = |record: &Value, from: usize| {
            let folded = refold(std::mem::take(&mut kept), record, from);
            assert_eq!(shown(&folded), shown(&fold(record)), "from item {from} of {}", record["items"].as_array().unwrap().len());
            assert_eq!(folded.turns.len(), folded.source.len());
            (reused, drawn) = (reused + folded.fresh_from, drawn + folded.turns.len());
            kept = folded.into();
        };
        for (chat, items) in played {
            for item in items {
                let mut item = item.clone();
                item["id"] = format!("{chat}-{}", item["id"].as_str().unwrap()).into();
                let at = record["items"].as_array().unwrap().len();
                record["status"] = "running".into();
                record["items"].as_array_mut().unwrap().push(item.clone());
                check(&record, at);
                if item["kind"] == "assistant" {
                    record["items"][at]["text"] = format!("{} more", item["text"].as_str().unwrap()).into();
                    check(&record, at);
                }
                if at > 6 && item["kind"] == "tool" {
                    // An older item changes: a call in the turn before, or well above it.
                    let old = at - 5;
                    record["items"][old]["endedAt"] = json!(9_000_000_000_000_u64 + at as u64);
                    check(&record, old);
                }
            }
            record["status"] = "idle".into();
            check(&record, usize::MAX);
        }
        assert!(reused * 10 > drawn * 8, "{reused} of {drawn} turns were kept");
    }

    /// The pages a turn rendered stand on it whether or not every item is one the typed protocol knows.
    #[test]
    fn a_turn_keeps_its_pages_beside_an_item_the_protocol_does_not_know() {
        let page = serde_json::json!({"id":"0123456789abcdef0123456789abcdef","title":"Chart","height":300});
        let tool = serde_json::json!({"id":"c1","kind":"tool","name":"render_html","category":"other","status":"done","args":"{}","output":"","paths":[],"truncated":false,"summary":"","at":2,"htmlRender":page});
        for extra in [None, Some(serde_json::json!({"id":"x","kind":"thinking"}))] {
            let mut items = vec![serde_json::json!({"id":"u1","kind":"user","text":"go","at":1}), tool.clone()];
            items.extend(extra);
            let folded = fold(&serde_json::json!({"chatId":"c","status":"idle","items":items}));
            assert_eq!(folded.turns[0].pages.iter().map(|page| page.title.as_str()).collect::<Vec<_>>(), ["Chart"]);
        }
    }
    use crate::model::background_jobs;
    use serde_json::json;


    macro_rules! fixtures {
        ($($name:ident => $file:literal),* $(,)?) => {$(
            fn $name() -> Folded { fold(&serde_json::from_str(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/", $file, ".json"))).unwrap()) }
        )*};
    }
    fixtures! {
        afterreply => "afterreply", ask => "ask", codemode => "codemode", edit => "edit",
        imagecall => "imagecall", interleaved => "interleaved", longlog => "longlog",
        manycalls => "manycalls", plain => "plain", planned => "planned", quiz => "quiz",
        showcase => "showcase", subagents => "subagents", testrun => "testrun", todo => "todo",
        tool => "tool", toolfail => "toolfail", unfinished => "unfinished",
    }

    #[test]
    fn the_plan_is_the_last_successful_plan_call_even_when_calls_repeat() {
        let repeated = fold(&json!({"status":"idle","items":[
            {"kind":"user","id":"u","text":"go","at":1},
            {"kind":"tool","id":"p1","name":"plan","category":"plan","status":"done","args":"{}","output":"","paths":[],"truncated":false,"summary":"","plan":"## First\n\n1. a"},
            {"kind":"tool","id":"p2","name":"plan","category":"plan","status":"done","args":"{}","output":"","paths":[],"truncated":false,"summary":"","plan":"## Second\n\n1. b"},
            {"kind":"tool","id":"p3","name":"plan","category":"plan","status":"error","args":"{}","output":"","paths":[],"truncated":false,"summary":"","plan":"## Failed\n\n1. c"}
        ]}));
        let plan = repeated.turns[0].plan.as_ref().expect("the newest successful plan");
        assert_eq!(plan.title, "Second");
        assert_eq!(plan.items, ["b"]);
        let recorded = planned();
        let recorded_plan = recorded.turns[0].plan.as_ref().expect("the recorded plan fixture keeps its plan");
        assert_eq!(recorded_plan.title, "Plan");
        assert_eq!(recorded_plan.items.len(), 10);
    }

    #[test]
    fn notices_split_between_the_process_the_answer_foot_and_the_afterword() {
        let folded = fold(&json!({
            "status": "idle", "title": "notices",
            "items": [
                {"kind":"user","id":"u1","text":"go","at":1000},
                {"kind":"notice","id":"n-info","level":"info","text":"Memory recalled","title":"Memory","detail":"the key was deploy-42","chatId":"chat-next"},
                {"kind":"notice","id":"n-err","level":"error","text":"the stream dropped"},
                {"kind":"tool","id":"t1","name":"read","category":"read","status":"done","args":"{}","paths":[],"output":"x","at":1100,"endedAt":1200},
                {"kind":"assistant","id":"a1","text":"done","thinking":"","streaming":false,"at":1300,"endedAt":1400},
                {"kind":"notice","id":"n-amb","level":"warning","text":"trust skipped","ambient":true,"at":2000}
            ]}));
        let turn = &folded.turns[0];
        let steps = &turn.process.as_ref().expect("process").steps;
        assert_eq!(steps.len(), 2, "only the info notice and the call stand in the process: {steps:?}");
        match &steps[0] {
            Step::Notice(notice) => {
                assert_eq!((notice.id.as_str(), notice.title.as_deref(), notice.detail.as_deref(), notice.chat_id.as_deref(), notice.detail_markdown),
                    ("n-info", Some("Memory"), Some("the key was deploy-42"), Some("chat-next"), false));
            }
            other => panic!("the extension notice is a step: {other:?}"),
        }
        assert_eq!(turn.errors.len(), 1);
        assert_eq!((turn.errors[0].id.as_str(), turn.errors[0].level.as_str()), ("n-err", "error"));
        assert_eq!(turn.after.len(), 1);
        assert_eq!(turn.after[0].id, "n-amb");
        assert!(!folded.compacting);
    }

    #[test]
    fn a_compaction_notice_is_a_notice_step_the_divider_words_and_the_live_flag_is_the_status() {
        let folded = fold(&json!({
            "status": "compacting", "title": "compact",
            "items": [
                {"kind":"notice","id":"n-pre","level":"info","text":"Earlier conversation was compacted","at":100},
                {"kind":"user","id":"u1","text":"go","at":1000},
                {"kind":"notice","id":"n-auto","level":"info","text":"Compacted conversation automatically","at":1100,"action":{"kind":"raise-budget","botId":"bot-7"}},
                {"kind":"notice","id":"n-warn","level":"warning","text":"Compacted conversation","at":1200},
                {"kind":"assistant","id":"a1","text":"done","thinking":"","streaming":false,"at":1300,"endedAt":1400}
            ]}));
        assert!(folded.compacting, "the status alone says the live line");
        // The preamble notice stands in its own turn's process, as the web draws it plain.
        let preamble = &folded.turns[0];
        let steps = &preamble.process.as_ref().expect("preamble process").steps;
        assert_eq!(steps.len(), 1, "{steps:?}");
        let Step::Notice(kept) = &steps[0] else { panic!("a notice step: {:?}", steps[0]) };
        assert!(is_compaction_notice(kept));
        assert_eq!(compaction_title(kept), "Earlier conversation compacted");
        let turn = &folded.turns[1];
        let process = turn.process.as_ref().expect("process");
        assert!(process.compacted(), "the automatic compaction marks the fold");
        let notices: Vec<&Notice> = process.steps.iter().filter_map(|step| match step { Step::Notice(notice) => Some(notice), _ => None }).collect();
        assert_eq!(notices.len(), 2);
        assert_eq!(notices[0].budget_bot.as_deref(), Some("bot-7"));
        assert_eq!(compaction_title(notices[0]), "Compacted conversation automatically");
        assert!(!is_compaction_notice(notices[1]), "a warning is never the divider, whatever it says");
    }

    #[test]
    fn a_live_folds_label_is_the_working_phase_not_a_plain_working() {
        let reading = fold(&json!({
            "status": "running", "title": "live",
            "items": [
                {"kind":"user","id":"u1","text":"go","at":1000},
                {"kind":"tool","id":"t1","name":"read","category":"read","status":"running","args":"{}","paths":["src/cache.ts"],"summary":"src/cache.ts","toolKind":"read","truncated":false,"output":"","at":1100}
            ]}));
        assert_eq!(reading.turns[0].process.as_ref().expect("live process").label, "Reading src/cache.ts");
        let thinking = fold(&json!({
            "status": "running", "title": "live",
            "items": [
                {"kind":"user","id":"u1","text":"go","at":1000},
                {"kind":"assistant","id":"a1","text":"","thinking":"considering the cache","streaming":true,"at":1100}
            ]}));
        assert_eq!(thinking.turns[0].process.as_ref().expect("live process").label, "Thinking");
        let waiting = fold(&json!({
            "status": "running", "title": "live",
            "items": [
                {"kind":"user","id":"u1","text":"go","at":1000},
                {"kind":"request","id":"r1","at":1100,"request":{"id":"r1","kind":"confirm","title":"Allow reading the cache","message":"The agent wants to read."}}
            ]}));
        assert_eq!(waiting.turns[0].process.as_ref().expect("live process").label, "Waiting for you");
    }

    #[test]
    fn every_recorded_snapshot_folds_and_keeps_its_title() {
        let cases = [afterreply(), ask(), codemode(), edit(), imagecall(), interleaved(), longlog(), manycalls(), plain(), planned(), quiz(), showcase(), subagents(), testrun(), todo(), tool(), toolfail(), unfinished()];
        for (name, folded) in cases.iter().enumerate() {
            assert_eq!(folded.turns.len(), 1, "fixture {name}");
            assert_eq!(folded.turns[0].prompt, folded.title, "fixture {name}");
        }
    }

    #[test]
    fn showcase_has_eight_calls_an_answer_and_change_summaries() {
        let folded = showcase();
        let turn = &folded.turns[0];
        let process = turn.process.as_ref().unwrap();
        assert_eq!(process.tools().count(), 8);
        assert!(turn.answer.starts_with("Echo: showcase"));
        let calls = process.tools().collect::<Vec<_>>();
        assert_eq!((&calls[0].verb, &calls[0].target, &calls[0].fact), (&"Edited".to_string(), &"src/server.ts".to_string(), &"+3 −2".to_string()));
        assert_eq!(calls[0].diff.len(), 10);
        assert_eq!(calls[0].diff[2], DiffRow { kind: DiffKind::Remove, old: 11, new: 0, text: "const port = 3000;".to_string() });
        assert_eq!(calls[2].kind, Kind::Test);
        assert_eq!(calls[2].fact, "5 passed");
        assert_eq!(calls[3].kind, Kind::Search);
        assert_eq!(calls[3].target, "listen\\(");
        assert_eq!(calls[3].tail, "in src");
        assert_eq!(calls[3].fact, "2 results in 2 files");
        assert_eq!(calls[4].fact, "5 lines");
        assert_eq!(calls[5].target, "example.com/docs/listen");
        assert_eq!(calls[6].kind, Kind::Plan);
        assert_eq!(calls[7].kind, Kind::Mcp);
        assert_eq!(calls[7].monogram, Some('T'));
        assert_eq!(turn.files.iter().map(|file| (file.added, file.removed)).collect::<Vec<_>>(), vec![(3, 2), (4, 0)]);
        assert!(!folded.working);
        assert!(process.label.starts_with("Worked for "));
    }

    #[test]
    fn tool_wording_and_error_text_follow_the_call_status() {
        let failed = toolfail();
        let calls = failed.turns[0].process.as_ref().unwrap().tools().collect::<Vec<_>>();
        assert_eq!(calls.iter().filter(|call| call.status == Status::Failed).count(), 1);
        assert_eq!(calls[1].verb, "Couldn't run");
        assert_eq!(calls[1].fact, "exit 1");
        assert!(calls[1].error.contains("port 4791 is already in use"));
        assert_eq!(calls[1].kind, Kind::Command);
        assert_eq!(testrun().turns[0].process.as_ref().unwrap().tools().next().unwrap().kind, Kind::Test);
    }

    #[test]
    fn pending_confirm_and_multi_choice_questions_stay_distinct() {
        let ask = ask();
        assert_eq!(ask.requests.len(), 1);
        assert_eq!(ask.requests[0].kind, RequestKind::Approval);
        assert_eq!(ask.requests[0].subject, "The fake agent wants to read README.md");
        let quiz = quiz();
        assert_eq!(quiz.requests[0].kind, RequestKind::Question { choices: vec!["Both shared (Recommended)".to_string(), "Only text size shared, theme stays per-device".to_string(), "Other (type your own)".to_string()] });
        assert!(ask.working);
        assert!(ask.turns[0].running);
        assert_eq!(ask.turns[0].process.as_ref().unwrap().label, "Waiting for you");
        let select = fold(&json!({"items":[],"pending":[{"id":"yes-no","kind":"select","title":"Save?","options":["Approve","Deny"]}],"status":"idle","title":""}));
        assert_eq!(select.requests[0].kind, RequestKind::Approval);
    }

    #[test]
    fn text_secret_editor_and_form_requests_fold_into_their_own_kinds() {
        let secret = fold(&json!({"items":[],"pending":[{"id":"s","kind":"input","title":"Sudo password","message":"The fake agent wants to run sudo","secret":true,"prefill":"must-not-appear"}],"status":"running","title":""}));
        assert_eq!(secret.requests[0].kind, RequestKind::Text { secret: true });
        // A secret's prefill never starts in the field: the mask would confirm a value the harness asked for.
        assert_eq!(secret.requests[0].prefill, "");
        assert!(secret.requests[0].subject.contains("sudo"));
        let plain = fold(&json!({"items":[],"pending":[{"id":"t","kind":"input","title":"Branch?","prefill":"release/rune","placeholder":"branch name","createdAt":1}],"status":"running","title":""}));
        assert_eq!(plain.requests[0].kind, RequestKind::Text { secret: false });
        assert_eq!(plain.requests[0].prefill, "release/rune");
        assert_eq!(plain.requests[0].placeholder, "branch name");
        let editor = fold(&json!({"items":[],"pending":[{"id":"e","kind":"editor","title":"Write the announcement"}],"status":"running","title":""}));
        assert_eq!(editor.requests[0].kind, RequestKind::Editor);
        let form = fold(&json!({"items":[],"pending":[{"id":"f","kind":"form","title":"Answer the form"}],"status":"running","title":""}));
        assert_eq!(form.requests[0].kind, RequestKind::Form);
    }

    #[test]
    fn delegation_becomes_one_agents_step() {
        let folded = subagents();
        let steps = &folded.turns[0].process.as_ref().unwrap().steps;
        let runs = steps.iter().find_map(|step| match step { Step::Agents { runs, .. } => Some(runs), _ => None }).unwrap();
        assert_eq!(runs.len(), 2);
        assert_eq!(runs[0].name, "scout");
        assert_eq!(runs[0].meta, "1 tool · 2.3k tok · 1.2s · $0.0012");
        assert!(runs.iter().all(|run| run.done));
    }

    #[test]
    fn a_proposed_plan_and_a_result_todo_list_become_model_cards() {
        let planned = planned();
        let plan = planned.turns[0].plan.as_ref().unwrap();
        assert_eq!(plan.items.len(), 10);
        assert_eq!(plan.items[0], "Read `src/app.ts`");
        let todos = fold(&json!({
            "items": [{"id":"u1","kind":"user","text":"todo"},{"kind":"tool","id":"t","name":"todo_write","category":"other","status":"done","args":"{}","facts":{"todos":[{"text":"Normalize each harness's diff","status":"completed"},{"text":"Ship the diff view","status":"in_progress"},{"text":"Tidy the tool cards","status":"pending"}]}}],
            "status":"idle"
        }));
        assert_eq!(todos.todos.len(), 3);
        assert!(todos.todos[0].done);
        assert!(!todos.todos[1].done);
        // The recorded todo fixture ends in an assistant answer and carries no list of its own.
        assert!(todo().todos.is_empty());
    }

    #[test]
    fn queue_keeps_steering_first_but_stops_waiting_after_the_run() {
        let queue = json!({"steering":["correct this"],"followUp":["next","last"]});
        let busy = fold(&json!({"items":[],"pending":[],"status":"running","queue":queue}));
        assert_eq!(busy.queue.steering, ["correct this"]);
        assert_eq!(busy.queue.follow_up, ["next","last"]);
        for status in ["idle","error","disposed"] {
            let settled = fold(&json!({"items":[],"pending":[],"status":status,"queue":queue}));
            assert!(settled.queue.steering.is_empty() && settled.queue.follow_up.is_empty(), "{status}");
        }
    }

    #[test]
    fn running_and_unfinished_records_are_not_reported_as_complete() {
        let live = fold(&json!({"items":[{"id":"u","kind":"user","text":"unfinished","at":0},{"kind":"tool","id":"t","name":"ask_user","args":"{}","category":"other","status":"running"}],"status":"running","title":"unfinished"}));
        let process = live.turns[0].process.as_ref().unwrap();
        assert_eq!(process.tools().next().unwrap().status, Status::Running);
        assert!(live.working && live.turns[0].running && process.live);
        assert_eq!(process.label, "Working");
        // The fixture under this name has an assistant thought, but no call still running.
        let idle = unfinished();
        assert!(idle.turns[0].process.as_ref().is_some_and(|process| !process.live && process.tools().all(|call| call.status != Status::Running)));

    }
    #[test]
    fn the_answer_is_the_assistant_item_with_the_answers_text_when_ids_repeat() {
        // One turn's assistant items can all carry the same id (Pi blocks do); the thinking-only
        // first must not be taken for the answer the web chose last.
        let folded = fold(&json!({"items":[
            {"id":"u","kind":"user","text":"turn off emojify?"},
            {"id":"ha","kind":"assistant","text":"","thinking":"let me look"},
            {"id":"t","kind":"tool","name":"read","category":"read","status":"done","args":"{}"},
            {"id":"ha","kind":"assistant","text":"Delete the :hook line.","thinking":"now answer"},
        ],"status":"idle","title":""}));
        let turn = &folded.turns[0];
        assert!(turn.answer.contains("Delete the :hook line."), "answer was {:?}", turn.answer);
        let demoted = turn.process.as_ref().is_some_and(|process| process.steps.iter().any(|step| matches!(step, Step::Thought { text, .. } if text.contains("Delete the :hook line."))));
        assert!(!demoted, "the answer must not be demoted into the process card");
    }
    #[test]
    fn a_usage_limit_notice_keeps_its_offer_through_both_item_models() {
        let offer = json!({"target":"Claude · acme/sonnet","resetsAt":123456});
        let folded = fold(&json!({"items":[{"kind":"user","id":"u1","text":"go"},{"kind":"notice","id":"fallback:1","level":"info","text":"Usage limit reached","ambient":true,"fallback":offer}],"status":"idle"}));
        let notice = &folded.turns[0].after[0];
        assert_eq!(notice.fallback.as_ref().map(|offer| offer.target.as_str()), Some("Claude · acme/sonnet"));
        assert_eq!(notice.fallback.as_ref().and_then(|offer| offer.resets_at), Some(123456));
        let crate::turns::ChatItem::Notice(item) = &folded.items[1] else { panic!("the typed notice survives") };
        assert_eq!(item.fallback, notice.fallback);
        assert_eq!(serde_json::to_value(item).unwrap()["fallback"]["resetsAt"], 123456);
    }


    #[test]
    fn same_id_thoughts_get_distinct_ids_so_one_toggle_opens_one_thought() {
        let folded = fold(&json!({"items":[
            {"id":"u","kind":"user","text":"turn off emojify?"},
            {"id":"ha","kind":"assistant","text":"","thinking":"let me look"},
            {"id":"t","kind":"tool","name":"read","category":"read","status":"done","args":"{}"},
            {"id":"ha","kind":"assistant","text":"Delete the :hook line.","thinking":"now answer"},
        ],"status":"idle","title":""}));
        let process = folded.turns[0].process.as_ref().expect("process");
        let thoughts: Vec<&str> = process.steps.iter().filter_map(|step| match step {
            Step::Thought { id, .. } => Some(id.as_str()),
            _ => None,
        }).collect();
        assert_eq!(thoughts, ["ha-thought", "ha-thought#2"], "each thought keys its own open state: {thoughts:?}");
    }

    #[test]
    fn tool_jobs_keep_their_wire_fields_and_the_newest_report_wins_across_turns() {
        let many = (0..MAX_JOBS + 5).map(|n| json!({"id":format!("extra-{n}"),"kind":"task","status":"running","label":"check"})).collect::<Vec<_>>();
        let snapshot = json!({
            "items": [
                {"id":"u1","kind":"user","text":"Run the checks"},
                {"kind":"tool","id":"spawn","name":"bash","category":"command","subagents":{"runs":[]},"status":"done","args":"{}","jobs":[
                    {"id":"bg_3","kind":"shell","status":"running","label":"cargo test --workspace","title":"Run the Rust checks","startedAt":1700000000000u64,"output":"Compiling awui-view","widget":{"blocks":[]}},
                    {"id":"task_1","kind":"task","status":"running","label":"Inspect the server","title":"Research the event stream","startedAt":1699999999000u64}
                ]},
                {"id":"u2","kind":"user","text":"Check the jobs"},
                {"kind":"tool","id":"wait","name":"wait","category":"other","status":"done","args":"{}","facts":{"jobs":[
                    {"id":"bg_3","kind":"shell","status":"done","label":"cargo test --workspace","title":"Run the Rust checks","startedAt":1700000000000u64,"endedAt":1700000002500u64,"durationMs":2500,"exitCode":0,"output":"test result: ok"}
                ]},"jobs":[
                    {"id":"bg_3","kind":"shell","status":"done","label":"cargo test --workspace","title":"Run the Rust checks","startedAt":1700000000000u64,"endedAt":1700000002500u64,"durationMs":2500,"exitCode":0,"output":"test result: ok"},
                    {"id":"bg_task","kind":"task","status":"failed","label":"Run integration tests","title":"Stopped background task","durationMs":5000,"exitCode":1},
                    {"id":"bg_stop","kind":"shell","status":"stopped","label":"cargo watch","endedAt":1700000003000u64,"output":"task stopped"},
                    {"id":17,"kind":"shell","status":"running","label":"malformed"},
                    {"id":"unknown","kind":"process","status":"running","label":"malformed"},
                    {"id":"unknown-state","kind":"task","status":"queued","label":"malformed"},
                    {"kind":"shell","status":"running","label":"missing id"},
                    {"id":"empty-label","kind":"shell","status":"running","label":""},
                    null,
                    {"id":"extra-source","kind":"task","status":"running","label":"Only the top-level jobs field is read"}
                ]},
                {"kind":"tool","id":"many","name":"bg_task","category":"other","status":"done","args":"{}","jobs":many}
            ],
            "status":"idle"
        });
        let folded = fold(&snapshot);
        let steps = folded.turns.iter().filter_map(|turn| turn.process.as_ref()).flat_map(|process| process.steps.iter()).collect::<Vec<_>>();
        let Step::Agents { jobs: agent_jobs, .. } = steps[0] else { panic!("the delegating call keeps its jobs") };
        assert_eq!(agent_jobs.iter().map(|job| job.id.as_str()).collect::<Vec<_>>(), ["bg_3", "task_1"]);
        let Step::Tool(wait) = steps[1] else { panic!("the polling call is a tool") };
        assert_eq!(wait.jobs.iter().map(|job| job.id.as_str()).collect::<Vec<_>>(), ["bg_3", "bg_task", "bg_stop", "extra-source"], "only the normalized item jobs are read, not ToolResultFacts.jobs");
        let Step::Tool(many) = steps[2] else { panic!("the bounded call is a tool") };
        assert_eq!(many.jobs.len(), MAX_JOBS, "each call has a bounded report list");

        let mut expected = (0..MAX_JOBS).rev().map(|n| format!("extra-{n}")).collect::<Vec<_>>();
        expected.extend(["extra-source".to_string(), "task_1".to_string(), "bg_stop".to_string(), "bg_task".to_string(), "bg_3".to_string()]);
        let jobs = background_jobs(&folded.turns);
        assert_eq!(jobs.iter().map(|job| job.id.as_str()).collect::<Vec<_>>(), expected);
        assert_eq!(jobs.iter().map(|job| job.status).collect::<Vec<_>>(), [JobStatus::Running; 22].into_iter().chain([JobStatus::Stopped, JobStatus::Failed, JobStatus::Done]).collect::<Vec<_>>());
        let shell = jobs.last().unwrap();
        assert_eq!(shell.kind, JobKind::Shell);
        assert_eq!(shell.label, "cargo test --workspace");
        assert_eq!(shell.title.as_deref(), Some("Run the Rust checks"));
        assert_eq!((shell.started_at, shell.ended_at, shell.duration_ms, shell.exit_code), (Some(1700000000000), Some(1700000002500), Some(2500), Some(0)));
        assert_eq!(shell.output.as_deref(), Some("test result: ok"));
        assert_eq!(jobs.iter().find(|job| job.id == "task_1").unwrap().kind, JobKind::Task);
    }

    #[test]
    fn arguments_and_diffs_are_bounded_and_interleaved_text_is_not_lost() {
        let long = "x".repeat(MAX_ARGS + 100);
        let too_long = json!({"command":long}).to_string();
        let bounded = fold(&json!({"items":[{"id":"u","kind":"user","text":"bounded"},{"kind":"tool","id":"t","name":"bash","category":"command","status":"done","args":too_long,"summary":"fallback command","output":"done"}],"status":"idle"}));
        assert_eq!(bounded.turns[0].process.as_ref().unwrap().tools().next().unwrap().target, "fallback command");
        let rows: Vec<Value> = (0..MAX_DIFF_ROWS + 10).map(|_| json!({"kind":"add","text":"new"})).collect();
        let diff = fold(&json!({"items":[{"id":"u","kind":"user","text":"diff"},{"kind":"tool","id":"t","name":"edit","category":"edit","status":"done","args":"{}","paths":["a.ts"],"diff":{"added":810,"removed":0,"lines":rows}}],"status":"idle"}));
        assert_eq!(diff.turns[0].process.as_ref().unwrap().tools().next().unwrap().diff.len(), MAX_DIFF_ROWS + 1);
        let chatting = interleaved();
        let steps = &chatting.turns[0].process.as_ref().unwrap().steps;
        assert!(steps.iter().any(|step| matches!(step, Step::Reply { text, .. } if text == "this is reply block 1")), "interim prose is a reply step, not a thought: {steps:?}");
    }


    #[test]
    fn every_recorded_chat_is_read_whole_by_the_web_turn_rules() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats");
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            let snapshot: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
            let items = snapshot["items"].as_array().unwrap();
            let refused: Vec<String> = items.iter().filter(|item| serde_json::from_value::<ChatItem>((*item).clone()).is_err())
                .map(|item| format!("{} {}", text_at(item, "kind"), serde_json::from_value::<ChatItem>(item.clone()).unwrap_err())).collect();
            assert!(refused.is_empty(), "{}: {refused:?}", path.display());
            let folded = fold(&snapshot);
            assert_eq!(folded.source.len(), folded.turns.len(), "{}", path.display());
            for (web, drawn) in folded.source.iter().zip(&folded.turns) {
                let answer = web.answer.as_ref().map(|answer| answer.text.trim_end().to_string()).unwrap_or_default();
                assert_eq!(drawn.answer.trim_end(), answer, "{}", path.display());
                assert_eq!(drawn.running, web.live, "{}", path.display());
                assert_eq!(drawn.id, web.id, "{}", path.display());
            }
        }
    }

    #[test]
    fn prompts_start_new_turns_and_tool_output_is_bounded_at_utf8_boundaries() {
        let long = "a".repeat(MAX_OUTPUT + 100);
        let long_args = json!({"command":long}).to_string();
        let snapshot = json!({"items":[
            {"id":"u1","kind":"user","text":"one"},{"id":"a1","kind":"assistant","text":"first"},
            {"id":"u2","kind":"user","text":"two"},{"id":"t1","kind":"tool","name":"bash","category":"command","status":"done","args":long_args,"output":long,"summary":"the command"}
        ],"status":"idle","title":"two"});
        let folded = fold(&snapshot);
        assert_eq!(folded.turns.len(), 2);
        assert_eq!(folded.turns[0].answer, "first\n");
        let call = folded.turns[1].process.as_ref().unwrap().tools().next().unwrap();
        assert!(call.output.len() <= MAX_OUTPUT + 8);
        assert!(call.output.contains("\n…\n"));
        assert!(!call.target.starts_with(&"a".repeat(80)), "oversized args fall back to the bounded summary rather than panicking at a JSON boundary");
        assert_eq!(afterreply().turns[0].answer, "The answer comes first.\n\nThen the agent keeps working.\n");
        assert_eq!(interleaved().turns[0].answer, "Echo: interleaved\n\n- line 1 with **markdown**\n");
    }

    #[test]
    fn a_reply_between_calls_splits_the_work_and_work_after_the_answer_folds_below_it() {
        let folded = fold(&json!({"items":[
            {"id":"u","kind":"user","text":"do it in two parts"},
            {"id":"t1","kind":"tool","name":"read","category":"read","status":"done","args":"{}","paths":["a.ts"]},
            {"id":"a1","kind":"assistant","text":"First part done, now the second.","thinking":"plan the second part","streaming":false},
            {"id":"t2","kind":"tool","name":"bash","category":"command","status":"done","args":"{}","summary":"make it so"},
            {"id":"a2","kind":"assistant","text":"All done.\n\nBoth parts are complete now.","thinking":"","streaming":false},
            {"id":"t3","kind":"tool","name":"read","category":"read","status":"done","args":"{}","paths":["b.ts"]}
        ],"status":"idle","title":""}));
        let turn = &folded.turns[0];
        assert_eq!(turn.answer, "All done.\n\nBoth parts are complete now.\n");
        let steps = &turn.process.as_ref().expect("process").steps;
        let shapes: Vec<&str> = steps.iter().map(|step| match step {
            Step::Tool(_) => "tool",
            Step::Thought { .. } => "thought",
            Step::Reply { .. } => "reply",
            Step::Text { .. } => "text",
            Step::Agents { .. } => "agents",
            Step::Waiting { .. } => "waiting",
            Step::Settled { .. } => "settled",
            Step::Notice(_) => "notice",
        }).collect();
        assert_eq!(shapes, ["tool", "thought", "reply", "tool"], "the reply's own thought closes its stretch: {steps:?}");
        let after = &turn.work_after.as_ref().expect("work after").steps;
        assert_eq!(after.len(), 1, "the read after the answer folds below it: {after:?}");
        assert!(matches!(&after[0], Step::Tool(_)));
    }

    #[test]
    fn a_turn_whose_model_differs_from_the_last_named_one_carries_the_switch() {
        let folded = fold(&json!({"items":[
            {"id":"u1","kind":"user","text":"first"},
            {"id":"a1","kind":"assistant","text":"one","thinking":"","streaming":false,"model":"sonnet"},
            {"id":"u2","kind":"user","text":"second"},
            {"id":"a2","kind":"assistant","text":"two","thinking":"","streaming":false,"model":"opus"},
            {"id":"u3","kind":"user","text":"third"},
            {"id":"a3","kind":"assistant","text":"three","thinking":"","streaming":false},
            {"id":"u4","kind":"user","text":"fourth"},
            {"id":"a4","kind":"assistant","text":"four","thinking":"","streaming":false,"model":"opus"}
        ],"status":"idle","title":""}));
        let switches: Vec<Option<&str>> = folded.turns.iter().map(|turn| turn.model_switch.as_deref()).collect();
        assert_eq!(switches, [None, Some("opus"), None, None], "the first naming, the unnamed turn and the same model again carry no separator");
    }

    #[test]
    fn thought_duration_hides_under_the_floor_and_words_past_it() {
        assert_eq!(thought_took(Some(1000), Some(2200)), None, "1.2s is noise, as the web floors it");
        assert_eq!(thought_took(Some(1000), Some(2500)).as_deref(), Some("2s"));
        assert_eq!(thought_took(Some(1000), Some(66_000)).as_deref(), Some("1m 5s"));
        assert_eq!(thought_took(None, Some(2500)), None);
        assert_eq!(thought_took(Some(1000), None), None);
    }

    #[test]
    fn a_settled_thought_carries_its_duration_and_a_streaming_one_its_streaming_flag() {
        let folded = fold(&json!({"items":[
            {"id":"u","kind":"user","text":"check it"},
            {"id":"a1","kind":"assistant","text":"","thinking":"settled thought","streaming":false,"at":1000u64,"endedAt":3500u64},
            {"id":"a2","kind":"assistant","text":"","thinking":"live thought","streaming":true,"at":1000u64,"endedAt":9000u64},
            {"id":"t","kind":"tool","name":"read","category":"read","status":"done","args":"{}"},
            {"id":"a3","kind":"assistant","text":"done","thinking":"","streaming":false}
        ],"status":"idle","title":""}));
        let steps = &folded.turns[0].process.as_ref().expect("process").steps;
        let settled = steps.iter().find_map(|step| match step { Step::Thought { text, took, streaming, .. } if text == "settled thought" => Some((took.clone(), *streaming)), _ => None }).expect("settled thought");
        assert_eq!(settled, (Some("3s".to_string()), false));
        let live = steps.iter().find_map(|step| match step { Step::Thought { text, streaming, .. } if text == "live thought" => Some(*streaming), _ => None }).expect("live thought");
        assert!(live, "a streaming thought with no text of its own reads itself out");
    }

    #[test]
    fn thought_summary_keeps_inline_code_as_chips_and_strips_style_markers() {
        use crate::model::SummaryPart;
        // The web's own example: markers out, code kept, later lines never reached.
        assert_eq!(
            thought_summary("\n\nRender **markdown** and `summaryLine` now.\nSecond line stays."),
            vec![SummaryPart::Text("Render markdown and ".to_string()), SummaryPart::Code("summaryLine".to_string()), SummaryPart::Text(" now.".to_string())]
        );
        assert_eq!(thought_summary("__bold__ and `x`"), vec![SummaryPart::Text("bold and ".to_string()), SummaryPart::Code("x".to_string())]);
        assert_eq!(thought_summary("no code here"), vec![SummaryPart::Text("no code here".to_string())]);
        // No span matches (one stray backtick): the line stands as it is, as the web's one-part split.
        assert_eq!(thought_summary("a ` lone tick"), vec![SummaryPart::Text("a ` lone tick".to_string())]);
        assert_eq!(thought_summary("   \n  "), vec![SummaryPart::Text(String::new())]);
    }
}

#[cfg(test)]
mod long_chat_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_long_chat_still_shows_its_newest_turn() {
        let mut items = Vec::new();
        for turn in 0..700 {
            items.push(json!({"id":format!("u{turn}"),"kind":"user","text":format!("prompt {turn}"),"at":turn}));
            items.push(json!({"id":format!("a{turn}"),"kind":"assistant","text":format!("answer {turn}"),"thinking":"","streaming":false,"at":turn}));
        }
        let folded = fold(&json!({"chatId":"c","status":"idle","items":items}));
        assert_eq!((folded.turns.len(), folded.source.len(), folded.items.len()), (700, 700, 1400));
        assert_eq!(folded.turns.last().unwrap().prompt, "prompt 699");
    }

    #[test]
    fn a_kept_row_follows_its_call_and_old_rows_are_let_go() {
        let chat = |id: &str, status: &str, output: &str, calls: usize| json!({"chatId":"c","status":"running","items":(0..calls).map(|n| json!({"id":format!("{id}{n}"),"kind":"tool","name":"bash","category":"command","status":status,"args":"{\"command\":\"cargo test\"}","output":output,"paths":[],"truncated":false,"summary":"cargo test","at":1})).collect::<Vec<_>>()});
        let row = |snapshot: &Value| match &fold(snapshot).turns[0].process.as_ref().unwrap().steps[0] { Step::Tool(call) => format!("{call:?}"), other => panic!("{other:?}") };
        let done = chat("t", "done", "test result: ok. 4 passed; 0 failed; 0 ignored;", 1);
        let first = row(&done);
        assert!(first.contains("4 passed"), "{first}");
        assert_eq!(row(&done), first, "the kept row is the row, output and all");
        assert!(row(&chat("t", "running", "", 1)).contains("Running"));
        assert!(row(&chat("t", "error", "test result: FAILED. 1 passed; 3 failed; 0 ignored;", 1)).contains("3 failed"));
        fold(&chat("other", "done", "x", SPARE_ROWS + 1_000));
        fold(&done);
        assert!(rows().len() < SPARE_ROWS, "another chat's rows do not pile up");
    }
    fn long_record(calls: usize) -> Value {
        let at = 1_700_000_000_000u64;
        let mut items = vec![json!({"kind":"user","id":"u0","text":"Fix it everywhere","at":at})];
        for i in 0..calls {
            let at = at + 1000 * (i as u64 + 1);
            items.push(json!({"kind":"assistant","id":format!("a{i}"),"text":if i % 2 == 0 { format!("Step {i} is done. The cache keeps **one** entry per `key{i}`, so the next reader waits for it.\n\n- first point\n- second point, with `code`") } else { String::new() },"thinking":format!("Checking step {i} before the next call."),"streaming":false,"at":at,"endedAt":at + 200}));
            let output = (0..60).map(|line| format!("src/part_{i}.rs:{line}: let found = cache.get(key);")).collect::<Vec<_>>().join("\n");
            items.push(json!({"kind":"tool","id":format!("t{i}"),"name":"Bash","category":"command","status":"done","args":json!({"command":format!("rg -n cache src/part_{i}.rs && cargo test part_{i}")}).to_string(),"summary":format!("rg -n cache src/part_{i}.rs"),"paths":[],"truncated":false,"output":output,"at":at + 300,"endedAt":at + 900}));
        }
        items.push(json!({"kind":"assistant","id":"now","text":"","thinking":"Reading on","streaming":true,"at":at + 9_000_000}));
        json!({"chatId":"bench","status":"running","title":"Fix it everywhere","workspace":{"path":"/p"},"items":items,"pending":[]})
    }

    fn visible_folded(folded: &Folded) -> String {
        format!("{:#?}", (&folded.turns, &folded.source, &folded.items, &folded.todos, &folded.jobs, &folded.requests, folded.working, &folded.title, &folded.queue, folded.compacting, folded.source_status))
    }

    /// Compare an incremental fold with a whole one over every visible field, then keep the incremental one.
    fn check(snapshot: &Value, kept: Kept, from: usize) -> Kept {
        let incremental = refold(kept, snapshot, from);
        assert_eq!(visible_folded(&incremental), visible_folded(&fold(snapshot)), "from item {from}");
        incremental.into()
    }

    #[test]
    fn streamed_assistant_and_answer_words_in_a_long_run_match_a_whole_fold() {
        let mut snapshot = long_record(32);
        let last = snapshot["items"].as_array().unwrap().len() - 1;
        let mut kept = check(&snapshot, Kept::default(), 0);
        for i in 0..16 {
            let item = &mut snapshot["items"][last];
            let thinking = item["thinking"].as_str().unwrap();
            item["thinking"] = format!("{thinking} thought{i} ").into();
            kept = check(&snapshot, kept, last);
        }
        // First visible word changes the answer selection; the words after it are the answer stream.
        for i in 0..12 {
            let item = &mut snapshot["items"][last];
            let text = item["text"].as_str().unwrap().to_string();
            item["text"] = if i == 0 { "Now I will check it.".to_string() } else { format!("{text} word{i}.") }.into();
            kept = check(&snapshot, kept, last);
        }
        for i in 0..4 {
            let item = &mut snapshot["items"][last];
            let thinking = item["thinking"].as_str().unwrap();
            item["thinking"] = format!("{thinking} more{i}").into();
            kept = check(&snapshot, kept, last);
        }
    }

    #[test]
    fn streaming_tool_output_and_status_changes_match_a_whole_fold() {
        let at = 1_700_000_000_000u64;
        let mut snapshot = json!({"chatId":"c","status":"running","title":"tools","workspace":{"path":"/p"},"items":[
            {"kind":"user","id":"u0","text":"Work","at":at},
            {"kind":"assistant","id":"a0","text":"Working on it.","thinking":"","streaming":false,"at":at + 100,"endedAt":at + 200},
            {"kind":"tool","id":"0","name":"Bash","category":"command","status":"running","args":"{\"command\":\"cargo test\"}","summary":"cargo test","paths":[],"truncated":false,"output":"","at":at + 300}
        ],"pending":[]});
        let mut last = snapshot["items"].as_array().unwrap().len() - 1;
        let mut kept = check(&snapshot, Kept::default(), 0);
        for i in 0..12 {
            let item = &mut snapshot["items"][last];
            let output = item["output"].as_str().unwrap();
            item["output"] = format!("{output}line {i}\n").into();
            kept = check(&snapshot, kept, last);
        }
        {
            let item = &mut snapshot["items"][last];
            item["status"] = "done".into();
            item["endedAt"] = json!(at + 900);
            item["output"] = json!("line 0\nline 1\ntest result: ok. 3 passed; 0 failed; 0 ignored;");
        }
        kept = check(&snapshot, kept, last);
        snapshot["items"][last]["facts"] = json!({"todos":[{"text":"Check it","status":"completed"}]});
        snapshot["items"][last]["jobs"] = json!([{"id":"bg1","kind":"shell","status":"done","label":"cargo check"}]);
        kept = check(&snapshot, kept, last);
        // A new call appended to the active turn, then its streamed output.
        snapshot["items"].as_array_mut().unwrap().push(json!({"kind":"tool","id":"1","name":"Bash","category":"command","status":"running","args":"{\"command\":\"cargo check\"}","summary":"cargo check","paths":[],"truncated":false,"output":"","at":at + 1000}));
        last += 1;
        kept = check(&snapshot, kept, last);
        for i in 0..5 {
            let item = &mut snapshot["items"][last];
            let output = item["output"].as_str().unwrap();
            item["output"] = format!("{output}check {i}\n").into();
            kept = check(&snapshot, kept, last);
        }
        // A streaming assistant appended after the calls, and its thought then its answer.
        snapshot["items"].as_array_mut().unwrap().push(json!({"kind":"assistant","id":"tail","text":"","thinking":"Reading the output","streaming":true,"at":at + 2000}));
        last += 1;
        kept = check(&snapshot, kept, last);
        for i in 0..5 {
            let item = &mut snapshot["items"][last];
            let thinking = item["thinking"].as_str().unwrap();
            item["thinking"] = format!("{thinking} part{i}").into();
            kept = check(&snapshot, kept, last);
        }
        for i in 0..5 {
            let item = &mut snapshot["items"][last];
            let text = item["text"].as_str().unwrap().to_string();
            item["text"] = if i == 0 { "The check passed.".to_string() } else { format!("{text} Step {i}.") }.into();
            kept = check(&snapshot, kept, last);
        }
    }

    #[test]
    fn settling_metadata_changes_and_a_new_turn_match_a_whole_fold() {
        let mut snapshot = long_record(12);
        let last = snapshot["items"].as_array().unwrap().len() - 1;
        let mut kept = check(&snapshot, Kept::default(), 0);
        for i in 0..3 {
            let item = &mut snapshot["items"][last];
            let thinking = item["thinking"].as_str().unwrap();
            item["thinking"] = format!("{thinking} w{i}").into();
            kept = check(&snapshot, kept, last);
        }
        snapshot["status"] = "idle".into();
        kept = check(&snapshot, kept, usize::MAX);
        snapshot["title"] = "Renamed".into();
        snapshot["todos"] = json!([{"text":"Run the tests","status":"completed"}]);
        snapshot["pending"] = json!([{"id":"r1","kind":"confirm","title":"Allow the command","message":"The agent wants to run cargo test."}]);
        snapshot["queue"] = json!({"steering":["fix it"],"followUp":[]});
        kept = check(&snapshot, kept, usize::MAX);
        // A new user prompt starts the next turn while the run goes again.
        snapshot["status"] = "running".into();
        snapshot["runStartedAt"] = json!(1_700_000_500_000u64);
        snapshot["items"].as_array_mut().unwrap().push(json!({"kind":"user","id":"u1","text":"Next one","at":1_700_000_500_000u64}));
        let mut last = snapshot["items"].as_array().unwrap().len() - 1;
        kept = check(&snapshot, kept, last);
        snapshot["items"].as_array_mut().unwrap().push(json!({"kind":"assistant","id":"a1","text":"","thinking":"Starting","streaming":true,"at":1_700_000_500_100u64}));
        last += 1;
        kept = check(&snapshot, kept, last);
        for i in 0..6 {
            let item = &mut snapshot["items"][last];
            let text = item["text"].as_str().unwrap().to_string();
            item["text"] = if i == 0 { "Doing the next".to_string() } else { format!("{text} thing{i}") }.into();
            kept = check(&snapshot, kept, last);
        }
        snapshot["items"].as_array_mut().unwrap().push(json!({"kind":"tool","id":"n1","name":"Bash","category":"command","status":"running","args":"{\"command\":\"cargo check\"}","summary":"cargo check","paths":[],"truncated":false,"output":"","at":1_700_000_500_200u64}));
        last += 1;
        kept = check(&snapshot, kept, last);
        snapshot["items"][last]["output"] = "checking\n".into();
        kept = check(&snapshot, kept, last);
        snapshot["status"] = "idle".into();
        check(&snapshot, kept, usize::MAX);
    }

    #[test]
    fn several_turns_and_a_compaction_divider_match_a_whole_fold() {
        let at = 1_700_000_000_000u64;
        let mut snapshot = json!({"chatId":"c","status":"running","title":"turns","workspace":{"path":"/p"},"items":[
            {"kind":"user","id":"u0","text":"One","at":at},
            {"kind":"assistant","id":"a0","text":"First done.","thinking":"","streaming":false,"at":at + 100,"endedAt":at + 200},
            {"kind":"user","id":"u1","text":"Two","at":at + 300},
            {"kind":"assistant","id":"a1","text":"Second done.","thinking":"","streaming":false,"at":at + 400,"endedAt":at + 500},
            {"kind":"user","id":"u2","text":"Three","at":at + 600},
            {"kind":"assistant","id":"tail","text":"","thinking":"Working on three","streaming":true,"at":at + 700}
        ],"pending":[]});
        let last = snapshot["items"].as_array().unwrap().len() - 1;
        let mut kept = check(&snapshot, Kept::default(), 0);
        for i in 0..8 {
            let item = &mut snapshot["items"][last];
            let thinking = item["thinking"].as_str().unwrap();
            item["thinking"] = format!("{thinking} {i}").into();
            kept = check(&snapshot, kept, last);
        }
        // A leading compaction divider splits its own turn above the calls it kept, then more prompts follow.
        let compacted = json!({"chatId":"c","status":"running","title":"compact","workspace":{"path":"/p"},"items":[
            {"kind":"notice","id":"n0","level":"info","text":"Earlier conversation was compacted","at":1},
            {"kind":"tool","id":"ct","name":"read","category":"read","status":"done","args":"{}","paths":["a.rs"],"output":"x","truncated":false,"summary":"a.rs","at":2},
            {"kind":"assistant","id":"ca","text":"Carried on.","thinking":"","streaming":false,"at":3},
            {"kind":"user","id":"pu","text":"Again","at":10},
            {"kind":"assistant","id":"pa","text":"Looking.","thinking":"","streaming":false,"at":11},
            {"kind":"user","id":"pu2","text":"Last","at":20},
            {"kind":"assistant","id":"pnow","text":"","thinking":"Reading","streaming":true,"at":21}
        ],"pending":[]});
        let mut compacted = compacted;
        let mut clast = compacted["items"].as_array().unwrap().len() - 1;
        let mut ckept = check(&compacted, Kept::default(), 0);
        for i in 0..6 {
            let item = &mut compacted["items"][clast];
            let thinking = item["thinking"].as_str().unwrap();
            item["thinking"] = format!("{thinking} c{i}").into();
            ckept = check(&compacted, ckept, clast);
        }
        compacted["status"] = "compacting".into();
        ckept = check(&compacted, ckept, usize::MAX);
        compacted["status"] = "running".into();
        ckept = check(&compacted, ckept, usize::MAX);
        compacted["items"].as_array_mut().unwrap().push(json!({"kind":"notice","id":"n1","level":"info","text":"Compacted conversation automatically","at":30}));
        clast += 1;
        ckept = check(&compacted, ckept, clast);
        compacted["items"].as_array_mut().unwrap().push(json!({"kind":"assistant","id":"after","text":"","thinking":"Carrying on","streaming":true,"at":31}));
        clast += 1;
        ckept = check(&compacted, ckept, clast);
        for i in 0..4 {
            let item = &mut compacted["items"][clast];
            let thinking = item["thinking"].as_str().unwrap();
            item["thinking"] = format!("{thinking} {i}").into();
            ckept = check(&compacted, ckept, clast);
        }
    }

    #[test]
    fn interim_replies_and_answer_selection_match_a_whole_fold() {
        let at = 1_700_000_000_000u64;
        let mut snapshot = json!({"chatId":"c","status":"running","title":"replies","workspace":{"path":"/p"},"items":[
            {"kind":"user","id":"u0","text":"Check it","at":at},
            {"kind":"assistant","id":"a0","text":"I will look at the cache.","thinking":"","streaming":false,"at":at + 100,"endedAt":at + 200},
            {"kind":"tool","id":"t0","name":"read","category":"read","status":"done","args":"{\"path\":\"a.rs\"}","paths":["a.rs"],"summary":"a.rs","output":"let x = 1;","truncated":false,"at":at + 300,"endedAt":at + 400},
            {"kind":"assistant","id":"tail","text":"","thinking":"Reading the cache","streaming":true,"at":at + 500}
        ],"pending":[]});
        let mut last = snapshot["items"].as_array().unwrap().len() - 1;
        let mut kept = check(&snapshot, Kept::default(), 0);
        for i in 0..5 {
            let item = &mut snapshot["items"][last];
            let text = item["text"].as_str().unwrap().to_string();
            let next = if i == 0 { "The cache reads once.".to_string() } else { format!("{text} Sentence {i}.") };
            item["text"] = next.into();
            kept = check(&snapshot, kept, last);
        }
        // Further work after the answer keeps its own rows below it.
        snapshot["items"].as_array_mut().unwrap().push(json!({"kind":"tool","id":"t1","name":"Bash","category":"command","status":"running","args":"{\"command\":\"cargo test\"}","summary":"cargo test","paths":[],"truncated":false,"output":"","at":at + 600}));
        last += 1;
        kept = check(&snapshot, kept, last);
        for i in 0..4 {
            let item = &mut snapshot["items"][last];
            let output = item["output"].as_str().unwrap();
            item["output"] = format!("{output}out {i}\n").into();
            kept = check(&snapshot, kept, last);
        }
        snapshot["items"].as_array_mut().unwrap().push(json!({"kind":"assistant","id":"tail2","text":"","thinking":"A new answer","streaming":true,"at":at + 700}));
        last += 1;
        kept = check(&snapshot, kept, last);
        for i in 0..4 {
            let item = &mut snapshot["items"][last];
            let text = item["text"].as_str().unwrap().to_string();
            item["text"] = if i == 0 { "All done.".to_string() } else { format!("{text} Done {i}.") }.into();
            kept = check(&snapshot, kept, last);
        }
    }

    #[test]
    fn a_streamed_tail_item_uses_the_cached_patch() {
        let mut snapshot = long_record(8);
        let last = snapshot["items"].as_array().unwrap().len() - 1;
        let kept = check(&snapshot, Kept::default(), 0);
        {
            let item = &mut snapshot["items"][last];
            let thinking = item["thinking"].as_str().unwrap();
            item["thinking"] = format!("{thinking} more").into();
        }
        let patched = refold(kept, &snapshot, last);
        assert!(patched.cache.patched, "an assistant thinking delta patches the tail");
        assert_eq!(visible_folded(&patched), visible_folded(&fold(&snapshot)));

        let at = 1_700_000_000_000u64;
        let mut tools = json!({"chatId":"c","status":"running","title":"tools","workspace":{"path":"/p"},"items":[
            {"kind":"user","id":"u0","text":"Work","at":at},
            {"kind":"assistant","id":"a0","text":"Working.","thinking":"","streaming":false,"at":at + 100},
            {"kind":"tool","id":"t","name":"Bash","category":"command","status":"running","args":"{\"command\":\"cargo test\"}","summary":"cargo test","paths":[],"truncated":false,"output":"first\n","at":at + 200}
        ],"pending":[]});
        let tool_last = tools["items"].as_array().unwrap().len() - 1;
        let kept_tools = check(&tools, Kept::default(), 0);
        tools["items"][tool_last]["output"] = "first\nsecond\n".into();
        let patched_tool = refold(kept_tools, &tools, tool_last);
        assert!(patched_tool.cache.patched, "a tool output delta patches the tail");
        assert_eq!(visible_folded(&patched_tool), visible_folded(&fold(&tools)));
        let kept_tools: Kept = patched_tool.into();

        tools["items"].as_array_mut().unwrap().push(json!({"kind":"assistant","id":"tail","text":"","thinking":"","streaming":true,"at":at + 300}));
        let append_at = tools["items"].as_array().unwrap().len() - 1;
        let appended = refold(kept_tools, &tools, append_at);
        assert!(!appended.cache.patched, "an appended item folds its group");
        assert_eq!(visible_folded(&appended), visible_folded(&fold(&tools)));
    }

    /// One long prompt answered with calls and streaming work: update cost for a streamed word at each size.
    #[test]
    #[ignore]
    fn perf_streamed_word_in_a_long_run() {
        for calls in [40, 160, 640, 1600] {
            let mut snapshot = long_record(calls);
            let last = snapshot["items"].as_array().unwrap().len() - 1;
            let mut kept: Kept = fold(&snapshot).into();
            let mut times = Vec::new();
            for i in 0..120 {
                let item = &mut snapshot["items"][last];
                let thinking = item["thinking"].as_str().unwrap();
                item["thinking"] = format!("{thinking} word{i}").into();
                let at = std::time::Instant::now();
                let folded = refold(kept, &snapshot, last);
                times.push(at.elapsed().as_secs_f64() * 1000.0);
                kept = folded.into();
            }
            times.sort_by(f64::total_cmp);
            println!("{calls:>4} calls: p50={:.3}ms p95={:.3}ms max={:.3}ms", times[times.len() / 2], times[(times.len() - 1) * 95 / 100], times[times.len() - 1]);
        }
    }

    #[test]
    fn a_line_that_woke_the_agent_refolds_as_a_whole_fold_does() {
        let mut record = serde_json::json!({"status": "running", "runStartedAt": 60, "items": [
            {"kind": "user", "id": "u", "text": "build it", "at": 1},
            {"kind": "assistant", "id": "a", "text": "Building.", "thinking": "", "streaming": false, "at": 2},
        ]});
        let mut folded = fold(&record);
        for next in [
            serde_json::json!({"kind": "notice", "id": "n", "level": "info", "text": "Build finished", "at": 60, "wakes": true}),
            serde_json::json!({"kind": "assistant", "id": "b", "text": "It passed.", "thinking": "", "streaming": true, "at": 61}),
        ] {
            let items = record["items"].as_array_mut().unwrap();
            let from = items.len();
            items.push(next);
            folded = refold(folded.into(), &record, from);
            let shape = |folded: &Folded| folded.source.iter().map(|turn| (turn.id.clone(), turn.live, turn.answer.as_ref().map(|a| a.id.clone()))).collect::<Vec<_>>();
            assert_eq!(shape(&folded), shape(&fold(&record)));
            assert_eq!(folded.source.len(), from, "each wake and the work after it is a turn of its own");
        }
    }

    #[test]
    fn a_patched_tail_never_repeats_another_folds_revision() {
        let record = |text: &str| serde_json::json!({"status": "running", "items": [
            {"kind": "user", "id": "u", "text": "hi", "at": 1},
            {"kind": "assistant", "id": "a", "text": text, "thinking": "", "streaming": true, "at": 2},
        ]});
        // Whole folds and tail patches in turn: no two may share a number, whichever path made them.
        let mut seen = std::collections::HashSet::new();
        let mut words = "hello".to_string();
        let mut folded = fold(&record(&words));
        assert!(seen.insert(folded.revision));
        for _ in 0..8 {
            words.push_str(" more");
            folded = refold(folded.into(), &record(&words), 1);
            assert!(folded.cache.patched, "the streamed word takes the fast path");
            assert!(seen.insert(folded.revision), "a tail patch reused a revision");
            assert!(seen.insert(fold(&record(&words)).revision), "a whole fold reused a revision");
        }
    }
}
