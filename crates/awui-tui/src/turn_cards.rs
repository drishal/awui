//! A run's work as rows: one head per call (a state mark, a bold verb, what it acted on, then its facts), a tree
//! that ties neighbouring calls together, and a short preview of the result under each. `awui-view` words every
//! call; `turn_body` draws what stands under a head. Columns are the design's: branch 2, mark 4, words 6.
use std::collections::{HashMap, HashSet};
use awui_view::model::{Kind, Process, Status, Step, ToolCall};
use awui_view::output_facts::{test_progress, tool_args, tool_facts};
use awui_view::subagent_words::{RunStatus, RunView, RunsInfo, first_line, parse_runs};
use awui_view::tool_row::{call_duration, command_line, is_script_call, script_purpose, script_source, tool_words};
use awui_view::turns::{ChatItem, ToolItem};
use serde_json::{Map, Value};
use crate::icons::{Mark, Set, of};
use crate::sheet::split;
use crate::text::{Cell, bold, clip, fit, span, width as cell_width, wrap};
use crate::theme::Role;
use crate::transcript::{Face, Visible};
use crate::turn_body::Line;

/// The right-hand clock: eight cells, with a clear one before it. Only a live or a timed call has it.
pub const CLOCK: usize = 8;
/// A narrower row keeps its words and gives up its clock.
const CLOCKED: usize = 32;
/// A subject keeps this much before a row gives up its facts.
const SUBJECT: usize = 24;
/// A thought's preview: its first lines once settled, its last ones while it is still being written.
pub const THOUGHT: usize = 6;
const LIVE_THOUGHT: usize = 12;
/// This many successful looks in a row read as one line.
const EXPLORED: usize = 5;

/// What the rows of a run depend on besides the run.
pub struct Ctx<'a> {
    pub open: &'a HashSet<String>,
    pub width: usize,
    /// The chat's own tool records behind the drawn steps, by id.
    pub items: &'a HashMap<&'a str, &'a ToolItem>,
    pub links: bool,
    pub icons: Set,
    /// Whether thoughts are shown unless one was hidden by hand.
    pub thoughts: bool,
    pub workspace: &'a str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State { Queued, Running, Done, Failed, Stopped }

/// A head before it is measured. `facts` are in reading order; a kept one is never dropped for room.
#[derive(Clone, Debug)]
pub struct Head {
    pub mark: Mark,
    pub state: State,
    pub verb: String,
    /// `$ ` before a command, `# ` before what a script or command says it is for.
    pub sigil: &'static str,
    pub subject: String,
    pub ink: Role,
    pub path: bool,
    pub tail: String,
    pub facts: Vec<(String, bool)>,
    pub time: Option<String>,
    /// When a call that is still going started (0: unknown).
    pub live: Option<i64>,
}

impl Head {
    pub fn new(mark: Mark, state: State, verb: &str, subject: &str) -> Self {
        Head { mark, state, verb: verb.into(), sigil: "", subject: subject.into(), ink: Role::Text, path: false, tail: String::new(), facts: Vec::new(), time: None, live: None }
    }
    pub fn fact(&mut self, fact: impl Into<String>, kept: bool) { let fact = fact.into(); if !fact.is_empty() { self.facts.push((fact, kept)); } }

    /// The mark: its state while that matters, else the kind in the hue the web gives it.
    pub fn sign(&self, icons: Set) -> Cell {
        let (mark, role) = match self.state {
            State::Running => (Mark::Running, Role::Accent), State::Failed => (Mark::Failed, Role::Danger), State::Stopped => (Mark::Stopped, Role::Warn), State::Queued => (Mark::TaskPending, Role::Muted),
            State::Done => (self.mark, hue(self.mark)),
        };
        if self.state == State::Done { span(icons.mark(mark), role) } else { bold(icons.mark(mark), role) }
    }

    /// Everything after the mark in exactly `room` cells or fewer.
    pub fn words(&self, room: usize, links: bool) -> Vec<Cell> {
        let slot = if room >= CLOCKED && (self.time.is_some() || self.live.is_some_and(|at| at > 0)) { CLOCK + 1 } else { 0 };
        let text = room.saturating_sub(slot);
        let tail = if self.tail.is_empty() { String::new() } else if self.tail.starts_with([':', ',', '.']) { self.tail.clone() } else { format!(" {}", self.tail) };
        let lead = cell_width(&self.verb) + if self.subject.is_empty() { 0 } else { 1 + self.sigil.len() };
        let mut facts = self.facts.iter().collect::<Vec<_>>();
        let cost = |facts: &[&(String, bool)]| facts.iter().map(|(fact, _)| 3 + cell_width(fact)).sum::<usize>();
        let whole = cell_width(&self.subject) + cell_width(&tail);
        while facts.iter().filter(|(_, kept)| !kept).count() > 1 && lead + whole + cost(&facts) > text {
            if let Some(at) = facts.iter().rposition(|(_, kept)| !kept) { facts.remove(at); }
        }
        if text.saturating_sub(lead + cost(&facts)) < cell_width(&self.subject).min(SUBJECT) { facts.retain(|(_, kept)| *kept); }
        let left = text.saturating_sub(lead + cost(&facts)).max(1);
        let subject = shorten(&self.subject, self.path, left);
        let mut cells = vec![bold(&self.verb, Role::Text)];
        if !subject.is_empty() {
            cells.push(span(&format!(" {}", self.sigil), Role::Muted));
            let at = cells.len();
            match subject.rfind('/').filter(|_| self.path) {
                // The folder steps back so the file's own name stands out.
                Some(slash) => cells.extend([span(&subject[..=slash], Role::Muted), span(&subject[slash + 1..], self.ink)]),
                None => cells.push(span(&subject, self.ink)),
            }
            if links && self.path && let Some(target) = crate::links::path_target(&self.subject) { for cell in &mut cells[at..] { cell.link = Some(target.clone()); } }
        }
        let room = left.saturating_sub(cell_width(&subject));
        if !tail.is_empty() && room > 3 { cells.push(span(&clip(&tail, room), Role::Muted)); }
        for (fact, _) in facts { cells.push(span(" · ", Role::Muted)); cells.extend(fact_cells(fact)); }
        let mut cells = fit(&cells, text);
        if let Some(time) = self.time.as_ref().filter(|_| slot > 0) {
            let used = cells.iter().map(|cell| cell_width(&cell.text)).sum::<usize>();
            cells.push(span(&format!("{}{time}", " ".repeat(text + slot - used - cell_width(time).min(slot))), Role::Muted));
        }
        cells
    }
}

