//! Source and diff rendering behind one adapter: only this module names OpenCode code-view types.
//! Awui keeps its own requests, model, chrome, icons and design tokens. No OpenCode source is vendored.

use std::rc::Rc;

use rune::{Align, Color, El, ScrollSpec, Side, Span, TextStyle, TextEdit, Transition, col, el, row, text};
use rune_kit::diff::{DiffMode, FileDiff};
use rune_kit::TextInput;

use crate::model::{DiffKind, DiffRow, FileChange};
use crate::theme::{self, Theme, srgb_mix};
use crate::ui::{hairline, icon, icon_button, icons};
use crate::State;

pub(crate) struct FilePane {
    doc: opencode_code_view::CodeDocState,
    path: String,
    view: Option<awui_client::FileView>,
    failed: bool,
}

impl FilePane {
    /// A fixture or demo source: the file view the server would have answered for it.
    pub(crate) fn new(path: impl Into<String>, source: &str) -> FilePane {
        let path = path.into();
        let lines = if source.is_empty() { 0 } else { source.split('\n').count() as u64 - u64::from(source.ends_with('\n')) };
        let view = awui_client::FileView { path: path.clone(), size: source.len() as u64, text: Some(source.to_string()), binary: false, truncated: false, lines };
        FilePane::from_view(view)
    }

    /// The pane while its confined read is still in flight, or an empty "Open a file" browser.
    pub(crate) fn pending(path: impl Into<String>) -> FilePane {
        let path = path.into();
        let doc = opencode_code_view::CodeDocState::new(&path, "");
        FilePane { doc, path, view: None, failed: false }
    }

    pub(crate) fn from_view(view: awui_client::FileView) -> FilePane {
        let source = if view.binary { "" } else { view.text.as_deref().unwrap_or("") };
        let doc = opencode_code_view::CodeDocState::new(&view.path, source);
        let path = view.path.clone();
        FilePane { doc, path, view: Some(view), failed: false }
    }

    pub(crate) fn fail(&mut self, error: String) {
        self.failed = true;
        self.view = None;
        self.doc.set_failed("Could not open this file".to_string(), error);
    }

    pub(crate) fn path(&self) -> &str {
        &self.path
    }

    pub(crate) fn view(&self) -> Option<&awui_client::FileView> {
        self.view.as_ref()
    }

    pub(crate) fn wrap(&self) -> bool { self.doc.wrap() }

    /// Scroll `line` into view inside the code viewer and mark it (its line-number selection).
    pub(crate) fn reveal_line(&mut self, line: u32, tx: &mut rune::Tx) {
        self.doc.scroll_to_line("file-code-scroll", line, true, tx);
    }

    /// The marked line range, ordered: the line-number press or drag on the source.
    pub(crate) fn selection_range(&self) -> Option<(u32, u32)> {
        self.doc.selection().map(|sel| sel.ordered())
    }

    pub(crate) fn set_wrap(&mut self, wrap: bool) { self.doc.set_wrap(wrap); }

    /// Mark a line range in the pane's own record (the web's marked line, set by its number press).
    pub(crate) fn mark_lines(&mut self, start: u32, end: u32) {
        let (start, end) = if start <= end { (start, end) } else { (end, start) };
        self.doc.set_selection(Some(opencode_code_view::FileLineSelection { start, end }));
    }

    pub(crate) fn clear_mark(&mut self) {
        self.doc.set_selection(None);
    }
}

/// The lines this chat's edits added to one file, and its totals (`FileViewer.tsx`'s `addedLines`
/// over `review.ts`'s `collectChanges`: done edit/write calls' diffs, by project-relative path).
pub(crate) struct AddedMarks {
    pub(crate) lines: Vec<u32>,
    pub(crate) added: u64,
    pub(crate) removed: u64,
}

pub(crate) fn added_marks(s: &State, want: &str) -> Option<AddedMarks> {
    if !s.source.is_empty() {
        let mut marks: Option<AddedMarks> = None;
        for turn in s.source.iter() {
            for item in turn.process.iter().chain(turn.work_after.iter()) {
                let awui_view::turns::ChatItem::Tool(tool) = item else { continue };
                if !matches!(tool.category.as_str(), "edit" | "write") || tool.status != "done" {
                    continue;
                }
                let Some(diff) = &tool.diff else { continue };
                let raw = tool.paths.first().map_or(tool.summary.as_str(), String::as_str);
                if awui_view::words::relative_path(raw, &s.workspace_path).as_ref() != want {
                    continue;
                }
                let entry = marks.get_or_insert_with(|| AddedMarks { lines: Vec::new(), added: 0, removed: 0 });
                entry.added += diff.added as u64;
                entry.removed += diff.removed as u64;
                for line in awui_view::diff_words::diff_lines_of(tool).unwrap_or_default() {
                    if line.kind == awui_view::unified_diff::DiffKind::Add {
                        if let Some(n) = line.line {
                            if n > 0 && !entry.lines.contains(&(n as u32)) {
                                entry.lines.push(n as u32);
                            }
                        }
                    }
                }
            }
        }
        if let Some(marks) = &mut marks {
            marks.lines.sort_unstable();
        }
        return marks;
    }
    // A fixture turn's folded rows, in path order as `review_files` reads them.
    for file in review_files(&s.turns) {
        if path(&file.change) == want {
            let mut lines: Vec<u32> = file.diff.iter().filter(|row| row.kind == DiffKind::Add && row.new > 0).map(|row| row.new).collect();
            lines.sort_unstable();
            lines.dedup();
            return Some(AddedMarks { lines, added: file.change.added as u64, removed: file.change.removed as u64 });
        }
    }
    None
}

/// The language the highlighter itself recognizes for a path (`opencode_code_view::lang_for_path`
/// is the one recognition table), mapped to the header's mark and full name. A language outside
/// this short presentation map draws the generic file mark and its extension instead.
fn language_mark(path: &str) -> Option<(&'static str, &'static str)> {
    let language = opencode_code_view::lang_for_path(path)?;
    Some(match language {
        "markdown" | "mdx" => ("MD", "Markdown"),
        "rust" => ("RS", "Rust"),
        "typescript" => ("TS", "TypeScript"),
        "tsx" => ("TS", "TypeScript React"),
        "javascript" => ("JS", "JavaScript"),
        "jsx" => ("JS", "JavaScript React"),
        "python" => ("PY", "Python"),
        "json" | "jsonc" | "jsonl" | "json5" => ("{}", "JSON"),
        "css" | "scss" | "sass" | "less" => ("CSS", "CSS"),
        "zsh" | "bash" | "shell" => ("SH", "Shell"),
        "html" | "angular-html" => ("HTML", "HTML"),
        "go" => ("GO", "Go"),
        "nix" => ("NIX", "Nix"),
        "yaml" | "yml" => ("YAML", "YAML"),
        "c" => ("C", "C"),
        "cpp" | "objective-cpp" => ("C++", "C++"),
        "csharp" => ("C#", "C#"),
        "java" => ("JAVA", "Java"),
        "kotlin" | "kts" => ("KT", "Kotlin"),
        "swift" => ("SWIFT", "Swift"),
        "ruby" => ("RB", "Ruby"),
        "php" => ("PHP", "PHP"),
        "sql" => ("SQL", "SQL"),
        "lua" => ("LUA", "Lua"),
        "zig" => ("ZIG", "Zig"),
        "xml" => ("XML", "XML"),
        "vue" => ("VUE", "Vue"),
        "svelte" => ("SVE", "Svelte"),
        "dart" => ("DART", "Dart"),
        "scala" => ("SC", "Scala"),
        "r" => ("R", "R"),
        "perl" => ("PL", "Perl"),
        "clojure" => ("CLJ", "Clojure"),
        "elixir" => ("EX", "Elixir"),
        "erlang" => ("ERL", "Erlang"),
        "haskell" => ("HS", "Haskell"),
        "ocaml" => ("ML", "OCaml"),
        "lisp" => ("LISP", "Lisp"),
        "scheme" => ("SCM", "Scheme"),
        "makefile" => ("MK", "Makefile"),
        "dockerfile" => ("DK", "Dockerfile"),
        "diff" => ("DIFF", "Diff"),
        "graphql" => ("GQL", "GraphQL"),
        "protobuf" => ("PB", "Protobuf"),
        "powershell" => ("PS", "PowerShell"),
        _ => return None,
    })
}

/// The path's extension with its dot, lowercased, for the file the highlighter does not name by a mark.
fn extension_of(path: &str) -> Option<String> {
    let name = path.rsplit('/').next().unwrap_or(path);
    let (_, extension) = name.rsplit_once('.')?;
    (!extension.is_empty()).then(|| format!(".{}", extension.to_ascii_lowercase()))
}

/// The leading mark in the header: a 20 px monogram tile for a recognized language, or the generic
/// file glyph with the extension in muted mono. Its tooltip and accessible name carry the full name.
fn leading_mark(s: &State, path: &str) -> El {
    let t = &s.theme;
    if let Some((mark, name)) = language_mark(path) {
        let font = if mark.chars().count() > 3 { TextStyle::new(8.0, 700.0).lh(10.0).mono() } else { theme::monogram() };
        return el().key("file-language").size(20.0, 20.0).radius(5.0).fill(t.surface_2).center().role("img").label(name).help(name)
            .child(text(mark).font(font).color(t.muted).a11y_hidden());
    }
    let extension = extension_of(path);
    let name = match &extension {
        Some(extension) => format!("Plain text file, {extension}"),
        None => "Plain text file".to_string(),
    };
    let mut mark = el().key("file-language").gap(5.0).center_y().role("img").label(name.clone()).help(name)
        .child(el().key("file-language-tile").size(20.0, 20.0).radius(5.0).fill(t.surface_2).center().child(icon("glyph", icons::FILE, 12.0, t.muted)));
    if let Some(extension) = extension {
        mark = mark.child(text(extension.clone()).key("file-extension").font(TextStyle::new(10.0, 500.0).lh(14.0).mono()).color(t.muted).a11y_hidden());
    }
    mark
}

/// What the file viewer's header keeps beyond the open file: Go to file search, the Code/Preview
/// toggle, and the bounded media fetch for an image preview.
pub(crate) struct ViewerState {
    pub(crate) goto: TextEdit,
    goto_focused: bool,
    /// The Search icon's field is open: inline in the header on a desk, a full-width row on a phone.
    pub(crate) search_open: bool,
    pub(crate) found: Vec<String>,
    pub(crate) active: usize,
    /// The result listbox under the field.
    pub(crate) open: bool,
    pub(crate) preview: bool,
    /// A line an opener asked to reveal and mark once this file's read lands (`read_file_at`).
    pub(crate) pending_line: Option<u32>,
    /// The same request when a chat has changed this file and its own rows replace the code widget.
    pub(crate) pending_row_line: Option<(String, u32)>,
    pub(crate) media: Option<crate::image_store::Picture>,
    pub(crate) media_path: Option<String>,
    pub(crate) media_error: Option<String>,
    /// The last icon-only copy: its button key, the frame time, and whether the clipboard accepted it.
    pub(crate) copy: Option<(String, f64, bool)>,
    requested: String,
    due: Option<f64>,
    seq: u64,
    rx: Option<std::sync::mpsc::Receiver<(u64, Result<Vec<String>, String>)>>,
    media_seq: u64,
    media_rx: Option<std::sync::mpsc::Receiver<(u64, Result<crate::image_store::Picture, String>)>>,
}

