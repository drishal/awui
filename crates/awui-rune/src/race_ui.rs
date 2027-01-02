//! Races (`RacePanel.tsx`): one prompt sent to several worktree chats, and the room that compares them. The list names
//! each comparison; one race shows a card per member (what its chat is doing, what it changed against the fork point,
//! its answer), a file opens its diff under the card, one member can be picked as the winner (its branch kept, or its
//! changes applied to the project), and then the losers are cleaned up with the reasons git gives for keeping one. The
//! server holds every record; this draws it and asks. It sits in the same room over a dim as Compare agents.

use awui_api::{Race, RaceCleanupMember, RaceMember, RaceMemberStatus, ToolDiff};
use rune::{Color, El, Transition, col, el, row, text};
use rune_kit::ButtonVariant;

use crate::github_ui::{button, card, chip, notice};
use crate::theme::{self, Theme};
use crate::ui::{icon, icon_button, icons};
use crate::State;

/// What the room keeps.
#[derive(Default)]
pub struct RaceState {
    pub open: bool,
    /// The one comparison a read, pick or cleanup may apply to; member diffs use their chat too.
    pub waiting: Option<String>,
    /// Every comparison, newest first, once read (`None` while it loads).
    pub list: Option<Vec<Race>>,
    /// The comparison on screen; `None` shows the list.
    pub race: Option<Race>,
    pub error: Option<String>,
    pub busy: bool,
    /// "Apply its changes to this project" rather than "Keep its branch" when a winner is picked.
    pub apply: bool,
    /// The losers whose unmerged branch the person agreed to lose.
    pub discard: Vec<String>,
    /// What picking a winner said to do next.
    pub notice: Option<String>,
    /// What the last cleanup did to each loser.
    pub cleaned: Option<Vec<RaceCleanupMember>>,
    /// The file whose diff is open under its member: the chat, the path, and the diff (`None`: no change now).
    pub diff: Option<(String, String, Option<ToolDiff>)>,
    /// When the race on screen was last read, for the refresh while a member still runs.
    pub read_at: f64,
}

/// What the worker sends back.
impl RaceState {
    /// A list owns the room; a comparison answer belongs only to whichever race is currently drawn.
    pub(crate) fn accepts(&self, waiting: &str, race: &Race) -> bool {
        waiting == race.id && self.race.as_ref().is_none_or(|current| current.id == waiting)
    }
}

pub enum Reply {
    List(Result<Vec<Race>, String>),
    /// The id of the comparison that was open when its read began.
    Race(String, Result<Race, String>),
    /// A winner picked or a cleanup done: the race as it stands, and what to tell the person.
    Picked(Result<(Race, String), String>),
    Cleaned(Result<(Race, Vec<RaceCleanupMember>), String>),
    Diff(String, Result<(String, Option<ToolDiff>), String>),
}

/// The comparisons a window with no server shows: the recorded fixture with a second, still-running member beside it.
pub fn sample() -> Race {
    let mut race: Race = serde_json::from_str(include_str!("../../awui-api/tests/fixtures/race.json")).unwrap_or_default();
    race.winner_chat_id = None;
    if let Some(first) = race.members.first_mut() {
        first.winner = false;
        first.status = Some(RaceMemberStatus::Settled);
        first.answer = Some("Moved the greeting into its own module and covered it with a test.".into());
        first.files = Some(vec![
            serde_json::from_value(serde_json::json!({"path": "src/greeting.ts", "added": 18, "removed": 4, "binary": false})).unwrap_or_default(),
            serde_json::from_value(serde_json::json!({"path": "tests/greeting.test.ts", "added": 22, "removed": 0, "binary": false})).unwrap_or_default(),
        ]);
        first.added = Some(40);
        first.removed = Some(4);
    }
    let mut second = race.members.first().cloned().unwrap_or_default();
    second.chat_id = "88888888-8888-4888-8888-888888888888".into();
    second.harness_id = "claude".into();
    second.model = Some("opus-4.6".into());
    second.branch = "awui/compare-claude-3c4d".into();
    second.status = Some(RaceMemberStatus::Running);
    second.answer = None;
    second.added = Some(12);
    second.removed = Some(9);
    second.unmerged = Some(2);
    second.files = Some(vec![serde_json::from_value(serde_json::json!({"path": "src/greeting.ts", "added": 12, "removed": 9, "binary": false})).unwrap_or_default()]);
    race.members.push(second);
    race.prompt = "Move the greeting into its own module and test it".into();
    race
}

