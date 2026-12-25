//! Reading position in the transcript: the prompt that belongs at the top (`StickyPrompt.tsx`),
//! the turn currently under the viewport (`turn-spy.ts`), and the rail's chapter targets (`chapters.ts`).
//!
//! Rune measures its laid-out rows, so the shared pure selectors decide which id wins; no timer invents
//! a newest-turn highlight. A stuck prompt is the last scrolled-past one whose turn is still partly visible.
//!
//! Every measurement here is a **window** read (`memo::window_layout*`: points after the viewport's scroll,
//! as the web reads `getBoundingClientRect()`). A turn is several virtual rows, so its box is the prompt's
//! row and bubble joined to the lowest of its other drawn parts: reading the prompt row alone ends a turn
//! above its own answer, which hid the bar while the answer was still on screen.
//!
//! A read rebuilds the window whenever its value changes, and scrolling moves every row on every frame. So the live
//! reads keep only which side of a selector's own line an edge is on: a scroll costs a paint, and the window is
//! rebuilt when a prompt crosses that line, not once a frame.

use std::ops::Range;

use rune::{El, Transition, el, row, text};
use crate::model::Turn;
use crate::{State, theme};

/// The turns with a row on screen. A read is only ever made of these: asking after every turn of a long chat on every
/// frame cost more than drawing it.
pub(crate) fn turns_in_view(s: &State) -> Range<usize> {
    let (rows, seen) = (s.row_index(), &s.render_ui.visible);
    let turn = |row: usize| rows.row(row).map(|(turn, _)| turn);
    let Some(first) = turn(seen.start) else { return 0..0 };
    // The row after the last turn is the tail.
    let last = seen.end.min(rows.row_count()).checked_sub(1).and_then(turn).map_or(first, |last| last + 1);
    first.min(s.turns.len())..last.min(s.turns.len())
}

/// The stuck bar's one-based ordinal, its selected turn, and a prompt line in the shared wording.
pub fn sticky(s: &State) -> Option<(usize, String, String)> {
    // Following the live tail can push a short chat under the header as the dock grows.
    // Only overlay a reading aid once the reader has left the tail.
    if !s.off_tail { return None; }
    // `sticky_turn_with` compares a prompt's bottom with the view's top and a turn's with the bar's height. The bubble
    // is only ever a prompt and a part only ever a turn's end; the prompt's row stands in for either.
    let scroller = rune::memo::window_layout("transcript");
    let top = scroller.map_or(0.0, |rect| rect[1]);
    let bar = top + awui_view::sticky_prompt::STICKY_BAR_PX as f32;
    let side = |key: &str| {
        if key == "transcript" { return scroller; }
        let (bubble, row) = (key.starts_with("prompt-bubble-row-"), key.starts_with("turn-"));
        rune::memo::window_layout_in_with("transcript", key, move |r| {
            let bottom = r[1] + r[3];
            let side = if (bubble || row) && bottom <= top { top } else if !bubble && bottom <= bar { bar } else { f32::MAX };
            [0.0, side, 0.0, 0.0]
        })
    };
    sticky_with_layout(s, &side, turns_in_view(s))
}

/// A layout read injection for a scene/tree proof instead of a real window. The rects are window points,
/// the same space the live read gives, so a test never has to write the process's shared scroll position.
#[cfg(test)]
pub fn sticky_for_test(s: &State, layout: &(impl Fn(&str) -> Option<[f32; 4]> + ?Sized)) -> Option<(usize, String, String)> {
    sticky_with_layout(s, layout, 0..s.turns.len())
}

/// The bar the rows on screen call for by their exact rects, to hold the live reads' coarser answer against.
#[cfg(test)]
pub fn sticky_in_view_for_test(s: &State, layout: &(impl Fn(&str) -> Option<[f32; 4]> + ?Sized)) -> Option<(usize, String, String)> {
    if s.off_tail { sticky_with_layout(s, layout, turns_in_view(s)) } else { None }
}

