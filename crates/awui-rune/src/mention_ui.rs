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
    pub index: usize,
    /// Escape's one-shot disable; reset when the query changes.
    pub dismissed: bool,
    /// Cached slash and saved-prompt listings for this open chat, read once on demand.
    pub commands: Option<Vec<SlashCommand>>,
    pub prompts: Option<Vec<SavedPrompt>>,
    /// The `@` file listing, fetched from the workspace the open chat belongs to.
    pub files: Option<Vec<String>>,
    /// The query that currently appears in the box; a server reply carries its own query tuple too.
    pub files_for: Option<String>,
    pub files_query: Option<String>,
    pub files_read_for: Option<(String, String)>,
    pub commands_for: Option<String>,
    /// The one listing being read off the UI thread, if any.
    pub loading: Option<std::sync::mpsc::Receiver<Loaded>>,
}

/// A listing a worker read for the menu, with the chat or workspace it belongs to.
pub enum Loaded {
    Commands { chat: String, commands: Vec<SlashCommand> },
    Files { workspace: String, query: String, files: Vec<String> },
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
        // Unread yet (the poll in prompt_ui.rs fetches it) or read with prompts to offer; an
        // empty saved list offers no menu, as the web's `(savedPrompts?.length ?? 0) > 0`.
        match &s.mention.prompts {
            None => return Some(MenuKind::Prompt),
            Some(p) if !p.is_empty() => return Some(MenuKind::Prompt),
            _ => return None,
        }
    }
    // The shared range is bounded by the caret: a file reference is valid in a sentence too.
    let caret = awui_view::strings::utf16_len(&s.draft.text[..s.draft.range().1]);
    awui_view::file_drop::mention_range(&s.draft.text, caret).map(|_| MenuKind::Mention)
}

fn query_of<'a>(text: &'a str, kind: MenuKind) -> &'a str {
    if text.len() < 2 { return ""; }
    let _ = kind;
    &text[1..]
}

