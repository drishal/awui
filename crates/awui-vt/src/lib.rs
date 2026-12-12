//! One native terminal screen and input encoder for awui's Rust clients.
//!
//! The engine is Ghostty's own VT core through `libghostty-vt` (the same pin Rune's pane uses), never a
//! line-based or escape-sniffing approximation: cursor addressing, erase/repaint, the alternate screen,
//! scrollback, wide graphemes and resize reflow are the emulator's state. This crate keeps the FFI types
//! behind a theme-neutral grid so a painter only sees cells and a cursor, and it turns logical keys into
//! the bytes the live terminal asked for (application-cursor mode, bracketed paste, DECBKM).
//!
//! One `Screen` owns one terminal and one effect handler. The handler stays installed for the screen's life:
//! this pin's callback unregistration is unsafe with its owned handler lifetime.
#![forbid(unsafe_code)]

use libghostty_vt::effect::OnPtyWrite;
use libghostty_vt::key::{Action, Encoder, Event, Key as GhosttyKey, Mods as GhosttyMods};
use libghostty_vt::mode::Mode;
use libghostty_vt::render::{CellIterator, RowIterator};
use libghostty_vt::terminal::ScrollViewport;
use libghostty_vt::{RenderState, Terminal};

/// Managed dimensions keep feed and snapshot work bounded for hostile output. These are the server's
/// own terminal limits, so a client never asks for a size the PTY route refuses.
pub const MIN_COLS: u16 = 10;
pub const MAX_COLS: u16 = 400;
pub const MIN_ROWS: u16 = 4;
pub const MAX_ROWS: u16 = 120;
/// Approximate retained rows; Ghostty prunes at page granularity. The cap is a memory bound, never a
/// transcript cutoff: recent rows and the live screen stay readable while ancient rows leave.
pub const SCROLLBACK_ROWS: usize = 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
/// An explicit SGR colour. `None` is the terminal default, which a painter fills from its theme.
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cursor {
    pub col: u16,
    pub row: u16,
    pub visible: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
/// One visible cell. A wide character's tail is an empty `ch`, so the grid stays column-addressable;
/// a painter concatenates cells and lets the terminal font advance the wide glyph across both columns.
pub struct Cell {
    pub ch: String,
    /// A wide glyph's continuation column. It owns no character and a painter must not draw it.
    pub spacer: bool,
    pub fg: Option<Rgb>,
    pub bg: Option<Rgb>,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub inverse: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Grid {
    pub cols: u16,
    pub rows: u16,
    pub cells: Vec<Cell>,
    pub cursor: Cursor,
}

impl Grid {
    pub fn cell(&self, row: u16, col: u16) -> Option<&Cell> {
        if row >= self.rows || col >= self.cols { return None; }
        self.cells.get(usize::from(row) * usize::from(self.cols) + usize::from(col))
    }

    /// A row's text in reading order, wide tails skipped, trailing blanks dropped.
    pub fn row_text(&self, row: u16) -> String {
        if row >= self.rows { return String::new(); }
        let start = usize::from(row) * usize::from(self.cols);
        let mut text = String::new();
        for cell in &self.cells[start..start + usize::from(self.cols)] {
            if cell.spacer { continue; }
            // An empty narrow cell is a real blank column; only a wide glyph's continuation is skipped.
            if cell.ch.is_empty() { text.push(' '); } else { text.push_str(&cell.ch); }
        }
        text.trim_end().to_string()
    }
}

/// A logical key with no crossterm or Ghostty type in its shape. The client maps its own key event
/// to this, then asks for the bytes, so tests can state the exact protocol without a terminal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction { Up, Down, Left, Right }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Input {
    Enter,
    Tab,
    BackTab,
    Backspace,
    Delete,
    Insert,
    Escape,
    Arrow(Direction),
    Home,
    End,
    PageUp,
    PageDown,
    /// Plain text, exactly as typed. Control characters belong in `Ctrl`.
    Char(char),
    /// A control chord such as Ctrl+C (0x03) or Ctrl+[ (0x1b).
    Ctrl(char),
    /// Alt/Meta plus text, the legacy ESC-prefixed form.
    Alt(char),
}

impl Input {
    /// The bytes the running program expects, or `None` for a chord no terminal protocol defines.
    /// `screen` supplies the live modes (application cursor, DECBKM, Kitty keyboard); without one the
    /// legacy xterm encoding applies, which is what a plain shell answers.
    pub fn bytes(self, screen: Option<&Screen>) -> Option<Vec<u8>> {
        match self {
            Input::Char(ch) if !ch.is_control() => {
                // Plain text stays literal even under the Kitty protocol: a program receives what was typed.
                let mut out = String::new();
                out.push(ch);
                Some(out.into_bytes())
            }
            Input::Ctrl(ch) => control_bytes(ch).or_else(|| encode_special(screen, key_for_control(ch)?, GhosttyMods::CTRL, None)),
            Input::Alt(ch) => {
                if ch.is_control() { return None; }
                let mut out = vec![0x1b];
                let mut text = String::new();
                text.push(ch);
                out.extend_from_slice(text.as_bytes());
                Some(out)
            }
            other => {
                let (key, mods, text) = other.special()?;
                encode_special(screen, key, mods, text)
            }
        }
    }

    fn special(self) -> Option<(GhosttyKey, GhosttyMods, Option<&'static str>)> {
        let mut shift = GhosttyMods::empty();
        shift.set(GhosttyMods::SHIFT, true);
        Some(match self {
            Input::Enter => (GhosttyKey::Enter, GhosttyMods::empty(), None),
            Input::Tab => (GhosttyKey::Tab, GhosttyMods::empty(), None),
            Input::BackTab => (GhosttyKey::Tab, shift, None),
            Input::Backspace => (GhosttyKey::Backspace, GhosttyMods::empty(), None),
            Input::Delete => (GhosttyKey::Delete, GhosttyMods::empty(), None),
            Input::Insert => (GhosttyKey::Insert, GhosttyMods::empty(), None),
            Input::Escape => (GhosttyKey::Escape, GhosttyMods::empty(), None),
            Input::Arrow(Direction::Up) => (GhosttyKey::ArrowUp, GhosttyMods::empty(), None),
            Input::Arrow(Direction::Down) => (GhosttyKey::ArrowDown, GhosttyMods::empty(), None),
            Input::Arrow(Direction::Left) => (GhosttyKey::ArrowLeft, GhosttyMods::empty(), None),
            Input::Arrow(Direction::Right) => (GhosttyKey::ArrowRight, GhosttyMods::empty(), None),
            Input::Home => (GhosttyKey::Home, GhosttyMods::empty(), None),
            Input::End => (GhosttyKey::End, GhosttyMods::empty(), None),
            Input::PageUp => (GhosttyKey::PageUp, GhosttyMods::empty(), None),
            Input::PageDown => (GhosttyKey::PageDown, GhosttyMods::empty(), None),
            _ => return None,
        })
    }
}

/// The legacy control bytes every line discipline understands, before the engine's mode-aware encoder.
fn control_bytes(ch: char) -> Option<Vec<u8>> {
    let byte = match ch.to_ascii_lowercase() {
        'a'..='z' => ch.to_ascii_lowercase() as u8 & 0x1f,
        '[' => 0x1b,
        '\\' => 0x1c,
        ']' => 0x1d,
        '^' => 0x1e,
        '_' => 0x1f,
        ' ' | '@' => 0x00,
        '?' => 0x7f,
        _ => return None,
    };
    Some(vec![byte])
}

/// The physical key a control chord is reported as, so the engine sees a real key and its modifiers.
fn key_for_control(ch: char) -> Option<GhosttyKey> {
    let ch = ch.to_ascii_lowercase();
    Some(match ch {
        'a' => GhosttyKey::A, 'b' => GhosttyKey::B, 'c' => GhosttyKey::C, 'd' => GhosttyKey::D,
        'e' => GhosttyKey::E, 'f' => GhosttyKey::F, 'g' => GhosttyKey::G, 'h' => GhosttyKey::H,
        'i' => GhosttyKey::I, 'j' => GhosttyKey::J, 'k' => GhosttyKey::K, 'l' => GhosttyKey::L,
        'm' => GhosttyKey::M, 'n' => GhosttyKey::N, 'o' => GhosttyKey::O, 'p' => GhosttyKey::P,
        'q' => GhosttyKey::Q, 'r' => GhosttyKey::R, 's' => GhosttyKey::S, 't' => GhosttyKey::T,
        'u' => GhosttyKey::U, 'v' => GhosttyKey::V, 'w' => GhosttyKey::W, 'x' => GhosttyKey::X,
        'y' => GhosttyKey::Y, 'z' => GhosttyKey::Z,
        '[' => GhosttyKey::BracketLeft, '\\' => GhosttyKey::Backslash, ']' => GhosttyKey::BracketRight,
        '^' => GhosttyKey::Digit6, '_' => GhosttyKey::Minus, ' ' | '@' => GhosttyKey::Space,
        _ => return None,
    })
}

fn encode_special(screen: Option<&Screen>, key: GhosttyKey, mods: GhosttyMods, text: Option<&str>) -> Option<Vec<u8>> {
    let mut encoder = Encoder::new().ok()?;
    let mut event = Event::new().ok()?;
    event.set_action(Action::Press).set_key(key).set_mods(mods);
    event.set_utf8(text.map(str::to_string));
    let mut bytes = Vec::with_capacity(16);
    if let Some(screen) = screen {
        // A program can change keyboard modes in any output chunk; read them at each key like Ghostty does.
        encoder.set_options_from_terminal(screen.terminal());
    }
    encoder.encode_to_vec(&event, &mut bytes).ok()?;
    Some(bytes)
}

/// Keep the native effect installed: this pin clears its userdata and owned handler in the wrong order.
#[derive(Default)]
struct PtyReplies {
    bytes: Vec<u8>,
    accept: bool,
}

impl OnPtyWrite for PtyReplies {
    fn on_pty_write<'t>(&mut self, _terminal: &'t Terminal<'_>, data: &'t [u8]) {
        // Discard replay replies here instead of unregistering the native callback.
        if self.accept { self.bytes.extend_from_slice(data); }
    }
}

