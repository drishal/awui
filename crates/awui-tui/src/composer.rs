//! The prompt editor as one value: its UTF-8 caret, prompt recall, file/command choices and the draft's size.
//! Server results are supplied as values, so editing and its ratatui tests never start a harness.
use awui_view::commands::{SlashCommand, merge_commands, slash_menu};
use awui_view::{assist, list_continue, prompt_history, token_estimate};
use awui_view::prompt_history::Recall;
use awui_view::strings::{utf16_len, utf16_to_byte};
use awui_view::usage::ContextUsage;
use crate::config::Draft;
use crate::theme::Role;
use awui_client::ChatItem;
use crate::app::App;
use serde_json::Value;

use awui_view::vim::VimKey;
use crate::input::Action;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EditAction { History(bool), Newline, Indent(bool), Move(i32), Complete(bool), Dismiss, ToggleStyle, TakeSuggestion, DeclineSuggestion,
    /// The start or the end of the draft's logical line.
    LineEdge(bool) }

/// Which composer key owns this press; the special entries here also appear in `input::bindings` for help.
pub fn edit_action(app: &App, key: &VimKey) -> Option<Action> {
    let file = !app.composer.file_menu().is_empty();
    let slash = app.composer.slash_menu(false).is_some_and(|menu| !menu.is_empty());
    if key.ctrl {
        match key.name.as_str() {
            "a" => return Some(Action::Composer(EditAction::LineEdge(false))),
            "e" => return Some(Action::Composer(EditAction::LineEdge(true))),
            "b" => return Some(Action::Left),
            "f" => return Some(Action::Right),
            "n" if file || slash => return Some(Action::Composer(EditAction::Move(1))),
            _ => {}
        }
    }
    if key.meta || key.ctrl && !matches!(key.name.as_str(), "j" | "ctrl+j") { return None; }
    let outdent = key.shift || key.name == "backtab";
    let suggested = !key.shift && app.suggestion().is_some();
    let action = if suggested && matches!(key.name.as_str(), "tab" | "right") {
        Action::Composer(EditAction::TakeSuggestion)
    } else if suggested && key.name == "escape" {
        Action::Composer(EditAction::DeclineSuggestion)
    } else if matches!(key.name.as_str(), "backtab" | "tab") && outdent && app.focus == crate::input::Focus::Composer && app.chat_config().is_some_and(|config| config.permission_modes.len() > 1) {
        Action::CyclePermission
    } else if matches!(key.name.as_str(), "up" | "down") && !key.shift {
        if file || slash { Action::Composer(EditAction::Move(if key.name == "up" { -1 } else { 1 })) }
        else { Action::Composer(EditAction::History(key.name == "up")) }
    } else if key.name == "escape" && !key.ctrl {
        (file || app.composer.mention().is_some() || slash || app.vim.style == crate::vim::KeybindStyle::Vim).then_some(Action::Composer(EditAction::Dismiss))?
    } else if key.name == "enter" && key.shift || key.ctrl && matches!(key.name.as_str(), "j" | "ctrl+j") {
        Action::Composer(EditAction::Newline)
    } else if key.name == "enter" && (file || slash) {
        Action::Composer(EditAction::Complete(false))
    } else if key.name == "tab" && !key.shift && (file || slash) {
        Action::Composer(EditAction::Complete(true))
    } else if key.name == "tab" || outdent {
        let caret = app.composer.caret();
        list_continue::indent_list(&app.composer.draft.text, caret, caret, outdent).map(|_| Action::Composer(EditAction::Indent(outdent)))?
    } else { return None };
    Some(action)
}



#[derive(Clone, Debug, Default)]
pub struct FileChoice { pub query: Option<String>, pub files: Vec<String>, pub selected: usize, pub dismissed: bool }

#[derive(Clone, Debug, Default)]
pub struct Composer {
    pub draft: Draft,
    pub recall: Option<Recall>,
    pub files: FileChoice,
    pub commands: Vec<SlashCommand>,
    pub command_selected: usize,
    pub commands_dismissed: bool,
}

