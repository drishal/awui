//! The drawing half of the terminal client: rectangles and styled rows only.
//! Keyboard and server decisions live in `app`, `input` and `transcript`, not here.
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Padding, Paragraph, Wrap};
use crate::app::App;

use crate::text::{Cell, bold, clip, span, style, width as text_width};
use crate::theme::{Role, Theme};
use crate::transcript::request_rows;

pub use crate::sidebar::mouse_row;
#[derive(Clone, Copy)]
pub struct Areas { pub sidebar: Rect, pub chat: Rect, pub dock: Rect, pub composer: Rect }
impl Areas {
    pub fn content(self, chat_width: awui_view::chat_width::ChatWidth) -> Rect {
        // The header takes the chat's first three rows. A shorter chat has no content rows left;
        // keep the empty rectangle inside the chat instead of starting it below the screen.
        let top = self.chat.y.saturating_add(3).min(self.chat.bottom());
        crate::frame::content_wide(Rect::new(self.chat.x, top, self.chat.width, self.chat.bottom().saturating_sub(top)), chat_width)
    }
    pub fn sidebar_overlay(self, width: u16) -> bool { width < 110 }
}

#[allow(dead_code)]
fn current_workview(app: &App) -> Option<crate::app::WorkView> {
    match &app.work_pane {
        Some(crate::app::WorkPane::Review(_)) => Some(crate::review::view(app)),
        Some(crate::app::WorkPane::Git(_)) => Some(crate::git_pane::view(app)),
        Some(crate::app::WorkPane::Github(_)) => Some(crate::github_pane::view(app)),
        Some(crate::app::WorkPane::Info(state)) => Some(crate::workview::info::view(state, app)),
        Some(crate::app::WorkPane::Active(state)) => Some(crate::workview::active::view(state, app)),
        Some(crate::app::WorkPane::Terminal(state)) => Some(crate::workview::terminal::view(state, app)),
        Some(crate::app::WorkPane::Files(state)) => Some(crate::workview::files::view(state, app)),
        Some(crate::app::WorkPane::Request(state)) => Some(crate::app::WorkView {
            title: state.title.clone(), footer: state.footer.clone(),
            rows: state.rows.iter().map(|row| {
                let role = match row.tone {
                    crate::request_pane::Tone::Normal => Role::Text,
                    crate::request_pane::Tone::Muted => Role::Muted,
                    crate::request_pane::Tone::Heading => Role::Accent,
                    crate::request_pane::Tone::Good => Role::Ok,
                    crate::request_pane::Tone::Bad => Role::Danger,
                };
                crate::view::line(&app.theme, &[span(&row.text, role)])
            }).collect(),
        }),
        Some(crate::app::WorkPane::Answer(state)) => Some(crate::request_answer::view(state, app)),
        None => None,
    }
}

pub fn areas(width: u16, height: u16) -> Areas { areas_for(width, height, true, false, 0) }

pub fn areas_for(width: u16, height: u16, show_sidebar: bool, _show_tabs: bool, dock_height: u16) -> Areas {
    let side = crate::frame::sidebar(Rect::new(0, 0, width, height), show_sidebar);
    let chat_x = if width < 110 { 0 } else { side.width };
    let chat_width = width.saturating_sub(chat_x);
    // The chat, dock, and composer share the actual screen, with no invented footer stretch.
    let composer_height = 4u16.min(height);
    let chat_height = height.saturating_sub(composer_height + dock_height);
    let rows = Layout::vertical([Constraint::Length(chat_height), Constraint::Length(dock_height), Constraint::Length(composer_height)]);
    let chat_rows = rows.split(Rect::new(chat_x, 0, chat_width, height));
    Areas { sidebar: side, chat: chat_rows[0], dock: chat_rows[1], composer: chat_rows[2] }
}
/// Reveal a narrow-screen navigator without changing the existing sidebar toggle keys.
pub fn open_navigator(app: &mut App, areas: Areas) { if areas.chat.x == 0 && !app.sidebar_visible { app.sidebar_visible = true; } }


