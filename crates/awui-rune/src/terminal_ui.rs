//! The terminal pane (`TerminalPanel.tsx`, `terminal.css`): a project shell in the work slot beside the chat. The head names the
//! shell and its size; under it the screen is the VT core's grid, drawn by `term_paint` as one Rune grid element on a fixed cell
//! pitch. Ctrl+click opens the link under the pointer (`term::link`).
//!
//! The screen is theme-neutral (`term::screen`): a cell with no colour of its own takes the scheme's text on the pane's face,
//! so the shell follows light and dark and any base16 scheme. `bytes_for` uses Ghostty with its legacy fallback; the pane owns focus while open,
//! so Ctrl+C reaches the shell, never the window.

use libghostty_vt::key::Mods as GhosttyMods;
use libghostty_vt::mouse;
use rune::{Color, Drag, El, Key, KeyEvent, Phase, TextEdit, TextStyle, WheelEvent, WheelHandler, col, el, row, text};
use rune_kit::{ButtonVariant, TextInput};

use crate::term::link::Link;
use crate::term::screen::{CursorStyle, Grid, Screen, selected_text, word_bounds};
use crate::term::transport::{TermEvent, TermHandle};
use crate::theme::{self, Theme};
use crate::ui::{hairline, icon, icon_button, icons};
use crate::State;

/// One cell's pitch in the 12.5 px mono face: 0.6 em wide, on a 17 px line.
pub const CELL_W: f32 = 7.5;
pub const CELL_H: f32 = 17.0;

/// The pitch actually drawn: `metrics.ts`'s rule, in points instead of CSS pixels. A glyph at a fractional device
/// pixel blurs and leaves a seam between cells, so a cell is a whole number of device pixels (round(pitch × scale) /
/// scale): at 1.5× the 7.5 × 17 point cell draws 11 × 26 device pixels, 7.33 × 17.33 points. The same scale always
/// gives the same pitch, so a repaint never moves a column, and hit testing measures the same cells it draws.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pitch {
    pub w: f32,
    pub h: f32,
    pub scale: f32,
}

impl Default for Pitch {
    fn default() -> Self {
        Self { w: CELL_W, h: CELL_H, scale: 1.0 }
    }
}

impl Pitch {
    /// The pitch at a device scale: whole device pixels, never less than one.
    pub fn at(scale: f32) -> Self {
        let scale = if scale.is_finite() && scale > 0.0 { scale } else { 1.0 };
        let whole = |points: f32| (points * scale).round().max(1.0) / scale;
        Self { w: whole(CELL_W), h: whole(CELL_H), scale }
    }
}
const PAD: f32 = 14.0;
const HEAD_H: f32 = crate::ui::HEADER_H;

/// The double-click interval: a press within this of the last one, in the same cell, carries
/// the click run on (2, then 3), as every terminal's word and line click does.
const DOUBLE_CLICK_MS: u64 = 400;
/// How long a pane size must rest before the PTY is told: a drag crosses many sizes a frame apart,
/// and only the resting one is worth a resize POST (the web coalesces the same way per frame).
const PTY_RESIZE_DEBOUNCE: std::time::Duration = std::time::Duration::from_millis(120);
/// One linked computer a "New terminal on…" menu may name (`terminal-computers.ts`): its id and the name the tab reads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ComputerTarget {
    pub id: String,
    pub name: String,
}

/// The linked computers a terminal may open on, in server order: only an online, unpaused computer whose
/// outbound grant to this one is full control can host a PTY here; anything missing is not permission.
/// The label is the nickname when there is one, else the computer's name, as the web words it.
pub fn computer_terminals(computers: &[awui_client::Computer]) -> Vec<ComputerTarget> {
    let mut targets = Vec::new();
    for computer in computers {
        if computer.id.is_empty() || computer.id.chars().count() > 64 || computer.name.trim().is_empty() || computer.name.chars().count() > 128 {
            continue;
        }
        if computer.state != awui_api::ComputerState::Online || computer.paused {
            continue;
        }
        if computer.outbound_grant.level != awui_client::ComputerLevel::FullControl {
            continue;
        }
        let name = computer.nickname.as_deref().map(str::trim).filter(|n| !n.is_empty()).unwrap_or(&computer.name).to_string();
        targets.push(ComputerTarget { id: computer.id.clone(), name });
    }
    targets
}

/// One stable id for a linked open, so Retry reuses the shell instead of starting another (the web's
/// `openRequestId`): time, process and a counter through a splitmix64, as 32 hex characters.
pub fn open_request_id() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let mut seed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(0)
        ^ (std::process::id() as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15)
        ^ COUNTER.fetch_add(1, Ordering::Relaxed).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    let mut out = String::with_capacity(32);
    for _ in 0..2 {
        seed = seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = seed;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        out.push_str(&format!("{:016x}", z ^ (z >> 31)));
    }
    out
}