impl Default for ViewerState {
    fn default() -> Self {
        ViewerState {
            goto: TextEdit::new(""),
            goto_focused: false,
            search_open: false,
            found: Vec::new(),
            active: 0,
            open: false,
            preview: false,
            pending_line: None,
            pending_row_line: None,
            media: None,
            media_path: None,
            media_error: None,
            copy: None,
            requested: String::new(),
            due: None,
            seq: 0,
            rx: None,
            media_seq: 0,
            media_rx: None,
        }
    }
}

impl ViewerState {
    /// Forget the previous file's preview, image bytes and search when another file opens or the pane closes.
    pub(crate) fn reset_for_file(&mut self) {
        self.preview = false;
        self.pending_line = None;
        self.pending_row_line = None;
        self.media = None;
        self.media_path = None;
        self.media_error = None;
        self.media_seq = self.media_seq.wrapping_add(1);
        self.media_rx = None;
        self.copy = None;
        self.reset_search();
    }

    pub(crate) fn reset_search(&mut self) {
        self.goto = TextEdit::new("");
        self.goto_focused = false;
        self.search_open = false;
        self.found.clear();
        self.active = 0;
        self.open = false;
        self.requested.clear();
        self.due = None;
        self.seq = self.seq.wrapping_add(1);
        self.rx = None;
    }
}

/// Show the Search icon's field and focus it. Opening it from no viewer first opens the file browser.
pub(crate) fn open_search(s: &mut State) {
    if !matches!(s.file_open, Some(crate::FileOpen::File(_))) {
        s.open_file_list();
    }
    show_search_field(s);
}

/// The field alone, for an opener that already chose the pane (the Files browser lands in search).
pub(crate) fn show_search_field(s: &mut State) {
    s.file_viewer.search_open = true;
    s.file_viewer.goto.focused = true;
    s.file_viewer.goto_focused = true;
}

pub(crate) fn close_search(s: &mut State) {
    s.file_viewer.reset_search();
}

fn toggle_search(s: &mut State) {
    if s.file_viewer.search_open { close_search(s); } else { open_search(s); }
}

/// On a file that offers source, its wrap choice follows the device's one `codeWrap` preference.
pub(crate) fn apply_wrap_pref(s: &mut State) {
    let wrap = s.prefs.flag("codeWrap");
    if let Some(crate::FileOpen::File(file)) = s.file_open.as_mut() {
        file.set_wrap(wrap);
    }
}

/// The pane's search, preview and media start fresh for every newly opened file.
pub(crate) fn reset_for_file(s: &mut State) {
    s.file_viewer.reset_for_file();
}

/// A search query changed: debounce the `/files?q=` read by 90 ms, as the web's GoToFile does.
fn edit_goto(s: &mut State) {
    let query = s.file_viewer.goto.text.trim().to_string();
    s.file_viewer.search_open = true;
    s.file_viewer.active = 0;
    s.file_viewer.seq = s.file_viewer.seq.wrapping_add(1);
    s.file_viewer.rx = None;
    if query.is_empty() {
        s.file_viewer.found.clear();
        s.file_viewer.open = false;
        s.file_viewer.requested.clear();
        s.file_viewer.due = None;
    } else {
        s.file_viewer.open = true;
        s.file_viewer.due = Some(s.now + 0.09);
    }
}

fn step_goto(s: &mut State, step: i64, tx: &mut rune::Tx) -> bool {
    if s.file_viewer.found.is_empty() {
        return false;
    }
    let last = s.file_viewer.found.len() - 1;
    let next = (s.file_viewer.active as i64 + step).clamp(0, last as i64) as usize;
    s.file_viewer.active = next;
    tx.scroll_into_view_in("file-goto-scroll", format!("file-goto-option-{next}"));
    true
}

/// Pick one Go to file result and open exactly that project-relative path.
pub(crate) fn pick_goto(s: &mut State, index: usize) {
    let Some(path) = s.file_viewer.found.get(index).cloned() else { return };
    s.file_viewer.reset_search();
    s.read_file(&path);
}

/// Keys while the Go to file field has focus: arrows move the active row, Enter opens it, Escape clears the list.
pub(crate) fn viewer_key(s: &mut State, key: &rune::Key, tx: &mut rune::Tx) -> bool {
    match key {
        rune::Key::Down => step_goto(s, 1, tx),
        rune::Key::Up => step_goto(s, -1, tx),
        rune::Key::Enter => {
            if s.file_viewer.found.is_empty() {
                return false;
            }
            let index = s.file_viewer.active.min(s.file_viewer.found.len() - 1);
            pick_goto(s, index);
            true
        }
        rune::Key::Escape => {
            // The web's field takes the press first: a typed word is cleared, an empty field closes.
            if !s.file_viewer.search_open {
                return false;
            }
            if s.file_viewer.goto.text.trim().is_empty() {
                s.file_viewer.reset_search();
            } else {
                s.file_viewer.goto = TextEdit::new("");
                s.file_viewer.goto.focused = true;
                s.file_viewer.found.clear();
                s.file_viewer.active = 0;
                s.file_viewer.open = false;
                s.file_viewer.requested.clear();
                s.file_viewer.due = None;
                s.file_viewer.seq = s.file_viewer.seq.wrapping_add(1);
                s.file_viewer.rx = None;
            }
            true
        }
        _ => false,
    }
}

/// A file's confined read landed: start its bounded image fetch when its extension names a raster preview kind.
pub(crate) fn file_loaded(s: &mut State, path: &str) {
    apply_wrap_pref(s);
    s.file_viewer.preview = false;
    s.file_viewer.media = None;
    s.file_viewer.media_path = None;
    s.file_viewer.media_error = None;
    s.file_viewer.media_seq = s.file_viewer.media_seq.wrapping_add(1);
    s.file_viewer.media_rx = None;
    if !matches!(awui_view::preview::preview_kind(path), Some(awui_view::preview::PreviewKind::Image)) {
        return;
    }
    let Some((client, workspace)) = s.session.as_ref().and_then(|session| session.file_client()) else { return };
    let path_owned = path.to_string();
    let seq = s.file_viewer.media_seq;
    let (tx, rx) = std::sync::mpsc::channel();
    s.file_viewer.media_path = Some(path_owned.clone());
    s.file_viewer.media_rx = Some(rx);
    std::thread::spawn(move || {
        let result = client.project_media(&workspace, &path_owned).map_err(|error| error.to_string()).and_then(|bytes| crate::image_store::decode(&bytes));
        let _ = tx.send((seq, result));
    });
}

/// How long a viewer copy button shows its check or failure before returning to its own glyph.
const VIEWER_COPY_HOLD_S: f64 = 1.2;

/// Fold the viewer's search and image workers into state, and start a debounced search when due.
pub(crate) fn poll_viewer(s: &mut State, tx: &mut rune::Tx) -> bool {
    let mut changed = false;
    // A changed file draws its own rows instead of the code widget; both pending requests read that
    // choice, so it is decided once here rather than re-derived per request.
    let custom_rows = match &s.file_open {
        Some(crate::FileOpen::File(file)) => file.view().is_some_and(|view| added_marks(s, &view.path).is_some_and(|marks| !marks.lines.is_empty())),
        _ => false,
    };
    if let Some(line) = s.file_viewer.pending_line {
        if let Some(crate::FileOpen::File(file)) = s.file_open.as_mut() {
            // This path belongs only to the code widget. A changed file's own row scroller
            // consumes the request below once its row has a real layout to land on.
            if !custom_rows && file.view().is_some() {
                file.reveal_line(line, tx);
                s.file_viewer.pending_line = None;
                changed = true;
            }
        }
    }
    // Changed files draw their own rows rather than the code widget: reveal in that scroller. The
    // read has landed once the pane holds its file view; the row's layout is only the scroll signal,
    // never the landed signal — a changed file whose body is empty or binary draws no row at all, and
    // gating on it left the request pending (and the line unmarked) forever.
    if let Some((path, line)) = s.file_viewer.pending_row_line.take() {
        let same_file = match &s.file_open {
            Some(crate::FileOpen::File(file)) => file.path() == path,
            _ => false,
        };
        let landed = match &s.file_open {
            Some(crate::FileOpen::File(file)) => file.view().is_some(),
            _ => false,
        };
        let key = format!("file-line-{line}");
        if same_file && landed && !custom_rows {
            // Not a changed file: the code widget's pending_line above does the reveal.
            changed = true;
        } else if same_file && landed {
            if let Some(crate::FileOpen::File(file)) = s.file_open.as_mut() { file.mark_lines(line, line); }
            s.file_viewer.pending_line = None;
            if rune::memo::layout_in("file-added-code", &key).is_some() {
                if s.reduced { tx.scroll_center_in_instant("file-added-code", key); } else { tx.scroll_center_in("file-added-code", key); }
            } else {
                // The row can still appear (a real read's body is on its way into the layout);
                // a body that can never draw the row stops here with the mark standing.
                let can_scroll = s.file_open.as_ref().is_some_and(|open| match open {
                    crate::FileOpen::File(file) => file.view().is_some_and(|v| !v.binary && v.text.as_deref().is_some_and(|t| !t.is_empty())),
                    _ => false,
                });
                if can_scroll {
                    s.file_viewer.pending_row_line = Some((path, line));
                    tx.wake_after(std::time::Duration::from_millis(16));
                }
            }
            changed = true;
        } else {
            s.file_viewer.pending_row_line = Some((path, line));
            tx.wake_after(std::time::Duration::from_millis(16));
        }
    }
    if let Some(rx) = &s.file_viewer.rx {
        match rx.try_recv() {
            Ok((seq, result)) if seq == s.file_viewer.seq => {
                s.file_viewer.found = result.unwrap_or_default().into_iter().take(12).collect();
                s.file_viewer.active = 0;
                s.file_viewer.open = !s.file_viewer.goto.text.trim().is_empty();
                s.file_viewer.rx = None;
                changed = true;
            }
            Ok(_) => { s.file_viewer.rx = None; }
            Err(_) => { tx.wake_after(std::time::Duration::from_millis(16)); }
        }
    }
    if let Some(rx) = &s.file_viewer.media_rx {
        match rx.try_recv() {
            Ok((seq, result)) if seq == s.file_viewer.media_seq => {
                s.file_viewer.media_rx = None;
                match result {
                    Ok(picture) => { s.file_viewer.media = Some(picture); s.file_viewer.media_error = None; }
                    Err(error) => { s.file_viewer.media = None; s.file_viewer.media_error = Some(error); }
                }
                changed = true;
            }
            Ok(_) => { s.file_viewer.media_rx = None; }
            Err(_) => { tx.wake_after(std::time::Duration::from_millis(16)); }
        }
    }
    if let Some((_, at, _)) = &s.file_viewer.copy {
        if s.now - *at >= VIEWER_COPY_HOLD_S {
            s.file_viewer.copy = None;
            changed = true;
        } else {
            tx.wake_after(std::time::Duration::from_millis(25));
        }
    }
    if s.file_viewer.rx.is_none() {
        if let Some(due) = s.file_viewer.due {
            if s.now >= due {
                s.file_viewer.due = None;
                let query = s.file_viewer.goto.text.trim().to_string();
                if !query.is_empty() && query != s.file_viewer.requested {
                    s.file_viewer.requested = query.clone();
                    let seq = s.file_viewer.seq;
                    if let Some((client, workspace)) = s.session.as_ref().and_then(|session| session.file_client()) {
                        let (worker, rx) = std::sync::mpsc::channel();
                        s.file_viewer.rx = Some(rx);
                        std::thread::spawn(move || {
                            let result = client.project_file_list(&workspace, &query).map(|list| list.files).map_err(|error| error.to_string());
                            let _ = worker.send((seq, result));
                        });
                        tx.wake_after(std::time::Duration::from_millis(16));
                    } else {
                        // A fixture with no server filters the listing it already knows.
                        let lowered = query.to_lowercase();
                        let known = s.project_files.clone().unwrap_or_default();
                        s.file_viewer.found = known.into_iter().filter(|path| path.to_lowercase().contains(&lowered)).take(12).collect();
                        s.file_viewer.active = 0;
                        s.file_viewer.open = !s.file_viewer.found.is_empty();
                        changed = true;
                    }
                }
            } else {
                tx.wake_after(std::time::Duration::from_millis(16));
            }
        }
    }
    changed
}

