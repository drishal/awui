//! The turn's work as the desktop's rounded process card. `awui-view` supplies
//! every step, count, and sentence; this module places them on a terminal grid.
use std::collections::HashSet;
use awui_view::model::{Kind, Process, Status, Step, ToolCall};
use crate::text::{Cell, clip, span, width as cell_width, wrap_indented};
use crate::theme::Role;

pub fn size(width: usize) -> usize { width.min(100).max(1) }

pub fn width_of(cells: &[Cell]) -> usize { cells.iter().map(|cell| cell_width(&cell.text)).sum() }

/// A bounded line with independently coloured cells and a right-aligned fact.
pub fn fit(cells: Vec<Cell>, fact: &str, width: usize) -> Vec<Cell> {
    let reserve = if fact.is_empty() { 0 } else { cell_width(fact) + 2 };
    let mut available = width.saturating_sub(reserve);
    let mut kept = Vec::new();
    for cell in cells {
        let used = cell_width(&cell.text);
        if used <= available { available -= used; kept.push(cell); continue; }
        let text = clip(&cell.text, available);
        if !text.is_empty() { kept.push(Cell { text, ..cell }); }
        break;
    }
    let used = width_of(&kept);
    kept.push(span(&" ".repeat(width.saturating_sub(used + cell_width(fact))), Role::SurfaceMuted));
    if !fact.is_empty() { kept.push(span(fact, Role::SurfaceMuted)); }
    kept
}

/// One row of a surface. The caller decides whether it is a top, middle, or bottom edge.
pub fn card_row(content: &[Cell], width: usize, edge: Option<bool>) -> Vec<Cell> {
    let mut cells = Vec::new();
    match edge {
        Some(true) => cells.push(span("╭", Role::SurfaceBorder)),
        Some(false) => cells.push(span("╰", Role::SurfaceBorder)),
        None => cells.push(span("│", Role::SurfaceBorder)),
    }
    let end = match edge { Some(true) => "╮", Some(false) => "╯", None => "│" };
    let used = width_of(content);
    cells.extend(content.iter().cloned());
    if edge.is_some() {
        cells.push(span(&"─".repeat(width.saturating_sub(used + 2)), Role::SurfaceBorder));
    } else {
        cells.push(span(&" ".repeat(width.saturating_sub(used + 2)), Role::SurfaceMuted));
    }
    cells.push(span(end, Role::SurfaceBorder));
    cells
}

pub fn process(process: &Process, open: &HashSet<String>, width: usize, selected: Option<&str>, icons: crate::icons::Set) -> Vec<(Vec<Cell>, Option<String>)> {
    process_with_links(process, open, width, selected, icons, false)
}

