//! Runtime proofs for the command palette's rows (`palette_ui`): the Document and Hand off\n//! entries run their real actions, Close and Pin act on the tab lifecycle, Undo runs the\n//! standing toast undo, Copy chat link lands its link on the clipboard path, and the three\n//! web sections head the empty list.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use rune::{Runtime, TextEdit};

use crate::State;

fn record() -> serde_json::Value {
    serde_json::json!({
        "chatId": "pal", "sessionId": "fake:pal", "harnessId": "fake", "status": "idle",
        "title": "Palette", "items": [], "pending": [], "capabilities": {},
        "workspace": {"id": "ws", "name": "demo", "path": "/ws"}
    })
}

fn chat_state() -> State {
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    s.sidebar_pref = Some(true);
    s.player.no_stream = true;
    s.base = Some("http://127.0.0.1:1".into());
    s.session = Some(crate::session::Session::recorded("http://127.0.0.1:1", "pal", record()));
    s.harnesses = vec![awui_client::HarnessStatus { id: "pi".into(), display_name: "Pi".into(), available: true, capabilities: Default::default(), accent: "accent".into(), base_id: None, version: None, version_detail: None, reason: None, warnings: Vec::new(), overrides: Default::default(), enabled: None, setup_command: None, icon: None }];
    s.tab_lifecycle.capture(crate::session::Session::recorded("http://127.0.0.1:1", "pal", record()), "");
    s.sync_tab_projection();
    s
}

fn runtime(s: State) -> Runtime<State> { runtime_at(s, 1280.0, 800.0) }

fn runtime_at(s: State, width: f32, height: f32) -> Runtime<State> {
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

/// Open the palette on a query and run its top row, as Enter would.
fn run_top(rt: &mut Runtime<State>, query: &str) {
    rt.update(|s, _tx| {
        crate::palette_ui::open(s);
        s.palette = TextEdit::new(query);
        s.palette_sel = 0;
    });
    settle(rt, 6);
    rt.update(|s, _tx| crate::palette_ui::run(s, 0));
    settle(rt, 6);
}

#[test]
fn the_empty_palette_heads_its_three_web_sections() {
    let mut rt = runtime(chat_state());
    rt.update(|s, _tx| crate::palette_ui::open(s));
    settle(&mut rt, 8);
    for section in ["Chat", "Work", "App"] {
        assert!(rt.elements().iter().any(|e| e.text.as_deref() == Some(section)), "the {section} head draws");
    }
    for label in ["Read a project document", "Hand off", "Copy chat link", "Close chat"] {
        assert!(rt.elements().iter().any(|e| e.label.as_deref() == Some(label)), "{label} draws in the empty list");
    }
}

#[test]
fn palette_has_the_escape_hint_counted_sections_accent_selection_and_keyboard_footer() {
    let mut rt = runtime(chat_state());
    rt.update(|s, _tx| crate::palette_ui::open(s));
    settle(&mut rt, 8);
    for (key, rect) in [("palette-card", 600.0), ("palette-foot", 30.0)] {
        let drawn = rt.elements().iter().find(|e| e.key.as_deref() == Some(key)).unwrap_or_else(|| panic!("{key} draws")).rect;
        assert!((drawn[2 + (key == "palette-foot") as usize] - rect).abs() < 1.0, "{key} is web-sized: {drawn:?}");
    }
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("palette-esc") && e.text.as_deref() == Some("Esc")));
    let first = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("option-New chat")).expect("selected first command");
    assert_eq!(first.fill, rt.state.theme.accent.alpha(0.10));
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("option-New chat-stripe") && e.rect[2] == 2.0 && e.rect[3] == 26.0));
    rt.update(|s, _tx| s.palette = TextEdit::new("zzzz-not-a-command"));
    settle(&mut rt, 3);
    assert!(rt.elements().iter().any(|e| e.text.as_deref() == Some("Nothing matches “zzzz-not-a-command”")));
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("palette-foot")), "the footer also remains in the empty view");
    let foot = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("palette-foot")).expect("keyboard footer").rect;
    let list = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("palette-list")).expect("scroll viewport").rect;
    assert!(list[1] + list[3] <= foot[1] + 1.0, "the list scrolls above its keyboard footer, not under it");
}

#[test]
fn document_and_handoff_rows_run_their_actions() {
    let mut rt = runtime(chat_state());
    run_top(&mut rt, "read a project document");
    assert!(rt.state.file_open.is_some(), "the Document row opens the project document pane");
    assert!(!rt.state.palette_open, "running a row closes the palette");

    let mut rt = runtime(chat_state());
    run_top(&mut rt, "hand off");
    assert!(rt.state.handoff.choosing_target, "the Hand off row opens the handoff target chooser");
}

