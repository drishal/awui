//! Find in this chat (`FindBar.tsx`, `find.ts`): Ctrl+F or the palette opens a small card at the transcript's top right with
//! the query, "n of m", and previous / next. Matching is the ported `find.ts` (`awui_view::find`) over the web's own turns:
//! each prompt and answer, and the folded work as its rows say it (case-insensitive, no overlaps, every occurrence
//! counted). Stepping reveals the row that holds the current match, opens its run when the match is inside it, and the
//! drawn words themselves take the mark: every occurrence in a row's text is painted through `El::highlight_texts`, the
//! native counterpart of the web's CSS Custom Highlight API, and the row holding the current occurrence is painted in
//! the stronger ink. Paint only, so a mark never re-wraps a line. The turn keeps its wash as well, so a hit whose row is
//! folded away still names the turn it lives in.
//!
//! Enter steps forward, Shift+Enter back, Escape closes and returns focus to the composer.

use std::collections::HashMap;

use awui_view::find::{find_byte_ranges, find_offsets, find_turns, ToolSentence};
use awui_view::model::Turn;
use awui_view::turns::ToolItem;
use rune::{Color, El, TextEdit, TextHighlight, TextStyle, col, row, text};
use rune_kit::TextInput;

use crate::theme;
use crate::ui::{icon, icon_button, icons};
use crate::State;

/// The find card's inset from the stage's top, its height, and the gap a row keeps below it. The card floats over
/// the transcript's top, so a hit revealed at the very top edge would sit under it: `CLEARANCE` is the top margin a
/// step lands the hit on (the web's `view.top + 48` band, here the card's own bottom plus a row gap), and the
/// transcript keeps the same inset at its top while the bar is open so even the first row clears the card at scroll 0.
const CARD_TOP: f32 = 10.0;
const CARD_H: f32 = 40.0;
pub const CLEARANCE: f32 = CARD_TOP + CARD_H + 8.0;

/// What the bar keeps: whether it is open, the query, and which occurrence is current.
pub struct FindState {
    pub open: bool,
    pub text: TextEdit,
    /// The occurrence being stepped, or `None` before the first step: the web starts at -1 and shows "0 of N", so the
    /// first Enter lands on the first match instead of skipping it.
    pub at: Option<usize>,
    /// Where in its answer that occurrence stands: the answer's block, and which of the block's own matches it is.
    pub spot: Option<(usize, usize)>,
    /// What the chat holds from before its compaction, once a word has been looked for.
    pub earlier: Option<crate::find_earlier::Earlier>,
}

impl Default for FindState {
    fn default() -> Self {
        FindState { open: false, text: TextEdit::new(""), at: None, spot: None, earlier: None }
    }
}

/// The turn id of every occurrence of the query, in reading order (a turn with three hits appears three times).
pub fn hits(s: &State) -> Vec<String> {
    hits_with_ordinals(s).into_iter().map(|(id, _)| id).collect()
}

/// Each occurrence's turn and zero-based index within that turn, using the shared find count.
pub fn hits_with_ordinals(s: &State) -> Vec<(String, usize)> {
    let query = s.find.text.text.trim();
    if !s.find.open || query.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    if s.source.is_empty() {
        // A demo scene has drawn turns and no record behind them: its prompts and answers are all there is to search.
        for t in &s.turns {
            let n = find_offsets(&t.prompt, query).len() + find_offsets(&t.answer, query).len();
            out.extend((0..n).map(|ordinal| (t.id.clone(), ordinal)));
        }
        return out;
    }
    let said = sentences(&s.turns);
    for found in find_turns(&s.source, query, 60, |item| sentence(&said, item)) {
        out.extend((0..found.count).map(|ordinal| (found.turn_id.clone(), ordinal)));
    }
    out
}

