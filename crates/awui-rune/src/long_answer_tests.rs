//! A long answer while it streams and after: only its growing block is built again and only the blocks near the view
//! are laid out, and neither may show. The reader's place, a selection, find's marks and the pinned bottom hold.

use rune::Runtime;

use crate::State;

const DT: f64 = 1.0 / 60.0;

fn section(i: usize) -> String {
    let more = " It says so at more length here, to give each part a height of its own.".repeat(i % 5);
    format!("## Step {i}\n\nThe cache keeps **one** entry per `key{i}`.{more}\n\n- point one of {i}\n- point two of {i}\n\n```rust\nfn step_{i}() {{\n{}}}\n```\n\n", "    work();\n".repeat(i % 7))
}

fn answer(sections: usize) -> String { (0..sections).map(section).collect() }

fn item(id: &str, kind: &str, text: &str, streaming: bool) -> serde_json::Value {
    serde_json::json!({ "id": id, "kind": kind, "text": text, "thinking": "", "streaming": streaming, "startedAt": 1000 })
}

/// Two short turns, then the long answer, still arriving.
fn chat(text: &str) -> Runtime<State> {
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    s.player.no_stream = true;
    let record = serde_json::json!({
        "chatId": "long", "harnessId": "fake", "status": "running", "workspace": { "id": "w", "name": "w", "path": "/w" },
        "items": [item("u1", "user", "First", false), item("a1", "assistant", "Short.", false),
                  item("u2", "user", "Now at length", false), item("a2", "assistant", text, true)],
    });
    s.load_record(&record.to_string());
    s.session = Some(crate::session::Session::recorded("http://127.0.0.1:9", "long", record));
    crate::TRANSCRIPT_OFFSET_Y.with(|offset| offset.set(0.0));
    crate::FROM_END.with(|end| end.set(0.0));
    let mut rt = Runtime::new(s, crate::view, (1100.0, 800.0), rune::Env::new(true, 1.0));
    settle(&mut rt, 60);
    rt.update(|s, _| assert!(s.turns.last().unwrap().running, "the fixture streams"));
    rt
}

fn settle(rt: &mut Runtime<State>, frames: usize) { for _ in 0..frames { rt.frame(DT); } }

fn say(rt: &mut Runtime<State>, words: &str) {
    rt.update(|s, tx| {
        assert!(s.session.as_mut().unwrap().apply_event(&serde_json::json!({ "type": "delta", "itemId": "a2", "field": "text", "append": words })));
        s.apply_stream(tx);
    });
    rt.frame(DT);
}

fn finish(rt: &mut Runtime<State>) {
    rt.update(|s, tx| {
        let session = s.session.as_mut().unwrap();
        session.value["status"] = "idle".into();
        session.value["items"][3]["streaming"] = false.into();
        let record = session.value.to_string();
        s.load_record(&record);
        s.apply_stream(tx);
        let last = s.turns.last().unwrap();
        assert!(!last.running, "the turn settled");
    });
}

/// The blocks on screen, by key, with their tops.
fn on_screen(rt: &Runtime<State>) -> Vec<(String, f32)> {
    rt.elements().iter().filter(|e| e.visible[3] > 1.0)
        .filter_map(|e| e.key.as_deref().filter(|k| k.starts_with("md-0-0-") || k.starts_with("code-0-0-") && k.matches('-').count() == 3).map(|k| (k.to_string(), e.rect[1])))
        .collect()
}

fn hold(rt: &Runtime<State>, before: &[(String, f32)], what: &str) {
    let now = on_screen(rt);
    let moved: Vec<_> = before.iter().filter_map(|(key, y)| now.iter().find(|(k, _)| k == key).map(|(_, n)| (key.clone(), *y, *n))).filter(|(_, y, n)| (y - n).abs() > 1.0).collect();
    assert!(moved.is_empty(), "{what}: blocks moved {moved:?}");
    assert!(before.iter().any(|(key, _)| now.iter().any(|(k, _)| k == key)), "{what}: nothing the reader saw is still there: {before:?} vs {now:?}");
}

#[test]
fn a_reader_scrolled_up_keeps_their_place_while_it_grows_and_when_it_ends() {
    let mut rt = chat(&answer(30));
    for _ in 0..8 { rt.wheel(550.0, 300.0, 300.0); settle(&mut rt, 4); }
    settle(&mut rt, 60);
    let place = on_screen(&rt);
    assert!(rt.elements().iter().filter(|e| e.key.as_deref().is_some_and(|k| k.starts_with("md-0-0-"))).count() < 20, "only the blocks near the view are laid out");
    for i in 0..3 { for word in section(30 + i).split_inclusive(' ') { say(&mut rt, word); hold(&rt, &place, "a word arrives"); } }
    finish(&mut rt);
    for i in 0..40 { rt.frame(DT); hold(&rt, &place, &format!("frame {i} after the end")); }
}

