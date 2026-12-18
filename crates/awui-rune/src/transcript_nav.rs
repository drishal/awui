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

use rune::{El, Transition, el, row, text};
use crate::model::Turn;
use crate::{State, theme};

/// The stuck bar's one-based ordinal, its selected turn, and a prompt line in the shared wording.
pub fn sticky(s: &State) -> Option<(usize, String, String)> {
    // Following the live tail can push a short chat under the header as the dock grows.
    // Only overlay a reading aid once the reader has left the tail.
    if crate::FROM_END.with(|end| end.get()) <= 0.0 { return None; }
    let prompts: Vec<&Turn> = s.turns.iter().filter(|turn| !turn.prompt.is_empty()).collect();
    if prompts.is_empty() { return None; }
    sticky_with_layout(s, &|key| rune::memo::window_layout_in("transcript", key))
}

/// A layout read injection for a scene/tree proof instead of a real window. The rects are window points,
/// the same space the live read gives, so a test never has to write the process's shared scroll position.
#[cfg(test)]
pub fn sticky_for_test(s: &State, layout: &(impl Fn(&str) -> Option<[f32; 4]> + ?Sized)) -> Option<(usize, String, String)> {
    sticky_with_layout(s, layout)
}

fn sticky_with_layout(s: &State, layout: &(impl Fn(&str) -> Option<[f32; 4]> + ?Sized)) -> Option<(usize, String, String)> {
    let prompts: Vec<&Turn> = s.turns.iter().filter(|turn| !turn.prompt.is_empty()).collect();
    // The web's rule reads an undrawn turn as "above the view", which holds for its oldest-last paging. A native
    // window sits wherever the reader is, so an undrawn turn after the window is *below*: without that, the tail
    // of a long chat counted as scrolled past and the bar vanished while its answer was still on screen.
    let span = built_span(&prompts, layout);
    let found = awui_view::sticky_prompt::sticky_turn_with(prompts.len(), |index| match prompts.get(index).and_then(|turn| turn_box(turn, layout)) {
        Some(box_) => Some(box_),
        None => match span {
            Some((first, _)) if index < first => Some(awui_view::sticky_prompt::TurnBox { prompt_bottom: -1.0, bottom: -1.0 }),
            Some((_, last)) if index > last => Some(awui_view::sticky_prompt::TurnBox { prompt_bottom: f64::MAX, bottom: f64::MAX }),
            _ => None,
        },
    }, awui_view::sticky_prompt::STICKY_BAR_PX);
    if found < 0 { return None; }
    let index = found as usize;
    let turn = prompts.get(index)?;
    Some((index, turn.id.clone(), awui_view::sticky_prompt::sticky_line(&turn.prompt)))
}

/// The contiguous run of `prompts` a virtual transcript has built, as `(first, last)`. The rows form one window, so
/// two binary searches cover it; `None` when `layout` knows none of them (the first frame, or a demo transcript).
fn built_span(prompts: &[&Turn], layout: &(impl Fn(&str) -> Option<[f32; 4]> + ?Sized)) -> Option<(usize, usize)> {
    let built = |index: usize| prompts.get(index).and_then(|turn| layout(&format!("turn-{}", turn.id))).is_some();
    let (mut low, mut high) = (0usize, prompts.len());
    while low < high {
        let mid = (low + high) / 2;
        if built(mid) { high = mid; } else { low = mid + 1; }
    }
    let first = low;
    let (mut low, mut high) = (first, prompts.len());
    while low < high {
        let mid = (low + high) / 2;
        if built(mid) { low = mid + 1; } else { high = mid; }
    }
    (first < prompts.len()).then(|| (first, low.saturating_sub(1)))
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

/// A turn as the bar reads it: the prompt bubble's bottom and the turn's own bottom, in window points. The
/// bottom is the lowest drawn part, so a run, an answer or a file summary keeps the turn open; a part the
/// window has not mounted falls back to the prompt's row.
fn turn_box(turn: &Turn, layout: &(impl Fn(&str) -> Option<[f32; 4]> + ?Sized)) -> Option<awui_view::sticky_prompt::TurnBox> {
    let prompt = layout(&format!("turn-{}", turn.id))?;
    let bubble = layout(&format!("prompt-bubble-row-{}", turn.id));
    let bottom = std::iter::once(prompt)
        .chain(part_keys(turn).into_iter().flatten().filter_map(|key| layout(&key)))
        .map(|rect| f64::from(rect[1] + rect[3]))
        .fold(f64::NEG_INFINITY, f64::max);
    Some(awui_view::sticky_prompt::TurnBox {
        prompt_bottom: f64::from(bubble.map_or(prompt[1] + prompt[3], |rect| rect[1] + rect[3])),
        bottom,
    })
}

/// The current chapter is read from where the rows actually sit; three prompts is still the web's threshold.
#[cfg(test)]
pub fn active_id_for_test(s: &State, layout: &(impl Fn(&str) -> Option<[f32; 4]> + ?Sized)) -> Option<String> { active_id_at(s, layout) }

pub fn active_id(s: &State) -> Option<String> {
    if s.turns.len() < awui_view::turn_spy::MIN_PROMPTS { return None; }
    active_id_at(s, &|key| {
        // The scroller is the scope itself, not a row inside it: a scoped read here asked for
        // `transcript/transcript` and fell back to 0, which read every row 90 px too low.
        if key == "transcript" { rune::memo::window_layout("transcript") } else { rune::memo::window_layout_in("transcript", key) }
    })
}

/// The same decision with the layout read injected, so a position is proved headlessly. Window points on both
/// sides: the scroller's own top (`"transcript"`) and each prompt row's top, exactly the pair `turn-spy.ts` compares.
pub fn active_id_at(s: &State, layout: &(impl Fn(&str) -> Option<[f32; 4]> + ?Sized)) -> Option<String> {
    let scroller_top = layout("transcript").map_or(0.0, |rect| f64::from(rect[1]));
    // Every turn keeps its place in the list, measured or not: the window is partial, and dropping the unbuilt
    // rows made a three-turn chat look too short to have a current chapter at all.
    let rows: Vec<(String, Option<f64>)> = s.turns.iter().map(|turn| {
        (turn.id.clone(), layout(&format!("turn-{}", turn.id)).map(|rect| f64::from(rect[1])))
    }).collect();
    awui_view::turn_spy::active_turn_of(scroller_top, &rows)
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
