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
pub mod find;
pub mod fallback;
pub mod frame;
pub mod git_pane;
pub mod github_pane;
pub mod handoff;
pub mod header;
pub mod icons;
pub mod images;
pub mod input;
pub mod links;
pub mod markdown;
pub mod minimap;
pub mod palette;
pub mod panes;
pub mod picker;
pub mod request_pane;
pub mod request_answer;
pub mod review;
pub mod shot;
pub mod sidebar;
pub mod sidebar_nav;
pub mod tabs;
pub mod team;
pub mod text;
pub mod theme;
pub mod transcript;
pub mod turn_cards;
pub mod turn_changes;
pub mod turn_surfaces;
pub mod undo;
pub mod voice;
pub mod view;
pub mod vim;
pub mod workview;

use app::{App, PaneKey};
use crossterm::event::{KeyCode, KeyModifiers};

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
    if key.ctrl && matches!(key.name.as_str(), "x" | "k" | "p" | "s") {
        // The shared palette, find, and C-x bindings precede vim and composer editing in every mode.
        let decision = input::decide(app.key_state(), &format!("ctrl+{}", key.name), None, true, app.status().working);
        app.focus = decision.focus;
        app.action(decision.action, viewport);
        return true;
    }
    if key.meta && !app.leader {
        let name = match event.code {
            KeyCode::Left => "alt+left".into(), KeyCode::Right => "alt+right".into(),
            KeyCode::Char(character) => format!("alt+{}", character.to_ascii_lowercase()),
            _ => return true,
        };
        let decision = input::decide(app.key_state(), &name, None, false, app.status().working);
        app.focus = decision.focus;
        app.action(decision.action, viewport);
        return true;
    }
    if app.leader && app.vim.pending != "SPC" {
        app.notice.clear();
        app.leader = false;
        if key.ctrl && key.name == "g" || key.name == "escape" { app.vim.pending.clear(); return true; }
        if let Some(character) = key.sequence.chars().next().filter(|_| !key.ctrl) {
            let action = palette::leader_bindings().into_iter().find(|binding| binding.key == key.sequence).map(|binding| binding.action).unwrap_or(input::Action::Leader(character));
            app.action(action, viewport);
        }
        // A leader command that opens a picker keeps it open; otherwise the leader surface closes.
        if !app.overlay() { app.action(input::Action::CloseOverlay, viewport); }
        app.vim.pending.clear();
        return true;
    }
    if app.vim.normal() {
        if app.vim.pending == "SPC" {
            app.vim.pending.clear();
            app.leader = false;
            app.show_help = false;
            app.help_scroll = 0;
            if key.sequence == "v" { app.toggle_style(); return true; }
        }
        if matches!(key.sequence.as_str(), " " | "?") && app.vim.pending.is_empty() {
            app.action(input::Action::Help, viewport);
            app.vim.pending = if key.sequence == " " { "SPC".into() } else { String::new() };
            app.leader = key.sequence == " ";
            app.notice = if key.sequence == " " { "SPC: v changes keybind style, Escape cancels".into() } else { String::new() };
            return true;
        }
        return vim::normal_key(app, &key, viewport);
    }
    if app.focus == input::Focus::Composer {
        if let Some(action) = composer::edit_action(app, &key) {
            app.action(action, viewport);
            return true;
        }
        // '?' belongs to the prompt in INSERT; NORMAL reserves it for the leader as atui does.
        if app.vim.style == vim::KeybindStyle::Vim && key.sequence == "?" { app.action(input::Action::Character('?'), viewport); return true; }
    }
    false
}

pub fn key_name(event: &crossterm::event::KeyEvent) -> String {
    if event.modifiers.contains(KeyModifiers::ALT) {
        return match event.code { KeyCode::Left => "alt+left".into(), KeyCode::Right => "alt+right".into(), KeyCode::Char(c) => format!("alt+{}", c.to_ascii_lowercase()), _ => "alt".into() };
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