pub(crate) struct ReviewFile {
    pub(crate) change: FileChange,
    pub(crate) diff: Vec<DiffRow>,
}

#[derive(Default)]
pub(crate) struct ReviewPane {
    doc: opencode_code_view::DiffDocState,
    split: bool,
}

impl ReviewPane {
    pub(crate) fn replace(&mut self, files: &[ReviewFile]) {
        self.doc = diff_state(files);
        self.doc.set_mode(if self.split { DiffMode::Split } else { DiffMode::Unified });
    }

    pub(crate) fn set_split(&mut self, split: bool) {
        self.split = split;
        self.doc.set_mode(if split { DiffMode::Split } else { DiffMode::Unified });
    }
}

fn path(change: &FileChange) -> String {
    format!("{}{}", change.dir, change.name)
}

/// Match each tool to its change with the whole target, including slashless paths and parent dirs.
pub(crate) fn review_files(turns: &[crate::model::Turn]) -> Vec<ReviewFile> {
    let mut files: Vec<ReviewFile> = Vec::new();
    for turn in turns {
        for change in &turn.files {
            match files.iter_mut().find(|f| path(&f.change) == path(change)) {
                Some(file) => {
                    file.change.added = file.change.added.max(change.added);
                    file.change.removed = file.change.removed.max(change.removed);
                }
                None => files.push(ReviewFile { change: change.clone(), diff: Vec::new() }),
            }
        }
        let Some(process) = &turn.process else { continue };
        for call in process.tools() {
            if call.diff.is_empty() { continue; }
            if let Some(file) = files.iter_mut().find(|f| path(&f.change) == call.target) {
                file.diff.extend(call.diff.clone());
            }
        }
    }
    files
}

fn diff_state(files: &[ReviewFile]) -> opencode_code_view::DiffDocState {
    let diffs = files.iter().filter(|f| !f.diff.is_empty()).map(|f| file_diff(&f.change, &f.diff)).collect();
    opencode_code_view::DiffDocState::new(diffs)
}

/// Keep recorded hunks rather than deriving a false before/after history from summary counts.
fn file_diff(change: &FileChange, rows: &[DiffRow]) -> FileDiff {
    let path = path(change);
    let full_new = rows.iter().all(|row| match row.kind {
        DiffKind::Hunk => row.text.starts_with("@@ -0,0 +"),
        _ => row.kind == DiffKind::Add,
    });
    if full_new {
        let source = rows.iter().filter(|row| row.kind == DiffKind::Add).map(|row| row.text.as_str()).collect::<Vec<_>>().join("\n") + "\n";
        // `FileDiff::fold` preserves each original line and word ranges while giving the viewer
        // the full text its expansion API requires; a parsed patch alone does not unfold context.
        return FileDiff::from_texts(path, "", &source).fold(0);
    }
    if !rows.iter().any(|r| r.kind == DiffKind::Hunk) {
        let text = |old: bool| {
            let lines: Vec<&str> = rows.iter().filter(|r| match r.kind {
                DiffKind::Context => true,
                DiffKind::Remove => old,
                DiffKind::Add => !old,
                DiffKind::Hunk => false,
            }).map(|r| r.text.as_str()).collect();
            if lines.is_empty() { String::new() } else { lines.join("\n") + "\n" }
        };
        return FileDiff::from_texts(path, &text(true), &text(false)).fold(4);
    }
    let mut patch = format!("--- a/{path}\n+++ b/{path}\n");
    let mut open = false;
    for row in rows {
        match row.kind {
            DiffKind::Hunk if row.text.starts_with("@@ ") => {
                patch.push_str(&row.text);
                patch.push('\n');
                open = true;
            }
            DiffKind::Context | DiffKind::Add | DiffKind::Remove if open => {
                patch.push(match row.kind { DiffKind::Context => ' ', DiffKind::Add => '+', _ => '-' });
                patch.push_str(&row.text);
                patch.push('\n');
            }
            _ => {}
        }
    }
    rune_kit::diff::parse(&patch).pop().unwrap_or_else(|| FileDiff::from_texts(path, "", ""))
}

/// Every value here comes from awui's theme. The dependency needs no assets or theme registry.
fn palette(t: &Theme) -> opencode_ui::palette::Pal {
    let dark = t.raise_mix > 0.0;
    let mut p = *opencode_ui::palette::pal(dark);
    // This is a bespoke palette, not a named OpenCode scheme; these fields identify its cache.
    p.theme = usize::MAX;
    p.generation = (t.bg.r.to_bits() as u64) << 32 | t.text.r.to_bits() as u64;
    p.dark = dark;
    p.bg_base = t.code_bg();
    p.bg_deep = t.bg;
    p.layer1 = t.surface;
    p.layer2 = t.surface_2;
    p.layer3 = t.card();
    p.contrast = t.raised();
    p.text = t.text;
    p.muted = t.muted;
    p.faint = t.faint();
    p.accent = t.accent;
    p.icon = t.text_2;
    p.icon_muted = t.muted;
    p.icon_faint = t.faint();
    p.icon_contrast = t.accent_fg;
    p.border = t.hairline();
    p.border_muted = t.hairline_strong();
    p.hover = t.hover();
    p.pressed = t.active();
    p.row_active = t.active();
    p.info = t.info;
    p.ring = t.accent;
    p.shadow = t.bg.alpha(0.3);
    p.shadow_far = t.bg.alpha(0.6);
    p.frost = t.surface.alpha(0.92);
    p.success = t.ok;
    p.danger = t.danger;
    p.warning = t.warn;
    p.bg_accent = srgb_mix(t.code_bg(), t.accent, 0.14);
    p.interactive = t.accent;
    p.search_bg = t.selection;
    p.inline_code_bg = t.code_bg();
    p.selection = t.selection;
    p.timeline_selection = t.selection;
    p.cancelled = t.warn;
    p.on_fill = t.accent_fg;
    p.dim = rune::Color::BLACK.alpha(0.3);
    p.switch_thumb = t.text;
    p.lift = t.raised();
    p.diff_add = t.ok;
    p.diff_del = t.danger;
    p.accent_hover = t.link;
    p.code_bg = t.code_bg();
    p.standard = opencode_ui::palette::Standard { surface: t.card(), text: t.text, weak: t.muted, hover: t.hover(), icon: t.muted };
    p.danger_bg = srgb_mix(t.surface, t.danger, 0.12);
    p.danger_border = t.danger;
    p.code = Some(code(t));
    p.syntax = code(t);
    p.diff = opencode_ui::palette::DiffInk {
        add_text: t.ok,
        del_text: t.danger,
        add_icon: t.ok,
        del_icon: t.danger,
        add_line: t.ok.alpha(0.07),
        del_line: t.danger.alpha(0.07),
        add_row: srgb_mix(t.code_bg(), t.ok, 0.07),
        del_row: srgb_mix(t.code_bg(), t.danger, 0.09),
        // The web has only row tints. These token-derived word tints are the crate's
        // required approximation, not OpenCode's unrelated green/red ramp.
        add_word: t.ok.alpha(0.18),
        del_word: t.danger.alpha(0.18),
        add_word_text: t.text_2,
        del_word_text: t.text_2,
        add_bar: t.ok,
        del_bar: t.danger,
        separator: t.surface,
        hover: t.hover(),
        selected: t.selection,
        empty: srgb_mix(t.code_bg(), t.text, 0.025),
    };
    p.q.border_strong = t.hairline_strong();
    p.q.selected = t.selection;
    p.q.neutral = t.surface_2;
    p.q.neutral_ring = t.hairline();
    p.q.submit = t.accent;
    p.q.submit_ring = t.accent;
    p.q.submit_text = t.accent_fg;
    p.q.focus = t.accent;
    p.q.contrast_text = t.text;
    p.q.layer4 = t.surface_2;
    p.v2.bg_inverse = t.inverse_bg;
    p.v2.text_inverse = t.inverse_fg;
    p.v2.icon_inverse = t.inverse_fg;
    p.v2.icon_accent = t.accent;
    p.v2.icon_accent_hover = t.link;
    p.v2.border_inverse = t.inverse_bg;
    p.v2.border_focus = t.accent;
    p.v2.contrast_hover = t.hover();
    p.v2.contrast_pressed = t.active();
    for (state, color) in [(&mut p.v2.success, t.ok), (&mut p.v2.danger, t.danger), (&mut p.v2.warning, t.warn), (&mut p.v2.info, t.info)] {
        state.fg = color;
        state.icon = color;
    }
    p
}

/// Reproduce the web tokenizer's token tints, rather than OpenCode's syntax palette.
fn code(t: &Theme) -> opencode_ui::palette::Code {
    opencode_ui::palette::Code {
        comment: t.muted,
        string: srgb_mix(t.ok, t.text, 0.15),
        keyword: srgb_mix(t.thinking, t.text, 0.12),
        primitive: srgb_mix(t.link, t.text, 0.15),
        property: srgb_mix(t.link, t.text, 0.15),
        ty: srgb_mix(t.info, t.text, 0.15),
        constant: srgb_mix(t.orange, t.text, 0.15),
        punctuation: t.text_2,
        variable: t.text_2,
        parameter: t.text_2,
        info: t.accent,
        operator: t.text_2,
        regexp: srgb_mix(t.orange, t.text, 0.15),
    }
}

// What the person last dragged each right-side pane to, in px (0 = never set: the flexible default below), one slot
// per pane kind — the web's `PaneKind`s (`pane-widths.ts`): the chat beside, the terminal, the GitHub panel, a
// document, the Active work detail. Kept as plain atomics so `pane_width_kind` stays a free function the layout and
// the shell can both call; the device's prefs file keeps them across runs (`paneWidth.<kind>`, saved only once set).
thread_local! {
    /// Per-window width cache: each runtime (and each parallel test) builds its own layout on its own thread.
    static SHARED: std::cell::Cell<Option<(f32, &'static str)>> = const { std::cell::Cell::new(None) };
    static ROOM: std::cell::Cell<Option<f32>> = const { std::cell::Cell::new(None) };
    static PANE_SET: std::cell::Cell<[f32; 5]> = const { std::cell::Cell::new([0.0; 5]) };
}

fn pane_index(kind: &str) -> usize { awui_view::pane_widths::PANE_KINDS.iter().position(|name| *name == kind).unwrap_or(0) }

fn pane_pref(kind: &str) -> String { format!("paneWidth.{kind}") }

/// Rune and the web commit one map, so the committed width is the same on a later client.
fn save_pane_width(prefs: &mut crate::prefs::Prefs, kind: &str, width: Option<f64>) {
    let mut widths = awui_view::pane_widths::read_pane_widths(&prefs.value("paneWidths"));
    match width { Some(w) => { widths.insert(kind.into(), w); }, None => { widths.remove(kind); } }
    prefs.set_value("paneWidths", if widths.is_empty() { serde_json::Value::Null } else { serde_json::to_value(widths).unwrap() });
    prefs.set_number(&pane_pref(kind), None);
}

fn pane_label(kind: &str) -> &'static str {
    match kind {
        "terminal" => "Resize the terminal",
        "github" => "Resize the GitHub panel",
        "document" => "Resize the document",
        "context" => "Resize the context panel",
        _ => "Resize the chat beside",
    }
}

