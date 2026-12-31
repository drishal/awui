//! Tab labels and snapshot identity. The shared `tabs` and `tab_order` modules own every state transition.
//! A tab close only drops this client's stream: it never stops or disposes the server-side chat.
use awui_view::session::Session;
use awui_view::tab_order::move_tab;
use awui_view::tabs::{TabChatSnapshot, TabState, TabWorkspace, close_tab};
use serde_json::Value;

pub fn snapshot(session: &Session) -> TabChatSnapshot {
    TabChatSnapshot {
        chat_id: Some(session.chat_id.clone()),
        session_id: session.value.get("sessionId").and_then(Value::as_str).map(str::to_string),
        harness_id: session.value.get("harnessId").and_then(Value::as_str).unwrap_or_default().into(),
        workspace: TabWorkspace { path: session.value.pointer("/workspace/path").and_then(Value::as_str).unwrap_or_default().into() },
        title: session.value.get("title").and_then(Value::as_str).filter(|title| !title.trim().is_empty()).unwrap_or("New chat").into(),
    }

}

use ratatui::layout::Rect;
use ratatui::widgets::Paragraph;
use crate::input::Action;
use crate::text::{bold, clip, span, width as cells};
use crate::theme::Role;

/// What a background tab wants: an answer, the pulse of a run, or a look at what it finished.
fn state(app: &crate::app::App, tab: &awui_view::tabs::Tab) -> Option<(&'static str, Role)> {
    let value = tab.chat_id.is_some().then(|| app.live.get(&tab.key)).flatten().map(|live| &live.session.value);
    if value.and_then(|value| value.get("pending")).and_then(Value::as_array).is_some_and(|pending| !pending.is_empty()) { return Some(("?", Role::Warn)); }
    if value.and_then(|value| value.get("status")).and_then(Value::as_str).is_some_and(|status| matches!(status, "running" | "starting" | "stopping" | "compacting")) { return Some((app.activity(), Role::Accent)); }
    (tab.unread == Some(true)).then(|| (app.icons.mark(crate::icons::Mark::Unread), Role::Accent))
}

/// A tab's columns, and from which width the row is a strip rather than one title with arrows.
const WIDEST: usize = 28;
const NARROWEST: usize = 14;
const STRIP: u16 = 44;

/// How wide each tab is and which of them are shown: all when they fit, else the open one's page of them.
fn window(count: usize, active: usize, room: usize) -> (usize, std::ops::Range<usize>) {
    if count == 0 { return (0, 0..0); }
    if count * (NARROWEST + 1) <= room + 1 { return (((room + 1) / count - 1).min(WIDEST), 0..count); }
    // Either end may hold a count of what is past it.
    let room = room.saturating_sub(8);
    let shown = ((room + 1) / (NARROWEST + 1)).clamp(1, count);
    let from = (active / shown * shown).min(count - shown);
    (((room + 1) / shown).saturating_sub(1).clamp(1, WIDEST), from..from + shown)
}

