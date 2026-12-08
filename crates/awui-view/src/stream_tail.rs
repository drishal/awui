//! The tail of a Markdown answer still arriving, ported from `src/web/stream-tail.ts`. A marker
//! the stream is part-way through is held back or completed, so a run never draws raw asterisks
//! where words will be bold. Pure and only for streaming text: a settled answer renders verbatim.

/// How many of `marker` a text holds, without counting the same characters twice (`***` is one `**`).
fn count_of(text: &str, marker: &str) -> usize {
    let mut count = 0;
    let mut at = 0;
    while let Some(found) = text[at..].find(marker) {
        count += 1;
        at += found + marker.len();
    }
    count
}

/// The web's `$`-anchored alternation chooses the longest matching run, and can start part-way
/// through a longer run. Code fences start as far left as possible; a stroke or other count chooses
/// the leftmost starting position that leaves a legal final run.
fn trailing_run(text: &str) -> Option<&str> {
    let base = text.char_indices().rev().find(|(_, c)| !"* _`~".contains(*c)).map_or(0, |(at, c)| at + c.len_utf8());
    for at in text[base..].char_indices().map(|(at, _)| base + at).chain(std::iter::once(text.len())) {
        let run = &text[at..];
        // The alternation prefers three stars/underscores, then two, then one; other marks are pairs or one.
        let allowed = match run.len() {
            3 => run == "***" || run == "___",
            2 => ["**", "__", "``", "~~"].contains(&run),
            1 => ["*", "_", "`"].contains(&run),
            _ => false,
        };
        if allowed { return Some(run); }
    }
    None
}

/// The delimiter a trailing run would close: a code span pairs with its own fence, `***` and `___`
/// with the pair they start, the rest with themselves.
fn marker_of(run: &str) -> &str {
    if run.starts_with('`') { return run; }
    if run.starts_with("**") || run.starts_with("__") || run.starts_with("~~") { return &run[..2]; }
    &run[..run.chars().next().map_or(0, char::len_utf8)]
}

/// The text with its code removed (a fence, closed or still open, and inline code, closed or open).
fn outside_code(text: &str) -> String {
    let mut out = String::new();
    let mut at = 0;
    while let Some(relative) = text[at..].find("```") {
        let start = at + relative;
        out.push_str(&text[at..start]);
        let body = start + 3;
        at = text[body..].find("```").map_or(text.len(), |end| body + end + 3);
    }
    out.push_str(&text[at..]);
    let fenced = out;
    let mut plain = String::new();
    let mut at = 0;
    while let Some(relative) = fenced[at..].find('`') {
        let start = at + relative;
        plain.push_str(&fenced[at..start]);
        let body = start + 1;
        at = fenced[body..].find(|c| c == '`' || c == '\n').map_or(fenced.len(), |end| {
            body + end + if fenced[body + end..].starts_with('`') { 1 } else { 0 }
        });
    }
    plain.push_str(&fenced[at..]);
    plain
}

/// The text to render while it streams: a trailing marker run that nothing opens is dropped, one
/// that closes a span is kept, and a bold span still open is closed for this frame (`streamTail`).
pub fn stream_tail(text: &str) -> String {
    let mut body = text;
    if let Some(run) = trailing_run(text) {
        let head = &text[..text.len() - run.len()];
        // An odd count of the marker before the run means it closes; an even one means nothing opened it.
        if count_of(head, marker_of(run)) % 2 == 0 { body = head; }
    }
    // Bold is the span that most often reaches the tail mid-word; closing it prevents flashing "**".
    if count_of(&outside_code(body), "**") % 2 == 1 { format!("{body}**") } else { body.into() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closes_a_bold_span_that_is_still_arriving_and_holds_back_a_lone_asterisk() {
        assert_eq!(stream_tail("a **b"), "a **b**");
        assert_eq!(stream_tail("**bold"), "**bold**");
        assert_eq!(stream_tail("x *"), "x ");
        assert_eq!(stream_tail("*"), "");
    }

    #[test]
    fn keeps_a_span_that_the_tail_closes_a_finished_line_is_the_same_line() {
        for closed in ["a **b**", "a *b*", "a `code`", "a ~~struck~~", "a _ital_", "a __bold__", "a ``fenced``"] {
            assert_eq!(stream_tail(closed), closed);
        }
    }

    #[test]
    fn drops_a_trailing_marker_run_that_nothing_opened() {
        for (text, expected) in [("x `", "x "), ("x ``", "x "), ("x **", "x "), ("x ~~", "x "), ("x _", "x "), ("x __", "x "), ("x ***", "x ")] {
            assert_eq!(stream_tail(text), expected);
        }
    }

    #[test]
    fn leaves_text_with_no_marker_and_a_lone_tilde_alone() {
        for text in ["plain words, no markers.", "", "about ~5%", "2 * 3 = 6"] {
            assert_eq!(stream_tail(text), text);
        }
    }

    #[test]
    fn does_not_close_a_bold_span_that_is_really_inside_code() {
        assert_eq!(stream_tail("```js\nconst glob = \"**/*.ts\";\nconst t = 1;\n"), "```js\nconst glob = \"**/*.ts\";\nconst t = 1;\n");
        assert_eq!(stream_tail("```\n**\n```\nafter"), "```\n**\n```\nafter");
        assert_eq!(stream_tail("He wrote `**` there"), "He wrote `**` there");
        assert_eq!(stream_tail("`a` and **b"), "`a` and **b**");
    }

    #[test]
    fn keeps_a_bold_span_whose_closer_is_one_frame_away_and_leaves_a_lone_asterisk_alone() {
        assert_eq!(stream_tail("a **b*"), "a **b**");
        assert_eq!(stream_tail("a *b"), "a *b");
    }
}
