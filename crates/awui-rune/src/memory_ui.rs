//! Rune's Memory screen (`MemoryDialog.tsx`): the shared Markdown book as chapters under You
//! and each project, with server search, in-place edits and reversible deletes. Reads and writes go
//! through one channel kept in the state: each reply carries its serial, so an older answer never
//! replaces a newer one. The web is the reference; this file draws the same rows and words.

use std::sync::mpsc::{Receiver, Sender};
use awui_client::{MemoryChapterRow, MemoryChapterText, MemoryChangeView, MemoryList};
use rune::{Color, El, TextEdit, col, el, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, TextInput};
use awui_api::memory::MemoryStatus;

use awui_view::memory_view::{MemoryViewScope, count_words, filter_memory, memory_groups, memory_hit_groups, memory_query, memory_sections, MemorySectionView};
use crate::theme;
use crate::ui::{icon, icons};
use crate::State;

/// One scope tab as the web's Segmented control shows them.
pub const SCOPES: [&str; 4] = ["All", "You", "This project", "Appendices"];

pub fn scope_of(index: usize) -> MemoryViewScope {
    match index { 1 => MemoryViewScope::User, 2 => MemoryViewScope::Project, 3 => MemoryViewScope::Appendices, _ => MemoryViewScope::All }
}

pub fn scope_index(scope: MemoryViewScope) -> usize {
    match scope { MemoryViewScope::All => 0, MemoryViewScope::User => 1, MemoryViewScope::Project => 2, MemoryViewScope::Appendices => 3 }
}

/// The book's listing as the state keeps it: the filtered rows, their folded groups and the raw chapters.
pub struct MemoryState {
    pub open: bool,
    /// The book's id for the open project, from the git remote; empty while unknown.
    pub project: String,
    pub scope: MemoryViewScope,
    pub query: TextEdit,
    pub list: Option<MemoryList>,
    pub all_chapters: Vec<MemoryChapterRow>,
    pub loading: bool,
    pub error: Option<String>,
    pub selected: Option<String>,
    pub selected_title: String,
    pub document: Option<MemoryChapterText>,
    pub document_error: Option<String>,
    pub sections: Vec<MemorySectionView>,
    pub open_sections: std::collections::HashSet<String>,
    /// The section a hit asked to open; only a chapter opened this way skips the first heading.
    pub pending_section: Option<String>,
    pub editing: Option<EditState>,
    pub adding: Option<AddState>,
    pub changes: std::collections::BTreeMap<String, MemoryChangeView>,
    pub changes_order: Vec<String>,
    pub changes_open: bool,
    pub busy: bool,
    /// The Settings section's own read of `/api/memory/status`, and whether it has been asked.
    pub status: Option<MemoryStatus>,
    pub status_error: Option<String>,
    pub status_read: bool,
    /// The toast posting an accepted note change shows, and which op it answered.
    pub toast: String,
    pub pending_op: String,
    /// The serial of the newest list read, and of its answer.
    pub read_serial: u64,
    pub answered_read: u64,
    /// The serial of the newest chapter read, and of its answer.
    pub chapter_serial: u64,
    pub answered_chapter: u64,
    /// When a paused search is due on the poll clock (`s.now`).
    pub search_at: f64,
    /// Whether a worker is in flight; the window wakes only then.
    pub in_flight: usize,
    pub tx: Option<Sender<Reply>>,
    pub rx: Option<Receiver<Reply>>,
}

impl Default for MemoryState {
    fn default() -> Self {
        Self { open: false, project: String::new(), scope: MemoryViewScope::All, query: TextEdit::default(), list: None, all_chapters: Vec::new(), loading: false, error: None, selected: None, selected_title: String::new(), document: None, document_error: None, sections: Vec::new(), open_sections: Default::default(), pending_section: None, editing: None, adding: None, changes: Default::default(), changes_order: Vec::new(), changes_open: false, busy: false, status: None, status_error: None, status_read: false, toast: String::new(), pending_op: String::new(), read_serial: 0, answered_read: 0, chapter_serial: 0, answered_chapter: 0, search_at: 0.0, in_flight: 0, tx: None, rx: None }
    }
}

#[derive(Clone, Default)]
pub struct EditState {
    pub rel: String,
    pub section: String,
    pub old: String,
    pub text: TextEdit,
    pub error: Option<String>,
}

#[derive(Clone, Default)]
pub struct AddState {
    pub scope: String,
    pub project: String,
    pub chapter: TextEdit,
    pub section: TextEdit,
    pub text: TextEdit,
    pub error: Option<String>,
}

/// A worker's answer, stamped with the serial it answers.
pub enum Reply {
    Status(Result<awui_client::MemoryStatus, String>),
    Project(Result<awui_api::memory::MemoryProject, String>),
    List { serial: u64, result: Result<MemoryList, String> },
    All(Result<MemoryList, String>),
    Chapter { serial: u64, rel: String, result: Result<MemoryChapterText, String> },
    Changes(Result<awui_client::MemoryChanges, String>),
    Note(Result<awui_client::MemoryNoteResult, String>),
    Undo(Result<awui_client::MemoryUndoResult, String>),
}

fn ensure_channel(s: &mut State) {
    if s.memory.rx.is_some() { return; }
    let (tx, rx) = std::sync::mpsc::channel();
    s.memory.tx = Some(tx);
    s.memory.rx = Some(rx);
}

fn spawn(s: &mut State, job: impl FnOnce(Result<awui_client::Client, String>) -> Reply + Send + 'static) {
    ensure_channel(s);
    let Some(tx) = s.memory.tx.clone() else { return };
    let Some(base) = s.base.clone() else { return };
    s.memory.in_flight += 1;
    std::thread::spawn(move || {
        let _ = tx.send(job(awui_client::Client::new(&base).map_err(|error| error.to_string())));
    });
}

fn then<T: Send + 'static>(client: Result<awui_client::Client, String>, read: impl FnOnce(&awui_client::Client) -> Result<T, awui_client::ClientError>) -> Result<T, String> {
    client.and_then(|client| read(&client).map_err(|error| error.to_string()))
}

