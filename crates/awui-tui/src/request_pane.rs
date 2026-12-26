//! Server-backed read-only content: a project file, one turn's timing, or usage across chats.
//! The rows are plain text and carry no drawing: the palette shows them today and a work pane can
//! show them unchanged. Nothing here reads a path, a session file, or git from the terminal.
use serde_json::Value;

use crate::app::App;

/// How strongly a row reads; a drawing surface maps these to its own roles.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Normal,
    Muted,
    Heading,
    Good,
    Bad,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub text: String,
    pub tone: Tone,
    /// Flush with the right edge.
    pub right: String,
}

impl Row {
    fn new(text: impl Into<String>, tone: Tone) -> Self { Self { text: text.into(), tone, right: String::new() } }
    fn fact(text: impl Into<String>, right: impl Into<String>) -> Self { Self { text: text.into(), tone: Tone::Normal, right: right.into() } }
}

/// One read-only surface's content. `footer` is the hint a pane shows under the rows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pane {
    pub title: String,
    pub rows: Vec<Row>,
    pub footer: String,
    /// The request or parse that failed, if it did; the rows still carry a readable message.
    pub error: Option<String>,
}

/// The pane's rows on the shared page.
pub fn view(pane: &Pane) -> crate::page::WorkView {
    use crate::theme::Role;
    let mut page = crate::page::WorkView::new(pane.title.clone()).keys(pane.footer.clone());
    for row in &pane.rows {
        let role = match row.tone {
            Tone::Heading => { page.head(&row.text).right = (!row.right.is_empty()).then(|| (row.right.clone(), Role::Muted)); continue }
            Tone::Normal => Role::Text, Tone::Muted => Role::Muted, Tone::Good => Role::Ok, Tone::Bad => Role::Danger,
        };
        page.push(vec![crate::text::span(&row.text, role)]).right = (!row.right.is_empty()).then(|| (row.right.clone(), Role::Muted));
    }
    page
}

impl Pane {
    pub fn failure(title: impl Into<String>, error: impl Into<String>) -> Self {
        let error = error.into();
        Self { title: title.into(), rows: vec![Row::new(error.clone(), Tone::Bad)], footer: "Esc back".into(), error: Some(error) }
    }
}

/// The project file viewer: one of the workspace's own files, bounded by the server's read.
pub fn file(app: &App, path: &str) -> Pane {
    let title = format!("File · {path}");
    let Some(workspace) = crate::conversation_ops::workspace_id(app) else {
        return Pane::failure(title, "This chat names no project, so there is no file to read.");
    };
    let value = match app.client.project_file(&workspace, path) {
        Ok(value) => value,
        Err(error) => return Pane::failure(title, error.to_string()),
    };
    let shown = value.get("path").and_then(Value::as_str).unwrap_or(path);
    let title = format!("File · {shown}");
    let size = value.get("size").and_then(Value::as_u64).unwrap_or(0);
    let lines = value.get("lines").and_then(Value::as_u64).unwrap_or(0);
    let truncated = value.get("truncated").and_then(Value::as_bool).unwrap_or(false);
    let binary = value.get("binary").and_then(Value::as_bool).unwrap_or(false);
    let mut rows = vec![Row::new(
        format!("{lines} lines · {size} bytes · read-only{}", if truncated { " · cut by the server" } else { "" }),
        Tone::Muted,
    )];
    match value.get("text").and_then(Value::as_str) {
        Some(text) if !binary => {
            const MAX_ROWS: usize = 4_000;
            let mut count = 0;
            for (at, line) in text.lines().enumerate() {
                if at >= MAX_ROWS {
                    rows.push(Row::new(format!("… showing the first {MAX_ROWS} lines"), Tone::Muted));
                    break;
                }
                count = at + 1;
                rows.push(Row::new(format!("{:>5}  {line}", at + 1), Tone::Normal));
            }
            if count == 0 {
                rows.push(Row::new("The file is empty.", Tone::Muted));
            }
        }
        _ => rows.push(Row::new("Binary file: the server sends no text for it.", Tone::Muted)),
    }
    Pane { title, rows, footer: "↑↓ scroll   Esc back".into(), error: None }
}

