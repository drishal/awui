//! Git in the composer (`GitStatusView.tsx`, `git.ts`): the branch lane at the stack's base —
//! branch, operation, upstream sync, what changed, the diff tally — a direnv row at the stack's
//! top, and the Git panel: facts, grouped files with their diffs, and the write row (stage, unstage,
//! commit). Above the composer the panel is the status island's own Git section; the context panel's
//! lane, which has no room to grow, opens it as a dialog. Readings come from the one `GET /api/chats/:id/git` answer (status
//! and direnv ride together); the panel refetches after every write. Words are `awui_view`'s
//! (`git_words`); this module draws and drives the shared client.

use std::collections::HashMap;
use std::sync::mpsc::Receiver;

use awui_api::GitFileDiff;
use awui_view::git_words::{DirenvState, GitStatus, branch_words, commit_words, counts_line, direnv_file, direnv_shown, group_files, group_label, operation_label, state_letter, state_tone, sync_words_of};
use rune::{El, TextEdit, col, el, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, TextInput};

use crate::State;
use crate::theme::{self, Theme};
use crate::ui::{icon, icon_button, icons};

/// How often the reading refreshes while the chat works (`git.ts`'s `WORKING_POLL_MS`).
pub const WORKING_POLL_MS: f64 = 8_000.0;

/// One reading: the repository's status (None: not a repository) and its direnv state.
#[derive(Clone)]
pub struct Reading {
    pub status: Option<GitStatus>,
    pub direnv: Option<DirenvState>,
}

/// One file diff's kept state in the panel: open or shut, and what the fetch brought back.
pub struct DiffState {
    pub open: bool,
    pub result: Option<Result<GitFileDiff, String>>,
}

/// What the poll and the panel keep: the last reading, the panel's form, and what is in flight.
pub struct GitUi {
    /// The reading the row draws, and the chat it belongs to (a switch forgets it).
    pub reading: Option<Reading>,
    pub chat_id: String,
    /// When the reading landed (wall ms); the working poll keys off it.
    pub at: f64,
    /// The panel stands open as a dialog (the context panel's lane; the island holds its own).
    pub open: bool,
    /// How the dialog comes out of the lane, and goes back.
    pub pour: crate::sheet_pour::SheetPour,
    /// The commit message field.
    pub message: TextEdit,
    /// "read", "stage", "unstage" or "commit" while a call is out.
    pub busy: Option<&'static str>,
    /// The server's own refusal, worded as it came.
    pub error: Option<String>,
    /// File diffs by `path` + side, fetched on first open and kept.
    pub diffs: HashMap<String, DiffState>,
    /// The chat was working at the last poll, so settling refetches once.
    pub was_working: bool,
    /// A blocked .envrc's explicit Allow request and this chat's local dismissals.
    pub direnv_busy: bool,
    pub direnv_error: Option<String>,
    pub direnv_dismissed: Option<String>,
    pub(crate) seq: u64,
    rx: Option<Receiver<(u64, GitReply)>>, 
}

impl Default for GitUi {
    fn default() -> Self {
        GitUi { reading: None, chat_id: String::new(), at: 0.0, open: false, pour: Default::default(), message: TextEdit::new(""), busy: None, error: None, diffs: HashMap::new(), was_working: false, direnv_busy: false, direnv_error: None, direnv_dismissed: None, seq: 0, rx: None }
    }
}

/// What a worker sends back to the window.
pub enum GitReply {
    Reading(Result<Reading, String>),
    Diff(String, Result<GitFileDiff, String>),
    Wrote(Result<Reading, String>),
    DirenvAllowed(Result<Reading, String>),
}

/// Feed a recorded chat's actual `/git` response into the same branch/status UI used by live polls.
/// Evidence scenes use this instead of suppressing the row because recorded sessions do not poll.
pub fn recorded_reading(value: &serde_json::Value) -> Reading { parse_reading(value) }

fn parse_reading(value: &serde_json::Value) -> Reading {
    Reading {
        status: value.get("status").and_then(|status| serde_json::from_value(status.clone()).ok()),
        direnv: value.get("direnv").and_then(|direnv| serde_json::from_value(direnv.clone()).ok()),
    }
}

impl GitUi {
    /// The status the row draws, when the reading holds one.
    pub fn status(&self) -> Option<&GitStatus> {
        self.reading.as_ref().and_then(|reading| reading.status.as_ref())
    }

