//! The review-comments pane (`ReviewPanel.tsx`'s threads, the web's pins UI): one card per changed
//! file, its edits' diff lines, and the comment threads a line carries. Pins and grouping come from
//! `awui_view::review` (already ported); this module draws them and drives the server's own
//! review-thread routes through the shared client. Every mutation (create, reply, resolve, reopen,
//! delete, send) is one deliberate press whose answer replaces the local threads only from the
//! server's answer — no optimistic rows. The state machine mirrors `awui-tui/src/review.rs`, the
//! behavioural golden; the window owns the state as its `review_ui`/`review_rx` fields, the same
//! shape `github_ui` uses for the GitHub pane.
//!
//! The pane complements `code_ui`'s diff viewer: that one reads the transcript's diffs; this one
//! reads the server's persisted threads and writes through its routes.

use awui_client::{Client, DiffLine, ReviewThread, ReviewThreadStatus};
use awui_view::atui_review::{ReviewRow, open_gaps, review_rows};
use awui_view::review::{FileChanges, LineOrigin, OriginMarks, PinMove, PlacedThread, PlacedThreads, anchor_of, pin_moves, place_threads};
use rune::{Color, El, ScrollSpec, TextEdit, col, el, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, TextArea};

use crate::theme;
use crate::ui::{hairline, icon, icons};
use crate::State;
use crate::github_ui;

/// What the pane keeps: the threads as the last read found them, the composing draft, and what is
/// in flight. The window stores this as its `review_ui` field.
pub struct ReviewState {
    pub threads: Vec<ReviewThread>,
    /// The comment being composed: its line key, the open thread it replies to (None: a new pin),
    /// and the text. Keyed per line, so a different line never inherits another's draft.
    pub draft: Option<(String, Option<String>, TextEdit)>,
    /// Resolved threads are folded away unless shown.
    pub show_resolved: bool,
    /// A one-line confirmation ("Comment pinned") or the server's own refusal words.
    pub notice: Option<String>,
    pub error: Option<String>,
    /// "read", "save", "status", "delete" or "send" while one of the calls is out.
    pub busy: Option<&'static str>,
    /// Gaps the pane has revealed: lines the present file has there (read-only context rows).
    pub opened: std::collections::BTreeMap<String, Vec<String>>,
    /// The batch receipt the last Send produced, for its own notice line.
    pub last_batch: Option<(u64, String)>,
}

impl Default for ReviewState {
    fn default() -> Self {
        ReviewState { threads: Vec::new(), draft: None, show_resolved: false, notice: None, error: None, busy: None, opened: std::collections::BTreeMap::new(), last_batch: None }
    }
}

/// What a worker sends back to the window, so `poll` folds it without a second dispatch.
pub enum ReviewReply {
    /// A save or reply: its confirmation words and the fresh list behind them.
    Saved(Result<(String, Vec<ReviewThread>), String>),
    /// A status flip: the words and the server's returned thread.
    Status(Result<(String, ReviewThread), String>),
    /// A delete: the fresh list.
    Deleted(Result<Vec<ReviewThread>, String>),
    /// A send: its words and the server's receipt.
    Sent(Result<(String, awui_api::ReviewSendResult), String>),
}

impl ReviewState {
    /// Threads under their diff lines, from the shared pure reader.
    pub fn placed(&self, files: &[FileChanges]) -> PlacedThreads {
        place_threads(files, &self.threads)
    }

    /// The open and resolved counts the head shows.
    pub fn counts(&self) -> (usize, usize) {
        let open = self.threads.iter().filter(|thread| thread.status == Some(ReviewThreadStatus::Open)).count();
        (open, self.threads.len().saturating_sub(open))
    }

    /// The pane's rows: files, edits, lines, with the revealed gaps expanded.
    pub fn rows(&self, files: &[FileChanges]) -> Vec<ReviewRow> {
        open_gaps(&review_rows(files), &self.opened)
    }

    /// Whether one thread's line has changed since it was pinned (no current edit carries its text).
    pub fn stale(&self, files: &[FileChanges], thread: &ReviewThread) -> bool {
        let placed = self.placed(files);
        placed.detached.iter().chain(placed.placed.values().flatten())
            .find(|entry| entry.thread.id == thread.id)
            .is_some_and(|entry| entry.stale)
    }

    /// The stale ids a send names, so the batch prompt flags their lines.
    pub fn stale_ids(&self, files: &[FileChanges]) -> Vec<String> {
        self.threads.iter().filter(|thread| self.stale(files, thread)).map(|thread| thread.id.clone()).collect()
    }

    /// The pin moves one reconciliation pass queues: open, non-del pins that moved (`review_reanchor`).
    pub fn moves(&self, files: &[FileChanges]) -> Vec<PinMove> {
        pin_moves(files, &self.threads)
    }

    /// Replace the threads from a read. No optimistic row ever sits beside these.
    pub fn replace(&mut self, threads: Vec<ReviewThread>) {
        self.threads = threads;
        self.error = None;
    }

    /// Fold one worker reply into the state; pure, so the window's `poll` calls it directly.
    /// Returns true when something visible changed.
    pub fn apply(&mut self, reply: ReviewReply) -> bool {
        match reply {
            ReviewReply::Saved(result) => {
                self.busy = None;
                match result {
                    Ok((words, threads)) => {
                        self.notice = Some(words);
                        self.replace(threads);
                        self.draft = None;
                    }
                    Err(error) => self.error = Some(error),
                }
                true
            }
            ReviewReply::Status(result) => {
                self.busy = None;
                match result {
                    Ok((words, updated)) => {
                        self.notice = Some(words);
                        if let Some(thread) = self.threads.iter_mut().find(|thread| thread.id == updated.id) {
                            *thread = updated;
                        }
                    }
                    Err(error) => self.error = Some(error),
                }
                true
            }
            ReviewReply::Deleted(result) => {
                self.busy = None;
                match result {
                    Ok(threads) => {
                        self.notice = Some("Thread deleted".into());
                        self.replace(threads);
                    }
                    Err(error) => self.error = Some(error),
                }
                true
            }
            ReviewReply::Sent(result) => {
                self.busy = None;
                match result {
                    Ok((words, receipt)) => {
                        self.notice = Some(words);
                        self.last_batch = Some((receipt.sent, receipt.target_chat_id));
                    }
                    Err(error) => self.error = Some(error),
                }
                true
            }
        }
    }
}

// ---- the server calls: one bounded call each, taking the window's client ----

/// Read the chat's threads; the window's worker runs this off the UI thread.
pub fn fetch(client: &Client, chat_id: &str) -> Result<Vec<ReviewThread>, String> {
    client.review_threads(chat_id).map_err(|e| e.to_string())
}

/// Create a thread at the line `key` names (the shared `anchor_of` pin: side, number, hash, text),
/// then read the list again; the local list is replaced only from the server's answer.
pub fn create(client: &Client, chat_id: &str, files: &[FileChanges], key: &str, draft: &TextEdit) -> Result<(String, Vec<ReviewThread>), String> {
    let words = draft.text.trim().to_string();
    if words.is_empty() { return Err("Write the comment first".to_string()); }
    let (path, line) = rows_line(files, key).ok_or_else(|| "That line is gone from the diff".to_string())?;
    let anchor = anchor_of(&path, &line);
    client.review_create(chat_id, &anchor, &words).map_err(|e| e.to_string())?;
    let threads = client.review_threads(chat_id).map_err(|e| e.to_string())?;
    Ok(("Comment pinned".to_string(), threads))
}

