//! Find in chat, past a compaction. A chat reopened after one starts at its summary, and the server still reads what came
//! before it (`GET /api/chats/{id}/earlier`). The first word looked for fetches that once; the bar then says how many
//! places it holds, and pressing that opens the "Earlier conversation" sheet on the newest of them, with its own steps.
//! Reading and matching both happen off the window's thread: it can be megabytes.

use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::Duration;

use awui_view::find::find_offsets;
use awui_view::model::Turn;
use rune::{El, TextStyle, Tx, row, text};

use crate::find_exact::{Target, from_turn, open_keys};
use crate::find_ui::{Marks, land, places_in};
use crate::ui::{icon_button, icons};
use crate::{State, theme};

/// A place in the earlier conversation: its turn, and what of it holds the words.
#[derive(Clone, Debug, PartialEq)]
pub struct Hit { pub turn: usize, pub part: Part }

#[derive(Clone, Debug, PartialEq)]
pub enum Part { Prompt(usize), Answer(usize), Work(Target) }

pub struct Earlier {
    chat: String,
    /// `None` while it is being read, and after a read that failed.
    turns: Option<Arc<Vec<Turn>>>,
    truncated: bool,
    reading: Option<Receiver<Result<(Vec<Turn>, bool), String>>>,
    query: String,
    hits: Vec<Hit>,
    matching: Option<(String, Receiver<Vec<Hit>>)>,
}

fn matches(turns: &[Turn], query: &str) -> Vec<Hit> {
    turns.iter().enumerate().flat_map(|(turn, t)| {
        let prompts = (0..find_offsets(&t.prompt, query).len()).map(Part::Prompt);
        let answers = (0..find_offsets(&t.answer, query).len()).map(Part::Answer);
        prompts.chain(from_turn(t, query).into_iter().map(Part::Work)).chain(answers).map(move |part| Hit { turn, part }).collect::<Vec<_>>()
    }).collect()
}

fn query(s: &State) -> Option<&str> { Some(s.find.text.text.trim()).filter(|query| s.find.open && !query.is_empty()) }

/// The places found for the words in the bar now.
pub fn hits(s: &State) -> &[Hit] {
    s.find.earlier.as_ref().filter(|earlier| query(s) == Some(earlier.query.as_str())).map_or(&[], |earlier| &earlier.hits)
}

pub fn poll(s: &mut State, tx: &mut Tx) -> bool {
    let Some(query) = query(s).map(str::to_string) else { return false };
    let Some(chat) = s.session.as_ref().filter(|session| session.value["items"][0]["earlier"] == true).map(|session| session.chat_id.clone()) else { return false };
    if s.find.earlier.as_ref().is_none_or(|earlier| earlier.chat != chat) {
        let Some(client) = crate::metadata_client(s) else { return false };
        let (done, reading) = channel();
        s.find.earlier = Some(Earlier { chat: chat.clone(), turns: None, truncated: false, reading: Some(reading), query: String::new(), hits: Vec::new(), matching: None });
        std::thread::spawn(move || {
            let read = client.earlier_conversation(&chat).map_err(|error| error.to_string());
            let _ = done.send(read.map(|value| (crate::agent_transcript_ui::turns_of(&value, false, true), value["truncated"] == true)));
        });
    }
    let Some(earlier) = &mut s.find.earlier else { return false };
    let mut changed = false;
    match earlier.reading.as_ref().map(Receiver::try_recv) {
        Some(Ok(Ok((turns, truncated)))) => { (earlier.turns, earlier.truncated, earlier.reading) = (Some(Arc::new(turns)), truncated, None); }
        // The bar keeps to the transcript it has; the divider's own sheet says what went wrong.
        Some(Ok(Err(_)) | Err(TryRecvError::Disconnected)) => earlier.reading = None,
        Some(Err(TryRecvError::Empty)) | None => {}
    }
    if let Some((asked, matching)) = &earlier.matching && let Ok(hits) = matching.try_recv() {
        (earlier.query, earlier.hits, earlier.matching) = (asked.clone(), hits, None);
        changed = true;
    }
    if let Some(turns) = &earlier.turns && earlier.query != query && earlier.matching.is_none() {
        let (done, matching) = channel();
        let (turns, wanted) = (turns.clone(), query.clone());
        earlier.matching = Some((query, matching));
        std::thread::spawn(move || { let _ = done.send(matches(&turns, &wanted)); });
    }
    if earlier.reading.is_some() || earlier.matching.is_some() { tx.wake_after(Duration::from_millis(16)); }
    changed
}

/// The bar's way there: how many places the earlier conversation holds.
pub fn button(s: &State) -> Option<El> {
    let (t, count) = (&s.theme, hits(s).len());
    (count > 0).then(|| row().key("find-earlier").h(28.0).px(8.0).center().radius(8.0).hover_fill(t.hover())
        .role("button").label(format!("{count} in the earlier conversation")).focusable(true)
        .on_press(|s: &mut State, tx: &mut Tx| open(s, tx))
        .child(text(format!("{count} earlier")).font(TextStyle::new(12.0, 500.0).lh(16.0)).color(t.accent)))
}

