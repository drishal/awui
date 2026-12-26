//! A run's work as rows, not cards: one line per call, its connector in the mark column, a short verb,
//! what it acted on, and one fact at the right edge. `awui-view` supplies every step and sentence.
use std::collections::{HashMap, HashSet};
use awui_view::model::{Kind, Process, Status, Step, ToolCall};
use awui_view::turns::{ChatItem, ToolItem};
use crate::icons::Set;
use crate::sheet::split;
use crate::text::{Cell, bold, clip, span, width as cell_width, wrap};
use crate::theme::Role;
use crate::transcript::Visible;

/// The verb's column with the space after it: subjects line up under one another.
const VERB: usize = 8;
/// The widest right-hand fact. The live clock fits it too, so a finished call never shifts its row.
pub const FACT: usize = 22;

pub fn verb(call: &ToolCall) -> &'static str {
    match call.kind {
        Kind::Read => "Read", Kind::Edit => "Edit", Kind::Write => "Write", Kind::Command | Kind::Script => "Run", Kind::Test => "Test",
        Kind::Search => "Search", Kind::Web => "Fetch", Kind::Agent => "Agent", Kind::Plan => "Plan", Kind::Mcp | Kind::Other => "Tool",
    }
}

/// `+7 −3` in the edit colours; every other fact stays quiet.
pub fn fact_cells(fact: &str) -> Vec<Cell> {
    fact.split_inclusive(' ').map(|word| {
        let role = match word.chars().next() { Some('+') => Role::Ok, Some('-' | '−') if word.trim().len() > 1 => Role::Danger, _ => Role::Muted };
        span(word, role)
    }).collect()
}

/// A path keeps its file name when it is too long; a command keeps its start.
fn shorten(text: &str, path: bool, room: usize) -> String {
    if !path || cell_width(text) <= room { return clip(text, room); }
    let mut tail = String::new();
    for character in text.chars().rev() {
        if cell_width(&tail) + 2 > room { break; }
        tail.insert(0, character);
    }
    format!("…{tail}")
}

/// The first line of a failure that says something.
fn reason(call: &ToolCall) -> Option<String> {
    (call.status == Status::Failed).then(|| call.error.lines().chain(call.output.lines().rev()).map(str::trim).find(|line| line.chars().any(char::is_alphanumeric)).map(str::to_owned)).flatten()
}

fn row(mark: &str, role: Role, body: Vec<Cell>) -> Vec<Cell> {
    let mut cells = vec![span(" ", Role::Muted), span(mark, role), span(" ", Role::Muted)];
    cells.extend(body);
    cells
}