    /// Fold one reply at its sequence; a superseded request's answer changes nothing.
    pub(crate) fn apply(&mut self, seq: u64, reply: GitReply) -> bool {
        if seq != self.seq {
            return false;
        }
        self.rx = None;
        match reply {
            GitReply::Reading(Ok(reading)) => {
                self.reading = Some(reading);
                self.at = crate::wall_ms();
                self.busy = None;
                self.error = None;
            }
            GitReply::Reading(Err(error)) => {
                self.busy = None;
                self.error = Some(error);
            }
            GitReply::Diff(key, result) => {
                if let Some(state) = self.diffs.get_mut(&key) {
                    state.result = Some(result);
                }
            }
            GitReply::Wrote(Ok(reading)) => {
                self.reading = Some(reading);
                self.at = crate::wall_ms();
                if self.busy == Some("commit") {
                    self.message.text.clear();
                }
                self.busy = None;
                self.error = None;
            }
            GitReply::Wrote(Err(error)) => {
                self.busy = None;
                self.error = Some(error);
            }
            GitReply::DirenvAllowed(result) => {
                self.direnv_busy = false;
                match result {
                    Ok(reading) => {
                        self.direnv_error = None;
                        self.reading = Some(reading);
                    }
                    Err(error) => self.direnv_error = Some(error),
                }
            }
        }
        true
    }
}

/// Spawn one bounded call on a worker under a fresh sequence, folded by `poll`.
fn spawn(s: &mut State, busy: &'static str, work: impl FnOnce(awui_client::Client, String) -> GitReply + Send + 'static) {
    let Some(session) = s.session.as_ref() else { return };
    let (client, chat_id) = session.action_client();
    s.git_ui.seq += 1;
    let seq = s.git_ui.seq;
    s.git_ui.busy = Some(busy);
    let (tx, rx) = std::sync::mpsc::channel();
    s.git_ui.rx = Some(rx);
    std::thread::spawn(move || {
        let _ = tx.send((seq, work(client, chat_id)));
    });
}

/// Refetch the reading now (the panel's Refresh, and the poll's triggers).
pub fn fetch(s: &mut State) {
    // The automatic poll never fetches for a fixture record; explicit presses (the panel's
    // Refresh and writes) still go through `spawn` on their own.
    if s.session.as_ref().is_some_and(|session| session.is_recorded()) || s.git_ui.rx.is_some() {
        return;
    }
    s.git_ui.error = None;
    spawn(s, "read", |client, chat_id| match client.git_status(&chat_id) {
        Ok(value) => GitReply::Reading(Ok(parse_reading(&value))),
        Err(error) => GitReply::Reading(Err(error.to_string())),
    });
}

/// The window's poll fold: replies land, a chat switch forgets, settling and working refetch.
pub fn poll(s: &mut State, tx: &mut rune::Tx) -> bool {
    let mut changed = false;
    if let Some(rx) = &s.git_ui.rx {
        match rx.try_recv() {
            Ok((seq, reply)) => changed |= s.git_ui.apply(seq, reply),
            Err(std::sync::mpsc::TryRecvError::Empty) => {}
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                s.git_ui.rx = None;
                s.git_ui.busy = None;
                changed = true;
            }
        }
    }
    let chat_id = s.session.as_ref().map(|session| session.chat_id.clone()).unwrap_or_default();
    if !chat_id.is_empty() && chat_id != s.git_ui.chat_id {
        s.git_ui.chat_id = chat_id.clone();
        s.git_ui.reading = None;
        s.git_ui.at = 0.0;
        s.git_ui.diffs.clear();
        s.git_ui.open = false;
        s.git_ui.pour = Default::default();
        s.git_ui.direnv_busy = false;
        s.git_ui.direnv_error = None;
        s.git_ui.direnv_dismissed = None;
        changed = true;
    }
    let settled = s.git_ui.was_working && !s.working;
    s.git_ui.was_working = s.working;
    let due = s.git_ui.at == 0.0 || settled || (s.working && crate::wall_ms() - s.git_ui.at >= WORKING_POLL_MS);
    if due && !chat_id.is_empty() {
        let was_rx = s.git_ui.rx.is_some();
        fetch(s);
        changed |= s.git_ui.busy.is_some() && !was_rx;
    }
    if s.git_ui.rx.is_some() {
        crate::wake_again(tx, std::time::Duration::from_millis(50));
    }
    changed
}

/// Stage or unstage whole paths, then refetch: the server answers through the next reading.
pub fn write_paths(s: &mut State, kind: &'static str, paths: Vec<String>) {
    if s.git_ui.rx.is_some() {
        return;
    }
    s.git_ui.error = None;
    spawn(s, kind, move |client, chat_id| {
        let body = serde_json::json!({"paths": paths});
        match client.git_write(&chat_id, kind, &body) {
            Ok(_) => match client.git_status(&chat_id) {
                Ok(value) => GitReply::Wrote(Ok(parse_reading(&value))),
                Err(error) => GitReply::Wrote(Err(error.to_string())),
            },
            Err(error) => GitReply::Wrote(Err(error.to_string())),
        }
    });
}