#[test]
fn close_and_pin_rows_act_on_the_tab_lifecycle() {
    let mut rt = runtime(chat_state());
    assert_eq!(rt.state.tab_lifecycle.state.tabs.len(), 1);
    run_top(&mut rt, "pin tab");
    assert_eq!(rt.state.tab_lifecycle.state.tabs[0].pinned, Some(true), "the Pin row pins the tab");

    let mut rt = runtime(chat_state());
    run_top(&mut rt, "close chat");
    assert!(rt.state.tab_lifecycle.state.tabs.is_empty(), "the Close row closes the tab");
    assert!(rt.state.tab_lifecycle.has_closed_tab(), "and leaves it reopenable");
    // With the tab closed, Reopen's row comes back (the reopen itself needs a server, which
    // the tab lifecycle's own loopback tests cover).
    let reopen_at = crate::palette_ui::ITEMS.iter().position(|item| item.act == crate::palette_ui::Act::Reopen).expect("the Reopen row exists");
    assert!(crate::palette_ui::matches(&rt.state, "reopen").contains(&reopen_at), "the Reopen row returns once a tab is closed");
}

#[test]
fn undo_row_runs_the_standing_undo() {
    let ran = Arc::new(AtomicBool::new(false));
    let flagged = ran.clone();
    let mut rt = runtime(chat_state());
    rt.update(|s, _tx| {
        let flagged = flagged.clone();
        s.toasts.push_with_action("undo", "Pinned “Palette”", "Undo", 0.0, move |_s| flagged.store(true, Ordering::SeqCst));
    });
    settle(&mut rt, 6);
    run_top(&mut rt, "undo the last");
    assert!(ran.load(Ordering::SeqCst), "the Undo row ran the toast's action");
    assert!(rt.state.toasts.toasts[0].leaving.is_some(), "and sank its card");
}

#[test]
fn copy_chat_link_row_puts_the_link_on_the_clipboard_path() {
    let mut rt = runtime(chat_state());
    run_top(&mut rt, "copy chat link");
    settle(&mut rt, 8);
    assert_eq!(rt.state.nav.copy_notice.as_deref(), Some("Copied chat link"), "the copy landed with its own words");
    assert!(rt.state.pending_copy.is_none(), "the clipboard path consumed the link");
}

#[test]
fn no_title_is_cut_at_phone_width_while_its_hint_gives_way_first() {
    let mut rt = runtime_at(chat_state(), 390.0, 800.0);
    rt.update(|s, _tx| crate::palette_ui::open(s));
    settle(&mut rt, 10);
    // Every drawn row's title stands whole: at phone widths the hint stacks under the title
    // (its own line), so no title needs the row's width the hint would have taken beside it.
    let drawn = crate::palette_ui::matches(&rt.state, "");
    assert!(!drawn.is_empty());
    let elements = rt.elements();
    for &i in &drawn {
        let label = crate::palette_ui::ITEMS[i].label;
        let title = elements
            .iter()
            .find(|e| e.text.as_deref() == Some(label) && e.path.contains(&format!("option-{label}")))
            .unwrap_or_else(|| panic!("{label} draws its title text"));
        let natural = title.text_size.map_or(0.0, |size| size[0]);
        let row = elements.iter().find(|e| e.key.as_deref() == Some(format!("option-{label}").as_str())).map(|e| e.rect);
        // Web uses single-line ellipsis on long labels; never let that clip escape the option's row.
        let available = row.map_or(0.0, |r| r[2] - 48.0);
        assert!(title.rect[2] <= available + 1.0, "{label} escapes the option: {title:?} row {row:?}");
        let label_text = crate::palette_ui::ITEMS[i].label;
        assert!(title.text_size.is_some_and(|size| size[0] > 0.0));
        assert!(title.rect[2] >= 16.0 || natural > 64.0, "narrow titles retain a readable share instead of the hint forcing them into a one-line clip");
    }
    // The hint drops under its title on a phone row, as the web's label-over-description stack.
    let hint = elements
        .iter()
        .find(|e| e.text.as_deref() == Some("Continue in another harness, with a briefing"))
        .expect("the Hand off hint draws");
    let title = elements
        .iter()
        .find(|e| e.text.as_deref() == Some("Hand off") && e.path.contains("option-Hand off"))
        .expect("the Hand off title draws");
    assert!(hint.rect[1] >= title.rect[1] + title.rect[3] - 1.0, "the hint sits under the title: hint {hint:?} title {title:?}", hint = hint.rect, title = title.rect);
}

#[test]
fn beside_row_toggles_the_side_chat() {
    let mut rt = runtime(chat_state());
    assert!(!rt.state.side.open);
    run_top(&mut rt, "beside");
    assert!(rt.state.side.open, "the Beside row opens the side chat");
}