/// A linked tab's remote half: which computer, at which folder, under which stable open id.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoteTab {
    pub computer: String,
    pub name: String,
    pub cwd: String,
    pub client_request_id: String,
}

/// One entry of the tab strip: this machine's terminal, or one on a linked computer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TermTab {
    pub key: String,
    pub label: String,
    pub remote: Option<RemoteTab>,
}

impl TermTab {
    /// This machine's own terminal, named for the workspace it opens in.
    pub fn local(label: impl Into<String>) -> Self {
        TermTab { key: "local".into(), label: label.into(), remote: None }
    }

    /// A linked computer's terminal: one tab per computer and folder, whatever the screens.
    pub fn computer(target: &ComputerTarget, cwd: &str) -> Self {
        TermTab {
            key: format!("computer:{}:{cwd}", target.id),
            label: target.name.clone(),
            remote: Some(RemoteTab { computer: target.id.clone(), name: target.name.clone(), cwd: cwd.to_string(), client_request_id: open_request_id() }),
        }
    }

    /// What a tab reads to a screen reader: the web appends "(on <computer>)" for a linked tab.
    pub fn spoken(&self) -> String {
        match &self.remote {
            Some(remote) => format!("{} (on {})", self.label, remote.name),
            None => self.label.clone(),
        }
    }
}

/// The tab strip's height (`terminal.css`'s `.terminal-tab`: 5 px over 12 px text, border below).
const TABS_H: f32 = 31.0;

/// What the pane keeps: the shell, its screen, and why it stopped.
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
    /// The link under the pointer, underlined while it is there; dropped when the screen changes under it.
    pub link: Option<Link>,
    /// The rows as last drawn, kept by the view so an unchanged one is not shaped again.
    pub rows: std::cell::RefCell<crate::term_paint::RowCache>,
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
    /// The open terminals the strip names: this machine's first, then one per linked computer and folder.
    /// One shell is live at a time; switching re-points the pane (and its handle) at the chosen tab.
    pub tabs: Vec<TermTab>,
    /// The tab on screen, by stable key; empty until the panel opens its first tab.
    pub active_key: String,
    /// Linked computers a "New terminal on…" menu may name, as the last computers read found them.
    pub targets: Vec<ComputerTarget>,
    /// The "New terminal on…" menu is open under the head.
    pub menu_open: bool,
    /// The computer a pick is waiting on a folder for, by id; `None` while the menu lists computers.
    pub folder_for: Option<String>,
    /// The folder text for that pick, on the target computer (`computerCwd` of the create).
    pub folder: TextEdit,
    /// How much chrome sits over the screen (the tab strip, when drawn): the poll's fit leaves it room.
    pub chrome_h: f32,
    /// The event stream broke and the worker will attach again (`ReplayGuard.drop`): the next open starts the
    /// screen over and its replay is already-seen output.
    pub stream_dropped: bool,
    /// This connection's replay must have its terminal answers thrown away (reconnect): the first connection's
    /// replay still needs them, because a shell asks device attributes as it starts.
    pub replay_muted: bool,
    /// One connection has already delivered a replay: the next one is a reconnect, and it starts the screen over.
    pub replay_opened: bool,
    /// Startup answers wait for replay EOF before a blocked reader clears them. A reconnect never fires them.
    pub first_replay_answers: Vec<u8>,
    pub flushed_replay_answers: bool,
    pub collected_replay_answers: bool,
    /// The screen box has the keyboard: the cursor is solid and blinks, and a program that asked for focus
    /// reports (mode 1004) gets flicker-free `CSI I`/`CSI O` as focus moves, as `surface.ts`'s listener does.
    pub focused: bool,
    /// The blink's on half, for the focused solid cursor; a key press restarts it on (`restartBlink`).
    pub blink_on: bool,
    /// The pitch the grid is drawn, measured and fitted at: whole device pixels at the window's scale.
    pub pitch: Pitch,
    /// The pitch the window's scale asks for; `fit` moves `pitch` onto it (they differ until the next fit).
    pub wanted_pitch: Pitch,
    /// The last `fit` moved the pitch, so the scale changed: the caller restates the PTY's cell size.
    pub pitch_moved: bool,
    /// When the blink flips next: only a focused, live pane asks the poll for another frame.
    pub blink_at: Option<std::time::Instant>,
}

impl Default for TermState {
    fn default() -> Self {
        Self {
            handle: None,
            screen: None,
            grid: None,
            exited: None,
            error: None,
            size: (0, 0),
            pty_sent: (0, 0),
            pty_pending: None,
            opening: false,
            selection: None,
            link: None,
            rows: Default::default(),
            scrolled_back: false,
            wheel_rest: 0.0,
            click: None,
            press_forwarded: false,
            tabs: Vec::new(),
            active_key: String::new(),
            targets: Vec::new(),
            menu_open: false,
            folder_for: None,
            folder: TextEdit::default(),
            chrome_h: 0.0,
            stream_dropped: false,
            replay_muted: false,
            replay_opened: false,
            first_replay_answers: Vec::new(),
            flushed_replay_answers: false,
            collected_replay_answers: false,
            focused: false,
            blink_on: true,
            pitch: Pitch::default(),
            wanted_pitch: Pitch::default(),
            pitch_moved: false,
            blink_at: None,
        }
    }
}

