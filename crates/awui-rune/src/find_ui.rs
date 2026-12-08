//! Find in this chat (`FindBar.tsx`, `find.ts`): Ctrl+F or the palette opens a small card at the transcript's top right with
//! the query, "n of m", and previous / next. Matching is the ported `find.ts` (`awui_view::find`) over the web's own turns:
//! each prompt and answer, and the folded work as its rows say it (case-insensitive, no overlaps, every occurrence
//! counted). Stepping scrolls the matching turn into view, opens its run when the match is inside it, and the turn wears a
//! wash, the current one a stronger one. The web paints the exact words with the CSS Custom Highlight API; this client has no DOM to range over,
//! so it marks the turn that holds the match rather than the glyphs.
//!
//! Enter steps forward, Shift+Enter back, Escape closes and returns focus to the composer.

use std::collections::HashMap;

use awui_view::find::{find_offsets, find_turns, folds_to_open, ToolSentence};
use awui_view::model::Turn;
use awui_view::turns::ToolItem;
use rune::{Color, El, TextEdit, TextStyle, Transition, col, row, text};
use rune_kit::TextInput;

use crate::theme;
use crate::ui::{icon, icon_button, icons};
use crate::State;

/// What the bar keeps: whether it is open, the query, and which occurrence is current.
pub struct FindState {
    pub open: bool,
    pub text: TextEdit,
    pub at: usize,
}

impl Default for FindState {
    fn default() -> Self {
        FindState { open: false, text: TextEdit::new(""), at: 0 }
    }
}

/// The turn id of every occurrence of the query, in reading order (a turn with three hits appears three times).
pub fn hits(s: &State) -> Vec<String> {
    let query = s.find.text.text.trim();
    if !s.find.open || query.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    if s.source.is_empty() {
        // A demo scene has drawn turns and no record behind them: its prompts and answers are all there is to search.
        for t in &s.turns {
            let n = find_offsets(&t.prompt, query).len() + find_offsets(&t.answer, query).len();
            out.extend(std::iter::repeat_n(t.id.clone(), n));
        }
        return out;
    }
    let said = sentences(&s.turns);
    for found in find_turns(&s.source, query, 60, |item| sentence(&said, item)) {
        out.extend(std::iter::repeat_n(found.turn_id, found.count));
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

/// Which wash a turn wears: 0 none, 1 it holds a match, 2 it holds the current one.
pub fn wash(s: &State, turn_id: &str) -> u8 {
    let found = hits(s);
    if found.is_empty() {
        return 0;
    }
    if found.get(s.find.at.min(found.len() - 1)).is_some_and(|id| id == turn_id) {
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
    s.draft.focused = false;
}

pub fn close(s: &mut State) {
    s.find.open = false;
    s.find.at = 0;
    s.draft.focused = true;
}

/// Move to the next (`dir` 1) or previous (-1) occurrence, wrapping, and bring its turn into view.
pub fn step(s: &mut State, dir: i32, tx: &mut rune::Tx) {
    let found = hits(s);
    if found.is_empty() {
        return;
    }
    let n = found.len() as i32;
    s.find.at = (s.find.at as i32 + dir).rem_euclid(n) as usize;
    let turn_id = found[s.find.at].clone();
    // A match inside the run's rows is only visible with the run open, as the web opens the fold that holds it.
    let said = sentences(&s.turns);
    let query = s.find.text.text.trim().to_string();
    if folds_to_open(&s.source, &query, |item| sentence(&said, item)).contains(&turn_id)
        && let Some(p) = s.turns.iter().find(|t| t.id == turn_id).and_then(|t| t.process.as_ref()) {
        s.open.insert(format!("proc-{}", p.id));
    }
    tx.scroll_into_view(format!("turn-{turn_id}"));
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
        format!("{} of {}", s.find.at.min(found.len() - 1) + 1, found.len())
    };
    let field = TextInput::new(&s.find.text)
        .label("Find in chat")
        .plain()
        .width(Some(190.0))
        .placeholder("Find in chat")
        .on_edit(|s: &mut State| {
            s.find.at = 0;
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
        .h(40.0)
        .pl(12.0)
        .pr(6.0)
        .gap(6.0)
        .center_y()
        .radius(12.0)
        .fill(t.dock())
        .border(1.0, t.hairline_strong())
        .shadow(8.0, 24.0, Color::p3(0.0, 0.0, 0.0).alpha(0.35))
        .on_escape(|s: &mut State, _tx: &mut rune::Tx| close(s))
        .transition(Transition::opacity())
        .transition_motion(theme::SPRING_ANIM, theme::LEAVE)
        .child(icon("find-mark", icons::SEARCH, 14.0, t.muted))
        .child(field)
        .child(text(word).font(TextStyle::new(12.0, 500.0).lh(16.0)).color(if query && found.is_empty() { t.danger } else { t.muted }))
        .child(icon_button("find-prev", icons::CHEVRON_UP, "Previous match", t.muted, t).on_press_tx(|s: &mut State, tx: &mut rune::Tx| step(s, -1, tx)))
        .child(icon_button("find-next", icons::CHEVRON_DOWN, "Next match", t.muted, t).on_press_tx(|s: &mut State, tx: &mut rune::Tx| step(s, 1, tx)))
        .child(icon_button("find-close", icons::X, "Close find", t.muted, t).on_press(|s: &mut State| close(s)));
    // Top right of the stage, clear of the transcript's own scrollbar.
    Some(col().key("find-wrap").absolute(0.0, 10.0).w_full().items_end().pr(26.0).child(card))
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
