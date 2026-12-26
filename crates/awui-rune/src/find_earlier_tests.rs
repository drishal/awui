//! Find past a compaction, against a stand-in server: the count beside the bar, and the sheet's own steps.

use std::io::Write;

use rune::Runtime;
use serde_json::json;

use super::*;

/// Answers every read of the earlier conversation, and nothing else.
fn server(items: serde_json::Value) -> String {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || for socket in listener.incoming() {
        let mut socket = socket.unwrap();
        let asked = crate::tests::request(&mut socket);
        let (status, body) = if asked.starts_with("GET /api/chats/c1/earlier") { ("200 OK", json!({ "items": items, "truncated": false })) } else { ("404 Not Found", json!({})) };
        let body = body.to_string();
        let _ = socket.write_all(format!("HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes());
    });
    base
}

fn chat(base: &str, earlier: bool) -> Runtime<State> {
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    s.player.no_stream = true;
    s.session = Some(crate::session::Session::recorded(base, "c1", json!({
        "chatId": "c1", "harnessId": "fake", "status": "idle", "workspace": { "id": "w", "name": "w", "path": "/w" }, "pending": [],
        "items": [{ "id": "n", "kind": "notice", "level": "info", "text": "Earlier conversation was compacted", "earlier": earlier },
                  { "id": "u1", "kind": "user", "text": "Go on" }, { "id": "a1", "kind": "assistant", "text": "One needle here.", "thinking": "", "streaming": false }],
    })));
    s.apply_session();
    Runtime::new(s, crate::view, (1100.0, 700.0), rune::Env::new(true, 1.0))
}

fn settle(rt: &mut Runtime<State>, frames: usize) { for _ in 0..frames { rt.frame(1.0 / 60.0); } }

fn look_for(rt: &mut Runtime<State>, word: &str) {
    rt.update(|s, _| { crate::find_ui::open(s); s.find.text = rune::TextEdit::new(word); });
    for _ in 0..400 {
        rt.update(|s, tx| { poll(s, tx); });
        rt.frame(1.0 / 60.0);
        if rt.state.find.earlier.as_ref().is_none_or(|earlier| earlier.query == word) { return; }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("the earlier conversation was never searched");
}

fn shown(rt: &Runtime<State>, key: &str) -> Option<[f32; 4]> {
    rt.elements().iter().find(|e| e.key.as_deref() == Some(key) && e.visible[3] > 1.0).map(|e| e.rect)
}

#[test]
fn a_word_from_before_the_compaction_is_counted_and_opened_where_it_stands() {
    let mut items = Vec::new();
    for n in 0..40 {
        items.push(json!({ "id": format!("u{n}"), "kind": "user", "text": if n == 3 { "Where is the needle?".into() } else { format!("Ask {n}") } }));
        let long = (0..12).map(|k| format!("Paragraph {k} of answer {n}.\n\n```sh\nstep {k}\n```\n\n")).collect::<String>();
        items.push(json!({ "id": format!("a{n}"), "kind": "assistant", "text": if n == 20 { format!("{long}A **needle** at its end.") } else { long }, "thinking": "", "streaming": false }));
    }
    let mut rt = chat(&server(json!(items)), true);
    settle(&mut rt, 12);
    look_for(&mut rt, "needle");
    settle(&mut rt, 20);
    assert_eq!(crate::find_ui::hits(&rt.state).len(), 1, "the chat's own places are counted apart");
    assert_eq!(hits(&rt.state).iter().map(|hit| hit.turn).collect::<Vec<_>>(), [3, 20]);
    rt.click("find-earlier");
    settle(&mut rt, 40);
    assert_eq!(current(&rt.state).map(|hit| hit.turn), Some(20), "the newest place comes first");
    let words = shown(&rt, "find-earlier-20-251-now").expect("the words are drawn and marked");
    assert!(words[1] > 60.0 && words[1] < 660.0, "and in view: {words:?}");
    rt.click("run-panel-prev");
    settle(&mut rt, 40);
    let words = shown(&rt, "find-earlier-3-250-now").expect("a step goes to the older one");
    assert!(words[1] > 60.0 && words[1] < 660.0, "{words:?}");
    look_for(&mut rt, "nowhere");
    settle(&mut rt, 60);
    assert_eq!((shown(&rt, "find-earlier"), shown(&rt, "run-panel-find")), (None, None), "nothing found offers nothing: {:?}", hits(&rt.state));
}

#[test]
fn a_chat_with_nothing_before_it_asks_for_nothing() {
    let mut rt = chat("http://127.0.0.1:9", false);
    look_for(&mut rt, "needle");
    assert!(rt.state.find.earlier.is_none());
}
