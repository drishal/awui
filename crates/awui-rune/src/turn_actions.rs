//! More actions for one answer. The prompt id identifies the server's actual turn ordinal.
//! Main and side read disjoint source arrays; no action calls `State.session` for a side turn.
use rune::{col, row, text, El};
use crate::{State, theme::{self, Theme}, icons, ui::icon};

pub fn menu(s: &State, window: (f32, f32)) -> Option<El> {
    let (side, id) = s.turn_menu.clone()?;
    let t = &s.theme;
    let mut body = col().key("turn-actions-menu").w_full().px(10.0).py(8.0).gap(4.0);
    let timing_id = id.clone();
    body = body.child(action(t, "timing", icons::GAUGE, "Timing", move |s: &mut State| {
        let at = turn_index(s, side, &timing_id);
        s.show_turn_timing(side, at);
        s.turn_menu = None;
    }));
    if !side {
        let asking = id.clone();
        let restoring = id.clone();
        body = body.child(action(t, "ask", icons::CHAT, "Ask about this turn", move |s: &mut State| {
            let ordinal = s.source.iter().find(|turn| turn.id == asking).map_or(1, |turn| turn.through as u64);
            s.side_question.turn = Some(ordinal);
            s.side_question.error = None;
            s.turn_menu = None;
        }));
        body = body.child(action(t, "checkpoint", icons::UNDO, "Undo file changes from this turn", move |s: &mut State| {
            let ordinal = s.source.iter().find(|turn| turn.id == restoring).map_or(1, |turn| turn.through as u64);
            s.open_restore_for(ordinal);
            s.turn_menu = None;
        }));
    }
    Some(crate::dialog::shell(s, "turn-actions", "Turn actions", 380.0, window, |s| s.turn_menu = None, body))
}

fn turn_index(s: &State, side: bool, id: &str) -> usize {
    let source = if side { &s.side.source } else { &s.source };
    source.iter().position(|turn| turn.id == id).unwrap_or_default()
}
fn action(t: &Theme, key: &str, glyph: crate::icons::Glyph, label: &str, on_press: impl Fn(&mut State) + Clone + 'static) -> El {
    row().key(key).w_full().h(40.0).px(10.0).gap(9.0).radius(8.0).center_y().role("button").label(label.to_string()).focusable(true).hover(t.hover())
        .on_press(on_press).child(icon(key, glyph, 15.0, t.muted)).child(text(label.to_string()).font(theme::small()).color(t.text))
}
