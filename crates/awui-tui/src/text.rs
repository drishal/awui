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
    /// An OSC 8 target written at flush time, never admitted as input text.
    pub link: Option<String>,
}

pub fn span(text: &str, role: Role) -> Cell { Cell { text: text.into(), role, bold: false, link: None } }
pub fn bold(text: &str, role: Role) -> Cell { Cell { text: text.into(), role, bold: true, link: None } }
/// A fenced-code span; its row carries the code face.
pub fn code(text: &str, role: Role) -> Cell { Cell { text: text.into(), role, bold: false, link: None } }

pub fn style(theme: &Theme, role: Role, bold: bool) -> Style {
    let mut style = Style::default();
    if let Some(color) = theme.colour(role) { style = style.fg(color); }
    if let Some(color) = theme.background_for(role) { style = style.bg(color); }
    if bold { style = style.add_modifier(Modifier::BOLD); }
    style
}

pub fn width(text: &str) -> usize { UnicodeWidthStr::width(text) }

#[derive(Clone)]
struct Glyph { ch: char, role: Role, bold: bool, link: Option<String> }

fn row(glyphs: &[Glyph]) -> Vec<Cell> {
    let mut cells: Vec<Cell> = Vec::new();
    for glyph in glyphs {
        if let Some(last) = cells.last_mut().filter(|cell| cell.role == glyph.role && cell.bold == glyph.bold && cell.link == glyph.link) { last.text.push(glyph.ch); }
        else { cells.push(Cell { text: glyph.ch.to_string(), role: glyph.role, bold: glyph.bold, link: glyph.link.clone() }); }
    }
    cells
}

/// Wrap on word boundaries when possible. A hard break of a long word moves its
/// glyph onto the next line; it never disappears at that boundary.
pub fn wrap(parts: &[Cell], limit: usize) -> Vec<Vec<Cell>> { wrap_indented(parts, limit, 0) }

/// Reserve the continuation indent inside each row so a long answer never
/// outruns the terminal. `indent = 0` leaves all existing rows unchanged.
pub fn wrap_indented(parts: &[Cell], limit: usize, indent: usize) -> Vec<Vec<Cell>> {
    if limit == 0 { return Vec::new(); }
    let indent = indent.min(limit - 1);
    let mut lines: Vec<Vec<Cell>> = Vec::new();
    let mut current: Vec<Glyph> = Vec::new();
    // An empty row stays empty: padding it would only add cells nobody sees.
    let push = |lines: &mut Vec<Vec<Cell>>, glyphs: &[Glyph]| {
        let mut output = row(glyphs);
        if indent > 0 && !lines.is_empty() && !output.is_empty() { output.insert(0, span(&" ".repeat(indent), Role::Muted)); }
        lines.push(output);
    };
    let measure = |glyphs: &[Glyph]| glyphs.iter().map(|glyph| UnicodeWidthChar::width(glyph.ch).unwrap_or(0)).sum::<usize>();
    for part in parts {
        for character in part.text.chars() {
            if character == '\n' { push(&mut lines, &std::mem::take(&mut current)); continue; }
            for _ in 0..if character == '\t' { 4 } else { 1 } {
                let ch = if character.is_control() { ' ' } else { character };
                let room = if lines.is_empty() { limit } else { limit - indent };
                if measure(&current) + UnicodeWidthChar::width(ch).unwrap_or(0) > room {
                    if ch == ' ' { push(&mut lines, &std::mem::take(&mut current)); continue; }
                    // Leading spaces are not a word boundary, so a long word after them breaks where it is.
                    let word = current.iter().position(|glyph| glyph.ch != ' ').unwrap_or(0);
                    let rest = match current.iter().rposition(|glyph| glyph.ch == ' ').filter(|at| *at > word) {
                        Some(at) => { let rest = current.split_off(at + 1); while current.last().is_some_and(|glyph| glyph.ch == ' ') { current.pop(); } rest }
                        None => Vec::new(),
                    };
                    push(&mut lines, &current);
                    current = rest;
                    // A word that filled the wider first row can be too long for an indented one.
                    while measure(&current) + UnicodeWidthChar::width(ch).unwrap_or(0) > limit - indent && !current.is_empty() {
                        let mut fit = current.len();
                        while fit > 1 && measure(&current[..fit]) > limit - indent { fit -= 1; }
                        let tail = current.split_off(fit);
                        push(&mut lines, &current);
                        current = tail;
                    }
                }
                current.push(Glyph { ch, role: part.role, bold: part.bold, link: part.link.clone() });
            }
        }
    }
    if !current.is_empty() || lines.is_empty() { push(&mut lines, &current); }
    lines
}

pub fn clip(text: &str, limit: usize) -> String {
    if width(text) <= limit { return text.into(); }
    if limit == 0 { return String::new(); }
    if limit == 1 { return "…".into(); }
    // The library slices only on grapheme boundaries; reserve the single-cell ellipsis.
    format!("{}…", text.unicode_truncate(limit - 1).0)
}

/// Cells on one row: tabs and control characters made plain, and an ellipsis where the row ends early.
pub fn fit(cells: &[Cell], limit: usize) -> Vec<Cell> {
    let clean = cells.iter().map(|cell| Cell { text: cell.text.replace('\t', "    ").replace(char::is_control, " "), ..cell.clone() }).collect::<Vec<_>>();
    if clean.iter().map(|cell| width(&cell.text)).sum::<usize>() <= limit { return clean; }
    let mut left = limit;
    let mut out = Vec::new();
    for mut cell in clean {
        let wide = width(&cell.text);
        // The last cell that fits gives one column to the ellipsis, which says there was more.
        if wide >= left { cell.text = if wide == left { clip(&format!("{}  ", cell.text), left) } else { clip(&cell.text, left) }; out.push(cell); break; }
        left -= wide;
        out.push(cell);
    }
    out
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
        assert_eq!(clip("ééé", 3), "ééé");
        assert_eq!(clip("éééé", 3), "éé…");
        let row = |limit| fit(&[span("ab\t", Role::Muted), span("cd\0e", Role::Text)], limit).iter().map(|cell| cell.text.clone()).collect::<String>();
        assert_eq!((row(10).as_str(), row(8).as_str(), row(6).as_str()), ("ab    cd e", "ab    c…", "ab   …"));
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
        let long = wrap_indented(&[span("a abcdefghijk1234567", Role::Text)], 12, 4);
        let long = long.iter().map(|row| row.iter().map(|cell| cell.text.trim()).collect::<String>()).collect::<Vec<_>>();
        assert_eq!(long.concat(), "aabcdefghijk1234567", "{long:?}");
    }
}
