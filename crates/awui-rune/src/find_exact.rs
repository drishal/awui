//! Which native row holds a find match and how its scroll key reads.
//!
//! The shared `find_turns` owns occurrence totals and their source ordering. These targets consume
//! its source work items in that same order and pick the native row for the requested ordinal.
//! Presented sentences are searched, never hidden args or output; equal wording in two calls stays distinct.

use awui_view::find::{ToolSentence, find_offsets};
use awui_view::turns::{ChatItem, Turn as SourceTurn};
use crate::model::{Step, Turn};

/// The place in the transcript that holds a match: its turn or one disclosed work row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    Prompt { turn_id: String },
    Answer { turn_id: String },
    Other { turn_id: String },
    Call { turn_id: String, process_id: String, call_id: String },
    Thought { turn_id: String, process_id: String, thought_id: String },
    Reply { turn_id: String, process_id: String, reply_id: String },
}

impl Target {
    /// The native target and its fold key; prompt and answer already draw outside folds.
    pub fn key(&self) -> String {
        match self {
            // Each kind names the row that actually draws the words: an answer lives in `ans-{id}`, a separate
            // virtual row below the prompt, so revealing `turn-{id}` for an answer left it off screen.
            Target::Prompt { turn_id } => format!("turn-{turn_id}"),
            Target::Answer { turn_id } => format!("ans-{turn_id}"),
            Target::Other { turn_id } => format!("turn-{turn_id}"),
            Target::Call { call_id, .. } => format!("call-{call_id}"),
            Target::Thought { thought_id, .. } => format!("thought-{thought_id}"),
            Target::Reply { reply_id, .. } => format!("interim-{reply_id}"),
        }
    }

}

fn tool_sentence(call: &crate::model::ToolCall) -> ToolSentence {
    let text = [call.verb.as_str(), call.target.as_str(), call.tail.as_str()].iter().filter(|part| !part.is_empty()).copied().collect::<Vec<_>>().join(" ");
    let facts = if call.fact.is_empty() { Vec::new() } else { vec![call.fact.clone()] };
    ToolSentence { text, facts, error: Some(call.error.clone()).filter(|error| !error.is_empty()) }
}

/// The first work hit's target. `find_ui::hits` carries the ordinal through the same source fields;
/// matching within one field is enough to reveal its row. The shared matcher consumes exact occurrences.
pub fn source_work_target(turn: &SourceTurn, sentences: &std::collections::HashMap<&str, ToolSentence>, query: &str, mut ordinal: usize) -> Option<Target> {
    for item in turn.process.iter().chain(&turn.work_after) {
        match item {
            ChatItem::Assistant(item) => {
                for thinking in [false, true] {
                    let text = if thinking { &item.thinking } else { &item.text };
                    if find_offsets(text, query).len() > ordinal {
                        // A reply's words stand outside every fold, under the reply's own key; its
                        // thought keeps the thought key. (Exact per-kind anchors are CHAT-04's.)
                        return Some(if thinking {
                            Target::Thought { turn_id: turn.id.clone(), process_id: String::new(), thought_id: format!("{}-{}", item.id, "thought") }
                        } else {
                            Target::Reply { turn_id: turn.id.clone(), process_id: String::new(), reply_id: format!("{}-reply", item.id) }
                        });
                    }
                    ordinal = ordinal.saturating_sub(find_offsets(text, query).len());
                }
            }
            ChatItem::Tool(item) => {
                let sentence = sentences.get(item.id.as_str()).cloned().unwrap_or_else(|| ToolSentence { text: item.summary.clone(), facts: Vec::new(), error: None });
                for text in [sentence.text, sentence.facts.join(" "), sentence.error.unwrap_or_default()] {
                    if find_offsets(&text, query).len() > ordinal {
                        return Some(Target::Call { turn_id: turn.id.clone(), process_id: String::new(), call_id: item.id.clone() });
                    }
                    ordinal = ordinal.saturating_sub(find_offsets(&text, query).len());
                }
            }
            ChatItem::Notice(item) => {
                // The fold keeps a notice's words but no row draws them yet, so the turn itself is the anchor: a hit
                // that revealed nothing at all was the bug this replaces.
                if find_offsets(&item.text, query).len() > ordinal { return Some(Target::Other { turn_id: turn.id.clone() }); }
                ordinal = ordinal.saturating_sub(find_offsets(&item.text, query).len());
            }
            _ => {}
        }
    }
    None
}