/// `1 Title x`, `2 Title`, `+` along the top of the chat, each on a face of its own: the open one is the brighter.
pub fn draw(frame: &mut ratatui::Frame, app: &crate::app::App, area: Rect) {
    let count = app.tabs.tabs.len();
    if area.is_empty() || count == 0 { return; }
    let active = (app.tabs.active.max(0) as usize).min(count - 1);
    let put = |frame: &mut ratatui::Frame, x: u16, words: Vec<crate::text::Cell>, action: Action| {
        let wide = words.iter().map(|cell| cells(&cell.text)).sum::<usize>() as u16;
        let rect = Rect::new(x, area.y, wide, 1).intersection(area);
        frame.render_widget(Paragraph::new(crate::view::line(&app.theme, &words)), rect);
        app.hits.borrow_mut().push((rect, action));
        x + wide
    };
    let title = |tab: &awui_view::tabs::Tab| if tab.title.is_empty() { "New chat".to_owned() } else { tab.title.clone() };
    if area.width < STRIP {
        let place = format!("{}/{count} ", active + 1);
        let room = (area.width as usize).saturating_sub(cells(&place) + 14);
        let x = put(frame, area.x + 1, vec![span("‹ ", Role::Muted)], Action::StepTab(-1));
        let x = put(frame, x, vec![span(&place, Role::Muted), bold(&clip(&title(&app.tabs.tabs[active]), room), Role::Text)], Action::None);
        let x = put(frame, x, vec![span(" x", Role::Muted)], Action::CloseTab);
        let x = put(frame, x, vec![span(" ›", Role::Muted)], Action::StepTab(1));
        // Another chat's question must not hide behind the one on screen.
        let waiting = app.tabs.tabs.iter().enumerate().find(|(index, tab)| *index != active && state(app, tab).is_some_and(|(mark, _)| mark == "?"));
        if let Some((index, _)) = waiting { put(frame, x, vec![span("  ?", Role::Warn)], Action::SwitchTab(index)); }
        put(frame, area.right().saturating_sub(2), vec![span("+", Role::Muted)], Action::New);
        return;
    }
    let (wide, shown) = window(count, active, area.width as usize - 4);
    let mut x = area.x;
    if shown.len() < count {
        let words = if shown.start > 0 { format!("‹{}", shown.start) } else { String::new() };
        put(frame, x, vec![span(&format!("{words:<4}"), Role::Muted)], if shown.start > 0 { Action::SwitchTab(shown.start - 1) } else { Action::None });
        x += 4;
    }
    for index in shown.clone() {
        let (tab, open) = (&app.tabs.tabs[index], index == active);
        let rect = Rect::new(x, area.y, wide as u16, 1);
        let (mark, role) = state(app, tab).filter(|_| !open).map_or_else(|| ((index + 1).to_string(), if open { Role::Accent } else { Role::Muted }), |(mark, role)| (mark.to_owned(), role));
        let lead = format!(" {mark} ");
        let name = clip(&title(tab), wide.saturating_sub(cells(&lead) + if open { 4 } else { 1 }));
        let words = [span(&lead, role), if open { bold(&name, Role::Text) } else { span(&name, Role::Muted) }];
        crate::frame::fill(frame, rect, if open { app.theme.raised } else { app.theme.prompt });
        frame.render_widget(Paragraph::new(crate::view::line(&app.theme, &words)), rect);
        app.hits.borrow_mut().push((rect, Action::SwitchTab(index)));
        if open {
            let close = Rect::new(rect.right() - 3, area.y, 3, 1);
            frame.render_widget(Paragraph::new(crate::view::line(&app.theme, &[span(" x ", Role::Muted)])), close);
            app.hits.borrow_mut().push((close, Action::CloseTab));
        }
        x += wide as u16 + 1;
    }
    if shown.end < count { put(frame, x, vec![span(&format!("{}›", count - shown.end), Role::Muted)], Action::SwitchTab(shown.end)); x += 4; }
    put(frame, x - 1, vec![span(" + ", Role::Muted)], Action::New);
}

pub fn close(state: &TabState) -> TabState { close_tab(state, state.active) }
pub fn reorder(state: &TabState, step: i32) -> TabState { move_tab(state, state.active, state.active + step as i64) }

#[cfg(test)]
mod hit_tests {
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

    fn press(app: &mut crate::app::App, code: KeyCode, modifiers: KeyModifiers) {
        let event = KeyEvent::new(code, modifiers);
        if crate::handle_key(app, &event, 20) { return; }
        let decision = crate::input::decide(app.key_state(), &crate::key_name(&event), match code { KeyCode::Char(character) => Some(character), _ => None }, modifiers.contains(KeyModifiers::CONTROL), app.status().working);
        app.focus = decision.focus;
        app.action(decision.action, 20);
    }