/// Each drawn call's words by its id: the folded work is searched as its rows read, not as its raw arguments.
fn sentences(turns: &[Turn]) -> HashMap<&str, ToolSentence> {
    turns.iter().filter_map(|t| t.process.as_ref()).flat_map(|p| p.tools()).map(|call| {
        let text = [call.verb.as_str(), call.target.as_str(), call.tail.as_str()].iter().filter(|part| !part.is_empty()).copied().collect::<Vec<_>>().join(" ");
        let facts = if call.fact.is_empty() { Vec::new() } else { vec![call.fact.clone()] };
        (call.id.as_str(), ToolSentence { text, facts, error: Some(call.error.clone()).filter(|e| !e.is_empty()) })
    }).collect()
}

fn sentence(said: &HashMap<&str, ToolSentence>, item: &ToolItem) -> ToolSentence {
    said.get(item.id.as_str()).cloned().unwrap_or_else(|| ToolSentence { text: item.summary.clone(), facts: Vec::new(), error: None })
}

/// The find bar's paint over one drawn row: every occurrence in the words the row shows, and the row holding the current
/// occurrence in the stronger ink. `key` is the row's own key, so the marks belong to exactly one row and a test can
/// find one by name. The web marks the current *range*; a row here may draw several texts (paragraphs, a call's sentence),
/// so the whole current row takes the lead ink — the row is what stepping reveals.
pub fn mark(s: &State, row: El, key: &str) -> El {
    let query = s.find.text.text.trim();
    if !s.find.open || query.is_empty() { return row; }
    let current = s.find_hit.as_ref().is_some_and(|hit| hit.key() == key);
    let (back, ink) = if current { (s.theme.warn.alpha(0.70), Some(s.theme.bg)) } else { (s.theme.warn.alpha(0.30), None) };
    let mut at = 0usize;
    row.highlight_texts(move |content| {
        find_byte_ranges(content, query).into_iter().map(|range| {
            let mut highlight = TextHighlight::new(range, back).key(format!("find-hit-{key}-{at}"));
            if let Some(ink) = ink { highlight = highlight.color(ink); }
            at += 1;
            highlight
        }).collect::<Vec<_>>()
    })
}

/// How find marks a Markdown body: whether it holds the occurrence being stepped (the stronger ink), and the key
/// its highlights take (`{key}-{part}-{block}`), so a step or a test can name the very glyphs that matched.
#[derive(Clone, Copy)]
pub struct Marks<'a> {
    pub current: bool,
    /// Which block, and which of its own matches, is that occurrence; `None` marks the whole body as holding it.
    pub spot: Option<(usize, usize)>,
    pub key: &'a str,
}

/// The marks a Markdown body takes while find is open, or `None` when the bar is closed or the source holds no match.
/// The kit's own finder maps the query onto the *drawn* words (emphasis marks, backticks and link syntax are gone by
/// then), so an answer's marks land on the glyphs the parse drew, not on the source's punctuation. The ranges go into
/// the Markdown builder, whose cache is keyed on them, so a keystroke re-renders exactly the bodies it marks. `part` is
/// the block's place in its answer; the occurrence being stepped is marked apart, under `{key}-now`.
pub fn markdown(s: &State, source: &str, marks: Marks<'_>, part: usize) -> Option<Vec<(Vec<std::ops::Range<usize>>, rune_kit::Highlight)>> {
    let query = s.find.text.text.trim();
    if !s.find.open || query.is_empty() { return None; }
    let paint = |strong: bool, key: String| {
        let highlight = rune_kit::Highlight::new().bg(s.theme.warn.alpha(if strong { 0.70 } else { 0.30 })).radius(2.0).key(key);
        if strong { highlight.color(s.theme.bg) } else { highlight }
    };
    let mut blocks = crate::markdown_ui::find(source, query);
    if blocks.is_empty() { return None; }
    let now = marks.spot.filter(|spot| marks.current && spot.0 == part).and_then(|(_, nth)| {
        let mut left = nth.min(blocks.iter().map(Vec::len).sum::<usize>().checked_sub(1)?);
        blocks.iter_mut().find_map(|ranges| if left < ranges.len() { Some(ranges.remove(left)) } else { left -= ranges.len(); None })
    });
    let whole = marks.current && marks.spot.is_none();
    Some(blocks.into_iter().enumerate().filter(|(_, ranges)| !ranges.is_empty())
        .map(|(block, ranges)| (ranges, paint(whole, format!("{}-{part}-{block}", marks.key))))
        .chain(now.map(|range| (vec![range], paint(true, format!("{}-now", marks.key)))))
        .collect())
}