/// All work targets from one drawn turn, in row order. Used by native-only fixture scenes without `source`.
pub fn from_turn(turn: &Turn, query: &str) -> Vec<Target> {
    if query.trim().is_empty() { return Vec::new(); }
    let mut out = Vec::new();
    for process in turn.process.iter().chain(turn.work_after.iter()) {
        for step in &process.steps {
            match step {
                Step::Tool(call) => {
                    let sentence = tool_sentence(call);
                    let matches = !find_offsets(&sentence.text, query).is_empty() || !find_offsets(&sentence.facts.join(" "), query).is_empty() || !find_offsets(sentence.error.as_deref().unwrap_or(""), query).is_empty();
                    if matches { out.push(Target::Call { turn_id: turn.id.clone(), process_id: process.id.clone(), call_id: call.id.clone() }); }
                }
                Step::Thought { id, text, .. } if !find_offsets(text, query).is_empty() => {
                    out.push(Target::Thought { turn_id: turn.id.clone(), process_id: process.id.clone(), thought_id: id.clone() });
                }
                Step::Reply { id, text, .. } if !find_offsets(text, query).is_empty() => {
                    out.push(Target::Reply { turn_id: turn.id.clone(), process_id: process.id.clone(), reply_id: id.clone() });
                }
                Step::Text { text, .. } if !find_offsets(text, query).is_empty() => {
                    out.push(Target::Other { turn_id: turn.id.clone() });
                }
                _ => {}
            }
        }
    }
    out
}

/// Fill in the actual process id from the native row while retaining the shared source item's id.
pub fn bind_process(target: &mut Target, turn: &Turn) {
    // The shared matcher leaves the process unnamed; the drawn turn names it, work-after included.
    let wanted = match target {
        Target::Call { call_id, .. } => Some(call_id.clone()),
        Target::Thought { thought_id, .. } => Some(thought_id.clone()),
        Target::Reply { reply_id, .. } => Some(reply_id.clone()),
        _ => None,
    };
    let Some(wanted) = wanted else { return };
    let holds = |process: &crate::model::Process| process.steps.iter().any(|step| match step {
        Step::Tool(call) => call.id == wanted,
        Step::Thought { id, .. } => id == &wanted,
        Step::Reply { id, .. } => id == &wanted,
        _ => false,
    });
    let process = turn.work_after.as_ref().filter(|process| holds(process))
        .or_else(|| turn.process.as_ref().filter(|process| holds(process)))
        .or(turn.process.as_ref())
        .map(|process| process.id.clone())
        .unwrap_or_default();
    match target {
        Target::Call { process_id, .. } | Target::Thought { process_id, .. } | Target::Reply { process_id, .. } => *process_id = process,
        _ => {}
    }
}

pub fn scroll_key(target: &Target) -> String { target.key() }

/// The step a work target names.
fn step(target: &Target) -> Option<&str> {
    match target {
        Target::Call { call_id: id, .. } | Target::Thought { thought_id: id, .. } | Target::Reply { reply_id: id, .. } => Some(id),
        _ => None,
    }
}

/// The rows of the transcript to go through to `target`, itself last: a run lays out only the stretches near the view.
pub fn places(target: &Target, turn: Option<&Turn>) -> Vec<String> {
    let mut places = way(target, turn).map_or_else(Vec::new, |(_, rows)| rows);
    if places.last() != Some(&target.key()) { places.push(target.key()); }
    places
}

/// The fold `target` stands in, when a run in stretches gives it one of its own.
pub fn stretch_fold(target: &Target, turn: Option<&Turn>) -> Option<String> { way(target, turn).map(|(fold, _)| fold) }

fn way(target: &Target, turn: Option<&Turn>) -> Option<(String, Vec<String>)> { crate::chat_ui::way_to(turn?, step(target)?) }

pub fn open_keys(target: &Target) -> Vec<String> {
    let mut keys = Vec::new();
    let process = match target { Target::Call { process_id, .. } | Target::Thought { process_id, .. } | Target::Reply { process_id, .. } => Some(process_id), _ => None };
    if let Some(process) = process { keys.push(format!("proc-{process}")); }
    if !matches!(target, Target::Prompt { .. } | Target::Answer { .. } | Target::Other { .. }) { keys.push(target.key()); }
    keys
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::ToolCall;
    #[test]
    fn a_tool_target_not_its_arguments_yields_a_row() {
        let call = ToolCall::new("c1", crate::model::Kind::Command, "Ran", "cargo test").fact("1 passed").error("one failed");
        let sentence = tool_sentence(&call);
        assert!(!find_offsets(&sentence.text, "CARGO").is_empty());
        assert!(!find_offsets(&sentence.facts[0], "1 passed").is_empty());
        assert!(!find_offsets(sentence.error.as_deref().unwrap_or(""), "one failed").is_empty());
    }
}
