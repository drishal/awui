//! A folded chat as visible rows. `awui-view` owns the transcript semantics; this
//! module only chooses labels, widths, glyphs and the process ids a key can toggle.
use std::collections::HashSet;
use awui_view::model::{FileChange, Kind, Plan, Request, RequestKind, Step, ToolCall, Turn};
use crate::text::{Cell, bold, span, wrap};
use crate::theme::Role;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Visible {
    pub cells: Vec<Cell>,
    pub process: Option<String>,
    pub turn_index: Option<usize>,
}
impl Visible {
    fn new(cells: Vec<Cell>, process: Option<String>) -> Self { Self { cells, process, turn_index: None } }
    pub fn plain(cells: Cell) -> Self { Self { cells: vec![cells], process: None, turn_index: None } }
}


/// The app supplies every turn in order. Each visible row remembers the turn
/// that owns it, so the minimap remains exact across wrapped and expanded rows.
pub fn flat(turns: &[Turn], open: &HashSet<String>, width: usize, selected: Option<&str>) -> Vec<Visible> {
    let mut out = Vec::new();
    for (index, source) in turns.iter().enumerate() {
        if index > 0 { out.push(Visible::new(Vec::new(), None)); }
        out.extend(turn(source, open, width, selected).rows.into_iter().map(|row| Visible { turn_index: Some(index), ..row }));
    }
    out
}
#[derive(Clone, Debug, Default)]
pub struct Layout { pub rows: Vec<Visible> }

pub fn turn(source: &Turn, open: &HashSet<String>, width: usize, selected_process: Option<&str>) -> Layout {
    let mut rows = Vec::new();
    push(&mut rows, &[bold("❯ ", Role::Accent), span(&source.prompt, Role::Text)], width);
    if !source.time.is_empty() { push(&mut rows, &[span(&format!("  {}", source.time), Role::Muted)], width); }
    rows.push(Visible::new(Vec::new(), None));
    if let Some(process) = &source.process {
        let count = process.tool_count();
        let count_label = if count == 1 { "1 tool".to_string() } else { format!("{count} tools") };
        let expanded = open.contains(&process.id);
        let selected = |id: &str, body: &str| if selected_process == Some(id) { bold(body, Role::Accent) } else { bold(body, Role::Muted) };
        let header = vec![span(if expanded { "▾ " } else { "▸ " }, Role::Muted), selected(&process.id, &process.label), span(&format!(" · Used {count_label}"), Role::Muted)];
        push_process(&mut rows, header, width, &process.id);
        if expanded {
            for step in &process.steps {
                match step {
                    Step::Tool(call) => call_rows(&mut rows, call, open, width, selected_process),
                    Step::Agents { title, runs, .. } => {
                        push(&mut rows, &[bold(title, Role::Muted)], width);
                        for run in runs {
                            let mark = if run.done { "✓" } else { "◐" };
                            push(&mut rows, &[span(&format!("  {mark} {} ", run.name), Role::Accent), span(&run.task, Role::Text), span(&format!(" · {}", run.meta), Role::Muted)], width);
                        }
                    }
                    Step::Thought { id, text, secs } => {
                        let expanded = open.contains(id);
                        push_process(&mut rows, vec![span(if expanded { "  ▾ " } else { "  ▸ " }, Role::Muted), selected(id, &format!("Thought for {secs:.1}s"))], width, id);
                        if expanded { for cell in crate::markdown::rows(text, width.saturating_sub(2), Role::Muted) { rows.push(Visible::new(indent(cell), None)); } }
                    }
                    Step::Waiting { text, .. } => push(&mut rows, &[span(&format!("  ◆ {text}"), Role::Warn)], width),
                    Step::Settled { text, approved, .. } => push(&mut rows, &[span(&format!("  {} {text}", if *approved { "✓" } else { "·" }), if *approved { Role::Ok } else { Role::Muted })], width),
                }
            }
        }
    }
    if let Some(plan) = &source.plan { plan_rows(&mut rows, plan, width); }
    if !source.answer.is_empty() {
        rows.push(Visible::new(Vec::new(), None));
        answer_rows(&mut rows, &source.answer, width);
    }
    if !source.files.is_empty() { file_rows(&mut rows, &source.files, width); }
    Layout { rows }
}

