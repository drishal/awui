//! The composer's context ring sweeps to a new share on the web's clock (`composer.css`'s `.context-ring .context-arc`:
//! `stroke-dasharray` and `stroke-dashoffset` over `--dur-spring` on `--spring`), frame by frame.
//!
//! Rune draws the arc as one stroked path, which has no sweep of its own to animate, so the share it draws is driven
//! here: the poll hook reads the chat's context figure each frame, and a new one starts a 0.38 s `--spring` from wherever
//! the arc stands (a CSS transition interrupted mid-way starts from its current value too). The first figure a window
//! sees, like the web's first paint, lands at once; reduced motion lands every one at once.

use rune::{Easing, Tx};

use crate::State;
use crate::theme;

/// `--dur-spring`.
pub(crate) const DUR: f64 = 0.38;

/// Where the arc is, and where it is going.
#[derive(Default)]
pub(crate) struct Sweep {
    /// The share drawn this frame; None until the first figure lands.
    shown: Option<f32>,
    from: f32,
    to: f32,
    start: Option<f64>,
    /// Its owner: the web's Composer is keyed by chat, so switching chats never animates the ring.
    chat: Option<String>,
    /// The last effective preference, so enabling reduced motion also snaps an active sweep.
    reduced: bool,
}

impl Sweep {
    /// The share to draw: the driven one, or the figure itself before any has been seen.
    pub(crate) fn shown(&self, target: f32) -> f32 {
        self.shown.unwrap_or(target)
    }
}

/// The chat's context share as the composer's ring would draw it at rest.
fn target(s: &State) -> Option<f32> {
    crate::context_details::data(s).and_then(|data| data.share()).map(|share| share.clamp(0.0, 1.0))
}

/// Replace the active chat's figure and establish a new first paint for the ring.
pub(crate) fn reset(s: &mut State, data: Option<crate::context_details::ContextData>) {
    s.context_data = data;
    s.context_sweep = Sweep::default();
}

#[cfg(test)]
fn chat_session(native: &str, percent: f64) -> crate::session::Session {
    crate::session::Session::recorded("http://127.0.0.1:1", native, serde_json::json!({
        "chatId": native, "sessionId": native, "harnessId": "fake", "title": native, "status": "idle",
        "workspace": {"id": "ws", "name": "local", "path": "/tmp/demo"}, "config": {}, "capabilities": {}, "items": [], "pending": [],
        "context": {"window": 100000, "tokens": percent * 1000.0, "percent": percent},
    }))
}

/// The poll hook's step: a new figure starts a sweep, a running one takes the frame's time.
pub(crate) fn tick(s: &mut State, clock: f64, tx: &mut Tx) -> bool {
    let Some(to) = target(s) else {
        s.context_sweep = Sweep::default();
        return false;
    };
    let reduced = s.reduced_motion();
    let sweep = &mut s.context_sweep;
    let Some(shown) = sweep.shown else {
        *sweep = Sweep { shown: Some(to), from: to, to, start: None, chat: s.session.as_ref().map(|session| session.chat_id.clone()), reduced };
        return false;
    };
    let chat = s.session.as_ref().map(|session| session.chat_id.clone());
    if reduced || chat != sweep.chat || reduced != sweep.reduced {
        let moved = shown != to || reduced != sweep.reduced;
        *sweep = Sweep { shown: Some(to), from: to, to, start: None, chat, reduced };
        return moved;
    }
    if to != sweep.to {
        sweep.from = shown;
        sweep.to = to;
        sweep.start = Some(clock);
    }
    let Some(start) = sweep.start else { return false };
    let at = (clock - start).max(0.0);
    let p = Easing::Piecewise(&theme::SPRING_STOPS).eval(((at / DUR) as f32).clamp(0.0, 1.0));
    sweep.shown = Some(sweep.from + (sweep.to - sweep.from) * p);
    if at >= DUR {
        sweep.shown = Some(sweep.to);
        sweep.start = None;
    } else {
        tx.wake_at(clock);
    }
    true
}

#[cfg(test)]
mod tests {
    use rune::{Cx, El, Runtime, el};
    use serde_json::json;

    use crate::State;
    use crate::motion_presence_tests::{FRAME, spring};

    fn figure(percent: f64) -> crate::context_details::ContextData {
        crate::context_details::ContextData::from_value(&json!({"status": "idle", "context": {"window": 100000, "tokens": percent * 1000.0, "percent": percent}}), "", 0.0)
    }

