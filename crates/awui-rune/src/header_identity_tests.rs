//! Runtime proofs for the chat header's identity facts (`header_ui`, `awui_view::header_identity`):
//! the status word's priority, the bot/memory/lineage/agent-status/viewers facts beside the
//! harness word, and the phone header's two lines — swept across window widths 320..1280 so no
//! width draws the crumb under a tool or a control outside the header.

use awui_view::session_groups::{AgentStatusLine, AgentStatusState, BotProfile, ProjectSession};
use rune::Runtime;

use crate::feed::{Row, RowState};
use crate::State;

fn runtime(s: State, width: f32, height: f32) -> Runtime<State> {
    let mut rt = Runtime::new(s, crate::view, (width, height), rune::Env::new(true, 1.0));
    rt.poll = Some(crate::poll);
    for _ in 0..4 {
        rt.frame(0.0);
    }
    rt
}

fn settle(rt: &mut Runtime<State>, frames: usize) {
    for _ in 0..frames {
        rt.frame(1.0 / 60.0);
    }
}

fn rect(rt: &Runtime<State>, key: &str) -> Option<[f32; 4]> {
    rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key) && !e.exiting).map(|e| e.rect)
}

fn has_text(rt: &Runtime<State>, want: &str) -> bool {
    rt.elements().iter().any(|e| e.text.as_deref() == Some(want))
}

fn overlaps(a: [f32; 4], b: [f32; 4]) -> bool {
    a[0] < b[0] + b[2] && b[0] < a[0] + a[2] && a[1] < b[1] + b[3] && b[1] < a[1] + a[3]
}

fn inside(inner: [f32; 4], outer: [f32; 4]) -> bool {
    inner[0] >= outer[0] - 0.5 && inner[1] >= outer[1] - 0.5 && inner[0] + inner[2] <= outer[0] + outer[2] + 0.5 && inner[1] + inner[3] <= outer[1] + outer[3] + 0.5
}

/// A recorded chat whose header has every identity fact to show: a bot thread with memory, a
/// delegating parent, an agent status line, three devices, and a compaction in flight.
fn identity_state() -> State {
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    s.sidebar_pref = Some(true);
    s.player.no_stream = true;
    let record = serde_json::json!({
        "chatId": "header-id", "sessionId": "fake:header-id", "harnessId": "fake",
        "status": "compacting", "title": "Header identity", "items": [], "pending": [],
        "capabilities": {}, "viewers": 3,
        "workspace": {"id": "ws", "name": "demo-workspace", "path": "/ws/demo"},
        "lineage": {"kind": "delegate", "taskId": "t1", "parentChatId": "parent-1", "parentTitle": "Fix the queue", "depth": 1}
    });
    s.session = Some(crate::session::Session::recorded("http://127.0.0.1:1", "header-id", record));
    s.tabs = vec!["Header identity".into()];
    let mut detail = ProjectSession::default();
    detail.id = "fake:header-id".into();
    detail.bot = Some("atlas".into());
    detail.agent_status = Some(AgentStatusLine { state: AgentStatusState::Blocked, comment: "waiting on CI".into(), at: 1 });
    s.rows = vec![Row {
        title: "Header identity".into(),
        subtitle: String::new(),
        time: String::new(),
        state: RowState::Idle,
        harness: "fake".into(),
        id: "fake:header-id".into(),
        live_chat: Some("header-id".into()),
        workspace: "ws".into(),
        harness_id: "fake".into(),
        handover: false,
        computer: None,
        detail: Some(detail),
    }];
    s.team.bots = Some(vec![BotProfile {
        id: "atlas".into(),
        name: "Atlas".into(),
        accent: Some("ok".into()),
        memory_enabled: Some(true),
        memory_bytes: Some(2048),
        ..Default::default()
    }]);
    s
}

/// The recorded fixture's stream thread keeps reporting its dead port as reconnecting; clear
/// the note it wrote so the header reads the snapshot's own state for the asserting frames.
fn calm(rt: &mut Runtime<State>) {
    rt.update(|s, _tx| {
        if let Some(session) = s.session.as_mut() {
            session.note.clear();
        }
    });
    settle(rt, 2);
}

