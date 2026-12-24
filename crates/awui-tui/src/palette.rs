//! The command palette and the Ctrl+X which-key panel. One table supplies the hints, bindings and actions.
//! Ranking belongs to awui-view; commands the server and the view model can already serve run here,
//! and the ones that still need a surface this client does not draw say so by name rather than
//! aliasing another feature.
use crate::actions::{Command, Outcome};
use crate::app::App;
use crate::conversation_ops;
use crate::input::KeyBinding;
use crate::picker::PickerKind;
use crate::request_pane;
use awui_view::palette::{PaletteItem, rank_items};
use std::ops::Range;

pub const UNAVAILABLE: &str = "That command needs a surface this Rust client does not have yet. See docs/terminal.md.";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PaletteAction {
    New, NewTab, SwitchTab(usize), StepTab(i32), CloseTab, MoveTab(i32),
    Stop, Compact, Picker(PickerKind), PickModel(String), PickThinking(String), PickHarness(String),
    Find, ClearFind, BrowseSessions, ToggleSidebar, ToggleWork, ToggleStyle, ToggleThoughts, ToggleIcons, Quit,
    History, ShowFailedCall, RenameDraft, CycleWidth, SetWidth(awui_view::chat_width::ChatWidth),
    OpenSession(String), Dictate, ReadAloud, Delegated, Board, Team, Undo, PutBack, Handoff,
    WorkPane(crate::app::WorkPaneKind),
    /// A server-backed command this module and a key both route.
    Run(Command),
    /// The two-step searches: open the query sheet, run its text, then open a hit.
    SearchChats, SearchNow, OpenFound { harness: String, workspace: String, session: String, live: Option<String> },
    /// The prompt editor: the palette is the text field, `SubmitEdit` replaces the message.
    SubmitEdit { through: u64 },
    /// The project file picker, then one file's read-only content.
    PickFile, OpenFile { path: String },
    /// A read-only row in a content surface; Enter closes it without running anything.
    Content,
    Unavailable(&'static str),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub item: PaletteItem,
    pub action: PaletteAction,
    pub disabled: Option<String>,
}

#[derive(Clone, Debug)]
pub struct Palette {
    pub title: String,
    pub query: String,
    pub selected: usize,
    /// A content surface closes on Enter instead of running the selected row.
    pub content: bool,
    entries: Vec<Entry>,
    matches: Vec<Entry>,
    retain: bool,
    limit: usize,
}

impl Palette {
    pub fn new(title: &str, entries: Vec<Entry>) -> Self {
        let matches = rank(&entries, "", 60);
        Self { title: title.into(), query: String::new(), selected: 0, content: false, entries, matches, retain: false, limit: 60 }
    }
    /// A sheet whose rows do not filter: the query is the text being typed (a search, or the prompt
    /// an edit replaces), so the one row under it must stay reachable through every keystroke.
    pub fn querying(title: &str, query: &str, entries: Vec<Entry>) -> Self {
        Self { title: title.into(), query: query.into(), selected: 0, content: false, matches: entries.clone(), entries, retain: true, limit: 400 }
    }
    /// Read-only server content: searchable, one row per line, Enter closes.
    pub fn content(title: &str, entries: Vec<Entry>) -> Self {
        Self { title: title.into(), query: String::new(), selected: 0, content: true, matches: rank(&entries, "", 400), entries, retain: false, limit: 400 }
    }
    pub fn selected(&self) -> Option<&Entry> { self.matches.get(self.selected) }
    pub fn matches(&self) -> &[Entry] { &self.matches }
    pub fn insert(&mut self, character: char) { self.query.push(character); self.refine(); }
    pub fn backspace(&mut self) { self.query.pop(); self.refine(); }
    pub fn paste(&mut self, text: &str) { self.query.push_str(text); self.refine(); }
    fn refine(&mut self) {
        self.matches = if self.retain { self.entries.clone() } else { rank(&self.entries, &self.query, self.limit) };
        self.selected = 0;
    }
    pub fn previous(&mut self) { self.selected = self.selected.saturating_sub(1); }
    pub fn next(&mut self) { self.selected = (self.selected + 1).min(self.matches.len().saturating_sub(1)); }
    pub fn page(&self, height: usize) -> (Range<usize>, usize) {
        let height = height.max(1);
        let start = self.selected.saturating_sub(height.saturating_sub(1));
        (start..(start + height).min(self.matches.len()), start)
    }
}

fn rank(entries: &[Entry], query: &str, limit: usize) -> Vec<Entry> {
    let items = entries.iter().map(|entry| entry.item.clone()).collect::<Vec<_>>();
    rank_items(&items, query, limit).iter().filter_map(|item| entries.iter().find(|entry| entry.item.id == item.id).cloned()).collect()
}

/// The same LEADER_KEYS labels as `src/atui/keys.ts`; every key invokes the same table lookup.
pub const LEADER_KEYS: &[(&str, &str)] = &[
    ("b", "side panel"), ("s", "browse sessions"), ("r", "+history"), ("i", "info tab"),
    ("n", "new chat"), ("a", "new tab"), ("]", "next tab"), ("[", "previous tab"), ("w", "close tab"),
    ("m", "+model"), ("o", "reasoning"), ("t", "+thinking"), ("h", "hand off"), ("H", "GitHub"), ("c", "compact context"),
    ("z", "restore undone files"), ("d", "review changes"), ("j", "delegated work"), ("k", "agents dashboard"),
    ("T", "team: bots, threads"), ("p", "active work panel"), ("u", "git panel"), ("x", "run a command"),
    ("f", "compact or full"), ("e", "show all work"), ("v", "keybinds"), ("g", "glass mode"),
    ("l", "chat width"), ("q", "quit atui"),
];

pub fn leader_action(key: char) -> PaletteAction {
    match key {
        'b' => PaletteAction::ToggleSidebar, 's' => PaletteAction::BrowseSessions,
        'r' => PaletteAction::History,
        'i' => PaletteAction::WorkPane(crate::app::WorkPaneKind::Info),
        'n' => PaletteAction::New, 'a' => PaletteAction::NewTab,
        ']' => PaletteAction::StepTab(1), '[' => PaletteAction::StepTab(-1), 'w' => PaletteAction::CloseTab,
        'm' => PaletteAction::Picker(PickerKind::Model),
        'o' => PaletteAction::ToggleThoughts,
        't' => PaletteAction::Picker(PickerKind::Effort),
        'h' => PaletteAction::Handoff,
        'H' => PaletteAction::WorkPane(crate::app::WorkPaneKind::Github),
        'c' => PaletteAction::Compact,
        'z' => PaletteAction::PutBack, 'j' => PaletteAction::Delegated, 'k' => PaletteAction::Board, 'T' => PaletteAction::Team,
        'd' => PaletteAction::WorkPane(crate::app::WorkPaneKind::Review),
        'u' => PaletteAction::WorkPane(crate::app::WorkPaneKind::Git),
        'p' => PaletteAction::WorkPane(crate::app::WorkPaneKind::Active),
        'x' => PaletteAction::WorkPane(crate::app::WorkPaneKind::Terminal),
        'f' => PaletteAction::WorkPane(crate::app::WorkPaneKind::Info),
        'e' => PaletteAction::ToggleWork,
        'v' => PaletteAction::ToggleStyle, 'g' => PaletteAction::Unavailable(UNAVAILABLE), 'l' => PaletteAction::CycleWidth,
        'N' => PaletteAction::StepTab(1), 'P' => PaletteAction::StepTab(-1),
        'q' => PaletteAction::Quit,
        _ => PaletteAction::Unavailable("That Ctrl+X key is undefined"),
    }
}

pub fn leader_bindings() -> Vec<KeyBinding> {
    LEADER_KEYS.iter().map(|(key, label)| {
        let character = key.chars().next().unwrap_or('?');
        KeyBinding { key, help: label.trim_start_matches('+'), action: crate::input::Action::Leader(character) }
    }).collect()
}

fn group(id: &str) -> &'static str {
    match id {
        "dictate" | "read-aloud" | "new" | "new-tab" | "next-tab" | "prev-tab" | "close-tab" | "history" | "find" | "queue" | "timing" | "copy-answer" | "copy-turn" | "sessions" | "retry" | "edit" | "undo" | "fork" | "branches" | "put-back" | "quote" | "search-chats" => "Chats",
        "stop" | "review" | "board" | "rooms" | "team" | "delegated" | "active-work" | "run" | "compact" | "model" | "thinking" | "permission" | "refresh-models" | "handoff" | "harness" | "presets" => "Agent",
        "sidebar" | "panel" | "work" | "thoughts" | "keybinds" | "glass" | "icons" => "View",
        "git" | "github" | "usage" | "compare" | "race" | "open-file" | "refresh" => "Project",
        _ if id.starts_with("width:") => "View",
        _ => "More",
    }
}