/// A run's rows. `items` are the chat's own tool records, for the clocks the drawn step does not carry.
pub fn process(process: &Process, open: &HashSet<String>, width: usize, items: &HashMap<&str, &ToolItem>, links: bool, icons: Set) -> Vec<Visible> {
    let mut out = Vec::new();
    if !crate::app::run_open(open, &process.id) {
        let calls = process.tool_count();
        let failed = process.tools().filter(|call| call.status == Status::Failed).count();
        let mut words = vec![process.label.replacen("Worked for ", "Worked ", 1)];
        if calls > 0 { words.push(format!("{calls} {}", if calls == 1 { "call" } else { "calls" })); }
        if failed > 0 { words.push(format!("{failed} failed")); }
        out.push(Visible { cells: row("›", Role::Muted, split(vec![span(&words.join(" · "), Role::Muted)], "Enter open", Role::Muted, width)), process: Some(process.id.clone()), ..Default::default() });
        let mut told = HashSet::new();
        for why in process.tools().filter_map(reason) { if told.insert(why.clone()) { out.push(plain(row(" ", Role::Muted, vec![span(&clip(&format!("! {why}"), width), Role::Danger)]))); } }
        return out;
    }
    let steps = &process.steps;
    let call = |step: Option<&Step>| matches!(step, Some(Step::Tool(_) | Step::Agents { .. }));
    for (index, step) in steps.iter().enumerate() {
        let (before, after) = (index > 0 && call(steps.get(index - 1)), call(steps.get(index + 1)));
        // The tree starts again after anything that is not a call; one call alone needs no tree.
        let (branch, rail) = match (before, after) { (false, false) => (" ", " "), (_, true) => ("├", "│"), _ => ("└", " ") };
        match step {
            Step::Tool(call) => call_rows(&mut out, call, items.get(call.id.as_str()).copied(), open.contains(&call.id), width, branch, rail, links, icons),
            Step::Thought { id, text, took, streaming } => {
                let title = if *streaming { "Thinking".to_owned() } else { took.as_ref().map_or_else(|| "Thought".into(), |took| format!("Thought {took}")) };
                let shown = open.contains(id);
                out.push(Visible { cells: row("◇", Role::Thinking, split(vec![span(&title, Role::Thinking)], if shown { "C-t reasoning" } else { "" }, Role::Muted, width)), process: Some(id.clone()), ..Default::default() });
                if shown { for line in crate::markdown::linked_rows(text, width.saturating_sub(2), Role::Thinking, links) { out.push(plain(row(" ", Role::Muted, [vec![span("  ", Role::Muted)], line].concat()))); } }
            }
            Step::Reply { text, .. } | Step::Text { text, .. } => {
                let role = if matches!(step, Step::Reply { .. }) { Role::Text } else { Role::Muted };
                out.extend(crate::markdown::linked_rows(text, width, role, links).into_iter().map(|line| prose(line, " ", Role::Muted)));
            }
            Step::Agents { id, title, runs, .. } => {
                let done = runs.iter().filter(|run| run.done).count();
                let fact = if runs.len() > 1 { format!("{done} of {} done", runs.len()) } else { String::new() };
                out.push(Visible { cells: row(branch, Role::Muted, split(vec![span(&format!("{}{:<VERB$}", crate::icons::call(icons, Kind::Agent), "Agent"), Role::Muted), span(title, Role::Text)], &fact, Role::Muted, width)), process: Some(id.clone()), ..Default::default() });
                for run in runs {
                    let mark = if run.done { "  " } else { "* " };
                    let body = vec![span(mark, Role::Accent), span(&run.name, Role::Text), span(&format!("  {}", run.task.split_whitespace().collect::<Vec<_>>().join(" ")), Role::Muted)];
                    out.push(plain(row(rail, Role::Muted, [vec![span("  ", Role::Muted)], split(body, &run.meta, Role::Muted, width.saturating_sub(2))].concat())));
                }
            }
            Step::Notice(notice) => {
                let (mark, role) = match notice.level.as_str() { "error" => ("!", Role::Danger), "warning" => ("!", Role::Warn), _ => ("·", Role::Muted) };
                let label = if awui_view::fold::is_compaction_notice(notice) { awui_view::fold::compaction_title(notice).to_string() } else { notice.title.clone().unwrap_or_else(|| notice.text.clone()) };
                for (at, line) in wrap(&[span(&label, role)], width).into_iter().enumerate() { out.push(Visible { cells: row(if at == 0 { mark } else { " " }, role, line), process: notice.detail.is_some().then(|| notice.id.clone()), ..Default::default() }); }
                if let Some(detail) = notice.detail.as_ref().filter(|_| open.contains(&notice.id)) {
                    out.extend(crate::markdown::linked_rows(detail, width.saturating_sub(2), Role::Muted, links).into_iter().map(|line| plain(row(" ", Role::Muted, [vec![span("  ", Role::Muted)], line].concat()))));
                }
            }
            Step::Waiting { text, .. } => out.extend(wrap(&[span(text, Role::Warn)], width).into_iter().enumerate().map(|(at, line)| plain(row(if at == 0 { "?" } else { " " }, Role::Warn, line)))),
            Step::Settled { text, .. } => out.push(plain(row("·", Role::Muted, vec![span(&clip(text, width), Role::Muted)]))),
        }
    }
    // The head has no row of its own while the run is open; its first connector answers for it.
    if let Some(first) = out.first_mut() { first.run = Some(process.id.clone()); }
    out
}

fn plain(cells: Vec<Cell>) -> Visible { Visible { cells, ..Default::default() } }

/// One Markdown row at the text column. A row of code carries its face, so a block reads as one surface.
pub fn prose(line: Vec<Cell>, mark: &str, role: Role) -> Visible {
    if line.is_empty() && mark == " " { return Visible::default(); }
    let code = line.iter().any(|cell| cell.role.is_code());
    Visible { cells: row(mark, role, line), face: code.then_some(crate::transcript::Face::Code(3)), ..Default::default() }
}

