//! Collection for Rune's performance HUD. The window callbacks share the UI thread.
use std::cell::RefCell;
use std::sync::LazyLock;
use std::time::{Duration, Instant};

use awui_client::StreamEvent;
use awui_view::session::Session;
use rune::{FrameGate, FrameObservation, FrameStage, StageBoundary, Tx};

use crate::{State, frames::{FrameStats, FrameWork}};

pub const PREF: &str = "performanceHud";
pub const LABEL: &str = "Performance HUD";
pub const KEY: &str = "F12";
const REFRESH: Duration = Duration::from_millis(500);

// Rune skips its frame-report clocks and callbacks entirely while this gate is closed.
pub static FRAME_GATE: LazyLock<FrameGate> = LazyLock::new(|| FrameGate::new(false));

#[derive(Default, PartialEq)]
pub struct Snapshot {
    pub frames: crate::frames::Snapshot,
    pub cpu: Option<f64>,
    pub rss_mib: Option<f64>,
    pub sse_per_second: f64,
    pub reconnects: u64,
    pub idle_per_second: Option<f64>,
}

thread_local! {
    static CAPTURE: RefCell<Option<Capture>> = const { RefCell::new(None) };
}

struct Capture {
    start: Instant,
    last_refresh: Instant,
    frames: FrameStats,
    frame_work: FrameWork,
    redraw_started: Option<Instant>,
    view_started: Option<Instant>,
    stream_events: u64,
    reconnects: u64,
    idle_redraws: u64,
    idle_since: Option<Instant>,
    hud_only: bool,
    #[cfg(target_os = "linux")]
    cpu_baseline: Option<(Instant, u64)>,
}

impl Capture {
    fn new(now: Instant) -> Self {
        Self {
            start: now,
            last_refresh: now,
            frames: FrameStats::new(),
            frame_work: FrameWork::default(),
            redraw_started: None,
            view_started: None,
            stream_events: 0,
            reconnects: 0,
            idle_redraws: 0,
            idle_since: None,
            hud_only: false,
            #[cfg(target_os = "linux")]
            cpu_baseline: None,
        }
    }

    fn observe(&mut self, event: &StreamEvent) {
        match event {
            StreamEvent::Snapshot { .. } | StreamEvent::Event { .. } => self.stream_events += 1,
            StreamEvent::Reconnecting { .. } => self.reconnects += 1,
            _ => {}
        }
    }

    fn idle(&mut self, now: Instant, idle: bool) {
        if idle {
            self.idle_since.get_or_insert(now);
        } else {
            self.idle_since = None;
            self.idle_redraws = 0;
        }
    }

    fn drawn(&mut self, now: Instant, refresh_hz: Option<f64>, input: Option<Duration>) {
        let mut work = std::mem::take(&mut self.frame_work);
        work.input_ms = input.map(|wait| wait.as_secs_f64() * 1000.0);
        let input = input.is_some();
        if std::mem::take(&mut self.hud_only) && !input { return; }
        if self.idle_since.is_some() && !input {
            self.idle_redraws += 1;
        }
        self.frames.push(now.saturating_duration_since(self.start).as_secs_f64(), refresh_hz, work);
    }

    fn refresh(&mut self, now: Instant) -> Option<Snapshot> {
        let elapsed = now.duration_since(self.last_refresh);
        if elapsed < REFRESH { return None; }
        let idle_elapsed = self.idle_since.map(|since| now.duration_since(since.max(self.last_refresh)));
        self.last_refresh = now;
        let (cpu, rss_mib) = self.process(now);
        let idle_redraws = std::mem::take(&mut self.idle_redraws);
        Some(Snapshot {
            frames: self.frames.snapshot(now.duration_since(self.start).as_secs_f64()),
            cpu,
            rss_mib,
            sse_per_second: std::mem::take(&mut self.stream_events) as f64 / elapsed.as_secs_f64(),
            reconnects: self.reconnects,
            idle_per_second: idle_elapsed.filter(|elapsed| *elapsed >= REFRESH).map(|elapsed| {
                idle_redraws as f64 / elapsed.as_secs_f64()
            }),
        })
    }

