//! The live client state and its server calls. The terminal shell translates events
//! to `Action`s; ready-state decisions stay separate from asynchronous server work.
use std::collections::HashSet;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use crate::input::KeyState;
use awui_view::fold::{Folded, fold};
use awui_view::model::{RequestKind, Step};
use awui_view::session::{Answer, Session};
use awui_client::{Client, SessionsOverview};
use crate::picker::{Picker, PickerKind};
#[cfg(test)]
use serde_json::Value;
use crate::config::{Draft, request_status};
use crate::input::{Action, Focus, Status};
use crate::sidebar::{Row, rows as sidebar_rows};
use crate::theme::Theme;
use crate::transcript::{Visible, flat, turn};
use crate::vim::Vim;

pub struct App {
    pub base: String,
    pub client: Client,
    pub theme: Theme,
    /// The project opened at startup is kept even though /api/sessions lists only projects with sessions.
    pub workspace_id: Option<String>,
    pub overview: SessionsOverview,
    pub rows: Vec<Row>,
    pub selected: usize,
    pub selected_session: Option<String>,
    pub sidebar_scroll: u16,
    /// The drawn transcript width, viewport height and sidebar height, not the whole terminal.
    pub viewport: (usize, u16, u16),
    pub session: Option<Session>,
    pub folded: Option<Folded>,
    pub open: HashSet<String>,
    pub selected_process: usize,
    pub focus: Focus,
    pub scroll: u16,
    pub follow: bool,
    pub notice: String,
    pub picker: Option<Picker>,
    pub show_help: bool,
    /// The lowest visible help row when the table is taller than its popup.
    pub help_scroll: u16,
    last_list: Instant,
    pub quit: bool,
    pub composer: crate::composer::Composer,
    pub vim: Vim,
    pub leader: bool,
}

impl App {
    pub fn connect(base: &str) -> Result<App, String> {
        let client = Client::new(base).map_err(|error| error.to_string())?;
        let current = std::env::current_dir().map_err(|error| error.to_string())?;
        let opened = client.open_workspace(&current.to_string_lossy()).map_err(|error| error.to_string())?;
        let mut overview = client.sessions().map_err(|error| error.to_string())?;
        if !overview.workspaces.iter().any(|workspace| workspace.id == opened.id) { overview.workspaces.push(opened); }
        // Theme failure is not a chat failure: every colour role has a default.
        let theme = Theme::from_server(client.theme().ok().as_ref());
        Ok(Self::new(base.into(), client, overview, theme, String::new()))
    }

    pub fn new(base: String, client: Client, overview: SessionsOverview, theme: Theme, notice: String) -> App {
        let rows = sidebar_rows(&overview, now_ms());
        let selected_session = rows.first().map(|row| row.session.id.clone());
        App { base, client, theme, workspace_id: overview.workspaces.first().map(|workspace| workspace.id.clone()), overview, rows, selected: 0, selected_session, sidebar_scroll: 0, viewport: (80, 20, 20), session: None, folded: None, open: HashSet::new(), picker: None, show_help: false, help_scroll: 0, selected_process: 0, focus: Focus::Composer, scroll: 0, follow: true, notice, last_list: Instant::now(), composer: crate::composer::Composer::default(), vim: Vim::new(crate::vim::KeybindStyle::Emacs), leader: false, quit: false }
    }

    #[cfg(test)]
    pub fn recorded(value: Value) -> App {
        let app = Self::new("http://127.0.0.1:9".into(), Client::new("http://127.0.0.1:9").expect("valid test URL"), serde_json::from_value(serde_json::json!({})).expect("empty listing"), Theme::default(), String::new());
        app.apply_record(value)
    }

    #[cfg(test)]
    pub fn apply_record(mut self, value: Value) -> Self { self.folded = Some(fold(&value)); self }

    fn refresh_rows(&mut self) -> Result<(), String> {
        self.overview = self.client.sessions().map_err(|error| error.to_string())?;
        self.rows = sidebar_rows(&self.overview, now_ms());
        self.selected = self.selected_session.as_ref().and_then(|id| self.rows.iter().position(|row| &row.session.id == id)).unwrap_or_else(|| self.selected.min(self.rows.len().saturating_sub(1)));
        self.remember_selection();
        Ok(())
    }

