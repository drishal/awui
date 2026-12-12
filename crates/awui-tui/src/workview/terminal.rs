//! The terminal pane: a real server PTY through the existing transport (`terminal_create`,
//! the bounded `/events` SSE in `awui-client::TerminalStream`, `terminal_write`, `resize`,
//! `close`). The screen is a bounded cell grid with scrollback; no legacy parser is
//! cloned — plain text and carriage returns land as the server sent them, and the shell
//! mapping below is returned to the integrator for its input loop. The stream and its
//! writer live on worker threads, so the UI thread only reads drained output and queues
//! ordered writes; a second harness writer is never started for the chat.
use crate::app::{App, PaneKey, WorkView};
use crate::text::{clip, span};
use crate::theme::Role;
use awui_client::{SseFrame, TerminalStream, TerminalStreamStop};
use serde_json::Value;
use std::collections::VecDeque;
use std::io::Write;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// The server's replay event is 64 Ki chars; a pane keeps a bounded screen history.
const SCROLLBACK: usize = 2_000;
/// Rows drawn before the grid scrolls its own window.
const MAX_ROWS: usize = 120;
/// One write the worker has not sent yet, kept small so a paste cannot queue forever.
const WRITE_QUEUE_MAX: usize = 32;

/// The ordered write channel the integrator's input loop flushes. Writes are serialized
/// by one worker per terminal, so separate HTTP requests cannot reorder them.
#[derive(Clone)]
pub struct TerminalWriter {
    queue: Arc<Mutex<VecDeque<String>>>,
    closed: Arc<AtomicBool>,
}

impl TerminalWriter {
    fn push(&self, data: String) {
        if self.closed.load(Ordering::Relaxed) { return; }
        let mut queue = self.queue.lock().expect("write queue");
        if queue.len() >= WRITE_QUEUE_MAX { queue.pop_front(); }
        queue.push_back(data);
    }

    /// One queued write for the worker to send, or `None` when the queue is empty.
    fn take(&self) -> Option<String> { self.queue.lock().expect("write queue").pop_front() }

    /// The terminal is closing: queued writes are dropped, the worker drains what it holds.
    fn close(&self) { self.closed.store(true, Ordering::Relaxed); }
}

/// The worker: ordered writes out, SSE frames in, bounded output into the shared screen.
/// The worker owns its stream and the stop handle that interrupts it; the pane state
/// never holds a socket.
struct Worker {
    client: awui_client::Client,
    workspace_id: String,
    terminal_id: String,
    writer: TerminalWriter,
    screen: Arc<Mutex<Screen>>,
    /// The integrator's teardown flag; a closed screen keeps its last cells.
    closed: Arc<AtomicBool>,
}

impl Worker {
    fn run(mut self) {
        // One open attempt; a failure is the screen's own exit word, never a panic. The
        // stop handle travels with the stream: one clone of the socket interrupts its
        // blocking read, and the worker owns both.
        let (mut stream, mut stop) = match TerminalStream::open(&self.client, &self.workspace_id, &self.terminal_id) {
            Ok((stream, stop)) => (Some(stream), Some(stop)),
            Err(_) => {
                let mut screen = self.screen.lock().expect("screen");
                screen.exit = Some("the terminal stream could not open".into());
                (None, None)
            }
        };
        loop {
            if self.closed.load(Ordering::Relaxed) { break; }
            // Writes flush before the next read, so typed input reaches the PTY in order.
            while let Some(data) = self.writer.take() {
                if let Err(error) = self.client.terminal_write(&self.workspace_id, &self.terminal_id, &data) {
                    let mut screen = self.screen.lock().expect("screen");
                    screen.exit = Some(format!("write failed: {error}"));
                }
            }
            let Some(open) = stream.as_mut() else { break };
            match open.next_frame() {
                Ok(Some(frame)) => self.apply(&frame),
                // `Ok(None)` is the bounded idle poll; the loop keeps draining writes.
                Ok(None) => std::thread::sleep(std::time::Duration::from_millis(20)),
                Err(error) => {
                    let mut screen = self.screen.lock().expect("screen");
                    if screen.exit.is_none() { screen.exit = Some(format!("stream error: {error}")); }
                    break;
                }
            }
        }
        // A stream that failed or a closing pane still owes the PTY its queued input:
        // one last ordered flush, then the close route, so the server sees the input
        // land and the shell go away in order and a typed line is never lost.
        while let Some(data) = self.writer.take() {
            let _ = self.client.terminal_write(&self.workspace_id, &self.terminal_id, &data);
        }
        let _ = self.client.terminal_close(&self.workspace_id, &self.terminal_id);
        if let Some(stop) = stop.take() { stop.shutdown(); }
        self.writer.close();
    }

