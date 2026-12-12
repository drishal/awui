//! The screen's contract: exact cells and cursor after the sequences a full-screen program emits,
//! alternate-screen preservation, scrollback bounds, wide graphemes, resize reflow, and the bytes a
//! key produces under the live modes. These run against the real Ghostty engine, never a parser stand-in.
use super::*;
use std::time::Duration;

fn fresh(cols: u16, rows: u16) -> Screen { Screen::new(cols, rows).expect("screen") }
fn text(screen: &mut Screen, row: u16) -> String { screen.snapshot().row_text(row) }
fn cell(screen: &mut Screen, row: u16, col: u16) -> String { screen.snapshot().cell(row, col).map(|cell| cell.ch.clone()).unwrap_or_default() }

#[test]
fn clear_repaint_leaves_only_the_last_paint() {
    let mut screen = fresh(40, 8);
    screen.feed("first\r\nsecond");
    assert_eq!(text(&mut screen, 0), "first");
    // The full-screen program clears, homes, and paints again: the old rows must be gone, not appended.
    screen.feed("\x1b[2J\x1b[Hlast");
    assert_eq!(text(&mut screen, 0), "last");
    for row in 1..8 { assert_eq!(text(&mut screen, row), "", "row {row} kept old paint"); }
    let grid = screen.snapshot();
    assert_eq!((grid.cursor.col, grid.cursor.row), (4, 0));
}

#[test]
fn nested_cursor_addressing_places_each_fragment_exactly() {
    let mut screen = fresh(24, 12);
    // A full-screen fixture as it arrives from a repaint: clear, then nested absolute moves, line
    // erases and overwrites that a line-based reader would flatten into the wrong order.
    screen.feed("\x1b[2J\x1b[1;1Htitle\x1b[2;3Halpha\x1b[10;5Hfooter\x1b[3;7H  beta\x1b[1;1H\x1b[2Knew title\x1b[4;1Hline text\x1b[4;5H\x1b[Krest");
    assert_eq!(text(&mut screen, 0), "new title");
    assert_eq!(text(&mut screen, 1), "  alpha");
    assert_eq!(text(&mut screen, 2), "        beta");
    assert_eq!(text(&mut screen, 3), "linerest");
    assert_eq!(text(&mut screen, 9), "    footer");
    let grid = screen.snapshot();
    // The last write was "rest" at row 3 from column 4.
    assert_eq!((grid.cursor.col, grid.cursor.row), (8, 3));
}

#[test]
fn alternate_screen_restores_the_primary_top_row_and_its_scrollback() {
    let mut screen = fresh(20, 4);
    for i in 0..30 { screen.feed(format!("line {i}\r\n")); }
    let live_top = text(&mut screen, 0);
    assert!(live_top.starts_with("line 2"), "{live_top}");
    // Enter the alternate screen, clear it, and paint a frame as vim does.
    screen.feed("\x1b[?1049h\x1b[2J\x1b[1;1HALT TOP\x1b[2;1HALT BODY");
    assert!(screen.alternate());
    assert_eq!(text(&mut screen, 0), "ALT TOP");
    assert_eq!(text(&mut screen, 1), "ALT BODY");
    // Leaving restores the primary screen exactly, top row included.
    screen.feed("\x1b[?1049l");
    assert!(!screen.alternate());
    assert_eq!(text(&mut screen, 0), live_top);
    // The primary scrollback is still there: the earliest visible rows were older than the live top.
    screen.scroll(-3);
    assert!(screen.scrolled_back());
    let older = text(&mut screen, 0);
    assert_ne!(older, live_top);
    assert!(older.starts_with("line "), "{older}");
    screen.scroll_to_bottom();
    assert!(!screen.scrolled_back());
}

#[test]
fn cursor_and_a_selected_row_are_exact_cells() {
    let mut screen = fresh(30, 8);
    screen.feed("top row\r\nsecond row");
    let grid = screen.snapshot();
    assert_eq!((grid.cursor.col, grid.cursor.row, grid.cursor.visible), (10, 1, true));
    assert_eq!(selected_text(&grid, (0, 0), (0, 2)), "top");
    assert_eq!(selected_text(&grid, (0, 4), (1, 5)), "row\nsecond");
    // A backwards drag reads in reading order, and whole middle rows come with no trailing blanks.
    assert_eq!(selected_text(&grid, (1, 5), (0, 4)), "row\nsecond");
}

