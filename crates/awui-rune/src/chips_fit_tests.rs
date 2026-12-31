//! Composer chip labels and the terminal pane's fit, proved through the real Rune runtime: the model
//! and effort words stay present and legible as the chat column narrows (390 px phone, ~570 px beside
//! the terminal pane, ~890 px with the pane open on a wide window), and the terminal's grid follows
//! the pane width it is drawn at.
use super::*;
use rune::Runtime;

const LONG_MODEL: &str = "deepseek-v4.1-flash-experimental-long-name";

fn runtime(mut s: State, width: f32, height: f32) -> Runtime<State> {
    s.player.no_stream = true;
    s.settings_kicked = true;
    let mut rt = Runtime::new(s, crate::view, (width, height), rune::Env::new(true, 1.0));
    rt.poll = Some(crate::poll);
    rt
}

/// Frames until the layout memos the tier reads (`centre`) have converged.
fn settle(rt: &mut Runtime<State>) {
    rt.frame(0.0);
    for _ in 0..40 {
        rt.frame(1.0 / 120.0);
    }
}

fn rect(rt: &Runtime<State>, key: &str) -> [f32; 4] {
    rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key)).map(|e| e.rect).unwrap_or_else(|| panic!("{key} has no layout"))
}

/// The laid-out text inside one chip segment: present, visible, and wide enough to name its choice.
fn chip_text(rt: &Runtime<State>, chip_key: &str) -> (String, f32, bool) {
    let chip = rect(rt, chip_key);
    let inside = |r: [f32; 4]| r[0] >= chip[0] - 0.5 && r[1] >= chip[1] - 0.5 && r[0] + r[2] <= chip[0] + chip[2] + 0.5 && r[1] + r[3] <= chip[1] + chip[3] + 0.5;
    let found = rt.elements().into_iter().find(|e| e.text.is_some() && inside(e.rect));
    let e = found.unwrap_or_else(|| panic!("no text inside {chip_key} (chip rect {chip:?})"));
    (e.text.unwrap_or_default(), e.rect[2], e.opacity > 0.0 && !e.exiting)
}

/// A recorded chat (long model name forced) with roles and a permission mode, so the group draws all
/// three segments the narrow tiers are allowed to spend.
fn chat_state() -> State {
    let mut s = State::new();
    s.session = Some(crate::session::Session::recorded("http://127.0.0.1:1", "chips", serde_json::json!({
        "chatId": "chips", "harnessId": "fake", "status": "idle", "title": "chips",
        "items": [], "pending": [], "capabilities": {"supportsAgentSelection": true, "supportsPermissionMode": true},
        "config": {"model": LONG_MODEL, "models": [{"key": LONG_MODEL, "provider": "fake", "id": LONG_MODEL, "name": LONG_MODEL, "providerName": "Fake"}], "permissionMode": "default", "permissionModes": [{"id": "default", "label": "Ask first"}]},
        "workspace": {"id": "ws", "path": "/workspace/demo", "name": "demo"}
    })));
    s.model = LONG_MODEL.to_string();
    s
}