/// The window's width. Outside a view (a drag's handler, the terminal's fit in poll) no layout can be read, so the last view's stands in.
fn root_width() -> f32 {
    rune::memo::layout_with("root", |r| r[2]).unwrap_or_else(crate::ui::window_width)
}

/// The main chat column's actual width (its own `centre` box), else the room beside a default sidebar.
fn main_width() -> f32 {
    rune::memo::layout_with("centre", |r| r[2]).unwrap_or_else(|| (root_width() - crate::ui::SIDEBAR_W).max(awui_view::pane_widths::MAIN_MIN as f32))
}

/// The unset width: the web stylesheet's share of the room each kind falls back to (`side-pane.css`: side 50 %,
/// terminal and document 42 %, the GitHub panel `clamp(380px, 32%, 520px)`; `context-panel.css`: `clamp(240px, 20vw, 280px)`).
fn default_pane_width(kind: &str, root_w: f32) -> f32 {
    let room = root_w - crate::ui::SIDEBAR_W;
    match kind {
        "github" => (room * 0.32).clamp(380.0, 520.0),
        "side" => (ROOM.with(std::cell::Cell::get).unwrap_or(room) * 0.50).max(420.0),
        "context" => (root_w * 0.20).clamp(240.0, 280.0),
        _ => (room * 0.42).clamp(420.0, 640.0),
    }
}

/// A pane kind's raw width (dragged value or default, before the current room's clamp).
fn raw_pane_width(kind: &str) -> f32 {
    let set = PANE_SET.with(|set| set.get()[pane_index(kind)]);
    if set == 0.0 { default_pane_width(kind, root_width()) } else { set }
}

/// The slot element's key for a pane kind. Each kind keys its own slot, as each web
/// pane owns its `usePane`: swapping the work panel's occupant then slides the new
/// pane in on the spring while the old one leaves quick, instead of a cut.
pub(crate) fn slot_key(kind: &str) -> String {
    if kind == "context" { "context-dock-slot".to_string() } else { format!("file-slot-{kind}") }
}

/// The pane's drawn width from the last layout, else its raw width (the first frame has no box yet).
fn drawn_pane_width(kind: &str, fallback: f32) -> f32 {
    let key = slot_key(kind);
    let gutter = if kind == "context" { 24.0 } else { 0.0 };
    rune::memo::layout_with(&key, move |r| r[2] - gutter).unwrap_or(fallback)
}

/// Record the measured main chat width from a layout pass (handlers run outside view memo scopes).
pub(crate) fn record_main_width(s: &mut State, width: f32) {
    s.main_width_for_panes = width;
}

/// Record one pane slot's measured width from a layout pass.
pub(crate) fn record_drawn(s: &mut State, kind: &str, width: f32) { s.pane_drawn[pane_index(kind)] = width; }

/// What the sidebar as it stands leaves the page and the chat beside: the split is in half of this, open rail or folded.
pub(crate) fn set_room(room: f32) { ROOM.with(|cell| cell.set(Some(room))); }

