//! The loading screen while a chat opens or starts: the web's `SwitchSplash.tsx`, drawn natively.
//!
//! A cold session's harness needs seconds to come up. The window used to sit on the chat that was left, or on a start
//! screen with only a small spinner in Send, for all of it. After a short wait (a chat that is already live opens faster
//! than that, and never flashes one) the target's own page shows: a comet running the infinity mark in the harness's
//! colour, the chat's name, the harness and project, and a ghost of the thread to come with a sheen passing over it.
//! A starting chat wears the same head in the start screen's hero, whose composer keeps its place, because the first
//! prompt still flies from that card.

use rune::{El, Easing, LineCap, LoopSpec, Sequence, Shape, Transition, col, el, row, text};
use std::time::Duration;

use crate::ui::icon;
use crate::{State, icons, theme};

/// The wait before a splash shows, as the web's `splashReady`.
pub(crate) const WAIT: f64 = 0.15;
/// The web loader's one lap (`loader.css`); the sheen crosses the ghosts on the same clock.
const LAP: f64 = 1.4;

/// A chat on its way to the main pane.
#[derive(Clone, Debug)]
pub(crate) struct Splash {
    pub title: String,
    pub harness_id: String,
    pub project: Option<String>,
    /// The main pane's open this belongs to: a newer one makes it stale.
    pub serial: u64,
    /// When the first poll saw it; the wait counts from there.
    pub since: Option<f64>,
    pub shown: bool,
    /// The chat is on screen under it, and has been drawn once when `drawn`.
    pub landed: bool,
    pub drawn: bool,
}

impl State {
    /// Name the chat now being opened. Nothing shows until `WAIT` has passed.
    pub(crate) fn begin_splash(&mut self, title: &str, harness_id: &str, workspace: &str, serial: u64) {
        let scoped = self.harnesses.iter().find(|h| h.id == harness_id).is_none_or(|h| h.capabilities.supports_project_folders);
        let project = workspace.rsplit('/').find(|part| !part.is_empty()).filter(|_| scoped).map(str::to_string);
        let title = if title.trim().is_empty() { "Chat" } else { title };
        self.splash = Some(Splash { title: title.into(), harness_id: harness_id.into(), project, serial, since: None, shown: false, landed: false, drawn: false });
    }

    /// The open answered: a splash on screen stays for one more frame, over the page it was hiding.
    pub(crate) fn land_splash(&mut self) {
        match &mut self.splash {
            Some(splash) if splash.shown => splash.landed = true,
            _ => self.splash = None,
        }
    }

    /// The person went somewhere else while a chat was opening: the later choice wins, so the late answer is dropped.
    pub(crate) fn cancel_splash(&mut self) {
        if self.splash.take().is_some_and(|splash| !splash.landed) { self.ops.bump(crate::r2::Destination::Main); }
    }
}

/// Whether the main pane is the splash alone. A landed one lies over the chat instead.
pub(crate) fn covers(s: &State) -> bool { s.splash.as_ref().is_some_and(|splash| splash.shown && !splash.landed) }

/// Whether the start screen's hero has given its words to the chat it is starting.
pub(crate) fn starting(s: &State) -> bool { s.start.splash }

/// Move both splashes through their wait and their exit. Entrances here have no click of their own in this commit, so they
/// ask for their motion; the chat itself mounts in the commit before, still covered, so only the splash fades.
pub(crate) fn poll(s: &mut State, t: f64, tx: &mut rune::Tx) -> bool {
    let mut changed = false;
    if s.start.busy && s.start.pending.is_some() {
        let since = *s.start.splash_since.get_or_insert(t);
        if !s.start.splash {
            if t - since >= WAIT { s.start.splash = true; tx.animated(); changed = true; } else { tx.wake_after(Duration::from_millis(16)); }
        }
    } else if s.start.splash_since.take().is_some() && std::mem::take(&mut s.start.splash) {
        // A failed start gives the hero its words back; a good one has already left this screen.
        if s.session.is_none() && s.opening.is_none() { tx.animated(); changed = true; }
    }
    let current = s.ops.expected[crate::r2::Destination::Main as usize];
    let Some(splash) = &mut s.splash else { return changed };
    if splash.landed {
        if splash.drawn { s.splash = None; tx.animated(); changed = true; } else { splash.drawn = true; tx.wake_after(Duration::from_millis(16)); }
        return changed;
    }
    if splash.serial != current { s.splash = None; return true; }
    let since = *splash.since.get_or_insert(t);
    if !splash.shown && t - since >= WAIT { splash.shown = true; tx.animated(); changed = true; }
    tx.wake_after(Duration::from_millis(16));
    changed
}

