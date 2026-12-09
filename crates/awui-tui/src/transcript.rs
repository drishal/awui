//! A folded chat as visible rows. `awui-view` owns the transcript semantics; this
//! module only chooses labels, widths, glyphs and the process ids a key can toggle.
use std::collections::HashSet;
use awui_view::model::{Kind, Plan, Request, RequestKind, Step, ToolCall, Turn};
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
    flat_timed(turns, &[], open, width, selected, crate::icons::Set::Unicode)
}

/// Match the drawing fold with the web-shaped turns, so its own measured time
/// is the same as the desktop's rather than an average borrowed from a session.
pub fn flat_timed(turns: &[Turn], source: &[awui_view::turns::Turn], open: &HashSet<String>, width: usize, selected: Option<&str>, icons: crate::icons::Set) -> Vec<Visible> {
    let mut out = Vec::new();
    for (index, item) in turns.iter().enumerate() {
        if index > 0 { out.push(Visible::new(Vec::new(), None)); }
        let timing = source.get(index).and_then(|source| awui_view::turn_time::timing_label(&awui_view::turn_time::turn_timing(&with_tool_clock(source), None)));
        out.extend(turn_with_timing(item, open, width, selected, timing.as_deref(), icons).rows.into_iter().map(|row| Visible { turn_index: Some(index), ..row }));
    }
    out
}
/// A turn made only of a prompt, tools and an answer has no explicit endedAt in
/// `turns.rs`. Its latest recorded clock is still its own measured end, not an estimate.
fn with_tool_clock(source: &awui_view::turns::Turn) -> awui_view::turns::Turn {
    let mut turn = source.clone();
    if turn.ended_at.is_none() {
        let end = turn.process.iter().chain(&turn.work_after).filter_map(|item| match item {
            awui_view::turns::ChatItem::Tool(item) => item.ended_at.or(item.at),
            awui_view::turns::ChatItem::Assistant(item) => item.ended_at.or(item.at),
            _ => None,
        }).chain(turn.answer.as_ref().and_then(|item| item.ended_at.or(item.at)))
            .fold(None, |latest: Option<f64>, at| Some(latest.map_or(at, |latest| latest.max(at))));
        turn.ended_at = end;
    }
    turn
}
#[derive(Clone, Debug, Default)]
pub struct Layout { pub rows: Vec<Visible> }

pub fn turn(source: &Turn, open: &HashSet<String>, width: usize, selected_process: Option<&str>, icons: crate::icons::Set) -> Layout {
    turn_with_timing(source, open, width, selected_process, None, icons)
}

