//! Every key route a person uses, pressed through the same owner of events as the binary.
mod atui_support;
use atui_support::*;
use awui_tui::{app::App, input::Focus, palette::{SPACE_KEYS, SPACE_LEADERS}, shot::Scene, vim::{KeybindStyle, Mode, Vim}};
use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use serde_json::{Value, json};

const STYLES: [KeybindStyle; 2] = [KeybindStyle::Emacs, KeybindStyle::Vim];

fn asked(request: Value, style: KeybindStyle) -> (Ui, std::sync::mpsc::Receiver<String>) {
    let mut app = App::recorded_snapshot(json!({"status":"running","items":[{"kind":"user","id":"u","text":"go","at":1}],"pending":[request]}));
    app.vim = Vim::new(style);
    let sent = snapshot_transport(&mut app, json!({}));
    (mount(app, 100, 30), sent)
}

/// The first thing posted, or nothing within a moment.
fn posted(sent: &std::sync::mpsc::Receiver<String>) -> Option<String> { sent.recv_timeout(std::time::Duration::from_millis(300)).ok() }

fn vim(scene: Scene) -> Ui { let mut ui = mount_scene(scene); ui.app.vim = Vim::new(KeybindStyle::Vim); ui }

#[test]
fn space_keys_do_what_the_guide_says() {
    for (key, label) in SPACE_KEYS { assert!(SPACE_LEADERS.contains(key), "SPC {key} ({label}) is drawn but does something else"); }
    let mut ui = vim(Scene::Showcase);
    let shown = ui.app.sidebar_visible;
    ui.press(KeyCode::Char(' ')); ui.show("Esc cancel"); ui.press(KeyCode::Char('b'));
    assert_ne!(ui.app.sidebar_visible, shown);
    let thoughts = ui.app.thoughts_open;
    for key in [' ', ';', 'o'] { ui.press(KeyCode::Char(key)); }
    assert_ne!(ui.app.thoughts_open, thoughts, "SPC ; reaches the whole C-x table");
    ui.press(KeyCode::Char(' ')); ui.press(KeyCode::Char('y'));
    ui.show("SPC y does nothing");
    ui.press(KeyCode::Char('j'));
    assert!(!ui.has("does nothing"), "a message is read once the next key is pressed");
    ui.press(KeyCode::Char(' ')); ui.press(KeyCode::Char('o'));
    ui.show("Could not start a chat"); // the fixture has no server: SPC o asked for a new chat, not reasoning
    assert_eq!(ui.app.vim.mode, Mode::Insert);
}

#[test]
fn the_leader_cancels_without_acting_and_names_an_unknown_key() {
    let mut ui = mount_scene(Scene::Showcase);
    let thoughts = ui.app.thoughts_open;
    ui.leader('o');
    assert_ne!(ui.app.thoughts_open, thoughts);
    for key in ['x', 'g'] { ui.ctrl('x'); assert!(ui.app.leader); ui.ctrl(key); assert!(!ui.app.leader, "C-{key} cancels"); }
    ui.ctrl('x'); ui.esc();
    assert!(!ui.app.leader && ui.app.composer.draft.text.is_empty());
    ui.leader('*');
    ui.show("does nothing");
}

#[test]
fn tab_moves_focus_one_step_at_a_time() {
    let mut ui = mount_scene(Scene::Showcase);
    assert_eq!(ui.app.focus, Focus::Composer);
    ui.press(KeyCode::Tab);
    assert_eq!(ui.app.focus, Focus::Sessions);
    ui.press(KeyCode::Tab);
    assert_eq!(ui.app.focus, Focus::Processes);
    ui.press(KeyCode::Tab);
    assert_eq!(ui.app.focus, Focus::Composer);
}

#[test]
fn digits_pick_a_questions_option_and_letters_never_do() {
    for style in STYLES {
        let (mut ui, sent) = asked(json!({"id":"q","kind":"select","title":"Which one?","options":["Red","Green","Blue"]}), style);
        for key in ['y', '9'] { ui.press(KeyCode::Char(key)); }
        assert_eq!(posted(&sent), None, "{style:?}: neither is an option");
        ui.press(KeyCode::Char('2'));
        assert!(posted(&sent).is_some_and(|request| request.contains("Green")), "{style:?}");
    }
}

#[test]
fn an_approval_takes_a_letter_and_enter_never_approves() {
    let ask = json!({"id":"r","kind":"select","title":"Run it?","options":["Approve","Deny"]});
    for style in STYLES {
        let answered = |press: KeyEvent| {
            let (mut ui, sent) = asked(ask.clone(), style);
            awui_tui::events::key(&mut ui.app, &press);
            posted(&sent)
        };
        let key = |code| KeyEvent::new(code, KeyModifiers::NONE);
        let (yes, enter) = (answered(key(KeyCode::Char('y'))).expect("y answers"), answered(key(KeyCode::Enter)).expect("Enter answers"));
        assert_ne!(yes.split("\r\n\r\n").nth(1), enter.split("\r\n\r\n").nth(1), "{style:?}: Enter denies");
        let mut held = key(KeyCode::Char('y'));
        held.kind = KeyEventKind::Repeat;
        assert_eq!(answered(held), None, "{style:?}: a key still held from typing answers nothing");
    }
}

#[test]
fn control_c_stops_a_run_from_normal_mode() {
    let mut app = App::recorded_snapshot(json!({"status":"running","items":[{"kind":"user","id":"u","text":"go","at":1}]}));
    app.vim = Vim::new(KeybindStyle::Vim);
    let sent = snapshot_transport(&mut app, json!({}));
    let mut ui = mount(app, 100, 30);
    ui.ctrl('c');
    assert!(posted(&sent).is_some_and(|request| request.starts_with("POST") && request.contains("/recorded/")));
    assert!(!ui.app.quit, "a working chat is stopped, not left");
}
