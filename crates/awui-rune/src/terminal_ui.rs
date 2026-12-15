//! The terminal pane (`TerminalPanel.tsx`, `terminal.css`): a project shell in the work slot beside the chat. The head names the
//! shell and its size; under it the screen is the VT core's grid drawn as runs of cells, one text element per stretch of
//! identical style, each placed on a fixed cell pitch so a proportional fallback can never push a column out of line.
//!
//! The screen is theme-neutral (`term::screen`): a cell with no colour of its own takes the scheme's text on the pane's face,
//! so the shell follows light and dark and any base16 scheme. `bytes_for` uses Ghostty with its legacy fallback; the pane owns focus while open,
//! so Ctrl+C reaches the shell, never the window.

use libghostty_vt::key::Mods as GhosttyMods;
use libghostty_vt::mouse;
use rune::{Color, Drag, El, Key, KeyEvent, Phase, TextStyle, WheelEvent, WheelHandler, col, el, row, text};

use crate::term::screen::{Cell, Grid, Rgb, Screen, selected_text, word_bounds};
use crate::term::transport::{TermEvent, TermHandle};
use crate::theme::{self, Theme};
use crate::ui::{hairline, icon, icon_button, icons};
use crate::State;

/// One cell's pitch in the 12.5 px mono face: 0.6 em wide, on a 17 px line.
pub const CELL_W: f32 = 7.5;
pub const CELL_H: f32 = 17.0;
const PAD: f32 = 14.0;
const HEAD_H: f32 = 52.0;

