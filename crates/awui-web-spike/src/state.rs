// The native demo's view state, restricted to deterministic fixture data.
// Browser startup never reads arguments, a server, a clock subprocess, or the filesystem.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use rune::time::Instant;
use rune::{AppSpec, Cx, El, Key, KeyEvent, LoopSpec, TextEdit, Tx, Waker};
use rune_kit::{Kit, PaletteSeed};

use crate::feed::{Message, Row};
use crate::model::{Request, Todo, Turn};
use crate::theme::{Theme};

/// Where the transcript last scrolled: a wall-clock instant, since `El::on_scroll_offset`
/// hands out no app state. The blur gate needs it to drop the blur while a scroll settles.
static SCROLL_AT_MS: AtomicU64 = AtomicU64::new(0);

fn millis_now() -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_millis() as u64
}

#[cfg(target_arch = "wasm32")]
fn run_showcase() {
    rune::App::new(AppSpec::<State> {
        fonts: &[
            include_bytes!("../assets/fonts/Inter.ttf"),
            include_bytes!("../assets/fonts/JetBrainsMono.ttf"),
        ],
        families: ("Inter", "JetBrains Mono"),
        poll: Some(poll),
        on_key: Some(on_key),
        setup: Some(setup),
        ..AppSpec::new("awui web spike", (1280.0, 800.0), || {
            let mut state = State::new();
            state.load_fixture("showcase");
            state.open.insert("proc-p1".to_string());
            state
        }, view)
    })
        .on_ready(|_| crate::mark_ready())
        .run();
}

/// The effort track's five stop centres, in points, for a 260 pt-wide curve.
const EFFORT_STOPS: [f32; 5] = [8.0, 69.0, 130.0, 191.0, 252.0];
const EFFORT_LABELS: [&str; 5] = ["none", "low", "medium", "high", "max"];

/// One approval card in the stack.
#[derive(Clone, Debug)]
struct Approval {
    id: u32,
    title: String,
    detail: String,
}

/// A press ripple: where it started and when, in seconds on the frame clock.
#[derive(Clone, Copy, Debug)]
struct Ripple {
    x: f32,
    y: f32,
    at: f64,
}

/// A prompt in the queue.
#[derive(Clone, Debug)]
struct Queued {
    id: String,
    text: String,
}

struct State {
    theme: Theme,
    kit: Kit,
    rows: Vec<Row>,
    messages: Vec<Message>,
    /// The chat as the real transcript draws it (`chat_ui`): turns, and what waits on a person.
    turns: Vec<Turn>,
    requests: Vec<Request>,
    /// Which folds are open, by key: a process card, a call, a thought.
    open: std::collections::HashSet<String>,
    /// Prompts waiting for the run to settle, in the order they will be sent.
    queued: Vec<Queued>,
    /// The agent's checklist, drawn as the stack's Todos row.
    todos: Vec<Todo>,
    /// A run is going: the composer offers Steer, Follow-up and Stop.
    working: bool,
    /// Background notices, newest in front.
    toasts: toasts::Stack,
    /// The demo's three tab names. Fixture tabs have no server sessions.
    tabs: Vec<String>,
    draft: TextEdit,
    /// The synthetic stream's clock: which answer is filling, and when the next turn may start.
    player: feed::Player,
    /// The tool card's body is open.
    card_open: bool,
    /// The chat's tool row is open (the transcript's own spring disclosure).
    tool_open: bool,
    /// The spike panel on the right (F9).
    spike_open: bool,
    /// The sidebar's three session groups, folded by their own heads, and the list they make.
    folded: [bool; 3],
    items: Vec<feed::SidebarItem>,
    /// Which of the demo's open tabs is shown.
    active_tab: usize,
    /// The liquid bar's fill target (springs to it), and when it steps.
    progress: f32,
    progress_up: bool,
    progress_at: f64,
    /// The context ring's share, retargeted every couple of seconds.
    context: f32,
    context_at: f64,
    /// The effort slider's liquid engine.
    effort: effort::LiquidState,
    effort_dragging: bool,
    effort_last_stop: usize,
    /// Remaining approval cards, newest last.
    approvals: Vec<Approval>,
    /// The queued prompt has flown to the transcript.
    flown: bool,
    /// The model menu is open.
    menu_open: bool,
    /// The effort and permission popovers, each anchored to its chip (one open at a time).
    effort_open: bool,
    perm_open: bool,
    permission: String,
    model: String,
    /// Empty on a fixture, where the menus show stand-ins. No harness configuration is read.
    model_options: Vec<(String, String, String)>,
    perm_options: Vec<(String, String, String)>,
    levels: Vec<String>,
    /// The frame overlay is visible.
    overlay: bool,
    /// Reduced motion, toggled until F11 (the system setting is ORed in).
    reduced: bool,
    ripple: Option<Ripple>,
    now: f64,
    /// The device scale the window reports, copied from `Tx::scale` in `poll`.
    scale_hint: f32,
}

