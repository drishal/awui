//! The terminal pane: one real server PTY through the existing transport (`terminal_create`, the bounded
//! `/events` SSE in `awui-client::TerminalStream`, `terminal_write`, `resize`, `close`), drawn from a real
//! VT screen. Ghostty's engine (through `awui-vt`) owns cursor addressing, erase/repaint, the alternate
//! screen, scrollback, wide graphemes and resize reflow, so vim, less and htop draw as they do in a terminal
//! rather than as appended lines. The stream and its writer live on one worker thread; the emulator stays on
//! the UI thread, because a screen owns a native effect handler and is not `Send`.
use crate::app::{App, PaneKey, WorkPane, WorkView};
use crate::text::clip;
use crate::theme::{Role, Theme};
use awui_client::{SseFrame, TerminalStream, TerminalStreamStop};
use awui_vt::{Cell, Cursor, Direction, Grid, Input, Screen, MAX_COLS, MAX_ROWS, MIN_COLS, MIN_ROWS};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use serde_json::Value;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender, TryRecvError};
use std::sync::Arc;

/// One write the worker has not sent yet, kept small so a paste cannot queue forever.
const WRITE_QUEUE_MAX: usize = 32;
/// Events applied per frame. The reader blocks on a full channel, so output applies backpressure
/// rather than growing an unbounded queue in memory.
const EVENT_BATCH: usize = 64;
/// The channel's depth: enough for a burst of small frames, never a whole transcript.
const EVENT_QUEUE: usize = 64;

/// The ordered write channel the worker flushes. Writes are serialized by one worker per terminal,
/// so separate input requests cannot reorder them.
#[derive(Clone)]
pub struct TerminalWriter {
    queue: Arc<std::sync::Mutex<VecDeque<Write>>>,
    closed: Arc<AtomicBool>,
}

#[derive(Clone, Debug)]
enum Write {
    Input(String),
    Resize(u16, u16),
}

impl TerminalWriter {
    fn push_input(&self, data: String) {
        self.push(Write::Input(data));
    }
    fn push_resize(&self, cols: u16, rows: u16) {
        self.push(Write::Resize(cols, rows));
    }
    fn push(&self, write: Write) {
        if self.closed.load(Ordering::Relaxed) { return; }
        let mut queue = self.queue.lock().expect("write queue");
        // A resize is state, not history: drop an older pending resize instead of its latest value.
        if matches!(write, Write::Resize(..)) { queue.retain(|pending| !matches!(pending, Write::Resize(..))); }
        if queue.len() >= WRITE_QUEUE_MAX {
            // Typed input is one stream, not independent messages. At the bound, append to the last
            // queued input instead of dropping the oldest character and corrupting the command.
            if let Write::Input(text) = &write {
                if let Some(Write::Input(pending)) = queue.back_mut() { pending.push_str(text); return; }
            }
            queue.pop_front();
        }
        queue.push_back(write);
    }
    fn take(&self) -> Option<Write> { self.queue.lock().expect("write queue").pop_front() }
    fn close(&self) { self.closed.store(true, Ordering::Relaxed); }
}

/// One thing the reader saw. The UI thread turns output into screen state; no native terminal ever
/// crosses a thread boundary.
#[derive(Clone, Debug, PartialEq, Eq)]
enum TermEvent {
    Replay(String),
    Output(String),
    Exit(Option<i64>),
    Error(String),
}

/// The worker: ordered writes out, SSE frames in. It owns its socket and stop handle; the pane keeps
/// only the bounded event receiver and the write queue.
struct Worker {
    client: awui_client::Client,
    workspace_id: String,
    terminal_id: String,
    writer: TerminalWriter,
    events: SyncSender<TermEvent>,
    closed: Arc<AtomicBool>,
}

impl Worker {
    fn run(mut self) {
        let (mut stream, mut stop) = match TerminalStream::open(&self.client, &self.workspace_id, &self.terminal_id) {
            Ok((stream, stop)) => (stream, stop),
            Err(error) => {
                let _ = self.events.send(TermEvent::Error(format!("the terminal stream could not open: {error}")));
                self.finish(None);
                return;
            }
        };
        loop {
            if self.closed.load(Ordering::Relaxed) { break; }
            // Writes flush before the next read, so typed input reaches the PTY in order.
            while let Some(write) = self.writer.take() {
                if let Err(error) = self.send_write(&write) {
                    let _ = self.events.send(TermEvent::Error(error));
                    break;
                }
            }
            match stream.next_frame() {
                Ok(Some(frame)) => {
                    let Some(event) = event_of(&frame) else { continue };
                    // A full channel is backpressure: the reader waits while the UI catches up.
                    if self.events.send(event).is_err() { break; }
                }
                // `Ok(None)` is the bounded idle poll; the loop keeps draining writes.
                Ok(None) => std::thread::sleep(std::time::Duration::from_millis(20)),
                Err(error) => {
                    let _ = self.events.send(TermEvent::Error(format!("stream error: {error}")));
                    break;
                }
            }
        }
        self.finish(Some(&mut stop));
    }

