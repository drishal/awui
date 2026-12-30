//! Runtime proofs for the chat header's icon row (`HeaderTools.tsx`): the shared stored order
//! applied, midpoint drag with step-aside geometry, persistence across a rebuilt state, hidden
//! icons keeping their whole-order slots, Up committing, Escape cancelling, keyboard reordering
//! with focus, and reduced motion landing the row at once.
use super::*;
use awui_view::header_order::{self, HeaderTool};
use rune::{Key, KeyEvent, Mods, Runtime};

fn runtime(s: State, width: f32, height: f32) -> Runtime<State> {
    let mut rt = Runtime::new(s, crate::view, (width, height), rune::Env::new(true, 1.0));
    rt.poll = Some(crate::poll);
    for _ in 0..4 {
        rt.frame(0.0);
    }
    rt
}

fn chat_state(prefs: prefs::Prefs, workspace: bool) -> State {
    let mut s = State::new();
    s.prefs = prefs;
    s.sidebar_pref = Some(true);
    s.player.no_stream = true;
    let mut record = serde_json::json!({
        "chatId": "header", "harnessId": "fake", "status": "idle", "title": "Layout",
        "items": [], "pending": [], "capabilities": {}
    });
    if workspace {
        record["workspace"] = serde_json::json!({"id": "ws", "name": "Demo", "path": "/ws"});
    }
    s.session = Some(session::Session::recorded("http://127.0.0.1:1", "header", record));
    s
}

fn rect(rt: &Runtime<State>, key: &str) -> [f32; 4] {
    rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key) && !e.exiting).map(|e| e.rect).unwrap_or_else(|| panic!("missing element {key}"))
}

fn presented(rt: &Runtime<State>, key: &str) -> [f32; 4] {
    rt.presented(key).map(|(rect, _)| rect).unwrap_or_else(|| panic!("missing presented element {key}"))
}

fn centre(r: [f32; 4]) -> (f32, f32) {
    (r[0] + r[2] / 2.0, r[1] + r[3] / 2.0)
}

fn settle(rt: &mut Runtime<State>, frames: usize) {
    for _ in 0..frames {
        rt.frame(1.0 / 60.0);
    }
}

