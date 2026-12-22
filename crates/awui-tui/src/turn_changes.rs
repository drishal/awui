//! A turn's edits as the desktop's compact changed-files card. Counts come from
//! the fold; only already-open calls reveal their bounded word-level diffs here.
use std::collections::HashSet;
use awui_view::model::{Step, Turn};
use crate::text::{Cell, bold, span};
#[cfg(test)]
use crate::text::width as cell_width;
#[cfg(test)]
use awui_view::model::FileChange;
use crate::theme::Role;
use crate::turn_cards::{card_row, fit, size};

pub fn rows(source: &Turn, open: &HashSet<String>, width: usize) -> Vec<Vec<Cell>> {
    let files = &source.files;
    let width = size(width);
    let inner = width.saturating_sub(4);
    let mut out = vec![card_row(&fit(vec![bold(&format!("Changed {} {}", files.len(), if files.len() == 1 { "file" } else { "files" }), Role::SurfaceText)], "", inner), width, Some(true))];
    for (index, file) in files.iter().enumerate() {
        let path = format!("{}{}", file.dir, file.name);
        let text = format!("{}{}", if file.added > 0 { format!("+{}", file.added) } else { String::new() }, if file.removed > 0 { format!(" −{}", file.removed) } else { String::new() });
        let mut line = fit(vec![span(&format!("{path}  "), Role::SurfaceMuted)], &text, inner);
        let placeholder = line.pop();
        debug_assert_eq!(placeholder.map(|cell| cell.text).as_deref(), Some(text.as_str()));
        if file.added > 0 { line.push(bold(&format!("+{}", file.added), Role::Ok)); }
        if file.removed > 0 { line.push(span(&format!(" −{}", file.removed), if file.added > 0 { Role::Danger } else { Role::Muted })); }
        out.push(card_row(&line, width, None));
        if let Some(process) = &source.process {
            for step in &process.steps {
                let Step::Tool(call) = step else { continue };
                if call.diff.is_empty() || !open.contains(&call.id) { continue; }
                let matches = call.target == path || call.target.ends_with(&file.name) || path.ends_with(&call.target);
                if !matches { continue; }
                for diff in crate::diff_words::rows(&call.diff, inner.saturating_sub(3)) {
                    let mut content = vec![span("  ", Role::SurfaceMuted)];
                    content.extend(diff);
                    out.push(card_row(&fit(content, "", inner), width, None));
                }
            }
        }
        if index + 1 == files.len() { out.push(card_row(&[], width, Some(false))); }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use awui_view::model::{DiffKind, DiffRow, Kind, ToolCall};
    use ratatui::{Terminal, backend::TestBackend, layout::Rect, widgets::Paragraph};

    #[test]
    fn changed_files_have_coloured_tallies_and_open_word_diffs() {
        let source = Turn {
            id:"u".into(), prompt:"edit".into(), time:String::new(), answer:String::new(), plan:None, running:false, answer_streaming:false, prompt_source:None, answer_error:None, ending:None, errors:Vec::new(), after:Vec::new(),
            files:vec![FileChange {dir:"src/".into(),name:"a.rs".into(),added:3,removed:1},FileChange {dir:"b/".into(),name:"b.rs".into(),added:2,removed:0}],
            process:Some(awui_view::model::Process {id:"p".into(),label:"Worked for 1s".into(),live:false,steps:vec![Step::Tool(ToolCall::new("e",Kind::Edit,"Edited","src/a.rs").diff(vec![DiffRow {kind:DiffKind::Remove,old:1,new:0,text:"old".into()},DiffRow {kind:DiffKind::Add,old:0,new:1,text:"new".into()}]))]}),
            work_after: None, pages: Vec::new(), model_switch: None,
        };
        let rows = rows(&source,&HashSet::from(["e".into(),"p".into()]),100);
        let text = rows.iter().map(|row| row.iter().map(|cell| cell.text.as_str()).collect::<String>()).collect::<Vec<_>>().join("\n");
        assert!(text.contains("Changed 2 files"),"{text}");
        assert!(text.contains("+3") && text.contains("−1"),"{text}");
        assert!(text.contains("- old") && text.contains("+ new"),"{text}");
        for row in &rows { assert_eq!(row.iter().map(|cell| cell_width(&cell.text)).sum::<usize>(),100,"{text}"); }
        let theme = crate::shot::theme(false);
        let mut terminal = Terminal::new(TestBackend::new(100,rows.len() as u16)).unwrap();
        terminal.draw(|frame| for (at,row) in rows.iter().enumerate() { frame.render_widget(Paragraph::new(vec![crate::view::line(&theme,row)]),Rect::new(0,at as u16,100,1)); }).unwrap();
        let buffer = terminal.backend().buffer();
        assert_eq!(buffer.cell((0,0)).unwrap().symbol(),"╭");
        let line_y = text.lines().position(|line| line.contains("+3")).unwrap() as u16;
        let line = text.lines().nth(line_y as usize).unwrap();
        let added_x = crate::text::width(line.split("+3").next().unwrap()) as u16;
        assert_eq!(buffer.cell((added_x,line_y)).unwrap().style().fg,theme.ok);
    }
}