    fn send_write(&self, write: &Write) -> Result<(), String> {
        match write {
            Write::Input(text) => self.client.terminal_write(&self.workspace_id, &self.terminal_id, text).map_err(|error| format!("write failed: {error}")),
            Write::Resize(cols, rows) => self.client.terminal_resize(&self.workspace_id, &self.terminal_id, *cols, *rows).map_err(|error| format!("resize failed: {error}")),
        }
    }

    /// A stream that failed or a closing pane still owes the PTY its queued input: one last ordered
    /// flush, then the close route, so a typed line is never lost.
    fn finish(&mut self, stop: Option<&mut TerminalStreamStop>) {
        while let Some(write) = self.writer.take() {
            if let Err(error) = self.send_write(&write) {
                let _ = self.events.try_send(TermEvent::Error(error));
            }
        }
        let _ = self.client.terminal_close(&self.workspace_id, &self.terminal_id);
        if let Some(stop) = stop { stop.shutdown(); }
        self.writer.close();
    }
}

/// One SSE frame as the screen's event. `replay` starts the screen over; `terminal` appends bytes;
/// `exit` records the code; heartbeat is framing.
fn event_of(frame: &SseFrame) -> Option<TermEvent> {
    let Ok(value) = serde_json::from_str::<Value>(&frame.data) else { return None };
    match frame.event.as_str() {
        "replay" => value.get("text").and_then(Value::as_str).map(|text| TermEvent::Replay(text.to_string())),
        "terminal" => value.get("text").and_then(Value::as_str).map(|text| TermEvent::Output(text.to_string())),
        "exit" => Some(TermEvent::Exit(value.get("code").and_then(Value::as_i64))),
        _ => None,
    }
}

/// The pane's own state: the created terminal's opaque id, the VT screen and its last grid, and the
/// worker's bounded channels. Opening is transport-first: the PTY exists before shell integration.
pub struct State {
    pub terminal_id: String,
    screen: Screen,
    grid: Grid,
    events: Receiver<TermEvent>,
    writer: TerminalWriter,
    closed: Arc<AtomicBool>,
    exit: Option<String>,
    notice: String,
}

impl State {
    /// Create the server PTY at the pane's size and start one reader over the SSE event stream. The
    /// terminal exists before this returns; shell integration is the server's.
    pub fn open(app: &App, cols: u16, rows: u16) -> Result<Self, String> {
        let Some(workspace) = app.session.as_ref()
            .and_then(|session| session.value.pointer("/workspace/id").and_then(Value::as_str).map(str::to_string))
            .or_else(|| app.workspace_id.clone()) else { return Err("Open a chat first: a terminal runs in its project".into()) };
        let (cols, rows) = clamp_grid(cols, rows);
        let mut screen = Screen::new(cols, rows)?;
        let grid = screen.snapshot();
        let created = app.client.terminal_create(&workspace, cols, rows).map_err(|error| format!("Could not create the terminal: {error}"))?;
        let writer = TerminalWriter { queue: Arc::new(std::sync::Mutex::new(VecDeque::new())), closed: Arc::new(AtomicBool::new(false)) };
        let closed = Arc::new(AtomicBool::new(false));
        let (events, receiver) = mpsc::sync_channel(EVENT_QUEUE);
        let worker = Worker {
            client: app.client.clone(), workspace_id: workspace.clone(), terminal_id: created.id.clone(),
            writer: writer.clone(), events, closed: closed.clone(),
        };
        if let Err(error) = std::thread::Builder::new().name("awui-terminal".into()).spawn(move || worker.run()) {
            let _ = app.client.terminal_close(&workspace, &created.id);
            return Err(format!("terminal worker: {error}"));
        }
        Ok(Self { terminal_id: created.id, screen, grid, events: receiver, writer, closed, exit: None, notice: String::new() })
    }

    /// Queue one write. The worker flushes ordered writes before its next read.
    pub fn send(&self, data: &str) { self.writer.push_input(data.to_string()); }

    /// Queue bytes from an encoder. The server's terminal route is UTF-8 text, which every key and
    /// paste encoder here produces; invalid bytes are a bug rather than something to lossy-convert.
    fn send_bytes(&self, bytes: &[u8]) {
        if let Ok(text) = std::str::from_utf8(bytes) {
            if !text.is_empty() { self.writer.push_input(text.to_string()); }
        }
    }

