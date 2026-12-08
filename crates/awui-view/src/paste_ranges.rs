//! Where a long paste sits in the composer's draft (`src/web/paste-ranges.ts`). The draft keeps the pasted text
//! inline; these UTF-16 ranges remember which text is one chip. An edit before a range moves it, an edit inside or
//! across it drops it, and an ambiguous repeated-text edit drops rather than guesses.

use crate::strings::utf16_len;
use serde::{Deserialize, Serialize};

/// One pasted block: `length` UTF-16 code units of the draft from `start`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PasteRange { pub id: i64, pub start: i64, pub length: i64 }

/// A paste of at least this many lines becomes a chip.
pub const PASTE_MIN_LINES: usize = 10;
/// A paste of at least this many UTF-16 code units becomes a chip.
pub const PASTE_MIN_CHARS: usize = 1000;

/// The lines in a block; a newline at its end does not start another line.
pub fn paste_lines(text: &str) -> usize {
    let lines = text.split('\n').count();
    if text.ends_with('\n') { lines - 1 } else { lines }
}

/// Whether a paste is long enough to show as a chip.
pub fn is_long_paste(text: &str) -> bool { utf16_len(text) >= PASTE_MIN_CHARS || paste_lines(text) >= PASTE_MIN_LINES }

fn comma_number(mut n: usize) -> String {

    let mut parts = Vec::new();
    while n >= 1000 {
        parts.push(format!("{:03}", n % 1000));
        n /= 1000;
    }
    parts.push(n.to_string());
    parts.reverse();
    parts.join(",")
}

/// "Pasted 200 lines", or "Pasted 1.2k chars" for a block of few, long lines.
pub fn paste_label(text: &str) -> String {
    let lines = paste_lines(text);
    if lines >= PASTE_MIN_LINES { return format!("Pasted {} lines", comma_number(lines)); }
    let n = utf16_len(text);
    if n >= PASTE_MIN_CHARS {
        let tenths = (n as f64 / 100.0).round() as usize;
        let number = if tenths % 10 == 0 { (tenths / 10).to_string() } else { format!("{}.{}", tenths / 10, tenths % 10) };
        format!("Pasted {number}k chars")
    } else { format!("Pasted {n} chars") }
}

/// The ranges that still fit `text`: in order, inside it, nonempty, not overlapping.
pub fn usable_ranges(text: &str, ranges: &[PasteRange]) -> Vec<PasteRange> {
    let mut sorted = ranges.to_vec();
    sorted.sort_by_key(|range| range.start);
    let mut out = Vec::new();
    let mut end = 0;
    let text_len = utf16_len(text) as i64;
    for range in sorted {
        if range.length <= 0 || range.start < end || range.start + range.length > text_len { continue; }
        out.push(range);
        end = range.start + range.length;
    }
    out
}

/// `ranges` with one more, kept in stable start order.
pub fn add_range(ranges: &[PasteRange], range: PasteRange) -> Vec<PasteRange> {
    let mut out = ranges.to_vec();
    out.push(range);
    out.sort_by_key(|range| range.start);
    out
}

/// Replace text from `start` to `end` with `inserted` UTF-16 code units, moving untouched ranges and dropping touched ones.
pub fn shift_ranges(ranges: &[PasteRange], start: i64, end: i64, inserted: i64) -> Vec<PasteRange> {
    let delta = inserted - (end - start);
    ranges.iter().filter_map(|range| {
        if range.start + range.length <= start { Some(*range) }
        else if range.start >= end { Some(PasteRange { start: range.start + delta, ..*range }) }
        else { None }
    }).collect()
}

fn same_unit(a: &[u16], b: &[u16], ai: usize, bi: usize) -> bool { a.get(ai) == b.get(bi) }

