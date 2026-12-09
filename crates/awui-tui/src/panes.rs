//! Full-pane surfaces for delegated work and agents. This is the only shared
//! keyboard router for the new modules; ordinary chat mode remains untouched.
use crate::app::App;
use crate::theme::Role;
use crate::text::style;
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Paragraph};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaneKind { Delegated, Board, Team, Undo }

pub fn handle_key(app: &mut App, event: &crossterm::event::KeyEvent, viewport: usize) -> bool {
    if app.work_pane.is_some() || app.palette.is_some() || app.show_help || app.picker.is_some() || app.leader { return false; }
    use crossterm::event::KeyCode;
    if event.modifiers.contains(crossterm::event::KeyModifiers::CONTROL) && matches!(event.code, KeyCode::Char('x' | 'k' | 'p' | 's' | 'v')) { return false; }
    if app.pane.is_none() { return false; }
    if app.rooms.as_ref().is_some_and(|rooms| rooms.composing) {
        match event.code {
            KeyCode::Esc => { if let Some(rooms) = &mut app.rooms { rooms.composing = false; rooms.submit_ready = false; } }
            KeyCode::Enter => crate::board::send(app),
            KeyCode::Char(character) => { if let Some(rooms) = &mut app.rooms { rooms.draft.push(character); rooms.submit_ready = false; } }
            KeyCode::Backspace => { if let Some(rooms) = &mut app.rooms { rooms.draft.pop(); rooms.submit_ready = false; } }
            _ => {}
        }
        return true;
    }
    if event.code == KeyCode::Esc { close(app); return true; }
    match app.pane {
        Some(PaneKind::Delegated) => delegated_key(app, event),
        Some(PaneKind::Board) if app.rooms.as_ref().is_some_and(|rooms| rooms.open.is_some()) => rooms_key(app, event),
        Some(PaneKind::Board) => board_key(app, event),
        Some(PaneKind::Team) => team_key(app, event),
        Some(PaneKind::Undo) => undo_key(app, event, viewport),
        None => {}
    }
    true
}

pub fn close(app: &mut App) {
    if let Some(rooms) = &mut app.rooms {
        if rooms.composing { rooms.composing = false; rooms.submit_ready = false; return; }
        if rooms.open.is_some() { rooms.open = None; rooms.state = None; rooms.scroll = 0; return; }
    }
    app.pane = None;
    app.pane_delegated = None;
    app.board = None;
    app.rooms = None;
    app.team = None;
    app.undo = None;
}


fn delegated_key(app: &mut App, event: &crossterm::event::KeyEvent) {
    use crossterm::event::KeyCode;
    let Some(pane) = &mut app.pane_delegated else { return };
    if pane.confirming.is_some() {
        if matches!(event.code, KeyCode::Char('y')) { pane.confirming = None; crate::delegated::cancel(app); }
        else { pane.confirming = None; }
        return;
    }
    let count = pane.tasks.as_deref().unwrap_or_default().len();
    match event.code {
        KeyCode::Up | KeyCode::Char('k') => pane.selected = pane.selected.saturating_sub(1),
        KeyCode::Down | KeyCode::Char('j') => pane.selected = (pane.selected + 1).min(count.saturating_sub(1)),
        KeyCode::Home => pane.selected = 0,
        KeyCode::End => pane.selected = count.saturating_sub(1),
        KeyCode::PageUp => pane.scroll = pane.scroll.saturating_sub(10),
        KeyCode::PageDown => pane.scroll = pane.scroll.saturating_add(10),
        KeyCode::Char('x') => pane.confirming = pane.selected(crate::app::now_ms() as f64, |id| id.into()).filter(|row| !row.finished).map(|row| row.title),
        KeyCode::Char('r') => crate::delegated::refresh(app),
        KeyCode::Char('o') => {
            let child = pane.selected(crate::app::now_ms() as f64, |id| id.into()).and_then(|row| row.task.child_chat_id);
            if let Some(child) = child {
                app.pane = None;
                match awui_view::session::Session::open(&app.base, &child) {
                    Ok(session) => app.set_session_in_tab(session, false),
                    Err(error) => app.notice = format!("Could not open the worker's chat: {error}"),
                }
            } else { app.notice = "This worker has no chat of its own yet.".into(); }
        }
        _ => {}
    }
}

fn board_key(app: &mut App, event: &crossterm::event::KeyEvent) {
    use crossterm::event::KeyCode;
    if app.board.as_ref().is_some_and(|board| board.rooms_focus) { rooms_key(app, event); return; }
    let count = crate::board::selected(app).is_some() as usize;
    let cards = crate::board::cards(app);
    let rooms_present = app.rooms.as_ref().is_some_and(|rooms| !rooms.rooms.is_empty());
    let Some(board) = &mut app.board else { return };
    let total = crate::board::for_column(&cards, board.column_id()).len();
    match event.code {
        KeyCode::Tab => if rooms_present { board.rooms_focus = true; },
        KeyCode::Left | KeyCode::Char('h') => board.column = board.column.saturating_sub(1),
        KeyCode::Right | KeyCode::Char('l') => board.column = (board.column + 1).min(2),
        KeyCode::Up | KeyCode::Char('k') => board.cursor = board.cursor.saturating_sub(1),
        KeyCode::Down | KeyCode::Char('j') => board.cursor = (board.cursor + 1).min(total.saturating_sub(1)),
        KeyCode::Char('f') => crate::board::cycle_project(app),
        KeyCode::Char('r') => board.pr = (board.pr + 1) % awui_view::dashboard::PR_FILTERS.len(),
        KeyCode::Enter | KeyCode::Char('o') if count > 0 => crate::board::open_selected(app),
        _ => {}
    }
    crate::board::clamp(app);
}