    /// Fit the PTY and the emulator to the pane's inner grid. Called on each draw, so a resize (or a
    /// terminal pane opened before the layout settled) reaches both the screen and the shell.
    pub fn fit(&mut self, cols: u16, rows: u16) {
        let (cols, rows) = clamp_grid(cols, rows);
        if (self.screen.cols(), self.screen.rows()) == (cols, rows) { return; }
        if self.screen.resize(cols, rows).is_ok() {
            self.grid = self.screen.snapshot();
            self.writer.push_resize(cols, rows);
        }
    }

    /// The worker's frame path, applied on the UI thread. One snapshot per batch, not per byte.
    /// True when the grid or exit state changed.
    pub fn tick(&mut self, _app: &App) -> bool {
        let mut changed = false;
        for _ in 0..EVENT_BATCH {
            match self.events.try_recv() {
                Ok(event) => { self.apply(event); changed = true; }
                Err(TryRecvError::Empty | TryRecvError::Disconnected) => break,
            }
        }
        if changed { self.grid = self.screen.snapshot(); }
        changed
    }

    fn apply(&mut self, event: TermEvent) {
        match event {
            TermEvent::Replay(text) => {
                self.screen.feed_replay(text.as_bytes());
                self.screen.scroll_to_bottom();
                self.notice.clear();
            }
            TermEvent::Output(text) => {
                let replies = self.screen.feed_live(text.as_bytes());
                self.send_bytes(&replies);
            }
            TermEvent::Exit(code) => {
                self.exit = Some(match code { Some(0) => "exited (0)".into(), Some(code) => format!("exited ({code})"), None => "exited".into() });
            }
            TermEvent::Error(message) => {
                self.exit = Some(message.clone());
                self.notice = message;
            }
        }
    }

    /// Move through the scrollback by `rows` (negative is back into history). Ghostty clamps at both ends.
    pub fn scroll(&mut self, rows: isize) {
        self.screen.scroll(rows);
        self.grid = self.screen.snapshot();
    }

    /// Return to the live screen, as typing into a shell does.
    fn follow(&mut self) {
        if !self.screen.scrolled_back() { return; }
        self.screen.scroll_to_bottom();
        self.grid = self.screen.snapshot();
    }

    /// Queue a paste. The screen's own bracketed-paste mode decides the bytes, and the encoder strips
    /// anything that could end the paste early or run a command.
    pub fn paste(&mut self, text: &str) {
        let bytes = self.screen.paste_bytes(text);
        self.send_bytes(&bytes);
        self.follow();
    }

    /// Close the terminal: the worker's teardown drains queued writes and sends the DELETE through the
    /// same bounded path, so the server sees the shell go away in order. The screen's last frame stays
    /// readable until the pane itself closes.
    pub fn close(&self, _app: &App) {
        self.closed.store(true, Ordering::Relaxed);
        self.writer.close();
    }

    /// The exit word, read once per tick by the integrator for its own notice line.
    pub fn notice(&self) -> Option<String> { self.exit.clone() }

    /// The visible screen's rows, for tests and the drawn frame.
    pub fn lines(&self) -> Vec<String> { (0..self.grid.rows).map(|row| self.grid.row_text(row)).collect() }

    pub fn exit_word(&self) -> Option<String> { self.exit.clone() }

    /// The grid's cursor, for a test that proves a repaint put it exactly where the program asked.
    pub fn cursor(&self) -> Cursor { self.grid.cursor }

    /// Where the pane's own cursor belongs on the drawn grid, when the screen is live. The cursor is
    /// the host terminal's, placed over the cell the program asked for, never an extra character at a
    /// row's end: a trailing blank is no text, and a row must not read as padded because the shell's
    /// cursor is parked after its prompt.
    pub fn cursor_cell(&self) -> Option<(u16, u16)> {
        let cursor = self.grid.cursor;
        if !cursor.visible || self.screen.scrolled_back() || self.exit.is_some() { return None; }
        // The cursor may sit on a wide glyph's tail; the block belongs on the glyph it continues.
        let col = if self.grid.cell(cursor.row, cursor.col).is_some_and(|cell| cell.spacer) { cursor.col.saturating_sub(1) } else { cursor.col };
        Some((col, cursor.row))
    }
}

fn clamp_grid(cols: u16, rows: u16) -> (u16, u16) {
    (cols.clamp(MIN_COLS, MAX_COLS), rows.clamp(MIN_ROWS, MAX_ROWS))
}

