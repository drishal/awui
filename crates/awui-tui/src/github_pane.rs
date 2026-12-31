//! Read current branch PR and CI facts. Push and PR creation run on the server, never in the terminal.
//! Shared GithubView and github_words supply server-confirmed status and wording.
use crate::app::{App, PaneKey, WorkView};
use crate::config::Draft;
use crate::text::span;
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
        // The first tick asks GitHub, which can take seconds; the pane says it is reading meanwhile.
        if state.workspace.is_empty() || !app.background { state.refresh(app); }
        state
    }

    pub fn refresh(&mut self, app: &App) {
        if self.workspace.is_empty() { self.error = "Open a project first: GitHub reads the project's branch".into(); return; }
        self.time = Some(std::time::Instant::now());
        let answer = read(&app.client, &self.workspace);
        self.apply(answer);
    }

    fn apply(&mut self, (status, more): Answer) {
        match status {
            Ok(status) => { self.status = Some(status); self.error.clear(); }
            Err(error) => self.error = error,
        }
        let Some((pr, checks)) = more else { return };
        match pr { Ok(pr) => self.pr = pr, Err(error) => self.error = error }
        match checks { Ok(checks) => self.checks = checks, Err(error) => self.error = error }
    }
}

/// The repository's status, then its pull request and checks where GitHub can be asked.
type Answer = (Result<awui_client::GithubStatus, String>, Option<(Result<Option<awui_client::PullRequestRef>, String>, Result<Vec<awui_client::GithubCheck>, String>)>);

fn read(client: &awui_client::Client, workspace: &str) -> Answer {
    let status = client.github_status(workspace).map_err(|error| error.to_string());
    let more = status.as_ref().is_ok_and(|status| status.available).then(|| (client.github_pr(workspace).map_err(|error| error.to_string()), client.github_checks(workspace).map_err(|error| error.to_string())));
    (status, more)
}

pub fn handle(app: &mut App, key: PaneKey) {
    let Some(mut state) = (match app.work_pane.take() { Some(crate::app::WorkPane::Github(state)) => Some(state), other => { app.work_pane = other; None } }) else { return; };
    if state.form.is_some() && matches!(key, PaneKey::Close) { state.form = None; state.error.clear(); }
    else if let Some(mut form) = state.form.take() {
        let mut created = false;
        match key {
            PaneKey::Activate => {
                form.field += 1;
                if form.field == 3 {
                    let title = form.title.text.trim().to_string(); let base = form.base.text.trim().to_string();
                    if title.is_empty() || base.is_empty() { state.error = "A title and target branch are required".into(); form.field = 2; }
                    else {
                        match app.client.github_create_pr(&state.workspace, &title, &base, &form.body.text) {
                            Ok(pull) => { state.noticed = format!("Created the pull request: {}", pull.url); created = true; state.refresh(app); }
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
        if !created { state.form = Some(form); }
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
    let mut page = WorkView::new("GitHub");
    let Some(crate::app::WorkPane::Github(state)) = &app.work_pane else { return page };
    if !state.error.is_empty() { page.note = Some((state.error.clone(), Role::Danger)); }
    else if !state.noticed.is_empty() { page.note = Some((state.noticed.clone(), Role::Ok)); }
    if let Some(form) = &state.form {
        page.title = "New pull request".into();
        page.right = format!("{} of 3", form.field + 1);
        for (at, (label, draft)) in [("Title", &form.title), ("Target branch", &form.base), ("Description", &form.body)].into_iter().enumerate() {
            if at == form.field as usize { page.input(&format!("{label:<14}"), draft, "", None); } else { page.field(label, if draft.text.is_empty() { "–" } else { &draft.text }, Role::Muted); }
        }
        return page.keys(format!("Enter {}   Esc cancel", if form.field >= 2 { "create" } else { "next" }));
    }
    let Some(status) = &state.status else {
        match page.note.take() { Some((note, role)) => { page.say(&note, role); } None => { page.say("Reading the repository's status…", Role::Muted); } }
        return page.keys("r refresh   Esc back");
    };
    let github = awui_view::github::GithubView::from_responses(status, state.pr.as_ref(), &state.checks, status.remote_url.as_deref().is_some_and(|url| url.contains("github.com")));
    if !state.checks.is_empty() { page.right = github.summary.clone(); }
    page.field("Branch", &format!("{}{}", status.branch.as_deref().unwrap_or("no branch"), status.upstream.as_ref().map(|up| format!(" → {up}")).unwrap_or_default()), Role::Text);
    page.field("Upstream", &awui_view::github_words::upstream_words(status.upstream.as_deref(), status.remote_ahead as f64), Role::Text);
    if let Some(reason) = &github.refusal { page.say(reason, Role::Danger); }
    if let Some(pr) = &github.pr {
        page.head(&format!("#{} {}", pr.number.map(|number| number.to_string()).unwrap_or_else(|| "?".into()), pr.title)).right = Some((pr.state.to_string(), Role::Muted));
        page.push(vec![crate::text::Cell { link: Some(pr.url.clone()), ..span(&pr.url, Role::Link) }]);
    }
    page.head("Checks").right = (!state.checks.is_empty()).then(|| (awui_view::github_words::check_words(&state.checks), Role::Muted));
    if state.checks.is_empty() { page.say("No reported checks", Role::Muted); }
    for check in &state.checks {
        let word = match &check.state { awui_client::GithubCheckState::Pass => "pass", awui_client::GithubCheckState::Fail => "fail", awui_client::GithubCheckState::Pending => "pending", awui_client::GithubCheckState::Skipped => "skipped", awui_client::GithubCheckState::Other(state) => state };
        let role = if check.state == awui_client::GithubCheckState::Pass { Role::Ok } else if awui_view::github_words::check_failed(word) { Role::Danger } else { Role::Muted };
        page.push(vec![span(&check.name, Role::Text)]).right = Some((word.into(), role));
    }
    page.keys("p push   n new pull request   r refresh   Esc back")
}

/// Reread the open pane every ten seconds, off the UI thread: each read asks `gh` three times.
pub fn tick(app: &mut App) {
    if app.reading("github") { return; }
    let Some(crate::app::WorkPane::Github(state)) = &mut app.work_pane else { return };
    if state.workspace.is_empty() || state.time.is_some_and(|last| last.elapsed() < std::time::Duration::from_secs(10)) { return; }
    let asked = Some(std::time::Instant::now());
    state.time = asked;
    let (client, workspace) = (app.client.clone(), state.workspace.clone());
    app.later("github", move || read(&client, &workspace), move |app, answer| {
        // One asked for by hand meanwhile is newer.
        if let Some(crate::app::WorkPane::Github(state)) = &mut app.work_pane && state.time == asked { state.apply(answer); }
    });
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pane_opened_in_the_window_is_read_by_its_first_tick() {
        let mut app = App::recorded(serde_json::json!({"items":[],"status":"idle"}));
        app.background = true;
        app.workspace_id = Some("p".into());
        let state = State::open(&mut app);
        assert!(state.time.is_none() && state.error.is_empty(), "opening waits for nothing");
        app.work_pane = Some(crate::app::WorkPane::Github(state));
        tick(&mut app);
        assert!(app.reading("github"));
    }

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
        crate::github_pane::handle(&mut app, PaneKey::Close);
        assert!(matches!(&app.work_pane, Some(crate::app::WorkPane::Github(state)) if state.form.is_none()), "Esc leaves the form for the pane");
    }
}
