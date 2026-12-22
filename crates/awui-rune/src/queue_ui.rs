//! Edit a not-yet-run queue row, never a transcript turn. Both groups replace the whole server queue so
//! web and native clients keep steering-before-follow-up order. A row that ran while edited can move
//! its changed draft into the composer; no local row is removed before the stream confirms it.

use rune::{El, col, el, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, TextArea};

use crate::{Queued, State, theme};
use awui_api::QueueState;
use std::collections::{HashMap, HashSet};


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
    if queue.ids.len() == next.len() && queue.ids.iter().collect::<HashSet<_>>().len() == next.len() {
        for (row, id) in next.iter_mut().zip(&queue.ids) {
            if !id.is_empty() { row.id = format!("occurrence-{id}"); }
        }
    }
    next
}

pub fn motion_key(rows: &[Queued], index: usize) -> String {
    format!("queued-prompt-{}", rows[index].id)
}

/// A legacy index is never a delivery key. The raw record retains the optional
/// queueId even when a later fold has no queue (separate item and queue events).
pub fn arrivals(value: &serde_json::Value, after: &[Queued]) -> HashMap<String, String> {
    let mut arrivals = HashMap::new();
    let mut seen = HashSet::new();
    for item in value["items"].as_array().into_iter().flatten().rev().take(400) {
        if item["kind"] != "user" { continue; }
        let (Some(id), Some(source)) = (item["id"].as_str(), item["queueId"].as_str()) else { continue };
        let key = format!("occurrence-{source}");
        if source.is_empty() || after.iter().any(|row| row.id == key) { continue; }
        if !seen.insert(source) {
            arrivals.retain(|_, value| value != &format!("queued-prompt-{key}"));
            continue;
        }
        arrivals.insert(id.to_owned(), format!("queued-prompt-{key}"));
    }
    arrivals
}

/// One whole-queue replace, or a text that ran while its edit was open. Blank means Remove.
pub fn adjust(queue: &QueueState, steering: bool, index: usize, next: Option<&str>) -> Option<(QueueState, String)> {
    let mut changed = queue.clone();
    changed.ids.clear();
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
    s.change_queue(changed);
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
    s.change_queue(changed);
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

pub fn scene_delivery(s: &mut State, light: bool) {
    crate::picker_ui::scene_model_chat(s);
    crate::picker_ui::close(s);
    let session = s.session.as_mut().unwrap();
    session.value["status"] = serde_json::json!("running");
    session.value["queue"] = serde_json::json!({"steering":[],"followUp":["Verify the queue handoff"],"ids":["q1"]});
    s.apply_session();
    s.set_scheme(light);
    s.scene_delivery = Some(0.5);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_delivery_needs_one_unique_server_id() {
        let value = serde_json::json!({"items":[
            {"kind":"user","id":"old","text":"same"},
            {"kind":"user","id":"new","text":"same","queueId":"b"}
        ]});
        let queue = QueueState { ids: vec!["a".into(),"b".into()], steering: vec![], follow_up: vec!["same".into(),"same".into()] };
        let shown = rows(&queue);
        assert!(arrivals(&value, &shown).is_empty());
        let landed = arrivals(&value, &[]);
        assert_eq!(landed.len(), 1);
        assert_eq!(landed["new"], motion_key(&shown, 1));
        assert_ne!(landed["new"], motion_key(&shown, 0));
        let duplicated = serde_json::json!({"items":[value["items"][1],value["items"][1]]});
        assert!(arrivals(&duplicated, &[]).is_empty());
    }

    #[test]
    fn a_confirmed_prompt_travels_out_of_its_queue_row() {
        travels(true, "queued-occurrence-q1-0");
    }

    /// With the row out of sight the pill stands for it.
    #[test]
    fn a_confirmed_prompt_travels_out_of_the_shut_island() {
        travels(false, "island-flight-0");
    }

    fn travels(open: bool, leaves: &str) {
        let mut state = State::new();
        scene_delivery(&mut state, false);
        if open { state.island.open_at(awui_view::island::Section::Queue); }
        let mut rt = rune::Runtime::new(state, crate::view, (1280.0,800.0), rune::Env::new(true, 1.0));
        rt.poll = Some(crate::poll);
        rt.frame(0.0);
        for _ in 0..29 { rt.frame(1.0/60.0); }
        let from = rt.presented(leaves).unwrap().0;
        for _ in 0..4 { rt.frame(1.0/60.0); }
        let mid = rt.presented("bubble-sent").unwrap().0;
        for _ in 0..60 { rt.frame(1.0/60.0); }
        let to = rt.presented("bubble-sent").unwrap().0;
        assert!(from[0] < mid[0] && mid[0] < to[0] && from[1] > mid[1] && mid[1] > to[1],
            "{from:?} -> {mid:?} -> {to:?}");
    }

    fn queue() -> QueueState { QueueState { ids: vec![], steering: vec!["correct".into()], follow_up: vec!["next".into(),"last".into()] } }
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
