//! A run's rows that arrive while the chat is on screen slide in on the web's keyframes, frame by frame
//! (`motion.css`'s `.tool-row.is-arriving` `row-in`, `.process-step` / `.notice-row` `slide-in`, `.answer.is-arriving`
//! `turn-in`; which rows count as arriving is `arrivals.ts`'s rule), sampled on the headless runtime at 120 Hz.

use crate::model::{Kind, Notice, Step, ToolCall, Turn};
use crate::motion_fold_tests::{FRAME, runtime_with, turn};

fn settle_call(rt: &mut rune::Runtime<crate::State>, status: crate::model::Status) {
    rt.update(move |st: &mut crate::State, tx: &mut rune::Tx| {
        tx.instant();
        if let Some(Step::Tool(c)) = st.turns[0].process.as_mut().and_then(|p| p.steps.last_mut()) {
            c.status = status;
        }
        st.ledger.merge(&mut st.turns_drawn, &st.turns);
    });
}

fn sample_settle(rt: &mut rune::Runtime<crate::State>, frames: u64, reduced: bool) {
    let spring = rune::Easing::cubic(0.34, 1.4, 0.64, 1.0);
    for i in 0..frames {
        rt.frame(if i == 0 { 0.0 } else { FRAME });
        let (scale, opacity) = lead_of(rt, "call-t9").expect("the settled call draws its glyph");
        let e = if reduced { 1.0 } else { spring.eval(((i as f64 * FRAME / 0.32) as f32).clamp(0.0, 1.0)) };
        assert!((scale - (0.4 + 0.6 * e)).abs() < 0.01, "reduced {reduced}, frame {i}: scale {scale:.4} vs the web's {:.4}", 0.4 + 0.6 * e);
        assert!((opacity - e.min(1.0)).abs() < 0.01, "reduced {reduced}, frame {i}: opacity {opacity:.4} vs the web's {:.4}", e.min(1.0));
        assert!(!rt.state.is_open("call-t9"), "a big raw result stays shut");
    }
    assert!(!rt.state.gives.arrivals.active(), "the one-shot glyph leaves no idle layout clock");
}

#[test]
fn settle_pop_can_be_captured_at_the_same_moments_as_the_web() {
    let Ok(dir) = std::env::var("MOTION6_DIR") else { return };
    let mut rt = runtime(false);
    let mut call = ToolCall::new("t9", Kind::Read, "Read", "src/main.rs");
    call.status = crate::model::Status::Running;
    call.output = (0..40).map(|n| format!("build step {n} done")).collect::<Vec<_>>().join("\n");
    arrive(&mut rt, vec![Step::Tool(call)], "call-t9", 40);
    let Some(gpu) = rune::Gpu::try_new(rune::wgpu::Instance::default(), None).ok() else { panic!("no GPU for capture") };
    let mut renderer = rune::render::Renderer::new(&gpu.device, rune::render::OFFSCREEN_FORMAT);
    let target = rune::render::Offscreen::new(&gpu.device, 1280, 1600);
    for light in [false, true] {
        rt.state.theme = if light { crate::theme::Theme::light() } else { crate::theme::Theme::dark() };
        let tag = if light { "light" } else { "dark" };
        renderer.render_runtime_to_offscreen(&gpu.device, &gpu.queue, &target, &mut rt);
        rune::render::write_png(std::path::Path::new(&format!("{dir}/rune-{tag}-00-running.png")), 1280, 1600, &target.read(&gpu.device)).unwrap();
    }
    settle_call(&mut rt, crate::model::Status::Done);
    let times = [0.0, 0.025, 0.054, 0.092, 0.135, 0.188, 0.320, 0.400];
    let mut last = 0.0;
    let mut report = Vec::new();
    for (i, at) in times.into_iter().enumerate() {
        rt.frame(at - last);
        last = at;
        for light in [false, true] {
            rt.state.theme = if light { crate::theme::Theme::light() } else { crate::theme::Theme::dark() };
            let tag = if light { "light" } else { "dark" };
            renderer.render_runtime_to_offscreen(&gpu.device, &gpu.queue, &target, &mut rt);
            rune::render::write_png(std::path::Path::new(&format!("{dir}/rune-{tag}-{:02}-{:03}ms.png", i + 1, (at * 1000.0) as u32)), 1280, 1600, &target.read(&gpu.device)).unwrap();
        }
        let (scale, opacity) = lead_of(&rt, "call-t9").expect("the settled call draws its glyph");
        let (row, _) = rt.presented("call-t9").unwrap();
        report.push(serde_json::json!({ "at": at * 1000.0, "scale": scale, "opacity": opacity, "row": row }));
    }
    std::fs::write(format!("{dir}/rune-samples.json"), serde_json::to_string_pretty(&report).unwrap()).unwrap();
}

/// The web's `--ease-out`, cubic-bezier(0.16, 1, 0.3, 1).
fn ease_out(x: f64) -> f32 {
    rune::Easing::cubic(0.16, 1.0, 0.3, 1.0).eval((x as f32).clamp(0.0, 1.0))
}

fn live_turn() -> Turn {
    let mut t = turn();
    t.running = true;
    t.answer.clear();
    if let Some(p) = &mut t.process {
        p.live = true;
    }
    t
}

fn runtime(reduced: bool) -> rune::Runtime<crate::State> {
    let mut rt = crate::fold_give::stepped(runtime_with(vec![live_turn()], reduced));
    rt.frame(FRAME);
    rt.settle_all();
    rt.frame(FRAME);
    rt
}

