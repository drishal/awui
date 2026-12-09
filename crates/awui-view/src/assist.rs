//! The composer helpers in `src/atui/assist.ts`: an `@file` being typed and the ghost rest of a slash command.
//! Mention indices are the browser's UTF-16 code units; convert to UTF-8 bytes before editing a Rust string.
use serde::{Deserialize, Serialize};
use crate::commands::SlashCommand;
use crate::strings::{is_js_whitespace, trim_js, utf16_len, utf16_slice};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mention { pub query: String, pub start: usize }

/// The `@query` at the text's end, and where it starts. `@` has to begin a word.
/// The `@query` at a prefix's end, where it starts in UTF-16 code units. `@` has to begin a word.
pub fn mention_at(text: &str) -> Option<Mention> {
    let units: Vec<u16> = text.encode_utf16().collect();
    let at = units.iter().rposition(|unit| *unit == u32::from('@') as u16)?;
    let after = &units[at + 1..];
    let whitespace = |unit: u16| char::from_u32(u32::from(unit)).is_some_and(is_js_whitespace);
    if after.iter().any(|unit| *unit == u32::from('@') as u16 || whitespace(*unit)) { return None; }
    if at > 0 && !whitespace(units[at - 1]) { return None; }
    Some(Mention { query: utf16_slice(text, at + 1, units.len()), start: at })
}

/// Replace the trailing mention with the chosen file and leave the caret after its separating space.
pub fn apply_mention(text: &str, file: &str) -> String {
    let Some(at) = mention_at(text) else { return text.into() };
    format!("{}@{file} ", utf16_slice(text, 0, at.start).as_str())
}

/// What Tab would add to the best slash-command match, drawn dim after the caret.
pub fn ghost_completion(text: &str, best: Option<&SlashCommand>) -> String {
    let Some(best) = best else { return String::new() };
    let Some(typed) = text.strip_prefix('/') else { return String::new() };
    if typed.chars().any(is_js_whitespace) { return String::new(); }
    if !best.name.to_lowercase().starts_with(&typed.to_lowercase()) || utf16_len(&best.name) == utf16_len(typed) { return String::new(); }
    utf16_slice(&best.name, utf16_len(typed), utf16_len(&best.name))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MatchSpan { pub text: String, pub hit: bool }

/// The pieces of a picker row its query matched, each query word case-insensitively.
pub fn match_spans(label: &str, query: &str) -> Vec<MatchSpan> {
    let lower = label.to_lowercase();
    let mut hits = vec![false; label.len()];
    for word in query.to_lowercase().split(is_js_whitespace).filter(|word| !word.is_empty()) {
        if let Some(at) = lower.find(&word) {
            // These byte boundaries remain character boundaries when a case fold preserves the text's length.
            // The terminal uses this for file and command names, which are overwhelmingly ASCII.
            for (index, _) in label.char_indices().filter(|(index, _)| *index >= at && *index < at + word.len()) {
                hits[index] = true;
            }
        }
    }
    let mut out: Vec<MatchSpan> = Vec::new();
    for (index, character) in label.char_indices() {
        let hit = hits[index];
        if let Some(last) = out.last_mut().filter(|last| last.hit == hit) { last.text.push(character); }
        else { out.push(MatchSpan { text: character.to_string(), hit }); }
    }
    out
}

/// A selected passage as a Markdown quote, one `> ` per non-empty line.
pub fn quote_text(text: &str) -> String {
    trim_js(text).split('\n').map(|line| if trim_js(line).is_empty() { ">".into() } else { format!("> {}", line.trim_end_matches(is_js_whitespace)) }).collect::<Vec<_>>().join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mentions_start_at_a_word_boundary_and_keep_utf8_paths() {
        assert_eq!(mention_at("read @src/a"), Some(Mention { query: "src/a".into(), start: 5 }));
        assert_eq!(apply_mention("read @src/a", "src/é.ts"), "read @src/é.ts ");
        assert_eq!(mention_at("email@example.com"), None);
        assert_eq!(mention_at("done @src/a now"), None);
    }

    #[test]
    fn slash_completion_is_case_insensitive_and_only_offers_the_rest() {
        let command = SlashCommand::new("Review", "", "builtin");
        assert_eq!(ghost_completion("/rev", Some(&command)), "iew");
        assert_eq!(ghost_completion("/review", Some(&command)), "");
        assert_eq!(ghost_completion("review", Some(&command)), "");
        assert_eq!(ghost_completion("/review now", Some(&command)), "");
    }

    #[test]
    fn a_quote_keeps_its_empty_lines() { assert_eq!(quote_text("one\n\n  two "), "> one\n>\n>   two"); }
}