/// One explicit trust decision through the server's workspace-management grant. Successful
/// approval is the only path that changes the row's blocked state; dismissal writes nothing.
pub fn allow_direnv(s: &mut State) {
    if s.git_ui.direnv_busy { return; }
    let Some(session) = s.session.as_ref() else { return };
    let workspace = session.workspace_id();
    if workspace.is_empty() { return; }
    let (client, chat_id) = session.action_client();
    s.git_ui.direnv_busy = true;
    s.git_ui.direnv_error = None;
    s.git_ui.seq = s.git_ui.seq.wrapping_add(1);
    let seq = s.git_ui.seq;
    let (tx, rx) = std::sync::mpsc::channel();
    s.git_ui.rx = Some(rx);
    std::thread::spawn(move || {
        let reply: Result<Reading, String> = client.direnv_allow(&workspace).map_err(|error| error.to_string()).and_then(|_| {
            // The workspace-management mutation has succeeded. Reload this chat separately
            // rather than inventing a fresh Git status in the permission response path.
            client.git_status(&chat_id).map(|value| parse_reading(&value)).map_err(|error| error.to_string())
        });
        let _ = tx.send((seq, GitReply::DirenvAllowed(reply)));
    });
}
/// Commit the staged files with the panel's message, then refetch.
pub fn commit(s: &mut State) {
    if s.git_ui.rx.is_some() {
        return;
    }
    let message = s.git_ui.message.text.clone();
    if message.trim().is_empty() {
        return;
    }
    s.git_ui.error = None;
    spawn(s, "commit", move |client, chat_id| {
        let body = serde_json::json!({"message": message});
        match client.git_write(&chat_id, "commit", &body) {
            Ok(_) => match client.git_status(&chat_id) {
                Ok(value) => GitReply::Wrote(Ok(parse_reading(&value))),
                Err(error) => GitReply::Wrote(Err(error.to_string())),
            },
            Err(error) => GitReply::Wrote(Err(error.to_string())),
        }
    });
}

/// Toggle one file's diff in the panel, fetching it the first time it opens.
pub fn toggle_diff(s: &mut State, path: String, side: &'static str) {
    let key = format!("{path}\u{0}{side}");
    let was_open = s.git_ui.diffs.get(&key).is_some_and(|state| state.open);
    let entry = s.git_ui.diffs.entry(key.clone()).or_insert(DiffState { open: false, result: None });
    entry.open = !was_open;
    if entry.open && entry.result.is_none() && s.git_ui.rx.is_none() {
        s.git_ui.seq += 1;
        let seq = s.git_ui.seq;
        let Some(session) = s.session.as_ref() else { return };
        let (client, chat_id) = session.action_client();
        let (tx, rx) = std::sync::mpsc::channel();
        s.git_ui.rx = Some(rx);
        std::thread::spawn(move || {
            let reply = GitReply::Diff(key, client.git_diff(&chat_id, &path, side).map_err(|e| e.to_string()));
            let _ = tx.send((seq, reply));
        });
    }
}

/// The diff tally as the row and the facts draw it: `+12 −3`, each in its ink.
fn diff_badge(s: &State, added: f64, removed: f64) -> El {
    let t = &s.theme;
    let words = |value: f64| awui_view::words::js_number_to_string(value);
    row()
        .key("git-diff-badge")
        .gap(5.0)
        .center_y()
        .shrink()
        .child(text(format!("+{}", words(added))).font(theme::mono_small()).color(t.ok))
        .child(text(format!("\u{2212}{}", words(removed))).font(theme::mono_small()).color(t.danger))
}

/// One count word with its dot (`git-count`): changed and conflicts warn, new files are ok.
fn count_word(t: &Theme, word: &str, clean: bool) -> El {
    let ink = if clean {
        t.muted
    } else if word.contains("changed") || word.contains("conflict") || word.contains("staged") {
        t.warn
    } else if word.contains("new") {
        t.ok
    } else {
        t.muted
    };
    row()
        .gap(5.0)
        .center_y()
        .shrink()
        .child(el().key("git-count-dot").size(6.0, 6.0).radius(3.0).fill(if clean {
            t.ok
        } else {
            ink
        }).shrink())
        .child(text(word.to_string()).font(theme::small()).color(ink))
}