impl Composer {
    /// Empty the box. The chat's slash commands stay: they are read once, when its tab is shown.
    pub fn clear(&mut self) { *self = Self { commands: std::mem::take(&mut self.commands), ..Self::default() }; }
    pub fn insert(&mut self, character: char) {
        self.draft.insert(character);
        self.changed();
    }
    pub fn paste(&mut self, text: &str) {
        self.draft.paste(text);
        self.changed();
    }
    pub fn backspace(&mut self) { self.draft.backspace(); self.changed(); }
    pub fn delete(&mut self) { self.draft.delete(); self.changed(); }
    pub fn left(&mut self) { self.draft.left(); }
    pub fn right(&mut self) { self.draft.right(); }
    pub fn edited(&mut self) { self.recall = None; self.commands_dismissed = false; self.files.dismissed = false; self.files.selected = 0; self.command_selected = 0; }
    fn changed(&mut self) { self.edited(); }

    /// The browser helpers use UTF-16 carets; this terminal's String slices remain UTF-8.
    pub fn caret(&self) -> usize { utf16_len(&self.draft.text[..self.draft.cursor.min(self.draft.text.len())]) }
    pub fn set_text(&mut self, text: String) {
        self.draft.cursor = text.len();
        self.draft.text = text;
        self.recall = None;
        self.files = FileChoice::default();
        self.command_selected = 0;
    }

    /// Recall this chat's sent prompts. `None` leaves the arrow to ordinary caret movement or scrolling.
    pub fn history(&mut self, items: &[ChatItem], up: bool) -> bool {
        if self.mention().is_some() && !self.files.dismissed || self.slash_menu(false).is_some_and(|menu| !menu.is_empty()) { return false; }
        let prompts = prompt_history::sent_prompts(items);
        let Some(step) = prompt_history::recall_step(&prompts, self.recall.as_ref(), up, &self.draft.text, self.caret()) else { return false };
        self.recall = step.recall;
        self.draft.cursor = step.text.len();
        self.draft.text = step.text;
        self.files = FileChoice::default();
        self.command_selected = 0;
        true
    }

    pub fn mention(&self) -> Option<assist::Mention> { assist::mention_at(&self.draft.text[..self.draft.cursor.min(self.draft.text.len())]) }
    pub fn set_files(&mut self, value: &Value) {
        self.files.files = value.get("files").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).take(8).map(String::from).collect();
        self.files.selected = 0;
    }
    pub fn set_file_query(&mut self, query: String) {
        if self.files.query.as_deref() == Some(query.as_str()) { return; }
        self.files.query = Some(query);
        self.files.files.clear();
        self.files.selected = 0;
        self.files.dismissed = false;
    }
    pub fn file_menu(&self) -> &[String] { if !self.files.dismissed { &self.files.files } else { &[] } }
    pub fn move_file(&mut self, delta: i32) {
        let length = self.file_menu().len();
        if length > 0 { self.files.selected = (self.files.selected as i32 + delta).rem_euclid(length as i32) as usize; }
    }
    pub fn choose_file(&mut self) -> Option<String> {
        let file = self.file_menu().get(self.files.selected)?.clone();
        let at = self.draft.cursor.min(self.draft.text.len());
        let suffix = self.draft.text[at..].to_owned();
        self.set_text(assist::apply_mention(&self.draft.text[..at], &file));
        self.draft.text.push_str(&suffix);
        Some(file)
    }

    pub fn set_commands(&mut self, harness: Vec<SlashCommand>) {
        self.commands = merge_commands(&harness, None);
        self.command_selected = 0;
        self.commands_dismissed = false;
    }
    fn slash_query(&self) -> Option<&str> {
        let text = self.draft.text.strip_prefix('/')?;
        (!text.chars().any(char::is_whitespace)).then_some(text)
    }
    pub fn slash_menu(&self, allow_dismissed: bool) -> Option<Vec<SlashCommand>> {
        if self.commands_dismissed && !allow_dismissed { return None; }
        let query = self.slash_query()?;
        Some(slash_menu(&self.commands, query).into_iter().take(8).collect())
    }
    pub fn ghost(&self) -> String {
        let Some(menu) = self.slash_menu(false) else { return String::new() };
        assist::ghost_completion(&self.draft.text, menu.get(self.command_selected.min(menu.len().saturating_sub(1))))
    }
    pub fn move_command(&mut self, delta: i32) {
        let Some(menu) = self.slash_menu(false) else { return };
        if !menu.is_empty() { self.command_selected = (self.command_selected as i32 + delta).rem_euclid(menu.len() as i32) as usize; }
    }
    /// Enter submits a complete no-argument command; Tab always completes the selected match.
    pub fn complete_command(&mut self, tab: bool) -> bool {
        let Some(menu) = self.slash_menu(false) else { return false };
        let Some(command) = menu.get(self.command_selected.min(menu.len().saturating_sub(1))).cloned() else { return false };
        if !tab && command.name == self.slash_query().unwrap_or("") && command.hint.is_none() { return false; }
        self.set_text(format!("/{} ", command.name));
        self.commands_dismissed = false;
        true
    }

    /// Shift+Enter adds a line, continuing a Markdown list where its shared rule applies.
    pub fn newline(&mut self) {
        if let Some(next) = list_continue::continue_list(&self.draft.text, self.caret()) {
            self.draft.text = next.text;
            self.draft.cursor = utf16_to_byte(&self.draft.text, next.caret);
        } else {
            self.draft.paste("\n");
        }
        self.changed();
    }
    pub fn indent(&mut self, outdent: bool) -> bool {
        let caret = self.caret();
        let Some(next) = list_continue::indent_list(&self.draft.text, caret, caret, outdent) else { return false };
        self.draft.text = next.text;
        self.draft.cursor = utf16_to_byte(&self.draft.text, next.to);
        self.changed();
        true
    }

    pub fn size(&self, context: Option<&ContextUsage>) -> Option<token_estimate::DraftSize> { token_estimate::draft_size(&self.draft.text, 0.0, context) }
    pub fn size_role(&self, context: Option<&ContextUsage>) -> Role {
        if self.size(context).is_some_and(|size| size.near) { Role::Warn } else { Role::Muted }
    }
}