/// The hue a kind's mark wears, the web's own (`tool-card.css`, "Tool rows by category").
fn hue(mark: Mark) -> Role {
    match mark {
        Mark::Read | Mark::Search => Role::Info, Mark::Web => Role::Link, Mark::Edit | Mark::Write => Role::Orange, Mark::Agents | Mark::Agent => Role::Thinking,
        _ => Role::Muted,
    }
}

pub fn verb(call: &ToolCall) -> &'static str {
    match call.kind {
        Kind::Read => "Read", Kind::Edit => "Edit", Kind::Write => "Write", Kind::Command => "Run", Kind::Script => "Script", Kind::Test => "Test",
        Kind::Search => "Search", Kind::Web => "Fetch", Kind::Agent => "Agent", Kind::Plan => "Plan", Kind::Mcp | Kind::Other => "Tool",
    }
}

/// `+7 −3` in the edit colours, an outcome in its own; every other fact stays quiet.
pub fn fact_cells(fact: &str) -> Vec<Cell> {
    let outcome = |word: &str| fact.split(' ').any(|each| each == word);
    if outcome("failed") || fact.starts_with("exit ") { return vec![span(fact, Role::Danger)]; }
    if outcome("stopped") { return vec![span(fact, Role::Warn)]; }
    if outcome("passed") { return vec![span(fact, Role::Ok)]; }
    fact.split_inclusive(' ').map(|word| {
        let digits = word.chars().nth(1).is_some_and(|next| next.is_ascii_digit());
        let role = match word.chars().next() { Some('+') if digits => Role::Ok, Some('-' | '−') if digits => Role::Danger, _ => Role::Muted };
        span(word, role)
    }).collect()
}

/// A path keeps its file name when it is too long; anything else keeps its start.
fn shorten(text: &str, path: bool, room: usize) -> String {
    if !path || cell_width(text) <= room { return clip(text, room); }
    let mut tail = String::new();
    for character in text.chars().rev() {
        if cell_width(&tail) + unicode_width::UnicodeWidthChar::width(character).unwrap_or(0) + 1 > room { break; }
        tail.insert(0, character);
    }
    format!("…{tail}")
}

pub fn one_line(text: &str) -> String { text.split_whitespace().collect::<Vec<_>>().join(" ") }

/// A command as its record has it, not the short form the web's row carries.
pub fn raw_command(args: &Map<String, Value>) -> Option<&str> { ["command", "cmd", "script", "code", "input"].iter().find_map(|key| args.get(*key).and_then(Value::as_str)).filter(|command| !command.trim().is_empty()) }

/// What a command's opening comment says it is for, and the command under it.
pub fn commented(command: &str) -> Option<(String, String)> {
    let first = command.lines().map(str::trim).find(|line| !line.is_empty())?;
    let said = first.strip_prefix('#').filter(|rest| !rest.starts_with('!'))?.trim_start_matches('#').trim();
    let line = first_command(command);
    (said.chars().any(char::is_alphabetic) && !line.starts_with('#')).then(|| (said.to_owned(), line))
}

/// The first line that runs something, with an ellipsis when others follow it.
pub fn first_command(command: &str) -> String {
    let line = one_line(&command_line(command, Some(f64::INFINITY)));
    let more = command.lines().map(str::trim).filter(|line| !line.is_empty() && !line.starts_with('#')).count() > 1;
    if more && !line.is_empty() { format!("{line} …") } else { line }
}

