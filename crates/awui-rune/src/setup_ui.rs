//! The first run (`SetupScreen.tsx`): two questions over the whole window, then awui. Which agents to use (the ones
//! found on this computer, each with its switch and, where the agent can be asked, its sign-in), and how to work (the
//! sidebar, the theme, both shown as they are picked). Nothing is saved until "Open awui"; Skip leaves every default
//! alone. Settings → Agents opens the same screens again. `awui_view::setup` holds the rules; the agents' own logins run
//! on the server, which opens the browser.

use std::collections::BTreeSet;
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::time::Duration;

use awui_client::{Client, HarnessStatus, ServerSettings, SetupInfo, ThemeChoice};
use awui_view::setup::{SetupAction, SetupRow, setup_patch, setup_rows, setup_toggle, setup_waiting};
use rune::{El, ScrollSpec, Shadow, TextStyle, Transition, Tx, col, el, row, text};

use crate::State;
use crate::appearance_ui::resolve_theme;
use crate::theme::{self, Theme};
use crate::ui::{SmallTone, action, hairline, icon, icons, small_action};

const COLUMN: f32 = 560.0;
const PAD: f32 = 16.0;
/// The column inside a 480 px window: under it the web's own narrow rules apply.
const NARROW: f32 = 448.0;
/// How often a waiting sign-in is looked at.
const POLL_S: f64 = 1.2;
const OTHERS: &str = "setup-others";

#[derive(Default)]
pub struct Setup {
    pub open: bool,
    /// Opened from Settings: it can be closed without an answer.
    again: bool,
    second: bool,
    /// A step was changed by hand, so the next one slides in from its side.
    moved: bool,
    /// Every agent, the switched-off ones included; `State::harnesses` may hold only those that are on.
    harnesses: Vec<HarnessStatus>,
    info: Option<SetupInfo>,
    off: Vec<String>,
    inbox: bool,
    theme: Option<ThemeChoice>,
    others_open: bool,
    busy: BTreeSet<String>,
    checking: bool,
    saving: bool,
    error: Option<String>,
    /// Questions still out, and when a waiting sign-in is next looked at.
    asked: usize,
    look_at: f64,
    answers: Option<(Sender<Answer>, Receiver<Answer>)>,
}

enum Answer {
    Found { harnesses: Option<Vec<HarnessStatus>>, info: Result<SetupInfo, String> },
    Checked(Vec<HarnessStatus>, Result<SetupInfo, String>),
    Acted(String, Option<HarnessStatus>, Result<SetupInfo, String>),
    Looked(Result<SetupInfo, String>),
    Saved(Box<Result<(ServerSettings, Vec<HarnessStatus>), String>>),
}

/// The server says this computer has not been asked yet.
pub fn wanted(boot: &awui_client::Bootstrap) -> bool {
    boot.extra.get("setup").and_then(serde_json::Value::as_str) == Some("pending")
}

/// Open the screens and look for agents. `again` is the way in from Settings.
pub fn open(s: &mut State, harnesses: Vec<HarnessStatus>, again: bool) {
    let saved = s.settings.draft.as_ref().map(|draft| draft.saved_values().harnesses_off.clone());
    let off = saved.unwrap_or_else(|| harnesses.iter().filter(|h| h.enabled == Some(false)).map(|h| h.id.clone()).collect());
    let scheme = !s.appearance.server_theme.vars.is_empty();
    let theme = match &s.appearance.theme {
        Some(theme @ (ThemeChoice::Light | ThemeChoice::Dark | ThemeChoice::System)) => theme.clone(),
        _ if scheme => ThemeChoice::Base16,
        _ => ThemeChoice::System,
    };
    s.setup = Setup { open: true, again, harnesses, off, inbox: s.inbox_by_default, theme: Some(theme), ..Setup::default() };
    ask(s, |client| Answer::Found { info: client.setup(true).map_err(words), harnesses: client.bootstrap().ok().map(|boot| boot.harnesses) });
}

/// Settings → Agents, "Run setup again".
pub fn again(s: &mut State) {
    let all = s.settings.draft.as_ref().map(|draft| draft.view().harness_statuses().to_vec()).filter(|all| !all.is_empty());
    let harnesses = all.unwrap_or_else(|| s.harnesses.clone());
    s.settings.open = false;
    open(s, harnesses, true);
}

