//! The Phase 6 terminal shell: raw-mode setup, short blocking input polls and
//! cleanup on every return. All client and screen behavior lives in library modules.
#![forbid(unsafe_code)]
mod app;
mod dock;
mod icons;
mod assist;
mod composer;
mod vim;
mod config;
mod endpoint;
mod find;
mod input;
mod diff_words;
mod git_pane;
mod github_pane;
mod review;
mod palette;
mod sidebar_nav;
mod tabs;
mod picker;
mod sidebar;
mod delegated;
mod board;
mod team;
mod undo;
mod panes;
mod text;
mod markdown;
mod theme;
mod transcript;
mod turn_surfaces;
mod minimap;
mod turn_cards;
mod turn_changes;
mod view;
mod header;
mod frame;
mod shot;
mod images;
mod links;

use std::io::{self, IsTerminal};
use std::path::Path;
use std::time::Duration;
use app::{App, PaneKey};
use crossterm::event::{DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture, Event, KeyCode, KeyEventKind, KeyModifiers, MouseEventKind};
use crossterm::execute;
use crossterm::terminal::{EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode};
use input::{Action, Focus, decide};
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;

fn main() {
    if let Err(error) = run() { eprintln!("awui-tui: {error}"); std::process::exit(1); }
}

fn run() -> Result<(), String> {
    let raw: Vec<String> = std::env::args().skip(1).collect();
    if raw.iter().any(|arg| arg == "--scene") || std::env::args().next().is_some_and(|arg| arg.ends_with("/tui-shot") || arg.ends_with("\\tui-shot.exe")) { return shot::run_from_args(raw.into_iter()); }
    if raw.iter().any(|arg| matches!(arg.as_str(), "--help" | "-h")) {
        println!("awui-tui — a client of a running awui server\n\nusage: awui-tui [--url http://127.0.0.1:4783] [--vim|--no-vim]\n\n--url overrides $AWUI_URL; then <state folder>/awui/server.json, then the default port.\n\nTab focus · arrows select/scroll · Enter open/send · Shift+Enter newline/list · ↑/↓ prompt history\n@ project files · / commands · Tab complete · Ctrl+K palette · Ctrl+X action table · Ctrl+S find\nC-x a new tab · C-x ]/[ switch · C-x w close · Alt+1–9 select · Alt+Left/Right move\nSpace process / sidebar fold · n new chat · G follow · m model · p mode · e effort · ? help\ny approve · n deny · 1-9 choose · Esc stop · Ctrl+C quit · C-x v / SPC v vim keys\n\nThe TypeScript atui is unchanged; this client reuses its composer helpers and motion rules.");
        return Ok(());
    }
    let style = raw.iter().find_map(|argument| vim::flag(argument));
    let raw = raw.into_iter().filter(|argument| vim::flag(argument).is_none()).collect::<Vec<_>>();
    let options = endpoint::args(raw)?;
    let home = std::env::var_os("HOME").map_or_else(|| Path::new(".").to_path_buf(), |home| Path::new(&home).to_path_buf());
    let state = endpoint::state_dir(&|name| std::env::var(name).ok().filter(|value| !value.is_empty()), &home);
    let candidates = endpoint::candidates(&options, std::env::var("AWUI_URL").ok().as_deref(), &state);
    let mut errors = Vec::new();
    let mut found = None;
    for base in candidates {
        match App::connect(&base) {
            Ok(app) => { found = Some(app); break; }
            Err(error) => errors.push(format!("{base}: {error}")),
        }
    }
    let mut app = found.ok_or_else(|| format!("no awui server answered:\n{}\nstart it first, or set AWUI_URL", errors.join("\n")))?;
    app.vim = vim::Vim::new(style.or_else(|| vim::saved(&|name| std::env::var(name).ok(), &home)).unwrap_or_else(|| vim::environment(std::env::var("ATUI_KEYBINDS").ok().as_deref(), std::env::var("ATUI_VIM").ok().as_deref())));
    if !io::stdin().is_terminal() || !io::stdout().is_terminal() { return Err("awui-tui needs an interactive terminal".into()); }
    // Query graphics capabilities before crossterm owns stdin's event reader.
    app.images = images::Store::detect();
    terminal(&mut app, &home)
}

