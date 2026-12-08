//! The GitHub pane (`GitHubPanel.tsx`, `github.css`): a work pane beside the chat in the file viewer's slot. A head (the branch
//! mark, "GitHub", the project, refresh and close), then one scroll of cards: the facts (branch, upstream with its Push button,
//! the pull request and a chip for its state, the checks' tally), the checks as rows with a state dot, and the form for a new
//! pull request. Every write (push, create) is one deliberate press; the server's own refusal is shown as it is worded.
//!
//! Under the checks, the PR's watch card: one opt-in watch owned by this chat, and "Offer CI repair" while a check fails,
//! which unfurls the offer to start a separate repair chat. The new-PR form's head carries "Write with <agent>": the chat's
//! own harness, opened read-only and hidden, fills the title and description, and the note says who wrote them.
//!
//! Not drawn yet: the PR tour and the stack card.

use awui_api::{ChatSnapshot, GithubStatus, PrWatch, PullRequestRef};
use awui_chat::github::{CheckState, GithubView};
use awui_chat::pr::{PrDraftResult, PrWatchAction, PrWatchView};
use rune::{Color, El, ScrollSpec, TextEdit, TextStyle, col, el, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, TextInput};

use crate::theme::{self, Theme};
use crate::ui::{hairline, icon, icon_button, icons};
use crate::State;

/// What the pane keeps: the last read, the form, and what is in flight.
pub struct GithubState {
    pub status: Option<GithubStatus>,
    pub view: Option<GithubView>,
    pub error: Option<String>,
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
}

/// What a PR call sends back to the window.
pub enum PrReply {
    Watch(Result<Option<PrWatch>, String>),
    Draft(PrDraftResult),
    Repair(Result<ChatSnapshot, String>),
}

impl Default for GithubState {
    fn default() -> Self {
        GithubState { status: None, view: None, error: None, busy: None, title: TextEdit::new(""), body: TextEdit::new(""), base: TextEdit::new("main"), watch: None, repair_open: false, written: None, pr_busy: None }
    }
}

/// A read the worker sends back: the status, the view built from the three routes and this chat's watch on the PR, or the
/// reason it failed.
pub type Read = Result<(GithubStatus, GithubView, Option<PrWatch>), String>;

/// Read the three routes and fold them into one view, the way the web panel's `refresh` does, then this chat's watch on the
/// PR. A watch list that cannot be read leaves the card offering Watch rather than failing the whole pane.
pub fn read(client: &awui_client::Client, workspace: &str, chat_id: Option<&str>) -> Read {
    let status = client.github_status(workspace).map_err(|e| e.to_string())?;
    let github = status.available;
    let pr: Option<PullRequestRef> = if github { client.github_pr(workspace).map_err(|e| e.to_string())? } else { None };
    let checks = if github && pr.is_some() { client.github_checks(workspace).map_err(|e| e.to_string())? } else { Vec::new() };
    let view = GithubView::from_responses(&status, pr.as_ref(), &checks, github);
    let watch = match (chat_id, view.pr.as_ref()) {
        (Some(chat), Some(pr)) if !pr.url.is_empty() => client.pr_watch_for(chat, &pr.url).ok().flatten(),
        _ => None,
    };
    Ok((status, view, watch))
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
        { "name": "typecheck", "state": "pass" }, { "name": "e2e (shard 3)", "state": "fail" }, { "name": "unit", "state": "pending" }
    ]))
    .expect("sample checks");
    let view = GithubView::from_responses(&status, Some(&pr), &checks, true);
    (status, view)
}

/// The facts of the chat the pane belongs to, or the sample's with no server.
fn chat_facts(s: &State) -> ChatFacts {
    s.session.as_ref().map_or_else(ChatFacts::sample, |session| ChatFacts::of(&session.value))
}

fn card(t: &Theme, key: &str, children: Vec<El>) -> El {
    let mut c = col().key(key.to_string()).w_full().radius(12.0).clip_rounded(12.0).fill(crate::context_ui::face(t)).border(1.0, t.hairline());
    for child in children {
        c = c.child(child);
    }
    c
}

fn group_head(t: &Theme, name: &str, count: Option<usize>) -> El {
    let mut r = row().w_full().h(34.0).px(14.0).gap(8.0).center_y().child(text(name.to_string()).font(theme::heading()).color(t.text_2));
    if let Some(n) = count {
        r = r.child(text(format!("{n}")).font(theme::label()).color(t.muted));
    }
    r
}

/// One fact: its name in a 92 px column, then the value and whatever acts on it.
fn fact(t: &Theme, key: &str, name: &str, value: El, last: bool) -> El {
    let mut r = row().key(key.to_string()).w_full().min_h(44.0).px(14.0).py(6.0).gap(10.0).center_y().child(text(name.to_string()).font(theme::small()).color(t.muted).w(92.0)).child(value);
    if !last {
        r = r.child(el().w_full().absolute(0.0, 43.0).h(1.0).fill(t.hairline()));
    }
    r
}