fn rooms_key(app: &mut App, event: &crossterm::event::KeyEvent) {
    use crossterm::event::KeyCode;
    let Some(rooms) = &mut app.rooms else { return };
    let open = rooms.open.is_some();
    if open {
        let lines = rooms.state.as_ref().map_or(0, |state| state.records.len());
        match event.code {
            KeyCode::Up | KeyCode::Char('k') => rooms.scroll = rooms.scroll.saturating_sub(1),
            KeyCode::Down | KeyCode::Char('j') => rooms.scroll = rooms.scroll.saturating_add(1),
            KeyCode::Home => rooms.scroll = 0,
            KeyCode::End => rooms.scroll = lines as u16,
            KeyCode::PageUp => rooms.scroll = rooms.scroll.saturating_sub(10),
            KeyCode::PageDown => rooms.scroll = rooms.scroll.saturating_add(10),
            KeyCode::Char('m') => { rooms.composing = true; rooms.submit_ready = false; }
            KeyCode::Char('r') => crate::board::open_room(app),
            _ => {}
        }
        return;
    }
    let count = rooms.rooms.len();
    match event.code {
        KeyCode::Tab => if let Some(board) = &mut app.board { board.rooms_focus = false; },
        KeyCode::Up | KeyCode::Char('k') => rooms.selected = rooms.selected.saturating_sub(1),
        KeyCode::Down | KeyCode::Char('j') => rooms.selected = (rooms.selected + 1).min(count.saturating_sub(1)),
        KeyCode::Home => rooms.selected = 0,
        KeyCode::End => rooms.selected = count.saturating_sub(1),
        KeyCode::PageUp => rooms.scroll = rooms.scroll.saturating_sub(10),
        KeyCode::PageDown => rooms.scroll = rooms.scroll.saturating_add(10),
        KeyCode::Enter | KeyCode::Char('o') => crate::board::open_room(app),
        KeyCode::Char('m') if rooms.open.is_some() => { rooms.composing = true; rooms.submit_ready = false; }
        KeyCode::Char('r') => if rooms.open.is_some() { crate::board::open_room(app); } else { crate::board::open(app, true); },
        _ => {}
    }
}

fn team_key(app: &mut App, event: &crossterm::event::KeyEvent) {
    use crossterm::event::KeyCode;
    let rows = crate::team::rows(app);
    let Some(team) = &mut app.team else { return };
    let at = team.selected.min(rows.len().saturating_sub(1));
    let selected = rows.get(at).cloned();
    match event.code {
        KeyCode::Up | KeyCode::Char('k') => team.selected = awui_view::tui_tasks::move_row(rows.len(), at, -1),
        KeyCode::Down | KeyCode::Char('j') => team.selected = awui_view::tui_tasks::move_row(rows.len(), at, 1),
        KeyCode::PageUp => team.selected = awui_view::tui_tasks::move_row(rows.len(), at, -10),
        KeyCode::PageDown => team.selected = awui_view::tui_tasks::move_row(rows.len(), at, 10),
        KeyCode::Home => team.selected = 0,
        KeyCode::End => team.selected = rows.len().saturating_sub(1),
        KeyCode::Left | KeyCode::Char('h') | KeyCode::Right | KeyCode::Char('l') => {
            let open = matches!(event.code, KeyCode::Right | KeyCode::Char('l'));
            if let Some(bot) = selected.map(|row| match row { awui_view::tui_tasks::TeamRow::Bot { bot, .. } | awui_view::tui_tasks::TeamRow::Thread { bot, .. } => bot }) {
                team.folded = awui_view::tui_tasks::team_fold(&team.folded, &awui_view::tui_tasks::team_bot_key(&bot), open);
            }
        }
        KeyCode::Char('r') => crate::team::refresh(app, false),
        KeyCode::Enter => if let Some(row) = selected {
            match row { awui_view::tui_tasks::TeamRow::Bot { .. } => crate::team::toggle(app, &row), awui_view::tui_tasks::TeamRow::Thread { thread, .. } => crate::team::open_thread(app, &thread) }
        },
        _ => {}
    }
    if let Some(team) = &mut app.team { team.selected = team.selected.min(rows.len().saturating_sub(1)); }
}