fn command(items: &mut Vec<Entry>, id: &str, label: &str, hint: &str, action: PaletteAction, disabled: Option<String>) {
    let section = group(id).into();
    let search_only = (disabled.is_some() || matches!(action, PaletteAction::Unavailable(_)) || matches!(id, "prev-tab" | "quit" | "tab-move-left" | "tab-move-right")).then_some(true);
    items.push(Entry { item: PaletteItem { id: id.into(), section, label: label.into(), hint: (!hint.is_empty()).then(|| hint.into()), search_only, ..Default::default() }, action, disabled });
}

fn unsupported(items: &mut Vec<Entry>, id: &str, label: &str, hint: &str, available: bool) {
    if available { command(items, id, label, hint, PaletteAction::Unavailable(UNAVAILABLE), None); }
}

/// A command's palette row: one availability rule for the palette, a key, and the tests.
fn run_row(items: &mut Vec<Entry>, app: &App, action: Command, hint: &str) {
    let disabled = action.availability(app);
    command(items, action.id(), &action.label(), hint, PaletteAction::Run(action), disabled);
}

pub fn catalogue(app: &App) -> Vec<Entry> {
    let mut items = Vec::new();
    let has_chat = app.session.is_some();
    let working = app.folded.as_ref().is_some_and(|folded| folded.working);
    let chat = app.session.as_ref().map(|session| &session.value);
    let last = app.folded.as_ref().is_some_and(|folded| folded.turns.iter().any(|turn| !turn.prompt.is_empty() && !turn.running));
    let caps = |key: &str| chat.and_then(|chat| chat.get("capabilities")).and_then(|caps| caps.get(key)).and_then(serde_json::Value::as_bool).unwrap_or(false);
    command(&mut items, "new", "New chat", "C-x n", PaletteAction::New, None);
    command(&mut items, "new-tab", "New chat in a new tab", "C-x a", PaletteAction::NewTab, None);
    command(&mut items, "dictate", "Dictate", "alt+d", PaletteAction::Dictate, crate::voice::availability(app));
    // Offered only when the server can speak (bootstrap's voiceSpeak and the chat.write grant).
    if crate::voice::speaks(app) {
        let label = if app.voice.reading.is_some() { "Stop reading" } else { "Read the last reply aloud" };
        command(&mut items, "read-aloud", label, "speak voice wav tts", PaletteAction::ReadAloud, crate::voice::read_availability(app));
    }
    let open = &app.tabs.tabs;
    if open.len() >= 2 {
        command(&mut items, "next-tab", "Next tab", "C-x ]", PaletteAction::StepTab(1), None);
        command(&mut items, "prev-tab", "Previous tab", "C-x [", PaletteAction::StepTab(-1), None);
    }
    if !open.is_empty() { command(&mut items, "close-tab", "Close this tab", "C-x w", PaletteAction::CloseTab, None); }
    for (at, tab) in open.iter().enumerate() {
        let hint = if at < 9 { format!("M-{}", at + 1) } else { String::new() };
        command(&mut items, &format!("tab:{}", tab.key), &tab.title, &hint, PaletteAction::SwitchTab(at), None);
    }
    if working { command(&mut items, "stop", "Stop the agent", "Esc", PaletteAction::Stop, None); }
    // The last real prompt owns retry, edit and fork; work-only groups and slash commands number 0 and are skipped.
    if let Some(prompt) = conversation_ops::last_prompt(app) {
        run_row(&mut items, app, Command::Retry { through: prompt.through }, "");
        run_row(&mut items, app, Command::Edit { through: prompt.through }, "replace rewind");
        run_row(&mut items, app, Command::Fork { through: prompt.through }, "branch new tab");
    }
    command(&mut items, "undo", "Undo file changes from the last message…", "checkpoint restore selected files", PaletteAction::Undo, (!chat.is_some_and(|chat| chat.get("checkpoints").and_then(serde_json::Value::as_array).is_some_and(|checkpoint| !checkpoint.is_empty()))).then(|| "No checkpoint is available in this chat".into()));
    unsupported(&mut items, "branches", "Branches: continue a path an edit left behind…", "tree branch fork edit retry rewind history paths", last && caps("supportsBranches"));
    if has_chat { command(&mut items, "review", "Review changes", "C-x d", PaletteAction::WorkPane(crate::app::WorkPaneKind::Review), None); }
    command(&mut items, "board", "Agents board and Board rooms", "C-x k", PaletteAction::Board, None);
    command(&mut items, "rooms", "Board rooms", "agents room mentions transcript", PaletteAction::Board, None);
    command(&mut items, "team", "Team: bots and their threads", "C-x T", PaletteAction::Team, None);
    command(&mut items, "delegated", "Delegated work: workers, runs and jobs", "C-x j cancel", PaletteAction::Delegated, (!has_chat).then(|| "Open a chat first".into()));
    command(&mut items, "active-work", "Active work", "C-x p", PaletteAction::WorkPane(crate::app::WorkPaneKind::Active), (!has_chat).then(|| "Open a chat first".into()));
    if has_chat { command(&mut items, "git", "Git", "C-x u", PaletteAction::WorkPane(crate::app::WorkPaneKind::Git), None); }
    command(&mut items, "github", "GitHub", "C-x H · pull request and checks", PaletteAction::WorkPane(crate::app::WorkPaneKind::Github), None);
    unsupported(&mut items, "run", "Run a command from the answer…", "C-x x", has_chat);
    unsupported(&mut items, "quote", "Quote the selection into the message", "M-q", has_chat);
    if app.undo_receipt.is_some() { command(&mut items, "put-back", "Put the undone files back", "C-x z", PaletteAction::PutBack, None); }
    if conversation_ops::last_done(app).is_some() {
        run_row(&mut items, app, Command::CopyAnswer, "clipboard");
        run_row(&mut items, app, Command::CopyTurn, "markdown clipboard");
    }
    if let Some(done) = conversation_ops::last_done(app) {
        run_row(&mut items, app, Command::Timing { through: done.through as u64 }, "waterfall slow speed duration steps calls");
    }
    run_row(&mut items, app, Command::Usage { days: 7 }, "tokens cost spend cache models harnesses");
    if has_chat { command(&mut items, "find", "Find in chat…", "C-s", PaletteAction::Find, None); }
    if app.find.as_ref().is_some_and(|find| !find.query.is_empty()) { command(&mut items, "find-clear", "Clear find marks", "M-n / M-p stop stepping", PaletteAction::ClearFind, None); }
    if has_chat && caps("supportsRename") { command(&mut items, "rename", "Rename this chat…", "title name call retitle", PaletteAction::RenameDraft, None); }
    unsupported(&mut items, "edit-draft", "Edit the draft in $EDITOR", "M-e", true);
    if has_chat { command(&mut items, "failed-call", "Show the last failed call", "error red broke test failure", PaletteAction::ShowFailedCall, None); }
    unsupported(&mut items, "timeline", "File timeline…", "checkpoints undo restore files before each prompt history changes", chat.is_some_and(|chat| chat.get("checkpoints").and_then(serde_json::Value::as_array).is_some_and(|rows| !rows.is_empty())));
    unsupported(&mut items, "compare", "Compare agents on the draft in worktrees…", "one prompt, each agent its own checkout", true);
    unsupported(&mut items, "worktrees", "Worktrees…", "make one, or open a chat in one", true);
    let file_reason = conversation_ops::workspace_id(app).is_none().then(|| "This chat names no project".into());
    command(&mut items, "open-file", "Open a file…", "view read mention attach project files path", PaletteAction::PickFile, file_reason);
    command(&mut items, "search-chats", "Search every chat…", "find text sessions history all projects harnesses grep", PaletteAction::SearchChats, None);
    command(&mut items, "history", "History…", "C-r / C-x r", PaletteAction::History, None);
    command(&mut items, "sessions", "Browse sessions", "C-x s", PaletteAction::BrowseSessions, None);
    command(&mut items, "sidebar", if app.sidebar_visible { "Fold the side panel" } else { "Unfold the side panel" }, "C-x b", PaletteAction::ToggleSidebar, None);
    command(&mut items, "panel", "Show info: context, usage, git, limits", "C-x i", PaletteAction::WorkPane(crate::app::WorkPaneKind::Info), None);
    command(&mut items, "work", if app.work_expanded { "Fold the work" } else { "Show the work of every turn" }, "C-x e", PaletteAction::ToggleWork, None);
    if has_chat { command(&mut items, "thoughts", if app.thoughts_open { "Fold all reasoning" } else { "Show all reasoning" }, "C-t / C-x o", PaletteAction::ToggleThoughts, None); }
    command(&mut items, "keybinds", if app.vim.style == crate::vim::KeybindStyle::Vim { "Vim keybinds: NORMAL keys, Space actions" } else { "Emacs keybinds: C-x actions" }, "emacs vim keys mode style C-x v", PaletteAction::ToggleStyle, None);
    unsupported(&mut items, "glass", "Glass on: see the terminal through", "C-x g", true);
    command(&mut items, "icons", if app.icons == crate::icons::Set::Unicode { "Icons: Nerd Font glyphs (needs a Nerd Font)" } else { "Icons: plain Unicode (works in any font)" }, "toggle nerd glyph unicode pencil", PaletteAction::ToggleIcons, None);
    unsupported(&mut items, "presets", "Presets: start a chat with a saved agent setup…", "preset role agent profile bundle model thinking harness save", true);
    for (id, label, width) in [("width:comfortable","Chat width: Comfortable",awui_view::chat_width::ChatWidth::Comfortable),("width:wide","Chat width: Wide",awui_view::chat_width::ChatWidth::Wide),("width:full","Chat width: Full",awui_view::chat_width::ChatWidth::Full)] {
        command(&mut items, id, label, "column layout measure", PaletteAction::SetWidth(width), None);
    }
    if has_chat && caps("supportsCompact") { command(&mut items, "compact", "Compact context", "C-x c", PaletteAction::Compact, working.then(|| "Wait until the agent is idle".into())); }
    if has_chat {
        command(&mut items, "model", "Choose model…", "m", PaletteAction::Picker(PickerKind::Model), None);
        if let Some(config) = app.chat_config() {
            if !config.thinking_levels.is_empty() { command(&mut items, "thinking", "Choose thinking level…", "e", PaletteAction::Picker(PickerKind::Effort), None); }
            if !config.permission_modes.is_empty() { command(&mut items, "permission", "Choose permission mode…", "approvals ask auto accept edits", PaletteAction::Picker(PickerKind::Permission), None); }
        }
    }
    unsupported(&mut items, "queue", "Edit queued messages…", "steering follow-up pending waiting", has_chat);
    run_row(&mut items, app, Command::RefreshModels, "reload default list catalogue");
    run_row(&mut items, app, Command::RefreshPanel, "reload refetch stale sessions");
    let handoff_reason = if app.session.is_none() { Some("Open a chat first.".into()) } else if app.boot.is_none() { None } else {
        let harnesses = app.boot.as_ref().map(|boot| boot.harnesses.clone()).unwrap_or_default();
        crate::handoff::availability(chat, &app.composer.draft.text, &harnesses)
    };
    command(&mut items, "handoff", "Hand off to…", "C-x h · another harness", PaletteAction::Handoff, handoff_reason);
    if let Some(boot) = &app.boot {
        for harness in boot.harnesses.iter().filter(|harness| harness.available) {
            command(&mut items, &format!("harness:{}", harness.id), &format!("Harness: {}", harness.display_name), "new chat", PaletteAction::PickHarness(harness.id.clone()), None);
        }
    }
    command(&mut items, "quit", "Quit atui", "C-x q", PaletteAction::Quit, None);
    for (at, session) in app.overview.sessions.iter().enumerate() {
        let workspace = app.overview.workspaces.iter().find(|workspace| Some(&workspace.id) == session.workspace_id.as_ref()).map(|workspace| workspace.name.clone()).unwrap_or_default();
        let id = format!("session:{at}:{}", session.id);
        let item = PaletteItem { id: id.clone(), section: "Sessions".into(), label: session.title.clone(), hint: Some(workspace), keywords: Some(session.harness_id.clone()), search_only: (at >= 8).then_some(true) };
        let action = if let Some(index) = app.tabs.tabs.iter().position(|tab| tab.session_id.as_deref() == Some(session.id.as_str()) || (session.live_chat_id.is_some() && tab.chat_id == session.live_chat_id)) { PaletteAction::SwitchTab(index) } else { PaletteAction::OpenSession(session.id.clone()) };
        items.push(Entry { item, action, disabled: None });
    }
    if let Some(config) = app.chat_config() {
        for model in config.models {
            command(&mut items, &format!("model:{}", model.key), &model.name, &model.provider, PaletteAction::PickModel(model.key), working.then(|| "Wait until the agent is idle".into()));
        }
        for level in config.thinking_levels {
            command(&mut items, &format!("thinking:{level}"), &format!("Thinking: {level}"), "", PaletteAction::PickThinking(level), working.then(|| "Wait until the agent is idle".into()));
        }
    }
    for (id, from, to) in [("tab-move-left", "Move tab left", -1), ("tab-move-right", "Move tab right", 1)] {
        if app.tabs.tabs.len() >= 2 { command(&mut items, id, from, "reorder", PaletteAction::MoveTab(to), None); }
    }
    let place = |section: &str| ["Chats", "Tabs", "Agent", "View", "Project", "More"].iter().position(|known| known == &section).map_or(6, |at| at);
    let mut entries = items.into_iter().enumerate().collect::<Vec<_>>();
    entries.sort_by_key(|(index, entry)| (place(&entry.item.section), *index));
    entries.into_iter().map(|(_, entry)| entry).collect()
}

