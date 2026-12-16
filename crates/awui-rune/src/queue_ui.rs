//! Edit a not-yet-run queue row, never a transcript turn. Both groups replace the whole server queue so
//! web and native clients keep steering-before-follow-up order. A row that ran while edited can move
//! its changed draft into the composer; no local row is removed before the stream confirms it.

use rune::{El, col, el, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, TextArea};

use crate::{Queued, State, theme};
use awui_api::QueueState;
use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};

pub enum QueueAction { Replace, Promote(String) }

pub struct QueueEdit {
    pub steering: bool,
    pub index: usize,
    pub original: String,
    pub draft: rune::TextEdit,
}

/// The web's list concatenates the two bounded harness fields rather than inventing turn ids.
pub fn rows(queue: &QueueState) -> Vec<Queued> {
    let mut next: Vec<Queued> = queue.steering.iter().enumerate().map(|(i, text)| Queued { id: format!("steering-{i}"), text: text.clone(), steering: true }).collect();
    next.extend(queue.follow_up.iter().enumerate().map(|(i, text)| Queued { id: format!("follow-up-{i}"), text: text.clone(), steering: false }));
    next
}

/// Count equal rows from the end so the remaining rows keep their motion keys
/// when the first of several identical steers is delivered.
pub fn motion_key(rows: &[Queued], index: usize) -> String {
    let row = &rows[index];
    let copies = rows[index + 1..].iter().filter(|later| later.text == row.text && later.steering == row.steering).count();
    let mut hash = DefaultHasher::new();
    (row.text.as_str(), row.steering, copies).hash(&mut hash);
    format!("queued-prompt-{}", hash.finish())
}

pub fn arrivals(
    before: &[Queued], after: &[Queued], old_turns: &[crate::model::Turn], new_turns: &[crate::model::Turn],
) -> HashMap<String, String> {
    if before.is_empty() { return HashMap::new(); }
    let remaining: HashSet<_> = (0..after.len()).map(|i| motion_key(after, i)).collect();
    let old_ids: HashSet<_> = old_turns.iter().map(|turn| turn.id.as_str()).collect();
    let mut removed: Vec<_> = before.iter().enumerate().filter_map(|(i, row)| {
        let key = motion_key(before, i);
        (!remaining.contains(&key)).then_some((row.text.trim(), key))
    }).collect();
    new_turns.iter().filter(|turn| !old_ids.contains(turn.id.as_str())).filter_map(|turn| {
        let at = removed.iter().position(|(text, _)| *text == turn.prompt.trim())?;
        Some((turn.id.clone(), removed.remove(at).1))
    }).collect()
}

/// One whole-queue replace, or a text that ran while its edit was open. Blank means Remove.
pub fn adjust(queue: &QueueState, steering: bool, index: usize, next: Option<&str>) -> Option<(QueueState, String)> {
    let mut changed = queue.clone();
    let list = if steering { &mut changed.steering } else { &mut changed.follow_up };
    let old = list.get(index)?.clone();
    match next.filter(|next| !next.trim().is_empty()) {
        Some(next) => list[index] = next.to_string(),
        None => { list.remove(index); }
    }
    Some((changed, old))
}

pub fn edit(index: usize, queue: &QueueState) -> Option<QueueEdit> {
    let row = rows(queue).get(index)?.clone();
    Some(QueueEdit {
        steering: row.steering,
        index: if row.steering { index } else { index.saturating_sub(queue.steering.len()) },
        original: row.text.clone(),
        draft: rune::TextEdit::new(&row.text),
    })
}

pub fn remove(s: &mut State, steering: bool, index: usize) {
    let Some((changed, _)) = adjust(&s.queue, steering, index, None) else { return };
    s.change_queue(changed, QueueAction::Replace);
}

pub fn promote(s: &mut State, steering: bool, index: usize) {
    let Some((changed, text)) = adjust(&s.queue, steering, index, None) else { return };
    s.change_queue(changed, QueueAction::Promote(text));
}

pub fn save(s: &mut State) {
    let Some(edit) = &s.queue_edit else { return };
    let (steering, index, original, draft) = (edit.steering, edit.index, edit.original.clone(), edit.draft.text.trim().to_string());
    // Match the web's original-text lookup if another client changed the order while editing.
    let list = if steering { &s.queue.steering } else { &s.queue.follow_up };
    let at = list.get(index).filter(|text| **text == original).map(|_| index).or_else(|| list.iter().position(|text| *text == original));
    let Some(at) = at else {
        // A live event may have replaced the original before this press. Move only the non-identical draft.
        if s.queue_edit.as_ref().is_some_and(|edit| edit.draft.text.trim() != edit.original.trim()) { s.move_lost_queue_draft_to_composer(); } else { s.queue_edit.take(); }
        return;
    };
    let Some((changed, _)) = adjust(&s.queue, steering, at, Some(&draft)) else { return };
    s.change_queue(changed, QueueAction::Replace);
}

pub fn cancel(s: &mut State) {
    s.queue_edit = None;
}

/// A small inline editor matching the stack's inset rows: 12 px in, 8 px controls and small actions.
pub fn editor(s: &State) -> El {
    let t = &s.theme;
    let Some(edit) = &s.queue_edit else { return col().key("no-queue-edit") };
    let kind = if edit.steering { "steering" } else { "follow-up" };
    let field = TextArea::new(&edit.draft)
        .label(&format!("Edit the queued {kind}"))
        .plain()
        .width(None)
        .auto_grow(2, 6)
        .on_edit(|s: &mut State| &mut s.queue_edit.as_mut().expect("open queue editor").draft)
        .build(&s.kit)
        .key("queue-edit-input");
    col()
        .key("queue-editor")
        .w_full()
        .px(12.0)
        .py(6.0)
        .gap(6.0)
        .child(field)
        .child(row().w_full().gap(6.0).center_y()
            .child(text("Save changes · Escape cancels").font(theme::label()).color(t.muted))
            .child(el().grow(1.0))
            .child(Button::new("Cancel").variant(ButtonVariant::Ghost).control_size(ControlSize::Small).on_press(cancel).build(&s.kit).key("queue-edit-cancel"))
            .child(Button::new("Save").variant(ButtonVariant::Outline).control_size(ControlSize::Small).disabled(s.queue_busy).on_press(save).build(&s.kit).key("queue-edit-save")))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn queue() -> QueueState { QueueState { steering: vec!["correct".into()], follow_up: vec!["next".into(),"last".into()] } }
    #[test]
    fn rows_and_changes_keep_the_server_groups_and_return_the_exact_message() {
        let all = rows(&queue());
        assert_eq!(all.iter().map(|q| (q.steering,q.text.as_str())).collect::<Vec<_>>(), [(true,"correct"),(false,"next"),(false,"last")]);
        assert_eq!(edit(2, &queue()).unwrap().index, 1);
        let (changed, text) = adjust(&queue(), false, 0, Some("edited")).unwrap();
        assert_eq!(text, "next");
        assert_eq!(changed.steering, ["correct"]);
        assert_eq!(changed.follow_up, ["edited","last"]);
        let (removed, promoted) = adjust(&queue(), true, 0, None).unwrap();
        assert_eq!(promoted, "correct");
        assert!(removed.steering.is_empty());
    }
}