/// Whether the chat beside and a pane of the page share the window (their room, and that pane's kind), as the view last found it.
pub(crate) fn set_shared(shared: Option<(f32, &'static str)>) { SHARED.with(|cell| cell.set(shared)); }

/// The bounds of two panes on screen at once, from the room alone: each measured against the other's last frame would never settle.
/// The chat beside leaves the page and its pane their least, and the page's pane has what is left.
fn shared_bounds(kind: &str) -> Option<awui_view::pane_widths::PaneBounds> {
    use awui_view::pane_widths::{clamp_pane, pane_bounds, pane_min};
    let (room, work) = SHARED.with(std::cell::Cell::get)?;
    let gutter = if work == "context" { 24.0 } else { 0.0 };
    let side = pane_bounds("side", 0.0, room as f64 - gutter - pane_min(work).unwrap_or_default());
    if kind == "side" { return Some(side); }
    (kind == work).then(|| pane_bounds(work, 0.0, room as f64 - gutter - clamp_pane(raw_pane_width("side") as f64, side)))
}

/// The pane's bounds from its drawn width and the chat's actual width, through the shared `pane_widths` model
/// (the chat keeps `MAIN_MIN` = 360 px).
fn pane_bounds_now(kind: &str) -> awui_view::pane_widths::PaneBounds {
    if let Some(bounds) = shared_bounds(kind) { return bounds; }
    let raw = raw_pane_width(kind);
    let drawn = drawn_pane_width(kind, raw);
    awui_view::pane_widths::pane_bounds(kind, drawn as f64, main_width() as f64)
}

/// Handler-side bounds from the measured layout (the view memo is not readable inside event handlers).
fn pane_bounds_in(s: &State, kind: &str) -> awui_view::pane_widths::PaneBounds {
    if let Some(bounds) = shared_bounds(kind) { return bounds; }
    let raw = raw_pane_width(kind);
    let drawn = s.pane_drawn[pane_index(kind)];
    let drawn = if drawn > 0.0 { drawn } else { raw };
    let main = if s.main_width_for_panes > 0.0 { s.main_width_for_panes } else { (root_width() - crate::ui::SIDEBAR_W).max(awui_view::pane_widths::MAIN_MIN as f32) };
    awui_view::pane_widths::pane_bounds(kind, drawn as f64, main as f64)
}

/// Handler-side width: the raw width held inside the measured room's bounds.
fn pane_width_in(s: &State, kind: &str) -> f32 {
    let width = raw_pane_width(kind);
    awui_view::pane_widths::clamp_pane(width as f64, pane_bounds_in(s, kind)) as f32
}

/// A pane kind's outer width: the dragged one (or default), held inside the bounds so the chat keeps its floor.
pub(crate) fn pane_width_kind(kind: &str) -> f32 {
    let width = raw_pane_width(kind);
    awui_view::pane_widths::clamp_pane(width as f64, pane_bounds_now(kind)) as f32
}

/// The kind of the pane currently in the slot (`panel`'s dispatch; the review and the chat beside share `side`).
pub(crate) fn slot_kind(s: &State) -> &'static str {
    match &s.file_open {
        Some(crate::FileOpen::Terminal) => "terminal",
        Some(crate::FileOpen::Github) => "github",
        Some(crate::FileOpen::File(_)) => "document",
        Some(crate::FileOpen::Document(_)) => "document",
        _ => "side",
    }
}

/// Remember a kind's width (`None` is the reset: back to its flexible default).
pub(crate) fn set_pane_width_kind(kind: &str, width: Option<f32>) {
    PANE_SET.with(|set| {
        let mut widths = set.get();
        widths[pane_index(kind)] = width.map_or(0.0, |w| w.round().max(1.0));
        set.set(widths);
    });
}

/// Take the saved widths at start. A stale Context width stays unwritten and clamps only after a work row is measured.
/// Take the web-compatible map at start. Stale widths clamp only against the measured work row.
pub(crate) fn restore_pane_width(prefs: &crate::prefs::Prefs) {
    for kind in awui_view::pane_widths::PANE_KINDS {
        let parsed = awui_view::pane_widths::read_pane_widths(&prefs.value("paneWidths")).get(kind).copied().or_else(|| prefs.number(&pane_pref(kind)));
        set_pane_width_kind(kind, parsed.map(|n| n as f32));
    }
}

/// The handle on the pane's inner edge, the web's `PaneResizer`: 8 px to grab with the column-resize cursor, a
/// hairline grip on its left edge and an accent wash on hover or focus. Dragging (left widens), Left/Right by 16
/// (64 with Shift), Home/End to the bounds, Enter or a double-click resets (`pane_widths::pane_key`); the width is
/// saved per kind when the drag or key settles.
pub(crate) fn resizer(t: &Theme, kind: &'static str) -> El {
    use awui_view::pane_widths::{PaneKey, pane_key};
    let width = pane_width_kind(kind);
    let b = pane_bounds_now(kind);
    el().key(format!("pane-resizer-{kind}"))
        .absolute(0.0, 0.0)
        .instant_changes()
        .w(8.0)
        .h_full()
        .role("separator")
        .label(pane_label(kind))
        .focusable(true)
        .cursor(rune::Cursor::ResizeColumn)
        .range_value(width as f64, b.min, b.max)
        .hover(t.accent.alpha(0.10))
        .focus_fill(t.accent.alpha(0.16))
        .no_focus_ring()
        // The split's line is one with the hairlines it meets; a card's handle is a grip in the open.
        .child(el().absolute(0.0, 0.0).w(if kind == "side" { 1.0 } else { 2.0 }).h_full().fill(t.hairline()))
        .on_drag(move |s: &mut State, d: &mut rune::Drag, tx: &mut rune::Tx| {
            tx.instant();
            match d.phase {
                rune::Phase::Down => {
                    if d.clicks >= 2 {
                        set_pane_width_kind(kind, None);
                        save_pane_width(&mut s.prefs, kind, None);
                    }
                    d.data = pane_width_in(s, kind);
                }
                _ => {
                    // A press that never travelled (a click, or the reset press above) settles nothing.
                    if d.dx == 0.0 { return; }
                    // The handle is on the pane's left edge, so travelling left widens it.
                    let want = (d.data - d.dx) as f64;
                    let b = pane_bounds_in(s, kind);
                    let clamped = awui_view::pane_widths::clamp_pane(want, b) as f32;
                    set_pane_width_kind(kind, Some(clamped));
                    if matches!(d.phase, rune::Phase::Up) {
                        save_pane_width(&mut s.prefs, kind, Some(clamped as f64));
                    }
                }
            }
        })
        .on_key(move |s: &mut State, k: &rune::KeyEvent, tx: &mut rune::Tx| {
            tx.instant();
            let name = match &k.key {
                rune::Key::Left => "ArrowLeft",
                rune::Key::Right => "ArrowRight",
                rune::Key::Home => "Home",
                rune::Key::End => "End",
                rune::Key::Enter => "Enter",
                _ => return false,
            };
            let width = pane_width_in(s, kind);
            let b = pane_bounds_in(s, kind);
            match pane_key(name, width as f64, b, k.mods.shift) {
                PaneKey::Reset => {
                    set_pane_width_kind(kind, None);
                    save_pane_width(&mut s.prefs, kind, None);
                }
                PaneKey::Width(w) => {
                    set_pane_width_kind(kind, Some(w as f32));
                    save_pane_width(&mut s.prefs, kind, Some(w));
                }
                PaneKey::Ignored => return false,
            }
            true
        })
}

/// The slot for the chat beside and the review (`side` kind); every other occupant names its kind.
pub(crate) fn frame(t: &Theme, body: El) -> El {
    frame_kind(t, "side", body)
}

/// A document or terminal pane on a narrow window takes the whole window: a 420 px column beside a
/// 390 px phone would sit past the right edge, clipping the pane's own header controls and squeezing
/// the chat to a sliver (the web's phone panes are full width: its terminal is a bottom sheet).
pub(crate) fn slot_width(kind: &str) -> f32 {
    // A phone puts each kind (including review/GitHub) over the whole live chat: its desktop minimum
    // must not leave a 50 px sliver or require a second desktop layout pass.
    if crate::ui::narrow() { root_width() } else { pane_width_kind(kind) }
}

/// The width the terminal grid is fitted to outside a view build (opening, the poll-time resize):
/// the recorded window width at phone sizes, where the pane takes the whole window, else the pane's
/// own width. The layout memo `slot_width` reads is empty at poll time, so this reads the window
/// width the last view recorded instead.
pub(crate) fn terminal_fit_width(s: &State) -> f32 {
    let window = crate::ui::window_width();
    if window < awui_view::sidebar_layout::PHONE_BELOW as f32 { window } else { pane_width_in(s, "terminal") }
}

/// The chat beside: the window's other half, flush to its edges with one line between them (`.side-pane-slot`), never a card.
/// It is as wide as the card's slot was, and comes and goes on the same motion.
pub(crate) fn split(t: &Theme, body: El) -> El {
    let slot = el().key(slot_key("side")).w(slot_width("side")).h_full().fill(t.bg)
        .child(row().key("side-split").w_full().h_full().child(body));
    let slot = if crate::ui::narrow() { slot } else { slot.child(resizer(t, "side")) };
    slot.transition(rune::Transition::offset(16.0, 0.0).combined(rune::Transition::opacity()))
        .transition_motion(theme::SPRING_ANIM, theme::LEAVE)
        .transition_opacity_motion(theme::SPRING_ANIM, theme::LEAVE)
        .on_layout_tx(move |s: &mut State, [_, _, width, _], tx| { tx.live_only(); record_drawn(s, "side", width); })
}

/// Work is a rounded card 12 px from its occupied row boundaries. On a phone it keeps full width and
/// loses the exterior insets; no gap or frame styling leaks into the content module.
pub(crate) fn frame_kind(t: &Theme, kind: &'static str, body: El) -> El {
    let pad = if crate::ui::narrow() { 0.0 } else { 12.0 };
    el()
        .key(slot_key(kind))
        .w(slot_width(kind))
        .h_full()
        .padding(pad)
        .fill(t.bg)
        .child(resizer(t, kind))
        .child(
            row()
                .key("file-pane")
                .w_full()
                .h_full()
                .radius(16.0)
                .clip_rounded(16.0)
                .border(1.0, t.hairline())
                .fill(t.surface)
                .child(body),
        )
        .on_layout_tx(move |s: &mut State, [_, _, width, _], tx| { tx.live_only(); record_drawn(s, kind, width); })
        // The web's pane beside the chat (`usePane`/`pane-in`): it lands from its edge,
        // 16 px out on the open spring, and leaves the same way quick and never sprung.
        // The exiting slot leaves layout at once, so the chat reflows once.
        .transition(Transition::offset(16.0, 0.0).combined(Transition::opacity()))
        .transition_motion(theme::SPRING_ANIM, theme::LEAVE)
}

/// The viewer occupies the same work slot as the context panel, with a centred 12px card inside.
pub(crate) fn panel(s: &State, layer: &mut Vec<El>) -> El {
    let width = slot_width(slot_kind(s)) - if crate::ui::narrow() { 0.0 } else { 24.0 };
    match s.file_open {
        Some(crate::FileOpen::Review) => review_panel(s, width),
        Some(crate::FileOpen::Github) => crate::github_ui::panel(s, width),
        Some(crate::FileOpen::Terminal) => crate::terminal_ui::panel(s, width),
        Some(crate::FileOpen::Document(_)) => crate::document_ui::panel(s, width),
        _ => file_panel(s, width, layer),
    }
    .offset(0.0, crate::ui::HEADER_H)
    // The shared header-height is the work slot's occupied top: reserve no second available-height calculation.
    .h(rune::memo::layout_with("root", |r| r[3]).unwrap_or(800.0) - crate::ui::HEADER_H)
}

fn head(t: &Theme, title: &str, file: bool) -> El {
    row().key("pane-head").w_full().h(crate::ui::HEADER_H).pl(12.0).pr(12.0).gap(10.0).center_y()
        .child(icon("mark", icons::FILE, 15.0, t.muted))
        .child(text(title.to_owned()).font(if file { theme::mono_target() } else { theme::title() }).color(t.text).truncate().grow(1.0).min_w(0.0))
        .child(icon_button("close-file", icons::X, "Close file viewer", t.muted, t).on_press(|s: &mut State| s.close_file()))
}

/// Fit a path into a header column by dropping its start, never its file name: `…/src/main.rs`.
/// The mono face makes a character budget honest; a cut is prefixed with one ellipsis.
fn fitted_path(path: &str, budget: usize) -> String {
    let chars: Vec<char> = path.chars().collect();
    if chars.len() <= budget || budget < 2 {
        return if chars.len() <= budget { path.to_string() } else { "…".to_string() };
    }
    let keep = budget - 1;
    format!("…{}", chars[chars.len() - keep..].iter().collect::<String>())
}

/// The viewer's path: the muted directory then the bold file name, left-truncated by a character budget.
fn title_text(t: &Theme, path: &str, available: f32) -> El {
    let budget = ((available / 8.4).floor() as usize).max(8);
    let shown = fitted_path(path, budget);
    let cut = shown.rfind('/').map_or(0, |at| at + 1);
    let spans: Rc<[Span]> = Rc::from(vec![
        Span::new(0, cut).color(t.muted).weight(500.0),
        Span::new(cut, shown.len()).color(t.text).weight(600.0),
    ]);
    El::rich_shared(shown, spans)
        .key("file-title-text")
        .label(path)
        .help(path)
        .font(TextStyle::new(14.0, 500.0).lh(20.0).mono())
        .align(Align::Start)
        .truncate()
        .grow(1.0)
        .min_w(0.0)
}

/// The Go to file field: a 32 px pill with a 13 px search mark, inline in the header on a desk.
fn search_box(s: &State) -> El {
    let t = &s.theme;
    let field = TextInput::new(&s.file_viewer.goto)
        .label("Go to file")
        .plain()
        .width(None)
        .height(30.0)
        .text_style(TextStyle::new(13.0, 400.0).lh(18.0))
        .placeholder("Go to file…")
        .leading(el().child(icon("file-goto-mark", icons::SEARCH, 13.0, t.muted)))
        .on_edit(|s: &mut State| &mut s.file_viewer.goto)
        .on_change(|s: &mut State, _tx: &mut rune::Tx| edit_goto(s))
        .on_key(|s: &mut State, key: &rune::KeyEvent, tx: &mut rune::Tx| viewer_key(s, &key.key, tx))
        .on_focus_change(|s: &mut State, focused, _tx: &mut rune::Tx| s.file_viewer.goto_focused = focused)
        .build(&s.kit)
        .key("file-goto-input");
    let border = if s.file_viewer.goto_focused { srgb_mix(t.hairline_strong(), t.accent, 0.55) } else { t.hairline_strong() };
    row().key("file-goto-box").w_full().h(32.0).radius(8.0).border(1.0, border).fill(t.bg)
        .child(el().grow(1.0).min_w(0.0).child(field))
        .transition(Transition::opacity())
        .transition_motion(theme::ENTER, theme::LEAVE)
}

/// The result listbox under the search field (`.viewer-goto-list`), anchored in the window layer so
/// the pane's rounded clip never cuts it.
fn goto_menu(s: &State) -> Option<El> {
    if !s.file_viewer.search_open || !s.file_viewer.open || s.file_viewer.found.is_empty() { return None; }
    let t = &s.theme;
    let active = s.file_viewer.active.min(s.file_viewer.found.len() - 1);
    let mut rows = col().key("file-goto-scroll").w_full().max_h(312.0).scroll(ScrollSpec { stick_bottom: false });
    for (i, path) in s.file_viewer.found.iter().take(12).enumerate() {
        let cut = path.rfind('/').map_or(0, |at| at + 1);
        let (dir, name) = (&path[..cut], &path[cut..]);
        rows = rows.child(row().key(format!("file-goto-option-{i}")).w_full().min_h(30.0).px(12.0).py(5.0).gap(7.0).radius(8.0).center_y()
            .role("option").label(format!("Open {path}")).a11y_selected(i == active).focusable(false)
            .fill(if i == active { t.hover() } else { Color::TRANSPARENT }).hover(t.hover())
            .on_hover_change(move |s: &mut State, inside: bool, _tx: &mut rune::Tx| { if inside { s.file_viewer.active = i; } })
            .on_press(move |s: &mut State| pick_goto(s, i))
            .child(icon("file", icons::FILE, 12.0, t.muted))
            .child(text(name.to_string()).font(TextStyle::new(13.0, 600.0).lh(18.0)).color(t.text).shrink())
            .child(text(dir.to_string()).font(theme::mono_small_plain()).color(t.muted).truncate().grow(1.0).min_w(0.0)));
    }
    // Anchored to the field's left edge and no wider than the pane minus its 12px insets:
    // the web's right-anchored 360px list overhangs a narrow pane over the chat header.
    let pane = rune::memo::layout_with("file-pane", |r| r);
    let field = rune::memo::layout_with("file-goto-box", |r| r);
    let width = match (pane, field) {
        (Some([px, _, pw, _]), Some([bx, _, _, _])) => 360.0_f32.min((px + pw - 12.0 - bx).max(160.0)),
        _ => 360.0,
    };
    Some(col().key("file-goto-list").role("listbox").label("Files")
        .anchored("file-goto-box".to_string(), Side::Bottom, Align::Start, 6.0)
        .w(width).pt(4.0).pb(4.0).radius(10.0).clip_rounded(10.0).fill(t.card()).border(1.0, t.hairline_strong()).shadow(16.0, 28.0, t.bg.alpha(0.55))
        .on_escape(|s: &mut State, _tx: &mut rune::Tx| close_search(s))
        // `.viewer-goto-list`: `fade-in 0.12s ease-out`, and gone at once.
        .transition(Transition::opacity())
        .transition_motion(rune::Curve::tween(0.12, rune::Easing::EASE_OUT), rune::Anim::INSTANT)
        .child(rows))
}

/// A viewer copy action with the header's 1.2 s check: the pressed button alone swaps COPY for CHECK,
/// then returns. Its tooltip keeps the action's words while its accessible name reports the result.
fn viewer_copy_icon(s: &State, key: &str, glyph: crate::icons::Glyph, label: &str, content: String) -> El {
    let t = &s.theme;
    let feedback = s.file_viewer.copy.as_ref().filter(|(pressed, at, _)| pressed == key && s.now - *at < VIEWER_COPY_HOLD_S).map(|(_, _, ok)| *ok);
    let shown = match feedback { Some(true) => "Copied", Some(false) => "Copy failed", None => label };
    let ink = if feedback == Some(false) { t.danger } else { t.muted };
    let glyph = if feedback == Some(false) { icons::X } else if feedback == Some(true) { icons::CHECK } else { glyph };
    let pressed_key = key.to_string();
    let mut button = row().key(key.to_string()).role("button").label(shown).focusable(true).size(28.0, 28.0).radius(8.0).center_y()
        .hover(t.hover()).help(label)
        .on_press(move |_s: &mut State, tx: &mut rune::Tx| {
            let content = content.clone();
            let pressed_key = pressed_key.clone();
            tx.copy_then(content, move |s: &mut State, result, _tx: &mut rune::Tx| s.file_viewer.copy = Some((pressed_key.clone(), s.now, result.is_ok())));
        })
        .child(icon("glyph", glyph, 16.0, ink));
    if feedback.is_some() {
        button = button.transition(Transition::scale(0.85).combined(Transition::opacity())).transition_motion(theme::ENTER, theme::LEAVE);
    }
    button
}

/// The header's right edge: Search, Copy path (when a file names one), Close.
fn header_actions(s: &State, path: Option<&str>) -> El {
    let t = &s.theme;
    let search_open = s.file_viewer.search_open;
    let mut actions = row().key("file-head-actions").gap(4.0).center_y()
        .child(icon_button("file-goto-toggle", icons::SEARCH, "Go to file", t.muted, t).checked(search_open).help("Go to file").on_press(toggle_search));
    if let Some(path) = path {
        actions = actions.child(viewer_copy_icon(s, "file-copy-path", icons::COPY, "Copy path", path.to_string()));
    }
    actions.child(icon_button("close-file", icons::X, "Close", t.muted, t).help("Close file viewer").on_press(|s: &mut State| s.close_file()))
}

/// Wrap long source lines, or scroll them sideways; one device preference shared with code blocks.
fn wrap_button(s: &State, on: bool) -> El {
    let t = &s.theme;
    let label = if on { "Scroll long lines sideways" } else { "Wrap long lines" };
    icon_button("file-wrap", icons::WRAP, label, t.muted, t).checked(on).help(label).on_press(|s: &mut State| {
        let on = match &s.file_open { Some(crate::FileOpen::File(file)) => file.wrap(), _ => false };
        if let Some(crate::FileOpen::File(file)) = s.file_open.as_mut() {
            file.set_wrap(!on);
        }
        s.prefs.set_flag("codeWrap", !on);
    })
}

fn toggle_button(t: &Theme, key: &str, label: &str, selected: bool, set: impl Fn(&mut State) + 'static) -> El {
    let mut button = row().key(key).role("button").label(label).focusable(true).checked(selected)
        .h(28.0).px(10.0).radius(14.0).center_y()
        .fill(if selected { t.surface } else { Color::TRANSPARENT })
        .hover(if selected { t.surface } else { t.hover() })
        .on_press(move |s: &mut State| set(s))
        .child(text(label).font(TextStyle::new(12.0, 600.0).lh(16.0)).color(if selected { t.text } else { t.muted }));
    if selected { button = button.shadow(1.0, 2.0, Color::p3(0.0, 0.0, 0.0).alpha(0.18)); }
    button
}

fn preview_toggle(s: &State, preview: bool) -> El {
    let t = &s.theme;
    row().key("file-view-toggle").role("group").label("View").h(32.0).padding(2.0).gap(2.0).radius(16.0).fill(t.hover())
        .child(toggle_button(t, "file-code-toggle", "Code", !preview, |s: &mut State| s.file_viewer.preview = false))
        .child(toggle_button(t, "file-preview-toggle", "Preview", preview, |s: &mut State| s.file_viewer.preview = true))
}

/// The draft text a Mention inserts: `@path`, `@path:line`, or `@path:start-end` for the marked range.
pub(crate) fn mention_text(path: &str, range: Option<(u32, u32)>) -> String {
    match range {
        None => format!("@{path}"),
        Some((a, b)) if a == b => format!("@{path}:{a}"),
        Some((a, b)) => format!("@{path}:{a}-{b}"),
    }
}

/// The toolbar's Mention button (the web's primary `btn-small`): it names the marked lines, or the
/// file when none is marked, and puts the mention in the draft, closing the viewer as the web does.
fn mention_button(s: &State, file: &FilePane) -> El {
    let range = file.selection_range();
    let label = match range {
        None => "Mention file".to_string(),
        Some((a, b)) if a == b => format!("Mention line {a}"),
        Some((a, b)) => format!("Mention lines {a}-{b}"),
    };
    let mention = mention_text(file.path(), range);
    rune_kit::Button::new(label)
        .variant(rune_kit::ButtonVariant::Contrast)
        .control_size(rune_kit::ControlSize::Small)
        .help("Put this file, or the marked line, into your message")
        .on_press(move |s: &mut State| {
            let mention = mention.clone();
            s.close_file();
            s.add_to_draft(&mention);
            s.draft.set_caret(s.draft.text.len());
        })
        .build(&s.kit)
        .key("file-mention")
}

/// The second row: Code / Preview at the left; the facts, Code view's actions and Mention at the right.
/// A document-kind file also offers "Read beside chat" (the web's viewer entry); where the pane is too
/// narrow for that beside Mention on one row, the toolbar wraps to two rows like the web's meta row.
fn file_toolbar(s: &State, file: &FilePane, view: &awui_client::FileView, rendered_preview: bool, width: f32) -> El {
    let t = &s.theme;
    let kind = awui_view::preview::preview_kind(&view.path);
    let has_preview = matches!(kind, Some(awui_view::preview::PreviewKind::Markdown | awui_view::preview::PreviewKind::Html));
    let code_view = !rendered_preview;
    let code_actions = code_view && !view.binary && view.text.is_some();
    let facts = awui_view::file_facts::file_facts(view.lines, view.size);
    let facts_el = text(facts.compact.clone()).key("file-facts").role("text").label(facts.spoken.clone()).help(facts.spoken).font(TextStyle::new(11.5, 500.0).lh(16.0).mono()).color(t.muted);
    let mut left = row().key("file-view-mode").gap(8.0).center_y();
    if has_preview {
        left = left.child(preview_toggle(s, rendered_preview));
    }
    let mut actions = row().key("file-view-actions").gap(4.0).center_y();
    if code_actions {
        actions = actions.child(wrap_button(s, file.wrap()));
        actions = actions.child(viewer_copy_icon(s, "file-copy-code", icons::COPY, "Copy code", view.text.clone().unwrap_or_default()));
    }
    // The web's changed chip: this chat's edits to this file, with its totals.
    let changed_marks = added_marks(s, &view.path);
    if let Some(marks) = &changed_marks {
        let badge = format!("+{} −{}", marks.added, marks.removed);
        actions = actions.child(row().key("file-changed-chip").role("text").label(format!("Changed in this chat, {} additions, {} deletions", marks.added, marks.removed)).help("The lines this chat's edits added are marked")
            .h(28.0).px(10.0).radius(8.0).center_y().gap(6.0).fill(srgb_mix(t.surface, t.ok, 0.13))
            .child(text("Changed in this chat").font(TextStyle::new(12.0, 550.0).lh(16.0)).color(t.text))
            .child(text(badge).key("file-changed-badge").font(theme::mono_small()).color(t.ok)));
    }
    let beside = awui_view::document_reader::document_kind(&view.path).is_some();
    if beside {
        let beside_path = view.path.clone();
        actions = actions.child(rune_kit::Button::new("Read beside chat").variant(rune_kit::ButtonVariant::Ghost).control_size(rune_kit::ControlSize::Small)
            .help("Read this document beside the chat")
            .on_press(move |s: &mut State| { let path = beside_path.clone(); s.close_file(); s.open_document(Some(&path)); })
            .build(&s.kit).key("file-read-beside"));
    }
    actions = actions.child(mention_button(s, file));
    if width >= 560.0 || (!beside && changed_marks.is_none()) {
        return row().key("file-toolbar").w_full().h(40.0).px(12.0).gap(8.0).center_y()
            .child(left).child(el().grow(1.0))
            .child(row().key("file-view-right").gap(4.0).center_y().child(facts_el).child(actions));
    }
    col().key("file-toolbar").w_full().px(12.0).py(6.0).gap(6.0)
        .child(row().key("file-toolbar-row-1").w_full().gap(8.0).center_y().child(left).child(el().grow(1.0)).child(facts_el))
        .child(row().key("file-toolbar-row-2").w_full().gap(4.0).center_y().child(el().grow(1.0)).child(actions))
}

/// The viewer header: one never-wrapping row of [mark][path][Search, Copy path, Close], the Search
/// field inline on a desk or on its own full-width row on a phone, then the one-row toolbar and hairline.
fn file_header(s: &State, width: f32, layer: &mut Vec<El>) -> El {
    let t = &s.theme;
    let path = match &s.file_open { Some(crate::FileOpen::File(file)) => file.path(), _ => "Open a file" };
    let has_path = path != "Open a file";
    let mark = leading_mark(s, path);
    let mark_width = if language_mark(path).is_some() { 20.0 } else { 25.0 + extension_of(path).map_or(0.0, |extension| extension.chars().count() as f32 * 6.0) };
    let action_count = if has_path { 3.0 } else { 2.0 };
    let actions_width = action_count * 28.0 + (action_count - 1.0) * 4.0;
    let title_width = (width - 24.0 - mark_width - 16.0 - actions_width).max(40.0);
    let title = title_text(t, path, title_width);
    let actions = header_actions(s, has_path.then_some(path));
    let phone = crate::ui::narrow();
    let search_open = s.file_viewer.search_open;
    let mut head = col().key("file-head").w_full();
    if search_open && !phone {
        head = head.child(
            row().key("file-head-row").w_full().h(48.0).px(12.0).gap(8.0).center_y()
                .child(mark)
                .child(el().grow(1.0).min_w(0.0).child(search_box(s)))
                .child(actions),
        );
    } else {
        head = head.child(
            row().key("file-head-row").w_full().h(48.0).px(12.0).gap(8.0).center_y()
                .child(mark)
                .child(title)
                .child(actions),
        );
    }
    if search_open && phone {
        head = head.child(row().key("file-search-row").w_full().px(12.0).pb(8.0).child(search_box(s)));
    }
    if let Some(crate::FileOpen::File(file)) = s.file_open.as_ref() {
        if let Some(view) = file.view() {
            let kind = awui_view::preview::preview_kind(&view.path);
            let rendered_preview = s.file_viewer.preview && !view.binary && view.text.is_some()
                && matches!(kind, Some(awui_view::preview::PreviewKind::Markdown | awui_view::preview::PreviewKind::Html));
            head = head.child(file_toolbar(s, file, view, rendered_preview, width));
        }
    }
    head = head.child(hairline(t));
    if let Some(menu) = goto_menu(s) { layer.push(menu); }
    head
}

fn source_viewer(s: &State, pal: &opencode_ui::palette::Pal) -> El {
    opencode_code_view::CodeViewer::<State>::new("file-code", |s| match s.file_open.as_ref() { Some(crate::FileOpen::File(f)) => &f.doc, _ => panic!("file is mounted") }, |s| match s.file_open.as_mut() { Some(crate::FileOpen::File(f)) => &mut f.doc, _ => panic!("file is mounted") }).build(s, pal)
}

fn binary_message(t: &Theme, view: &awui_client::FileView) -> El {
    col().key("file-binary").w_full().grow(1.0).min_h(0.0).px(22.0).py(28.0)
        .child(text(format!("A binary file ({}): nothing to show as text.", awui_view::file_facts::bytes_words(view.size))).key("file-binary-message").font(theme::small()).color(t.muted).wrap())
}

fn image_view(s: &State, view: &awui_client::FileView, width: f32) -> El {
    let t = &s.theme;
    let area = col().key("file-image").w_full().grow(1.0).min_h(0.0).fill(t.code_bg()).scroll(ScrollSpec { stick_bottom: false });
    if let Some(picture) = s.file_viewer.media.as_ref().filter(|_| s.file_viewer.media_path.as_deref() == Some(view.path.as_str())) {
        let max_w = (width - 44.0).max(120.0).min(600.0);
        let root_h = rune::memo::layout_with("root", |r| r[3]).unwrap_or(800.0);
        let max_h = (root_h * 0.72).max(120.0);
        let scale = (max_w / picture.width.max(1) as f32).min(max_h / picture.height.max(1) as f32).min(1.0);
        let (w, h) = ((picture.width as f32 * scale).max(1.0), (picture.height as f32 * scale).max(1.0));
        return area.child(col().key("file-image-wrap").w_full().px(22.0).pt(18.0).pb(48.0).items_center()
            .child(el().key("file-image-picture").w(w).h(h).radius(8.0).clip_rounded(8.0).pixels_fit(&picture.pixels, rune::SurfaceFit::Fill).shadow(4.0, 16.0, t.bg.alpha(0.25))));
    }
    if let Some(error) = &s.file_viewer.media_error {
        return area.child(col().key("file-media-error").w_full().px(22.0).py(28.0).child(text(error.clone()).font(theme::small()).color(t.danger).wrap()));
    }
    area.child(col().key("file-image-loading").w_full().px(22.0).py(28.0).child(text("Opening…").font(theme::small()).color(t.muted)))
}

fn markdown_preview(s: &State, view: &awui_client::FileView) -> El {
    let t = &s.theme;
    let text = view.text.as_deref().unwrap_or("");
    col().key("file-preview-markdown").w_full().grow(1.0).min_h(0.0).fill(t.surface).scroll(ScrollSpec { stick_bottom: false })
        .child(col().key("file-preview-prose").w_full().max_w(860.0).px(22.0).pt(18.0).pb(48.0)
            .child(crate::ui::markdown_part(s, 2048, 0, text, false, None)))
}

fn html_preview(s: &State, view: &awui_client::FileView) -> El {
    let t = &s.theme;
    let source = view.text.as_deref().unwrap_or("");
    col().key("file-preview-html").w_full().grow(1.0).min_h(0.0).fill(t.surface).scroll(ScrollSpec { stick_bottom: false })
        .child(col().key("file-preview-html-body").w_full().max_w(860.0).px(22.0).pt(18.0).pb(48.0).gap(10.0)
            .child(text("HTML preview is source-only in the native client: scripts and remote content never run.").key("file-html-note").font(theme::small()).color(t.muted).wrap())
            .child(text(source.to_string()).key("file-html-source").font(theme::mono()).color(t.text_2).wrap()))
}

/// The source rows for a file this chat changed (`FileViewer.tsx`'s `.vl` rows): a sticky-feeling
/// number gutter whose added lines carry the ok edge and wash, the number pressing to mark the
/// line for Mention. The code widget draws every other file; this view exists only where the
/// chat's own diffs must show, and wraps long lines (the widget would scroll them sideways).
fn added_rows_viewer(s: &State, view: &awui_client::FileView, marks: &AddedMarks) -> El {
    let t = &s.theme;
    let source = view.text.as_deref().unwrap_or("");
    let source = source.strip_suffix('\n').unwrap_or(source);
    let lines: Vec<&str> = if source.is_empty() { Vec::new() } else { source.split('\n').collect() };
    let lang = opencode_code_view::lang_for_path(&view.path);
    let tokens = (lines.len() <= 20_000).then(|| awui_view::highlight::highlight_lines(source, lang));
    let font = TextStyle::new(13.0, 440.0).lh(20.8).mono();
    let digits = lines.len().to_string().len().max(2);
    let gutter_w = rune::text::measure("0", &[], font, None).0 * (digits as f32 + 2.0);
    let selection = match &s.file_open {
        Some(crate::FileOpen::File(file)) => file.selection_range(),
        _ => None,
    };
    let total = lines.len() as u32;
    let mut inner = col().key("file-added-rows").w_full().pt(8.0).pb(28.0);
    for (i, line) in lines.iter().enumerate() {
        let n = i as u32 + 1;
        let added = marks.lines.contains(&n);
        let marked = selection.is_some_and(|(a, b)| n >= a && n <= b);
        let num_ink = if marked { t.text } else if added { srgb_mix(t.ok, t.text, 0.2) } else { srgb_mix(t.code_bg(), t.muted, 0.75) };
        let line_tokens = tokens.as_ref().and_then(|all| all.get(i)).map(Vec::as_slice);
        let code = crate::ui::code_line_el(t, line, line_tokens, font).selectable(true).w_full().wrap_anywhere();
        let gutter_edge = if added { t.ok } else if marked { t.accent } else { Color::TRANSPARENT };
        let num_text = text(n.to_string()).key(format!("file-line-num-{n}")).font(font).color(num_ink);
        let gutter = row().key(format!("file-line-gutter-{n}")).w(gutter_w).min_h(20.8).pr(12.0).justify_end().items_start().border_sides([0.0, 2.0, 0.0, 0.0], gutter_edge)
            .role("button").label(format!("Line {n}")).focusable(true)
            // A press (pointer click or keyboard) marks the line, again clears it; a range a drag
            // just made is left standing when the press that ends the drag lands.
            .on_press(move |s: &mut State| {
                if let Some(crate::FileOpen::File(file)) = s.file_open.as_mut() {
                    match file.selection_range() {
                        Some(range) if range == (n, n) => file.clear_mark(),
                        Some((a, b)) if a != b => {}
                        _ => file.mark_lines(n, n),
                    }
                }
            })
            .on_press_with(rune::Mods::SHIFT, move |s: &mut State| {
                let anchor = match s.file_open.as_ref() {
                    Some(crate::FileOpen::File(file)) => file.selection_range().map(|(a, _)| a),
                    _ => None,
                };
                if let (Some(anchor), Some(crate::FileOpen::File(file))) = (anchor, s.file_open.as_mut()) {
                    file.mark_lines(anchor, n);
                }
            })
            .on_drag(move |s: &mut State, d: &mut rune::Drag, _tx: &mut rune::Tx| {
                if d.phase == rune::Phase::Down {
                    return;
                }
                if d.dy == 0.0 { return; }
                let step = (d.dy / 20.8).round() as i64;
                let end = (n as i64 + step).clamp(1, total.max(1) as i64) as u32;
                if let Some(crate::FileOpen::File(file)) = s.file_open.as_mut() { file.mark_lines(n, end); }
            })
            .child(num_text);
        inner = inner.child(row().key(format!("file-line-{n}")).w_full().min_h(20.8).items_start()
            .fill(if marked { t.selection } else if added { srgb_mix(t.code_bg(), t.ok, 0.07) } else { Color::TRANSPARENT })
            .child(gutter)
            .child(el().key(format!("file-line-text-{n}")).grow(1.0).min_w(0.0).pl(14.0).pr(24.0).child(code)));
    }
    col().key("file-added-code").w_full().grow(1.0).min_h(0.0).fill(t.code_bg())
        .scroll(ScrollSpec { stick_bottom: false }).child(inner)
}

pub(crate) fn file_panel(s: &State, width: f32, layer: &mut Vec<El>) -> El {
    let t = &s.theme;
    let head = file_header(s, width, layer);
    if let Some(files) = &s.project_files {
        let mut list = col().key("project-files").w_full().grow(1.0).min_h(0.0).px(12.0).py(8.0)
            .scroll(rune::ScrollSpec { stick_bottom: false });
        if files.is_empty() {
            list = list.child(text("No project files to open.").font(theme::small()).color(t.muted));
        }
        for (i, path) in files.iter().take(500).enumerate() {
            list = list.child(row().key(format!("project-file-{i}")).w_full().h(38.0).px(12.0).gap(9.0).radius(8.0).center_y()
                .role("button").label(format!("Open {path}")).focusable(true).hover(t.hover())
                .on_press(move |s: &mut State, _tx: &mut rune::Tx| {
                    let path = s.project_files.as_ref().and_then(|f| f.get(i)).cloned().unwrap_or_default();
                    if !path.is_empty() { s.read_file(&path); }
                })
                .child(icon("file", icons::FILE, 15.0, t.muted))
                .child(text(path.clone()).font(theme::mono_target()).color(t.text).truncate()));
        }
        return frame_kind(t, "document", col().key("file-browser").w(width).h_full().min_w(0.0).child(head).child(list));
    }
    let Some(crate::FileOpen::File(file)) = s.file_open.as_ref() else {
        return frame_kind(t, "document", col().key("file-body").w(width).h_full().min_w(0.0).child(head));
    };
    let mut root = col().key("file-body").w(width).h_full().min_w(0.0).child(head);
    let Some(view) = file.view() else {
        let body = if file.failed {
            source_viewer(s, &palette(t))
        } else {
            col().key("file-loading").w_full().grow(1.0).min_h(0.0).px(22.0).py(28.0).child(text("Opening…").font(theme::small()).color(t.muted))
        };
        return frame_kind(t, "document", root.child(body));
    };
    let kind = awui_view::preview::preview_kind(&view.path);
    let rendered_preview = s.file_viewer.preview && !view.binary && view.text.is_some()
        && matches!(kind, Some(awui_view::preview::PreviewKind::Markdown | awui_view::preview::PreviewKind::Html));
    let body = if kind == Some(awui_view::preview::PreviewKind::Image) {
        image_view(s, view, width)
    } else if rendered_preview {
        match kind {
            Some(awui_view::preview::PreviewKind::Markdown) => markdown_preview(s, view),
            Some(awui_view::preview::PreviewKind::Html) => html_preview(s, view),
            _ => source_viewer(s, &palette(t)),
        }
    } else if view.binary {
        binary_message(t, view)
    } else if let Some(marks) = added_marks(s, &view.path).filter(|marks| !marks.lines.is_empty()) {
        added_rows_viewer(s, view, &marks)
    } else {
        source_viewer(s, &palette(t))
    };
    root = root.child(col().key("file-viewport").w_full().grow(1.0).min_h(0.0).child(body));
    if s.file_truncated {
        root = root.child(row().key("file-cut-row").w_full().px(12.0).py(10.0)
            .child(text(format!("The rest of the file ({} in all) is not shown.", awui_view::file_facts::bytes_words(view.size))).key("file-cut").font(theme::small()).color(t.muted).wrap()));
    }
    frame_kind(t, "document", root)
}

/// The Go to file scene: a markdown file open with the search box and its 12-result listbox drawn.
pub(crate) fn scene_goto(s: &mut State) {
    s.load_fixture("showcase");
    s.open_file("docs/theme-guide.md", "# Theme guide\n\nThe viewer reads a project's own files and bounds every read.\n\n## Preview\n\n- Markdown renders as prose\n- Code stays highlighted\n");
    show_search_field(s);
    s.file_viewer.goto = TextEdit::new("theme");
    s.file_viewer.open = true;
    s.file_viewer.found = vec!["docs/theme-guide.md".into(), "src/theme.rs".into(), "crates/awui-rune/src/theme.rs".into()];
    s.file_viewer.active = 0;
}

/// A long path on a phone: the header must keep the file name and let the directory truncate from the left.
pub(crate) fn scene_long_path(s: &mut State) {
    s.load_fixture("showcase");
    s.open_file("crates/awui-rune/src/appearance_ui.rs", "//! Appearance tokens for the file viewer.\n");
}

/// A file the highlighter names no mark for: the generic glyph and its `.toml` extension.
pub(crate) fn scene_unknown(s: &mut State) {
    s.load_fixture("showcase");
    s.open_file("Cargo.toml", "[package]\nname = \"awui\"\nversion = \"0.0.1\"\n");
}

/// Lines 3–5 marked by their numbers, with the toolbar's Mention naming the range.
pub(crate) fn scene_marked(s: &mut State) {
    s.load_fixture("showcase");
    s.open_file("src/theme.rs", include_str!("theme.rs"));
    if let Some(crate::FileOpen::File(file)) = s.file_open.as_mut() {
        file.doc.set_selection(Some(opencode_code_view::FileLineSelection { start: 3, end: 5 }));
    }
}

/// A file this chat edited (the recorded show-1 edit): its added lines carry the gutter edge
/// and wash, and the toolbar names the change.
pub(crate) fn scene_changed(s: &mut State) {
    s.load_record(include_str!("../../../tests/fixtures/chats/showcase.json"));
    let source = "// Server entry point.\nimport { once } from \"node:events\";\nimport { createServer } from \"node:http\";\n\nconst name = \"awui\";\n\nfunction start() {\n  const host = \"localhost\";\nimport { listen, log } from \"./net\";\n\nconst port = Number(process.env.PORT ?? 3000);\nconst host = \"localhost\";\nlisten(port, host);\nlog(`listening on ${host}:${port}`);\n}\nstart();\n";
    s.open_file("src/server.ts", source);
}

/// The Markdown Preview toggle on, showing prose instead of source.
pub(crate) fn scene_preview(s: &mut State) {
    s.load_fixture("showcase");
    s.open_file("docs/theme-guide.md", "## Theme guide\n\nThe **viewer** reads a project's own files.\n\n- Markdown renders as prose\n- Code stays coloured\n\n```rust\nfn main() {}\n```\n");
    s.file_viewer.preview = true;
}

fn scene_picture(width: u32, height: u32) -> crate::image_store::Picture {
    let mut rgba = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        for x in 0..width {
            let t = x as f32 / width as f32;
            let u = y as f32 / height as f32;
            rgba.extend_from_slice(&[(42.0 + 150.0 * t) as u8, (92.0 + 80.0 * u) as u8, (188.0 - 40.0 * t) as u8, 255]);
        }
    }
    crate::image_store::Picture::rgba(width, height, rgba)
}