fn words(error: awui_client::ClientError) -> String { error.to_string() }

/// Put a question to the server off this thread; its answer lands in `poll`. A window with no server asks nothing.
fn ask(s: &mut State, question: impl FnOnce(&Client) -> Answer + Send + 'static) -> bool {
    let Some(client) = crate::metadata_client(s) else { return false };
    let (answers, _) = s.setup.answers.get_or_insert_with(channel);
    let answers = answers.clone();
    s.setup.asked += 1;
    std::thread::spawn(move || { let _ = answers.send(question(&client)); });
    true
}

fn go(s: &mut State, second: bool) {
    s.setup.moved = true;
    s.setup.error = None;
    s.setup.second = second;
}

fn act(s: &mut State, id: String, what: SetupAction) {
    s.setup.error = None;
    let asked = id.clone();
    let sent = ask(s, move |client| match what {
        SetupAction::Check => {
            let status = client.harness_check(&asked).map_err(words);
            let info = match &status { Ok(_) => client.setup(true).map_err(words), Err(error) => Err(error.clone()) };
            Answer::Acted(asked, status.ok(), info)
        }
        _ => { let info = client.setup_sign_in(&asked, what == SetupAction::SignIn).map_err(words); Answer::Acted(asked, None, info) }
    });
    if sent { s.setup.busy.insert(id); }
}

/// Ask again about every agent that is missing or would not start, all at once.
fn check_all(s: &mut State) {
    let rows = setup_rows(&s.setup.harnesses, s.setup.info.as_ref());
    let ids: Vec<String> = rows.found.iter().chain(&rows.others).filter(|row| !row.ready).map(|row| row.harness.id.clone()).collect();
    s.setup.error = None;
    s.setup.checking = ask(s, move |client| {
        let fresh = std::thread::scope(|scope| {
            let checks: Vec<_> = ids.iter().map(|id| scope.spawn(move || client.harness_check(id).ok())).collect();
            checks.into_iter().filter_map(|check| check.join().ok().flatten()).collect()
        });
        Answer::Checked(fresh, client.setup(true).map_err(words))
    });
}

fn skip(s: &mut State) {
    // Refused or lost, it is only asked again next time.
    if !s.setup.again { ask(s, |client| Answer::Looked(client.save_setup("skipped").map_err(words))); }
    close(s);
}

/// Leave the screens, in the look that is saved.
fn close(s: &mut State) {
    s.setup.open = false;
    let saved = resolve_theme(s.appearance.theme.as_ref(), Some(&s.appearance.server_theme), s.settings.light);
    crate::theme_menu::paint(s, saved);
}

fn finish(s: &mut State) {
    let theme = serde_json::to_value(&s.setup.theme).ok().and_then(|theme| theme.as_str().map(str::to_string)).unwrap_or_else(|| "system".into());
    let patch = setup_patch(&s.setup.off, if s.setup.inbox { "inbox" } else { "agents" }, &theme, &s.setup.harnesses);
    s.setup.error = None;
    s.setup.saving = ask(s, move |client| Answer::Saved(Box::new((|| {
        let settings = client.save_settings(&patch).map_err(words)?;
        // The answers are in; a lost note of it only means being asked once more.
        let _ = client.save_setup("completed");
        Ok((settings, client.bootstrap().map_err(words)?.harnesses))
    })())));
    // A window with no server (the demo) has nothing to save.
    if !s.setup.saving { close(s); }
}

fn pick_theme(s: &mut State, choice: ThemeChoice) {
    let look = resolve_theme(Some(&choice), Some(&s.appearance.server_theme), s.settings.light);
    s.setup.theme = Some(choice);
    crate::theme_menu::paint(s, look);
}

/// A fresh status takes the place of the one this screen and the window had.
fn apply_status(s: &mut State, status: HarnessStatus) {
    if let Some(row) = s.setup.harnesses.iter_mut().find(|row| row.id == status.id) { *row = status.clone(); }
    crate::agents_ui::apply_status(s, status);
}

