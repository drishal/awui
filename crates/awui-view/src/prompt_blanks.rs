//! Saved prompts' pure parts, ported from `src/web/prompt-blanks.ts`: the `{{blanks}}` a prompt
//! leaves to fill in, which one Tab goes to next, and which prompts match what follows `#`.
//! Blank bounds and caller carets are UTF-16 code-unit indices, as in the browser.

use serde::{Deserialize, Serialize};

use crate::strings::trim_js;

/// The fields of a saved prompt these choices read (`SavedPrompt` in the wire protocol).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedPrompt {
    pub id: String,
    pub name: String,
    pub text: String,
    pub updated_at: f64,
}

/// A `{{label}}` to fill in, as offsets into the text (`Blank`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Blank {
    pub start: usize,
    pub end: usize,
    pub label: String,
}

/// Find each `{{...}}` whose body is at most sixty code units and has no braces or newline.
pub fn blanks(text: &str) -> Vec<Blank> {
    let units: Vec<u16> = text.encode_utf16().collect();
    let mut out = Vec::new();
    let mut at = 0;
    while at + 3 < units.len() {
        if units[at] != b'{' as u16 || units[at + 1] != b'{' as u16 {
            at += 1;
            continue;
        }
        let mut end = at + 2;
        while end < units.len() && units[end] != b'{' as u16 && units[end] != b'}' as u16 && units[end] != b'\n' as u16 && end - (at + 2) < 61 { end += 1; }
        if end + 1 < units.len() && end - (at + 2) <= 60 && units[end] == b'}' as u16 && units[end + 1] == b'}' as u16 {
            let body = String::from_utf16_lossy(&units[at + 2..end]);
            out.push(Blank { start: at, end: end + 2, label: trim_js(&body).into() });
            at = end + 2;
        } else {
            at += 1;
        }
    }
    out
}

/// The next blank at or after `from`, wrapping to the first; with `back`, the last one before
/// `from`, wrapping to the last. `None` when the text has none (`nextBlank`).
pub fn next_blank(text: &str, from: usize, back: bool) -> Option<Blank> {
    let all = blanks(text);
    if all.is_empty() { return None; }
    if back {
        all.iter().rev().find(|blank| blank.end < from).or_else(|| all.last()).cloned()
    } else {
        all.iter().find(|blank| blank.start >= from).or_else(|| all.first()).cloned()
    }
}

/// Saved prompts ranked by a name's start, inside a name, then the text; empty queries preserve
/// the caller's order (`matchPrompts`). Rust's stable sort preserves equal ranks like JS `sort`.
pub fn match_prompts<'a>(list: &[&'a SavedPrompt], query: &str) -> Vec<&'a SavedPrompt> {
    let q = query.to_lowercase();
    let mut ranked = list.iter().filter_map(|prompt| {
        let name = prompt.name.to_lowercase();
        let rank = if q.is_empty() || name.starts_with(&q) { Some(0) } else if name.contains(&q) { Some(1) } else if prompt.text.to_lowercase().contains(&q) { Some(2) } else { None };
        rank.map(|rank| (rank, *prompt))
    }).collect::<Vec<_>>();
    ranked.sort_by_key(|(rank, _)| *rank);
    ranked.into_iter().map(|(_, prompt)| prompt).collect()
}
/// Replace every valid blank on a line with the menu's `‹label›` shorthand (the web's regex is global).

fn gist_line(line: &str) -> String {
    let units: Vec<u16> = line.encode_utf16().collect();
    let mut out = String::new();
    let mut at = 0;
    for blank in blanks(line) {
        out.push_str(&String::from_utf16_lossy(&units[at..blank.start]));
        out.push('‹');
        out.push_str(if blank.label.is_empty() { "…" } else { &blank.label });
        out.push('›');
        at = blank.end;
    }
    out.push_str(&String::from_utf16_lossy(&units[at..]));
    out
}

/// A prompt's first line, for a menu (`promptGist`).
pub fn prompt_gist(prompt: &SavedPrompt) -> String {
    gist_line(trim_js(&prompt.text).split('\n').next().unwrap_or(""))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn prompt(name: &str, text: &str) -> SavedPrompt { SavedPrompt { id: name.into(), name: name.into(), text: text.into(), updated_at: 0.0 } }

    #[test]
    fn finds_each_blank_with_its_label_and_leaves_code_braces_alone() {
        let text = "Review {{file}} for {{ what }}; keep `if (x) { y }` and {{}} too";
        assert_eq!(blanks(text), vec![
            Blank { start: 7, end: 15, label: "file".into() },
            Blank { start: 20, end: 30, label: "what".into() },
            Blank { start: 56, end: 60, label: "".into() },
        ]);
    }

    #[test]
    fn goes_to_the_next_blank_round_to_the_first_and_back_to_the_last_before_the_caret() {
        let text = "a {{one}} b {{two}} c";
        assert_eq!(next_blank(text, 0, false).map(|blank| blank.label), Some("one".into()));
        assert_eq!(next_blank(text, 9, false).map(|blank| blank.label), Some("two".into()));
        assert_eq!(next_blank(text, 20, false).map(|blank| blank.label), Some("one".into()));
        assert_eq!(next_blank(text, 12, true).map(|blank| blank.label), Some("one".into()));
        assert_eq!(next_blank(text, 2, true).map(|blank| blank.label), Some("two".into()));
        assert_eq!(next_blank("no blanks", 0, false), None);
    }

    #[test]
    fn matches_by_a_names_start_then_inside_a_name_then_the_text_and_shows_a_gist() {
        let list = [prompt("changelog", "Write it"), prompt("review", "Review {{file}}\nthen more"), prompt("tests", "Run the review checks")];
        let references = list.iter().collect::<Vec<_>>();
        assert_eq!(match_prompts(&references, "re").iter().map(|prompt| prompt.name.as_str()).collect::<Vec<_>>(), ["review", "tests"]);
        assert_eq!(match_prompts(&references, "log").iter().map(|prompt| prompt.name.as_str()).collect::<Vec<_>>(), ["changelog"]);
        assert_eq!(match_prompts(&references, "").len(), 3);
        assert_eq!(prompt_gist(&list[1]), "Review ‹file›");
    }
}