    #[cfg(target_os = "linux")]
    fn process(&mut self, now: Instant) -> (Option<f64>, Option<f64>) {
        use nix::unistd::{SysconfVar, sysconf};
        use std::sync::OnceLock;

        static PROC_UNITS: OnceLock<(Option<f64>, Option<f64>)> = OnceLock::new();
        let (hz, page_size) = *PROC_UNITS.get_or_init(|| {
            let positive = |var| sysconf(var).ok().flatten().filter(|n| *n > 0).map(|n| n as f64);
            (positive(SysconfVar::CLK_TCK), positive(SysconfVar::PAGE_SIZE))
        });
        let ticks = std::fs::read_to_string("/proc/self/stat").ok().and_then(|stat| cpu_ticks(&stat));
        let baseline = std::mem::replace(&mut self.cpu_baseline, ticks.map(|ticks| (now, ticks)));
        let cpu = ticks.zip(baseline).zip(hz).and_then(|((ticks, (at, prior)), hz)| {
            let elapsed = now.duration_since(at).as_secs_f64();
            Some(100.0 * ticks.checked_sub(prior)? as f64 / (hz * elapsed))
        });
        let rss_mib = std::fs::read_to_string("/proc/self/statm").ok().and_then(|statm| {
            let pages = statm.split_ascii_whitespace().nth(1)?.parse::<u64>().ok()?;
            Some(pages as f64 * page_size? / (1024.0 * 1024.0))
        });
        (cpu, rss_mib)
    }

    #[cfg(not(target_os = "linux"))]
    fn process(&mut self, _: Instant) -> (Option<f64>, Option<f64>) { (None, None) }
}

#[cfg(target_os = "linux")]
fn cpu_ticks(stat: &str) -> Option<u64> {
    // comm is parenthesized and can itself contain spaces or closing parentheses.
    // After its final ')' the first field is state (3); utime/stime are fields 14/15.
    let mut fields = stat.rsplit_once(')')?.1.split_ascii_whitespace();
    let user = fields.nth(11)?.parse::<u64>().ok()?;
    user.checked_add(fields.next()?.parse::<u64>().ok()?)
}

pub fn toggle(s: &mut State) {
    s.overlay = !s.overlay;
    s.prefs.set_flag(PREF, s.overlay);
    s.performance = Snapshot::default();
    FRAME_GATE.set_enabled(s.overlay && !s.performance_fixture);
    CAPTURE.with_borrow_mut(|capture| *capture = None);
}

/// Poll before the application so SSE drained by this frame lands in the next sample.
pub fn begin(s: &State) {
    if s.overlay && !s.performance_fixture {
        CAPTURE.with_borrow_mut(|capture| {
            capture.get_or_insert_with(|| {
                FRAME_GATE.set_enabled(true);
                Capture::new(Instant::now())
            });
        });
    }
}

/// An unchanged app can still repaint the HUD's numbers. Mark that frame so the HUD's own
/// heartbeat cannot be mistaken for a busy idle loop.
pub fn poll(s: &mut State, tx: &mut Tx, app_changed: bool) -> bool {
    if !s.overlay || s.performance_fixture { return app_changed; }
    let idle = !s.streaming() && !s.session.as_ref().is_some_and(Session::busy)
        && !s.side.session.as_ref().is_some_and(Session::busy);
    CAPTURE.with_borrow_mut(|slot| {
        let now = Instant::now();
        let capture = slot.get_or_insert_with(|| Capture::new(now));
        capture.idle(now, idle);
        let hud_changed = if let Some(snapshot) = capture.refresh(now) {
            let changed = snapshot != s.performance;
            s.performance = snapshot;
            changed
        } else {
            false
        };
        capture.hud_only = hud_changed && !app_changed;
        crate::wake_again(tx, REFRESH.saturating_sub(now.duration_since(capture.last_refresh)));
        app_changed || hud_changed
    })
}

