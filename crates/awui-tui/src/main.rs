//! The terminal executable: raw-mode setup, short blocking input polls and
//! cleanup on every return. `awui_tui` owns reusable behavior and drawing.
#![forbid(unsafe_code)]

use std::io::{self, IsTerminal};
use std::path::Path;
use std::time::Duration;
use awui_tui::app::{App, PaneKey, WorkPane};
use awui_tui::{dock, endpoint, links, minimap, panes, shot, tabs, view, vim};
use awui_tui::input::{Action, Focus, decide};
use awui_tui::{handle_key, key_name};
use crossterm::event::{DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture, Event, KeyCode, KeyEventKind, KeyModifiers, MouseEventKind};
use crossterm::execute;
use crossterm::terminal::{EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode};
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
    let style = vim::parse_keybinds(&raw)?;
    let raw = crate::vim::process_options(&raw);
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
    terminal(&mut app, &home)
}

fn terminal(app: &mut App, home: &Path) -> Result<(), String> {
    // Real graphics detection and fetching; only explicit App::new fixtures use generated pixels.
    app.images = awui_tui::images::Store::detect();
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
        let areas = view::areas_for(terminal.size().map_err(|error| error.to_string())?.width, terminal.size().map_err(|error| error.to_string())?.height, app.sidebar_visible, !app.tabs.tabs.is_empty(), dock::height(app));
        if app.work_pane.is_some() && !pending_paste.is_empty() {
            while let Some(character) = pending_paste.pop_front() { app.action(Action::Pane(PaneKey::Character(character)), areas.chat.height as usize); }
        }
        terminal.draw(|frame| view::draw(frame, app)).map_err(|error| error.to_string())?;
        if app.links.enabled() { let _ = links::write(&mut terminal.backend_mut(), &app.link_cells); }
        while crossterm::event::poll(Duration::from_millis(50)).map_err(|error| error.to_string())? {
            let event = crossterm::event::read().map_err(|error| error.to_string())?;
            match event {
                Event::Key(event) if app.pane.is_some() && panes::handle_key(app, &event, areas.chat.height as usize) => {
                    app.recompute(false);
                    continue;
                }
                Event::Key(event) if matches!(app.work_pane, Some(WorkPane::Terminal(_))) && event.kind != KeyEventKind::Release => {
                    let Some(WorkPane::Terminal(state)) = &app.work_pane else { continue };
                    let keys = &state.keys;
                    let ctrl = event.modifiers.contains(KeyModifiers::CONTROL);
                    let bytes: &[u8] = match event.code {
                        KeyCode::Enter => keys.enter.as_bytes(),
                        KeyCode::Tab => keys.tab.as_bytes(),
                        KeyCode::Backspace => keys.backspace.as_bytes(),
                        KeyCode::Up => keys.up.as_bytes(),
                        KeyCode::Down => keys.down.as_bytes(),
                        KeyCode::Left => keys.left.as_bytes(),
                        KeyCode::Right => keys.right.as_bytes(),
                        KeyCode::Home => keys.home.as_bytes(),
                        KeyCode::End => keys.end.as_bytes(),
                        KeyCode::PageUp => keys.page_up.as_bytes(),
                        KeyCode::PageDown => keys.page_down.as_bytes(),
                        KeyCode::Delete => keys.delete.as_bytes(),
                        KeyCode::Esc => b"\x1b",
                        KeyCode::Char('c') if ctrl => keys.ctrl_c.as_bytes(),
                        KeyCode::Char('d') if ctrl => keys.ctrl_d.as_bytes(),
                        KeyCode::Char('l') if ctrl => keys.ctrl_l.as_bytes(),
                        KeyCode::Char(ch) if !ctrl => {
                            let mut encoded = [0u8; 4];
                            state.send(ch.encode_utf8(&mut encoded));
                            continue;
                        }
                        _ => continue,
                    };
                    state.send(std::str::from_utf8(bytes).expect("keys data is valid UTF-8"));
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
                    if matches!(mouse.kind, MouseEventKind::Down(_)) { view::open_navigator(app, areas);
                        if let Some(index) = tabs::at_position(&app.tabs, mouse.column.saturating_sub(areas.chat.x)) { app.switch_tab(index); }
                    }
                },
                Event::Mouse(mouse) => match mouse.kind {
                    MouseEventKind::ScrollUp => app.action(Action::Scroll(-3), areas.chat.height as usize),
                    MouseEventKind::ScrollDown => app.action(Action::Scroll(3), areas.chat.height as usize),
                    MouseEventKind::Down(_) if minimap::hit(areas.content(app.chat_width.unwrap_or(awui_view::chat_width::ChatWidth::Comfortable)), mouse.column, mouse.row) => minimap::jump(app, areas.content(app.chat_width.unwrap_or(awui_view::chat_width::ChatWidth::Comfortable)), mouse.row),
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
