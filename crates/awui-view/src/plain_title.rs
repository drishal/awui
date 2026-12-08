//! A session title as plain words, ported from `src/web/plain-title.ts`.
//! Markdown removal is display-only: hidden bot envelopes lose their machine payload, an incomplete
//! envelope yields no text, and an ordinary title whose markers are its whole content keeps the original.

use crate::session_groups::{flatten_whitespace, replace_links, trim_js, trim_js_end};

const ENVELOPE_START: &str = "<<<AWUI_BOARD_CONTROL";
const ENVELOPE_END: &str = "AWUI_BOARD_CONTROL";

/// Drop the hidden Board envelope and put the remaining prompt on one line.
pub fn thread_title(title: &str) -> String {
    let mut text = title.to_string();
    while let Some(at) = text.find(ENVELOPE_START) {
        text = match text[at + ENVELOPE_START.len()..].find(ENVELOPE_END) {
            Some(end) => {
                let end = at + ENVELOPE_START.len() + end + ENVELOPE_END.len();
                format!("{} {}", &text[..at], &text[end..])
            }
            None => text[..at].into(),
        };
    }
    trim_js(&flatten_whitespace(&text)).into()
}

/// Return a thread title with inline Markdown removed, or the original when stripping empties it.
pub fn plain_title(title: &str) -> String {
    // Envelope JSON is not prose; do not apply Markdown passes inside it.
    let without_envelope = thread_title(title);
    let plain = replace_links(&without_envelope, false);
    let plain = strip_code_spans(&plain);
    let plain = strip_delimited(&plain, "**");
    let plain = strip_delimited(&plain, "__");
    let plain = strip_emphasis(&plain);
    let plain = strip_delimited(&plain, "~~");
    let plain = strip_leading_marker(&plain);
    let plain = flatten_whitespace(&plain);
    let plain = trim_js(&plain).to_string();
    if !plain.is_empty() {
        return plain.into();
    }
    if without_envelope != trim_js(&flatten_whitespace(title)) { String::new() } else { title.into() }
}

/// A code span must have an isolated opening and closing delimiter run. The text between them is
/// lazy, so the shortest closing run of exactly the opening length wins.
fn strip_code_spans(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(open) = rest.find('`') {
        if open > 0 && rest[..open].ends_with('`') { break; }
        let ticks = rest[open..].chars().take_while(|c| *c == '`').count();
        if rest[open + ticks..].starts_with('`') { break; }
        let mut end = open + ticks;
        let mut found = None;
        while let Some(next) = rest[end..].find('`') {
            let at = end + next;
            let count = rest[at..].chars().take_while(|c| *c == '`').count();
            if count == ticks && rest[..at].chars().next_back() != Some('`') && rest[at + count..].chars().next() != Some('`') && at > open + ticks {
                found = Some(at);
                break;
            }
            end = at + count;
            if end >= rest.len() { break; }
        }
        let Some(end) = found else { break };
        out.push_str(&rest[..open]);
        out.push_str(trim_js(&rest[open + ticks..end]));
        rest = &rest[end + ticks..];
    }
    out.push_str(rest);
    out
}

/// Strong and strike delimiters are ordinary characters, but their body must start and end non-space.
fn strip_delimited(text: &str, mark: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(open) = rest.find(mark) {
        let body = &rest[open + mark.len()..];
        let Some(first) = body.chars().next() else { break };
        if first.is_whitespace() { break; }
        let mut found = None;
        let mut at = 0;
        while let Some(next) = body[at..].find(mark) {
            let end = at + next;
            if end > 0 && body[..end].chars().next_back().is_some_and(|c| !c.is_whitespace()) {
                found = Some(end);
                break;
            }
            at = end + mark.len();
            if at >= body.len() { break; }
        }
        let Some(end) = found else { break };
        out.push_str(&rest[..open]);
        out.push_str(&body[..end]);
        rest = &body[end + mark.len()..];
    }
    out.push_str(rest);
    out
}