fn call_rows(out: &mut Vec<Visible>, call: &ToolCall, item: Option<&ToolItem>, open: bool, width: usize, branch: &str, rail: &str, links: bool, icons: Set) {
    let shell = matches!(call.kind, Kind::Command | Kind::Script | Kind::Test);
    let path = matches!(call.kind, Kind::Read | Kind::Edit | Kind::Write);
    let took = item.and_then(|item| Some(item.ended_at? - item.at?)).filter(|took| shell && *took >= 1000.0).map(awui_view::words::format_duration);
    let fact = match call.status {
        Status::Running => String::new(),
        Status::Failed => format!("! {}", if call.fact.is_empty() { "failed" } else { call.fact.as_str() }),
        Status::Done => [Some(call.fact.clone()), took].into_iter().flatten().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" · "),
    };
    let fact = clip(&fact, FACT.min(width / 2));
    let live = (call.status == Status::Running).then(|| item.and_then(|item| item.at).unwrap_or(0.0) as i64);
    let reserved = if live.is_some() { FACT.min(width / 2) } else { cell_width(&fact) } + 2;
    let column = VERB + cell_width(crate::icons::call(icons, call.kind));
    let room = width.saturating_sub(column + reserved).max(4);
    let named = matches!(call.kind, Kind::Mcp | Kind::Other | Kind::Agent);
    let target = call.target.split_whitespace().collect::<Vec<_>>().join(" ");
    let target = if shell { format!("$ {}", target.trim_start_matches("$ ")) } else if named { format!("{} {target}", call.verb).trim().to_owned() } else { target };
    let lines = if live.is_some() && shell && cell_width(&target) > room {
        // A command that is still going is worth reading in full, up to three lines.
        let mut lines = wrap(&[span(&target, Role::Text)], room);
        let more = lines.len() > 3;
        lines.truncate(3);
        if more { if let Some(cell) = lines.last_mut().and_then(|line| line.last_mut()) { cell.text = format!("{}…", clip(&cell.text, room.saturating_sub(1)).trim_end_matches('…')); } }
        lines
    } else {
        let mut subject = vec![span(&shorten(&target, path, room), Role::Text)];
        if links && !shell { crate::links::mark_path(&mut subject, &call.target); }
        if !call.tail.is_empty() { subject.push(span(&format!(" {}", call.tail), Role::Muted)); }
        vec![subject]
    };
    for (at, line) in lines.into_iter().enumerate() {
        let mut body = vec![span(&if at == 0 { format!("{}{:<VERB$}", crate::icons::call(icons, call.kind), verb(call)) } else { " ".repeat(column) }, Role::Muted)];
        body.extend(line);
        let failed = call.status == Status::Failed;
        let mut cells = split(body, if at == 0 { &fact } else { "" }, if failed { Role::Danger } else { Role::Muted }, width);
        if at == 0 && !failed && (fact.starts_with('+') || fact.starts_with('−')) { cells.pop(); cells.extend(fact_cells(&fact)); }
        out.push(Visible { cells: row(if at == 0 { branch } else { rail }, Role::Muted, cells), process: Some(call.id.clone()), live: live.filter(|_| at == 0), ..Default::default() });
    }
    let deep = width.saturating_sub(2);
    let mut push = |body: Vec<Cell>| out.push(plain(row(rail, Role::Muted, [vec![span("  ", Role::Muted)], body].concat())));
    if open {
        for line in crate::diff_words::rows(&call.diff, deep) { push(line); }
        for (text, role) in [(&call.output, Role::Muted), (&call.error, Role::Danger)] {
            if !text.trim().is_empty() { for line in wrap(&[span(text.trim_end(), role)], deep) { push(line); } }
        }
        for job in &call.jobs { push(split(vec![span(&job.label, Role::Text)], &format!("{:?}", job.status).to_lowercase(), Role::Muted, deep)); }
    } else if let Some(why) = reason(call) {
        out.push(plain(row(rail, Role::Muted, vec![span(&clip(&format!("! {why}"), width), Role::Danger)])));
    }
}