/// The words of one call, a top-level one or a script's own, from the sentence the view gave it.
pub fn worded(kind: Kind, state: State, name: &str, said: (&str, &str, &str), args: &Map<String, Value>) -> Head {
    let (verb, target, tail) = said;
    let target = one_line(target);
    let mut head = Head::new(of(kind), state, verb, &target);
    head.tail = one_line(tail);
    let is = |words: [&str; 3]| words.contains(&verb);
    match kind {
        Kind::Read if is(["Reading", "Read", "Couldn't read"]) => { head.verb = "Read".into(); head.path = true; }
        Kind::Edit if is(["Editing", "Edited", "Couldn't edit"]) => { head.verb = "Edit".into(); head.path = true; }
        Kind::Write if is(["Writing", "Wrote", "Couldn't write"]) => { head.verb = "Write".into(); head.path = true; }
        Kind::Command | Kind::Test if is(["Running", "Ran", "Couldn't run"]) => {
            head.verb = if kind == Kind::Test { "Test" } else { "Run" }.into();
            head.sigil = "$ ";
            match raw_command(args) {
                Some(command) => match commented(command) { Some((said, _)) => { head.sigil = "# "; head.subject = said; } None => head.subject = first_command(command) },
                // A call with no command is named, never a bare dollar.
                None if target.is_empty() => { head.sigil = ""; head.subject = tool_words(name); }
                None => {}
            }
        }
        Kind::Search if is(["Searching for", "Searched for", "Couldn't search for"]) => { head.verb = "Search".into(); if !target.is_empty() { head.subject = format!("\"{target}\""); } }
        Kind::Web if is(["Fetching", "Fetched", "Couldn't fetch"]) => {
            head.verb = "Fetch".into();
            head.ink = Role::Link;
            if let Some(url) = args.get("url").and_then(Value::as_str) { head.subject = url.into(); }
        }
        Kind::Web if verb.to_ascii_lowercase().contains("search") => { head.verb = "Web".into(); head.subject = format!("\"{target}\""); }
        Kind::Plan if target == "the plan" => { head.verb = "Plan".into(); head.subject.clear(); head.tail.clear(); }
        Kind::Agent if is(["Running", "Ran", "Couldn't run"]) || is(["Using", "Used", "Couldn't use"]) => head.verb = "Agent".into(),
        Kind::Mcp | Kind::Other => {
            if let Some((server, tool)) = name.strip_prefix("mcp__").and_then(|rest| rest.split_once("__")) { head.verb = "Tool".into(); head.subject = format!("{server}.{tool}"); head.tail.clear(); }
            else if is(["Using", "Used", "Couldn't use"]) { head.verb = "Tool".into(); }
        }
        _ => {}
    }
    head
}

pub fn state_of(call: &ToolCall, item: Option<&ToolItem>) -> State {
    match call.status {
        Status::Running => State::Running, Status::Failed => State::Failed,
        Status::Done if item.is_some_and(|item| matches!(item.status.as_str(), "stopped" | "cancelled" | "canceled")) => State::Stopped,
        // A command can end well and still have told of a failed test.
        Status::Done if matches!(call.kind, Kind::Command | Kind::Test) && item.is_some_and(|item| tool_facts(item).failed == Some(true)) => State::Failed,
        Status::Done => State::Done,
    }
}

fn plural(n: usize, word: &str) -> String { format!("{n} {word}{}", if n == 1 { "" } else { "s" }) }

/// A script's inner calls, as the server recorded them.
pub fn script_calls(item: &ToolItem) -> &[Value] { item.extra.get("script").and_then(|script| script.get("calls")).and_then(Value::as_array).map_or(&[], Vec::as_slice) }
pub fn dropped_calls(item: &ToolItem) -> usize { item.extra.get("script").and_then(|script| script.get("dropped")).and_then(Value::as_u64).unwrap_or(0) as usize }
pub fn script_language(item: &ToolItem) -> Option<&str> { item.extra.get("script").and_then(|script| script.get("language")).and_then(Value::as_str) }
pub fn child_state(call: &Value) -> State { match call.get("status").and_then(Value::as_str).unwrap_or("") { "running" => State::Running, "error" | "failed" => State::Failed, "stopped" | "cancelled" => State::Stopped, _ => State::Done } }

fn script_head(call: &ToolCall, item: Option<&ToolItem>, state: State) -> Head {
    let eval = item.is_some_and(|item| item.name == "eval");
    let mut head = Head::new(if eval { Mark::Eval } else { Mark::Script }, state, if eval { "Eval" } else { "Script" }, "");
    let Some(item) = item else { head.subject = one_line(&call.target); return head };
    let calls = script_calls(item);
    let steps = !calls.is_empty() && calls.iter().all(|call| call.get("step").and_then(Value::as_bool) == Some(true));
    let title = item.extra.get("script").and_then(|script| script.get("title")).and_then(Value::as_str).filter(|title| !title.is_empty()).map(str::to_owned);
    let purpose = script_purpose(&script_source(item), Some(f64::INFINITY), script_language(item));
    let total = calls.len() + dropped_calls(item);
    let count = (total > 0).then(|| plural(total, if steps { "step" } else { "call" }));
    match (title, purpose, &count) {
        (Some(title), _, _) => head.subject = one_line(&title),
        (None, Some(purpose), _) if !purpose.code => head.subject = one_line(&purpose.text),
        (None, Some(purpose), None) => head.subject = one_line(&purpose.text),
        (_, _, Some(_)) => {}
        (_, None, None) => head.subject = item.name.clone(),
    }
    if let Some(count) = count { if head.subject.is_empty() { head.subject = count; } else { head.fact(count, false); } }
    for (state, word) in [(State::Failed, "failed"), (State::Stopped, "stopped")] {
        let n = calls.iter().filter(|call| child_state(call) == state).count();
        if n > 0 { head.fact(format!("{n} {word}"), true); }
    }
    head
}

