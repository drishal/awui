//! The session list beside the chat in its three views. A session is its title, its age and, where the list mixes
//! projects and harnesses, a second line that says which.
//! The shared `SidebarRow` identities own every action; `lines` is the one description of what is drawn.
use crate::app::App;
use crate::icons::{Mark, Set};
use crate::input::Action;
use crate::sheet::split;
use crate::text::{Cell, bold, clip, span, style, width};
use crate::theme::Role;
use awui_client::SessionsOverview;
use awui_view::session_groups::ProjectSession;
use awui_view::sidebar_nav::{SidebarRow, SectionId};
use ratatui::Frame;
use ratatui::style::Style;
use ratatui::widgets::Paragraph;

use std::collections::HashSet;
use ratatui::layout::Rect;

pub fn rows(app: &App) -> Vec<SidebarRow> { crate::sidebar_nav::view_rows(app.sidebar_view, &app.overview, &crate::sidebar_nav::options(app), &app.sidebar_folds, app.sidebar_limit) }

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
        app.show_sidebar(crate::sidebar_nav::View::Projects);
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

/// Title, search, the three views and the blank under them; the two lines at the bottom.
const HEADER: u16 = 4;
const FOOTER: u16 = 2;

/// One screen line of the list. Only `Row` can be selected; the rest is chrome that scrolls with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Line { Blank, Row(usize), /** Where that row's session runs. */ Under(usize), /** Sessions of this project the list leaves to the history. */ More(usize) }

/// Builds the list exactly as drawn: a blank before each open group, and what a capped group leaves out.
/// `under` gives each session its second line.
pub fn line_model(rows: &[SidebarRow], under: bool) -> Vec<Line> {
    let mut children = vec![0usize; rows.len()];
    let mut run = 0;
    for index in (0..rows.len()).rev() {
        if rows[index].session().is_some() { run += 1; } else { children[index] = run; run = 0; }
    }
    let mut lines = Vec::new();
    let mut hidden = 0;
    for (index, row) in rows.iter().enumerate() {
        if row.session().is_none() {
            let children = children[index];
            let left = |count: usize| if children == 0 { 0 } else { count.saturating_sub(children) };
            if hidden > 0 { lines.push(Line::More(hidden)); }
            // Folded projects sit together; anything open around them gets air.
            let folded = children == 0 && index > 0 && rows[index - 1].session().is_none();
            // A page's end belongs to the rows it cuts short.
            if index > 0 && !folded && !matches!(row, SidebarRow::More { .. }) { lines.push(Line::Blank); }
            hidden = match row { SidebarRow::Section { count, .. } | SidebarRow::Project { count, .. } => left(*count), _ => 0 };
        }
        lines.push(Line::Row(index));
        if under && row.session().is_some() { lines.push(Line::Under(index)); }
    }
    if hidden > 0 { lines.push(Line::More(hidden)); }
    lines
}

/// The cached line model built with the app's rows; draw and scroll reuse it instead of rescanning.
pub fn lines(app: &App) -> &[Line] { app.sidebar_lines() }

/// Parsed `updatedAt` for each row that has one, kept beside the row model so draws need no ISO parse.
pub(crate) fn parsed_times(rows: &[SidebarRow]) -> Vec<Option<i64>> {
    rows.iter().map(|row| match row {
        SidebarRow::Session { s, .. } => s.updated_at.as_deref().map(crate::sidebar_nav::parse_iso),
        _ => None,
    }).collect()
}

/// The first list line to show so `selected` stays visible in a sidebar `height` rows tall.
pub fn scroll_for(app: &App, selected: usize, scroll: u16, height: u16) -> u16 {
    let room = height.saturating_sub(HEADER + FOOTER).max(1);
    let Some(at) = lines(app).iter().position(|line| *line == Line::Row(selected)).map(|at| at as u16) else { return 0 };
    // A window with no room for the rows beside it shows the selected one.
    let tall = u16::from(lines(app).get(at as usize + 1) == Some(&Line::Under(selected)));
    let last = at.saturating_sub(1);
    if selected == 0 { 0 } else { scroll.clamp((at + 2 + tall).saturating_sub(room).min(last), last) }
}

