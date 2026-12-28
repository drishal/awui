//! Page zoom, as a browser's: Ctrl+= (or Ctrl++) makes the whole window larger, Ctrl+− smaller, Ctrl+0 puts it back
//! (⌘ on a Mac). The web needs no code for this, its browser does it; a native window has to answer the keys itself.
//!
//! The factor is a device preference, so it survives a restart and a popped-out chat opens at the same size. Rune's own
//! page zoom does the drawing (`Cx::zoom`): layout sees a smaller or larger window, so a zoomed-in window falls back to
//! the narrow layouts just as a browser's does, and the pointer and the terminal's cells follow.

use rune::{Key, KeyEvent, Tx};

use crate::State;

const PREF: &str = "zoom";
/// The stops a browser steps through, without its extremes: under half size nothing here can be read, and past three
/// times it an ordinary window holds no more than the composer.
const STEPS: &[f64] = &[0.5, 0.67, 0.75, 0.8, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Zoom {
    In,
    Out,
    Reset,
}

/// This device's factor; anything a hand-edited file says is kept within the stops.
pub fn factor(s: &State) -> f64 {
    s.prefs.number(PREF).map_or(1.0, |k| k.clamp(STEPS[0], STEPS[STEPS.len() - 1]))
}

/// The next stop from `now`. A factor between two stops moves to the nearer one in that direction.
fn step(now: f64, zoom: Zoom) -> f64 {
    const SAME: f64 = 0.001;
    match zoom {
        Zoom::In => STEPS.iter().copied().find(|k| *k > now + SAME).unwrap_or(now),
        Zoom::Out => STEPS.iter().rev().copied().find(|k| *k < now - SAME).unwrap_or(now),
        Zoom::Reset => 1.0,
    }
}

pub fn apply(s: &mut State, zoom: Zoom) {
    let next = step(factor(s), zoom);
    // Full size is the absence of a choice, so a reset leaves nothing behind in the file.
    s.prefs.set_number(PREF, (next != 1.0).then_some(next));
    s.toasts.say("zoom", &format!("Zoom {:.0}%", next * 100.0), s.now);
}

/// Which zoom a key asks for. The digit and sign keys also arrive from the number pad. Shift counts for `+` only, which
/// needs it on most layouts: Ctrl+Shift+− is Ctrl+_, the shell's undo, and stays the terminal's.
fn wanted(key: &KeyEvent) -> Option<Zoom> {
    if key.mods.alt { return None; }
    match key.key {
        Key::Command('=' | '+') => Some(Zoom::In),
        Key::Command('-') if !key.mods.shift => Some(Zoom::Out),
        Key::Command('0') if !key.mods.shift => Some(Zoom::Reset),
        _ => None,
    }
}

/// Answer a zoom key, wherever the focus is.
pub fn key(s: &mut State, key: &KeyEvent, tx: &mut Tx) -> bool {
    let Some(zoom) = wanted(key) else { return false };
    apply(s, zoom);
    // The terminal's grid is fitted in poll.
    tx.request_poll();
    true
}