/// Timing of the prompt numbered `through`: the same waterfall rows the browser draws, as words.
pub fn timing(app: &App, through: u64) -> Pane {
    let title = format!("Timing · message {through}");
    let Some(folded) = app.folded.as_ref() else {
        return Pane::failure(title, "Open a chat first.");
    };
    let Some(turn) = folded.source.iter().find(|turn| turn.through as u64 == through && turn.prompt.is_some()) else {
        return Pane::failure(title, format!("No prompt numbered {through} is in this chat."));
    };
    let fall = awui_view::waterfall::turn_waterfall(turn, &serde_json::json!({}), crate::app::now_ms() as f64);
    if fall.rows.is_empty() {
        return Pane::failure(title, "That turn recorded no timed steps.");
    }
    let axis = fall.ticks.iter().map(|tick| tick.label.clone()).collect::<Vec<_>>().join(" · ");
    let mut rows = vec![
        Row::new(format!("0 → {}", awui_view::waterfall::at_label(fall.span)), Tone::Heading),
        Row::new(axis, Tone::Muted),
    ];
    for row in &fall.rows {
        let indent = "  ".repeat(row.depth as usize);
        let text = format!("{indent}{}  {}", awui_view::waterfall::at_label(row.start), awui_view::waterfall::row_name(row));
        rows.push(Row::new(text, if row.failed == Some(true) { Tone::Bad } else if row.running { Tone::Good } else { Tone::Normal }));
    }
    Pane { title, rows, footer: "↑↓ scroll   Esc back".into(), error: None }
}

/// Usage across chats for the last `days` days: totals, harnesses, models and the busiest chats.
pub fn usage(app: &App, days: u32) -> Pane {
    let title = format!("Usage · last {days} days");
    let report = match app.client.usage_report(days) {
        Ok(report) => report,
        Err(error) => return Pane::failure(title, error.to_string()),
    };
    let mut rows = Vec::new();
    let totals = report.get("totals").cloned().unwrap_or_default();
    let scanned = report.get("scanned").and_then(Value::as_u64).unwrap_or(0);
    rows.push(Row::new(format!("{} chats scanned", scanned), Tone::Muted));
    rows.push(Row::new(format!("{} tokens · {} · {}", awui_view::usage::short_tokens(tokens(&totals)), figure(&totals), sessions(&totals)), Tone::Heading));
    let by_harness = report.get("byHarness").and_then(Value::as_array).cloned().unwrap_or_default();
    if !by_harness.is_empty() {
        rows.push(Row::new("By harness", Tone::Heading));
        for harness in &by_harness {
            let id = harness.get("harnessId").and_then(Value::as_str).unwrap_or("?");
            let totals = harness.get("totals").cloned().unwrap_or_default();
            rows.push(Row::fact(id, format!("{} · {}", awui_view::usage::short_tokens(tokens(&totals)), figure(&totals))));
        }
    }
    let by_model = report.get("byModel").and_then(Value::as_array).cloned().unwrap_or_default();
    if !by_model.is_empty() {
        rows.push(Row::new("By model", Tone::Heading));
        for model in by_model.iter().take(12) {
            let name = model.get("model").and_then(Value::as_str).unwrap_or("?");
            let totals = model.get("totals").cloned().unwrap_or_default();
            rows.push(Row::fact(name, format!("{} · {}", awui_view::usage::short_tokens(tokens(&totals)), figure(&totals))));
        }
    }
    let by_day = report.get("byDay").and_then(Value::as_array).cloned().unwrap_or_default();
    if !by_day.is_empty() {
        rows.push(Row::new("By day", Tone::Heading));
        for day in &by_day {
            let label = day.get("day").and_then(Value::as_str).unwrap_or("?");
            let totals = day.get("totals").cloned().unwrap_or_default();
            rows.push(Row::fact(label, awui_view::usage::short_tokens(tokens(&totals))));
        }
    }
    let top = report.get("top").and_then(Value::as_array).cloned().unwrap_or_default();
    if !top.is_empty() {
        rows.push(Row::new("Busiest chats", Tone::Heading));
        for entry in top.iter().take(8) {
            let title = entry.pointer("/session/title").and_then(Value::as_str).unwrap_or("Untitled");
            let totals = entry.get("totals").cloned().unwrap_or_default();
            rows.push(Row::fact(title, awui_view::usage::short_tokens(tokens(&totals))));
        }
    }
    if by_harness.is_empty() && by_model.is_empty() && by_day.is_empty() && top.is_empty() && tokens(&totals) == 0.0 {
        rows.push(Row::new("No calls were recorded in this range.", Tone::Muted));
    }
    Pane { title, rows, footer: "↑↓ scroll   Esc back".into(), error: None }
}

fn tokens(totals: &Value) -> f64 {
    ["input", "cachedInput", "cacheWrite", "output"].iter().map(|key| totals.get(*key).and_then(Value::as_f64).unwrap_or(0.0)).sum()
}

fn figure(totals: &Value) -> String {
    let calls = totals.get("calls").and_then(Value::as_f64).unwrap_or(0.0);
    let unpriced = totals.get("unpriced").and_then(Value::as_f64).unwrap_or(0.0);
    let cost = totals.get("cost").and_then(Value::as_f64).unwrap_or(0.0);
    format!("{} calls · {}", awui_view::words::js_number_to_string(calls), awui_view::usage::dollars(cost, unpriced < calls))
}

fn sessions(totals: &Value) -> String {
    let count = totals.get("sessions").and_then(Value::as_f64).unwrap_or(0.0);
    format!("{} {}", awui_view::words::js_number_to_string(count), if count == 1.0 { "chat" } else { "chats" })
}
