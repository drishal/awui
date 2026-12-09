//! The composer's insertion menus: `@` picks a project file, `#` a saved prompt with its `{{blanks}}`
//! ready to type over, `/` (and `$` where the harness has skills) the harness's slash commands.
//! Mirrors the input-mode leg of `Composer.tsx:624-770`, driving `awui-view::{commands, draft_chips,
//! prompt_blanks}` for matching/ranking and `awui-api::{project_files, chat_commands, saved_prompts}`
//! for data. The plain TextInput stays the editor; this module owns the popover's lifecycle and key
//! handling only.
//!
//! Anchored above the composer input, scrolling, with arrow/Tab/Enter completing and Escape closing.

use rune::{El, Key, KeyEvent, TextEdit, Tx, col, el, row, text};

use awui_view::commands::{self, SlashCommand};
use awui_view::prompt_blanks::{self, SavedPrompt};

use crate::theme;
use crate::ui::{self, icon, icons};
use crate::State;

/// What the current draft asks the menu to be: slash, skill, prompt, mention, none.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuKind {
    Slash,
    Skill,
    Prompt,
    Mention,
}

/// Which menu is up right now, with its current selection. State caches the latest listing here so
/// arrow keys never refetch, and Escape stays a one-shot dismissal.
#[derive(Debug, Default)]
pub struct MentionState {
    pub kind: Option<MenuKind>,
    pub index: usize,
    /// Escape's one-shot disable; reset when the query changes.
    pub dismissed: bool,
    /// Cached slash and saved-prompt listings for this open chat, read once on demand.
    pub commands: Option<Vec<SlashCommand>>,
    pub prompts: Option<Vec<SavedPrompt>>,
    /// The `@` file listing, fetched from the workspace the open chat belongs to.
    pub files: Option<Vec<String>>,
    /// When the listing was requested, for ignoring a stale answer.
    pub files_for: Option<String>,
}

/// What the draft's first word is asking the menu to be: the `/name` (slash), `$skill` (skill,
/// only if the harness has any), `#prompt` (saved prompt, when any) or `@path` (mention).
pub fn menu_kind(s: &State) -> Option<MenuKind> {
    if s.mention.dismissed { return None; }
    let text = s.draft.text.trim_start();
    // Drafts the editor stores start at the caret; we want the whole first line from position 0.
    let line = s.draft.text.split('\n').next().unwrap_or("");
    let _ = (text, line);
    let draft = s.draft.text.as_str();
    // "/" before the first space, at the very start of the draft (web: /^\/(\S*)$/ on the whole text).
    if draft.starts_with('/') && !draft.contains(char::is_whitespace) { return Some(MenuKind::Slash); }
    if draft.starts_with('$') && !draft.contains(char::is_whitespace) {
        let skills = s.mention.commands.as_ref().is_some_and(|c| c.iter().any(commands::is_skill));
        if skills { return Some(MenuKind::Skill); }
        return None;
    }
    if draft.starts_with('#') && !draft.contains(char::is_whitespace) {
        let saved = s.mention.prompts.as_ref().is_some_and(|p| !p.is_empty());
        if saved { return Some(MenuKind::Prompt); }
        return None;
    }
    // "@name" — a mention opens while the token is still being typed (the leading '@' anywhere with
    // a word boundary before it; here we require it to be the entire first token, as the web's /\/(\S*)$/).
    if draft.starts_with('@') && !draft.contains(char::is_whitespace) { return Some(MenuKind::Mention); }
    None
}

fn query_of<'a>(text: &'a str, kind: MenuKind) -> &'a str {
    if text.len() < 2 { return ""; }
    let _ = kind;
    &text[1..]
}

