//! Reading a project document beside the chat (`DocumentReader.tsx`, `document-reader.ts`):
//! Markdown rendered, a source-derived outline, the document search, copy, Mention, and a source
//! fallback. The view model is `awui_view::document_reader`; the server stays the path gate.
//! The pane rides the shared document slot, so the pane resizer and its entrance motion are the
//! sibling panes'.

use rune::{Color, El, ScrollSpec, TextEdit, col, el, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, TextInput};

use crate::theme;
use crate::ui::{icon, icon_button, icons};
use crate::{FileOpen, State};


/// Choose an outline from the measured heading nearest above the reader's start, not a click history.
fn active_heading(doc: &DocumentState) -> Option<usize> {
    let count = doc.headings().len();
    if count == 0 { return None; }
    let mark = rune::memo::window_layout("document-content-scroll").map_or(0.0, |r| r[1]) + 4.0;
    // Only the side of the mark each heading is on: its exact place moves every frame of a scroll, and each move would rebuild the window.
    let below = |segment| rune::memo::window_layout_in_with("document-content-scroll", &format!("document-seg-{segment}"), move |r| r[1] > mark).unwrap_or(true);
    Some(awui_view::document_reader::active_heading(count, (0..count).map(|segment| if below(segment) { f32::MAX } else { f32::MIN }), mark))
}

pub struct DocumentState {
    pub query: TextEdit,
    pub matches: Vec<String>,
    pub searching: bool,
    pub selected: usize,
    pub source: bool,
    pub path: Option<String>,
    pub view: Option<awui_client::FileView>,
    pub error: Option<String>,
    /// An outline press's pending scroll, taken by the next poll (event-handler `Tx` scrolls do
    /// not land; the poll's do, as `scene_scroll` proves).
    pending_jump: Option<String>,
    /// The heading leading the current reading position.
    pub outline_chosen: Option<usize>,
    /// The workspace the reader opened in; a chat from another project closes it (the web's key).
    pub workspace: String,
    seq: u64,
    due: Option<f64>,
    requested: String,
    rx: Option<std::sync::mpsc::Receiver<(u64, String, Result<Vec<String>, String>)>>,
    file_seq: u64,
    file_rx: Option<std::sync::mpsc::Receiver<(u64, Result<awui_client::FileView, String>)>>,
}

impl DocumentState {
    pub fn new(path: Option<String>, workspace: String) -> DocumentState {
        let mut query = TextEdit::new("");
        query.focused = true;
        DocumentState {
            query,
            matches: Vec::new(),
            searching: false,
            selected: 0,
            source: false,
            path,
            view: None,
            error: None,
            pending_jump: None,
            outline_chosen: None,
            workspace,
            seq: 0,
            due: Some(0.0),
            requested: String::new(),
            rx: None,
            file_seq: 0,
            file_rx: None,
        }
    }

    pub fn headings(&self) -> Vec<awui_view::document_reader::DocumentHeading> {
        let is_markdown = self.path.as_deref().is_some_and(|path| awui_view::document_reader::document_kind(path).is_some_and(|kind| kind.format == awui_view::document_reader::DocumentFormat::Markdown));
        if !is_markdown || self.source {
            return Vec::new();
        }
        match &self.view {
            Some(view) if !view.binary => awui_view::document_reader::document_headings(view.text.as_deref().unwrap_or("")),
            _ => Vec::new(),
        }
    }
}

fn doc(s: &State) -> &DocumentState {
    match &s.file_open {
        Some(FileOpen::Document(doc)) => doc,
        _ => panic!("the document reader is mounted"),
    }
}
fn doc_mut(s: &mut State) -> &mut DocumentState {
    match &mut s.file_open {
        Some(FileOpen::Document(doc)) => doc,
        _ => panic!("the document reader is mounted"),
    }
}

