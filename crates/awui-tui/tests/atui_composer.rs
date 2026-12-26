//! atui composer, configuration, requests and small palette command scenarios.
mod atui_support;
use atui_support::*;
use awui_tui::{app::App, composer::Composer, icons::Set, input::{Action, Focus, KeyState, decide}, shot::Scene};
use awui_view::commands::SlashCommand;
use crossterm::event::KeyCode;
use serde_json::json;
use std::sync::{Arc, Mutex};

#[test]
fn history_mentions_slash_ghost_and_multiline_lists_work_in_the_prompt() {
    let mut composer = Composer::default();
    composer.set_commands(vec![SlashCommand::new("review", "Review the work", "builtin")]);
    // Ghost completion is owned by the slash menu, not an ordinary prompt.
    composer.paste("/rev");
    assert_eq!(composer.ghost(), "iew");
    assert!(composer.complete_command(true));
    assert_eq!(composer.draft.text, "/review ");
    composer.set_text("Read @sr".into());
    composer.files.files = vec!["src/main.rs".into(), "src/lib.rs".into()];
    composer.move_file(1);
    composer.choose_file();
    assert_eq!(composer.draft.text, "Read @src/lib.rs ");
    let sent: Vec<awui_client::ChatItem> = serde_json::from_value(json!([{"kind":"user","id":"u","text":"sent before"}])).unwrap();
    let mut recall = Composer::default();
    recall.history(&sent, true);
    assert_eq!(recall.draft.text, "sent before");
    recall.set_text("different".into());
    assert!(!recall.history(&sent, true), "editing ends the recall walk");
    let items: Vec<awui_client::ChatItem> = serde_json::from_value(json!([{"kind":"user","id":"u","text":"previous"}])).unwrap();
    let mut empty = Composer::default(); assert!(empty.history(&items, true));
    assert!(empty.history(&items, false));
    recorder();
    composer.set_text("- one\n1. two".into()); composer.newline();
    assert!(composer.draft.text.ends_with("2. "));
    let mut ui = mount_scene(Scene::Showcase);
    ui.app.composer.set_commands(vec![SlashCommand { name:"compact".into(), description:Some("Summarize the conversation".into()), source:"builtin".into(), hint:None }]);
    ui.ty("/comp"); ui.show("/compact");
    ui.app.action(Action::Composer(awui_tui::composer::EditAction::Dismiss), 30); assert!(ui.app.composer.commands_dismissed);
}

#[test]
fn picker_shortcuts_and_permission_backtab_choose_real_modes() {
    let available = KeyState { focus: Focus::Composer, has_chat: true, has_models: true, has_permission_modes: true, has_effort: true, ..Default::default() };
    assert_eq!(decide(available, "alt+m", None, false, false).action, Action::OpenPicker(awui_tui::picker::PickerKind::Model));
    assert_eq!(decide(available, "alt+t", None, false, false).action, Action::OpenPicker(awui_tui::picker::PickerKind::Effort));
    assert_eq!(decide(available, "alt+h", None, false, false).action, Action::Leader('h'));
    let mut app = awui_tui::shot::app(Scene::Showcase, false).expect("showcase");
    let (write, reads) = mutation_transport(true);
    app.base = reads.clone();
    app.client = awui_client::Client::new(&reads).expect("settings");
    app.set_recorded_transport(&reads);
    if let Some(session) = app.session.as_mut() {
        session.value["config"]["models"] = json!([{"key":"fake/echo","id":"echo","provider":"fake","name":"Echo"},{"key":"fake/slow","id":"slow","provider":"fake","name":"Slow"}]);
        session.value["config"]["permissionModes"] = json!([{"id":"build","label":"Build","description":"Local"},{"id":"ask","label":"Ask","description":"Confirm"}]);
    }
    let mut ui = mount(app, 150, 44);
    ui.alt('m');
    assert!(ui.app.picker.as_ref().is_some_and(|picker| picker.kind == awui_tui::picker::PickerKind::Model));
    ui.press(KeyCode::Down); ui.enter();
    assert!(write.lock().expect("write").iter().any(|request| request.contains("{\"model\":\"fake/slow\"}")), "{}", write.lock().expect("write").join("\n"));
    let event = awui_tui::vim::event_key(&crossterm::event::KeyEvent::new(KeyCode::BackTab, crossterm::event::KeyModifiers::SHIFT));
    assert_eq!(awui_tui::composer::edit_action(&ui.app, &event), Some(Action::CyclePermission));
    ui.shift_tab();
    let bodies = write.lock().expect("write").join("\n");
    assert!(bodies.contains("{\"permissionMode\":\"ask\"}") && ui.app.draft().text.is_empty(), "{bodies} {}", ui.app.notice);

}

