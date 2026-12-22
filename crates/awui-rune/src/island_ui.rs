//! The status island (`StatusIsland.tsx`): one surface above the prompt that says the thing that matters most, widens for
//! a moment when something changes, and opens upward into the sections the status stack used to keep on show. What it says
//! and when it peeks is `awui_view::island`; the sections themselves are `composer_ui`'s, `git_panel_ui`'s and `job_ui`'s.
//!
//! The pill is one button for its whole life: opening grows the surface around it, so the thing just pressed stays under
//! the pointer and pressing it again closes. The row it stands in never changes height. The surface hangs from that row's
//! foot and grows up over the transcript, so nothing it does moves the dock. Its box follows its layout on one spring,
//! which keeps its velocity when a peek is interrupted.

use awui_view::delegated_tasks::{DelegatedTaskView, task_line, tasks_meta};
use awui_view::island::{self, COALESCE_MS, Event, Git, Input, Job, Mark, Note, PeekClock, Recap, Section, Task};
use rune::{El, LineCap, Path, ScrollSpec, Shadow, Shape, Spring, TextStyle, Transition, col, el, row, text};
use std::time::Duration;

use crate::theme::{self, Theme};
use crate::ui::{self, icon, icons};
use crate::{State, git_panel_ui};

/// The widest a pill gets, and the widest the open surface does (the web's `PILL_MAX` and `OPEN_MAX`).
const PILL_MAX: f32 = 480.0;
const OPEN_MAX: f32 = 560.0;
const OPEN_RADIUS: f32 = 16.0;
/// The web's width spring (stiffness 300, damping 26) as Rune states one: 2π/ω, and one less the damping ratio.
const SHAPE: Spring = Spring::new(0.363, 0.25);

/// What the island remembers between frames; what it says is read from the chat every time.
#[derive(Default)]
pub struct IslandUi {
    pub open: bool,
    /// The section last picked; a section that emptied gives way to what the pill names.
    pub picked: Option<Section>,
    /// Something in the chat changed since the last poll (`poll` looks for news only then).
    pub dirty: bool,
    hover: bool,
    focus: bool,
    /// The shut pill's laid-out width, and what it was when the pointer came: the pill never shrinks under it.
    width: f32,
    held_width: f32,
    pub(crate) peek: Option<Event>,
    clock: PeekClock,
    /// The chat last looked at and how it stood: what differs from it is news.
    baseline: Option<(String, Input)>,
    settle_at: Option<f64>,
    /// The words last drawn, so a change that arrives by itself still crosses over.
    said: String,
}

impl IslandUi {
    /// The pointer on it, or a keyboard in it: nothing peeks, so what is about to be pressed does not move away.
    fn held(&self) -> bool { self.hover || self.focus }

    /// Out of the way of what was just opened from it.
    pub fn close(&mut self) { self.open = false; }

    pub(crate) fn open_at(&mut self, section: Section) {
        self.picked = Some(section);
        self.peek = None;
        self.open = true;
    }
}

/// The tasks this chat delegated (`snapshot.delegated`, kept current by `task` events).
pub(crate) fn tasks(s: &State) -> Vec<DelegatedTaskView> {
    let Some(list) = s.session.as_ref().and_then(|session| session.value.get("delegated")).and_then(serde_json::Value::as_array) else { return Vec::new() };
    list.iter().filter_map(|task| serde_json::from_value::<DelegatedTaskView>(task.clone()).ok()).collect()
}

/// The chat as the island reads it.
pub(crate) fn input(s: &State) -> Input {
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
        background: crate::composer_ui::shown_background(s).iter().map(|job| Job {
            id: job.id.clone(),
            label: awui_view::jobs::view_title(job).unwrap_or(&job.label).to_string(),
            status: job.status.clone(),
        }).collect(),
        tasks: tasks(s).into_iter().map(|task| {
            let over = task.state == "result_available";
            let ended = |outcome: &str| over && task.outcome.as_deref() == Some(outcome);
            Task { live: !over, done: ended("done"), failed: ended("failed"), id: task.id, title: task.title, asking: task.asking }
        }).collect(),
        todos: s.todos.iter().map(|todo| awui_view::todo_tree::TodoItem { phase: todo.phase.clone(), text: todo.text.clone(), status: todo.status.clone() }).collect(),
        recap: s.recap().map(|recap| Recap { counts: awui_view::work_recap::recap_counts(&recap.recap), failed: !recap.recap.issues.is_empty() || recap.recap.tests.iter().any(|test| test.failed == Some(true)) }),
        git,
        env: git_panel_ui::env_loaded(s),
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
            tx.animated();
            changed = true;
        } else {
            tx.wake_after(Duration::from_secs_f64(((s.island.clock.until - now) / 1000.0).max(0.001)));
        }
    }
    let due = s.island.settle_at.is_some_and(|at| now >= at);
    if std::mem::take(&mut s.island.dirty) || due {
        let current = input(s);
        let said = said(&current);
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
            s.island = IslandUi { baseline: Some((chat, current)), said, hover: s.island.hover, ..Default::default() };
            return true;
        }
        // Words that arrive with the stream still cross over; the same words again are no change at all.
        if said != s.island.said {
            s.island.said = said;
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
        tx.wake_after(Duration::from_secs_f64(((at - now) / 1000.0).max(0.001)));
    }
    changed
}