/// Start the confined read for the chosen path. No server (a fixture) leaves the view to the scene.
pub fn fetch_file(s: &mut State) {
    let (Some(path), Some((client, workspace))) = (doc(s).path.clone(), s.session.as_ref().and_then(|session| session.file_client())) else { return };
    let doc_mut = doc_mut(s);
    doc_mut.file_seq = doc_mut.file_seq.wrapping_add(1);
    let seq = doc_mut.file_seq;
    let (worker, rx) = std::sync::mpsc::channel();
    doc_mut.file_rx = Some(rx);
    std::thread::spawn(move || {
        let result = client.project_file_view(&workspace, &path).map_err(|error| error.to_string());
        let _ = worker.send((seq, result));
    });
}

/// Pick a document: the web's `select` clears the search and its source choice.
pub fn select(s: &mut State, path: &str) {
    let doc_mut = doc_mut(s);
    doc_mut.path = Some(path.to_string());
    doc_mut.query = TextEdit::new("");
    doc_mut.matches.clear();
    doc_mut.selected = 0;
    doc_mut.source = false;
    doc_mut.error = None;
    doc_mut.view = None;
    doc_mut.due = None;
    doc_mut.requested.clear();
    doc_mut.seq = doc_mut.seq.wrapping_add(1);
    doc_mut.rx = None;
    doc_mut.file_rx = None;
    fetch_file(s);
}

fn choose_another(s: &mut State) {
    let doc_mut = doc_mut(s);
    doc_mut.path = None;
    doc_mut.view = None;
    doc_mut.error = None;
    doc_mut.source = false;
}

/// A search edit: debounce the listing read by 90 ms; clearing the word clears the document.
fn edit(s: &mut State) {
    let query = doc(s).query.text.trim().to_string();
    let now = s.now;
    let doc_mut = doc_mut(s);
    doc_mut.selected = 0;
    doc_mut.seq = doc_mut.seq.wrapping_add(1);
    doc_mut.rx = None;
    doc_mut.requested.clear();
    if query.is_empty() {
        doc_mut.path = None;
        doc_mut.view = None;
        doc_mut.error = None;
        doc_mut.matches.clear();
        doc_mut.searching = false;
        doc_mut.due = None;
    } else {
        doc_mut.due = Some(now + 0.09);
    }
}

fn visible(s: &State) -> Vec<String> {
    doc(s).matches.iter().take(12).cloned().collect()
}

/// Keys in the search field: arrows step, Enter opens, Escape is swallowed while a word or its
/// matches stand (the section takes it only on an empty word, closing the reader).
fn search_key(s: &mut State, key: &rune::KeyEvent, _tx: &mut rune::Tx) -> bool {
    let shown = visible(s);
    match key.key {
        rune::Key::Escape => {
            if shown.is_empty() && doc(s).query.text.trim().is_empty() {
                s.close_file();
            }
            true
        }
        rune::Key::Down | rune::Key::Up => {
            if shown.is_empty() {
                return false;
            }
            let step: i64 = if key.key == rune::Key::Down { 1 } else { -1 };
            let last = shown.len() as i64 - 1;
            doc_mut(s).selected = (doc(s).selected as i64 + step).clamp(0, last).max(0) as usize;
            true
        }
        rune::Key::Enter => {
            if let Some(path) = shown.get(doc(s).selected).cloned() {
                select(s, &path);
                true
            } else {
                false
            }
        }
        _ => false,
    }
}

/// Jump the content to an outline heading's segment (the web's `scrollToHeading` by ordinal).
/// A heading on the first line shares segment 0 with the (empty) prefix, so the segment is found
/// by the heading's own start line, not by ordinal arithmetic.
fn jump(s: &mut State, ordinal: usize, tx: &mut rune::Tx) {
    let headings = doc(s).headings();
    let Some(heading) = headings.get(ordinal) else { return };
    let mut starts: Vec<usize> = vec![0];
    for heading in &headings {
        starts.push(heading.line - 1);
    }
    starts.dedup();
    let _ = tx;
    doc_mut(s).outline_chosen = Some(ordinal);
    if let Some(seg) = starts.iter().position(|start| *start == heading.line - 1) {
        doc_mut(s).pending_jump = Some(format!("document-seg-{seg}"));
    }
}

