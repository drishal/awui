//! Review changes in a full work pane. Shared pins and changed-file grouping come from awui-view;
//! no file is read directly and every mutation is a server-approved review-thread operation.
use crate::app::{App, PaneKey, WorkView};
use crate::config::Draft;
use crate::text::{bold, clip, span};
use crate::theme::Role;
use awui_client::{DiffLine, ReviewThread, ReviewThreadStatus};
use awui_view::atui_review::{GAP_LINES_MAX, ReviewRow, first_stop, gap_span, move_cursor, move_file, nearest_gap, open_gaps, review_rows, window_start};
use awui_view::review::{FileChanges, LineOrigin, collect_changes, group_marks};
use std::collections::{BTreeMap, BTreeSet};
use std::time::Instant;

#[derive(Clone, Default)]
pub struct State {
    pub chat_id: String,
    pub workspace: String,
    pub path: String,
    pub files: Vec<FileChanges>,
    pub threads: Vec<ReviewThread>,
    pub cursor: isize,
    pub opened: BTreeMap<String, Vec<String>>,
    pub draft: Option<(String, Option<String>, Draft)>,
    pub notice: String,
    pub error: String,
    pub sent: Option<awui_client::ReviewSendResult>,
    pub marks: awui_view::review::OriginMarks,
    pub last_read: Option<Instant>,
}

impl State {
    pub fn open(app: &mut App) -> Self {
        let Some(session) = &app.session else {
            return State { chat_id: String::new(), workspace: app.work_workspace().unwrap_or_default(), path: String::new(), files: Vec::new(), threads: Vec::new(), cursor: -1, opened: BTreeMap::new(), draft: None, notice: "Open a chat first: Review reads this chat's edits.".into(), error: String::new(), sent: None, marks: Default::default(), last_read: None };
        };
        let workspace = session.value.pointer("/workspace/id").and_then(|value| value.as_str()).unwrap_or("").to_string();
        let path = session.value.pointer("/workspace/path").and_then(|value| value.as_str()).unwrap_or("").to_string();
        let files = collect_changes(&app.work_items(), &path);
        let mut state = State {
            chat_id: session.chat_id.clone(), workspace, path, threads: Vec::new(), cursor: -1,
            opened: BTreeMap::new(), draft: None, notice: String::new(), error: String::new(), sent: None, marks: Default::default(), files, last_read: None,
        };
        state.cursor = first_stop(&rows(&state));
        state.refresh(app);
        state
    }


    pub fn refresh(&mut self, app: &App) {
        if self.chat_id.is_empty() { return; }
        self.last_read = Some(Instant::now());
        match app.client.review_threads(&self.chat_id) {
            Ok(threads) => {
                self.threads = threads;
                self.error.clear();
                let moved = awui_view::review::pin_moves(&self.files, &self.threads);
                if !moved.is_empty() {
                    let moves = moved.into_iter().map(|m| serde_json::json!({"id":m.id,"line":m.line})).collect::<Vec<_>>();
                    if let Ok(response) = app.client.review_reanchor(&self.chat_id, &serde_json::json!(moves)) {
                        if response.get("moved").and_then(|m| m.as_u64()).unwrap_or(0) > 0 {
                            self.reload_threads(app);
                        }
                    }
                }
            }
            Err(error) => self.error = error.to_string(),
        }
        let present = app.client.chat_attribution(&self.chat_id).ok().and_then(|snapshot| {
            snapshot.get("paths").and_then(|paths| paths.as_array()).map(|paths| paths.iter().filter_map(|file| {
                let path = file.get("path")?.as_str()?.to_string();
                let hashes = file.get("hashes")?.as_array()?.iter().map(|hash| hash.as_str().unwrap_or("").to_string()).collect::<BTreeSet<_>>();
                Some((path, hashes))
            }).collect::<BTreeMap<_,_>>())
        });
        let raw = awui_view::review::attribute_lines(&self.files, present.as_ref());
        self.marks = group_marks(&self.files, &raw);
    }

    fn reload_threads(&mut self, app: &App) {
        if let Ok(threads) = app.client.review_threads(&self.chat_id) { self.threads = threads; }
    }