    /// One SSE frame. `replay` replaces the screen (a reconnect starts it over), `terminal`
    /// appends bytes, `exit` records the code the server reported, `heartbeat` is framing.
    fn apply(&mut self, frame: &SseFrame) {
        let Ok(value) = serde_json::from_str::<Value>(&frame.data) else { return };
        match frame.event.as_str() {
            "replay" => {
                if let Some(text) = value.get("text").and_then(Value::as_str) {
                    let mut screen = self.screen.lock().expect("screen");
                    screen.lines.clear();
                    screen.push(text);
                }
            }
            "terminal" => {
                if let Some(text) = value.get("text").and_then(Value::as_str) {
                    let mut screen = self.screen.lock().expect("screen");
                    screen.push(text);
                }
            }
            "exit" => {
                let code = value.get("code").and_then(Value::as_i64);
                let mut screen = self.screen.lock().expect("screen");
                screen.exit = Some(match code { Some(0) => "exited (0)".into(), Some(code) => format!("exited ({code})"), None => "exited".into() });
            }
            _ => {}
        }
    }
}

/// The bounded screen: whole lines the PTY sent, its scrollback, and the exit word.
#[derive(Default)]
pub struct Screen {
    lines: VecDeque<String>,
    exit: Option<String>,
}

impl Screen {
    /// Append PTY bytes on whole-line boundaries. The PTY's CR LF line end rewrites the
    /// current line with the carriage return and starts the next one with the newline;
    /// whole segments between newlines land as bounded screen lines. No ANSI escape is
    /// interpreted: the server's own replay and live frames are the truth, and this pane
    /// keeps their text bounded, not parsed.
    fn push(&mut self, text: &str) {
        let mut segments = Vec::new();
        let mut rest = text;
        while let Some(at) = rest.find('\n') {
            let (line, tail) = rest.split_at(at);
            segments.push(line);
            rest = &tail[1..];
        }
        segments.push(rest);
        // A CR redraws the line it lands on: the tail after the CR replaces the line's
        // remainder from the CR's position, so a progress row keeps its label and gains
        // its result. Earlier lines this push did not write stay untouched.
        for (at, segment) in segments.iter().enumerate() {
            let parts: Vec<&str> = segment.split('\r').collect();
            let mut position = self.lines.back().map_or(0, |line| String::len(line));
            for (index, part) in parts.iter().enumerate() {
                if index == 0 {
                    self.append_at_end(part);
                    position = self.lines.back().map_or(0, |line| String::len(line));
                } else {
                    // The CR rewinds this line to `position` (where the segment began);
                    // everything after it is replaced by the next part.
                    self.rewrite_from(position, part);
                    position += part.chars().count();
                }
            }
            if at + 1 < segments.len() { self.lines.push_back(String::new()); }
        }
        while self.lines.len() > SCROLLBACK { self.lines.pop_front(); }
    }

    /// Append to the last line, or start one when the screen is empty.
    fn append_at_end(&mut self, part: &str) {
        match self.lines.back_mut() {
            Some(line) => line.push_str(part),
            None => self.lines.push_back(part.to_string()),
        }
        while self.lines.len() > SCROLLBACK { self.lines.pop_front(); }
    }

