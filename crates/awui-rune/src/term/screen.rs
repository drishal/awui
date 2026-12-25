//! The non-drawing half of a terminal: Ghostty's VT engine translated into plain, theme-neutral cells.
//! Standalone libghostty types stay behind this seam; a Rune painter supplies its own colour defaults.
//! Keep one terminal and one effect handler: this pin's callback unregistration is unsafe with its owned handler lifetime.
use std::rc::Rc;

use libghostty_vt::{RenderState, Terminal, effect::OnPtyWrite, mode::Mode, mouse, render::{CellIterator, Dirty, RowId, RowIterator}, screen::CellWide, style::StyleColor, terminal::ScrollViewport};
pub use libghostty_vt::{style::Underline, terminal::CursorStyle};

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
    pub style: CursorStyle,
}

#[derive(Clone, Debug, PartialEq, Eq)]
/// One visible cell. An empty `ch` is a blank the program never wrote, or a `spacer`; both keep their column.
pub struct Cell {
    pub ch: String,
    pub fg: Option<Rgb>,
    pub bg: Option<Rgb>,
    pub bold: bool,
    pub italic: bool,
    pub faint: bool,
    pub invisible: bool,
    pub strike: bool,
    pub overline: bool,
    pub underline: Underline,
    /// The underline's own colour (SGR 58); `None` follows the text.
    pub underline_color: Option<Rgb>,
    pub inverse: bool,
    /// The character here takes this column and the next one, which is its `spacer`.
    pub wide: bool,
    /// The second column of a wide character, or the hole left at a row's end when one did not fit there.
    pub spacer: bool,
    /// Part of an OSC 8 link; `Screen::link_at` reads where it goes.
    pub linked: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub cells: Vec<Cell>,
    /// The terminal ran out of columns here, so the next row continues this line.
    pub wraps: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Grid {
    pub cols: u16,
    pub rows: u16,
    /// One per row. An unchanged row is the same `Rc` as in the snapshot before, so a painter can keep what it drew.
    pub lines: Vec<Rc<Line>>,
    pub cursor: Cursor,
}

impl Grid {
    pub fn cell(&self, row: u16, col: u16) -> Option<&Cell> {
        self.lines.get(usize::from(row))?.cells.get(usize::from(col))
    }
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
    /// One mouse encoder for the screen's life. Synced to the live modes on every report, it
    /// remembers the last motion cell between events, which is what makes one-cell motion
    /// deduplication work the way xterm and Ghostty report it.
    encoder: mouse::Encoder<'static>,
    /// Kept between snapshots: Ghostty marks in it which rows changed since the last one.
    render: RenderState<'static>,
    lines: Vec<(RowId, Rc<Line>)>,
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
        let encoder = mouse::Encoder::new().map_err(|error| error.to_string())?;
        let render = RenderState::new().map_err(|error| error.to_string())?;
        Ok(Self { core, cols, rows, encoder, render, lines: Vec::new() })
    }

    /// Input encoding reads the same terminal state as output rendering; no second emulator invents keyboard modes.
    pub(crate) fn terminal(&self) -> &Terminal<'static> { &self.core }

    /// The grid's current size in cells, as last set by `new`/`resize`: the guard a fit must compare
    /// against, since a cached target elsewhere can drift from the grid actually drawn.
    pub fn size(&self) -> (u16, u16) { (self.cols, self.rows) }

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

    /// A reconnect before drawing its replay: the screen starts over, and the replayed queries get no answers
    /// (the shell already had them). The first connection is not a reconnect: its replay is the output from before
    /// the stream opened, whose startup queries still need their answers, so it keeps this screen and lives through
    /// `feed`. A fresh emulator here also stops a half-finished old escape sequence from consuming the replay.
    pub fn reset_for_reconnect(&mut self) {
        if let Ok(fresh) = Self::new(self.cols, self.rows) {
            *self = fresh;
        }
    }

