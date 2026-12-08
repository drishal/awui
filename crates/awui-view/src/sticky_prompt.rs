//! Which prompt the sticky bar names, and its one-line words, ported from `src/web/sticky-prompt.ts`.
//! DOM measurement remains the caller's work: `box` is a pure callback, including null for an undrawn turn.

use crate::session_groups::{flatten_whitespace, trim_js};
use crate::strings::utf16_slice;
use serde::{Deserialize, Serialize};

pub const STICKY_BAR_PX: f64 = 32.0;
const STICKY_LINE_CHARS: usize = 90;

/// A prompt bubble's bottom and its turn's bottom, measured from the view's top.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TurnBox { pub prompt_bottom: f64, pub bottom: f64 }

/// The last scrolled-past turn whose bottom has not reached the bar; -1 means no bar.
pub fn sticky_turn_with(count: usize, box_of: impl Fn(usize) -> Option<TurnBox>, clearance: f64) -> isize {
    let scrolled_past = |index: usize| box_of(index).is_none_or(|at| at.prompt_bottom <= 0.0);
    let (mut low, mut high, mut found) = (0isize, count as isize - 1, -1isize);
    while low <= high {
        let mid = (low + high) >> 1;
        if scrolled_past(mid as usize) { found = mid; low = mid + 1; } else { high = mid - 1; }
    }
    if found < 0 { return -1; }
    if box_of(found as usize).is_some_and(|at| at.bottom > clearance) { found } else { -1 }
}

/// The same choice with the stylesheet's standard bar height.
pub fn sticky_turn(count: usize, box_of: impl Fn(usize) -> Option<TurnBox>) -> isize { sticky_turn_with(count, box_of, STICKY_BAR_PX) }

/// Remove a Markdown block's leading heading, quote, list, or ordered-list marker.
fn strip_leading_marker(line: &str) -> &str {
    let mut at = 0;
    while at < line.len() && at < 3 && matches!(line.as_bytes()[at], b' ' | b'\t') { at += 1; }
    let rest = &line[at..];
    let bytes = rest.as_bytes();
    if bytes.first() == Some(&b'>') { return &rest[1 + usize::from(matches!(bytes.get(1), Some(b' ' | b'\t')))..]; }
    let hashes = bytes.iter().take_while(|byte| **byte == b'#').count();
    if (1..=6).contains(&hashes) && matches!(bytes.get(hashes), Some(b' ' | b'\t')) { return rest[hashes..].trim_start_matches([' ', '\t']); }
    if matches!(bytes.first(), Some(b'-' | b'*' | b'+')) && matches!(bytes.get(1), Some(b' ' | b'\t')) { return rest[1..].trim_start_matches([' ', '\t']); }
    let digits = bytes.iter().take_while(|byte| byte.is_ascii_digit()).count();
    if digits > 0 && matches!(bytes.get(digits), Some(b'.' | b')')) && matches!(bytes.get(digits + 1), Some(b' ' | b'\t')) { return rest[digits + 1..].trim_start_matches([' ', '\t']); }
    rest
}


fn replace_links_once(text: &str, images: bool) -> String {
    let mut out = String::new();
    let mut at = 0;
    while at < text.len() {
        let bytes = text.as_bytes();
        let next = (at..text.len()).find(|index| bytes[*index] == b'[' || (images && bytes[*index] == b'!' && bytes.get(*index + 1) == Some(&b'[')));
        let Some(start) = next else { out.push_str(&text[at..]); break };
        if images && bytes[start] != b'!' { out.push_str(&text[at..start + 1]); at = start + 1; continue; }
        out.push_str(&text[at..start]);
        let open = start + usize::from(bytes[start] == b'!');
        let Some(close) = text[open + 1..].find(']').map(|index| open + 1 + index) else { out.push_str(&text[start..]); break };
        let Some(end) = text[close + 1..].find(')').map(|index| close + 1 + index) else { out.push_str(&text[start..close + 1]); at = close + 1; continue };
        let valid = bytes.get(close + 1) == Some(&b'(') && !text[close + 2..end].chars().any(|c| c == '(' || c == ')' || crate::session_groups::is_js_whitespace(c));
        if valid { out.push_str(&text[open + 1..close]); at = end + 1; } else { out.push_str(&text[start..close + 1]); at = close + 1; }
    }
    out
}

fn strip_link_marks(text: &str) -> String { replace_links_once(&replace_links_once(text, true), false) }

/// Inline backtick runs delimit a span without requiring the two runs to be equally long.
fn strip_code(text: &str) -> String {
    let mut out = String::new();
    let mut at = 0;
    while at < text.len() {
        let Some(start) = text[at..].find('`').map(|index| at + index) else { out.push_str(&text[at..]); break };
        out.push_str(&text[at..start]);
        let ticks = text[start..].chars().take_while(|c| *c == '`').count();
        let body = start + ticks;
        let Some(end) = text[body..].find('`').map(|index| body + index) else { out.push_str(&text[start..]); break };
        let after = end + text[end..].chars().take_while(|c| *c == '`').count();
        out.push_str(&text[body..end]);
        at = after;
    }
    out
}

fn word_before(text: &str, at: usize) -> bool { text[..at].chars().next_back().is_some_and(|c| c.is_ascii_alphanumeric() || c == '_') }
fn word_at(text: &str, at: usize) -> bool { text[at..].chars().next().is_some_and(|c| c.is_ascii_alphanumeric() || c == '_') }
fn nonspace_at(text: &str, at: usize) -> bool { text[at..].chars().next().is_some_and(|c| !c.is_whitespace()) }
fn nonspace_before(text: &str, at: usize) -> bool { text[..at].chars().next_back().is_some_and(|c| !c.is_whitespace()) }