/// A key as the terminal's logical input. Modifiers are encoded per key, and an unmapped key is
/// consumed by the pane rather than leaking into the chat's shortcuts.
pub fn input_of(event: &KeyEvent) -> Option<Input> {
    let ctrl = event.modifiers.contains(KeyModifiers::CONTROL);
    let alt = event.modifiers.contains(KeyModifiers::ALT);
    let shift = event.modifiers.contains(KeyModifiers::SHIFT);
    match event.code {
        KeyCode::Enter => Some(Input::Enter),
        KeyCode::Tab if shift => Some(Input::BackTab),
        KeyCode::Tab => Some(Input::Tab),
        KeyCode::BackTab => Some(Input::BackTab),
        KeyCode::Backspace => Some(Input::Backspace),
        KeyCode::Delete => Some(Input::Delete),
        KeyCode::Insert => Some(Input::Insert),
        KeyCode::Esc => Some(Input::Escape),
        KeyCode::Up => Some(Input::Arrow(Direction::Up)),
        KeyCode::Down => Some(Input::Arrow(Direction::Down)),
        KeyCode::Left => Some(Input::Arrow(Direction::Left)),
        KeyCode::Right => Some(Input::Arrow(Direction::Right)),
        KeyCode::Home => Some(Input::Home),
        KeyCode::End => Some(Input::End),
        KeyCode::PageUp => Some(Input::PageUp),
        KeyCode::PageDown => Some(Input::PageDown),
        KeyCode::Char(ch) if ctrl => Some(Input::Ctrl(ch)),
        KeyCode::Char(ch) if alt => Some(Input::Alt(ch)),
        KeyCode::Char(ch) if !ch.is_control() => Some(Input::Char(ch)),
        _ => None,
    }
}

/// Whether this press is the pane's own, before the program receives it. Ctrl+B is the one escape
/// (as in a terminal multiplexer); Shift+PageUp/PageDown move through history. Esc, q, Ctrl+C and
/// every other key belong to the running program, so vim's modes and a shell's interrupt work.
pub fn pane_action(state: &mut State, event: &KeyEvent) -> bool {
    let ctrl = event.modifiers.contains(KeyModifiers::CONTROL);
    let shift = event.modifiers.contains(KeyModifiers::SHIFT);
    match event.code {
        KeyCode::Char('b') if ctrl => return true,
        KeyCode::PageUp if shift => { state.scroll(-(i32::from(state.grid.rows).max(4) as isize - 2)); return true; }
        KeyCode::PageDown if shift => { state.scroll(i32::from(state.grid.rows).max(4) as isize - 2); return true; }
        _ => {}
    }
    if let Some(input) = input_of(event) {
        if let Some(bytes) = input.bytes(Some(&state.screen)) { state.send_bytes(&bytes); }
        state.follow();
    }
    true
}

/// The terminal owned by the app, with the one chord that closes it handled first.
pub fn handle_key(app: &mut App, event: &KeyEvent) -> bool {
    if matches!(event.code, KeyCode::Char('b')) && event.modifiers.contains(KeyModifiers::CONTROL) {
        app.close_work_pane();
        return true;
    }
    let Some(WorkPane::Terminal(state)) = &mut app.work_pane else { return false };
    pane_action(state, event)
}

/// Move the pane through history from the mouse wheel; typing returns to live output.
pub fn wheel(app: &mut App, up: bool) {
    if let Some(WorkPane::Terminal(state)) = &mut app.work_pane {
        state.scroll(if up { -3 } else { 3 });
    }
}

pub fn handle(state: State, app: &App, key: PaneKey) -> Option<State> {
    match key {
        // Esc and q are the running program's while the terminal is focused; the app's own close
        // path (Ctrl+B, the palette) arrives as Close.
        PaneKey::Close => { state.close(app); None }
        _ => Some(state),
    }
}

pub fn view(state: &State, app: &App) -> WorkView {
    let rows = (0..state.grid.rows).map(|row| grid_line(&app.theme, &state.grid, row)).collect::<Vec<_>>();
    let (cols, rows_count) = (state.grid.cols, state.grid.rows);
    let mode = if state.screen.scrolled_back() { "history · type to return" } else { "live" };
    let footer = match &state.exit {
        Some(word) => format!("Terminal {} · {cols}×{rows_count} · {word} · Ctrl+B close", clip(&state.terminal_id, 24)),
        None => format!("Terminal {} · {cols}×{rows_count} · {mode} · Ctrl+B close · Shift+PageUp/Down or wheel history", clip(&state.terminal_id, 24)),
    };
    WorkView { title: format!("Terminal · {cols}×{rows_count}"), rows, footer: clip(&footer, 120) }
}

