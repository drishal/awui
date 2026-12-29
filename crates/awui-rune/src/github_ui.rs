//! The GitHub pane (`GitHubPanel.tsx`, `github.css`): a work pane beside the chat in the file viewer's slot. A head (the branch
//! mark, "GitHub", the project, refresh and close), then one scroll of cards: the facts (branch, upstream with its Push button,
//! the pull request and a chip for its state, the checks' tally), the checks as rows with a state dot, and the form for a new
//! pull request. Every write (push, create) is one deliberate press; the server's own refusal is shown as it is worded.
//!
//! Under the checks, the PR's watch card: one opt-in watch owned by this chat, and "Offer CI repair" while a check fails,
//! which unfurls the offer to start a separate repair chat. The new-PR form's head carries "Write with <agent>": the chat's
//! own harness, opened read-only and hidden, fills the title and description, and the note says who wrote them.
//!
//! The PR fact's "Guided PR tour" swaps the cards under the facts for the reading guide (`PrTour.tsx`): source first, then
//! tests, generated and mechanical files, one file's diff at a time with Previous and Next, a stale-head warning and an
//! explicit rebuild. It is a reading guide, never a verdict.
//!
//! Under the watch, the project's PR stack (`Stack`): its layers newest first, "Merge stack bottom-up" and whether merged
//! layers' checkouts are archived. The new-PR form folds out "Stack it on another pull request": above #N, or a new stack
//! on the target, with an explicit push. Neither merges or pushes anything by itself.

use awui_api::{ChatSnapshot, GithubStatus, PrWatch, PullRequestRef};
use awui_view::github::{CheckState, GithubView};
use awui_api::PrTourGuide;
use awui_view::pr::{PrDraftResult, PrStackView, PrTourView, PrWatchAction, PrWatchView};
use rune::{Color, El, ScrollSpec, TextEdit, TextStyle, col, el, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, TextArea, TextInput};

use crate::theme::{self, Theme};
use crate::ui::{hairline, icon, icon_button, icons};
use crate::State;
/// SSH and HTTPS remotes use the same friendly host/repository words in the head and refusal note.
fn host_path(url:&str) -> &str {
    let remote=url.split_once("://").map_or(url, |(_,tail)|tail);
    let host=remote.split_once('@').filter(|(user,_)|!user.contains('/')).map_or(remote,|(_,tail)|tail);
    host.trim_end_matches(".git")
}


/// What the pane keeps: the last read, the form, and what is in flight.
pub struct GithubState {
    pub status: Option<GithubStatus>,
    pub view: Option<GithubView>,
    pub error: Option<String>,
    /// Supported non-GitHub host: PR actions are off, but ordinary local push remains available.
    pub foreign_remote: bool,
    /// PR/check read failure, not the non-GitHub informational response.
    pub read_error: bool,
    /// "read", "push" or "create" while a request is out.
    pub busy: Option<&'static str>,
    pub title: TextEdit,
    pub body: TextEdit,
    pub base: TextEdit,
    /// This chat's watch on the branch's PR, as the last read found it (None: not watched, or no PR).
    pub watch: Option<PrWatch>,
    /// The CI repair offer is unfurled under the watch card.
    pub repair_open: bool,
    /// "Written by …" once a writer filled the form; cleared when the form is sent or emptied.
    pub written: Option<String>,
    /// "watch", "unwatch", "draft" or "repair" while one of the PR calls is out (separate from `busy`'s reads and writes).
    pub pr_busy: Option<&'static str>,
    /// The guided tour, while it replaces the cards under the facts.
    pub tour: Option<Tour>,
    /// The project's first PR stack, as the last read found it.
    pub stack: Option<awui_client::PrStack>,
    /// The new-PR form's "Stack it on another pull request" fold, and its fields.
    pub stack_open: bool,
    pub above: TextEdit,
    pub stack_push: bool,
    /// Archive the checkouts of layers that merge (off unless asked, as the web's).
    pub merge_archive: bool,
    /// Ends the "Write with" call in flight: its connection closes and the server stops the hidden writer with it.
    pub draft_stop: Option<awui_client::Interrupter>,
}

/// The reading guide for one PR: the server's guide as a view, the file in view, and what is in flight.
pub struct Tour {
    pub pr: u32,
    pub view: Option<PrTourView>,
    pub position: usize,
    /// "read" for the first read, "rebuild" while the guide is rebuilt from the PR's current head.
    pub loading: Option<&'static str>,
    pub error: Option<String>,
}

