//! A tab restored at startup for a session that was not live holds no reader until it is opened.
//! Activating it falls back to its sidebar row; that path once redirected back into `activate_tab`
//! (the row "is already a tab") and recursed until the stack overflowed, aborting the client on the
//! first click. These proofs pin that the click returns, through both the tab and the sidebar row.

use awui_view::session::Session;
use serde_json::json;

use crate::feed::{Row, RowState};
use crate::State;

fn fixture(native: &str) -> Session {
    Session::recorded("http://127.0.0.1:1", native, json!({
        "chatId": native, "sessionId": native, "harnessId": "fake", "title": native, "status": "idle",
        "workspace": {"id": "ws", "name": "local", "path": "/tmp/demo"}, "config": {}, "capabilities": {}, "items": [], "pending": []
    }))
}

fn row(native: &str) -> Row {
    Row {
        title: native.into(),
        subtitle: String::new(),
        time: String::new(),
        state: RowState::Idle,
        harness: "fake".into(),
        id: native.into(),
        // Not live: resuming it is the only way to open it, which is what the restored tab must reach.
        live_chat: None,
        workspace: "/tmp/demo".into(),
        harness_id: "fake".into(),
        handover: false,
        computer: None,
        detail: None,
    }
}

/// A state rebuilt from saved tabs `fake:a` and `fake:b` with no session live on the server, so
/// neither tab has a reader: the client as it starts after a restart.
fn restarted() -> State {
    let mut before = State::new();
    before.prefs = crate::prefs::Prefs::memory();
    for native in ["fake:a", "fake:b"] {
        before.adopt_native_session(fixture(native));
    }
    let saved = awui_view::tabs::load_tabs(before.prefs.value("tabs"));
    assert_eq!(saved.tabs.len(), 2, "both tabs were saved");

    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    s.player.no_stream = true;
    // Port 1 refuses at once, so the resume fails fast instead of reaching any real server.
    s.base = Some("http://127.0.0.1:1".into());
    s.rows = vec![row("fake:a"), row("fake:b")];
    s.tab_lifecycle.restore(saved, &[], "http://127.0.0.1:1", &s.prefs);
    s.sync_tab_projection();
    assert!(!s.tab_lifecycle.has_sessions(), "no restored tab holds a reader");
    assert_eq!(s.tab_rows, vec![0, 1], "each tab maps to its sidebar row");
    s
}

#[test]
fn activating_a_restored_tab_without_a_reader_returns() {
    let mut s = restarted();
    s.activate_tab(0);
    // The resume against port 1 fails; what matters is that the call came back and said so.
    assert_eq!(s.tab_lifecycle.state.tabs.len(), 2, "no tab was added or lost");
}

#[test]
fn opening_the_row_of_a_restored_tab_returns() {
    let mut s = restarted();
    s.open_row(1);
    assert_eq!(s.tab_lifecycle.state.tabs.len(), 2, "the row's existing tab was reused, not duplicated");
}

fn long_chat(native: &str, turns: usize) -> Session {
    let items: Vec<serde_json::Value> = (0..turns).flat_map(|n| {
        let mut out = vec![json!({"kind":"user","id":format!("{native}-u{n}"),"text":format!("Question {n}: {}", "please look at the thing ".repeat(8))})];
        for c in 0..8 { out.push(json!({"kind":"tool","id":format!("{native}-t{n}-{c}"),"name":"shell","args":format!("{{\"command\":\"rg -n thing{c} src\"}}"),"status":"done","output":"src/main.rs:12: some line of output from the tool\n".repeat(80),"truncated":false,"category":"command","summary":format!("rg -n thing{c} src"),"paths":[]})); }
        out.push(json!({"kind":"assistant","id":format!("{native}-a{n}"),"text":format!("## Answer {n}\n\n{}\n\n```rust\n{}```\n\n- one\n- two\n", "Some **bold** words and `code` here. ".repeat(30), "let x = compute(1, 2);\n".repeat(12)),"thinking":"thinking about it ".repeat(20),"streaming":false}));
        out
    }).collect();
    Session::recorded("http://127.0.0.1:1", native, json!({
        "chatId": native, "sessionId": native, "harnessId": "fake", "title": native, "status": "idle",
        "workspace": {"id": "ws", "name": "local", "path": "/tmp/demo"}, "config": {}, "capabilities": {}, "items": items, "pending": []
    }))
}