pub fn draw(frame: &mut Frame, app: &App, area: Rect, now: i64) {
    if area.width < 8 || area.is_empty() { return; }
    let theme = &app.theme;
    crate::frame::fill(frame, area, theme.surface);
    let rule = style(theme, Role::Muted, false).patch(theme.hairline.map(|ink| Style::default().fg(ink)).unwrap_or_default());
    for y in area.y..area.bottom() { if let Some(cell) = frame.buffer_mut().cell_mut((area.right() - 1, y)) { cell.set_symbol("│").set_style(rule); } }
    let inner = Rect { width: area.width - 1, ..area };
    let row = |y: u16| Rect::new(inner.x, y, inner.width, 1);
    // Text runs from column 2 to one cell short of the divider.
    let total = inner.width.saturating_sub(2) as usize;
    let put = |frame: &mut Frame, y: u16, cells: &[Cell]| if y < area.bottom() { frame.render_widget(Paragraph::new(crate::view::line(theme, cells)), Rect::new(inner.x + 1, y, total as u16, 1)); };
    let click = |area: Rect, action: Action| app.hits.borrow_mut().push((area, action));
    click(inner, Action::None);
    put(frame, area.y, &split(vec![bold("awui", Role::Text)], "+ New", Role::Accent, total));
    click(Rect::new(inner.right().saturating_sub(8), area.y, 8, 1), Action::New);
    if area.height > 2 { put(frame, area.y + 1, &split(vec![span("Search sessions", Role::Muted)], "C-r", Role::Muted, total)); click(row(area.y + 1), Action::ShowHistory); }

    if area.height > 3 {
        let mut x = 0;
        let mut cells = Vec::new();
        for view in crate::sidebar_nav::View::ALL {
            let (label, on) = (view.label(), view == app.sidebar_view);
            cells.extend([if on { bold(label, Role::Accent) } else { span(label, Role::Muted) }, span("  ", Role::Muted)]);
            click(Rect::new(inner.x + 1 + x, area.y + 2, label.len() as u16 + 1, 1).intersection(inner), Action::SidebarView(Some(view)));
            x += label.len() as u16 + 2;
        }
        put(frame, area.y + 2, &cells);
    }

    let list = Rect::new(inner.x, area.y + HEADER.min(area.height), inner.width, area.height.saturating_sub(HEADER + FOOTER));
    let all = lines(app);
    let scroll = (app.sidebar_scroll as usize).min(all.len().saturating_sub(list.height as usize));
    let focused = app.focus == crate::input::Focus::Sessions;
    let still = app.reduced_motion;
    let closed_mark = format!("{} ", app.icons.mark(Mark::Closed));
    for (at, line) in all.iter().skip(scroll).take(list.height as usize).enumerate() {
        let y = list.y + at as u16;
        match *line {
            Line::Blank => {}
            Line::More(count) => { put(frame, y, &split(vec![span(&format!("  {count} more"), Role::Muted)], "C-r", Role::Muted, total)); click(row(y), Action::ShowHistory); }
            Line::Under(index) => if let SidebarRow::Session { s, project, .. } = &app.rows[index] {
                let project = project.clone().unwrap_or_else(|| crate::sidebar_nav::project_of(s, &app.overview));
                let words = [project, app.harness_name(&s.harness_id)].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" · ");
                put(frame, y, &[span(&format!("  {}", clip(&words, total.saturating_sub(2))), Role::Muted)]);
                if focused && index == app.selected { crate::frame::focus(frame, theme, row(y), Rect::default()); }
                click(row(y), Action::Open(index));
            }
            Line::Row(index) => {
                let selected = focused && index == app.selected;
                let label = match &app.rows[index] {
                    SidebarRow::Section { id, label, count } => {
                        let closed = group_closed(app, &app.rows[index], index);
                        let role = if *id == SectionId::Needs { Role::Warn } else { Role::Muted };
                        let words = format!("{}{label}", if closed { closed_mark.as_str() } else { "" });
                        put(frame, y, &split(vec![span(&words, role)], &count.to_string(), Role::Muted, total));
                        Rect::new(inner.x + 1, y, width(&words) as u16, 1)
                    }
                    SidebarRow::Group { id, label, count, closed } => {
                        let open = awui_view::sidebar_nav::heading_open(&app.sidebar_folds, id, *closed);
                        let role = if id == "inbox:needs" { Role::Warn } else { Role::Muted };
                        let words = format!("{}{label}", if open { "" } else { closed_mark.as_str() });
                        put(frame, y, &split(vec![span(&words, role)], &count.to_string(), Role::Muted, total));
                        Rect::new(inner.x + 1, y, width(&words) as u16, 1)
                    }
                    SidebarRow::More { count } => {
                        let words = format!("Show {} more", (*count).min(crate::sidebar_nav::PAGE));
                        put(frame, y, &[span(&format!("  {words}"), Role::Accent)]);
                        Rect::new(inner.x + 3, y, words.len() as u16, 1)
                    }
                    SidebarRow::Project { workspace, count, current, .. } => {
                        let open = crate::sidebar_nav::project_open(&app.sidebar_folds, &workspace.id, *current);
                        let words = format!("{}{}", if !open { closed_mark.clone() } else if app.icons == Set::Nerd { format!("{} ", app.icons.mark(Mark::Project)) } else { String::new() }, workspace.name);
                        put(frame, y, &split(vec![if *current { bold(&words, Role::Text) } else { span(&words, Role::Muted) }], &count.to_string(), Role::Muted, total));
                        Rect::new(inner.x + 1, y, (width(&words) as u16).min(total as u16), 1)
                    }
                    SidebarRow::Session { s, child, .. } => {
                        let (mark, role) = status(s, is_open(app, s), now, still, app.icons);
                        let title = if *child == Some(true) { format!("+ {}", s.title) } else { s.title.clone() };
                        let ink = if is_open(app, s) || s.unread == Some(true) { bold(&title, Role::Text) } else { span(&title, Role::Text) };
                        let age = if s.updated_at.is_some() { app.sidebar_time(index).map_or_else(|| crate::sidebar_nav::age(s.updated_at.as_deref(), now), |at| crate::sidebar_nav::age_at(at, now)) } else { String::new() };
                        put(frame, y, &split(vec![span(&format!("{mark} "), role), ink], &age, Role::Muted, total));
                        Rect::new(inner.x + 3, y, (width(&title) as u16).min(total.saturating_sub(6) as u16), 1)
                    }
                };
                if selected { crate::frame::focus(frame, theme, row(y), label); }
                click(row(y), Action::Open(index));
            }
        }
    }
    if area.height < HEADER + FOOTER { return; }
    let foot = area.bottom() - FOOTER;
    if focused {
        let detail = match app.rows.get(app.selected) {
            Some(SidebarRow::Session { s, project, .. }) => detail(app, s, project.as_deref()),
            Some(SidebarRow::Project { workspace, .. }) => workspace.path.clone(),
            _ => String::new(),
        };
        put(frame, foot, &[span(&clip(&detail, total), Role::Muted)]);
        put(frame, foot + 1, &crate::sheet::hints(match app.rows.get(app.selected) { Some(SidebarRow::Session { .. }) => "Enter open  t tab  v list", Some(SidebarRow::Project { .. }) => "Enter new  Space fold  v list", Some(SidebarRow::More { .. }) => "Enter more  v list", _ => "Enter fold  v list" }));
    } else {
        put(frame, foot, &split(vec![span("Team", Role::Muted)], "C-x T", Role::Muted, total));
        put(frame, foot + 1, &split(vec![span("All sessions", Role::Muted)], &app.overview.sessions.len().to_string(), Role::Muted, total));
        click(row(foot), Action::Leader('T'));
        click(row(foot + 1), Action::ShowHistory);
    }
}