pub fn head(call: &ToolCall, item: Option<&ToolItem>) -> Head {
    let state = state_of(call, item);
    let args = item.map(|item| tool_args(&item.args)).unwrap_or_default();
    let mut head = if call.kind == Kind::Script || item.is_some_and(is_script_call) { script_head(call, item, state) }
        else { worded(call.kind, state, item.map_or("", |item| item.name.as_str()), (&call.verb, &call.target, &call.tail), &args) };
    let measured = item.map(tool_facts).unwrap_or_default();
    let listed = |text: &str| text.split(" · ").filter(|fact| !fact.is_empty()).map(str::to_owned).collect::<Vec<_>>();
    match call.kind {
        Kind::Script => {}
        _ if state == State::Running => if matches!(call.kind, Kind::Command | Kind::Test) && let Some(progress) = item.and_then(|item| test_progress(&item.output)) {
            head.fact(format!("{}{}", awui_view::words::js_number_to_string(progress.done), progress.rest()), false);
            if progress.failed > 0.0 { head.fact(format!("{} failed", awui_view::words::js_number_to_string(progress.failed)), true); }
        },
        Kind::Test => for fact in if measured.facts.is_empty() { listed(&call.fact) } else { measured.facts.clone() } { let kept = fact.contains("failed"); head.fact(fact, kept); },
        // How long an output is says little beside its last lines; what it proved is under the head.
        Kind::Command => for fact in listed(&call.fact) { if fact.starts_with("exit ") { head.fact(fact, true); } else if fact == "no output" || fact.starts_with("in background") || call.fact.starts_with("in background") { head.fact(fact, false); } },
        Kind::Read => { let range = awui_view::tool_body_words::line_range(&args); for fact in range.map_or_else(|| listed(&call.fact), |range| vec![range]) { head.fact(fact, false); } }
        Kind::Plan => if let Some(tasks) = crate::turn_body::tasks(item) { head.fact(format!("{} of {} done", tasks.iter().filter(|task| task.status == "done").count(), tasks.len()), false); },
        Kind::Mcp | Kind::Other => {
            if let Some(summary) = item.map(|item| one_line(&item.summary)).filter(|summary| !summary.is_empty() && !head.subject.contains(summary.as_str())) { head.fact(summary, false); }
            for fact in if measured.facts.is_empty() { listed(&call.fact) } else { measured.facts.clone() } { head.fact(fact, false); }
        }
        _ => for fact in listed(&call.fact) { head.fact(fact, false); },
    }
    if head.facts.iter().all(|(_, kept)| !kept) { match state { State::Failed => head.fact("failed", true), State::Stopped => head.fact("stopped", true), _ => {} } }
    match state { State::Running => head.live = Some(item.and_then(|item| item.at).unwrap_or(0.0) as i64), _ => head.time = item.and_then(|item| call_duration(item, 0.0)) }
    head
}

/// A delegation's runs: the server's typed record, else what the fold kept of it.
pub fn runs_info(step: &Step, item: Option<&ToolItem>) -> RunsInfo {
    if let Some(info) = item.and_then(|item| item.extra.get("subagents")).and_then(parse_runs) { return info; }
    let Step::Agents { runs, .. } = step else { return RunsInfo { mode: None, background: false, runs: Vec::new() } };
    RunsInfo { mode: None, background: false, runs: runs.iter().enumerate().map(|(at, run)| RunView {
        id: at.to_string(), agent: run.name.clone(), task: run.task.clone(), status: if run.done { RunStatus::Done } else { RunStatus::Running },
        model: None, tool_count: None, tokens: None, cost: None, duration_ms: None, activity: Vec::new(), output: None, error: None, transcript: false,
    }).collect() }
}

pub fn run_state(status: RunStatus) -> State { match status { RunStatus::Pending => State::Queued, RunStatus::Running => State::Running, RunStatus::Done => State::Done, RunStatus::Failed => State::Failed, RunStatus::Stopped => State::Stopped } }

fn agents_head(info: &RunsInfo, item: Option<&ToolItem>) -> Head {
    let count = |status: RunStatus| info.runs.iter().filter(|run| run.status == status).count();
    let (failed, stopped) = (count(RunStatus::Failed), count(RunStatus::Stopped));
    let busy = count(RunStatus::Running) + count(RunStatus::Pending) > 0;
    let state = if busy { State::Running } else if failed > 0 { State::Failed } else if stopped > 0 { State::Stopped } else { State::Done };
    let mut head = match info.runs.as_slice() {
        [run] => { let mut head = Head::new(Mark::Agents, state, "Agent", &run.agent); head.fact(first_line(&run.task), false); if let Some(ms) = run.duration_ms.filter(|ms| *ms >= 1000.0 && !busy) { head.time = Some(awui_view::words::format_duration(ms)); } head }
        _ => { let mut head = Head::new(Mark::Agents, state, "Agents", &awui_view::subagent_words::mode_word(info).to_lowercase()); head.fact(format!("{} of {} done", count(RunStatus::Done), info.runs.len()), false); head }
    };
    if failed > 0 { head.fact(if info.runs.len() == 1 { "failed".into() } else { format!("{failed} failed") }, true); }
    if stopped > 0 { head.fact(if info.runs.len() == 1 { "stopped".into() } else { format!("{stopped} stopped") }, true); }
    if busy { head.live = Some(item.and_then(|item| item.at).unwrap_or(0.0) as i64); } else if head.time.is_none() { head.time = item.and_then(|item| call_duration(item, 0.0)); }
    head
}