/// One grid row as ratatui spans. A run is a stretch of cells with one style; a wide glyph's tail is
/// skipped (the glyph advances across both columns), while an empty narrow cell inside the row is a
/// real blank. Trailing cells with only the terminal's defaults draw nothing at all, so a plain shell
/// row is exactly its text; a trailing cell the program styled (an SGR background, an underline) is
/// still drawn, because the program meant to paint it.
fn grid_line(theme: &Theme, grid: &Grid, row: u16) -> Line<'static> {
    let mut spans: Vec<Span<'static>> = Vec::new();
    let mut run = String::new();
    let mut run_style: Option<Style> = None;
    // Find the last column the program put something on. Blank default cells after it would pad
    // every row to the grid's width, while a styled blank is part of the picture.
    let mut end = grid.cols;
    while end > 0 {
        let Some(cell) = grid.cell(row, end - 1) else { break };
        if cell_face(cell) { break; }
        end -= 1;
    }
    for col in 0..end {
        let Some(cell) = grid.cell(row, col) else { break };
        if cell.spacer { continue; }
        let style = cell_style(theme, cell);
        if run_style != Some(style) {
            if !run.is_empty() || run_style.is_some() {
                spans.push(Span::styled(std::mem::take(&mut run), run_style.unwrap_or_default()));
            }
            run_style = Some(style);
        }
        if cell.ch.is_empty() { run.push(' '); } else { run.push_str(&cell.ch); }
    }
    if !run.is_empty() || run_style.is_some() { spans.push(Span::styled(run, run_style.unwrap_or_default())); }
    Line::from(spans)
}

/// Whether a cell carries something a reader would see in the row: a glyph, or a face the program
/// asked for. A blank with only the terminal's defaults is a column, never a trailing word.
fn cell_face(cell: &Cell) -> bool {
    !cell.spacer && (!cell.ch.trim().is_empty() || cell.fg.is_some() || cell.bg.is_some() || cell.inverse || cell.underline || cell.bold || cell.italic)
}

/// A cell's ink, wash and attributes. Defaults come from the app's theme; a program's explicit SGR
/// colour wins, and inverse swaps the pair.
fn cell_style(theme: &Theme, cell: &Cell) -> Style {
    let default_ink = theme.colour(Role::Text);
    let (fg, bg) = if cell.inverse {
        (cell.bg.map(rgb).or(theme.background), cell.fg.map(rgb).or(default_ink))
    } else {
        (cell.fg.map(rgb).or(default_ink), cell.bg.map(rgb))
    };
    let mut style = Style::default();
    if let Some(color) = fg { style = style.fg(color); }
    if let Some(color) = bg { style = style.bg(color); }
    if cell.bold { style = style.add_modifier(Modifier::BOLD); }
    if cell.italic { style = style.add_modifier(Modifier::ITALIC); }
    if cell.underline { style = style.add_modifier(Modifier::UNDERLINED); }
    style
}

fn rgb(color: awui_vt::Rgb) -> Color { Color::Rgb(color.r, color.g, color.b) }

/// A test-only write into the screen: the fixture drives the worker's byte path without a socket,
/// so the visible action is proven through the same emulator the worker feeds.
#[doc(hidden)]
pub fn feed(state: &mut State, text: &str) {
    state.screen.feed_live(text.as_bytes());
    state.grid = state.screen.snapshot();
}

/// The worker's event path, exposed so a test proves replay and exit without a socket. The shape is
/// the same JSON the SSE worker reads: one event name and one data string.
#[doc(hidden)]
pub fn feed_event(state: &mut State, event: &str, data: &str) {
    let frame = SseFrame { id: None, event: event.into(), data: data.into(), retry_ms: None };
    if let Some(event) = event_of(&frame) {
        state.apply(event);
        state.grid = state.screen.snapshot();
    }
}

/// The worker's exit path, exposed so a test proves the exit word without a socket.
#[doc(hidden)]
pub fn set_exit(state: &mut State, word: &str) {
    state.exit = Some(word.to_string());
}