/// The branch's own words (`GitWords`): branch, operation, sync, the counts and the tally. `spread` puts the counts at the
/// far end of a row; without it they follow on, as the island's pill says them.
fn words_of(s: &State, git: &GitStatus, spread: bool, tight: bool) -> Vec<El> {
    let t = &s.theme;
    let clean = git.files.is_empty();
    let counts = counts_line(git.files.len(), git.counts);
    let mut parts = vec![
        icon("git-branch", icons::FORK, 14.0, t.muted),
        text(branch_words(git.branch.as_deref(), git.head.as_deref())).key("git-branch-words").font(theme::small()).color(t.text).truncate().min_w(0.0).shrink(),
    ];
    if let Some(operation) = git.operation.as_deref().and_then(operation_label) {
        parts.push(el().key("git-op").radius(999.0).clip_rounded(999.0).fill(t.warn.alpha(0.18)).px(6.0).py(1.0).shrink().child(text(operation).font(theme::label()).color(t.warn)));
    }
    if git.upstream.is_none() {
        if !tight { parts.push(text("not pushed").key("git-sync").font(theme::label()).color(t.muted).shrink()); }
    } else if git.ahead == 0.0 && git.behind == 0.0 {
        parts.push(el().key("git-sync").shrink().center().child(icon("git-even", icons::CHECK, 11.0, t.ok)));
    } else {
        parts.push(text(sync_words_of(git.upstream.as_deref(), git.ahead, git.behind)).key("git-sync").font(theme::label()).color(t.info).shrink());
    }
    if spread { parts.push(el().grow(1.0).min_w(0.0)); }
    if tight {
        parts.push(text(counts).key("git-counts").font(theme::small()).color(if clean { t.muted } else { t.warn }).truncate().min_w(0.0).shrink());
    } else {
        parts.extend(counts.split(" · ").map(|word| count_word(t, word, clean)));
    }
    if git.added != 0.0 || git.removed != 0.0 {
        parts.push(diff_badge(s, git.added, git.removed));
    }
    parts
}

/// The branch's words for the island's pill, when git is all there is to say.
pub(crate) fn git_words(s: &State) -> Option<Vec<El>> {
    Some(words_of(s, s.git_ui.status()?, false, crate::ui::narrow()))
}

/// The context panel's branch lane (`GitRow`): the words above and a mark that says it opens the panel. It is about 250 px
/// wide and a card of its own: the counts are one text that ends in an ellipsis, and "not pushed" is left to the Git panel
/// the lane opens.
pub fn git_row(s: &State) -> Option<El> {
    let git = s.git_ui.status()?;
    let t = &s.theme;
    Some(
        crate::composer_ui::lane(s, row()).key("git-row").w_full().h(34.0).gap(8.0).center_y()
            .radius(12.0).clip_rounded(12.0).fill(t.card()).border(1.0, t.hairline())
            .role("button")
            .label("Git status: open for files and diffs")
            .help("Git status: open for files and diffs")
            .focusable(true)
            .hover(t.hover())
            .on_press(|st: &mut State| {
                st.git_ui.open = true;
                st.git_ui.pour = crate::sheet_pour::SheetPour::out_of("git-row", still(st));
            })
            .children(words_of(s, git, true, true))
            .child(icon("git-open", icons::CHEVRON_RIGHT, 13.0, t.muted)),
    )
}

/// direnv's logo, in its own teal and green under every theme (the web's `IconDirenv` and its two tokens).
pub(crate) fn direnv_mark(key: &'static str) -> El {
    el().key(key).size(16.0, 16.0).shrink_by(0.0).shape(rune::Shape::new().view_box(16.0, 16.0).fill_svg(icons::DIRENV_LEAF.fill, theme::hex_color("#75cd53")).fill_svg(icons::DIRENV_FOLDER.fill, theme::hex_color("#3bbfd2")))
}

/// Whether the project's environment is loaded into its agents (`DirenvRow` has something to say).
pub(crate) fn env_loaded(s: &State) -> bool {
    s.git_ui.reading.as_ref().and_then(|reading| reading.direnv.as_ref()).is_some_and(|direnv| direnv.rc_path.is_some() && !direnv.blocked && direnv_shown(direnv))
}