pub fn open(s: &mut State) {
    s.memory.open = true;
    s.memory.error = None;
    s.memory.selected = None;
    s.memory.document = None;
    s.memory.sections.clear();
    s.memory.editing = None;
    s.memory.adding = None;
    s.memory.search_at = 0.0;
    if !s.is_open("memory-group-you") { s.toggle("memory-group-you"); }
    ensure_channel(s);
    if s.base.is_none() { return; }
    refresh(s);
    refresh_changes(s);
    refresh_all(s);
    let chat = s.session.as_ref().map(|session| session.chat_id.clone());
    let workspace = s.session.as_ref().map(|session| session.workspace_id()).filter(|id| !id.is_empty());
    if chat.is_some() || workspace.is_some() {
        spawn(s, move |client| Reply::Project(then(client, |c| c.memory_project(chat.as_deref(), workspace.as_deref()))));
    }
}

/// Read the listing for the current scope, project and query; the serial drops an older answer.
pub fn refresh(s: &mut State) {
    s.memory.read_serial = s.memory.read_serial.wrapping_add(1);
    let serial = s.memory.read_serial;
    let query = memory_query(s.memory.scope, (!s.memory.project.is_empty()).then_some(s.memory.project.as_str()), &s.memory.query.text);
    s.memory.loading = true;
    s.memory.error = None;
    spawn(s, move |client| Reply::List { serial, result: then(client, |c| c.memory_list(query.scope, query.project.as_deref(), query.query.as_deref())) });
}

pub fn refresh_all(s: &mut State) {
    spawn(s, |client| Reply::All(then(client, |c| c.memory_list(None, None, None))));
}

pub fn refresh_changes(s: &mut State) {
    spawn(s, |client| Reply::Changes(then(client, |c| c.memory_changes())));
}

/// Open one chapter and its Markdown; `section` opens and scrolls to one heading.
pub fn open_chapter(s: &mut State, rel: String, title: String, section: Option<String>) {
    s.memory.selected = Some(rel.clone());
    s.memory.selected_title = title;
    s.memory.editing = None;
    s.memory.adding = None;
    s.memory.document = None;
    s.memory.document_error = None;
    s.memory.sections.clear();
    s.memory.open_sections.clear();
    s.memory.chapter_serial = s.memory.chapter_serial.wrapping_add(1);
    let serial = s.memory.chapter_serial;
    spawn(s, move |client| Reply::Chapter { serial, rel: rel.clone(), result: then(client, |c| c.memory_chapter(&rel)) });
    s.memory.pending_section = section.clone();
    if let Some(section) = section { s.memory.open_sections.insert(section); }
}

/// The request's pause (the web's 220 ms debounce for a real search, none for a cleared field).
pub fn edit_query(s: &mut State) {
    s.memory.search_at = s.now + if s.memory.query.text.trim().chars().count() >= 2 { 0.220 } else { 0.0 };
}

pub fn apply(s: &mut State, reply: Reply) {
    match reply {
        Reply::Status(result) => {
            s.memory.in_flight = s.memory.in_flight.saturating_sub(1);
            match result {
                Ok(status) => { s.memory_enabled = status.enabled; s.memory.status = Some(status); s.memory.status_error = None; }
                Err(error) => { s.memory.status_error = Some(error); }
            }
        }
        Reply::Project(result) => {
            s.memory.in_flight = s.memory.in_flight.saturating_sub(1);
            if let Ok(found) = result { s.memory.project = found.project; refresh(s); }
        }
        Reply::List { serial, result } => {
            s.memory.in_flight = s.memory.in_flight.saturating_sub(1);
            if serial == s.memory.read_serial {
                match result {
                    Ok(list) => { s.memory.list = Some(filter_memory(list, s.memory.scope)); s.memory.error = None; }
                    Err(error) => { s.memory.error = Some(error); }
                }
                s.memory.answered_read = serial;
                s.memory.loading = false;
            }
        }
        Reply::All(result) => {
            s.memory.in_flight = s.memory.in_flight.saturating_sub(1);
            if let Ok(list) = result { s.memory.all_chapters = list.chapters; }
        }
        Reply::Chapter { serial, rel, result } => {
            s.memory.in_flight = s.memory.in_flight.saturating_sub(1);
            if serial == s.memory.chapter_serial && s.memory.selected.as_deref() == Some(rel.as_str()) {
                match result {
                    Ok(doc) => {
                        let sections = memory_sections(&doc.text);
                        let headings: Vec<String> = sections.iter().map(|view| view.heading.clone()).collect();
                        let asked = s.memory.pending_section.take();
                        s.memory.open_sections.retain(|heading| headings.contains(heading));
                        // A clean chapter opens its first heading; a hit's chapter opens only that section.
                        if asked.is_none() { if let Some(first) = headings.first() { s.memory.open_sections.insert(first.clone()); } }
                        s.memory.sections = sections;
                        s.memory.document = Some(doc);
                        s.memory.document_error = None;
                    }
                    Err(error) => { s.memory.document_error = Some(error); }
                }
            }
        }
        Reply::Changes(result) => {
            s.memory.in_flight = s.memory.in_flight.saturating_sub(1);
            if let Ok(changes) = result {
                s.memory.changes_order = changes.changes.iter().map(|change| change.id.clone()).collect();
                s.memory.changes = changes.changes.into_iter().map(|change| (change.id.clone(), change)).collect();
            }
        }
        Reply::Note(result) => {
            s.memory.in_flight = s.memory.in_flight.saturating_sub(1);
            match result {
                Ok(answer) if answer.ok => {
                    s.memory.busy = false;
                    let toast = s.memory.toast.clone();
                    let undo = answer.undo.clone();
                    let rel = answer.rel.clone();
                    match undo {
                        Some(change) => {
                            let key = format!("memory-{}", change.id);
                            s.toasts.push_with_action(&key, &toast, "Undo", s.now, move |s: &mut State| undo_change(s, &change.id));
                        }
                        None => s.toasts.push("memory-note", &toast, crate::toasts::Kind::Ok, s.now),
                    }
                    if s.memory.pending_op == "add" {
                        let adding = s.memory.adding.take();
                        let (title, section) = adding.map_or_else(|| ("Notes".to_string(), None), |a| (a.chapter.text.trim().to_string(), Some(a.section.text.trim().to_string()).filter(|section| !section.is_empty()).or_else(|| Some("Notes".to_string()))));
                        s.memory.selected_title = title;
                        open_chapter(s, answer.rel.clone(), s.memory.selected_title.clone(), section);
                    } else {
                        s.memory.editing = None;
                        if s.memory.selected.as_deref() == Some(rel.as_str()) { open_chapter(s, rel.clone(), s.memory.selected_title.clone(), None); }
                    }
                    refresh(s);
                    refresh_changes(s);
                }
                Ok(answer) => {
                    s.memory.busy = false;
                    s.memory.error = None;
                    if let Some(edit) = &mut s.memory.editing {
                        if edit.rel == answer.rel { edit.error = Some(answer.note); }
                    } else if let Some(adding) = &mut s.memory.adding {
                        adding.error = Some(answer.note);
                    } else {
                        s.toasts.push("memory-refused", &answer.note, crate::toasts::Kind::Warn, s.now);
                    }
                }
                Err(error) => {
                    s.memory.busy = false;
                    if let Some(edit) = &mut s.memory.editing { edit.error = Some(error.clone()); }
                    else if let Some(adding) = &mut s.memory.adding { adding.error = Some(error.clone()); }
                    else { s.memory.error = Some(error); }
                }
            }
        }
        Reply::Undo(result) => {
            s.memory.in_flight = s.memory.in_flight.saturating_sub(1);
            s.memory.busy = false;
            match result {
                Ok(answer) => {
                    if let Some(change) = s.memory.changes.get_mut(&answer.state.id) { *change = answer.state; }
                    s.toasts.push("memory-undo", "Memory change undone.", crate::toasts::Kind::Ok, s.now);
                    if s.memory.selected.as_deref() == Some(answer.rel.as_str()) {
                        if let Some(text) = answer.text { s.memory.document = Some(MemoryChapterText { rel: answer.rel, text, hash: String::new() }); s.memory.sections = memory_sections(s.memory.document.as_ref().map(|d| d.text.as_str()).unwrap_or("")); }
                    }
                    refresh(s);
                    refresh_changes(s);
                }
                Err(error) => { s.memory.error = Some(error); }
            }
        }
    }
}

