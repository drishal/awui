//! How a turn's work is drawn: a card grouping a run's calls, or the older flat line list.
//! `src/web/tool-style.ts`'s shared default and `ToolStyle` vocabulary, ported. Its React context and
//! `useToolStyle` hook are deliberately not ported: they are React state, not pure view functions. Native
//! clients receive the effective setting from their shell; there are accordingly no golden function cases.

use serde::{Deserialize, Serialize};

/// The web's `ToolStyle` as sent by the server's `tool_style` setting.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ToolStyle {
    /// Group a run's calls as one tile, the shared default.
    #[default]
    Cards,
    /// Draw each call as one plain line with a work header.
    Lines,
    /// The line skin with everything but the words taken away: a quieter ink, no chevron until hovered, one rail.
    Zen,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shared_default_and_wire_spellings_match_the_web() {
        assert_eq!(ToolStyle::default(), ToolStyle::Cards);
        assert_eq!(serde_json::to_string(&ToolStyle::Cards).unwrap(), r#""cards""#);
        assert_eq!(serde_json::to_string(&ToolStyle::Lines).unwrap(), r#""lines""#);
        assert_eq!(serde_json::to_string(&ToolStyle::Zen).unwrap(), r#""zen""#);
        assert_eq!(serde_json::from_str::<ToolStyle>(r#""cards""#).unwrap(), ToolStyle::Cards);
        assert_eq!(serde_json::from_str::<ToolStyle>(r#""zen""#).unwrap(), ToolStyle::Zen);
        assert_eq!(serde_json::from_str::<ToolStyle>(r#""lines""#).unwrap(), ToolStyle::Lines);
    }
}
