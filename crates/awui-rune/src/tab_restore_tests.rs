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
