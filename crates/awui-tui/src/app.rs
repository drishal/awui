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
use serde_json::Value;
use crate::config::Draft;
use crate::input::{Action, Focus, Route, Status};
use awui_view::sidebar_nav::SidebarRow;
use crate::theme::Theme;
use crate::transcript::Visible;
use crate::vim::Vim;
use std::cell::RefCell;
use std::rc::Rc;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WorkPaneKind {
    Review,
    Git,
    Github,
    Info,
    Active,
    Terminal,
    File(String),
    Request(crate::request_pane::Pane),
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PaneKey { /** A click on this row of the pane's list. */ Pick(usize), Newline, Close, Move(i32), NextFile(i32), NextPage(i32), Activate, Character(char), Space, Backspace, Delete, Left, Right }
pub use crate::page::WorkView;
pub enum WorkPane {
    Review(crate::review::State),
    Git(crate::git_pane::State),
    Github(crate::github_pane::State),
    Info(crate::workview::info::State),
    Active(crate::workview::active::State),
    Terminal(crate::workview::terminal::State),
    Files(crate::workview::files::State),
    Request(crate::request_pane::Pane),
    Answer(crate::request_answer::State),
}
pub struct TabLive {
    pub session: Session,
    pub open: HashSet<String>,
    pub composer: crate::composer::Composer,
    pub scroll: usize,
    pub follow: bool,
    pub find: Option<crate::find::Find>,
}

/// One turn's rendered rows and the look inputs they were built from.
struct CachedTurn {
    rows: Vec<Visible>,
    width: usize,
    links: bool,
    actions: Option<Vec<(char, &'static str)>>,
    open: Vec<(String, bool)>,
    base: Option<String>,
    chat: Option<String>,
    images: Option<(u64, bool)>,
    file_links: bool,
}

/// Cached image references for the open chat, refreshed only for the item suffix that changed.
struct ImageRefsCache {
    chat: String,
    items_len: usize,
    refs: Vec<crate::images::Reference>,
}

/// The drawn transcript rows and what they were built from. The same chat drawn at the same width
/// and folds reuses them instead of rebuilding every turn's wrapped Markdown several times a frame.
pub struct TranscriptCache {
    revision: u64,
    width: usize,
    open: HashSet<String>,
    picked: Option<(usize, Vec<(char, &'static str)>)>,
    icons: crate::icons::Set,
    thoughts: bool,
    links: bool,
    images: u64,
    workspace: String,
    base: String,
    chat: String,
    lines: Rc<Vec<Visible>>,
    turn_revision: u64,
    turns: Vec<CachedTurn>,
}

/// The sidebar's earliest next age-label boundary, so each frame between boundaries needs no scan.
#[derive(Default)]
struct SidebarAgeDeadline {
    computed_at_ms: Option<i64>,
    deadline_ms: Option<i64>,
}

pub struct App {
    pub tabs: awui_view::tabs::TabState,
    pub live: std::collections::HashMap<String, TabLive>,
    pub tab_counter: u64,
    pub tab_id: String,
    pub palette: Option<crate::palette::Palette>,
    pub find: Option<crate::find::Find>,
    pub work_pane: Option<WorkPane>,
    pub sidebar_visible: bool,
    /// Whether the last frame was wide enough for the sidebar to stand beside the chat, and what the wide layout showed.
    pub wide: Option<bool>,
    pub sidebar_kept: bool,
    pub work_expanded: bool,
    /// Where the open work page is scrolled to.
    pub page: RefCell<crate::page::At>,
    /// The active leader surface. Vim's `C-x v` / `SPC v` and the shared C-x table share this flag.
    pub leader: bool,
    pub sidebar_folds: HashSet<String>,
    pub sidebar_view: crate::sidebar_nav::View,
    /// How many rows of a long list are paged out.
    pub(crate) sidebar_limit: usize,
    pub base: String,
    pub client: Client,
    pub theme: Theme,
    pub icons: crate::icons::Set,
    /// The project opened at startup is kept even though /api/sessions lists only projects with sessions.
    pub workspace_id: Option<String>,
    pub overview: SessionsOverview,
    pub rows: Vec<SidebarRow>,
    /// The cached sidebar line model and parsed age timestamps, rebuilt with `rows`.
    sidebar_lines: Vec<crate::sidebar::Line>,
    sidebar_times: Vec<Option<i64>>,
    sidebar_age_refresh: RefCell<SidebarAgeDeadline>,
    pub selected: usize,
    pub selected_session: Option<String>,
    pub sidebar_scroll: u16,
    /// The drawn transcript width, viewport height and sidebar height, not the whole terminal.
    pub viewport: (usize, u16, u16),
    pub session: Option<Session>,
    pub git: Option<awui_view::git_words::GitStatus>,
    /// Whether thoughts are shown. C-t flips it for the whole chat; one thought can differ (`turn_cards::thought_shown`).
    pub thoughts_open: bool,
    /// The saved reading-column choice. Unknown server words keep the comfortable rendering.
    pub chat_width: Option<awui_view::chat_width::ChatWidth>,
    pub folded: Option<Folded>,
    pub open: HashSet<String>,
    pub selected_process: usize,
    pub focus: Focus,
    pub scroll: usize,
    pub follow: bool,
    /// The turn C-x R selected, by its place in the chat.
    pub selected_turn: usize,
    /// The request given the keys although a draft was being typed when it came.
    pub armed: Option<String>,
    /// What a click does where, front-most last. Filled again by every draw.
    pub hits: RefCell<Vec<(ratatui::layout::Rect, Action)>>,
    /// No blinking activity mark. `NO_MOTION` sets it for good; the palette toggles and saves it.
    pub reduced_motion: bool,
    /// The choice under the request card's arrows, reset when the request is answered.
    pub request_selection: usize,
    pub notice: String,
    pub picker: Option<Picker>,
    pub handoff: Option<crate::handoff::State>,
    pub voice: crate::voice::State,
    pub show_help: bool,
    /// The lowest visible help row when the table is taller than its popup.
    pub help_scroll: u16,
    last_list: Instant,
    pub quit: bool,
    pub composer: crate::composer::Composer,
    pub declined: awui_view::suggestion::Declined,
    pub vim: Vim,
    pub boot: Option<awui_client::Bootstrap>,
    /// A full-pane owned feature never replaces the chat's own streaming state.
    pub pane: Option<crate::panes::PaneKind>,
    pub pane_delegated: Option<crate::delegated::Delegated>,
    pub board: Option<crate::board::Board>,
    pub rooms: Option<crate::board::Rooms>,
    pub team: Option<crate::team::Team>,
    pub undo: Option<crate::undo::Undo>,
    pub undo_receipt: Option<crate::undo::UndoReceipt>,
    pub images: crate::images::Store,
    pub links: crate::links::LinkSetting,
    pub link_cells: Vec<crate::links::Hot>,
    /// Set when the drawn state changed; the event loop draws once and clears it.
    pub dirty: bool,
    pub last_draw: Instant,
    /// When the drawn frame goes stale by itself (a spinner's next phase, a clock's next second), fixed as it is drawn.
    pub next_frame: Option<Instant>,
    pub transcript_cache: RefCell<Option<TranscriptCache>>,
    image_refs: RefCell<Option<ImageRefsCache>>,
    pub git_rx: Option<std::sync::mpsc::Receiver<(String, Option<awui_view::git_words::GitStatus>)>>,
    pub rows_rx: Option<std::sync::mpsc::Receiver<Result<SessionsOverview, String>>>,
    /// Whether `later` uses workers. The terminal turns it on; a fixture's reads answer in place.
    pub background: bool,
    later: Vec<Later>,
    /// The notice that said the server is out of reach, taken back once it answers.
    outage: String,
}

/// One read nobody is waiting for: its key, and the step that applies its answer once it is there (true when it is over).
struct Later { key: &'static str, poll: Box<dyn FnMut(&mut App) -> bool> }

impl App {
    /// The view overview is converted at the App's data boundaries, not lazily during a render.
    pub fn view_overview(&self) -> awui_view::session_groups::SessionsOverview {
        let sessions = self.rows.iter().filter_map(|row| row.session()).cloned().collect();
        awui_view::session_groups::SessionsOverview { workspaces: self.overview.workspaces.clone(), sessions, ..Default::default() }
    }

    /// Open a real session by id, including a Team thread outside the scoped sidebar.
    pub fn open_external(&mut self, harness: &str, workspace: &str, session: &str, live: Option<&str>) -> Result<(), String> {
        let beside = !self.blank();
        self.stash_tab();
        let result = live.map_or_else(|| Session::resume(&self.base, harness, workspace, session), |chat| Session::open(&self.base, chat));
        match result { Ok(session) => { self.set_session_in_tab(session, beside); Ok(()) }, Err(error) => { if self.session.is_none() { self.restore_tab(); } Err(error) } }
    }

    pub fn open_row_by_id(&mut self, id: &str, new_tab: bool) { self.open_session_by_id(id, new_tab); }
    pub fn connect(base: &str) -> Result<App, String> {
        Self::connect_project(std::env::current_dir().map_err(|error| error.to_string())?, base)
    }

    pub fn connect_project(current: std::path::PathBuf, base: &str) -> Result<App, String> {
        let client = Client::new(base).map_err(|error| error.to_string())?;
        let current = awui_core::platform::real_path(&current).map_err(|error| error.to_string())?;
        let opened = client.open_workspace(&current.to_string_lossy()).map_err(|error| error.to_string())?;
        let overview = client.sessions().map_err(|error| error.to_string())?;
        // Theme failure is not a chat failure: every colour role has a default.
        let theme = Theme::from_server(client.theme().ok().as_ref());
        let settings = client.settings().ok();
        let chat_width = settings.as_ref().and_then(|settings| match settings.values.chat_width { Some(awui_client::ChatWidth::Wide) => Some(awui_view::chat_width::ChatWidth::Wide), Some(awui_client::ChatWidth::Full) => Some(awui_view::chat_width::ChatWidth::Full), _ => None });
        let boot = client.bootstrap().ok();
        let voice_language = settings.map(|settings| settings.values.voice_language);
        let mut app = Self::new(base.into(), client, overview, theme, String::new());
        app.chat_width = chat_width;
        app.boot = boot;
        // The list's first project is the one last worked in, not the folder this was started from.
        app.enter_workspace(opened);
        app.selected_session = None;
        app.rebuild_rows();
        if let Some(language) = voice_language { app.voice.language = language; }
        Ok(app)
    }

    fn icon_set() -> crate::icons::Set {
        let env = awui_core::config::Env::default();
        let home = std::env::var_os("HOME").map_or_else(|| std::path::PathBuf::from("."), std::path::PathBuf::from);
        let config = awui_core::user_config::config_dir(&env, &home).and_then(|dir| awui_core::user_config::read_user_config(Some(&dir)).ok().flatten()).map(|read| read.config);
        crate::icons::Set::from_sources(config.as_ref(), std::env::var("AWUI_TUI_ICONS").ok().as_deref())
    }

    pub fn new(base: String, client: Client, overview: SessionsOverview, theme: Theme, notice: String) -> App {
        let chat_width = None;
        let mut app = App { tabs: awui_view::tabs::no_tabs(), live: std::collections::HashMap::new(), tab_counter: 0, tab_id: String::new(), palette: None, find: None, work_pane: None, page: Default::default(), sidebar_visible: true, wide: None, sidebar_kept: true, work_expanded: true, leader: false, sidebar_folds: HashSet::new(), sidebar_view: Default::default(), sidebar_limit: crate::sidebar_nav::PAGE, base, client, theme, icons: Self::icon_set(), workspace_id: overview.workspaces.first().map(|workspace| workspace.id.clone()), overview, rows: Vec::new(), sidebar_lines: Vec::new(), sidebar_times: Vec::new(), sidebar_age_refresh: RefCell::new(SidebarAgeDeadline::default()), selected: 0, selected_session: None, sidebar_scroll: 0, viewport: (80, 20, 20), session: None, git: None, thoughts_open: true, chat_width, folded: None, open: HashSet::new(), picker: None, handoff: None, voice: crate::voice::State::default(), show_help: false, help_scroll: 0, selected_process: 0, composer: crate::composer::Composer::default(), vim: Vim::new(crate::vim::KeybindStyle::Emacs), focus: Focus::Composer, scroll: 0, follow: true, selected_turn: 0, armed: None, hits: RefCell::new(Vec::new()), reduced_motion: std::env::var_os("NO_MOTION").is_some(), request_selection: 0, notice, last_list: Instant::now(), quit: false, boot: None, pane: None, pane_delegated: None, board: None, rooms: None, team: None, undo: None, undo_receipt: None, images: crate::images::Store::offline(), links: crate::links::LinkSetting::from_environment(&|name| std::env::var(name).ok()), link_cells: Vec::new(), dirty: false, last_draw: Instant::now(), next_frame: None, transcript_cache: RefCell::new(None), image_refs: RefCell::new(None), git_rx: None, rows_rx: None, background: false, later: Vec::new(), outage: String::new(), declined: Default::default() };
        app.rebuild_rows();
        app
    }

    /// The project new chats start in and the sidebar opens, listed even while it has no sessions.
    fn enter_workspace(&mut self, workspace: awui_client::Workspace) {
        self.workspace_id = Some(workspace.id.clone());
        if !self.overview.workspaces.iter().any(|listed| listed.id == workspace.id) { self.overview.workspaces.push(workspace); }
    }

    fn out_of_reach(&mut self, note: String) {
        if self.notice != note { self.notice.clone_from(&note); self.dirty = true; }
        self.outage = note;
    }

    fn rebuild_rows(&mut self) {
        let rows = crate::sidebar::rows(self);
        self.set_rows(rows);
        self.selected = crate::sidebar_nav::selected(&self.rows, self.selected_session.as_deref());
        self.remember_selection();
    }

    /// Replace the sidebar rows and keep the line model, parsed age times and deadline in step.
    pub fn set_rows(&mut self, rows: Vec<SidebarRow>) {
        self.sidebar_lines = crate::sidebar::line_model(&rows, self.sidebar_view != crate::sidebar_nav::View::Projects);
        self.sidebar_times = crate::sidebar::parsed_times(&rows);
        self.sidebar_age_refresh = RefCell::new(SidebarAgeDeadline::default());
        self.rows = rows;
    }

    pub(crate) fn sidebar_lines(&self) -> &[crate::sidebar::Line] { &self.sidebar_lines }

    pub(crate) fn sidebar_time(&self, row: usize) -> Option<i64> { self.sidebar_times.get(row).copied().flatten() }

    /// The wait until a sidebar age label next changes, cached until the clock reaches that boundary.
    fn sidebar_age_wait(&self, wall_ms: i64) -> Option<Duration> {
        let mut cache = self.sidebar_age_refresh.borrow_mut();
        if let Some(computed_at) = cache.computed_at_ms {
            if let Some(deadline) = cache.deadline_ms {
                if wall_ms >= computed_at && wall_ms < deadline {
                    return Some(Duration::from_millis((deadline - wall_ms) as u64));
                }
            } else {
                return None;
            }
        }
        let mut wait: Option<i64> = None;
        for at in self.sidebar_times.iter().filter_map(|at| *at).filter(|at| *at > 0) {
            let delta = wall_ms.saturating_sub(at);
            let rem = if delta < 60_000 { 60_000 - delta } else if delta < 3_600_000 { 60_000 - delta % 60_000 } else if delta < 86_400_000 { 3_600_000 - delta % 3_600_000 } else { 86_400_000 - delta % 86_400_000 };
            let rem = rem.max(1);
            wait = Some(wait.map_or(rem, |cur| cur.min(rem)));
        }
        match wait {
            Some(rem) => {
                cache.computed_at_ms = Some(wall_ms);
                cache.deadline_ms = Some(wall_ms.saturating_add(rem));
                Some(Duration::from_millis(rem as u64))
            }
            None => {
                cache.computed_at_ms = Some(wall_ms);
                cache.deadline_ms = None;
                None
            }
        }
    }

    pub fn open_work_pane(&mut self, kind: WorkPaneKind) {
        self.palette = None;
        self.picker = None;
        self.show_help = false;
        self.find = None;
        self.page = Default::default();
        self.work_pane = Some(match kind {
            WorkPaneKind::Review => WorkPane::Review(crate::review::State::open(self)),
            WorkPaneKind::Git => WorkPane::Git(crate::git_pane::State::open(self)),
            WorkPaneKind::Github => WorkPane::Github(crate::github_pane::State::open(self)),
            WorkPaneKind::Info => WorkPane::Info(crate::workview::info::State::open(self)),
            WorkPaneKind::Active => WorkPane::Active(crate::workview::active::State::open(self)),
            WorkPaneKind::Terminal => match crate::workview::terminal::State::open(self, self.viewport.0 as u16, self.viewport.1.saturating_sub(4)) {
                Ok(state) => WorkPane::Terminal(state),
                Err(error) => { self.notice = error; return; },
            },
            WorkPaneKind::File(path) => WorkPane::Files(crate::workview::files::State::open(self, &path)),
            WorkPaneKind::Request(pane) => WorkPane::Request(pane),
        });
    }
    pub fn open_request_pane(&mut self, pane: crate::request_pane::Pane) {
        self.palette = None;
        self.picker = None;
        self.show_help = false;
        self.find = None;
        self.page = Default::default();
        self.work_pane = Some(WorkPane::Request(pane));
    }

    fn reading_page(&self) -> bool {
        match &self.work_pane { Some(WorkPane::Info(_) | WorkPane::Request(_)) => true, Some(WorkPane::Github(state)) => state.form.is_none(), _ => false }
    }

    pub fn close_work_pane(&mut self) {
        if let Some(WorkPane::Terminal(state)) = &self.work_pane {
            state.close(self);
        }
        self.work_pane = None;
    }

    pub fn work_items(&self) -> Vec<awui_view::turns::ChatItem> { self.folded.as_ref().map(|folded| folded.items.clone()).unwrap_or_default() }
    pub fn work_workspace(&self) -> Option<String> { self.session.as_ref().and_then(|session| session.value.pointer("/workspace/id").and_then(serde_json::Value::as_str).map(str::to_string)).or_else(|| self.workspace_id.clone()) }

    /// Construct a deterministic app from the same snapshot a live Session carries.
    #[doc(hidden)]
    pub fn recorded(value: Value) -> App {
        let mut app = Self::new("http://127.0.0.1:9".into(), Client::new("http://127.0.0.1:9").expect("valid test URL"), serde_json::from_value(serde_json::json!({})).expect("empty listing"), crate::shot::theme(false), String::new());
        app.icons = crate::icons::Set::Unicode;
        app.apply_record(value)
    }

    pub(crate) fn apply_record(mut self, value: Value) -> Self { self.folded = Some(fold(&value)); self.invalidate_transcript(); self }
    /// Point an offline Session's mutations at a local scripted transport, retaining its snapshot.
    #[doc(hidden)]
    pub fn set_recorded_transport(&mut self, base: &str) {
        if let Some(session) = &self.session {
            self.base = base.to_owned();
            self.client = Client::new(base).map_err(|error| error.to_string()).expect("recorded client");
            self.live.clear();
            // A fixture override is part of subsequent sizing as well as the current session's mutations.
            self.session = Some(Session::recorded(&self.base.clone(), &session.chat_id, session.value.clone()));
        }
    }

    #[doc(hidden)]
    pub fn recorded_snapshot(value: Value) -> App {
        let mut app = Self::recorded(value.clone());
        let session = Session::recorded(&app.base, "recorded", value);
        app.set_session_in_tab(session, false);
        app.tab_id = app.tabs.tabs.get(app.tabs.active.max(0) as usize).map(|tab| tab.key.clone()).unwrap_or_default();
        app.recompute(true);
        app
    }

    /// Start one session-list read on a worker when none is in flight.
    pub fn refresh_rows(&mut self) {
        if self.rows_rx.is_some() { return; }
        let client = self.client.clone();
        let (sender, receiver) = std::sync::mpsc::channel();
        std::thread::spawn(move || { let _ = sender.send(client.sessions().map_err(|error| error.to_string())); });
        self.rows_rx = Some(receiver);
    }

    /// Read on a worker and apply the answer on a later tick, while the window goes on. A repeated read asks
    /// `reading` first, so a slow server is never asked again before it has answered.
    pub fn later<T: Send + 'static>(&mut self, key: &'static str, read: impl FnOnce() -> T + Send + 'static, then: impl FnOnce(&mut App, T) + 'static) {
        if !self.background { let answer = read(); then(self, answer); return; }
        let (sender, receiver) = std::sync::mpsc::channel();
        std::thread::spawn(move || { let _ = sender.send(read()); });
        let mut then = Some(then);
        self.later.push(Later { key, poll: Box::new(move |app| match receiver.try_recv() {
            Ok(answer) => { if let Some(then) = then.take() { then(app, answer); app.dirty = true; } true }
            Err(std::sync::mpsc::TryRecvError::Empty) => false,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => true,
        }) });
    }
    pub fn reading(&self, key: &str) -> bool { self.later.iter().any(|later| later.key == key) }

    /// Apply the workers' answers on the UI thread. An answer for a chat that is no longer shown is dropped.
    fn apply_background(&mut self) {
        let mut waiting = std::mem::take(&mut self.later);
        waiting.retain_mut(|later| !(later.poll)(self));
        waiting.append(&mut self.later);
        self.later = waiting;
        if let Some(receiver) = &self.rows_rx {
            match receiver.try_recv() {
                Ok(Ok(overview)) => {
                    self.rows_rx = None;
                    // The server lists projects by their sessions; the one this window is in stays without any.
                    let here = self.overview.workspaces.iter().find(|workspace| Some(&workspace.id) == self.workspace_id.as_ref()).cloned();
                    self.overview = overview;
                    if let Some(here) = here { self.enter_workspace(here); }
                    self.rebuild_rows();
                    let outage = std::mem::take(&mut self.outage);
                    if !outage.is_empty() && self.notice == outage { self.notice.clear(); }
                    self.dirty = true;
                }
                Ok(Err(error)) => { self.rows_rx = None; self.out_of_reach(error); }
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
                Err(std::sync::mpsc::TryRecvError::Disconnected) => self.rows_rx = None,
            }
        }
        if let Some(receiver) = &self.git_rx {
            match receiver.try_recv() {
                Ok((chat_id, status)) => {
                    self.git_rx = None;
                    if self.session.as_ref().is_some_and(|session| session.chat_id == chat_id) && self.git != status {
                        self.git = status;
                        self.dirty = true;
                    }
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
                Err(std::sync::mpsc::TryRecvError::Disconnected) => self.git_rx = None,
            }
        }
    }

    pub fn tick(&mut self) {
        if crate::handoff::tick(self) { self.dirty = true; }
        if crate::voice::tick(self) { self.dirty = true; }
        if crate::voice::tick_read(self) { self.dirty = true; }
        self.recompute(false);
        self.apply_background();
        crate::review::tick(self);
        match self.work_pane.take() {
            Some(WorkPane::Review(state)) => self.work_pane = Some(WorkPane::Review(state)),
            Some(WorkPane::Git(state)) => self.work_pane = Some(WorkPane::Git(state)),
            Some(WorkPane::Github(state)) => { self.work_pane = Some(WorkPane::Github(state)); crate::github_pane::tick(self); }
            Some(WorkPane::Info(state)) => { self.work_pane = Some(WorkPane::Info(state)); },
            Some(WorkPane::Active(state)) => { self.work_pane = Some(WorkPane::Active(state)); },
            Some(WorkPane::Terminal(mut state)) => { if state.tick(self) { self.dirty = true; } self.work_pane = Some(WorkPane::Terminal(state)); },
            Some(WorkPane::Files(state)) => { self.work_pane = Some(WorkPane::Files(state)); },
            Some(WorkPane::Request(state)) => { self.work_pane = Some(WorkPane::Request(state)); },
            Some(WorkPane::Answer(state)) => { self.work_pane = Some(WorkPane::Answer(state)); },
            None => {}
        }
        if self.last_list.elapsed() >= Duration::from_secs(4) {
            self.last_list = Instant::now();
            self.refresh_git();
            self.refresh_rows();
        }
    }

    /// Whether a stream or worker can deliver a change soon: poll quickly while a run, a handoff, a
    /// dictation upload or a PTY streams. An idle chat's open SSE stream polls at the slower cadence.
    pub fn stream_working(&self) -> bool {
        let active = |session: &Session| session.busy();
        self.session.as_ref().is_some_and(active)
            || self.live.values().any(|live| active(&live.session))
            || !self.later.is_empty()
            || self.handoff.as_ref().is_some_and(|state| state.busy.is_some())
            || self.voice.active.as_ref().is_some_and(|active| active.phase == awui_view::voice::DictationPhase::Transcribing)
            || self.voice.reading.is_some()
            || matches!(self.work_pane, Some(WorkPane::Terminal(_)))
    }

    /// Record that a frame was just drawn and when it goes stale. The deadline is a fixed instant: the wait to
    /// "the next second" read again later only starts over, and never comes due.
    pub fn mark_drawn(&mut self, at: Instant) { self.mark_drawn_at(at, now_ms()); }
    fn mark_drawn_at(&mut self, at: Instant, wall_ms: i64) {
        self.dirty = false;
        self.last_draw = at;
        self.next_frame = self.needs_frame_at(at, wall_ms).map(|wait| at + wait);
    }

    /// Whether to draw now: something changed, or the drawn frame went stale.
    pub fn frame_due(&self, now: Instant) -> bool { self.dirty || self.next_frame.is_some_and(|at| now >= at) }

    /// The wait before the next self-driven frame, or `None` when nothing moves. Zero means due now.
    /// `needs_frame_at` takes an injected clock so tests can check every moving thing deterministically:
    /// the activity mark, a live subagent or background job row's elapsed
    /// clock, the dictation clock, a pending request's expiry, a warm cache tip that appears or ages,
    /// and a sidebar age label that crosses its next boundary.
    pub fn needs_frame_at(&self, now: Instant, wall_ms: i64) -> Option<Duration> {
        let mut next: Option<Duration> = None;
        let _ = now;
        let mut consider = |d: Duration| { next = Some(next.map_or(d, |cur| cur.min(d))); };
        // One activity mark turns over every 450 ms; with reduced motion only its seconds move. Streamed text
        // marks the app dirty by itself, so a run costs no timed frames beyond these.
        let working = self.folded.as_ref().is_some_and(|folded| folded.working || folded.turns.iter().any(|turn| turn.running || turn.answer_streaming));
        if working || self.live_job_rows() {
            let step = if working && !self.reduced_motion { ACTIVITY_MS } else { 1000 };
            consider(Duration::from_millis((step - wall_ms.rem_euclid(step)) as u64));
        }
        // A GitHub pane rereads its routes every 10 s; a Review pane rereads every 1 s.
        if let Some(WorkPane::Github(state)) = &self.work_pane {
            if let Some(last) = state.time { consider(Duration::from_secs(10).saturating_sub(last.elapsed())); }
        }
        if let Some(WorkPane::Review(state)) = &self.work_pane {
            if let Some(last) = state.last_read { consider(Duration::from_secs(1).saturating_sub(last.elapsed())); }
        }
        // The dictation clock shows whole seconds while recording; a transcribing upload polls for its answer.
        if let Some(active) = &self.voice.active {
            match active.phase {
                awui_view::voice::DictationPhase::Recording => {
                    let elapsed = active.started_at.elapsed().as_millis() as u64;
                    consider(Duration::from_millis(1000 - elapsed % 1000));
                }
                awui_view::voice::DictationPhase::Transcribing => consider(Duration::from_millis(50)),
                awui_view::voice::DictationPhase::Idle => {}
            }
        }
        // A reading aloud polls for its next piece and its player's exit.
        if self.voice.reading.is_some() { consider(Duration::from_millis(50)); }
        // An open pane's ages and countdowns read the clock as they draw.
        if self.pane.is_some() || self.work_pane.is_some() { consider(Duration::from_secs(1)); }
        // A request card with a deadline expires at that moment.
        if let Some(folded) = &self.folded {
            for request in &folded.requests {
                if let Some(expires_at) = request.expires_at {
                    let left = expires_at as i64 - wall_ms;
                    if left > 0 { consider(Duration::from_millis(left as u64)); }
                }
            }
        }
        // The status stack's cold-resume tip appears when the prompt cache expires and then ages by the minute.
        if let Some(deadline) = self.tip_deadline(wall_ms) {
            consider(deadline);
        }
        // The sidebar's age words change at the next minute, hour or day boundary.
        if self.sidebar_visible {
            if let Some(wait) = self.sidebar_age_wait(wall_ms) { consider(wait); }
        }
        next
    }

    /// A live background job or subagent row: a job still running, or a delegated run still going.
    fn live_job_rows(&self) -> bool {
        let running_jobs = |jobs: &[awui_view::model::BackgroundJob]| jobs.iter().any(|job| job.status == awui_view::model::JobStatus::Running);
        let live = self.folded.as_ref().is_some_and(|folded| {
            running_jobs(&folded.jobs) || folded.turns.iter().filter_map(|turn| turn.process.as_ref()).chain(folded.turns.iter().filter_map(|turn| turn.work_after.as_ref())).any(|process| process.steps.iter().any(|step| match step {
                Step::Tool(call) => call.status == awui_view::model::Status::Running || running_jobs(&call.jobs),
                Step::Agents { runs, jobs, .. } => runs.iter().any(|run| !run.done) || running_jobs(jobs),
                _ => false,
            }))
        });
        live || self.pane_delegated.as_ref().and_then(|pane| pane.tasks.as_deref()).is_some_and(|tasks| tasks.iter().any(|task| task.state != "result_available"))
    }

    /// When a dock tip changes by itself: the cold-resume hint appearing at cache expiry, or its age.
    fn tip_deadline(&self, wall_ms: i64) -> Option<Duration> {
        let session = self.session.as_ref()?;
        let value = &session.value;
        let folded = self.folded.as_ref()?;
        if folded.working { return None; }
        let supports = value.pointer("/capabilities/supportsCompact").and_then(Value::as_bool).unwrap_or(false);
        let tokens = value.pointer("/context/tokens").and_then(Value::as_f64).unwrap_or(0.0);
        if !supports || tokens < awui_view::cold_resume::COLD_RESUME_MIN_TOKENS { return None; }
        let usage: Option<awui_client::SessionUsage> = value.get("usage").cloned().and_then(|usage| serde_json::from_value(usage).ok());
        let expires_at = usage.as_ref().and_then(|usage| usage.prompt_cache_expires_at).or_else(|| awui_view::cold_resume::last_activity(&folded.items).map(|last| last + usage.as_ref().and_then(|usage| usage.prompt_cache_ttl_ms).unwrap_or(awui_view::cold_resume::COLD_RESUME_FALLBACK_MS)))?;
        let now = wall_ms as f64;
        if now < expires_at {
            let wait = (expires_at - now).ceil() as u64;
            return Some(Duration::from_millis(wait.max(1)));
        }
        // The hint's "expired 40m ago" advances once a minute.
        Some(Duration::from_secs(60))
    }

    /// The event poll's timeout: until the drawn frame goes stale, at most 50 ms while a stream or worker
    /// can answer and 250 ms otherwise.
    pub fn poll_wait(&self) -> Duration {
        let most = Duration::from_millis(if self.stream_working() { 50 } else { 250 });
        self.next_frame.map_or(most, |at| at.saturating_duration_since(Instant::now()).min(most))
    }
    /// One draft and caret: view code reads this especially for its ghost text and scroll calculation.
    pub fn draft(&self) -> &Draft { &self.composer.draft }

    /// The next prompt the chat's model suggests, while the empty box can take it.
    pub fn suggestion(&self) -> Option<&str> {
        if !self.composer.draft.text.is_empty() || crate::voice::status(self).is_some() { return None; }
        self.declined.offered(&self.session.as_ref()?.value)
    }

    fn edit(&mut self, edit: crate::composer::EditAction) {
        use crate::composer::EditAction::*;
        match edit {
            History(up) => {
                let items = self.session.as_ref().and_then(|session| session.value.get("items").cloned()).and_then(|value| serde_json::from_value::<Vec<awui_client::ChatItem>>(value).ok()).unwrap_or_default();
                self.composer.history(&items, up);
            }
            Move(delta) => { self.composer.move_file(delta); self.composer.move_command(delta); }
            Newline => self.composer.newline(),
            LineEdge(end) => self.composer.draft.line_edge(end),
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
            TakeSuggestion => if let Some(words) = self.suggestion().map(String::from) { self.composer.set_text(words); },
            DeclineSuggestion => if let Some(session) = &self.session { self.declined.put_away(&session.value); },
        }
    }

    pub fn toggle_style(&mut self) {
        self.vim.pending.clear();
        self.leader = false;
        self.show_help = false;
        self.vim.style = if self.vim.style == crate::vim::KeybindStyle::Vim { crate::vim::KeybindStyle::Emacs } else { crate::vim::KeybindStyle::Vim };
        self.vim.mode = if self.vim.style == crate::vim::KeybindStyle::Vim { crate::vim::Mode::Normal } else { crate::vim::Mode::Insert };
        self.notice = if self.vim.style == crate::vim::KeybindStyle::Vim { crate::vim::VIM_HELP.into() } else { "Emacs keybinds: ordinary typing; Ctrl+X v switches back to vim".into() };
    }

    /// Refresh only newly requested @ queries; no file is read in the terminal.
    pub fn update_assist(&mut self) {
        let Some(workspace) = self.session.as_ref().and_then(|session| session.value.pointer("/workspace/id").and_then(serde_json::Value::as_str)).map(String::from).or_else(|| self.workspace_id.clone()) else { return };
        crate::assist::workspace(&mut self.composer, &self.client, &workspace);
    }


    pub fn recompute(&mut self, force: bool) {
        let mut changed = force | self.images.drain();
        let mut background = false;
        let mut settled = Vec::new();
        for live in self.live.values_mut() {
            let was_working = live.session.value.get("status").and_then(serde_json::Value::as_str).is_some_and(|status| matches!(status, "starting" | "running" | "stopping" | "compacting"));
            let drained = live.session.drain();
            let now_working = live.session.value.get("status").and_then(serde_json::Value::as_str).is_some_and(|status| matches!(status, "starting" | "running" | "stopping" | "compacting"));
            background |= drained;
            if was_working && !now_working { settled.push(live.session.chat_id.clone()); }
        }
        if !settled.is_empty() { self.tabs = awui_view::tabs::mark_unread(&self.tabs, &settled); }
        let mut note = None;
        if let Some(session) = &mut self.session {
            changed |= session.drain();
            if !session.note.is_empty() { note = Some(session.note.clone()); }
        }
        if changed {
            let old_revision = self.folded.as_ref().map(|folded| folded.revision);
            let mut from = 0usize;
            let kept = self.folded.take().map(Into::into).unwrap_or_default();
            self.folded = self.session.as_mut().map(|session| { from = session.take_changed(); awui_view::fold::refold(kept, &session.value, from) });
            if let Some(cache) = self.transcript_cache.borrow_mut().as_mut() {
                let next_revision = self.folded.as_ref().map_or(0, |folded| folded.revision);
                if old_revision.is_some() && cache.turn_revision == old_revision.unwrap_or(0) {
                    cache.turn_revision = next_revision;
                    let keep = self.folded.as_ref().map_or(0, |folded| folded.fresh_from.min(folded.turns.len()));
                    cache.turns.truncate(keep);
                } else {
                    cache.turns.clear();
                    cache.turn_revision = next_revision;
                }
            }
            self.dirty = true;
            self.refresh_images(from);
        }
        // Another tab's chat streaming changes the tab row, never this chat's fold.
        if changed || background { crate::delegated::refresh(self); self.dirty = true; }
        if let Some(note) = note { self.out_of_reach(note); }
        if crate::find::refresh(self) { self.dirty = true; }
        if let Some(session) = &self.session {
            // Only rebuild the tab state when the snapshot would change the shown tab, not on every recompute.
            let snapshot = crate::tabs::snapshot(session);
            let active = (self.tabs.active >= 0).then(|| self.tabs.tabs.get(self.tabs.active as usize)).flatten();
            let differs = active.is_some_and(|tab| {
                let matched = tab.chat_id == snapshot.chat_id || (snapshot.session_id.is_some() && tab.session_id == snapshot.session_id);
                matched && (tab.chat_id != snapshot.chat_id || tab.session_id != snapshot.session_id || tab.harness_id != snapshot.harness_id || tab.title != snapshot.title || tab.unread == Some(true))
            });
            if differs {
                let next = awui_view::tabs::sync_active(&self.tabs, Some(&snapshot));
                if next != self.tabs { self.tabs = next; self.dirty = true; }
            }
        }
    }

    pub fn action(&mut self, action: Action, _viewport_height: usize) {
        let edit = matches!(&action, Action::Character(_) | Action::Paste(_) | Action::Backspace | Action::Delete | Action::Left | Action::Right | Action::Composer(_));
        if matches!(action, Action::CloseOverlay) && self.leader { self.leader = false; self.vim.pending.clear(); return; }
        if self.handoff.is_some() {
            crate::handoff::action(self, action);
            return;
        }
        if self.palette.is_some() {
            let mut accepted = false;
            if let Some(active) = self.palette.as_mut() {
                match action { Action::CloseOverlay => self.palette = None, Action::PickerPage(step) => for _ in 0..8 { if step < 0 { active.previous() } else { active.next() } }, Action::PickRow(at) => { active.selected = at; accepted = true; }, Action::PaletteScope => { crate::palette::next_scope(self); return; }, Action::PaletteAcceptTab => { crate::palette::accept_in_tab(self); return; }, Action::PaletteInsert(ch) => active.insert(ch), Action::PaletteBackspace => active.backspace(), Action::PalettePaste(text) => active.paste(&text), Action::PickerPrevious => active.previous(), Action::PickerNext => active.next(), Action::PickerAccept => accepted = true, _ => {} }
            }
            if accepted { crate::palette::accept(self); }
            return;
        }
        if self.find.as_ref().is_some_and(|find| find.editing) {
            match action { Action::CloseOverlay => { if let Some(find) = &mut self.find { find.editing = false; } }, Action::FindChar(ch) => crate::find::insert(self, ch), Action::FindBackspace => crate::find::backspace(self), Action::FindPaste(text) => crate::find::paste(self, &text), Action::FindLand => { crate::find::land(self); if let Some(find) = &mut self.find { find.editing = false; } }, Action::PickerPrevious => { if let Some(find) = &mut self.find { find.selected = find.selected.saturating_sub(1); } crate::find::land(self); }, Action::PickerNext => { if let Some(find) = &mut self.find { find.selected = (find.selected + 1).min(find.matches.len().saturating_sub(1)); } crate::find::land(self); }, _ => {} }
            return;
        }
        if matches!(action, Action::Leader(_)) { self.leader = false; self.vim.pending.clear(); }
        let scrolling = matches!(&action, Action::Scroll(_));
        let bottom = matches!(&action, Action::Scroll(_)).then(|| self.visible_scroll(self.viewport.1 as usize, self.viewport.0));
        match action {
            Action::WorkPane(kind) => self.open_work_pane(kind),
            Action::None => {}
            Action::Dictate => crate::voice::press(self),
            Action::Pane(PaneKey::Pick(index)) if self.pane.is_some() => crate::panes::pick(self, index),
            // Pages without a selection of their own scroll as one.
            Action::Pane(PaneKey::Move(by)) if self.reading_page() => crate::page::scroll(&self.page, by as isize),
            Action::Pane(PaneKey::NextPage(by)) if self.reading_page() => crate::page::scroll(&self.page, by as isize * 10),
            Action::Pane(PaneKey::Character(key @ ('j' | 'k'))) if self.reading_page() => crate::page::scroll(&self.page, if key == 'j' { 1 } else { -1 }),
            Action::Pane(key) => match self.work_pane.take() {
                Some(WorkPane::Review(state)) => { self.work_pane = Some(WorkPane::Review(state)); crate::review::handle(self, key); },
                Some(WorkPane::Git(state)) => { self.work_pane = Some(WorkPane::Git(state)); crate::git_pane::handle(self, key); },
                Some(WorkPane::Github(state)) => { self.work_pane = Some(WorkPane::Github(state)); crate::github_pane::handle(self, key); },
                Some(WorkPane::Info(state)) => { self.work_pane = crate::workview::info::handle(state, self, key).map(WorkPane::Info); },
                Some(WorkPane::Active(state)) => { self.work_pane = crate::workview::active::handle(state, self, key).map(WorkPane::Active); },
                Some(WorkPane::Terminal(state)) => { self.work_pane = crate::workview::terminal::handle(state, self, key).map(WorkPane::Terminal); },
                Some(WorkPane::Files(state)) => { self.work_pane = crate::workview::files::handle(state, self, key).map(WorkPane::Files); },
                Some(WorkPane::Request(_)) => { if matches!(key, PaneKey::Close | PaneKey::Character('q')) { self.work_pane = None; } },
                Some(WorkPane::Answer(state)) => { self.work_pane = crate::request_answer::handle(state,self,key).map(WorkPane::Answer); },
                None => {}
            },
            Action::LeaderStart => { self.picker = None; self.palette = None; self.leader = true; }
            Action::Leader(key) => crate::palette::execute(self, crate::palette::leader_action(key)),
            Action::OpenPalette => crate::palette::open(self),
            Action::SwitchTab(index) => self.switch_tab(index),
            Action::StepTab(step) => self.step_tab(step),
            Action::CloseTab => self.close_tab(),
            Action::MoveTab(step) => self.move_tab(step),
            Action::ShowHistory => crate::palette::open_history(self),
            Action::ShowFailedCall => self.show_failed_call(),
            Action::ToggleThoughts => self.toggle_thoughts(),
            Action::RenameDraft => {
                if let Some(session) = &self.session { self.composer.set_text(format!("/rename {} ", session.value.get("title").and_then(serde_json::Value::as_str).unwrap_or(""))); }
                self.palette = None;
            },
            Action::ToggleIcons => self.toggle_icons(),
            Action::CyclePermission => self.cycle_permission(),
            Action::FindOpen => crate::find::open(self),
            Action::FindNext => { let at = self.find.as_ref().map(|find| find.selected + 1).unwrap_or(0); self.select_match(at); },
            Action::FindPrevious => { let at = self.find.as_ref().map(|find| find.selected.saturating_sub(1)).unwrap_or(0); self.select_match(at); },
            Action::StepMatch(step) => crate::find::step(self, step.into()),
            Action::FindChar(ch) => crate::find::insert(self, ch),
            Action::FindBackspace => crate::find::backspace(self),
            Action::FindPaste(text) => crate::find::paste(self, &text),
            Action::FindLand => { crate::find::land(self); if let Some(find) = &mut self.find { find.editing = false; } },
            Action::ToggleWork => self.toggle_work(),
            // With no palette open these belong to a chooser's filter.
            Action::PaletteInsert(ch) => if let Some(picker) = &mut self.picker { picker.filter_push(ch); },
            Action::PaletteBackspace => if let Some(picker) = &mut self.picker { picker.filter_pop(); },
            Action::PickerFilter => if let Some(picker) = &mut self.picker { picker.filter.get_or_insert_default(); },
            Action::PickerPage(step) => if let Some(picker) = &mut self.picker { for _ in 0..8 { if step < 0 { picker.previous() } else { picker.next() } } },
            Action::PickRow(at) if self.picker.is_some() => { if let Some(picker) = &mut self.picker { picker.selected = at; } self.accept_picker(); }
            // The only other list with clickable rows is the input's own files or commands.
            Action::PickRow(at) => { self.composer.files.selected = at; self.composer.command_selected = at; self.edit(crate::composer::EditAction::Complete(true)); }
            Action::PalettePaste(text) => if let Some(picker) = &mut self.picker { for ch in text.chars().filter(|ch| !ch.is_control()) { picker.filter_push(ch); } },
            Action::PaletteScope | Action::PaletteAcceptTab => {}
            Action::FocusTurns => { self.selected_turn = self.turn_count().saturating_sub(1).min(if self.focus == Focus::Processes { self.turn_of_process() } else { usize::MAX }); if self.turn_count() == 0 { self.notice = "This chat has no turns yet.".into(); self.focus = Focus::Composer; } else { self.focus = Focus::Turns; self.reveal_turn(); } }
            Action::TurnMove(step) => { self.selected_turn = self.selected_turn.saturating_add_signed(step as isize).min(self.turn_count().saturating_sub(1)); self.reveal_turn(); }
            Action::TurnEdge(last) => { self.selected_turn = if last { self.turn_count().saturating_sub(1) } else { 0 }; self.reveal_turn(); }
            Action::SelectTurn(at) => { self.selected_turn = at.min(self.turn_count().saturating_sub(1)); self.focus = Focus::Turns; }
            Action::TurnWork => match self.turn_run() { Some(id) => { self.focus = Focus::Processes; self.selected_process = self.process_ids().iter().position(|each| *each == id).unwrap_or(0); }, None => self.notice = "This turn ran no tools.".into() },
            Action::TurnKey(key) => crate::palette::turn_key(self, key),
            Action::FocusRequest => match self.request_id() { Some(id) => { self.armed = Some(id); self.focus = Focus::Composer; }, None => self.open_work_pane(WorkPaneKind::Active) },
            Action::DenyNote => { if !self.open_denial_reason() { self.notice = "Nothing is waiting for an answer.".into(); } }
            Action::Toggle(id) => { self.toggle_id(&id); }
            Action::Caret(at) => { self.focus = Focus::Composer; if self.composer.draft.text.is_char_boundary(at) { self.composer.draft.cursor = at; } if self.vim.normal() { self.vim.mode = crate::vim::Mode::Insert; } }
            Action::ToggleMotion => { self.palette = None; self.reduced_motion = !self.reduced_motion; self.notice = if self.reduced_motion { "Reduced motion on" } else { "Reduced motion off" }.into(); }
            Action::PickerPrevious => if let Some(picker) = &mut self.picker { picker.previous(); },
            Action::PickerNext => if let Some(picker) = &mut self.picker { picker.next(); },
            Action::PickerAccept => self.accept_picker(),
            Action::CloseOverlay if self.picker.as_ref().is_some_and(|picker| picker.filter.is_some()) => { if let Some(picker) = &mut self.picker { picker.clear_filter(); } }
            Action::CloseOverlay => { self.picker = None; self.show_help = false; self.help_scroll = 0; if self.pane.is_some() { crate::panes::close(self); } }
            Action::OpenPicker(kind) => self.open_picker(kind),
            Action::Help => { self.show_help = true; self.help_scroll = 0; }
            Action::HelpScroll(lines) => self.help_scroll = self.help_scroll.saturating_add_signed(lines.clamp(i16::MIN as i32, i16::MAX as i32) as i16).min(200),
            Action::Quit => self.quit = true,
            Action::FocusNext => self.next_focus(),
            Action::FocusBack => self.focus = Focus::Composer,
            Action::Previous(_) => self.move_selection(-1),
            Action::Next(_) => self.move_selection(1),
            Action::Open(index) => { self.selected = index.min(self.rows.len().saturating_sub(1)); self.remember_selection(); self.open_selected(); },
            Action::OpenSession(id) => self.open_session_by_id(&id, false),
            Action::New => self.new_chat(),
            Action::Enter => self.enter(_viewport_height),
            Action::Space => { if self.focus == Focus::Sessions { self.sidebar_fold_selection(); } else { self.toggle_process(); } },
            Action::SidebarOpenTab => self.open_sidebar_tab(),
            Action::SidebarView(view) => { self.palette = None; self.show_sidebar(view.unwrap_or(self.sidebar_view.next())); }
            Action::Character(character) => self.composer.insert(character),
            Action::Backspace => self.composer.backspace(),
            Action::Delete => self.composer.delete(),
            Action::Left => { if self.focus == Focus::Processes { self.action(Action::FocusTurns, 0); } else if self.focus == Focus::Sessions { self.sidebar_parent(); self.sidebar_folds = crate::sidebar_nav::fold(&self.rows, self.selected, &self.sidebar_folds, self.workspace_id.as_deref()); let rows = crate::sidebar::rows(self); self.set_rows(rows); self.remember_selection(); } else { self.composer.left(); } },
            Action::Right => { if self.focus == Focus::Sessions { self.sidebar_parent(); } else { self.composer.right(); } },
            Action::Home => { if self.focus == Focus::Sessions { self.selected = 0; self.remember_selection(); self.process_scroll(); } else { self.follow = false; self.scroll = 0; } },
            Action::Paste(text) => self.composer.paste(&text),
            Action::Composer(edit) => self.edit(edit),
            Action::Scroll(lines) => { let previous = if self.follow { bottom.unwrap_or(0) } else { self.scroll }; self.follow = false; self.scroll = previous.saturating_add_signed(lines as isize); },
            Action::Bottom => { if self.focus == Focus::Sessions { self.selected = self.rows.len().saturating_sub(1); self.remember_selection(); self.process_scroll(); } else { self.follow = true; self.scroll = 0; } },
            Action::Stop => { if self.find.is_some() { crate::find::clear(self); } else { self.stop(); } },
            Action::Approve | Action::Deny => {
                let fallback = self.folded.as_ref().and_then(crate::fallback::pending).cloned();
                if let Some(notice) = fallback {
                    if matches!(action, Action::Approve) { crate::fallback::answer(self, "handoff"); }
                    else if awui_view::fallback::card(&notice, crate::app::now_ms() as f64).is_some_and(|card| card.can_wait) { crate::fallback::answer(self, "wait"); }
                } else if matches!(self.folded.as_ref().and_then(|folded| folded.requests.first()).map(|request| &request.kind), Some(RequestKind::Approval)) {
                    // Only an actual approval uses this route; a usage-limit notice is not a request.
                    if matches!(&action, Action::Approve) { self.answer(Answer::Approve); } else { self.answer(Answer::Deny); }
                }
            }
            Action::Choice(index) => {
                let choices = self.request_choices();
                let at = if index == usize::MAX { self.request_selection.min(choices.len().saturating_sub(1)) } else { index.saturating_sub(1) };
                if let Some(choice) = choices.get(at).cloned() { self.request_selection = 0; self.answer(Answer::Choice(choice)); }
            }
            Action::RequestPrevious => self.request_selection = self.request_selection.saturating_sub(1),
            Action::RequestNext => self.request_selection = (self.request_selection + 1).min(self.request_choices().len().saturating_sub(1)),
            Action::ProcessPrevious => self.selected_process = self.selected_process.saturating_sub(1),
            Action::ProcessNext => { self.selected_process = (self.selected_process + 1).min(self.process_ids().len().saturating_sub(1)); }
        }
        if scrolling {
            // Reaching bottom re-engages follow only after a deliberate scroll.
            self.follow = self.visible_scroll(self.viewport.1 as usize, self.viewport.0) == self.transcript(self.viewport.0).len().saturating_sub(self.viewport.1 as usize);
        }
        if edit { self.update_assist(); }
    }

    /// The one mark every live row shares, for this moment.
    pub fn activity(&self) -> &'static str { activity(self.reduced_motion, now_ms()) }

    /// A harness by the name its own settings give it, or its id before the server has listed them.
    pub fn harness_name(&self, id: &str) -> String {
        self.boot.as_ref().and_then(|boot| boot.harnesses.iter().find(|harness| harness.id == id)).map(|harness| harness.display_name.clone()).filter(|name| !name.is_empty()).unwrap_or_else(|| id.to_owned())
    }

    pub fn status(&self) -> Status { Status { working: self.folded.as_ref().is_some_and(|folded| folded.working) } }

    /// The request, or the usage-limit offer, that waits for an answer.
    pub fn request_id(&self) -> Option<String> {
        let folded = self.folded.as_ref()?;
        folded.requests.first().map(|request| request.id.clone()).or_else(|| crate::fallback::pending(folded).map(|notice| notice.id.clone()))
    }
    /// What the waiting request takes from the keyboard. A request that arrives while a draft is being
    /// typed takes nothing until C-x D gives it the keys, so a letter of that draft can never approve it.
    pub fn request_route(&self) -> Option<Route> {
        let folded = self.folded.as_ref()?;
        let id = self.request_id()?;
        if !self.composer.draft.text.is_empty() && self.armed.as_deref() != Some(id.as_str()) { return None; }
        Some(match folded.requests.first().map(|request| &request.kind) {
            None => Route::Fallback,
            Some(RequestKind::Approval) => Route::Approval,
            Some(RequestKind::Question { choices }) => Route::Question(choices.len()),
            Some(_) => Route::Typed,
        })
    }
    pub fn chat_config(&self) -> Option<awui_client::ChatConfig> {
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
    pub fn overlay(&self) -> bool { self.picker.is_some() || self.handoff.is_some() || self.show_help || self.palette.is_some() || self.leader || self.work_pane.is_some() || self.find.as_ref().is_some_and(|find| find.editing) }
    pub fn key_state(&self) -> KeyState {
        KeyState { focus: self.focus, leader: self.leader, finding: self.find.as_ref().is_some_and(|find| find.editing), insert_mode: self.vim.style != crate::vim::KeybindStyle::Vim || self.vim.mode == crate::vim::Mode::Insert, has_chat: self.session.is_some(), draft_empty: self.draft().text.is_empty(), overlay: if self.palette.is_some() { crate::input::Overlay::Palette } else if self.picker.is_some() || self.handoff.is_some() { crate::input::Overlay::Picker } else if self.show_help { crate::input::Overlay::Help } else { crate::input::Overlay::None },
        has_models: self.session.as_ref().is_some_and(|session| session.value.pointer("/config/models").and_then(serde_json::Value::as_array).is_some_and(|entries| !entries.is_empty())),
        has_permission_modes: self.session.as_ref().is_some_and(|session| session.value.pointer("/config/permissionModes").and_then(serde_json::Value::as_array).is_some_and(|entries| !entries.is_empty())),
        has_effort: self.session.as_ref().is_some_and(|session| session.value.pointer("/config/thinkingLevels").and_then(serde_json::Value::as_array).is_some_and(|entries| !entries.is_empty())),
        filtering: self.picker.as_ref().is_some_and(|picker| picker.filter.is_some()),
        request: self.request_route(),
    }
    }

    /// Drop cached transcript rows after a direct edit to `folded` outside a fold.
    pub fn invalidate_transcript(&mut self) { *self.transcript_cache.borrow_mut() = None; }

    fn refresh_images(&mut self, from: usize) {
        let Some(session) = &self.session else {
            *self.image_refs.borrow_mut() = None;
            self.images.request(&self.client, &[], &self.theme);
            return;
        };
        let chat = session.value.get("chatId").and_then(Value::as_str).unwrap_or("").to_string();
        let items = session.value.get("items").and_then(Value::as_array);
        let items_len = items.map_or(0, Vec::len);
        let needs = {
            let cache = self.image_refs.borrow();
            match cache.as_ref() {
                Some(cache) if cache.chat == chat && cache.items_len <= items_len && from != 0 => {
                    if from == usize::MAX {
                        false
                    } else {
                        let start = from.min(items_len);
                        let changed = start < items_len || cache.items_len != items_len;
                        changed && items.and_then(|items| items.get(start..)).is_none_or(|suffix| suffix.iter().any(item_may_hold_images))
                    }
                }
                _ => true,
            }
        };
        if needs {
            let refs = crate::images::references(&session.value);
            *self.image_refs.borrow_mut() = Some(ImageRefsCache { chat, items_len, refs });
        } else if let Some(cache) = self.image_refs.borrow_mut().as_mut() {
            cache.items_len = items_len;
        }
        let refs = self.image_refs.borrow().as_ref().map_or_else(Vec::new, |cache| cache.refs.clone());
        self.images.request(&self.client, &refs, &self.theme);
    }

    pub fn transcript(&self, width: usize) -> Rc<Vec<Visible>> {
        let picked = (self.focus == Focus::Turns).then(|| (self.selected_turn, crate::palette::turn_keys(self)));
        let links = self.links.enabled();
        let workspace = self.session.as_ref().and_then(|session| session.value.pointer("/workspace/path")).and_then(serde_json::Value::as_str).unwrap_or("").to_string();
        let revision = self.folded.as_ref().map_or(0, |folded| folded.revision);
        let images = self.images.revision();
        let chat = self.session.as_ref().map_or("", |session| session.chat_id.as_str());
        if let Some(cached) = self.transcript_cache.borrow().as_ref()
            && cached.revision == revision && cached.width == width && cached.picked == picked && cached.icons == self.icons && cached.thoughts == self.thoughts_open
            && cached.links == links && cached.images == images && cached.workspace == workspace && cached.open == self.open
            && cached.base == self.base && cached.chat == chat
        {
            return cached.lines.clone();
        }
        let previous = self.transcript_cache.borrow_mut().take();
        let (rows, turns) = self.build_transcript(previous, width, links, &workspace, picked.as_ref(), revision);
        let lines = Rc::new(rows);
        *self.transcript_cache.borrow_mut() = Some(TranscriptCache { revision, width, open: self.open.clone(), picked, icons: self.icons, thoughts: self.thoughts_open, links, images, workspace, base: self.base.clone(), chat: chat.to_string(), lines: lines.clone(), turn_revision: revision, turns });
        lines
    }

    fn build_transcript(&self, previous: Option<TranscriptCache>, width: usize, links: bool, workspace: &str, picked: Option<&(usize, Vec<(char, &'static str)>)>, revision: u64) -> (Vec<Visible>, Vec<CachedTurn>) {
        let Some(folded) = &self.folded else { return (Vec::new(), Vec::new()); };
        let chat = self.session.as_ref().map_or("", |session| session.chat_id.as_str());
        let mut trusted = 0usize;
        let mut old = match previous {
            Some(mut cache) => {
                if cache.turn_revision == revision && cache.icons == self.icons && cache.thoughts == self.thoughts_open && cache.workspace == workspace {
                    trusted = cache.turns.len();
                } else {
                    cache.turns.clear();
                }
                cache.turns
            }
            None => Vec::new(),
        }
        .into_iter();
        let mut turns = Vec::with_capacity(folded.turns.len());
        let mut rows: Vec<Visible> = Vec::new();
        let project = links && !workspace.is_empty();
        let images = self.images.revision();
        let image_enabled = self.images.enabled();
        for (index, item) in folded.turns.iter().enumerate() {
            if index > 0 { rows.push(Visible::default()); }
            let source = folded.source.get(index);
            let actions = picked.filter(|(at, _)| *at == index).map(|(_, actions)| actions.clone());
            let candidate = old.next();
            let entry = match candidate {
                Some(entry) if entry.width == width && entry.links == links && entry.actions == actions
                    && index < trusted
                    && entry.open.iter().all(|(key, was)| self.open.contains(key) == *was)
                    && entry.base.as_deref().is_none_or(|base| base == self.base)
                    && entry.chat.as_deref().is_none_or(|chat| chat == self.current_chat())
                    && entry.images.is_none_or(|(rev, enabled)| rev == images && enabled == image_enabled) => entry,
                _ => {
                    let look = crate::transcript::Look { open: &self.open, width, picked: picked.cloned(), images: &self.images, links, icons: self.icons, thoughts: self.thoughts_open, workspace, base: &self.base, chat };
                    let rendered = crate::transcript::turn_rows(index, item, source, &look);
                    let (keys, uses_images, uses_pages) = turn_dependencies(item, source);
                    let open = keys.into_iter().map(|key| { let on = self.open.contains(&key); (key, on) }).collect();
                    let file_links = rendered.iter().any(|row| row.cells.iter().any(|cell| cell.link.as_deref().is_some_and(|link| link.starts_with("file://"))));
                    CachedTurn { rows: rendered, width, links, actions, open, base: uses_pages.then(|| self.base.clone()), chat: uses_pages.then(|| chat.to_string()), images: uses_images.then_some((images, image_enabled)), file_links }
                }
            };
            if project && entry.file_links {
                for row in &entry.rows {
                    let mut row = row.clone();
                    for cell in &mut row.cells {
                        let Some(target) = cell.link.as_deref().and_then(|target| target.strip_prefix("file://")) else { continue };
                        if !target.starts_with('/') && !target.starts_with("../") && target != ".." && !target.starts_with("~/") {
                            cell.link = crate::links::file_target(&format!("{}/{target}", workspace.trim_end_matches('/')));
                        }
                    }
                    row.turn_index = Some(index);
                    rows.push(row);
                }
            } else {
                for row in &entry.rows {
                    let mut row = row.clone();
                    row.turn_index = Some(index);
                    rows.push(row);
                }
            }
            turns.push(entry);
        }
        (rows, turns)
    }

    fn current_chat(&self) -> &str { self.session.as_ref().map_or("", |session| session.chat_id.as_str()) }
    pub fn visible_scroll(&self, height: usize, width: usize) -> usize {
        let total = self.transcript(width).len();
        let bottom = total.saturating_sub(height);
        // The stored offset is the first visible row; positive deltas move toward the bottom.
        if self.follow { bottom } else { self.scroll.min(bottom) }
    }

    fn next_focus(&mut self) {
        self.focus = match self.focus {
            Focus::Composer if self.sidebar_visible => Focus::Sessions,
            Focus::Composer | Focus::Sessions if !self.process_ids().is_empty() => Focus::Processes,
            Focus::Composer | Focus::Sessions => Focus::Composer,
            Focus::Processes | Focus::Turns => Focus::Composer,
        };
        if self.focus == Focus::Processes { self.selected_process = self.latest_process().and_then(|id| self.process_ids().iter().position(|each| *each == id)).unwrap_or(0); }
        self.process_scroll();
    }

    fn enter(&mut self, _height: usize) {
        match self.focus {
            Focus::Sessions => self.open_selected(),
            Focus::Processes => self.toggle_process(),
            Focus::Turns => crate::palette::turn_key(self, '\n'),
            Focus::Composer if self.request_route() == Some(Route::Typed) => { self.open_request_answer(); }
            Focus::Composer => self.send(),
        }
    }

    fn open_request_answer(&mut self) -> bool {
        let Some(request) = self.folded.as_ref().and_then(|f| f.requests.first()).cloned() else { return false };
        let Some(state) = crate::request_answer::State::open(&request) else { return false };
        self.palette = None; self.show_help = false; self.find = None;
        self.work_pane = Some(WorkPane::Answer(state));
        true
    }

    fn open_denial_reason(&mut self) -> bool {
        let Some(request) = self.folded.as_ref().and_then(|f| f.requests.first()).cloned() else { return false };
        if !matches!(&request.kind, RequestKind::Approval | RequestKind::Question { .. }) { return false }
        self.work_pane = Some(WorkPane::Answer(crate::request_answer::State::denying(&request)));
        true
    }

    fn move_selection(&mut self, delta: i32) {
        self.selected = (self.selected as i32 + delta).clamp(0, self.rows.len().saturating_sub(1) as i32) as usize;
        self.remember_selection();
        self.process_scroll();
    }

    fn process_scroll(&mut self) {
        self.sidebar_scroll = crate::sidebar::scroll_for(self, self.selected, self.sidebar_scroll, self.viewport.2);
    }

    pub(crate) fn remember_selection(&mut self) { self.selected_session = awui_view::sidebar_nav::sidebar_key(self.rows.get(self.selected), self.selected, &self.rows); }

    pub fn open_selected(&mut self) {
        if matches!(self.rows.get(self.selected), Some(SidebarRow::More { .. })) { self.sidebar_limit += crate::sidebar_nav::PAGE; self.page_out(); return; }
        if matches!(self.rows.get(self.selected), Some(SidebarRow::Section { .. } | SidebarRow::Group { .. })) { self.toggle_sidebar_fold(); return; }
        if matches!(self.rows.get(self.selected), Some(SidebarRow::Project { .. })) { self.sidebar_project(); return; }
        if let Some(row) = self.rows.get(self.selected).and_then(|row| row.session().cloned()) { self.open_row(row, false); }
    }
    /// The next page takes the "more" row's place, so the selection stays where it was pressed.
    fn page_out(&mut self) {
        let at = self.selected;
        self.rebuild_rows();
        self.selected = at.min(self.rows.len().saturating_sub(1));
        self.remember_selection();
        self.process_scroll();
    }
    /// Draw another of the sidebar's lists, from its top.
    pub fn show_sidebar(&mut self, view: crate::sidebar_nav::View) {
        self.sidebar_view = view;
        self.sidebar_limit = crate::sidebar_nav::PAGE;
        self.selected_session = None;
        self.sidebar_scroll = 0;
        self.rebuild_rows();
    }
    pub fn toggle_sidebar_fold(&mut self) {
        let Some(row) = self.rows.get(self.selected).cloned() else { return };
        let selected_key = awui_view::sidebar_nav::sidebar_key(Some(&row), self.selected, &self.rows);
        self.sidebar_folds = awui_view::sidebar_nav::sidebar_folded(&self.sidebar_folds, &row, self.workspace_id.as_deref());
        let rows = crate::sidebar::rows(self);
        self.set_rows(rows);
        self.selected_session = selected_key;
        self.selected = crate::sidebar_nav::selected(&self.rows, self.selected_session.as_deref());
        self.remember_selection();
    }
    fn sidebar_fold_selection(&mut self) {
        if matches!(self.rows.get(self.selected), Some(SidebarRow::Session { .. })) {
            self.sidebar_parent();
        }
        self.toggle_sidebar_fold();
    }


    fn sidebar_project(&mut self) {
        let Some(SidebarRow::Project { workspace, current, newest, .. }) = self.rows.get(self.selected) else { return };
        if *current {
            self.toggle_sidebar_fold();
        } else if let Some(newest) = newest.clone() {
            self.open_row(newest, false);
        } else {
            self.workspace_id = Some(workspace.id.clone());
            self.new_chat();
        }
    }

    fn open_sidebar_tab(&mut self) {
        let Some(row) = crate::sidebar_nav::tab_row(&self.rows, self.selected).and_then(|row| row.session().cloned()) else { return };
        self.open_session_by_id(&row.id, true);
    }

    fn sidebar_parent(&mut self) {
        let key = awui_view::sidebar_nav::sidebar_parent_key(&self.rows, self.rows.get(self.selected));
        if let Some(key) = key { self.selected_session = Some(key); self.selected = crate::sidebar_nav::selected(&self.rows, self.selected_session.as_deref()); }
    }



    fn new_chat(&mut self) {
        let workspace = self.rows.get(self.selected).and_then(|row| match row { SidebarRow::Session { s, .. } => Some(s.workspace_id.clone()), SidebarRow::Project { workspace, .. } => Some(workspace.id.clone()), _ => None }).or_else(|| self.workspace_id.clone());
        let Some(workspace) = workspace else { self.notice = "The server lists no project for a new chat.".into(); return };
        match Session::create(&self.base, &workspace) {
            Ok(session) => { self.selected_session = None; self.set_session_in_tab(session, true); },
            Err(error) => self.notice = format!("Could not start a chat: {error}"),
        }
    }

    /// A new chat nobody has typed in: the one tab another chat may take over. Every other chat keeps its own.
    pub fn blank(&self) -> bool {
        self.composer.draft.text.trim().is_empty() && self.session.as_ref().is_none_or(|session| session.value.get("items").and_then(serde_json::Value::as_array).is_none_or(Vec::is_empty))
    }

    pub fn set_session(&mut self, session: Session) { self.set_session_in_tab(session, false); }

    pub fn set_session_in_tab(&mut self, session: Session, new_tab: bool) {
        // Another chat never takes the place of one with an unsent draft.
        let new_tab = new_tab || if self.session.is_some() { !self.composer.draft.text.trim().is_empty() } else { self.live.get(&self.tab_id).is_some_and(|live| !live.composer.draft.text.trim().is_empty()) };
        if new_tab { self.stash_tab(); }
        self.images.request(&self.client, &crate::images::references(&session.value), &self.theme);
        *self.image_refs.borrow_mut() = None;
        let snapshot = crate::tabs::snapshot(&session);
        let tab = awui_view::tabs::Tab { key: String::new(), chat_id: snapshot.chat_id.clone(), session_id: snapshot.session_id.clone(), harness_id: snapshot.harness_id, workspace_path: snapshot.workspace.path, title: snapshot.title, ..Default::default() };
        self.tabs = awui_view::tabs::place_tab(&self.tabs, &tab, new_tab, now_ms().max(0) as u64, &mut self.tab_counter);
        self.tab_id = self.tabs.tabs.get(self.tabs.active.max(0) as usize).map(|tab| tab.key.clone()).unwrap_or_default();
        self.live.insert(self.tab_id.clone(), TabLive { session, open: HashSet::new(), composer: crate::composer::Composer::default(), scroll: 0, follow: true, find: None });
        self.restore_tab();
    }

    fn restore_tab(&mut self) {
        let Some(tab) = (self.tabs.active >= 0).then(|| self.tabs.tabs.get(self.tabs.active as usize)).flatten().cloned() else { self.session = None; self.folded = None; self.tab_id.clear(); self.find = None; self.focus = Focus::Composer; crate::voice::stop_reading_for_chat(self); return; };
        self.tab_id = tab.key.clone();
        // Replacing a tab's chat must not discard an open work pane.
        let Some(mut live) = self.live.remove(&tab.key) else { self.session = None; self.folded = None; crate::voice::stop_reading_for_chat(self); return };
        self.folded = Some(fold(&live.session.value));
        self.invalidate_transcript();
        self.git_rx = None;
        // The project follows the chat on screen, so the next new chat starts beside it.
        if let Some(workspace) = live.session.value.get("workspace").and_then(|workspace| serde_json::from_value::<awui_client::Workspace>(workspace.clone()).ok()).filter(|workspace| self.workspace_id.as_ref() != Some(&workspace.id)) {
            self.enter_workspace(workspace);
            self.rebuild_rows();
        }
        self.session = Some(live.session);
        crate::voice::stop_reading_for_chat(self);
        self.images.request(&self.client, &self.session.as_ref().map_or_else(Vec::new, |session| crate::images::references(&session.value)), &self.theme);
        *self.image_refs.borrow_mut() = None;
        self.git = None;
        self.last_list = Instant::now().checked_sub(Duration::from_secs(4)).unwrap_or_else(Instant::now);
        self.open = std::mem::take(&mut live.open);
        self.composer = std::mem::take(&mut live.composer);
        self.scroll = live.scroll;
        self.follow = live.follow;
        self.find = live.find.take();
        self.show_help = false;
        self.picker = None;
        self.handoff = None;
        self.palette = None;
        self.leader = false;
        self.vim.pending.clear();
        let session_client = self.session.as_ref().map(|session| session.base.clone());
        let chat_id = self.session.as_ref().map(|session| session.chat_id.clone()).unwrap_or_default();
        if let Some(base) = session_client {
            let client = Client::new(&base).map_err(|error| error.to_string()).expect("session transport");
            self.later("commands", move || (crate::assist::commands(&client, &chat_id), chat_id), |app, (commands, chat_id)| {
                if app.session.as_ref().is_some_and(|session| session.chat_id == chat_id) { app.composer.set_commands(commands); }
            });
        }
        self.focus = Focus::Composer;
        self.selected_process = 0;
        self.notice.clear();
        crate::voice::stop_reading_for_chat(self);
    }

    pub fn stash_tab(&mut self) {
        if self.tab_id.is_empty() { return; }
        let Some(session) = self.session.take() else { return };
        self.live.insert(self.tab_id.clone(), TabLive { session, open: std::mem::take(&mut self.open), composer: std::mem::take(&mut self.composer), scroll: self.scroll, follow: self.follow, find: self.find.take() });
    }

    pub fn switch_tab(&mut self, index: usize) {
        if index >= self.tabs.tabs.len() || index as i64 == self.tabs.active { return; }
        crate::panes::close(self); self.stash_tab();
        self.tabs.active = index as i64;
        self.restore_tab();
    }

    pub fn step_tab(&mut self, step: i32) {
        let count = self.tabs.tabs.len();
        if count == 0 { self.notice = "No tabs are open.".into(); return; }
        let at = (self.tabs.active.max(0) + step as i64).rem_euclid(count as i64) as usize;
        self.switch_tab(at);
    }

    pub fn close_tab(&mut self) {
        if self.tabs.tabs.is_empty() { self.notice = "No tab to close.".into(); return; }
        self.live.remove(&self.tab_id);
        self.session = None;
        crate::voice::stop_reading(self);
        self.tabs = crate::tabs::close(&self.tabs);
        self.restore_tab();
    }

    /// Close a tab wherever it stands; the chat on screen stays unless it is the one.
    pub fn close_tab_at(&mut self, index: usize) {
        if index as i64 == self.tabs.active { self.close_tab(); return; }
        let Some(tab) = self.tabs.tabs.get(index) else { return };
        self.live.remove(&tab.key);
        self.tabs = awui_view::tabs::close_tab(&self.tabs, index as i64);
    }

    pub fn move_tab(&mut self, step: i32) { self.tabs = crate::tabs::reorder(&self.tabs, step); }

    pub fn make_chat(&mut self, harness: Option<&str>) {
        let workspace = self.workspace_id.clone().or_else(|| self.session.as_ref().and_then(|session| session.value.pointer("/workspace/id").and_then(serde_json::Value::as_str).map(str::to_string)));
        let Some(workspace) = workspace else { self.notice = "The server lists no project for a new chat.".into(); return };
        self.stash_tab();
        let result = match harness { Some(harness) => self.client.create_chat(harness, &workspace).map_err(|error| error.to_string()).and_then(|chat| Session::open(&self.base, &chat.chat_id)), None => Session::create(&self.base, &workspace) };
        match result { Ok(session) => { self.selected_session = None; if self.session.is_none() { self.restore_tab(); } self.set_session_in_tab(session, true); }, Err(error) => { if self.session.is_none() { self.restore_tab(); } self.notice = format!("Could not start a chat: {error}"); } }
    }

    pub fn open_session_by_id(&mut self, id: &str, new_tab: bool) { self.pane = None; self.pane_delegated = None; self.board = None; self.rooms = None; self.team = None; self.undo = None;
        let Some(row) = self.rows.iter().filter_map(|row| row.session()).find(|session| session.id == id).cloned() else { self.notice = "That session is no longer listed.".into(); return };
        self.open_row(row, new_tab);
    }

    fn open_row(&mut self, row: awui_view::session_groups::ProjectSession, new_tab: bool) {
        if let Some(index) = self.tabs.tabs.iter().position(|tab| tab.session_id.as_deref() == Some(row.id.as_str()) || (row.live_chat_id.is_some() && tab.chat_id == row.live_chat_id)) { self.switch_tab(index); return; }
        let workspace = if row.workspace_id.is_empty() { self.notice = "This session names no project; it cannot be resumed here.".into(); return } else { row.workspace_id.as_str() };
        let new_tab = new_tab || !self.blank();
        self.stash_tab();
        let result = if let Some(chat) = row.live_chat_id.as_deref() { Session::open(&self.base, chat) } else { Session::resume(&self.base, &row.harness_id, workspace, &row.id) };
        match result { Ok(session) => self.set_session_in_tab(session, new_tab), Err(error) => { if self.session.is_none() { self.restore_tab(); } self.notice = format!("Could not open the chat: {error}"); } }
    }

    pub fn cycle_permission(&mut self) {
        let Some(config) = self.chat_config() else { self.focus = Focus::Composer; return };
        let modes = config.permission_modes.iter().filter(|mode| mode.caution != Some(true) || config.permission_mode.as_deref() == Some(mode.id.as_str())).collect::<Vec<_>>();
        if modes.len() < 2 { self.focus = Focus::Composer; return; }
        let current = config.permission_mode.as_deref().unwrap_or_default();
        let at = modes.iter().position(|mode| mode.id == current).unwrap_or(0);
        let Some(mode) = modes.get((at + 1) % modes.len()) else { return };
        self.patch_choice(serde_json::json!({"permissionMode":mode.id}), &format!("Permission mode: {}", mode.label));
        self.notice = format!("Permission mode: {}", mode.label);
    }

    pub fn cycle_width(&mut self) {
        let next = awui_view::chat_width::next_chat_width(self.chat_width);
        self.palette = None;
        match self.client.save_settings(&serde_json::json!({"chatWidth":awui_view::chat_width::chat_width_label(Some(next)).to_ascii_lowercase()})) {
            Ok(_) => { self.chat_width = Some(next); self.notice = format!("Chat width: {}", awui_view::chat_width::chat_width_label(Some(next))); },
            Err(error) => self.notice = format!("Could not change chat width: {error}"),
        }
    }

    pub fn set_width(&mut self, width: awui_view::chat_width::ChatWidth) {
        self.palette = None;
        match self.client.save_settings(&serde_json::json!({"chatWidth":awui_view::chat_width::chat_width_label(Some(width)).to_ascii_lowercase()})) {
            Ok(_) => { self.chat_width = Some(width); self.notice = format!("Chat width: {}", awui_view::chat_width::chat_width_label(Some(width))); },
            Err(error) => self.notice = format!("Could not change chat width: {error}"),
        }
    }

    pub fn toggle_icons(&mut self) {
        self.icons = if self.icons == crate::icons::Set::Unicode { crate::icons::Set::Nerd } else { crate::icons::Set::Unicode };
        self.palette = None;
        self.notice = if self.icons == crate::icons::Set::Nerd { "Icons: Nerd Font" } else { "Icons: plain characters" }.into();
    }

    pub fn rename_draft(&mut self) {
        if let Some(session) = &self.session { self.composer.set_text(format!("/rename {} ", session.value.get("title").and_then(serde_json::Value::as_str).unwrap_or(""))); }
        self.palette = None;
        self.focus = Focus::Composer;
        self.recompute(true);
    }

    pub fn toggle_thoughts(&mut self) {
        self.thoughts_open = !self.thoughts_open;
        self.forget_thoughts();
        self.palette = None;
        self.notice = if self.thoughts_open { "Reasoning shown".into() } else { "Reasoning folded".into() };
    }
    fn thoughts(&self) -> impl Iterator<Item = (&str, &str)> {
        self.folded.iter().flat_map(|folded| &folded.turns).flat_map(|turn| turn.process.iter().chain(&turn.work_after)).flat_map(|process| &process.steps).filter_map(|step| match step { Step::Thought { id, text, .. } => Some((id.as_str(), text.as_str())), _ => None })
    }
    /// Every thought goes back to what the chat-wide choice says.
    pub(crate) fn forget_thoughts(&mut self) {
        let keys = self.thoughts().flat_map(|(id, _)| [id.to_owned(), shut(id)]).collect::<Vec<_>>();
        for key in keys { self.open.remove(&key); }
    }

    /// The composer command owns its draft; sending only happens on the next Enter.
    #[doc(hidden)]
    pub fn apply_composer_action_for_test(&mut self, action: crate::composer::EditAction) { self.edit(action); }

    pub fn show_failed_call(&mut self) {
        self.palette = None;
        let Some((head, failed)) = self.folded.as_ref().into_iter().flat_map(|folded| &folded.turns).filter_map(|turn| turn.process.as_ref()).rev().find_map(|process| process.steps.iter().rev().find_map(|step| match step { Step::Tool(call) if call.status == awui_view::model::Status::Failed => Some((process.id.clone(), call.id.clone())), _ => None })) else { self.notice = "No call has failed in this chat".into(); return };
        self.open.remove(&shut(&head));
        self.focus = Focus::Processes;
        self.selected_process = self.process_ids().iter().position(|id| id == &failed).unwrap_or(0);
    }

    /// Fold every run to its summary, or show every run again. What was opened inside a run stays opened.
    pub fn toggle_work(&mut self) {
        if self.work_expanded { self.open.extend(self.process_heads().iter().map(|id| shut(id))); } else { self.show_all_runs(); }
        self.work_expanded = !self.work_expanded;
        if self.focus == Focus::Processes { self.focus = Focus::Composer; }
    }
    pub(crate) fn show_all_runs(&mut self) { for id in self.process_heads() { self.open.remove(&shut(&id)); } }

    fn turn_count(&self) -> usize { self.folded.as_ref().map_or(0, |folded| folded.turns.len()) }
    fn turn_of_process(&self) -> usize {
        let id = self.process_ids().get(self.selected_process).cloned().unwrap_or_default();
        self.folded.as_ref().and_then(|folded| folded.turns.iter().position(|turn| turn.process.iter().chain(turn.work_after.iter()).any(|process| process.id == id || process.steps.iter().any(|step| step_id(step) == Some(id.as_str()))))).unwrap_or(usize::MAX)
    }
    fn turn_run(&self) -> Option<String> { self.folded.as_ref()?.turns.get(self.selected_turn)?.process.iter().chain(self.folded.as_ref()?.turns.get(self.selected_turn)?.work_after.iter()).next().map(|process| process.id.clone()) }
    /// Scroll no further than the selected turn needs: its end when it fits, its start when it does not.
    fn reveal_turn(&mut self) {
        let (width, height, _) = self.viewport;
        let lines = self.transcript(width);
        let Some(first) = lines.iter().position(|line| line.turn_index == Some(self.selected_turn)) else { return };
        let last = lines.iter().rposition(|line| line.turn_index == Some(self.selected_turn)).unwrap_or(first);
        self.reveal(first, last, lines.len(), height as usize);
    }
    fn reveal(&mut self, first: usize, last: usize, total: usize, height: usize) {
        let top = self.visible_scroll(height, self.viewport.0);
        let wanted = if first < top || last + 1 - first >= height { first } else if last + 2 > top + height { last + 2 - height } else { return };
        self.follow = false;
        self.scroll = wanted.min(total.saturating_sub(height));
    }

    pub fn patch_choice(&mut self, patch: serde_json::Value, notice: &str) {
        if let Some(session) = &self.session {
            match session.patch_config(patch) { Ok(()) => { self.notice = notice.into(); self.recompute(true); }, Err(error) => self.notice = format!("Could not change that: {error}") }
        } else { self.notice = "Open a chat first.".into(); }
    }

    pub fn pick_model(&mut self, model: &str) { self.patch_choice(serde_json::json!({"model": model}), "Model changed"); }

    pub fn select_match(&mut self, at: usize) {
        if let Some(find) = &mut self.find { find.selected = at.min(find.matches.len().saturating_sub(1)); }
        crate::find::land(self);
    }



    fn send(&mut self) {
        let text = self.composer.draft.text.clone();
        if self.composer.slash_menu(false).is_some_and(|commands| !commands.is_empty()) && !self.draft().text.contains(char::is_whitespace) {
            self.edit(crate::composer::EditAction::Complete(false));
            return;
        }
        // awui's own commands never reach the agent as words.
        if let Some(side) = awui_view::chat_actions::side_command(&text) { crate::assist::side(self, &side.arg, None); return; }
        match awui_view::chat_actions::app_command(&text).map(|command| (command.name, command.arg)) {
            Some((name, _)) if name == "new" => { self.composer.clear(); self.new_chat(); return; }
            Some((name, focus)) if name == "compact" => {
                match self.session.as_ref().map(|session| session.compact_with(&focus)) {
                    Some(Ok(())) => { self.composer.clear(); self.notice = "Context compacted".into(); }
                    Some(Err(error)) => self.notice = format!("Could not compact: {error}"),
                    None => self.notice = "Open a chat first.".into(),
                }
                return;
            }
            _ => {}
        }
        if self.session.is_none() {
            self.stash_tab();
            self.new_chat();
            self.composer.set_text(text.clone());
        }
        crate::voice::stop_reading(self);
        // A chat that could not be made leaves the draft where it was.
        let Some(session) = &self.session else { return };
        if text.trim().is_empty() { self.notice = "Type a prompt first.".into(); return; }
        if let Some(title) = text.trim().strip_prefix("/rename ") {
            match session.rename(title.trim()) { Ok(_) => { self.composer.clear(); self.notice = "Chat renamed".into(); }, Err(error) => self.notice = format!("Could not rename: {error}"), }
            return;
        }
        match session.send(&text) {
            Ok(()) => { self.composer.clear(); self.notice.clear(); },
            Err(error) => self.notice = format!("Could not send: {error}"),
        }
    }

    pub fn stop(&mut self) {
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
    pub(crate) fn process_heads(&self) -> Vec<String> {
        self.folded.as_ref().map(|folded| folded.turns.iter().flat_map(|turn| turn.process.iter().chain(turn.work_after.iter())).map(|process| process.id.clone()).collect()).unwrap_or_default()
    }

    pub fn latest_process(&self) -> Option<String> { self.process_heads().last().cloned() }

    pub fn process_ids(&self) -> Vec<String> {
        let Some(folded) = &self.folded else { return Vec::new() };
        let mut ids = Vec::new();
        for process in folded.turns.iter().flat_map(|turn| turn.process.iter().chain(turn.work_after.iter())) {
            ids.push(process.id.clone());
            if !run_open(&self.open, &process.id) { continue; }
            for entry in crate::turn_cards::arrange(process) {
                match entry {
                    crate::turn_cards::Entry::One(step) => ids.extend(opens(step).map(str::to_string)),
                    crate::turn_cards::Entry::Explored { id, calls } => {
                        let open = self.open.contains(&id);
                        ids.push(id);
                        if open { ids.extend(calls.iter().filter(|call| call.has_body()).map(|call| call.id.clone())); }
                    }
                }
            }
        }
        ids
    }

    /// Toggle the selected row. Without one selected, go to the newest run first.
    fn toggle_process(&mut self) {
        if self.focus != Focus::Processes {
            let Some(id) = self.latest_process() else { return };
            self.focus = Focus::Processes;
            self.selected_process = self.process_ids().iter().position(|each| *each == id).unwrap_or(0);
            return;
        }
        let Some(id) = self.process_ids().get(self.selected_process).cloned() else { self.focus = Focus::Composer; return };
        self.toggle_id(&id);
        // A folded run takes its rows out of the list; the selection stays on the run itself.
        self.selected_process = self.process_ids().iter().position(|each| *each == id).unwrap_or(0);
    }
    pub fn toggle_id(&mut self, id: &str) {
        // A thought in view opens to its whole text when there is more of it, and folds to its label when there is not.
        let long = self.thoughts().find(|(thought, _)| *thought == id).map(|(_, text)| crate::turn_cards::long_thought(text, self.viewport.0.max(1)));
        if let Some(long) = long {
            if !self.open.remove(&shut(id)) && !self.open.remove(id) { self.open.insert(if self.thoughts_open && !long { shut(id) } else { id.to_string() }); }
            return;
        }
        let key = if self.is_process_head(id) { shut(id) } else { id.to_string() };
        if !self.open.remove(&key) { self.open.insert(key); }
    }

    pub fn selected_process_id(&self) -> Option<String> { (self.focus == Focus::Processes).then(|| self.process_ids().get(self.selected_process).cloned()).flatten() }
    /// Reveal the focused call as its body opens; a one-line head does not hide it below the pane.
    pub fn ensure_process_visible(&mut self) {
        if self.focus != Focus::Processes { return; }
        let (width, height, _) = self.viewport;
        let lines = self.transcript(width);
        let selected = self.selected_process_id();
        let Some(first) = selected.and_then(|id| lines.iter().position(|line| line.process.as_ref() == Some(&id) || line.run.as_ref() == Some(&id))) else { return };
        self.reveal(first, first, lines.len(), height as usize);
    }
    fn is_process_head(&self, id: &str) -> bool { self.process_heads().iter().any(|head| head == id) }

}


fn item_may_hold_images(item: &Value) -> bool {
    matches!(item.get("kind").and_then(Value::as_str), Some("user" | "tool"))
}

/// The per-turn look inputs beyond width and links: open folds it reads, whether it draws pictures, and whether it draws pages (which depend on base and chat).
fn turn_dependencies(turn: &awui_view::model::Turn, raw: Option<&awui_view::turns::Turn>) -> (Vec<String>, bool, bool) {
    let mut keys = vec![format!("files:{}", turn.id)];
    for process in turn.process.iter().chain(&turn.work_after) {
        keys.push(format!("{SHUT}{}", process.id));
        keys.push(process.id.clone());
        keys.extend(crate::turn_cards::arrange(process).into_iter().filter_map(|entry| match entry { crate::turn_cards::Entry::Explored { id, .. } => Some(id), _ => None }));
        for step in &process.steps {
            match step {
                Step::Tool(call) => keys.push(call.id.clone()),
                Step::Agents { id, .. } => keys.push(id.clone()),
                Step::Thought { id, .. } => keys.extend([id.clone(), shut(id)]),
                Step::Notice(notice) => keys.push(notice.id.clone()),
                _ => {}
            }
        }
    }
    keys.sort();
    keys.dedup();
    let pages = !turn.pages.is_empty();
    let mut images = pages;
    if let Some(raw) = raw {
        if raw.prompt.as_ref().and_then(|prompt| prompt.images.as_deref()).is_some_and(|images| !images.is_empty()) { images = true; }
        for item in raw.process.iter().chain(&raw.work_after) {
            if let awui_view::turns::ChatItem::Tool(tool) = item && tool.extra.get("images").and_then(Value::as_array).is_some_and(|images| !images.is_empty()) { images = true; }
        }
    }
    (keys, images, pages)
}

/// A run is drawn open unless it was folded by hand, so the folded ones are what `open` remembers.
const SHUT: &str = "shut:";
pub fn shut(id: &str) -> String { format!("{SHUT}{id}") }
pub fn run_open(open: &HashSet<String>, id: &str) -> bool { !open.contains(&shut(id)) }
/// The step a press can open, when it has anything to open onto.
pub fn opens(step: &Step) -> Option<&str> { step_id(step).filter(|_| !matches!(step, Step::Tool(call) if !call.has_body() && call.kind != awui_view::model::Kind::Script)) }
pub fn step_id(step: &Step) -> Option<&str> { match step { Step::Tool(call) => Some(&call.id), Step::Thought { id, .. } => Some(id), Step::Agents { id, .. } => Some(id), _ => None } }

/// How long the activity mark holds one of its two shapes.
pub const ACTIVITY_MS: i64 = 450;
/// The one moving mark: `*` and `+` in turn, and a still `*` with reduced motion.
pub fn activity(reduced: bool, wall_ms: i64) -> &'static str { if !reduced && wall_ms.div_euclid(ACTIVITY_MS) % 2 == 1 { "+" } else { "*" } }

pub fn now_ms() -> i64 { SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as i64 }


#[doc(hidden)]
pub fn fixture_session() -> Session { fixture_session_id("recorded") }

#[doc(hidden)]
pub fn fixture_session_id(id: &str) -> Session {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).expect("test listener");
    let base = format!("http://{}", listener.local_addr().expect("local address"));
    let body = {
        let raw: serde_json::Value = serde_json::from_str(include_str!("../../../tests/fixtures/chats/showcase.json")).expect("showcase value");
        let mut snapshot = serde_json::Map::new();
        snapshot.insert("chatId".into(), serde_json::Value::String(id.into()));
        snapshot.insert("harnessId".into(), serde_json::Value::String("fake".into()));
        snapshot.insert("sessionId".into(), serde_json::Value::String(format!("fake:{id}")));
        snapshot.insert("status".into(), serde_json::Value::String("idle".into()));
        snapshot.insert("title".into(), serde_json::Value::String("Recorded showcase".into()));
        snapshot.insert("workspace".into(), serde_json::json!({"id":"project","name":"Project","path":"/tmp/project"}));
        snapshot.insert("config".into(), serde_json::json!({"models":[{"key":"fake/echo","id":"echo","provider":"fake","name":"Echo"}]}));
        snapshot.insert("capabilities".into(), serde_json::json!({"supportsCompact":true}));
        snapshot.extend(raw.as_object().cloned().unwrap_or_default());
        serde_json::Value::Object(snapshot).to_string()
    };
    let response = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).into_bytes();
    std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().expect("fixture connection");
        let mut head = [0_u8; 1024];
        let _ = socket.read(&mut head).expect("fixture request");
        socket.write_all(&response).expect("fixture snapshot");
    });
    Session::open(&base, id).expect("fixture session")
}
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
    fn idle_app() -> App {
        let mut app = App::recorded_snapshot(serde_json::json!({"status":"idle","items":[{"kind":"user","id":"u","text":"hi","at":1000},{"kind":"tool","id":"t","name":"read","category":"read","status":"done","args":"{}","output":"x"},{"kind":"assistant","id":"a","text":"done","thinking":"","streaming":false,"at":2000,"endedAt":3000}]}));
        app.dirty = false;
        app
    }

    #[test]
    fn a_chat_opened_beside_an_unsent_draft_gets_a_tab_of_its_own() {
        let record = |id: &str| Session::recorded("http://127.0.0.1:9", id, serde_json::json!({"items":[],"status":"idle"}));
        let mut app = idle_app();
        let before = app.tabs.tabs.len();
        app.set_session(record("second"));
        assert_eq!(app.tabs.tabs.len(), before, "an empty composer has nothing to lose");
        app.composer.paste("not sent yet");
        app.set_session(record("third"));
        assert_eq!(app.tabs.tabs.len(), before + 1);
        assert!(app.composer.draft.text.is_empty());
        app.step_tab(-1);
        assert_eq!(app.composer.draft.text, "not sent yet");
    }

    #[test]
    fn a_reread_list_keeps_this_windows_project_and_takes_back_an_outage() {
        let mut app = idle_app();
        app.show_sidebar(crate::sidebar_nav::View::Projects);
        app.out_of_reach("cannot reach the awui server".into());
        app.enter_workspace(serde_json::from_value(serde_json::json!({"id":"empty","name":"empty","path":"/tmp/empty"})).unwrap());
        let (sender, receiver) = std::sync::mpsc::channel();
        sender.send(Ok(serde_json::from_value(serde_json::json!({"workspaces":[{"id":"one","name":"one","path":"/tmp/one"}],"sessions":[{"id":"s","harnessId":"fake","title":"S","workspaceId":"one"}]})).unwrap())).unwrap();
        app.rows_rx = Some(receiver);
        app.apply_background();
        let listed = |app: &App, id: &str| app.rows.iter().any(|row| matches!(row, SidebarRow::Project { workspace, current, .. } if workspace.id == id && *current));
        assert!(app.notice.is_empty(), "the server answers again");
        assert!(listed(&app, "empty"), "a reread keeps the project this window is in: {:?}", app.rows);
        app.set_session(Session::recorded("http://127.0.0.1:9", "other", serde_json::json!({"items":[],"status":"idle","workspace":{"id":"one","name":"one","path":"/tmp/one"}})));
        assert_eq!(app.workspace_id.as_deref(), Some("one"));
        assert!(listed(&app, "one"));
    }

    #[test]
    fn a_draft_of_spaces_that_was_not_sent_can_still_be_typed_into() {
        let mut app = idle_app();
        app.composer.paste("   ");
        app.send();
        app.composer.insert('x');
        assert_eq!(app.composer.draft.text, "   x");
    }

    #[test]
    fn a_background_read_is_applied_by_a_later_tick() {
        let mut app = idle_app();
        app.last_list = Instant::now();
        app.background = true;
        let (answer, wait) = std::sync::mpsc::channel::<&str>();
        app.later("test", move || wait.recv().unwrap(), |app, words| app.notice = words.into());
        app.tick();
        assert!(app.reading("test") && app.notice.is_empty(), "the window goes on meanwhile");
        answer.send("here").unwrap();
        let end = Instant::now() + Duration::from_secs(10);
        while app.reading("test") && Instant::now() < end { app.tick(); std::thread::yield_now(); }
        assert_eq!(app.notice, "here");
    }

    #[test]
    fn an_idle_chat_has_no_self_driven_frame_and_each_moving_thing_asks_for_one() {
        let mut app = idle_app();
        let now = Instant::now();
        let wall = 1_796_788_000_000i64;
        assert_eq!(app.needs_frame_at(now, wall), None, "nothing moves at rest");

        // A running agent (live fold) asks for the stream cadence.
        let running = App::recorded_snapshot(serde_json::json!({"status":"running","items":[{"kind":"user","id":"u","text":"go","at":1},{"kind":"tool","id":"t","name":"read","category":"read","status":"running","args":"{}"}]}));
        assert_eq!(running.needs_frame_at(now, 450_000 + 100), Some(Duration::from_millis(350)), "a running agent turns its one mark over every 450 ms");
        assert_ne!(activity(false, 0), activity(false, 450), "the mark has two shapes");
        assert_eq!(activity(true, 0), activity(true, 450), "and one with reduced motion");

        // A live subagent row keeps the frame moving too.
        let sub = App::recorded_snapshot(serde_json::json!({"status":"idle","items":[{"kind":"user","id":"u","text":"go","at":1},{"kind":"tool","id":"t","name":"task","category":"agent","status":"done","args":"{}","subagents":{"runs":[{"id":"r","agent":"scout","task":"look","status":"running"}]}}]}));
        assert!(sub.needs_frame_at(now, wall).is_some(), "a live subagent row moves");

        // Another session at work is a still mark in the sidebar.
        app.overview = serde_json::from_value(serde_json::json!({"workspaces":[{"id":"p","path":"/p","name":"P"}],"sessions":[{"id":"s","harnessId":"fake","title":"Busy","workspaceId":"p","status":"running"}]})).unwrap();
        let rows = crate::sidebar::rows(&app);
        app.set_rows(rows);
        assert_eq!(app.needs_frame_at(now, wall + 50), None, "the sidebar never animates");

        // The dictation clock ticks once a second while recording.
        app.set_rows(Vec::new());
        app.voice.active = Some(crate::voice::Active { phase: awui_view::voice::DictationPhase::Recording, started_at: Instant::now() - Duration::from_millis(250), recorder: None, receiver: None, chat_id: "recorded".into() });
        let wait = app.needs_frame_at(now, wall).expect("dictation clock");
        assert!(wait <= Duration::from_millis(1000) && wait > Duration::from_millis(700), "the next whole second: {wait:?}");
        app.voice.active = None;

        // A pending request with a deadline wakes at that deadline.
        app.folded.as_mut().unwrap().requests = vec![awui_view::model::Request { id: "q".into(), kind: RequestKind::Approval, title: "Allow?".into(), detail: String::new(), subject: String::new(), waited: 0, expires_at: Some(wall as u64 + 2_500), details: vec![], prefill: String::new(), placeholder: String::new() }];
        assert_eq!(app.needs_frame_at(now, wall), Some(Duration::from_millis(2_500)), "the request's deadline");

        // The cold-resume tip appears when the cache expires, and a warm cache asks for a frame then.
        let mut warm = idle_app();
        warm.session.as_mut().unwrap().value["capabilities"] = serde_json::json!({"supportsCompact": true});
        warm.session.as_mut().unwrap().value["context"] = serde_json::json!({"tokens": 250_000});
        warm.session.as_mut().unwrap().value["usage"] = serde_json::json!({"promptCacheExpiresAt": (wall + 60_000) as f64});
        warm.recompute(true);
        assert_eq!(warm.needs_frame_at(now, wall), Some(Duration::from_millis(60_000)), "the tip appears at expiry");
        // Once the hint is shown, its "expired … ago" advances once a minute.
        warm.session.as_mut().unwrap().value["usage"] = serde_json::json!({"promptCacheExpiresAt": (wall - 3_600_000) as f64});
        warm.recompute(true);
        assert_eq!(warm.needs_frame_at(now, wall), Some(Duration::from_millis(60_000)), "the tip's age advances each minute");

        // A sidebar age label wakes when it crosses its next minute.
        let mut aged = idle_app();
        aged.workspace_id = Some("p".into());
        aged.overview = serde_json::from_value(serde_json::json!({"workspaces":[{"id":"p","path":"/p","name":"P"}],"sessions":[{"id":"s","harnessId":"fake","title":"Old","workspaceId":"p","status":"idle","updatedAt":"2026-12-05T00:00:00Z"}]})).unwrap();
        let rows = crate::sidebar::rows(&aged);
        aged.set_rows(rows);
        assert!(aged.rows.iter().any(|row| matches!(row, SidebarRow::Session { .. })), "the aged row is listed: {:?}", aged.rows);
        let at = crate::sidebar_nav::parse_iso("2026-12-05T00:00:00Z");
        assert_eq!(aged.needs_frame_at(now, at + 30_000), Some(Duration::from_millis(30_000)), "the age label reaches 1m");

        // A background job still running keeps its elapsed row moving.
        let job = App::recorded_snapshot(serde_json::json!({"status":"idle","items":[{"kind":"user","id":"u","text":"go","at":1},{"kind":"tool","id":"t","name":"bash","category":"command","status":"done","args":"{}","jobs":[{"id":"j","kind":"shell","status":"running","label":"cargo test","startedAt":1}]}]}));
        assert!(job.needs_frame_at(now, wall).is_some(), "a running background job row moves");
    }

    #[test]
    fn sidebar_age_deadline_is_cached_and_rolls_over_at_each_boundary() {
        let mut app = idle_app();
        app.workspace_id = Some("p".into());
        app.overview = serde_json::from_value(serde_json::json!({
            "workspaces":[{"id":"p","path":"/p","name":"P"}],
            "sessions":[
                {"id":"a","harnessId":"fake","title":"A","workspaceId":"p","updatedAt":"2026-12-05T00:00:00Z"},
                {"id":"b","harnessId":"fake","title":"B","workspaceId":"p","updatedAt":"2026-12-05T00:00:30Z"}
            ]
        })).unwrap();
        let rows = crate::sidebar::rows(&app);
        app.set_rows(rows);
        let now = Instant::now();
        let at = crate::sidebar_nav::parse_iso("2026-12-05T00:00:00Z");
        // Both rows: a crosses at +60s and b at +90s, so the earliest boundary is 50s away.
        assert_eq!(app.needs_frame_at(now, at + 10_000), Some(Duration::from_millis(50_000)));
        assert_eq!(app.needs_frame_at(now, at + 59_999), Some(Duration::from_millis(1)));
        // At the boundary the deadline rolls to the next row's minute, not the one reached.
        assert_eq!(app.needs_frame_at(now, at + 60_000), Some(Duration::from_millis(30_000)));
        assert_eq!(app.needs_frame_at(now, at + 89_999), Some(Duration::from_millis(1)));
        assert_eq!(app.needs_frame_at(now, at + 90_000), Some(Duration::from_millis(30_000)));
        assert_eq!(app.needs_frame_at(now, at + 120_000), Some(Duration::from_millis(30_000)));
        // Hiding the sidebar removes its wake, and a rows change drops the cached parsed times.
        app.sidebar_visible = false;
        assert_eq!(app.needs_frame_at(now, at + 60_000), None);
        app.sidebar_visible = true;
        app.set_rows(Vec::new());
        assert_eq!(app.needs_frame_at(now, at + 60_000), None);

        // Hour and day boundaries recompute the same way.
        let mut hour = idle_app();
        hour.workspace_id = Some("p".into());
        hour.overview = serde_json::from_value(serde_json::json!({
            "workspaces":[{"id":"p","path":"/p","name":"P"}],
            "sessions":[{"id":"h","harnessId":"fake","title":"H","workspaceId":"p","updatedAt":"2026-12-05T00:00:00Z"}]
        })).unwrap();
        let rows = crate::sidebar::rows(&hour);
        hour.set_rows(rows);
        assert_eq!(hour.needs_frame_at(now, at + 3_599_000), Some(Duration::from_millis(1_000)));
        assert_eq!(hour.needs_frame_at(now, at + 3_600_000), Some(Duration::from_millis(3_600_000)));
        assert_eq!(hour.needs_frame_at(now, at + 86_399_000), Some(Duration::from_millis(1_000)));
        assert_eq!(hour.needs_frame_at(now, at + 86_400_000), Some(Duration::from_millis(86_400_000)));
    }

    #[test]
    fn a_clock_comes_due_once_its_second_has_passed_and_is_set_again_by_the_draw() {
        let mut app = idle_app();
        let (drawn, wall) = (Instant::now(), 1_796_788_000_000i64);
        app.mark_drawn_at(drawn, wall);
        assert!(!app.frame_due(drawn + Duration::from_secs(3600)), "a resting chat never comes due");
        app.voice.active = Some(crate::voice::Active { phase: awui_view::voice::DictationPhase::Recording, started_at: drawn, recorder: None, receiver: None, chat_id: "recorded".into() });
        app.mark_drawn_at(drawn, wall);
        assert!(!app.frame_due(drawn));
        assert!(app.frame_due(drawn + Duration::from_millis(1001)), "the next second is drawn");
        app.mark_drawn_at(drawn + Duration::from_millis(1001), wall + 1001);
        assert!(!app.frame_due(drawn + Duration::from_millis(1002)));
        app.dirty = true;
        assert!(app.frame_due(drawn), "a change draws at once");
    }

    #[test]
    fn tick_draws_nothing_at_rest_and_marks_dirty_when_a_stream_changes() {
        let mut app = idle_app();
        app.last_list = Instant::now();
        app.tick();
        assert!(!app.dirty, "an idle tick draws nothing");
        app.session.as_mut().unwrap().value["status"] = serde_json::json!("running");
        app.recompute(true);
        assert!(app.dirty, "a changed record marks the frame dirty");
    }

    #[test]
    fn transcript_rows_are_reused_until_the_fold_open_set_or_width_changes() {
        let mut app = idle_app();
        let first = app.transcript(60);
        let again = app.transcript(60);
        assert!(Rc::ptr_eq(&first, &again), "the same chat at the same width reuses its rows");
        let narrower = app.transcript(40);
        assert!(!Rc::ptr_eq(&first, &narrower));
        app.open.insert(shut(&app.latest_process().expect("process")));
        let opened = app.transcript(60);
        assert!(!Rc::ptr_eq(&first, &opened));
        app.folded = Some(fold(&serde_json::json!({"status":"idle","items":[{"kind":"user","id":"u","text":"changed","at":1}]})));
        let folded = app.transcript(60);
        assert!(!Rc::ptr_eq(&opened, &folded));
        assert!(folded.iter().any(|row| row.cells.iter().any(|cell| cell.text.contains("changed"))));
    }

    fn full_rows(app: &App, width: usize) -> Vec<Visible> {
        let folded = app.folded.as_ref().expect("folded");
        let picked = (app.focus == Focus::Turns).then(|| (app.selected_turn, crate::palette::turn_keys(app)));
        let look = crate::transcript::Look { open: &app.open, width, picked, images: &app.images, links: false, icons: app.icons, thoughts: app.thoughts_open, workspace: app.session.as_ref().and_then(|session| session.value.pointer("/workspace/path")).and_then(Value::as_str).unwrap_or(""), base: &app.base, chat: app.session.as_ref().map_or("", |session| session.chat_id.as_str()) };
        crate::transcript::rows(&folded.turns, &folded.source, &look)
    }

    #[test]
    fn cached_transcript_matches_a_full_build_across_streaming_and_look_changes() {
        let mut app = App::recorded_snapshot(serde_json::json!({"status":"running","items":[
            {"kind":"user","id":"u0","text":"first prompt","at":1},
            {"kind":"assistant","id":"a0","text":"first answer","thinking":"thought","streaming":false,"at":2,"endedAt":3},
            {"kind":"user","id":"u1","text":"second prompt","at":4},
            {"kind":"tool","id":"t1","name":"bash","category":"command","status":"running","args":"{}","at":5}
        ]}));
        app.links = crate::links::LinkSetting::Off;
        app.folded = Some(fold(&app.session.as_ref().map_or(serde_json::Value::Null, |session| session.value.clone())));
        let check = |app: &App, width: usize, label: &str| {
            let cached = app.transcript(width);
            assert_eq!(*cached, full_rows(app, width), "{label}");
        };
        check(&app, 60, "initial");
        let mut value = app.session.as_ref().unwrap().value.clone();
        value["items"][1]["text"] = serde_json::json!("first answer streamed more words");
        app.session.as_mut().unwrap().value = value.clone();
        app.folded = Some(fold(&value));
        check(&app, 60, "streamed answer");
        value["items"][1]["thinking"] = serde_json::json!("a longer streamed thought");
        value["items"][3]["output"] = serde_json::json!("tool output line");
        app.session.as_mut().unwrap().value = value.clone();
        app.folded = Some(fold(&value));
        check(&app, 60, "streamed thought and tool");
        value["items"].as_array_mut().unwrap().push(serde_json::json!({"kind":"user","id":"u2","text":"third prompt","at":9}));
        value["items"].as_array_mut().unwrap().push(serde_json::json!({"kind":"assistant","id":"a2","text":"third answer","streaming":false,"at":10,"endedAt":11}));
        app.session.as_mut().unwrap().value = value.clone();
        app.folded = Some(fold(&value));
        check(&app, 60, "appended turn");
        value["status"] = serde_json::json!("idle");
        value["items"][3]["status"] = serde_json::json!("done");
        app.session.as_mut().unwrap().value = value.clone();
        app.folded = Some(fold(&value));
        check(&app, 60, "settled");
        check(&app, 32, "width change");
        app.open.insert("t1".into());
        check(&app, 32, "opened call");
        app.open.insert(shut("process-u1-1"));
        check(&app, 32, "folded run");
        app.focus = Focus::Turns;
        app.selected_turn = 1;
        check(&app, 32, "selected turn");
        app.selected_turn = 0;
        check(&app, 32, "selected another turn");
        app.focus = Focus::Composer;

        let mut with_image = App::recorded_snapshot(serde_json::json!({"status":"idle","items":[
            {"kind":"user","id":"u","text":"look","at":1,"images":[{"id":"pic","mimeType":"image/png"}]}
        ]}));
        with_image.links = crate::links::LinkSetting::Off;
        with_image.folded = Some(fold(&with_image.session.as_ref().map_or(serde_json::Value::Null, |session| session.value.clone())));
        check(&with_image, 60, "before image load");
        let reference = crate::images::Reference { id: "pic".into(), mime_type: "image/png".into() };
        with_image.images.request(&with_image.client, &[reference], &with_image.theme);
        check(&with_image, 60, "after image load");
    }


    #[test]
    fn image_references_added_to_a_streamed_item_are_requested() {
        let mut app = App::recorded_snapshot(serde_json::json!({"status":"running","items":[
            {"kind":"user","id":"u","text":"look","at":1},
            {"kind":"tool","id":"t","name":"read","category":"read","status":"running","args":"{}","at":2}
        ]}));
        app.recompute(true);
        let mut item = app.session.as_ref().unwrap().value["items"][1].clone();
        item["images"] = serde_json::json!([{"id":"pic","mimeType":"image/png"}]);
        assert!(app.session.as_mut().unwrap().apply_event(&serde_json::json!({"type":"item","item":item})));
        app.recompute(true);
        assert_eq!(app.images.len(), 1, "the updated streamed item requested its new picture");
    }
    #[test]
    fn find_refresh_returns_at_once_without_an_open_find_or_a_query() {
        let mut app = idle_app();
        assert!(!crate::find::refresh(&mut app), "no find open does no work");
        app.find = Some(crate::find::Find::new(String::new()));
        assert!(!crate::find::refresh(&mut app), "a blank query searches nothing");
        app.find.as_mut().unwrap().query = "done".into();
        assert!(crate::find::refresh(&mut app), "a real query updates matches");
        assert_eq!(app.find.as_ref().unwrap().matches.len(), 1);
    }

    #[test]
    fn background_answers_apply_on_the_tick_and_a_git_answer_for_another_chat_is_dropped() {
        let mut app = idle_app();
        app.last_list = Instant::now();
        let (sender, receiver) = std::sync::mpsc::channel();
        app.git_rx = Some(receiver);
        let status: awui_view::git_words::GitStatus = serde_json::from_value(serde_json::json!({"branch":"other"})).unwrap();
        sender.send(("another-chat".into(), Some(status))).unwrap();
        app.tick();
        assert!(app.git.is_none(), "a stale chat's git answer is dropped");
        assert!(app.git_rx.is_none());
        let (sender, receiver) = std::sync::mpsc::channel();
        app.git_rx = Some(receiver);
        let status: awui_view::git_words::GitStatus = serde_json::from_value(serde_json::json!({"branch":"master"})).unwrap();
        sender.send(("recorded".into(), Some(status))).unwrap();
        app.tick();
        assert_eq!(app.git.as_ref().and_then(|git| git.branch.as_deref()), Some("master"));
        assert!(app.dirty);
        let (sender, receiver) = std::sync::mpsc::channel();
        app.rows_rx = Some(receiver);
        let overview: SessionsOverview = serde_json::from_value(serde_json::json!({"sessions":[{"id":"fresh","harnessId":"fake","title":"Fresh"}]})).unwrap();
        sender.send(Ok(overview)).unwrap();
        app.tick();
        assert_eq!(app.overview.sessions.len(), 1);
        assert!(app.rows_rx.is_none());
    }

    #[test]
    fn work_is_shown_until_it_is_folded_and_scrolling_stays_bounded() {
        let value = serde_json::from_str(include_str!("../../../tests/fixtures/chats/showcase.json")).unwrap();
        let mut app = App::recorded(value);
        assert!(app.selected_process_id().is_none());
        let shown = app.transcript(64).len();
        app.action(Action::Space, 20);
        let head = app.selected_process_id().expect("the newest run is selected");
        assert_eq!(app.focus, Focus::Processes);
        app.action(Action::Enter, 20);
        assert!(!run_open(&app.open, &head));
        assert!(app.transcript(64).len() < shown, "a folded run is its summary");
        assert_eq!(app.selected_process_id().as_deref(), Some(head.as_str()), "folding keeps the selection");
        app.action(Action::Enter, 20);
        assert_eq!(app.transcript(64).len(), shown, "and opens again");
        app.action(Action::ProcessNext, 20);
        let call = app.selected_process_id().unwrap();
        assert_ne!(call, head);
        app.action(Action::Enter, 20);
        assert!(app.open.contains(&call) && app.transcript(64).len() > shown, "a call opens its own detail");
        app.toggle_work();
        assert!(app.process_heads().iter().all(|id| !run_open(&app.open, id)));
        app.toggle_work();
        assert!(app.process_heads().iter().all(|id| run_open(&app.open, id)) && app.open.contains(&call), "what was opened inside a run stays open");
        app.action(Action::FocusTurns, 20);
        assert_eq!(app.focus, Focus::Turns);
        app.action(Action::Home, 20);
        assert_eq!(app.visible_scroll(3, 64), 0);
        app.action(Action::Scroll(1), 20);
        assert_eq!(app.visible_scroll(3, 64), 1);
        app.action(Action::Scroll(-1), 20);
        assert_eq!(app.visible_scroll(3, 64), 0);
        app.action(Action::Bottom, 20);
        assert!(app.visible_scroll(3, 64) > 0);
        app.action(Action::Scroll(10), 20);
        assert_eq!(app.visible_scroll(3, 64), app.transcript(64).len().saturating_sub(3));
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
        assert_eq!(app.visible_scroll(3, 48), app.transcript(48).len().saturating_sub(3));
        app.action(Action::Scroll(i32::MIN), 3);
        assert!(app.visible_scroll(3, 48) <= app.transcript(48).len().saturating_sub(3));
        app.action(Action::Bottom, 3);
        app.action(Action::Scroll(i32::MAX), 3);
        assert!(app.visible_scroll(3, 48) <= app.transcript(48).len().saturating_sub(3));
    }
}