/// The entries the menu currently lists. Owned to keep arrow handlers simple.
pub fn current_items(s: &State) -> Vec<MenuItem> {
    let Some(kind) = menu_kind(s) else { return Vec::new() };
    let query = query_of(&s.draft.text, kind);
    match kind {
        MenuKind::Slash => {
            let all = s.mention.commands.clone().unwrap_or_else(commands::app_command_catalogue);
            commands::slash_menu(&all, query).into_iter().take(20).map(MenuItem::Command).collect()
        }
        MenuKind::Skill => {
            let all = s.mention.commands.clone().unwrap_or_default();
            commands::skill_menu(&all, query).into_iter().take(20).map(MenuItem::Command).collect()
        }
        MenuKind::Prompt => {
            let prompts = s.mention.prompts.clone().unwrap_or_default();
            let refs: Vec<&SavedPrompt> = prompts.iter().collect();
            prompt_blanks::match_prompts(&refs, query).into_iter().take(20).map(|p| MenuItem::Prompt(p.clone())).collect()
        }
        MenuKind::Mention => {
            let files = s.mention.files.clone().unwrap_or_default();
            let q = query.to_lowercase();
            let mut out: Vec<&String> = files.iter().filter(|path| q.is_empty() || path.to_lowercase().contains(&q)).collect();
            // The web ranks a basename hit first; simple ordering here: paths that start with the query,
            // then any that contain it.
            out.sort_by_key(|path| if path.to_lowercase().starts_with(&q) { 0 } else { 1 });
            out.into_iter().take(30).map(|path| MenuItem::File(path.clone())).collect()
        }
    }
}

#[derive(Debug, Clone)]
pub enum MenuItem {
    Command(SlashCommand),
    Prompt(SavedPrompt),
    File(String),
}

impl MenuItem {
    pub fn title(&self) -> String {
        match self {
            Self::Command(c) => format!("/{}", c.name),
            Self::Prompt(p) => format!("#{}", p.name),
            Self::File(path) => format!("@{path}"),
        }
    }

    pub fn subtitle(&self) -> String {
        match self {
            Self::Command(c) => c.description.clone().unwrap_or_default(),
            Self::Prompt(p) => prompt_blanks::prompt_gist(p),
            Self::File(path) => path.clone(),
        }
    }
}

/// Load anything the current menu needs but has not fetched yet. Side effects only — reads
/// through the live session when there is one, otherwise the menu stays whatever the fixture has.
pub fn load_when_open(s: &mut State) {
    let Some(kind) = menu_kind(s) else { return };
    match kind {
        MenuKind::Slash | MenuKind::Skill => {
            if s.mention.commands.is_some() { return; }
            let commands = read_commands(s);
            s.mention.commands = Some(commands);
        }
        MenuKind::Prompt => {
            if s.mention.prompts.is_some() { return; }
            let prompts = read_prompts(s);
            s.mention.prompts = Some(prompts);
        }
        MenuKind::Mention => {
            if s.mention.files.is_some() { return; }
            let files = read_files(s);
            s.mention.files = Some(files);
        }
    }
}

fn read_commands(s: &State) -> Vec<SlashCommand> {
    let default = commands::app_command_catalogue();
    let Some(session) = s.session.as_ref() else { return default };
    // The session's file_client yields a cloneable handle that we can send to a worker.
    let Some((client, _)) = session.file_client() else { return default };
    let chat_id = session.chat_id.clone();
    match std::thread::spawn(move || client.chat_commands(&chat_id)).join() {
        Ok(Ok(value)) => {
            let harness: Vec<SlashCommand> = value.get("commands").and_then(|c| c.as_array()).map(|list| list.iter().filter_map(|entry| serde_json::from_value::<SlashCommand>(entry.clone()).ok()).collect()).unwrap_or_default();
            commands::merge_commands(&harness, None)
        }
        _ => default,
    }
}