/// What a run did, counted once: a script by the calls it made, a delegation by its runs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tally { pub calls: usize, pub failed: usize, pub stopped: usize }
pub fn tally(process: &Process, items: &HashMap<&str, &ToolItem>) -> Tally {
    let mut out = Tally::default();
    let mut add = |state: State| { out.calls += 1; match state { State::Failed => out.failed += 1, State::Stopped => out.stopped += 1, _ => {} } };
    let mut dropped = 0;
    for step in &process.steps {
        match step {
            Step::Tool(call) => {
                let item = items.get(call.id.as_str()).copied();
                match item.map(script_calls).filter(|calls| !calls.is_empty()) {
                    Some(calls) => { calls.iter().for_each(|call| add(child_state(call))); dropped += item.map_or(0, dropped_calls); }
                    None => add(state_of(call, item)),
                }
            }
            Step::Agents { id, .. } => runs_info(step, items.get(id.as_str()).copied()).runs.iter().for_each(|run| add(run_state(run.status))),
            _ => {}
        }
    }
    out.calls += dropped;
    out
}
impl Tally {
    /// `5 calls · 1 failed`, in the outcome colours.
    pub fn facts(self) -> Vec<String> {
        [(self.calls > 0).then(|| plural(self.calls, "call")), (self.failed > 0).then(|| format!("{} failed", self.failed)), (self.stopped > 0).then(|| format!("{} stopped", self.stopped))].into_iter().flatten().collect()
    }
}

/// A run's steps as they are drawn: on their own, or a stretch of looks as one.
pub enum Entry<'a> { One(&'a Step), Explored { id: String, calls: Vec<&'a ToolCall> } }

/// Five or more successful reads and searches in a row become one entry once something follows them.
pub fn arrange(process: &Process) -> Vec<Entry<'_>> {
    let look = |step: &Step| matches!(step, Step::Tool(call) if matches!(call.kind, Kind::Read | Kind::Search) && call.status == Status::Done);
    let mut out = Vec::new();
    let mut at = 0;
    while at < process.steps.len() {
        let end = at + process.steps[at..].iter().take_while(|step| look(step)).count();
        if end - at >= EXPLORED && (end < process.steps.len() || !process.live) {
            let calls = process.steps[at..end].iter().filter_map(|step| match step { Step::Tool(call) => Some(call), _ => None }).collect::<Vec<_>>();
            out.push(Entry::Explored { id: format!("explored:{}", calls[0].id), calls });
            at = end;
        } else {
            let stop = end.max(at + 1);
            out.extend(process.steps[at..stop].iter().map(Entry::One));
            at = stop;
        }
    }
    out
}

fn explored_head(calls: &[&ToolCall], items: &HashMap<&str, &ToolItem>, open: bool) -> Head {
    let place = |call: &&ToolCall| items.get(call.id.as_str()).and_then(|item| item.paths.first().cloned()).filter(|_| call.kind == Kind::Search).unwrap_or_else(|| call.target.clone());
    let mut common: Option<Vec<String>> = None;
    for call in calls.iter().filter(|call| call.kind == Kind::Read) {
        let path = place(call);
        let mut folders = path.split('/').map(str::to_owned).collect::<Vec<_>>();
        folders.pop();
        common = Some(match common { None => folders, Some(shared) => shared.into_iter().zip(folders).take_while(|(a, b)| a == b).map(|(a, _)| a).collect() });
    }
    let mut head = Head::new(if open { Mark::Opened } else { Mark::Search }, State::Done, "Explored", &common.unwrap_or_default().join("/"));
    let reads = calls.iter().filter(|call| call.kind == Kind::Read).count();
    if reads > 0 { head.fact(plural(reads, "read"), true); }
    if calls.len() > reads { head.fact(if calls.len() - reads == 1 { "1 search".to_owned() } else { format!("{} searches", calls.len() - reads) }, true); }
    head
}

fn row(mark: Cell, body: Vec<Cell>) -> Vec<Cell> { [vec![span(" ", Role::Muted), mark, span(" ", Role::Muted)], body].concat() }
/// A row of words with its mark in column 2, or none.
fn worded_row(mark: &str, role: Role, body: Vec<Cell>) -> Vec<Cell> { row(span(mark, role), body) }

/// Whether a thought draws whole, as a preview, or as its label alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shown { Label, Preview, Whole }
pub fn thought_shown(open: &HashSet<String>, id: &str, visible: bool) -> Shown {
    if open.contains(id) { Shown::Whole } else if visible && !open.contains(&crate::app::shut(id)) { Shown::Preview } else { Shown::Label }
}
/// Whether a settled thought's preview leaves lines out.
pub fn long_thought(text: &str, width: usize) -> bool { crate::markdown::rows(text, width, Role::Thought).len() > THOUGHT + 1 }

