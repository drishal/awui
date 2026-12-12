//! The desktop session navigator drawn in cells. Existing SidebarRow identities own every action.
use crate::app::App;
use crate::text::{clip, span, style, width};
use crate::theme::{Role, Theme};
use awui_client::SessionsOverview;
use awui_view::session_groups::ProjectSession;
use awui_view::sidebar_nav::{SidebarRow, SectionId};
use ratatui::Frame;
use ratatui::style::{Modifier, Style};
use ratatui::widgets::{Block, BorderType, Borders, Paragraph};

use std::collections::HashSet;
use ratatui::layout::Rect;

pub fn rows(app: &App) -> Vec<SidebarRow> { crate::sidebar_nav::rows(&app.overview, &crate::sidebar_nav::options(app), &app.sidebar_folds) }

pub fn rows_with(overview: &SessionsOverview, options: &awui_view::session_groups::GroupOptions, folded: &HashSet<String>) -> Vec<SidebarRow> { crate::sidebar_nav::rows(overview, options, folded) }


#[cfg(test)]
#[allow(dead_code)]
mod navigation_tests {
    use super::*;
    use awui_view::session_groups::GroupOptions;
    use awui_view::sidebar_nav::SectionId;

    #[test]
    fn group_folds_and_session_selection_reflow_without_losing_the_selected_occurrence() {
        let overview: SessionsOverview = serde_json::from_value(serde_json::json!({
            "workspaces":[{"id":"p","path":"/p","name":"Project"}],
            "sessions":[
                {"id":"a","harnessId":"fake","title":"A","workspaceId":"p","asking":true},
                {"id":"b","harnessId":"fake","title":"B","workspaceId":"p","status":"running"}
            ]
        })).unwrap();
        let options = GroupOptions { current_id: Some("p".into()), harness_id: Some("fake".into()), ..Default::default() };
        let rows = rows_with(&overview, &options, &HashSet::new());
        assert!(matches!(rows.first(), Some(SidebarRow::Section { id: SectionId::Needs, .. })));
        let selected = awui_view::sidebar_nav::sidebar_key(Some(&rows[1]), 1, &rows);
        let next = crate::sidebar_nav::fold(&rows, 0, &HashSet::new(), Some("p"));
        let closed = rows_with(&overview, &options, &next);
        assert!(closed.iter().all(|_| crate::sidebar_nav::tab_row(&closed, 0).is_none()));
        let open = crate::sidebar_nav::fold(&closed, 0, &next, Some("p"));
        let reopened = rows_with(&overview, &options, &open);
        assert_eq!(crate::sidebar_nav::selected(&reopened, selected.as_deref()), 1);
        assert_eq!(crate::sidebar_nav::tab_row(&reopened, 0).and_then(|row| row.session().map(|session| session.id.as_str())), Some("a"));
    }

    #[test]
    fn keyboard_folds_a_group_and_returns_to_its_first_child() {
        let mut app = App::new("http://127.0.0.1:9".into(), awui_client::Client::new("http://127.0.0.1:9").unwrap(), {
            serde_json::from_value(serde_json::json!({
                "workspaces":[{"id":"p","name":"P","path":"/tmp/p"}],
                "sessions":[{"id":"a","harnessId":"fake","title":"A","workspaceId":"p","asking":true}]
            })).unwrap()
        }, crate::theme::Theme::default(), String::new());
        app.focus = crate::input::Focus::Sessions;
        app.selected = 0;
        app.remember_selection();
        app.action(crate::input::Action::Space, 40);
        assert!(app.sidebar_folds.contains("shut:needs"), "selected={} rows={:?}", app.selected, app.rows);
        app.action(crate::input::Action::Space, 40);
        assert!(app.sidebar_folds.contains("open:needs"));
        assert!(!app.sidebar_folds.contains("shut:needs"));
        assert!(matches!(app.rows.first(), Some(SidebarRow::Section { .. })));
        app.action(crate::input::Action::Next(0), 40);
        assert!(matches!(app.rows.get(app.selected), Some(SidebarRow::Session { .. })));
        app.action(crate::input::Action::Right, 40);
        assert!(matches!(app.rows.get(app.selected), Some(SidebarRow::Project { .. })));
    }
}

/// One shared row per terminal line. Mouse targets use this same list.
/// Rows share this list with mouse targets. Header and footer chrome is excluded.

