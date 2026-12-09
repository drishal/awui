//! Word-level marks for an edit's changed lines, matching src/atui/words.ts.
//! Removed and added lines are paired in runs, then compared as whitespace,
//! words and individual punctuation. The line itself is preserved byte for byte.
use awui_view::model::{DiffKind, DiffRow};
use crate::text::{Cell, bold, span};
use crate::theme::Role;

/// The token table is n×m, so long lines become one changed run by design.
const MAX_TOKENS: usize = 160;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Segment { pub text: String, pub changed: bool }
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diff { pub before: Vec<Segment>, pub after: Vec<Segment> }

/// Compare two replacement lines through their longest common token sequence.
pub fn word_diff(before: &str, after: &str) -> Diff {
    let a = tokenize(before);
    let b = tokenize(after);
    if a.len() > MAX_TOKENS || b.len() > MAX_TOKENS { return whole(before, after); }
    // lcs[i][j] is the common length of a[i..] and b[j..].
    let mut lcs = vec![vec![0_usize; b.len() + 1]; a.len() + 1];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            lcs[i][j] = if a[i] == b[j] { lcs[i + 1][j + 1] + 1 } else { lcs[i + 1][j].max(lcs[i][j + 1]) };
        }
    }
    let mut keep_a = vec![false; a.len()];
    let mut keep_b = vec![false; b.len()];
    let (mut i, mut j) = (0, 0);
    while i < a.len() && j < b.len() {
        if a[i] == b[j] {
            keep_a[i] = true;
            keep_b[j] = true;
            i += 1;
            j += 1;
        } else if lcs[i + 1][j] >= lcs[i][j + 1] { i += 1; }
        else { j += 1; }
    }
    // Whitespace alone is not an anchor: a fully rewritten line stays one changed run.
    let anchored = |tokens: &[String], keep: &[bool]| keep.iter().enumerate().any(|(at, keep)| *keep && tokens[at].chars().any(|ch| !ch.is_whitespace()));
    if !anchored(&a, &keep_a) { return whole(before, after); }
    Diff { before: segments(&a, &keep_a), after: segments(&b, &keep_b) }
}

fn whole(before: &str, after: &str) -> Diff {
    Diff { before: vec![Segment { text: before.into(), changed: true }], after: vec![Segment { text: after.into(), changed: true }] }
}

fn segments(tokens: &[String], keep: &[bool]) -> Vec<Segment> {
    let mut out: Vec<Segment> = Vec::new();
    for (at, text) in tokens.iter().enumerate() {
        let changed = !keep[at];
        match out.last_mut() {
            Some(last) if last.changed == changed => last.text.push_str(text),
            _ => out.push(Segment { text: text.clone(), changed }),
        }
    }
    out
}

/// JavaScript's `\s|\w|[^\w\s]`, retaining UTF-16 surrogate units while scanning.
/// They can only join equal surrogate characters here, so conversion back to a
/// Rust string never drops paired non-BMP characters.
fn tokenize(line: &str) -> Vec<String> {
    let units: Vec<u16> = line.encode_utf16().collect();
    let mut tokens = Vec::new();
    let mut at = 0;
    while at < units.len() {
        let kind = if whitespace(units[at]) { 0 } else if word(units[at]) { 1 } else { 2 };
        let start = at;
        at += 1;
        while at < units.len() {
            let next = if whitespace(units[at]) { 0 } else if word(units[at]) { 1 } else { 2 };
            if next != kind { break; }
            at += 1;
        }
        tokens.push(String::from_utf16_lossy(&units[start..at]));
    }
    tokens
}

fn word(unit: u16) -> bool { unit < 128 && ((unit as u8).is_ascii_alphanumeric() || unit == u16::from(b'_')) }
fn whitespace(unit: u16) -> bool {
    matches!(unit, 0x0009..=0x000d | 0x0020 | 0x00a0 | 0x1680 | 0x2000..=0x200a | 0x2028 | 0x2029 | 0x202f | 0x205f | 0x3000 | 0xfeff)
}

