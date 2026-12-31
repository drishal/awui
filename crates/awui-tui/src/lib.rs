//! The terminal client's reusable state, input and drawing modules. The binary owns
//! terminal modes; integration tests drive this same boundary through `TestBackend`.
#![forbid(unsafe_code)]
pub mod actions;
pub mod app;
pub mod assist;
pub mod board;
pub mod composer;
pub mod config;
pub mod conversation_ops;
pub mod delegated;
pub mod diff_words;
pub mod dock;
pub mod endpoint;
pub mod events;
pub mod find;
pub mod fallback;
pub mod frame;
pub mod git_pane;
pub mod github_pane;
pub mod handoff;
pub mod icons;
pub mod images;
pub mod input;
pub mod links;
pub mod markdown;
pub mod minimap;
pub mod page;
pub mod palette;
pub mod panes;
pub mod picker;
pub mod request_pane;
pub mod request_answer;
pub mod review;
pub mod sheet;
pub mod shot;
pub mod sidebar;
pub mod sidebar_nav;
pub mod start;
pub mod tabs;
pub mod team;
pub mod text;
pub mod theme;
pub mod transcript;
pub mod turn_body;
pub mod turn_cards;
pub mod turn_changes;
pub mod undo;
pub mod voice;
pub mod view;
pub mod vim;
pub mod wait;
pub mod workview;

use app::{App, PaneKey};
use crossterm::event::{KeyCode, KeyModifiers};
use input::{Action, Focus};

/// Composer keys are mode-sensitive. They return `false` when the legacy global table still owns the press.
pub fn handle_key(app: &mut App, event: &crossterm::event::KeyEvent, viewport: usize) -> bool {
    if app.work_pane.is_some() {
        // A focused terminal owns every key except its own Ctrl+B: Esc, q, Ctrl+C and vim's modes
        // are the running program's. Other work panes keep the navigation table below.
        if matches!(app.work_pane, Some(app::WorkPane::Terminal(_))) {
            return crate::workview::terminal::handle_key(app, event);
        }
        // Work panes own their keys. A form's text is never the hidden chat composer.
        let key = vim::event_key(event);
        let mapped = match event.code {
            KeyCode::Enter if event.modifiers.contains(KeyModifiers::SHIFT) => PaneKey::Newline,
            KeyCode::Char('j') if key.ctrl && matches!(app.work_pane, Some(app::WorkPane::Answer(_))) => PaneKey::Newline,
            KeyCode::Char('c') if key.ctrl => return false,
            KeyCode::Esc => PaneKey::Close,
            KeyCode::Up => PaneKey::Move(-1),
            KeyCode::Down => PaneKey::Move(1),
            KeyCode::Left => PaneKey::Left,
            KeyCode::Right => PaneKey::Right,
            KeyCode::Backspace => PaneKey::Backspace,
            KeyCode::Delete => PaneKey::Delete,
            KeyCode::PageUp => PaneKey::NextPage(-1),
            KeyCode::PageDown => PaneKey::NextPage(1),
            KeyCode::Enter => PaneKey::Activate,
            KeyCode::Char(' ') => PaneKey::Space,
            KeyCode::Char(character) if !key.ctrl => PaneKey::Character(character),
            KeyCode::Char('[') => PaneKey::NextFile(-1),
            KeyCode::Char(']') => PaneKey::NextFile(1),
            KeyCode::Char(character) => PaneKey::Character(character),
            _ => return true,
        };
        app.action(input::Action::Pane(mapped), viewport);
        return true;
    }
    if (app.overlay() || app.pane.is_some()) && !app.leader { return false; }
    // While it listens these two are the recorder's, in every mode and before a waiting approval can take them.
    if !app.leader && event.modifiers.is_empty() {
        if event.code == KeyCode::Esc && voice::escape(app) { return true; }
        // Escape stops a reading aloud before it reaches stop-run or the pane's other meanings.
        if event.code == KeyCode::Esc && app.voice.reading.is_some() { voice::stop_reading(app); return true; }
        if event.code == KeyCode::Enter && app.voice.recording() { voice::press(app); return true; }
    }
    let key = vim::event_key(event);
    if app.leader { return prefix_key(app, &key, viewport); }
    if key.ctrl && matches!(key.name.as_str(), "x" | "k" | "p" | "s" | "r" | "t") {
        // The shared chords come before vim and composer editing in every mode.
        run_shared(app, &format!("ctrl+{}", key.name), viewport);
        return true;
    }
    if key.meta {
        run_shared(app, &key_name(event), viewport);
        return true;
    }
    // Ctrl+C stops or quits in every mode; the shared table decides which.
    if key.ctrl && key.name == "c" { return false; }
    // A waiting request and a focused list take their keys before NORMAL reads them as motions.
    if app.focus == Focus::Composer && !key.ctrl && app.vim.pending.is_empty() {
        if let Some(action) = app.request_route().and_then(|route| input::request_key(route, &key_name(event), match event.code { KeyCode::Char(ch) => Some(ch), _ => None })) {
            app.action(action, viewport);
            return true;
        }
    }
    if app.vim.normal() {
        if app.vim.pending.is_empty() && normal_first(app, event, &key, viewport) { return true; }
        return vim::normal_key(app, &key, viewport);
    }
    if app.focus == Focus::Composer {
        if let Some(action) = composer::edit_action(app, &key) {
            app.action(action, viewport);
            return true;
        }
        // '?' belongs to the prompt in INSERT; NORMAL reserves it for help.
        if app.vim.style == vim::KeybindStyle::Vim && key.sequence == "?" { app.action(Action::Character('?'), viewport); return true; }
    }
    false
}