impl State {
    fn new() -> State {
        let theme = Theme::light();
        let mut kit = Kit::from_palette(PaletteSeed { bg: theme.bg, fg: theme.text, accent: theme.accent });
        // awui's chat is 14.5 on a 1.62 line and its code 12.5.
        kit.ty.body = theme::body();
        kit.ty.body_medium = theme::body_medium();
        kit.ty.ui = theme::small();
        kit.ty.ui_medium = theme::small();
        kit.ty.mono = theme::mono();
        kit.ty.small = theme::label();
        let mut draft = TextEdit::new("");
        draft.focused = true;
        let effort = effort::initial_state(EFFORT_STOPS[2], &EFFORT_STOPS);
        let rows = feed::inbox(300);
        let folded = [false; 3];
        State {
            theme,
            kit,
            items: feed::sidebar_items(&rows, folded),
            rows,
            tabs: vec!["Rewrite the sidebar filters".to_string(), "Gate the composer blur".to_string(), "Session search".to_string()],
            messages: feed::seed_transcript(),
            turns: Vec::new(),
            requests: Vec::new(),
            open: std::collections::HashSet::new(),
            queued: Vec::new(),
            todos: Vec::new(),
            working: false,
            toasts: toasts::Stack::default(),
            draft,
            player: feed::Player::new(),
            card_open: false,
            tool_open: false,
            spike_open: false,
            folded,
            active_tab: 0,
            progress: 0.12,
            progress_up: true,
            progress_at: 0.0,
            context: 0.61,
            context_at: 0.0,
            effort,
            effort_dragging: false,
            effort_last_stop: 2,
            approvals: demo_approvals(),
            flown: false,
            menu_open: false,
            effort_open: false,
            perm_open: false,
            permission: "Ask first".to_string(),
            model: "deepseek-v4.1-flash".to_string(),
            model_options: Vec::new(),
            perm_options: Vec::new(),
            levels: Vec::new(),
            overlay: false,
            reduced: false,
            ripple: None,
            now: 0.0,
            scale_hint: 1.0,
        }
    }

    /// The work recap's words and count, from the turns on screen: "Work recap · 2 files · 1 check".
    fn recap(&self) -> Option<(String, String)> {
        let files: usize = self.turns.iter().map(|t| t.files.len()).sum();
        let checks = self.turns.iter().filter_map(|t| t.process.as_ref()).flat_map(|p| p.tools()).filter(|c| c.kind == model::Kind::Test).count();
        if files == 0 && checks == 0 {
            return None;
        }
        let mut parts = Vec::new();
        if files > 0 {
            parts.push(format!("{files} {}", if files == 1 { "file" } else { "files" }));
        }
        if checks > 0 {
            parts.push(format!("{checks} {}", if checks == 1 { "check" } else { "checks" }));
        }
        Some(("Work recap".to_string(), parts.join(" · ")))
    }