#[test]
fn a_long_chat_comes_back_to_where_it_was_read() {
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    s.player.no_stream = true;
    s.adopt_native_session(long_chat("fake:a", 40));
    s.adopt_native_session(long_chat("fake:b", 40));
    s.sync_tab_projection();
    let mut rt = rune::Runtime::new(s, crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
    let mut t = 0.0;
    let mut frames = |rt: &mut rune::Runtime<State>, n: usize| for _ in 0..n { t += 0.016; rt.update(|s, tx| { crate::poll(s, t, tx); }); rt.frame(0.016); };
    frames(&mut rt, 8);
    rt.update(|s, _| s.activate_tab(0));
    frames(&mut rt, 8);
    rt.update(|_, tx| tx.scroll_to_y("transcript", 900.0));
    frames(&mut rt, 8);
    let at = rt.scroll_offset_f64("transcript").unwrap().1;
    assert_eq!(at, 900.0);
    rt.update(|s, _| s.activate_tab(1));
    frames(&mut rt, 4);
    let end = rt.scroll_max_f64("transcript").unwrap().1;
    assert!(end - rt.scroll_offset_f64("transcript").unwrap().1 < 2.0, "a chat that followed its end opens at its end, not where the last tab stood");
    rt.update(|s, _| s.activate_tab(0));
    frames(&mut rt, 4);
    assert_eq!(rt.scroll_offset_f64("transcript").unwrap().1, at, "the reader comes back to the line they left");
    // Reading on to the end and leaving forgets the old line.
    rt.update(|_, tx| tx.scroll_to_bottom_instant("transcript"));
    frames(&mut rt, 4);
    rt.update(|s, _| s.activate_tab(1));
    frames(&mut rt, 4);
    assert_eq!(rt.state.prefs.tab_scroll("fake:a"), None);
}

#[test]
fn a_chat_opened_on_the_worker_lands_already_folded() {
    let mut session = long_chat("fake:a", 3);
    let page = crate::chat_page::ChatPage::of(&mut session);
    assert!(page.is_of(Some("fake:a")));
    assert_eq!(session.take_changed(), usize::MAX, "nothing is left for the window's own thread to fold");
}

#[test]
fn a_chat_beside_the_main_one_keeps_its_page_and_folds_what_arrives() {
    let mut side = crate::side_ui::SideState::default();
    for (id, turns) in [("fake:a", 3), ("fake:b", 2)] {
        side.adopt(crate::chat_page::opened(Ok(long_chat(id, turns))).unwrap());
        assert_eq!(side.turns.len(), turns);
    }
    assert!(side.session.as_mut().unwrap().apply_event(&json!({"type":"item","item":{"kind":"user","id":"late","text":"One more thing"}})));
    side.fold();
    assert_eq!((side.turns.len(), side.turns.last().unwrap().prompt.as_str()), (3, "One more thing"));
}

#[test]
fn a_tab_keeps_its_page_and_shows_what_reached_it_unfolded() {
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    s.player.no_stream = true;
    // The same item ids in both chats, as a fork has: only the words tell the pages apart.
    let forked = |native: &str| {
        let mut session = long_chat("same", 3);
        for key in ["chatId", "sessionId", "title"] { session.value[key] = json!(native); }
        session.chat_id = native.into();
        session.value["items"][0]["text"] = json!(format!("Asked in {native}"));
        session
    };
    s.adopt_native_session(forked("fake:a"));
    s.adopt_native_session(forked("fake:b"));
    assert_eq!(s.turns[0].prompt, "Asked in fake:b");
    let drawn = s.ledger.as_slice().to_vec();
    s.activate_tab(0);
    assert_eq!(s.turns[0].prompt, "Asked in fake:a");
    assert!(s.ledger.as_slice().iter().all(|revision| !drawn.contains(revision)), "no row of one chat may stand in for the other's");

    // Words that arrived but were not drawn yet when the tab was left are there on the way back.
    assert!(s.session.as_mut().unwrap().apply_event(&json!({"type":"item","item":{"kind":"user","id":"late","text":"One more thing"}})));
    s.activate_tab(1);
    assert_eq!(s.turns.len(), 3);
    s.activate_tab(0);
    assert_eq!(s.turns.last().unwrap().prompt, "One more thing");
}

#[test]
fn a_tab_that_will_not_open_marks_itself_at_once_then_gives_way_to_the_one_before() {
    let mut s = restarted();
    s.adopt_native_session(long_chat("fake:c", 2));
    s.sync_tab_projection();
    assert_eq!(s.active_tab, s.tabs.len() - 1);
    let keys: std::collections::HashSet<_> = s.tab_lifecycle.state.tabs.iter().map(|tab| tab.key.clone()).collect();
    assert_eq!(keys.len(), 3, "a tab opened after a restart never takes a saved tab's key");
    let answer = |s: &mut State| {
        let reply = s.ops.rx.recv_timeout(std::time::Duration::from_secs(20)).expect("the open's worker answers");
        s.ops.tx.send(reply).unwrap();
        s.take_operations(&mut rune::Tx::default());
    };

    s.activate_tab(0);
    assert_eq!((s.active_tab, s.open_row), (0, Some(0)), "the strip and the sidebar follow the press, not the answer");
    answer(&mut s);
    assert_eq!(s.active_tab, 2, "the tab that was on screen is back");
    assert_eq!(s.session.as_ref().unwrap().chat_id, "fake:c");
    assert_eq!(s.turns.len(), 2, "with its page");

    s.close_tab(0);
    s.reopen_closed_tab();
    // Its workspace is no longer listed, so there is nothing to wait for.
    assert_eq!(s.tabs.len(), 2);
    assert!(s.tab_lifecycle.has_closed_tab(), "a reopen that failed can be tried again");
    assert_eq!(s.session.as_ref().unwrap().chat_id, "fake:c");
}
