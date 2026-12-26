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

/// What a background tab wants: nothing, the pulse of a run, or an answer.
fn state(app: &crate::app::App, tab: &awui_view::tabs::Tab) -> Option<(&'static str, Role)> {
    let id = tab.chat_id.as_deref()?;
    let value = &app.live.get(id)?.session.value;
    if value.get("pending").and_then(Value::as_array).is_some_and(|pending| !pending.is_empty()) { return Some(("?", Role::Warn)); }
    matches!(value.get("status").and_then(Value::as_str).unwrap_or(""), "running" | "starting" | "stopping" | "compacting").then(|| (app.activity(), Role::Accent))
}

/// The most tabs that fit together with the open one among them, as a range.
fn window(widths: &[usize], active: usize, room: usize) -> std::ops::Range<usize> {
    if widths.is_empty() { return 0..0; }
    let (mut from, mut to) = (active, active + 1);
    let mut used = widths[active];
    loop {
        if to < widths.len() && used + 2 + widths[to] <= room { used += 2 + widths[to]; to += 1; }
        else if from > 0 && used + 2 + widths[from - 1] <= room { from -= 1; used += 2 + widths[from]; }
        else { return from..to; }
    }
}

/// `1 Title x  2 * Title x   +` on the page itself: the open tab is the bright one on a face.
pub fn draw(frame: &mut ratatui::Frame, app: &crate::app::App, area: Rect) {
    if area.is_empty() || app.tabs.tabs.is_empty() { return; }
    let face = crate::frame::face(area);
    let active = (app.tabs.active.max(0) as usize).min(app.tabs.tabs.len() - 1);
    let mut put = |x: u16, words: Vec<crate::text::Cell>, action: Action| {
        let wide = words.iter().map(|cell| cells(&cell.text)).sum::<usize>() as u16;
        let rect = Rect::new(x, area.y, wide, 1).intersection(area);
        frame.render_widget(Paragraph::new(crate::view::line(&app.theme, &words)), rect);
        app.hits.borrow_mut().push((rect, action));
        x + wide
    };
    let title = |tab: &awui_view::tabs::Tab| if tab.title.is_empty() { "New chat".to_owned() } else { tab.title.clone() };
    if face.width < 94 {
        let place = format!("{}/{} ", active + 1, app.tabs.tabs.len());
        let room = (face.width as usize).saturating_sub(cells(&place) + 13);
        let x = put(face.x, vec![span("‹ ", Role::Muted)], Action::StepTab(-1));
        let x = put(x, vec![span(&place, Role::Muted), bold(&clip(&title(&app.tabs.tabs[active]), room), Role::Text)], Action::None);
        let x = put(x, vec![span(" x", Role::Muted)], Action::CloseTab);
        let x = put(x, vec![span(" ›", Role::Muted)], Action::StepTab(1));
        // Another chat's question must not hide behind the one on screen.
        let waiting = app.tabs.tabs.iter().enumerate().find(|(index, tab)| *index != active && state(app, tab).is_some_and(|(mark, _)| mark == "?"));
        if let Some((index, _)) = waiting { put(x, vec![span("  ?", Role::Warn)], Action::SwitchTab(index)); }
        put(face.right().saturating_sub(1), vec![span("+", Role::Muted)], Action::New);
        return;
    }
    let marks = app.tabs.tabs.iter().map(|tab| state(app, tab)).collect::<Vec<_>>();
    let fixed = |index: usize| (index + 1).to_string().len() + 3 + if marks[index].is_some() && index != active { 2 } else { 0 };
    let titles = app.tabs.tabs.iter().enumerate().map(|(index, tab)| clip(&title(tab), 26 - fixed(index))).collect::<Vec<_>>();
    let widths = titles.iter().enumerate().map(|(index, title)| (fixed(index) + cells(title)).max(12)).collect::<Vec<_>>();
    let shown = window(&widths, active, face.width as usize - 6);
    let mut x = face.x;
    for index in shown.clone() {
        let open = index == active;
        let wide = widths[index] as u16;
        let mut words = vec![span(&format!("{} ", index + 1), if open { Role::Accent } else { Role::Muted })];
        if let Some((mark, role)) = marks[index].filter(|_| !open) { words.push(span(&format!("{mark} "), role)); }
        words.push(if open { bold(&titles[index], Role::Text) } else { span(&titles[index], Role::Muted) });
        put(x, words, Action::SwitchTab(index));
        put(x + wide - 1, vec![span("x", Role::Muted)], if open { Action::CloseTab } else { Action::SwitchTab(index) });
        x += wide + 2;
    }
    let hidden = app.tabs.tabs.len() - shown.len();
    if hidden > 0 { put(face.right().saturating_sub(5), vec![span(&format!("›{hidden}"), Role::Muted)], Action::StepTab(1)); }
    put(face.right().saturating_sub(1), vec![span("+", Role::Muted)], Action::New);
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
        assert_eq!(window(&[20, 20, 20], 1, 100), 0..3);
        assert_eq!(window(&[20, 20, 20, 20, 20], 4, 50), 3..5);
        assert_eq!(window(&[20, 20, 20, 20, 20], 1, 50), 1..3);
        assert_eq!(window(&[], 0, 50), 0..0);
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