    /// A focus report (CSI I / CSI O) for a program that turned mode 1004 on, and nothing when it did not.
    pub fn focus_report(&mut self, gained: bool) -> Vec<u8> {
        if !self.core.mode(Mode::FOCUS_EVENT).unwrap_or(false) {
            return Vec::new();
        }
        let event = if gained { libghostty_vt::focus::Event::Gained } else { libghostty_vt::focus::Event::Lost };
        let mut buf = [0u8; 16];
        match event.encode(&mut buf) {
            Ok(n) => buf[..n].to_vec(),
            Err(_) => Vec::new(),
        }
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


    /// The nominal cell size in pixels the encoder maps pointer positions with, for a screen that
    /// has not been told its drawn pitch.
    pub const CELL_PIXELS: (u32, u32) = (7, 17);


    /// A mouse event as the bytes the running program asked for, or `None` when it has not
    /// enabled a mouse mode (or the event encodes to nothing, as a move outside one does).
    /// Positions are surface pixels; the encoder maps them through the cell size to the
    /// protocol's coordinates. Ghostty deduplicates motion that stays in one cell, which is
    /// what xterm-style programs expect.
    pub fn report_mouse(&mut self, action: mouse::Action, button: Option<mouse::Button>, mods: libghostty_vt::key::Mods, x: f32, y: f32) -> Option<Vec<u8>> {
        self.report_mouse_at(action, button, mods, x, y, Self::CELL_PIXELS)
    }

    /// `report_mouse` with the pitch the pane actually draws: the encoder converts surface pixels to the
    /// protocol's cell coordinates through it, so a fractional scale's whole-device-pixel cell keeps the
    /// reported column on the cell under the pointer.
    pub fn report_mouse_at(&mut self, action: mouse::Action, button: Option<mouse::Button>, mods: libghostty_vt::key::Mods, x: f32, y: f32, cell: (u32, u32)) -> Option<Vec<u8>> {
        // The program has mouse reporting off: the pane keeps its local selection and scrolling.
        let any_mode = self.core.mode(Mode::X10_MOUSE).unwrap_or(false)
            || self.core.mode(Mode::NORMAL_MOUSE).unwrap_or(false)
            || self.core.mode(Mode::BUTTON_MOUSE).unwrap_or(false)
            || self.core.mode(Mode::ANY_MOUSE).unwrap_or(false);
        if !any_mode {
            return None;
        }
        let (cols, rows) = (u32::from(self.cols), u32::from(self.rows));
        let mut event = mouse::Event::new().ok()?;
        event
            .set_action(action)
            .set_button(button)
            .set_mods(mods)
            .set_position(mouse::Position { x, y });
        // The encoder borrow is last: the fields above are read first, so the disjoint
        // field borrows never overlap.
        let encoder = &mut self.encoder;
        encoder
            .set_options_from_terminal(&self.core)
            .set_size(mouse::EncoderSize {
                screen_width: cols * cell.0,
                screen_height: rows * cell.1,
                cell_width: cell.0,
                cell_height: cell.1,
                padding_top: 0,
                padding_bottom: 0,
                padding_right: 0,
                padding_left: 0,
            })
            .ok()?
            // Motion in the same cell is skipped, as xterm and Ghostty report it.
            .set_track_last_cell(true)
            .set_any_button_pressed(button.is_some());
        let mut bytes = Vec::with_capacity(16);
        encoder.encode_to_vec(&event, &mut bytes).ok()?;
        (!bytes.is_empty()).then_some(bytes)
    }

    /// Whether the running program reads the mouse itself (any mouse mode is on).
    pub fn takes_mouse(&self) -> bool {
        self.core.is_mouse_tracking().unwrap_or(false)
    }

    /// The screen as rows of cells. Only the rows Ghostty marks as changed are read again; a row that only moved
    /// (scrolling marks every row) is recognised by its id and handed back as it was.
    pub fn snapshot(&mut self) -> Grid {
        // Snapshot has no error channel; rendering an invalid FFI state would be a bug, not a terminal-output condition.
        let snapshot = self.render.update(&self.core).expect("update terminal render state");
        let mut rows = RowIterator::new().expect("create terminal row iterator");
        let mut cell_iterator = CellIterator::new().expect("create terminal cell iterator");
        let place = snapshot.cursor_viewport().expect("read terminal cursor");
        let cursor = Cursor {
            col: place.as_ref().map_or(0, |at| at.x),
            row: place.as_ref().map_or(0, |at| at.y),
            visible: place.is_some() && snapshot.cursor_visible().expect("read terminal cursor visibility"),
            style: snapshot.cursor_visual_style().unwrap_or(CursorStyle::Block),
        };
        let all = snapshot.dirty().expect("read terminal dirty state") == Dirty::Full;
        let palette = snapshot.colors().expect("read terminal colors").palette;
        let mut lines: Vec<(RowId, Rc<Line>)> = Vec::with_capacity(usize::from(self.rows));
        let mut row_iterator = rows.update(&snapshot).expect("iterate terminal rows");
        while let Some(row) = row_iterator.next() {
            let id = row.id().expect("read terminal row id");
            if !all && !row.dirty().expect("read terminal row dirty state") {
                if let Some(kept) = self.lines.get(lines.len()).filter(|(old, _)| *old == id) {
                    lines.push(kept.clone());
                    continue;
                }
            }
            let mut cells = Vec::with_capacity(usize::from(self.cols));
            let mut iteration = cell_iterator.update(row).expect("iterate terminal cells");
            while let Some(cell) = iteration.next() {
                let style = cell.style().expect("read terminal cell style");
                let raw = cell.raw_cell().expect("read terminal cell");
                let wide = raw.wide().expect("read terminal cell width");
                let mut ch = String::new();
                cell.graphemes_utf8(&mut ch).expect("read terminal cell grapheme");
                cells.push(Cell {
                    ch,
                    // Ghostty resolves palette indices but leaves an implicit default as None for the theme to fill.
                    fg: cell.fg_color().expect("read terminal cell foreground").map(rgb),
                    bg: cell.bg_color().expect("read terminal cell background").map(rgb),
                    bold: style.bold,
                    italic: style.italic,
                    faint: style.faint,
                    invisible: style.invisible,
                    strike: style.strikethrough,
                    overline: style.overline,
                    underline: style.underline,
                    underline_color: match style.underline_color {
                        StyleColor::None => None,
                        StyleColor::Palette(index) => Some(rgb(palette[usize::from(index.0)])),
                        StyleColor::Rgb(color) => Some(rgb(color)),
                    },
                    inverse: style.inverse,
                    wide: wide == CellWide::Wide,
                    spacer: matches!(wide, CellWide::SpacerTail | CellWide::SpacerHead),
                    linked: raw.has_hyperlink().unwrap_or(false),
                });
            }
            let line = Line { cells, wraps: row.raw_row().and_then(|raw| raw.is_wrapped()).unwrap_or(false) };
            let kept = self.lines.iter().find(|(old, kept)| *old == id && **kept == line).map(|(_, kept)| kept.clone());
            lines.push((id, kept.unwrap_or_else(|| Rc::new(line))));
        }
        snapshot.clean().expect("consume terminal dirty state");
        self.lines = lines;
        Grid { cols: self.cols, rows: self.rows, lines: self.lines.iter().map(|(_, line)| line.clone()).collect(), cursor }
    }
}

fn rgb(color: libghostty_vt::color::Rgb) -> Rgb {
    Rgb { r: color.r, g: color.g, b: color.b }
}

/// The text between two cells of a grid, inclusive, in reading order, as a terminal copies a selection: each line's trailing
/// blanks dropped and lines joined by newlines. A line the screen wrapped comes back whole, with no newline where it wrapped.
pub fn selected_text(grid: &Grid, a: (u16, u16), b: (u16, u16)) -> String {
    let ((r0, c0), (r1, c1)) = if (a.0, a.1) <= (b.0, b.1) { (a, b) } else { (b, a) };
    let cols = grid.cols;
    let mut text = String::new();
    for r in r0..=r1.min(grid.rows.saturating_sub(1)) {
        let (from, to) = (if r == r0 { c0 } else { 0 }, if r == r1 { c1 } else { cols.saturating_sub(1) });
        for cell in (from..=to.min(cols.saturating_sub(1))).filter_map(|c| grid.cell(r, c)).filter(|cell| !cell.spacer) {
            text.push_str(if cell.ch.is_empty() { " " } else { &cell.ch });
        }
        if r < r1 && grid.lines.get(usize::from(r)).is_some_and(|line| line.wraps) {
            continue;
        }
        text.truncate(text.trim_end_matches(' ').len());
        if r < r1 {
            text.push('\n');
        }
    }
    text
}

/// The characters that make up a word for a double-click selection: alphanumerics plus the
/// punctuation a path, URL or option carries.
pub fn is_word_char(ch: char) -> bool {
    ch.is_alphanumeric() || matches!(ch, '_' | '-' | '.' | '/' | '~' | ':' | '@')
}

/// The run of word characters containing `col` in `row`, inclusive at both ends: a word to
/// its left ends there, a word to its right begins there, and a cell inside a space run is a
/// one-cell word. A wide character's second column counts as that character.
pub fn word_bounds(grid: &Grid, row: u16, col: u16) -> (u16, u16) {
    let at = |c: u16| -> Option<char> {
        let cell = grid.cell(row, c)?;
        let owner = if cell.spacer && c > 0 { grid.cell(row, c - 1)? } else { cell };
        Some(owner.ch.chars().next().unwrap_or(' '))
    };
    let clamp = |c: u16| c.min(grid.cols.saturating_sub(1));
    let col = clamp(col);
    let word = at(col).is_some_and(is_word_char);
    let (mut from, mut to) = (col, col);
    if word {
        while from > 0 && at(from - 1).is_some_and(is_word_char) {
            from -= 1;
        }
        while to + 1 < grid.cols && at(to + 1).is_some_and(is_word_char) {
            to += 1;
        }
    }
    (from, to)
}

#[cfg(test)]
mod tests {
    use super::*;
    use libghostty_vt::key::Mods as GhosttyMods;
    use std::time::Duration;