/// The double-click interval: a press within this of the last one, in the same cell, carries
/// the click run on (2, then 3), as every terminal's word and line click does.
const DOUBLE_CLICK_MS: u64 = 400;
/// How long a pane size must rest before the PTY is told: a drag crosses many sizes a frame apart,
/// and only the resting one is worth a resize POST (the web coalesces the same way per frame).
const PTY_RESIZE_DEBOUNCE: std::time::Duration = std::time::Duration::from_millis(120);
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
    /// The size last sent to the PTY, in cells: `size` is the target, this is what the shell has.
    pub pty_sent: (u16, u16),
    /// A PTY resize waiting out its debounce: the target size and when it may go.
    pub pty_pending: Option<((u16, u16), std::time::Instant)>,
    pub opening: bool,
    /// A drag's selection in viewport cells (row, col), its anchor first; dropped when the screen moves under it.
    pub selection: Option<((u16, u16), (u16, u16))>,
    /// The viewport shows history, not the live screen.
    pub scrolled_back: bool,
    /// Wheel travel not yet worth a whole row.
    pub wheel_rest: f32,
    /// The last mouse press: its cell, when it went down, and which click of the run it was
    /// (1, then 2 and 3). A press within DOUBLE_CLICK_MS of it in the same cell carries the
    /// run on; a press elsewhere or a drag ends it.
    pub click: Option<((u16, u16), std::time::Instant, u32)>,
    /// The running gesture's press went to the program (mouse mode on, no Shift), so its
    /// motion and release go there too: a release the program never paired hangs some apps.
    pub press_forwarded: bool,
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
            self.selection = None;
        }
        if self.exited.is_some() {
            // The shell ended itself: the pane closes over this flag (poll), and the handle
            // detaches without the DELETE a manual close sends.
            if let Some(handle) = self.handle.take() {
                handle.detach();
            }
        }
        changed
    }

    /// Move through the scrollback by `rows` (negative is back) and redraw.
    pub fn scroll(&mut self, rows: isize) {
        let Some(screen) = self.screen.as_mut() else { return };
        screen.scroll(rows);
        self.scrolled_back = screen.scrolled_back();
        self.grid = Some(screen.snapshot());
        self.selection = None;
    }

    /// Back to the live screen, as any key sent to the shell does.
    fn follow(&mut self) {
        if !self.scrolled_back {
            return;
        }
        if let Some(screen) = self.screen.as_mut() {
            screen.scroll_to_bottom();
            self.grid = Some(screen.snapshot());
        }
        self.scrolled_back = false;
    }


    /// Encode one mouse event for the running program and send it as input. Returns whether
    /// the program took the event (a mouse mode is on): the caller leaves the press to its
    /// local selection or scrolling when it did not.
    fn forward_mouse(&mut self, action: mouse::Action, button: Option<mouse::Button>, mods: GhosttyMods, x: f32, y: f32) -> bool {
        let (Some(screen), Some(handle)) = (self.screen.as_mut(), self.handle.as_ref()) else { return false };
        match screen.report_mouse(action, button, mods, x, y) {
            Some(bytes) => {
                let _ = handle.send_input(&bytes);
                true
            }
            None => false,
        }
    }
    /// The selection's text, when there is one with more than a single empty cell.
    pub fn selection_text(&self) -> Option<String> {
        let (grid, (a, b)) = (self.grid.as_ref()?, self.selection?);
        let text = selected_text(grid, a, b);
        (!text.is_empty()).then_some(text)
    }

    /// Fit the screen to `cols` x `rows`: the drawn grid resizes at once (so the head's size and the
    /// text always agree), and the PTY resize is scheduled behind the debounce. The screen's own
    /// size is the guard, not the cached target `size`: the two drift apart when a pane resizes
    /// while a shell is opening (or in the sample), and comparing the target to itself then leaves
    /// the wrong grid drawn forever, clipped at the pane's edge. Returns whether anything changed.
    pub fn fit(&mut self, cols: u16, rows: u16) -> bool {
        let (cols, rows) = (cols.clamp(10, 400), rows.clamp(4, 120));
        let mut changed = false;
        if let Some(screen) = self.screen.as_mut() {
            if screen.size() != (cols, rows) && screen.resize(cols, rows).is_ok() {
                self.grid = Some(screen.snapshot());
                changed = true;
            }
        }
        if self.size != (cols, rows) {
            self.size = (cols, rows);
            changed = true;
        }
        if (cols, rows) == self.pty_sent {
            self.pty_pending = None;
        } else if self.pty_pending.map(|(target, _)| target) != Some((cols, rows)) {
            // A new resting target re-arms the debounce; the same target leaves the clock running,
            // because poll re-fits on every frame while a shell is open.
            self.pty_pending = Some(((cols, rows), std::time::Instant::now() + PTY_RESIZE_DEBOUNCE));
            changed = true;
        }
        changed
    }

    /// Send the scheduled PTY resize once its debounce settles, coalesced to the latest target.
    /// Returns whether a resize went out.
    pub fn apply_due_pty_resize(&mut self) -> bool {
        let Some(((cols, rows), due)) = self.pty_pending else { return false };
        if (cols, rows) == self.pty_sent {
            self.pty_pending = None;
            return false;
        }
        let Some(handle) = &self.handle else { return false };
        if std::time::Instant::now() < due {
            return false;
        }
        // Only a queued resize counts as sent: a full or closed queue leaves the pending size in
        // place for the next poll instead of silently dropping the pane's resting size.
        if handle.resize(cols, rows).is_err() {
            return false;
        }
        self.pty_sent = (cols, rows);
        self.pty_pending = None;
        true
    }
}

/// The cell under a point in the screen's own coordinates, clamped to the grid.
fn cell_at(grid: &Grid, x: f32, y: f32) -> (u16, u16) {
    let col = (x / CELL_W).floor().clamp(0.0, f32::from(grid.cols.saturating_sub(1)));
    let row = (y / CELL_H).floor().clamp(0.0, f32::from(grid.rows.saturating_sub(1)));
    (row as u16, col as u16)
}