/// Measure pairs, including unpaired lines, then mark only the changed runs bold.
pub fn rows(lines: &[DiffRow], width: usize) -> Vec<Vec<Cell>> {
    let mut out = Vec::new();
    for (row, segments) in lines.iter().zip(paired(lines)) {
        let (mark, role) = match row.kind { DiffKind::Add => ("+", Role::Ok), DiffKind::Remove => ("-", Role::Danger), DiffKind::Context => (" ", Role::Muted), DiffKind::Hunk => ("…", Role::Muted) };
        let mut cells = vec![span("    ", Role::Muted), span(mark, role), span(" ", Role::Muted)];
        for segment in segments {
            let cell = if segment.changed { bold(&segment.text, Role::Accent) } else { span(&segment.text, role) };
            cells.push(cell);
        }
        out.extend(crate::text::wrap_indented(&cells, width, 6));
    }
    out
}

pub fn paired(lines: &[DiffRow]) -> Vec<Vec<Segment>> {
    let mut out = lines.iter().map(|row| vec![Segment { text: row.text.clone(), changed: !matches!(row.kind, DiffKind::Context | DiffKind::Hunk) }]).collect::<Vec<_>>();
    let mut at = 0;
    while at < lines.len() {
        if lines[at].kind != DiffKind::Remove { at += 1; continue; }
        let first_add = (at..lines.len()).find(|index| lines[*index].kind != DiffKind::Remove).unwrap_or(lines.len());
        let after = (first_add..lines.len()).find(|index| lines[*index].kind != DiffKind::Add).unwrap_or(lines.len());
        for pair in 0..(first_add - at).min(after - first_add) {
            let diff = word_diff(&lines[at + pair].text, &lines[first_add + pair].text);
            out[at + pair] = diff.before;
            out[first_add + pair] = diff.after;
        }
        at = after;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::width;

    fn changed(segments: &[Segment]) -> String { segments.iter().filter(|segment| segment.changed).map(|segment| segment.text.as_str()).collect() }

    #[test]
    fn replacement_marks_just_its_words_not_whole_lines() {
        let diff = word_diff("const total = price * qty;", "const total = price * quantity;");
        assert_eq!(changed(&diff.before), "qty");
        assert_eq!(changed(&diff.after), "quantity");
        let diff = word_diff("alpha beta", "gamma delta");
        assert_eq!(diff.before, vec![Segment { text: "alpha beta".into(), changed: true }]);
        let diff = word_diff("let a = 2;", "let b = 3;");
        assert_eq!(changed(&diff.before), "a2");
        assert_eq!(changed(&diff.after), "b3");
    }

    #[test]
    fn unicode_and_the_token_cap_are_bounded_and_lossless() {
        let diff = word_diff("let café = 1; // 😀", "let café = 2; // 😀");
        assert_eq!(changed(&diff.before), "1");
        assert_eq!(diff.before.iter().map(|segment| segment.text.as_str()).collect::<String>(), "let café = 1; // 😀");
        let long = "a ".repeat(161);
        assert_eq!(word_diff(&long, &long).before, vec![Segment { text: long.clone(), changed: true }]);
        assert_eq!(word_diff("  ", " ").before, vec![Segment { text: "  ".into(), changed: true }]);
        assert_eq!(word_diff("", "").before, vec![Segment { text: String::new(), changed: true }]);
    }

    #[test]
    fn edit_rows_draw_add_remove_and_context_with_word_marks() {
        let lines = vec![
            DiffRow { kind: DiffKind::Context, old: 1, new: 1, text: "const x = 1;".into() },
            DiffRow { kind: DiffKind::Remove, old: 2, new: 0, text: "const total = qty;".into() },
            DiffRow { kind: DiffKind::Add, old: 0, new: 2, text: "const total = quantity;".into() },
            DiffRow { kind: DiffKind::Hunk, old: 0, new: 0, text: "more lines".into() },
        ];
        let rows = rows(&lines, 100);
        assert!(rows.iter().flatten().any(|cell| cell.bold && cell.text == "qty"));
        assert!(rows.iter().flatten().any(|cell| cell.bold && cell.text == "quantity"));
        assert!(rows.iter().flatten().any(|cell| cell.text.contains("+")));
        assert!(rows.iter().flatten().any(|cell| cell.text.contains("-")));
        assert!(rows.iter().all(|row| row.iter().map(|cell| width(&cell.text)).sum::<usize>() <= 100));
    }
}
