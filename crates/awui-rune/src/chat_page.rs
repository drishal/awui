//! A chat's folded page, kept while another chat is on screen.
//!
//! Folding a whole record costs tens of milliseconds in a long chat, several frames of a tab switch. An open tab
//! already keeps its record (`TabLifecycle`), so its fold is kept beside it: the switch back reads only what the
//! stream changed since. A chat opened on a worker is folded there too, and lands ready to draw.

use awui_view::{fold, session::Session};

use crate::{State, model::Turn, scroll_memory::TurnLedger};

/// The most pages kept, newest last: each is about the size of its record. An older tab folds again when it is shown.
const MAX_PAGES: usize = 8;

pub(crate) struct ChatPage {
    chat_id: String,
    kept: fold::Kept,
    ledger: TurnLedger,
    drawn: Vec<Turn>,
}

/// A chat a worker opened, with its page.
pub(crate) type Opened = (Session, ChatPage);

/// Fold a chat on the worker that opened it, so the window's thread only has to show it.
pub(crate) fn opened(session: Result<Session, String>) -> Result<Opened, String> {
    session.map(|mut session| { let page = ChatPage::of(&mut session); (session, page) })
}

impl ChatPage {
    pub(crate) fn into_kept(self) -> fold::Kept { self.kept }

    pub(crate) fn is_of(&self, chat_id: Option<&str>) -> bool { chat_id == Some(self.chat_id.as_str()) }

    /// Fold a chat just opened, away from the window's own thread.
    pub(crate) fn of(session: &mut Session) -> ChatPage {
        let (mut ledger, mut drawn) = (TurnLedger::default(), Vec::new());
        let folded = fold::fold(&session.value);
        ledger.merge(&mut drawn, &folded.turns);
        session.take_changed();
        session.folded();
        ChatPage { chat_id: session.chat_id.clone(), kept: folded.into(), ledger, drawn }
    }
}

impl State {
    pub(crate) fn keep_page(&mut self, page: ChatPage) {
        self.pages.retain(|kept| kept.chat_id != page.chat_id);
        self.pages.push(page);
        if self.pages.len() > MAX_PAGES { self.pages.remove(0); }
    }

    /// Put the page on screen away, if a tab still holds its chat; the fields it leaves are empty.
    pub(crate) fn park_page(&mut self) {
        let page = ChatPage {
            chat_id: self.page_chat.take().unwrap_or_default(),
            kept: fold::Kept { turns: std::mem::take(&mut self.turns), source: std::mem::take(&mut *self.source), items: std::mem::take(&mut self.chat_items), cache: std::mem::take(&mut self.fold_cache) },
            ledger: std::mem::take(&mut self.ledger),
            drawn: std::mem::take(&mut self.turns_drawn),
        };
        if self.tab_lifecycle.holds_chat(&page.chat_id) { self.keep_page(page); }
    }

    /// Bring a chat's own page back in place of the one on screen; a chat without one starts empty and folds whole.
    pub(crate) fn turn_page(&mut self, chat_id: &str) {
        if self.page_chat.as_deref() == Some(chat_id) { return; }
        self.park_page();
        if let Some(at) = self.pages.iter().position(|page| page.chat_id == chat_id) {
            let page = self.pages.remove(at);
            self.turns = page.kept.turns;
            *self.source = page.kept.source;
            self.chat_items = page.kept.items;
            self.fold_cache = page.kept.cache;
            self.ledger = page.ledger;
            self.turns_drawn = page.drawn;
        }
        // The list under the scroller is another chat's now: every row takes its key again.
        self.ledger.rekey();
        self.page_chat = Some(chat_id.to_string());
    }
}
