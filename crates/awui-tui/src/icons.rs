//! The marks a call can carry before its word. awui's own chrome is words and characters every font has;
//! the Nerd Font set adds a glyph per kind of call for people whose terminal font is patched.
//! Codepoints follow Nerd Fonts v3's Font Awesome and Codicons sets.
use awui_view::model::Kind;
use awui_core::user_config::UserConfig;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Set { Nerd, #[default] Unicode }
impl Set {
    pub fn parse(value: Option<&str>) -> Self { if value == Some("nerd") { Self::Nerd } else { Self::Unicode } }
    /// A valid environment override wins over the file; unknown words leave the default.
    pub fn from_sources(config: Option<&UserConfig>, environment: Option<&str>) -> Self {
        Self::parse(environment.filter(|value| matches!(*value, "nerd" | "unicode")).or_else(|| config.and_then(|config| config.tui_icons.as_deref())))
    }
}

/// A call's glyph with the space after it, or nothing in the plain set.
pub fn call(set: Set, kind: Kind) -> &'static str {
    if set == Set::Unicode { return ""; }
    match kind {
        Kind::Read => "\u{f15c} ", Kind::Edit => "\u{f040} ", Kind::Write => "\u{f0c7} ", Kind::Command | Kind::Script => "\u{f489} ", Kind::Test => "\u{f0e7} ",
        Kind::Search => "\u{f002} ", Kind::Web => "\u{f0ed} ", Kind::Agent => "\u{f0c0} ", Kind::Plan => "\u{f0ca} ", Kind::Mcp | Kind::Other => "\u{f1de} ",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn environment_chooses_the_set_and_defaults_to_unicode() {
        let config = UserConfig { tui_icons: Some("unicode".into()), ..Default::default() };
        assert_eq!(Set::from_sources(Some(&config), None), Set::Unicode);
        assert_eq!(Set::from_sources(Some(&config), Some("nerd")), Set::Nerd);
        assert_eq!(Set::from_sources(Some(&config), Some("invalid")), Set::Unicode);
        assert_eq!(Set::from_sources(None, None), Set::Unicode);
    }

    #[test]
    fn a_glyph_takes_two_cells_and_the_plain_set_takes_none() {
        for kind in [Kind::Read, Kind::Edit, Kind::Write, Kind::Command, Kind::Test, Kind::Search, Kind::Web, Kind::Agent, Kind::Plan, Kind::Mcp] {
            assert_eq!((crate::text::width(call(Set::Nerd, kind)), call(Set::Unicode, kind)), (2, ""));
        }
    }
}