    fn blank(_: &State, _: &mut Cx<State>) -> El {
        el()
    }

    fn runtime(reduced: bool) -> Runtime<State> {
        let mut s = State::new();
        s.reduced = reduced;
        s.session = Some(super::chat_session("fake:a", 20.0));
        s.context_data = Some(figure(20.0));
        let mut rt = Runtime::new(s, blank, (200.0, 100.0), rune::Env::new(true, 1.0));
        rt.poll = Some(|s: &mut State, t: f64, tx: &mut rune::Tx| super::tick(s, t, tx));
        rt.settle_all();
        rt.frame(FRAME);
        rt
    }

    /// The ring against the web's `.context-arc` transition: 20 % to 70 % on `--spring` over 0.38 s, and a figure that
    /// changes mid-sweep sets off again from where the arc stands.
    #[test]
    fn the_context_ring_sweeps_as_the_web_frame_by_frame() {
        let mut rt = runtime(false);
        assert_eq!(rt.state.context_sweep.shown(0.0), 0.2, "the first figure lands at once");
        rt.state.context_data = Some(figure(70.0));
        let mut report = String::from("t ms | web share | rune share | diff\n");
        let mut worst = 0.0f32;
        for i in 0..60 {
            rt.frame(FRAME);
            let got = rt.state.context_sweep.shown(0.0);
            // The figure lands on this frame's clock, so the sweep's first step is at nought.
            let t = i as f64 * FRAME;
            let web = 0.2 + 0.5 * spring(t);
            worst = worst.max((got - web).abs());
            report.push_str(&format!("{:5.1} | {web:.4} | {got:.4} | {:+.4}\n", t * 1000.0, got - web));
        }
        println!("context ring 20% -> 70%\n{report}");
        assert!(worst <= 0.001, "the ring's share is {worst} off the web's spring\n{report}");
        assert_eq!(rt.state.context_sweep.shown(0.0), 0.7, "the ring lands on the figure");
        // Interrupted mid-way, it turns back from where it stands.
        rt.state.context_data = Some(figure(30.0));
        for _ in 0..12 {
            rt.frame(FRAME);
        }
        let mid = rt.state.context_sweep.shown(0.0);
        rt.state.context_data = Some(figure(90.0));
        rt.frame(FRAME);
        assert!((rt.state.context_sweep.shown(0.0) - mid).abs() < 1e-4, "a new figure starts from where the arc stands");
    }

    #[test]
    fn reduced_motion_lands_the_context_ring_at_once() {
        let mut rt = runtime(true);
        rt.state.context_data = Some(figure(70.0));
        rt.frame(FRAME);
        assert_eq!(rt.state.context_sweep.shown(0.0), 0.7);
    }

    #[test]
    fn os_reduced_motion_alone_lands_the_ring_at_once() {
        let mut rt = crate::motion_presence_tests::runtime(false);
        rt.set_system_reduced_motion(true);
        super::tick(&mut rt.state, 1.0, &mut rune::Tx::default());
        assert!(rt.state.context_sweep.start.is_none(), "the OS flag retires a pending sweep");
        rt.state.context_data = Some(figure(70.0));
        if let Some(session) = rt.state.session.as_mut() {
            session.value["context"] = json!({"window": 100000, "tokens": 70000.0, "percent": 70.0});
        }
        rt.frame(FRAME);
        assert_eq!(rt.state.context_sweep.shown(0.0), 0.7);
    }

    #[test]
    fn switching_chats_lands_the_ring_at_the_new_chat_share() {
        let mut s = State::new();
        for native in ["fake:a", "fake:b"] {
            let mut session = crate::motion_presence_tests::fixture(native);
            let percent = if native == "fake:a" { 20.0 } else { 70.0 };
            session.value["context"] = json!({"window": 100000, "tokens": percent * 1000.0, "percent": percent});
            s.adopt_native_session(session);
        }
        s.activate_tab(1);
        assert_eq!(s.session.as_ref().map(|session| session.chat_id.as_str()), Some("fake:b"));
        let mut tx = rune::Tx::default();
        super::tick(&mut s, FRAME, &mut tx);
        assert_eq!(s.context_sweep.shown(0.0), 0.7, "a new chat's own share establishes a new first paint");
    }
}