/// Read `/api/memory/status`: the palette's gate and Settings' live counts.
pub fn read_status(s: &mut State) {
    s.memory.status_read = true;
    spawn(s, |client| Reply::Status(then(client, |c| c.memory_status())));
}

/// Poll every reply and start a paused search once due.
pub fn poll(s: &mut State, t: f64, tx: &mut rune::Tx) -> bool {
    let mut changed = false;
    if let Some(rx) = &s.memory.rx {
        let replies: Vec<Reply> = rx.try_iter().collect();
        for reply in replies { apply(s, reply); changed = true; }
    }
    if s.memory.open && t >= s.memory.search_at && s.memory.search_at > 0.0 {
        s.memory.search_at = 0.0;
        refresh(s);
        changed = true;
    }
    if s.memory.in_flight > 0 { tx.wake_after(std::time::Duration::from_millis(16)); }
    changed
}

pub fn undo_change(s: &mut State, id: &str) {
    let id = id.to_string();
    s.memory.busy = true;
    spawn(s, move |client| Reply::Undo(then(client, |c| c.memory_undo(&id))));
}

pub fn save_edit(s: &mut State) {
    let Some(edit) = &s.memory.editing else { return };
    let body = serde_json::json!({"op":"update","rel":edit.rel,"old":edit.old,"text":edit.text.text});
    s.memory.busy = true;
    s.memory.toast = "Memory note updated.".into();
    s.memory.pending_op = "update".into();
    spawn(s, move |client| Reply::Note(then(client, |c| c.memory_note(&body))));
}

pub fn delete_note(s: &mut State, old: String) {
    let Some(document) = &s.memory.document else { return };
    let rel = document.rel.clone();
    let body = serde_json::json!({"op":"delete","rel":rel,"old":old});
    s.memory.busy = true;
    s.memory.toast = "Memory note deleted.".into();
    s.memory.pending_op = "delete".into();
    spawn(s, move |client| Reply::Note(then(client, |c| c.memory_note(&body))));
}

pub fn add_note(s: &mut State) {
    let Some(adding) = &s.memory.adding else { return };
    let mut body = serde_json::json!({"op":"add","scope":adding.scope,"chapter":adding.chapter.text.trim(),"section":adding.section.text.trim(),"text":adding.text.text.trim()});
    if adding.scope == "project" { body["project"] = serde_json::json!(adding.project); }
    s.memory.busy = true;
    s.memory.toast = "Memory note added.".into();
    s.memory.pending_op = "add".into();
    spawn(s, move |client| Reply::Note(then(client, |c| c.memory_note(&body))));
}

fn chapter_button(s: &State, group: &awui_view::memory_view::MemoryChapterGroup, active: bool) -> El {
    let t = &s.theme;
    let rel = group.rel.clone();
    let title = group.title.clone();
    let name = if group.appendix { format!("Appendix · {}", group.title) } else { group.title.clone() };
    let meta = if group.appendix { group.summary.clone() } else {
        let notes = count_words(group.notes as usize, "note");
        if group.summary.is_empty() { notes } else { format!("{notes} · {}", group.summary) }
    };
    let key = format!("memory-chapter-{}", group.rel);
    let open = move |s: &mut State| open_chapter(s, rel.clone(), title.clone(), None);
    let mut b = row().key(key).w_full().px(10.0).py(8.0).gap(4.0).radius(8.0).role("button").label(name.clone()).focusable(true).fill(if active { t.active() } else { Color::TRANSPARENT }).hover(t.hover()).on_press(open)
        .child(col().w_full().gap(2.0).child(text(name).font(theme::body_medium_13()).color(t.text).truncate().min_w(0.0)).child(text(meta).font(theme::label()).color(t.muted).truncate().min_w(0.0)));
    b = b.w_full();
    b
}

