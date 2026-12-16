//! A run's rows that arrive while the chat is on screen slide in, as the web's do (`arrivals.ts`,
//! `.is-arriving` in `motion.css`).
//!
//! The web marks an item new when it was not in the chat's last render: a chat opened, switched to or
//! loaded shows at once (its items are all known on the first render), and a render bringing more than
//! four new items at a time is a load (a resume, a page of history), not live output, so none of them
//! move. A new call fades and drops 4 px into place over 0.28 s (`row-in`); a thought, a request or a
//! notice 3 px over 0.22 s (`slide-in`); a reply between calls rises 6 px over 0.18 s (`turn-in`), all
//! on `--ease-out`. Only paint moves: an arriving row takes its height at once, so the rows under it
//! step down in one frame rather than slide down it as it grows.
//!
//! Rune plays an entrance only in a commit an input caused, and a run's rows come from the server, so
//! its own transitions would mount them still. This draws the same keyframes from the frame's clock
//! instead: the poll hook notes what is new after the frame's data has landed (`tick`), and each new
//! row's offset and opacity follow the curve until it lands (`arrive`). Reduced motion notes nothing.

use std::collections::{HashMap, HashSet};

use awui_view::model::{Step, Turn};
use rune::{Easing, El, Spring, Tx};

use crate::State;
use crate::theme;

/// More new rows than this at once is a load, not live output (`arrivals.ts`'s `BULK`).
const BULK: usize = 4;

/// One of the web's three entrances.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Entrance {
    /// `row-in`: a call (and a delegation, which is one) fades and drops 4 px over 0.28 s.
    Row,
    /// `slide-in`: a thought, a request or a notice fades and drops 3 px over 0.22 s.
    Slide,
    /// `turn-in`: a reply between calls fades and rises 6 px over `--dur-enter`.
    Reply,
}

impl Entrance {
    fn of(step: &Step) -> Self {
        match step {
            Step::Tool(_) | Step::Agents { .. } => Entrance::Row,
            Step::Reply { .. } => Entrance::Reply,
            Step::Thought { .. } | Step::Text { .. } | Step::Waiting { .. } | Step::Settled { .. } | Step::Notice(_) => Entrance::Slide,
        }
    }

    /// The keyframe's start: how far the row sits from its place (down is positive), and how long it takes to land.
    fn from(self) -> (f32, f64) {
        match self {
            Entrance::Row => (-4.0, 0.28),
            Entrance::Slide => (-3.0, 0.22),
            Entrance::Reply => (6.0, 0.18),
        }
    }
}

/// A step's item id, which the web keys its arrival on.
pub(crate) fn step_id(step: &Step) -> &str {
    match step {
        Step::Tool(call) => &call.id,
        Step::Notice(notice) => &notice.id,
        Step::Agents { id, .. }
        | Step::Thought { id, .. }
        | Step::Reply { id, .. }
        | Step::Text { id, .. }
        | Step::Waiting { id, .. }
        | Step::Settled { id, .. } => id,
    }
}

struct Fresh {
    at: f64,
    turn: String,
    entrance: Entrance,
}

/// What the chat on screen already showed, and the rows still landing.
#[derive(Default)]
pub(crate) struct Arrivals {
    chat: Option<Option<String>>,
    turns: HashSet<String>,
    known: HashSet<String>,
    fresh: HashMap<String, Fresh>,
    now: f64,
}

impl Arrivals {
    /// Where a turn's arriving rows are (each one's time in whole milliseconds), so its transcript row
    /// rebuilds once a frame while one lands and never otherwise.
    pub(crate) fn phase(&self, turn: &str) -> u64 {
        self.fresh.iter().filter(|(_, f)| f.turn == turn).fold(0u64, |acc, (id, f)| {
            let ms = ((self.now - f.at).max(0.0) * 1000.0) as u64;
            acc.wrapping_add(ms.wrapping_mul(31).wrapping_add(id.len() as u64 + 1))
        })
    }

    /// Whether any row is landing now.
    pub(crate) fn active(&self) -> bool {
        !self.fresh.is_empty()
    }

    /// Note the frame's rows: a new chat's are all known; after that, what a running turn gains (or a turn
    /// that is new) arrives, unless more than `BULK` came at once. Returns whether anything is landing.
    fn note(&mut self, chat: Option<&str>, turns: &[Turn], clock: f64, reduced: bool) -> bool {
        self.now = clock;
        let switched = self.chat.as_ref().map(|c| c.as_deref()) != Some(chat);
        if switched {
            self.chat = Some(chat.map(str::to_string));
            self.turns.clear();
            self.known.clear();
            self.fresh.clear();
        }
        let mut added: Vec<(String, String, Entrance)> = Vec::new();
        for turn in turns {
            // A settled turn that was already here gains nothing; only a running one, or one new to the chat, is read.
            let new_turn = self.turns.insert(turn.id.clone());
            if !new_turn && !turn.running {
                continue;
            }
            for step in turn.process.iter().chain(turn.work_after.iter()).flat_map(|p| p.steps.iter()) {
                let id = step_id(step);
                if !self.known.contains(id) {
                    self.known.insert(id.to_string());
                    if !switched {
                        added.push((id.to_string(), turn.id.clone(), Entrance::of(step)));
                    }
                }
            }
        }
        self.fresh.retain(|_, f| clock - f.at < f.entrance.from().1);
        if added.len() > BULK {
            self.fresh.clear();
        } else if !reduced {
            for (id, turn, entrance) in added {
                self.fresh.insert(id, Fresh { at: clock, turn, entrance });
            }
        }
        self.active()
    }
}

/// The poll hook's step, after the frame's data has landed: note what arrived, and wake the next frame while anything lands.
pub(crate) fn tick(s: &mut State, clock: f64, tx: &mut Tx) -> bool {
    let chat = s.session.as_ref().map(|x| x.chat_id.as_str());
    let was = s.gives.arrivals.active();
    let landing = s.gives.arrivals.note(chat, &s.turns, clock, s.reduced);
    if landing {
        tx.wake_at(clock);
    }
    was || landing
}

/// `row` as the step `id`, at its entrance's frame if it is arriving.
pub(crate) fn arrive(s: &State, id: &str, row: El) -> El {
    let arrivals = &s.gives.arrivals;
    let Some(f) = arrivals.fresh.get(id) else { return row };
    let (dy, dur) = f.entrance.from();
    let e = EASE_OUT.eval((((arrivals.now - f.at) / dur) as f32).clamp(0.0, 1.0));
    row.offset(0.0, dy * (1.0 - e)).opacity(e).offset_motion(Spring::NONE).opacity_motion(Spring::NONE)
}

/// `--ease-out`.
const EASE_OUT: Easing = theme::EASE_OUT;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_curves_start_where_the_web_keyframes_do() {
        assert_eq!(Entrance::Row.from(), (-4.0, 0.28));
        assert_eq!(Entrance::Slide.from(), (-3.0, 0.22));
        assert_eq!(Entrance::Reply.from(), (6.0, 0.18));
    }
}
