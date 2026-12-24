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
pub enum EditAction { History(bool), Newline, Indent(bool), Move(i32), Complete(bool), Dismiss, ToggleStyle, TakeSuggestion, DeclineSuggestion }

/// The key that takes a suggested prompt, drawn after its words.
const SUGGEST_KEY: &str = "  ⇥ Tab";

/// Which composer key owns this press; the special entries here also appear in `input::bindings` for help.
pub fn edit_action(app: &App, key: &VimKey) -> Option<Action> {
    if key.meta || key.ctrl && !matches!(key.name.as_str(), "j" | "ctrl+j") { return None; }
    if app.folded.as_ref().is_some_and(|folded| !folded.requests.is_empty()) {
        return match key.name.as_str() { "y" | "Y" => Some(Action::Approve), "n" | "N" => Some(Action::Deny), "1" => Some(Action::Approve), "2" => Some(Action::Deny), _ => None };
    }
    let file = !app.composer.file_menu().is_empty();
    let slash = app.composer.slash_menu(false).is_some_and(|menu| !menu.is_empty());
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
    pub fn clear(&mut self) { *self = Self::default(); }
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
/// The desktop's quiet filled pills are one terminal row, with the send cell at its own right edge.
fn chip_row(frame: &mut ratatui::Frame, app: &App, area: ratatui::layout::Rect) {
    use ratatui::{style::Style, widgets::Paragraph};
    let Some(session) = &app.session else { return };
    let value = &session.value;
    let config = value.get("config");
    let field = |name: &str| config.and_then(|config| config.get(name)).and_then(serde_json::Value::as_str).unwrap_or("");
    let model = config.and_then(|config| config.get("models")).and_then(serde_json::Value::as_array).into_iter().flatten().find(|model| model.get("key").and_then(serde_json::Value::as_str) == Some(field("model"))).and_then(|model| model.get("name")).and_then(serde_json::Value::as_str).unwrap_or(field("model"));
    let model = if model.is_empty() { "model" } else { model };
    let mode = config.and_then(|config| config.get("permissionModes")).and_then(serde_json::Value::as_array).into_iter().flatten().find(|mode| mode.get("id").and_then(serde_json::Value::as_str) == Some(field("permissionMode"))).and_then(|mode| mode.get("label")).and_then(serde_json::Value::as_str).unwrap_or(field("permissionMode"));
    let mode = if mode.is_empty() { "mode" } else { mode };
    let levels = config.and_then(|config| config.get("thinkingLevels")).and_then(serde_json::Value::as_array).is_some_and(|levels| !levels.is_empty());
    let level = if levels && !field("thinkingLevel").is_empty() { field("thinkingLevel") } else { "level" };
    let down = crate::icons::CHEVRON_DOWN.of(app.icons);
    let mut chips = vec![format!("{} attach", crate::icons::ATTACH.of(app.icons)), format!(" {} {down}", value.get("harnessId").and_then(serde_json::Value::as_str).unwrap_or("harness")), format!(" {} {model} {down}", crate::icons::MODEL.of(app.icons)), format!(" {level} {down}"), format!(" {mode} {down}")];
    if app.vim.style == crate::vim::KeybindStyle::Vim { chips.push(if app.vim.normal() { " NORMAL ".into() } else { " INSERT ".into() }); }
    let context: Option<ContextUsage> = value.get("context").cloned().and_then(|value| serde_json::from_value(value).ok());
    let context = context_mark(context.as_ref(), app.icons);
    let working = app.status().working;
    let send = if working { " Stop ".to_string() } else { format!(" {} ", crate::icons::SEND.of(app.icons)) };
    let send_width = crate::text::width(&send) as u16;
    let send_x = area.right().saturating_sub(send_width + 1);
    let context = context.trim().to_owned();
    let context_x = send_x.saturating_sub(crate::text::width(&context) as u16 + 2);
    let text = app.theme.text.unwrap_or(ratatui::style::Color::Reset);
    let fill = app.theme.surface_2.unwrap_or(ratatui::style::Color::Reset);
    let mut x = area.x;
    for (index, chip) in chips.into_iter().enumerate() {
        let mut width = crate::text::width(&chip) as u16 + 3;
        if x + width > context_x {
            if index != 5 { continue; }
            width = crate::text::width(chip.trim()) as u16 + 2;
            if x + width > context_x { x = area.x; }
            let chip = chip.trim().to_owned();
            frame.render_widget(Paragraph::new(chip).style(Style::default().fg(text).bg(fill)), ratatui::layout::Rect::new(x, area.y, width, 1));
            continue;
        }
        frame.render_widget(Paragraph::new(format!(" {chip} ")).style(Style::default().fg(text).bg(fill)), ratatui::layout::Rect::new(x, area.y, width - 1, 1));
        x += width;
    }
    frame.render_widget(Paragraph::new(context).style(Style::default().fg(app.theme.muted.or(app.theme.text).unwrap_or(ratatui::style::Color::Reset))), ratatui::layout::Rect::new(context_x, area.y, send_x.saturating_sub(context_x), 1));
    let send_bg = if working { app.theme.danger } else { app.theme.accent }.unwrap_or(fill);
    let send_fg = if working || matches!(app.theme.accent, Some(ratatui::style::Color::Rgb(red,green,blue)) if u16::from(red) + u16::from(green) + u16::from(blue) > 380) { app.theme.background } else { app.theme.text }.unwrap_or(ratatui::style::Color::Reset);
    frame.render_widget(Paragraph::new(send).style(Style::default().fg(send_fg).bg(send_bg).add_modifier(ratatui::style::Modifier::BOLD)), ratatui::layout::Rect::new(send_x, area.y, send_width, 1));
}
fn context_mark(context: Option<&ContextUsage>, set: crate::icons::Set) -> String { context.and_then(|context| context.percent.map(|percent| format!("{} {}%  ", crate::icons::CONTEXT.of(set), awui_view::words::js_round(percent)))).unwrap_or_default() }

/// The prompt box, its completion card, and its chip row. No state changes happen here.
pub fn draw(frame: &mut ratatui::Frame, app: &App, area: ratatui::layout::Rect) {
    use crate::{text::{span, wrap}, view::line};
    use ratatui::widgets::{Block, Padding, Paragraph};
    use ratatui::style::Style;
    let typing = app.focus == crate::input::Focus::Composer && !app.vim.normal();
    let mode = app.vim.style == crate::vim::KeybindStyle::Vim;
    let block_height = 4u16.min(area.height);
    let area = ratatui::layout::Rect { y: area.bottom().saturating_sub(block_height), height: block_height, ..area };
    let edge = if typing { app.theme.accent } else { app.theme.hairline };
    let block = Block::bordered().border_type(ratatui::widgets::BorderType::Rounded).border_style(Style::default().fg(edge.unwrap_or(ratatui::style::Color::Reset))).style(Style::default().bg(app.theme.surface.unwrap_or(ratatui::style::Color::Reset)));
    let inner = block.inner(area);
    frame.render_widget(block, area);
    let before = &app.composer.draft.text[..app.composer.draft.cursor.min(app.composer.draft.text.len())];
    let after = &app.composer.draft.text[app.composer.draft.cursor.min(app.composer.draft.text.len())..];
    let ghost = app.composer.ghost();
    let mut cells = Vec::new();
    // The box shows one row of text, so a long suggestion is cut and the key that takes it never is.
    let suggestion = app.suggestion().map(|words| clip_to_width(&words.split_whitespace().collect::<Vec<_>>().join(" "), (inner.width as usize).saturating_sub(2 + SUGGEST_KEY.chars().count())));
    if let Some(words) = &suggestion {
        cells.push(span(words, Role::Muted));
        cells.push(span(SUGGEST_KEY, Role::Accent));
    } else if app.composer.draft.text.is_empty() { cells.push(span("Message the agent...", Role::Muted)); }
    cells.push(span(before, Role::Text));
    if typing { cells.push(span(&ghost, Role::Muted)); }
    cells.push(span(after, Role::Text));
    let rows = wrap(&cells, inner.width.saturating_sub(2) as usize).into_iter().map(|cells| line(&app.theme, &cells)).collect::<Vec<_>>();
    frame.render_widget(Paragraph::new(rows).block(Block::default().padding(Padding::horizontal(1))), inner);
    if typing {
        let before_rows = wrap(&[span(before, Role::Text)], inner.width.saturating_sub(2) as usize);
        let cursor_row = before_rows.len().saturating_sub(1).min(inner.height.saturating_sub(1) as usize) as u16;
        let last = before_rows.last().map(|row| row.iter().map(|cell| crate::text::width(&cell.text)).sum::<usize>()).unwrap_or(0);
        let x = last.min(inner.width.saturating_sub(3) as usize) as u16;
        frame.set_cursor_position((inner.x + 1 + x, inner.y + cursor_row));
    }
    let context: Option<ContextUsage> = app.session.as_ref().and_then(|session| session.value.get("context").cloned()).and_then(|value| serde_json::from_value(value).ok());
    let sizing = app.composer.size(context.as_ref()).map(|size| size.label).unwrap_or_default();
    let hint = if mode && app.vim.normal() { crate::vim::VIM_HELP.into() } else { sizing };
    let voice = crate::voice::status(app);
    let words = clip_to_width(voice.as_ref().map_or(&hint, |(words, _)| words), inner.width.saturating_sub(2) as usize);
    let chips = ratatui::layout::Rect { x: area.x + 1, width: area.width.saturating_sub(2), y: area.y + area.height.saturating_sub(2), height: 1, ..area };
    chip_row(frame, app, chips);
    // Draft estimates and navigation hints belong beside the input, not on the border-mounted mode.
    if !words.is_empty() { frame.render_widget(Paragraph::new(line(&app.theme, &[span(&words, voice.map_or_else(|| app.composer.size_role(context.as_ref()), |(_, role)| role))])), ratatui::layout::Rect { y: chips.y.saturating_sub(1), height: 1, ..inner }); }
    completion(frame, app, area);
}

fn completion(frame: &mut ratatui::Frame, app: &App, composer_area: ratatui::layout::Rect) {
    use crate::{text::{clip, span, style}, view::line};
    use ratatui::layout::Rect;
    use ratatui::widgets::{Block, Clear, Padding, Paragraph};
    let files = app.composer.file_menu();
    let slash = app.composer.slash_menu(false).unwrap_or_default();
    if files.is_empty() && slash.is_empty() { return; }
    let block = Block::bordered().border_type(ratatui::widgets::BorderType::Rounded).title(if files.is_empty() { "Commands · Tab complete · Esc close" } else { "Project files · ↑/↓ choose · Tab or Enter insert" }).border_style(style(&app.theme, Role::Muted, false));
    let height = (files.len().max(slash.len()) as u16 + 3).min(app.viewport.1.saturating_sub(1)).max(3);
    let area = Rect { x: composer_area.x, y: composer_area.y.saturating_sub(height), width: composer_area.width, height };
    let inner = block.inner(area);
    frame.render_widget(Clear, area);
    frame.render_widget(block, area);
    let mut rows = Vec::new();
    if !files.is_empty() {
        for (index, file) in files.iter().enumerate() {
            let selected = index == app.composer.files.selected;
            let folder = file.rfind('/').map(|at| &file[..at + 1]).unwrap_or("");
            let name = &file[folder.len()..];
            rows.push(line(&app.theme, &[span(if selected { "› " } else { "  " }, if selected { Role::Accent } else { Role::Muted }), span("@", Role::Muted), span(folder, Role::Muted), span(name, if selected { Role::Accent } else { Role::Text })]));
        }
    } else {
        for (index, command) in slash.iter().enumerate() {
            let selected = index == app.composer.command_selected;
            let name = format!("/{}", command.name);
            let detail = command.description.as_deref().unwrap_or("");
            let hint = command.hint.as_deref().unwrap_or("");
            let text = format!("{} {name: <18} {hint} {detail}", if selected { "›" } else { " " });
            rows.push(line(&app.theme, &[span(&clip(&text, inner.width.saturating_sub(2) as usize), if selected { Role::Accent } else { Role::Text })]));
        }
    }
    frame.render_widget(Paragraph::new(rows).block(Block::default().padding(Padding::horizontal(1))), inner);
}

fn clip_to_width(text: &str, width: usize) -> String { crate::text::clip(text, width) }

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
        assert!(shown(&mut app).contains("Message the agent..."));
        suggest(&mut app, &format!("run the tests {}", "again ".repeat(40)));
        let text = shown(&mut app);
        assert!(text.contains("run the tests") && text.contains("⇥ Tab"), "a long one is cut, its key is not: {text}");
        assert!(!text.contains("Message the agent..."), "{text}");

        suggest(&mut app, "run the tests");
        press(&mut app, &KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert!(shown(&mut app).contains("Message the agent..."), "Escape puts it away");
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
    fn desktop_composer_draws_chips_context_and_send_inside_a_compact_card() {
        let mut app = crate::shot::app(crate::shot::Scene::Showcase, false).expect("fixture");
        crate::shot::prepare(&mut app, 160, 48).expect("prepare");
        let terminal = crate::shot::draw(&mut app, 160, 48).expect("draw");
        let text = screen(&terminal);
        let chips = text.lines().find(|row| row.contains("attach")).expect("chip row");
        assert!(chips.contains("fake") && chips.contains("Echo") && chips.contains("high") && chips.contains("Build"), "{chips}");
        let down = crate::icons::CHEVRON_DOWN.of(app.icons);
        assert!(chips.contains(down), "chevron {down} in {chips}");
        let ring = crate::icons::CONTEXT.of(app.icons);
        let arrow = crate::icons::SEND.of(app.icons);
        assert!(chips.contains(ring) && chips.contains("33%"), "{chips}");
        let composer_y = text.lines().position(|row| row.contains("attach")).expect("chips row") as u16;
        let row = chips;
        assert!(row.contains(ring) && row.contains("33%") && row.contains("Build"), "{text}");
        let (x, y) = (composer_y..terminal.backend().buffer().area.height).flat_map(|y| (0..terminal.backend().buffer().area.width).map(move |x| (x, y))).find(|&(x, y)| terminal.backend().buffer().cell((x, y)).is_some_and(|cell| cell.symbol() == arrow.to_string())).expect("send arrow cell");
        let cell = terminal.backend().buffer().cell((x, y)).expect("send cell");
        assert_eq!(cell.style().bg, app.theme.accent);
        assert_eq!(cell.symbol(), crate::icons::SEND.of(app.icons).to_string());
        assert!(!text.contains("Message the agent…"), "the browser placeholder uses three dots");
        app.session.as_mut().expect("session").value["status"] = serde_json::json!("running");
        app.session.as_mut().expect("session").value["items"] = serde_json::json!([{"kind":"user","id":"u","text":"working"}]);
        app.recompute(true);
        let terminal = crate::shot::draw(&mut app, 160, 48).expect("running frame");
        assert!(screen(&terminal).contains("Stop"), "{}", screen(&terminal));
    }

    #[test]
    fn slash_matches_show_their_rest_and_complete_on_tab() {
        let mut composer = Composer::default();
        composer.set_commands(vec![SlashCommand::new("review", "Review", "builtin")]);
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
