//! What stands under a call's head. Closed, a short preview: a command's last lines, an edit's first changes, a
//! script's calls, a failure's reason. Open, everything the record has, in labelled sections. A row here starts
//! with one lead cell in column 6 (`└` before a body, a branch before a child) and its text in column 8.
use std::collections::HashSet;
use awui_view::eval_output::{EvalPiece, eval_output};
use awui_view::highlight::{highlight_lines, language_of};
use awui_view::json_tree::{JsonKind, flatten_json, parse_json_container};
use awui_view::model::{BackgroundJob, DiffKind, DiffRow, JobStatus, Kind, ToolCall};
use awui_view::output_facts::{strip_ansi, test_failure_line, tool_args, tool_facts};
use awui_view::script_output::{dropped_note, script_output_parts};
use awui_view::subagent_words::{RunView, RunsInfo, first_line, meta};
use awui_view::todo_entries::{TodoEntry, todo_entries};
use awui_view::tool_row::{call_time, echoes_diff, error_line, is_script_call, script_call_sentence, script_source};
use awui_view::turns::ToolItem;
use serde_json::Value;
use crate::diff_words;
use crate::icons::Mark;
use crate::markdown::code_role;
use crate::text::{Cell, bold, fit, span, wrap_indented};
use crate::theme::Role;
use crate::transcript::Face;
use crate::turn_cards::{Ctx, Head, State, child_state, commented, dropped_calls, fact_cells, one_line, raw_command, run_state, script_calls, script_language, state_of, worded};

