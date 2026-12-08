//! `chat_width` as the terminal clients read it, from `src/shared/chat-width.ts`: atui terminal columns and Tern CSS caps.
//! A missing setting is comfortable, so a server without it draws exactly what the clients drew before the setting existed.

use serde::{Deserialize, Serialize};

/// The three widths in the order the clients' C-x key cycles them.
pub const CHAT_WIDTHS: [ChatWidth; 3] = [ChatWidth::Comfortable, ChatWidth::Wide, ChatWidth::Full];
/// atui's reading column.
pub const ATUI_COMFORTABLE: f64 = 104.0;
/// atui's wider reading column.
pub const ATUI_WIDE: f64 = 160.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ChatWidth { Comfortable, Wide, Full }

/// The setting's word, as a palette row and a notice say it. `None` is comfortable.
pub fn chat_width_label(width: Option<ChatWidth>) -> &'static str { match width { Some(ChatWidth::Wide) => "Wide", Some(ChatWidth::Full) => "Full", _ => "Comfortable" } }

/// The next width: comfortable, wide, full, and round again.
pub fn next_chat_width(width: Option<ChatWidth>) -> ChatWidth { match width { Some(ChatWidth::Wide) => ChatWidth::Full, Some(ChatWidth::Full) => ChatWidth::Comfortable, _ => ChatWidth::Wide } }

/// atui's column within `content` terminal columns. A narrow terminal keeps its width.
pub fn atui_column(width: Option<ChatWidth>, content: f64) -> f64 {
    let room = 1.0f64.max(content.floor());
    if width == Some(ChatWidth::Full) { room } else { (if width == Some(ChatWidth::Wide) { ATUI_WIDE } else { ATUI_COMFORTABLE }).min(room) }
}

/// Tern's conversation-page and dock CSS lengths.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TernColumn { pub page: String, pub dock: String }

/// Tern's caps: a 780px page and 792px dock, a 1400px wide page, or the whole pane.
pub fn tern_column(width: Option<ChatWidth>) -> TernColumn {
    if width == Some(ChatWidth::Full) { return TernColumn { page: "100%".into(), dock: "100%".into() }; }
    let page = if width == Some(ChatWidth::Wide) { 1400 } else { 780 };
    TernColumn { page: format!("{page}px"), dock: format!("{}px", page + 12) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atui_keeps_the_terminal_column_without_losing_narrow_room() {
        assert_eq!(atui_column(None, 200.0), 104.0);
        assert_eq!(atui_column(Some(ChatWidth::Comfortable), 200.0), 104.0);
        assert_eq!(atui_column(Some(ChatWidth::Wide), 200.0), 160.0);
        assert_eq!(atui_column(Some(ChatWidth::Wide), 300.0), 160.0);
        assert_eq!(atui_column(Some(ChatWidth::Full), 200.0), 200.0);
        assert_eq!(atui_column(Some(ChatWidth::Full), 100.0), 100.0);
        assert_eq!(atui_column(Some(ChatWidth::Comfortable), 90.0), 90.0);
        assert_eq!(atui_column(Some(ChatWidth::Wide), 120.0), 120.0);
        assert_eq!(atui_column(Some(ChatWidth::Wide), 0.0), 1.0);
    }

    #[test]
    fn tern_uses_the_same_page_and_dock_caps() {
        assert_eq!(tern_column(None), TernColumn { page: "780px".into(), dock: "792px".into() });
        assert_eq!(tern_column(Some(ChatWidth::Comfortable)), tern_column(None));
        assert_eq!(tern_column(Some(ChatWidth::Wide)), TernColumn { page: "1400px".into(), dock: "1412px".into() });
        assert_eq!(tern_column(Some(ChatWidth::Full)), TernColumn { page: "100%".into(), dock: "100%".into() });
    }

    #[test]
    fn names_and_cycles_all_widths_with_a_missing_setting_as_comfortable() {
        assert_eq!(CHAT_WIDTHS.map(|width| chat_width_label(Some(width))), ["Comfortable", "Wide", "Full"]);
        assert_eq!(chat_width_label(None), "Comfortable");
        assert_eq!(next_chat_width(None), ChatWidth::Wide);
        assert_eq!(next_chat_width(Some(ChatWidth::Comfortable)), ChatWidth::Wide);
        assert_eq!(next_chat_width(Some(ChatWidth::Wide)), ChatWidth::Full);
        assert_eq!(next_chat_width(Some(ChatWidth::Full)), ChatWidth::Comfortable);
    }
}