    fn text(screen: &mut Screen, row: u16) -> String {
        let grid = screen.snapshot();
        grid.lines[usize::from(row)].cells.iter().map(|cell| if cell.ch.is_empty() { " " } else { cell.ch.as_str() }).collect::<String>().trim_end().to_string()
    }

    #[test]
    fn sgr_colors_default_to_theme_and_explicit_rgb_survives() {
        let mut screen = Screen::new(40, 8).unwrap();
        screen.feed(b"default \x1b[38;2;1;2;3;48;5;196mRGB\x1b[0;1;3;4;7m styled");
        let grid = screen.snapshot();
        assert_eq!(grid.lines[0].cells[0].ch, "d");
        assert_eq!(grid.lines[0].cells[0].fg, None);
        assert_eq!(grid.lines[0].cells[0].bg, None);
        let cell = &grid.lines[0].cells[8];
        assert_eq!(cell.ch, "R");
        assert_eq!(cell.fg, Some(Rgb { r: 1, g: 2, b: 3 }));
        assert_eq!(cell.bg, Some(Rgb { r: 255, g: 0, b: 0 }));
        let styled = grid.lines[0].cells.iter().find(|cell| cell.ch == "s").unwrap();
        assert!(styled.bold && styled.italic && styled.underline == Underline::Single && styled.inverse);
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
        assert_eq!(grid.lines.iter().map(|line| line.cells.len()).sum::<usize>(), usize::from(grid.cols) * usize::from(grid.rows));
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
        screen.reset_for_reconnect();
        screen.feed(b"\x1b[6n");
        assert!(screen.feed_live(b"").is_empty(), "replay must not answer a query again");
        assert_eq!(screen.snapshot().cursor.row, 0);
        assert!(Screen::new(9, 4).is_err());
        assert!(screen.resize(401, 24).is_err());
    }

