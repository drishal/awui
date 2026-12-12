//! The Info pane: this session's context, limits, spend, git and todos, from the
//! snapshot the app already carries plus two explicit GETs (`/api/limits`, the usage
//! report). No percentage is invented: an absent harness figure reads as its own word
//! (`—`, `not reported`), and the capacity mix keeps the reported categories beside the
//! harness's own figure instead of averaging them into one.
use crate::app::{App, PaneKey, WorkView};
use crate::text::{bold, clip, span};
use crate::theme::Role;
use awui_view::usage::UsageLimitsInput;
use awui_view::git_words::{branch_words, counts_line, sync_words_of};
use awui_view::limit_words;
use awui_view::usage::{self, capacity_mix, ContextUsage};
use awui_view::words;
use serde_json::Value;

/// The usage report's range: seven days, the palette's own `Usage { days: 7 }` row.
const USAGE_DAYS: u32 = 7;
/// Rows drawn per limits account, so one noisy harness cannot push the others out.
const MAX_ACCOUNTS: usize = 6;
/// Todo rows drawn before the fold's own cap repeats.
const MAX_TODOS: usize = 12;

#[derive(Clone, Default)]
pub struct State {
    /// The last limits answer. `None` before the first read; `Some` keeps the server's
    /// own accounts and errors, including an empty list.
    limits: Option<UsageLimitsInput>,
    /// The report's totals row, read as the raw JSON the route answers.
    totals: Option<Value>,
    /// The read that failed, if one did; the pane still draws the rest.
    error: String,
}

impl State {
    pub fn open(app: &App) -> Self {
        let mut state = Self::default();
        state.refresh(app);
        state
    }

    /// Two bounded GETs. A failure is one pane's error line, never a notice over the chat.
    pub fn refresh(&mut self, app: &App) {
        match app.client.limits() {
            Ok(value) => {
                match serde_json::from_value::<UsageLimitsInput>(value) {
                    Ok(limits) => self.limits = Some(limits),
                    Err(error) => self.error = format!("limits: {error}"),
                }
            }
            Err(error) => self.error = format!("limits: {error}"),
        }
        match app.client.usage_report(USAGE_DAYS) {
            Ok(report) => self.totals = report.get("totals").cloned(),
            Err(error) => self.error = format!("usage: {error}"),
        }
    }

    fn totals(&self) -> Value { self.totals.clone().unwrap_or_default() }
}

pub fn handle(state: State, app: &App, key: PaneKey) -> Option<State> {
    match key {
        PaneKey::Close | PaneKey::Character('q') => None,
        PaneKey::Character('r') => { let mut state = state; state.refresh(app); state.error.clear(); Some(state) }
        _ => Some(state),
    }
}

/// One label/value row's cells: the label muted and padded, the value in its own role.
fn field(label: &str, value: String, role: Role) -> Vec<crate::text::Cell> {
    vec![span(&format!("{label:<12}", ), Role::Muted), span(&value, role)]
}