const HEADER: u16 = 6;
const FOOTER: u16 = 2;
pub struct DrawnRow<'a> { pub index: Option<usize>, pub row: &'a SidebarRow, pub idle: bool }

/// Group chrome is drawable but not a second selectable session. Model indices stay stable.
pub fn drawn_rows(app: &App) -> Vec<DrawnRow<'_>> {
    let mut entries = Vec::new();
    for (index, row) in app.rows.iter().enumerate() {
        if matches!(row, SidebarRow::Project { current: true, .. } if app.rows.iter().take(index).all(|previous| !matches!(previous, SidebarRow::Project { .. }))) { continue; }
        if !entries.iter().any(|entry: &DrawnRow<'_>| entry.idle) && matches!(row, SidebarRow::Session { .. }) {
            entries.push(DrawnRow { index: None, row, idle: true });
        }
        entries.push(DrawnRow { index: Some(index), row, idle: false });
    }
    entries
}

pub fn row_height_before(app: &App, selected: usize) -> usize {
    drawn_rows(app).into_iter().take_while(|entry| entry.index.is_some_and(|index| index < selected) || entry.idle).map(|entry| if entry.row.session().is_some() && !entry.idle { 2 } else { 1 }).sum::<usize>()
}

pub fn mouse_row(app: &App, scroll: u16, row: u16) -> Option<usize> {
    if row < HEADER { return None; }
    let mut target = scroll as usize + (row - HEADER) as usize;
    for entry in drawn_rows(app) {
        let height = if entry.row.session().is_some() && !entry.idle { 2 } else { 1 };
        if target < height { return entry.index; }
        target -= height;
    }
    None
}

