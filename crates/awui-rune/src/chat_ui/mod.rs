//! The chat's turns drawn the way the web UI draws them (`conversation.css`, `tool-card.css`,
//! `approvals.css`): a prompt bubble with its meta row, the run's process card, the answer, the edit
//! summary, and the request card that waits above the composer.
//!
//! Every size, radius and weight is read off the web UI's own measured table (`scripts/ui-shot.mjs`),
//! not copied from the earlier spike: the card is `--r-lg` 12 with a 40 px head, a row is 33 px with
//! a 14 px lead, a number on the right and a 14 px chevron, and a running row wears a 2 px harness rule
//! and a 6 % tint. Motion is awui's: a body unfurls on the spring and its chevron turns with it, what
//! arrives fades up 6 px, a running call's glyph turns, and a waiting request carries one slow light
//! round its edge.

use crate::icons::Glyph;
use rune::{Color, El, Transition, col, el, text};

use crate::appearance_ui;
use crate::model::{Kind, Turn};
use crate::theme::{self, Theme};
use crate::ui::{chat_col, icons};
use crate::State;
use crate::transcript_rows;

mod agents;
mod answer;
mod buttons;
mod notice;
mod process;
mod prompt;
mod request;
mod thought;
mod tool;

use answer::{answer, edit_summary, plan_card};
use process::process_card;
use prompt::prompt;

#[allow(unused_imports)] // kept at its old `crate::chat_ui::*` path for callers
pub(crate) use prompt::{copy_icon, copy_icon_h, prompt_bubble_corners};
pub(crate) use tool::{copy_text_button, diff, fail_ink, output_actions, output_block, output_block_styled, output_block_with_action, output_wrap, term_cursor, test_meter_at};
#[allow(unused_imports)] // `button_tx` is kept at its old `crate::chat_ui::*` path for callers
pub use buttons::{Size, Tone, button, button_sized, button_tx, sized_button_tx};
pub use request::request_card;
pub(crate) use notice::compaction_live;
pub(crate) use process::spinner;

/// The glyph and the hue a kind's row wears (`tool-card.css`, "Tool rows by category").
fn kind_mark(kind: Kind, t: &Theme) -> (Glyph, Color) {
    match kind {
        Kind::Read => (icons::FILE, t.info),
        Kind::Search => (icons::SEARCH, t.info),
        Kind::Web => (icons::GLOBE, t.link),
        Kind::Edit => (icons::EDIT, t.orange),
        Kind::Write => (icons::FILE_PLUS, t.orange),
        Kind::Command => (icons::TERMINAL, t.muted),
        Kind::Test => (icons::FLASK, t.muted),
        Kind::Agent => (icons::AGENTS, t.thinking),
        Kind::Plan => (icons::PLAN, t.accent),
        Kind::Script => (icons::BRACES, t.muted),
        Kind::Mcp => (icons::TOOL, t.accent),
        Kind::Other => (icons::TOOL, t.accent),
    }
}

/// What a call only looked at takes the quieter ink; what changed or ran the project keeps the full one.
fn looks_only(kind: Kind) -> bool {
    matches!(kind, Kind::Read | Kind::Search | Kind::Web)
}

fn arrive() -> Transition {
    Transition::offset(0.0, 6.0).combined(Transition::opacity())
}

/// All the turns, one column, each arriving on its own. The live chat's list takes
/// [`transcript_rows::element`] instead (Rune's index-built lazy rows); this eager column
/// remains the demo transcript's own (`ui.rs::transcript`), whose turns have no record.
pub fn turns(s: &State) -> El {
    let mut col_ = col().key("turns").w_full().max_w(chat_col(s)).gap(appearance_ui::turn_gap(s)).growth(crate::fold_give::growth(s));
    for turn_ in &s.turns {
        col_ = col_.child(crate::fold_give::riding(s, turn(s, turn_)));
    }
    col_.child(el().key("transcript-tail").w_full().h(8.0))
}

