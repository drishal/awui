//! The worktree picker (`src/web/components/WorktreePicker.tsx`): a project's isolated Git checkouts, the form that
//! creates one at a base revision or checks out an existing pull request, the trust gate for the project's own
//! `awui.yml`, and the one setup command that file may name. Paths stay server-owned: this dialog names a task, a
//! base, and a pull request number, and the server resolves everything else. Choosing a tree hands its path to the
//! ordinary workspace flow, exactly as the web's picker does.
use awui_api::worktree::{ProjectConfigStatus, RunResult, WorktreeCreated, WorktreeInfo};
use awui_view::project_config::{can_run_setup, default_base, project_config_wants, trust_label};
use awui_view::worktree_seed::worktree_seed_summary;
use rune::{El, TextEdit, TextStyle, col, el, row, text};
use rune_kit::TextInput;

use crate::theme;
use crate::ui::{SmallTone, icon, icons};
use crate::State;

/// The dialog's own state. Every request goes to the server the dialog opened against; the worker's answer
/// arrives on `State::worktree_rx` and only the newest read may land (`seq`).
#[derive(Debug, Default)]
pub struct WorktreeState {
    pub open: bool,
    /// The server captured when the dialog opened, so a loopback fixture can answer its requests.
    pub base: Option<String>,
    pub workspace: Option<awui_client::Workspace>,
    pub trees: Vec<WorktreeInfo>,
    pub config: Option<ProjectConfigStatus>,
    /// One task name for both forms, as the web's picker keeps it.
    pub name: TextEdit,
    pub base_ref: TextEdit,
    pub pr: TextEdit,
    /// Run the project's trusted setup command in the new tree (never automatic).
    pub run_setup: bool,
    pub busy: bool,
    pub removing: Option<String>,
    pub setting_up: Option<String>,
    pub setup_result: Option<RunResult>,
    pub error: Option<String>,
    pub loading: bool,
    /// One create key per name-and-base attempt, so a retried press cannot make a second checkout.
    pub attempt: Option<(String, String, String)>,
    pub seq: u64,
}

/// What a worker sends back. Every variant carries the dialog's own result; a stale read is dropped by `seq`.
#[derive(Debug)]
pub enum Reply {
    Loaded { seq: u64, result: Result<(Vec<WorktreeInfo>, Option<ProjectConfigStatus>), String> },
    Created(Result<WorktreeCreated, String>),
    CheckedOut(Result<WorktreeCreated, String>),
    Setup { id: String, result: Result<RunResult, String> },
    Pruned { id: String, result: Result<(), String> },
    Trusted(Result<(), String>),
}

fn client(s: &State) -> Option<awui_client::Client> {
    s.worktree.base.as_ref().and_then(|base| awui_client::Client::new(base).ok())
}

/// Open the picker over the chosen project and read its trees and `awui.yml`. With no server the dialog shows
/// the same shapes from a fixture, never local filesystem state.
pub fn open(s: &mut State) {
    let Some(workspace) = s.start.workspace.clone() else { return };
    s.worktree = WorktreeState { open: true, base: crate::live_base(), workspace: Some(workspace), name: TextEdit::new(""), base_ref: TextEdit::new("HEAD"), pr: TextEdit::new(""), ..Default::default() };
    s.worktree.name.focused = true;
    s.draft.focused = false;
    if client(s).is_none() {
        s.worktree.trees = fixture_trees();
        s.worktree.config = Some(fixture_config());
        s.worktree.base_ref = TextEdit::new(&default_base(s.worktree.config.as_ref()));
        return;
    }
    refresh(s);
}

/// Read the trees and the project's config together. A newer read supersedes an older one by `seq`.
pub fn refresh(s: &mut State) {
    let Some(client) = client(s) else { return };
    let Some(workspace) = s.worktree.workspace.clone() else { return };
    s.worktree.seq = s.worktree.seq.wrapping_add(1);
    let seq = s.worktree.seq;
    s.worktree.loading = true;
    s.worktree.error = None;
    let (tx, rx) = std::sync::mpsc::channel();
    s.worktree_rx = Some(rx);
    std::thread::spawn(move || {
        let result = client.worktrees(&workspace.id).and_then(|trees| client.project_config(&workspace.id).map(|config| (trees, config))).map_err(|e| e.to_string());
        let _ = tx.send(Reply::Loaded { seq, result });
    });
}

/// The task name a checkout form sends: the typed one, else `pr-<number>` for the pull-request form (the web's
/// `name || `pr-${checkoutPr}``).
pub fn checkout_name(name: &str, pr: &str) -> String {
    let typed = name.trim();
    if !typed.is_empty() { typed.to_string() } else if pr.trim().parse::<u32>().is_ok() { format!("pr-{}", pr.trim()) } else { String::new() }
}

/// A finished setup run in one line (`setupSummary`): what it exited with, and whether anything was cut.
pub fn setup_summary(branch: &str, result: &RunResult) -> String {
    let how = if result.timed_out { "timed out".to_string() } else if result.exit_code == Some(0) { "finished".to_string() } else { format!("exited {}", result.exit_code.map_or_else(|| "?".to_string(), |code| code.to_string())) };
    format!("Setup in {branch} {how}{}", if result.truncated { " (output truncated)" } else { "" })
}