/// Reasoning is quiet: one grey at one weight, whatever Markdown it carries. Only a link stays a link.
fn thought_rows(id: &str, text: &str, took: Option<&str>, streaming: bool, ctx: &Ctx) -> Vec<Visible> {
    if text.trim().is_empty() && !streaming { return Vec::new(); }
    let shown = thought_shown(ctx.open, id, ctx.thoughts);
    let mut title = if streaming { "Thinking".to_owned() } else { took.map_or_else(|| "Thought".into(), |took| format!("Thought {took}")) };
    if shown == Shown::Label { title.push_str(" · hidden"); }
    let own = |cells: Vec<Cell>| Visible { cells, process: Some(id.to_owned()), ..Default::default() };
    let mut out = vec![own(worded_row(ctx.icons.mark(Mark::Thought), Role::Thought, vec![span(&title, Role::Thought)]))];
    if shown == Shown::Label { return out; }
    let mut lines = crate::markdown::linked_rows(text, ctx.width, Role::Thought, ctx.links);
    for cell in lines.iter_mut().flatten() { cell.role = Role::Thought; cell.bold = false; }
    let left = |cap: usize| if shown == Shown::Whole || lines.len() <= cap + 1 { 0 } else { lines.len() - cap };
    let more = |words: String| vec![span(&words, Role::Thought)];
    let body = if streaming {
        let left = left(LIVE_THOUGHT);
        (left > 0).then(|| more(format!("… +{left} earlier lines"))).into_iter().chain(lines.drain(left..)).collect::<Vec<_>>()
    } else {
        let left = left(THOUGHT);
        lines.truncate(lines.len() - left);
        lines.into_iter().chain((left > 0).then(|| more(format!("… +{left} lines")))).collect()
    };
    out.extend(body.into_iter().map(|line| own(if line.is_empty() { Vec::new() } else { worded_row(" ", Role::Thought, line) })));
    out
}

/// A run's rows.
pub fn process(process: &Process, ctx: &Ctx) -> Vec<Visible> {
    let width = ctx.width;
    if !crate::app::run_open(ctx.open, &process.id) { return vec![folded(process, ctx)]; }
    let mut out: Vec<Visible> = Vec::new();
    let entries = arrange(process);
    let is_call = |entry: Option<&Entry>| matches!(entry, Some(Entry::Explored { .. } | Entry::One(Step::Tool(_) | Step::Agents { .. })));
    for (at, entry) in entries.iter().enumerate() {
        // The tree starts again after anything that is not a call; one call alone needs no tree.
        let before = at > 0 && is_call(entries.get(at - 1));
        let after = is_call(entries.get(at + 1));
        if !out.is_empty() && !(before && is_call(Some(entry))) && out.last().is_some_and(|row| !row.cells.is_empty()) { out.push(Visible::default()); }
        let tree = |first: bool, last: bool| match (first, last) { (true, true) => (" ", " "), (true, false) => ("┌", "│"), (false, false) => ("├", "│"), (false, true) => ("└", " ") };
        match entry {
            Entry::Explored { id, calls } => {
                let open = ctx.open.contains(id);
                let (branch, rail) = tree(!before, !after && !open);
                call_rows(&mut out, id, &explored_head(calls, ctx.items, open), Vec::new(), branch, rail, ctx);
                if open { for (index, call) in calls.iter().enumerate() {
                    let (branch, rail) = tree(false, !after && index + 1 == calls.len());
                    tool_rows(&mut out, call, branch, rail, ctx);
                } }
            }
            Entry::One(step) => {
                let (branch, rail) = tree(!before, !after);
                step_rows(&mut out, step, branch, rail, ctx, width);
            }
        }
    }
    // The run has no row of its own while it is open; its first row's mark column answers for it.
    if let Some(first) = out.first_mut() { first.run = Some(process.id.clone()); }
    out
}

/// A folded run is one row: how long, how much, what went wrong and why.
fn folded(process: &Process, ctx: &Ctx) -> Visible {
    let label = process.label.replacen("Worked for ", "Worked ", 1);
    let mut cells = vec![span(&label, Role::Text)];
    for fact in tally(process, ctx.items).facts() { cells.push(span(" · ", Role::Muted)); cells.extend(fact_cells(&fact)); }
    // What a script's own call said beats the script's report that something in it went wrong.
    let child = |item: &ToolItem| script_calls(item).iter().filter(|call| child_state(call) == State::Failed).find_map(|call| call.get("error").and_then(Value::as_str).map(str::to_owned));
    let why = process.tools().find_map(|call| {
        let item = ctx.items.get(call.id.as_str()).copied();
        item.and_then(child).or_else(|| (state_of(call, item) == State::Failed).then(|| crate::turn_body::reason(call, item).into_iter().next()).flatten())
    });
    if let Some(why) = why { cells.push(span(&format!(" · {}", one_line(&why)), Role::Muted)); }
    Visible { cells: worded_row(ctx.icons.mark(Mark::Closed), Role::Muted, fit(&cells, ctx.width)), process: Some(process.id.clone()), ..Default::default() }
}

fn tool_rows(out: &mut Vec<Visible>, call: &ToolCall, branch: &str, rail: &str, ctx: &Ctx) {
    let item = ctx.items.get(call.id.as_str()).copied();
    call_rows(out, &call.id, &head(call, item), crate::turn_body::call(call, item, ctx.open.contains(&call.id), ctx), branch, rail, ctx);
}