fn answer_rows(rows: &mut Vec<Visible>, answer: &str, width: usize) {
    // The answer starts with ● without taking two cells out of a full last row.
    rows.extend(crate::markdown::rows(answer, width.saturating_sub(2), Role::Text).into_iter().enumerate().map(|(at, mut cells)| {
        if at == 0 { cells.insert(0, bold("● ", Role::Accent)); }
        else if !cells.is_empty() { cells.insert(0, span("  ", Role::Muted)); }
        Visible::new(cells, None)
    }));
}
fn call_rows(rows: &mut Vec<Visible>, call: &ToolCall, open: &HashSet<String>, width: usize, selected: Option<&str>) {
    let role = |role: Role| if selected == Some(&call.id) { Role::Accent } else { role };
    let mut cells = vec![span(&format!("  {} ", kind_mark(call.kind)), role(kind_role(call.kind))), span(&call.verb, role(Role::Muted))];
    if !call.target.is_empty() { cells.push(bold(&format!(" {}", call.target), role(Role::Text))); }
    if !call.tail.is_empty() { cells.push(span(&format!(" {}", call.tail), role(Role::Muted))); }
    if !call.fact.is_empty() { cells.push(span(&format!("  {}", call.fact), role(Role::Muted))); }
    // A collapsed process must still explain a failed call. The body's full reason stays available on Enter.
    if call.status == awui_view::model::Status::Failed && !call.error.is_empty() { cells.push(span(&format!("  {}", call.error.lines().next().unwrap_or("")), role(Role::Danger))); }
    if call.has_body() { cells.push(span(if open.contains(&call.id) { " ▾" } else { " ▸" }, role(Role::Muted))); }
    push_process(rows, cells, width, &call.id);
    if !open.contains(&call.id) { return; }
    for cells in crate::diff_words::rows(&call.diff, width) { rows.push(Visible::new(cells, None)); }
    if !call.output.is_empty() { push(rows, &[span(&call.output, Role::Muted)], width); }
    if !call.error.is_empty() { push(rows, &[span(&call.error, Role::Danger)], width); }
}

fn plan_rows(rows: &mut Vec<Visible>, plan: &Plan, width: usize) {
    rows.push(Visible::new(Vec::new(), None));
    push(rows, &[bold(&format!("≡ {}", plan.title), Role::Accent)], width);
    for item in &plan.items { push(rows, &[span(item, Role::Text)], width); }
}

fn file_rows(rows: &mut Vec<Visible>, files: &[FileChange], width: usize) {
    rows.push(Visible::new(Vec::new(), None));
    push(rows, &[bold(&format!("Changed {} {}", files.len(), if files.len() == 1 { "file" } else { "files" }), Role::Muted)], width);
    for file in files {
        let path = format!("{}{}", file.dir, file.name);
        push(rows, &[span(&path, Role::Text), span(&format!("  +{} −{}", file.added, file.removed), Role::Muted)], width);
    }
}

pub fn request_rows(request: &Request, width: usize) -> Vec<Vec<Cell>> {
    let mut rows = Vec::new();
    rows.extend(wrap(&[bold(&request.title, Role::Warn)], width));
    let detail = if !request.subject.is_empty() { request.subject.as_str() } else { request.detail.as_str() };
    if !detail.is_empty() { rows.extend(wrap(&[span(detail, Role::Text)], width)); }
    match &request.kind {
        RequestKind::Approval => rows.push(vec![span("y", Role::Ok), span(" approve   ", Role::Muted), span("n", Role::Danger), span(" deny", Role::Muted)]),
        RequestKind::Question { choices } => for (index, choice) in choices.iter().enumerate() {
            rows.extend(wrap(&[span(&format!("{} · {}", index + 1, choice), Role::Accent)], width));
        },
    }
    rows
}

pub fn kind_mark(kind: Kind) -> &'static str {
    match kind {
        Kind::Read => "▤", Kind::Edit => "✎", Kind::Write => "⊞", Kind::Command => "›",
        Kind::Test => "✓", Kind::Search => "⌕", Kind::Web => "↗", Kind::Agent => "◈",
        Kind::Plan => "≡", Kind::Script => "›", Kind::Mcp => "◇", Kind::Other => "●",
    }
}

