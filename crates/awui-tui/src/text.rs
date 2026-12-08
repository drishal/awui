//! Text measured in terminal cells. Wrapping and control-char removal happen
//! before ratatui draws, so model text cannot move the cursor or break the frame.
use crate::theme::{Role, Theme};
use ratatui::style::{Modifier, Style};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};
use unicode_truncate::UnicodeTruncateStr;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cell {
    pub text: String,
    pub role: Role,
    pub bold: bool,
}

pub fn span(text: &str, role: Role) -> Cell { Cell { text: text.into(), role, bold: false } }
pub fn bold(text: &str, role: Role) -> Cell { Cell { text: text.into(), role, bold: true } }

pub fn style(theme: &Theme, role: Role, bold: bool) -> Style {
    let mut style = Style::default();
    if let Some(color) = theme.colour(role) { style = style.fg(color); }
    if bold { style = style.add_modifier(Modifier::BOLD); }
    style
}

pub fn width(text: &str) -> usize { UnicodeWidthStr::width(text) }

#[derive(Clone, Copy)]
struct Glyph { ch: char, role: Role, bold: bool }

fn row(glyphs: &[Glyph]) -> Vec<Cell> {
    let mut cells: Vec<Cell> = Vec::new();
    for glyph in glyphs {
        if let Some(last) = cells.last_mut().filter(|cell| cell.role == glyph.role && cell.bold == glyph.bold) { last.text.push(glyph.ch); }
        else { cells.push(Cell { text: glyph.ch.to_string(), role: glyph.role, bold: glyph.bold }); }
    }
    cells
}


/// Wrap on word boundaries when possible. A hard break of a long word moves its
/// glyph onto the next line; it never disappears at that boundary.
pub fn wrap(parts: &[Cell], limit: usize) -> Vec<Vec<Cell>> { wrap_indented(parts, limit, 0) }

/// Reserve the continuation indent inside each row so a long answer never
/// outruns the terminal. `indent = 0` leaves all existing rows unchanged.
pub fn wrap_indented(parts: &[Cell], limit: usize, indent: usize) -> Vec<Vec<Cell>> {
    let indent = indent.min(limit.saturating_sub(1));
    if limit == 0 { return Vec::new(); }
    let mut lines: Vec<Vec<Cell>> = Vec::new();
    let mut current: Vec<Glyph> = Vec::new();
    let mut used = 0;
    let mut first_row = true;
    let push = |lines: &mut Vec<Vec<Cell>>, current: &mut Vec<Glyph>, used: &mut usize, first_row: &mut bool| {
        let replace = std::mem::take(current);
        if replace.is_empty() && *used == 0 { lines.push(Vec::new()); return; }
        let replace = replace.into_iter().skip(if lines.is_empty() { 0 } else { indent }).collect::<Vec<_>>();
        if replace.is_empty() { return; }
        let mut output = row(&replace);
        if indent > 0 && !*first_row { output.insert(0, span(&" ".repeat(indent), Role::Muted)); }
        lines.push(output);
        *current = (0..indent).map(|_| Glyph { ch: ' ', role: Role::Muted, bold: false }).collect();
        *used = indent;
        *first_row = false;
    };
    for part in parts {
        for character in part.text.chars() {
            let role = part.role;
            let bold = part.bold;
            if character == '\n' { push(&mut lines, &mut current, &mut used, &mut first_row); continue; }
            for ch in if character == '\t' { vec![' '; 4] } else if character.is_control() { vec![' '; 1] } else { vec![character] } {
                let glyph = Glyph { ch, role, bold };
                let w = UnicodeWidthChar::width(ch).unwrap_or(0);
                if used + w <= limit { current.push(glyph); used += w; continue; }
                // The indentation is not a word boundary. A partial word never
                // disappears between rows even when the continuation is indented.
                let at_space = current.iter().enumerate().rposition(|(index, glyph)| index >= if first_row { 0 } else { indent } && glyph.ch == ' ');
                if ch == ' ' { push(&mut lines, &mut current, &mut used, &mut first_row); continue; }
                if let Some(boundary) = at_space {
                    let remainder = current.split_off(boundary + 1);
                    current.truncate(boundary);
                    while current.len() > indent && current.last().is_some_and(|glyph| glyph.ch == ' ') { current.pop(); }
                    push(&mut lines, &mut current, &mut used, &mut first_row);
                    let padding = (0..indent).map(|_| Glyph { ch: ' ', role: Role::Muted, bold: false }).collect();
                    current = padding;
                    used = indent;
                    for glyph in remainder {
                        let width = UnicodeWidthChar::width(glyph.ch).unwrap_or(0);
                        if glyph.ch != ' ' { current.push(glyph); used += width; }
                    }
                    if used + w <= limit { current.push(glyph); used += w; }
                    else if used == indent { push(&mut lines, &mut current, &mut used, &mut first_row); }
                } else {
                    push(&mut lines, &mut current, &mut used, &mut first_row);
                    current.push(glyph);
                    used += w;
                }
            }
        }
    }
    if !current.is_empty() || lines.is_empty() {
        let output_start = if lines.is_empty() { 0 } else { indent };
        let mut output = row(&current[output_start.min(current.len())..]);
        if indent > output_start { output.insert(0, span(&" ".repeat(indent), Role::Muted)); }
        lines.push(output);
    }
    lines
}

