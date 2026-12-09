//! atui palette, sidebar, tabs, vim, find and key-style scenarios.
mod atui_support;
use atui_support::*;
use awui_tui::{app::App, input::{Focus, Overlay, decide}, palette::{LEADER_KEYS, PaletteAction, leader_action}, shot::Scene, vim::{KeybindStyle, Mode}};
use crossterm::event::KeyCode;
use serde_json::json;

#[test]
fn palette_leader_and_history_are_reachable_without_drafting() {
    let mut ui = mount_scene(Scene::Showcase);
    ui.leader('e');
    assert!(!ui.app.open.is_empty());
    ui.ctrl('k'); ui.ty("Fold all reasoning");
    ui.show("Fold all reasoning");
    ui.esc();
    ui.ctrl('r');
    ui.show("History · sessions newest");
    ui.show("showcase");
    ui.esc();
    assert!(ui.app.composer.draft.text.is_empty());
    for (key, wanted) in LEADER_KEYS {
        let action = leader_action(key.chars().next().expect("leader"));
        if *key == "r" { assert_eq!(action, PaletteAction::History); }
        if *key == "o" { assert_eq!(action, PaletteAction::ToggleThoughts); }
        assert!(!wanted.is_empty());
    }
}

#[test]
fn find_counts_lands_in_open_work_and_steps_with_wraparound() {
    let mut ui = mount(App::recorded_snapshot(json!({"status":"idle","items":[
        {"kind":"user","id":"u1","text":"first needle prompt","at":1},
        {"kind":"assistant","id":"a1","text":"answer one","at":2},
        {"kind":"user","id":"u2","text":"second haystack prompt","at":3},
        {"kind":"assistant","id":"a2","text":"answer two","at":4}
    ]})), 140, 42);
    ui.find("needle");
    ui.show("turn 1");
    assert_eq!(ui.app.find.as_ref().map(|find| find.matches.len()), Some(1));
    ui.enter();
    assert_eq!(ui.app.find.as_ref().map(|find| find.editing), Some(false));
    ui.ctrl('s');
    for _ in 0.."needle".len() { ui.press(KeyCode::Backspace); }
    for ch in "prompt".chars() { ui.press(KeyCode::Char(ch)); }
    ui.show("2 matches");
    ui.enter();
    assert_eq!(ui.app.selected_match_for_test(), 0);
    ui.alt('n'); assert_eq!(ui.app.selected_match_for_test(), 1);
    ui.alt('n'); assert_eq!(ui.app.selected_match_for_test(), 0);
    ui.alt('p'); assert_eq!(ui.app.selected_match_for_test(), 1);
    ui.esc(); assert_eq!(ui.app.find.as_ref().map(|find| find.editing), Some(false));
    ui.app.action(awui_tui::input::Action::Stop, 20);
    assert!(ui.app.find.is_none());
    ui.find("zzzz"); ui.show("0 matches");
}

#[test]
fn an_open_edit_in_find_keeps_its_contents_on_real_rows() {
    let mut ui = mount_scene(Scene::Showcase);
    ui.find("src/server.ts");
    ui.enter();
    ui.show("Edited src/server.ts");
    assert!(ui.app.open.iter().any(|id| id.starts_with("process-")));
    assert!(ui.app.find.as_ref().and_then(|find| find.selected()).is_some_and(|found| found.in_work));
}