/// The pane's modifiers as the Ghostty mouse encoder reports them: Control and Alt change the
/// event code, Shift is carried too so programs can extend a selection with it.
fn ghostty_mods(m: rune::Mods) -> GhosttyMods {
    let mut mods = GhosttyMods::empty();
    if m.shift {
        mods |= GhosttyMods::SHIFT;
    }
    if m.ctrl {
        mods |= GhosttyMods::CTRL;
    }
    if m.alt {
        mods |= GhosttyMods::ALT;
    }
    if m.logo {
        mods |= GhosttyMods::SUPER;
    }
    mods
}

/// The pane's own chords, before a key goes to the shell: Ctrl+Shift+C copies the selection, Ctrl+Shift+V pastes,
/// Shift+PageUp/PageDown move through history. Plain Ctrl+C still reaches the shell as an interrupt.
fn pane_key(s: &mut State, k: &KeyEvent, tx: &mut rune::Tx) -> bool {
    let chord = |c: char| matches!(&k.key, Key::Command(x) if x.eq_ignore_ascii_case(&c)) && k.mods.shift;
    if chord('c') {
        if let Some(text) = s.term.selection_text() {
            tx.copy(text);
        }
        return true;
    }
    if chord('v') {
        tx.read_clipboard(|s: &mut State, content: &rune::ClipboardContent, _tx: &mut rune::Tx| {
            let text = content.text();
            if text.is_empty() {
                return;
            }
            s.term.follow();
            if let (Some(screen), Some(handle)) = (s.term.screen.as_ref(), s.term.handle.as_ref()) {
                let bytes = screen.paste_bytes(text);
                if !bytes.is_empty() {
                    let _ = handle.send_input(&bytes);
                }
            }
        });
        return true;
    }
    let page = s.term.size.1.max(4) as isize - 2;
    match (&k.key, k.mods.shift) {
        (Key::PageUp, true) => {
            s.term.scroll(-page);
            return true;
        }
        (Key::PageDown, true) => {
            s.term.scroll(page);
            return true;
        }
        _ => {}
    }
    match (bytes_with_screen(k, s.term.screen.as_ref()), s.term.handle.as_ref()) {
        (Some(bytes), Some(handle)) => {
            let _ = handle.send_input(&bytes);
            s.term.follow();
            s.term.selection = None;
            true
        }
        _ => false,
    }
}

/// How many cells fit the pane: its inner width less the padding, and the window's height less the head.
pub fn cells_for(pane_width: f32, window_height: f32) -> (u16, u16) {
    let cols = ((pane_width - 18.0 - 2.0 * PAD) / CELL_W).floor().max(10.0);
    let rows = ((window_height - 16.0 - HEAD_H - 2.0 * PAD) / CELL_H).floor().max(4.0);
    (cols.min(400.0) as u16, rows.min(120.0) as u16)
}

/// How many cells fit a measured pane rect (the layout pass's own box, the web's ResizeObserver
/// source): the same insets as `cells_for` from the body's width and height, so a pane that opens
/// or is dragged to a size the poll-time arithmetic has not caught up with still fits its grid.
pub fn cells_for_rect(width: f32, height: f32) -> (u16, u16) {
    let cols = ((width - 2.0 * PAD) / CELL_W).floor().clamp(10.0, 400.0);
    let rows = ((height - HEAD_H - 2.0 * PAD) / CELL_H).floor().clamp(4.0, 120.0);
    (cols as u16, rows as u16)
}
/// A key as the shell wants it, or `None` for a key the pane leaves to the window. Text and unmapped keys keep their legacy mapping.
pub fn bytes_for(key: &KeyEvent) -> Option<Vec<u8>> {
    bytes_with_screen(key, None)
}

/// The live screen carries cursor-key and Kitty modes, so interactive apps receive their requested encodings.
fn bytes_with_screen(key: &KeyEvent, screen: Option<&Screen>) -> Option<Vec<u8>> {
    crate::term::keys::encode(key, screen).or_else(|| crate::term::keys::fallback(key))
}