/// Where the `ordinal`th occurrence in a Markdown body stands (its block, and which of the block's own it is), and the
/// places to go through to it from the body's `row`: the block, then the words. Code and a table mark none, so a step
/// lands on the block itself. `(i, j)` is what the body's blocks are keyed by.
pub fn places_in(source: &str, streaming: bool, query: &str, mut ordinal: usize, row: &str, key: &str, (i, j): (usize, usize)) -> Option<((usize, usize), [String; 2])> {
    use crate::feed::Block;
    let (blocks, _) = crate::feed::blocks(source, streaming);
    let mut last = None;
    for (at, block) in blocks.iter().enumerate() {
        let here = match block {
            Block::Prose(source) => find_offsets(source, query).len(),
            Block::Code { lines, .. } => find_offsets(&lines.join("\n"), query).len(),
            Block::Table { head, rows } => std::iter::once(head).chain(rows).flatten().map(|cell| find_offsets(cell, query).len()).sum(),
        };
        let spot = |nth| {
            let block_key = crate::ui::block_key(block, i, j, at);
            let words = if matches!(block, Block::Prose(_)) { format!("{key}-now") } else { block_key.clone() };
            Some(((at, nth), [format!("{key}-blocks/{block_key}"), format!("{row}/{words}")]))
        };
        if ordinal < here { return spot(ordinal); }
        ordinal -= here;
        if here > 0 { last = spot(here - 1); }
    }
    last // words the blocks do not draw, a fence's language among them
}

/// Whether this turn's answer draws the occurrence being stepped: the row `ans-{id}` is what find reveals.
pub fn holds_answer(s: &State, turn_id: &str) -> bool {
    s.find_hit.as_ref().is_some_and(|hit| matches!(hit, crate::find_exact::Target::Answer { turn_id: id } if id == turn_id))
}

/// What a find change says to a drawn row's memo: the query, whether the bar is open, and the occurrence being stepped.
/// Only those three change a row's marks, so a status tick never repaints a mounted row for find.
pub fn version(s: &State) -> u64 {
    use std::hash::Hash;
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    s.find.open.hash(&mut hasher);
    s.find.text.text.hash(&mut hasher);
    s.find.at.hash(&mut hasher);
    s.agent_panel.as_ref().and_then(|panel| panel.at).hash(&mut hasher);
    s.find_hit.as_ref().map(crate::find_exact::Target::key).hash(&mut hasher);
    std::hash::Hasher::finish(&hasher)
}

/// Which wash a turn wears: 0 none, 1 it holds a match, 2 it holds the current one.
pub fn wash(s: &State, turn_id: &str) -> u8 {
    let found = hits(s);
    if found.is_empty() {
        return 0;
    }
    if s.find.at.and_then(|at| found.get(at.min(found.len() - 1))).is_some_and(|id| id == turn_id) {
        2
    } else if found.iter().any(|id| id == turn_id) {
        1
    } else {
        0
    }
}

pub fn open(s: &mut State) {
    s.find.open = true;
    s.find.text.focused = true;
    s.find.at = None;
    s.find.spot = None;
    s.find_hit = None;
    s.draft.focused = false;
}

pub fn close(s: &mut State) {
    s.find.open = false;
    s.find.at = None;
    s.find.spot = None;
    s.find.earlier = None;
    s.find_hit = None;
    s.draft.focused = true;
}