/// The token's own server query, kept in UTF-16 units until this HTTP boundary.
fn mention_query(s: &State) -> String {
    let caret = awui_view::strings::utf16_len(&s.draft.text[..s.draft.range().1]);
    awui_view::file_drop::mention_range(&s.draft.text, caret)
        .map(|range| awui_view::strings::utf16_slice(&s.draft.text, range.start + 1, range.end)).unwrap_or_default()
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
            // `/workspaces/:id/files?q=...` owns candidate ranking, including non-ASCII tokens.
            s.mention.files.clone().unwrap_or_default().into_iter().take(30).map(MenuItem::File).collect()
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

/// Load anything the current menu needs but has not fetched yet, off the UI thread: the read was a
/// blocking HTTP call joined here, which froze the window up to the client's timeout the first time
/// `/` or `@` opened. Returns true when a listing arrived. Without a live session the menu stays what
/// the fixture set.
pub fn poll(s: &mut State, tx: &mut Tx) -> bool {
    if let Some(rx) = s.mention.loading.as_ref() {
        match rx.try_recv() {
            Ok(loaded) => {
                s.mention.loading = None;
                match loaded {
                    Loaded::Commands { chat, commands } => { s.mention.commands = Some(commands); s.mention.commands_for = Some(chat); }
                    Loaded::Files { workspace, query, files } => {
                        let current = s.mention.files_read_for.as_ref().is_some_and(|wanted| wanted == &(workspace.clone(), query.clone()));
                        match (current, s.mention.files_query.as_deref() == Some(query.as_str())) {
                            (true, true) => {
                                s.mention.files_read_for = None;
                                s.mention.files = Some(files);
                                s.mention.files_for = Some(workspace);
                                s.mention.files_query = Some(query);
                            },
                            (true, false) => { /* A pending current read owns the next response. */ },
                            (false, _) => { s.mention.files_read_for = None; },
                        }
                    }
                }
                return true;
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => { tx.wake_after(std::time::Duration::from_millis(30)); return false; }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => { s.mention.loading = None; }
        }
    }
    let Some(kind) = menu_kind(s) else { return false };
    let Some(session) = s.session.as_ref() else { return false };
    let Some((client, workspace)) = session.file_client() else { return false };
    let chat = session.chat_id.clone();
    let (sent, rx) = std::sync::mpsc::channel();
    match kind {
        MenuKind::Slash | MenuKind::Skill => {
            // A listing with no source was set up front (a scene's fixture): it stands.
            if s.mention.commands.is_some() && s.mention.commands_for.as_deref().is_none_or(|read_for| read_for == chat) { return false; }
            s.mention.commands = None;
            std::thread::spawn(move || {
                let commands = match client.chat_commands(&chat) {
                    Ok(value) => {
                        let harness: Vec<SlashCommand> = value.get("commands").and_then(|c| c.as_array()).map(|list| list.iter().filter_map(|entry| serde_json::from_value::<SlashCommand>(entry.clone()).ok()).collect()).unwrap_or_default();
                        commands::merge_commands(&harness, None)
                    }
                    Err(_) => commands::app_command_catalogue(),
                };
                let _ = sent.send(Loaded::Commands { chat, commands });
            });
        }
        // The saved-prompt list is read by prompt_ui::poll's one outstanding request, which
        // also feeds the manager.
        MenuKind::Prompt => return false,
        MenuKind::Mention => {
            let query = mention_query(s);
            if s.mention.files.is_some() && s.mention.files_for.as_deref().is_none_or(|read_for| read_for == workspace) && s.mention.files_query.as_deref() == Some(query.as_str()) { return false; }
            let request: Option<(String,String)> = Some((workspace.clone(), query.clone()));
            if s.mention.files_read_for != request {
                s.mention.files_read_for = request;
                s.mention.files = None;
                let _restart_thread = s.mention.loading.take();
            }
            s.mention.files_query = Some(query.clone());
            std::thread::spawn(move || {
                let files = client.project_files(&workspace, &query).ok().and_then(|value| value.get("files").and_then(|f| f.as_array()).map(|list| list.iter().take(50).filter_map(|entry| entry.as_str().map(str::to_string)).collect())).unwrap_or_default();
                let _ = sent.send(Loaded::Files { workspace, query, files });
            });
        }
    }
    s.mention.loading = Some(rx);
    tx.wake_after(std::time::Duration::from_millis(30));
    false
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
#[cfg_attr(test, allow(dead_code))]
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
            // The whole draft becomes the prompt, its first {{blank}} selected (insertPrompt).
            crate::prompt_ui::insert_picked(s, prompt);
            s.mention.dismissed = true;
        }
        MenuItem::File(path) => {
            // Look at where the leading @ is: drop the typed token, insert the reference there.
            let caret = awui_view::strings::utf16_len(&s.draft.text[..s.draft.range().1]);
            if let Some(range) = awui_view::file_drop::mention_range(&s.draft.text, caret) {
                let next = awui_view::file_drop::complete_mention(&s.draft.text, range, path);
                let refs = awui_view::image_tags::refs_after_text_edit(&s.composer.refs, &s.draft.text, &next.text);
                let mut draft = TextEdit::new(&next.text);
                draft.focused = true;
                draft.set_caret(awui_view::strings::utf16_to_byte(&next.text, next.caret));
                s.composer.refs = refs;
                s.draft = draft;
            }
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
            MenuKind::Prompt if s.mention.prompts.is_none() => "Loading…".to_string(),
            MenuKind::Prompt => format!("No saved prompt matches #{}", query_of(&s.draft.text, kind)),
            MenuKind::Mention => "No matching file.".to_string(),
            _ => "No matching command.".to_string(),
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
                .on_press(move |s: &mut State, tx: &mut Tx| {
                    s.mention.index = i;
                    complete(s, tx);
                })
                .child(icon("lead", match item {
                    MenuItem::Prompt(_) => icons::PLAN,
                    MenuItem::File(_) => icons::FILE,
                    MenuItem::Command(c) if commands::is_skill(c) => icons::SPARK,
                    MenuItem::Command(_) => icons::RAYS,
                }, 13.0, if matches!(item, MenuItem::Prompt(_)) { t.accent } else { t.muted }))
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
    let mut panel_body = col()
        .key("mention-list-pad")
        .w_full()
        .px(4.0)
        .pb(8.0)
        .child(body);
    if kind == MenuKind::Prompt {
        panel_body = panel_body.child(ui::hairline(t)).child(crate::prompt_ui::manage_footer(s));
    }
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
        .transition(theme::pop_up())
        .transition_motion(theme::SPRING_ANIM, theme::LEAVE)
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

