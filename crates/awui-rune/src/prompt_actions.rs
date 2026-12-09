//! The actions attached to a prompt, its answer, and a proposed plan (`Conversation.tsx`, `PlanCard.tsx`).
//!
//! Copy always goes through the same `Tx::copy_then`, whose acceptance drives the 1.5 s Copied state.
//! Retry and Edit go through the server's rerun contract: rewind where supported, otherwise a fork plus
//! a normal send. No transcript item is edited locally; a new session is opened only after the server creates it.
//! Implement sends the plan card's exact words through the ordinary composer pipeline.

use std::collections::HashMap;

use rune::TextEdit;
use serde_json::Value;

use crate::model::Turn;
use crate::{State, toasts};

pub const IMPLEMENT_TEXT: &str = "Implement the plan.";
const COPY_HOLD_S: f64 = 1.5;

/// A prompt editor's draft and checkpoint choice; it is not part of the transcript record.
pub struct PromptEdit {
    pub id: String,
    pub draft: TextEdit,
    pub undo_files: bool,
    pub busy: bool,
}

/// An ordinary prompt action accepted by the server, and its stream/session to open afterward.
pub struct Rerun {
    pub id: String,
    pub result: Result<Option<crate::session::Session>, String>,
}

/// The transcript's small action state; no optimistic session contents live here.
#[derive(Default)]
pub struct TranscriptActions {
    pub editing: Option<PromptEdit>,
    pub copied: Option<(String, f64)>,
    pub copy_failed: Option<(String, f64)>,
    pub retry_count: HashMap<String, usize>,
    pub retry_at: HashMap<String, f64>,
    pub busy: Option<String>,
    pub prompt_rx: Option<std::sync::mpsc::Receiver<Rerun>>,
}

impl State {
    /// One copy button's Copied or failed lifetime, relative to the app's monotonic clock.
    pub fn copy_state(&self, key: &str) -> Option<bool> {
        if self.transcript.copy_failed.as_ref().is_some_and(|(id, _)| id == key) { return Some(false); }
        self.transcript.copied.as_ref().filter(|(id, at)| id == key && self.now - *at < COPY_HOLD_S).map(|_| true)
    }

    pub fn copy_feedback(&mut self, key: String, ok: bool) {
        let now = self.now;
        if ok {
            self.transcript.copied = Some((key, now));
            self.transcript.copy_failed = None;
        } else {
            // The last clipboard write wins, even if an earlier OS rejection arrives afterward.
            self.transcript.copied = None;
            self.transcript.copy_failed = Some((key, now));
        }
    }

    /// Record what Copied means without waiting for a headless clipboard backend to answer.
    /// A real button still waits for `Tx::copy_then`; tests and a clipboard-less fixture may acknowledge directly.
    #[doc(hidden)]
    pub fn acknowledge_copy(&mut self, key: String, ok: bool) { self.copy_feedback(key, ok); }

    pub fn copy_button_label(&self, key: &str, rest: &str, done: &str) -> String {
        match self.copy_state(key) {
            Some(true) => done.into(),
            Some(false) => "Copy failed".into(),
            None => rest.into(),
        }
    }

    pub fn add_to_draft(&mut self, addition: &str) {
        let mut text = self.draft.text.clone();
        if !text.is_empty() && !addition.starts_with([' ', '\n']) && !text.ends_with([' ', '\n']) { text.push(' '); }
        text.push_str(addition);
        self.draft = TextEdit::new(&text);
        self.draft.focused = true;
    }

    pub fn copy_prompt_link(&self, t: &Turn) -> String {
        let origin = self.base.as_deref().unwrap_or("http://127.0.0.1:4783");
        awui_view::prompt_link::prompt_link(origin, &t.prompt)
    }

    pub fn copy_turn_markdown(&self, turn_id: &str) -> Option<String> {
        let turn = self.source.iter().find(|turn| turn.id == turn_id)?;
        Some(awui_view::turn_markdown::turn_markdown(turn, &self.workspace_path))
    }

    pub fn retry_count(&self, id: &str) -> usize {
        let Some(at) = self.transcript.retry_at.get(id) else { return self.retry_count_for(id); };
        if self.now - at < 2.0 { self.retry_count_for(id) } else { 0 }
    }
    fn retry_count_for(&self, id: &str) -> usize { self.transcript.retry_count.get(id).copied().unwrap_or(0) }