/// Fold the listing and read workers into state; start a due listing read.
pub fn poll(s: &mut State, tx: &mut rune::Tx) -> bool {
    // A chat from another project closes the reader (the web keys it by workspace).
    if let Some((_, workspace)) = s.session.as_ref().and_then(|session| session.file_client()) {
        if matches!(s.file_open, Some(FileOpen::Document(_))) && !doc(s).workspace.is_empty() && doc(s).workspace != workspace {
            s.close_file();
            return true;
        }
    }
    if !matches!(s.file_open, Some(FileOpen::Document(_))) {
        return false;
    }
    let mut changed = false;
    if let Some(target) = doc_mut(s).pending_jump.take() {
        // Centre the segment (the kit's reveal; the web aligns to the top). The layout memo is
        // empty at poll time, so an offset computed from rects cannot be had here.
        if s.reduced {
            tx.scroll_center_in_instant("document-content-scroll", target);
        } else {
            tx.scroll_center_in("document-content-scroll", target);
        }
        changed = true;
    }
    if let Some(rx) = &doc(s).rx {
        match rx.try_recv() {
            Ok((seq, query, result)) => {
                let current = doc(s).seq == seq;
                let d = doc_mut(s);
                d.rx = None;
                if current {
                    d.searching = false;
                    d.matches = match result {
                        Ok(files) => awui_view::document_reader::document_matches(&files, &query),
                        Err(_) => Vec::new(),
                    };
                    d.selected = 0;
                    changed = true;
                }
            }
            Err(_) => tx.wake_after(std::time::Duration::from_millis(16)),
        }
    }
    if let Some(rx) = &doc(s).file_rx {
        match rx.try_recv() {
            Ok((seq, result)) if seq == doc(s).file_seq => {
                let d = doc_mut(s);
                d.file_rx = None;
                match result {
                    Ok(view) => { d.view = Some(view); d.error = None; }
                    Err(error) => { d.view = None; d.error = Some(error); }
                }
                changed = true;
            }
            Ok(_) => {
                doc_mut(s).file_rx = None;
            }
            Err(_) => tx.wake_after(std::time::Duration::from_millis(16)),
        }
    }
    if doc(s).rx.is_none() {
        if let Some(due) = doc(s).due {
            if s.now >= due {
                let d = doc_mut(s);
                d.due = None;
                let query = d.query.text.trim().to_string();
                if query != d.requested || d.matches.is_empty() && d.requested.is_empty() {
                    d.requested = query.clone();
                    d.searching = true;
                    d.seq = d.seq.wrapping_add(1);
                    let seq = d.seq;
                    if let Some((client, workspace)) = s.session.as_ref().and_then(|session| session.file_client()) {
                        let (worker, rx) = std::sync::mpsc::channel();
                        doc_mut(s).rx = Some(rx);
                        std::thread::spawn(move || {
                            let result = client.project_file_list(&workspace, &query).map(|list| list.files).map_err(|error| error.to_string());
                            let _ = worker.send((seq, query, result));
                        });
                        tx.wake_after(std::time::Duration::from_millis(16));
                    } else if let Some(files) = s.project_files.clone() {
                        let d = doc_mut(s);
                        d.searching = false;
                        d.matches = awui_view::document_reader::document_matches(&files, &query);
                        d.selected = 0;
                        changed = true;
                    } else {
                        doc_mut(s).searching = false;
                    }
                }
            } else {
                tx.wake_after(std::time::Duration::from_millis(16));
            }
        }
    }
    changed
}

fn seg_button(t: &crate::theme::Theme, key: &str, label: &str, selected: bool, set_source: bool) -> El {
    let mut button = row().key(key).role("button").label(label).focusable(true).checked(selected)
        .h(28.0).px(7.0).radius(14.0).center_y()
        .fill(if selected { t.surface } else { Color::TRANSPARENT })
        .hover(if selected { t.surface } else { t.hover() })
        .on_press(move |s: &mut State| doc_mut(s).source = set_source)
        .child(text(label).font(rune::TextStyle::new(12.0, 600.0).lh(16.0)).color(if selected { t.text } else { t.muted }));
    if selected { button = button.shadow(1.0, 2.0, Color::p3(0.0, 0.0, 0.0).alpha(0.18)); }
    button
}