/// The draft's screen rows as byte ranges. Words wrap whole, a space may hang past the edge, and every
/// byte belongs to one row, so the caret and a click read the same table.
fn layout(text: &str, width: usize) -> Vec<std::ops::Range<usize>> {
    let width = width.max(1);
    let mut rows = Vec::new();
    let (mut start, mut word, mut used, mut used_word) = (0, 0, 0, 0);
    for (at, character) in text.char_indices() {
        if character == '\n' { rows.push(start..at); start = at + 1; word = start; used = 0; used_word = 0; continue; }
        let wide = crate::text::width(character.encode_utf8(&mut [0; 4]));
        if character != ' ' && used + wide > width {
            if word > start { rows.push(start..word); start = word; used -= used_word; } else { rows.push(start..at); start = at; used = 0; }
            word = start; used_word = 0;
        }
        used += wide;
        if character == ' ' { word = at + 1; used_word = used; }
    }
    rows.push(start..text.len());
    rows
}

/// Where the caret is: its row, and its column in cells.
fn caret_at(text: &str, rows: &[std::ops::Range<usize>], cursor: usize, width: usize) -> (usize, usize) {
    let row = rows.iter().rposition(|row| row.start <= cursor).unwrap_or(0);
    (row, crate::text::width(&text[rows[row].start..cursor.clamp(rows[row].start, rows[row].end)]).min(width.saturating_sub(1)))
}

/// How many text rows the draft wants. `Inset` adds the rows around them.
pub fn rows(app: &App, width: usize) -> u16 { layout(&app.composer.draft.text, width).len().min(u16::MAX as usize) as u16 }

/// The input's own rows around the draft: air above it and under it, the settings, and the half row its face ends on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Inset { pub top: u16, pub gap: u16, pub settings: u16, pub foot: u16 }
impl Inset {
    /// Every row an input with room for it has.
    pub const FULL: u16 = 4;
    /// With no room for them all, a longer draft takes the foot, then the air above it, then the air under it.
    pub fn of(height: u16, draft: u16) -> Self {
        let spare = if height >= 6 { Self::FULL } else { height.saturating_sub(draft) };
        Self { foot: u16::from(spare >= 4), top: u16::from(spare >= 3), gap: u16::from(spare >= 2), settings: u16::from(height >= 2) }
    }
    fn rows(self) -> u16 { self.top + self.gap + self.settings + self.foot }
}

