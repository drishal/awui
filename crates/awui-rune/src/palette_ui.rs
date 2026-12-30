//! The command palette (Ctrl+K; `CommandPalette.tsx`, `.palette` in `banners-dialogs.css`): one search box over one
//! list of the app's actions, under a dimmed window. A 600 px card on `--card` with a strong hairline and the float
//! shadow, 96 px from the top; the search is 16 px in a 12 x 14 field; a row is 40 px (a 16 px kind glyph, the label,
//! its quiet detail, the shortcut as keycaps), the keyboard's row washed, the last rows fading into the card's edge.
//!
//! It arrives by fading and rising a few pixels on the spring and leaves quickly. The search keeps focus the whole time
//! (Up/Down move the row, Enter runs it, Escape closes), so a pointer is never required.

use rune::{Color, El, ScrollSpec, TextEdit, TextStyle, col, el, row, text};
use rune_kit::TextInput;

use crate::icons::Glyph;
use crate::theme::{self, Theme};
use crate::ui::{icon, icons};
use crate::zoom::Zoom;
use crate::State;

/// What a row does when it runs. Every variant is wired to a real action; rows whose action
/// only applies sometimes (Stop while idle, Undo with no undo standing) are filtered out of
/// `matches` instead of drawing dead.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Act {
    NewChat,
    Stop,
    Rename,
    ChatLink,
    Compact,
    Review,
    Timeline,
    Find,
    Handoff,
    WorkerPlan,
    SideChat,
    CloseChat,
    Beside,
    PopOut,
    PopBack,
    Document,
    Worktrees,
    Terminal,
    GitHub,
    /// One prompt run by several agents, each in its own worktree.
    Compare,
    Races,
    SearchProject,
    BrowseSessions,
    ChooseFolder,
    SavedPrompts,
    Routines,
    Memory,
    NewRoom,
    Dashboard,
    OpenTeam,
    ToggleContext,
    Usage,
    PerformanceHud,
    HeaderReset,
    Settings,
    Shortcuts,
    PrevTab,
    NextTab,
    Reopen,
    UndoMark,
    PinTab,
    Pair,
    /// Flip between the light and dark scheme.
    Scheme,
    ManageThemes,
    Zoom(crate::zoom::Zoom),
}

/// One command: its id, label, glyph, the second line, the shortcut's keys, and the section it sits in.
pub struct Item {
    pub label: &'static str,
    pub glyph: Glyph,
    pub detail: &'static str,
    pub keys: &'static [&'static str],
    pub section: &'static str,
    pub act: Act,
}