fn mono(t: &Theme, v: &str) -> El {
    text(v.to_string()).font(theme::mono_small()).color(t.text).truncate()
}

fn chip(_t: &Theme, word: &str, ink: Color) -> El {
    row().h(20.0).px(8.0).radius(10.0).center_y().fill(ink.alpha(0.16)).child(text(word.to_string()).font(theme::label()).color(ink)).key(format!("chip-{word}"))
}

fn button(s: &State, key: &str, label: &str, variant: ButtonVariant, on: impl Fn(&mut State) + 'static) -> El {
    let b = Button::new(label.to_string()).variant(variant).control_size(ControlSize::Small).on_press(on).build(&s.kit).key(key.to_string());
    crate::ripple::on(b, key, 8.0, s.theme.text, 0.12)
}

fn field(s: &State, key: &str, label: &str, edit: &TextEdit, set: fn(&mut State) -> &mut TextEdit, placeholder: &str) -> El {
    let t = &s.theme;
    col()
        .key(format!("field-{key}"))
        .w_full()
        .gap(4.0)
        .child(text(label.to_string()).font(theme::label()).color(t.muted))
        .child(
            row().w_full().min_h(36.0).px(10.0).radius(8.0).center_y().fill(t.hover()).border(1.0, t.hairline()).child(
                TextInput::new(edit).label(label.to_string()).plain().width(None).placeholder(placeholder.to_string()).on_edit(move |s: &mut State| set(s)).build(&s.kit).key(format!("github-{key}")),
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
        None => row().grow(1.0).child(text("not pushed yet").font(theme::small()).color(t.muted)),
    };
    let push_label = if g.busy == Some("push") { "Pushing…" } else if status.upstream.is_some() { "Push" } else { "Push and track" };
    let upstream = upstream.child(button(s, "github-push", push_label, ButtonVariant::Outline, |s| s.github_push()));
    let mut facts = vec![
        fact(t, "fact-branch", "Branch", mono(t, view.branch.as_deref().unwrap_or("detached HEAD")), false),
        fact(t, "fact-upstream", "Upstream", upstream, view.pr.is_none() && view.checks.is_empty()),
    ];
    if let Some(pr) = &view.pr {
        let ink = if pr.draft { t.muted } else if pr.state.eq_ignore_ascii_case("merged") { t.thinking } else if pr.state.eq_ignore_ascii_case("closed") { t.danger } else { t.ok };
        let value = row()
            .grow(1.0)
            .gap(8.0)
            .center_y()
            .child(text(format!("#{}", pr.number.map_or("?".to_string(), |n| n.to_string()))).font(theme::body_medium_13()).color(t.accent))
            .child(chip(t, &pr.state.to_lowercase(), ink))
            .child(text(pr.title.clone()).font(theme::small()).color(t.text_2).truncate().grow(1.0).min_w(0.0));
        facts.push(fact(t, "fact-pr", "Pull request", value, view.checks.is_empty()));
        if !view.checks.is_empty() {
            let failing = view.checks.iter().filter(|c| c.state == CheckState::Fail).count();
            let value = text(view.summary.clone()).font(theme::small()).color(if failing > 0 { t.danger } else { t.ok });
            facts.push(fact(t, "fact-checks", "Checks", value, true));
        }
    } else if status.available {
        facts.push(fact(t, "fact-pr", "Pull request", text("none for this branch").font(theme::small()).color(t.muted), true));
    }
    column = column.child(card(t, "github-facts", facts));
    if let Some(error) = &g.error {
        column = column.child(text(error.clone()).key("github-error").font(theme::small()).color(t.danger).wrap());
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
    if !view.checks.is_empty() {
        let mut rows = vec![group_head(t, "Checks", Some(view.checks.len()))];
        for (i, c) in view.checks.iter().enumerate() {
            let ink = match c.state {
                CheckState::Pass => t.ok,
                CheckState::Fail => t.danger,
                CheckState::Pending => t.warn,
                CheckState::Skipped => t.muted,
            };
            rows.push(
                row()
                    .key(format!("check-{i}"))
                    .w_full()
                    .h(32.0)
                    .px(14.0)
                    .gap(10.0)
                    .center_y()
                    .child(el().size(8.0, 8.0).radius(4.0).fill(ink))
                    .child(text(c.name.clone()).font(theme::small()).color(t.text).truncate().grow(1.0).min_w(0.0))
                    .child(text(c.detail.clone()).font(theme::label()).color(ink)),
            );
        }
        rows.push(el().h(6.0));
        column = column.child(card(t, "github-checks", rows));
    }
    if let Some(pr) = view.pr.as_ref().filter(|pr| !pr.url.is_empty()) {
        let failing = view.checks.iter().filter(|c| c.state == CheckState::Fail).count();
        column = column.child(watch_card(s, &PrWatchView::for_pr(g.watch.as_ref(), &pr.url, chat_facts(s).has_session), failing));
    }
    if status.available && view.can_create_pr {
        let ready = !g.title.text.trim().is_empty() && !g.base.text.trim().is_empty() && g.busy.is_none();
        let create = Button::new(if g.busy == Some("create") { "Creating pull request…" } else { "Create pull request" })
            .variant(ButtonVariant::Contrast)
            .control_size(ControlSize::Small)
            .on_press(|s: &mut State| s.github_create())
            .build(&s.kit)
            .key("github-create")
            .opacity(if ready { 1.0 } else { 0.45 });
        let create = crate::ripple::on(create, "github-create", 8.0, t.inverse_fg, 0.20);
        let mut form = col()
            .w_full()
            .px(14.0)
            .pb(14.0)
            .gap(10.0)
            .child(field(s, "title", "Title", &g.title, |s| &mut s.github.title, "What changed, concisely"))
            .child(field(s, "body", "Description", &g.body, |s| &mut s.github.body, "Why it matters and how it was verified"));
        // Who wrote the words sits right under them, before the target branch, as the web's note does.
        if let Some(note) = &g.written {
            form = form.child(text(note.clone()).key("github-written").font(theme::label()).color(t.muted).wrap());
        }
        let form = form
            .child(field(s, "base", "Into", &g.base, |s| &mut s.github.base, "main"))
            .child(row().w_full().child(el().grow(1.0)).child(create))
            .child(text("Creating a pull request never pushes or merges; push first so the branch exists on GitHub.").font(theme::label()).color(t.muted).wrap());
        let head = group_head(t, "New pull request", None).child(el().grow(1.0)).child(write_button(s)).pr(10.0);
        column = column.child(card(t, "github-compose", vec![head, form]));
    }
    column
}

/// "Write with <agent>": one press asks the chat's own harness, opened read-only in a hidden chat, for a title and a
/// description. While it writes the button says so; a harness that cannot open read-only is offered dimmed, as the web's is.
fn write_button(s: &State) -> El {
    let facts = chat_facts(s);
    let agent = crate::live::harness_name(&facts.harness_id);
    let writing = s.github.pr_busy == Some("draft");
    let label = if writing { "Writing…".to_string() } else { format!("Write with {agent}") };
    let ready = facts.can_write && s.github.busy.is_none() && s.github.pr_busy.is_none();
    button(s, "github-write", &label, ButtonVariant::Ghost, |s| s.github_draft()).opacity(if ready || writing { 1.0 } else { 0.45 }).label(if facts.can_write {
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
        PrWatchAction::Watch => actions.child(button(s, "watch-pr", if g.pr_busy == Some("watch") { "Watching…" } else { view.action_text }, ButtonVariant::Outline, |s| s.github_watch(true)).opacity(if busy { 0.45 } else { 1.0 })),
        PrWatchAction::Unwatch => actions.child(button(s, "unwatch-pr", view.action_text, ButtonVariant::Ghost, |s| s.github_watch(false)).opacity(if busy { 0.45 } else { 1.0 })),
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
        let agent = crate::live::harness_name(&facts.harness_id);
        let offer = awui_chat::pr::PrRepairView::default().offer_description(agent);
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

/// The pane's content at `width` (the slot less its well); `code_ui::frame` wraps it.
pub fn panel(s: &State, width: f32) -> El {
    let t = &s.theme;
    let head = row()
        .key("pane-head")
        .w_full()
        .h(52.0)
        .pl(18.0)
        .pr(10.0)
        .gap(10.0)
        .center_y()
        .child(icon("mark", icons::FORK, 15.0, t.muted))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(1.0)
                .child(text("GitHub").font(theme::title()).color(t.text))
                .child(text(s.github.status.as_ref().and_then(|st| st.remote_url.clone()).unwrap_or_else(|| "this project".into())).font(theme::label()).color(t.muted).truncate()),
        )
        .child(icon_button("github-refresh", icons::REFRESH, "Refresh GitHub status", t.muted, t).on_press(|s: &mut State| s.github_refresh()))
        .child(icon_button("close-github", icons::X, "Close GitHub panel", t.muted, t).on_press(|s: &mut State| s.close_file()));
    let scroll = col().key("github-scroll").w_full().grow(1.0).min_h(0.0).scroll(ScrollSpec { stick_bottom: false }).child(body(s));
    crate::code_ui::frame(t, col().key("github-pane").w(width).h_full().min_w(0.0).child(head).child(hairline(t)).child(scroll))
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