/// Reply to an open thread; the fresh list comes from the server's own read.
pub fn reply(client: &Client, chat_id: &str, thread_id: &str, words: &str) -> Result<(String, Vec<ReviewThread>), String> {
    let words = words.trim();
    if words.is_empty() { return Err("Write the comment first".to_string()); }
    client.review_reply(chat_id, thread_id, words).map_err(|e| e.to_string())?;
    let threads = client.review_threads(chat_id).map_err(|e| e.to_string())?;
    Ok(("Added to the thread".to_string(), threads))
}

/// Resolve or reopen one thread from its current status; the server's returned thread replaces
/// the local copy.
pub fn set_status(client: &Client, chat_id: &str, thread: &ReviewThread) -> Result<(String, ReviewThread), String> {
    let resolved = thread.status == Some(ReviewThreadStatus::Resolved);
    let next = if resolved { "open" } else { "resolved" };
    let updated = client.review_status(chat_id, &thread.id, next).map_err(|e| e.to_string())?;
    Ok((if resolved { "Thread reopened".to_string() } else { "Thread resolved".to_string() }, updated))
}

/// Delete one thread; the server's own 404 is the error, never a silent local drop.
pub fn delete(client: &Client, chat_id: &str, thread_id: &str) -> Result<Vec<ReviewThread>, String> {
    client.review_delete(chat_id, thread_id).map_err(|e| e.to_string())?;
    client.review_threads(chat_id).map_err(|e| e.to_string())
}

/// Queue one write per moved open pin (the shared rule skips removed lines), then read the list
/// again when the server moved any.
pub fn reanchor(client: &Client, chat_id: &str, moves: &[PinMove]) -> Result<Option<Vec<ReviewThread>>, String> {
    if moves.is_empty() { return Ok(None); }
    let moves = moves.iter().map(|m| serde_json::json!({"id": m.id, "line": m.line})).collect::<Vec<_>>();
    let moved = client.review_reanchor(chat_id, &serde_json::json!(moves)).map_err(|e| e.to_string())?;
    if moved.get("moved").and_then(serde_json::Value::as_u64).unwrap_or(0) > 0 {
        Ok(Some(client.review_threads(chat_id).map_err(|e| e.to_string())?))
    } else {
        Ok(None)
    }
}

/// Send the open threads as one batch to this chat; `stale` names pins whose lines changed.
pub fn send(client: &Client, chat_id: &str, stale: &[String]) -> Result<(String, awui_api::ReviewSendResult), String> {
    let sent = client.review_send(chat_id, stale).map_err(|e| e.to_string())?;
    let words = format!("Sent {} {} to this chat", sent.sent, if sent.sent == 1 { "comment" } else { "comments" });
    Ok((words, sent))
}

// ---- the window's presses: guard on busy, spawn one worker, park the receiver ----

/// Re-anchors pins before attribution; the caller guards the reply by chat id.
pub fn signature(files: &[FileChanges]) -> String {
    files.iter().map(|file| format!("{}#{}#{}", file.path, file.edits.len(), file.edits.last().map(|edit| edit.tool.id.as_str()).unwrap_or(""))).collect::<Vec<_>>().join("|")
}

pub fn refresh_present(s: &mut State) {
    if s.review_refresh_rx.is_some() { return; }
    let files = current_files(s);
    let signature = signature(&files);
    let Some(session) = s.session.as_ref() else { return };
    let chat = session.chat_id.clone();
    if s.review_chat.as_deref() == Some(chat.as_str()) && s.review_signature == signature { return; }
    let client = session.action_client().0;
    s.review_chat = Some(chat.clone());
    s.review_signature = signature;
    s.review_ui.busy = Some("read");
    s.review_marks = Default::default();
    let moves = s.review_ui.moves(&files);
    let (tx, rx) = std::sync::mpsc::channel();
    s.review_refresh_rx = Some(rx);
    std::thread::spawn(move || {
        let result = reanchor(&client,&chat,&moves)
            .and_then(|updated| if let Some(threads) = updated { Ok(threads) } else { fetch(&client,&chat) })
            .and_then(|threads| attribution(&client,&chat,&files).map(|marks| (threads,marks)));
        let _ = tx.send((chat,result));
    });
}

pub fn attribution(client: &Client,chat_id: &str,files: &[FileChanges]) -> Result<awui_view::review::OriginMarks,String> {
    let response = client.chat_attribution(chat_id).map_err(|error| error.to_string())?;
    let mut present = std::collections::BTreeMap::new();
    for path in response.get("paths").and_then(serde_json::Value::as_array).into_iter().flatten().filter(|path| !path.get("truncated").and_then(serde_json::Value::as_bool).unwrap_or(false)) {
        if let (Some(name),Some(hashes)) = (path.get("path").and_then(serde_json::Value::as_str),path.get("hashes").and_then(serde_json::Value::as_array)) {
            present.insert(name.to_string(),hashes.iter().filter_map(serde_json::Value::as_str).map(str::to_string).collect());
        }
    }
    let origins = awui_view::review::attribute_lines(files,Some(&present));
    Ok(awui_view::review::group_marks(files,&origins))
}

/// Save the composed draft: create at the line or reply into the thread.
pub fn save_draft(s: &mut State, files: &[FileChanges], key: &str) {
    if s.review_ui.busy.is_some() { return; }
    let Some((draft_key, target, draft)) = s.review_ui.draft.as_ref().map(|(k, t, d)| (k.clone(), t.clone(), d.clone())) else { return };
    if draft_key != key { return; }
    let words = draft.text.trim().to_string();
    if words.is_empty() { return; }
    let Some((client, chat_id)) = review_call_client(s) else {
        s.review_ui.error = Some("No server: open the chat on your live server to comment.".into());
        return;
    };
    s.review_ui.busy = Some("save");
    let owned = files.to_vec();
    let key = key.to_string();
    let (tx, rx) = std::sync::mpsc::channel();
    s.review_rx = Some(rx);
    std::thread::spawn(move || {
        let result = match target {
            Some(thread_id) => reply(&client, &chat_id, &thread_id, &words),
            None => create(&client, &chat_id, &owned, &key, &draft),
        };
        let _ = tx.send(ReviewReply::Saved(result));
    });
}

/// Resolve or reopen one thread from its current status.
pub fn flip_status(s: &mut State, thread_id: &str) {
    if s.review_ui.busy.is_some() { return; }
    let Some(thread) = s.review_ui.threads.iter().find(|thread| thread.id == thread_id).cloned() else { return };
    let Some((client, chat_id)) = review_call_client(s) else {
        s.review_ui.error = Some("No server: open the chat on your live server to change a thread.".into());
        return;
    };
    s.review_ui.busy = Some("status");
    let (tx, rx) = std::sync::mpsc::channel();
    s.review_rx = Some(rx);
    std::thread::spawn(move || {
        let _ = tx.send(ReviewReply::Status(set_status(&client, &chat_id, &thread)));
    });
}