    pub fn tick(&mut self) {
        self.recompute(false);
        if self.last_list.elapsed() >= Duration::from_secs(4) {
            self.last_list = Instant::now();
            if let Err(error) = self.refresh_rows() { self.notice = error; }
        }
    }
    /// One draft and caret: view code reads this especially for its ghost text and scroll calculation.
    pub fn draft(&self) -> &Draft { &self.composer.draft }

    fn edit(&mut self, edit: crate::composer::EditAction) {
        use crate::composer::EditAction::*;
        match edit {
            History(up) => {
                let items = self.session.as_ref().and_then(|session| session.value.get("items").cloned()).and_then(|value| serde_json::from_value::<Vec<awui_client::ChatItem>>(value).ok()).unwrap_or_default();
                self.composer.history(&items, up);
            }
            Move(delta) => { self.composer.move_file(delta); self.composer.move_command(delta); }
            Newline => self.composer.newline(),
            Indent(outdent) => { self.composer.indent(outdent); }
            Complete(tab) => {
                if !self.composer.file_menu().is_empty() { self.composer.choose_file(); }
                else if !self.composer.complete_command(tab) { self.enter(self.viewport.1 as usize); }
            }
            Dismiss => {
                if (!self.composer.file_menu().is_empty() || self.composer.mention().is_some()) && !self.composer.files.dismissed { self.composer.files.dismissed = true; }
                else if self.composer.slash_menu(false).is_some() { self.composer.commands_dismissed = true; }
                else if self.vim.style == crate::vim::KeybindStyle::Vim { self.vim.to_normal(); self.notice = crate::vim::VIM_HELP.into(); }
            }
            ToggleStyle => self.toggle_style(),
        }
    }

    pub fn toggle_style(&mut self) {
        self.vim.pending.clear();
        self.leader = false;
        self.show_help = false;
        self.vim.style = if self.vim.style == crate::vim::KeybindStyle::Vim { crate::vim::KeybindStyle::Emacs } else { crate::vim::KeybindStyle::Vim };
        self.vim.mode = if self.vim.style == crate::vim::KeybindStyle::Vim { crate::vim::Mode::Normal } else { crate::vim::Mode::Insert };
        self.notice = if self.vim.style == crate::vim::KeybindStyle::Vim { crate::vim::VIM_HELP.into() } else { "Emacs keybinds: ordinary typing; v switches back to vim".into() };
    }

    /// Refresh only newly requested @ queries; no file is read in the terminal.
    pub fn update_assist(&mut self) {
        let Some(workspace) = self.session.as_ref().and_then(|session| session.value.pointer("/workspace/id").and_then(serde_json::Value::as_str)).map(String::from).or_else(|| self.workspace_id.clone()) else { return };
        crate::assist::workspace(&mut self.composer, &self.client, &workspace);
    }


    pub fn recompute(&mut self, force: bool) {
        let mut changed = force;
        let mut note = None;
        if let Some(session) = &mut self.session {
            changed |= session.drain();
            if !session.note.is_empty() { note = Some(session.note.clone()); }
        }
        if changed { self.folded = self.session.as_ref().map(|session| fold(&session.value)); }
        if let Some(note) = note { self.notice = note; }
    }