/// The list's spine in the web's order and section names (`paletteItems` in App.tsx): the
/// chat you are in, the work around it, then the app. Web rows with no Rune action behind them
/// (a new tab as its own entry, restart, export, reload, per-model rows) are not drawn here;
/// `matches` hides the rows whose moment has not come (Stop while idle, Undo with no undo).
pub const ITEMS: &[Item] = &[
    Item { label: "New chat", glyph: icons::PLUS, detail: "Start a chat in this project", keys: &["Ctrl", "N"], section: "Chat", act: Act::NewChat },
    Item { label: "Stop", glyph: icons::STOP, detail: "Stop the running agent", keys: &["Esc"], section: "Chat", act: Act::Stop },
    Item { label: "Rename chat", glyph: icons::EDIT, detail: "Give it a new title", keys: &[], section: "Chat", act: Act::Rename },
    Item { label: "Copy chat link", glyph: icons::LINK, detail: "A link that reopens this chat", keys: &[], section: "Chat", act: Act::ChatLink },
    Item { label: "Compact context", glyph: icons::QUEUE, detail: "Free context for a longer run", keys: &[], section: "Chat", act: Act::Compact },
    Item { label: "Review changes", glyph: icons::FILE, detail: "Inspect files changed in this chat", keys: &[], section: "Chat", act: Act::Review },
    Item { label: "File timeline", glyph: icons::CLOCK, detail: "Browse file snapshots by turn", keys: &[], section: "Chat", act: Act::Timeline },
    Item { label: "Find in this chat", glyph: icons::SEARCH, detail: "Find text inside this chat", keys: &["Ctrl", "F"], section: "Chat", act: Act::Find },
    Item { label: "Hand off", glyph: icons::SWAP, detail: "Continue in another harness, with a briefing", keys: &[], section: "Chat", act: Act::Handoff },
    Item { label: "Worker plan…", glyph: icons::AGENTS, detail: "Review the lead/worker proposal; only Confirm starts workers", keys: &[], section: "Chat", act: Act::WorkerPlan },
    Item { label: "New side chat…", glyph: icons::CHAT, detail: "Ask about this conversation without adding to it", keys: &[], section: "Chat", act: Act::SideChat },
    Item { label: "Close chat", glyph: icons::X, detail: "Close this chat tab", keys: &["Ctrl", "W"], section: "Chat", act: Act::CloseChat },
    Item { label: "Open a chat beside this one", glyph: icons::SPLIT, detail: "split", keys: &[], section: "Chat", act: Act::Beside },
    Item { label: crate::popout::OUT, glyph: icons::NEW_TAB, detail: "Pop this chat out; the run goes on", keys: &[], section: "Chat", act: Act::PopOut },
    Item { label: crate::popout::BACK, glyph: icons::NEW_TAB, detail: "Close this window and show its chat there", keys: &[], section: "Chat", act: Act::PopBack },
    Item { label: "Read a project document", glyph: icons::FILE, detail: "Open a project document beside the chat", keys: &[], section: "Work", act: Act::Document },
    Item { label: "Worktrees…", glyph: icons::BRANCH, detail: "Manage isolated Git checkouts", keys: &[], section: "Work", act: Act::Worktrees },
    Item { label: "Terminal", glyph: icons::TERMINAL, detail: "Open a terminal in this project", keys: &[], section: "Work", act: Act::Terminal },
    Item { label: "GitHub and pull requests…", glyph: icons::FORK, detail: "Inspect or create a pull request", keys: &[], section: "Work", act: Act::GitHub },
    Item { label: "Compare agents in isolated worktrees…", glyph: icons::SWAP, detail: "Compare isolated agent runs", keys: &[], section: "Work", act: Act::Compare },
    Item { label: "Races: compare a prompt's results…", glyph: icons::FLASK, detail: "Inspect project comparisons", keys: &[], section: "Work", act: Act::Races },
    Item { label: "Search in project", glyph: icons::SEARCH, detail: "Search files in this project", keys: &["Ctrl", "Shift", "F"], section: "Work", act: Act::SearchProject },
    Item { label: "Browse sessions", glyph: icons::MESSAGE_PLUS, detail: "Search chats across projects", keys: &["Ctrl", "Shift", "H"], section: "Work", act: Act::BrowseSessions },
    Item { label: "Choose project folder…", glyph: icons::FOLDER, detail: "Start a chat in another folder", keys: &[], section: "Work", act: Act::ChooseFolder },
    Item { label: "Saved prompts…", glyph: icons::STASH, detail: "Browse saved prompts", keys: &["#"], section: "Work", act: Act::SavedPrompts },
    Item { label: "Routines…", glyph: icons::CLOCK, detail: "Schedule recurring prompts", keys: &[], section: "Work", act: Act::Routines },
    Item { label: "Memory", glyph: icons::STASH, detail: "Your shared note book", keys: &[], section: "Work", act: Act::Memory },
    Item { label: "New room", glyph: icons::AGENTS, detail: "Create a room of bots", keys: &[], section: "Work", act: Act::NewRoom },
    Item { label: "All work…", glyph: icons::AGENTS, detail: "needs you · working · done", keys: &[], section: "Work", act: Act::Dashboard },
    Item { label: "Open Team", glyph: icons::AGENTS, detail: "bots, their threads, rooms", keys: &[], section: "Work", act: Act::OpenTeam },
    Item { label: "Active work", glyph: icons::SIDEBAR, detail: "Fold or open the context panel", keys: &[], section: "App", act: Act::ToggleContext },
    Item { label: "Usage across chats", glyph: icons::GAUGE, detail: "Inspect context and model usage", keys: &[], section: "App", act: Act::Usage },
    Item { label: "Reset the header's icon order", glyph: icons::REFRESH, detail: "Put the header icons back in their default order", keys: &[], section: "App", act: Act::HeaderReset },
    Item { label: "Settings", glyph: icons::SETTINGS, detail: "Edit server and device settings", keys: &["Ctrl", ","], section: "App", act: Act::Settings },
    Item { label: "Keyboard shortcuts", glyph: icons::MENU, detail: "Show every keyboard shortcut", keys: &["Ctrl", "/"], section: "App", act: Act::Shortcuts },
    Item { label: "Previous tab", glyph: icons::CHEVRON_LEFT, detail: "Show the tab before this one", keys: &["Ctrl", "["], section: "App", act: Act::PrevTab },
    Item { label: "Next tab", glyph: icons::CHEVRON_RIGHT, detail: "Show the tab after this one", keys: &["Ctrl", "]"], section: "App", act: Act::NextTab },
    Item { label: "Reopen closed tab", glyph: icons::UNDO, detail: "Reopen a recently closed chat", keys: &["Alt", "Shift", "T"], section: "App", act: Act::Reopen },
    Item { label: "Undo the last change", glyph: icons::UNDO, detail: "Undo a pin, archive, or snooze", keys: &["Ctrl", "Z"], section: "App", act: Act::UndoMark },
    Item { label: "Pin tab", glyph: icons::PIN, detail: "Pin this tab", keys: &[], section: "App", act: Act::PinTab },
    Item { label: "Pair a phone", glyph: icons::SCREEN, detail: "Pair another device", keys: &[], section: "App", act: Act::Pair },
    Item { label: "Themes", glyph: icons::PALETTE, detail: "Switch between the light and dark scheme", keys: &[], section: "App", act: Act::Scheme },
    Item { label: crate::performance::LABEL, glyph: icons::GAUGE, detail: "Toggle frame timings, process load, and chat stream activity", keys: &[crate::performance::KEY], section: "App", act: Act::PerformanceHud },
    Item { label: "Manage themes…", glyph: icons::PALETTE, detail: "upload, make, edit", keys: &[], section: "App", act: Act::ManageThemes },
    Item { label: "Zoom in", glyph: icons::ZOOM_IN, detail: "Make everything in the window larger", keys: &["Ctrl", "+"], section: "App", act: Act::Zoom(Zoom::In) },
    Item { label: "Zoom out", glyph: icons::ZOOM_OUT, detail: "Make everything in the window smaller", keys: &["Ctrl", "-"], section: "App", act: Act::Zoom(Zoom::Out) },
    Item { label: "Actual size", glyph: icons::SEARCH, detail: "Reset the zoom to 100%", keys: &["Ctrl", "0"], section: "App", act: Act::Zoom(Zoom::Reset) },
];