pub fn draw(frame: &mut Frame, app: &mut App) {
    // Small screens start with content available; C-x b opens the navigator as an overlay.
    let dock_cards = crate::dock::cards(app, crate::app::now_ms().max(0) as f64);
    let areas = areas_for(frame.area().width, frame.area().height, app.sidebar_visible, !app.tabs.tabs.is_empty(), crate::dock::height_for(&dock_cards, app.dock_git().is_some(), frame.area().height));
    if app.pane.is_some() {
        crate::panes::draw(frame, app, areas.chat);
        palette_popup(frame, app, areas);
        picker(frame, app, areas);
        crate::handoff::draw(frame, app, areas);
        leader_popup(frame, app, areas);
        help(frame, app, areas);
        if !app.notice.is_empty() { frame.render_widget(Paragraph::new(clip(&app.notice, areas.chat.width.saturating_sub(2) as usize)).style(style(&app.theme, crate::theme::Role::Warn, false)), Rect::new(areas.chat.x + 1, areas.composer.y.saturating_sub(1), areas.chat.width.saturating_sub(2), 1)); }
        return;
    }
    crate::frame::fill(frame, frame.area(), app.theme.background);
    if app.sidebar_visible && frame.area().width < 110 { crate::frame::overlay(frame, areas.sidebar, app.theme.surface); }
    if app.sidebar_visible { crate::sidebar::draw(frame, app, areas.sidebar, crate::app::now_ms()); }
    let inner = areas.content(app.chat_width.unwrap_or(awui_view::chat_width::ChatWidth::Comfortable));
    app.viewport = (inner.width.saturating_sub(2) as usize, inner.height, areas.sidebar.height.saturating_sub(8));
    app.ensure_process_visible();
    crate::header::draw(frame, app, Rect::new(areas.chat.x, areas.chat.y, areas.chat.width, 3));
    let lines = app.transcript(inner.width.saturating_sub(2) as usize);
    let scroll = app.visible_scroll(inner.height as usize, inner.width.saturating_sub(2) as usize);
    let minimap = crate::minimap::draw(app, &lines, inner, scroll);
    app.link_cells.clear();
    let windows = lines.iter().enumerate().skip(scroll as usize).take(inner.height as usize).collect::<Vec<_>>();
    for (at, visible) in &windows {
        let mut x = inner.x + 1;
        for cell in &visible.cells {
            let width = text_width(&cell.text) as u16;
            if let Some(target) = &cell.link {
                app.link_cells.push(crate::links::Hot { y: inner.y + *at as u16, left: x, right: x.saturating_add(width), target: target.clone() });
            }
            x = x.saturating_add(width);
        }
    }
    frame.render_widget(Paragraph::new(lines.iter().map(|visible| line(&app.theme, &visible.cells)).collect::<Vec<_>>()).scroll((scroll, 0)).block(Block::default().padding(Padding::new(0, 1, 0, 0))), inner);
    for (at, visible) in windows {
        let Some(mut item) = visible.image.as_ref().filter(|item| item.height > 0) else { continue };
        if at.saturating_add(item.height as usize) > inner.height as usize { continue; }
        let area = Rect::new(inner.x + 1 + item.x, inner.y + at as u16, item.width.min(inner.width.saturating_sub(item.x + 1)), item.height);
        app.images.draw(&mut item, area, frame);
    }
    request(frame, app, areas);
    frame.render_widget(Paragraph::new(minimap), Rect { x: inner.right().saturating_sub(1), y: inner.y, width: 1, height: inner.height });
    palette_popup(frame, app, areas);
    picker(frame, app, areas);
    crate::handoff::draw(frame, app, areas);
    find_popup(frame, app, areas);
    leader_popup(frame, app, areas);
    if app.work_pane.is_some() {
        // The terminal is a fixed grid: fit the PTY and the emulator to the pane's inner cells
        // before drawing, never wrapping its rows like prose.
        match app.work_pane.take() {
            Some(crate::app::WorkPane::Terminal(mut state)) => {
                let inner = Rect { x: areas.chat.x + 1, y: areas.chat.y + 1, width: areas.chat.width.saturating_sub(2), height: areas.chat.height.saturating_sub(2) };
                state.fit(inner.width, inner.height.saturating_sub(1));
                app.work_pane = Some(crate::app::WorkPane::Terminal(state));
            }
            other => app.work_pane = other,
        }
        let Some(view) = current_workview(app) else { return };
        let block = pane(&view.title, &app.theme, true);
        let inner = block.inner(areas.chat);
        crate::frame::overlay(frame, areas.chat, app.theme.background);
        frame.render_widget(block, areas.chat);
        let body = if matches!(app.work_pane, Some(crate::app::WorkPane::Terminal(_))) {
            Paragraph::new(view.rows)
        } else {
            Paragraph::new(view.rows).wrap(Wrap { trim: true })
        };
        let body_area = Rect { x: inner.x, y: inner.y, width: inner.width, height: inner.height.saturating_sub(1) };
        frame.render_widget(body, body_area);
        // A terminal's cursor is the host terminal's block at the program's cell, so the rows stay
        // exactly the screen's text and a shell prompt's cursor still shows after its last word.
        if let Some(crate::app::WorkPane::Terminal(state)) = &app.work_pane {
            if let Some((col, row)) = state.cursor_cell() {
                if col < body_area.width && row < body_area.height {
                    frame.set_cursor_position((body_area.x + col, body_area.y + row));
                }
            }
        }
        frame.render_widget(Paragraph::new(clip(&view.footer, inner.width.saturating_sub(1) as usize)).style(style(&app.theme, Role::Muted, false)), Rect { x: inner.x, y: inner.bottom().saturating_sub(1), width: inner.width, height: 1 });
        help(frame, app, areas);
        return;
    }
    crate::dock::draw(frame, app, &dock_cards, crate::frame::content_wide(areas.dock, app.chat_width.unwrap_or(awui_view::chat_width::ChatWidth::Comfortable)));
    composer(frame, app, areas.composer);
    help(frame, app, areas);
    if !app.notice.is_empty() {
        let note = clip(&app.notice, areas.chat.width.saturating_sub(2) as usize);
        frame.render_widget(Paragraph::new(Line::from(Span::styled(note, style(&app.theme, Role::Warn, false)))), Rect::new(areas.chat.x + 1, areas.composer.y.saturating_sub(1), areas.chat.width.saturating_sub(2), 1));
    }
}


