//! The terminal Git panel, backed by the same chat-scoped routes as the reference.
//! Status is real git data, commits are explicit, and the only open-file diff is for a listed path.
use crate::app::{App, PaneKey, WorkView};
use crate::text::span;
use crate::theme::Role;
use awui_view::atui_git::{GitRow, git_rows, move_cursor, move_group, row_words, settle_cursor};
use awui_view::git_words::{GitDiffSide, GitFileState, GitStatus, branch_words, counts_line, sync_words_of};

#[derive(Clone)]
pub struct OpenDiff { pub path: String, pub side: String, pub body: Option<awui_client::GitFileDiff>, pub offset: isize }
#[derive(Clone, Default)]
pub struct State {
    pub chat_id: String,
    pub status: Option<GitStatus>,
    pub cursor: isize,
    pub message: Option<crate::config::Draft>,
    pub diff: Option<OpenDiff>,
    pub notice: String,
    pub error: String,
}

impl State {
    pub fn open(app: &App) -> Self {
        let mut state = Self { chat_id: app.session.as_ref().map(|session| session.chat_id.clone()).unwrap_or_default(), ..Default::default() };
        state.refresh(app);
        state
    }
    pub fn rows(&self) -> Vec<GitRow> { self.status.as_ref().map_or_else(Vec::new, git_rows) }
    fn current(&self) -> Option<awui_view::git_words::GroupedFile> {
        self.rows().get(self.cursor.max(0) as usize).and_then(|row| row.entry.clone())
    }
    pub fn refresh(&mut self, app: &App) {
        if self.chat_id.is_empty() { self.notice = "Open a chat first: Git reads its project".into(); return; }
        match app.client.git_status(&self.chat_id) {
            Ok(value) => {
                match serde_json::from_value(value.get("status").cloned().unwrap_or(value)) {
                    Ok(status) => {
                        self.status = Some(status);
                        self.cursor = settle_cursor(&self.rows(), self.cursor);
                        self.error.clear();
                    }
                    Err(error) => self.error = error.to_string(),
                }
            }
            Err(error) => self.error = error.to_string(),
        }
    }
    fn mutate(&mut self, app: &App, action: &str, body: serde_json::Value, success: String) {
        self.notice = format!("{action}…");
        match app.client.git_write(&self.chat_id, action, &body) {
            Ok(_) => { self.notice = success; self.message = None; self.refresh(app); }
            Err(error) => self.error = error.to_string(),
        }
    }
    fn toggle(&mut self, app: &App) {
        let Some(entry) = self.current() else { return; };
        let action = if entry.side == GitDiffSide::Staged { "unstage" } else { "stage" };
        self.mutate(app, action, serde_json::json!({"paths":[entry.file.path]}), if action == "stage" { "Staged" } else { "Unstaged" }.into());
    }
    fn all(&mut self, app: &App, action: &str) {
        let paths = self.rows().into_iter().filter_map(|row| {
            let entry = row.entry?;
            if action == "unstage" && entry.side == GitDiffSide::Staged || action == "stage" && (entry.side != GitDiffSide::Staged || entry.state == GitFileState::Conflict) { Some(entry.file.path) } else { None }
        }).collect::<Vec<_>>();
        if paths.is_empty() { self.notice = if action == "stage" { "Nothing to stage" } else { "Nothing staged" }.into(); return; }
        self.mutate(app, action, serde_json::json!({"paths":paths}), if action == "stage" { "Staged all" } else { "Unstaged all" }.into());
    }
    fn open_diff(&mut self, app: &App) {
        let Some(entry) = self.current() else { return; };
        let side = match entry.side { GitDiffSide::Staged => "staged", GitDiffSide::Unstaged => "unstaged", GitDiffSide::Untracked => "untracked" };
        let body = match app.client.git_diff(&self.chat_id, &entry.file.path, side) {
            Ok(body) => Some(body),
            Err(error) => Some(awui_client::GitFileDiff { diff: None, note: Some(error.to_string()) }),
        };
        self.diff = Some(OpenDiff { path: entry.file.path, side: side.into(), body, offset: 0 });
    }
}