fn said(input: &Input) -> String {
    let notes = island::notes(input);
    let one = |note: Option<&Note>| note.map(|note| format!("{}|{}|{}", note.id, note.words(), note.short)).unwrap_or_default();
    format!("{}/{}", one(notes.first()), one(island::bubble(&notes)))
}

/// The island in its row above the composer, or nothing where the panel holds the status or there is nothing to say.
pub fn view(s: &State) -> Option<El> {
    if crate::composer_ui::status_in_panel(s) { return None; }
    let input = input(s);
    let notes = island::notes(&input);
    let first = notes.first()?;
    let have = island::sections(&input);
    let open = s.island.open && !have.is_empty();
    // A peek stands in for the pill's own words, but never for a question.
    let peek = s.island.peek.as_ref().map(|event| &event.note).filter(|_| !open && first.mark != Mark::Ask);
    let main = peek.unwrap_or(first);
    let beside = if open { None } else if peek.is_some() { notes.iter().find(|note| note.section != main.section) } else { island::bubble(&notes) };
    let tall = height();
    // The dock's own column, or what a narrow window leaves of it inside the dock's gutters.
    let room = ui::dock_col(s).min(ui::chat_width() - if ui::narrow() { 16.0 } else { 2.0 * ui::CHAT_GUTTER + ui::CHAT_SCROLL_GUTTER });
    let mut slot = row()
        .key("status-island")
        .w_full()
        .max_w(room)
        .h(tall)
        .items_end()
        .justify_center()
        .gap(6.0)
        // The surface lies over the transcript and the rows above it in the dock.
        .paint_order(1)
        .transition(Transition::opacity())
        .transition_motion(theme::ENTER, theme::LEAVE)
        .child(surface(s, main, open.then_some(have.as_slice()), room, tall));
    if let Some(note) = beside {
        slot = slot.child(bubble(s, note, tall));
    }
    Some(slot)
}

/// A finger's target is the whole pill.
fn height() -> f32 { if ui::narrow() { 44.0 } else { 32.0 } }

