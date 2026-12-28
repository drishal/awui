//! Where a client's open chats are listed, and what its unsent ones are called: the Rust twin of the pure side of
//! `src/web/open-chats.ts` and of `draftTitle` in `src/web/start-drafts.ts`. The tab strip is a way between chats, so by
//! default it is there only while there is another one to go to; with the strip off, the sidebar has to list them, since an
//! unsent new chat exists nowhere else.
use crate::tabs::{Tab, TabState};

/// `Auto`: the strip while another chat is open. `Always`: from the first chat. `Sidebar`: no strip, a sidebar section.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum OpenChatsPlace {
    #[default]
    Auto,
    Always,
    Sidebar,
}

impl OpenChatsPlace {
    pub const ALL: [OpenChatsPlace; 3] = [OpenChatsPlace::Auto, OpenChatsPlace::Always, OpenChatsPlace::Sidebar];
    /// The setting's row and its choices, as `SettingsDialog.tsx` words them.
    pub const SETTING: &str = "Open chats";
    pub const LABELS: [&str; 3] = ["Automatic", "Always tabs", "Sidebar"];

    /// The stored word; anything else is the default.
    pub fn read(word: Option<&str>) -> OpenChatsPlace {
        match word {
            Some("always") => OpenChatsPlace::Always,
            Some("sidebar") => OpenChatsPlace::Sidebar,
            _ => OpenChatsPlace::Auto,
        }
    }

    /// What to store, or nothing for the default.
    pub fn word(self) -> Option<&'static str> {
        match self {
            OpenChatsPlace::Auto => None,
            OpenChatsPlace::Always => Some("always"),
            OpenChatsPlace::Sidebar => Some("sidebar"),
        }
    }

    pub fn note(self) -> &'static str {
        match self {
            OpenChatsPlace::Auto => "As tabs above the chat, while more than one is open.",
            OpenChatsPlace::Always => "As tabs above the chat, from the first one.",
            OpenChatsPlace::Sidebar => "As a list at the top of the sidebar, with no tabs above the chat.",
        }
    }
}

/// Whether a chat other than the one on screen is open: with none, a list of them says nothing the header does not.
pub fn has_others(state: &TabState) -> bool { state.tabs.len() > usize::from(state.active >= 0) }

/// Whether the strip is drawn. A narrow window has no room to spend on a strip of one, whatever was chosen.
pub fn strip_shown(place: OpenChatsPlace, state: &TabState, narrow: bool) -> bool {
    match place {
        OpenChatsPlace::Sidebar => false,
        OpenChatsPlace::Auto => has_others(state),
        OpenChatsPlace::Always => has_others(state) || (!narrow && !state.tabs.is_empty()),
    }
}

/// A tab for a chat nobody has started: it holds words at most.
pub fn is_draft(tab: &Tab) -> bool { tab.room_id.is_none() && tab.chat_id.is_none() && tab.session_id.is_none() }

/// The name of a draft with no words.
pub const NEW_CHAT: &str = "New chat";
/// The longest name a draft takes from its words.
const TITLE_CHARS: usize = 60;

/// What a draft tab is called: its first words, so two unsent chats can be told apart; "New chat" while it is empty.
pub fn draft_title(text: &str) -> String {
    let Some(line) = text.lines().map(|line| line.split_whitespace().collect::<Vec<_>>().join(" ")).find(|line| !line.is_empty()) else { return NEW_CHAT.into() };
    if line.chars().count() <= TITLE_CHARS { return line; }
    format!("{}…", line.chars().take(TITLE_CHARS - 1).collect::<String>().trim_end())
}

/// Where an open chat runs: "alpha · Claude Code", or "Room".
pub fn detail(tab: &Tab, harness_name: &str, in_project: bool) -> String {
    if tab.room_id.is_some() { return "Room".into(); }
    let project = if in_project { tab.workspace_path.split(['/', '\\']).filter(|part| !part.is_empty()).next_back().unwrap_or("") } else { "" };
    [project, harness_name].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" · ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tab(chat: Option<&str>, path: &str) -> Tab { Tab { chat_id: chat.map(Into::into), workspace_path: path.into(), ..Default::default() } }
    fn state(count: usize, active: i64) -> TabState { TabState { tabs: (0..count).map(|_| tab(Some("c"), "/p")).collect(), active } }

    #[test]
    fn the_strip_waits_for_another_chat_unless_told_otherwise() {
        use OpenChatsPlace::*;
        for (place, tabs, active, narrow, shown) in [
            (Auto, 0, -1, false, false), (Auto, 1, 0, false, false), (Auto, 1, -1, false, true), (Auto, 2, 0, false, true), (Auto, 2, 0, true, true),
            (Always, 0, -1, false, false), (Always, 1, 0, false, true), (Always, 1, 0, true, false), (Always, 2, 0, true, true),
            (Sidebar, 2, 0, false, false), (Sidebar, 1, -1, false, false),
        ] {
            assert_eq!(strip_shown(place, &state(tabs, active), narrow), shown, "{place:?} with {tabs} tabs, {active} shown, narrow {narrow}");
        }
    }

    #[test]
    fn a_stored_word_survives_and_an_unknown_one_is_the_default() {
        for place in OpenChatsPlace::ALL { assert_eq!(OpenChatsPlace::read(place.word()), place); }
        assert_eq!(OpenChatsPlace::read(Some("left")), OpenChatsPlace::Auto);
    }

    #[test]
    fn a_draft_is_named_after_its_first_words() {
        assert_eq!(draft_title(""), "New chat");
        assert_eq!(draft_title(" \n\t\n"), "New chat");
        assert_eq!(draft_title("\n  fix   the\tsidebar \nand more"), "fix the sidebar");
        assert_eq!(draft_title(&"a".repeat(60)), "a".repeat(60));
        assert_eq!(draft_title(&"é".repeat(61)), format!("{}…", "é".repeat(59)));
    }

    #[test]
    fn a_row_says_where_its_chat_runs() {
        assert_eq!(detail(&tab(None, "/home/me/alpha/"), "Pi", true), "alpha · Pi");
        assert_eq!(detail(&tab(None, r"C:\work\alpha"), "Pi", true), "alpha · Pi");
        assert_eq!(detail(&tab(None, "/home/me"), "Awui", false), "Awui");
        assert_eq!(detail(&Tab { room_id: Some("r".into()), ..Default::default() }, "", true), "Room");
        assert!(is_draft(&tab(None, "/p")) && !is_draft(&tab(Some("c"), "/p")));
    }
}