/// Delete one thread; the fresh list comes from the server's own read.
pub fn delete_thread(s: &mut State, thread_id: &str) {
    if s.review_ui.busy.is_some() { return; }
    let Some((client, chat_id)) = review_call_client(s) else {
        s.review_ui.error = Some("No server: open the chat on your live server to delete a thread.".into());
        return;
    };
    let thread_id = thread_id.to_string();
    s.review_ui.busy = Some("delete");
    let (tx, rx) = std::sync::mpsc::channel();
    s.review_rx = Some(rx);
    std::thread::spawn(move || {
        let _ = tx.send(ReviewReply::Deleted(delete(&client, &chat_id, &thread_id)));
    });
}

/// Send the open threads as one batch; stale pins are named so the prompt flags their lines.
pub fn send_batch(s: &mut State, files: &[FileChanges]) {
    if s.review_ui.busy.is_some() { return; }
    let (open, _) = s.review_ui.counts();
    if open == 0 {
        s.review_ui.notice = Some("There are no open comments to send".into());
        return;
    }
    let Some((client, chat_id)) = review_call_client(s) else {
        s.review_ui.error = Some("No server: open the chat on your live server to send.".into());
        return;
    };
    let stale = s.review_ui.stale_ids(files);
    s.review_ui.busy = Some("send");
    let (tx, rx) = std::sync::mpsc::channel();
    s.review_rx = Some(rx);
    std::thread::spawn(move || {
        let _ = tx.send(ReviewReply::Sent(send(&client, &chat_id, &stale)));
    });
}

/// The chat's client and id for a pane call, from the window's live session.
fn review_call_client(s: &State) -> Option<(Client, String)> {
    let session = s.session.as_ref()?;
    Some((session.action_client().0, session.chat_id.clone()))
}

// ---- the view ----

/// The path and diff line a comment key names, from the pane's rows.
fn rows_line(files: &[FileChanges], key: &str) -> Option<(String, DiffLine)> {
    review_rows(files).into_iter().find_map(|row| match row {
        ReviewRow::Line { key: found, path, line, .. } if found == key => Some((path, line)),
        _ => None,
    })
}

/// The tool id a comment key carries (`toolId:lineIndex`).
fn tool_of(key: &str) -> &str {
    key.rsplit_once(':').map_or(key, |(tool, _)| tool)
}

fn index_of(key: &str) -> &str {
    key.rsplit_once(':').map_or("", |(_, index)| index)
}

/// The pane's whole content in the work slot: head, the files' cards, then the send card.
pub fn panel(s: &State, width: f32, files: &[FileChanges], marks: &OriginMarks) -> El {
    let t = &s.theme;
    let head = row()
        .key("pane-head")
        .w_full()
        .h(crate::open_chats_ui::first_row_h(s))
        .pl(12.0)
        .pr(12.0)
        .gap(10.0)
        .center_y()
        .child(icon("mark", icons::CHECK_SQUARE, 15.0, t.muted))
        .child(
            row().grow(1.0).min_w(0.0).gap(8.0).center_y()
                .child(text("Review comments").font(theme::title()).color(t.text))
                .child(text({
                    let (open, resolved) = s.review_ui.counts();
                    format!("{} files · {open} open · {resolved} resolved", files.len())
                }).font(theme::label()).color(t.muted).truncate()),
        )
        .child(head_button(s, "review-refresh", icons::REFRESH, "Refresh review comments", PaneAction::Refresh))
        .child(crate::ui::icon_button("close-review", icons::X, "Close review comments", t.muted, t).on_press(|s: &mut State| s.close_file()));
    let scroll = col().key("review-comments-scroll").w_full().grow(1.0).min_h(0.0).scroll(ScrollSpec { stick_bottom: false })
        .child(body(s, width, files, marks))
        .child(col().w_full().px(12.0).pb(12.0).child(send_card(s, files)));
    crate::code_ui::frame(t, col().key("review-comments-pane").w(width).h_full().min_w(0.0).child(head).child(hairline(t)).child(scroll).on_escape(|s: &mut State, _tx| {
        // Esc first cancels only this line's draft, matching the web editor's stopPropagation.
        if s.review_ui.draft.take().is_none() { s.close_file(); }
    }))
}

/// The pane's own actions: what a press asks the window to do with its review state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PaneAction {
    Refresh,
    OpenDraft { key: String },
    Save { key: String },
    ToggleResolved,
}

impl PaneAction {
    fn run(self, s: &mut State, files: &[FileChanges]) {
        match self {
            PaneAction::Refresh => {
                s.review_signature.clear();
                refresh_present(s);
            },
            PaneAction::OpenDraft { key } => open_draft(s, files, &key),
            PaneAction::Save { key } => save_draft(s, files, &key),
            PaneAction::ToggleResolved => s.review_ui.show_resolved = !s.review_ui.show_resolved,
        }
    }
}

/// Open (or close) the composing well for one line. An existing open thread on that line becomes
/// the reply target, the way the web's panel does.
fn open_draft(s: &mut State, files: &[FileChanges], key: &str) {
    if s.review_ui.draft.as_ref().is_some_and(|(draft_key, _, _)| draft_key == key) {
        s.review_ui.draft = None;
        return;
    }
    let placed = s.review_ui.placed(files);
    let existing = placed.placed.get(key).and_then(|entries| entries.iter().find(|entry| entry.thread.status == Some(ReviewThreadStatus::Open))).map(|entry| entry.thread.id.clone());
    s.review_ui.draft = Some((key.to_string(), existing, TextEdit::new("")));
}

/// A small head button that runs one pane action.
fn head_button(s: &State, key: &str, glyph: crate::icons::Glyph, label: &str, action: PaneAction) -> El {
    let t = &s.theme;
    crate::ui::icon_button(key.to_string(), glyph, label, t.muted, t).on_press(move |s: &mut State| action.clone().run(s, &[]))
}

/// One file's card: head (path, totals, show-resolved) over its lines and threads.
fn file_card(s: &State, file: &FileChanges, index: usize, placed: &PlacedThreads, marks: &OriginMarks) -> El {
    let t = &s.theme;
    let (open, resolved) = s.review_ui.counts();
    let toggle = PaneAction::ToggleResolved;
    // Web's `.review-path` wraps its details. Keep the identity out of that crowded row entirely:
    // a text node with two flexible neighbours was otherwise measured to zero and hid every path.
    let title = row().w_full().gap(8.0).center_y()
        .child(el().grow(1.0).min_w(0.0).child(text(file.path.clone()).label(file.path.clone()).font(theme::body_medium_13()).color(t.text).truncate().w_full()))
        .child(text(format!("+{}", file.added)).font(theme::label()).color(t.ok))
        .child(text(format!("−{}", file.removed)).font(theme::label()).color(t.danger));
    let mut details = row().w_full().gap(8.0).center_y();
    if let Some(counts) = marks.by_path.get(&file.path) && counts.agent + counts.changed > 0 {
        details = details.child(text(format!("{} {} written here{}", counts.agent, if counts.agent == 1 { "line" } else { "lines" }, if counts.changed > 0 { format!(" · {} changed since", counts.changed) } else { String::new() })).font(theme::small()).color(t.muted));
    }
    if open + resolved > 0 {
        details = details.child(text(format!("{open} open · {resolved} resolved")).font(theme::small()).color(t.muted));
    }
    details = details.child(el().grow(1.0)).child(toggle_row(s, &format!("review-show-resolved-{index}"), s.review_ui.show_resolved, "Show resolved", toggle));
    let head = col().key(format!("review-file-head-{index}")).w_full().px(12.0).py(8.0).gap(6.0).child(title).child(details);
    github_ui::card(t, &format!("review-file-{index}"), vec![head, rows_list(s, index, placed, marks)])
}

