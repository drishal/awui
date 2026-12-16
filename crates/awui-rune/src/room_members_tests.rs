//! Runtime proof for the room header actions, the members drawer and the room
//! editor (`RoomHeader.tsx`, `RoomMembers.tsx`, `RoomEditor.tsx`): each drives
//! the real `Runtime` against a loopback fake implementing the room routes'
//! behaviour and asserts the exact requests. Memory prefs only.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc;
use std::time::Duration;

use crate::*;

fn read_request(socket: &mut TcpStream) -> String {
    socket.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let mut input = Vec::new();
    let mut chunk = [0u8; 8192];
    let end = loop {
        let count = socket.read(&mut chunk).expect("request bytes");
        assert!(count > 0);
        input.extend_from_slice(&chunk[..count]);
        let Some(split) = input.windows(4).position(|window| window == b"\r\n\r\n").map(|at| at + 4) else { continue };
        let len = String::from_utf8_lossy(&input[..split])
            .lines()
            .find_map(|line| line.split_once(':').filter(|(name, _)| name.eq_ignore_ascii_case("content-length")).map(|(_, v)| v.trim().parse::<usize>().unwrap()))
            .unwrap_or(0);
        break split + len;
    };
    while input.len() < end {
        let count = socket.read(&mut chunk).unwrap();
        input.extend_from_slice(&chunk[..count]);
    }
    String::from_utf8(input[..end].to_vec()).unwrap()
}

fn respond(socket: &mut TcpStream, body: &str, content_type: &str) {
    socket.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).unwrap();
}

fn settle(rt: &mut rune::Runtime<State>, what: &str, mut done: impl FnMut(&State) -> bool) {
    for _ in 0..400 {
        rt.update(|s, tx| { crate::poll(s, 0.016, tx); });
        rt.frame(0.016);
        if done(&rt.state) { return; }
        std::thread::sleep(Duration::from_millis(2));
    }
    panic!("state never settled ({what}): busy={:?} error={:?} notice={:?} editor_error={:?}",
        rt.state.room_ui.busy, rt.state.room_ui.error, rt.state.room_ui.members.notice, rt.state.room_ui.editor.error);
}

fn initial_members() -> Vec<serde_json::Value> {
    vec![
        serde_json::json!({"id":"atlas","botId":"atlas","name":"Atlas","handle":"atlas","rank":0,"enabled":true,"canLead":true,"consultable":true,"consultants":["scout"],"accent":null,"harnessId":"pi","model":"deepseek-v4.1-flash","thinkingLevel":"medium","role":"lead"}),
        serde_json::json!({"id":"scout","botId":"scout","name":"Scout","handle":"scout","rank":1,"enabled":true,"canLead":false,"consultable":true,"consultants":[],"accent":null,"harnessId":"claude","model":"sonnet-4.6","thinkingLevel":"high","role":"research"}),
    ]
}

fn snapshot(members: &[serde_json::Value], lead: &str, archived: bool) -> serde_json::Value {
    serde_json::json!({
        "room": {"id":"release","name":"Release room","topic":"Ship it","workspaceId":"w","workspaceName":"awui","archived":archived,"leadMemberId":lead,"members":members,"budgets":{"maxDirectResponders":4,"maxConsultRequests":4,"maxInvocations":8,"maxInvocationsPerMember":3,"turnWallClockMs":180000,"queueMax":20,"maxCost":null}},
        "records": [], "activeTurn": null, "queued": [], "pending": [],
        "usage": {"input":100,"cachedInput":0,"cacheWrite":0,"output":50,"cost":0.01,"unpriced":0,"turns":1,"steps":1},
        "lastEventId": 0
    })
}

/// A stateful room fake: member patches merge, adds/removes/resets apply, the
/// snapshot read always answers the current room. Every request is recorded.
struct RoomFake {
    members: Vec<serde_json::Value>,
    lead: String,
}

