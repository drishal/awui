//! The words a diff body needs, ported from `src/web/components/ToolBody.tsx`'s
//! `DiffView`: the changed middle of a removed/added pair (`changedSpan`,
//! `wordMarks`), the line count past which a diff starts folded
//! (`FOLDED_LINES`), the widest line number's digit count, and a typed call's
//! diff lines read off its protocol record. Drawing stays in the clients.
//!
//! Spans are char indexes, where the web's are UTF-16 code units: the marks
//! only ever slice the same line they were measured on, so a client cuts its
//! own text at char boundaries and both agree on every BMP line.

use crate::turns::ToolItem;
use crate::unified_diff::{DiffKind, DiffLine};

/// Lines past this many start folded behind "Show all" (`FOLDED_LINES`).
pub const FOLDED_LINES: usize = 400;

/// The changed middle of a removed/added pair (`changedSpan`): the shared
/// head length, and where the differing run ends on each side. Only worth
/// marking when most of the line is shared (head + tail ≥ 35% of the longer).
pub fn changed_span(a: &str, b: &str) -> Option<(usize, usize, usize)> {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut head = 0;
    while head < a.len() && head < b.len() && a[head] == b[head] {
        head += 1;
    }
    let mut tail = 0;
    while tail < a.len() - head && tail < b.len() - head && a[a.len() - 1 - tail] == b[b.len() - 1 - tail] {
        tail += 1;
    }
    if ((head + tail) as f64) < (a.len().max(b.len()) as f64) * 0.35 {
        return None;
    }
    Some((head, a.len() - tail, b.len() - tail))
}

/// Per line: the [start, end) char span of the words that changed, for lines
/// paired across a removal and an addition (`wordMarks`). Aligned with
/// `lines`; a side whose changed run is empty (a pure insertion) has no mark.
pub fn word_marks(lines: &[DiffLine]) -> Vec<Option<(usize, usize)>> {
    let mut marks = vec![None; lines.len()];
    let mut i = 0;
    while i < lines.len() {
        if lines[i].kind != DiffKind::Del {
            i += 1;
            continue;
        }
        let del_start = i;
        while i < lines.len() && lines[i].kind == DiffKind::Del {
            i += 1;
        }
        let add_start = i;
        while i < lines.len() && lines[i].kind == DiffKind::Add {
            i += 1;
        }
        let pairs = (add_start - del_start).min(i - add_start);
        for k in 0..pairs {
            let (a, b) = (&lines[del_start + k], &lines[add_start + k]);
            let Some(span) = changed_span(&a.text, &b.text) else { continue };
            if span.1 > span.0 {
                marks[del_start + k] = Some((span.0, span.1));
            }
            if span.2 > span.0 {
                marks[add_start + k] = Some((span.0, span.2));
            }
        }
    }
    marks
}

/// How many of `total` lines a diff draws: all when expanded, else the fold.
pub fn shown_count(total: usize, expanded: bool) -> usize {
    if expanded { total } else { total.min(FOLDED_LINES) }
}

/// The number gutter's digit count: the widest line number in the diff,
/// at least two (`DiffView`'s `--diff-digits`), so the column is one width
/// on every row.
pub fn gutter_digits(lines: &[DiffLine]) -> usize {
    lines.iter().filter_map(|line| line.line).map(|n| n.to_string().len()).max().unwrap_or(0).max(2)
}

/// A typed call's diff lines (`item.diff.lines` on the wire), when it carries
/// any. The folded model keeps these only as numbered rows, so a body that
/// needs gap rows and one gutter reads them here.
pub fn diff_lines_of(item: &ToolItem) -> Option<Vec<DiffLine>> {
    let lines = item.diff.as_ref()?.extra.get("lines")?;
    let lines: Vec<DiffLine> = serde_json::from_value(lines.clone()).ok()?;
    (!lines.is_empty()).then_some(lines)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn line(kind: DiffKind, text: &str) -> DiffLine {
        DiffLine { kind, text: text.into(), line: None }
    }

    #[test]
    fn recorded_showcase_pairs_mark_only_the_shared_middle() {
        // `show-1` in tests/fixtures/chats/showcase.json, the web's recorded edit.
        let lines = vec![
            line(DiffKind::Ctx, "import { listen, log } from \"./net\";"),
            line(DiffKind::Del, "const port = 3000;"),
            line(DiffKind::Add, "const port = Number(process.env.PORT ?? 3000);"),
            line(DiffKind::Ctx, "const host = \"localhost\";"),
            line(DiffKind::Del, "listen(port);"),
            line(DiffKind::Add, "listen(port, host);"),
            line(DiffKind::Add, "log(`listening on ${host}:${port}`);"),
            line(DiffKind::Gap, ""),
            line(DiffKind::Ctx, "export {};"),
        ];
        let marks = word_marks(&lines);
        // The port line mostly changed: under the web's 35% rule nothing is marked.
        assert_eq!(marks[1], None);
        assert_eq!(marks[2], None);
        // The listen line kept its head and tail: the removal's run is empty
        // (a pure insertion), the addition's ", host" is marked.
        assert_eq!(marks[4], None);
        assert_eq!(marks[5], Some((11, 17)));
        assert_eq!(&lines[5].text.chars().skip(11).take(6).collect::<String>(), ", host");
        // Unpaired additions and every other kind carry no mark.
        assert_eq!(marks[6], None);
        assert_eq!(marks[0], None);
        assert_eq!(marks[7], None);
        assert_eq!(marks[8], None);
    }

    #[test]
    fn a_rewritten_middle_marks_both_sides_and_unpaired_runs_stay_plain() {
        let lines = vec![
            line(DiffKind::Del, "return a + b;"),
            line(DiffKind::Del, "gone entirely, no partner line at all here"),
            line(DiffKind::Add, "return a - b;"),
        ];
        let marks = word_marks(&lines);
        assert_eq!(marks[0], Some((9, 10)));
        assert_eq!(marks[2], Some((9, 10)));
        assert_eq!(marks[1], None, "the second removal has no paired addition");
    }

    #[test]
    fn the_fold_and_gutter_follow_the_web_numbers() {
        assert_eq!(shown_count(450, false), 400);
        assert_eq!(shown_count(450, true), 450);
        assert_eq!(shown_count(12, false), 12);
        let mut lines = vec![line(DiffKind::Ctx, "x")];
        lines[0].line = Some(40);
        assert_eq!(gutter_digits(&lines), 2);
        lines[0].line = Some(1000);
        assert_eq!(gutter_digits(&lines), 4);
        assert_eq!(gutter_digits(&[line(DiffKind::Gap, "…")]), 2);
    }

    #[test]
    fn typed_lines_read_off_the_recorded_item() {
        let mut item = ToolItem::new("show-1", "edit", "edit");
        item.diff = Some(serde_json::from_value(json!({
            "added": 1, "removed": 1,
            "lines": [
                {"kind": "hunk", "text": "src/a.ts"},
                {"kind": "gap", "text": ""},
                {"kind": "del", "line": 3, "text": "old();"},
                {"kind": "add", "line": 3, "text": "new();"}
            ]
        })).unwrap());
        let lines = diff_lines_of(&item).unwrap();
        assert_eq!(lines.len(), 4);
        assert_eq!(lines[0].kind, DiffKind::Hunk);
        assert_eq!(lines[1].kind, DiffKind::Gap);
        assert_eq!(lines[3].line, Some(3));
        assert!(diff_lines_of(&ToolItem::new("x", "edit", "edit")).is_none());
    }
}