pub fn handle(app: &mut App, key: PaneKey) {
    let Some(mut state) = (match app.work_pane.take() { Some(crate::app::WorkPane::Git(state)) => Some(state), other => { app.work_pane = other; None } }) else { return; };
    if let Some(diff) = &mut state.diff {
        match key {
            PaneKey::Close | PaneKey::Character('q' | 'd') => state.diff = None,
            PaneKey::Move(by) => diff.offset = (diff.offset + by as isize * 3).max(0),
            PaneKey::NextPage(by) => diff.offset = (diff.offset + by as isize * 10).max(0),
            _ => {}
        }
    } else if let Some(message) = &mut state.message {
        match key {
            PaneKey::Close => state.message = None,
            PaneKey::Activate => {
                let text = message.text.trim().to_string();
                if !text.is_empty() { state.mutate(app, "commit", serde_json::json!({"message":text}), "Committed".into()); }
            }
            PaneKey::Character(ch) => message.insert(ch),
            PaneKey::Space => message.insert(' '),
            PaneKey::Backspace => message.backspace(),
            PaneKey::Delete => message.delete(),
            PaneKey::Left => message.left(),
            PaneKey::Right => message.right(),
            _ => {}
        }
    } else if matches!(key, PaneKey::Close | PaneKey::Character('q')) { return; }
    else {
        state.notice.clear();
        state.error.clear();
        let rows = state.rows();
        match key {
            PaneKey::Pick(at) => state.cursor = at as isize,
            PaneKey::Move(by) => state.cursor = move_cursor(&rows, state.cursor, if by.abs() > 2 { by * 4 } else { by }),
            PaneKey::NextPage(by) => state.cursor = move_cursor(&rows, state.cursor, by * 4),
            PaneKey::Character(ch @ ('j' | 'k')) => state.cursor = move_cursor(&rows, state.cursor, if ch == 'j' { 1 } else { -1 }),
            PaneKey::Character(ch @ ('{' | '}' | 'n' | 'p')) => state.cursor = move_group(&rows, state.cursor, if ch == '{' || ch == 'p' { -1 } else { 1 }),
            PaneKey::Activate | PaneKey::Space => state.toggle(app),
            PaneKey::Character('a') => state.all(app, "stage"),
            PaneKey::Character('u') => state.all(app, "unstage"),
            PaneKey::Character('c') => {
                if state.status.as_ref().is_none_or(|status| status.counts.staged <= 0.0) { state.notice = "Stage a change, then commit".into(); }
                else { state.message = Some(crate::config::Draft::default()); }
            }
            PaneKey::Character('d') => state.open_diff(app),
            PaneKey::Character('r') => { state.refresh(app); state.notice = "Refreshed".into(); }
            _ => {}
        }
    }
    app.work_pane = Some(crate::app::WorkPane::Git(state));
}

/// The upstream branch and how far this one is from it.
pub fn upstream(name: Option<&str>, ahead: f64, behind: f64) -> String {
    name.map_or_else(|| "none, not pushed yet".into(), |name| format!("{name} · {}", sync_words_of(Some(name), ahead, behind)))
}

