//! The non-drawing half of a terminal: Ghostty's VT core translated into plain, theme-neutral cells.
//! OpenCode's UI and color types stay behind this seam; a Rune painter supplies its own defaults.
//! VtCore keeps bounded scrollback (1024 rows approximately), rather than retaining the whole stream.
use terminal::{TerminalTheme, UnderlineKind, VtCore};

/// Managed dimensions also keep feed and snapshot work bounded for hostile output.
pub const MIN_COLS: u16 = 10;
pub const MAX_COLS: u16 = 400;
pub const MIN_ROWS: u16 = 4;
pub const MAX_ROWS: u16 = 120;
/// The same order as the web terminal's retained output; VtCore bounds it by row-size bytes.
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

pub struct Screen {
    core: VtCore,
    defaults: (Rgb, Rgb),
}

impl Screen {
    pub fn new(cols: u16, rows: u16) -> Result<Self, String> {
        if !(MIN_COLS..=MAX_COLS).contains(&cols) || !(MIN_ROWS..=MAX_ROWS).contains(&rows) {
            return Err(format!("terminal grid must be {MIN_COLS}-{MAX_COLS} columns and {MIN_ROWS}-{MAX_ROWS} rows"));
        }
        // These placeholders are converted to None below; the painter never inherits OpenCode colors.
        let core = VtCore::new(cols, rows, SCROLLBACK_ROWS, TerminalTheme::opencode_dark())?;
        Ok(Self { core, defaults: (Rgb { r: 0xd4, g: 0xd4, b: 0xd4 }, Rgb { r: 0x19, g: 0x15, b: 0x15 }) })
    }

    /// Feed one arbitrary server chunk. Escape sequences spanning events are VtCore's parser state.
    pub fn feed(&mut self, bytes: impl AsRef<[u8]>) {
        self.core.feed(bytes.as_ref());
        // `feed` is intentionally reply-free: replayed queries must never reach a live shell.
        let _ = self.core.take_pty_writes();
    }

    /// The answers a live program asked for. Replay must discard these, never type old queries into a shell.
    pub fn feed_live(&mut self, bytes: impl AsRef<[u8]>) -> Vec<u8> {
        self.core.feed(bytes.as_ref());
        self.core.take_pty_writes()
    }

    /// Reconnect before drawing replay. Both paths discard the replayed queries' terminal replies.
    pub fn feed_replay(&mut self, bytes: impl AsRef<[u8]>) {
        // A new emulator prevents a half-finished old escape sequence from consuming the replay.
        if let Ok(fresh) = Self::new(self.snapshot().cols, self.snapshot().rows) { self.core = fresh.core; }
        self.feed(bytes);
    }

    pub fn resize(&mut self, cols: u16, rows: u16) -> Result<(), String> {
        if !(MIN_COLS..=MAX_COLS).contains(&cols) || !(MIN_ROWS..=MAX_ROWS).contains(&rows) {
            return Err(format!("terminal grid must be {MIN_COLS}-{MAX_COLS} columns and {MIN_ROWS}-{MAX_ROWS} rows"));
        }
        // Pixel dimensions describe one nominal cell. They do not impose a Rune drawing dependency.
        self.core.resize(cols, rows, 8, 18);
        Ok(())
    }

    /// Flat row-major cells: `cells[row * cols + col]`. Underline is deliberately a boolean here;
    /// a painter can draw a themed line without importing Ghostty or OpenCode's underline types.
    pub fn snapshot(&mut self) -> Grid {
        let snapshot = self.core.snapshot();
        let mut cells = Vec::with_capacity(snapshot.screen_rows.iter().map(|row| row.cells.len()).sum());
        for row in &snapshot.screen_rows {
            for cell in &row.cells {
                let flags = cell.flags;
                cells.push(Cell {
                    ch: cell.grapheme.to_string(),
                    fg: (cell.fg.r != self.defaults.0.r || cell.fg.g != self.defaults.0.g || cell.fg.b != self.defaults.0.b).then_some(Rgb { r: cell.fg.r, g: cell.fg.g, b: cell.fg.b }),
                    bg: cell.bg.map(|bg| (bg.r, bg.g, bg.b)).filter(|&(r, g, b)| (r, g, b) != (self.defaults.1.r, self.defaults.1.g, self.defaults.1.b)).map(|(r, g, b)| Rgb { r, g, b }),
                    bold: flags.contains(terminal::CellFlags::BOLD),
                    italic: flags.contains(terminal::CellFlags::ITALIC),
                    underline: cell.underline != UnderlineKind::None,
                    inverse: flags.contains(terminal::CellFlags::INVERSE),
                });
            }
        }
        Grid {
            cols: snapshot.cols,
            rows: snapshot.rows,
            cells,
            cursor: Cursor { col: snapshot.cursor.col, row: snapshot.cursor.row, visible: snapshot.cursor.visible },
        }
    }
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
        assert_eq!(cell.bg, Some(terminal::Rgb::new(255, 0, 0)).map(|color| Rgb { r: color.r, g: color.g, b: color.b }));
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
        eprintln!("1 MiB VtCore feed and grid snapshot: {:?}", start.elapsed());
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
