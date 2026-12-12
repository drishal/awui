//! The Active work pane: this chat's delegated workers, runs, jobs, side chats, pending
//! questions, review threads, second opinions and comparisons, through the existing
//! awui-client routes the web's ContextPanel uses. One pane, one chat subscribe — no
//! second native harness writer, no live SSE of its own. Targets name what a row opens;
//! nothing here starts a run, answers a request or changes a review.
use crate::app::{App, PaneKey, WorkView};
use crate::text::{bold, clip, span};
use crate::theme::Role;
use awui_view::work::{self, StatusTone, WorkRow, WorkSection, WorkTarget};

/// Rows drawn per section before the fold's server bound repeats.
const MAX_ROWS: usize = 14;

#[derive(Clone, Default)]
pub struct State {
    /// The sections joined from the five route responses, in ContextPanel's order.
    work: work::WorkView,
    /// Sections gathered from the snapshot itself: runs, jobs and questions.
    snapshot: Vec<WorkSection>,
    /// The cursor over every drawn row, flat.
    cursor: usize,
    /// The rows the last `view` produced, so keys route without a second fold.
    drawn: Vec<WorkRow>,
    error: String,
}

impl State {
    pub fn open(app: &mut App) -> Self {
        let mut state = Self { cursor: 0, ..Default::default() };
        state.refresh(app);
        state
    }

    /// Five bounded GETs and one snapshot read. A failed route is one section's absence,
    /// never the pane's whole failure; the error line names the first refusal.
    pub fn refresh(&mut self, app: &mut App) {
        self.error.clear();
        let (tasks, sides, races, opinions, threads, chat_id, workspace_id) = if let Some(session) = app.session.as_ref() {
            let chat_id = session.chat_id.clone();
            let workspace_id = session.value.pointer("/workspace/id").and_then(serde_json::Value::as_str).map(str::to_string).unwrap_or_default();
            (
                app.client.chat_tasks(&chat_id).ok(),
                app.client.side_chats(&chat_id).ok(),
                app.client.races().ok(),
                app.client.second_opinions(&chat_id).ok(),
                app.client.review_threads(&chat_id).ok(),
                chat_id, workspace_id,
            )
        } else {
            (None, None, None, None, None, String::new(), String::new())
        };
        if tasks.is_none() && sides.is_none() && races.is_none() && opinions.is_none() && threads.is_none() && chat_id.is_empty() {
            self.error = "Open a chat first: Active work reads this chat's routes.".into();
        }
        self.work = work::WorkView::from_responses(
            tasks.as_deref().unwrap_or_default(),
            sides.as_deref().unwrap_or_default(),
            races.as_deref().unwrap_or_default(),
            &workspace_id,
            opinions.as_deref().unwrap_or_default(),
            threads.as_deref().unwrap_or_default(),
        );
        self.snapshot = snapshot_sections(app);
        self.cursor = self.cursor.min(self.total_rows().saturating_sub(1));
    }

    fn sections(&self) -> Vec<&WorkSection> {
        self.work.sections.iter().chain(self.snapshot.iter()).collect()
    }

    fn total_rows(&self) -> usize {
        self.sections().iter().map(|section| section.rows.len()).sum()
    }

    fn move_cursor(&mut self, by: i32) {
        let total = self.total_rows();
        if total == 0 { self.cursor = 0; return; }
        self.cursor = (self.cursor as i64 + i64::from(by)).clamp(0, total.saturating_sub(1) as i64) as usize;
    }

    /// What the cursor's row opens. The integrator turns the target into a pane or a
    /// notice; this module grants no action itself.
    pub fn selected(&self) -> Option<&WorkRow> { self.drawn.get(self.cursor) }

    /// The section the cursor's row sits in, for a footer word.
    fn section_of(&self, row: &WorkRow) -> Option<&WorkSection> {
        self.sections().into_iter().find(|section| section.rows.iter().any(|entry| entry.id == row.id))
    }
}

