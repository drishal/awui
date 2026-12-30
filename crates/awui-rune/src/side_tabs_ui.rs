//! The head of the chat beside (the window's right half): the app's own tab strip (`tab_browser.rs`: the same tab, mark,
//! ✕ and gliding underline), one tab per chat open there, then + and the list of every side chat; and under it who
//! answers and what it may do. A tab is only a view of a chat: closing one never stops or discards it.
//! The web's `side-tabs.ts` and `SideTabs.tsx`.
use std::sync::Arc;
use rune::{Align, El, KeyEvent, ScrollSpec, Side, TextStyle, Transition, col, el, row, text};
use awui_view::context_panel::{SideChatSummary, side_chat_readout};
use serde_json::Value;
use crate::r2::{Destination, Reply};
use crate::theme::{self, Theme};
use crate::ui::{HEADER_H, TAB_H, icon, icon_button, icon_button_sized, icons};
use crate::State;

const ALL: &str = "side-tabs-all";
const ADD: &str = "side-tabs-new";
const LINE: &str = "side-tab-line";

/// An ordinary chat open beside: enough to name its tab and open it again.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Beside {
    pub chat: String,
    pub session: Option<String>,
    pub harness: String,
    pub title: String,
}

impl Beside {
    pub(crate) fn of(snapshot: &Value) -> Self {
        let word = |key: &str| snapshot[key].as_str().map(str::to_string);
        Self { chat: word("chatId").unwrap_or_default(), session: word("sessionId"), harness: word("harnessId").unwrap_or_default(), title: word("title").unwrap_or_default() }
    }
    pub(crate) fn of_session(session: &awui_view::session_groups::ProjectSession) -> Self {
        Self { chat: session.live_chat_id.clone().unwrap_or_default(), session: Some(session.id.clone()), harness: session.harness_id.clone(), title: session.title.clone() }
    }
    pub(crate) fn of_tab(tab: &awui_view::tabs::Tab) -> Self {
        Self { chat: tab.chat_id.clone().unwrap_or_default(), session: tab.session_id.clone(), harness: tab.harness_id.clone(), title: tab.title.clone() }
    }
    /// The same chat, perhaps resumed under a new chat id.
    pub(crate) fn same(&self, other: &Self) -> bool { self == other || (!self.chat.is_empty() && self.chat == other.chat) || (self.session.is_some() && self.session == other.session) }
    fn row<'a>(&self, s: &'a State) -> Option<&'a awui_view::session_groups::ProjectSession> {
        s.sessions.sessions.iter().find(|row| self.same(&Self::of_session(row)))
    }
}

/// What a tab stands for; `Pick` is the list of chats to pick from, there only while it is up.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Key { Side(String), Chat(Beside), Pick }