#[test]
fn arrows_and_backspace_emit_the_live_modes_bytes() {
    assert_eq!(Input::Arrow(Direction::Up).bytes(None), Some(b"\x1b[A".to_vec()));
    assert_eq!(Input::Arrow(Direction::Down).bytes(None), Some(b"\x1b[B".to_vec()));
    assert_eq!(Input::Arrow(Direction::Right).bytes(None), Some(b"\x1b[C".to_vec()));
    assert_eq!(Input::Arrow(Direction::Left).bytes(None), Some(b"\x1b[D".to_vec()));
    assert_eq!(Input::Backspace.bytes(None), Some(vec![0x7f]));
    assert_eq!(Input::Enter.bytes(None), Some(b"\r".to_vec()));
    assert_eq!(Input::Ctrl('c').bytes(None), Some(vec![0x03]));
    assert_eq!(Input::Ctrl('[').bytes(None), Some(vec![0x1b]));
    assert_eq!(Input::Ctrl(' ').bytes(None), Some(vec![0x00]));
    assert_eq!(Input::Alt('x').bytes(None), Some(b"\x1bx".to_vec()));
    assert_eq!(Input::Char('x').bytes(None), Some(b"x".to_vec()));
    assert_eq!(Input::Char('漢').bytes(None), Some("漢".as_bytes().to_vec()));
    // A program that asked for application cursor keys receives SS3 arrows.
    let mut screen = fresh(20, 4);
    screen.feed("\x1b[?1h");
    assert_eq!(Input::Arrow(Direction::Up).bytes(Some(&screen)), Some(b"\x1bOA".to_vec()));
    // DECBKM makes Backspace send 0x08, the mode-aware answer a shell expects.
    let mut screen = fresh(20, 4);
    screen.feed("\x1b[?67h");
    assert_eq!(Input::Backspace.bytes(Some(&screen)), Some(vec![0x08]));
}

#[test]
fn cjk_and_emoji_keep_exact_cell_boundaries() {
    let mut screen = fresh(24, 6);
    screen.feed("ab漢字cd🙂e");
    // Every wide glyph owns its first cell and leaves an empty tail: no column drifts.
    assert_eq!(cell(&mut screen, 0, 0), "a");
    assert_eq!(cell(&mut screen, 0, 1), "b");
    assert_eq!(cell(&mut screen, 0, 2), "漢");
    assert_eq!(cell(&mut screen, 0, 3), "");
    assert_eq!(cell(&mut screen, 0, 4), "字");
    assert_eq!(cell(&mut screen, 0, 5), "");
    assert_eq!(cell(&mut screen, 0, 6), "c");
    assert_eq!(cell(&mut screen, 0, 7), "d");
    assert_eq!(cell(&mut screen, 0, 8), "🙂");
    assert_eq!(cell(&mut screen, 0, 9), "");
    assert_eq!(cell(&mut screen, 0, 10), "e");
    assert_eq!(screen.snapshot().cursor.col, 11);
    // A selection over the wide run copies the glyphs, never the tails or a broken half.
    let grid = screen.snapshot();
    assert_eq!(selected_text(&grid, (0, 2), (0, 5)), "漢字");
    assert_eq!(grid.row_text(0), "ab漢字cd🙂e");
    // A combining mark stays one grapheme cell.
    let mut combining = fresh(20, 4);
    combining.feed("e\u{301}x");
    assert_eq!(cell(&mut combining, 0, 0), "e\u{301}");
    assert_eq!(cell(&mut combining, 0, 1), "x");
}

#[test]
fn resize_reflows_a_soft_wrap_and_the_grid_keeps_its_bounds() {
    let mut screen = fresh(12, 8);
    screen.feed("1234567890abcdefghij");
    assert_eq!(text(&mut screen, 0), "1234567890ab");
    screen.resize(20, 8).expect("grow");
    assert_eq!(text(&mut screen, 0), "1234567890abcdefghij");
    screen.resize(MAX_COLS, MAX_ROWS).expect("the server's largest grid");
    assert_eq!((screen.cols(), screen.rows()), (MAX_COLS, MAX_ROWS));
    assert!(screen.resize(MAX_COLS + 1, 24).is_err());
    assert!(screen.resize(80, MAX_ROWS + 1).is_err());
}