    pub fn action(&mut self, action: Action, _viewport_height: usize) {
        let edit = matches!(&action, Action::Character(_) | Action::Paste(_) | Action::Backspace | Action::Delete | Action::Left | Action::Right | Action::Composer(_));
        let scrolling = matches!(&action, Action::Scroll(_));
        let bottom = matches!(&action, Action::Scroll(_)).then(|| self.visible_scroll(self.viewport.1 as usize, self.viewport.0));
        match action {
            Action::None => {}
            Action::PickerPrevious => if let Some(picker) = &mut self.picker { picker.previous(); },
            Action::PickerNext => if let Some(picker) = &mut self.picker { picker.next(); },
            Action::PickerAccept => self.accept_picker(),
            Action::CloseOverlay => { self.picker = None; self.show_help = false; self.help_scroll = 0; }
            Action::OpenPicker(kind) => self.open_picker(kind),
            Action::Help => { self.show_help = true; self.help_scroll = 0; }
            Action::HelpScroll(lines) => self.help_scroll = self.help_scroll.saturating_add_signed(lines.clamp(i16::MIN as i32, i16::MAX as i32) as i16).min(crate::input::bindings().len().saturating_sub(1) as u16),
            Action::Quit => self.quit = true,
            Action::FocusNext => self.next_focus(),
            Action::FocusBack => self.focus = Focus::Composer,
            Action::Previous(_) => self.move_selection(-1),
            Action::Next(_) => self.move_selection(1),
            Action::Open(index) => { self.selected = index.min(self.rows.len().saturating_sub(1)); self.remember_selection(); self.open_selected(); },
            Action::New => self.new_chat(),
            Action::Enter => self.enter(_viewport_height),
            Action::Space => self.toggle_process(),
            Action::Character(character) => self.composer.insert(character),
            Action::Backspace => self.composer.backspace(),
            Action::Delete => self.composer.delete(),
            Action::Left => self.composer.left(),
            Action::Right => self.composer.right(),
            Action::Home => { self.follow = false; self.scroll = 0; },
            Action::Paste(text) => self.composer.paste(&text),
            Action::Composer(edit) => self.edit(edit),
            Action::Scroll(lines) => { let previous = if self.follow { bottom.unwrap_or(0) } else { self.scroll }; self.follow = false; self.scroll = previous.saturating_add_signed(lines.clamp(i16::MIN as i32, i16::MAX as i32) as i16); },
            Action::Bottom => { self.follow = true; self.scroll = 0; },
            Action::Stop => self.stop(),
            Action::Approve => self.answer(Answer::Approve),
            Action::Deny => self.answer(Answer::Deny),
            Action::Choice(index) => {
                let choices = self.request_choices();
                if let Some(choice) = choices.get(index.saturating_sub(1)).cloned() { self.answer(Answer::Choice(choice)); }
            }
            Action::ProcessPrevious => { self.selected_process = self.selected_process.saturating_sub(1); self.follow = true; }
            Action::ProcessNext => { self.selected_process = (self.selected_process + 1).min(self.process_ids().len().saturating_sub(1)); }
        }
        if scrolling {
            // Reaching bottom re-engages follow only after a deliberate scroll.
            self.follow = self.visible_scroll(self.viewport.1 as usize, self.viewport.0) == self.transcript(self.viewport.0).len().saturating_sub(self.viewport.1 as usize) as u16;
        }
        if edit { self.update_assist(); }
    }

    pub fn status(&self) -> Status {
        let request = self.folded.as_ref().and_then(|folded| folded.requests.first());
        Status { working: self.folded.as_ref().is_some_and(|folded| folded.working), approval: request.is_some(), choices: request_status(request) }
    }
    fn chat_config(&self) -> Option<awui_client::ChatConfig> {
        self.session.as_ref().and_then(|session| session.value.get("config")).cloned().and_then(|value| serde_json::from_value(value).ok())
    }

    pub fn open_picker(&mut self, kind: PickerKind) {
        self.picker = self.chat_config().and_then(|config| Picker::from_config(&config, kind));
        if self.picker.is_none() {
            let why = if self.session.is_none() { "Open a chat first." } else { "This chat offers no choices for that setting." };
            self.notice = why.into();
        }
    }

    pub fn accept_picker(&mut self) {
        let Some(picker) = self.picker.take() else { return };
        let Some(patch) = picker.patch() else { return };
        let Some(session) = &self.session else { return };
        match session.patch_config(patch) {
            Ok(()) => { self.notice.clear(); self.recompute(true); },
            Err(error) => self.notice = format!("Could not change that: {error}"),
        }
    }
    pub fn overlay(&self) -> bool { self.picker.is_some() || self.show_help }
    pub fn key_state(&self) -> KeyState {
        KeyState { insert_mode: self.vim.style == crate::vim::KeybindStyle::Vim && self.vim.mode == crate::vim::Mode::Insert, focus: self.focus, has_chat: self.session.is_some(), draft_empty: self.draft().text.is_empty(), overlay: if self.picker.is_some() { crate::input::Overlay::Picker } else if self.show_help { crate::input::Overlay::Help } else { crate::input::Overlay::None },
        has_models: self.session.as_ref().is_some_and(|session| session.value.pointer("/config/models").and_then(serde_json::Value::as_array).is_some_and(|entries| !entries.is_empty())),
        has_permission_modes: self.session.as_ref().is_some_and(|session| session.value.pointer("/config/permissionModes").and_then(serde_json::Value::as_array).is_some_and(|entries| !entries.is_empty())),
        has_effort: self.session.as_ref().is_some_and(|session| session.value.pointer("/config/thinkingLevels").and_then(serde_json::Value::as_array).is_some_and(|entries| !entries.is_empty())) }
    }

