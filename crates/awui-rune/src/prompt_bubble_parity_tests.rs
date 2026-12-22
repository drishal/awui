//! Runtime proofs for the prompt bubble's web parity (`Conversation.tsx` `PromptBubble`, `conversation.css`):
//! the stack takes the thread's width with a 560 px ceiling, the bubble keeps 640 px of its own inside that,
//! the silhouette squares only the bottom-right corner, and the face is the raised mix with its lit top edge
//! and shallow shadow. Geometry and colour assertions, not strings.

use rune::Runtime;
use serde_json::json;

use crate::model::Turn;
use crate::State;

fn turn(id: &str, prompt: &str) -> Turn {
    Turn {
        id: id.into(),
        prompt: prompt.into(),
        time: "9:40".into(),
        process: None,
        work_after: None, pages: Vec::new(), model_switch: None,
        answer: "An answer.".into(),
        files: Vec::new(),
        plan: None,
        running: false,
        answer_streaming: false, prompt_source: None, answer_error: None, ending: None, errors: Vec::new(), after: Vec::new(),
    }
}

fn session() -> crate::session::Session {
    crate::session::Session::recorded("http://127.0.0.1:1", "parity", json!({
        "sessionId": "fake:parity", "chatId": "parity", "harnessId": "fake", "status": "idle",
        "title": "parity", "items": [], "pending": [], "capabilities": {},
        "workspace": {"id": "ws", "path": "/workspace/demo", "name": "demo"}
    }))
}

/// A live client in a window of `size`, drawing `turns` through the virtual transcript.
fn runtime_with(turns: Vec<Turn>, size: (f32, f32)) -> Runtime<State> {
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    s.player.no_stream = true;
    s.sidebar_pref = Some(true);
    s.ledger.merge(&mut s.turns_drawn, &turns);
    s.turns = turns;
    s.session = Some(session());
    crate::TRANSCRIPT_OFFSET_Y.with(|offset| offset.set(0.0));
    crate::FROM_END.with(|end| end.set(0.0));
    Runtime::new(s, crate::view, size, rune::Env::new(true, 1.0))
}

fn settle(rt: &mut Runtime<State>, frames: usize) {
    for _ in 0..frames {
        rt.frame(1.0 / 60.0);
    }
}

fn the_bubble(rt: &Runtime<State>) -> rune::ElementInfo {
    rt.elements().into_iter().find(|e| e.key.as_deref().is_some_and(|k| k.starts_with("bubble-") && !k.contains("stack")))
        .unwrap_or_else(|| panic!("the prompt bubble is drawn"))
}

fn the_stack(rt: &Runtime<State>) -> rune::ElementInfo {
    rt.elements().into_iter().find(|e| e.key.as_deref().is_some_and(|k| k.starts_with("bubble-stack-")))
        .unwrap_or_else(|| panic!("the prompt stack is drawn"))
}

#[test]
fn the_prompt_stack_takes_the_thread_width_with_a_560_ceiling_and_the_bubble_640() {
    // Wide window: the 72 % cap is far above 560, so the ceiling governs the stack and 640 the bubble.
    let mut rt = runtime_with(vec![turn("u1", "word ".repeat(400).as_str())], (1280.0, 800.0));
    settle(&mut rt, 8);
    let stack = the_stack(&rt);
    assert!(stack.rect[2] <= 560.0 + 0.5, "the stack keeps the web's 560 px ceiling at 1280, drew {:.0}", stack.rect[2]);

    // A narrow window: 72 % of the thread sits under the ceiling, so the stack follows the share.
    let mut rt = runtime_with(vec![turn("u1", "word ".repeat(400).as_str())], (700.0, 800.0));
    settle(&mut rt, 12);
    let stage = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("stage")).expect("stage").rect[2];
    let keys: Vec<String> = rt.elements().into_iter().filter_map(|e| e.key).filter(|k| k.contains("bubbl") || k.contains("turn-u") || k.contains("prompt")).collect();
    println!("NAVEYS {keys:?}");
    let stack = the_stack(&rt);
    let inner = stage - 40.0; // the transcript's 20 px side padding
    let expect = (inner * 0.72).min(560.0);
    assert!((stack.rect[2] - expect).abs() < 2.0, "the stack takes 72 % of the {inner:.0}px thread ({expect:.0}), drew {:.0}", stack.rect[2]);

    // The bubble itself never exceeds 640 px whatever its stack is.
    let bubble = the_bubble(&rt);
    assert!(bubble.rect[2] <= 640.0 + 0.5, "the bubble keeps the 640 px body cap, drew {:.0}", bubble.rect[2]);
}

#[test]
fn the_bubble_squares_only_the_bottom_right_corner() {
    let mut rt = runtime_with(vec![turn("u1", "hello there")], (1280.0, 800.0));
    settle(&mut rt, 8);
    let bubble = the_bubble(&rt);
    // Corner 0 is what the runtime reads back; the pure corner helper holds all four.
    assert_eq!(bubble.radius, 14.0, "the top-left corner takes the web's r-xl 14 px");
    let corners = crate::chat_ui::prompt_bubble_corners();
    assert_eq!(corners, [14.0, 14.0, 4.0, 14.0], "only the bottom-right square (web r-xl r-xl r-xs r-xl)");
}

#[test]
fn the_bubble_face_is_the_raised_mix_with_a_lit_top_edge_and_a_shallow_shadow() {
    let mut rt = runtime_with(vec![turn("u1", "hello there")], (1280.0, 800.0));
    settle(&mut rt, 8);
    let info = the_bubble(&rt);
    let th = &rt.state.theme;
    let raised = crate::theme::srgb_mix(th.bubble(), th.raised(), 0.55);
    let diff = (info.fill.r - raised.r).abs() + (info.fill.g - raised.g).abs() + (info.fill.b - raised.b).abs();
    assert!(diff < 0.03, "the face mixes the bubble into the raised surface, wanted {:?} drew {:?}", raised, info.fill);

    // Inset top lip: y = 1, no blur, over the text mix the web lights it with, and a
    // shallow 1px/2px drop shadow at half the scheme's strength.
    let pose = rt.presented_pose(the_bubble(&rt).key.as_deref().expect("bubble key")).expect("bubble pose");
    let strength = if th.light { 0.2 } else { 0.4 };
    let lip = (th.hairline_mix + 0.06).clamp(0.0, 1.0);
    assert!(pose.shadows().iter().any(|s| s.inset && s.y == 1.0 && s.blur == 0.0 && (s.color.a - lip).abs() < 0.02),
        "the top highlight sits inset at hairline-mix + 6%");
    assert!(pose.shadows().iter().any(|s| !s.inset && s.y == 1.0 && s.blur == 2.0 && (s.color.a - strength * 0.5).abs() < 0.02),
        "the shallow 1px/2px drop shadow rides at half the scheme's strength");
}