pub fn process_with_links(process: &Process, open: &HashSet<String>, width: usize, selected: Option<&str>, icons: crate::icons::Set, links: bool) -> Vec<(Vec<Cell>, Option<String>)> {
    let count = process.tool_count();
    let label = format!("{} · Used {} {}", process.label, count, if count == 1 { "tool" } else { "tools" });
    let expanded = open.contains(&process.id);
    let inner = width.saturating_sub(4);
    let mut out = Vec::new();
    let mut head = Vec::new();
    let chevron = if expanded { crate::icons::CHEVRON_DOWN.of(icons) } else { crate::icons::CHEVRON_RIGHT.of(icons) };
    head.push(span(&format!("{chevron} "), Role::SurfaceMuted));
    head.push(Cell { text: label.clone(), role: if selected == Some(&process.id) { Role::Accent } else { Role::SurfaceText }, bold: true, link: None });
    // The header is text first; an optional tool-kind chip row never steals its title border.
    out.push((card_row(&fit(head, "", inner), width, Some(true)), Some(process.id.clone())));
    let all_marks = process.kinds();
    let marks = all_marks.iter().map(|kind| crate::transcript::tool_icon(*kind, icons)).collect::<String>();
    let marks_needed = crate::text::width(&marks) + 5;
    if marks_needed <= inner {
        out.push((card_row(&fit(vec![span("  ", Role::SurfaceMuted), span(&marks.chars().flat_map(|glyph| [glyph, ' ']).collect::<String>(), Role::SurfaceMuted)], "", inner), width, None), None));
    }
    if !expanded {
        out.push((card_row(&[], width, Some(false)), None));
        return out;
    }
    let steps = &process.steps;
    for (index, step) in steps.iter().enumerate() {
        let branch = if index + 1 == steps.len() { "└─" } else { "├─" };
        match step {
            Step::Tool(call) => {
                out.extend(call_rows(call, open, inner, selected, branch, icons, links).into_iter().map(|(cells, id)| (card_row(&cells, width, None), id)));
            }
            Step::Thought { id, text, took, streaming } => {
                let preview = text.split_whitespace().collect::<Vec<_>>().join(" ");
                let title = if *streaming { "Thinking".to_string() } else { took.as_ref().map_or_else(|| "Thought".to_string(), |took| format!("Thought · {took}")) };
                let cells = vec![span(&format!("{branch} {} ", crate::icons::THOUGHT.of(icons)), Role::Thinking), span(&format!("{title} · "), Role::SurfaceMuted), span(&format!("{}{}", clip(&preview, 160), if open.contains(id) { format!("  {}", crate::icons::CHEVRON_UP.of(icons)) } else { format!("  {}", crate::icons::CHEVRON_RIGHT.of(icons)) }), Role::SurfaceMuted)];
                out.push((card_row(&fit(cells, "", inner), width, None), Some(id.clone())));
                if open.contains(id) {
                    for line in crate::markdown::linked_rows(text, inner.saturating_sub(5), Role::SurfaceMuted, links) {
                        let mut content = vec![span("   │ ", Role::SurfaceMuted)];
                        content.extend(line);
                        out.push((card_row(&fit(content, "", inner), width, None), None));
                    }
                }
            }
            Step::Reply { text, .. } => {
                // A reply between calls reads as prose, not grey process: its lines stand full width.
                for line in crate::markdown::linked_rows(text, inner, Role::SurfaceText, links) {
                    let mut content = vec![span(&format!("{branch} "), Role::SurfaceMuted)];
                    content.extend(line);
                    out.push((card_row(&fit(content, "", inner), width, None), None));
                }
            }
            Step::Text { text, .. } => {
                for line in crate::markdown::linked_rows(text, inner.saturating_sub(5), Role::SurfaceMuted, links) {
                    let mut content = vec![span("   \u{2502} ", Role::SurfaceMuted)];
                    content.extend(line);
                    out.push((card_row(&fit(content, "", inner), width, None), None));
                }
            }
            Step::Agents { id, title, runs, .. } => {
                out.push((card_row(&vec![span(&format!("{branch} {} {title}", crate::icons::AGENT.of(icons)), Role::SurfaceMuted)], width, None), Some(id.clone())));
                for run in runs {
                    let cells = vec![span(&format!("   {} {} ", if run.done { "✓".to_string() } else { crate::icons::WORKING.of(icons).to_string() }, run.name), Role::SurfaceMuted), span(&run.task, Role::SurfaceText), span(&format!(" · {}", run.meta), Role::SurfaceMuted)];
                    out.push((card_row(&fit(cells, "", inner), width, None), None));
                }
            }
            Step::Notice(notice) => {
                // A notice inside the run as one grey line (its detail behind \u{2304} when open); a compaction reads as the divider's title.
                let role = match notice.level.as_str() { "error" => Role::Danger, "warning" => Role::Warn, _ => Role::SurfaceMuted };
                let label = if awui_view::fold::is_compaction_notice(notice) { awui_view::fold::compaction_title(notice).to_string() } else { notice.title.clone().unwrap_or_else(|| notice.text.clone()) };
                out.push((card_row(&fit(vec![span(&format!("{branch} {label}"), role)], "", inner), width, None), None));
                if open.contains(&notice.id) {
                    if let Some(detail) = &notice.detail {
                        for line in crate::markdown::linked_rows(detail, inner.saturating_sub(5), Role::SurfaceMuted, links) {
                            let mut content = vec![span("   \u{2502} ", Role::SurfaceMuted)];
                            content.extend(line);
                            out.push((card_row(&fit(content, "", inner), width, None), None));
                        }
                    }
                }
            }
            Step::Waiting { text, .. } => out.push((card_row(&fit(vec![span(&format!("{branch} ◆ {text}"), Role::Warn)], "", inner), width, None), None)),
            Step::Settled { text, approved, .. } => out.push((card_row(&fit(vec![span(&format!("{branch} {} {text}", if *approved { "✓" } else { "·" }), if *approved { Role::Ok } else { Role::SurfaceMuted })], "", inner), width, None), None)),
        }
    }
    out.push((card_row(&[], width, Some(false)), None));
    out
}