/// A harness as a person knows it ("Claude Code", not `claude`); an unknown one keeps its id.
fn display_name(id: &str) -> &str {
    match id {
        "pi" => "Pi",
        "omp" => "omp",
        "hermes" => "Hermes",
        "claude" => "Claude Code",
        "codex" => "Codex",
        "opencode" => "OpenCode",
        "grok" => "Grok Build",
        "dsh" => "DeepSeek Harness",
        "awui" => "Awui",
        "fake" => "Fake",
        "fake-b" => "Fake B",
        other => other,
    }
}

/// "now", "5m ago", "3h ago", "2d ago" for a server time in milliseconds.
fn ago(ms: Option<i64>) -> String {
    let Some(ms) = ms else { return String::new() };
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    match (now - ms / 1000).max(0) {
        0..=59 => "now".into(),
        age @ 60..=3599 => format!("{}m ago", age / 60),
        age @ 3600..=86_399 => format!("{}h ago", age / 3600),
        age => format!("{}d ago", age / 86_400),
    }
}

/// Whether a member of the race on screen still runs, so the room reads it again every few seconds.
pub fn any_running(r: &RaceState) -> bool {
    r.race.as_ref().is_some_and(|race| race.members.iter().any(|m| matches!(m.status, Some(RaceMemberStatus::Running))))
}

pub fn close(s: &mut State) {
    s.races.open = false;
    s.draft.focused = true;
}

fn status_chip(t: &Theme, member: &RaceMember) -> El {
    let word = awui_view::race::status_word(member.status.as_ref());
    let ink = match member.status {
        Some(RaceMemberStatus::Running) => t.accent,
        Some(RaceMemberStatus::Settled) => t.ok,
        Some(RaceMemberStatus::Failed) => t.danger,
        _ => t.muted,
    };
    chip(t, word, ink)
}

/// "+40 −4", the change against the fork point in the diff's own inks.
fn counts(t: &Theme, added: u64, removed: u64) -> El {
    row().gap(6.0).child(text(format!("+{added}")).font(theme::mono_small()).color(t.ok)).child(text(format!("−{removed}")).font(theme::mono_small()).color(t.danger))
}

/// What tells the members apart: an agent can run more than once in a comparison.
fn label_of(race: &Race, chat: &str) -> String {
    let names: Vec<String> = race.members.iter().map(|m| display_name(&m.harness_id).to_string()).collect();
    let at = race.members.iter().position(|m| m.chat_id == chat);
    at.and_then(|at| awui_view::race::member_labels(&race.members, &names).into_iter().nth(at)).unwrap_or_else(|| chat.to_string())
}

