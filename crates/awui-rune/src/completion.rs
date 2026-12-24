//! Completion paint for todos and plan/checklist rows: the check stroke draws for
//! 0.18 s and the label's decorative strike sweeps left-to-right for 0.22 s.
//! A mounted completed row is still; an unfinished reset clears immediately.

pub(crate) const CHECK_SECONDS: f64 = crate::theme::COMPLETION_CHECK;
pub(crate) const STRIKE_SECONDS: f64 = crate::theme::COMPLETION_STRIKE;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Phase {
    pub stroke: f32,
    pub sweep: f32,
    pub done: f32,
}
use std::collections::{HashMap, HashSet};
use std::cell::{Cell, RefCell};

thread_local! {
    static FRAME: RefCell<Completion> = RefCell::new(Completion::default());
    static NOW: Cell<f64> = const { Cell::new(0.0) };
    static REDUCED: Cell<bool> = const { Cell::new(false) };
}

/// Frame-local Rune presentation state (the same thread that renders El trees).
pub(crate) fn begin_frame(now: f64, reduced: bool) { NOW.set(now); REDUCED.set(reduced); }
fn note(key: &str, status: &str) -> bool {
    FRAME.with_borrow_mut(|state| state.note(key, status, NOW.get(), REDUCED.get()))
}
fn phase(key: &str, status: &str) -> Phase {
    FRAME.with_borrow(|state| state.phase(key, status, NOW.get(), REDUCED.get()))
}

/// Per textual task, never a duplicated task database: only presentation memory.
#[derive(Default)]
pub(crate) struct Completion {
    seen_pending: HashSet<String>,
    drawn: HashSet<String>,
    start: HashMap<String, f64>,
}

impl Completion {
    /// Remember each row every displayed frame. First-installed done rows at rest;
    /// only an unfinished row that later completes receives a stroke and sweep.
    pub fn note(&mut self, key: &str, status: &str, now: f64, reduced: bool) -> bool {
        if !awui_view::todo_tree::is_done(status) {
            self.seen_pending.insert(key.to_string());
            self.drawn.remove(key);
            self.start.remove(key);
            return false;
        }
        let live = self.seen_pending.remove(key) && !reduced;
        if live { self.start.insert(key.to_string(), now); self.drawn.insert(key.to_string()); }
        live || self.drawn.contains(key)
    }

    /// Sample the two clocks and the end marker. A completed non-transition is full paint.
    pub fn phase(&self, key: &str, status: &str, now: f64, reduced: bool) -> Phase {
        if !awui_view::todo_tree::is_done(status) { return Phase { stroke: 0.0, sweep: 0.0, done: 0.0 }; }
        let Some(start) = self.start.get(key).copied() else { return Phase { stroke: 1.0, sweep: 1.0, done: 1.0 }; };
        let elapsed = if reduced { STRIKE_SECONDS } else { (now - start).max(0.0) } as f32;
        Phase {
            stroke: crate::theme::EASE_OUT.eval((elapsed / CHECK_SECONDS as f32).clamp(0.0, 1.0)),
            sweep: crate::theme::EASE_OUT.eval((elapsed / STRIKE_SECONDS as f32).clamp(0.0, 1.0)),
            done: if elapsed >= STRIKE_SECONDS as f32 { 1.0 } else { 0.0 },
        }
    }

}

/// Live completion wakes a bounded series of frames, then no further updates.
pub(crate) fn tick(now: f64, tx: &mut rune::Tx) {
    FRAME.with_borrow_mut(|state| {
        state.start.retain(|_, at| now - *at < STRIKE_SECONDS);
        let next = state.start.values().min_by(|a, b| a.total_cmp(b)).copied();
        if let Some(at) = next { crate::wake_again(tx, std::time::Duration::from_secs_f64((at + STRIKE_SECONDS - now).max(0.001))); }
    });
}

/// Render one row's check from its original 16-unit SVG, with only the sampled stroke present.
pub(crate) fn check(id: usize, key: &str, status: &str, size: f32, color: rune::Color) -> rune::El {
        let active = note(key, status);
        let stroke = phase(key, status).stroke;
        let shape = crate::ui::glyph_shape_at(crate::icons::CHECK, color, size).trimmed(0.0, if active { stroke } else { 1.0 });
        rune::el().key(format!("todo-glyph-{id}")).size(size, size).shape(shape)
    }

/// Draw text and a meaningful strikethrough, trimming its UTF-8 range as the sweep moves.
pub(crate) fn label(id: usize, key: &str, text: &str, status: &str, font: rune::TextStyle, ink: rune::Color, muted: rune::Color) -> rune::El {
        let active = note(key, status);
        let phase = phase(key, status);
        let color = if awui_view::todo_tree::is_done(status) { if active { crate::theme::srgb_mix(ink, muted, phase.done) } else { muted } } else { ink };
        let mut label = rune::text(text.to_string()).key(format!("todo-text-{id}")).font(font).color(color).wrap().grow(1.0).min_w(0.0);
        if awui_view::todo_tree::is_done(status) {
            let end = if active { ((text.len() as f32 * phase.sweep).floor() as usize).min(text.len()) } else { text.len() };
            let end = text.floor_char_boundary(end);
            label = label.text_decoration(rune::TextDecoration::strikethrough(0..end).color(color).thickness(1.0));
        }
        label
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn one_flip_strikes_once_then_settles_history_does_not_redraw() {
        let mut clock = Completion::default();
        assert!(!clock.note("row", "pending", 0.0, false));
        assert!(clock.note("row", "completed", 0.0, false));
        let phase = clock.phase("row", "completed", 0.1, false);
        assert!(phase.sweep > 0.9 && phase.sweep < 1.0, "{phase:?}");
        // Later identical updates keep the latched phase, not a new starting timestamp.
        clock.note("row", "completed", 1.0, false);
        assert_eq!(clock.phase("row", "completed", 1.0, false), Phase { stroke: 1.0, sweep: 1.0, done: 1.0 });
        let mut history = Completion::default();
        assert!(!history.note("row", "completed", 0.0, false));
        assert_eq!(history.phase("row", "completed", 0.0, false), Phase { stroke: 1.0, sweep: 1.0, done: 1.0 });
        assert!(!clock.note("row", "pending", 2.0, false));
        assert_eq!(clock.phase("row", "pending", 2.0, false), Phase { stroke: 0.0, sweep: 0.0, done: 0.0 });
    }

    #[test]
    fn reduce_motion_never_latches_a_new_phase() {
        let mut clock = Completion::default();
        clock.note("row", "pending", 0.0, true);
        assert!(!clock.note("row", "completed", 0.0, true));
        assert_eq!(clock.phase("row", "completed", 0.1, true), Phase { stroke: 1.0, sweep: 1.0, done: 1.0 });
    }
}