/// The .envrc's blocked consent notice (web `DirenvNote`).
pub(crate) fn direnv_note(s: &State) -> Option<El> {
    let direnv = s.git_ui.reading.as_ref()?.direnv.as_ref()?;
    if direnv.rc_path.is_none() || !direnv.blocked { return None; }
    {
        if s.git_ui.direnv_dismissed.as_deref() == Some(direnv.rc_path.as_deref().unwrap_or("")) { return None; }
        let t = &s.theme;
        let mut row_ = row()
            .key("direnv-note")
            .role("status")
            .w_full()
            .min_h(34.0)
            .px(10.0)
            .py(8.0)
            .gap(8.0)
            .center_y()
            .flex_wrap()
            .radius(12.0)
            .fill(theme::srgb_mix(t.warn, t.bg, 0.08))
            .border(1.0, t.warn.alpha(0.40))
            .child(icon("direnv-blocked", icons::WARNING, 13.0, t.warn))
            .child(text("This project has a .envrc that direnv won't run yet; the agent starts without it.").font(theme::small()).color(t.text_2).wrap().grow(1.0).min_w(0.0))
            .child(crate::ui::small_action(t, "direnv-allow", if s.git_ui.direnv_busy { "Allowing…" } else { "Allow .envrc" }, crate::ui::SmallTone::Neutral, !s.git_ui.direnv_busy, None).on_press(|s: &mut State| allow_direnv(s)))
            .child(icon_button("direnv-dismiss", icons::X, "Dismiss", t.muted, t).on_press({ let path = direnv.rc_path.clone(); move |s: &mut State| s.git_ui.direnv_dismissed = path.clone() }));
        if let Some(error) = &s.git_ui.direnv_error {
            row_ = row_.child(text(error.clone()).key("direnv-error").font(theme::label()).color(t.warn).wrap().w_full());
        }
        Some(row_)
    }
}

/// The environment's loaded lane (`DirenvRow`), beside the branch's.
pub fn direnv_row(s: &State) -> Option<El> {
    if !env_loaded(s) { return None; }
    let t = &s.theme;
    let path = s.git_ui.reading.as_ref()?.direnv.as_ref()?.rc_path.clone()?;
    let row = crate::composer_ui::lane(s, row()).key("direnv-row").w_full().h(34.0).gap(8.0).center_y();
    let row = if crate::composer_ui::status_in_panel(s) { row.radius(12.0).clip_rounded(12.0).fill(t.card()).border(1.0, t.hairline()) } else { row };
    Some(
        row
            .help(format!("direnv loads {path} into every agent this project starts"))
            .child(direnv_mark("direnv-icon"))
            .child(text("direnv").font(theme::small()).color(t.text_2))
            .child(text(direnv_file(&path).to_string()).key("direnv-file").font(theme::mono_small()).color(t.muted).truncate().min_w(0.0).shrink())
            .child(el().grow(1.0).min_w(0.0))
            .child(icon("direnv-check", icons::CHECK, 13.0, t.ok)),
    )
}

/// The harness's own status line (`<harness>:status` from the snapshot's extension status).
pub fn harness_notice(s: &State) -> Option<String> {
    let session = s.session.as_ref()?;
    let harness = session.value.get("harnessId").and_then(serde_json::Value::as_str).unwrap_or("");
    let key = format!("{harness}:status");
    session.value.get("extensionStatus").and_then(|status| status.get(&key)).and_then(serde_json::Value::as_str).filter(|text| !text.is_empty()).map(str::to_string)
}

/// One fact row in the panel: the label left in muted, the value after it.
fn fact_row(t: &Theme, key: &str, label: &str, value: El) -> El {
    row()
        .key(key.to_string())
        .w_full()
        .gap(12.0)
        .center_y()
        .child(text(label.to_string()).key("git-fact-label").font(theme::small()).color(t.muted).w(108.0))
        .child(value.grow(1.0).min_w(0.0))
}

fn small_button(s: &State, key: &str, label: String, ghost: bool, enabled: bool, on_press: impl Fn(&mut State) + 'static) -> El {
    let b = Button::new(label)
        .variant(if ghost { ButtonVariant::Ghost } else { ButtonVariant::Outline })
        .control_size(ControlSize::Small)
        .disabled(!enabled)
        .on_press(on_press)
        .build(&s.kit)
        .key(key.to_string());
    crate::ripple::on(b, key, 8.0, s.theme.text, 0.12)
}

fn still(s: &State) -> bool { s.reduced_motion() || !crate::appearance_ui::liquid(s) }

fn close(s: &mut State) {
    if !s.git_ui.open { return; }
    let (now, still) = (s.now, still(s));
    s.git_ui.open = false;
    s.git_ui.pour.shut(crate::dialog::RADIUS, now, still);
}

/// The panel's pour, once a frame.
pub fn pour(s: &mut State, now: f64, tx: &mut rune::Tx) -> bool {
    let still = still(s);
    s.git_ui.pour.tick(now, still, tx)
}

/// The panel as a dialog, for the context panel's lane.
pub fn dialog(s: &State) -> Option<El> {
    if !s.git_ui.open && !s.git_ui.pour.leaving() {
        return None;
    }
    let body = col().key("git-panel-body").w_full().px(12.0).pt(10.0).pb(12.0).gap(10.0).children(panel_parts(s)?);
    let window = rune::memo::layout_with("root", |r| (r[2], r[3])).unwrap_or((1280.0, 800.0));
    let width = (window.0 - 24.0).min(720.0).max(280.0);
    Some(crate::dialog::shell_poured(s, "git", "Git", width, window, close, body, &s.git_ui.pour))
}