fn member_card(s: &State, race: &Race, member: &RaceMember) -> El {
    let t = &s.theme;
    let r = &s.races;
    let name = display_name(&member.harness_id);
    let mut head = row().w_full().gap(8.0).center_y().flex_wrap().child(text(name.to_string()).font(theme::heading()).color(t.text));
    let level = member.thinking_level.as_deref().filter(|l| !l.is_empty()).map(awui_view::model_label::level_title);
    let setup = [member.model.clone().filter(|m| !m.is_empty()), level.map(|l| l.to_string())].into_iter().flatten().collect::<Vec<_>>().join(" · ");
    if !setup.is_empty() {
        head = head.child(text(setup).font(theme::small()).color(t.muted).truncate().min_w(0.0).shrink());
    }
    head = head.child(status_chip(t, member));
    if member.winner {
        head = head.child(chip(t, "Winner", t.accent));
    }
    head = head.child(el().grow(1.0));
    if !matches!(member.status, Some(RaceMemberStatus::Closed)) {
        let chat = member.chat_id.clone();
        head = head.child(button(s, &format!("race-open-{}", member.chat_id), "Open chat", ButtonVariant::Ghost, move |s| {
            close(s);
            s.open_work_chat(&chat);
        }));
    }
    if !member.winner {
        let chat = member.chat_id.clone();
        head = head.child(button(s, &format!("race-pick-{}", member.chat_id), "Pick", ButtonVariant::Outline, move |s| s.race_pick(&chat)).label(format!("Pick {}", label_of(race, &member.chat_id))).opacity(if r.busy { 0.45 } else { 1.0 }));
    }
    let mut facts = row()
        .w_full()
        .gap(10.0)
        .center_y()
        .child(counts(t, member.added.unwrap_or(0), member.removed.unwrap_or(0)));
    // The web's CodeBreakdown chip beside the counts: the changed lines split into the project's piles, and nothing
    // when every line is one pile (breakdown_text's rule). The rules are config.yml's, read at boot like the web's.
    if let Some(files) = member.files.as_deref() {
        let piles: Vec<awui_view::breakdown::BreakdownFile> = files.iter().map(|f| awui_view::breakdown::BreakdownFile { path: f.path.clone(), added: f.added as f64, removed: f.removed as f64, binary: Some(f.binary) }).collect();
        let rules = s.breakdown_rules.as_ref();
        let tally = awui_view::breakdown::breakdown(&piles, rules);
        if let Some(words) = awui_view::breakdown::breakdown_text(&tally) {
            facts = facts.child(text(words).key(format!("race-breakdown-{}", member.chat_id)).font(theme::small()).color(t.text_2));
        }
    }
    let facts = facts.child(text(member.branch.clone()).font(theme::mono_small()).color(t.muted).wrap_anywhere().grow(1.0).min_w(0.0));
    let mut body = col().w_full().px(14.0).py(12.0).gap(8.0).child(head).child(facts);
    if let Some(answer) = member.answer.as_deref().filter(|a| !a.is_empty()) {
        body = body.child(text(answer.to_string()).font(theme::small()).color(t.text_2).wrap());
    }
    let mut c = col().w_full();
    match member.files.as_deref() {
        Some(files) if !files.is_empty() => {
            let mut list = col().w_full().px(6.0).pb(6.0);
            for file in files {
                let (chat, path) = (member.chat_id.clone(), file.path.clone());
                let shown = r.diff.as_ref().is_some_and(|(c, p, _)| *c == member.chat_id && *p == file.path);
                let aside = if file.binary { text("binary").font(theme::label()).color(t.muted) } else { counts(t, file.added, file.removed) };
                let line = row()
                    .key(format!("race-file-{}-{}", member.chat_id, file.path))
                    .role("button")
                    .label(format!("Show the diff of {}", file.path))
                    .expanded(shown)
                    .focusable(true)
                    .w_full()
                    .h(30.0)
                    .px(8.0)
                    .gap(8.0)
                    .radius(8.0)
                    .center_y()
                    .hover(t.hover())
                    .fill(if shown { t.hover() } else { Color::p3(0.0, 0.0, 0.0).alpha(0.0) })
                    .on_press(move |s: &mut State| s.race_diff(&chat, &path))
                    .child(icon("f", icons::FILE, 13.0, t.muted))
                    .child(text(file.path.clone()).font(theme::mono_small()).color(t.text).truncate().grow(1.0).min_w(0.0))
                    .child(aside);
                list = list.child(line);
            }
            c = c.child(body).child(crate::ui::hairline(t)).child(list);
        }
        _ => c = c.child(body.child(text("Nothing changed against the fork point.").font(theme::label()).color(t.muted))),
    }
    // The open file's diff unfolds under the card's files, as the web's does under its member.
    if let Some((chat, path, diff)) = r.diff.as_ref().filter(|(chat, _, _)| *chat == member.chat_id) {
        let _ = chat;
        let mut well = col().key(format!("race-diff-{}", member.chat_id)).w_full().px(10.0).pb(10.0).gap(6.0).child(text(path.clone()).font(theme::mono_small()).color(t.muted).truncate());
        well = match diff {
            Some(diff) => {
                let rows = awui_view::fold::diff_rows(&serde_json::json!({ "diff": diff }));
                well.child(crate::chat_ui::diff(t, &rows))
            }
            None => well.child(text("No change in this file now.").font(theme::label()).color(t.muted)),
        };
        c = c.child(well.transition(Transition::opacity()).transition_motion(theme::ENTER, theme::LEAVE));
    }
    let mut face = card(t, &format!("race-member-{}", member.chat_id), vec![c.growth(rune::GrowthSpec::default())]);
    if member.winner {
        face = face.border(1.0, t.accent.alpha(0.55));
    }
    face
}

