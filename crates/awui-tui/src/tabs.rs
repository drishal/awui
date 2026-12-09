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

pub fn strip(state: &TabState, number: u16) -> String {
    if state.tabs.is_empty() { return String::new(); }
    let labels = state.tabs.iter().enumerate().map(|(index, tab)| {
        let title = if tab.title.is_empty() { "New chat" } else { tab.title.as_str() };
        let shown = if index as i64 == state.active { "›" } else { " " };
        format!(" {} {}:{} {}{}", shown, index + 1, tab.harness_id, title, if tab.unread == Some(true) { " ·" } else { "" })
    }).collect::<Vec<_>>().join("│");
    crate::text::clip(&labels, number as usize)
}

pub fn close(state: &TabState) -> TabState { close_tab(state, state.active) }
pub fn reorder(state: &TabState, step: i32) -> TabState { move_tab(state, state.active, state.active + step as i64) }

pub fn at_position(state: &TabState, position: u16) -> Option<usize> {
    let mut x = 0usize;
    for (index, tab) in state.tabs.iter().enumerate() {
        let title = if tab.title.is_empty() { "New chat" } else { tab.title.as_str() };
        let width = 1 + 1 + (index + 1).to_string().len() + 1 + crate::text::width(&tab.harness_id) + 1 + 1 + crate::text::width(title) + if tab.unread == Some(true) { 2 } else { 0 };
        if (position as usize) < x + width { return Some(index); }
        x += width + 1;
    }
    None
}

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
        assert!(app.leader && app.show_help);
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
        assert!(crate::input::display_key("v").contains("C-x"));
        assert!(!crate::input::display_key("ctrl+x v / SPC v").contains("C-x C-x"));
    }

    use super::*;
    #[test]
    fn a_click_targets_the_same_tab_as_the_number_shown() {
        let state = TabState { tabs: vec![awui_view::tabs::Tab { title: "one".into(), harness_id: "fake".into(), ..Default::default() }, awui_view::tabs::Tab { title: "two".into(), harness_id: "fake".into(), ..Default::default() }], active: 0 };
        assert_eq!(at_position(&state, 0), Some(0));
        let edge = "  1:fake one".len() as u16 + 1;
        assert_eq!(at_position(&state, edge), Some(1));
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
        assert_eq!(strip(&moved, 100), "   1:fake One│   2:fake Three│ › 3:fake Two");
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