fn read_prompts(s: &State) -> Vec<SavedPrompt> {
    let Some(session) = s.session.as_ref() else {
        // A fixture: one saved prompt lets the stills and scripts see the menu when no server exists.
        return vec![SavedPrompt { id: "demo-review".into(), name: "review".into(), text: "Review {{file}} and list its risks\nwith one-line fixes".into(), updated_at: 0.0 }];
    };
    match session.saved_prompts() {
        Ok(value) => value.get("prompts").and_then(|p| p.as_array()).map(|list| list.iter().filter_map(|entry| serde_json::from_value::<SavedPrompt>(entry.clone()).ok()).collect()).unwrap_or_default(),
        Err(_) => Vec::new(),
    }
}

fn read_files(s: &State) -> Vec<String> {
    // The project-files listing is the same one the file viewer uses; reuse what main.rs already keeps.
    if let Some(files) = s.project_files.clone() { return files; }
    let Some(session) = s.session.as_ref() else {
        return vec!["src/main.rs".into(), "src/theme.rs".into(), "src/web/Composer.tsx".into(), "crates/awui-rune/src/main.rs".into()];
    };
    let Some((client, workspace)) = session.file_client() else { return Vec::new() };
    match std::thread::spawn(move || client.project_files(&workspace, "")).join() {
        Ok(Ok(value)) => value.get("files").and_then(|f| f.as_array()).map(|list| list.iter().take(400).filter_map(|entry| entry.as_str().map(str::to_string)).collect()).unwrap_or_default(),
        _ => Vec::new(),
    }
}

/// Move the menu selection by `step`, wrapping (web: ArrowUp/ArrowDown), returns true if handled.
fn step(s: &mut State, step: isize) -> bool {
    let Some(_) = menu_kind(s) else { return false };
    let count = current_items(s).len();
    if count == 0 { return false; }
    let next = (s.mention.index as isize + step + count as isize) as usize % count;
    s.mention.index = next;
    true
}

/// Handle the keys the menu claims: Escape (dismiss), arrows (move), Tab and Enter (complete).
/// Returns true when the key was consumed. Resetting `dismissed` happens on a query change, as on the web.
pub fn menu_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if menu_kind(s).is_none() { return false; }
    match &ev.key {
        Key::Escape => {
            s.mention.dismissed = true;
            true
        }
        Key::Up => step(s, -1),
        Key::Down => step(s, 1),
        Key::Tab if !ev.mods.shift => complete(s, tx),
        Key::Enter if !ev.mods.shift => complete(s, tx),
        _ => false,
    }
}

/// Commit the active item: a slash command fills its name; a saved prompt replaces the draft (the
/// first `{{blank}}` is selected); a file mention inserts the `@path ` reference.
fn complete(s: &mut State, _tx: &mut Tx) -> bool {
    let items = current_items(s);
    let Some(item) = items.get(s.mention.index.min(items.len().saturating_sub(1))) else {
        // Nothing on offer: let the key be the editor's.
        s.mention.dismissed = true;
        return false;
    };
    match item {
        MenuItem::Command(command) => {
            s.draft = TextEdit::new(&format!("/{} ", command.name));
            s.draft.focused = true;
            s.draft.set_caret(s.draft.text.len());
            s.mention.dismissed = true;
            // The menu redirects here only for the catalogue commands; an app command is run by
            // /side/&c through ui::send when the user then hits Enter again.
        }
        MenuItem::Prompt(prompt) => {
            let text = prompt.text.clone();
            s.draft = TextEdit::new(&text);
            s.draft.focused = true;
            // Select the first {{blank}} to type over, exactly the web's insertPrompt.
            if let Some(blank) = prompt_blanks::blanks(&text).into_iter().next() {
                let from = byte_caret(&text, blank.start);
                let to = byte_caret(&text, blank.end);
                s.draft.set_selection(from, to);
            } else {
                s.draft.set_caret(text.len());
            }
            s.mention.dismissed = true;
        }
        MenuItem::File(path) => {
            // Look at where the leading @ is: drop the typed token, insert the reference there.
            let draft = s.draft.text.clone();
            let after = if draft.starts_with('@') { "" } else { draft.as_str() };
            let next = format!("@{} {}", path, after);
            s.draft = TextEdit::new(&next);
            s.draft.focused = true;
            s.draft.set_caret(path.len() + 2);
            s.mention.dismissed = true;
        }
    }
    true
}