/// The items a query keeps, best first, by the web's own ranking (`palette.ts`, ported: label start, word start, label
/// contains, detail, then every word anywhere), keeping `ITEMS` order within a rank. Empty keeps them all in their
/// sections' order. Returns indices into `ITEMS`; each item's id for the ranker is its index.
/// Session results stay beside the commands in the same one-line search field.
pub fn session_matches(s: &State) -> Vec<usize> {
    let query = s.palette.text.trim().to_lowercase();
    if query.is_empty() { return Vec::new(); }
    s.rows.iter().enumerate().filter(|(_, row)| format!("{} {} {}", row.title, row.subtitle, row.harness).to_lowercase().contains(&query)).take(12).map(|(index, _)| index).collect()
}

/// The other chats open here, by name: the only place to search an unsent one. Only a query lists them.
pub fn open_matches(s: &State) -> Vec<crate::open_chats_ui::OpenRow> {
    if s.palette.text.trim().is_empty() { return Vec::new(); }
    let rows = crate::open_chats_ui::rows(s);
    let items = rows.iter().filter(|row| !row.current)
        .map(|row| awui_view::palette::PaletteItem { id: row.index.to_string(), section: "Work".into(), label: open_label(row), hint: Some(open_hint(row).into()), keywords: Some("tab switch".into()), ..Default::default() })
        .collect::<Vec<_>>();
    let found = awui_view::palette::rank_items(&items, &s.palette.text, items.len()).into_iter().filter_map(|item| item.id.parse::<usize>().ok()).collect::<Vec<_>>();
    let mut rows = rows.into_iter().map(Some).collect::<Vec<_>>();
    found.into_iter().filter_map(|index| rows.get_mut(index)?.take()).collect()
}