fn group(s: &State, id: &str, title: &str, rows: &[awui_view::memory_view::MemoryChapterGroup]) -> El {
    let t = &s.theme;
    let key = format!("memory-group-{id}");
    let open = s.is_open(&key);
    let head = row().key(format!("{key}-head")).w_full().px(10.0).py(6.0).gap(8.0).center_y().role("button").label(title.to_string()).expanded(open).focusable(true).hover(t.hover()).on_press({ let k = key.clone(); move |s: &mut State, tx: &mut rune::Tx| { let was = s.is_open(&k); s.toggle(&k); if s.is_open(&k) != was { crate::fold_give::start(s, &k, !was, tx); } } })
        .child(crate::chat_ui::fold_chevron(s, &key, open, true))
        .child(text(title.to_string()).font(theme::label()).color(t.text_2).truncate().min_w(0.0))
        .child(el().grow(1.0))
        .child(text(count_words(rows.len(), "chapter")).font(theme::label()).color(t.muted));
    let mut body = col().key(key.clone()).w_full().growth(crate::fold_give::growth(s)).fold_glide(crate::fold_give::spring(s, open)).child(head);
    body = body.child(crate::chat_ui::fold_body(s, &key, open, None, || {
        let mut list = col().w_full().gap(2.0);
        for row in rows { list = list.child(chapter_button(s, row, s.memory.selected.as_deref() == Some(row.rel.as_str()))); }
        list
    }));
    body
}

fn phone_layout() -> bool {
    rune::memo::layout_with("memory-room", |r| r[2]).map_or(false, |width| width < 700.0)
}

fn toolbar(s: &State) -> El {
    let t = &s.theme;
    let options: Vec<&str> = SCOPES.to_vec();
    let chosen = scope_index(s.memory.scope);
    let scope = crate::settings_ui::segmented_fit(t, "memory-scope", &options, chosen, |s: &mut State, index| {
        s.memory.scope = scope_of(index);
        refresh(s);
    });
    let search = TextInput::new(&s.memory.query).plain().label("Search memory".to_string()).width(None).placeholder("Search memory".to_string())
        .on_edit(|s: &mut State| { crate::memory_ui::edit_query(s); &mut s.memory.query })
        .on_change(|s: &mut State, _tx: &mut rune::Tx| { crate::memory_ui::edit_query(s); })
        .build(&s.kit).key("memory-search");
    let search_row = row().key("memory-search-row").h(34.0).px(10.0).gap(6.0).center_y().radius(8.0).fill(t.bg).border(1.0, t.hairline_strong())
        .grow(1.0).min_w(0.0)
        .child(icon("memory-search-glyph", icons::SEARCH, 13.0, t.muted))
        .child(search);
    let add = small_button(s, "memory-add", "Add note", false, |s: &mut State| {
        let scope = if s.memory.scope == MemoryViewScope::User || s.memory.project.is_empty() { "user" } else { "project" };
        s.memory.editing = None;
        s.memory.adding = Some(AddState { scope: scope.into(), project: s.memory.project.clone(), chapter: TextEdit::new("notes"), section: TextEdit::new("Notes"), text: TextEdit::default(), error: None });
    });
    // On a narrow card the group, search and Add note share rows: the scope tabs stay whole.
    let mut bar = if phone_layout() { col().key("memory-toolbar").w_full().gap(6.0) } else { row().key("memory-toolbar").w_full().gap(8.0).center_y() };
    if phone_layout() {
        bar = bar.child(row().w_full().gap(8.0).center_y().child(scope).child(add))
            .child(search_row.w_full());
    } else {
        bar = bar.child(scope).child(search_row).child(add);
    }
    bar
}

fn small_button(s: &State, key: &str, label: &str, disabled: bool, act: impl Fn(&mut State) + 'static) -> El {
    Button::new(label.to_string()).variant(ButtonVariant::Outline).control_size(ControlSize::Small).disabled(disabled).on_press(act).build(&s.kit).key(key.to_string())
}

fn chapters(s: &State) -> El {
    let t = &s.theme;
    let list = s.memory.list.clone().unwrap_or_default();
    let groups = memory_groups(&list);
    let mut out = col().key("memory-index").w_full().gap(4.0);
    if s.memory.loading { out = out.child(text("Loading memory…").font(theme::small()).color(t.muted).px(10.0).py(8.0)); }
    if let Some(error) = &s.memory.error { out = out.child(text(error.clone()).font(theme::small()).color(t.danger).px(10.0).py(8.0).wrap()); }
    let searching = s.memory.query.text.trim().chars().count() >= 2;
    if !s.memory.loading && s.memory.error.is_none() && searching {
        let hits = memory_hit_groups(&list);
        let count = list.hits.as_ref().map_or(0, Vec::len);
        out = out.child(text(if count > 0 { count_words(count, "hit") } else { "No matches".into() }).font(theme::label()).color(t.muted).px(10.0).py(6.0));
        for group in hits {
            let mut column = col().key(format!("memory-hit-group-{}", group.rel)).w_full().gap(2.0).child(text(group.title.clone()).font(theme::label()).color(t.text_2).px(10.0).py(4.0));
            for (i, hit) in group.sections.iter().enumerate() {
                let row_key = format!("memory-hit-{}-{i}", group.rel);
                let section = if hit.section.is_empty() { "Document".to_string() } else { hit.section.clone() };
                let rel = hit.rel.clone();
                let heading = hit.section.clone();
                let title = group.title.clone();
                column = column.child(row().key(row_key).w_full().px(10.0).py(8.0).gap(4.0).radius(8.0).role("button").label(format!("{section} in {title}")).focusable(true).hover(t.hover()).on_press(move |s: &mut State| open_chapter(s, rel.clone(), title.clone(), (!heading.is_empty()).then(|| heading.clone())))
                    .child(col().w_full().gap(2.0).child(text(section).font(theme::body_medium_13()).color(t.text)).child(text(hit.text.clone()).font(theme::small()).color(t.muted).wrap())));
            }
            out = out.child(column);
        }
    }
    if !s.memory.loading && s.memory.error.is_none() && !searching {
        out = out.child(group(s, "you", "You", &groups.you));
        for project in &groups.projects {
            let short = project.id.split('-').last().unwrap_or(&project.id).to_string();
            out = out.child(group(s, &format!("project-{}", project.id), &short, &project.chapters));
        }
        if groups.you.is_empty() && groups.projects.is_empty() { out = out.child(text("Nothing here yet. Add a note to start the book.").font(theme::small()).color(t.muted).px(10.0).py(8.0)); }
    }
    out
}

