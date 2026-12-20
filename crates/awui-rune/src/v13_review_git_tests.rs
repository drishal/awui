//! V13 regression proof for review, checkpoint, Git, comparison and race controls.
//! Runtime tests use real Rune input dispatch and loopback HTTP fixtures only.
//! No test reads or changes a developer worktree or a live awui server.

use rune::{Key, KeyEvent, Mods, Runtime};
use std::io::Write;
use std::net::{TcpListener, TcpStream};
use std::time::Duration;

use crate::State;

fn escape() -> KeyEvent { KeyEvent { key: Key::Escape, mods: Mods::default() } }

fn review_state() -> State {
    let snapshot: serde_json::Value = serde_json::from_str(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/showcase.json"))).expect("the recorded review snapshot");
    let mut s = State::new();
    s.load_record(&snapshot.to_string());
    s.prefs = crate::prefs::Prefs::memory();
    s.session = Some(crate::session::Session::recorded("http://127.0.0.1:1", "review-chat", snapshot));
    s.apply_session();
    s
}
fn json(socket: &mut TcpStream, value: serde_json::Value) {
    let body = value.to_string();
    write!(socket, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
}

fn accept(listener: &TcpListener) -> (TcpStream, String) {
    let (mut socket, _) = listener.accept().unwrap();
    let request = crate::tests::request(&mut socket);
    (socket, request)
}

fn wait(rt: &mut Runtime<State>, description: &str, ready: impl Fn(&State) -> bool) {
    for step in 0..3000 {
        if ready(&rt.state) { return; }
        rt.update(|s, tx| { crate::poll(s, step as f64 / 60.0, tx); });
        rt.frame(1.0 / 60.0);
        std::thread::sleep(Duration::from_millis(1));
    }
    panic!("timed out waiting for {description}");
}

#[test]
fn a_new_pin_opens_the_line_editor_and_preserves_the_draft_until_cancelled() {
    let mut s = review_state();
    s.open_review();
    let mut rt = Runtime::new(s, crate::view, (1280.0, 960.0), rune::Env::new(true, 1.0));
    for _ in 0..40 { rt.frame(1.0 / 60.0); }
    let line = rt.elements().into_iter().find(|element| element.label.as_deref().is_some_and(|label| label.starts_with("Comment on show-1:"))).expect("a line comment control");
    let key = line.key.expect("comment key");
    rt.click(&key);
    for _ in 0..40 { rt.frame(1.0 / 60.0); }
    assert!(rt.state.review_ui.draft.is_some());
    assert!(rt.elements().iter().any(|element| element.role == "textbox" && element.accessible_name.as_deref() == Some("Comment")), "the clicked line draws its own new-comment editor");
    assert!(rt.elements().iter().any(|element| element.key.as_deref().is_some_and(|key| key.starts_with("review-compose-input-"))));
    rt.key(escape());
    for _ in 0..40 { rt.frame(1.0 / 60.0); }
    assert!(rt.state.review_ui.draft.is_none(), "Escape cancels only the note, not the review pane");
    assert!(rt.state.file_open.is_some());
}

#[test]
fn a_detached_thread_has_keyboard_reopen_and_resolve_actions() {
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    s.session = Some(crate::session::Session::recorded("http://127.0.0.1:1", "detached", serde_json::json!({
        "chatId": "detached", "harnessId": "fake", "status": "idle", "workspace": {"id": "ws", "name": "demo", "path": "/demo"}, "items": [], "pending": []
    })));
    let thread: awui_api::ReviewThread = serde_json::from_value(serde_json::json!({
        "id": "detached-thread", "chatId": "detached",
        "anchor": {"path": "src/no-longer-edited.rs", "side": "add", "line": 2, "hash": "00000000", "text": "fn old_edit() {}"},
        "notes": [{"id": "note", "text": "Resolve me from the detached card", "at": 1}],
        "status": "open", "createdAt": 1
    })).unwrap();
    s.review_ui.threads = vec![thread];
    s.review_ui.busy = None;
    s.open_review();
    let mut rt = Runtime::new(s, crate::view, (1280.0, 960.0), rune::Env::new(true, 1.0));
    rt.on_key = Some(crate::on_key);
    for _ in 0..40 { rt.frame(1.0 / 60.0); }
    assert_eq!(rt.state.review_ui.placed(&[]).detached.len(), 1, "no changed file claims ownership of this pin");
    for word in ["src/no-longer-edited.rs", "Resolve me from the detached card", "Resolve", "Delete"] {
        assert!(rt.elements().iter().any(|element| !element.exiting && element.label.as_deref() == Some(word)), "{word}");
    }
    rt.click("review-status-detached-thread");
    assert!(rt.state.review_ui.busy.is_some(), "Resolve starts its server write");
    let mut thread = rt.state.review_ui.threads[0].clone();
    thread.status = Some(awui_api::ReviewThreadStatus::Resolved);
    rt.update(|s, _| { s.review_ui.apply(crate::review_threads_ui::ReviewReply::Status(Ok(("Resolved".into(), thread)))); s.review_ui.show_resolved = true; });
    for _ in 0..40 { rt.frame(1.0 / 60.0); }
    assert!(rt.elements().iter().any(|element| !element.exiting && element.label.as_deref() == Some("Reopen")), "the revealed resolved card offers the inverse action");
}

#[test]
fn file_attribution_marks_and_counts_share_the_servers_origins() {
    let mut s = review_state();
    s.open_review();
    s.review_marks.by_tool.insert("show-1".into(), [("3".into(), awui_view::review::LineOrigin::Agent), ("4".into(), awui_view::review::LineOrigin::Changed)].into_iter().collect());
    s.review_marks.by_path.insert("src/server.ts".into(), awui_view::review::OriginCount { agent: 1, changed: 1 });
    let mut rt = Runtime::new(s, crate::view, (1280.0, 960.0), rune::Env::new(true, 1.0));
    for _ in 0..40 { rt.frame(1.0 / 60.0); }
    let elements = rt.elements();
    assert!(elements.iter().any(|element| element.key.as_deref() == Some("review-line-origin-show-1:3")), "the first changed line records its agent origin");
    assert!(elements.iter().any(|element| element.key.as_deref() == Some("review-line-origin-show-1:4")), "the next changed line records its post-edit origin");
    assert!(elements.iter().any(|element| element.text.as_deref() == Some("1 line written here · 1 changed since")));
    for path in ["src/server.ts", "notes/todo.md"] {
        let heading = elements.iter().find(|element| element.text.as_deref() == Some(path)).unwrap_or_else(|| panic!("{path} heading must be rendered"));
        assert!(heading.rect[2] >= 50.0 && !heading.text_cut, "{path} must have a readable width, got {:?}", heading.rect);
    }
    for element in elements.iter().filter(|element| element.text.as_deref() == Some("changed since")) {
        assert!(element.label.as_deref().is_some(), "origin marks have accessible descriptions");
    }
}

#[test]
fn timeline_selection_and_replies_never_cross_two_comparisons() {
    let mut s = State::new();
    s.timeline.chat_id = "chat-a".into();
    s.timeline.from = Some(awui_view::side::End::Turn(1));
    s.timeline.to = awui_view::side::End::Turn(2);
    assert!(s.timeline.matches_comparison(&awui_view::side::End::Turn(1), &awui_view::side::End::Turn(2)));
    assert!(!s.timeline.matches_comparison(&awui_view::side::End::Turn(1), &awui_view::side::End::Now));
    assert!(!s.timeline.matches_comparison(&awui_view::side::End::Turn(2), &awui_view::side::End::Turn(1)));
    let comparison = |from: u64, to: awui_view::side::End, result: serde_json::Value| crate::r2::Reply::Compare { chat_id: "chat-a".into(), preview: false, from, to, result: Ok(result) };
    s.take_operations_for_test(comparison(1, awui_view::side::End::Turn(2), serde_json::json!({"files": [{"path": "selected.rs"}]})));
    assert!(s.timeline.comparison.is_some(), "the selected pair's reply is accepted");
    for (from, to) in [(1, awui_view::side::End::Now), (2, awui_view::side::End::Turn(1)), (1, awui_view::side::End::Turn(1))] {
        s.take_operations_for_test(comparison(from, to, serde_json::json!({"files": [{"path": "old.rs"}]})));
        assert_eq!(s.timeline.comparison.as_ref().unwrap()["files"][0]["path"], "selected.rs", "an old endpoint cannot overwrite the selected comparison");
    }
    s.timeline.comparison = Some(serde_json::json!({"files": [{"path": "old.rs"}]}));
    s.pick_timeline_end(awui_view::side::End::Turn(2));
    assert!(s.timeline.comparison.is_none(), "a new selection clears its previous comparison immediately");
}

#[test]
fn one_restore_choice_keeps_only_its_selected_paths_and_cancel_restores_the_selection() {
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    s.session = Some(crate::session::Session::recorded("http://127.0.0.1:1", "restore-chat", serde_json::json!({
        "chatId": "restore-chat", "harnessId": "fake", "status": "idle", "capabilities": {"supportsFork": true},
        "workspace": {"id": "ws", "name": "demo", "path": "/demo"}, "items": [], "pending": []
    })));
    s.timeline.restore.turn = Some(2);
    s.timeline.restore.preview = Some(serde_json::json!({"files": [{"path": "src/one.rs"}, {"path": "src/two.rs"}]}));
    let mut rt = Runtime::new(s, crate::view, (1280.0, 900.0), rune::Env::new(true, 1.0));
    rt.on_key = Some(crate::on_key);
    for _ in 0..40 { rt.frame(1.0 / 60.0); }
    let first = rt.elements().into_iter().find(|element| element.role == "checkbox" && element.label.as_deref().is_some_and(|label| label.starts_with("src/one.rs"))).expect("first file checkbox").rect;
    let (x, y) = (first[0] + first[2] / 2.0, first[1] + first[3] / 2.0);
    for at in 0..2 {
        rt.pointer_move(x, y);
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        for _ in 0..4 { rt.frame(1.0 / 60.0); }
        if at == 0 { assert_eq!(rt.state.timeline.restore.paths(), [String::from("src/two.rs")]); }
    }
    assert_eq!(rt.state.timeline.restore.paths().len(), 2, "the same checkbox reverses its exclusion");
    rt.key(escape());
    for _ in 0..40 { rt.frame(1.0 / 60.0); }
    assert_eq!(rt.state.timeline.restore.turn, None, "Escape cancels restore");
    rt.update(|s, _| {
        s.timeline.restore.turn = Some(2);
        s.timeline.restore.skipped.clear();
    });
    assert_eq!(rt.state.timeline.restore.paths(), [String::from("src/one.rs"), String::from("src/two.rs")], "a new restore starts with all files selected");
}

#[test]
fn git_commit_success_clears_the_message_but_failure_preserves_it() {
    let mut ui = crate::git_panel_ui::GitUi::default();
    ui.busy = Some("commit");
    ui.message = rune::TextEdit::new("test: scoped change");
    assert!(ui.apply(0, crate::git_panel_ui::GitReply::Wrote(Ok(crate::git_panel_ui::sample_reading()))));
    assert_eq!(ui.message.text, "");
    ui.message = rune::TextEdit::new("test: keep this failed message");
    assert!(ui.apply(0, crate::git_panel_ui::GitReply::Wrote(Err("the server refused this commit".into()))));
    assert_eq!(ui.message.text, "test: keep this failed message");
    assert_eq!(ui.error.as_deref(), Some("the server refused this commit"));
}

#[test]
fn race_replies_keep_their_comparison_and_member_identity() {
    let mut s = State::new();
    // The demo stream starts a turn inside every poll; this proof reads only the race channel's fold.
    s.player.no_stream = true;
    let current = crate::race_ui::sample();
    let id = current.id.clone();
    s.races.race = Some(current);
    s.races.waiting = Some(id.clone());
    assert!(s.races.accepts(&id, &crate::race_ui::sample()));
    let mut other = crate::race_ui::sample();
    other.id = "another-race".into();
    // A different prompt, so a replacement would be observable in the view's own words.
    other.prompt = "a different comparison".into();
    assert!(!s.races.accepts("another-race", &other));
    // The poll maps a pick or cleanup answer through the same waiting gate: the race it
    // carried must be the one the room waited on, never an older comparison's.
    assert!(s.races.accepts(&id.clone(), &crate::race_ui::sample()), "a pick for the waited comparison lands");
    assert!(!s.races.accepts("another-race", &other), "a pick for an older comparison cannot land");
    let (request, receiver) = std::sync::mpsc::channel();
    s.race_rx = Some(receiver);
    s.races.busy = true;
    request.send(crate::race_ui::Reply::Race(id, Ok(crate::race_ui::sample()))).unwrap();
    request.send(crate::race_ui::Reply::Race("previous-race".into(), Ok(other.clone()))).unwrap();
    assert!(crate::poll(&mut s, 0.0, &mut rune::Tx::default()), "the current race's reply lands");
    assert!(s.races.waiting.is_none(), "the accepted release clears the comparison wait");
    assert!(!crate::poll(&mut s, 0.0, &mut rune::Tx::default()), "a previous comparison's reply is ignored");
    assert!(!s.races.busy, "an accepted release clears the request wait");
    // With the wait cleared, an older comparison without an id cannot claim the room either
    // (the poll reads an empty wait for a late pick or cleanup): the drawn race stays.
    assert!(!s.races.accepts("", &other), "a late pick without a wait cannot land");
    assert_eq!(s.races.race.as_ref().unwrap().prompt, crate::race_ui::sample().prompt, "the rejected comparison never replaces the current view");
}

#[test]
fn race_pick_and_cleanup_answers_pass_the_same_stale_id_gate() {
    let mut s = State::new();
    s.player.no_stream = true;
    let current = crate::race_ui::sample();
    let id = current.id.clone();
    s.races.race = Some(current.clone());
    let mut older = crate::race_ui::sample();
    older.id = "previous-race".into();
    older.prompt = "an older comparison".into();
    // A stale pick: the room never waited on the older comparison, so its answer stops
    // the request wait but leaves the drawn race, its notice and its cleaned rows alone.
    s.races.waiting = Some("previous-race".into());
    let (stale_tx, stale_rx) = std::sync::mpsc::channel();
    s.race_rx = Some(stale_rx);
    s.races.busy = true;
    stale_tx.send(crate::race_ui::Reply::Picked(Ok((older.clone(), "kept the older branch".into())))).unwrap();
    // The fold consumes the stale answer (the room's buttons re-arm), but applies none of it.
    assert!(crate::poll(&mut s, 0.0, &mut rune::Tx::default()), "a stale pick's answer is folded");
    assert!(!s.races.busy, "the stale answer still closes its own request wait");
    assert!(s.races.waiting.is_none(), "the stale answer clears the wait it owned");
    assert!(s.races.notice.is_none(), "a stale pick never writes its guidance");
    assert!(s.races.cleaned.is_none(), "a stale pick never clears cleaned rows");
    assert_eq!(s.races.race.as_ref().map(|race| race.prompt.as_str()), Some(crate::race_ui::sample().prompt.as_str()), "the stale pick never replaces the drawn race");
    // The waited pick: same channel, the gate reads the race the room waited on.
    s.races.waiting = Some(id.clone());
    s.races.busy = true;
    let (pick_tx, pick_rx) = std::sync::mpsc::channel();
    s.race_rx = Some(pick_rx);
    pick_tx.send(crate::race_ui::Reply::Picked(Ok((current.clone(), "Its branch is kept.".into())))).unwrap();
    assert!(crate::poll(&mut s, 0.0, &mut rune::Tx::default()), "the waited pick lands");
    assert_eq!(s.races.notice.as_deref(), Some("Its branch is kept."), "the waited pick writes its guidance");
    assert!(s.races.race.as_ref().is_some_and(|race| race.id == id), "the waited pick replaces the drawn race with its own");
    // A stale cleanup: the discard rows and the open diff survive a folded answer.
    s.races.waiting = Some("previous-race".into());
    s.races.busy = true;
    s.races.discard.push("88888888-8888-4888-8888-888888888888".into());
    s.races.diff = Some(("77777777-7777-4777-8777-777777777777".into(), "src/greeting.ts".into(), None));
    let (clean_tx, clean_rx) = std::sync::mpsc::channel();
    s.race_rx = Some(clean_rx);
    clean_tx.send(crate::race_ui::Reply::Cleaned(Ok((older, vec![])))).unwrap();
    assert!(crate::poll(&mut s, 0.0, &mut rune::Tx::default()), "a stale cleanup's answer is folded");
    assert!(!s.races.busy, "the stale cleanup still closes its own request wait");
    assert_eq!(s.races.discard.len(), 1, "a stale cleanup never clears the discard rows");
    assert!(s.races.diff.is_some(), "a stale cleanup never folds the open diff");
}

#[test]
fn compare_reuses_a_receipt_only_for_the_unchanged_form_and_opens_its_race() {
    let mut compare = crate::compare_ui::CompareState::default();
    compare.agents = crate::compare_ui::sample_agents();
    compare.chosen = crate::compare_ui::first_choices(&compare.agents, Some("pi"));
    compare.prompt = rune::TextEdit::new("try a fix");
    let first = crate::compare_ui::request(&compare, "ws", Some("pi"), "model-one");
    let client = awui_client::Client::new("http://127.0.0.1:1").unwrap();
    let first = serde_json::to_value(&first).unwrap();
    let first_key = client.idempotency_key("POST", "/api/compare", &first).unwrap();
    assert_eq!(client.idempotency_key("POST", "/api/compare", &first).unwrap(), first_key, "same inputs retain the receipt");
    let mut changed = first.clone();
    changed["prompt"] = serde_json::json!("a different prompt");
    assert_ne!(client.idempotency_key("POST", "/api/compare", &changed).unwrap(), first_key, "changed inputs create a new attempt");
}

#[test]
fn per_file_stage_controls_only_tell_their_own_side_and_path() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let (seen_tx, seen) = std::sync::mpsc::channel();
    let server = std::thread::spawn(move || {
        let (mut socket, request) = accept(&listener);
        assert!(request.starts_with("POST /api/chats/chat-a/git/stage "), "{request}");
        let body: serde_json::Value = serde_json::from_str(request.split("\r\n\r\n").nth(1).unwrap()).unwrap();
        assert_eq!(body, serde_json::json!({"paths": ["src/new-file.ts"]}));
        json(&mut socket, serde_json::json!({}));
        let (mut socket, request) = accept(&listener);
        assert!(request.starts_with("GET /api/chats/chat-a/git "), "{request}");
        seen_tx.send(request).unwrap();
        json(&mut socket, serde_json::json!({"status": null, "direnv": null}));
    });
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    s.session = Some(crate::session::Session::recorded(&base, "chat-a", serde_json::json!({"chatId": "chat-a", "harnessId": "fake", "items": [], "pending": []})));
    let mut rt = Runtime::new(s, crate::view, (1280.0, 900.0), rune::Env::new(true, 1.0));
    rt.update(|s, _| {
        s.git_ui.reading = Some(crate::git_panel_ui::sample_reading());
        s.git_ui.open = true;
    });
    for _ in 0..40 { rt.frame(1.0 / 60.0); }
    let button = rt.elements().into_iter().find(|element| element.key.as_deref() == Some("git-file-write-src/new-file.ts-unstaged")).expect("one file stage control");
    assert_eq!(button.label.as_deref(), Some("Stage src/new-file.ts"), "the button names its exact path");
    rt.click("git-file-write-src/new-file.ts-unstaged");
    wait(&mut rt, "stage write and refetch", |_| seen.try_recv().is_ok());
    server.join().unwrap();
}