/// The pull request number the form names, when it is one a checkout can take.
fn pr_number(s: &State) -> Option<u32> {
    s.worktree.pr.text.trim().parse::<u32>().ok().filter(|pr| (1..=99_999).contains(pr))
}

fn ready_to_create(s: &State) -> bool {
    !s.worktree.busy && !s.worktree.name.text.trim().is_empty() && !s.worktree.base_ref.text.trim().is_empty()
}

/// Create one managed checkout at the named base, with a stable key for this name-and-base attempt.
pub fn create(s: &mut State) {
    if !ready_to_create(s) { return; }
    let Some(client) = client(s) else { return };
    let Some(workspace) = s.worktree.workspace.clone() else { return };
    let name = s.worktree.name.text.trim().to_string();
    let base = s.worktree.base_ref.text.trim().to_string();
    let setup = s.worktree.run_setup && can_run_setup(s.worktree.config.as_ref());
    let key = match &s.worktree.attempt {
        Some((key, prior_name, prior_base)) if *prior_name == name && *prior_base == base => key.clone(),
        _ => format!("rune-worktree-{}", crate::composer_send::new_key()),
    };
    s.worktree.attempt = Some((key.clone(), name.clone(), base.clone()));
    s.worktree.busy = true;
    s.worktree.error = None;
    let (tx, rx) = std::sync::mpsc::channel();
    s.worktree_rx = Some(rx);
    std::thread::spawn(move || {
        let result = client.create_worktree(&workspace.id, &name, &base, setup, Some(&key)).map_err(|e| e.to_string());
        let _ = tx.send(Reply::Created(result));
    });
}

/// Check out an existing pull request's head by number; the server looks the head up with `gh`.
pub fn checkout(s: &mut State) {
    if s.worktree.busy { return; }
    let Some(pr) = pr_number(s) else { return };
    let Some(client) = client(s) else { return };
    let Some(workspace) = s.worktree.workspace.clone() else { return };
    let name = checkout_name(&s.worktree.name.text, &s.worktree.pr.text);
    if name.is_empty() { return; }
    s.worktree.busy = true;
    s.worktree.error = None;
    let (tx, rx) = std::sync::mpsc::channel();
    s.worktree_rx = Some(rx);
    std::thread::spawn(move || {
        let result = client.checkout_pr(&workspace.id, pr, &name).map_err(|e| e.to_string());
        let _ = tx.send(Reply::CheckedOut(result));
    });
}

/// Run the project's trusted setup command in one existing tree.
pub fn setup_tree(s: &mut State, tree: &WorktreeInfo) {
    if s.worktree.setting_up.is_some() { return; }
    let Some(client) = client(s) else { return };
    let Some(workspace) = s.worktree.workspace.clone() else { return };
    let (id, branch) = (tree.id.clone(), tree.branch.clone());
    s.worktree.error = None;
    s.worktree.setup_result = None;
    s.worktree.setting_up = Some(id.clone());
    let (tx, rx) = std::sync::mpsc::channel();
    s.worktree_rx = Some(rx);
    std::thread::spawn(move || {
        let result = client.setup_worktree(&workspace.id, &id).map_err(|e| e.to_string());
        let _ = tx.send(Reply::Setup { id: branch, result });
    });
}

/// Prune one managed tree; git refuses a dirty one and the server's reason is shown.
pub fn prune(s: &mut State, tree: &WorktreeInfo) {
    if s.worktree.removing.is_some() { return; }
    let Some(client) = client(s) else { return };
    let Some(workspace) = s.worktree.workspace.clone() else { return };
    let id = tree.id.clone();
    s.worktree.error = None;
    s.worktree.removing = Some(id.clone());
    let (tx, rx) = std::sync::mpsc::channel();
    s.worktree_rx = Some(rx);
    std::thread::spawn(move || {
        let result = client.prune_worktree(&workspace.id, &id).map_err(|e| e.to_string());
        let _ = tx.send(Reply::Pruned { id, result });
    });
}

/// Trust this exact version of the project's `awui.yml`.
pub fn trust(s: &mut State) {
    let Some(config) = s.worktree.config.clone() else { return };
    if config.problem.is_some() { return; }
    let Some(client) = client(s) else { return };
    let Some(workspace) = s.worktree.workspace.clone() else { return };
    s.worktree.error = None;
    let (tx, rx) = std::sync::mpsc::channel();
    s.worktree_rx = Some(rx);
    std::thread::spawn(move || {
        let result = client.trust_project_config(&workspace.id, &config.hash).map(|_| ()).map_err(|e| e.to_string());
        let _ = tx.send(Reply::Trusted(result));
    });
}

pub fn close(s: &mut State) {
    s.worktree.open = false;
    s.worktree.seq = s.worktree.seq.wrapping_add(1);
    s.worktree.loading = false;
    s.worktree_rx = None;
    s.draft.focused = true;
}