/// Single-star emphasis cannot touch a word character or another star on its outside boundaries.
fn strip_emphasis(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(open) = rest.find('*') {
        let before = rest[..open].chars().next_back();
        let body = &rest[open + 1..];
        if before.is_some_and(|c| c == '*' || is_word(c)) || !body.chars().next().is_some_and(|c| !c.is_whitespace() && c != '*') { break; }
        let mut found = None;
        let mut at = 0;
        while let Some(next) = body[at..].find('*') {
            let end = at + next;
            let after = body[end + 1..].chars().next();
            if end > 0 && body[..end].chars().next_back().is_some_and(|c| !c.is_whitespace() && c != '*') && !after.is_some_and(|c| c == '*' || is_word(c)) {
                found = Some(end);
                break;
            }
            at = end + 1;
            if at >= body.len() { break; }
        }
        let Some(end) = found else { break };
        // Keep the non-word boundary captured by the web expression: it is the start, not emphasis.
        out.push_str(&rest[..open]);
        out.push_str(&body[..end]);
        rest = &body[end + 1..];
    }
    out.push_str(rest);
    out
}

fn is_word(c: char) -> bool { c == '_' || c.is_ascii_alphanumeric() }

/// A heading, quote, ordered-list or unordered-list marker is recognized only at the title's start.
fn strip_leading_marker(text: &str) -> &str {
    let chars = text.char_indices().collect::<Vec<_>>();
    let mut spaces = 0;
    let mut at = 0;
    while at < chars.len() && spaces < 4 && chars[at].1.is_whitespace() {
        spaces += 1;
        at += 1;
    }
    if spaces == 4 { return text; }
    let rest = &text[at..];
    let count = if rest.starts_with('>') {
        1
    } else if rest.starts_with(['-', '*', '+']) {
        1
    } else if rest.starts_with('#') {
        rest.chars().take_while(|c| *c == '#').count().min(7)
    } else {
        let digits = rest.chars().take_while(char::is_ascii_digit).count();
        if (1..=3).contains(&digits) && rest[digits..].starts_with(['.', ')']) { digits + 1 } else { 0 }
    };
    if count == 0 || count > 6 { return text; }
    let after = &rest[count..];
    let whitespace = after.chars().take_while(|c| c.is_whitespace()).count();
    if whitespace == 0 { return text; }
    &after[whitespace..]
}

/// One tooltip segment is one line and at most 100 Unicode scalar values. The web uses UTF-16 units;
/// ASCII titles are byte-identical, while this policy never splits a Unicode scalar for other text.
pub(crate) fn title_part(text: &str) -> String {
    let flat = trim_js(&flatten_whitespace(text)).to_string();
    if flat.chars().count() <= 100 { return flat.into(); }
    let prefix = flat.chars().take(99).collect::<String>();
    format!("{}…", trim_js_end(&prefix))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inline_markdown_leaves_words() {
        assert_eq!(plain_title("hello tool, render **markdown** and a `code` span"), "hello tool, render markdown and a code span");
        assert_eq!(plain_title("fix the *flaky* test"), "fix the flaky test");
        assert_eq!(plain_title("drop ~~old~~ code"), "drop old code");
        assert_eq!(plain_title("read [the docs](https://example.com/x) first"), "read the docs first");
        assert_eq!(plain_title("## Plan the release"), "Plan the release");
        assert_eq!(plain_title("- add a test"), "add a test");
        assert_eq!(plain_title("use ``a `tick` inside``"), "use a `tick` inside");
        assert_eq!(plain_title("**"), "**");
        assert_eq!(plain_title(""), "");
    }

    #[test]
    fn marker_lookalikes_stay_verbatim() {
        for title in ["rename my_var_name to other_name", "2 * 3 * 4 is 24", "glob **/*.ts files", "growth of ~5% to ~10%", "v2.1 release"] {
            assert_eq!(plain_title(title), title);
        }
    }

    #[test]
    fn bot_envelopes_are_not_part_of_the_title() {
        assert_eq!(plain_title("<<<AWUI_BOARD_CONTROL{\"version\":1,\"bot\":{\"id\":\"b\"}}AWUI_BOARD_CONTROL now starts the work"), "now starts the work");
        assert_eq!(plain_title("<<<AWUI_BOARD_CONTROL{\"version\":1,\"bot\":{\"id\":\"34e37786"), "");
        assert_eq!(plain_title("<<<AWUI_BOARD_CONTROL{\"version\":1,\"bot\":{\"id\":\"34e37786") .is_empty(), true);
        let ordinary = plain_title("a");
        assert_eq!(ordinary.is_empty(), false);
    }

    #[test]
    fn tooltip_segments_are_bounded() {
        let long = "x".repeat(300);
        assert_eq!(title_part(&long), format!("{}…", "x".repeat(99)));
        let status = "DeepSeek research, live Pi audit, and two-model council review all finished cleanly";
        assert_eq!(title_part(status), status);
    }
}
