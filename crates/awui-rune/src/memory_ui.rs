//! Rune's Memory screen (`MemoryDialog.tsx`): the shared Markdown book as chapters under You
//! and each project, with server search, in-place edits and reversible deletes. Reads and writes go
//! through one channel kept in the state: each reply carries its serial, so an older answer never
//! replaces a newer one. The web is the reference; this file draws the same rows and words.

use std::sync::mpsc::{Receiver, Sender};
use awui_client::{MemoryChapterRow, MemoryChapterText, MemoryChangeView, MemoryList};
use rune::{Color, El, TextEdit, col, el, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, TextInput};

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
    pub editing: Option<EditState>,
    pub adding: Option<AddState>,
    pub changes: std::collections::BTreeMap<String, MemoryChangeView>,
    pub changes_order: Vec<String>,
    pub changes_open: bool,
    pub busy: bool,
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
        Self { open: false, project: String::new(), scope: MemoryViewScope::All, query: TextEdit::default(), list: None, all_chapters: Vec::new(), loading: false, error: None, selected: None, selected_title: String::new(), document: None, document_error: None, sections: Vec::new(), open_sections: Default::default(), editing: None, adding: None, changes: Default::default(), changes_order: Vec::new(), changes_open: false, busy: false, read_serial: 0, answered_read: 0, chapter_serial: 0, answered_chapter: 0, search_at: 0.0, in_flight: 0, tx: None, rx: None }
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
    s.memory.chapter_serial = s.memory.chapter_serial.wrapping_add(1);
    let serial = s.memory.chapter_serial;
    spawn(s, move |client| Reply::Chapter { serial, rel: rel.clone(), result: then(client, |c| c.memory_chapter(&rel)) });
    if let Some(section) = section { s.memory.open_sections.insert(section); }
}

/// The request's pause (the web's 220 ms debounce for a real search, none for a cleared field).
pub fn edit_query(s: &mut State) {
    s.memory.search_at = s.now + if s.memory.query.text.trim().chars().count() >= 2 { 0.220 } else { 0.0 };
}

pub fn apply(s: &mut State, reply: Reply) {
    match reply {
        Reply::Status(Ok(status)) => { s.memory_enabled = status.enabled; }
        Reply::Status(Err(_)) => {}
        Reply::Project(Ok(found)) => { s.memory.project = found.project; refresh(s); }
        Reply::Project(Err(_)) => {}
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
                        let headings: Vec<String> = memory_sections(&doc.text).into_iter().map(|s| s.heading).collect();
                        s.memory.sections = memory_sections(&doc.text);
                        s.memory.open_sections.retain(|heading| headings.contains(heading));
                        if let Some(first) = headings.first() { s.memory.open_sections.insert(first.clone()); }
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
                    let undo = answer.undo.clone();
                    let rel = answer.rel.clone();
                    if let Some(change) = undo {
                        s.toasts.push_with_action(&format!("memory-{}", change.id), "Memory note changed.", "Undo", s.now, move |s: &mut State| {
                            undo_change(s, &change.id);
                        });
                    }
                    if s.memory.selected.as_deref() == Some(rel.as_str()) { open_chapter(s, rel.clone(), s.memory.selected_title.clone(), None); }
                    refresh(s);
                    refresh_changes(s);
                }
                Ok(answer) => {
                    s.memory.busy = false;
                    s.memory.error = Some(answer.note.clone());
                    if let Some(edit) = &mut s.memory.editing {
                        if edit.rel == answer.rel { edit.error = Some(answer.note); }
                    } else if let Some(adding) = &mut s.memory.adding {
                        adding.error = Some(answer.note);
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
    spawn(s, move |client| Reply::Note(then(client, |c| c.memory_note(&body))));
}

pub fn delete_note(s: &mut State, old: String) {
    let Some(document) = &s.memory.document else { return };
    let rel = document.rel.clone();
    let body = serde_json::json!({"op":"delete","rel":rel,"old":old});
    s.memory.busy = true;
    spawn(s, move |client| Reply::Note(then(client, |c| c.memory_note(&body))));
}

pub fn add_note(s: &mut State) {
    let Some(adding) = &s.memory.adding else { return };
    let mut body = serde_json::json!({"op":"add","scope":adding.scope,"chapter":adding.chapter.text.trim(),"section":adding.section.text.trim(),"text":adding.text.text.trim()});
    if adding.scope == "project" { body["project"] = serde_json::json!(adding.project); }
    s.memory.busy = true;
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
    row().key("memory-toolbar").w_full().gap(8.0).center_y().child(scope).child(search_row).child(add)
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
                let text = format!("- {note}");
                rows = rows.child(row().key(format!("memory-note-{index}-{row_index}")).w_full().gap(8.0).items_start()
                    .child(col().w_full().grow(1.0).min_w(0.0).child(markdown(s, format!("memory-note-md-{index}-{row_index}"), &text))));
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

pub fn dialog(s: &State, window: (f32, f32)) -> El {
    let width = 980.0;
    let narrow = window.0 < 700.0;
    let list = chapters(s);
    let layout = if narrow {
        if s.memory.selected.is_some() { reader(s, true) } else { col().key("memory-layout").w_full().child(list) }
    } else {
        let selected = s.memory.selected.is_some();
        let mut columns = row().key("memory-layout").w_full().gap(14.0).items_start();
        if !selected || !narrow { columns = columns.child(col().key("memory-index-column").w(260.0).min_w(0.0).child(list)); }
        columns = columns.child(reader(s, false));
        columns
    };
    let body = col().key("memory-body").w_full().px(18.0).pt(12.0).pb(18.0).gap(10.0).child(toolbar(s)).child(layout);
    crate::dialog::shell(s, "memory", "Memory", width, window, |s: &mut State| s.memory.open = false, body)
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
