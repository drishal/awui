//! The drawing half of the terminal client: rectangles and styled rows only.
//! Keyboard and server decisions live in `app`, `input` and `transcript`, not here.
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, Padding, Paragraph, Wrap};
use crate::app::App;
use crate::config::status;
use crate::input::Focus;
use awui_view::sidebar_nav::SidebarRow;
use crate::text::{Cell, bold, clip, span, style, width as text_width};
use crate::theme::{Role, Theme};
use crate::transcript::request_rows;

#[derive(Clone, Copy)]
pub struct Areas { pub sidebar: Rect, pub chat: Rect, pub composer: Rect }

#[allow(dead_code)]
pub fn areas(width: u16, height: u16) -> Areas { areas_for(width, height, true, false) }

pub fn areas_for(width: u16, height: u16, show_sidebar: bool, show_tabs: bool) -> Areas {
    let sidebar_width = if show_sidebar { if width >= 80 { width.clamp(25, 34) } else { width.min(20) } } else { 0 };
    let columns = Layout::horizontal([Constraint::Length(sidebar_width), Constraint::Min(1)]).split(Rect::new(0, 0, width, height));
    let chat_height = height.saturating_sub(if show_tabs { 9 } else { 8 });
    let composer_height = height.saturating_sub(chat_height + 1).clamp(3, 7);
    let rows = Layout::vertical([Constraint::Min(2), Constraint::Length(composer_height), Constraint::Length(1)]);
    let chat_rows = rows.split(columns[1]);
    Areas { sidebar: columns[0], chat: chat_rows[0], composer: chat_rows[1] }
}

pub enum SessionLine { New, Row(usize) }

/// One shared row per terminal line. Mouse targets use this same list.
pub fn session_lines(app: &App) -> Vec<SessionLine> {
    [SessionLine::New].into_iter().chain((0..app.rows.len()).map(SessionLine::Row)).collect()
}

pub fn row_before(lines: &[SessionLine], selected: usize) -> usize {
    lines.iter().take_while(|line| !matches!(line, SessionLine::Row(index) if *index == selected)).count()
}

pub fn mouse_row(app: &App, scroll: u16, row: u16) -> Option<usize> {
    let mut target = scroll as usize + row as usize;
    for line in session_lines(app) {
        let height = 1;
        if target < height { if let SessionLine::Row(index) = line { return Some(index); } else { return None; } }
        target -= height;
    }
    None
}