/// The full pane: the header naming the chat being opened, the head, and the thread to come.
pub(crate) fn view(s: &State) -> Option<El> {
    let splash = s.splash.as_ref().filter(|splash| splash.shown)?;
    let t = &s.theme;
    let hue = crate::sidebar_ui::harness_hue(s, &splash.harness_id);
    let phone = crate::ui::narrow();
    let head = col().key("splash-head").max_w(640.0).px(16.0).gap(10.0).items_center()
        .child(mark(hue, t, s.reduced))
        .child(text(splash.title.clone()).key("splash-title").font(theme::splash_title()).color(t.text).max_lines(2).align(rune::Align::Center))
        .child(place(s, &splash.harness_id, splash.project.as_deref()))
        .transition(Transition::offset(0.0, 8.0).combined(Transition::opacity())).transition_motion(theme::SETTLE_IN, theme::LEAVE);
    let gutter = if phone { 12.0 } else { crate::ui::CHAT_GUTTER };
    let page = col().key("splash-page").w_full().grow(1.0).min_h(0.0).pt(if phone { 64.0 } else { 88.0 }).gap(34.0).items_center()
        // The web's wash: a wide ellipse of the harness's hue near the top, gone before the thread begins.
        .radial_gradient([0.5, 0.18], [620.0, 300.0], [(0.0, theme::srgb_mix(t.bg, hue, 0.09)), (1.0, t.bg)])
        .clip_rounded(0.0)
        .child(head)
        .child(thread(t, hue, s.reduced).max_w(crate::ui::chat_col(s)).px(gutter));
    Some(col().key("splash").role("status").label(format!("Opening {}", splash.title)).w_full().h_full().fill(t.bg)
        .child(crate::ui::splash_header(s, &splash.title))
        .child(page)
        .transition(Transition::opacity()).transition_motion(theme::ENTER, theme::SETTLE_IN))
}

/// The infinity mark at the web loader's 56 by 28: its track, then a comet that runs it once a lap.
///
/// The run is the path in short pieces, each brightening as the head passes and fading behind it. The engine loops that
/// opacity by itself, so nothing here rebuilds the view; under reduced motion the whole mark simply wears the hue.
pub(crate) fn mark(hue: rune::Color, t: &theme::Theme, reduced: bool) -> El {
    const PATH: &str = "M28 14C22 6 10 6 10 14C10 22 22 22 28 14C34 6 46 6 46 14C46 22 34 22 28 14Z";
    // Pieces shorter than the stroke is wide: their round ends then overlap evenly, where longer ones read as beads.
    const PIECES: usize = 64;
    let path = |color| Shape::new().view_box(56.0, 28.0).stroke_svg(PATH, 2.5, LineCap::Round, color);
    let mut mark = el().key("splash-mark").size(56.0, 28.0)
        .child(el().key("splash-track").absolute(0.0, 0.0).size(56.0, 28.0).shape(path(if reduced { hue } else { t.hairline_strong() })));
    if reduced { return mark; }
    let run = path(hue);
    for i in 0..PIECES {
        let (from, to) = (i as f32 / PIECES as f32, (i + 1) as f32 / PIECES as f32);
        let piece = el().key(format!("splash-run-{i}")).absolute(0.0, 0.0).size(56.0, 28.0).shape(run.trimmed(from, to));
        mark = mark.child(crate::indicator::indicator(piece, LoopSpec::sequence(Sequence::new(COMET).repeating().delay(LAP * f64::from(from)))));
    }
    mark
}

/// One piece of the comet: dark until the head arrives, lit at once, then a tail of about a third of the lap.
const COMET: &[rune::Beat] = &[
    rune::Beat::new(0.0).opacity(0.0),
    rune::Beat::new(0.05).opacity(1.0),
    rune::Beat::new(0.16).opacity(1.0),
    rune::Beat::new(0.62).opacity(0.0).easing(Easing::EASE_OUT),
    rune::Beat::new(LAP).opacity(0.0),
];