/// The rail's turn by the exact rects, likewise.
#[cfg(test)]
pub fn active_in_view_for_test(s: &State, layout: &(impl Fn(&str) -> Option<[f32; 4]> + ?Sized)) -> Option<String> { active_id_at(s, layout, turns_in_view(s)) }

fn sticky_with_layout(s: &State, layout: &(impl Fn(&str) -> Option<[f32; 4]> + ?Sized), view: Range<usize>) -> Option<(usize, String, String)> {
    let top = layout("transcript").map_or(0.0, |rect| rect[1]);
    let prompts: Vec<usize> = view.filter(|at| !s.turns[*at].prompt.is_empty()).collect();
    let found = awui_view::sticky_prompt::sticky_turn_with(prompts.len(), |index| turn_box(&s.turns[prompts[index]], top, layout), awui_view::sticky_prompt::STICKY_BAR_PX);
    let at = *prompts.get(usize::try_from(found).ok()?)?;
    let ordinal = s.turns[..at].iter().filter(|turn| !turn.prompt.is_empty()).count();
    Some((ordinal, s.turns[at].id.clone(), awui_view::sticky_prompt::sticky_line(&s.turns[at].prompt)))
}

/// The drawn parts of a turn after its prompt, in the row order `transcript_rows` builds them.
fn part_keys(turn: &Turn) -> [Option<String>; 4] {
    [
        turn.process.as_ref().map(|process| format!("proc-{}", process.id)),
        turn.plan.as_ref().map(|_| format!("plan-{}", turn.id)),
        (!turn.answer.is_empty()).then(|| format!("ans-{}", turn.id)),
        (!turn.files.is_empty() && !turn.running).then(|| format!("files-{}", turn.id)),
    ]
}

/// A turn as the bar reads it: the prompt bubble's bottom and the turn's own bottom, from the scroller's `top`. The
/// bottom is the lowest drawn part, so a run, an answer or a file summary keeps the turn open. The parts stack in row
/// order, so the last one drawn is the lowest and the others needn't be read. A prompt the window no longer holds is
/// above the parts it does: a long answer keeps its prompt named to its end.
fn turn_box(turn: &Turn, top: f32, layout: &(impl Fn(&str) -> Option<[f32; 4]> + ?Sized)) -> Option<awui_view::sticky_prompt::TurnBox> {
    let low = |rect: [f32; 4]| f64::from(rect[1] + rect[3] - top);
    let prompt = || layout(&format!("turn-{}", turn.id)).map(low);
    let bottom = part_keys(turn).into_iter().rev().flatten().find_map(|key| layout(&key)).map(low).or_else(prompt)?;
    let bubble = layout(&format!("prompt-bubble-row-{}", turn.id)).map(low);
    Some(awui_view::sticky_prompt::TurnBox { prompt_bottom: bubble.or_else(prompt).unwrap_or(-1.0), bottom })
}

/// The current chapter is read from where the rows actually sit; three prompts is still the web's threshold.
#[cfg(test)]
pub fn active_id_for_test(s: &State, layout: &(impl Fn(&str) -> Option<[f32; 4]> + ?Sized)) -> Option<String> { active_id_at(s, layout, 0..s.turns.len()) }

pub fn active_id(s: &State) -> Option<String> {
    // The scroller is the scope itself, not a row inside it: a scoped read here asked for
    // `transcript/transcript` and fell back to 0, which read every row 90 px too low.
    let scroller = rune::memo::window_layout("transcript");
    let line = scroller.map_or(0.0, |rect| rect[1]) + awui_view::turn_spy::READ_OFFSET as f32;
    active_id_at(s, &|key| {
        if key == "transcript" { scroller } else { rune::memo::window_layout_in_with("transcript", key, move |r| [0.0, if r[1] <= line { f32::MIN } else { f32::MAX }, 0.0, 0.0]) }
    }, turns_in_view(s))
}