/// The panel (`GitPanel`) from top to bottom: the write row, the facts, and every changed file by group, each opening to its
/// diff against HEAD.
pub(crate) fn panel_parts(s: &State) -> Option<Vec<El>> {
    let git = s.git_ui.status()?;
    let t = &s.theme;
    let now = crate::wall_ms();
    let counts = git.counts;
    let unstaged: Vec<String> = git.files.iter().filter(|file| file.unstaged.is_some() || file.staged == Some(awui_view::git_words::GitFileState::Conflict)).map(|file| file.path.clone()).collect();
    let staged: Vec<String> = git.files.iter().filter(|file| file.staged.is_some()).map(|file| file.path.clone()).collect();
    let busy = s.git_ui.busy.is_some();
    let can_commit = counts.staged > 0.0 && !s.git_ui.message.text.trim().is_empty() && !busy;
    let commit_label = if counts.staged > 0.0 { format!("Commit {}", awui_view::words::js_number_to_string(counts.staged)) } else { "Commit".to_string() };
    let older = awui_view::turn_time::format_when(git.last_commit.as_ref().map_or(0.0, |commit| commit.at), now, crate::local_offset_ms(), "en-US");
    let mut parts = vec![
        row()
            .key("git-panel-subhead")
            .w_full()
            .gap(8.0)
            .center_y()
            .child(text(git.root.clone()).key("git-root").font(theme::mono_small()).color(t.muted).truncate().grow(1.0).min_w(0.0))
            .child(text(format!("updated {}", awui_view::words::ago(s.git_ui.at, now))).font(theme::label()).color(t.muted).shrink())
            .child(icon_button("git-refresh", icons::REFRESH, "Refresh", t.muted, t).opacity(if busy { 0.45 } else { 1.0 }).on_press(|st: &mut State| fetch(st))),
    ];
    let field = TextInput::new(&s.git_ui.message)
        .label("Commit message")
        .placeholder(if counts.staged > 0.0 { "Commit message" } else { "Stage a change, then commit" })
        .on_edit(|st: &mut State| &mut st.git_ui.message)
        .on_submit(|st: &mut State, _tx: &mut rune::Tx| {
            let ready = st.git_ui.status().is_some_and(|git| git.counts.staged > 0.0) && !st.git_ui.message.text.trim().is_empty() && st.git_ui.busy.is_none();
            if ready {
                commit(st);
            }
        })
        .build(&s.kit)
        .key("git-commit-message")
        .grow(1.0)
        .min_w(140.0);
    let unstaged_count = unstaged.len();
    let staged_count = staged.len();
    let write_row = row()
        .key("git-write")
        .w_full()
        .gap(8.0)
        .center_y()
        .flex_wrap()
        .child(field)
        .child(small_button(s, "git-commit", commit_label, false, can_commit, |st: &mut State| commit(st)))
        .child(small_button(s, "git-stage-all", "Stage all".to_string(), true, !busy && unstaged_count > 0, move |st: &mut State| write_paths(st, "stage", unstaged.clone())));
    let write_row = if staged_count > 0 {
        write_row.child(small_button(s, "git-unstage-all", "Unstage all".to_string(), true, !busy, move |st: &mut State| write_paths(st, "unstage", staged.clone())))
    } else {
        write_row
    };
    parts.push(write_row);
    if let Some(error) = &s.git_ui.error {
        parts.push(text(error.clone()).key("git-write-error").role("alert").font(theme::small()).color(t.danger).wrap());
    }
    // Facts, in the web's order.
    let mut facts = col().key("git-facts").w_full().gap(6.0);
    let mut branch_value = row().gap(8.0).center_y().child(text(branch_words(git.branch.as_deref(), git.head.as_deref())).font(theme::mono_small()).color(t.text).truncate().min_w(0.0).shrink());
    if let Some(operation) = git.operation.as_deref().and_then(operation_label) {
        branch_value = branch_value.child(text(operation.to_string()).font(theme::label()).color(t.warn));
    }
    facts = facts.child(fact_row(t, "git-fact-branch", "Branch", branch_value));
    let upstream_value = match &git.upstream {
        Some(upstream) => {
            let meta = if git.ahead == 0.0 && git.behind == 0.0 {
                "up to date".to_string()
            } else {
                format!("{} ahead · {} behind", awui_view::words::js_number_to_string(git.ahead), awui_view::words::js_number_to_string(git.behind))
            };
            row().gap(8.0).center_y().child(text(upstream.clone()).font(theme::mono_small()).color(t.text).truncate().min_w(0.0).shrink()).child(text(meta).font(theme::label()).color(t.muted).shrink())
        }
        None => text("none: this branch has not been pushed").font(theme::small()).color(t.muted),
    };
    facts = facts.child(fact_row(t, "git-fact-upstream", "Upstream", upstream_value));
    let commit_value = match &git.last_commit {
        Some(commit) => row().gap(8.0).center_y().child(text(commit.hash.clone()).font(theme::mono_small()).color(t.text)).child(text(commit_words(&commit.subject, &commit.author, commit.at, now, &older)).font(theme::small()).color(t.muted).truncate().min_w(0.0).shrink()),
        None => text("no commits yet").font(theme::small()).color(t.muted),
    };
    facts = facts.child(fact_row(t, "git-fact-commit", "Last commit", commit_value));
    let changes_value = if git.files.is_empty() {
        text("working tree clean").font(theme::small()).color(t.muted)
    } else {
        row().gap(8.0).center_y().child(text(counts_line(git.files.len(), git.counts)).font(theme::mono_small()).color(t.text).truncate().min_w(0.0).shrink()).child(diff_badge(s, git.added, git.removed))
    };
    facts = facts.child(fact_row(t, "git-fact-changes", "Changes", changes_value));
    if git.stashes > 0.0 {
        facts = facts.child(fact_row(t, "git-fact-stashes", "Stashes", text(awui_view::words::js_number_to_string(git.stashes)).font(theme::small()).color(t.text)));
    }
    parts.push(facts);
    if git.files.is_empty() {
        parts.push(row().key("git-clean").gap(8.0).center_y().child(icon("git-clean-check", icons::CHECK, 14.0, t.ok)).child(text("Nothing to commit").font(theme::small()).color(t.text_2)));
    }
    for group in group_files(&git.files) {
        parts.push(text(format!("{} {}", group_label(&group.group), group.files.len())).key(format!("git-group-{}", group.group)).role("heading").font(theme::heading()).color(t.text_2).mt(4.0));
        for entry in &group.files {
            parts.push(file_row(s, &entry.file.path, entry));
        }
    }
    if git.more > 0.0 {
        parts.push(text(format!("and {} more files", awui_view::words::js_number_to_string(git.more))).key("git-more").font(theme::small()).color(t.muted));
    }
    Some(parts)
}