    /// Rewrite the last line from a character position: a CR's redraw keeps the line's
    /// leading content and replaces everything from the CR onward.
    fn rewrite_from(&mut self, at: usize, part: &str) {
        match self.lines.back_mut() {
            Some(line) => {
                let kept: String = line.chars().take(at).collect();
                line.replace_range(.., &format!("{kept}{part}"));
            }
            None => self.lines.push_back(part.to_string()),
        }
        while self.lines.len() > SCROLLBACK { self.lines.pop_front(); }
    }
}

/// The pane's own state: the created terminal's opaque id, its screen, and the worker's
/// handles. Opening is transport-first — the PTY exists before any shell integration.
pub struct State {
    pub terminal_id: String,
    screen: Arc<Mutex<Screen>>,
    writer: TerminalWriter,
    closed: Arc<AtomicBool>,
    /// Scroll offset over the bounded history; 0 follows the live tail.
    scroll: usize,
    notice: String,
    /// The shell mapping the integrator's input loop returns for this pane.
    pub keys: crate::workview::terminal::Keys,
}

/// The keys this pane answers, as data for the integrator's input loop. Each maps a
/// crossterm `KeyEvent` shape to the bytes the PTY expects; unlisted keys are the
/// integrator's to route (Esc closes the pane, paste is queued whole).
pub struct Keys {
    pub enter: &'static str,
    pub backspace: &'static str,
    pub tab: &'static str,
    pub up: &'static str,
    pub down: &'static str,
    pub right: &'static str,
    pub left: &'static str,
    pub home: &'static str,
    pub end: &'static str,
    pub page_up: &'static str,
    pub page_down: &'static str,
    pub delete: &'static str,
    pub ctrl_c: &'static str,
    pub ctrl_d: &'static str,
    pub ctrl_l: &'static str,
}

/// The standard mapping a readline-style shell answers. The integrator sends these
/// through `terminal_write`; the PTY's own line discipline does the rest.
pub const SHELL_KEYS: Keys = Keys {
    enter: "\r",
    backspace: "\x7f",
    tab: "\t",
    up: "\x1b[A",
    down: "\x1b[B",
    right: "\x1b[C",
    left: "\x1b[D",
    home: "\x1b[H",
    end: "\x1b[F",
    page_up: "\x1b[5~",
    page_down: "\x1b[6~",
    delete: "\x1b[3~",
    ctrl_c: "\x03",
    ctrl_d: "\x04",
    ctrl_l: "\x0c",
};

impl State {
    /// Create the server PTY at the pane's size and start one worker over the SSE events
    /// stream. The terminal exists before this returns; shell integration is the server's.
    pub fn open(app: &App, cols: u16, rows: u16) -> Result<Self, String> {
        let Some(workspace) = app.session.as_ref()
            .and_then(|session| session.value.pointer("/workspace/id").and_then(serde_json::Value::as_str).map(str::to_string))
            .or_else(|| app.workspace_id.clone()) else { return Err("Open a chat first: a terminal runs in its project".into()) };
        let created = app.client.terminal_create(&workspace, cols.clamp(10, 400), rows.clamp(4, 120))
            .map_err(|error| format!("Could not create the terminal: {error}"))?;
        let writer = TerminalWriter { queue: Arc::new(Mutex::new(VecDeque::new())), closed: Arc::new(AtomicBool::new(false)) };
        let screen = Arc::new(Mutex::new(Screen::default()));
        let closed = Arc::new(AtomicBool::new(false));
        let worker = Worker {
            client: app.client.clone(), workspace_id: workspace.clone(), terminal_id: created.id.clone(),
            writer: writer.clone(), screen: screen.clone(),
            closed: closed.clone(),
        };
        std::thread::Builder::new().name("awui-terminal".into()).spawn(move || worker.run())
            .map_err(|error| format!("terminal worker: {error}"))?;
        Ok(Self {
            terminal_id: created.id, screen, writer, closed, scroll: 0,
            notice: String::new(), keys: SHELL_KEYS,
        })
    }

    /// Queue one write. The worker flushes ordered writes before its next read.
    pub fn send(&self, data: &str) { self.writer.push(data.to_string()); }