pub fn open(app: &mut App) { app.palette = Some(Palette::new("Commands", catalogue(app))); app.picker = None; app.show_help = false; app.leader = false; }

/// Ctrl+R shares the palette's real session entries and actions, only its title and initial group differ.
pub fn open_history(app: &mut App) {
    let entries = catalogue(app).into_iter().filter(|entry| entry.item.id.starts_with("session:")).collect();
    app.palette = Some(Palette::new("History · sessions newest first", entries));
    app.picker = None;
    app.show_help = false;
    app.leader = false;
}

pub fn accept(app: &mut App) {
    let Some(palette) = app.palette.as_ref() else { app.palette = None; return };
    let entry = palette.selected().cloned();
    let query = palette.query.clone();
    let content = palette.content;
    // A content surface is read-only: Enter closes it, and nothing is run from a row.
    if content { app.palette = None; return; }
    app.palette = None;
    let Some(entry) = entry else { return };
    if let Some(disabled) = entry.disabled { app.notice = disabled; return; }
    match entry.action {
        PaletteAction::SearchNow => search(app, &query),
        PaletteAction::SubmitEdit { through } => submit_edit(app, through, &query),
        action => execute(app, action),
    }
}

/// The query sheet: the palette is the text field, Enter asks the server.
pub fn open_search(app: &mut App) {
    let entries = vec![Entry {
        item: PaletteItem { id: "search:run".into(), section: "Search".into(), label: "Search every chat for this text".into(), hint: Some("Enter runs the search · Esc closes".into()), search_only: None, ..Default::default() },
        action: PaletteAction::SearchNow,
        disabled: None,
    }];
    app.palette = Some(Palette::querying("Search every chat · type the text, then Enter", "", entries));
    app.picker = None;
    app.show_help = false;
    app.leader = false;
}

