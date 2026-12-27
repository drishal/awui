//! Runtime proof for CHAT-07a slice 1: a delegation's run rows expand to the
//! brief, activity, answer and model, and Open transcript opens the run's own
//! sheet (`Subagents.tsx`'s `RunRow` + `TranscriptPanel`).

use rune::Runtime;

use crate::State;

const RECORD: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/subagents.json"));

fn by_key<'a>(elements: &'a [rune::ElementInfo], key: &str) -> &'a rune::ElementInfo {
    elements.iter().find(|e| e.key.as_deref() == Some(key)).unwrap_or_else(|| panic!("{key} is drawn"))
}

fn any_text<'a>(elements: &'a [rune::ElementInfo], needle: &str) -> Option<&'a rune::ElementInfo> {
    elements.iter().find(|e| e.text.as_deref().is_some_and(|text| text.contains(needle)))
}

/// The recorded delegation, its process card and agents block open, in a tall window.
fn runtime(width: f32) -> Runtime<State> {
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    s.load_record(RECORD);
    for turn in &s.turns {
        if let Some(process) = &turn.process {
            s.open.insert(format!("proc-{}", process.id));
        }
    }
    s.open.insert("agents-fake-subagents".to_string());
    crate::fold_give::stepped(Runtime::new(s, crate::view, (width, 1800.0), rune::Env::new(true, 1.0)))
}

#[test]
fn run_row_expands_to_brief_answer_model_and_transcript() {
    let mut rt = runtime(1280.0);
    rt.frame(0.0);
    rt.frame(0.0);
    let elements = rt.elements();
    assert_eq!(by_key(&elements, "agents-title").text.as_deref(), Some("Parallel · 2 agents"));
    assert_eq!(by_key(&elements, "agents-done").text.as_deref(), Some("2/2 done"));
    assert_eq!(by_key(&elements, "run-task").text.as_deref(), Some("Find where the server starts listening."));
    assert_eq!(by_key(&elements, "run-meta").text.as_deref(), Some("1 tool · 2.3k tok · 1s · $0.0012"));
    // Closed, a run shows none of its body.
    assert!(!elements.iter().any(|e| e.key.as_deref() == Some("run-brief")), "the brief waits behind the row");

    rt.click("run-fake-subagents-0-head");
    assert!(rt.state.open.contains("run-fake-subagents-0"), "the click opens the run");
    // The fold springs open over ~0.5 s; step through it so its contents are laid out.
    for t in [0.0, 0.25, 0.5, 1.0] { rt.frame(t); }
    let elements = rt.elements();
    assert!(elements.iter().any(|e| e.key.as_deref() == Some("run-brief")), "brief box drawn after click; run keys={:?}", elements.iter().filter_map(|e| e.key.as_deref()).filter(|k| k.contains("run")).collect::<Vec<_>>());
    assert_eq!(by_text(&elements, "BRIEF"), "BRIEF");
    assert_eq!(by_text(&elements, "ANSWER"), "ANSWER");
    assert!(any_text(&elements, "Find where the server starts listening.").is_some(), "the full brief is drawn");
    assert!(any_text(&elements, "listen(port, host)").is_some(), "the answer is drawn");
    assert_eq!(by_key(&elements, "run-model").text.as_deref(), Some("fake/echo"));
    // The opened body's labels sit on the agent chip's column, and the head's facts
    // end on the brief box's right edge (both on the row's 12 px right inset).
    let chip = by_key(&elements, "run-agent");
    let label = by_key(&elements, "run-brief-label");
    assert!((label.rect[0] - chip.rect[0]).abs() <= 1.5, "brief label starts on the chip column: label {} chip {}", label.rect[0], chip.rect[0]);
    let meta = by_key(&elements, "run-meta");
    let brief = by_key(&elements, "run-brief");
    let chev = by_key(&elements, "run-fake-subagents-0-chev");
    assert!(((meta.rect[0] + meta.rect[2]) - (brief.rect[0] + brief.rect[2] - chev.rect[2] - 8.0)).abs() <= 2.0, "facts end one chevron slot inside the brief box's right edge");
    let button = by_key(&elements, "btn-run-0-transcript");
    assert_eq!(button.label.as_deref(), Some("Open transcript"));

    // Opening the transcript asks for run 0 of this call, under the chat's own id; with no
    // server answering here the sheet still opens (its read fails honestly) as the agent.
    rt.state.session = Some(awui_view::session::Session::recorded("http://127.0.0.1:9", "chat-1", serde_json::json!({
        "chatId": "chat-1", "harnessId": "fake", "status": "idle", "title": "subagents", "items": [], "pending": [], "capabilities": {}, "config": {},
        "workspace": {"id": "ws", "path": "/workspace/demo", "name": "demo"}
    })));
    rt.click("btn-run-0-transcript");
    rt.frame(0.0);
    let panel = rt.state.agent_panel.as_ref().expect("the transcript sheet opened");
    assert_eq!(panel.run_id, "0");
    assert_eq!(panel.tool_id, "fake-subagents");
    assert_eq!(panel.title, "scout");
}

fn by_text<'a>(elements: &'a [rune::ElementInfo], text: &str) -> &'a str {
    elements.iter().find(|e| e.text.as_deref() == Some(text)).unwrap_or_else(|| panic!("\"{text}\" is drawn")).text.as_deref().unwrap()
}