    fn begin_comment(&mut self) {
        let list = rows(self);
        let Some((_, _, key, _)) = current(&list, self.cursor) else { return };
        let existing = place_threads(self).placed.get(key).and_then(|threads| threads.iter().find(|entry| entry.thread.status == Some(ReviewThreadStatus::Open))).map(|entry| entry.thread.id.clone());
        self.draft = Some((key.clone(), existing, Draft::default()));
    }

    fn save_comment(&mut self, app: &mut App) {
        let Some((key, thread, draft)) = self.draft.take() else { return };
        let text = draft.text.trim().to_string();
        if text.is_empty() { return; }
        let Some(ReviewRow::Line { path, line, .. }) = rows(self).into_iter().find(|row| matches!(row, ReviewRow::Line { key: found, .. } if found == &key)) else { return };
        let result = if let Some(thread) = &thread { app.client.review_reply(&self.chat_id, thread, &text) } else { app.client.review_create(&self.chat_id, &awui_view::review::anchor_of(&path, &line), &text) };
        match result {
            Ok(_) => { self.notice = if thread.is_some() { "Added to the thread" } else { "Comment pinned" }.into(); self.reload_threads(app); }
            Err(error) => self.error = error.to_string(),
        }
    }

    fn resolve(&mut self, app: &mut App) {
        let Some((id, resolved)) = selected_thread_id(self) else { return };
        let next = if resolved { "open" } else { "resolved" };
        match app.client.review_status(&self.chat_id, &id, next) {
            Ok(_) => { self.notice = if resolved { "Thread reopened" } else { "Thread resolved" }.into(); self.reload_threads(app); }
            Err(error) => self.error = error.to_string(),
        }
    }

    fn delete(&mut self, app: &mut App) {
        let Some((id, _)) = selected_thread_id(self) else { return };
        match app.client.review_delete(&self.chat_id, &id) {
            Ok(()) => { self.notice = "Thread deleted".into(); self.reload_threads(app); }
            Err(error) => self.error = error.to_string(),
        }
    }

    fn send(&mut self, app: &mut App) {
        if self.threads.iter().all(|thread| thread.status != Some(ReviewThreadStatus::Open)) { self.notice = "There are no open comments to send".into(); return; }
        let placed = place_threads(self);
        let stale = placed.placed.values().flatten().chain(placed.detached.iter()).filter(|entry| entry.stale).map(|entry| entry.thread.id.clone()).collect::<Vec<_>>();
        match app.client.review_send(&self.chat_id, &stale) {
            Ok(sent) => {
                self.notice = format!("Sent {} {} to this chat", sent.sent, if sent.sent == 1 { "comment" } else { "comments" });
                self.sent = Some(sent);
                self.reload_threads(app);
            }
            Err(error) => self.error = error.to_string(),
        }
    }
}

fn selected_thread_id(state: &State) -> Option<(String, bool)> {
    let key = rows(state).into_iter().nth(state.cursor.max(0) as usize).and_then(|row| match row { ReviewRow::Line { key, .. } => Some(key), _ => None })?;
    let thread = place_threads(state).placed.get(&key)?.first()?.thread.clone();
    Some((thread.id, thread.status == Some(ReviewThreadStatus::Resolved)))
}

fn place_threads(state: &State) -> awui_view::review::PlacedThreads { awui_view::review::place_threads(&state.files, &state.threads) }

fn expand(state: &mut State, app: &App) {
    let rows = rows(state);
    let at = nearest_gap(&rows, state.cursor);
    let span = (at >= 0).then(|| gap_span(&rows, at as usize)).flatten();
    let Some(ReviewRow::Line { path, key, .. }) = (at >= 0).then(|| rows.get(at as usize)).flatten() else { state.notice = "No hidden lines to show here".into(); return };
    let Some(span) = span else { return };
    let (path, key) = (path.clone(), key.clone());
    match app.client.project_file(&state.workspace, &path) {
        Ok(file) => {
            let Some(text) = file.get("text").and_then(|text| text.as_str()) else { state.notice = "That file is not text".into(); return };
            let lines = text.split('\n').skip(span.from.saturating_sub(1) as usize).take(span.count.min(GAP_LINES_MAX)).map(str::to_string).collect::<Vec<_>>();
            if lines.is_empty() { state.notice = "The file is shorter now; those lines are gone".into(); }
            else { state.opened.insert(key, lines); }
        }
        Err(_) => state.notice = "Could not read the file".into(),
    }
}