    pub fn can_branch(&self, t: &Turn) -> bool {
        if self.working || !self.requests.is_empty() || self.transcript.busy.is_some() { return false; }
        let Some(web) = self.source.iter().find(|turn| turn.id == t.id) else { return false };
        if web.through <= 0.0 { return false; }
        self.session.as_ref().is_some_and(|session| {
            session.capability("supportsRewind") || web.through == 1.0 || session.capability("supportsFork")
        })
    }

    pub fn has_checkpoint(&self, t: &Turn) -> bool {
        let Some(web) = self.source.iter().find(|turn| turn.id == t.id) else { return false; };
        self.session.as_ref().is_some_and(|session| {
            web.through > 0.0 && session.value.get("checkpoints").and_then(Value::as_array).is_some_and(|points| points.iter().any(|point| point.as_f64() == Some(web.through)))
        })
    }

    pub fn start_prompt_edit(&mut self, t: &Turn) {
        if !self.can_branch(t) { return; }
        let undo = self.has_checkpoint(t);
        let mut draft = TextEdit::new(&t.prompt);
        draft.focused = true;
        draft.anchor = t.prompt.len();
        draft.focus = t.prompt.len();
        self.draft.focused = false;
        self.transcript.editing = Some(PromptEdit { id: t.id.clone(), draft, undo_files: undo, busy: false });
    }

    pub fn cancel_prompt_edit(&mut self) {
        self.transcript.editing = None;
        self.draft.focused = true;
    }

    fn close_prompt_edit(&mut self, id: &str) {
        if self.transcript.editing.as_ref().is_some_and(|edit| edit.id == id) {
            self.transcript.editing = None;
            self.draft.focused = true;
        }
    }

    /// Retry uses the recorded prompt's text; Edit first replaces that text through this same path.
    pub fn retry_prompt(&mut self, id: &str) {
        let Some(t) = self.turns.iter().find(|t| t.id == id).cloned() else { return };
        if !self.can_branch(&t) { return; }
        let n = self.retry_count_for(id) + 1;
        self.transcript.retry_count.insert(id.into(), n);
        self.transcript.retry_at.insert(id.into(), self.now);
        self.rerun_prompt(id, t.prompt, false);
    }

    pub fn submit_prompt_edit(&mut self) {
        let Some(edit) = self.transcript.editing.as_ref() else { return };
        if edit.busy || edit.draft.text.trim().is_empty() || !self.can_branch_id(&edit.id) { return; }
        let (id, text, undo) = (edit.id.clone(), edit.draft.text.clone(), edit.undo_files);
        if let Some(edit) = self.transcript.editing.as_mut() { edit.busy = true; }
        self.rerun_prompt(&id, text, undo);
    }

    pub fn can_branch_id(&self, id: &str) -> bool {
        self.turns.iter().find(|t| t.id == id).is_some_and(|t| self.can_branch(t))
    }

    /// The web `App.rerun` sequence, with its optional checkpoint restore and model/mode preservation.
    /// Server failures keep the editor and its text; no client-created replacement turn is shown.
    pub fn rerun_prompt(&mut self, id: &str, text: String, undo_files: bool) {
        if self.transcript.busy.is_some() { return; }
        let Some(session) = self.session.as_ref() else { return };
        let Some(turn) = self.source.iter().find(|turn| turn.id == id) else { return };
        let Some(prompt) = turn.prompt.clone() else { return };
        let through = turn.through as u64;
        if through == 0 { return; }
        let base = session.base.clone();
        let (client, chat_id) = session.action_client();
        let snapshot = session.value.clone();
        self.transcript.busy = Some(id.to_string());
        let reply_id = id.to_string();
        let (tx, rx) = std::sync::mpsc::channel();
        self.transcript.prompt_rx = Some(rx);
        std::thread::spawn(move || {
            let result = rerun_on_server(&client, &snapshot, &chat_id, through, &prompt, &text, undo_files)
                .and_then(|next| match next {
                    Some(next) => crate::session::Session::open(&base, &next).map(Some).map_err(|error| error.to_string()),
                    None => Ok(None),
                });
            let _ = tx.send(Rerun { id: reply_id, result });
        });
    }