/// The same decision with the layout read injected, so a position is proved headlessly. Window points on both
/// sides: the scroller's own top (`"transcript"`) and each prompt row's top, exactly the pair `turn-spy.ts` compares.
fn active_id_at(s: &State, layout: &(impl Fn(&str) -> Option<[f32; 4]> + ?Sized), view: Range<usize>) -> Option<String> {
    if s.turns.len() < awui_view::turn_spy::MIN_PROMPTS { return None; }
    let top = |key: &str| layout(key).map(|rect| f64::from(rect[1]));
    let tops: Vec<Option<f64>> = s.turns[view.clone()].iter().map(|turn| top(&format!("turn-{}", turn.id))).collect();
    let at = awui_view::turn_spy::active_turn_in(top("transcript").unwrap_or(0.0), view.start, &tops);
    s.turns.get(at).map(|turn| turn.id.clone())
}

pub fn bar(s: &State) -> Option<El> {
    let (ordinal, id, line) = sticky(s)?;
    let th = &s.theme;
    let key = format!("sticky-prompt-{id}");
    let click = id.clone();
    // A rounded pill on the chat column (never a square strip), centred in a transparent wrapper so the transcript scrolls visibly beside it.
    let pill = row().key(key).role("button").label(awui_view::sticky_prompt::sticky_label(ordinal as f64 + 1.0, &line))
        .focusable(true).w_full().max_w(crate::ui::chat_col(s)).h(32.0).px(12.0).gap(8.0).center_y().radius(16.0).fill(th.dock()).border(1.0, th.hairline_strong()).hover(th.hover())
        .on_press(move |_s: &mut State, tx: &mut rune::Tx| tx.scroll_key_to(format!("turn-{click}"), 0.0))
        .child(row().px(6.0).py(1.0).radius(8.0).fill(th.surface).child(text(format!("#{}", ordinal + 1)).font(theme::label()).color(th.muted)))
        // The web's `.sticky-text` is `--chat-small - 0.5px`; the 17 px line leaves the pill's 6 px inset on both
        // edges (a bordered card insets its text, and the pill is the web's 32 px tall).
        .child(text(line).font(rune::TextStyle::new(12.5, 400.0).lh(17.0)).color(th.text_2).truncate().grow(1.0).min_w(0.0));
    Some(row().key(format!("sticky-wrap-{id}")).w_full().justify_center().pt(6.0).px(12.0)
        .child(pill)
        // `bar-in` on the spring; the web unmounts the bar at once, with no exit.
        .transition(Transition::offset(0.0, -10.0).combined(Transition::opacity())).transition_motion(theme::SPRING_ANIM, rune::Anim::INSTANT))
}

/// A rail tick keeps its full 12 px target and only its small mark stretches: the current turn's 18 px and the
/// page ink, a live run's the accent, and every other one the hairline. A phone gets no rail (the chapters card
/// in the context sheet is its outline), and short chats have no outline at all.
pub fn tick(s: &State, at: usize, turn: &Turn, active: bool) -> El {
    let th = &s.theme;
    let label = crate::ui::rail_label(&turn.prompt);
    let key = format!("rail-{at}");
    let id = turn.id.clone();
    // The web's two states stack: `is-live` repaints the tick in the accent and `is-active` stretches it, so a live
    // current turn is long and accented.
    let width = if active { 18.0 } else { 12.0 };
    let ink = if turn.running { th.accent } else if active { th.text } else { th.hairline_strong() };
    row().key(key).w(26.0).h(12.0).pr(4.0).center_y().items_end().role("button")
        .label(format!("Turn {}: {label}", at + 1)).focusable(true).hover(th.accent.alpha(0.13))
        .on_press(move |_s: &mut State, tx: &mut rune::Tx| tx.scroll_key_to(format!("turn-{id}"), 0.0))
        .child(el().key(format!("rail-tick-{at}")).w(width).h(3.0).radius(2.0).fill(ink))
}
