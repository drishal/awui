//! The handoff flow against a scripted HTTP transport and through real key dispatch:
//! the palette and its key chord, the target and how pickers, the request body, the
//! progress words, Esc calling `handoff_stop`, the new chat opening, and failure text.
mod atui_support;
mod server {
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::sync::mpsc::{self, Receiver};
    use std::sync::Arc;

    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct Request {
        pub method: String,
        pub path: String,
        pub body: String,
    }

    pub struct Fake {
        pub base: String,
        pub requests: Receiver<Request>,
    }

    type Route = Arc<dyn Fn(&str, &str, &str) -> (u16, String) + Send + Sync + 'static>;

    pub fn fake(route: impl Fn(&str, &str, &str) -> (u16, String) + Send + Sync + 'static) -> Fake {
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("scripted listener");
        let base = format!("http://{}", listener.local_addr().expect("local address"));
        let (sender, requests) = mpsc::channel();
        let route: Route = Arc::new(route);
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut socket) = stream else { break };
                let route = route.clone();
                let sender = sender.clone();
                std::thread::spawn(move || {
                    let Some((head, body)) = read(&mut socket) else { return };
                    let mut parts = head.split_whitespace();
                    let method = parts.next().unwrap_or("").to_string();
                    let path = parts.next().unwrap_or("").to_string();
                    let _ = sender.send(Request { method: method.clone(), path: path.clone(), body: body.clone() });
                    let (status, answer) = route(&method, &path, &body);
                    let reason = match status { 200 => "OK", 201 => "Created", 400 => "Bad Request", 404 => "Not Found", 409 => "Conflict", 502 => "Bad Gateway", _ => "Error" };
                    let _ = socket.write_all(format!("HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}", answer.len()).as_bytes());
                });
            }
        });
        Fake { base, requests }
    }

    fn read(socket: &mut TcpStream) -> Option<(String, String)> {
        let mut data = Vec::new();
        let mut buffer = [0u8; 8192];
        loop {
            let count = socket.read(&mut buffer).ok()?;
            if count == 0 { return None; }
            data.extend_from_slice(&buffer[..count]);
            let Some(end) = data.windows(4).position(|window| window == b"\r\n\r\n") else { continue };
            let head = String::from_utf8_lossy(&data[..end]).to_string();
            let length = head.lines().find_map(|line| {
                let lower = line.to_ascii_lowercase();
                lower.strip_prefix("content-length:").and_then(|value| value.trim().parse::<usize>().ok())
            }).unwrap_or(0);
            let start = end + 4;
            if data.len() >= start + length { return Some((head, String::from_utf8_lossy(&data[start..start + length]).to_string())); }
        }
    }
}

use atui_support::*;
use awui_tui::app::App;
use awui_tui::handoff::{self, Step};
use serde_json::{json, Value};
use server::{Fake, Request};

fn harness(id: &str, name: &str, available: bool, copies: bool) -> Value {
    json!({ "id": id, "displayName": name, "available": available, "accent": "accent",
        "reason": if available { Value::Null } else { json!("Not connected") },
        "capabilities": { "supportsHandoff": copies, "supportsModelSelection": true, "supportsReadOnlyOpen": true, "webOnly": false } })
}

fn boot() -> awui_client::Bootstrap {
    serde_json::from_value(json!({
        "version": "1", "build": "test", "auth": { "mode": "none", "username": null, "remoteEnabled": false },
        "harnesses": [
            harness("fake", "Fake", true, true),
            harness("fake-b", "Fake B", true, true),
            harness("pi", "Pi", true, false),
            harness("off", "Offline", false, true),
        ]
    })).expect("bootstrap")
}

fn snapshot(chat: &str) -> Value {
    json!({
        "chatId": chat, "harnessId": "fake", "sessionId": "fake:native-1", "status": "idle", "title": "One",
        "workspace": { "id": "project", "name": "Project", "path": "/tmp/project" },
        "items": [
            { "kind": "user", "id": "u1", "text": "first prompt", "at": 1000 },
            { "kind": "assistant", "id": "a1", "text": "first answer", "thinking": "", "streaming": false, "at": 1100 }
        ],
        "config": { "model": "fake/echo", "models": [{ "key": "fake/echo", "provider": "fake", "id": "echo", "name": "Echo" }] },
        "capabilities": { "supportsHandoff": true, "supportsCompact": true }
    })
}