/// The image preview: a raster file's metadata and its decoded picture from the confined media route.
pub(crate) fn scene_image(s: &mut State) {
    s.load_fixture("showcase");
    let view = awui_client::FileView { path: "assets/guide-banner.png".into(), size: 24_860, text: None, binary: true, truncated: false, lines: 0 };
    reset_for_file(s);
    s.file_truncated = false;
    s.file_open = Some(crate::FileOpen::File(FilePane::from_view(view)));
    s.ctx_open = false;
    s.ctx_selected = false;
    s.file_viewer.media = Some(scene_picture(480, 260));
    s.file_viewer.media_path = Some("assets/guide-banner.png".into());
}

/// The binary-file message: metadata and the web's "nothing to show as text" line.
pub(crate) fn scene_binary(s: &mut State) {
    s.load_fixture("showcase");
    let view = awui_client::FileView { path: "assets/model.gguf".into(), size: 12_345_678, text: None, binary: true, truncated: false, lines: 0 };
    reset_for_file(s);
    s.file_truncated = false;
    s.file_open = Some(crate::FileOpen::File(FilePane::from_view(view)));
}

use rune_kit::diff::FileStatus;

/// The only file chrome inside the dependency is drawn with awui's icon and type ramp.
fn file_head(p: &opencode_ui::palette::Pal, path: &str, _status: FileStatus, adds: usize, dels: usize) -> El {
    let (dir, name) = path.rsplit_once('/').map_or(("", path), |(dir, name)| (dir, name));
    row()
        .key("file-header")
        .w_full()
        .h(40.0)
        .px(12.0)
        .gap(8.0)
        .center_y()
        .border_sides([0.0, 0.0, 1.0, 0.0], p.border)
        .child(icon("file", icons::FILE, 15.0, p.muted))
        .child(text(name.to_owned()).font(theme::mono_target()).color(p.text))
        .child(text(dir.to_owned()).font(theme::mono_small_plain()).color(p.muted).truncate_fade().shrink().min_w(0.0))
        .child(el().grow(1.0))
        .child(text(format!("+{adds}")).font(theme::mono_small_plain()).color(p.success))
        .child(text(format!("−{dels}")).font(theme::mono_small_plain()).color(p.danger))
}
pub(crate) fn review_panel(s: &State, width: f32) -> El {
    if s.view_comments {
        // The threads pane reads the chat's changed files from its live record; the marks are
        // the attribution read the window's worker filled.
        let files = crate::review_threads_ui::current_files(s);
        return crate::review_threads_ui::panel(s, width, &files, &s.review_marks);
    }
    let t = &s.theme;
    let pal = palette(t);
    // The companion no longer re-exports its header customization on `DiffViewer`. Use the kit
    // view over the same document so awui's existing icon/theme header remains the drawn one.
    let body = rune_kit::diff::DiffView::<State>::new(|s| &s.review_pane.doc.state, |s| &mut s.review_pane.doc.state)
        .key("review-diff")
        .code_font(opencode_code_view::CodeLook::new(&pal).mono)
        .syntax_theme(pal.syntax.syntax(rune_kit::syntax::SyntaxTheme::from_kit(&opencode_ui::palette::kit(&pal)), pal.diff_add, pal.diff_del))
        .file_header(move |s, file, collapsed| {
            let Some(f) = s.review_pane.doc.files().get(file) else { return el() };
            file_head(&pal, f.path(), f.status, f.additions(), f.deletions())
                .role("button")
                .label(if collapsed { "Expand file" } else { "Collapse file" })
                .expanded(!collapsed)
                .on_press(move |s: &mut State, tx: &mut rune::Tx| {
                    tx.instant();
                    let doc = &mut s.review_pane.doc;
                    let sticky = doc.sticky_file() == Some(file);
                    doc.state.set_collapsed(file, !doc.state.collapsed(file));
                    if sticky { doc.state.scroll_to_file(file, tx); }
                })
        })
        .build(s, &opencode_ui::palette::kit(&pal));
    let files = review_files(&s.turns);
    let counts = format!("{} files · +{} −{}", files.len(), files.iter().map(|f| f.change.added).sum::<u32>(), files.iter().map(|f| f.change.removed).sum::<u32>());
    let controls = row().key("review-meta").w_full().h(36.0).px(12.0).gap(8.0).center_y()
        .child(text(counts).font(theme::label()).color(t.muted).grow(1.0))
        .child(mode_button(t, "unified", "Unified", !s.review_pane.split))
        .child(mode_button(t, "split", "Split", s.review_pane.split))
        .child(mode_button(t, "comments", "Comments", false));
    frame(t, col().key("review-body").w(width).h_full().min_w(0.0)
        .child(head(t, "Review changes", false)).child(controls).child(hairline(t)).child(body))
}