/// Push `steps` into the live run as the server would, then sample `key`'s presented top (less its top once landed) and
/// opacity for `frames` frames; sample 0 is the frame that brought the rows.
fn arrive(rt: &mut rune::Runtime<crate::State>, steps: Vec<Step>, key: &str, frames: usize) -> Vec<(f32, f32)> {
    // As a snapshot from the server lands: the turn's row is a new revision, and the next frame commits it as the poll's
    // commits land (nothing in the window's input asked for it, so it applies as an instant one).
    rt.update(move |st: &mut crate::State, tx: &mut rune::Tx| {
        tx.instant();
        if let Some(p) = st.turns[0].process.as_mut() {
            p.steps.extend(steps);
        }
        st.ledger.merge(&mut st.turns_drawn, &st.turns);
    });
    let mut out: Vec<(f32, f32)> = (0..frames)
        .map(|i| {
            rt.frame(if i == 0 { 0.0 } else { FRAME });
            rt.presented(key).map_or((f32::NAN, f32::NAN), |(r, o)| (r[1], o))
        })
        .collect();
    let rest = out.last().map_or(0.0, |f| f.0);
    for f in &mut out {
        f.0 -= rest;
    }
    out
}

fn assert_entrance(name: &str, got: &[(f32, f32)], from: f32, dur: f64) {
    for (i, (dy, opacity)) in got.iter().enumerate() {
        let e = ease_out(i as f64 * FRAME / dur);
        let (web_dy, web_o) = (from * (1.0 - e), e);
        assert!((dy - web_dy).abs() <= 0.05, "{name} frame {i}: offset {dy:.3} vs the web's {web_dy:.3}");
        assert!((opacity - web_o).abs() <= 0.01, "{name} frame {i}: opacity {opacity:.3} vs the web's {web_o:.3}");
    }
}

#[test]
fn a_call_that_arrives_mid_run_drops_into_place_as_the_webs_row_in() {
    let mut rt = runtime(false);
    let got = arrive(&mut rt, vec![Step::Tool(ToolCall::new("t9", Kind::Read, "Read", "src/main.rs"))], "call-t9", 40);
    assert_entrance("call", &got, -4.0, 0.28);
}

#[test]
fn a_notice_that_arrives_mid_run_slides_in_as_the_webs_slide_in() {
    let mut rt = runtime(false);
    let notice = Notice {
        id: "n9".into(), level: "info".into(), text: "Budget at half".into(), title: None, detail: None, detail_markdown: false,
        chat_id: None, budget_bot: None, budget_room: None, bring_back: false, earlier: false,
        fallback: None,
    };
    let got = arrive(&mut rt, vec![Step::Notice(notice)], "notice-n9", 32);
    assert_entrance("notice", &got, -3.0, 0.22);
}

#[test]
fn a_reply_between_calls_rises_in_as_the_webs_answer_does() {
    let mut rt = runtime(false);
    let got = arrive(&mut rt, vec![Step::Reply { id: "r9".into(), text: "Found it; fixing the import next.".into(), streaming: true }], "interim-r9", 26);
    assert_entrance("reply", &got, 6.0, 0.18);
}

#[test]
fn rows_already_there_and_a_bulk_load_never_move() {
    let mut rt = runtime(false);
    // What the chat showed when it opened is known: nothing is landing.
    assert!(!rt.state.gives.arrivals.active(), "an opened chat's rows show at once");
    // Five at once is a load (a resume, a page of history), not live output.
    let bulk = (10..15).map(|i| Step::Tool(ToolCall::new(&format!("t{i}"), Kind::Read, "Read", "a.rs"))).collect();
    let got = arrive(&mut rt, bulk, "call-t14", 4);
    assert!(got.iter().all(|(dy, o)| dy.abs() < 0.01 && (o - 1.0).abs() < 0.001), "a bulk load lands at once: {got:?}");
}

#[test]
fn reduced_motion_lands_an_arriving_row_at_once() {
    let mut rt = runtime(true);
    let got = arrive(&mut rt, vec![Step::Tool(ToolCall::new("t9", Kind::Read, "Read", "src/main.rs"))], "call-t9", 4);
    assert!(got.iter().all(|(dy, o)| dy.abs() < 0.01 && (o - 1.0).abs() < 0.001), "reduced motion: {got:?}");
}

/// The lead glyph of `call` (its key is shared by every row's lead, so it is found by its row's path).
fn lead_of(rt: &rune::Runtime<crate::State>, call: &str) -> Option<(f32, f32)> {
    rt.elements().into_iter().find(|e| e.key.as_deref() == Some("lead") && e.path.contains(&format!("{call}/"))).map(|e| (e.scale, e.opacity))
}

#[test]
fn a_call_seen_running_pops_its_glyph_in_as_the_webs_icon_in() {
    for reduced in [false, true] {
        let mut rt = runtime(reduced);
        // The call runs on screen, then settles while the turn goes on. Its large raw result never opens on settlement.
        let mut call = ToolCall::new("t9", Kind::Read, "Read", "src/main.rs");
        call.status = crate::model::Status::Running;
        call.output = (0..40).map(|n| format!("build step {n} done")).collect::<Vec<_>>().join("\n");
        arrive(&mut rt, vec![Step::Tool(call)], "call-t9", 40);
        for status in [crate::model::Status::Failed, crate::model::Status::Done] {
            settle_call(&mut rt, status);
            sample_settle(&mut rt, 44, reduced);
            rt.update(|st: &mut crate::State, tx: &mut rune::Tx| {
                tx.instant();
                if let Some(Step::Tool(c)) = st.turns[0].process.as_mut().and_then(|p| p.steps.last_mut()) {
                    c.status = crate::model::Status::Running;
                }
                st.ledger.merge(&mut st.turns_drawn, &st.turns);
            });
            for _ in 0..4 { rt.frame(FRAME); }
        }
    }
}
