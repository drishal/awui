//! Settings' search rules (`src/web/settings-search.ts`): which sections, and which of their rows,
//! still match what was typed. A row's words are its own label and description plus its section's
//! name; every typed word must start a word, so "port" finds Port and portable but not report, and
//! "network port" keeps only the row that says both. Pure, so the rules are unit-tested here.

/// One parsed query: the lowercased, whitespace-folded words that must all match.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Matcher {
    terms: Vec<String>,
}

/// Lowercased, with runs of whitespace folded to one space, so a query compares against words.
pub fn normalize(text: &str) -> String {
    text.to_lowercase().split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Whether `term` starts a word in `text`: its first character sits at the start or after a
/// character that is not a letter or digit. `text` and `term` are already lowercased.
fn starts_a_word(text: &str, term: &str) -> bool {
    let mut from = 0;
    while let Some(at) = text[from..].find(term) {
        let start = from + at;
        if text[..start].chars().next_back().is_none_or(|c| !c.is_alphanumeric()) {
            return true;
        }
        from = start + term.chars().next().map(char::len_utf8).unwrap_or(1);
    }
    false
}

impl Matcher {
    /// Parse a query; `None` when nothing was typed, so everything shows.
    pub fn parse(query: &str) -> Option<Matcher> {
        let terms: Vec<String> = normalize(query).split(' ').filter(|term| !term.is_empty()).map(str::to_string).collect();
        if terms.is_empty() { None } else { Some(Matcher { terms }) }
    }

    /// Whether every typed word starts a word in `text`.
    pub fn says(&self, text: &str) -> bool {
        let words = normalize(text);
        self.terms.iter().all(|term| starts_a_word(&words, term))
    }

    /// Whether a row of `section_label` survives: its words are matched together with the section's name.
    pub fn keeps_row(&self, section_label: &str, row_text: &str) -> bool {
        self.says(&format!("{section_label} {row_text}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_query_shows_everything() {
        assert_eq!(Matcher::parse(""), None);
        assert_eq!(Matcher::parse("   \t "), None);
    }

    #[test]
    fn a_word_starts_a_word_so_port_finds_port_but_not_report() {
        let matcher = Matcher::parse("port").unwrap();
        assert!(matcher.says("Port"));
        assert!(matcher.says("portable mode"));
        assert!(!matcher.says("report"));
        assert!(Matcher::parse("yml").unwrap().says("config.yml"), "yml still finds config.yml");
    }
    #[test]
    fn every_word_must_match_and_the_section_name_counts_with_the_row() {
        let matcher = Matcher::parse("network port").unwrap();
        assert!(matcher.keeps_row("Network and sign-in", "Port"));
        assert!(!matcher.keeps_row("Network and sign-in", "Address"));
        assert!(!matcher.keeps_row("Appearance", "Port"));
        let appearance = Matcher::parse("appearance").unwrap();
        assert!(appearance.keeps_row("Appearance", "Colour scheme"), "a section's name keeps its every row");
    }

    #[test]
    fn case_and_extra_spaces_are_folded() {
        assert_eq!(normalize("  Shared   Agent\nProfiles "), "shared agent profiles");
        let matcher = Matcher::parse("ASK-FIRST  approvals").unwrap();
        assert!(matcher.keeps_row("Computers", "Ask-first approvals"));
    }
}
