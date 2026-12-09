//! Selected-file checkpoint restore. The server computes the file effects and
//! returns the inverse tree; only Enter submits, and Ctrl+X Z reverses the last restore.
use std::collections::BTreeSet;
use crate::app::App;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckpointFile { pub path: String, pub change: String }

#[derive(Default)]
pub struct Undo {
    pub turn: u64,
    pub files: Vec<CheckpointFile>,
    pub selected: usize,
    pub skipped: BTreeSet<String>,
    pub confirming: bool,
    pub scroll: u16,
}

#[derive(Clone)]
pub struct UndoReceipt { pub chat_id: String, pub tree: String, pub paths: Vec<String> }

pub fn open_latest(app: &mut App) {
    let turn = app.session.as_ref().and_then(|session| session.value.get("checkpoints")).and_then(serde_json::Value::as_array).into_iter().flatten().filter_map(serde_json::Value::as_u64).next_back();
    let Some(turn) = turn else { app.notice = "This chat has no checkpoint to restore.".into(); return };
    open(app, turn);
}

pub fn open(app: &mut App, turn: u64) {
    let Some(session) = &app.session else { app.notice = "Open a chat first.".into(); return };
    match app.client.checkpoint_preview(&session.chat_id, turn) {
        Ok(preview) => {
            let files = preview.get("files").and_then(serde_json::Value::as_array).into_iter().flatten().filter_map(|file| {
                Some(CheckpointFile { path: file.get("path").and_then(serde_json::Value::as_str)?.into(), change: file.get("change").and_then(serde_json::Value::as_str)?.into() })
            }).collect();
            app.undo = Some(Undo { turn, files, ..Default::default() });
            app.pane = Some(crate::panes::PaneKind::Undo);
            app.notice.clear();
        }
        Err(error) => app.notice = format!("Could not compare the checkpoint: {error}"),
    }
}

pub fn toggle(app: &mut App) {
    let Some(undo) = &mut app.undo else { return };
    let Some(path) = undo.files.get(undo.selected).map(|file| &file.path) else { return };
    if !undo.skipped.remove(path) { undo.skipped.insert(path.clone()); }
}

pub fn ticked(undo: &Undo) -> Vec<String> { undo.files.iter().filter(|file| !undo.skipped.contains(&file.path)).map(|file| file.path.clone()).collect() }

pub fn restore(app: &mut App) {
    let (turn, files) = match &app.undo { Some(undo) => (undo.turn, ticked(undo)), None => return };
    if files.is_empty() { app.notice = "No files are selected.".into(); return; }
    let Some(session) = &app.session else { return };
    match app.client.checkpoint_restore(&session.chat_id, turn, &files) {
        Ok(answer) => {
            let tree = answer.get("undo").and_then(serde_json::Value::as_str).unwrap_or_default();
            let paths = answer.get("files").and_then(serde_json::Value::as_array).into_iter().flatten().filter_map(|file| file.get("path").and_then(serde_json::Value::as_str).map(Into::into)).collect::<Vec<_>>();
            if tree.is_empty() || paths.is_empty() { app.notice = "The restore response did not carry its undo receipt; the files will not be put back automatically.".into(); }
            else { app.undo_receipt = Some(UndoReceipt { chat_id: session.chat_id.clone(), tree: tree.to_string(), paths }); }
            let n = files.len();
            app.undo = None;
            app.pane = None;
            app.notice = format!("Undid changes to {n} {} from message {turn} on; the agent was not told · C-x z puts them back", if n == 1 { "file" } else { "files" });
        }
        Err(error) => app.notice = format!("Could not restore files: {error}"),
    }
}

pub fn put_back(app: &mut App) {
    let Some(receipt) = app.undo_receipt.clone() else { app.notice = "No checkpoint restore is waiting to be put back.".into(); return };
    match app.client.checkpoint_put_back(&receipt.chat_id, &receipt.tree, &receipt.paths) {
        Ok(_) => { let n = receipt.paths.len(); app.undo_receipt = None; app.notice = format!("Put {n} {} back as they were", if n == 1 { "file" } else { "files" }); }
        Err(error) => app.notice = format!("Could not put the files back: {error}"),
    }
}

pub fn change_words(change: &str) -> &str { match change { "restore" => "put back", "delete" => "delete (new since)", "recreate" => "bring back", _ => "check" } }

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_selected_paths_are_restorable_and_skipping_is_reversible() {
        let undo = Undo { files: vec![CheckpointFile { path: "a.ts".into(), change: "restore".into() }, CheckpointFile { path: "b.ts".into(), change: "delete".into() }], ..Default::default() };
        let mut app = { let mut app = App::recorded(serde_json::json!({})); app.undo = Some(undo); app };
        toggle(&mut app);
        assert_eq!(ticked(app.undo.as_ref().unwrap()), ["b.ts"]);
        assert_eq!(change_words("delete"), "delete (new since)");
        toggle(&mut app);
        assert_eq!(ticked(app.undo.as_ref().unwrap()), ["a.ts", "b.ts"]);
    }
}
