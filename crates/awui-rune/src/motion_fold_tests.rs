//! Every transcript fold opens and shuts on the web's motion, frame by frame (`Collapse.tsx`'s
//! unfurl and shut, `motion.css`'s `--spring` and `.fold-chevron`), sampled through real presses on
//! the headless runtime at 120 Hz and compared with the web's curves at the same timestamps.
//!
//! The web (sampled from the built UI with the Web Animations API, `.todo` evidence
//! `20261216-fold-motion`): opening, the body's height runs `--spring` over 0.38 s (1.055 of it at
//! 45 %), the chevron turns on the same clock, and the contents drop 24 px into place from under the
//! head on it at full strength (a thought's line comes from its preview instead). Shutting, the height runs Collapse.tsx's keyframes (to nothing at 72 %,
//! `min(8, 5 %)` back up at 88 %, nothing) under `ease-out` over 0.26 s, the contents ride 10 px up on
//! `--ease-spring` over 0.22 s at full strength, and the chevron turns back on `--spring` over 0.38 s.

use crate::model::{Kind, Notice, Process, Step, ToolCall, Turn};

pub(crate) const FRAME: f64 = 1.0 / 120.0;

/// The web's open height at `t` seconds: `--spring` over `--dur-open`.
pub(crate) fn web_open(t: f64, h: f32) -> f32 {
    h * rune::Easing::Piecewise(&crate::theme::SPRING_STOPS).eval(((t / 0.38) as f32).clamp(0.0, 1.0))
}

/// The web's shut height at `t` seconds: the keyframes under CSS `ease-out` over 260 ms.
pub(crate) fn web_close(t: f64, h: f32) -> f32 {
    let p = rune::Easing::cubic(0.0, 0.0, 0.58, 1.0).eval(((t / 0.26) as f32).clamp(0.0, 1.0));
    let give = (h * 0.05).round().min(8.0);
    if p <= 0.72 {
        h * (1.0 - p / 0.72)
    } else if p <= 0.88 {
        give * (p - 0.72) / 0.16
    } else {
        give * (1.0 - (p - 0.88) / 0.12)
    }
}

/// The web chevron's turn at `t` seconds, as a share of its half turn (0 shut, 1 open).
pub(crate) fn web_chevron(t: f64, opening: bool) -> f32 {
    let k = rune::Easing::Piecewise(&crate::theme::SPRING_STOPS).eval(((t / 0.38) as f32).clamp(0.0, 1.0));
    if opening { k } else { 1.0 - k }
}

/// The web contents' ride while shutting (px, negative is up): `--ease-spring` over 220 ms.
pub(crate) fn web_ride(t: f64) -> f32 {
    -10.0 * rune::Easing::cubic(0.34, 1.4, 0.64, 1.0).eval(((t / 0.22) as f32).clamp(0.0, 1.0))
}

/// The web contents' drop while opening (px, negative is up): `--spring` over `--dur-open`.
pub(crate) fn web_drop(t: f64) -> f32 {
    -24.0 * (1.0 - web_open(t, 1.0))
}

pub(crate) fn turn() -> Turn {
    let mut call = ToolCall::new("t0", Kind::Read, "Read", "README.md");
    call.output = "one\ntwo\nthree\nfour\nfive\nsix\nseven\neight".into();
    let mut steps = vec![Step::Tool(call)];
    steps.push(Step::Thought {
        id: "th1".into(),
        text: "Looking at the layout first.\n\nThe fold opens onto this paragraph, and then a second one, long enough to wrap over a few lines of the column so the body has some height to it.\n\n- one\n- two\n- three".into(),
        took: Some("2s".into()),
        streaming: false,
    });
    steps.push(Step::Notice(Notice {
        id: "n1".into(), level: "info".into(), text: "MoA reference advice".into(), title: Some("MoA · glm (1/2)".into()),
        detail: Some("## Advice one\n\nUse `cache` for repeats.\n\nA second paragraph of advice.".into()), detail_markdown: true,
        chat_id: None, budget_bot: None, budget_room: None, bring_back: false, earlier: false,
        fallback: None,
    }));
    for i in 1..5 {
        steps.push(Step::Tool(ToolCall::new(&format!("t{i}"), Kind::Read, "Read", "README.md")));
    }
    Turn {
        id: "u1".into(), prompt: "go".into(), time: "9:40".into(), answer: "done".into(),
        process: Some(Process { id: "p1".into(), label: "Worked".into(), steps, live: false }),
        work_after: None, pages: Vec::new(), model_switch: None,
        files: Vec::new(), plan: None, running: false, answer_streaming: false, prompt_source: None, answer_error: None, ending: None,
        errors: Vec::new(), after: Vec::new(),
    }
}