    pub fn transcript(&self, width: usize) -> Vec<Visible> {
        let Some(folded) = &self.folded else { return vec![Visible::plain(crate::text::span("Choose a session with Tab, ↑/↓ and Enter. Or create a chat there.", crate::theme::Role::Muted))] };
        if folded.title.is_empty() && folded.turns.is_empty() { return vec![Visible::plain(crate::text::span("What should the agent do? Type a prompt and press Enter.", crate::theme::Role::Muted))]; }
        let selected = if self.focus == Focus::Processes { self.selected_process_id() } else { None };
        flat(&folded.turns, &self.open, width, selected.as_deref())
    }
    pub fn visible_scroll(&self, height: usize, width: usize) -> u16 {
        let total = self.transcript(width).len();
        let bottom = total.saturating_sub(height) as u16;
        // The stored offset is the first visible row; positive deltas move toward the bottom.
        if self.follow { bottom } else { self.scroll.min(bottom) }
    }

    fn next_focus(&mut self) {
        self.focus = match self.focus {
            Focus::Composer => Focus::Sessions,
            Focus::Sessions if !self.process_ids().is_empty() => Focus::Processes,
            Focus::Sessions => Focus::Composer,
            Focus::Processes => Focus::Composer,
        };
        self.process_scroll();
    }

    fn enter(&mut self, _height: usize) {
        match self.focus {
            Focus::Sessions => self.open_selected(),
            Focus::Processes => self.toggle_process(),
            Focus::Composer if self.folded.as_ref().is_some_and(|folded| folded.requests.is_empty()) => self.send(),
            Focus::Composer => self.toggle_process(),
        }
    }

    fn move_selection(&mut self, delta: i32) {
        self.selected = (self.selected as i32 + delta).clamp(0, self.rows.len().saturating_sub(1) as i32) as usize;
        self.remember_selection();
        self.process_scroll();
    }

    fn process_scroll(&mut self) {
        let rendered_height = crate::view::row_before(&crate::view::session_lines(self), self.selected) as u16;
        let (_, _, visible) = self.viewport;
        self.sidebar_scroll = rendered_height.saturating_add(1).saturating_sub(visible);
        if self.selected == 0 { self.sidebar_scroll = 0; }
    }

    fn remember_selection(&mut self) { self.selected_session = self.rows.get(self.selected).map(|row| row.session.id.clone()); }

    pub fn open_selected(&mut self) {
        let Some(row) = self.rows.get(self.selected) else { return };
        let row = row.session.clone();
        let Some(workspace) = row.workspace_id.as_deref() else { self.notice = "This session names no project; it cannot be resumed here.".into(); return };
        let result = if let Some(chat) = row.live_chat_id.as_deref() { Session::open(&self.base, chat) }
            else { Session::resume(&self.base, &row.harness_id, workspace, &row.id) };
        match result {
            Ok(session) => self.set_session(session),
            Err(error) => self.notice = format!("Could not open the chat: {error}"),
        }
    }

    fn new_chat(&mut self) {
        let workspace = self.rows.get(self.selected).and_then(|row| row.session.workspace_id.clone()).or_else(|| self.workspace_id.clone());
        let Some(workspace) = workspace else { self.notice = "The server lists no project for a new chat.".into(); return };
        match Session::create(&self.base, &workspace) {
            Ok(session) => { self.selected_session = None; self.set_session(session); },
            Err(error) => self.notice = format!("Could not start a chat: {error}"),
        }
    }

    pub(crate) fn set_session(&mut self, session: Session) {
        self.folded = Some(fold(&session.value));
        self.session = Some(session);
        self.show_help = false;
        self.picker = None;
        self.open.clear();
        self.composer.clear();
        crate::assist::commands(&mut self.composer, &self.client, &self.session.as_ref().expect("opened session").chat_id);
        self.focus = Focus::Composer;
        self.follow = true;
        self.scroll = 0;
        self.selected_process = 0;
        self.notice.clear();
    }

    fn send(&mut self) {
        if self.session.is_none() { self.new_chat(); }
        let Some(session) = &self.session else { return };
        if self.draft().text.trim().is_empty() { self.notice = "Type a prompt first.".into(); return; }
        let text = std::mem::take(&mut self.composer.draft.text);
        match session.send(&text) {
            Ok(()) => { self.composer.clear(); self.notice.clear(); },
            Err(error) => { self.composer.draft.cursor = text.len(); self.composer.draft.text = text; self.notice = format!("Could not send: {error}"); },
        }
    }

