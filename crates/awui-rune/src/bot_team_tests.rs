//! Runtime proof for the bot editor's Memory tab, preferred delegates and delete,
//! the starter-team dialog, and "Start a task with <bot>": each drives the real
//! `Runtime` against a loopback fixture that implements the routes' behaviour and
//! asserts the exact requests. Memory prefs only; no real server is touched.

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

fn respond(socket: &mut TcpStream, status: u16, body: &str) {
    let reason = if status == 200 { "OK" } else { "Internal Server Error" };
    socket
        .write_all(format!("HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes())
        .unwrap();
}

fn settle(rt: &mut rune::Runtime<State>, what: &str, mut done: impl FnMut(&State) -> bool) {
    for _ in 0_000..400 {
        rt.update(|s, tx| { crate::poll(s, 0.016, tx); });
        rt.frame(0.016);
        if done(&rt.state) { return; }
        std::thread::sleep(Duration::from_millis(2));
    }
    panic!("state never settled ({what}): memory={:?} busy={:?} error={:?} starter_open={} starter_error={:?} session={:?} toasts={:?} editor_seq={} editor_error={:?}",
        rt.state.bot_memory.memory.as_ref().map(|m| m.rules.len()), rt.state.bot_memory.busy, rt.state.bot_memory.error,
        rt.state.starter.open, rt.state.starter.error,
        rt.state.session.as_ref().map(|session| session.chat_id.clone()),
        rt.state.toasts.toasts.iter().map(|toast| toast.text.clone()).collect::<Vec<_>>(),
        rt.state.team.editor.seq, rt.state.team.editor.error);
}

fn team_state(base: &str) -> State {
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    s.player.no_stream = true;
    s.base = Some(base.to_string());
    s.team = team_ui::TeamState::sample();
    s.team.loading = true; // the fixture answers the dialog's own reads, not a roster refresh
    let workspace = awui_client::Workspace { id: "ws1".into(), path: "/workspace/demo".into(), name: "demo".into(), direnv: None };
    s.sessions.workspaces = vec![workspace.clone()];
    s.start.workspace = Some(workspace);
    s.team.harnesses.push(awui_client::HarnessStatus {
        id: "awui".into(), display_name: "Awui".into(), available: true,
        capabilities: awui_client::HarnessCapabilities { read_only_harness: true, ..Default::default() },
        accent: "accent".into(), base_id: None, version: None, version_detail: None, reason: None, warnings: vec![], overrides: Default::default(), enabled: None, setup_command: None, icon: None,
    });
    s
}

fn memory_tuple(rules: &[String], preferences: &[String], worklog: &[String]) -> String {
    serde_json::json!({"rules": rules, "preferences": preferences, "worklog": worklog}).to_string()
}

/// A stateful bot-memory fake: rows mutate like the server's, changes are logged.
struct MemoryFake {
    rules: Vec<String>,
    preferences: Vec<String>,
    worklog: Vec<String>,
    changes: Vec<serde_json::Value>,
    about: serde_json::Value,
    next_change: u64,
}

impl MemoryFake {
    fn new() -> Self {
        Self { rules: vec!["Be brief".into()], preferences: vec!["Warm tone".into()], worklog: vec![], changes: vec![], about: serde_json::json!({"name":"","timezone":"","languages":""}), next_change: 1 }
    }
    fn list(&mut self, kind: &str) -> &mut Vec<String> {
        match kind { "rule" => &mut self.rules, "preference" => &mut self.preferences, _ => &mut self.worklog }
    }
    fn apply(&mut self, op: &serde_json::Value) -> (String, String) {
        let (kind, name, index) = (op["kind"].as_str().unwrap_or("rule").to_string(), op["op"].as_str().unwrap_or("add").to_string(), op["index"].as_u64().unwrap_or(0) as usize);
        let text = op["text"].as_str().unwrap_or_default().to_string();
        let (row_kind, shown, prev) = match name.as_str() {
            "add" => { self.list(&kind).push(text.clone()); (kind.clone(), text.clone(), None) }
            "edit" => { let prev = self.list(&kind).get(index).cloned().unwrap_or_default(); self.list(&kind)[index] = text.clone(); (kind.clone(), text.clone(), Some(prev)) }
            "delete" => { let gone = self.list(&kind).remove(index); (kind.clone(), gone.clone(), Some(gone)) }
            "pin" => { let row = self.list(&kind).remove(index); self.rules.push(row.clone()); ("rule".to_string(), row.clone(), Some(row)) }
            _ => (kind.clone(), text.clone(), None),
        };
        self.next_change += 1;
        let id = format!("c{}", self.next_change - 1);
        let change = serde_json::json!({"id": id, "at": 1, "kind": name, "rowKind": row_kind, "index": index, "text": shown, "prevText": prev, "fromKind": null, "fromIndex": null, "added": null, "undone": false});
        self.changes.push(change.clone());
        (memory_tuple(&self.rules, &self.preferences, &self.worklog), change.to_string())
    }
    fn undo(&mut self, change_id: &str) -> String {
        if let Some(change) = self.changes.iter().find(|change| change["id"] == change_id).cloned() {
            match (change["kind"].as_str().unwrap_or(""), change["rowKind"].as_str().unwrap_or("rule")) {
                ("add", kind) => { let text = change["text"].as_str().unwrap_or_default().to_string(); self.list(kind).retain(|row| row != &text); }
                ("delete", kind) => { let text = change["text"].as_str().unwrap_or_default().to_string(); let at = change["index"].as_u64().unwrap_or(0) as usize; let list = self.list(kind); list.insert(at.min(list.len()), text); }
                ("pin", _) => { let text = change["text"].as_str().unwrap_or_default().to_string(); self.rules.retain(|row| row != &text); }
                _ => {}
            }
            if let Some(stored) = self.changes.iter_mut().find(|change| change["id"] == change_id) { stored["undone"] = serde_json::json!(true); }
        }
        memory_tuple(&self.rules, &self.preferences, &self.worklog)
    }
}

#[test]
fn memory_tab_adds_edits_pins_forgets_undoes_and_saves_about_you() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let (seen_tx, seen_rx) = mpsc::channel::<String>();
    let server = std::thread::spawn(move || {
        let mut fake = MemoryFake::new();
        let mut counted = 0;
        loop {
            let (mut socket, _) = listener.accept().unwrap();
            let got = read_request(&mut socket);
            let head = got.lines().next().unwrap_or_default().to_string();
            let body = got.split("\r\n\r\n").nth(1).unwrap_or_default().to_string();
            if head.starts_with("GET /api/harnesses/pi/models") {
                respond(&mut socket, 200, r#"{"models":[{"key":"m1","name":"Model One"}]}"#);
            } else if head.starts_with("GET /api/bots/atlas/memory/changes") {
                counted += 0;
                seen_tx.send(got).unwrap();
                let changes: Vec<_> = fake.changes.iter().rev().cloned().collect();
                respond(&mut socket, 200, &serde_json::json!({"changes": changes}).to_string());
            } else if head.starts_with("POST /api/bots/atlas/memory/changes/") {
                counted += 1;
                seen_tx.send(got).unwrap();
                let id = head.split('/').nth(6).unwrap_or_default();
                respond(&mut socket, 200, &fake.undo(id));
            } else if head.starts_with("POST /api/bots/atlas/memory/rows") {
                counted += 1;
                seen_tx.send(got).unwrap();
                let op: serde_json::Value = serde_json::from_str(&body).unwrap();
                let (memory, change) = fake.apply(&op);
                respond(&mut socket, 200, &format!(r#"{{"memory":{memory},"change":{change}}}"#));
            } else if head.starts_with("GET /api/bots/atlas/memory") {
                seen_tx.send(got).unwrap();
                respond(&mut socket, 200, &memory_tuple(&fake.rules, &fake.preferences, &fake.worklog));
            } else if head.starts_with("GET /api/bot-memory/about") {
                respond(&mut socket, 200, &fake.about.to_string());
            } else if head.starts_with("PUT /api/bot-memory/about") {
                counted += 1;
                seen_tx.send(got).unwrap();
                fake.about = serde_json::from_str(&body).unwrap();
                respond(&mut socket, 200, &fake.about.to_string());
            } else {
                respond(&mut socket, 200, r#"{"version":"0","build":"test","auth":{"mode":"local","username":null,"remoteEnabled":false},"harnesses":[],"roots":[],"home":"/tmp"}"#);
            }
            if counted >= 6 { return; }
        }
    });

    let mut rt = rune::Runtime::new(team_state(&base), crate::view, (1280.0, 1700.0), rune::Env::new(true, 1.0));
    rt.update(|s, _| crate::team_ui::open_bot_editor(s, Some("atlas")));
    settle(&mut rt, "memory load", |s| s.bot_memory.memory.is_some() && !s.bot_memory.busy);
    rt.frame(0.0);
    rt.click("bot-tab-memory");
    rt.frame(0.0);
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("bot-memory-body")), "the Memory tab is drawn");
    // The add field is a single-line control at the normal height, its kit box
    // centred in the row — never a tall box with the text hugging the top.
    {
        let els = rt.elements();
        let row = els.iter().find(|e| e.key.as_deref() == Some("bot-memory-new-rule-row")).expect("add row");
        let field = els.iter().find(|e| e.key.as_deref() == Some("bot-memory-new-rule")).expect("add field");
        assert!(row.rect[3] <= 37.0, "add row at control height: {:?}", row.rect);
        let row_mid = row.rect[1] + row.rect[3] / 2.0;
        let field_mid = field.rect[1] + field.rect[3] / 2.0;
        assert!((row_mid - field_mid).abs() <= 3.0, "field centred in its row: row {:?} field {:?}", row.rect, field.rect);
    }

    // Add a rule.
    rt.update(|s, _| s.bot_memory.drafts[0].text = "Ship small".into());
    rt.click("bot-memory-addbtn-rule");
    settle(&mut rt, "add rule", |s| s.bot_memory.memory.as_ref().is_some_and(|m| m.rules.iter().any(|r| r == "Ship small")) && !s.bot_memory.busy);
    // Edit the first rule.
    rt.click("bot-memory-editbtn-rule-0");
    rt.update(|s, _| s.bot_memory.edit_text.text = "Be very brief".into());
    rt.click("bot-memory-save-rule-0");
    settle(&mut rt, "edit rule", |s| s.bot_memory.memory.as_ref().is_some_and(|m| m.rules.first().map(String::as_str) == Some("Be very brief")));
    // Pin the preference to Rules.
    rt.click("bot-memory-pin-preference-0");
    settle(&mut rt, "pin preference", |s| s.bot_memory.memory.as_ref().is_some_and(|m| m.rules.iter().any(|r| r == "Warm tone") && m.preferences.is_empty()));
    // Forget a rule, then Undo it from the change list.
    rt.click("bot-memory-forget-rule-0");
    settle(&mut rt, "forget rule", |s| !s.bot_memory.memory.as_ref().is_some_and(|m| m.rules.iter().any(|r| r == "Be very brief")));
    let change_id = rt.state.bot_memory.changes.first().map(|c| c.id.clone()).expect("forget logged");
    assert!(change_id.starts_with('c'));
    rt.click(&format!("bot-memory-undo-{change_id}"));
    settle(&mut rt, "undo forget", |s| s.bot_memory.memory.as_ref().is_some_and(|m| m.rules.iter().any(|r| r == "Be very brief")) && s.bot_memory.changes.first().is_some_and(|c| c.undone));
    // About you.
    rt.update(|s, _| { s.bot_memory.about_name.text = "Drishal".into(); s.bot_memory.about_timezone.text = "Europe/Berlin".into(); });
    rt.click("bot-memory-about-save");
    settle(&mut rt, "save about", |s| s.bot_memory.about.as_ref().is_some_and(|a| a.name == "Drishal"));
    server.join().unwrap();

    let seen: Vec<String> = seen_rx.try_iter().collect();
    let sent = |prefix: &str| seen.iter().find(|request| request.starts_with(prefix)).cloned();
    let rows: Vec<serde_json::Value> = seen.iter().filter(|r| r.starts_with("POST /api/bots/atlas/memory/rows"))
        .map(|r| serde_json::from_str(r.split("\r\n\r\n").nth(1).unwrap_or("{}")).unwrap()).collect();
    assert!(rows.contains(&serde_json::json!({"op":"add","kind":"rule","text":"Ship small"})), "add op: {rows:?}");
    assert!(rows.contains(&serde_json::json!({"op":"edit","kind":"rule","index":0,"text":"Be very brief"})), "edit op: {rows:?}");
    assert!(rows.contains(&serde_json::json!({"op":"pin","kind":"preference","index":0})), "pin op: {rows:?}");
    assert!(rows.contains(&serde_json::json!({"op":"delete","kind":"rule","index":0})), "delete op: {rows:?}");
    assert!(sent("POST /api/bots/atlas/memory/changes/").is_some_and(|r| r.starts_with("POST /api/bots/atlas/memory/changes/c")), "undo route: {seen:?}");
    let about_body: serde_json::Value = serde_json::from_str(sent("PUT /api/bot-memory/about").unwrap().split("\r\n\r\n").nth(1).unwrap()).unwrap();
    assert_eq!(about_body, serde_json::json!({"name":"Drishal","timezone":"Europe/Berlin","languages":""}));
}

#[test]
fn bot_editor_preferred_delegates_save_and_delete_needs_its_confirmation() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let (seen_tx, seen_rx) = mpsc::channel::<String>();
    let server = std::thread::spawn(move || {
        let mut counted = 0;
        loop {
            let (mut socket, _) = listener.accept().unwrap();
            let got = read_request(&mut socket);
            let head = got.lines().next().unwrap_or_default().to_string();
            if head.starts_with("GET /api/harnesses/") {
                respond(&mut socket, 200, r#"{"models":[{"key":"m1","name":"Model One"}]}"#);
            } else if head.starts_with("PATCH /api/bots/atlas") {
                counted += 1;
                seen_tx.send(got).unwrap();
                respond(&mut socket, 200, r#"{"id":"atlas","name":"Atlas","harnessId":"pi","revision":2,"createdAt":1,"updatedAt":2,"preferredBotIds":["scout"]}"#);
            } else if head.starts_with("DELETE /api/bots/atlas") {
                counted += 1;
                seen_tx.send(got).unwrap();
                respond(&mut socket, 200, r#"{"ok":true}"#);
            } else if head.starts_with("GET /api/bots/atlas/memory") || head.starts_with("GET /api/bot-memory/about") {
                seen_tx.send(got).unwrap();
                respond(&mut socket, 200, if head.contains("about") { r#"{"name":"","timezone":"","languages":""}"# } else { r#"{"rules":[],"preferences":[],"worklog":[]}"# });
            } else {
                respond(&mut socket, 200, r#"{"version":"0","build":"test","auth":{"mode":"local","username":null,"remoteEnabled":false},"harnesses":[],"roots":[],"home":"/tmp"}"#);
            }
            if counted >= 2 { return; }
        }
    });

    let mut rt = rune::Runtime::new(team_state(&base), crate::view, (1280.0, 1700.0), rune::Env::new(true, 1.0));
    rt.update(|s, _| crate::team_ui::open_bot_editor(s, Some("atlas")));
    settle(&mut rt, "editor models load", |s| s.team.editor.models.is_some());
    rt.frame(0.0);
    // Scout (on Claude, not read-only) is offered; toggle it on, off, on again.
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("bot-preferred-scout")), "delegable bots are offered");
    rt.click("bot-preferred-scout");
    assert_eq!(rt.state.team.editor.preferred, ["scout".to_string()]);
    rt.click("bot-preferred-scout");
    assert!(rt.state.team.editor.preferred.is_empty(), "the toggle reverses");
    rt.click("bot-preferred-scout");
    rt.update(|s, _| { s.team.editor.name.text = "Atlas".into(); s.team.editor.model.text = "m1".into(); });
    rt.click("bot-save");
    settle(&mut rt, "save with preferred", |s| !s.team.editor.open && !s.team.editor.busy);
    // Reopen and delete: the first press only arms the confirmation.
    rt.update(|s, _| crate::team_ui::open_bot_editor(s, Some("atlas")));
    settle(&mut rt, "reopen", |s| s.team.editor.models.is_some() && !s.team.editor.busy);
    rt.frame(0.0);
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("bot-delete")), "delete is drawn for an existing bot");
    rt.click("bot-delete");
    assert!(rt.state.team.editor.confirm_delete, "the first press arms Delete?");
    assert!(rt.state.team.bots.as_ref().is_some_and(|bots| bots.iter().any(|b| b.id == "atlas")), "nothing deleted yet");
    rt.click("bot-delete");
    settle(&mut rt, "delete settles", |s| !s.team.editor.open && s.team.bots.as_ref().is_some_and(|bots| bots.iter().all(|b| b.id != "atlas")));
    server.join().unwrap();

    let seen: Vec<String> = seen_rx.try_iter().collect();
    let patch = seen.iter().find(|r| r.starts_with("PATCH /api/bots/atlas")).expect("patch sent");
    let patch_body: serde_json::Value = serde_json::from_str(patch.split("\r\n\r\n").nth(1).unwrap()).unwrap();
    assert_eq!(patch_body["preferredBotIds"], serde_json::json!(["scout"]));
    assert!(seen.iter().any(|r| r.starts_with("DELETE /api/bots/atlas")), "delete route: {seen:?}");
}

fn starter_fixture(fail_second_bot: bool) -> (String, std::thread::JoinHandle<()>, mpsc::Receiver<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let (seen_tx, seen_rx) = mpsc::channel::<String>();
    let server = std::thread::spawn(move || {
        let mut bots = 0;
        let mut counted = 0;
        loop {
            let (mut socket, _) = listener.accept().unwrap();
            let got = read_request(&mut socket);
            let head = got.lines().next().unwrap_or_default().to_string();
            if head.starts_with("GET /api/harnesses/") {
                respond(&mut socket, 200, r#"{"models":[{"key":"m1","name":"Model One"}]}"#);
            } else if head.starts_with("POST /api/bots ") {
                bots += 1;
                counted += 1;
                seen_tx.send(got).unwrap();
                if fail_second_bot && bots == 2 {
                    respond(&mut socket, 500, r#"{"error":"refused"}"#);
                } else {
                    respond(&mut socket, 201, &format!(r#"{{"id":"made-{bots}","name":"Bot {bots}","revision":1,"createdAt":1,"updatedAt":1}}"#));
                }
            } else if head.starts_with("POST /api/rooms ") {
                counted += 1;
                seen_tx.send(got).unwrap();
                respond(&mut socket, 201, r#"{"room":{"id":"room-1","name":"Team","members":[],"archived":false}}"#);
            } else if head.starts_with("GET /api/rooms/room-1") {
                respond(&mut socket, 200, r#"{"room":{"id":"room-1","name":"Team","members":[],"archived":false},"records":[],"queued":[],"pending":[]}"#);
            } else if head.starts_with("DELETE /api/bots/") {
                counted += 1;
                seen_tx.send(got).unwrap();
                respond(&mut socket, 200, r#"{"ok":true}"#);
            } else {
                respond(&mut socket, 200, r#"{"version":"0","build":"test","auth":{"mode":"local","username":null,"remoteEnabled":false},"harnesses":[],"roots":[],"home":"/tmp"}"#);
            }
            if counted >= if fail_second_bot { 3 } else { 4 } { return; }
        }
    });
    (base, server, seen_rx)
}

#[test]
fn starter_team_creates_the_chief_specialists_then_the_room() {
    let (base, server, seen_rx) = starter_fixture(false);
    let mut rt = rune::Runtime::new(team_state(&base), crate::view, (1280.0, 1700.0), rune::Env::new(true, 1.0));
    rt.update(|s, _| crate::starter_team_ui::open(s));
    settle(&mut rt, "starter seats", |s| s.starter.open && s.starter.seats.len() == 2);
    rt.frame(0.0);
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("starter-team-room")), "the dialog is drawn");
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("starter-seat-0")), "the suggested implementer seat is drawn");
    rt.click("starter-create");
    settle(&mut rt, "starter created", |s| !s.starter.open && !s.starter.busy);
    server.join().unwrap();

    let seen: Vec<String> = seen_rx.try_iter().collect();
    let bots: Vec<serde_json::Value> = seen.iter().filter(|r| r.starts_with("POST /api/bots "))
        .map(|r| serde_json::from_str(r.split("\r\n\r\n").nth(1).unwrap_or("{}")).unwrap()).collect();
    assert_eq!(bots.len(), 3, "chief plus two specialists: {seen:?}");
    assert_eq!(bots[0]["name"], "Chief of staff");
    assert_eq!(bots[0]["harnessId"], "awui");
    assert_eq!(bots[0]["role"], "lead");
    assert_eq!(bots[0]["dispatcher"], true);
    assert_eq!(bots[1]["name"], "Implementer");
    assert_eq!(bots[1]["harnessId"], "pi");
    assert_eq!(bots[2]["name"], "Reviewer");
    assert_eq!(bots[2]["harnessId"], "claude");
    let rooms: Vec<serde_json::Value> = seen.iter().filter(|r| r.starts_with("POST /api/rooms "))
        .map(|r| serde_json::from_str(r.split("\r\n\r\n").nth(1).unwrap_or("{}")).unwrap()).collect();
    assert_eq!(rooms.len(), 1);
    assert_eq!(rooms[0]["name"], "Team");
    assert_eq!(rooms[0]["workspaceId"], "ws1");
    assert_eq!(rooms[0]["leadBotId"], "made-1");
    assert_eq!(rooms[0]["members"].as_array().map(Vec::len), Some(3));
    assert_eq!(rooms[0]["members"][0]["handle"], "chief-of-staff");
    assert_eq!(rooms[0]["members"][1]["handle"], "implementer");
    assert_eq!(rooms[0]["members"][2]["rank"], 2);
}

#[test]
fn starter_team_failure_removes_the_bots_already_made() {
    let (base, server, seen_rx) = starter_fixture(true);
    let mut rt = rune::Runtime::new(team_state(&base), crate::view, (1280.0, 1700.0), rune::Env::new(true, 1.0));
    rt.update(|s, _| crate::starter_team_ui::open(s));
    settle(&mut rt, "starter seats", |s| s.starter.open && s.starter.seats.len() == 2);
    rt.frame(0.0);
    rt.click("starter-create");
    settle(&mut rt, "starter failure", |s| s.starter.error.as_ref().is_some_and(|e| e.contains("already made was removed")) && !s.starter.busy);
    server.join().unwrap();
    let seen: Vec<String> = seen_rx.try_iter().collect();
    assert!(seen.iter().any(|r| r.starts_with("DELETE /api/bots/made-1")), "the made bot is taken back: {seen:?}");
    assert!(!seen.iter().any(|r| r.starts_with("POST /api/rooms")), "no room is made after a failed bot");
}

#[test]
fn start_a_task_with_a_bot_creates_its_chat_in_the_known_project() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let (seen_tx, seen_rx) = mpsc::channel::<String>();
    let snapshot = r#"{"chatId":"chat-9","harnessId":"pi","sessionId":"pi:native-9","title":"bot task","status":"idle","workspace":{"id":"ws1","path":"/workspace/demo","name":"demo"},"config":{},"capabilities":{},"items":[],"pending":[]}"#;
    let server = std::thread::spawn(move || {
        let mut counted = 0;
        loop {
            let (mut socket, _) = listener.accept().unwrap();
            let got = read_request(&mut socket);
            let head = got.lines().next().unwrap_or_default().to_string();
            if head.starts_with("POST /api/chats ") {
                counted += 1;
                seen_tx.send(got).unwrap();
                respond(&mut socket, 201, snapshot);
            } else if head.starts_with("GET /api/chats/chat-9/events") {
                respond(&mut socket, 200, "");
            } else if head.starts_with("GET /api/chats/chat-9") {
                respond(&mut socket, 200, snapshot);
            } else {
                respond(&mut socket, 200, r#"{"version":"0","build":"test","auth":{"mode":"local","username":null,"remoteEnabled":false},"harnesses":[],"roots":[],"home":"/tmp"}"#);
            }
            if counted >= 1 {
                // Drain the open/read that follows, then stop listening.
                for _ in 0..2 {
                    if let Ok((mut socket, _)) = listener.accept() {
                        let got = read_request(&mut socket);
                        let head = got.lines().next().unwrap_or_default().to_string();
                        seen_tx.send(got).unwrap();
                        respond(&mut socket, 200, if head.contains("/events") { "" } else { snapshot });
                    }
                }
                return;
            }
        }
    });

    let mut rt = rune::Runtime::new(team_state(&base), crate::view, (1280.0, 1700.0), rune::Env::new(true, 1.0));
    rt.update(|s, _| { s.team.sidebar = true; });
    rt.frame(0.0);
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("team-bot-start-atlas")), "the bot card's Start a task row is drawn");
    assert!(rt.elements().iter().any(|e| e.label.as_deref() == Some("Start a task with Atlas")), "its accessible name is the web's");
    rt.click("team-bot-start-atlas");
    settle(&mut rt, "bot chat adopted", |s| s.session.as_ref().is_some_and(|session| session.chat_id == "chat-9"));
    server.join().unwrap();
    let seen: Vec<String> = seen_rx.try_iter().collect();
    let created = seen.iter().find(|r| r.starts_with("POST /api/chats ")).expect("chat created");
    let body: serde_json::Value = serde_json::from_str(created.split("\r\n\r\n").nth(1).unwrap()).unwrap();
    assert_eq!(body, serde_json::json!({"harnessId":"pi","workspaceId":"ws1","botId":"atlas"}));
}