fn act(s: &mut State, id: &str, section: Section, tx: &mut rune::Tx) {
    match id {
        "git" => s.git_ui.open = true,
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

/// The one face: the dock's, nearly opaque, under a hairline. It is not a blur, which would repaint on every frame of a
/// spring over a transcript that streams.
fn face(t: &Theme, e: El, open: bool) -> El {
    let e = e.fill(t.card()).border(1.0, t.hairline());
    if open { ui::float_shadow(e, t) } else { soft_shadow(e, t) }
}

fn surface(s: &State, note: &Note, open: Option<&[Section]>, room: f32, tall: f32) -> El {
    let t = &s.theme;
    let is_open = open.is_some();
    let editing = s.queue_edit.is_some();
    let radius = if is_open { OPEN_RADIUS } else { tall / 2.0 };
    let mut surface = col()
        .key("island")
        .radius(radius)
        .clip_rounded(radius)
        .frame_motion(rune::Anim::from(SHAPE))
        .motion(SHAPE)
        .on_hover_change(|s: &mut State, inside: bool, _tx: &mut rune::Tx| {
            s.island.hover = inside;
            s.island.held_width = if inside { s.island.width } else { 0.0 };
        })
        .on_focus_within_change(|s: &mut State, inside: bool, tx: &mut rune::Tx| s.island.focus = inside && tx.focus_visible())
        .on_layout_tx(move |s: &mut State, rect: [f32; 4], tx: &mut rune::Tx| {
            tx.live_only();
            if !s.island.open { s.island.width = rect[2]; }
        });
    surface = if is_open {
        surface.w(room.min(OPEN_MAX)).shrink_by(0.0)
    } else {
        // Never narrower under the pointer than when it came.
        surface.min_w(if s.island.hover { s.island.held_width.min(room.min(PILL_MAX)) } else { tall }).max_w(room.min(PILL_MAX)).shrink()
    };
    surface = face(t, surface, is_open);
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
    surface.child(pill(s, note, is_open, tall))
}

fn pill(s: &State, note: &Note, open: bool, tall: f32) -> El {
    let t = &s.theme;
    let (id, section) = (note.id.clone(), note.section);
    let alone = note.id == "git";
    let label = if alone && !open { "Git status: open for files and diffs".to_string() } else { format!("Chat status: {}", note.words()) };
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
        .hover(t.hover())
        .on_press(move |s: &mut State, tx: &mut rune::Tx| if s.island.open { s.island.close() } else { act(s, &id, section, tx) })
        .child(words(s, note, open, tall));
    if open || !(alone || note.id == "ask") { pill = pill.expanded(open); }
    if alone && !open { pill = pill.help("Git status: open for files and diffs"); }
    pill
}

/// The pill's words. Another thing to say crosses over the one it replaces: a new key per note, an old one's words changing
/// in place.
fn words(s: &State, note: &Note, open: bool, tall: f32) -> El {
    let t = &s.theme;
    let swap = Transition::opacity().combined(Transition::blur(2.5)).combined(Transition::scale(0.95));
    let mut words = row()
        .key(format!("island-words-{}", note.id))
        .h(tall)
        .px(12.0)
        .gap(8.0)
        .center_y()
        .min_w(0.0)
        .shrink()
        .transition(swap)
        .transition_motion(theme::ENTER, theme::LEAVE);
    let git = (note.id == "git").then(|| git_panel_ui::git_words(s)).flatten();
    words = match git {
        Some(parts) => words.children(parts),
        None => words
            .child(mark(s, note))
            .child(text(note.label.clone()).key("island-label").font(TextStyle::new(13.0, 600.0).lh(18.0)).color(t.text).truncate().min_w(0.0).shrink())
            .children(note.detail.clone().map(|detail| text(detail).key("island-detail").font(theme::small()).color(t.muted).truncate().min_w(0.0).shrink_by(4.0))),
    };
    // The chevron says which way a press goes; what goes somewhere else (the branch's panel, a waiting request) has none.
    if open || !matches!(note.id.as_str(), "git" | "ask") {
        words = words.child(
            el().key("island-chevron").size(12.0, 12.0).shrink_by(0.0)
                .rotate(if open { 0.0 } else { std::f32::consts::PI })
                .rotate_motion(theme::FOLD_TURN)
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
        (Mark::Progress, Some((done, total))) => ring(t, if total > 0 { done as f32 / total as f32 } else { 0.0 }),
        (Mark::Ask, _) => el().size(6.0, 6.0).radius(3.0).fill(t.warn).border(2.0, t.warn.alpha(0.2)),
        (Mark::Warn, _) => icon("m", icons::ALERT_CIRCLE, 14.0, t.warn),
        (Mark::Busy | Mark::Progress, _) => turning(t.accent),
        (Mark::Done, _) => icon("m", icons::CHECK, 14.0, t.ok),
        (Mark::Failed, _) => icon("m", icons::ALERT_CIRCLE, 14.0, t.danger),
        (Mark::Queue, _) => icon("m", icons::QUEUE, 14.0, t.muted),
        (Mark::Recap, _) => icon("m", icons::FILE, 14.0, t.muted),
        (Mark::Git, _) => icon("m", icons::BRANCH, 14.0, t.accent),
        (Mark::Env, _) => icon("m", icons::TERMINAL, 14.0, t.ok),
    };
    el().key("island-mark").size(16.0, 16.0).center().shrink_by(0.0).child(child)
}

/// How much of the plan is done, as a 16 px ring from the top.
fn ring(t: &Theme, share: f32) -> El {
    let circle = Path::from_svg("M8 2a6 6 0 1 1 0 12a6 6 0 1 1 0 -12Z");
    let share = share.clamp(0.0, 1.0);
    let mut shape = Shape::new().stroke_path(&circle, 2.0, LineCap::Round, t.hairline_strong());
    if share >= 1.0 {
        shape = shape.stroke_path(&circle, 2.0, LineCap::Round, t.accent);
    } else if share > 0.0 {
        let a = share * std::f32::consts::TAU;
        let arc = Path::from_svg(&format!("M8 2A6 6 0 {} 1 {:.3} {:.3}", u8::from(share > 0.5), 8.0 + 6.0 * a.sin(), 8.0 - 6.0 * a.cos()));
        shape = shape.stroke_path(&arc, 2.0, LineCap::Round, t.accent);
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
        .hover(t.raised())
        .paint_order(-1)
        .frame_motion(rune::Anim::from(SHAPE))
        .transition(Transition::opacity().combined(Transition::offset(-24.0, 0.0)).combined(Transition::scale(0.6)))
        .transition_motion(SHAPE, theme::LEAVE)
        .transition_opacity_motion(theme::ENTER, theme::LEAVE)
        .on_press(move |s: &mut State, tx: &mut rune::Tx| act(s, &id, section, tx))
        .child(mark(s, note));
    if !note.short.is_empty() {
        bubble = bubble.child(text(note.short.clone()).key(format!("island-short-{}", note.id)).font(TextStyle::new(12.0, 600.0).lh(16.0)).color(t.text_2).pr(1.0));
    }
    face(t, bubble, false)
}

/// The open sections: which one, then that one, on the island's own face.
fn body(s: &State, have: &[Section], note: &Note, width: f32) -> El {
    let t = &s.theme;
    let section = s.island.picked.filter(|picked| have.contains(picked)).or(Some(note.section).filter(|own| have.contains(own))).unwrap_or(have[0]);
    let mut body = col()
        .key("island-body")
        .role("region")
        .label("Chat status")
        // As wide as the surface is going to be: it is uncovered while that grows, never wrapped again.
        .w(width)
        .pt(12.0)
        .pb(4.0)
        .gap(8.0)
        .transition(Transition::opacity().combined(Transition::blur(2.5)))
        .transition_motion(theme::ENTER, theme::LEAVE);
    if have.len() > 1 {
        let labels: Vec<&str> = have.iter().map(|section| section.label()).collect();
        let chosen = have.iter().position(|one| *one == section).unwrap_or(0);
        let options = have.to_vec();
        body = body.child(row().w_full().px(12.0).child(crate::settings_ui::segmented_filling(t, "island-sections", &labels, chosen, width - 24.0, move |s: &mut State, at: usize| s.island.picked = options.get(at).copied())));
    }
    let window = rune::memo::layout_with("root", |r| r[3]).unwrap_or(844.0);
    body.child(
        col()
            .key(format!("island-section-{}", section.label()))
            .w_full()
            .px(4.0)
            .max_h((window * 0.4).min(340.0))
            .scroll(ScrollSpec { stick_bottom: false })
            .transition(Transition::opacity())
            .transition_motion(theme::ENTER, rune::Anim::INSTANT)
            .child(content(s, section)),
    )
}

fn content(s: &State, section: Section) -> El {
    use crate::composer_ui as dock;
    let list = col().w_full().gap(2.0);
    match section {
        Section::Activity => {
            let background = dock::shown_background(s);
            list.children(s.lost_queue_notice.then(|| dock::lost_queue_card(s)))
                .children(git_panel_ui::harness_notice(s).map(|notice| dock::notice_card(s, &notice)))
                .children(s.jobs.as_ref().map(|jobs| dock::jobs_row(s, jobs)))
                .children(delegated(s))
                .children((!background.is_empty()).then(|| dock::background_card(s, &background)))
        }
        Section::Queue => {
            let chain = crate::chain_ui::steps(s);
            list.children((!s.queued.is_empty()).then(|| dock::queue_card(s)))
                .children((!chain.is_empty()).then(|| dock::chain_card(s, &chain)))
        }
        Section::Plan => list.child(dock::todos_body(s)),
        Section::Recap => list.children(s.recap().map(|recap| dock::recap_body(s, &recap))),
        Section::Git => list
            .children(git_panel_ui::env_loaded(s).then(|| git_panel_ui::direnv_row(s)).flatten())
            .children(git_panel_ui::git_row(s)),
    }
}

/// The tasks this chat gave to other agents (`StatusStack.tsx`'s Delegated group): each row leads to its chat.
fn delegated(s: &State) -> Option<El> {
    let t = &s.theme;
    let tasks = tasks(s);
    if tasks.is_empty() { return None; }
    let open = crate::composer_ui::group_open(s, "island-delegated", true);
    let mut group = col().key("island-delegated").w_full().child(crate::composer_ui::group_head(s, "island-delegated", "Delegated", tasks_meta(&tasks).unwrap_or_default(), open));
    if open {
        let mut rows = col().key("island-delegated-rows").w_full().px(4.0).pb(4.0).gap(2.0);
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
            let mut one = crate::context_ui::context_row(format!("island-task-{index}"), icon("g", icons::AGENTS, 13.0, t.muted), &task.title, Some(&line), Some(crate::context_ui::readout(tone, awui_view::delegated_tasks::state_words(task), t)), false, t);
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
    s.island.open = open.is_some();
}
