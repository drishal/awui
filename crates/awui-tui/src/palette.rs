//! The command palette and the Ctrl+X which-key panel. One table supplies the hints, bindings and actions.
//! Ranking belongs to awui-view; commands the server and the view model can already serve run here,
//! and the ones that still need a surface this client does not draw say so by name rather than
//! aliasing another feature.
use crate::actions::{Command, Outcome};
use crate::app::App;
use crate::conversation_ops;
use crate::input::{Action, KeyBinding};
use crate::picker::PickerKind;
use crate::request_pane;
use awui_view::palette::{PaletteItem, rank_items};

pub const UNAVAILABLE: &str = "That command needs a surface this Rust client does not have yet. See docs/terminal.md.";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PaletteAction {
    New, NewTab, SwitchTab(usize), StepTab(i32), CloseTab, MoveTab(i32),
    Stop, Compact, Picker(PickerKind), PickModel(String), PickThinking(String), PickHarness(String),
    Find, ClearFind, BrowseSessions, ToggleSidebar, ToggleWork, ToggleStyle, ToggleThoughts, ToggleIcons, Quit,
    /// The palette again, with every command listed by section.
    AllCommands,
    History, ShowFailedCall, RenameDraft, CycleWidth, SetWidth(awui_view::chat_width::ChatWidth),
    OpenSession(String), Dictate, ReadAloud, Delegated, Board, Team, Undo, PutBack, Handoff,
    WorkPane(crate::app::WorkPaneKind),
    /// A server-backed command this module and a key both route.
    Run(Command),
    /// A shared key's own action, for the commands that are a place to go rather than a setting.
    Press(Action),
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
    /// The history's reach; every other list has one scope.
    pub scope: Option<Scope>,
    entries: Vec<Entry>,
    /// What an empty query lists instead of every entry: typing still searches them all.
    brief: Vec<Entry>,
    matches: Vec<Entry>,
    retain: bool,
    limit: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Scope { pub all: bool }

impl Palette {
    pub fn new(title: &str, entries: Vec<Entry>) -> Self {
        let matches = rank(&entries, "", 60);
        Self { title: title.into(), query: String::new(), selected: 0, content: false, scope: None, entries, brief: Vec::new(), matches, retain: false, limit: 60 }
    }
    /// A sheet whose rows do not filter: the query is the text being typed (a search, or the prompt
    /// an edit replaces), so the one row under it must stay reachable through every keystroke.
    pub fn querying(title: &str, query: &str, entries: Vec<Entry>) -> Self {
        Self { title: title.into(), query: query.into(), selected: 0, content: false, scope: None, matches: entries.clone(), entries, brief: Vec::new(), retain: true, limit: 400 }
    }
    /// Read-only server content: searchable, one row per line, Enter closes.
    pub fn content(title: &str, entries: Vec<Entry>) -> Self {
        Self { title: title.into(), query: String::new(), selected: 0, content: true, scope: None, matches: rank(&entries, "", 400), entries, brief: Vec::new(), retain: false, limit: 400 }
    }
    /// A short first page over the whole list.
    fn led_by(mut self, brief: Vec<Entry>) -> Self { self.brief = brief; self.refine(); self }
    pub fn selected(&self) -> Option<&Entry> { self.matches.get(self.selected) }
    pub fn matches(&self) -> &[Entry] { &self.matches }
    pub fn total(&self) -> usize { self.entries.len() }
    /// Typed words put the best match first, wherever it is filed, so the rows no longer stand in their groups.
    pub fn ranked(&self) -> bool { !self.retain && !self.query.is_empty() }
    pub fn insert(&mut self, character: char) { self.query.push(character); self.refine(); }
    pub fn backspace(&mut self) { self.query.pop(); self.refine(); }
    pub fn paste(&mut self, text: &str) { self.query.push_str(text); self.refine(); }
    fn refine(&mut self) {
        let kept = self.selected().map(|entry| entry.item.id.clone()).filter(|_| !self.query.is_empty());
        self.matches = if self.retain { self.entries.clone() } else if self.query.is_empty() && !self.brief.is_empty() { self.brief.clone() } else { rank(&self.entries, &self.query, self.limit) };
        // The best match leads, but a row the arrows already chose stays chosen while it still matches.
        self.selected = kept.filter(|_| self.selected > 0).and_then(|id| self.matches.iter().position(|entry| entry.item.id == id)).unwrap_or(0);
    }
    pub fn previous(&mut self) { self.selected = self.selected.saturating_sub(1); }
    pub fn next(&mut self) { self.selected = (self.selected + 1).min(self.matches.len().saturating_sub(1)); }
}

fn rank(entries: &[Entry], query: &str, limit: usize) -> Vec<Entry> {
    let items = entries.iter().map(|entry| entry.item.clone()).collect::<Vec<_>>();
    let at = entries.iter().enumerate().map(|(index, entry)| (entry.item.id.as_str(), index)).collect::<std::collections::HashMap<_, _>>();
    rank_items(&items, query, limit).iter().filter_map(|item| at.get(item.id.as_str()).map(|index| entries[*index].clone())).collect()
}

/// Every C-x key, by the group the which-key sheet draws it in.
pub const LEADER_GROUPS: &[&str] = &["Chat", "Go", "View", "Project"];
pub const LEADER_KEYS: &[(&str, &str, &str)] = &[
    ("Chat", "n", "New chat"), ("Chat", "m", "Model"), ("Chat", "a", "New tab"), ("Chat", "t", "Effort"),
    ("Chat", "h", "Hand off"), ("Chat", "c", "Compact"), ("Chat", "w", "Close tab"), ("Chat", "!", "Deny note"),
    ("Go", "b", "Sidebar"), ("Go", "s", "Sessions"), ("Go", "r", "History"), ("Go", "R", "Read turns"),
    ("Go", "[", "Prev tab"), ("Go", "]", "Next tab"), ("Go", "P", "Prev tab"), ("Go", "N", "Next tab"),
    ("View", "o", "Reasoning"), ("View", "e", "Work"), ("View", "l", "Chat width"), ("View", "v", "Key style"),
    ("View", "D", "Requests"), ("View", "i", "Info"), ("View", "?", "Help"), ("View", "q", "Quit"),
    ("Project", "d", "Review"), ("Project", "u", "Git"), ("Project", "H", "GitHub"), ("Project", "x", "Terminal"),
    ("Project", "p", "Active work"), ("Project", "j", "Delegated"), ("Project", "T", "Team"), ("Project", "k", "Board"),
    ("Project", "z", "Put back"), ("Project", "M", "Permissions"),
];
/// Space's own keys. The rest of C-x is behind `SPC ;`, and Vim's motions keep their meaning after Space.
pub const SPACE_KEYS: &[(&str, &str)] = &[
    ("b", "Sidebar"), ("s", "Sessions"), ("r", "History"), ("n", "New chat"), ("m", "Model"), ("t", "Effort"), ("M", "Permissions"), ("R", "Read turns"),
    ("d", "Review"), ("u", "Git"), ("H", "GitHub"), ("x", "Terminal"), ("T", "Team"), ("p", "Active work"), ("D", "Requests"), ("w", "Close tab"),
    ("v", "Emacs keys"), ("c", "Compact"), ("e", "Work"), ("f", "Info"),
];
/// The leader keys Space takes; a few work without being drawn.
pub const SPACE_LEADERS: &str = "bsrnwmtHcdTpuxfeNPRDM!v";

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
        'R' => PaletteAction::Press(Action::FocusTurns), 'D' => PaletteAction::Press(Action::FocusRequest), '!' => PaletteAction::Press(Action::DenyNote), '?' => PaletteAction::Press(Action::Help),
        'M' => PaletteAction::Picker(PickerKind::Permission),
        _ => PaletteAction::Unavailable("That C-x key does nothing. C-x lists the keys."),
    }
}