/// The worker's ordered write queue, exposed so a test proves writes flush in order.
#[cfg(test)]
pub fn queued_writes(state: &State) -> Vec<String> {
    let mut out = Vec::new();
    while let Some(write) = state.writer.take() {
        if let Write::Input(text) = write { out.push(text); }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::PaneKey;
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    use serde_json::json;

    /// A terminal state with no worker: the screen, the grid and empty channels are the same fields
    /// the real worker fills, so the visible assertions run through the production path.
    fn fixture(cols: u16, rows: u16) -> State {
        let mut screen = Screen::new(cols, rows).expect("screen");
        let grid = screen.snapshot();
        let (_sender, events) = mpsc::channel();
        State {
            terminal_id: "term-1".into(), screen, grid, events,
            writer: TerminalWriter { queue: Arc::new(std::sync::Mutex::new(VecDeque::new())), closed: Arc::new(AtomicBool::new(false)) },
            closed: Arc::new(AtomicBool::new(false)), exit: None, notice: String::new(),
        }
    }

    fn row_text(state: &State, row: u16) -> String { state.grid.row_text(row) }
    fn line_text(line: &Line<'static>) -> String { line.spans.iter().map(|span| span.content.as_ref()).collect() }

    #[test]
    fn a_clear_repaint_replaces_the_old_screen_instead_of_appending() {
        let mut state = fixture(40, 8);
        feed(&mut state, "first\r\nsecond\r\nthird");
        assert_eq!(row_text(&state, 0), "first");
        feed(&mut state, "\x1b[2J\x1b[Hlast");
        assert_eq!(row_text(&state, 0), "last");
        assert!(!state.lines().iter().any(|line| line.contains("first") || line.contains("second")), "{:?}", state.lines());
        // The cursor is the host terminal's block, not a space appended to every row it ends.
        assert_eq!(state.cursor_cell(), Some((4, 0)));
        let view = view(&state, &App::recorded(json!({"status": "idle", "items": []})));
        assert_eq!(line_text(&view.rows[0]), "last");
        assert_eq!(view.rows[0].width(), 4);
    }

    #[test]
    fn cursor_addressing_puts_text_and_the_cursor_on_exact_cells() {
        let mut state = fixture(30, 8);
        feed(&mut state, "\x1b[2J\x1b[3;5Halpha\x1b[1;2Hbeta");
        assert_eq!(row_text(&state, 0), " beta");
        assert_eq!(row_text(&state, 2), "    alpha");
        assert_eq!(state.cursor(), awui_vt::Cursor { col: 5, row: 0, visible: true });
        assert_eq!(row_text(&state, 4), "");
    }

    #[test]
    fn a_replay_resets_the_screen_before_live_output() {
        let mut state = fixture(30, 8);
        feed(&mut state, "old frame\r\ntrailing");
        feed_event(&mut state, "replay", r#"{"text":"fresh\r\nscreen"}"#);
        assert!(state.lines().iter().any(|line| line.contains("fresh")), "{:?}", state.lines());
        assert!(!state.lines().iter().any(|line| line.contains("old frame")), "{:?}", state.lines());
        feed_event(&mut state, "terminal", r#"{"text":"\r\nlive"}"#);
        assert!(state.lines().iter().any(|line| line.contains("live")), "{:?}", state.lines());
    }

    #[test]
    fn wide_glyphs_and_the_grid_cursor_survive_the_visible_row() {
        let mut state = fixture(20, 4);
        feed(&mut state, "ab漢字cd");
        assert_eq!(row_text(&state, 0), "ab漢字cd");
        assert_eq!(state.cursor().col, 8);
        assert_eq!(state.cursor_cell(), Some((8, 0)));
        let view = view(&state, &App::recorded(json!({"status": "idle", "items": []})));
        assert_eq!(line_text(&view.rows[0]), "ab漢字cd");
        assert_eq!(view.rows[0].width(), 8);
    }

    #[test]
    fn the_drawn_pane_keeps_the_programs_own_colours() {
        let mut app = App::recorded(json!({"status": "idle", "items": []}));
        let mut state = fixture(40, 8);
        // A literal 24-bit SGR pair: both the ink and the wash must reach the drawn cell unchanged,
        // never be flattened to the terminal's defaults or truncated to a palette index.
        feed(&mut state, "\x1b[38;2;1;2;3mFG\x1b[0m\x1b[48;2;4;5;6m  \x1b[0m");
        app.work_pane = Some(WorkPane::Terminal(state));
        let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(80, 24)).expect("backend");
        terminal.draw(|frame| crate::view::draw(frame, &mut app)).expect("draw");
        let buffer = terminal.backend().buffer();
        let lines = (0..buffer.area.height).map(|y| (0..buffer.area.width).map(|x| buffer.cell((x, y)).map_or(" ", |cell| cell.symbol())).collect::<String>()).collect::<Vec<_>>();
        let row = lines.iter().position(|line| line.contains("FG")).expect("the screen text is drawn");
        let col = lines[row][..lines[row].find("FG").expect("the screen text is drawn")].chars().count() as u16;
        assert_eq!(buffer.cell((col, row as u16)).expect("the ink cell").fg, ratatui::style::Color::Rgb(1, 2, 3));
        assert_eq!(buffer.cell((col + 2, row as u16)).expect("the wash cell").bg, ratatui::style::Color::Rgb(4, 5, 6));
    }

    #[test]
    fn the_terminal_pane_emits_literal_truecolour_sgr() {
        #[derive(Clone, Default)]
        struct Capture(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);
        impl std::io::Write for Capture {
            fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> { self.0.lock().expect("capture").extend_from_slice(bytes); Ok(bytes.len()) }
            fn flush(&mut self) -> std::io::Result<()> { Ok(()) }
        }
        let mut app = App::recorded(json!({"status": "idle", "items": []}));
        let mut state = fixture(40, 8);
        feed(&mut state, "\x1b[38;2;1;2;3mFG\x1b[0m\x1b[48;2;4;5;6m  \x1b[0m");
        app.work_pane = Some(WorkPane::Terminal(state));
        let sink = Capture::default();
        // This machine runs its agents with NO_COLOR=1, which crossterm honours for the app's own chrome.
        // A program's explicit SGR is a different claim: the literal values must reach the backend.
        let disabled = crossterm::style::Colored::ansi_color_disabled_memoized();
        crossterm::style::Colored::set_ansi_color_disabled(false);
        // A fixed desktop viewport avoids Crossterm probing the test's controlling PTY for geometry.
        // The captured bytes still go through the real Ratatui→Crossterm encoding path.
        let backend = ratatui::backend::CrosstermBackend::new(sink.clone());
        let mut terminal = ratatui::Terminal::with_options(backend, ratatui::TerminalOptions { viewport: ratatui::Viewport::Fixed(ratatui::layout::Rect::new(0, 0, 80, 24)) }).expect("backend");
        terminal.draw(|frame| crate::view::draw(frame, &mut app)).expect("draw");
        crossterm::style::Colored::set_ansi_color_disabled(disabled);
        let output = String::from_utf8_lossy(&sink.0.lock().expect("capture")).to_string();
        // The literal 24-bit values the program sent go out as 24-bit SGR, not a palette guess.
        assert!(output.contains("38;2;1;2;3"), "{output:?}");
        assert!(output.contains("48;2;4;5;6"), "{output:?}");
    }

    #[test]
    fn a_trailing_sgr_background_is_drawn_while_default_blanks_drop() {
        let mut state = fixture(20, 4);
        feed(&mut state, "ok\x1b[44m      \x1b[0m");
        let view = view(&state, &App::recorded(json!({"status": "idle", "items": []})));
        let line = &view.rows[0];
        // The six painted cells keep their wash; the default blanks after them stay out of the row.
        assert_eq!(line_text(line), "ok      ");
        for col in 2..8 { assert!(state.grid.cell(0, col).expect("a painted cell").bg.is_some(), "cell {col} lost its background"); }
        let painted = line.spans.iter().find(|span| span.content.contains("      ")).expect("a painted blank run");
        assert!(painted.style.bg.is_some(), "{:?}", painted.style);
        assert_eq!(line.width(), 8);
        // The live cursor sits after the painted cells: a host cursor, never an appended space.
        assert_eq!(state.cursor_cell(), Some((8, 0)));
    }

    #[test]
    fn the_drawn_pane_puts_the_host_cursor_on_the_screens_own_cell() {
        let mut app = App::recorded(json!({"status": "idle", "items": []}));
        let mut state = fixture(40, 8);
        feed(&mut state, "last");
        app.work_pane = Some(WorkPane::Terminal(state));
        let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(80, 24)).expect("backend");
        terminal.draw(|frame| crate::view::draw(frame, &mut app)).expect("draw");
        let buffer = terminal.backend().buffer();
        let lines = (0..buffer.area.height).map(|y| (0..buffer.area.width).map(|x| buffer.cell((x, y)).map_or(" ", |cell| cell.symbol())).collect::<String>()).collect::<Vec<_>>();
        let row = lines.iter().position(|line| line.contains("last")).expect("the screen text is drawn");
        // A cell row may begin with a multi-byte border glyph; the cursor is a column, not a byte offset.
        let col = lines[row][..lines[row].find("last").expect("the screen text is drawn")].chars().count() as u16;
        let cursor = terminal.backend().cursor_position();
        assert!(terminal.backend().cursor_visible(), "the terminal keeps the host cursor visible");
        assert_eq!((cursor.x, cursor.y), (col + 4, row as u16), "the cursor sits one cell past the last word");
    }

    #[test]
    fn esc_and_q_belong_to_the_program_while_ctrl_b_closes_the_pane() {
        let mut app = App::recorded(json!({"status": "idle", "items": []}));
        app.work_pane = Some(WorkPane::Terminal(fixture(20, 4)));
        // Esc and q reach the shell, never the pane's own close path.
        assert!(handle_key(&mut app, &KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE)));
        assert!(handle_key(&mut app, &KeyEvent::new(KeyCode::Char('q'), KeyModifiers::NONE)));
        assert!(matches!(app.work_pane, Some(WorkPane::Terminal(_))));
        let Some(WorkPane::Terminal(state)) = &app.work_pane else { panic!("terminal") };
        assert_eq!(queued_writes(state), vec!["\u{1b}".to_string(), "q".to_string()]);
        // Ctrl+B is the pane's own chord.
        assert!(handle_key(&mut app, &KeyEvent::new(KeyCode::Char('b'), KeyModifiers::CONTROL)));
        assert!(app.work_pane.is_none());
    }

    #[test]
    fn a_fast_burst_keeps_every_typed_character_within_the_write_bound() {
        let state = fixture(20, 4);
        let command = "echo a-very-long-command-that-does-not-fit-the-queue";
        for character in command.chars() { state.send(&character.to_string()); }
        let writes = queued_writes(&state);
        assert!(writes.len() <= WRITE_QUEUE_MAX, "{} writes", writes.len());
        assert_eq!(writes.concat(), command);
    }

    #[test]
    fn arrows_and_backspace_are_encoded_before_they_reach_the_write_queue() {
        let mut app = App::recorded(json!({"status": "idle", "items": []}));
        app.work_pane = Some(WorkPane::Terminal(fixture(20, 4)));
        assert!(handle_key(&mut app, &KeyEvent::new(KeyCode::Up, KeyModifiers::NONE)));
        assert!(handle_key(&mut app, &KeyEvent::new(KeyCode::Down, KeyModifiers::NONE)));
        assert!(handle_key(&mut app, &KeyEvent::new(KeyCode::Backspace, KeyModifiers::NONE)));
        assert!(handle_key(&mut app, &KeyEvent::new(KeyCode::Delete, KeyModifiers::NONE)));
        let Some(WorkPane::Terminal(state)) = &app.work_pane else { panic!("terminal") };
        assert_eq!(queued_writes(state), vec![
            "\u{1b}[A".to_string(), "\u{1b}[B".to_string(), "\u{7f}".to_string(), "\u{1b}[3~".to_string(),
        ]);
    }

    #[test]
    fn shift_page_up_scrolls_history_and_typing_returns_to_the_live_screen() {
        let mut app = App::recorded(json!({"status": "idle", "items": []}));
        app.work_pane = Some(WorkPane::Terminal(fixture(20, 4)));
        let Some(WorkPane::Terminal(state)) = &mut app.work_pane else { panic!("terminal") };
        for i in 0..20 { feed(state, &format!("line {i}\r\n")); }
        assert!(handle_key(&mut app, &KeyEvent::new(KeyCode::PageUp, KeyModifiers::SHIFT)));
        let Some(WorkPane::Terminal(state)) = &app.work_pane else { panic!("terminal") };
        assert!(state.screen.scrolled_back());
        let view = view(state, &app);
        assert!(view.footer.contains("history"), "{}", view.footer);
        assert!(handle_key(&mut app, &KeyEvent::new(KeyCode::Char('x'), KeyModifiers::NONE)));
        let Some(WorkPane::Terminal(state)) = &app.work_pane else { panic!("terminal") };
        assert!(!state.screen.scrolled_back());
        assert_eq!(queued_writes(state), vec!["x".to_string()]);
    }

    #[test]
    fn fit_resizes_the_screen_and_queues_the_same_size() {
        let mut state = fixture(20, 4);
        state.fit(60, 20);
        assert_eq!((state.screen.cols(), state.screen.rows()), (60, 20));
        assert_eq!((state.grid.cols, state.grid.rows), (60, 20));
        // The worker receives one resize, and the server's own limits clamp the grid.
        let mut writes = Vec::new();
        while let Some(write) = state.writer.take() { writes.push(write); }
        assert!(matches!(writes.as_slice(), [Write::Resize(60, 20)]), "{writes:?}");
        state.fit(u16::MAX, u16::MAX);
        assert_eq!((state.screen.cols(), state.screen.rows()), (MAX_COLS, MAX_ROWS));
    }

    #[test]
    fn the_shell_mapping_covers_the_keys_a_readline_shell_answers() {
        assert_eq!(input_of(&KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)), Some(Input::Enter));
        assert_eq!(input_of(&KeyEvent::new(KeyCode::Backspace, KeyModifiers::NONE)), Some(Input::Backspace));
        assert_eq!(input_of(&KeyEvent::new(KeyCode::Up, KeyModifiers::NONE)), Some(Input::Arrow(Direction::Up)));
        assert_eq!(input_of(&KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL)), Some(Input::Ctrl('c')));
        assert_eq!(input_of(&KeyEvent::new(KeyCode::PageDown, KeyModifiers::NONE)), Some(Input::PageDown));
        assert_eq!(input_of(&KeyEvent::new(KeyCode::F(5), KeyModifiers::NONE)), None);
    }

    #[test]
    fn handle_keeps_the_pane_for_ordinary_keys_and_closes_only_on_close() {
        let app = App::recorded(json!({"status": "idle", "items": []}));
        let state = fixture(20, 4);
        let state = handle(state, &app, PaneKey::Character('q')).expect("ordinary key keeps the pane");
        assert!(handle(state, &app, PaneKey::Close).is_none());
    }
}