/// Land what the server answered, and keep looking while a sign-in waits for the person.
pub fn poll(s: &mut State, t: f64, tx: &mut Tx) -> bool {
    let mut changed = false;
    loop {
        let Some((_, answers)) = &s.setup.answers else { break };
        let answer = match answers.try_recv() { Ok(answer) => answer, Err(TryRecvError::Empty | TryRecvError::Disconnected) => break };
        s.setup.asked = s.setup.asked.saturating_sub(1);
        s.setup.look_at = t + POLL_S;
        changed = true;
        land(s, answer, tx);
    }
    if s.setup.asked > 0 { tx.wake_after(Duration::from_millis(16)); return changed; }
    if s.setup.open && s.setup.look_at.is_finite() && setup_waiting(s.setup.info.as_ref()) {
        if t >= s.setup.look_at { ask(s, |client| Answer::Looked(client.setup(false).map_err(words))); tx.wake_after(Duration::from_millis(16)); }
        else { tx.wake_after(Duration::from_secs_f64(s.setup.look_at - t)); }
    }
    changed
}

fn land(s: &mut State, answer: Answer, tx: &mut Tx) {
    match answer {
        Answer::Found { harnesses, info } => {
            if let Some(harnesses) = harnesses { s.setup.harnesses = harnesses; }
            // A server without these routes still lists its agents: they simply carry no sign-in.
            s.setup.info = Some(info.unwrap_or_default());
        }
        Answer::Checked(fresh, info) => {
            s.setup.checking = false;
            for status in fresh { apply_status(s, status); }
            take_info(s, info);
        }
        Answer::Acted(id, status, info) => {
            s.setup.busy.remove(&id);
            if let Some(status) = status { apply_status(s, status); }
            take_info(s, info);
        }
        Answer::Looked(info) => if let Ok(info) = info { s.setup.info = Some(info) },
        Answer::Saved(saved) => {
            s.setup.saving = false;
            match *saved {
                Ok((settings, harnesses)) => saved_answers(s, settings, &harnesses, tx),
                Err(error) => s.setup.error = Some(error),
            }
        }
    }
}

fn take_info(s: &mut State, info: Result<SetupInfo, String>) {
    match info { Ok(info) => s.setup.info = Some(info), Err(error) => s.setup.error = Some(error) }
}

/// The saved answers become this window's own: its look, its sidebar, and the agents its menus offer.
fn saved_answers(s: &mut State, settings: ServerSettings, harnesses: &[HarnessStatus], tx: &mut Tx) {
    s.inbox_by_default = settings.values.sidebar_layout.as_deref() == Some("inbox");
    // The answer just given is newer than whatever this window's own switch was left at.
    for key in ["unifiedNavigation", "unifiedSessions"] { s.prefs.remove(key); }
    s.settings.draft = Some(awui_view::settings::SettingsDraft::from_responses(settings, harnesses));
    s.settings.reseed();
    crate::appearance_ui::apply(s, tx);
    s.harnesses = harnesses.to_vec();
    close(s);
    s.boot_start();
}

pub fn view(s: &State, window: (f32, f32)) -> Option<El> {
    if !s.setup.open { return None; }
    let t = &s.theme;
    let column = COLUMN.min(window.0);
    let inner = column - PAD * 2.0;
    let rows = setup_rows(&s.setup.harnesses, s.setup.info.as_ref());
    let step = if s.setup.second { look_step(s, &rows.found, inner) } else { agents_step(s, &rows, inner) };
    let from = if s.setup.second { 18.0 } else { -18.0 };
    let enter = if s.setup.moved { Transition::offset(from, 0.0).combined(Transition::opacity()) } else { Transition::identity() };
    // From one height on both steps, so the question does not jump between them.
    let body = col().key("setup-column").w(column).px(PAD).pt((window.1 * 0.11).clamp(24.0, 112.0)).pb(24.0)
        .child(steps(s))
        .child(step.key(if s.setup.second { "setup-look" } else { "setup-agents" }).w_full()
            .transition(Transition::asymmetric(enter, Transition::identity())).transition_motion(theme::SPRING_ANIM, rune::Anim::INSTANT));
    let scroll = col().key(if s.setup.second { "setup-scroll-look" } else { "setup-scroll-agents" }).w_full().grow(1.0).min_h(0.0).items_center().scroll(ScrollSpec { stick_bottom: false }).child(body);
    Some(col().key("setup").absolute(0.0, 0.0).w(window.0).h(window.1).fill(t.bg)
        .role("dialog").label("Set up awui")
        .modal(false, |_: &mut State| {})
        .on_press(|_: &mut State| {})
        .on_escape(|s: &mut State, _tx: &mut Tx| if s.setup.again && !s.setup.saving { skip(s) })
        .transition(Transition::opacity()).transition_motion(theme::ENTER, theme::LEAVE)
        .child(scroll).child(foot(s, column)))
}