pub fn draw(frame: &mut Frame, app: &mut App) {
    let areas = areas_for(frame.area().width, frame.area().height, app.sidebar_visible, !app.tabs.tabs.is_empty());
    if app.pane.is_some() {
        crate::panes::draw(frame, app, areas.chat);
        palette_popup(frame, app, areas);
        picker(frame, app, areas);
        leader_popup(frame, app, areas);
        help(frame, app, areas);
        if !app.notice.is_empty() { frame.render_widget(Paragraph::new(clip(&app.notice, areas.chat.width.saturating_sub(2) as usize)).style(style(&app.theme, crate::theme::Role::Warn, false)), Rect::new(areas.chat.x + 1, frame.area().height.saturating_sub(1), areas.chat.width.saturating_sub(2), 1)); }
        return;
    }
    if let Some(background) = app.theme.background { frame.render_widget(Block::default().style(Style::default().bg(background)), frame.area()); }
    if app.sidebar_visible { sidebar(frame, app, areas.sidebar); }
    let body = pane("Chat", &app.theme, false);
    let inner = body.inner(areas.chat);
    app.viewport = (inner.width.saturating_sub(2) as usize, inner.height, sidebar_inner_height(areas.sidebar));
    app.ensure_process_visible();
    frame.render_widget(body, areas.chat);
    let lines = app.transcript(inner.width.saturating_sub(2) as usize);
    let scroll = app.visible_scroll(inner.height as usize, inner.width.saturating_sub(2) as usize);
    let minimap = crate::minimap::draw(app, &lines, inner, scroll);
    frame.render_widget(Paragraph::new(lines.into_iter().map(|visible| line(&app.theme, &visible.cells)).collect::<Vec<_>>()).scroll((scroll, 0)).block(Block::default().padding(Padding::horizontal(1))), inner);
    request(frame, app, areas);
    frame.render_widget(Paragraph::new(minimap), Rect { x: inner.right().saturating_sub(1), y: inner.y, width: 1, height: inner.height });
    palette_popup(frame, app, areas);
    picker(frame, app, areas);
    find_popup(frame, app, areas);
    leader_popup(frame, app, areas);
    if app.work_pane.is_some() {
        let view = match &app.work_pane {
            Some(crate::app::WorkPane::Review(_)) => crate::review::view(app),
            Some(crate::app::WorkPane::Git(_)) => crate::git_pane::view(app),
            Some(crate::app::WorkPane::Github(_)) => crate::github_pane::view(app),
            None => return,
        };
        let block = pane(&view.title, &app.theme, true);
        let inner = block.inner(areas.chat);
        frame.render_widget(block, areas.chat);
        frame.render_widget(Paragraph::new(view.rows).wrap(Wrap { trim: true }), Rect { x: inner.x, y: inner.y, width: inner.width, height: inner.height.saturating_sub(1) });
        frame.render_widget(Paragraph::new(clip(&view.footer, inner.width.saturating_sub(1) as usize)).style(style(&app.theme, Role::Muted, false)), Rect { x: inner.x, y: inner.bottom().saturating_sub(1), width: inner.width, height: 1 });
        help(frame, app, areas);
        return;
    }
    if !app.tabs.tabs.is_empty() {
        let label = crate::tabs::strip(&app.tabs, areas.chat.width.saturating_sub(2));
        frame.render_widget(Paragraph::new(clip(&label, areas.chat.width.saturating_sub(2) as usize)).style(style(&app.theme, Role::Accent, false)), Rect { x: areas.chat.x + 1, y: 0, width: areas.chat.width.saturating_sub(2), height: 1 });
    }
    composer(frame, app, areas.composer);
    help(frame, app, areas);
    let note = if app.notice.is_empty() { status(app.session.as_ref()) } else { app.notice.clone() };
    frame.render_widget(Paragraph::new(Line::from(Span::styled(clip(&note, areas.chat.width.saturating_sub(2) as usize), style(&app.theme, Role::Muted, false)))), Rect::new(areas.sidebar.width + 1, frame.area().height.saturating_sub(1), areas.chat.width.saturating_sub(2), 1));
}
/// The sidebar has only a right border, not the full `Block::bordered` default.
fn sidebar_inner_height(area: Rect) -> u16 { area.height }