pub fn view(state: &State, app: &App) -> WorkView {
    let mut out = Vec::new();
    out.push(crate::view::line(&app.theme, &[bold("Session", Role::Accent)]));

    // Context: the snapshot's own measured inputs. The mix keeps the harness's figure and
    // the reported categories apart; nothing here works a share out that nobody reported.
    let context: Option<ContextUsage> = app.session.as_ref()
        .and_then(|session| session.value.get("context").cloned())
        .and_then(|value| serde_json::from_value(value).ok());
    match context {
        Some(context) => {
            let mix = capacity_mix(&context);
            out.push(crate::view::line(&app.theme, &field("Context",
                format!("{} of {} tokens", usage::short_tokens(mix.filled_tokens), usage::short_tokens(mix.filled_tokens.max(context.window))), Role::Text)));
            out.push(crate::view::line(&app.theme, &field("Window",
                format!("{}% used · {} free", words::js_number_to_string(usage::visible_share(mix.filled_share)), if mix.free_tokens.is_some() { usage::short_tokens(mix.free_tokens.unwrap_or_default()) } else { "—".into() }), role_of_share(mix.filled_share))));
            for part in mix.categories.iter().take(8) {
                out.push(crate::view::line(&app.theme, &field("  ·",
                    format!("{} · {} tokens ({}%)", part.label, usage::short_tokens(part.tokens), words::js_number_to_string(usage::visible_share(part.share))), Role::Muted)));
            }
            if let Some(usage_value) = app.session.as_ref().and_then(|session| session.value.get("usage").cloned())
                .and_then(|value| serde_json::from_value::<usage::SessionUsage>(value).ok()) {
                out.push(crate::view::line(&app.theme, &field("Cache",
                    usage::cache_expiry(&usage_value, crate::app::now_ms().max(0) as f64), Role::Muted)));
            }
        }
        None => out.push(crate::view::line(&app.theme, &field("Context", "This harness has not reported a context window".into(), Role::Muted))),
    }

    // Spend: the report's totals, priced only where the server says a call was priced.
    let totals = state.totals();
    let calls = totals.get("calls").and_then(Value::as_f64).unwrap_or(0.0);
    let unpriced = totals.get("unpriced").and_then(Value::as_f64).unwrap_or(0.0);
    let cost = totals.get("cost").and_then(Value::as_f64).unwrap_or(0.0);
    let tokens_moved = ["input", "cachedInput", "cacheWrite", "output"].iter()
        .map(|key| totals.get(*key).and_then(Value::as_f64).unwrap_or(0.0)).sum::<f64>();
    out.push(crate::view::line(&app.theme, &field("Spend",
        format!("{} tokens · {} · {} calls", usage::short_tokens(tokens_moved),
            usage::dollars(cost, unpriced < calls), words::js_number_to_string(calls)), Role::Text)));

    // Limits: the server's own accounts, worded by the shared limit-words model.
    out.push(crate::view::line(&app.theme, &[bold("Limits", Role::Accent)]));
    match &state.limits {
        Some(limits) if !limits.accounts.is_empty() => {
            for account in limits.accounts.iter().take(MAX_ACCOUNTS) {
                let name = limit_words::account_name(account);
                for window in account.windows.iter().take(4) {
                    let reset = limit_words::resets_in(window.resets_at, crate::app::now_ms().max(0) as f64).unwrap_or_else(|| "no reset reported".into());
                    let role = match limit_words::level(window.used, account.limited).as_str() { "full" => Role::Danger, "warn" => Role::Warn, _ => Role::Ok };
                    out.push(crate::view::line(&app.theme, &field(&clip(&name, 11),
                        format!("{} · {} · {}", limit_words::percent(window.used), window.label, reset), role)));
                }
                if account.windows.is_empty() {
                    let word = if account.limited { "limited; the harness reported no window" } else { "no window reported" };
                    out.push(crate::view::line(&app.theme, &field(&clip(&name, 11), word.into(), if account.limited { Role::Danger } else { Role::Muted })));
                }
            }
        }
        Some(_) => out.push(crate::view::line(&app.theme, &field("Limits", "No subscription limits reported".into(), Role::Muted))),
        None => out.push(crate::view::line(&app.theme, &field("Limits", if state.error.is_empty() { "Reading…".into() } else { state.error.clone() }, Role::Muted))),
    }

    // Git: the dock's route-backed status, so one word never disagrees with the other view.
    out.push(crate::view::line(&app.theme, &[bold("Project", Role::Accent)]));
    match app.dock_git() {
        Some(git) => {
            out.push(crate::view::line(&app.theme, &field("Branch", branch_words(git.branch.as_deref(), git.head.as_deref()), Role::Text)));
            out.push(crate::view::line(&app.theme, &field("Upstream", format!("{} · {}", git.upstream.as_deref().unwrap_or("none: this branch has not been pushed"), sync_words_of(git.upstream.as_deref(), git.ahead, git.behind)), Role::Text)));
            out.push(crate::view::line(&app.theme, &field("Changes", counts_line(git.files.len(), git.counts), if git.counts.conflicts > 0.0 { Role::Danger } else { Role::Text })));
            if let Some(commit) = &git.last_commit {
                out.push(crate::view::line(&app.theme, &field("Last commit", format!("{} · {}", commit.hash, commit.subject), Role::Muted)));
            }
        }
        None => out.push(crate::view::line(&app.theme, &field("Project", "Open a chat first: git status reads its project".into(), Role::Muted))),
    }

    // Todos: the chat's own checklist, in the snapshot's order and states.
    if let Some(folded) = app.folded.as_ref() {
        if !folded.todos.is_empty() {
            out.push(crate::view::line(&app.theme, &[bold("Todos", Role::Accent)]));
            for todo in folded.todos.iter().take(MAX_TODOS) {
                let (mark, role) = if todo.done { ("✓", Role::Ok) } else { ("·", Role::Text) };
                out.push(crate::view::line(&app.theme, &[span(&format!("{mark} "), role), span(&todo.text, role)]));
            }
        }
    }

    let footer = if state.error.is_empty() { "r refresh · Esc close".into() } else { format!("{} · r retry · Esc close", clip(&state.error, 60)) };
    WorkView { title: "Info".into(), rows: out, footer }
}

/// The window share's role, the composer's own 70/90 thresholds.
fn role_of_share(share: f64) -> Role {
    if share >= 90.0 { Role::Danger } else if share >= 70.0 { Role::Warn } else { Role::Text }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn context_reads_reported_figures_and_invents_no_percentage() {
        let app = App::recorded_snapshot(json!({
            "status": "idle", "items": [],
            "context": {"tokens": 33_000.0, "window": 100_000.0, "percent": 33.0,
                "categories": [{"id": "system", "label": "System prompt", "tokens": 4_000.0}]},
            "usage": {"promptCacheExpiresAt": 0.0}
        }));
        let state = State { limits: Some(UsageLimitsInput { accounts: Vec::new(), errors: Vec::new() }), totals: Some(json!({"input": 12_000.0, "cachedInput": 2_000.0, "cacheWrite": 0.0, "output": 400.0, "cost": 0.42, "calls": 3.0, "unpriced": 0.0})), error: String::new() };
        let view = view(&state, &app);
        let text = view.rows.iter().map(|line| line.spans.iter().map(|span| span.content.as_ref()).collect::<String>()).collect::<Vec<_>>().join("\n");
        assert!(text.contains("14k tokens"), "{text}");
        assert!(text.contains("33% used"), "{text}");
        assert!(text.contains("System prompt"), "{text}");
        assert!(text.contains("$0.42"), "{text}");
    }

    #[test]
    fn a_missing_context_window_reads_as_its_own_word() {
        let mut app = App::recorded(json!({"status": "idle", "items": []}));
        app.session = Some(crate::app::fixture_session());
        let view = view(&State::default(), &app);
        let text = view.rows.iter().map(|line| line.spans.iter().map(|span| span.content.as_ref()).collect::<String>()).collect::<Vec<_>>().join("\n");
        assert!(text.contains("has not reported a context window"), "{text}");
    }
}