/// The losers, once a winner is picked: what would keep each, the discard choice for an unmerged branch, the one action,
/// and what the last cleanup did.
fn cleanup_card(s: &State, race: &Race) -> El {
    let t = &s.theme;
    let r = &s.races;
    let losers: Vec<&RaceMember> = race.members.iter().filter(|m| !m.winner).collect();
    let mut body = col()
        .w_full()
        .px(14.0)
        .py(12.0)
        .gap(10.0)
        .child(text("Clean up the losers").font(theme::heading()).color(t.text))
        .child(text("Each worktree goes only when it has nothing left to lose; one whose branch this project does not have is kept, unless you choose to discard it.").font(theme::small()).color(t.muted).wrap());
    for member in &losers {
        let name = label_of(race, &member.chat_id);
        let mut line = row().key(format!("race-loser-{}", member.chat_id)).w_full().gap(10.0).center_y().child(text(name.to_string()).font(theme::small()).color(t.text)).child(text(awui_view::race::loser_state(member)).font(theme::small()).color(t.muted).truncate().grow(1.0).min_w(0.0));
        if member.unmerged.unwrap_or(0) > 0 {
            let on = r.discard.contains(&member.chat_id);
            let chat = member.chat_id.clone();
            let flip = move |s: &mut State| {
                if let Some(at) = s.races.discard.iter().position(|c| *c == chat) {
                    s.races.discard.remove(at);
                } else {
                    s.races.discard.push(chat.clone());
                }
            };
            line = line.child(text("Discard its branch").font(theme::small()).color(t.text_2).on_press(flip.clone())).child(crate::controls::switch(s, format!("race-discard-{}", member.chat_id), on, "Discard its branch", flip));
        }
        body = body.child(line);
    }
    if losers.is_empty() {
        body = body.child(text("Only the winner is left.").font(theme::small()).color(t.muted));
    } else {
        let n = losers.len();
        body = body.child(row().w_full().child(button(s, "race-cleanup", &format!("Clean up {n} loser{}", if n == 1 { "" } else { "s" }), ButtonVariant::Contrast, |s| s.race_cleanup()).opacity(if r.busy { 0.45 } else { 1.0 })));
    }
    if let Some(cleaned) = &r.cleaned {
        let mut done = col().key("race-cleaned").w_full().gap(4.0);
        for row_ in cleaned {
            let name = label_of(race, &row_.chat_id);
            done = done.child(text(format!("{name}: {}", awui_view::race::cleanup_word(row_.reason.as_deref()))).font(theme::label()).color(t.text_2).wrap());
        }
        body = body.child(done.transition(Transition::opacity()).transition_motion(theme::ENTER, theme::LEAVE));
    }
    card(t, "race-cleanup-card", vec![body])
}

fn race_view(s: &State, race: &Race) -> El {
    let t = &s.theme;
    let r = &s.races;
    let meta = [race.workspace_name.clone(), format!("from {}", race.base), ago(race.created_at)].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(" · ");
    let mut body = col()
        .key("race-one")
        .w_full()
        .gap(12.0)
        .child(text(meta).font(theme::label()).color(t.muted))
        .child(row().w_full().px(14.0).py(10.0).radius(10.0).fill(t.hover()).child(text(race.prompt.clone()).font(theme::body()).color(t.text).wrap().grow(1.0).min_w(0.0)));
    if race.winner_chat_id.is_none() {
        body = body.child(
            row()
                .w_full()
                .gap(12.0)
                .center_y()
                .child(text("Picking a winner").font(theme::small()).color(t.muted))
                .child(crate::settings_ui::segmented(t, "race-mode", &["Keep its branch", "Apply its changes"], usize::from(r.apply), |s, i| s.races.apply = i == 1)),
        );
    }
    for member in &race.members {
        body = body.child(member_card(s, race, member));
    }
    // What picking said to do next is guidance, not a warning: the info mark in the accent's wash.
    if let Some(words) = &r.notice {
        body = body.child(
            row()
                .key("race-notice")
                .w_full()
                .px(12.0)
                .py(8.0)
                .gap(8.0)
                .radius(8.0)
                .fill(t.accent.alpha(0.10))
                .border(1.0, t.accent.alpha(0.35))
                .transition(Transition::opacity())
                .transition_motion(theme::ENTER, theme::LEAVE)
                .child(el().mt(2.0).child(icon("n", icons::INFO, 13.0, t.accent)))
                .child(text(words.clone()).font(theme::small()).color(t.text_2).wrap().grow(1.0).min_w(0.0)),
        );
    }
    if race.winner_chat_id.is_some() {
        body = body.child(cleanup_card(s, race));
    }
    body
}

