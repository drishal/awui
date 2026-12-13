//! Reading position in the transcript: the prompt that belongs at the top (`StickyPrompt.tsx`),
//! the turn currently under the viewport (`turn-spy.ts`), and the rail's chapter targets (`chapters.ts`).
//!
//! Rune measures its laid-out rows, so the shared pure selectors decide which id wins; no timer invents
//! a newest-turn highlight. A stuck prompt is the last scrolled-past one whose turn is still partly visible.

use rune::{El, Transition, el, row, text};
use crate::model::Turn;
use crate::{State, theme};

/// The stuck bar's one-based ordinal, its selected turn, and a prompt line in the shared wording.
pub fn sticky(s: &State) -> Option<(usize, String, String)> {
    let prompts: Vec<&Turn> = s.turns.iter().filter(|turn| !turn.prompt.is_empty()).collect();
    if prompts.is_empty() { return None; }
    sticky_with_layout(s, transcript_offset(), &|key| rune::memo::window_layout_in("transcript", key))
}

fn transcript_offset() -> f64 {
    f32::from_bits(crate::TRANSCRIPT_OFFSET_Y.load(std::sync::atomic::Ordering::Relaxed)) as f64
}

/// A layout read injection for a scene/tree proof instead of a timer. The offset is passed in,
/// so a test never has to write the process's shared scroll position.
#[cfg(test)]
pub fn sticky_for_test(s: &State, top: f64, layout: &(impl Fn(&str) -> Option<[f32; 4]> + ?Sized)) -> Option<(usize, String, String)> {
    sticky_with_layout(s, top, layout)
}

fn sticky_with_layout(s: &State, top: f64, layout: &(impl Fn(&str) -> Option<[f32; 4]> + ?Sized)) -> Option<(usize, String, String)> {
    let prompts: Vec<&Turn> = s.turns.iter().filter(|turn| !turn.prompt.is_empty()).collect();
    let found = awui_view::sticky_prompt::sticky_turn_with(prompts.len(), |index| {
        let turn = prompts.get(index)?;
        let bubble = layout(&format!("prompt-bubble-row-{}", turn.id)).or_else(|| layout(&format!("turn-{}", turn.id)));
        let whole = layout(&format!("turn-{}", turn.id))?;
        Some(awui_view::sticky_prompt::TurnBox {
            prompt_bottom: bubble.map_or(whole[1], |rect| rect[1] + rect[3]) as f64 - top,
            bottom: (whole[1] + whole[3]) as f64 - top,
        })
    }, awui_view::sticky_prompt::STICKY_BAR_PX);
    if found < 0 { return None; }
    let index = found as usize;
    let turn = prompts.get(index)?;
    Some((index, turn.id.clone(), awui_view::sticky_prompt::sticky_line(&turn.prompt)))
}

/// The current chapter is read from where columns actually sit; three prompts is still the web's threshold.
#[cfg(test)]
pub fn active_id_for_test(s: &State, top: f64, layout: &(impl Fn(&str) -> Option<[f32; 4]> + ?Sized)) -> Option<String> { active_id_at(s, top, layout) }

pub fn active_id(s: &State) -> Option<String> {
    if s.turns.len() < awui_view::turn_spy::MIN_PROMPTS { return None; }
    active_id_at(s, transcript_offset(), &|key| rune::memo::window_layout_in("transcript", key))
        .or_else(|| s.turns.last().map(|turn| turn.id.clone()))
}

/// The same decision with the layout read and the scroll offset injected, so a position is proved headlessly.
pub fn active_id_at(s: &State, scroll_y: f64, layout: &(impl Fn(&str) -> Option<[f32; 4]> + ?Sized)) -> Option<String> {
    let scroller_top = layout("transcript").map_or(0.0, |rect| rect[1]) as f64;
    let rows: Vec<(String, f64)> = s.turns.iter().filter_map(|turn| {
        let rect = layout(&format!("turn-{}", turn.id))?;
        Some((turn.id.clone(), rect[1] as f64 - scroll_y))
    }).collect();
    awui_view::turn_spy::active_turn(scroller_top, &rows)
}

pub fn bar(s: &State) -> Option<El> {
    let (ordinal, id, line) = sticky(s)?;
    let th = &s.theme;
    let key = format!("sticky-prompt-{id}");
    let click = id.clone();
    // A rounded pill on the chat column (never a square strip), centred in a transparent wrapper so the transcript scrolls visibly beside it.
    let pill = row().key(key).role("button").label(awui_view::sticky_prompt::sticky_label(ordinal as f64 + 1.0, &line))
        .focusable(true).w_full().max_w(crate::ui::chat_col(s)).h(32.0).px(12.0).gap(8.0).center_y().radius(16.0).fill(th.dock()).border(1.0, th.hairline_strong()).hover(th.hover())
        .on_press(move |_s: &mut State, tx: &mut rune::Tx| tx.scroll_into_view_in("transcript", format!("turn-{click}")))
        .child(row().px(6.0).py(1.0).radius(8.0).fill(th.surface).child(text(format!("#{}", ordinal + 1)).font(theme::label()).color(th.muted)))
        .child(text(line).font(theme::small()).color(th.text_2).truncate().grow(1.0).min_w(0.0));
    Some(row().key(format!("sticky-wrap-{id}")).w_full().justify_center().pt(6.0).px(12.0)
        .child(pill)
        .transition(Transition::offset(0.0, -10.0).combined(Transition::opacity())).transition_motion(theme::SPRING_ANIM, theme::LEAVE))
}

/// Real chapters replace the demo's "youngest tick" rule while layout supplies a current id.
pub fn active_chapter(s: &State) -> Option<String> {
    if s.source.is_empty() {
        if s.turns.len() < awui_view::turn_spy::MIN_PROMPTS { return None; }
        return active_id(s);
    }
    let ids = awui_view::chapters::chapters(&s.source);
    active_id(s).or_else(|| ids.last().map(|chapter| chapter.id.clone()))
}

/// A rail tick keeps its full 12 px target and only its small mark stretches.
pub fn tick(s: &State, at: usize, turn: &Turn, active: bool) -> El {
    let th = &s.theme;
    let label = crate::ui::rail_label(&turn.prompt);
    let key = format!("rail-{at}");
    let id = turn.id.clone();
    row().key(key).w(26.0).h(12.0).pr(4.0).center_y().items_end().role("button")
        .label(format!("Turn {}: {label}", at + 1)).focusable(true).hover(th.accent.alpha(0.13))
        .on_press(move |_s: &mut State, tx: &mut rune::Tx| tx.scroll_into_view_in("transcript", format!("turn-{id}")))
        .child(el().w(if active { 18.0 } else { 12.0 }).h(3.0).radius(2.0).fill(if active { th.accent } else { th.hairline_strong() }))
}