fn foot(s: &State, column: f32) -> El {
    let t = &s.theme;
    let setup = &s.setup;
    let mut bar = row().key("setup-foot").w(column).px(PAD).py(12.0).gap(12.0).center_y();
    bar = if setup.second {
        let back = action(t, "setup-back", "Back", SmallTone::Neutral, !setup.saving, None);
        bar.child(if setup.saving { back } else { back.on_press(|s: &mut State| go(s, false)) })
    } else {
        // A ghost's words, not its unseen box, stand on the column's edge.
        bar.child(action(t, "setup-skip", if setup.again { "Cancel" } else { "Skip setup" }, SmallTone::Ghost, true, None).ml(-15.0).on_press(skip))
    };
    bar = bar.child(match &setup.error {
        Some(error) => text(error.clone()).key("setup-error").role("alert").font(theme::small()).color(t.danger).wrap().grow(1.0).min_w(0.0),
        None => el().grow(1.0),
    });
    bar = if setup.second {
        let open = action(t, "setup-open", if setup.saving { "Saving…" } else { "Open awui" }, SmallTone::Primary, !setup.saving, None);
        bar.child(if setup.saving { open } else { open.on_press(finish) })
    } else {
        bar.child(action(t, "setup-continue", "Continue", SmallTone::Primary, true, None).on_press(|s: &mut State| go(s, true)))
    };
    col().key("setup-foot-bar").w_full().items_center().child(hairline(t)).child(bar)
}

/// The two-step track (`.acp-steps`): a raised face on the step that is open, a check on the one that is done.
fn steps(s: &State) -> El {
    let t = &s.theme;
    let mut track = row().key("setup-steps").role("list").label("Setup steps").w(220.0).mb(24.0).padding(3.0).gap(4.0).radius(8.0).fill(t.hover());
    for (i, name) in ["Agents", "Look"].into_iter().enumerate() {
        let second = i == 1;
        let here = s.setup.second == second;
        let done = s.setup.second && !second;
        let mark = el().key("num").size(18.0, 18.0).radius(9.0).center();
        let mark = if here { mark.fill(t.text).child(number(i, t.bg)) }
            else if done { mark.child(icon("done", icons::CHECK, 12.0, t.ok)) }
            else { mark.border(1.0, t.hairline_strong()).child(number(i, t.muted)) };
        let mut step = row().key(format!("setup-step-{}", i + 1)).role("button").label(name).focusable(true).grow(1.0).min_w(0.0).px(10.0).py(5.0).gap(8.0).radius(6.0).center_y()
            .motion(theme::SPRING)
            .child(mark)
            .child(text(name).font(theme::small()).color(if here { t.text } else if done { t.text_2 } else { t.muted }).truncate());
        step = if here { step.a11y_selected(true).fill(t.raised()).border(1.0, t.hairline()) } else { step.hover(t.hover()) };
        if !here && !s.setup.saving { step = step.on_press(move |s: &mut State| go(s, second)); }
        track = track.child(step);
    }
    track
}

fn number(i: usize, ink: rune::Color) -> El { text((i + 1).to_string()).font(TextStyle::new(10.0, 600.0).lh(13.0)).color(ink) }

fn question(t: &Theme, words: &str, sub: &str) -> El {
    col().key("setup-question").w_full().gap(6.0).mb(20.0)
        .child(text(words.to_string()).key("setup-title").role("heading").font(TextStyle::new(24.0, 600.0).lh(30.0)).color(t.text).wrap())
        .child(text(sub.to_string()).font(TextStyle::new(14.0, 400.0).lh(21.0)).color(t.muted).wrap())
}