fn undo_key(app: &mut App, event: &crossterm::event::KeyEvent, _viewport: usize) {
    use crossterm::event::KeyCode;
    let Some(undo) = &mut app.undo else { return };
    match event.code {
        KeyCode::Up | KeyCode::Char('k') => undo.selected = undo.selected.saturating_sub(1),
        KeyCode::Down | KeyCode::Char('j') => undo.selected = (undo.selected + 1).min(undo.files.len().saturating_sub(1)),
        KeyCode::Char(' ') => crate::undo::toggle(app),
        KeyCode::Enter if undo.confirming => crate::undo::restore(app),
        KeyCode::Enter => { undo.confirming = true; }
        KeyCode::Home => undo.selected = 0,
        KeyCode::End => undo.selected = undo.files.len().saturating_sub(1),
        _ => {}
    }
}

pub fn draw(frame: &mut ratatui::Frame, app: &mut App, area: Rect) {
    if let Some(background) = app.theme.background { frame.render_widget(Block::default().style(Style::default().bg(background)), area); }
    match app.pane {
        Some(PaneKind::Delegated) => delegated_draw(frame, app, area),
        Some(PaneKind::Board) if app.rooms.as_ref().is_some_and(|rooms| rooms.open.is_some()) => rooms_draw(frame, app, area),
        Some(PaneKind::Board) => board_draw(frame, app, area),
        Some(PaneKind::Team) => team_draw(frame, app, area),
        Some(PaneKind::Undo) => undo_draw(frame, app, area),
        None => {}
    }
}

fn row(app: &App, text: String, role: Role) -> Line<'static> { Line::from(Span::styled(text, style(&app.theme, role, false))) }

fn delegated_draw(frame: &mut ratatui::Frame, app: &mut App, area: Rect) {
    let (run_count, _, job_count) = crate::delegated::summary(app);
    let mut lines = vec![row(app, "Delegated work   workers · runs · jobs     ↑↓ select · o chat · x cancel · Esc close".into(), Role::Muted)];
    let progress = awui_view::job_progress::job_progress(&crate::delegated::items(app), app.status().working);
    if let Some(progress) = &progress {
        let line = awui_view::job_progress::job_line(progress);
        lines.push(row(app, format!("{} · {}", line.label, line.meta), Role::Accent));
    }
    for item in crate::delegated::items(app) {
        if let awui_view::turns::ChatItem::Tool(tool) = &item {
            let record = awui_view::orchestration_card::ToolResult { name: tool.name.clone(), args: tool.args.clone(), output: tool.output.clone(), truncated: tool.truncated };
            if let Some(card) = awui_view::orchestration_card::orchestration_card(&record, "") {
                lines.push(row(app, card.heading, Role::Link));
                for fact in card.facts { lines.push(row(app, format!("  {fact}"), Role::Muted)); }
                if let Some(log) = card.log { for line in log.lines().take(8) { lines.push(row(app, format!("  {line}"), Role::Muted)); } }
            }
        }
    }
    let jobs = awui_view::jobs::chat_jobs(&crate::delegated::items(app));
    let tasks = app.pane_delegated.as_ref().map_or(0, |pane| pane.tasks.as_ref().map_or(0, Vec::len));
    if let Some(pane) = &app.pane_delegated {
        for (index, task) in pane.rows(crate::app::now_ms() as f64, |id| id.into()).into_iter().enumerate() {
            let marker = if index == pane.selected { "›" } else { " " };
            lines.push(row(app, format!("{marker} {} {} · {} · {}", if task.finished { "✓" } else { "●" }, task.title, task.meta, task.word), if index == pane.selected { Role::Accent } else { Role::Text }));
            if let Some(line) = task.line { lines.push(row(app, format!("    {}", crate::text::clip(&line, area.width.saturating_sub(5) as usize)), Role::Muted)); }
            if let Some(scope) = task.scope { lines.push(row(app, format!("    {scope}"), Role::Muted)); }
            if let Some(guard) = task.guard { lines.push(row(app, format!("    {guard}"), Role::Warn)); }
            if index == pane.selected {
                let text = task.task.result.as_ref().and_then(|result| result.error.as_ref().or(Some(&result.final_text))).or(task.task.activity.as_ref()).or(task.task.asking.as_ref()).filter(|text| !text.is_empty()).map_or("Nothing reported yet.", String::as_str);
                for line in text.lines().take(10) { lines.push(row(app, format!("    {line}"), Role::Text)); }
            }
        }
        if pane.tasks.as_ref().is_some_and(|tasks| tasks.is_empty()) { lines.push(row(app, "This chat has delegated nothing. Its workers appear here when its agent starts one.".into(), Role::Muted)); }
        if let Some(title) = &pane.confirming { lines.push(row(app, format!("Cancel {title}? y confirms · any other key cancels"), Role::Warn)); }
        lines.push(row(app, format!("{} workers · {} agent runs · {} background jobs", tasks, run_count, job_count), Role::Muted));
    }
    for run in awui_view::context_panel::run_entries(&crate::delegated::items(app)) {
        lines.push(row(app, format!("  {} {} · {} · {}", crate::icons::AGENT.of(app.icons), if run.label.is_empty() { run.agent } else { run.label }, run.status, run.activity.unwrap_or_default()), Role::Text));
    }
    let now = crate::app::now_ms() as f64;
    for job in jobs {
        let title = job.get("title").or_else(|| job.get("label")).and_then(serde_json::Value::as_str).unwrap_or(job.id());
        lines.push(row(app, format!("  {} {title} · {} · {} · {}", job.id(), job.status(), job.get("stage").and_then(serde_json::Value::as_str).unwrap_or(""), awui_view::jobs::job_elapsed(&job, now).map(|elapsed| awui_view::turn_time::format_span(elapsed)).unwrap_or_default()), if job.status() == "failed" { Role::Danger } else { Role::Text }));
        for block in crate::delegated::job_blocks(&job) { lines.push(row(app, format!("    {block}"), Role::Muted)); }
        if let Some(progress) = job.get("output").and_then(serde_json::Value::as_str).and_then(awui_view::output_facts::test_progress) {
            lines.push(row(app, format!("    {}/{} tests · {} failed · {}", progress.done, progress.total, progress.failed, progress.current.unwrap_or_default()), if progress.failed > 0.0 { Role::Danger } else { Role::Muted }));
        }
    }
    // This is a full-pane surface; scroll belongs to the whole job/worker list, not the transcript behind it.
    let scroll = app.pane_delegated.as_ref().map_or(0, |pane| pane.scroll);
    lines_widget(frame, area, lines, scroll);
}