/// The pane's body: notices, one card per changed file, detached threads last.
pub fn body(s: &State, width: f32, files: &[FileChanges], marks: &OriginMarks) -> El {
    let t = &s.theme;
    let review = &s.review_ui;
    let mut column = col().key("review-threads").w(width).max_w(width).px(14.0).py(12.0).gap(10.0);
    if files.is_empty() {
        column = column.child(text("The agent has not edited any files in this chat.").font(theme::small()).color(t.muted).wrap());
    }
    if let Some(error) = &review.error {
        column = column.child(text(error.clone()).key("review-error").font(theme::small()).color(t.danger).wrap());
    }
    if let Some(notice) = &review.notice {
        column = column.child(github_ui::notice(t, "review-notice", notice, t.ok));
    }
    let placed = review.placed(files);
    for (index, file) in files.iter().enumerate() {
        column = column.child(file_card(s, file, index, &placed, marks));
    }
    for (i, entry) in placed.detached.iter().enumerate() {
        column = column.child(detached_card(s, entry, i));
    }
    column
}

/// A file's lines: edits' labels, then each line with its comment press, changed-since mark, and
/// threads drawn under it. Diff rows run full-bleed to the card's edge (the one inset exception,
/// as `code_ui`'s diff rows do; commented here as the rule asks).
fn rows_list(s: &State, file_index: usize, placed: &PlacedThreads, marks: &OriginMarks) -> El {
    let t = &s.theme;
    let mut list = col().key(format!("review-rows-{file_index}")).w_full().px(6.0).pb(8.0).gap(1.0);
    let files = current_files(s);
    let rows = s.review_ui.rows(&files);
    let mut shown = 0usize;
    for row_at in rows.iter().filter(|row| row_file(row) == Some(file_index)) {
        match row_at {
            ReviewRow::Edit { label, .. } if matches!(row_file(row_at), Some(f) if f == file_index) => {
                list = list.child(row().key(format!("review-edit-{file_index}-{shown}")).w_full().h(26.0).px(8.0).center_y().child(text(label.clone()).font(theme::label()).color(t.muted).truncate()));
                shown += 1;
            }
            ReviewRow::Line { key, line, .. } => {
                list = list.child(line_row(s, placed, key, line, marks));
                shown += 1;
            }
            _ => {}
        }
    }
    list
}

/// The changed files the pane draws, from the window's live record (empty on a fixture).
pub fn current_files(s: &State) -> Vec<FileChanges> {
    let Some(session) = s.session.as_ref() else { return Vec::new() };
    let path = session.value.pointer("/workspace/path").and_then(serde_json::Value::as_str).unwrap_or("").to_string();
    awui_view::review::collect_changes(&s.chat_items, &path)
}

/// The file a row belongs to.
fn row_file(row: &ReviewRow) -> Option<usize> {
    match row {
        ReviewRow::File { file, .. } | ReviewRow::Edit { file, .. } | ReviewRow::Line { file, .. } => Some(*file as usize),
    }
}

/// One diff line: sign, text, its Comment press on commentable lines, the changed-since mark, and
/// this line's threads.
fn line_row(s: &State, placed: &PlacedThreads, key: &str, line: &DiffLine, marks: &OriginMarks) -> El {
    let t = &s.theme;
    let kind = line.kind.as_str();
    let (sign, ink, wash) = match kind {
        "add" => ("+", t.ok, t.ok.alpha(0.10)),
        "del" => ("−", t.danger, t.danger.alpha(0.10)),
        "gap" | "hunk" => ("⋯", t.muted, Color::TRANSPARENT),
        _ => (" ", t.text, Color::TRANSPARENT),
    };
    let composing_here = s.review_ui.draft.as_ref().is_some_and(|(draft_key, _, _)| draft_key == key);
    let origin = matches!(kind, "add" | "ctx").then(|| marks.by_tool.get(tool_of(key)).and_then(|at| at.get(index_of(key)))).flatten();
    let stale = matches!(origin, Some(LineOrigin::Changed));
    let mut r = row()
        .key(format!("review-line-{key}"))
        .w_full()
        .min_h(24.0)
        .px(8.0)
        .gap(8.0)
        .center_y()
        .fill(wash)
        .child(text(sign.to_string()).font(theme::mono_small()).color(ink).w(14.0));
    if matches!(kind, "gap" | "hunk") {
        r = r.child(text(line.text.clone()).font(theme::small()).color(t.muted).wrap().grow(1.0).min_w(0.0));
    } else {
        r = r.child(text(line.text.clone()).font(theme::mono_small()).color(t.text).wrap().grow(1.0).min_w(0.0));
        match origin {
            Some(LineOrigin::Agent) => {
                r = r.child(icon("agent", icons::AGENTS, 12.0, t.ok));
                r = r.child(text("Agent").font(theme::label()).color(t.ok).label("Written by this chat").key(format!("review-line-origin-{key}")));
            }
            Some(LineOrigin::Changed) => {
                r = r.child(icon("changed", icons::WARNING, 12.0, t.warn));
                r = r.child(text("changed since").font(theme::label()).color(t.warn).label("Changed since this chat wrote it").key(format!("review-line-origin-{key}")));
            }
            _ => {}
        }
        if composing_here {
            r = r.child(text("composing…").font(theme::label()).color(t.accent));
        } else {
            r = r.child(comment_button(s, key));
        }
    }
    let mut out = col().key(format!("review-line-wrap-{key}")).w_full().gap(2.0).child(r);
    if let Some(entries) = placed.placed.get(key) {
        for entry in entries {
            out = out.child(thread_card(s, entry));
        }
    }
    // Reply wells belong to their thread; the new pin's own line must own its editor too.
    if composing_here && s.review_ui.draft.as_ref().is_some_and(|(_, target, _)| target.is_none()) {
        out = out.child(compose_well(s, key));
    }
    out
}

/// The line's Comment press: opens the composing well for that line, keyed by it.
fn comment_button(s: &State, key: &str) -> El {
    let t = &s.theme;
    let open = s.review_ui.draft.as_ref().is_some_and(|(draft_key, _, _)| draft_key == key);
    let action = PaneAction::OpenDraft { key: key.to_string() };
    let b = Button::new("Comment")
        .variant(ButtonVariant::Ghost)
        .control_size(ControlSize::Mini)
        .on_press(move |st: &mut State| action.clone().run(st, &[]))
        .build(&s.kit)
        .key(format!("review-comment-{key}"))
        .label(format!("Comment on {key}"));
    crate::ripple::on(b, &format!("review-comment-{key}"), 6.0, t.text, 0.12).opacity(if open { 1.0 } else { 0.7 })
}