fn request(frame: &mut Frame, app: &App, areas: Areas) {
    let Some(request) = app.folded.as_ref().and_then(|folded| folded.requests.first()) else { return };
    let rows = request_rows(request, areas.chat.width.saturating_sub(4) as usize);
    let height = (rows.len() as u16 + 2).min(areas.chat.height.saturating_sub(1)).max(3);
    let area = Rect::new(areas.chat.x + 1, areas.chat.y + areas.chat.height.saturating_sub(height + 1), areas.chat.width.saturating_sub(2), height);
    frame.render_widget(Block::default().style(Style::default().bg(app.theme.surface.unwrap_or(ratatui::style::Color::Reset))), area);
    let mut block = crate::header::surface(&app.theme, true).title("Request · answer");
    if let Some(color) = app.theme.warn { block = block.border_style(Style::default().fg(color)); }
    frame.render_widget(Paragraph::new(rows.into_iter().map(|cells| line(&app.theme, &cells)).collect::<Vec<_>>()).block(block).wrap(Wrap { trim: false }), area);
}

fn composer(frame: &mut Frame, app: &App, area: Rect) {
    let area = crate::frame::content_wide(area, app.chat_width.unwrap_or(awui_view::chat_width::ChatWidth::Comfortable));
    crate::frame::card(frame, area, app.theme.surface, app.theme.hairline, app.focus == crate::input::Focus::Composer);
    crate::composer::draw(frame, app, area);
}

