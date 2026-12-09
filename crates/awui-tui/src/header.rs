//! The desktop chat header: tab faces over one project/title/status line.
//! This module only draws; tab state transitions stay in `tabs` and `awui_view`.
use crate::app::App;
use crate::text::{clip, span, width};
use crate::theme::Role;
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Color, Style};
use ratatui::widgets::{Block, Paragraph};

pub fn draw(frame: &mut Frame, app: &App, area: Rect) {
    if app.tabs.tabs.is_empty() { return; }
    let tabs = Rect::new(area.x, area.y, area.width, 1);
    crate::tabs::draw(frame, app, tabs);
    if area.height < 2 { return; }
    let value = app.session.as_ref().map(|session| &session.value);
    let title = value.and_then(|value| value.get("title")).and_then(serde_json::Value::as_str).unwrap_or("New chat");
    let workspace_id = value.and_then(|value| value.pointer("/workspace/id")).and_then(serde_json::Value::as_str).unwrap_or("");
    let project = value.and_then(|value| value.pointer("/workspace/name")).and_then(serde_json::Value::as_str).map(str::to_owned).or_else(|| app.overview.workspaces.iter().find(|workspace| workspace.id == workspace_id).map(|workspace| workspace.name.clone())).unwrap_or_default();
    let harness = value.and_then(|value| value.get("harnessId")).and_then(serde_json::Value::as_str).unwrap_or("");
    let status = value.and_then(|value| value.get("status")).and_then(serde_json::Value::as_str).unwrap_or("idle");
    let asking = value.and_then(|value| value.get("pending")).and_then(serde_json::Value::as_array).is_some_and(|pending| !pending.is_empty());
    let status_icon = if asking { crate::icons::ASK.of(app.icons) } else if matches!(status, "running" | "starting" | "stopping" | "compacting") { crate::icons::WORKING.of(app.icons) } else { crate::icons::STATUS.of(app.icons) };
    let (mark, word, _role) = if asking { (status_icon, "Asking", Role::Warn) } else { match status {
        "running" | "starting" | "stopping" | "compacting" => (status_icon, "Working", Role::Accent),
        "error" => (status_icon, "Failed", Role::Danger),
        _ => (status_icon, "Idle", Role::Ok),
    } };
    let tools = crate::icons::HEADER_TOOLS.iter().map(|icon| icon.of(app.icons).to_string()).collect::<Vec<_>>().join(" ");
    let tools_width = width(&tools) as u16;
    let detail_width = area.width.saturating_sub(tools_width + 3);
    let left = format!("{} / {}  {} {}  {}", project, title, mark, word, harness);
    let details = Paragraph::new(clip(&left, detail_width.saturating_sub(1) as usize)).style(Style::default().fg(app.theme.text.unwrap_or(Color::Reset)));
    frame.render_widget(details, Rect::new(area.x + 1, area.y + 1, detail_width, 1));
    frame.render_widget(Paragraph::new(crate::view::line(&app.theme, &[span(&tools, Role::Muted)])), Rect::new(area.right().saturating_sub(tools_width + 1), area.y + 1, tools_width, 1));
    crate::frame::hairline(frame, Rect::new(area.x, area.y + 2, area.width, 1), app.theme.hairline);
}

/// Popup and full-pane surfaces share the same client-owned face treatment.
pub fn surface(theme: &crate::theme::Theme, focused: bool) -> Block<'static> {
    let mut block = Block::bordered().border_type(ratatui::widgets::BorderType::Rounded)
        .border_style(Style::default().fg(if focused { theme.accent } else { theme.hairline }.unwrap_or(Color::Reset)));
    if let Some(surface) = theme.surface { block = block.style(Style::default().bg(surface)); }
    block
}

pub fn fill(frame: &mut Frame, area: Rect, color: Option<Color>) {
    if let Some(color) = color { frame.render_widget(Block::default().style(Style::default().bg(color)), area); }
}

#[cfg(test)]
fn close_mark_for_test(app: &App) -> char { crate::icons::CLOSE.of(app.icons) }
#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::{Terminal, backend::TestBackend};

    #[test]
    fn chat_header_names_the_open_chat_and_the_tool_row() {
        let mut app = crate::shot::app(crate::shot::Scene::Showcase, false).expect("fixture");
        app.set_session_in_tab(crate::app::fixture_session_id("other"), true);
        app.set_session_in_tab(crate::app::fixture_session_id("third"), true);
        let mut terminal = Terminal::new(TestBackend::new(120, 3)).expect("terminal");
        terminal.draw(|frame| draw(frame, &app, frame.area())).expect("header");
        let buffer = terminal.backend().buffer();
        let text = (0..buffer.area.height).map(|y| (0..buffer.area.width).map(|x| buffer.cell((x, y)).expect("cell").symbol()).collect::<String>()).collect::<Vec<_>>().join("\n");
        assert!(text.contains("Project / showcase"), "{text}");
        assert!(text.contains(&format!("{} Idle  fake", crate::icons::STATUS.of(app.icons))), "{text}");
        assert!(text.contains(&crate::icons::HEADER_TOOLS.map(|icon| icon.of(app.icons).to_string()).join(" ")), "{text}");
        assert_eq!(buffer.cell((1, 0)).expect("tab status").symbol(), crate::icons::STATUS.of(app.icons).to_string());
        assert_eq!(buffer.cell((1, 0)).expect("tab status").style().fg, app.theme.ok);
        assert!(text.contains("Recorded showcase") || text.contains("showcase"));
        assert!(text.contains('▁') && text.contains(close_mark_for_test(&app)), "{text}");
        assert_eq!(buffer.cell((4, 2)).expect("divider").symbol(), "─");
    }
}