fn kind_role(kind: Kind) -> Role {
    match kind { Kind::Edit | Kind::Write => Role::Accent, Kind::Command | Kind::Test => Role::Muted, Kind::Other => Role::Muted, _ => Role::Accent }
}

fn indent(cells: Vec<Cell>) -> Vec<Cell> { let mut cells = cells; cells.insert(0, span("  ", Role::Muted)); cells }
fn push(rows: &mut Vec<Visible>, cells: &[Cell], width: usize) { rows.extend(wrap(cells, width).into_iter().map(|cells| Visible::new(cells, None))); }
fn push_process(rows: &mut Vec<Visible>, cells: Vec<Cell>, width: usize, id: &str) { rows.extend(wrap(&cells, width).into_iter().map(|cells| Visible::new(cells, Some(id.into())))); }

#[cfg(test)]
mod tests {
    use super::*;
    use awui_view::fold::fold;
    use serde_json::Value;

    fn visible(rows: &[Visible]) -> String { rows.iter().map(|row| row.cells.iter().map(|cell| cell.text.as_str()).collect::<String>()).collect::<Vec<_>>().join("\n") }

    #[test]
    fn recorded_showcase_lays_out_a_prompt_process_answer_and_edits() {
        let value: Value = serde_json::from_str(include_str!("../../../tests/fixtures/chats/showcase.json")).unwrap();
        let folded = fold(&value);
        let closed = turn(&folded.turns[0], &HashSet::new(), 150, None);
        let text = visible(&closed.rows);
        assert!(text.contains("showcase"));
        assert!(text.contains("Worked for"));
        assert!(text.contains("Used 8 tools"));
        assert!(text.contains("Echo: showcase"));
        assert!(!text.contains("Edited src/server.ts"));
        assert!(text.contains("Changed 2 files"));
        let ids: HashSet<String> = closed.rows.iter().filter_map(|row| row.process.clone()).collect();
        let opened = turn(&folded.turns[0], &ids, 150, None);
        assert!(visible(&opened.rows).contains("Edited src/server.ts"), "{}", visible(&opened.rows));
    }

    #[test]
    fn the_answer_marker_does_not_clip_a_wide_markdown_document() {
        let source = Turn { id: "rich".into(), prompt: "explain".into(), time: String::new(), process: None, answer: "# Heading\n\n[docs](https://example.test)\n".into(), files: Vec::new(), plan: None, running: false };
        let text = visible(&turn(&source, &HashSet::new(), 32, None).rows);
        assert!(text.contains("● Heading"), "{text}");
        assert!(text.lines().all(|line| crate::text::width(line) <= 32), "{text}");
        assert!(text.contains("docs (https://example.test)"), "{text}");
    }

    #[test]
    fn process_rows_expose_kinds_and_a_failed_call_reason() {
        let source = Turn {
            id: "turn".into(), prompt: "check the workspace".into(), time: String::new(), files: Vec::new(), plan: None, answer: String::new(), running: false,
            process: Some(awui_view::model::Process {
                id: "process".into(), label: "Worked for 1s".into(), live: false,
                steps: vec![
                    Step::Tool(ToolCall::new("read", Kind::Read, "Read", "a.txt")),
                    Step::Tool(ToolCall::new("edit", Kind::Edit, "Edited", "b.rs")),
                    Step::Tool(ToolCall::new("search", Kind::Search, "Searched for", "TODO")),
                    Step::Tool(ToolCall::new("test", Kind::Test, "Ran", "cargo test")),
                    Step::Tool(ToolCall::new("command", Kind::Command, "Couldn't run", "make build").error("compiler unavailable")),
                ],
            }),
        };
        let open = HashSet::from(["process".to_string()]);
        let rows = turn(&source, &open, 120, None).rows;
        let text = visible(&rows);
        for glyph in ["▤", "✎", "›", "✓", "⌕"] { assert!(text.contains(glyph), "{text}"); }
        for path in ["a.txt", "b.rs", "TODO", "cargo test", "make build"] { assert!(text.contains(path), "{text}"); }
        assert!(text.contains("Read a.txt") && text.contains("Searched for TODO"), "{text}");
        assert!(text.contains("compiler unavailable"), "reason must be on the closed call row {text}");
        assert!(!open.contains("command"));
        let text = visible(&rows);
        for wrapped in text.lines() { assert!(crate::text::width(wrapped) <= 120, "{wrapped}"); }
    }
}
