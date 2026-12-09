//! A chat's delegated workers, agent runs and background jobs. The server owns
//! task state and cancellation; this pane reads its already-bounded snapshots.
use crate::app::App;
use awui_view::delegated_tasks::DelegatedTaskView;
use awui_view::tui_tasks::TaskRow;
use awui_view::turns::ChatItem;

#[derive(Default)]
pub struct Delegated {
    pub selected: usize,
    pub scroll: u16,
    pub tasks: Option<Vec<DelegatedTaskView>>,
    pub confirming: Option<String>,
}

impl Delegated {
    pub fn rows(&self, now: f64, harness_name: impl Fn(&str) -> String) -> Vec<TaskRow> { awui_view::tui_tasks::task_rows(self.tasks.as_deref().unwrap_or_default(), now, harness_name) }
    pub fn selected(&self, now: f64, harness_name: impl Fn(&str) -> String) -> Option<TaskRow> { self.rows(now, harness_name).get(self.selected).cloned() }
}

pub fn session_tasks(app: &App) -> Vec<DelegatedTaskView> {
    app.session.as_ref().and_then(|session| session.value.get("delegated")).and_then(serde_json::Value::as_array).into_iter().flatten().filter_map(|task| serde_json::from_value(task.clone()).ok()).collect()
}

pub fn items(app: &App) -> Vec<ChatItem> {
    app.session.as_ref().and_then(|session| session.value.get("items").cloned()).and_then(|items| serde_json::from_value(items).ok()).unwrap_or_default()
}

pub fn refresh(app: &mut App) {
    let tasks = session_tasks(app);
    if let Some(delegated) = &mut app.pane_delegated { delegated.tasks = Some(tasks); }
}

pub fn open(app: &mut App) {
    let (tasks, error) = if let Some(session) = &app.session {
        match app.client.chat_tasks(&session.chat_id) { Ok(tasks) => (Some(tasks.into_iter().filter_map(|task| serde_json::to_value(task).ok()).filter_map(|task| serde_json::from_value(task).ok()).collect()), None), Err(error) => (Some(session_tasks(app)), Some(format!("Could not refresh delegated work: {error}"))) }
    } else { (None, Some("Open a chat first.".into())) };
    if let Some(error) = error { app.notice = error; return; }
    app.pane_delegated = Some(Delegated { tasks, ..Default::default() });
    app.pane = Some(crate::panes::PaneKind::Delegated);
}

pub fn cancel(app: &mut App) {
    let task = app.pane_delegated.as_ref().and_then(|pane| pane.selected(crate::app::now_ms() as f64, |id| id.into())).map(|row| row.task);
    let Some(task) = task else { return };
    if task.state == "result_available" { app.notice = "That worker has finished; there is nothing left to cancel.".into(); return; }
    let Some(session) = &app.session else { return };
    match app.client.cancel_task(&session.chat_id, &task.id) {
        Ok(()) => { app.notice = format!("Cancellation requested for {}", task.title); if let Some(pane) = &mut app.pane_delegated { pane.confirming = None; } refresh(app); },
        Err(error) => app.notice = format!("Could not cancel the worker: {error}"),
    }
}