#[test]
fn a_drag_commits_the_new_order_saves_it_per_device_and_keeps_hidden_slots() {
    let folder = std::env::temp_dir().join(format!("awui-header-order-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    let mut rt = runtime(chat_state(prefs::Prefs::at(folder.join("prefs.json")), true), 1680.0, 900.0);
    let doc = rect(&rt, "head-tool-document");
    let term = rect(&rt, "head-tool-terminal");
    assert!(doc[0] < term[0], "default order draws document before terminal");

    // Press terminal, travel past document's middle, and hold the lift for a moment.
    let (x, y) = centre(term);
    rt.pointer_down(x, y);
    rt.pointer_move(x - 44.0, y);
    rt.frame(1.0 / 60.0);
    let drag = rt.state.header_drag.clone().expect("drag state exists after Down/Move");
    assert!(drag.active, "the lift activates on pointer travel");
    assert_eq!(drag.shown, [HeaderTool::Document, HeaderTool::Terminal, HeaderTool::Github, HeaderTool::Context, HeaderTool::Split, HeaderTool::Commands, HeaderTool::Menu]);
    assert!((drag.dx + 36.0).abs() < 0.01, "clamped travel is one slot left: {}", drag.dx);
    assert_eq!(drag.to, 0, "terminal is over the first slot");
    assert_eq!(drag.from, 1);
    settle(&mut rt, 24);
    let lifted = centre(presented(&rt, "head-tool-terminal")).0;
    assert!((lifted - (centre(term).0 - 36.0)).abs() < 0.8, "lifted terminal follows the pointer: {lifted} vs {}", centre(term).0 - 36.0);
    let passed = centre(presented(&rt, "head-tool-document")).0;
    assert!((passed - (centre(doc).0 + 36.0)).abs() < 0.8, "passed document stepped aside one slot: {passed} vs {}", centre(doc).0 + 36.0);
    let pose = rt.presented_pose("head-tool-terminal").expect("lifted pose");
    assert!(pose.scale() > 1.05, "lifted icon is 1.06x: {}", pose.scale());
    assert!(!pose.shadows().is_empty(), "lifted icon carries the float shadow");

    let drop_term = centre(presented(&rt, "head-tool-terminal")).0;
    let drop_doc = centre(presented(&rt, "head-tool-document")).0;
    rt.pointer_up(x - 44.0, y);
    // The runtime stamps input on the frame clock, so the release itself is visible after one short hold.
    for _ in 0..2 {
        rt.frame(1.0 / 60.0);
    }
    assert!((centre(presented(&rt, "head-tool-terminal")).0 - drop_term).abs() < 1.5, "the lifted icon does not jump on release");
    assert!((centre(presented(&rt, "head-tool-document")).0 - drop_doc).abs() < 1.5, "the stepped-aside icon does not jump on release");
    settle(&mut rt, 24);
    assert!(rt.state.header_drag.is_none());
    assert_eq!(rt.state.prefs.value("headerOrder"), &serde_json::json!(["terminal", "document", "github", "context", "split", "commands", "menu"]));
    assert!(!matches!(rt.state.file_open, Some(FileOpen::Terminal)), "the drag's release is not a click");
    let land_term = rect(&rt, "head-tool-terminal");
    let land_doc = rect(&rt, "head-tool-document");
    assert!(land_term[0] < land_doc[0], "the new order is drawn");

    // A rebuilt window reads the saved device order.
    let saved = prefs::Prefs::at(folder.join("prefs.json"));
    assert_eq!(saved.value("headerOrder"), &serde_json::json!(["terminal", "document", "github", "context", "split", "commands", "menu"]));
    let rebuilt = runtime(chat_state(prefs::Prefs::at(folder.join("prefs.json")), true), 1280.0, 800.0);
    assert_eq!(header_order::read_header_order(rebuilt.state.prefs.value("headerOrder"))[..2], [HeaderTool::Terminal, HeaderTool::Document]);
    assert!(rect(&rebuilt, "head-tool-terminal")[0] < rect(&rebuilt, "head-tool-document")[0], "stored order applied at start");

    // Alt+Shift+Right moves the focused icon back; the default order is not stored.
    let mut rt = rebuilt;
    rt.focus_by_role("button", "Terminal");
    rt.key(KeyEvent { key: Key::Right, mods: Mods { alt: true, shift: true, ..Default::default() } });
    rt.frame(1.0 / 60.0);
    let keyed_layout = rect(&rt, "head-tool-document");
    assert!((presented(&rt, "head-tool-document")[0] - keyed_layout[0]).abs() < 0.01, "a keyboard reorder is already at its new slot");
    assert_eq!(rt.state.prefs.value("headerOrder"), &serde_json::Value::Null, "returning to the default clears the stored order");
    let after_doc = rect(&rt, "head-tool-document");
    let after_term = rect(&rt, "head-tool-terminal");
    assert!(after_doc[0] < after_term[0], "keyboard move reorders the row: doc={after_doc:?} term={after_term:?}");
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("head-tool-terminal") && e.focused), "keyboard reorder keeps icon focus");
    let _ = std::fs::remove_dir_all(folder);
}