/// The layout-terminal scene's chat: the showcase record with the terminal pane open (sample shell).
fn terminal_state() -> State {
    crate::code_ui::set_pane_width_kind("terminal", None);
    let mut s = State::new();
    s.load_record(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/showcase.json")));
    s.prefs = prefs::Prefs::memory();
    s.sidebar_pref = Some(true);
    s.model = LONG_MODEL.to_string();
    s.open_terminal();
    s
}

fn assert_chip_words(rt: &Runtime<State>, at: &str) {
    let (model, model_w, model_visible) = chip_text(rt, "model-chip");
    assert!(model_visible, "model word invisible at {at}");
    assert!(model.contains("deepseek"), "model word {model:?} names no model at {at}");
    assert!(model_w >= 48.0, "model word is {model_w} px wide at {at} (the 52 px ellipsis floor)");
    let (effort, effort_w, effort_visible) = chip_text(rt, "effort-chip");
    assert!(effort_visible, "effort word invisible at {at}");
    assert_eq!(effort, "Medium", "the effort keeps its whole title word at {at}");
    assert!(effort_w >= 30.0, "effort word is {effort_w} px wide at {at}");
}

#[test]
fn the_chips_keep_their_words_at_the_phone_width() {
    let mut rt = runtime(chat_state(), 390.0, 844.0);
    settle(&mut rt);
    assert_chip_words(&rt, "390 px");
    // The agent chip collapses to its mark before the model gives way: no words, still a chip.
    let agent = rect(&rt, "agent-chip");
    let agent_words: Vec<String> = rt.elements().into_iter().filter(|e| e.text.is_some() && e.rect[2] >= 20.0 && e.rect[0] >= agent[0] - 0.5 && e.rect[0] + e.rect[2] <= agent[0] + agent[2] + 0.5 && e.rect[1] >= agent[1] - 0.5 && e.rect[1] + e.rect[3] <= agent[1] + agent[3] + 0.5).map(|e| e.text.unwrap_or_default()).collect();
    assert!(agent_words.is_empty(), "agent words still draw at 390 px: {agent_words:?}");
    assert!(agent[2] < 70.0, "agent segment is {} px wide at 390 px", agent[2]);
    // And the whole bar still fits inside the card.
    let (send, card) = (rect(&rt, "composer-send"), rect(&rt, "composer-card"));
    assert!(send[0] + send[2] <= card[0] + card[2] - 14.0, "send {:?} leaves the card {:?}", send, card);
}

/// A working chat's Queue pill has fixed content. Its spacer can shrink enough
/// for that content to push Stop flush with the composer's rounded border.
/// The fixed-content pill used to push Stop flush with the rounded edge.
#[test]
fn the_working_controls_do_not_push_stop_out_of_the_phone_card() {
    let mut s = chat_state();
    s.working = true;
    s.fixture_steer = true;
    s.session = Some(crate::session::Session::recorded("http://127.0.0.1:1", "chips", serde_json::json!({
        "chatId": "chips", "harnessId": "fake", "status": "running", "title": "chips",
        "items": [], "pending": [], "capabilities": {"supportsAgentSelection": true, "supportsPermissionMode": true, "supportsSteer": true, "supportsFollowUp": true},
        "config": {"model": LONG_MODEL, "models": [{"key": LONG_MODEL, "provider": "fake", "id": LONG_MODEL, "name": LONG_MODEL, "providerName": "Fake"}], "permissionMode": "default", "permissionModes": [{"id": "default", "label": "Ask first"}]},
        "workspace": {"id": "ws", "path": "/workspace/demo", "name": "demo"}
    })));
    s.draft = rune::TextEdit::new("Continue after the current turn");
    let mut rt = runtime(s, 390.0, 844.0);
    settle(&mut rt);
    let (send, card) = (rect(&rt, "composer-send"), rect(&rt, "composer-card"));
    assert!(send[0] + send[2] <= card[0] + card[2] - 14.0, "Stop {:?} leaves the working phone card {:?}", send, card);
}

#[test]
fn the_chips_keep_their_words_beside_the_terminal_pane() {
    // 1280 px with the sidebar and terminal open: the chat column is ~570 px (tier 3), the width at
    // which the labels used to vanish in the rail lane's still.
    let mut rt = runtime(terminal_state(), 1280.0, 800.0);
    settle(&mut rt);
    let centre = rect(&rt, "centre");
    assert!(centre[2] < 740.0, "expected a narrow chat column, centre is {} px", centre[2]);
    assert_chip_words(&rt, "1280 px beside the terminal");
}

#[test]
fn the_chips_keep_their_words_at_a_nine_hundred_px_chat_column() {
    let mut rt = runtime(terminal_state(), 1600.0, 800.0);
    settle(&mut rt);
    let centre = rect(&rt, "centre");
    assert!(centre[2] > 700.0 && centre[2] < 1100.0, "~900 px chat column expected, centre is {} px", centre[2]);
    assert_chip_words(&rt, "a ~900 px chat column");
}

fn grid_at(rt: &Runtime<State>) -> (u16, u16) {
    let grid = rt.state.term.grid.as_ref().expect("the terminal grid");
    (grid.cols, grid.rows)
}

#[test]
fn the_terminal_grid_follows_the_pane_width() {
    let mut rt = runtime(terminal_state(), 1280.0, 800.0);
    settle(&mut rt);
    let expect = crate::terminal_ui::cells_for(crate::code_ui::pane_width_kind("terminal"), 800.0);
    assert_eq!(grid_at(&rt), expect, "the grid matches the pane it was opened at, not a forced sample size");
    // The drawn grid sits inside the pane card, and the head names that same size.
    let (pane, drawn) = (rect(&rt, "terminal-pane"), rect(&rt, "term-grid"));
    assert!(drawn[0] + drawn[2] <= pane[0] + pane[2] + 0.5, "grid {:?} spills out of the pane {:?}", drawn, pane);
    assert!(drawn[1] + drawn[3] <= pane[1] + pane[3] + 0.5, "grid {:?} spills out of the pane {:?}", drawn, pane);
    let head = format!("{} \u{d7} {}", expect.0, expect.1);
    assert!(rt.elements().iter().any(|e| e.text.as_deref() == Some(head.as_str())), "the head never shows {head:?}");
    // Widen the pane: the grid recomputes to the new width.
    crate::code_ui::set_pane_width_kind("terminal", Some(560.0));
    settle(&mut rt);
    let wider = crate::terminal_ui::cells_for(crate::code_ui::pane_width_kind("terminal"), 800.0);
    assert!(wider.0 > expect.0, "a wider pane fits more columns: {expect:?} then {wider:?}");
    assert_eq!(grid_at(&rt), wider, "the grid follows the widened pane");
    // Narrow it back down: the grid gives columns up again instead of clipping.
    crate::code_ui::set_pane_width_kind("terminal", Some(340.0));
    settle(&mut rt);
    let narrower = crate::terminal_ui::cells_for(crate::code_ui::pane_width_kind("terminal"), 800.0);
    assert!(narrower.0 < wider.0, "a narrower pane fits fewer columns: {wider:?} then {narrower:?}");
    assert_eq!(grid_at(&rt), narrower, "the grid follows the narrowed pane");
    crate::code_ui::set_pane_width_kind("terminal", None);
}

#[test]
fn the_pty_resize_is_debounced_and_coalesced() {
    let server = crate::term::transport::tests::StandIn::start();
    let client = awui_client::Client::builder(&server.base).with_header("Cookie", "awui=private").build().unwrap();
    let handle = crate::term::transport::TermHandle::open(client.clone(), "project", 80, 24, None).unwrap();
    let mut term = crate::terminal_ui::TermState { handle: Some(handle), screen: Some(crate::term::screen::Screen::new(80, 24).unwrap()), size: (80, 24), pty_sent: (80, 24), ..Default::default() };
    assert!(term.fit(100, 30));
    assert_eq!(term.grid.as_ref().expect("grid").cols, 100, "the drawn grid resizes at once");
    assert!(!term.apply_due_pty_resize(), "no PTY resize goes out inside the debounce");
    assert!(term.fit(110, 30), "the drag's next size replaces the pending one");
    std::thread::sleep(std::time::Duration::from_millis(160));
    assert!(term.apply_due_pty_resize(), "the resting size goes out once the debounce settles");
    assert_eq!(term.pty_sent, (110, 30));
    assert_eq!(term.pty_pending, None, "the coalesced resize is spent");
    assert!(!term.apply_due_pty_resize(), "nothing is sent twice");
    // The queued resize reaching the wire is the transport's own tested path
    // (`transport::tests` asserts the POST); here the stand-in exits at once, which parks its
    // worker before any queued command can be read.
    client.terminal_close("project", "term").unwrap();
    let _requests = server.finish();
}

#[test]
fn the_terminal_grid_follows_the_window_height() {
    for height in [560.0, 1100.0] {
        let mut rt = runtime(terminal_state(), 1280.0, height);
        settle(&mut rt);
        let expect = crate::terminal_ui::cells_for(crate::code_ui::pane_width_kind("terminal"), height);
        assert_eq!(grid_at(&rt), expect, "the shell has the rows a {height} pt window shows");
    }
}
