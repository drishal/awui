//! Read current branch PR and CI facts. Push and PR creation run on the server, never in the terminal.
//! Shared GithubView and github_words supply server-confirmed status and wording.
use crate::app::{App, PaneKey, WorkView};
use crate::config::Draft;
use crate::text::{bold, clip, span};
use crate::theme::Role;

#[derive(Clone, Default)]
pub struct State {
    pub workspace: String,
    pub status: Option<awui_client::GithubStatus>,
    pub pr: Option<awui_client::PullRequestRef>,
    pub checks: Vec<awui_client::GithubCheck>,
    pub noticed: String,
    pub error: String,
    pub form: Option<Form>,
    pub time: Option<std::time::Instant>,
}

#[derive(Clone)]
pub struct Form { pub title: Draft, pub base: Draft, pub body: Draft, pub field: usize }
impl State {
    pub fn open(app: &mut App) -> Self {
        let mut state = State { workspace: app.work_workspace().unwrap_or_default(), status: None, pr: None, checks: Vec::new(), noticed: String::new(), error: String::new(), time: None, form: None };
        state.refresh(app);
        state
    }

    pub fn refresh(&mut self, app: &App) {
        if self.workspace.is_empty() { self.error = "Open a project first: GitHub reads the project's branch".into(); return; }
        self.time = Some(std::time::Instant::now());
        match app.client.github_status(&self.workspace) {
            Ok(status) => { self.status = Some(status); self.error.clear(); }
            Err(error) => self.error = error.to_string(),
        }
        if self.status.as_ref().is_some_and(|status| status.available) {
            match app.client.github_pr(&self.workspace) {
                Ok(pr) => self.pr = pr,
                Err(error) => self.error = error.to_string(),
            }
            match app.client.github_checks(&self.workspace) {
                Ok(checks) => self.checks = checks,
                Err(error) => self.error = error.to_string(),
            }
        }
    }
}

pub fn handle(app: &mut App, key: PaneKey) {
    let Some(mut state) = (match app.work_pane.take() { Some(crate::app::WorkPane::Github(state)) => Some(state), other => { app.work_pane = other; None } }) else { return; };
    if let Some(mut form) = state.form.take() {
        match key {
            PaneKey::Close => {}
            PaneKey::Activate => {
                form.field += 1;
                if form.field == 3 {
                    let title = form.title.text.trim().to_string(); let base = form.base.text.trim().to_string();
                    if title.is_empty() || base.is_empty() { state.error = "A title and target branch are required".into(); form.field = 2; }
                    else {
                        match app.client.github_create_pr(&state.workspace, &title, &base, &form.body.text) {
                            Ok(created) => { state.noticed = format!("Created the pull request: {}", created.url); state.form = None; state.refresh(app); }
                            Err(error) => { state.error = error.to_string(); form.field = 2; }
                        }
                    }
                }
            }
            _ => {
                let draft = match form.field { 0 => &mut form.title, 1 => &mut form.base, _ => &mut form.body };
                match key {
                    PaneKey::Character(ch) => draft.insert(ch), PaneKey::Space => draft.insert(' '),
                    PaneKey::Backspace => draft.backspace(), PaneKey::Delete => draft.delete(),
                    PaneKey::Left => draft.left(), PaneKey::Right => draft.right(), _ => {}
                }
            }
        }
        if state.form.is_none() { state.form = Some(form); }
    } else if matches!(key, PaneKey::Close | PaneKey::Character('q')) { return; }
    else {
        match key {
            PaneKey::Character('r') => state.refresh(app),
            PaneKey::Character('p') => {
                match app.client.github_push(&state.workspace) {
                    Ok(_) => { state.noticed = "Pushed the current branch".into(); state.refresh(app); }
                    Err(error) => state.error = error.to_string(),
                }
            }
            PaneKey::Character('n') => { state.form = Some(Form { title: Draft::default(), base: Draft { text: "main".into(), cursor: 4 }, body: Draft::default(), field: 0 }); }
            _ => {}
        }
    }
    app.work_pane = Some(crate::app::WorkPane::Github(state));
}


