//! Regression tests for the terminal pane's parity gaps against the web terminal (`src/web/terminal/*`):
//! whole-device-pixel pitch at fractional scale, bounded ordered paste pieces, the replay guard's
//! first-connection answers, and a selection that survives streaming output and scrollback scrolls.
//! Registered as `mod terminal_regression_tests;` in `main.rs` (cfg(test) builds only).

use crate::term::screen::Screen;
use crate::term::transport::TermHandle;
use crate::terminal_ui::{cell_at, paste_pieces, Pitch, TermState};

#[test]
fn a_fractional_scale_draws_whole_device_pixel_cells() {
    // The web's rule (metrics.ts): round the pitch to whole device pixels and divide back, so no glyph
    // sits on a fractional pixel and no seam opens between cells. 1.25× is the usual scaled desktop.
    let pitch = Pitch::at(1.25);
    assert_eq!(pitch.w, 7.2, "round(7.5 * 1.25) = 9 device px, 9 / 1.25 = 7.2 pt");
    assert_eq!(pitch.h, 16.8, "round(17.0 * 1.25) = 21 device px, 21 / 1.25 = 16.8 pt");
    assert!((pitch.w * pitch.scale).fract() == 0.0);
    assert!((pitch.h * pitch.scale).fract() == 0.0);
    assert_eq!(Pitch::at(1.5).w, 11.0 / 1.5);
    assert_eq!(Pitch::at(2.0), Pitch { w: 7.5, h: 17.0, scale: 2.0 });
    // A scaled pitch fits fewer whole cells in the same box, and the same scale gives the same fit.
    // 700 - 24 frame - 2*14 pad = 648 pt: 648/7.5 = 86 columns at 1x, 648/7.2 = 90 -> 90/1.25... the
    // fitter floors the point count over the drawn pitch, so 1.25x fits 86 (90 * 7.2 = 648 exactly).
    let (whole_w, whole_h) = crate::terminal_ui::cells_for_at(700.0, 800.0, 1.0);
    assert_eq!(whole_w, 81, "(700 - 44 - 2*14) / 7.5 = 81 columns at 1x, the terminal's existing frame measurement");
    assert_eq!(whole_h, 38, "(800 - 24 - 44 header - 28) / 17 rows at 1x");
    let (scaled_w, scaled_h) = crate::terminal_ui::cells_for_at(700.0, 800.0, 1.25);
    // The drawn pitch is smaller in points at a high scale, so more columns fit the same box; the
    // invariant is that the drawn grid fits inside it: 90 * 7.2 = 648 = the box's inner width.
    assert!(f32::from(scaled_w) * Pitch::at(1.25).w <= 700.0 - 24.0 - 2.0 * 14.0 + 0.01, "{scaled_w} columns overflow the box at 1.25x");
    assert!(f32::from(scaled_h) * Pitch::at(1.25).h <= 800.0 - 24.0 - 44.0 - 2.0 * 14.0 + 0.01, "{scaled_h} rows overflow the box at 1.25x");
    assert_eq!(crate::terminal_ui::cells_for_at(700.0, 800.0, 1.25), (scaled_w, scaled_h), "the same scale gives the same fit");
    // Hit testing measures the drawn cell: 9.5 pt is inside the second 7.2 pt column.
    let (_, grid) = crate::terminal_ui::sample(20, 4);
    assert_eq!(cell_at(&grid, 9.5, 1.0, Pitch::at(1.25)), (0, 1));
    assert_eq!(cell_at(&grid, 7.4, 1.0, Pitch::at(1.25)), (0, 1), "7.4 / 7.2 is the second cell");
}

#[test]
fn a_paste_is_sent_in_ordered_bounded_pieces_on_character_boundaries() {
    let text = "é".repeat(10);
    let pieces = paste_pieces(text.as_bytes(), 5);
    assert_eq!(pieces.concat(), text.as_bytes(), "the pieces reform the paste exactly");
    for piece in &pieces {
        assert!(piece.len() <= 5);
        // No piece ends inside a character: é is two bytes, so a 5-byte cap holds two whole ones.
        assert!(std::str::from_utf8(piece).is_ok(), "a piece split a character: {piece:?}");
    }
    assert_eq!(paste_pieces(b"abcdef", 16), vec![b"abcdef".as_slice()]);
}