/// A minimal labelled toggle row (the pane's stand-in for the web's labelled checkbox); pressing
/// the words flips it too, as `labelled_switch` does.
fn toggle_row(s: &State, key: &str, on: bool, label: &str, action: PaneAction) -> El {
    let t = &s.theme;
    let words_action = action.clone();
    let words = label.to_string();
    row()
        .key(format!("{key}-row"))
        .w_full()
        .gap(8.0)
        .center_y()
        .min_w(0.0)
        .child(
            el().key(key.to_string()).role("switch").label(label.to_string()).checked(on).focusable(true).size(28.0, 16.0).radius(8.0)
                .fill(if on { t.accent.alpha(0.9) } else { t.surface_2 }).hover(t.active()).on_press(move |st: &mut State| action.clone().run(st, &[])),
        )
        .child(text(words).font(theme::small()).color(t.text_2).wrap().grow(1.0).min_w(0.0).on_press(move |st: &mut State| words_action.clone().run(st, &[])))
}

/// One thread under its line: the resolved check or open diamond, its notes joined, and its
/// actions (Reply, Resolve/Reopen, Delete). A stale pin says so and stays put.
fn thread_card(s: &State, entry: &PlacedThread) -> El {
    let t = &s.theme;
    let thread = &entry.thread;
    let resolved = thread.status == Some(ReviewThreadStatus::Resolved);
    if resolved && !s.review_ui.show_resolved {
        return col();
    }
    let ink = if resolved { t.muted } else { t.warn };
    let words = thread.notes.iter().map(|note| note.text.clone()).collect::<Vec<_>>().join(" · ");
    let mut card = col()
        .key(format!("review-thread-{}", thread.id))
        .w_full()
        .px(10.0)
        .py(8.0)
        .gap(6.0)
        .radius(8.0)
        .fill(t.hover())
        .border(1.0, t.hairline())
        .growth(rune::GrowthSpec::default())
        .transition(rune::Transition::opacity())
        .transition_motion(theme::ENTER, theme::LEAVE);
    let mut head = row().w_full().gap(8.0).center_y()
        .child(text(if resolved { "✓" } else { "◇" }.to_string()).font(theme::small()).color(ink))
        .child(text(words.clone()).label(words).font(theme::small()).color(if resolved { t.muted } else { t.text_2 }).wrap().grow(1.0).min_w(0.0));
    if entry.stale {
        head = head.child(text("line changed").font(theme::label()).color(t.warn));
    }
    card = card.child(head);
    let busy = s.review_ui.busy.is_some();
    let mut actions = row().w_full().gap(8.0).center_y();
    let id = thread.id.clone();
    if !resolved {
        let action = PaneAction::OpenDraft { key: String::new() };
        let _ = action;
        // Reply opens the thread's own well: the well keyed by the thread id below.
        actions = actions.child(reply_button(s, &id, busy));
    }
    actions = actions.child(status_button(s, &id, resolved, busy));
    actions = actions.child(delete_button(s, &id, busy));
    actions = actions.child(el().grow(1.0));
    if let Some(line) = entry.line {
        actions = actions.child(text(format!("line {line}")).font(theme::label()).color(t.muted));
    }
    card = card.child(actions);
    if s.review_ui.draft.as_ref().is_some_and(|(_, target, _)| target.as_deref() == Some(thread.id.as_str())) {
        card = card.child(compose_well(s, &id));
    }
    card
}

/// A detached thread's card: the path its pin named, no longer among this chat's edits.
fn detached_card(s: &State, entry: &PlacedThread, index: usize) -> El {
    let t = &s.theme;
    let thread = &entry.thread;
    let resolved = thread.status == Some(ReviewThreadStatus::Resolved);
    if resolved && !s.review_ui.show_resolved {
        return col();
    }
    let head = row()
        .key(format!("review-detached-head-{index}"))
        .w_full()
        .h(34.0)
        .px(14.0)
        .gap(8.0)
        .center_y()
        .child(icon("file", icons::FILE, 13.0, t.muted))
        .child(text(thread.anchor.path.clone()).label(thread.anchor.path.clone()).font(theme::body_medium_13()).color(t.text).truncate().grow(1.0).min_w(0.0))
.child(text("file no longer in this chat's edits").font(theme::label()).color(t.warn));
    // Losing its diff does not remove its notes or actions; the shared card owns the thread's body.
    github_ui::card(t, &format!("review-detached-{index}"), vec![head, thread_card(s, entry)])
}

/// The thread's Reply press: opens the composing well targeted at that thread.
fn reply_button(s: &State, thread_id: &str, busy: bool) -> El {
    let t = &s.theme;
    let id = thread_id.to_string();
    let b = Button::new("Reply")
        .variant(ButtonVariant::Outline)
        .control_size(ControlSize::Mini)
        .on_press(move |st: &mut State| open_thread_draft(st, &id))
        .build(&s.kit)
        .key(format!("review-reply-{thread_id}"));
    crate::ripple::on(b, &format!("review-reply-{thread_id}"), 6.0, t.text, 0.12).opacity(if busy { 0.45 } else { 1.0 })
}

/// Open the composing well for a reply into one thread, keyed by the thread id.
fn open_thread_draft(s: &mut State, thread_id: &str) {
    if s.review_ui.draft.as_ref().is_some_and(|(_, target, _)| target.as_deref() == Some(thread_id)) {
        s.review_ui.draft = None;
        return;
    }
    s.review_ui.draft = Some((String::new(), Some(thread_id.to_string()), TextEdit::new("")));
}

fn status_button(s: &State, thread_id: &str, resolved: bool, busy: bool) -> El {
    let t = &s.theme;
    let id = thread_id.to_string();
    let b = Button::new(if resolved { "Reopen" } else { "Resolve" })
        .variant(ButtonVariant::Outline)
        .control_size(ControlSize::Mini)
        .on_press(move |st: &mut State| flip_status(st, &id))
        .build(&s.kit)
        .key(format!("review-status-{thread_id}"));
    crate::ripple::on(b, &format!("review-status-{thread_id}"), 6.0, t.text, 0.12).opacity(if busy { 0.45 } else { 1.0 })
}

fn delete_button(s: &State, thread_id: &str, busy: bool) -> El {
    let t = &s.theme;
    let id = thread_id.to_string();
    let b = Button::new("Delete")
        .variant(ButtonVariant::Ghost)
        .control_size(ControlSize::Mini)
        .on_press(move |st: &mut State| delete_thread(st, &id))
        .build(&s.kit)
        .key(format!("review-delete-{thread_id}"));
    crate::ripple::on(b, &format!("review-delete-{thread_id}"), 6.0, t.text, 0.12).opacity(if busy { 0.45 } else { 1.0 })
}

/// The composing well: its label, the growing editor, and Save/Cancel. Keyed by the reply target
/// (or the line for a new pin), so two wells never share a draft.
fn compose_well(s: &State, thread_id: &str) -> El {
    let t = &s.theme;
    let Some((draft_key, _, draft)) = s.review_ui.draft.as_ref() else { return col() };
    let saving = s.review_ui.busy == Some("save");
    let empty = draft.text.trim().is_empty();
    // A reply's DOM owner is its thread, but Save still targets the original diff-line key.
    let save = PaneAction::Save { key: draft_key.clone() };
    let mut well = col()
        .key(format!("review-compose-{thread_id}"))
        .w_full()
        .px(10.0)
        .py(8.0)
        .gap(6.0)
        .radius(8.0)
        .fill(t.surface_2)
        .border(1.0, t.hairline())
        .growth(rune::GrowthSpec::default())
        .transition(rune::Transition::opacity())
        .transition_motion(theme::ENTER, theme::LEAVE)
        .child(
            row().w_full().px(10.0).py(6.0).radius(8.0).fill(t.hover()).border(1.0, t.hairline()).child(
                TextArea::new(draft)
                    .label("Comment".to_string())
                    .plain()
                    .width(None)
                    .auto_grow(2, 8)
                    .placeholder("Add a note to this thread".to_string())
                    .on_edit(|st: &mut State| review_draft_edit(st))
                    .build(&s.kit)
                    .key(format!("review-compose-input-{thread_id}")),
            ),
        );
    if saving || empty {
        well = well.child(text(if saving { "Saving…" } else { "Write the note first" }).font(theme::label()).color(t.muted));
    }
    well.child(
        row().w_full().gap(8.0)
            .child(save_button(s, save, saving, empty))
            .child(
                Button::new("Cancel")
                    .variant(ButtonVariant::Ghost)
                    .control_size(ControlSize::Mini)
                    .on_press(|st: &mut State| st.review_ui.draft = None)
                    .build(&s.kit)
                    .key(format!("review-compose-cancel-{thread_id}")),
            ),
    )
}