/// Where the chat lives: the harness's own mark and name, then the project when it has one.
pub(crate) fn place(s: &State, harness_id: &str, project: Option<&str>) -> El {
    let t = &s.theme;
    let ink = theme::srgb_mix(crate::sidebar_ui::harness_hue(s, harness_id), t.text, 0.20);
    let harness = s.harnesses.iter().chain(&s.start.harnesses).find(|h| h.id == harness_id);
    let name = harness.map_or_else(|| crate::inbox::harness_name(harness_id).to_string(), |h| h.display_name.clone());
    let face = match harness {
        Some(harness) => crate::start_extras_ui::harness_mark_el(harness, 15.0, ink, "splash-harness"),
        None => crate::start_extras_ui::fallback_mark_el(15.0, ink, "splash-harness"),
    };
    let mut line = row().key("splash-place").gap(7.0).center_y().child(face).child(text(name).font(theme::small()).color(t.text_2));
    if let Some(project) = project {
        line = line.child(el().size(3.0, 3.0).radius(1.5).fill(t.faint()))
            .child(icon("splash-folder", icons::FOLDER, 13.0, t.muted))
            .child(text(project.to_string()).font(theme::small()).color(t.muted).truncate().max_w(240.0));
    }
    line
}

/// The thread to come: a prompt, an answer, a short prompt, and the start of its answer (`.ghost-thread`).
fn thread(t: &theme::Theme, hue: rune::Color, reduced: bool) -> El {
    let line = |i: usize, width: f32| ghost(t, hue, reduced, &format!("line-{i}"), 12.0, 6.0).w_frac(width);
    let bubble = |i: usize, width: f32| row().w_full().justify_end().child(ghost(t, hue, reduced, &format!("bubble-{i}"), 38.0, 14.0).w_frac(width));
    col().key("splash-thread").w_full().gap(11.0)
        .child(bubble(0, 0.46))
        .child(el().h(3.0))
        .child(line(0, 0.92)).child(line(1, 0.78)).child(line(2, 0.85)).child(line(3, 0.40))
        .child(el().h(7.0))
        .child(bubble(1, 0.30))
        .child(el().h(3.0))
        .child(line(4, 0.88)).child(line(5, 0.64))
}

/// The first lines of an answer that has not begun, under a prompt that has.
pub(crate) fn answer(t: &theme::Theme, hue: rune::Color, reduced: bool, lines: usize) -> El {
    col().key("splash-answer").w_full().gap(11.0)
        .children([0.92, 0.64, 0.40].into_iter().take(lines).enumerate().map(|(i, width)| ghost(t, hue, reduced, &format!("answer-{i}"), 12.0, 6.0).w_frac(width)))
}

/// One ghost shape: the text colour at 6 %, and a sheen of the harness's hue that crosses it once a lap.
fn ghost(t: &theme::Theme, hue: rune::Color, reduced: bool, key: &str, h: f32, radius: f32) -> El {
    let shape = el().key(format!("splash-{key}")).h(h).radius(radius).clip_rounded(radius).fill(t.text.alpha(0.06));
    if reduced { return shape; }
    let clear = hue.alpha(0.0);
    let sheen = el().key("sheen").absolute(0.0, 0.0).w_full().h(h)
        .linear_gradient(std::f32::consts::FRAC_PI_2, [(0.0, clear), (0.5, hue.alpha(0.16)), (1.0, clear)]);
    shape.child(crate::indicator::indicator(sheen, LoopSpec::slide(LAP, [-1.0, 0.0], [1.0, 0.0]).easing(Easing::LINEAR)))
}

/// A cold session half way through its open, for the stills and the tests.
pub(crate) fn scene(s: &mut State) {
    s.harnesses = vec![crate::harness_fixture(true, "claude", "Claude Code")];
    s.harnesses = vec![awui_client::HarnessStatus { id: "claude".into(), display_name: "Claude Code".into(), accent: "orange".into(), ..crate::start_ui::fixture_harness() }];
    s.begin_splash("Make the sidebar remember which projects were folded", "claude", "/projects/awui", s.ops.expected[crate::r2::Destination::Main as usize]);
    if let Some(splash) = &mut s.splash { splash.shown = true; }
}

/// The start screen with its first prompt accepted and the harness still coming up.
pub(crate) fn scene_starting(s: &mut State) {
    crate::start_ui::scene(s);
    s.harnesses = s.start.harnesses.clone();
    s.draft = rune::TextEdit::new("Find where the native start screen is drawn");
    s.start.pending = Some(s.draft.text.clone());
    s.start.busy = true;
    s.start.splash = true;
    s.start.splash_since = Some(0.0);
}