fn markdown(s: &State, key: String, source: &str) -> El {
    crate::markdown_ui::configure(rune_kit::Markdown::new(source)).selectable(true).build(&s.kit).key(key)
}

fn section_open(s: &State, key: &str) -> bool {
    let heading = key.strip_prefix("memory-section-").unwrap_or(key);
    s.memory.open_sections.contains(heading)
}

fn reader(s: &State, narrow: bool) -> El {
    let t = &s.theme;
    let Some(rel) = &s.memory.selected else {
        return col().key("memory-reader-empty").w_full().grow(1.0).gap(6.0).center().py(24.0)
            .child(text("Choose a chapter to read it here.").font(theme::small()).color(t.text_2))
            .child(text("Search from 2 characters. A hit opens its section.").font(theme::label()).color(t.muted));
    };
    let title = s.memory.selected_title.clone();
    let mut head = row().key("memory-reader-head").w_full().gap(8.0).center_y();
    if narrow {
        head = head.child(small_button(s, "memory-back", "All chapters", false, |s: &mut State| { s.memory.selected = None; s.memory.document = None; s.memory.sections.clear(); }));
    } else {
        head = head.child(small_button(s, "memory-back", "All chapters", false, |s: &mut State| { s.memory.selected = None; s.memory.document = None; s.memory.sections.clear(); }));
    }
    head = head.child(text(title).font(theme::body_medium_13()).color(t.text).truncate().grow(1.0).min_w(0.0));
    let mut body = col().key("memory-reader").w_full().grow(1.0).min_w(0.0).gap(8.0).child(head);
    if let Some(error) = &s.memory.document_error {
        body = body.child(text(error.clone()).font(theme::small()).color(t.danger).wrap());
    } else if s.memory.document.is_none() && s.memory.adding.is_none() {
        body = body.child(text("Loading chapter…").font(theme::small()).color(t.muted));
    }
    for (index, section) in s.memory.sections.iter().enumerate() {
        let key = format!("memory-section-{}-{index}", rel);
        let open = s.memory.open_sections.contains(&section.heading);
        let note_count = count_words(section.rows.len(), "note");
        let section_head = row().key(format!("{key}-head")).w_full().px(10.0).py(6.0).gap(6.0).center_y().role("button").label(section.heading.clone()).expanded(open).focusable(true).hover(t.hover())
            .on_press({ let key = key.clone(); let heading = section.heading.clone(); move |s: &mut State, tx: &mut rune::Tx| { let was = s.memory.open_sections.contains(&heading); if was { s.memory.open_sections.remove(&heading); } else { s.memory.open_sections.insert(heading.clone()); } if was != s.memory.open_sections.contains(&heading) { crate::fold_give::start(s, &key, !was, tx); } } })
            .child(crate::chat_ui::fold_chevron(s, &key, open, true))
            .child(text(section.heading.clone()).font(theme::body_medium_13()).color(t.text).truncate().grow(1.0).min_w(0.0))
            .child(text(if section.rows.is_empty() { String::new() } else { note_count }).font(theme::label()).color(t.muted));
        let mut fold = col().key(key.clone()).w_full().growth(crate::fold_give::growth(s)).fold_glide(crate::fold_give::spring(s, open)).child(section_head);
        let section_heading = section.heading.clone();
        fold = fold.child(crate::chat_ui::fold_body(s, &key, open, None, || {
            let section = s.memory.sections.iter().find(|candidate| candidate.heading == section_heading).cloned().unwrap_or_default();
            if section.rows.is_empty() { return markdown(s, format!("memory-doc-{index}"), &section.text); }
            let mut rows = col().w_full().gap(6.0);
            for (row_index, line) in section.rows.iter().enumerate() {
                let note = line.note.clone().unwrap_or_else(|| line.label.clone());
                let key = format!("memory-note-{index}-{row_index}");
                let editing = s.memory.editing.as_ref().is_some_and(|edit| edit.rel == *rel && edit.section == section.heading && edit.old == note);
                if editing {
                    let edit = s.memory.editing.as_ref().expect("checked above");
                    let key_input = format!("memory-edit-{index}-{row_index}");
                    let field = TextInput::new(&edit.text).plain().label(format!("Edit note {}", line.label)).width(None).placeholder("Note text").read_only(s.memory.busy)
                        .on_edit(|s: &mut State| &mut s.memory.editing.as_mut().expect("edit field").text)
                        .on_key(|s: &mut State, event: &rune::KeyEvent, _tx: &mut rune::Tx| {
                            match event.key {
                                rune::Key::Enter => { save_edit(s); true }
                                rune::Key::Escape => { s.memory.editing = None; true }
                                _ => false,
                            }
                        })
                        .build(&s.kit).key(key_input);
                    let mut block = col().key(format!("{key}-edit")).w_full().gap(6.0)
                        .child(row().w_full().h(34.0).px(10.0).center_y().radius(8.0).fill(t.bg).border(1.0, t.hairline_strong()).child(field))
                        .child(row().w_full().gap(6.0).center_y().child(el().grow(1.0))
                            .child(small_button(s, &format!("memory-edit-cancel-{index}-{row_index}"), "Cancel", s.memory.busy, |s: &mut State| s.memory.editing = None))
                            .child(small_button(s, &format!("memory-edit-save-{index}-{row_index}"), "Save", s.memory.busy || edit.text.text.trim().is_empty(), save_edit)));
                    if let Some(error) = &edit.error {
                        block = block.child(text(error.clone()).font(theme::small()).color(t.danger).wrap().key(format!("memory-edit-error-{index}-{row_index}")));
                    }
                    rows = rows.child(block);
                } else {
                    let text = format!("- {note}");
                    let rel_for_edit = rel.clone();
                    let heading_for_edit = section.heading.clone();
                    let edit_key = format!("memory-edit-button-{index}-{row_index}");
                    let delete_key = format!("memory-delete-{index}-{row_index}");
                    let delete_note_text = note.clone();
                    let note_label = line.label.clone();
                    rows = rows.child(row().key(format!("{key}")).w_full().gap(8.0).items_start()
                        .child(col().w_full().grow(1.0).min_w(0.0).child(markdown(s, format!("memory-note-md-{index}-{row_index}"), &text)))
                        .child(small_button(s, &edit_key, "Edit", s.memory.busy, move |s: &mut State| {
                            s.memory.adding = None;
                            s.memory.editing = Some(EditState { rel: rel_for_edit.clone(), section: heading_for_edit.clone(), old: note.clone(), text: TextEdit::new(&note), error: None });
                        }).label(format!("Edit note {}", note_label)))
                        .child(small_button(s, &delete_key, "Delete", s.memory.busy, move |s: &mut State| delete_note(s, delete_note_text.clone())).label(format!("Delete note {}", note_label))));
                }
            }
            rows
        }));
        body = body.child(fold);
    }
    if s.memory.document.is_some() && s.memory.sections.is_empty() {
        body = body.child(markdown(s, format!("memory-doc-{rel}"), &s.memory.document.as_ref().map(|d| d.text.as_str()).unwrap_or("")));
    }
    body
}