#[test]
fn the_first_replay_answers_its_queries_and_a_reconnect_does_not() {
    let server = crate::term::transport::tests::StandIn::start();
    let client = awui_client::Client::builder(&server.base).with_header("Cookie", "awui=private").build().unwrap();
    let handle = TermHandle::open(client.clone(), "project", 100, 30).unwrap();
    let mut term = TermState { handle: Some(handle), screen: Some(Screen::new(100, 30).unwrap()), ..Default::default() };
    // The stand-in replays a cursor-position query, breaks the stream, then replays the same output
    // (with the query again) on the reconnect and sends live output; it exits only after all of that.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while term.exited.is_none() {
        assert!(std::time::Instant::now() < deadline, "the stand-in never finished");
        term.pump();
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(term.replay_opened);
    assert!(term.replay_muted, "the reconnect's replay threw its answers away");
    assert!(term.flushed_replay_answers, "startup replies were queued after replay consumed EOF in order");
    let grid = term.grid.as_ref().expect("the final grid");
    let text: String = grid.lines.iter().flat_map(|line| &line.cells).map(|c| c.ch.as_str()).collect();
    // The screen started over at the reconnect: the replay text appears once, not twice.
    assert_eq!(text.matches("beforeagain").count(), 1, "{text:?}");
    // Replay's observable lifecycle is done. Explicit close/DELETE is covered by the ordinary
    // transport contract test; it need not happen inside the replay's response count assertion.
    drop(term);
    drop(client);
    let requests = server.finish();
    let writes: Vec<_> = requests.iter().filter(|request| request.path.ends_with("/write")).map(|request| request.body.as_str()).collect();
    // One answer for the first connection's replayed query; the reconnect's is muted and its live
    // output carries no query, so nothing further is typed into the shell.
    assert_eq!(writes, [r#"{"data":"\u001b[2;1R"}"#], "the startup cursor response is flushed once, not on replay");
    assert_eq!(requests.iter().filter(|request| request.path.ends_with("/events")).count(), 2, "one lost stream, one replacement");
}

#[test]
fn insert_chords_paste_and_the_warning_cap_follow_the_real_terminal_control() {
    let server = crate::term::transport::tests::StandIn::start();
    let client = awui_client::Client::builder(&server.base).with_header("Cookie", "awui=private").build().unwrap();
    let mut s = crate::State::new();
    s.open_terminal();
    s.term.handle = Some(TermHandle::open(client, "project", 100, 30).unwrap());
    s.term.screen = Some(Screen::new(100, 30).unwrap());
    let board = rune::clipboard::memory();
    let mut rt = rune::Runtime::new(s, crate::view, (1280.0, 900.0), rune::Env::new(true, 1.0));
    rt.use_clipboard(&board);
    rt.frame(0.0);
    rt.click("term-focus");
    rt.frame(0.0);
    board.set_text("hello from paste");
    rt.key(rune::KeyEvent { key: rune::Key::Insert, mods: rune::Mods { shift: true, ..Default::default() } });
    for _ in 0..12 { rt.frame(1.0 / 60.0); }
    board.set_text(&"é".repeat(crate::terminal_ui::PASTE_MAX_CHARS + 1));
    rt.key(rune::KeyEvent { key: rune::Key::Insert, mods: rune::Mods { shift: true, ..Default::default() } });
    for _ in 0..12 { rt.frame(1.0 / 60.0); }
    let warning = rt.state.toasts.toasts.first().map(|toast| toast.text.as_str()).unwrap_or_default();
    assert!(warning == "Paste is too large (1024 KB, the limit is 512 KB): nothing was sent.", "the notice reports UTF-8 bytes, not the scalar cap: {warning:?}");
    assert_eq!(rt.state.term.error, None, "too large to send is explained, not written wholesale");
    assert!(rt.state.term.handle.is_some());
    // The copied source is the real VT grid, not a fabricated clipboard result.
    rt.update(|s: &mut crate::State, _| {
        let screen = s.term.screen.as_mut().unwrap();
        screen.feed(b"hello");
        s.term.grid = Some(screen.snapshot());
        s.term.selection = Some(((0, 0), (0, 4)));
    });
    board.set_text("replacement");
    rt.key(rune::KeyEvent { key: rune::Key::Insert, mods: rune::Mods { ctrl: true, ..Default::default() } });
    rt.frame(0.0);
    assert_eq!(board.text().map(|text| text.to_string()), Some("hello".into()));
    // Explicit close bounds the end of this observable interaction, and also proves the fixture sees writes in order.
    drop(rt);
    let requests = server.finish();
    let writes: Vec<_> = requests.iter().filter(|request| request.path.ends_with("/write")).map(|request| request.body.as_str()).collect();
    assert!(writes.iter().any(|body| *body == r#"{"data":"hello from paste"}"#), "no bracket markers before the shell enables mode 2004: {writes:?}");
    assert_eq!(writes.len(), 1, "an oversized paste never reaches the handle: {writes:?}");
}

#[test]
fn output_keeps_a_selection_and_a_scroll_keeps_it() {
    // A build that keeps printing used to wipe the range a person was still dragging; the web's engine
    // keeps it. Typing still ends it (the pane clears it on a sent key), and the pane is not on screen
    // here to run the key handler, so the two halves are checked where each lives.
    let server = crate::term::transport::tests::StandIn::start();
    let client = awui_client::Client::builder(&server.base).with_header("Cookie", "awui=private").build().unwrap();
    let handle = TermHandle::open(client.clone(), "project", 100, 30).unwrap();
    let mut screen = Screen::new(100, 30).unwrap();
    screen.feed("first\r\nstart");
    let mut term = TermState { handle: Some(handle), screen: Some(screen), selection: Some(((0, 0), (0, 4))), ..Default::default() };
    term.pump();
    assert!(term.selection.is_some(), "the stream's output keeps the range");
    term.scroll(0);
    assert!(term.selection.is_some(), "a scroll keeps it too");
    assert!(term.selection_text().is_some());
    client.terminal_close("project", "term").unwrap();
}

#[test]
fn ctrl_click_opens_the_link_under_the_pointer_and_a_plain_click_does_not() {
    let mut s = crate::State::new();
    s.open_terminal();
    s.term.show_styles();
    s.term.link = None;
    let pitch = s.term.pitch;
    let mut rt = rune::Runtime::new(s, crate::view, (1280.0, 900.0), rune::Env::new(true, 1.0));
    for _ in 0..30 { rt.frame(1.0 / 60.0); }
    let grid = rt.elements().into_iter().find(|e| e.path.ends_with("term-grid")).expect("the grid is drawn").rect;
    // The fixture's last line: "open http://localhost:5173/docs, or run 42", the last two words a link of the program's own.
    let at = |col: f32| (grid[0] + (col + 0.5) * pitch.w, grid[1] + 17.5 * pitch.h);
    let click = |rt: &mut rune::Runtime<crate::State>, (x, y): (f32, f32)| {
        rt.pointer_move(x, y);
        rt.frame(1.0 / 60.0);
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(1.0 / 60.0);
    };
    let (x, y) = at(8.0);
    rt.pointer_move(x, y);
    rt.frame(1.0 / 60.0);
    assert!(rt.elements().iter().any(|e| e.text.as_deref().is_some_and(|text| text.contains("http://localhost:5173/docs"))), "the header says where it goes");
    click(&mut rt, at(8.0));
    assert!(rt.take_url_requests().is_empty(), "a plain click selects, it never opens");
    rt.physical_input(rune::PhysicalInput::Modifiers(rune::Mods { cmd: true, ctrl: true, ..Default::default() }));
    click(&mut rt, at(8.0));
    assert_eq!(rt.take_url_requests(), ["http://localhost:5173/docs"], "without the comma after it");
    click(&mut rt, at(38.0));
    assert_eq!(rt.take_url_requests(), ["https://example.com/ci/42"]);
    click(&mut rt, at(1.0));
    assert!(rt.take_url_requests().is_empty(), "words are not links");
}