fn mode_button(t: &Theme, key: &'static str, label: &'static str, selected: bool) -> El {
    row().key(key).h(26.0).px(9.0).radius(6.0).center_y()
        .role("button").label(label).focusable(true).expanded(selected)
        .hover(if selected { t.active() } else { t.hover() })
        .on_press(move |s: &mut State| s.set_review_mode(key))
        .fill(if selected { t.active() } else { Color::TRANSPARENT })
        .child(text(label).font(theme::label()).color(if selected { t.text } else { t.muted }))
}


#[cfg(test)]
mod tests {
use crate::fixture;
    use super::*;

    #[test]
    fn pane_defaults_match_the_web_shares() {
        // 1280 px with the 292 px sidebar leaves 988 px of room: side 50 %, terminal/document
        // 42 %, the GitHub panel clamp(380px, 32%, 520px) (`side-pane.css`).
        assert_eq!(default_pane_width("side", 1280.0), 494.0);
        assert_eq!(default_pane_width("terminal", 1280.0), 420.0);
        assert_eq!(default_pane_width("document", 1280.0), 420.0);
        assert_eq!(default_pane_width("github", 1280.0), 380.0);
        assert_eq!(default_pane_width("github", 2400.0), 520.0);
    }

    #[test]
    fn pane_bounds_are_per_kind_and_keep_the_chat_floor() {
        let github = awui_view::pane_widths::pane_bounds("github", 400.0, 600.0);
        assert_eq!(github.min, 340.0);
        assert_eq!(github.max, 640.0);
        let terminal = awui_view::pane_widths::pane_bounds("terminal", 400.0, 600.0);
        assert_eq!(terminal.min, 320.0);
        assert_eq!(terminal.max, 640.0);
        assert_eq!(awui_view::pane_widths::pane_bounds("terminal", 700.0, 360.0).max, 700.0);
    }

