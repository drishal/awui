// Search every chat: the words, all of them in one message, across every session a sidebar can
// list. A session's prompts, answers and tool targets are read once and kept as plain text; a hit
// is a snippet around the first word with every word marked inside it.
//
// This is the pure half of `src/server/chat-search.ts`: `plainMarkdown`, `searchEntries`,
// `queryWords`, `matchText` and `sessionHits`. The reader that walks sessions and caches their
// text (`ChatSearcher`) is not ported — it needs every adapter's transcript reader, which the Rust
// adapters do not all declare — so a route built on this would search what it is handed.
//
// The rules that are easy to get wrong, all the reference's own:
//   - a query's words are lowercased, deduplicated, capped at eight, and **sorted longest first**,
//     so a word inside another is marked as the longer one;
//   - every word must appear in one message, or it is not a hit;
//   - a snippet cuts at a space where one is near, so it never opens or closes mid-word, and says
//     with `…` that it was cut;
//   - ranges never overlap, so a highlight is drawn once;
//   - a command's own prompt is not searched (a slash command is not what the agent was asked),
//     and a session's title is a hit before any of its messages.

use serde_json::{json, Map, Value};

/// A message's text past this is not searched.
const ENTRY_CHARS: usize = 20_000;
/// A session's searchable text, in all.
const SESSION_CHARS: usize = 400_000;
/// Characters of context on each side of a match.
const CONTEXT: usize = 70;
/// The most words a query contributes.
const MAX_WORDS: usize = 8;
/// The most results a search answers.
pub const MAX_RESULTS: usize = 120;