#[test]
fn a_flood_keeps_a_bounded_screen_and_recent_rows() {
    let mut screen = fresh(30, 10);
    // More labelled rows than the scrollback cap: the oldest leave, the newest stay, and the live
    // screen never grows into an unbounded transcript.
    for i in 0..(SCROLLBACK_ROWS + 500) { screen.feed(format!("row-{i:05}\r\n")); }
    let grid = screen.snapshot();
    assert_eq!(grid.cells.len(), usize::from(grid.cols) * usize::from(grid.rows));
    let newest = (0..10).map(|row| text(&mut screen, row)).find(|row| row.contains("row-01523")).unwrap_or_default();
    assert!(newest.contains("row-01523"), "{newest}");
    screen.scroll(-(SCROLLBACK_ROWS as isize + 500));
    let oldest = text(&mut screen, 0);
    assert!(oldest.starts_with("row-"), "{oldest}");
    assert!(!oldest.contains("row-00000"), "the oldest rows must have left: {oldest}");
}

#[test]
fn paste_is_bracketed_only_when_asked_and_replay_is_reply_free() {
    let mut screen = fresh(20, 4);
    assert_eq!(screen.paste_bytes("a\nb"), b"a\rb".to_vec());
    screen.feed("\x1b[?2004h");
    let bytes = screen.paste_bytes("a\nb");
    assert!(bytes.starts_with(b"\x1b[200~") && bytes.ends_with(b"\x1b[201~"), "{bytes:?}");
    // Live output may ask for a cursor report; replay must not answer it into a running shell.
    let answers = screen.feed_live(b"\x1b[6n");
    assert!(!answers.is_empty());
    screen.feed_replay(b"\x1b[6n");
    assert!(screen.feed_live(b"").is_empty());
    assert_eq!(screen.snapshot().cursor.row, 0);
    assert!(Screen::new(9, 4).is_err());
    assert!(screen.resize(401, 24).is_err());
    assert!(screen.resize(80, 3).is_err());
}

#[test]
fn sgr_colours_stay_explicit_and_defaults_stay_absent() {
    let mut screen = fresh(40, 8);
    screen.feed(b"default \x1b[38;2;1;2;3;48;5;196mRGB\x1b[0;1;3;4;7m styled");
    let grid = screen.snapshot();
    assert_eq!(grid.cells[0].fg, None);
    assert_eq!(grid.cells[0].bg, None);
    let cell = grid.cells.iter().find(|cell| cell.ch == "R").expect("RGB cell");
    assert_eq!(cell.fg, Some(Rgb { r: 1, g: 2, b: 3 }));
    assert_eq!(cell.bg, Some(Rgb { r: 255, g: 0, b: 0 }));
    let styled = grid.cells.iter().find(|cell| cell.ch == "s").expect("styled cell");
    assert!(styled.bold && styled.italic && styled.underline && styled.inverse);
}

#[test]
fn a_mebibyte_of_plain_output_is_bounded_and_fast() {
    let mut screen = fresh(80, 24);
    let mut bytes = Vec::with_capacity(1024 * 1024 + 80);
    for line in 0..13_108_u32 {
        bytes.extend_from_slice(format!("{line:06} ").as_bytes());
        bytes.extend(std::iter::repeat_n(b'x', 71));
        bytes.extend_from_slice(b"\r\n");
    }
    bytes.truncate(1024 * 1024);
    let start = std::time::Instant::now();
    for chunk in bytes.chunks(64 * 1024) { screen.feed(chunk); }
    let grid = screen.snapshot();
    assert!(start.elapsed() < Duration::from_secs(1), "1 MiB VT feed and snapshot took {:?}", start.elapsed());
    assert_eq!(grid.cells.len(), usize::from(grid.cols) * usize::from(grid.rows));
    assert!(text(&mut screen, 23).starts_with("013107 "));
}

#[test]
fn word_bounds_crosses_wide_cells_without_counting_a_tail_twice() {
    let mut screen = fresh(40, 8);
    screen.feed(b"cargo test \xe6\xbc\xa2\xe5\xad\x97 src/term/mod.rs done~x@y:a-b");
    let grid = screen.snapshot();
    let col = grid.cells.iter().position(|cell| cell.ch == "c").unwrap() as u16;
    assert_eq!(word_bounds(&grid, 0, col), (0, 4));
    // The path's slashes, dots and hyphen are one word: "src/term/mod.rs" from column 16 through 30.
    assert_eq!(word_bounds(&grid, 0, 20), (16, 30));
    // Both wide glyphs are one word with exact boundaries, tails included.
    let wide = grid.cells.iter().position(|cell| cell.ch == "漢").unwrap() as u16;
    assert_eq!(word_bounds(&grid, 0, wide), (11, 14));
    assert_eq!(word_bounds(&grid, 0, 12), (11, 14));
}