fn list_view(s: &State) -> El {
    let t = &s.theme;
    let mut body = col().key("race-list").w_full().gap(8.0).child(text("One prompt, several worktree chats. Compare them here, keep a winner, and clean up the rest.").font(theme::small()).color(t.muted).wrap());
    match &s.races.list {
        None => body = body.child(text("Loading…").font(theme::small()).color(t.muted)),
        Some(list) if list.is_empty() => body = body.child(text("No comparisons yet. Start one from the palette: “Compare agents”.").font(theme::small()).color(t.muted).wrap()),
        Some(list) => {
            for race in list {
                let id = race.id.clone();
                let n = race.members.len();
                let meta = format!("{n} agent{} · {}{}", if n == 1 { "" } else { "s" }, ago(race.created_at), if race.winner_chat_id.is_some() { " · winner picked" } else { "" });
                let readout = awui_view::race::RaceReadout::of(race);
                let ink = match readout {
                    awui_view::race::RaceReadout::Chosen => t.ok,
                    awui_view::race::RaceReadout::Working => t.accent,
                    awui_view::race::RaceReadout::AwaitingReview => t.warn,
                };
                let line = row()
                    .key(format!("race-row-{}", race.id))
                    .role("button")
                    .label(format!("Open the comparison: {}", race.prompt))
                    .focusable(true)
                    .w_full()
                    .px(12.0)
                    .py(10.0)
                    .gap(10.0)
                    .radius(10.0)
                    .center_y()
                    .fill(crate::context_ui::face(t))
                    .border(1.0, t.hairline())
                    .hover(t.raised())
                    .on_press(move |s: &mut State| s.open_race(Some(id.clone())))
                    .child(icon("split", icons::SPLIT, 14.0, t.muted))
                    .child(
                        col()
                            .grow(1.0)
                            .min_w(0.0)
                            .gap(2.0)
                            .child(text(if race.prompt.is_empty() { "Comparison".to_string() } else { race.prompt.clone() }).font(theme::body_medium_13()).color(t.text).truncate())
                            .child(text(format!("{} · {meta}", race.workspace_name)).font(theme::label()).color(t.muted).truncate()),
                    )
                    .child(chip(t, readout.word(), ink))
                    .child(icon("go", icons::CHEVRON_RIGHT, 12.0, t.muted));
                body = body.child(crate::ripple::on(line, &format!("race-row-{}", race.id), 10.0, t.text, 0.10));
            }
        }
    }
    body
}

pub fn dialog(s: &State, window: (f32, f32)) -> El {
    let t = &s.theme;
    let r = &s.races;
    let mut head = row().key("race-head").w_full().h(52.0).px(14.0).gap(6.0).center_y();
    if r.race.is_some() {
        head = head.child(icon_button("race-back", icons::CHEVRON_LEFT, "All comparisons", t.muted, t).on_press(|s: &mut State| s.open_race(None)));
    } else {
        head = head.child(el().w(6.0));
    }
    head = head
        .child(text(if r.race.is_some() { "Comparison" } else { "Races" }).font(theme::title()).color(t.text).truncate().grow(1.0).min_w(0.0))
        // The web's manual Refresh (RacePanel's race-head in both views): a word, not only an icon, beside Close.
        .child(button(s, "race-refresh", "Refresh", ButtonVariant::Ghost, |s: &mut State| s.race_refresh()).opacity(if r.busy { 0.45 } else { 1.0 }))
        .child(icon_button("race-close", icons::X, "Close races", t.muted, t).on_press(|s: &mut State| close(s)));
    let mut body = col().key("race-body").w_full().px(20.0).pb(20.0).gap(12.0);
    if let Some(error) = &r.error {
        body = body.child(notice(t, "race-error", error, t.danger));
    }
    body = body.child(match &r.race {
        Some(race) => race_view(s, race),
        None => list_view(s),
    });
    let room = col()
        .key("race-room")
        .w((window.0 - 64.0).clamp(340.0, 760.0))
        .max_h(window.1 - 64.0)
        .radius(14.0)
        .clip_rounded(14.0)
        .fill(t.card())
        .border(1.0, t.hairline())
        .shadow(2.0, 6.0, t.shadow_near()).shadow(16.0, 40.0, t.shadow_far())
        .on_press(|_s: &mut State| {})
        .on_escape(|s: &mut State, _tx: &mut rune::Tx| close(s))
        .transition(theme::dialog())
        .transition_motion(theme::SPRING_ANIM, theme::LEAVE)
        .child(head)
        .child(col().key("race-scroll").w_full().max_h((window.1 - 64.0 - 52.0).max(160.0)).scroll(rune::ScrollSpec { stick_bottom: false }).child(body));
    let scrim = col()
        .key("race-scrim")
        .absolute(0.0, 0.0)
        .w(window.0)
        .h(window.1)
        .center()
        .on_press(|s: &mut State| close(s))
        .child(room);
    crate::dialog::modal(scrim, "race", window, Color::p3(0.0, 0.0, 0.0).alpha(0.40))
}