/// Harness, model, effort and permissions, each a click on its own chooser; what the draft costs at the right.
fn settings(frame: &mut ratatui::Frame, app: &App, area: ratatui::layout::Rect, ending: Option<&str>) {
    use crate::picker::PickerKind;
    use crate::text::{clip, span, width};
    use ratatui::layout::Rect;
    use ratatui::widgets::Paragraph;
    let value = app.session.as_ref().map(|session| &session.value);
    let config = value.and_then(|value| value.get("config"));
    let field = |name: &str| config.and_then(|config| config.get(name)).and_then(Value::as_str).unwrap_or("");
    let named = |list: &str, key: &str, id: &str, name: &str| config.and_then(|config| config.get(list)).and_then(Value::as_array).into_iter().flatten().find(|entry| entry.get(key).and_then(Value::as_str) == Some(id)).and_then(|entry| entry.get(name)).and_then(Value::as_str).unwrap_or(id).to_owned();
    let context: Option<ContextUsage> = value.and_then(|value| value.get("context").cloned()).and_then(|value| serde_json::from_value(value).ok());
    let voice = crate::voice::status(app);
    let size = app.composer.size(context.as_ref()).map(|size| size.label);
    let (right, role) = match (voice, ending) {
        (Some((words, role)), _) => (words, role),
        (None, Some(words)) => (words.to_owned(), Role::Muted),
        (None, None) => (size.unwrap_or_default(), app.composer.size_role(context.as_ref())),
    };
    let total = area.width as usize;
    let right = clip(&right, total);
    let room = total.saturating_sub(width(&right) + 2);
    let levels = config.and_then(|config| config.get("thinkingLevels")).and_then(Value::as_array).is_some_and(|levels| !levels.is_empty());
    let harness = value.and_then(|value| value.get("harnessId")).and_then(Value::as_str).map(|id| app.harness_name(id)).unwrap_or_default();
    let mut pieces = vec![(harness, None), (named("models", "key", field("model"), "name"), Some(PickerKind::Model)), (if levels { field("thinkingLevel").to_owned() } else { String::new() }, Some(PickerKind::Effort)), (named("permissionModes", "id", field("permissionMode"), "label"), Some(PickerKind::Permission))];
    // A narrow input keeps the model and the permission mode whole longest.
    let wide = |pieces: &[(String, Option<PickerKind>)]| pieces.iter().filter(|(words, _)| !words.is_empty()).map(|(words, _)| width(words) + 3).sum::<usize>().saturating_sub(3);
    if wide(&pieces) > room { pieces[2].0.clear(); }
    if wide(&pieces) > room { pieces[0].0.clear(); }
    if wide(&pieces) > room { let over = wide(&pieces) - room; let keep = width(&pieces[1].0).saturating_sub(over).max(6); pieces[1].0 = clip(&pieces[1].0, keep); }
    let mut x = area.x;
    let end = area.x + room as u16;
    for (at, (words, kind)) in pieces.into_iter().filter(|(words, _)| !words.is_empty()).enumerate() {
        if at > 0 { frame.render_widget(Paragraph::new(crate::view::line(&app.theme, &[span(" · ", Role::Muted)])), Rect::new(x, area.y, 3, 1).intersection(area)); x += 3; }
        if x >= end { break; }
        let rect = Rect::new(x, area.y, (width(&words) as u16).min(end - x), 1);
        // Who answers is the stroke's colour and effort is the reasoning's, so each is found without reading the row.
        let role = match kind { None => Role::Accent, Some(PickerKind::Model) => Role::Text, Some(PickerKind::Effort) => Role::Thinking, _ => Role::Muted };
        frame.render_widget(Paragraph::new(crate::view::line(&app.theme, &[span(&words, role)])), rect);
        if let Some(kind) = kind { app.hits.borrow_mut().push((rect, Action::OpenPicker(kind))); }
        x += rect.width;
    }
    let from = area.right().saturating_sub(width(&right) as u16).max(area.x);
    frame.render_widget(Paragraph::new(crate::view::line(&app.theme, &[span(&right, role)])), Rect::new(from, area.y, area.right() - from, 1));
}

pub fn draw(frame: &mut ratatui::Frame, app: &App, area: ratatui::layout::Rect) { input(frame, app, area, None); }

