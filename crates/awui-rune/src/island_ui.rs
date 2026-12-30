//! The status island (`StatusIsland.tsx`): one surface above the prompt that says the thing that matters most, widens for
//! a moment when something changes, and opens upward into the sections the status stack used to keep on show. What it says
//! and when it peeks is `awui_view::island`; the sections themselves are `composer_ui`'s, `git_panel_ui`'s and `job_ui`'s, and with Live Island
//! chosen (`status_place: composer`) the Active work panel's too, which then has no pane of its own (`context_ui`).
//!
//! The pill is one button for its whole life: opening grows the surface around it, so the thing just pressed stays under
//! the pointer and pressing it again closes. The row it stands in never changes height. The surface hangs from that row's
//! foot and grows up over the transcript, so nothing it does moves the dock. Its box follows its layout on one spring,
//! which keeps its velocity when a peek is interrupted, and is damped for the trip it makes (the web's `island-motion.ts`):
//! it runs the same few points past its mark whether that is a word away or half the window.

use awui_view::delegated_tasks::{DelegatedTaskView, task_line, tasks_meta};
use awui_view::island::{self, COALESCE_MS, Event, Git, Input, Job, Mark, Note, Panel, PeekClock, Recap, Section, Side, Task};
use rune::{Color, Drag, El, LineCap, Path, Phase, ScrollSpec, Shadow, Shape, Spring, TextStyle, Transition, col, el, row, text};
use std::time::Duration;

use crate::theme::{self, Theme};
use crate::ui::{self, icon, icons};
use crate::{State, git_panel_ui};

/// The widest a pill gets, and the widest the open surface does (the web's `PILL_MAX` and `OPEN_MAX`).
const PILL_MAX: f32 = 480.0;
const OPEN_MAX: f32 = 560.0;
const OPEN_RADIUS: f32 = 16.0;
/// How much bigger a shut pill gets under the pointer (`SWELL_W`, `SWELL_H`): real points, so its words stay sharp.
const SWELL_W: f32 = 14.0;
const SWELL_H: f32 = 4.0;
/// How far a press squeezes the pill, the open surface and the bubble (`SQUEEZE`), and the spring they come back on.
const SQUEEZE_PILL: f32 = 0.94;
const SQUEEZE_OPEN: f32 = 0.988;
const SQUEEZE_BUBBLE: f32 = 0.88;
const PRESS: Spring = Spring::from_omega_zeta(21.9, 0.42);
/// How far the next section comes in from the side its tab is on, and the rows' rise with the step between them.
const PAGE: f32 = 72.0;
const RISE: f32 = 18.0;
const STEP: f32 = 0.04;
/// Leaving words and a leaving section: quick, but long enough to be seen going.
const AWAY: rune::Curve = rune::Curve::tween(0.18, theme::EASE_OUT);

/// How long its row takes to open for it, or to close after it: what stands above follows instead of jumping.
const ROW_FOR: f64 = 0.28;
const ROW_GAP: f32 = 6.0;
/// What the tallest section leaves free at the window's top: its header, and a little air under that.
const HEADER_GAP: f32 = 64.0;

