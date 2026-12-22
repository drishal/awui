//! Transcript surfaces as terminal-cell geometry. The prompt mirrors the web's
//! right-aligned rounded surface, followed by its clock and quiet action glyphs.
use awui_view::model::Turn;
use crate::text::{Cell, span, width as cell_width, wrap};
use crate::theme::Role;


fn surface(text: &str, body: bool) -> Cell {
    span(text, if body { Role::SurfaceText } else { Role::SurfaceBorder })
}

/// Pad the content before its border, leaving all cells outside the bubble untouched.
fn bubble_row(content: &[Cell], left: usize, inner: usize, top: Option<bool>) -> Vec<Cell> {
    let mut row = vec![span(&" ".repeat(left), Role::Muted)];
    let border = match top { Some(true) => "╭", Some(false) => "╰", None => "│" };
    let end = match top { Some(true) => "╮", Some(false) => "╯", None => "│" };
    row.push(surface(border, false));
    if top.is_none() { row.push(surface(" ", true)); }
    row.extend(content.iter().map(|cell| Cell { role: Role::SurfaceText, ..cell.clone() }));
    let used = content.iter().map(|cell| cell_width(&cell.text)).sum::<usize>();
    if top.is_some() {
        row.push(surface(&"─".repeat(inner.saturating_sub(used)), false));
    } else {
        row.push(surface(&" ".repeat(inner.saturating_sub(used) + 1), true));
    }
    row.push(surface(end, false));
    row
}

/// A picture starts with a one-cell gap to the card's preceding row. Its
/// reserved cell rows and caption follow without changing the prompt's border.
pub fn image_surfaces(item: &crate::images::Item, store: &crate::images::Store, left: usize, inner: usize) -> Vec<(Vec<Cell>, Option<crate::images::Item>)> {
    let mut out = Vec::new();
    out.push((bubble_row(&[], left, inner, None), None));
    if item.height == 0 {
        out.push((bubble_row(&store.placeholder(item), left, inner, None), None));
        return out;
    }
    for at in 0..item.height {
        out.push((bubble_row(&[], left, inner, None), (at == 0).then(|| item.clone())));
    }
    out.push((bubble_row(&store.placeholder(item), left, inner, None), None));
    out
}

pub fn prompt_geometry(source: &Turn, width: usize, has_images: bool) -> (usize, usize) {
    let maximum = width.saturating_sub(width / 5).saturating_sub(2);
    let inner_max = maximum.saturating_sub(2);
    let longest = source.prompt.lines().map(cell_width).max().unwrap_or(0).min(inner_max);
    let inner = if has_images { longest.max(38.min(inner_max)).max(6) } else { longest.max(6) };
    (width.saturating_sub(inner + 4), inner)
}

pub fn action_labels(set: crate::icons::Set) -> String { [crate::icons::COPY.label(set, "copy"), crate::icons::FILE.label(set, "file"), crate::icons::MORE.label(set, "more")].join("  ") }

pub fn prompt(source: &Turn, width: usize, icons: crate::icons::Set) -> Vec<Vec<Cell>> {
    prompt_with_images(source, width, icons, false)
}

pub fn prompt_with_images(source: &Turn, width: usize, icons: crate::icons::Set, has_images: bool) -> Vec<Vec<Cell>> {
    if width < 12 { return wrap(&[span(&source.prompt, Role::Text)], width); }
    let (left, inner) = prompt_geometry(source, width, has_images);
    let mut rows = Vec::new();
    rows.push(bubble_row(&[], left, inner + 2, Some(true)));
    for line in crate::markdown::rows(&source.prompt, inner, Role::SurfaceText) {
        rows.push(bubble_row(&line, left, inner, None));
    }
    rows.push(bubble_row(&[], left, inner + 2, Some(false)));
    if !source.time.is_empty() {
        let actions = action_labels(icons);
        let label = format!("{}   {}", source.time, actions);
        rows.push(vec![span(&" ".repeat(width.saturating_sub(cell_width(&label))), Role::Muted), span(&label, Role::Muted)]);
    }
    rows.push(Vec::new());
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::{Terminal, backend::TestBackend, layout::Rect, widgets::Paragraph};

    #[test]
    fn bubbles_wrap_long_prompts_without_losing_words() {
        let source = Turn { id: "u".into(), prompt: "short prompt\nnext line".into(), time: "4:10 am".into(), process: None, work_after: None, pages: Vec::new(), model_switch: None, answer: String::new(), files: Vec::new(), plan: None, running: false, answer_streaming: false, prompt_source: None, answer_error: None, ending: None, errors: Vec::new(), after: Vec::new() };
        let rows = prompt(&source, 80, crate::icons::Set::Unicode);
        assert_eq!(cell_width(&rows[0].iter().map(|cell| cell.text.as_str()).collect::<String>()), 80);
        assert!(rows[1].iter().map(|cell| cell.text.as_str()).collect::<String>().contains("short prompt"));
        assert!(rows[2].iter().map(|cell| cell.text.as_str()).collect::<String>().contains("next line"));
        assert_eq!(rows[0].iter().find(|cell| cell.text == "╭").unwrap().role, Role::SurfaceBorder);
        assert_eq!(rows[1].iter().find(|cell| cell.text.contains("short")).unwrap().role, Role::SurfaceText);
        let theme = crate::shot::theme(false);
        let mut terminal = Terminal::new(TestBackend::new(80, rows.len() as u16)).unwrap();
        terminal.draw(|frame| for (y, cells) in rows.iter().enumerate() {
            frame.render_widget(Paragraph::new(vec![crate::view::line(&theme, cells)]), Rect::new(0, y as u16, 80, 1));
        }).unwrap();
        let buffer = terminal.backend().buffer();
        let text = (0..buffer.area.height).map(|y| (0..buffer.area.width).map(|x| buffer.cell((x,y)).unwrap().symbol()).collect::<String>()).collect::<Vec<_>>().join("\n");
        let prompt_x = text.lines().nth(1).unwrap().find("short").unwrap();
        let cell = buffer.cell((prompt_x as u16, 1)).unwrap();
        assert_eq!(cell.style().bg, theme.surface);
        assert_eq!(cell.style().fg, theme.text);
        assert!(cell.symbol() != " ");
        assert!(text.contains("c copy  f file  ⋯ more"), "{text}");
    }
}
