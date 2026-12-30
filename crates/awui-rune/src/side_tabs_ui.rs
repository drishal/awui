//! The side pane's head when it holds this chat's side chats (`/btw`): one tab per open one, a new one, all of them,
//! and under it who answers and what it may do. A tab is only a view of a side chat: closing one never stops or discards it.
use rune::{Align, El, KeyEvent, ScrollSpec, Side, TextStyle, Transition, col, el, row, text};
use awui_view::context_panel::{SideChatSummary, side_chat_readout};
use crate::r2::{Destination, Reply};
use crate::theme::{self, Theme};
use crate::ui::{hairline, icon_button, icon_button_sized, icons};
use crate::State;

const ALL: &str = "side-tabs-all";
const ROW_H: f32 = 44.0;
const TAB_H: f32 = 32.0;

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
fn tabs(s: &State) -> Vec<SideChatSummary> {
    let (Some(parent), listed, shown) = (parent(s), listed(s), shown(s)) else { return Vec::new() };
    let Some(open) = s.side.tabs.get(&parent) else { return Vec::new() };
    open.ids().iter().filter_map(|id| listed.iter().find(|side| &side.id == id).cloned().or_else(|| (shown.as_ref() == Some(id)).then(|| {
        let own = s.side.session.as_ref().filter(|_| s.side.target.is_none());
        own.and_then(|x| serde_json::from_value(x.value["side"].clone()).ok()).unwrap_or_else(|| SideChatSummary { id: id.clone(), ..Default::default() })
    }))).collect()
}