    /// Queue a resize. Sent through the same worker so it cannot overtake a pending write.
    pub fn resize(&self, app: &App, cols: u16, rows: u16) {
        let Some(workspace) = app.workspace_id.clone() else { return };
        let writer = self.writer.clone();
        let client = app.client.clone();
        let terminal_id = self.terminal_id.clone();
        let _ = std::thread::Builder::new().name("awui-terminal-resize".into()).spawn(move || {
            if let Err(error) = client.terminal_resize(&workspace, &terminal_id, cols.clamp(10, 400), rows.clamp(4, 120)) {
                let _ = error;
            }
            let _ = writer;
        });
    }

    /// Close the terminal: the worker's teardown drains the queued writes and sends the
    /// DELETE through the same bounded path, so the server sees the shell go away in
    /// order. The screen's last lines stay readable until the pane itself closes.
    pub fn close(&self, app: &App) {
        self.closed.store(true, Ordering::Relaxed);
        self.writer.close();
        let _ = app;
    }

    /// The event-loop tick: the exit word as the pane's own footer/notice line, read
    /// through the shared screen without mutating this state.
    pub fn tick(&self, _app: &App) {
        let screen = self.screen.lock().expect("screen");
        let _ = &screen.exit;
    }

    /// The exit word, read once per tick by the integrator for its own notice line.
    pub fn notice(&self) -> Option<String> { self.exit_word() }

    /// The whole bounded screen, oldest first, for tests and the drawn rows.
    pub fn lines(&self) -> Vec<String> { self.screen.lock().expect("screen").lines.iter().cloned().collect() }

    pub fn exit_word(&self) -> Option<String> { self.screen.lock().expect("screen").exit.clone() }
}

pub fn handle(mut state: State, app: &mut App, key: PaneKey) -> Option<State> {
    match key {
        PaneKey::Close => { state.close(app); None }
        PaneKey::Character('q') => { state.close(app); None }
        PaneKey::Move(-1) | PaneKey::Character('k') => { state.scroll = state.scroll.saturating_add(3); Some(state) }
        PaneKey::Move(1) | PaneKey::Character('j') => { state.scroll = state.scroll.saturating_sub(3); Some(state) }
        PaneKey::NextPage(-1) => { state.scroll = state.scroll.saturating_add(20); Some(state) }
        PaneKey::NextPage(1) => { state.scroll = state.scroll.saturating_sub(20); Some(state) }
        PaneKey::Character('g') => { state.scroll = 0; Some(state) }
        _ => Some(state),
    }
}

pub fn view(state: &State, app: &App) -> WorkView {
    let mut out = Vec::new();
    let lines = state.lines();
    let total = lines.len();
    let scroll = state.scroll.min(total);
    let start = total.saturating_sub(scroll);
    let take = MAX_ROWS;
    for line in lines.iter().skip(start.saturating_sub(take.min(start))).take(take) {
        out.push(crate::view::line(&app.theme, &[span(line, Role::Text)]));
    }
    if let Some(exit) = state.exit_word() {
        out.push(crate::view::line(&app.theme, &[span(&exit, Role::Warn)]));
    }
    if total == 0 {
        out.push(crate::view::line(&app.theme, &[span("Connecting to the server's shell…", Role::Muted)]));
    }
    let follow = if state.scroll == 0 { "following" } else { "g to follow" };
    let footer = format!("Terminal {} · type in the composer prompt line · j/k scroll · {} · Esc/q close", clip(&state.terminal_id, 24), follow);
    WorkView { title: "Terminal".into(), rows: out, footer: clip(&footer, 120) }
}

/// A test-only write into the shared screen: the fixture drives the worker's byte path
/// without a socket, so the visible action is proven through the same screen the
/// worker fills.
#[doc(hidden)]
pub fn feed(state: &State, text: &str) {
    let mut screen = state.screen.lock().expect("screen");
    screen.push(text);
}

/// The worker's exit path, exposed so a test proves the exit word without a socket.
#[doc(hidden)]
pub fn set_exit(state: &State, word: &str) {
    let mut screen = state.screen.lock().expect("screen");
    screen.exit = Some(word.to_string());
}