fn agents_step(s: &State, rows: &awui_view::setup::SetupRows, inner: f32) -> El {
    let narrow = inner < NARROW;
    let t = &s.theme;
    let setup = &s.setup;
    let on: Vec<&str> = rows.found.iter().filter(|row| row.ready && !setup.off.contains(&row.harness.id)).map(|row| row.harness.id.as_str()).collect();
    let mut body = col().child(question(t, "Which agents do you use?", if setup.info.is_none() { "Looking for the agents on this computer…" }
        else if rows.found.is_empty() { "awui works with the coding agents on this computer, and found none yet. Install one, then check again." }
        else { "awui found these on this computer. They keep their own accounts and settings." }));
    let list = |key: &str, label: &str| col().key(key.to_string()).role("list").label(label.to_string()).w_full().gap(8.0);
    if !rows.found.is_empty() {
        let mut found = list("setup-found", "Agents on this computer");
        for row in &rows.found {
            let id = row.harness.id.as_str();
            let is_on = !setup.off.iter().any(|off| off == id);
            found = found.child(agent_row(s, row, is_on, on.len() > 1 && on[0] == id, is_on && on.len() == 1, narrow));
        }
        body = body.child(found);
    }
    if !rows.others.is_empty() {
        let mut others = list("setup-other-list", "Other agents");
        for row in &rows.others { others = others.child(agent_row(s, row, false, false, false, narrow)); }
        if rows.found.is_empty() {
            body = body.child(others);
        } else {
            let count = rows.others.len();
            body = body.child(more(s, &format!("{count} more agent{} awui works with", if count == 1 { "" } else { "s" }))).child(others_fold(s, others));
        }
    }
    let idle = !setup.checking && setup.info.is_some();
    let check = small_action(t, "setup-check", if setup.checking { "Checking…" } else { "Check again" }, SmallTone::Ghost, idle, (!setup.checking).then_some(icons::REFRESH));
    body.child(row().w_full().mt(8.0).child(if idle { check.on_press(check_all) } else { check }))
}

/// The line that opens the agents that are not here.
fn more(s: &State, words: &str) -> El {
    let t = &s.theme;
    let open = s.setup.others_open;
    let turn = crate::fold_give::turn(s, OTHERS).unwrap_or(if open { 1.0 } else { 0.0 });
    let chevron = el().size(12.0, 12.0).rotate(crate::fold_give::angle(0.0, std::f32::consts::FRAC_PI_2, turn))
        .rotate_motion(if crate::fold_give::driving(s, OTHERS) { rune::Anim::INSTANT } else { theme::FOLD_TURN })
        .child(icon("g", icons::CHEVRON_RIGHT, 12.0, t.muted));
    let line = row().key("setup-more").role("button").label(words.to_string()).expanded(open).focusable(true).w_full().h(32.0).my(8.0).px(12.0).gap(8.0).radius(8.0).center_y().hover(t.hover())
        .on_press(|s: &mut State, tx: &mut Tx| {
            s.setup.others_open = !s.setup.others_open;
            crate::fold_give::start(s, OTHERS, s.setup.others_open, tx);
        })
        .child(chevron).child(text(words.to_string()).font(theme::small()).color(t.text_2));
    crate::ripple::row(line, "setup-more", 8.0, t.text, 0.16)
}

fn others_fold(s: &State, list: El) -> El {
    let open = s.setup.others_open;
    let mut body = crate::fold_give::sized(col(), open, crate::fold_give::height(s, OTHERS)).key("setup-others-body").w_full().clip_rounded(8.0).fold_glide(crate::fold_give::spring(s, open));
    if open || crate::fold_give::shutting(s, OTHERS) {
        body = body.child(crate::fold_give::measured(col().key(crate::fold_give::unfurl_key(OTHERS)).w_full().child(list), OTHERS));
    }
    body
}