fn open(s: &mut State, tx: &mut Tx) {
    let Some(earlier) = &s.find.earlier else { return };
    let mut panel = crate::agent_transcript_ui::earlier_panel(&earlier.chat, s.now);
    panel.loading = false;
    panel.turns = earlier.turns.as_deref().cloned().unwrap_or_default();
    panel.truncated = earlier.truncated;
    s.agent_panel = Some(panel);
    step(s, -1, tx);
}

/// A still of a chat whose earlier conversation holds the words looked for; `open` with its sheet.
pub fn scene(s: &mut State, turns: Vec<Turn>, query: &str, open_sheet: bool) {
    crate::find_ui::open(s);
    s.find.text = rune::TextEdit::new(query);
    let hits = matches(&turns, query);
    let chat = s.session.as_ref().map(|session| session.chat_id.clone()).unwrap_or_default();
    s.find.earlier = Some(Earlier { chat, turns: Some(Arc::new(turns)), truncated: false, reading: None, query: query.into(), hits, matching: None });
    if open_sheet { open(s, &mut Tx::default()); }
}

/// The place the sheet stands at, once a step has been made in it.
pub fn current(s: &State) -> Option<&Hit> {
    let panel = s.agent_panel.as_ref().filter(|panel| panel.earlier)?;
    hits(s).get(panel.at?)
}

fn step(s: &mut State, dir: i64, tx: &mut Tx) {
    let count = hits(s).len();
    let Some(panel) = &mut s.agent_panel else { return };
    if count == 0 { return; }
    panel.at = Some(awui_view::find::step_match(panel.at.map_or(-1.0, |at| at as f64), count as f64, dir) as usize);
    let Some(hit) = current(s).cloned() else { return };
    let row = format!("run-panel-row-{}", hit.turn);
    let mut places = vec![format!("run-panel-turns/{row}")];
    match &hit.part {
        Part::Work(target) => {
            let fold = s.agent_panel.as_ref().and_then(|panel| crate::find_exact::stretch_fold(target, panel.turns.get(hit.turn)));
            for key in open_keys(target).into_iter().chain(fold) { s.open.insert(key); }
            places.push(format!("{row}/{}", target.key()));
        }
        Part::Prompt(nth) | Part::Answer(nth) => {
            let Some(turn) = s.agent_panel.as_ref().and_then(|panel| panel.turns.get(hit.turn)) else { return };
            let (source, j) = if matches!(hit.part, Part::Prompt(_)) { (&turn.prompt, 250) } else { (&turn.answer, 251) };
            let query = s.find.text.text.trim().to_string();
            if let Some((spot, more)) = places_in(source, false, &query, *nth, &row, &key(hit.turn, j), (hit.turn, j)) {
                places.extend(more);
                if let Some(panel) = &mut s.agent_panel { panel.spot = Some(spot); }
            }
        }
    }
    land(places.into(), "run-panel-body", 12.0, tx);
}

fn key(turn: usize, j: usize) -> String { format!("find-earlier-{turn}-{j}") }

/// How find marks a prompt (`j` 250) or an answer (251) of the sheet, drawn by `draw`.
pub fn marked(s: &State, turn: usize, j: usize, draw: impl FnOnce(Option<Marks<'_>>) -> El) -> El {
    if !s.agent_panel.as_ref().is_some_and(|panel| panel.earlier) { return draw(None); }
    let spot = current(s).filter(|hit| hit.turn == turn && matches!((&hit.part, j), (Part::Prompt(_), 250) | (Part::Answer(_), 251)))
        .and_then(|_| s.agent_panel.as_ref()?.spot);
    draw(Some(Marks { current: spot.is_some(), spot, key: &key(turn, j) }))
}

/// The sheet's work, its words marked as the chat's own are.
pub fn work(s: &State, card: El, id: &str) -> El {
    if s.agent_panel.as_ref().is_some_and(|panel| panel.earlier) { crate::find_ui::mark(s, card, &format!("find-earlier-{id}")) } else { card }
}

/// Whether the sheet stands at this call.
pub fn at_call(s: &State, id: &str) -> bool {
    current(s).is_some_and(|hit| matches!(&hit.part, Part::Work(Target::Call { call_id, .. }) if call_id == id))
}

/// The sheet's own steps, in its head.
pub fn steps(s: &State) -> Option<El> {
    let (t, count) = (&s.theme, hits(s).len());
    let at = s.agent_panel.as_ref().filter(|panel| panel.earlier && count > 0)?.at.map_or(0, |at| (at + 1).min(count));
    Some(row().key("run-panel-find").gap(4.0).center_y()
        .child(text(format!("{at} of {count}")).font(theme::small()).color(t.muted))
        .child(icon_button("run-panel-prev", icons::CHEVRON_UP, "Previous match", t.muted, t).on_press(|s: &mut State, tx: &mut Tx| step(s, -1, tx)))
        .child(icon_button("run-panel-next", icons::CHEVRON_DOWN, "Next match", t.muted, t).on_press(|s: &mut State, tx: &mut Tx| step(s, 1, tx))))
}

#[cfg(test)]
#[path = "find_earlier_tests.rs"]
mod tests;