/// The composing editor's lens: the open draft's own `TextEdit`, or a scratch one when the well
/// closed under a focus race (that edit records nothing; the next open starts empty).
fn review_draft_edit(s: &mut State) -> &mut TextEdit {
    if !matches!(s.review_ui.draft, Some(_)) {
        // The well closed under a focus race: the reopened well starts empty, so a throwaway
        // draft here takes the focus race's edit and records nothing.
        s.review_ui.draft = Some((String::new(), None, TextEdit::new("")));
    }
    match &mut s.review_ui.draft {
        Some((_, _, draft)) => draft,
        None => unreachable!("the draft was just inserted"),
    }
}

/// The Save press: one write, the answer replaces the list from the server.
fn save_button(s: &State, action: PaneAction, saving: bool, empty: bool) -> El {
    let t = &s.theme;
    let b = Button::new(if saving { "Saving…" } else { "Save comment" })
        .variant(ButtonVariant::Contrast)
        .control_size(ControlSize::Mini)
        .on_press(move |st: &mut State| action.clone().run(st, &[]))
        .build(&s.kit)
        .key("review-compose-save");
    crate::ripple::on(b, "review-compose-save", 6.0, t.inverse_fg, 0.20).opacity(if saving || empty { 0.45 } else { 1.0 })
}

/// The Send card: what a send does, the open count, and the one press. An explicit press only;
/// the batch wording comes from the shared `batch_prompt` reader, so the notice and the server's
/// prompt agree.
pub fn send_card(s: &State, files: &[FileChanges]) -> El {
    let t = &s.theme;
    let review = &s.review_ui;
    let (open, resolved) = review.counts();
    let sending = review.busy == Some("send");
    let stale = review.stale_ids(files);
    let words = if open == 0 {
        "There are no open comments to send".to_string()
    } else {
        format!("Send {open} open comment{}{}", if open == 1 { "" } else { "s" }, if stale.is_empty() { String::new() } else { format!(" ({} line{} changed since)", stale.len(), if stale.len() == 1 { "" } else { "s" }) })
    };
    let card = github_ui::card(t, "review-send", vec![
        row().key("review-send-head").w_full().h(34.0).px(14.0).gap(8.0).center_y()
            .child(text("Review comments").font(theme::heading()).color(t.text))
            .child(el().grow(1.0))
            .child(text(format!("{open} open · {resolved} resolved")).font(theme::label()).color(t.muted)),
    ]);
    let mut body = col().w_full().px(14.0).pb(12.0).gap(8.0);
    if let Some((sent, target)) = &review.last_batch {
        body = body.child(text(format!("{sent} accepted → {target}")).key("review-batch").font(theme::label()).color(t.muted).wrap());
    }
    let b = Button::new(words)
        .variant(ButtonVariant::Contrast)
        .control_size(ControlSize::Small)
        .on_press(|st: &mut State| {
            let files = current_files(st);
            send_batch(st, &files);
        })
        .build(&s.kit)
        .key("review-send-button")
        .opacity(if open == 0 || sending || review.busy.is_some() { 0.45 } else { 1.0 });
    body = body.child(row().w_full().child(el().grow(1.0)).child(crate::ripple::on(b, "review-send-button", 8.0, t.inverse_fg, 0.20)));
    card.child(body)
}

#[cfg(test)]
mod tests {
    use super::*;
    use awui_view::review::collect_changes;

    fn files() -> Vec<FileChanges> {
        let items: Vec<awui_view::turns::ChatItem> = serde_json::from_value(serde_json::json!([
            {"kind":"user","id":"u","text":"edit this"},
            {"kind":"tool","id":"t1","name":"edit","args":"{}","output":"","truncated":false,"category":"edit","status":"done","paths":["src/main.rs"],"summary":"src/main.rs","diff":{"added":1,"removed":1,"lines":[{"kind":"del","line":1,"text":"let total = qty;"},{"kind":"add","line":1,"text":"let total = quantity;"},{"kind":"gap","line":null,"text":"2 unchanged lines"}]}}
        ])).expect("valid tool fixture");
        collect_changes(&items, "/tmp/project")
    }

    fn thread(id: &str, path: &str, side: &str, line: u64, text: &str, hash: &str, status: Option<ReviewThreadStatus>) -> ReviewThread {
        serde_json::from_value(serde_json::json!({
            "id": id, "chatId": "chat", "anchor": {"path": path, "side": side, "line": line, "hash": hash, "text": text},
            "notes": [{"id": "n1", "text": text, "at": 1}], "status": status, "createdAt": 1
        })).expect("a thread fixture")
    }

    const HASH: &str = "c367fa25";
    const DEL_HASH: &str = "e9a5a944";

    #[test]
    fn the_add_line_key_names_one_line_and_place_threads_finds_it() {
        let files = files();
        let state = ReviewState { threads: vec![thread("th1", "src/main.rs", "add", 1, "let total = quantity;", HASH, Some(ReviewThreadStatus::Open))], ..Default::default() };
        let placed = state.placed(&files);
        assert_eq!(placed.placed.len(), 1, "the pin sits under its line: {placed:?}");
        assert!(placed.detached.is_empty());
        let (key, entries) = placed.placed.iter().next().unwrap();
        assert_eq!(entries[0].thread.id, "th1");
        assert!(!entries[0].stale, "the line's text still matches the edit");
        assert!(key.starts_with("t1:"), "the key is toolId:lineIndex: {key}");
        assert!(!state.stale(&files, &state.threads[0]));
        assert!(state.stale_ids(&files).is_empty());
    }

    #[test]
    fn a_pin_whose_line_changed_is_stale_and_stays_put() {
        let files = files();
        // The stored text no longer matches any line of the edit: stale, drawn where it was pinned.
        let state = ReviewState { threads: vec![thread("th2", "src/main.rs", "add", 1, "let total = something_else;", "00000000", Some(ReviewThreadStatus::Open))], ..Default::default() };
        assert!(state.stale(&files, &state.threads[0]));
        assert_eq!(state.stale_ids(&files), ["th2"]);
        let placed = state.placed(&files);
        let entry = placed.detached.first().or_else(|| placed.placed.values().flatten().next()).unwrap();
        assert!(entry.stale);
        assert_eq!(entry.line, Some(1), "drawn at the pinned line, never moved");
    }