pub fn draw(frame: &mut Frame, app: &App, area: Rect, now: i64) {
    let block = Block::default().borders(Borders::RIGHT).border_type(BorderType::Rounded)
        .border_style(Style::default().fg(app.theme.hairline.unwrap_or(ratatui::style::Color::Reset)))
        .style(Style::default().bg(app.theme.surface.unwrap_or(ratatui::style::Color::Reset)));
    let inner = block.inner(area);
    frame.render_widget(block, area);
    frame.render_widget(Paragraph::new("awui").style(Style::default().fg(app.theme.text.unwrap_or(ratatui::style::Color::Reset)).add_modifier(Modifier::BOLD)), Rect::new(inner.x + 1, inner.y, inner.width.saturating_sub(1), 1));
    frame.render_widget(Paragraph::new(crate::icons::PANEL.of(app.icons).to_string()).style(style(&app.theme, Role::Muted, false)), Rect::new(inner.right().saturating_sub(2), inner.y, 1, 1));
    frame.render_widget(crate::view::line(&app.theme, &[span(&format!("{} ", crate::icons::NEW_CHAT.of(app.icons)), Role::Accent), span("New chat", Role::Text)]), Rect::new(inner.x + 1, inner.y + 1, inner.width.saturating_sub(1), 1));
    frame.render_widget(Paragraph::new(crate::view::line(&app.theme, &[span(&format!("{} ", crate::icons::SEARCH.of(app.icons)), Role::Muted), span("Search sessions", Role::Muted)])), Rect::new(inner.x + 1, inner.y + 2, inner.width.saturating_sub(1), 1));
    frame.render_widget(Paragraph::new(crate::view::line(&app.theme, &[span(&format!("{} ", crate::icons::TEAM.of(app.icons)), Role::Muted), span("Team", Role::Muted)])), Rect::new(inner.x + 1, inner.y + 3, inner.width.saturating_sub(1), 1));
    frame.render_widget(Paragraph::new(crate::view::line(&app.theme, &[span(&format!("Sessions {}", app.overview.sessions.len()), Role::Muted)])), Rect::new(inner.x + 1, inner.y + 4, inner.width.saturating_sub(1), 1));

    let list = Rect::new(inner.x, inner.y + HEADER, inner.width, inner.height.saturating_sub(HEADER + FOOTER));
    let mut y = list.y;
    let mut skipped = app.sidebar_scroll;
    for entry in drawn_rows(app) {
        let selected = entry.index == Some(app.selected);
        let index = entry.index.unwrap_or(app.rows.len());
        let row = entry.row;
        if entry.idle {
            if skipped > 0 { skipped = skipped.saturating_sub(1); continue; }
            if y >= list.bottom() { break; }
            let settled = app.rows.iter().filter(|row| matches!(row, SidebarRow::Session { s, .. } if s.status.as_ref().is_some_and(|status| status.is_settled()))).count();
            if settled > 0 {
                frame.render_widget(crate::view::line(&app.theme, &[span(&format!("✓ Done {settled} ›"), Role::Muted)]), Rect::new(list.x + 1, y, list.width.saturating_sub(2), 1));
                y += 1;
            }
            let idle = app.overview.sessions.len().saturating_sub(settled);
            frame.render_widget(crate::view::line(&app.theme, &[span(&format!("• Idle {idle} {}", crate::icons::CHEVRON_DOWN.of(app.icons)), Role::Muted)]), Rect::new(list.x + 1, y, list.width.saturating_sub(2), 1));
            y += 1;
            continue;
        }
        match row {
            SidebarRow::Section { id, label, count } => {
                if selected && skipped == 0 { paint_row(frame, &app.theme, Rect::new(list.x, y, list.width, 1), false); }
                if skipped > 0 { skipped = skipped.saturating_sub(1); continue; }
                if y >= list.bottom() { break; }
                let closed = group_closed(app, row, index);
                let (mark, role) = match id { SectionId::Needs => ('▲', Role::Warn), SectionId::Working => (crate::icons::WORKING.of(app.icons), Role::Accent), SectionId::Pinned => ('✓', Role::Ok) };
                let text = format!("{} {} {} {}", mark, if matches!(id, SectionId::Pinned) { "Done" } else { label }, count, if closed { crate::icons::CHEVRON_RIGHT.of(app.icons) } else { crate::icons::CHEVRON_DOWN.of(app.icons) });
                frame.render_widget(Paragraph::new(crate::view::line(&app.theme, &[span(&text, role)])), Rect::new(list.x + 1, y, list.width.saturating_sub(2), 1));
                y += 1;
            }
            SidebarRow::Project { workspace, .. } => {
                if skipped > 0 { skipped = skipped.saturating_sub(1); continue; }
                if y >= list.bottom() { break; }
                let open = crate::sidebar_nav::project_open(&app.sidebar_folds, &workspace.id, false);
                let branch = app.overview.checkouts.get(&workspace.id).and_then(|checkout| checkout.get("branch")).and_then(serde_json::Value::as_str).unwrap_or("");
                let label = format!("{} {}{}", if open { crate::icons::CHEVRON_DOWN.of(app.icons) } else { crate::icons::CHEVRON_RIGHT.of(app.icons) }, workspace.name, if branch.is_empty() { "" } else { " · " });
                let line = crate::view::line(&app.theme, &[span(&format!("{label}{branch}"), Role::Muted)]);
                frame.render_widget(line, Rect::new(list.x + 1, y, list.width.saturating_sub(2), 1));
                y += 1;
            }
            SidebarRow::Session { s, child, project } => {
                if skipped >= 2 { skipped -= 2; continue; }
                if y >= list.bottom() { break; }
                let row_area = Rect::new(list.x, y, list.width, 2.min(list.bottom().saturating_sub(y)));
                let open = is_open(app, s);
                if open || selected { paint_row(frame, &app.theme, row_area, open); }
                if open { frame.render_widget(Paragraph::new("▍").style(style(&app.theme, Role::Accent, true)), Rect::new(list.x, y, 1, 1)); }
                frame.render_widget(Paragraph::new(status(s, now, std::env::var_os("NO_MOTION").is_some(), app.icons).0.to_string()).style(style(&app.theme, status_role(s), false)), Rect::new(list.x + 1, y, 1, 1));
                let title = format!("{} {}", if child == &Some(true) { "↳ " } else { "" }, s.title);
                frame.render_widget(Paragraph::new(clip(&title, list.width.saturating_sub(4) as usize)).style(Style::default().fg(app.theme.text.unwrap_or(ratatui::style::Color::Reset))), Rect::new(list.x + 3, y, list.width.saturating_sub(3), 1));
                if y + 1 < list.bottom() {
                    let project = project.clone().unwrap_or_else(|| crate::sidebar_nav::project_of(s, &app.overview));
                    let detail = project_detail(&app.overview, s, &project);
                    let age = crate::sidebar_nav::age(s.updated_at.as_deref(), now);
                    let available = list.width.saturating_sub(5) as usize;
                    let left_width = available.saturating_sub(width(&age) + 1);
                    let mut spans = vec![span(&clip(&detail, left_width), Role::Muted)];
                    let used = width(&clip(&detail, left_width));
                    if available > used + width(&age) { spans.push(span(&" ".repeat(available - used - width(&age)), Role::Muted)); }
                    spans.push(span(&age, Role::Muted));
                    frame.render_widget(Paragraph::new(crate::view::line(&app.theme, &spans)), Rect::new(list.x + 3, y + 1, list.width.saturating_sub(4), 1));
                }
                y += 2;
            }
        }
    }
    let footer = Rect::new(inner.x + 1, area.bottom().saturating_sub(2), inner.width.saturating_sub(2), 1);
    // A pty with no rows yet has no line above the footer; subtracting one would wrap (or panic in debug).
    if footer.y > 0 && footer.width > 0 {
        frame.render_widget(Paragraph::new("─".repeat(footer.width as usize)).style(Style::default().fg(app.theme.hairline.unwrap_or(ratatui::style::Color::Reset))), Rect::new(footer.x, footer.y - 1, footer.width, 1));
    }
    let icons = format!("{} Usage", crate::icons::USAGE.of(app.icons));
    let controls = format!("{}  {}", crate::icons::THEME.of(app.icons), crate::icons::SETTINGS.of(app.icons));
    frame.render_widget(crate::view::line(&app.theme, &[span(&icons, Role::Muted), span(&" ".repeat(footer.width.saturating_sub(width(&icons) as u16 + width(&controls) as u16 + 2) as usize), Role::Muted), span(&controls, Role::Muted)]), footer);
}