    #[test]
    fn navigation_surfaces_and_both_leaders_precede_composer_keys() {
        let mut app = crate::app::App::recorded(serde_json::json!({"status":"idle","items":[]}));
        app.set_session_in_tab(crate::app::fixture_session_id("first"), false);
        app.composer.paste("draft");
        for (index, key) in ['x', 'v', ' '].into_iter().enumerate() {
            press(&mut app, KeyCode::Char(key), KeyModifiers::NONE);
            assert_eq!(app.composer.draft.text, format!("draft{}", "xv ".chars().take(index + 1).collect::<String>()));
            assert!(app.picker.is_none());
        }
        app.composer.clear();
        app.composer.paste("draft");
        press(&mut app, KeyCode::Char('x'), KeyModifiers::CONTROL);
        assert!(app.leader);
        press(&mut app, KeyCode::Char('v'), KeyModifiers::NONE);
        assert_eq!(app.vim.style, crate::vim::KeybindStyle::Vim);
        assert!(!app.leader);
        assert_eq!(app.composer.draft.text, "draft");

        press(&mut app, KeyCode::Char('x'), KeyModifiers::CONTROL);
        assert!(app.leader, "C-x must also work in vim NORMAL");
        press(&mut app, KeyCode::Char('v'), KeyModifiers::NONE);
        assert_eq!(app.vim.style, crate::vim::KeybindStyle::Emacs);

        app.vim = crate::vim::Vim::new(crate::vim::KeybindStyle::Vim);
        press(&mut app, KeyCode::Char(' '), KeyModifiers::NONE);
        assert!(app.leader);
        press(&mut app, KeyCode::Char('v'), KeyModifiers::NONE);
        assert_eq!(app.vim.style, crate::vim::KeybindStyle::Emacs);

        press(&mut app, KeyCode::Char('k'), KeyModifiers::CONTROL);
        assert!(app.palette.is_some());
        for key in ['j', '/', '@', ' '] { press(&mut app, KeyCode::Char(key), KeyModifiers::NONE); }
        assert_eq!(app.palette.as_ref().map(|palette| palette.query.as_str()), Some("j/@ "));
        assert_eq!(app.composer.draft.text, "draft");
        press(&mut app, KeyCode::Esc, KeyModifiers::NONE);

        press(&mut app, KeyCode::Char('s'), KeyModifiers::CONTROL);
        assert!(app.find.as_ref().is_some_and(|find| find.editing));
        press(&mut app, KeyCode::Char('x'), KeyModifiers::NONE);
        assert_eq!(app.find.as_ref().map(|find| find.query.as_str()), Some("x"));
        assert_eq!(app.composer.draft.text, "draft");
        press(&mut app, KeyCode::Esc, KeyModifiers::NONE);

        press(&mut app, KeyCode::Char('x'), KeyModifiers::CONTROL);
        press(&mut app, KeyCode::Char('x'), KeyModifiers::CONTROL);
        assert!(!app.leader);
        press(&mut app, KeyCode::Char('n'), KeyModifiers::NONE);
        assert!(app.composer.draft.text.ends_with('n'));

        app.move_tab(-1);
        assert_eq!(crate::input::bindings().iter().filter(|binding| binding.action == crate::input::Action::Leader('v')).count(), 1);
        assert!(crate::input::bindings().iter().any(|binding| binding.printed() == "C-x v"));
    }