fn file_row(s: &State, path: &str, entry: &awui_view::git_words::GroupedFile) -> El {
    let t = &s.theme;
    let busy = s.git_ui.busy.is_some();
    let side = match entry.side {
        awui_view::git_words::GitDiffSide::Staged => "staged",
        awui_view::git_words::GitDiffSide::Unstaged => "unstaged",
        awui_view::git_words::GitDiffSide::Untracked => "untracked",
    };
    let key = format!("{path}\u{0}{side}");
    let state = s.git_ui.diffs.get(&key).unwrap_or(&DANGLING);
    let open_row = state.open;
    let tone_ink = match state_tone(entry.state) {
        "warn" => t.warn,
        "ok" => t.ok,
        "danger" => t.danger,
        _ => t.info,
    };
    let (dir, name) = match path.rfind('/') {
        Some(at) => (&path[..=at], &path[at + 1..]),
        None => ("", path),
    };
    let full_from = entry.file.from.as_deref().map(|from| format!("{from} → {path}"));
    let mut head = row()
        .key(format!("git-file-head-{path}-{side}"))
        .w_full()
        .h(34.0)
        .px(12.0)
        .gap(8.0)
        .center_y()
        .radius(8.0)
        .role("button")
        .label(path.to_string())
        .help(full_from.clone().unwrap_or_else(|| path.to_string()))
        .expanded(open_row)
        .focusable(true)
        .hover(t.hover())
        .child(el().size(12.0, 12.0).rotate(if open_row { 0.0 } else { -std::f32::consts::FRAC_PI_2 }).rotate_motion(theme::FOLD_TURN).child(icon("chev", icons::CHEVRON_DOWN, 12.0, t.muted)))
        .child(text(state_letter(entry.state).to_string()).key("git-file-state").font(theme::mono_small()).color(tone_ink).w(14.0).shrink())
        // One path in two inks: the row's gap must not open between its folder and its name.
        .child(row().key("git-file-path").center_y().grow(1.0).min_w(0.0)
            .child(text(dir.to_string()).font(theme::mono_small_plain()).color(t.muted).truncate().shrink())
            .child(text(name.to_string()).key("git-file-name").font(theme::mono_small_plain()).color(t.text).truncate().grow(1.0).min_w(0.0)));
    let badge = entry.lines.as_ref().filter(|lines| lines.added.is_some() && lines.removed.is_some()).map(|lines| diff_badge(s, lines.added.unwrap_or(0.0), lines.removed.unwrap_or(0.0)));
    head = match badge {
        Some(badge) => head.child(badge),
        None => {
            let note = if entry.state == awui_view::git_words::GitFileState::Untracked {
                "new"
            } else if entry.state == awui_view::git_words::GitFileState::Conflict {
                "conflict"
            } else if entry.lines.is_some() {
                "binary"
            } else {
                ""
            };
            if note.is_empty() { head } else { head.child(text(note).font(theme::label()).color(t.muted).shrink()) }
        }
    };
    let stage = entry.side == awui_view::git_words::GitDiffSide::Staged;
    let label = if stage { "Unstage" } else { "Stage" };
    let row_path = path.to_string();
    let head_path = row_path.clone();
    let named = format!("{label} {path}");
    let write_kind = if stage { "unstage" } else { "stage" };
    // The write rides the head row's right end (`.git-file-write`), after the tally.
    head = head.child(small_button(s, &format!("git-file-write-{path}-{side}"), label.to_string(), true, !busy, move |st: &mut State| write_paths(st, write_kind, vec![row_path.clone()])).label(named));
    let mut out = col().key(format!("git-file-{path}-{side}")).w_full()
        .child(head.on_press(move |st: &mut State| toggle_diff(st, head_path.clone(), side)));
    if open_row {
        out = out.child(diff_body(s, &key));
    }
    out
}

