//! What the chat is doing besides its transcript, in at most three plain rows above the input:
//! the run's clock, work beside it, queued prompts, then limits. Nothing here when nothing is going on.
use awui_view::{cold_resume, job_progress, limit_stop};
use ratatui::layout::Rect;
use ratatui::widgets::Paragraph;
use crate::app::App;
use crate::input::Action;
use crate::sheet::{hints, split};
use crate::text::{Cell, bold, span, width};
use crate::theme::Role;

pub struct Row {
    pub mark: &'static str,
    pub role: Role,
    pub label: String,
    pub text: String,
    pub right: String,
    pub click: Action,
}

pub fn lines(app: &App, now_ms: i64) -> Vec<Row> {
    // The typed items and web turns are already folded on change; rebuilding them per frame parsed the whole record again.
    let (Some(session), Some(folded)) = (&app.session, &app.folded) else { return Vec::new() };
    let value = &session.value;
    let now = now_ms as f64;
    let working = app.status().working;
    let mut rows = Vec::new();
    // A request is what the run is waiting for: its own card says so, directly below.
    if working && folded.requests.is_empty() {
        let started = folded.source.last().and_then(|turn| turn.started_at);
        // A quick answer needs no clock: the row settles in with one after a second and a half.
        let clock = started.map(|at| now - at).filter(|took| *took >= 1500.0).map(|took| format!(" {}", awui_view::words::format_duration(took))).unwrap_or_default();
        let doing = folded.turns.last().and_then(|turn| turn.work_after.iter().chain(&turn.process).flat_map(|run| run.steps.iter().rev()).find_map(|step| match step {
            awui_view::model::Step::Tool(call) if matches!(call.status, awui_view::model::Status::Running) => Some(format!("{} {}", crate::turn_cards::verb(call), call.target)),
            _ => None,
        })).unwrap_or_else(|| if folded.compacting { "compacting the context".into() } else { String::new() });
        let vim = app.vim.style == crate::vim::KeybindStyle::Vim;
        rows.push(Row { mark: app.activity(), role: Role::Accent, label: format!("Working{clock}"), text: doing, right: if vim { "C-c stop" } else { "Esc stop" }.into(), click: Action::Stop });
    }
    if let Some(progress) = job_progress::job_progress(&folded.items, working) {
        let line = job_progress::job_line(&progress);
        rows.push(Row { mark: app.activity(), role: Role::Accent, label: "Job".into(), text: line.label, right: line.meta, click: Action::WorkPane(crate::app::WorkPaneKind::Active) });
    }
    for (label, key) in [("Steering", "steering"), ("Queued", "followUp"), ("Queued", "follow_up")] {
        for text in value.pointer(&format!("/queue/{key}")).and_then(serde_json::Value::as_array).into_iter().flatten().filter_map(serde_json::Value::as_str) {
            rows.push(Row { mark: "›", role: Role::Muted, label: label.into(), text: text.split_whitespace().collect::<Vec<_>>().join(" "), right: String::new(), click: Action::None });
        }
    }
    if working { return rows; }
    let limits = value.get("limits").cloned().and_then(|value| serde_json::from_value(value).ok());
    let harness = value.get("harnessId").and_then(serde_json::Value::as_str).unwrap_or("");
    let quiet = value.get("pending").and_then(serde_json::Value::as_array).is_none_or(|pending| pending.is_empty());
    if quiet && let Some(stop) = limit_stop::limit_stop(&folded.items, folded.source_status, limits.as_ref(), harness, now, 0.0, 0.0).filter(|stop| !stop.handled_in(&folded.items)) {
        rows.push(Row { mark: "!", role: Role::Warn, label: "Usage limit reached".into(), text: String::new(), right: stop.resets_at.map(|at| format!("resets {}", clock(at))).unwrap_or_else(|| "reset time unknown".into()), click: Action::WorkPane(crate::app::WorkPaneKind::Info) });
    }
    let cold = cold_resume::cold_resume_hint(&cold_resume::ColdResumeInput {
        last_activity_at: cold_resume::last_activity(&folded.items), usage: value.get("usage").cloned().and_then(|value| serde_json::from_value(value).ok()),
        context_tokens: value.pointer("/context/tokens").and_then(serde_json::Value::as_f64), supports_compact: value.pointer("/capabilities/supportsCompact").and_then(serde_json::Value::as_bool).unwrap_or(false), off: false, now: Some(now),
    }, now);
    if let Some(hint) = cold { rows.push(Row { mark: "·", role: Role::Muted, label: "Cold".into(), text: cold_resume::cold_resume_text(&hint), right: "/compact first".into(), click: Action::None }); }
    rows
}

fn clock(at: f64) -> String {
    // A reset is factual, never an invented timezone. The pure module accepts the host offset when one is configured.
    let seconds = (at / 1000.0).max(0.0) as i64;
    format!("{:02}:{:02} UTC", seconds.rem_euclid(86_400) / 3600, (seconds % 3600) / 60)
}