fn run_shared(app: &mut App, name: &str, viewport: usize) {
    let decision = input::decide(app.key_state(), name, None, name.starts_with("ctrl+"), app.status().working);
    app.focus = decision.focus;
    app.action(decision.action, viewport);
}

/// The keys NORMAL has that the shared vim parser does not: a focused list's own, the pickers, copy, paging.
/// Returns `false` for a real motion, which the parser then reads with its counts and prefixes.
fn normal_first(app: &mut App, event: &crossterm::event::KeyEvent, key: &awui_view::vim::VimKey, viewport: usize) -> bool {
    let character = match event.code { KeyCode::Char(ch) => Some(ch), _ => None };
    if app.focus != Focus::Composer {
        let decision = input::decide(app.key_state(), &key_name(event), character, key.ctrl, app.status().working);
        if decision.action != Action::None { app.action(decision.action, viewport); return true; }
        if app.focus == Focus::Turns { return true; }
        return false;
    }
    let action = match event.code {
        KeyCode::Char(' ') => { app.vim.pending = "SPC".into(); app.leader = true; app.notice.clear(); return true; }
        KeyCode::Char('?') => Action::Help,
        KeyCode::Char('m') if !key.ctrl => Action::OpenPicker(picker::PickerKind::Model),
        KeyCode::Char('e') if !key.ctrl => Action::OpenPicker(picker::PickerKind::Effort),
        KeyCode::Char('p') if !key.ctrl => Action::OpenPicker(picker::PickerKind::Permission),
        KeyCode::Char('y') if !key.ctrl => Action::TurnKey('y'),
        KeyCode::Char('/') => Action::ShowHistory,
        KeyCode::Enter => { app.vim.mode = vim::Mode::Insert; return true; }
        KeyCode::Home => Action::Home,
        KeyCode::End => Action::Bottom,
        KeyCode::PageUp => Action::Scroll(-10),
        KeyCode::PageDown => Action::Scroll(10),
        KeyCode::BackTab => Action::CyclePermission,
        KeyCode::Esc => Action::Stop,
        _ => return false,
    };
    if action == Action::Stop && !app.status().working && app.find.is_none() { app.notice.clear(); return true; }
    app.action(action, viewport);
    true
}

/// The key after `C-x`, `SPC`, or `SPC ;`. Every key has one meaning and an unknown one says so.
fn prefix_key(app: &mut App, key: &awui_view::vim::VimKey, viewport: usize) -> bool {
    let space = app.vim.pending == "SPC";
    if key.name == "escape" || key.ctrl && matches!(key.name.as_str(), "g" | "x") { app.action(Action::CloseOverlay, viewport); return true; }
    if space && key.sequence == ";" { app.vim.pending = "SPC ;".into(); return true; }
    app.notice.clear();
    app.leader = false;
    app.vim.pending.clear();
    if space && !palette::SPACE_LEADERS.contains(key.sequence.as_str()) {
        // Vim's own keys keep their meaning after Space: SPC o is a new chat, SPC ; o is reasoning.
        let motion = key.ctrl || matches!(key.name.as_str(), "up" | "down" | "left" | "right" | "tab" | "enter" | "home" | "end" | "pageup" | "pagedown")
            || key.sequence.chars().count() == 1 && "iIaAohljkgzZG[]{}q:/?0123456789".contains(key.sequence.as_str());
        if !motion { app.notice = format!("SPC {} does nothing. SPC lists the keys.", key.sequence); return true; }
        if key.sequence == "?" { app.action(Action::Help, viewport); return true; }
        return vim::normal_key(app, key, viewport);
    }
    let Some(character) = key.sequence.chars().next().filter(|_| !key.ctrl && key.sequence.chars().count() == 1) else { app.notice = "That C-x key does nothing. C-x lists the keys.".into(); return true };
    app.action(Action::Leader(character), viewport);
    true
}

pub fn key_name(event: &crossterm::event::KeyEvent) -> String {
    if event.modifiers.contains(KeyModifiers::ALT) {
        return match event.code { KeyCode::Left => "alt+left".into(), KeyCode::Right => "alt+right".into(), KeyCode::Enter => "alt+enter".into(), KeyCode::Char(c) => format!("alt+{}", c.to_ascii_lowercase()), _ => "alt".into() };
    }
    if event.modifiers.contains(KeyModifiers::CONTROL) {
        return match event.code { KeyCode::Char('c') => "ctrl+c".into(), KeyCode::Char(c) => format!("ctrl+{c}"), _ => "control".into() };
    }
    match event.code {
        KeyCode::Enter => "enter".into(), KeyCode::Esc => "escape".into(), KeyCode::Tab => "tab".into(),
        KeyCode::BackTab => if event.modifiers.contains(KeyModifiers::SHIFT) { "backtab".into() } else { "tab".into() }, KeyCode::PageUp => "pageup".into(), KeyCode::PageDown => "pagedown".into(),
        KeyCode::Up => "up".into(), KeyCode::Down => "down".into(), KeyCode::Left => "left".into(), KeyCode::Right => "right".into(),
        KeyCode::Backspace => "backspace".into(), KeyCode::Delete => "delete".into(), KeyCode::Home => "home".into(), KeyCode::End => "end".into(),
        KeyCode::Char(' ') => "space".into(), KeyCode::Char(c) => c.to_string(), _ => String::new(),
    }
}