/// Fold one worker answer into the dialog. A late read for another open, or an older sequence, changes nothing.
pub fn receive(s: &mut State, reply: Reply) -> bool {
    match reply {
        Reply::Loaded { seq, result } => {
            if !s.worktree.open || seq != s.worktree.seq { return false; }
            s.worktree.loading = false;
            match result {
                Ok((trees, config)) => {
                    s.worktree.trees = trees;
                    s.worktree.config = config;
                    // The project's default base applies until a person types another one.
                    if s.worktree.base_ref.text.trim().is_empty() || s.worktree.base_ref.text.trim() == "HEAD" {
                        s.worktree.base_ref = TextEdit::new(&default_base(s.worktree.config.as_ref()));
                    }
                }
                Err(error) => s.worktree.error = Some(error),
            }
        }
        Reply::Created(result) => {
            s.worktree.busy = false;
            match result {
                Ok(tree) => landed(s, tree),
                Err(error) => s.worktree.error = Some(error),
            }
        }
        Reply::CheckedOut(result) => {
            s.worktree.busy = false;
            match result {
                Ok(tree) => landed(s, tree),
                Err(error) => s.worktree.error = Some(error),
            }
        }
        Reply::Setup { id, result } => {
            s.worktree.setting_up = None;
            match result {
                Ok(run) => {
                    let words = setup_summary(&id, &run);
                    s.worktree.setup_result = Some(run);
                    s.toasts.push("worktree-setup", &words, crate::toasts::Kind::Ok, s.now);
                }
                Err(error) => s.worktree.error = Some(error),
            }
        }
        Reply::Pruned { id, result } => {
            s.worktree.removing = None;
            match result {
                Ok(()) => {
                    s.worktree.trees.retain(|tree| tree.id != id);
                    refresh(s);
                }
                Err(error) => s.worktree.error = Some(error),
            }
        }
        Reply::Trusted(result) => match result {
            Ok(()) => refresh(s),
            Err(error) => s.worktree.error = Some(error),
        },
    }
    true
}

/// A created or checked-out tree opens as the project, exactly through the ordinary workspace flow the folder
/// picker uses. Its seed report and any setup run are raised as toasts, as the web's `onSeeded` does.
fn landed(s: &mut State, tree: WorktreeCreated) {
    if let Some(words) = worktree_seed_summary(&tree.seeded) { s.toasts.push("worktree-seeded", &words, crate::toasts::Kind::Ok, s.now); }
    if let Some(run) = &tree.setup { let words = setup_summary(&tree.info.branch, run); s.toasts.push("worktree-setup", &words, crate::toasts::Kind::Ok, s.now); }
    close(s);
    crate::workspace_ui::open_path(s, tree.info.path);
}

// ------------------------------------------------------------------ drawing

/// A quiet small button whose accessible name is distinct from its words (two "Prune" rows need two names).
fn small_action(s: &State, key: String, words: &str, label: String, live: bool, ghost: bool, act: impl Fn(&mut State) + 'static) -> El {
    let tone = if ghost { SmallTone::Ghost } else { SmallTone::Neutral };
    let mut b = crate::ui::small_action(&s.theme, key, words, tone, live, None).label(label);
    if live { b = b.on_press(act); }
    b
}

fn std_action(s: &State, key: &str, words: &str, primary: bool, live: bool, full_w: bool, act: impl Fn(&mut State) + 'static) -> El {
    let tone = if primary { SmallTone::Primary } else { SmallTone::Neutral };
    let mut b = crate::ui::action(&s.theme, key, words, tone, live, None);
    if full_w { b = b.w_full(); }
    if live { b = b.on_press(act); }
    b
}

fn field(s: &State, key: &str, label: &str, placeholder: &str, edit: &TextEdit, on_edit: fn(&mut State) -> &mut TextEdit, submit: fn(&mut State)) -> El {
    col()
        .key(format!("{key}-field"))
        .w_full()
        .gap(5.0)
        .child(text(label.to_string()).key(format!("{key}-label")).font(theme::small()).color(s.theme.text_2))
        .child(crate::ui::dialog_field(
            s,
            TextInput::new(edit)
                .label(label)
                .placeholder(placeholder)
                .width(None)
                .on_edit(on_edit)
                .on_submit(move |s: &mut State, _tx| submit(s))
                // The dialog's own field kit: the web `.input`'s 34 px box and visible hairline edge.
                .build(&crate::ui::dialog_kit(s))
                .key(key.to_string()),
        ))
}

fn edit_name(s: &mut State) -> &mut TextEdit { &mut s.worktree.name }
fn edit_base(s: &mut State) -> &mut TextEdit { &mut s.worktree.base_ref }
fn edit_pr(s: &mut State) -> &mut TextEdit { &mut s.worktree.pr }