fn agent_row(s: &State, line: &SetupRow, on: bool, first: bool, last_on: bool, narrow: bool) -> El {
    let t = &s.theme;
    let harness = &line.harness;
    let (id, name) = (harness.id.clone(), harness.display_name.as_str());
    let hue = crate::harness_mark::accent(t, &harness.accent);
    let mut title = row().gap(8.0).center_y().child(text(name.to_string()).font(TextStyle::new(14.0, 500.0).lh(21.0)).color(t.text).truncate());
    if first { title = title.child(crate::agents_ui::start_chip(t, format!("setup-{id}-first"), "Starts first")); }
    let ink = if line.caution { theme::srgb_mix(t.warn, t.muted, 0.2) } else { t.muted };
    let status = text(line.line.clone()).key("line").font(TextStyle::new(12.5, 400.0).lh(18.75)).color(ink);
    // What went wrong is read whole here: there is no other place that says it.
    let status = if line.caution { status.wrap() } else { status.truncate() };
    let words = col().grow(1.0).min_w(0.0).gap(2.0).child(title).child(status);
    let dim = if line.ready && !on { 0.5 } else { 1.0 };
    let busy = s.setup.busy.contains(&id);
    let mut head = row().w_full().min_h(38.0).gap(10.0).center_y()
        .child(crate::start_extras_ui::harness_mark_el(harness, 18.0, hue, "mark").opacity(dim))
        .child(words.opacity(dim));
    // A waiting sign-in has the most to say and to press: on a phone its buttons take a line of their own.
    let mut below = (narrow && line.action == Some(SetupAction::Cancel)).then(|| row().key("wait").w_full().pl(28.0).pt(4.0).pb(2.0).gap(10.0).center_y());
    if line.action == Some(SetupAction::Cancel) && below.is_none() { head = head.child(waiting_mark(s)); }
    let page = |key: &str, label: &str, url: &str| {
        let url = url.to_string();
        small_action(t, format!("setup-{id}-{key}"), label, SmallTone::Neutral, true, None).on_press(move |s: &mut State| s.pending_open_url = Some(url.clone()))
    };
    let press = |key: &str, label: &str, tone: SmallTone, what: SetupAction| {
        let button = small_action(t, format!("setup-{id}-{key}"), label, tone, !busy, None);
        let id = id.clone();
        if busy { button } else { button.on_press(move |s: &mut State| act(s, id.clone(), what)) }
    };
    match (line.action, &line.page) {
        (Some(SetupAction::Install), Some(url)) => head = head.child(page("get", "Get it", url).label(format!("Get {name}"))),
        (Some(SetupAction::SignIn), _) => head = head.child(press("sign-in", "Sign in", SmallTone::Neutral, SetupAction::SignIn).label(format!("Sign in to {name}"))),
        (Some(SetupAction::Check), _) => head = head.child(press("retry", "Try again", SmallTone::Neutral, SetupAction::Check).label(format!("Try {name} again"))),
        (Some(SetupAction::Cancel), url) => {
            let mut put = |button: El| match below.take() { Some(line) => below = Some(line.child(button)), None => head = std::mem::replace(&mut head, row()).child(button) };
            if let Some(url) = url { put(page("page", "Open the page", url)); }
            put(press("cancel", "Cancel", SmallTone::Ghost, SetupAction::Cancel).label(format!("Cancel signing in to {name}")));
            below = below.map(|line| line.child(waiting_mark(s)));
        }
        _ => {}
    }
    if line.ready {
        let asked = id.clone();
        head = head.child(crate::controls::switch_enabled(s, format!("setup-{id}-switch"), on, &format!("Use {name}"), !last_on, move |s: &mut State| {
            let found = setup_rows(&s.setup.harnesses, s.setup.info.as_ref()).found;
            s.setup.off = setup_toggle(&found, &s.setup.off, &asked, !on);
        }));
    }
    col().key(format!("setup-agent-{id}")).role("listitem").w_full().px(12.0).py(6.0).radius(8.0).fill(t.bg).border(1.0, t.hairline())
        .transition(Transition::asymmetric(theme::rise(), Transition::identity())).transition_motion(theme::ENTER, rune::Anim::INSTANT)
        .frame_motion(theme::ENTER)
        .child(head).children(below)
}