fn spawn_fake() -> (String, mpsc::Receiver<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let (seen_tx, seen_rx) = mpsc::channel::<String>();
    std::thread::spawn(move || {
        let mut fake = RoomFake { members: initial_members(), lead: "atlas".into() };
        loop {
            let (mut socket, _) = listener.accept().unwrap();
            let got = read_request(&mut socket);
            let head = got.lines().next().unwrap_or_default().to_string();
            let body_text = got.split("\r\n\r\n").nth(1).unwrap_or_default().to_string();
            let body: serde_json::Value = serde_json::from_str(&body_text).unwrap_or(serde_json::Value::Null);
            seen_tx.send(format!("{head}\n{body_text}")).unwrap();
            let parts: Vec<&str> = head.split(' ').collect();
            let (method, path) = (parts.first().copied().unwrap_or(""), parts.get(1).copied().unwrap_or(""));
            let seg: Vec<&str> = path.split('/').collect(); // ["", "api", "rooms", id, ...]
            if method == "GET" && path.ends_with("/export") {
                respond(&mut socket, "# Release room\n\nExported transcript.\n", "text/markdown; charset=utf-8");
            } else if method == "GET" && seg.len() == 4 {
                respond(&mut socket, &snapshot(&fake.members, &fake.lead, false).to_string(), "application/json");
            } else if method == "POST" && seg.len() == 4 {
                // Create room: answer a snapshot built from the request body.
                let mut members = Vec::new();
                for (i, m) in body["members"].as_array().cloned().unwrap_or_default().iter().enumerate() {
                    members.push(serde_json::json!({"id": m["botId"], "botId": m["botId"], "name": m["botId"], "handle": m["handle"], "rank": i, "enabled": true, "canLead": m["canLead"], "consultable": true, "consultants": [], "harnessId": "pi", "model": null, "role": null}));
                }
                let mut created = snapshot(&members, body["leadBotId"].as_str().unwrap_or(""), false);
                created["room"]["id"] = serde_json::json!("newroom");
                respond(&mut socket, &created.to_string(), "application/json");
            } else if method == "POST" && seg.get(4) == Some(&"members") && seg.len() == 5 {
                let bot = body["botId"].as_str().unwrap_or("").to_string();
                fake.members.push(serde_json::json!({"id": format!("m-{bot}"), "botId": bot, "name": bot.to_uppercase(), "handle": body["handle"], "rank": body["rank"], "enabled": true, "canLead": body["canLead"], "consultable": body["consultable"], "consultants": body["consultants"], "harnessId": "pi", "model": null, "role": null}));
                respond(&mut socket, r#"{"id":"release"}"#, "application/json");
            } else if method == "PATCH" && seg.get(4) == Some(&"members") {
                let id = seg[5];
                if let Some(member) = fake.members.iter_mut().find(|m| m["id"].as_str() == Some(id)) {
                    if let Some(obj) = body.as_object() {
                        for (k, v) in obj { member[k] = v.clone(); }
                    }
                }
                respond(&mut socket, r#"{"id":"release"}"#, "application/json");
            } else if method == "DELETE" && seg.get(4) == Some(&"members") {
                let id = seg[5].to_string();
                fake.members.retain(|m| m["id"].as_str() != Some(id.as_str()));
                respond(&mut socket, r#"{"id":"release"}"#, "application/json");
            } else if method == "POST" && seg.get(6) == Some(&"reset") {
                respond(&mut socket, r#"{"id":"release"}"#, "application/json");
            } else if method == "PATCH" && seg.len() == 4 {
                if let Some(lead) = body["leadMemberId"].as_str() { fake.lead = lead.to_string(); }
                respond(&mut socket, r#"{"id":"release"}"#, "application/json");
            } else {
                respond(&mut socket, r#"{"ok":true}"#, "application/json");
            }
        }
    });
    (base, seen_rx)
}

fn drained(seen: &mpsc::Receiver<String>) -> Vec<String> {
    let mut out = Vec::new();
    while let Ok(request) = seen.try_recv() { out.push(request); }
    out
}

fn room_state(base: &str) -> State {
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    s.player.no_stream = true;
    s.base = Some(base.to_string());
    s.team = team_ui::TeamState::sample();
    s.team.loading = true;
    s.room_ui.state = Some(team_ui::room_snapshot(snapshot(&initial_members(), "atlas", false)));
    s.room_ui.view = true;
    s.team.active_room = Some("release".into());
    s.team.sidebar = true;
    crate::room_members_ui::seed_handles(&mut s);
    s
}

fn runtime(s: State) -> rune::Runtime<State> {
    rune::Runtime::new(s, crate::view, (1280.0, 1700.0), rune::Env::new(true, 1.0))
}

fn room_member(state: &State, id: &str) -> serde_json::Value {
    state.room_ui.state.as_ref().unwrap().room["members"].as_array().unwrap().iter().find(|m| m["id"].as_str() == Some(id)).cloned().unwrap_or_default()
}

#[test]
fn drawer_switches_and_lead_picker_send_exact_bodies() {
    let (base, seen) = spawn_fake();
    let mut rt = runtime(room_state(&base));
    rt.update(|s, _| s.room_ui.members_open = true);
    rt.frame(0.0);
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("member-canlead-scout")), "Can lead switch is drawn");
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("member-consultable-scout")), "May be consulted switch is drawn");

    // Can lead on for Scout, then the lead picker offers and picks Scout.
    rt.click("member-canlead-scout");
    settle(&mut rt, "canLead patch", |s| s.room_ui.busy.is_none() && room_member(s, "scout")["canLead"].as_bool() == Some(true));
    rt.frame(0.0);
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("member-lead-scout")), "lead chip for Scout appears");
    rt.click("member-lead-scout");
    settle(&mut rt, "lead patch", |s| s.room_ui.busy.is_none() && s.room_ui.state.as_ref().map_or(false, |r| r.room["leadMemberId"].as_str() == Some("scout")));

    // May-be-consulted off for Scout.
    rt.click("member-consultable-scout");
    settle(&mut rt, "consultable patch", |s| s.room_ui.busy.is_none() && room_member(s, "scout")["consultable"].as_bool() == Some(false));

    let requests = drained(&seen);
    let joined = requests.join("\n---\n");
    assert!(requests.iter().any(|r| r.starts_with("PATCH /api/rooms/release/members/scout") && r.contains(r#"{"canLead":true}"#)), "canLead body: {joined}");
    assert!(requests.iter().any(|r| r.starts_with("PATCH /api/rooms/release HTTP") && r.contains(r#"{"leadMemberId":"scout"}"#)), "lead body: {joined}");
    assert!(requests.iter().any(|r| r.starts_with("PATCH /api/rooms/release/members/scout") && r.contains(r#"{"consultable":false}"#)), "consultable body: {joined}");
}

#[test]
fn drawer_rank_handle_allowlist_and_remove_send_exact_bodies() {
    let (base, seen) = spawn_fake();
    let mut rt = runtime(room_state(&base));
    rt.update(|s, _| s.room_ui.members_open = true);
    rt.frame(0.0);

    // Rank: Atlas down swaps the two, renumbering both.
    rt.click("member-down-atlas");
    settle(&mut rt, "rank move", |s| s.room_ui.busy.is_none() && room_member(s, "atlas")["rank"].as_f64() == Some(1.0) && room_member(s, "scout")["rank"].as_f64() == Some(0.0));

    // Handle: type Scout's new handle and Save it.
    rt.update(|s, _| { s.room_ui.members.handles.get_mut("scout").unwrap().text = "scout2".into(); });
    rt.frame(0.0);
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("member-handle-save-scout")), "handle Save is drawn");
    rt.click("member-handle-save-scout");
    settle(&mut rt, "handle patch", |s| s.room_ui.busy.is_none() && room_member(s, "scout")["handle"].as_str() == Some("scout2"));

    // Allowlist: Atlas (who may consult Scout) stops consulting Scout.
    rt.click("member-allowlist-head-atlas");
    rt.frame(0.0);
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("consult-atlas-scout")), "consult chip is drawn");
    rt.click("consult-atlas-scout");
    settle(&mut rt, "allowlist patch", |s| s.room_ui.busy.is_none() && room_member(s, "atlas")["consultants"].as_array().is_some_and(|list| list.is_empty()));

    // Remove needs its confirming press, like the web's ConfirmButton.
    rt.click("member-remove-scout");
    rt.frame(0.0);
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("member-remove-confirm-scout")), "Remove? confirm is drawn");
    rt.click("member-remove-confirm-scout");
    settle(&mut rt, "remove", |s| s.room_ui.busy.is_none() && s.room_ui.state.as_ref().is_some_and(|r| r.room["members"].as_array().is_some_and(|list| list.len() == 1)));

    let requests = drained(&seen);
    let joined = requests.join("\n---\n");
    let rank_bodies: Vec<&str> = requests.iter().filter(|r| r.starts_with("PATCH /api/rooms/release/members/")).map(|r| r.as_str()).collect();
    assert!(rank_bodies.iter().any(|r| r.contains(r#"{"rank":0}"#)) && rank_bodies.iter().any(|r| r.contains(r#"{"rank":1}"#)), "rank renumber bodies: {joined}");
    assert!(requests.iter().any(|r| r.starts_with("PATCH /api/rooms/release/members/scout") && r.contains(r#"{"handle":"scout2"}"#)), "handle body: {joined}");
    assert!(requests.iter().any(|r| r.starts_with("PATCH /api/rooms/release/members/atlas") && r.contains(r#"{"consultants":[]}"#)), "allowlist body: {joined}");
    assert!(requests.iter().any(|r| r.starts_with("DELETE /api/rooms/release/members/scout HTTP")), "remove route: {joined}");
}

#[test]
fn drawer_add_member_sends_the_web_body() {
    let (base, seen) = spawn_fake();
    let mut rt = runtime(room_state(&base));
    rt.update(|s, _| s.room_ui.members_open = true);
    rt.frame(0.0);
    rt.click("member-add-open");
    rt.frame(0.0);
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("member-add-handle")), "add handle field is drawn");
    // The first bot is preselected with its derived handle; rename it, then add.
    rt.update(|s, _| { s.room_ui.members.add_handle.text = "helper".into(); });
    rt.frame(0.0);
    rt.click("member-add-submit");
    settle(&mut rt, "add member", |s| s.room_ui.busy.is_none() && s.room_ui.state.as_ref().is_some_and(|r| r.room["members"].as_array().is_some_and(|list| list.iter().any(|m| m["handle"].as_str() == Some("helper")))));
    let requests = drained(&seen);
    let joined = requests.join("\n---\n");
    assert!(requests.iter().any(|r| r.starts_with("POST /api/rooms/release/members HTTP") && r.contains(r#""botId":"atlas""#) && r.contains(r#""handle":"helper""#) && r.contains(r#""rank":2"#) && r.contains(r#""canLead":true"#) && r.contains(r#""consultable":true"#) && r.contains(r#""consultants":[]"#)), "add body: {joined}");
}

#[test]
fn header_copy_link_and_markdown_export() {
    let (base, seen) = spawn_fake();
    let mut rt = runtime(room_state(&base));
    let clipboard = rune::clipboard::memory();
    rt.use_clipboard(&clipboard);
    rt.frame(0.0);
    // The header says the web's facts: workspace, room name, Room tag, tokens.
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("room-tag")), "Room tag is drawn");
    assert!(rt.elements().iter().any(|e| e.text.as_deref() == Some("150 tokens · $0.01") || e.text.as_deref().is_some_and(|t| t.contains("tokens"))), "token facts are drawn: {:?}", rt.elements().iter().filter_map(|e| e.text.as_deref()).filter(|t| t.contains("tokens")).collect::<Vec<_>>());

    rt.click("room-copy-link");
    settle(&mut rt, "copy link", |s| s.pending_copy.is_none());
    let expected_link = format!("{base}/#room=release");
    assert_eq!(clipboard.text().as_deref().map(String::as_str), Some(expected_link.as_str()), "room link on clipboard");

    rt.click("room-export");
    settle(&mut rt, "export fetch", |s| s.room_ui.busy.is_none() && s.room_ui.error.is_none());
    for _ in 0..4 { rt.frame(1.0 / 60.0); }
    let target = std::env::temp_dir().join(format!("awui-room-export-test-{}.md", std::process::id()));
    rt.resolve_save_file_dialog(Some(rune::SaveFileChoice { path: target.clone(), filter_index: None })).expect("save dialog open");
    for _ in 0..6 { rt.frame(1.0 / 60.0); }
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "# Release room\n\nExported transcript.\n");
    let _ = std::fs::remove_file(&target);
    let requests = drained(&seen);
    assert!(requests.iter().any(|r| r.starts_with("GET /api/rooms/release/export HTTP")), "export route: {:?}", requests.join("\n"));
}

#[test]
fn editor_lead_picker_sends_only_the_changed_lead() {
    let (base, seen) = spawn_fake();
    let mut rt = runtime(room_state(&base));
    rt.update(|s, _| {
        if let Some(member) = s.room_ui.state.as_mut().unwrap().room["members"].as_array_mut().unwrap().iter_mut().find(|m| m["id"].as_str() == Some("scout")) {
            member["canLead"] = serde_json::json!(true);
        }
        crate::room_ui::edit_room(s);
    });
    rt.frame(0.0);
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("room-editor-lead-scout")), "editor lead chip is drawn");
    rt.click("room-editor-lead-scout");
    rt.frame(0.0);
    rt.click("room-editor-save");
    settle(&mut rt, "editor save", |s| !s.room_ui.editor.open && s.room_ui.editor.error.is_none());
    let requests = drained(&seen);
    let joined = requests.join("\n---\n");
    let patch = requests.iter().find(|r| r.starts_with("PATCH /api/rooms/release HTTP")).expect("room patch");
    assert!(patch.contains(r#""leadMemberId":"scout""#), "lead sent: {joined}");
    assert!(!patch.contains("budgets"), "unchanged budgets stay absent: {joined}");
}

#[test]
fn new_room_editor_drafts_reorder_handle_and_lead() {
    let (base, seen) = spawn_fake();
    let mut rt = runtime(room_state(&base));
    rt.update(|s, _| crate::room_ui::new_room(s));
    rt.frame(0.0);
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("room-draft-add-atlas")), "add chip is drawn");
    rt.click("room-draft-add-atlas");
    rt.click("room-draft-add-scout");
    rt.frame(0.0);
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("room-draft-handle-scout")), "draft handle field is drawn");
    rt.update(|s, _| { s.room_ui.editor.drafts[1].handle.text = "scout2".into(); s.room_ui.editor.name.text = "New room".into(); });
    rt.frame(0.0);
    // Scout first by rank, and Scout leads.
    rt.click("room-draft-down-atlas");
    rt.click("room-draft-lead-scout");
    rt.frame(0.0);
    rt.click("room-editor-save");
    settle(&mut rt, "create room", |s| !s.room_ui.editor.open && s.room_ui.editor.error.is_none());
    let requests = drained(&seen);
    let joined = requests.join("\n---\n");
    let post = requests.iter().find(|r| r.starts_with("POST /api/rooms HTTP")).expect("create body");
    assert!(post.contains(r#""leadBotId":"scout""#), "leadBotId sent: {joined}");
    let scout_at = post.find(r#""botId":"scout""#).expect("scout member");
    let atlas_at = post.find(r#""botId":"atlas""#).expect("atlas member");
    assert!(scout_at < atlas_at, "draft order is rank order: {joined}");
    assert!(post.contains(r#""handle":"scout2""#) && post.contains(r#""rank":0"#), "handle and rank sent: {joined}");
}
