//! awui's own form controls drawn natively: the switch (`Switch.tsx`, `controls.css`'s `.switch`). The kit's switch is
//! OpenCode's 24 x 16 look; awui's is a 34 x 20 pill whose accent fill and 14 px thumb ride the same spring, the off knob muted
//! and the on knob the accent's ink, and a press leaves a Material ripple across the track.

use rune::{Color, El, el};

use crate::theme;
use crate::State;

const TRACK_W: f32 = 34.0;
const TRACK_H: f32 = 20.0;
const THUMB: f32 = 14.0;
const INSET: f32 = 3.0;

/// A switch: `on` is the draft's value and `toggle` runs on a press. The fill and the thumb both spring to the new state.
pub fn switch(s: &State, key: String, on: bool, label: &str, toggle: impl Fn(&mut State) + 'static) -> El {
    switch_enabled(s, key, on, label, true, toggle)
}

/// A switch that can be read-only: it keeps its drawn state, but takes no press or focus, and dims as
/// the web's disabled `Switch` does. The last harness that is on stays on through this rule.
pub fn switch_enabled(s: &State, key: String, on: bool, label: &str, enabled: bool, toggle: impl Fn(&mut State) + 'static) -> El {
    let t = &s.theme;
    // The accent fill slides in from the left behind the thumb, so the colour follows the knob rather than snapping ahead of it.
    let fill = el().key("switch-fill").absolute(0.0, 0.0).size(TRACK_W, TRACK_H).fill(t.accent).offset(if on { 0.0 } else { -TRACK_W }, 0.0).motion(theme::SPRING);
    let thumb = el()
        .key("switch-thumb")
        .absolute(INSET, INSET)
        .size(THUMB, THUMB)
        .radius(THUMB / 2.0)
        .fill(if on { t.accent_fg } else { t.muted })
        .shadow(1.0, 2.0, Color::p3(0.0, 0.0, 0.0).alpha(0.25))
        .offset(if on { TRACK_W - THUMB - INSET * 2.0 } else { 0.0 }, 0.0)
        .motion(theme::SPRING);
    let mut track = el()
        .key(key.clone())
        .role("switch")
        .label(label.to_string())
        .checked(on)
        .focusable(enabled)
        .size(TRACK_W, TRACK_H)
        .radius(TRACK_H / 2.0)
        .fill(t.active())
        .border(1.0, if on { t.accent.alpha(0.0) } else { t.hairline_strong() })
        .motion(theme::SPRING);
    if enabled {
        track = track.on_press(toggle);
    } else {
        track = track.opacity(0.5);
    }
    let track = track.child(fill);
    // The ripple spreads over the fill and under the thumb, as Material draws it.
    let track = match crate::ripple::wave(&key, t.text, 0.34) {
        Some(w) => track.child(w),
        None => track,
    };
    crate::ripple::press(track.child(thumb), &key, TRACK_H / 2.0)
}