/// The checkbox row: a 16 px box and its words, the web's native checkbox with `accent-color`.
fn setup_check(s: &State, command: &str) -> El {
    let t = &s.theme;
    let on = s.worktree.run_setup;
    let mark = if on {
        el().size(16.0, 16.0).radius(5.0).fill(t.accent).border(1.0, t.accent).center().child(icon("tick", icons::CHECK, 11.0, t.accent_fg))
    } else {
        el().size(16.0, 16.0).radius(5.0).fill(t.bg).border(1.0, t.hairline_strong())
    };
    row()
        .key("worktree-setup-check")
        .role("checkbox")
        .label(format!("Run {command} in the new worktree"))
        .checked(on)
        .focusable(true)
        .h(24.0)
        .gap(6.0)
        .center_y()
        .radius(5.0)
        .hover(t.hover())
        .on_press(|s: &mut State| s.worktree.run_setup = !s.worktree.run_setup)
        .child(mark)
        .child(text("Run").font(theme::small()).color(t.text_2))
        .child(text(command.to_string()).font(TextStyle::new(12.0, 400.0).lh(16.0).mono()).color(t.text_2))
        .child(text("in the new worktree").font(theme::small()).color(t.text_2))
}

/// The project's own `awui.yml`: what it asks for, its trust button, and its one command when this version is
/// trusted. A file that changed under the dialog is untrusted again and its button says so.
fn config_card(s: &State) -> Option<El> {
    let config = s.worktree.config.as_ref()?;
    let t = &s.theme;
    let problem = config.problem.clone();
    let wants = if let Some(problem) = problem.clone() { problem } else { project_config_wants(config).unwrap_or_else(|| "asks for nothing yet".into()) };
    let line = col().key("worktree-config-line").grow(1.0).min_w(0.0).gap(2.0)
        .child(text(config.file.clone()).font(TextStyle::new(12.0, 400.0).lh(16.0).mono()).color(t.text_2))
        .child(text(wants).font(theme::small()).color(if problem.is_some() { t.danger } else { t.muted }).wrap());
    let head = if config.trusted {
        row().w_full().gap(12.0).center_y().child(line).child(text(trust_label(config)).font(theme::label()).color(t.muted))
    } else {
        let label = trust_label(config);
        let live = config.problem.is_none();
        if crate::ui::narrow() {
                    col().w_full().gap(8.0).child(line).child(small_action(s, "worktree-trust".into(), &label, label.clone(), live, false, |s| trust(s)))
                } else {
                    row().w_full().gap(12.0).center_y().child(line).child(small_action(s, "worktree-trust".into(), &label, label.clone(), live, false, |s| trust(s)))
                }
    };
    let mut card = col().key("worktree-config").w_full().px(10.0).py(8.0).gap(8.0).radius(10.0).border(1.0, if config.problem.is_some() { t.warn.alpha(0.55) } else { t.hairline() }).child(head);
    if can_run_setup(s.worktree.config.as_ref()) {
        if let Some(command) = config.config.setup.clone() { card = card.child(setup_check(s, &command)); }
    }
    Some(card)
}

fn tree_row(s: &State, tree: &WorktreeInfo) -> El {
    let t = &s.theme;
    let path = tree.path.clone();
    let open_into = tree.path.clone();
    let name = tree.branch.clone();
    let row_button = col()
        .key("worktree-open")
        .role("button")
        .label(format!("{} at {}", tree.branch, tree.path))
        .focusable(true)
        .grow(1.0)
        .min_w(0.0)
        .gap(1.0)
        .min_h(38.0)
        .px(10.0)
        .py(6.0)
        .radius(8.0)
        .hover(t.hover())
        .on_press(move |s: &mut State| { close(s); crate::workspace_ui::open_path(s, open_into.clone()); })
        .child(text(name).font(theme::small()).color(t.text).truncate())
        .child(text(awui_view::project_path::short_path(&path, &std::env::var("HOME").unwrap_or_default(), 64.0)).font(TextStyle::new(11.5, 400.0).lh(16.0).mono()).color(t.muted).truncate());
    let mut r = row().key(format!("worktree-row-{}", tree.id)).w_full().gap(8.0).center_y().child(row_button);
    if can_run_setup(s.worktree.config.as_ref()) {
        let running = s.worktree.setting_up.as_deref() == Some(tree.id.as_str());
        let words = if running { "Running…" } else { "Set up" };
        let tree = tree.clone();
        r = r.child(small_action(s, format!("worktree-setup-{}", tree.id), words, format!("Set up {}", tree.branch), !running, true, move |s| setup_tree(s, &tree)));
    }
    let pruning = s.worktree.removing.as_deref() == Some(tree.id.as_str());
    let words = if pruning { "Pruning…" } else { "Prune" };
    let tree = tree.clone();
    r.child(small_action(s, format!("worktree-prune-{}", tree.id), words, format!("Prune {}", tree.branch), !pruning, true, move |s| prune(s, &tree)))
}