/// The guide the stills draw: the recorded fixture the client's tests read.
pub fn sample_tour() -> PrTourGuide {
    serde_json::from_str(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../awui-api/tests/fixtures/pr-tour.json"))).expect("the recorded PR tour")
}

/// What a PR call sends back to the window.
pub enum PrReply {
    Watch(Result<Option<PrWatch>, String>),
    Draft(PrDraftResult),
    Repair(Result<ChatSnapshot, String>),
    /// A tour read for this PR number; `true` when it was a rebuild (which starts the reading over).
    Tour(u32, bool, Result<PrTourGuide, String>),
}

impl Default for GithubState {
    fn default() -> Self {
        GithubState { status: None, view: None, error: None, foreign_remote: false, read_error: false, busy: None, title: TextEdit::new(""), body: TextEdit::new(""), base: TextEdit::new("main"), watch: None, repair_open: false, written: None, pr_busy: None, tour: None, stack: None, stack_open: false, above: TextEdit::new(""), stack_push: false, merge_archive: false, draft_stop: None }
    }
}

/// What a read brings back: the status, the view built from the three routes, this chat's watch on the PR, the project's
/// first stack, and a note a write left (a merge's refusals) to show beside the fresh read.
pub struct GithubRead {
    pub status: GithubStatus,
    pub view: GithubView,
    pub watch: Option<PrWatch>,
    pub stack: Option<awui_client::PrStack>,
    pub note: Option<String>,
    pub foreign_remote: bool,
    pub read_error: bool,
}

/// A read the worker sends back, or the reason it failed.
pub type Read = Result<GithubRead, String>;

/// Read the three routes and fold them into one view, the way the web panel's `refresh` does, then this chat's watch on the
/// PR. A watch list that cannot be read leaves the card offering Watch rather than failing the whole pane.
pub fn read(client: &awui_client::Client, workspace: &str, chat_id: Option<&str>) -> Read {
    let status = client.github_status(workspace).map_err(|e| e.to_string())?;
    if !status.available {
        let view = GithubView::from_responses(&status, None, &[], false);
        return Ok(GithubRead { status, view, watch: None, stack: None, note: None, foreign_remote: false, read_error: false });
    }
    let mut read_error = false;
    let mut foreign_remote = false;
    let mut note = None;
    let checks = match client.github_checks(workspace) {
        Ok(checks) => checks,
        Err(error) => {
            if matches!(&error, awui_client::ApiError::Http { code, .. } if code == "no_github_remote") {
                foreign_remote = true;
            } else {
                read_error = true;
                note = Some(error.to_string());
            }
            Vec::new()
        }
    };
    let pr = match client.github_pr(workspace) {
        Ok(pr) => pr,
        Err(error) => {
            read_error = true;
            note.get_or_insert(error.to_string());
            None
        }
    };
    let view = GithubView::from_responses(&status, pr.as_ref(), &checks, !foreign_remote && !read_error);
    let watch = match (chat_id, view.pr.as_ref(), foreign_remote || read_error) {
        (Some(chat), Some(pr), false) if !pr.url.is_empty() => client.pr_watch_for(chat, &pr.url).ok().flatten(),
        _ => None,
    };
    let stack = if !foreign_remote && !read_error { client.pr_stacks(workspace).ok().and_then(|stacks| stacks.into_iter().next()) } else { None };
    Ok(GithubRead { status, view, watch, stack, note: if foreign_remote { None } else { note }, foreign_remote, read_error })
}

/// The chat's facts the PR cards need, read from its snapshot: whether it has a native session yet (a watch is keyed by
/// it), its harness, and whether that harness can be opened read-only (the writer) or is read-only itself (no repair).
pub struct ChatFacts {
    pub has_session: bool,
    pub harness_id: String,
    pub can_write: bool,
    pub read_only: bool,
}

impl ChatFacts {
    pub fn of(value: &serde_json::Value) -> Self {
        let caps = value.get("capabilities");
        let flag = |name: &str| caps.and_then(|c| c.get(name)).and_then(serde_json::Value::as_bool).unwrap_or(false);
        ChatFacts {
            has_session: value.get("sessionId").and_then(serde_json::Value::as_str).is_some_and(|id| !id.is_empty()),
            harness_id: value.get("harnessId").and_then(serde_json::Value::as_str).unwrap_or("").to_string(),
            can_write: flag("supportsReadOnlyOpen"),
            read_only: flag("readOnlyHarness"),
        }
    }

    /// The stills' chat: a session, Pi, able to write.
    pub fn sample() -> Self {
        ChatFacts { has_session: true, harness_id: "pi".into(), can_write: true, read_only: false }
    }
}

/// What the stills draw with no server: a branch ahead of its upstream, an open PR, three checks.
pub fn sample() -> (GithubStatus, GithubView) {
    let status: GithubStatus = serde_json::from_value(serde_json::json!({
        "available": true, "branch": "rust", "upstream": "origin/rust", "remoteAhead": 3, "remoteBehind": 0, "remoteUrl": "git@github.com:drishal/awui.git"
    }))
    .expect("a sample status");
    let pr: PullRequestRef = serde_json::from_value(serde_json::json!({ "number": 412, "url": "https://github.com/drishal/awui/pull/412", "title": "Port the Rune panes", "state": "OPEN", "isDraft": false }))
        .expect("a sample pull request");
    let checks: Vec<awui_api::GithubCheck> = serde_json::from_value(serde_json::json!([
        { "name": "typecheck", "state": "pass" }, { "name": "e2e (shard 3)", "state": "fail", "link": "https://github.com/drishal/awui/actions/runs/7" }, { "name": "unit", "state": "pending" }
    ]))
    .expect("sample checks");
    let view = GithubView::from_responses(&status, Some(&pr), &checks, true);
    (status, view)
}

/// The stack the stills draw: the recorded fixture the client's tests read.
pub fn sample_stack() -> Option<awui_client::PrStack> {
    let stacks: awui_client::PrStacks = serde_json::from_str(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../awui-api/tests/fixtures/pr-stack.json"))).ok()?;
    stacks.stacks.into_iter().next()
}

/// The facts of the chat the pane belongs to, or the sample's with no server.
fn chat_facts(s: &State) -> ChatFacts {
    s.session.as_ref().map_or_else(ChatFacts::sample, |session| ChatFacts::of(&session.value))
}

pub(crate) fn card(t: &Theme, key: &str, children: Vec<El>) -> El {
    let mut c = col().key(key.to_string()).w_full().radius(12.0).clip_rounded(12.0).fill(crate::context_ui::face(t)).border(1.0, t.hairline());
    for child in children {
        c = c.child(child);
    }
    c
}

fn group_head(t: &Theme, name: &str, count: Option<usize>) -> El {
    let mut r = row().w_full().h(34.0).px(14.0).gap(8.0).center_y().child(text(name.to_string()).font(theme::heading()).color(t.text_2));
    if let Some(n) = count {
        r = r.child(el().grow(1.0)).child(text(format!("{n}")).font(theme::count()).color(t.muted));
    }
    r
}

/// One fact: its name in an 82 px column, then the value and whatever acts on it.
/// Every child stays inside its own row. The divider belongs to the sibling facts column,
/// never to a shorter row's absolute bottom edge.
fn fact(t: &Theme, key: &str, name: &str, value: El, _last: bool) -> El {
    row()
        .key(key.to_string())
        .w_full()
        .min_h(44.0)
        .px(12.0)
        .py(8.0)
        .gap(10.0)
        .center_y()
        .child(row().key(format!("{key}-label")).w(82.0).h(28.0).center_y().child(text(name.to_string()).font(TextStyle::new(12.0, 400.0).lh(28.0)).color(t.muted).grow(1.0)))
        .child(row().key(format!("{key}-value")).grow(1.0).min_w(0.0).min_h(28.0).center_y().child(value))
}

fn facts_card(t: &Theme, facts: Vec<El>) -> El {
    let count = facts.len();
    let mut rows = Vec::new();
    for (index, fact) in facts.into_iter().enumerate() {
        rows.push(fact);
        if index + 1 < count { rows.push(hairline(t).key(format!("github-fact-divider-{index}"))); }
    }
    card(t, "github-facts", rows)
}

fn mono(t: &Theme, v: &str) -> El {
    text(v.to_string()).font(theme::mono_small()).color(t.text).truncate()
}

pub(crate) fn chip(_t: &Theme, word: &str, ink: Color) -> El {
    row().h(20.0).px(8.0).radius(10.0).center_y().fill(ink.alpha(0.16)).child(text(word.to_string()).font(theme::label()).color(ink)).key(format!("chip-{word}"))
}

pub(crate) fn button(s: &State, key: &str, label: &str, variant: ButtonVariant, on: impl Fn(&mut State) + 'static) -> El {
    // The kit's Small is a 20px compact control. Web's `.btn-small` is 28px here.
    let b = Button::new(label.to_string()).variant(variant).control_size(ControlSize::Small).on_press(on).build(&s.kit).key(key.to_string()).h(28.0);
    crate::ripple::on(b, key, 8.0, s.theme.text, 0.12)
}

pub fn invalid_stack_number(text: &str) -> bool {
    let text = text.trim();
    !text.is_empty() && (!text.bytes().all(|byte| byte.is_ascii_digit()) || text.parse::<u32>().map_or(true, |number| number == 0))
}

pub fn form_edit(key: &str, edit: &mut TextEdit) {
    let (limit, numeric) = match key { "title" => (200, false), "body" => (20_000, false), "base" => (120, false), "above" => (5, true), _ => return };
    let replacement = edit.text.chars().filter(|ch| !numeric || ch.is_ascii_digit()).take(limit).collect::<String>();
    if replacement != edit.text { edit.amend_text(replacement.clone()); edit.set_caret(edit.text.len()); }
}

fn field(s: &State, key: &str, label: &str, edit: &TextEdit, set: fn(&mut State) -> &mut TextEdit, placeholder: &str) -> El {
    let t = &s.theme;
    let bound = key.to_owned();
    col()
        .key(format!("field-{key}"))
        .w_full()
        .gap(4.0)
        .child(text(label.to_string()).font(theme::label()).color(t.muted))
        .child(
            row().w_full().min_h(36.0).px(10.0).radius(8.0).center_y().fill(t.hover()).border(1.0, t.hairline()).child(
                TextInput::new(edit).label(label.to_string()).plain().width(None).placeholder(placeholder.to_string()).on_edit(move |s: &mut State| { let edit = set(s); form_edit(bound.as_str(), edit); edit }).build(&s.kit).key(format!("github-{key}")),
            ),
        )
}

/// The description is prose, so it is a growing text area (four rows to ten, then it scrolls) in the same well as the
/// one-line fields, as the web's eight-row textarea is; Enter makes a new line.
fn area_field(s: &State, key: &str, label: &str, edit: &TextEdit, set: fn(&mut State) -> &mut TextEdit, placeholder: &str) -> El {
    let t = &s.theme;
    col()
        .key(format!("field-{key}"))
        .w_full()
        .gap(4.0)
        .child(text(label.to_string()).font(theme::label()).color(t.muted))
        .child(
            row().w_full().px(10.0).py(6.0).radius(8.0).fill(t.hover()).border(1.0, t.hairline()).child(
                TextArea::new(edit)
                    .label(label.to_string())
                    .plain()
                    .width(None)
                    .auto_grow(4, 10)
                    .placeholder(placeholder.to_string())
                    .on_edit(move |s: &mut State| set(s))
                    .build(&s.kit)
                    .key(format!("github-{key}")),
            ),
        )
}

fn body(s: &State) -> El {
    let t = &s.theme;
    let g = &s.github;
    let mut column = col().key("github-body").w_full().px(14.0).py(12.0).gap(10.0);
    let (Some(status), Some(view)) = (&g.status, &g.view) else {
        return column.child(text(g.error.clone().unwrap_or_else(|| if g.busy.is_some() { "Reading GitHub…".into() } else { "Nothing read yet.".into() })).font(theme::small()).color(if g.error.is_some() { t.danger } else { t.muted }).wrap());
    };
    let upstream = match &status.upstream {
        Some(u) => row()
            .grow(1.0)
            .min_w(0.0)
            .gap(8.0)
            .center_y()
            .child(mono(t, u))
            .child(text(if view.remote_ahead == 0 { "up to date".to_string() } else { format!("{} to push", view.remote_ahead) }).font(theme::label()).color(t.muted))
            .child(el().grow(1.0)),
        None => row().grow(1.0).min_w(0.0).child(text("not pushed yet").font(theme::small()).color(t.muted).wrap().min_w(0.0).shrink()),
    };
    let push_label = if g.busy == Some("push") { "Pushing…" } else if status.upstream.is_some() { "Push" } else { "Push and track" };
    // Web's github-upstream wraps its narrow middle before touching the action on the same row.
    // The existing fact's fixed label plus its flexible value must add up to the row's content width.
    let upstream = row().key("upstream-facts").grow(1.0).min_w(0.0).gap(10.0).center_y()
        .child(upstream)
        .child(button(s, "github-push", push_label, ButtonVariant::Outline, |s| s.github_push()).disabled(g.busy.is_some() || !view.can_push));
    let mut facts = vec![
        fact(t, "fact-branch", "Branch", mono(t, view.branch.as_deref().unwrap_or("detached HEAD")), false),
        fact(t, "fact-upstream", "Upstream", upstream, view.pr.is_none() && view.checks.is_empty()),
    ];
    if let Some(pr) = view.pr.as_ref().filter(|_| !g.foreign_remote) {
        let ink = if pr.draft { t.muted } else if pr.state.eq_ignore_ascii_case("merged") { t.thinking } else if pr.state.eq_ignore_ascii_case("closed") { t.danger } else { t.ok };
        let mut value = row().key("pr-facts").grow(1.0).min_w(0.0).gap(8.0).center_y().flex_wrap()
            .child(row().key("pr-number").h(28.0).center_y().child(text(format!("#{}", pr.number.map_or("?".to_string(), |n| n.to_string()))).font(theme::body_medium_13()).color(t.accent)))
            .child(chip(t, &pr.state.to_lowercase(), ink))
            .child(el().key("pr-gap").grow(1.0));
        match pr.number.and_then(|n| u32::try_from(n).ok()) {
            Some(n) if g.tour.is_none() => { value = value.child(button(s, "github-tour", "Guided PR tour", ButtonVariant::Ghost, move |s| s.github_tour(n, false)).disabled(g.read_error || g.busy.is_some())); },
            _ => {},
        };
        facts.push(fact(t, "fact-pr", "Pull request", value, view.checks.is_empty()));
        if !view.checks.is_empty() {
            let failing = view.checks.iter().filter(|c| c.state == CheckState::Fail).count();
            let passed = view.checks.iter().filter(|c| c.state == CheckState::Pass).count();
            let result = if failing > 0 { format!("{failing} failing") } else { "all passing".to_string() };
            let value = text(format!("{result} · {passed}/{} passed", view.checks.len())).font(theme::small()).color(if failing > 0 { t.danger } else { t.ok });
            facts.push(fact(t, "fact-checks", "Checks", value, true));
        }
    } else if status.available {
        facts.push(fact(t, "fact-pr", "Pull request", text("none for this branch").font(theme::small()).color(t.muted), true));
    }
    column = column.child(facts_card(t, facts));
    if let Some(error) = &g.error {
        column = column.child(text(error.clone()).key("github-error").role("alert").font(theme::small()).color(t.danger).wrap());
    }
    // Web's notGitHub note is descriptive, but explicit non-GitHub errors never pollute the alert.
    if g.foreign_remote {
        let remote = status.remote_url.as_deref().map(host_path).unwrap_or("not set");
        column = column.child(text(format!("Pull requests and checks need a GitHub remote; this project's is {remote}. Push still works through git.")).key("github-note").font(theme::small()).color(t.muted).wrap());
    }
    if let Some(reason) = &view.refusal {
        column = column.child(
            row()
                .key("github-note")
                .w_full()
                .gap(8.0)
                .child(el().mt(2.0).child(icon("i", icons::WARNING, 13.0, t.muted)))
                .child(text(format!("{reason} awui never reads those credentials.")).font(theme::small()).color(t.muted).wrap().grow(1.0).min_w(0.0)),
        );
    }
    // The tour stands in for every card below the facts while it is open, as the web's does.
    if let Some(tour) = &g.tour {
        return column.child(tour_card(s, tour));
    }
    if !view.checks.is_empty() {
        let mut rows = vec![group_head(t, "Checks", Some(view.checks.len()))];
        for (i, c) in view.checks.iter().enumerate() {
            let ink = match c.state {
                CheckState::Pass => t.ok,
                CheckState::Fail => t.danger,
                CheckState::Pending => t.warn,
                CheckState::Skipped => t.muted,
            };
            let mut line = row()
                .key(format!("check-{i}"))
                .w_full()
                .h(32.0)
                .px(14.0)
                .gap(10.0)
                .center_y()
                .child(el().size(8.0, 8.0).radius(4.0).fill(ink))
                .child(text(c.name.clone()).font(theme::small()).color(t.text).truncate().grow(1.0).min_w(0.0))
                .child(text(c.detail.clone()).font(theme::label()).color(ink));
            // The web's per-check "View" link (GitHubPanel.tsx): only an http(s) page opens, as a web link does.
            if let Some(link) = c.link.as_deref().filter(|link| link.starts_with("http://") || link.starts_with("https://")) {
                let url = link.to_string();
                line = line.child(
                    text("View")
                        .key(format!("check-view-{i}"))
                        .role("button")
                        .label(format!("View the {} check", c.name))
                        .focusable(true)
                        .font(theme::label())
                        .color(t.link)
                        .hover(t.hover())
                        .on_press(move |st: &mut State, tx: &mut rune::Tx| {
                            if let Err(error) = tx.open_url(&url) {
                                let now = st.now;
                                st.toasts.push("open-link-failed", &format!("Could not open the link: {error}"), crate::toasts::Kind::Danger, now);
                            }
                        }),
                );
            }
            rows.push(line);
        }
        rows.push(el().h(6.0));
        column = column.child(card(t, "github-checks", rows));
    }
    if let Some(pr) = view.pr.as_ref().filter(|pr| !pr.url.is_empty() && !g.foreign_remote) {
        let failing = view.checks.iter().filter(|c| c.state == CheckState::Fail).count();
        column = column.child(watch_card(s, &PrWatchView::for_pr(g.watch.as_ref(), &pr.url, chat_facts(s).has_session), failing));
    }
    if let Some(stack) = g.stack.as_ref().filter(|stack| !stack.layers.is_empty()) {
        column = column.child(stack_card(s, &PrStackView::from_stack(stack)));
    }
    if status.available && view.can_create_pr && !g.foreign_remote && !g.read_error {
        let above = g.above.text.trim().to_string();
        let target = if g.base.text.trim().is_empty() { "the target".to_string() } else { g.base.text.trim().to_string() };
        let ready = !g.title.text.trim().is_empty() && g.busy.is_none() && !g.read_error && g.pr_busy.is_none() && !invalid_stack_number(if g.stack_open { &g.above.text } else { "" }) && if g.stack_open { !above.is_empty() || !g.base.text.trim().is_empty() } else { !g.base.text.trim().is_empty() };
        let words = match (g.busy == Some("create"), g.stack_open) {
            (true, _) => "Creating pull request…".to_string(),
            (false, false) => "Create pull request".to_string(),
            (false, true) if !above.is_empty() => format!("Stack above #{above}"),
            (false, true) => format!("Start a stack on {target}"),
        };
        let create = Button::new(words)
            .variant(ButtonVariant::Contrast)
            .disabled(!ready)
            .on_press(|s: &mut State| if s.github.stack_open { s.github_stack_up() } else { s.github_create() })
            .build(&s.kit)
            .key("github-create")
            .h(34.0);
        let create = crate::ripple::on(create, "github-create", 8.0, t.inverse_fg, 0.20);
        let mut form = col()
            .w_full()
            .px(14.0)
            .pb(14.0)
            .gap(10.0)
            .child(field(s, "title", "Title", &g.title, |s| &mut s.github.title, "What changed, concisely"))
            .child(area_field(s, "body", "Description", &g.body, |s| &mut s.github.body, "Why it matters and how it was verified"));
        // Who wrote the words sits right under them, before the target branch, as the web's note does.
        if let Some(note) = &g.written {
            form = form.child(text(note.clone()).key("github-written").font(theme::label()).color(t.muted).wrap());
        }
        let open = g.stack_open;
        let fold = row()
            .key("stack-fold")
            .role("button")
            .label("Stack it on another pull request")
            .expanded(open)
            .focusable(true)
            .gap(6.0)
            .py(2.0)
            .center_y()
            .on_press(|s: &mut State| s.github.stack_open = !s.github.stack_open)
            .child(el().size(13.0, 13.0).rotate(if open { std::f32::consts::FRAC_PI_2 } else { 0.0 }).rotate_motion(theme::FOLD_TURN).child(icon("stack-chevron", icons::CHEVRON_RIGHT, 13.0, t.muted)))
            .child(text("Stack it on another pull request").font(theme::small()).color(t.text_2));
        let mut form = form.child(field(s, "base", "Into", &g.base, |s| &mut s.github.base, "main")).child(fold);
        if open {
            // The stack's two fields unfurl under the fold on the open spring, and fold away the same way.
            form = form.child(
                col()
                    .key("stack-fields")
                    .w_full()
                    .gap(10.0)
                    .growth(rune::GrowthSpec::default())
                    .transition(rune::Transition::opacity())
                    .child(field(s, "above", "Above #", &g.above, |s| &mut s.github.above, &format!("empty: start a stack on {target}")))
                    .child(labelled_switch(s, "stack-push", g.stack_push, "Push the checked-out branch to origin first", |s| s.github.stack_push = !s.github.stack_push)),
            );
        }
        let form = form
            .child(row().w_full().child(el().grow(1.0)).child(create))
            .child(text("Creating a pull request never pushes or merges; push first so the branch exists on GitHub.").font(theme::label()).color(t.muted).wrap());
        let head = group_head(t, "New pull request", None).child(el().grow(1.0)).child(write_button(s)).pr(10.0);
        column = column.child(card(t, "github-compose", vec![head, form]));
    }
    column
}

/// The reading guide: its heading with the way back, the guidance, then one file at a time (path, place in the order,
/// rebuild), its diff or the server's note, and Previous / Next. A stale guide says so above the file; a bounded one below.
fn tour_card(s: &State, tour: &Tour) -> El {
    let t = &s.theme;
    let loading = tour.loading.is_some();
    let mut heading = col().grow(1.0).min_w(0.0).gap(2.0).child(text("Review guide").font(theme::heading()).color(t.text));
    if let Some(view) = &tour.view {
        heading = heading.child(text(view.summary.clone()).font(theme::label()).color(t.muted).truncate());
    }
    let head = row().w_full().px(14.0).pt(12.0).gap(10.0).items_start().child(heading).child(button(s, "tour-back", "Back to pull request", ButtonVariant::Ghost, |s| s.github.tour = None));
    let mut body = col().w_full().px(14.0).pb(14.0).gap(12.0).child(
        text(tour.view.as_ref().map_or(awui_view::pr::TOUR_GUIDANCE, |v| v.guidance)).font(theme::small()).color(t.muted).wrap(),
    );
    if let Some(error) = &tour.error {
        body = body.child(text(error.clone()).key("tour-error").font(theme::small()).color(t.danger).wrap());
    }
    if let Some(kind) = tour.loading {
        let words = if kind == "rebuild" || tour.view.is_some() { "Rebuilding from the PR's current head…" } else { "Reading the PR diff…" };
        body = body.child(row().key("tour-loading").gap(8.0).center_y().child(crate::indicator::indicator(icon("tour-rays", icons::RAYS, 12.0, t.accent), rune::LoopSpec::rotation(2.6))).child(text(words).font(theme::small()).color(t.muted)));
    }
    if let Some(alert) = tour.view.as_ref().and_then(|v| v.stale_alert) {
        body = body.child(notice(t, "tour-stale", alert, t.info));
    }
    let rebuild = |s: &State, pr: u32| button(s, "tour-rebuild", if loading { "Checking…" } else { "Rebuild from current PR" }, ButtonVariant::Outline, move |s| s.github_tour(pr, true)).opacity(if loading { 0.45 } else { 1.0 });
    match tour.view.as_ref().and_then(|v| v.file(tour.position).map(|f| (v, f))) {
        Some((view, file)) => {
            let count = view.files.len();
            let at = tour.position.min(count.saturating_sub(1));
            let step = row()
                .key("tour-step")
                .w_full()
                .pb(10.0)
                .gap(12.0)
                .center_y()
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(4.0)
                        .child(text(file.path.clone()).font(theme::body_medium_13()).color(t.text).wrap())
                        .child({
                            // A count that is zero says nothing, so only the sides the file changed are shown.
                            let mut line = row().gap(8.0).center_y().child(text(file.progress.clone()).font(theme::label()).color(t.muted));
                            if file.added > 0 {
                                line = line.child(text(format!("+{}", file.added)).font(theme::label()).color(t.ok));
                            }
                            if file.removed > 0 {
                                line = line.child(text(format!("−{}", file.removed)).font(theme::label()).color(t.danger));
                            }
                            line
                        }),
                )
                .child(rebuild(s, tour.pr));
            body = body.child(step).child(hairline(t));
            // One file's diff at a time, keyed by its place so a step replaces the rows with the arrival fade.
            let shown = match &file.diff {
                Some(diff) => {
                    let rows = awui_view::fold::diff_rows(&serde_json::json!({ "diff": diff }));
                    crate::chat_ui::diff(t, &rows)
                }
                None => text(file.note.clone().unwrap_or_else(|| "No text changes to render for this file. Inspect the full file on GitHub.".into())).font(theme::small()).color(t.muted).wrap(),
            };
            body = body.child(el().key(format!("tour-file-{at}")).w_full().transition(rune::Transition::opacity()).child(shown));
            let first = at == 0;
            let last = at + 1 >= count;
            body = body.child(
                row()
                    .key("tour-nav")
                    .gap(8.0)
                    .child(button(s, "tour-prev", "Previous file", ButtonVariant::Outline, |s| s.tour_step(-1)).opacity(if first || loading { 0.45 } else { 1.0 }))
                    .child(button(s, "tour-next", "Next file", ButtonVariant::Outline, |s| s.tour_step(1)).opacity(if last || loading { 0.45 } else { 1.0 })),
            );
        }
        None if tour.view.is_some() => {
            body = body.child(text(tour.view.as_ref().and_then(|v| v.empty_note).unwrap_or("No textual file changes to tour.")).font(theme::small()).color(t.muted).wrap());
            if !loading {
                body = body.child(row().child(rebuild(s, tour.pr)));
            }
        }
        None => {}
    }
    if let Some(note) = tour.view.as_ref().and_then(|v| v.truncation_note) {
        body = body.child(text(note).font(theme::label()).color(t.muted).wrap());
    }
    card(t, "github-tour", vec![head, body]).transition(rune::Transition::opacity())
}

/// A one-line notice in a hue: a faint wash of it, its hairline, the words in the text's own ink.
pub(crate) fn notice(t: &Theme, key: &str, words: &str, hue: Color) -> El {
    row()
        .key(key.to_string())
        .w_full()
        .px(12.0)
        .py(8.0)
        .gap(8.0)
        .radius(8.0)
        .fill(hue.alpha(0.10))
        .border(1.0, hue.alpha(0.35))
        .child(el().mt(2.0).child(icon("n", icons::WARNING, 13.0, hue)))
        .child(text(words.to_string()).font(theme::small()).color(t.text_2).wrap().grow(1.0).min_w(0.0))
}

/// A switch with its words beside it, the pane's stand-in for the web's labelled checkbox; pressing the words flips it too.
pub(crate) fn labelled_switch(s: &State, key: &str, on: bool, label: &str, toggle: fn(&mut State)) -> El {
    let t = &s.theme;
    row()
        .key(format!("{key}-row"))
        .w_full()
        .gap(8.0)
        .center_y()
        .min_w(0.0)
        .child(crate::controls::switch(s, key.to_string(), on, label, toggle))
        .child(text(label.to_string()).font(theme::small()).color(t.text_2).wrap().grow(1.0).min_w(0.0).on_press(toggle))
}

/// The Stack card: what merging bottom-up means, each layer newest first (its number, title, state, the branch it targets,
/// its checks), then "Merge stack bottom-up" with the archive choice beside it.
fn stack_card(s: &State, view: &PrStackView) -> El {
    let t = &s.theme;
    let g = &s.github;
    let mut rows = col().w_full().px(6.0).gap(2.0);
    for (i, layer) in view.layers.iter().enumerate() {
        let ink = match layer.state.as_str() {
            "merged" => t.thinking,
            "closed" => t.danger,
            "draft" => t.muted,
            _ => t.ok,
        };
        let mut r = row()
            .key(format!("stack-layer-{i}"))
            .w_full()
            .min_h(32.0)
            .px(8.0)
            .gap(8.0)
            .radius(8.0)
            .center_y()
            .child(text(layer.number.clone()).font(theme::body_medium_13()).color(t.accent))
            .child(text(layer.title.clone()).font(theme::small()).color(t.text).truncate().grow(1.0).min_w(0.0))
            .child(chip(t, &layer.state, ink))
            .child(text(layer.target.clone()).font(theme::label()).color(t.muted));
        if let Some(checks) = &layer.checks {
            r = r.child(text(checks.clone()).font(theme::label()).color(t.muted));
        }
        rows = rows.child(r);
    }
    let merging = g.busy == Some("merge");
    let ready = view.can_merge && g.busy.is_none();
    let merge = Button::new(if merging { "Merging stack…" } else { "Merge stack bottom-up" })
        .variant(ButtonVariant::Contrast)
        .control_size(ControlSize::Small)
        .on_press(|s: &mut State| s.github_stack_merge())
        .build(&s.kit)
        .key("stack-merge")
        .opacity(if ready || merging { 1.0 } else { 0.45 });
    let body = col()
        .w_full()
        .pb(14.0)
        .gap(10.0)
        .child(text(view.guidance).font(theme::small()).color(t.text_2).wrap().px(14.0))
        .child(rows)
        // The action and its choice stack, as the web's wrapping actions row does in a pane this narrow.
        .child(
            col()
                .w_full()
                .px(14.0)
                .gap(10.0)
                .items_start()
                .child(crate::ripple::on(merge, "stack-merge", 8.0, t.inverse_fg, 0.20))
                .child(labelled_switch(s, "merge-archive", g.merge_archive, "Archive checkouts whose PRs merge", |s| s.github.merge_archive = !s.github.merge_archive)),
        );
    card(t, "github-stack", vec![group_head(t, "Stack", Some(view.layers.len())), body])
}

/// "Write with <agent>": one press asks the chat's own harness, opened read-only in a hidden chat, for a title and a
/// description. While it writes the button says so; a harness that cannot open read-only is offered dimmed, as the web's is.
fn write_button(s: &State) -> El {
    let facts = chat_facts(s);
    let agent = crate::inbox::harness_name(&facts.harness_id);
    let writing = s.github.pr_busy == Some("draft");
    if writing {
        // While it writes, the same button stops it (the web's "Writing… ■"): the turning rays say it is working, the
        // square what a press does.
        let t = &s.theme;
        let b = Button::new("Writing…")
            .variant(ButtonVariant::Ghost)
            .control_size(ControlSize::Small)
            .leading(crate::indicator::indicator(icon("write-rays", icons::RAYS, 12.0, t.accent), rune::LoopSpec::rotation(2.6)))
            .trailing(icon("write-stop", icons::STOP, 12.0, t.text_2))
            .on_press(|s: &mut State| s.github_draft_stop())
            .build(&s.kit)
            .key("github-write")
            .label(format!("Stop {agent} writing the description"));
        return crate::ripple::on(b, "github-write", 8.0, t.text, 0.12);
    }
    let label = format!("Write with {agent}");
    let ready = facts.can_write && s.github.busy.is_none() && s.github.pr_busy.is_none();
    button(s, "github-write", &label, ButtonVariant::Ghost, |s| s.github_draft()).opacity(if ready { 1.0 } else { 0.45 }).label(if facts.can_write {
        format!("{agent} reads this branch's commits and diff, and this chat, in a hidden read-only chat")
    } else {
        format!("{agent} cannot be opened read-only, so it cannot write unattended")
    })
}

/// The PR's watch card (`Watch this PR`): what the watch does, the one action, its delivery count and last refusal, and
/// "Offer CI repair" while a check fails. The offer unfurls in place on the open spring; starting it opens the new chat.
fn watch_card(s: &State, view: &PrWatchView, failing: usize) -> El {
    let t = &s.theme;
    let g = &s.github;
    let busy = g.pr_busy.is_some();
    let mut body = col().w_full().px(14.0).pb(14.0).gap(10.0).child(text(view.status_line.clone()).font(theme::small()).color(t.text_2).wrap());
    if let Some(error) = &view.last_error {
        body = body.child(text(format!("Last read refused: {error}")).key("watch-error").font(theme::label()).color(t.warn).wrap());
    }
    let mut actions = row().w_full().gap(8.0).center_y();
    actions = match view.action {
        PrWatchAction::WaitForSession => actions.child(text(view.action_text).font(theme::small()).color(t.muted).wrap().grow(1.0).min_w(0.0)),
        PrWatchAction::Watch => actions.child(button(s, "watch-pr", if g.pr_busy == Some("watch") { "Watching…" } else { view.action_text }, ButtonVariant::Ghost, |s| s.github_watch(true)).pl(0.0).opacity(if busy { 0.45 } else { 1.0 })),
        PrWatchAction::Unwatch => actions.child(button(s, "unwatch-pr", view.action_text, ButtonVariant::Ghost, |s| s.github_watch(false)).pl(0.0).opacity(if busy { 0.45 } else { 1.0 })),
    };
    let facts = chat_facts(s);
    if failing > 0 && !g.repair_open {
        actions = actions.child(button(s, "offer-repair", "Offer CI repair", ButtonVariant::Ghost, |s| s.github.repair_open = true).opacity(if facts.read_only { 0.45 } else { 1.0 }));
    }
    actions = actions.child(el().grow(1.0));
    if let Some(n) = view.delivered_count.filter(|n| *n > 0 && view.owned) {
        actions = actions.child(text(format!("{n} delivered")).font(theme::label()).color(t.muted));
    }
    body = body.child(actions);
    if failing > 0 && g.repair_open {
        let agent = crate::inbox::harness_name(&facts.harness_id);
        let offer = awui_view::pr::PrRepairView::default().offer_description(agent);
        let starting = g.pr_busy == Some("repair");
        body = body.child(
            col()
                .key("repair-offer")
                .w_full()
                .px(12.0).py(12.0)
                .gap(10.0)
                .radius(10.0)
                .fill(t.hover())
                .border(1.0, t.hairline())
                .growth(rune::GrowthSpec::default())
                .transition(rune::Transition::opacity())
                .child(text(offer).font(theme::small()).color(t.text_2).wrap())
                .child(
                    row()
                        .gap(8.0)
                        .child(button(s, "start-repair", if starting { "Starting…" } else { "Start repair chat" }, ButtonVariant::Outline, |s| s.github_repair()))
                        .child(button(s, "cancel-repair", "Cancel", ButtonVariant::Ghost, |s| s.github.repair_open = false)),
                ),
        );
    }
    card(t, "github-watch", vec![group_head(t, &view.title, None), body])
}

impl GithubState {
    pub fn set_view(&mut self, view: GithubView) {
        if self.title.text.is_empty() && let Some(pr) = &view.pr {
            self.title = TextEdit::new(if pr.draft { format!("{} — update", pr.title) } else { pr.title.clone() });
        }
        self.view = Some(view);
    }
}

fn project_remote(s: &State) -> String {
    let project = s.session.as_ref().and_then(|session| session.value["workspace"]["name"].as_str()).unwrap_or("this project");
    let Some(url) = s.github.status.as_ref().and_then(|status| status.remote_url.as_deref()) else { return project.to_owned() };
    let remote = url.split_once("://").map_or(url, |(_, tail)| tail);
    let host_path = remote.split_once('@').filter(|(user, _)| !user.contains('/')).map_or(remote, |(_, tail)| tail);
    format!("{project} · {}", host_path.trim_end_matches(".git"))
}

/// The pane's content at `width` (the slot less its well); `code_ui::frame` wraps it.
pub fn panel(s: &State, width: f32) -> El {
    let t = &s.theme;
    let head = row()
        .key("pane-head")
        .w_full()
        // The remote's two-line header is taller than the ordinary 44px single-purpose work headers.
        .h(56.0)
        .pl(12.0)
        .pr(12.0)
        .gap(10.0)
        .center_y()
        .child(icon("mark", icons::FORK, 15.0, t.muted))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(1.0)
                .child(text("GitHub").font(theme::title()).color(t.text))
                .child(text(project_remote(s)).font(theme::label()).color(t.muted).truncate()),
        )
        .child(icon_button("github-refresh", icons::REFRESH, "Refresh GitHub status", t.muted, t).on_press(|s: &mut State| s.github_refresh()))
        .child(icon_button("close-github", icons::X, "Close GitHub panel", t.muted, t).on_press(|s: &mut State| s.close_file()));
    let scroll = col().key("github-scroll").w_full().grow(1.0).min_h(0.0).scroll(ScrollSpec { stick_bottom: false }).child(body(s));
    crate::code_ui::frame_kind(t, "github", col().key("github-pane").w(width).h_full().min_w(0.0).child(head).child(hairline(t)).child(scroll))
}

