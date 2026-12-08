//! Find in chat, the pure half (`src/web/find.ts`): where a query matches without overlapping,
//! the one-line snippet around a match, and which match is next when stepping.
//!
//! The web paints matches with the CSS Custom Highlight API and walks the DOM; this client has
//! no DOM, so the helpers here are what both need and nothing more. Matching is
//! case-insensitive and never overlapping, a snippet stops at the match's own line so a folded
//! call's row never runs into the next, and markdown marks are stripped because a snippet is
//! drawn as plain text.

/// Where `needle` starts in `haystack`, case-insensitively, without overlaps.
pub fn offsets(haystack: &str, needle: &str) -> Vec<usize> {
    let q = needle.to_lowercase();
    if q.is_empty() {
        return Vec::new();
    }
    let h = haystack.to_lowercase();
    let mut out = Vec::new();
    let mut at = h.find(&q);
    while let Some(found) = at {
        out.push(found);
        at = h[found + q.len()..].find(&q).map(|next| found + q.len() + next);
    }
    out
}

/// A line of `text` around its first match of `needle`, `radius` characters either side,
/// whitespace folded to single spaces and markdown marks taken out.
pub fn snippet(text: &str, needle: &str, radius: usize) -> String {
    let Some(at) = offsets(text, needle).first().copied() else { return String::new() };
    // The window stops at the match's own line: a work fold's calls are one line each, so a
    // snippet never runs on into the next call.
    let line_start = text[..at].rfind('\n').map(|nl| nl + 1).unwrap_or(0);
    let line_end = text[at + needle.len()..].find('\n').map(|nl| at + needle.len() + nl).unwrap_or(text.len());
    let from = line_start.max(at.saturating_sub(radius));
    let to = line_end.min(at + needle.len() + radius);
    let flat: String = text[from..to].split_whitespace().collect::<Vec<_>>().join(" ");
    let flat = flat.replace("**", "").replace("__", "").replace('`', "");
    let flat = flat.trim().to_string();
    format!("{}{flat}{}", if from > line_start { "…" } else { "" }, if to < line_end { "…" } else { "" })
}

/// The next match to show from `current`, wrapping around; -1 when there are none.
pub fn step(current: i64, count: i64, forward: bool) -> i64 {
    if count == 0 {
        return -1;
    }
    if current < 0 {
        return if forward { 0 } else { count - 1 };
    }
    if forward {
        (current + 1) % count
    } else {
        (current - 1 + count) % count
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matching_is_case_insensitive_and_never_overlaps() {
        assert_eq!(offsets("Find the find, FIND", "find"), vec![0, 9, 15]);
        // "aa" in "aaaa" is two matches, not three: the first consumes its characters.
        assert_eq!(offsets("aaaa", "aa"), vec![0, 2]);
        assert_eq!(offsets("anything", ""), Vec::<usize>::new());
        assert_eq!(offsets("nothing", "zzz"), Vec::<usize>::new());
    }

    #[test]
    fn a_snippet_stops_at_its_own_line_and_marks_what_it_cut() {
        let text = "first line\nsecond line has the needle here\nthird line";
        // A small radius cuts both ends and says so.
        let tight = snippet(text, "needle", 4);
        assert!(tight.starts_with('…') && tight.ends_with('…'), "both ends were cut: {tight}");
        // A wider one keeps the words around the match, and still stops at the line's end.
        let wide = snippet(text, "needle", 40);
        assert!(wide.contains("the needle here"), "{wide}");
        assert!(!wide.contains("first line") && !wide.contains("third line"), "the snippet stays on its line: {wide}");
        // A match at the very start of its line leaves no leading ellipsis.
        assert!(!snippet("needle at the start", "needle", 4).starts_with('…'));
    }

    #[test]
    fn a_snippet_is_plain_text_and_never_crosses_a_line() {
        let text = "**bold** `code`\nnext line";
        let cut = snippet(text, "bold", 40);
        assert_eq!(cut, "bold code", "marks are stripped and the next line is not taken");
    }

    #[test]
    fn stepping_wraps_at_both_ends_and_starts_from_either_direction() {
        assert_eq!(step(-1, 3, true), 0);
        assert_eq!(step(-1, 3, false), 2);
        assert_eq!(step(2, 3, true), 0, "past the last match is the first");
        assert_eq!(step(0, 3, false), 2, "before the first match is the last");
        assert_eq!(step(5, 0, true), -1, "no matches, nothing to show");
    }
}