#[test]
fn hidden_tools_keep_their_whole_order_slots_when_shown_ones_move() {
    // At 1000 px the chat header is wide enough for its tools, but narrower than SPLIT_QUERY:
    // split is hidden while the other six show.
    let mut rt = runtime(chat_state(prefs::Prefs::memory(), true), 1000.0, 800.0);
    assert!(rt.elements().iter().all(|e| e.key.as_deref() != Some("head-tool-split")), "split hidden below 1180");
    let doc = rect(&rt, "head-tool-document");
    let menu = rect(&rt, "head-tool-menu");
    let (x, y) = centre(menu);
    rt.pointer_down(x, y);
    rt.pointer_move(doc[0] + doc[2] / 2.0 - 12.0, y);
    rt.frame(1.0 / 60.0);
    let drag = rt.state.header_drag.clone().expect("drag state");
    assert_eq!(drag.to, 0);
    assert_eq!(drag.shown, [HeaderTool::Document, HeaderTool::Terminal, HeaderTool::Github, HeaderTool::Context, HeaderTool::Commands, HeaderTool::Menu]);
    rt.pointer_up(doc[0] + doc[2] / 2.0 - 12.0, y);
    settle(&mut rt, 3);
    assert_eq!(rt.state.prefs.value("headerOrder"), &serde_json::json!(["menu", "document", "terminal", "github", "split", "context", "commands"]), "hidden split kept index 4");

    // Without a workspace the three project tools are hidden; moving context past menu leaves them in slots 0..2.
    let mut rt = runtime(chat_state(prefs::Prefs::memory(), false), 1280.0, 800.0);
    for key in ["head-tool-document", "head-tool-terminal", "head-tool-github"] {
        assert!(rt.elements().iter().all(|e| e.key.as_deref() != Some(key)), "{key} hidden without a workspace");
    }
    let ctx = rect(&rt, "head-tool-context");
    let menu = rect(&rt, "head-tool-menu");
    let (x, y) = centre(ctx);
    rt.pointer_down(x, y);
    rt.pointer_move(menu[0] + menu[2] / 2.0 + 20.0, y);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.header_drag.as_ref().map(|drag| drag.to), Some(3), "context reaches the last shown slot");
    rt.pointer_up(menu[0] + menu[2] / 2.0 + 20.0, y);
    settle(&mut rt, 3);
    assert_eq!(rt.state.prefs.value("headerOrder"), &serde_json::json!(["document", "terminal", "github", "split", "commands", "menu", "context"]));

    // A plain click still runs the icon's action.
    rt.click_by_role("button", "Show chat context");
    assert!(rt.state.ctx_open, "click on the header icon still toggles the context panel");
    rt.frame(1.0 / 60.0);
    assert_eq!(crate::header_tools::look(&rt.state, HeaderTool::Context).0, "Hide chat context");
    rt.click_by_role("button", "Hide chat context");
    assert!(!rt.state.ctx_open, "the desktop Hide label closes the panel again");
}

#[test]
fn a_narrow_header_keeps_context_and_menu_in_stored_order() {
    let mut s = chat_state(prefs::Prefs::memory(), true);
    s.sidebar_pref = Some(false);
    let mut rt = runtime(s, 500.0, 800.0);
    for key in ["head-tool-document", "head-tool-terminal", "head-tool-github", "head-tool-split", "head-tool-commands"] {
        assert!(rt.elements().iter().all(|e| e.key.as_deref() != Some(key)), "{key} folds away on a narrow header");
    }
    let ctx = rect(&rt, "head-tool-context");
    let menu = rect(&rt, "head-tool-menu");
    assert!(ctx[0] < menu[0], "default narrow order keeps context before menu");
    // The kept tools stay inside the header: pushed past its right edge they would lie over
    // the context rail, where two buttons share the point and either can take the press.
    let header = rect(&rt, "chat-header");
    assert!(menu[0] + menu[2] <= header[0] + header[2], "tools end inside the header: menu {menu:?} header {header:?}");
    let (x, y) = centre(ctx);
    rt.pointer_down(x, y);
    rt.pointer_move(menu[0] + menu[2] / 2.0 + 20.0, y);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.header_drag.as_ref().map(|drag| drag.to), Some(1));
    rt.pointer_up(menu[0] + menu[2] / 2.0 + 20.0, y);
    settle(&mut rt, 12);
    assert_eq!(rt.state.prefs.value("headerOrder"), &serde_json::json!(["document", "terminal", "github", "menu", "split", "commands", "context"]), "hidden icons keep their slots while context passes menu");
    assert!(rect(&rt, "head-tool-menu")[0] < rect(&rt, "head-tool-context")[0], "the narrow row takes the new order");
}

#[test]
fn escape_cancels_a_pointer_drag_without_saving() {
    let mut rt = runtime(chat_state(prefs::Prefs::memory(), true), 1680.0, 900.0);
    let term = rect(&rt, "head-tool-terminal");
    let (x, y) = centre(term);
    rt.pointer_down(x, y);
    rt.pointer_move(x - 40.0, y);
    rt.frame(1.0 / 60.0);
    assert!(rt.state.header_drag.as_ref().is_some_and(|drag| drag.active));
    rt.key(KeyEvent { key: Key::Escape, mods: Mods::default() });
    settle(&mut rt, 2);
    assert!(rt.state.header_drag.is_none(), "Escape releases the lift");
    rt.pointer_up(x - 40.0, y);
    settle(&mut rt, 2);
    assert_eq!(rt.state.prefs.value("headerOrder"), &serde_json::Value::Null, "a cancelled drag saves nothing");
    assert!(rect(&rt, "head-tool-document")[0] < rect(&rt, "head-tool-terminal")[0], "the row keeps its order");
    assert!((presented(&rt, "head-tool-terminal")[0] - term[0]).abs() < 0.8, "the icon returns to its slot");
}

