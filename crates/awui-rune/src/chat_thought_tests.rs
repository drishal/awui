//! Runtime proof for CHAT-01a slice 1: the thinking row. A settled thought titles itself with its
//! duration past the web's floor, previews its first line with inline code as a chip, opens onto
//! its Markdown body, and a streaming thought reads itself out under a "Thinking" title.

use rune::Runtime;

use crate::model::{Kind, Process, Step, ToolCall, Turn};
use crate::State;

fn runtime_with(turns: Vec<Turn>) -> Runtime<State> {
    let mut s = State::new();
    s.player.no_stream = true;
    s.ledger.merge(&mut s.turns_drawn, &turns);
    s.turns = turns;
    s.session = Some(crate::session::Session::recorded("http://127.0.0.1:1", "chat-thought", serde_json::json!({
        "sessionId": "fake:chat-thought", "chatId": "chat-thought", "harnessId": "fake", "status": "idle",
        "title": "thought", "items": [], "pending": [], "capabilities": {},
        "workspace": {"id": "ws", "path": "/workspace/demo", "name": "demo"}
    })));
    // The process card starts shut in a still (its settled default): open it through its own head,
    // as a person would, rather than seeding the fold state.
    crate::TRANSCRIPT_OFFSET_Y.with(|offset| offset.set(0.0));
    crate::FROM_END.with(|end| end.set(0.0));
    crate::fold_give::stepped(Runtime::new(s, crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0)))
}

fn settle(rt: &mut Runtime<State>, frames: usize) {
    for _ in 0..frames {
        rt.frame(1.0 / 60.0);
    }
}

fn text_is(rt: &Runtime<State>, want: &str) -> bool {
    rt.elements().iter().any(|e| e.text.as_deref() == Some(want))
}

fn text_contains(rt: &Runtime<State>, want: &str) -> bool {
    rt.elements().iter().any(|e| e.text.as_deref().is_some_and(|t| t.contains(want)))
}

fn turn_with_thoughts() -> Turn {
    Turn {
        id: "u1".into(),
        prompt: "check it".into(),
        prompt_source: None,
        time: "9:40".into(),
        process: Some(Process {
            id: "p1".into(),
            label: "Worked for 3s".into(),
            live: false,
            steps: vec![
                Step::Tool(ToolCall::new("t1", Kind::Read, "Read", "src/net.ts")),
                Step::Thought {
                    id: "th-settled".into(),
                    text: "Render **markdown** and `summaryLine` now.\nSecond paragraph lives here.".into(),
                    took: Some("3s".into()),
                    streaming: false,
                },
                Step::Thought {
                    id: "th-live".into(),
                    text: "Live thought body words.".into(),
                    took: None,
                    streaming: true,
                },
            ],
        }),
        work_after: None, pages: Vec::new(), model_switch: None,
        answer: "Done.\n".into(),
        files: Vec::new(),
        plan: None,
        running: false,
        answer_streaming: false,
        answer_error: None,
        ending: None, errors: Vec::new(), after: Vec::new(),
    }
}

#[test]
fn a_settled_thought_titles_its_duration_previews_code_as_a_chip_and_opens_onto_markdown() {
    let mut rt = runtime_with(vec![turn_with_thoughts()]);
    settle(&mut rt, 10);
    // One call is its own card (`is-single`): no head over it, and its rows stand open.
    assert!(
        rt.elements().iter().all(|e| e.label.as_deref() != Some("Worked for 3s, used 1 tool")),
        "a one-call fold draws no head"
    );
    assert!(
        rt.elements().iter().any(|e| e.label.as_deref() == Some("Thought · 3s")),
        "the settled row carries its duration in the web's words"
    );
    assert!(text_is(&rt, "summaryLine"), "inline code previews as its own chip run");
    assert!(!text_is(&rt, "3.0s"), "no raw seconds noise stands at the row's end");
    assert!(!text_contains(&rt, "Second paragraph lives here."), "the body stays folded until opened");
    rt.click_by_role("button", "Thought · 3s");
    settle(&mut rt, 15);
    assert!(text_contains(&rt, "Second paragraph lives here."), "opening draws the body's Markdown");
    // Closing again folds the body away: the row toggles both ways, as the web's does.
    rt.click_by_role("button", "Thought · 3s");
    settle(&mut rt, 20);
    assert!(!text_contains(&rt, "Second paragraph lives here."), "closing folds the body back to the preview line");
}

#[test]
fn a_streaming_thought_reads_itself_out_under_a_thinking_title() {
    let mut rt = runtime_with(vec![turn_with_thoughts()]);
    settle(&mut rt, 10);
    settle(&mut rt, 15);
    assert!(
        rt.elements().iter().any(|e| e.label.as_deref() == Some("Thinking")),
        "a thought still streaming titles itself Thinking"
    );
    assert!(text_is(&rt, "Live thought body words."), "its body is already reading out, unasked");
}