pub struct Screen {
    core: Terminal<'static>,
    cols: u16,
    rows: u16,
}

impl Screen {
    pub fn new(cols: u16, rows: u16) -> Result<Self, String> {
        if !(MIN_COLS..=MAX_COLS).contains(&cols) || !(MIN_ROWS..=MAX_ROWS).contains(&rows) {
            return Err(format!("terminal grid must be {MIN_COLS}-{MAX_COLS} columns and {MIN_ROWS}-{MAX_ROWS} rows"));
        }
        let mut core = Terminal::new(cols, rows).map_err(|error| error.to_string())?;
        // The byte limit must not undercut the row limit: None restores Ghostty's small default, not unlimited history.
        core.set_scrollback_max_lines(Some(SCROLLBACK_ROWS)).and_then(|core| core.set_scrollback_max_bytes(Some(usize::MAX))).map_err(|error| error.to_string())?;
        core.register_effects(PtyReplies::default()).map_err(|error| error.to_string())?.with_on_pty_write().map_err(|error| error.to_string())?;
        Ok(Self { core, cols, rows })
    }

    /// The live terminal view a key encoder reads cursor-key, DECBKM and Kitty modes from.
    pub(crate) fn terminal(&self) -> &Terminal<'static> { &self.core }

    pub fn cols(&self) -> u16 { self.cols }
    pub fn rows(&self) -> u16 { self.rows }