fn picker(frame: &mut Frame, app: &App, areas: Areas) {
    let Some(picker) = &app.picker else { return };
    let available = Rect { x: areas.chat.x, y: areas.chat.y + 1, width: areas.chat.width, height: areas.chat.height.saturating_sub(1) };
    let width = (available.width * 4 / 5).min(64).min(available.width);
    let body_height = picker.choices.len().min(10) as u16 + 1;
    let height = (body_height + 2).min(available.height);
    // The popup clears the transcript but leaves the active chat and composer visible.
    let area = Rect { x: available.x + available.width.saturating_sub(width) / 2, y: available.y + available.height.saturating_sub(height) / 2, width, height };
    let block = pane(picker.kind.title(), &app.theme, true);
    let inner = block.inner(area);
    frame.render_widget(block, area);
    let (visible, start) = picker.page(inner.height.saturating_sub(1) as usize);
    let mut rows = Vec::new();
    for (index, choice) in picker.choices[visible].iter().enumerate() {
        let selected = start + index == picker.selected;
        let marker = if selected { "› " } else { "  " };
        let detail = if choice.detail.is_empty() { String::new() } else { format!(" · {}", choice.detail) };
        let label = clip(&format!("{marker}{}{detail}", choice.label), inner.width.saturating_sub(2) as usize);
        let mut row = line(&app.theme, &[span(&label, if selected { Role::Accent } else { Role::Text })]);
        if selected { row = row.style(Style::default().add_modifier(ratatui::style::Modifier::BOLD)); }
        rows.push(row);
    }
    frame.render_widget(Paragraph::new(rows).block(Block::default().padding(Padding::horizontal(1))), inner);
    let footer = format!(" {}/{} · ↑/↓ choose · Enter apply · Esc close ", picker.selected.saturating_add(1), picker.choices.len());
    frame.render_widget(Paragraph::new(line(&app.theme, &[span(&footer, Role::Muted)])), Rect { y: area.y + area.height.saturating_sub(1), ..inner });
}

fn palette_popup(frame: &mut Frame, app: &App, areas: Areas) {
    let Some(palette) = &app.palette else { return };
    let available = Rect { x: areas.chat.x, y: areas.chat.y, width: areas.chat.width, height: areas.chat.height };
    let width = (available.width * 4 / 5).min(70).min(available.width);
    let height = (palette.matches().len().min(9) as u16 + 5).min(available.height);
    let area = Rect { x: available.x + available.width.saturating_sub(width) / 2, y: available.y + 1, width, height };
    let inner = Rect { x: area.x + 1, y: area.y + 1, width: area.width.saturating_sub(2), height: area.height.saturating_sub(2) };
    let block = pane(&palette.title, &app.theme, true);
    frame.render_widget(block, area);
    let mut lines = vec![Line::from(vec![Span::styled("> ", style(&app.theme, Role::Accent, true)), Span::styled(palette.query.clone(), style(&app.theme, Role::Text, false))])];
    let (visible, _) = palette.page(inner.height.saturating_sub(3) as usize);
    let mut section = "";
    for index in visible {
        let Some(entry) = palette.matches().get(index) else { continue };
        if entry.item.section != section { section = &entry.item.section; lines.push(Line::from(Span::styled(section, style(&app.theme, Role::Muted, true)))); }
        let selected = index == palette.selected;
        let hint = match (&entry.item.hint, &entry.disabled) { (Some(hint), _) => format!(" · {hint}"), (None, Some(reason)) => format!(" · {reason}"), _ => String::new() };
        let row = format!("{}{}{}", if selected { "› " } else { "  " }, entry.item.label, hint);
        lines.push(line(&app.theme, &[span(&clip(&row, inner.width.saturating_sub(2) as usize), if selected { Role::Accent } else { Role::Text })]));
    }
    if palette.matches().is_empty() { lines.push(line(&app.theme, &[span("No matches", Role::Muted)])); }
    lines.push(line(&app.theme, &[span("Enter run · Esc close", Role::Muted)]));
    frame.render_widget(Paragraph::new(lines).block(Block::default().padding(Padding::horizontal(1))), inner);
}