impl TermState {
    /// Drop the shell (its PTY is closed by the handle) and forget the screen.
    pub fn reset(&mut self) {
        *self = TermState::default();
    }

    /// The tab on screen, if the panel has opened one.
    pub fn active_tab(&self) -> Option<&TermTab> {
        self.tabs.iter().find(|tab| tab.key == self.active_key).or_else(|| self.tabs.first())
    }

    /// The strip's height in the current state: drawn only with more than one terminal open, as the web's is.
    pub fn strip_h(&self) -> f32 {
        if self.tabs.len() > 1 { TABS_H } else { 0.0 }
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
                TermEvent::Replay(bytes) => {
                    // A reconnect's replay is output the screen has had: the screen starts over and the
                    // replayed queries get no answer (they were already typed into the shell). The first
                    // connection's replay holds the output from before the stream opened, whose startup
                    // queries still need their answers (the replay guard, and the web's ReplayGuard).
                    if self.replay_opened && self.stream_dropped {
                        self.stream_dropped = false;
                        self.replay_muted = true;
                        screen.reset_for_reconnect();
                    }
                    self.replay_opened = true;
                    if self.replay_muted {
                        screen.feed(&bytes);
                    } else if !self.replay_muted {
                        let answers = screen.feed_live(&bytes);
                        self.first_replay_answers.extend(answers);
                    }
                }
                TermEvent::ReplayEnd => {
                    if !self.replay_muted && !self.collected_replay_answers {
                        let answers = std::mem::take(&mut self.first_replay_answers);
                        for piece in answers.chunks(crate::term::transport::INPUT_MAX.max(1)) { let _ = handle.send_input(piece); }
                        self.collected_replay_answers = true;
                        self.flushed_replay_answers = true;
                    }
                }
                TermEvent::Exit(code) => {
                    self.exited = Some(code);
                }
                // The worker reports a lost stream before it attaches again, then a failed attach: only the
                // second is the head's error, as the web reports an EventSource that gave up and not one
                // between its own retries.
                TermEvent::Error(message) => {
                    if self.stream_dropped {
                        self.error = Some(message);
                    } else {
                        self.stream_dropped = true;
                    }
                }
            }
        }
        if changed {
            // Output no longer drops the selection: a build that keeps printing would otherwise wipe the
            // range a person is still dragging (the web's engine keeps it in absolute cells). Typing and a
            // changed grid size still end it.
            self.grid = Some(screen.snapshot());
            self.link = None;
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
        self.link = None;
    }

    /// The link the pointer is on, unless the program reads the mouse itself (Shift keeps the pointer the pane's own).
    fn link_under(&self, x: f32, y: f32, shift: bool) -> Option<Link> {
        let (screen, grid) = (self.screen.as_ref()?, self.grid.as_ref()?);
        let (col, row) = ((x / self.pitch.w).floor(), (y / self.pitch.h).floor());
        let inside = col >= 0.0 && row >= 0.0 && col < f32::from(grid.cols) && row < f32::from(grid.rows);
        if !inside || (screen.takes_mouse() && !shift) {
            return None;
        }
        screen.link_at(grid, row as u16, col as u16)
    }

    /// Back to the live screen, as any key sent to the shell does.
    fn follow(&mut self) {
        if !self.scrolled_back {
            return;
        }
        if let Some(screen) = self.screen.as_mut() {
            screen.scroll_to_bottom();
            self.grid = Some(screen.snapshot());
            self.link = None;
        }
        self.scrolled_back = false;
    }


    /// Encode one mouse event for the running program and send it as input. Returns whether
    /// the program took the event (a mouse mode is on): the caller leaves the press to its
    /// local selection or scrolling when it did not.
    fn forward_mouse(&mut self, action: mouse::Action, button: Option<mouse::Button>, mods: GhosttyMods, x: f32, y: f32) -> bool {
        let (Some(screen), Some(handle)) = (self.screen.as_mut(), self.handle.as_ref()) else { return false };
        // The encoder converts pixels to cells through the drawn pitch, never a nominal one.
        let pitch = self.pitch;
        let cell = ((pitch.w * pitch.scale).round().max(1.0) as u32, (pitch.h * pitch.scale).round().max(1.0) as u32);
        match screen.report_mouse_at(action, button, mods, x, y, cell) {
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
        self.pitch_moved = self.pitch != self.wanted_pitch;
        if self.pitch_moved {
            self.pitch = self.wanted_pitch;
            changed = true;
        }
        if let Some(screen) = self.screen.as_mut() {
            if screen.size() != (cols, rows) && screen.resize(cols, rows).is_ok() {
                self.grid = Some(screen.snapshot());
                self.link = None;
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

/// The cell under a point in the screen's own coordinates, clamped to the grid, at the pitch it is drawn.
pub(crate) fn cell_at(grid: &Grid, x: f32, y: f32, pitch: Pitch) -> (u16, u16) {
    let col = (x / pitch.w).floor().clamp(0.0, f32::from(grid.cols.saturating_sub(1)));
    let row = (y / pitch.h).floor().clamp(0.0, f32::from(grid.rows.saturating_sub(1)));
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

/// The pane's own chords, before a key goes to the shell: Ctrl+Shift+C (and Ctrl+Insert) copies the selection,
/// Ctrl+Shift+V (and Shift+Insert) pastes, Shift+PageUp/PageDown move through history. Plain Ctrl+C still reaches
/// the shell as an interrupt.
fn pane_key(s: &mut State, k: &KeyEvent, tx: &mut rune::Tx) -> bool {
    // Zoom is the window's, as in the web's terminal, where the browser takes these keys before the page.
    if crate::zoom::key(s, k, tx) { return true; }
    // Escape closes the New-terminal menu instead of reaching the shell, as the web's menu does.
    if s.term.menu_open && matches!(k.key, Key::Escape) {
        s.term.menu_open = false;
        s.term.folder_for = None;
        return true;
    }
    // Copy is Ctrl+Shift+C (and Ctrl+Insert), paste is Ctrl+Shift+V (and Shift+Insert), the web's rules
    // (keys.ts). Plain Ctrl+C stays ^C, and plain Ctrl+V stays ^V for vim and readline. The Insert arms
    // carry the web's guards: no Shift on the copy, no Ctrl on the paste.
    let chord = |c: char| matches!(&k.key, Key::Command(x) if x.eq_ignore_ascii_case(&c)) && k.mods.shift;
    if chord('c') || (matches!(k.key, Key::Insert) && k.mods.ctrl && !k.mods.shift) {
        if let Some(text) = s.term.selection_text() {
            tx.copy(text);
        }
        return true;
    }
    if chord('v') || (matches!(k.key, Key::Insert) && k.mods.shift && !k.mods.ctrl) {
        paste(s, tx);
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

/// A paste larger than this is refused rather than typed into the shell for minutes (`surface.ts`'s
/// PASTE_MAX_CHARS): the person is told, and nothing is sent.
pub const PASTE_MAX_CHARS: usize = 512 * 1024;

/// Split paste bytes into the route's bounded writes, never inside a UTF-8 sequence: the PTY appends them in
/// order, so a bracket marker cut between two pieces still arrives whole (`paste.ts`'s `writePieces`, whose
/// pieces are 16 KiB characters; here the bytes are already UTF-8, so a piece ends on a character boundary).
pub fn paste_pieces(bytes: &[u8], max: usize) -> Vec<&[u8]> {
    let max = max.max(1);
    let mut pieces = Vec::new();
    // Walk whole characters: a piece never ends inside a UTF-8 sequence, because the PTY appends
    // the pieces and a character split between two writes would arrive as two broken ones.
    let char_len = |lead: u8| -> usize {
        if lead < 0x80 { 1 } else if lead < 0xe0 { 2 } else if lead < 0xf0 { 3 } else { 4 }
    };
    let (mut start, mut at) = (0, 0);
    while at < bytes.len() {
        let end = (at + char_len(bytes[at])).min(bytes.len());
        if end - start > max && at > start {
            pieces.push(&bytes[start..at]);
            start = at;
        }
        at = end;
    }
    if start < bytes.len() {
        pieces.push(&bytes[start..]);
    }
    pieces
}

/// The clipboard's text into the shell: typed at the grid's pace, in ordered bounded writes, and refused
/// with a notice when it is too large.
fn paste(_s: &mut State, tx: &mut rune::Tx) {
    tx.read_clipboard(|s: &mut State, content: &rune::ClipboardContent, _tx: &mut rune::Tx| {
        let text = content.text();
        if text.is_empty() {
            return;
        }
        if text.chars().count() > PASTE_MAX_CHARS {
            let kb = text.len() / 1024;
            s.toasts.push("terminal-paste", &format!("Paste is too large ({kb} KB, the limit is {} KB): nothing was sent.", PASTE_MAX_CHARS / 1024), crate::toasts::Kind::Danger, s.now);
            return;
        }
        s.term.follow();
        let Some(screen) = s.term.screen.as_ref() else { return };
        let bytes = screen.paste_bytes(text);
        if bytes.is_empty() {
            return;
        }
        let Some(handle) = s.term.handle.as_ref() else { return };
        // Every write below is its own HTTP request on the handle's one ordered queue: the pieces land in
        // order, however long the paste is (`terminal-shell.ts`'s serialized `writes`).
        for piece in paste_pieces(&bytes, crate::term::transport::INPUT_MAX) {
            if let Err(error) = handle.send_input(piece) {
                s.term.error = Some(error);
                break;
            }
        }
    });
}

/// How many cells fit the pane: its inner width less the padding, and the window's height less the head.
/// How many cells fit the work slot: its outer width, and the window's height minus the occupied header.
pub fn cells_for(pane_width: f32, window_height: f32) -> (u16, u16) {
    cells_for_at(pane_width, window_height, 1.0)
}

/// `cells_for` at a device scale: the drawn pitch is whole device pixels, so a scaled window fits fewer cells.
pub fn cells_for_at(pane_width: f32, window_height: f32, scale: f32) -> (u16, u16) {
    cells_for_slot_at(pane_width, window_height - crate::ui::HEADER_H, scale)
}

/// The same fitter against an explicitly measured work slot, without a window-relative guess.
fn cells_for_slot_at(pane_width: f32, slot_height: f32, scale: f32) -> (u16, u16) {
    let pitch = Pitch::at(scale);
    let frame = if crate::ui::narrow() { 0.0 } else { 24.0 };
    let cols = ((pane_width - frame - 2.0 * PAD) / pitch.w).floor().max(10.0);
    let rows = ((slot_height - frame - HEAD_H - 2.0 * PAD) / pitch.h).floor().max(4.0);
    (cols.min(400.0) as u16, rows.min(120.0) as u16)
}

/// How many cells fit a measured pane rect (the layout pass's own box, the web's ResizeObserver
/// source): the same insets as `cells_for` from the body's width and height, so a pane that opens
/// or is dragged to a size the poll-time arithmetic has not caught up with still fits its grid.
pub fn cells_for_rect(width: f32, height: f32, scale: f32) -> (u16, u16) {
    let pitch = Pitch::at(scale);
    let cols = ((width - 2.0 * PAD) / pitch.w).floor().clamp(10.0, 400.0);
    let rows = ((height - HEAD_H - 2.0 * PAD) / pitch.h).floor().clamp(4.0, 120.0);
    (cols as u16, rows as u16)
}
/// A key as the shell wants it, or `None` for a key the pane leaves to the window. Text and unmapped keys keep their legacy mapping.
#[cfg(test)]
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

impl TermState {
    /// A still of everything the painter draws beyond plain text, with the pointer on a link (the `terminal-styles` scene).
    pub fn show_styles(&mut self) {
        let Some(screen) = self.screen.as_mut() else { return };
        screen.feed(
            "\x1b[2J\x1b[Hname\tsize\tkind\r\nsrc\t4.0K\tfolder\r\n\r\n\
             \x1b[1mbold\x1b[0m \x1b[2mfaint\x1b[0m \x1b[3mitalic\x1b[0m \x1b[9mstruck\x1b[0m \x1b[53moverline\x1b[0m \x1b[7minverse\x1b[0m \x1b[2;7mboth\x1b[0m [\x1b[8mhidden\x1b[0m]\r\n\
             \x1b[4msingle\x1b[0m \x1b[4:2mdouble\x1b[0m \x1b[4:3;58;2;230;80;80mcurly red\x1b[0m \x1b[4:4mdotted\x1b[0m \x1b[4:5mdashed\x1b[0m\r\n\r\n\
             漢字 wide|\r\n🚀🎉 emoji|\r\n→ ✓ ● ⠋ é \u{f07b} narrow|\r\n\r\n\
             ╭──────┬──────╮  ┏━━━━┓  ┌────┐ ╔════╗\r\n│ \x1b[32mpass\x1b[0m │ \x1b[31mfail\x1b[0m │  ┃ ab ┃  │ cd │ ║ ef ║\r\n├──────┼──────┤  ┗━━━━┛  └────┘ ╚════╝\r\n│  12  │  0   │  ▁▂▃▄▅▆▇█ ░▒▓█ ▏▎▍▌▋▊▉ ▖▚▞▟\r\n╰──────┴──────╯\r\n\r\n\
             open http://localhost:5173/docs, or \x1b]8;;https://example.com/ci/42\x1b\\run 42\x1b]8;;\x1b\\\x1b[6 q",
        );
        let grid = screen.snapshot();
        self.link = screen.link_at(&grid, 17, 8);
        self.grid = Some(grid);
    }
}

fn screen_view(s: &State, grid: &Grid) -> El {
    let t = &s.theme;
    let pitch = s.term.pitch;
    let (w, h) = (f32::from(grid.cols) * pitch.w, f32::from(grid.rows) * pitch.h);
    let live = grid.cursor.visible && s.term.exited.is_none() && !s.term.scrolled_back;
    let rows = s.term.rows.borrow_mut().rows(t, pitch, grid, s.term.selection);
    let mut cells = rune::grid(grid.cols, pitch.w, pitch.h, rows).w(w).h(h);
    if live {
        cells = cells.grid_caret(grid.cursor.col, grid.cursor.row);
    }
    let mut lines = col().key("term-grid").w(w).h(h).child(cells);
    for &(row, from, to) in s.term.link.iter().flat_map(|link| &link.runs) {
        lines = lines.child(el().key(format!("term-link-{row}")).absolute(f32::from(from) * pitch.w, f32::from(row + 1) * pitch.h - 2.0).w(f32::from(to - from) * pitch.w).h(1.0).fill(t.link));
    }
    if live {
        let wide = grid.cell(grid.cursor.row, grid.cursor.col).is_some_and(|cell| cell.wide);
        let mut cursor = el()
            .key("term-cursor")
            .label(if s.term.focused { "Terminal cursor, focused" } else { "Terminal cursor" })
            .absolute(f32::from(grid.cursor.col) * pitch.w, f32::from(grid.cursor.row) * pitch.h)
            .w(if wide { 2.0 } else { 1.0 } * pitch.w)
            .h(pitch.h);
        // A focused cursor has the shape the program asked for (vim's bar while inserting); an unfocused one is the web's hollow box
        // (`terminal-shell.css`'s `[data-style="hollow"]`), which never blinks: the pane's own
        // blink animation is the empty gap the block's alpha pulses through.
        let ink = t.accent.alpha(if s.term.blink_on { 0.75 } else { 0.2 });
        cursor = match (s.term.focused, grid.cursor.style) {
            (false, _) | (_, CursorStyle::BlockHollow) => cursor.border(1.0, t.accent.alpha(0.75)),
            (_, CursorStyle::Bar) => cursor.child(el().absolute(0.0, 0.0).w(2.0).h(pitch.h).fill(ink)),
            (_, CursorStyle::Underline) => cursor.child(el().absolute(0.0, pitch.h - 2.0).w_full().h(2.0).fill(ink)),
            _ => cursor.fill(ink),
        };
        lines = lines.child(cursor);
    }
    lines
}

/// The pane's content at `width`; `code_ui::frame` wraps it.
/// The strip naming the open terminals (`terminal.css`'s `.terminal-tabs`): flush segments with a hairline
/// between them, the active one's word in the text ink over a 2 px accent rule. Drawn only with more than
/// one terminal open, as the web draws it.
fn tab_strip(s: &State) -> El {
    let t = &s.theme;
    let tm = &s.term;
    // A full-bleed tab strip starts at the header mark's 12 px edge; its own segment adds the other 12.
    let mut row_ = row().key("term-tabs").label("Open terminals").w_full().h(TABS_H - 1.0).center_y();
    for tab in &tm.tabs {
        let active = tm.active_tab().is_some_and(|a| a.key == tab.key);
        let key = tab.key.clone();
        let segment = row()
            .key(format!("term-tab-{}", tab.key))
            .role("button")
            .label(tab.spoken())
            .focusable(true)
            .expanded(active)
            .h(TABS_H - 3.0)
            .px(12.0)
            .max_w(180.0)
            .center_y()
            .hover(t.hover())
            .fill(if active { t.hover() } else { Color::p3(0.0, 0.0, 0.0).alpha(0.0) })
            .on_press(move |s: &mut State| s.term_show_tab(key.clone()))
            .child(text(tab.label.clone()).font(theme::label()).color(if active { t.text } else { t.muted }).truncate());
        // The active tab's accent rule sits under its label, in flow: an absolute bar here measured a pixel wide of the strip.
        let tab = col().child(segment).child(el().w_full().h(2.0).fill(if active { t.accent } else { Color::p3(0.0, 0.0, 0.0).alpha(0.0) }));
        row_ = row_.child(tab).child(el().w(1.0).h_full().fill(t.hairline()));
    }
    // No fill of its own: the strip sits on the pane face like the head does, and a filled bar flush with
    // the pane's border is exactly what the alignment guard (rightly) refuses.
    col().key("term-tabs-col").w_full().h(TABS_H).child(row_).child(hairline(t))
}

/// The "New terminal on…" menu (`terminal.css`'s `.terminal-new-menu`): the computers a pick may name, then
/// the folder form the pick waits on. The web drops it absolute under the head; here it overlays the same way,
/// so the screen under it keeps its size.
fn new_menu(s: &State, width: f32) -> El {
    let t = &s.theme;
    let tm = &s.term;
    let body = match &tm.folder_for {
        None => {
            let mut list = col().key("term-new-list").w_full();
            for target in &tm.targets {
                let id = target.id.clone();
                list = list.child(
                    row().w_full().child(
                        crate::github_ui::button(s, &format!("term-new-on-{}", target.id), &format!("New terminal on {}", target.name), ButtonVariant::Ghost, move |s: &mut State| {
                            s.term.folder_for = Some(id.clone());
                            s.term.folder = TextEdit::new("");
                        }),
                    ),
                );
            }
            list
        }
        Some(id) => {
            let name = tm.targets.iter().find(|target| &target.id == id).map_or_else(|| id.clone(), |target| target.name.clone());
            let ready = !tm.folder.text.trim().is_empty();
            col()
                .key("term-new-folder")
                .w_full()
                .gap(8.0)
                .child(text(format!("folder on {name}")).font(theme::label()).color(t.muted))
                .child(
                    row().w_full().min_h(36.0).px(10.0).radius(8.0).center_y().fill(t.hover()).border(1.0, t.hairline()).child(
                        TextInput::new(&tm.folder).label(format!("folder on {name}")).plain().width(None).placeholder("/home/you/project".to_string()).on_edit(|s: &mut State| &mut s.term.folder).on_submit(|s: &mut State, _tx: &mut rune::Tx| s.term_open_computer()).build(&s.kit).key("term-folder"),
                    ),
                )
                .child(row().w_full().child(el().grow(1.0)).child(crate::github_ui::button(s, "term-folder-open", "Open", ButtonVariant::Outline, |s: &mut State| s.term_open_computer()).opacity(if ready { 1.0 } else { 0.45 })))
        }
    };
    let menu_w = (width - 20.0).clamp(200.0, 300.0);
    let x = (width - menu_w - 10.0).max(10.0);
    el()
        .absolute(x, HEAD_H + tm.strip_h() + 6.0)
        .w(menu_w)
        .child(crate::github_ui::card(t, "term-new-menu", vec![col().w_full().px(14.0).py(12.0).child(body)]))
}

/// The blink's half period: `terminal-shell.css` blinks with `steps(1)` over 1.06 s, so each half lasts 0.53 s.
pub const BLINK_HALF: std::time::Duration = std::time::Duration::from_millis(530);

/// Focus entered or left the screen: the focused cursor blinks solid, an unfocused one goes hollow, and a
/// program that asked for focus reporting gets `CSI I`/`CSI O` (the web's `setFocus`). Typing restarts the
/// blink on its visible half, as `restartBlink` does, so a press never lands in the dim half.
fn set_focus(s: &mut State, focused: bool, tx: &mut rune::Tx) {
    if s.term.focused == focused {
        return;
    }
    s.term.focused = focused;
    s.term.blink_on = true;
    s.term.blink_at = focused.then(|| std::time::Instant::now() + BLINK_HALF);
    if let (Some(screen), Some(handle)) = (s.term.screen.as_mut(), s.term.handle.as_ref()) {
        let report = screen.focus_report(focused);
        if !report.is_empty() {
            let _ = handle.send_input(&report);
        }
    }
    tx.request_poll();
}

/// Flip the blink when its half period is over. Returns whether the drawn cursor changed (the caller
/// commits and re-arms only then, so the steady half costs nothing).
pub fn blink_tick(s: &mut State) -> bool {
    let Some(at) = s.term.blink_at else { return false };
    if std::time::Instant::now() < at {
        return false;
    }
    s.term.blink_on = !s.term.blink_on;
    s.term.blink_at = Some(at + BLINK_HALF);
    true
}

pub fn panel(s: &State, width: f32) -> El {
    let t = &s.theme;
    let tm = &s.term;
    let status = match (&tm.error, tm.exited, tm.grid.as_ref(), tm.opening) {
        (Some(e), _, _, _) => e.clone(),
        (_, Some(code), _, _) => format!("exited with status {code}"),
        // The address itself, before anything opens: a link's words can say something else.
        (_, _, Some(_), _) if tm.link.is_some() => format!("{}+click opens {}", if cfg!(target_os = "macos") { "⌘" } else { "Ctrl" }, tm.link.as_ref().map_or("", |link| &link.url)),
        (_, _, Some(g), _) if tm.scrolled_back => format!("{} × {} · history (Shift+PageDown or type to return)", g.cols, g.rows),
        (_, _, Some(g), _) => format!("{} × {}", g.cols, g.rows),
        (_, _, _, true) => "starting…".to_string(),
        _ => "not connected".to_string(),
    };
    // The head names the terminal on screen (its tab's label), as the web's does; its tools are the web's:
    // New terminal on… (only with a computer to name), Retry (only once this one failed), and Close.
    let title = tm.active_tab().map_or_else(|| "Terminal".to_string(), |tab| tab.label.clone());
    let mut head = row()
        .key("pane-head")
        .w_full()
        .h(HEAD_H)
        .pl(12.0)
        .pr(12.0)
        .gap(10.0)
        .center_y()
        .child(icon("mark", icons::TERMINAL, 15.0, t.muted))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(0.0)
                // Two live lines stay inside the 44px header without crowding its edges.
                .py(2.0)
                .child(text(title).font(theme::label().lh(14.0)).color(t.text).truncate())
                .child(text(status).font(theme::label().lh(14.0)).color(if tm.error.is_some() { t.danger } else { t.muted }).truncate()),
        );
    if !tm.targets.is_empty() {
        head = head.child(
            icon_button("term-new", icons::PLUS, "New terminal on…", t.muted, t)
                .expanded(tm.menu_open)
                .on_press(|s: &mut State| {
                    s.term.menu_open = !s.term.menu_open;
                    if !s.term.menu_open { s.term.folder_for = None; }
                }),
        );
    }
    if tm.error.is_some() {
        head = head.child(icon_button("retry-terminal", icons::REFRESH, "Retry terminal", t.muted, t).on_press(|s: &mut State| s.term_retry()));
    }
    let head = head.child(icon_button("close-terminal", icons::X, "Close terminal", t.muted, t).on_press(|s: &mut State| s.close_file()));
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
                let pitch = s.term.pitch;
                let (a, b, click_take) = {
                    let Some(grid) = s.term.grid.as_ref() else { return };
                    let a = cell_at(grid, d.start_x - PAD, d.start_y - PAD, pitch);
                    let b = cell_at(grid, d.x - PAD, d.y - PAD, pitch);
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
                if d.phase == Phase::Up && a == b && d.press_mods().cmd {
                    if let Some(link) = s.term.link_under(d.x - PAD, d.y - PAD, shift) {
                        if let Err(error) = tx.open_url(&link.url) {
                            s.toasts.push("terminal-link", &format!("Could not open the link: {error}"), crate::toasts::Kind::Danger, s.now);
                        }
                    }
                }
            })
            .cursor(if tm.link.is_some() { rune::Cursor::Pointer } else { rune::Cursor::Text })
            .on_pointer_move_local(|s: &mut State, at: rune::PointerEvent, tx: &mut rune::Tx| {
                let link = if at.pressing { None } else { s.term.link_under(at.x - PAD, at.y - PAD, tx.mods().shift) };
                if link == s.term.link {
                    tx.live_only();
                }
                s.term.link = link;
            })
            .on_hover_change(|s: &mut State, inside, tx: &mut rune::Tx| {
                if inside || s.term.link.take().is_none() {
                    tx.live_only();
                }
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
                let travel = s.term.wheel_rest - w.dy / s.term.pitch.h;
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
    // The pane owns the keyboard: one focusable box takes every key and sends it on as bytes. It takes focus
    // from the pad too (the web's surface focuses its input on a press), so a press on the screen is typing.
    let keyed = col()
        .key("term-focus")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .role("textbox")
        .label("Terminal")
        .focusable(true)
        .focus_on_press()
        .on_key(pane_key)
        .on_focus_change(|s: &mut State, focused, tx: &mut rune::Tx| set_focus(s, focused, tx))
        .child(body);
    // The measured rect refits the grid (poll applies the same fit from the pane-width model and
    // sends the debounced PTY resize): opening or dragging the pane is right even before poll runs.
    let mut pane = col().key("terminal-pane").w(width).h_full().min_w(0.0).on_layout_tx(|s: &mut State, [_, _, w, h], tx| {
        // The strip sits over the screen's height, so the grid leaves it room (the poll fit reads chrome_h).
        let extra = s.term.strip_h();
        s.term.chrome_h = extra;
        // A scale change (a move to another monitor, page zoom) changes the whole-pixel pitch and the fit.
        s.scale_hint = tx.scale();
        s.term.wanted_pitch = Pitch::at(s.scale_hint);
        let (cols, rows) = cells_for_rect(w, h - extra, s.scale_hint);
        s.term.fit(cols, rows);
        if s.sidebar_animating { tx.live_only(); }
    }).child(head);
    if tm.tabs.len() > 1 {
        pane = pane.child(tab_strip(s));
    } else {
        pane = pane.child(hairline(t));
    }
    pane = pane.child(keyed);
    // The menu overlays the screen as the web's absolute dropdown does, so it paints after the body:
    // an earlier sibling would sit under the terminal box and its picks would never land.
    if tm.menu_open {
        pane = pane.child(new_menu(s, width));
    }
    crate::code_ui::frame_kind(t, "terminal", pane)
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
        let text: String = term.grid.as_ref().expect("final grid").lines.iter().flat_map(|line| &line.cells).map(|c| c.ch.as_str()).collect();
        assert!(text.contains("after"), "the final screen stays drawn until the pane closes: {text:?}");
        client.terminal_close("project", "term").unwrap();
        let requests = server.finish();
        assert_eq!(requests.iter().filter(|request| request.method == "DELETE").count(), 1, "only the manual cleanup deletes: {requests:?}");
    }

    #[test]
    fn the_sample_shows_a_prompt_and_a_failure() {
        let (_, grid) = sample(72, 16);
        let text: String = grid.lines.iter().flat_map(|line| &line.cells).map(|c| c.ch.as_str()).collect();
        assert!(text.contains("cargo test -p awui-api") && text.contains("FAILED"));
    }
}