#[test]
fn tabs_switch_close_reorder_and_preserve_drafts_and_history() {
    let mut app = App::recorded(json!({"status":"idle","items":[]}));
    app.set_session_in_tab(awui_tui::app::fixture_session_id("first"), false);
    app.composer.paste("first draft");
    app.action(awui_tui::input::Action::Composer(awui_tui::composer::EditAction::History(true)), 20);
    let recalled = app.composer.recall.clone();
    app.set_session_in_tab(awui_tui::app::fixture_session_id("second"), true);
    app.composer.paste("second draft");
    let mut ui = mount(app, 100, 42);
    assert!(ui.has("second"));
    ui.alt('1');
    assert_eq!(ui.app.session.as_ref().map(|session| session.chat_id.as_str()), Some("first"));
    assert_eq!(ui.app.composer.recall.as_ref().map(|recall| recall.index), recalled.map(|recall| recall.index));
    ui.leader(']');
    assert_eq!(ui.app.session.as_ref().map(|session| session.chat_id.as_str()), Some("second"));
    ui.key(KeyCode::Left, crossterm::event::KeyModifiers::ALT);
    assert_eq!(ui.app.composer.draft.text, "second draft");
    assert_eq!(ui.app.tabs.active, 0);
    ui.leader('w');
    assert_eq!(ui.app.session.as_ref().map(|session| session.chat_id.as_str()), Some("first"));
    ui.leader('w');
    assert!(ui.app.session.is_none());
}

#[test]
fn normal_vim_motions_tabs_jumps_and_style_switch_use_real_dispatch() {
    let mut app = App::recorded_snapshot(json!({"status":"idle","items":(0..4).flat_map(|index| vec![
        json!({"kind":"user","id":format!("u{index}"),"text":"a long prompt for a vim motion"}),
        json!({"kind":"assistant","id":format!("a{index}"),"text":"answer with enough rows for a vim jump"})
    ]).collect::<Vec<_>>()}));
    app.vim = awui_tui::vim::Vim::new(KeybindStyle::Vim);
    let mut ui = mount(app, 100, 30);
    assert_eq!(ui.app.vim.mode, Mode::Normal);
    ui.show("NORMAL");
    ui.press(KeyCode::Char('5')); ui.press(KeyCode::Char('j'));
    assert!(ui.app.visible_scroll(ui.app.viewport.1 as usize, ui.app.viewport.0) > 0);
    ui.press(KeyCode::Char('g')); ui.press(KeyCode::Char('g'));
    assert_eq!(ui.app.visible_scroll(12, 42), 0);
    ui.press(KeyCode::Char('i'));
    assert_eq!(ui.app.vim.mode, Mode::Insert);
    ui.ty("?m p");
    assert_eq!(ui.app.composer.draft.text, "?m p");
    ui.esc();
    ui.esc();
    ui.press(KeyCode::Char(' ')); ui.press(KeyCode::Char('v'));
    assert_eq!(ui.app.vim.style, KeybindStyle::Emacs);
    ui.ctrl('k'); assert!(ui.app.palette.is_some(), "the shared C-k binding also works in NORMAL");
    ui.press(KeyCode::Char(':')); assert!(ui.app.palette.is_some());
}

#[test]
fn all_leader_columns_stay_inside_80_cells() {
    let app = App::recorded(json!({"status":"idle","items":[]}));
    let mut ui = mount(app, 80, 40);
    ui.ctrl('x');
    for row in ui.rows() { assert!(awui_tui::text::width(&row) <= 80, "{row}"); }
    ui.show("which key");
    ui.show("chat width");
}

#[test]
fn key_decisions_do_not_answer_from_another_focus() {
    let state = awui_tui::input::KeyState { focus: Focus::Sessions, approval: true, ..Default::default() };
    assert_eq!(decide(state, "enter", None, false, true).action, awui_tui::input::Action::Enter);
    assert_eq!(decide(state, "1", Some('1'), false, true).action, awui_tui::input::Action::None);
    let state = awui_tui::input::KeyState { overlay: Overlay::Picker, ..Default::default() };
    assert_eq!(decide(state, "1", Some('1'), false, false).action, awui_tui::input::Action::None);
}

trait MatchTest { fn selected_match_for_test(&self) -> usize; }
impl MatchTest for App { fn selected_match_for_test(&self) -> usize { self.find.as_ref().map(|find| find.selected).unwrap() } }