pub fn view(app: &App) -> WorkView {
    let mut rows = Vec::new();
    let Some(crate::app::WorkPane::Github(state)) = &app.work_pane else { return WorkView { title: "GitHub".into(), rows, footer: String::new() } };
    if let Some(form) = &state.form {
        let (label, value) = match form.field { 0 => ("Title", &form.title), 1 => ("Target branch", &form.base), _ => ("Description", &form.body) };
        rows.push(crate::view::line(&app.theme, &[bold("New pull request", Role::Accent), span(&format!("  {label}: "), Role::Muted), span(&value.text, Role::Text)]));
        rows.push(crate::view::line(&app.theme, &[span("Enter next · Esc cancel", Role::Muted)]));
        return WorkView { title: "GitHub".into(), rows, footer: String::new() };
    }
    let Some(status) = &state.status else {
        rows.push(crate::view::line(&app.theme, &[span(if state.error.is_empty() { "Reading the repository's status…" } else { &state.error }, Role::Muted)]));
        return WorkView { title: "GitHub".into(), rows, footer: String::new() };
    };
    let github = awui_view::github::GithubView::from_responses(status, state.pr.as_ref(), &state.checks, status.remote_url.as_deref().is_some_and(|url| url.contains("github.com")));
    rows.push(crate::view::line(&app.theme, &[span("Branch     ", Role::Muted), span(&format!("{}{}", status.branch.as_deref().unwrap_or("no branch"), status.upstream.as_ref().map(|up| format!(" → {up}")).unwrap_or_default()), Role::Text)]));
    rows.push(crate::view::line(&app.theme, &[span("Upstream   ", Role::Muted), span(&awui_view::github_words::upstream_words(status.upstream.as_deref(), status.remote_ahead as f64), Role::Text)]));
    rows.push(crate::view::line(&app.theme, &[span("Checks     ", Role::Muted), span(&awui_view::github_words::check_words(&state.checks), Role::Text)]));
    if let Some(reason) = &github.refusal { rows.push(crate::view::line(&app.theme, &[span(reason, Role::Danger)])); }
    if let Some(pr) = &github.pr {
        rows.push(crate::view::line(&app.theme, &[span("Pull request  ", Role::Muted), span(&pr.url, Role::Link)]));
        rows.push(crate::view::line(&app.theme, &[span(&format!("#{} {} · {}", pr.number.map(|number| number.to_string()).unwrap_or_else(|| "?".into()), pr.title, pr.state), Role::Text)]));
    }
    rows.push(crate::view::line(&app.theme, &[span(&github.summary, Role::Muted)]));
    if state.checks.is_empty() { rows.push(crate::view::line(&app.theme, &[span("No reported checks", Role::Muted)])); }
    else { rows.push(crate::view::line(&app.theme, &[bold("Checks", Role::Muted)])); }
    for check in &state.checks {
        let state_word = match &check.state { awui_client::GithubCheckState::Pass => "pass", awui_client::GithubCheckState::Fail => "fail", awui_client::GithubCheckState::Pending => "pending", awui_client::GithubCheckState::Skipped => "skipped", awui_client::GithubCheckState::Other(state) => state };
        rows.push(crate::view::line(&app.theme, &[span(&check.name, Role::Text), span(state_word, if check.state == awui_client::GithubCheckState::Pass { Role::Ok } else if awui_view::github_words::check_failed(state_word) { Role::Danger } else { Role::Warn })]));
    }
    if !state.noticed.is_empty() { rows.push(crate::view::line(&app.theme, &[span(&state.noticed, Role::Ok)])); }
    if !state.error.is_empty() { rows.push(crate::view::line(&app.theme, &[span(&state.error, Role::Danger)])); }
    WorkView { title: "GitHub".into(), rows, footer: clip("p push · n new PR · r refresh · Esc close", 110) }
}

pub fn tick(app: &mut App) -> bool {
    let Some(mut state) = (match app.work_pane.take() { Some(crate::app::WorkPane::Github(state)) => Some(state), other => { app.work_pane = other; None } }) else { return false };
    let mut changed = false;
    if state.time.is_some_and(|last| last.elapsed() >= std::time::Duration::from_secs(10)) { state.refresh(app); changed = true; }
    app.work_pane = Some(crate::app::WorkPane::Github(state));
    changed
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn current_pr_checks_and_new_pr_form_are_shown() {
        let status: awui_client::GithubStatus = serde_json::from_value(serde_json::json!({"available":true,"branch":"topic","upstream":"origin/topic","ahead":2,"remoteBehind":0,"remoteUrl":"https://github.com/example/repo"})).unwrap();
        let pr: awui_client::PullRequestRef = serde_json::from_value(serde_json::json!({"url":"https://github.com/example/repo/pull/42","title":"Audit","state":"OPEN","isDraft":true})).unwrap();
        let checks: Vec<awui_client::GithubCheck> = serde_json::from_value(serde_json::json!([{"name":"lint","state":"fail"},{"name":"unit","state":"pass"}])).unwrap();
        let mut app = crate::app::App::recorded(serde_json::json!({}));
        app.work_pane = Some(crate::app::WorkPane::Github(super::State { status: Some(status), pr: Some(pr), checks, time: Some(std::time::Instant::now()), ..Default::default() }));
        let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(110, 30)).unwrap();
        terminal.draw(|frame| crate::view::draw(frame, &mut app)).unwrap();
        let text = crate::git_pane::screen_text(&terminal);
        assert!(text.contains("GitHub"), "{text}");
        assert!(text.contains("pull/42"), "{text}");
        assert!(text.contains("1/2 checks passing"), "{text}");
        assert!(text.contains("failing: lint"), "{text}");
        crate::github_pane::handle(&mut app, PaneKey::Character('n'));
        terminal.draw(|frame| crate::view::draw(frame, &mut app)).unwrap();
        assert!(crate::git_pane::screen_text(&terminal).contains("New pull request"));
        for ch in "a PR title".chars() { crate::github_pane::handle(&mut app, PaneKey::Character(ch)); }
        terminal.draw(|frame| crate::view::draw(frame, &mut app)).unwrap();
        assert!(crate::git_pane::screen_text(&terminal).contains("a PR title"));
    }
}