/// Ask the server for sessions whose transcripts hold `query` and show them as searchable rows.
pub fn search(app: &mut App, query: &str) {
    let query = query.trim();
    if query.is_empty() {
        app.notice = "Type the text to find in every chat.".into();
        open_search(app);
        return;
    }
    match conversation_ops::search_chats(app, query) {
        Ok((found, scanned, total)) if found.is_empty() => {
            app.notice = format!("No chat contains {query:?} · {scanned} of {total} chats scanned");
        }
        Ok((found, sampled, total)) => {
            let count = found.len();
            let entries = found.into_iter().map(|chat| {
                let hint = if chat.snippet.is_empty() { None } else { Some(chat.snippet) };
                let open = app.tabs.tabs.iter().position(|tab| tab.session_id.as_deref() == Some(chat.id.as_str()) || (chat.live.is_some() && tab.chat_id.as_deref() == chat.live.as_deref()));
                let action = match open {
                    Some(index) => PaletteAction::SwitchTab(index),
                    None => PaletteAction::OpenFound { harness: chat.harness.clone(), workspace: chat.workspace.clone(), session: chat.id.clone(), live: chat.live.clone() },
                };
                Entry {
                    item: PaletteItem { id: format!("found:{}", chat.id), section: "Sessions".into(), label: chat.title, hint, keywords: Some(chat.harness), search_only: None },
                    action,
                    disabled: None,
                }
            }).collect();
            app.palette = Some(Palette::new(&format!("Search · {query:?} · {count} chats · {sampled}/{total} scanned"), entries));
            app.notice.clear();
        }
        Err(error) => app.notice = format!("Could not search chats: {error}"),
    }
}