pub fn draw(frame: &mut ratatui::Frame, app: &App, rows: &[Row], area: Rect) {
    if area.is_empty() { return; }
    let text = crate::frame::text(area);
    let total = text.width as usize;
    for (at, row) in rows.iter().take(area.height as usize).enumerate() {
        let y = area.y + at as u16;
        let hidden = rows.len().saturating_sub(area.height as usize);
        let more = if at + 1 == area.height as usize && hidden > 0 { format!("+{hidden} more") } else { String::new() };
        let mut left = vec![bold(&row.label, if row.role == Role::Muted { Role::Text } else { row.role })];
        if !row.text.is_empty() { left.push(span(&format!("{}{}", " ".repeat(10usize.saturating_sub(width(&row.label)).max(2)), row.text), Role::Muted)); }
        let right = [row.right.as_str(), more.as_str()].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join("   ");
        let mut cells: Vec<Cell> = split(left, &right, Role::Muted, total);
        // A key keeps its own ink: `Esc stop` reads like every other hint.
        if row.click == Action::Stop && more.is_empty() && cells.last().is_some_and(|cell| cell.text == row.right) { cells.pop(); cells.extend(hints(&row.right)); }
        frame.render_widget(Paragraph::new(row.mark).style(crate::text::style(&app.theme, row.role, false)), Rect::new(area.x + 1.min(area.width), y, 1.min(area.width), 1));
        frame.render_widget(Paragraph::new(crate::view::line(&app.theme, &cells)), Rect { y, height: 1, ..text });
        if row.click != Action::None { app.hits.borrow_mut().push((Rect { y, height: 1, ..area }, row.click.clone())); }
    }
}

/// Git uses the actual route response, or a fixture supplied through the snapshot boundary.
impl App {
    pub fn dock_git(&self) -> Option<awui_view::git_words::GitStatus> {
        self.git.clone().or_else(|| self.session.as_ref().and_then(|session| session.value.get("git").cloned()).or_else(|| self.overview.checkouts.get(self.workspace_id.as_deref().unwrap_or("")).cloned()).and_then(|value| serde_json::from_value(value.get("status").cloned().unwrap_or(value)).ok()))
    }

    /// Read the git status on a worker, one read in flight; `tick` applies the answer for the shown chat.
    pub fn refresh_git(&mut self) {
        if self.git_rx.is_some() { return; }
        let Some(session) = &self.session else { self.git = None; return };
        let chat_id = session.chat_id.clone();
        let client = self.client.clone();
        let (sender, receiver) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let status = client.git_status(&chat_id).ok().and_then(|value| serde_json::from_value(value.get("status").cloned().unwrap_or(value)).ok());
            let _ = sender.send((chat_id, status));
        });
        self.git_rx = Some(receiver);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(rows: &[Row]) -> String { rows.iter().map(|row| format!("{} {} {} {}", row.mark, row.label, row.text, row.right)).collect::<Vec<_>>().join("\n") }

    #[test]
    fn queued_prompts_precede_limits_and_a_cold_context() {
        let mut app = App::recorded_snapshot(serde_json::json!({
            "status": "idle", "harnessId": "Claude Code", "capabilities": {"supportsCompact": true},
            "context": {"tokens": 250000, "window": 300000, "percent": 83},
            "workspace": {"path": "/repo"},
            "queue": {"followUp": ["next please"], "steering": ["adjust this"]},
            "items": [{"kind":"user","id":"u","text":"go"}, {"kind":"assistant","id":"stop","text":"","thinking":"","streaming":false,"error":"Rate limit exceeded|1796780000000"}]
        }));
        app.session.as_mut().unwrap().value["usage"] = serde_json::json!({"promptCacheExpiresAt": 0});
        let rows = lines(&app, 1_796_788_000_000);
        let labels = rows.iter().map(|row| row.label.as_str()).collect::<Vec<_>>();
        assert_eq!(labels, ["Steering", "Queued", "Usage limit reached", "Cold"], "{}", text(&rows));
    }

    #[test]
    fn an_idle_chat_has_no_rows_and_a_run_says_what_it_does() {
        let mut app = App::recorded_snapshot(serde_json::json!({"status":"idle", "items":[{"kind":"user","id":"u","text":"go","at":1}]}));
        assert!(lines(&app, 0).is_empty());
        app.session.as_mut().unwrap().value["status"] = "running".into();
        app.recompute(true);
        let rows = lines(&app, 9000);
        assert_eq!((rows.len(), rows[0].right.as_str()), (1, "Esc stop"), "{}", text(&rows));
    }

    #[test]
    fn what_does_not_fit_is_counted_on_the_last_row() {
        use ratatui::{Terminal, backend::TestBackend};
        let app = App::recorded_snapshot(serde_json::json!({"status":"idle", "queue":{"steering":["one","two","three","four"]}, "items":[{"kind":"user","id":"u","text":"go","at":1}]}));
        let mut terminal = Terminal::new(TestBackend::new(60, 3)).unwrap();
        terminal.draw(|frame| draw(frame, &app, &lines(&app, 0), Rect::new(0, 0, 60, 3))).unwrap();
        let row = (0..60).map(|x| terminal.backend().buffer().cell((x, 2)).unwrap().symbol()).collect::<String>();
        assert!(row.starts_with(" › Steering  three") && row.trim_end().ends_with("+1 more"), "{row}");
    }
}