pub struct Line { pub lead: &'static str, pub cells: Vec<Cell>, pub face: Option<Face> }
/// A body row before it has a place: its cells, and the face of a changed line.
type Row = (Vec<Cell>, Option<DiffKind>);

/// How much a closed call shows of each thing. One row more is drawn rather than counted.
const TAIL: usize = 3;
const CHANGES: usize = 8;
const FAILURES: usize = 3;
const TASKS: usize = 5;
const CHILDREN: usize = 6;
const RUNS: usize = 4;
/// An argument or a result as a tree stops here; the output itself is bounded by the server.
const TREE: usize = 200;

fn shown(total: usize, cap: usize) -> usize { if total <= cap.saturating_add(1) { total } else { cap } }
fn quiet(text: &str) -> Row { (vec![span(text, Role::Muted)], None) }
fn face(kind: Option<DiffKind>, from: u16) -> Option<Face> { match kind { Some(DiffKind::Add) => Some(Face::Added(from)), Some(DiffKind::Remove) => Some(Face::Removed(from)), _ => None } }

/// Output as a screen would have left it: no escapes, and only what a redrawn line ended on.
fn clean(text: &str) -> Vec<String> {
    let text = strip_ansi(text);
    let mut lines = text.split('\n').map(|line| line.trim_end_matches('\r').rsplit('\r').next().unwrap_or("").trim_end().to_owned()).collect::<Vec<_>>();
    while lines.last().is_some_and(String::is_empty) { lines.pop(); }
    let from = lines.iter().position(|line| !line.is_empty()).unwrap_or(lines.len());
    lines.split_off(from)
}
fn wrapped(lines: &[String], role: Role, room: usize) -> Vec<Row> { lines.iter().flat_map(|line| wrap_indented(&[span(line, role)], room, 0)).map(|cells| (cells, None)).collect() }
fn coloured(text: &str, language: Option<&str>) -> Vec<Vec<Cell>> { highlight_lines(text, language).into_iter().map(|line| line.into_iter().map(|token| span(&token.text, code_role(token.kind))).collect()).collect() }
fn source(text: &str, language: Option<&str>, room: usize) -> Vec<Row> { coloured(text.trim_matches('\n'), language).iter().flat_map(|line| wrap_indented(line, room, 2)).map(|cells| (cells, None)).collect() }

/// A plan call's checklist.
pub fn tasks(item: Option<&ToolItem>) -> Option<Vec<TodoEntry>> { todo_entries(Some(&tool_args(&item?.args))).filter(|tasks| !tasks.is_empty()) }

/// Why a call failed: the line that says so, and up to two after it.
pub fn reason(call: &ToolCall, item: Option<&ToolItem>) -> Vec<String> {
    let output = item.map(|item| item.output.as_str()).filter(|output| !output.trim().is_empty()).unwrap_or(if call.error.is_empty() { &call.output } else { &call.error });
    let said = item.map(tool_facts).and_then(|facts| facts.error).or_else(|| error_line(&strip_ansi(output)));
    let lines = clean(output);
    let Some(said) = said else { return lines.into_iter().rfind(|line| !line.trim().is_empty()).into_iter().collect() };
    let key = said.trim_end_matches('…').trim();
    match lines.iter().position(|line| line.trim_start().starts_with(key)) {
        Some(at) => lines[at..].iter().take_while(|line| !line.trim().is_empty()).take(3).enumerate().map(|(index, line)| if index == 0 { line.trim().to_owned() } else { line.clone() }).collect(),
        None => vec![said],
    }
}
fn reasons(lines: Vec<String>) -> Vec<Row> { lines.iter().enumerate().map(|(at, line)| (vec![span(line, if at == 0 { Role::Danger } else { Role::Muted })], None)).collect() }

/// A failed test run by name: each failure and the line that explains it.
fn failures(output: &str) -> Vec<Row> {
    let lines = clean(output);
    let named = |mark: &str| lines.iter().enumerate().filter(|(_, line)| test_failure_line(line) && line.trim_start().starts_with(mark)).map(|(at, _)| at).collect::<Vec<_>>();
    let found = Some(named("FAIL")).filter(|found| !found.is_empty()).unwrap_or_else(|| named("×"));
    let show = shown(found.len(), FAILURES);
    let mut rows = Vec::new();
    for &at in &found[..show] {
        rows.push((vec![span(lines[at].trim().trim_start_matches("FAIL").trim_start_matches('×').trim(), Role::Danger)], None));
        if let Some(why) = lines.get(at + 1).filter(|line| !line.trim().is_empty() && !test_failure_line(line)) { rows.push(quiet(why.trim())); }
    }
    if found.len() > show { rows.push(quiet(&format!("… +{} failures", found.len() - show))); }
    rows
}

fn tail(output: &str, truncated: bool) -> Vec<Row> {
    let lines = clean(output);
    let from = lines.len() - shown(lines.len(), TAIL);
    // The server keeps an output's head and tail, so a count of what is missing would be a guess.
    let above = (from > 0).then(|| quiet(&if truncated { "… earlier lines".to_owned() } else { format!("… +{from} earlier lines") }));
    above.into_iter().chain(lines[from..].iter().map(|line| quiet(line))).collect()
}

fn task_rows(tasks: &[TodoEntry], cap: usize, room: usize, ctx: &Ctx) -> Vec<Row> {
    let show = shown(tasks.len(), cap);
    let mut rows = Vec::new();
    let mut phase = None;
    for task in &tasks[..show] {
        if cap == usize::MAX && task.phase != phase { phase = task.phase.clone(); if let Some(phase) = &phase { rows.push((vec![bold(phase, Role::Muted)], None)); } }
        let (mark, hue, words) = match task.status.as_str() { "done" => (Mark::TaskDone, Role::Ok, Role::Muted), "active" => (Mark::TaskActive, Role::Accent, Role::Text), "cancelled" => (Mark::TaskCancelled, Role::Muted, Role::Muted), _ => (Mark::TaskPending, Role::Muted, Role::Text) };
        let cells = [span(ctx.icons.mark(mark), hue), span(" ", Role::Muted), span(&task.text, words)];
        if cap == usize::MAX { rows.extend(wrap_indented(&cells, room, 2).into_iter().map(|cells| (cells, None))); } else { rows.push((cells.to_vec(), None)); }
    }
    if tasks.len() > show { rows.push(quiet(&format!("… +{} tasks", tasks.len() - show))); }
    rows
}

/// A closed call's rows under its head: `└` before the first, each on one line.
fn preview(rows: Vec<Row>, room: usize) -> Vec<Line> {
    rows.into_iter().enumerate().map(|(at, (cells, kind))| Line { lead: if at == 0 { "└" } else { " " }, cells: fit(&cells, room), face: face(kind, 7) }).collect()
}

/// One of a call's own calls or runs.
struct Child { head: Head, why: Option<String>, body: Vec<Row> }

fn script_child(call: &Value, ctx: &Ctx) -> Child {
    let said = script_call_sentence(call, ctx.workspace);
    let state = child_state(call);
    let word = |key: &str| call.get(key).and_then(Value::as_str).unwrap_or("");
    let mut head = if call.get("step").and_then(Value::as_bool) == Some(true) { Head::new(Mark::Script, state, "Step", &one_line(&said.target)) } else {
        let kind = match word("category") { _ if word("name").starts_with("mcp__") => Kind::Mcp, "read" => Kind::Read, "edit" => Kind::Edit, "write" => Kind::Write, "command" => Kind::Command, "search" => Kind::Search, "web" => Kind::Web, "agent" => Kind::Agent, "plan" | "todo" => Kind::Plan, _ => Kind::Other };
        worded(kind, state, word("name"), (&said.verb, &said.target, said.rest.as_deref().unwrap_or("")), &tool_args(word("args")))
    };
    match state { State::Failed => head.fact("failed", true), State::Stopped => head.fact("stopped", true), _ => {} }
    head.time = call.get("durationMs").and_then(Value::as_f64).filter(|ms| *ms >= 1000.0 && state != State::Running).map(call_time);
    Child { head, why: said.error.filter(|_| state == State::Failed), body: Vec::new() }
}

/// Which children a closed call shows: the ones that failed, run or stopped keep their places, the rest fill up.
fn picked(states: &[State], cap: usize) -> Vec<usize> {
    if states.len() <= cap.saturating_add(1) { return (0..states.len()).collect(); }
    let rank = |state: State| match state { State::Failed => 0, State::Running => 1, State::Stopped => 2, _ => 3 };
    let mut order = (0..states.len()).collect::<Vec<_>>();
    order.sort_by_key(|at| rank(states[*at]));
    order.truncate(cap);
    order.sort_unstable();
    order
}

/// The nested tree: a branch per child, then its reason or what it said. `noun` counts the ones left out.
fn children(all: Vec<Child>, cap: Option<usize>, noun: &str, ctx: &Ctx) -> Vec<Line> {
    let room = ctx.width.saturating_sub(6).max(1);
    let states = all.iter().map(|child| child.head.state).collect::<Vec<_>>();
    let keep = cap.map_or_else(|| (0..all.len()).collect(), |cap| picked(&states, cap));
    let hidden = all.len() - keep.len();
    let failed = states.iter().enumerate().filter(|(at, state)| **state == State::Failed && !keep.contains(at)).count();
    let mut out = Vec::new();
    let last = keep.last().copied();
    for (at, child) in all.into_iter().enumerate().filter(|(at, _)| keep.contains(at)) {
        let end = Some(at) == last && hidden == 0;
        let rail = if end { " " } else { "│" };
        out.push(Line { lead: if end { "└" } else { "├" }, cells: [vec![child.head.sign(ctx.icons), span(" ", Role::Muted)], child.head.words(room, ctx.links)].concat(), face: None });
        let why = child.why.map(|why| (vec![span(&one_line(&why), Role::Text)], None));
        out.extend(why.into_iter().chain(child.body).enumerate().map(|(index, (cells, _))| Line { lead: rail, cells: [vec![span(if index == 0 { "  └ " } else { "    " }, Role::Rail)], fit(&cells, room.saturating_sub(2))].concat(), face: None }));
    }
    if hidden > 0 { out.push(Line { lead: "└", cells: vec![span(&format!("… +{hidden} {noun}{}", if failed > 0 { format!(" · {failed} failed") } else { String::new() }), Role::Muted)], face: None }); }
    out
}

/// What an open call says about itself, one labelled part after another.
#[derive(Default)]
struct Sections(Vec<(String, Vec<Row>)>);
impl Sections {
    fn add(&mut self, label: &str, rows: Vec<Row>) { if !rows.is_empty() { self.0.push((label.into(), rows)); } }
    /// One part alone needs no label. Text rows were made for the labelled column, so nothing outgrows the row.
    fn lines(self, alone: bool) -> Vec<Line> {
        let bare = alone && self.0.len() == 1;
        let mut out = Vec::new();
        for (label, rows) in self.0 {
            if !bare { out.push(Line { lead: " ", cells: vec![bold(&label, Role::Muted)], face: None }); }
            out.extend(rows.into_iter().map(|(cells, kind)| Line { lead: " ", face: face(kind, if bare { 7 } else { 9 }), cells: if bare || cells.is_empty() { cells } else { [vec![span("  ", Role::Muted)], cells].concat() } }));
        }
        if alone && let Some(first) = out.first_mut() { first.lead = "└"; }
        out
    }
}

/// A JSON value as an indented list, its folded levels opened.
fn tree(value: &Value, room: usize) -> Vec<Row> {
    let mut toggled = HashSet::new();
    let mut rows = flatten_json(value, &toggled, &HashSet::new()).rows;
    while rows.len() <= TREE {
        let folded = rows.iter().filter(|row| row.foldable && !row.open).map(|row| row.path.clone()).collect::<Vec<_>>();
        if folded.is_empty() { break; }
        toggled.extend(folded);
        rows = flatten_json(value, &toggled, &HashSet::new()).rows;
    }
    let left = rows.len().saturating_sub(TREE + 1);
    let mut out = rows.into_iter().skip(1).take(TREE).flat_map(|row| {
        let role = match row.kind { JsonKind::Object | JsonKind::Array => Role::Muted, JsonKind::String => Role::CodeString, _ => Role::CodeNumber };
        let indent = (row.depth.saturating_sub(1) * 2).min(room / 2);
        wrap_indented(&[span(&" ".repeat(indent), Role::Muted), span(row.key.as_deref().unwrap_or(""), Role::CodeType), span("  ", Role::Muted), span(&format!("{}{}", row.preview, if row.more { "…" } else { "" }), role)], room, indent + 2)
    }).map(|cells| (cells, None)).collect::<Vec<_>>();
    if left > 0 { out.push(quiet(&format!("… +{left} rows"))); }
    out
}
fn said(text: &str, room: usize) -> Vec<Row> { match parse_json_container(text) { Some(value) => tree(&value, room), None => wrapped(&clean(text), Role::Text, room) } }

/// A file's lines with their numbers, the ones the tool printed or the ones its range implies.
fn excerpt(output: &str, path: &str, from: usize, room: usize) -> Vec<Row> {
    fn numbered(line: &str) -> Option<(&str, &str)> {
        let line = line.trim_start();
        let end = line.bytes().take_while(u8::is_ascii_digit).count();
        let rest = line[end..].strip_prefix(['\t', '→', '|', ':'])?;
        (end > 0).then_some((&line[..end], rest))
    }
    let text = strip_ansi(output);
    let lines = text.trim_matches('\n').split('\n').map(|line| line.trim_end_matches('\r')).collect::<Vec<_>>();
    let own = lines.first().is_some_and(|line| numbered(line).is_some());
    let parts = lines.iter().enumerate().map(|(at, line)| if own { numbered(line).map_or((String::new(), *line), |(number, rest)| (number.to_owned(), rest)) } else { ((from + at).to_string(), *line) }).collect::<Vec<_>>();
    let field = parts.iter().map(|(number, _)| number.len()).max().unwrap_or(1).max(3);
    let code = coloured(&parts.iter().map(|(_, line)| *line).collect::<Vec<_>>().join("\n"), language_of(path));
    parts.iter().zip(code).flat_map(|((number, _), cells)| wrap_indented(&[vec![span(&format!("{number:>field$}  "), Role::Muted)], cells].concat(), room, field + 2)).map(|cells| (cells, None)).collect()
}

fn job_rows(jobs: &[BackgroundJob], room: usize) -> Vec<Row> {
    jobs.iter().flat_map(|job| {
        let state = match job.status { JobStatus::Running => "running", JobStatus::Done => "done", JobStatus::Failed => "failed", JobStatus::Stopped => "stopped" };
        let mut rows = vec![(fit(&[vec![span(&one_line(job.title.as_deref().unwrap_or(&job.label)), Role::Text), span(" · ", Role::Muted)], fact_cells(state)].concat(), room), None)];
        rows.extend(job.output.as_deref().map(|output| tail(output, true)).unwrap_or_default().into_iter().map(|(cells, _)| (fit(&cells, room), None)));
        rows
    }).collect()
}

fn script_sections(sections: &mut Sections, call: &ToolCall, item: &ToolItem, room: usize) {
    let failed = state_of(call, Some(item)) == State::Failed;
    if item.name == "eval" {
        let views = item.extra.get("script").and_then(|script| script.get("views")).and_then(Value::as_array).map_or(&[][..], Vec::as_slice);
        let output = eval_output(&item.output, views, failed);
        let mut rows = Vec::new();
        for piece in output.printed {
            match piece {
                EvalPiece::Text { text } => rows.extend(said(&text, room)),
                EvalPiece::Json { json } => rows.extend(said(&json, room)),
                EvalPiece::Files { files } => rows.extend(files.into_iter().map(|file| (fit(&[vec![span(&file.path, Role::Text), span(" ", Role::Muted)], fact_cells(&format!("+{} −{}", file.added, file.removed)), vec![span(&file.note.map_or_else(String::new, |note| format!(" · {note}")), Role::Muted)]].concat(), room), None))),
                EvalPiece::Diff { path, added, removed, note, lines } => {
                    rows.push((fit(&[vec![bold(&path, Role::Text), span(" ", Role::Muted)], fact_cells(&format!("+{added} −{removed}")), vec![span(&note.map_or_else(String::new, |note| format!(" · {note}")), Role::Muted)]].concat(), room), None));
                    let lines = lines.into_iter().map(|line| {
                        use awui_view::unified_diff::DiffKind as Wire;
                        let kind = match line.kind { Wire::Add => DiffKind::Add, Wire::Del => DiffKind::Remove, Wire::Ctx => DiffKind::Context, Wire::Hunk | Wire::Gap => DiffKind::Hunk };
                        let at = line.line.unwrap_or(0) as u32;
                        DiffRow { kind, old: at, new: at, text: line.text }
                    }).collect::<Vec<_>>();
                    rows.extend(diff_words::rows(&lines, room, language_of(&path)).into_iter().map(|(kind, cells)| (cells, Some(kind))));
                }
            }
        }
        sections.add("Output", rows);
        if let Some(error) = output.error { sections.add("Error", wrapped(&clean(&error), Role::Danger, room)); }
    } else {
        let parts = script_output_parts(&item.output);
        sections.add("Console", wrapped(&clean(&parts.console), Role::Text, room));
        if let Some(error) = parts.error { sections.add("Error", wrapped(&clean(&error), Role::Danger, room)); }
        let count = parts.results.len();
        for (at, result) in parts.results.iter().enumerate() { sections.add(&if count == 1 { "Returned".into() } else { format!("Returned {} of {count}", at + 1) }, said(result, room)); }
    }
    sections.add("Source", source(&script_source(item), Some(script_language(item).filter(|language| highlightable(language)).unwrap_or("js")), room));
}
fn highlightable(language: &str) -> bool { matches!(language, "js" | "py" | "sh" | "rb" | "lua") }

/// A call's rows under its head.
pub fn call(call: &ToolCall, item: Option<&ToolItem>, open: bool, ctx: &Ctx) -> Vec<Line> {
    let script = item.filter(|item| call.kind == Kind::Script || is_script_call(item));
    let state = state_of(call, item);
    let failed = state == State::Failed;
    let kids = script.map(|item| children(script_calls(item).iter().map(|call| script_child(call, ctx)).collect(), (!open).then_some(CHILDREN), "calls", ctx)).unwrap_or_default();
    let dropped = script.map(dropped_calls).filter(|dropped| *dropped > 0 && !kids.is_empty()).map(|dropped| Line { lead: "├", cells: vec![span(&dropped_note(dropped), Role::Muted)], face: None });
    let kids = dropped.into_iter().chain(kids).collect::<Vec<_>>();
    let output = item.map_or(call.output.as_str(), |item| item.output.as_str());
    let args = item.map(|item| tool_args(&item.args)).unwrap_or_default();
    let path = item.and_then(|item| item.paths.first()).unwrap_or(&call.target);
    let language = language_of(path);
    if !open {
        let room = ctx.width.saturating_sub(4).max(1);
        let truncated = item.is_some_and(|item| item.truncated);
        let mut rows = Vec::new();
        match call.kind {
            _ if script.is_some() => if kids.is_empty() && !failed {
                let parts = script_output_parts(output);
                rows = tail(&[vec![parts.console], parts.results].concat().join("\n"), truncated);
            },
            Kind::Command | Kind::Test => {
                if let Some((_, line)) = raw_command(&args).and_then(commented) { rows.push(([vec![span("$ ", Role::Muted)], coloured(&line, Some("sh")).into_iter().next().unwrap_or_default()].concat(), None)); }
                let facts = item.map(tool_facts).unwrap_or_default().facts;
                if !failed && call.kind == Kind::Command {
                    if facts.is_empty() || state == State::Running { rows.extend(tail(output, truncated)); } else { rows.push((facts.iter().enumerate().flat_map(|(at, fact)| [vec![span(if at > 0 { " · " } else { "" }, Role::Muted)], fact_cells(fact)].concat()).collect(), None)); }
                } else if state == State::Running { rows.extend(tail(output, truncated)); }
            }
            Kind::Edit | Kind::Write if !failed => {
                let (lines, left) = diff_words::preview(&call.diff, room, CHANGES, language);
                rows = lines.into_iter().map(|(kind, cells)| (cells, Some(kind))).collect();
                if left > 0 { rows.push(quiet(&format!("… +{left} changes"))); }
            }
            Kind::Plan if !failed => rows = tasks(item).map(|tasks| task_rows(&tasks, TASKS, room, ctx)).unwrap_or_default(),
            _ => {}
        }
        if failed {
            let named = if matches!(call.kind, Kind::Test | Kind::Command) { failures(output) } else { Vec::new() };
            rows.extend(if named.is_empty() { reasons(reason(call, item)) } else { named });
        }
        // A script's own failure follows its calls; one of theirs already stands under the call it stopped.
        if !kids.is_empty() && item.is_some_and(|item| script_calls(item).iter().any(|call| child_state(call) == State::Failed)) { rows.clear(); }
        return kids.into_iter().chain(preview(rows, room)).collect();
    }
    let room = ctx.width.saturating_sub(6).max(1);
    let mut sections = Sections::default();
    if let Some(item) = script { script_sections(&mut sections, call, item, room); }
    else {
        let told = |sections: &mut Sections| if failed { sections.add("Error", wrapped(&clean(if output.trim().is_empty() { &call.error } else { output }), Role::Danger, room)); };
        match call.kind {
            Kind::Command | Kind::Test => {
                if let Some(command) = raw_command(&args).filter(|command| command.trim().contains('\n') || crate::text::width(command) + 8 > ctx.width) { sections.add("Command", source(command, Some("sh"), room)); }
                sections.add("Output", wrapped(&clean(output), Role::Text, room));
                if output.trim().is_empty() { told(&mut sections); }
            }
            Kind::Edit | Kind::Write if !call.diff.is_empty() => {
                let count = |kind: DiffKind| call.diff.iter().filter(|row| row.kind == kind).count() as f64;
                sections.add("Diff", diff_words::rows(&call.diff, room, language).into_iter().map(|(kind, cells)| (cells, Some(kind))).collect());
                if failed { told(&mut sections); } else if !echoes_diff(Some(output), count(DiffKind::Add), count(DiffKind::Remove)) { sections.add("Output", said(output, room)); }
            }
            Kind::Read if !failed => {
                let from = ["offset", "start_line", "line", "start"].iter().find_map(|key| args.get(*key).and_then(Value::as_u64)).unwrap_or(1).max(1) as usize;
                if !output.trim().is_empty() { sections.add("File", excerpt(output, path, from, room)); }
            }
            Kind::Plan if tasks(item).is_some() => { sections.add("Tasks", task_rows(&tasks(item).unwrap_or_default(), usize::MAX, room, ctx)); told(&mut sections); }
            Kind::Read | Kind::Search => if failed { told(&mut sections) } else { sections.add("Output", said(output, room)) },
            _ => {
                if !args.is_empty() { sections.add("Arguments", tree(&Value::Object(args), room)); }
                if failed { told(&mut sections); } else { sections.add("Result", said(output, room)); }
            }
        }
    }
    sections.add("Jobs", job_rows(&call.jobs, room));
    let alone = kids.is_empty();
    kids.into_iter().chain(sections.lines(alone)).collect()
}

/// A delegation's rows: one run speaks for itself, several stand under it as children.
pub fn agents(info: &RunsInfo, jobs: &[BackgroundJob], open: bool, ctx: &Ctx) -> Vec<Line> {
    let latest = |run: &RunView| run.activity.last().map(|line| one_line(line)).filter(|line| !line.is_empty() && matches!(run_state(run.status), State::Running));
    let why = |run: &RunView| run.error.as_deref().map(first_line).filter(|why| !why.is_empty());
    if let [run] = info.runs.as_slice() {
        if !open { return preview(why(run).map(|why| (vec![span(&why, Role::Danger)], None)).or_else(|| latest(run).map(|line| quiet(&line))).into_iter().collect(), ctx.width.saturating_sub(4).max(1)); }
        let room = ctx.width.saturating_sub(6).max(1);
        let mut sections = Sections::default();
        sections.add("Task", wrapped(&clean(&run.task), Role::Text, room));
        sections.add("Run", vec![quiet(&run.model.iter().cloned().chain(meta(run)).collect::<Vec<_>>().join(" · "))].into_iter().filter(|(cells, _)| cells.iter().any(|cell| !cell.text.is_empty())).collect());
        sections.add("Activity", wrapped(&run.activity.iter().map(|line| one_line(line)).collect::<Vec<_>>(), Role::Muted, room));
        if let Some(output) = &run.output { sections.add("Answer", crate::markdown::linked_rows(output, room, Role::Text, ctx.links).into_iter().map(|cells| (cells, None)).collect()); }
        if let Some(error) = &run.error { sections.add("Error", wrapped(&clean(error), Role::Danger, room)); }
        sections.add("Jobs", job_rows(jobs, room));
        return sections.lines(true);
    }
    let all = info.runs.iter().map(|run| {
        let state = run_state(run.status);
        let mut head = Head::new(Mark::Agent, state, &run.agent, "");
        head.fact(first_line(&run.task), false);
        match state { State::Failed => head.fact("failed", true), State::Stopped => head.fact("stopped", true), _ => {} }
        head.time = run.duration_ms.filter(|ms| *ms >= 1000.0 && !matches!(state, State::Running | State::Queued)).map(awui_view::words::format_duration);
        let mut body = Vec::new();
        if open {
            let room = ctx.width.saturating_sub(8).max(1);
            let facts = run.model.iter().cloned().chain(meta(run)).collect::<Vec<_>>().join(" · ");
            if !facts.is_empty() { body.push(quiet(&facts)); }
            if let Some(line) = latest(run) { body.push(quiet(&line)); }
            if let Some(output) = &run.output { body.extend(crate::markdown::linked_rows(output, room, Role::Text, ctx.links).into_iter().map(|cells| (cells, None))); }
        }
        Child { head, why: why(run), body }
    }).collect();
    let mut sections = Sections::default();
    if open { sections.add("Jobs", job_rows(jobs, ctx.width.saturating_sub(6).max(1))); }
    children(all, (!open).then_some(RUNS), "agents", ctx).into_iter().chain(sections.lines(false)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(rows: &[Row]) -> Vec<String> { rows.iter().map(|(cells, _)| cells.iter().map(|cell| cell.text.as_str()).collect()).collect() }

    #[test]
    fn output_reads_as_the_screen_left_it() {
        assert_eq!(clean("\n\u{1b}[32mok\u{1b}[0m\r\n 10%\r 50%\rdone\n\n"), ["ok", "done"]);
        assert_eq!(text(&tail("1\n2\n3\n4", false)), ["1", "2", "3", "4"], "one row more is drawn, not counted");
        assert_eq!(text(&tail("1\n2\n3\n4\n5", false)), ["… +2 earlier lines", "3", "4", "5"]);
        assert_eq!(text(&tail("1\n2\n3\n4\n5", true))[0], "… earlier lines");
    }

    #[test]
    fn a_failed_run_names_its_tests_and_their_reason() {
        let output = "FAIL  a.test.ts > one\nAssertionError: no\n\nFAIL  b.test.ts > two\nFAIL  c > three\nFAIL  d > four\nFAIL  e > five\n × noise";
        assert_eq!(text(&failures(output)), ["a.test.ts > one", "AssertionError: no", "b.test.ts > two", "c > three", "… +2 failures"]);
    }

    #[test]
    fn a_capped_list_keeps_what_failed_or_still_runs() {
        let states = [State::Done, State::Done, State::Done, State::Done, State::Done, State::Running, State::Done, State::Failed, State::Done];
        assert_eq!(picked(&states, 6), [0, 1, 2, 3, 5, 7]);
        assert_eq!(picked(&states[..7], 6).len(), 7);
    }

    #[test]
    fn a_file_keeps_the_numbers_it_came_with() {
        assert_eq!(text(&excerpt("   9\tlet a = 1;\n  10\tlet b = 2;", "a.rs", 1, 40)), ["  9  let a = 1;", " 10  let b = 2;"]);
        assert_eq!(text(&excerpt("let a = 1;", "a.rs", 41, 40)), [" 41  let a = 1;"]);
    }

    #[test]
    fn a_tree_opens_every_level_and_stops_at_its_cap() {
        let deep = serde_json::json!({"a": {"b": {"c": [1, "two"]}}});
        assert_eq!(text(&tree(&deep, 40)), ["a  {1}", "  b  {1}", "    c  [2]", "      0  1", "      1  \"two\""]);
        let wide = serde_json::json!((0..TREE + 5).collect::<Vec<_>>());
        assert_eq!(text(&tree(&wide, 40)).last().map(String::as_str), Some("… +5 rows"));
    }
}