/// The picker over the whole app, in the shared web dialog shell (640 px wide, 18 px body insets).
pub fn dialog(s: &State, window: (f32, f32)) -> El {
    let t = &s.theme;
    let workspace_name = s.worktree.workspace.as_ref().map(|w| w.name.clone()).unwrap_or_default();
    let mut body = col().key("worktree-body").w_full().px(18.0).pb(18.0).gap(14.0);
    body = body.child(text("Each chat runs in its own checkout. Nothing is deleted unless you choose Prune on a clean managed tree.").font(theme::small()).color(t.muted).wrap());
    if let Some(error) = &s.worktree.error {
        body = body.child(text(error.clone()).key("worktree-error").role("alert").font(theme::small()).color(t.danger).wrap());
    }
    body = body.child(
        col().key("worktree-create").w_full().gap(10.0)
            .child(field(s, "worktree-name", "Task name", "fix-sidebar", &s.worktree.name, edit_name, |s| create(s)))
            .child(field(s, "worktree-base", "Base branch or commit", "main", &s.worktree.base_ref, edit_base, |s| create(s)))
            .child(std_action(s, "worktree-create-button", if s.worktree.busy { "Creating…" } else { "Create worktree" }, true, ready_to_create(s), true, |s| create(s))),
    );
    let pr_live = !s.worktree.busy && pr_number(s).is_some();
    body = body.child(
        col().key("worktree-pr-form").w_full().gap(10.0)
            .child(field(s, "worktree-pr", "Pull request number", "42", &s.worktree.pr, edit_pr, |s| checkout(s)))
            .child(text("The task name above, or pr-<number> when it is empty.").font(theme::label()).color(t.muted))
            .child(std_action(s, "worktree-checkout", "Check out pull request", false, pr_live, true, |s| checkout(s))),
    );
    if let Some(card) = config_card(s) { body = body.child(card); }
    body = body.child(row().key("worktree-compare-row").w_full().gap(8.0).center_y().child(std_action(s, "worktree-compare", "Compare agents in isolated worktrees", false, true, false, |s| s.open_compare())));
    if let Some(run) = &s.worktree.setup_result {
        let code = run.exit_code.map_or_else(|| "no exit code".to_string(), |code| format!("exit {code}"));
        let notes = [run.timed_out.then_some("timed out"), run.truncated.then_some("output truncated")].into_iter().flatten().collect::<Vec<_>>().join(" · ");
        let tail = if notes.is_empty() { String::new() } else { format!(" · {notes}") };
        body = body.child(el().key("worktree-setup-output").w_full().max_h(180.0).scroll(rune::ScrollSpec { stick_bottom: false }).padding(10.0).radius(10.0).fill(t.surface_2).child(text(format!("{code}{tail}\n{}", run.output)).font(TextStyle::new(12.0, 400.0).lh(16.0).mono()).color(t.text_2).wrap()));
    }
    if s.worktree.trees.is_empty() && !s.worktree.loading {
        body = body.child(text("No managed worktrees yet.").key("worktree-empty").font(theme::small()).color(t.muted));
    } else {
        let mut list = col().key("worktree-list").w_full().gap(6.0);
        if !s.worktree.trees.is_empty() {
            list = list.child(text("Existing worktrees").key("worktree-list-title").font(theme::title()).color(t.text));
        }
        for tree in &s.worktree.trees { list = list.child(tree_row(s, tree)); }
        if s.worktree.loading {
            list = list.child(row().key("worktree-loading").gap(8.0).center_y().child(crate::indicator::indicator(icon("loading", icons::RAYS, 13.0, t.accent), rune::LoopSpec::rotation(2.6))).child(text("Reading worktrees…").font(theme::small()).color(t.muted)));
        }
        body = body.child(list);
    }
    body = body.child(text("Pruning refuses a dirty tree. A missing managed folder is forgotten only from awui's list, never force-deleted.").font(theme::label()).color(t.muted).wrap());
    crate::dialog::web_shell(s, "worktree", &format!("Worktrees for {workspace_name}"), 640.0, window, close, body)
}

/// The stills' project: the same shapes a server answers with, never a local read.
fn fixture_trees() -> Vec<WorktreeInfo> {
    [
        ("w1", "/projects/awui/.awui/worktrees/fix-sidebar-1a2b3c4d", "fix-sidebar", "main", None),
        ("w2", "/projects/awui/.awui/worktrees/pr-42", "pr-42", "9f1c2d3", Some(42)),
        ("w3", "/projects/awui/.awui/worktrees/compare-claude", "compare-claude", "HEAD", None),
    ]
    .into_iter()
    .enumerate()
    .map(|(at, (id, path, branch, base, pr))| WorktreeInfo { id: id.into(), path: path.into(), branch: branch.into(), base: base.into(), created_at: 1_700_000_000_000.0 + at as f64, pr })
    .collect()
}