pub fn leader_bindings() -> Vec<KeyBinding> {
    LEADER_KEYS.iter().map(|(_, key, label)| {
        let character = key.chars().next().unwrap_or('?');
        KeyBinding { key, help: label, action: Action::Leader(character) }
    }).collect()
}

fn group(id: &str) -> &'static str {
    match id {
        "dictate" | "read-aloud" | "new" | "new-tab" | "next-tab" | "prev-tab" | "close-tab" | "history" | "find" | "queue" | "timing" | "copy-answer" | "copy-turn" | "open-page" | "sessions" | "retry" | "edit" | "undo" | "fork" | "branches" | "put-back" | "quote" | "search-chats" => "Chats",
        "stop" | "review" | "board" | "rooms" | "team" | "delegated" | "active-work" | "run" | "compact" | "model" | "thinking" | "permission" | "refresh-models" | "handoff" | "harness" | "presets" => "Agent",
        "sidebar" | "panel" | "work" | "thoughts" | "keybinds" | "glass" | "icons" => "View",
        "git" | "github" | "usage" | "compare" | "race" | "open-file" | "refresh" => "Project",
        "turns" | "requests" | "motion" | "help" => "View",
        _ if id.starts_with("width:") => "View",
        _ if id.starts_with("model:") => "Model",
        _ if id.starts_with("thinking:") => "Effort",
        _ if id.starts_with("harness:") => "New chat with",
        _ => "More",
    }
}