#[test]
fn usage_limit_choices_post_the_fallback_route_and_expire_wait() {
    let mut app = App::recorded_snapshot(json!({"status":"idle","items":[
        {"kind":"user","id":"u1","text":"go"},
        {"kind":"notice","id":"fallback:1","level":"info","text":"Usage limit reached","ambient":true,"fallback":{"target":"Claude · acme/sonnet","resetsAt":4102444800000u64}}
    ]}));
    app.focus = Focus::Composer;
    let (write, base) = mutation_transport(false);
    app.set_recorded_transport(&base);
    let mut ui = mount(app, 120, 34);
    ui.show("Usage limit reached");
    ui.press(KeyCode::Char('y'));
    ui.press(KeyCode::Char('n'));
    let text = write.lock().expect("requests").join("\n");
    assert!(text.contains("POST /api/chats/recorded/fallback"), "{text}");
    assert!(text.contains(r#"{"id":"fallback:1","action":"handoff"}"#), "{text}");
    assert!(text.contains(r#"{"id":"fallback:1","action":"wait"}"#), "{text}");
    ui.app.session.as_mut().unwrap().value["items"][1].as_object_mut().unwrap().remove("fallback");
    ui.app.folded = Some(awui_view::fold::fold(&ui.app.session.as_ref().unwrap().value));
    let count = write.lock().expect("requests").len();
    ui.press(KeyCode::Char('y'));
    assert_eq!(write.lock().expect("requests").len(), count, "a cleared notice is ordinary, not another fallback POST");
}

#[test]
fn denial_sends_confirmed_false_and_never_a_question_value() {
    let mut app = App::recorded_snapshot(serde_json::from_str(include_str!("../../../tests/fixtures/chats/ask.json")).expect("ask fixture"));
    app.focus = Focus::Composer;
    let (write, base) = mutation_transport(false);
    app.set_recorded_transport(&base);
    let mut ui = mount(app, 120, 34);
    ui.show("Approval");
    ui.press(KeyCode::Char('2'));
    let text = write.lock().expect("requests").join("\n");
    assert!(text.contains("answer"), "{text}");
    assert!(text.contains("false"), "{text}");
    assert!(!ui.app.composer.draft.text.contains('2'));
}

#[test]
fn a_question_enter_uses_the_second_choice() {
    let mut app = App::recorded_snapshot(serde_json::from_str(include_str!("../../../tests/fixtures/chats/quiz.json")).expect("quiz fixture"));
    app.focus = Focus::Composer;
    let (write, base) = mutation_transport(false);
    app.set_recorded_transport(&base);
    let mut ui = mount(app, 140, 40);
    ui.show("Only text size shared");
    ui.press(KeyCode::Down);
    assert_eq!(ui.app.request_selection, 1);
    ui.enter();
    let body = write.lock().expect("requests").join("\n");
    assert!(body.contains("Only text size shared, theme stays per-device"), "{body}");
    assert!(!body.contains("confirmed"), "{body}");
}

#[test]
fn reasoning_icons_rename_and_failed_call_commands_act() {
    let mut app = awui_tui::shot::app(Scene::Showcase, false).expect("showcase");
    app.session.as_mut().unwrap().value["capabilities"]["supportsRename"] = json!(true);
    let mut ui = mount(app, 150, 44);
    ui.leader('o'); assert!(ui.app.thoughts_open);
    ui.ctrl('t'); assert!(!ui.app.thoughts_open);
    ui.palette("toggle nerd");
    for _ in 0..20 {
        if ui.app.palette.as_ref().and_then(|palette| palette.selected()).is_some_and(|entry| entry.item.id == "icons") { break; }
        ui.press(KeyCode::Down);
    }
    ui.enter();
    assert_eq!(ui.app.icons, Set::Nerd);
    ui.palette("rename"); ui.enter();
    assert!(ui.app.composer.draft.text.starts_with("/rename "));
    ui.app.composer.clear();
    ui.app.action(Action::ShowFailedCall, 30);
    assert!(ui.app.focus == Focus::Processes || ui.app.notice.contains("No call"));
}

#[test]
fn pasted_paths_do_not_silently_become_image_attachments() {
    let mut ui = mount_scene(Scene::Showcase);
    ui.paste("/tmp/picture.png");
    ui.show("/tmp/picture.png");
    assert!(ui.app.session.as_ref().is_some_and(|session| session.value.get("pendingImageCount").is_none()));
}

fn recorder() {}

/// Record every actual mutation while supplying the smallest Settings document the app needs.
fn mutation_transport(settings: bool) -> (Arc<Mutex<Vec<String>>>, String) {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).expect("mutation listener");
    let base = format!("http://{}", listener.local_addr().expect("mutation address"));
    let write = Arc::new(Mutex::new(Vec::new()));
    let capture = write.clone();
    let thread = base.clone();
    std::thread::spawn(move || for stream in listener.incoming() {
        let Ok(mut socket) = stream else { break };
        socket.set_read_timeout(Some(std::time::Duration::from_secs(2))).expect("request timeout");
        let mut request = String::new();
        let mut chunk = [0u8;8192];
        loop {
            let count = socket.read(&mut chunk).expect("request bytes");
            request.push_str(&String::from_utf8_lossy(&chunk[..count]));
            if count == 0 || request.contains("\r\n\r\n") && if request.starts_with("GET") { true } else {
                let len = request.split("content-length:").nth(1).and_then(|text| text.lines().next()).and_then(|text| text.trim().parse::<usize>().ok()).unwrap_or(0);
                request.split("\r\n\r\n").nth(1).is_some_and(|body| body.len() >= len)
            } { break; }
        }
        capture.lock().expect("requests").push(request.clone());
        let path = request.split_whitespace().nth(1).unwrap_or("");
        let body = if path == "/api/settings" && request.starts_with("GET") {
            SETTINGS.to_string()
        } else if path.ends_with("/commands") {
            "{\"commands\":[]}".into()
        } else if path == "/api/settings" && request.starts_with("PUT") {
            record_settings_response(&request)
        } else if path.ends_with("/config") {
            "{\"model\":\"fake/echo\",\"thinkingLevel\":\"high\",\"permissionMode\":\"ask\",\"models\":[{\"key\":\"fake/echo\",\"id\":\"echo\",\"provider\":\"fake\",\"name\":\"Echo\"}],\"thinkingLevels\":[\"low\",\"high\"],\"permissionModes\":[{\"id\":\"ask\",\"label\":\"Ask\",\"description\":\"Confirm\"}]}".to_owned()
        } else { "{}".into() };
        socket.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", body.len(), body).as_bytes()).expect("fixture response");
        if !settings && path.ends_with("/answer") { break; }
    });
    (write, thread)
}

const SETTINGS: &str = r#"{"editable":true,"writable":true,"values":{"port":4783,"host":"127.0.0.1","username":"test","hasPassword":false,"workspaceRoots":[],"allowedHosts":[],"allowedTailscaleUsers":[],"theme":"dark","normalizerEnabled":false,"normalizerBackend":"local-clef-flash","normalizerEndpoint":"","normalizerJevBaseUrl":"","normalizerJevModel":"","normalizerCloudflareAccountId":"","normalizerMinChoiceProbability":0,"normalizerMinNoul":0,"normalizerCache":false,"normalizerAllowFreeText":false,"hasJevKey":false,"hasCommandCodeKey":false,"hasCloudflareToken":false}}"#;

fn record_settings_response(request: &str) -> String {
    let mut response: serde_json::Value = serde_json::from_str(SETTINGS).expect("settings");
    if let Some(patch) = request.split("\r\n\r\n").nth(1) {
        let patch: serde_json::Value = serde_json::from_str(patch).expect("patch");
        response["values"]["chatWidth"] = patch["chatWidth"].clone();
    }
    response.to_string()
}
