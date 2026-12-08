//! Markdown lists in the composer, ported from `src/web/list-continue.ts`: Enter on a list item
//! starts the next one (a number counts up, a task box comes back empty), Enter on an empty item
//! ends the list, and Tab / Shift+Tab indent and outdent the items the selection touches. Carets
//! and selection offsets are JavaScript UTF-16 code-unit indices.

use serde::{Deserialize, Serialize};

use crate::strings::{trim_js, trim_js_start, utf16_len, utf16_slice};

/// One item's marker, matching `/^(\s*)([-*+]|(\d+)([.)]))(\s+)(\[[ xX]\]\s+)?/`.
struct Item<'a> {
    indent: &'a str,
    bullet: &'a str,
    number: Option<&'a str>,
    delimiter: &'a str,
    task: bool,
    length: usize,
}

fn item(line: &str) -> Option<Item<'_>> {
    let indent_end = line.find(|c: char| !c.is_whitespace() && c != '\u{feff}').unwrap_or(line.len());
    let indent = &line[..indent_end];
    let mut at = indent_end;
    let bullet_at = at;
    let digit_at = at;
    let mut digits = 0;
    while line[at..].chars().next().is_some_and(|c| c.is_ascii_digit()) {
        at += 1;
        digits += 1;
    }
    let number = (digits > 0).then(|| &line[digit_at..at]);
    let delimiter = if digits > 0 {
        let c = line[at..].chars().next()?;
        if c != '.' && c != ')' { return None; }
        at += 1;
        &line[at - 1..at]
    } else {
        ""
    };
    if digits == 0 {
        let c = line[at..].chars().next()?;
        if !matches!(c, '-' | '*' | '+') { return None; }
        at += c.len_utf8();
    }
    // `bullet` is the marker, not the following whitespace: a task starts at the next `[`.
    let bullet = &line[bullet_at..at];
    let separator_at = at;
    while let Some(c) = line[at..].chars().next() {
        if !crate::strings::is_js_whitespace(c) { break; }
        at += c.len_utf8();
    }
    if at == separator_at { return None; }
    let task = line[at..].strip_prefix('[').and_then(|rest| {
        let mut chars = rest.chars();
        (matches!(chars.next(), Some(' ' | 'x' | 'X')) && rest[1..].starts_with(']')).then_some(rest)
    });
    let task = if let Some(rest) = task {
        let mut end = 2;
        let mut spaces = 0;
        while let Some(c) = rest[end..].chars().next() {
            if !crate::strings::is_js_whitespace(c) { break; }
            end += c.len_utf8();
            spaces += 1;
        }
        if spaces > 0 {
            at += '['.len_utf8() + end;
            true
        } else {
            false
        }
    } else {
        false
    };
    Some(Item { indent, bullet, number, delimiter, task, length: utf16_len(&line[..at]) })
}

/// The bounds of the line at a UTF-16 offset. JavaScript's negative `lastIndexOf` position is zero,
/// so a caret at the start still searches the first character for a newline.
fn line_bounds(text: &str, at: usize) -> (usize, usize) {
    let units: Vec<u16> = text.encode_utf16().collect();
    let at = at.min(units.len());
    let before = &units[..if at == 0 { 1 } else { at }.min(units.len())];
    let start = before.iter().rposition(|unit| *unit == u32::from('\n') as u16).map_or(0, |at| at + 1);
    let end = at + units[at..].iter().position(|unit| *unit == u32::from('\n') as u16).unwrap_or(units.len() - at);
    (start, end)
}

/// Number's decimal spelling for the integer strings a list marker can hold.
fn next_number(number: &str) -> String {
    // The marker grammar uses only largest-integer decimal strings; JS turns one past the double range into Infinity.
    let parsed = if number.len() > 309 || number.len() == 309 && number.chars().next() > Some('1') { f64::INFINITY } else { number.parse::<f64>().unwrap_or(f64::INFINITY) };
    crate::words::js_number_to_string(parsed + 1.0)
}

/// The text and caret after Enter at `caret`, or `None` outside a list item (`continueList`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContinueList {
    pub text: String,
    pub caret: usize,
}

