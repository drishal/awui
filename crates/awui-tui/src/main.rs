//! The Phase 6 terminal shell: raw-mode setup, short blocking input polls and
//! cleanup on every return. All client and screen behavior lives in library modules.
#![forbid(unsafe_code)]
mod app;
mod config;
mod endpoint;
mod input;
mod diff_words;
mod picker;
mod sidebar;
mod text;
mod markdown;
mod theme;
mod transcript;
mod minimap;
mod view;

use std::io::{self, IsTerminal};
use std::path::Path;
use std::time::Duration;
use app::App;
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
    if raw.iter().any(|arg| matches!(arg.as_str(), "--help" | "-h")) {
        println!("awui-tui — a client of a running awui server\n\nusage: awui-tui [--url http://127.0.0.1:4783]\n\n--url overrides $AWUI_URL; then <state folder>/awui/server.json, then the default port.\n\nTab focus · arrows select/scroll · Enter open/send · Space process · n new chat · G follow output\nm model · p mode · e effort · ? help\ny approve · n deny · 1-9 choose · Esc stop · Ctrl+C quit\n\nThe TypeScript atui is unchanged; this client has no atui options or extra features.");
        return Ok(());
    }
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
    if !io::stdin().is_terminal() || !io::stdout().is_terminal() { return Err("awui-tui needs an interactive terminal".into()); }
    terminal(&mut app)
}

fn terminal(app: &mut App) -> Result<(), String> {
    enable_raw_mode().map_err(|error| format!("enable raw mode: {error}"))?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen, EnableMouseCapture, EnableBracketedPaste).map_err(|error| {
        let _ = disable_raw_mode();
        format!("enable terminal modes: {error}")
    })?;
    let mut terminal = Terminal::new(CrosstermBackend::new(stdout)).map_err(|error| error.to_string())?;
    let result = loop_over(&mut terminal, app);
    let restore = disable_raw_mode();
    let screen = execute!(terminal.backend_mut(), DisableBracketedPaste, DisableMouseCapture, LeaveAlternateScreen);
    let show = terminal.show_cursor();
    restore.map_err(|error| format!("restore raw mode: {error}"))?;
    screen.map_err(|error| format!("restore terminal modes: {error}"))?;
    show.map_err(|error| format!("restore cursor: {error}"))?;
    result
}

fn loop_over(terminal: &mut Terminal<CrosstermBackend<io::Stdout>>, app: &mut App) -> Result<(), String> {
    while !app.quit {
        let areas = view::areas(terminal.size().map_err(|error| error.to_string())?.width, terminal.size().map_err(|error| error.to_string())?.height);
        terminal.draw(|frame| view::draw(frame, app)).map_err(|error| error.to_string())?;
        while crossterm::event::poll(Duration::from_millis(50)).map_err(|error| error.to_string())? {
            let event = crossterm::event::read().map_err(|error| error.to_string())?;
            match event {
                // An open picker owns the screen's navigation. Mouse clicks and paste must not edit the chat behind it.
                Event::Mouse(_) | Event::Paste(_) if app.overlay() => {}
                Event::Key(event) => {
                    if event.kind == KeyEventKind::Release { continue; }
                    let state = app.key_state();
                    let working = app.status().working;
                    let decision = decide(state, &key_name(&event), match event.code { KeyCode::Char(character) => Some(character), _ => None }, event.modifiers.contains(KeyModifiers::CONTROL), working);
                    app.focus = decision.focus;
                    app.action(decision.action, areas.chat.height as usize);
                }
                Event::Mouse(mouse) if mouse.column < areas.sidebar.width => match mouse.kind {
                    MouseEventKind::Down(_) => {
                        app.focus = Focus::Sessions;
                        if let Some(index) = view::mouse_row(app, app.sidebar_scroll, mouse.row) { app.action(Action::Open(index), areas.chat.height as usize); }
                    }
                    MouseEventKind::ScrollUp => app.action(Action::Previous(0), areas.chat.height as usize),
                    MouseEventKind::ScrollDown => app.action(Action::Next(0), areas.chat.height as usize),
                    _ => {}
                },
                Event::Mouse(mouse) => match mouse.kind {
                    MouseEventKind::ScrollUp => app.action(Action::Scroll(-3), areas.chat.height as usize),
                    MouseEventKind::ScrollDown => app.action(Action::Scroll(3), areas.chat.height as usize),
                    MouseEventKind::Down(_) if minimap::hit(areas.chat, mouse.column, mouse.row) => minimap::jump(app, areas.chat, mouse.row),
                    MouseEventKind::Down(_) => app.action(Action::Space, areas.chat.height as usize),
                    _ => {}
                },
                Event::Paste(text) => {
                    if app.folded.as_ref().is_some_and(|folded| !folded.requests.is_empty()) { continue; }
                    app.action(Action::Paste(text), areas.chat.height as usize);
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

fn key_name(event: &crossterm::event::KeyEvent) -> String {
    if event.modifiers.contains(KeyModifiers::CONTROL) {
        return match event.code { KeyCode::Char('c') => "ctrl+c".into(), KeyCode::Char(c) => format!("ctrl+{c}"), _ => "control".into() };
    }
    match event.code {
        KeyCode::Enter => "enter".into(), KeyCode::Esc => "escape".into(), KeyCode::Tab => "tab".into(),
        KeyCode::BackTab => "backtab".into(), KeyCode::PageUp => "pageup".into(), KeyCode::PageDown => "pagedown".into(),
        KeyCode::Up => "up".into(), KeyCode::Down => "down".into(), KeyCode::Left => "left".into(), KeyCode::Right => "right".into(),
        KeyCode::Backspace => "backspace".into(), KeyCode::Delete => "delete".into(), KeyCode::Home => "home".into(), KeyCode::End => "end".into(),
        KeyCode::Char(' ') => "space".into(), KeyCode::Char(c) => c.to_string(), _ => String::new(),
    }
}