/// The progress rows under the selected job are read from its actual harness widget.
pub fn job_blocks(job: &awui_view::jobs::ChatJob) -> Vec<String> {
    let Some(widget) = job.get("widget") else { return vec![] };
    let mut lines = Vec::new();
    if let Some(stage) = widget.get("stage").and_then(serde_json::Value::as_str) { lines.push(stage.into()); }
    for block in widget.get("blocks").and_then(serde_json::Value::as_array).into_iter().flatten() {
        let kind = block.get("kind").and_then(serde_json::Value::as_str).unwrap_or_default();
        let word = |name: &str| block.get(name).and_then(serde_json::Value::as_str).unwrap_or_default();
        let value = |name: &str| block.get(name).and_then(serde_json::Value::as_f64).unwrap_or_default();
        match kind {
            "meter" => lines.push(format!("{} {} {:.0}%", word("label"), meter(value("value")), value("value") * 100.0)),
            "text" => lines.push(word("text").into()),
            "stat" | "grid" | "bars" => {
                for item in block.get("items").and_then(serde_json::Value::as_array).into_iter().flatten() {
                    let text = item.get("text").and_then(serde_json::Value::as_str).unwrap_or_default();
                    let label = item.get("label").and_then(serde_json::Value::as_str).unwrap_or_default();
                    lines.push(format!("{text} {label}").trim().into());
                }
            }
            "spark" => {
                let runes = ['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];
                let line = block.get("values").and_then(serde_json::Value::as_array).into_iter().flatten().filter_map(serde_json::Value::as_f64).map(|value| runes[(value.clamp(0.0, 1.0) * 7.0) as usize]).collect::<String>();
                lines.push(line);
            }
            _ => {}
        }
    }
    lines
}

pub fn meter(value: f64) -> String { let filled = (value.clamp(0.0, 1.0) * 10.0).round() as usize; format!("{}{}", "━".repeat(filled), "░".repeat(10 - filled)) }

pub fn summary(app: &App) -> (usize, usize, usize) {
    let items = items(app);
    (awui_view::context_panel::run_entries(&items).len(), app.pane_delegated.as_ref().and_then(|pane| pane.tasks.as_deref()).unwrap_or_default().len(), awui_view::jobs::chat_jobs(&items).len())
}

#[cfg(test)]
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn workers_runs_and_jobs_draw_their_snapshots() {
        let mut app = App::recorded_snapshot(serde_json::json!({
            "status":"idle", "delegated":[{"id":"task-1","parentChatId":"parent","childChatId":"child","title":"Review the parser","harnessId":"fake","state":"working","createdAt":1000}],
            "items":[{"kind":"tool","id":"call","name":"bg_task","category":"command","status":"running","args":"{}","output":"","truncated":false,"summary":"","paths":[],
                "jobs":[{"id":"job-1","kind":"shell","status":"running","label":"npm test","title":"Tests","startedAt":1000,"widget":{"stage":"examples fail","blocks":[{"kind":"meter","value":0.5}]}}],
                "subagents":{"runs":[{"id":"0","agent":"scout","task":"Read code","status":"running"}]}}]
        }));
        app.pane_delegated = Some(Delegated { tasks: Some(session_tasks(&app)), ..Default::default() });
        app.pane = Some(crate::panes::PaneKind::Delegated);
        let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(112, 35)).unwrap();
        terminal.draw(|frame| crate::view::draw(frame, &mut app)).unwrap();
        let buffer = terminal.backend().buffer();
        let screen = (0..buffer.area.height).map(|row| (0..buffer.area.width).map(|col| buffer.cell((col, row)).map(|cell| cell.symbol()).unwrap_or(" ")).collect::<String>()).collect::<Vec<_>>().join("\n");
        assert_eq!(crate::delegated::items(&app).len(), 1, "recorded items remain typed");
        assert!(matches!(&crate::delegated::items(&app)[0], awui_view::turns::ChatItem::Tool(tool) if tool.extra.contains_key("jobs")), "jobs metadata remains typed");
        assert_eq!(summary(&app), (1, 1, 1));
        assert!(screen.contains("Review the parser"), "{screen}");
        assert!(screen.contains("Read code"), "{screen}");
        assert!(screen.contains("Tests"), "{screen}");
        assert!(screen.contains("50%"), "{screen}");
        assert!(screen.contains("examples fail"), "{screen}");
        assert!(screen.contains("━"), "{screen}");
    }

    #[test]
    fn a_confirmation_is_required_before_a_cancel() {
        let mut app = App::recorded(serde_json::json!({"status":"idle"}));
        app.pane = Some(crate::panes::PaneKind::Delegated);
        app.pane_delegated = Some(Delegated { tasks: Some(vec![DelegatedTaskView { id:"ab12".into(), title:"Working".into(), state:"working".into(), ..Default::default() }]), ..Default::default() });
        crate::panes::handle_key(&mut app, &crossterm::event::KeyEvent::new(crossterm::event::KeyCode::Char('x'), crossterm::event::KeyModifiers::NONE), 20);
        assert!(app.pane_delegated.as_ref().unwrap().confirming.is_some());
        crate::panes::handle_key(&mut app, &crossterm::event::KeyEvent::new(crossterm::event::KeyCode::Char('n'), crossterm::event::KeyModifiers::NONE), 20);
        assert!(app.pane_delegated.as_ref().unwrap().confirming.is_none());
    }
}