    fn grid_of(screen: &mut Screen) -> Grid {
        screen.snapshot()
    }

    #[test]
    fn a_word_spans_word_characters_and_stops_at_spaces_and_punct() {
        let mut screen = Screen::new(40, 8).unwrap();
        screen.feed(b"cargo test src/term/mod.rs done~x@y:a-b");
        let grid = grid_of(&mut screen);
        // Find a cell by its character within one row, so a repeated character elsewhere on
        // the row never names the wrong cell.
        let col_in = |row: u16, needle: char, skip: usize| -> u16 {
            grid.lines[usize::from(row)].cells
                .iter()
                .enumerate()
                .filter(|(_, cell)| cell.ch.chars().next() == Some(needle))
                .nth(skip)
                .map(|(c, _)| c as u16)
                .unwrap()
        };
        let row = 0u16;
        // "cargo" stays within letters; the space before "test" ends it.
        assert_eq!(word_bounds(&grid, row, col_in(row, 'c', 0)), (0, 4));
        // "test" is its own word.
        assert_eq!(word_bounds(&grid, row, col_in(row, 't', 0)), (6, 9));
        // A path with slashes, dots and a hyphen is one word.
        assert_eq!(word_bounds(&grid, row, col_in(row, 's', 1)), (11, 25));
        // Tilde, at-sign, colon and hyphen are word characters too: the whole done~x@y:a-b
        // Tilde, at-sign, colon and hyphen are word characters too: the whole done~x@y:a-b
        // run is one word ('~' names it, the only one on the row).
        assert_eq!(word_bounds(&grid, row, col_in(row, '~', 0)), (27, 38));
        // A space run is a one-cell word.
        let (from, to) = word_bounds(&grid, row, 10);
        assert_eq!(from, to);
    }