fn add_form(s: &State) -> Option<El> {
    let adding = s.memory.adding.as_ref()?;
    let t = &s.theme;
    let mut form = col().key("memory-note-form").w_full().px(12.0).py(12.0).gap(8.0).radius(10.0).fill(t.hover()).border(1.0, t.hairline())
        .child(text("Add note").font(theme::body_medium_13()).color(t.text));
    let scopes: Vec<&str> = if s.memory.project.is_empty() { vec!["You"] } else { vec!["You", "This project"] };
    let chosen = usize::from(adding.scope == "project" && !s.memory.project.is_empty());
    let scope_pick = crate::settings_ui::segmented(t, "memory-note-scope", &scopes, chosen, |s: &mut State, index| {
        if let Some(adding) = &mut s.memory.adding {
            adding.scope = if index == 1 { "project".into() } else { "user".into() };
            adding.project = s.memory.project.clone();
            adding.chapter = TextEdit::new("notes");
        }
    });
    let chapter = TextInput::new(&adding.chapter).plain().label("Note chapter".to_string()).width(None).placeholder("notes")
        .on_edit(|s: &mut State| &mut s.memory.adding.as_mut().expect("add form").chapter).build(&s.kit).key("memory-note-chapter");
    let section = TextInput::new(&adding.section).plain().label("Note section".to_string()).width(None).placeholder("Notes")
        .on_edit(|s: &mut State| &mut s.memory.adding.as_mut().expect("add form").section).build(&s.kit).key("memory-note-section");
    let text_area = rune_kit::TextArea::new(&adding.text).plain().label("Note text".to_string()).width(None).rows(5).placeholder("A useful fact, not a credential")
        .on_edit(|s: &mut State| &mut s.memory.adding.as_mut().expect("add form").text).build(&s.kit).key("memory-note-text");
    let field = |key: &str, label: &str, control: El| col().key(key.to_string()).w_full().gap(4.0).child(text(label.to_string()).font(theme::label()).color(t.muted)).child(control);
    form = form.child(row().w_full().gap(8.0).items_start()
        .child(col().key("memory-note-scope-row").gap(4.0).child(text("Note scope").font(theme::label()).color(t.muted)).child(scope_pick))
        .child(field("memory-note-chapter-row", "Chapter", chapter).grow(1.0).min_w(0.0))
        .child(field("memory-note-section-row", "Section", section).grow(1.0).min_w(0.0)))
        .child(field("memory-note-text-row", "Note text", text_area));
    if let Some(error) = &adding.error {
        form = form.child(text(error.clone()).font(theme::small()).color(t.danger).wrap().key("memory-note-error"));
    }
    let save_disabled = s.memory.busy || adding.chapter.text.trim().is_empty() || adding.text.text.trim().is_empty();
    form = form.child(row().w_full().gap(6.0).center_y().child(el().grow(1.0))
        .child(small_button(s, "memory-note-cancel", "Cancel", false, |s: &mut State| s.memory.adding = None))
        .child(small_button(s, "memory-note-save", "Save note", save_disabled, add_note)));
    Some(form)
}

fn changes_fold(s: &State) -> El {
    let t = &s.theme;
    let key = "memory-changes";
    let open = s.is_open(key);
    let count = s.memory.changes_order.len();
    let head = row().key(format!("{key}-head")).w_full().px(10.0).py(6.0).gap(8.0).center_y().role("button").label("Recent changes".to_string()).expanded(open).focusable(true).hover(t.hover())
        .on_press({ let k = key.to_string(); move |s: &mut State, tx: &mut rune::Tx| { let was = s.is_open(&k); s.toggle(&k); if s.is_open(&k) != was { crate::fold_give::start(s, &k, !was, tx); } } })
        .child(crate::chat_ui::fold_chevron(s, key, open, true))
        .child(text("Recent changes".to_string()).font(theme::label()).color(t.text_2))
        .child(el().grow(1.0))
        .child(text(count_words(count, "change")).font(theme::label()).color(t.muted));
    let mut fold = col().key(key.to_string()).w_full().growth(crate::fold_give::growth(s)).fold_glide(crate::fold_give::spring(s, open)).child(head);
    fold = fold.child(crate::chat_ui::fold_body(s, key, open, None, || {
        let mut list = col().key("memory-change-list").w_full().gap(4.0);
        if s.memory.changes_order.is_empty() { list = list.child(text("No changes yet.").font(theme::small()).color(t.muted)); }
        for id in &s.memory.changes_order {
            let Some(change) = s.memory.changes.get(id) else { continue };
            let words = awui_view::memory_view::memory_change_words(change);
            let mut line = row().key(format!("memory-change-{id}")).w_full().gap(8.0).center_y()
                .child(text(words.clone()).font(theme::small()).color(t.text_2).wrap().grow(1.0).min_w(0.0));
            if change.undone {
                line = line.child(text("Undone".to_string()).font(theme::label()).color(t.muted));
            } else {
                let id = id.clone();
                line = line.child(small_button(s, &format!("memory-undo-{id}"), "Undo", s.memory.busy, move |s: &mut State| undo_change(s, &id)).label(format!("Undo {words}")));
            }
            list = list.child(line);
        }
        list
    }));
    fold
}