/// The prompt editor: the query starts as the recorded text, and Enter replaces the message with it.
pub fn open_edit(app: &mut App, through: u64) {
    let Some(prompt) = conversation_ops::prompt(app, through) else {
        app.notice = "That prompt is no longer in this chat".into();
        return;
    };
    let entries = vec![Entry {
        item: PaletteItem { id: "edit:run".into(), section: "Edit".into(), label: format!("Replace message {through} with this text"), hint: Some("Enter replaces · Esc drops the edit".into()), search_only: None, ..Default::default() },
        action: PaletteAction::SubmitEdit { through },
        disabled: None,
    }];
    app.palette = Some(Palette::querying(&format!("Edit message {through}"), &prompt.text, entries));
    app.picker = None;
    app.show_help = false;
    app.leader = false;
}

fn submit_edit(app: &mut App, through: u64, text: &str) {
    let Some(prompt) = conversation_ops::prompt(app, through) else {
        app.notice = "That prompt is no longer in this chat".into();
        return;
    };
    if text.trim().is_empty() {
        app.notice = "Type the replacement text first.".into();
        open_edit(app, through);
        return;
    }
    match conversation_ops::rerun(app, &prompt, text) {
        Ok(message) => app.notice = message,
        Err(error) => app.notice = error,
    }
}