impl State {
    /// Show one of this chat's side chats, by its durable id: one with no live chat, after a restart say, is resumed.
    pub(crate) fn open_side_tab(&mut self, id: &str) {
        crate::side_ui::show(self);
        self.side.menu = false;
        if shown(self).as_deref() == Some(id) && self.side.error.is_none() { return; }
        let (Some(base), Some(key)) = (self.base.clone(), parent(self)) else { return };
        let Some(parent) = self.session.as_ref().map(|session| session.chat_id.clone()) else { return };
        // The one before leaves at once: what is typed while this one opens must never reach it.
        self.side.leave();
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

    /// Close one tab. The side chat goes on; the shown one gives way to its neighbour, and the last one to the pane's end.
    pub(crate) fn close_side_tab(&mut self, id: &str) {
        let Some(key) = parent(self) else { return };
        let was = shown(self).as_deref() == Some(id);
        // The neighbour is one of the tabs on screen: a discarded side chat's id may still be kept.
        let seen: Vec<String> = tabs(self).into_iter().map(|side| side.id).collect();
        let next = self.side.tabs.entry(key).or_default().close(id, &seen);
        if !was { return; }
        match next {
            Some(next) => self.open_side_tab(&next),
            None => { self.ops.bump(Destination::Side); self.side.close(); }
        }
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

/// The tabs' head, or none when the pane holds an ordinary chat.
pub(crate) fn head(s: &State, t: &Theme) -> Option<El> {
    let shown = shown(s)?;
    let tabs = tabs(s);
    // As the app's own strip: every tab narrows toward a readable floor, then the strip scrolls.
    let room = rune::memo::layout_with("side-tabs-row", |r| r[2]).unwrap_or(360.0) - 24.0 - 3.0 * 28.0 - 3.0 * 4.0;
    let width = (room / tabs.len().max(1) as f32).clamp(112.0, 200.0);
    let at = tabs.iter().position(|side| side.id == shown);
    let ids: std::sync::Arc<[String]> = tabs.iter().map(|side| side.id.clone()).collect();
    let mut list = row().key("side-tabs-list").role("tablist").label("Side chats").h(ROW_H).center_y();
    if let Some(at) = at {
        // One flight per tab width: a pane that is resized, or a tab that narrows the others, moves the tabs at once.
        let (x, w, _) = crate::sliding_indicator::place(&format!("side-tabs-face-{width}"), at as f32 * width, width, false, false);
        list = list.child(el().key("side-tabs-face").absolute(x, (ROW_H - TAB_H) / 2.0).w(w).h(TAB_H).radius(8.0).fill(t.active())
            .frame_motion(rune::Anim::INSTANT).offset_motion(rune::Anim::INSTANT));
    }
    for (index, side) in tabs.iter().enumerate() { list = list.child(tab(t, side, index, at == Some(index), width, &ids)); }
    let reveal = el().key(format!("side-tabs-reveal-{shown}-{}-{}", tabs.len(), room.round())).size(0.0, 0.0)
        .on_layout_tx(move |_s: &mut State, _rect: [f32; 4], tx: &mut rune::Tx| if let Some(at) = at { tx.scroll_into_view_in("side-tabs-scroll", format!("side-tab-{at}")) });
    let waiting = listed(s).iter().any(|side| asks(side) && side.id != shown);
    let all = el().size(28.0, 28.0)
        .child(icon_button(ALL, icons::CHEVRON_DOWN, if waiting { "All side chats, one needs you" } else { "All side chats" }, t.muted, t)
            .expanded(s.side.menu).on_press(|s: &mut State| s.side.menu = !s.side.menu))
        .children(waiting.then(|| el().key("side-tabs-waiting").absolute(18.0, 4.0).size(7.0, 7.0).radius(3.5).fill(t.warn)));
    let strip = row().key("side-tabs-row").w_full().h(ROW_H).px(12.0).gap(4.0).center_y()
        .child(reveal)
        .child(el().key("side-tabs-scroll").shrink().min_w(0.0).h(ROW_H).scroll_x().child(list))
        .child(icon_button("side-tabs-new", icons::PLUS, "New side chat", t.muted, t).on_press(|s: &mut State| crate::side_ui::ask(s, None)))
        .child(all)
        .child(el().grow(1.0))
        .child(icon_button("side-close", icons::X, "Close the chat beside", t.muted, t).on_press(|s: &mut State| {
            s.ops.bump(Destination::Side);
            s.side.close();
        }));
    Some(col().key("side-head").w_full().child(strip).child(hairline(t)).child(facts(s, t, tabs.get(at.unwrap_or(0)))))
}

fn tab(t: &Theme, side: &SideChatSummary, index: usize, on: bool, width: f32, ids: &std::sync::Arc<[String]>) -> El {
    let readout = side_chat_readout(&side.status);
    let (open, shut, ids) = (side.id.clone(), side.id.clone(), ids.clone());
    let key = format!("side-tab-{index}");
    let face = row().key(key.clone()).role("tab").label(format!("{} · {}", title(side), readout.word)).focusable(true).expanded(on)
        .w(width).h(TAB_H).pl(10.0).pr(30.0).gap(7.0).radius(8.0).center_y().hover(if on { rune::Color::TRANSPARENT } else { t.hover() })
        .on_press({ let open = open.clone(); move |s: &mut State| s.open_side_tab(&open) })
        .on_key(move |s: &mut State, k: &KeyEvent, tx: &mut rune::Tx| {
            let last = ids.len().saturating_sub(1);
            let to = match k.key {
                rune::Key::Right => if index >= last { 0 } else { index + 1 },
                rune::Key::Left => if index == 0 { last } else { index - 1 },
                rune::Key::Home => 0,
                rune::Key::End => last,
                rune::Key::Enter => { s.open_side_tab(&ids[index]); return true; }
                rune::Key::Text(ref typed) if typed == " " => { s.open_side_tab(&ids[index]); return true; }
                rune::Key::Delete | rune::Key::Backspace => { s.close_side_tab(&ids[index]); tx.focus(format!("side-tab-{}", index.min(last.saturating_sub(1))), true); return true; }
                _ => return false,
            };
            tx.scroll_into_view_in("side-tabs-scroll", format!("side-tab-{to}"));
            tx.focus(format!("side-tab-{to}"), true);
            true
        })
        .child(dot(t, side))
        .child(text(title(side).to_string()).font(theme::small()).color(if on { t.text } else { t.muted }).truncate().min_w(0.0));
    // The cross stands beside the tab, not in it: a press on it must not open the tab first.
    el().key(format!("side-tab-slot-{}", side.id)).w(width).h(TAB_H)
        .child(crate::ripple::on(face, &key, 8.0, t.text, 0.14))
        .child(icon_button_sized(format!("side-tab-close-{index}"), icons::X, &format!("Close {}", title(side)), t.muted, t, 22.0, 12.0)
            .absolute(width - 27.0, 5.0).on_press(move |s: &mut State| s.close_side_tab(&shut)))
        // `tab-in`, as the app's own strip.
        .transition(Transition::asymmetric(Transition::offset(0.0, 4.0).combined(Transition::opacity()), Transition::opacity()))
        .transition_motion(theme::TAB_IN, rune::Anim::INSTANT)
        .transition_opacity_motion(theme::TAB_IN, rune::Anim::INSTANT)
}

fn dot(t: &Theme, side: &SideChatSummary) -> El {
    let ink = match side.status.as_str() { "running" => t.accent, "needs_attention" => t.warn, "error" => t.danger, "done" => t.ok, _ => t.muted };
    el().size(7.0, 7.0).radius(3.5).fill(ink).shrink_by(0.0)
}

/// Who answers, whether it is held to reading and how it got its context; and what can be done with the whole side chat.
fn facts(s: &State, t: &Theme, side: Option<&SideChatSummary>) -> El {
    let live = s.side.session.as_ref();
    let mut line = row().key("side-facts").w_full().h(40.0).px(12.0).gap(8.0).center_y();
    if s.side.discard != Discard::No {
        let busy = s.side.discard == Discard::Busy;
        return line.child(text("Hide for good? File changes stay.").font(theme::small()).color(t.text_2).truncate().shrink().min_w(0.0))
            .child(el().grow(1.0))
            .child(crate::ui::small_action(t, "side-discard-no", "Keep", crate::ui::SmallTone::Ghost, !busy, None).on_press(|s: &mut State| s.side.discard = Discard::No))
            .child(crate::ui::small_action(t, "side-discard-yes", if busy { "Discarding…" } else { "Discard" }, crate::ui::SmallTone::Failed, !busy, None).on_press(State::discard_side));
    }
    let harness = live.and_then(|x| x.value["harnessId"].as_str()).unwrap_or_default();
    let name = s.harnesses.iter().find(|h| h.id == harness).map_or(harness, |h| &h.display_name);
    if !name.is_empty() { line = line.child(text(name.to_string()).font(theme::small()).color(crate::tab_browser::harness_ink(s, harness)).shrink_by(0.0)); }
    // Its state is the tab's dot and name; a third saying of it would leave no room for the rest.
    if let Some(side) = side.filter(|side| !side.status.is_empty()) {
        let context = match side.extra.get("contextMode").and_then(serde_json::Value::as_str) { Some("fork") => "fork", Some("seed") => "seed", _ => "brief" };
        line = line.child(text(format!("{} · {context}", if side.read_only { "Read-only" } else { "Prompt-only" })).font(theme::small()).color(t.muted).truncate().shrink().min_w(0.0));
    }
    line = line.child(el().grow(1.0));
    if live.is_some() {
        let quote = side.and_then(|side| awui_view::side::side_quote(side, &s.side.source));
        line = line.child(crate::ui::small_action(t, "side-quote", "Add to chat", crate::ui::SmallTone::Neutral, quote.is_some(), None)
                .help(if quote.is_some() { "Quote its answer in this chat's message; nothing is sent" } else { "It has no finished answer to add yet" })
                .on_press(move |s: &mut State| if let Some(quote) = &quote { s.side.draft.focused = false; crate::prompt_ui::put_in_draft(s, quote); }))
            .child(icon_button("side-timeline", icons::CLOCK, "File timeline beside", t.muted, t).on_press(|s: &mut State| s.open_file_timeline(true)))
            .child(icon_button("side-main", icons::SWAP, "Make main", t.muted, t).on_press(crate::side_ui::make_main))
            .child(crate::ui::small_action(t, "side-discard", "Discard", crate::ui::SmallTone::Ghost, true, None).on_press(|s: &mut State| s.side.discard = Discard::Asked));
    }
    line
}

/// Every side chat of this one, hung from the head's chevron.
pub(crate) fn menu(s: &State) -> Option<El> {
    if !s.side.menu || !s.side.open { return None; }
    let t = &s.theme;
    let shown = shown(s)?;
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
        .on_escape(|s: &mut State, tx: &mut rune::Tx| { s.side.menu = false; tx.return_focus(ALL, true); })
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