fn find_popup(frame: &mut Frame, app: &App, areas: Areas) {
    let Some(find) = &app.find else { return };
    if !find.editing { return; }
    let available = Rect { x: areas.chat.x, y: areas.chat.y, width: areas.chat.width, height: areas.chat.height };
    let width = (available.width * 4 / 5).min(64).min(available.width);
    let height = (find.matches.len().min(8) as u16 + 5).min(available.height);
    let area = Rect { x: available.x + available.width.saturating_sub(width) / 2, y: available.y + 1, width, height };
    let inner = Rect { x: area.x + 1, y: area.y + 1, width: area.width.saturating_sub(2), height: area.height.saturating_sub(2) };
    frame.render_widget(pane("Find in chat", &app.theme, true), area);
    let mut lines = vec![line(&app.theme, &[span(&format!("{} {}", crate::icons::SEARCH.of(app.icons), find.query), Role::Accent)]), line(&app.theme, &[span(&format!("{} matches", find.matches.len()), Role::Muted)])];
    let (range, _) = find.page(inner.height.saturating_sub(3) as usize);
    for index in range {
        let Some(found) = find.matches.get(index) else { continue };
        let selected = index == find.selected;
        let marker = if selected { "› " } else { "  " };
        let work = if found.in_work { " · in the work" } else { "" };
        lines.push(line(&app.theme, &[span(&marker, Role::Accent), bold(&format!("turn {}", found.index + 1), if selected { Role::Accent } else { Role::Text }), span(&format!(" · {}×{work}", found.count), Role::Muted)]));
        lines.push(line(&app.theme, &[span(&clip(&format!("  {}", found.snippet), inner.width.saturating_sub(2) as usize), Role::Muted)]));
    }
    if find.matches.is_empty() && !find.query.is_empty() { lines.push(line(&app.theme, &[span("No results", Role::Muted)])); }
    lines.push(line(&app.theme, &[span("↑/↓ select · Enter land · Esc done", Role::Muted)]));
    frame.render_widget(Paragraph::new(lines).block(Block::default().padding(Padding::horizontal(1))), inner);
}

fn leader_popup(frame: &mut Frame, app: &App, areas: Areas) {
    if !app.leader { return; }
    let width = areas.chat.width.saturating_sub(4).min(74);
    let rows = crate::palette::LEADER_KEYS.len().div_ceil(3) as u16;
    let height = (rows + 4).min(areas.chat.height);
    let area = Rect { x: areas.chat.x + areas.chat.width.saturating_sub(width) / 2, y: areas.chat.y + areas.chat.height.saturating_sub(height) / 2, width, height };
    let inner = Rect { x: area.x + 1, y: area.y + 1, width: area.width.saturating_sub(2), height: area.height.saturating_sub(2) };
    frame.render_widget(pane("C-x · which key · Esc cancel", &app.theme, true), area);
    let columns = 3usize;
    let cell = inner.width as usize / columns;
    let mut lines = Vec::new();
    for row in 0..rows as usize {
        let mut cells = Vec::new();
        for column in 0..columns {
            let index = column * rows as usize + row;
            if let Some((key, label)) = crate::palette::LEADER_KEYS.get(index) { cells.push(span(&format!("{key} {:width$}", label.trim_start_matches('+'), width = cell.saturating_sub(5)), Role::Text)); }
        }
        lines.push(line(&app.theme, &cells));
    }
    frame.render_widget(Paragraph::new(lines).block(Block::default().padding(Padding::horizontal(1))), inner);
}

fn help(frame: &mut Frame, app: &App, areas: Areas) {
    if !app.show_help { return }
    let rows = crate::input::bindings();
    let width = areas.chat.width.saturating_sub(6).min(74);
    let height = (rows.len() as u16 + 3).min(areas.chat.height.saturating_sub(1));
    let area = Rect { x: areas.chat.x + areas.chat.width.saturating_sub(width) / 2, y: areas.chat.y + areas.chat.height.saturating_sub(height) / 2, width, height };
    let block = pane("Help · every key · ? or Esc to close", &app.theme, true);
    let inner = block.inner(area);
    frame.render_widget(block, area);
    let longest = rows.iter().map(|binding| text_width(crate::input::display_key(binding.key))).max().unwrap_or(0);
    let lines = rows.into_iter().skip((app.help_scroll.min((crate::input::bindings().len().saturating_sub(inner.height as usize)) as u16)) as usize).map(|binding| {
        let key = format!("{:<width$}", crate::input::display_key(binding.key), width = longest);
        let description = clip(binding.help, inner.width.saturating_sub(longest as u16 + 7) as usize);
        line(&app.theme, &[bold(&key, Role::Accent), span(&format!("  {description}"), Role::Text)])
    }).collect::<Vec<_>>();
    frame.render_widget(Paragraph::new(lines).block(Block::default().padding(Padding::horizontal(1))), inner);
    frame.render_widget(Paragraph::new("? / Esc close"), Rect { y: area.y + area.height.saturating_sub(1), ..inner });
}
fn pane<'a>(title: &'a str, theme: &Theme, focused: bool) -> Block<'a> {
    crate::header::surface(theme, focused).title(title)
}

