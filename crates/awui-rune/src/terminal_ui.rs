//! The terminal pane (`TerminalPanel.tsx`, `terminal.css`): a project shell in the work slot beside the chat. The head names the
//! shell and its size; under it the screen is the VT core's grid drawn as runs of cells, one text element per stretch of
//! identical style, each placed on a fixed cell pitch so a proportional fallback can never push a column out of line.
//!
//! The screen is theme-neutral (`term::screen`): a cell with no colour of its own takes the scheme's text on the pane's face,
//! so the shell follows light and dark and any base16 scheme. Keys leave through one mapping (`bytes_for`); the pane owns focus
//! while it is open, so Ctrl+C reaches the shell, never the window.

use rune::{Color, El, KeyEvent, Key, TextStyle, col, el, row, text};

use crate::term::screen::{Cell, Grid, Rgb, Screen};
use crate::term::transport::{TermEvent, TermHandle};
use crate::theme::{self, Theme};
use crate::ui::{hairline, icon, icon_button, icons};
use crate::State;

/// One cell's pitch in the 12.5 px mono face: 0.6 em wide, on a 17 px line.
pub const CELL_W: f32 = 7.5;
pub const CELL_H: f32 = 17.0;
const PAD: f32 = 14.0;
const HEAD_H: f32 = 52.0;

/// What the pane keeps: the shell, its screen, and why it stopped.
#[derive(Default)]
pub struct TermState {
    pub handle: Option<TermHandle>,
    pub screen: Option<Screen>,
    pub grid: Option<Grid>,
    pub exited: Option<i32>,
    pub error: Option<String>,
    /// The size the shell was last told, in cells.
    pub size: (u16, u16),
    pub opening: bool,
}

impl TermState {
    /// Drop the shell (its PTY is closed by the handle) and forget the screen.
    pub fn reset(&mut self) {
        *self = TermState::default();
    }

    /// Apply what the shell sent since the last frame (bounded per frame), answer what a live program asked for, and
    /// refresh the grid. Returns whether anything changed.
    pub fn pump(&mut self) -> bool {
        let (Some(handle), Some(screen)) = (self.handle.as_ref(), self.screen.as_mut()) else { return false };
        let mut changed = false;
        for _ in 0..64 {
            let Some(event) = handle.try_recv() else { break };
            changed = true;
            match event {
                TermEvent::Output(bytes) => {
                    let replies = screen.feed_live(&bytes);
                    if !replies.is_empty() {
                        let _ = handle.send_input(&replies);
                    }
                }
                TermEvent::Replay(bytes) => screen.feed_replay(&bytes),
                TermEvent::Exit(code) => self.exited = Some(code),
                TermEvent::Error(message) => self.error = Some(message),
            }
        }
        if changed {
            self.grid = Some(screen.snapshot());
        }
        changed
    }

    /// Resize the shell and the screen to `cols` x `rows` when they differ from what it was last told.
    pub fn fit(&mut self, cols: u16, rows: u16) {
        if self.size == (cols, rows) || self.screen.is_none() {
            return;
        }
        let (cols, rows) = (cols.clamp(10, 400), rows.clamp(4, 120));
        if let Some(screen) = self.screen.as_mut() {
            if screen.resize(cols, rows).is_ok() {
                self.grid = Some(screen.snapshot());
            }
        }
        if let Some(handle) = &self.handle {
            let _ = handle.resize(cols, rows);
        }
        self.size = (cols, rows);
    }
}

/// How many cells fit the pane: its inner width less the padding, and the window's height less the head.
pub fn cells_for(pane_width: f32, window_height: f32) -> (u16, u16) {
    let cols = ((pane_width - 18.0 - 2.0 * PAD) / CELL_W).floor().max(10.0);
    let rows = ((window_height - 16.0 - HEAD_H - 2.0 * PAD) / CELL_H).floor().max(4.0);
    (cols.min(400.0) as u16, rows.min(120.0) as u16)
}

/// A key as the shell wants it, or `None` for a key the pane leaves to the window (Cmd/Ctrl chords with no control byte).
pub fn bytes_for(key: &KeyEvent) -> Option<Vec<u8>> {
    let seq = |s: &str| Some(s.as_bytes().to_vec());
    match &key.key {
        Key::Text(t) if !key.mods.cmd => Some(t.as_bytes().to_vec()),
        // Cmd is Ctrl off macOS: a letter becomes its control byte (Ctrl+C is 0x03), the rest of the ASCII control range likewise.
        Key::Command(c) if c.is_ascii_alphabetic() => Some(vec![(c.to_ascii_lowercase() as u8) & 0x1f]),
        Key::Command('[') => Some(vec![0x1b]),
        Key::Command('\\') => Some(vec![0x1c]),
        Key::Command(']') => Some(vec![0x1d]),
        Key::Command(' ') => Some(vec![0]),
        Key::Enter => seq("\r"),
        Key::Backspace => Some(vec![0x7f]),
        Key::Tab if key.mods.shift => seq("\x1b[Z"),
        Key::Tab => seq("\t"),
        Key::Escape => seq("\x1b"),
        Key::Up => seq("\x1b[A"),
        Key::Down => seq("\x1b[B"),
        Key::Right => seq("\x1b[C"),
        Key::Left => seq("\x1b[D"),
        Key::Home => seq("\x1b[H"),
        Key::End => seq("\x1b[F"),
        Key::Delete => seq("\x1b[3~"),
        Key::Insert => seq("\x1b[2~"),
        Key::PageUp => seq("\x1b[5~"),
        Key::PageDown => seq("\x1b[6~"),
        _ => None,
    }
}