/// The records behind the drawn steps, by id.
pub fn records<'a>(items: impl Iterator<Item = &'a ChatItem>) -> HashMap<&'a str, &'a ToolItem> {
    items.filter_map(|item| match item { ChatItem::Tool(tool) => Some((tool.id.as_str(), tool)), _ => None }).collect()
}

/// Bold words then a quiet fact, for a block's heading inside the transcript.
pub fn heading(title: &str, fact: &str, width: usize) -> Vec<Cell> { row(" ", Role::Muted, split(vec![bold(title, Role::Text)], fact, Role::Muted, width)) }

#[cfg(test)]
mod tests {
    use super::*;

    fn text(rows: &[Visible]) -> Vec<String> { rows.iter().map(|row| row.cells.iter().map(|cell| cell.text.as_str()).collect::<String>().trim_end().to_owned()).collect() }

    #[test]
    fn a_run_is_a_tree_of_calls_that_restarts_after_a_thought() {
        let run = Process { id: "p".into(), label: "Worked for 5s".into(), live: false, steps: vec![
            Step::Tool(ToolCall::new("a", Kind::Search, "Searched for", "switch_tab").fact("6 matches")),
            Step::Tool(ToolCall::new("b", Kind::Read, "Read", "src/lib.rs").fact("2 lines")),
            Step::Thought { id: "t".into(), text: "A thought.".into(), took: Some("3.4s".into()), streaming: false },
            Step::Tool(ToolCall::new("c", Kind::Command, "Couldn't run", "cargo test").fact("exit 101").error("\nwarm_switch failed")),
        ] };
        let rows = process(&run, &HashSet::new(), 70, &HashMap::new(), false, Set::Unicode);
        let lines = text(&rows);
        assert!(lines[0].starts_with(" ├ Search  switch_tab") && lines[0].ends_with("6 matches"), "{lines:#?}");
        assert!(lines[1].starts_with(" └ Read    src/lib.rs"), "{lines:#?}");
        assert_eq!(lines[2], " ◇ Thought 3.4s");
        assert!(lines[3].starts_with("   Run     $ cargo test") && lines[3].ends_with("! exit 101"), "{lines:#?}");
        assert_eq!(lines[4], "   ! warm_switch failed", "the reason stands without opening the call");
        assert_eq!((rows[0].process.as_deref(), rows[0].run.as_deref()), (Some("a"), Some("p")));
        assert!(rows.iter().all(|row| cell_width(&row.cells.iter().map(|cell| cell.text.as_str()).collect::<String>()) <= 73));
        // Folding leaves one line that still says what failed.
        let folded = text(&process(&run, &HashSet::from([crate::app::shut("p")]), 70, &HashMap::new(), false, Set::Unicode));
        assert!(folded[0].starts_with(" › Worked 5s · 3 calls · 1 failed") && folded[0].ends_with("Enter open"), "{folded:#?}");
        assert_eq!(folded[1..], ["   ! warm_switch failed"]);
        // Thoughts and calls open on their own.
        let opened = text(&process(&run, &HashSet::from(["t".into()]), 70, &HashMap::new(), false, Set::Unicode));
        assert!(opened.contains(&"     A thought.".to_owned()), "{opened:#?}");
    }

    #[test]
    fn a_long_path_keeps_its_name_and_a_live_command_wraps() {
        let run = Process { id: "p".into(), label: "Working".into(), live: true, steps: vec![
            Step::Tool(ToolCall::new("r", Kind::Read, "Read", &format!("{}/last.rs", "deep/".repeat(20))).fact("9 lines")),
            Step::Tool(ToolCall::new("x", Kind::Command, "Running", &"word ".repeat(60)).status(Status::Running)),
        ] };
        let rows = process(&run, &HashSet::new(), 60, &HashMap::new(), false, Set::Unicode);
        let lines = text(&rows);
        assert!(lines[0].contains("last.rs") && lines[0].contains('…'), "{lines:#?}");
        assert_eq!(rows.len(), 4, "{lines:#?}");
        assert!(lines[3].ends_with('…'), "{lines:#?}");
        assert!(rows[1].live.is_some() && rows[2].live.is_none());
    }
}