/// What the surface is doing, which decides its spring: pouring open, drawn back in, another section, or a smaller change
/// (a peek, a hover, words that got longer).
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub(crate) enum Trip { Open, Shut, Turn, #[default] Settle }

/// The spring for a trip of `travel` points: its stiffness, damped to run `past` points beyond the mark (a spring's step
/// response solved back), and never more than 9 % of the way, or a two-point change would shake.
pub(crate) fn spring(trip: Trip, travel: f32) -> Spring {
    let (stiffness, past) = match trip {
        Trip::Open => (400.0f32, 11.0f32),
        Trip::Shut => (540.0, 7.0),
        Trip::Turn => (340.0, 6.0),
        Trip::Settle => (380.0, 5.0),
    };
    let l = (past / travel.abs().max(1.0)).min(0.09).ln();
    Spring::from_omega_zeta(stiffness.sqrt(), -l / (std::f32::consts::PI.powi(2) + l * l).sqrt())
}

/// What the island remembers between frames; what it says is read from the chat every time.
#[derive(Default)]
pub struct IslandUi {
    pub open: bool,
    /// The section last picked; a section that emptied gives way to what the pill names.
    pub picked: Option<Section>,
    /// Something in the chat changed since the last poll (`poll` looks for news only then).
    pub dirty: bool,
    /// What it is doing, and which way the last section change went (-1 to the left, 1 to the right, 0 for none since it opened).
    pub(crate) trip: Trip,
    page: f32,
    /// The section last on show, so one that empties while it is open gives way with the same slide a tab makes.
    shown: Option<Section>,
    /// The Context section's usage report stands open under its row; a row again each time the section comes up.
    pub(crate) report: bool,
    /// The pill is held down.
    pub pressed: bool,
    hover: bool,
    focus: bool,
    /// The shut pill's laid-out width, and what it was when the pointer came: the pill never shrinks under it.
    width: f32,
    held_width: f32,
    /// How tall it last stood open: the far side of a trip that is mostly up and down.
    tall: f32,
    pub(crate) peek: Option<Event>,
    clock: PeekClock,
    /// The chat last looked at and how it stood: what differs from it is news.
    baseline: Option<(String, Input)>,
    settle_at: Option<f64>,
    /// Activity was on show at the last poll; once it is left, what had ended by then is `seen` (by chat: a job's id is only
    /// its chat's own) and the pill stops naming it.
    looking: bool,
    seen: std::collections::HashSet<(String, String)>,
    /// When an ended job's moment on show is over (epoch ms): nothing else would wake a window at rest for it.
    gone_at: Option<f64>,
    /// Its row in the dock opening or closing: how much of it there was, since when, and whether it is to stay.
    row: Option<(f32, f64, bool)>,
    /// The words last drawn, so a change that arrives by itself still crosses over.
    said: String,
}

impl IslandUi {
    /// The pointer on it, or a keyboard in it: nothing peeks, so what is about to be pressed does not move away.
    fn held(&self) -> bool { self.hover || self.focus }

    #[cfg(test)]
    pub(crate) fn said(&self) -> &str { &self.said }

    fn spoke(&self) -> bool { self.said.starts_with("voice/") }

    /// How much of its row there is, for one that is (`there`) or is not to stay.
    fn row_share(&self, there: bool, now: f64) -> f32 {
        let Some((from, since, _)) = self.row else { return if there { 1.0 } else { 0.0 } };
        let left = 1.0 - ((now - since) / ROW_FOR).clamp(0.0, 1.0) as f32;
        let to = if there { 1.0 } else { 0.0 };
        to + (from - to) * left.powi(3)
    }

    /// Out of the way of what was just opened from it.
    pub fn close(&mut self) {
        if self.open { self.trip = Trip::Shut; }
        self.open = false;
    }

    /// The drop from the microphone has landed: it swells into dictation's face (`voice_ui::face`), and draws back after it.
    pub(crate) fn caught(&mut self) { self.trip = Trip::Open; }
    pub(crate) fn spoken(&mut self) { self.trip = Trip::Shut; }

    /// The usage report unfolds or folds: a trip as long as the surface is tall, so it lands without cutting into the row.
    pub(crate) fn fold_report(&mut self) {
        self.trip = Trip::Turn;
        self.report = !self.report;
    }

    pub(crate) fn open_at(&mut self, section: Section) {
        self.trip = Trip::Open;
        self.page = 0.0;
        self.picked = Some(section);
        self.shown = Some(section);
        self.report = false;
        self.peek = None;
        self.open = true;
    }
}

/// The tasks this chat delegated (`snapshot.delegated`, kept current by `task` events).
pub(crate) fn tasks(s: &State) -> Vec<DelegatedTaskView> {
    let Some(list) = s.session.as_ref().and_then(|session| session.value.get("delegated")).and_then(serde_json::Value::as_array) else { return Vec::new() };
    list.iter().filter_map(|task| serde_json::from_value::<DelegatedTaskView>(task.clone()).ok()).collect()
}

/// The chat's side chats (`snapshot.sideChats`, kept current by `side_chats` events).
fn sides(s: &State) -> Vec<Side> {
    let Some(list) = s.session.as_ref().and_then(|session| session.value.get("sideChats")).and_then(serde_json::Value::as_array) else { return Vec::new() };
    let word = |side: &serde_json::Value, key: &str| side.get(key).and_then(serde_json::Value::as_str).unwrap_or_default().to_string();
    list.iter().map(|side| Side { id: word(side, "id"), title: word(side, "title"), status: word(side, "status"), interrupted: side["interrupted"].as_bool() == Some(true) }).collect()
}

/// The chat as the island reads it.
pub(crate) fn input(s: &State) -> Input {
    let background = crate::composer_ui::shown_background(s);
    let panel = (crate::context_ui::in_island(s) && s.session.is_some()).then(|| Panel {
        more: crate::context_ui::island_more(s, &background),
        sides: sides(s),
        percent: crate::context_details::data(s).and_then(|data| data.context.percent),
    });
    let git = s.git_ui.status().map(|git| Git {
        branch: git.branch.clone(),
        head: git.head.clone(),
        files: git.files.len(),
        conflicts: git.counts.conflicts as usize,
        operation: git.operation.clone(),
    });
    Input {
        asking: !s.requests.is_empty(),
        working: s.working,
        notice: git_panel_ui::harness_notice(s),
        lost: s.lost_queue_notice,
        steering: s.queued.iter().filter(|row| row.steering).map(|row| row.text.clone()).collect(),
        follow_up: s.queued.iter().filter(|row| !row.steering).map(|row| row.text.clone()).collect(),
        chain: crate::chain_ui::steps(s).iter().map(|step| crate::chain_ui::step_text(s, step)).collect(),
        chain_paused: crate::chain_ui::paused(s),
        jobs: s.jobs.clone(),
        background: background.iter().map(|job| Job {
            id: job.id.clone(),
            label: awui_view::jobs::view_title(job).unwrap_or(&job.label).to_string(),
            status: job.status.clone(),
        }).collect(),
        tasks: tasks(s).into_iter().map(|task| {
            let over = task.state == "result_available";
            let ended = |outcome: &str| over && task.outcome.as_deref() == Some(outcome);
            Task { live: !over, done: ended("done"), failed: ended("failed"), id: task.id, title: task.title, asking: task.asking }
        }).collect(),
        seen: s.session.as_ref().map(|session| s.island.seen.iter().filter(|(chat, _)| *chat == session.chat_id).map(|(_, id)| id.clone()).collect()).unwrap_or_default(),
        todos: s.todos.iter().map(|todo| awui_view::todo_tree::TodoItem { phase: todo.phase.clone(), text: todo.text.clone(), status: todo.status.clone() }).collect(),
        recap: s.recap().map(|recap| Recap { counts: awui_view::work_recap::recap_counts(&recap.recap), failed: !recap.recap.issues.is_empty() || recap.recap.tests.iter().any(|test| test.failed == Some(true)) }),
        git,
        env: git_panel_ui::env_loaded(s),
        panel,
    }
}

/// News since the last look, and the peek it earns. Changes this close together are one: the baseline waits for the
/// timer, so three jobs that end at once are three. `t` is the window's clock in seconds.
pub fn poll(s: &mut State, t: f64, tx: &mut rune::Tx) -> bool {
    let now = t * 1000.0;
    let mut changed = false;
    if s.island.peek.is_some() {
        if now >= s.island.clock.until {
            s.island.peek = None;
            s.island.trip = Trip::Settle;
            tx.animated();
            changed = true;
        } else {
            crate::wake_again(tx, Duration::from_secs_f64(((s.island.clock.until - now) / 1000.0).max(0.001)));
        }
    }
    if let Some((_, since, _)) = s.island.row {
        if t - since > ROW_FOR { s.island.row = None; } else { tx.wake_after(Duration::ZERO); }
        changed = true;
    }
    let looking = s.island.open && s.island.shown == Some(Section::Activity);
    if std::mem::replace(&mut s.island.looking, looking) && !looking
        && let Some(chat) = s.session.as_ref().map(|session| session.chat_id.clone()).filter(|chat| s.island.baseline.as_ref().is_some_and(|(id, _)| id == chat)) {
        let current = input(s);
        s.island.seen.extend(island::ended_ids(&current).map(|id| (chat.clone(), id.to_string())));
        s.island.dirty = true;
    }
    if s.island.gone_at.is_some_and(|at| s.wall_now() >= at) {
        s.island.dirty = true;
        changed = true;
    }
    wake_gone(s, tx);
    let due = s.island.settle_at.is_some_and(|at| now >= at);
    if std::mem::take(&mut s.island.dirty) || due {
        let current = input(s);
        s.island.gone_at = awui_view::jobs::next_gone(&awui_view::jobs::chat_jobs(&s.chat_items), s.wall_now());
        wake_gone(s, tx);
        // Dictation needs the row whatever else there is to say, and even where the panel holds the status.
        let said = match (s.voice.speaking(), crate::composer_ui::status_in_panel(s)) {
            (true, _) => format!("voice/{}{}", s.voice.landed, said(&current)),
            (false, true) => NOTHING.to_string(),
            (false, false) => said(&current),
        };
        let chat = s.session.as_ref().map(|session| session.chat_id.clone()).unwrap_or_default();
        if s.island.baseline.is_none() {
            // The first look: how the chat stands is not news.
            s.island.baseline = Some((chat, current));
            s.island.said = said;
            return changed;
        }
        let same = s.island.baseline.as_ref().is_some_and(|(id, _)| *id == chat);
        if !same {
            // Another chat: how it stands is not news, and nothing of the last one stays open.
            s.island = IslandUi { baseline: Some((chat, current)), said, hover: s.island.hover, seen: std::mem::take(&mut s.island.seen), gone_at: s.island.gone_at, ..Default::default() };
            return true;
        }
        // A section that empties under the person slides out for the next, as its tab would have; with none left it shuts.
        if s.island.open {
            let have = island::sections(&current);
            let next = shown(s.island.picked, &have, island::notes(&current).first().map(|note| note.section));
            match (s.island.shown, next) {
                (_, None) => { s.island.close(); s.island.shown = None; tx.animated(); changed = true; }
                (Some(before), Some(now)) if before != now => {
                    turn(&mut s.island, before, now);
                    s.island.picked = next;
                    s.island.shown = next;
                    tx.animated();
                    changed = true;
                }
                _ => s.island.shown = next,
            }
        }
        // Words that arrive with the stream still cross over; the same words again are no change at all.
        if said != s.island.said {
            let (was, is) = (s.island.said != NOTHING, said != NOTHING);
            if was != is && !s.reduced_motion() { s.island.row = Some((s.island.row_share(was, t), t, is)); }
            s.island.said = said;
            // Dictation's own way in and out is set by whoever began or ended it.
            if !s.island.open && !s.voice.speaking() && s.island.trip != Trip::Shut { s.island.trip = Trip::Settle; }
            tx.animated();
            changed = true;
        }
        let news = s.island.baseline.as_ref().and_then(|(_, before)| island::event(before, &current));
        match (news, s.island.settle_at) {
            (Some(_), None) => s.island.settle_at = Some(now + COALESCE_MS),
            (news, Some(at)) if now >= at => {
                s.island.settle_at = None;
                s.island.baseline = Some((chat, current));
                if let Some(event) = news.filter(|_| !s.island.open && !s.island.held() && !crate::composer_ui::status_in_panel(s))
                    && let Some(clock) = island::peek_at(s.island.clock, now, event.urgent) {
                    s.island.clock = clock;
                    s.island.trip = Trip::Settle;
                    s.island.peek = Some(event);
                    tx.wake_after(Duration::from_secs_f64(((clock.until - now) / 1000.0).max(0.001)));
                    tx.animated();
                    changed = true;
                }
            }
            (None, None) => s.island.baseline = Some((chat, current)),
            _ => {}
        }
    }
    if let Some(at) = s.island.settle_at {
        crate::wake_again(tx, Duration::from_secs_f64(((at - now) / 1000.0).max(0.001)));
    }
    changed
}

fn wake_gone(s: &State, tx: &mut rune::Tx) {
    if let Some(at) = s.island.gone_at { crate::wake_again(tx, Duration::from_secs_f64(((at - s.wall_now()) / 1000.0).max(0.001))); }
}

/// What `said` makes of an island with nothing to say.
const NOTHING: &str = "/";

/// The section that is on show: the one picked, else what the pill names, else the first there is.
fn shown(picked: Option<Section>, have: &[Section], own: Option<Section>) -> Option<Section> {
    [picked, own].into_iter().flatten().find(|section| have.contains(section)).or(have.first().copied())
}

/// Another section, from the side its tab is on.
fn turn(island: &mut IslandUi, before: Section, now: Section) {
    let place = |section| Section::ALL.iter().position(|one| *one == section);
    island.page = if place(now) > place(before) { 1.0 } else { -1.0 };
    island.trip = Trip::Turn;
    if now == Section::Context { island.report = false; }
}

fn said(input: &Input) -> String {
    let notes = island::notes(input);
    let one = |note: Option<&Note>| note.map(|note| format!("{}|{}|{}", note.id, note.words(), note.short)).unwrap_or_default();
    format!("{}/{}", one(notes.first()), one(island::bubble(&notes)))
}

/// The island in its row above the composer, or nothing where the panel holds the status or there is nothing to say.
pub fn view(s: &State) -> Option<El> {
    let quiet = crate::composer_ui::status_in_panel(s);
    if quiet && !s.voice.speaking() && s.island.row.is_none() && !s.island.spoke() { return None; }
    let input = if quiet { Input::default() } else { input(s) };
    let island = island(s, &input);
    // Dictation begins and ends at a press, between two polls: until the next one sets the row moving it stands as it stood,
    // or the prompt under it would jump for a frame.
    let there = if s.voice.speaking() || s.island.spoke() { s.island.said != NOTHING } else { island.is_some() };
    let share = s.island.row_share(there, s.now);
    if island.is_none() && share <= 0.0 { return None; }
    // The island stands on the row's foot, and may be taller than a row that is still opening. The height is eased above, so
    // a glide of its own would trail the dock's and push the prompt under it.
    Some(col().key("island-row").w_full().h((height() + ROW_GAP) * share).shrink_by(0.0).items_center().justify_end().paint_order(1).frame_motion(rune::Anim::INSTANT)
        // The island has an entrance of its own; a second fade around it would only dim that.
        .transition(Transition::none())
        .children(island).child(el().h(ROW_GAP).shrink_by(0.0)))
}

/// The row's height this frame while it opens or closes (the dock follows it at once, or it would glide after the glide).
pub(crate) fn row_moving(s: &State) -> Option<u32> { s.island.row.map(|(_, _, there)| (s.island.row_share(there, s.now) * 1000.0) as u32) }

fn island(s: &State, input: &Input) -> Option<El> {
    let notes = island::notes(input);
    if s.voice.speaking() && (s.voice.landed || notes.is_empty()) { return Some(voice(s, notes.first())); }
    let first = notes.first()?;
    let have = island::sections(input);
    let open = s.island.open && !have.is_empty();
    // A peek stands in for the pill's own words, but never for a question.
    let peek = s.island.peek.as_ref().map(|event| &event.note).filter(|_| !open && first.mark != Mark::Ask);
    let main = peek.unwrap_or(first);
    let beside = if open { None } else if peek.is_some() { notes.iter().find(|note| note.section != main.section) } else { island::bubble(&notes) };
    let (tall, room) = (height(), room(s));
    let mut slot = slot(room, tall).child(surface(s, main, open.then_some(have.as_slice()), room, tall));
    if let Some(note) = beside {
        slot = slot.child(bubble(s, note, tall));
    }
    Some(slot)
}

/// The dock's own column, or what a narrow window leaves of it inside the dock's gutters.
fn room(s: &State) -> f32 { ui::dock_col(s).min(ui::chat_width() - if ui::narrow() { 16.0 } else { 2.0 * ui::CHAT_GUTTER + ui::CHAT_SCROLL_GUTTER }) }

fn slot(room: f32, tall: f32) -> El {
    row()
        .key("status-island")
        .w_full()
        .max_w(room)
        .h(tall)
        .shrink_by(0.0)
        .items_end()
        .justify_center()
        .gap(6.0)
        // The surface lies over the transcript and the rows above it in the dock.
        .paint_order(1)
        // It wells up from the dock's edge when there is something to say, and is drawn back down after. Half its size is as
        // small as Rune starts anything, and only when asked: without that a transition stops at 0.9.
        .origin(0.5, 1.0)
        .transition(Transition::opacity().combined(Transition::scale(0.5)).allow_small_scale())
        .transition_motion(theme::SPRING_ANIM, AWAY)
        .transition_opacity_motion(theme::ENTER, AWAY)
}

/// The island as dictation's face, or the dot that waits for the drop where there was nothing to say. What it said before
/// waits in the bubble beside it, at the middle of a face that is taller than the row.
fn voice(s: &State, waiting: Option<&Note>) -> El {
    let t = &s.theme;
    let (tall, room, landed) = (height(), room(s), s.voice.landed);
    let beside = waiting.filter(|_| landed && !ui::narrow());
    let (w, h) = if landed { (crate::voice_ui::FACE_W.min(room - if beside.is_some() { 96.0 } else { 0.0 }), crate::voice_ui::face_height()) } else { (tall, tall) };
    let shape = spring(s.island.trip, crate::voice_ui::FACE_W - s.island.width.min(crate::voice_ui::FACE_W - 80.0));
    let mut face = col().key("island").w(w).h(h).shrink_by(0.0).radius(h / 2.0).clip_rounded(h / 2.0).frame_motion(rune::Anim::from(shape)).motion(shape).origin(0.5, 1.0)
        .justify_end().items_center()
        .fill(theme::srgb_mix(t.card(), t.accent, 0.11)).border(1.0, theme::srgb_mix(t.hairline(), t.accent, 0.22))
        .on_layout_tx(|s: &mut State, rect: [f32; 4], tx: &mut rune::Tx| {
            tx.live_only();
            if s.voice.landed { s.voice.face = rect; }
        })
        .child_exit(Transition::opacity()).child_exit_motion(theme::LEAVE);
    face = soft_shadow(face, t).box_shadow(Shadow { x: 0.0, y: 0.0, blur: 28.0, spread: 2.0, color: t.accent.alpha(if landed { 0.3 } else { 0.0 }), inset: false });
    if landed { face = face.child(crate::voice_ui::face(s, w)); }
    let mut row = slot(room, tall).child(face);
    if let Some(note) = beside {
        row = row.child(bubble(s, note, tall).offset(0.0, (tall - h) / 2.0).offset_motion(shape).inert());
    }
    row
}

/// The start screen has no dock and no row for it: there it floats, so the prompt under it does not move.
pub(crate) fn floating(s: &State) -> Option<El> {
    s.voice.speaking().then(|| voice(s, None))
}

/// A finger's target is the whole pill.
pub(crate) fn height() -> f32 { if ui::narrow() { 44.0 } else { 32.0 } }

fn act(s: &mut State, id: &str, section: Section, tx: &mut rune::Tx) {
    match id {
        // Its card stands right below: that is where it is answered.
        "ask" => {
            s.request_drafts.focused = None;
            crate::request_ui::focus_front(s, tx);
        }
        _ => s.island.open_at(section),
    }
}

/// The web's `--shadow-soft`.
fn soft_shadow(e: El, t: &Theme) -> El {
    let strength = if t.light { 0.2 } else { 0.4 };
    let layer = |y, blur, share: f32| Shadow { x: 0.0, y, blur, spread: 0.0, color: rune::Color::p3(0.0, 0.0, 0.0).alpha(strength * share), inset: false };
    e.box_shadow(layer(1.0, 2.0, 0.8)).box_shadow(layer(8.0, 24.0, 0.55))
}

/// What a note's kind of news tints: one wash per kind, and none for what only stands there (the web's `is-tone-*`).
fn tone(t: &Theme, mark: Mark) -> Option<Color> {
    match mark {
        Mark::Ask | Mark::Warn | Mark::Full => Some(t.warn),
        Mark::Failed => Some(t.danger),
        Mark::Done | Mark::Env => Some(t.ok),
        Mark::Busy | Mark::Progress => Some(t.accent),
        Mark::Git | Mark::Queue | Mark::Recap | Mark::Context => None,
    }
}

/// The one face: the dock's, nearly opaque, under a hairline, both leaning towards the news' colour. It is not a blur, which
/// would repaint on every frame of a spring over a transcript that streams.
fn face(t: &Theme, e: El, mark: Mark, lit: bool, peek: bool) -> El {
    let tone = tone(t, mark);
    let tint = match (tone.is_some(), peek || matches!(mark, Mark::Ask | Mark::Warn)) { (true, true) => 0.11, (true, false) => 0.04, (false, _) => if peek { 0.04 } else { 0.0 } };
    let ink = tone.unwrap_or(t.text);
    let mut fill = theme::srgb_mix(t.card(), ink, tint);
    let mut edge = theme::srgb_mix(t.hairline(), ink, tint * 2.0);
    if lit {
        fill = theme::srgb_mix(fill, t.text, 0.07);
        edge = theme::srgb_mix(t.hairline_strong(), ink, 0.2);
    }
    e.fill(fill).border(1.0, edge)
}

fn surface(s: &State, note: &Note, open: Option<&[Section]>, room: f32, tall: f32) -> El {
    let t = &s.theme;
    let is_open = open.is_some();
    let editing = s.queue_edit.is_some();
    let swell = !is_open && s.island.hover && !ui::narrow();
    let peek = !is_open && s.island.peek.is_some();
    let radius = if is_open { OPEN_RADIUS } else { (tall + if swell { SWELL_H } else { 0.0 }) / 2.0 };
    let widest = room.min(PILL_MAX);
    let shape = spring(s.island.trip, match s.island.trip {
        // The longer way of the two, or a tall section would run too far past its mark, and a pill coming back from one
        // would dip to nothing.
        Trip::Open | Trip::Shut => (room.min(OPEN_MAX) - s.island.width).max(s.island.tall - tall),
        Trip::Turn => (s.island.tall - tall).max(80.0),
        Trip::Settle => 80.0,
    });
    let mut surface = col()
        .key("island")
        .radius(radius)
        .clip_rounded(radius)
        .frame_motion(rune::Anim::from(shape))
        .motion(shape)
        // Its foot stays on the row whatever a press does to its size.
        .origin(0.5, 1.0)
        .scale(match (s.island.pressed, is_open) { (false, _) => 1.0, (true, true) => SQUEEZE_OPEN, (true, false) => SQUEEZE_PILL })
        .scale_motion(PRESS)
        .on_hover_change(|s: &mut State, inside: bool, _tx: &mut rune::Tx| {
            s.island.hover = inside;
            if !s.island.open { s.island.trip = Trip::Settle; }
            s.island.held_width = if inside { s.island.width } else { 0.0 };
        })
        .on_focus_within_change(|s: &mut State, inside: bool, tx: &mut rune::Tx| s.island.focus = inside && tx.focus_visible())
        .on_layout_tx(move |s: &mut State, rect: [f32; 4], tx: &mut rune::Tx| {
            tx.live_only();
            if s.island.open { s.island.tall = rect[3]; } else if !s.island.hover { s.island.width = rect[2]; }
        });
    surface = if is_open {
        surface.w(room.min(OPEN_MAX)).shrink_by(0.0)
    } else {
        // Never narrower under the pointer than when it came.
        let least = if s.island.hover { s.island.held_width + if swell { SWELL_W } else { 0.0 } } else { tall };
        surface.min_w(least.min(widest)).max_w(widest).shrink()
    };
    surface = if is_open { surface.fill(t.card()).border(1.0, t.hairline()) } else { face(t, surface, note.mark, swell, peek) };
    surface = if is_open || swell { ui::float_shadow(surface, t) } else { soft_shadow(surface, t) };
    // One breath of light around it while it has news. The layer is always there, or it would cut in rather than ease.
    let glow = tone(t, note.mark).unwrap_or(t.text);
    surface = surface.box_shadow(Shadow { x: 0.0, y: 0.0, blur: 28.0, spread: 2.0, color: glow.alpha(if peek { 0.3 } else { 0.0 }), inset: false });
    if is_open && !editing {
        // Escape ends an edit first, and only a press on the pill closes the island around one.
        surface = surface
            .on_escape(|s: &mut State, _tx: &mut rune::Tx| s.island.close())
            // It lies over the page: it hears Escape before a pane docked beside the chat, which draws later.
            .escape_band(rune::EscapeBand::new("island", 10))
            .on_any_press(|s: &mut State, _button, p, _tx: &mut rune::Tx| {
                if p.x < 0.0 || p.y < 0.0 || p.x > p.w || p.y > p.h { s.island.close(); }
            });
    }
    // A queued prompt that runs while its row is out of sight leaves from the pill. These come before the body, so a row
    // that is drawn is the one its bubble flies from.
    for index in 0..s.queued.len() {
        surface = surface.child(el().key(format!("island-flight-{index}")).absolute(0.0, 0.0).size(120.0, tall).matched(crate::queue_ui::motion_key(&s.queued, index)).matched_motion(theme::SPRING_ANIM));
    }
    if let Some(have) = open {
        surface = surface.child(body(s, have, note, room.min(OPEN_MAX)));
    }
    surface.child(pill(s, note, is_open, tall + if swell { SWELL_H } else { 0.0 }))
}

fn pill(s: &State, note: &Note, open: bool, tall: f32) -> El {
    let t = &s.theme;
    let (id, section) = (note.id.clone(), note.section);
    let alone = note.id == "git";
    let label = if alone && !open { format!("Git status: open for files and diffs{}", if git_panel_ui::env_loaded(s) { ", direnv environment loaded" } else { "" }) } else { format!("Chat status: {}", note.words()) };
    let mut pill = row()
        .key("island-pill")
        .role("button")
        .label(label)
        .focusable(true)
        .w_full()
        .h(tall)
        .justify_center()
        .center_y()
        .radius(if open { OPEN_RADIUS } else { tall / 2.0 })
        .focus_ring(2.0, -3.0, t.accent)
        .hover_group()
        .hover_motion(theme::HOVER, theme::HOVER)
        .on_press(move |s: &mut State, tx: &mut rune::Tx| if s.island.open { s.island.close() } else { act(s, &id, section, tx) })
        // The whole surface gives under a press, so the press is kept here and drawn there.
        .on_drag(|s: &mut State, drag: &mut Drag, _tx: &mut rune::Tx| match drag.phase {
            Phase::Down => {
                s.island.pressed = true;
                if !s.island.open && !s.reduced_motion() { crate::ripple::start("island-pill", drag, s.now); }
            }
            Phase::Up => {
                s.island.pressed = false;
                crate::ripple::release_key("island-pill", s.now);
            }
            Phase::Move => {}
        });
    // The ink is the pill's: what opens out of it takes the light over at once. It lies under the words.
    if !open { pill = crate::ripple::keyboard_clip(pill, "island-pill", t.text, 0.14); }
    pill = pill.child_exit(Transition::offset(0.0, -12.0).combined(Transition::opacity()).combined(Transition::blur(4.0)).combined(Transition::scale(0.94)))
        .child_exit_motion(AWAY)
        .child(words(s, note, open, tall));
    if open || note.id != "ask" { pill = pill.expanded(open); }
    if alone && !open { pill = pill.help("Git status: open for files and diffs"); }
    pill
}

/// A count whose changed characters roll up into place while the rest stand still (the web's `Rolling`).
pub(crate) fn rolling(key: &str, words: &str, font: TextStyle, color: Color) -> El {
    row().key(key.to_string()).shrink_by(0.0).child_exit(Transition::offset(0.0, -10.0).combined(Transition::opacity())).child_exit_motion(AWAY).children(
        words.chars().enumerate().map(|(at, letter)| {
            text(letter.to_string())
                .key(format!("{key}-{at}-{letter}"))
                .font(font.clone())
                .font_features([(*b"tnum", 1)])
                .color(color)
                .transition(Transition::offset(0.0, 10.0).combined(Transition::opacity()))
                .transition_motion(theme::SPRING_ANIM, AWAY)
        }),
    )
}

/// The pill's words. What is said next rises into the pill as what was said goes up out of it: a new key per note, an old
/// one's words changing in place.
fn words(s: &State, note: &Note, open: bool, tall: f32) -> El {
    let t = &s.theme;
    let swap = Transition::offset(0.0, 14.0).combined(Transition::opacity()).combined(Transition::blur(4.0)).combined(Transition::scale(0.92));
    let mut words = row()
        .key(format!("island-words-{}", note.id))
        .h(tall)
        .px(12.0)
        .gap(8.0)
        .center_y()
        .min_w(0.0)
        .shrink()
        .transition(swap)
        .transition_motion(theme::SPRING_ANIM, AWAY)
        .transition_opacity_motion(theme::ENTER, AWAY);
    let git = (note.id == "git").then(|| git_panel_ui::git_words(s)).flatten();
    words = match git {
        Some(parts) => words.children(parts).children(git_panel_ui::env_loaded(s).then(|| git_panel_ui::direnv_mark("git-env").help("direnv environment loaded"))),
        None => words
            .child(mark(s, note))
            .child(text(note.label.clone()).key("island-label").font(TextStyle::new(13.0, 600.0).lh(18.0)).color(t.text).truncate().min_w(0.0).shrink())
            .children(note.detail.clone().map(|detail| if note.progress.is_some() { rolling("island-detail", &detail, theme::small(), t.muted) } else { text(detail).key("island-detail").font(theme::small()).color(t.muted).truncate().min_w(0.0).shrink_by(4.0) })),
    };
    // The chevron says which way a press goes; a waiting request, which is answered below, has none.
    if open || note.id != "ask" {
        words = words.child(
            el().key("island-chevron").size(12.0, 12.0).shrink_by(0.0)
                .rotate(if open { 0.0 } else { std::f32::consts::PI })
                .rotate_motion(theme::FOLD_TURN)
                // It leans the way the press goes.
                .offset(0.0, if !s.island.hover { 0.0 } else if open { 2.0 } else { -2.0 })
                .offset_motion(theme::SPRING_ANIM)
                .child(icon("chev", icons::CHEVRON_DOWN, 12.0, t.muted)),
        );
    }
    words
}

fn mark(s: &State, note: &Note) -> El {
    let t = &s.theme;
    let turning = |ink| {
        let rays = icon("island-rays", icons::RAYS, 13.0, ink);
        if s.reduced { rays } else { crate::indicator::indicator(rays, rune::LoopSpec::rotation(2.6)) }
    };
    let child = match (note.mark, note.progress) {
        (Mark::Progress | Mark::Context | Mark::Full, Some((done, total))) => ring(t, if total > 0 { done as f32 / total as f32 } else { 0.0 }, if note.mark == Mark::Full { t.warn } else { t.accent }),
        (Mark::Ask, _) => el().size(6.0, 6.0).radius(3.0).fill(t.warn).border(2.0, t.warn.alpha(0.2)),
        (Mark::Warn, _) => icon("m", icons::ALERT_CIRCLE, 14.0, t.warn),
        (Mark::Busy | Mark::Progress, _) => turning(t.accent),
        (Mark::Done, _) => icon("m", icons::CHECK, 14.0, t.ok),
        (Mark::Failed, _) => icon("m", icons::ALERT_CIRCLE, 14.0, t.danger),
        (Mark::Queue, _) => icon("m", icons::QUEUE, 14.0, t.muted),
        (Mark::Recap, _) => icon("m", icons::FILE, 14.0, t.muted),
        (Mark::Git, _) => icon("m", icons::BRANCH, 14.0, t.accent),
        (Mark::Env, _) => git_panel_ui::direnv_mark("m"),
        (Mark::Context | Mark::Full, _) => icon("m", icons::GAUGE, 14.0, t.muted),
    };
    // A new mark lands a beat after its words, and comes forward under the pointer.
    el().key("island-mark").size(16.0, 16.0).center().shrink_by(0.0)
        .group_scale(1.14)
        .group_motion(theme::SPRING_ANIM, theme::SPRING_ANIM)
        .transition(Transition::scale(0.5).combined(Transition::opacity()).allow_small_scale())
        .transition_motion(theme::SPRING_ANIM, theme::LEAVE)
        .enter_delay(0.06)
        .child(child)
}

/// How much of the plan is done, or of the context used, as a 16 px ring from the top.
fn ring(t: &Theme, share: f32, ink: Color) -> El {
    let circle = Path::from_svg("M8 2a6 6 0 1 1 0 12a6 6 0 1 1 0 -12Z");
    let share = share.clamp(0.0, 1.0);
    let mut shape = Shape::new().stroke_path(&circle, 2.0, LineCap::Round, t.hairline_strong());
    if share >= 1.0 {
        shape = shape.stroke_path(&circle, 2.0, LineCap::Round, ink);
    } else if share > 0.0 {
        let a = share * std::f32::consts::TAU;
        let arc = Path::from_svg(&format!("M8 2A6 6 0 {} 1 {:.3} {:.3}", u8::from(share > 0.5), 8.0 + 6.0 * a.sin(), 8.0 - 6.0 * a.cos()));
        shape = shape.stroke_path(&arc, 2.0, LineCap::Round, ink);
    }
    el().key("island-ring").size(16.0, 16.0).shape(shape)
}

/// The next thing, coming out from behind the pill's end.
fn bubble(s: &State, note: &Note, tall: f32) -> El {
    let t = &s.theme;
    let (id, section) = (note.id.clone(), note.section);
    let git = note.id == "git";
    let mut bubble = row()
        .key("island-bubble")
        .role("button")
        .label(format!("{}: {}", if git { "Git status" } else { "Chat status" }, note.words()))
        .help(if git { "Git status: open for files and diffs".to_string() } else { note.label.clone() })
        .help_above()
        .focusable(true)
        .min_w(tall)
        .h(tall)
        .px(8.0)
        .gap(5.0)
        .center_y()
        .justify_center()
        .shrink_by(0.0)
        .radius(tall / 2.0)
        .hover_group()
        .hover_fill(theme::srgb_mix(t.card(), t.text, 0.07))
        .hover_border(t.hairline_strong())
        .hover_motion(theme::HOVER, theme::HOVER)
        .paint_order(-1)
        .frame_motion(rune::Anim::from(spring(Trip::Settle, 80.0)))
        .transition(Transition::opacity().combined(Transition::offset(-24.0, 0.0)).combined(Transition::scale(0.6)).allow_small_scale())
        // It swims out after the pill has moved over, and bobs once.
        .transition_motion(Spring::from_omega_zeta(15.0, 0.55), AWAY)
        .transition_opacity_motion(theme::ENTER, AWAY)
        .on_press(move |s: &mut State, tx: &mut rune::Tx| act(s, &id, section, tx))
        .child(mark(s, note));
    if !note.short.is_empty() {
        let (key, font) = (format!("island-short-{}", note.id), TextStyle::new(12.0, 600.0).lh(16.0));
        bubble = bubble.child(if note.progress.is_some() { rolling(&key, &note.short, font, t.text_2) } else { text(note.short.clone()).key(key).font(font).color(t.text_2) }.pr(1.0));
    }
    let bubble = crate::ripple::surface(bubble, "island-bubble", tall / 2.0, t.text, 0.14, SQUEEZE_BUBBLE).press_motion(theme::PRESS_DOWN, PRESS);
    soft_shadow(face(t, bubble, note.mark, false, false), t)
}

/// The open sections: which one, then that one, on the island's own face.
fn body(s: &State, have: &[Section], note: &Note, width: f32) -> El {
    let t = &s.theme;
    let section = shown(s.island.picked, have, Some(note.section)).unwrap_or(have[0]);
    let mut body = col()
        .key("island-body")
        .role("region")
        .label("Chat status")
        // As wide as the surface is going to be: it is uncovered while that grows, never wrapped again.
        .w(width)
        .pt(12.0)
        .pb(4.0)
        .gap(8.0)
        // Out of focus until there is a surface to read it on; gone before that is drawn back in.
        .transition(Transition::opacity().combined(Transition::blur(8.0)))
        .transition_motion(rune::Curve::tween(0.26, theme::EASE_OUT), theme::LEAVE)
        .enter_delay(0.05);
    if have.len() > 1 {
        let labels: Vec<&str> = have.iter().map(|section| section.label()).collect();
        let chosen = have.iter().position(|one| *one == section).unwrap_or(0);
        let options = have.to_vec();
        body = body.child(rise(row().key("island-tabs").w_full().px(12.0), 1).child(crate::settings_ui::segmented_filling(t, "island-sections", &labels, chosen, width - 24.0, move |s: &mut State, at: usize| {
            if at == chosen { return; }
            let Some(next) = options.get(at).copied() else { return; };
            turn(&mut s.island, section, next);
            s.island.picked = Some(next);
            s.island.shown = Some(next);
        })));
    }
    let window = rune::memo::layout_with("root", |r| r[3]).unwrap_or(844.0);
    // Another section comes in from the side its tab is on, as the one before it leaves by the other.
    let page = s.island.page;
    body.child(col().key("island-pages").w_full()
        .child_exit(Transition::offset(-page * PAGE, 0.0).combined(Transition::opacity()))
        .child_exit_motion(AWAY)
        .child(
        col()
            .key(format!("island-section-{}", section.label()))
            .w_full()
            .px(4.0)
            .max_h(if matches!(section, Section::Git | Section::Context) { panel_room(have.len() > 1) } else { (window * 0.4).min(340.0) })
            .scroll(ScrollSpec { stick_bottom: false })
            .transition(Transition::offset(page * PAGE, 0.0).combined(Transition::opacity()))
            .transition_motion(theme::SPRING_ANIM, AWAY)
            .transition_opacity_motion(theme::ENTER, AWAY)
            .child(content(s, section, width - 8.0)),
    ))
}

/// How tall the Git and Context sections may stand: a panel's worth, less where the window ends sooner. The island grows from its row's
/// foot, so what is above that, under the window's header, is all there is.
fn panel_room(tabs: bool) -> f32 {
    let foot = rune::memo::layout_with("island-row", |r| r[1] + r[3]).unwrap_or(600.0);
    let around = HEADER_GAP + height() + ROW_GAP + 16.0 + if tabs { 44.0 } else { 0.0 };
    (foot - around).clamp(140.0, 520.0)
}

/// Opening, the tabs and then each card rise into place one after the other; past the sixth they arrive together.
fn rise(e: El, nth: usize) -> El {
    e.transition(Transition::offset(0.0, RISE).combined(Transition::opacity()))
        .transition_motion(theme::SPRING_ANIM, theme::LEAVE)
        .transition_opacity_motion(theme::ENTER, theme::LEAVE)
        .enter_delay(STEP * nth.min(6) as f32)
}

fn content(s: &State, section: Section, width: f32) -> El {
    use crate::composer_ui as dock;
    let cards: Vec<(&str, Option<El>)> = match section {
        Section::Activity => {
            let background = dock::shown_background(s);
            let mut cards = vec![
                ("lost", s.lost_queue_notice.then(|| dock::lost_queue_card(s))),
                ("notice", git_panel_ui::harness_notice(s).map(|notice| dock::notice_card(s, &notice))),
                ("jobs", s.jobs.as_ref().map(|jobs| dock::jobs_row(s, jobs))),
                ("delegated", delegated(s)),
                ("background", (!background.is_empty()).then(|| dock::background_card(s, &background))),
            ];
            if crate::context_ui::in_island(s) { cards.extend(crate::context_ui::island_cards(s, &background)); }
            cards
        }
        Section::Queue => {
            let chain = crate::chain_ui::steps(s);
            vec![
                ("queue", (!s.queued.is_empty()).then(|| dock::queue_card(s))),
                ("chain", (!chain.is_empty()).then(|| dock::chain_card(s, &chain))),
            ]
        }
        Section::Plan => vec![("plan", Some(dock::todos_body(s)))],
        Section::Recap => vec![("recap", s.recap().map(|recap| dock::recap_body(s, &recap)))],
        Section::Context => crate::context_ui::island_context(s, width),
        // The Git panel itself: the island grows into it, rather than leading to a window of its own.
        Section::Git => vec![
            ("env", git_panel_ui::env_loaded(s).then(|| git_panel_ui::direnv_row(s)).flatten()),
            ("git", git_panel_ui::panel_parts(s).map(|parts| {
                let deal = |(at, part)| if s.island.page == 0.0 { rise(part, at + 2) } else { part };
                col().key("git-panel-body").w_full().pb(8.0).gap(2.0).children(parts.into_iter().enumerate().map(deal))
            })),
        ],
    };
    let mut list = col().w_full().gap(2.0);
    for (at, (name, card)) in cards.into_iter().filter_map(|(name, card)| card.map(|card| (name, card))).enumerate() {
        let place = col().key(format!("island-card-{name}")).w_full();
        // A section that is paged to moves as one; only an island that just opened deals its cards out.
        list = list.child(if s.island.page == 0.0 { rise(place, at + 2) } else { place }.child(card));
    }
    list
}

/// The tasks this chat gave to other agents (`StatusStack.tsx`'s Delegated group): each row leads to its chat.
fn delegated(s: &State) -> Option<El> {
    let t = &s.theme;
    let tasks = tasks(s);
    if tasks.is_empty() { return None; }
    let open = crate::composer_ui::group_open(s, "island-delegated", true);
    let mut group = col().key("island-delegated").w_full().child(crate::composer_ui::group_head(s, "island-delegated", "Delegated", tasks_meta(&tasks).unwrap_or_default(), open));
    if open {
        let mut rows = col().key("island-delegated-rows").w_full().pb(4.0).gap(2.0);
        for (index, task) in tasks.iter().enumerate() {
            let tone = match (task.state.as_str(), task.outcome.as_deref()) {
                ("working", _) => "working",
                ("result_available", Some("done")) => "done",
                ("result_available", Some("failed")) => "failed",
                ("result_available", _) => "quiet",
                _ => "waiting",
            };
            let who = awui_view::delegated_tasks::meta_text(task, |id| crate::chain_ui::harness_name(s, id));
            let line = task_line(task).unwrap_or(who);
            let mut one = crate::context_ui::island_row(format!("island-task-{index}"), icon("g", icons::AGENTS, 13.0, t.muted), &task.title, Some(&line), Some(crate::context_ui::readout(tone, awui_view::delegated_tasks::state_words(task), t)), task.child_chat_id.as_deref().is_some_and(|chat| !chat.is_empty()).then(|| crate::context_ui::arrow(t)), false, t);
            if let Some(chat) = task.child_chat_id.clone().filter(|chat| !chat.is_empty()) {
                one = one.role("button").label(format!("Open {}", task.title)).focusable(true).on_press(move |s: &mut State| {
                    s.island.close();
                    s.open_work_target(&awui_view::work::WorkTarget::Chat(chat.clone()));
                });
            }
            rows = rows.child(one);
        }
        group = group.child(rows);
    }
    Some(group)
}

/// The stills' record (`island*` scenes): a run with a plan, a job in the background, a delegated task, a queued prompt and
/// a branch with changes, so every section has something in it.
pub fn scene(s: &mut State, open: Option<Section>) {
    git_panel_ui::scene(s, false);
    s.status_place = awui_api::StatusPlace::Composer;
    let record = crate::composer_ui::todos_record(true);
    if let Some(session) = &mut s.session {
        session.value["items"] = record["items"].clone();
        session.value["extensionStatus"] = serde_json::json!({});
        session.value["queue"] = serde_json::json!({"steering": [], "followUp": ["Then update the changelog"], "ids": ["q1"]});
        session.value["delegated"] = serde_json::json!([
            {"id": "t1", "title": "Check the release notes", "harnessId": "fake", "state": "working", "childChatId": "c1"},
            {"id": "t2", "title": "Read the failing test", "harnessId": "fake", "state": "result_available", "outcome": "done", "childChatId": "c2"},
        ]);
    }
    s.apply_session();
    s.island.picked = open;
    s.island.shown = open;
    s.island.open = open.is_some();
}

/// The Active work panel's own rows in it as well: side chats, comparisons, opinions, review comments and the usage.
pub fn scene_panel(s: &mut State, section: Section) {
    scene(s, Some(section));
    s.work = crate::context_ui::sample_work();
    if let Some(session) = &mut s.session { session.value["lineage"] = serde_json::json!({"kind": "delegate", "parentChatId": "p", "parentTitle": "Plan the release", "depth": 1}); }
    crate::context_details::sample(s, 61.0);
    // The groups it had already are folded, so what the panel brought is in view.
    s.open.extend(["background-shut".to_string(), "island-delegated-shut".to_string()]);
}

/// A chat at rest on a branch with nothing to commit: git and its environment are all there is to say.
pub fn scene_clean(s: &mut State, open: bool) {
    git_panel_ui::scene(s, false);
    s.status_place = awui_api::StatusPlace::Composer;
    s.working = false;
    if let Some(session) = &mut s.session { session.value["extensionStatus"] = serde_json::json!({}); }
    if let Some(git) = s.git_ui.reading.as_mut().and_then(|reading| reading.status.as_mut()) {
        git.files.clear();
        git.counts = Default::default();
        (git.added, git.removed, git.more, git.ahead, git.behind) = (0.0, 0.0, 0.0, 0.0, 0.0);
    }
    if open { s.island.open_at(Section::Git); }
}