fn open_label(row: &crate::open_chats_ui::OpenRow) -> String { format!("Open chat: {}", row.title) }

fn open_hint(row: &crate::open_chats_ui::OpenRow) -> &str { if row.draft { "Not sent yet" } else { &row.detail } }

pub fn len(s: &State) -> usize { matches(s, &s.palette.text).len() + open_matches(s).len() + session_matches(s).len() }

/// Whether a row's moment has come: Stop only while a run is going (the web draws it only
/// then), Undo only while its card stands, Pin only on an unpinned tab, the header reset only
/// once the order was dragged, Reopen only with a closed tab waiting.
fn visible(s: &State, act: Act) -> bool {
    match act {
        Act::Stop => s.working || s.turns.iter().any(|turn| turn.running),
        Act::UndoMark => s.toasts.undo_front_id().is_some(),
        Act::PinTab => s.tab_lifecycle.state.tabs.get(s.active_tab).is_some_and(|tab| tab.pinned != Some(true)),
        Act::CloseChat => !s.tabs.is_empty() || s.session.is_some(),
        Act::Zoom(Zoom::Reset) => crate::zoom::factor(s) != 1.0,
        Act::HeaderReset => !matches!(s.prefs.value("headerOrder"), serde_json::Value::Null),
        Act::PrevTab => s.has_tab_step(-1),
        Act::NextTab => s.has_tab_step(1),
        Act::Reopen => s.tab_lifecycle.has_closed_tab(),
        Act::Memory => s.memory_enabled,
        Act::PopOut => !crate::popout::is_child() && s.session.is_some(),
        Act::PopBack => crate::popout::is_child(),
        // Nothing has been said yet for a side chat to read.
        Act::SideChat => s.session.is_some() && !s.turns.is_empty(),
        _ => true,
    }
}

pub fn matches(s: &State, query: &str) -> Vec<usize> {
    let items = ITEMS
        .iter()
        .enumerate()
        .filter(|(_, item)| visible(s, item.act))
        .map(|(i, it)| awui_view::palette::PaletteItem { id: i.to_string(), section: it.section.into(), label: it.label.into(), hint: Some(it.detail.into()), ..Default::default() })
        .collect::<Vec<_>>();
    awui_view::palette::rank_items(&items, query, ITEMS.len()).into_iter().filter_map(|item| item.id.parse().ok()).collect()
}

/// `encodeURIComponent` (`chat-link.ts`): unreserved marks stay, everything else is
/// percent-encoded by UTF-8 byte.
pub(crate) fn encode_component(key: &str) -> String {
    let mut out = String::with_capacity(key.len());
    for &byte in key.as_bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'!' | b'~' | b'*' | b'\'' | b'(' | b')') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// The URL a copied chat link opens (`chatLink` in chat-link.ts): the origin plus the chat's
/// hash key, its native session id when it has one, else its chat id.
fn chat_link(s: &State) -> Option<String> {
    let base = s.base.as_ref()?;
    let session = s.session.as_ref()?;
    let key = session.value.get("sessionId").and_then(serde_json::Value::as_str).map(str::to_string).unwrap_or_else(|| session.chat_id.clone());
    Some(format!("{}/#chat={}", base.trim_end_matches('/'), encode_component(&key)))
}

/// What the row at a place in the list is: a command, an open chat's tab, or a session's row.
enum Choice { Command, Open(usize), Session(usize) }

fn choice(s: &State, position: usize) -> Option<Choice> {
    let commands = matches(s, &s.palette.text).len();
    if position < commands { return Some(Choice::Command); }
    let open = open_matches(s);
    if let Some(row) = open.get(position - commands) { return Some(Choice::Open(row.index)); }
    session_matches(s).get(position - commands - open.len()).copied().map(Choice::Session)
}

/// Run the row at `index` of the current matches, then close.
pub fn run(s: &mut State, index: usize) {
    let Some(choice) = choice(s, index) else { return };
    let row = match choice {
        Choice::Command => { run_command(s, index); return }
        Choice::Open(tab) => { close(s); s.activate_tab(tab); return }
        Choice::Session(row) => row,
    };
    if let Some(row) = s.rows.get(row).map(|row| row.id.clone()) {
        if let Some(index) = s.rows.iter().position(|candidate| candidate.id == row) { s.open_row(index); }
    }
    close(s);
}