/// A hint is `keys then search words`: the keys are drawn at the row's edge, the rest only helps to find it.
fn key_hint(hint: &str) -> (String, String) {
    let words = hint.split_whitespace().collect::<Vec<_>>();
    let mut end = 0;
    while let Some(word) = words.get(end) {
        if word.starts_with("C-") || word.starts_with("M-") || matches!(*word, "Esc" | "/") || end > 0 && words[end - 1] == "C-x" && word.chars().count() == 1 { end += 1; } else { break; }
    }
    (words[..end].join(" ").replace(" / ", "  "), words[end..].join(" "))
}

fn command(items: &mut Vec<Entry>, id: &str, label: &str, hint: &str, action: PaletteAction, disabled: Option<String>) {
    let section = group(id).into();
    let search_only = (disabled.is_some() || matches!(action, PaletteAction::Unavailable(_) | PaletteAction::PickModel(_) | PaletteAction::PickThinking(_)) || matches!(id, "prev-tab" | "quit" | "tab-move-left" | "tab-move-right")).then_some(true);
    let (keys, words) = key_hint(hint);
    items.push(Entry { item: PaletteItem { id: id.into(), section, label: label.into(), hint: (!keys.is_empty()).then_some(keys), keywords: (!words.is_empty()).then_some(words), search_only }, action, disabled });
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
    command(&mut items, "dictate", "Dictate", "M-d", PaletteAction::Dictate, crate::voice::availability(app));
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
    command(&mut items, "github", "GitHub", "C-x H pull request checks", PaletteAction::WorkPane(crate::app::WorkPaneKind::Github), None);
    unsupported(&mut items, "run", "Run a command from the answer…", "", has_chat);
    unsupported(&mut items, "quote", "Quote the selection into the message", "M-q", has_chat);
    if app.undo_receipt.is_some() { command(&mut items, "put-back", "Put the undone files back", "C-x z", PaletteAction::PutBack, None); }
    if conversation_ops::last_done(app).is_some() {
        run_row(&mut items, app, Command::CopyAnswer, "clipboard");
        run_row(&mut items, app, Command::CopyTurn, "markdown clipboard");
    }
    if page(app).is_some() { command(&mut items, "open-page", "Open the rendered page in the browser", "html preview", PaletteAction::Press(Action::TurnKey('o')), None); }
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
    command(&mut items, "keybinds", if app.vim.style == crate::vim::KeybindStyle::Vim { "Vim keybinds: NORMAL keys, Space actions" } else { "Emacs keybinds: C-x actions" }, "C-x v emacs vim keys mode style", PaletteAction::ToggleStyle, None);
    unsupported(&mut items, "glass", "Glass on: see the terminal through", "C-x g", true);
    command(&mut items, "icons", if app.icons == crate::icons::Set::Unicode { "Icons: Nerd Font (needs a patched font)" } else { "Icons: plain characters (any font)" }, "toggle nerd glyph unicode pencil", PaletteAction::ToggleIcons, None);
    unsupported(&mut items, "presets", "Presets: start a chat with a saved agent setup…", "preset role agent profile bundle model thinking harness save", true);
    for (id, label, width) in [("width:comfortable","Chat width: Comfortable",awui_view::chat_width::ChatWidth::Comfortable),("width:wide","Chat width: Wide",awui_view::chat_width::ChatWidth::Wide),("width:full","Chat width: Full",awui_view::chat_width::ChatWidth::Full)] {
        command(&mut items, id, label, "column layout measure", PaletteAction::SetWidth(width), None);
    }
    if has_chat && caps("supportsCompact") { command(&mut items, "compact", "Compact context", "C-x c", PaletteAction::Compact, working.then(|| "Wait until the agent is idle".into())); }
    if has_chat {
        command(&mut items, "model", "Choose model…", "C-x m", PaletteAction::Picker(PickerKind::Model), None);
        if let Some(config) = app.chat_config() {
            if !config.thinking_levels.is_empty() { command(&mut items, "thinking", "Choose thinking level…", "C-x t effort", PaletteAction::Picker(PickerKind::Effort), None); }
            if !config.permission_modes.is_empty() { command(&mut items, "permission", "Choose permission mode…", "C-x M approvals ask auto accept edits", PaletteAction::Picker(PickerKind::Permission), None); }
        }
    }
    unsupported(&mut items, "queue", "Edit queued messages…", "steering follow-up pending waiting", has_chat);
    run_row(&mut items, app, Command::RefreshModels, "reload default list catalogue");
    run_row(&mut items, app, Command::RefreshPanel, "reload refetch stale sessions");
    let handoff_reason = if app.session.is_none() { Some("Open a chat first.".into()) } else if app.boot.is_none() { None } else {
        let harnesses = app.boot.as_ref().map(|boot| boot.harnesses.clone()).unwrap_or_default();
        crate::handoff::availability(chat, &app.composer.draft.text, &harnesses)
    };
    command(&mut items, "handoff", "Hand off to…", "C-x h another harness", PaletteAction::Handoff, handoff_reason);
    if let Some(boot) = &app.boot {
        for harness in boot.harnesses.iter().filter(|harness| harness.available) {
            command(&mut items, &format!("harness:{}", harness.id), &format!("Harness: {}", harness.display_name), "new chat", PaletteAction::PickHarness(harness.id.clone()), None);
        }
    }
    command(&mut items, "turns", "Read and act on turns", "C-x R select copy retry fork", PaletteAction::Press(Action::FocusTurns), (!has_chat).then(|| "Open a chat first".into()));
    command(&mut items, "requests", "Go to the waiting request", "C-x D approval question answer", PaletteAction::Press(Action::FocusRequest), None);
    for view in crate::sidebar_nav::View::ALL {
        command(&mut items, &format!("sidebar:{}", view.id()), &format!("Sidebar: {}", view.label()), "list view unified inbox recent projects", PaletteAction::Press(Action::SidebarView(Some(view))), None);
    }
    command(&mut items, "motion", if app.reduced_motion { "Motion: let the activity mark move" } else { "Motion: keep the activity mark still" }, "reduced animation blink", PaletteAction::Press(Action::ToggleMotion), None);
    command(&mut items, "help", "Every key", "C-x ? help keyboard shortcuts", PaletteAction::Press(Action::Help), None);
    command(&mut items, "quit", "Quit atui", "C-x q", PaletteAction::Quit, None);
    for (at, mut entry) in sessions(app).into_iter().enumerate() {
        entry.item.search_only = (at >= 8).then_some(true);
        items.push(entry);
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
    let place = |section: &str| ["Chats", "Tabs", "Agent", "Project", "View", "New chat with", "Sessions", "Model", "Effort", "More"].iter().position(|known| known == &section).unwrap_or(10);
    let mut entries = items.into_iter().enumerate().collect::<Vec<_>>();
    entries.sort_by_key(|(index, entry)| (place(&entry.item.section), *index));
    entries.into_iter().map(|(_, entry)| entry).collect()
}

/// The commands most often wanted, best first. One that does not apply now gives its place to the next.
const SUGGESTED: &[&str] = &["requests", "stop", "new", "model", "review", "find", "copy-answer", "history", "search-chats", "sessions", "github", "help"];

/// The palette before a word is typed: what fits this moment, the last few other chats, and the way to every command.
fn brief(app: &App, entries: &[Entry]) -> Vec<Entry> {
    let waiting = app.folded.as_ref().is_some_and(|folded| !folded.requests.is_empty());
    let mut rows = SUGGESTED.iter().filter(|id| waiting || **id != "requests").filter_map(|id| entries.iter().find(|entry| entry.item.id == *id && entry.disabled.is_none())).take(7).cloned().collect::<Vec<_>>();
    for entry in &mut rows { entry.item.section = "Suggested".into(); }
    let here = |entry: &Entry| match &entry.action {
        PaletteAction::SwitchTab(tab) => *tab as i64 == app.tabs.active,
        PaletteAction::OpenSession(id) => app.session.as_ref().and_then(|session| session.value.get("sessionId")).and_then(serde_json::Value::as_str) == Some(id),
        _ => false,
    };
    rows.extend(entries.iter().filter(|entry| entry.item.section == "Sessions" && !here(entry)).take(4).cloned());
    let count = entries.iter().filter(|entry| entry.item.search_only != Some(true) && entry.item.section != "Sessions").count();
    rows.push(Entry { item: PaletteItem { id: "all-commands".into(), label: "All commands…".into(), hint: Some(count.to_string()), ..Default::default() }, action: PaletteAction::AllCommands, disabled: None });
    rows
}

pub fn open(app: &mut App) {
    let entries = catalogue(app);
    let brief = brief(app, &entries);
    app.palette = Some(Palette::new("Commands", entries).led_by(brief)); app.picker = None; app.show_help = false; app.leader = false; }

/// Every listed session, newest first, with its project, harness and age as the row's right-hand fact.
fn sessions(app: &App) -> Vec<Entry> {
    let now = crate::app::now_ms();
    let names = app.overview.workspaces.iter().map(|workspace| (workspace.id.as_str(), (workspace.name.as_str(), workspace.path.as_str()))).collect::<std::collections::HashMap<_, _>>();
    let mut listed = app.overview.sessions.iter().enumerate().map(|(at, session)| (session.updated_at.as_deref().map(crate::sidebar_nav::parse_iso).unwrap_or(0), at, session)).collect::<Vec<_>>();
    listed.sort_by_key(|(updated, at, _)| (std::cmp::Reverse(*updated), *at));
    listed.into_iter().map(|(updated, at, session)| {
        let (project, path) = session.workspace_id.as_deref().and_then(|id| names.get(id)).copied().unwrap_or_default();
        let harness = app.harness_name(&session.harness_id);
        let age = if updated > 0 { crate::sidebar_nav::age(session.updated_at.as_deref(), now) } else { String::new() };
        let facts = [project, harness.as_str(), age.as_str()].into_iter().filter(|fact| !fact.is_empty()).collect::<Vec<_>>().join(" · ");
        let open = app.tabs.tabs.iter().position(|tab| tab.session_id.as_deref() == Some(session.id.as_str()) || (session.live_chat_id.is_some() && tab.chat_id == session.live_chat_id));
        Entry {
            item: PaletteItem { id: format!("session:{at}:{}", session.id), section: "Sessions".into(), label: session.title.clone(), hint: Some(facts), keywords: Some(format!("{} {path}", session.harness_id)), search_only: None },
            action: open.map_or_else(|| PaletteAction::OpenSession(session.id.clone()), PaletteAction::SwitchTab), disabled: None,
        }
    }).collect()
}

/// Every session in one list, unlike the command palette's eight; Tab narrows it to this project.
pub fn open_history(app: &mut App) { history(app, true, ""); }

fn history(app: &mut App, all: bool, query: &str) {
    let here = conversation_ops::workspace_id(app).or_else(|| app.workspace_id.clone());
    let mut entries = sessions(app);
    let title = if all { "History · newest first".to_owned() } else {
        let name = app.overview.workspaces.iter().find(|workspace| Some(&workspace.id) == here.as_ref()).map(|workspace| workspace.name.clone()).unwrap_or_else(|| "this project".into());
        let inside = app.overview.sessions.iter().filter(|session| session.workspace_id == here).map(|session| session.id.as_str()).collect::<std::collections::HashSet<_>>();
        entries.retain(|entry| entry.item.id.splitn(3, ':').nth(2).is_some_and(|id| inside.contains(id)));
        format!("History · {name}")
    };
    let mut palette = Palette::new(&title, Vec::new());
    palette.limit = usize::MAX;
    palette.entries = entries;
    palette.scope = Some(Scope { all });
    palette.query = query.into();
    palette.refine();
    app.palette = Some(palette);
    app.picker = None;
    app.show_help = false;
    app.leader = false;
}

/// Tab in the history: every project, or only the one this chat works in.
pub fn next_scope(app: &mut App) {
    let Some((all, query)) = app.palette.as_ref().and_then(|palette| palette.scope.as_ref().map(|scope| (scope.all, palette.query.clone()))) else { return };
    history(app, !all, &query);
}

/// Alt+Enter: the chosen session beside this one. Anything else runs as Enter would.
pub fn accept_in_tab(app: &mut App) {
    match app.palette.as_ref().and_then(|palette| palette.selected()).map(|entry| entry.action.clone()) {
        Some(PaletteAction::OpenSession(id)) => { app.palette = None; app.open_session_by_id(&id, true); }
        _ => accept(app),
    }
}

/// The keys that work on the selected turn, in the order they are drawn.
pub fn turn_keys(app: &App) -> Vec<(char, &'static str)> {
    let Some(turn) = app.folded.as_ref().and_then(|folded| folded.turns.get(app.selected_turn)) else { return Vec::new() };
    let through = conversation_ops::last_prompt(app).map(|prompt| prompt.through);
    let can = |command: Command| command.availability(app).is_none();
    [('y', "copy", !turn.answer.is_empty()), ('f', "files", !turn.files.is_empty()), ('o', "open page", !turn.pages.is_empty()), ('r', "retry", through.is_some_and(|through| can(Command::Retry { through }))),
     ('b', "fork", through.is_some_and(|through| can(Command::Fork { through }))), ('u', "undo", through.is_some() && !turn.files.is_empty())].into_iter().filter(|(_, _, shown)| *shown).map(|(key, words, _)| (key, words)).collect()
}

/// One key on the selected turn. The commands read the same selection, so a key and its palette row agree.
pub fn turn_key(app: &mut App, key: char) {
    if key == 'f' {
        let Some(id) = app.folded.as_ref().and_then(|folded| folded.turns.get(app.selected_turn)).filter(|turn| !turn.files.is_empty()).map(|turn| format!("files:{}", turn.id)) else { app.notice = "This turn changed no files.".into(); return };
        app.toggle_id(&id);
        return;
    }
    if key == 'o' { open_page(app); return; }
    if key == '\n' {
        let wanted = ["copy-answer", "open-page", "copy-turn", "retry", "edit", "fork", "undo", "timing", "read-aloud", "review"];
        let entries = catalogue(app).into_iter().filter(|entry| wanted.contains(&entry.item.id.as_str())).map(|mut entry| { entry.item.search_only = None; entry.item.section.clear(); entry }).collect();
        app.palette = Some(Palette::new(&format!("Turn {}", app.selected_turn + 1), entries));
        return;
    }
    let through = conversation_ops::last_prompt(app).map(|prompt| prompt.through);
    let command = match (key, through) {
        ('y', _) => Command::CopyAnswer,
        ('r', Some(through)) => Command::Retry { through },
        ('b', Some(through)) => Command::Fork { through },
        ('u', Some(through)) => { crate::undo::open(app, through); return; }
        _ => { app.notice = "This turn has no prompt to act on.".into(); return; }
    };
    if let Some(reason) = command.availability(app) { app.notice = reason; return; }
    run(app, command);
}

/// The page the selected turn rendered, else the chat's newest one.
fn page(app: &App) -> Option<&awui_view::turns::HtmlRenderRef> {
    let turns = &app.folded.as_ref()?.turns;
    if app.focus == crate::input::Focus::Turns { return turns.get(app.selected_turn)?.pages.last(); }
    turns.iter().rev().find_map(|turn| turn.pages.last())
}

/// Open a rendered page live in the browser, in this client's colours.
fn open_page(app: &mut App) {
    let (Some(page), Some(session)) = (page(app), app.session.as_ref()) else { app.notice = "This turn rendered no page.".into(); return };
    let paper = app.theme.paper();
    let url = awui_view::rendered_page::live_url(&app.base, &awui_client::endpoints::chat_page_path(&session.chat_id, &page.id), paper.appearance, &paper.variables);
    let title = awui_view::rendered_page::page_title(&page.title);
    let opener = if cfg!(target_os = "macos") { "open" } else { "xdg-open" };
    let quiet = std::process::Stdio::null;
    app.notice = match std::process::Command::new(opener).arg(&url).stdin(quiet()).stdout(quiet()).stderr(quiet()).spawn() {
        Ok(mut child) => { std::thread::spawn(move || child.wait()); format!("Opened “{title}” in the browser.") }
        Err(error) => format!("Could not run {opener}: {error}"),
    };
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
        PaletteAction::AllCommands => app.palette = Some(Palette::new("All commands", catalogue(app))),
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
        PaletteAction::Press(action) => app.action(action, app.viewport.1 as usize),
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
    fn the_palette_opens_short_and_typing_or_the_last_row_reaches_every_command() {
        let mut app = crate::shot::app(crate::shot::Scene::Showcase, false).expect("fixture");
        let ids = |app: &App| app.palette.as_ref().expect("palette").matches().iter().map(|entry| entry.item.id.clone()).collect::<Vec<_>>();
        open(&mut app);
        let short = ids(&app);
        assert_eq!((short[0].as_str(), short.last().map(String::as_str)), ("new", Some("all-commands")));
        assert!(short.len() <= 12 && !short.iter().any(|id| id == "requests" || id == "stop" || id.starts_with("session:")), "nothing waits, nothing runs, and the only session is on screen: {short:?}");
        let palette = app.palette.as_mut().expect("palette");
        palette.paste("side panel");
        assert_eq!(palette.selected().expect("a match").item.id, "sidebar", "a command the short page leaves out is still found");
        while !palette.query.is_empty() { palette.backspace(); }
        assert_eq!(ids(&app), short, "clearing the words brings the short page back");
        for _ in 0..short.len() { app.palette.as_mut().expect("palette").next(); }
        accept(&mut app);
        assert!(ids(&app).len() > 30 && ids(&app).contains(&"sidebar".to_owned()), "the last row lists them all");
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