fn waiting_mark(s: &State) -> El {
    let rays = icon("waiting", icons::RAYS, 14.0, s.theme.accent);
    if s.reduced { rays } else { crate::indicator::indicator(rays, rune::LoopSpec::rotation(2.6)) }
}

fn look_step(s: &State, found: &[SetupRow], inner: f32) -> El {
    let t = &s.theme;
    let agents: Vec<&HarnessStatus> = found.iter().filter(|row| row.ready && !s.setup.off.contains(&row.harness.id)).map(|row| &row.harness).collect();
    // A phone's width gives the cards less air, as the web does under 480 px.
    let (gap, pad) = if inner < NARROW { (8.0, 8.0) } else { (12.0, 12.0) };
    let wide = ((inner - gap) / 2.0).floor();
    let sidebar = |inbox: bool, key: &str, name: &str, note: &str| choice(s, key, name, Some(note), s.setup.inbox == inbox, wide, pad, sidebar_sample(s, inbox, &agents), move |s: &mut State| s.setup.inbox = inbox);
    let layouts = row().key("setup-layouts").role("radiogroup").label("Sidebar").w_full().gap(gap)
        .child(sidebar(false, "setup-by-agent", "By agent", "Pick an agent to see its projects and chats."))
        .child(sidebar(true, "setup-inbox", "One inbox", "Chats from every agent in one list."));

    let server = &s.appearance.server_theme;
    let mut options = vec![(ThemeChoice::System, "System".to_string(), vec![Theme::light(), Theme::dark()]), (ThemeChoice::Light, "Light".into(), vec![Theme::light()]), (ThemeChoice::Dark, "Dark".into(), vec![Theme::dark()])];
    if !server.vars.is_empty() {
        options.push((ThemeChoice::Base16, server.name.clone().unwrap_or_else(|| "Your theme".into()), vec![resolve_theme(Some(&ThemeChoice::Base16), Some(server), s.settings.light)]));
    }
    let count = options.len() as f32;
    let narrow = ((inner - gap * (count - 1.0)) / count).floor();
    let mut themes = row().key("setup-themes").role("radiogroup").label("Theme").w_full().gap(gap);
    for (value, name, faces) in options {
        let key = format!("setup-theme-{}", serde_json::to_value(&value).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default());
        let picked = s.setup.theme.as_ref() == Some(&value);
        themes = themes.child(choice(s, &key, &name, None, picked, narrow, pad, crate::theme_menu::swatch_of(s, &faces, narrow - pad * 2.0), move |s: &mut State| pick_theme(s, value.clone())));
    }
    let group = |name: &str, cards: El| col().w_full().gap(8.0).mb(20.0).child(text(name.to_string()).font(theme::body_medium_13()).color(t.text_2)).child(cards);
    col().child(question(t, "How would you like to work?", "You can change all of this later in Settings."))
        .child(group("Sidebar", layouts)).child(group("Theme", themes))
}

/// A card that is its own radio button: what it looks like, its name, and a line about it.
#[allow(clippy::too_many_arguments)]
fn choice(s: &State, key: &str, name: &str, note: Option<&str>, picked: bool, w: f32, pad: f32, picture: El, pick: impl Fn(&mut State) + 'static) -> El {
    let t = &s.theme;
    let mut title = row().w_full().h(21.0).mt(10.0).gap(8.0).center_y()
        .child(text(name.to_string()).font(TextStyle::new(14.0, 500.0).lh(21.0)).color(t.text).truncate().grow(1.0).min_w(0.0));
    if picked { title = title.child(icon("picked", icons::CHECK, 14.0, t.accent).transition(Transition::opacity()).transition_motion(theme::ENTER, rune::Anim::INSTANT)); }
    let mut card = col().key(key.to_string()).role("radio").label(name.to_string()).checked(picked).focusable(true).w(w).padding(pad).gap(2.0).radius(12.0)
        .fill(if picked { theme::srgb_mix(t.card(), t.accent, 0.08) } else { t.card() })
        .border(1.0, if picked { t.accent } else { t.hairline() })
        .on_press(pick)
        .child(picture).child(title);
    if picked { card = card.box_shadow(Shadow { x: 0.0, y: 0.0, blur: 0.0, spread: 1.0, color: t.accent, inset: false }); }
    else { card = card.hover(theme::srgb_mix(t.card(), t.text, 0.03)); }
    if let Some(note) = note { card = card.child(text(note.to_string()).font(TextStyle::new(12.5, 400.0).lh(17.5)).color(t.muted).wrap()); }
    card
}