fn run_command(s: &mut State, index: usize) {
    let found = matches(s, &s.palette.text);
    if let Some(&i) = found.get(index.min(found.len().saturating_sub(1))) {
        match ITEMS[i].act {
            Act::NewChat => s.show_start(),
            Act::Stop => s.stop_run(),
            Act::Rename => crate::rename_ui::open(s),
            Act::ChatLink => {
                if let Some(link) = chat_link(s) {
                    s.pending_copy = Some(link);
                    s.copy_label = Some("Copied chat link".into());
                }
            }
            Act::Compact => s.compact_chat(),
            Act::Review => s.open_review(),
            Act::Timeline => s.open_file_timeline(false),
            Act::Find => crate::find_ui::open(s),
            Act::Handoff => s.open_handoff_menu(),
            Act::WorkerPlan => crate::worker_plan_ui::open(s),
            Act::SideChat => crate::side_ui::ask(s, None),
            Act::CloseChat => {
                let at = s.active_tab;
                s.close_tab(at);
            }
            Act::Beside => crate::side_ui::toggle(s),
            Act::PopOut => crate::popout::out_shown(s),
            Act::PopBack => crate::popout::give_back(s),
            Act::Document => s.toggle_document(),
            Act::Worktrees => crate::worktree_ui::open(s),
            Act::Terminal => s.open_terminal(),
            Act::GitHub => s.open_github(),
            Act::Compare => s.open_compare(),
            Act::Races => s.open_race(None),
            Act::SearchProject => crate::project_search_ui::open(s),
            Act::BrowseSessions => crate::browse_ui::open(s),
            Act::ChooseFolder => s.show_start(),
            Act::SavedPrompts => crate::prompt_ui::open(s, None),
            Act::Routines => crate::routines_ui::open(s),
            Act::Memory => crate::memory_ui::open(s),
            Act::NewRoom => crate::room_ui::new_room(s),
            Act::Dashboard => crate::dashboard_ui::open(s),
            Act::OpenTeam => crate::team_ui::open_sidebar(s),
            Act::ToggleContext => s.open_context(),
            Act::Usage => s.open_usage(),
            Act::PerformanceHud => crate::performance::toggle(s),
            Act::HeaderReset => s.prefs.remove("headerOrder"),
            Act::Settings => s.open_settings(),
            Act::Shortcuts => crate::shortcuts_ui::open(s),
            Act::PrevTab => s.step_tab(-1),
            Act::NextTab => s.step_tab(1),
            Act::Reopen => s.reopen_closed_tab(),
            Act::UndoMark => {
                crate::toasts::run_front_undo(s);
            }
            Act::PinTab => {
                let shown = s.tab_lifecycle.state.tabs.get(s.active_tab).map(|tab| tab.key.clone());
                s.tab_lifecycle.pin(s.active_tab);
                if let Some(at) = shown.and_then(|key| s.tab_lifecycle.state.tabs.iter().position(|tab| tab.key == key)) {
                    s.tab_lifecycle.select_index(at);
                }
                s.sync_tab_projection();
                s.tab_lifecycle.save(&mut s.prefs);
            }
            Act::Pair => crate::pair_phone_ui::open(s),
            Act::Scheme => {
                let light = !s.settings.light;
                s.set_scheme(light);
            }
            Act::ManageThemes => s.open_settings(),
            Act::Zoom(zoom) => crate::zoom::apply(s, zoom),
        }
    }
    close(s);
}

/// Open with an empty search and the first row chosen.
pub fn open(s: &mut State) {
    s.palette = TextEdit::new("");
    s.palette.focused = true;
    // One caret at a time: the composer gives its focus up while the palette is over it, and takes it back on close.
    s.draft.focused = false;
    s.palette_sel = 0;
    s.palette_open = true;
}

pub fn close(s: &mut State) {
    s.palette_open = false;
    s.draft.focused = true;
}