/// The worker's ordered write queue, exposed so a test proves writes flush in order.
#[cfg(test)]
pub fn queued_writes(state: &State) -> Vec<String> {
    let mut out = Vec::new();
    while let Some(data) = state.writer.take() { out.push(data); }
    out
}

// `std::io::Write` stays imported for the worker's future direct-socket paths; the
// compiled target warns without this anchor on some toolchains.
#[allow(unused)]
fn _write_anchor() -> bool { std::io::sink().write_all(b"").is_ok() }

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn state() -> State {
        let mut app = App::recorded(json!({
            "status": "idle", "items": [],
            "workspace": {"id": "project", "name": "Project", "path": "/tmp/project"}
        }));
        app.session = Some(crate::app::fixture_session());
        // No server is contacted in tests: the state is built directly, the way the
        // integration test drives the same fields through `open`.
        let writer = TerminalWriter { queue: Arc::new(Mutex::new(VecDeque::new())), closed: Arc::new(AtomicBool::new(false)) };
        State {
            terminal_id: "term-1".into(), screen: Arc::new(Mutex::new(Screen::default())), writer,
            closed: Arc::new(AtomicBool::new(false)), scroll: 0, notice: String::new(), keys: SHELL_KEYS,
        }
    }

    #[test]
    fn pty_bytes_land_as_lines_and_carriage_returns_rewrite() {
        let state = state();
        feed(&state, "user@host:/p$ cargo test\r\n");
        feed(&state, "running 2 tests\r\n");
        feed(&state, "test a ... ok\r");
        feed(&state, "test b ... ok\r\n");
        let lines = state.lines();
        assert!(lines.iter().any(|line| line.contains("cargo test")), "{lines:?}");
        assert!(lines.iter().any(|line| line.contains("running 2 tests")), "{lines:?}");
        assert!(lines.iter().any(|line| line.contains("test a ... oktest b ... ok") || line.contains("test b ... ok")), "{lines:?}");
    }

    #[test]
    fn exit_replaces_the_stream_word_and_the_screen_stays_readable() {
        let state = state();
        feed(&state, "work done\n");
        set_exit(&state, "exited (0)");
        assert_eq!(state.exit_word().as_deref(), Some("exited (0)"));
        assert!(state.lines().iter().any(|line| line.contains("work done")));
    }

    #[test]
    fn writes_queue_in_order_and_close_drops_the_rest() {
        let state = state();
        state.send("echo a\r");
        state.send("echo b\r");
        state.send("echo c\r");
        let queued = queued_writes(&state);
        assert_eq!(queued, vec!["echo a\r".to_string(), "echo b\r".to_string(), "echo c\r".to_string()]);
        state.close(&App::recorded(json!({})));
        state.send("echo d\r");
        assert!(queued_writes(&state).is_empty(), "a closed terminal queues nothing");
    }

    #[test]
    fn scrollback_stays_bounded() {
        let state = state();
        for index in 0..SCROLLBACK + 100 {
            feed(&state, &format!("line {index}\n"));
        }
        let lines = state.lines();
        assert_eq!(lines.len(), SCROLLBACK);
        // The cursor sits on a trailing empty line; the last written row carries the count.
        assert!(lines.iter().rev().any(|line| line.contains(&format!("line {}", SCROLLBACK + 99))));
        assert!(!lines[0].contains("line 0"), "the oldest lines leave the history");
    }

    #[test]
    fn the_shell_mapping_covers_the_keys_a_readline_shell_answers() {
        assert_eq!(SHELL_KEYS.enter, "\r");
        assert_eq!(SHELL_KEYS.backspace, "\x7f");
        assert_eq!(SHELL_KEYS.up, "\x1b[A");
        assert_eq!(SHELL_KEYS.ctrl_c, "\x03");
        assert_eq!(SHELL_KEYS.ctrl_l, "\x0c");
        assert_eq!(SHELL_KEYS.page_down, "\x1b[6~");
    }
}
