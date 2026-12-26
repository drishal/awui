//! The page before a chat has any words: a small centred start with the input in it, or one line for a new chat.
use crate::app::App;
use crate::input::Action;
use crate::sheet::{hints, split};
use crate::text::{bold, span, width};
use crate::theme::Role;
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::widgets::Paragraph;

const RECENT: usize = 4;

/// An open chat nobody has written in yet.
pub fn draw(frame: &mut Frame, app: &App, area: Rect) {
    let text = crate::frame::text(area);
    if area.height < 5 { return; }
    let value = app.session.as_ref().map(|session| &session.value);
    let harness = value.and_then(|value| value.get("harnessId")).and_then(serde_json::Value::as_str).map(|id| app.harness_name(id)).unwrap_or_default();
    let project = value.and_then(|value| value.pointer("/workspace/name")).and_then(serde_json::Value::as_str).unwrap_or("");
    let y = area.y + area.height / 2 - 1;
    for (at, cells) in [vec![bold("New chat", Role::Text)], vec![span(&[harness.as_str(), project].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" · "), Role::Muted)]].into_iter().enumerate() {
        frame.render_widget(Paragraph::new(crate::view::line(&app.theme, &split(cells, "", Role::Muted, text.width as usize))), Rect { y: y + at as u16, height: 1, ..text });
    }
}

/// No chat at all: where a new one would run, the input, and the last few to go back to.
pub fn page(frame: &mut Frame, app: &App, area: Rect) {
    if area.height < 5 { crate::composer::input(frame, app, area, Some("Enter start")); return; }
    let mut recent = app.overview.sessions.iter().collect::<Vec<_>>();
    recent.sort_by_key(|session| std::cmp::Reverse(session.updated_at.as_deref().map(crate::sidebar_nav::parse_iso).unwrap_or(0)));
    let draft = crate::composer::rows(app, 64.min(area.width.saturating_sub(crate::frame::MARGIN) as usize)).clamp(1, 8);
    let shown = recent.len().min(RECENT).min(area.height.saturating_sub(draft + crate::composer::Inset::FULL + 6) as usize) as u16;
    let height = (draft + crate::composer::Inset::FULL + 4 + if shown > 0 { shown + 2 } else { 0 }).min(area.height);
    let wide = (64 + crate::frame::MARGIN).min(area.width);
    // A long draft and a server with no sessions share one top edge.
    let band = Rect::new(area.x + (area.width - wide) / 2, area.y + area.height.saturating_sub(15.max(height)) / 2, wide, height);
    let text = crate::frame::text(band);
    let total = text.width as usize;
    let put = |frame: &mut Frame, y: u16, cells: Vec<crate::text::Cell>| if y < band.bottom() { frame.render_widget(Paragraph::new(crate::view::line(&app.theme, &cells)), Rect { y, height: 1, ..text }); };
    let workspace = app.overview.workspaces.iter().find(|workspace| Some(&workspace.id) == app.workspace_id.as_ref());
    let home = std::env::var("HOME").unwrap_or_default();
    let path = workspace.map(|workspace| workspace.path.strip_prefix(&home).filter(|_| !home.is_empty()).map_or_else(|| workspace.path.clone(), |rest| format!("~{rest}"))).unwrap_or_default();
    let branch = app.dock_git().map(|git| format!("  {}", awui_view::git_words::branch_words(git.branch.as_deref(), git.head.as_deref()))).unwrap_or_default();
    put(frame, band.y, split(vec![bold("awui", Role::Accent)], &format!("{path}{branch}"), Role::Muted, total));
    let input = Rect { y: band.y + 2, height: (draft + crate::composer::Inset::FULL).min(band.height.saturating_sub(2)), ..band };
    crate::composer::input(frame, app, input, Some("Enter start"));
    let mut y = input.bottom() + 1;
    if shown > 0 {
        put(frame, y, split(vec![span("Recent", Role::Muted)], "C-r all sessions", Role::Muted, total));
        app.hits.borrow_mut().push((Rect { y, height: 1, ..text }, Action::ShowHistory));
        y += 1;
        let project = 12.min(total / 4);
        for session in recent.into_iter().take(shown as usize) {
            let name = crate::text::clip(&crate::sidebar_nav::project_of(&crate::sidebar_nav::project_session(session), &app.overview), project);
            let age = crate::sidebar_nav::age(session.updated_at.as_deref(), crate::app::now_ms());
            put(frame, y, split(vec![span(&session.title, Role::Text)], &format!("{name}{}{age:>4}", " ".repeat(project - width(&name))), Role::Muted, total));
            app.hits.borrow_mut().push((Rect { y, height: 1, ..band }, Action::OpenSession(session.id.clone())));
            y += 1;
        }
        y += 1;
    }
    let vim = app.vim.style == crate::vim::KeybindStyle::Vim && app.vim.normal();
    put(frame, y, split(hints(if vim { "o new   i type   SPC actions   ? keys" } else { "C-x n new   C-x s projects   C-k commands   ? keys" }), "", Role::Muted, total));
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::{Terminal, backend::TestBackend};

    #[test]
    fn no_chat_offers_an_input_and_the_newest_sessions_to_open() {
        let mut app = App::recorded(serde_json::json!({"status":"idle","items":[]}));
        app.session = None;
        app.folded = None;
        app.overview.sessions = serde_json::from_value(serde_json::json!((0..6).map(|at| serde_json::json!({"id": format!("s{at}"), "title": format!("Chat {at}"), "harnessId": "pi", "workspaceId": "w", "updatedAt": format!("2026-01-0{}T00:00:00.000Z", at + 1)})).collect::<Vec<_>>())).unwrap();
        let mut terminal = Terminal::new(TestBackend::new(120, 40)).unwrap();
        terminal.draw(|frame| crate::view::draw(frame, &mut app)).unwrap();
        let buffer = terminal.backend().buffer();
        let text = (0..40).map(|y| (0..120).map(|x| buffer.cell((x, y)).unwrap().symbol()).collect::<String>()).collect::<Vec<_>>().join("\n");
        assert!(text.contains("Start a chat…") && text.contains("Enter start"), "{text}");
        assert!(text.find("Chat 5").unwrap() < text.find("Chat 2").unwrap() && !text.contains("Chat 1"), "{text}");
        assert!(app.hits.borrow().iter().any(|(_, action)| *action == Action::OpenSession("s5".into())));
    }
}