/// Minimal Markdown for the plain-text answer: emphasis becomes a text style.
/// Tables, links, images and syntax highlighting stay plain, intentionally.
pub fn markdown(text: &str, role: Role) -> Vec<Cell> {
    let mut cells = Vec::new();
    let mut remainder = text;
    while !remainder.is_empty() {
        let marker = remainder.find(['*', '_', '`']);
        let Some(at) = marker else { cells.push(span(remainder, role)); break };
        if at > 0 { cells.push(span(&remainder[..at], role)); }
        let is_bold = remainder[at..].starts_with("**") || remainder[at..].starts_with("__");
        let delimiter = if is_bold { &remainder[at..at + 2] } else { &remainder[at..at + 1] };
        let after = at + delimiter.len();
        if let Some(end) = remainder[after..].find(delimiter) {
            cells.push(Cell { text: remainder[after..after + end].into(), role, bold: true });
            remainder = &remainder[after + end + delimiter.len()..];
        } else {
            cells.push(span(&remainder[at..after], role));
            remainder = &remainder[after..];
        }
    }
    cells
}

pub fn clip(text: &str, limit: usize) -> String {
    if width(text) <= limit { return text.into(); }
    if limit == 0 { return String::new(); }
    if limit == 1 { return "…".into(); }
    // The library slices only on grapheme boundaries; reserve the single-cell ellipsis.
    format!("{}…", text.unicode_truncate(limit - 1).0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn control_characters_and_wide_text_stay_inside_the_width() {
        assert_eq!((width("abc"), width("é"), UnicodeWidthChar::width('a'), width("❯ ")), (3, 1, Some(1), 2));
        let lines = wrap(&[span("several ordinary words\nabc\0 déf second", Role::Text)], 9);
        assert_eq!(lines[0][0].text, "several");
        assert_eq!(lines[1][0].text, "ordinary");
        assert!(lines.iter().all(|line| line.iter().map(|cell| width(&cell.text)).sum::<usize>() <= 9));
        let full = lines.iter().map(|row| row.iter().map(|cell| cell.text.as_str()).collect::<String>()).collect::<Vec<_>>().join("\n");
        assert!(full.contains("déf"), "{full}");
        let wide = wrap(&[span("abcd", Role::Muted), bold(" ef", Role::Accent)], 4);
        assert_eq!(wide.len(), 2);
        assert_eq!(wide[0].iter().map(|cell| width(&cell.text)).sum::<usize>(), 4);
        assert!(!lines.iter().flatten().any(|cell| cell.text.contains('\0')));
        assert_eq!(markdown("normal **bold**", Role::Text)[1].text, "bold");
        assert_eq!(clip("ééé", 3), "ééé");
        assert_eq!(clip("éééé", 3), "éé…");
    }
    #[test]
    fn an_indented_wrap_measures_every_row_without_losing_words() {
        let rows = wrap_indented(&[span("one two three four five six", Role::Text)], 12, 2);
        let plain = rows.iter().map(|row| row.iter().map(|cell| cell.text.as_str()).collect::<String>()).collect::<Vec<_>>();
        assert!(plain.len() > 1, "{plain:?}");
        assert!(plain[0].starts_with("one"), "{plain:?}");
        assert!(plain[1].starts_with("  "), "{plain:?}");
        assert!(rows.iter().all(|row| row.iter().map(|cell| width(&cell.text)).sum::<usize>() <= 12), "{plain:?}");
        assert_eq!(plain.join(" ").split_whitespace().collect::<Vec<_>>(), vec!["one","two","three","four","five","six"]);
    }
}