/// The input: a flat face with one accent stroke, the draft, and its settings on the last row.
/// `ending` replaces the settings row's right-hand words (the start screen's `Enter start`).
pub fn input(frame: &mut ratatui::Frame, app: &App, area: ratatui::layout::Rect, ending: Option<&str>) {
    use crate::text::span;
    use ratatui::layout::Rect;
    use ratatui::widgets::Paragraph;
    if area.is_empty() { return; }
    let normal = app.vim.style == crate::vim::KeybindStyle::Vim && app.vim.normal();
    let focused = app.focus == crate::input::Focus::Composer && !app.find.as_ref().is_some_and(|find| find.editing);
    let typing = focused && !normal;
    let inset = Inset::of(area.height, rows(app, crate::frame::text(area).width as usize));
    let foot = area.bottom() - inset.foot;
    crate::frame::card(frame, &app.theme, area, inset.foot, if typing { ["┃", "╹"] } else { ["│", "╵"] }, if focused { Role::Accent } else { Role::Muted });
    let text = crate::frame::text(area);
    if text.is_empty() { return; }
    let body = Rect { y: area.y + inset.top, height: area.height - inset.rows(), ..text };
    let draft = &app.composer.draft;
    let cursor = draft.cursor.min(draft.text.len());
    let table = layout(&draft.text, body.width as usize);
    let (row, column) = caret_at(&draft.text, &table, cursor, body.width as usize);
    let top = (row + 1).saturating_sub(body.height as usize);
    app.hits.borrow_mut().push((area, Action::Caret(draft.text.len())));
    for (at, range) in table.iter().enumerate().skip(top).take(body.height as usize) {
        let y = body.y + (at - top) as u16;
        let words = &draft.text[range.clone()];
        let mut cells = vec![span(words, Role::Text)];
        if typing && range.end == draft.text.len() && cursor == draft.text.len() { cells.push(span(&app.composer.ghost(), Role::Muted)); }
        frame.render_widget(Paragraph::new(crate::view::line(&app.theme, &cells)), Rect { y, height: 1, ..body });
        // One target per character, so a click lands the caret between the two it was nearest.
        let mut x = body.x;
        for (at, character) in words.char_indices() {
            let wide = crate::text::width(character.encode_utf8(&mut [0; 4])) as u16;
            if x + wide > body.right() { break; }
            if wide > 0 { app.hits.borrow_mut().push((Rect::new(x, y, wide, 1), Action::Caret(range.start + at))); }
            x += wide;
        }
        app.hits.borrow_mut().push((Rect::new(x, y, body.right().saturating_sub(x), 1), Action::Caret(range.end)));
    }
    if draft.text.is_empty() {
        let suggestion = app.suggestion().map(|words| words.split_whitespace().collect::<Vec<_>>().join(" "));
        let harness = app.session.as_ref().and_then(|session| session.value.get("harnessId")).and_then(Value::as_str).map(|id| app.harness_name(id));
        let cells = match (&suggestion, harness) {
            (Some(words), _) => crate::sheet::split(vec![span(words, Role::Muted)], "Tab use it", Role::Accent, body.width as usize),
            (None, None) => vec![span("Start a chat…", Role::Muted)],
            (None, Some(_)) if app.status().working => vec![span("Send a follow-up…", Role::Muted)],
            (None, Some(harness)) => vec![span(&format!("Message {harness}…   / for commands, @ for files"), Role::Muted)],
        };
        frame.render_widget(Paragraph::new(crate::view::line(&app.theme, &cells)), Rect { height: 1, ..body });
    }
    if typing && !app.overlay() { frame.set_cursor_position((body.x + column as u16, body.y + (row - top) as u16)); }
    if inset.settings > 0 { settings(frame, app, Rect { y: foot - 1, height: 1, ..text }, ending); }
    if !app.overlay() { completion(frame, app, area); }
}

/// The files or commands the word at the caret could become, directly above the input.
fn completion(frame: &mut ratatui::Frame, app: &App, area: ratatui::layout::Rect) {
    use crate::sheet::{Item, Place, Row, Sheet};
    let files = app.composer.file_menu();
    let slash = app.composer.slash_menu(false).unwrap_or_default();
    if files.is_empty() && slash.is_empty() { return; }
    let item = |(index, (label, right)): (usize, (String, String))| Row::Item(Item { index, label, right, ..Default::default() });
    let (title, selected, rows): (_, _, Vec<Row>) = if !files.is_empty() {
        ("Project files", app.composer.files.selected, files.iter().map(|file| (file.clone(), String::new())).enumerate().map(item).collect())
    } else {
        ("Commands", app.composer.command_selected.min(slash.len() - 1), slash.iter().map(|command| {
            let name = format!("/{}", command.name);
            let words = command.description.as_deref().unwrap_or("").split_whitespace().collect::<Vec<_>>().join(" ");
            (format!("{name}{}{words}", " ".repeat(14usize.saturating_sub(name.len()).max(2))), command.hint.clone().unwrap_or_default())
        }).enumerate().map(item).collect())
    };
    let most = if frame.area().height <= 24 { 4 } else { 6 };
    let face = crate::frame::face(area);
    crate::sheet::draw(frame, app, &Sheet { title: title.into(), right: "Tab insert   Esc dismiss".into(), rows, selected: Some(selected), ..Default::default() }, Place::Above(face, most));
}

#[cfg(test)]
mod tests {
    use super::*;
    use awui_view::commands::SlashCommand;
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    use ratatui::{Terminal, backend::TestBackend};