pub fn view(app: &App) -> WorkView {
    let mut page = WorkView::new("Git");
    let Some(crate::app::WorkPane::Git(state)) = &app.work_pane else { return page };
    if !state.error.is_empty() { page.note = Some((state.error.clone(), Role::Danger)); }
    else if !state.notice.is_empty() { page.note = Some((state.notice.clone(), Role::Muted)); }
    if let Some(diff) = &state.diff {
        page = WorkView::new(diff.path.clone()).keys("↑↓ scroll   Esc back");
        page.right = diff.side.to_string();
        match &diff.body {
            Some(body) => {
                for line in body.diff.iter().flat_map(|diff| &diff.lines) {
                    let (sign, role) = match line.kind.as_str() { "add" => ("+", Role::Ok), "del" => ("-", Role::Danger), _ => (" ", Role::Text) };
                    page.push(vec![span(&format!("{:>5} ", line.line.map_or_else(String::new, |line| line.to_string())), Role::Muted), span(&format!("{sign} "), role), span(&line.text, role)]);
                }
                if let Some(note) = &body.note { page.say(note, Role::Warn); }
            }
            None => { page.say("Loading the diff…", Role::Muted); }
        }
        return page;
    }
    let Some(status) = &state.status else {
        // Without a status the reason is the page.
        match page.note.take() { Some((note, role)) => { page.say(&note, role); } None => { page.say("Reading the project's status…", Role::Muted); } }
        return page.keys("r refresh   Esc back");
    };
    page.right = branch_words(status.branch.as_deref(), status.head.as_deref());
    if let Some(message) = &state.message {
        page.head("Commit message");
        page.input("", message, "What this commit does", None);
        page.blank();
        page.say(&counts_line(status.files.len(), status.counts), Role::Muted);
        return page.keys("Enter commit   Esc cancel");
    }
    page.field("Branch", &branch_words(status.branch.as_deref(), status.head.as_deref()), Role::Text);
    page.field("Upstream", &upstream(status.upstream.as_deref(), status.ahead, status.behind), Role::Text);
    page.field("Changes", &counts_line(status.files.len(), status.counts), Role::Text);
    if let Some(commit) = &status.last_commit { page.field("Last commit", &format!("{} · {}", commit.hash, commit.subject), Role::Text); }
    let rows = git_rows(status);
    if rows.is_empty() { page.blank(); page.say("Nothing to commit. The working tree is clean.", Role::Ok); }
    for (index, row) in rows.iter().enumerate() {
        let Some(entry) = &row.entry else {
            // The shared model names groups in lower case; here one heads a section.
            let mut name = row.group.to_string();
            if let Some(first) = name.get_mut(..1) { first.make_ascii_uppercase(); }
            page.head(&name);
            continue;
        };
        let (letter, path, added, removed, note) = row_words(entry);
        let role = match entry.state { GitFileState::Deleted | GitFileState::Conflict => Role::Danger, GitFileState::Added | GitFileState::Untracked => Role::Ok, _ => Role::Warn };
        if index as isize == state.cursor { page.focus = Some(page.rows.len()); }
        let facts = [note, format!("{added} {removed}").trim()].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join("  ");
        let line = page.push(vec![span(&format!("{letter} "), role), span(&path, Role::Text)]);
        line.right = Some((facts, Role::Muted));
        line.pick = Some(index);
    }
    let verb = match rows.get(state.cursor.max(0) as usize).and_then(|row| row.entry.as_ref()) { Some(entry) if entry.side == GitDiffSide::Staged => "Enter unstage   ", Some(_) => "Enter stage   ", None => "" };
    page.keys(format!("{verb}d diff   c commit   a stage all   u unstage all   {{ }} group   r refresh   Esc back"))
}

#[cfg(test)]
pub fn screen_text(terminal: &ratatui::Terminal<ratatui::backend::TestBackend>) -> String {
    let buffer = terminal.backend().buffer();
    (0..buffer.area.height).map(|y| (0..buffer.area.width).map(|x| buffer.cell((x,y)).unwrap().symbol()).collect()).collect::<Vec<String>>().join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn renders_status_and_a_local_diff_workspace() {
        let status: GitStatus = serde_json::from_value(serde_json::json!({"branch":"main","counts":{"staged":0,"changed":0,"untracked":1,"conflicts":0},"files":[{"path":"new.rs","staged":null,"unstaged":"untracked"}]})).unwrap();
        let mut app = App::recorded(serde_json::json!({}));
        app.work_pane = Some(crate::app::WorkPane::Git(State { status: Some(status), cursor: 1, ..Default::default() }));
        let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(100, 30)).unwrap();
        terminal.draw(|frame| crate::view::draw(frame, &mut app)).unwrap();
        let text = screen_text(&terminal);
        assert!(text.contains("Branch"), "{text}");
        assert!(text.contains("main"), "{text}");
        assert!(text.contains("new.rs"), "{text}");
        assert!(text.contains("Untracked"), "{text}");
        let message = crate::config::Draft::default();
        crate::git_pane::handle(&mut app, PaneKey::Character('c'));
        let Some(crate::app::WorkPane::Git(state)) = &app.work_pane else { unreachable!() };
        assert!(state.message.is_none(), "commit waits for a staged change");
        if let Some(crate::app::WorkPane::Git(state)) = &mut app.work_pane { state.message = Some(message); }
        terminal.draw(|frame| crate::view::draw(frame, &mut app)).unwrap();
        assert!(screen_text(&terminal).contains("Commit message"));
    }
}