    #[test]
    fn sgr_mouse_press_release_and_wheel_encode_for_a_known_cell() {
        let mut screen = Screen::new(20, 4).unwrap();
        // No mouse mode yet: the pane keeps its local selection and scrolling.
        assert_eq!(screen.report_mouse(mouse::Action::Press, Some(mouse::Button::Left), GhosttyMods::empty(), 0.0, 0.0), None);
        screen.feed(b"\x1b[?1000;1006h");
        // A left press in the second cell of the first row (x 7..14, y 0..17): the encoder
        // maps the surface position through the 7x17 cell to cell 1,1 in SGR.
        let bytes = screen.report_mouse(mouse::Action::Press, Some(mouse::Button::Left), GhosttyMods::empty(), 7.5, 8.0).unwrap();
        assert_eq!(bytes, b"\x1b[<0;2;1M");
        // A release without a button identity encodes as button 3, with `m`.
        let bytes = screen.report_mouse(mouse::Action::Release, None, GhosttyMods::empty(), 7.5, 8.0).unwrap();
        assert_eq!(bytes, b"\x1b[<3;2;1m");
        // A release carrying its button keeps the button's code (SGR only).
        let bytes = screen.report_mouse(mouse::Action::Release, Some(mouse::Button::Left), GhosttyMods::empty(), 7.5, 8.0).unwrap();
        assert_eq!(bytes, b"\x1b[<0;2;1m");
        // A wheel-down press is button 65 (0 + 64 + 1).
        let bytes = screen.report_mouse(mouse::Action::Press, Some(mouse::Button::Five), GhosttyMods::empty(), 7.5, 8.0).unwrap();
        assert_eq!(bytes, b"\x1b[<65;2;1M");
        // Button-event tracking (1002) reports motion with a button held; normal (1000)
        // reports only presses and releases.
        screen.feed(b"\x1b[?1002h");
        let bytes = screen.report_mouse(mouse::Action::Motion, Some(mouse::Button::Left), GhosttyMods::empty(), 15.0, 8.0).unwrap();
        assert_eq!(bytes, b"\x1b[<32;3;1M");
        let bytes = screen.report_mouse(mouse::Action::Press, Some(mouse::Button::Left), GhosttyMods::CTRL, 7.5, 8.0).unwrap();
        assert_eq!(bytes, b"\x1b[<16;2;1M");
        // Turning the mode off stops the reports again.
        screen.feed(b"\x1b[?1000;1006l");
        assert_eq!(screen.report_mouse(mouse::Action::Press, Some(mouse::Button::Left), GhosttyMods::empty(), 7.5, 8.0), None);
    }