pub fn drain(session: &mut Session) -> bool {
    CAPTURE.with_borrow_mut(|slot| match slot.as_mut() {
        Some(capture) => {
            let start = Instant::now();
            let changed = session.drain_observed(|event| capture.observe(event));
            capture.frame_work.fold_ms += start.elapsed().as_secs_f64() * 1000.0;
            changed
        }
        None => session.drain(),
    })
}

pub fn fold<T>(enabled: bool, run: impl FnOnce() -> T) -> T {
    let start = enabled.then(Instant::now);
    let result = run();
    if let Some(start) = start {
        CAPTURE.with_borrow_mut(|slot| {
            if let Some(capture) = slot.as_mut() {
                capture.frame_work.fold_ms += start.elapsed().as_secs_f64() * 1000.0;
            }
        });
    }
    result
}

pub fn frame_observation(observation: FrameObservation<'_>) {
    match observation {
        FrameObservation::Stage(stage) if matches!(stage.stage(), FrameStage::Redraw | FrameStage::View) && stage.seq().is_some() => {
            CAPTURE.with_borrow_mut(|slot| {
                let Some(capture) = slot.as_mut() else { return };
                let (started, spent) = if stage.stage() == FrameStage::Redraw {
                    (&mut capture.redraw_started, &mut capture.frame_work.frame_ms)
                } else {
                    (&mut capture.view_started, &mut capture.frame_work.view_ms)
                };
                match stage.boundary() {
                    StageBoundary::Begin => *started = Some(stage.at()),
                    StageBoundary::End => {
                        if let Some(start) = started.take() {
                            *spent += stage.at().duration_since(start).as_secs_f64() * 1000.0;
                        }
                    }
                }
            });
        }
        FrameObservation::Encoded(frame) => {
            CAPTURE.with_borrow_mut(|slot| {
                let Some(capture) = slot.as_mut() else { return };
                if frame.outcome() == rune::FrameOutcome::Drawn {
                    capture.drawn(frame.at(), frame.refresh_hz(), frame.input_to_frame());
                } else {
                    capture.frame_work = FrameWork::default();
                    capture.hud_only = false;
                }
            });
        }
        _ => {}
    }
}

/// Frozen readings make the scene reproducible and exercise long numeric values in both schemes.
pub fn scene(s: &mut State, light: bool) {
    s.load_fixture("showcase");
    s.set_scheme(light);
    s.overlay = true;
    s.performance_fixture = true;
    let mut frames = FrameStats::new();
    let mut at = 0.0;
    for i in 0..105 {
        let work = FrameWork {
            frame_ms: if i % 23 == 18 { 36.8 } else { 5.8 + f64::from(i % 7) * 0.34 },
            fold_ms: 0.18 + f64::from(i % 11) * 0.07,
            view_ms: 2.15 + f64::from(i % 17) * 0.13,
            input_ms: (i % 6 == 0).then(|| 8.4 + f64::from(i % 5) * 0.9),
        };
        frames.push(at, Some(60.0), work);
        at += 1.0 / 60.0;
    }
    s.performance = Snapshot {
        frames: frames.snapshot(at),
        cpu: Some(12.4),
        rss_mib: Some(143.8),
        sse_per_second: 41.5,
        reconnects: 2,
        idle_per_second: Some(0.0),
    };
}

