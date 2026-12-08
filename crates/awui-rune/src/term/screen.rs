//! The non-drawing half of a terminal: Ghostty's VT engine translated into plain, theme-neutral cells.
//! Standalone libghostty types stay behind this seam; a Rune painter supplies its own colour defaults.
//! Keep one terminal and one effect handler: this pin's callback unregistration is unsafe with its owned handler lifetime.
use libghostty_vt::{RenderState, Terminal, effect::OnPtyWrite, render::{CellIterator, RowIterator}, style::Underline, mode::Mode, terminal::ScrollViewport};

/// Managed dimensions also keep feed and snapshot work bounded for hostile output.
pub const MIN_COLS: u16 = 10;
pub const MAX_COLS: u16 = 400;
pub const MIN_ROWS: u16 = 4;
pub const MAX_ROWS: u16 = 120;
/// The same approximate retained-row limit as the web terminal; Ghostty prunes at page granularity.
const SCROLLBACK_ROWS: usize = 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
/// An explicit SGR color. `None` means the terminal default, so a painter substitutes its theme.
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cursor {
    pub col: u16,
    pub row: u16,
    pub visible: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
/// One visible cell. A wide-tail spacer has an empty `ch`, keeping the grid column-addressable.
pub struct Cell {
    pub ch: String,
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

    /// Input encoding reads the same terminal state as output rendering; no second emulator invents keyboard modes.
    pub(crate) fn terminal(&self) -> &Terminal<'static> { &self.core }

    /// Feed one arbitrary server chunk. Escape sequences spanning events are Ghostty's parser state.
    pub fn feed(&mut self, bytes: impl AsRef<[u8]>) {
        // Replay is intentionally reply-free: old queries must never reach a live shell.
        self.write(bytes.as_ref(), false);
    }

    /// The answers a live program asked for. Replay must discard these, never type old queries into a shell.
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

    /// Reconnect before drawing replay. Both paths discard the replayed queries' terminal replies.
    pub fn feed_replay(&mut self, bytes: impl AsRef<[u8]>) {
        // A new emulator prevents a half-finished old escape sequence from consuming the replay.
        if let Ok(fresh) = Self::new(self.cols, self.rows) { self.core = fresh.core; }
        self.feed(bytes);
    }

    pub fn resize(&mut self, cols: u16, rows: u16) -> Result<(), String> {
        if !(MIN_COLS..=MAX_COLS).contains(&cols) || !(MIN_ROWS..=MAX_ROWS).contains(&rows) {
            return Err(format!("terminal grid must be {MIN_COLS}-{MAX_COLS} columns and {MIN_ROWS}-{MAX_ROWS} rows"));
        }
        // Pixel dimensions describe one nominal cell. They do not impose a Rune drawing dependency.
        self.core.resize(cols, rows, 8, 18).map_err(|error| error.to_string())?;
        (self.cols, self.rows) = (cols, rows);
        Ok(())
    }

    /// Move the viewport through the scrollback by `rows` (negative is back into history). Ghostty clamps at both ends.
    pub fn scroll(&mut self, rows: isize) {
        if rows != 0 {
            let _ = self.core.scroll_viewport(ScrollViewport::Delta(rows));
        }
    }

    /// Return the viewport to the live screen, as typing into a shell does.
    pub fn scroll_to_bottom(&mut self) {
        let _ = self.core.scroll_viewport(ScrollViewport::Bottom);
    }

    /// The viewport shows history rather than the live screen.
    pub fn scrolled_back(&self) -> bool {
        !self.core.viewport_active().unwrap_or(true)
    }

    /// Clipboard text as the bytes a paste sends: wrapped when the program asked for bracketed paste, newlines as carriage
    /// returns otherwise, with the bytes that could end a bracketed paste early or run a command stripped by Ghostty's encoder.
    pub fn paste_bytes(&self, text: &str) -> Vec<u8> {
        let bracketed = self.core.mode(Mode::BRACKETED_PASTE).unwrap_or(false);
        let mut data = text.as_bytes().to_vec();
        let mut buf = vec![0u8; data.len() * 2 + 16];
        match libghostty_vt::paste::encode(&mut data, bracketed, &mut buf) {
            Ok(n) => {
                buf.truncate(n);
                buf
            }
            Err(_) => Vec::new(),
        }
    }

    /// Flat row-major cells: `cells[row * cols + col]`. Underline is deliberately a boolean here;
    /// a painter can draw a themed line without importing Ghostty's underline type.
    pub fn snapshot(&mut self) -> Grid {
        // Snapshot has no error channel; rendering an invalid FFI state would be a bug, not a terminal-output condition.
        let mut render_state = RenderState::new().expect("create terminal render state");
        let snapshot = render_state.update(&self.core).expect("update terminal render state");
        let mut rows = RowIterator::new().expect("create terminal row iterator");
        let mut cell_iterator = CellIterator::new().expect("create terminal cell iterator");
        let cursor = snapshot.cursor_viewport().expect("read terminal cursor");
        let cursor = cursor.map_or(Cursor { col: 0, row: 0, visible: false }, |cursor| Cursor {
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
                cells.push(Cell {
                    ch,
                    // Ghostty resolves palette indices but leaves an implicit default as None for the theme to fill.
                    fg: cell.fg_color().expect("read terminal cell foreground").map(|color| Rgb { r: color.r, g: color.g, b: color.b }),
                    bg: cell.bg_color().expect("read terminal cell background").map(|color| Rgb { r: color.r, g: color.g, b: color.b }),
                    bold: style.bold,
                    italic: style.italic,
                    underline: style.underline != Underline::None,
                    inverse: style.inverse,
                });
            }
        }
        Grid { cols: self.cols, rows: self.rows, cells, cursor }
    }
}

/// The text between two cells of a grid, inclusive, in reading order: whole rows between the ends, each row's trailing blanks
/// dropped and rows joined by newlines, as a terminal copies a selection.
pub fn selected_text(grid: &Grid, a: (u16, u16), b: (u16, u16)) -> String {
    let ((r0, c0), (r1, c1)) = if (a.0, a.1) <= (b.0, b.1) { (a, b) } else { (b, a) };
    let cols = grid.cols;
    let mut lines = Vec::new();
    for r in r0..=r1.min(grid.rows.saturating_sub(1)) {
        let (from, to) = (if r == r0 { c0 } else { 0 }, if r == r1 { c1 } else { cols.saturating_sub(1) });
        let line: String = (from..=to.min(cols.saturating_sub(1)))
            .filter_map(|c| grid.cells.get(usize::from(r) * usize::from(cols) + usize::from(c)))
            .map(|cell| if cell.ch.is_empty() { " " } else { cell.ch.as_str() })
            .collect();
        lines.push(line.trim_end().to_string());
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn text(screen: &mut Screen, row: u16) -> String {
        let grid = screen.snapshot();
        grid.cells[usize::from(row) * usize::from(grid.cols)..usize::from(row + 1) * usize::from(grid.cols)].iter().map(|cell| if cell.ch.is_empty() { " " } else { cell.ch.as_str() }).collect::<String>().trim_end().to_string()
    }

    #[test]
    fn sgr_colors_default_to_theme_and_explicit_rgb_survives() {
        let mut screen = Screen::new(40, 8).unwrap();
        screen.feed(b"default \x1b[38;2;1;2;3;48;5;196mRGB\x1b[0;1;3;4;7m styled");
        let grid = screen.snapshot();
        assert_eq!(grid.cells[0].ch, "d");
        assert_eq!(grid.cells[0].fg, None);
        assert_eq!(grid.cells[0].bg, None);
        let cell = &grid.cells[8];
        assert_eq!(cell.ch, "R");
        assert_eq!(cell.fg, Some(Rgb { r: 1, g: 2, b: 3 }));
        assert_eq!(cell.bg, Some(Rgb { r: 255, g: 0, b: 0 }));
        let styled = grid.cells.iter().find(|cell| cell.ch == "s").unwrap();
        assert!(styled.bold && styled.italic && styled.underline && styled.inverse);
    }

    #[test]
    fn cursor_motion_and_crlf_put_text_on_the_expected_rows() {
        let mut screen = Screen::new(40, 8).unwrap();
        screen.feed(b"first\r\nsecond\x1b[3;10Hcursor");
        assert_eq!(text(&mut screen, 0), "first");
        assert_eq!(text(&mut screen, 1), "second");
        assert_eq!(text(&mut screen, 2), "         cursor");
        let grid = screen.snapshot();
        assert_eq!((grid.cursor.col, grid.cursor.row), (15, 2));
    }

    #[test]
    fn a_mebibyte_of_plain_cat_output_is_bounded_and_fast() {
        let mut screen = Screen::new(80, 24).unwrap();
        let mut bytes = Vec::with_capacity(1024 * 1024 + 80);
        for line in 0..13_108_u32 {
            let mut row = format!("{line:06} ").into_bytes();
            row.extend(std::iter::repeat_n(b'x', 71));
            row.extend_from_slice(b"\r\n");
            bytes.extend_from_slice(&row);
        }
        bytes.truncate(1024 * 1024);
        assert_eq!(bytes.len(), 1024 * 1024);
        // Exactly one mebibyte: newline-bearing, labelled output, not a repeated-screen-only case.
        let start = std::time::Instant::now();
        for chunk in bytes.chunks(64 * 1024) { screen.feed(chunk); }
        let grid = screen.snapshot();
        assert!(start.elapsed() < Duration::from_secs(1), "1 MiB VT feed and snapshot took {:?}", start.elapsed());
        eprintln!("1 MiB libghostty feed and grid snapshot: {:?}", start.elapsed());
        assert_eq!(grid.cells.len(), usize::from(grid.cols) * usize::from(grid.rows));
        assert_eq!(text(&mut screen, 23), "013107 xxxxxxxxx");
    }

    #[test]
    fn resize_reflows_a_soft_wrapped_line() {
        let mut screen = Screen::new(12, 8).unwrap();
        screen.feed(b"1234567890abcdefghij");
        assert_eq!(text(&mut screen, 0), "1234567890ab");
        screen.resize(20, 8).unwrap();
        assert_eq!(text(&mut screen, 0), "1234567890abcdefghij");
    }

    #[test]
    fn a_selection_reads_in_order_across_rows_and_drops_trailing_blanks() {
        let mut screen = Screen::new(20, 6).unwrap();
        screen.feed(b"alpha beta\r\ngamma\r\ndelta epsilon");
        let grid = screen.snapshot();
        assert_eq!(selected_text(&grid, (0, 6), (0, 9)), "beta");
        // Backwards drags read the same way, and whole middle rows come with no trailing blanks.
        assert_eq!(selected_text(&grid, (2, 4), (0, 6)), "beta\ngamma\ndelta");
    }

    #[test]
    fn scrollback_moves_the_viewport_and_typing_position_returns() {
        let mut screen = Screen::new(20, 4).unwrap();
        for i in 0..30 {
            screen.feed(format!("line {i}\r\n"));
        }
        assert!(!screen.scrolled_back());
        screen.scroll(-5);
        assert!(screen.scrolled_back());
        assert_ne!(text(&mut screen, 0), "line 27");
        screen.scroll_to_bottom();
        assert!(!screen.scrolled_back());
    }

    #[test]
    fn paste_is_bracketed_only_when_asked() {
        let mut screen = Screen::new(20, 4).unwrap();
        assert_eq!(screen.paste_bytes("a\nb"), b"a\rb".to_vec());
        screen.feed(b"\x1b[?2004h");
        let bytes = screen.paste_bytes("a\nb");
        assert!(bytes.starts_with(b"\x1b[200~") && bytes.ends_with(b"\x1b[201~"), "{bytes:?}");
    }

    #[test]
    fn replay_resets_and_drops_terminal_replies() {
        let mut screen = Screen::new(40, 8).unwrap();
        let answers = screen.feed_live(b"\x1b[6n");
        assert!(!answers.is_empty());
        screen.feed_replay(b"\x1b[6n");
        assert!(screen.feed_live(b"").is_empty(), "replay must not answer a query again");
        assert_eq!(screen.snapshot().cursor.row, 0);
        assert!(Screen::new(9, 4).is_err());
        assert!(screen.resize(401, 24).is_err());
    }
}
