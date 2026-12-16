//! A pressed tool card bounces as the web's does (`fold_give`): opening runs past its body and
//! settles back, shutting gives back up off the floor and lands, and reduced motion does neither.

use crate::model::{Kind, Process, Step, ToolCall, Turn};

fn runtime(reduced: bool) -> rune::Runtime<crate::State> {
    let mut call = ToolCall::new("t0", Kind::Read, "Read", "README.md");
    call.output = "one\ntwo\nthree\nfour\nfive\nsix\nseven\neight".into();
    let mut steps: Vec<_> = (0..6).map(|i| Step::Tool(ToolCall::new(&format!("t{i}"), Kind::Read, "Read", "README.md"))).collect();
    steps[0] = Step::Tool(call);
    let turn = Turn {
        id: "u1".into(), prompt: "go".into(), time: "9:40".into(), answer: "done".into(),
        process: Some(Process { id: "p1".into(), label: "Worked".into(), steps, live: false }),
        work_after: None, model_switch: None,
        files: Vec::new(), plan: None, running: false, answer_streaming: false, prompt_source: None, answer_error: None, ending: None,
        errors: Vec::new(), after: Vec::new(),
    };
    let turns = vec![turn];
    let mut s = crate::State::new();
    s.ledger.merge(&mut s.turns_drawn, &turns);
    s.turns = turns;
    s.session = Some(crate::session::Session::recorded("http://127.0.0.1:1", "give", serde_json::json!({
        "chatId": "give", "harnessId": "fake", "status": "idle", "title": "give",
        "items": [], "pending": [], "capabilities": {},
        "workspace": {"id": "ws", "path": "/workspace/demo", "name": "demo"}
    })));
    s.player.no_stream = true;
    s.reduced = reduced;
    // Tall enough that the chat never scrolls: opening a call in a chat pinned to its end follows
    // the end, which would slide the head under the sticky prompt bar between presses.
    let mut rt = rune::Runtime::new(s, crate::view, (1280.0, 1400.0), rune::Env::new(true, 1.0));
    rt.frame(0.0);
    for _ in 0..30 { rt.frame(1.0 / 120.0); }
    rt
}

fn height(rt: &rune::Runtime<crate::State>, key: &str) -> f32 {
    rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key)).map(|e| e.rect[3]).unwrap_or(-1.0)
}

/// Half a second of frames at 120 Hz, each after the poll hook's step (the app's `poll` runs it).
fn sample(rt: &mut rune::Runtime<crate::State>, key: &str) -> Vec<f32> {
    (0..60).map(|_| {
        rt.update_if(|s, tx| crate::fold_give::tick(s, tx.clock(), tx));
        rt.frame(1.0 / 120.0);
        height(rt, key)
    }).collect()
}

fn peak(heights: &[f32]) -> f32 {
    heights.iter().copied().fold(f32::MIN, f32::max)
}

#[test]
fn a_pressed_card_runs_past_its_body_and_settles_back() {
    let mut rt = runtime(false);
    let closed = height(&rt, "proc-p1");
    rt.click("proc-p1-head");
    let open = sample(&mut rt, "proc-p1");
    let rest = *open.last().unwrap();
    let grown = rest - closed;
    assert!(grown > 100.0, "the card opens: {closed} -> {rest}");
    // The web's `--spring` runs 5.5 % past the body; Rune's peak sits between 4 % and 6 %.
    let over = (peak(&open) - rest) / grown;
    assert!((0.03..0.07).contains(&over), "the edge runs past the body by the web's share: {over:.3} ({open:?})");
    let at = open.iter().position(|h| *h == peak(&open)).unwrap();
    assert!((10..30).contains(&at), "the peak lands around the web's 45 % of 0.38 s: frame {at}");
    assert!(open[48..].iter().all(|h| (h - rest).abs() < 0.5), "settled inside 0.4 s: {open:?}");
}

#[test]
fn a_pressed_call_bounces_open_and_shut() {
    let mut rt = runtime(false);
    rt.click("proc-p1-head");
    sample(&mut rt, "proc-p1");
    let closed = height(&rt, "call-t0");
    rt.click("call-t0-head");
    let open = sample(&mut rt, "call-t0");
    let rest = *open.last().unwrap();
    assert!(peak(&open) > rest + 2.0, "the call runs past its body: peak {} over {rest}", peak(&open));
    assert!(open[48..].iter().all(|h| (h - rest).abs() < 0.5), "and settles: {open:?}");
    rt.click("call-t0-head");
    assert!(!rt.state.open.contains("call-t0"), "the press shuts the call");
    let shut = sample(&mut rt, "call-t0");
    let floor = shut.iter().position(|h| (h - closed).abs() < 0.5).expect("it reaches the floor");
    let give = peak(&shut[floor..]) - closed;
    assert!((1.5..=10.0).contains(&give), "it gives back up off the floor, at most the web's 8 px: {give} ({shut:?})");
    assert!(shut[48..].iter().all(|h| (h - closed).abs() < 0.5), "and lands shut: {shut:?}");
}

#[test]
fn reduced_motion_never_gives() {
    let mut rt = runtime(true);
    rt.click("proc-p1-head");
    let open = sample(&mut rt, "proc-p1");
    let rest = *open.last().unwrap();
    assert!(peak(&open) <= rest + 0.5, "no overshoot under reduced motion: {open:?}");
    assert!(rt.state.gives.phase("proc-p1").is_none());
}