pub fn dialog(s: &State, window: (f32, f32)) -> El {
    let width = 980.0;
    let narrow = window.0 < 700.0;
    let list = chapters(s);
    let layout = if narrow {
        if s.memory.selected.is_some() {
            col().key("memory-layout").w_full().gap(10.0).child(reader(s, true)).children(add_form(s))
        } else {
            col().key("memory-layout").w_full().gap(10.0).child(list).children(add_form(s))
        }
    } else {
        let mut columns = row().key("memory-layout").w_full().gap(14.0).items_start();
        columns = columns.child(col().key("memory-index-column").w(260.0).min_w(0.0).child(list));
        let mut right = col().key("memory-reader-column").grow(1.0).min_w(0.0).gap(10.0).child(reader(s, false));
        if let Some(form) = add_form(s) { right = right.child(form); }
        columns = columns.child(right);
        columns
    };
    let body = col().key("memory-body").w_full().px(18.0).pt(12.0).pb(18.0).gap(10.0).child(toolbar(s)).child(layout).child(changes_fold(s));
    crate::dialog::shell(s, "memory", "Memory", width, window, |s: &mut State| s.memory.open = false, body)
}

/// The shared book's note under the Settings section's name (`MemorySettings.tsx`).
pub const SETTINGS_NOTE: &str = "The shared Markdown book: facts about you and your projects, kept on this machine. Turning it on enables keyword recall and the Memory screen. Web search and automatic capture are set in config.yml.";

/// Settings → Memory: the web's five rows word for word, over the draft and the status read.
pub fn settings_rows(s: &State) -> Vec<crate::settings_ui::SettingRow> {
    use crate::settings_ui::{draft_switch, setting_row, stack_row, toggle_row};
    let t = &s.theme;
    let Some(draft) = s.settings.draft.as_ref() else { return Vec::new() };
    let values = &draft.values;
    let view = draft.view();
    let editable = view.editable && view.writable;
    let enabled = values.memory_enabled;
    let desc = if enabled { "On: awui reads and recalls this book. The first note creates its folders." } else { "Off: no book is read or created. Saving is required after changing this." };
    let width = if crate::settings_ui::phone_rows() { crate::settings_ui::narrow_control_width() } else { 360.0 };
    let dir = TextInput::new(&s.settings.fields.memory_dir).label("Memory book folder".to_string()).placeholder("~/.pi/agent/book".to_string()).width(Some(width))
        .read_only(!editable).on_edit(|s: &mut State| &mut s.settings.fields.memory_dir).on_change(|s: &mut State, _tx: &mut rune::Tx| crate::settings_ui::sync(s))
        .build(&s.kit).key("field-memory-dir").opacity(if editable { 1.0 } else { 0.55 });
    let status = s.memory.status.as_ref();
    let open_enabled = editable && status.is_some_and(|status| status.enabled);
    let open = crate::ui::small_action(t, "memory-open", "Open memory", crate::ui::SmallTone::Neutral, open_enabled, None)
        .on_press(|s: &mut State| { s.settings.open = false; crate::memory_ui::open(s); });
    let open = if open_enabled { open } else { open };
    let path = status.map(|status| if status.path.is_empty() { "Not active".to_string() } else { status.path.clone() }).unwrap_or_else(|| "Not active".into());
    let stored = match status {
        Some(status) => format!("{} · {} · {}", count_words(status.chapters as usize, "chapter"), count_words(status.notes as usize, "note"), count_words(status.appendices as usize, "appendix")),
        None => "Loading…".into(),
    };
    let stored_desc = s.memory.status_error.clone().unwrap_or_else(|| "Chapter and bullet counts from the book, not a second database.".into());
    let stored_desc = stored_desc.as_str();
    vec![
        toggle_row(t, "memory-enabled".into(), "Use shared memory", desc, draft_switch(s, enabled, "Use shared memory", |d, on| d.values.memory_enabled = on), false),
        stack_row(t, "memory-dir".into(), "Book folder", "Optional. Empty uses PI_MEMORY_DIR, then pi-book.json, then ~/.pi/agent/book. Changing it needs a Save.", dir, false),
        setting_row(t, "memory-open".into(), "Browse the book", "Chapters and appendices with search, editing, and reversible deletes.", open, false),
        stack_row(t, "memory-status-path".into(), "Resolved path", "The folder the server reads now. Empty while memory is off.", text(path).font(theme::mono_small()).color(t.text_2).wrap(), false),
        setting_row(t, "memory-status-counts".into(), "Stored", stored_desc, text(stored).font(theme::small()).color(t.text_2), true),
    ]
}