/// Continue a list at the caret, or finish it when the caret's item has no text.
pub fn continue_list(text: &str, caret: usize) -> Option<ContinueList> {
    let (start, end) = line_bounds(text, caret);
    let line = utf16_slice(text, start, end);
    let item = item(&line)?;
    if caret < start.saturating_add(item.length) { return None; }
    // An empty item: the list ends, and the line is left blank.
    if trim_js(&utf16_slice(&line, item.length, utf16_len(&line))).is_empty() {
        return Some(ContinueList { text: format!("{}{}", utf16_slice(text, 0, start), utf16_slice(text, end, utf16_len(text))), caret: start });
    }
    let next_bullet = item.number.map_or_else(|| item.bullet.to_string(), |number| format!("{}{}", next_number(number), item.delimiter));
    let mut insert = format!("\n{}{}", item.indent, next_bullet);
    insert.push(' ');
    if item.task { insert.push_str("[ ] "); }
    let joined = format!("{}{}{}", utf16_slice(text, 0, caret), insert, utf16_slice(text, caret, utf16_len(text)));
    Some(ContinueList { text: joined, caret: caret.saturating_add(utf16_len(&insert)) })
}

/// The text and selection after an indent or outdent (`{text, from, to}` in the web).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IndentList {
    pub text: String,
    pub from: usize,
    pub to: usize,
}

fn moved(at: usize, shift: isize, first: usize) -> usize {
    let at = if shift < 0 { at.saturating_sub(shift.unsigned_abs()) } else { at.saturating_add(shift as usize) };
    at.max(first)
}

/// Indent or outdent the selection's list items by two spaces. `None` leaves Tab its usual job.
pub fn indent_list(text: &str, from: usize, to: usize, outdent: bool) -> Option<IndentList> {
    let first = line_bounds(text, from).0;
    let last = line_bounds(text, to).1;
    let lines = utf16_slice(text, first, last);
    if !lines.split('\n').any(|line| item(line).is_some()) { return None; }
    let mut shift_from = 0isize;
    let mut shift_to = 0isize;
    let out = lines.split('\n').enumerate().map(|(i, line)| {
        if item(line).is_none() { return line.to_string(); }
        // Outdent measures the whitespace before the item's marker, exactly as trimStart does.
        let indentation = utf16_len(line) - utf16_len(trim_js_start(line));
        let delta: isize = if outdent { -(indentation.min(2) as isize) } else { 2 };
        if i == 0 { shift_from = delta; }
        shift_to += delta;
        if outdent {
            if delta == 0 { line.to_string() } else { utf16_slice(line, delta.unsigned_abs(), utf16_len(line)) }
        } else {
            format!("  {line}")
        }
    }).collect::<Vec<_>>().join("\n");
    let next = format!("{}{}{}", utf16_slice(text, 0, first), out, utf16_slice(text, last, utf16_len(text)));
    Some(IndentList { text: next, from: moved(from, shift_from, first), to: moved(to, shift_to, first) })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn continued(text: &str, caret: usize, result: &str, at: usize) {
        assert_eq!(continue_list(text, caret), Some(ContinueList { text: result.into(), caret: at }));
    }

    #[test]
    fn reads_bullets_without_eating_the_separator() {
        let parsed = item("- [x] done").unwrap();
        assert_eq!(parsed.bullet, "-");
        assert!(item("- [x] done").is_some());
        assert_eq!(parsed.length, 6);
    }

    #[test]
    fn continues_bullets_numbers_and_task_boxes_and_ends_the_list_on_an_empty_item() {
        continued("- one", 5, "- one\n- ", 8);
        continued("  9. nine", 9, "  9. nine\n  10. ", 16);
        continued("- [x] done", 10, "- [x] done\n- [ ] ", 17);
        continued("- one\n- ", 8, "- one\n", 6);
        assert_eq!(continue_list("not a list", 10), None);
        // A caret inside the marker is not the item's text.
        assert_eq!(continue_list("- one", 1), None);
    }

    #[test]
    fn indents_and_outdents_the_list_items_a_selection_touches_and_leaves_other_text_to_tab() {
        assert_eq!(indent_list("- a\n- b", 0, 7, false), Some(IndentList { text: "  - a\n  - b".into(), from: 2, to: 11 }));
        assert_eq!(indent_list("  - a", 5, 5, true), Some(IndentList { text: "- a".into(), from: 3, to: 3 }));
        assert_eq!(indent_list("plain", 0, 5, false), None);
    }
}
