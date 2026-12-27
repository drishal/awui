//! The rest-and-streaming yardstick: a 200-turn chat with three 8 KB calls per turn, timed for
//! one fold, one 160x50 frame, and one streamed delta (apply, recompute, draw).
use std::time::Instant;

use awui_tui::app::App;
use awui_tui::view;
use awui_view::fold::{fold, refold};
use ratatui::{Terminal, backend::TestBackend};
use serde_json::{Value, json};

fn snapshot() -> Value {
    let output = "x".repeat(8 * 1024);
    let mut items = Vec::new();
    for turn in 0..200 {
        items.push(json!({"kind":"user","id":format!("u{turn}"),"text":format!("prompt {turn}"),"at":1000 + turn as u64 * 10}));
        for call in 0..3 {
            items.push(json!({
                "kind":"tool","id":format!("t{turn}-{call}"),"name":"bash","category":"command","status":"done",
                "args":json!({"command":format!("run {turn}-{call}")}).to_string(),"output":output,
                "truncated":false,"summary":format!("run {turn}-{call}"),"paths":[],"toolKind":"command",
                "at":1000 + turn as u64 * 10 + call as u64 + 1,"endedAt":1000 + turn as u64 * 10 + call as u64 + 2
            }));
        }
        items.push(json!({"kind":"assistant","id":format!("a{turn}"),"text":format!("answer {turn}"),"thinking":"","streaming":false,"at":1000 + turn as u64 * 10 + 5,"endedAt":1000 + turn as u64 * 10 + 6}));
    }
    json!({
        "chatId":"recorded","harnessId":"fake","sessionId":"fake:perf","status":"idle","title":"perf",
        "workspace":{"id":"p","name":"p","path":"/tmp/p"},"items":items
    })
}

fn per<F: FnMut()>(runs: u32, mut f: F) -> f64 {
    f();
    let start = Instant::now();
    for _ in 0..runs { f(); }
    start.elapsed().as_secs_f64() * 1000.0 / runs as f64
}

#[test]
#[ignore]
fn measure_fold_frame_and_delta() {
    let value = snapshot();
    let ms_fold = per(10, || { let folded = fold(&value); std::hint::black_box(&folded); });

    let mut app = App::recorded_snapshot(value.clone());
    let mut terminal = Terminal::new(TestBackend::new(160, 50)).unwrap();
    terminal.draw(|frame| view::draw(frame, &mut app)).unwrap();
    let ms_frame = per(30, || { terminal.draw(|frame| view::draw(frame, &mut app)).unwrap(); });

    let mut value = value;
    let delta_from = value["items"].as_array().and_then(|items| items.iter().position(|item| item["id"] == "a199")).unwrap_or(0);
    let ms_delta = per(20, || {
        let event: awui_client::ChatEvent = serde_json::from_value(json!({"type":"delta","itemId":"a199","field":"text","append":"x"})).unwrap();
        awui_view::session::apply(&mut value, &event);
        let kept = app.folded.take().map(Into::into).unwrap_or_default();
        app.folded = Some(refold(kept, &value, delta_from));
        terminal.draw(|frame| view::draw(frame, &mut app)).unwrap();
    });
    eprintln!("PERF fold={ms_fold:.3}ms frame={ms_frame:.3}ms delta={ms_delta:.3}ms");
}