    /// A queued prompt starts now: its row leaves the stack and its turn arrives under the same id.
    fn promote_queued(&mut self, id: &str) {
        if let Some(at) = self.queued.iter().position(|q| q.id == id) {
            let q = self.queued.remove(at);
            self.turns.push(Turn { id: q.id, prompt: q.text, time: "now".to_string(), process: None, answer: String::new(), files: Vec::new(), plan: None, running: true });
        }
    }

    /// A queued prompt is dropped: its row folds away.
    fn drop_queued(&mut self, id: &str) {
        self.queued.retain(|q| q.id != id);
    }

    /// The first working inbox row, as the native demo chooses for its fixture.
    fn active_tab_row(&self) -> usize {
        self.rows.iter().position(|r| r.state == feed::RowState::Working).unwrap_or(0)
    }

    /// What the header says: a waiting request first, then a run that is going, else idle.
    fn run_state(&self) -> model::RunState {
        if !self.requests.is_empty() {
            model::RunState::Asking
        } else if self.working || self.turns.iter().any(|t| t.running) {
            model::RunState::Working
        } else {
            model::RunState::Idle
        }
    }

    /// Open one popover and close the others; opening the open one closes it.
    fn pop(&mut self, which: u8) {
        let was = [self.menu_open, self.effort_open, self.perm_open];
        self.menu_open = which == 0 && !was[0];
        self.effort_open = which == 1 && !was[1];
        self.perm_open = which == 2 && !was[2];
    }

    fn close_pops(&mut self) {
        self.menu_open = false;
        self.effort_open = false;
        self.perm_open = false;
    }

    /// Whether the fold with this key is open.
    fn is_open(&self, key: &str) -> bool {
        self.open.contains(key)
    }

    /// Open or fold one card, call or thought.
    fn toggle(&mut self, key: &str) {
        if !self.open.remove(key) {
            self.open.insert(key.to_string());
        }
    }

    /// Fixture requests change local state only. No request is sent to a server.
    fn answer_request(&mut self, id: &str, _answer: awui_web_spike_chat::Answer) {
        self.requests.retain(|r| r.id != id);
    }

    fn stop_run(&mut self) {
        self.working = false;
    }

    /// The level the effort slider's stop names, or the fixture's plain-English stop.
    fn effort_label(&self) -> String {
        if self.levels.is_empty() {
            return EFFORT_LABELS[self.effort_last_stop.min(4)].to_string();
        }
        let n = self.levels.len();
        let at = ((self.effort_last_stop.min(4) * (n - 1)) as f32 / 4.0).round() as usize;
        self.levels[at.min(n - 1)].clone()
    }

    /// A fixture's model/permission popovers change the label, never a harness configuration.
    fn patch_config(&mut self, patch: serde_json::Value) {
        if let Some(model) = patch.get("model").and_then(|value| value.as_str()) {
            self.model = model.to_string();
        }
        if let Some(mode) = patch.get("permissionMode").and_then(|value| value.as_str()) {
            self.permission = mode.to_string();
        }
    }

    fn send_effort(&mut self) {}

    /// Seed the chat from a named fixture.
    fn load_fixture(&mut self, name: &str) -> bool {
        match fixture::named(name) {
            Some((turns, requests)) => {
                self.turns = turns;
                self.requests = requests;
                self.player.no_stream = true;
                true
            }
            None => false,
        }
    }

    fn streaming(&self) -> bool {
        self.player.typing()
    }

    /// Seconds since the transcript last scrolled.
    fn since_scroll(&self) -> f64 {
        let at = SCROLL_AT_MS.load(Ordering::Relaxed);
        if at == 0 {
            return f64::INFINITY;
        }
        (millis_now() as f64 - at as f64) / 1000.0
    }

    /// Fold or unfold one of the sidebar's groups.
    fn toggle_fold(&mut self, group: usize) {
        if let Some(folded) = self.folded.get_mut(group) {
            *folded = !*folded;
        }
        self.items = feed::sidebar_items(&self.rows, self.folded);
    }