    #[test]
    fn x10_mouse_mode_reports_without_sgr() {
        let mut screen = Screen::new(20, 4).unwrap();
        // X10 alone (no 1006): the legacy encoding, the cell bytes one-indexed from 32.
        screen.feed(b"\x1b[?9h");
        let bytes = screen.report_mouse(mouse::Action::Press, Some(mouse::Button::Left), GhosttyMods::empty(), 7.5, 8.0).unwrap();
        assert_eq!(bytes, vec![0x1b, b'[', b'M', 32, 32 + 2, 33]);
    }

    #[test]
    fn every_text_style_reaches_the_cells() {
        let mut screen = Screen::new(40, 8).unwrap();
        screen.feed("\x1b[2mf\x1b[0;8mi\x1b[0;9ms\x1b[0;53mo\x1b[0;4:3;58;2;9;8;7mc\x1b[0;4:2;58;5;196md\x1b[0m漢".as_bytes());
        let grid = screen.snapshot();
        let at = |col| grid.cell(0, col).unwrap();
        assert!(at(0).faint && at(1).invisible && at(2).strike && at(3).overline);
        assert_eq!((at(4).underline, at(4).underline_color), (Underline::Curly, Some(Rgb { r: 9, g: 8, b: 7 })));
        assert_eq!((at(5).underline, at(5).underline_color), (Underline::Double, Some(Rgb { r: 255, g: 0, b: 0 })));
        assert!(at(6).wide && !at(6).spacer && at(7).spacer && !at(8).spacer);
    }

    #[test]
    fn unchanged_rows_are_handed_back_even_after_they_scroll() {
        let mut screen = Screen::new(20, 4).unwrap();
        screen.feed(b"one\r\ntwo\r\nthree\r\n");
        let before = screen.snapshot();
        screen.feed(b"typed");
        let typed = screen.snapshot();
        assert!((0..3).all(|r| Rc::ptr_eq(&before.lines[r], &typed.lines[r])), "typing on the last row leaves the others alone");
        assert!(!Rc::ptr_eq(&before.lines[3], &typed.lines[3]));
        screen.feed(b"\r\n");
        let scrolled = screen.snapshot();
        assert!((0..3).all(|r| Rc::ptr_eq(&typed.lines[r + 1], &scrolled.lines[r])), "a scroll moves rows without rebuilding them");
        // A row written over is read again, and a new emulator shares nothing with the old one.
        screen.feed(b"\x1b[1;1HTWO");
        assert_eq!(text(&mut screen, 0), "TWO");
        screen.reset_for_reconnect();
        assert_eq!(text(&mut screen, 0), "");
    }

    #[test]
    fn copying_keeps_wrapped_lines_whole_and_wide_characters_single() {
        let mut screen = Screen::new(10, 6).unwrap();
        screen.feed("0123456789abc\r\n漢字 ok\r\na\tb".as_bytes());
        let grid = screen.snapshot();
        assert_eq!(selected_text(&grid, (0, 0), (3, 9)), "0123456789abc\n漢字 ok\na       b");
        assert_eq!(word_bounds(&grid, 2, 1), (0, 3), "either column of a wide character selects the word");
    }
}