    use super::*;
    #[test]
    fn a_crowded_row_keeps_the_open_tab_and_counts_the_rest() {
        assert_eq!(window(1, 0, 124), (28, 0..1), "one tab is not the whole row");
        assert_eq!(window(5, 1, 124), (24, 0..5), "tabs share the row equally");
        assert_eq!(window(12, 0, 124), (15, 0..7));
        assert_eq!(window(12, 11, 124), (15, 5..12), "the last page is a full one");
        assert_eq!(window(9, 4, 40), (15, 4..6));
        assert_eq!(window(0, 0, 50), (0, 0..0));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use awui_view::tabs::Tab;

    #[test]
    fn shared_close_and_move_choose_the_same_tab_by_identity() {
        let one = Tab { key: "one".into(), title: "One".into(), harness_id: "fake".into(), ..Default::default() };
        let two = Tab { key: "two".into(), title: "Two".into(), harness_id: "fake".into(), ..Default::default() };
        let three = Tab { key: "three".into(), title: "Three".into(), harness_id: "fake".into(), ..Default::default() };
        let state = TabState { tabs: vec![one, two, three], active: 1 };
        let moved = move_tab(&state, 1, 2);
        assert_eq!(moved.active, 2);
        assert_eq!(moved.tabs[0].key, "one");
        let closed = close(&moved);
        assert_eq!(closed.active, 1);
        assert_eq!(closed.tabs[closed.active as usize].key, "three");
        let one_chat = Tab { chat_id: Some("first".into()), session_id: Some("fake:first".into()), ..Default::default() };
        let second_chat = Tab { chat_id: Some("second".into()), session_id: Some("fake:second".into()), ..Default::default() };
        let mut counter = 0;
        let first = awui_view::tabs::place_tab(&TabState { tabs: vec![], active: -1 }, &one_chat, false, 100, &mut counter);
        let second = awui_view::tabs::place_tab(&first, &second_chat, true, 100, &mut counter);
        assert_eq!(second.active, 1);
        assert_eq!(second.tabs.len(), 2);
        assert_eq!(close(&TabState { tabs: vec![], active: -1 }).active, -1);
    }

    #[test]
    fn switching_preserves_per_tab_editing_state_and_closing_keeps_the_neighbour() {
        let mut app = crate::app::App::recorded(serde_json::json!({"status":"idle","items":[]}));
        app.tabs = awui_view::tabs::no_tabs();
        app.live.clear();
        app.set_session_in_tab(crate::app::fixture_session_id("first"), false);
        assert_eq!(usize::from(app.session.is_some()) + app.live.len(), 1, "after first: {:?}", app.tabs);
        assert_eq!(app.tabs.active, 0);
        app.composer.paste("one unsent prompt");
        app.composer.draft.cursor = 3;
        app.open.insert("fold-one".into());
        app.scroll = 8;
        app.set_session_in_tab(crate::app::fixture_session_id("second"), true);
        assert_eq!(usize::from(app.session.is_some()) + app.live.len(), 2);
        assert_eq!(app.tabs.active, 1, "second inserted tab must be active: {:?} open={} live={}", app.tabs, app.session.is_some(), app.live.len());
        assert!(app.open.is_empty());
        app.composer.paste("two unsent prompt");
        app.switch_tab(0);
        assert_eq!(usize::from(app.session.is_some()) + app.live.len(), 2);
        assert_eq!(app.composer.draft.text, "one unsent prompt", "after restore {:?}", app.tabs);
        assert_eq!(app.composer.draft.cursor, 3);
        assert!(app.open.contains("fold-one"));
        assert_eq!(app.scroll, 8);
        app.move_tab(1);
        assert_eq!(app.tabs.active, 1);
        assert_eq!(app.session.as_ref().unwrap().chat_id, "first");
        app.close_tab();
        assert_eq!(app.tabs.active, 0);
        assert_eq!(app.composer.draft.text, "two unsent prompt");
        assert_eq!(usize::from(app.session.is_some()) + app.live.len(), 1);
        app.close_tab();
        assert!(app.session.is_none());
        assert_eq!(app.tabs.active, -1);
    }

    #[test]
    fn the_strip_says_what_a_tab_wants_and_the_middle_button_closes_one() {
        use crossterm::event::{KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
        let mut app = crate::app::App::recorded(serde_json::json!({"status":"idle","items":[]}));
        app.tabs = awui_view::tabs::no_tabs();
        app.live.clear();
        let mut asking = crate::app::fixture_session_id("asking");
        asking.value["pending"] = serde_json::json!([{"id":"r"}]);
        app.set_session_in_tab(asking, true);
        app.set_session_in_tab(crate::app::fixture_session_id("done"), true);
        app.set_session_in_tab(crate::app::fixture_session_id("shown"), true);
        app.tabs.tabs[1].unread = Some(true);
        let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(100, 1)).unwrap();
        let mut strip = |app: &crate::app::App| {
            app.hits.borrow_mut().clear();
            terminal.draw(|frame| draw(frame, app, frame.area())).unwrap();
            terminal.backend().buffer().content().iter().map(|cell| cell.symbol()).collect::<String>()
        };
        let row = strip(&app);
        assert!(row.starts_with(" ? ") && row.contains(&format!(" {} ", app.icons.mark(crate::icons::Mark::Unread))) && row.contains(" 3 ") && row.trim_end().ends_with('+'), "{row}");
        let middle = |column| MouseEvent { kind: MouseEventKind::Down(MouseButton::Middle), column, row: 0, modifiers: KeyModifiers::NONE };
        crate::events::mouse(&mut app, &middle(2), 0);
        assert_eq!((app.tabs.tabs.len(), app.tabs.active, app.live.len()), (2, 1, 1));
        assert_eq!(app.session.as_ref().unwrap().chat_id, "shown", "closing another tab leaves the chat on screen");
        strip(&app);
        crate::events::mouse(&mut app, &middle(31), 0);
        assert_eq!(app.session.as_ref().unwrap().chat_id, "done");
    }

    #[test]
    fn switching_tabs_restores_the_composer_text_caret_and_history_position() {
        let mut first = crate::app::fixture_session_id("first");
        first.value["items"] = serde_json::json!([
            {"kind":"user","id":"first-prompt","text":"an earlier sent prompt"},
            {"kind":"assistant","id":"first-answer","text":"done"},
            {"kind":"user","id":"latest-prompt","text":"a later sent prompt"}
        ]);
        let mut app = crate::app::App::recorded(serde_json::json!({"status":"idle","items":[]}));
        app.set_session_in_tab(first, false);
        app.action(crate::input::Action::Composer(crate::composer::EditAction::History(true)), 20);
        app.action(crate::input::Action::Composer(crate::composer::EditAction::History(true)), 20);
        assert_eq!(app.composer.recall.as_ref().expect("history position").index, 1);
        app.composer.left();

        app.set_session_in_tab(crate::app::fixture_session_id("second"), true);
        app.composer.paste("the other tab's draft");
        app.switch_tab(0);
        assert_eq!(app.composer.draft.text, "an earlier sent prompt");
        assert_eq!(app.composer.draft.cursor, "an earlier sent prompt".len() - 1);
        assert_eq!(app.composer.recall.as_ref().expect("restored history position").index, 1);

        app.action(crate::input::Action::Composer(crate::composer::EditAction::History(false)), 20);
        assert_eq!(app.composer.draft.text, "a later sent prompt");
        assert!(app.composer.recall.is_some());
    }
}