/// The range result for a text diff. The two extreme edit readings must agree for a range to survive.
pub fn shift_ranges_diff(ranges: &[PasteRange], before: &str, after: &str) -> Vec<PasteRange> {
    if before == after { return ranges.to_vec(); }
    let a: Vec<u16> = before.encode_utf16().collect();
    let b: Vec<u16> = after.encode_utf16().collect();
    let max = a.len().min(b.len());
    let mut prefix = 0;
    while prefix < max && same_unit(&a, &b, prefix, prefix) { prefix += 1; }
    let mut suffix = 0;
    while suffix < max - prefix && same_unit(&a, &b, a.len() - 1 - suffix, b.len() - 1 - suffix) { suffix += 1; }
    let first = shift_ranges(ranges, prefix as i64, (a.len() - suffix) as i64, (b.len() - prefix - suffix) as i64);
    let mut tail = 0;
    while tail < max && same_unit(&a, &b, a.len() - 1 - tail, b.len() - 1 - tail) { tail += 1; }
    let mut head = 0;
    while head < max - tail && same_unit(&a, &b, head, head) { head += 1; }
    let second = shift_ranges(ranges, head as i64, (a.len() - tail) as i64, (b.len() - head - tail) as i64);
    first.into_iter().filter(|range| second.iter().any(|other| other.id == range.id && other.start == range.start)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn rows(n: usize) -> String { (1..=n).map(|i| format!("row {i}")).collect::<Vec<_>>().join("\n") }
    fn r(id: i64, start: i64, length: i64) -> PasteRange { PasteRange { id, start, length } }

    #[test]
    fn counts_lines_and_utf16_characters() {
        assert!(!is_long_paste(&rows(9)));
        assert!(is_long_paste(&rows(10)));
        assert!(!is_long_paste(&"x".repeat(999)));
        assert!(is_long_paste(&"x".repeat(1000)));
        assert_eq!(paste_lines(&format!("{}\n", rows(9))), 9);
        assert!(is_long_paste(&"😀".repeat(500)));
    }

    #[test]
    fn labels_by_lines_or_characters() {
        assert_eq!(paste_label(&rows(200)), "Pasted 200 lines");
        assert_eq!(paste_label(&rows(1200)), "Pasted 1,200 lines");
        assert_eq!(paste_label(&"x".repeat(1200)), "Pasted 1.2k chars");
        assert_eq!(paste_label(&"x".repeat(1000)), "Pasted 1k chars");
        assert_eq!(paste_label(&( "a".repeat(400) + "\n" + &"b".repeat(700))), "Pasted 1.1k chars");
    }

    #[test]
    fn shifts_drops_and_orders_ranges() {
        assert_eq!(shift_ranges(&[r(1, 10, 40)], 3, 3, 5), vec![r(1, 15, 40)]);
        assert_eq!(shift_ranges(&[r(1, 10, 40)], 2, 6, 0), vec![r(1, 6, 40)]);
        assert_eq!(shift_ranges(&[r(1, 10, 40)], 50, 50, 7), vec![r(1, 10, 40)]);
        assert_eq!(shift_ranges(&[r(1, 10, 40)], 10, 10, 1), vec![r(1, 11, 40)]);
        for edit in [(20, 20, 1), (25, 26, 0), (5, 15, 0), (45, 55, 2), (0, 100, 3)] {
            assert!(shift_ranges(&[r(1, 10, 40)], edit.0, edit.1, edit.2).is_empty());
        }
        let ranges = [r(1, 0, 10), r(2, 20, 10)];
        assert_eq!(shift_ranges(&ranges, 12, 12, 4), vec![r(1, 0, 10), r(2, 24, 10)]);
        assert_eq!(shift_ranges(&ranges, 5, 6, 0), vec![r(2, 19, 10)]);
        assert_eq!(add_range(&[r(2, 30, 5)], r(1, 0, 5)), vec![r(1, 0, 5), r(2, 30, 5)]);
        assert_eq!(usable_ranges("0123456789", &[r(2, 5, 10), r(1, 0, 4), r(3, 2, 3), r(4, 6, 0)]), vec![r(1, 0, 4)]);
    }

    #[test]
    fn diff_keeps_only_unambiguous_ranges() {
        let paste = rows(12);
        let before = format!("see {paste} now");
        let at = [r(1, 4, paste.encode_utf16().count() as i64)];
        assert_eq!(shift_ranges_diff(&at, &before, &format!("ok {before}")), vec![r(1, 7, paste.encode_utf16().count() as i64)]);
        assert_eq!(shift_ranges_diff(&at, &before, &format!("{before}!")), at);
        assert!(shift_ranges_diff(&at, &before, &before.replace("row 5", "row X")).is_empty());
        assert!(shift_ranges_diff(&at, &before, "see now").is_empty());
        assert_eq!(shift_ranges_diff(&at, &before, &before), at);
        let xs = "x".repeat(20);
        assert!(shift_ranges_diff(&[r(1, 0, 20)], &xs, &format!("x{xs}")).is_empty());
    }
}