fn group_closed(app: &App, row: &SidebarRow, index: usize) -> bool {
    let key = awui_view::sidebar_nav::sidebar_key(Some(row), index, &app.rows).unwrap_or_default();
    app.sidebar_folds.contains(&format!("shut:{key}")) && !app.sidebar_folds.contains(&format!("open:{key}"))
}

fn is_open(app: &App, session: &ProjectSession) -> bool {
    app.session.as_ref().and_then(|current| current.value.get("sessionId")).and_then(serde_json::Value::as_str) == Some(&session.id)
}


fn status_role(session: &ProjectSession) -> Role {
    if session.asking == Some(true) { Role::Warn }
    else if awui_view::session_groups::is_busy(session.status.as_ref()) { Role::Accent }
    else if session.status.as_ref().is_some_and(|status| status.is_settled()) { Role::Ok }
    else { Role::Muted }
}

/// Frame time is explicit so tests and snapshots never depend on a spinner's phase.
pub fn status(session: &ProjectSession, now: i64, reduced_motion: bool, set: crate::icons::Set) -> (char, Role) {
    let running = awui_view::session_groups::is_busy(session.status.as_ref());
    let mark = if session.asking == Some(true) { crate::icons::STATUS.of(set) }
    else if running && reduced_motion { crate::icons::WORKING.of(set) }
    else if running && set == crate::icons::Set::Nerd { crate::icons::WORKING.of(set) }
    else if running { ['⠋', '⠙', '⠹', '⠸', '⠼', '⠴', '⠦', '⠧', '⠇', '⠏'][(now / 120).rem_euclid(10) as usize] }
    else if session.status.as_ref().is_some_and(|status| status.is_settled()) { '✓' } else { '•' };
    (mark, status_role(session))
}


fn project_detail(overview: &SessionsOverview, session: &ProjectSession, project: &str) -> String {
    let badge = awui_view::project_badge::project_monogram(project).letter;
    let checkout = overview.checkouts.get(&session.workspace_id);
    let branch = checkout.and_then(|value| value.get("branch")).and_then(serde_json::Value::as_str).unwrap_or("");
    if branch.is_empty() { format!("{} {}", badge, project) } else { format!("{} {} · {}", badge, project, branch) }
}