#[test]
fn reduced_motion_lands_the_step_aside_and_drop_at_once() {
    for reduced in [false, true] {
        let mut s = chat_state(prefs::Prefs::memory(), true);
        s.reduced = reduced;
        let mut rt = runtime(s, 1680.0, 900.0);
        if reduced {
            rt.set_system_reduced_motion(true);
            rt.frame(0.0);
        }
        let doc = rect(&rt, "head-tool-document");
        let term = rect(&rt, "head-tool-terminal");
        let (x, y) = centre(term);
        rt.pointer_down(x, y);
        rt.pointer_move(x - 44.0, y);
        rt.frame(1.0 / 60.0);
        let stepped = presented(&rt, "head-tool-document")[0];
        if reduced {
            assert!((stepped - (doc[0] + 36.0)).abs() < 0.2, "reduced motion lands the passed icon at once: {stepped} vs {}", doc[0] + 36.0);
            let lifted = centre(presented(&rt, "head-tool-terminal")).0;
            assert!((lifted - (centre(term).0 - 36.0)).abs() < 0.2, "reduced motion follows the pointer without springing: {lifted} vs {}", centre(term).0 - 36.0);
        } else {
            assert!(stepped > doc[0] + 0.2 && stepped < doc[0] + 35.8, "motion springs the passed icon: {stepped} vs {doc:?}");
        }
        rt.pointer_up(x - 44.0, y);
        rt.frame(1.0 / 60.0);
        let landed_doc = presented(&rt, "head-tool-document")[0];
        let landed_term = presented(&rt, "head-tool-terminal")[0];
        if reduced {
            assert!((landed_doc - (doc[0] + 36.0)).abs() < 0.2, "reduced motion lands the new order at once: {landed_doc}");
            assert!((landed_term - (term[0] - 36.0)).abs() < 0.2, "reduced motion drops without a glide: {landed_term}");
        } else {
            settle(&mut rt, 1);
            assert!(rect(&rt, "head-tool-terminal")[0] < rect(&rt, "head-tool-document")[0]);
        }
        assert_eq!(rt.state.prefs.value("headerOrder")[0], "terminal");
    }
}

#[test]
fn header_tools_are_32px_squares_with_16px_glyphs_and_sidebar_icons_stay_28() {
    let rt = runtime(chat_state(prefs::Prefs::memory(), true), 1680.0, 900.0);
    let els = rt.elements();
    for tool in ["document", "terminal", "github", "context", "split", "commands", "menu"] {
        let key = format!("head-tool-{tool}");
        let el = els.iter().find(|e| e.key.as_deref() == Some(key.as_str())).unwrap_or_else(|| panic!("{key} drawn"));
        assert_eq!((el.rect[2], el.rect[3]), (32.0, 32.0), "{key} is a 32 px square: {:?}", el.rect);
        assert_eq!(el.radius, 8.0, "{key} keeps the 8 px radius");
        assert!(el.focusable, "{key} stays a keyboard target");
        let glyph = els.iter().find(|e| e.path.starts_with(&format!("{}/", el.path)) && e.rect[2] == 16.0).unwrap_or_else(|| panic!("{key} has a 16 px glyph"));
        assert_eq!(glyph.rect[2], 16.0, "{key} glyph stays 16 px");
    }
    let collapse = els.iter().find(|e| e.key.as_deref() == Some("collapse-sidebar")).expect("sidebar collapse button");
    assert_eq!((collapse.rect[2], collapse.rect[3]), (28.0, 28.0), "sidebar icon stays 28 px: {:?}", collapse.rect);
}