pub fn handle(app: &mut App, key: PaneKey) {
    let Some(mut state) = (match app.work_pane.take() { Some(crate::app::WorkPane::Review(state)) => Some(state), other => { app.work_pane = other; None } }) else { return };
    if let Some((_, _, draft)) = &mut state.draft {
        match key {
            PaneKey::Close => { state.draft = None; }
            PaneKey::Activate => state.save_comment(app),
            PaneKey::Character(ch) => draft.insert(ch),
            PaneKey::Space => draft.insert(' '),
            PaneKey::Backspace => draft.backspace(),
            PaneKey::Delete => draft.delete(),
            PaneKey::Left => draft.left(),
            PaneKey::Right => draft.right(),
            _ => {}
        }
    } else if matches!(key, PaneKey::Close | PaneKey::Character('q')) { return; }
    else {
        let rows = rows(&state);
        let dir = match key {
            PaneKey::Move(delta) | PaneKey::NextFile(delta) | PaneKey::NextPage(delta) => delta,
            PaneKey::Character(ch @ (']' | '[')) => if ch == ']' { 1 } else { -1 },
            PaneKey::Character(ch @ ('j' | 'k')) => if ch == 'j' { 1 } else { -1 },
            _ => 0,
        };
        let by_file = matches!(key, PaneKey::NextFile(_) | PaneKey::Character(']') | PaneKey::Character('['));
        match key {
            _ if by_file => { state.cursor = move_file(&rows, state.cursor, dir); }
            _ if dir != 0 => { state.cursor = move_cursor(&rows, state.cursor, dir); }
            PaneKey::Activate | PaneKey::Character('c') => state.begin_comment(),
            PaneKey::Character('r') => state.resolve(app),
            PaneKey::Character('x') => state.delete(app),
            PaneKey::Character('S') => state.send(app),
            PaneKey::Character('e') => expand(&mut state, app),
            _ => {}
        }
    }
    app.work_pane = Some(crate::app::WorkPane::Review(state));
}


fn rows(state: &State) -> Vec<ReviewRow> { open_gaps(&review_rows(&state.files), &state.opened) }

fn current(rows: &[ReviewRow], at: isize) -> Option<(&String, &String, &String, &DiffLine)> {
    match rows.get(at.max(0) as usize) { Some(ReviewRow::Line { path, file: _, key, line, shown, .. }) if !*shown && !matches!(line.kind.as_str(), "gap" | "hunk") => Some((path, path, key, line)), _ => None }
}

fn stale(key: &str, marks: &awui_view::review::OriginMarks) -> bool {
    let Some((tool, index)) = key.rsplit_once(':') else { return false };
    matches!(marks.by_tool.get(tool).and_then(|marks| marks.get(index)), Some(LineOrigin::Changed))
}