fn paint_row(frame: &mut Frame, theme: &Theme, area: Rect, open: bool) {
    let background = if open { theme.accent_wash.or(theme.surface_2) } else { theme.surface_2 };
    frame.render_widget(Block::default().style(Style::default().bg(background.unwrap_or(ratatui::style::Color::Reset))), area);
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::{Terminal, backend::TestBackend};

    fn text(terminal: &Terminal<TestBackend>) -> String {
        let buffer = terminal.backend().buffer();
        (0..buffer.area.height).map(|y| (0..buffer.area.width).map(|x| buffer.cell((x, y)).map(|cell| cell.symbol()).unwrap_or(" ")).collect::<String>()).collect::<Vec<_>>().join("\n")
    }

    #[test]
    fn desktop_navigation_draws_two_line_rows_and_the_open_wash() {
        let overview = serde_json::from_value(serde_json::json!({
            "workspaces":[{"id":"p","path":"/p","name":"Project"}],
            "checkouts":{"p":{"repo":"/p","branch":"feature"}},
            "sessions":[
                {"id":"open","harnessId":"fake","title":"Open chat","workspaceId":"p","status":"idle","updatedAt":"2026-12-05T00:00:00Z"},
                {"id":"ask","harnessId":"fake","title":"Waiting chat","workspaceId":"p","asking":true},
                {"id":"run","harnessId":"fake","title":"Running chat","workspaceId":"p","status":"running"}
            ]
        })).expect("overview");
        let mut app = App::new("http://127.0.0.1:9".into(), awui_client::Client::new("http://127.0.0.1:9").unwrap(), overview, crate::shot::theme(false), String::new());
        app.set_session_in_tab(crate::app::fixture_session(), false);
        app.session.as_mut().expect("session").value["sessionId"] = serde_json::json!("open");
        let mut terminal = Terminal::new(TestBackend::new(34, 30)).expect("terminal");
        terminal.draw(|frame| draw(frame, &app, frame.area(), 1_784_918_400_000)).expect("sidebar");
        let screen = text(&terminal);
        assert!(screen.contains("awui"), "{screen}");
        assert!(screen.contains("New chat") && screen.contains("Search sessions") && screen.contains("Team"));
        assert!(screen.contains("Sessions 3"));
        assert!(screen.contains("P Project · feature"));
        assert!(screen.contains("Usage"));
        assert!(screen.contains("Idle 1") || screen.contains("Done"), "{screen}");
        let buffer = terminal.backend().buffer();
        let open_y = (0..buffer.area.height).find(|y| (0..buffer.area.width).map(|x| buffer.cell((x, *y)).map(|cell| cell.symbol()).unwrap_or("")).collect::<String>().contains("Open chat")).expect("open row");
        assert_eq!(buffer.cell((5, open_y)).expect("cell").style().bg, app.theme.accent_wash);
        assert_eq!(buffer.cell((0, open_y)).expect("accent").symbol(), "▍");
        let asking_y = (0..buffer.area.height).find(|y| (0..buffer.area.width).map(|x| buffer.cell((x, *y)).map(|cell| cell.symbol()).unwrap_or("")).collect::<String>().contains("Waiting chat")).expect("asking row");
        assert_eq!(buffer.cell((1, asking_y)).expect("warn dot").symbol(), crate::icons::STATUS.of(app.icons).to_string());
        assert_eq!(buffer.cell((1, asking_y)).expect("warn dot").style().fg, app.theme.warn);
        let running_y = (0..buffer.area.height).find(|y| (0..buffer.area.width).map(|x| buffer.cell((x, *y)).map(|cell| cell.symbol()).unwrap_or("")).collect::<String>().contains("Running chat")).expect("running row");
        assert_eq!(buffer.cell((1, running_y)).expect("spinner").symbol(), crate::icons::WORKING.of(app.icons).to_string());
        assert_eq!(buffer.cell((1, running_y)).expect("spinner").style().fg, app.theme.accent);
        assert!(mouse_row(&app, 0, 5).is_none());
        let entries = drawn_rows(&app);
        let first_session = entries.iter().find_map(|entry| entry.index.filter(|_| entry.row.session().is_some())).expect("session row");
        let y = 6 + row_height_before(&app, first_session) as u16;
        assert_eq!(mouse_row(&app, 0, 6), entries.first().and_then(|entry| entry.index));
        assert_eq!(mouse_row(&app, 0, y), Some(first_session));
        assert_eq!(mouse_row(&app, 0, y + 1), Some(first_session));
        let next_session = entries.iter().filter_map(|entry| entry.index.filter(|_| entry.row.session().is_some())).nth(1);
        assert_eq!(row_height_before(&app, first_session + 1), entries.iter().take_while(|entry| entry.index != Some(first_session + 1)).map(|entry| if entry.row.session().is_some() && !entry.idle { 2 } else { 1 }).sum::<usize>());
        assert_eq!(mouse_row(&app, row_height_before(&app, first_session + usize::from(next_session.is_some())) as u16, y), next_session);
    }
}