fn group_closed(app: &App, row: &SidebarRow, index: usize) -> bool {
    let key = awui_view::sidebar_nav::sidebar_key(Some(row), index, &app.rows).unwrap_or_default();
    app.sidebar_folds.contains(&format!("shut:{key}")) && !app.sidebar_folds.contains(&format!("open:{key}"))
}

fn is_open(app: &App, session: &ProjectSession) -> bool {
    app.session.as_ref().and_then(|current| current.value.get("sessionId")).and_then(serde_json::Value::as_str) == Some(&session.id)
}

/// A session's one mark: it asks, it works, it is the chat on screen, or it finished unseen. An idle one has none.
/// Frame time is explicit so tests and snapshots never depend on the blink.
pub fn status(session: &ProjectSession, open: bool, now: i64, reduced_motion: bool, icons: Set) -> (&'static str, Role) {
    if session.asking == Some(true) { (icons.mark(Mark::Waiting), Role::Warn) }
    else if awui_view::session_groups::is_busy(session.status.as_ref()) { (crate::app::activity(reduced_motion, now), Role::Accent) }
    else if open { (icons.mark(Mark::OpenChat), Role::Accent) }
    else if session.unread == Some(true) { (icons.mark(Mark::Unread), Role::Accent) } else { (" ", Role::Muted) }
}

