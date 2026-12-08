//! Settings' search (`src/web/settings-search.ts`): keep a section only when a row, read with its section name, matches
//! every query term. The dialog supplies its own row text. A term starts a word: "port" finds Port and portable, not
//! report, while punctuation such as the dot in config.yml permits a new word. Case and whitespace are normalized.

use crate::strings::is_js_whitespace;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SettingsRowText {
    /// The row's key in the dialog.
    pub key: String,
    /// The row's label and description.
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SettingsSectionText {
    pub id: String,
    /// The section's name as its rail entry and pane heading read it.
    pub label: String,
    pub rows: Vec<SettingsRowText>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SettingsMatches {
    /// Sections to keep in the rail, in input order.
    pub sections: Vec<String>,
    /// Every row to keep in each of those sections.
    pub rows: BTreeMap<String, Vec<String>>,
}

fn normalize(text: &str) -> String {
    let mut out = String::new();
    let mut space = false;
    for c in text.chars().flat_map(char::to_lowercase) {
        if is_js_whitespace(c) { space = true; }
        else {
            if space && !out.is_empty() { out.push(' '); }
            out.push(c);
            space = false;
        }
    }
    out
}

fn word_starts_at(text: &str, index: usize) -> bool { text[..index].chars().next_back().is_none_or(|c| !c.is_ascii_alphanumeric()) }

/// A section-name match keeps all its rows; otherwise each row must itself match every term.
pub fn match_settings(sections: &[SettingsSectionText], query: &str) -> Option<SettingsMatches> {
    let normalized = normalize(query);
    let terms = normalized.split(' ').filter(|term| !term.is_empty()).collect::<Vec<_>>();
    if terms.is_empty() { return None; }
    let says = |text: &str| {
        let words = normalize(text);
        terms.iter().all(|term| words.match_indices(term).any(|(index, _)| word_starts_at(&words, index)))
    };
    let mut matches = SettingsMatches { sections: vec![], rows: BTreeMap::new() };
    for section in sections {
        let keys = section.rows.iter().filter(|row| says(&format!("{} {}", section.label, row.text))).map(|row| row.key.clone()).collect::<Vec<_>>();
        if keys.is_empty() { continue; }
        matches.sections.push(section.id.clone());
        matches.rows.insert(section.id.clone(), keys);
    }
    Some(matches)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sections() -> Vec<SettingsSectionText> { vec![
        SettingsSectionText { id: "device".into(), label: "This device".into(), rows: vec![SettingsRowText { key: "pair".into(), text: "Other devices Open awui on a phone by scanning a code. Pair phone Sign out".into() }, SettingsRowText { key: "notify".into(), text: "Notifications When a run finishes, fails, or asks for an answer.".into() }] },
        SettingsSectionText { id: "look".into(), label: "Appearance".into(), rows: vec![SettingsRowText { key: "theme".into(), text: "Theme Follow the system, or pin light or dark.".into() }, SettingsRowText { key: "text-size".into(), text: "Chat text size The conversation and the composer; menus keep their size.".into() }] },
        SettingsSectionText { id: "network".into(), label: "Network and sign-in".into(), rows: vec![SettingsRowText { key: "host".into(), text: "Listen on Every network this machine is on (0.0.0.0); other devices sign in.".into() }, SettingsRowText { key: "port".into(), text: "Port".into() }, SettingsRowText { key: "password".into(), text: "Password Set. Type a new one to change it.".into() }] },
    ] }
    #[test]
    fn matches_sections_and_only_their_rows() {
        assert_eq!(match_settings(&sections(), ""), None);
        assert_eq!(match_settings(&sections(), "   "), None);
        let m = match_settings(&sections(), "port").unwrap();
        assert_eq!(m.sections, ["network"]);
        assert_eq!(m.rows["network"], ["port"]);
        let m = match_settings(&sections(), "appearance").unwrap();
        assert_eq!(m.sections, ["look"]);
        assert_eq!(m.rows["look"], ["theme", "text-size"]);
        assert_eq!(match_settings(&sections(), "COMPOSER").unwrap().rows["look"], ["text-size"]);
    }
    #[test]
    fn every_word_narrows_and_word_starts_matter() {
        assert_eq!(match_settings(&sections(), "network port").unwrap().rows["network"], ["port"]);
        assert!(match_settings(&sections(), "port host").unwrap().sections.is_empty());
        assert_eq!(match_settings(&sections(), "password change").unwrap().rows["network"], ["password"]);
        assert!(match_settings(&sections(), "zebra").unwrap().sections.is_empty());
        let sections = vec![SettingsSectionText { id: "x".into(), label: "X".into(), rows: vec![SettingsRowText { key: "report".into(), text: "Report a problem".into() }, SettingsRowText { key: "port".into(), text: "Port".into() }, SettingsRowText { key: "yml".into(), text: "Read config.yml".into() }] }];
        assert_eq!(match_settings(&sections, "port").unwrap().rows["x"], ["port"]);
        assert_eq!(match_settings(&sections, "yml").unwrap().rows["x"], ["yml"]);
        assert_eq!(match_settings(&sections, "rep").unwrap().rows["x"], ["report"]);
    }
}