fn step_rows(out: &mut Vec<Visible>, step: &Step, branch: &str, rail: &str, ctx: &Ctx, width: usize) {
    match step {
        Step::Tool(call) => tool_rows(out, call, branch, rail, ctx),
        Step::Agents { id, jobs, .. } => {
            let item = ctx.items.get(id.as_str()).copied();
            let info = runs_info(step, item);
            call_rows(out, id, &agents_head(&info, item), crate::turn_body::agents(&info, jobs, ctx.open.contains(id), ctx), branch, rail, ctx);
        }
        Step::Thought { id, text, took, streaming } => out.extend(thought_rows(id, text, took.as_deref(), *streaming, ctx)),
        Step::Reply { text, .. } | Step::Text { text, .. } => {
            let reply = matches!(step, Step::Reply { .. });
            let role = if reply { Role::Text } else { Role::Muted };
            out.extend(crate::markdown::linked_rows(text, width, role, ctx.links).into_iter().map(|line| prose(line, " ", Role::Muted)));
        }
        Step::Notice(notice) => {
            let packed = awui_view::fold::is_compaction_notice(notice);
            let (mark, role) = match notice.level.as_str() { "error" => (Mark::Failed, Role::Danger), "warning" => (Mark::Failed, Role::Warn), _ if packed => (Mark::Compaction, Role::Muted), _ => (Mark::Notice, Role::Muted) };
            let label = if packed { awui_view::fold::compaction_title(notice).to_string() } else { notice.title.clone().unwrap_or_else(|| notice.text.clone()) };
            let opens = notice.detail.is_some().then(|| notice.id.clone());
            for (at, line) in wrap(&[span(&label, role)], width).into_iter().enumerate() { out.push(Visible { cells: worded_row(if at == 0 { ctx.icons.mark(mark) } else { " " }, role, line), process: opens.clone(), ..Default::default() }); }
            if let Some(detail) = notice.detail.as_ref().filter(|_| ctx.open.contains(&notice.id)) {
                out.extend(crate::markdown::linked_rows(detail, width.saturating_sub(2), Role::Muted, ctx.links).into_iter().map(|line| Visible { process: opens.clone(), ..plain(worded_row(" ", Role::Muted, [vec![span("  ", Role::Muted)], line].concat())) }));
            }
        }
        Step::Waiting { text, .. } => out.extend(wrap(&[bold(text, Role::Warn)], width).into_iter().enumerate().map(|(at, line)| plain(worded_row(if at == 0 { ctx.icons.mark(Mark::Waiting) } else { " " }, Role::Warn, line)))),
        Step::Settled { text, approved, .. } => out.push(plain(worded_row(ctx.icons.mark(if *approved { Mark::TaskDone } else { Mark::TaskCancelled }), if *approved { Role::Ok } else { Role::Warn }, vec![span(&clip(text, width), Role::Muted)]))),
    }
}

fn plain(cells: Vec<Cell>) -> Visible { Visible { cells, ..Default::default() } }

/// One Markdown row at the text column. A row of code carries its face, so a block reads as one surface.
pub fn prose(line: Vec<Cell>, mark: &str, role: Role) -> Visible {
    if line.is_empty() && mark == " " { return Visible::default(); }
    let code = line.iter().any(|cell| cell.role.is_code());
    Visible { cells: worded_row(mark, role, line), face: code.then_some(Face::Code(3)), ..Default::default() }
}

/// A call's head and everything under it. Every row answers for the call, so a click anywhere opens it.
fn call_rows(out: &mut Vec<Visible>, id: &str, head: &Head, lines: Vec<Line>, branch: &str, rail: &str, ctx: &Ctx) {
    let room = ctx.width.saturating_sub(2).max(1);
    let lead = |branch: &str, mark: Cell| vec![span(" ", Role::Muted), span(branch, Role::Rail), span(" ", Role::Muted), mark, span(" ", Role::Muted)];
    out.push(Visible { cells: [lead(branch, head.sign(ctx.icons)), head.words(room, ctx.links)].concat(), process: Some(id.to_owned()), live: head.live.filter(|started| *started > 0 && room >= CLOCKED), ..Default::default() });
    for line in lines {
        let cells = [vec![span(" ", Role::Muted), span(rail, Role::Rail), span("   ", Role::Muted), span(line.lead, Role::Rail), span(" ", Role::Muted)], line.cells].concat();
        out.push(Visible { cells, process: Some(id.to_owned()), face: line.face, ..Default::default() });
    }
}

/// The records behind the drawn steps, by id.
pub fn records<'a>(items: impl Iterator<Item = &'a ChatItem>) -> HashMap<&'a str, &'a ToolItem> {
    items.filter_map(|item| match item { ChatItem::Tool(tool) => Some((tool.id.as_str(), tool)), _ => None }).collect()
}

/// Bold words then a quiet fact, for a block's heading inside the transcript.
pub fn heading(title: &str, fact: &str, width: usize) -> Vec<Cell> { worded_row(" ", Role::Muted, split(vec![bold(title, Role::Text)], fact, Role::Muted, width)) }

#[cfg(test)]
mod tests {
    use super::*;
    use awui_view::fold::fold;

    fn recorded(name: &str) -> Value { serde_json::from_str(&std::fs::read_to_string(format!("{}/../../tests/fixtures/chats/{name}.json", env!("CARGO_MANIFEST_DIR"))).unwrap()).unwrap() }
    fn drawn(value: &Value, open: &HashSet<String>, width: usize) -> Vec<Visible> {
        let folded = fold(value);
        folded.turns.iter().zip(&folded.source).flat_map(|(turn, raw)| {
            let items = records(raw.process.iter().chain(&raw.work_after));
            turn.process.iter().chain(&turn.work_after).flat_map(|run| process(run, &Ctx { open, width, items: &items, links: false, icons: Set::Unicode, thoughts: true, workspace: "" })).collect::<Vec<_>>()
        }).collect()
    }
    fn text(rows: &[Visible]) -> Vec<String> { rows.iter().map(|row| row.cells.iter().map(|cell| cell.text.as_str()).collect::<String>().trim_end().to_owned()).collect() }
    /// Every id a recorded chat could open.
    fn everything(value: &Value) -> HashSet<String> {
        fold(value).turns.iter().flat_map(|turn| turn.process.iter().chain(&turn.work_after)).flat_map(|run| arrange(run).into_iter().filter_map(|entry| match entry { Entry::Explored { id, .. } => Some(id), _ => None }).chain(run.steps.iter().filter_map(crate::app::step_id).map(str::to_owned)).collect::<Vec<_>>()).collect()
    }