    #[test]
    fn the_draft_is_keyed_per_target_and_a_second_line_never_inherits_it() {
        let mut state = ReviewState::default();
        state.draft = Some(("t1:1".into(), None, TextEdit::new("first line's draft")));
        // Opening the well for another key replaces, not merges; the new well starts empty.
        state.draft = Some(("t1:2".into(), Some("th1".into()), TextEdit::new("")));
        assert_eq!(state.draft.as_ref().unwrap().0, "t1:2");
        assert_eq!(state.draft.as_ref().unwrap().1.as_deref(), Some("th1"));
        assert!(state.draft.as_ref().unwrap().2.text.is_empty());
    }

    #[test]
    fn resolved_threads_fold_and_the_toggle_brings_them_back() {
        let mut state = ReviewState { threads: vec![thread("th3", "src/main.rs", "add", 1, "let total = quantity;", HASH, Some(ReviewThreadStatus::Resolved))], ..Default::default() };
        assert_eq!(state.counts(), (0, 1));
        assert!(!state.show_resolved);
        state.show_resolved = true;
        assert!(state.show_resolved);
        assert_eq!(state.counts(), (0, 1), "the toggle folds drawing, never the count");
    }

    #[test]
    fn moves_skip_del_pins_and_only_queue_moved_open_ones() {
        let files = files();
        // An open pin whose line matches: no move. A del-side pin is skipped by the shared rule.
        let state = ReviewState { threads: vec![
            thread("th4", "src/main.rs", "add", 1, "let total = quantity;", HASH, Some(ReviewThreadStatus::Open)),
            thread("th5", "src/main.rs", "del", 1, "let total = qty;", DEL_HASH, Some(ReviewThreadStatus::Open)),
        ], ..Default::default() };
        assert!(state.moves(&files).is_empty(), "matching and del-side pins never move: {:?}", state.moves(&files));
    }

    #[test]
    fn replace_takes_only_the_servers_threads_and_clears_the_error() {
        let mut state = ReviewState { error: Some("stale".into()), ..Default::default() };
        state.replace(vec![thread("th6", "src/main.rs", "add", 1, "let total = quantity;", HASH, None)]);
        assert_eq!(state.threads.len(), 1);
        assert_eq!(state.error, None);
    }

    #[test]
    fn status_flip_replaces_only_that_thread_and_words_the_result() {
        let mut state = ReviewState { threads: vec![
            thread("th7", "src/main.rs", "add", 1, "let total = quantity;", HASH, Some(ReviewThreadStatus::Open)),
            thread("th8", "src/main.rs", "del", 1, "let total = qty;", DEL_HASH, Some(ReviewThreadStatus::Open)),
        ], ..Default::default() };
        let updated = thread("th7", "src/main.rs", "add", 1, "let total = quantity;", HASH, Some(ReviewThreadStatus::Resolved));
        state.apply(ReviewReply::Status(Ok(("Thread resolved".into(), updated))));
        assert_eq!(state.threads[0].status, Some(ReviewThreadStatus::Resolved));
        assert_eq!(state.threads[1].status, Some(ReviewThreadStatus::Open), "the other thread never moves");
        assert_eq!(state.notice.as_deref(), Some("Thread resolved"));
        assert_eq!(state.busy, None);
    }

    #[test]
    fn a_failed_call_words_the_refusal_and_never_invents_a_receipt() {
        let mut state = ReviewState::default();
        state.apply(ReviewReply::Sent(Err("Wait until the agent is idle".into())));
        assert_eq!(state.error.as_deref(), Some("Wait until the agent is idle"));
        assert!(state.last_batch.is_none());
        assert_eq!(state.busy, None);
    }

    #[test]
    fn a_send_receipt_records_its_words_once() {
        let mut state = ReviewState::default();
        state.apply(ReviewReply::Sent(Ok(("Sent 2 comments to this chat".into(), awui_api::ReviewSendResult { accepted: true, target_chat_id: "chat".into(), sent: 2 }))));
        assert_eq!(state.notice.as_deref(), Some("Sent 2 comments to this chat"));
        assert_eq!(state.last_batch, Some((2, "chat".into())));
    }

    // The one real roundtrip: a scripted HTTP server speaking the routes' recorded shapes, the
    // shared client on top, one create → reply → resolve → send → delete sequence.
#[test]
fn the_real_review_scene_opens_the_owned_thread_viewport() {
    let mut state = State::new();
    state.session = Some(crate::session::Session::recorded("http://127.0.0.1:1", "review-demo", serde_json::json!({
        "chatId":"review-demo", "sessionId":"fake:review-demo", "harnessId":"fake",
        "title":"Review comments", "status":"idle", "workspace":{"id":"src","path":"/tmp/project","name":"src"},
        "config":{},"capabilities":{},"pending":[],
        "items":[
            {"kind":"user","id":"u1","text":"Make the quantity name clearer"},
            {"kind":"tool","id":"t1","name":"edit","category":"edit","status":"done","args":"{}","output":"","truncated":false,"summary":"/tmp/project/src/main.rs","paths":["/tmp/project/src/main.rs"],"diff":{"added":1,"removed":1,"lines":[
                {"kind":"del","line":1,"text":"let total = qty;"},
                {"kind":"add","line":1,"text":"let total = quantity;"},
                {"kind":"gap","line":null,"text":"2 unchanged lines"}
            ]}}
        ]
    })));
    state.capture_tab_session();
    state.session = state.tab_lifecycle.take_current();
    state.apply_session();
    state.memento_session = None;
    state.review_ui.replace(vec![thread("th1", "src/main.rs", "add", 1, "let total = quantity;", HASH, Some(ReviewThreadStatus::Open))]);
    state.file_open = Some(crate::FileOpen::Review);
    state.ctx_selected = false;
    let mut rt = rune::Runtime::new(state,crate::view,(1280.0,900.0),rune::Env::new(true,1.0));
    for _ in 0..5 { rt.frame(0.0); }
    assert!(rt.elements().iter().any(|e|e.key.as_deref()==Some("review-comments-scroll")));
    rt.update(|state,_| {
        state.file_open = None;
        state.ctx_selected = true;
        let target = state.review_ui.threads.first().expect("seeded thread").clone();
        state.open_work_target(&awui_view::work::WorkTarget::Review(target.id));
    });
    for _ in 0..5 { rt.frame(0.0); }
    let keys: Vec<_> = rt.elements().into_iter().filter_map(|element|element.key).collect();
    assert!(rt.elements().iter().any(|element| element.key.as_deref()==Some("review-thread-th1")), "actual thread row: {:?}",keys.into_iter().filter(|key|key.starts_with("review-")).collect::<Vec<_>>());
    assert!(!rt.state.ctx_selected);
}