pub(crate) fn runtime(reduced: bool) -> rune::Runtime<crate::State> {
    runtime_with(vec![turn()], reduced)
}

pub(crate) fn runtime_with(turns: Vec<Turn>, reduced: bool) -> rune::Runtime<crate::State> {
    let mut s = crate::State::new();
    s.ledger.merge(&mut s.turns_drawn, &turns);
    s.turns = turns;
    s.session = Some(crate::session::Session::recorded("http://127.0.0.1:1", "folds", serde_json::json!({
        "chatId": "folds", "harnessId": "fake", "status": "idle", "title": "folds",
        "items": [], "pending": [], "capabilities": {},
        "workspace": {"id": "ws", "path": "/workspace/demo", "name": "demo"}
    })));
    s.player.no_stream = true;
    s.reduced = reduced;
    // Tall enough that the chat never scrolls, so nothing but the fold moves.
    let mut rt = rune::Runtime::new(s, crate::view, (1280.0, 1600.0), rune::Env::new(true, 1.0));
    // The app's poll hook steps a pressed fold at each frame's clock; only that step runs here.
    rt.poll = Some(|s: &mut crate::State, t: f64, tx: &mut rune::Tx| crate::fold_give::tick(s, t, tx));
    if reduced {
        rt.set_system_reduced_motion(true);
    }
    rt.frame(0.0);
    for _ in 0..40 { rt.frame(FRAME); }
    rt
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Frame {
    /// The fold body's presented height.
    pub body: f32,
    /// The presented top of the row below the fold, less its top at rest before the press.
    pub below: f32,
    /// The chevron's turn as a share of its half turn (0 shut, 1 open).
    pub chev: f32,
    /// The body contents' presented top less the body's own top (the ride), when mounted.
    pub ride: Option<f32>,
    /// The body contents' presented opacity, when mounted.
    pub opacity: Option<f32>,
    /// The body contents' presented top-left corner, when mounted (a thought's gliding line).
    pub at: Option<[f32; 2]>,
    /// The fold's folded preview's presented left, vertical centre and opacity, when drawn (a thought's).
    pub preview: Option<[f32; 3]>,
}

fn top(rt: &rune::Runtime<crate::State>, key: &str) -> Option<f32> {
    rt.presented(key).map(|(r, _)| r[1])
}

/// Press `key`'s head by hand: the pointer goes down and up over it, and the next frame (t = 0) handles it.
pub(crate) fn press(rt: &mut rune::Runtime<crate::State>, key: &str) {
    rt.settle_all();
    rt.frame(FRAME);
    let (x, y) = rt.find(&format!("{key}-head")).unwrap_or_else(|| panic!("no head {key}"));
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
}

/// Press `key`'s head, then sample `frames` frames at 120 Hz: sample `i` is `i` frames after the frame that
/// handled the press, the browser's first frame after a click (its animations start there, at t = 0).
pub(crate) fn press_and_sample(rt: &mut rune::Runtime<crate::State>, key: &str, below: &str, chev_zero: f32, frames: usize) -> Vec<Frame> {
    let rest_below = top(rt, below).unwrap_or(0.0);
    press(rt, key);
    let unfurl = crate::fold_give::unfurl_key(key);
    (0..frames).map(|_| {
        rt.frame(FRAME);
        let body = rt.presented(&format!("{key}-body")).map_or(0.0, |(r, _)| r[3]);
        let body_top = top(rt, &format!("{key}-body")).unwrap_or(0.0);
        let rot = rt.presented_pose(&format!("{key}-chev")).map_or(0.0, |p| p.rotation());
        let contents = rt.presented(&unfurl);
        Frame {
            body,
            below: top(rt, below).unwrap_or(0.0) - rest_below,
            chev: (rot - chev_zero) / std::f32::consts::PI,
            ride: contents.map(|(r, _)| r[1] - body_top),
            opacity: contents.map(|(_, o)| o),
            at: contents.map(|(r, _)| [r[0], r[1]]),
            preview: rt.presented(&format!("{key}-summary")).map(|(r, o)| [r[0], r[1] + r[3] / 2.0, o]),
        }
    }).collect()
}

/// A table of `t | web | rune | error` for the heights, and the largest error.
pub(crate) fn table(name: &str, frames: &[Frame], web: impl Fn(f64) -> f32, pick: impl Fn(&Frame) -> f32) -> (String, f32) {
    let mut out = format!("{name}\n  t(ms)    web     rune    err\n");
    let mut worst = 0.0f32;
    for (i, f) in frames.iter().enumerate() {
        let t = i as f64 * FRAME;
        let (w, r) = (web(t), pick(f));
        worst = worst.max((w - r).abs());
        out += &format!("  {:6.1} {:7.2} {:7.2} {:6.2}\n", t * 1000.0, w, r, r - w);
    }
    out += &format!("  max |err| {worst:.2}\n");
    (out, worst)
}

/// The time of a curve's greatest value, in frames.
pub(crate) fn peak_at(values: &[f32]) -> usize {
    values.iter().enumerate().fold((0, f32::MIN), |(bi, bv), (i, v)| if *v > bv { (i, *v) } else { (bi, bv) }).0
}

#[test]
fn audit_print() {
    let mut rt = runtime(false);
    let mut report = String::new();
    // The process fold.
    let open = press_and_sample(&mut rt, "proc-p1", "ans-u1", 0.0, 60);
    let h = open.last().unwrap().body;
    report += &table("process open: body h", &open, |t| web_open(t, h), |f| f.body).0;
    report += &table("process open: chevron", &open, |t| web_chevron(t, true), |f| f.chev).0;
    report += &format!("process open: ride/opacity first frames {:?}\n", open.iter().take(12).map(|f| (f.ride, f.opacity)).collect::<Vec<_>>());
    for (key, below) in [("call-t0", "thought-th1"), ("thought-th1", "notice-n1"), ("notice-n1", "call-t1")] {
        let zero = 0.0;
        let open = press_and_sample(&mut rt, key, below, zero, 60);
        let h = open.last().unwrap().body;
        report += &table(&format!("{key} open: body h"), &open, |t| web_open(t, h), |f| f.body).0;
        report += &table(&format!("{key} open: below dy"), &open, |t| web_open(t, h), |f| f.below).0;
        report += &table(&format!("{key} open: chevron"), &open, |t| web_chevron(t, true), |f| f.chev).0;
        report += &format!("{key} open: ride/opacity {:?}\n", open.iter().take(12).map(|f| (f.ride, f.opacity)).collect::<Vec<_>>());
        let shut = press_and_sample(&mut rt, key, below, zero, 60);
        report += &table(&format!("{key} shut: body h"), &shut, |t| web_close(t, h), |f| f.body).0;
        report += &table(&format!("{key} shut: chevron"), &shut, |t| web_chevron(t, false), |f| f.chev).0;
        report += &format!("{key} shut: ride/opacity {:?}\n", shut.iter().take(40).map(|f| (f.ride, f.opacity)).collect::<Vec<_>>());
    }
    let shut = press_and_sample(&mut rt, "proc-p1", "ans-u1", 0.0, 60);
    report += &table("process shut: body h", &shut, |t| web_close(t, h), |f| f.body).0;
    report += &table("process shut: chevron", &shut, |t| web_chevron(t, false), |f| f.chev).0;
    if let Ok(path) = std::env::var("FOLD_AUDIT_OUT") {
        std::fs::write(path, &report).unwrap();
    } else {
        println!("{report}");
    }
}

/// Every key's presented (top, height) frame by frame after pressing `key`'s head, for the lockstep audit.
fn trace(rt: &mut rune::Runtime<crate::State>, key: &str, keys: &[&str], frames: usize) -> String {
    let mut out = format!("trace {key}: t | {}\n", keys.join(" | "));
    press(rt, key);
    for i in 0..frames {
        rt.frame(FRAME);
        out += &format!("  {:6.1}", i as f64 * FRAME * 1000.0);
        for k in keys {
            let (r, o) = rt.presented(k).unwrap_or(([0.0; 4], 0.0));
            out += &format!(" | {:7.2} {:7.2} {:4.2}", r[1], r[3], o);
        }
        out += "\n";
    }
    out
}

#[test]
fn audit_trace() {
    let mut rt = runtime(false);
    let mut report = String::new();
    let keys = ["proc-p1", "proc-p1-body", "ans-u1", "call-t0", "call-t0-body", "thought-th1", "thought-th1-body", "thought-th1-unfurl", "notice-n1"];
    report += &trace(&mut rt, "proc-p1", &keys, 50);
    report += &trace(&mut rt, "call-t0", &keys, 50);
    report += &trace(&mut rt, "call-t0", &keys, 50);
    report += &trace(&mut rt, "thought-th1", &keys, 50);
    report += &trace(&mut rt, "thought-th1", &keys, 50);
    report += &trace(&mut rt, "proc-p1", &keys, 50);
    if let Ok(path) = std::env::var("FOLD_TRACE_OUT") {
        std::fs::write(path, &report).unwrap();
    }
}

/// The frame after which `values` stay within half a point of their last.
fn settles_at(values: &[f32]) -> usize {
    let rest = *values.last().unwrap();
    values.iter().rposition(|v| (v - rest).abs() >= 0.5).map_or(0, |i| i + 1)
}

/// Rune's heights against the web's at every frame: within half a point, peaking and settling on the same frame give or take one.
fn assert_follows(name: &str, frames: &[Frame], web: impl Fn(f64) -> f32, pick: impl Fn(&Frame) -> f32) {
    let (report, worst) = table(name, frames, &web, &pick);
    assert!(worst <= 0.5, "{name} strays {worst:.2} pt from the web:\n{report}");
    let ours: Vec<f32> = frames.iter().map(&pick).collect();
    let theirs: Vec<f32> = (0..frames.len()).map(|i| web(i as f64 * FRAME)).collect();
    assert!(peak_at(&ours).abs_diff(peak_at(&theirs)) <= 1, "{name} peaks off the web's frame:\n{report}");
    assert!(settles_at(&ours).abs_diff(settles_at(&theirs)) <= 1, "{name} settles off the web's frame:\n{report}");
}

/// The fold families pressed open and shut, each against the web's unfurl, shut, chevron and ride. `below` is the row under it.
const FOLDS: [(&str, &str); 3] = [("call-t0", "thought-th1"), ("thought-th1", "notice-n1"), ("notice-n1", "call-t1")];

#[test]
fn every_pressed_fold_opens_on_the_web_spring() {
    let mut rt = runtime(false);
    let open = press_and_sample(&mut rt, "proc-p1", "ans-u1", 0.0, 60);
    let h = open.last().unwrap().body;
    assert!(h > 100.0, "the process fold opens: {h}");
    assert_follows("process open: body", &open, |t| web_open(t, h), |f| f.body);
    assert_follows("process open: answer below", &open, |t| web_open(t, h), |f| f.below);
    assert_follows("process open: chevron", &open, |t| web_chevron(t, true), |f| f.chev);
    for (key, below) in FOLDS {
        let open = press_and_sample(&mut rt, key, below, 0.0, 60);
        let h = open.last().unwrap().body;
        assert!(h > 20.0, "{key} opens: {h}");
        assert_follows(&format!("{key} open: body"), &open, |t| web_open(t, h), |f| f.body);
        assert_follows(&format!("{key} open: row below"), &open, |t| web_open(t, h), |f| f.below);
        assert_follows(&format!("{key} open: chevron"), &open, |t| web_chevron(t, true), |f| f.chev);
        // Full strength throughout; the contents drop from under the head (a thought's come from its preview).
        assert!(open.iter().all(|f| f.opacity.is_none_or(|o| (o - 1.0).abs() < 1e-3)), "{key}'s contents never fade in: {open:?}");
        if key != "thought-th1" {
            assert_follows(&format!("{key} open: contents"), &open, web_drop, |f| f.ride.unwrap_or(0.0));
        }
        press_and_sample(&mut rt, key, below, 0.0, 60);
    }
}

#[test]
fn every_pressed_fold_shuts_on_the_web_keyframes() {
    let mut rt = runtime(false);
    press_and_sample(&mut rt, "proc-p1", "ans-u1", 0.0, 60);
    for (key, below) in FOLDS {
        let h = press_and_sample(&mut rt, key, below, 0.0, 60).last().unwrap().body;
        let shut = press_and_sample(&mut rt, key, below, 0.0, 60);
        assert_follows(&format!("{key} shut: body"), &shut, |t| web_close(t, h), |f| f.body);
        assert_follows(&format!("{key} shut: row below"), &shut, |t| web_close(t, h) - h, |f| f.below);
        assert_follows(&format!("{key} shut: chevron"), &shut, |t| web_chevron(t, false), |f| f.chev);
        // The give: past the floor and back, as far as the web's (5 %, at most 8 px).
        let floor = shut.windows(2).position(|w| w[1].body > w[0].body).expect("it turns off the floor");
        let give = shut[floor..].iter().map(|f| f.body).fold(0.0, f32::max);
        assert!((give - (h * 0.05).round().min(8.0)).abs() < 0.6, "{key} gives back up by the web's share: {give}");
        // Full strength while it goes; the contents ride 10 px up on --ease-spring unless a thought's line is furling back.
        assert!(shut.iter().all(|f| f.opacity.is_none_or(|o| (o - 1.0).abs() < 1e-3)), "{key}'s contents never fade out: {shut:?}");
        // And they leave in the frame the web's unmount at 330 ms falls before, not after an exit fade.
        assert!(shut.iter().position(|f| f.opacity.is_none()) == Some(40), "{key} unmounts its contents at 330 ms: {shut:?}");
        if key != "thought-th1" {
            let ridden: Vec<Frame> = shut.iter().copied().take_while(|f| f.ride.is_some()).collect();
            assert!(ridden.len() >= 26, "{key} stays mounted until the web's 330 ms: {} frames", ridden.len());
            let worst = ridden.iter().enumerate().map(|(i, f)| (f.ride.unwrap() - web_ride(i as f64 * FRAME)).abs()).fold(0.0, f32::max);
            assert!(worst <= 0.5, "{key}'s ride strays {worst:.2} pt from the web's: {ridden:?}");
        }
    }
    let shut = press_and_sample(&mut rt, "proc-p1", "ans-u1", 0.0, 60);
    let h = shut[0].body;
    assert_follows("process shut: body", &shut, |t| web_close(t, h), |f| f.body);
    assert_follows("process shut: chevron", &shut, |t| web_chevron(t, false), |f| f.chev);
}

/// A thought's folded line expands into its body and furls back (`Collapse.tsx`'s `from` and `anchor`): the body's first
/// line starts on the preview's words, rides `--spring` home, and runs back up to them on the shut's clock.
#[test]
fn a_thought_line_glides_between_its_preview_and_its_body() {
    let mut rt = runtime(false);
    press_and_sample(&mut rt, "proc-p1", "ans-u1", 0.0, 60);
    let shut_preview = rt.presented("thought-th1-summary").map(|(r, _)| [r[0], r[1] + r[3] / 2.0]).expect("a folded thought shows its preview");
    let open = press_and_sample(&mut rt, "thought-th1", "notice-n1", 0.0, 60);
    let rest = open.last().unwrap().at.unwrap();
    let start = open[0].at.unwrap();
    let travel = [start[0] - rest[0], start[1] - rest[1]];
    // It starts on the preview: its words' column (the scroll's 34 px) on the preview's left, its first line's centre on the preview's.
    let lh = 21.06;
    assert!((start[0] + 34.0 - shut_preview[0]).abs() < 1.0, "the line starts at the preview's left: {start:?} against {shut_preview:?}");
    assert!((start[1] + lh / 2.0 - shut_preview[1]).abs() < 1.0, "the line starts on the preview's centre: {start:?} against {shut_preview:?}");
    assert!(travel[0] > 20.0 && travel[1] < -10.0, "the preview sits right of and above the body's first line: {travel:?}");
    let spring = |t: f64| 1.0 - rune::Easing::Piecewise(&crate::theme::SPRING_STOPS).eval(((t / 0.38) as f32).clamp(0.0, 1.0));
    for axis in 0..2 {
        assert_follows(&format!("thought open: line {axis}"), &open, |t| travel[axis] * spring(t), |f| f.at.unwrap()[axis] - rest[axis]);
    }
    // The preview hides while the line stands for it.
    assert!(open.iter().all(|f| f.preview.is_none_or(|p| p[2] < 1e-3)), "the preview hides while open: {open:?}");
    let shut = press_and_sample(&mut rt, "thought-th1", "notice-n1", 0.0, 60);
    let furl = |t: f64| (rune::Easing::cubic(0.0, 0.0, 0.58, 1.0).eval(((t / 0.26) as f32).clamp(0.0, 1.0)) / 0.72).min(1.0);
    // The body leaves at the web's 330 ms: hidden behind the line through the 325 ms frame, the preview shows from the 333 ms one.
    let mounted: Vec<Frame> = shut.iter().copied().take_while(|f| f.at.is_some() && f.preview.is_some_and(|p| p[2] < 1e-3)).collect();
    assert_eq!(mounted.len(), 40, "the line stands for the preview until the body leaves at 330 ms: {shut:?}");
    assert!(shut[40..].iter().all(|f| f.preview.is_some_and(|p| p[2] > 0.999)), "and the preview shows from then on: {shut:?}");
    for axis in 0..2 {
        let worst = mounted.iter().enumerate().map(|(i, f)| (f.at.unwrap()[axis] - rest[axis] - travel[axis] * furl(i as f64 * FRAME)).abs()).fold(0.0, f32::max);
        assert!(worst <= 0.5, "the line furls back on the web's clock (axis {axis}, {worst:.2} pt off): {mounted:?}");
    }
    // Shown again as the body leaves, in the same place it was.
    let after = shut.last().unwrap().preview.expect("the preview is back");
    assert!(after[2] > 0.999 && (after[0] - shut_preview[0]).abs() < 0.5 && (after[1] - shut_preview[1]).abs() < 0.5, "the preview is back where it was: {after:?}");
}

/// A fill's soft edge: 26 px deep as an opening starts, gone as it lands (CSS `ease-out` over 380 ms); 26 px again as a shut ends (`ease-in` over 208 ms).
#[test]
fn a_filling_edge_runs_the_web_fade() {
    use crate::fold_give::fill_at;
    assert!((fill_at(0.0, true) - 26.0).abs() < 1e-3 && fill_at(0.38, true).abs() < 1e-3);
    assert!(fill_at(0.0, false).abs() < 1e-3 && (fill_at(0.208, false) - 26.0).abs() < 1e-3);
    // CSS ease-out at half its clock is 0.685 of the way; ease-in 0.315.
    assert!((fill_at(0.19, true) - 26.0 * (1.0 - 0.6846)).abs() < 0.05, "{}", fill_at(0.19, true));
    assert!((fill_at(0.104, false) - 26.0 * 0.3154).abs() < 0.05, "{}", fill_at(0.104, false));
}

/// Reduced motion: every fold lands on its layout at once, with no drive, overshoot, give, ride or turn.
#[test]
fn reduced_motion_lands_every_fold_at_once() {
    let mut rt = runtime(true);
    let open = press_and_sample(&mut rt, "proc-p1", "ans-u1", 0.0, 30);
    let h = open.last().unwrap().body;
    assert!(h > 100.0 && open.iter().all(|f| (f.body - h).abs() < 0.5), "the process fold opens in one frame: {open:?}");
    assert!(open.iter().all(|f| (f.chev - 1.0).abs() < 1e-3), "its chevron turns at once: {open:?}");
    assert!(rt.state.gives.phase("proc-p1").is_none() && !rt.state.gives.active(), "nothing is driven");
    for (key, below) in FOLDS {
        let open = press_and_sample(&mut rt, key, below, 0.0, 30);
        let h = open.last().unwrap().body;
        assert!(open.iter().all(|f| (f.body - h).abs() < 0.5), "{key} opens in one frame: {open:?}");
        let shut = press_and_sample(&mut rt, key, below, 0.0, 30);
        assert!(shut.iter().all(|f| f.body < 0.5), "{key} shuts in one frame: {shut:?}");
        assert!(shut.iter().all(|f| f.ride.is_none_or(|y| y.abs() < 0.01)), "{key} never rides: {shut:?}");
    }
}

/// Every fold kind's frames as JSON (`FOLD_JSON_OUT`), for the evidence tables beside the web's sampled frames; asserts nothing.
#[test]
fn audit_json() {
    let Ok(path) = std::env::var("FOLD_JSON_OUT") else { return };
    let frames = |frames: Vec<Frame>| -> serde_json::Value {
        frames.iter().enumerate().map(|(i, f)| serde_json::json!({
            "t": i as f64 * FRAME * 1000.0, "h": f.body, "below": f.below, "chev": f.chev * 180.0,
            "ride": f.ride, "opacity": f.opacity, "at": f.at, "preview": f.preview,
        })).collect()
    };
    let mut out = serde_json::Map::new();
    for reduced in [false, true] {
        let tag = if reduced { "-reduced" } else { "" };
        let mut rt = runtime(reduced);
        out.insert(format!("process-open{tag}"), frames(press_and_sample(&mut rt, "proc-p1", "ans-u1", 0.0, 61)));
        for (key, below) in FOLDS {
            let kind = key.split('-').next().unwrap_or(key);
            out.insert(format!("{kind}-open{tag}"), frames(press_and_sample(&mut rt, key, below, 0.0, 61)));
            out.insert(format!("{kind}-close{tag}"), frames(press_and_sample(&mut rt, key, below, 0.0, 61)));
        }
        out.insert(format!("process-close{tag}"), frames(press_and_sample(&mut rt, "proc-p1", "ans-u1", 0.0, 61)));
    }
    std::fs::write(path, serde_json::to_string_pretty(&serde_json::Value::Object(out)).unwrap()).unwrap();
}

/// A turn whose agent wrote back between calls draws in stretches (`SegmentedWork`), each its own card in a growth stack: a
/// call opening inside the first stretch moves the card's bottom, and so the reply under it, on the call's own edge, never
/// on the stack's growth spring behind it (which clipped the stretch's last rows mid-flight).
#[test]
fn a_call_in_a_stretch_moves_the_reply_under_it_in_step() {
    let mut turn = turn();
    if let Some(process) = &mut turn.process {
        process.steps.truncate(2);
        process.steps.push(Step::Reply { id: "r1".into(), text: "Between the calls.".into(), streaming: false });
        process.steps.push(Step::Tool(ToolCall::new("t9", Kind::Read, "Read", "README.md")));
    }
    // One call in the stretch: its card has no head, and its rows stand open (`is-single`).
    let mut rt = runtime_with(vec![turn], false);
    let open = press_and_sample(&mut rt, "call-t0", "interim-r1", 0.0, 60);
    let h = open.last().unwrap().body;
    assert!(h > 20.0, "the call opens: {h}");
    assert_follows("stretch call open: reply below", &open, |t| web_open(t, h), |f| f.below);
    let shut = press_and_sample(&mut rt, "call-t0", "interim-r1", 0.0, 60);
    assert_follows("stretch call shut: reply below", &shut, |t| web_close(t, h) - h, |f| f.below);
}

/// A thought's body is one column the whole way: its contents never change parent as a press starts or ends its glide, so no
/// second copy stays behind on an exit fade while the line moves (Rune's reparented column is a new one).
#[test]
fn a_thought_glide_never_leaves_a_ghost_of_its_body() {
    let mut rt = runtime(false);
    press_and_sample(&mut rt, "proc-p1", "ans-u1", 0.0, 60);
    let copies = |rt: &rune::Runtime<crate::State>| rt.elements().into_iter().filter(|e| e.key.as_deref() == Some("thought-th1-unfurl")).count();
    for _ in 0..2 {
        press(&mut rt, "thought-th1");
        for i in 0..60 {
            rt.frame(FRAME);
            assert!(copies(&rt) <= 1, "frame {i}: {} copies of the thought's body", copies(&rt));
        }
    }
}

/// A request row inside a run (`Conversation.tsx` `RequestRow`, a `DisclosureRow` like a call's) unfurls and shuts on the
/// same driven fold as a call: body, the row below and the chevron on the web's spring, shut keyframes and ride.
#[test]
fn a_request_row_folds_as_a_call_does() {
    let mut t = turn();
    let detail = "Run `rm -rf build`?\n\nThe command clears the build folder before a fresh build.\nline three\nline four\nline five".to_string();
    if let Some(p) = t.process.as_mut() {
        p.steps.insert(0, Step::Settled {
            id: "q1".into(), text: "Run rm".into(), kind_word: "Approval".into(), title: "Run rm -rf build".into(),
            outcome: "Approved".into(), detail, approved: true,
        });
    }
    let mut rt = runtime_with(vec![t], false);
    press_and_sample(&mut rt, "proc-p1", "ans-u1", 0.0, 60);
    let open = press_and_sample(&mut rt, "request-q1", "call-t0", 0.0, 60);
    let h = open.last().unwrap().body;
    // The tables go to the captured output, for the evidence run (`--nocapture`).
    println!("{}", table("request open: body", &open, |t| web_open(t, h), |f| f.body).0);
    println!("{}", table("request open: chevron", &open, |t| web_chevron(t, true), |f| f.chev).0);
    assert!(h > 20.0, "the request opens: {h}");
    assert_follows("request open: body", &open, |t| web_open(t, h), |f| f.body);
    assert_follows("request open: row below", &open, |t| web_open(t, h), |f| f.below);
    assert_follows("request open: chevron", &open, |t| web_chevron(t, true), |f| f.chev);
    let shut = press_and_sample(&mut rt, "request-q1", "call-t0", 0.0, 60);
    println!("{}", table("request shut: body", &shut, |t| web_close(t, h), |f| f.body).0);
    assert_follows("request shut: body", &shut, |t| web_close(t, h), |f| f.body);
    assert_follows("request shut: row below", &shut, |t| web_close(t, h) - h, |f| f.below);
    assert_follows("request shut: chevron", &shut, |t| web_chevron(t, false), |f| f.chev);
    let ridden: Vec<Frame> = shut.iter().copied().take_while(|f| f.ride.is_some()).collect();
    let worst = ridden.iter().enumerate().map(|(i, f)| (f.ride.unwrap() - web_ride(i as f64 * FRAME)).abs()).fold(0.0, f32::max);
    assert!(ridden.len() >= 26 && worst <= 0.5, "the request's contents ride as the web's: {worst:.2} over {} frames", ridden.len());
}