/// Where the menu's anchor sits: the composer card's left edge, just above the input field.
pub fn mention_menu(s: &State, layer: &mut Vec<El>) -> Option<El> {
    let Some(kind) = menu_kind(s) else { return None };
    let items = current_items(s);
    let t = &s.theme;
    let mut body = col().key("mention-list").w_full().max_h(280.0).gap(2.0);
    if items.is_empty() {
        let message = match kind {
            MenuKind::Prompt => "No saved prompts match.",
            MenuKind::Mention => "No matching file.",
            _ => "No matching command.",
        };
        body = body.child(text(message).font(theme::small()).color(t.muted).px(12.0).py(8.0));
    } else {
        for (i, item) in items.iter().enumerate() {
            let chosen = i == s.mention.index.min(items.len() - 1);
            let title = item.title();
            let subtitle = item.subtitle();
            let row_el = row()
                .key(format!("mention-{i}"))
                .role("option")
                .label(format!("{title} {subtitle}"))
                .a11y_selected(chosen)
                .focusable(true)
                .w_full()
                .h(32.0)
                .px(12.0)
                .gap(10.0)
                .center_y()
                .radius(8.0)
                .fill(if chosen { t.active() } else { t.card().alpha(0.0) })
                .hover(t.hover())
                .on_press_tx(move |s: &mut State, tx: &mut Tx| {
                    s.mention.index = i;
                    complete(s, tx);
                })
                .child(icon("lead", match item {
                    MenuItem::Prompt(_) => icons::FILE,
                    MenuItem::File(_) => icons::FILE,
                    MenuItem::Command(c) if commands::is_skill(c) => icons::SPARK,
                    MenuItem::Command(_) => icons::RAYS,
                }, 13.0, t.muted))
                .child(text(title).font(theme::small()).color(t.text))
                .child(text(subtitle).font(theme::label()).color(t.muted).truncate().grow(1.0).min_w(0.0));
            body = body.child(row_el);
        }
    }
    let header_text = match kind {
        MenuKind::Slash => "/ commands",
        MenuKind::Skill => "$ skills",
        MenuKind::Prompt => "# saved prompts",
        MenuKind::Mention => "@ project files",
    };
    let panel_body = col()
        .key("mention-list-pad")
        .w_full()
        .px(4.0)
        .pb(8.0)
        .child(body);
    let mut panel = col()
        .key("mention-menu")
        .role("listbox")
        .label(header_text)
        .w(420.0)
        .max_w(560.0)
        .radius(12.0)
        .clip_rounded(12.0)
        .fill(t.dock())
        .border(1.0, t.hairline())
        .shadow(8.0, 24.0, t.bg.alpha(0.55))
        .transition(rune::Transition::offset(0.0, 6.0).combined(rune::Transition::opacity()))
        .transition_motion(theme::ENTER, theme::LEAVE)
        .child(row().w_full().h(30.0).px(12.0).center_y().child(text(header_text).font(theme::label()).color(t.muted)))
        .child(ui::hairline(t))
        .child(panel_body);
    panel = panel.above("composer-card", 8.0);
    // `layer` is the dock's overlay vector (consumers animate presence).
    layer.push(el().key("mention-anchor"));
    Some(panel)
}

/// Reset the one-shot dismissal when the draft's first token changed (the web's `menuDismissed`
/// reset lives in a useEffect keyed on the three query strings).
pub fn on_query_change(s: &mut State) {
    s.mention.dismissed = false;
    s.mention.index = 0;
}

/// Byte offset of the `utf16`-unit index within `text`, bounded at a char boundary (TextEdit bytes).
fn byte_caret(text: &str, utf16: usize) -> usize {
    let mut units = 0;
    for (bytes, ch) in text.char_indices() {
        if units >= utf16 { return bytes; }
        units += ch.len_utf16();
    }
    text.len()
}