/// The project's files as rows; picking one reads it through the confined project-file route.
pub fn open_file_picker(app: &mut App) {
    let Some(workspace) = conversation_ops::workspace_id(app) else {
        app.notice = "This chat names no project, so there is no file to open.".into();
        return;
    };
    let files = match app.client.project_files(&workspace, "") {
        Ok(value) => value.get("files").and_then(serde_json::Value::as_array).cloned().unwrap_or_default(),
        Err(error) => { app.notice = format!("Could not list the project's files: {error}"); return; }
    };
    let entries = files.iter().filter_map(serde_json::Value::as_str).map(|path| Entry {
        item: PaletteItem { id: format!("file:{path}"), section: "Project".into(), label: path.into(), hint: Some("read-only".into()), search_only: None, ..Default::default() },
        action: PaletteAction::OpenFile { path: path.into() },
        disabled: None,
    }).collect::<Vec<_>>();
    if entries.is_empty() {
        app.notice = "The project lists no files to open.".into();
        return;
    }
    app.palette = Some(Palette::new(&format!("Open a file · {} files", entries.len()), entries));
    app.picker = None;
    app.show_help = false;
    app.leader = false;
}

fn open_file(app: &mut App, path: &str) {
    let pane = request_pane::file(app, path);
    show_pane(app, pane);
}