fn terminal(app: &mut App, home: &Path) -> Result<(), String> {
    enable_raw_mode().map_err(|error| format!("enable raw mode: {error}"))?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen, EnableMouseCapture, EnableBracketedPaste).map_err(|error| {
        let _ = disable_raw_mode();
        format!("enable terminal modes: {error}")
    })?;
    let mut terminal = Terminal::new(CrosstermBackend::new(stdout)).map_err(|error| error.to_string())?;
    let result = loop_over(&mut terminal, app, home);
    let restore = disable_raw_mode();
    let screen = execute!(terminal.backend_mut(), DisableBracketedPaste, DisableMouseCapture, LeaveAlternateScreen);
    let show = terminal.show_cursor();
    restore.map_err(|error| format!("restore raw mode: {error}"))?;
    screen.map_err(|error| format!("restore terminal modes: {error}"))?;
    show.map_err(|error| format!("restore cursor: {error}"))?;
    result
}

fn loop_over(terminal: &mut Terminal<CrosstermBackend<io::Stdout>>, app: &mut App, home: &Path) -> Result<(), String> {
    let mut pending_paste: std::collections::VecDeque<char> = std::collections::VecDeque::new();
    while !app.quit {
        let areas = view::areas_for(terminal.size().map_err(|error| error.to_string())?.width, terminal.size().map_err(|error| error.to_string())?.height, app.sidebar_visible, !app.tabs.tabs.is_empty(), crate::dock::height(app));
        if app.work_pane.is_some() && !pending_paste.is_empty() {
            while let Some(character) = pending_paste.pop_front() { app.action(crate::input::Action::Pane(PaneKey::Character(character)), areas.chat.height as usize); }
        }
        terminal.draw(|frame| view::draw(frame, app)).map_err(|error| error.to_string())?;
        if app.links.enabled() && !app.link_cells.is_empty() { links::write(terminal.backend_mut(), &app.link_cells).map_err(|error| error.to_string())?; }
        while crossterm::event::poll(Duration::from_millis(50)).map_err(|error| error.to_string())? {
            let event = crossterm::event::read().map_err(|error| error.to_string())?;
            match event {
                Event::Key(event) if app.pane.is_some() && panes::handle_key(app, &event, areas.chat.height as usize) => {
                    app.recompute(false);
                    continue;
                }
                // An overlay owns navigation. Paste stays on its query input; mouse clicks never edit the chat behind it.
                Event::Mouse(_) if app.overlay() => {}
                Event::Mouse(_) if app.pane.is_some() => {}
                Event::Key(event) => {
                    let previous = app.vim.style;
                    if event.kind == KeyEventKind::Release { continue; }
                    if handle_key(app, &event, areas.chat.height as usize) { app.recompute(false); continue; }
                    let state = app.key_state();
                    let working = app.status().working;
                    let decision = decide(state, &key_name(&event), match event.code { KeyCode::Char(character) => Some(character), _ => None }, event.modifiers.contains(KeyModifiers::CONTROL), working);
                    app.focus = decision.focus;
                    app.action(decision.action, areas.chat.height as usize);
                    if app.vim.style != previous { vim::save(app, &|name| std::env::var(name).ok(), home); }
                }
                Event::Mouse(mouse) if app.sidebar_visible && mouse.column < areas.sidebar.width => match mouse.kind {
                    MouseEventKind::Down(_) => {
                        app.focus = Focus::Sessions;
                        if let Some(index) = view::mouse_row(app, app.sidebar_scroll, mouse.row) { app.action(Action::Open(index), areas.chat.height as usize); }
                    }
                    MouseEventKind::ScrollUp => app.action(Action::Previous(0), areas.chat.height as usize),
                    MouseEventKind::ScrollDown => app.action(Action::Next(0), areas.chat.height as usize),
                    _ => {}
                },
                Event::Mouse(mouse) if mouse.row == areas.chat.y && !app.tabs.tabs.is_empty() => {
                    if matches!(mouse.kind, MouseEventKind::Down(_)) { crate::view::open_navigator(app, areas);
                        if let Some(index) = tabs::at_position(&app.tabs, mouse.column.saturating_sub(areas.chat.x)) { app.switch_tab(index); }
                    }
                },
                Event::Mouse(mouse) => match mouse.kind {
                    MouseEventKind::ScrollUp => app.action(Action::Scroll(-3), areas.chat.height as usize),
                    MouseEventKind::ScrollDown => app.action(Action::Scroll(3), areas.chat.height as usize),
                    MouseEventKind::Down(_) if minimap::hit(areas.content(), mouse.column, mouse.row) => minimap::jump(app, areas.content(), mouse.row),
                    MouseEventKind::Down(_) => app.action(Action::Space, areas.chat.height as usize),
                    _ => {}
                },
                Event::Paste(text) if app.rooms.as_ref().is_some_and(|rooms| rooms.composing) => {
                    if let Some(rooms) = &mut app.rooms { rooms.draft.push_str(if rooms.draft.is_empty() { text.trim_start() } else { &text }); rooms.submit_ready = false; }
                }
                Event::Paste(text) => {
                    if app.work_pane.is_some() { pending_paste.extend(text.chars()); continue; }
                    if app.folded.as_ref().is_some_and(|folded| !folded.requests.is_empty()) { continue; }
                    let action = if app.palette.is_some() { Action::PalettePaste(text) } else if app.find.as_ref().is_some_and(|find| find.editing) { Action::FindPaste(text) } else { Action::Paste(text) };
                    app.action(action, areas.chat.height as usize);
                }
                Event::Resize(_, _) => {}
                _ => {}
            }
            app.recompute(false);
            if app.quit { break; }
        }
        app.tick();
    }
    Ok(())
}
/// Composer keys are mode-sensitive. They return `false` when the legacy global table still owns the press.
fn handle_key(app: &mut App, event: &crossterm::event::KeyEvent, viewport: usize) -> bool {
    if app.work_pane.is_some() {
        // Work panes own their keys. A form's text is never the hidden chat composer.
        let key = crate::vim::event_key(event);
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
        app.action(crate::input::Action::Pane(mapped), viewport);
        return true;
    }
    if (app.overlay() || app.pane.is_some()) && !app.leader { return false; }
    let key = vim::event_key(event);
    if key.ctrl && matches!(key.name.as_str(), "x" | "k" | "p" | "s") {
        // The shared palette, find, and C-x bindings precede vim and composer editing in every mode.
        let decision = decide(app.key_state(), &format!("ctrl+{}", key.name), None, true, app.status().working);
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
        let decision = decide(app.key_state(), &name, None, false, app.status().working);
        app.focus = decision.focus;
        app.action(decision.action, viewport);
        return true;
    }
    if app.leader && app.vim.pending != "SPC" {
        app.notice.clear();
        app.leader = false;
        if key.ctrl && key.name == "g" || key.name == "escape" { app.vim.pending.clear(); return true; }
        if let Some(character) = key.sequence.chars().next().filter(|_| !key.ctrl) {
            let action = crate::palette::leader_bindings().into_iter().find(|binding| binding.key == key.sequence).map(|binding| binding.action).unwrap_or(Action::Leader(character));
            app.action(action, viewport);
        }
        app.action(Action::CloseOverlay, viewport);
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
            app.action(Action::Help, viewport);
            app.vim.pending = if key.sequence == " " { "SPC".into() } else { String::new() };
            app.leader = key.sequence == " ";
            app.notice = if key.sequence == " " { "SPC: v changes keybind style, Escape cancels".into() } else { String::new() };
            return true;
        }
        return vim::normal_key(app, &key, viewport);
    }
    if app.focus == Focus::Composer {
        if let Some(action) = composer::edit_action(app, &key) {
            app.action(action, viewport);
            return true;
        }
        // '?' belongs to the prompt in INSERT; NORMAL reserves it for the leader as atui does.
        if app.vim.style == vim::KeybindStyle::Vim && key.sequence == "?" { app.action(Action::Character('?'), viewport); return true; }
    }
    false
}



fn key_name(event: &crossterm::event::KeyEvent) -> String {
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