impl Key {
    fn same(&self, other: &Self) -> bool {
        match (self, other) { (Self::Chat(a), Self::Chat(b)) => a.same(b), (a, b) => a == b }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Mark { Idle, Working, Asking, Failed }

/// One tab as the strip draws it.
struct Tab { key: Key, label: String, word: Option<String>, harness: String, mark: Mark }

/// The strip's open menu.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Menu { All, Add, Effort }

/// The parent a tab list belongs to: its native session, which a restart keeps.
fn parent(s: &State) -> Option<String> { s.session.as_ref().map(|session| crate::side_ui::session_key(&session.value)) }

/// This chat's side chats, newest use first, as its own stream keeps them.
fn listed(s: &State) -> Vec<SideChatSummary> {
    s.session.as_ref().and_then(|session| serde_json::from_value(session.value["sideChats"].clone()).ok()).unwrap_or_default()
}

/// Who answers a side chat, when it is not this chat's own agent; its native session id begins with the harness.
pub(crate) fn other_agent(s: &State, id: &str) -> Option<String> {
    let own = s.session.as_ref()?.value["harnessId"].as_str()?;
    let sides = listed(s);
    let harness = sides.iter().find(|side| side.id == id)?.extra.get("sessionId")?.as_str()?.split_once(':')?.0;
    (harness != own).then(|| s.harnesses.iter().find(|h| h.id == harness).map_or(harness, |h| &h.display_name).to_string())
}

/// The side chat the pane is on: the one being opened, else the one that is open. None for any other chat beside.
pub(crate) fn shown(s: &State) -> Option<String> {
    if s.side.parent.is_none() || s.side.parent != parent(s) { return None; }
    s.side.target.clone().or_else(|| s.side.session.as_ref().and_then(|x| x.value["side"]["id"].as_str()).map(str::to_string))
}

fn title(side: &SideChatSummary) -> &str { if side.title.is_empty() { "Side chat" } else { &side.title } }
fn asks(side: &SideChatSummary) -> bool { side.status == "needs_attention" }

/// The open tabs that are still side chats of this one; the shown one stands even before the list names it.
fn side_tabs(s: &State) -> Vec<SideChatSummary> {
    let (Some(parent), listed, shown) = (parent(s), listed(s), shown(s)) else { return Vec::new() };
    let Some(open) = s.side.tabs.get(&parent) else { return Vec::new() };
    open.ids().iter().filter_map(|id| listed.iter().find(|side| &side.id == id).cloned().or_else(|| (shown.as_ref() == Some(id)).then(|| {
        let own = s.side.session.as_ref().filter(|_| s.side.target.is_none());
        own.and_then(|x| serde_json::from_value(x.value["side"].clone()).ok()).unwrap_or_else(|| SideChatSummary { id: id.clone(), ..Default::default() })
    }))).collect()
}

/// What the pane is on: the chat being opened, else the one here. None while a question is asked, which has no chat yet.
fn here(s: &State) -> Option<Key> {
    if let Some(id) = shown(s) { return Some(Key::Side(id)); }
    if let Some(chat) = &s.side.heading { return Some(Key::Chat(chat.clone())); }
    if let Some(session) = &s.side.session { return Some(Key::Chat(Beside::of(&session.value))); }
    if !s.side.recording_title.is_empty() { return Some(Key::Chat(Beside { title: s.side.recording_title.clone(), ..Default::default() })); }
    s.side.opening.is_none().then_some(Key::Pick)
}

/// Remember the tab on show as the pane closes.
pub(crate) fn note_last(s: &mut State) {
    if let Some(key) = here(s).filter(|key| *key != Key::Pick) { s.side.last = Some(key); }
}

/// The whole strip: this chat's open side chats, the ordinary chats opened beside (never the one on the left), the one on
/// show when neither has it, and the picker while it is up.
fn tabs(s: &State) -> Vec<Tab> {
    let own = s.session.as_ref().and_then(|x| x.value["harnessId"].as_str()).unwrap_or_default();
    let mut tabs: Vec<Tab> = side_tabs(s).iter().map(|side| {
        let mark = match side.status.as_str() { "running" => Mark::Working, "needs_attention" => Mark::Asking, "error" => Mark::Failed, _ => Mark::Idle };
        let harness = side.extra.get("sessionId").and_then(Value::as_str).and_then(|id| id.split_once(':')).map_or(own, |(harness, _)| harness);
        Tab { key: Key::Side(side.id.clone()), label: awui_view::plain_title::plain_title(title(side)), word: Some(side_chat_readout(&side.status).word), harness: harness.into(), mark }
    }).collect();
    let main = s.session.as_ref().map(|x| Beside::of(&x.value));
    let here = here(s);
    let mut chats: Vec<Beside> = s.side.beside.iter().filter(|chat| main.as_ref().is_none_or(|main| !main.same(chat))).cloned().collect();
    if let Some(Key::Chat(chat)) = &here && !chats.iter().any(|open| open.same(chat)) { chats.push(chat.clone()); }
    for chat in chats {
        let live = s.side.session.as_ref().filter(|x| Beside::of(&x.value).same(&chat));
        let row = chat.row(s);
        let asking = if live.is_some() { !s.side.requests.is_empty() } else { row.is_some_and(|row| row.asking == Some(true)) };
        let working = if live.is_some() { s.side.working } else { row.is_some_and(|row| awui_view::session_groups::is_working(row.status.as_ref())) };
        let (mark, word) = if asking { (Mark::Asking, Some("Needs you")) } else if working { (Mark::Working, Some("Working")) } else { (Mark::Idle, None) };
        let named = [live.and_then(|x| x.value["title"].as_str()), row.map(|row| row.title.as_str()), Some(chat.title.as_str())].into_iter().flatten().find(|title| !title.is_empty()).unwrap_or("New chat");
        tabs.push(Tab { label: awui_view::plain_title::plain_title(named), word: word.map(str::to_string), harness: chat.harness.clone(), key: Key::Chat(chat), mark });
    }
    if here == Some(Key::Pick) { tabs.push(Tab { key: Key::Pick, label: "Open a chat".into(), word: None, harness: String::new(), mark: Mark::Idle }); }
    tabs
}

impl State {
    /// Show one of this chat's side chats, by its durable id: one with no live chat, after a restart say, is resumed.
    pub(crate) fn open_side_tab(&mut self, id: &str) {
        crate::side_ui::show(self);
        self.side.menu = None;
        if shown(self).as_deref() == Some(id) && self.side.error.is_none() { return; }
        let (Some(base), Some(key)) = (self.base.clone(), parent(self)) else { return };
        let Some(parent) = self.session.as_ref().map(|session| session.chat_id.clone()) else { return };
        // The one before leaves at once: what is typed while this one opens must never reach it.
        self.side.leave();
        self.side.heading = None;
        self.side.tabs.entry(key.clone()).or_default().show(id);
        self.side.parent = Some(key);
        self.side.target = Some(id.into());
        self.side.opening = Some(listed(self).iter().find(|side| side.id == id).map_or("Side chat", title).into());
        self.ops.bump(Destination::Side);
        let serial = self.ops.expected[Destination::Side as usize];
        let id = id.to_string();
        self.ops.spawn(move |out| {
            let result = awui_client::Client::new(&base).and_then(|client| client.side_open(&parent, &id)).map_err(|e| e.to_string())
                .and_then(|snapshot| crate::session::Session::open(&base, &snapshot.chat_id));
            let _ = out.send(Reply::Open { destination: Destination::Side, serial, source: String::new(), session: crate::chat_page::opened(result) });
        });
    }

    /// Bare `/btw`: the side chat used last.
    pub(crate) fn open_latest_side(&mut self) {
        if let Some(side) = listed(self).first() { self.open_side_tab(&side.id.clone()); }
    }

    /// A side question's answer chat just opened: it takes its tab.
    pub(crate) fn side_asked(&mut self) {
        let Some(id) = self.side.session.as_ref().and_then(|x| x.value["side"]["id"].as_str()).map(str::to_string) else { return };
        let Some(key) = parent(self) else { return };
        self.side.tabs.entry(key.clone()).or_default().show(&id);
        self.side.parent = Some(key);
    }

    /// An ordinary chat is on show beside: it has a tab from now on, its own title and session id following it.
    pub(crate) fn keep_beside(&mut self) {
        let Some(chat) = self.side.session.as_ref().filter(|x| !x.value["side"].is_object()).map(|x| Beside::of(&x.value)) else { return };
        match self.side.beside.iter_mut().find(|open| open.same(&chat)) { Some(open) => *open = chat, None => self.side.beside.push(chat) }
    }

    fn show_beside(&mut self, key: &Key) {
        match key {
            Key::Side(id) => self.open_side_tab(id),
            Key::Pick => crate::side_ui::pick_another(self),
            Key::Chat(chat) if self.side.session.as_ref().is_some_and(|x| Beside::of(&x.value).same(chat)) => {}
            Key::Chat(chat) => crate::side_ui::open_chat(self, chat.clone()),
        }
    }

    /// The pane opened again with nothing named: the tab it was closed on, else the last one, else the picker.
    pub(crate) fn reopen_beside(&mut self) {
        let last = self.side.last.take();
        let open: Vec<Key> = tabs(self).into_iter().map(|tab| tab.key).filter(|key| *key != Key::Pick).collect();
        crate::side_ui::show(self);
        match open.iter().find(|key| last.as_ref().is_some_and(|last| last.same(key))).or(open.last()) {
            Some(key) => self.show_beside(key),
            None => crate::side_ui::pick_another(self),
        }
    }

    /// Close one tab. Its chat goes on; the shown one gives way to its neighbour, and the last one to the pane's end.
    pub(crate) fn close_beside_tab(&mut self, key: &Key) {
        let was = here(self).is_some_and(|here| here.same(key));
        let keys: Vec<Key> = tabs(self).into_iter().map(|tab| tab.key).collect();
        let at = keys.iter().position(|open| open.same(key));
        match key {
            Key::Side(id) => if let Some(parent) = parent(self) { self.side.tabs.entry(parent).or_default().close(id, &[]); },
            Key::Chat(chat) => {
                self.side.beside.retain(|open| !open.same(chat));
                if was { crate::side_ui::drop_unused(self); }
            }
            Key::Pick => {}
        }
        if !was { return; }
        let next = at.and_then(|at| keys.get(at + 1).or_else(|| at.checked_sub(1).and_then(|before| keys.get(before))));
        match next {
            Some(next) => self.show_beside(next),
            None => crate::side_ui::shut(self),
        }
    }

    pub(crate) fn close_side_tab(&mut self, id: &str) { self.close_beside_tab(&Key::Side(id.into())); }

    /// The chat on the left is this one now: one chat, one place, so its tab beside goes.
    pub(crate) fn settle_beside(&mut self) {
        let Some(main) = self.session.as_ref().map(|x| Beside::of(&x.value)) else { return };
        if let Some(Key::Chat(chat)) = here(self) && self.side.open && chat.same(&main) { self.close_beside_tab(&Key::Chat(chat)); }
    }

    fn discard_side(&mut self) {
        let Some(id) = shown(self) else { return };
        let Some(session) = self.side.session.as_ref() else { return };
        let (base, chat) = (session.base.clone(), session.chat_id.clone());
        self.side.discard = Discard::Busy;
        self.ops.spawn(move |out| {
            let result = awui_client::Client::new(&base).and_then(|client| client.side_discard(&chat)).map_err(|e| e.to_string());
            let _ = out.send(Reply::SideGone { id, result });
        });
    }

    pub(crate) fn side_gone(&mut self, id: &str, result: Result<(), String>) {
        self.side.discard = Discard::No;
        match result {
            Ok(()) => {
                if shown(self).as_deref() == Some(id) { self.side.draft = Default::default(); }
                self.close_side_tab(id);
            }
            Err(error) => self.side.error = Some(error),
        }
    }
}

/// How far the head's Discard has come: it asks once more in place, as the web's button does.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) enum Discard { #[default] No, Asked, Busy }

/// The strip: one row with the page's own first row, which is its header while its strip is folded.
pub(crate) fn strip(s: &State, t: &Theme) -> El {
    let (tabs, here) = (tabs(s), here(s));
    let tab_h = if crate::open_chats_ui::strip_height(s) > 0.0 { TAB_H } else { HEADER_H - 1.0 };
    let sides = listed(s);
    // As the app's own strip: every tab narrows toward a readable floor, then the strip scrolls.
    let room = rune::memo::layout_with("side-strip", |r| r[2]).unwrap_or(480.0) - if sides.is_empty() { 76.0 } else { 104.0 };
    let width = ((room + 1.0) / tabs.len().max(1) as f32 - 1.0).clamp(120.0, 220.0);
    let at = tabs.iter().position(|tab| here.as_ref().is_some_and(|here| here.same(&tab.key)));
    let keys: Arc<[Key]> = tabs.iter().map(|tab| tab.key.clone()).collect();
    let mut list = row().key("side-tabs-list").role("tablist").label("Chats beside").h(tab_h).fill(t.surface);
    for (index, tab) in tabs.iter().enumerate() {
        if index > 0 { list = list.child(el().w(1.0).h(tab_h).fill(t.hairline())); }
        list = list.child(tab_widget(s, t, tab, index, at == Some(index), (width, tab_h), &keys));
    }
    if let Some(at) = at {
        // One flight per tab width: a pane that is resized, or a tab that narrows the others, moves the line at once.
        let (x, w, _) = crate::sliding_indicator::place(&format!("{LINE}-{width}"), at as f32 * (width + 1.0), width, false, false);
        list = list.child(el().key(LINE).absolute(x, tab_h - 2.0).w(w).h(2.0).paint_order(3).fill(t.accent)
            .frame_motion(rune::Anim::INSTANT).offset_motion(rune::Anim::INSTANT));
    }
    let reveal = el().key(format!("side-tabs-reveal-{at:?}-{}-{}", tabs.len(), room.round())).size(0.0, 0.0)
        .on_layout_tx(move |_s: &mut State, _rect: [f32; 4], tx: &mut rune::Tx| if let Some(at) = at { tx.scroll_into_view_in("side-tabs-scroll", format!("side-tab-{at}")) });
    let button = |key: &'static str, glyph, label: &str, size: f32, menu: Menu| icon_button_sized(key, glyph, label, t.muted, t, 28.0, size)
        .expanded(s.side.menu == Some(menu)).on_press(move |s: &mut State| toggle(s, menu));
    let waiting = sides.iter().any(|side| asks(side) && Some(&Key::Side(side.id.clone())) != here.as_ref());
    let all = (!sides.is_empty()).then(|| el().size(28.0, 28.0)
        .child(button(ALL, icons::CHEVRON_DOWN, if waiting { "All side chats, one needs you" } else { "All side chats" }, 14.0, Menu::All))
        .children(waiting.then(|| el().key("side-tabs-waiting").absolute(18.0, 4.0).size(7.0, 7.0).radius(3.5).fill(t.warn))));
    let bar = row().key("side-tabs-row").w_full().h(tab_h).pr(8.0).center_y()
        .child(reveal)
        .child(el().key("side-tabs-scroll").shrink().min_w(0.0).h(tab_h).scroll_x().child(list))
        .child(el().w(6.0).shrink_by(0.0))
        .child(button(ADD, icons::PLUS, "Open another chat here", 14.0, Menu::Add))
        .children(all)
        .child(el().grow(1.0))
        .child(icon_button_sized("side-close", icons::X, "Close the chat beside", t.muted, t, 28.0, 15.0).on_press(crate::side_ui::shut));
    col().key("side-strip").w_full().child(bar).child(el().w_full().h(1.0).fill(t.hairline()))
}

fn toggle(s: &mut State, menu: Menu) {
    let next = (s.side.menu != Some(menu)).then_some(menu);
    s.close_pops();
    s.side.menu = next;
}

fn tab_widget(s: &State, t: &Theme, tab: &Tab, index: usize, on: bool, (width, tab_h): (f32, f32), keys: &Arc<[Key]>) -> El {
    let (open, shut, middle, keys) = (tab.key.clone(), tab.key.clone(), tab.key.clone(), keys.clone());
    let key = format!("side-tab-{index}");
    let ink = crate::tab_browser::harness_ink(s, &tab.harness);
    let mark = if tab.key == Key::Pick { icon("side-tab-pick", icons::SEARCH, 13.0, t.muted) } else {
        match tab.mark {
            Mark::Working => {
                let ring = el().key(format!("side-tab-ring-{index}")).size(10.0, 10.0).radius(5.0).border(1.5, ink);
                if s.reduced { ring } else { ring.looping(crate::pulse()) }
            }
            Mark::Asking => el().key(format!("side-tab-dot-{index}")).size(7.0, 7.0).radius(3.5).fill(t.warn),
            Mark::Failed => el().key(format!("side-tab-dot-{index}")).size(7.0, 7.0).radius(3.5).fill(t.danger),
            Mark::Idle => el().key(format!("side-tab-dot-{index}")).size(7.0, 7.0).radius(3.5).fill(ink),
        }
    };
    let label = tab.word.as_ref().map_or_else(|| tab.label.clone(), |word| format!("{} · {word}", tab.label));
    let face = row().key(key.clone()).role("tab").label(label).focusable(true).expanded(on)
        .w(width).h(tab_h).pl(12.0).pr(33.0).gap(7.0).center_y().fill(if on { t.bg } else { rune::Color::TRANSPARENT }).hover(t.hover())
        .on_press(move |s: &mut State| s.show_beside(&open))
        .on_button(move |s: &mut State, button, _tx: &mut rune::Tx| {
            let hit = button == rune::PointerButton::Middle;
            if hit { s.close_beside_tab(&middle); }
            hit
        })
        .on_key(move |s: &mut State, k: &KeyEvent, tx: &mut rune::Tx| {
            let last = keys.len().saturating_sub(1);
            let to = match k.key {
                rune::Key::Right => if index >= last { 0 } else { index + 1 },
                rune::Key::Left => if index == 0 { last } else { index - 1 },
                rune::Key::Home => 0,
                rune::Key::End => last,
                rune::Key::Enter => { s.show_beside(&keys[index]); return true; }
                rune::Key::Text(ref typed) if typed == " " => { s.show_beside(&keys[index]); return true; }
                rune::Key::Delete | rune::Key::Backspace => { s.close_beside_tab(&keys[index]); tx.focus(format!("side-tab-{}", index.min(last.saturating_sub(1))), true); return true; }
                _ => return false,
            };
            tx.scroll_into_view_in("side-tabs-scroll", format!("side-tab-{to}"));
            tx.focus(format!("side-tab-{to}"), true);
            true
        })
        .child(el().size(13.0, 13.0).shrink_by(0.0).center().child(mark))
        .child(text(tab.label.clone()).font(theme::body_medium_13()).color(if on { t.text } else { t.muted }).w((width - 65.0).max(0.0)).min_w(0.0).truncate());
    // The ✕ shows on the shown tab and under the pointer. It stands beside the tab, not in it: a press on it must not open the tab first.
    let seen = on || s.side.hover_tab == Some(index);
    let close = icon_button_sized(format!("side-tab-close-{index}"), icons::X, &format!("Close {}", tab.label), t.muted, t, 20.0, 12.0)
        .absolute(width - 27.0, (tab_h - 20.0) / 2.0).opacity(if seen { 1.0 } else { 0.0 }).on_press(move |s: &mut State| s.close_beside_tab(&shut));
    el().key(format!("side-tab-slot-{index}")).w(width).h(tab_h).shrink_by(0.0)
        .on_hover_change(move |s: &mut State, inside: bool, _tx: &mut rune::Tx| if inside { s.side.hover_tab = Some(index) } else if s.side.hover_tab == Some(index) { s.side.hover_tab = None })
        .child(crate::ripple::tab(face, &key, t.text, 0.16))
        .child(close)
        // `tab-in`, as the app's own strip.
        .transition(Transition::asymmetric(Transition::offset(0.0, 4.0).combined(Transition::opacity()), Transition::opacity()))
        .transition_motion(theme::TAB_IN, rune::Anim::INSTANT)
        .transition_opacity_motion(theme::TAB_IN, rune::Anim::INSTANT)
}

fn dot(t: &Theme, side: &SideChatSummary) -> El {
    let ink = match side.status.as_str() { "running" => t.accent, "needs_attention" => t.warn, "error" => t.danger, "done" => t.ok, _ => t.muted };
    el().size(7.0, 7.0).radius(3.5).fill(ink).shrink_by(0.0)
}

/// Who answers, whether it is held to reading and how it got its context (an ordinary chat says its project); and what can
/// be done with the whole chat. One row with the page's header. None while no chat is here.
pub(crate) fn facts(s: &State, t: &Theme) -> Option<El> {
    let live = s.side.session.as_ref();
    if !s.side.has_chat() { return None; }
    let side = shown(s).and_then(|id| side_tabs(s).into_iter().find(|side| side.id == id));
    let line = row().key("side-facts").w_full().h(HEADER_H).px(12.0).gap(8.0).center_y()
        .child(el().absolute(0.0, HEADER_H - 1.0).w_full().h(1.0).fill(t.hairline()));
    if s.side.discard != Discard::No {
        let busy = s.side.discard == Discard::Busy;
        return Some(line.child(text("Hide for good? File changes stay.").font(theme::small()).color(t.text_2).truncate().shrink().min_w(0.0))
            .child(el().grow(1.0))
            .child(crate::ui::small_action(t, "side-discard-no", "Keep", crate::ui::SmallTone::Ghost, !busy, None).on_press(|s: &mut State| s.side.discard = Discard::No))
            .child(crate::ui::small_action(t, "side-discard-yes", if busy { "Discarding…" } else { "Discard" }, crate::ui::SmallTone::Failed, !busy, None).on_press(State::discard_side)));
    }
    let mut line = line;
    let harness = live.and_then(|x| x.value["harnessId"].as_str()).unwrap_or_default();
    let name = s.harnesses.iter().find(|h| h.id == harness).map_or(harness, |h| &h.display_name);
    if !name.is_empty() { line = line.child(text(name.to_string()).font(theme::small()).color(crate::tab_browser::harness_ink(s, harness)).shrink_by(0.0)); }
    // Its state is the tab's dot and name; a third saying of it would leave no room for the rest.
    let note = match &side {
        Some(side) if side.status.is_empty() => None,
        Some(side) => {
            let context = match side.extra.get("contextMode").and_then(Value::as_str) { Some("fork") => "fork", Some("seed") => "seed", _ => "brief" };
            Some(format!("{} · {context}", if side.read_only { "Read-only" } else { "Prompt-only" }))
        }
        None => live.and_then(|x| x.value["workspace"]["name"].as_str()).map(str::to_string),
    };
    if let Some(note) = note { line = line.child(text(note).font(theme::small()).color(t.muted).truncate().shrink().min_w(0.0)); }
    line = line.child(el().grow(1.0));
    if live.is_none() { return Some(line); }
    if let Some(side) = &side {
        let quote = awui_view::side::side_quote(side, &s.side.source);
        line = line.child(crate::ui::small_action(t, "side-quote", "Add to chat", crate::ui::SmallTone::Neutral, quote.is_some(), None)
            .help(if quote.is_some() { "Quote its answer in this chat's message; nothing is sent" } else { "It has no finished answer to add yet" })
            .on_press(move |s: &mut State| if let Some(quote) = &quote { s.side.draft.focused = false; crate::prompt_ui::put_in_draft(s, quote); }));
    }
    line = line.child(icon_button("side-timeline", icons::CLOCK, "File timeline beside", t.muted, t).on_press(|s: &mut State| s.open_file_timeline(true)))
        .child(icon_button("side-main", icons::SWAP, "Make main", t.muted, t).on_press(crate::side_ui::make_main));
    if side.is_some() { line = line.child(crate::ui::small_action(t, "side-discard", "Discard", crate::ui::SmallTone::Ghost, true, None).on_press(|s: &mut State| s.side.discard = Discard::Asked)); }
    Some(line)
}

/// The strip's open menu, hung from its button.
pub(crate) fn menu(s: &State) -> Option<El> {
    if !s.side.open { return None; }
    match s.side.menu? { Menu::All => all_menu(s), Menu::Add => Some(add_menu(s)), Menu::Effort => None }
}

/// What the + opens here.
fn add_menu(s: &State) -> El {
    let t = &s.theme;
    let session = s.session.as_ref();
    let asked = session.is_some_and(|x| !x.value["side"].is_object()) && !s.turns.is_empty();
    let project = session.is_some_and(|x| !x.workspace_id().is_empty());
    let item = |key: &str, glyph, label: &str, enabled: bool, run: fn(&mut State)| {
        let line = row().key(key.to_string()).w_full().h(36.0).px(10.0).gap(8.0).radius(8.0).center_y()
            .role("menuitem").label(label.to_string()).focusable(enabled).disabled(!enabled).hover(t.hover())
            .on_press(move |s: &mut State| if enabled { s.side.menu = None; run(s) })
            .child(icon("mark", glyph, 14.0, t.muted))
            .child(text(label.to_string()).font(TextStyle::new(13.5, 400.0).lh(18.0)).color(if enabled { t.text } else { t.muted }));
        crate::ripple::row(line, key, 8.0, t.text, 0.16)
    };
    let list = col().key("side-add-menu").w(220.0).radius(12.0).px(5.0).py(6.0).gap(1.0).fill(t.dock()).border(1.0, t.hairline_strong()).role("menu").label("Open another chat here").focus_group()
        .on_escape(|s: &mut State, tx: &mut rune::Tx| { s.side.menu = None; tx.return_focus(ADD, true); })
        .child(item("side-add-side", icons::CHAT, "New side chat", asked, |s| crate::side_ui::ask(s, None)))
        .child(item("side-add-chat", icons::PLUS, "New chat", project, crate::side_ui::new_chat))
        .child(item("side-add-pick", icons::SEARCH, "Open a chat…", true, crate::side_ui::pick_another));
    crate::menus_ui::anchored(list, ADD, Side::Bottom, Align::Start, 4.0, false)
}

/// Every side chat of this one.
fn all_menu(s: &State) -> Option<El> {
    let t = &s.theme;
    let shown = shown(s).unwrap_or_default();
    let rows = listed(s).into_iter().enumerate().map(|(index, side)| {
        let (id, on, key) = (side.id.clone(), side.id == shown, format!("side-all-{index}"));
        let readout = side_chat_readout(&side.status);
        let line = row().key(key.clone()).w_full().h(36.0).px(10.0).gap(8.0).radius(8.0).center_y()
            .role("menuitem").label(format!("{} · {}", title(&side), readout.word)).a11y_selected(on).focusable(true)
            .hover(t.hover()).fill(if on { t.hover() } else { rune::Color::TRANSPARENT })
            .on_press(move |s: &mut State| s.open_side_tab(&id))
            .child(dot(t, &side))
            .child(text(title(&side).to_string()).font(TextStyle::new(13.5, 400.0).lh(18.0)).color(t.text).truncate().grow(1.0).min_w(0.0))
            .child(text(if side.interrupted { "Stopped".to_string() } else { readout.word }).font(theme::label()).color(if asks(&side) { t.warn } else { t.muted }).shrink_by(0.0));
        crate::ripple::row(line, &key, 8.0, t.text, 0.16)
    });
    let list = col().key("side-tabs-menu").w(300.0).radius(12.0).px(5.0).py(6.0).fill(t.dock()).border(1.0, t.hairline_strong()).role("menu").label("All side chats").focus_group()
        .on_escape(|s: &mut State, tx: &mut rune::Tx| { s.side.menu = None; tx.return_focus(ALL, true); })
        .child(col().key("side-all-rows").w_full().max_h(360.0).gap(1.0).scroll(ScrollSpec { stick_bottom: false }).children(rows));
    Some(crate::menus_ui::anchored(list, ALL, Side::Bottom, Align::End, 4.0, false))
}

/// Three side chats, two of them open as tabs and one that waits for an answer; for the stills and the tests.
pub(crate) fn scene(s: &mut State) {
    let sides = serde_json::json!([
        {"id":"b","title":"Is there a simpler way to do this?","status":"running","readOnly":true,"contextMode":"seed","sessionId":"claude:2"},
        {"id":"c","title":"What does the lock protect?","status":"needs_attention","readOnly":false,"contextMode":"brief","sessionId":"fake:3"},
        {"id":"a","title":"Why did it choose that approach?","status":"done","readOnly":true,"contextMode":"fork","sessionId":"fake:1"},
    ]);
    let mut main: serde_json::Value = serde_json::from_str(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/plain.json"))).expect("recorded chat");
    let mut side = main.clone();
    main["sideChats"] = sides.clone();
    main["harnessId"] = "fake".into();
    side["chatId"] = "side-b".into();
    side["sessionId"] = "claude:2".into();
    side["harnessId"] = "claude".into();
    side["side"] = sides[0].clone();
    s.session = Some(crate::session::Session::recorded("http://127.0.0.1:1", "main", main));
    s.apply_session();
    s.player.no_stream = true;
    let key = parent(s).expect("the parent");
    let tabs = s.side.tabs.entry(key.clone()).or_default();
    tabs.show("a");
    tabs.show("b");
    s.side.session = Some(crate::session::Session::recorded("http://127.0.0.1:1", "side-b", side));
    s.side.fold();
    s.side.parent = Some(key);
    crate::side_ui::show(s);
}