/// One whole part of a turn, drawn exactly as the eager column draws it. The virtual row's
/// builder calls this; the cards are never summarised by an approximate height.
pub(crate) fn part(s: &State, t: &Turn, which: transcript_rows::Part) -> El {
    let key = which.inner_key(t);
    let row = match which {
        transcript_rows::Part::Prompt => prompt(s, t),
        transcript_rows::Part::Process => t.process.as_ref().map_or_else(el, |p| process_card(s, t, p)),
        transcript_rows::Part::Plan => t.plan.as_ref().map_or_else(el, |plan| plan_card(s, t, plan)),
        transcript_rows::Part::Answer => answer(s, t),
        transcript_rows::Part::WorkAfter => t.work_after.as_ref().map_or_else(el, |p| process_card(s, t, p)),
        transcript_rows::Part::Errors => notice::error_rows(s, t),
        transcript_rows::Part::Files => edit_summary(s, t),
        transcript_rows::Part::After => notice::after_rows(s, t),
        transcript_rows::Part::Tail => el().key("transcript-tail").w_full().h(8.0),
    };
    // Find in chat paints this row's own words, inside the memo that builds them: `highlight_texts` never reaches a
    // cached subtree from outside, so the mark has to be part of the row the builder hands back.
    crate::find_ui::mark(s, row, &key)
}

fn turn(s: &State, t: &Turn) -> El {
    let mut body = col()
        .key(format!("turn-{}", t.id))
        .w_full()
        .gap(appearance_ui::process_gap(s))
        .growth(crate::fold_give::growth(s))
        .child(crate::fold_give::riding(s, prompt(s, t)));
    // Each part rides a driven fold's edge (`fold_give::riding`): a fold inside one moves every part under it in step.
    let ride = |part: El| crate::fold_give::riding(s, part);
    if let Some(p) = &t.process {
        body = body.child(ride(process_card(s, t, p)));
    }
    if let Some(plan) = &t.plan {
        body = body.child(ride(plan_card(s, t, plan)));
    }
    if !t.answer.is_empty() {
        body = body.child(ride(answer(s, t)));
    }
    if let Some(p) = &t.work_after {
        body = body.child(ride(process_card(s, t, p)));
    }
    if !t.errors.is_empty() {
        body = body.child(ride(notice::error_rows(s, t)));
    }
    if !t.files.is_empty() && !t.running {
        body = body.child(ride(edit_summary(s, t)));
    }
    if !t.after.is_empty() {
        body = body.child(ride(notice::after_rows(s, t)));
    }
    // Find in chat: the turn that holds a match is ringed a little outside its box, the current one brightly and the others faintly.
    body = match crate::find_ui::wash(s, &t.id) {
        2 => body.radius(12.0).outline(2.0, 8.0, s.theme.accent),
        1 => body.radius(12.0).outline(1.0, 8.0, s.theme.accent.alpha(0.35)),
        _ => body,
    };
    // The demo column builds one tree per turn, so one mark over it paints every part's words at once.
    let key = format!("turn-{}", t.id);
    crate::find_ui::mark(s, body, &key).transition(arrive()).transition_motion(theme::ENTER, theme::LEAVE)
}

/// One folded turn inside a delegated run's transcript sheet (`TranscriptPanel`): the prompt as
/// the web's Brief box, then the same process card and answer the transcript draws.
pub(crate) fn panel_turn(s: &State, t: &Turn, i: usize) -> El {
    let th = &s.theme;
    let mut body = col().key(format!("run-panel-turn-{i}")).w_full().gap(8.0);
    if !t.prompt.is_empty() {
        body = body.child(
            col().key("run-panel-brief").w_full().px(12.0).py(10.0).gap(4.0).radius(12.0).fill(th.surface_2)
                .child(text("BRIEF").key("run-panel-brief-label").font(theme::label()).color(th.muted))
                .child(crate::ui::markdown_part(s, i, 250, &t.prompt, false, None)),
        );
    }
    if let Some(p) = &t.process {
        body = body.child(process_card(s, t, p));
    }
    if !t.answer.is_empty() {
        body = body.child(crate::ui::markdown_part(s, i, 251, &t.answer, t.running, None));
    }
    if let Some(p) = &t.work_after {
        body = body.child(process_card(s, t, p));
    }
    body
}

/// The unused-import guard for `Step` helpers the rows above reach by name.
#[allow(dead_code)]
fn _kinds_exist(_: &[Kind]) {}