/// Move to the next (`dir` 1) or previous (-1) occurrence, wrapping, and bring its turn into view.
pub fn step(s: &mut State, dir: i32, tx: &mut rune::Tx) {
    let found = hits_with_ordinals(s);
    if found.is_empty() {
        s.find_hit = None;
        return;
    }
    let at = awui_view::find::step_match(s.find.at.map_or(-1.0, |at| at as f64), found.len() as f64, i64::from(dir)) as usize;
    s.find.at = Some(at);
    let (turn_id, ordinal) = found[at].clone();
    let query = s.find.text.text.trim().to_string();
    let native_index = s.turns.iter().position(|turn| turn.id == turn_id);
    let source = native_index.and_then(|index| s.source.get(index));
    let visible = source.map_or_else(|| format!("{}\n{}", s.turns.iter().find(|turn| turn.id == turn_id).map_or("", |turn| turn.prompt.as_str()), s.turns.iter().find(|turn| turn.id == turn_id).map_or("", |turn| turn.answer.as_str())), |turn| format!("{}\n{}", turn.prompt.as_ref().map_or("", |prompt| prompt.text.as_str()), turn.answer.as_ref().map_or("", |answer| answer.text.as_str())));
    let visible_total = find_offsets(&visible, &query).len();
    let mut hit = if s.source.is_empty() {
        // A demo turn has no record, so its prompt's occurrences come first and its answer's after, the order the
        // count itself reads; each names its own row.
        match s.turns.iter().find(|turn| turn.id == turn_id) {
            Some(turn) if ordinal < find_offsets(&turn.prompt, &query).len() => Some(crate::find_exact::Target::Prompt { turn_id: turn_id.clone() }),
            Some(_) if ordinal < visible_total => Some(crate::find_exact::Target::Answer { turn_id: turn_id.clone() }),
            Some(turn) => crate::find_exact::from_turn(turn, &query).into_iter().next(),
            None => None,
        }
    } else if ordinal < visible_total {
        let source = source.unwrap();
        let prompts = find_offsets(source.prompt.as_ref().map_or("", |prompt| prompt.text.as_str()), &query).len();
        Some(if ordinal < prompts { crate::find_exact::Target::Prompt { turn_id: turn_id.clone() } } else { crate::find_exact::Target::Answer { turn_id: turn_id.clone() } })
    } else {
        crate::find_exact::source_work_target(source.unwrap(), &sentences(&s.turns), &query, ordinal - visible_total)
    };
    if let Some(hit) = &mut hit {
        if let Some(turn) = s.turns.iter().find(|turn| turn.id == turn_id) { crate::find_exact::bind_process(hit, turn); }
        let turn = s.turns.iter().find(|turn| turn.id == turn_id);
        for key in crate::find_exact::open_keys(hit).into_iter().chain(crate::find_exact::stretch_fold(hit, turn)) { s.open.insert(key); }
        // Land the hit itself (its row, or the very words in a long answer) at the clearance, not at the viewport's top edge: `scroll_into_view` stops at the
        // first pixel of the row, which is where the find card floats. Instant, as the web's find scroll is.
        let mut places = crate::find_exact::places(hit, turn);
        let prompts = source.and_then(|turn| turn.prompt.as_ref()).map(|prompt| prompt.text.as_str())
            .or_else(|| s.turns.iter().find(|turn| turn.id == turn_id).map(|turn| turn.prompt.as_str())).map_or(0, |prompt| find_offsets(prompt, &query).len());
        if let crate::find_exact::Target::Answer { turn_id } = hit
            && let Some(turn) = s.turns.iter().find(|turn| turn.id == *turn_id)
            && let Some((spot, more)) = places_in(&turn.answer, turn.running, &query, ordinal - prompts, &places[0], &format!("find-ans-{turn_id}"), (0, 0)) {
            s.find.spot = Some(spot);
            places.extend(more);
        }
        land(places.into(), "transcript", CLEARANCE, tx);
    }
    s.find_hit = hit;
}