fn call_rows(call: &ToolCall, open: &HashSet<String>, width: usize, selected: Option<&str>, branch: &str, icons: crate::icons::Set, links: bool) -> Vec<(Vec<Cell>, Option<String>)> {
    let (status, role) = match call.status { Status::Running => (crate::icons::WORKING.of(icons).to_string(), Role::Accent), Status::Done => ("✓".to_string(), Role::Ok), Status::Failed => ("×".to_string(), Role::Danger) };
    let target = if matches!(call.kind, Kind::Command | Kind::Script) && !call.target.is_empty() && !call.target.starts_with('$') { format!("$ {}", call.target) } else { call.target.clone() };
    let mut cells = vec![span(&format!("{branch} {status} {} ", crate::transcript::tool_icon(call.kind, icons)), if selected == Some(&call.id) { Role::Accent } else { role }), span(&call.verb, Role::SurfaceMuted)];
    if !target.is_empty() {
        // A command is not a file target; paths retain their terminal role while links underline at the view boundary.
        let argument = target.strip_prefix("$ ").unwrap_or(&target);
        let command = matches!(call.kind, Kind::Command | Kind::Script) && !call.target.starts_with('$');
        let mut path = vec![span(&format!("{}{argument}", if command { "$ " } else { "" }), Role::SurfaceText)];
        if links { crate::links::mark_path(&mut path, argument); }
        cells.push(span(" ", Role::SurfaceText));
        cells.extend(path);
    }
    if !call.tail.is_empty() { cells.push(span(&format!(" {}", call.tail), Role::SurfaceMuted)); }
    let fact = call.fact.clone();
    if call.status == Status::Failed && !call.error.is_empty() {
        let reason = call.error.lines().next().unwrap_or("");
        if !reason.is_empty() { cells.push(span(&format!("  {reason}"), Role::Danger)); }
    }
    let mut fact = fact;
    if call.has_body() { let mark = if open.contains(&call.id) { crate::icons::CHEVRON_UP.of(icons) } else { crate::icons::CHEVRON_RIGHT.of(icons) }; fact.push_str(&format!("  {mark}")); }
    let mut rows = vec![(fit(cells, &fact, width.saturating_sub(1)), Some(call.id.clone()))];
    if open.contains(&call.id) {
        for line in crate::diff_words::rows(&call.diff, width.saturating_sub(5)) {
            rows.push((fit(line, "", width.saturating_sub(1)), None));
        }
        for (text, role) in [(&call.output, Role::SurfaceMuted), (&call.error, Role::Danger)] {
            if text.is_empty() { continue; }
            for line in wrap_indented(&[span(text, role)], width.saturating_sub(7), 0) {
                let mut cells = vec![span("    ", Role::SurfaceMuted)];
                cells.extend(line);
                rows.push((fit(cells, "", width.saturating_sub(1)), None));
            }
        }
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::{Terminal, backend::TestBackend, layout::Rect, widgets::Paragraph};

    #[test]
    fn process_cells_form_a_card_with_a_quiet_thought_and_aligned_facts() {
        let process = Process {
            id: "p".into(), label: "Worked for 5s".into(), live: false,
            steps: vec![
                Step::Thought { id: "t".into(), text: "A compact thought preview, rather than a large raw block.".into(), took: Some("2s".into()), streaming: false },
                Step::Tool(ToolCall::new("r", Kind::Read, "Read", "src/lib.rs").fact("2 lines")),
                Step::Tool(ToolCall::new("b", Kind::Command, "Couldn't run", "cargo test").error("test failed")),
            ],
        };
        let open = HashSet::from(["p".into()]);
        let rows = super::process(&process, &open, 100, None, crate::icons::Set::Unicode);
        assert!(rows[0].0.iter().map(|cell| cell.text.as_str()).collect::<String>().contains("Worked for 5s · Used 2 tools"));
        let text = rows.iter().map(|(cells, _)| cells.iter().map(|cell| cell.text.as_str()).collect::<String>()).collect::<Vec<_>>().join("\n");
        assert!(text.contains(&format!("{} Thought · 2s · A compact thought preview", crate::icons::THOUGHT.of(crate::icons::Set::Unicode))), "{text}");
        assert!(text.contains("├─") && text.contains("└─"), "{text}");
        assert!(!text.contains(" Ran "), "a failed command retains its failure verb");
        assert!(text.contains("Couldn't run $ cargo test"), "{text}");
        assert!(text.contains("test failed"), "{text}");
        assert!(!text.contains("raw block.\n   │"), "thought remains folded");
        let theme = crate::shot::theme(false);
        let mut terminal = Terminal::new(TestBackend::new(100, rows.len() as u16)).unwrap();
        terminal.draw(|frame| for (at, (cells, _)) in rows.iter().enumerate() {
            frame.render_widget(Paragraph::new(vec![crate::view::line(&theme, cells)]), Rect::new(0, at as u16, 100, 1));
        }).unwrap();
        let buffer = terminal.backend().buffer();
        assert_eq!(buffer.cell((0,0)).unwrap().symbol(), "╭");
        assert_eq!(buffer.cell((99,0)).unwrap().symbol(), "╮");
        let failed_y = text.lines().position(|line| line.contains("test failed")).unwrap() as u16;
        let line = text.lines().nth(failed_y as usize).unwrap();
        // Locate the rendered phrase in character cells, not UTF-8 bytes.
        let failed_phrase = line.split("test failed").next().unwrap_or("");
        let x = failed_phrase.chars().map(|c| unicode_width::UnicodeWidthChar::width(c).unwrap_or(0)).sum::<usize>() as u16;
        assert_eq!(buffer.cell((x, failed_y)).unwrap().style().fg, theme.danger);
        let read_y = text.lines().position(|line| line.contains("Read src/lib.rs")).unwrap() as u16;
        let read_line = text.lines().nth(read_y as usize).unwrap();
        let fact_x = read_line.split("2 lines").next().unwrap_or("").chars().map(|c| unicode_width::UnicodeWidthChar::width(c).unwrap_or(0)).sum::<usize>() as u16;
        assert!(fact_x > 80, "right-aligned fact: {fact_x}");
        assert_eq!(buffer.cell((fact_x, read_y)).unwrap().symbol(), "2");
    }

    #[test]
    fn a_live_tool_uses_the_running_glyph_and_the_thought_opens_only_when_asked() {
        let process = Process { id:"p".into(), label:"Working".into(), live:true, steps:vec![
            Step::Tool(ToolCall::new("run", Kind::Command, "Running", "npm test").status(Status::Running)),
            Step::Thought{id:"think".into(),text:"First line.\nMore thought.".into(),took:None,streaming:false},
        ] };
        let open = HashSet::from(["p".into(), "think".into()]);
        let rows = super::process(&process, &open, 100, None, crate::icons::Set::Unicode);
        let text = rows.iter().map(|(cells, _)| cells.iter().map(|cell| cell.text.as_str()).collect::<String>()).collect::<Vec<_>>().join("\n");
        assert!(text.contains(&format!("{} {} Running $ npm test", crate::icons::WORKING.of(crate::icons::Set::Unicode), crate::icons::RUN.of(crate::icons::Set::Unicode))), "{text}");
        assert!(text.contains("More thought."), "{text}");
    }
}