/// Where the selected session runs, for the line under the list.
fn detail(app: &App, session: &ProjectSession, project: Option<&str>) -> String {
    let project = project.map(str::to_owned).unwrap_or_else(|| crate::sidebar_nav::project_of(session, &app.overview));
    let branch = app.overview.checkouts.get(&session.workspace_id).and_then(|value| value.get("branch")).and_then(serde_json::Value::as_str).unwrap_or("");
    [project.as_str(), app.harness_name(&session.harness_id).as_str(), branch].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" · ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::{Terminal, backend::TestBackend};

    fn text(terminal: &Terminal<TestBackend>) -> Vec<String> {
        let buffer = terminal.backend().buffer();
        (0..buffer.area.height).map(|y| (0..buffer.area.width).map(|x| buffer.cell((x, y)).map(|cell| cell.symbol()).unwrap_or(" ")).collect::<String>()).collect()
    }

    #[test]
    fn groups_are_capped_marked_and_every_line_is_its_own_click() {
        let mut sessions = vec![
            serde_json::json!({"id":"open","harnessId":"fake","title":"Open chat","workspaceId":"p","status":"idle","updatedAt":"2026-12-05T00:00:00Z"}),
            serde_json::json!({"id":"ask","harnessId":"fake","title":"Waiting chat","workspaceId":"p","asking":true}),
            serde_json::json!({"id":"run","harnessId":"fake","title":"Running chat","workspaceId":"p","status":"running"}),
        ];
        sessions.extend((0..9).map(|at| serde_json::json!({"id":format!("old{at}"),"harnessId":"fake","title":format!("Old {at}"),"workspaceId":"p"})));
        let overview = serde_json::from_value(serde_json::json!({
            "workspaces":[{"id":"p","path":"/p","name":"Project"},{"id":"q","path":"/q","name":"Other"}], "checkouts":{"p":{"repo":"/p","branch":"feature"}}, "sessions": sessions
        })).expect("overview");
        let mut app = App::new("http://127.0.0.1:9".into(), awui_client::Client::new("http://127.0.0.1:9").unwrap(), overview, crate::shot::theme(false), String::new());
        let mut open = crate::app::fixture_session();
        open.value["sessionId"] = serde_json::json!("open");
        open.value["workspace"] = serde_json::json!({"id":"p","path":"/p","name":"Project"});
        app.set_session_in_tab(open, false);
        app.reduced_motion = true;
        app.icons = crate::icons::Set::Unicode;
        app.show_sidebar(crate::sidebar_nav::View::Projects);
        let mut terminal = Terminal::new(TestBackend::new(32, 30)).expect("terminal");
        terminal.draw(|frame| draw(frame, &app, frame.area(), 1_784_918_400_000)).expect("sidebar");
        let screen = text(&terminal);
        let at = |words: &str| screen.iter().position(|row| row.contains(words)).unwrap_or_else(|| panic!("no {words}: {screen:#?}"));
        assert!(screen[0].starts_with(" awui") && screen[0].ends_with("+ New │"), "{screen:#?}");
        assert!(screen[at("Waiting chat")].starts_with(" ? "), "{screen:#?}");
        assert!(screen[at("Running chat")].starts_with(" * "), "{screen:#?}");
        assert!(screen[at("Open chat")].starts_with(" ● Open chat"), "{screen:#?}");
        assert!(at("more") > at("Project"));
        assert!(screen.iter().all(|row| width(row) == 32), "{screen:#?}");
        // Each drawn session answers its own row, and the rest goes to the history.
        let hits = app.hits.borrow().clone();
        let hit = |row: usize| hits.iter().rev().find(|(area, _)| area.contains((5, row as u16).into())).map(|(_, action)| action.clone());
        let Some(Action::Open(index)) = hit(at("Running chat")) else { panic!("the running row opens") };
        assert_eq!(app.rows[index].session().map(|s| s.id.as_str()), Some("run"));
        assert_eq!(hit(at("more")), Some(Action::ShowHistory));
        // The last row scrolls into view and the first one back to the top.
        let last = app.rows.len() - 1;
        let scroll = scroll_for(&app, last, 0, 10);
        assert!(lines(&app).iter().skip(scroll as usize).take(5).any(|line| *line == Line::Row(last)));
        assert_eq!(scroll_for(&app, 0, scroll, 10), 0);
        // A window too short for any row still has somewhere to scroll to.
        for height in 0..10 { assert!(scroll_for(&app, last, 0, height) > 0); }
    }

    #[test]
    fn cached_line_model_tracks_rows_folds_and_selection() {
        let overview = serde_json::from_value(serde_json::json!({
            "workspaces":[{"id":"p","path":"/p","name":"Project"},{"id":"q","path":"/q","name":"Other"}],
            "sessions": (0..7).map(|i| serde_json::json!({"id":format!("s{i}"),"harnessId":"fake","title":format!("S{i}"),"workspaceId":"p"}))
                .chain([serde_json::json!({"id":"q0","harnessId":"fake","title":"Q0","workspaceId":"q"})]).collect::<Vec<_>>()
        })).unwrap();
        let mut app = App::new("http://127.0.0.1:9".into(), awui_client::Client::new("http://127.0.0.1:9").unwrap(), overview, crate::shot::theme(false), String::new());
        app.show_sidebar(crate::sidebar_nav::View::Projects);
        app.focus = crate::input::Focus::Sessions;
        app.viewport = (60, 20, 12);
        assert_eq!(lines(&app), line_model(&app.rows, false).as_slice());
        assert!(lines(&app).iter().any(|line| matches!(line, Line::More(2))), "{:?}", lines(&app));
        let before = lines(&app).len();
        while !matches!(app.rows.get(app.selected), Some(SidebarRow::Project { current: true, .. })) {
            app.action(Action::Next(0), 20);
        }
        app.action(Action::Space, 20);
        assert!(lines(&app).len() < before);
        assert_eq!(lines(&app), line_model(&app.rows, false).as_slice());
        app.action(Action::Bottom, 20);
        assert_eq!(app.selected, app.rows.len() - 1);
        let scroll = scroll_for(&app, app.selected, 0, 8);
        assert!(lines(&app).iter().skip(scroll as usize).take(5).any(|line| *line == Line::Row(app.selected)));
        app.action(Action::Home, 20);
        assert_eq!(scroll_for(&app, 0, scroll, 8), 0);
    }
}