/// Runs, jobs and questions from the snapshot the app already folds — the same pure
/// selectors the web's rail runs over the transcript's items.
fn snapshot_sections(app: &App) -> Vec<WorkSection> {
    let Some(folded) = app.folded.as_ref() else { return Vec::new() };
    let items: Vec<awui_view::turns::ChatItem> = folded.items.clone();
    let mut sections = Vec::new();
    let runs = awui_view::context_panel::run_entries(&items);
    if !runs.is_empty() {
        let rows = runs.iter().rev().take(MAX_ROWS).rev().map(|run| WorkRow {
            id: format!("run:{}", run.key),
            title: if run.label.is_empty() { run.agent.clone() } else { run.label.clone() },
            meta: format!("Agent · {}{}", run.agent, run.activity.as_deref().unwrap_or_default()),
            readout: readout_of(&run.status),
            target: WorkTarget::Chat(app.session.as_ref().map(|session| session.chat_id.clone()).unwrap_or_default()),
            task_id: None, child_chat_id: None, note: None, harness_id: None,
        }).collect::<Vec<_>>();
        sections.push(WorkSection { id: "runs", label: "Subagent runs", count: runs.len(), attention: runs.iter().any(|run| run.failed == Some(true)), rows });
    }
    let jobs = awui_view::context_panel::job_entries(&items);
    if !jobs.is_empty() {
        let rows = jobs.iter().rev().take(MAX_ROWS).rev().map(|job| WorkRow {
            id: format!("job:{}", job.key),
            title: job.label.clone(),
            meta: if job.kind == "shell" { "Shell job".into() } else { "Task job".into() },
            readout: readout_of(&job.status),
            target: WorkTarget::Chat(app.session.as_ref().map(|session| session.chat_id.clone()).unwrap_or_default()),
            task_id: None, child_chat_id: None, note: None, harness_id: None,
        }).collect::<Vec<_>>();
        sections.push(WorkSection { id: "jobs", label: "Background jobs", count: jobs.len(), attention: jobs.iter().any(|job| job.status == "failed"), rows });
    }
    if !folded.requests.is_empty() {
        let rows = folded.requests.iter().map(|request| {
            let noun = match &request.kind {
                awui_view::model::RequestKind::Approval => "Approval",
                awui_view::model::RequestKind::Question { .. } => "Choice",
                awui_view::model::RequestKind::Text { .. } => "Question",
                awui_view::model::RequestKind::Editor => "Editor",
                awui_view::model::RequestKind::Form => "Form",
            };
            WorkRow {
                id: format!("request:{}", request.id),
                title: if request.title.is_empty() { request.subject.clone() } else { request.title.clone() },
                meta: noun.into(),
                readout: work::StatusReadout { tone: StatusTone::Waiting, word: "Needs you" },
                target: WorkTarget::Chat(app.session.as_ref().map(|session| session.chat_id.clone()).unwrap_or_default()),
                task_id: None, child_chat_id: None, note: None, harness_id: None,
            }
        }).collect::<Vec<_>>();
        sections.push(WorkSection { id: "questions", label: "Needs you", count: folded.requests.len(), attention: true, rows });
    }
    sections
}

fn readout_of(status: &str) -> work::StatusReadout {
    match status {
        "running" => work::StatusReadout { tone: StatusTone::Working, word: "Working" },
        "done" => work::StatusReadout { tone: StatusTone::Done, word: "Done" },
        "failed" => work::StatusReadout { tone: StatusTone::Failed, word: "Failed" },
        "stopped" => work::StatusReadout { tone: StatusTone::Quiet, word: "Stopped" },
        "pending" => work::StatusReadout { tone: StatusTone::Waiting, word: "Queued" },
        _ => work::StatusReadout { tone: StatusTone::Quiet, word: "Unknown" },
    }
}

pub fn handle(mut state: State, app: &mut App, key: PaneKey) -> Option<State> {
    match key {
        PaneKey::Close | PaneKey::Character('q') => None,
        PaneKey::Move(by) => { state.move_cursor(if by.abs() > 2 { by * 4 } else { by }); Some(state) }
        PaneKey::NextPage(by) => { state.move_cursor(by * 6); Some(state) }
        PaneKey::Character('j') => { state.move_cursor(1); Some(state) }
        PaneKey::Character('k') => { state.move_cursor(-1); Some(state) }
        PaneKey::Character('r') => { state.refresh(app); Some(state) }
        _ => Some(state),
    }
}

fn tone_role(tone: StatusTone) -> Role {
    match tone {
        StatusTone::Working => Role::Accent,
        StatusTone::Waiting => Role::Warn,
        StatusTone::Done => Role::Ok,
        StatusTone::Failed => Role::Danger,
        StatusTone::Quiet => Role::Muted,
    }
}

pub fn view(state: &State, app: &App) -> WorkView {
    let mut out = Vec::new();
    let mut drawn = Vec::new();
    let sections = state.sections();
    let total_attention = sections.iter().any(|section| section.attention);
    if sections.is_empty() {
        out.push(crate::view::line(&app.theme, &[span(if state.error.is_empty() { "Nothing is running in this chat".into() } else { &state.error }, Role::Muted)]));
    }
    for section in sections {
        out.push(crate::view::line(&app.theme, &[bold(
            &format!("{} · {}{}", section.label, section.count, if section.attention { " · needs you" } else { "" }),
            if section.attention { Role::Warn } else { Role::Accent })]));
        for row in section.rows.iter().take(MAX_ROWS) {
            let selected = drawn.len() == state.cursor;
            out.push(crate::view::line(&app.theme, &[
                span(if selected { "▌" } else { " " }, Role::Accent),
                span(&clip(&row.title, 44), Role::Text),
                span(&format!("  {}", row.meta), Role::Muted),
                span(&format!("  · {}", row.readout.word), tone_role(row.readout.tone)),
            ]));
            drawn.push(row.clone());
        }
    }
    let footer = match state.drawn.get(state.cursor).map(|row| (row, state.section_of(row))) {
        Some((row, _)) => match &row.target {
            WorkTarget::Task(id) => format!("Task {id} · j/k move · r refresh · Esc close"),
            WorkTarget::Chat(id) => format!("Opens chat {id} · j/k move · r refresh · Esc close"),
            WorkTarget::SideChat(id) => format!("Side chat {id} · j/k move · r refresh · Esc close"),
            WorkTarget::Race(id) => format!("Comparison {id} · j/k move · r refresh · Esc close"),
            WorkTarget::Review(id) => format!("Review thread {id} · j/k move · r refresh · Esc close"),
        },
        None => format!("{} · r refresh · Esc close", if total_attention { "work needs you" } else { "no active work" }),
    };
    WorkView { title: "Active work".into(), rows: out, footer: clip(&footer, 120) }
}