#[test]
fn running_run_shows_its_activity_line_and_doing_now() {
    // The recorded runs are done; make the first one run, with activity, in the typed record.
    fn run_with_activity() -> Runtime<State> {
        let mut s = State::new();
        s.prefs = crate::prefs::Prefs::memory();
        s.load_record(RECORD);
        for turn in s.source.iter_mut() {
            for item in turn.process.iter_mut().chain(turn.work_after.iter_mut()) {
                if let awui_view::turns::ChatItem::Tool(tool) = item {
                    if let Some(runs) = tool.extra.get_mut("subagents").and_then(|info| info.get_mut("runs")).and_then(|runs| runs.as_array_mut()) {
                        runs[0]["status"] = "running".into();
                        runs[0]["activity"] = serde_json::json!(["read src/server.ts", "grep listen"]);
                    }
                }
            }
        }
        for turn in &s.turns {
            if let Some(process) = &turn.process {
                s.open.insert(format!("proc-{}", process.id));
            }
        }
        s.open.insert("agents-fake-subagents".to_string());
        s.open.insert("run-fake-subagents-0".to_string());
        crate::fold_give::stepped(Runtime::new(s, crate::view, (1280.0, 1800.0), rune::Env::new(true, 1.0)))
    }
    let mut rt = run_with_activity();
    rt.frame(0.0);
    rt.frame(0.0);
    let elements = rt.elements();
    // The latest activity sits under the row, before it is opened.
    assert_eq!(by_key(&elements, "run-activity-text").text.as_deref(), Some("grep listen"));
    assert_eq!(by_text(&elements, "DOING NOW"), "DOING NOW");
    assert_eq!(by_key(&elements, "run-step-0").text.as_deref(), Some("read src/server.ts"));
    assert_eq!(by_key(&elements, "run-step-1").text.as_deref(), Some("grep listen"));
    // The activity line starts on the task's column (row inset 10 + status 16 + gap 8), not the edge.
    let activity = by_key(&elements, "run-activity-dot");
    assert!(activity.rect[0] >= 30.0, "activity dot inset: {}", activity.rect[0]);
}

#[test]
fn transcript_sheet_draws_the_runs_turns_and_escape_closes_it() {
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    s.player.no_stream = true;
    let items = serde_json::json!({"items":[
        {"kind":"user","id":"u1","text":"Find where the server starts.\n\nReport the file and line."},
        {"kind":"assistant","id":"a1","text":"`src/server.ts:13` calls `listen(port, host)`."},
    ]});
    let turns = awui_view::fold::fold(&items).turns;
    assert!(!turns.is_empty(), "the run's items fold to turns");
    s.agent_panel = Some(crate::agent_transcript_ui::Panel {
        chat_id: "chat-1".into(),
        tool_id: "fake-subagents".into(),
        run_id: "0".into(),
        title: "scout".into(),
        agent: "scout".into(),
        model: Some("fake/echo".into()),
        status: awui_view::subagent_words::RunStatus::Done,
        facts: vec!["1 tool".into()],
        turns,
        error: None,
        loading: false,
        fetched_at: 0.0, earlier: false, truncated: false, at: None, spot: None,
    });
    let mut rt = Runtime::new(s, crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
    rt.frame(0.0);
    rt.frame(0.0);
    let elements = rt.elements();
    assert_eq!(by_key(&elements, "run-panel-title").label.as_deref(), None);
    assert_eq!(by_text(&elements, "scout"), "scout");
    assert_eq!(by_key(&elements, "run-panel-facts").text.as_deref(), Some("fake/echo · 1 tool"));
    assert_eq!(by_text(&elements, "BRIEF"), "BRIEF");
    assert!(any_text(&elements, "Find where the server starts.").is_some(), "the brief is in the sheet");
    assert!(any_text(&elements, "listen(port, host)").is_some(), "the answer is in the sheet");
    // The sheet's right edge is the window's edge; its left edge leaves the chat visible.
    let sheet = by_key(&elements, "run-panel-sheet");
    assert!((sheet.rect[0] + sheet.rect[2] - 1280.0).abs() <= 2.0, "sheet closes the window's edge: {sheet:?}");
    assert!(sheet.rect[0] > 400.0, "sheet is a side panel, not the whole window");
    assert!(crate::agent_transcript_ui::key(&mut rt.state, &rune::Key::Escape), "Escape closes the sheet");
    assert!(rt.state.agent_panel.is_none(), "the sheet is gone");
}

#[test]
fn at_phone_width_the_done_count_and_facts_drop_under_their_rows() {
    let mut rt = runtime(390.0);
    rt.frame(0.0);
    rt.frame(0.0);
    let elements = rt.elements();
    let title = by_key(&elements, "agents-title");
    let done_line = by_key(&elements, "agents-done-line");
    assert!(done_line.rect[1] >= title.rect[1] + title.rect[3] - 1.0, "the count sits under the title at 390");
    let task = by_key(&elements, "run-task");
    let facts = by_key(&elements, "run-facts-line");
    assert!(facts.rect[1] >= task.rect[1] + task.rect[3] - 1.0, "the run facts sit under the task at 390");
    // The facts start on the chip/brief column, not right-aligned under the chevron.
    let facts_text = by_key(&elements, "run-meta");
    let chip = by_key(&elements, "run-agent");
    assert!((facts_text.rect[0] - chip.rect[0]).abs() <= 1.5, "facts start on the chip column: facts {} chip {}", facts_text.rect[0], chip.rect[0]);
    assert!(facts_text.rect[0] + facts_text.rect[2] <= 390.0 - 12.0 + 1.5, "facts ellipsise inside the right inset");
    // Nothing runs past the phone width.
    for element in &elements {
        assert!(element.rect[0] + element.rect[2] <= 392.0, "no overflow past 390: {:?} {:?}", element.key, element.rect);
    }
}