fn app_with(fake: &Fake) -> App {
    let mut app = App::recorded_snapshot(snapshot("recorded"));
    app.set_recorded_transport(&fake.base);
    app.boot = Some(boot());
    app
}

/// Background calls the live app makes (session list, git, slash commands) answer quietly.
fn background(method: &str, path: &str) -> Option<(u16, String)> {
    if method == "GET" && path == "/api/sessions" { return Some((200, json!({ "workspaces": [], "sessions": [] }).to_string())); }
    if method == "GET" && path.ends_with("/commands") { return Some((200, json!({ "commands": [] }).to_string())); }
    if method == "GET" && path.ends_with("/git") { return Some((200, json!({}).to_string())); }
    None
}

fn requests(fake: &Fake) -> Vec<Request> {
    std::iter::from_fn(|| fake.requests.try_recv().ok()).collect()
}

fn wait_for(ui: &mut Ui, condition: impl Fn(&App) -> bool) {
    for _ in 0..200 {
        ui.app.tick();
        if condition(&ui.app) { return; }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    panic!("condition never held; notice={:?} handoff={:?}", ui.app.notice, ui.app.handoff.as_ref().map(|state| state.error.clone()));
}

#[test]
fn the_palette_and_c_x_h_open_the_target_picker_with_only_other_available_harnesses() {
    let fake = server::fake(|_, _, _| (404, "{}".into()));
    let app = app_with(&fake);
    let entries = awui_tui::palette::catalogue(&app);
    let row = entries.iter().find(|entry| entry.item.id == "handoff").expect("handoff row");
    assert_eq!(row.item.label, "Hand off to…");
    assert_eq!(row.item.hint.as_deref(), Some("C-x h · another harness"));
    assert_eq!(row.action, awui_tui::palette::PaletteAction::Handoff);
    assert!(row.disabled.is_none());
    assert_eq!(awui_tui::palette::leader_action('h'), awui_tui::palette::PaletteAction::Handoff);

    let mut ui = mount(app, 120, 40);
    ui.leader('h');
    let state = ui.app.handoff.as_ref().expect("target picker opens");
    assert_eq!(state.step, Step::Target);
    assert_eq!(state.targets.iter().map(|target| target.display_name.as_str()).collect::<Vec<_>>(), ["Fake B", "Pi"]);
    assert_eq!(state.targets[1].note, "Sends it compacted");
    let text = ui.show("Hand off");
    assert!(text.contains("Continue this conversation in another harness."), "{text}");
    assert!(text.contains("Fake B"), "{text}");
    assert!(text.contains("· Sends it as it is"), "{text}");
    assert!(text.contains("· Sends it compacted"), "{text}");
    assert!(!text.contains("Offline"), "{text}");
    ui.esc();
    assert!(ui.app.handoff.is_none(), "Esc closes the target picker");
}

#[test]
fn the_command_reports_awui_views_reason_when_it_cannot_run() {
    let fake = server::fake(|_, _, _| (404, "{}".into()));
    let mut app = app_with(&fake);
    if let Some(session) = app.session.as_mut() { session.value["sessionId"] = Value::Null; }
    let entries = awui_tui::palette::catalogue(&app);
    let row = entries.iter().find(|entry| entry.item.id == "handoff").expect("handoff row");
    assert_eq!(row.disabled.as_deref(), Some("This chat has no session to hand off yet."));
    handoff::open(&mut app);
    assert_eq!(app.notice, "This chat has no session to hand off yet.");
    assert!(app.handoff.is_none());

    let mut app = app_with(&fake);
    if let Some(session) = app.session.as_mut() {
        session.value["items"] = json!([]);
        session.value["capabilities"]["supportsHandoff"] = json!(false);
    }
    assert_eq!(handoff::availability(app.session.as_ref().map(|session| &session.value), "", &app.boot.as_ref().unwrap().harnesses).as_deref(), Some("There is nothing to hand off yet."));
    app.composer.paste("carry this");
    let reason = handoff::availability(app.session.as_ref().map(|session| &session.value), &app.composer.draft.text, &app.boot.as_ref().unwrap().harnesses).expect("needs capability");
    assert!(reason.contains("cannot start a session from a transcript"), "{reason}");
}

#[test]
fn choosing_a_target_defaults_to_its_own_way_and_hands_off_the_draft() {
    let created = snapshot("moved");
    let route_snapshot = created.clone();
    let fake = server::fake(move |method, path, _| {
        if let Some(answer) = background(method, path) { return answer; }
        match (method, path) {
            ("POST", "/api/chats/recorded/handoff") => (201, json!({ "chatId": "moved", "snapshot": route_snapshot, "how": "copied", "turns": 1, "fallback": null }).to_string()),
            ("GET", "/api/chats/moved") => (200, route_snapshot.to_string()),
            _ => (404, json!({ "error": "not scripted" }).to_string()),
        }
    });
    let mut app = app_with(&fake);
    app.composer.paste("carry this");
    let mut ui = mount(app, 120, 40);
    ui.leader('h');
    ui.press(crossterm::event::KeyCode::Down);
    ui.enter();
    let state = ui.app.handoff.as_ref().expect("how picker");
    assert_eq!(state.step, Step::How);
    assert_eq!(state.target.as_ref().map(|target| target.display_name.as_str()), Some("Pi"));
    assert_eq!(state.how_selected, 1, "Pi cannot store past turns, so awui-view defaults to compacted");
    let text = ui.show("Send it as it is");
    assert!(text.contains("Hand off to Pi"), "{text}");
    assert!(text.contains("Send it compacted"), "{text}");
    assert!(text.contains("The first and latest turns go over, the rest one line each."), "{text}");
    ui.press(crossterm::event::KeyCode::Up);
    ui.app.composer.paste("carry this");
    assert_eq!(ui.app.handoff.as_ref().unwrap().how_selected, 0);
    ui.enter();
    wait_for(&mut ui, |app| app.handoff.is_none() && app.session.as_ref().is_some_and(|session| session.chat_id == "moved"));
    let sent = requests(&fake);
    let handoff = sent.iter().find(|request| request.path == "/api/chats/recorded/handoff").expect("handoff request");
    let body: Value = serde_json::from_str(&handoff.body).expect("body");
    assert_eq!(body, json!({ "harness": "pi", "how": "copy", "whole": true, "prompt": "carry this" }));
    assert_eq!(ui.app.session.as_ref().map(|session| session.chat_id.as_str()), Some("moved"));
    assert!(ui.app.composer.draft.text.is_empty(), "the draft moved to the new chat");
    ui.show("first answer");
}

#[test]
fn a_former_target_defaults_to_copy_and_esc_steps_back_between_pickers() {
    let fake = server::fake(|_, _, _| (404, "{}".into()));
    let mut ui = mount(app_with(&fake), 120, 40);
    ui.leader('h');
    ui.enter();
    assert_eq!(ui.app.handoff.as_ref().map(|state| state.how_selected), Some(0), "Fake B copies natively");
    ui.esc();
    assert_eq!(ui.app.handoff.as_ref().map(|state| state.step), Some(Step::Target));
    ui.esc();
    assert!(ui.app.handoff.is_none());
}

#[test]
fn a_failure_stays_with_awui_views_words_and_leaves_the_source_chat_open() {
    let fake = server::fake(|method, path, _| {
        if let Some(answer) = background(method, path) { return answer; }
        match (method, path) {
            ("POST", "/api/chats/recorded/handoff") => (502, json!({ "code": "handoff_failed", "error": "Pi could not take this session: boom." }).to_string()),
            _ => (404, json!({ "error": "not scripted" }).to_string()),
        }
    });
    let mut ui = mount(app_with(&fake), 120, 40);
    ui.leader('h');
    ui.enter();
    ui.enter();
    wait_for(&mut ui, |app| app.handoff.as_ref().is_some_and(|state| state.busy.is_none() && state.error.is_some()));
    let text = ui.show("Fake B could not start");
    assert!(text.contains("This chat is unchanged."), "{text}");
    assert_eq!(ui.app.session.as_ref().map(|session| session.chat_id.as_str()), Some("recorded"));
    assert!(ui.app.handoff.is_some(), "the picker stays open for another try");
}

#[test]
fn while_it_runs_progress_is_shown_and_esc_calls_handoff_stop() {
    let created = snapshot("moved");
    let route_snapshot = created.clone();
    let fake = server::fake(move |method, path, _| {
        if let Some(answer) = background(method, path) { return answer; }
        match (method, path) {
            ("POST", "/api/chats/recorded/handoff") => {
                std::thread::sleep(std::time::Duration::from_millis(120));
                (201, json!({ "chatId": "moved", "snapshot": route_snapshot, "how": "summary", "turns": 1 }).to_string())
            }
            ("DELETE", "/api/chats/recorded/handoff") => (202, json!({ "stopping": true }).to_string()),
            ("GET", "/api/chats/moved") => (200, route_snapshot.to_string()),
            _ => (404, json!({ "error": "not scripted" }).to_string()),
        }
    });
    let mut ui = mount(app_with(&fake), 120, 40);
    ui.leader('h');
    ui.enter();
    ui.enter();
    assert!(ui.app.handoff.as_ref().is_some_and(|state| state.busy.is_some()));
    ui.app.tick();
    let text = ui.show("Handing off to Fake B…");
    assert!(text.contains("Esc stops"), "{text}");
    assert_eq!(ui.app.notice, "Handing off to Fake B…");
    ui.esc();
    assert!(ui.app.notice.contains("Stopping the summary writer"), "{}", ui.app.notice);
    wait_for(&mut ui, |app| app.handoff.is_none() && app.session.as_ref().is_some_and(|session| session.chat_id == "moved"));
    let sent = requests(&fake);
    assert!(sent.iter().any(|request| request.method == "DELETE" && request.path == "/api/chats/recorded/handoff"), "{sent:?}");
}

#[test]
fn the_overlay_keeps_its_text_inside_the_border_like_the_model_picker() {
    let fake = server::fake(|_, _, _| (404, "{}".into()));
    let mut ui = mount(app_with(&fake), 100, 32);
    if let Some(session) = ui.app.session.as_mut() { session.value["title"] = json!("Chat"); }
    ui.leader('h');
    ui.show("Continue this conversation in another harness.");
    let buffer = ui.terminal.backend().buffer();
    let grid: Vec<Vec<char>> = (0..buffer.area.height).map(|y| (0..buffer.area.width).map(|x| buffer.cell((x, y)).map_or(' ', |cell| cell.symbol().chars().next().unwrap_or(' '))).collect()).collect();
    let rows: Vec<String> = grid.iter().map(|row| row.iter().collect::<String>()).collect();
    let top = rows.iter().position(|row| row.contains("╭Hand off")).unwrap_or_else(|| panic!("no overlay:\n{}", rows.join("\n")));
    let text = rows.join("\n");
    assert!(text.contains("Enter continue · Esc close"), "{text}");
    // Find the overlay's own box: the left border column before the title.
    let left = grid[top].iter().position(|&ch| ch == '╭').expect("top-left corner");
    let right = grid[top].iter().rposition(|&ch| ch == '╮').expect("top-right corner");
    let bottom = (top + 1..grid.len()).find(|&y| grid[y][left] == '╰').unwrap_or_else(|| panic!("no bottom border:\n{}", rows.join("\n")));
    assert!(right > left && right - left >= 20, "the overlay is a real box");
    for y in top + 1..bottom {
        let inside: String = grid[y][left + 1..right].iter().collect();
        if inside.trim().is_empty() { continue; }
        assert!(inside.starts_with(' '), "row touches its left border: {inside:?}");
        assert!(inside.ends_with(' '), "row touches its right border: {inside:?}");
    }
    // The footer sits on the bottom border row, starting one cell inside the left corner, as the model picker's does.
    assert_eq!(grid[bottom][left], '╰');
    assert_eq!(grid[bottom][left + 1], ' ');
    // It is the same box the model picker draws: rounded border, accent edge, surface fill.
    let corner = buffer.cell((left as u16, top as u16)).expect("corner");
    assert_eq!(corner.symbol(), "╭");
    assert_eq!(corner.style().fg, ui.app.theme.accent);
    assert_eq!(corner.style().bg, ui.app.theme.surface);
    // The title sits one cell in from the corner, as the model picker's does.
    assert_eq!(buffer.cell((left as u16 + 1, top as u16)).expect("title first letter").symbol(), "H");
}