fn open_found(app: &mut App, harness: &str, workspace: &str, session: &str, live: Option<&str>) {
    let found = conversation_ops::FoundChat { id: session.into(), harness: harness.into(), workspace: workspace.into(), live: live.map(str::to_string), title: String::new(), snippet: String::new() };
    if let Err(error) = conversation_ops::open_found(app, &found) { app.notice = error; }
}

/// Read-only server content through the palette's rows until a work pane draws the same `Pane`.
pub fn show_pane(app: &mut App, pane: request_pane::Pane) {
    let entries = pane.rows.iter().enumerate().map(|(at, row)| Entry {
        item: PaletteItem { id: format!("pane:{at}"), section: String::new(), label: row.text.clone(), hint: None, search_only: None, ..Default::default() },
        action: PaletteAction::Content,
        disabled: None,
    }).collect();
    app.palette = Some(Palette::content(&pane.title, entries));
    app.picker = None;
    app.show_help = false;
    app.leader = false;
}

fn run(app: &mut App, command: Command) {
    match command.run(app) {
        Outcome::Done(message) => app.notice = message,
        Outcome::Failed(error) => app.notice = error,
        Outcome::Copied { label, text } => {
            conversation_ops::emit(&conversation_ops::osc52(&text));
            app.notice = format!("{label} copied");
        }
        Outcome::Edit { through } => open_edit(app, through),
        Outcome::Pane(pane) => app.open_request_pane(pane),
    }
}