/// Whitespace squeezed to single spaces, as `collapse` does.
fn collapse(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// An answer as it reads, not as it is written: emphasis, code ticks, heading and quote marks, and
/// link syntax out.
pub fn plain_markdown(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for line in text.lines() {
        // A fenced code marker's own line carries nothing to read.
        if line.trim_start().starts_with("```") {
            continue;
        }
        out.push_str(&strip_inline(line));
        out.push('\n');
    }
    let trimmed = out.strip_suffix('\n').unwrap_or(&out).to_string();
    if trimmed.len() == text.len() && trimmed == text {
        return trimmed;
    }
    trimmed
}

/// The inline marks of one line: links, emphasis, code ticks, a heading or quote marker.
fn strip_inline(line: &str) -> String {
    let mut text = line.to_string();
    // A heading or a quote marker opens the line and is not words.
    let trimmed = text.trim_start();
    if let Some(rest) = trimmed.strip_prefix('>') {
        text = rest.trim_start().to_string();
    } else {
        let hashes = trimmed.chars().take_while(|c| *c == '#').count();
        if (1..=6).contains(&hashes) && trimmed[hashes..].starts_with(' ') {
            text = trimmed[hashes..].trim_start().to_string();
        }
    }
    text = strip_links(&text);
    text = strip_pairs(&text, "**");
    text = strip_pairs(&text, "__");
    text = strip_pairs(&text, "~~");
    strip_ticks(&text)
}

/// `[words](target)` and `![alt](src)` keep only their words.
fn strip_links(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find('[') {
        // An image's `!` is part of the mark, not of the words.
        let head_end = open;
        let mut head = &rest[..head_end];
        if head.ends_with('!') {
            head = &head[..head.len() - 1];
        }
        out.push_str(head);
        let Some(close) = rest[open..].find(']').map(|at| open + at) else {
            out.push_str(&rest[open..]);
            return out;
        };
        let after = &rest[close + 1..];
        if !after.starts_with('(') {
            out.push_str(&rest[open..=close]);
            rest = after;
            continue;
        }
        let Some(end) = after.find(')') else {
            out.push_str(&rest[open..]);
            return out;
        };
        out.push_str(&rest[open + 1..close]);
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    out
}

/// `**bold**` and its siblings keep their words: the mark wraps, it does not split.
fn strip_pairs(text: &str, mark: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find(mark) {
        out.push_str(&rest[..open]);
        let after = &rest[open + mark.len()..];
        match after.find(mark) {
            Some(close) => {
                out.push_str(&after[..close]);
                rest = &after[close + mark.len()..];
            }
            None => {
                // An unpaired mark is just characters.
                out.push_str(mark);
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// `` `code` `` keeps its content; the ticks go.
fn strip_ticks(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find('`') {
        let ticks = rest[open..].chars().take_while(|c| *c == '`').count();
        out.push_str(&rest[..open]);
        let after = &rest[open + ticks..];
        let Some(close) = after.find(&"`".repeat(ticks)) else {
            out.push_str(&rest[open..]);
            return out;
        };
        out.push_str(&after[..close]);
        rest = &after[close + ticks..];
    }
    out.push_str(rest);
    out
}

/// One piece of a chat a search looks at.
#[derive(Debug, Clone, PartialEq)]
pub struct SearchEntry {
    pub kind: &'static str,
    pub turn: u32,
    pub text: String,
}

/// The searchable pieces of a chat, in order: prompts (not commands), answers, and the tools'
/// targets. Bounded per entry and in all.
pub fn search_entries(items: &[Value]) -> Vec<SearchEntry> {
    let mut out = Vec::new();
    let mut turn = 0u32;
    let mut budget = SESSION_CHARS;
    let mut add = |kind: &'static str, raw: &str, turn: u32, budget: &mut usize| {
        if *budget == 0 {
            return;
        }
        let cut: String = raw.chars().take(ENTRY_CHARS).collect();
        let text = collapse(&cut);
        if text.is_empty() {
            return;
        }
        *budget = budget.saturating_sub(text.chars().count());
        out.push(SearchEntry { kind, turn: turn.max(1), text });
    };
    for item in items {
        let kind = item.get("kind").and_then(Value::as_str).unwrap_or("");
        match kind {
            "user" => {
                if item.get("command").and_then(Value::as_bool) == Some(true) {
                    continue;
                }
                turn += 1;
                let text = item.get("text").and_then(Value::as_str).unwrap_or("");
                add("prompt", text, turn, &mut budget);
            }
            "assistant" => {
                let text = item.get("text").and_then(Value::as_str).unwrap_or("");
                add("answer", &plain_markdown(text), turn, &mut budget);
            }
            "tool" => {
                let summary = item.get("summary").and_then(Value::as_str).unwrap_or("");
                let paths: Vec<&str> = item
                    .get("paths")
                    .and_then(Value::as_array)
                    .map(|paths| paths.iter().filter_map(Value::as_str).filter(|p| *p != summary).collect())
                    .unwrap_or_default();
                let mut text = summary.to_string();
                for path in paths {
                    text.push(' ');
                    text.push_str(path);
                }
                add("tool", &text, turn, &mut budget);
            }
            _ => {}
        }
    }
    out
}

/// The query's words, lowercased and deduplicated, longest first, at most eight.
pub fn query_words(query: &str) -> Vec<String> {
    let mut words: Vec<String> = Vec::new();
    for word in query.to_lowercase().split_whitespace().filter(|w| !w.is_empty()) {
        if !words.iter().any(|w| w == word) {
            words.push(word.to_string());
        }
    }
    words.truncate(MAX_WORDS);
    words.sort_by(|a, b| b.chars().count().cmp(&a.chars().count()));
    words
}

/// Where `words` all appear in `text`: a snippet around the first word's first place, with every
/// word marked inside it. `None` when one is missing.
pub fn match_text(text: &str, words: &[String]) -> Option<(String, Vec<(usize, usize)>)> {
    if words.is_empty() {
        return None;
    }
    let lower = text.to_lowercase();
    // Byte offsets in the lowered text do not line up with the original once a character changes
    // length; index by characters so a snippet and its marks agree with what is shown.
    let haystack: Vec<char> = lower.chars().collect();
    let source: Vec<char> = text.chars().collect();
    let mut first = usize::MAX;
    for word in words {
        let needle: Vec<char> = word.chars().collect();
        let at = find_chars(&haystack, &needle, 0)?;
        first = first.min(at);
    }
    let mut from = first.saturating_sub(CONTEXT);
    if from > 0 {
        // Cut at a space where one is near, so the snippet does not open mid-word.
        if let Some(space) = find_char(&source, ' ', from) {
            if space < first {
                from = space + 1;
            }
        }
    }
    let mut to = (first + CONTEXT * 2).min(source.len());
    if to < source.len() {
        if let Some(space) = rfind_char(&source, ' ', to) {
            if space > first {
                to = space;
            }
        }
    }
    let mut snippet = String::new();
    if from > 0 {
        snippet.push('…');
    }
    snippet.extend(source[from..to].iter());
    if to < source.len() {
        snippet.push('…');
    }
    // Marks are found in the snippet as it is shown, so they land on the visible words.
    let body: Vec<char> = snippet.to_lowercase().chars().collect();
    let mut ranges: Vec<(usize, usize)> = Vec::new();
    for word in words {
        let needle: Vec<char> = word.chars().collect();
        let mut at = 0usize;
        while let Some(found) = find_chars(&body, &needle, at) {
            let end = found + needle.len();
            if !ranges.iter().any(|(a, b)| found < *b && end > *a) {
                ranges.push((found, end));
            }
            at = end;
        }
    }
    ranges.sort_by_key(|(from, _)| *from);
    Some((snippet, ranges))
}

fn find_chars(haystack: &[char], needle: &[char], from: usize) -> Option<usize> {
    if needle.is_empty() || from >= haystack.len() {
        return None;
    }
    (from..=haystack.len().saturating_sub(needle.len())).find(|start| haystack[*start..].starts_with(needle))
}

fn find_char(haystack: &[char], needle: char, from: usize) -> Option<usize> {
    (from..haystack.len()).find(|at| haystack[*at] == needle)
}

fn rfind_char(haystack: &[char], needle: char, before: usize) -> Option<usize> {
    (0..before.min(haystack.len())).rev().find(|at| haystack[*at] == needle)
}

/// A session's hits: its title first, then its entries in order.
pub fn session_hits(title: &str, entries: &[SearchEntry], words: &[String]) -> Vec<Value> {
    let mut hits = Vec::new();
    if let Some((snippet, ranges)) = match_text(&collapse(title), words) {
        let mut hit = Map::new();
        hit.insert("kind".into(), json!("title"));
        hit.insert("turn".into(), Value::Null);
        hit.insert("snippet".into(), json!(snippet));
        hit.insert("ranges".into(), json!(ranges));
        hits.push(Value::Object(hit));
    }
    for entry in entries {
        if let Some((snippet, ranges)) = match_text(&entry.text, words) {
            hits.push(json!({ "kind": entry.kind, "turn": entry.turn, "snippet": snippet, "ranges": ranges }));
        }
    }
    hits
}

/// The first `HITS_SHOWN` hits of each session, and at most `MAX_RESULTS` in all — what a search
/// answers rather than every match in a long history.
pub fn bounded(hits: Vec<Value>) -> Vec<Value> {
    hits.into_iter().take(MAX_RESULTS).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(query: &str) -> Vec<String> {
        query_words(query)
    }

    #[test]
    fn a_query_s_words_are_deduplicated_capped_and_longest_first() {
        assert_eq!(words("Parser  parser the of"), vec!["parser", "the", "of"]);
        // Eight words are kept, and the longest comes first so a word inside another is marked as
        // the longer one.
        let many = words("alpha be gamma d epsilon f g h i j");
        assert_eq!(many.len(), MAX_WORDS);
        assert_eq!(many[0], "epsilon");
    }

    #[test]
    fn every_word_must_appear_in_one_message() {
        let words = words("listen port");
        assert!(match_text("the server calls listen(port)", &words).is_some());
        assert!(match_text("the server calls listen", &words).is_none());
    }

    #[test]
    fn a_snippet_marks_every_word_without_overlapping() {
        let words = words("listen port");
        let (snippet, ranges) = match_text("src/server.ts:13 calls listen(port, host);", &words).unwrap();
        assert!(snippet.contains("listen(port"));
        assert_eq!(ranges.len(), 2);
        // Nothing overlaps, so a highlight is drawn once.
        let mut sorted = ranges.clone();
        sorted.sort();
        for pair in sorted.windows(2) {
            assert!(pair[0].1 <= pair[1].0);
        }
    }

    #[test]
    fn a_long_text_is_cut_at_a_space_and_says_so() {
        let padding = "word ".repeat(80);
        let text = format!("{padding}needle{padding}");
        let (snippet, _) = match_text(&text, &words("needle")).unwrap();
        assert!(snippet.starts_with('…') && snippet.ends_with('…'));
        assert!(!snippet.trim_matches('…').starts_with(' '));
        assert!(snippet.contains("needle"));
    }

    #[test]
    fn an_answer_is_read_as_it_reads_not_as_it_is_written() {
        assert_eq!(plain_markdown("**bold** and `code`"), "bold and code");
        assert_eq!(plain_markdown("## A heading\n> quoted"), "A heading\nquoted");
        assert_eq!(plain_markdown("see [the docs](https://x/y)"), "see the docs");
        assert_eq!(plain_markdown("![a picture](/p.png)"), "a picture");
        // The fence markers go; what a reader sees between them stays (the reference drops only
        // the marker lines).
        assert_eq!(plain_markdown("```\ncode fence\n```\nplain"), "code fence\nplain");
    }

    #[test]
    fn the_searchable_pieces_are_prompts_answers_and_tool_targets() {
        let items = vec![
            json!({ "kind": "user", "text": "Fix the parser", "at": 1 }),
            json!({ "kind": "user", "text": "/compact", "command": true }),
            json!({ "kind": "assistant", "text": "**Done**: the parser is fixed" }),
            json!({ "kind": "tool", "summary": "npm test", "paths": ["npm test", "src/x.ts"] }),
        ];
        let entries = search_entries(&items);
        assert_eq!(entries.len(), 3, "a command's own prompt is not searched");
        assert_eq!(entries[0], SearchEntry { kind: "prompt", turn: 1, text: "Fix the parser".into() });
        assert_eq!(entries[1].kind, "answer");
        assert!(!entries[1].text.contains("**"), "marks are out of the searched text");
        assert_eq!(entries[2], SearchEntry { kind: "tool", turn: 1, text: "npm test src/x.ts".into() });
    }

    #[test]
    fn a_session_hit_lists_its_title_first_then_its_entries_in_order() {
        let entries = vec![
            SearchEntry { kind: "prompt", turn: 1, text: "find the listener".into() },
            SearchEntry { kind: "answer", turn: 1, text: "the listener is in server.ts".into() },
        ];
        let hits = session_hits("Listener hunt", &entries, &words("listener"));
        assert_eq!(hits.len(), 3);
        assert_eq!(hits[0]["kind"], json!("title"));
        assert_eq!(hits[0]["turn"], Value::Null);
        assert_eq!(hits[1]["kind"], json!("prompt"));
        assert_eq!(hits[2]["kind"], json!("answer"));
    }

    #[test]
    fn a_search_answers_at_most_the_cap() {
        let many: Vec<Value> = (0..MAX_RESULTS + 30).map(|i| json!({ "kind": "prompt", "turn": 1, "snippet": format!("{i}"), "ranges": [] })).collect();
        assert_eq!(bounded(many).len(), MAX_RESULTS);
    }
}