const SAMPLE: [(&str, &str); 4] = [("Fix the login redirect", "2m"), ("Review the parser", "14m"), ("Tidy the readme", "1h"), ("Add a CSV export", "3h")];

/// A few rows of the sidebar being offered, drawn with the agents that were found.
fn sidebar_sample(s: &State, inbox: bool, agents: &[&HarnessStatus]) -> El {
    let t = &s.theme;
    let mark = |harness: &HarnessStatus, size: f32| crate::start_extras_ui::harness_mark_el(harness, size, crate::harness_mark::accent(t, &harness.accent), "mark");
    let mut head = row().w_full().h(18.0).gap(6.0).center_y().mb(2.0);
    if !inbox && let Some(first) = agents.first() { head = head.child(mark(first, 13.0)); }
    let name = if inbox { "Sessions" } else { agents.first().map_or("Your agent", |first| first.display_name.as_str()) };
    head = head.child(text(name.to_string()).font(TextStyle::new(12.0, 500.0).lh(18.0)).color(t.text).truncate().grow(1.0).min_w(0.0));
    if !inbox { head = head.child(icon("open", icons::CHEVRON_DOWN, 11.0, t.muted)); }
    let mut body = col().key("setup-sample").w_full().h(134.0).padding(12.0).gap(6.0).radius(8.0).clip_rounded(8.0).fill(t.surface).border(1.0, t.hairline()).child(head);
    for (i, (title, age)) in SAMPLE.into_iter().enumerate() {
        let mut line = row().w_full().h(18.0).gap(6.0).center_y();
        if inbox && !agents.is_empty() { line = line.child(mark(agents[i % agents.len()], 12.0)); }
        body = body.child(line.child(text(title).font(TextStyle::new(12.0, 400.0).lh(18.0)).color(t.text_2).truncate().grow(1.0).min_w(0.0))
            .child(text(age).font(TextStyle::new(11.0, 400.0).lh(16.5)).color(t.muted)));
    }
    body
}

/// The stills: agents in every state a first run meets. `second` shows the other question.
pub fn scene(s: &mut State, second: bool, empty: bool) {
    let agent = |id: &str, name: &str, accent: &str, version: Option<&str>, reason: Option<&str>| HarnessStatus {
        id: id.into(), display_name: name.into(), available: version.is_some() && !empty, version: version.filter(|_| !empty).map(Into::into), reason: reason.map(Into::into), accent: accent.into(),
        capabilities: Default::default(), base_id: None, version_detail: None, warnings: vec![], overrides: Default::default(), enabled: None, setup_command: None, icon: None,
    };
    let harnesses = vec![
        agent("claude", "Claude Code", "thinking", Some("2.4.1"), None),
        agent("codex", "Codex", "accent", Some("0.98.0"), None),
        agent("opencode", "OpenCode", "info", Some("2.0.3"), None),
        agent("omp", "omp", "ok", None, Some("omp exited with code 1 before it was ready")),
        agent("pi", "Pi", "orange", None, None),
        agent("grok", "Grok Build", "text-2", None, None),
    ];
    let told = |installed: bool, sign_in: Option<&str>| awui_client::SetupAgent { installed: installed && !empty, sign_in: sign_in.map(Into::into), install_page: Some("https://example.invalid/install".into()), sign_in_page: Some("https://example.invalid/sign-in".into()), sign_in_failed: false };
    let agents = [("claude", told(true, Some("out"))), ("codex", told(true, Some("waiting"))), ("opencode", told(true, None)), ("omp", told(true, None)), ("pi", told(false, None)), ("grok", told(false, None))];
    s.setup = Setup { open: true, second, harnesses, info: Some(SetupInfo { pending: true, agents: agents.into_iter().map(|(id, agent)| (id.to_string(), agent)).collect() }), off: vec!["opencode".into()], theme: Some(ThemeChoice::System), look_at: f64::INFINITY, ..Setup::default() };
}