fn table_view(s: &State, view: &awui_client::FileView) -> El {
    let t = &s.theme;
    let source_text = view.text.as_deref().unwrap_or("");
    let separator = if view.path.ends_with(".tsv") { '\t' } else { ',' };
    let rows: Vec<Vec<String>> = source_text.trim_end_matches('\n').split('\n').take(100).map(|row| row.split(separator).map(str::to_string).collect()).collect();
    let columns = rows.iter().map(|row| row.len()).max().unwrap_or(0).min(24);
    let bounded = rows.len() == 100 || rows.iter().any(|row| row.len() >= 24);
    let mut table = col().key("document-table").w_full().gap(2.0);
    for (i, row_cells) in rows.iter().enumerate() {
        let mut line = row().key(format!("document-table-row-{i}")).w_full().gap(8.0).items_start();
        for cell in row_cells.iter().take(columns) {
            line = line.child(text(cell.clone()).font(theme::mono_small_plain()).color(t.text_2).wrap().grow(1.0).min_w(0.0));
        }
        if i == 0 {
            line = line.fill(t.surface_2).radius(8.0).px(6.0).py(4.0);
        }
        table = table.child(line);
    }
    if bounded {
        table = table.child(text("Showing the first 100 rows and 24 columns as a plain delimited table. Quoted delimiters are left as-is.").key("document-bounded-note").font(theme::small()).color(t.warn).wrap().pt(8.0));
    }
    table
}

fn source_view(s: &State, view: &awui_client::FileView) -> El {
    let t = &s.theme;
    let source = view.text.as_deref().unwrap_or("");
    col().key("document-source").w_full().gap(1.0).children(source.split('\n').enumerate().map(|(i, line)| {
        text(if line.is_empty() { " " } else { line }).key(format!("document-source-line-{i}")).font(theme::mono_small_plain()).color(t.text_2).wrap()
    }).collect::<Vec<_>>())
}

/// The Markdown body as segments split at its headings, so an outline press has a direct-child
/// box of the scroller to scroll to (the web's `scrollToHeading` by ordinal).
fn markdown_segments(s: &State, view: &awui_client::FileView) -> Vec<El> {
    let source = view.text.as_deref().unwrap_or("");
    let headings = awui_view::document_reader::document_headings(source);
    let mut starts: Vec<usize> = vec![0];
    for heading in &headings {
        starts.push(heading.line - 1);
    }
    starts.dedup();
    let lines: Vec<&str> = source.split('\n').collect();
    // A heading opens most segments: it takes the web's top margin (`.md h1-h4` 1.1em, h2 24px
    // at the reader's 14px), except the document's first block, whose margin the web zeroes.
    let level_at = |start: usize| headings.iter().find(|h| h.line - 1 == start).map(|h| h.level);
    let mut segments = Vec::new();
    for (seg, start) in starts.iter().enumerate() {
        let end = starts.get(seg + 1).copied().unwrap_or(lines.len());
        let segment = lines[*start..end.max(*start)].join("\n");
        if segment.trim().is_empty() && seg > 0 { continue; }
        let margin = if seg == 0 { 0.0 } else if level_at(*start) == Some(2) { 24.0 } else if level_at(*start).is_some() { 16.0 } else { 10.0 };
        segments.push(col().key(format!("document-seg-{seg}")).w_full().mt(margin)
            .child(crate::ui::markdown_part(s, 2048, seg, &segment, false, None)));
    }
    segments
}