#[test]
fn open_panes_use_the_webs_neutral_box_in_dark_light_and_base16() {
    for light in [false, true] {
        let mut s = chat_state(prefs::Prefs::memory(), true);
        if light { s.set_scheme(true); }
        s.file_open = Some(FileOpen::Github);
        let rt = runtime(s, 1680.0, 900.0);
        let elements = rt.elements();
        for (name, on) in [("document", false), ("terminal", false), ("github", true), ("context", false), ("split", false), ("commands", false), ("menu", false)] {
            let key = format!("head-tool-{name}");
            let el = elements.iter().find(|el| el.key.as_deref() == Some(key.as_str())).unwrap_or_else(|| panic!("{key} is drawn"));
            assert_eq!(el.fill, if on { rt.state.theme.text.alpha(0.12) } else { rune::Color::TRANSPARENT }, "{name}: the web's neutral active fill");
            let glyph = elements.iter().find(|child| child.path == format!("{}/glyph/#0", el.path)).unwrap_or_else(|| panic!("{name}'s icon is drawn"));
            assert_eq!(glyph.rect, [el.rect[0] + 8.0, el.rect[1] + 8.0, 16.0, 16.0], "{name}: its vector glyph remains centred");
            assert_eq!(crate::header_tools::look(&rt.state, match name {
                "document" => HeaderTool::Document,
                "terminal" => HeaderTool::Terminal,
                "github" => HeaderTool::Github,
                "context" => HeaderTool::Context,
                "split" => HeaderTool::Split,
                "commands" => HeaderTool::Commands,
                _ => HeaderTool::Menu,
            }).2, if on { rt.state.theme.text } else { rt.state.theme.muted }, "{name}: primary active ink");
        }
        assert_eq!(rt.state.theme.header_tool_on(), rt.state.theme.text.alpha(0.12));
        assert_eq!(rt.state.theme.hairline_strong(), rt.state.theme.text.alpha(if light { 0.30 } else { 0.21 }));
    }
    let mut s = chat_state(prefs::Prefs::memory(), true);
    s.file_open = Some(FileOpen::Github);
    s.theme = s.theme.clone().with_server(&awui_client::ServerTheme {
        source: "library".into(), name: Some("Base16 Ocean".into()), polarity: Some("dark".into()),
        vars: [("--text".into(), "#eff1f5".into())].into(),
    });
    let rt = runtime(s, 1680.0, 900.0);
    assert_eq!(rt.state.theme.header_tool_on(), rt.state.theme.text.alpha(0.12), "Base16 derives its box from its own text token");
    assert_eq!(rt.state.theme.hairline_strong(), rt.state.theme.text.alpha(0.21), "Base16 derives the inset from its text token too");
}

#[test]
fn document_terminal_context_and_split_all_take_the_active_box() {
    for key in ["document", "terminal", "github", "context", "split"] {
        let mut s = chat_state(prefs::Prefs::memory(), true);
        s.file_open = Some(match key {
            "document" | "context" => FileOpen::Document(document_ui::DocumentState::new(None, "ws".into())),
            "terminal" | "split" => FileOpen::Terminal,
            _ => FileOpen::Github,
        });
        s.ctx_selected = key != "context";
        s.ctx_open = true;
        s.side.open = key == "split";
        let mut rt = runtime(s, 1680.0, 900.0);
        if key == "context" {
            rt.click_by_role("button", "Show chat context");
            for _ in 0..28 { rt.frame(1.0 / 60.0); }
        }
        let elements = rt.elements();
        let el = elements.iter().find(|el| el.key.as_deref() == Some(&format!("head-tool-{key}"))).expect("the active tool is drawn");
        assert_eq!(el.fill, rt.state.theme.text.alpha(0.12), "{key} is a boxed pill, not a bare accent glyph");
        assert_eq!(el.border_color, Some(rt.state.theme.hairline_strong()), "{key} has the web's 1px inset ring");
        let glyph = elements.iter().find(|child| child.path == format!("{}/glyph/#0", el.path)).expect("the 16px vector glyph is drawn");
        assert_eq!(glyph.rect, [el.rect[0] + 8.0, el.rect[1] + 8.0, 16.0, 16.0], "{key}'s 16px icon remains centred");
        let boxed: Vec<&str> = elements.iter().filter_map(|el| el.key.as_deref().filter(|key| key.starts_with("head-tool-") && el.fill == rt.state.theme.text.alpha(0.12))).collect();
        let expected: &[&str] = if key == "document" { &["head-tool-document", "head-tool-context"] } else if key == "terminal" { &["head-tool-terminal", "head-tool-context"] } else if key == "github" { &["head-tool-github", "head-tool-context"] } else if key == "split" { &["head-tool-context", "head-tool-split"] } else { &["head-tool-document", "head-tool-context"] };
        assert_eq!(boxed, expected, "the work pane and any Context/split panes are the only active tools; two panes fold the project tools into the menu");
    }
}

