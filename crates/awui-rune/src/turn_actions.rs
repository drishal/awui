//! More actions for one answer. The prompt id identifies the server's actual turn ordinal.
//! Main and side read disjoint source arrays; no action calls `State.session` for a side turn.
use rune::{col, row, text, El};
use crate::{State, theme::{self, Theme}, icons, ui::icon};

pub fn menu(s: &State, window: (f32, f32)) -> Option<El> {
    let (side, id) = s.turn_menu.clone()?;
    let t = &s.theme;
    let mut body = col().key("turn-actions-menu").w_full().px(10.0).py(8.0).gap(4.0);
    // The web's answer menu (`Conversation.tsx` Answer `more`): Timing, Ask about this turn,
    // Second opinion, Fork from here, Undo file changes from here — plus Quote in message from
    // the phone sheet, the one whole-reply quote a touch reader can make.
    let quoting = id.clone();
    body = body.child(action(t, "quote", icons::EDIT, "Quote in message", move |s: &mut State| {
        let source = if side { &s.side.source } else { &*s.source };
        let text = source.iter().find(|turn| turn.id == quoting).and_then(|turn| turn.answer.as_ref()).map(|answer| answer.text.clone()).unwrap_or_default();
        if !text.trim().is_empty() {
            crate::prompt_ui::put_in_draft(s, &awui_view::prompt_parts::as_quote(&text));
        }
        s.turn_menu = None;
    }));
    let through = {
        let source = if side { &s.side.source } else { &*s.source };
        source.iter().find(|turn| turn.id == id).map_or(0, |turn| turn.through as u64)
    };
    let timing_id = id.clone();
    body = body.child(action(t, "timing", icons::GAUGE, "Timing", move |s: &mut State| {
        let at = turn_index(s, side, &timing_id);
        s.show_turn_timing(side, at);
        s.turn_menu = None;
    }));
    if !side && through > 0 && crate::second_opinion_ui::offered(s) {
        body = body.child(action(t, "opinion", icons::SPARK, "Second opinion", move |s: &mut State| {
            s.opinion_ask = Some(crate::second_opinion_ui::OpinionAsk::new(s, through));
            s.turn_menu = None;
        }));
    }
    let can_fork = through > 0 && (if side { s.side.session.as_ref() } else { s.session.as_ref() }).is_some_and(|session| session.capability("supportsFork"));
    if can_fork {
        body = body.child(action(t, "fork", icons::FORK, "Fork from here", move |s: &mut State| {
            s.fork_turn(side, through);
            s.turn_menu = None;
        }));
    }
    if !side {
        let asking = id.clone();
        let restoring = id.clone();
        body = body.child(action(t, "ask", icons::CHAT, "Ask about this turn", move |s: &mut State| {
            let ordinal = s.source.iter().find(|turn| turn.id == asking).map_or(1, |turn| turn.through as u64);
            s.side_question.turn = Some(ordinal);
            s.side_question.error = None;
            s.turn_menu = None;
        }));
        body = body.child(action(t, "checkpoint", icons::UNDO, "Undo file changes from here", move |s: &mut State| {
            let ordinal = s.source.iter().find(|turn| turn.id == restoring).map_or(1, |turn| turn.through as u64);
            s.open_restore_for(ordinal);
            s.turn_menu = None;
        }));
    }
    Some(crate::dialog::shell(s, "turn-actions", "Turn actions", 380.0, window, |s| s.turn_menu = None, body))
}

fn turn_index(s: &State, side: bool, id: &str) -> usize {
    let source = if side { &s.side.source } else { &*s.source };
    source.iter().position(|turn| turn.id == id).unwrap_or_default()
}
fn action(t: &Theme, key: &str, glyph: crate::icons::Glyph, label: &str, on_press: impl Fn(&mut State) + Clone + 'static) -> El {
    let r = row().key(key).w_full().h(40.0).px(10.0).gap(9.0).radius(8.0).center_y().role("button").label(label.to_string()).focusable(true).hover(t.hover())
        .on_press(on_press).child(icon(format!("{key}-mark"), glyph, 15.0, t.muted)).child(text(label.to_string()).font(theme::small()).color(t.text));
    crate::ripple::row(r, key, 8.0, t.text, 0.16)
}