/// Go to each place in turn. A long answer lays out only the blocks near the view, so its row, then the block, then the
/// words are each there to go to only once the one before is laid out.
pub fn land(mut places: std::collections::VecDeque<String>, scroller: &'static str, at: f32, tx: &mut rune::Tx) {
    let Some(place) = places.pop_front() else { return };
    tx.scroll_key_to(place, at);
    if !places.is_empty() {
        tx.read_highlights_after_layout(scroller, [String::new()], move |_: &mut State, _, tx| land(places, scroller, at, tx));
    }
}

/// The card: a search mark, the field, the count, previous and next, close. Absent while closed.
pub fn bar(s: &State) -> Option<El> {
    if !s.find.open {
        return None;
    }
    let t = &s.theme;
    let found = hits(s);
    let query = !s.find.text.text.trim().is_empty();
    let word = if !query {
        String::new()
    } else if found.is_empty() {
        "No results".to_string()
    } else {
        // "0 of N" before the first step, as the web's `${current + 1} of ${matchCount}` reads.
        format!("{} of {}", s.find.at.map_or(0, |at| (at + 1).min(found.len())), found.len())
    };
    // On a phone the card would run off the stage's left edge at the desktop width: the field yields, the count and
    // the three controls keep their size.
    let narrow = rune::memo::layout_with("stage", |rect| rect[2]).is_some_and(|width| width < 480.0);
    let field = TextInput::new(&s.find.text)
        .label("Find in chat")
        .plain()
        .width(Some(if narrow { 112.0 } else { 190.0 }))
        .placeholder("Find in chat")
        .on_edit(|s: &mut State| {
            s.find.at = None;
            s.find.spot = None;
            s.find_hit = None;
            &mut s.find.text
        })
        .on_key(|s: &mut State, k: &rune::KeyEvent, tx: &mut rune::Tx| {
            if matches!(k.key, rune::Key::Enter) && k.mods.shift {
                step(s, -1, tx);
                return true;
            }
            false
        })
        .on_submit(|s: &mut State, tx: &mut rune::Tx| step(s, 1, tx))
        .build(&s.kit)
        .key("find-input");
    let card = row()
        .key("find-card")
        .h(CARD_H)
        .pl(12.0)
        .pr(6.0)
        .gap(6.0)
        .center_y()
        .radius(10.0)
        .fill(t.dock())
        .border(1.0, t.hairline_strong())
        .shadow(8.0, 24.0, Color::p3(0.0, 0.0, 0.0).alpha(0.35))
        .on_escape(|s: &mut State, _tx: &mut rune::Tx| close(s))
        .transition(theme::pop_down())
        .transition_motion(theme::SPRING_ANIM, theme::LEAVE)
        .child(icon("find-mark", icons::SEARCH, 14.0, t.muted))
        .child(field)
        .child(text(word).font(TextStyle::new(12.0, 500.0).lh(16.0)).color(if query && found.is_empty() { t.danger } else { t.muted }))
        .children(crate::find_earlier::button(s))
        .child(icon_button("find-prev", icons::CHEVRON_UP, "Previous match", t.muted, t).on_press(|s: &mut State, tx: &mut rune::Tx| step(s, -1, tx)))
        .child(icon_button("find-next", icons::CHEVRON_DOWN, "Next match", t.muted, t).on_press(|s: &mut State, tx: &mut rune::Tx| step(s, 1, tx)))
        .child(icon_button("find-close", icons::X, "Close find", t.muted, t).on_press(|s: &mut State| close(s)));
    // Top right of the stage, clear of the transcript's own scrollbar.
    Some(col().key("find-wrap").absolute(0.0, CARD_TOP).w_full().items_end().pr(26.0).child(card))
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_count_wraps_in_both_directions() {
        let n = 3i32;
        assert_eq!((2i32 + 1).rem_euclid(n), 0);
        assert_eq!((0i32 - 1).rem_euclid(n), 2);
    }
}