#[test]
fn header_type_and_live_dot_match_the_web_values() {
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    crate::scene_header_order(&mut s);
    let mut rt = rune::Runtime::new(s, crate::view,(1680.0,900.0), rune::Env::new(true, 1.0));
    settle(&mut rt, 12);
    calm(&mut rt);
    // Facts and status dot assertions use already public element metadata.

    let title = rt.elements().into_iter().find(|e| e.text.as_deref() == Some("Review the header tools") && !e.exiting).map(|e| e.text_style.expect("title has a resolved font"));
    let desktop = title.expect("the desktop h1 draws");
    assert_eq!(desktop.size, 15.0);
    assert_eq!(desktop.line_height, 20.0);
    assert_eq!(desktop.weight, 600.0);
    // A fact has the web's 12px line and secondary weight.
    let fact_style = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("badge-harness")).map(|e| e.text_style.expect("a fact has a resolved font")).expect("agent fact style");
    assert_eq!(fact_style.size, 12.0);
    assert_eq!(fact_style.line_height, 20.0);
    assert_eq!(fact_style.weight, 400.0);
    let dot = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("dot") && e.path.contains("state/") && !e.exiting).expect("the active status dot");
    assert_eq!(dot.rect[2..], [6.0, 6.0]);
    rt.update(|s, _tx| {
        if let Some(session) = s.session.as_mut() { session.value["status"] = serde_json::json!("compacting"); }
    });
    settle(&mut rt, 4);
    let dot = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("dot") && e.path.contains("state/") && !e.exiting).expect("the active status dot after the status changes");
    assert!(dot.loop_phase.is_some(), "a working header swells its dot on the shared clock, not a rotating ray");
}

#[test]
fn the_desktop_header_shows_every_identity_fact_in_the_webs_order() {
    let mut rt = runtime(identity_state(), 1680.0, 900.0);
    settle(&mut rt, 12);
    calm(&mut rt);
    // The compacting word, not a bare "Working": the snapshot state keeps its own word.
    assert!(has_text(&rt, "Compacting"), "the status word says Compacting");
    // The harness word stands alone (no stub, no pill) at this width.
    assert!(has_text(&rt, "Fake"), "the harness word draws whole");
    // Bot glyph, its memory chip, the lineage chip, the agent's line, and the device count.
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("bot-glyph") && e.label.as_deref() == Some("Bot: Atlas")), "the bot glyph names its bot");
    assert!(has_text(&rt, "Memory · 2.0 KB"), "the memory chip says what memory holds");
    assert!(has_text(&rt, "Delegated by Fix the queue"), "the lineage chip names the parent");
    assert!(has_text(&rt, "blocked · waiting on CI"), "the agent status line reads as the agent wrote it");
    assert!(rect(&rt, "chat-viewers").is_some(), "the device count draws for three viewers");
    assert!(has_text(&rt, "3"), "the viewer count itself draws");
    // Their order on the row is the web's `.chat-sub` order.
    let status = rect(&rt, "state").expect("state row");
    let bot = rect(&rt, "bot-glyph").expect("bot glyph");
    let lineage = rect(&rt, "badge-lineage").expect("lineage chip");
    let viewers = rect(&rt, "chat-viewers").expect("viewers chip");
    assert!(status[0] < bot[0] && bot[0] < lineage[0] && lineage[0] < viewers[0], "status, bot, lineage, viewers in order: {status:?} {bot:?} {lineage:?} {viewers:?}");
}

#[test]
fn a_dropped_stream_says_offline_over_the_run() {
    let mut rt = runtime(identity_state(), 1680.0, 900.0);
    settle(&mut rt, 12);
    rt.update(|s, _tx| {
        if let Some(session) = s.session.as_mut() {
            session.note = "connection refused".into();
        }
    });
    settle(&mut rt, 2);
    assert!(has_text(&rt, "Offline"), "the header says Offline while the stream is down");
    assert!(!has_text(&rt, "Compacting"), "the run's word does not outrank the drop");
}

#[test]
fn the_phone_header_is_two_lines_and_drops_only_the_memory_chip() {
    let mut rt = runtime(identity_state(), 390.0, 800.0);
    settle(&mut rt, 16);
    calm(&mut rt);
    let header = rect(&rt, "chat-header").expect("header draws");
    assert!(header[3] > 44.0, "the two-line header is taller than one row: {header:?}");
    let title = rect(&rt, "header-title").expect("the title takes the first line");
    let line2 = rect(&rt, "breadcrumb").expect("the crumb and facts share the second line");
    assert!(title[1] + title[3] <= line2[1] + 0.5, "the title line sits above the facts line");
    // The second line starts under the title (where the web's crumb sits in its title block),
    // not under the header's edge or its lead buttons: the crumb row's own box still starts at
    // the header's padding, so its first word is what must align with the title.
    let crumb_word = rt
        .elements()
        .iter()
        .find(|e| e.text.as_deref() == Some("demo-workspace") && e.path.contains("breadcrumb"))
        .map(|e| e.rect)
        .expect("the project word draws on line 2");
    assert!((crumb_word[0] - title[0]).abs() < 0.6, "line 2 aligns under the title: crumb word {crumb_word:?} title {title:?}");
    // Whole words on the second line: project, state, harness — none cut to a stub.
    assert!(has_text(&rt, "demo-workspace"), "the project draws whole on the second line");
    assert!(has_text(&rt, "Compacting"), "the state word draws whole");
    assert!(has_text(&rt, "Fake"), "the harness word returns on the phone line");
    // The bot and its parent stay; memory is the one fact the phone line cannot hold.
    assert!(rect(&rt, "bot-glyph").is_some(), "the bot glyph stays on the phone line");
    assert!(rect(&rt, "badge-lineage").is_some(), "the lineage chip stays, capped");
    assert!(rect(&rt, "badge-memory").is_none(), "the memory chip gives way on the phone line");
    assert!(rect(&rt, "chat-agent-status").is_none(), "the agent line gives way under 1000px of header");
}