    pub fn receive_rerun(&mut self) -> bool {
        let Some(rx) = &self.transcript.prompt_rx else { return false };
        match rx.try_recv() {
            Ok(reply) => {
                self.transcript.prompt_rx = None;
                self.transcript.busy = None;
                match reply.result {
                    Ok(next) => {
                        if let Some(next) = next {
                            let chat = next.chat_id.clone();
                            self.session = Some(next);
                            self.apply_session();
                            self.reopen_file();
                            self.open_work_chat(&chat);
                        }
                        self.close_prompt_edit(&reply.id);
                    }
                    Err(error) => {
                        if let Some(edit) = self.transcript.editing.as_mut().filter(|edit| edit.id == reply.id) { edit.busy = false; }
                        self.toasts.push("rerun-failed", &format!("Could not rerun the prompt: {error}"), toasts::Kind::Danger, self.now);
                    }
                }
                true
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => false,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.transcript.prompt_rx = None;
                self.transcript.busy = None;
                false
            }
        }
    }

    pub fn tick_transcript_actions(&mut self) -> bool {
        let before_copied = self.transcript.copied.is_some();
        let before_failed = self.transcript.copy_failed.is_some();
        if self.transcript.copy_failed.as_ref().is_some_and(|(_, at)| self.now - at >= COPY_HOLD_S) { self.transcript.copy_failed = None; }
        if self.transcript.copy_failed.as_ref().is_some_and(|(_, at)| self.now - at >= COPY_HOLD_S) { self.transcript.copy_failed = None; }
        if self.transcript.copy_failed.is_none() && self.transcript.copied.as_ref().is_some_and(|(_, at)| self.now - at >= COPY_HOLD_S) { self.transcript.copied = None; }
        before_copied != self.transcript.copied.is_some() || before_failed != self.transcript.copy_failed.is_some()
    }
}

fn server_error(error: impl std::fmt::Display) -> String { error.to_string() }

/// The actual mutations behind retry/edit. The return value names a new chat only for the fork path.
fn rerun_on_server(client: &awui_client::Client, value: &Value, chat_id: &str, through: u64, prompt: &awui_view::turns::UserItem, text: &str, undo_files: bool) -> Result<Option<String>, String> {
    if undo_files && value.get("checkpoints").and_then(Value::as_array).is_some_and(|points| points.iter().any(|point| point.as_u64() == Some(through))) {
        let preview = client.checkpoint_preview(chat_id, through).map_err(server_error)?;
        let paths = preview.get("files").and_then(Value::as_array).into_iter().flatten().filter_map(|file| file.get("path").and_then(Value::as_str).map(str::to_string)).collect::<Vec<_>>();
        if !paths.is_empty() { client.checkpoint_restore(chat_id, through, &paths).map_err(server_error)?; }
    }
    let images = prompt.images.clone().unwrap_or_default().into_iter().map(|image| serde_json::to_value(image).unwrap_or(Value::Null)).collect::<Vec<_>>();
    if value.get("capabilities").and_then(|caps| caps.get("supportsRewind")).and_then(Value::as_bool).unwrap_or(false) {
        client.rewind(chat_id, through, text, &images).map_err(server_error)?;
        return Ok(None);
    }
    let next = if through > 1 {
        client.fork_chat(chat_id, through - 1).map_err(server_error)?
    } else {
        let harness = value.get("harnessId").and_then(Value::as_str).unwrap_or("");
        let workspace = value.get("workspace").and_then(|workspace| workspace.get("id")).and_then(Value::as_str).unwrap_or("");
        client.create_chat(harness, workspace).map_err(server_error)?
    };
    // The branch keeps the source's own choices only where its harness declares those same options.
    let mut patch = serde_json::Map::new();
    let config = value.get("config").cloned().unwrap_or(Value::Null);
    for (capability, key, options) in [("supportsModelSelection", "model", "models"), ("supportsThinkingLevel", "thinkingLevel", "thinkingLevels"), ("supportsPermissionMode", "permissionMode", "permissionModes")] {
        let Some(current) = config.get(key).filter(|value| !value.is_null()) else { continue };
        if !value.get("capabilities").and_then(|caps| caps.get(capability)).and_then(Value::as_bool).unwrap_or(false) { continue; }
        let next_config = serde_json::to_value(&next.config).unwrap_or(Value::Null);
        if next_config.get(key) == Some(current) { continue; }
        let accepted = next_config.get(options).and_then(Value::as_array).is_some_and(|list| list.iter().any(|option| {
            option == current || option.get("key") == Some(current) || (key == "permissionMode" && option.get("id") == Some(current))
        }));
        if accepted { patch.insert(key.into(), current.clone()); }
    }
    if !patch.is_empty() { let _ = client.patch_config(&next.chat_id, &Value::Object(patch)); }
    client.send_message(&next.chat_id, text).map_err(server_error)?;
    Ok(Some(next.chat_id))
}