/// A fixed sample for stills and for a window with no server: a prompt, a listing in colour, a failing test line.
pub fn sample(cols: u16, rows: u16) -> (Screen, Grid) {
    let mut screen = Screen::new(cols.clamp(10, 400), rows.clamp(4, 120)).expect("a sample screen");
    screen.feed(
        "\x1b[1;32mdrishal@awui\x1b[0m:\x1b[1;34m~/awui\x1b[0m$ ls crates\r\n\x1b[1;34m\u{f07b} awui-api\x1b[0m   \x1b[1;34mawui-view\x1b[0m  \x1b[1;34mawui-client\x1b[0m  \x1b[1;34mawui-rune\x1b[0m  \x1b[1;34mawui-serve\x1b[0m\r\n\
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
    if let Some((a, b)) = s.term.selection.filter(|(a, b)| a != b) {
        let ((r0, c0), (r1, c1)) = if a <= b { (a, b) } else { (b, a) };
        for r in r0..=r1 {
            let from = if r == r0 { c0 } else { 0 };
            let to = if r == r1 { c1 } else { grid.cols.saturating_sub(1) };
            lines = lines.child(
                el().key(format!("tsel-{r}"))
                    .absolute(f32::from(from) * CELL_W, f32::from(r) * CELL_H)
                    .w(f32::from(to - from + 1) * CELL_W)
                    .h(CELL_H)
                    .fill(t.accent.alpha(0.28)),
            );
        }
    }
    if grid.cursor.visible && s.term.exited.is_none() && !s.term.scrolled_back {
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
        (_, _, Some(g), _) if tm.scrolled_back => format!("{} × {} · history (Shift+PageDown or type to return)", g.cols, g.rows),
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
        Some(grid) => col()
            .key("term-screen")
            .px(PAD)
            .py(PAD)
            // When the program enabled a mouse mode and Shift is not held, a press goes to it
            // as encoded bytes (its motion and release follow); Shift keeps the gesture local,
            // as every terminal does. Otherwise a drag selects cells (the anchor is where the
            // press began, carried on `start_x`/`start_y`).
            .on_drag(|s: &mut State, d: &mut Drag, tx: &mut rune::Tx| {
                let mods = ghostty_mods(tx.mods());
                let shift = d.press_mods().shift;
                // The cells under the gesture, and what a second or third click takes locally;
                // the grid borrow ends here, before anything below mutates the pane's state.
                let (a, b, click_take) = {
                    let Some(grid) = s.term.grid.as_ref() else { return };
                    let a = cell_at(grid, d.start_x - PAD, d.start_y - PAD);
                    let b = cell_at(grid, d.x - PAD, d.y - PAD);
                    let take = match (d.phase, s.term.click.as_ref()) {
                        // Same cell within the double-click interval: the word on the second
                        // click, the whole line on the third.
                        (Phase::Down, Some(((cr, cc), at, count))) if (*cr, *cc) == a && at.elapsed() <= std::time::Duration::from_millis(DOUBLE_CLICK_MS) => {
                            let (from, to) = if *count >= 2 { (0, grid.cols.saturating_sub(1)) } else { word_bounds(grid, a.0, a.1) };
                            Some(((a.0, from), (a.0, to)))
                        }
                        _ => None,
                    };
                    (a, b, take)
                };
                if d.phase == Phase::Down {
                    let program_takes = !shift && s.term.forward_mouse(mouse::Action::Press, Some(mouse::Button::Left), mods, d.x - PAD + 0.5, d.y - PAD + 0.5);
                    s.term.press_forwarded = program_takes;
                    s.term.click = Some(match (&s.term.click, program_takes) {
                        (Some(((cr, cc), at, count)), false) if (*cr, *cc) == a && at.elapsed() <= std::time::Duration::from_millis(DOUBLE_CLICK_MS) => (a, std::time::Instant::now(), (*count).min(2) + 1),
                        _ => (a, std::time::Instant::now(), 1),
                    });
                    if !program_takes {
                        s.term.selection = click_take;
                    }
                    return;
                }
                if s.term.press_forwarded {
                    let action = if d.phase == Phase::Move { mouse::Action::Motion } else { mouse::Action::Release };
                    let button = if d.phase == Phase::Up { None } else { Some(mouse::Button::Left) };
                    s.term.forward_mouse(action, button, mods, d.x - PAD + 0.5, d.y - PAD + 0.5);
                    if d.phase == Phase::Up {
                        s.term.press_forwarded = false;
                    }
                    return;
                }
                // Local selection: a drag extends it from its anchor; a release with no move
                // keeps the word or line the click took.
                s.term.selection = match d.phase {
                    Phase::Down => None,
                    Phase::Move => Some((a, b)),
                    Phase::Up => s.term.selection,
                };
            })
            .on_wheel_handler(WheelHandler::new(|s: &mut State, w: WheelEvent, _tx: &mut rune::Tx| {
                // A program with a mouse mode takes the wheel as button 4/5 presses (Shift keeps
                // it local): one press per notch, so its own scroll moves at the wheel's pace.
                if !w.mods.shift {
                    let wheel = if w.dy < 0.0 { Some(mouse::Button::Four) } else if w.dy > 0.0 { Some(mouse::Button::Five) } else { None };
                    if let Some(button) = wheel {
                        if s.term.forward_mouse(mouse::Action::Press, Some(button), ghostty_mods(w.mods), w.x - PAD + 0.5, w.y - PAD + 0.5)
                            && s.term.forward_mouse(mouse::Action::Release, None, ghostty_mods(w.mods), w.x - PAD + 0.5, w.y - PAD + 0.5)
                        {
                            return true;
                        }
                    }
                }
                // Content moves with the fingers: a positive dy pulls older lines down into view.
                let travel = s.term.wheel_rest - w.dy / CELL_H;
                let rows = travel.trunc();
                s.term.wheel_rest = travel - rows;
                if rows != 0.0 {
                    s.term.scroll(rows as isize);
                }
                true
            }))
            .child(screen_view(s, grid)),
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
        .on_key(pane_key)
        .child(body);
    // The measured rect refits the grid (poll applies the same fit from the pane-width model and
    // sends the debounced PTY resize): opening or dragging the pane is right even before poll runs.
    crate::code_ui::frame_kind(t, "terminal", col().key("terminal-pane").w(width).h_full().min_w(0.0).on_layout_tx(|s: &mut State, [_, _, w, h], _tx| { let (cols, rows) = cells_for_rect(w, h); s.term.fit(cols, rows); }).child(head).child(hairline(t)).child(keyed))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Key, Mods};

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
    fn a_natural_exit_detaches_the_handle_and_keeps_the_final_screen() {
        let server = crate::term::transport::tests::StandIn::start();
        let client = awui_client::Client::builder(&server.base).with_header("Cookie", "awui=private").build().unwrap();
        let handle = TermHandle::open(client.clone(), "project", 100, 30).unwrap();
        let mut term = TermState { handle: Some(handle), screen: Some(Screen::new(100, 30).unwrap()), ..Default::default() };
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while term.exited.is_none() {
            assert!(std::time::Instant::now() < deadline, "the shell exit never reached the pane");
            term.pump();
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(term.exited, Some(7));
        assert!(term.handle.is_none(), "the exited shell's handle is detached, so poll can close the pane without a DELETE");
        let text: String = term.grid.as_ref().expect("final grid").cells.iter().map(|c| c.ch.as_str()).collect();
        assert!(text.contains("after"), "the final screen stays drawn until the pane closes: {text:?}");
        client.terminal_close("project", "term").unwrap();
        let requests = server.finish();
        assert_eq!(requests.iter().filter(|request| request.method == "DELETE").count(), 1, "only the manual cleanup deletes: {requests:?}");
    }

    #[test]
    fn the_sample_shows_a_prompt_and_a_failure() {
        let (_, grid) = sample(72, 16);
        let text: String = grid.cells.iter().map(|c| c.ch.as_str()).collect();
        assert!(text.contains("cargo test -p awui-api") && text.contains("FAILED"));
    }
}