    /// The alternate screen is active (vim, less, htop). Leaving it restores the primary screen and its scrollback.
    pub fn alternate(&self) -> bool {
        self.core.mode(Mode::ALT_SCREEN_SAVE).unwrap_or(false) || self.core.mode(Mode::ALT_SCREEN).unwrap_or(false)
    }

    /// One server chunk. Escape sequences spanning events are Ghostty's parser state. A replay chunk
    /// is intentionally reply-free; use `feed_replay` for it.
    pub fn feed(&mut self, bytes: impl AsRef<[u8]>) {
        self.write(bytes.as_ref(), false);
    }

    /// The answers a live program asked for (CPR and friends). Replay must discard these, never type
    /// old queries into a shell.
    pub fn feed_live(&mut self, bytes: impl AsRef<[u8]>) -> Vec<u8> {
        self.write(bytes.as_ref(), true)
    }

    fn write(&mut self, bytes: &[u8], live: bool) -> Vec<u8> {
        let replies = self.core.effect_handler_mut::<PtyReplies>().expect("Screen installs its reply handler at creation");
        replies.accept = live;
        replies.bytes.clear();
        self.core.vt_write(bytes);
        let replies = self.core.effect_handler_mut::<PtyReplies>().expect("Screen installs its reply handler at creation");
        let bytes = std::mem::take(&mut replies.bytes);
        if live { bytes } else { Vec::new() }
    }