pub fn execute(app: &mut App, action: PaletteAction) {
    match action {
        PaletteAction::Delegated => crate::delegated::open(app),
        PaletteAction::Board => crate::board::open(app, true),
        PaletteAction::Team => crate::team::refresh(app, true),
        PaletteAction::Undo => crate::undo::open_latest(app),
        PaletteAction::PutBack => crate::undo::put_back(app),
        PaletteAction::Handoff => crate::handoff::open(app),
        PaletteAction::Dictate => crate::voice::press(app),
        PaletteAction::ReadAloud => crate::voice::toggle_read(app),
        PaletteAction::New => app.make_chat(false, None),
        PaletteAction::OpenSession(id) => app.open_session_by_id(&id, false),
        PaletteAction::WorkPane(kind) => app.open_work_pane(kind),
        PaletteAction::NewTab => app.make_chat(true, None),
        PaletteAction::SwitchTab(index) => app.switch_tab(index),
        PaletteAction::StepTab(step) => app.step_tab(step),
        PaletteAction::CloseTab => app.close_tab(),
        PaletteAction::MoveTab(step) => app.move_tab(step),
        PaletteAction::Stop => app.stop(),
        PaletteAction::Compact => {
            let result = app.session.as_ref().map(|session| session.compact());
            match result { Some(Ok(())) => app.notice = "Context compacted".into(), Some(Err(error)) => app.notice = format!("Could not compact: {error}"), None => app.notice = "Open a chat first.".into() }
        }
        PaletteAction::Picker(kind) => app.open_picker(kind),
        PaletteAction::PickModel(model) => app.pick_model(&model),
        PaletteAction::PickThinking(level) => app.patch_choice(serde_json::json!({"thinkingLevel": level}), "Thinking level changed"),
        PaletteAction::PickHarness(harness) => app.make_chat(true, Some(&harness)),
        PaletteAction::Find => crate::find::open(app),
        PaletteAction::ClearFind => crate::find::clear(app),
        PaletteAction::History => open_history(app),
        PaletteAction::ShowFailedCall => app.show_failed_call(),
        PaletteAction::RenameDraft => app.rename_draft(),
        PaletteAction::ToggleThoughts => app.toggle_thoughts(),
        PaletteAction::ToggleIcons => app.toggle_icons(),
        PaletteAction::CycleWidth => app.cycle_width(),
        PaletteAction::SetWidth(width) => app.set_width(width),
        PaletteAction::BrowseSessions => { app.sidebar_visible = true; app.focus = crate::input::Focus::Sessions; }
        PaletteAction::ToggleSidebar => { app.sidebar_visible = !app.sidebar_visible; app.focus = crate::input::Focus::Composer; }
        PaletteAction::ToggleWork => app.toggle_work(),
        PaletteAction::ToggleStyle => app.toggle_style(),
        PaletteAction::Quit => app.quit = true,
        PaletteAction::Run(command) => run(app, command),
        PaletteAction::SearchChats => open_search(app),
        PaletteAction::SearchNow => open_search(app),
        PaletteAction::SubmitEdit { through } => open_edit(app, through),
        PaletteAction::OpenFound { harness, workspace, session, live } => open_found(app, &harness, &workspace, &session, live.as_deref()),
        PaletteAction::PickFile => open_file_picker(app),
        PaletteAction::OpenFile { path } => open_file(app, &path),
        PaletteAction::Content => {}
        PaletteAction::Unavailable(why) => app.notice = why.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranking_drives_the_palette_and_empty_matches_stay_unselected() {
        let item = |id: &str, label: &str| Entry { item: PaletteItem { id: id.into(), label: label.into(), section: "Chats".into(), ..Default::default() }, action: PaletteAction::New, disabled: None };
        let mut palette = Palette::new("Commands", vec![item("new", "New chat"), item("compact", "Compact context")]);
        palette.paste("comp");
        assert_eq!(palette.selected().unwrap().item.id, "compact");
        palette.paste(" missing");
        assert!(palette.selected().is_none());
        palette.backspace();
        assert!(palette.selected().is_none());
        assert_eq!(leader_bindings().len(), LEADER_KEYS.len());
        assert_eq!(leader_action('e'), PaletteAction::ToggleWork);
    assert_eq!(leader_action('q'), PaletteAction::Quit);
    }


    #[test]
    fn review_opens_through_the_palette_and_its_leader_key() {
        let mut app = crate::app::App::recorded(serde_json::json!({"status":"idle","items":[]}));
        app.session = Some(crate::app::fixture_session());
        app.action(crate::input::Action::OpenPalette, 30);
        for ch in "Review changes".chars() { app.action(crate::input::Action::PaletteInsert(ch), 30); }
        crate::palette::accept(&mut app);
        assert!(app.work_pane.is_some(), "the command really opens a review pane");
        app.close_work_pane();
        crate::palette::execute(&mut app, crate::palette::leader_action('d'));
        assert!(app.work_pane.is_some(), "C-x d invokes Review only after the leader");
        assert_eq!(leader_bindings().len(), LEADER_KEYS.len());
        use crate::input::{Focus, KeyState, decide};
        assert_eq!(decide(KeyState { focus: Focus::Composer, ..Default::default() }, "d", Some('d'), false, false).action, crate::input::Action::Character('d'));
    }

    #[test]
    fn github_is_reachable_only_by_leader_or_command_palette() {
        let app = crate::app::App::recorded(serde_json::json!({}));
        assert!(catalogue(&app).iter().any(|entry| entry.item.id == "github" && entry.action == PaletteAction::WorkPane(crate::app::WorkPaneKind::Github)));
        assert_eq!(leader_action('H'), PaletteAction::WorkPane(crate::app::WorkPaneKind::Github));
        assert_eq!(crate::input::display_key("H"), "C-x H");
        assert!(!crate::input::bindings().iter().any(|binding| binding.key == "H" && binding.action != crate::input::Action::Leader('H')));
    }

    #[test]
    fn ctrl_k_and_the_leader_return_actions_without_touching_the_draft() {
        use crate::input::{Focus, KeyState, decide};
        let state = KeyState { focus: Focus::Composer, ..Default::default() };
        assert_eq!(decide(state, "ctrl+k", Some('k'), true, false).action, crate::input::Action::OpenPalette);
        let leading = decide(state, "ctrl+x", Some('x'), true, false);
        assert_eq!(leading.action, crate::input::Action::LeaderStart);
        assert_eq!(decide(KeyState { leader: true, ..state }, "e", Some('e'), false, false).action, crate::input::Action::Leader('e'));
        assert_eq!(decide(state, "alt+1", Some('1'), false, false).action, crate::input::Action::SwitchTab(0));
        assert_eq!(decide(state, "ctrl+s", Some('s'), true, false).action, crate::input::Action::FindOpen);
        assert_eq!(decide(state, "n", Some('n'), false, false).action, crate::input::Action::Character('n'));
    }
}