fn fixture_config() -> ProjectConfigStatus {
    ProjectConfigStatus {
        file: "awui.yml".into(),
        hash: "0123456789abcdef".into(),
        trusted: false,
        config: awui_api::worktree::ProjectConfigSettings { base: Some("main".into()), shared: Some(vec!["node_modules".into()]), setup: Some("npm ci".into()), skills: None },
        problem: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn loaded(trees: Vec<WorktreeInfo>, config: Option<ProjectConfigStatus>) -> Reply { Reply::Loaded { seq: 1, result: Ok((trees, config)) } }

    #[test]
    fn a_late_read_cannot_replace_a_newer_one_and_a_different_base_is_kept() {
        let mut s = State::new();
        s.worktree.open = true;
        s.worktree.seq = 2;
        assert!(!receive(&mut s, loaded(fixture_trees(), Some(fixture_config()))), "an older read is dropped");
        assert!(s.worktree.trees.is_empty());
        s.worktree.base_ref = TextEdit::new("release");
        s.worktree.seq = 3;
        assert!(receive(&mut s, Reply::Loaded { seq: 3, result: Ok((fixture_trees(), Some(fixture_config()))) }));
        assert_eq!(s.worktree.base_ref.text, "release", "a typed base is not replaced");
        assert_eq!(s.worktree.trees.len(), 3);
    }

    #[test]
    fn a_fresh_dialog_starts_on_the_projects_own_base_and_a_pull_request_names_itself() {
        let mut s = State::new();
        s.worktree.open = true;
        s.worktree.seq = 1;
        s.worktree.base_ref = TextEdit::new("HEAD");
        receive(&mut s, loaded(fixture_trees(), Some(fixture_config())));
        assert_eq!(s.worktree.base_ref.text, "main", "the project's awui.yml names the base");
        assert_eq!(checkout_name("", "42"), "pr-42");
        assert_eq!(checkout_name("my-task", "42"), "my-task");
        assert_eq!(checkout_name("", "fourty"), "");
    }

    #[test]
    fn a_finished_setup_says_what_it_exited_with_and_whether_it_was_cut() {
        let run = |exit_code: Option<i32>, timed_out: bool, truncated: bool| RunResult { exit_code, output: String::new(), truncated, timed_out, duration_ms: 1.0 };
        assert_eq!(setup_summary("fix", &run(Some(0), false, false)), "Setup in fix finished");
        assert_eq!(setup_summary("fix", &run(Some(2), false, true)), "Setup in fix exited 2 (output truncated)");
        assert_eq!(setup_summary("fix", &run(None, true, false)), "Setup in fix timed out");
    }

    #[test]
    fn the_seed_report_is_the_shared_line_not_a_second_copy() {
        let created: WorktreeCreated = serde_json::from_value(json!({
            "id": "w9", "path": "/p/.awui/worktrees/fix", "branch": "fix", "base": "main", "createdAt": 1,
            "seeded": { "copied": [".env"], "linked": [], "skipped": [], "more": 0 }
        })).unwrap();
        assert_eq!(worktree_seed_summary(&created.seeded).as_deref(), Some("Worktree seeded: copied .env"));
    }
}

/// Runtime proof for the worktree picker: a real Rune `Runtime` presses the dialog's own controls, and one loopback
/// fixture per action asserts the exact route, method, body and idempotency key `awui-client` sent. Nothing here
/// reads a real repository, git state, or the developer's server.
#[cfg(test)]
mod runtime_tests {
    use super::*;
    use serde_json::{Value, json};
    use std::io::Write;
    use std::net::{TcpListener, TcpStream};
    use std::time::Duration;

    fn state() -> State {
        let mut s = State::new();
        s.prefs = crate::prefs::Prefs::memory();
        s.worktree.open = true;
        s.worktree.workspace = Some(awui_client::Workspace { id: "ws".into(), name: "awui".into(), path: "/projects/awui".into(), direnv: None });
        s
    }

    fn runtime(s: State) -> rune::Runtime<State> {
        let mut rt = rune::Runtime::new(s, crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
        rt.poll = Some(crate::poll);
        rt
    }

    fn wait(rt: &mut rune::Runtime<State>, ready: impl Fn(&State) -> bool) {
        for step in 0..3000 {
            if ready(&rt.state) { return; }
            rt.frame(step as f64 / 60.0);
            std::thread::sleep(Duration::from_millis(1));
        }
        panic!("the worker's answer did not land");
    }

    fn listener() -> (TcpListener, String) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        (listener, base)
    }

    fn accept(listener: &TcpListener) -> (TcpStream, String) {
        let (mut socket, _) = listener.accept().unwrap();
        let request = crate::tests::request(&mut socket);
        (socket, request)
    }

    fn reply(socket: &mut TcpStream, status: u16, body: &Value) {
        let text = body.to_string();
        write!(socket, "HTTP/1.1 {status} {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}", if status < 300 { "OK" } else { "Error" }, text.len()).unwrap();
    }

    fn body_of(request: &str) -> Value {
        serde_json::from_str(request.split("\r\n\r\n").nth(1).unwrap_or("")).unwrap_or_else(|error| panic!("a JSON body: {error}\n{request}"))
    }

    fn header<'a>(request: &'a str, name: &str) -> &'a str {
        request.lines().find_map(|line| { let (key, value) = line.split_once(':')?; key.eq_ignore_ascii_case(name).then(|| value.trim()) }).unwrap_or("")
    }

    fn one_tree() -> Value {
        json!({ "worktrees": [{ "id": "w1", "path": "/projects/awui/.awui/worktrees/fix-1a2b3c4d", "branch": "fix", "base": "main", "createdAt": 1 }] })
    }

    fn config_json(trusted: bool) -> Value {
        json!({ "config": { "file": "awui.yml", "hash": "0123456789abcdef", "trusted": trusted, "config": { "base": "main", "shared": ["node_modules"], "setup": "npm ci" } } })
    }

    #[test]
    fn narrow_trust_description_stays_above_its_action() {
        let mut s = state();
        s.worktree.config = Some(fixture_config());
        let mut rt = rune::Runtime::new(s, crate::view, (390.0,844.0), rune::Env::new(true,1.0));
        for _ in 0..6 { rt.frame(0.0); }
        let description = rt.elements().into_iter().find(|e| e.path.contains("worktree-config-line/#1")).expect("trust description is drawn").rect;
        let button = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("worktree-trust")).expect("trust button is drawn").rect;
        assert!(button[1] >= description[1] + description[3] - 1.0, "the button overlaps the explanation: {description:?} vs {button:?}");
    }

    #[test]
    fn the_dialog_reads_the_trees_and_the_projects_config_and_opens_one() {
        let (listener, base) = listener();
        let server = std::thread::spawn(move || {
            let (mut socket, request) = accept(&listener);
            assert!(request.starts_with("GET /api/workspaces/ws/worktrees HTTP/1.1\r\n"), "{request}");
            reply(&mut socket, 200, &one_tree());
            let (mut socket, request) = accept(&listener);
            assert!(request.starts_with("GET /api/workspaces/ws/project-config HTTP/1.1\r\n"), "{request}");
            reply(&mut socket, 200, &config_json(false));
        });
        let mut s = state();
        s.worktree.base = Some(base);
        refresh(&mut s);
        let mut rt = runtime(s);
        wait(&mut rt, |s| !s.worktree.loading);
        rt.frame(0.0);
        assert_eq!(rt.state.worktree.trees[0].branch, "fix", "the server's own rows arrive");
        assert_eq!(rt.state.worktree.base_ref.text, "main", "the project's awui.yml fills the base");
        assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("worktree-row-w1")), "the tree has a row");
        assert!(rt.elements().iter().any(|e| e.label.as_deref() == Some("Trust this awui.yml (01234567)")), "an untrusted file offers trust, never the setup command");
        assert!(!rt.elements().iter().any(|e| e.key.as_deref() == Some("worktree-setup-check")), "the setup checkbox waits for trust");

        let room = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("worktree-room")).expect("room");
        assert!((room.rect[2] - 640.0).abs() <= 1.0, "worktree dialog width {}", room.rect[2]);
        let create_btn = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("worktree-create-button")).expect("create btn");
        let checkout_btn = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("worktree-checkout")).expect("checkout btn");
        assert!((create_btn.rect[2] - 604.0).abs() <= 1.5 && (create_btn.rect[3] - 34.0).abs() <= 1.0, "full-width 34px Create: {:?}", create_btn.rect);
        assert!((checkout_btn.rect[2] - 604.0).abs() <= 1.5 && (checkout_btn.rect[3] - 34.0).abs() <= 1.0, "full-width 34px Checkout: {:?}", checkout_btn.rect);
        assert!(rt.elements().iter().any(|e| e.text.as_deref() == Some("Existing worktrees")));
        let trust_btn = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("worktree-trust")).expect("trust btn");
        assert!((trust_btn.rect[3] - 28.0).abs() <= 1.0);
        let cfg_line = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("worktree-config-line")).expect("config line");
        assert!(trust_btn.rect[0] >= cfg_line.rect[0] + cfg_line.rect[2] - 1.0, "trust button sits right of config line");

        rt.click("worktree-open");
        rt.frame(0.0);
        assert_eq!(rt.state.start.workspace.as_ref().map(|w| w.path.as_str()), Some("/projects/awui/.awui/worktrees/fix-1a2b3c4d"), "choosing a tree hands its path to the workspace flow");
        assert!(!rt.state.worktree.open, "the picker closes on the pick");
        server.join().unwrap();
    }

    #[test]
    fn creating_a_checkout_sends_the_task_and_base_with_one_stable_receipt_per_attempt() {
        let (listener, base) = listener();
        let (keys_tx, keys) = std::sync::mpsc::channel::<String>();
        let server = std::thread::spawn(move || {
            for attempt in 0..3 {
                let (mut socket, request) = accept(&listener);
                assert!(request.starts_with("POST /api/workspaces/ws/worktrees HTTP/1.1\r\n"), "{request}");
                keys_tx.send(header(&request, "idempotency-key").to_string()).unwrap();
                let body = body_of(&request);
                assert_eq!(body.get("name").and_then(Value::as_str), Some("fix-sidebar"));
                assert_eq!(body.get("base").and_then(Value::as_str), Some(if attempt == 2 { "release" } else { "main" }));
                assert!(body.get("setup").is_none(), "no setup is asked for without trust and the tick");
                // git says this name is taken: the dialog keeps its attempt and its words.
                reply(&mut socket, 400, &json!({ "error": "a checkout with that name exists", "code": "name_taken" }));
            }
        });
        let mut s = state();
        s.worktree.base = Some(base);
        s.worktree.config = Some(fixture_config());
        s.worktree.name = TextEdit::new("fix-sidebar");
        s.worktree.base_ref = TextEdit::new("main");
        let mut rt = runtime(s);
        rt.frame(0.0);
        rt.click("worktree-create-button");
        wait(&mut rt, |s| !s.worktree.busy);
        let first = keys.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(first.starts_with("rune-worktree-"), "a created checkout carries an idempotency receipt: {first}");
        assert!(rt.state.worktree.error.is_some(), "the refusal is shown");
        rt.click("worktree-create-button");
        wait(&mut rt, |s| !s.worktree.busy);
        let second = keys.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(first, second, "the same name and base reuse one receipt");
        rt.update(|s, _| s.worktree.base_ref = TextEdit::new("release"));
        rt.click("worktree-create-button");
        wait(&mut rt, |s| !s.worktree.busy);
        let third = keys.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_ne!(first, third, "a different base is a new checkout");
        server.join().unwrap();
    }

    #[test]
    fn trust_runs_the_projects_own_command_and_pruning_names_one_tree() {
        let (listener, base) = listener();
        let server = std::thread::spawn(move || {
            let (mut socket, request) = accept(&listener);
            assert!(request.starts_with("POST /api/workspaces/ws/project-config/trust HTTP/1.1\r\n"), "{request}");
            assert_eq!(body_of(&request), json!({ "hash": "0123456789abcdef" }), "the hash the picker was shown is the one trusted");
            reply(&mut socket, 200, &json!({ "trusted": true, "hash": "0123456789abcdef" }));
            let (mut socket, request) = accept(&listener);
            assert!(request.starts_with("GET /api/workspaces/ws/worktrees HTTP/1.1\r\n"), "{request}");
            reply(&mut socket, 200, &one_tree());
            let (mut socket, request) = accept(&listener);
            assert!(request.starts_with("GET /api/workspaces/ws/project-config HTTP/1.1\r\n"), "{request}");
            reply(&mut socket, 200, &config_json(true));
            let (mut socket, request) = accept(&listener);
            assert!(request.starts_with("POST /api/workspaces/ws/worktrees/w1/setup HTTP/1.1\r\n"), "{request}");
            reply(&mut socket, 200, &json!({ "exitCode": 0, "output": "done", "truncated": false, "timedOut": false, "durationMs": 12.0 }));
            let (mut socket, request) = accept(&listener);
            assert!(request.starts_with("DELETE /api/workspaces/ws/worktrees/w1 HTTP/1.1\r\n"), "{request}");
            reply(&mut socket, 200, &json!({ "ok": true }));
            let (mut socket, request) = accept(&listener);
            assert!(request.starts_with("GET /api/workspaces/ws/worktrees HTTP/1.1\r\n"), "{request}");
            reply(&mut socket, 200, &json!({ "worktrees": [] }));
            let (mut socket, request) = accept(&listener);
            assert!(request.starts_with("GET /api/workspaces/ws/project-config HTTP/1.1\r\n"), "{request}");
            reply(&mut socket, 200, &config_json(true));
        });
        let mut s = state();
        s.worktree.base = Some(base);
        s.worktree.trees = vec![WorktreeInfo { id: "w1".into(), path: "/projects/awui/.awui/worktrees/fix-1a2b3c4d".into(), branch: "fix".into(), base: "main".into(), created_at: 1.0, pr: None }];
        s.worktree.config = Some(fixture_config());
        s.worktree.seq = 1;
        let mut rt = runtime(s);
        rt.frame(0.0);
        rt.click("worktree-trust");
        wait(&mut rt, |s| s.worktree.config.as_ref().is_some_and(|config| config.trusted));
        rt.frame(0.0);
        assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("worktree-setup-check")), "a trusted file offers its one command");

        rt.click("worktree-setup-w1");
        wait(&mut rt, |s| s.worktree.setting_up.is_none() && s.worktree.setup_result.is_some());
        rt.frame(0.0);
        assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("worktree-setup-output")), "the run's bounded output is shown");

        rt.click("worktree-prune-w1");
        wait(&mut rt, |s| s.worktree.removing.is_none());
        assert!(rt.state.worktree.trees.is_empty(), "a pruned tree leaves the list");
        server.join().unwrap();
    }

    #[test]
    fn checking_out_a_pull_request_sends_its_number_and_default_task_name() {
        let (listener, base) = listener();
        let server = std::thread::spawn(move || {
            let (mut socket, request) = accept(&listener);
            assert!(request.starts_with("POST /api/workspaces/ws/worktrees/checkout-pr HTTP/1.1\r\n"), "{request}");
            assert_eq!(body_of(&request), json!({ "pr": 42, "name": "pr-42" }), "an empty task name falls back to pr-<n>");
            reply(&mut socket, 201, &json!({ "id": "w2", "path": "/projects/awui/.awui/worktrees/pr-42", "branch": "pr-42", "base": "9f1c2d3", "createdAt": 2, "pr": 42, "seeded": { "copied": [], "linked": [], "skipped": [], "more": 0 } }));
        });
        let mut s = state();
        s.worktree.base = Some(base);
        s.worktree.pr = TextEdit::new("42");
        let mut rt = runtime(s);
        rt.frame(0.0);
        rt.click("worktree-checkout");
        wait(&mut rt, |s| !s.worktree.busy);
        assert_eq!(rt.state.start.workspace.as_ref().map(|w| w.path.as_str()), Some("/projects/awui/.awui/worktrees/pr-42"), "the checked-out tree opens as the project");
        server.join().unwrap();
    }
}