/// Up/Down while the palette is open (Enter is the field's own submit). Returns whether the key was used.
pub fn key(s: &mut State, key: &rune::Key) -> bool {
    let count = len(s);
    match key {
        rune::Key::Down if count > 0 => s.palette_sel = (s.palette_sel + 1) % count,
        rune::Key::Up if count > 0 => s.palette_sel = (s.palette_sel + count - 1) % count,
        _ => return false,
    }
    true
}

pub(crate) fn keycap(label: &str, t: &Theme) -> El {
    // `kbd`: 20 px min, a strong hairline with a 2 px floor, a whisper of fill, 11 / 16 medium.
    row()
        .key(format!("key-{label}"))
        .min_w(20.0)
        .h(20.0)
        .px(5.0)
        .radius(4.0)
        .center()
        .fill(t.text.alpha(0.04))
        .border(1.0, t.hairline_strong())
        .child(text(label.to_string()).font(TextStyle::new(11.0, 500.0).lh(16.0)).color(t.muted))
}

fn option(s: &State, pos: usize, i: usize, chosen: bool, stacked: bool) -> El {
    let t = &s.theme;
    let it = &ITEMS[i];
    let mut keys = row().w(72.0).gap(3.0).center_y().justify_end();
    for k in it.keys {
        keys = keys.child(keycap(k, t));
    }
    // The title has priority over its hint: the hint truncates first (its shrink factor is the
    // larger one), and at phone widths it drops under the title on its own line instead of
    // taking the title's width beside it. Either way each text truncates as one piece, and the
    // title cuts only when it alone has no room (the web's label-over-description stack).
    let title = text(it.label).font(TextStyle::new(14.0, 400.0).lh(20.0)).color(t.text).truncate();
    let hint = text(it.detail).font(TextStyle::new(12.0, 400.0).lh(16.0)).color(t.muted).truncate().shrink_by(20.0);
    let words = if stacked {
        col().grow(1.0).min_w(0.0).gap(1.0).child(title.w_full()).child(hint.w_full())
    } else {
        col().grow(1.0).min_w(0.0).gap(1.0).child(title).child(hint)
    };
    let mut r = row().key(format!("option-{}", it.label)).w_full().h(48.0).px(8.0).gap(8.0).radius(8.0).center_y().role("option").label(it.label).focusable(false).hover(t.hover()).on_press(move |s: &mut State| run(s, pos)).child(icon("g", it.glyph, 16.0, if chosen { t.text_2 } else { t.muted })).child(words).child(keys);
    if chosen {
        r = r.fill(t.accent.alpha(0.10)).child(el().key(format!("option-{}-stripe", it.label)).absolute(0.0, 11.0).size(2.0, 26.0).radius(2.0).fill(t.accent));
    }
    r
}

fn section_head(label: &str, count: usize, t: &Theme, first: bool) -> El {
    row().key(format!("head-{label}")).w_full().px(8.0).pt(if first { 4.0 } else { 10.0 }).pb(4.0).gap(6.0)
        .child(text(label.to_string()).font(TextStyle::new(11.0, 500.0).lh(14.0)).color(t.muted))
        .child(text(count.to_string()).key(format!("head-{label}-count")).font(TextStyle::new(11.0, 400.0).lh(14.0)).color(t.muted))
}