/// The reader pane in the shared document slot.
pub fn panel(s: &State, width: f32) -> El {
    let t = &s.theme;
    let doc = doc(s);
    let path = doc.path.clone();
    let kind = path.as_deref().and_then(awui_view::document_reader::document_kind);
    let view = doc.view.clone();
    let text_len = view.as_ref().and_then(|view| view.text.as_ref()).map_or(0, String::len);
    let showing_source = doc.source || kind.as_ref().is_none_or(|kind| kind.format != awui_view::document_reader::DocumentFormat::Markdown && kind.format != awui_view::document_reader::DocumentFormat::Table);
    let headings = if !showing_source { doc.headings() } else { Vec::new() };

    let head = row().key("document-head").w_full().h(crate::open_chats_ui::first_row_h(s)).px(12.0).gap(8.0).center_y()
        .child(icon("document-mark", icons::FILE, 16.0, t.muted))
        .child(text(path.clone().unwrap_or_else(|| "Read a document".into())).key("document-title").font(theme::body()).color(t.text).truncate().grow(1.0).min_w(0.0))
        .child(icon_button("document-close", icons::X, "Close document", t.muted, t).on_press(|s: &mut State| s.close_file()));

    let field = TextInput::new(&doc.query).label("Search project documents").plain().width(None).height(34.0)
        .text_style(rune::TextStyle::new(13.0, 400.0).lh(18.0))
        .placeholder("README.md, docs/api…")
        .leading(el().child(icon("document-search-mark", icons::SEARCH, 14.0, t.muted)))
        .on_edit(|s: &mut State| &mut doc_mut(s).query)
        .on_change(|s: &mut State, _tx: &mut rune::Tx| edit(s))
        .on_key(|s: &mut State, key: &rune::KeyEvent, tx: &mut rune::Tx| search_key(s, key, tx))
        .build(&s.kit)
        .key("document-search-input");
    let search_box = row().key("document-search").w_full().h(36.0).radius(8.0).border(1.0, t.hairline()).fill(t.bg).px(10.0)
        .child(el().grow(1.0).min_w(0.0).child(field));

    let mut body = col().key("document-reader").w(width).h_full().min_w(0.0)
        .on_escape(|s: &mut State, _tx: &mut rune::Tx| s.close_file())
        .child(head)
        .child(crate::ui::hairline(t))
        .child(col().key("document-search-wrap").w_full().px(12.0).pt(12.0).pb(7.0).gap(7.0).child(search_box)
            .child(text("Markdown · Text · JSON · CSV · TSV").key("document-filters").font(theme::label()).color(t.muted).pl(2.0)));

    let shown = visible(s);
    if !shown.is_empty() {
        let mut results = col().key("document-search-results").role("listbox").label("Matching project documents").w_full().max_h(420.0).scroll(ScrollSpec { stick_bottom: false }).radius(10.0).border(1.0, t.hairline()).fill(t.bg).padding(4.0).gap(1.0);
        for (i, matched) in shown.iter().enumerate() {
            let picked = matched.clone();
            let active = i == doc.selected;
            results = results.child(row().key(format!("document-match-{i}")).w_full().min_h(32.0).px(8.0).py(6.0).gap(8.0).radius(8.0).center_y()
                .role("option").label(format!("Open {matched}")).a11y_selected(active).focusable(false)
                .fill(if active { t.accent.alpha(0.14) } else { Color::TRANSPARENT }).hover(t.hover())
                .on_hover_change(move |s: &mut State, inside: bool, _tx: &mut rune::Tx| { if inside { doc_mut(s).selected = i; } })
                .on_press(move |s: &mut State| select(s, &picked))
                .child(icon("document-match-mark", icons::FILE, 13.0, if active { t.accent } else { t.muted }))
                .child(text(matched.clone()).font(theme::small()).color(t.text_2).wrap().grow(1.0).min_w(0.0)));
        }
        body = body.child(col().key("document-results-wrap").w_full().px(12.0).pb(8.0).child(results));
    }

    if path.is_none() && doc.error.is_none() {
        let mut empty = col().key("document-empty").w_full().px(26.0).py(22.0).gap(12.0)
            .child(text("Choose an indexed Markdown, text, JSON, CSV, or TSV file to read beside this conversation.").font(theme::small()).color(t.text_2).wrap())
            .child(text("Only the project’s own listed files are available. Source stays read-only; Mention adds the file path to your draft.").font(theme::small()).color(t.muted).wrap());
        let hint = if doc.searching {
            "Finding files…".to_string()
        } else if !doc.query.text.trim().is_empty() && doc.matches.is_empty() {
            format!("No supported listed documents match “{}”. Try a Markdown or text path.", doc.query.text.trim())
        } else {
            "Try “README”, “docs/”, “package.json”, or “data.csv”.".to_string()
        };
        empty = empty.child(text(hint).key("document-hint").font(theme::small()).color(t.muted).wrap());
        body = body.child(empty);
    }

    if let (Some(p), Some(view)) = (&path, &view) {
        if doc.error.is_none() {
            let mut meta = row().key("document-meta").w_full().px(14.0).pb(10.0).gap(5.0).center_y().flex_wrap()
                .child(text(format!("{} {}", kind.as_ref().map_or("Unsupported", |kind| kind.kind.as_str()), awui_view::document_reader::format_byte_count(view.size as f64))).key("document-meta-kind").font(theme::label()).color(t.muted));
            if view.truncated {
                meta = meta.child(text(format!("First {}", awui_view::document_reader::format_byte_count(text_len as f64))).key("document-meta-first").font(theme::label()).color(t.muted));
            }
            if kind.as_ref().is_some_and(|kind| kind.format == awui_view::document_reader::DocumentFormat::Markdown) {
                meta = meta.child(row().key("document-preview-with-icon").h(32.0).center_y().gap(6.0)
                    .child(row().key("document-view-toggle").role("group").label("Document view").h(32.0).padding(1.0).gap(1.0).radius(16.0).fill(t.hover())
                        .child(seg_button(t, "document-preview-toggle", "Preview", !showing_source, false))
                        .child(seg_button(t, "document-source-toggle", "Source", showing_source, true))));
            }
            // Web keeps Copy path on the metadata row and Mention as a quiet button on its own.
            let copy_shown = s.copy_button_label("document-copy-path", "Copy path", "Copied");
            let copy_path = p.clone();
            let copy = row().key("text-document-copy-path").role("button").label(copy_shown.clone()).focusable(true).h(28.0).px(10.0).radius(8.0).gap(5.0).center_y().hover(t.hover()).motion(theme::SPRING)
                .on_press(move |_s: &mut State, tx: &mut rune::Tx| {
                    let content = copy_path.clone();
                    tx.copy_then(content, move |s: &mut State, result, _tx| s.copy_feedback("document-copy-path".into(), result.is_ok()));
                })
                .help(copy_shown)
                .child(icon("document-toggle-icon", icons::FILE, 13.0, t.muted));
            body = body.child(meta.child(copy));
            let mention_path = p.clone();
            let mention = row().key("document-mention").role("button").label("Mention").focusable(true).h(28.0).px(10.0).radius(8.0).center_y().hover(t.hover()).motion(theme::SPRING)
                .help("Add this document to your message")
                .on_press(move |s: &mut State| s.add_to_draft(&format!("@{mention_path}")))
                .child(text("Mention").font(theme::small()).color(t.text_2));
            let actions = row().key("document-actions").w_full().px(14.0).pb(10.0).gap(5.0).center_y().flex_wrap().child(mention);
            body = body.child(actions).child(el().key("document-meta-rule").w_full().h(1.0).fill(t.hairline()));
        }
    }

    if let Some(error) = &doc.error {
        body = body.child(col().key("document-error").w_full().px(26.0).py(22.0).gap(12.0)
            .child(text(error.clone()).font(theme::small()).color(t.danger).wrap())
            .child(Button::new("Choose another document").variant(ButtonVariant::Outline).control_size(ControlSize::Small).on_press(choose_another).build(&s.kit).key("document-choose-another")));
    } else if let (Some(p), None) = (&path, &view) {
        body = body.child(col().key("document-opening").w_full().px(26.0).py(22.0)
            .child(text(format!("Opening {p}…")).font(theme::small()).color(t.muted)));
    } else if let (Some(_), Some(view)) = (&path, &view) {
        let mut content = col().key("document-content-scroll").w_full().grow(1.0).min_h(0.0).px(26.0).pt(24.0).pb(40.0).scroll(ScrollSpec { stick_bottom: false });
        if view.binary {
            content = content.child(text("Binary files are not shown as text. Open the file in your project editor instead.").key("document-binary").font(theme::small()).color(t.muted).wrap());
        } else if kind.is_none() {
            content = content.child(col().key("document-unsupported").w_full().gap(12.0)
                .child(text("Preview is not supported for this format. Nothing has been modified.").font(theme::small()).color(t.text_2).wrap())
                .child(Button::new("Choose another document").variant(ButtonVariant::Outline).control_size(ControlSize::Small).on_press(choose_another).build(&s.kit).key("document-choose-another-2")));
        } else if !showing_source && kind.as_ref().is_some_and(|kind| kind.format == awui_view::document_reader::DocumentFormat::Markdown) {
            content = content.children(markdown_segments(s, view));
        } else if !showing_source && kind.as_ref().is_some_and(|kind| kind.format == awui_view::document_reader::DocumentFormat::Table) {
            content = content.child(table_view(s, view));
        } else {
            content = content.child(source_view(s, view));
        }
        if view.truncated {
            content = content.child(text("This file is bounded by the server. The end is not included here; open it in your project editor for the full file.").key("document-bounded").font(theme::small()).color(t.warn).wrap().pt(12.0));
        }
        let mut row_body = row().key("document-body").w_full().grow(1.0).min_h(0.0);
        if !headings.is_empty() && width >= 340.0 {
            let mut outline = col().key("document-outline").w(if crate::ui::window_width() < 460.0 { 108.0 } else { 142.0 }).h_full().min_h(0.0).px(12.0).py(18.0).gap(2.0).scroll(ScrollSpec { stick_bottom: false })
                .child(row().key("document-outline-title").gap(5.0).center_y().pb(12.0)
                    .child(icon("document-outline-mark", icons::SIDEBAR, 13.0, t.muted))
                    .child(text("In this document").font(theme::label()).color(t.muted).truncate().grow(1.0).min_w(0.0)));
            for (i, heading) in headings.iter().enumerate() {
                let indent = 7.0 + (heading.level.saturating_sub(1) as f32) * 8.0;
                outline = outline.child(row().key(format!("document-outline-{i}")).w_full().min_h(30.0).pl(indent).pr(7.0).py(5.0).radius(8.0).center_y()
                    .fill(if active_heading(doc) == Some(i) { t.accent.alpha(0.14) } else { Color::TRANSPARENT })
                    .role("button").label(heading.text.clone()).focusable(true).hover(t.hover())
                    .on_press(move |s: &mut State, tx: &mut rune::Tx| jump(s, i, tx))
                    .child(text(heading.text.clone()).font(theme::label()).color(t.muted).truncate()));
            }
            outline = outline.border_sides([0.0, 1.0, 0.0, 0.0], t.hairline());
            row_body = row_body.child(outline).child(content);
        } else {
            row_body = row_body.child(content);
        }
        body = body.child(row_body);
    }

    crate::code_ui::frame_kind(t, "document", body)
}

/// The scene: a Markdown guide open, its outline beside it.
pub fn scene(s: &mut State) {
    scene_path(s, Some("docs/guide.md"));
}

pub fn scene_picker(s: &mut State) {
    scene_path(s, None);
}

fn scene_path(s: &mut State, path: Option<&str>) {
    s.load_fixture("showcase");
    s.open_document(path);
    if let Some(path) = path {
        let text = "# Viewing guide\n\nThe reader opens beside the chat.\n\n## Install\n\nInstall the project, then run the tests.\n\n## Usage\n\nMention a document to bring its path into a message.\n\n### Keyboard\n\nEscape closes the reader.\n";
        if let Some(FileOpen::Document(doc_mut)) = &mut s.file_open {
            doc_mut.view = Some(awui_client::FileView { path: path.into(), size: text.len() as u64, text: Some(text.into()), binary: false, truncated: false, lines: 12 });
            doc_mut.query.focused = false;
        }
    }
}