/// A fixed sample for stills and for a window with no server: a prompt, a listing in colour, a failing test line.
pub fn sample(cols: u16, rows: u16) -> (Screen, Grid) {
    let mut screen = Screen::new(cols.max(60), rows.clamp(12, 30)).expect("a sample screen");
    screen.feed(
        "\x1b[1;32mdrishal@awui\x1b[0m:\x1b[1;34m~/awui\x1b[0m$ ls crates\r\n\x1b[1;34mawui-api\x1b[0m  \x1b[1;34mawui-chat\x1b[0m  \x1b[1;34mawui-client\x1b[0m  \x1b[1;34mawui-rune\x1b[0m  \x1b[1;34mawui-serve\x1b[0m\r\n\
         \x1b[1;32mdrishal@awui\x1b[0m:\x1b[1;34m~/awui\x1b[0m$ cargo test -p awui-api\r\n   \x1b[1;32mCompiling\x1b[0m awui-api v0.1.0\r\n    \x1b[1;32mFinished\x1b[0m `test` profile in 2.31s\r\n     \x1b[1;32mRunning\x1b[0m unittests src/lib.rs\r\n\r\n\
         running 14 tests\r\ntest sse::tests::arbitrary_chunk_splits_preserve_all_frames ... \x1b[32mok\x1b[0m\r\ntest http::tests::recorded_errors_and_bounds_decode ... \x1b[32mok\x1b[0m\r\ntest stream::tests::cursor_advances_only_for_valid_json ... \x1b[31mFAILED\x1b[0m\r\n\r\n\
         \x1b[1;32mdrishal@awui\x1b[0m:\x1b[1;34m~/awui\x1b[0m$ ",
    );
    let grid = screen.snapshot();
    (screen, grid)
}

fn rgb(c: Rgb) -> Color {
    theme::hex_color(&format!("#{:02x}{:02x}{:02x}", c.r, c.g, c.b))
}

/// The ink and the wash behind one cell: its own colours, swapped when inverse, else the scheme's.
fn colours(t: &Theme, cell: &Cell) -> (Color, Option<Color>) {
    let (fg, bg) = (cell.fg.map(rgb), cell.bg.map(rgb));
    if cell.inverse {
        (bg.unwrap_or(t.surface), Some(fg.unwrap_or(t.text)))
    } else {
        (fg.unwrap_or(t.text), bg)
    }
}

type Style = (Option<Rgb>, Option<Rgb>, bool, bool, bool, bool);

fn style_of(c: &Cell) -> Style {
    (c.fg, c.bg, c.bold, c.italic, c.underline, c.inverse)
}

/// One screen row as absolutely placed runs: a run is a stretch of cells with one style. Blank default cells draw nothing.
fn screen_row(t: &Theme, grid: &Grid, r: usize) -> El {
    let cols = usize::from(grid.cols);
    let cells = &grid.cells[r * cols..((r + 1) * cols).min(grid.cells.len())];
    let mut line = row().key(format!("trow-{r}")).w(cols as f32 * CELL_W).h(CELL_H);
    let mut i = 0;
    while i < cells.len() {
        let style = style_of(&cells[i]);
        let mut j = i + 1;
        while j < cells.len() && style_of(&cells[j]) == style {
            j += 1;
        }
        let run: String = cells[i..j].iter().map(|c| if c.ch.is_empty() { "" } else { c.ch.as_str() }).collect();
        let blank = run.trim().is_empty() && style.1.is_none() && !style.5 && !style.4;
        if !blank {
            let (ink, wash) = colours(t, &cells[i]);
            let mut font = TextStyle::new(12.5, if style.2 { 700.0 } else { 400.0 }).lh(CELL_H).mono();
            if style.3 {
                font = font.italic();
            }
            let mut piece = el().key(format!("run-{r}-{i}")).absolute(i as f32 * CELL_W, 0.0).w((j - i) as f32 * CELL_W).h(CELL_H);
            if let Some(w) = wash {
                piece = piece.fill(w);
            }
            piece = piece.child(text(run).font(font).color(ink));
            if style.4 {
                piece = piece.child(el().absolute(0.0, CELL_H - 2.0).w_full().h(1.0).fill(ink));
            }
            line = line.child(piece);
        }
        i = j;
    }
    line
}