    fn stop(&mut self) {
        let Some(session) = &self.session else { return };
        if let Err(error) = session.stop() { self.notice = format!("Could not stop: {error}"); }
    }

    fn request_choices(&self) -> Vec<String> {
        match self.folded.as_ref().and_then(|folded| folded.requests.first()).map(|request| &request.kind) {
            Some(RequestKind::Question { choices }) => choices.clone(),
            _ => Vec::new(),
        }
    }

    fn answer(&mut self, answer: Answer) {
        let Some(request) = self.folded.as_ref().and_then(|folded| folded.requests.first()) else { return };
        let Some(session) = &self.session else { return };
        if let Err(error) = session.answer(&request.id, answer) { self.notice = format!("Could not answer: {error}"); }
    }

    /// Every process head is a target, including the currently streaming turn.
    fn process_heads(&self) -> Vec<String> {
        self.folded.as_ref().map(|folded| folded.turns.iter().filter_map(|turn| turn.process.as_ref().map(|process| process.id.clone())).collect()).unwrap_or_default()
    }

    pub fn latest_process(&self) -> Option<String> { self.process_heads().last().cloned() }

    pub fn process_ids(&self) -> Vec<String> {
        let Some(folded) = &self.folded else { return Vec::new() };
        let mut ids = Vec::new();
        for process in folded.turns.iter().filter_map(|turn| turn.process.as_ref()) {
            ids.push(process.id.clone());
            if !self.open.contains(&process.id) { continue; }
            ids.extend(process.steps.iter().filter_map(|step| match step {
                Step::Tool(call) if call.has_body() => Some(call.id.clone()),
                Step::Thought { id, .. } => Some(id.clone()),
                _ => None,
            }));
        }
        ids
    }

    fn toggle_process(&mut self) {
        let (id, is_head) = if self.focus == Focus::Processes {
            let ids = self.process_ids();
            let Some(id) = ids.get(self.selected_process).cloned() else { self.focus = Focus::Composer; return };
            let is_head = self.is_process_head(&id);
            (id, is_head)
        } else {
            let Some(id) = self.latest_process() else { return };
            (id, true)
        };
        let was_open = self.open.contains(&id);
        if was_open { self.open.remove(&id); } else { self.open.insert(id.clone()); }
        if is_head {
            // Closing the head closes its body too; reopening cannot expose a stale selection.
            if was_open { self.close_process(&id); } else { self.open.insert(id.clone()); }
            self.focus = if was_open { Focus::Composer } else { Focus::Processes };
            self.selected_process = 0;
        }
        self.follow = true;
    }


    pub fn selected_process_id(&self) -> Option<String> { (self.focus == Focus::Processes).then(|| self.process_ids().get(self.selected_process).cloned()).flatten() }
    /// Reveal the focused call as its body opens; a one-line head does not hide it below the pane.
    pub fn ensure_process_visible(&mut self) {
        if self.focus != Focus::Processes { return; }
        let (width, height, _) = self.viewport;
        let lines = self.transcript(width);
        let Some(position) = lines.iter().rposition(|line| line.process.as_deref() == self.selected_process_id().as_deref()) else { return };
        let total = lines.len().saturating_sub(height as usize);
        let wanted = position.saturating_sub((height as usize).saturating_sub(2));
        self.follow = false;
        self.scroll = wanted.min(total) as u16;
    }
    fn is_process_head(&self, id: &str) -> bool { self.process_heads().iter().any(|head| head == id) }

    /// Retain independent folds in the other turns when one process closes.
    pub(crate) fn close_process(&mut self, id: &str) {
        if let Some(process) = self.folded.as_ref().and_then(|folded| folded.turns.iter().filter_map(|turn| turn.process.as_ref()).find(|process| process.id == id)) {
            for step in &process.steps {
                match step {
                    Step::Tool(call) => { self.open.remove(&call.id); }
                    Step::Thought { id, .. } => { self.open.remove(id); }
                    _ => {}
                }
            }
        }
    }
}