fn lines_widget(frame: &mut ratatui::Frame, area: Rect, rows: Vec<Line<'static>>, scroll: u16) { frame.render_widget(Paragraph::new(rows).scroll((scroll, 0)), area); }

fn board_draw(frame: &mut ratatui::Frame, app: &mut App, area: Rect) {
    let board = app.board.as_ref();
    let cards = crate::board::cards(app);
    let mut lines = vec![row(app, format!("Agents   f project: {} · r pull request: {}", app.board.as_ref().and_then(|board| board.project.as_deref()).unwrap_or("every project"), awui_view::dashboard::PR_FILTER_LABELS.get(app.board.as_ref().map_or(0, |board| board.pr)).map_or("", |(_, label)| label)), Role::Muted)];
    for column in awui_view::dashboard::BOARD_COLUMNS {
        let list = crate::board::for_column(&cards, column);
        lines.push(row(app, format!("{} {}", awui_view::dashboard::BOARD_TITLES[column as usize].1, list.len()), Role::Accent));
        for (index, card) in list.iter().enumerate() {
            let active = board.is_some_and(|board| board.column_id() == column && board.cursor == index);
            lines.push(row(app, format!("{} {} {} · {} · {}", if active { "› ●" } else { "  ●" }, card.session.harness_id, crate::board::session_title(&card.session), crate::board::project_name(app, &card.session.workspace_id), card.session.status.as_ref().map_or("settled", |_| "working")), if active { Role::Accent } else if card.session.asking == Some(true) { Role::Warn } else { Role::Text }));
            if let Some(detail) = crate::board::card_detail(&card.session).split('\n').next().filter(|text| !text.is_empty()) { lines.push(row(app, format!("      {detail}"), Role::Muted)); }
            for child in &card.children {
                lines.push(row(app, format!("      └ {} {} · {}", crate::icons::AGENT.of(app.icons), crate::board::session_title(&child), child.lineage.as_ref().and_then(|lineage| lineage.role.clone()).unwrap_or_else(|| "worker".into())), Role::Muted));
            }
        }
        if list.is_empty() { lines.push(row(app, awui_view::dashboard::BOARD_EMPTY[column as usize].1.into(), Role::Muted)); }
    }
    if let Some(card) = crate::board::selected(app) { lines.push(row(app, format!("Selected: {}", crate::board::session_title(&card.session)), Role::Muted)); }
    if let Some(rooms) = &app.rooms {
        lines.push(row(app, "Board rooms   Tab switches cards/rooms · Enter opens a room".into(), Role::Accent));
        for (index, room) in rooms.rooms.iter().enumerate() {
            let active = index == rooms.selected;
            lines.push(row(app, format!("{} {} · {} · {} members · {} waiting · {}", if active { "›" } else { " " }, room.name, room.status, room.member_count, room.pending_count, crate::board::project_name(app, &room.workspace_id)), if active { Role::Accent } else if room.status == "waiting" { Role::Warn } else { Role::Text }));
            if let Some(topic) = room.topic.as_deref().filter(|topic| !topic.is_empty()) { lines.push(row(app, format!("    {topic}"), Role::Muted)); }
        }
        if rooms.rooms.is_empty() { lines.push(row(app, "No rooms are listed.".into(), Role::Muted)); }
    }
    if lines.len() > area.height as usize { lines.push(row(app, "↑↓ card · ←→ column · Enter opens the real session · Esc closes".into(), Role::Muted)); }
    lines_widget(frame, area, lines, 0);
}

fn rooms_draw(frame: &mut ratatui::Frame, app: &mut App, area: Rect) {
    let Some(rooms) = &app.rooms else { return };
    let mut lines = vec![row(app, "Board room   ↑↓ scroll · m compose · r rereads · Esc returns to Agents".into(), Role::Muted)];
    if let Some(state) = &rooms.state {
        lines.push(row(app, format!("{} · {} records · {} queued", state.room.get("name").and_then(serde_json::Value::as_str).unwrap_or(&state.room_id), state.records.len(), state.queued.len()), Role::Accent));
        for record in &state.records {
            match record.get("kind").and_then(serde_json::Value::as_str) {
                Some("user") => { for line in record.get("text").and_then(serde_json::Value::as_str).unwrap_or_default().lines() { lines.push(row(app, format!("❯ {line}"), Role::Accent)); } }
                Some("bot_run") => {
                    let member = awui_view::room_state::find_member(Some(&state.room), record.get("memberId").and_then(serde_json::Value::as_str).unwrap_or_default());
                    lines.push(row(app, format!("{} {} · {}", crate::icons::AGENT.of(app.icons), member.as_ref().and_then(|member| member.get("name")).and_then(serde_json::Value::as_str).unwrap_or("worker"), record.get("status").and_then(serde_json::Value::as_str).unwrap_or("unknown")), Role::Muted));
                    for item in record.get("items").and_then(serde_json::Value::as_array).into_iter().flatten() {
                        if let Some(text) = item.get("text").and_then(serde_json::Value::as_str) { for line in text.lines() { lines.push(row(app, format!("  {line}"), Role::Text)); } }
                        if let Some(output) = item.get("output").and_then(serde_json::Value::as_str).filter(|output| !output.is_empty()) { for line in output.lines().take(8) { lines.push(row(app, format!("  └ {line}"), Role::Muted)); } }
                    }
                }
                Some("notice") => lines.push(row(app, format!("! {}", record.get("text").and_then(serde_json::Value::as_str).unwrap_or("notice")), Role::Warn)),
                Some("consultation") => lines.push(row(app, format!("Consultation · {}", record.get("question").and_then(serde_json::Value::as_str).unwrap_or_default()), Role::Muted)),
                _ => {}
            }
        }
        if let Some(turn) = &state.active_turn { lines.push(row(app, format!("Live turn · {} · {} invocations", turn.get("state").and_then(serde_json::Value::as_str).unwrap_or("unknown"), turn.get("invocationCount").and_then(serde_json::Value::as_f64).unwrap_or(0.0)), Role::Accent)); }
        lines.push(row(app, "m compose · unknown @handles are refused before sending · Esc back to rooms".into(), Role::Muted));
    }
    if rooms.composing {
        lines.push(row(app, format!("Message: {}", rooms.draft.replace('\n', " ↵ ")), Role::Text));
        if rooms.submit_ready { lines.push(row(app, "Enter again posts this message · Esc cancels without sending".into(), Role::Warn)); }
        else { lines.push(row(app, "Enter reviews before posting · Esc cancels without sending".into(), Role::Muted)); }
    }
    let scroll = rooms.scroll;
    lines_widget(frame, area, lines, scroll);
}

fn team_draw(frame: &mut ratatui::Frame, app: &mut App, area: Rect) {
    let mut lines = Vec::new();
    let Some(team) = &app.team else { return };
    if let Some(model) = &team.model { lines.push(row(app, format!("Team   {}   ↑↓ rows · Enter opens/folds · ←→ folds · r rereads · Esc close", awui_view::tui_tasks::team_counts(model)), Role::Muted)); }
    else { lines.push(row(app, "Team   Reading this server's bots and threads…".into(), Role::Muted)); }
    for (index, item) in crate::team::rows(app).into_iter().enumerate() {
        let active = index == team.selected;
        match item {
            awui_view::tui_tasks::TeamRow::Bot { key, bot } => {
                lines.push(row(app, format!("{} {} {} {} · {} {}", if active { "›" } else { " " }, if team.folded.contains(&key) { "▸" } else { "▾" }, bot.name, bot.role.as_deref().map(|role| format!(" · {role}")).unwrap_or_default(), bot.threads.len(), if bot.threads.len() == 1 { "thread" } else { "threads" }), if active { Role::Accent } else { Role::Text }));
                lines.push(row(app, format!("    {}", awui_view::tui_tasks::bot_facts(&bot)), Role::Muted));
            }
            awui_view::tui_tasks::TeamRow::Thread { thread, .. } => {
                let status = if thread.session.asking == Some(true) { "needs you" } else if awui_view::session_groups::is_working(thread.session.status.as_ref()) { "working" } else { "settled" };
                lines.push(row(app, format!("{}    {} {} · {status} · {}", if active { "›" } else { " " }, thread.session.harness_id, awui_view::tui_tasks::thread_name(&thread), awui_view::tui_tasks::thread_facts(&thread)), if active { Role::Accent } else { Role::Text }));
            }
        }
    }
    if team.model.is_some() && crate::team::rows(app).is_empty() { lines.push(row(app, awui_view::team::TEAM_EMPTY_WORDS.into(), Role::Muted)); }
    lines_widget(frame, area, lines, 0);
}

fn undo_draw(frame: &mut ratatui::Frame, app: &mut App, area: Rect) {
    let Some(undo) = &app.undo else { return };
    let mut lines = vec![row(app, format!("Undo file changes from message {} on", undo.turn), Role::Warn)];
    if undo.files.is_empty() { lines.push(row(app, "No file differs from how it was before that message.".into(), Role::Muted)); }
    else {
        lines.push(row(app, "Put these files back as they were before it (the agent is not told):".into(), Role::Text));
        for (index, file) in undo.files.iter().enumerate() {
            let tick = !undo.skipped.contains(&file.path);
            lines.push(row(app, format!("{} [{}] {} · {}", if index == undo.selected { "›" } else { " " }, if tick { "x" } else { " " }, file.path, crate::undo::change_words(&file.change)), if index == undo.selected { Role::Accent } else if !tick { Role::Muted } else if file.change == "delete" { Role::Danger } else { Role::Text }));
        }
    }
    lines.push(row(app, if undo.confirming { format!("Enter again restores {} selected file(s) · Esc cancels the pane", crate::undo::ticked(undo).len()) } else { "↑↓ move · Space tick · Enter reviews restore · Esc closes".into() }, if undo.confirming { Role::Warn } else { Role::Muted }));
    lines_widget(frame, area, lines, undo.scroll);
}

#[cfg(test)]
mod server_tests {
    use super::*;
    use std::io::{Read, Write};

    fn respond(listener: std::net::TcpListener, bodies: Vec<String>) -> Vec<String> {
        let out = bodies.into_iter().filter_map(|body| {
            let (mut socket, _) = listener.accept().expect("scripted accept");
            socket.set_read_timeout(Some(std::time::Duration::from_secs(5))).ok()?;
            let mut request = Vec::new();
            loop {
                let mut part = [0_u8; 4096];
                let bytes = socket.read(&mut part).expect("request read");
                request.extend_from_slice(&part[..bytes]);
                let delimiter = request.windows(4).position(|window| window == b"\r\n\r\n");
                let Some(header_end) = delimiter else { if bytes == 0 || request.len() >= 64_768 { break; } else { continue; } };
                let header = String::from_utf8_lossy(&request[..header_end]);
                let body_len = header.lines().find_map(|line| {
                    let (name, value) = line.split_once(':')?;
                    name.eq_ignore_ascii_case("content-length").then(|| value.trim().parse::<usize>().ok()).flatten()
                }).unwrap_or(0);
                if bytes == 0 || request.len() >= header_end + 4 + body_len || request.len() >= 64_768 { break; }
            }
            let head = String::from_utf8_lossy(&request).to_string();
            let response = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            socket.write_all(response.as_bytes()).ok()?;
            Some(head)
        }).collect::<Vec<_>>();
        out
    }
    #[test]
    fn cancellation_posts_the_selected_worker_once() {
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let reader = std::thread::spawn(move || respond(listener, vec![r#"{"task":{"id":"t1","state":"result_available","outcome":"cancelled"}}"#.into()]));
        let mut app = { let value = serde_json::json!({"status":"idle","items":[]}); let mut app = App::recorded(value.clone()); app.session = Some(awui_view::session::Session::recorded(&base, "recorded", value)); app.client = awui_client::Client::new(&base).unwrap(); app };
        app.base = base;
        app.pane = Some(PaneKind::Delegated);
        app.pane_delegated = Some(crate::delegated::Delegated { tasks:Some(vec![awui_view::delegated_tasks::DelegatedTaskView { id:"t1".into(), title:"Worker".into(), state:"working".into(), ..Default::default() }]), ..Default::default() });
        for key in ['x', 'y'] { handle_key(&mut app, &crossterm::event::KeyEvent::new(crossterm::event::KeyCode::Char(key), crossterm::event::KeyModifiers::NONE), 20); }
        let requests = reader.join().unwrap();
        assert_eq!(requests.len(), 1);
        assert!(requests[0].starts_with("POST /api/chats/recorded/tasks/t1/cancel "), "{}", requests[0]);
        assert!(app.notice.contains("Cancellation requested"), "notice={}", app.notice);
    }

    #[test]
    fn room_messages_carry_resolved_member_ids_not_text_mentions() {
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let snapshot = serde_json::json!({"room":{"id":"r1","name":"Parser review","members":[{"id":"m1","handle":"atlas","enabled":true,"rank":0}]},"records":[],"lastEventId":1});
        let reader = std::thread::spawn(move || respond(listener, vec![r#"{"id":"turn1","state":"queued"}"#.into(), serde_json::to_string(&snapshot).unwrap()]));
        let mut app = { let value = serde_json::json!({"status":"idle","items":[]}); let mut app = App::recorded(value.clone()); app.session = Some(awui_view::session::Session::recorded(&base, "recorded", value)); app.client = awui_client::Client::new(&base).unwrap(); app };
        app.base = base;
        app.pane = Some(PaneKind::Board);
        let initial = serde_json::json!({"room":{"id":"r1","name":"Parser review","members":[{"id":"m1","handle":"atlas","enabled":true,"rank":0}]},"records":[],"lastEventId":1});
        app.rooms = Some(crate::board::Rooms { rooms:vec![awui_view::dashboard::RoomSummary { id:"r1".into(), ..Default::default() }], open:Some("r1".into()), state:awui_view::room_state::apply_events(None, &[serde_json::json!({"type":"snapshot", "snapshot":initial})]), draft:"inspect @atlas".into(), composing:true, submit_ready:true, ..Default::default() });
        handle_key(&mut app, &crossterm::event::KeyEvent::new(crossterm::event::KeyCode::Enter, crossterm::event::KeyModifiers::NONE), 20);
        let requests = reader.join().unwrap();
        assert!(requests[0].starts_with("POST /api/rooms/r1/messages "), "{}", requests[0]);
        assert!(requests[0].contains("\"text\":\"inspect @atlas\""), "{}", requests[0]);
        assert!(requests[0].contains("\"mentions\":[\"m1\"]"), "{}", requests[0]);
        assert!(requests[0].contains("idempotency-key:"), "{}", requests[0]);
    }

    #[test]
    fn a_checkpoint_restore_posts_selected_paths_and_keeps_its_unchecked_ones_out() {
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let reader = std::thread::spawn(move || respond(listener, vec![r#"{"files":[{"path":"src/a.rs","change":"restore"}],"undo":"tree-123"}"#.into(), r#"{"files":[{"path":"src/a.rs","change":"restore"}]}"#.into()]));
        let mut app = { let value = serde_json::json!({"status":"idle","items":[]}); let mut app = App::recorded(value.clone()); app.session = Some(awui_view::session::Session::recorded(&base, "recorded", value)); app.client = awui_client::Client::new(&base).unwrap(); app };
        app.base = base;
        app.pane = Some(PaneKind::Undo);
        app.undo = Some(crate::undo::Undo { turn:4, files:vec![crate::undo::CheckpointFile { path:"src/a.rs".into(), change:"restore".into() }, crate::undo::CheckpointFile { path:"src/b.rs".into(), change:"delete".into() }], skipped:["src/b.rs".into()].into(), confirming:true, ..Default::default() });
        crate::undo::restore(&mut app);
        assert_eq!(app.undo_receipt.as_ref().map(|receipt| receipt.tree.as_str()), Some("tree-123"), "notice={}", app.notice);
        crate::undo::put_back(&mut app);
        let requests = reader.join().unwrap();
        assert!(requests[0].starts_with("POST /api/chats/recorded/checkpoints/4/restore "), "{}", requests[0]);
        assert!(requests[0].contains("\"paths\":[\"src/a.rs\"]"), "{}", requests[0]);
        assert!(!requests[0].contains("src/b.rs"), "{}", requests[0]);
        assert!(requests[1].starts_with("POST /api/chats/recorded/checkpoints/put-back "), "{}", requests[1]);
        assert!(requests[1].contains("\"tree\":\"tree-123\""), "{}", requests[1]);
        assert!(app.undo_receipt.is_none());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen(app: &mut App, width: u16, height: u16) -> String {
        let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(width, height)).unwrap();
        terminal.draw(|frame| crate::view::draw(frame, app)).unwrap();
        let buffer = terminal.backend().buffer();
        (0..buffer.area.height).map(|row| (0..buffer.area.width).map(|col| buffer.cell((col, row)).map(|cell| cell.symbol()).unwrap_or(" ")).collect::<String>()).collect::<Vec<_>>().join("\n")
    }

    #[test]
    fn team_draws_bots_threads_and_refuses_web_only_chats() {
        let model = awui_view::team::build_team(&awui_view::team::BuildTeamInput {
            bots: Some(vec![awui_view::session_groups::BotProfile { id:"bot".into(), name:"Scout".into(), harness_id:Some("fake".into()), role:Some("researcher".into()), ..Default::default() }]),
            sessions: vec![awui_view::session_groups::ProjectSession { id:"thread".into(), title:"Review the parser".into(), harness_id:"fake".into(), workspace_id:"w".into(), bot:Some("bot".into()), ..Default::default() }], ..Default::default()
        });
        let mut app = App::recorded(serde_json::json!({}));
        app.team = Some(crate::team::Team { model:Some(model), ..Default::default() });
        app.pane = Some(PaneKind::Team);
        let text = screen(&mut app, 115, 20);
        assert!(text.contains("Scout  · researcher · 1 thread"), "{text}");
        assert!(text.contains("Review the parser"), "{text}");
        handle_key(&mut app, &crossterm::event::KeyEvent::new(crossterm::event::KeyCode::Enter, crossterm::event::KeyModifiers::NONE), 20);
        assert!(app.team.as_ref().unwrap().folded.contains("bot:bot"));
        let text = screen(&mut app, 115, 14);
        assert!(!text.contains("Review the parser"), "a folded bot hides its thread: {text}");
        let mut thread = app.team.as_ref().unwrap().model.as_ref().unwrap().bots[0].threads[0].clone();
        thread.session.harness_id = "awui".into();
        let harnesses: Vec<awui_client::HarnessStatus> = serde_json::from_value(serde_json::json!([{"id":"awui", "displayName":"Awui", "available":true, "capabilities":{"webOnly":true}, "accent":"link"}])).unwrap();
        let reason = awui_view::tui_tasks::open_thread_reason(&harnesses, &thread);
        assert_eq!(reason.as_deref(), Some("Awui chats open in the web UI"));
    }

    #[test]
    fn a_work_pane_keeps_its_keys_when_another_pane_is_open_under_it() {
        let mut app = App::recorded(serde_json::json!({}));
        app.work_pane = Some(crate::app::WorkPane::Git(crate::git_pane::State { status: Some(awui_view::git_words::GitStatus::default()), ..Default::default() }));
        app.pane = Some(PaneKind::Undo);
        app.undo = Some(crate::undo::Undo::default());
        assert!(!handle_key(&mut app, &crossterm::event::KeyEvent::new(crossterm::event::KeyCode::Esc, crossterm::event::KeyModifiers::NONE), 20));
        assert!(app.undo.is_some());
    }
    #[test]
    fn room_transcript_and_mentions_draw_and_confirm_before_sending() {
        let mut app = App::recorded(serde_json::json!({}));
        app.pane = Some(PaneKind::Board);
        let snapshot = serde_json::json!({"room":{"id":"r1","name":"Parser review","members":[{"id":"m1","handle":"atlas","enabled":true,"rank":0}]},"records":[
            {"kind":"user","id":"u1","seq":1,"text":"please inspect the parser @atlas"},
            {"kind":"bot_run","id":"run1","seq":2,"memberId":"m1","invocationId":"i1","status":"running","items":[{"kind":"assistant","id":"a1","text":"I found the issue","thinking":"","streaming":false}]}
        ]});
        app.rooms = Some(crate::board::Rooms { rooms: vec![Default::default()], open: Some("r1".into()), state: awui_view::room_state::apply_events(None, &[serde_json::json!({"type":"snapshot", "snapshot":snapshot})]), composing: true, draft: "review @atlas".into(), submit_ready: true, ..Default::default() });
        let text = screen(&mut app, 112, 24);
        assert!(text.contains("please inspect the parser @atlas"), "{text}");
        assert!(text.contains("I found the issue"), "{text}");
        assert!(text.contains("Enter again posts"), "{text}");
        handle_key(&mut app, &crossterm::event::KeyEvent::new(crossterm::event::KeyCode::Esc, crossterm::event::KeyModifiers::NONE), 20);
        assert!(!app.rooms.as_ref().unwrap().composing);
        assert_eq!(app.rooms.as_ref().unwrap().draft, "review @atlas");
        for _ in 0..7 { handle_key(&mut app, &crossterm::event::KeyEvent::new(crossterm::event::KeyCode::Down, crossterm::event::KeyModifiers::NONE), 20); }
        assert_eq!(app.rooms.as_ref().unwrap().scroll, 7);
        handle_key(&mut app, &crossterm::event::KeyEvent::new(crossterm::event::KeyCode::Esc, crossterm::event::KeyModifiers::NONE), 20);
        assert!(app.rooms.as_ref().unwrap().open.is_none());
    }

    #[test]
    fn board_rooms_and_undo_draw_their_current_states() {
        let mut app = App::new("http://127.0.0.1:9".into(), awui_client::Client::new("http://127.0.0.1:9").unwrap(), serde_json::from_value(serde_json::json!({
            "workspaces":[{"id":"w","name":"alpha","path":"/tmp/p"}],
            "sessions":[{"id":"s","harnessId":"fake","title":"Needs a review","workspaceId":"w","asking":true,"liveChatId":"parent"}]
        })).unwrap(), crate::theme::Theme::default(), String::new());
        app.board = Some(crate::board::Board::default());
        app.pane = Some(PaneKind::Board);
        app.rooms = Some(crate::board::Rooms { rooms: vec![awui_view::dashboard::RoomSummary { id:"r".into(), name:"Parser".into(), status:"running".into(), workspace_id:"w".into(), member_count:2.0, ..Default::default() }], ..Default::default() });
        let text = screen(&mut app, 110, 27);
        assert!(text.contains("Needs a review"), "{text}");
        assert!(text.contains("Parser"), "{text}");
        app.undo = Some(crate::undo::Undo { turn:2, files:vec![crate::undo::CheckpointFile { path:"src/parser.rs".into(), change:"restore".into() }], ..Default::default() });
        app.pane = Some(PaneKind::Undo);
        let text = screen(&mut app, 110, 14);
        assert!(text.contains("Undo file changes from message 2"), "{text}");
        assert!(text.contains("[x] src/parser.rs · put back"), "{text}");
    }
}