/// JavaScript's emphasis replacement: stars anywhere; underscores only on non-word boundaries.
fn strip_emphasis(text: &str, delimiter: char) -> String {
    let mut out = String::new();
    let mut at = 0;
    while at < text.len() {
        let Some(start) = text[at..].find(delimiter).map(|index| at + index) else { out.push_str(&text[at..]); break };
        if delimiter == '_' && word_before(text, start) { out.push_str(&text[at..start + 1]); at = start + 1; continue; }
        out.push_str(&text[at..start]);
        let ticks = text[start..].chars().take_while(|c| *c == delimiter).count().min(3);
        let body = start + ticks;
        if !nonspace_at(text, body) { out.push_str(&text[start..body]); at = body; continue; }
        let mut search = body;
        let mut found = None;
        while let Some(end) = text[search..].find(delimiter).map(|index| search + index) {
            let after = end + ticks;
            if !text[end..].chars().take(ticks).all(|c| c == delimiter) { search = end + 1; continue; }
            if nonspace_before(text, end) && (delimiter != '_' || !word_at(text, after)) { found = Some((end, after)); break; }
            search = end + text[end..].chars().take_while(|c| *c == delimiter).count();
            if search >= text.len() { break; }
        }
        let Some((end, after)) = found else { out.push_str(&text[start..body]); at = body; continue };
        out.push_str(&text[body..end]);
        at = after;
    }
    out
}

fn sticky_words(text: &str) -> String {
    let without_markers = text.split_inclusive('\n').map(|line| {
        let (line, ending) = line.strip_suffix('\n').map_or((line, ""), |line| (line, "\n"));
        format!("{}{}", strip_leading_marker(line), ending)
    }).collect::<String>();
    strip_emphasis(&strip_emphasis(&strip_code(&strip_link_marks(&without_markers)), '*'), '_')
}

/// The first nonblank line of a prompt, flattened and bounded to 90 UTF-16 units.
pub fn sticky_line(text: &str) -> String {
    let head = utf16_slice(text, 0, 4_000);
    let words = sticky_words(&head);
    let first = words.split('\n').map(trim_js).find(|line| !line.is_empty()).unwrap_or("");
    let line = utf16_slice(&flatten_whitespace(first), 0, STICKY_LINE_CHARS);
    if line.is_empty() { "(no text)".into() } else { line }
}

/// The bar's accessible name, including the prompt's one-based number.
pub fn sticky_label(number: f64, line: &str) -> String { format!("Back to prompt #{}: {line}", crate::words::js_number_to_string(number)) }

#[cfg(test)]
mod tests {
    use super::*;

    fn column(first: f64, count: usize) -> impl Fn(usize) -> Option<TurnBox> {
        move |index| {
            if index >= count { return None; }
            let top = first + index as f64 * 300.0;
            Some(TurnBox { prompt_bottom: top + 40.0, bottom: top + 300.0 })
        }
    }

    #[test]
    fn shows_the_turn_once_its_prompt_has_scrolled_off() {
        assert_eq!(sticky_turn(5, column(0.0, 5)), -1);
        assert_eq!(sticky_turn(5, column(-30.0, 5)), -1);
        assert_eq!(sticky_turn(5, column(-40.0, 5)), 0);
        assert_eq!(sticky_turn(5, column(-200.0, 5)), 0);
        assert_eq!(sticky_turn_with(5, column(-300.0 + STICKY_BAR_PX + 1.0, 5), STICKY_BAR_PX), 0);
        assert_eq!(sticky_turn_with(5, column(-300.0 + STICKY_BAR_PX, 5), STICKY_BAR_PX), -1);
        assert_eq!(sticky_turn(5, column(-340.0, 5)), 1);
        assert_eq!(sticky_turn(5, column(-1_300.0, 5)), 4);
        assert_eq!(sticky_turn(0, column(0.0, 5)), -1);
    }

    #[test]
    fn counts_undrawn_turns_without_measuring_every_turn() {
        let drawn = column(-100.0, 5);
        let measured = std::cell::Cell::new(0);
        let answer = sticky_turn(8, |index| {
            measured.set(measured.get() + 1);
            if index < 3 { None } else { drawn(index - 3) }
        });
        assert_eq!(answer, 3);
        assert!(measured.get() <= 8);
        assert_eq!(sticky_turn(8, |index| if index < 3 { None } else { column(10.0, 5)(index - 3) }), -1);
        let many = std::cell::Cell::new(0);
        sticky_turn(1000, |index| { many.set(many.get() + 1); column(-100_000.0, 1000)(index) });
        assert!(many.get() < 30);
    }

    #[test]
    fn words_keep_the_first_line_and_bound_it() {
        assert_eq!(sticky_line("  fix the\n\n  build   please "), "fix the");
        assert_eq!(sticky_line(&"x".repeat(500)), "x".repeat(90));
        assert_eq!(sticky_line("  \n "), "(no text)");
        assert_eq!(sticky_label(12.0, "fix the build"), "Back to prompt #12: fix the build");
    }

    #[test]
    fn markdown_reads_as_the_quiet_prompt_line() {
        assert_eq!(sticky_line("## Migration order\n\n1. **Freeze** writes to `users_legacy` for five minutes.\n2. Backfill in batches."), "Migration order");
        assert_eq!(sticky_line("- a bullet\n- another"), "a bullet");
        assert_eq!(sticky_line("_italic_ and __bold__ and ***both***"), "italic and bold and both");
        assert_eq!(sticky_line("See [the docs](https://example.com/a_b) for it"), "See the docs for it");
        assert_eq!(sticky_line("> quoted [![alt](img.png)](x) words"), "quoted alt words");
        assert_eq!(sticky_line("rename_this_file and keep it"), "rename_this_file and keep it");
    }
}