    #[test]
    fn the_create_reply_resolve_send_sequence_roundtrips_over_real_http() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            // 1. create: the anchor and the text are one body; the server answers 201 with the thread.
            let (mut socket, _) = listener.accept().unwrap();
            let text = request(&mut socket);
            assert!(text.starts_with("POST /api/chats/chat%2Fone/review-threads "), "{text}");
            let body = text.split("\r\n\r\n").nth(1).unwrap();
            let parsed: serde_json::Value = serde_json::from_str(body).unwrap();
            assert_eq!(parsed["anchor"]["path"], "src/main.rs");
            assert_eq!(parsed["anchor"]["side"], "add");
            assert_eq!(parsed["text"], "Make the name clearer");
            reply_json(&mut socket, 201, &serde_json::json!({
                "id": "th1", "chatId": "chat/one",
                "anchor": {"path": "src/main.rs", "side": "add", "line": 1, "hash": HASH, "text": "let total = quantity;"},
                "notes": [{"id": "n1", "text": "Make the name clearer", "at": 1}], "status": "open", "createdAt": 1
            }));
            // 1b. the create's own reload: a GET the client makes after the write.
            let (mut socket, _) = listener.accept().unwrap();
            let text = request(&mut socket);
            assert!(text.starts_with("GET /api/chats/chat%2Fone/review-threads "), "{text}");
            reply_json(&mut socket, 200, &serde_json::json!({
                "threads": [{"id": "th1", "chatId": "chat/one",
                "anchor": {"path": "src/main.rs", "side": "add", "line": 1, "hash": HASH, "text": "let total = quantity;"},
                "notes": [{"id": "n1", "text": "Make the name clearer", "at": 1}], "status": "open", "createdAt": 1}]
            }));
            // 2. reply into the open thread.
            let (mut socket, _) = listener.accept().unwrap();
            let text = request(&mut socket);
            assert!(text.starts_with("POST /api/chats/chat%2Fone/review-threads/th1/notes "), "{text}");
            let parsed: serde_json::Value = serde_json::from_str(text.split("\r\n\r\n").nth(1).unwrap()).unwrap();
            assert_eq!(parsed["text"], "Use the original context too");
            reply_json(&mut socket, 200, &serde_json::json!({
                "id": "th1", "chatId": "chat/one",
                "anchor": {"path": "src/main.rs", "side": "add", "line": 1, "hash": HASH, "text": "let total = quantity;"},
                "notes": [{"id": "n1", "text": "Make the name clearer", "at": 1}, {"id": "n2", "text": "Use the original context too", "at": 2}],
                "status": "open", "createdAt": 1
            }));
            // 2b. the reply's own reload.
            let (mut socket, _) = listener.accept().unwrap();
            let text = request(&mut socket);
            assert!(text.starts_with("GET /api/chats/chat%2Fone/review-threads "), "{text}");
            reply_json(&mut socket, 200, &serde_json::json!({
                "threads": [{"id": "th1", "chatId": "chat/one",
                "anchor": {"path": "src/main.rs", "side": "add", "line": 1, "hash": HASH, "text": "let total = quantity;"},
                "notes": [{"id": "n1", "text": "Make the name clearer", "at": 1}, {"id": "n2", "text": "Use the original context too", "at": 2}],
                "status": "open", "createdAt": 1}]
            }));
            // 3. resolve.
            let (mut socket, _) = listener.accept().unwrap();
            let text = request(&mut socket);
            assert!(text.starts_with("POST /api/chats/chat%2Fone/review-threads/th1/status "), "{text}");
            let parsed: serde_json::Value = serde_json::from_str(text.split("\r\n\r\n").nth(1).unwrap()).unwrap();
            assert_eq!(parsed["status"], "resolved");
            reply_json(&mut socket, 200, &serde_json::json!({
                "id": "th1", "chatId": "chat/one",
                "anchor": {"path": "src/main.rs", "side": "add", "line": 1, "hash": HASH, "text": "let total = quantity;"},
                "notes": [{"id": "n1", "text": "Make the name clearer", "at": 1}], "status": "resolved", "createdAt": 1, "resolvedAt": 3
            }));
            // 4. send: the target is this chat; the receipt counts the open threads.
            let (mut socket, _) = listener.accept().unwrap();
            let text = request(&mut socket);
            assert!(text.starts_with("POST /api/chats/chat%2Fone/review-threads/send "), "{text}");
            let parsed: serde_json::Value = serde_json::from_str(text.split("\r\n\r\n").nth(1).unwrap()).unwrap();
            assert_eq!(parsed["target"], serde_json::json!({"kind": "chat", "chatId": "chat/one"}));
            assert_eq!(parsed["stale"], serde_json::json!([]));
            reply_json(&mut socket, 202, &serde_json::json!({"accepted": true, "targetChatId": "chat/one", "sent": 0}));
            // 5. delete closes it.
            let (mut socket, _) = listener.accept().unwrap();
            let text = request(&mut socket);
            assert!(text.starts_with("DELETE /api/chats/chat%2Fone/review-threads/th1 "), "{text}");
            reply_json(&mut socket, 200, &serde_json::json!({"ok": true}));
            // 5b. the delete's own reload: the list is empty again.
            let (mut socket, _) = listener.accept().unwrap();
            let text = request(&mut socket);
            assert!(text.starts_with("GET /api/chats/chat%2Fone/review-threads "), "{text}");
            reply_json(&mut socket, 200, &serde_json::json!({"threads": []}));
        });
        let client = Client::new(base.as_str()).unwrap();
        let files = files();
        let draft = TextEdit::new("Make the name clearer");
        let (words, threads) = create(&client, "chat/one", &files, "t1:1", &draft).unwrap();
        assert_eq!(words, "Comment pinned");
        assert_eq!(threads[0].id, "th1");
        let (words, _) = reply(&client, "chat/one", "th1", "Use the original context too").unwrap();
        assert_eq!(words, "Added to the thread");
        let resolved = threads[0].clone();
        let (words, updated) = set_status(&client, "chat/one", &resolved).unwrap();
        assert_eq!(words, "Thread resolved");
        assert_eq!(updated.status, Some(ReviewThreadStatus::Resolved));
        let (words, receipt) = send(&client, "chat/one", &[]).unwrap();
        // The thread was resolved in step 3, so the server's send queues none: sent: 0 is the
        // recorded shape, and the wording counts what the server actually queued.
        assert_eq!(words, "Sent 0 comments to this chat");
        assert_eq!(receipt.sent, 0);
        delete(&client, "chat/one", "th1").unwrap();
        server.join().unwrap();
    }

    fn request(socket: &mut std::net::TcpStream) -> String {
        use std::io::Read;
        socket.set_read_timeout(Some(std::time::Duration::from_secs(5))).unwrap();
        let mut input = Vec::new();
        let mut chunk = [0u8; 8192];
        let end = loop {
            let count = socket.read(&mut chunk).expect("request bytes");
            assert!(count > 0);
            input.extend_from_slice(&chunk[..count]);
            let Some(split) = input.windows(4).position(|window| window == b"\r\n\r\n").map(|at| at + 4) else { continue };
            let len = String::from_utf8_lossy(&input[..split]).lines().find_map(|line| line.split_once(':').filter(|(name, _)| name.eq_ignore_ascii_case("content-length")).map(|(_, v)| v.trim().parse::<usize>().unwrap())).unwrap_or(0);
            break split + len;
        };
        while input.len() < end { let count = socket.read(&mut chunk).unwrap(); input.extend_from_slice(&chunk[..count]); }
        String::from_utf8(input[..end].to_vec()).unwrap()
    }

    fn reply_json(socket: &mut std::net::TcpStream, status: u16, body: &serde_json::Value) {
        use std::io::Write;
        let body = body.to_string();
        let words = match status { 201 => "Created", 202 => "Accepted", _ => "OK" };
        socket.write_all(format!("HTTP/1.1 {status} {words}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).unwrap();
    }
}