fn contiguous_highlights(rows: &[ReviewRow]) -> BTreeMap<String, Vec<crate::diff_words::Segment>> {
    let mut out = BTreeMap::new();
    let mut block: Vec<(String, awui_client::DiffLine)> = Vec::new();
    let flush = |block: &mut Vec<(String, awui_client::DiffLine)>, out: &mut BTreeMap<String, Vec<crate::diff_words::Segment>>| {
        let segments = crate::diff_words::paired(&awui_view::atui_review::diff_rows(&block.iter().map(|(_, line)| line.clone()).collect::<Vec<_>>()));
        for ((key, _), segments) in block.iter().zip(segments) { out.insert(key.clone(), segments); }
        block.clear();
    };
    for row in rows {
        match row {
            ReviewRow::Line { key, line, .. } if matches!(line.kind.as_str(), "ctx" | "add" | "del") => block.push((key.clone(), line.clone())),
            _ => flush(&mut block, &mut out),
        }
    }
    flush(&mut block, &mut out);
    out
}
pub fn view(app: &App) -> WorkView {
    let Some(crate::app::WorkPane::Review(state)) = &app.work_pane else { return WorkView { title: "Review changes".into(), rows: Vec::new(), footer: String::new() } };
    let mut out = Vec::new();
    if state.chat_id.is_empty() { out.push(crate::view::line(&app.theme, &[span(&state.notice, Role::Muted)])); }
    else if state.files.is_empty() { out.push(crate::view::line(&app.theme, &[span("The agent has not edited any files in this chat.", Role::Muted)])); }
    else if state.draft.is_some() {
        let Some((key, thread, draft)) = &state.draft else { return WorkView { title: "Review changes".into(), rows: out, footer: String::new() } };
        out.push(crate::view::line(&app.theme, &[bold(if thread.is_some() { "Add to the thread" } else { "What should change here?" }, Role::Accent)]));
        out.push(crate::view::line(&app.theme, &[span(&format!("Comment on {key}"), Role::Muted)]));
        out.push(crate::view::line(&app.theme, &[span(&draft.text, Role::Text)]));
        out.push(crate::view::line(&app.theme, &[span("Enter save · Esc cancel", Role::Muted)]));
    }
    if !state.files.is_empty() && state.draft.is_none() {
        let list = rows(state);
        let at = state.cursor;
        let height = 22;
        let start = window_start(list.len(), at, height);
        let highlighted = contiguous_highlights(&list);
        for (index, row) in list.iter().enumerate().skip(start).take(height) {
            match row {
                ReviewRow::File { file: _, path, added, removed } => out.push(crate::view::line(&app.theme, &[bold(path, Role::Text), span(&format!("  +{} −{}", awui_view::words::js_number_to_string(*added), awui_view::words::js_number_to_string(*removed)), Role::Muted)])),
                ReviewRow::Edit { label, .. } => out.push(crate::view::line(&app.theme, &[span(&format!("  {label}"), Role::Muted)])),
                ReviewRow::Line { file: _, path: _, key, line, shown } => {
                    if let Some(threads) = place_threads(state).placed.get(key) {
                        for entry in threads {
                            out.push(crate::view::line(&app.theme, &[span(&format!("        {} {}", if entry.thread.status == Some(ReviewThreadStatus::Resolved) { "✓" } else { "◇" }, entry.thread.notes.iter().map(|note| note.text.clone()).collect::<Vec<_>>().join(" · ")), if entry.thread.status == Some(ReviewThreadStatus::Resolved) { Role::Muted } else { Role::Warn })]));
                        }
                    }
                    let number = line.line.map(|line| format!("{line:>5}")).unwrap_or_else(|| "     ".into());
                    let mut cells = vec![span(if index as isize == state.cursor { "▌" } else { " " }, Role::Accent), span(&format!("{number} "), Role::Muted)];
                    let (sign, role) = match line.kind.as_str() { "add" => ("+", Role::Ok), "del" => ("−", Role::Danger), "gap" | "hunk" => ("⋯", Role::Muted), _ => (" ", Role::Text) };
                    cells.push(span(&format!("{sign} "), role));
                    if matches!(line.kind.as_str(), "gap" | "hunk") { cells.push(span(&line.text, Role::Muted)); }
                    else {
                        if let Some(segments) = highlighted.get(key) { cells.extend(segments.iter().map(|segment| if segment.changed { bold(&segment.text, Role::Accent) } else { span(&segment.text, Role::Text) })); }
                    }
                    if stale(key, &state.marks) { cells.push(span(" ↯ changed since", Role::Warn)); }
                    if *shown { cells.push(span("  (present file; read only)", Role::Muted)); }
                    out.push(crate::view::line(&app.theme, &cells));
                }
            }
        }
    }
    let open = state.threads.iter().filter(|thread| thread.status == Some(ReviewThreadStatus::Open)).count();
    let resolved = state.threads.len().saturating_sub(open);
    let detail = if state.chat_id.is_empty() { String::new() } else if !state.error.is_empty() { state.error.clone() } else if !state.notice.is_empty() { state.notice.clone() } else { format!("{} files · {open} open · {resolved} resolved · ↑↓ line · ]/[ file · Enter comment · r resolve · x delete · S send · Esc close", state.files.len()) };
    WorkView { title: "Review changes".into(), rows: out, footer: clip(&detail, 110) }
}