/// The sample book the `memory*` scenes draw (never a server read): You and one long project.
pub fn scene_list() -> MemoryList {
    use awui_client::{MemoryAppendixRow, MemoryChapterRow, MemoryHitRow};
    MemoryList {
        chapters: vec![
            MemoryChapterRow { rel: "user/preferences.md".into(), scope: "user".into(), chapter: "preferences".into(), title: "Preferences".into(), summary: "How you work".into(), sections: vec!["Style".into(), "Environment".into()], notes: 2, ..Default::default() },
            MemoryChapterRow { rel: "projects/github-com-drishal-awui/decisions.md".into(), scope: "project".into(), project: Some("github-com-drishal-awui".into()), chapter: "decisions".into(), title: "Decisions".into(), summary: "Choices the owner made".into(), sections: vec!["UI".into()], notes: 2, ..Default::default() },
            MemoryChapterRow { rel: "projects/github-com-drishal-awui/gotchas.md".into(), scope: "project".into(), project: Some("github-com-drishal-awui".into()), chapter: "gotchas".into(), title: "Gotchas".into(), summary: "Things that cost hours".into(), sections: vec!["Rune".into()], notes: 1, ..Default::default() },
        ],
        appendices: vec![MemoryAppendixRow { rel: "user/appendix/ui-proof.md".into(), scope: "user".into(), summary: "Memory screen proof".into(), date: "2026-12-25".into(), ..Default::default() }],
        hits: Some(vec![
            MemoryHitRow { rel: "user/preferences.md".into(), section: "Style".into(), text: "- 2026-12-24 · Be concise, one idea per sentence".into(), score: 4.0 },
            MemoryHitRow { rel: "user/preferences.md".into(), section: "Environment".into(), text: "- NixOS with devenv; shell tools are in the system configuration".into(), score: 2.0 },
        ]),
    }
}

/// The sample chapter text: three sections, one long note that wraps past the reader's width.
pub fn scene_text() -> String {
    "# Preferences\n\n## Style\n- 2026-12-24 · Be concise, one idea per sentence\n- Name the neighbour screen and the components reused; tokens only, no raw colour or one-off radius, and pictures in dark and light, opened before calling the work done.\n- Nothing sits on a card's edge: every child is inset by the same 12 px as its header row.\n\n## Environment\n- NixOS with devenv; shell tools are in the system configuration\n- Tests never touch the real home folder\n\n## Working agreements\n- The owner opens the pictures.\n".into()
}

/// A scene (`memory`, `memory-light`, `memory-search`, `memory-edit`, `memory-add`, `memory-narrow`):
/// the sample book with the state each picture shows. `narrow` is the phone width flag the caller passes.
pub fn scene(s: &mut State, light: bool, kind: &str) {
    s.load_fixture("showcase");
    if light { s.set_scheme(true); } else { s.set_scheme(false); }
    s.prefs = crate::prefs::Prefs::memory();
    s.memory.open = true;
    s.memory.project = if kind == "memory-empty" { String::new() } else { "github-com-drishal-awui".into() };
    s.memory.scope = MemoryViewScope::All;
    s.memory.list = Some(scene_list());
    s.memory.loading = false;
    s.memory.error = None;
    s.memory.status_read = true;
    s.memory.status = Some(MemoryStatus { enabled: true, path: "/home/drishal/.pi/agent/book".into(), chapters: 3, notes: 5, appendices: 1, ..Default::default() });
    s.memory.changes_order = vec!["c1".into()];
    let mut change = MemoryChangeView { id: "c1".into(), at: 1.0, kind: "edit".into(), rel: "user/preferences.md".into(), note: "Added: The owner opens the pictures.".into(), undone: false };
    if kind == "memory-empty" {
        s.memory.list = Some(MemoryList::default());
        s.memory.changes_order.clear();
        s.memory.changes.clear();
        return;
    }
    if kind == "memory-edit" || kind == "memory-add" {
        change.undone = false;
    }
    s.memory.changes.insert("c1".into(), change);
    if kind == "memory-search" {
        s.memory.query = TextEdit::new("concise");
    } else if kind == "memory-empty" {
        s.memory.query = TextEdit::new("zzzz");
    }
    if kind != "memory-search" {
        s.memory.selected = Some("user/preferences.md".into());
        s.memory.selected_title = "Preferences".into();
        s.memory.document = Some(MemoryChapterText { rel: "user/preferences.md".into(), text: scene_text(), hash: String::new() });
        s.memory.sections = memory_sections(&scene_text());
        s.memory.open_sections.insert("Style".into());
        s.memory.open_sections.insert("Environment".into());
        s.memory.open_sections.insert("Working agreements".into());
    }
    if kind == "memory-edit" {
        let old = "2026-12-24 · Be concise, one idea per sentence";
        let mut edit = EditState { rel: "user/preferences.md".into(), section: "Style".into(), old: old.into(), text: TextEdit::new(old), error: None };
        edit.text.focused = true;
        s.memory.editing = Some(edit);
    }
    if kind == "memory-add" {
        s.memory.adding = Some(AddState { scope: "project".into(), project: "github-com-drishal-awui".into(), chapter: TextEdit::new("notes"), section: TextEdit::new("Notes"), text: TextEdit::new("A useful fact, not a credential"), error: None });
    }
    if !s.is_open("memory-group-you") { s.toggle("memory-group-you"); }
    if !s.is_open("memory-group-project-github-com-drishal-awui") { s.toggle("memory-group-project-github-com-drishal-awui"); }
}

/// The Settings section's scene: the memory sample draft and its live status.
pub fn scene_settings(s: &mut State, light: bool) {
    s.load_fixture("showcase");
    if light { s.set_scheme(true); } else { s.set_scheme(false); }
    s.prefs = crate::prefs::Prefs::memory();
    s.settings.open = true;
    s.settings.section = crate::settings_ui::section_at("memory");
    s.settings.draft = Some(crate::settings_ui::sample_draft());
    if let Some(draft) = s.settings.draft.as_mut() {
        draft.values.memory_enabled = true;
        draft.values.memory_dir = "/home/drishal/.pi/agent/book".into();
    }
    s.settings.reseed();
    s.memory.status_read = true;
    s.memory.status = Some(MemoryStatus { enabled: true, path: "/home/drishal/.pi/agent/book".into(), chapters: 3, notes: 5, appendices: 1, ..Default::default() });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scopes_round_trip() {
        for (index, scope) in [MemoryViewScope::All, MemoryViewScope::User, MemoryViewScope::Project, MemoryViewScope::Appendices].into_iter().enumerate() {
            assert_eq!(scope_of(index), scope);
            assert_eq!(scope_index(scope), index);
        }
    }
}