/// The whole overlay: the dim, and the card centred 96 px down.
pub fn palette(s: &State, window: (f32, f32)) -> El {
    let t = &s.theme;
    let found = matches(s, &s.palette.text);
    let sel = s.palette_sel.min((found.len() + len(s)).saturating_sub(1));

    let field = TextInput::new(&s.palette)
        .label("Search commands")
        .plain()
        .width(None)
        .placeholder("Search commands, sessions, models…")
        .on_edit(|s: &mut State| &mut s.palette)
        // Up and Down walk the list instead of moving the caret in a one-line field.
        .on_key(|s: &mut State, k: &rune::KeyEvent, _tx: &mut rune::Tx| key(s, &k.key))
        .on_submit(|s: &mut State, _tx: &mut rune::Tx| {
            let sel = s.palette_sel;
            run(s, sel)
        })
        .build(&s.kit)
        .key("palette-input");
    let search = row().key("palette-search").w_full().px(14.0).py(12.0).gap(10.0).center_y().child(icon("g",icons::SEARCH,15.0,t.muted)).child(el().grow(1.0).child(field)).child(el().key("palette-esc-badge").px(6.0).py(1.0).radius(4.0).border(1.0,t.hairline_strong()).center().child(text("Esc").key("palette-esc").font(TextStyle::new(11.0,400.0).lh(13.0)).color(t.muted)));

    let mut list = col().key("palette-list").w_full().px(6.0).pb(28.0).max_h(477.0).scroll(ScrollSpec { stick_bottom: false });
    if len(s) == 0 {
        list = list.child(row().w_full().h(40.0).px(10.0).center_y().child(text(format!("Nothing matches “{}”", s.palette.text.trim())).font(TextStyle::new(13.0, 400.0).lh(18.0)).color(t.muted)));
    }
    let mut last: Option<&str> = None;
    for (pos, &i) in found.iter().enumerate() {
        let section = ITEMS[i].section;
        // A query can move a row into a new block: its head changes to that block and counts this result set.
        if last != Some(section) {
            list = list.child(section_head(section, found.iter().filter(|&&i| ITEMS[i].section == section).count(), t, last.is_none()));
            last = Some(section);
        }
        list = list.child(option(s, pos, i, pos == sel, window.0 <= 480.0));
    }
    let open = open_matches(s);
    for (offset, chat) in open.iter().enumerate() {
        let position = found.len() + offset;
        list = list.child(chat_option(t, format!("palette-open-{}", chat.key), &open_label(chat), open_hint(chat), position, position == sel));
    }
    for (offset, row_index) in session_matches(s).into_iter().enumerate() {
        let position = found.len() + open.len() + offset;
        let Some(entry) = s.rows.get(row_index) else { continue };
        list = list.child(chat_option(t, format!("palette-session-{row_index}"), &entry.title, &entry.subtitle, position, position == sel));
    }

    // The web's card is 600px (`banners-dialogs.css`), but never wider than the window minus
    // its gutters: at phone widths a fixed 600px card ran off both edges.
    let card_w = (window.0 - 32.0).clamp(200.0, 600.0);
    let card = col()
        .key("palette-card")
        .w(card_w)
        .max_h(560.0)
        .radius(12.0)
        .clip_rounded(12.0)
        .fill(t.card())
        .border(1.0, t.hairline_strong())
        .shadow(16.0, 40.0, Color::p3(0.0, 0.0, 0.0).alpha(0.45))
        .on_escape(|s: &mut State, _tx: &mut rune::Tx| close(s))
        .transition(theme::dialog())
        .transition_motion(theme::SPRING_ANIM, theme::LEAVE)
        .child(search)
        .child(el().w_full().h(1.0).fill(t.hairline()))
        .child(list)
        .child(keyboard_foot(t));

    let scrim = col()
        .key("palette-scrim")
        .absolute(0.0, 0.0)
        .w(window.0)
        .h(window.1)
        .pt(96.0)
        .items_center()
        .on_press(|s: &mut State| close(s))
        .child(card);
    crate::dialog::modal(scrim, "palette", window, Color::p3(0.0, 0.0, 0.0).alpha(0.30))
}

/// A chat in the list, open here or not: its name over the whole row, and where it is at the end.
fn chat_option(t: &Theme, key: String, title: &str, note: &str, position: usize, chosen: bool) -> El {
    row().key(key).w_full().h(40.0).px(10.0).gap(10.0).radius(8.0).center_y().role("option").label(format!("{title}, {note}")).a11y_selected(chosen).focusable(false).fill(if chosen { t.active() } else { t.card() }).hover(t.hover())
        .on_press(move |s: &mut State| crate::palette_ui::run(s, position))
        .child(icon("session", icons::CHAT, 16.0, t.muted))
        .child(text(title.to_string()).font(TextStyle::new(14.0, 400.0).lh(20.0)).color(t.text).truncate().grow(1.0))
        .child(text(note.to_string()).font(TextStyle::new(12.0, 400.0).lh(16.0)).color(t.muted).truncate())
}

fn foot_cap(label: &'static str, t: &Theme) -> El {
    row().key(format!("palette-foot-key-{label}")).min_w(16.0).h(18.0).px(4.0).radius(4.0).center().fill(t.text.alpha(0.04)).border(1.0, t.hairline_strong())
        .child(text(label).font(TextStyle::new(10.5, 500.0).lh(13.0)).color(t.muted))
}