fn screen_view(s: &State, grid: &Grid) -> El {
    let t = &s.theme;
    let mut lines = col().key("term-grid").w(f32::from(grid.cols) * CELL_W).h(f32::from(grid.rows) * CELL_H);
    for r in 0..usize::from(grid.rows) {
        lines = lines.child(screen_row(t, grid, r));
    }
    if grid.cursor.visible && s.term.exited.is_none() {
        lines = lines.child(
            el()
                .key("term-cursor")
                .absolute(f32::from(grid.cursor.col) * CELL_W, f32::from(grid.cursor.row) * CELL_H)
                .w(CELL_W)
                .h(CELL_H)
                .fill(t.accent.alpha(0.75)),
        );
    }
    lines
}

/// The pane's content at `width`; `code_ui::frame` wraps it.
pub fn panel(s: &State, width: f32) -> El {
    let t = &s.theme;
    let tm = &s.term;
    let status = match (&tm.error, tm.exited, tm.grid.as_ref(), tm.opening) {
        (Some(e), _, _, _) => e.clone(),
        (_, Some(code), _, _) => format!("exited with status {code}"),
        (_, _, Some(g), _) => format!("{} × {}", g.cols, g.rows),
        (_, _, _, true) => "starting…".to_string(),
        _ => "not connected".to_string(),
    };
    let head = row()
        .key("pane-head")
        .w_full()
        .h(HEAD_H)
        .pl(18.0)
        .pr(10.0)
        .gap(10.0)
        .center_y()
        .child(icon("mark", icons::TERMINAL, 15.0, t.muted))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(1.0)
                .child(text("Terminal").font(theme::title()).color(t.text))
                .child(text(status).font(theme::label()).color(if tm.error.is_some() { t.danger } else { t.muted }).truncate()),
        )
        .child(icon_button("close-terminal", icons::X, "Close terminal", t.muted, t).on_press(|s: &mut State| s.close_file()));
    let body: El = match &tm.grid {
        Some(grid) => col().key("term-screen").px(PAD).py(PAD).child(screen_view(s, grid)),
        None => col().px(PAD).py(PAD).child(text(if tm.opening { "Starting a shell in this project…" } else { "This chat has no project to open a shell in." }).font(theme::small()).color(t.muted)),
    };
    // The pane owns the keyboard: one focusable box takes every key and sends it on as bytes.
    let keyed = col()
        .key("term-focus")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .role("textbox")
        .label("Terminal")
        .focusable(true)
        .on_key(|s: &mut State, k: &KeyEvent, _tx: &mut rune::Tx| match (bytes_for(k), s.term.handle.as_ref()) {
            (Some(bytes), Some(handle)) => {
                let _ = handle.send_input(&bytes);
                true
            }
            _ => false,
        })
        .child(body);
    crate::code_ui::frame(t, col().key("terminal-pane").w(width).h_full().min_w(0.0).child(head).child(hairline(t)).child(keyed))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::Mods;

    fn press(key: Key, cmd: bool) -> KeyEvent {
        KeyEvent { key, mods: Mods { cmd, ..Mods::default() } }
    }

    #[test]
    fn keys_become_the_bytes_a_shell_expects() {
        assert_eq!(bytes_for(&press(Key::Text("ls".into()), false)), Some(b"ls".to_vec()));
        assert_eq!(bytes_for(&press(Key::Enter, false)), Some(b"\r".to_vec()));
        assert_eq!(bytes_for(&press(Key::Backspace, false)), Some(vec![0x7f]));
        assert_eq!(bytes_for(&press(Key::Up, false)), Some(b"\x1b[A".to_vec()));
        // Ctrl+C and Ctrl+D reach the shell as control bytes, not as window shortcuts.
        assert_eq!(bytes_for(&press(Key::Command('c'), true)), Some(vec![3]));
        assert_eq!(bytes_for(&press(Key::Command('D'), true)), Some(vec![4]));
        // A chord with no control byte is left to the window.
        assert_eq!(bytes_for(&press(Key::Command(','), true)), None);
    }

    #[test]
    fn the_pane_fits_whole_cells_inside_its_padding() {
        let (cols, rows) = cells_for(640.0, 900.0);
        assert!(f32::from(cols) * CELL_W <= 640.0 - 18.0 - 2.0 * PAD);
        assert!(f32::from(rows) * CELL_H <= 900.0 - 16.0 - HEAD_H - 2.0 * PAD);
        assert_eq!(cells_for(50.0, 50.0), (10, 4));
    }

    #[test]
    fn the_sample_shows_a_prompt_and_a_failure() {
        let (_, grid) = sample(72, 16);
        let text: String = grid.cells.iter().map(|c| c.ch.as_str()).collect();
        assert!(text.contains("cargo test -p awui-api") && text.contains("FAILED"));
    }
}