pub fn now_ms() -> i64 { SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as i64 }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_live_record_finds_config_and_opens_all_available_pickers() {
        use std::io::{Read, Write};
        use std::net::TcpListener;

        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("local listener");
        let base = format!("http://{}", listener.local_addr().expect("local address"));
        let body = include_str!("../../../tests/fixtures/awui-tui/picker.json");
        let response = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).into_bytes();
        let server = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().expect("accept local request");
            let mut head = [0_u8; 1024];
            let _ = socket.read(&mut head).expect("read GET");
            socket.write_all(&response).expect("return snapshot");
        });
        let some_session = Session::open(&base, "recorded");
        let recorded = App::recorded(serde_json::json!({"status":"idle","items":[]}));
        server.join().expect("server thread");
        let mut app = App { session: Some(some_session.expect("test session")), ..recorded };
        app.open_picker(super::PickerKind::Model);
        assert_eq!(app.picker.as_ref().map(|p| p.choices.len()), Some(5));
        app.open_picker(super::PickerKind::Permission);
        assert_eq!(app.picker.as_ref().map(|p| p.choices.len()), Some(3));
        app.open_picker(super::PickerKind::Effort);
        assert_eq!(app.picker.as_ref().map(|p| p.choices.len()), Some(3));
    }
    #[test]
    fn process_open_select_then_fold_and_scrolling_stays_bounded() {
        let value = serde_json::from_str(include_str!("../../../tests/fixtures/chats/showcase.json")).unwrap();
        let mut app = App::recorded(value);
        assert!(app.selected_process_id().is_none());
        app.action(Action::Space, 20);
        let head = app.selected_process_id().expect("opened head");
        assert!(head.starts_with("process-"));
        assert_eq!(app.focus, Focus::Processes);
        app.action(Action::ProcessNext, 20);
        assert!(!app.selected_process_id().unwrap().starts_with("process-"));
        app.action(Action::Enter, 20);
        assert!(app.open.len() > 1);
        app.action(Action::ProcessPrevious, 20);
        app.action(Action::Enter, 20);
        assert!(app.open.is_empty(), "after closing head: {:?}", app.open);
        assert_eq!(app.focus, Focus::Composer);
        app.action(Action::Space, 20);
        app.action(Action::ProcessNext, 20);
        app.action(Action::ProcessNext, 20);
        app.action(Action::Enter, 20);
        app.action(Action::Home, 20);
        assert_eq!(app.visible_scroll(3, 64), 0);
        app.action(Action::Scroll(1), 20);
        assert_eq!(app.visible_scroll(3, 64), 1);
        app.action(Action::Scroll(-1), 20);
        assert_eq!(app.visible_scroll(3, 64), 0);
        app.action(Action::Bottom, 20);
        assert!(app.visible_scroll(3, 64) > 0);
        app.action(Action::Scroll(10), 20);
        assert_eq!(app.visible_scroll(3, 64), app.transcript(64).len().saturating_sub(3) as u16);
    }

    #[test]
    fn paused_transcript_scroll_survives_streaming_growth() {
        let mut app = App::recorded(serde_json::json!({
            "items":[{"kind":"user","id":"u1","text":"begin","at":1},{"kind":"tool","id":"t1","category":"command","name":"bash","status":"running"},
                     {"kind":"assistant","id":"a1","text":"a long line of text repeated many times a long line of text","streaming":true}],"status":"running"
        }));
        app.viewport = (48, 3, 20);
        assert!(app.follow);
        app.action(Action::Scroll(-2), 3);
        let offset = app.visible_scroll(3, 48);
        assert!(!app.follow);
        app.folded = Some(fold(&serde_json::json!({
            "items":[{"kind":"user","id":"u1","text":"begin","at":1},
                     {"kind":"tool","id":"t1","category":"command","name":"bash","status":"running"},
                     {"kind":"user","id":"u2","text":"new streamed turn much later","at":2},
                     {"kind":"assistant","id":"a1","text":"another long line of output which wraps with a hanging indent once the row ends","streaming":true}],"status":"running"
        })));
        assert!(!app.follow);
        assert_eq!(app.visible_scroll(3, 48), offset);
        app.action(Action::Bottom, 3);
        assert!(app.follow);
        assert_eq!(app.visible_scroll(3, 48), app.transcript(48).len().saturating_sub(3) as u16);
        app.action(Action::Scroll(i32::MIN), 3);
        assert!(app.visible_scroll(3, 48) <= app.transcript(48).len().saturating_sub(3) as u16);
        app.action(Action::Bottom, 3);
        app.action(Action::Scroll(i32::MAX), 3);
        assert!(app.visible_scroll(3, 48) <= app.transcript(48).len().saturating_sub(3) as u16);
    }
}