    fn fixture() -> (String, std::thread::JoinHandle<()>) {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("local fixture listener");
        let base = format!("http://{}", listener.local_addr().expect("local fixture address"));
        let server = std::thread::spawn(move || {
            for _ in 0..6 {
                let (mut socket, _) = listener.accept().expect("fixture request");
                let mut data = [0_u8; 4096];
                let n = socket.read(&mut data).expect("request bytes");
                let request = String::from_utf8_lossy(&data[..n]);
                let path = request.split_whitespace().nth(1).unwrap_or("");
                if path.starts_with("/api/chats/compose/events") {
                    socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").expect("empty event fixture");
                    continue;
                }
                let body = if path.starts_with("/api/chats/compose/commands") {
                    r#"{"commands":[{"name":"review","description":"Review the work","source":"builtin"}]}"#
                } else if path.starts_with("/api/workspaces/repo/files") {
                    r#"{"files":["src/main.rs","src/composer.rs"]}"#
                } else {
                    r#"{"chatId":"compose","harnessId":"fake","workspace":{"id":"repo","path":"/repo","name":"Repo"},"title":"Composer","status":"idle","config":{},"capabilities":{},"items":[{"kind":"user","id":"u1","text":"old prompt"}],"context":{"tokens":17000,"window":100000,"percent":17}}"#
                };
                socket.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).expect("fixture response");
            }
        });
        (base, server)
    }

    fn screen(terminal: &Terminal<TestBackend>) -> String {
        let buffer = terminal.backend().buffer();
        (0..buffer.area.height).map(|row| (0..buffer.area.width).map(|col| buffer.cell((col, row)).map(|cell| cell.symbol()).unwrap_or(" ")).collect::<String>()).collect::<Vec<_>>().join("\n")
    }

    fn press(app: &mut App, event: &KeyEvent) {
        use crate::input::decide;
        if crate::handle_key(app, event, 20) { return; }
        let decision = decide(app.key_state(), &crate::key_name(event), match event.code { KeyCode::Char(character) => Some(character), _ => None }, event.modifiers.contains(KeyModifiers::CONTROL), app.status().working);
        app.focus = decision.focus;
        app.action(decision.action, 20);
    }

    #[test]
    fn a_suggested_prompt_waits_in_the_empty_box_for_tab_or_escape() {
        let (base, server) = fixture();
        let session = awui_view::session::Session::open(&base, "compose").expect("real local chat snapshot");
        let mut app = crate::app::App::recorded(serde_json::json!({"items":[],"status":"idle"}));
        app.client = awui_client::Client::new(&base).expect("local fixture client");
        app.set_session(session);
        app.focus = crate::input::Focus::Composer;
        let suggest = |app: &mut App, words: &str| app.session.as_mut().expect("a chat").value["suggestion"] = words.into();
        let mut terminal = Terminal::new(TestBackend::new(100, 35)).expect("test terminal");
        let mut shown = |app: &mut App| { terminal.draw(|frame| crate::view::draw(frame, app)).expect("draw"); screen(&terminal) };
        assert!(shown(&mut app).contains("Message fake…"));
        suggest(&mut app, &format!("run the tests {}", "again ".repeat(40)));
        let text = shown(&mut app);
        assert!(text.contains("run the tests") && text.contains("Tab use it"), "a long one is cut, its key is not: {text}");
        assert!(!text.contains("Message fake…"), "{text}");

        suggest(&mut app, "run the tests");
        press(&mut app, &KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert!(shown(&mut app).contains("Message fake…"), "Escape puts it away");
        press(&mut app, &KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE));
        assert!(app.draft().text.is_empty(), "and Tab is Tab again");
        app.focus = crate::input::Focus::Composer;

        suggest(&mut app, "commit this");
        press(&mut app, &KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE));
        assert_eq!((app.draft().text.as_str(), app.draft().cursor), ("commit this", 11), "taken, not sent");
        assert_eq!(app.focus, crate::input::Focus::Composer);
        drop(app);
        drop(server);
    }

    #[test]
    fn rendered_composer_draws_modes_history_mentions_lists_and_draft_size() {
        use awui_view::session::Session;
        let (base, server) = fixture();
        let session = Session::open(&base, "compose").expect("real local chat snapshot");
        let mut app = crate::app::App::recorded(serde_json::json!({"items":[],"status":"idle"}));
        app.client = awui_client::Client::new(&base).expect("local fixture client");
        app.set_session(session);
        let mut terminal = Terminal::new(TestBackend::new(100, 35)).expect("test terminal");
        let draw = |terminal: &mut Terminal<TestBackend>, app: &mut App| { terminal.draw(|frame| crate::view::draw(frame, app)).expect("draw"); };
        app.vim = crate::vim::Vim::new(crate::vim::KeybindStyle::Vim);
        draw(&mut terminal, &mut app);
        assert!(screen(&terminal).contains("NORMAL"), "{}", screen(&terminal));
        press(&mut app, &KeyEvent::new(KeyCode::Char('i'), KeyModifiers::NONE));
        press(&mut app, &KeyEvent::new(KeyCode::Up, KeyModifiers::NONE));
        assert_eq!(app.draft().text, "old prompt");
        press(&mut app, &KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
        assert!(app.draft().text.is_empty());
        press(&mut app, &KeyEvent::new(KeyCode::Char('/'), KeyModifiers::NONE));
        for c in "rev".chars() { press(&mut app, &KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE)); }
        draw(&mut terminal, &mut app);
        let text = screen(&terminal);
        assert!(text.contains("INSERT"), "{text}");
        assert_eq!(app.composer.ghost(), "iew", "commands loaded: {:?}; slash: {:?}", app.composer.commands, app.composer.slash_menu(false));
        assert!(text.contains("/review"), "{text}");
        assert!(!text.contains("-- INSERT --"), "{text}");
        press(&mut app, &KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE));
        assert_eq!(app.draft().text, "/review ");
        press(&mut app, &KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        app.vim.to_normal();
        app.composer.clear();
        press(&mut app, &KeyEvent::new(KeyCode::Char('i'), KeyModifiers::NONE));
        for c in "Read @sr".chars() { press(&mut app, &KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE)); }
        draw(&mut terminal, &mut app);
        assert!(screen(&terminal).contains("src/main.rs"), "{}", screen(&terminal));
        press(&mut app, &KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert_eq!(app.draft().text, "Read @src/main.rs ");
        app.action(crate::input::Action::Paste("\n- One\n1. Two".into()), 20);
        press(&mut app, &KeyEvent::new(KeyCode::Enter, KeyModifiers::SHIFT));
        assert!(app.draft().text.ends_with("2. "));
        app.action(crate::input::Action::Paste("word ".repeat(400)), 20);
        let expected = app.composer.size(None).expect("draft estimate").label;
        draw(&mut terminal, &mut app);
        let text = screen(&terminal);
        assert!(text.contains(&expected), "{text}");
        server.join().expect("local fixture requests");
    }

    fn chat() -> Vec<ChatItem> {
        serde_json::from_value(serde_json::json!([
            {"kind":"user","id":"one","text":"first prompt"},
            {"kind":"assistant","id":"answer","text":"ok"},
            {"kind":"user","id":"two","text":"second prompt"}
        ])).expect("chat")
    }

    #[test]
    fn up_recalls_and_an_edit_ends_the_walk() {
        let mut composer = Composer::default();
        assert!(composer.history(&chat(), true));
        assert_eq!(composer.draft.text, "second prompt");
        assert!(composer.history(&chat(), true));
        assert_eq!(composer.draft.text, "first prompt");
        composer.backspace();
        assert!(composer.recall.is_none());
        assert!(!composer.history(&chat(), true));
        composer.set_text("second prompt".into());
        assert!(!composer.history(&chat(), true));
    }

    #[test]
    fn a_file_choice_replaces_only_the_trailing_mention() {
        let mut composer = Composer::default();
        composer.paste("Read @sr");
        assert_eq!(composer.mention().unwrap().query, "sr");
        composer.files.files = vec!["src/main.rs".into(), "src/lib.rs".into()];
        composer.move_file(1);
        assert_eq!(composer.choose_file().as_deref(), Some("src/lib.rs"));
        assert_eq!(composer.draft.text, "Read @src/lib.rs ");
        assert!(composer.files.files.is_empty());
    }

    #[test]
    fn the_settings_row_names_what_a_prompt_runs_with_and_each_piece_opens_its_chooser() {
        let mut app = crate::shot::app(crate::shot::Scene::Showcase, false).expect("fixture");
        crate::shot::prepare(&mut app, 160, 48).expect("prepare");
        let text = screen(&crate::shot::draw(&mut app, 160, 48).expect("draw"));
        assert!(text.lines().any(|row| row.contains("Echo · high · Build")), "{text}");
        for kind in [crate::picker::PickerKind::Model, crate::picker::PickerKind::Effort, crate::picker::PickerKind::Permission] { assert!(app.hits.borrow().iter().any(|(_, action)| *action == Action::OpenPicker(kind)), "{kind:?}"); }
        let narrow = screen(&crate::shot::draw(&mut app, 36, 24).expect("draw"));
        assert!(narrow.lines().any(|row| row.contains("Echo") && !row.contains("high")), "{narrow}");
    }

    #[test]
    fn the_input_has_air_on_every_side_and_the_footer_keeps_its_edges() {
        let mut app = crate::shot::app(crate::shot::Scene::Showcase, false).expect("fixture");
        app.composer.clear();
        app.focus = crate::input::Focus::Composer;
        crate::shot::prepare(&mut app, 160, 48).expect("prepare");
        let text = screen(&crate::shot::draw(&mut app, 160, 48).expect("draw"));
        let rows = text.lines().map(|row| row.chars().collect::<Vec<_>>()).collect::<Vec<_>>();
        let stroke = rows[42].iter().position(|cell| *cell == '┃').expect("stroke");
        let at = |y: usize| rows[y][stroke..].iter().collect::<String>().trim_end().to_owned();
        assert_eq!(at(41), "", "a row of air above the input");
        assert_eq!(at(42), "┃");
        assert!(at(43).starts_with("┃ Message"), "{text}");
        assert_eq!(at(44), "┃");
        assert!(at(45).starts_with("┃ ") && at(45).contains("Echo"), "{text}");
        assert!(at(46).starts_with("╹▀▀") && !rows[47][stroke].is_whitespace(), "{text}");
        let end = rows[46].iter().rposition(|cell| *cell == '▀').expect("foot");
        assert!(!rows[47][end].is_whitespace() && rows[47][end + 1..].iter().all(|cell| cell.is_whitespace()) && at(47).contains("33% context"), "{text}");
        assert_eq!(Inset::of(3, 2), Inset { settings: 1, ..Default::default() }, "a short input keeps the draft's rows");
        assert_eq!(Inset::of(3, 1), Inset { settings: 1, gap: 1, ..Default::default() });
    }

    #[test]
    fn the_draft_wraps_whole_words_and_the_caret_follows_its_byte() {
        let text = "one two three\n\nabcdefghij x";
        let rows = layout(text, 8);
        assert_eq!(rows.iter().map(|row| &text[row.clone()]).collect::<Vec<_>>(), ["one two ", "three", "", "abcdefgh", "ij x"]);
        assert_eq!(caret_at(text, &rows, 8, 8), (1, 0));
        assert_eq!(caret_at(text, &rows, 7, 8), (0, 7));
        assert_eq!(caret_at(text, &rows, text.len(), 8), (4, 4));
        assert_eq!(layout("", 8), vec![0..0]);
        assert_eq!(caret_at("a\n", &layout("a\n", 8), 2, 8), (1, 0), "a new empty line takes the caret");
    }

    #[test]
    fn slash_matches_show_their_rest_and_complete_on_tab() {
        let mut composer = Composer::default();
        composer.set_commands(vec![SlashCommand::new("review", "Review", "builtin")]);
        composer.paste("sent");
        composer.clear();
        assert_eq!(composer.draft.text, "");
        composer.paste("/rev");
        assert_eq!(composer.ghost(), "iew");
        assert!(composer.complete_command(true));
        assert_eq!(composer.draft.text, "/review ");
        assert!(composer.ghost().is_empty());
    }

    #[test]
    fn multiline_lists_keep_the_caret_valid_even_after_unicode() {
        let mut composer = Composer::default();
        composer.paste("- 😀 first\n  2. next\n  - [x] done");
        // Exercise the current line, rather than only appending at the end.
        composer.newline();
        assert_eq!(composer.draft.text, "- 😀 first\n  2. next\n  - [x] done\n  - [ ] ");
        composer.newline();
        assert_eq!(composer.draft.text, "- 😀 first\n  2. next\n  - [x] done\n");
    }

    #[test]
    fn a_large_draft_reports_its_estimate_and_warning() {
        let mut composer = Composer::default();
        composer.paste(&"word ".repeat(400));
        let usage = ContextUsage { tokens: Some(17_000.0), window: 100_000.0, percent: Some(17.0), categories: None };
        assert_eq!(composer.size(Some(&usage)).unwrap().label, "~500 tokens");
        assert_eq!(token_estimate::draft_row(&composer.size(Some(&usage)).unwrap()), "This message ≈ 500 tokens → context 17% → 18%");
    }
}