pub fn line(theme: &Theme, cells: &[Cell]) -> Line<'static> {
    let card = cells.iter().any(|cell| matches!(cell.role, Role::SurfaceText | Role::SurfaceMuted | Role::SurfaceBorder));
    let code = |role| matches!(role, Role::CodeComment | Role::CodeString | Role::CodeNumber | Role::CodeKeyword | Role::CodeType | Role::CodePlain);
    Line::from(cells.iter().map(|cell| {
        let mut style = style(theme, cell.role, cell.bold);
        if cell.link.is_some() { style = style.add_modifier(ratatui::style::Modifier::UNDERLINED); }
        // atui marks failures by shape as well as colour, including the call's reason and run outcome.
        if cell.role == Role::Danger { style = style.add_modifier(ratatui::style::Modifier::UNDERLINED); }
        if card {
            if theme.background_for(cell.role).is_some() || cell.text.chars().all(char::is_whitespace) { style = style.bg(theme.surface.unwrap_or(ratatui::style::Color::Reset)); }
            // A bubble can start after ordinary page cells; only its Surface-owned cells inherit the face.
            if !(matches!(cell.role, Role::Text | Role::Muted) && cell.text.chars().all(char::is_whitespace)) { style = style.bg(theme.surface.unwrap_or(ratatui::style::Color::Reset)); }
        } else if code(cell.role) {
            if let Some(surface) = theme.surface.filter(|_| cell.role != Role::CodePlain || !cell.text.chars().all(char::is_whitespace)) { style = style.bg(surface); }
        }
        Span::styled(cell.text.clone(), style)
    }).collect::<Vec<_>>())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::{Terminal, backend::TestBackend};

    fn screen(terminal: &Terminal<TestBackend>) -> String {
        let buffer = terminal.backend().buffer();
        (0..buffer.area.height).map(|row| (0..buffer.area.width).map(|col| buffer.cell((col, row)).map(|cell| cell.symbol()).unwrap_or(" ")).collect::<String>()).collect::<Vec<_>>().join("\n")
    }

    #[test]
    fn fenced_code_uses_the_server_surface_not_an_invented_colour() {
        let theme = Theme::from_server_at(Some(&awui_client::ServerTheme { vars: [("--surface".into(), "#010203".into()), ("--link".into(), "#abcdef".into())].into(), ..Default::default() }), crate::theme::Depth::Truecolor);
        let rows = line(&theme, &[crate::text::code("let x = 1;", Role::CodeKeyword)]);
        assert_eq!(rows.spans[0].style.bg, Some(ratatui::style::Color::Rgb(1, 2, 3)));
        assert_eq!(theme.colour(Role::Link), Some(ratatui::style::Color::Rgb(0xab, 0xcd, 0xef)));
        let rows = line(&Theme::default(), &[crate::text::code("plain", Role::CodePlain)]);
        assert_eq!(rows.spans[0].style.bg, None);
    }

    #[test]
    fn markdown_changes_word_diffs_and_the_gutter_are_drawn_in_real_cells() {
        let value = serde_json::json!({
            "title":"Rich answer", "status":"idle", "items":[
                {"kind":"user", "id":"u", "text":"show rich output", "at":1},
                {"kind":"assistant", "id":"a", "text":"## Done\n\n- [x] Test\n\nUse `cargo test`.\n\n```rust\nlet answer = 42;\n```\n"},
                {"kind":"tool", "id":"edit", "name":"edit", "category":"edit", "args":"{\"path\":\"src/main.rs\"}", "status":"done", "paths":["src/main.rs"],
                 "diff":{"added":1,"removed":1,"lines":[{"kind":"del","line":1,"text":"let answer = 1;"},{"kind":"add","line":1,"text":"let answer = 2;"}]}}
            ]
        });
        let mut app = App::recorded(value);
        let process = app.latest_process().expect("edit process");
        app.open.insert(process);
        let mut terminal = Terminal::new(TestBackend::new(100, 50)).expect("test terminal");
        terminal.draw(|frame| draw(frame, &mut app)).expect("draw rich answer");
        assert!(screen(&terminal).contains("Done"));
        assert!(screen(&terminal).contains("☑ Test"));
        assert!(screen(&terminal).contains("let answer = 42;"));
        assert!(screen(&terminal).contains("│"));
        app.viewport = (80, 12, 20);
        crate::minimap::jump(&mut app, ratatui::layout::Rect::new(0, 0, 82, 12), 10);
        assert!(!app.follow);
        terminal.draw(|frame| draw(frame, &mut app)).expect("diff only redraw");
        assert!(screen(&terminal).contains("Done"));
    }

    #[test]
    fn desktop_cards_keep_their_edges_ink_and_answer_alignment() {
        let mut app = crate::shot::app(crate::shot::Scene::Showcase, false).expect("fixture");
        crate::shot::prepare(&mut app, 160, 48).expect("prepare fixture");
        let terminal = crate::shot::draw(&mut app, 160, 48).expect("draw fixture");
        let buffer = terminal.backend().buffer();
        let rows = (0..buffer.area.height).map(|y| (0..buffer.area.width).map(|x| buffer.cell((x, y)).expect("cell").symbol()).collect::<String>()).collect::<Vec<_>>();
        let prompt_y = rows.iter().position(|row| row.contains("│ showcase │")).expect("prompt body");
        let gutter_x = (0..buffer.area.width).rev().find(|&x| buffer.cell((x, prompt_y as u16)).is_some_and(|cell| cell.symbol() == "║")).expect("gutter");
        assert_eq!(buffer.cell((gutter_x - 1, prompt_y as u16)).expect("blank gutter gap").symbol(), " ");
        assert_eq!(buffer.cell((gutter_x - 2, prompt_y as u16)).expect("prompt edge").symbol(), "│");
        let process_y = rows.iter().position(|row| row.contains("Worked for 1s")).expect("process");
        let answer_x = rows.iter().position(|row| row.contains("● Echo: showcase")).and_then(|y| rows[y].find("● Echo")).expect("answer marker");
        assert!(rows[process_y].contains('╭') && rows[process_y].contains("╮"));
        let metadata_y = rows.iter().position(|row| row.contains("first token")).expect("answer metadata");
        assert_eq!(crate::text::width(rows[metadata_y].split("copy").next().expect("answer metadata")), answer_x);
        let tally_y = rows.iter().position(|row| row.contains("+3 −2")).expect("changed file");
        let tally_x = text_width(rows[tally_y].split("+3").next().expect("additions prefix"));
        let cell = buffer.cell((tally_x as u16, tally_y as u16)).expect("tally cell");
        assert_eq!((cell.style().fg, cell.style().bg), (app.theme.ok, app.theme.surface), "cell={cell:?} rows={}", rows[tally_y]);
        let styled = app.transcript(100).iter().find(|visible| visible.cells.iter().any(|cell| cell.text == "+3")).cloned().expect("styled additions");
        let styled = line(&app.theme, &styled.cells);
        let tally = styled.spans.iter().find(|span| span.content == "+3").expect("additions span");
        assert_eq!(tally.style.bg, app.theme.surface, "span={tally:?}");
    }

    #[test]
    fn recorded_chat_is_visible_text_not_an_implementation_assertion() {
        let value = serde_json::from_str(include_str!("../../../tests/fixtures/chats/showcase.json")).expect("showcase JSON");
        let mut app = App::recorded(value);
        let mut terminal = Terminal::new(TestBackend::new(100, 44)).expect("test terminal");
        terminal.draw(|frame| draw(frame, &mut app)).expect("draw showcase");
        let text = screen(&terminal);
        assert!(text.contains("showcase"));
        assert!(text.contains("Worked for"));
        assert!(text.contains("Used 8 tools"));
        assert!(text.contains("Echo: showcase"));
        assert!(text.contains("Changed 2 files"));
        assert!(!text.contains("Edited src/server.ts"));
        app.action(crate::input::Action::Space, 40);
        app.action(crate::input::Action::ProcessNext, 40);
        terminal.draw(|frame| draw(frame, &mut app)).expect("draw open process");
        let text = screen(&terminal);
        assert!(text.contains("Edited src/server.ts"), "{text}");
        assert!(text.contains("Read src/net.ts"));
    }
    #[test]
    fn palette_and_find_draw_their_records_and_actions() {
        let value = serde_json::from_str(include_str!("../../../tests/fixtures/chats/showcase.json")).expect("showcase JSON");
        let mut app = App::recorded(value);
        app.session = Some(crate::app::fixture_session());
        app.action(crate::input::Action::OpenPalette, 36);
        for ch in "Find in chat".chars() { app.action(crate::input::Action::PaletteInsert(ch), 36); }
        let mut terminal = Terminal::new(TestBackend::new(110, 38)).expect("test terminal");
        terminal.draw(|frame| draw(frame, &mut app)).expect("draw palette");
        let text = screen(&terminal);
        assert!(text.contains("Find in chat"), "{text}");
        assert!(text.contains("Commands"), "{text}");
        app.action(crate::input::Action::PickerAccept, 36);
        terminal.draw(|frame| draw(frame, &mut app)).expect("draw find");
        let text = screen(&terminal);
        assert!(text.contains("Find in chat"), "{text}");
        for character in "src/server.ts".chars() { app.action(crate::input::Action::FindChar(character), 36); }
        terminal.draw(|frame| draw(frame, &mut app)).expect("draw match");
        let text = screen(&terminal);
        assert!(text.contains("src/server.ts"), "{text}");
        assert!(text.contains("1 matches"), "{text}");
        app.action(crate::input::Action::FindLand, 36);
        terminal.draw(|frame| draw(frame, &mut app)).expect("draw landed match");
        let text = screen(&terminal);
        assert!(text.contains("Edited src/server.ts"), "{text}");
        assert!(text.contains("match 1/1"), "{text}");
    }

    #[test]
    fn the_help_draws_shared_bindings_and_scrolls_to_the_last_one() {
        let value = serde_json::from_str(include_str!("../../../tests/fixtures/chats/showcase.json")).expect("showcase JSON");
        let mut app = App::recorded(value);
        app.action(crate::input::Action::Help, 16);
        let mut terminal = Terminal::new(TestBackend::new(110, 30)).expect("test terminal");
        terminal.draw(|frame| draw(frame, &mut app)).expect("draw help");
        let first = screen(&terminal);
        assert!(first.contains("Help · every key"), "{first}");
        assert!(first.contains("Model picker"), "{first}");
        assert!(first.contains("Open help"), "{first}");
        app.action(crate::input::Action::HelpScroll(i32::MAX), 16);
        terminal.draw(|frame| draw(frame, &mut app)).expect("scroll help");
        let last = screen(&terminal);
        assert!(last.contains("Move tab right"), "{last}");
        assert!(!last.contains("Model picker"), "{last}");
    }
    #[test]
    fn an_open_model_picker_is_a_centred_visible_list() {
        let value = serde_json::from_str(include_str!("../../../tests/fixtures/chats/showcase.json")).expect("showcase JSON");
        let mut app = App::recorded(value);
        let actual: awui_client::ChatConfig = serde_json::from_value(serde_json::json!({
            "model":"fake/slow", "thinkingLevel":"high", "permissionMode":"build",
            "models":[{"key":"fake/echo","id":"echo","provider":"fake","name":"Echo"},{"key":"fake/slow","id":"slow","provider":"fake","name":"Slow"}],
            "thinkingLevels":["low","high"], "permissionModes":[{"id":"build","label":"Build","description":"Build mode"}]
        })).expect("config");
        app.picker = crate::picker::Picker::from_config(&actual, crate::picker::PickerKind::Model);
        assert!(app.picker.is_some());
        let mut terminal = Terminal::new(TestBackend::new(100, 32)).expect("test terminal");
        terminal.draw(|frame| draw(frame, &mut app)).expect("draw open picker");
        let text = screen(&terminal);
        assert!(text.contains("2/2"), "{text}");
        assert!(text.contains("Echo"), "{text}");
        assert!(text.contains("Slow"), "{text}");
        assert!(text.contains("↑/↓ choose · Enter apply · Esc close"), "{text}");
    }
    #[test]
    fn clipping_never_adds_a_cell_beyond_its_budget() {
        assert_eq!(clip("ééé", 3), "ééé");
        assert_eq!(clip("éééé", 3), "éé…");
        assert_eq!(text_width(&clip("wide text", 3)), 3);
        assert_eq!(clip("short", 10), "short");
        assert_eq!(clip("wide", 0), "");
    }
}
