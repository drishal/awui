//! The window while a server call made on the UI thread is still out. The call runs on a worker (`awui_client::keep_alive`);
//! meanwhile the last frame stays up with one line saying what it waits for, typed keys are kept for afterwards, and
//! Esc or C-c stops waiting. Calls made without anyone asking belong in `App::later` instead.
use crate::theme::{Role, Theme};
use crossterm::event::{Event, KeyCode, KeyEventKind, KeyModifiers};
use ratatui::{Terminal, backend::Backend, buffer::Buffer, layout::Rect};
use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// A local server answers well inside this; only a longer wait says anything.
const QUIET: Duration = Duration::from_millis(250);
pub const STOPPED: &str = "Stopped waiting. The server may still finish it.";

pub struct Wait {
    since: Instant,
    stopped: bool,
    drawn: Option<Instant>,
    /// The frame on screen, the first column its wait line may use, and the look of that line.
    frame: Buffer,
    left: u16,
    reduced: bool,
    theme: Theme,
    /// Keys and pastes that arrived during a wait, oldest first.
    pub held: VecDeque<Event>,
}

impl Wait {
    pub fn new(theme: Theme) -> Self { Self { since: Instant::now(), stopped: false, drawn: None, frame: Buffer::empty(Rect::ZERO), left: 0, reduced: false, theme, held: VecDeque::new() } }

    /// Remember what is on screen, to keep it there.
    pub fn keep(&mut self, frame: &Buffer, left: u16, reduced: bool) { self.frame.clone_from(frame); self.left = left; self.reduced = reduced; }

    /// One key press or tick starts: its calls share one clock and one Esc.
    pub fn begin(&mut self) { self.since = Instant::now(); self.stopped = false; self.drawn = None; }

    /// Whether the wait line was drawn over the frame, and whether the person stopped waiting.
    pub fn end(&mut self) -> (bool, bool) { (self.drawn.take().is_some(), std::mem::take(&mut self.stopped)) }

    /// Called about every 20 ms during a call; false gives up on it, and on every later call of the same step.
    pub fn alive<B: Backend>(&mut self, terminal: &mut Terminal<B>, mut next: impl FnMut() -> Option<Event>) -> bool {
        if self.stopped { return false; }
        if self.since.elapsed() < QUIET { return true; }
        while let Some(event) = next() {
            match &event {
                Event::Key(key) if key.kind == KeyEventKind::Release => {}
                Event::Key(key) if key.code == KeyCode::Esc || key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL) => { self.stopped = true; return false; }
                Event::Key(_) | Event::Paste(_) => self.held.push_back(event),
                // A click was aimed at a screen that is about to change.
                _ => {}
            }
        }
        if self.drawn.is_none_or(|at| at.elapsed() >= Duration::from_millis(150)) {
            self.drawn = Some(Instant::now());
            let _ = terminal.draw(|frame| self.draw(frame.buffer_mut()));
        }
        true
    }

    fn draw(&self, buffer: &mut Buffer) {
        // Resized meanwhile: the next real frame fits again.
        if buffer.area == self.frame.area { buffer.clone_from(&self.frame); }
        let area = buffer.area;
        let left = if self.left + 40 < area.width { self.left } else { 0 };
        if area.width <= left + 2 || area.height == 0 { return; }
        let row = Rect::new(left, area.bottom() - 1, area.width - left, 1);
        for x in row.left()..row.right() { buffer[(x, row.y)].reset(); }
        if let Some(color) = self.theme.background { buffer.set_style(row, ratatui::style::Style::default().bg(color)); }
        let style = |role| crate::text::style(&self.theme, role, false);
        let words = format!("{} Waiting for the server · {}s", crate::app::activity(self.reduced, crate::app::now_ms()), self.since.elapsed().as_secs());
        let (end, _) = buffer.set_stringn(row.x + 1, row.y, &words, row.width as usize - 1, style(Role::Accent));
        let keys = "Esc stop waiting";
        if end as usize + keys.len() + 3 < row.right() as usize { buffer.set_string(row.right() - 2 - keys.len() as u16, row.y, keys, style(Role::Muted)); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossterm::event::KeyEvent;
    use ratatui::backend::TestBackend;

    fn screen(terminal: &Terminal<TestBackend>) -> String { terminal.backend().buffer().content().iter().map(|cell| cell.symbol()).collect() }

    #[test]
    fn a_long_wait_says_so_keeps_typing_and_stops_on_esc() {
        let mut terminal = Terminal::new(TestBackend::new(80, 5)).unwrap();
        let mut wait = Wait::new(Theme::default());
        let mut shown = Buffer::empty(Rect::new(0, 0, 80, 5));
        shown.set_string(0, 0, "the last frame", ratatui::style::Style::default());
        wait.keep(&shown, 0, true);
        wait.begin();
        assert!(wait.alive(&mut terminal, || panic!("a quick answer reads no keys")));
        assert_eq!(wait.end(), (false, false));

        wait.since = Instant::now().checked_sub(Duration::from_secs(3)).unwrap();
        let mut events = vec![Event::Key(KeyEvent::from(KeyCode::Char('h')))];
        assert!(wait.alive(&mut terminal, || events.pop()));
        let text = screen(&terminal);
        assert!(text.contains("the last frame") && text.contains("Waiting for the server · 3s") && text.contains("Esc stop waiting"), "{text}");
        assert_eq!(wait.held.len(), 1);

        let mut events = vec![Event::Key(KeyEvent::from(KeyCode::Esc))];
        assert!(!wait.alive(&mut terminal, || events.pop()));
        assert!(!wait.alive(&mut terminal, || None), "the step's next call is not waited for either");
        assert_eq!(wait.end(), (true, true));
        wait.begin();
        assert!(wait.alive(&mut terminal, || None));
    }
}