fn bar_word(rt: &Runtime<State>) -> Option<String> {
    rt.elements().iter().find(|e| e.key.as_deref() == Some("sb-connection")).and_then(|e| e.text.clone())
}

fn bar_state() -> State {
    let mut s = identity_state();
    s.appearance.show_status_bar = true;
    s
}

#[test]
fn the_status_bar_speaks_each_connection_state_plainly() {
    // Connected, with the project's folder name (not its whole path) beside it.
    let mut rt = runtime(bar_state(), 1280.0, 800.0);
    settle(&mut rt, 8);
    rt.update(|s, _tx| {
        if let Some(session) = s.session.as_mut() {
            session.live = true;
            session.note.clear();
        }
    });
    settle(&mut rt, 2);
    assert_eq!(bar_word(&rt).as_deref(), Some("Connected"));
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("sb-workspace") && e.text.as_deref() == Some("demo")), "the bar names the folder, not the path");
    // Still connecting: nothing has confirmed the stream yet.
    rt.update(|s, _tx| {
        if let Some(session) = s.session.as_mut() {
            session.live = false;
            session.note.clear();
        }
    });
    settle(&mut rt, 2);
    assert_eq!(bar_word(&rt).as_deref(), Some("Connecting"));
    // Given up: Disconnected, said plainly (not dressed as reconnecting).
    rt.update(|s, _tx| {
        if let Some(session) = s.session.as_mut() {
            session.live = false;
            session.note = "connection refused".into();
        }
    });
    settle(&mut rt, 2);
    assert_eq!(bar_word(&rt).as_deref(), Some("Disconnected"));
}

#[test]
fn the_status_bar_shows_the_room_instead_of_the_chat() {
    let mut s = bar_state();
    s.room_ui.view = true;
    s.room_ui.state = Some(awui_view::room_state::RoomState {
        room: serde_json::json!({"name": "Release room", "workspaceName": "awui", "members": []}),
        active_turn: Some(serde_json::json!({"state": "running"})),
        ..Default::default()
    });
    let mut rt = runtime(s, 1280.0, 800.0);
    settle(&mut rt, 12);
    assert_eq!(bar_word(&rt).as_deref(), Some("Connected"), "the room's stream is connected");
    assert!(has_text(&rt, "Release room · Working"), "the bar names the room and its turn state");
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("sb-workspace") && e.text.as_deref() == Some("awui")), "the room's workspace stands in the folder's place");
    // A failed room stream says Disconnected too.
    rt.update(|s, _tx| s.room_ui.stream_failed = Some("gone".into()));
    settle(&mut rt, 2);
    assert_eq!(bar_word(&rt).as_deref(), Some("Disconnected"));
}

#[test]
fn no_width_from_320_to_1280_overlaps_the_crumb_with_a_control_or_leaves_the_header() {
    for width in (320..=1280).step_by(40) {
        let mut s = identity_state();
        s.sidebar_pref = Some(false);
        let mut rt = runtime(s, width as f32, 800.0);
        settle(&mut rt, 16);
        let header = rect(&rt, "chat-header").unwrap_or_else(|| panic!("at {width}px the header draws"));
        let crumb = rect(&rt, "breadcrumb").unwrap_or_else(|| panic!("at {width}px the crumb draws"));
        assert!(inside(crumb, header), "at {width}px the crumb stays inside the header: crumb {crumb:?} header {header:?}");
        for key in ["review-chip", "head-tool-context", "head-tool-menu", "header-title", "state", "badge-harness", "bot-glyph", "badge-lineage", "chat-viewers"] {
            let Some(control) = rect(&rt, key) else { continue };
            assert!(inside(control, header), "at {width}px {key} stays inside the header: {control:?} in {header:?}");
        }
        // The crumb (with the facts inside it) never reaches across the tools that stand
        // beside or above it: on the one-line header that is x-disjoint, on the phone's two
        // lines it is the title line above the facts line.
        for key in ["review-chip", "head-tool-context", "head-tool-menu", "header-title"] {
            let Some(control) = rect(&rt, key) else { continue };
            assert!(!overlaps(crumb, control), "at {width}px the crumb never reaches {key}: crumb {crumb:?} control {control:?}");
        }
        // The two states of the header: one 44px row, or the phone's two lines.
        if rect(&rt, "header-line1").is_some() {
            assert!(header[3] > 44.0, "at {width}px the two-line header is taller: {header:?}");
        } else {
            assert!((header[3] - 44.0).abs() < 0.5, "at {width}px the one-line header keeps its height: {header:?}");
        }
    }
}