    #[test]
    fn a_script_is_its_calls_and_never_a_bare_prompt() {
        let value = recorded("codemode");
        let closed = text(&drawn(&value, &HashSet::new(), 97));
        assert_eq!(closed[..6], [
            "   ● Script Find where the session list is sorted, then check its … · 4 calls · 1 failed · 1 stopped",
            "     ├ ● Search \"sortSessions\" in src",
            "     ├ ● Read src/web/session-order.ts",
            "     ├ ! Read tests/unit/session-order.test.ts · failed",
            "     │   └ ENOENT: no such file or directory, open 'tests/unit/session-order.test.ts'",
            "     └ – Run $ npx vitest run tests/unit/session-order.test.ts · stopped                        1.2s",
        ], "{closed:#?}");
        let open = text(&drawn(&value, &everything(&value), 97)).join("\n");
        for part in ["Console", "matches: 1", "Returned 1 of 2", "lines  1", "Source", "const hits = await tools.grep"] { assert!(open.contains(part), "{part}: {open}"); }
        assert!(!open.contains("console_output") && !open.contains("{\""), "never the raw record: {open}");
    }

    #[test]
    fn no_recorded_chat_outgrows_its_width_closed_or_open() {
        for file in std::fs::read_dir(format!("{}/../../tests/fixtures/chats", env!("CARGO_MANIFEST_DIR"))).unwrap() {
            let name = file.unwrap().path().file_stem().unwrap().to_string_lossy().into_owned();
            let value = recorded(&name);
            for open in [HashSet::new(), everything(&value)] {
                for width in [24, 57, 97] {
                    for line in text(&drawn(&value, &open, width)) { assert!(cell_width(&line) <= width + 3, "{name} at {width}: {line:?}"); }
                }
            }
        }
    }

    #[test]
    fn five_looks_in_a_row_are_one_entry_and_open_to_their_own_rows() {
        let value = recorded("manycalls");
        let closed = text(&drawn(&value, &HashSet::new(), 97));
        assert_eq!(closed[0], "   ● Explored src · 12 reads");
        let id = drawn(&value, &HashSet::new(), 97)[0].process.clone().unwrap();
        let open = text(&drawn(&value, &HashSet::from([id]), 97));
        assert!(open[0].starts_with(" ┌ ▾ Explored src") && open[1].starts_with(" ├ ● Read src/") && open[12].starts_with(" └ ● Read src/"), "{open:#?}");
    }

    #[test]
    fn a_thought_previews_whole_when_short_and_answers_for_itself() {
        let long = (1..=12).map(|at| format!("line {at}")).collect::<Vec<_>>().join("\n\n");
        let chat = |text: &str| serde_json::json!({"status":"idle","items":[{"kind":"user","id":"u","text":"go","at":1},{"kind":"assistant","id":"a","text":"done","thinking":text,"streaming":false,"at":2,"endedAt":3}]});
        let shown = |value: &Value, open: &HashSet<String>| text(&drawn(value, open, 60));
        let short = shown(&chat("one\n\ntwo"), &HashSet::new());
        assert!(short[0].starts_with(" ◇ Thought") && short.contains(&"   two".into()) && !short.join("").contains("lines"), "{short:#?}");
        let rows = drawn(&chat(&long), &HashSet::new(), 60);
        assert!(rows.iter().flat_map(|row| &row.cells).filter(|cell| !cell.text.trim().is_empty()).all(|cell| cell.role == Role::Thought && !cell.bold));
        let id = rows[0].process.clone().unwrap();
        assert!(text(&rows).last().is_some_and(|line| line.starts_with("   … +")), "{:#?}", text(&rows));
        assert!(shown(&chat(&long), &HashSet::from([id.clone()])).contains(&"   line 12".into()));
        assert_eq!(shown(&chat(&long), &HashSet::from([crate::app::shut(&id)])), [" ◇ Thought · hidden"]);
    }

    #[test]
    fn a_leading_comment_titles_a_command_but_a_shebang_does_not() {
        assert_eq!(commented("# Build the web bundle\nnpm run build"), Some(("Build the web bundle".into(), "npm run build".into())));
        assert_eq!(commented("#!/bin/sh\nnpm run build"), None);
        assert_eq!(commented("# only a note"), None);
        assert_eq!(first_command("npm ci\nnpm test"), "npm ci …");
    }

    #[test]
    fn a_narrow_head_keeps_its_file_name_and_its_failure() {
        let mut head = Head::new(Mark::Read, State::Failed, "Read", "crates/awui-tui/src/turn_cards.rs");
        head.path = true;
        head.fact("lines 1–20", false);
        head.fact("failed", true);
        let line = |width| head.words(width, false).iter().map(|cell| cell.text.as_str()).collect::<String>();
        assert_eq!(line(80), "Read crates/awui-tui/src/turn_cards.rs · lines 1–20 · failed");
        assert_eq!(line(32), "Read …src/turn_cards.rs · failed");
    }
}