pub fn settings_scene(s: &mut State, light: bool) {
    crate::appearance_scene::scene(s, light, false);
    s.settings.section = crate::settings_ui::section_at("device");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hud_defaults_off_and_the_toggle_updates_the_saved_preference() {
        let mut state = State::new();
        assert!(!state.overlay);
        assert!(!state.prefs.flag(PREF));
        toggle(&mut state);
        assert!(state.overlay && state.prefs.flag(PREF));
        toggle(&mut state);
        assert!(!state.overlay && !state.prefs.flag(PREF));
    }

    #[test]
    fn f12_palette_and_settings_toggle_the_same_hud() {
        let mut state = State::new();
        settings_scene(&mut state, false);
        state.reduced = true;
        let mut rt = rune::Runtime::new(state, crate::view, (1280.0, 800.0), rune::Env::new(true, 2.0));
        rt.on_key = Some(crate::on_key);
        rt.frame(0.0);
        rt.click_by_role("switch", LABEL);
        rt.frame(0.0);
        assert!(rt.state.overlay && rt.state.prefs.flag(PREF));

        rt.key(rune::KeyEvent { key: rune::Key::Function(12), mods: Default::default() });
        rt.frame(0.0);
        assert!(!rt.state.overlay && !rt.state.prefs.flag(PREF));
        assert!(!rt.elements().iter().any(|el| el.role == "group" && el.label.as_deref() == Some(LABEL) && el.opacity > 0.01));

        rt.update(|s, _| {
            s.settings.open = false;
            crate::palette_ui::open(s);
            s.palette.text = LABEL.into();
            crate::palette_ui::run(s, 0);
        });
        rt.frame(0.0);
        assert!(rt.state.overlay && rt.state.prefs.flag(PREF));
        assert!(rt.elements().iter().any(|el| el.role == "group" && el.label.as_deref() == Some(LABEL) && el.opacity == 1.0));
    }

    #[test]
    fn figures_share_the_same_right_inset_and_fit_the_card() {
        let mut state = State::new();
        scene(&mut state, false);
        state.reduced = true;
        let mut rt = rune::Runtime::new(state, crate::view, (1280.0, 800.0), rune::Env::new(true, 2.0));
        rt.frame(0.0);
        let elements = rt.elements();
        let panel = elements.iter().find(|el| el.role == "group" && el.label.as_deref() == Some(LABEL)).unwrap();
        let [x, y, w, h] = panel.rect;
        let descendants = elements.iter().filter(|el| el.path.starts_with(&format!("{}/", panel.path)));
        let mut figures = 0;
        for el in descendants.filter(|el| el.role == "text" || el.role == "img") {
            let [left, top, width, height] = el.rect;
            assert!(!el.text_cut, "{:?} should fit", el.text);
            assert!(left >= x + 11.99 && top >= y + 11.99, "{}", el.path);
            assert!(left + width <= x + w - 11.99 && top + height <= y + h - 11.99, "{}", el.path);
            if el.key.as_deref() == Some("value") {
                assert!((left + width - (x + w - panel.inset[2])).abs() < 0.02, "{:?}", el.text);
                figures += 1;
            }
        }
        assert_eq!(figures, 12);
    }

    #[test]
    fn hud_refreshes_do_not_raise_idle_redraws() {
        let start = Instant::now();
        let mut capture = Capture::new(start);
        capture.idle(start, true);
        capture.hud_only = true;
        capture.drawn(start, Some(60.0), None);
        assert!(capture.refresh(start + Duration::from_millis(499)).is_none());
        let still = capture.refresh(start + REFRESH).unwrap();
        assert_eq!(still.idle_per_second, Some(0.0));
        capture.drawn(start + REFRESH, Some(60.0), None);
        capture.observe(&StreamEvent::Reconnecting { delay: REFRESH });
        capture.observe(&StreamEvent::Heartbeat);
        let busy_idle = capture.refresh(start + REFRESH * 2).unwrap();
        assert_eq!(busy_idle.idle_per_second, Some(2.0));
        assert_eq!(busy_idle.reconnects, 1);
        assert_eq!(busy_idle.sse_per_second, 0.0);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn proc_stat_skips_the_whole_command_and_reads_only_process_cpu() {
        assert_eq!(cpu_ticks("42 (name) with spaces) S 1 2 3 4 5 6 7 8 9 10 11 12 13 14"), Some(23));
        assert_eq!(cpu_ticks("42 (incomplete) S"), None);
    }
}