#[test]
fn the_pinned_bottom_stays_put_as_the_answer_grows_long_and_ends() {
    let mut rt = chat("Starting now.\n\n");
    let from_end = |rt: &Runtime<State>| { let e = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("transcript-tail")).expect("the tail row"); e.rect[1] + e.rect[3] };
    for i in 0..14 {
        for word in section(i).split_inclusive(' ') { say(&mut rt, word); }
    }
    settle(&mut rt, 60);
    let bottom = from_end(&rt);
    finish(&mut rt);
    let mut worst = 0.0f32;
    for _ in 0..40 { rt.frame(DT); worst = worst.max((from_end(&rt) - bottom).abs()); }
    assert!(worst < 1.0, "the bottom jumped {worst}");
}

#[test]
fn scrolling_up_through_unseen_parts_moves_exactly_as_far_as_the_wheel() {
    for done in [false, true] {
        let mut rt = chat(&answer(30));
        if done { finish(&mut rt); settle(&mut rt, 60); }
        let mut off = Vec::new();
        for step in 0..60 {
            let before = on_screen(&rt);
            rt.wheel(550.0, 300.0, 100.0);
            settle(&mut rt, 30);
            let now = on_screen(&rt);
            let moves: Vec<f32> = before.iter().filter_map(|(k, y)| now.iter().find(|(n, _)| n == k).map(|(_, n)| n - y)).collect();
            if moves.iter().any(|m| (m - moves[0]).abs() > 1.0 || (m - 100.0).abs() > 1.0) { off.push((step, moves)); }
        }
        assert!(off.is_empty(), "done={done}: {off:?}");
    }
}

#[test]
fn a_selection_outlives_new_words_and_the_end_and_copies_whole() {
    let mut rt = chat(&answer(30));
    for _ in 0..4 { rt.wheel(550.0, 300.0, 300.0); settle(&mut rt, 4); }
    settle(&mut rt, 60);
    let blocks = on_screen(&rt);
    let (first, last) = (blocks.iter().find(|b| b.1 > 100.0).unwrap().1, blocks.iter().rev().find(|b| b.1 < 560.0).unwrap().1);
    let left = rt.elements().into_iter().find(|e| e.key.as_deref() == Some(blocks[0].0.as_str())).unwrap().rect[0];
    rt.pointer_move(left + 4.0, first + 40.0); rt.pointer_down(left + 4.0, first + 40.0); rt.frame(DT);
    rt.pointer_move(left + 90.0, last + 12.0); rt.frame(DT); rt.pointer_up(left + 90.0, last + 12.0); rt.frame(DT);
    let picked = rt.selected_text().expect("a selection");
    assert!(picked.len() > 60);
    for word in section(31).split_inclusive(' ') { say(&mut rt, word); }
    assert_eq!(rt.selected_text().as_deref(), Some(picked.as_str()), "new words leave it alone");
    for _ in 0..10 { rt.wheel(550.0, 300.0, 300.0); settle(&mut rt, 4); }
    assert_eq!(rt.selected_text().as_deref(), Some(picked.as_str()), "scrolled out of view it is still whole");
    for _ in 0..10 { rt.wheel(550.0, 300.0, -300.0); settle(&mut rt, 4); }
    finish(&mut rt); settle(&mut rt, 10);
    assert_eq!(rt.selected_text().as_deref(), Some(picked.as_str()), "and after the end");
}

/// Where the words find has stepped to stand on screen.
fn stepped(rt: &mut Runtime<State>) -> Option<[f32; 4]> {
    let lines = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let sink = lines.clone();
    rt.update(move |_, tx| tx.read_highlights_after_layout("transcript", ["find-ans-u2-now".to_string()], move |_: &mut State, batch, _| {
        *sink.borrow_mut() = batch.highlights.first().and_then(|hit| hit.as_ref()).map(|hit| batch.window_lines(hit)).unwrap_or_default();
    }));
    settle(rt, 2);
    let line = lines.borrow().first().copied();
    line
}

#[test]
fn find_steps_to_the_very_words_of_a_long_answer_while_it_streams_and_after() {
    let mut text = answer(30);
    for word in ["needle early", "a needle and one more needle"] {
        let at = text.len() / 3 + text[text.len() / 3..].find("\n\n").unwrap();
        text.insert_str(at, &format!("\n\nHere is {word}, in a line of its own."));
    }
    text.push_str("\n\n```sh\nfind . -name needle\n```\n\nDone.\n");
    let mut rt = chat(&text);
    for done in [false, true] {
        if done { finish(&mut rt); settle(&mut rt, 10); }
        rt.update(|s, _| { crate::find_ui::open(s); s.find.text = rune::TextEdit::new("needle"); });
        settle(&mut rt, 6);
        assert_eq!(crate::find_ui::hits(&rt.state).len(), 4, "done={done}");
        for step in 0..3 {
            rt.update(|s, tx| crate::find_ui::step(s, 1, tx));
            settle(&mut rt, 20);
            let at = stepped(&mut rt).unwrap_or_else(|| panic!("done={done} step {step}: the words are not drawn"));
            assert!(at[1] > 50.0 && at[1] < 600.0, "done={done} step {step}: {at:?}");
        }
        rt.update(|s, tx| crate::find_ui::step(s, 1, tx));
        settle(&mut rt, 20);
        let code = rt.elements().into_iter().find(|e| e.visible[3] > 1.0 && e.text.as_deref().is_some_and(|t| t.contains("-name needle"))).map(|e| e.rect);
        assert!(code.is_some(), "done={done}: the code that holds the last one is on screen");
    }
}