    /// The glass gate: no blur while a run streams or a scroll is settling (600 ms).
    fn blur_sigma(&self) -> f32 {
        let moving = self.streaming() || (!self.player.no_stream && !self.player.paused && self.since_scroll() < 0.6);
        if moving { 0.0 } else { 6.0 }
    }
}

fn poll(s: &mut State, t: f64, tx: &mut Tx) -> bool {
    let dt = (t - s.now).max(0.0).min(0.25);
    s.now = t;
    s.scale_hint = tx.scale();
    let mut changed = false;
    // The fixture's deterministic stream shares the native demo's clock.
    if !s.player.no_stream && !s.player.paused {
        changed |= s.player.tick(&mut s.messages, t, dt as f32);
        if s.player.typing() {
            tx.wake_after(Duration::from_millis(16));
        } else {
            tx.wake_after(Duration::from_secs_f64((s.player.next_turn_at - t).max(0.016)));
        }
    }
    if t - s.progress_at > 2.4 {
        s.progress_at = t;
        s.progress = if s.progress_up { 1.0 } else { 0.0 };
        s.progress_up = !s.progress_up;
        changed = true;
        if s.player.no_stream {
            tx.wake_after(Duration::from_secs_f64(2.4));
        }
    }
    if t - s.context_at > 1.8 {
        s.context_at = t;
        s.context = 0.65 + 0.13 * (t * 0.21).sin() as f32;
        changed = true;
        if s.player.no_stream {
            tx.wake_after(Duration::from_millis(900));
        }
    }
    changed |= s.toasts.sweep(t);
    if let Some(d) = s.toasts.next_deadline() {
        tx.wake_after(Duration::from_secs_f64((d - t).max(0.016)));
    }
    // The effort simulation runs in fixed 1/120 s steps while the bead is moving.
    let steps = ((dt / f64::from(effort::STEP)).round() as usize).clamp(1, 8);
    if !effort::rested(&s.effort) {
        for _ in 0..steps {
            effort::simulate(&mut s.effort, &EFFORT_STOPS, effort::STEP);
        }
        changed = true;
        tx.wake_after(Duration::from_millis(8));
    }
    if let Some(r) = s.ripple {
        if t - r.at > 0.45 {
            s.ripple = None;
            changed = true;
        } else {
            changed = true;
            tx.wake_after(Duration::from_millis(16));
        }
    }
    if s.overlay && !s.streaming() {
        tx.wake_after(Duration::from_millis(200));
    }
    changed
}

fn on_key(s: &mut State, key: &KeyEvent, tx: &mut Tx) -> bool {
    match key.key {
        Key::Function(9) => { s.spike_open = !s.spike_open; true }
        Key::Function(12) => { s.overlay = !s.overlay; true }
        Key::Function(11) => { s.reduced = !s.reduced; true }
        Key::Function(10) => { s.player.paused = !s.player.paused; tx.request_poll(); true }
        _ if key.is_command('f') && key.mods.shift => { s.overlay = !s.overlay; true }
        _ => false,
    }
}

fn setup(_s: &mut State, _waker: Waker) {}

fn view(s: &State, cx: &mut Cx<State>) -> El {
    cx.reduced_motion(s.reduced || cx.system_reduced_motion());
    ui::view(s, cx)
}

/// awui's working pulse on a status dot.
pub(crate) fn pulse() -> LoopSpec {
    LoopSpec::opacity(theme::PULSE_SECONDS, 0.0, 0.55, 1.0)
}

/// The initial spike stack, local fixture state rather than a server's requests.
fn demo_approvals() -> Vec<Approval> {
    vec![
        Approval { id: 1, title: "Run the test suite".into(), detail: "npm test · 1 212 tests, 4 workers".into() },
        Approval { id: 2, title: "Write thread.ts".into(), detail: "outside the project root: /tmp/scratch".into() },
        Approval { id: 3, title: "Push the branch".into(), detail: "git push origin rust-spike-rune".into() },
    ]
}
