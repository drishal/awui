//! The terminal executable: raw-mode setup, short blocking input polls and
//! cleanup on every return. `awui_tui` owns reusable behavior and drawing.
#![forbid(unsafe_code)]

use std::cell::RefCell;
use std::io::{self, IsTerminal};
use std::path::Path;
use std::rc::Rc;
use std::time::Duration;
use awui_tui::app::App;
use awui_tui::{endpoint, events, frame, links, shot, view, vim, wait};
use crossterm::event::{DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture, Event};
use crossterm::execute;
use crossterm::terminal::{EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode};
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;

fn main() {
    awui_core::platform::adopt_home();
    if let Err(error) = run() { eprintln!("awui-tui: {error}"); std::process::exit(1); }
}

fn run() -> Result<(), String> {
    let raw: Vec<String> = std::env::args().skip(1).collect();
    if raw.iter().any(|arg| arg == "--scene") || std::env::args().next().is_some_and(|arg| arg.ends_with("/tui-shot") || arg.ends_with("\\tui-shot.exe")) { return shot::run_from_args(raw.into_iter()); }
    if raw.iter().any(|arg| matches!(arg.as_str(), "--help" | "-h")) {
        println!("awui-tui — a client of a running awui server\n\nusage: awui-tui [--url http://127.0.0.1:4783] [--vim|--no-vim]\n\n--url overrides $AWUI_URL; then <state folder>/awui/server.json, then the default port.\n\nType a prompt and press Enter. C-k opens every command, C-x lists the shortcuts, ? opens help.\nEsc stops a run or goes back; C-c stops a run, then quits. C-x v (or SPC v) switches vim keys.");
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
    app.reduced_motion |= vim::saved_motion(&|name| std::env::var(name).ok(), &home);
    if let Some(view) = vim::saved_sidebar(&|name| std::env::var(name).ok(), &home) { app.show_sidebar(view); }
    if !io::stdin().is_terminal() || !io::stdout().is_terminal() { return Err("awui-tui needs an interactive terminal".into()); }
    terminal(&mut app, &home)
}

fn terminal(app: &mut App, home: &Path) -> Result<(), String> {
    // Real graphics detection and fetching; only explicit App::new fixtures use generated pixels.
    app.images = awui_tui::images::Store::detect();
    if let Some(background) = app.images.background { app.theme.follow_terminal(background); }
    enable_raw_mode().map_err(|error| format!("enable raw mode: {error}"))?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen, EnableMouseCapture, EnableBracketedPaste).map_err(|error| {
        let _ = disable_raw_mode();
        format!("enable terminal modes: {error}")
    })?;
    // A crash must not leave the shell in raw mode behind a dead frame, which looks like a freeze.
    let report = std::panic::take_hook();
    let ui = std::thread::current().id();
    std::panic::set_hook(Box::new(move |info| {
        if std::thread::current().id() == ui {
            let _ = disable_raw_mode();
            let _ = execute!(io::stdout(), DisableBracketedPaste, DisableMouseCapture, LeaveAlternateScreen, crossterm::cursor::Show);
            report(info);
        }
    }));
    let terminal = Terminal::new(CrosstermBackend::new(stdout)).map_err(|error| error.to_string())?;
    app.background = true;
    let window = Rc::new(RefCell::new(Window { terminal, wait: wait::Wait::new(app.theme.clone()) }));
    let waiting = window.clone();
    awui_client::keep_alive(Some(Rc::new(move || {
        let Ok(mut window) = waiting.try_borrow_mut() else { return true };
        let window = &mut *window;
        window.wait.alive(&mut window.terminal, || crossterm::event::poll(Duration::ZERO).ok().filter(|ready| *ready).and_then(|_| crossterm::event::read().ok()))
    })));
    let result = loop_over(&window, app, home);
    awui_client::keep_alive(None);
    let terminal = &mut window.borrow_mut().terminal;
    let restore = disable_raw_mode();
    let screen = execute!(terminal.backend_mut(), DisableBracketedPaste, DisableMouseCapture, LeaveAlternateScreen);
    let show = terminal.show_cursor();
    restore.map_err(|error| format!("restore raw mode: {error}"))?;
    screen.map_err(|error| format!("restore terminal modes: {error}"))?;
    show.map_err(|error| format!("restore cursor: {error}"))?;
    result
}

struct Window { terminal: Terminal<CrosstermBackend<io::Stdout>>, wait: wait::Wait }

/// Run one step whose server calls may keep it: a long one shows its wait line, and Esc leaves it.
fn step(window: &RefCell<Window>, app: &mut App, run: impl FnOnce(&mut App)) {
    window.borrow_mut().wait.begin();
    run(app);
    let (drawn, stopped) = window.borrow_mut().wait.end();
    app.dirty |= drawn;
    if stopped { app.notice = wait::STOPPED.into(); }
}

fn loop_over(window: &RefCell<Window>, app: &mut App, home: &Path) -> Result<(), String> {
    app.dirty = true;
    while !app.quit {
        if app.frame_due(std::time::Instant::now()) {
            let Window { terminal, wait } = &mut *window.borrow_mut();
            let shown = terminal.draw(|frame| { view::draw(frame, app); if app.links.enabled() { links::mark(frame.buffer_mut(), &app.link_cells); } }).map_err(|error| error.to_string())?;
            wait.keep(shown.buffer, if app.sidebar_visible && shown.area.width >= frame::WIDE { frame::sidebar_width(shown.area.width) } else { 0 }, app.reduced_motion);
            app.mark_drawn(std::time::Instant::now());
        }
        // Wait for input until the next deadline; tick drains streams, workers and panes, and only
        // marks dirty when something actually changed.
        let mut wait = app.poll_wait();
        loop {
            // Keys typed during a wait come before newer ones.
            let held = window.borrow_mut().wait.held.pop_front();
            let event = match held {
                Some(event) => event,
                None if crossterm::event::poll(wait).map_err(|error| error.to_string())? => crossterm::event::read().map_err(|error| error.to_string())?,
                None => break,
            };
            // Take what has already arrived, then draw: a typed letter never waits for a pause in the typing.
            wait = Duration::ZERO;
            // Every input can change what is on screen; the next loop draws it.
            app.dirty = true;
            let kept = (app.vim.style, app.reduced_motion, app.sidebar_view);
            let columns = window.borrow().terminal.size().map_err(|error| error.to_string())?.width;
            step(window, app, |app| match event {
                Event::Key(event) => events::key(app, &event),
                Event::Mouse(mouse) => events::mouse(app, &mouse, frame::sidebar_width(columns)),
                Event::Paste(text) => events::paste(app, &text),
                _ => {}
            });
            if (app.vim.style, app.reduced_motion, app.sidebar_view) != kept { vim::save(app, &|name| std::env::var(name).ok(), home); }
            app.recompute(false);
            if app.quit { break; }
        }
        if !app.quit { step(window, app, App::tick); }
    }
    Ok(())
}