    /// A reconnect starts the screen over. A fresh emulator also prevents a half-finished old escape
    /// sequence from consuming the replay.
    pub fn feed_replay(&mut self, bytes: impl AsRef<[u8]>) {
        if let Ok(fresh) = Self::new(self.cols, self.rows) { self.core = fresh.core; }
        self.feed(bytes);
    }

    pub fn resize(&mut self, cols: u16, rows: u16) -> Result<(), String> {
        if !(MIN_COLS..=MAX_COLS).contains(&cols) || !(MIN_ROWS..=MAX_ROWS).contains(&rows) {
            return Err(format!("terminal grid must be {MIN_COLS}-{MAX_COLS} columns and {MIN_ROWS}-{MAX_ROWS} rows"));
        }
        // Pixel dimensions describe one nominal cell. They do not impose a drawing dependency; the
        // encoder maps pointer positions through the same pitch a painter uses.
        self.core.resize(cols, rows, 8, 18).map_err(|error| error.to_string())?;
        (self.cols, self.rows) = (cols, rows);
        Ok(())
    }

    /// Move the viewport through the scrollback by `rows` (negative is back into history). Ghostty clamps.
    pub fn scroll(&mut self, rows: isize) {
        if rows != 0 { let _ = self.core.scroll_viewport(ScrollViewport::Delta(rows)); }
    }

    /// Return to the live screen, as typing into a shell does.
    pub fn scroll_to_bottom(&mut self) {
        let _ = self.core.scroll_viewport(ScrollViewport::Bottom);
    }

    pub fn scrolled_back(&self) -> bool {
        !self.core.viewport_active().unwrap_or(true)
    }

    /// Bracketed-paste bytes when the program asked for them, CR newlines otherwise; the encoder strips
    /// bytes that could end the paste early or run a command.
    pub fn paste_bytes(&self, text: &str) -> Vec<u8> {
        let bracketed = self.core.mode(Mode::BRACKETED_PASTE).unwrap_or(false);
        let mut data = text.as_bytes().to_vec();
        let mut buf = vec![0u8; data.len() * 2 + 16];
        match libghostty_vt::paste::encode(&mut data, bracketed, &mut buf) {
            Ok(n) => { buf.truncate(n); buf }
            Err(_) => Vec::new(),
        }
    }