#[cfg(test)]
mod tests {
    use super::*;


    #[test]
    fn changed_files_are_drawn_with_word_highlights_and_the_line_cursor() {
        let items: Vec<awui_view::turns::ChatItem> = serde_json::from_value(serde_json::json!([
            {"kind":"user","id":"u","text":"edit this"},
            {"kind":"tool","id":"t1","name":"edit","args":"{}","output":"","truncated":false,"category":"edit","status":"done","paths":["src/main.rs"],"summary":"src/main.rs","diff":{"added":1,"removed":1,"lines":[{"kind":"del","line":1,"text":"let total = qty;"},{"kind":"add","line":1,"text":"let total = quantity;"},{"kind":"gap","line":null,"text":"2 unchanged lines"}]}}
        ])).expect("valid tool fixture");
        let files = awui_view::review::collect_changes(&items, "/tmp/project");
        let mut app = crate::app::App::recorded(serde_json::json!({}));
        for character in "hidden fixture".chars() { app.action(crate::input::Action::Character(character), 30); }
        app.work_pane = Some(crate::app::WorkPane::Review(State {
            chat_id: "recorded".into(), workspace: "proj".into(), path: "/tmp/project".into(), last_read: Some(Instant::now()),
            cursor: 2, files, ..Default::default()
        }));
        let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(100, 34)).expect("TestBackend");
        terminal.draw(|frame| crate::view::draw(frame, &mut app)).expect("draw review");
        let buffer = terminal.backend().buffer();
        let text = (0..buffer.area.height).map(|y| (0..buffer.area.width).map(|x| buffer.cell((x, y)).unwrap().symbol()).collect::<String>()).collect::<Vec<_>>().join("\n");
        assert!(text.contains("Review changes"), "{text}");
        assert!(text.contains("src/main.rs"), "{text}");
        assert!(text.contains("quantity"), "{text}");
        assert!(text.contains("2 unchanged lines"), "{text}");
        assert_eq!(app.draft().text, "hidden fixture", "pane open never changes the chat draft");
        let marked = {
            let state = match &app.work_pane { Some(crate::app::WorkPane::Review(state)) => state, _ => unreachable!() };
            contiguous_highlights(&rows(state))
        };
        assert!(marked.values().flatten().any(|segment| segment.changed && segment.text == "quantity"));
        assert!(marked.values().flatten().all(|segment| segment.text != "let total = quantity;" || !segment.changed));
        app.action(crate::input::Action::Pane(PaneKey::Move(1)), 30);
        app.action(crate::input::Action::Pane(PaneKey::Activate), 30);
        for ch in "Rename this parameter".chars() { app.action(crate::input::Action::Pane(PaneKey::Character(ch)), 30); }
        let Some(crate::app::WorkPane::Review(opened)) = &app.work_pane else { panic!("view did not open"); };
        assert!(opened.draft.is_some(), "Enter creates the line's comment form: {:?}", opened.cursor);
        terminal.draw(|frame| crate::view::draw(frame, &mut app)).expect("draw comment");
        let buffer = terminal.backend().buffer();
        let text = (0..buffer.area.height).map(|y| (0..buffer.area.width).map(|x| buffer.cell((x, y)).unwrap().symbol()).collect::<String>()).collect::<Vec<_>>().join("\n");
        assert!(text.contains("Rename this parameter"), "{text}");
        assert_eq!(app.draft().text, "hidden fixture");
        app.action(crate::input::Action::Pane(PaneKey::Close), 30);
        let Some(crate::app::WorkPane::Review(cancelled)) = &app.work_pane else { panic!("review closed too soon"); };
        assert!(cancelled.draft.is_none(), "Esc cancels the comment");
        app.action(crate::input::Action::Pane(PaneKey::Close), 30);
        assert!(app.work_pane.is_none());
    }
}
