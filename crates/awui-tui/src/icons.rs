//! Every TUI icon in one place, as Nerd Font Mono and conservative Unicode pairs.
//! Codepoints follow Nerd Fonts v3's Font Awesome, Codicons, and Material Design sets.
//! Only semantic interface marks belong here: box drawing and ordinary keyboard symbols do not.
use awui_core::user_config::UserConfig;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Set { #[default] Nerd, Unicode }
impl Set {
    pub fn parse(value: Option<&str>) -> Self { if value == Some("unicode") { Self::Unicode } else { Self::Nerd } }
    /// A valid environment override wins over the file; unknown words leave the default.
    pub fn from_sources(config: Option<&UserConfig>, environment: Option<&str>) -> Self {
        Self::parse(environment.filter(|value| matches!(*value, "nerd" | "unicode")).or_else(|| config.and_then(|config| config.tui_icons.as_deref())))
    }
}

/// A semantic glyph pair, selected once per frame or row.
#[derive(Clone, Copy)]
pub struct Icon { nerd: char, unicode: char }
impl Icon {
    pub const fn new(nerd: char, unicode: char) -> Self { Self { nerd, unicode } }
    pub fn of(self, set: Set) -> char { match set { Set::Nerd => self.nerd, Set::Unicode => self.unicode } }
    pub fn text(self, set: Set) -> String { self.of(set).to_string() }
    pub fn label(self, set: Set, label: &str) -> String { format!("{} {label}", self.of(set)) }
}

macro_rules! icons {
    ($($name:ident: ($nerd:literal, $unicode:literal);)+) => { $(pub const $name: Icon = Icon::new($nerd, $unicode);)+ };
}
icons! {
    SEARCH: ('', '⌕');
    TEAM: ('', '○');
    USAGE: ('', '↗');
    THEME: ('', '○');
    SETTINGS: ('', '○');
    BRANCH: ('', '⎇');
    EDIT: ('', 'E');
    WRITE: ('', 'W');
    RUN: ('', '›');
    TOOL_SEARCH: ('', '/');
    READ: ('', 'R');
    FETCH: ('', '↗');
    PLAN: ('', '=');
    ASK: ('', '?');
    TEST: ('', '✓');
    AGENT: ('', 'A');
    MCP: ('', 'M');
    COPY: ('', 'c');
    FILE: ('', 'f');
    MORE: ('', '⋯');
    SEND: ('', '↑');
    STOP: ('', '■');
    ATTACH: ('', '+');
    CHEVRON_DOWN: ('', '⌄');
    CHEVRON_RIGHT: ('', '›');
    CHEVRON_UP: ('', '⌃');
    STATUS: ('', '●');
    CLOSE: ('', '×');
    NEW_CHAT: ('', '+');
    FILES: ('', '▤');
    TERMINAL: ('', '›');
    PR: ('', '⎇');
    PANEL: ('', '▣');
    MODEL: ('', 'T');
    CONTEXT: ('', '◔');
    THOUGHT: ('', '✦');
    WORKING: ('', '◐');
}

pub const HEADER_TOOLS: [Icon; 6] = [FILES, TERMINAL, BRANCH, PANEL, SEARCH, PANEL];
#[cfg(test)]
const NERD_NAMES: &[(&str, u32)] = &[
    ("fa-search", 0xf002), ("fa-users", 0xf0c0), ("fa-line-chart", 0xf201),
    ("fa-paint-brush", 0xf1fc), ("fa-cog", 0xf013), ("fa-code-fork", 0xf126),
    ("fa-pencil", 0xf040), ("fa-floppy-o", 0xf0c7), ("cod-terminal", 0xea85),
    ("fa-file-o", 0xf016), ("fa-cloud-download", 0xf0ed), ("fa-list-alt", 0xf022),
    ("fa-question-circle", 0xf059), ("fa-bolt", 0xf0e7), ("md-hub", 0xf073e),
    ("fa-copy", 0xf0c5), ("fa-ellipsis-h", 0xf141), ("fa-arrow-up", 0xf062),
    ("fa-stop", 0xf04d), ("fa-paperclip", 0xf0c6), ("fa-chevron-down", 0xf078),
    ("fa-chevron-right", 0xf054), ("fa-chevron-up", 0xf077), ("fa-circle", 0xf111),
    ("fa-close", 0xf00d), ("fa-plus", 0xf067), ("cod-layout-sidebar-left", 0xebbb),
    ("fa-dot-circle-o", 0xf192), ("fa-clock-o", 0xf017), ("fa-lightbulb-o", 0xf0eb),
    ("fa-circle-o-notch", 0xf1ce),
];

/// The constants' documented codepoints, for checking a local Nerd Font cmap.
#[cfg(test)]
pub fn documented_codepoints() -> &'static [(&'static str, u32)] { NERD_NAMES }

#[cfg(test)]
mod tests {
    use super::*;
    use unicode_width::UnicodeWidthChar;

    #[test]
    fn environment_chooses_the_set_and_defaults_to_nerd() {
        let config = UserConfig { tui_icons: Some("unicode".into()), ..Default::default() };
        assert_eq!(Set::from_sources(Some(&config), None), Set::Unicode);
        assert_eq!(Set::from_sources(Some(&config), Some("nerd")), Set::Nerd);
        assert_eq!(Set::from_sources(Some(&config), Some("invalid")), Set::Unicode);
        assert_eq!(Set::from_sources(None, None), Set::Nerd);
        assert_eq!(SEARCH.of(Set::Unicode), '⌕');
        assert_eq!(SEARCH.text(Set::Nerd), "\u{f002}");
    }

    #[test]
    fn every_icon_is_a_single_cell_under_unicodes_width_rules() {
        let all = [SEARCH, TEAM, USAGE, THEME, SETTINGS, BRANCH, EDIT, WRITE, RUN, TOOL_SEARCH, READ, FETCH, PLAN, ASK, TEST, AGENT, MCP, COPY, FILE, MORE, SEND, STOP, ATTACH, CHEVRON_DOWN, CHEVRON_RIGHT, CHEVRON_UP, STATUS, CLOSE, NEW_CHAT, FILES, TERMINAL, PR, PANEL, MODEL, CONTEXT, THOUGHT, WORKING];
        for icon in all {
            assert_eq!(UnicodeWidthChar::width(icon.of(Set::Nerd)), Some(1), "Nerd U+{:04X}", icon.of(Set::Nerd) as u32);
            assert_eq!(UnicodeWidthChar::width(icon.of(Set::Unicode)), Some(1), "Unicode U+{:04X}", icon.of(Set::Unicode) as u32);
        }
    }
}