    /// Flat row-major cells: `cells[row * cols + col]`. The cursor is the viewport's live cursor.
    pub fn snapshot(&mut self) -> Grid {
        // Snapshot has no error channel; rendering an invalid FFI state would be a bug, not terminal output.
        let mut render_state = RenderState::new().expect("create terminal render state");
        let snapshot = render_state.update(&self.core).expect("update terminal render state");
        let mut rows = RowIterator::new().expect("create terminal row iterator");
        let mut cell_iterator = CellIterator::new().expect("create terminal cell iterator");
        let cursor = snapshot.cursor_viewport().expect("read terminal cursor");
        let cursor = cursor.map_or(Cursor::default(), |cursor| Cursor {
            col: cursor.x,
            row: cursor.y,
            visible: snapshot.cursor_visible().expect("read terminal cursor visibility"),
        });
        let mut cells = Vec::with_capacity(usize::from(self.cols) * usize::from(self.rows));
        let mut row_iterator = rows.update(&snapshot).expect("iterate terminal rows");
        while let Some(row) = row_iterator.next() {
            let mut iteration = cell_iterator.update(row).expect("iterate terminal cells");
            while let Some(cell) = iteration.next() {
                let style = cell.style().expect("read terminal cell style");
                let mut ch = String::new();
                cell.graphemes_utf8(&mut ch).expect("read terminal cell grapheme");
                let wide = cell.raw_cell().expect("read terminal cell").wide().expect("read terminal cell width");
                cells.push(Cell {
                    ch,
                    spacer: matches!(wide, libghostty_vt::screen::CellWide::SpacerTail | libghostty_vt::screen::CellWide::SpacerHead),
                    // Ghostty resolves palette indices but leaves an implicit default as None for the theme.
                    fg: cell.fg_color().expect("read terminal cell foreground").map(|color| Rgb { r: color.r, g: color.g, b: color.b }),
                    bg: cell.bg_color().expect("read terminal cell background").map(|color| Rgb { r: color.r, g: color.g, b: color.b }),
                    bold: style.bold,
                    italic: style.italic,
                    underline: !matches!(style.underline, libghostty_vt::style::Underline::None),
                    inverse: style.inverse,
                });
            }
        }
        Grid { cols: self.cols, rows: self.rows, cells, cursor }
    }
}

/// The text between two cells of a grid, inclusive, in reading order: whole rows between the ends, each
/// row's trailing blanks dropped and rows joined by newlines, as a terminal copies a selection.
pub fn selected_text(grid: &Grid, a: (u16, u16), b: (u16, u16)) -> String {
    let ((r0, c0), (r1, c1)) = if (a.0, a.1) <= (b.0, b.1) { (a, b) } else { (b, a) };
    let cols = grid.cols;
    let mut lines = Vec::new();
    for r in r0..=r1.min(grid.rows.saturating_sub(1)) {
        let (from, to) = (if r == r0 { c0 } else { 0 }, if r == r1 { c1 } else { cols.saturating_sub(1) });
        // A wide glyph's tail is empty: skipping it copies the glyph once, while a genuine blank
        // cell (Ghostty reports it as a space) still keeps its column.
        let line: String = (from..=to.min(cols.saturating_sub(1)))
            .filter_map(|c| grid.cell(r, c))
            .map(|cell| if cell.spacer { "" } else if cell.ch.is_empty() { " " } else { cell.ch.as_str() })
            .collect();
        lines.push(line.trim_end().to_string());
    }
    lines.join("\n")
}

/// The characters that make up a word for a double-click selection.
pub fn is_word_char(ch: char) -> bool {
    ch.is_alphanumeric() || matches!(ch, '_' | '-' | '.' | '/' | '~' | ':' | '@')
}

/// The run of word characters containing `col` in `row`, inclusive at both ends.
pub fn word_bounds(grid: &Grid, row: u16, col: u16) -> (u16, u16) {
    // A wide glyph's tail has no character of its own. Resolve it to the glyph that owns it, so a
    // word or a double-click never stops between the two columns of one character.
    let at = |c: u16| -> Option<char> {
        let mut c = c;
        loop {
            let cell = grid.cell(row, c)?;
            if !cell.spacer { return Some(if cell.ch.is_empty() { ' ' } else { cell.ch.chars().next().unwrap_or(' ') }); }
            if c == 0 { return Some(' '); }
            c -= 1;
        }
    };
    let clamp = |c: u16| c.min(grid.cols.saturating_sub(1));
    let col = clamp(col);
    let word = at(col).is_some_and(is_word_char);
    let (mut from, mut to) = (col, col);
    if word {
        while from > 0 && at(from - 1).is_some_and(is_word_char) { from -= 1; }
        while to + 1 < grid.cols && at(to + 1).is_some_and(is_word_char) { to += 1; }
    }
    (from, to)
}

#[cfg(test)]
mod tests;