/// `.palette-foot`: this keyboard help remains visible even when a query has no results.
fn keyboard_foot(t: &Theme) -> El {
    row().key("palette-foot").w_full().h(30.0).px(14.0).gap(14.0).center_y()
        .child(el().w_full().absolute(0.0, 0.0).h(1.0).fill(t.hairline()))
        .child(row().gap(4.0).center_y().child(foot_cap("↑", t)).child(foot_cap("↓", t)).child(text("move").font(TextStyle::new(11.5, 400.0).lh(16.0)).color(t.muted)))
        .child(row().gap(4.0).center_y().child(foot_cap("↵", t)).child(text("run").font(TextStyle::new(11.5, 400.0).lh(16.0)).color(t.muted)))
        .child(row().gap(4.0).center_y().child(foot_cap("esc", t)).child(text("close").font(TextStyle::new(11.5, 400.0).lh(16.0)).color(t.muted)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_query_keeps_every_visible_item_in_order() {
        let s = State::new();
        let want: Vec<usize> = ITEMS.iter().enumerate().filter(|(_, item)| visible(&s, item.act)).map(|(i, _)| i).collect();
        assert_eq!(matches(&s, "  "), want);
    }

    #[test]
    fn rows_wait_for_their_moment() {
        let mut s = State::new();
        // Memory prefs: set_value saves, and the real file is the developer's own.
        s.prefs = crate::prefs::Prefs::memory();
        s.tabs.clear();
        let labels = |s: &State| matches(s, "").iter().map(|&i| ITEMS[i].label).collect::<Vec<_>>();
        // Idle, no undo standing, no tabs, default header order: those rows are not drawn.
        let drawn = labels(&s);
        for absent in ["Stop", "Undo the last change", "Pin tab", "Close chat", "Reset the header's icon order", "Reopen closed tab"] {
            assert!(!drawn.contains(&absent), "{absent} waits for its moment");
        }
        // The web's three sections stand, in order, with the Document and Hand off rows in them.
        let sections: Vec<&str> = {
            let mut seen: Vec<&str> = Vec::new();
            for item in ITEMS.iter().filter(|item| drawn.contains(&item.label)) {
                if seen.last() != Some(&item.section) {
                    seen.push(item.section);
                }
            }
            seen
        };
        assert_eq!(sections, ["Chat", "Work", "App"]);
        assert!(drawn.contains(&"Read a project document") && drawn.contains(&"Hand off"));
        // A run going and an undo standing bring their rows back.
        s.working = true;
        s.toasts.push_with_action("undo", "Pinned “Demo”", "Undo", 0.0, |_s| {});
        s.prefs.set_value("headerOrder", serde_json::json!(["menu"]));
        let drawn = labels(&s);
        assert!(drawn.contains(&"Stop") && drawn.contains(&"Undo the last change") && drawn.contains(&"Reset the header's icon order"));
    }

    #[test]
    fn a_label_that_starts_with_the_query_outranks_a_detail_that_contains_it() {
        let s = State::new();
        // "terminal" opens the Terminal row (label starts with it) before any row whose detail mentions it.
        let found = matches(&s, "terminal");
        assert_eq!(ITEMS[found[0]].label, "Terminal");
        let found = matches(&s, "usage");
        assert_eq!(ITEMS[found[0]].label, "Usage across chats");
    }

    #[test]
    fn nothing_matches_gives_an_empty_list() {
        assert!(matches(&State::new(), "zzzz-no-such-thing").is_empty());
    }

    #[test]
    fn a_chat_link_encodes_its_key_like_the_web() {
        assert_eq!(encode_component("fake:session-a"), "fake%3Asession-a");
        assert_eq!(encode_component("a b/c?d"), "a%20b%2Fc%3Fd");
        let mut s = State::new();
        s.base = Some("http://127.0.0.1:4783/".into());
        s.session = Some(crate::session::Session::recorded("http://127.0.0.1:4783", "chat-1", serde_json::json!({"sessionId": "fake:session-a"})));
        assert_eq!(chat_link(&s).as_deref(), Some("http://127.0.0.1:4783/#chat=fake%3Asession-a"));
    }
}