#[test]
fn context_badge_counts_hidden_status_news_and_matches_the_web_badge() {
    let mut s = chat_state(prefs::Prefs::memory(), true);
    s.status_place = awui_api::StatusPlace::Panel;
    s.session = Some(session::Session::recorded("http://127.0.0.1:1", "badge", serde_json::from_str(include_str!("../tests/fixtures/status-queue.json")).expect("the recorded two-message queue")));
    s.apply_session();
    s.load_record(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/plain.json")));
    let rt = runtime(s, 1280.0, 900.0);
    let elements = rt.elements();
    let button = elements.iter().find(|el| el.key.as_deref() == Some("head-tool-context")).expect("the context button");
    assert_eq!(button.label.as_deref(), Some("Show chat context, 1 request awaiting your answer"), "the actual pending request outranks its two queued status entries");
    let badge = elements.iter().find(|el| el.key.as_deref() == Some("head-badge")).expect("two queued prompts count, not just an accent glyph");
    assert_eq!(badge.fill, rt.state.theme.accent);
    assert_eq!(badge.radius, 7.0);
    assert_eq!(badge.rect, [button.rect[0] + 17.0, button.rect[1] + 2.0, 14.0, 14.0], "the one-digit badge's web bounds: right 1, top 2");
    assert!(badge.inert, "the web badge has pointer-events: none");
    let text = elements.iter().find(|el| el.parent.is_some_and(|index| elements[index].key.as_deref() == Some("head-badge")) && el.text.as_deref() == Some("1")).expect("the actual request badge, before the two queued entries");
    assert_eq!(text.text_color, Some(rt.state.theme.accent_fg));
    let style = text.text_style.as_ref().expect("badge font measurements");
    assert_eq!((style.size, style.weight, style.line_height), (9.5, 600.0, 14.0));
    assert!(runtime(chat_state(prefs::Prefs::memory(), true), 1280.0, 900.0).elements().iter().all(|el| el.key.as_deref() != Some("head-badge")), "no news means no badge");
}

#[test]
fn badge_caps_at_nine_plus_and_disappears_when_the_stack_is_visible() {
    let mut record = serde_json::json!({
        "chatId": "badge-cap", "harnessId": "fake", "status": "running", "title": "Badge cap", "items": [], "pending": [], "capabilities": {},
        "workspace": {"id": "ws", "name": "Demo", "path": "/ws"},
        "queue": {"steering": [], "followUp": (0..10).map(|i| format!("later {i}")).collect::<Vec<_>>()},
    });
    record["todos"] = serde_json::json!([]);
    let mut s = chat_state(prefs::Prefs::memory(), true);
    s.session = Some(session::Session::recorded("http://127.0.0.1:1", "badge-cap", record));
    s.apply_session();
    s.load_record(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/plain.json")));
    s.queued = queue_ui::rows(&s.queue);
    s.status_place = awui_api::StatusPlace::Panel;
    let rt = runtime(s, 1280.0, 900.0);
    let elements = rt.elements();
    let badge = elements.iter().find(|el| el.key.as_deref() == Some("head-badge")).expect("capped count badge");
    let button = rect(&rt, "head-tool-context");
    let word = elements.iter().find(|el| el.parent.is_some_and(|index| elements[index].key.as_deref() == Some("head-badge"))).expect("the capped text");
    assert_eq!(word.text.as_deref(), Some("9+"), "counts past nine use the web's cap");
    assert_eq!(badge.rect[2] - word.rect[2], 6.0, "the measured text has 3px of padding on each side");
    assert_eq!(badge.rect, [button[0] + 32.0 - 1.0 - badge.rect[2], button[1] + 2.0, badge.rect[2], 14.0], "the cap keeps its 1px right inset");
}

#[test]
fn typing_does_not_make_the_work_recap_again_and_a_changed_turn_does() {
    let call = serde_json::json!({ "kind": "tool", "id": "t1", "name": "bash", "category": "command", "status": "done", "args": "{\"command\":\"npm test\"}", "summary": "npm test", "paths": [], "truncated": false, "output": "Tests  25 passed (25)" });
    let record = serde_json::json!({
        "chatId": "header", "harnessId": "fake", "status": "idle", "title": "Recap", "pending": [], "capabilities": {},
        "items": [{ "kind": "user", "id": "u1", "text": "Run the tests" }, call, { "kind": "assistant", "id": "a1", "text": "They pass.", "thinking": "", "streaming": false }]
    });
    let mut s = chat_state(prefs::Prefs::memory(), true);
    s.load_record(&record.to_string());
    s.session = Some(session::Session::recorded("http://127.0.0.1:1", "header", record));
    let mut rt = runtime(s, 1280.0, 900.0);
    rt.update(|_, tx| tx.focus("composer-input", false));
    for _ in 0..4 { rt.frame(1.0 / 60.0); }
    let made = rt.state.recap().expect("the recorded chat has a Work recap");
    rt.key(rune::KeyEvent { key: rune::Key::Text("a".into()), mods: Default::default() });
    rt.frame(1.0 / 60.0);
    assert!(rt.state.draft.text.contains('a'), "the key reached the composer");
    assert!(std::rc::Rc::ptr_eq(&made, &rt.state.recap().unwrap()), "the same recap, not one made again");
    rt.state.source.last_mut().unwrap().id = "another".into();
    assert_eq!(rt.state.recap().unwrap().turn_id, "another", "a changed turn is read again");
}

#[test]
fn badge_disappears_when_the_stack_is_visible_and_excludes_the_recap() {
    let mut s = chat_state(prefs::Prefs::memory(), true);
    s.status_place = awui_api::StatusPlace::Panel;
    s.load_record(include_str!("../tests/fixtures/status-queue.json"));
    assert!(s.recap().is_some(), "the recorded chat has a Work recap");
    assert_eq!(crate::composer_ui::hidden_status_news(&s), 0, "the recorded work recap alone is not news");
    let mut rt = runtime(s, 1280.0, 900.0);
    assert!(rt.elements().iter().all(|el| el.key.as_deref() != Some("head-badge")), "only a recap gives no badge");
    rt.frame(0.0);
    rt.update(|s, _| s.ctx_open = true);
    for _ in 0..4 { rt.frame(1.0 / 60.0); }
    assert!(rt.elements().iter().all(|el| el.key.as_deref() != Some("head-badge")), "an open context slot clears the badge");
    rt.update(|s, _| { s.ctx_open = false; s.status_place = awui_api::StatusPlace::Composer; });
    for _ in 0..4 { rt.frame(1.0 / 60.0); }
    assert!(rt.elements().iter().all(|el| el.key.as_deref() != Some("head-badge")), "a stack above the composer needs no duplicate badge");
}

#[test]
fn a_suspended_dock_is_not_active_and_keeps_its_badge_until_visible_again() {
    let mut s = chat_state(prefs::Prefs::memory(), true);
    s.status_place = awui_api::StatusPlace::Panel;
    s.session = Some(session::Session::recorded("http://127.0.0.1:1", "badge", serde_json::from_str(include_str!("../tests/fixtures/status-queue.json")).expect("the recorded two-message queue")));
    s.apply_session();
    s.ctx_open = true;
    s.ctx_selected = true;
    let mut rt = runtime(s, 1280.0, 900.0);
    rt.click_by_role("button", "Terminal");
    for _ in 0..28 { rt.frame(1.0 / 60.0); }
    assert!(rt.state.ctx_open && !rt.state.ctx_selected, "work suspends the column without changing its request");
    let button = rt.elements().into_iter().find(|el| el.key.as_deref() == Some("head-tool-context")).expect("header context button");
    assert_eq!(button.fill, rune::Color::TRANSPARENT, "a suspended pin does not draw an active pill");
    assert_eq!(button.label.as_deref(), Some("Show chat context, 1 request awaiting your answer"));
    assert_eq!(button.expanded, Some(false));
    assert!(rt.elements().iter().any(|el| el.key.as_deref() == Some("head-badge")), "the suspended dock keeps its pending-status badge");
    rt.click_by_role("button", "Close terminal");
    for _ in 0..28 { rt.frame(1.0 / 60.0); }
    let button = rt.elements().into_iter().find(|el| el.key.as_deref() == Some("head-tool-context")).expect("restored context button");
    assert_eq!(button.fill, rt.state.theme.text.alpha(0.12), "the restored dock shows the active pill again");
    assert_eq!(button.label.as_deref(), Some("Hide chat context, 1 request awaiting your answer"), "priority stays first even while Context is open");
    assert_eq!(button.expanded, Some(true));
    assert_eq!(crate::composer_ui::hidden_status_news(&rt.state), 0, "the visible dock clears the duplicate badge");
}

#[test]
fn phone_context_uses_the_web_sidebar_glyph_and_never_draws_a_desktop_pill() {
    let mut s = chat_state(prefs::Prefs::memory(), true);
    s.sidebar_pref = Some(false);
    let mut rt = runtime(s, 390.0, 844.0);
    for open in [false, true] {
        if open {
            rt.click_by_role("button", "Expand chat context");
            for _ in 0..28 { rt.frame(1.0 / 60.0); }
            assert!(rt.elements().iter().any(|el| el.key.as_deref() == Some("context-sheet-panel")), "the phone sheet is genuinely open");
        }
        let button = rt.elements().into_iter().find(|el| el.key.as_deref() == Some("head-tool-context")).expect("phone context button");
        assert_eq!(button.fill, rune::Color::TRANSPARENT, "phone keeps wide=false even with its sheet open: {open}");
        assert_eq!(button.label.as_deref(), Some("Expand chat context"));
        assert_eq!(button.expanded, Some(false));
        let glyph = crate::header_tools::look(&rt.state, HeaderTool::Context).1;
        assert_eq!((glyph.stroke, glyph.fill), (icons::SIDEBAR.stroke, icons::SIDEBAR.fill), "the web's right-sidebar glyph is not mirrored");
    }
}

#[test]
fn choosing_context_switches_the_slot_without_closing_the_terminal() {
    let mut s = chat_state(prefs::Prefs::memory(), true);
    s.ctx_open = true;
    s.ctx_selected = true;
    let mut rt = runtime(s, 1280.0, 900.0);
    rt.click_by_role("button", "Terminal");
    for _ in 0..28 { rt.frame(1.0 / 60.0); }
    rt.click_by_role("button", "Show chat context");
    for _ in 0..28 { rt.frame(1.0 / 60.0); }
    assert!(rt.state.ctx_open && rt.state.ctx_selected);
    assert!(rt.elements().iter().any(|el| el.key.as_deref() == Some("context-panel") && !el.exiting));
    assert_eq!(rt.find_all_by_role("button", "Close terminal").len(), 1);
    rt.click_by_role("button", "Hide chat context");
    for _ in 0..28 { rt.frame(0.0); }
    let terminal = rect(&rt, "terminal-pane");
    assert!(terminal[2] > 1.0 && terminal[3] > 1.0, "the header's close restores the parked terminal: {terminal:?}");
    assert!(!rt.state.ctx_open && !rt.state.ctx_selected);
}

#[test]
fn phone_status_badge_returns_when_work_hides_an_unpinned_sheet() {
    let mut s = chat_state(prefs::Prefs::memory(), true);
    s.session = Some(session::Session::recorded("http://127.0.0.1:1", "badge", serde_json::from_str(include_str!("../tests/fixtures/status-queue.json")).unwrap()));
    s.apply_session();
    s.status_place = awui_api::StatusPlace::Panel;
    s.ctx_open = true;
    s.ctx_selected = false;
    s.ctx_sheet = true;
    let mut rt = runtime(s, 390.0, 844.0);
    assert_eq!(crate::composer_ui::hidden_status_news(&rt.state), 0);
    rt.update(|s, _| s.side.open = true);
    assert_eq!(crate::composer_ui::hidden_status_news(&rt.state), 2);
    rt.update(|s, _| {
        s.side.open = false;
        s.file_open = Some(FileOpen::File(code_ui::FilePane::pending("Open a file")));
    });
    assert_eq!(crate::composer_ui::hidden_status_news(&rt.state), 2);
}