fn sidebar(frame: &mut Frame, app: &App, area: Rect) {
    let block = Block::default().title("awui · Sessions").borders(Borders::RIGHT).border_style(style(&app.theme, Role::Muted, false));
    let inner = block.inner(area);
    frame.render_widget(block, area);
    let mut lines = Vec::new();
    for item in session_lines(app) {
        match item {
            SessionLine::New => lines.push(Line::from(Span::styled(" n  New chat", style(&app.theme, Role::Accent, app.focus == Focus::Sessions)))),
            SessionLine::Row(index) => {
                let Some(row) = app.rows.get(index) else { continue };
                let selected = index == app.selected;
                let marker = if selected { if app.focus == Focus::Sessions { "› " } else { "• " } } else { "  " };
                let (label, indent, role) = match row {
                    SidebarRow::Section { label, .. } => {
                        let key = awui_view::sidebar_nav::sidebar_key(Some(row), index, &app.rows).unwrap_or_default();
                        let closed = app.sidebar_folds.contains(&format!("shut:{key}")) && !app.sidebar_folds.contains(&format!("open:{key}"));
                        (format!("{marker}{} {label}", if closed { "▸" } else { "▾" }), 0usize, crate::theme::Role::Muted)
                    }
                    SidebarRow::Project { workspace, current, .. } => {
                        let open = awui_view::sidebar_nav::project_open(&app.sidebar_folds, &workspace.id, *current);
                        (format!("{marker}{} {}", if open { "▾" } else { "▸" }, workspace.name), 0usize, crate::theme::Role::Muted)
                    }
                    SidebarRow::Session { s, child, project, .. } => {
                        let state = crate::sidebar::state(row, crate::app::now_ms());
                        let project = project.clone().unwrap_or_else(|| crate::sidebar_nav::project_of(s, &app.overview));
                        (format!("{marker}{}{} · {project} · {state}", s.title, if child == &Some(true) { "  ↳ " } else { "" }), 1usize, crate::theme::Role::Text)
                    }
                };
                let label = format!("{}{}", "  ".repeat(indent), label);
                let mut title_line = line(&app.theme, &[span(&clip(&label, inner.width.saturating_sub(1) as usize), if selected { Role::Accent } else { role })]);
                if app.focus == Focus::Sessions && selected { title_line = title_line.style(Style::default().add_modifier(ratatui::style::Modifier::BOLD)); }
                lines.push(title_line);
            }
        }
    }
    frame.render_widget(Paragraph::new(lines).scroll((app.sidebar_scroll, 0)).block(Block::default().padding(Padding::left(1))), inner);
}

fn request(frame: &mut Frame, app: &App, areas: Areas) {
    let Some(request) = app.folded.as_ref().and_then(|folded| folded.requests.first()) else { return };
    let rows = request_rows(request, areas.chat.width.saturating_sub(4) as usize);
    let height = (rows.len() as u16 + 2).min(areas.chat.height.saturating_sub(1)).max(3);
    let area = Rect::new(areas.chat.x + 1, areas.chat.y + areas.chat.height.saturating_sub(height + 1), areas.chat.width.saturating_sub(2), height);
    frame.render_widget(Clear, area);
    let mut block = pane("Request · answer", &app.theme, true);
    if let Some(color) = app.theme.warn { block = block.border_style(Style::default().fg(color)); }
    if let Some(color) = app.theme.surface { block = block.style(Style::default().bg(color)); }
    frame.render_widget(Paragraph::new(rows.into_iter().map(|cells| line(&app.theme, &cells)).collect::<Vec<_>>()).block(block).wrap(Wrap { trim: false }), area);
}

fn composer(frame: &mut Frame, app: &App, area: Rect) {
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
    frame.render_widget(Clear, area);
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
    frame.render_widget(Clear, area);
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
    frame.render_widget(Clear, area);
    frame.render_widget(pane("Find in chat", &app.theme, true), area);
    let mut lines = vec![line(&app.theme, &[span(&format!("⌕ {}", find.query), Role::Accent)]), line(&app.theme, &[span(&format!("{} matches", find.matches.len()), Role::Muted)])];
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
    frame.render_widget(Clear, area);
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
    frame.render_widget(Clear, area);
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
    let mut block = Block::bordered().title(title).border_style(style(theme, if focused { Role::Accent } else { Role::Muted }, false));
    if let Some(surface) = theme.background { block = block.style(Style::default().bg(surface)); }
    block
}

pub fn line(theme: &Theme, cells: &[Cell]) -> Line<'static> {
    Line::from(cells.iter().map(|cell| {
        let mut style = style(theme, cell.role, cell.bold);
        if let Some(surface) = theme.surface.filter(|_| matches!(cell.role, Role::CodeComment | Role::CodeString | Role::CodeNumber | Role::CodeKeyword | Role::CodeType | Role::CodePlain)) { style = style.bg(surface); }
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
        let theme = Theme::from_server(Some(&awui_client::ServerTheme { vars: [("--surface".into(), "#010203".into()), ("--link".into(), "#abcdef".into())].into(), ..Default::default() }));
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