const DANGLING: DiffState = DiffState { open: false, result: None };

/// The sample reading the stills draw (`status-git` scenes), in the protocol's own shape.
pub fn sample_reading() -> Reading {
    let now = crate::wall_ms();
    let value = serde_json::json!({
        "status": {
            "root": "/projects/awui", "branch": "rust", "head": "abc1234", "upstream": "origin/rust",
            "ahead": 2, "behind": 1, "operation": null,
            "lastCommit": {"hash": "abc1234", "subject": "Draw the chain", "author": "drishal", "at": now - 3_600_000.0},
            "stashes": 1,
            "files": [
                {"path": "src/web/net.ts", "staged": "modified", "unstaged": null, "added": 12, "removed": 3, "stagedLines": {"added": 12, "removed": 3}},
                {"path": "src/new-file.ts", "staged": null, "unstaged": "modified", "added": 5, "removed": 0, "unstagedLines": {"added": 5, "removed": 0}},
                {"path": "README.md", "staged": null, "unstaged": "untracked", "added": null, "removed": null},
            ],
            "counts": {"staged": 1, "changed": 1, "untracked": 1, "conflicts": 0},
            "added": 17, "removed": 3, "more": 2,
        },
        "direnv": {"rcPath": "/projects/awui/.envrc", "blocked": false, "allowed": true},
    });
    parse_reading(&value)
}

/// The still's chat (`status-git` scenes): a working session whose harness status line is set,
/// the seeded reading in the dock, and the panel open when asked.
pub fn scene(s: &mut State, panel_open: bool) {
    s.prefs = crate::prefs::Prefs::memory();
    s.session = Some(crate::session::Session::recorded("http://127.0.0.1:4783/", "chat-a", serde_json::json!({
        "chatId": "chat-a", "sessionId": "fake:chat-a", "harnessId": "fake", "title": "Ship it", "status": "running",
        "extensionStatus": {"fake:status": "Provider temporarily unavailable — retrying in 69s"},
        "items": [
            {"kind": "user", "id": "u1", "text": "Ship it", "at": 1796703001000_u64},
            {"kind": "assistant", "id": "a1", "text": "Working on it.", "at": 1796703002000_u64},
        ],
        "pending": [],
    })));
    s.working = true;
    s.git_ui.reading = Some(sample_reading());
    s.git_ui.chat_id = "chat-a".into();
    s.git_ui.at = crate::wall_ms();
    s.git_ui.open = panel_open;
}

fn diff_body(s: &State, key: &str) -> El {
    let t = &s.theme;
    let mut body = col().key(format!("git-file-body-{key}")).w_full().px(12.0).pb(10.0).gap(6.0);
    match s.git_ui.diffs.get(key).and_then(|state| state.result.as_ref()) {
        None => body = body.child(text("Loading…").font(theme::small()).color(t.muted)),
        Some(Err(error)) => body = body.child(text(error.clone()).font(theme::small()).color(t.danger).wrap()),
        Some(Ok(diff)) => {
            if let Some(typed) = &diff.diff {
                let rows = awui_view::fold::diff_rows(&serde_json::json!({"diff": typed}));
                body = body.child(crate::chat_ui::diff(t, &rows));
            } else {
                body = body.child(text(diff.note.clone().unwrap_or_else(|| "No changes to show".into())).font(theme::small()).color(t.muted));
            }
        }
    }
    body
}