    #[test]
    fn a_saved_width_restores_per_kind_and_resets() {
        // The context kind has no live pane, so no parallel test can fight over its slot.
        let mut prefs = crate::prefs::Prefs::memory();
        prefs.set_number("paneWidth.context", Some(500.0));
        restore_pane_width(&prefs);
        assert_eq!(pane_width_kind("context"), 500.0);
        save_pane_width(&mut prefs, "context", Some(480.0));
        restore_pane_width(&prefs);
        assert_eq!(pane_width_kind("context"), 480.0);
        assert_eq!(prefs.value("paneWidths").get("context").and_then(|w| w.as_f64()), Some(480.0));
        set_pane_width_kind("context", None);
        assert_ne!(pane_width_kind("context"), 500.0);
    }

    #[test]
    fn a_recorded_hunk_retains_word_pairing() {
        let f = ReviewFile {
            change: FileChange { dir: "src/".into(), name: "lib.rs".into(), added: 1, removed: 1 },
            diff: vec![
                DiffRow { kind: DiffKind::Hunk, old: 10, new: 10, text: "@@ -10,5 +10,6 @@".into() },
                DiffRow { kind: DiffKind::Context, old: 10, new: 10, text: "fn bind() {".into() },
                DiffRow { kind: DiffKind::Remove, old: 11, new: 0, text: "    let port = 3000;".into() },
                DiffRow { kind: DiffKind::Add, old: 0, new: 11, text: "    let port = env_port();".into() },
                DiffRow { kind: DiffKind::Context, old: 12, new: 12, text: "}".into() },
            ],
        };
        let doc = diff_state(&[f]);
        let d = &doc.files()[0];
        assert_eq!(d.path(), "src/lib.rs");
        assert_eq!((d.additions(), d.deletions()), (1, 1));
        assert_eq!((d.hunks[0].old_start, d.hunks[0].new_start), (10, 10));
        assert!(d.hunks[0].lines.iter().any(|l| !l.changes.is_empty()));
    }

    #[test]
    fn headerless_write_rows_are_full_file_additions() {
        let f = ReviewFile {
            change: FileChange { dir: String::new(), name: "new.txt".into(), added: 2, removed: 0 },
            diff: vec![
                DiffRow { kind: DiffKind::Add, old: 0, new: 1, text: "one".into() },
                DiffRow { kind: DiffKind::Add, old: 0, new: 2, text: "two".into() },
            ],
        };
        let doc = diff_state(&[f]);
        assert_eq!((doc.files()[0].additions(), doc.files()[0].deletions()), (2, 0));
    }
    #[test]
    fn the_actual_file_change_is_not_a_generated_diff() {
        let change = FileChange { dir: "src/".into(), name: "lib.rs".into(), added: 99, removed: 80 };
        assert!(diff_state(&[ReviewFile { change, diff: Vec::new() }]).files().is_empty());
    }

    #[test]
    fn the_two_scene_files_keep_their_actual_diffs_and_counts() {
        let doc = diff_state(&review_files(&[fixture::review_turn()]));
        assert_eq!(doc.files().len(), 2);
        assert_eq!((doc.files()[0].path(), doc.files()[1].path()), ("src/main.rs", "src/appearance.rs"));
        let totals = doc.files().iter().fold((0, 0), |(a, d), f| (a + f.additions(), d + f.deletions()));
        assert_eq!(totals, (9, 2));
        // The current document stores whole-file text separately from patch-only source descriptions;
        // its expansion API includes those attached buffers (`FileDiff::strip_sources` docs).
        assert!(doc.state.can_expand(1), "the entire added file can expand its context");
        let new_text = doc.state.attached_text(1).expect("whole new-file text retained");
        assert!(new_text.starts_with("//! Appearance tokens for the file viewer."));
        assert_eq!(doc.side_line(1, rune_kit::diff::Side::New, 6), Some("// Syntax colours come from the active scheme."));
    }

    #[test]
    fn the_added_hunk_has_all_its_lines_not_only_a_gap() {
        let f = ReviewFile {
            change: FileChange { dir: String::new(), name: "new.rs".into(), added: 6, removed: 0 },
            diff: fixture::write_diff(),
        };
        let doc = diff_state(&[f]);
        assert_eq!((doc.files()[0].additions(), doc.files()[0].deletions()), (6, 0));
        assert_eq!(doc.files()[0].hunks[0].lines.len(), 6);
    }

}