pub fn turn_with_timing(source: &Turn, open: &HashSet<String>, width: usize, selected_process: Option<&str>, timing: Option<&str>, icons: crate::icons::Set) -> Layout {
    let mut rows = Vec::new();
    if !source.prompt.is_empty() { for cells in crate::turn_surfaces::prompt(source, width, icons) { rows.push(Visible::new(cells, None)); } }
    if let Some(process) = &source.process {
        let card_width = crate::turn_cards::size(width);
        let left = width.saturating_sub(card_width) / 2;
        for (cells, id) in crate::turn_cards::process(process, open, card_width, selected_process, icons) {
            let mut line = Vec::new();
            if left > 0 { line.push(span(&" ".repeat(left), Role::Muted)); }
            line.extend(cells);
            rows.push(Visible::new(line, id));
        }
    }
    if let Some(plan) = &source.plan { plan_rows(&mut rows, plan, width); }
    if !source.answer.is_empty() {
        rows.push(Visible::new(Vec::new(), None));
        answer_rows(&mut rows, &source.answer, width);
        if let Some(timing) = timing {
            let text = format!("{}   {timing}", crate::turn_surfaces::action_labels(icons));
            push(&mut rows, &[span(&text, Role::Muted)], width);
        }
    }
    if !source.files.is_empty() { file_rows(&mut rows, source, open, width); }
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

fn plan_rows(rows: &mut Vec<Visible>, plan: &Plan, width: usize) {
    rows.push(Visible::new(Vec::new(), None));
    push(rows, &[bold(&format!("≡ {}", plan.title), Role::Accent)], width);
    for item in &plan.items { push(rows, &[span(item, Role::Text)], width); }
}

fn file_rows(rows: &mut Vec<Visible>, source: &Turn, open: &HashSet<String>, width: usize) {
    rows.push(Visible::new(Vec::new(), None));
    let card_width = crate::turn_cards::size(width);
    let left = width.saturating_sub(card_width) / 2;
    for cells in crate::turn_changes::rows(source, open, card_width) {
        let mut line = Vec::new();
        if left > 0 { line.push(span(&" ".repeat(left), Role::Muted)); }
        line.extend(cells);
        rows.push(Visible::new(line, None));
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

pub fn tool_icon(kind: Kind, set: crate::icons::Set) -> char {
    use crate::icons::*;
    match kind { Kind::Read => READ, Kind::Edit => EDIT, Kind::Write => WRITE, Kind::Command | Kind::Script => RUN, Kind::Test => TEST, Kind::Search => TOOL_SEARCH, Kind::Web => FETCH, Kind::Agent => AGENT, Kind::Plan => PLAN, Kind::Mcp => MCP, Kind::Other => MORE }.of(set)
}

pub fn kind_mark(kind: Kind, set: crate::icons::Set) -> String { tool_icon(kind, set).to_string() }


fn push(rows: &mut Vec<Visible>, cells: &[Cell], width: usize) { rows.extend(wrap(cells, width).into_iter().map(|cells| Visible::new(cells, None))); }

#[cfg(test)]
mod tests {
    use super::*;
    use awui_view::model::{Step, ToolCall};
    use awui_view::fold::fold;
    use serde_json::Value;

    fn visible(rows: &[Visible]) -> String { rows.iter().map(|row| row.cells.iter().map(|cell| cell.text.as_str()).collect::<String>()).collect::<Vec<_>>().join("\n") }

    #[test]
    fn recorded_showcase_lays_out_a_prompt_process_answer_and_edits() {
        let value: Value = serde_json::from_str(include_str!("../../../tests/fixtures/chats/showcase.json")).unwrap();
        let folded = fold(&value);
        let closed = turn(&folded.turns[0], &HashSet::new(), 150, None, crate::icons::Set::Unicode);
        let text = visible(&closed.rows);
        assert!(text.contains("showcase"));
        assert!(text.contains("Worked for"));
        assert!(text.contains("Used 8 tools"));
        assert!(text.contains("Echo: showcase"));
        assert!(!text.contains("Edited src/server.ts"));
        assert!(text.contains("Changed 2 files"));
        let ids: HashSet<String> = closed.rows.iter().filter_map(|row| row.process.clone()).collect();
        let opened = turn(&folded.turns[0], &ids, 150, None, crate::icons::Set::Unicode);
        assert!(visible(&opened.rows).contains("Edited src/server.ts"), "{}", visible(&opened.rows));
    }

    #[test]
    fn the_answer_marker_does_not_clip_a_wide_markdown_document() {
        let source = Turn { id: "rich".into(), prompt: "explain".into(), time: String::new(), process: None, answer: "# Heading\n\n[docs](https://example.test)\n".into(), files: Vec::new(), plan: None, running: false };
        let text = visible(&turn(&source, &HashSet::new(), 32, None, crate::icons::Set::Unicode).rows);
        assert!(text.contains("● Heading"), "{text}");
        assert!(text.lines().all(|line| crate::text::width(line) <= 32), "{text}");
        assert!(text.contains("docs (https://example.test)"), "{text}");
    }

    #[test]
    fn the_answer_meta_line_uses_the_turns_measured_time() {
        let value = serde_json::json!({"status":"idle", "items":[
            {"kind":"user","id":"u","text":"measure","at":1000},
            {"kind":"assistant","id":"a","text":"done","streaming":false,"thinking":"","at":3000,"endedAt":6400}
        ]});
        let folded = fold(&value);
        let lines = flat_timed(&folded.turns, &folded.source, &HashSet::new(), 100, None, crate::icons::Set::Unicode);
        let text = visible(&lines);
        assert!(text.contains("c copy  f file  ⋯ more   5.4s · first token 2.0s"), "{text}");
        let no_source = folded.turns.clone();
        assert!(!visible(&flat_timed(&no_source, &[], &HashSet::new(), 100, None, crate::icons::Set::Unicode)).contains("first token"));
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
        let rows = turn(&source, &open, 120, None, crate::icons::Set::Unicode).rows;
        let text = visible(&rows);
        for path in ["a.txt", "b.rs", "TODO", "cargo test", "make build"] { assert!(text.contains(path), "{text}"); }
        assert!(text.contains("Read a.txt") && text.contains("Searched for TODO"), "{text}");
        assert!(text.contains("compiler unavailable"), "reason must be on the closed call row {text}");
        for glyph in ["R", "E", "›", "✓", "/"] { assert!(text.contains(glyph), "{text}"); }
        assert!(!open.contains("command"));
        let text = visible(&rows);
        for wrapped in text.lines() { assert!(crate::text::width(wrapped) <= 120, "{wrapped}"); }
        let card = crate::turn_cards::process(source.process.as_ref().unwrap(), &open, 100, None, crate::icons::Set::Unicode);
        for (cells, _) in card { assert_eq!(crate::turn_cards::width_of(&cells), 100); }
    }
}