#[allow(dead_code)]
fn _unused(_: TextStyle) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sample_reads_as_an_open_pr_with_one_failing_check() {
        let (status, view) = sample();
        assert_eq!(status.upstream.as_deref(), Some("origin/rust"));
        assert_eq!(view.pr.as_ref().and_then(|p| p.number), Some(412));
        assert!(view.checks.iter().any(|c| c.state == CheckState::Fail));
        assert!(view.can_create_pr || view.pr.is_some());
    }

    #[test]
    fn a_chat_without_a_native_session_cannot_own_a_watch_and_a_read_only_open_can_write() {
        let fresh = ChatFacts::of(&serde_json::json!({ "harnessId": "claude", "sessionId": null, "capabilities": { "supportsReadOnlyOpen": true } }));
        assert!(!fresh.has_session);
        assert!(fresh.can_write);
        assert_eq!(fresh.harness_id, "claude");
        let hermes = ChatFacts::of(&serde_json::json!({ "harnessId": "hermes", "sessionId": "s-1", "capabilities": { "readOnlyHarness": true } }));
        assert!(hermes.has_session);
        assert!(!hermes.can_write);
        assert!(hermes.read_only);
        let empty = ChatFacts::of(&serde_json::json!({ "sessionId": "" }));
        assert!(!empty.has_session);
    }
}

#[test]
fn current_pr_seeds_an_empty_title_and_preserves_edits() {
    let mut github = GithubState::default();
    let (_, mut view) = sample();
    view.pr.as_mut().unwrap().draft = true;
    github.set_view(view);
    assert_eq!(github.title.text, "Port the Rune panes — update");
    github.title = TextEdit::new("My edit");
    github.set_view(sample().1);
    assert_eq!(github.title.text, "My edit");
}
